//! 讀資料檔：用只能讀的方式開，不掛鎖、不會被寫的那一支擋，也寫不進去。

use super::schema::{self, MIGRATIONS};
use super::{AiNow, HistoryRow, JobId, JobRow, Millis, RunRow, StoreError};
use foreman_core::decide::{Job, Status};
use foreman_core::place::Place;
use foreman_core::snapshot::{self, Frozen};
use foreman_core::table::Body;
use rusqlite::types::Type;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row};
use std::path::Path;

pub struct Reader {
    conn: Connection,
}

const RUN_COLUMNS: &str = "job_id, run, step, entry, started_at, ended_at, result, reason, \
     returned, account, reported_by, worker, lease_until, beat_at, last_output_at, present, \
     present_changed_at";

const JOB_COLUMNS: &str = "id, version, project, title, fingerprint, state, not_before, \
     waiting_since, parent_job, parent_step, moved_from, created_at, updated_at, place, place_since, \
     started";

impl Reader {
    /// 用只能讀的方式開。檔不在回 Io（不會建檔）；結構不是這支程式的最新版回 NotCurrent（讀的這一邊不升級）。
    pub fn open(path: &Path) -> Result<Reader, StoreError> {
        if !path.exists() {
            return Err(StoreError::Io(format!("資料檔不在：{}", path.display())));
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let (file, program) = (schema::version(&conn)?, schema::latest(MIGRATIONS));
        if file != program {
            return Err(StoreError::NotCurrent { file, program });
        }
        Ok(Reader { conn })
    }

    pub fn job(&self, id: JobId) -> Result<Option<JobRow>, StoreError> {
        let sql = format!("SELECT {JOB_COLUMNS} FROM jobs WHERE id = ?1");
        let raw = self.conn.query_row(&sql, [id], raw_row).optional()?;
        raw.map(|raw| self.finish(raw)).transpose()
    }

    /// 全部的工作，照編號排。
    pub fn jobs(&self) -> Result<Vec<JobRow>, StoreError> {
        let sql = format!("SELECT {JOB_COLUMNS} FROM jobs ORDER BY id");
        let mut stmt = self.conn.prepare(&sql)?;
        let raws = stmt
            .query_map([], raw_row)?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter().map(|raw| self.finish(raw)).collect()
    }

    /// 這件工作的歷史，照第幾筆排。沒有這件工作、或第 1 版升上來還沒走過的，回空的。
    /// 哪一筆轉不回來回 `BadState`。
    pub fn history(&self, job: JobId) -> Result<Vec<HistoryRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, at, version, actor, note FROM history WHERE job_id = ?1 ORDER BY seq",
        )?;
        let raws = stmt
            .query_map([job], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter()
            .map(|(seq, at, version, actor, note)| {
                let note = serde_json::from_str(&note).map_err(|e| StoreError::BadState {
                    job,
                    detail: format!("歷史第 {seq} 筆：{e}"),
                })?;
                Ok(HistoryRow {
                    seq,
                    at,
                    version,
                    actor,
                    note,
                })
            })
            .collect()
    }

    /// 一件工作每次執行的每一列，照編號排。沒有這件工作回空的。
    pub fn runs(&self, job: JobId) -> Result<Vec<RunRow>, StoreError> {
        let sql = format!("SELECT {RUN_COLUMNS} FROM runs WHERE job_id = ?1 ORDER BY run");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([job], run_row)?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// 全部還沒結束的執行，照工作、編號排（給巡查用）。
    pub fn open_runs(&self) -> Result<Vec<RunRow>, StoreError> {
        let sql =
            format!("SELECT {RUN_COLUMNS} FROM runs WHERE ended_at IS NULL ORDER BY job_id, run");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], run_row)?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// 這件工作的 AI 現在在不在（見 `ai_now`），加上這件工作所有執行裡最晚的「AI 最後輸出時間」
    /// （重派後新那一列還沒輸出時，照樣看得到上一次的）。沒有這件工作回 `None`。
    /// 凍結的表讀不回來時，在跑的那一格是 AI 還是程式不知道，回不知道；存的狀態讀不回來照 `job` 回錯。
    pub fn ai(
        &self,
        id: JobId,
        now: Millis,
    ) -> Result<Option<(AiNow, Option<Millis>)>, StoreError> {
        let Some(row) = self.job(id)? else {
            return Ok(None);
        };
        let (mut is_ai, mut current) = (None, None);
        if let Status::Running { step, run } = row.job.status {
            is_ai = self.frozen(&row.fingerprint).ok().and_then(|f| {
                match f.table.steps.get(step).map(|s| &s.body) {
                    Some(Body::Ai { .. }) => Some(true),
                    Some(Body::Program { .. }) => Some(false),
                    _ => None,
                }
            });
            let sql = format!("SELECT {RUN_COLUMNS} FROM runs WHERE job_id = ?1 AND run = ?2");
            let run = i64::try_from(run)
                .map_err(|_| StoreError::Db(format!("執行編號 {run} 超過資料檔整數的範圍")))?;
            current = self
                .conn
                .query_row(&sql, rusqlite::params![id, run], run_row)
                .optional()?;
        }
        let last_output: Option<Millis> = self.conn.query_row(
            "SELECT max(last_output_at) FROM runs WHERE job_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        Ok(Some((
            ai_now(&row.job.status, is_ai, current.as_ref(), now),
            last_output,
        )))
    }

    /// 讀出凍結的內容再驗一次、讀回成表與檔。
    pub fn frozen(&self, fingerprint: &str) -> Result<Frozen, StoreError> {
        let body: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT body FROM snapshots WHERE fingerprint = ?1",
                [fingerprint],
                |r| r.get(0),
            )
            .optional()?;
        let body = body.ok_or_else(|| StoreError::NoSuchSnapshot(fingerprint.to_string()))?;
        snapshot::thaw(fingerprint, &body).map_err(StoreError::BadSnapshot)
    }

    fn finish(&self, (mut row, state): (JobRow, String)) -> Result<JobRow, StoreError> {
        row.job = serde_json::from_str(&state).map_err(|e| StoreError::BadState {
            job: row.id,
            detail: e.to_string(),
        })?;
        let mut stmt = self
            .conn
            .prepare("SELECT waits_for FROM job_waits WHERE job_id = ?1 ORDER BY waits_for")?;
        row.waits = stmt
            .query_map([row.id], |r| r.get(0))?
            .collect::<Result<Vec<JobId>, _>>()?;
        Ok(row)
    }
}

/// AI 現在在不在。照順序：
/// 1. 工作不是在跑：不在；`since` 空（離開在跑那次寫入加了版本號，`updated_at` 已經記了時間）。
/// 2. 在跑的是程式格子：在（控制程式自己在做，不看工人）；`since` 空（進格那次寫入記了時間）。
/// 3. 不知道這一格是 AI 還是程式（`is_ai` 空，表讀不回來）：不知道。
/// 4. 沒有這次執行的列、或還沒借出：不知道。
/// 5. 標成不在：不在，從標成不在那一刻起。
/// 6. 期限過了：不在，從期限那一刻起（巡查確認工人是不是真的停了的這段時間，畫面看到的是不在）。
/// 7. 其他：在，從最後一次翻成在起。
pub fn ai_now(status: &Status, is_ai: Option<bool>, run: Option<&RunRow>, now: Millis) -> AiNow {
    let answer = |running, since| AiNow { running, since };
    if !matches!(status, Status::Running { .. }) {
        return answer(Some(false), None);
    }
    match is_ai {
        Some(false) => return answer(Some(true), None),
        None => return answer(None, None),
        Some(true) => {}
    }
    let Some(r) = run else {
        return answer(None, None);
    };
    match r.present {
        None => answer(None, None),
        Some(false) => answer(Some(false), r.present_changed_at),
        Some(true) => match r.lease_until {
            Some(until) if until < now => answer(Some(false), Some(until)),
            _ => answer(Some(true), r.present_changed_at),
        },
    }
}

/// 每次執行一列。編號、格子、進格次數是負的或太大只會是有人手改過資料檔，當讀錯回出去。
fn run_row(r: &Row) -> rusqlite::Result<RunRow> {
    let int = |i: usize| -> rusqlite::Result<i64> { r.get(i) };
    let bad = |i: usize, e: std::num::TryFromIntError| {
        rusqlite::Error::FromSqlConversionFailure(i, Type::Integer, Box::new(e))
    };
    let present: Option<i64> = r.get(15)?;
    Ok(RunRow {
        job: r.get(0)?,
        run: u64::try_from(int(1)?).map_err(|e| bad(1, e))?,
        step: usize::try_from(int(2)?).map_err(|e| bad(2, e))?,
        entry: u32::try_from(int(3)?).map_err(|e| bad(3, e))?,
        started_at: r.get(4)?,
        ended_at: r.get(5)?,
        result: r.get(6)?,
        reason: r.get(7)?,
        returned: r.get(8)?,
        account: r.get(9)?,
        reported_by: r.get(10)?,
        worker: r.get(11)?,
        lease_until: r.get(12)?,
        beat_at: r.get(13)?,
        last_output_at: r.get(14)?,
        present: present.map(|p| p == 1),
        present_changed_at: r.get(16)?,
    })
}

/// 一列先讀成 `JobRow`（狀態與先後還沒填）加上狀態原文；轉狀態要回自己的錯，不在這裡做。
fn raw_row(r: &Row) -> rusqlite::Result<(JobRow, String)> {
    let parent_job: Option<JobId> = r.get(8)?;
    let parent_step: Option<i64> = r.get(9)?;
    // 兩欄要同時有值或同時空、格子序號不能是負的；不合就報錯，不當成「沒有父工作」。
    let parent = match (parent_job, parent_step) {
        (None, None) => None,
        (Some(job), Some(step)) => Some((
            job,
            usize::try_from(step).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(9, Type::Integer, Box::new(e))
            })?,
        )),
        _ => {
            let what = "parent_step（要跟 parent_job 同時有值或同時空）".to_string();
            return Err(rusqlite::Error::InvalidColumnType(9, what, Type::Null));
        }
    };
    let row = JobRow {
        id: r.get(0)?,
        version: r.get(1)?,
        project: r.get(2)?,
        title: r.get(3)?,
        fingerprint: r.get(4)?,
        job: Job {
            status: foreman_core::decide::Status::Pending,
            facts: Default::default(),
            lists: Default::default(),
            entries: Default::default(),
            backs: Default::default(),
            feedback: Vec::new(),
            last_run: 0,
            lost: Default::default(),
        },
        waits: Vec::new(),
        not_before: r.get(6)?,
        waiting_since: r.get(7)?,
        parent,
        moved_from: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
        place: {
            let code: String = r.get(13)?;
            Place::parse(&code).ok_or_else(|| {
                rusqlite::Error::InvalidColumnType(
                    13,
                    format!("place（不認得的 {code}）"),
                    Type::Text,
                )
            })?
        },
        place_since: r.get(14)?,
        started: r.get::<_, i64>(15)? == 1,
    };
    Ok((row, r.get(5)?))
}
