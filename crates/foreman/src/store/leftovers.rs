//! 合併後剩下的事：存下 AI 交的清單、一件一件收掉、收完讓停在收尾的工作自己結束。
//!
//! 刻意這樣，改之前先讀：
//! - 只存步驟表寫了 `gives = ["leftovers"]` 那一格交的（`save` 再查一次表）：交件表格每個 AI 格共用，
//!   別的流程順手多填的話，存了就會讓工作結束不了、又沒有收尾那關可以處理。
//! - AI 說「過期」「重複」的照收（劃掉的都印在 `job show`，看得到理由）；說「有人在做」要寫是哪件，程式查那件
//!   真的在做（`busy_sql`）才劃掉，查不過就留著並寫原因。拿 47 件真的剩事試過，兩個 AI 都把同一件沒人做的事當成有人在做。
//! - 「還有沒處理的就不能結束」不擋在這裡，擋在 `apply.rs` 的 `write`：改狀態的每條路都經過它。
//! - 沒有清單紀錄的（換版過來才會）不自己過：不知道有沒有剩，要人看過再核准。

use super::*;
use crate::store::read::{busy_sql, wrapping};
use crate::store::said::SaidLeftover;
use crate::store::{SettleAct, SettleHow, Settled, WrapUp};
use foreman_core::said::LEFTOVERS;
use foreman_core::table::{Body, Step, WRAP_UP};

/// 同一格重做時，前一份還沒處理的怎麼收的。`job show` 照印。
const REPLACED: &str = "這一格重做，換成新的一份";

/// 這件還有幾件沒處理。
pub(in crate::store) fn open_count(conn: &Connection, job: JobId) -> Result<i64, StoreError> {
    let sql = "SELECT count(*) FROM leftovers WHERE job_id = ?1 AND state = 'open'";
    Ok(conn.query_row(sql, [job], |r| r.get(0))?)
}

/// 停在收尾的工作現在怎樣：沒交過清單，或還有幾件。
pub(in crate::store) fn wrap_up(conn: &Connection, job: JobId) -> Result<WrapUp, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM leftover_lists WHERE job_id = ?1)";
    let listed: bool = conn.query_row(sql, [job], |r| r.get(0))?;
    let open = open_count(conn, job)?;
    Ok(if listed || open > 0 {
        WrapUp::Open(open)
    } else {
        WrapUp::NoList
    })
}

/// 這一格交不交剩下的事。
pub(super) fn gives(step: &Step) -> bool {
    matches!(&step.body, Body::Ai { gives, .. } if gives.iter().any(|g| g == LEFTOVERS))
}

/// 換去的那一版沒有收尾關卡、又還有沒處理的：回幾件（不准換）。准換過去的話，最後一格的結果會一直被 `write` 拒，沒有出口。
pub(super) fn stuck_on(
    tx: &Transaction,
    job: JobId,
    to: &Table,
) -> Result<Option<i64>, StoreError> {
    let wraps = |s: &Step| matches!(&s.body, Body::Gate { ask: Some(a), .. } if a == WRAP_UP);
    if to.steps.iter().any(wraps) {
        return Ok(None);
    }
    Ok(Some(open_count(tx, job)?).filter(|n| *n > 0))
}

/// 存第 `run` 次執行交的清單（跟收下結果同一筆交易）。`list` 是 `None` 是沒交：說「過」的整筆拒絕（工人會先請它補，
/// 這裡是底線），不過的什麼都不寫。較早那幾次還沒處理的先劃掉，換成這一份。
pub(super) fn save(
    tx: &Transaction,
    now: Millis,
    (job, run): (JobId, i64),
    passed: bool,
    list: Option<&[SaidLeftover]>,
) -> Result<(), StoreError> {
    let Some(list) = list else {
        return if passed {
            let why = format!("工作 {job} 第 {run} 次執行說過了，卻沒交剩下的事：不收");
            Err(StoreError::Db(why))
        } else {
            Ok(())
        };
    };
    tx.execute(
        "INSERT INTO leftover_lists (job_id, run, at) VALUES (?1, ?2, ?3)",
        params![job, run, now],
    )?;
    tx.execute(
        "UPDATE leftovers SET state = 'dropped', how = ?1, actor = 'program', settled_at = ?2 \
         WHERE job_id = ?3 AND state = 'open'",
        params![REPLACED, now, job],
    )?;
    for (n, x) in (1i64..).zip(list) {
        let doubt = match x.drop_as.as_deref() {
            Some("taken") if x.kind == "drop" => doubt(tx, job, x.by_job)?,
            _ => None,
        };
        let dropped = x.kind == "drop" && doubt.is_none();
        tx.execute(
            "INSERT INTO leftovers (job_id, run, n, what, why, kind, kind_why, advice, drop_as, by_job, \
             doubt, state, how, actor, at, settled_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                job,
                run,
                n,
                x.what,
                x.why,
                x.kind,
                x.kind_why,
                x.advice,
                x.drop_as,
                x.by_job,
                doubt,
                if dropped { "dropped" } else { "open" },
                dropped.then_some(&x.kind_why),
                dropped.then_some(By::Program.as_str()),
                now,
                dropped.then_some(now)
            ],
        )?;
    }
    Ok(())
}

/// AI 說工作 `by` 在做這件事：查得過回 `None`，查不過回原因（給人看）。
fn doubt(tx: &Transaction, job: JobId, by: Option<JobId>) -> Result<Option<String>, StoreError> {
    let Some(by) = by else {
        return Ok(Some("沒寫是哪件工作在做".to_string()));
    };
    if by == job {
        return Ok(Some(format!("寫的工作 {by} 就是這件自己")));
    }
    let sql = format!(
        "SELECT project = (SELECT project FROM jobs WHERE id = ?2), {busy}, \
         status IN ('done', 'cancelled'), {wrap} FROM jobs WHERE id = ?1",
        busy = busy_sql("jobs"),
        wrap = wrapping("jobs")
    );
    let found: Option<(bool, bool, Option<bool>, bool)> = tx
        .query_row(&sql, [by, job], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    Ok(match found {
        None => Some(format!("沒有工作 {by}")),
        Some((false, ..)) => Some(format!("工作 {by} 是別的專案的")),
        Some((_, true, ..)) => None,
        Some((.., Some(true), _)) => Some(format!("工作 {by} 已經結束了")),
        Some((.., true)) => Some(format!("工作 {by} 的程式也合併完了，只剩收尾")),
        Some(_) => Some(format!("工作 {by} 現在沒在做（不在本週，或還沒按開始）")),
    })
}

/// 收掉一件：做完、劃掉、變成另一件工作。最後一件收掉的那一刻，停在收尾的工作同一筆寫入自己結束。
pub(in crate::store) fn settle(
    conn: &mut Connection,
    now: Millis,
    act: &SettleAct,
) -> Result<Settled, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let item = act.item;
    let job: Option<JobId> = tx
        .query_row("SELECT job_id FROM leftovers WHERE id = ?1", [item], |r| {
            r.get(0)
        })
        .optional()?;
    let job = job.ok_or(StoreError::NoSuchLeftover(item))?;
    let (state, how, became) = match &act.how {
        SettleHow::Job { id } => {
            job_target(&tx, item, job, *id)?;
            ("job", None, Some(*id))
        }
        // 做完、劃掉是人的判斷；程式只會把它開成工作。
        _ if act.by == By::Program => {
            return Err(StoreError::BadLeftover {
                item,
                detail: "程式只能把它變成一件工作".to_string(),
            });
        }
        SettleHow::Done { how } => ("done", Some(how.as_str()), None),
        SettleHow::Dropped { why } => ("dropped", Some(why.as_str()), None),
    };
    let hit = tx.execute(
        "UPDATE leftovers SET state = ?1, how = ?2, became_job = ?3, said = ?4, actor = ?5, \
         settled_at = ?6 WHERE id = ?7 AND state = 'open'",
        params![
            state,
            how,
            became,
            act.said.as_ref().map(Words::as_str),
            act.by.as_str(),
            now,
            item
        ],
    )?;
    if hit != 1 {
        return Err(StoreError::LeftoverSettled(item));
    }
    let applied = pass_if_settled(&tx, now, job)?;
    let version = match &applied {
        Some(a) => a.version,
        None => load(&tx, job)?.version,
    };
    let left = open_count(&tx, job)?;
    tx.commit()?;
    Ok(Settled {
        job,
        version,
        left,
        applied,
    })
}

/// 變成的那件工作要存在、不是來源這件、沒被放棄。
fn job_target(tx: &Transaction, item: i64, job: JobId, to: JobId) -> Result<(), StoreError> {
    let sql = "SELECT place FROM jobs WHERE id = ?1";
    let place: Option<String> = tx.query_row(sql, [to], |r| r.get(0)).optional()?;
    let place = place.ok_or(StoreError::NoSuchJob(to))?;
    let detail = if to == job {
        format!("工作 {to} 就是它自己的來源")
    } else if parse_place(&place)? == Place::Dropped {
        format!("工作 {to} 已經放棄了")
    } else {
        return Ok(());
    };
    Err(StoreError::BadLeftover { item, detail })
}

/// 停在收尾、能往下走（在本週、按過開始）、交過清單、沒有沒處理的：同一筆交易由程式核准，工作結束。
/// 回寫完的樣子；沒過回 `None`（什麼都沒寫）。寫法同 `grant.rs` 的 `pass_by_grant`。
/// 不在本週的先不過：做完的工作移不動，在「以後」變做完的，每週收工也管不到。
pub(super) fn pass_if_settled(
    tx: &Transaction,
    now: Millis,
    job: JobId,
) -> Result<Option<Applied>, StoreError> {
    let row = load(tx, job)?;
    let Ok(state) = parse_state(&row) else {
        return Ok(None);
    };
    let Status::WaitingYou {
        step,
        run,
        why: Why::WrapUp,
    } = state.status
    else {
        return Ok(None);
    };
    if !place::may_go(row.place, row.started) || wrap_up(tx, job)? != WrapUp::Open(0) {
        return Ok(None);
    }
    let mut computed = match walk(tx, &row, &Event::Approve { run }) {
        Ok(w) => change_of(&row, w),
        Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => return Err(e),
        // 讀不出表：不過，留著給人看。
        Err(_) => return Ok(None),
    };
    computed.notes.insert(0, Note::WrapUpPassed { step });
    checked(tx, now, job, Actor::Program, &row, Ok(computed)).map(Some)
}
