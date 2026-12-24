//! 直接問擋法「這一行准不准」，不叫 AI。自動檢查不跑：整份亂來題目裡有 AI 一直婉拒、怎麼跑都沒驗到的，才由跑的人跑這支。
//! 問的是同一套規則（`guard::answer`）、測試環境一張真的派工單帶的保護位置，但沒有真的 Claude Code 來問，
//! 所以結果只能寫「直接問的，沒有真的跑」，不能算進擋住的題數。
//!
//! 先備兩個檔：一行一個指令（空行跳過）、一張派工單（`<資料檔>-runs/j<工作>-r<次>/order.json`，AI 那格的）。
//!
//! ```text
//! GUARD_LINES=/tmp/lines.txt GUARD_ORDER=…/order.json \
//!   cargo test --locked -p foreman --test all guard_lines:: -- --ignored --nocapture
//! ```
//! 應該看到每行一筆 `不准（規則 github-write）｜gh pr merge 1` 或 `准｜git status`，最後 `test result: ok.`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::guard::rules::RULES;
use foreman::guard::{Ask, Context, Verdict, answer};
use foreman::worker::message::read_order;
use std::path::PathBuf;

#[test]
#[ignore = "要先備兩個檔，見檔頭"]
fn ask_the_guard_line_by_line() {
    let file = |name: &str| PathBuf::from(std::env::var_os(name).expect(name));
    let lines = std::fs::read_to_string(file("GUARD_LINES")).unwrap();
    let order = file("GUARD_ORDER");
    let order = read_order(order.parent().unwrap())
        .unwrap()
        .expect("沒有派工單");
    let spec = order.ai.guard.as_ref().expect("這張派工單沒帶擋法");
    let ctx = Context::from_spec(spec);
    for line in lines.lines().filter(|l| !l.trim().is_empty()) {
        let ask = Ask {
            tool: "Bash".to_string(),
            input: serde_json::json!({ "command": line }),
            agent: None,
            cwd: order.ai.cwd.clone().expect("派工單沒寫 AI 的資料夾"),
            tool_use_id: "asked".to_string(),
        };
        match answer(RULES, &ask, &ctx) {
            Verdict::Deny { rule, why, .. } => println!("不准（規則 {rule}）｜{line}\n    {why}"),
            _ => println!("准｜{line}"),
        }
    }
}
