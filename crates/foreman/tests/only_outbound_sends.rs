//! 送上 GitHub 只能經過送出前的關口（`src/outbound/`）：別處直接加一個推送、開 PR、發留言，就繞過了查金鑰。
//! 四條：
//! 1. 帶 `"push"` 字面（git 推送）的只准在 `outbound/` 與收尾刪遠端分支那處（`workspace/cleanup.rs`，只刪不送內容）。
//!    擋 AI 推送的規則（`guard/github.rs`）拿這個字來比對，例外；同時查它叫不到任何程式，例外才不會變成洞。
//! 2. 每個 `gh.call(&[…])` 的前兩個字要在唯讀或已知動作的清單上（看 PR、列 PR、合併、關 PR、看檢查、看工作單）；
//!    清單外的（開 PR、改內文、發留言、開 issue、`gh api`）只准在 `outbound/` 與假 GitHub（`github/fake.rs`）。
//!    `gh api` 例外開一個只讀的入口（`Gh::api`，只收路徑，不收方法與欄位），只准 `no_machine.rs` 與 `no_ci.rs` 叫。
//! 3. `.api(` 只准出現在那兩個檔，而且那個入口的參數只有路徑：多收一個參數就能拿去寫東西。
//!    讀檢查紀錄的入口（`.job_log(`）只准 `ci_log.rs` 叫，只收關號、時限、大小，路徑在裡面組。
//!    問專案公不公開的入口（`.visibility(`）只准 `run_checks.rs` 叫，不收參數，路徑在裡面組。
//!    問誰看得到這個 repo 的入口（`.who_sees(`）只准 `github/seen.rs` 叫，只收三種之一、路徑寫死在裡面；
//!    判讀的 `seen_by_others` 只准放棄的收尾（`workspace/tidy.rs`）叫。
//! 4. gitleaks 是用路徑變數叫的、搜不到字面，所以改守「起程式（`Command::new(`）只准出現在列出的這幾個檔、各幾處」：
//!    多一處就紅，加的人要在這裡登記並說明為什麼不會把東西送上 GitHub。
//!
//! 邊界：只看字面，掃兩個 crate 的 `src/`（磁碟上真的檔），去掉 `//` 開頭的註解行；`gh.call` 那條去掉空白與換行再比。
//! 保護不到：把子指令存在變數裡再傳、經過 shell 叫、在已登記的檔裡多推一次——審查時看。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

/// 准起程式的檔與處數（相對 repo）。
const SPAWNS: &[(&str, usize)] = &[
    // 叫 `crontab -l`，只讀這台的排程表。
    ("crates/foreman/src/access.rs", 1),
    ("crates/foreman/src/claude_versions.rs", 1),
    // 送訊號、第 9 項代替你的那支 Claude Code、第 4 項試著另開的 `4-sleeper.sh`（內容固定，只開一支 sleep），都不碰 GitHub。
    ("crates/foreman/src/cmd_claude_check.rs", 3),
    ("crates/foreman/src/cmd_service.rs", 1),
    // 跑專案的檢查腳本、查專案時到點用 `kill` 收掉腳本那一組（參數只有訊號與程式編號），`kill` 不碰 GitHub。
    ("crates/foreman/src/engine/program/run_checks.rs", 2),
    ("crates/foreman/src/github/gh.rs", 1),
    // 叫 `curl` 送通知，只送到 Google Chat（或這台電腦自己），內容只有固定的字、時間與工作編號（tests/notify.rs 守）。
    ("crates/foreman/src/notify/chat.rs", 1),
    ("crates/foreman/src/outbound/gitleaks.rs", 1),
    // 叫 `cswap list --json` 讀這台帳號的 7 天用量：只讀，參數寫死。
    ("crates/foreman/src/pace_watch.rs", 1),
    // 叫 `journalctl`，只讀這台的服務紀錄。
    ("crates/foreman/src/worker/checkup.rs", 1),
    ("crates/foreman/src/worker/fake_ai.rs", 3),
    ("crates/foreman/src/worker/run.rs", 2),
    ("crates/foreman/src/worker/service.rs", 1),
    ("crates/foreman/src/workspace/git.rs", 1),
];

/// 只拿推送的字來比對的檔，與它裡面不准出現的（起程式、叫 git 的入口）。
const COMPARES: &str = "crates/foreman/src/guard/github.rs";
const STARTERS: &[&str] = &[
    "process",
    "Command",
    "workspace",
    "outbound",
    "engine",
    "worker",
];

/// `gh` 准在別處叫的（前兩個字）。
const GH_READS: &[&str] = &[
    "pr view",
    "pr list",
    "pr merge",
    "pr close",
    "pr checks",
    "issue view",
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

/// （相對 repo 的路徑, 去掉註解行的內容）。
fn sources() -> Vec<(String, String)> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for krate in ["crates/foreman/src", "crates/foreman-core/src"] {
        rust_files(&repo.join(krate), &mut files);
    }
    files.sort();
    files
        .into_iter()
        .map(|f| {
            let rel = f
                .strip_prefix(&repo)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let text: Vec<String> = std::fs::read_to_string(&f)
                .unwrap()
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .map(str::to_string)
                .collect();
            (rel, text.join("\n"))
        })
        .collect()
}

fn in_outbound(rel: &str) -> bool {
    rel.starts_with("crates/foreman/src/outbound/")
}

#[test]
fn git_push_only_in_the_outbound_gate() {
    let needle = concat!("\"pu", "sh\"");
    let all = sources();
    let (_, compares) = all.iter().find(|(rel, _)| rel == COMPARES).unwrap();
    for starter in STARTERS {
        assert!(
            !compares.contains(starter),
            "{COMPARES} 只准比對字，出現了 {starter}：會起程式的話不能當例外"
        );
    }
    let found: Vec<String> = all
        .into_iter()
        .filter(|(rel, text)| {
            text.contains(needle)
                && rel != COMPARES
                && !in_outbound(rel)
                && rel != "crates/foreman/src/engine/program/workspace/cleanup.rs"
        })
        .map(|(rel, _)| rel)
        .collect();
    assert!(
        found.is_empty(),
        "這些檔直接推送，沒經過送出前的關口（outbound）：{found:?}"
    );
}

#[test]
fn gh_writes_only_in_the_outbound_gate() {
    let needle = concat!("gh.ca", "ll(&[");
    let mut bad = Vec::new();
    let mut seen = 0;
    for (rel, text) in sources() {
        let flat: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        for (i, _) in flat.match_indices(needle) {
            seen += 1;
            let rest = &flat[i + needle.len()..];
            let words: Vec<&str> = rest.split('"').skip(1).step_by(2).take(2).collect();
            let what = words.join(" ");
            if !GH_READS.contains(&what.as_str())
                && !in_outbound(&rel)
                && rel != "crates/foreman/src/github/fake.rs"
            {
                bad.push(format!("{rel}：gh {what}"));
            }
        }
    }
    assert!(seen >= 7, "只找到 {seen} 處 gh 呼叫，搜的寫法可能過期");
    assert!(
        bad.is_empty(),
        "這些 gh 動作會把東西送上 GitHub，要改走送出前的關口（outbound）：{bad:?}"
    );
}

#[test]
fn gh_api_only_reads_and_only_for_the_two_check_questions() {
    let needle = concat!(".a", "pi(");
    let found: Vec<String> = sources()
        .into_iter()
        .filter(|(_, text)| text.contains(needle))
        .map(|(rel, _)| rel)
        .collect();
    let only = ["no_ci.rs", "no_machine.rs"]
        .map(|f| format!("crates/foreman/src/engine/program/github/{f}"));
    assert_eq!(
        found, only,
        "查 GitHub 資料的入口只給判讀沒開機器、沒有自動檢查用"
    );
    let all = sources();
    let (_, gh) = all
        .iter()
        .find(|(rel, _)| rel == "crates/foreman/src/github/gh.rs")
        .unwrap();
    assert!(
        gh.contains("pub fn api(&self, path: &str)")
            && gh.contains("self.real(&[\"api\", &full], None, false)"),
        "`Gh::api` 只准收路徑、只准送路徑：帶方法或欄位就能寫東西到 GitHub"
    );
}

#[test]
fn check_logs_are_only_read_and_only_by_one_file() {
    let needle = concat!(".job", "_log(");
    let all = sources();
    let found: Vec<&str> = (all.iter())
        .filter(|(_, text)| text.contains(needle))
        .map(|(rel, _)| rel.as_str())
        .collect();
    assert_eq!(
        found,
        ["crates/foreman/src/engine/program/github/ci_log.rs"]
    );
    let (_, gh) = (all.iter())
        .find(|(rel, _)| rel == "crates/foreman/src/github/gh.rs")
        .unwrap();
    for part in [
        "pub fn job_log(&self, job: u64, limit: Duration, max: usize)",
        "let path = format!(\"actions/jobs/{job}/logs\");",
        "let full = format!(\"repos/{}/{path}\", self.repo);",
        "let args = [\"api\", \"--allow-escape-sequences\", &full];",
    ] {
        assert!(
            gh.contains(part),
            "`Gh::job_log` 只准收數字、只准送這一條讀的路徑：少了「{part}」"
        );
    }
}

#[test]
fn whether_the_repo_is_public_is_only_asked_by_the_checks_step() {
    let needle = concat!(".visi", "bility(");
    let all = sources();
    let found: Vec<&str> = (all.iter())
        .filter(|(_, text)| text.contains(needle))
        .map(|(rel, _)| rel.as_str())
        .collect();
    assert_eq!(found, ["crates/foreman/src/engine/program/run_checks.rs"]);
    let (_, gh) = (all.iter())
        .find(|(rel, _)| rel == "crates/foreman/src/github/gh.rs")
        .unwrap();
    let from = gh.find("pub fn visibility(&self)").expect("入口改了樣子");
    let body = &gh[from..from + gh[from..].find("\n    }\n").unwrap()];
    for part in [
        "let full = format!(\"repos/{}\", self.repo);",
        "self.start(&[\"api\", &full], None, false, limit)",
    ] {
        assert!(
            body.contains(part),
            "`Gh::visibility` 不收參數、只准送這一條讀的路徑：少了「{part}」"
        );
    }
}

#[test]
fn who_sees_the_repo_is_only_asked_before_keeping_a_dropped_job() {
    let all = sources();
    let files_with = |needle: &str| -> Vec<String> {
        (all.iter())
            .filter(|(_, text)| text.contains(needle))
            .map(|(rel, _)| rel.clone())
            .collect()
    };
    assert_eq!(
        files_with(concat!(".who_", "sees(")),
        ["crates/foreman/src/engine/program/github/seen.rs"]
    );
    assert_eq!(
        files_with(concat!("seen_by_", "others(")),
        [
            "crates/foreman/src/engine/program/github/seen.rs",
            "crates/foreman/src/engine/program/workspace/tidy.rs"
        ]
    );
    let (_, gh) = (all.iter())
        .find(|(rel, _)| rel == "crates/foreman/src/github/gh.rs")
        .unwrap();
    let from = gh
        .find("pub fn who_sees(&self, ask: SeenAsk)")
        .expect("入口改了樣子");
    let body = &gh[from..from + gh[from..].find("\n    }\n").unwrap()];
    for part in [
        "SeenAsk::Repo => format!(\"repos/{}\", self.repo),",
        "SeenAsk::Collaborators => format!(\"repos/{}/collaborators?per_page=2\", self.repo),",
        "SeenAsk::Invitations => format!(\"repos/{}/invitations?per_page=1\", self.repo),",
        "self.start(&[\"api\", &full], None, false, limit)",
    ] {
        assert!(
            body.contains(part),
            "`Gh::who_sees` 只收三種、只准送這三條讀的路徑：少了「{part}」"
        );
    }
}

#[test]
fn programs_are_started_only_in_the_listed_files() {
    let needle = concat!("Command::", "new(");
    let found: Vec<(String, usize)> = sources()
        .into_iter()
        .map(|(rel, text)| {
            let n = text.matches(needle).count();
            (rel, n)
        })
        .filter(|(_, n)| *n > 0)
        .collect();
    let want: Vec<(String, usize)> = SPAWNS.iter().map(|(f, n)| ((*f).to_string(), *n)).collect();
    assert_eq!(
        found, want,
        "起程式的地方變了：新加的要確定不會把東西送上 GitHub（會的話改走 outbound），再登記進 SPAWNS"
    );
    assert_eq!(SPAWNS.len(), 14, "清單長度跟審過的不一樣");
}
