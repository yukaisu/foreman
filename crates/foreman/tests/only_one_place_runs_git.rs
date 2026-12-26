//! 整支程式只有一個地方叫 git：`workspace/git.rs`。那裡固定拿掉環境裡的 `GIT_` 變數、不讀使用者的全域設定、
//! 關掉 hooks 與 fsmonitor（AI 在自己那份 `.git/config` 設的不會被執行），讀使用者 repo 只准讀的幾種子指令。
//! 別處多一個直接起 git 的呼叫，就繞過了這些。
//!
//! 邊界：只看字面，兩個 crate 的 `src/` 都掃（磁碟上真的檔），去掉空白與換行再比，排版拆成兩行也認得。
//! 認的寫法：`Command::new("git")`、`Command::new("/usr/bin/git")`，以及把 `"git"` 當程式名丟給別的起程式函式
//! （`Command::new(` 後面接一個值是 `"git"` 的變數認不出來）。
//! 只拿名字來比對的檔列在 `ONLY_COMPARES`（`guard/shell.rs`），列進去的不准有起程式的寫法。
//! 會連外的檔另列一份名單（`REACHES_OUT`）：控制程式那份的 git 設定專案的測試改得到，新的一格沒先整理就連外會推到別處。
//! 只認檔，同一個檔裡多一處的、跟有沒有真的先叫整理，審查時看。
//! 保護不到：`sh -c "git …"` 這種經過 shell 的、把程式名存在變數裡的——審查時看。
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
const ONLY_COMPARES: &[&str] = &["crates/foreman/src/guard/shell.rs"];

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
fn only_workspace_git_runs_git() {
    // 檔頭那行說明也寫了 `Command::new("git")`，所以 git.rs 是兩次：一次說明、一次真的叫。
    let found = calls(&[
        r#"Command::new("git")"#,
        r#"Command::new("/usr/bin/git")"#,
        r#"Command::new(OsStr::new("git"))"#,
    ]);
    assert_eq!(
        found,
        vec![("crates/foreman/src/workspace/git.rs".to_string(), 2)],
        "叫 git 只准在 workspace/git.rs（那裡關掉 hooks、不讀全域設定、拿掉 GIT_ 變數）；別處要叫 git 改走 Git::local／remote／user"
    );
}

#[test]
fn git_name_is_not_handed_to_other_starters() {
    // 把 "git" 當程式名丟給 fake_ai、worker/run 那種「給一個程式名就起」的函式，也是繞過。
    // `("git")` 不認：路徑裡接 `.join("git")`（找 ~/.config/git/ignore）是正常的。
    let found = calls(&[r#"("git","#, r#"=["git","#, r#"=vec!["git","#]);
    let outside: Vec<_> = found
        .into_iter()
        .filter(|(f, _)| f != "crates/foreman/src/workspace/git.rs" && !only_compares(f))
        .collect();
    assert!(
        outside.is_empty(),
        "這幾個檔把 \"git\" 當程式名用了：{outside:?}；叫 git 改走 workspace/git.rs"
    );
}

/// 會用控制程式那份連外的檔：直接叫 `Git::remote`，或叫幫忙連外的共用函式。
const REACHES_OUT: [&str; 18] = [
    // 例外：抓進剛 `git init` 的全新 repo、網址用專案登記的，專案的測試還沒碰過，不必先叫 `ready`。
    "backup_put_back.rs",
    "engine/program/github/merge.rs",
    "engine/program/github/mod.rs",
    "engine/program/github/others.rs",
    "engine/program/github/push.rs",
    // 例外：在全新的暫存 repo 裡抓、網址用專案登記的，不經過控制程式那份，不必先叫 `ready`。
    "engine/program/github/since_agreed.rs",
    "engine/program/github/take_in.rs",
    "engine/program/github/wait_ci.rs",
    "engine/program/github/wait_conflict.rs",
    "engine/program/probe.rs",
    "engine/program/run_checks.rs",
    "engine/program/workspace/branch.rs",
    "engine/program/workspace/cleanup.rs",
    "engine/program/workspace/collect.rs",
    "engine/program/workspace/mod.rs",
    "engine/program/workspace/open.rs",
    "engine/program/workspace/tidy.rs",
    "outbound/mod.rs",
];

#[test]
fn every_file_that_reaches_out_is_listed() {
    let found: Vec<String> = calls(&[
        "Git::remote(",
        "fetch_main(",
        "fetch_main_and_settle(",
        "fetch_branch(",
        "remote_head(",
        "outbound::push(",
    ])
    .into_iter()
    .map(|(f, _)| f.replace("crates/foreman/src/", ""))
    .collect();
    assert_eq!(
        found, REACHES_OUT,
        "用控制程式那份連外的檔變了：新的一格開頭要先叫 `engine/program/workspace/mod.rs` 的 `ready`（或 `point_origin`），\
         把 git 設定整理回來再連外，確認過才加進名單"
    );
}
