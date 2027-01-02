//! 收到統籌工作底下（`job attach`）：已經開著的工作放到停在開著那一格的統籌工作底下，跟拿出來（`rearrange.rs`）相反。
//! 是 `apply.rs` 的子模組；讀出、比版本號、寫入、兩邊各記一筆走 `rearrange.rs` 的 `rearrange`，這裡放收不收與收進來之後的事。
//!
//! 刻意這樣，改之前先讀：
//! - 收進來只寫四個 `parent_` 欄。狀態、去處、執行、授權、在等誰、誰在等它都不動：跑到一半的不打斷，
//!   先前同意的合併照樣算數（`grant.rs` 的 `agreed` 放過這一筆）。
//! - 上面那件的編號可以比較大（資料檔第 45 版起），會不會繞成一圈、互相等只有這裡擋。
//!   統籌在它底下時，它要等底下的、底下的統籌又要等它，所以也由 `way_to` 擋到，不另寫往上走的檢查。
//! - 統籌工作不收另一件統籌工作：授權與 AI 都只管直接在底下的那一層，多一層使用者會以為管到了。
//! - 編輯器裡的 AI 也能收，但它收進來的，計畫不能由統籌先前的勾代過，不然換個位置就等於替使用者核准。
//!   擋在過關那一刻（`grant.rs` 的 `lead_ticked`），不擋在這裡：之後才走到、或換過步驟表的也要擋到。
//!
//! 每道檢查拿掉，`tests/store_attach.rs` 都有一支會紅。

use super::rearrange::{Hop, Plan, Waits, kind_of, lead_of, parent_of, way_to};
use super::{
    Change, Loaded, Seat, checked, grant, is_upgrade, load, more_under, parse_state, thaw,
    unchanged,
};
use crate::store::writer::lead_seat;
use crate::store::{
    Actor, Applied, By, GrantWhat, JobId, Millis, RearrangeAct, RearrangeWhat, StoreError,
};
use foreman_core::decide::{Note, Status};
use rusqlite::Transaction;

/// 收不收。一項不對就整個不收。
pub(super) fn plan_attach(
    tx: &Transaction,
    row: &Loaded,
    under: JobId,
    act: &RearrangeAct,
) -> Result<Plan, StoreError> {
    let refuse = |why: String| {
        Err(StoreError::RearrangeRefused {
            job: row.id,
            what: RearrangeWhat::Attach,
            why,
        })
    };
    if under == row.id {
        return refuse("不能收到自己底下".to_string());
    }
    if matches!(parse_state(row)?.status, Status::Done | Status::Cancelled) {
        return refuse("它已經結束了".to_string());
    }
    if let (Some(above), _) = parent_of(tx, row.id)? {
        return refuse(held_by(tx, row.id, above, under)?);
    }
    if is_upgrade(tx, row.id)? {
        return refuse("它是步驟表改版的工作，先後由程式排".to_string());
    }
    // 看凍結的表，不看現在停在哪：還沒開始的統籌工作也擋得到。
    if thaw(tx, row)?.0.leads() {
        return refuse(
            "它自己是統籌工作，不能再收到別的統籌底下；要合併兩件，把它底下的一件件搬過去"
                .to_string(),
        );
    }
    if kind_of(tx, under)?.is_none() {
        return refuse(format!("沒有工作 {under}"));
    }
    let seat = match lead_seat(tx, under)? {
        Ok(seat) => seat,
        // 原因那句的「它」是統籌那件，先寫明是哪一件。
        Err(why) => return refuse(format!("工作 {under} 現在不能加底下的工作，{why}")),
    };
    if let Some(way) = way_to(tx, row.id, under)? {
        let hops: Vec<String> = way.iter().map(Hop::shown).collect();
        return refuse(format!(
            "會互相等，永遠不會結束：{}，工作 {under} 又要等底下的都結束",
            hops.join(" → ")
        ));
    }
    let why = act.why.as_str().to_string();
    let own = Note::Attached {
        to: under,
        title: load(tx, under)?.title,
        why: why.clone(),
    };
    let theirs = Note::ChildAttached {
        job: row.id,
        title: row.title.clone(),
        why,
        by_editor: act.editor,
    };
    Ok(Plan {
        change: Change {
            seat: Seat::Under(seat),
            ..unchanged(row, own)
        },
        lead: Some((under, theirs)),
        waits: Waits::default(),
    })
}

/// 已經在 `above` 底下，不能直接收到 `under` 底下的原因。
fn held_by(tx: &Transaction, job: JobId, above: JobId, under: JobId) -> Result<String, StoreError> {
    if above == under {
        return Ok(format!("它本來就在工作 {under} 底下"));
    }
    if lead_of(tx, job)?.is_some() {
        return Ok(format!(
            "它已經在工作 {above} 底下，先拿出來（foreman job detach {job}）"
        ));
    }
    Ok(match parse_state(&load(tx, above)?)?.status {
        Status::WaitingChildren { open: false, .. } => {
            format!("它是照清單一次開好的，工作 {above} 要等整批做完，不能搬走")
        }
        Status::Cancelled => format!("它上面的工作 {above} 已經放棄了，它會跟著放棄"),
        _ => format!("它上面的工作 {above} 已經走過管著它的那一格，不能再搬"),
    })
}

/// 收進勾著〔子線計畫審過就直接做〕的統籌工作：停在核准計畫、審過的，同一筆往下走，跟勾上那一刻同一套規則。
/// 過了的話統籌又多一版，所以重讀它的版本號再回。
pub(super) fn pass_now(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    under: JobId,
    applied: Applied,
) -> Result<(Applied, Option<(JobId, i64)>), StoreError> {
    let passed = grant::pass_one(
        tx,
        now,
        job,
        Some(grant::Passed::Grant(GrantWhat::ChildrenPlan)),
    )?;
    let applied = passed.map_or(applied, |(applied, _)| applied);
    Ok((applied, Some((under, load(tx, under)?.version))))
}

/// 剩下的事換日子（`leftovers.rs` 的 `look_again`）：`old` 掛在統籌工作底下的話，接手的 `new` 也掛上去，兩邊各記一筆。
/// 不搬的話，事情還沒做就默默離開統籌，統籌照樣能結束。`new` 只等日子，等著 `old` 的也已經改等它，所以不會多出互相等。
/// 誰收的照 `old` 算：編輯器裡的 AI 收進來的，換一件接手也不能讓統籌先前的勾代過計畫。
pub(super) fn follow(
    tx: &Transaction,
    now: Millis,
    old: JobId,
    new: JobId,
) -> Result<(), StoreError> {
    let Some(lead) = lead_of(tx, old)? else {
        return Ok(());
    };
    let Ok(seat) = lead_seat(tx, lead)? else {
        return Ok(());
    };
    let row = load(tx, new)?;
    let why = format!("接手工作 {old}，換個日子再看");
    let own = Note::Attached {
        to: lead,
        title: load(tx, lead)?.title,
        why: why.clone(),
    };
    let theirs = Note::ChildAttached {
        job: new,
        title: row.title.clone(),
        why,
        by_editor: grant::editor_put_in(tx, lead, old)?,
    };
    let change = Change {
        seat: Seat::Under(seat),
        ..unchanged(&row, own)
    };
    checked(tx, now, new, Actor::Program, &row, Ok(change))?;
    more_under(tx, now, lead, theirs, By::Program)?;
    Ok(())
}
