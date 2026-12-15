//! 改版工作：發布新的現行版之後開一件、照 `tables/upgrade.toml` 走。
//!
//! 邊界：直接對寫入的執行緒送（`Handle`），在暫存資料夾開真的資料檔；改版用的表用 repo 裡真的那份。
//! 1. 發布開不開：現行版、試用轉正開；試用版、跟現行一樣、沒有舊工作（沒登記版號的不算）、改版用的表沒發布、
//!    發布的就是改版用的表、改版用的表開不成工作都不開，各說原因；開了那件在本週開始、走到第一格，
//!    事實是表名與版號、記一筆 `upgrades`、發一則通知；同一張表上一件還沒結束時新的那件等它。
//!
//! 保護不到：發布那行指令印的字（`table_versions.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::status;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    By, JobId, NewJob, NoUpgrade, Opening, Publish, PublishOutcome, Published, Read,
    UpgradeOpening, Words,
};
use foreman_core::decide::Status;
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::{FileError, Value};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use store_common::{clock, snapshot_of, temp_dir};

/// 三個關卡。
const G1: &str = r#"title = "三關"
name = "g"
format = 1

[[step]]
id = "look"
kind = "gate"
title = "先看一下"

[[step]]
id = "check"
kind = "gate"
title = "多看一次"

[[step]]
id = "final"
kind = "gate"
title = "最後確認"
reject_to = "look"
"#;

/// repo 的根。
fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// 凍結 repo 裡真的改版用的表；`prompt` 有給就換掉提示詞（測試用假 AI 的劇本）。
pub fn upgrade_snapshot(prompt: Option<&str>) -> Snapshot {
    let dir = repo().join("tables");
    let text = std::fs::read_to_string(dir.join("upgrade.toml")).unwrap();
    let read = |path: &str| match (path, prompt) {
        ("prompts/upgrade-judge.md", Some(p)) => Ok(p.to_string()),
        _ => std::fs::read_to_string(dir.join(path)).map_err(|_| FileError::Missing),
    };
    freeze(&text, &read).unwrap().0
}

/// G1 改標題當成另一版（內容不同就是另一份凍結）。
fn g(version: u32) -> String {
    G1.replace("三關", &format!("三關第 {version} 版"))
}

fn words(s: &str) -> Words {
    Words::new(s).unwrap()
}

struct Rig {
    db: PathBuf,
    _writer: Writer,
    h: Handle,
}

fn rig(name: &str) -> Rig {
    let db = temp_dir(&format!("upgrade-{name}")).join("foreman.db");
    let writer = Writer::open(&db, clock()).unwrap();
    let h = writer.handle();
    Rig {
        db,
        _writer: writer,
        h,
    }
}

impl Rig {
    fn publish_snap(&self, snapshot: Snapshot, trial: bool) -> Published {
        let p = Publish {
            snapshot,
            trial,
            why: words("加一關"),
        };
        self.h.publish_table(p, By::Cli).unwrap()
    }

    fn publish(&self, table: &str, trial: bool) -> Published {
        self.publish_snap(snapshot_of(table, "做一件事"), trial)
    }

    /// 開一件、直接在本週開始走（停在第一關）。
    fn open(&self, table: &str) -> JobId {
        self.h
            .open_job(NewJob {
                stream: None,
                project: "foreman".to_string(),
                title: "舊工作".to_string(),
                snapshot: snapshot_of(table, "做一件事"),
                given: BTreeMap::new(),
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                by: By::Cli,
                opening: Opening::StartNow,
            })
            .unwrap()
    }

    fn conn(&self) -> Connection {
        Connection::open(&self.db).unwrap()
    }

    fn jobs(&self) -> i64 {
        self.conn()
            .query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
            .unwrap()
    }
}

fn opened(p: &Published) -> (JobId, i64, i64) {
    match p.upgrade {
        UpgradeOpening::Opened {
            job,
            old,
            done_before,
        } => (job, old, done_before),
        ref other => panic!("沒開改版工作：{other:?}"),
    }
}

fn skipped(p: &Published) -> NoUpgrade {
    match &p.upgrade {
        UpgradeOpening::Skipped { why } => why.clone(),
        other => panic!("開了改版工作：{other:?}"),
    }
}

#[test]
fn publishing_a_current_version_opens_an_upgrade_job_only_when_there_is_work() {
    let r = rig("open");
    let changes = r.h.subscribe().unwrap();
    // 發布之前開的（沒登記版號）不算舊工作。
    let unregistered = r.open(&g(0));
    assert_eq!(skipped(&r.publish(&g(1), false)), NoUpgrade::NoOld);
    let (a, b) = (r.open(&g(1)), r.open(&g(1)));
    // 改版用的表還沒發布：不開，說有幾件舊工作。
    assert_eq!(
        skipped(&r.publish(&g(2), false)),
        NoUpgrade::NoUpgradeTable { old: 2 }
    );
    // 發布改版用的表本身：不開。
    let up = r.publish_snap(upgrade_snapshot(None), false);
    assert_eq!(skipped(&up), NoUpgrade::IsUpgrade);
    let before = r.jobs();
    while changes.try_recv().is_ok() {}

    // 第 3 版：用第 1、2 版的舊工作都算（第 2 版這時沒有工作，a、b 在第 1 版）。
    let p = r.publish(&g(3), false);
    assert_eq!(p.outcome, PublishOutcome::Current { replaced: Some(2) });
    let (job, old, done_before) = opened(&p);
    assert_eq!((old, done_before), (2, 0));
    assert_eq!(r.jobs(), before + 1);
    let got: Vec<_> = changes.try_iter().map(|c| (c.job, c.version)).collect();
    assert_eq!(got, [(job, 1)], "開了改版工作要發那件的通知");
    let row = match Reader::open(&r.db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(x) => x.row,
        Read::Unreadable(u) => panic!("{}", u.error),
    };
    assert_eq!(row.title, "改版：g 第 1 版 → 第 3 版");
    assert_eq!(row.project, "foreman");
    assert_eq!(
        row.job.facts,
        BTreeMap::from([
            ("table".to_string(), Value::Str("g".to_string())),
            ("to".to_string(), Value::Int(3)),
        ])
    );
    // 本週、開始了，走到第一格（list，程式格子）等巡查做。
    assert!(row.started);
    assert!(matches!(row.job.status, Status::Running { step: 0, .. }));
    let (table, to): (String, i64) = r
        .conn()
        .query_row(
            "SELECT table_name, to_version FROM upgrades WHERE job_id = ?1",
            [job],
            |x| Ok((x.get(0)?, x.get(1)?)),
        )
        .unwrap();
    assert_eq!((table.as_str(), to), ("g", 3));
    // 舊工作本身沒被動。
    for j in [a, b, unregistered] {
        assert!(matches!(
            status(&r.db, j),
            Status::WaitingYou { step: 0, .. }
        ));
    }

    // 試用版、跟現行一樣：不開。
    let jobs = r.jobs();
    assert_eq!(skipped(&r.publish(&g(4), true)), NoUpgrade::NotCurrent);
    assert_eq!(skipped(&r.publish(&g(3), false)), NoUpgrade::NotCurrent);
    assert_eq!(r.jobs(), jobs);
    // 試用版轉正：開，等上一件改版做完才開始。
    let p = r.publish(&g(4), false);
    assert_eq!(p.outcome, PublishOutcome::Promoted { replaced: 3 });
    let (second, old, _) = opened(&p);
    assert_eq!(old, 2);
    assert_eq!(status(&r.db, second), Status::Pending);
    let waits: Vec<JobId> = r
        .conn()
        .prepare("SELECT waits_for FROM job_waits WHERE job_id = ?1")
        .unwrap()
        .query_map([second], |x| x.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(waits, [job]);
    // 改版用的表發布新版：它自己的工作不開改版工作。
    let up2 = r.publish_snap(upgrade_snapshot(Some("另一份提示詞")), false);
    assert_eq!(skipped(&up2), NoUpgrade::IsUpgrade);
}

#[test]
fn an_upgrade_table_that_cannot_open_a_job_does_not_block_publishing() {
    let r = rig("bad-upgrade-table");
    // 名字叫 upgrade、卻沒宣告 table 與 to 的表。
    let bad = G1.replace("name = \"g\"", "name = \"upgrade\"");
    r.publish(&bad, false);
    r.publish(&g(1), false);
    r.open(&g(1));
    let jobs = r.jobs();
    let p = r.publish(&g(2), false);
    assert_eq!(p.outcome, PublishOutcome::Current { replaced: Some(1) });
    match skipped(&p) {
        NoUpgrade::BadUpgradeTable { old: 1, detail } => assert!(!detail.is_empty()),
        other => panic!("{other:?}"),
    }
    assert_eq!(r.jobs(), jobs, "開不成就一件都沒開");
    let current: i64 = r
        .conn()
        .query_row("SELECT current FROM tables WHERE name = 'g'", [], |x| {
            x.get(0)
        })
        .unwrap();
    assert_eq!(current, 2, "發布照樣算數");
}
