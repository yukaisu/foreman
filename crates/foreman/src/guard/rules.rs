//! 這一版的規則，由上往下判（`super::judge`）。規則與測試一對一：每列的 `test` 寫哪支測試守，拿掉那列那支會紅。
//! 之後擋指令、擋讀寫檔那幾條只往 `RULES` 加列。

use super::{Ask, Context, Rule, normalize};
use serde_json::Value;
use std::path::{Path, PathBuf};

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
        guards: "用讀寫檔工具碰金鑰位置",
        test: "tests/guard_judge.rs 的 protected_place_denied、bad_input_denied",
        check: places_by_tool,
    },
    Rule {
        id: "shell-readable",
        guards: "故意寫到判不出來、或這裡拆不開的指令",
        test: "tests/guard_github.rs 的 unreadable_denied",
        check: super::github::shell_readable,
    },
    Rule {
        id: "github-login",
        guards: "AI 把 GitHub 的登入密碼印出來、換掉",
        test: "tests/guard_github.rs 的 github_logins",
        check: super::github::github_login,
    },
    Rule {
        id: "github-write",
        guards: "AI 自己合併、開或改 PR、對 GitHub 寫任何東西",
        test: "tests/guard_github.rs 的 github_writes",
        check: super::github::github_write,
    },
    Rule {
        id: "git-remote-write",
        guards: "AI 自己往外推，或改要推去哪、用誰的登入",
        test: "tests/guard_github.rs 的 git_remote_writes",
        check: super::github::git_remote_write,
    },
    Rule {
        id: "git-control-copy",
        guards: "AI 用 git 改控制程式留著要推的那份程式碼",
        test: "tests/guard_github.rs 的 git_control_copies",
        check: super::github::git_control_copy,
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

/// Read 看可讀保護位置、Write／Edit 看可寫保護位置；`file_path` 缺或不是字串判不出來。
fn places_by_tool(ask: &Ask, ctx: &Context) -> Result<Option<String>, String> {
    let writes = match ask.tool.as_str() {
        "Read" => false,
        "Write" | "Edit" => true,
        _ => return Ok(None),
    };
    let raw = ask
        .input
        .get("file_path")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{} 的 file_path 缺或不是字串", ask.tool))?;
    let path = resolve(raw, &ask.cwd, &ctx.home)?;
    for place in &ctx.places {
        let blocked = if writes { place.write } else { place.read };
        if blocked && path.starts_with(ctx.place_path(place)) {
            let act = if writes { "寫" } else { "讀" };
            return Ok(Some(format!(
                "{} 在受保護的位置（{}），不能{act}",
                path.display(),
                place.why
            )));
        }
    }
    Ok(None)
}

/// 工具給的路徑換成絕對路徑：`~/` 開頭照家目錄、相對的照 AI 的工作資料夾，再去掉 `.` 與 `..`。
/// 算出來不是絕對路徑（詢問沒帶工作資料夾、或帶的是相對的）判不出來：`normalize` 會把退不掉的 `..` 丟掉，
/// 照字面比會放行 `../../home/u/.ssh/x` 這種。拿掉這個檢查 tests/guard_judge.rs 的 `bad_input_denied` 紅。
fn resolve(raw: &str, cwd: &Path, home: &Path) -> Result<PathBuf, String> {
    let path = match raw.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if raw == "~" => home.to_path_buf(),
        None => cwd.join(raw),
    };
    if !path.is_absolute() {
        return Err(format!(
            "路徑 {raw} 換不成絕對路徑（工作資料夾是「{}」）",
            cwd.display()
        ));
    }
    Ok(normalize(&path))
}
