//! 使用者在編輯器這段對話裡親手打過什麼：讀 Claude Code 自己的對話紀錄（`<設定資料夾>/projects/*/<對話編號>.jsonl`）。
//! 核對 AI 引的是不是他的原話用（`store/sorted.rs`）。只讀，不寫任何東西。
//!
//! 算他打的（`by_hand`）照抄編輯器那側的回覆檢查，兩邊沒有東西會自動比：那邊之後多認出一種程式代送的，這裡最壞是多收一句。
//! 對話編號從連進來那支程式的環境拿（`inbox/peer.rs`），不收指令帶的：不然 AI 換一段對話的編號就引得到別人那段。
//!
//! 刻意不處理：只認這一段對話，換了對話要他再說一次；讀不到、沒有編號、一行都認不出是他打的都不算出錯，
//! 當成一句都沒有、原因放在 `Talk::none`，他在面板〔對話〕說的照樣引得到。不重試：都不是等一下會好的。
//! 擋不到：編輯器裡的 AI 存心假造一份紀錄檔（跟 `who.rs` 檔頭寫的「存心假扮」同一類）。

use crate::store::Millis;
use crate::taipei::midnight;
use crate::worker::editor::config_dir;
use serde_json::Value;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

/// 編輯器給它起的程式的環境變數：這是哪段對話。
pub const TALK_ENV: &str = "CLAUDE_CODE_SESSION_ID";

/// 他打的一則。`id` 是那則在紀錄裡的編號，跟 `at` 一起認得出是哪一則。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub at: Millis,
    pub text: String,
}

/// 這段對話裡他打的，舊的在前。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Talk {
    /// 對話編號；沒有是空字串。
    pub talk: String,
    pub typed: Vec<Message>,
    /// 一則都沒有時為什麼，給人看的半句。
    pub none: Option<String>,
    /// AI 下過的 `foreman job` 指令：（之前他打過幾則, 整行）。
    ran: Vec<(usize, String)>,
}

/// 對話編號的樣子：英數字與 `-`。別的一律不認：它會拼進檔名。
pub fn talk_id(raw: &OsStr) -> Option<String> {
    let id = raw.to_str()?;
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '-';
    (!id.is_empty() && id.chars().all(ok)).then(|| id.to_string())
}

/// 自己這支程式在哪段對話裡。
pub fn my_talk() -> Option<String> {
    talk_id(&std::env::var_os(TALK_ENV)?)
}

pub fn read(talk: Option<&str>) -> Talk {
    let none = |why: &str| Talk {
        none: Some(why.to_string()),
        ..Talk::default()
    };
    let Some(id) = talk else {
        return none("這道指令不是在編輯器的對話裡下的");
    };
    let mut out = none("找不到編輯器這段對話的紀錄");
    out.talk = id.to_string();
    // 對話中途換過資料夾時，同一段會有兩份紀錄：都讀，照那則的編號去掉重複的。
    let (mut seen, mut found, mut human) = (BTreeSet::new(), false, false);
    for file in files(id) {
        found |= read_file(&file, &mut out, &mut seen, &mut human).is_ok();
    }
    if found {
        out.none = (out.typed.is_empty())
            .then(|| "編輯器這段對話的紀錄裡認不出有哪一句是使用者打的".to_string());
    }
    out
}

fn files(id: &str) -> Vec<PathBuf> {
    let Some(dirs) = config_dir(None).and_then(|c| std::fs::read_dir(c.join("projects")).ok())
    else {
        return Vec::new();
    };
    let name = format!("{id}.jsonl");
    let mut out: Vec<PathBuf> = (dirs.flatten().map(|d| d.path().join(&name)))
        .filter(|f| f.is_file())
        .collect();
    out.sort();
    out
}

fn read_file(
    path: &Path,
    out: &mut Talk,
    seen: &mut BTreeSet<String>,
    human: &mut bool,
) -> std::io::Result<()> {
    let mut file = BufReader::new(File::open(path)?);
    let mut raw = Vec::new();
    loop {
        raw.clear();
        if file.read_until(b'\n', &mut raw)? == 0 {
            return Ok(());
        }
        // 先用字串篩：幾十 MB 的紀錄多半是工具印的，不必每行都拆。
        let line = String::from_utf8_lossy(&raw);
        let has = |what: &str| line.contains(what);
        let mine = has("\"human\"");
        let ran = !mine && has("\"assistant\"") && has("foreman");
        if !mine && !ran {
            continue;
        }
        // 正在寫的最後一行可能只有一半。
        let Ok(rec) = serde_json::from_slice::<Value>(&raw) else {
            continue;
        };
        if ran {
            let before = out.typed.len();
            out.ran.extend(commands(&rec).map(|c| (before, c)));
        } else if let Some(m) = typed(&rec, human)
            && seen.insert(m.id.clone())
        {
            out.typed.push(m);
        }
    }
}

/// AI 在這一則裡下的 `foreman job` 指令。
fn commands(rec: &Value) -> impl Iterator<Item = String> {
    let blocks = rec["message"]["content"].as_array();
    let blocks = blocks.map_or(&[][..], Vec::as_slice);
    (blocks.iter())
        .filter(|b| b["type"] == "tool_use")
        .filter_map(|b| b["input"]["command"].as_str())
        .filter(|c| c.contains("foreman") && c.contains(" job"))
        .map(str::to_string)
}

/// `human`：這段對話裡已經看過標成真人的一則（背景對話的第一則是派它的程式寫的，不算）。
fn typed(rec: &Value, human: &mut bool) -> Option<Message> {
    let yes = |field: &str| rec[field] == Value::Bool(true);
    if yes("isMeta") || yes("isSidechain") {
        return None;
    }
    // 他趁 AI 忙時打的，存成排隊訊息。
    let queued = &rec["attachment"];
    let (origin, content) = if rec["type"] == "user" {
        (&rec["origin"], &rec["message"]["content"])
    } else if queued["type"] == "queued_command" && queued["commandMode"] == "prompt" {
        (&queued["origin"], &queued["prompt"])
    } else {
        return None;
    };
    if origin["kind"] != "human" {
        return None;
    }
    let first = !std::mem::replace(human, true);
    if rec["promptSource"] == "suggestion_accepted" || (first && rec["sessionKind"] == "bg") {
        return None;
    }
    let text = match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => {
            let texts = blocks.iter().filter(|b| b["type"] == "text");
            let texts: Vec<&str> = texts.filter_map(|b| b["text"].as_str()).collect();
            texts.join("\n")
        }
        _ => return None,
    };
    if !by_hand(&text) {
        return None;
    }
    let stamp = rec["timestamp"].as_str()?;
    Some(Message {
        id: rec["uuid"].as_str().unwrap_or(stamp).to_string(),
        at: utc(stamp)?,
        text,
    })
}

/// 標成真人、其實是程式送的三種：派背景對話的起手句、看板網頁替他送的、排程送的。
fn by_hand(text: &str) -> bool {
    let start = text.trim_start();
    !start.is_empty()
        && !text.contains("派出的背景 session")
        && !start.starts_with("（網頁）")
        && !start.starts_with("（排程）")
}

/// 「2026-12-29T13:12:05.123Z」；別的寫法回 `None`。
fn utc(stamp: &str) -> Option<Millis> {
    let (day, time) = stamp.strip_suffix('Z')?.split_once('T')?;
    let (clock, ms) = time.split_once('.').unwrap_or((time, "0"));
    let parts: Vec<Millis> = clock.split(':').map_while(|p| p.parse().ok()).collect();
    let [h, m, s] = parts[..] else {
        return None;
    };
    let ms: Millis = format!("{ms:0<3}").get(..3)?.parse().ok()?;
    // `midnight` 是台北那天零點；紀錄寫的是世界標準時間，差 8 小時。
    Some(midnight(day)? + ((h + 8) * 3600 + m * 60 + s) * 1000 + ms)
}

impl Talk {
    /// 從談到這件起他打的：他第一次打到這個編號那則，或 AI 第一次下含這個編號的 `foreman job` 之前最近一則他打的，取早的。
    /// 都沒有就是還沒談到。中途換去談別件不判：靠 `takeover.md` 寫清楚。
    pub fn about(&self, names: &[String]) -> &[Message] {
        let says = |text: &str| names.iter().any(|n| has_word(text, n));
        let typed = self.typed.iter().position(|m| says(&m.text));
        let ran = self.ran.iter().find(|(_, c)| says(c));
        let ran = ran.map(|(before, _)| before.saturating_sub(1));
        let from = typed.into_iter().chain(ran).min();
        from.map_or(&[], |from| &self.typed[from..])
    }
}

/// `text` 裡有整個字相等的 `word`：`C1024` 不算在 `C10245` 裡。
fn has_word(text: &str, word: &str) -> bool {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    !word.is_empty()
        && text.match_indices(word).any(|(at, _)| {
            !part(text[..at].chars().next_back()) && !part(text[at + word.len()..].chars().next())
        })
}
