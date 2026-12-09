//! 定案稿點名、長在「工作」與「每次執行」兩張表上的項目，在資料檔裡逐項查得到（一張對照表跑一個迴圈）。
//!
//! 這張對照表抄自設計定案稿第四版（2026-12-09）第五節第 1 關 (c) 與第四節網頁小節；
//! 定案稿不在這個 repo，有出入時以定案稿為準、回頭改這裡。
//! 邊界：查的是升到最新之後資料檔實際的結構（`pragma_table_xinfo`，連算出來的欄位）。
//! 保護不到：欄位的意思對不對；定案稿點名但移到之後線上的項目（按鈕）不在這裡。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use rusqlite::Connection;
use std::collections::BTreeSet;
use store_common::{open_writer, temp_dir};

/// （定案稿的說法, 表, 欄位）
const RESERVED: &[(&str, &str, &str)] = &[
    ("專案", "jobs", "project"),
    ("先後：要等哪幾件", "job_waits", "waits_for"),
    ("先後：最早何時開始", "jobs", "not_before"),
    ("子工作：誰開的", "jobs", "parent_job"),
    ("子工作：從哪一格開的", "jobs", "parent_step"),
    ("從哪條舊線搬來、舊編號", "jobs", "moved_from"),
    ("從何時開始等你", "jobs", "waiting_since"),
    ("版本號", "jobs", "version"),
    ("狀態（查詢用）", "jobs", "status"),
    ("走過哪幾步", "history", "note"),
    ("帶預設的問題：問題", "questions", "question"),
    ("帶預設的問題：預設", "questions", "default_answer"),
    ("帶預設的問題：到期照預設走嗎", "questions", "undoable"),
    ("帶預設的問題：期限", "questions", "due_at"),
    ("每次執行用哪個帳號", "runs", "account"),
    ("審查第幾輪", "runs", "entry"),
    ("審查結論", "runs", "result"),
    ("試跑的數字", "runs", "returned"),
    ("回報是誰寫的", "runs", "reported_by"),
];

#[test]
fn every_reserved_item_is_in_the_file() {
    let dir = temp_dir("reserved");
    drop(open_writer(&dir));
    let conn = Connection::open(dir.join("foreman.db")).unwrap();
    let mut missing = Vec::new();
    for (what, table, column) in RESERVED {
        let columns: BTreeSet<String> = conn
            .prepare("SELECT name FROM pragma_table_xinfo(?1)")
            .unwrap()
            .query_map([table], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        if !columns.contains(*column) {
            missing.push(format!("{what}（{table}.{column}）"));
        }
    }
    assert!(missing.is_empty(), "資料檔裡找不到：{missing:?}");
    println!("定案稿點名的 {} 項都查得到", RESERVED.len());
}
