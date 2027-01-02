//! 已結束的工作重新開啟：從沒開始過就放棄的接回原本那件，其他的照原本的另開一件。整段是一筆交易，先比版本號。
//! 是 `apply.rs` 的子模組；開工作走 `writer.rs` 的 `insert_job_in`、歷史走 `record`，這裡放收不收與接回的寫入。
//!
//! 刻意這樣，改之前先讀：
//! - 開始過的不接回：資料夾與 PR 在結束時收掉了，接回去只會停在少了東西的那一格。所以另開，原本那件一個字都不改。
//! - 接回自己下 UPDATE，不走 `apply.rs` 的 `write`：那句的 `dropped_reason` 是「沒給就留著」，清不掉。
//!   去處、狀態、原因對不對得上，資料檔的觸發器照樣擋。
//! - 收尾那一列（`tidies`）不動：巡查看到這件不再是放棄，自己標 `skipped`。沒開始過的本來就沒有東西可收。
//! - 連按兩下：接回的靠版本號；另開的那種原本那件版本不變，靠 `opened_before` 找先前另開、還沒開始的那件。
//!   只認歷史記著 `Reopened` 的：`came_from` 是開工作時收得到的一格，之後別種開法也可能填。
//! - 從剩下的事變來的，那件剩事要改指到現在做它的這件（接回的是自己，另開的是新的那件），不然同一件事兩份。
//!   網頁放棄時那件剩事會記成不用做、跟這件斷開，資料檔沒有另存一份關係，所以照 `open_fix` 寫進說明的那句認回來
//!   （說明之後可以改，拿開工作時寫的比，`brief.rs` 的 `first_brief`）。
//!   使用者自己登記成這件的（說明不是那句）這時認不回來，那件剩事照舊留著「不用做」。
//! - 重新開啟做完的不動剩下的事：那件事做過了，不在清單上。從它另開的那件放棄了再開，也一樣照開。
//! - 小事湊成的一批：放棄時裡面的放回清單了，重新開啟只接還沒人做的，說明跟著重寫（`chores.rs` 的 `again`）；
//!   做完的一批重開是整批重來，說明照抄。
//! - 放棄時還在等的，等待一起放回（`waits.rs` 的 `put_back`）；條件已經過了就只回「暫停」，不當場自己開始。
//! - 接回原本那件的不補主線：空白的照舊空白，這裡不是開新工作。
//! - 每日整理開的，同一則只留一件（`digest.rs` 的 `elsewhere`、`carry`）。
//! - 接回的那件放棄前標的優先同一筆清掉：不然一接回就插到別件前面。
//!
//! 每道檢查拿掉都有測試會紅：等待的在 `tests/store_waits.rs`，每日整理的在 `tests/digest.rs`，小事湊成一批的在 `tests/leftovers_reopen.rs`，優先的在 `tests/store_web_marks.rs`，其他在 `tests/store_reopen.rs`。

use super::brief::first_brief;
use super::leftovers::{GAVE_UP, settle_in};
use super::rearrange::{Hop, lead_of, way_to};
use super::*;
use crate::store::read::LATEST;
use crate::store::{ReopenAct, Reopened, Reopening, SettleAct, SettleHow};
use foreman_core::table::FactSource;

/// 沒寫成的兩種：不收（原因給人看）、出錯。兩種都丟掉整筆交易。改選另開（`repick_later.rs`）也用這兩種。
pub(super) enum Stop {
    No(String),
    Failed(StoreError),
}

impl<E: Into<StoreError>> From<E> for Stop {
    fn from(e: E) -> Stop {
        match e.into() {
            // 這件自己讀不出來、照現在的規則開不成：原文就是原因。
            e @ (StoreError::BadState { .. }
            | StoreError::BadSnapshot(_)
            | StoreError::NoSuchSnapshot(_)
            | StoreError::BadGiven(_)
            | StoreError::OldTable(_)
            | StoreError::EmptyProject
            | StoreError::ProjectNotReady { .. }
            | StoreError::NoMainline { .. }
            | StoreError::BadLeftover { .. }) => Stop::No(e.to_string()),
            e => Stop::Failed(e),
        }
    }
}

/// 重抄要的、`Loaded` 沒有的那幾欄。
pub(super) struct Kept {
    project: String,
    purpose: Option<String>,
    about: Option<String>,
    risk_why: Option<String>,
    know: Option<String>,
    depth: Option<String>,
    work_type: Option<String>,
    dropped_reason: Option<String>,
    merged_into: Option<JobId>,
}

/// 這幾件裡已經結束、畫面上給〔重新開啟〕的。收不收的正本在 `reopen_in`；這裡少看的（專案還不能開、
/// 步驟表多要一項資料、剩下的事已經處理掉）要按了才知道，按了會寫原因。
pub(in crate::store) fn offered(
    conn: &Connection,
    ids: &[JobId],
) -> Result<Vec<JobId>, StoreError> {
    let sql = "SELECT id, fingerprint FROM jobs WHERE status IN ('done', 'cancelled') AND merged_into IS NULL \
         AND id NOT IN (SELECT job_id FROM upgrades) AND id IN (SELECT value FROM json_each(?1))";
    let ids = serde_json::to_string(ids).map_err(json_error)?;
    let mut stmt = conn.prepare(sql)?;
    let found = stmt
        .query_map([ids], |r| {
            Ok((r.get::<_, JobId>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    // 很多件用同一版的表，每版只讀一次。
    let mut may: BTreeMap<String, bool> = BTreeMap::new();
    let mut out = Vec::new();
    for (id, fingerprint) in found {
        let ok = match may.get(&fingerprint) {
            Some(ok) => *ok,
            None => {
                let ok = match frozen(conn, &fingerprint) {
                    Ok(f) => !f.table.leads(),
                    Err(StoreError::BadSnapshot(_) | StoreError::NoSuchSnapshot(_)) => false,
                    Err(e) => return Err(e),
                };
                may.insert(fingerprint, ok);
                ok
            }
        };
        if ok {
            out.push(id);
        }
    }
    Ok(out)
}

pub(in crate::store) fn reopen(
    conn: &mut Connection,
    now: Millis,
    act: &ReopenAct,
) -> Result<Reopening, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    match reopen_in(&tx, now, act) {
        Ok(done) => {
            tx.commit()?;
            Ok(Reopening::Done(done))
        }
        Err(Stop::No(why)) => Ok(Reopening::Refused(why)),
        Err(Stop::Failed(e)) => Err(e),
    }
}

fn reopen_in(tx: &Transaction, now: Millis, act: &ReopenAct) -> Result<Reopened, Stop> {
    let row = load(tx, act.job)?;
    if let Some(seen) = act.actor.seen().filter(|seen| *seen != row.version) {
        return Err(Stop::Failed(StoreError::Stale {
            job: row.id,
            current: row.version,
            seen,
        }));
    }
    let job = parse_state(&row)?;
    if !matches!(job.status, Status::Done | Status::Cancelled) {
        return Err(Stop::Failed(StoreError::Refused(Refusal::NotNow)));
    }
    let kept = kept(tx, row.id)?;
    // 先查不用讀步驟表的兩道，再讀凍結的表查統籌：讀不出來的工作照樣先回「已經併進」。
    if let Some(no) = blocked(tx, row.id, &kept)? {
        return Err(Stop::No(no.reopen_why()));
    }
    let table = frozen(tx, &row.fingerprint)?.table;
    if table.leads() {
        return Err(Stop::No(NoCopy::Leads.reopen_why()));
    }
    match never_began(tx, row.id, &job)? {
        Some(from) => take_up(tx, now, act, &row, job, from, &kept),
        None => open_copy(tx, now, act, &row, &job, &table.name, &kept),
    }
}

/// 讀 `Kept` 那幾欄。
pub(super) fn kept(tx: &Connection, id: JobId) -> Result<Kept, StoreError> {
    let sql = "SELECT project, purpose, about, risk_why, know, depth, work_type, dropped_reason, merged_into \
         FROM jobs WHERE id = ?1";
    Ok(tx.query_row(sql, [id], |r| {
        Ok(Kept {
            project: r.get(0)?,
            purpose: r.get(1)?,
            about: r.get(2)?,
            risk_why: r.get(3)?,
            know: r.get(4)?,
            depth: r.get(5)?,
            work_type: r.get(6)?,
            dropped_reason: r.get(7)?,
            merged_into: r.get(8)?,
        })
    })?)
}

/// 結束了的工作不能照它另開一件的三種（〔重新開啟〕與合併後改選另開共用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NoCopy {
    /// 已經併進那件。
    MergedInto(JobId),
    /// 步驟表改版開的：要不要再開由程式決定。
    Upgrade,
    /// 統籌工作。
    Leads,
}

impl NoCopy {
    /// 〔重新開啟〕寫的原因。
    fn reopen_why(self) -> String {
        match self {
            NoCopy::MergedInto(into) => format!("已併入 #{into}"),
            NoCopy::Upgrade => "此為步驟表更新工作，是否重新開啟由系統決定".to_string(),
            NoCopy::Leads => "統籌工作結束後無法重新開啟，如需繼續請另建工作".to_string(),
        }
    }

    /// 改選另開寫的原因（`picks::where_to` 只收固定的句子）。
    pub(super) fn repick_why(self) -> &'static str {
        match self {
            NoCopy::MergedInto(_) => "此工作已併入其他工作，請至該工作修改",
            NoCopy::Upgrade => "此為步驟表更新工作，變更選項不會另建工作",
            NoCopy::Leads => "統籌工作變更選項不會另建工作，如需繼續請另建工作",
        }
    }
}

/// 照 `id` 另開一件之前要過的三道擋：併進別件、步驟表改版的工作、統籌工作。`table` 是那件凍結的步驟表。只讀。
pub(super) fn copyable(
    tx: &Connection,
    id: JobId,
    kept: &Kept,
    table: &Table,
) -> Result<Option<NoCopy>, StoreError> {
    if let Some(no) = blocked(tx, id, kept)? {
        return Ok(Some(no));
    }
    Ok(table.leads().then_some(NoCopy::Leads))
}

/// 三道擋裡不用讀步驟表的兩道：併進別件、步驟表改版的工作。只讀。
fn blocked(tx: &Connection, id: JobId, kept: &Kept) -> Result<Option<NoCopy>, StoreError> {
    if let Some(into) = kept.merged_into {
        return Ok(Some(NoCopy::MergedInto(into)));
    }
    Ok(is_upgrade(tx, id)?.then_some(NoCopy::Upgrade))
}

/// 從沒開始過就放棄的：回放棄前的去處。看最後一次放棄記的狀態，加上一格都沒進過。
/// 要等的那件被放棄而停下等你的也算：停下時發過一個執行編號，所以不看 `last_run`，也不歸零，編號才不會重用。
pub(super) fn never_began(
    tx: &Transaction,
    id: JobId,
    job: &Job,
) -> Result<Option<Place>, StoreError> {
    if job.status != Status::Cancelled || !job.entries.is_empty() {
        return Ok(None);
    }
    let sql =
        "SELECT note FROM history WHERE job_id = ?1 AND kind = 'dropped' ORDER BY seq DESC LIMIT 1";
    let note: Option<String> = tx.query_row(sql, [id], |r| r.get(0)).optional()?;
    let note = note.map(|n| serde_json::from_str(&n)).transpose();
    Ok(match note.map_err(json_error)? {
        Some(Note::Dropped {
            from,
            was:
                Status::Pending
                | Status::WaitingYou {
                    why: Why::AfterCancelled { was: None, .. },
                    ..
                },
            ..
        }) => Some(from),
        _ => None,
    })
}

/// 接回原本那件：等著開始、放回 `to`，要再按一次〔開始〕。牽連到的（剩下的事、上面那件、互相等）同一筆處理。
fn take_up(
    tx: &Transaction,
    now: Millis,
    act: &ReopenAct,
    row: &Loaded,
    mut job: Job,
    to: Place,
    kept: &Kept,
) -> Result<Reopened, Stop> {
    let by = act.actor.by();
    one_per_item(tx, row.id)?;
    let whole = redone(tx, row.id)?;
    let again = chores::again(tx, row.id, &row.title, true, whole)?.map_err(Stop::No)?;
    job.status = Status::Pending;
    let left = let_go(tx, row.id)?;
    let seat = match left {
        Some(_) => {
            "parent_job = NULL, parent_step = NULL, parent_run = NULL, parent_index = NULL, "
        }
        None => "",
    };
    let sql = format!(
        "UPDATE jobs SET state = ?1, waiting_since = NULL, place = ?2, place_since = ?3, started = 0, \
         dropped_reason = NULL, title = coalesce(?6, title), purpose = coalesce(?8, purpose), \
         about = coalesce(?7, about), {seat}version = version + 1, updated_at = ?3 WHERE id = ?4 AND version = ?5"
    );
    let state = serde_json::to_string(&job).map_err(json_error)?;
    tx.execute(
        &sql,
        params![
            state,
            to.as_str(),
            now,
            row.id,
            row.version,
            again.title,
            again.about,
            again.purpose
        ],
    )?;
    chores::taken_up(tx, now, row.id, &again)?;
    // 放棄前標的優先不帶回來：接回來要重按〔開始〕，不該一開始就插到別件前面。
    tx.execute("DELETE FROM priority WHERE job_id = ?1", [row.id])?;
    let version = row.version + 1;
    let mut notes = vec![Note::Reopened {
        to,
        from: None,
        left,
    }];
    // 寫在 `Reopened` 後面：再放棄、再接回時才認得這次放回的，不會認成更早的。
    if to == Place::Paused {
        notes.extend(waits::put_back(tx, now, row.id)?);
    }
    let trail = Trail {
        notes: &notes,
        effects: &[],
        close: &[],
    };
    record(tx, row.id, version, now, by, &trail)?;
    prevent::taken_up(tx, row.id)?;
    // 放棄的期間它等的那幾件可能改成在等它了（那時不算在等，所以改得成）。
    let mut stmt = tx.prepare("SELECT waits_for FROM job_waits WHERE job_id = ?1")?;
    let mut after = stmt
        .query_map([row.id], |r| r.get(0))?
        .collect::<Result<Vec<JobId>, _>>()?;
    after.extend(waits::wait_of(tx, row.id)?.and_then(|w| w.on.parts().2));
    for id in after {
        if let Some(way) = way_to(tx, id, row.id)? {
            let hops: Vec<String> = way.iter().map(Hop::shown).collect();
            return Err(Stop::No(format!(
                "此工作需等待工作 {id}，重新開啟會造成互相等待而無法開始：{}",
                hops.join(" → ")
            )));
        }
    }
    let mut wrote = vec![(row.id, version)];
    wrote.extend(point_back(tx, now, row.id, row.id, kept)?);
    if let Some(lead) = lead_of(tx, row.id)? {
        wrote.push((lead, tell_lead(tx, now, lead, row, by)?));
    }
    Ok(Reopened {
        job: row.id,
        version,
        wrote,
    })
}

/// 上面那件已經不管它（結束了、走過那一格、讀不出來）就回那件，要從底下拿掉；沒有上層、還管著的是 `None`。
fn let_go(tx: &Transaction, job: JobId) -> Result<Option<JobId>, StoreError> {
    let (Some(above), run) = rearrange::parent_of(tx, job)? else {
        return Ok(None);
    };
    let status = match parse_state(&load(tx, above)?) {
        Ok(above) => Some(above.status),
        Err(StoreError::BadState { .. }) => None,
        Err(e) => return Err(e),
    };
    let waiting = match status {
        Some(Status::WaitingChildren { run, .. }) => Some(sql_int(run)?),
        _ => None,
    };
    Ok((waiting.is_none() || waiting != run).then_some(above))
}

/// 還管著它的統籌工作：記一筆，並把它從「看過它結束了」拿掉，不然它真的做完時統籌的 AI 不會被叫起來看。
/// 誰收進來的照原本的算：編輯器裡的 AI 收的，不能因為這一筆就讓統籌先前的勾代過計畫。
fn tell_lead(
    tx: &Transaction,
    now: Millis,
    lead: JobId,
    row: &Loaded,
    by: By,
) -> Result<i64, StoreError> {
    let above = load(tx, lead)?;
    let mut state = parse_state(&above)?;
    state.wake.seen.ended.remove(&row.id);
    state.wake.seen.all_done = false;
    let note = Note::ChildAttached {
        job: row.id,
        title: row.title.clone(),
        why: "它本來就在底下，放棄後又重新開啟".to_string(),
        by_editor: grant::editor_put_in(tx, lead, row.id)?,
    };
    let change = change_state(&above, state, note);
    let actor = actor_of(by, above.version);
    let version = checked(tx, now, lead, actor, &above, Ok(change))?.version;
    // 理由同 `more_under`：底下又有一件沒結束。
    tx.execute("DELETE FROM snoozes WHERE job_id = ?1", [lead])?;
    Ok(version)
}

/// 每日整理的同一則已經另外開了一件，就不再多一件。
fn one_per_item(tx: &Transaction, job: JobId) -> Result<(), Stop> {
    match digest::elsewhere(tx, job)? {
        Some((id, title)) => Err(Stop::No(format!(
            "此工作由每日整理的項目建立，該項目已另建為工作 {id}「{title}」"
        ))),
        None => Ok(()),
    }
}

/// 從剩下的事變來的 `job`：那幾件剩事改指到 `to`（接回的是自己，另開的是新的那件），不然清單上一份、這裡一份。
/// 已經被別的處理掉就不收。回剩下它的那幾件工作與版本號；不是這樣來的、已經指著 `to` 的是空的。
fn point_back(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    to: JobId,
    kept: &Kept,
) -> Result<Vec<(JobId, i64)>, Stop> {
    let mut wrote = BTreeMap::new();
    for (item, by) in came_from_items(tx, job, to, kept)? {
        let act = SettleAct {
            item,
            how: SettleHow::Job { id: to },
            said: None,
            by,
        };
        let settled = settle_in(tx, now, &act, "state <> 'done'")?;
        wrote.insert(settled.job, settled.version);
    }
    Ok(wrote.into_iter().collect())
}

/// 要改指的剩事，與改指時記成誰收的：程式收的那種，之後還要自動換日子、免按〔開始〕（`leftovers.rs`）。
fn came_from_items(
    tx: &Transaction,
    job: JobId,
    to: JobId,
    kept: &Kept,
) -> Result<Vec<(i64, By)>, Stop> {
    // 還指著它的：誰收的照那一列自己的，使用者登記的不能變成程式收的。
    let mut stmt =
        tx.prepare("SELECT id, actor FROM leftovers WHERE became_job = ?1 ORDER BY id")?;
    let still = stmt
        .query_map([job], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?)))?
        .collect::<Result<Vec<(i64, Option<String>)>, _>>()?;
    let by = |a: &Option<String>| a.as_deref().and_then(By::parse).unwrap_or(By::Web);
    let mut items: Vec<(i64, By)> = match job == to {
        true => Vec::new(),
        false => still.iter().map(|(id, a)| (*id, by(a))).collect(),
    };
    // 它原本那件剩事：不在上面的話（交給別件、做完、不用做了）另外查，只看還指著它的會漏掉、又變兩份。
    let sql = format!(
        "SELECT l.id, l.what, l.state, l.how, l.became_job, l.id IN (SELECT id FROM leftovers WHERE {GAVE_UP}) \
         FROM leftovers l WHERE instr(?1, '工作 ' || l.job_id || '「') = 1 AND {LATEST} ORDER BY l.id DESC"
    );
    type Found = (i64, String, String, Option<String>, Option<JobId>, bool);
    let mut stmt = tx.prepare(&sql)?;
    // 說明、目標可能改過：拿最原本那件開的時候寫的去比，不然認不出它是哪件剩下的事變來的。
    let line = opened_from(tx, job)?;
    let first = first_brief(tx, line.last().copied().unwrap_or(job))?;
    let about = first.about.as_deref().unwrap_or_default();
    let all = stmt
        .query_map([about], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?
        .collect::<Result<Vec<Found>, _>>()?;
    let same = |(_, what, ..): &Found| {
        let what = Words::new(what);
        what.is_some() && what.as_ref().map(Words::as_str) == first.purpose.as_deref()
    };
    let all: Vec<Found> = all.into_iter().filter(same).collect();
    if (all.iter()).any(|(id, ..)| still.iter().any(|(s, _)| s == id)) {
        return Ok(items);
    }
    let Some((item, _, state, how, became, gave_up)) = all.into_iter().next() else {
        return Ok(items);
    };
    // 前面那件做完了、重新開啟才有這件：那件事算那件做過的，跟重新開啟做完的一樣不動它。
    // 前面那件是放棄的不算（`gave_up`）：以前另開時不改指，舊資料裡剩事還指著它，這次要改指過來。
    if !gave_up && became.is_some_and(|id| line.contains(&id)) {
        return Ok(items);
    }
    // 跟著這件一起記成不用做的，原因是同一句（`web/press` 的 `settle_dropped`）；跟著從它另開的那件的也算。
    let with_it = state == "dropped"
        && (how == kept.dropped_reason || dropped_with_copy(tx, job, how.as_deref())?);
    if !(state == "open" || gave_up || with_it) {
        let how = how.unwrap_or_default();
        let now_is = match (state.as_str(), became) {
            (_, Some(other)) => format!("已交由工作 {other} 處理"),
            ("done", _) => format!("已標記為完成：{how}"),
            _ => format!("已標記為不處理：{how}"),
        };
        return Err(Stop::No(format!("此工作由遺留事項建立，該事項{now_is}")));
    }
    // 網頁放棄時那一列的 `actor` 改成網頁了，所以照當初是誰開的。這件若是重新開啟另開的，它的第一筆是按的人，
    // 要看最原本那件的。
    let first = line.last().copied().unwrap_or(job);
    let sql = "SELECT actor FROM history WHERE job_id = ?1 AND seq = 1";
    let actor: String = tx.query_row(sql, [first], |r| r.get(0))?;
    items.push((item, By::parse(&actor).unwrap_or(By::Web)));
    Ok(items)
}

/// `job` 自己，與它一路是從哪幾件重新開啟來的；最後一個是最原本那件。
pub(super) fn opened_from(tx: &Connection, job: JobId) -> Result<Vec<JobId>, StoreError> {
    let sql = "WITH RECURSIVE up(id) AS (SELECT ?1 UNION SELECT j.came_from FROM jobs j JOIN up ON j.id = up.id \
           WHERE j.came_from IS NOT NULL) SELECT id FROM up ORDER BY id DESC";
    let mut stmt = tx.prepare(sql)?;
    let ids = stmt.query_map([job], |r| r.get(0))?;
    Ok(ids.collect::<Result<_, _>>()?)
}

/// `job` 或它一路重新開啟來的那幾件裡，有沒有一件是做完的：有就是要整件重做。
fn redone(tx: &Transaction, job: JobId) -> Result<bool, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM jobs WHERE id = ?1 AND status = 'done')";
    for id in opened_from(tx, job)? {
        if tx.query_row(sql, [id], |r| r.get(0))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// 從 `job` 一路另開又放棄的那幾件，有沒有一件的放棄原因是這句。少看它們，另開的再放棄之後，從原本那件就開不回來。
fn dropped_with_copy(tx: &Transaction, job: JobId, how: Option<&str>) -> Result<bool, StoreError> {
    let sql = "WITH RECURSIVE line(id) AS (SELECT id FROM jobs WHERE came_from = ?1 UNION SELECT j.id FROM jobs j JOIN line ON j.came_from = line.id) \
         SELECT EXISTS (SELECT 1 FROM jobs WHERE id IN line AND place = 'dropped' AND dropped_reason = ?2)";
    Ok(tx.query_row(sql, params![job, how], |r| r.get(0))?)
}

/// 照原本那件另開一件，放在本週、還沒開始。原本那件不動。
/// 主線、分好類的話照抄；對應的工作單（多半已經關了）、上面的統籌工作、要等誰、最早哪天都不抄。
fn open_copy(
    tx: &Transaction,
    now: Millis,
    act: &ReopenAct,
    row: &Loaded,
    job: &Job,
    table: &str,
    kept: &Kept,
) -> Result<Reopened, Stop> {
    if let Some((job, version)) = opened_before(tx, row.id)? {
        return Ok(Reopened {
            job,
            version,
            wrote: Vec::new(),
        });
    }
    let dropped = job.status == Status::Cancelled;
    if dropped {
        one_per_item(tx, row.id)?;
    }
    let given = given_now(tx, table, job)?;
    let words = |s: &Option<String>| s.as_deref().and_then(Words::new);
    // 小事湊成的一批只剩還要做的那幾件，說明跟著重寫；不是一批就照抄。
    let whole = redone(tx, row.id)?;
    let again = chores::again(tx, row.id, &row.title, false, whole)?.map_err(Stop::No)?;
    let how = CopyHow {
        title: again.title.clone().unwrap_or_else(|| row.title.clone()),
        purpose: words(&again.purpose).or_else(|| words(&kept.purpose)),
        about: words(&again.about).or_else(|| words(&kept.about)),
        opening: Opening::ThisWeek,
        came_from: Some(row.id),
        risk_note: format!("重新開啟 #{}，風險沿用原工作", row.id),
    };
    let id = copy_new(tx, now, act.actor.by(), row, given, kept, how)?;
    chores::taken_up(tx, now, id, &again)?;
    crate::store::sorted::follow(tx, now, row.id, id)?;
    let note = Note::Reopened {
        to: Place::ThisWeek,
        from: Some(row.id),
        left: None,
    };
    let trail = Trail {
        notes: &[note],
        effects: &[],
        close: &[],
    };
    record(tx, id, 1, now, act.actor.by(), &trail)?;
    let mut wrote = vec![(id, 1)];
    if dropped {
        digest::carry(tx, row.id, id)?;
        wrote.extend(point_back(tx, now, row.id, id, kept)?);
    }
    Ok(Reopened {
        job: id,
        version: 1,
        wrote,
    })
}

/// 照現在發布的步驟表抄過來的：那一版、開工作時要填的資料、表本身。
pub(super) struct GivenNow {
    snapshot: Snapshot,
    given: BTreeMap<String, Value>,
    newest: Table,
}

/// 照步驟表 `table` 現在發布的版本，從 `job` 抄開工作時要填的資料；現在沒有發布的版本、多要原本那件沒有的，回原因。
pub(super) fn given_now(tx: &Transaction, table: &str, job: &Job) -> Result<GivenNow, Stop> {
    let Some(snapshot) = current_table(tx, table)? else {
        return Err(Stop::No(format!(
            "所用步驟表「{table}」目前沒有已發布的版本"
        )));
    };
    let newest = frozen(tx, &snapshot.fingerprint)?.table;
    let mut given = BTreeMap::new();
    let mut missing = Vec::new();
    for (name, fact) in &newest.facts {
        if fact.source != FactSource::Given {
            continue;
        }
        match job.facts.get(name) {
            Some(v) => {
                given.insert(name.clone(), v.clone());
            }
            None => missing.push(name.as_str()),
        }
    }
    if !missing.is_empty() {
        return Err(Stop::No(format!(
            "步驟表「{table}」目前版本建立工作時需要 {}，原工作未提供；請另建工作",
            missing.join("、")
        )));
    }
    Ok(GivenNow {
        snapshot,
        given,
        newest,
    })
}

/// 照原本那件另開時，各開法自己定的那幾樣。
pub(super) struct CopyHow {
    pub(super) title: String,
    pub(super) purpose: Option<Words>,
    pub(super) about: Option<Words>,
    pub(super) opening: Opening,
    /// 記成從哪件重新開啟來的；改選另開是空的（見 `repick_later.rs`）。
    pub(super) came_from: Option<JobId>,
    /// 原本那件沒寫過風險理由、照現在的表又會跳過核准計畫時補的那句。
    pub(super) risk_note: String,
}

/// 照原本那件（`row`、`kept`）開一件新工作：專案、主線、要懂到多深、類型、風險理由、子專案照抄，
/// 對應的工作單、上面的統籌工作、要等誰、最早哪天、截止日不抄。回新那件的編號（版本 1）。
pub(super) fn copy_new(
    tx: &Transaction,
    now: Millis,
    by: By,
    row: &Loaded,
    given: GivenNow,
    kept: &Kept,
    how: CopyHow,
) -> Result<JobId, Stop> {
    let words = |s: &Option<String>| s.as_deref().and_then(Words::new);
    let mut new = NewJob {
        project: kept.project.clone(),
        title: how.title,
        snapshot: given.snapshot,
        given: given.given,
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        opening: how.opening,
        stream: mainline::inherited(tx, row.stream.as_deref())?,
        by,
        brief: Brief {
            purpose: how.purpose,
            about: how.about,
            risk_why: words(&kept.risk_why),
            issue: None,
            know: kept.know.clone(),
            depth: kept.depth.clone(),
            work_type: kept.work_type.clone(),
            came_from: how.came_from,
            sub: subproject::inherited(tx, row.id, &kept.project, given.newest.leads())?,
            // 截止日不跟著走：另開的是另一件事，要的話再填。
            due: None,
        },
    };
    // 沒寫過理由、照現在的表會跳過核准計畫的才補：算完才寫，被擋下時什麼都還沒寫。
    let id = match crate::store::writer::insert_job_in(tx, now, &new) {
        Err(StoreError::NoRiskWhy { .. }) => {
            new.brief.risk_why = Words::new(&how.risk_note);
            crate::store::writer::insert_job_in(tx, now, &new)?
        }
        done => done?,
    };
    Ok(id)
}

/// 先前從這件另開、還沒開始也沒放棄的那件與它的版本號。
fn opened_before(tx: &Transaction, id: JobId) -> Result<Option<(JobId, i64)>, StoreError> {
    let sql = "SELECT j.id, j.version FROM jobs j WHERE j.came_from = ?1 AND j.status = 'pending' \
         AND EXISTS (SELECT 1 FROM history h WHERE h.job_id = j.id AND h.kind = 'reopened' \
           AND json_extract(h.note, '$.from') = ?1) ORDER BY j.id DESC LIMIT 1";
    let found = tx.query_row(sql, [id], |r| Ok((r.get(0)?, r.get(1)?)));
    Ok(found.optional()?)
}
