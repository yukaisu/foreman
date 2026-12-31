//! 計畫會不會停下來給使用者看（`plan_gate`）：照表與現有的資料算，不認得資料的名字。
//!
//! 保護不到：開工作時真的照它擋（`foreman` 的 `cli_job`、`engine_children`）。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::plan_gate::{PlanGate, plan_gate};
use foreman_core::table::{Value, parse};
use std::collections::BTreeMap;

/// 交計畫的格子（`plan`）後面接 `rest`。`size` 開工作時給，`lines` 由後面的格子算。
fn table(plan: &str, rest: &str) -> String {
    format!(
        r#"format = 4
name = "t"
title = "t"
[facts.size]
type = "string"
given = true
[facts.lines]
type = "int"
set_by = "count"
[[step]]
id = "before"
kind = "gate"
title = "前面的關卡"
[[step]]
id = "count"
kind = "program"
action = "fake-facts"
sets = ["lines"]
{plan}
{rest}"#
    )
}

const PLAN: &str = r#"[[step]]
id = "plan"
kind = "ai"
prompt = "a.md"
gives = ["plan"]"#;

fn gate(when: &str) -> String {
    format!("[[step]]\nid = \"ok\"\nkind = \"gate\"\ntitle = \"核准計畫\"\nwhen = [{when}]\n")
}

fn ask(text: &str, facts: &[(&str, Value)]) -> PlanGate {
    let t = parse(text).unwrap_or_else(|p| panic!("{p:?}"));
    let facts: BTreeMap<String, Value> = facts
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.clone()))
        .collect();
    plan_gate(&t, &facts).unwrap()
}

#[test]
fn it_follows_the_first_gate_after_the_plan() {
    let small = [("size", Value::Str("small".into()))];
    let big = [("size", Value::Str("big".into()))];
    let title = || "核准計畫".to_string();
    let ne_small = r#"{ fact = "size", op = "ne", value = "small" }"#;
    let many = r#"{ fact = "lines", op = "gt", value = 50 }"#;
    let t = table(PLAN, &gate(ne_small));
    assert_eq!(ask(&t, &big), PlanGate::Stops { title: title() });
    let because = "size 是 small".to_string();
    let skips = PlanGate::Skips {
        title: title(),
        because,
    };
    assert_eq!(ask(&t, &small), skips);
    // 一條確定不成立就是跳過，就算另一條還算不出來（順序不影響）。
    let t = table(PLAN, &gate(&format!("{many}, {ne_small}")));
    assert_eq!(ask(&t, &small), skips);
    let later = PlanGate::Later {
        title: title(),
        fact: "lines".to_string(),
    };
    assert_eq!(ask(&t, &big), later);
    // 沒有條件的關卡一定停；後面再多一個會跳過的關卡不影響。
    let t = table(PLAN, &(gate("") + &gate(ne_small).replace("ok", "ok2")));
    assert_eq!(ask(&t, &small), PlanGate::Stops { title: title() });
}

#[test]
fn a_table_without_a_plan_or_without_a_gate_is_not_skipping() {
    let small = [("size", Value::Str("small".into()))];
    assert_eq!(ask(&table(PLAN, ""), &small), PlanGate::NoGate);
    let no_plan = PLAN.replace("[\"plan\"]", "[\"review\"]");
    let when = r#"{ fact = "size", op = "ne", value = "small" }"#;
    assert_eq!(ask(&table(&no_plan, &gate(when)), &small), PlanGate::NoPlan);
}
