//! 工人數這次執行派了幾個小幫手、哪幾個還沒回來，並記進執行資料夾的 `helpers.jsonl`。准不准派的條文在 `guard/helpers.rs`。
//!
//! 每個放行的派工照它的 `tool_use_id` 記一個狀態：等開始、在跑、結束。三種訊息會改它（`claude.rs` 的 `classify` 讀出來）：
//! 開始行、結束行、主 AI 收到那次派工的結果。只認放行過的編號：小幫手自己跑的指令也會印結束行，不能算進來。
//! 少一種訊息照樣數得對：Claude Code 哪天改了開始或結束行的名字，還有主 AI 收到的結果可以認。
//! - 用掉幾個＝記著的總數。沒真的開始就出錯的（同時太多、模型判斷擋掉）整筆拿掉、不算用掉。
//! - 還沒回來的（等開始、在跑）在的時候，AI 交的結果不算（`run.rs` 的 `read_output`）。
//!
//! 工人被砍、同一次執行重起時，從 `helpers.jsonl` 數出現過幾個當用掉的；在跑的從 0 開始：上一支 AI 已經沒了，它的小幫手也沒了。

use super::chat::cut;
use super::line::Line;
use crate::guard::{self, Ask, Verdict, helpers as rules};
use crate::read_file::{Each, each_line};
use crate::store::Millis;
use crate::store::helpers::{LINE, REPLY, ROUND};
use foreman_core::table::MAX_HELPERS;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

/// 執行資料夾裡記每個小幫手開始與結束的檔：一行一筆、只接在後面。
pub const HELPERS_FILE: &str = "helpers.jsonl";

/// 派工時寫的「做什麼」最多記幾個字。
const WHAT_CHARS: usize = 200;

/// `helpers.jsonl` 的一行：一個小幫手開始，或結束。沒有結束那行的是跟著工人一起被收掉。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperLine {
    /// 幾點（毫秒）。
    pub at: Millis,
    /// 派它的那次工具呼叫的編號（跟 `asks.jsonl` 的 `tool_use_id` 同一個）。
    pub id: String,
    /// 這次執行的第幾個，從 1 數。
    pub nth: usize,
    pub kind: String,
    /// 派工時寫的「做什麼」，遮過字。
    pub what: String,
    /// 空的是開始；有值是結束。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<HelperEnd>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperEnd {
    /// 從哪裡看出它結束。
    pub from: EndFrom,
    /// Claude Code 寫的狀態（`completed`、`failed`…）；沒寫是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// 用了幾次工具、花了幾毫秒：只有結束行有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    /// 主 AI 拿不拿得到它的回報（`false` 是做完了但沒交回去）；不知道是空的，舊的紀錄也是。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndFrom {
    /// 結束行。
    Line,
    /// 主 AI 收到那次派工的結果。同一個後來又有結束行時，再補一筆 `line`（那筆才有次數與時間）。
    Reply,
    /// 同一次執行換一輪（補正、斷線接回）：上一支 AI 沒了，它跟著沒了。
    Round,
}

impl EndFrom {
    /// 寫進資料檔的字，跟 `helpers.jsonl` 裡的一樣。
    pub fn word(self) -> &'static str {
        match self {
            EndFrom::Line => LINE,
            EndFrom::Reply => REPLY,
            EndFrom::Round => ROUND,
        }
    }
}

/// 主 AI 收到的一次工具結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolBack {
    pub id: String,
    pub is_error: bool,
    /// `tool_use_result.status`；沒有是空的。
    pub status: Option<String>,
    /// `tool_result` 的 `content` 原樣：給工人數「同樣的結果」（`repeat.rs`），這裡不看。
    pub content: serde_json::Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// 放行了，還沒看到它開始。
    Waiting,
    Running,
    /// 帶從哪裡看出來的。
    Ended(EndFrom),
}

struct Helper {
    state: State,
    /// 第幾個；第一次寫進 `helpers.jsonl` 時才編，沒開始就拿掉的不佔號。
    nth: Option<usize>,
    kind: String,
    what: String,
}

pub struct Helpers {
    dir: PathBuf,
    max: usize,
    /// 這個工人起來之前（同一次執行的上一個工人）用掉幾個。
    before: usize,
    /// 上一個工人留的紀錄讀不懂，不知道派過幾個：這次執行不再派。
    lost: bool,
    /// 照放行的先後。
    list: Vec<(String, Helper)>,
}

impl Helpers {
    /// `max` 是派工單的 `helpers`。舊的紀錄讀不懂時印一行、這次執行不再派：寧可少派，不超過上限。
    pub fn new(dir: &Path, max: u32) -> Helpers {
        let max = usize::try_from(max).unwrap_or(usize::MAX);
        let (before, lost) = match read_helpers(dir) {
            Ok(lines) => (lines.iter().map(|l| l.nth).max().unwrap_or(0), false),
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "工人：{e}，這次執行不再派小幫手");
                (0, true)
            }
        };
        Helpers {
            dir: dir.to_path_buf(),
            max,
            before,
            lost,
            list: Vec::new(),
        }
    }

    /// 用掉幾個（含還在跑的）。
    pub fn used(&self) -> usize {
        self.before + self.list.len()
    }

    fn running(&self) -> usize {
        self.list.iter().filter(|(_, h)| h.live()).count()
    }

    /// 判一次詢問，准派就當場記下。判與記在同一次呼叫裡，呼叫的一方整段拿著鎖：同一則訊息派好幾個也不會超過。
    pub fn answer(&mut self, ask: &Ask) -> Verdict {
        let room = rules::Room {
            lost: self.lost,
            seen: self.find(&ask.tool_use_id).is_some(),
            max: self.max,
            used: self.used(),
            running: self.running(),
        };
        let verdict = rules::answer(ask, &room);
        if verdict == Verdict::Pass && ask.tool == rules::SPAWN {
            let word = |name: &str| {
                let raw = ask.input.get(name).and_then(serde_json::Value::as_str);
                cut(&guard::mask(raw.unwrap_or("").trim()), WHAT_CHARS)
            };
            let helper = Helper {
                state: State::Waiting,
                nth: None,
                kind: word("subagent_type"),
                what: word("description"),
            };
            self.list.push((ask.tool_use_id.clone(), helper));
        }
        verdict
    }

    /// AI 印的一行跟小幫手有關就照它改狀態、記一筆；`at` 是現在幾點。
    pub fn note(&mut self, line: &Line, at: Millis) {
        match line {
            Line::HelperStarted(id) => {
                if let Some(i) = self.find(id)
                    && self.list[i].1.state == State::Waiting
                {
                    self.list[i].1.state = State::Running;
                    self.log(i, at, None);
                }
            }
            Line::HelperEnded {
                id,
                status,
                tools,
                ms,
                reported,
            } => {
                if let Some(i) = self.find(id)
                    && self.list[i].1.state != State::Ended(EndFrom::Line)
                {
                    let end = HelperEnd {
                        from: EndFrom::Line,
                        status: status.clone(),
                        tools: *tools,
                        ms: *ms,
                        reported: *reported,
                    };
                    self.end(i, at, end);
                }
            }
            Line::ToolDone(list) => {
                for back in list {
                    self.came_back(back, at);
                }
            }
            _ => {}
        }
    }

    /// 主 AI 收到那次派工的結果。
    fn came_back(&mut self, back: &ToolBack, at: Millis) {
        let Some(i) = self.find(&back.id) else {
            return;
        };
        let state = self.list[i].1.state;
        let done = back.is_error || back.status.as_deref() == Some("completed");
        if back.is_error && state == State::Waiting {
            // 沒真的開始：同時太多、模型判斷擋掉、回答沒送到。
            self.list.remove(i);
        } else if done && self.list[i].1.live() {
            let failed = back.is_error.then(|| "failed".to_string());
            let end = HelperEnd {
                from: EndFrom::Reply,
                status: back.status.clone().or(failed),
                tools: None,
                ms: None,
                reported: None,
            };
            self.end(i, at, end);
        } else if state == State::Waiting {
            // 丟到背景（`async_launched`）或不認得的狀態：當還在跑，等它的結束行。
            self.list[i].1.state = State::Running;
            self.log(i, at, None);
        }
    }

    /// 換一輪：上一支 AI 沒了，還沒回來的都算結束；用掉的照算。
    pub fn next_round(&mut self, at: Millis) {
        for i in 0..self.list.len() {
            if self.list[i].1.live() {
                let end = HelperEnd {
                    from: EndFrom::Round,
                    status: None,
                    tools: None,
                    ms: None,
                    reported: None,
                };
                self.end(i, at, end);
            }
        }
    }

    /// 還沒回來的裡面最早派的那個在做什麼；都回來了是 `None`。
    pub fn waiting_for(&self) -> Option<&str> {
        self.list
            .iter()
            .find(|(_, h)| h.live())
            .map(|(_, h)| h.what.as_str())
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.list.iter().position(|(known, _)| known == id)
    }

    fn end(&mut self, i: usize, at: Millis, end: HelperEnd) {
        self.list[i].1.state = State::Ended(end.from);
        self.log(i, at, Some(end));
    }

    /// 記一筆；寫不進去印一行、照樣往下（紀錄壞了不能卡住 AI）。
    fn log(&mut self, i: usize, at: Millis, end: Option<HelperEnd>) {
        let named = self.list.iter().filter(|(_, h)| h.nth.is_some()).count();
        let (id, h) = &mut self.list[i];
        let line = HelperLine {
            at,
            id: id.clone(),
            nth: *h.nth.get_or_insert(self.before + named + 1),
            kind: h.kind.clone(),
            what: h.what.clone(),
            end,
        };
        if let Err(e) = append(&self.dir, &line) {
            let _ = writeln!(std::io::stderr(), "工人：{HELPERS_FILE} 寫不進去：{e}");
        }
    }
}

impl Helper {
    fn live(&self) -> bool {
        !matches!(self.state, State::Ended(_))
    }
}

/// 接一行在 `helpers.jsonl` 後面（一次寫一整行）。
fn append(dir: &Path, line: &HelperLine) -> std::io::Result<()> {
    let mut bytes = serde_json::to_vec(line).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(HELPERS_FILE))?
        .write_all(&bytes)
}

/// 讀 `helpers.jsonl` 每一行。沒換行結尾的最後一行是還在寫的，不算；其他讀不懂的行回錯（寫明第幾行）。檔不在是空的。
pub fn read_helpers(dir: &Path) -> Result<Vec<HelperLine>, String> {
    let read = read_helpers_each(dir)?;
    match read.first_bad {
        Some(why) => Err(why),
        None => Ok(read.good.into_iter().map(|(_, l)| l).collect()),
    }
}

/// 同 `read_helpers`，但讀不懂的行另外回、不擋其他行（巡查用）；整個檔讀不到才回錯。
/// 第幾個不在 1 到步驟表准寫的上限的也算讀不懂：AI 改得到這個檔，不讓它在資料檔塞出幾萬個小幫手。
pub fn read_helpers_each(dir: &Path) -> Result<Each<HelperLine>, String> {
    each_line(
        &dir.join(HELPERS_FILE),
        HELPERS_FILE,
        |l: &HelperLine| match i64::try_from(l.nth) {
            Ok(1..=MAX_HELPERS) => Ok(()),
            _ => Err(format!("寫第 {} 個小幫手，最多 {MAX_HELPERS} 個", l.nth)),
        },
    )
}
