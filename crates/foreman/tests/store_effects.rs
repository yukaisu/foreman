//! 要做的事的清單：巡查從資料檔列出還沒做完的、做完了標上時間。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；要做的事由開工作「馬上開始」寫進去，
//! 讀不懂的那一列由測試直接寫進資料檔（模擬檔被繞過程式改壞）。
//! 1. 只列沒做完的、照編號排；一筆讀不懂只標那一筆，其他筆照常。
//! 2. 標做完是記帳：工作的版本號、最後改動時間不變，訂閱的人收不到通知；標過的不再列出。
//! 3. 同一筆標兩次回 Ok、時間留第一次的；沒有這筆回 `NoSuchEffect`。
//!
//! 保護不到：誰來領、領了做什麼（`engine_claim.rs`、`engine_crash.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{JobId, StoreError};
use foreman_core::decide::Effect;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use store_common::{readable, started_walk_job, temp_dir, tick, ticking_clock};

fn setup(name: &str) -> (PathBuf, Writer) {
    let db = temp_dir(name).join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    (db, writer)
}

/// 這件工作的（版本號, 最後改動時間）。
fn stamp(db: &Path, job: JobId) -> (i64, i64) {
    let r = readable(Reader::open(db).unwrap().job(job).unwrap().unwrap());
    (r.row.version, r.row.updated_at)
}

fn done_at(db: &Path, id: i64) -> Option<i64> {
    Connection::open(db)
        .unwrap()
        .query_row("SELECT done_at FROM effects WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .unwrap()
}

#[test]
fn lists_open_effects_in_order_and_isolates_unreadable_rows() {
    let (db, writer) = setup("effects-list");
    let h = writer.handle();
    let a = h.open_job(started_walk_job("甲", true)).unwrap();
    // 合法的 JSON、但不是要做的事（不合法的 JSON 會被表的 CHECK 擋下）。
    Connection::open(&db)
        .unwrap()
        .execute(
            "INSERT INTO effects (job_id, effect, created_at) VALUES (?1, '{\"kind\":\"nope\"}', 0)",
            [a],
        )
        .unwrap();
    let b = h.open_job(started_walk_job("乙", true)).unwrap();

    let rows = Reader::open(&db).unwrap().open_effects().unwrap();
    let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![1, 2, 3], "照編號排、三筆都列出");
    let run0 = |run| Effect::Run {
        step: 0,
        run,
        entry: 1,
    };
    assert_eq!(rows[0].job, a);
    assert_eq!(rows[0].effect, Ok(run0(1)));
    assert!(
        rows[1].effect.as_ref().is_err_and(|e| e.contains("nope")),
        "讀不懂的那筆帶原文：{:?}",
        rows[1].effect
    );
    assert_eq!(rows[2].job, b);
    assert_eq!(rows[2].effect, Ok(run0(1)));
}

#[test]
fn mark_done_is_bookkeeping_only() {
    let (db, writer) = setup("effects-mark");
    let h = writer.handle();
    let job = h.open_job(started_walk_job("甲", true)).unwrap();
    let before = stamp(&db, job);
    let changes = h.subscribe().unwrap();

    h.mark_done(1).unwrap();

    assert_eq!(stamp(&db, job), before, "版本號與最後改動時間都不變");
    assert_eq!(
        changes.try_recv(),
        Err(TryRecvError::Empty),
        "標做完不發「資料變了」"
    );
    assert_eq!(done_at(&db, 1), Some(tick(1)), "時間是這次寫入的時間");
    assert!(
        Reader::open(&db)
            .unwrap()
            .open_effects()
            .unwrap()
            .is_empty(),
        "標過的不再列出"
    );
}

#[test]
fn mark_done_twice_keeps_first_time_and_unknown_is_refused() {
    let (db, writer) = setup("effects-twice");
    let h = writer.handle();
    h.open_job(started_walk_job("甲", true)).unwrap();

    h.mark_done(1).unwrap();
    h.mark_done(1).unwrap();
    assert_eq!(done_at(&db, 1), Some(tick(1)), "第二次不改時間");

    assert_eq!(h.mark_done(99), Err(StoreError::NoSuchEffect(99)));
}
