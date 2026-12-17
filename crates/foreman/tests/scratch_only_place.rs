//! 測試在系統暫存區（TMPDIR）底下建資料夾，一律經 `scratch::make`：那裡才會在測試過了之後刪掉、沒過留著，
//! 並清掉被整支砍掉的測試程式留下的殘留。別處自己組暫存路徑，每跑一輪就多一批永遠不清的資料夾。
//!
//! 邊界：只看字面，掃 `crates/foreman/tests/` 底下所有 `.rs`（磁碟上真的檔），叫系統暫存區位置（`std::env` 的 `temp_dir`）的行
//! 只准出現在 `tests/scratch/mod.rs`。`CARGO_TARGET_TMPDIR`（編譯資料夾底下、名字固定、每輪蓋掉）不在這條規則內。
//! 保護不到：換別名叫（`use std::env::temp_dir as t;`）、把 `/tmp` 寫死在字串裡——審查時看。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn only_scratch_builds_temp_paths() {
    // 拆兩段組，這支檔本身才不含要搜的字。
    let needle = concat!("env::", "temp_dir()");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    rust_files(&repo.join("crates/foreman/tests"), &mut files);
    files.sort();
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let rel = file
            .strip_prefix(&repo)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        for (i, line) in text.lines().enumerate() {
            if line.contains(needle) {
                found.push((rel.clone(), i + 1));
            }
        }
    }
    assert!(
        found
            .iter()
            .any(|(f, _)| f == "crates/foreman/tests/scratch/mod.rs"),
        "scratch/mod.rs 一處都沒掃到，代表掃的地方錯了：{found:?}"
    );
    for (file, line) in &found {
        assert_eq!(
            file, "crates/foreman/tests/scratch/mod.rs",
            "第 {line} 行自己組暫存路徑，要改用 scratch::make：{found:?}"
        );
    }
}
