//! 已結束的工作重新開啟：從沒開始過就放棄的接回原本那件，其他的照原本的另開一件。整段是一筆交易，先比版本號。
//! 是 `apply.rs` 的子模組；開工作走 `writer.rs` 的 `insert_job_in`、歷史走 `record`，這裡放收不收與接回的寫入。
//!
//! 刻意這樣，改之前先讀：
//! - 開始過的不接回：資料夾與 PR 在結束時收掉了，接回去只會停在少了東西的那一格。所以另開，原本那件一個字都不改。
//! - 接回自己下 UPDATE，不走 `apply.rs` 的 `write`：那句的 `dropped_reason` 是「沒給就留著」，清不掉。
//!   去處、狀態、原因對不對得上，資料檔的觸發器照樣擋。
//! - 收尾那一列（`tidies`）不動：巡查看到這件不再是放棄，自己標 `skipped`。沒開始過的本來就沒有東西可收。
//! - 連按兩下：接回的靠版本號；另開的那種原本那件版本不變，靠 `opened_before` 找先前另開、還沒開始的那件。
//!   只認歷史記著 `Reopened` 的：`came_from` 也會用在別種開法（例如剩下的事開成的小修）。
//! - 從剩下的事變來的，網頁放棄時那件剩事會記成不用做、跟這件斷開，資料檔沒有另存一份關係，
//!   所以照 `open_fix` 寫進說明的那句認回來。使用者自己登記成這件的（說明不是那句）認不回來，那件剩事照舊留著「不用做」。
//!
//! 每道檢查拿掉，`tests/store_reopen.rs` 都有一支會紅。

use super::leftovers::{GAVE_UP, settle_in};
use super::rearrange::{Hop, lead_of, way_to};
use super::*;
use crate::store::read::LATEST;
use crate::store::{ReopenAct, Reopened, Reopening, SettleAct, SettleHow};
use foreman_core::table::FactSource;

/// 沒寫成的兩種：不收（原因給人看）、出錯。兩種都丟掉整筆交易。
enum Stop {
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
            | StoreError::BadLeftover { .. }) => Stop::No(e.to_string()),
            e => Stop::Failed(e),
        }
    }
}

/// 重抄要的、`Loaded` 沒有的那幾欄。
struct Kept {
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
    let kept = tx.query_row(
        "SELECT project, purpose, about, risk_why, know, depth, work_type, dropped_reason, merged_into \
         FROM jobs WHERE id = ?1",
        [row.id],
        |r| {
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
        },
    )?;
    if let Some(into) = kept.merged_into {
        return Err(Stop::No(format!("已經併進 #{into}")));
    }
    if is_upgrade(tx, row.id)? {
        return Err(Stop::No(
            "它是步驟表改版的工作，要不要再開由程式決定".to_string(),
        ));
    }
    let table = frozen(tx, &row.fingerprint)?.table;
    if table.leads() {
        return Err(Stop::No(
            "統籌工作結束了不能重開，要再做就另開一件".to_string(),
        ));
    }
    match never_began(tx, row.id, &job)? {
        Some(from) => take_up(tx, now, act, &row, job, from, &kept),
        None => open_copy(tx, now, act, &row, &job, &table.name, kept),
    }
}

/// 從沒開始過就放棄的：回放棄前的去處。看最後一次放棄記的狀態，加上一格都沒進過、編號一個都沒發過。
pub(super) fn never_began(
    tx: &Transaction,
    id: JobId,
    job: &Job,
) -> Result<Option<Place>, StoreError> {
    if job.status != Status::Cancelled || job.last_run != 0 || !job.entries.is_empty() {
        return Ok(None);
    }
    let sql =
        "SELECT note FROM history WHERE job_id = ?1 AND kind = 'dropped' ORDER BY seq DESC LIMIT 1";
    let note: Option<String> = tx.query_row(sql, [id], |r| r.get(0)).optional()?;
    let note = note.map(|n| serde_json::from_str(&n)).transpose();
    Ok(match note.map_err(json_error)? {
        Some(Note::Dropped {
            from,
            was: Status::Pending,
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
         dropped_reason = NULL, {seat}version = version + 1, updated_at = ?3 WHERE id = ?4 AND version = ?5"
    );
    let state = serde_json::to_string(&job).map_err(json_error)?;
    tx.execute(&sql, params![state, to.as_str(), now, row.id, row.version])?;
    let version = row.version + 1;
    let note = Note::Reopened {
        to,
        from: None,
        left,
    };
    let trail = Trail {
        notes: &[note],
        effects: &[],
        close: &[],
    };
    record(tx, row.id, version, now, by, &trail)?;
    prevent::taken_up(tx, row.id)?;
    // 放棄的期間它等的那幾件可能改成在等它了（那時不算在等，所以改得成）。
    let mut stmt = tx.prepare("SELECT waits_for FROM job_waits WHERE job_id = ?1")?;
    let waits = stmt
        .query_map([row.id], |r| r.get(0))?
        .collect::<Result<Vec<JobId>, _>>()?;
    for id in waits {
        if let Some(way) = way_to(tx, id, row.id)? {
            let hops: Vec<String> = way.iter().map(Hop::shown).collect();
            return Err(Stop::No(format!(
                "它要等工作 {id}，接回來會互相等、永遠不會開始：{}",
                hops.join(" → ")
            )));
        }
    }
    let mut wrote = vec![(row.id, version)];
    wrote.extend(point_back(tx, now, row.id, kept)?);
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

/// 從剩下的事變來的：那件剩事改回指到這件，不然清單上一份、這裡一份。已經被別的處理掉就不收。
/// 回剩下它的那件工作與版本號；不是這樣來的、還指著這件的是 `None`。
fn point_back(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    kept: &Kept,
) -> Result<Option<(JobId, i64)>, Stop> {
    let sql = "SELECT EXISTS (SELECT 1 FROM leftovers WHERE became_job = ?1)";
    if tx.query_row(sql, [job], |r| r.get(0))? {
        return Ok(None);
    }
    let sql = format!(
        "SELECT l.id, l.what, l.state, l.how, l.became_job, l.id IN (SELECT id FROM leftovers WHERE {GAVE_UP}) \
         FROM leftovers l WHERE instr(?1, '工作 ' || l.job_id || '「') = 1 AND {LATEST} ORDER BY l.id DESC"
    );
    type Found = (i64, String, String, Option<String>, Option<JobId>, bool);
    let mut stmt = tx.prepare(&sql)?;
    let about = kept.about.as_deref().unwrap_or_default();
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
    let mine = all.into_iter().find(|(_, what, ..)| {
        let what = Words::new(what);
        what.is_some() && what.as_ref().map(Words::as_str) == kept.purpose.as_deref()
    });
    let Some((item, _, state, how, became, gave_up)) = mine else {
        return Ok(None);
    };
    // 跟著這件一起記成不用做的，原因是同一句（`web/press` 的 `settle_dropped`）。
    let with_it = state == "dropped" && how == kept.dropped_reason;
    if !(state == "open" || gave_up || with_it) {
        let how = how.unwrap_or_default();
        let now_is = match (state.as_str(), became) {
            (_, Some(other)) => format!("已經交給工作 {other} 了"),
            ("done", _) => format!("已經記成做完：{how}"),
            _ => format!("已經記成不用做：{how}"),
        };
        return Err(Stop::No(format!("它是剩下的事變來的，那件事{now_is}")));
    }
    // 誰開的照原本的：程式開的那種，之後還要自動換日子、免按〔開始〕（`leftovers.rs`）。
    let sql = "SELECT actor FROM history WHERE job_id = ?1 AND seq = 1";
    let actor: String = tx.query_row(sql, [job], |r| r.get(0))?;
    let act = SettleAct {
        item,
        how: SettleHow::Job { id: job },
        said: None,
        by: By::parse(&actor).unwrap_or(By::Web),
    };
    let settled = settle_in(tx, now, &act, "state <> 'done'")?;
    Ok(Some((settled.job, settled.version)))
}

/// 照原本那件另開一件，放在本週、還沒開始。原本那件不動。
/// 主線照抄；對應的工作單（多半已經關了）、上面的統籌工作、要等誰、最早哪天都不抄。
fn open_copy(
    tx: &Transaction,
    now: Millis,
    act: &ReopenAct,
    row: &Loaded,
    job: &Job,
    table: &str,
    kept: Kept,
) -> Result<Reopened, Stop> {
    if let Some((job, version)) = opened_before(tx, row.id)? {
        return Ok(Reopened {
            job,
            version,
            wrote: Vec::new(),
        });
    }
    let Some(snapshot) = current_table(tx, table)? else {
        return Err(Stop::No(format!(
            "它用的步驟表「{table}」現在沒有發布的版本"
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
            "步驟表「{table}」現在的版本開工作時多要 {}，原本那件沒有；請另外開一件",
            missing.join("、")
        )));
    }
    let words = |s: Option<String>| s.as_deref().and_then(Words::new);
    let mut new = NewJob {
        project: kept.project,
        title: row.title.clone(),
        snapshot,
        given,
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        opening: Opening::ThisWeek,
        stream: words(row.stream.clone()),
        by: act.actor.by(),
        brief: Brief {
            purpose: words(kept.purpose),
            about: words(kept.about),
            risk_why: words(kept.risk_why),
            issue: None,
            know: kept.know,
            depth: kept.depth,
            work_type: kept.work_type,
            came_from: Some(row.id),
        },
    };
    // 沒寫過理由、照現在的表會跳過核准計畫的才補：算完才寫，被擋下時什麼都還沒寫。
    let id = match crate::store::writer::insert_job_in(tx, now, &new) {
        Err(StoreError::NoRiskWhy { .. }) => {
            new.brief.risk_why = Words::new(&format!("重新開啟 #{}，風險照原本那件", row.id));
            crate::store::writer::insert_job_in(tx, now, &new)?
        }
        done => done?,
    };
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
    Ok(Reopened {
        job: id,
        version: 1,
        wrote: vec![(id, 1)],
    })
}

/// 先前從這件另開、還沒開始也沒放棄的那件與它的版本號。
fn opened_before(tx: &Transaction, id: JobId) -> Result<Option<(JobId, i64)>, StoreError> {
    let sql = "SELECT j.id, j.version FROM jobs j WHERE j.came_from = ?1 AND j.status = 'pending' \
         AND EXISTS (SELECT 1 FROM history h WHERE h.job_id = j.id AND h.kind = 'reopened' \
           AND json_extract(h.note, '$.from') = ?1) ORDER BY j.id DESC LIMIT 1";
    let found = tx.query_row(sql, [id], |r| Ok((r.get(0)?, r.get(1)?)));
    Ok(found.optional()?)
}
