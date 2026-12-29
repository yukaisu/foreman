//! `foreman job talk --job <編號> --note-file <檔> --seen <看過第幾份>`：存一件工作在編輯器裡談到哪，下次接手先看到。
//!
//! 存了不一定有 AI 照做，存的人要當場知道：怎麼判斷只有 `unheeded` 一份，接手說明（`takeover`）與存成功的第二行都印它。
//! 收不收由資料檔那層判斷（`store/talks.rs`），這裡只挑字。

use super::takeover::{command, gate_buttons, is_lead, topic};
use super::text::Steps;
use super::{Ctx, clock, open_reader, report};
use crate::cmd_table::say;
use crate::engine::program::github::merges_next;
use crate::inbox::door::Door;
use crate::store::codes::label;
use crate::store::read::Reader;
use crate::store::talks::{TALK_MAX, TalkWrite, heeds};
use crate::store::{JobId, Read, Readable, StoreError, Words, step_of};
use foreman_core::decide::{Status, Why};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask, touches_ui};
use foreman_core::place::{Place, may_go};
use foreman_core::table::{Body, MERGE, Table, WRAP_UP, send_back_to};
use std::path::Path;

pub fn save(ctx: &Ctx, job: JobId, file: &Path, seen: i64) -> u8 {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("讀不到 {}：{e}", file.display());
            return 2;
        }
    };
    // 有些編輯器存檔時開頭多一個看不見的 BOM。
    let Some(note) = Words::new(text.trim_start_matches('\u{feff}')) else {
        eprintln!("{} 是空白的，沒有東西可以存", file.display());
        return 2;
    };
    let write = TalkWrite { job, note, seen };
    let done = Door::open_existing(&ctx.db, clock()).and_then(|d| d.job_talk(write));
    // 寫完才讀：讀不到只少印提醒，不能說成沒存。
    let reader = open_reader(&ctx.db).ok().flatten();
    let read = (reader.as_ref()).and_then(|r| r.job(job).ok().flatten());
    let name = match &read {
        Some(Read::Ok(r)) => label(job, r.row.code.as_deref()),
        Some(Read::Unreadable(u)) => label(job, u.code.as_deref()),
        None => job.to_string(),
    };
    let takeover = command(ctx, &format!("takeover {name}"));
    match done {
        Ok(n) => {
            let live = match (&reader, &read) {
                (Some(reader), Some(Read::Ok(r))) => Some((reader, r)),
                _ => None,
            };
            let ended = live.is_some_and(|(_, r)| ended(r));
            let then = if ended {
                "這件已經結束，不會再有 AI 讀到。"
            } else {
                "下次接手會先看到。"
            };
            say(&format!("記好了：工作 {name} 談到哪，第 {n} 份。{then}"));
            if let Some(Ok(Some(line))) = live.map(|(reader, r)| unheeded(reader, r)) {
                say(&format!("{line}。"));
            }
            0
        }
        Err(StoreError::TalkStale {
            current: 0, seen, ..
        }) => {
            say(&format!(
                "沒有照做：工作 {name} 還沒有人存過談到哪，你看過的卻是第 {seen} 份；先 {takeover} 看是不是這一件，再照它印的那行存"
            ));
            1
        }
        Err(StoreError::TalkStale { current, seen, .. }) => {
            say(&format!(
                "沒有照做：工作 {name} 談到哪已經是第 {current} 份，你看過的是第 {seen} 份；先 {takeover} 讀新的那份，兩份併起來再存"
            ));
            1
        }
        Err(StoreError::TalkTooLong { chars, .. }) => {
            say(&format!(
                "沒有照做：這份有 {chars} 個字，上限 {TALK_MAX} 個字；寫短一點再存"
            ));
            1
        }
        Err(e @ StoreError::NoReply { .. }) => {
            eprintln!("{e}；先 {takeover} 看有沒有多一份，再決定要不要重存");
            super::code(&e)
        }
        Err(e) => report(ctx, &e),
    }
}

/// 走完或放棄了。走完的留在本週，要連狀態一起看。
pub fn ended(r: &Readable) -> bool {
    matches!(r.row.place, Place::Done | Place::Dropped)
        || matches!(r.row.job.status, Status::Done | Status::Cancelled)
}

/// 存了筆記也不會有 AI 照做時，要請使用者做什麼（不帶句號）；已經結束的是 `None`。由上往下，中了就停。
pub fn unheeded(reader: &Reader, r: &Readable) -> Result<Option<String>, StoreError> {
    let status = &r.row.job.status;
    let Some(table) = r.table.as_ref().filter(|_| !ended(r)) else {
        return Ok(None);
    };
    if is_lead(Some(table)) {
        let said = "存筆記不會叫醒它的 AI；要它馬上照做，請他在〔對話〕說";
        return Ok(Some(said.to_string()));
    }
    let pr = reader.pr_row(r.row.id)?;
    let pr = pr.as_ref().map(|p| p.state.as_str());
    let at = step_of(status);
    // 沒在做的，面板上沒有那張卡。
    let goes = may_go(r.row.place, r.row.started);
    let wrap = matches!(
        status,
        Status::WaitingYou {
            why: Why::WrapUp,
            ..
        }
    ) || at.is_some_and(|s| ask_at(table, s) == Some(WRAP_UP));
    if wrap || pr == Some("merged") {
        let said = "這件不會再改，存的只有下次接手看得到；要改請另開一件";
        return Ok(Some(said.to_string()));
    }
    if let Status::WaitingYou {
        step,
        why: Why::Gate,
        ..
    } = status
        && goes_back(table, *step)
    {
        let ask = gate_ask(ask_at(table, *step));
        let (_, back) = gate_buttons(ask, topic(table), touches_ui(&r.row.job));
        // 討論停在看法那關：退回、談完兩邊後面都還有 AI 要寫，不必叫他先按哪一顆。
        // 面板上沒有退回那顆的（認不得的關卡）照下面看後面還有沒有 AI 要寫。
        if let Some(back) = back
            && (ask != GateAsk::Kind(GateKind::FirstTake) || !topic(table))
        {
            return Ok(Some(format!(
                "這件停在{}等他：談定的跟眼前那份不同時，只存筆記不會改，要{}按{}，貼上要改的那段",
                Steps::new(Some(table)).titled(*step),
                if goes {
                    "請他"
                } else {
                    "先開始，再請他"
                },
                back
            )));
        }
    }
    // 合併那格沒寫退回到哪的沒有〔送回去修〕，照下面。
    if merge_stuck(status, table, pr) && at.is_some_and(|s| send_back_to(table, s).is_some()) {
        let start = if goes { "" } else { "開始這件之後" };
        return Ok(Some(format!(
            "只存筆記不會改，請他先在〔對話〕說，{start}再按〔送回去修〕"
        )));
    }
    // 題目已經交出去的那一格讀不到新的筆記；停下、排隊還沒交出去的，下一次開始做才讀。
    let handed = match status {
        Status::Running { run, .. } => reader.handed_times()?.contains_key(&(r.row.id, *run)),
        _ => false,
    };
    let now = at.unwrap_or(0);
    let mut ahead = (table.steps.iter().enumerate()).skip(now);
    // 有條件的格子（示意圖）可能會跳過，不算。
    if ahead.any(|(n, s)| s.when.is_empty() && heeds(table, n) && !(n == now && handed)) {
        let said = "目前只有下次接手看得到，foreman 派的 AI 還讀不到";
        return Ok(Some(said.to_string()));
    }
    let mut said = "只存筆記不會改，要改請他在〔對話〕說".to_string();
    let broken = matches!(
        status,
        Status::WaitingYou {
            why: Why::Broken { .. },
            ..
        }
    );
    if broken && sends_back_to_ai(table, now) {
        said.push_str("；或由你下 `job retry --send-back`，他說了才下");
    }
    Ok(Some(said))
}

/// 這一關退得回去。
pub fn goes_back(table: &Table, step: usize) -> bool {
    let body = table.steps.get(step).map(|s| &s.body);
    matches!(
        body,
        Some(Body::Gate {
            reject_to: Some(_),
            ..
        })
    )
}

/// 停在合併沒做完，或再試一次就會合進去：再試、退回都只有使用者能按。
pub fn merge_stuck(status: &Status, table: &Table, pr: Option<&str>) -> bool {
    let Status::WaitingYou {
        step,
        why: Why::Failed { .. } | Why::Broken { .. },
        ..
    } = status
    else {
        return false;
    };
    let body = table.steps.get(*step).map(|s| &s.body);
    matches!(body, Some(Body::Program { action, .. }) if action == MERGE)
        || merges_next(status, table, pr)
}

/// 送回去修會退到 AI 的格子：退到程式格子的話，那句話沒有人讀。
pub fn sends_back_to_ai(table: &Table, step: usize) -> bool {
    let to = send_back_to(table, step).and_then(|s| table.steps.get(s));
    to.is_some_and(|s| matches!(s.body, Body::Ai { .. }))
}
