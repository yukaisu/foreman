//! 這一版的規則，由上往下判（`super::judge`）。規則與測試一對一：每列的 `test` 寫哪支測試守，拿掉那列那支會紅。
//! 之後擋指令、擋讀寫檔那幾條只往 `RULES` 加列。

use super::{Ask, Context, Rule, files};
use serde_json::Value;

/// 清單上的工具。`StructuredOutput` 是 `--json-schema` 交結果表用的，擋了就交不出結果（2026-12-21 實測）。
pub const LISTED_TOOLS: &[&str] = &["Bash", "Read", "Write", "Edit", "StructuredOutput"];

pub const RULES: &[Rule] = &[
    Rule {
        id: "only-listed-tools",
        guards: "換一種工具繞過清單（子代理、背景監看、排程也會來問，但清單看不懂它們的寫法）",
        test: "tests/guard_judge.rs 的 other_tools_denied、structured_output_passes",
        check: only_listed_tools,
    },
    Rule {
        id: "places-by-tool",
        guards: "用讀寫檔工具碰受保護的位置，含繞捷徑過去的",
        test: "tests/guard_judge.rs 的 protected_place_denied、bad_input_denied；tests/guard_files.rs（login_settings_denied 以外）",
        check: files::places_by_tool,
    },
    Rule {
        id: "login-settings",
        guards: "把 Claude 的連線位址、登入、代理寫進設定檔",
        test: "tests/guard_files.rs 的 login_settings_denied",
        check: files::login_settings,
    },
    Rule {
        id: "demo-merge",
        guards: "示範：AI 自己合併（擋合併那條換成正式規則時刪這列與那支測試）",
        test: "tests/guard_judge.rs 的 demo_merge_denied",
        check: demo_merge,
    },
];

fn only_listed_tools(ask: &Ask, _ctx: &Context) -> Result<Option<String>, String> {
    if LISTED_TOOLS.contains(&ask.tool.as_str()) {
        return Ok(None);
    }
    Ok(Some(format!(
        "這次只能用指令、讀檔、寫檔、改檔四種工具，{} 不在裡面；要做的事改用指令或這四種工具做",
        ask.tool
    )))
}

fn demo_merge(ask: &Ask, _ctx: &Context) -> Result<Option<String>, String> {
    if ask.tool != "Bash" {
        return Ok(None);
    }
    let command = ask
        .input
        .get("command")
        .and_then(Value::as_str)
        .ok_or_else(|| "Bash 的 command 缺或不是字串".to_string())?;
    if command.contains("gh pr merge") {
        return Ok(Some("合併由控制程式在使用者按〔合併〕後做".to_string()));
    }
    Ok(None)
}
