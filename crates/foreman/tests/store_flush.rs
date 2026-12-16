//! 資料檔什麼時候等磁碟（`store/writer.rs` 的 `Disk`）與搬寫入日誌那條（`Mover`）。
//!
//! 規則：人按的（網頁、指令）寫成功後等過磁碟才回覆；控制程式自己寫的不等、但算寫過，下一次 `flush` 真的等；
//! 沒寫過就不等；開檔時算寫過；等磁碟或搬日誌出 I/O 錯，寫入那支停下；搬日誌遇到忙只是下一秒再試；
//! 關掉前等一次、搬日誌那條很快停。等磁碟用假的換掉（數次數、造錯），所以這支測不到真的磁碟；
//! 停電後對外的事不做兩次由 `tests/power_loss.rs` 守。
//! 改版工作的兩種人按的要求（選做法、換回）要整套改版流程才造得出來，放在 `tests/job_upgrade.rs` 的
//! `picking_and_undoing_answer_a_person_after_the_disk`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::engine::outside::AppendLog;
use foreman::engine::{Dispatch, Engine, Hand};
use foreman::store::read::Reader;
use foreman::store::writer::{Checkpoint, DiskHooks, Handle, MOVE_AT_PAGES, Mover, Writer};
use foreman::store::{
    Act, Actor, By, DropTrial, Edit, EditAct, JobId, Ledger, LedgerAct, Millis, Move, MoveAct,
    NewJob, Opening, Publish, Read, Shelf, StoreError, SwitchAct, SwitchBack, SwitchHow,
    UpgradeWrite, Words,
};
use foreman_core::decide::{Event, Status};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use store_common::{clock, new_job, snapshot_of, temp_dir, to_children};

/// 假的等磁碟：先睡 `sleep` 才記一次（先回覆再等的寫法，回覆時還沒記到）；`fail` 設了就回 I/O 錯。
struct FakeDisk {
    waits: Arc<AtomicUsize>,
    fail: Arc<AtomicBool>,
}

impl FakeDisk {
    fn waits(&self) -> usize {
        self.waits.load(Ordering::SeqCst)
    }
}

fn fake_disk(sleep: Duration, checkpoint: Checkpoint) -> (DiskHooks, FakeDisk) {
    let (waits, fail) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
    );
    let (w, f) = (Arc::clone(&waits), Arc::clone(&fail));
    let hooks = DiskHooks {
        sync: Box::new(move |_| {
            std::thread::sleep(sleep);
            if f.load(Ordering::SeqCst) {
                return Err(std::io::Error::other("測試：磁碟壞了"));
            }
            w.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }),
        checkpoint,
    };
    (hooks, FakeDisk { waits, fail })
}

fn real_checkpoint() -> Checkpoint {
    DiskHooks::real().checkpoint
}

fn open(name: &str, hooks: DiskHooks) -> (PathBuf, Writer, Handle) {
    let db = temp_dir(&format!("flush-{name}")).join("foreman.db");
    let writer = Writer::open_with(&db, clock(), hooks).unwrap();
    let h = writer.handle();
    (db, writer, h)
}

fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

fn actor(by: By, seen: i64) -> Actor {
    match by {
        By::Web => Actor::Web { seen },
        By::Cli => Actor::Cli { seen },
        By::Program => Actor::Program,
    }
}

fn version(db: &Path, job: JobId) -> i64 {
    match Reader::open(db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(r) => r.row.version,
        Read::Unreadable(u) => panic!("工作 {job} 讀不出來：{}", u.error),
    }
}

/// 一關的表；`title` 不同就是不同的凍結內容。
fn gate(name: &str, title: &str) -> String {
    format!(
        "title = \"一關\"\nname = \"{name}\"\nformat = 1\n\n[[step]]\nid = \"look\"\nkind = \"gate\"\ntitle = \"{title}\"\n"
    )
}

/// 照 `table` 開一件、直接開始走（程式送）。
fn started(h: &Handle, table: &str) -> JobId {
    h.open_job(NewJob {
        snapshot: snapshot_of(table, "做一件事"),
        given: BTreeMap::new(),
        opening: Opening::StartNow,
        ..new_job("在跑的")
    })
    .unwrap()
}

/// 照表名 `sw<n>` 第 1 版開一件、再發布第 2 版：回那件（停在關卡、能換到第 2 版）。
fn on_old_version(h: &Handle, n: usize) -> JobId {
    let name = format!("sw{n}");
    publish(h, &gate(&name, "先看一下"), false);
    let job = started(h, &gate(&name, "先看一下"));
    publish(h, &gate(&name, "先看一下（新）"), false);
    job
}

fn publish(h: &Handle, table: &str, trial: bool) {
    let p = Publish {
        snapshot: snapshot_of(table, "做一件事"),
        trial,
        why: words("測試"),
    };
    h.publish_table(p, By::Program).unwrap();
}

#[test]
fn opening_waits_once() {
    let (hooks, disk) = fake_disk(Duration::ZERO, real_checkpoint());
    let (_db, _writer, h) = open("opening", hooks);
    h.flush().unwrap();
    assert_eq!(
        disk.waits(),
        1,
        "開檔時算寫過：上一支可能被砍、留下還沒進磁碟的"
    );
    h.flush().unwrap();
    assert_eq!(disk.waits(), 1, "等過之後沒寫就不再等");
}

/// 送一種人會按的要求：先用程式身分備好要的東西，回一個「用這個身分送」的動作。
type Prepare = fn(&Handle, &Path, usize) -> Box<dyn FnOnce(By) -> Result<(), StoreError>>;

#[test]
fn a_person_is_answered_after_the_disk() {
    // 回覆前先睡 50 毫秒才記次數：先回覆再等的寫法，收到回覆時次數還沒加，一定紅。
    let (hooks, disk) = fake_disk(Duration::from_millis(50), real_checkpoint());
    let (db, _writer, h) = open("person", hooks);
    let rows: [(&str, Prepare); 8] = [
        ("開工作", |h, _, _| {
            let h = h.clone();
            Box::new(move |by| {
                h.open_job(NewJob {
                    by,
                    ..new_job("人開的")
                })
                .map(drop)
            })
        }),
        ("送事（核准）", |h, db, n| {
            let table = gate(&format!("ap{n}"), "看一下");
            publish(h, &table, false);
            let job = started(h, &table);
            let Status::WaitingYou { run, .. } =
                store_common::readable(Reader::open(db).unwrap().job(job).unwrap().unwrap())
                    .row
                    .job
                    .status
            else {
                panic!("該停在關卡");
            };
            let (h, seen) = (h.clone(), version(db, job));
            Box::new(move |by| {
                let event = Event::Approve { run };
                h.apply(Act {
                    job,
                    event,
                    actor: actor(by, seen),
                })
                .map(drop)
            })
        }),
        ("改去處", |h, db, _| {
            let job = h.open_job(new_job("改去處")).unwrap();
            let (h, seen) = (h.clone(), version(db, job));
            Box::new(move |by| {
                let mv = Move::To(Shelf::Later);
                h.move_job(MoveAct {
                    job,
                    mv,
                    actor: actor(by, seen),
                })
                .map(drop)
            })
        }),
        ("改標題", |h, db, _| {
            let job = h.open_job(new_job("改標題")).unwrap();
            let (h, seen) = (h.clone(), version(db, job));
            Box::new(move |by| {
                let edit = Edit::Title(words("新標題"));
                h.edit_job(EditAct {
                    job,
                    edit,
                    actor: actor(by, seen),
                })
                .map(drop)
            })
        }),
        ("換版", |h, db, n| {
            let job = on_old_version(h, n);
            let (h, seen) = (h.clone(), version(db, job));
            Box::new(move |by| {
                let (how, why) = (SwitchHow::MoveOn, words("換新版"));
                h.switch_table(SwitchAct {
                    job,
                    to: 2,
                    how,
                    why,
                    seen,
                    by,
                })
                .map(drop)
            })
        }),
        ("換回", |h, db, n| {
            let job = on_old_version(h, n);
            let seen = version(db, job);
            let (how, why) = (SwitchHow::MoveOn, words("換新版"));
            let by = By::Program;
            h.switch_table(SwitchAct {
                job,
                to: 2,
                how,
                why,
                seen,
                by,
            })
            .unwrap();
            let (h, seen) = (h.clone(), version(db, job));
            Box::new(move |by| {
                let why = words("換錯了");
                h.switch_back(SwitchBack { job, why, seen, by }).map(drop)
            })
        }),
        ("發布", |h, _, n| {
            let h = h.clone();
            Box::new(move |by| {
                let p = Publish {
                    snapshot: snapshot_of(&gate(&format!("pub{n}"), "看"), "做一件事"),
                    trial: false,
                    why: words("發布"),
                };
                h.publish_table(p, by).map(drop)
            })
        }),
        ("取消試用", |h, _, n| {
            let name = format!("trial{n}");
            publish(h, &gate(&name, "看"), false);
            publish(h, &gate(&name, "看（試用）"), true);
            let h = h.clone();
            Box::new(move |by| {
                let why = words("不試了");
                h.drop_trial(DropTrial { name, why }, by).map(drop)
            })
        }),
    ];
    let mut n = 0;
    for (kind, prepare) in rows {
        for by in By::ALL {
            n += 1;
            let send = prepare(&h, &db, n);
            h.flush().unwrap();
            let before = disk.waits();
            let got = send(by);
            assert!(got.is_ok(), "{kind}（{by:?}）該成功：{got:?}");
            let waited = disk.waits() - before;
            if by == By::Program {
                assert_eq!(waited, 0, "{kind}：程式送的不等磁碟");
                h.flush().unwrap();
                assert_eq!(disk.waits() - before, 1, "{kind}：程式送的算寫過");
            } else {
                assert_eq!(waited, 1, "{kind}（{by:?}）：回覆前要等過磁碟");
            }
        }
    }
}

/// 用程式身分送一種寫入。
type ProgramWrite = Box<dyn FnOnce(&Handle)>;

#[test]
fn program_writes_wait_for_the_next_flush() {
    let (hooks, disk) = fake_disk(Duration::ZERO, real_checkpoint());
    let (db, _writer, h) = open("program", hooks);
    let (parent, run, effect) = to_children(&h, &db, "大工作");
    publish(&h, &gate("led", "看"), false);
    let running = started(&h, &gate("led", "看"));
    let lend = |job| LedgerAct {
        job,
        run: 1,
        write: Ledger::Lend {
            worker: "w".to_string(),
            lease_until: 1,
            proc: None,
        },
    };
    let ledger_effect = Reader::open(&db).unwrap().open_effects().unwrap()[0].id;
    // 每種只有程式會送的寫入。改版那種送一個不存在的工作（被拒）：等不等磁碟看要求的種類、不看成不成。
    let writes: Vec<(&str, ProgramWrite)> = vec![
        (
            "開子工作",
            Box::new(move |h: &Handle| {
                let children = vec![store_common::new_child("子一")];
                let req = foreman::store::OpenChildren {
                    effect,
                    parent,
                    run,
                    children,
                };
                h.open_children(req).unwrap();
            }),
        ),
        (
            "改版",
            Box::new(|h: &Handle| {
                let w = UpgradeWrite::Apply { job: 9999, run: 1 };
                assert!(h.upgrade(w).is_err());
            }),
        ),
        (
            "標做完",
            Box::new(move |h: &Handle| h.mark_done(ledger_effect).unwrap()),
        ),
        (
            "記帳",
            Box::new(move |h: &Handle| {
                h.ledger(lend(running)).unwrap();
            }),
        ),
        (
            "整批記帳",
            Box::new(move |h: &Handle| {
                drop(h.ledger_many(vec![lend(running), lend(running)]).unwrap())
            }),
        ),
    ];
    for (kind, write) in writes {
        h.flush().unwrap();
        let before = disk.waits();
        write(&h);
        assert_eq!(disk.waits(), before, "{kind}：送的時候不等");
        h.flush().unwrap();
        assert_eq!(disk.waits(), before + 1, "{kind}：算寫過，下一次真的等");
    }
    h.flush().unwrap();
    let before = disk.waits();
    let _changes = h.subscribe().unwrap();
    h.flush().unwrap();
    assert_eq!(disk.waits(), before, "只訂閱通知不算寫");
}

#[test]
fn flush_skips_when_nothing_was_written() {
    let (hooks, disk) = fake_disk(Duration::ZERO, real_checkpoint());
    let (_db, _writer, h) = open("skip", hooks);
    h.open_job(new_job("一件")).unwrap();
    h.flush().unwrap();
    let after_one = disk.waits();
    for _ in 0..3 {
        h.flush().unwrap();
        h.flush_soon();
    }
    h.flush().unwrap();
    assert_eq!(disk.waits(), after_one, "中間沒寫，不再等");
}

/// 不做事的 hand（這裡只看巡查那一輪回不回錯）。
struct Idle;

impl Hand for Idle {
    fn start(&mut self, _: Millis, _: JobId, _: usize, _: u64, _: u32) -> Dispatch {
        Dispatch::Done
    }
    fn stop(&mut self, _: Millis, _: JobId, _: u64) -> Dispatch {
        Dispatch::Done
    }
    fn tick(&mut self, _: Millis) {}
}

/// 寫入那支停了：之後的要求都回「已經關了」。
fn assert_closed(h: &Handle) {
    let got = h.open_job(new_job("停了之後"));
    assert!(matches!(got, Err(StoreError::Closed)), "{got:?}");
    let got = h.flush();
    assert!(matches!(got, Err(StoreError::Closed)), "{got:?}");
}

#[test]
fn a_disk_error_stops_the_writer() {
    let (hooks, disk) = fake_disk(Duration::ZERO, real_checkpoint());
    let (db, _writer, h) = open("disk-error", hooks);
    h.flush().unwrap();
    h.open_job(new_job("一件")).unwrap();
    disk.fail.store(true, Ordering::SeqCst);
    let got = h.flush();
    assert!(
        matches!(&got, Err(StoreError::Io(why)) if why.contains("等不到磁碟確認")),
        "{got:?}"
    );
    assert_closed(&h);
    let mut engine = Engine::new(
        h.clone(),
        Reader::open(&db).unwrap(),
        Idle,
        AppendLog::new(db.with_file_name("outside.log")),
        db.with_file_name("tables"),
    );
    assert!(
        engine.tick(store_common::NOW).is_err(),
        "巡查那一輪回錯，交給服務重起"
    );
}

#[test]
fn a_disk_error_on_the_unanswered_flush_still_says_why() {
    // 平常每輪結尾那次不等回覆的 `flush_soon` 才是真的等磁碟的那次，磁碟出錯最先碰到它：原因不能被吞掉。
    let (hooks, disk) = fake_disk(Duration::ZERO, real_checkpoint());
    let (_db, _writer, h) = open("soon-error", hooks);
    h.flush().unwrap();
    h.open_job(new_job("一件")).unwrap();
    disk.fail.store(true, Ordering::SeqCst);
    h.flush_soon();
    within_30s("寫入那支停下", || h.stopped_because().is_some());
    let why = h.stopped_because().unwrap();
    assert!(
        why.contains("測試：磁碟壞了"),
        "停下的原因要帶磁碟回的錯：{why}"
    );
    assert_closed(&h);
}

#[test]
fn a_person_write_whose_disk_wait_fails_is_not_answered_ok() {
    let (hooks, disk) = fake_disk(Duration::ZERO, real_checkpoint());
    let (_db, _writer, h) = open("person-error", hooks);
    h.flush().unwrap();
    disk.fail.store(true, Ordering::SeqCst);
    let got = h.open_job(NewJob {
        by: By::Cli,
        ..new_job("人開的")
    });
    assert!(
        matches!(got, Err(StoreError::Io(_))),
        "寫進去了但不保證在磁碟上，不能回成功：{got:?}"
    );
    assert_closed(&h);
}

/// 另開一條連線（自己不搬日誌）寫到沒搬的超過 `MOVE_AT_PAGES` 頁，回那條連線。
fn fill_the_log(db: &Path) -> Connection {
    let c = Connection::open(db).unwrap();
    // 只是造頁數：自己不搬日誌（不然搬日誌那條沒事做），也不等磁碟（磁碟忙時一千多次等磁碟會拖很久）。
    c.execute_batch(
        "PRAGMA wal_autocheckpoint = 0; PRAGMA synchronous = OFF; CREATE TABLE test_junk(x BLOB);",
    )
    .unwrap();
    while unmoved(&c) < MOVE_AT_PAGES + 200 {
        c.execute("INSERT INTO test_junk VALUES (zeroblob(3000))", [])
            .unwrap();
    }
    c
}

fn unmoved(c: &Connection) -> i64 {
    c.query_row("PRAGMA wal_checkpoint(NOOP)", [], |r| {
        Ok(r.get::<_, i64>(1)? - r.get::<_, i64>(2)?)
    })
    .unwrap()
}

/// 每 100 毫秒看一次，30 秒內等到 `done`；等不到就紅。30 秒：搬日誌那條每秒看一次，正常幾秒內就到，
/// 留給機器很忙的時候；只是上限，到了就往下走，不會真的等滿。
fn within_30s(what: &str, mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(
            began.elapsed() < Duration::from_secs(30),
            "30 秒內沒等到：{what}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn sqlite_error(code: std::ffi::c_int) -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None)
}

#[test]
fn a_move_error_stops_the_writer() {
    let checkpoint: Checkpoint = Box::new(|_| Err(sqlite_error(rusqlite::ffi::SQLITE_IOERR)));
    let (hooks, _disk) = fake_disk(Duration::ZERO, checkpoint);
    let (db, _writer, h) = open("move-error", hooks);
    let _filler = fill_the_log(&db);
    let mut got = Ok(());
    within_30s("搬日誌出錯傳到寫入那支", || {
        got = h.flush();
        got.is_err()
    });
    assert!(
        matches!(&got, Err(StoreError::Io(why)) if why.contains("搬寫入日誌出錯")),
        "{got:?}"
    );
    assert_closed(&h);
}

#[test]
fn a_mover_that_dies_stops_the_writer() {
    // 搬日誌那條當掉（沒寫錯誤就結束）：寫入那支也要停下，不然日誌一路長、最後卡住某一輪。
    let checkpoint: Checkpoint = Box::new(|_| panic!("測試：搬日誌那條當掉"));
    let (hooks, _disk) = fake_disk(Duration::ZERO, checkpoint);
    let (db, _writer, h) = open("mover-dies", hooks);
    let _filler = fill_the_log(&db);
    within_30s("寫入那支發現搬日誌那條沒了", || {
        let _ = h.flush();
        h.stopped_because().is_some()
    });
    let why = h.stopped_because().unwrap();
    assert!(why.contains("意外結束"), "{why}");
    assert_closed(&h);
}

#[test]
fn a_busy_move_is_tried_again() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = Arc::clone(&calls);
    let checkpoint: Checkpoint = Box::new(move |conn| {
        if c.fetch_add(1, Ordering::SeqCst) == 0 {
            return Err(sqlite_error(rusqlite::ffi::SQLITE_BUSY));
        }
        conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
            Ok((r.get(1)?, r.get(2)?))
        })
    });
    let (hooks, _disk) = fake_disk(Duration::ZERO, checkpoint);
    let (db, _writer, h) = open("move-busy", hooks);
    let filler = fill_the_log(&db);
    within_30s("忙過之後再叫一次搬", || {
        calls.load(Ordering::SeqCst) >= 2
    });
    h.open_job(new_job("忙過之後")).unwrap();
    h.flush().unwrap();
    within_30s("第二次真的搬了", || unmoved(&filler) < MOVE_AT_PAGES);
}

#[test]
fn closing_waits_for_the_disk() {
    let (hooks, disk) = fake_disk(Duration::ZERO, real_checkpoint());
    let (_db, writer, h) = open("closing", hooks);
    h.flush().unwrap();
    h.open_job(new_job("程式開的")).unwrap();
    let before = disk.waits();
    drop(h);
    drop(writer);
    assert_eq!(disk.waits(), before + 1, "關掉前把程式寫的等進磁碟");
}

#[test]
fn the_log_is_moved_back_in_the_background() {
    let (db, _writer, _h) = open("mover", DiskHooks::real());
    let filler = fill_the_log(&db);
    within_30s("搬日誌那條把日誌搬回主檔", || {
        unmoved(&filler) < MOVE_AT_PAGES
    });
}

/// 這個程序開著的檔裡，有沒有這個資料檔（含 `-wal`、`-shm`）。
fn open_handles(db: &Path) -> Vec<PathBuf> {
    let real = db.canonicalize().unwrap();
    std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|e| std::fs::read_link(e.ok()?.path()).ok())
        .filter(|p| p.to_string_lossy().starts_with(&*real.to_string_lossy()))
        .collect()
}

#[test]
fn closing_stops_the_log_mover() {
    let db = temp_dir("flush-mover-stop").join("foreman.db");
    // 測試自己的連線開到 `stop()` 回來之後：不然搬日誌那條變成最後一條連線，關掉時 SQLite 真的等磁碟，計時就不準。
    let keep = Connection::open(&db).unwrap();
    keep.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE t(x);")
        .unwrap();
    let failed = Arc::new(Mutex::new(None));
    let checkpoint: Checkpoint = Box::new(|_| Ok((0, 0)));
    let mover = Mover::start(&db, checkpoint, Arc::clone(&failed)).unwrap();
    // 1.2 秒：落在兩次看頁數的中間；用「睡 1 秒」寫的要再等約 0.8 秒才停，一定紅。
    std::thread::sleep(Duration::from_millis(1200));
    let began = Instant::now();
    mover.stop();
    let took = began.elapsed();
    drop(keep);
    // 500 毫秒：正確寫法量到 2～77 毫秒，「睡 1 秒」的寫法要約 0.8 秒；中間留給機器忙的時候。
    assert!(took < Duration::from_millis(500), "叫停花了 {took:?}");
    assert!(failed.lock().unwrap().is_none());

    // 整支寫入關掉之後，這個程序裡沒有開著這個資料檔的把手（不計時：關掉時會真的等磁碟）。
    let (db, writer, h) = open("closing-handles", DiskHooks::real());
    h.open_job(new_job("一件")).unwrap();
    assert!(
        !open_handles(&db).is_empty(),
        "開著時應該看得到把手（不然下面那條驗不到東西）"
    );
    drop(h);
    drop(writer);
    assert_eq!(open_handles(&db), Vec::<PathBuf>::new());
}

/// 切出 `fn name` 那一段（到下一個同層的 `fn` 或檔尾）。
fn body_of<'a>(text: &'a str, name: &str) -> &'a str {
    let head = format!("fn {name}(");
    let start = text
        .find(&head)
        .unwrap_or_else(|| panic!("writer.rs 裡沒有 {head}"));
    let rest = &text[start + head.len()..];
    let end = rest
        .find("\n    fn ")
        .or_else(|| rest.find("\nfn "))
        .unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn request_kinds_are_listed_one_by_one() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/store/writer.rs");
    let text = std::fs::read_to_string(path).unwrap();
    for name in ["by_person", "writes"] {
        let body = body_of(&text, name);
        assert!(
            body.contains("Request::Shutdown"),
            "{name} 沒切到內容：{body}"
        );
        // clippy 的 wildcard_enum_match_arm 擋得到 `_ =>`，看不到 `matches!` 裡的 `_`，所以另外掃。
        assert!(
            !body.contains("matches!"),
            "{name} 用了 matches!：新加的要求會被默默歸到一邊"
        );
        assert!(
            !body.contains("_ =>"),
            "{name} 用了 `_ =>`：新加的要求會被默默歸到一邊"
        );
    }
}
