//! 統籌工作底下有哪些還沒給 AI 看過的事、現在能不能叫它起來看，與那次的題目要從資料檔讀的東西。
//!
//! 「看過了」只認 `Job.wake.seen`（哪幾件結束了、你說到第幾句）：看成才換掉，沒看成的下次同樣的事再算一次。
//! 巡查、寫入（`Event::Wake`）、組題目都問 `pending`，三邊算的才會是同一批。

use super::apply::{Loaded, parse_state};
use super::chat::ChatLine;
use super::read::{Reader, child_busy};
use super::{HistoryRow, JobId, JobRow, Millis, StoreError};
use foreman_core::decide::{Job, Note, Refusal, Status, WakeSeen, WakeWhy, wake_again_after};
use rusqlite::{Connection, Transaction, params};
use std::collections::BTreeSet;

/// 停在開著的那一格就回那次執行的編號（底下的工作指回來的）。
fn open_run(job: &Job) -> Option<i64> {
    match job.status {
        Status::WaitingChildren {
            run, open: true, ..
        } => i64::try_from(run).ok(),
        _ => None,
    }
}

/// 底下現在怎樣：結束了的（跟擋核准「還有沒結束的」同一句反過來）、是不是全部結束（一件都沒有的不算）。
fn under(conn: &Connection, id: JobId, run: i64) -> Result<(BTreeSet<JobId>, bool), StoreError> {
    let sql = format!(
        "SELECT id, {} FROM jobs WHERE parent_job = ?1 AND parent_run = ?2",
        child_busy("jobs")
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(params![id, run], |r| {
            Ok((r.get::<_, JobId>(0)?, r.get::<_, bool>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let all_done = !rows.is_empty() && rows.iter().all(|(_, busy)| !busy);
    let ended = rows.into_iter().filter(|(_, busy)| !busy).map(|(k, _)| k);
    Ok((ended.collect(), all_done))
}

/// 還沒給 AI 看過的事，照結束的（編號小的在前）、你說的、全部結束排。不管時間；不是停在開著的那一格是空的。
/// 做完後又加一件、那件也做完：算又一次全部結束。
pub(super) fn pending(conn: &Connection, id: JobId, job: &Job) -> Result<Vec<WakeWhy>, StoreError> {
    let Some(run) = open_run(job) else {
        return Ok(Vec::new());
    };
    let seen = &job.wake.seen;
    let (ended, all_done) = under(conn, id, run)?;
    let mut why: Vec<WakeWhy> = (ended.difference(&seen.ended))
        .map(|k| WakeWhy::Ended { job: *k })
        .collect();
    let again = !why.is_empty() || !seen.all_done;
    let upto: Option<i64> = conn.query_row(
        "SELECT max(id) FROM chat WHERE job_id = ?1 AND who = 'you' AND settled_at IS NULL AND id > ?2",
        [id, seen.said],
        |r| r.get(0),
    )?;
    why.extend(upto.map(|upto| WakeWhy::Said { upto }));
    if all_done && again {
        why.push(WakeWhy::AllDone);
    }
    Ok(why)
}

/// 有事的時候現在就叫嗎：上次看成了、有上次叫的時候還沒有的事、或離上次沒看成隔夠久了。
fn ready(
    conn: &Connection,
    now: Millis,
    id: JobId,
    job: &Job,
    why: &[WakeWhy],
) -> Result<bool, StoreError> {
    if job.wake.fails == 0 || job.wake.has_news(why) {
        return Ok(true);
    }
    let Some(minutes) = wake_again_after(job.wake.fails) else {
        return Ok(false);
    };
    let last: Option<Millis> = conn.query_row(
        "SELECT max(ended_at) FROM runs WHERE job_id = ?1 AND step = ?2 AND entry = ?3",
        params![id, open_step(job), job.wake.entry],
        |r| r.get(0),
    )?;
    Ok(last.is_none_or(|at| now.saturating_sub(at) >= minutes * 60_000))
}

fn open_step(job: &Job) -> i64 {
    match job.status {
        Status::WaitingChildren { step, .. } => i64::try_from(step).unwrap_or(-1),
        _ => -1,
    }
}

/// 寫入那邊問：現在為什麼該叫。沒有事、還沒到再試的時候回「現在不收」。去處由 `walk` 擋。
pub(super) fn now_due(
    tx: &Transaction,
    now: Millis,
    row: &Loaded,
) -> Result<Vec<WakeWhy>, StoreError> {
    let job = parse_state(row)?;
    let why = pending(tx, row.id, &job)?;
    if why.is_empty() || !ready(tx, now, row.id, &job, &why)? {
        return Err(StoreError::Refused(Refusal::NotNow));
    }
    Ok(why)
}

/// 組題目要的，同一次讀取算出來的一份：印的與記成看過的才是同一批。
pub struct WakeFacts {
    pub why: Vec<WakeWhy>,
    /// 看成時要記的：這一刻結束了的、你說到第幾句、是不是全部結束。
    pub seen: WakeSeen,
    /// 底下的每一件，照編號排。
    pub under: Vec<JobId>,
    /// 你說過、沒說不用了的每一句，舊的在前。
    pub said: Vec<ChatLine>,
    /// 還沒送到的那幾句（`said` 的一部分）。
    pub unsent: Vec<ChatLine>,
    /// AI 說的最近幾段，舊的在前。
    pub ai_said: Vec<String>,
    pub history: Vec<HistoryRow>,
    /// 上次看成時留的備忘。
    pub memo: Option<String>,
}

/// 題目帶 AI 最近說的幾段。
const AI_SAID: usize = 5;

impl Reader {
    /// 停在開著的那一格、在本週、按過開始、沒有正在看的工作，照編號排。
    pub fn open_leads(&self) -> Result<Vec<JobId>, StoreError> {
        let mut stmt = self.conn().prepare(
            "SELECT id FROM jobs WHERE status = 'waiting_children' AND place = 'this_week' AND started = 1 \
             AND json_extract(state, '$.status.open') IS 1 \
             AND json_extract(state, '$.wake.run') IS NULL ORDER BY id",
        )?;
        let ids = stmt.query_map([], |r| r.get(0))?;
        Ok(ids.collect::<Result<_, _>>()?)
    }

    /// 現在該叫這件的 AI 起來看嗎、為什麼；不該是空的。寫入那邊會再算一次。
    pub fn wake_due(&self, now: Millis, id: JobId, job: &Job) -> Result<Vec<WakeWhy>, StoreError> {
        let why = pending(self.conn(), id, job)?;
        if why.is_empty() || !ready(self.conn(), now, id, job, &why)? {
            return Ok(Vec::new());
        }
        Ok(why)
    }

    /// 正在等子工作的那幾次執行（工作, 編號）：它們沒有工人，不算在等起工人。
    pub fn waiting_runs(&self) -> Result<BTreeSet<(JobId, u64)>, StoreError> {
        let mut stmt = (self.conn()).prepare(
            "SELECT id, run FROM jobs WHERE status = 'waiting_children' AND run IS NOT NULL",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, JobId>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok((rows.into_iter())
            .filter_map(|(id, run)| Some((id, u64::try_from(run).ok()?)))
            .collect())
    }

    /// 組題目要的那一份。要包在 `one_read` 裡叫。
    pub fn wake_facts(&self, row: &JobRow) -> Result<WakeFacts, StoreError> {
        let (id, job) = (row.id, &row.job);
        let run = open_run(job).unwrap_or(-1);
        let (ended, all_done) = under(self.conn(), id, run)?;
        let mut why = pending(self.conn(), id, job)?;
        // 排隊的時候那件被拿出去、那句說不用了：照叫的時候記的寫。
        if why.is_empty() {
            why.clone_from(&job.wake.why);
        }
        let chat = self.chat_of(id)?;
        let said: Vec<ChatLine> = (chat.iter())
            .filter(|c| c.who == "you" && c.settled_at.is_none())
            .map(|c| ChatLine {
                id: c.id,
                text: c.text.clone(),
                at: c.at,
            })
            .collect();
        let mut ai_said: Vec<String> = (chat.iter().rev())
            .filter(|c| c.who == "ai")
            .take(AI_SAID)
            .map(|c| c.text.clone())
            .collect();
        ai_said.reverse();
        let history = self.history(id)?;
        let memo = history.iter().rev().find_map(|h| match &h.note {
            Note::WakeDone { memo, .. } => Some(memo.clone()),
            _ => None,
        });
        let seen = &job.wake.seen;
        Ok(WakeFacts {
            why,
            seen: WakeSeen {
                ended: ended.union(&seen.ended).copied().collect(),
                said: said.last().map_or(seen.said, |c| c.id.max(seen.said)),
                all_done,
            },
            under: self.all_children(id, u64::try_from(run).unwrap_or(0))?,
            said,
            unsent: self.unsent_chat(id)?,
            ai_said,
            history,
            memo: memo.filter(|m| !m.is_empty()),
        })
    }
}
