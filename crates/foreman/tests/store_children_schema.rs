//! 資料檔第 8 版自己擋的：子工作「哪一次執行開的、清單第幾件」兩欄。
//!
//! 邊界：真的開出一批子工作，再用測試自己的連線直接下 SQL（繞過程式）。
//! 1. 同一批同一件塞第二列、只填 `parent_run`、把 `parent_index` 改成空的、兩欄是負的、有批次卻沒有父工作
//!    （新增與修改各一），都被拒絕，什麼都沒寫。
//!    程式那邊開第二次會先被「這一批已經開過」擋下、碰不到這裡，所以要這支守資料檔那一層。
//! 2. README「整張重建 jobs 要建回來」那句列的觸發器與索引，跟資料檔裡 jobs 上真的有的一樣（那句是第二份清單）。
//!
//! 保護不到：有人刪掉觸發器或索引之後再寫（那是改結構，要加改版檔）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::writer::Writer;
use foreman::store::{OpenChildren, Opened};
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::path::PathBuf;
use store_common::{dump, new_child, temp_dir, ticking_clock, to_children};

#[test]
fn the_file_refuses_a_second_child_and_half_written_batches() {
    let db = temp_dir("children-schema").join("foreman.db");
    {
        let writer = Writer::open(&db, ticking_clock()).unwrap();
        let h = writer.handle();
        let (parent, run, effect) = to_children(&h, &db, "大工作");
        let opened = h
            .open_children(OpenChildren {
                effect,
                parent,
                run,
                children: vec![new_child("子一"), new_child("子二")],
            })
            .unwrap();
        assert_eq!(opened, Opened::Opened(vec![2, 3]));
    }
    let conn = Connection::open(&db).unwrap();
    // 照抄第 `id` 件塞一列，父工作與批次四欄換成給的寫法。
    let copy_with = |id: i64, job: &str, step: &str, run: &str, index: &str| {
        format!(
            "INSERT INTO jobs (version, project, title, fingerprint, state, created_at, updated_at, \
             place, place_since, started, parent_job, parent_step, parent_run, parent_index) \
             SELECT 1, project, title, fingerprint, state, created_at, updated_at, place, place_since, \
             started, {job}, {step}, {run}, {index} FROM jobs WHERE id = {id}"
        )
    };
    let copy_of =
        |id: i64, run: &str, index: &str| copy_with(id, "parent_job", "parent_step", run, index);
    let before = dump(&db);
    for (what, sql) in [
        (
            "同一批同一件塞第二列",
            copy_of(2, "parent_run", "parent_index"),
        ),
        ("只填 parent_run", copy_of(2, "parent_run", "NULL")),
        (
            "把 parent_index 改成空的",
            "UPDATE jobs SET parent_index = NULL, version = version + 1 WHERE id = 3".to_string(),
        ),
        ("parent_run 是負的", copy_of(2, "-1", "0")),
        ("parent_index 是負的", copy_of(2, "parent_run", "-1")),
        (
            "有批次卻沒有父工作（新增）",
            copy_with(2, "NULL", "NULL", "parent_run", "5"),
        ),
        (
            "有批次卻沒有父工作（把父工作改成空的）",
            "UPDATE jobs SET parent_job = NULL, parent_step = NULL, version = version + 1 WHERE id = 3"
                .to_string(),
        ),
    ] {
        let err = conn.execute(&sql, []);
        println!("{what}：{err:?}");
        assert!(err.is_err(), "{what}：資料檔沒擋");
    }
    assert_eq!(dump(&db), before, "被擋的那幾句寫進了東西");
    // 對照組：換一件（清單第 2 件）就收，上面被擋不是因為 SQL 本身寫錯。
    let ok = conn.execute(&copy_of(2, "parent_run", "2"), []).unwrap();
    assert_eq!(ok, 1, "對照組沒寫進去");
}

fn readme() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn readme_lists_every_trigger_and_index_on_jobs() {
    let text = readme();
    let line = text
        .lines()
        .find(|l| l.contains("要整張重建 `jobs`"))
        .expect("README 找不到「要整張重建 `jobs`」那句");
    let sentence = &line[line.find("要整張重建 `jobs`").unwrap()..];
    let sentence = &sentence[..sentence.find("建回來").expect("那句沒有「建回來」")];
    let listed: BTreeSet<String> = sentence
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|w| w.starts_with("jobs_"))
        .map(str::to_string)
        .collect();

    let dir = temp_dir("children-schema-readme");
    drop(Writer::open(&dir.join("foreman.db"), ticking_clock()).unwrap());
    let conn = Connection::open(dir.join("foreman.db")).unwrap();
    let actual: BTreeSet<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE tbl_name = 'jobs' \
             AND type IN ('trigger', 'index') AND name NOT LIKE 'sqlite_autoindex%'",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    println!("jobs 上的觸發器與索引：{actual:?}");
    assert_eq!(
        listed, actual,
        "README「要整張重建 `jobs`」那句列的跟資料檔裡真的有的不一樣"
    );
}
