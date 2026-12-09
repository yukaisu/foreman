//! AI 的一行輸出是哪一種，以及送進 AI 輸入的那一行怎麼組與解。工人與假 AI 共用這一份。
//!
//! 現在的長相是假 AI 的：一行一個 JSON，`{"type":"keep_alive"}` 是維持連線，
//! `{"type":"result","outcome":{…跟 Outcome 一樣…}}` 是結果行，其他（不是 JSON、`type` 是別的、純文字）都算一般輸出。
//! 之後叫真的 Claude Code 時，它的輸出長得不一樣：那條線加一個把它的行轉成 `Line` 的函式；
//! 送進輸入的那一行（真的長相是 `{"type":"user","message":{"role":"user","content":[…]}}`）改 `prompt_line`／`parse_prompt_line` 這一對，
//! 工人本體不動。

use super::message::Outcome;
use serde_json::{Value, json};

/// AI 的一行輸出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// 一般輸出：算 AI 有在動。
    Output,
    /// 維持連線：AI 閒著時也會定時送，不算有在動，不然卡死了「最後一次有輸出」也一直往後。
    KeepAlive,
    /// 讀得懂的結果行。
    Result(Outcome),
    /// `type` 是 `result` 但內容讀不懂，帶原文。
    BadResult(String),
}

pub fn classify(line: &str) -> Line {
    let line = line.trim_end_matches(['\n', '\r']);
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return Line::Output;
    };
    match value.get("type").and_then(Value::as_str) {
        Some("keep_alive") => Line::KeepAlive,
        Some("result") => match value
            .get("outcome")
            .map(|o| serde_json::from_value::<Outcome>(o.clone()))
        {
            Some(Ok(outcome)) => Line::Result(outcome),
            _ => Line::BadResult(line.to_string()),
        },
        _ => Line::Output,
    }
}

/// 送進 AI 輸入的那一行（不含換行）。
pub fn prompt_line(text: &str) -> String {
    json!({ "type": "user", "text": text }).to_string()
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

/// 結果行（不含換行），假 AI 印的就是這個。
pub fn result_line(outcome: &Outcome) -> String {
    json!({ "type": "result", "outcome": outcome }).to_string()
}

/// 維持連線那一行（不含換行）。
pub const KEEP_ALIVE_LINE: &str = r#"{"type":"keep_alive"}"#;
