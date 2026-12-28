//! 改版報告與系統通知：整包的 `revisions`、`reports`，面板的 `revision_panel`、`report_panel`。
//! 欄位照格式說明「`revisions` 改版報告」「回報」「改版報告面板」「回報全文」。
//!
//! 刻意這樣，改之前先讀：
//! - 改版報告只在改版工作停在「先看 AI 怎麼判」那關時出（`looking`）；那時整包的 `jobs` 不列那件改版工作
//!   （同一件事不出現兩次）。在判斷、卡住時照一般工作列在「在做」「失敗了」。
//! - 表名、格子名只經過 `Table::short_title`、`Step::shown_name`，不另寫一份對照。
//! - 按鈕畫不畫、能不能按跟寫入那邊問同一個函式：B61 問 `store::keepable`、B62 問 `undecided`；
//!   不各寫一份，免得畫成能按、按下去卻不收。

use crate::store::snap::Snap;
use crate::store::{
    ITEM_OUTCOMES, ItemRow, JobId, Millis, Read, Readable, StoreError, UpgradeRow, keepable,
    upgrade_look,
};
use crate::web::data::seen;
use crate::web::source::Miss;
use foreman_core::decide::{Job, Status};
use foreman_core::snapshot::Frozen;
use foreman_core::switch::{self, How, Mark};
use foreman_core::upgrade::{self, Choice, Verdict};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// 回報給多久以內的（更早但還沒看的照樣給）：30 天。格式說明「`reports`」寫同一個數。
pub const REPORT_DAYS: Millis = 30 * 24 * 60 * 60 * 1000;

/// 這件停在「先看 AI 怎麼判」那關（是不是改版工作由呼叫的一方看）。
fn at_look(r: &Readable) -> bool {
    (r.table.as_ref()).is_some_and(|t| upgrade_look(t, &r.row.job.status))
}

/// 按改版報告的按鈕時讀到的那份：改版工作的修改次數、停不停在先看那關（停著時帶那次執行的編號）、
/// 還有幾件拿不準沒選。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionNow {
    pub version: i64,
    pub look_run: Option<u64>,
    pub undecided: i64,
}

/// 第 `id` 份改版報告現在的樣子；不是改版工作、沒有這件回 `None`，讀不出來回 `Some(Err(原文))`。
pub fn revision_now(
    s: &Snap,
    id: JobId,
) -> Result<Option<Result<RevisionNow, String>>, StoreError> {
    if s.upgrade(id)?.is_none() {
        return Ok(None);
    }
    Ok(match s.job(id)? {
        None => None,
        Some(Read::Unreadable(u)) => Some(Err(u.error.to_string())),
        Some(Read::Ok(r)) => Some(Ok(RevisionNow {
            version: r.row.version,
            look_run: at_look(&r).then(|| r.row.job.status.run()).flatten(),
            undecided: s.undecided(id)?,
        })),
    })
}

/// 整包裡停在先看那關的改版工作（讀到的樣子, 改版紀錄），照編號排。
pub fn looking<'a>(
    s: &Snap,
    reads: &'a [Read],
) -> Result<Vec<(&'a Readable, UpgradeRow)>, StoreError> {
    let mut ups: BTreeMap<JobId, UpgradeRow> =
        s.upgrades()?.into_iter().map(|u| (u.job, u)).collect();
    let mut out = Vec::new();
    for read in reads {
        if let Read::Ok(r) = read
            && at_look(r)
            && let Some(up) = ups.remove(&r.row.id)
        {
            out.push((r.as_ref(), up));
        }
    }
    Ok(out)
}

/// 新版的凍結內容；沒登記或讀不回來是 `None`（表名退回用代號）。
fn new_version(s: &Snap, up: &UpgradeRow) -> Result<Option<Frozen>, StoreError> {
    Ok(match s.fingerprint_of(&up.table, up.to)? {
        Some(fp) => s.frozen(&fp).ok(),
        None => None,
    })
}

/// 列出的件裡最新的那個舊版（版號, 指紋）：面板的新舊對照與整包的 `from` 用同一版。
fn newest_old(items: &[ItemRow]) -> Option<(i64, &str)> {
    items
        .iter()
        .max_by_key(|i| i.from_version)
        .map(|i| (i.from_version, i.from_fp.as_str()))
}

/// 還要換的件數：列出了、還沒結果、AI 沒判照舊做完、你沒留在舊版，拿不準的也沒選照舊版那個做法
/// （選了的照選的做法算，跟核准後換的時候同一個判法；沒選的照樣算進來，核准前要選）。
fn to_switch(items: &[ItemRow]) -> usize {
    items
        .iter()
        .filter(|i| {
            let picked_old = i
                .picked
                .as_deref()
                .and_then(|k| upgrade::choice(i.choices.as_deref(), k))
                .is_some_and(|c| c.verdict == Verdict::KeepOld);
            i.outcome == ITEM_OUTCOMES[0]
                && i.verdict.as_deref() != Some(Verdict::KeepOld.as_str())
                && !i.kept_by_you
                && !picked_old
        })
        .count()
}

/// 整包的 `revisions`：每件停在先看那關的改版工作一份。
pub fn revisions(s: &Snap, looking: &[(&Readable, UpgradeRow)]) -> Result<Vec<Value>, StoreError> {
    let mut out = Vec::new();
    for (r, up) in looking {
        let items = s.upgrade_items(up.job)?;
        let new = new_version(s, up)?;
        let title = new
            .as_ref()
            .map_or(up.table.clone(), |f| f.table.short_title().to_string());
        let from = newest_old(&items).map_or(up.to - 1, |(v, _)| v);
        out.push(json!({
            "id": up.job,
            "table": up.table,
            "title": title,
            "from": from,
            "to": up.to,
            "summary": up.summary.clone().unwrap_or_default(),
            "count": to_switch(&items),
            "since": r.row.waiting_since.unwrap_or(r.row.updated_at),
        }));
    }
    Ok(out)
}

/// 整包的 `reports`：最近 30 天的，加上更早但還沒看的。第 4 關只有系統通知（沒有所屬工作）；
/// 有所屬工作的那種歸第 6 關，按鈕送 `report_seen`。
pub fn reports(s: &Snap, now: Millis) -> Result<Vec<Value>, StoreError> {
    let rows = s.reports(now - REPORT_DAYS)?;
    let ids: Vec<JobId> = rows.iter().filter_map(|r| r.job).collect();
    let heads = s.heads(&ids)?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let seen = r.seen_at.is_some();
            let action_check = json!({"report": r.id});
            let buttons = if seen {
                json!({})
            } else {
                json!({"B27": {"can": true, "check": action_check}})
            };
            let job = r.job.map(|id| {
                let title = heads.get(&id).map_or("", |h| h.title.as_str());
                json!({"id": id, "title": title})
            });
            json!({
                "id": r.id, "job": job, "stream": null, "title": r.title, "gist": r.gist,
                "at": r.at, "seen": seen, "buttons": buttons,
            })
        })
        .collect())
}

/// 一則回報的全文。
pub fn report_panel(s: &Snap, id: i64) -> Result<Result<Value, Miss>, StoreError> {
    Ok(match s.report(id)? {
        Some(r) => Ok(json!({"text": r.body})),
        None => Err(Miss::NotFound(format!("沒有回報 {id}"))),
    })
}

/// 一份改版報告的面板。
pub fn revision_panel(s: &Snap, id: JobId, now: Millis) -> Result<Result<Value, Miss>, StoreError> {
    let not_found = || Ok(Err(Miss::NotFound(format!("沒有改版報告 {id}"))));
    let Some(up) = s.upgrade(id)? else {
        return not_found();
    };
    let me = match s.job(id)? {
        None => return not_found(),
        Some(Read::Unreadable(u)) => return Ok(Err(Miss::Server(u.error.to_string()))),
        Some(Read::Ok(r)) => r,
    };
    let looking = at_look(&me);
    let check = json!({"revision": id, "version": me.row.version});
    let items = s.upgrade_items(id)?;
    let new = new_version(s, &up)?;
    let mut olds: BTreeMap<String, Option<Frozen>> = BTreeMap::new();
    for i in &items {
        if !olds.contains_key(&i.from_fp) {
            olds.insert(i.from_fp.clone(), s.frozen(&i.from_fp).ok());
        }
    }
    let targets: Vec<JobId> = items.iter().map(|i| i.target).collect();
    let mut sides = s.sides(&targets, now)?;
    let mut rows = Vec::new();
    for i in &items {
        let read = s.job(i.target)?;
        let side = sides.remove(&i.target).unwrap_or_default();
        let (title, state, settled) = match &read {
            Some(read @ Read::Ok(r)) => {
                let done = matches!(r.row.job.status, Status::Done | Status::Cancelled);
                let state = seen(read, &side, now).state.unwrap_or(if done {
                    "finished"
                } else {
                    "waiting"
                });
                (r.row.title.clone(), state, done)
            }
            Some(Read::Unreadable(u)) => (u.title.clone(), "failed", false),
            None => (String::new(), "finished", true),
        };
        let old = olds.get(&i.from_fp).and_then(Option::as_ref);
        rows.push(item(
            i,
            title,
            state,
            settled,
            old,
            new.as_ref(),
            looking,
            &check,
        ));
    }
    let skipped: Vec<Value> = up
        .skipped
        .iter()
        .map(|k| json!({"job": k.job, "title": k.title, "raw": k.raw}))
        .collect();
    let cells = match (newest_old(&items).and_then(|(_, fp)| olds.get(fp)), &new) {
        (Some(Some(old)), Some(new)) => cells(old, new),
        _ => json!({"old": [], "new": []}),
    };
    let buttons = if looking {
        let open = s.undecided(id)?;
        if open == 0 {
            json!({"B62": {"can": true, "check": check}})
        } else {
            json!({"B62": {"can": false, "why": "not_now"}})
        }
    } else {
        json!({})
    };
    Ok(Ok(json!({
        "version": me.row.version,
        "items": rows,
        "skipped": skipped,
        "cells": cells,
        "buttons": buttons,
    })))
}

/// 面板裡的一件。
#[allow(clippy::too_many_arguments)]
fn item(
    i: &ItemRow,
    title: String,
    state: &str,
    settled: bool,
    old: Option<&Frozen>,
    new: Option<&Frozen>,
    looking: bool,
    check: &Value,
) -> Value {
    let name_in = |f: Option<&Frozen>, id: &str| {
        f.and_then(|f| f.table.steps.iter().find(|s| s.id == id))
            .map_or(id.to_string(), |s| s.shown_name().to_string())
    };
    let old_cell = i
        .cell
        .as_deref()
        .map_or("（還沒開始）".to_string(), |c| name_in(old, c));
    let verdict = i.verdict.as_deref().and_then(Verdict::parse);
    let new_cell = match verdict {
        Some(Verdict::MoveBack) => i
            .back_to
            .as_deref()
            .map_or(old_cell.clone(), |b| name_in(new, b)),
        Some(Verdict::MoveOn) => moved_on(i, old, new).unwrap_or_else(|| old_cell.clone()),
        _ => old_cell.clone(),
    };
    let running = i.outcome == ITEM_OUTCOMES[1];
    let ai = if running {
        i.problem
            .clone()
            .unwrap_or_else(|| "列出時 AI 正在做，沒判；換完之後等它停下再判一輪".to_string())
    } else {
        let reason = i.reason.clone().unwrap_or_default();
        let said = match &i.problem {
            Some(p) if !reason.is_empty() => format!("{reason}（{p}）"),
            Some(p) => p.clone(),
            None => reason,
        };
        let picked = (i.picked.as_deref())
            .filter(|_| i.picked_by_editor)
            .and_then(|key| upgrade::choice(i.choices.as_deref(), key));
        match picked {
            Some(c) => format!("{said}　編輯器裡的 AI 替你選了「{}」", c.text),
            None => said,
        }
    };
    let choices: Vec<Value> = i
        .choices
        .as_deref()
        .and_then(|c| serde_json::from_str::<Vec<Choice>>(c).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|c| json!({"key": c.key, "text": c.text, "verdict": c.verdict.as_str()}))
        .collect();
    let mut buttons = serde_json::Map::new();
    if looking {
        if keepable(&i.outcome, i.verdict.as_deref(), i.kept_by_you).is_ok() {
            buttons.insert("B61".into(), json!({"can": true, "check": check}));
        }
        if i.outcome == ITEM_OUTCOMES[0] && verdict == Some(Verdict::Unsure) && !i.kept_by_you {
            buttons.insert("B67".into(), json!({"can": true, "check": check}));
        }
    }
    json!({
        "job": i.target,
        "title": title,
        "state": state,
        "old_cell": old_cell,
        "new_cell": new_cell,
        "ai": ai,
        // 列出時在跑的沒判：照舊版走（等補判再判）。
        "verdict": verdict.unwrap_or(Verdict::KeepOld).as_str(),
        "choices": choices,
        "picked": i.picked,
        "settled": settled,
        "kept_old": i.kept_by_you,
        "buttons": buttons,
    })
}

/// 判換新版接著走的那件，換過去會停在新版哪一格（照列出那一刻的狀態跑 `switch::plan`）；算不出來是 `None`。
fn moved_on(i: &ItemRow, old: Option<&Frozen>, new: Option<&Frozen>) -> Option<String> {
    let (old, new) = (old?, new?);
    let listed: Job = serde_json::from_str(&i.listed).ok()?;
    let plan = switch::plan(&listed, old, new, &How::MoveOn).ok()?;
    let step = match plan.job.status {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => step,
        Status::Pending | Status::Done | Status::Cancelled => return None,
    };
    new.table
        .steps
        .get(step)
        .map(|s| s.shown_name().to_string())
}

/// 新舊兩版逐格：名字照 `shown_name`，記號照 `switch::diff`。
fn cells(old: &Frozen, new: &Frozen) -> Value {
    let d = switch::diff(old, new);
    let side = |f: &Frozen, marks: &[(String, Mark)]| -> Vec<Value> {
        marks
            .iter()
            .map(|(id, m)| {
                let name = f
                    .table
                    .steps
                    .iter()
                    .find(|s| s.id == *id)
                    .map_or(id.as_str(), |s| s.shown_name());
                let mark = match m {
                    Mark::Same => Value::Null,
                    Mark::Changed => json!("changed"),
                    Mark::Added => json!("added"),
                    Mark::Removed => json!("removed"),
                };
                json!({"name": name, "mark": mark})
            })
            .collect()
    };
    json!({"old": side(old, &d.old), "new": side(new, &d.new)})
}
