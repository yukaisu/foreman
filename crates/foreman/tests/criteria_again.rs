//! 計畫重寫後完成條件跟核准過的不同：走回核准計畫那關一定停下、給人看新的那份，核准才換成下一版。
//!
//! - 三種平常會自己過那關的（風險低跳過、〔計畫審查通過後直接執行〕、〔做到好〕）× 條件變了、沒變，共六列：
//!   拿掉 `decide.rs` 的 `next` 那段判斷，風險低變了那列紅；拿掉 `store/grant.rs` 的 `pass_one` 那段，另外兩列變了的紅。
//! - 停在那關時面板給新的那份與改了哪幾條、改的是新的那份、退回不動鎖住的、核准後兩版都在歷史裡。
//! - 給後面 AI 看的「使用者說過的話」只有他自己動到的那幾條，沒有 AI 重寫時改的。
//! - 沒寫實作不過退回計畫的舊步驟表，用換版退回計畫走到同一關，規則一樣；沒走回去的，以前留下的草稿不會自己換上。
//!
//! 邊界：真的資料檔與寫入的執行緒，AI 交的條件由測試交。規則逐條（只換順序、同一條寫兩次等）在
//! `foreman-core/tests/criteria_rules.rs`；指令印的字在 `job_criteria.rs`；網頁怎麼畫在 `web/tests/`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::{
    Actor, By, GrantAct, GrantWhat, JobId, Publish, Readable, SwitchAct, SwitchHow, Words,
};
use foreman::web::data;
use foreman::web::source::Ask;
use foreman_core::criteria::{Check, Judged, Report, Verdict};
use foreman_core::decide::{Event, Note, Status, Why};
use foreman_core::table::Value as Fact;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use store_common::{NOW, readable, snapshot_of};
use web_store::World;

/// 寫計畫（交條件）→ 審計畫 → 核准計畫（風險低跳過）→ 實作（不過退回寫計畫）→ 合併。
const AGAIN: &str = r#"format = 4
name = "again"
title = "計畫重寫"

[facts.low]
type = "bool"
given = true

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]
gives_criteria = true

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
reads = ["plan"]
gives = ["review"]

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
when = [{ fact = "low", op = "eq", value = false }]
reject_to = "plan"
locks_criteria = true

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
on_fail = { back_to = "plan", max = 1 }

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
reject_to = "code"
"#;

const ON_FAIL: &str = "on_fail = { back_to = \"plan\", max = 1 }\n";

fn list(items: &[&str]) -> Vec<String> {
    items.iter().map(ToString::to_string).collect()
}

/// 第一次核准的。
fn first() -> Vec<String> {
    list(&["第一列是欄名", "可以選分隔符號"])
}

/// 重寫後的：第 1 條照舊，第 2 條拿掉、換成另一條。
fn second() -> Vec<String> {
    list(&["第一列是欄名", "3 秒內完成"])
}

fn now(w: &World, id: JobId) -> Readable {
    readable(w.reader.job(id).unwrap().unwrap())
}

/// 停在或在跑哪一格；停在關卡的前面加「等你 」。
fn at(w: &World, id: JobId) -> String {
    let r = now(w, id);
    let name = |step: usize| r.table.as_ref().unwrap().steps[step].id.clone();
    match &r.row.job.status {
        Status::Running { step, .. } => name(*step),
        Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } => format!("等你 {}", name(*step)),
        other => panic!("沒停在關卡、也不是在跑：{other:?}"),
    }
}

fn pass(w: &World, id: JobId, criteria: Option<Vec<String>>) {
    let report = Report {
        criteria,
        judged: None,
    };
    w.pass(id, report, json!({}));
}

fn fail(w: &World, id: JobId) {
    let run = w.run(id);
    let reason = "計畫做不出來".to_string();
    w.event(id, Event::Failed { run, reason }, Actor::Program);
}

fn web(w: &World, id: JobId) -> Actor {
    let seen = now(w, id).row.version;
    Actor::Web { seen }
}

fn edit(w: &World, id: JobId, items: Vec<String>) {
    let why = "我想的".to_string();
    w.event(id, Event::SetCriteria { items, why }, web(w, id));
}

fn locked(w: &World, id: JobId) -> (u32, Vec<String>) {
    let l = now(w, id).row.job.criteria.locked.unwrap();
    (l.version, l.items)
}

fn card(w: &World, id: JobId) -> Value {
    let mut reply = data::panel(&w.reader, Ask::Job(id), NOW).unwrap();
    reply["panel"]["criteria"].take()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum By3 {
    Low,
    Grant(GrantWhat),
    You,
}

/// 開一件、條件鎖成第 1 版、停在實作。
fn at_code(w: &mut World, key: &'static str, how: By3, table: &str) -> JobId {
    let low = Fact::Bool(how == By3::Low);
    let id = w.open_with(key, "匯出", table, true, |j| {
        j.given = BTreeMap::from([("low".to_string(), low)]);
        j.brief.risk_why = Words::new("只多一個匯出按鈕");
    });
    if let By3::Grant(what) = how {
        let act = GrantAct {
            job: id,
            what,
            on: true,
            head: None,
            actor: web(w, id),
            check: None,
        };
        w.h.grant(act).unwrap();
    }
    pass(w, id, Some(first()));
    pass(w, id, None);
    if how == By3::You {
        assert_eq!(at(w, id), "等你 ok");
        w.approve(id);
    }
    assert_eq!(at(w, id), "code", "{how:?}：第一次照平常過");
    assert_eq!(locked(w, id), (1, first()));
    id
}

/// 實作做不出來、退回重寫，交 `items`、審過。
fn write_again(w: &World, id: JobId, items: Vec<String>) {
    fail(w, id);
    assert_eq!(at(w, id), "plan");
    pass(w, id, Some(items));
    pass(w, id, None);
}

#[test]
fn whatever_passes_the_gate_by_itself_stops_only_when_the_criteria_changed() {
    let mut w = World::empty("criteria_again_six");
    let rows = [
        ("low", "low_same", By3::Low),
        ("plan", "plan_same", By3::Grant(GrantWhat::Plan)),
        ("through", "through_same", By3::Grant(GrantWhat::Through)),
    ];
    for (changed, same, how) in rows {
        let id = at_code(&mut w, changed, how, AGAIN);
        write_again(&w, id, second());
        assert_eq!(at(&w, id), "等你 ok", "{how:?}：條件變了要停");
        assert_eq!(locked(&w, id), (1, first()), "{how:?}：沒人核准就換了");
        w.approve(id);
        assert_eq!(at(&w, id), "code", "{how:?}");
        assert_eq!(locked(&w, id), (2, second()), "{how:?}");

        let id = at_code(&mut w, same, how, AGAIN);
        let turned = first().into_iter().rev().collect();
        write_again(&w, id, turned);
        assert_eq!(at(&w, id), "code", "{how:?}：只換順序不用停");
        assert_eq!(locked(&w, id), (1, first()), "{how:?}");
    }
}

#[test]
fn the_card_shows_what_changes_and_approving_keeps_both_versions() {
    let mut w = World::empty("criteria_again_card");
    let id = at_code(&mut w, "it", By3::You, AGAIN);
    assert_eq!(card(&w, id)["replaces"], Value::Null, "平常沒有");
    write_again(&w, id, second());
    let c = card(&w, id);
    assert_eq!(c["version"], 0);
    assert_eq!(c["judged_version"], Value::Null);
    assert_eq!(c["items"][1]["text"], "3 秒內完成");
    let replaces = json!({"version": 1, "added": [1], "gone": ["可以選分隔符號"]});
    assert_eq!(c["replaces"], replaces);

    // 改的是新的那份，鎖住的不動；退回也不動。
    let mine = list(&["第一列是欄名", "5 秒內完成"]);
    edit(&w, id, mine.clone());
    assert_eq!(locked(&w, id), (1, first()));
    assert_eq!(card(&w, id)["items"][1]["text"], "5 秒內完成");
    let (run, note) = (w.run(id), "再想想".to_string());
    w.event(id, Event::Reject { run, note }, web(&w, id));
    assert_eq!(locked(&w, id), (1, first()));
    assert_eq!(card(&w, id)["version"], 1, "重寫中給核准過的那版");

    pass(&w, id, Some(second()));
    pass(&w, id, None);
    edit(&w, id, mine.clone());
    w.approve(id);
    assert_eq!(locked(&w, id), (2, mine.clone()));
    let c = card(&w, id);
    assert_eq!((&c["version"], &c["replaces"]), (&json!(2), &Value::Null));
    let versions: Vec<(u32, Vec<String>)> = (w.reader.history(id).unwrap().into_iter())
        .filter_map(|h| match h.note {
            Note::CriteriaLocked { version, items, .. } => Some((version, items)),
            _ => None,
        })
        .collect();
    assert_eq!(versions, [(1, first()), (2, mine)]);
}

/// 後面的 AI 看到的「使用者說過的話」：只有他動到的那條，AI 重寫時改的不算他說的。
#[test]
fn what_the_ai_changed_is_never_told_as_your_words() {
    let mut w = World::empty("criteria_again_said");
    let id = at_code(&mut w, "it", By3::You, AGAIN);
    write_again(&w, id, second());
    let said = |w: &World| -> Vec<String> {
        let talk = w.reader.mockup_talk(&now(w, id).row, true).unwrap();
        talk.said.into_iter().map(|(_, text)| text).collect()
    };
    assert!(said(&w).is_empty(), "{:?}", said(&w));
    edit(&w, id, list(&["第一列是欄名", "3 秒內完成", "檔名有日期"]));
    let one = "改完成條件：加上「檔名有日期」，原因：我想的";
    assert_eq!(said(&w), [one]);
    w.approve(id);
    assert_eq!(said(&w), [one]);
    // 核准之後改的是鎖住的那版：跟第 2 版比。
    pass(&w, id, None);
    assert_eq!(at(&w, id), "等你 merge");
    edit(&w, id, list(&["第一列是欄名", "檔名有日期"]));
    let two = "改完成條件：拿掉「3 秒內完成」，原因：我想的";
    assert_eq!(said(&w), [one, two]);
}

/// 舊步驟表的實作不會自己退回計畫：停下，用換版退回計畫，走到核准那關照同一個規則。
#[test]
fn a_job_on_the_old_table_follows_the_same_rule_once_it_goes_back() {
    let old = AGAIN.replace(ON_FAIL, "");
    assert_ne!(old, AGAIN);
    let mut w = World::empty("criteria_again_old");
    let publish = |w: &World, table: &str| {
        let publish = Publish {
            snapshot: snapshot_of(table, "做一件事"),
            trial: false,
            why: Words::new("測試").unwrap(),
        };
        w.h.publish_table(publish, By::Cli).unwrap();
    };
    publish(&w, &old);
    let id = at_code(&mut w, "back", By3::Low, &old);
    let stay = at_code(&mut w, "stay", By3::You, &old);
    publish(&w, AGAIN);
    fail(&w, id);
    let r = now(&w, id).row;
    assert!(
        matches!(
            &r.job.status,
            Status::WaitingYou {
                why: Why::Failed { .. },
                ..
            }
        ),
        "{:?}",
        r.job.status
    );
    w.h.switch_table(SwitchAct {
        job: id,
        to: 2,
        how: SwitchHow::MoveBack {
            to: "plan".to_string(),
        },
        why: Words::new("重想").unwrap(),
        seen: r.version,
        by: By::Cli,
    })
    .unwrap();
    pass(&w, id, Some(second()));
    pass(&w, id, None);
    assert_eq!(at(&w, id), "等你 ok");
    w.approve(id);
    assert_eq!(locked(&w, id), (2, second()));

    // 沒走回去的：以前留下的草稿不會自己換上，看到的也還是鎖住的那版。
    let id = stay;
    w.exec(
        "UPDATE jobs SET state = json_set(state, '$.criteria.draft', json('[\"舊建議\"]')), version = version + 1 WHERE id = ?1",
        [id],
    );
    assert_eq!(card(&w, id)["version"], 1);
    pass(&w, id, None);
    w.approve(id);
    assert_eq!(locked(&w, id), (1, first()));
}

/// 審程式判過、退回又重寫計畫：核准卡不列上一份程式的判定。
#[test]
fn old_verdicts_on_the_rewritten_plan() {
    let judge = "[[step]]\nid = \"judge\"\nkind = \"ai\"\nprompt = \"p/a.md\"\nchecks_criteria = true\non_fail = { back_to = \"code\", max = 2 }\n\n[[step]]\nid = \"merge\"";
    let table = AGAIN.replace("[[step]]\nid = \"merge\"", judge);
    let mut w = World::empty("criteria_again_verdict");
    let id = at_code(&mut w, "v", By3::You, &table);
    pass(&w, id, None);
    let c = |v, e: &str| Check {
        verdict: v,
        evidence: e.into(),
        by_checks: None,
    };
    w.pass(
        id,
        Report {
            criteria: None,
            judged: Some(Judged {
                version: 1,
                checks: vec![
                    c(Verdict::Met, "有"),
                    c(Verdict::NotMet, "找不到分隔符號的選項"),
                ],
            }),
        },
        json!({}),
    );
    write_again(&w, id, first());
    assert_eq!(at(&w, id), "等你 ok");
    let c = card(&w, id);
    assert_eq!(
        (&c["version"], &c["judged_version"]),
        (&json!(1), &Value::Null)
    );
    assert_eq!(
        c["items"][1]["verdict"],
        Value::Null,
        "上一份程式的判定不能掛在重寫的計畫上"
    );
}
