//! 對話（`chat` 表）：你在網頁說的與 AI 說的，一句一列。
//!
//! 你說的：網頁按〔送出〕先存一列（`run`、`delivered_at` 空的），不加版本號（`MarkAct::Say`）；工作停在 AI 格子失敗、
//! 能重試時，跟〔重試〕同一筆交易寫（`Act::you_said`），那筆照重試加版本號。之後巡查把還沒送到的寫成工人的 `say/` 檔，
//! 或組派工單時放進題目；AI 回報讀到了才填 `run` 與 `delivered_at`（`RunChat::heard`）。
//! 審查的格子不收（`foreman_core::said::reviews`）：留到會動手的那一格；到了合併還沒讀到的，自己合會停下（`grant.rs`），
//! 你按的也要先看過那幾句（`store/apply.rs` 的 `words_left`）。你看過、說不用了的填 `settled_at`，之後誰都不再收到。
//! 剩下的事換日子時，由 `store/leftovers.rs` 的 `look_again` 複製到接手的那件，當成還沒送到。
//!
//! AI 說的：工人接在 `ai-said.jsonl` 的每一段，巡查讀新的幾行寫成 `who = 'ai'` 的列，`seq` 是工人數的第幾段，
//! 同一段重讀只寫一次（`INSERT OR IGNORE`，唯一索引在 019）。AI 那幾句與讀到都不加版本號：不然你一邊看 AI 講話一邊打字，
//! 〔送出〕會一直被打回「畫面過期」。
//!
//! 「在做什麼」（`runs.doing`）跟著同一筆寫：只寫還沒結束的那一列、跟上次不同才寫。

use super::denials::Denied;
use super::helpers::HelperNote;
use super::{JobId, Millis, StoreError};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

/// 你說的一句：派工單帶的、`say/<編號>.json` 寫的都是這個長相（`worker::message` 照用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLine {
    /// `chat` 表的編號：整份資料檔不重複，送進 AI 輸入時拿它算 uuid（`worker::message::chat_uuid`）。
    pub id: i64,
    pub text: String,
    /// 你按〔送出〕的時間。
    pub at: Millis,
}

/// AI 讀到的一句：`chat` 表的編號與讀到的時間。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heard {
    pub id: i64,
    pub at: Millis,
}

/// AI 說的一段話（`ai-said.jsonl` 的一行）：`n` 從 1 數、這次執行裡不重複，寫進 `chat.seq`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiSaid {
    pub n: u64,
    pub at: Millis,
    pub text: String,
}

/// 一次執行這一輪要記的：讀到了哪幾句、AI 說的新的幾段、在做什麼（`None` 是不動）、被擋下的新的幾筆、派了哪幾個小幫手。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunChat {
    pub run: u64,
    pub heard: Vec<Heard>,
    pub said: Vec<AiSaid>,
    pub doing: Option<String>,
    /// 新的幾筆擋下（`asks.jsonl` 裡 `guard::denials` 挑的），寫進 `denials` 表。
    pub denied: Vec<Denied>,
    /// `helpers.jsonl` 有變時，每個小幫手併成的一筆，寫進 `helpers` 表。
    pub helpers: Vec<HelperNote>,
}

impl RunChat {
    pub fn is_empty(&self) -> bool {
        self.heard.is_empty()
            && self.said.is_empty()
            && self.doing.is_none()
            && self.denied.is_empty()
            && self.helpers.is_empty()
    }
}

/// 對話的一列（給面板看）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatRow {
    pub id: i64,
    /// `you` 或 `ai`。
    pub who: String,
    pub text: String,
    pub at: Millis,
    pub run: Option<u64>,
    pub delivered_at: Option<Millis>,
    /// 你在合併卡上按掉這句的時間：還沒有 AI 讀到的是不用了（`waived`），AI 讀過的是看過了。
    pub settled_at: Option<Millis>,
    /// 你說的這則要有人分成定了、還在談這些（`sorted.rs`）；升級前說的不用。
    pub must_sort: bool,
}

impl ChatRow {
    /// 你說這句不用了，之後不再給任何 AI。AI 讀過、你在合併卡上只是看過的那句也填 `settled_at`，不算：你沒收回它。
    pub fn waived(&self) -> bool {
        self.settled_at.is_some() && self.delivered_at.is_none()
    }
}

/// 你說過、還沒送到 AI、也沒說不用了的（`chat` 表的條件）。整包一次讀好幾件的那句（`store/snap.rs`）也用它：
/// 擋的與列的要是同一批。
pub(super) const UNSENT: &str = "who = 'you' AND delivered_at IS NULL AND settled_at IS NULL";

/// 這件工作你說過、還沒送到 AI、也沒說不用了的話，舊的在前。派工、插話、自己合、合併卡都問這一支。
pub(super) fn unsent(conn: &Connection, job: JobId) -> Result<Vec<ChatLine>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, text, at FROM chat WHERE job_id = ?1 AND {UNSENT} ORDER BY id"
    ))?;
    let rows = stmt.query_map([job], |r| {
        Ok(ChatLine {
            id: r.get(0)?,
            text: r.get(1)?,
            at: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 這件工作的整段對話，照編號（就是寫入的先後）。
pub(super) fn of_job(conn: &Connection, job: JobId) -> Result<Vec<ChatRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, who, text, at, run, delivered_at, settled_at, must_sort FROM chat \
         WHERE job_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map([job], |r| {
        Ok(ChatRow {
            id: r.get(0)?,
            who: r.get(1)?,
            text: r.get(2)?,
            at: r.get(3)?,
            run: r
                .get::<_, Option<i64>>(4)?
                .and_then(|n| u64::try_from(n).ok()),
            delivered_at: r.get(5)?,
            settled_at: r.get(6)?,
            must_sort: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
