//! 看 AI 有沒有卡住那一列（`stall_checks`，`migrations/068_stall_checks.sql`、`076_stall_detail.sql`、`077_stall_act.sql`）：排進去、寫看到哪、讀回來。
//! 排進去、派查的 AI、收答案在 `worker/watch/stall_round.rs`；什麼時候響、查的 AI 本身在 `worker/stall.rs`。
//!
//! 規矩：
//! - 排進去只在那一列還沒有時寫（同一段安靜每秒都會再響，不重寫）；寫入那一刻這次執行已經真的看完
//!   `LOOKS_MAX` 次就直接記 `capped`，不派。起不來、沒看成、不用看了都不算「看完」。
//! - 寫看到哪只改還沒看完的那一列（`todo`、`running`）：那次執行結束後晚到的答案不存。
//! - 看完之後照答案動手（`act`，`migrations/077_stall_act.sql`）：重讀那一列與工作、判、照一般寫入的路送事件、
//!   記做了什麼，同一筆交易。送出去被拒（工作換了樣子）整筆丟掉、另記 `moved`，不重送；資料檔暫時出錯的留著下一輪再判。

use super::{Act, Actor, Applied, JobId, Millis, StoreError};
use super::{apply, checkup};
use crate::worker::checkup::when;
use crate::worker::stall::{LOOKS_MAX, Look, UNSEEN_MAX, look_code, look_word};
use foreman_core::decide::{Event, Status};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};

/// 看到哪（`stall_checks.state`；資料檔的 CHECK 抄一份，`tests/store_migrations.rs` 拿這裡比）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// 響了，等巡查派。
    Todo,
    /// 查的 AI 在看。
    Running,
    Done,
    /// 沒看成，`why` 寫原因。
    GaveUp,
    /// 不用看了：那次執行已經結束，或派之前又有新動作。
    Skipped,
    /// 同一次執行已經看完 `LOOKS_MAX` 次，不再派。
    Capped,
}

impl State {
    pub const ALL: [State; 6] = [
        State::Todo,
        State::Running,
        State::Done,
        State::GaveUp,
        State::Skipped,
        State::Capped,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            State::Todo => "todo",
            State::Running => "running",
            State::Done => "done",
            State::GaveUp => "gave_up",
            State::Skipped => "skipped",
            State::Capped => "capped",
        }
    }

    pub fn parse(s: &str) -> Option<State> {
        State::ALL.into_iter().find(|t| t.as_str() == s)
    }
}

/// 為什麼響（`stall_checks.ring`；資料檔的 CHECK 抄一份）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ring {
    /// 滿 15 分鐘沒有新動作。
    Quiet,
    /// 一格每做滿 `stall::LONG_MIN` 分鐘；第幾回是做滿了幾個 `LONG_MIN`（不是時刻）。
    Long,
    /// 同一個動作得到同樣結果出現滿 `stall::REPEAT_MIN` 次；第幾回是那一種第一次回來的時刻。
    Repeat,
}

impl Ring {
    pub const ALL: [Ring; 3] = [Ring::Quiet, Ring::Long, Ring::Repeat];

    pub fn as_str(self) -> &'static str {
        match self {
            Ring::Quiet => "quiet",
            Ring::Long => "long",
            Ring::Repeat => "repeat",
        }
    }

    pub fn parse(s: &str) -> Option<Ring> {
        Ring::ALL.into_iter().find(|r| r.as_str() == s)
    }

    /// 給人看、也帶給查的 AI 的一句白話。
    pub fn words(self) -> &'static str {
        match self {
            Ring::Quiet => "15 分鐘內沒有新動作",
            Ring::Long => "此步驟執行時間過長",
            Ring::Repeat => "重複執行相同動作並得到相同結果",
        }
    }
}

fn look_of(code: &str) -> Option<Look> {
    (Look::ALL.into_iter())
        .map(|(l, _)| l)
        .find(|l| look_code(*l) == code)
}

/// 哪一列：（工作, 執行, 訊號, 第幾回）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub job: JobId,
    pub run: u64,
    pub ring: Ring,
    pub mark: Millis,
}

/// 看 AI 有沒有卡住那一列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StallCheck {
    pub key: Key,
    pub state: State,
    pub look: Option<Look>,
    pub found: Option<String>,
    pub advice: Option<String>,
    pub why: Option<String>,
    /// 響的時間。
    pub at: Millis,
    /// 開始看的時間。
    pub started_at: Option<Millis>,
    /// 走到最後（看完、沒看成、不用看了、滿 3 次）的時間。
    pub ended_at: Option<Millis>,
    /// 看完之後做了什麼；還沒判是 `None`。
    pub action: Option<Action>,
    /// 沒看成是額度的事（排不到、看的 AI 自己撞額度），不是那件工作的事。
    pub no_fault: bool,
    /// 為什麼響的細節（第 76 版起）：`Repeat` 與 `Long` 那種寫一行白話，派查的 AI 時原樣帶給它；`Quiet` 是空的。
    pub detail: Option<String>,
}

const COLUMNS: &str = "job_id, run, ring, mark, state, look, found, advice, why, at, started_at, ended_at, \
                       action, no_fault, detail";

fn to_i64(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn row(r: &Row) -> rusqlite::Result<StallCheck> {
    let bad = |i: usize, what: String| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, what.into())
    };
    let run: i64 = r.get(1)?;
    let run = u64::try_from(run).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Integer, e.into())
    })?;
    let ring: String = r.get(2)?;
    let ring = Ring::parse(&ring).ok_or_else(|| bad(2, format!("訊號 {ring} 無法解析")))?;
    let state: String = r.get(4)?;
    let state = State::parse(&state).ok_or_else(|| bad(4, format!("檢視狀態 {state} 無法解析")))?;
    let look: Option<String> = r.get(5)?;
    let look = match look {
        Some(code) => Some(look_of(&code).ok_or_else(|| bad(5, format!("判斷 {code} 無法解析")))?),
        None => None,
    };
    let action: Option<String> = r.get(12)?;
    let action = match action {
        Some(code) => {
            Some(Action::parse(&code).ok_or_else(|| bad(12, format!("執行動作 {code} 無法解析")))?)
        }
        None => None,
    };
    Ok(StallCheck {
        key: Key {
            job: r.get(0)?,
            run,
            ring,
            mark: r.get(3)?,
        },
        state,
        look,
        found: r.get(6)?,
        advice: r.get(7)?,
        why: r.get(8)?,
        at: r.get(9)?,
        started_at: r.get(10)?,
        ended_at: r.get(11)?,
        action,
        no_fault: r.get::<_, i64>(13)? == 1,
        detail: r.get(14)?,
    })
}

/// 一次執行所有的列，照響的先後。
pub(super) fn of_run(
    conn: &Connection,
    job: JobId,
    run: u64,
) -> Result<Vec<StallCheck>, StoreError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM stall_checks WHERE job_id = ?1 AND run = ?2 ORDER BY at, ring, mark"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(params![job, to_i64(run)], row)?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// 還沒看完的（`todo`、`running`），照響的先後。
pub(super) fn open(conn: &Connection) -> Result<Vec<StallCheck>, StoreError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM stall_checks WHERE state IN ('todo', 'running') \
         ORDER BY at, job_id, run, ring, mark"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], row)?.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// 兩種查的 AI（查停下原因、看有沒有卡住）現在記著在看的合計幾支。
pub(super) fn running_lookers(conn: &Connection) -> Result<usize, StoreError> {
    let n: i64 = conn.query_row(
        "SELECT (SELECT count(*) FROM checkups WHERE state = 'running') \
         + (SELECT count(*) FROM stall_checks WHERE state = 'running')",
        [],
        |r| r.get(0),
    )?;
    Ok(usize::try_from(n).unwrap_or(usize::MAX))
}

/// 寫看 AI 有沒有卡住那一列（巡查的工人層寫）。不動工作、不加版本號。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StallWrite {
    /// 響了：還沒有這一列才寫。`detail` 是為什麼響的細節（`Repeat`、`Long` 那種有）。
    Queue {
        key: Key,
        now: Millis,
        detail: Option<String>,
    },
    /// 改看到哪：只改還沒看完的。記 `running` 時同一句記開始看的時間，走到最後記結束的時間。
    /// `no_fault`：沒看成是額度的事（排不到、看的 AI 自己撞額度），照答案動手時不停下（`act`）。
    Set {
        key: Key,
        state: State,
        look: Option<Look>,
        found: Option<String>,
        advice: Option<String>,
        why: Option<String>,
        no_fault: bool,
        now: Millis,
    },
}

/// 寫那一列，回有沒有真的多一列或換狀態（呼叫的一方只在這時發通知）。
pub(super) fn write(conn: &mut Connection, w: &StallWrite) -> Result<bool, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = match w {
        StallWrite::Queue { key, now, detail } => {
            // 只數真的看完的：起不來、沒看成、不用看了都不算。拿掉 tests/stall_flow.rs 滿 3 次那支紅。
            let looked: i64 = tx.query_row(
                "SELECT count(*) FROM stall_checks WHERE job_id = ?1 AND run = ?2 AND state = 'done'",
                params![key.job, to_i64(key.run)],
                |r| r.get(0),
            )?;
            let capped = usize::try_from(looked).unwrap_or(usize::MAX) >= LOOKS_MAX;
            let (state, why, ended) = if capped {
                let why = format!("這次執行已經看完 {LOOKS_MAX} 次");
                (State::Capped, Some(why), Some(*now))
            } else {
                (State::Todo, None, None)
            };
            tx.execute(
                "INSERT INTO stall_checks (job_id, run, ring, mark, state, why, at, ended_at, detail) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT DO NOTHING",
                params![
                    key.job,
                    to_i64(key.run),
                    key.ring.as_str(),
                    key.mark,
                    state.as_str(),
                    why,
                    now,
                    ended,
                    detail
                ],
            )?
        }
        StallWrite::Set {
            key,
            state,
            look,
            found,
            advice,
            why,
            no_fault,
            now,
        } => tx.execute(
            "UPDATE stall_checks SET state = ?5, look = ?6, found = ?7, advice = ?8, why = ?9, no_fault = ?11, \
             started_at = CASE WHEN ?5 = 'running' THEN ?10 ELSE started_at END, \
             ended_at = CASE WHEN ?5 IN ('todo', 'running') THEN NULL ELSE ?10 END \
             WHERE job_id = ?1 AND run = ?2 AND ring = ?3 AND mark = ?4 \
             AND state IN ('todo', 'running') AND state != ?5",
            params![
                key.job,
                to_i64(key.run),
                key.ring.as_str(),
                key.mark,
                state.as_str(),
                look.map(look_code),
                found,
                advice,
                why,
                now,
                i64::from(*no_fault)
            ],
        )?,
    };
    tx.commit()?;
    Ok(changed == 1)
}

/// 看完之後做了什麼（`stall_checks.action`；資料檔的 CHECK 抄一份，`tests/store_migrations.rs` 拿這裡比）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// 叫停那支 AI、同一格換一次執行重做。
    Again,
    /// 停下等使用者。
    Stop,
    /// 判沒卡住，不打斷。
    None,
    /// 看的這段時間那支 AI 又有新動作，不打斷。
    Resumed,
    /// 看的 AI 沒派出去或自己撞到額度，不打斷。
    Unseen,
    /// 判的時候工作已經不在那次執行。
    Moved,
    /// 加這一欄之前就看完的，不補動手。
    Before,
}

impl Action {
    pub const ALL: [Action; 7] = [
        Action::Again,
        Action::Stop,
        Action::None,
        Action::Resumed,
        Action::Unseen,
        Action::Moved,
        Action::Before,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Action::Again => "again",
            Action::Stop => "stop",
            Action::None => "none",
            Action::Resumed => "resumed",
            Action::Unseen => "unseen",
            Action::Moved => "moved",
            Action::Before => "before",
        }
    }

    pub fn parse(s: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.as_str() == s)
    }

    /// 巡查紀錄那行寫的。
    pub fn said(self) -> &'static str {
        match self {
            Action::Again => "停掉重做",
            Action::Stop => "停下等你",
            Action::None | Action::Resumed | Action::Unseen => "不打斷",
            Action::Moved => "工作已經往下走，不動手",
            Action::Before => "上線前看完的，不動手",
        }
    }
}

/// 看完（看完、沒看成、滿 3 次）還沒判做什麼的，照響的先後。
pub(super) fn unacted(conn: &Connection) -> Result<Vec<StallCheck>, StoreError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM stall_checks WHERE state IN ('done', 'gave_up', 'capped') \
         AND action IS NULL ORDER BY at, job_id, run, ring, mark"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], row)?.collect::<Result<_, _>>()?;
    Ok(rows)
}

fn one(conn: &Connection, k: &Key) -> Result<Option<StallCheck>, StoreError> {
    let sql = format!(
        "SELECT {COLUMNS} FROM stall_checks WHERE job_id = ?1 AND run = ?2 AND ring = ?3 AND mark = ?4"
    );
    Ok(conn
        .query_row(
            &sql,
            params![k.job, to_i64(k.run), k.ring.as_str(), k.mark],
            row,
        )
        .optional()?)
}

/// 照答案判了什麼（`act` 回的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Acted {
    /// 那一列已經判過、或不是看完的（別人判過了）：什麼都沒寫。
    Already,
    /// 工作還在那次執行，但做事那支的工人這一輪不在：什麼都沒寫，等「工人不見就重派」換了執行再判。
    Later,
    Did {
        action: Action,
        /// 送出去被拒時拒絕的原文（巡查紀錄寫）。
        refused: Option<String>,
        /// 送了事件時寫入後的樣子（裝箱：另外兩種不帶東西，不讓每個回傳都撐到它那麼大）。
        applied: Option<Box<Applied>>,
    },
}

/// 送什麼事件、記成哪一種。
enum Plan {
    Nothing(Action),
    Stalled(String),
    Broken(String),
}

/// 看完的那一列照答案動手：重讀那一列與工作、確認工作還在那次執行、做事那支還在、看的時候它沒再動，照判斷送
/// `Stalled`（卡住了）或 `Broken`（停下等你），同一筆寫回做了什麼；停下時把同一筆排出來的查停下原因那列記不用查。
/// `doer_alive`：做事那支的工人這一輪在不在（巡查看系統的名單）。
/// 寫入那一下被拒的整筆丟掉、另開一筆記 `moved`；資料檔、讀寫檔出錯照原樣回，那一列留著下一輪再判。
pub(super) fn act(
    conn: &mut Connection,
    now: Millis,
    key: &Key,
    doer_alive: bool,
) -> Result<Acted, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(c) = one(&tx, key)?.filter(|c| {
        c.action.is_none() && matches!(c.state, State::Done | State::GaveUp | State::Capped)
    }) else {
        return Ok(Acted::Already);
    };
    let plan = match judge(&tx, &c, doer_alive) {
        Ok(Some(p)) => p,
        Ok(None) => return Ok(Acted::Later),
        Err(e) if checkup::passing(&e) => return Err(e),
        Err(e) => {
            drop(tx);
            return moved(conn, now, &c, &e);
        }
    };
    let event = match plan {
        Plan::Nothing(action) => {
            mark(&tx, now, key, action)?;
            tx.commit()?;
            return Ok(Acted::Did {
                action,
                refused: None,
                applied: None,
            });
        }
        Plan::Stalled(found) => Event::Stalled {
            run: key.run,
            found,
        },
        Plan::Broken(reason) => Event::Broken {
            run: key.run,
            reason,
        },
    };
    let send = Act::new(key.job, event, Actor::Program);
    let sent = apply::loan::not_lent(&tx, key.job).and_then(|()| apply::apply_in(&tx, now, &send));
    let applied = match sent {
        Ok(a) => a,
        Err(e) if checkup::passing(&e) => return Err(e),
        Err(e) => {
            drop(tx);
            return moved(conn, now, &c, &e);
        }
    };
    let action = match applied.job.status {
        Status::WaitingYou { run, .. } => {
            skip_checkup(&tx, key.job, run)?;
            Action::Stop
        }
        _ => Action::Again,
    };
    mark(&tx, now, key, action)?;
    tx.commit()?;
    Ok(Acted::Did {
        action,
        refused: None,
        applied: Some(Box::new(applied)),
    })
}

/// 判送什麼。工作不在那次執行回 `Nothing(Moved)`；做事那支的工人不在回 `None`（下一輪再判）。
fn judge(tx: &Transaction, c: &StallCheck, doer_alive: bool) -> Result<Option<Plan>, StoreError> {
    let k = c.key;
    let job = apply::parse_state(&apply::load(tx, k.job)?)?;
    if !matches!(job.status, Status::Running { run, .. } if run == k.run) {
        return Ok(Some(Plan::Nothing(Action::Moved)));
    }
    if !doer_alive {
        return Ok(None);
    }
    // 看的這段時間又動了：判斷時它還安靜，現在已經不是那個狀況。重複同一動作那種響的時候它本來就一直在動，
    // 照這樣判每一列都會被當成又動了、永遠不重做，所以不判（tests/stall_act_flow.rs 的
    // a_repeat_ring_acts_even_while_it_keeps_moving 守著）。做滿幾分鐘那種要抓的正是一直在動卻沒往前走的，
    // 一樣不判（tests/stall_act_flow.rs 一直有輸出做滿 90 分鐘判卡住那支守著）。
    match k.ring {
        Ring::Quiet => {
            let last: Option<Millis> = tx.query_row(
                "SELECT last_output_at FROM runs WHERE job_id = ?1 AND run = ?2",
                params![k.job, to_i64(k.run)],
                |r| r.get(0),
            )?;
            if last.is_some_and(|l| l > k.mark) {
                return Ok(Some(Plan::Nothing(Action::Resumed)));
            }
        }
        Ring::Long | Ring::Repeat => {}
    }
    let plan = match (c.state, c.look) {
        (State::Done, Some(Look::Stuck)) => Plan::Stalled(looked_said(c)),
        (State::Done, Some(Look::Fine)) => Plan::Nothing(Action::None),
        (State::Done, Some(Look::Unsure) | None) => Plan::Broken(stop_reason(c, &[])),
        (State::GaveUp, _) if c.no_fault && unseen_in_a_row(tx, c)? => {
            Plan::Broken(unseen_reason(c))
        }
        (State::GaveUp, _) if c.no_fault => Plan::Nothing(Action::Unseen),
        (State::GaveUp, _) => Plan::Broken(stop_reason(c, &[])),
        (State::Capped, _) => Plan::Broken(stop_reason(c, &of_run(tx, k.job, k.run)?)),
        (State::Todo | State::Running | State::Skipped, _) => {
            return Ok(Some(Plan::Nothing(Action::Moved)));
        }
    };
    Ok(Some(plan))
}

/// 寫入那一下被拒、或判不成（工作換了樣子、讀不回來）：另開一筆只記 `moved`，不重送。
fn moved(
    conn: &mut Connection,
    now: Millis,
    c: &StallCheck,
    e: &StoreError,
) -> Result<Acted, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    mark(&tx, now, &c.key, Action::Moved)?;
    tx.commit()?;
    Ok(Acted::Did {
        action: Action::Moved,
        refused: Some(e.to_string()),
        applied: None,
    })
}

fn mark(tx: &Transaction, now: Millis, k: &Key, action: Action) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE stall_checks SET action = ?5, acted_at = ?6 \
         WHERE job_id = ?1 AND run = ?2 AND ring = ?3 AND mark = ?4 AND action IS NULL",
        params![
            k.job,
            to_i64(k.run),
            k.ring.as_str(),
            k.mark,
            action.as_str(),
            now
        ],
    )?;
    Ok(())
}

/// 這次停下已經由看卡住的 AI 看過：同一筆排出來的查停下原因那列（停下那次的編號）記不用查，
/// 也就不會被「查到碰巧就自己重跑」接走。
fn skip_checkup(tx: &Transaction, job: JobId, run: u64) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE checkups SET state = 'skipped', why = '看卡住的 AI 已經看過，停下等你' \
         WHERE job_id = ?1 AND run = ?2 AND state = 'todo'",
        params![job, to_i64(run)],
    )?;
    Ok(())
}

/// 接在句子後面：空的不接，沒有句號補一個。
fn sentence(text: Option<&str>) -> String {
    let t = text.unwrap_or("").trim();
    if t.is_empty() || t.ends_with(['。', '.', '！', '？', '!', '?']) {
        t.to_string()
    } else {
        format!("{t}。")
    }
}

/// 看的 AI 查到的與建議，一段；兩樣都沒寫是空的。
fn looked_said(c: &StallCheck) -> String {
    let found = sentence(c.found.as_deref());
    let advice = sentence(c.advice.as_deref());
    if found.is_empty() && advice.is_empty() {
        return String::new();
    }
    let advice = if advice.is_empty() {
        String::new()
    } else {
        format!("建議：{advice}")
    };
    format!("另一個 AI 看過：{found}{advice}")
}

/// 同一次執行做滿幾分鐘那種，到這一列為止最近 `UNSEEN_MAX` 回都沒派出去（`no_fault` 的沒看成）：派不出去等於看不出來，
/// 不停的話擋多久，卡住的 AI 就跑多久。安靜、重複那兩種響的時刻不固定，沒有「連續幾回」，沒派出去照舊不打斷。
/// 拿掉它 tests/stall_act_flow.rs 連續 3 回沒派出去那支紅。
fn unseen_in_a_row(tx: &Transaction, c: &StallCheck) -> Result<bool, StoreError> {
    match c.key.ring {
        Ring::Long => {}
        Ring::Quiet | Ring::Repeat => return Ok(false),
    }
    let rows = of_run(tx, c.key.job, c.key.run)?;
    let mut longs: Vec<&StallCheck> = (rows.iter())
        .filter(|r| r.key.ring == Ring::Long && r.key.mark <= c.key.mark)
        .collect();
    longs.sort_by_key(|r| r.key.mark);
    let last = &longs[longs.len().saturating_sub(UNSEEN_MAX)..];
    Ok(last.len() == UNSEEN_MAX && (last.iter()).all(|r| r.state == State::GaveUp && r.no_fault))
}

/// 連續幾回沒派出去、停下等你的原因。
fn unseen_reason(c: &StallCheck) -> String {
    // 原因自己帶句號時拿掉，不印成「…了。）」。
    let why = c
        .why
        .as_deref()
        .unwrap_or("沒寫原因")
        .trim_end_matches('。');
    format!(
        "另一個 AI 連續 {UNSEEN_MAX} 回都沒能去看它有沒有卡住（最近一回：{}，{why}），看不出它有沒有卡住，先停下等你。",
        ring_said(c)
    )
}

/// 為什麼叫它去看，一句白話：有存細節（重複那種寫是什麼動作、回來的開頭；做滿幾分鐘那種寫做滿幾分鐘）就用細節，
/// 沒有用 `Ring::words`。帶給查的 AI（`stall_round.rs`）與停下原因共用。
pub fn ring_said(c: &StallCheck) -> String {
    match (c.key.ring, c.detail.as_deref()) {
        (Ring::Repeat | Ring::Long, Some(detail)) => detail.to_string(),
        (Ring::Quiet | Ring::Repeat | Ring::Long, _) => c.key.ring.words().to_string(),
    }
}

/// 停下等你時的原因（看不出來、沒看成、看過 3 次又響）。`rows` 是這次執行所有的列（看過 3 次那種列前幾次用）。
pub fn stop_reason(c: &StallCheck, rows: &[StallCheck]) -> String {
    // 寫存下來的細節（重複了什麼、做滿幾分鐘），你不用自己翻紀錄。
    let ring = ring_said(c);
    match c.state {
        State::GaveUp => {
            let why = sentence(Some(c.why.as_deref().unwrap_or("沒寫原因")));
            let found = sentence(c.found.as_deref());
            let found = if found.is_empty() {
                String::new()
            } else {
                format!("它中途查到：{found}")
            };
            format!("另一個 AI 去看它有沒有卡住，沒看成：{why}{found}")
        }
        State::Capped => {
            // 只列真的看完的：滿 3 次也只數看完的（`stall_round.rs`），排不到的不算。
            let before: Vec<String> = (rows.iter())
                .filter(|r| r.state == State::Done)
                .filter_map(before_line)
                .collect();
            format!(
                "這次執行已經請另一個 AI 看過 {LOOKS_MAX} 次，又響了（{ring}）。前 {LOOKS_MAX} 次：\n{}",
                before.join("\n")
            )
        }
        State::Done | State::Todo | State::Running | State::Skipped => format!(
            "另一個 AI 看它有沒有卡住，看不出來（叫它去看的原因：{ring}）。{}",
            looked_said(c)
        ),
    }
}

/// 看過的一列一行（只放看完與沒看成的）：幾點、訊號、判斷或沒看成的原因、查到的。帶給下一次看的 AI、停下原因共用。
pub fn before_line(c: &StallCheck) -> Option<String> {
    let what = match c.state {
        State::Done => format!("判斷：{}", c.look.map_or("", look_word)),
        State::GaveUp => format!("沒看成：{}", c.why.clone().unwrap_or_default()),
        State::Todo | State::Running | State::Skipped | State::Capped => return None,
    };
    let found = c.found.clone().unwrap_or_default();
    // 做滿幾分鐘那種的細節只有一句，寫出來分得出是第幾回；重複那種的細節太長，一列一行放不下。
    let ring = match (c.key.ring, c.detail.as_deref()) {
        (Ring::Long, Some(detail)) => detail,
        (Ring::Quiet | Ring::Repeat | Ring::Long, _) => c.key.ring.words(),
    };
    Some(format!("{}　{ring}　{what}　{found}", when(Some(c.at))))
}

/// 給人看的五種（`job show` 歷史、網頁摘要；代號是網頁格式說明那份的正本）。`skipped` 不給人看。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// 響了、還沒派出去（排隊等空位也算：對看的人沒有差別）。
    Waiting,
    /// 查的 AI 在看。
    Looking,
    /// 看完。
    Seen,
    /// 沒看成，`why` 寫原因。
    NotSeen,
    /// 這次執行已經看完 `LOOKS_MAX` 次，不再派。
    Capped,
}

impl Shown {
    pub const ALL: [Shown; 5] = [
        Shown::Waiting,
        Shown::Looking,
        Shown::Seen,
        Shown::NotSeen,
        Shown::Capped,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Shown::Waiting => "waiting",
            Shown::Looking => "looking",
            Shown::Seen => "seen",
            Shown::NotSeen => "not_seen",
            Shown::Capped => "capped",
        }
    }
}

/// 這一列給人看的樣子；不用看了（`skipped`）是 `None`。不帶萬用分支：狀態多一種就編不過。
pub fn shown(c: &StallCheck) -> Option<Shown> {
    match c.state {
        State::Todo => Some(Shown::Waiting),
        State::Running => Some(Shown::Looking),
        State::Done => Some(Shown::Seen),
        State::GaveUp => Some(Shown::NotSeen),
        State::Capped => Some(Shown::Capped),
        State::Skipped => None,
    }
}

/// 最晚幾點有結果：還沒派出去是響的時刻＋最多等多久派出去＋最多看多久，在看是開始看的時刻＋最多看多久；
/// 其他是 `None`。上限跟巡查用同一份（`store/checkup.rs` 的 `WAIT`、`LIMIT`，`worker/watch/stall_round.rs` 的 `Stalls::new`）。
pub fn due_at(c: &StallCheck) -> Option<Millis> {
    use super::checkup::{LIMIT, WAIT};
    let ms = |d: std::time::Duration| i64::try_from(d.as_millis()).unwrap_or(i64::MAX);
    match c.state {
        State::Todo => Some(c.at.saturating_add(ms(WAIT)).saturating_add(ms(LIMIT))),
        State::Running => Some(c.started_at.unwrap_or(c.at).saturating_add(ms(LIMIT))),
        State::Done | State::GaveUp | State::Skipped | State::Capped => None,
    }
}

/// 查的 AI 寫的一段字（為什麼響的細節也是：動作與回來的開頭是做事的 AI 的）：照換行分行、每行洗掉控制字元與改方向的字（整段一起洗會黏成一行），空的那行丟掉；全空是 `None`。
pub(crate) fn said(text: Option<&str>) -> Option<String> {
    let lines: Vec<String> = (text.unwrap_or_default().lines())
        .map(foreman_core::said::plain)
        .filter(|l| !l.is_empty())
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// 網頁點開一件正在做的工作，摘要「另一個 AI」那列（格式說明「面板的欄位」`stall`）。`rows` 是工作現在在跑的那次執行的列。
/// 取還沒派出去、正在看、看完、沒看成裡響得最晚的那列當「最近一次」，另給這次執行看完幾次、有沒有滿 3 次不再派；
/// 兩樣都沒有（沒看過、只有不用看了的）回 `None`。只有滿 3 次那列時 `state` 是 `capped`，其他欄是 null。
/// 放在這裡不放 `web/`：網頁後端只接線（`scripts/control-lines.sh` 的上限）。
pub fn panel(rows: &[StallCheck]) -> Option<serde_json::Value> {
    let latest = (rows.iter())
        .filter(|c| !matches!(shown(c), None | Some(Shown::Capped)))
        .max_by_key(|c| (c.at, c.key));
    let capped = rows.iter().any(|c| c.state == State::Capped);
    if latest.is_none() && !capped {
        return None;
    }
    let looked = rows.iter().filter(|c| c.state == State::Done).count();
    let state = latest.and_then(shown).unwrap_or(Shown::Capped);
    Some(serde_json::json!({
        "state": state.as_str(),
        "ring": latest.map(|c| c.key.ring.as_str()),
        "mark": latest.map(|c| c.key.mark),
        "look": latest.and_then(|c| c.look).map(look_code),
        "found": latest.and_then(|c| said(c.found.as_deref())),
        "advice": latest.and_then(|c| said(c.advice.as_deref())),
        "why": latest.and_then(|c| said(c.why.as_deref())),
        "detail": latest.and_then(|c| said(c.detail.as_deref())),
        "at": latest.map(|c| c.at),
        "ended_at": latest.and_then(|c| c.ended_at),
        "due_at": latest.and_then(due_at),
        "looked": looked,
        "capped": capped,
    }))
}
