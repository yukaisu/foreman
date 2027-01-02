//! 步驟表的版本登記：發布現行版、試用版、轉正、取消試用的規則，開工作要用登記的版本，子工作用現行版。
//!
//! 邊界：發布與開工作的規則直接對寫入的執行緒送（`Handle`），在暫存資料夾開真的資料檔；
//! 子工作那幾支起真的巡查（`Engine`，同一個行程、程式格子用假的對外動作）；
//! 指令那幾支起編好的執行檔，用 repo 裡的 `examples/tables/demo-gates.toml` 與它的下一版 `next/demo-gates.toml`。
//! 1. 發布的六種情況各一支（沒登記、跟現行版一樣、跟試用版一樣、其他，帶不帶 `trial`），每次有記的都留紀錄
//!    （表名、第幾版、做了什麼、原因、是誰），沒記的不佔號；退回舊內容重發拿回原本的號碼。
//! 2. 開工作：表名發布過之後，用的那份要等於現行版或試用版，不然整筆不寫（`NotPublished`）——
//!    拿掉 `writer.rs` 的 `check_published` 這支紅；從沒發布過的表名照以前，同名不同內容也開得成。
//! 3. 子工作：表名發布過用現行版（資料夾的檔改過也一樣）、沒發布過照讀資料夾的檔；寫入時剛好有人發布，
//!    這一輪記一筆錯、下一輪照新的現行版開成；現行版的凍結內容讀不回來，大工作停下等你、不一直重試。
//! 4. 改版列清單（`old_unfinished`）：舊版還沒結束的工作配得到自己的版號，帶不帶工作單號碼都一樣。
//!    整條改版的測試，沒改到改版程式時小檢查不跑；這支改到存資料的程式就跑：工作那張表加了欄、版號讀到別欄，這支紅。
//! 5. 指令：`table publish／drop-trial／list`、`job new <表名> [--trial]` 印的字與結束碼。
//!
//! 保護不到：控制程式開著時走通道（`cli_job_inbox.rs` 的「table_commands」那支）；
//! 100 件舊工作照舊版走完（`stuck_hundred.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{at, log_path, status, tables_dir};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Engine, NoHand, Store};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Act, Applied, Brief, By, DropTrial, EffectId, MoveAct, NewJob, OpenChildren, Opened, Opening,
    Publish, PublishOutcome, Published, Read, StoreError, TableRefusal, Words,
};
use foreman::store::{UpgradeDone, UpgradeWrite};
use foreman_core::decide::Status;
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::FileError;
use rusqlite::Connection;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use store_common::{WALK, clock, dump, new_child, snapshot_of, temp_dir, ticking_clock, walk_job};

fn why(s: &str) -> Words {
    Words::new(s).unwrap()
}

fn publish(h: &Handle, snap: &Snapshot, trial: bool) -> Result<Published, StoreError> {
    h.publish_table(
        Publish {
            snapshot: snap.clone(),
            trial,
            why: why("測試"),
        },
        By::Cli,
    )
}

/// `walk` 表的第 n 份內容（提示詞不同就是另一份）。
fn walk(n: u32) -> Snapshot {
    snapshot_of(WALK, &format!("第 {n} 份提示詞"))
}

fn open_with(h: &Handle, snap: &Snapshot) -> Result<i64, StoreError> {
    h.open_job(NewJob {
        snapshot: snap.clone(),
        ..walk_job("試", true)
    })
}

/// 每筆發布紀錄：（表名, 第幾版, 做了什麼, 原因, 是誰）。
fn records(db: &Path) -> Vec<(String, i64, String, String, String)> {
    Connection::open(db)
        .unwrap()
        .prepare("SELECT name, version, role, why, actor FROM table_publishes ORDER BY id")
        .unwrap()
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn state(db: &Path) -> Option<(i64, Option<i64>)> {
    Reader::open(db).unwrap().table_state("walk").unwrap()
}

fn setup(name: &str) -> (PathBuf, Writer) {
    let db = temp_dir(name).join("foreman.db");
    let writer = Writer::open(&db, clock()).unwrap();
    (db, writer)
}

#[test]
fn publishing_follows_the_table_of_cases_and_records_each_change() {
    let (db, writer) = setup("tv-publish");
    let h = writer.handle();

    // 沒登記過就發試用版：不收，什麼都沒記、也不佔號。
    let before = dump(&db);
    let e = publish(&h, &walk(1), true).unwrap_err();
    assert_eq!(
        e,
        StoreError::Table {
            name: "walk".to_string(),
            why: TableRefusal::NoCurrent
        }
    );
    assert_eq!(dump(&db), before, "不收的發布寫了東西");

    // 第一次發布：成為現行版第 1 版。
    let p = publish(&h, &walk(1), false).unwrap();
    assert_eq!(
        (p.version, p.outcome),
        (1, PublishOutcome::Current { replaced: None })
    );
    // 跟現行版一樣：不帶 trial 回「一樣」、不記；帶 trial 不收。
    let p = publish(&h, &walk(1), false).unwrap();
    assert_eq!((p.version, p.outcome), (1, PublishOutcome::SameAsCurrent));
    let e = publish(&h, &walk(1), true).unwrap_err();
    assert!(matches!(
        e,
        StoreError::Table {
            why: TableRefusal::TrialIsCurrent,
            ..
        }
    ));
    // 其他、帶 trial：成為試用版第 2 版，現行版不動。
    let p = publish(&h, &walk(2), true).unwrap();
    assert_eq!(
        (p.version, p.outcome),
        (
            2,
            PublishOutcome::Trial {
                current: 1,
                replaced: None
            }
        )
    );
    assert_eq!(state(&db), Some((1, Some(2))));
    // 跟試用版一樣再帶 trial：回「一樣」、不記。
    let p = publish(&h, &walk(2), true).unwrap();
    assert_eq!(
        (p.version, p.outcome),
        (2, PublishOutcome::SameAsTrial { current: 1 })
    );
    // 另一份帶 trial：蓋掉試用版，號碼是下一號（沒記的那幾次不佔號）。
    let p = publish(&h, &walk(3), true).unwrap();
    assert_eq!(
        (p.version, p.outcome),
        (
            3,
            PublishOutcome::Trial {
                current: 1,
                replaced: Some(2)
            }
        )
    );
    // 其他、不帶 trial：現行換成它，試用版留著。
    let p = publish(&h, &walk(4), false).unwrap();
    assert_eq!(
        (p.version, p.outcome),
        (4, PublishOutcome::Current { replaced: Some(1) })
    );
    assert_eq!(state(&db), Some((4, Some(3))));
    // 跟試用版一樣、不帶 trial：轉正，試用清空。
    let p = publish(&h, &walk(3), false).unwrap();
    assert_eq!(
        (p.version, p.outcome),
        (3, PublishOutcome::Promoted { replaced: 4 })
    );
    assert_eq!(state(&db), Some((3, None)));
    // 退回舊內容重發：拿回原本的號碼，不發新號。
    let p = publish(&h, &walk(1), false).unwrap();
    assert_eq!(
        (p.version, p.outcome),
        (1, PublishOutcome::Current { replaced: Some(3) })
    );
    // 取消試用：沒有試用版不收；有就清掉並記一筆。
    let drop = |by| {
        h.drop_trial(
            DropTrial {
                name: "walk".to_string(),
                why: why("不試了"),
            },
            by,
        )
    };
    assert!(matches!(
        drop(By::Web).unwrap_err(),
        StoreError::Table {
            why: TableRefusal::NoTrial,
            ..
        }
    ));
    publish(&h, &walk(2), true).unwrap();
    let d = drop(By::Web).unwrap();
    assert_eq!((d.dropped, d.current), (2, 1));
    assert_eq!(state(&db), Some((1, None)));

    let r = |v: i64, role: &str, why: &str, by: &str| {
        (
            "walk".to_string(),
            v,
            role.to_string(),
            why.to_string(),
            by.to_string(),
        )
    };
    assert_eq!(
        records(&db),
        vec![
            r(1, "current", "測試", "cli"),
            r(2, "trial", "測試", "cli"),
            r(3, "trial", "測試", "cli"),
            r(4, "current", "測試", "cli"),
            r(3, "current", "測試", "cli"),
            r(1, "current", "測試", "cli"),
            r(2, "trial", "測試", "cli"),
            r(2, "drop_trial", "不試了", "web"),
        ]
    );
    let versions: i64 = Connection::open(&db)
        .unwrap()
        .query_row("SELECT count(*) FROM table_versions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(versions, 4, "四份不同內容，就四個號碼");
}

#[test]
fn a_broken_snapshot_is_not_published() {
    let (db, writer) = setup("tv-bad-snapshot");
    let mut snap = walk(1);
    snap.fingerprint = "0".repeat(64);
    let before = dump(&db);
    let e = publish(&writer.handle(), &snap, false).unwrap_err();
    assert!(matches!(e, StoreError::BadSnapshot(_)), "{e:?}");
    assert_eq!(dump(&db), before);
}

#[test]
fn content_that_was_not_published_does_not_open() {
    let (db, writer) = setup("tv-open");
    let h = writer.handle();
    // 從沒發布過的表名：照以前，同名不同內容都開得成。
    open_with(&h, &walk(1)).unwrap();
    open_with(&h, &walk(2)).unwrap();

    publish(&h, &walk(1), false).unwrap();
    publish(&h, &walk(2), true).unwrap();
    // 現行版、試用版都開得成。
    open_with(&h, &walk(1)).unwrap();
    open_with(&h, &walk(2)).unwrap();
    // 沒發布過的內容：整筆不寫。
    let before = dump(&db);
    let e = open_with(&h, &walk(9)).unwrap_err();
    assert_eq!(
        e,
        StoreError::NotPublished {
            name: "walk".to_string(),
            this: None,
            current: 1,
            trial: Some(2),
        }
    );
    assert_eq!(dump(&db), before, "沒發布的內容寫了東西");
    // 讀到之後版本剛好換掉：拿舊的現行版開，回 NotPublished 並說它是第幾版。
    publish(&h, &walk(3), false).unwrap();
    let e = open_with(&h, &walk(1)).unwrap_err();
    assert!(
        matches!(
            e,
            StoreError::NotPublished {
                this: Some(1),
                current: 3,
                ..
            }
        ),
        "{e:?}"
    );
    assert!(e.to_string().contains("這份是表第 1 版"), "{e}");
}

#[test]
fn old_unfinished_pairs_each_job_with_its_table_version() {
    let (db, writer) = setup("tv-old-unfinished");
    let h = writer.handle();
    publish(&h, &walk(1), false).unwrap();
    let plain = open_with(&h, &walk(1)).unwrap();
    // 單號故意不等於任何版號：讀到隔壁欄就對不上。
    let with_issue = h
        .open_job(NewJob {
            snapshot: walk(1),
            brief: Brief {
                issue: Some(77),
                ..Brief::default()
            },
            ..walk_job("帶單號", true)
        })
        .unwrap();
    publish(&h, &walk(2), false).unwrap();
    let second = open_with(&h, &walk(2)).unwrap();

    let old = |keep: &[i64]| -> Vec<(i64, i64, Option<i64>)> {
        let got = Reader::open(&db).unwrap().old_unfinished("walk", keep);
        (got.unwrap().into_iter())
            .map(|(v, read)| match read {
                Read::Ok(x) => (v, x.row.id, x.row.issue),
                Read::Unreadable(u) => panic!("工作 {} 讀不出來：{}", u.id, u.error),
            })
            .collect()
    };
    assert_eq!(old(&[2]), [(1, plain, None), (1, with_issue, Some(77))]);
    assert_eq!(old(&[1]), [(2, second, None)]);
}

#[test]
fn children_only_take_the_current_version() {
    let (db, writer) = setup("tv-children-store");
    let h = writer.handle();
    let (parent, run, effect) = store_common::to_children(&h, &db, "大工作");
    // `new_child` 用的是 walk 表、提示詞「子工作的提示詞」。登記另一份成現行版、它成試用版：子工作不准用試用版。
    let kid = new_child("子");
    publish(&h, &walk(1), false).unwrap();
    publish(&h, &kid.snapshot, true).unwrap();
    let req = OpenChildren {
        effect,
        parent,
        run,
        children: vec![kid.clone()],
    };
    let e = h.open_children(req.clone()).unwrap_err();
    assert!(
        matches!(e, StoreError::NotPublished { this: Some(2), .. }),
        "{e:?}"
    );
    // 轉正之後開得成。
    publish(&h, &kid.snapshot, false).unwrap();
    assert!(matches!(
        h.open_children(req).unwrap(),
        Opened::Opened(ids) if ids.len() == 1
    ));
}

// ---- 子工作：真的巡查 ----

/// 大工作：交清單的程式格子 → 開子工作 → 程式格子。
const BIG: &str = r#"title = "大工作"
name = "big"
format = 1

[[step]]
id = "list"
kind = "program"
action = "fake-facts"
script = "big.json"

[[step]]
id = "kids"
kind = "children"
from = "list"

[[step]]
id = "end"
kind = "program"
action = "fake-external"
"#;

/// 子工作的表第 1 版：一格程式。
const LEAF1: &str = r#"title = "葉"
name = "leaf"
format = 1

[[step]]
id = "leaf-a"
kind = "program"
action = "fake-external"
"#;

/// 子工作的表第 2 版：多一格。
const LEAF2: &str = r#"title = "葉"
name = "leaf"
format = 2

[[step]]
id = "leaf-a"
kind = "program"
action = "fake-external"
progress = "implement"

[[step]]
id = "leaf-extra"
kind = "program"
action = "fake-external"
progress = "review"
"#;

fn frozen(table: &str) -> Snapshot {
    freeze(table, &|_| Err(FileError::Missing)).unwrap().0
}

fn big_job() -> NewJob {
    let list = r#"{"children":[{"table":"leaf","title":"葉","facts":{}}]}"#;
    let read = move |path: &str| {
        if path == "big.json" {
            Ok(list.to_string())
        } else {
            Err(FileError::Missing)
        }
    };
    NewJob {
        stream: None,
        project: "foreman".to_string(),
        title: "大工作".to_string(),
        snapshot: freeze(BIG, &read).unwrap().0,
        given: BTreeMap::new(),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        opening: Opening::StartNow,
        by: By::Program,
        brief: Default::default(),
    }
}

/// 資料檔寫入；`race` 有值時，第一次開子工作之前先把它發布成現行版（演「讀到之後剛好有人發布」）。
struct Racing {
    inner: Handle,
    race: RefCell<Option<Snapshot>>,
}

impl Store for Racing {
    fn apply(&self, act: Act) -> Result<Applied, StoreError> {
        self.inner.apply(act)
    }
    fn mark_done(&self, effect: EffectId) -> Result<(), StoreError> {
        self.inner.mark_done(effect)
    }
    fn open_children(&self, req: OpenChildren) -> Result<Opened, StoreError> {
        if let Some(snap) = self.race.borrow_mut().take() {
            publish(&self.inner, &snap, false).unwrap();
        }
        self.inner.open_children(req)
    }
    fn move_job(&self, act: MoveAct) -> Result<Applied, StoreError> {
        self.inner.move_job(act)
    }
    fn upgrade(&self, _: UpgradeWrite) -> Result<UpgradeDone, StoreError> {
        Err(StoreError::Db("這支測試不走改版工作".to_string()))
    }
    fn flush(&self) -> Result<(), StoreError> {
        self.inner.flush()
    }
    fn flush_soon(&self) {
        self.inner.flush_soon();
    }
    fn held(&self, w: foreman::store::HeldWrite) -> Result<foreman::store::HeldDone, StoreError> {
        self.inner.held(w)
    }
    fn question(
        &self,
        w: foreman::store::QuestionWrite,
    ) -> Result<foreman::store::QuestionDone, StoreError> {
        self.inner.question(w)
    }
    fn wait(&self, w: foreman::store::WaitWrite) -> Result<foreman::store::WaitDone, StoreError> {
        self.inner.wait(w)
    }
    fn open_ask(
        &self,
        job: foreman::store::JobId,
        table: foreman_core::snapshot::Snapshot,
    ) -> Result<Option<foreman::store::JobId>, StoreError> {
        self.inner.open_ask(job, table)
    }
    fn leftover(
        &self,
        w: foreman::store::LeftoverWrite,
    ) -> Result<foreman::store::LeftoverDone, StoreError> {
        self.inner.leftover(w)
    }
}

/// 起一份巡查跑到大工作做完，回（子工作的指紋, 巡查記下的錯）。資料夾裡的 `leaf.toml` 是 `folder`；
/// `published` 先發布成現行版；`race` 見 `Racing`。
fn run_big(
    name: &str,
    folder: &str,
    published: Option<&str>,
    race: Option<&str>,
) -> (String, Vec<String>) {
    let db = temp_dir(name).join("foreman.db");
    std::fs::create_dir_all(tables_dir(&db)).unwrap();
    std::fs::write(tables_dir(&db).join("leaf.toml"), folder).unwrap();
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    if let Some(t) = published {
        publish(&h, &frozen(t), false).unwrap();
    }
    let job = h.open_job(big_job()).unwrap();
    let store = Racing {
        inner: h,
        race: RefCell::new(race.map(frozen)),
    };
    let mut engine = Engine::new(
        store,
        Reader::open(&db).unwrap(),
        NoHand,
        AppendLog::new(log_path(&db)),
        tables_dir(&db),
    );
    let mut errors = Vec::new();
    for n in 0..50 {
        if status(&db, job) == Status::Done {
            break;
        }
        errors.extend(engine.tick(at(n)).unwrap().errors);
    }
    assert_eq!(status(&db, job), Status::Done, "大工作沒走完：{errors:?}");
    let reader = Reader::open(&db).unwrap();
    let kid = reader
        .jobs()
        .unwrap()
        .into_iter()
        .map(store_common::readable)
        .find(|r| r.row.parent.is_some())
        .expect("沒開出子工作");
    (kid.row.fingerprint, errors)
}

#[test]
fn a_published_child_table_wins_over_the_file_in_the_folder() {
    // 發布過第 1 版、資料夾的檔換成第 2 版但沒發布：子工作照第 1 版。拿掉巡查「先用現行版」這支紅。
    let (fp, errors) = run_big("tv-kid-published", LEAF2, Some(LEAF1), None);
    assert_eq!(fp, frozen(LEAF1).fingerprint);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn an_unpublished_child_table_is_read_from_the_folder() {
    let (fp, errors) = run_big("tv-kid-folder", LEAF2, None, None);
    assert_eq!(fp, frozen(LEAF2).fingerprint);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn a_publish_between_reading_and_writing_retries_next_round() {
    // 巡查讀到第 1 版、送出前有人把第 2 版發布成現行版：這一輪記一筆錯，下一輪照第 2 版開成。
    let (fp, errors) = run_big("tv-kid-race", LEAF1, Some(LEAF1), Some(LEAF2));
    assert_eq!(fp, frozen(LEAF2).fingerprint);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("不是現行版也不是試用版"), "{errors:?}");
}

#[test]
fn a_published_child_table_that_does_not_read_back_stops_the_parent() {
    // 登記的現行版凍結內容壞了：重試結果不會變，大工作停下等你、原因寫哪一件哪張表，不一直重試。
    let db = temp_dir("tv-kid-broken").join("foreman.db");
    std::fs::create_dir_all(tables_dir(&db)).unwrap();
    std::fs::write(tables_dir(&db).join("leaf.toml"), LEAF1).unwrap();
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    publish(&h, &frozen(LEAF1), false).unwrap();
    Connection::open(&db)
        .unwrap()
        .execute(
            "UPDATE snapshots SET body = CAST('壞掉了' AS BLOB) WHERE fingerprint = ?1",
            [frozen(LEAF1).fingerprint],
        )
        .unwrap();
    let job = h.open_job(big_job()).unwrap();
    let mut engine = Engine::new(
        h,
        Reader::open(&db).unwrap(),
        NoHand,
        AppendLog::new(log_path(&db)),
        tables_dir(&db),
    );
    for n in 0..10 {
        engine.tick(at(n)).unwrap();
    }
    match status(&db, job) {
        Status::WaitingYou {
            why: foreman_core::decide::Why::Broken { reason, .. },
            ..
        } => assert!(
            reason.contains("第 1 件的表 leaf") && reason.contains("讀不回來"),
            "{reason}"
        ),
        other => panic!("大工作應該停在沒做完，拿到 {other:?}"),
    }
}

// ---- 指令 ----

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables")
}

struct Cli {
    db: PathBuf,
    home: PathBuf,
}

impl Cli {
    fn new(name: &str) -> Cli {
        let home = temp_dir(name);
        Cli {
            db: home.join("t.db"),
            home,
        }
    }

    fn run(&self, args: &[&str]) -> (Option<i32>, String, String) {
        self.run_as("person", args)
    }

    /// 當成 `who` 下指令（開發版的「當成誰」）。
    fn run_as(&self, who: &str, args: &[&str]) -> (Option<i32>, String, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(args)
            .env("FOREMAN_TEST_AS", who)
            .arg("--db")
            .arg(&self.db)
            .env("HOME", &self.home)
            .env_remove("XDG_DATA_HOME")
            .output()
            .unwrap();
        (
            o.status.code(),
            String::from_utf8(o.stdout).unwrap(),
            String::from_utf8(o.stderr).unwrap(),
        )
    }
}

#[test]
fn table_commands_print_what_happened() {
    let c = Cli::new("tv-cli");
    let v1 = examples().join("demo-gates.toml");
    let v2 = examples().join("next/demo-gates.toml");
    let (v1, v2) = (v1.to_str().unwrap(), v2.to_str().unwrap());
    let new = |table: &str, extra: &[&str]| {
        let mut args = vec![
            "job",
            "new",
            table,
            "--project",
            "p",
            "--title",
            "試",
            "--given",
            "extra=false",
        ];
        args.extend(extra);
        c.run(&args)
    };

    // 還沒有資料檔：list 說沒有，用表名開說沒發布過。
    let (code, out, _) = c.run(&["table", "list"]);
    assert_eq!(
        (code, out.trim()),
        (Some(0), "還沒有發布過的步驟表（資料檔還沒建）")
    );
    let (code, out, _) = new("demo-gates", &[]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("demo-gates 這張表沒發布過"), "{out}");

    let (code, out, _) = c.run(&["table", "publish", v1, "--why", "第一版"]);
    assert_eq!(
        (code, out.trim()),
        (
            Some(0),
            "發布了：demo-gates 表第 1 版（格式 1，3 格），現在是現行版"
        )
    );
    // 試用版還沒有：--trial 用表名開不了。
    let (code, out, _) = new("demo-gates", &["--trial"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains("demo-gates 沒有試用版（現行版是表第 1 版）"),
        "{out}"
    );

    let (code, out, _) = c.run(&["table", "publish", v2, "--why", "關卡標上種類", "--trial"]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(
        out.trim(),
        "發布了：demo-gates 表第 2 版（格式 2，3 格），現在是試用版；新工作照舊用第 1 版，開工作加 --trial 才用第 2 版"
    );
    let (code, out, _) = new("demo-gates", &[]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.starts_with("開好了：工作 1「試」，用 demo-gates 表第 1 版，"),
        "{out}"
    );
    let (code, out, _) = new("demo-gates", &["--trial"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.starts_with("開好了：工作 2「試」，用 demo-gates 表第 2 版（試用版），"),
        "{out}"
    );
    // 給檔案、內容等於試用版：照試用版開，印出是試用版。
    let (code, out, _) = new(v2, &[]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("用 demo-gates 表第 2 版（試用版）"), "{out}");
    // 給檔案、內容等於現行版：照開，不多印版本。
    let (code, out, _) = new(v1, &[]);
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains("表第"), "{out}");
    // --trial 配檔案：參數打錯。
    let (code, _, err) = new(v1, &["--trial"]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("--trial 只配表名"), "{err}");

    let (code, out, _) = c.run(&["table", "list"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        out.trim(),
        "demo-gates  現行版 表第 1 版（格式 1）還沒結束 2 件 · 試用版 表第 2 版（格式 2）還沒結束 2 件"
    );

    // 轉正：試用版那份不帶 --trial 再發一次。
    let (code, out, _) = c.run(&["table", "publish", v2, "--why", "試用沒問題"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        out.trim(),
        format!(
            "發布了：demo-gates 表第 2 版，從試用版轉成現行版\n\
             用舊版、還沒結束的工作 2 件，照舊版走；沒開改版工作：改版用的表還沒發布過，\
             先 {} table publish --shipped upgrade --why <原因> --db {}，之後發布新版才會開",
            env!("CARGO_BIN_EXE_foreman"),
            c.db.display()
        )
    );
    let (_, out, _) = c.run(&["job", "show", "1"]);
    assert!(
        out.contains("步驟表 demo-gates 表第 1 版（現行是第 2 版）"),
        "{out}"
    );
    let (_, out, _) = c.run(&["job", "show", "2"]);
    assert!(
        out.contains("步驟表 demo-gates 表第 2 版（現行版）"),
        "{out}"
    );
    // 再發一次一樣的：沒有變。
    let (code, out, _) = c.run(&["table", "publish", v2, "--why", "再發"]);
    assert_eq!(
        (code, out.trim()),
        (
            Some(0),
            "沒有變：這份跟 demo-gates 的現行版（表第 2 版）一樣，沒有多記一版"
        )
    );
    // 舊版的檔：不開，說它是第 1 版。
    let (code, out, _) = new(v1, &[]);
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains("demo-gates 這份是表第 1 版，不是現行版也不是試用版"),
        "{out}"
    );
    // 沒有試用版可取消。
    let (code, out, _) = c.run(&["table", "drop-trial", "demo-gates", "--why", "x"]);
    assert_eq!(
        (code, out.trim()),
        (Some(1), "沒有照做：demo-gates 沒有試用版")
    );
}

#[test]
fn table_commands_refuse_bad_arguments() {
    let c = Cli::new("tv-cli-args");
    let v1 = examples().join("demo-gates.toml");
    let v1 = v1.to_str().unwrap();
    for (args, words) in [
        (vec!["table", "publish", v1], "要給 --why"),
        (
            vec!["table", "publish", v1, "--why", "  "],
            "--why 不能是空白",
        ),
        (
            vec!["table", "publish", "--why", "x"],
            "後面要接步驟表檔的路徑",
        ),
        (vec!["table", "list", "--why", "x"], "不收 --why"),
        (
            vec!["table", "drop-trial", "../x", "--why", "x"],
            "要接表名",
        ),
        (
            vec!["table", "drop-trial", "a", "--trial", "--why", "x"],
            "不收 --trial",
        ),
    ] {
        let (code, _, err) = c.run(&args);
        assert_eq!(code, Some(2), "{args:?}：{err}");
        assert!(err.contains(words), "{args:?}：{err}");
    }
    // 表本身不合格：列問題、結束碼 1，資料檔沒建。
    let bad = c.home.join("bad.toml");
    std::fs::write(&bad, "format = 19\nname = \"x\"\ntitle = \"x\"\n").unwrap();
    let (code, out, _) = c.run(&["table", "publish", bad.to_str().unwrap(), "--why", "x"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("只讀得懂格式 1、2、3、4、5、6、7、8"), "{out}");
    assert!(!c.db.exists(), "表不合格還建了資料檔");
}

/// 發布新版時交代停下的話誰來看：編輯器裡的 AI 發布的，叫它自己接著看；你在終端機發布的，教你叫它看、或在首頁選。
#[test]
fn publishing_says_who_looks_when_the_upgrade_stops() {
    let old = examples().join("demo-gates.toml");
    let new = examples().join("next/demo-gates.toml");
    let (old, new) = (old.to_str().unwrap(), new.to_str().unwrap());
    for (who, look) in [
        ("editor", "編輯器裡的 AI 用這行看、替你選、核准"),
        ("person", "叫編輯器裡的 AI 看這行，或在首頁自己選"),
    ] {
        let c = Cli::new(&format!("tv-look-{who}"));
        let ok = |args: &[&str]| {
            let (code, out, err) = c.run_as(who, args);
            assert_eq!(code, Some(0), "{who} {args:?}：{out}{err}");
            out
        };
        ok(&[
            "table",
            "publish",
            "--shipped",
            "upgrade",
            "--why",
            "改版用",
        ]);
        ok(&["table", "publish", old, "--why", "第一版"]);
        let job = ["--project", "p", "--title", "試", "--given", "extra=false"];
        ok(&[&["job", "new", "demo-gates"][..], &job[..]].concat());
        let out = ok(&["table", "publish", new, "--why", "關卡標上種類"]);
        let want = format!(
            "用舊版、還沒結束的工作 1 件：開了改版工作 2，AI 會逐件判斷怎麼換，換完通知你；\
             有拿不準的會停下，{look}：foreman upgrade show 2 --db {}",
            c.db.display()
        );
        assert_eq!(out.lines().nth(1), Some(want.as_str()), "{who}：{out}");
    }
}

/// 改版工作認不出主線：整次發布不算、印要先下哪道指令；對好再發一次，改版照開。吞掉照發的話，同一份再發算沒變，永遠不會補開。
#[test]
fn a_publish_whose_upgrade_has_no_mainline_does_not_count() {
    let c = Cli::new("tv-line");
    let old = examples().join("demo-gates.toml");
    let new = examples().join("next/demo-gates.toml");
    let run = |args: &[&str], want: i32| {
        let (code, out, err) = c.run(args);
        assert_eq!(code, Some(want), "{args:?}：{out}{err}");
        out
    };
    let publish = |what: &[&str], want| {
        let why = ["--why", "改版"];
        run(&[&["table", "publish"], what, &why].concat(), want)
    };
    publish(&["--shipped", "upgrade"], 0);
    publish(&[old.to_str().unwrap()], 0);
    let job = ["--project", "p", "--title", "試", "--given", "extra=false"];
    run(&[&["job", "new", "demo-gates"][..], &job].concat(), 0);
    run(&["mainline", "set", "工具線"], 0);
    let before = dump(&c.db);
    let out = publish(&[new.to_str().unwrap()], 1);
    let want = format!(
        "沒有照做：專案「foreman」尚未對應主線。先 foreman mainline set <主線> --project foreman --db {}，再下一次\n",
        c.db.display()
    );
    assert_eq!(out, want);
    assert_eq!(dump(&c.db), before, "說沒有照做卻寫了東西");
    run(&["mainline", "set", "工具線", "--project", "foreman"], 0);
    let out = publish(&[new.to_str().unwrap()], 0);
    assert!(out.contains("開了改版工作 2"), "{out}");
}
