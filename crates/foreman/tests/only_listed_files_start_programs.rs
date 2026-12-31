//! 會起外面程式的檔只有下面列的這幾個。巡查是一條執行緒：它叫的程式有一個不回來，後面的工作全部跟著停，
//! 所以巡查那條叫的一律走 `run_limited::run`（一定在時限內回來）；沒走它的各寫一句為什麼不擋巡查。
//!
//! 邊界：只看字面，兩個 crate 的 `src/` 都掃，去掉空白與換行、整行是註解的不算。
//! 保護不到：已經在清單上的檔裡多寫一個 `.output()`，靠審查。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

/// （檔、為什麼可以）。
const LISTED: &[(&str, &str)] = &[
    ("access.rs", "叫 crontab -l，走 run_limited"),
    ("claude_versions.rs", "問版本，走 run_limited"),
    ("cmd_claude_check.rs", "升版檢查，在背景那條執行緒"),
    ("cmd_service.rs", "另一個指令（裝服務），不在巡查裡"),
    (
        "engine/program/run_checks.rs",
        "跑檢查腳本，在背景的格子裡、時限由那一格管",
    ),
    (
        "github/gh.rs",
        "走 run_limited，在背景的格子裡；抓檢查的紀錄設時限與大小，其他不設",
    ),
    ("notify/chat.rs", "叫 curl 送通知，走 run_limited"),
    ("outbound/gitleaks.rs", "查金鑰，走 run_limited"),
    (
        "pace_watch.rs",
        "叫 cswap 讀用量，走 run_limited、自己一條執行緒",
    ),
    (
        "worker/checkup.rs",
        "叫 journalctl 讀服務紀錄，走 run_limited",
    ),
    ("worker/fake_ai.rs", "假 AI 自己，在工人裡"),
    (
        "worker/run.rs",
        "起 AI 在工人裡；巡查也叫的「讀現在的帳號」走 run_limited",
    ),
    ("worker/service.rs", "叫系統起、收、列工人，走 run_limited"),
    ("workspace/git.rs", "叫 git，走 run_limited"),
];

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
fn only_these_files_start_programs() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for krate in ["foreman/src", "foreman-core/src"] {
        let src = crates.join(krate);
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        assert!(files.len() > 5, "{krate} 沒掃到檔");
        for file in files {
            let code: String = std::fs::read_to_string(&file)
                .unwrap()
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .flat_map(str::chars)
                .filter(|c| !c.is_whitespace())
                .collect();
            if code.contains("Command::new(") {
                found.push(file.strip_prefix(&src).unwrap().display().to_string());
            }
        }
    }
    found.sort();
    let listed: Vec<&str> = LISTED.iter().map(|(file, _)| *file).collect();
    assert_eq!(
        found, listed,
        "會起外面程式的檔（左）跟清單（右）不一樣：改叫 run_limited::run，或在這支測試的清單加一行、說明為什麼不擋巡查"
    );
}
