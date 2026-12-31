//! 你在編輯器（VSCode 等）開著某段對話沒：讀 Claude Code 的登記資料夾（`<設定資料夾>/sessions/`）。
//!
//! Claude Code 每開一段對話就在那裡放一個 `<程序編號>.json`，寫著哪段對話（`sessionId`）、誰開的（`entrypoint`：
//! 程式用 `-p` 起的是 `sdk-cli`，VSCode 是 `claude-vscode`）、程序編號（`pid`）與程序的開始時間（`procStart`，
//! 等於 `/proc/<程序編號>/stat` 第 22 欄）。接回舊對話時編號不變（2026-12-18 在這台機器看了 8 筆 VSCode 對話）。
//!
//! 為什麼讀一份 Claude Code 沒公開承諾格式的東西：只讀不寫；同資料夾的 `.key` 是它的金鑰檔，不讀；
//! 讀不懂時照常起 AI、頁頂亮提醒（`Gate::set_editor`），退回改前的行為，不默默放過。
//! 程式開的那一側升版檢查第 13 項會驗（`entrypoint` 還是 `sdk-cli`），編輯器那一側沒有自動檢查。
//! 在終端機互動開的是 `cli`（2026-12-22 用 2.1.354 試過），一樣算你開著；`/exit` 或關掉終端機，登記就沒了。
//!
//! 舊登記不算：編輯器當掉時登記會留著，所以要程序還活著、而且開始時間對得上（程序編號被別支重用也分得出）。

use crate::read_file::{RUN_FILE_MAX, read_regular, text};
use serde_json::Value;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// 程式起的 Claude Code 的 `entrypoint`；這種不算「你開著」（就是控制程式自己或別的程式）。
pub const PROGRAM_ENTRY: &str = "sdk-cli";

/// 查一段對話的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Editor {
    /// 沒有人用編輯器開著（登記資料夾不存在也算：沒裝過編輯器版）。
    Closed,
    /// 有：開著它的程序編號。
    Open { pid: u32 },
    /// 有登記讀不懂（JSON 壞、缺欄位）；帶給人看的一句。照常起 AI，頁頂亮提醒。
    Unreadable(String),
}

/// Claude Code 的設定資料夾：AI 環境或這支程式的 `CLAUDE_CONFIG_DIR`，沒設是 `~/.claude`。找不到家目錄回空的。
pub fn config_dir(ai_env: Option<&str>) -> Option<PathBuf> {
    config_dir_in(&|name| match (name, ai_env) {
        ("CLAUDE_CONFIG_DIR", Some(dir)) => Some(OsString::from(dir)),
        _ => std::env::var_os(name),
    })
}

/// 照 `env` 給的環境認設定資料夾：`CLAUDE_CONFIG_DIR` 有設（不是空字串）照它，不然是 `HOME` 底下的 `.claude`；
/// 兩個都沒有回空的。別支程式的環境（走通道連進來的那支）也用這條，規則只寫這一份。
pub fn config_dir_in(env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    match env("CLAUDE_CONFIG_DIR") {
        Some(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        _ => Some(PathBuf::from(env("HOME")?).join(".claude")),
    }
}

/// 登記資料夾的預設位置：設定資料夾底下的 `sessions`。找不到家目錄回空的（不查）。
pub fn sessions_dir(ai_env: Option<&str>) -> Option<PathBuf> {
    Some(config_dir(ai_env)?.join("sessions"))
}

/// `session` 這段對話有沒有人用編輯器開著。有一筆對得上又活著就是開著（就算別的登記讀不懂）；
/// 沒有開著、但有登記讀不懂，回讀不懂。別段對話的登記只要 `sessionId` 讀得到就不再看其他欄位。
pub fn check(sessions: &Path, session: &str) -> Editor {
    let entries = match std::fs::read_dir(sessions) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Editor::Closed,
        Err(e) => return Editor::Unreadable(format!("{} 讀不到：{e}", sessions.display())),
    };
    let mut bad: Option<String> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        match one(&path, session) {
            Ok(Some(pid)) => return Editor::Open { pid },
            Ok(None) => {}
            Err(why) => {
                bad.get_or_insert(why);
            }
        }
    }
    bad.map_or(Editor::Closed, Editor::Unreadable)
}

/// 一筆登記：是這段對話、不是程式開的、程序活著且開始時間對得上，回程序編號。
fn one(path: &Path, session: &str) -> Result<Option<u32>, String> {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().to_string());
    let text = match read_regular(path, RUN_FILE_MAX).and_then(|(b, _)| text(b)) {
        Ok(t) => t,
        // 讀的當下剛好被刪掉（那段對話剛關）：當成沒有。
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{name} 讀不到：{e}")),
    };
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{name} 不是 JSON：{e}"))?;
    let Some(id) = v["sessionId"].as_str() else {
        return Err(format!("{name} 沒有 sessionId"));
    };
    if id != session {
        return Ok(None);
    }
    let (Some(pid), Some(start), Some(entry)) = (
        v["pid"].as_u64().and_then(|p| u32::try_from(p).ok()),
        v["procStart"].as_str(),
        v["entrypoint"].as_str(),
    ) else {
        return Err(format!("{name} 少了 pid、procStart 或 entrypoint"));
    };
    if entry == PROGRAM_ENTRY {
        return Ok(None);
    }
    Ok((proc_start(pid).as_deref() == Some(start)).then_some(pid))
}

/// 這段對話是不是使用者開著的分頁：登記寫 `interactive`、程序還活著。同一段另有活著的背景登記時不算。
/// 讀不到、讀不懂的都不算（跟 `check` 相反：那裡是照常起 AI，這裡是替使用者按，寧可不收）。
pub fn is_tab(sessions: &Path, session: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(sessions) else {
        return false;
    };
    let kinds = entries.flatten().filter_map(|e| {
        let path = e.path();
        let json = path.extension().and_then(|x| x.to_str()) == Some("json");
        if !json || !matches!(one(&path, session), Ok(Some(_))) {
            return None;
        }
        let v: Value = serde_json::from_slice(&read_regular(&path, RUN_FILE_MAX).ok()?.0).ok()?;
        Some(v["kind"] == "interactive")
    });
    let kinds: Vec<bool> = kinds.collect();
    !kinds.is_empty() && kinds.iter().all(|tab| *tab)
}

/// 登記資料夾裡 `session` 這段對話那一筆的 `entrypoint`（不管程序還在不在）；沒有、或讀不懂回空的。
/// 升版檢查第 13 項拿它驗「程式開的那一側登記還讀得懂、還寫 `sdk-cli`」。
pub fn entry_of(sessions: &Path, session: &str) -> Option<String> {
    std::fs::read_dir(sessions).ok()?.flatten().find_map(|e| {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("json") {
            return None;
        }
        let v: Value = serde_json::from_slice(&read_regular(&path, RUN_FILE_MAX).ok()?.0).ok()?;
        (v["sessionId"].as_str() == Some(session))
            .then(|| v["entrypoint"].as_str().map(str::to_string))
            .flatten()
    })
}

/// `/proc/<pid>/stat` 第 22 欄（程序開始的時間）；程序不在回空的。第 2 欄是放在括號裡的程式名、可能有空白，
/// 所以從最後一個 `)` 之後數（那裡是第 3 欄）。
pub fn proc_start(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after = &stat[stat.rfind(')')? + 1..];
    after.split_whitespace().nth(19).map(str::to_string)
}
