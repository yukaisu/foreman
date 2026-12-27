//! 統籌工作底下有哪些還沒給 AI 看過的事、現在能不能叫它起來看，與那次的題目要從資料檔讀的東西。
//!
//! 「看過了」只認 `Job.wake.seen`（哪幾件結束了、停在哪一次、你說到第幾句）：看成才換掉，沒看成的下次同樣的事再算一次。
//! 巡查、寫入（`Event::Wake`）、組題目都問 `pending`，三邊算的才會是同一批。

use super::apply::{Loaded, lead_add, parse_state};
use super::chat::ChatLine;
use super::read::{Reader, child_busy, wrapping};
use super::{HistoryRow, JobId, JobRow, Millis, StoreError};
use crate::cmd_job::text::plain;
use foreman_core::decide::{
    Job, Note, Refusal, STUCK_HOURS, Status, WakeSeen, WakeWhy, wake_again_after,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Serialize;
use std::collections::BTreeSet;

/// 停在開著的那一格就回那次執行的編號（底下的工作指回來的）。
pub(super) fn open_run(job: &Job) -> Option<i64> {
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

/// 底下全部結束了的話，是從幾點起：各件結束那刻的最大值；還沒全部結束、一件都沒有、不是停在開著的那一格是 `None`。
/// 「等你」列不列（`read.rs`）、收不收晚點提醒（`apply.rs`）都問這支，跟擋核准的「還有沒結束的」同一個算法（`child_busy`）。
///
/// 一件從停在收尾那刻就算結束，所以先看它：之後談完變成做完，時間不變，通知才不會重送。
/// 換步驟表會讓一般關卡直接變成收尾、歷史不多一筆，這時用它停下的時間（`waiting_since`）。
/// 不用 `updated_at`、`place_since`：收工、改標題會改它們。
/// 拿出去的也看：還在做的，從拿出去那刻才算全部結束；拿出去時已經停在收尾的，照它停下那刻算，時間才不會往回跳、通知重送。
/// 不處理的誤差：換版才變成收尾的又拿出去，會改從拿出去那刻算、多通知一次（現有的步驟表都不會這樣換）。
pub(super) fn all_done_since(
    conn: &Connection,
    id: JobId,
    job: &Job,
) -> Result<Option<Millis>, StoreError> {
    let Some(run) = open_run(job) else {
        return Ok(None);
    };
    if !under(conn, id, run)?.1 {
        return Ok(None);
    }
    // 停在收尾那刻；之後換版退回重做的不算數，它又在做了。
    let wrapped = |kid: &str, more: &str| {
        format!(
            "(SELECT max(h.at) FROM history h WHERE h.job_id = {kid} AND h.kind = 'stopped' \
               AND json_extract(h.note, '$.why.kind') = 'wrap_up' {more} \
               AND NOT EXISTS (SELECT 1 FROM history b WHERE b.job_id = h.job_id AND b.seq > h.seq \
                 AND b.kind = 'table_switched' AND json_extract(b.note, '$.how') = 'move_back'))"
        )
    };
    let here = wrapped("c.id", "");
    let out = wrapped("json_extract(d.note, '$.job')", "AND h.at <= d.at");
    let sql = format!(
        "SELECT max(max(coalesce({here}, \
           (SELECT max(h.at) FROM history h WHERE h.job_id = c.id AND h.kind IN ('finished', 'cancelled')), \
           c.waiting_since, c.created_at)), \
           coalesce((SELECT max(coalesce({out}, d.at)) \
             FROM history d WHERE d.job_id = ?1 AND d.kind = 'child_detached'), 0)) \
         FROM jobs c WHERE c.parent_job = ?1 AND c.parent_run = ?2"
    );
    Ok(conn.query_row(&sql, params![id, run], |r| r.get(0))?)
}

/// 底下停下等你滿 `STUCK_HOURS` 小時的，照編號排：哪一件、停下那次的執行編號。
/// 停下等你的從停下那刻算（停在收尾的不算，已經合併了），AI 問了題還沒答的從最早問的那題算。
/// 只看按過開始的（資料檔擋著，按過的一定在本週）；移出本週不歸零，移回來按了開始照原本那刻算。
fn stuck(
    conn: &Connection,
    now: Millis,
    id: JobId,
    run: i64,
) -> Result<Vec<(JobId, u64)>, StoreError> {
    let sql = format!(
        "SELECT id, run FROM jobs WHERE parent_job = ?1 AND parent_run = ?2 \
         AND started = 1 AND CASE status \
           WHEN 'waiting_you' THEN CASE WHEN NOT {} THEN waiting_since END \
           WHEN 'running' THEN (SELECT min(q.asked_at) FROM questions q \
             WHERE q.job_id = jobs.id AND q.run = jobs.run AND q.answer IS NULL) \
         END <= ?3 ORDER BY id",
        wrapping("jobs")
    );
    let mut stmt = conn.prepare(&sql)?;
    let since = now.saturating_sub(STUCK_HOURS * 3_600_000);
    let rows = stmt
        .query_map(params![id, run, since], |r| {
            Ok((r.get::<_, JobId>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok((rows.into_iter())
        .filter_map(|(k, run)| Some((k, u64::try_from(run).ok()?)))
        .collect())
}

/// 還沒給 AI 看過的事，照結束的（編號小的在前）、停太久的、排的時間到了、上次沒加成要再試的、你說的、全部結束排。不是停在開著的那一格是空的。
/// 做完後又加一件、那件也做完：算又一次全部結束。
pub(super) fn pending(
    conn: &Connection,
    now: Millis,
    id: JobId,
    job: &Job,
) -> Result<Vec<WakeWhy>, StoreError> {
    let Some(run) = open_run(job) else {
        return Ok(Vec::new());
    };
    let seen = &job.wake.seen;
    let (ended, all_done) = under(conn, id, run)?;
    let mut why: Vec<WakeWhy> = (ended.difference(&seen.ended))
        .map(|k| WakeWhy::Ended { job: *k })
        .collect();
    let again = !why.is_empty() || !seen.all_done;
    // 用大於：換回舊版步驟表時編號會變小，同一次停不再叫。
    why.extend(
        (stuck(conn, now, id, run)?.into_iter())
            .filter(|(k, r)| seen.stuck.get(k).is_none_or(|s| r > s))
            .map(|(job, run)| WakeWhy::Stuck { job, run }),
    );
    let due = job.wake.next_at.filter(|at| *at <= now);
    why.extend(due.map(|at| WakeWhy::Due { at }));
    let again_at = job.wake.again_at.filter(|at| *at <= now);
    why.extend(again_at.map(|at| WakeWhy::AddAgain { at }));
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
    let why = pending(tx, now, row.id, &job)?;
    if why.is_empty() || !ready(tx, now, row.id, &job, &why)? {
        return Err(StoreError::Refused(Refusal::NotNow));
    }
    Ok(why)
}

/// 組題目要的，同一次讀取算出來的一份：印的與記成看過的才是同一批。
pub struct WakeFacts {
    pub why: Vec<WakeWhy>,
    /// 看成時要記的：這一刻結束了的、印出去的停太久的、你說到第幾句、是不是全部結束。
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

/// 統籌工作的 AI 最近一次看完寫的判斷（面板 `judged`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Judged {
    /// 看完的時間。
    pub at: Millis,
    /// 要加的工作沒加成時，前面是程式寫的原因。已經過 `plain`，超過 `JUDGED_CHARS` 字的截掉、加「…」。
    pub text: String,
    /// 它排了幾點再看；沒排是空的。
    pub next_at: Option<Millis>,
    /// 底下有結束的事還沒給它看過。不比時間：最後一件在它看的途中才結束時，看完的時間比較晚，它卻沒看到。
    pub stale: bool,
}

/// 面板上的判斷最多幾個字。真的 AI 寫過一次約 190 字，寫太長的會把按鈕推出手機第一屏。
/// 常看到「…」、要另外用 `foreman job show` 看全文時加長；300 字以內就把按鈕推出第一屏時縮短。
const JUDGED_CHARS: usize = 300;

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
        let why = pending(self.conn(), now, id, job)?;
        if why.is_empty() || !ready(self.conn(), now, id, job, &why)? {
            return Ok(Vec::new());
        }
        Ok(why)
    }

    /// 統籌工作的 AI 最近一次的判斷；沒看過、不是停在開著的那一格是 `None`。
    pub(super) fn judged(&self, now: Millis, row: &JobRow) -> Result<Option<Judged>, StoreError> {
        if open_run(&row.job).is_none() {
            return Ok(None);
        }
        let last: Option<(Millis, String, Option<Millis>)> = (self.conn())
            .query_row(
                "SELECT at, CAST(json_extract(note, '$.judged') AS TEXT), json_extract(note, '$.next_at') \
                 FROM history WHERE job_id = ?1 AND kind = 'wake_done' ORDER BY seq DESC LIMIT 1",
                [row.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((at, text, next_at)) = last else {
            return Ok(None);
        };
        // AI 寫判斷時不知道會不會加成，可能說「加了」：前面先寫沒有加。
        let text = match &row.job.wake.refused {
            Some(why) => plain(&format!("要加的工作沒有加：{why}。{text}")),
            None => plain(&text),
        };
        let mut short: String = text.chars().take(JUDGED_CHARS).collect();
        if short.len() < text.len() {
            short.push('…');
        }
        let why = pending(self.conn(), now, row.id, &row.job)?;
        let stale = (why.iter()).any(|w| matches!(w, WakeWhy::Ended { .. } | WakeWhy::AllDone));
        Ok(Some(Judged {
            at,
            text: short,
            next_at,
            stale,
        }))
    }

    /// 這件統籌工作的 AI 這次最多加幾件、加得了哪幾種（表名與說法）、還寫得了哪幾個別的專案。
    pub fn may_add(
        &self,
        row: &JobRow,
    ) -> Result<(usize, lead_add::Kinds, Vec<String>), StoreError> {
        let left = lead_add::ADD_TOTAL.saturating_sub(lead_add::added(self.conn(), row.id)?);
        Ok((
            left.min(lead_add::ADD_EACH),
            lead_add::open_now(self.conn())?,
            lead_add::projects(self.conn(), row)?,
        ))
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

    /// 組題目要的那一份；`now` 是題目上印的現在。要包在 `one_read` 裡叫。
    pub fn wake_facts(&self, now: Millis, row: &JobRow) -> Result<WakeFacts, StoreError> {
        let (id, job) = (row.id, &row.job);
        let run = open_run(job).unwrap_or(-1);
        let (ended, all_done) = under(self.conn(), id, run)?;
        let mut why = pending(self.conn(), now, id, job)?;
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
        // 從印出去的原因拿，不重新算：排隊時那件被移走、題目照叫的時候記的印，也算看過，移回來才不會為同一次停再叫。
        let mut stuck = seen.stuck.clone();
        for w in &why {
            if let WakeWhy::Stuck { job, run } = w {
                let known = stuck.entry(*job).or_insert(*run);
                *known = (*known).max(*run);
            }
        }
        Ok(WakeFacts {
            why,
            seen: WakeSeen {
                ended: ended.union(&seen.ended).copied().collect(),
                said: said.last().map_or(seen.said, |c| c.id.max(seen.said)),
                all_done,
                stuck,
                due: None,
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
