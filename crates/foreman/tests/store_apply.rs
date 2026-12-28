//! 一件事發生時的寫入：照凍結的表算、連走到要等外面、比對版本號、狀態歷史要做的事一次寫進去。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；工人與你都由測試扮演（直接送事）。
//! 第一支走一件直線的工作從開到做完，逐次寫入比版本號、時間、通知、歷史與要做的事；
//! 第二支一張表跑一個迴圈，每一種被拒絕的事都要什麼都沒寫、沒發通知，跑完寫入的執行緒還活著；
//! 第三支直接對資料檔下「不加版本號就改工作那一列」的指令，資料檔自己要擋。
//! 保護不到：多支程式同時寫（鎖檔擋在更前面，見 `store_lock.rs`）；把人按的事標成程式送進來
//! （那樣不比版本號，靠呼叫的那一邊）；要做的事有沒有人領（之後的線）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, Changed, JobId, NewJob, Opening, StoreError};
use foreman_core::decide::{Effect, Event, Note, Refusal, Skip, Status, Why};
use foreman_core::table::Value;
use rusqlite::Connection;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::Instant;
use store_common::{
    WALK, drop_job, dump, needs_fact_job, passed, readable, send, snapshot_of, started_walk_job,
    temp_dir, tick, ticking_clock,
};

const P: Actor = Actor::Program;

/// 這次寫入剛好發了一則通知，而且是這件工作的這個版本號。
fn one_notice(rx: &Receiver<Changed>, job: JobId, version: i64) {
    assert_eq!(rx.try_recv().ok(), Some(Changed::Job { job, version }));
    assert!(rx.try_recv().is_err(), "一次寫入發了不只一則通知");
}

/// 工作那一列的（版本號, 更新時間, 從何時開始等你, 狀態查詢欄）。
fn row(conn: &Connection, job: JobId) -> (i64, i64, Option<i64>, String) {
    conn.query_row(
        "SELECT version, updated_at, waiting_since, status FROM jobs WHERE id = ?1",
        [job],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .unwrap()
}

fn ready_rows(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT count(*) FROM jobs WHERE status = 'ready'",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

fn effects_of(conn: &Connection, job: JobId) -> Vec<Effect> {
    conn.prepare("SELECT effect FROM effects WHERE job_id = ?1 ORDER BY id")
        .unwrap()
        .query_map([job], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|t| serde_json::from_str(&t.unwrap()).unwrap())
        .collect()
}

#[test]
fn a_straight_job_runs_to_done_with_every_step_in_history() {
    let dir = temp_dir("apply-straight");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    let rx = h.subscribe().unwrap();
    let conn = Connection::open(&db).unwrap();

    // 時鐘第 0 次；明說要做，開出來就在跑（外面不能送開始）。
    let job = h.open_job(started_walk_job("直線", false)).unwrap();
    one_notice(&rx, job, 1);
    assert_eq!(row(&conn, job), (1, tick(0), None, "running".to_string()));

    // （送什麼、誰送、寫完的狀態、寫完的從何時開始等你）；第 k 次寫入的時間是 tick(k)。
    let steps: Vec<(Event, Actor, &str, Option<i64>)> = vec![
        (passed(1, Some(Vec::new())), P, "waiting_you", Some(tick(1))),
        (
            Event::Approve { run: 2 },
            Actor::Web { seen: 2 },
            "running",
            None,
        ),
        (passed(3, None), P, "done", None),
    ];
    let started = Instant::now();
    for (k, (event, actor, status, waiting)) in steps.into_iter().enumerate() {
        let k = i64::try_from(k).unwrap() + 1;
        let applied = send(&h, job, event, actor).unwrap();
        assert_eq!(applied.version, k + 1, "一次寫入版本號要剛好加一");
        one_notice(&rx, job, k + 1);
        let want = (k + 1, tick(k), waiting, status.to_string());
        assert_eq!(row(&conn, job), want, "第 {k} 次寫入後工作那一列不對");
        assert_eq!(
            ready_rows(&conn),
            0,
            "能往下走的工作，存下來的狀態不該是「該走下一格」"
        );
    }
    let took = started.elapsed();

    let history = Reader::open(&db).unwrap().history(job).unwrap();
    let want: Vec<(i64, &str, Note)> = vec![
        (1, "program", Note::Opened),
        (1, "program", Note::Started),
        (
            1,
            "program",
            Note::Entered {
                step: 0,
                run: 1,
                entry: 1,
            },
        ),
        (2, "program", Note::Passed { step: 0, run: 1 }),
        (
            2,
            "program",
            Note::Stopped {
                step: 1,
                run: 2,
                why: Why::Gate,
            },
        ),
        (3, "web", Note::Approved { step: 1 }),
        (
            3,
            "web",
            Note::Skipped {
                step: 2,
                why: Skip::NoChildren,
            },
        ),
        (
            3,
            "web",
            Note::Skipped {
                step: 3,
                why: Skip::CondFalse {
                    fact: "ui".to_string(),
                },
            },
        ),
        (
            3,
            "web",
            Note::Entered {
                step: 4,
                run: 3,
                entry: 1,
            },
        ),
        (4, "program", Note::Passed { step: 4, run: 3 }),
        (4, "program", Note::Finished),
    ];
    let got: Vec<(i64, &str, Note)> = history
        .iter()
        .map(|h| (h.version, h.actor.as_str(), h.note.clone()))
        .collect();
    assert_eq!(got, want);
    for (i, h) in history.iter().enumerate() {
        assert_eq!(h.seq, i64::try_from(i).unwrap() + 1, "第幾筆要從 1 起連續");
        assert_eq!(h.at, tick(h.version - 1), "歷史的時間要是那次寫入的時間");
    }
    assert_eq!(
        effects_of(&conn, job),
        vec![
            Effect::Run {
                step: 0,
                run: 1,
                entry: 1
            },
            Effect::Run {
                step: 4,
                run: 3,
                entry: 1
            },
        ],
        "每叫一次 AI 要做的事各一筆"
    );

    // 另一件由指令放棄：歷史記 cli，先記放棄再記取消，在跑的那個要叫停。
    let other = h.open_job(started_walk_job("指令放棄", true)).unwrap();
    let applied = drop_job(&h, other, "不做了", Actor::Cli { seen: 1 }).unwrap();
    assert_eq!(
        (applied.version, applied.job.status),
        (2, Status::Cancelled)
    );
    let all = Reader::open(&db).unwrap().history(other).unwrap();
    let tail: Vec<(&str, &Note)> = all[all.len() - 2..]
        .iter()
        .map(|h| (h.actor.as_str(), &h.note))
        .collect();
    let dropped = Note::Dropped {
        reason: "不做了".into(),
        merged_into: None,
        from: foreman_core::place::Place::ThisWeek,
        was: Status::Running { step: 0, run: 1 },
    };
    assert_eq!(tail, vec![("cli", &dropped), ("cli", &Note::Cancelled)]);
    assert_eq!(
        effects_of(&conn, other).last(),
        Some(&Effect::Stop { step: 0, run: 1 })
    );

    println!("工作 {job}：版本號 1 → 4，狀態 done");
    println!("第幾筆 版本 誰      種類     內容");
    for h in &history {
        // 內容印資料檔裡存的那串（欄位照宣告的順序）；種類另外取出來。
        let text = serde_json::to_string(&h.note).unwrap();
        let note = serde_json::to_value(&h.note).unwrap();
        println!(
            "{:>4}  {:>4}  {:<7} {:<8} {text}",
            h.seq,
            h.version,
            h.actor,
            note["kind"].as_str().unwrap()
        );
    }
    println!("{} 次寫入共 {:.1} 毫秒", 3, took.as_secs_f64() * 1000.0);
}

/// 被拒絕的一種：名字、把工作擺到那個狀態（可以送事、可以用自己的連線改檔）並回要送的那件事、該拿到哪一種錯。
struct Case {
    name: &'static str,
    setup: fn(&Handle, &Path) -> (JobId, Event, Actor),
    want: fn(&StoreError) -> bool,
}

/// 開一件明說要做的 `WALK` 工作：停在第 0 格在跑，執行編號 1，版本號 1。
fn running(h: &Handle) -> JobId {
    h.open_job(started_walk_job("在跑", true)).unwrap()
}

/// 再回報「過」（空清單）：停在第 1 格關卡，執行編號 2，版本號 2。
fn at_gate(h: &Handle) -> JobId {
    let job = running(h);
    send(h, job, passed(1, Some(Vec::new())), P).unwrap();
    job
}

/// 在跑的第 0 格（執行編號 1）回報沒做完：照表會收，要先讀回表與狀態。
fn broke() -> Event {
    Event::Broken {
        run: 1,
        reason: "逾時".to_string(),
    }
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "人帶舊版本號、照表會收（停在關卡時核准）",
            setup: |h, _| {
                (
                    at_gate(h),
                    Event::Approve { run: 2 },
                    Actor::Web { seen: 1 },
                )
            },
            want: |e| {
                matches!(
                    e,
                    StoreError::Stale {
                        current: 2,
                        seen: 1,
                        ..
                    }
                )
            },
        },
        Case {
            name: "人帶舊版本號、照表不收（核准一個已經過了的關卡）",
            setup: |h, _| {
                let job = at_gate(h);
                send(h, job, Event::Approve { run: 2 }, Actor::Web { seen: 2 }).unwrap();
                (job, Event::Approve { run: 2 }, Actor::Web { seen: 2 })
            },
            want: |e| {
                matches!(
                    e,
                    StoreError::Stale {
                        current: 3,
                        seen: 2,
                        ..
                    }
                )
            },
        },
        Case {
            name: "先放棄後回報",
            setup: |h, _| {
                let job = running(h);
                drop_job(h, job, "不做了", Actor::Cli { seen: 1 }).unwrap();
                (job, passed(1, Some(Vec::new())), P)
            },
            want: |e| matches!(e, StoreError::Refused(Refusal::Finished)),
        },
        Case {
            name: "關卡沒掛著時核准",
            setup: |h, _| {
                (
                    running(h),
                    Event::Approve { run: 1 },
                    Actor::Web { seen: 1 },
                )
            },
            want: |e| matches!(e, StoreError::Refused(Refusal::NotNow)),
        },
        Case {
            name: "執行編號過期的回報",
            setup: |h, _| (at_gate(h), passed(1, Some(Vec::new())), P),
            want: |e| {
                matches!(
                    e,
                    StoreError::Refused(Refusal::StaleRun { current: 2, got: 1 })
                )
            },
        },
        Case {
            name: "補的資料不是缺的那個",
            setup: |h, _| {
                let new = NewJob {
                    opening: Opening::StartNow,
                    ..needs_fact_job("缺資料")
                };
                let job = h.open_job(new).unwrap();
                let give = Event::GiveFact {
                    run: 1,
                    fact: "flag".to_string(),
                    value: Value::Bool(true),
                };
                (job, give, Actor::Web { seen: 1 })
            },
            want: |e| matches!(e, StoreError::Refused(Refusal::WrongFact { .. })),
        },
        Case {
            name: "工作不存在",
            setup: |_, _| (999, Event::Cancel, Actor::Web { seen: 1 }),
            want: |e| matches!(e, StoreError::NoSuchJob(999)),
        },
        Case {
            // 放棄不讀表、放得掉，在 store_drop.rs 測試 5。
            name: "凍結的步驟表被弄壞",
            setup: |h, db| {
                let new = NewJob {
                    snapshot: snapshot_of(WALK, "只給這件用的提示詞"),
                    ..started_walk_job("表會壞", true)
                };
                let job = h.open_job(new).unwrap();
                let conn = Connection::open(db).unwrap();
                let changed = conn
                    .execute(
                        "UPDATE snapshots SET body = x'00' WHERE fingerprint = \
                         (SELECT fingerprint FROM jobs WHERE id = ?1)",
                        [job],
                    )
                    .unwrap();
                assert_eq!(changed, 1);
                (job, broke(), Actor::Web { seen: 1 })
            },
            want: |e| matches!(e, StoreError::BadSnapshot(_)),
        },
        Case {
            name: "存的狀態被弄壞",
            setup: |h, db| {
                let job = running(h);
                let conn = Connection::open(db).unwrap();
                conn.execute(
                    "UPDATE jobs SET state = '{\"x\":1}', version = version + 1 WHERE id = ?1",
                    [job],
                )
                .unwrap();
                (job, broke(), P)
            },
            want: |e| matches!(e, StoreError::BadState { .. }),
        },
    ]
}

#[test]
fn refused_events_write_nothing_and_notify_nobody() {
    let dir = temp_dir("apply-refused");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    let rx = h.subscribe().unwrap();
    let healthy = running(&h);
    let mut jobs = std::collections::BTreeMap::new();
    for case in cases() {
        let (job, event, actor) = (case.setup)(&h, &db);
        jobs.insert(case.name, job);
        while rx.try_recv().is_ok() {}
        let before = dump(&db);
        let err = send(&h, job, event, actor).unwrap_err();
        assert!((case.want)(&err), "{}：拿到的是 {err:?}", case.name);
        assert_eq!(dump(&db), before, "{}：被拒絕卻寫了東西", case.name);
        assert!(rx.try_recv().is_err(), "{}：被拒絕卻發了通知", case.name);
        println!("{}：{err}", case.name);
    }
    // 先放棄後回報：工作是取消。
    let reader = Reader::open(&db).unwrap();
    let kept = readable(reader.job(jobs["先放棄後回報"]).unwrap().unwrap()).row;
    assert_eq!(kept.job.status, Status::Cancelled);
    // 寫入的執行緒沒倒：送一件正常的事給別件工作照常成功。
    let ok = send(&h, healthy, passed(1, Some(Vec::new())), P).unwrap();
    assert_eq!(ok.version, 2);
}

#[test]
fn the_file_refuses_a_job_write_that_skips_the_version() {
    let dir = temp_dir("apply-trigger");
    let db = dir.join("foreman.db");
    {
        let writer = Writer::open(&db, ticking_clock()).unwrap();
        writer
            .handle()
            .open_job(started_walk_job("一件", true))
            .unwrap();
    }
    let conn = Connection::open(&db).unwrap();
    for sql in [
        "UPDATE jobs SET title = '改名' WHERE id = 1",
        "UPDATE jobs SET title = '改名', version = version + 2 WHERE id = 1",
    ] {
        let err = conn.execute(sql, []).unwrap_err();
        let code = err.sqlite_error().map(|e| e.extended_code);
        assert_eq!(
            code,
            Some(rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER),
            "{sql}：{err}"
        );
        println!("{sql} → 被擋：{err}");
    }
    let changed = conn
        .execute(
            "UPDATE jobs SET title = '改名', version = version + 1 WHERE id = 1",
            [],
        )
        .unwrap();
    assert_eq!(changed, 1, "加一的對照組要成功");
}

#[test]
fn a_broken_file_is_not_reported_as_a_stale_screen() {
    // 版本號對不上、而且讀資料檔本身出錯：照實回資料庫的錯，不說成畫面過期（重新整理也沒用）。
    let dir = temp_dir("apply-db-error");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    let job = running(&h);
    let conn = Connection::open(&db).unwrap();
    // 先關外鍵（jobs 指著 snapshots），才刪得掉。
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    conn.execute("DROP TABLE snapshots", []).unwrap();
    for seen in [0, 1] {
        let err = send(&h, job, broke(), Actor::Web { seen }).unwrap_err();
        assert!(
            matches!(err, StoreError::Db(_)),
            "帶第 {seen} 版：拿到的是 {err:?}"
        );
    }
}

/// 示意圖已經放在第 n 版的位置才記帳（巡查先放檔）：送來的版號不是現有最大版號加 1 就整筆拒絕，
/// 工作不往下走、不記一版找不到圖的；對的版號照記。
#[test]
fn a_drawing_placed_under_the_wrong_version_is_refused_whole() {
    use foreman::store::Act;
    use foreman::store::said::{Gave, Image, Said};
    let dir = temp_dir("apply-mockup-n");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    let job = running(&h);
    let drawn = |n: i64| {
        let image = Image {
            name: "phone.png".to_string(),
            sha: "a".repeat(64),
            w: 390,
            h: 844,
        };
        Act {
            said: Some(Said::Gave(Gave {
                mockups: vec![image],
                mockup_n: Some(n),
                ..Gave::default()
            })),
            ..Act::new(job, passed(1, Some(Vec::new())), P)
        }
    };
    let err = h.apply(drawn(2)).unwrap_err();
    assert!(err.to_string().contains("第 2 版"), "{err}");
    let conn = Connection::open(&db).unwrap();
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(count("SELECT count(*) FROM mockups"), 0);
    assert_eq!(row(&conn, job).0, 1, "工作沒往下走");
    h.apply(drawn(1)).unwrap();
    assert_eq!(count("SELECT n FROM mockups WHERE job_id = 1"), 1);
}

/// 示意圖之後又拍了改完的畫面，兩種共用版號：看示意圖那關比的、之後的 AI 拿到的都是示意圖那一版；
/// 下一批圖的版號看全部。照 `gives` 記是哪一種，不看 AI 說的。
#[test]
fn ui_shots_do_not_replace_the_drawing_you_agree_to() {
    use foreman::store::said::{Gave, Image, Said};
    use foreman::store::{Act, Check};
    const T: &str = "format = 9\nname = \"t\"\ntitle = \"t\"\n\
        [[step]]\nid = \"draw\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"mockup\"]\n\
        [[step]]\nid = \"shots\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"shots\"]\n\
        [[step]]\nid = \"look\"\nkind = \"gate\"\ntitle = \"看示意圖\"\nask = \"mockup\"\nreject_to = \"draw\"\n";
    let dir = temp_dir("apply-shots-kind");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    let read = |_: &str| Ok("照做。".to_string());
    let snapshot = foreman_core::snapshot::freeze(T, &read).unwrap().0;
    let job = h
        .open_job(NewJob {
            snapshot,
            given: Default::default(),
            ..store_common::new_job("改畫面")
        })
        .unwrap();
    store_common::bring_in_and_start(&h, job);
    let give = |run: u64, c: char| {
        let image = Image {
            name: "phone.png".to_string(),
            sha: c.to_string().repeat(64),
            w: 390,
            h: 844,
        };
        let gave = Gave {
            mockups: vec![image],
            mockup_n: Some(run as i64),
            ..Gave::default()
        };
        h.apply(Act {
            said: Some(Said::Gave(gave)),
            ..Act::new(job, passed(run, None), P)
        })
        .unwrap();
    };
    give(1, 'a');
    give(2, 'b');
    let conn = Connection::open(&db).unwrap();
    let rows: Vec<(i64, String, String)> = conn
        .prepare("SELECT n, kind, sha FROM mockups ORDER BY n")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let kinds: Vec<(i64, &str)> = rows.iter().map(|r| (r.0, r.1.as_str())).collect();
    assert_eq!(kinds, [(1, "mockup"), (2, "shots")]);
    let r = foreman::store::read::Reader::open(&db).unwrap();
    assert_eq!(r.latest_mockup(job).unwrap().unwrap().0, 1);
    assert_eq!(r.latest_shots(job).unwrap().unwrap().0, 2);
    assert_eq!(r.next_mockup_n(job).unwrap(), 3);
    let (_, side) = foreman::web::data::for_press(&r, job, store_common::NOW)
        .unwrap()
        .unwrap();
    assert_eq!(side.mockup.unwrap().n, 1);
    assert_eq!(side.shots.unwrap().n, 2);

    let press = |row: &(i64, String, String)| {
        let seen = store_common::readable(r.job(job).unwrap().unwrap())
            .row
            .version;
        let check = Check::Mockup {
            n: row.0,
            sha: row.2.clone(),
        };
        h.apply(Act {
            check: Some(check),
            ..Act::new(job, Event::Approve { run: 3 }, Actor::Web { seen })
        })
    };
    assert!(
        matches!(press(&rows[1]), Err(StoreError::Stale { .. })),
        "帶截圖那一版不算看過示意圖"
    );
    press(&rows[0]).unwrap();
}
