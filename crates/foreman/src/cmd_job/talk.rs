//! `foreman job talk --job <編號> --note-file <檔> --seen <看過第幾份>`：存一件工作在編輯器裡談到哪，下次接手先看到。
//!
//! 存了不一定有 AI 照做，存的人要當場知道：怎麼判斷只有 `unheeded` 一份，接手說明（`takeover`）與存成功的第二行都印它。
//! 收不收由資料檔那層判斷（`store/talks.rs`），這裡只挑字。

use super::said::loose_here;
use super::takeover::{command, gate_buttons, is_lead, topic};
use super::text::Steps;
use super::{Ctx, clock, open_reader, report};
use crate::cmd_table::say;
use crate::engine::program::github::{MERGED, merges_next};
use crate::inbox::door::Door;
use crate::store::codes::label;
use crate::store::read::Reader;
use crate::store::snap::Side;
use crate::store::talks::{TALK_MAX, TalkWrite, heeds};
use crate::store::{Conclusion, JobId, Read, Readable, StoreError, Words, step_of};
use crate::web::data;
use crate::web::press::table::buttons;
use foreman_core::decide::{Status, Why, retry_to};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask, touches_ui};
use foreman_core::place::{Place, may_go};
use foreman_core::said::{HANDOFF, LEFTOVERS, SHOTS};
use foreman_core::table::{Body, CONCLUSION, MERGE, Step, Table, WRAP_UP, send_back_to};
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
    let found = (reader.as_ref()).and_then(|r| data::for_press(r, job, super::now()).ok()?);
    let panel = found.as_ref().map(|(read, side)| Panel::of(read, side));
    let read = found.map(|(read, _)| read);
    let name = match &read {
        Some(Read::Ok(r)) => label(job, r.row.code.as_deref()),
        Some(Read::Unreadable(u)) => label(job, u.code.as_deref()),
        None => job.to_string(),
    };
    let takeover = command(ctx, &format!("takeover {name}"));
    match done {
        Ok(n) => {
            let live = match (&reader, &read, &panel) {
                (Some(reader), Some(Read::Ok(r)), Some(panel)) => Some((reader, r, panel)),
                _ => None,
            };
            let ended = live.is_some_and(|(_, r, _)| ended(r));
            let then = if ended {
                "這件已經結束，不會再有 AI 讀到。"
            } else if live.is_some_and(|(reader, r, _)| read_later(reader, r).unwrap_or(false)) {
                "下次接手會先看到；foreman 派的 AI 下一次開始做時也讀得到。"
            } else {
                "下次接手會先看到。"
            };
            say(&format!("記好了：工作 {name} 談到哪，第 {n} 份。{then}"));
            // 只提醒：拿到編輯器改的還沒交還，foreman 不會接著做。
            if let Some(Ok(Some(line))) = (reader.as_ref()).map(|r| super::loan::lent_line(r, job))
            {
                say(&format!("{line}。"));
            }
            if let Some(Ok(Some(line))) = live.map(|(reader, r, panel)| unheeded(reader, r, panel))
            {
                say(&format!("{line}。"));
            }
            // 只提醒，不擋：漏分的「我再想想」擋不到合併。
            let loose = (reader.as_ref()).and_then(|r| loose_here(r, job, &name).ok());
            if let Some(n) = loose.map(|l| l.len()).filter(|n| *n > 0) {
                let look = command(ctx, &format!("said {name}"));
                say(&format!("還有 {n} 句沒分類：{look}"));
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

/// 這件在面板上現在按得下哪幾顆。跟網頁同一份判斷（`web/press/table.rs`），不在這裡另外猜：
/// 猜的那份漏一種狀態，就會叫使用者按卡上沒有的按鈕。
pub struct Panel {
    buttons: serde_json::Value,
    /// 按下去就會合進去，而他在〔對話〕說過的話還沒有 AI 照做：〔合併〕這類按鈕會換名字。
    pub words: bool,
    /// 同上，只剩 AI 讀過、沒有人分過類的：那顆換成另一個名字，分好就變回來。
    pub unsorted: bool,
    /// 停在看結論那一關時（移到「暫停」的也算），現在是第幾版、給他看過沒有。
    pub conclusion: Option<Conclusion>,
    /// 按下去就會合進去，而他說過的還有沒談定的：那顆按了不收。
    pub talking: bool,
    /// 談定的事還差交代去處（停在收尾的還在談也算）：接手印的清單與補完會怎樣。`Panel::of` 不填，`takeover.rs` 讀資料檔後填。
    pub settled: Option<SettledGuide>,
    /// 拿到編輯器改：現在在誰手上、拿不拿得走（`loan.rs`）。`Panel::of` 填「不知道」，`takeover.rs` 讀資料檔後填。
    pub loan: LoanNow,
    /// 停在看結論那一關、結論那段交了還沒交代的條的去處（按〔接受結論〕就寫進去）：接手多教怎麼改其中一條。
    /// `Panel::of` 不填，`takeover.rs` 讀資料檔後填。
    pub close_pending: bool,
}

/// 接手時這件的程式在不在編輯器手上。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum LoanNow {
    /// 沒讀、讀不到，或現在拿不走：不教拿過來。
    #[default]
    No,
    /// 拿得走：教怎麼問、怎麼拿。
    CanTake,
    /// 已經在編輯器手上；`here` 是不是這段對話拿的。
    Lent {
        taken_at: crate::store::Millis,
        here: bool,
    },
}

/// 接手時印在〈怎麼帶使用者談〉的那段：每一條一行，與補完之後會怎樣（`settled.rs` 的 `then`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettledGuide {
    pub lines: Vec<String>,
    pub then: String,
}

impl Panel {
    pub fn of(read: &Read, side: &Side) -> Panel {
        let seen = data::seen(read, side, super::now());
        Panel {
            buttons: buttons(&seen),
            words: seen.unread(),
            unsorted: !seen.unread() && !seen.words().is_empty(),
            conclusion: (side.conclusion.clone()).filter(|_| at_conclusion(read)),
            talking: !seen.talking().is_empty(),
            settled: None,
            loan: LoanNow::No,
            close_pending: false,
        }
    }

    pub fn can(&self, button: &str) -> bool {
        self.buttons[button]["can"] == serde_json::Value::Bool(true)
    }
}

fn at_conclusion(read: &Read) -> bool {
    let Read::Ok(r) = read else {
        return false;
    };
    let ask = match (&r.row.job.status, &r.table) {
        (
            Status::WaitingYou {
                step,
                why: Why::Gate,
                ..
            },
            Some(t),
        ) => ask_at(t, *step),
        _ => None,
    };
    ask == Some(CONCLUSION)
}

/// 走完或放棄了。走完的留在本週，要連狀態一起看。
pub fn ended(r: &Readable) -> bool {
    matches!(r.row.place, Place::Done | Place::Dropped)
        || matches!(r.row.job.status, Status::Done | Status::Cancelled)
}

/// 現在存的筆記，從第幾格起的 AI 才讀得到：題目已經交出去的那一格讀不到，停下、排隊還沒交出去的，下一次開始做才讀。
pub fn unsent_from(reader: &Reader, r: &Readable) -> Result<usize, StoreError> {
    let status = &r.row.job.status;
    let handed = match status {
        Status::Running { run, .. } => reader.handed_times()?.contains_key(&(r.row.id, *run)),
        _ => false,
    };
    Ok(step_of(status).unwrap_or(0) + usize::from(handed))
}

/// 後面還有 AI 會拿到現在存的這份（拍圖的不給，見 `watch.rs` 的 `order`）；統籌工作的每次叫醒都讀。
fn read_later(reader: &Reader, r: &Readable) -> Result<bool, StoreError> {
    let Some(table) = &r.table else {
        return Ok(false);
    };
    let from = unsent_from(reader, r)?;
    let gets =
        |s: &Step| matches!(&s.body, Body::Ai { gives, .. } if !gives.iter().any(|g| g == SHOTS));
    Ok(is_lead(Some(table)) || table.steps.iter().skip(from).any(gets))
}

/// 現在改了主意（存了筆記、換了目標），後面有沒有 AI 照做、要使用者按哪一顆。存筆記（`unheeded`）與換目標（`edit.rs`）
/// 問同一支、各自組句。
pub enum Heed {
    /// 走完或放棄了，或讀不到步驟表。
    Ended,
    /// 指揮線：下次起來看才讀。
    Lead,
    /// 不會再改了；`wraps` 是後面還有交接的 AI，裡面是它收不收剩下的事。
    Over { wraps: Option<bool> },
    /// 停在退得回的關卡，要他按 `back` 才會重寫。`goes`：現在按得到（不用先開始）。
    Back {
        step: usize,
        ask: GateAsk,
        back: &'static str,
        goes: bool,
    },
    /// 停在合併那格沒做完：先在〔對話〕說，再照 `press` 按。
    Merge { press: String },
    /// 後面有 AI 會照著寫。
    Later,
    /// 後面沒有格子會重寫，要在〔對話〕說。`retry`：也可以用 `job retry --send-back`。
    Say { retry: bool },
}

/// 由上往下，中了就停。
pub fn heed(reader: &Reader, r: &Readable, panel: &Panel) -> Result<Heed, StoreError> {
    let status = &r.row.job.status;
    let Some(table) = r.table.as_ref().filter(|_| !ended(r)) else {
        return Ok(Heed::Ended);
    };
    if is_lead(Some(table)) {
        return Ok(Heed::Lead);
    }
    let pr = reader.pr_row(r.row.id)?;
    let pr = pr.as_ref().map(|p| p.state.as_str());
    // 沒在做的，面板上沒有那張卡。
    let goes = may_go(r.row.place, r.row.started);
    let from = unsent_from(reader, r)?;
    if over(status, Some(table), pr) {
        // 後面還有交接的 AI：它讀得到，會交代談定了沒做的。
        let wraps = (table.steps.iter().skip(from)).find_map(|s| match &s.body {
            Body::Ai { gives, .. } if gives.iter().any(|g| g == HANDOFF) => {
                Some(gives.iter().any(|g| g == LEFTOVERS))
            }
            _ => None,
        });
        return Ok(Heed::Over { wraps });
    }
    if let Status::WaitingYou {
        step,
        why: Why::Gate,
        ..
    } = status
    {
        let ask = gate_ask(ask_at(table, *step));
        let (_, back) = gate_buttons(ask, topic(table), touches_ui(&r.row.job));
        let back = back.filter(|(_, id)| match goes {
            true => panel.can(id),
            false => goes_back(table, *step),
        });
        // 討論停在看法那關：退回、談完兩邊後面都還有 AI 要寫，不必叫他先按哪一顆。
        // 現在退不回去的（認不得的關卡）照下面看後面還有沒有 AI 要寫。
        if let Some((back, _)) = back
            && (ask != GateAsk::Kind(GateKind::FirstTake) || !topic(table))
        {
            return Ok(Heed::Back {
                step: *step,
                ask,
                back,
                goes,
            });
        }
    }
    if merge_stuck(status, table, pr)
        && let Status::WaitingYou { step, why, .. } = status
    {
        let start = if goes { "" } else { "開始這件之後" };
        let sends = match goes {
            true => panel.can("B77"),
            false => matches!(why, Why::Broken { .. }) && send_back_to(table, *step).is_some(),
        };
        let press = if sends {
            Some("再按〔送回修正〕")
        } else if retry_meets_merge_gate(table, *step, why) {
            Some(
                "按〔重試〕（有的時候那顆叫〔放行重跑〕，看卡上寫哪個），再停到合併那關時按〔退回修改〕",
            )
        } else {
            None
        };
        // 兩種都沒有的照下面。
        if let Some(press) = press {
            let press = format!("{start}{press}");
            return Ok(Heed::Merge { press });
        }
    }
    let mut ahead = (table.steps.iter().enumerate()).skip(from);
    // 後面有 AI 會照著寫。有條件的格子（示意圖）可能會跳過，不算。
    if ahead.any(|(n, s)| s.when.is_empty() && heeds(table, n)) {
        return Ok(Heed::Later);
    }
    let broken = matches!(
        status,
        Status::WaitingYou {
            why: Why::Broken { .. },
            ..
        }
    );
    let retry = broken && sends_back_to_ai(table, from);
    Ok(Heed::Say { retry })
}

/// 存了筆記也不會有 AI 照做時，要請使用者做什麼（不帶句號）；已經結束的是 `None`。
pub fn unheeded(
    reader: &Reader,
    r: &Readable,
    panel: &Panel,
) -> Result<Option<String>, StoreError> {
    Ok(match heed(reader, r, panel)? {
        Heed::Ended | Heed::Later => None,
        Heed::Lead => Some("存筆記不會叫醒它的 AI；要它馬上照做，請他在〔對話〕說".to_string()),
        Heed::Over { wraps } => Some(
            match wraps {
                Some(true) => "這件不會再改；談定了沒做的，交接的 AI 會列成剩下的事",
                Some(false) => "這件不會再改；談定了沒做的，交接的 AI 會寫進交接",
                None => "這件不會再改，存的只有下次接手看得到；要改請另開一件",
            }
            .to_string(),
        ),
        Heed::Back {
            step, back, goes, ..
        } => Some(format!(
            "這件停在{}等他：談定的跟眼前那份不同時，只存筆記不會改，要{}按{back}，貼上要改的那段",
            Steps::new(r.table.as_ref()).titled(step),
            if goes {
                "請他"
            } else {
                "先開始，再請他"
            },
        )),
        Heed::Merge { press } => Some(format!("只存筆記不會改，請他先在〔對話〕說，{press}")),
        Heed::Say { retry } => {
            let mut said = "只存筆記不會改，要改請他在〔對話〕說".to_string();
            if retry {
                said.push_str("；或由你下 `job retry --send-back`，他說了才下");
            }
            Some(said)
        }
    })
}

/// 不會再改了：已經合併，或停在收尾。接手說明也用它，才不會一邊叫他改、一邊說要另開一件。
pub fn over(status: &Status, table: Option<&Table>, pr: Option<&str>) -> bool {
    let wrap = matches!(
        status,
        Status::WaitingYou {
            why: Why::WrapUp,
            ..
        }
    );
    let at_wrap = |t| step_of(status).is_some_and(|s| ask_at(t, s) == Some(WRAP_UP));
    wrap || table.is_some_and(at_wrap) || pr == Some(MERGED)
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

/// 停在合併那格「不過」：重試會回到前面，再走到一關退得回去的合併。
fn retry_meets_merge_gate(table: &Table, step: usize, why: &Why) -> bool {
    let merge = |i: usize| gate_ask(ask_at(table, i)) == GateAsk::Kind(GateKind::Merge);
    retry_to(table, step, why).is_ok_and(|to| (to..step).any(|i| merge(i) && goes_back(table, i)))
}

/// 送回去修會退到 AI 的格子：退到程式格子的話，那句話沒有人讀。
pub fn sends_back_to_ai(table: &Table, step: usize) -> bool {
    let to = send_back_to(table, step).and_then(|s| table.steps.get(s));
    to.is_some_and(|s| matches!(s.body, Body::Ai { .. }))
}
