//! 查停下原因那一列（`checkups`，`migrations/057_checkups.sql`、`063_checkup_retry.sql`）：哪些停下要排、排進去、寫查到的、讀回來。
//! 派查的 AI、收答案在 `worker/watch/checkup_round.rs`；查的 AI 本身在 `worker/checkup.rs`。
//!
//! 規矩：
//! - 排進去跟停下同一筆交易（`apply.rs` 的 `write`），看那一筆有沒有 `Note::Stopped`，不看狀態：
//!   改完成條件、換版也會把同樣的停下狀態再寫一次，那不是新的停下。
//! - 寫查到的只改還沒查完的那一列（`todo`、`running`）：按了重試之後晚到的答案不存。
//! - 記沒查出來一定帶是誰的原因（`To::GaveUp(Fault)`，沒帶編不過）：頁頂提醒只算查的這一套自己的。

use super::{JobId, Millis, StoreError, UPGRADE_TABLE};
use crate::engine::program::github::needs_merge_press;
use crate::worker::checkup::Verdict;
use foreman_core::decide::{Note, Status, Why};
use foreman_core::table::Table;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use std::time::Duration;

/// 查超過多久就收掉、算沒查出來。查的 AI 考試時每題約 20 秒，20 分鐘是它卡住了。
/// 什麼時候放寬：巡查紀錄常看到「查超過 20 分鐘」而它寫過的發現看得出還在往下查，才拉長。
pub const LIMIT: Duration = Duration::from_secs(20 * 60);
/// 停下多久還沒查成就放手（還沒派出去、或暫時的失敗一直沒好）：多半是額度或帳號停著、一直連不上，再等下去查到的也過時了。
/// 放手的多半是額度或帳號停著、恢復時已經過了很久，才考慮拉長；拉長前先看停著的那段時間有沒有人已經自己處理掉。
pub const WAIT: Duration = Duration::from_secs(30 * 60);
/// 兩種查的 AI（查停下原因、看 AI 有沒有卡住）合起來同時最多幾支在看（巡查起工人前判空位，`worker/watch.rs` 的 `lookers_full`）。
/// 它們只讀檔、不編譯，但跟寫程式的 AI 用同一份額度、同一台電腦，多了會跟它們搶。
/// 一次停下或卡住好幾件、常有人等滿 30 分鐘才放手，而額度與電腦看得出還有剩，才加到 3。
pub const MOST: usize = 2;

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

/// 沒查出來是誰的原因（`checkups.fault`；資料檔的 CHECK 抄一份，`tests/store_migrations.rs` 拿這裡比）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// 查的這一套自己：查的 AI 起來了卻沒交出能用的答案（含 Claude Code 起不來、沒登入、逾時、答非所問、
    /// 它說沒查出來），或整理紀錄給它看那步出錯。連續 3 次會在網頁頂端提醒（`store/snap.rs` 的 `checkups_failing`）。
    Own,
    /// 外面的原因：排不上、斷線或撞額度到停下滿 30 分鐘、找不到要查的那次、工人沒交結果就被砍掉。提醒不算。
    Outside,
}

impl Fault {
    pub const ALL: [Fault; 2] = [Fault::Own, Fault::Outside];

    pub fn code(self) -> &'static str {
        match self {
            Fault::Own => "own",
            Fault::Outside => "outside",
        }
    }

    fn parse(s: &str) -> Option<Fault> {
        Fault::ALL.into_iter().find(|f| f.code() == s)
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
    /// 開始查的時間（再派時換成那一次的）。
    pub started_at: Option<Millis>,
    /// 暫時的失敗之後，到這個時間才再派；其他時候 `None`。
    pub next_at: Option<Millis>,
    /// 派出去幾次。
    pub tries: u32,
    /// 沒查出來是誰的原因；只有 `GaveUp` 有，第 63 版之前記的是 `None`。
    pub fault: Option<Fault>,
}

const COLUMNS: &str =
    "job_id, run, ran, state, verdict, found, advice, why, at, started_at, next_at, tries, fault";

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
    let fault: Option<String> = r.get(12)?;
    let fault = match fault {
        Some(code) => {
            Some(Fault::parse(&code).ok_or_else(|| bad(12, format!("原因 {code} 讀不懂")))?)
        }
        None => None,
    };
    let tries: i64 = r.get(11)?;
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
        next_at: r.get(10)?,
        tries: u32::try_from(tries).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(11, rusqlite::types::Type::Integer, e.into())
        })?,
        fault,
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

/// 這次把那一列寫成什麼。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    /// 派出去了：派了幾次加一、開始查的時間換成這次（查太久從這次算）。
    Sent,
    /// 重開前起的工人還活著、派工單是這一次的：當成在查，派了幾次不加。
    Adopted,
    /// 暫時的失敗（連不上、撞額度、起工人回錯）：改回等著，到 `next_at` 才再派。
    Later {
        next_at: Millis,
    },
    Done,
    /// 沒查出來，一定帶是誰的原因。
    GaveUp(Fault),
    Skipped,
}

impl To {
    pub fn state(self) -> State {
        match self {
            To::Sent | To::Adopted => State::Running,
            To::Later { .. } => State::Todo,
            To::Done => State::Done,
            To::GaveUp(_) => State::GaveUp,
            To::Skipped => State::Skipped,
        }
    }
}

/// 寫查到哪（巡查的工人層寫，`worker/watch/checkup_round.rs`）。不動工作、不加版本號。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckupWrite {
    pub job: JobId,
    pub run: u64,
    pub to: To,
    pub verdict: Option<Verdict>,
    pub found: Option<String>,
    pub advice: Option<String>,
    pub why: Option<String>,
    pub now: Millis,
}

/// 寫那一列：只改還沒查完的（`todo`、`running`），回有沒有改到。記 `running` 時同一句記開始查的時間；
/// 派出去那次派了幾次加一；`next_at` 只有 `Later` 有值，其他寫法都清掉；`fault` 只有 `GaveUp` 有值。
pub(super) fn write(conn: &mut Connection, w: &CheckupWrite) -> Result<bool, StoreError> {
    let (next_at, fault) = match w.to {
        To::Later { next_at } => (Some(next_at), None),
        To::GaveUp(f) => (None, Some(f.code())),
        To::Sent | To::Adopted | To::Done | To::Skipped => (None, None),
    };
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = tx.execute(
        "UPDATE checkups SET state = ?3, verdict = ?4, found = ?5, advice = ?6, why = ?7, \
         started_at = CASE WHEN ?3 = 'running' THEN ?8 ELSE started_at END, \
         tries = tries + ?9, next_at = ?10, fault = ?11 \
         WHERE job_id = ?1 AND run = ?2 AND state IN ('todo', 'running')",
        params![
            w.job,
            to_i64(w.run),
            w.to.state().as_str(),
            w.verdict.map(verdict_code),
            w.found,
            w.advice,
            w.why,
            w.now,
            i64::from(w.to == To::Sent),
            next_at,
            fault
        ],
    )?;
    tx.commit()?;
    Ok(changed == 1)
}

/// 現在在查（`running`）的有幾件：給人看「排隊」用，跟巡查的 `most` 比。
fn running(conn: &Connection) -> Result<usize, StoreError> {
    let sql = "SELECT count(*) FROM checkups WHERE state = 'running'";
    let n: i64 = conn.query_row(sql, [], |r| r.get(0))?;
    Ok(usize::try_from(n).unwrap_or(usize::MAX))
}

/// 給人看的五種（`job show` 與網頁失敗卡）；代號是網頁格式說明 `failed.checkup.state` 的正本。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// 停下了，還沒派出去、或上一次暫時的失敗正等著再派（等額度、等別的工人收掉、整理紀錄中都算）。
    Waiting,
    /// 還沒派出去，而且在查的已經滿了。
    Queued,
    Checking,
    Found,
    NotFound,
}

impl Shown {
    pub const ALL: [Shown; 5] = [
        Shown::Waiting,
        Shown::Queued,
        Shown::Checking,
        Shown::Found,
        Shown::NotFound,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Shown::Waiting => "waiting",
            Shown::Queued => "queued",
            Shown::Checking => "checking",
            Shown::Found => "found",
            Shown::NotFound => "not_found",
        }
    }
}

/// 這次停下的那一列，與給人看的樣子。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtStop {
    pub row: Checkup,
    pub shown: Shown,
    /// 最晚幾點有結果；查完、沒查出來是 `None`。
    pub due: Option<Millis>,
}

impl AtStop {
    /// 網頁失敗卡的 `detail.checkup`（格式說明 `failed.checkup`）：`state` 是給人看的五種，`verdict` 只有查完才有，
    /// `due_at` 是最晚幾點有結果（查完、沒查出來是 null）。查的 AI 寫的字照原樣給，網頁當純文字放。
    /// 放在這裡不放 `web/`：網頁後端只接線（`scripts/control-lines.sh` 的上限）。
    pub fn json(&self) -> serde_json::Value {
        let row = &self.row;
        serde_json::json!({
            "state": self.shown.code(),
            "verdict": row.verdict.map(verdict_code),
            "found": row.found, "advice": row.advice, "why": row.why,
            "due_at": self.due,
        })
    }
}

/// `running` 是現在在查的件數。略過的不給人看（回 `None`）。不帶萬用分支：狀態多一種就編不過，得想它給人看是哪種。
pub fn shown(c: &Checkup, running: usize) -> Option<Shown> {
    Some(match c.state {
        State::Todo if running >= MOST => Shown::Queued,
        State::Todo => Shown::Waiting,
        State::Running => Shown::Checking,
        State::Done => Shown::Found,
        State::GaveUp => Shown::NotFound,
        State::Skipped => return None,
    })
}

/// 最晚幾點有結果：等著查（還沒派出去、或等著再派）是停下後排隊上限＋查的上限（停下滿排隊上限就不再派，所以再派那次也在這之內），在查是開始查後查的上限；查完、沒查出來、略過是 `None`。
/// 過了這時間巡查會記成沒查出來，所以還沒結果是控制程式沒在跑，或不是用 `foreman run --ai claude` 開的（只有那樣巡查才派人查）。
pub fn due_at(c: &Checkup) -> Option<Millis> {
    let ms = |d: Duration| Millis::try_from(d.as_millis()).unwrap_or(Millis::MAX);
    match c.state {
        State::Todo => Some(c.at.saturating_add(ms(WAIT)).saturating_add(ms(LIMIT))),
        State::Running => Some(c.started_at.unwrap_or(c.at).saturating_add(ms(LIMIT))),
        State::Done | State::GaveUp | State::Skipped => None,
    }
}

/// 工作現在停著的這一次的那一列（`job show` 與網頁失敗卡都走這裡，「只印這次停下」只寫這一處）。
/// 停在沒過或沒做完的（`Why::Failed`、`Why::Broken`）才讀；只差按〔合併〕（同網頁那顆〔合併〕的判法，
/// 不等巡查標略過）、沒有那一列、略過的都回 `None`。`pr` 是 PR 的狀態。
pub(super) fn at_stop(
    conn: &Connection,
    job: JobId,
    status: &Status,
    table: Option<&Table>,
    pr: Option<&str>,
) -> Result<Option<AtStop>, StoreError> {
    let Status::WaitingYou {
        run,
        why: Why::Failed { .. } | Why::Broken { .. },
        ..
    } = status
    else {
        return Ok(None);
    };
    if needs_merge_press(status, table, pr) {
        return Ok(None);
    }
    let Some(row) = one(conn, job, *run)? else {
        return Ok(None);
    };
    let Some(shown) = shown(&row, running(conn)?) else {
        return Ok(None);
    };
    let due = due_at(&row);
    Ok(Some(AtStop { row, shown, due }))
}
