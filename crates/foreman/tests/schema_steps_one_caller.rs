//! 正式執行檔不換改版檔清單：`set_steps(` 在兩個 crate 的 `src/` 裡只准出現在 `store/schema.rs` 的定義那一處。
//!
//! 為什麼：`set_steps` 是給測試用的「下一版」執行檔（`tests/next_version/`）與換新版的測試演新版用的。
//! 正式程式哪裡叫了它，真的資料檔會被升到別人不認得的版本，正式版再也開不了。
//! 邊界：只看字面（每行找 `set_steps(`），掃磁碟上真的 `src/`；印掃了幾個檔，看得出有在掃。
//! 保護不到：把函式存進變數或用巨集拼名字再叫——審查時看。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

const ALLOWED: &str = "crates/foreman/src/store/schema.rs";

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// 回違規的地方。`files` 是（相對於 repo 的路徑, 內容）；`ALLOWED` 裡的定義那一行（`pub fn set_steps(`）不算。
fn violations(files: &[(String, String)]) -> Vec<String> {
    let mut found = Vec::new();
    for (path, text) in files {
        for (n, line) in text.lines().enumerate() {
            if !line.contains("set_steps(") {
                continue;
            }
            let definition = path == ALLOWED && line.trim_start().starts_with("pub fn set_steps(");
            if !definition {
                found.push(format!("{path}:{} 叫了 set_steps：{}", n + 1, line.trim()));
            }
        }
    }
    found
}

#[test]
fn the_scanner_catches_a_call() {
    let files = vec![
        (
            ALLOWED.to_string(),
            "pub fn set_steps(list: &'static [(&'static str, &'static str)]) {".to_string(),
        ),
        (
            "crates/foreman/src/cmd_run.rs".to_string(),
            "    crate::store::schema::set_steps(&[]);".to_string(),
        ),
        (ALLOWED.to_string(), "    set_steps(OTHER);".to_string()),
    ];
    let found = violations(&files);
    assert_eq!(found.len(), 2, "{found:?}");
}

#[test]
fn only_the_definition_names_set_steps() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths = Vec::new();
    for krate in ["crates/foreman/src", "crates/foreman-core/src"] {
        rs_files(&root.join(krate), &mut paths);
    }
    let files: Vec<(String, String)> = paths
        .iter()
        .map(|p| {
            let rel = p
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            (rel, std::fs::read_to_string(p).unwrap())
        })
        .collect();
    println!("掃了 {} 個檔", files.len());
    assert!(
        files.len() > 10,
        "只掃到 {} 個檔，路徑可能錯了",
        files.len()
    );
    assert!(
        files
            .iter()
            .any(|(p, t)| p == ALLOWED && t.contains("pub fn set_steps(")),
        "{ALLOWED} 裡找不到 set_steps 的定義（改名了要跟著改這支測試）"
    );
    let found = violations(&files);
    assert!(
        found.is_empty(),
        "正式程式不准換改版檔清單（只給測試用的下一版執行檔）：\n{}",
        found.join("\n")
    );
}
