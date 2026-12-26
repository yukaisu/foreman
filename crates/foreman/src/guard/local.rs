//! 本機的保護位置清單：每台電腦一份 `~/.config/foreman/guard.toml`（位置由 `default_file` 算），加在程式裡那幾處後面。
//! 本機路徑不能寫進原始碼，放在這裡。長相與每一欄見 README〈本機保護清單〉；控制程式只讀不寫。
//!
//! 規矩：
//! - 讀不懂一律回錯，不略過看不懂的那一條：略過等於默默少擋。拿到錯的一方先不起 AI（`worker/watch.rs` 的 `guard_check`）。
//! - `deny_lists` 指的那份 Claude Code 設定每次當場讀，不另抄一份：抄兩份遲早對不上。
//! - 要加欄位就在 `LocalPlace` 加同名的。
//!
//! 刻意不處理：「會不會蓋住家目錄」只看字面，不跟著捷徑走；設定檔裡 `Edit`、`Bash` 這類別的規則不讀。

use super::{Place, PlaceKind, normalize};
use crate::read_file::{RUN_FILE_MAX, read_linked, text};
use serde::Deserialize;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

const FORMAT: u32 = 1;

/// 從 `deny_lists` 讀來的位置，給 AI 看的理由。
const FROM_LIST: &str = "你自己設的擋讀清單";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u32,
    /// Claude Code 設定檔的絕對路徑：讀它 `permissions.deny` 裡的 `Read(…)`，每一處讀寫都擋。
    #[serde(default)]
    deny_lists: Vec<PathBuf>,
    #[serde(default, rename = "place")]
    places: Vec<LocalPlace>,
}

/// 設定檔的一段 `[[place]]`。跟派工單的 `Place` 分開：這裡不認得的欄位要擋——TOML 裡寫在 `[[place]]` 後面的
/// `deny_lists` 會變成那一段的欄位，不擋就默默不見；派工單的不擋，舊派工單才照讀。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalPlace {
    path: String,
    read: bool,
    write: bool,
    why: String,
    #[serde(default)]
    kind: PlaceKind,
    #[serde(default)]
    steady: bool,
}

/// 設定資料夾：`$XDG_CONFIG_HOME`，沒設（或不是絕對路徑）用 `~/.config`。兩個都沒有回空的。
pub fn config_home(xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let abs = |v: Option<OsString>| v.map(PathBuf::from).filter(|p| p.is_absolute());
    abs(xdg).or_else(|| abs(home).map(|h| h.join(".config")))
}

/// 設定檔放哪：設定資料夾底下的 `foreman/guard.toml`。
pub fn default_file(xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    Some(config_home(xdg, home)?.join("foreman").join("guard.toml"))
}

/// 讀設定檔，回它寫的與擋讀清單來的每一處（路徑都是絕對的）。檔不在回 `None`；讀不懂回錯，寫哪個檔、哪一條，
/// 不印設定檔原文。TOML 本身讀不懂一次只說第一個錯；讀得懂之後的（路徑、擋讀的寫法）一次全列。
pub fn load(file: &Path, home: &Path) -> Result<Option<Vec<Place>>, String> {
    let text = match read_linked(file, RUN_FILE_MAX).and_then(text) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{} 讀不到：{e}", file.display())),
    };
    let at = file.display();
    let parsed: File = toml::from_str(&text).map_err(|e| {
        let line = e.span().map_or(String::new(), |s| {
            let before = text.get(..s.start).unwrap_or(&text);
            format!(" 第 {} 行", before.matches('\n').count() + 1)
        });
        format!("{at}{line}：{}", e.message())
    })?;
    if parsed.format != FORMAT {
        return Err(format!(
            "{at}：format 是 {}，只認得 {FORMAT}",
            parsed.format
        ));
    }
    let (mut places, mut wrong) = (Vec::new(), Vec::new());
    for p in parsed.places {
        match absolute(&p.path, home) {
            Ok(path) => places.push(Place {
                read: p.read,
                write: p.write,
                ..Place::write_only(path, &p.why, p.kind, p.steady)
            }),
            Err(why) => wrong.push(format!("{at}：path = {:?} {why}", p.path)),
        }
    }
    for list in parsed.deny_lists {
        match denied_reads(&list, home) {
            Ok(paths) => {
                places.extend(paths.into_iter().map(|path| Place::secret(path, FROM_LIST)));
                // 那份清單本身也擋寫：AI 拿掉一條就少擋一處。
                places.push(Place::write_only(
                    normalize(&list),
                    "擋讀清單在這裡，只有使用者改",
                    PlaceKind::OldTools,
                    true,
                ));
            }
            Err(mut e) => wrong.append(&mut e),
        }
    }
    if wrong.is_empty() {
        Ok(Some(places))
    } else {
        Err(wrong.join("；"))
    }
}

/// 路徑裡不收的字：萬用字元、變數與跳脫。照字面收下的話對不到任何檔，等於寫了卻沒擋。
const ODD: [char; 9] = ['*', '?', '[', ']', '{', '}', '!', '$', '\\'];

/// 整條權限規則貼成路徑（`Read(./.env)`、`Edit(//x)`、`write (~/x)`）：第一個括號前面是讀寫檔的工具名就算，
/// 括號裡是什麼不看。資料夾名字真的有括號的（`Photos (old)/x`）不算。
fn is_rule(raw: &str) -> bool {
    const TOOLS: [&str; 7] = [
        "Read",
        "Edit",
        "Write",
        "MultiEdit",
        "NotebookEdit",
        "Glob",
        "Grep",
    ];
    raw.split_once('(').is_some_and(|(tool, _)| {
        TOOLS
            .iter()
            .any(|t| t.eq_ignore_ascii_case(tool.trim_end()))
    })
}

/// 設定檔裡寫的路徑換成絕對的：`~/` 開頭與相對的都照家目錄算。會把整個家目錄或它的上層蓋住的不收：AI 什麼都碰不到。
fn absolute(raw: &str, home: &Path) -> Result<PathBuf, &'static str> {
    if raw.trim().is_empty() {
        return Err("是空的");
    }
    if raw.trim() != raw {
        return Err("頭尾有空白");
    }
    if raw.contains(ODD) || is_rule(raw) {
        return Err("看不懂：直接寫路徑，不收萬用字元與變數；寫資料夾就含底下全部，不用加 /**");
    }
    let path = match raw.strip_prefix("~/") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None if raw.starts_with('~') => return Err("看不懂：~ 後面要接 /"),
        None => home.join(raw),
    };
    if path.components().any(|c| c == Component::ParentDir) {
        return Err("不能有 ..");
    }
    let path = normalize(&path);
    if home.starts_with(&path) {
        return Err("蓋住整個家目錄");
    }
    Ok(path)
}

/// 一份 Claude Code 設定檔 `permissions.deny` 裡的每一條 `Read(…)`。一條都沒有也算錯：多半是指錯檔，或那份清單被清掉了。
fn denied_reads(file: &Path, home: &Path) -> Result<Vec<PathBuf>, Vec<String>> {
    let at = format!("deny_lists 的 {}", file.display());
    let one = |why: String| vec![format!("{at}{why}")];
    if !file.is_absolute() {
        return Err(one(" 不是絕對路徑".to_string()));
    }
    let bytes = read_linked(file, RUN_FILE_MAX).map_err(|e| one(format!(" 讀不到：{e}")))?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| one(format!(" 不是 JSON：{e}")))?;
    let rules = value
        .pointer("/permissions/deny")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| one(" 沒有 permissions.deny 這份清單".to_string()))?;
    let (mut paths, mut wrong) = (Vec::new(), Vec::new());
    for rule in rules {
        let Some(rule) = rule.as_str() else {
            wrong.push(format!("{at} 有一條不是文字"));
            continue;
        };
        // `Read (…)`、前面多一個空白這類也算 Read 的規則、往下判成看不懂；`ReadMcpResource` 是別的工具。
        let other_tool = |rest: &str| rest.starts_with(|c: char| c.is_alphanumeric() || c == '_');
        if rule
            .trim_start()
            .strip_prefix("Read")
            .is_none_or(other_tool)
        {
            continue;
        }
        match read_rule(rule, home) {
            Ok(path) => paths.push(path),
            Err(why) => wrong.push(format!("{at} 的 {rule} {why}")),
        }
    }
    if wrong.is_empty() && paths.is_empty() {
        wrong.push(format!("{at} 一條 Read(…) 都沒有"));
    }
    if wrong.is_empty() {
        Ok(paths)
    } else {
        Err(wrong)
    }
}

/// `Read(//絕對路徑)`、`Read(~/…)`，結尾可以是 `/*`、`/**`（都當成底下全部）。別種寫法不猜。
fn read_rule(rule: &str, home: &Path) -> Result<PathBuf, &'static str> {
    const UNKNOWN: &str = "看不懂：只認 Read(//絕對路徑)、Read(~/路徑)，結尾可以加 /* 或 /**";
    let inner = rule
        .strip_prefix("Read(")
        .and_then(|r| r.strip_suffix(')'))
        .ok_or(UNKNOWN)?;
    // `//` 開頭才是絕對路徑（一個 `/` 是相對那份設定檔的）。
    let raw = match inner.strip_prefix("//") {
        Some(rest) => format!("/{rest}"),
        None if inner.starts_with("~/") => inner.to_string(),
        None => return Err(UNKNOWN),
    };
    let raw = raw
        .strip_suffix("/**")
        .or_else(|| raw.strip_suffix("/*"))
        .unwrap_or(&raw);
    if raw.contains(ODD) {
        return Err(UNKNOWN);
    }
    // `Read(//**)` 去掉結尾是空的：整台電腦。
    absolute(if raw.is_empty() { "/" } else { raw }, home)
}
