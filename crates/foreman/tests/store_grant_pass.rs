//! 授權：〔計畫審查通過後直接執行〕（plan）、〔檢查通過後自動合併〕（merge）勾了之後，走到關卡由程式同一筆過；
//! 沒勾、勾的不是這一輪、勾的不是這一版都照停著等你。寫授權的規則從資料檔那層直接送也擋得住。
//!
//! - 計畫：勾了之後才交、才審過的計畫才算（停在核准頁才勾、審計畫被跳過、表裡沒有審計畫都停）。
//! - 合併：PR 可合、PR 現在那一版就是勾的那一版；同一筆交回新的一版、程式自己併主分支那一版都不算。
//! - 三個呼叫點（交結果、按開始、勾授權）各一列；取消勾 merge 同一筆清掉程式自己併主分支那一版。
//! - 取消勾之後交的、審完又被重寫的計畫不算；凍結的表讀不出來只是不過，勾那一筆照樣寫進去。
//!
//! 邊界：真的資料檔與寫入的執行緒；網頁那層怎麼畫、怎麼組比對值見 `web_press_table.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::read::Reader;
use foreman::store::{
    Act, Actor, Check, GrantAct, GrantWhat, JobId, Move, PaceWrite, PrSaid, Read, Readable, Shelf,
    StoreError, WaitDone, WaitOn, WaitWrite,
};
use foreman_core::criteria::Report;
use foreman_core::decide::{Effect, Event, Note, Refusal, Status, Why};
use foreman_core::table::Value as Fact;
use std::collections::BTreeMap;
use store_common::readable;
use web_store::World;

/// 寫計畫（交條件）→ 審計畫（`review` 是真才審，不過退回寫計畫，最多 2 次）→ 核准計畫（鎖條件）→ 寫程式
/// → 推分支（交 PR）→ 等 CI（交 PR 可不可合，不過退回寫程式）→ 合併關卡 → 合併（不過退回等 CI）。
const GRANT: &str = r#"format = 4
name = "grant"
title = "授權走一遍"

[facts.review]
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
when = [{ fact = "review", op = "eq", value = true }]
on_fail = { back_to = "plan", max = 2 }

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"
locks_criteria = true

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "push"
kind = "program"
action = "fake-external"

[[step]]
id = "ci"
kind = "program"
action = "fake-external"
on_fail = { back_to = "code", max = 3 }

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
reject_to = "code"

[[step]]
id = "land"
kind = "program"
action = "fake-external"
on_fail = { back_to = "ci", max = 3 }
"#;

/// 表裡沒有審計畫那格。
const NO_REVIEW: &str = r#"format = 4
name = "no-review"
title = "沒有審計畫"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
"#;

/// 審計畫之後又有一格交計畫（審過的那份被重寫、沒人再審）才到核准計畫。
const PLAN_AFTER_REVIEW: &str = r#"format = 4
name = "plan-after-review"
title = "審完又改計畫"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
reads = ["plan"]
gives = ["review"]

[[step]]
id = "again"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"
"#;

/// 先看一眼（關卡）就到合併關卡：在本週外核准第一關，停在「該走下一格」，按開始連走才進合併關卡。
const LOOK_THEN_MERGE: &str = r#"format = 4
name = "look-merge"
title = "看一眼再合"

[[step]]
id = "a"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "look"
kind = "gate"
title = "看一眼"
ask = "mockup"
reject_to = "a"

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
reject_to = "a"

[[step]]
id = "land"
kind = "program"
action = "fake-external"
"#;

const P: Actor = Actor::Program;

fn open(w: &mut World, key: &'static str, table: &str, review: bool) -> JobId {
    w.open_with(key, "授權", table, true, |j| {
        if table == GRANT {
            j.given = BTreeMap::from([("review".to_string(), Fact::Bool(review))]);
        }
    })
}

fn now(w: &World, id: JobId) -> Readable {
    readable(w.reader.job(id).unwrap().unwrap())
}

fn version(w: &World, id: JobId) -> i64 {
    match w.reader.job(id).unwrap().unwrap() {
        Read::Ok(r) => r.row.version,
        Read::Unreadable(u) => u.version,
    }
}

/// 停在第幾格、為什麼（沒停回 `None`）；在跑回第幾格。
fn at(w: &World, id: JobId) -> Status {
    now(w, id).row.job.status
}

fn step_of(table: &str, id: &str) -> usize {
    let t = foreman_core::table::parse(table).unwrap();
    t.steps.iter().position(|s| s.id == id).unwrap()
}

fn running(w: &World, id: JobId, table: &str, step: &str) {
    let want = step_of(table, step);
    assert!(
        matches!(at(w, id), Status::Running { step, .. } if step == want),
        "要在跑 {step}，現在是 {:?}",
        at(w, id)
    );
}

fn at_gate(w: &World, id: JobId, table: &str, step: &str) {
    let want = step_of(table, step);
    assert!(
        matches!(at(w, id), Status::WaitingYou { step, why: Why::Gate, .. } if step == want),
        "要停在 {step}，現在是 {:?}",
        at(w, id)
    );
}

/// 在跑的那一格交回「過」；寫計畫那格順便交兩條條件。
fn pass(w: &World, id: JobId, pr: Option<PrSaid>) {
    let r = now(w, id);
    let run = r.row.job.status.run().unwrap();
    let step = match r.row.job.status {
        Status::Running { step, .. } => step,
        other => panic!("沒有在跑：{other:?}"),
    };
    let table = r.table.as_ref().unwrap();
    let gives = matches!(
        &table.steps[step].body,
        foreman_core::table::Body::Ai {
            gives_criteria: true,
            ..
        }
    );
    let report = Report {
        criteria: gives.then(|| vec!["甲".to_string(), "乙".to_string()]),
        judged: None,
    };
    let event = Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report,
    };
    w.h.apply(Act {
        pr,
        ..Act::new(id, event, P)
    })
    .unwrap();
}

fn fail(w: &World, id: JobId, pr: Option<PrSaid>) {
    let run = w.run(id);
    let event = Event::Failed {
        run,
        reason: "不過".to_string(),
    };
    w.h.apply(Act {
        pr,
        ..Act::new(id, event, P)
    })
    .unwrap();
}

fn pr(head: &str, state: &str) -> PrSaid {
    PrSaid {
        number: 7,
        url: "https://github.com/example/shop/pull/7".to_string(),
        head: head.to_string(),
        state: state.to_string(),
        updated_at: None,
        carried: false,
        others: None,
        latest: true,
        local_only: false,
        resolved: None,
        only_you: None,
    }
}

fn grant(
    w: &World,
    id: JobId,
    what: GrantWhat,
    on: bool,
    head: Option<&str>,
) -> Result<i64, StoreError> {
    w.h.grant(GrantAct {
        job: id,
        what,
        on,
        head: head.map(str::to_string),
        actor: Actor::Web {
            seen: version(w, id),
        },
        check: None,
    })
    .map(|a| a.version)
}

/// 歷史裡（誰, 那一筆）。
fn history(w: &World, id: JobId) -> Vec<(String, Note)> {
    w.reader
        .history(id)
        .unwrap()
        .into_iter()
        .map(|h| (h.actor, h.note))
        .collect()
}

fn passed_by_grant(w: &World, id: JobId) -> Vec<(String, String)> {
    history(w, id)
        .into_iter()
        .filter_map(|(by, n)| match n {
            Note::GrantPassed { what, .. } => Some((by, what)),
            _ => None,
        })
        .collect()
}

/// 寫計畫、審計畫都過（`review` 假的時審計畫被跳過）。
fn plan_and_review(w: &World, id: JobId, review: bool) {
    pass(w, id, None);
    if review {
        pass(w, id, None);
    }
}

#[test]
fn a_ticked_plan_that_passed_review_goes_on_in_the_same_write() {
    let mut w = World::empty("grant_plan_pass");
    let id = open(&mut w, "plan", GRANT, true);
    grant(&w, id, GrantWhat::Plan, true, None).unwrap();
    pass(&w, id, None);
    let before = version(&w, id);
    pass(&w, id, None);
    running(&w, id, GRANT, "code");
    // 審計畫交回那一筆、照授權過關那一筆：同一次送出，版本號加二（兩次寫入在同一筆交易）。
    assert_eq!(version(&w, id), before + 2);
    assert_eq!(
        passed_by_grant(&w, id),
        vec![("program".to_string(), "plan".to_string())]
    );
    let h = history(&w, id);
    let k = h
        .iter()
        .position(|(_, n)| matches!(n, Note::GrantPassed { .. }))
        .unwrap();
    assert!(matches!(&h[k + 1], (by, Note::Approved { .. }) if by == "program"));
    // 完成條件照樣在這時鎖住。
    assert!(h.iter().any(|(_, n)| matches!(
        n,
        Note::CriteriaLocked {
            version: 1,
            approved: true,
            ..
        }
    )));
}

#[test]
fn without_the_tick_the_plan_waits_for_you() {
    let mut w = World::empty("grant_plan_none");
    let id = open(&mut w, "plan", GRANT, true);
    plan_and_review(&w, id, true);
    at_gate(&w, id, GRANT, "ok");
    assert!(passed_by_grant(&w, id).is_empty());
}

#[test]
fn a_skipped_review_or_a_table_without_one_does_not_count() {
    let mut w = World::empty("grant_plan_skip");
    let skipped = open(&mut w, "skipped", GRANT, false);
    grant(&w, skipped, GrantWhat::Plan, true, None).unwrap();
    plan_and_review(&w, skipped, false);
    at_gate(&w, skipped, GRANT, "ok");

    let none = open(&mut w, "none", NO_REVIEW, false);
    grant(&w, none, GrantWhat::Plan, true, None).unwrap();
    pass(&w, none, None);
    at_gate(&w, none, NO_REVIEW, "ok");
    assert!(passed_by_grant(&w, skipped).is_empty() && passed_by_grant(&w, none).is_empty());
}

#[test]
fn review_failing_three_times_still_stops_as_failed() {
    let mut w = World::empty("grant_plan_fail");
    let id = open(&mut w, "plan", GRANT, true);
    grant(&w, id, GrantWhat::Plan, true, None).unwrap();
    for _ in 0..3 {
        pass(&w, id, None);
        fail(&w, id, None);
    }
    assert!(
        matches!(
            at(&w, id),
            Status::WaitingYou {
                why: Why::Failed { .. },
                ..
            }
        ),
        "{:?}",
        at(&w, id)
    );
}

#[test]
fn ticking_on_the_approve_page_does_not_approve_what_you_see() {
    let mut w = World::empty("grant_plan_late");
    let id = open(&mut w, "plan", GRANT, true);
    plan_and_review(&w, id, true);
    at_gate(&w, id, GRANT, "ok");
    grant(&w, id, GrantWhat::Plan, true, None).unwrap();
    at_gate(&w, id, GRANT, "ok");
    // 退回重寫：重寫的計畫審過就過。
    let run = w.run(id);
    w.h.apply(Act::new(
        id,
        Event::Reject {
            run,
            note: "再寫清楚".to_string(),
        },
        Actor::Web {
            seen: version(&w, id),
        },
    ))
    .unwrap();
    plan_and_review(&w, id, true);
    running(&w, id, GRANT, "code");
    assert_eq!(passed_by_grant(&w, id).len(), 1);
}

#[test]
fn ticking_then_editing_the_draft_on_the_approve_page_still_waits() {
    let mut w = World::empty("grant_plan_edit");
    let id = open(&mut w, "plan", GRANT, true);
    plan_and_review(&w, id, true);
    grant(&w, id, GrantWhat::Plan, true, None).unwrap();
    let event = Event::SetCriteria {
        items: vec!["丙".to_string()],
        why: "併成一條".to_string(),
    };
    w.h.apply(Act::new(
        id,
        event,
        Actor::Web {
            seen: version(&w, id),
        },
    ))
    .unwrap();
    at_gate(&w, id, GRANT, "ok");
    assert!(passed_by_grant(&w, id).is_empty());
}

#[test]
fn unticking_before_the_plan_is_written_waits_for_you() {
    let mut w = World::empty("grant_plan_untick");
    let id = open(&mut w, "plan", GRANT, true);
    grant(&w, id, GrantWhat::Plan, true, None).unwrap();
    grant(&w, id, GrantWhat::Plan, false, None).unwrap();
    plan_and_review(&w, id, true);
    at_gate(&w, id, GRANT, "ok");
    assert!(passed_by_grant(&w, id).is_empty());
}

/// 審過之後計畫又被另一格重寫：最後交的那份沒審過，照停著（拿掉「交計畫 < 審計畫」會過）。
#[test]
fn a_plan_rewritten_after_its_review_waits_for_you() {
    let mut w = World::empty("grant_plan_after_review");
    let id = open(&mut w, "plan", PLAN_AFTER_REVIEW, false);
    grant(&w, id, GrantWhat::Plan, true, None).unwrap();
    for _ in 0..3 {
        pass(&w, id, None);
    }
    at_gate(&w, id, PLAN_AFTER_REVIEW, "ok");
    assert!(passed_by_grant(&w, id).is_empty());
}

/// 凍結的表讀不出來：照勾判不了就不過，勾照樣寫進去，不讓整筆寫入失敗。
#[test]
fn an_unreadable_table_does_not_fail_the_write() {
    let mut w = World::empty("grant_plan_bad_table");
    let id = open(&mut w, "plan", GRANT, true);
    plan_and_review(&w, id, true);
    at_gate(&w, id, GRANT, "ok");
    w.exec(
        "UPDATE snapshots SET body = x'00' WHERE fingerprint = (SELECT fingerprint FROM jobs WHERE id = ?1)",
        [id],
    );
    let before = version(&w, id);
    let after = grant(&w, id, GrantWhat::Plan, true, None).unwrap();
    assert_eq!(after, before + 1, "勾那一筆照樣寫進去");
    assert!(passed_by_grant(&w, id).is_empty());
}

/// 停在核准頁改完成條件草稿：「從什麼時候開始等你」照留，不因為改了條件重算。
#[test]
fn editing_the_draft_keeps_when_it_started_waiting() {
    let mut w = World::empty("grant_plan_waiting_since");
    let id = open(&mut w, "plan", GRANT, true);
    w.at(30);
    plan_and_review(&w, id, true);
    at_gate(&w, id, GRANT, "ok");
    let since = now(&w, id).row.waiting_since;
    assert!(since.is_some());
    w.at(5);
    let event = Event::SetCriteria {
        items: vec!["丙".to_string()],
        why: "併成一條".to_string(),
    };
    w.h.apply(Act::new(
        id,
        event,
        Actor::Web {
            seen: version(&w, id),
        },
    ))
    .unwrap();
    assert_eq!(now(&w, id).row.waiting_since, since);
}

/// 走到推分支那格、交 PR（檢查中）；回在跑等 CI 那時。
fn to_ci(w: &mut World, key: &'static str, head: &str) -> JobId {
    let id = open(w, key, GRANT, true);
    plan_and_review(w, id, true);
    w.approve(id);
    pass(w, id, None);
    pass(w, id, Some(pr(head, "checking")));
    running(w, id, GRANT, "ci");
    id
}

#[test]
fn a_ticked_merge_goes_on_when_ci_passes_the_same_version() {
    let mut w = World::empty("grant_merge_same");
    let id = to_ci(&mut w, "merge", "a1");
    grant(&w, id, GrantWhat::Merge, true, Some("a1")).unwrap();
    pass(&w, id, Some(pr("a1", "mergeable")));
    running(&w, id, GRANT, "land");
    assert_eq!(
        passed_by_grant(&w, id),
        vec![("program".to_string(), "merge".to_string())]
    );
    // 合併那格派出去了。
    let land = step_of(GRANT, "land");
    let effects = w.reader.open_effects().unwrap();
    assert!(
        effects.iter().any(
            |e| e.job == id && matches!(e.effect, Ok(Effect::Run { step, .. }) if step == land)
        )
    );
}

/// 使用者在〔對話〕說的話還沒有 AI 讀到：勾著也停；讀到了照舊自己合。
#[test]
fn a_ticked_merge_waits_while_your_words_are_unheard() {
    let mut w = World::empty("grant_merge_words");
    for (key, heard) in [("沒讀到", false), ("讀到了", true)] {
        let id = to_ci(&mut w, key, "a1");
        grant(&w, id, GrantWhat::Merge, true, Some("a1")).unwrap();
        w.you_said(id, "按鈕改成藍色");
        if heard {
            w.all_heard(id);
            w.all_sorted(id);
        }
        pass(&w, id, Some(pr("a1", "mergeable")));
        if heard {
            running(&w, id, GRANT, "land");
        } else {
            at_gate(&w, id, GRANT, "merge");
            assert!(passed_by_grant(&w, id).is_empty());
        }
    }
}

#[test]
fn a_new_version_in_the_very_write_that_reaches_the_gate_stops() {
    let mut w = World::empty("grant_merge_new");
    let id = to_ci(&mut w, "merge", "a1");
    grant(&w, id, GrantWhat::Merge, true, Some("a1")).unwrap();
    // 交回之前資料檔記的是勾的那一版、而且已經可合：比的若是推之前的舊版，這一筆就會誤過。
    w.exec("UPDATE prs SET state = 'mergeable' WHERE job_id = ?1", [id]);
    pass(&w, id, Some(pr("b2", "mergeable")));
    at_gate(&w, id, GRANT, "merge");
    assert!(passed_by_grant(&w, id).is_empty());
}

#[test]
fn ticking_while_already_at_the_merge_gate_passes_at_once() {
    let mut w = World::empty("grant_merge_at_gate");
    let id = to_ci(&mut w, "merge", "a1");
    pass(&w, id, Some(pr("a1", "mergeable")));
    at_gate(&w, id, GRANT, "merge");
    grant(&w, id, GrantWhat::Merge, true, Some("a1")).unwrap();
    running(&w, id, GRANT, "land");
}

#[test]
fn a_main_branch_catch_up_after_you_pressed_merge_is_not_the_ticked_version() {
    let mut w = World::empty("grant_merge_carried");
    let id = to_ci(&mut w, "merge", "a1");
    grant(&w, id, GrantWhat::Merge, true, Some("a1")).unwrap();
    // AI 推了新的一版 b2，CI 過了停在合併頁；你按〔合併〕同意 b2。
    pass(&w, id, Some(pr("b2", "mergeable")));
    at_gate(&w, id, GRANT, "merge");
    let run = w.run(id);
    w.h.apply(Act {
        check: Some(Check::Pr {
            number: 7,
            head: Some("b2".to_string()),
            approve: true,
        }),
        ..Act::new(
            id,
            Event::Approve { run },
            Actor::Web {
                seen: version(&w, id),
            },
        )
    })
    .unwrap();
    running(&w, id, GRANT, "land");
    // 合併那格自己併主分支成 c3，c3 的 CI 紅、退回等 CI；再綠就走回合併關卡。
    let carried = PrSaid {
        carried: true,
        ..pr("c3", "checking")
    };
    fail(&w, id, Some(carried));
    running(&w, id, GRANT, "ci");
    pass(&w, id, Some(pr("c3", "mergeable")));
    at_gate(&w, id, GRANT, "merge");
    assert!(passed_by_grant(&w, id).is_empty());
}

#[test]
fn unticking_merge_clears_the_carried_version() {
    let mut w = World::empty("grant_merge_off");
    let id = to_ci(&mut w, "merge", "a1");
    grant(&w, id, GrantWhat::Merge, true, Some("a1")).unwrap();
    w.exec("UPDATE prs SET carried_head = 'c3' WHERE job_id = ?1", [id]);
    grant(&w, id, GrantWhat::Merge, false, None).unwrap();
    let carried: Option<String> = w
        .sql
        .query_row(
            "SELECT carried_head FROM prs WHERE job_id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(carried, None);
    let reader = Reader::open(&w.db).unwrap();
    assert!(!reader.carried_allowed(id).unwrap());
    assert!(
        !reader
            .approved_heads(id)
            .unwrap()
            .contains(&"a1".to_string()),
        "取消勾之後勾的那一版不再算同意"
    );
}

#[test]
fn pressing_start_into_the_merge_gate_passes_by_the_tick() {
    let mut w = World::empty("grant_merge_start");
    let id = open(&mut w, "look", LOOK_THEN_MERGE, false);
    pass(&w, id, None);
    at_gate(&w, id, LOOK_THEN_MERGE, "look");
    w.put(
        "prs",
        serde_json::json!({"job_id": id, "number": 7, "url": "https://github.com/example/shop/pull/7",
            "head": "a1", "state": "mergeable", "updated_at": 1}),
    );
    grant(&w, id, GrantWhat::Merge, true, Some("a1")).unwrap();
    // 移出本週再核准第一關：停在「該走下一格」；移回本週按開始，連走進合併關卡，同一筆照勾過。
    w.shelve(id, Shelf::Later);
    w.approve(id);
    assert!(
        matches!(at(&w, id), Status::Ready { .. }),
        "{:?}",
        at(&w, id)
    );
    w.shelve(id, Shelf::ThisWeek);
    w.mv(id, Move::Start);
    running(&w, id, LOOK_THEN_MERGE, "land");
    assert_eq!(passed_by_grant(&w, id).len(), 1);
}

/// 放著等的時候你核准了第一關、也先同意合併：條件到了接著走，合併那關照先前的同意過；
/// 額度不准時整段退掉，關卡沒過、什麼都沒開始。拿掉 `waits.rs` 的 `finish`、或先做後問那段會紅。
#[test]
fn a_job_that_waited_passes_by_the_tick_or_not_at_all() {
    let mut w = World::empty("grant_merge_waited");
    let id = open(&mut w, "look", LOOK_THEN_MERGE, false);
    pass(&w, id, None);
    w.put(
        "prs",
        serde_json::json!({"job_id": id, "number": 7, "url": "https://github.com/example/shop/pull/7",
            "head": "a1", "state": "mergeable", "updated_at": 1}),
    );
    grant(&w, id, GrantWhat::Merge, true, Some("a1")).unwrap();
    let set = WaitWrite::Set {
        job: id,
        seen: version(&w, id),
        on: WaitOn::Date(web_store::ago(2_900)),
    };
    w.h.wait(set).unwrap();
    w.approve(id);
    let before = at(&w, id);
    assert!(matches!(before, Status::Ready { .. }), "{before:?}");
    w.at(2_800);
    let why = "讀不到".to_string();
    w.h.pace(PaceWrite::Missed { why }).unwrap();
    let held = w.h.wait(WaitWrite::Arrive { job: id }).unwrap();
    assert_eq!(held, WaitDone::Held { noted: true });
    assert_eq!(at(&w, id), before);
    assert!(passed_by_grant(&w, id).is_empty());
    w.h.pace(PaceWrite::IgnorePace(true)).unwrap();
    w.h.wait(WaitWrite::Arrive { job: id }).unwrap();
    running(&w, id, LOOK_THEN_MERGE, "land");
    assert_eq!(passed_by_grant(&w, id).len(), 1);
}

#[test]
fn the_write_layer_refuses_what_the_page_would_not_draw() {
    let mut w = World::empty("grant_refuse");
    let id = to_ci(&mut w, "merge", "a1");
    let refused = |r: Result<i64, StoreError>, what: &str| {
        assert!(
            matches!(r, Err(StoreError::Refused(Refusal::NotNow))),
            "{what}：{r:?}"
        );
    };
    // 勾 merge 沒帶那一版、帶的不是現在那一版。
    refused(grant(&w, id, GrantWhat::Merge, true, None), "沒帶那一版");
    refused(
        grant(&w, id, GrantWhat::Merge, true, Some("zz")),
        "不是現在那一版",
    );
    // 程式送的不收。
    let by_program = w.h.grant(GrantAct {
        job: id,
        what: GrantWhat::Plan,
        on: true,
        head: None,
        actor: P,
        check: None,
    });
    assert!(matches!(
        by_program,
        Err(StoreError::Refused(Refusal::NotNow))
    ));
    // 跟現在一樣：沒勾過再取消勾、勾了再勾同一版。
    refused(grant(&w, id, GrantWhat::Plan, false, None), "沒勾過再取消");
    grant(&w, id, GrantWhat::Merge, true, Some("a1")).unwrap();
    refused(
        grant(&w, id, GrantWhat::Merge, true, Some("a1")),
        "同一版再勾",
    );
    // AI 推了新的一版：再勾新那版收下。
    pass(&w, id, Some(pr("b2", "mergeable")));
    grant(&w, id, GrantWhat::Merge, true, Some("b2")).unwrap();
    running(&w, id, GRANT, "land");

    // 沒 PR 的不收 merge。
    let bare = open(&mut w, "bare", GRANT, true);
    refused(grant(&w, bare, GrantWhat::Merge, true, Some("a1")), "沒 PR");
    // 放棄了的不收。
    w.mv(
        bare,
        Move::Drop {
            reason: foreman::store::Words::new("不做了").unwrap(),
        },
    );
    let finished = grant(&w, bare, GrantWhat::Plan, true, None);
    assert!(
        matches!(finished, Err(StoreError::Refused(Refusal::Finished))),
        "{finished:?}"
    );
}
