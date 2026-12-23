//! 測試環境登記不了真的專案。
//!
//! 邊界：組派工單那一刻的檢查在 `tests/watch_tick.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::cmd_stage::{FIRST_JOB, STAGE_ID};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{By, Project, StoreError};
use store_common::{clock, temp_dir};

fn project(remote: Option<&str>) -> Project {
    Project {
        name: "p".to_string(),
        path: "/srv/p".to_string(),
        remote: remote.map(String::from),
        branch: "main".to_string(),
        checks: None,
        pick: None,
        ui_paths: None,
    }
}

const PRACTICE: [Option<&str>; 5] = [
    None,
    Some("/srv/hub.git"),
    Some("https://github.com/yukaisu/foreman-playground.git"),
    Some("git@github.com:YuKaiSu/Foreman-Playground"),
    Some("ssh://git@github.com/yukaisu/foreman-playground.git"),
];
const REAL: [&str; 4] = [
    "https://github.com/someone/shop.git",
    "https://github.com/yukaisu/foreman-playground-2",
    "https://example.com/yukaisu/foreman-playground.git",
    "看不懂的",
];

/// 拿掉 `set_project` 開頭那道會紅。
#[test]
fn a_stage_file_registers_only_practice_projects() {
    let db = temp_dir("practice-stage").join("foreman.db");
    let w = Writer::create_marked(&db, clock(), STAGE_ID, FIRST_JOB).unwrap();
    for remote in PRACTICE {
        let p = project(remote);
        w.handle().set_project(p.clone(), By::Cli).unwrap();
        assert_eq!(Reader::open(&db).unwrap().project("p").unwrap(), Some(p));
    }
    let before = Reader::open(&db).unwrap().project("p").unwrap();
    for remote in REAL {
        let got = w.handle().set_project(project(Some(remote)), By::Cli);
        let Err(StoreError::Inbox(why)) = got else {
            panic!("{remote}：{got:?}")
        };
        assert!(
            why.contains(remote) && why.contains("yukaisu/foreman-playground"),
            "{why}"
        );
        assert_eq!(Reader::open(&db).unwrap().project("p").unwrap(), before);
    }
}

#[test]
fn an_ordinary_file_registers_any_project() {
    let db = temp_dir("practice-plain").join("foreman.db");
    let w = Writer::open(&db, clock()).unwrap();
    for remote in REAL {
        w.handle()
            .set_project(project(Some(remote)), By::Cli)
            .unwrap();
    }
}
