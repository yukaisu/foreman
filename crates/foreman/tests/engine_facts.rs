//! 假動作 `fake-facts`：照格子 `script` 指的小檔（JSON）交回資料與子工作清單，給測試用。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒，巡查領程式格子那筆；腳本的內容在開工作時凍結。
//! 1. 腳本寫的資料與清單照抄交回：工作記下資料、清單，那一次執行記的交回內容一樣。
//! 2. 沒寫 `script` 等於空的 `{}`：不交資料、不交清單，表沒要就走完。
//! 3. 腳本寫壞了（JSON 壞掉、多了別的鍵）：停下等你，原因寫哪個檔讀不懂。
//!
//! 保護不到：交的跟表對不上（少交、多交）由 `decide` 判，測試在 foreman-core；清單真的開出子工作在 `engine_children.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{ScriptHand, at, log_path, say, status, tables_dir};
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{By, JobId, NewJob, Opening, Read};
use foreman_core::decide::{ChildSpec, Status, Why};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::{FileError, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use store_common::{temp_dir, ticking_clock};

/// 程式格子（`fake-facts`，腳本 s.json，算 `n`）→ 開子工作（清單從第 0 格來）。
const FACTS: &str = r#"title = "交資料與清單"
name = "facts"
format = 1

[facts.n]
type = "int"
set_by = "q"

[[step]]
id = "q"
kind = "program"
action = "fake-facts"
script = "s.json"
sets = ["n"]

[[step]]
id = "kids"
kind = "children"
from = "q"
"#;

/// 一格沒寫腳本的 `fake-facts`。
const BARE: &str = r#"title = "沒寫腳本"
name = "bare"
format = 1

[[step]]
id = "q"
kind = "program"
action = "fake-facts"
"#;

/// 凍結 `table`；表裡寫的 s.json 讀到 `script`。
fn frozen(table: &str, script: &str) -> Snapshot {
    let script = script.to_string();
    let read = move |path: &str| {
        if path == "s.json" {
            Ok(script.clone())
        } else {
            Err(FileError::Missing)
        }
    };
    freeze(table, &read).unwrap().0
}

fn job_of(snapshot: Snapshot) -> NewJob {
    NewJob {
        stream: None,
        project: "foreman".to_string(),
        title: "交資料".to_string(),
        snapshot,
        given: BTreeMap::new(),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        opening: Opening::StartNow,
        by: By::Program,
        brief: Default::default(),
    }
}

fn setup(name: &str) -> (PathBuf, Writer) {
    let db = temp_dir(name).join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    (db, writer)
}

/// 巡一輪（子工作的表資料夾是空的：這裡只看第 0 格交回什麼）。
fn one_round(db: &Path, h: &Handle) {
    let mut e = Engine::new(
        h.clone(),
        Reader::open(db).unwrap(),
        ScriptHand::default(),
        AppendLog::new(log_path(db)),
        tables_dir(db),
    );
    say(0, &e.tick(at(0)).unwrap());
}

fn read(db: &Path, job: JobId) -> foreman_core::decide::Job {
    match Reader::open(db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(r) => r.row.job,
        Read::Unreadable(u) => panic!("讀不出來：{}", u.error),
    }
}

#[test]
fn script_facts_and_list_are_handed_back() {
    let (db, writer) = setup("facts-handed-back");
    let h = writer.handle();
    let script = r#"{"facts": {"n": 3}, "children": [
        {"table": "prog2", "title": "子一", "facts": {}},
        {"table": "prog2", "title": "子二", "facts": {"k": "v"}}
    ]}"#;
    let job = h.open_job(job_of(frozen(FACTS, script))).unwrap();
    one_round(&db, &h);
    let j = read(&db, job);
    println!("工作 {job}：資料 {:?}、清單 {:?}", j.facts, j.lists);
    assert_eq!(j.facts, BTreeMap::from([("n".to_string(), Value::Int(3))]));
    let want = vec![
        ChildSpec {
            table: "prog2".to_string(),
            title: "子一".to_string(),
            facts: BTreeMap::new(),
        },
        ChildSpec {
            table: "prog2".to_string(),
            title: "子二".to_string(),
            facts: BTreeMap::from([("k".to_string(), Value::Str("v".to_string()))]),
        },
    ];
    assert_eq!(j.lists, BTreeMap::from([(0, want)]));
    assert!(
        matches!(j.status, Status::WaitingChildren { step: 1, .. }),
        "交了清單就走到開子工作那格：{:?}",
        j.status
    );
    let runs = Reader::open(&db).unwrap().runs(job).unwrap();
    assert_eq!(runs[0].result.as_deref(), Some("passed"));
    let returned: serde_json::Value =
        serde_json::from_str(runs[0].returned.as_deref().unwrap()).unwrap();
    assert_eq!(
        returned["facts"]["n"], 3,
        "那一次執行記的交回內容：{returned}"
    );
    assert_eq!(returned["children"][1]["title"], "子二");
}

#[test]
fn no_script_is_an_empty_object() {
    let (db, writer) = setup("facts-no-script");
    let h = writer.handle();
    let job = h.open_job(job_of(frozen(BARE, ""))).unwrap();
    one_round(&db, &h);
    let j = read(&db, job);
    assert_eq!(j.status, Status::Done, "沒寫腳本、表也沒要：走完");
    assert!(j.facts.is_empty() && j.lists.is_empty());
}

#[test]
fn a_broken_script_stops_and_says_which_file() {
    for (what, script) in [
        ("JSON 壞掉", "{"),
        ("多了別的鍵", r#"{"facts": {"n": 1}, "extra": 1}"#),
        (
            "清單少了欄位",
            r#"{"facts": {"n": 1}, "children": [{"table": "x"}]}"#,
        ),
    ] {
        let (db, writer) = setup(&format!("facts-broken-{}", what.len()));
        let h = writer.handle();
        let job = h.open_job(job_of(frozen(FACTS, script))).unwrap();
        one_round(&db, &h);
        let Status::WaitingYou {
            why: Why::Broken { reason, .. },
            ..
        } = status(&db, job)
        else {
            panic!("{what}：應該停下等你，拿到 {:?}", status(&db, job));
        };
        println!("{what}：{reason}");
        assert!(
            reason.starts_with("fake-facts 的腳本 s.json 讀不懂："),
            "{what}：{reason}"
        );
    }
}
