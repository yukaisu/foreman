//! 計畫會不會停下來給使用者看：照步驟表算，不認得任何一筆資料的名字。
//!
//! 兩個地方用同一份：開工作時擋「會跳過核准卻沒寫理由」（`foreman` 的 `store/writer.rs`），
//! 與方向確認那一格的題目寫「計畫會不會再給使用者看」（`worker/watch.rs`）。
//!
//! 看的是「第一個交計畫（`gives` 有 `plan`）的格子後面的第一個關卡」。格式 3 以前的表寫不了 `gives`，一律算沒有計畫。

use crate::decide::{Refusal, holds};
use crate::table::{Body, Table, Value};
use std::collections::BTreeMap;

/// `gives` 裡代表計畫的那個字（`said::TEXT_KINDS` 其中一個）。
const PLAN: &str = "plan";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanGate {
    /// 表裡沒有交計畫的格子。
    NoPlan,
    /// 有交計畫，後面卻沒有關卡：表就是這樣設計的，不是這件工作跳過了。
    NoGate,
    /// 會停在這一關。
    Stops { title: String },
    /// 這件工作會跳過這一關；`because` 是哪個條件不成立（「risk 是 low」）。
    Skips { title: String, because: String },
    /// 要看之後才算得出來的資料 `fact`。
    Later { title: String, fact: String },
}

/// 用現在有的資料算。判法跟真的走到那一關時一樣（`decide.rs` 的 `next`）：有一條確定不成立就是跳過，
/// 就算另一條要用的資料還沒有值。資料的型別開工作時驗過，對不上回 `TableBroken`。
pub fn plan_gate(table: &Table, facts: &BTreeMap<String, Value>) -> Result<PlanGate, Refusal> {
    let gives_plan =
        |b: &Body| matches!(b, Body::Ai { gives, .. } if gives.iter().any(|g| g == PLAN));
    let Some(at) = table.steps.iter().position(|s| gives_plan(&s.body)) else {
        return Ok(PlanGate::NoPlan);
    };
    let gate = table.steps.iter().skip(at + 1).find_map(|s| match &s.body {
        Body::Gate { title, .. } => Some((title.clone(), &s.when)),
        _ => None,
    });
    let Some((title, when)) = gate else {
        return Ok(PlanGate::NoGate);
    };
    let mut later = None;
    for c in when {
        match facts.get(&c.fact) {
            Some(have) if !holds(c.op, have, &c.value)? => {
                let because = c.unmet();
                return Ok(PlanGate::Skips { title, because });
            }
            Some(_) => {}
            None => {
                later.get_or_insert_with(|| c.fact.clone());
            }
        }
    }
    Ok(match later {
        Some(fact) => PlanGate::Later { title, fact },
        None => PlanGate::Stops { title },
    })
}
