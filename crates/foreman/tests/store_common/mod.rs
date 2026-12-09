//! 資料檔那幾支測試共用的小工具：暫存資料夾、固定的時鐘、一份示範表與凍結好的內容。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use foreman::store::writer::{Clock, Writer};
use foreman::store::{Millis, NewJob};
use foreman_core::snapshot::{Snapshot, freeze};
use foreman_core::table::{FileError, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// 固定的時間：2026-12-09 00:00 UTC。
pub const NOW: Millis = 1_796_774_400_000;

pub fn clock() -> Clock {
    Box::new(|| NOW)
}

/// 這支測試自己的空資料夾（帶程序編號與測試名，跑之前先清空；跑完不刪，留著給失敗時查）。
pub fn temp_dir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("foreman-store-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 一份示範表：開工作時要給 `lines`（整數）與 `ui`（布林）。
pub const DEMO: &str = r#"title = "示範"
name = "demo"
format = 1

[facts.lines]
type = "int"
given = true

[facts.ui]
type = "bool"
given = true

[[step]]
kind = "ai"
id = "a"
prompt = "p/a.md"
when = [{ fact = "ui", op = "eq", value = true }]
"#;

/// 凍結示範表；`prompt` 是 p/a.md 的內容，換內容就是另一份凍結。
pub fn demo_snapshot(prompt: &str) -> Snapshot {
    let prompt = prompt.to_string();
    let read = move |path: &str| {
        if path == "p/a.md" {
            Ok(prompt.clone())
        } else {
            Err(FileError::Missing)
        }
    };
    freeze(DEMO, &read).unwrap().0
}

pub fn given(lines: i64, ui: bool) -> BTreeMap<String, Value> {
    BTreeMap::from([
        ("lines".to_string(), Value::Int(lines)),
        ("ui".to_string(), Value::Bool(ui)),
    ])
}

pub fn new_job(title: &str) -> NewJob {
    NewJob {
        project: "foreman".to_string(),
        title: title.to_string(),
        snapshot: demo_snapshot("做一件事"),
        given: given(120, true),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
    }
}

pub fn open_writer(dir: &std::path::Path) -> Writer {
    Writer::open(&dir.join("foreman.db"), clock()).unwrap()
}
