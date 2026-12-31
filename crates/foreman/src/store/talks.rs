//! 一件工作在編輯器裡談到哪（`job_talks` 表，`050_job_talks.sql`）：編輯器裡的 AI 記的筆記，每次整份重寫、每份都留。
//!
//! 不加工作的版本號、不寫歷史：加了的話，使用者看著卡片按按鈕會被打回「畫面過期」（理由同 `chat.rs` 檔頭）。
//! 不寫進 `chat`：那裡的字都當成使用者說的，AI 記錯一句，後面就會當成他的命令照做。
//! 兩個分頁都在談時，後存的那個要先讀過前一份：帶的份數（`seen`）不是現在最新的就不收。

use super::read::{Reader, text_handed_at};
use super::{JobId, Millis, StoreError, Words};
use foreman_core::said::{HANDOFF, MOCKUP, PLAN, TAKE};
use foreman_core::table::{Body, Table};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

/// 一份最多幾個字。接手的人每次都讀整份，之後每一格 AI 的題目也會帶，太長會擠掉計畫。沒有量過；常有人被擋就調大。
/// 不截斷：截斷會悄悄少掉後半。
pub const TALK_MAX: usize = 8_000;

/// 存下的一份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobTalk {
    /// 這件的第幾份，從 1 數。
    pub n: i64,
    pub note: String,
    pub at: Millis,
}

/// 要存的一份；`seen` 是看過第幾份，還沒有人存過是 0。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TalkWrite {
    pub job: JobId,
    pub note: Words,
    pub seen: i64,
}

/// 存一份，回第幾份。查與寫在同一筆交易：分開的話，兩個分頁同時存會蓋掉一份。
pub(super) fn write_talk(
    conn: &mut Connection,
    now: Millis,
    w: &TalkWrite,
) -> Result<i64, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let sql = "SELECT 1 FROM jobs WHERE id = ?1";
    let found: Option<i64> = tx.query_row(sql, [w.job], |r| r.get(0)).optional()?;
    if found.is_none() {
        return Err(StoreError::NoSuchJob(w.job));
    }
    let current = latest(&tx, w.job)?.map_or(0, |t| t.n);
    if current != w.seen {
        return Err(StoreError::TalkStale {
            job: w.job,
            current,
            seen: w.seen,
        });
    }
    let chars = w.note.as_str().chars().count();
    if chars > TALK_MAX {
        return Err(StoreError::TalkTooLong { job: w.job, chars });
    }
    let n = current + 1;
    tx.execute(
        "INSERT INTO job_talks (job_id, n, note, at) VALUES (?1, ?2, ?3, ?4)",
        params![w.job, n, w.note.as_str(), now],
    )?;
    tx.commit()?;
    Ok(n)
}

fn latest(conn: &Connection, job: JobId) -> Result<Option<JobTalk>, StoreError> {
    before(conn, job, Millis::MAX)
}

/// `at` 之前（不含）存的最新一份。
fn before(conn: &Connection, job: JobId, at: Millis) -> Result<Option<JobTalk>, StoreError> {
    let sql =
        "SELECT n, note, at FROM job_talks WHERE job_id = ?1 AND at < ?2 ORDER BY n DESC LIMIT 1";
    let row = conn.query_row(sql, [job, at], |r| {
        Ok(JobTalk {
            n: r.get(0)?,
            note: r.get(1)?,
            at: r.get(2)?,
        })
    });
    Ok(row.optional()?)
}

/// 寫現在這份計畫的 AI 讀到的是哪一份：題目交出去之前存的最新一份。同一毫秒的當沒讀到：寧可多提醒一次。
/// 沒讀到、還沒有計畫是 `None`。
pub(in crate::store) fn read_by_plan(
    conn: &Connection,
    job: JobId,
) -> Result<Option<JobTalk>, StoreError> {
    match text_handed_at(conn, job, PLAN)? {
        Some(at) => before(conn, job, at),
        None => Ok(None),
    }
}

impl Reader {
    /// 最新一份；沒存過是 `None`。
    pub fn job_talk(&self, job: JobId) -> Result<Option<JobTalk>, StoreError> {
        latest(self.conn(), job)
    }

    /// 見 `read_by_plan`。
    pub fn talk_read_by_plan(&self, job: JobId) -> Result<Option<JobTalk>, StoreError> {
        read_by_plan(self.conn(), job)
    }
}

/// 第 `step` 格的 AI 還在定要做什麼，會照談定的寫：交方向、示意圖、計畫、看法的，與不收改檔的表（討論、量測、寫文件）寫結論的。
/// 舊的步驟表沒寫交什麼，看它交不交完成條件。其他格子照已經核准的做，筆記只能拿來看懂為什麼。
pub fn heeds(table: &Table, step: usize) -> bool {
    let Some(Body::Ai {
        gives,
        gives_criteria,
        ..
    }) = table.steps.get(step).map(|s| &s.body)
    else {
        return false;
    };
    writes_from_talk(gives, *gives_criteria, table.no_changes)
}

/// 這一格交的東西是不是還在定要做什麼。題目怎麼寫（`worker/parts.rs`）與存了有沒有人照做（`heeds`）問同一支。
pub fn writes_from_talk(gives: &[String], gives_criteria: bool, no_changes: bool) -> bool {
    let any = |kinds: &[&str]| gives.iter().any(|g| kinds.contains(&g.as_str()));
    gives_criteria || any(&["direction", MOCKUP, PLAN, TAKE]) || (no_changes && any(&[HANDOFF]))
}
