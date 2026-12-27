//! 風險：什麼時候准改低、改了計畫會不會停下給你看、由來怎麼寫。只看輸入算答案，不讀資料檔。
//!
//! 改低跟著拿掉「計畫要使用者本人看」的標記走（`look.rs` 的 `plan_off`，問這裡的 `may_lower`），從哪個入口送都擋。
//! 標上時一起改高的也在 `look.rs`，不問這裡。
//!
//! 刻意這樣，改之前先讀：
//! - 改成低等於跳過你核准計畫那一步，所以只收網頁送的（要配對過，AI 拿不到配對碼）：按之前畫面寫明後果與當初標高的理由。
//!   指令送的不收：指令記不下你看過理由。以前連網頁也不收，那時沒有先給你看後果的那一步。
//!   風險是開工作時給的資料，開了之後 AI 交結果、補資料、答題都改不了它。
//! - 照步驟表真算：拿 `plan_gate` 對改前、改後的資料各算一次，要從會停變成會跳過才准；
//!   改了沒用的（表本來就會停、條件不看風險）一律不收。

use super::apply::look::YOU;
use super::{By, HistoryRow, Project};
use foreman_core::decide::{Job, Note, Refusal, Status, Why};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask};
use foreman_core::plan_gate::{PlanGate, plan_gate};
use foreman_core::table::{FactSource, Table, Value};
use std::collections::BTreeMap;

/// 步驟表裡風險那項資料的名字。
pub const RISK: &str = "risk";
pub const LOW: &str = "low";
pub const HIGH: &str = "high";

/// 步驟表宣告的「會不會改到畫面」。
const TOUCHES_UI: &str = "touches_ui";

/// 沒有人說時，照最小心的給：風險高、當成會改到畫面，核准計畫與示意圖兩關才不會跳過。
/// 只給表要的這兩項；還要別的，開工作時會說少了哪個。舊看板搬來的、統籌工作的 AI 加的都用它。
pub fn cautious(table: &Table, project: Option<&Project>) -> BTreeMap<String, Value> {
    // 只有明說沒有畫面的專案才當成改不到畫面；沒登記畫面檔的也當成會改到。
    let ui = project.is_none_or(|p| p.ui_paths.as_ref().is_none_or(|ui| !ui.is_empty()));
    let asked = |name: &str| (table.facts.get(name)).is_some_and(|f| f.source == FactSource::Given);
    let all = [
        (RISK, Value::Str(HIGH.to_string())),
        (TOUCHES_UI, Value::Bool(ui)),
    ];
    (all.into_iter())
        .filter(|(name, _)| asked(name))
        .map(|(name, v)| (name.to_string(), v))
        .collect()
}

/// 現在的風險值；沒有或不是高低兩個字回 `None`。
pub fn value(job: &Job) -> Option<&str> {
    match job.facts.get(RISK) {
        Some(Value::Str(v)) if v == LOW || v == HIGH => Some(v),
        _ => None,
    }
}

/// 風險的由來：開工作時標的是哪個、之後有沒有人改過。理由（`risk_why`）只有開工作時那一份，
/// 它在說標高還是標低要看 `first`，不能看現在的值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Origin {
    /// `low` 或 `high`；不是這兩個字（只有手改的資料）是 `None`。
    pub first: Option<&'static str>,
    /// 現在的值是人改的。
    pub by_you: bool,
}

/// 風險跟開工作時標的不同、卻不是使用者改的：標了要使用者本人看，一起改高的。
/// 當初標低的理由不能接在「高」後面，改寫 `raised_text` 那句。
pub fn raised_text(marked: bool) -> &'static str {
    if marked {
        "標了要使用者本人看，改成高"
    } else {
        "標過要使用者本人看而改成高，標記拿掉了，風險沒有改回低"
    }
}

pub fn raised_by_mark(origin: &Origin, job: &Job) -> bool {
    !origin.by_you && origin.first.is_some() && value(job) != origin.first
}

/// 從整份歷史（舊的在前）與現在的值算。
pub fn origin(history: &[HistoryRow], job: &Job) -> Origin {
    let person = |h: &HistoryRow| By::parse(&h.actor).is_some_and(|b| b != By::Program);
    let mut sets = history.iter().filter_map(|h| match &h.note {
        Note::RiskSet { from, .. } => Some((person(h), from.as_str())),
        // 標上「計畫要使用者本人看」時一起改高的：AI 標的不算使用者改的。
        Note::PlanLookSet {
            who,
            risk_from: Some(from),
            ..
        } => Some((who == YOU, from.as_str())),
        // 只有使用者拿得掉。
        Note::PlanLookCleared { risk_to: Some(_) } => Some((true, HIGH)),
        _ => None,
    });
    let first = sets.next();
    let last = sets.next_back().or(first);
    Origin {
        first: match first.map(|(_, from)| from).or_else(|| value(job)) {
            Some(LOW) => Some(LOW),
            Some(HIGH) => Some(HIGH),
            _ => None,
        },
        by_you: last.is_some_and(|(by_you, _)| by_you),
    }
}

/// 人改過風險之後，開工作時那份理由前面怎麼寫（題目與 `job show` 共用）。
pub fn why_at_first(first: &str) -> &'static str {
    if first == HIGH {
        "開工作時標高的理由："
    } else {
        "開工作時標低的理由："
    }
}

/// 計畫寫好會不會停下給你看：會停 `Some(true)`、會跳過 `Some(false)`；表裡沒有交計畫的格子、
/// 要等之後的資料才算得出來、表跟工作對不上，都是 `None`（不知道）。交了計畫後面卻沒有關卡算不停。
pub fn will_stop(table: &Table, job: &Job) -> Option<bool> {
    match plan_gate(table, &job.facts).ok()? {
        PlanGate::Stops { .. } => Some(true),
        PlanGate::Skips { .. } | PlanGate::NoGate => Some(false),
        PlanGate::NoPlan | PlanGate::Later { .. } => None,
    }
}

/// 准不准改成低。不准回 `NotNow`（表跟工作對不上回 `TableBroken`）。
pub fn may_lower(table: &Table, job: &Job, by: By) -> Result<(), Refusal> {
    let no = Err(Refusal::NotNow);
    // 改低＝跳過核准計畫，只收配對過的網頁：那裡按之前看得到後果與標高的理由。
    if by != By::Web {
        return no;
    }
    let Status::WaitingYou {
        step,
        why: Why::Gate,
        ..
    } = &job.status
    else {
        return no;
    };
    if gate_ask(ask_at(table, *step)) != GateAsk::Kind(GateKind::ConfirmDirection) {
        return no;
    }
    if !table.facts.contains_key(RISK) || value(job) != Some(HIGH) {
        return no;
    }
    let mut lowered = job.facts.clone();
    lowered.insert(RISK.to_string(), Value::Str(LOW.to_string()));
    let before = plan_gate(table, &job.facts)?;
    let then = plan_gate(table, &lowered)?;
    match (before, then) {
        (PlanGate::Stops { .. }, PlanGate::Skips { .. }) => Ok(()),
        _ => no,
    }
}
