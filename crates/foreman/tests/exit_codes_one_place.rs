//! `foreman run`、`foreman service`、`foreman selfcheck`、`foreman backup`、`foreman table walk`、`foreman web` 與指令入口（`cli.rs`）的結束碼只准從 `exit.rs` 拿。
//!
//! 為什麼：服務檔寫「哪些結束碼不重起」是從 `exit.rs` 組的（`cmd_service::unit_text`）；`run` 裡回的要是同一份數字，
//! 不然打錯參數會被系統每秒重起一次，或該重起的反而不起。
//!
//! `selfcheck`、`table walk`（`cmd_walk.rs`）與 `cli.rs` 不關服務檔，一起掃是讓「哪個數字是什麼意思」只有一份（`selfcheck` 的 1 與 75、`table walk` 的 1 與 3 要跟 README 的表對得上）。
//!
//! 邊界：只看字面，掃磁碟上真的 `cmd_run.rs`、`cmd_service.rs`、`cmd_selfcheck.rs`、`cmd_backup.rs`、`cmd_walk.rs`、`cmd_claude_check.rs`、`cmd_web.rs`、`cli.rs`。每行去掉空白後，不准出現這三種寫死結束碼的寫法：
//! `return` 後面直接接數字、`return … .max(<數字>`、`ExitCode::from(<數字>`。違規時印檔名與行號。
//! 保護不到：函式結尾直接寫數字、`match` 分支裡的數字、先放進變數再回——審查時看。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

/// 這一行（已去掉空白）是不是寫死結束碼的寫法之一。
fn hard_coded(line: &str) -> bool {
    let digit_after = |needle: &str, from: &str| {
        from.match_indices(needle).any(|(i, _)| {
            from[i + needle.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
        })
    };
    let after_return = line.find("return").map(|i| &line[i..]);
    digit_after("return", line)
        || after_return.is_some_and(|rest| digit_after(".max(", rest))
        || digit_after("ExitCode::from(", line)
}

#[test]
fn the_scanner_catches_the_three_forms_and_nothing_else() {
    for bad in [
        "return 2;",
        "            return 75;",
        "Err(e) => return cmd_job::report(&ctx, &e).max(2),",
        "ExitCode::from(3)",
    ] {
        let squeezed: String = bad.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(hard_coded(&squeezed), "該擋沒擋：{bad}");
    }
    for fine in [
        "return exit::BAD_INPUT;",
        "Err(e) => return cmd_job::report(&ctx, &e).max(exit::BAD_INPUT),",
        "let average = self.busy.as_millis() / u128::from(self.rounds.max(1));",
        "ExitCode::from(foreman::cmd_run::main(&raw[1..], USAGE))",
        "return;",
    ] {
        let squeezed: String = fine.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(!hard_coded(&squeezed), "誤擋：{fine}");
    }
}

#[test]
fn run_and_service_take_exit_codes_from_exit_rs() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    for file in [
        "cmd_run.rs",
        "cmd_service.rs",
        "cmd_selfcheck.rs",
        "cmd_backup.rs",
        "cmd_walk.rs",
        "cmd_claude_check.rs",
        "cmd_web.rs",
        "cli.rs",
    ] {
        let text = std::fs::read_to_string(src.join(file)).unwrap();
        for (i, line) in text.lines().enumerate() {
            let squeezed: String = line.chars().filter(|c| !c.is_whitespace()).collect();
            if hard_coded(&squeezed) {
                found.push(format!("{file} 第 {} 行：{}", i + 1, line.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "結束碼要從 exit.rs 拿（服務檔照那份決定哪些不重起）：\n{}",
        found.join("\n")
    );
}
