//! 讀資料檔：用只能讀的方式開，不掛鎖、不會被寫的那一支擋，也寫不進去。

use super::schema::{self, MIGRATIONS};
use super::{HistoryRow, JobId, JobRow, StoreError};
use foreman_core::decide::Job;
use foreman_core::place::Place;
use foreman_core::snapshot::{self, Frozen};
use rusqlite::types::Type;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row};
use std::path::Path;

pub struct Reader {
    conn: Connection,
}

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

    /// 檔裡已經有表、結構版本卻是 0：不是 foreman 建的檔（例如 `--db` 打錯指到別支程式的 SQLite 檔）。
    /// 升級或寫入之前先問這個，別去改別人的檔。空檔（0 位元組）不算：那是還沒建好的檔，建成 foreman 的無害。
    pub fn foreign(path: &Path) -> Result<bool, StoreError> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let tables: i64 = conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))?;
        Ok(schema::version(&conn)? == 0 && tables > 0)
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
