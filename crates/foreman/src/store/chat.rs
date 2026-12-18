//! 對話（`chat` 表）：你在網頁說的與 AI 說的，一句一列。
//!
//! 你說的：網頁按〔送出〕先存一列（`run`、`delivered_at` 空的），不加版本號（`MarkAct::Say`）；工作停在 AI 格子失敗、
//! 能重試時，跟〔重試〕同一筆交易寫（`Act::you_said`），那筆照重試加版本號。之後巡查把還沒送到的寫成工人的 `say/` 檔，
//! 或組派工單時放進題目；AI 回報讀到了才填 `run` 與 `delivered_at`（`RunChat::heard`）。
//!
//! AI 說的：工人接在 `ai-said.jsonl` 的每一段，巡查讀新的幾行寫成 `who = 'ai'` 的列，`seq` 是工人數的第幾段，
//! 同一段重讀只寫一次（`INSERT OR IGNORE`，唯一索引在 019）。AI 那幾句與讀到都不加版本號：不然你一邊看 AI 講話一邊打字，
//! 〔送出〕會一直被打回「畫面過期」。
//!
//! 「在做什麼」（`runs.doing`）跟著同一筆寫：只寫還沒結束的那一列、跟上次不同才寫。

use super::{JobId, Millis, StoreError};
use rusqlite::{Connection, params};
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

/// 一次執行這一輪要記的：讀到了哪幾句、AI 說的新的幾段、在做什麼（`None` 是不動）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunChat {
    pub run: u64,
    pub heard: Vec<Heard>,
    pub said: Vec<AiSaid>,
    pub doing: Option<String>,
}

impl RunChat {
    pub fn is_empty(&self) -> bool {
        self.heard.is_empty() && self.said.is_empty() && self.doing.is_none()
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
}

/// 存你說的一句，回它的編號。空白的不收（表的 CHECK 也擋，這裡先擋成「現在不收」）。
pub(super) fn write_you(
    conn: &Connection,
    job: JobId,
    text: &str,
    now: Millis,
) -> Result<i64, StoreError> {
    if text.trim().is_empty() {
        return Err(StoreError::Refused(foreman_core::decide::Refusal::NotNow));
    }
    conn.execute(
        "INSERT INTO chat (job_id, who, text, at) VALUES (?1, 'you', ?2, ?3)",
        params![job, text, now],
    )?;
    Ok(conn.last_insert_rowid())
}

/// 記一次執行讀到的、AI 說的、在做什麼。讀到只填還沒送到、是這件工作你說的那幾句（填過的不動：第一次讀到算數）；
/// AI 說的同一段只寫一次；在做什麼只寫還沒結束、跟上次不同的那一列。都不碰 `jobs`。
pub(super) fn write_run(conn: &Connection, job: JobId, c: &RunChat) -> Result<(), StoreError> {
    let run = super::apply::sql_int(c.run)?;
    for h in &c.heard {
        conn.execute(
            "UPDATE chat SET run = ?1, delivered_at = ?2 \
             WHERE id = ?3 AND job_id = ?4 AND who = 'you' AND delivered_at IS NULL",
            params![run, h.at, h.id, job],
        )?;
    }
    for s in &c.said {
        if s.text.trim().is_empty() {
            continue;
        }
        let seq = super::apply::sql_int(s.n)?;
        conn.execute(
            "INSERT OR IGNORE INTO chat (job_id, who, text, at, run, seq) VALUES (?1, 'ai', ?2, ?3, ?4, ?5)",
            params![job, s.text, s.at, run, seq],
        )?;
    }
    if let Some(doing) = &c.doing {
        conn.execute(
            "UPDATE runs SET doing = ?1 WHERE job_id = ?2 AND run = ?3 AND ended_at IS NULL \
             AND doing IS NOT ?1",
            params![doing, job, run],
        )?;
    }
    Ok(())
}

/// 這件工作你說過、還沒送到 AI 的話，舊的在前。
pub(super) fn unsent(conn: &Connection, job: JobId) -> Result<Vec<ChatLine>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, text, at FROM chat WHERE job_id = ?1 AND who = 'you' AND delivered_at IS NULL \
         ORDER BY id",
    )?;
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
        "SELECT id, who, text, at, run, delivered_at FROM chat WHERE job_id = ?1 ORDER BY id",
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
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
