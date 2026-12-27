//! 改統籌工作底下的安排：從底下拿出來（`job detach`）。是 `apply.rs` 的子模組，用它讀出、比版本號寫入那幾支。
//!
//! 刻意這樣，改之前先讀：
//! - 檢查、清空、兩邊各記一筆在同一筆交易。跟「放棄統籌工作」不會交錯：放棄先寫，這裡看到它已經放棄、不收；
//!   這裡先寫，巡查列要連帶放棄的那幾件時（`Reader` 用 `parent_job` 查）就沒有它。
//! - 拿出來只清四個 `parent_` 欄。狀態、去處、執行、授權、在等誰、誰在等它都不動：跑到一半的不打斷，
//!   先前同意的合併照樣算數（`grant.rs` 的 `agreed` 放過這一筆）。
//! - 照清單一次開好的不收：上面那件要等整批做完，少一件數字就對不上。
//!
//! 拿掉哪個檢查，`tests/store_rearrange.rs` 的 `what_cannot_be_taken_out_says_why` 對應那列會紅。

use super::{Change, Loaded, actor_of, checked, load, note_on_lead, parse_state, sql_int};
use crate::store::{Applied, JobId, Millis, Rearrange, RearrangeAct, RearrangeWhat, StoreError};
use foreman_core::decide::{Note, Status};
use rusqlite::{Connection, Transaction, TransactionBehavior};

/// 要寫的：這件的改動，與要在上面那件統籌工作記的一筆。
struct Plan {
    change: Change,
    lead: Option<(JobId, Note)>,
}

/// 讀出 → 照 `how` 算 → 比版本號、寫入 → 在統籌工作記一筆 → 提交。任何一步不過，整筆丟掉。
/// 回這件寫完的樣子，與統籌工作的編號、新版本號（發通知用）。
pub(in crate::store) fn rearrange(
    conn: &mut Connection,
    now: Millis,
    act: &RearrangeAct,
) -> Result<(Applied, Option<(JobId, i64)>), StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = load(&tx, act.job)?;
    let planned = match &act.how {
        Rearrange::Detach => plan_detach(&tx, &row, act.why.as_str()),
    };
    let (change, lead) = match planned {
        Ok(p) => (Ok(p.change), p.lead),
        Err(e) => (Err(e), None),
    };
    let applied = checked(&tx, now, act.job, actor_of(act.by, act.seen), &row, change)?;
    let lead = lead
        .map(|(id, note)| note_on_lead(&tx, now, id, note, act.by).map(|v| (id, v)))
        .transpose()?;
    tx.commit()?;
    Ok((applied, lead))
}

/// 只記歷史、其他照原樣的一次寫入。
fn unchanged(row: &Loaded, note: Note) -> Change {
    Change {
        state: None,
        place: row.place,
        place_since: row.place_since,
        started: row.started,
        dropped_reason: None,
        merged_into: None,
        title: None,
        stream: None,
        notes: vec![note],
        effects: Vec::new(),
        close: None,
        fingerprint: None,
        waiting_since: None,
        grasp: None,
        detach: false,
    }
}

fn plan_detach(tx: &Transaction, row: &Loaded, why: &str) -> Result<Plan, StoreError> {
    let refuse = |why: String| {
        Err(StoreError::RearrangeRefused {
            job: row.id,
            what: RearrangeWhat::Detach,
            why,
        })
    };
    if matches!(parse_state(row)?.status, Status::Done | Status::Cancelled) {
        return refuse("它已經結束了".to_string());
    }
    let (parent, run): (Option<JobId>, Option<i64>) = tx.query_row(
        "SELECT parent_job, parent_run FROM jobs WHERE id = ?1",
        [row.id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let Some(parent) = parent else {
        return refuse("它不在哪件工作底下".to_string());
    };
    let above = load(tx, parent)?;
    match parse_state(&above)?.status {
        Status::WaitingChildren {
            run: now,
            open: true,
            ..
        } if Some(sql_int(now)?) == run => {}
        Status::WaitingChildren { open: false, .. } => {
            return refuse(format!(
                "它是照清單一次開好的，工作 {parent} 要等整批做完，不能少一件"
            ));
        }
        Status::Cancelled => {
            return refuse(format!("工作 {parent} 已經放棄了，這件會跟著放棄"));
        }
        _ => {
            return refuse(format!("工作 {parent} 現在沒停在管著它的那一格"));
        }
    }
    let why = why.to_string();
    let own = Note::Detached {
        from: parent,
        title: above.title,
        why: why.clone(),
    };
    Ok(Plan {
        change: Change {
            detach: true,
            ..unchanged(row, own)
        },
        lead: Some((
            parent,
            Note::ChildDetached {
                job: row.id,
                title: row.title.clone(),
                why,
            },
        )),
    })
}
