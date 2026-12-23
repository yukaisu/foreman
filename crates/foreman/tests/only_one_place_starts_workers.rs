//! 整支程式只有一個地方會起工人：`worker/watch.rs` 的 `start_worker`。「同一件工作同時最多一個工人」
//! 的檢查跟這一處放在同一個函式；別處多一個起工人的呼叫，就繞過了那個檢查。
//!
//! 邊界：只看字面，兩個 crate 的 `src/` 都掃（磁碟上真的檔）。認的寫法：叫起工人的三種寫法
//! （`services.start(`、`Services::start(`、`Systemd::start(`，去掉空白與換行再比，排版拆成兩行也認得），
//! 以及直接叫系統起程式的指令名 `systemd-run`（只准出現在正式實作 `worker/service.rs`，與 `guard/prints.rs` 那份只有名字的清單）。
//! 只拿名字來比對的檔列在 `ONLY_COMPARES`（`guard/control.rs`、`guard/shell.rs`），列進去的不准有起程式的寫法。
//! 保護不到：換一個名字的變數去叫 `start`（例如 `let s = &self.services; s.start(…)`）、用 `systemctl --user start`
//! 起服務——審查時看。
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

/// 兩個 crate 的 `src/` 裡，每一行含 `needle` 的（相對 repo 的路徑, 第幾行）。
fn hits(needles: &[&str]) -> Vec<(String, usize)> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for krate in ["crates/foreman/src", "crates/foreman-core/src"] {
        rust_files(&repo.join(krate), &mut files);
    }
    files.sort();
    let mut out = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let rel = file
            .strip_prefix(&repo)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        for (i, line) in text.lines().enumerate() {
            if needles.iter().any(|n| line.contains(n)) {
                out.push((rel.clone(), i + 1));
            }
        }
    }
    out
}

/// 每個檔去掉空白與換行之後，含幾次 `needles` 裡的字（相對 repo 的路徑, 次數），只列有的。
fn calls(needles: &[&str]) -> Vec<(String, usize)> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for krate in ["crates/foreman/src", "crates/foreman-core/src"] {
        rust_files(&repo.join(krate), &mut files);
    }
    files.sort();
    let mut out = Vec::new();
    for file in files {
        let text: String = std::fs::read_to_string(&file)
            .unwrap()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let n: usize = needles.iter().map(|n| text.matches(n).count()).sum();
        if n > 0 {
            let rel = file
                .strip_prefix(&repo)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            out.push((rel, n));
        }
    }
    out
}

/// 只拿程式名跟 AI 下的指令比對、自己不起程式的檔。列進來的檔同時查沒有起程式的寫法，例外才不會變成洞。
const ONLY_COMPARES: &[&str] = &[
    "crates/foreman/src/guard/control.rs",
    "crates/foreman/src/guard/shell.rs",
];

fn only_compares(file: &str) -> bool {
    if !ONLY_COMPARES.contains(&file) {
        return false;
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(file);
    let text = std::fs::read_to_string(path).unwrap();
    for bad in [
        "process::",
        "::process",
        "Command::new",
        "crate::",
        "libc::",
        "unsafe",
    ] {
        assert!(
            !text.contains(bad),
            "{file} 有 {bad}：會起程式的檔不能列在 ONLY_COMPARES"
        );
    }
    true
}

#[test]
fn only_watch_starts_workers() {
    let found = calls(&["services.start(", "Services::start(", "Systemd::start("]);
    assert_eq!(
        found,
        vec![("crates/foreman/src/worker/watch.rs".to_string(), 1)],
        "起工人的地方要剛好一處"
    );
}

#[test]
fn only_the_real_service_calls_systemd_run() {
    let found = hits(&["systemd-run"]);
    assert!(!found.is_empty(), "一處都沒掃到，代表掃的地方錯了");
    // `guard/prints.rs` 的 `CALLED` 只是名字的清單（看各會找到哪一支，不起程式），剛好一處。
    let (names, found): (Vec<_>, Vec<_>) = found
        .into_iter()
        .partition(|(file, _)| file == "crates/foreman/src/guard/prints.rs");
    assert_eq!(names.len(), 1, "{names:?}");
    for (file, line) in found.iter().filter(|(f, _)| !only_compares(f)) {
        assert_eq!(
            file, "crates/foreman/src/worker/service.rs",
            "第 {line} 行直接叫系統起程式：{found:?}"
        );
    }
}
