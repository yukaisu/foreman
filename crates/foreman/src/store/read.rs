//! 讀資料檔：用只能讀的方式開，不掛鎖、不會被寫的那一支擋，也寫不進去。
//!
//! 讀工作時逐件讀到底：一件讀不出來（狀態轉不回、父工作兩欄不合、凍結的表讀不回）只標那一件，
//! 其他件照常；每件順便算好要不要你出手（`foreman_core::needs_you`），網頁與指令都拿這份。
//! 每件各讀回一次凍結的表、不快取：1,000 件同一份表量過不慢（`tests/store_read_each.rs` 的計時測試）。

use super::schema::{self, MIGRATIONS};
use super::{
    AiNow, EffectRow, HistoryRow, JobId, JobRow, Millis, Read, Readable, RunRow, StoreError,
    Unreadable, You,
};
use foreman_core::decide::{Job, Status};
use foreman_core::needs_you::{OpenQuestion, Waiting, needs_you};
use foreman_core::place::Place;
use foreman_core::snapshot::{self, Frozen};
use foreman_core::start::Waited;
use foreman_core::table::Body;
use rusqlite::types::Type;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row};
use std::collections::BTreeMap;
use std::path::Path;

/// 按過開始、還在等開始的一件工作，給巡查判能不能開始。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartCandidate {
    pub job: JobId,
    pub waits: Vec<Waited>,
    pub not_before: Option<Millis>,
}

pub struct Reader {
    conn: Connection,
}

const RUN_COLUMNS: &str = "job_id, run, step, entry, started_at, ended_at, result, reason, \
     returned, account, reported_by, worker, lease_until, beat_at, last_output_at, present, \
     present_changed_at";

const JOB_COLUMNS: &str = "id, version, project, title, fingerprint, state, not_before, \
     waiting_since, parent_job, parent_step, moved_from, created_at, updated_at, place, place_since, \
     started, stream, dropped_reason, merged_into";

impl Reader {
    /// 用只能讀的方式開。檔不在回 Io（不會建檔）；不是 foreman 的檔回 Db（`schema::foreign`）；
    /// 結構不是這支程式的最新版回 NotCurrent（讀的這一邊不升級）。
    pub fn open(path: &Path) -> Result<Reader, StoreError> {
        if !path.exists() {
            return Err(StoreError::Io(format!("資料檔不在：{}", path.display())));
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        if schema::foreign(&conn)? {
            return Err(schema::foreign_error(path));
        }
        let (file, program) = (schema::version(&conn)?, schema::latest(MIGRATIONS));
        if file != program {
            return Err(StoreError::NotCurrent { file, program });
        }
        Ok(Reader { conn })
    }

    /// 一件工作；沒有這件回 `None`。讀不出來回 `Read::Unreadable`，外層的錯只有整個資料檔讀不了。
    pub fn job(&self, id: JobId) -> Result<Option<Read>, StoreError> {
        let sql = format!("SELECT {JOB_COLUMNS} FROM jobs WHERE id = ?1");
        let raw = self.conn.query_row(&sql, [id], raw_row).optional()?;
        raw.map(|raw| self.read_one(raw)).transpose()
    }

    /// 全部的工作，照編號排。一件讀不出來不影響其他件：那件回 `Read::Unreadable`。
    /// 外層的錯只有整個資料檔讀不了。
    pub fn jobs(&self) -> Result<Vec<Read>, StoreError> {
        let sql = format!("SELECT {JOB_COLUMNS} FROM jobs ORDER BY id");
        let mut stmt = self.conn.prepare(&sql)?;
        let raws = stmt
            .query_map([], raw_row)?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter().map(|raw| self.read_one(raw)).collect()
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

    /// 還沒做完的要做的事，照編號排（巡查一筆筆領）。一筆的 `effect` 讀不懂只標那一筆，其他筆照常；
    /// 外層的錯只有整個資料檔讀不了。
    pub fn open_effects(&self) -> Result<Vec<EffectRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, job_id, effect, created_at FROM effects WHERE done_at IS NULL ORDER BY id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let text: String = r.get(2)?;
                Ok(EffectRow {
                    id: r.get(0)?,
                    job: r.get(1)?,
                    effect: serde_json::from_str(&text).map_err(|e| format!("{e}：{text}")),
                    created_at: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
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

    /// 按過開始、還在等開始的每件工作（本週、按過開始、狀態是等開始），照編號排，給巡查判能不能開始：
    /// 編號、要等的各自怎樣（照 `job_waits` 的編號排）、最早時間。要等的那件狀態讀不出來算還沒結束。
    pub fn start_candidates(&self) -> Result<Vec<StartCandidate>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, not_before FROM jobs \
             WHERE status = 'pending' AND place = 'this_week' AND started = 1 ORDER BY id",
        )?;
        let jobs = stmt
            .query_map([], |r| {
                Ok((r.get::<_, JobId>(0)?, r.get::<_, Option<Millis>>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        jobs.into_iter()
            .map(|(id, not_before)| {
                let waits = waits_of(&self.conn, id)?;
                Ok(StartCandidate {
                    job: id,
                    waits,
                    not_before,
                })
            })
            .collect()
    }

    /// 還沒結束的每次執行，叫 AI 做那一格的那筆要做的事是什麼時候交給工人的（那筆標做完的時間）。
    /// 還沒交出去的不在裡面。鍵是（工作, 執行編號）。一句查完，巡查每輪查一次。
    pub fn handed_times(&self) -> Result<BTreeMap<(JobId, u64), Millis>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT r.job_id, r.run, min(e.done_at) FROM runs r JOIN effects e \
             ON e.job_id = r.job_id AND json_extract(e.effect, '$.kind') = 'run' \
             AND json_extract(e.effect, '$.run') = r.run \
             WHERE r.ended_at IS NULL AND e.done_at IS NOT NULL GROUP BY r.job_id, r.run",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, JobId>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Millis>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(job, run, at)| {
                let run = u64::try_from(run)
                    .map_err(|_| StoreError::Db(format!("執行編號 {run} 是負的")))?;
                Ok(((job, run), at))
            })
            .collect()
    }

    /// 這件工作的 AI 現在在不在（見 `ai_now`），加上這件工作所有執行裡最晚的「AI 最後輸出時間」
    /// （重派後新那一列還沒輸出時，照樣看得到上一次的）。沒有這件工作回 `None`。
    /// 這件讀不出來（狀態或凍結的表讀不回）時，在跑的是 AI 還是程式不知道，回不知道。
    pub fn ai(
        &self,
        id: JobId,
        now: Millis,
    ) -> Result<Option<(AiNow, Option<Millis>)>, StoreError> {
        let last_output: Option<Millis> = self.conn.query_row(
            "SELECT max(last_output_at) FROM runs WHERE job_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        let read = match self.job(id)? {
            None => return Ok(None),
            Some(Read::Unreadable(_)) => {
                let unknown = AiNow {
                    running: None,
                    since: None,
                };
                return Ok(Some((unknown, last_output)));
            }
            Some(Read::Ok(r)) => r,
        };
        let status = &read.row.job.status;
        let Status::Running { step, run } = *status else {
            return Ok(Some((ai_now(status, None, None, now), last_output)));
        };
        // 在跑的工作一定讀回了表（只有做完、取消不讀）；格子對不上表就當不知道。
        let is_ai = match read.table.as_ref().and_then(|t| t.steps.get(step)) {
            Some(s) => match s.body {
                Body::Ai { .. } => Some(true),
                Body::Program { .. } => Some(false),
                Body::Gate { .. } | Body::Children { .. } => None,
            },
            None => None,
        };
        let sql = format!("SELECT {RUN_COLUMNS} FROM runs WHERE job_id = ?1 AND run = ?2");
        let run = i64::try_from(run)
            .map_err(|_| StoreError::Db(format!("執行編號 {run} 超過資料檔整數的範圍")))?;
        let current = self
            .conn
            .query_row(&sql, rusqlite::params![id, run], run_row)
            .optional()?;
        Ok(Some((
            ai_now(status, is_ai, current.as_ref(), now),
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

    /// 一件工作讀到底：驗父工作兩欄 → 轉狀態 → 讀要等的 →（做完、取消到此為止）→ 讀回凍結的表
    /// → 讀沒答的題 → 算要不要你出手。
    /// 這件自己的錯（`BadState`、`BadSnapshot`、`NoSuchSnapshot`）放進 `Read::Unreadable`；
    /// 資料庫本身的錯往外回，那是後端壞了，不是這一件壞了。
    fn read_one(&self, raw: RawRow) -> Result<Read, StoreError> {
        match self.readable(&raw) {
            Ok(r) => Ok(Read::Ok(Box::new(r))),
            Err(
                e @ (StoreError::BadState { .. }
                | StoreError::BadSnapshot(_)
                | StoreError::NoSuchSnapshot(_)),
            ) => Ok(Read::Unreadable(Box::new(raw.unreadable(e)))),
            Err(e) => Err(e),
        }
    }

    fn readable(&self, raw: &RawRow) -> Result<Readable, StoreError> {
        let id = raw.id;
        let bad = |detail: String| StoreError::BadState { job: id, detail };
        let parent = parent(id, raw.parent_job, raw.parent_step)?;
        let place =
            Place::parse(&raw.place).ok_or_else(|| bad(format!("不認得的去處 {}", raw.place)))?;
        let job: Job = serde_json::from_str(&raw.state).map_err(|e| bad(e.to_string()))?;
        let mut stmt = self
            .conn
            .prepare("SELECT waits_for FROM job_waits WHERE job_id = ?1 ORDER BY waits_for")?;
        let waits = stmt
            .query_map([id], |r| r.get(0))?
            .collect::<Result<Vec<JobId>, _>>()?;
        let done = matches!(job.status, Status::Done | Status::Cancelled);
        let row = JobRow {
            id,
            version: raw.version,
            project: raw.project.clone(),
            title: raw.title.clone(),
            fingerprint: raw.fingerprint.clone(),
            job,
            waits,
            not_before: raw.not_before,
            waiting_since: raw.waiting_since,
            parent,
            moved_from: raw.moved_from.clone(),
            place,
            place_since: raw.place_since,
            started: raw.started == 1,
            created_at: raw.created_at,
            updated_at: raw.updated_at,
            stream: raw.stream.clone(),
            dropped_reason: raw.dropped_reason.clone(),
            merged_into: raw.merged_into,
        };
        // 做完、取消的不讀回表：它們不會再等你，讀回只會在檢查變嚴時讓早就收掉的工作一起冒出讀不出來。
        if done {
            return Ok(Readable {
                row,
                table: None,
                you: None,
            });
        }
        let table = self.frozen(&row.fingerprint)?.table;
        // 停的格子不在表裡（只有手改過的工作會這樣）：照表試收哪幾種會說能做、真的送卻被拒，所以標讀不出來。
        if let Some(step) = step_of(&row.job.status)
            && step >= table.steps.len()
        {
            let n = table.steps.len();
            return Err(bad(format!(
                "停在第 {step} 格（從 0 算），步驟表只有 {n} 格"
            )));
        }
        let open = self.open_questions(id)?;
        let asked: Vec<OpenQuestion> = open.iter().map(|(q, _)| *q).collect();
        let you = match needs_you(&table, &row.job, &asked) {
            None => None,
            Some(need) => {
                if let Waiting::MissingFact { fact, ty: None } = &need.waiting {
                    // 畫面格式的 missing_fact.type 一定有值；只有手改過的工作會走到這裡，補了也會被拒。
                    return Err(bad(format!("缺的資料 {fact} 步驟表沒宣告")));
                }
                let since = match &need.waiting {
                    Waiting::Choose { questions } => open
                        .iter()
                        .filter(|(q, _)| questions.contains(&q.id))
                        .map(|(_, at)| *at)
                        .min(),
                    _ => row.waiting_since,
                };
                Some(You { need, since })
            }
        };
        Ok(Readable {
            row,
            table: Some(table),
            you,
        })
    }

    /// 這件工作還沒答的題，帶被問的時間。執行編號是負的回 `BadState`。
    fn open_questions(&self, job: JobId) -> Result<Vec<(OpenQuestion, Millis)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, run, asked_at FROM questions WHERE job_id = ?1 AND answer IS NULL ORDER BY id",
        )?;
        let raws = stmt
            .query_map([job], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter()
            .map(|(id, run, at)| {
                let run = u64::try_from(run).map_err(|_| StoreError::BadState {
                    job,
                    detail: format!("題目 {id} 的執行編號是負的：{run}"),
                })?;
                Ok((OpenQuestion { id, run }, at))
            })
            .collect()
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

/// 狀態停在第幾格；沒有格子的狀態是 `None`。不寫 `_`：狀態多一種時這裡編不過。
fn step_of(status: &Status) -> Option<usize> {
    match status {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => Some(*step),
        Status::Pending | Status::Done | Status::Cancelled => None,
    }
}

/// 父工作兩欄：要同時有值或同時空、格子序號不能是負的；不合是這一件讀不出來，不當成「沒有父工作」。
fn parent(
    id: JobId,
    job: Option<JobId>,
    step: Option<i64>,
) -> Result<Option<(JobId, usize)>, StoreError> {
    let bad = |detail: String| StoreError::BadState { job: id, detail };
    match (job, step) {
        (None, None) => Ok(None),
        (Some(j), Some(s)) => usize::try_from(s)
            .map(|s| Some((j, s)))
            .map_err(|_| bad(format!("parent_step 是負的：{s}"))),
        _ => Err(bad("parent_job、parent_step 要同時有值或同時空".to_string())),
    }
}

/// 一列的原始欄位，還沒驗、還沒轉。欄位名就是 `jobs` 表的欄位名。
struct RawRow {
    id: JobId,
    version: i64,
    project: String,
    title: String,
    fingerprint: String,
    state: String,
    not_before: Option<Millis>,
    waiting_since: Option<Millis>,
    parent_job: Option<JobId>,
    parent_step: Option<i64>,
    moved_from: Option<String>,
    created_at: Millis,
    updated_at: Millis,
    place: String,
    place_since: Millis,
    started: i64,
    stream: Option<String>,
    dropped_reason: Option<String>,
    merged_into: Option<JobId>,
}

impl RawRow {
    fn unreadable(self, error: StoreError) -> Unreadable {
        Unreadable {
            id: self.id,
            version: self.version,
            project: self.project,
            title: self.title,
            fingerprint: self.fingerprint,
            waiting_since: self.waiting_since,
            not_before: self.not_before,
            parent_job: self.parent_job,
            parent_step: self.parent_step,
            moved_from: self.moved_from,
            created_at: self.created_at,
            updated_at: self.updated_at,
            place: self.place,
            place_since: self.place_since,
            started: self.started == 1,
            stream: self.stream,
            dropped_reason: self.dropped_reason,
            merged_into: self.merged_into,
            error,
        }
    }
}

/// 一列只讀原始欄位；驗與轉在 `readable`，錯的是那一件。
fn raw_row(r: &Row) -> rusqlite::Result<RawRow> {
    Ok(RawRow {
        id: r.get(0)?,
        version: r.get(1)?,
        project: r.get(2)?,
        title: r.get(3)?,
        fingerprint: r.get(4)?,
        state: r.get(5)?,
        not_before: r.get(6)?,
        waiting_since: r.get(7)?,
        parent_job: r.get(8)?,
        parent_step: r.get(9)?,
        moved_from: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
        place: r.get(13)?,
        place_since: r.get(14)?,
        started: r.get(15)?,
        stream: r.get(16)?,
        dropped_reason: r.get(17)?,
        merged_into: r.get(18)?,
    })
}

/// 工作 `job` 開始前要等的各自怎樣，照要等的編號排。巡查挑候選與寫入前再驗都用這一句，兩邊才判得一樣。
/// 要等的那件狀態讀不出來、或那一列不見了（外鍵擋著，只有繞過程式改資料檔才會）算還沒結束，
/// 跟 `job show` 印的一致。
pub(super) fn waits_of(conn: &Connection, job: JobId) -> Result<Vec<Waited>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT j.status FROM job_waits w LEFT JOIN jobs j ON j.id = w.waits_for \
         WHERE w.job_id = ?1 ORDER BY w.waits_for",
    )?;
    let waits = stmt
        .query_map([job], |r| r.get::<_, Option<String>>(0))?
        .map(|k| k.map(|k| Waited::from_kind(k.as_deref())))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(waits)
}
