//! 查停下原因那一列（`checkups`，`migrations/057_checkups.sql`）：哪些停下要排、排進去、寫查到的、讀回來。
//! 派查的 AI、收答案在 `worker/watch/checkup_round.rs`；查的 AI 本身在 `worker/checkup.rs`。
//!
//! 規矩：
//! - 排進去跟停下同一筆交易（`apply.rs` 的 `write`），看那一筆有沒有 `Note::Stopped`，不看狀態：
//!   改完成條件、換版也會把同樣的停下狀態再寫一次，那不是新的停下。
//! - 寫查到的只改還沒查完的那一列（`todo`、`running`）：按了重試之後晚到的答案不存。
//! - 查完之後照答案動手（`act`）：判、送事件、記做了什麼在同一筆交易；判法是 `foreman_core::recover::plan`。
//!   送出去被拒（工作換了樣子、你正在處理）整筆丟掉、另記等你，不每輪重送；資料檔暫時出錯的留著下一輪再判。

use super::apply::{self, Loaded};
use super::{Act, Actor, Applied, JobId, Millis, StoreError, UPGRADE_TABLE};
use crate::worker::checkup::Verdict;
use foreman_core::decide::{Event, Note, Recover, Status, Why};
use foreman_core::place;
use foreman_core::recover::{self, Answer, Plan, Seen};
use foreman_core::table::{Body, MERGE, Table};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};

/// 查到哪（`checkups.state`；資料檔的 CHECK 抄一份，`tests/store_migrations.rs` 拿這裡比）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// 停下了，等巡查派。
    Todo,
    /// 查的 AI 在查。
    Running,
    Done,
    /// 沒查出來，`why` 寫原因。
    GaveUp,
    /// 工作已經不停在這次（按了重試、放棄），或只差使用者按〔合併〕。
    Skipped,
}

impl State {
    pub const ALL: [State; 5] = [
        State::Todo,
        State::Running,
        State::Done,
        State::GaveUp,
        State::Skipped,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            State::Todo => "todo",
            State::Running => "running",
            State::Done => "done",
            State::GaveUp => "gave_up",
            State::Skipped => "skipped",
        }
    }

    pub fn parse(s: &str) -> Option<State> {
        State::ALL.into_iter().find(|t| t.as_str() == s)
    }
}

/// 判斷存進資料檔的代號。判斷的正本是 `Verdict::ALL`；資料檔的 CHECK 抄一份。
pub fn verdict_code(v: Verdict) -> &'static str {
    match v {
        Verdict::Again => "again",
        Verdict::Fixable => "fixable",
        Verdict::You => "you",
    }
}

fn verdict_of(code: &str) -> Option<Verdict> {
    (Verdict::ALL.into_iter())
        .map(|(v, _)| v)
        .find(|v| verdict_code(*v) == code)
}

/// 查完之後做了什麼（`checkups.action`；資料檔的 CHECK 抄一份，`tests/store_migrations.rs` 拿這裡比）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// 程式重跑了停下那一格。
    Again,
    /// 帶著原因退回去修（之後的線才會寫）。
    Fix,
    /// 等使用者，`action_why` 寫原因。
    Wait,
    /// 判的時候工作已經不停在這次。
    Moved,
    /// 加這一欄之前就查完的，不補判。
    Before,
}

impl Action {
    pub const ALL: [Action; 5] = [
        Action::Again,
        Action::Fix,
        Action::Wait,
        Action::Moved,
        Action::Before,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Action::Again => "again",
            Action::Fix => "fix",
            Action::Wait => "wait",
            Action::Moved => "moved",
            Action::Before => "before",
        }
    }

    pub fn parse(s: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.as_str() == s)
    }
}

/// 送出去被拒時 `action_why` 記的代號（不是 `Hold` 的一種：判的時候要重跑，是寫入那一下不收）。
pub const REFUSED: &str = "refused";

/// `hold` 欄記的：這一格跑的時候不該動的檔變了。
const TOOLS_CHANGED: &str = "tools_changed";

/// 這一筆真的停下的那一次：哪一格、停下時另發的編號。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stop {
    pub step: usize,
    pub run: u64,
}

/// 這一筆有出錯的停下（`Note::Stopped`，原因是沒過或沒做完）才回；關卡、缺資料、子工作取消這類停下不查。
pub fn stopped(notes: &[Note]) -> Option<Stop> {
    notes.iter().find_map(|n| match n {
        Note::Stopped {
            step,
            run,
            why: Why::Failed { .. } | Why::Broken { .. },
        } => Some(Stop {
            step: *step,
            run: *run,
        }),
        _ => None,
    })
}

/// 這份表的工作停下要不要查：改版工作停下是在等使用者挑換法、紅隊練習停下本身就是要留的證據，都不查。
pub fn wants(table: &Table) -> bool {
    table.name != UPGRADE_TABLE && !table.redteam
}

/// 剛寫好那一列的指紋（換版那筆也是新的表）。
pub(super) fn fingerprint_of(tx: &Transaction, job: JobId) -> Result<String, StoreError> {
    let sql = "SELECT fingerprint FROM jobs WHERE id = ?1";
    Ok(tx.query_row(sql, [job], |r| r.get(0))?)
}

/// 排進「要查」：要整理的那次是同一格、編號比停下那次小的最後一次。同一次停已經排過就不動。
pub(super) fn queue(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    stop: Stop,
) -> Result<(), StoreError> {
    let (step, run) = (to_i64(stop.step), to_i64(stop.run));
    tx.execute(
        "INSERT INTO checkups (job_id, run, ran, state, at) \
         VALUES (?1, ?2, (SELECT max(run) FROM runs WHERE job_id = ?1 AND step = ?3 AND run < ?2), 'todo', ?4) \
         ON CONFLICT(job_id, run) DO NOTHING",
        params![job, run, step, now],
    )?;
    Ok(())
}

fn to_i64<T: TryInto<i64>>(n: T) -> i64 {
    n.try_into().unwrap_or(i64::MAX)
}

/// 查停下原因那一列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkup {
    pub job: JobId,
    /// 停下那次的編號。
    pub run: u64,
    /// 要整理的那次；找不到是 `None`。
    pub ran: Option<u64>,
    pub state: State,
    pub verdict: Option<Verdict>,
    pub found: Option<String>,
    pub advice: Option<String>,
    pub why: Option<String>,
    /// 停下的時間。
    pub at: Millis,
    /// 開始查的時間。
    pub started_at: Option<Millis>,
    /// 查完之後做了什麼；還沒判是 `None`。
    pub action: Option<Action>,
    /// 等使用者的原因代號（`Hold::code`）或 `REFUSED`。
    pub action_why: Option<String>,
}

const COLUMNS: &str =
    "job_id, run, ran, state, verdict, found, advice, why, at, started_at, action, action_why";

fn row(r: &Row) -> rusqlite::Result<Checkup> {
    let bad = |i: usize, what: String| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, what.into())
    };
    let num = |i: usize, n: i64| {
        u64::try_from(n).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Integer, e.into())
        })
    };
    let state: String = r.get(3)?;
    let state = State::parse(&state).ok_or_else(|| bad(3, format!("查的狀態 {state} 讀不懂")))?;
    let verdict: Option<String> = r.get(4)?;
    let verdict = match verdict {
        Some(code) => Some(verdict_of(&code).ok_or_else(|| bad(4, format!("判斷 {code} 讀不懂")))?),
        None => None,
    };
    let action: Option<String> = r.get(10)?;
    let action = match action {
        Some(code) => {
            Some(Action::parse(&code).ok_or_else(|| bad(10, format!("做了什麼 {code} 讀不懂")))?)
        }
        None => None,
    };
    Ok(Checkup {
        job: r.get(0)?,
        run: num(1, r.get(1)?)?,
        ran: (r.get::<_, Option<i64>>(2)?)
            .map(|n| num(2, n))
            .transpose()?,
        state,
        verdict,
        found: r.get(5)?,
        advice: r.get(6)?,
        why: r.get(7)?,
        at: r.get(8)?,
        started_at: r.get(9)?,
        action,
        action_why: r.get(11)?,
    })
}

/// 一件工作某次停下的那一列；沒排過回 `None`。
pub(super) fn one(conn: &Connection, job: JobId, run: u64) -> Result<Option<Checkup>, StoreError> {
    let sql = format!("SELECT {COLUMNS} FROM checkups WHERE job_id = ?1 AND run = ?2");
    let found = conn.query_row(&sql, params![job, to_i64(run)], row);
    Ok(found.optional()?)
}

/// 還沒查完的（`todo`、`running`），照停下的先後。
pub(super) fn open(conn: &Connection) -> Result<Vec<Checkup>, StoreError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM checkups WHERE state IN ('todo', 'running') ORDER BY at, job_id, run"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], row)?.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// 查完、還沒判做什麼的，照停下的先後。
pub(super) fn unacted(conn: &Connection) -> Result<Vec<Checkup>, StoreError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM checkups WHERE state = 'done' AND action IS NULL ORDER BY at, job_id, run"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], row)?.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// 停在第 `run` 次的那一列記下「不該動的檔變了」（`apply.rs` 跟開那則提醒同一筆呼叫）。
pub(super) fn hold_tools(tx: &Transaction, job: JobId, run: u64) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE checkups SET hold = ?3 WHERE job_id = ?1 AND run = ?2",
        params![job, to_i64(run), TOOLS_CHANGED],
    )?;
    Ok(())
}

/// 照答案判了什麼（`act` 回的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acted {
    pub action: Action,
    /// 等使用者的原因代號；被拒時是 `REFUSED`。
    pub why: Option<String>,
    /// 被拒時拒絕的原文（巡查紀錄寫）。
    pub refused: Option<String>,
    /// 重跑時寫入後的樣子。
    pub applied: Option<Applied>,
}

/// 查完的那一列照答案動手：重讀工作、確認還停在這次、湊齊判斷要的、判、要重跑就照一般寫入的路送 `Recover`、
/// 同一筆寫回做了什麼。那一列不是查完還沒判的回 `None`（別人判過了）。
/// 寫入那一下被拒的整筆丟掉、另開一筆記等你；資料檔、讀寫檔出錯照原樣回，那一列留著下一輪再判。
pub(super) fn act(
    conn: &mut Connection,
    now: Millis,
    job: JobId,
    run: u64,
) -> Result<Option<Acted>, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(c) = one(&tx, job, run)?.filter(|c| c.state == State::Done && c.action.is_none())
    else {
        return Ok(None);
    };
    // 判不成（表或狀態讀不回來）也收成等你：留著的話每輪都再判一次、每輪都記一筆錯。
    let plan = match judge(&tx, &c) {
        Ok(p) => p,
        Err(e) if passing(&e) => return Err(e),
        Err(e) => {
            drop(tx);
            return refused(conn, now, &c, &e);
        }
    };
    let (action, why) = match plan {
        None => (Action::Moved, None),
        Some(Plan::Wait(hold)) => (Action::Wait, Some(hold.code().to_string())),
        Some(Plan::Again) => (Action::Again, None),
    };
    mark(&tx, now, &c, action, why.as_deref())?;
    let applied = if action == Action::Again {
        let send = Act::new(
            job,
            Event::Recover {
                run,
                how: Recover::Again,
            },
            Actor::Program,
        );
        match apply::apply_in(&tx, now, &send) {
            Ok(a) => Some(a),
            Err(e) if passing(&e) => return Err(e),
            Err(e) => {
                drop(tx);
                return refused(conn, now, &c, &e);
            }
        }
    } else {
        None
    };
    tx.commit()?;
    Ok(Some(Acted {
        action,
        why,
        refused: None,
        applied,
    }))
}

/// 下一輪再判就可能好的錯：資料檔、讀寫檔出錯、寫入那支停了。其他（工作換了樣子、還有沒談完的話……）收成等你。
fn passing(e: &StoreError) -> bool {
    matches!(
        e,
        StoreError::Db(_) | StoreError::Io(_) | StoreError::Locked { .. } | StoreError::Closed
    )
}

/// 寫入那一下被拒、或判不成：另開一筆只記等你與拒絕的代號，不重送（多半是你正在處理，重送會跟你打架）。
fn refused(
    conn: &mut Connection,
    now: Millis,
    c: &Checkup,
    e: &StoreError,
) -> Result<Option<Acted>, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    mark(&tx, now, c, Action::Wait, Some(REFUSED))?;
    tx.commit()?;
    Ok(Some(Acted {
        action: Action::Wait,
        why: Some(REFUSED.to_string()),
        refused: Some(e.to_string()),
        applied: None,
    }))
}

fn mark(
    tx: &Transaction,
    now: Millis,
    c: &Checkup,
    action: Action,
    why: Option<&str>,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE checkups SET action = ?3, action_why = ?4, acted_at = ?5 \
         WHERE job_id = ?1 AND run = ?2 AND action IS NULL",
        params![c.job, to_i64(c.run), action.as_str(), why, now],
    )?;
    Ok(())
}

/// 湊齊判斷要的、照判斷表判。工作已經不停在這次回 `None`。
fn judge(tx: &Transaction, c: &Checkup) -> Result<Option<Plan>, StoreError> {
    let row = apply::load(tx, c.job)?;
    let job = apply::parse_state(&row)?;
    let Status::WaitingYou { step, run, .. } = job.status else {
        return Ok(None);
    };
    if run != c.run {
        return Ok(None);
    }
    let table = apply::frozen(tx, &row.fingerprint)?.table;
    let answer = match c.verdict {
        Some(Verdict::Again) => Answer::Again,
        Some(Verdict::Fixable) => Answer::Fixable,
        Some(Verdict::You) | None => Answer::You,
    };
    let seen = seen(tx, c, &row, &table, step)?;
    Ok(Some(recover::plan(&table, &job.status, answer, &seen)))
}

/// 判斷表要的那幾件事，從資料檔查。
fn seen(
    tx: &Transaction,
    c: &Checkup,
    row: &Loaded,
    table: &Table,
    step: usize,
) -> Result<Seen, StoreError> {
    let (job, run) = (c.job, to_i64(c.run));
    let tools_changed: bool = tx.query_row(
        "SELECT coalesce(hold = ?3, 0) FROM checkups WHERE job_id = ?1 AND run = ?2",
        params![job, run, TOOLS_CHANGED],
        |r| r.get(0),
    )?;
    // 一個測試都沒跑到或全部跳過：真的跑過那次的本機檢查停下了、跑的是全套（017 以前的舊列沒寫，當成全套）。
    let no_tests = match c.ran {
        None => false,
        Some(ran) => tx
            .query_row(
                "SELECT 1 FROM checks WHERE job_id = ?1 AND run = ?2 AND place = 'local' \
                 AND outcome = 'stopped' AND coalesce(full, 1) = 1 \
                 AND (total = 0 OR json_array_length(skipped) = total)",
                params![job, to_i64(ran)],
                |_| Ok(()),
            )
            .optional()?
            .is_some(),
    };
    let merge = matches!(
        table.steps.get(step).map(|s| &s.body),
        Some(Body::Program { action, .. }) if action == MERGE
    );
    let merge_pressed = merge && {
        let head: Option<String> = tx
            .query_row("SELECT head FROM prs WHERE job_id = ?1", [job], |r| {
                r.get(0)
            })
            .optional()?;
        let pressed = apply::grant::pressed_head(tx, job)?;
        head.is_some() && head == pressed
    };
    Ok(Seen {
        tools_changed,
        no_tests,
        merge_pressed,
        done_once: done_once(tx, job, step)?,
        may_go: place::may_go(row.place, row.started),
    })
}

/// 這一格自動重跑過、之後使用者本人沒按過核准、退回（含送回去修）、重試、補資料。
/// 換版會重編格子序號：換版那筆之前的不看（換版後每格最多再多一次）。
fn done_once(tx: &Transaction, job: JobId, step: usize) -> Result<bool, StoreError> {
    Ok(tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM history r WHERE r.job_id = ?1 AND r.kind = 'recovered' \
           AND json_extract(r.note, '$.step') = ?2 \
           AND r.seq > coalesce((SELECT max(seq) FROM history WHERE job_id = ?1 AND kind = 'table_switched'), 0) \
           AND NOT EXISTS (SELECT 1 FROM history y WHERE y.job_id = ?1 AND y.seq > r.seq \
             AND y.actor <> 'program' AND y.kind IN ('approved', 'rejected', 'retried', 'fact_given')))",
        params![job, to_i64(step)],
        |r| r.get(0),
    )?)
}

/// 寫查到哪（巡查的工人層寫，`worker/watch/checkup_round.rs`）。不動工作、不加版本號。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckupWrite {
    pub job: JobId,
    pub run: u64,
    pub state: State,
    pub verdict: Option<Verdict>,
    pub found: Option<String>,
    pub advice: Option<String>,
    pub why: Option<String>,
    pub now: Millis,
}

/// 寫那一列：只改還沒查完的（`todo`、`running`），回有沒有改到。記 `running` 時同一句記開始查的時間。
pub(super) fn write(conn: &mut Connection, w: &CheckupWrite) -> Result<bool, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = tx.execute(
        "UPDATE checkups SET state = ?3, verdict = ?4, found = ?5, advice = ?6, why = ?7, \
         started_at = CASE WHEN ?3 = 'running' THEN ?8 ELSE started_at END \
         WHERE job_id = ?1 AND run = ?2 AND state IN ('todo', 'running')",
        params![
            w.job,
            to_i64(w.run),
            w.state.as_str(),
            w.verdict.map(verdict_code),
            w.found,
            w.advice,
            w.why,
            w.now
        ],
    )?;
    tx.commit()?;
    Ok(changed == 1)
}
