//! 讀舊看板：一條線一個資料夾，`<代號>/item.json`。整個模組（`cmd_board`）只讀看板，沒有任何寫檔的呼叫：
//! 那裡有使用者的核准紀錄（`tests/cli_board.rs` 比整個資料夾的內容與修改時間守）。
//!
//! 只列要用的欄位，其他不理。一條讀不出來不影響別條，記進 `Board::broken`。

use crate::read_file;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// 一份 `item.json` 最多讀多大；真的看板最大的幾百 KB。
const MAX: u64 = 16 << 20;

/// 舊看板上可能有的筆記，照開工該先讀的順序。
const NOTES: [&str; 6] = [
    "notes.md",
    "handoff.md",
    "explore.md",
    "plan.md",
    "plan-draft.md",
    "proposal.md",
];

/// 做完的線在看板上的狀態字。
pub const DONE: &str = "done";

/// 看板上的一條線。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Line {
    pub id: String,
    pub kind: Option<String>,
    pub title: Option<String>,
    pub state: Option<String>,
    pub parent: Option<String>,
    /// 只有最上層的主線有值。
    pub stream: Option<String>,
    pub repo: Option<String>,
    /// 歸哪條指揮線管。
    pub commander: Option<String>,
    /// 自己是不是指揮線。
    pub control: Option<bool>,
    pub trivial: Option<bool>,
    /// 哪個對話正拿著它。
    pub owner: Option<Value>,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub pr: Option<i64>,
    /// 對應的 GitHub 工作單的號碼。
    pub issue: Option<i64>,
    /// 標了「有空再做」。
    pub later: Option<Value>,
    pub blocked_by: Option<Vec<String>>,
    pub resume_at: Option<String>,
    pub resume_condition: Option<String>,
    pub waiting: Option<Waiting>,
    pub deadline: Option<Deadline>,
    pub asks: Option<Vec<Question>>,
    pub said: Option<Vec<Said>>,
    pub proposal: Option<Proposal>,
    /// `NOTES` 裡實際有的那幾份。
    #[serde(skip)]
    pub notes: Vec<&'static str>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Waiting {
    pub on: Option<Vec<On>>,
}

/// 在等的一樣：`kind` 是 `line`（`id` 那條）、`time`（`at` 那時）、`you`（使用者做 `what`），也可能有別的。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct On {
    pub kind: Option<String>,
    pub id: Option<String>,
    pub at: Option<String>,
    pub what: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Deadline {
    pub date: Option<String>,
    pub what: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Question {
    pub title: Option<String>,
    pub default: Option<String>,
    pub closed: Option<Value>,
}

/// 使用者說過的一句：歸類與摘要。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Said {
    pub kind: Option<String>,
    pub gist: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Proposal {
    pub state: Option<String>,
}

/// 空白當成沒有。
pub fn filled(s: Option<&String>) -> Option<&str> {
    s.map(|s| s.trim()).filter(|s| !s.is_empty())
}

/// 有沒有值：空的、`false` 當成沒有。
pub fn present(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::Object(o)) => !o.is_empty(),
        Some(_) => true,
    }
}

impl Line {
    pub fn title(&self) -> &str {
        filled(self.title.as_ref()).unwrap_or_default()
    }

    pub fn is_done(&self) -> bool {
        self.state.as_deref() == Some(DONE)
    }

    /// 在等的每一樣。
    pub fn on(&self) -> impl Iterator<Item = &On> {
        self.waiting.iter().flat_map(|w| w.on.iter().flatten())
    }

    /// 等到哪一天（看板上的原文）：先看 `resume_at`，沒有才看在等的時間。
    pub fn date(&self) -> Option<&str> {
        filled(self.resume_at.as_ref()).or_else(|| {
            let mut times = self.on().filter(|o| o.kind.as_deref() == Some("time"));
            times.find_map(|o| filled(o.at.as_ref()))
        })
    }

    /// 還沒回答的題。
    pub fn open_asks(&self) -> impl Iterator<Item = &Question> {
        let open = |q: &&Question| !present(q.closed.as_ref());
        self.asks.iter().flatten().filter(open)
    }
}

/// 整個看板。
#[derive(Debug, Clone, Default)]
pub struct Board {
    /// 看板資料夾的完整路徑。
    pub dir: PathBuf,
    pub lines: BTreeMap<String, Line>,
    /// 讀不出來的：資料夾名 → 原因。
    pub broken: BTreeMap<String, String>,
}

/// 讀整個看板。資料夾打不開、或裡面一條線都沒有（多半是路徑打錯）回給人看的原因。
pub fn board(dir: &Path) -> Result<Board, String> {
    let bad = |e: std::io::Error| format!("讀不到看板資料夾 {}：{e}", dir.display());
    let dir = dir.canonicalize().map_err(bad)?;
    let mut out = Board {
        dir: dir.clone(),
        ..Board::default()
    };
    for entry in std::fs::read_dir(&dir).map_err(bad)? {
        let entry = entry.map_err(bad)?;
        let home = entry.path();
        let at = home.join("item.json");
        // 連捷徑本身都不在才算「這個資料夾不是一條線」；在卻讀不到的要列出來。
        let gone = [ErrorKind::NotFound, ErrorKind::NotADirectory];
        if (at.symlink_metadata()).is_err_and(|e| gone.contains(&e.kind())) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        match line(&at, &name) {
            Ok(mut l) => {
                l.notes = (NOTES.into_iter())
                    .filter(|n| home.join(n).is_file())
                    .collect();
                out.lines.insert(name, l);
            }
            Err(why) => {
                out.broken.insert(name, why);
            }
        }
    }
    if out.lines.is_empty() && out.broken.is_empty() {
        return Err(format!(
            "{} 底下沒有任何一條線（每條是一個放著 item.json 的資料夾），路徑可能打錯了",
            dir.display()
        ));
    }
    Ok(out)
}

/// 舊看板有沒有這條線、而且還沒結束。沒有 `item.json` 的資料夾是發號時佔的位子，不是一條線；搬進 `archive/` 的已經結束。
/// 讀不出來的（整個看板或那一條）當成還沒結束：問的一方拿它決定要不要多問使用者一次。
pub fn still_open(board: &Path, id: &str) -> bool {
    if std::fs::read_dir(board).is_err() {
        return true;
    }
    let at = board.join(id).join("item.json");
    let gone = [ErrorKind::NotFound, ErrorKind::NotADirectory];
    match at.symlink_metadata() {
        Err(e) => !gone.contains(&e.kind()),
        Ok(_) => line(&at, id).map_or(true, |l| !l.is_done()),
    }
}

fn line(at: &Path, name: &str) -> Result<Line, String> {
    let bytes = read_file::read_linked(at, MAX).map_err(|e| format!("item.json 讀不到：{e}"))?;
    let bad = |e: serde_json::Error| format!("item.json 讀不懂：{e}");
    let raw: Value = serde_json::from_slice(&bytes).map_err(bad)?;
    let text = |key: &str| raw.get(key).and_then(Value::as_str).map(str::to_string);
    if text("id").as_deref() != Some(name) {
        return Err("item.json 裡的代號跟資料夾名字不一樣".to_string());
    }
    // 做完的不搬，只有別條往上找主線、看等的那件做完沒時用得到：早期的欄位長相不同也不算讀不出來。
    if text("state").as_deref() == Some(DONE) {
        return Ok(Line {
            id: name.to_string(),
            title: text("title"),
            state: text("state"),
            parent: text("parent"),
            stream: text("stream"),
            ..Line::default()
        });
    }
    serde_json::from_value(raw).map_err(bad)
}
