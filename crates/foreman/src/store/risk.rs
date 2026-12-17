//! 方向確認那一關改風險：什麼時候准改、改了計畫會不會停下給你看。只看輸入算答案，不讀資料檔。
//!
//! 兩個地方問同一份：寫入那一筆交易（`apply.rs` 的 `set_risk`，從哪個入口送都擋）與網頁組按鈕時
//! 〔計畫寫好先停下給我看〕（B76）列不列、能不能按（`web/press/table.rs`）。
//!
//! 刻意這樣，改之前先讀：
//! - 改成低等於跳過你核准計畫那一步，所以只准撤回「人自己剛改的高」：AI 一開始就標高的、從沒改過的，網頁上改不低。
//!   風險是開工作時給的資料，開了之後 AI 也改不了它，所以這種現在沒有入口改低（要的話另開一件）。
//!   判斷看歷史最後一筆改風險的紀錄（`Note::RiskSet`）。
//! - 照步驟表真算：拿 `plan_gate` 對改前、改後的資料各算一次，改高要從會跳過變成會停、改低要從會停變成會跳過，
//!   改了沒用的（表本來就會停、條件不看風險）一律不收，畫面也就不出現勾選。
//! - 只收人送的（網頁、指令）；程式送的一律不收。

use super::By;
use foreman_core::decide::{Job, Note, Refusal, Status, Why};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask};
use foreman_core::plan_gate::{PlanGate, plan_gate};
use foreman_core::table::{Table, Value};

/// 步驟表裡風險那項資料的名字。
pub const RISK: &str = "risk";
pub const LOW: &str = "low";
pub const HIGH: &str = "high";

/// 歷史最後一筆改風險的紀錄：誰改的、從什麼改成什麼。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskSet {
    pub by: By,
    pub from: String,
    pub to: String,
}

/// 歷史一筆（`history.actor`、`history.note` 原文）讀成改風險的紀錄；不是這種或讀不懂（只有手改的資料）回 `None`。
pub fn from_history(actor: &str, note: &str) -> Option<RiskSet> {
    match serde_json::from_str(note).ok()? {
        Note::RiskSet { from, to } => Some(RiskSet {
            by: By::parse(actor)?,
            from,
            to,
        }),
        _ => None,
    }
}

/// 現在的風險值；沒有或不是高低兩個字回 `None`。
pub fn value(job: &Job) -> Option<&str> {
    match job.facts.get(RISK) {
        Some(Value::Str(v)) if v == LOW || v == HIGH => Some(v),
        _ => None,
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

/// 准不准改：`raise` 是改成高。不准回 `NotNow`（表跟工作對不上回 `TableBroken`）。
pub fn risk_may(
    table: &Table,
    job: &Job,
    last: Option<&RiskSet>,
    by: By,
    raise: bool,
) -> Result<(), Refusal> {
    let no = Err(Refusal::NotNow);
    if by == By::Program {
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
    if !table.facts.contains_key(RISK) {
        return no;
    }
    let ok = match (value(job), raise) {
        (Some(LOW), true) => true,
        // 改回低只准撤回人自己剛改的高。
        (Some(HIGH), false) => {
            last.is_some_and(|l| l.by != By::Program && l.from == LOW && l.to == HIGH)
        }
        _ => false,
    };
    if !ok {
        return no;
    }
    let after = |to: &str| {
        let mut facts = job.facts.clone();
        facts.insert(RISK.to_string(), Value::Str(to.to_string()));
        facts
    };
    let (from, to) = if raise { (LOW, HIGH) } else { (HIGH, LOW) };
    let before = plan_gate(table, &after(from))?;
    let then = plan_gate(table, &after(to))?;
    let moved = matches!(
        (raise, before, then),
        (true, PlanGate::Skips { .. }, PlanGate::Stops { .. })
            | (false, PlanGate::Stops { .. }, PlanGate::Skips { .. })
    );
    if moved { Ok(()) } else { no }
}
