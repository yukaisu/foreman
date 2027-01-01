//! 假 AI 的行格式：AI 的一行輸出是哪一種，以及送進 AI 輸入的那一行怎麼組與解。工人經 `launch::FakeAi` 用它，
//! 假 AI 自己印的時候也用這一份。別種 AI 的格式寫在它自己的 `Launcher` 實作（Claude Code 的在 `claude.rs`），
//! 工人本體不動；`Line` 是各種 AI 共用的判讀結果。
//!
//! 一行一個 JSON：`{"type":"keep_alive"}` 是維持連線，`{"type":"session","id":"<編號>"}` 是「對話開了」，
//! `{"type":"result","outcome":{…跟 Outcome 一樣…}}` 是結果行（可以多一欄 `files_said`，跟 `FilesSaid` 一樣；
//! 也可以多 `criteria`、`criteria_check` 兩欄，跟 `CriteriaSaid` 的兩欄一樣；多 `form` 一欄，跟 `FormSaid` 一樣），
//! `{"type":"heard","id":"<uuid>"}` 是「讀到了送進去的那一句」（學 Claude Code 加 `--replay-user-messages` 時的回報），
//! `{"type":"said","text":"…"}` 是 AI 說的一段話；`{"type":"call","id":"…","tool":"…","input":{…}}` 是叫了一次工具、
//! `{"type":"back","id":"…","content":…}` 是那次工具回來的內容（假 AI `fake: did` 印，`did_lines`）；
//! 派工單帶 `guard` 時：`{"type":"hello","ok":true}` 是「會先問」（`ok` 是假的、帶 `why` 是不支援），
//! `{"type":"ask","id":"…","tool":"…","input":{…}}` 是「要用工具，准不准」（沒有 `tool` 算不認得的詢問；多 `mode` 一欄是
//! 「模型判斷沒開著，現在是這個模式」，多 `agent` 一欄是「小幫手下的」），`{"type":"denied","id":"…","tool":"…","by":"auto_mode","why":"…"}` 是「放行之後
//! AI 那邊自己擋下」（沒有 `by` 是分不出誰擋的）；
//! 其他（不是 JSON、`type` 是別的、純文字）都算一般輸出。
//! 送進 AI 輸入的一行：`{"type":"user","text":"…","uuid":"<uuid>"}`（題目與插話都是這種）；
//! 派工單帶 `guard` 時第一行先送 `{"type":"hello"}`，回答詢問送 `{"type":"answer","id":"…","deny":…,"why":…}`、
//! 回錯送 `{"type":"answer","id":"…","error":"…"}`。

use super::helpers::ToolBack;
use super::message::{BadForm, CriteriaSaid, FilesSaid, FormSaid, Outcome};
use crate::guard::{Ask, Verdict, deny_text};
use serde_json::{Value, json};
use std::path::PathBuf;

/// AI 叫的一次工具：編號（配結果用）、工具名、參數原樣。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub id: String,
    pub tool: String,
    pub input: Value,
}

/// AI 的一行輸出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// 一般輸出：算 AI 有在動。
    Output,
    /// 維持連線：AI 閒著時也會定時送，不算有在動，不然卡死了「最後一次有輸出」也一直往後。
    KeepAlive,
    /// 對話開了，帶對話編號。工人記下來，下一次執行拿它接回同一段對話。
    Session(String),
    /// 讀得懂的結果行，與 AI 一起交的「做了什麼、改了哪些檔」（沒交是 `None`）、完成條件與逐條結果、
    /// 文字與題目那五樣（沒交的是空的）。
    Result(Outcome, Option<FilesSaid>, CriteriaSaid, Box<FormSaid>),
    /// `type` 是 `result` 但內容讀不懂，帶哪一格為什麼、與其他讀得懂的部分。不帶原文：AI 自己的對話紀錄裡有。
    BadResult(Box<BadForm>),
    /// AI 讀到我們送的一句，帶那句的 uuid（`message::chat_uuid`、`prompt_uuid`）。
    Heard(String),
    /// AI 說的一段話（不含工具呼叫）；`text` 可以是空的（只有工具呼叫的那種），這時 `doing` 是工具呼叫的說明。
    /// 工人拿它寫 `ai-said.jsonl` 與回報的「在做什麼」（`run.rs` 的 `note_said`）。
    /// `calls` 是同一行裡的工具呼叫，給工人數「同一個動作同樣的結果」（`repeat.rs`）；只有呼叫、沒說話也沒說明時
    /// `text` 空、`doing` 空，`note_said` 照舊什麼都不寫。
    Said {
        text: String,
        doing: Option<String>,
        calls: Vec<Call>,
    },
    /// AI 回了起來後那一行註冊（`Launcher::hello`）：`Ok` 是確認每個動作會先問；`Err` 帶為什麼不算確認。
    Hello(Result<(), String>),
    /// AI 要用一次工具、問准不准；`id` 照原樣放進回答（`Launcher::answer_line`）。
    /// `off` 有值是「那一刻 AI 自己的模型判斷沒開著」，帶它說的模式：清單以外的動作沒有人判，工人不准並收掉 AI。
    /// 不放進 `guard::Ask`：那是給清單判的內容，這個不歸清單判。
    Ask {
        id: String,
        ask: Ask,
        off: Option<String>,
    },
    /// AI 那邊自己擋下一次工具（工人剛剛放行的）：`id` 是工具呼叫的編號，`by` 是它的哪一層擋的（`guard::BY_AUTO_MODE`；
    /// 分不出來是空的），`why` 是它寫的原因。
    Denied {
        id: String,
        tool: String,
        by: Option<String>,
        why: String,
    },
    /// 不認得的詢問（回錯，配上「出錯就擋」等於不准）。
    Unknown { id: String },
    /// 一個小幫手真的開始了，帶派它的那次工具呼叫的編號。這三種只有 Claude Code 會印，假 AI 不演。
    HelperStarted(String),
    /// 一個在背後跑的工作結束了：小幫手，或 AI 自己開的指令（編號對不到派工的就不是小幫手，`helpers.rs` 不管它）。
    HelperEnded {
        id: String,
        status: Option<String>,
        /// 用了幾次工具、花了幾毫秒。
        tools: Option<u64>,
        ms: Option<u64>,
        /// 主 AI 拿不拿得到它的回報；沒寫或不認得的字是空的。
        reported: Option<bool>,
    },
    /// 主 AI 收到工具結果（一行可能有好幾個）；小幫手收到的不算。
    ToolDone(Vec<ToolBack>),
}

#[expect(
    clippy::too_many_lines,
    reason = "Claude Code 印的每一種行認成什麼，一種一段"
)]
pub fn classify(line: &str) -> Line {
    let line = line.trim_end_matches(['\n', '\r']);
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return Line::Output;
    };
    match value.get("type").and_then(Value::as_str) {
        Some("keep_alive") => Line::KeepAlive,
        // 空的編號記下去也接不回，當一般輸出。
        Some("session") => match value.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() => Line::Session(id.to_string()),
            _ => Line::Output,
        },
        Some("result") => {
            let outcome = value
                .get("outcome")
                .map(|o| serde_json::from_value::<Outcome>(o.clone()));
            // 交了 `files_said` 卻讀不懂，整行算讀不懂：當成沒交的話，AI 列錯的清單就不會被對。
            let said = match value.get("files_said") {
                None => Ok(None),
                Some(v) => serde_json::from_value::<FilesSaid>(v.clone()).map(Some),
            };
            // 完成條件那兩欄一樣：交了讀不懂，整行算讀不懂。
            let mut crit = serde_json::Map::new();
            for key in ["criteria", "criteria_check"] {
                if let Some(v) = value.get(key) {
                    crit.insert(key.replace("criteria_check", "check"), v.clone());
                }
            }
            let crit = serde_json::from_value::<CriteriaSaid>(Value::Object(crit));
            // 文字與題目那五樣一樣。
            let (form, mut bad) = FormSaid::read(value.get("form"));
            let outcome = match outcome {
                Some(Ok(outcome)) => Some(outcome),
                Some(Err(e)) => {
                    bad.push(format!("outcome 的格式不對：{e}"));
                    None
                }
                None => {
                    bad.push("outcome 沒填".to_string());
                    None
                }
            };
            let said = said.unwrap_or_else(|e| {
                bad.push(format!("files_said 的格式不對：{e}"));
                None
            });
            let crit = crit.unwrap_or_else(|e| {
                bad.push(format!("完成條件或逐條結果的格式不對：{e}"));
                CriteriaSaid::default()
            });
            match outcome {
                Some(outcome) if bad.is_empty() => {
                    Line::Result(outcome, said, crit, Box::new(form))
                }
                _ => Line::BadResult(Box::new(BadForm::new(bad, said, crit, form))),
            }
        }
        Some("heard") => match value.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() => Line::Heard(id.to_string()),
            _ => Line::Output,
        },
        Some("hello") => Line::Hello(match value.get("ok").and_then(Value::as_bool) {
            Some(true) => Ok(()),
            _ => Err(value
                .get("why")
                .and_then(Value::as_str)
                .unwrap_or("假 AI 沒說會先問")
                .to_string()),
        }),
        Some("ask") => {
            let Some(id) = value.get("id").and_then(Value::as_str) else {
                return Line::Output;
            };
            let text = |name: &str| value.get(name).and_then(Value::as_str).map(str::to_string);
            match value.get("tool").and_then(Value::as_str) {
                Some(tool) => Line::Ask {
                    id: id.to_string(),
                    ask: Ask {
                        tool: tool.to_string(),
                        input: value.get("input").cloned().unwrap_or(Value::Null),
                        agent: text("agent"),
                        cwd: PathBuf::from(value.get("cwd").and_then(Value::as_str).unwrap_or("")),
                        tool_use_id: id.to_string(),
                    },
                    off: text("mode"),
                },
                None => Line::Unknown { id: id.to_string() },
            }
        }
        Some("denied") => {
            let text = |name: &str| value.get(name).and_then(Value::as_str).map(str::to_string);
            Line::Denied {
                id: text("id").unwrap_or_default(),
                tool: text("tool").unwrap_or_default(),
                by: text("by"),
                why: text("why").unwrap_or_default(),
            }
        }
        Some("said") => match value.get("text").and_then(Value::as_str) {
            Some(text) if !text.trim().is_empty() => Line::Said {
                text: text.to_string(),
                doing: None,
                calls: Vec::new(),
            },
            _ => Line::Output,
        },
        // `fake: did` 演的工具呼叫與結果（`did_lines`）。
        Some("call") => match value.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() => Line::Said {
                text: String::new(),
                doing: None,
                calls: vec![Call {
                    id: id.to_string(),
                    tool: (value.get("tool").and_then(Value::as_str))
                        .unwrap_or("")
                        .to_string(),
                    input: value.get("input").cloned().unwrap_or(Value::Null),
                }],
            },
            _ => Line::Output,
        },
        Some("back") => match value.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() => Line::ToolDone(vec![ToolBack {
                id: id.to_string(),
                is_error: false,
                status: None,
                content: value.get("content").cloned().unwrap_or(Value::Null),
            }]),
            _ => Line::Output,
        },
        _ => Line::Output,
    }
}

/// 送進 AI 輸入的那一行（不含換行）；`id` 是這一句的 uuid，假 AI 讀到時照它印「讀到」（`heard_line`）。
pub fn prompt_line(text: &str, id: &str) -> String {
    json!({ "type": "user", "text": text, "uuid": id }).to_string()
}

/// `prompt_line` 那一行帶的 uuid；不是這種行、沒帶回 `None`。
pub fn parse_prompt_uuid(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line.trim_end_matches(['\n', '\r'])).ok()?;
    if value.get("type").and_then(Value::as_str) != Some("user") {
        return None;
    }
    value
        .get("uuid")
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// 「讀到了」那一行（不含換行），假 AI 讀到一句時印。
pub fn heard_line(id: &str) -> String {
    json!({ "type": "heard", "id": id }).to_string()
}

/// AI 說的一段話那一行（不含換行），假 AI `fake: say` 印。
pub fn said_line(text: &str) -> String {
    json!({ "type": "said", "text": text }).to_string()
}

/// 假 AI `fake: did` 印的兩行（不含換行）：一行工具呼叫（`call`）、一行它的結果（`back`），用同一個編號配起來。
/// `did` 是 `{"tool":…,"input":…,"result":…}`，缺的欄位當空的。
pub fn did_lines(id: &str, did: &Value) -> (String, String) {
    let call = json!({
        "type": "call",
        "id": id,
        "tool": did.get("tool").cloned().unwrap_or(Value::Null),
        "input": did.get("input").cloned().unwrap_or(Value::Null),
    });
    let back = json!({
        "type": "back",
        "id": id,
        "content": did.get("result").cloned().unwrap_or(Value::Null),
    });
    (call.to_string(), back.to_string())
}

/// 把 `prompt_line` 組的那一行解回題目；不是這種行回 `None`。
pub fn parse_prompt_line(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line.trim_end_matches(['\n', '\r'])).ok()?;
    if value.get("type").and_then(Value::as_str) != Some("user") {
        return None;
    }
    value
        .get("text")
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// 結果行（不含換行），假 AI 印的就是這個。`said` 是一起交的改檔清單，沒有就不寫這一欄；
/// `crit` 的兩欄、`form`（原樣寫進去的 JSON）沒有也不寫。
pub fn result_line(
    outcome: &Outcome,
    said: Option<&FilesSaid>,
    crit: &CriteriaSaid,
    form: Option<&Value>,
) -> String {
    let mut line = json!({ "type": "result", "outcome": outcome });
    if let Some(said) = said {
        line["files_said"] = json!(said);
    }
    if let Some(c) = &crit.criteria {
        line["criteria"] = json!(c);
    }
    if let Some(c) = &crit.check {
        line["criteria_check"] = json!(c);
    }
    if let Some(form) = form {
        line["form"] = form.clone();
    }
    line.to_string()
}

/// 「對話開了」那一行（不含換行），假 AI 讀完題目後先印這個。
pub fn session_line(id: &str) -> String {
    json!({ "type": "session", "id": id }).to_string()
}

/// 維持連線那一行（不含換行）。
pub const KEEP_ALIVE_LINE: &str = r#"{"type":"keep_alive"}"#;

/// 工人起假 AI 後送的第一行（派工單帶 `guard` 時）。
pub const HELLO_LINE: &str = r#"{"type":"hello"}"#;

/// 假 AI 回註冊的那一行（不含換行）；`why` 有值是「不支援」。
pub fn hello_reply(why: Option<&str>) -> String {
    match why {
        None => json!({ "type": "hello", "ok": true }).to_string(),
        Some(w) => json!({ "type": "hello", "ok": false, "why": w }).to_string(),
    }
}

/// 假 AI 問「要用工具」的那一行（不含換行）；`tool` 是 `None` 演不認得的詢問。
/// `mode` 有值演「模型判斷沒開著」。
pub fn ask_line(
    id: &str,
    tool: Option<&str>,
    input: &Value,
    cwd: &str,
    mode: Option<&str>,
) -> String {
    let mut line = json!({ "type": "ask", "id": id, "input": input, "cwd": cwd });
    if let Some(tool) = tool {
        line["tool"] = json!(tool);
    }
    if let Some(mode) = mode {
        line["mode"] = json!(mode);
    }
    line.to_string()
}

/// 假 AI 說「放行之後自己擋下」的那一行（不含換行）；`by` 是 `None` 演模型沒給判決。
pub fn denied_line(id: &str, tool: &str, by: Option<&str>, why: &str) -> String {
    json!({ "type": "denied", "id": id, "tool": tool, "by": by, "why": why }).to_string()
}

/// 工人回答假 AI 的那一行（不含換行）。
pub fn answer_line(id: &str, verdict: &Verdict) -> String {
    match verdict {
        Verdict::Deny { rule, why, .. } => {
            json!({ "type": "answer", "id": id, "deny": true, "why": deny_text(rule, why) })
        }
        Verdict::Pass => json!({ "type": "answer", "id": id, "deny": false }),
    }
    .to_string()
}

/// 工人回錯給假 AI 的那一行（不含換行）。
pub fn error_line(id: &str, why: &str) -> String {
    json!({ "type": "answer", "id": id, "error": why }).to_string()
}

/// 假 AI 讀到的回答：`Ok(None)` 是准、`Ok(Some(原因))` 是不准、`Err` 是回錯；不是這個 `id` 的回答行回 `None`。
pub fn parse_answer(line: &str, id: &str) -> Option<Result<Option<String>, String>> {
    let value: Value = serde_json::from_str(line.trim_end_matches(['\n', '\r'])).ok()?;
    if value.get("type").and_then(Value::as_str) != Some("answer")
        || value.get("id").and_then(Value::as_str) != Some(id)
    {
        return None;
    }
    if let Some(e) = value.get("error").and_then(Value::as_str) {
        return Some(Err(e.to_string()));
    }
    // 讀不懂的回答（沒有 deny 或不是布林）當不准：學「出錯就擋」。
    match value.get("deny").and_then(Value::as_bool) {
        Some(false) => Some(Ok(None)),
        _ => Some(Ok(Some(
            value
                .get("why")
                .and_then(Value::as_str)
                .unwrap_or("（回答讀不懂）")
                .to_string(),
        ))),
    }
}
