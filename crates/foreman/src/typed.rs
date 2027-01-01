//! 使用者在編輯器這段對話裡親手打過什麼：讀 Claude Code 自己的對話紀錄（`<設定資料夾>/projects/*/<對話編號>.jsonl`）。
//! 核對 AI 引的是不是他的原話（`store/sorted.rs`）、能不能替他按（`Scene`，`store/spoken.rs`）用。只讀，不寫任何東西。
//!
//! 算他打的（`by_hand`）照抄編輯器那側的回覆檢查，兩邊沒有東西會自動比：那邊之後多認出一種程式代送的，這裡最壞是多收一句。
//! 對話編號從連進來那支程式的環境拿（`inbox/peer.rs`），不收指令帶的：不讓 AI 順手填錯一段。
//!
//! 刻意不處理：只認這一段對話，換了對話要他再說一次；讀不到、沒有編號、一行都認不出是他打的都不算出錯，
//! 當成一句都沒有、原因放在 `Talk::none`，他在面板〔對話〕說的照樣引得到。不重試：都不是等一下會好的。
//! 擋不到：編輯器裡的 AI 存心假造一份紀錄檔，或在指令前面自己把那個環境變數改成別段對話的編號
//! （跟 `who.rs` 檔頭寫的「存心假扮」同一類）。

use crate::store::Millis;
use crate::taipei::instant;
use crate::worker::editor::{self, config_dir};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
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
    for file in config_dir(None).map_or_else(Vec::new, |c| files(&c, id)) {
        found |= read_file(&file, &mut out, &mut seen, &mut human).is_ok();
    }
    if found {
        out.none = (out.typed.is_empty())
            .then(|| "編輯器這段對話的紀錄裡認不出有哪一句是使用者打的".to_string());
    }
    out
}

fn files(config: &Path, id: &str) -> Vec<PathBuf> {
    let Ok(dirs) = std::fs::read_dir(config.join("projects")) else {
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
    each_line(path, |line| {
        // 先用字串篩：幾十 MB 的紀錄多半是工具印的，不必每行都拆。
        let has = |what: &str| line.contains(what);
        let mine = has("\"human\"");
        let ran = !mine && has("\"assistant\"") && has("foreman");
        if !mine && !ran {
            return;
        }
        // 正在寫的最後一行可能只有一半。
        let Ok(rec) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if ran {
            let before = out.typed.len();
            out.ran.extend(commands(&rec).map(|c| (before, c)));
        } else if let Some(m) = typed(&rec, human)
            && seen.insert(m.id.clone())
        {
            out.typed.push(m);
        }
    })
}

fn each_line(path: &Path, mut each: impl FnMut(&str)) -> std::io::Result<()> {
    let mut file = BufReader::new(File::open(path)?);
    let mut raw = Vec::new();
    while file.read_until(b'\n', &mut raw)? != 0 {
        each(&String::from_utf8_lossy(&raw));
        raw.clear();
    }
    Ok(())
}

fn blocks(rec: &Value) -> &[Value] {
    let blocks = rec["message"]["content"].as_array();
    blocks.map_or(&[][..], Vec::as_slice)
}

/// AI 在這一則裡下的 `foreman job` 指令。
fn commands(rec: &Value) -> impl Iterator<Item = String> {
    (blocks(rec).iter())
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
        at: instant(stamp)?,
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

/// 給 AI 看現在這一版時，印在內容最後那張票前面的字。
pub const TICKET: &str = "代按票：";

/// 一段對話從頭到尾：他打的每一則，與 AI 那一側說了什麼、下過什麼指令、看到哪些票，都帶時間。
/// 核對能不能替他按時用（`store/spoken.rs`）。
///
/// 先後一律比時間、不比第幾行：他趁 AI 忙時打的，寫進紀錄的位置比打字的時間晚。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scene {
    pub talk: Talk,
    /// 哪幾則是趁 AI 忙時打的（`Message::id`）。
    pub queued: BTreeSet<String>,
    /// 哪一則幾點按下送出。AI 還在忙時送出的，紀錄寫的時間會晚十幾秒，拿那個比會以為他聽完才說。
    pub sent: BTreeMap<String, Millis>,
    pub did: Vec<Did>,
    /// 他點了、沒打字的那幾下（建議回覆、點選題的選項）幾點：不算他說的話，但算他回過一次。
    /// AI 講完之後他點過，之後的「好」就不是聽完回的第一則（`store/spoken.rs` 的 `only_this`）。
    pub clicked: Vec<Millis>,
    /// 跳過的點選題（`tool_use` 的編號）：他點完的結果用這個編號對回來。
    asks: BTreeSet<String>,
    /// 紀錄裡有一行標著背景對話。
    pub background: bool,
}

/// AI 那一側的一件事。小幫手（subagent）的不算。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Did {
    pub at: Millis,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// 對他說的字。
    Said(String),
    /// 跳出來讓他點選的題目與選項。
    Asked(String),
    /// 下過的 `foreman job` 指令，整行。
    Ran(String),
    /// 工具印給它看的內容裡有這張票。
    Printed(String),
}

/// 讀這段對話；`config` 是 Claude Code 的設定資料夾。讀不到就是空的：一句都對不到，什麼都不收。
pub fn scene(config: &Path, talk: &str) -> Scene {
    let mut out = Scene::default();
    out.talk.talk = talk.to_string();
    let (mut seen, mut human) = (BTreeSet::new(), false);
    for file in files(config, talk) {
        // 讀到一半出錯的照讀到的算：少了的只會多問一次。
        let _ = each_line(&file, |line| out.take(line, &mut seen, &mut human));
    }
    out
}

impl Scene {
    fn take(&mut self, line: &str, seen: &mut BTreeSet<String>, human: &mut bool) {
        let has = |what: &str| line.contains(what);
        let ai = has("\"assistant\"");
        let answer = !self.asks.is_empty() && has("\"tool_use_id\"");
        if !ai && !answer && !has("\"human\"") && !has(TICKET) && !has("\"sessionKind\"") {
            return;
        }
        let Ok(rec) = serde_json::from_str::<Value>(line) else {
            return;
        };
        self.background |= rec["sessionKind"] == "bg";
        if let Some(m) = typed(&rec, human) {
            if seen.insert(m.id.clone()) {
                if rec["type"] != "user" {
                    self.queued.insert(m.id.clone());
                }
                if let Some(at) = rec["sentAtMs"].as_i64() {
                    self.sent.insert(m.id.clone(), at.min(m.at));
                }
                self.talk.typed.push(m);
            }
            return;
        }
        if rec["isSidechain"] == Value::Bool(true) {
            return;
        }
        let Some(at) = rec["timestamp"].as_str().and_then(instant) else {
            return;
        };
        if rec["type"] == "user" && self.clicked_at(&rec) {
            self.clicked.push(at);
        }
        let mut add = |what: What| self.did.push(Did { at, what });
        if rec["type"] == "user" {
            // 只看 AI 真的看得到的那一欄：太長時它只看得到開頭，全文在旁邊的 `toolUseResult`。
            let results = blocks(&rec).iter().filter(|b| b["type"] == "tool_result");
            for text in results.flat_map(|b| words(&b["content"])) {
                tickets(text).for_each(|t| add(What::Printed(t.to_string())));
            }
        }
        if rec["type"] != "assistant" {
            return;
        }
        commands(&rec).for_each(|c| add(What::Ran(c)));
        for b in blocks(&rec) {
            if b["type"] == "tool_use" && b["name"] == "AskUserQuestion" {
                add(What::Asked(words(&b["input"]).join("\n")));
                self.asks.extend(b["id"].as_str().map(str::to_string));
            }
            // 連不上時 Claude Code 自己補的錯誤訊息，不是 AI 開口說的。
            let own = rec["isApiErrorMessage"] != Value::Bool(true)
                && rec["message"]["model"] != "<synthetic>";
            let said = b["text"].as_str().filter(|t| !t.trim().is_empty());
            if let (true, true, Some(text)) = (own, b["type"] == "text", said) {
                add(What::Said(text.to_string()));
            }
        }
    }

    /// 這一行是他點的：點了建議回覆，或點選題的結果。
    fn clicked_at(&self, rec: &Value) -> bool {
        let human = rec["origin"]["kind"] == "human";
        let answered = |b: &&Value| {
            b["type"] == "tool_result"
                && (b["tool_use_id"].as_str()).is_some_and(|id| self.asks.contains(id))
        };
        (human && rec["promptSource"] == "suggestion_accepted")
            || blocks(rec).iter().any(|b| answered(&b))
    }

    /// 這一則他幾點送出的。
    pub fn at(&self, m: &Message) -> Millis {
        self.sent.get(&m.id).copied().unwrap_or(m.at)
    }

    /// 是不是他開著的編輯器分頁。讀不到、對不上的都當不是。
    /// `sessions` 是登記資料夾；`env` 是連進來那支程式的環境（`env_background`）看起來像不像背景對話。
    pub fn front(&self, sessions: &Path, env: bool) -> bool {
        !env && !self.background && editor::is_tab(sessions, &self.talk.talk)
    }
}

/// 這個環境是背景對話給它起的程式的。
pub fn env_background(env: &dyn Fn(&str) -> Option<OsString>) -> bool {
    env("CLAUDE_JOB_DIR").is_some() || env("CLAUDE_CODE_SESSION_KIND").is_some_and(|k| k == "bg")
}

/// 裡面的每一段字，照順序。
fn words(v: &Value) -> Vec<&str> {
    match v {
        Value::String(s) => vec![s],
        Value::Array(all) => all.iter().flat_map(words).collect(),
        Value::Object(all) => all.values().flat_map(words).collect(),
        _ => Vec::new(),
    }
}

/// 印出來的每一張票。票不一定在行首：讀存下來的檔時前面有行號。
fn tickets(text: &str) -> impl Iterator<Item = &str> {
    let end = |c: char| !c.is_ascii_alphanumeric() && c != '-';
    (text.split(TICKET).skip(1))
        .filter_map(move |rest| rest.split(end).next())
        .filter(|t| !t.is_empty())
}

/// `text` 裡有整個字相等的 `word`：`C1024` 不算在 `C10245` 裡。
fn has_word(text: &str, word: &str) -> bool {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    !word.is_empty()
        && text.match_indices(word).any(|(at, _)| {
            !part(text[..at].chars().next_back()) && !part(text[at + word.len()..].chars().next())
        })
}
