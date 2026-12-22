//! 整支程式只有一個地方叫 gh（GitHub 的命令列工具）：`github/gh.rs`。那裡固定關掉會停下來問人的提示、更新通知、
//! 顏色與分頁（不然輸出會卡住或夾雜控制字元），帶 `--repo` 指定是哪個 repo，`--github fake` 時改叫假 GitHub。
//! 別處多一個直接起 gh 的呼叫，就繞過了這些，測試時也會真的連上 GitHub。
//!
//! 邊界：只看字面，兩個 crate 的 `src/` 都掃（磁碟上真的檔），去掉空白與換行再比，排版拆成兩行也認得。
//! 認的寫法：`Command::new("gh")`、`Command::new("/usr/bin/gh")`，以及把 `"gh"` 當程式名丟給別的起程式函式。
//! 保護不到：`sh -c "gh …"` 這種經過 shell 的、把程式名存在變數裡的——審查時看。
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

#[test]
fn only_github_gh_runs_gh() {
    // 檔頭那行說明也寫了 `Command::new("gh")`，所以 gh.rs 是兩次：一次說明、一次真的叫。
    let found = calls(&[
        r#"Command::new("gh")"#,
        r#"Command::new("/usr/bin/gh")"#,
        r#"Command::new(OsStr::new("gh"))"#,
    ]);
    assert_eq!(
        found,
        vec![("crates/foreman/src/github/gh.rs".to_string(), 2)],
        "叫 gh 只准在 github/gh.rs（那裡關掉提示與分頁、帶 --repo、假的時候改叫假 GitHub）；別處要叫 gh 改走 Gh::call"
    );
}

#[test]
fn gh_name_is_not_handed_to_other_starters() {
    let found = calls(&[r#"("gh","#, r#"=["gh","#, r#"=vec!["gh","#]);
    let outside: Vec<_> = found
        .into_iter()
        .filter(|(f, _)| f != "crates/foreman/src/github/gh.rs")
        // 只有名字的清單（`CALLED`：看各會找到哪一支，不起程式），剛好一處；多一處照樣紅。
        .filter(|hit| *hit != ("crates/foreman/src/guard/prints.rs".to_string(), 1))
        .collect();
    assert!(
        outside.is_empty(),
        "這幾個檔把 \"gh\" 當程式名用了：{outside:?}；叫 gh 改走 github/gh.rs"
    );
}
