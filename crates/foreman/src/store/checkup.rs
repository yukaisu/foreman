//! 查停下原因那一列（`checkups`，`migrations/057_checkups.sql`、`063_checkup_retry.sql`、`065_checkup_actions.sql`）：哪些停下要排、排進去、寫查到的、讀回來。
//! 派查的 AI、收答案在 `worker/watch/checkup_round.rs`；查的 AI 本身在 `worker/checkup.rs`。
//!
//! 規矩：
//! - 排進去跟停下同一筆交易（`apply.rs` 的 `write`），看那一筆有沒有 `Note::Stopped`，不看狀態：
//!   改完成條件、換版也會把同樣的停下狀態再寫一次，那不是新的停下。
//! - 寫查到的只改還沒查完的那一列（`todo`、`running`）：按了重試之後晚到的答案不存。
//! - 查完之後照答案動手（`act`）：判、送事件、記做了什麼在同一筆交易；判法是 `foreman_core::recover::plan`。
//!   送出去被拒（工作換了樣子、你正在處理）整筆丟掉、另記等你，不每輪重送；資料檔暫時出錯的留著下一輪再判。
//! - 記沒查出來一定帶是誰的原因（`To::GaveUp(Fault)`，沒帶編不過）：頁頂提醒只算查的這一套自己的。
//! - 還沒查完、查完有機會由程式自己處理的停下，先不列給使用者（`hidden_until`）：讀工作那層照它把那件放在做組、
//!   不算等你、不送通知。查完判等你、沒查出來的那一刻記在 `acted_at`（後者由 `write` 記），讀的那層拿它算
//!   「列出來那刻」（`Hidden::listed_at`），畫面照它把那件當成新的；不寫工作那列（`jobs` 每次寫入都要加版本號，
//!   加了會讓你正要按的按鈕被當成舊的）。本來就馬上列給你的沒有這一刻：查完不算新動靜，按過「有新動靜再說」的不會被叫回來。

use super::apply;
use super::{Act, Actor, Applied, JobId, Millis, StoreError, UPGRADE_TABLE};
use crate::engine::program::github::{MERGED, needs_merge_press};
use crate::worker::checkup::Verdict;
use foreman_core::decide::{Event, Note, Recover, Status, Why};
use foreman_core::place::{self, Place};
use foreman_core::recover::{self, Answer, Hold, Plan, Seen};
use foreman_core::table::{Body, MERGE, Table};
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

/// 查完之後做了什麼（`checkups.action`；資料檔的 CHECK 抄一份，`tests/store_migrations.rs` 拿這裡比）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// 程式重跑了停下那一格。
    Again,
    /// 程式帶著查到的原因退回去給 AI 改（退到哪一格照 `recover::fix_to`）。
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

/// 等你的原因代號（`checkups.action_why`）給人看的一句：巡查紀錄、`job show`、網頁失敗卡共用。
/// 讀不懂的代號照原樣印（不會有，除非資料檔被手改），沒寫的寫「沒寫原因」。
pub fn held_said(code: Option<&str>) -> String {
    match code {
        Some(REFUSED) => "程式要動手時被拒（多半是你正在處理，或工作已經換了樣子）".to_string(),
        Some(c) => recover::Hold::parse(c).map_or_else(|| c.to_string(), |h| h.said().to_string()),
        None => "沒寫原因".to_string(),
    }
}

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
    /// 開始查的時間（再派時換成那一次的）。
    pub started_at: Option<Millis>,
    /// 暫時的失敗之後，到這個時間才再派；其他時候 `None`。
    pub next_at: Option<Millis>,
    /// 派出去幾次。
    pub tries: u32,
    /// 沒查出來是誰的原因；只有 `GaveUp` 有，第 63 版之前記的是 `None`。
    pub fault: Option<Fault>,
    /// 查完之後做了什麼；還沒判是 `None`。
    pub action: Option<Action>,
    /// 等使用者的原因代號（`Hold::code`）或 `REFUSED`。
    pub action_why: Option<String>,
    /// 程式判了做什麼的時間；沒查出來的是記成沒查出來的時間（第 65 版之後、這一版之前記的沒有）。
    /// 兩種都是「這次停下列給你」的那一刻（`Hidden::listed_at`）。
    pub acted_at: Option<Millis>,
}

const COLUMNS: &str = "job_id, run, ran, state, verdict, found, advice, why, at, started_at, \
    next_at, tries, fault, action, action_why, acted_at";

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
    let action: Option<String> = r.get(13)?;
    let action = match action {
        Some(code) => {
            Some(Action::parse(&code).ok_or_else(|| bad(13, format!("做了什麼 {code} 讀不懂")))?)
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
        next_at: r.get(10)?,
        tries: u32::try_from(tries).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(11, rusqlite::types::Type::Integer, e.into())
        })?,
        fault,
        action,
        action_why: r.get(14)?,
        acted_at: r.get(15)?,
    })
}

impl Checkup {
    /// 查完、程式判成等你時，為什麼沒自己動手（`held_said`）；程式動了手、還沒判、加這一欄之前查完的是 `None`。
    pub fn held(&self) -> Option<String> {
        (self.action == Some(Action::Wait)).then(|| held_said(self.action_why.as_deref()))
    }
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
    let (action, why, how) = match plan {
        None => (Action::Moved, None, None),
        Some(Plan::Wait(hold)) => (Action::Wait, Some(hold.code().to_string()), None),
        Some(Plan::Again) => (Action::Again, None, Some(Recover::Again)),
        Some(Plan::Fix { .. }) => (Action::Fix, None, Some(Recover::Fix { note: fix_note(&c) })),
    };
    mark(&tx, now, &c, action, why.as_deref())?;
    let applied = if let Some(how) = how {
        let send = Act::new(job, Event::Recover { run, how }, Actor::Program);
        // 拿到編輯器改的期間不動（`loan.rs` 檔頭）：多半已經移到暫停、判成不在本週，這裡寫明再擋一次。
        let sent = apply::loan::not_lent(&tx, job).and_then(|()| apply::apply_in(&tx, now, &send));
        match sent {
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
/// 看卡住那邊照答案動手（`stall.rs` 的 `act`）也照這個分。
pub(super) fn passing(e: &StoreError) -> bool {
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
    let seen = seen_of(tx, c, row.place, row.started, &table, step)?;
    let plan = recover::plan(&table, &job.status, answer, &seen);
    // 停在合併那格、PR 已經合進去了（查原因那段時間有人在 GitHub 上合掉）：退回去改也進不了這個 PR。
    if matches!(plan, Plan::Fix { .. }) && is_merge(&table, step) {
        let state: Option<String> = tx
            .query_row("SELECT state FROM prs WHERE job_id = ?1", [c.job], |r| {
                r.get(0)
            })
            .optional()?;
        if state.as_deref() == Some(MERGED) {
            return Ok(Some(Plan::Wait(Hold::AlreadyMerged)));
        }
    }
    Ok(Some(plan))
}

/// 判斷表要的那幾件事，從資料檔查。查完照答案動手（`judge`）與還沒查完先不列給你（`hidden_until`）共用這一份。
fn seen_of(
    tx: &Connection,
    c: &Checkup,
    place: Place,
    started: bool,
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
    let merge_pressed = is_merge(table, step) && {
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
        may_go: place::may_go(place, started),
    })
}

/// 停在這一格、程式自動處理過（重跑或退回，看停下那格不看退到哪），之後使用者本人沒處理過這次停下：
/// - 算處理過：任何一格的退回（含〔送回去修〕：合併那格有話沒人照做時會記成合併關卡的退回）、在編輯器改完交還、
///   停在這一格時按的重試與補資料。
/// - 不算：核准與合併這類放行。停下那格不會是關卡，放行的是別格；算的話，合併那格自動退回、你按〔合併〕、又停，會一直轉。
///
/// 換版會重編格子序號，換版前的那一筆可能對到別格：只會多等你，不會多處理，所以不切。
fn done_once(tx: &Connection, job: JobId, step: usize) -> Result<bool, StoreError> {
    Ok(tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM history r WHERE r.job_id = ?1 AND r.kind = 'recovered' \
           AND json_extract(r.note, '$.step') = ?2 \
           AND NOT EXISTS (SELECT 1 FROM history y WHERE y.job_id = ?1 AND y.seq > r.seq \
             AND y.actor <> 'program' AND (y.kind IN ('rejected', 'handed_back') \
               OR (y.kind IN ('retried', 'fact_given') AND json_extract(y.note, '$.step') = ?2))))",
        params![job, to_i64(step)],
        |r| r.get(0),
    )?)
}

/// 退回去修時給 AI 的那段話（接在原本的停下原因後面，`decide` 接）。
/// 查的 AI 的建議本來是寫給使用者看的，原文照轉、寫明是誰寫的，不算使用者說的。
fn fix_note(c: &Checkup) -> String {
    let found = c.found.as_deref().unwrap_or("").trim();
    let stop = if found.is_empty() || found.ends_with(['。', '.', '！', '？']) {
        ""
    } else {
        "。"
    };
    let mut note = format!("查原因的 AI 看了這次停下。查到：{found}{stop}");
    let advice = c.advice.as_deref().unwrap_or("").trim();
    if !advice.is_empty() {
        note.push_str(&format!("它的建議（原本寫給使用者看的）：{advice}"));
    }
    note
}

fn is_merge(table: &Table, step: usize) -> bool {
    matches!(
        table.steps.get(step).map(|s| &s.body),
        Some(Body::Program { action, .. }) if action == MERGE
    )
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
/// 記沒查出來時同一句把那一刻記進 `acted_at`（列給你的那一刻，`Hidden::listed_at` 讀）；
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
         tries = tries + ?9, next_at = ?10, fault = ?11, \
         acted_at = CASE WHEN ?3 = 'gave_up' THEN ?8 ELSE acted_at END \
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

/// 現在在看的查的 AI 有幾支（兩種合起來，巡查判空位也這樣數）：給人看「排隊」用，跟 `MOST` 比。
fn running(conn: &Connection) -> Result<usize, StoreError> {
    super::stall::running_lookers(conn)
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
    /// `due_at` 是最晚幾點有結果（查完、沒查出來是 null），`held` 是程式判成等你時沒自己動手的原因（`Checkup::held`）。
    /// 查的 AI 寫的字照原樣給，網頁當純文字放。
    /// 放在這裡不放 `web/`：網頁後端只接線（`scripts/control-lines.sh` 的上限）。
    pub fn json(&self) -> serde_json::Value {
        let row = &self.row;
        serde_json::json!({
            "state": self.shown.code(),
            "verdict": row.verdict.map(verdict_code),
            "found": row.found, "advice": row.advice, "why": row.why,
            "due_at": self.due,
            "held": row.held(),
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
    match c.state {
        State::Todo => Some(todo_due(c.at)),
        State::Running => Some(c.started_at.unwrap_or(c.at).saturating_add(ms(LIMIT))),
        State::Done | State::GaveUp | State::Skipped => None,
    }
}

fn ms(d: Duration) -> Millis {
    Millis::try_from(d.as_millis()).unwrap_or(Millis::MAX)
}

/// 停在 `at` 的那一列還沒派出去時，最晚幾點有結果：排隊上限＋查的上限（`due_at` 與 `hidden_until` 共用）。
fn todo_due(at: Millis) -> Millis {
    at.saturating_add(ms(WAIT)).saturating_add(ms(LIMIT))
}

/// 這次停下「先不列給你」：藏到幾點、藏到哪一刻結束（`hidden_until` 回，放進 `You.hidden`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hidden {
    /// 最晚藏到這個時間（查原因那列的「最晚幾點有結果」）。
    pub until: Millis,
    /// 查完判等你、沒查出來的那一刻（`Checkup::acted_at`）；還沒結果是 `None`。
    pub ended: Option<Millis>,
}

impl Hidden {
    /// 現在還在藏：還沒結果、也還沒過最晚。
    pub fn checking(&self, now: Millis) -> bool {
        self.ended.is_none() && now < self.until
    }

    /// 這次停下列出來的那一刻（畫面判「新的」要看）；還在藏是 `None`。結果晚於最晚的，算最晚那刻：
    /// 那時讀的那層已經列出來過，看過之後再收成沒查出來不會又亮一次。
    pub fn listed_at(&self, now: Millis) -> Option<Millis> {
        (!self.checking(now)).then(|| self.ended.map_or(self.until, |e| e.min(self.until)))
    }
}

/// 這次停下要不要先不列給使用者；不藏回 `None`。只看資料不看時間：跟現在比由呼叫的那層做
/// （`Hidden::checking`），`job list` 與網頁才不會一個說藏一個說不藏。三件都成立才藏：
/// 1. 這次停下有查原因那一列（`at_stop`：停在沒過或沒做完、不是只差按〔合併〕、沒略過）；
/// 2. 那一列還沒有結果（還沒派出去、在查、查完程式還沒照答案判），或結果是「列給你」（判等你、沒查出來；
///    這兩種照樣回，讓讀的那層算列出來那刻）；程式動了手、判的時候工作已經不停在這次的不藏；
/// 3. 查的 AI 不管回哪一種，有一種會讓程式自己動手（`recover::may_act`）：三種都等你的，藏了只是晚幾分鐘知道。
///
/// 讀壞一律當不藏：寧可多吵一次，也不能因此讓那件工作讀不出來、或把該找你的藏起來。
pub(super) fn hidden_until(
    conn: &Connection,
    job: JobId,
    status: &Status,
    table: &Table,
    place: Place,
    started: bool,
) -> Option<Hidden> {
    hidden(conn, job, status, table, place, started)
        .ok()
        .flatten()
}

fn hidden(
    conn: &Connection,
    job: JobId,
    status: &Status,
    table: &Table,
    place: Place,
    started: bool,
) -> Result<Option<Hidden>, StoreError> {
    let Status::WaitingYou { step, .. } = status else {
        return Ok(None);
    };
    let pr: Option<String> = conn
        .query_row("SELECT state FROM prs WHERE job_id = ?1", [job], |r| {
            r.get(0)
        })
        .optional()?;
    let Some(at) = at_stop(conn, job, status, Some(table), pr.as_deref())? else {
        return Ok(None);
    };
    let c = &at.row;
    let ended = match (c.state, c.action) {
        (State::Todo | State::Running, _) | (State::Done, None) => None,
        // 第 65 版之後、這一版之前放手的沒記時間：當成最晚那刻列出來。
        (State::Done, Some(Action::Wait)) | (State::GaveUp, _) => {
            Some(c.acted_at.unwrap_or(Millis::MAX))
        }
        (State::Done, Some(Action::Again | Action::Fix | Action::Moved | Action::Before))
        | (State::Skipped, _) => return Ok(None),
    };
    let seen = seen_of(conn, c, place, started, table, *step)?;
    let until = hide_due(c);
    Ok(recover::may_act(table, status, &seen).then_some(Hidden { until, ended }))
}

/// 藏到幾點：還沒派出去（含等著再派）是 `due_at` 那個上限；派出去過的是最後一次開始查後查的上限
/// （查完、程式還沒判也一樣：正常同一輪就判掉，寫不進資料檔時下一輪再判）。
fn hide_due(c: &Checkup) -> Millis {
    match (c.state, c.started_at) {
        (State::Todo, _) | (_, None) => todo_due(c.at),
        (_, Some(s)) => s.saturating_add(ms(LIMIT)),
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
