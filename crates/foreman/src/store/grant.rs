//! 授權：人先替還沒走到的關卡打勾，走到時程式照勾直接過。`write_grant` 寫勾，`pass_by_grant` 照勾過關。
//! 這條接兩格：〔計畫審過就直接做〕（`plan`）、〔檢查過了就自己合〕（`merge`）。是 `apply.rs` 的子模組，
//! 用它讀出、照表算、比版本號寫入那幾支，只收它開好的交易。
//!
//! 刻意這樣，改之前先讀：
//! - 判斷跟過關寫在同一個函式、同一筆交易（`pass_by_grant`）：從哪個入口寫進來都經過同一個判斷，
//!   拿掉判斷 `tests/store_grant_pass.rs`「沒勾 → 停」會紅。
//! - 呼叫點三處：`apply_in` 結尾（寫 PR 那一版之後，比的是這一筆剛交回的那一版）、`move_job` 寫完、`write_grant` 寫完。
//!   換版（`switch_table`、`switch_back`）、升級那幾支不叫：換版後停在關卡的照停著等你按，不會誤過；授權在這種少見情況沒作用。
//! - 「計畫審過」只認勾了之後才交、才審過的計畫：歷史裡最後一筆勾上 plan（G）、交 `plan` 那格最後一次過（P）、
//!   交 `review` 那格最後一次過（R），要 G < P < R。比歷史的筆數不比時間（同一筆寫入的時間一樣）；
//!   哪一筆「過」屬於哪一格，用它帶的執行編號去 `runs` 查（換版會重編 `runs.step`、不改歷史裡的序號）。
//!   表裡沒有交 `review` 的格、審計畫被跳過、停在核准頁才勾，都不過。
//! - 合併只認勾的那一版：`prs.head` 等於勾的 `head`、PR 可合。不認 `carried_head`：程式自己併主分支發生在合併那格裡、
//!   過關之後，過關不需要認它；認了的話「勾 A → 推 B → 你按合併 → 併成 C → C 的 CI 紅退回再綠」會照過期的勾過關。
//!   合併那格照舊用 `approved_heads` 再擋一次。
//! - 一筆最多過一關：過了之後連走又停進另一關，不再判（下一次寫入會判到）。
//! - 讀不出表或狀態、照表不收：不過、照停著等你，不讓整筆寫入失敗；資料庫、讀寫檔出錯照原樣回。
//! - 取消勾 merge 的同一筆清掉 `prs.carried_head`（`migrations/015_stage_four.sql` 的 `prs` 註解）：
//!   不清的話，併過主分支之後收回同意會沒有用。

use super::{Change, Loaded, change_of, checked, frozen, load, parse_state, seen_same, walk};
use crate::store::{
    Actor, Applied, GrantAct, GrantWhat, JobId, Millis, StoreError, grant_head_current,
};
use foreman_core::decide::{Event, Note, Refusal, Status, Why};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask};
use foreman_core::place::Place;
use foreman_core::table::{Body, Table};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

/// 勾或取消勾一格授權：讀出 → 准不准 → 比版本號寫入（版本號加一、記歷史）→ 寫 `grants` → 照勾過關，一筆交易。
pub(in crate::store) fn write_grant(
    conn: &mut Connection,
    now: Millis,
    act: &GrantAct,
) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = load(&tx, act.job)?;
    let computed = plan_grant(&tx, &row, act);
    let applied = checked(&tx, now, act.job, act.actor, &row, computed)?;
    let head = if act.on { act.head.as_deref() } else { None };
    tx.execute(
        "INSERT OR REPLACE INTO grants (job_id, what, given, head, actor, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            act.job,
            act.what.as_str(),
            act.on,
            head,
            act.actor.by().as_str(),
            now
        ],
    )?;
    if act.what == GrantWhat::Merge && !act.on {
        tx.execute(
            "UPDATE prs SET carried_head = NULL WHERE job_id = ?1",
            [act.job],
        )?;
    }
    let applied = pass_by_grant(&tx, now, act.job)?.unwrap_or(applied);
    tx.commit()?;
    Ok(applied)
}

/// 准不准勾：人送的、比對值對得上、工作沒結束；merge 要有沒合沒關的 PR、勾時帶的是 PR 現在那一版；
/// 跟現在一樣的不收（plan 比給了沒，merge 比給了沒與那一版：AI 推新版後再勾送的是新的那一版，要收）。
fn plan_grant(tx: &Transaction, row: &Loaded, act: &GrantAct) -> Result<Change, StoreError> {
    let not_now = || Err(StoreError::Refused(Refusal::NotNow));
    // 授權只有人給（015 的 `grants.actor` 註解）。
    if act.actor == Actor::Program {
        return not_now();
    }
    if let Some(check) = &act.check
        && !seen_same(tx, act.job, check)?
    {
        return Err(StoreError::Stale {
            job: act.job,
            current: row.version,
            seen: act.actor.seen().unwrap_or(row.version),
        });
    }
    let job = parse_state(row)?;
    if matches!(job.status, Status::Done | Status::Cancelled) || row.place == Place::Dropped {
        return Err(StoreError::Refused(Refusal::Finished));
    }
    let head = match act.what {
        GrantWhat::Plan => None,
        GrantWhat::Merge => {
            let pr: Option<(String, String)> = tx
                .query_row(
                    "SELECT head, state FROM prs WHERE job_id = ?1",
                    [act.job],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((now_head, state)) = pr else {
                return not_now();
            };
            if state == "merged" || state == "closed" {
                return not_now();
            }
            match (&act.head, act.on) {
                (Some(h), true) if *h == now_head => Some(h.clone()),
                (_, true) => return not_now(),
                (_, false) => None,
            }
        }
    };
    let before: Option<(bool, Option<String>)> = tx
        .query_row(
            "SELECT given, head FROM grants WHERE job_id = ?1 AND what = ?2",
            params![act.job, act.what.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (given, had) = before.unwrap_or((false, None));
    let same = match act.what {
        GrantWhat::Plan => given == act.on,
        GrantWhat::Merge => (given, had) == (act.on, head),
    };
    if same {
        return not_now();
    }
    Ok(Change {
        state: None,
        place: row.place,
        place_since: row.place_since,
        started: row.started,
        dropped_reason: None,
        merged_into: None,
        title: None,
        stream: None,
        notes: vec![Note::Granted {
            what: act.what.as_str().to_string(),
            on: act.on,
        }],
        effects: Vec::new(),
        close: None,
        fingerprint: None,
        waiting_since: None,
        grasp: None,
    })
}

/// 這件停在授權管的關卡、照勾過得了：同一筆交易再寫一次核准（記成程式照授權過），連走到要等外面。
/// 回寫完的樣子；沒過回 `None`（什麼都沒寫）。判斷跟寫入在這一個函式（見檔頭）。
pub(in crate::store) fn pass_by_grant(
    tx: &Transaction,
    now: Millis,
    job: JobId,
) -> Result<Option<Applied>, StoreError> {
    let row = load(tx, job)?;
    // 先看停在哪：大多數寫入不是停在關卡，不必解凍整張表。
    let state = match parse_state(&row) {
        Ok(s) => s,
        Err(e) => return soft(e),
    };
    let Status::WaitingYou {
        step,
        run,
        why: Why::Gate,
    } = state.status
    else {
        return Ok(None);
    };
    let table = match frozen(tx, &row.fingerprint) {
        Ok(f) => f.table,
        Err(e) => return soft(e),
    };
    let what = match gate_ask(ask_at(&table, step)) {
        GateAsk::Kind(GateKind::ApprovePlan) => GrantWhat::Plan,
        GateAsk::Kind(GateKind::Merge) => GrantWhat::Merge,
        _ => return Ok(None),
    };
    let agreed = match what {
        GrantWhat::Plan => plan_reviewed(tx, job, &table)?,
        GrantWhat::Merge => merge_agreed(tx, job)?,
    };
    if !agreed {
        return Ok(None);
    }
    let computed = match walk(tx, &row, &Event::Approve { run }) {
        Ok(w) => {
            let mut c = change_of(&row, w);
            c.notes.insert(
                0,
                Note::GrantPassed {
                    step,
                    what: what.as_str().to_string(),
                },
            );
            c
        }
        Err(e) => return soft(e),
    };
    checked(tx, now, job, Actor::Program, &row, Ok(computed)).map(Some)
}

/// 讀不出表、狀態，照表不收：不過（`None`）。資料庫、讀寫檔出錯照原樣回。
fn soft(e: StoreError) -> Result<Option<Applied>, StoreError> {
    match e {
        StoreError::Db(_) | StoreError::Io(_) => Err(e),
        _ => Ok(None),
    }
}

/// 勾著 plan，而且勾了之後交 `plan` 的格子過了、之後交 `review` 的格子也過了（G < P < R，見檔頭）。
fn plan_reviewed(tx: &Transaction, job: JobId, table: &Table) -> Result<bool, StoreError> {
    let given: Option<bool> = tx
        .query_row(
            "SELECT given FROM grants WHERE job_id = ?1 AND what = 'plan'",
            [job],
            |r| r.get(0),
        )
        .optional()?;
    if given != Some(true) {
        return Ok(false);
    }
    let granted: Option<i64> = tx.query_row(
        "SELECT max(seq) FROM history WHERE job_id = ?1 \
         AND json_extract(note, '$.kind') = 'granted' AND json_extract(note, '$.what') = 'plan' \
         AND json_extract(note, '$.on') = 1",
        [job],
        |r| r.get(0),
    )?;
    let Some(g) = granted else {
        return Ok(false);
    };
    let gives = |kind: &str| -> Vec<i64> {
        (table.steps.iter().enumerate())
            .filter(|(_, s)| matches!(&s.body, Body::Ai { gives, .. } if gives.iter().any(|k| k == kind)))
            .filter_map(|(i, _)| i64::try_from(i).ok())
            .collect()
    };
    let (plan_steps, review_steps) = (gives("plan"), gives("review"));
    let mut stmt = tx.prepare(
        "SELECT h.seq, r.step FROM history h \
         JOIN runs r ON r.job_id = h.job_id AND r.run = json_extract(h.note, '$.run') \
         WHERE h.job_id = ?1 AND json_extract(h.note, '$.kind') = 'passed'",
    )?;
    let passed = stmt
        .query_map([job], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let last = |steps: &[i64]| {
        (passed.iter())
            .filter(|(_, s)| steps.contains(s))
            .map(|(seq, _)| *seq)
            .max()
    };
    Ok(match (last(&plan_steps), last(&review_steps)) {
        (Some(p), Some(r)) => g < p && p < r,
        _ => false,
    })
}

/// 勾著 merge、PR 可合、PR 現在那一版就是勾的那一版（不認程式自己併主分支那版，見檔頭）。
fn merge_agreed(tx: &Transaction, job: JobId) -> Result<bool, StoreError> {
    let grant: Option<(bool, Option<String>)> = tx
        .query_row(
            "SELECT given, head FROM grants WHERE job_id = ?1 AND what = 'merge'",
            [job],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let pr: Option<(String, String)> = tx
        .query_row(
            "SELECT head, state FROM prs WHERE job_id = ?1",
            [job],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (Some((true, head)), Some((pr_head, state))) = (grant, pr) else {
        return Ok(false);
    };
    Ok(state == "mergeable" && grant_head_current(head.as_deref(), Some(&pr_head)))
}
