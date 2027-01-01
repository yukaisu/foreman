//! 拿到編輯器改：使用者開著的編輯器分頁把工作的程式拿去直接改 AI 那份資料夾，改完交還、或不改了。
//! 是 `apply.rs` 的子模組，用它讀出、照表算、比版本號寫入那幾支，只收它開好的交易。紀錄在 `code_loans`（`migrations/058_code_loans.sql`）。
//!
//! 刻意這樣，改之前先讀：
//! - 四支寫入（`take`、`hand_back`、`begin_drop`、`end_drop`）各是一筆交易；判能不能做跟寫入在同一個函式。
//!   `take`、`hand_back`、`end_drop` 改工作那一列都走 `apply.rs` 的 `checked`，跟其他寫入同一個比版本號的 `write`。
//! - 能不能拿（`cannot_take`）先看有沒有沒結束的列，有就不再看停在哪。停在寫程式那格之前（`decide::code_step` 找不到）一定擋：
//!   計畫退回重寫時程式已經寫過，放行的話交還會跳過核准計畫那關。`decide` 的 `hand_back` 是第二道。
//! - 拿走期間 foreman 不派任何 AI 動這件：`not_lent` 跟它保護的寫入同一筆交易，放在人送的核准、退回、重試、送回、跳過、補資料
//!   （`apply_in`）、〔開始〕（`plan_move`）、設等待（`waits.rs`）、換步驟表與換回、改版的換回、查原因後程式自動重跑與退回去修
//!   （`checkup.rs` 的 `act`）；照勾過關（`grant.rs` 的 `pass_one`）
//!   問 `lent` 回沒過。留話、改目標、改完成條件、放棄、〔繼續〕（只換去處）照收。
//! - 交還與不改了直接寫去處與按過開始，不經過 `Move::To`：〔繼續〕先換到本週的，去處相同會被回「現在不收」。
//! - 先關列再叫 `pass_by_grant`：`pass_one` 看到沒結束的列就不過。
//! - 工作放棄、取消（含上層放棄時跟著取消）時，沒結束的列在 `write` 同一筆關成 `job_ended`。
//! - 只有拿走的那個分頁能交還、還原；`talk` 是 `None` 的是使用者本人在終端機，只能還原（給認不出分頁時當出口）。
//!   誰是開著的編輯器分頁由呼叫的一方判（指令那條另一條線做），這裡只比字。

use super::{
    Change, Loaded, checked, load, parse_state, plan_move, start_from, thaw, unchanged, walk_on,
};
use super::{GONE_STEP, grant, leftovers, sql_int, waits};
use crate::store::{Actor, Applied, JobId, Millis, Move, Shelf, StoreError};
use crate::taipei;
use foreman_core::decide::{self, Event, Job, Note, Status};
use foreman_core::place::{self, Place};
use foreman_core::table::{Body, COLLECT_CHANGES, OPEN_BRANCH, Table};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

/// `code_loans` 的一列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loan {
    pub job: JobId,
    pub n: i64,
    pub talk: String,
    pub taken_at: Millis,
    pub was_going: bool,
    pub dropping_at: Option<Millis>,
    pub ended_at: Option<Millis>,
    pub how: Option<LoanEnd>,
    pub note: Option<String>,
    pub handed_run: Option<u64>,
}

/// 怎麼結束的；字跟 `code_loans.how` 的 CHECK 是兩份（`tests/code_loan.rs` 每一種都真的寫一次）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoanEnd {
    HandedBack,
    Dropped,
    JobEnded,
}

impl LoanEnd {
    pub fn as_str(self) -> &'static str {
        match self {
            LoanEnd::HandedBack => "handed_back",
            LoanEnd::Dropped => "dropped",
            LoanEnd::JobEnded => "job_ended",
        }
    }

    fn read(s: &str) -> Option<LoanEnd> {
        [LoanEnd::HandedBack, LoanEnd::Dropped, LoanEnd::JobEnded]
            .into_iter()
            .find(|e| e.as_str() == s)
    }
}

/// 四種寫入。`talk` 是編輯器分頁；`None` 是使用者本人在終端機（只收還原）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoanWrite {
    /// 拿去改。`switch`：已經被別的分頁拿走時，明說要換到這個分頁。
    Take {
        job: JobId,
        talk: String,
        switch: bool,
    },
    /// 改完交還；`note` 是改了什麼、為什麼（編輯器的 AI 寫的）。
    HandBack {
        job: JobId,
        talk: String,
        note: String,
    },
    /// 不改了，開始還原資料夾：記下時間，之後只收再一次還原。
    BeginDrop { job: JobId, talk: Option<String> },
    /// 還原好了（或沒改到東西）：關掉那列，照拿走前的走法接著走。
    EndDrop { job: JobId, talk: Option<String> },
}

impl LoanWrite {
    pub fn job(&self) -> JobId {
        match self {
            LoanWrite::Take { job, .. }
            | LoanWrite::HandBack { job, .. }
            | LoanWrite::BeginDrop { job, .. }
            | LoanWrite::EndDrop { job, .. } => *job,
        }
    }
}

/// 寫完的結果。`Refused` 是不收的原因，什麼都沒寫。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoanDone {
    /// `applied` 是工作那一列寫完的樣子；只改了 `code_loans`（同一個分頁再拿一次、換分頁、開始還原）時是 `None`。
    Done {
        applied: Option<Box<Applied>>,
        loan: Loan,
    },
    Refused(LoanRefusal),
}

/// 不收的原因：呼叫的一方照種類決定怎麼做，給人看的整句在 `Display`。
/// `NoCode` 以下是拿不走的那幾種（`cannot_take`，上半那張表逐列）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoanRefusal {
    /// 沒說是哪個編輯器分頁。
    NoTab,
    /// 已經被另一個分頁拿走，這次沒明說要換過來；`taken_at` 是那一列拿走的時間。
    TakenByOther { taken_at: Millis },
    /// 交還、還原的不是拿走的那個分頁。
    NotTheTab { taken_at: Millis },
    /// 交還只收拿走的那個分頁（本人在終端機只能還原）。
    HandBackNeedsTab,
    /// 這件沒有拿到編輯器改。
    NotLent,
    /// 正在還原成拿走時的樣子，只收把還原做完。
    Dropping,
    /// 交還沒寫改了什麼、為什麼。
    NoNote,
    /// 這種工作沒有寫程式那格。
    NoCode,
    /// 已經做完或取消。
    Ended,
    /// 在等底下的工作。
    WaitingChildren,
    /// 還沒開始寫程式（停在寫程式那格之前，或那格還沒進過）。
    NotCoding,
    /// 正在合併、合併到一半停住或已經合併。
    Merging,
    /// AI 問了題還沒答。
    Asking,
    /// 放著在等。
    Waiting,
}

impl std::fmt::Display for LoanRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoanRefusal::NoTab => write!(f, "沒有說是哪個編輯器分頁"),
            LoanRefusal::TakenByOther { taken_at } => write!(
                f,
                "這件 {} 已經在另一個編輯器分頁拿去改了；要換到這個分頁接著改，要明說換過來",
                taipei::day_clock(*taken_at)
            ),
            LoanRefusal::NotTheTab { taken_at } => write!(
                f,
                "不是 {} 拿走的那個分頁：到那個分頁說，或先明說換到這個分頁",
                taipei::day_clock(*taken_at)
            ),
            LoanRefusal::HandBackNeedsTab => write!(f, "交還只收拿走的那個編輯器分頁"),
            LoanRefusal::NotLent => write!(f, "這件沒有拿到編輯器改"),
            LoanRefusal::Dropping => write!(f, "正在還原成拿走時的樣子，只能把還原做完"),
            LoanRefusal::NoNote => {
                write!(f, "交還要寫改了什麼、為什麼，給後面寫程式、審程式的 AI 看")
            }
            LoanRefusal::NoCode => write!(
                f,
                "這種工作沒有程式可改（討論、量數字、寫報告、管好幾件的指揮線）"
            ),
            LoanRefusal::Ended => write!(f, "這件已經結束了"),
            LoanRefusal::WaitingChildren => write!(f, "這件在等底下的工作，沒有程式可改"),
            LoanRefusal::NotCoding => write!(
                f,
                "還沒開始寫程式（談方向、寫計畫、等核准、計畫退回重寫），要改請在面板退回去改計畫"
            ),
            LoanRefusal::Merging => write!(f, "正在合併、合併到一半停住或已經合併，不能拿去改"),
            LoanRefusal::Asking => write!(f, "AI 問了你題目還沒答，先答題"),
            LoanRefusal::Waiting => write!(f, "這件放著在等，先按〔不再等待〕"),
        }
    }
}

const COLUMNS: &str =
    "job_id, n, talk, taken_at, was_going, dropping_at, ended_at, how, note, handed_run";

fn loan_row(r: &rusqlite::Row) -> rusqlite::Result<Loan> {
    let how: Option<String> = r.get(7)?;
    let handed: Option<i64> = r.get(9)?;
    Ok(Loan {
        job: r.get(0)?,
        n: r.get(1)?,
        talk: r.get(2)?,
        taken_at: r.get(3)?,
        was_going: r.get(4)?,
        dropping_at: r.get(5)?,
        ended_at: r.get(6)?,
        how: how.as_deref().and_then(LoanEnd::read),
        note: r.get(8)?,
        handed_run: handed.and_then(|h| u64::try_from(h).ok()),
    })
}

/// 這件沒結束的那一列；沒有拿走是 `None`。
pub fn open(conn: &Connection, job: JobId) -> Result<Option<Loan>, StoreError> {
    let sql = format!("SELECT {COLUMNS} FROM code_loans WHERE job_id = ?1 AND ended_at IS NULL");
    Ok(conn.query_row(&sql, [job], loan_row).optional()?)
}

/// 這件所有的列，照第幾次排（測試、派工單讀）。
pub fn all(conn: &Connection, job: JobId) -> Result<Vec<Loan>, StoreError> {
    let sql = format!("SELECT {COLUMNS} FROM code_loans WHERE job_id = ?1 ORDER BY n");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([job], loan_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 拿不拿得走，用讀的連線判（接手說明判要不要教拿過來）；拿得了是 `None`。已經拿走的看的是那一列，不是這張表。
pub(in crate::store) fn can_take(
    conn: &Connection,
    job: JobId,
) -> Result<Option<LoanRefusal>, StoreError> {
    if let Some(l) = open(conn, job)? {
        return Ok(Some(LoanRefusal::TakenByOther {
            taken_at: l.taken_at,
        }));
    }
    cannot_take(conn, &load(conn, job)?)
}

/// 拿走期間不動：有沒結束的列就回 `Lent`。跟它保護的寫入放同一筆交易（見檔頭）。
pub(in crate::store) fn not_lent(tx: &Connection, job: JobId) -> Result<(), StoreError> {
    match open(tx, job)? {
        Some(l) => Err(StoreError::Lent {
            job,
            taken_at: l.taken_at,
        }),
        None => Ok(()),
    }
}

/// 有沒有沒結束的列（照勾過關問：回沒過、不回錯）。
pub(in crate::store) fn lent(tx: &Connection, job: JobId) -> Result<bool, StoreError> {
    Ok(open(tx, job)?.is_some())
}

/// 工作放棄、取消時關掉沒結束的列（`write` 換到放棄那段叫，同一筆交易）。
pub(in crate::store) fn job_ended(
    tx: &Transaction,
    now: Millis,
    job: JobId,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE code_loans SET ended_at = ?2, how = 'job_ended' WHERE job_id = ?1 AND ended_at IS NULL",
        params![job, now],
    )?;
    Ok(())
}

/// 寫一筆（四種之一），一筆交易：開 → 做 → 提交；不收時整筆丟掉。
pub(in crate::store) fn write(
    conn: &mut Connection,
    now: Millis,
    w: &LoanWrite,
) -> Result<LoanDone, StoreError> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let done = match w {
        LoanWrite::Take { job, talk, switch } => take(&tx, now, *job, talk, *switch)?,
        LoanWrite::HandBack { job, talk, note } => hand_back(&tx, now, *job, talk, note)?,
        LoanWrite::BeginDrop { job, talk } => begin_drop(&tx, now, *job, talk.as_deref())?,
        LoanWrite::EndDrop { job, talk } => end_drop(&tx, now, *job, talk.as_deref())?,
    };
    if matches!(done, LoanDone::Done { .. }) {
        tx.commit()?;
    }
    Ok(done)
}

fn refused(why: LoanRefusal) -> Result<LoanDone, StoreError> {
    Ok(LoanDone::Refused(why))
}

/// 現在停在第幾格；還沒開始、等子工作、結束了是 `None`。
fn at_step(job: &Job) -> Option<usize> {
    match job.status {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::Halted { step } => Some(step),
        Status::Pending | Status::WaitingChildren { .. } | Status::Done | Status::Cancelled => None,
    }
}

/// 不能拿的原因；拿得了是 `None`。上半那張表逐列，`tests/code_loan.rs` 每列一例。
fn cannot_take(tx: &Connection, row: &Loaded) -> Result<Option<LoanRefusal>, StoreError> {
    let (table, job) = thaw(tx, row)?;
    let no_code = (0..table.steps.len()).all(|i| decide::code_step(&table, i).is_none());
    if no_code {
        return Ok(Some(LoanRefusal::NoCode));
    }
    let s = match (&job.status, at_step(&job)) {
        (Status::Done | Status::Cancelled, _) => return Ok(Some(LoanRefusal::Ended)),
        (Status::WaitingChildren { .. }, _) => return Ok(Some(LoanRefusal::WaitingChildren)),
        (_, Some(s)) => s,
        (_, None) => return Ok(Some(LoanRefusal::NotCoding)),
    };
    if !decide::code_step(&table, s).is_some_and(|k| job.entries.contains_key(&k)) {
        return Ok(Some(LoanRefusal::NotCoding));
    }
    let one_way = |i: usize| {
        matches!(table.steps.get(i).map(|st| &st.body), Some(Body::Program { action, .. })
            if foreman_core::actions::find(action).is_some_and(|a| a.one_way))
    };
    let pr_merged: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM prs WHERE job_id = ?1 AND state = 'merged')",
        [row.id],
        |r| r.get(0),
    )?;
    if one_way(s) || foreman_core::switch::passed_one_way(&job, &table).is_some() || pr_merged {
        return Ok(Some(LoanRefusal::Merging));
    }
    if waits::asking(tx, row, &job.status)? {
        return Ok(Some(LoanRefusal::Asking));
    }
    if waits::wait_of(tx, row.id)?.is_some() {
        return Ok(Some(LoanRefusal::Waiting));
    }
    Ok(None)
}

/// 拿去改：能拿就移到暫停（在跑的叫停），開一列。同一個分頁再拿回那列、不再寫；別的分頁明說要換過來才換 `talk`。
fn take(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    talk: &str,
    switch: bool,
) -> Result<LoanDone, StoreError> {
    if talk.trim().is_empty() {
        return refused(LoanRefusal::NoTab);
    }
    if let Some(open) = open(tx, job)? {
        if open.talk == talk {
            return Ok(LoanDone::Done {
                applied: None,
                loan: open,
            });
        }
        if !switch {
            return refused(LoanRefusal::TakenByOther {
                taken_at: open.taken_at,
            });
        }
        tx.execute(
            "UPDATE code_loans SET talk = ?3 WHERE job_id = ?1 AND n = ?2",
            params![job, open.n, talk],
        )?;
        let loan = Loan {
            talk: talk.to_string(),
            ..open
        };
        return Ok(LoanDone::Done {
            applied: None,
            loan,
        });
    }
    let row = load(tx, job)?;
    if let Some(why) = cannot_take(tx, &row)? {
        return refused(why);
    }
    let state = parse_state(&row)?;
    let step = at_step(&state).ok_or(StoreError::Refused(decide::Refusal::NotNow))?;
    let was_going = place::may_go(row.place, row.started);
    let note = Note::TakenToEditor { step };
    let change = if row.place == Place::Paused {
        unchanged(&row, note)
    } else {
        let mut c = plan_move(tx, now, &row, &Move::To(Shelf::Paused))?;
        c.notes.insert(0, note);
        c
    };
    let applied = checked(
        tx,
        now,
        job,
        Actor::Cli { seen: row.version },
        &row,
        Ok(change),
    )?;
    let n: i64 = tx.query_row(
        "SELECT coalesce(max(n), 0) + 1 FROM code_loans WHERE job_id = ?1",
        [job],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO code_loans (job_id, n, talk, taken_at, was_going) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![job, n, talk, now, was_going],
    )?;
    let loan = open(tx, job)?.ok_or(StoreError::Refused(decide::Refusal::NotNow))?;
    Ok(LoanDone::Done {
        applied: Some(Box::new(applied)),
        loan,
    })
}

/// 沒結束的列、而且是這個分頁（`None` 是本人在終端機，`allow_cli` 才收）；不是回不收的原因。
fn mine(
    tx: &Transaction,
    job: JobId,
    talk: Option<&str>,
    allow_cli: bool,
) -> Result<Result<Loan, LoanRefusal>, StoreError> {
    let Some(open) = open(tx, job)? else {
        return Ok(Err(LoanRefusal::NotLent));
    };
    match talk {
        None if allow_cli => Ok(Ok(open)),
        None => Ok(Err(LoanRefusal::HandBackNeedsTab)),
        Some(t) if t == open.talk => Ok(Ok(open)),
        Some(_) => Ok(Err(LoanRefusal::NotTheTab {
            taken_at: open.taken_at,
        })),
    }
}

fn close(
    tx: &Transaction,
    now: Millis,
    l: &Loan,
    how: LoanEnd,
    note: Option<&str>,
    run: Option<u64>,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE code_loans SET ended_at = ?3, how = ?4, note = ?5, handed_run = ?6 WHERE job_id = ?1 AND n = ?2",
        params![l.job, l.n, now, how.as_str(), note, run.map(sql_int).transpose()?],
    )?;
    Ok(())
}

/// 最後一次開分支那格過了之後，取回那格過過沒有（`Event::HandBack` 的 `collected`）。沒有開分支那格的表從頭算。
/// 執行編號只會變大，比編號就是比先後；換步驟表時 `renumber` 會把舊的執行改成新表的序號。
/// 新表沒有的格子（`GONE_STEP` 以後）認不出是不是開分支：最後一次取回之後有這種列就當成沒取回過（讓 AI 接著做完，多跑一輪、不會少檢查）。
pub(in crate::store) fn collected(
    conn: &Connection,
    job: JobId,
    table: &Table,
) -> Result<bool, StoreError> {
    let action_at = |s: i64, name: &str| {
        usize::try_from(s)
            .ok()
            .and_then(|s| table.steps.get(s))
            .is_some_and(|st| matches!(&st.body, Body::Program { action, .. } if action == name))
    };
    let mut stmt = conn.prepare(
        "SELECT run, step, coalesce(result = 'passed', 0) FROM runs WHERE job_id = ?1 ORDER BY run",
    )?;
    let runs = stmt
        .query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<Vec<(i64, i64, bool)>, _>>()?;
    let opened = (runs.iter().rev())
        .find(|(_, s, ok)| *ok && action_at(*s, OPEN_BRANCH))
        .map_or(0, |(run, ..)| *run);
    let Some(took) = (runs.iter().rev())
        .find(|(run, s, ok)| *run > opened && *ok && action_at(*s, COLLECT_CHANGES))
        .map(|(run, ..)| *run)
    else {
        return Ok(false);
    };
    let gone = |s: i64| usize::try_from(s).is_ok_and(|s| s >= GONE_STEP);
    Ok(!runs.iter().any(|(run, s, _)| *run > took && gone(*s)))
}

/// 交還：關那列、去處寫本週且按過開始、送 `Event::HandBack` 連走；照勾過得了的同一筆過。
fn hand_back(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    talk: &str,
    note: &str,
) -> Result<LoanDone, StoreError> {
    let l = match mine(tx, job, Some(talk), false)? {
        Ok(l) => l,
        Err(why) => return refused(why),
    };
    if l.dropping_at.is_some() {
        return refused(LoanRefusal::Dropping);
    }
    if note.trim().is_empty() {
        return refused(LoanRefusal::NoNote);
    }
    let row = load(tx, job)?;
    let (table, state) = thaw(tx, &row)?;
    let step = at_step(&state).ok_or(StoreError::Refused(decide::Refusal::NotNow))?;
    let handed_run = state.last_run;
    let event = Event::HandBack {
        collected: collected(tx, job, &table)?,
    };
    let d = decide::decide(&table, &state, &event).map_err(StoreError::Refused)?;
    let d = walk_on(&table, d, true)?;
    close(
        tx,
        now,
        &l,
        LoanEnd::HandedBack,
        Some(note.trim()),
        Some(handed_run),
    )?;
    let mut notes = vec![Note::HandedBack {
        step,
        note: note.trim().to_string(),
    }];
    if row.place != Place::ThisWeek {
        notes.push(Note::Moved {
            to: Place::ThisWeek,
        });
    }
    notes.extend(d.notes);
    let change = going(&row, now, Some(d.job), notes, d.effects);
    let applied = checked(
        tx,
        now,
        job,
        Actor::Cli { seen: row.version },
        &row,
        Ok(change),
    )?;
    let applied = after_write(tx, now, job, applied)?;
    let loan = Loan {
        ended_at: Some(now),
        how: Some(LoanEnd::HandedBack),
        note: Some(note.trim().to_string()),
        handed_run: Some(handed_run),
        ..l
    };
    Ok(LoanDone::Done {
        applied: Some(Box::new(applied)),
        loan,
    })
}

/// 開始還原：記下時間。同一列再叫一次照收、時間不換。
fn begin_drop(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    talk: Option<&str>,
) -> Result<LoanDone, StoreError> {
    let l = match mine(tx, job, talk, true)? {
        Ok(l) => l,
        Err(why) => return refused(why),
    };
    let at = l.dropping_at.unwrap_or(now);
    tx.execute(
        "UPDATE code_loans SET dropping_at = ?3 WHERE job_id = ?1 AND n = ?2",
        params![job, l.n, at],
    )?;
    Ok(LoanDone::Done {
        applied: None,
        loan: Loan {
            dropping_at: Some(at),
            ..l
        },
    })
}

/// 不改了：關那列；拿走前在走的接著走（照〔開始〕的走法），本來就暫停的留在暫停。內容沒變，不重跑檢查。
fn end_drop(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    talk: Option<&str>,
) -> Result<LoanDone, StoreError> {
    let l = match mine(tx, job, talk, true)? {
        Ok(l) => l,
        Err(why) => return refused(why),
    };
    close(tx, now, &l, LoanEnd::Dropped, None, None)?;
    let row = load(tx, job)?;
    let state = parse_state(&row)?;
    let step = at_step(&state).ok_or(StoreError::Refused(decide::Refusal::NotNow))?;
    let mut notes = vec![Note::EditorDropped { step }];
    let change = if l.was_going {
        if row.place != Place::ThisWeek {
            notes.push(Note::Moved {
                to: Place::ThisWeek,
            });
        }
        let d = start_from(tx, now, &row, &state)?;
        let (new, effects) = match d {
            Some(d) => {
                notes.extend(d.notes);
                (Some(d.job), d.effects)
            }
            None => (None, Vec::new()),
        };
        going(&row, now, new, notes, effects)
    } else {
        Change {
            notes,
            ..unchanged(&row, Note::Opened)
        }
    };
    let applied = checked(
        tx,
        now,
        job,
        Actor::Cli { seen: row.version },
        &row,
        Ok(change),
    )?;
    let applied = after_write(tx, now, job, applied)?;
    let loan = Loan {
        ended_at: Some(now),
        how: Some(LoanEnd::Dropped),
        ..l
    };
    Ok(LoanDone::Done {
        applied: Some(Box::new(applied)),
        loan,
    })
}

/// 放回本週、按過開始的那一筆。`state` 是 `None` 時狀態不動（停著等你，只記按過開始）。
fn going(
    row: &Loaded,
    now: Millis,
    state: Option<Job>,
    notes: Vec<Note>,
    effects: Vec<decide::Effect>,
) -> Change {
    let mut c = unchanged(row, Note::Opened);
    c.place_since = if row.place == Place::ThisWeek {
        row.place_since
    } else {
        now
    };
    c.place = Place::ThisWeek;
    c.started = true;
    // 狀態不動時「從何時開始等你」照留。
    if state.is_none() {
        c.waiting_since = Some(row.waiting_since);
    }
    c.state = state;
    c.notes = notes;
    c.effects = effects;
    c
}

/// 寫完之後照勾過關、剩下的事都處理完就過（同 `move_job`）。
fn after_write(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    applied: Applied,
) -> Result<Applied, StoreError> {
    let applied = grant::pass_by_grant(tx, now, job)?.unwrap_or(applied);
    Ok(leftovers::pass_if_settled(tx, now, job)?.unwrap_or(applied))
}
