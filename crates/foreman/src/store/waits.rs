//! 放著等：記下一件工作在等什麼（`waits` 表，一件最多一列），不再等、條件到了時怎麼回來。是 `apply.rs` 的子模組，
//! 改工作那一列都走它的 `checked`／`write`。
//!
//! 刻意這樣，改之前先讀：
//! - 設了等待＝去處「暫停」加 `waits` 一列；只有暫停、沒有那一列就是單純暫停。停在關卡的，狀態一個字都不動。
//! - 例外：AI 問了題、停著等你答的，狀態其實是「在跑」，移出本週會讓題目作廢。所以這種只加 `waits` 那一列，
//!   去處、狀態、執行編號都不動；回來就是刪掉那一列，把題目的期限往後推等了多久（等待期間到期不算，`apply.rs` 的 `question`）。
//! - 離開「暫停」（或那次問題答完）的同一筆刪掉 `waits`：只在 `apply.rs` 的 `write` 做一次，每條路都經過，不必各自記得。
//!   拿掉那句 `tests/store_waits.rs` 的「離開暫停就沒有那一列」會紅。
//! - 絕不替使用者核准、合併、選答案：停在關卡的，條件到了只是回到那一關（使用者先前開著〔做到好〕的照樣照勾過）。
//! - 等的那件被放棄：停下等使用者，不自己開始，也不照勾過關。
//! - 每天額度與開關只擋「由程式自己開始」（`pace.rs`）：`arrive` 先照做一次，真的會叫 AI 才問准不准，不准就整段退掉、只記條件到了。
//!   使用者按的（`clear`）不問。
//!
//! 每道檢查拿掉，`tests/store_waits.rs` 都有一支會紅。

use super::rearrange::{Hop, kind_of, way_to};
use super::{
    Change, Loaded, change_of, checked, grant, is_upgrade, leftovers, load, pace, parse_state,
    plan_move, program_gate, unchanged, walk,
};
use crate::store::{
    Actor, Applied, By, JobId, Millis, Move, Shelf, StoreError, WaitDone, WaitOn, WaitWrite,
};
use foreman_core::decide::{Event, Note, Refusal, Status};
use foreman_core::place::Place;
use foreman_core::said::plain;
use foreman_core::start::{Gate, Waited};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

/// 「等誰」「等到什麼時候」最多幾個字：卡片上印一行。跟 AI 交題時同一個數，常常寫不下再加長。
pub use crate::store::said::WHAT_MAX;

/// `waits` 的一列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitRow {
    pub on: WaitOn,
    /// 選了帶去向的選項才有：那個選項的字。
    pub picked: Option<String>,
    pub at: Millis,
    /// 條件到了、還沒開始（在等額度或自動開始關著）。
    pub met_at: Option<Millis>,
}

impl WaitOn {
    /// 從資料檔或歷史記的字組回來；時間、哪一件少了是 `None`。
    fn read(
        code: &str,
        what: Option<String>,
        until: Option<Millis>,
        job: Option<JobId>,
    ) -> Option<WaitOn> {
        let what = what.unwrap_or_default();
        Some(match code {
            "outside" => WaitOn::Outside(what),
            "notice" => WaitOn::Notice(what),
            "date" => WaitOn::Date(until?),
            _ => WaitOn::Job(job?),
        })
    }

    /// 資料檔 `waits.kind`、網頁 `wait.kind` 的字。
    pub fn code(&self) -> &'static str {
        match self {
            WaitOn::Outside(_) => "outside",
            WaitOn::Notice(_) => "notice",
            WaitOn::Date(_) => "date",
            WaitOn::Job(_) => "job",
        }
    }

    /// （字, 時間, 哪一件），剛好一個有值。
    pub fn parts(&self) -> (Option<&str>, Option<Millis>, Option<JobId>) {
        match self {
            WaitOn::Outside(w) | WaitOn::Notice(w) => (Some(w), None, None),
            WaitOn::Date(at) => (None, Some(*at), None),
            WaitOn::Job(id) => (None, None, Some(*id)),
        }
    }
}

/// 這件在等什麼；沒在等是 `None`。
pub(in crate::store) fn wait_of(
    conn: &Connection,
    job: JobId,
) -> Result<Option<WaitRow>, StoreError> {
    let sql = "SELECT kind, what, until, on_job, picked, at, met_at FROM waits WHERE job_id = ?1";
    let row = conn
        .prepare_cached(sql)?
        .query_row([job], |r| {
            let kind: String = r.get(0)?;
            Ok(WaitRow {
                // 資料檔的 CHECK 保證該有的那格有值。
                on: WaitOn::read(&kind, r.get(1)?, r.get(2)?, r.get(3)?)
                    .ok_or(rusqlite::Error::InvalidQuery)?,
                picked: r.get(4)?,
                at: r.get(5)?,
                met_at: r.get(6)?,
            })
        })
        .optional()?;
    Ok(row)
}

/// 開交易 → 做 → 提交。被拒時整筆丟掉。
pub(in crate::store) fn write(
    conn: &mut Connection,
    now: Millis,
    w: &WaitWrite,
) -> Result<WaitDone, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let applied = |a: Applied| WaitDone::Applied(Box::new(a));
    let done = match w {
        WaitWrite::Set { job, seen, on } => {
            let actor = Actor::Web { seen: *seen };
            applied(set(&tx, now, *job, actor, on, None)?)
        }
        WaitWrite::Clear { job, seen } => {
            applied(clear(&tx, now, *job, Actor::Web { seen: *seen })?)
        }
        WaitWrite::Arrive { job } => arrive(&tx, now, *job)?,
    };
    tx.commit()?;
    Ok(done)
}

/// 設等待，不提交。`picked` 有值是選了帶去向的選項（`apply.rs` 的 `answer`）。
pub(super) fn set(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    actor: Actor,
    on: &WaitOn,
    picked: Option<&str>,
) -> Result<Applied, StoreError> {
    let row = load(tx, job)?;
    let (on, computed) = match plan_set(tx, now, &row, on, picked) {
        Ok((on, c)) => (on, Ok(c)),
        Err(e) => (on.clone(), Err(e)),
    };
    let applied = checked(tx, now, job, actor, &row, computed)?;
    put(tx, now, job, &on, picked)?;
    Ok(applied)
}

fn put(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    on: &WaitOn,
    picked: Option<&str>,
) -> Result<(), StoreError> {
    let (what, until, on_job) = on.parts();
    let by = if picked.is_some() { "option" } else { "you" };
    tx.execute(
        "INSERT INTO waits (job_id, kind, what, until, on_job, set_by, picked, at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![job, on.code(), what, until, on_job, by, picked, now],
    )?;
    Ok(())
}

/// 重新開啟、回到「暫停」的（`reopen.rs`，去處已經改好）：放棄時還在等的，等待放回去；回要跟著記的那一筆，沒在等是 `None`。
/// 條件已經到了、等的那件已經放棄的不放回，只記原因：接回的當下就自己開跑會嚇到人，由使用者按〔開始〕。
/// 放棄時還在不在等只有歷史知道（放棄會刪掉那一列）：最後一次設的之後沒有移走、不再等、重新開啟，才算還在等。
/// `reopened` 是給舊歷史的：以前接回來不放回等待、也不記，少看它會冒出更早的那次。
/// 會不會互相等由 `reopen.rs` 查。字照原本的放回，不重查：規矩後來變嚴時，不該讓舊的工作接不回來。
pub(super) fn put_back(
    tx: &Transaction,
    now: Millis,
    job: JobId,
) -> Result<Option<Note>, StoreError> {
    let sql = "SELECT note FROM history h WHERE job_id = ?1 AND kind = 'wait_set' AND NOT EXISTS \
         (SELECT 1 FROM history l WHERE l.job_id = h.job_id AND l.seq > h.seq \
            AND l.kind IN ('moved', 'wait_over', 'reopened')) ORDER BY seq DESC LIMIT 1";
    let note: Option<String> = tx.query_row(sql, [job], |r| r.get(0)).optional()?;
    let Some(note) = note else {
        return Ok(None);
    };
    let note: Note = serde_json::from_str(&note).map_err(super::json_error)?;
    let Note::WaitSet {
        on: code,
        what,
        until,
        job: other,
        picked,
    } = &note
    else {
        return Ok(None);
    };
    let other = other.map(|id| put_off_to(tx, id)).transpose()?;
    let Some(on) = WaitOn::read(code, what.clone(), *until, other) else {
        return Ok(None);
    };
    let why = match met(tx, now, &on)? {
        Waited::NotYet => {
            put(tx, now, job, &on, picked.as_deref())?;
            return Ok(Some(Note::WaitSet {
                on: code.clone(),
                what: what.clone(),
                until: *until,
                job: other,
                picked: picked.clone(),
            }));
        }
        Waited::Done => "met",
        Waited::Cancelled => "cancelled",
    };
    Ok(Some(Note::WaitOver {
        why: why.to_string(),
        job: other,
    }))
}

/// 要等的那件是「時候沒到」、程式往後排成另一件的（`leftovers.rs` 的 `look_again`）：現在接著做的那件。
/// 那時只改了 `waits` 那一列、歷史沒記，所以接回時從這裡追。看最後一次放棄（併走的那筆）是誰寫的，使用者自己併的不追：還在等的也是當成放棄了。
fn put_off_to(tx: &Transaction, job: JobId) -> Result<JobId, StoreError> {
    let sql = "WITH RECURSIVE line(id) AS (SELECT ?1 UNION SELECT j.merged_into FROM jobs j JOIN line ON j.id = line.id \
           JOIN history h ON h.job_id = j.id AND h.actor = 'program' \
           AND h.seq = (SELECT max(seq) FROM history WHERE job_id = j.id AND kind = 'dropped') \
           WHERE j.merged_into IS NOT NULL) \
         SELECT max(id) FROM line";
    Ok(tx.query_row(sql, [job], |r| r.get(0))?)
}

/// 還有題沒答完時先看：答完之後，這件等不等得了 `on`；等不了回原因。條件已經到了的算可以（到時交回 AI）。
/// 只看要等的東西本身。不看現在是不是設著等待（答完那一筆會刪掉），也不看有沒有答案在等 10 秒：
/// 正在送的就是那一筆，看了會擋到自己，這題永遠送不出去。
pub(super) fn possible(tx: &Transaction, job: JobId, on: &WaitOn) -> Result<(), StoreError> {
    let row = load(tx, job)?;
    if let WaitOn::Date(_) = on {
        return Ok(());
    }
    if let WaitOn::Job(_) = on
        && met(tx, 0, on)? == Waited::Done
    {
        return Ok(());
    }
    can_wait(tx, 0, &row, &parse_state(&row)?.status, on).map(|_| ())
}

/// 要等的東西寫得對、等得了：回整理過的 `on`。
fn can_wait(
    tx: &Transaction,
    now: Millis,
    row: &Loaded,
    status: &Status,
    on: &WaitOn,
) -> Result<WaitOn, StoreError> {
    let refuse = |why: String| Err(StoreError::WaitRefused { job: row.id, why });
    if is_upgrade(tx, row.id)? {
        return refuse("此為步驟表更新工作，順序由系統安排".to_string());
    }
    Ok(match on {
        WaitOn::Outside(w) => WaitOn::Outside(match words(w) {
            Ok(w) => w,
            Err(why) => return refuse(why),
        }),
        WaitOn::Notice(w) => WaitOn::Notice(match words(w) {
            Ok(w) => w,
            Err(why) => return refuse(why),
        }),
        WaitOn::Date(at) if *at <= now => return refuse("指定日期已過，無需等待".to_string()),
        WaitOn::Date(at) => WaitOn::Date(*at),
        WaitOn::Job(id) => {
            if let Some(why) = bad_target(tx, row, status, *id)? {
                return refuse(why);
            }
            WaitOn::Job(*id)
        }
    })
}

fn plan_set(
    tx: &Transaction,
    now: Millis,
    row: &Loaded,
    on: &WaitOn,
    picked: Option<&str>,
) -> Result<(WaitOn, Change), StoreError> {
    let refuse = |why: String| Err(StoreError::WaitRefused { job: row.id, why });
    let job = parse_state(row)?;
    if matches!(job.status, Status::Done | Status::Cancelled) {
        return Err(StoreError::Refused(Refusal::Finished));
    }
    if wait_of(tx, row.id)?.is_some() {
        return refuse("此工作已在等待中，如需變更，請先按〔結束等待〕".to_string());
    }
    // 拿到編輯器改、還沒交還：設等待不收（等到了會被派出去）。拿掉 tests/code_loan.rs「拿走期間不動」會紅。
    super::loan::not_lent(tx, row.id)?;
    let on = can_wait(tx, now, row, &job.status, on)?;
    let (what, until, on_job) = on.parts();
    let note = Note::WaitSet {
        on: on.code().to_string(),
        what: what.map(str::to_string),
        until,
        job: on_job,
        picked: picked.map(str::to_string),
    };
    if asking(tx, row, &job.status)? {
        // 剛選了一個答案、10 秒內會送出：收下的話，那個答案到時照送，等待就沒了。
        let sql = "SELECT EXISTS (SELECT 1 FROM held WHERE job_id = ?1 AND ended IS NULL AND slot LIKE 'question:%')";
        if tx.query_row(sql, [row.id], |r| r.get(0))? {
            return refuse("答案將於 10 秒內送出，請先按〔復原〕或等待送出".to_string());
        }
        return Ok((on, unchanged(row, note)));
    }
    let change = if row.place == Place::Paused {
        unchanged(row, note)
    } else {
        let mut c = plan_move(tx, now, row, &Move::To(Shelf::Paused))?;
        c.notes.push(note);
        c
    };
    Ok((on, change))
}

/// 收不收跟 AI 交題時同一個規則（`said.rs` 的 `Goes::trouble`）：不一樣的話，交得出來的選項選了會做不成。
/// `tests/store_waits.rs` 拿同一組字問兩邊。
fn words(w: &str) -> Result<String, String> {
    let w = w.trim();
    if !w.chars().any(char::is_alphanumeric) {
        return Err("請輸入等待內容".to_string());
    }
    if plain(w) != w {
        return Err("等待內容須為單行，且不可包含不可見字元".to_string());
    }
    let n = w.chars().count();
    if n > WHAT_MAX {
        return Err(format!("等待內容最多 {WHAT_MAX} 個字，目前 {n} 個字"));
    }
    Ok(w.to_string())
}

/// 不能等 `on` 的原因；能等是 `None`。
fn bad_target(
    tx: &Transaction,
    row: &Loaded,
    status: &Status,
    on: JobId,
) -> Result<Option<String>, StoreError> {
    // 那件被放棄時沒辦法停下等使用者、又不丟掉底下的工作。
    if matches!(status, Status::WaitingChildren { .. }) {
        return Ok(Some(
            "此工作正在管理子工作，無法設定前置工作；可使用其他三種等待".to_string(),
        ));
    }
    if on == row.id {
        return Ok(Some("不可等待此工作本身".to_string()));
    }
    Ok(match kind_of(tx, on)? {
        None => Some(format!("沒有工作 {on}")),
        Some(Waited::Done) => Some(format!("工作 {on} 已完成，無需等待")),
        Some(Waited::Cancelled) => Some(format!("工作 {on} 已放棄，無法等待")),
        Some(Waited::NotYet) => way_to(tx, on, row.id)?.map(|way| {
            let hops: Vec<String> = way.iter().map(Hop::shown).collect();
            format!(
                "會造成互相等待而無法開始：工作 {} 等待工作 {on} 完成 → {}",
                row.id,
                hops.join(" → ")
            )
        }),
    })
}

/// 停著等你答題：狀態是「在跑」，而且這次執行問的還有沒答的。
pub(in crate::store) fn asking(
    tx: &Transaction,
    row: &Loaded,
    status: &Status,
) -> Result<bool, StoreError> {
    let Status::Running { run, .. } = status else {
        return Ok(false);
    };
    let sql =
        "SELECT EXISTS (SELECT 1 FROM questions WHERE job_id = ?1 AND run = ?2 AND answer IS NULL)";
    Ok(tx.query_row(sql, params![row.id, super::sql_int(*run)?], |r| r.get(0))?)
}

/// 使用者按〔結束等待〕，不提交。沒有在等、但條件早就到了被額度或開關擋著的，照他按開始走。
fn clear(tx: &Transaction, now: Millis, job: JobId, actor: Actor) -> Result<Applied, StoreError> {
    let row = load(tx, job)?;
    let over = Note::WaitOver {
        why: "you".to_string(),
        job: None,
    };
    let Some(w) = wait_of(tx, job)? else {
        let computed = match program_gate(tx, &row, now)? {
            Gate::Go => pressed_again(tx, now, job),
            Gate::Wait | Gate::Cancelled { .. } => Err(StoreError::Refused(Refusal::NotNow)),
        };
        let applied = checked(tx, now, job, actor, &row, computed)?;
        return finish(tx, now, job, applied);
    };
    if row.place != Place::Paused {
        return resume_questions(tx, now, &row, actor, &w, over);
    }
    let computed = back(tx, now, job, over, true);
    let applied = checked(tx, now, job, actor, &row, computed)?;
    finish(tx, now, job, applied)
}

/// 本來就按過開始、條件也都到了：當成使用者現在按開始。
fn pressed_again(tx: &Transaction, now: Millis, job: JobId) -> Result<Change, StoreError> {
    let mut row = load(tx, job)?;
    row.started = false;
    plan_move(tx, now, &row, &Move::Start)
}

/// 使用者拿掉最後一件要等的、時間也到了（`rearrange.rs`）：同一筆照他按開始走，不看額度。
/// 還要等別的、不在本週、沒按過開始的回 `None`。
pub(super) fn start_if_free(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    by: By,
) -> Result<Option<Applied>, StoreError> {
    let row = load(tx, job)?;
    if program_gate(tx, &row, now)? != Gate::Go {
        return Ok(None);
    }
    let change = pressed_again(tx, now, job);
    let actor = super::actor_of(by, row.version);
    let applied = checked(tx, now, job, actor, &row, change)?;
    finish(tx, now, job, applied).map(Some)
}

/// 回本週、按過開始、照按〔開始〕往下走，接成一份改動。`pressed` 是使用者按的。
fn back(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    over: Note,
    pressed: bool,
) -> Result<Change, StoreError> {
    let mut row = load(tx, job)?;
    (row.place, row.place_since, row.started) = (Place::ThisWeek, now, false);
    let mut c = plan_move(tx, now, &row, &Move::Start)?;
    if !pressed {
        c.notes.retain(|n| *n != Note::StartPressed);
    }
    c.notes.splice(0..0, returned(over));
    Ok(c)
}

fn returned(over: Note) -> [Note; 2] {
    let to = Place::ThisWeek;
    [over, Note::Moved { to }]
}

/// 跟按〔開始〕（`move_job`）寫完接的兩步一樣：照使用者先前的勾過關、剩事都處理完的就結束。
fn finish(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    applied: Applied,
) -> Result<Applied, StoreError> {
    let applied = grant::pass_by_grant(tx, now, job)?.unwrap_or(applied);
    Ok(leftovers::pass_if_settled(tx, now, job)?.unwrap_or(applied))
}

/// 停著等你答題的回來：刪那一列、期限往後推等了多久。題目、狀態都不動，不叫 AI。
fn resume_questions(
    tx: &Transaction,
    now: Millis,
    row: &Loaded,
    actor: Actor,
    w: &WaitRow,
    over: Note,
) -> Result<Applied, StoreError> {
    let applied = checked(tx, now, row.id, actor, row, Ok(unchanged(row, over)))?;
    tx.execute("DELETE FROM waits WHERE job_id = ?1", [row.id])?;
    tx.execute(
        "UPDATE questions SET due_at = due_at + ?2 WHERE job_id = ?1 AND answer IS NULL",
        params![row.id, now.saturating_sub(w.at).max(0)],
    )?;
    Ok(applied)
}

/// 條件怎樣了。「等外部」「等你通知」程式看不出來，一律還沒到。
pub(super) fn met(tx: &Transaction, now: Millis, on: &WaitOn) -> Result<Waited, StoreError> {
    Ok(match on {
        WaitOn::Outside(_) | WaitOn::Notice(_) => Waited::NotYet,
        WaitOn::Date(at) if *at <= now => Waited::Done,
        WaitOn::Date(_) => Waited::NotYet,
        WaitOn::Job(id) => kind_of(tx, *id)?.unwrap_or(Waited::NotYet),
    })
}

/// 巡查說條件到了。在這筆交易重驗，沒到就不收。
fn arrive(tx: &Transaction, now: Millis, job: JobId) -> Result<WaitDone, StoreError> {
    let not_now = || Err(StoreError::Refused(Refusal::NotNow));
    let row = load(tx, job)?;
    let Some(w) = wait_of(tx, job)? else {
        return not_now();
    };
    let gone = match met(tx, now, &w.on)? {
        Waited::NotYet => return not_now(),
        Waited::Done => false,
        Waited::Cancelled => true,
    };
    let over = Note::WaitOver {
        why: if gone { "cancelled" } else { "met" }.to_string(),
        job: w.on.parts().2,
    };
    let applied = |a: Applied| Ok(WaitDone::Applied(Box::new(a)));
    if row.place != Place::Paused {
        return applied(resume_questions(tx, now, &row, Actor::Program, &w, over)?);
    }
    let was = parse_state(&row)?.status;
    if gone {
        let change = match was {
            Status::Pending | Status::Halted { .. } | Status::Ready { .. } => {
                let mut here = load(tx, job)?;
                (here.place, here.place_since, here.started) = (Place::ThisWeek, now, true);
                walk(tx, &here, &Event::AfterCancelled { count: 1 }).map(|w| {
                    let mut c = change_of(&here, w);
                    c.notes.splice(0..0, returned(over));
                    c
                })
            }
            _ => back(tx, now, job, over, false),
        };
        return applied(checked(tx, now, job, Actor::Program, &row, change)?);
    }
    // 先照做，會叫 AI 才問准不准；不准就整段退掉。先做後問，才擋得到「回到關卡、照勾過了、接著叫 AI」這種。
    tx.execute_batch("SAVEPOINT arrive")?;
    let change = back(tx, now, job, over, false);
    let done = checked(tx, now, job, Actor::Program, &row, change)?;
    let done = finish(tx, now, job, done)?;
    let begins = pace::begins(&was, &done.job.status);
    // 統籌工作回來就會叫它的 AI 起來看，一樣要問；它不算用掉一份讀數。
    if (begins || matches!(was, Status::WaitingChildren { .. }))
        && pace::may_start(tx, now)?.is_err()
    {
        tx.execute_batch("ROLLBACK TO arrive; RELEASE arrive")?;
        let at = w.on.parts().1.unwrap_or(now);
        let sql = "UPDATE waits SET met_at = ?2 WHERE job_id = ?1 AND met_at IS NULL";
        let noted = tx.execute(sql, params![job, at])? == 1;
        return Ok(WaitDone::Held { noted });
    }
    if begins {
        pace::took(tx)?;
    }
    tx.execute_batch("RELEASE arrive")?;
    applied(done)
}
