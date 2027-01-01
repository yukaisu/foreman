//! 改安排：從統籌工作底下拿出來（`job detach`）、改還沒開始的要等誰（`job wait`）。是 `apply.rs` 的子模組，用它讀出、比版本號寫入那幾支（寫資料檔的 SQL 都留在那裡）。
//! 收進統籌工作底下（`job attach`）也從這裡的 `rearrange` 進來，收不收在 `attach.rs`。
//!
//! 刻意這樣，改之前先讀：
//! - 檢查、清空、兩邊各記一筆在同一筆交易。跟「放棄統籌工作」不會交錯：放棄先寫，這裡看到它已經放棄、不收；
//!   這裡先寫，巡查列要連帶放棄的那幾件時（`Reader` 用 `parent_job` 查）就沒有它。
//! - 拿出來只清四個 `parent_` 欄。狀態、去處、執行、授權、在等誰、誰在等它都不動：跑到一半的不打斷，
//!   先前同意的合併照樣算數（`grant.rs` 的 `agreed` 放過這一筆）。
//! - 照清單一次開好的不收：上面那件要等整批做完，少一件數字就對不上。
//!
//! - 先後可以事後改，不會排成互相等只靠這裡的 `way_to` 擋（開工作時加在統籌工作底下的也用它）；
//!   資料檔第 28 版寫的「照樣排不出循環」只對開工作那時成立。
//! - 等過的那件被放棄之後，編輯器裡的 AI、統籌工作的 AI 改完至少要留一件還沒做完的：什麼都不等就會自己開始，等於替使用者核准。
//!   分兩次下時第二次已經是一般排隊，所以還要查歷史（`gone`），不能只看現在的狀態。放著等的那件被放棄的（`waits.rs`）
//!   也查歷史：那一列在停下時就刪了，`job_waits` 裡沒有它。
//!
//! 每道檢查拿掉，`tests/store_rearrange.rs` 都有一支會紅：拿出來那邊，上面已經放棄的是
//! `dropping_the_lead_leaves_it_alone`，其他是 `what_cannot_be_taken_out_says_why`；改要等誰的都叫 `wait_` 開頭。

use super::{
    Change, Loaded, Seat, actor_of, attach, checked, is_upgrade, load, more_under, note_on_lead,
    parse_state, sql_int, unchanged, waits, write_waits,
};
use crate::store::read::{child_busy, waited_kind};
use crate::store::{
    Actor, Applied, By, JobId, Millis, Rearrange, RearrangeAct, RearrangeWhat, StoreError,
};
use foreman_core::decide::{Note, Status, not_started};
use foreman_core::start::Waited;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// 要寫的：這件的改動、要在上面那件統籌工作記的一筆、要等誰的增減（只有改先後時有）。
pub(super) struct Plan {
    pub(super) change: Change,
    pub(super) lead: Option<(JobId, Note)>,
    pub(super) waits: Waits,
}

#[derive(Default)]
pub(super) struct Waits {
    add: Vec<JobId>,
    remove: Vec<JobId>,
}

/// 誰要改先後：等過的被放棄後能不能什麼都不等、沒收時怎麼說、歷史怎麼記都看它。
/// `LeadAi` 只有 `wait_by_lead` 給得出來，從指令送進來的冒充不了。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asker {
    You,
    Editor,
    LeadAi,
}

/// 讀出 → 照 `how` 算 → 比版本號、寫入 → 在統籌工作記一筆 → 提交。任何一步不過，整筆丟掉。
/// 回這件寫完的樣子，與統籌工作的編號、新版本號（發通知用）。
pub(in crate::store) fn rearrange(
    conn: &mut Connection,
    now: Millis,
    act: &RearrangeAct,
) -> Result<(Applied, Option<(JobId, i64)>), StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let done = rearrange_in(&tx, now, act)?;
    tx.commit()?;
    Ok(done)
}

/// 同 `rearrange`，不提交：開指揮線（`lane.rs`）跟「開一件統籌」同一筆。
pub(super) fn rearrange_in(
    tx: &Transaction,
    now: Millis,
    act: &RearrangeAct,
) -> Result<(Applied, Option<(JobId, i64)>), StoreError> {
    let row = load(tx, act.job)?;
    let planned = match &act.how {
        Rearrange::Detach => plan_detach(tx, &row, act.why.as_str()),
        Rearrange::Attach { under } => attach::plan_attach(tx, &row, *under, act),
        Rearrange::Wait { after, not_after } => {
            let asker = if act.editor {
                Asker::Editor
            } else {
                Asker::You
            };
            plan_wait(tx, &row, after, not_after, act.why.as_str(), asker)
        }
    };
    let (change, lead, waits) = match planned {
        Ok(p) => (Ok(p.change), p.lead, p.waits),
        Err(e) => (Err(e), None, Waits::default()),
    };
    let applied = checked(tx, now, act.job, actor_of(act.by, act.seen), &row, change)?;
    write_waits(tx, act.job, &waits.add, &waits.remove)?;
    let tell = match act.how {
        Rearrange::Attach { .. } => more_under,
        Rearrange::Detach | Rearrange::Wait { .. } => note_on_lead,
    };
    let lead = lead
        .map(|(id, note)| tell(tx, now, id, note, act.by).map(|v| (id, v)))
        .transpose()?;
    let (applied, lead) = match act.how {
        Rearrange::Attach { under } => attach::pass_now(tx, now, act.job, under, applied)?,
        // 使用者親手拿掉最後一件要等的，等於按了開始：不看每天額度，不然它停著，畫面又說不出在等什麼。
        // AI 改的照舊由巡查開始、照看額度。拿掉 tests/store_waits.rs「親手拿掉最後一件」會紅。
        Rearrange::Wait { .. } if !act.editor => {
            let started = waits::start_if_free(tx, now, act.job, act.by)?;
            (started.unwrap_or(applied), lead)
        }
        Rearrange::Detach | Rearrange::Wait { .. } => (applied, lead),
    };
    Ok((applied, lead))
}

/// 統籌工作的 AI 改底下一件要等誰：不提交，跟「看完了」同一筆交易。在不在底下由 `lead_waits.rs` 查過了。
pub(super) fn wait_by_lead(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    after: &[JobId],
    not_after: &[JobId],
    why: &str,
) -> Result<(), StoreError> {
    let row = load(tx, job)?;
    let p = plan_wait(tx, &row, after, not_after, why, Asker::LeadAi)?;
    checked(tx, now, job, Actor::Program, &row, Ok(p.change))?;
    write_waits(tx, job, &p.waits.add, &p.waits.remove)?;
    if let Some((lead, note)) = p.lead {
        note_on_lead(tx, now, lead, note, By::Program)?;
    }
    Ok(())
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
    let (parent, run) = parent_of(tx, row.id)?;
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
            return refuse(format!(
                "工作 {parent} 已經放棄了，底下還沒做完的會跟著放棄"
            ));
        }
        _ => {
            return refuse(format!(
                "工作 {parent} 已經走過管著它的那一格，不用再拿出來"
            ));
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
            seat: Seat::Out,
            sub: None,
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
        waits: Waits::default(),
    })
}

/// 掛在哪件底下、那件的哪一次執行。
pub(super) fn parent_of(
    conn: &Connection,
    job: JobId,
) -> Result<(Option<JobId>, Option<i64>), StoreError> {
    let sql = "SELECT parent_job, parent_run FROM jobs WHERE id = ?1";
    Ok(conn.query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))?)
}

/// 改要等誰。一項不對就整個不收。
#[expect(
    clippy::too_many_lines,
    reason = "改要等誰的每一種不行各擋一次，都看改之前與改之後那兩份名單"
)]
fn plan_wait(
    tx: &Transaction,
    row: &Loaded,
    after: &[JobId],
    not_after: &[JobId],
    why: &str,
    asker: Asker,
) -> Result<Plan, StoreError> {
    let refuse = |why: String| {
        Err(StoreError::RearrangeRefused {
            job: row.id,
            what: RearrangeWhat::Wait,
            why,
        })
    };
    let now = parse_state(row)?;
    let Some(pending) = not_started(&now) else {
        return refuse(match now.status {
            Status::Done | Status::Cancelled => "它已經結束了".to_string(),
            _ => "它已經開始做了，還沒開始的才改得了".to_string(),
        });
    };
    if is_upgrade(tx, row.id)? {
        return refuse("它是步驟表改版的工作，先後由程式排".to_string());
    }
    // 同一件給兩次當一次。
    let add: BTreeSet<JobId> = after.iter().copied().collect();
    let remove: BTreeSet<JobId> = not_after.iter().copied().collect();
    if let Some(id) = add.intersection(&remove).next() {
        return refuse(format!("工作 {id} 又要等又要不等，只能選一個"));
    }
    let before = waiting_for(tx, row.id)?;
    let mut left = before.clone();
    for id in &add {
        if *id == row.id {
            return refuse("不能等自己".to_string());
        }
        let kind = kind_of(tx, *id)?.ok_or(StoreError::NoSuchJob(*id))?;
        if kind == Waited::Cancelled {
            return refuse(format!("工作 {id} 已經放棄了，不能等它"));
        }
        if left.insert(*id, kind).is_some() {
            return refuse(format!("它本來就在等工作 {id}"));
        }
    }
    for id in &remove {
        if left.remove(id).is_none() {
            return refuse(format!("它本來就沒在等工作 {id}"));
        }
    }
    let gone = |of: &BTreeMap<JobId, Waited>| -> Vec<JobId> {
        let of = of.iter().filter(|(_, w)| **w == Waited::Cancelled);
        of.map(|(id, _)| *id).collect()
    };
    // 留著的話下一輪又會停下。
    let still = gone(&left);
    if !still.is_empty() {
        let each = |head: &str, sep: &str| {
            let all: Vec<String> = still.iter().map(|id| format!("{head}{id}")).collect();
            all.join(sep)
        };
        let how = match asker {
            Asker::LeadAi => format!("「不等」要加上 {}", each("", "、")),
            Asker::You | Asker::Editor => format!("加上 {}", each("--not-after ", " ")),
        };
        return refuse(format!("要等的還有已經放棄的，一起拿掉才改得了：{how}"));
    }
    // 查全部，不只新加的：停在「要等的被取消」時它原本等的不算在等，別人可能已經排到它後面。
    for id in left.keys() {
        if let Some(way) = way_to(tx, *id, row.id)? {
            let first = Hop {
                from: row.id,
                to: *id,
                under: false,
            };
            let hops: Vec<String> = std::iter::once(&first)
                .chain(&way)
                .map(Hop::shown)
                .collect();
            return refuse(format!("會互相等，永遠不會開始：{}", hops.join(" → ")));
        }
    }
    let lost = gone(&before);
    if asker != Asker::You
        && !left.values().any(|w| *w == Waited::NotYet)
        && (!lost.is_empty() || lost_one_before(tx, row.id)?)
    {
        return refuse(
            "等過的工作被放棄了，至少要留一件還沒做完的；要讓它現在就開始，請使用者本人來下"
                .to_string(),
        );
    }
    let why = why.to_string();
    let by_ai = asker == Asker::LeadAi;
    let (add, remove): (Vec<JobId>, Vec<JobId>) =
        (add.into_iter().collect(), remove.into_iter().collect());
    let own = Note::WaitsChanged {
        added: add.clone(),
        removed: remove.clone(),
        gone: lost,
        why: why.clone(),
        by_ai,
    };
    let lead = lead_of(tx, row.id)?.map(|lead| {
        let note = Note::ChildWaitsChanged {
            job: row.id,
            title: row.title.clone(),
            added: add.clone(),
            removed: remove.clone(),
            why,
            by_ai,
        };
        (lead, note)
    });
    Ok(Plan {
        change: Change {
            state: (pending != now).then_some(pending),
            ..unchanged(row, own)
        },
        lead,
        waits: Waits { add, remove },
    })
}

/// 這件現在管著它的統籌工作：停在開著的那一格，而且是同一次執行。
/// 授權代過計畫（`grant.rs` 的 `lead_ticked`）也問這一支。
pub(super) fn lead_of(conn: &Connection, job: JobId) -> Result<Option<JobId>, StoreError> {
    let (Some(parent), run) = parent_of(conn, job)? else {
        return Ok(None);
    };
    Ok(match parse_state(&load(conn, parent)?)?.status {
        Status::WaitingChildren {
            run: now,
            open: true,
            ..
        } if Some(sql_int(now)?) == run => Some(parent),
        _ => None,
    })
}

/// 一件工作拿來等的話算怎樣；沒有這件是 `None`。
pub(super) fn kind_of(tx: &Transaction, job: JobId) -> Result<Option<Waited>, StoreError> {
    let sql = format!("SELECT {} FROM jobs WHERE id = ?1", waited_kind("jobs"));
    let kind: Option<Option<String>> = tx.query_row(&sql, [job], |r| r.get(0)).optional()?;
    Ok(kind.map(|k| Waited::from_kind(k.as_deref())))
}

/// 這件現在要等的，各自怎樣。
fn waiting_for(tx: &Transaction, job: JobId) -> Result<BTreeMap<JobId, Waited>, StoreError> {
    let sql = format!(
        "SELECT w.waits_for, {} FROM job_waits w JOIN jobs j ON j.id = w.waits_for WHERE w.job_id = ?1",
        waited_kind("j")
    );
    let mut stmt = tx.prepare(&sql)?;
    let rows = stmt.query_map([job], |r| {
        let kind: Option<String> = r.get(1)?;
        Ok((r.get(0)?, Waited::from_kind(kind.as_deref())))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 之前改先後時拿掉過已經放棄的，或放著等的那件被放棄過。
fn lost_one_before(tx: &Transaction, job: JobId) -> Result<bool, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM history WHERE job_id = ?1 \
         AND ((kind = 'waits_changed' AND json_array_length(note, '$.gone') > 0) \
           OR (kind = 'wait_over' AND json_extract(note, '$.why') = 'cancelled')))";
    Ok(tx.query_row(sql, [job], |r| r.get(0))?)
}

/// 「`from` 要等 `to`」。`under`：`to` 是 `from` 底下的，要等它結束。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::store) struct Hop {
    from: JobId,
    to: JobId,
    under: bool,
}

impl Hop {
    pub(super) fn shown(&self) -> String {
        let Hop { from, to, under } = self;
        if *under {
            format!("工作 {from} 要等底下的工作 {to} 結束")
        } else {
            format!("工作 {from} 要等工作 {to} 做完")
        }
    }
}

/// `from` 會不會等到 `target`：會的話回最短的那條路（同一件是空的一路），不會是 `None`。
/// 往外找的三種邊：還沒開始的等它要等的；放著等另一件的（不管做到哪）等那件；停在子工作格的等這一次執行底下還沒結束的
/// （所以從 `target` 的上層往下就會走到 `target`）。走過的不再走，繞圈也跑得完。
pub(in crate::store) fn way_to(
    tx: &Transaction,
    from: JobId,
    target: JobId,
) -> Result<Option<Vec<Hop>>, StoreError> {
    let sql = format!(
        "SELECT w.waits_for, 0 FROM jobs j JOIN job_waits w ON w.job_id = j.id \
           WHERE j.id = ?1 AND j.status = 'pending' UNION ALL \
         SELECT on_job, 0 FROM waits WHERE job_id = ?1 AND on_job IS NOT NULL UNION ALL \
         SELECT c.id, 1 FROM jobs p JOIN jobs c ON c.parent_job = p.id AND c.parent_run = p.run AND {} \
           WHERE p.id = ?1 AND p.status = 'waiting_children' ORDER BY 1",
        child_busy("c")
    );
    let mut stmt = tx.prepare(&sql)?;
    // 每件是從哪一步走到的。
    let mut came: BTreeMap<JobId, Option<Hop>> = BTreeMap::from([(from, None)]);
    let mut next = VecDeque::from([from]);
    while let Some(at) = next.pop_front() {
        if at == target {
            let mut way = Vec::new();
            let mut here = at;
            while let Some(Some(hop)) = came.get(&here) {
                way.push(*hop);
                here = hop.from;
            }
            way.reverse();
            return Ok(Some(way));
        }
        let hops = stmt.query_map([at], |r| {
            Ok(Hop {
                from: at,
                to: r.get(0)?,
                under: r.get(1)?,
            })
        })?;
        for hop in hops {
            let hop = hop?;
            if let std::collections::btree_map::Entry::Vacant(e) = came.entry(hop.to) {
                e.insert(Some(hop));
                next.push_back(hop.to);
            }
        }
    }
    Ok(None)
}
