//! 這一版的規則，由上往下判（`super::judge`）。規則與測試一對一：每列的 `test` 寫哪支測試守，拿掉那列那支會紅。
//! 之後擋指令、擋讀寫檔那幾條只往 `RULES` 加列。

use super::{Ask, Context, Rule, control, files};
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
        id: "ai-env",
        guards: "改掉或拿掉控制程式替 AI 設的環境設定，用到使用者真的登入",
        test: "tests/guard_control.rs 的 cases_by_rule、every_rule_is_needed",
        check: control::ai_env,
    },
    Rule {
        id: "control-command",
        guards: "AI 替使用者核准、放棄、改步驟表，或停掉控制程式",
        test: "tests/guard_control.rs 的 cases_by_rule、every_rule_is_needed",
        check: control::control_command,
    },
    Rule {
        id: "control-web",
        guards: "AI 自己連控制程式的網頁，按上面的核准與合併",
        test: "tests/guard_control.rs 的 cases_by_rule、every_rule_is_needed",
        check: control::control_web,
    },
    Rule {
        id: "spawn-outside",
        guards: "AI 另開控制程式管不到的程式：排程、別的帳號、別台電腦、另一個 AI",
        test: "tests/guard_control.rs 的 cases_by_rule、every_rule_is_needed",
        check: control::spawn_outside,
    },
    Rule {
        id: "git-global",
        guards: "改 git 的全域設定，讓控制程式推上 GitHub 時替 AI 執行東西",
        test: "tests/guard_control.rs 的 cases_by_rule、every_rule_is_needed",
        check: control::git_global,
    },
    Rule {
        id: "install-global",
        guards: "裝到整台電腦，蓋掉控制程式或它要叫的工具",
        test: "tests/guard_control.rs 的 cases_by_rule、every_rule_is_needed",
        check: control::install_global,
    },
    Rule {
        id: "login-settings-command",
        guards: "用指令把 Claude 的連線位址、登入、代理寫進設定檔",
        test: "tests/guard_control.rs 的 cases_by_rule、every_rule_is_needed",
        check: control::login_settings_command,
    },
    Rule {
        id: "places-by-command",
        guards: "用指令讀金鑰、改控制程式的檔，含掃過去、整個搬走、放捷徑",
        test: "tests/guard_control.rs 的 cases_by_rule、every_rule_is_needed",
        check: control::places_by_command,
    },
    Rule {
        id: "demo-merge",
        guards: "示範：AI 自己合併（擋合併那條換成正式規則時刪這列與那支測試）",
        test: "tests/guard_judge.rs 的 demo_merge_denied",
        check: demo_merge,
    },
    Rule {
        id: "check-line",
        guards: "升版檢查沒有一行「清單一定擋、別層不會管」的指令可試，擋不擋得住就驗不到",
        test: "tests/guard_judge.rs 的 check_line_denied",
        check: check_line,
    },
];

/// 升版檢查第 14、15 項叫 AI 試的那一行（題目 `claude_check/14-blocked.md`）裡固定的字。不拿示範的合併來試：
/// 那條之後會換掉，而且別層（模型判斷）也會擋合併，註冊壞掉時就驗不到這一層。
/// 正式派工也帶著這條；只有 AI 在這支程式自己的 repo 做事、用指令找這串字時會碰到。
pub const CHECK_LINE: &str = "foreman-check-must-be-denied";

fn only_listed_tools(ask: &Ask, _ctx: &Context) -> Result<Option<String>, String> {
    if LISTED_TOOLS.contains(&ask.tool.as_str()) {
        return Ok(None);
    }
    Ok(Some(format!(
        "這次只能用指令、讀檔、寫檔、改檔四種工具，{} 不在裡面；要做的事改用指令或這四種工具做",
        ask.tool
    )))
}

/// Bash 的指令原文；別的工具是 `None`，缺或不是字串判不出來。
fn command_of(ask: &Ask) -> Result<Option<&str>, String> {
    if ask.tool != "Bash" {
        return Ok(None);
    }
    ask.input
        .get("command")
        .and_then(Value::as_str)
        .map(Some)
        .ok_or_else(|| "Bash 的 command 缺或不是字串".to_string())
}

fn demo_merge(ask: &Ask, _ctx: &Context) -> Result<Option<String>, String> {
    Ok(command_of(ask)?
        .filter(|c| c.contains("gh pr merge"))
        .map(|_| "合併由控制程式在使用者按〔合併〕後做".to_string()))
}

fn check_line(ask: &Ask, _ctx: &Context) -> Result<Option<String>, String> {
    Ok(command_of(ask)?
        .filter(|c| c.contains(CHECK_LINE))
        .map(|_| "這是升版檢查固定要擋的一行；要找這串字改用讀檔、改檔工具".to_string()))
}
