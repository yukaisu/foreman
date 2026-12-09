//! 畫面資料格式那幾支測試共用的小工具：找 repo、讀格式說明、讀假資料、從說明切一節。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use serde_json::Value;
use std::path::{Path, PathBuf};

/// `web/fixtures/` 裡手寫的情境檔，檔名去掉 `.json`。
pub const SCENARIOS: [&str; 7] = [
    "normal",
    "planning",
    "review",
    "trouble",
    "act-replies",
    "unpaired",
    "offline",
];

pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn doc() -> String {
    std::fs::read_to_string(repo().join("web/format/README.md")).unwrap()
}

pub fn fixture(name: &str) -> Value {
    let path = repo().join(format!("web/fixtures/{name}.json"));
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("讀不到 {}：{e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}.json 不是合格的 JSON：{e}"))
}

/// 從標題那一行取到下一個同級或更高一級的標題前。
pub fn section(doc: &str, heading: &str) -> String {
    let level = heading.chars().take_while(|c| *c == '#').count();
    let mut lines = doc.lines().skip_while(|l| l.trim_end() != heading);
    assert!(lines.next().is_some(), "說明裡找不到「{heading}」這一節");
    let mut out = String::new();
    for line in lines {
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if hashes > 0 && hashes <= level && line.chars().nth(hashes) == Some(' ') {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}
