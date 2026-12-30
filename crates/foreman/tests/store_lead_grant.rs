//! 統籌工作的〔子線計畫審過就直接做〕（`children_plan`）：勾一次，底下的計畫審過就由程式過，勾的當下已經停著的也過。
//! 該停的照停：標了要使用者本人看、完成條件變了、計畫沒審過、審計畫的 AI 沒被問過要不要先給使用者看、審過之後換過步驟表或用指令改過完成條件。
//! 每種都走兩條路：停著時才勾（勾上那一筆去看底下的），與勾著才走到核准計畫。
//!
//! 邊界：真的資料檔與寫入的執行緒，直接從寫入那層送。網頁那個框列不列、按了有沒有用在 `web_press_table.rs` 的 `a_lead_gets_its_own_tick`，畫在哪由真瀏覽器檢查（`scripts/web-check.mjs` 的 `checkLead`）看。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::said::{Gave, Said};
use foreman::store::{
    Act, Actor, Applied, By, Changed, GrantAct, GrantWhat, JobId, LookAct, Move, NewJob, Off,
    Opening, PrSaid, Publish, Readable, Shelf, StoreError, SwitchAct, SwitchHow, Words,
};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Note, Refusal, Status, Why};
use foreman_core::table::Value as Fact;
use std::collections::BTreeMap;
use store_common::{drop_job, new_job, readable, snapshot_of};
use web_store::World;

/// 停在開著的那一格的統籌工作。
const LEAD: &str = r#"format = 12
name = "lead-demo"
title = "統籌"

[[step]]
id = "run"
kind = "children"
open = true
"#;

/// 方向 → 計畫（交完成條件）→ 審計畫（`audit` 給否就跳過）→ 核准計畫 → 寫程式 → 合併（退回到寫計畫）→ 收尾。
const TABLE: &str = r#"format = 5
name = "kid"
title = "底下的一件"

[facts.risk]
type = "string"
given = true

[facts.audit]
type = "bool"
given = true

[[step]]
id = "say"
kind = "ai"
prompt = "p/a.md"
gives = ["direction"]

[[step]]
id = "dir"
kind = "gate"
title = "方向確認"
ask = "confirm_direction"
reject_to = "say"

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
gives = ["review"]
on_fail = { back_to = "plan", max = 3 }
when = [{ fact = "audit", op = "eq", value = true }]

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"
locks_criteria = true
when = [{ fact = "risk", op = "ne", value = "low" }]

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
reject_to = "plan"

[[step]]
id = "land"
kind = "ai"
prompt = "p/a.md"
"#;

/// 題目問過「要不要先給使用者看」的，與舊版沒問的。
const ASKS: &str = "審一次，交 `look_first`。";
const SILENT: &str = "審一次。";
const NO: Option<&str> = Some("不用");
/// 由統籌工作放行的（`Look::by`）。
const LEADS: Option<&str> = Some("children_plan");

fn now(w: &World, id: JobId) -> Readable {
    readable(w.reader.job(id).unwrap().unwrap())
}

fn version(w: &World, id: JobId) -> i64 {
    now(w, id).row.version
}

fn web(w: &World, id: JobId) -> Actor {
    let seen = version(w, id);
    Actor::Web { seen }
}

fn cli(w: &World, id: JobId) -> Actor {
    let seen = version(w, id);
    Actor::Cli { seen }
}

fn lead(w: &mut World, key: &'static str) -> JobId {
    w.open(key, "門市庫存上線", LEAD, true)
}

fn kid_of(table: &str, title: &str, prompt: &str, audit: bool) -> NewJob {
    let risk = Fact::Str("high".to_string());
    NewJob {
        snapshot: snapshot_of(table, prompt),
        given: BTreeMap::from([
            ("risk".to_string(), risk),
            ("audit".to_string(), Fact::Bool(audit)),
        ]),
        opening: Opening::StartNow,
        ..new_job(title)
    }
}

fn kid(w: &World, lead: JobId, title: &str) -> JobId {
    let new = kid_of(TABLE, title, ASKS, true);
    w.h.open_job_under(new, Some(lead)).unwrap()
}

/// 停或跑在哪一格；停著的前面加「停」，核准了但還不能開始的加「等」。
fn at(w: &World, id: JobId) -> String {
    let r = now(w, id);
    let name = |s: usize| r.table.as_ref().unwrap().steps[s].id.clone();
    match r.row.job.status {
        Status::Running { step, .. } => name(step),
        Status::Ready { step } | Status::Halted { step } => format!("等 {}", name(step)),
        Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } => format!("停 {}", name(step)),
        other => panic!("{other:?}"),
    }
}

/// 在跑的那格交「過」；審計畫那格答 `look`，寫計畫那格交 `criteria`，寫程式那格交一個可以合的 PR。
fn give(w: &World, id: JobId, look: Option<&str>, criteria: &str) {
    let (run, step) = (w.run(id), at(w, id));
    let report = Report {
        criteria: (step == "plan").then(|| vec![criteria.to_string()]),
        ..Report::default()
    };
    let lines = look.map(|l| ("look_first".to_string(), l.into()));
    let said = Said::Gave(Gave {
        lines: lines.into_iter().collect(),
        ..Gave::default()
    });
    let pr = (step == "code").then(|| PrSaid {
        number: 7,
        url: "https://github.com/example/shop/pull/7".to_string(),
        head: "a1".to_string(),
        state: "mergeable".to_string(),
        updated_at: None,
        carried: false,
        others: None,
        latest: true,
        local_only: false,
        resolved: None,
        only_you: None,
    });
    let event = Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report,
    };
    w.h.apply(Act {
        said: Some(said),
        pr,
        ..Act::new(id, event, Actor::Program)
    })
    .unwrap();
}

/// 走到在寫計畫（方向由使用者確認）。
fn to_plan(w: &World, id: JobId) {
    give(w, id, None, "");
    assert_eq!(at(w, id), "停 dir");
    w.approve(id);
    assert_eq!(at(w, id), "plan");
}

/// 寫完計畫、審過（答 `look`）。
fn plan_reviewed(w: &World, id: JobId, look: Option<&str>) {
    assert_eq!(at(w, id), "plan");
    give(w, id, None, "甲");
    give(w, id, look, "");
}

/// 走到停在核准計畫。
fn to_ok(w: &World, id: JobId) {
    to_plan(w, id);
    plan_reviewed(w, id, NO);
    assert_eq!(at(w, id), "停 ok");
}

fn send(
    w: &World,
    job: JobId,
    what: GrantWhat,
    on: bool,
    actor: Actor,
) -> Result<Applied, StoreError> {
    w.h.grant(GrantAct {
        job,
        what,
        on,
        head: None,
        actor,
        check: None,
    })
}

fn tick(w: &World, lead: JobId, on: bool) -> Applied {
    send(w, lead, GrantWhat::ChildrenPlan, on, web(w, lead)).unwrap()
}

/// 統籌的歷史記了哪幾件由程式過，照順序。
fn noted(w: &World, lead: JobId) -> Vec<(JobId, String)> {
    (w.reader.history(lead).unwrap().into_iter())
        .filter_map(|h| match h.note {
            Note::ChildPlanPassed { job, title } => {
                assert_eq!(h.actor, "program");
                Some((job, title))
            }
            _ => None,
        })
        .collect()
}

/// 那件自己的歷史：由程式照哪一格授權過的。
fn passed(w: &World, id: JobId) -> Vec<String> {
    (w.reader.history(id).unwrap().into_iter())
        .filter_map(|h| match h.note {
            Note::GrantPassed { what, .. } => Some(what),
            _ => None,
        })
        .collect()
}

fn ids(w: &World, lead: JobId) -> Vec<JobId> {
    noted(w, lead).into_iter().map(|(id, _)| id).collect()
}

fn mark(w: &World, id: JobId, on: bool) {
    let (why, actor) = match on {
        true => (Words::new("會用到正式帳號"), cli(w, id)),
        false => (None, web(w, id)),
    };
    w.h.look(LookAct {
        job: id,
        on,
        why,
        actor,
        editor: false,
    })
    .unwrap();
}

fn publish(w: &World, prompt: &str) {
    let act = Publish {
        snapshot: snapshot_of(TABLE, prompt),
        trial: false,
        why: Words::new("改題目").unwrap(),
    };
    w.h.publish_table(act, By::Cli).unwrap();
}

/// 換到第 2 版，停在原本那一關。
fn switch(w: &World, id: JobId) {
    w.h.switch_table(SwitchAct {
        job: id,
        to: 2,
        how: SwitchHow::MoveOn,
        why: Words::new("照新版").unwrap(),
        seen: version(w, id),
        by: By::Cli,
    })
    .unwrap();
}

/// 叫它再判一次過不過得了：移到以後再移回來，什麼內容都沒變。
fn look_again(w: &World, id: JobId) {
    w.shelve(id, Shelf::Later);
    w.shelve(id, Shelf::ThisWeek);
}

/// 沒勾、勾著、勾了又取消 × 計畫在那之前審過、之後審過。
#[test]
fn a_tick_lets_reviewed_plans_through_until_it_is_taken_back() {
    let mut w = World::empty("lead-basic");
    let cases = [
        ("none", false, false, "停 ok", "停 ok"),
        ("on", true, false, "code", "code"),
        ("back", true, true, "code", "停 ok"),
    ];
    for (key, on, back, before, after) in cases {
        let top = lead(&mut w, key);
        let (early, late) = (kid(&w, top, "先審過"), kid(&w, top, "後審過"));
        to_ok(&w, early);
        to_plan(&w, late);
        if on {
            tick(&w, top, true);
        }
        if back {
            tick(&w, top, false);
        }
        plan_reviewed(&w, late, NO);
        assert_eq!(
            (at(&w, early), at(&w, late)),
            (before.into(), after.into()),
            "{key}"
        );
        let mut want = Vec::new();
        for (id, title, at) in [(early, "先審過", before), (late, "後審過", after)] {
            let by = if at == "code" {
                vec!["children_plan"]
            } else {
                vec![]
            };
            assert_eq!(passed(&w, id), by, "{key} {title}");
            if at == "code" {
                want.push((id, title.to_string()));
            }
        }
        assert_eq!(noted(&w, top), want, "{key}：過一件記一筆");
    }
}

/// 該停的每一種，停著時才勾與勾著才走到都停；統籌的歷史一筆都沒有。
#[test]
fn what_must_stop_still_stops_on_both_ways_in() {
    // 走到停在核准計畫之前、`tick` 在哪裡叫由這裡決定。
    type Walk = fn(&World, JobId, &dyn Fn());
    let new = |prompt: &str, audit: bool| kid_of(TABLE, "一件", prompt, audit);
    let cases: [(&str, NewJob, Walk); 10] = [
        ("標了", new(ASKS, true), |w, id, tick| {
            mark(w, id, true);
            to_plan(w, id);
            tick();
            plan_reviewed(w, id, NO);
        }),
        ("審的人說要", new(ASKS, true), |w, id, tick| {
            to_plan(w, id);
            tick();
            plan_reviewed(w, id, Some("會刪資料"));
        }),
        ("審的人沒答", new(ASKS, true), |w, id, tick| {
            to_plan(w, id);
            tick();
            plan_reviewed(w, id, None);
        }),
        ("沒審過", new(ASKS, false), |w, id, tick| {
            to_plan(w, id);
            tick();
            give(w, id, None, "甲");
        }),
        ("題目沒問過", new(SILENT, true), |w, id, tick| {
            to_plan(w, id);
            tick();
            plan_reviewed(w, id, None);
        }),
        // 審過第一版，重寫的那版跳過審查（直接把條件改成不成立）。
        ("最後一版沒審過", new(ASKS, true), |w, id, tick| {
            to_ok(w, id);
            let sql = "UPDATE jobs SET state = json_set(state, '$.facts.audit', json('false')), version = version + 1 WHERE id = ?1";
            w.exec(sql, [id]);
            let (run, note) = (w.run(id), "重寫".to_string());
            w.event(id, Event::Reject { run, note }, web(w, id));
            tick();
            give(w, id, None, "甲");
        }),
        ("只有一格問過", two_reviews(), |w, id, tick| {
            to_plan(w, id);
            tick();
            plan_reviewed(w, id, NO);
            give(w, id, None, "");
        }),
        (
            "審過後用指令改完成條件",
            new(ASKS, true),
            |w, id, tick| {
                to_ok(w, id);
                edit_criteria(w, id, cli(w, id));
                tick();
                look_again(w, id);
            },
        ),
        ("完成條件變了", new(ASKS, true), |w, id, tick| {
            to_ok(w, id);
            w.approve(id);
            give(w, id, None, "");
            assert_eq!(at(w, id), "停 merge");
            let (run, note) = (w.run(id), "重寫".to_string());
            w.event(id, Event::Reject { run, note }, web(w, id));
            tick();
            give(w, id, None, "乙");
            give(w, id, NO, "");
        }),
        (
            "審過後換過步驟表",
            new(SILENT, true),
            |w, id, tick| {
                to_plan(w, id);
                plan_reviewed(w, id, None);
                tick();
                // 第 2 版的題目問過：換過去之後只有「先後」擋得住。
                publish(w, ASKS);
                switch(w, id);
                look_again(w, id);
            },
        ),
    ];
    for (n, (name, new, walk)) in cases.into_iter().enumerate() {
        for late in [false, true] {
            let mut w = World::empty(&format!("lead-stops-{n}-{late}"));
            if name == "審過後換過步驟表" {
                publish(&w, SILENT);
            }
            let top = lead(&mut w, "lead");
            let id = w.h.open_job_under(new.clone(), Some(top)).unwrap();
            let on = || {
                tick(&w, top, true);
            };
            walk(&w, id, if late { &|| {} } else { &on });
            assert_eq!(at(&w, id), "停 ok", "{name}");
            if late {
                on();
                assert_eq!(at(&w, id), "停 ok", "{name}，停著時才勾");
            }
            assert_eq!(noted(&w, top), [], "{name}");
        }
    }
}

/// 兩格審計畫，只有第一格的題目問過。
fn two_reviews() -> NewJob {
    let gate = "[[step]]\nid = \"ok\"";
    let more =
        "[[step]]\nid = \"review-2\"\nkind = \"ai\"\nprompt = \"p/b.md\"\ngives = [\"review\"]\n\n";
    let table = TABLE.replace(gate, &format!("{more}{gate}"));
    let read = |path: &str| Ok(if path == "p/a.md" { ASKS } else { SILENT }.to_string());
    let snapshot = foreman_core::snapshot::freeze(&table, &read).unwrap().0;
    NewJob {
        snapshot,
        ..kid_of(TABLE, "一件", ASKS, true)
    }
}

fn edit_criteria(w: &World, id: JobId, actor: Actor) {
    let event = Event::SetCriteria {
        items: vec!["審的人沒看過的".to_string()],
        why: "想到的".to_string(),
    };
    w.event(id, event, actor);
}

/// 使用者自己在網頁改過完成條件的草稿：他看著改的，勾了照過。
#[test]
fn criteria_the_user_edited_on_the_page_go_through() {
    let mut w = World::empty("lead-criteria");
    let top = lead(&mut w, "lead");
    let id = kid(&w, top, "一件");
    to_ok(&w, id);
    edit_criteria(&w, id, web(&w, id));
    tick(&w, top, true);
    assert_eq!((at(&w, id).as_str(), ids(&w, top)), ("code", vec![id]));
}

/// 統籌的狀態讀不懂：底下的照樣寫得進去，停在核准計畫。
#[test]
fn a_lead_that_cannot_be_read_does_not_block_its_jobs() {
    let mut w = World::empty("lead-broken");
    let top = lead(&mut w, "lead");
    let id = kid(&w, top, "一件");
    tick(&w, top, true);
    to_plan(&w, id);
    let sql = "UPDATE jobs SET state = json_set(state, '$.status.open', 'x'), version = version + 1 WHERE id = ?1";
    w.exec(sql, [top]);
    plan_reviewed(&w, id, NO);
    assert_eq!(at(&w, id), "停 ok");
}

/// 換過步驟表之後重寫、重新審過，就照勾過。
#[test]
fn a_plan_reviewed_again_after_the_switch_goes_through() {
    let mut w = World::empty("lead-switch");
    publish(&w, SILENT);
    let top = lead(&mut w, "lead");
    let new = kid_of(TABLE, "一件", SILENT, true);
    let id = w.h.open_job_under(new, Some(top)).unwrap();
    publish(&w, ASKS);
    tick(&w, top, true);
    to_plan(&w, id);
    plan_reviewed(&w, id, None);
    switch(&w, id);
    let (run, note) = (w.run(id), "重寫".to_string());
    w.event(id, Event::Reject { run, note }, web(&w, id));
    plan_reviewed(&w, id, NO);
    assert_eq!((at(&w, id).as_str(), ids(&w, top)), ("code", vec![id]));
}

/// 沒有審計畫那一格的表：沒有人問過，照停。
#[test]
fn a_table_without_a_plan_review_stops() {
    let mut w = World::empty("lead-no-review");
    let at_review = TABLE.find("[[step]]\nid = \"review\"").unwrap();
    let at_ok = TABLE.find("[[step]]\nid = \"ok\"").unwrap();
    let table = format!("{}{}", &TABLE[..at_review], &TABLE[at_ok..])
        .replace("[facts.audit]\ntype = \"bool\"\ngiven = true\n\n", "");
    let top = lead(&mut w, "lead");
    let mut new = kid_of(&table, "一件", ASKS, true);
    new.given.remove("audit");
    let id = w.h.open_job_under(new, Some(top)).unwrap();
    tick(&w, top, true);
    to_plan(&w, id);
    give(&w, id, None, "甲");
    assert_eq!(at(&w, id), "停 ok");
    assert!(!says_pass(&w, id));
}

/// 只收使用者在網頁按的，而且只有停在開著的那一格的統籌工作收；不收的什麼都沒寫。
#[test]
fn only_the_user_on_the_page_and_only_an_open_lead() {
    let mut w = World::empty("lead-who");
    let what = GrantWhat::ChildrenPlan;
    let top = lead(&mut w, "lead");
    let refuse = |r: Result<Applied, StoreError>, name: &str| {
        assert!(
            matches!(r, Err(StoreError::Refused(Refusal::NotNow))),
            "{name}：{r:?}"
        );
    };
    for on in [true, false] {
        // 取消也要在勾著的時候試，不然擋下來的是「跟現在一樣」。
        if !on {
            tick(&w, top, true);
        }
        let before = version(&w, top);
        refuse(send(&w, top, what, on, cli(&w, top)), "指令");
        refuse(send(&w, top, what, on, Actor::Program), "程式");
        refuse(send(&w, top, what, !on, web(&w, top)), "跟現在一樣");
        assert_eq!(version(&w, top), before);
    }
    tick(&w, top, false);

    let plain = w.open_with("plain", "一般工作", TABLE, true, |j| {
        j.given = kid_of(TABLE, "", ASKS, true).given;
    });
    refuse(send(&w, plain, what, true, web(&w, plain)), "一般工作");
    let list = lead(&mut w, "list");
    let sql = "UPDATE jobs SET state = json_remove(state, '$.status.open'), version = version + 1 WHERE id = ?1";
    w.exec(sql, [list]);
    refuse(send(&w, list, what, true, web(&w, list)), "照清單開的");
    let gone = lead(&mut w, "gone");
    drop_job(&w.h, gone, "不做了", web(&w, gone)).unwrap();
    let r = send(&w, gone, what, true, web(&w, gone));
    assert!(
        matches!(r, Err(StoreError::Refused(Refusal::Finished))),
        "{r:?}"
    );
}

/// 勾上只推停在核准計畫、只靠統籌的勾過得了的：停在方向、停在合併、自己開著〔做到好〕的都不動，連過得了的也不動。
/// 停著卻過得了，平常只有換過步驟表才會有（換版不叫過關）；這裡直接把那件自己的勾寫進資料檔。
#[test]
fn ticking_moves_nothing_but_waiting_plans() {
    let mut w = World::empty("lead-only-plans");
    let top = lead(&mut w, "lead");
    let [dir, merge, through, plan] = ["方向", "合併", "做到好", "計畫"].map(|t| kid(&w, top, t));
    give(&w, dir, None, "");
    to_ok(&w, merge);
    w.approve(merge);
    give(&w, merge, None, "");
    to_ok(&w, through);
    to_ok(&w, plan);
    let sql = "INSERT INTO grants (job_id, what, given, head, actor, at) VALUES (?1, ?2, 1, ?3, 'web', 1)";
    w.exec(sql, (merge, "merge", Some("a1")));
    w.exec(sql, (through, "through", None::<&str>));
    let before = [dir, merge, through].map(|id| version(&w, id));

    tick(&w, top, true);
    assert_eq!([dir, merge, through].map(|id| version(&w, id)), before);
    assert_eq!(
        [dir, merge, through, plan].map(|id| at(&w, id)),
        ["停 dir", "停 merge", "停 ok", "code"]
    );
    assert_eq!(ids(&w, top), [plan]);
    // 那兩件真的過得了：叫它們自己判就會走，表示上面不是本來就停得住。
    for id in [merge, through] {
        look_again(&w, id);
        assert!(!at(&w, id).starts_with('停'), "{}", at(&w, id));
    }
}

/// 三件停著時勾一次：三件都走、統籌三筆，回的版本號就是資料檔裡的（接著按才不會說畫面過期）。通知四件各一則。
#[test]
fn one_tick_moves_all_that_wait_and_tells_the_page() {
    let mut w = World::empty("lead-three");
    let top = lead(&mut w, "lead");
    let kids = ["一", "二", "三"].map(|t| kid(&w, top, t));
    for id in kids {
        to_ok(&w, id);
    }
    let changes = w.h.subscribe().unwrap();
    let applied = tick(&w, top, true);
    assert_eq!(kids.map(|id| at(&w, id)), ["code", "code", "code"]);
    assert_eq!(ids(&w, top), kids);
    assert_eq!(applied.version, version(&w, top));
    let mut want = vec![(top, applied.version)];
    want.extend(kids.map(|id| (id, version(&w, id))));
    assert_eq!(told(&changes), want);
    send(
        &w,
        top,
        GrantWhat::ChildrenPlan,
        false,
        Actor::Web {
            seen: applied.version,
        },
    )
    .unwrap();
}

fn told(changes: &std::sync::mpsc::Receiver<Changed>) -> Vec<(JobId, i64)> {
    (changes.try_iter())
        .map(|c| match c {
            Changed::Job { job, version } => (job, version),
            Changed::Page => panic!("不該叫整頁重抓"),
        })
        .collect()
}

/// 底下的審過、拿掉標記過了：那件與統籌都通知。沒有跟著變的只通知自己。
#[test]
fn a_plan_passing_tells_the_lead_too() {
    let mut w = World::empty("lead-told");
    let top = lead(&mut w, "lead");
    let (a, b) = (kid(&w, top, "一"), kid(&w, top, "二"));
    tick(&w, top, true);
    to_plan(&w, a);
    give(&w, a, None, "甲");
    mark(&w, b, true);
    to_ok(&w, b);
    let changes = w.h.subscribe().unwrap();
    give(&w, a, NO, "");
    assert_eq!(
        told(&changes),
        [(a, version(&w, a)), (top, version(&w, top))]
    );
    mark(&w, b, false);
    assert_eq!(at(&w, b), "code");
    assert_eq!(
        told(&changes),
        [(b, version(&w, b)), (top, version(&w, top))]
    );
    give(&w, a, None, "");
    assert_eq!(told(&changes), [(a, version(&w, a))]);
}

/// 有一件寫不進歷史：勾與先過的那幾件全部不算，資料檔跟之前一樣，也不通知。
#[test]
fn all_of_it_or_none_of_it() {
    let mut w = World::empty("lead-atomic");
    let top = lead(&mut w, "lead");
    let kids = ["一", "二", "三"].map(|t| kid(&w, top, t));
    for id in kids {
        to_ok(&w, id);
    }
    w.sql
        .execute_batch(&format!(
            "CREATE TRIGGER no_second BEFORE INSERT ON history \
             WHEN json_extract(NEW.note, '$.kind') = 'child_plan_passed' AND json_extract(NEW.note, '$.job') = {} \
             BEGIN SELECT RAISE(ABORT, '寫不進去'); END;",
            kids[1]
        ))
        .unwrap();
    let all = |w: &World| -> Vec<String> {
        ["jobs", "history", "runs", "grants", "effects"]
            .map(|t| {
                let mut stmt = w.sql.prepare(&format!("SELECT * FROM {t}")).unwrap();
                let n = stmt.column_count();
                let rows = stmt.query_map([], |r| {
                    let of = |i| r.get::<_, rusqlite::types::Value>(i);
                    (0..n).map(of).collect::<Result<Vec<_>, _>>()
                });
                let rows: Vec<_> = rows.unwrap().map(Result::unwrap).collect();
                format!("{t}：{rows:?}")
            })
            .to_vec()
    };
    let before = all(&w);
    let changes = w.h.subscribe().unwrap();
    let r = send(&w, top, GrantWhat::ChildrenPlan, true, web(&w, top));
    assert!(matches!(r, Err(StoreError::Db(_))), "{r:?}");
    assert_eq!(all(&w), before);
    assert_eq!(told(&changes), []);
    // 拿掉那個擋就勾得上：擋下來的真的是它。
    w.sql.execute_batch("DROP TRIGGER no_second").unwrap();
    tick(&w, top, true);
    assert_eq!(ids(&w, top), kids);
}

/// 有一件的狀態讀不懂：跳過它，別件照走。
#[test]
fn one_that_cannot_be_read_does_not_block_the_rest() {
    let mut w = World::empty("lead-unreadable");
    let top = lead(&mut w, "lead");
    let (bad, good) = (kid(&w, top, "壞的"), kid(&w, top, "好的"));
    to_ok(&w, bad);
    to_ok(&w, good);
    let sql = "UPDATE jobs SET state = json_set(state, '$.status.why', 'x'), version = version + 1 WHERE id = ?1";
    w.exec(sql, [bad]);
    tick(&w, top, true);
    assert_eq!((at(&w, good).as_str(), ids(&w, top)), ("code", vec![good]));
}

/// 不歸這個勾管的：拿出去的、別的統籌底下的、上一次執行開的、統籌放棄之後的。
#[test]
fn only_what_the_lead_still_holds() {
    let mut w = World::empty("lead-holds");
    let (top, other) = (lead(&mut w, "lead"), lead(&mut w, "other"));
    let out = kid(&w, top, "拿出去");
    let theirs = kid(&w, other, "別的統籌");
    let old = kid(&w, top, "上一次執行");
    let stopped = kid(&w, top, "上一次執行、停著");
    to_ok(&w, stopped);
    let sql = "UPDATE jobs SET parent_run = parent_run + 5, version = version + 1 WHERE id = ?1";
    w.exec(sql, [old]);
    w.exec(sql, [stopped]);
    tick(&w, top, true);
    assert_eq!(at(&w, stopped), "停 ok");
    for id in [out, theirs, old] {
        to_plan(&w, id);
    }
    let act = foreman::store::RearrangeAct {
        job: out,
        how: foreman::store::Rearrange::Detach,
        why: Words::new("無關").unwrap(),
        seen: version(&w, out),
        by: By::Cli,
        editor: false,
    };
    w.h.rearrange(act).unwrap();
    for id in [out, theirs, old] {
        plan_reviewed(&w, id, NO);
        assert_eq!(at(&w, id), "停 ok");
    }
    let last = kid(&w, top, "統籌放棄了");
    to_plan(&w, last);
    drop_job(&w.h, top, "不做了", web(&w, top)).unwrap();
    plan_reviewed(&w, last, NO);
    assert_eq!(at(&w, last), "停 ok");
    assert_eq!((noted(&w, top), noted(&w, other)), (vec![], vec![]));
}

/// 自己的勾過得了的，照自己的過，統籌不記。自己勾在計畫審過之後、過不了的，由統籌過。
#[test]
fn its_own_tick_comes_first() {
    let mut w = World::empty("lead-own");
    let top = lead(&mut w, "lead");
    tick(&w, top, true);
    for (what, by) in [(GrantWhat::Plan, "plan"), (GrantWhat::Through, "through")] {
        let id = kid(&w, top, by);
        send(&w, id, what, true, web(&w, id)).unwrap();
        to_plan(&w, id);
        plan_reviewed(&w, id, NO);
        assert_eq!(
            (at(&w, id), passed(&w, id)),
            ("code".into(), vec![by.to_string()])
        );
    }
    assert_eq!(noted(&w, top), []);
    tick(&w, top, false);
    let late = kid(&w, top, "審過才勾");
    to_ok(&w, late);
    send(&w, late, GrantWhat::Plan, true, web(&w, late)).unwrap();
    assert_eq!(at(&w, late), "停 ok");
    tick(&w, top, true);
    assert_eq!(
        (at(&w, late), passed(&w, late)),
        ("code".into(), vec!["children_plan".into()])
    );
    assert_eq!(ids(&w, top), [late]);
}

/// 暫停著的：勾了算核准，但不會開始做；移回本週、按〔開始〕才做。
#[test]
fn a_paused_one_is_approved_but_waits() {
    let mut w = World::empty("lead-paused");
    let top = lead(&mut w, "lead");
    let id = kid(&w, top, "一件");
    to_ok(&w, id);
    w.shelve(id, Shelf::Paused);
    tick(&w, top, true);
    assert_eq!((at(&w, id).as_str(), ids(&w, top)), ("等 code", vec![id]));
    w.shelve(id, Shelf::ThisWeek);
    assert_eq!(at(&w, id), "等 code");
    w.mv(id, Move::Start);
    assert_eq!(at(&w, id), "code");
}

/// 給畫面的 `lead_plan`：真的寫「審過就往下做，除非審計畫的 AI 說要先給你看」。
fn says_pass(w: &World, id: JobId) -> bool {
    let side = w
        .reader
        .one_read(|s| s.sides(&[id], store_common::NOW))
        .unwrap();
    let says = side.get(&id).is_some_and(|s| s.lead_plan);
    let gate = foreman::worker::gate::Gate::new(true);
    let page = foreman::web::data::one_job(&w.reader, id, 0, &gate).unwrap();
    assert_eq!(page.unwrap()["lead_plan"], says, "送給畫面的要一樣");
    says
}

/// 拿掉標記會怎樣、由誰放行。
fn off_by(w: &World, id: JobId) -> (Off, Option<&'static str>) {
    let side = w
        .reader
        .one_read(|s| s.sides(&[id], store_common::NOW))
        .unwrap();
    let look = side[&id].look.clone().unwrap();
    (look.off, look.by)
}

/// 停在方向時畫面說的，跟之後真的停不停一樣。
#[test]
fn what_the_direction_page_says_is_what_happens() {
    let mut w = World::empty("lead-says");
    let cases = [
        ("on", true, ASKS, NO, true, "code"),
        ("yes", true, ASKS, Some("會刪資料"), true, "停 ok"),
        ("blank", true, ASKS, None, true, "停 ok"),
        ("silent", true, SILENT, None, false, "停 ok"),
        ("off", false, ASKS, NO, false, "停 ok"),
    ];
    for (key, on, prompt, answer, says, end) in cases {
        let top = lead(&mut w, key);
        let new = kid_of(TABLE, "一件", prompt, true);
        let id = w.h.open_job_under(new, Some(top)).unwrap();
        if on {
            tick(&w, top, true);
        }
        give(&w, id, None, "");
        assert_eq!(says_pass(&w, id), says, "{key}");
        assert!(!says_pass(&w, top), "{key}：統籌自己沒有");
        w.approve(id);
        plan_reviewed(&w, id, answer);
        assert_eq!(at(&w, id), end, "{key}");
    }
}

/// 計畫交了、還沒審就拿掉標記：不管統籌的勾、這件自己的勾是交計畫之前還之後按的，統籌勾著就寫「審過就直接開始」，也真的開始；
/// 統籌沒勾、自己的勾按晚了的，照舊寫眼前這份會停。拿掉 `look_of` 裡先看 `lead_plan` 那段會紅。
#[test]
fn a_mark_taken_off_before_the_review_says_what_happens() {
    let mut w = World::empty("lead-off-mid");
    let cases = [
        ("lead", true, false, (Off::Grant, LEADS), "code", 1),
        // 自己的勾按晚了：是統籌放行的，不能寫成自己勾的。
        ("both", true, true, (Off::Grant, LEADS), "code", 1),
        ("own-late", false, true, (Off::Once, None), "停 ok", 0),
    ];
    for (key, by_lead, own, off, end, notes) in cases {
        let top = lead(&mut w, key);
        let new = kid_of(TABLE, "一件", ASKS, true);
        let id = w.h.open_job_under(new, Some(top)).unwrap();
        give(&w, id, None, "");
        mark(&w, id, true);
        w.approve(id);
        give(&w, id, None, "- 看得到");
        assert_eq!(at(&w, id), "review", "{key}");
        if own {
            send(&w, id, GrantWhat::Plan, true, web(&w, id)).unwrap();
        }
        if by_lead {
            tick(&w, top, true);
        }
        assert_eq!(off_by(&w, id), off, "{key}");
        mark(&w, id, false);
        give(&w, id, NO, "");
        assert_eq!(
            (at(&w, id).as_str(), noted(&w, top).len()),
            (end, notes),
            "{key}"
        );
    }
}

/// 拿掉「要使用者本人看」之前畫面說會怎樣（`Off`），拿掉之後就真的那樣：統籌勾著的不把風險改低，審過就往下做。
#[test]
fn taking_the_mark_off_does_what_the_page_said() {
    let mut w = World::empty("lead-off");
    let cases = [
        (
            "dir",
            ASKS,
            false,
            (Off::Grant, LEADS),
            "停 dir",
            "high",
            "code",
            1,
        ),
        (
            "ok",
            ASKS,
            true,
            (Off::Go, LEADS),
            "code",
            "high",
            "code",
            1,
        ),
        (
            "dir-old",
            SILENT,
            false,
            (Off::Low, None),
            "停 dir",
            "low",
            "code",
            0,
        ),
        (
            "ok-old",
            SILENT,
            true,
            (Off::Stay, None),
            "停 ok",
            "high",
            "停 ok",
            0,
        ),
    ];
    for (key, prompt, far, off, then, risk, end, notes) in cases {
        let top = lead(&mut w, key);
        let new = kid_of(TABLE, "一件", prompt, true);
        let id = w.h.open_job_under(new, Some(top)).unwrap();
        tick(&w, top, true);
        mark(&w, id, true);
        if far {
            to_ok(&w, id);
        } else {
            give(&w, id, None, "");
        }
        assert_eq!(off_by(&w, id), off, "{key}");
        mark(&w, id, false);
        let now_risk = now(&w, id).row.job.facts["risk"].clone();
        assert_eq!(
            (at(&w, id), now_risk),
            (then.into(), Fact::Str(risk.into())),
            "{key}"
        );
        if !far {
            w.approve(id);
            plan_reviewed(&w, id, NO);
        }
        assert_eq!(
            (at(&w, id).as_str(), noted(&w, top).len()),
            (end, notes),
            "{key}"
        );
    }
}

/// 審計畫與核准計畫之間還有一關的表：停在那一關時換過步驟表，那次審查就不算數，統籌的勾代不了，拿掉標記前要寫照舊會停。
/// 沒換過的寫會開始；退回重問方向的之後會再審一次，也寫會開始。拿掉 `plan_passes_by` 看 `reviewed_as_is` 那段，或不看走到哪一格就查，都會紅。
#[test]
fn a_gate_between_review_and_approval_does_not_fool_the_page() {
    let between = r#"[[step]]
id = "peek"
kind = "gate"
title = "確認方向還對"
ask = "confirm_direction"
reject_to = "say"

[[step]]
id = "ok"
"#;
    let table = TABLE.replace("[[step]]\nid = \"ok\"\n", between);
    let mut w = World::empty("lead-off-between");
    for (key, switched, back, off, end) in [
        ("same", false, false, (Off::Grant, LEADS), "code"),
        ("switched", true, false, (Off::High, None), "停 ok"),
        ("asked-again", true, true, (Off::Grant, LEADS), "code"),
    ] {
        let top = lead(&mut w, key);
        let put = |prompt: &str| {
            let act = Publish {
                snapshot: snapshot_of(&table, prompt),
                trial: false,
                why: Words::new("改題目").unwrap(),
            };
            w.h.publish_table(act, By::Cli).unwrap().version
        };
        let first = format!("{ASKS}{key}");
        put(&first);
        let new = kid_of(&table, "一件", &first, true);
        let id = w.h.open_job_under(new, Some(top)).unwrap();
        tick(&w, top, true);
        to_plan(&w, id);
        plan_reviewed(&w, id, NO);
        assert_eq!(at(&w, id), "停 peek", "{key}");
        if switched {
            let to = put(&format!("{first}再改"));
            w.h.switch_table(SwitchAct {
                job: id,
                to,
                how: SwitchHow::MoveOn,
                why: Words::new("照新版").unwrap(),
                seen: version(&w, id),
                by: By::Cli,
            })
            .unwrap();
        }
        if back {
            let run = w.run(id);
            let note = "方向重問".to_string();
            w.event(id, Event::Reject { run, note }, web(&w, id));
            give(&w, id, None, "");
            assert_eq!(at(&w, id), "停 dir", "{key}");
        }
        mark(&w, id, true);
        assert_eq!(off_by(&w, id), off, "{key}");
        mark(&w, id, false);
        w.approve(id);
        if back {
            plan_reviewed(&w, id, NO);
            w.approve(id);
        }
        assert_eq!(at(&w, id), end, "{key}");
    }
}

/// 這件自己的勾、〔做到好〕、統籌的勾同時有：審之前寫是誰放行的，跟停在核准計畫時寫的、最後歷史記的是同一個。
/// 把 `plan_passes_by` 裡自己的勾與〔做到好〕對調會紅。
#[test]
fn who_lets_it_through_is_the_same_all_the_way() {
    let mut w = World::empty("lead-by");
    let (own, through) = (GrantWhat::Plan, GrantWhat::Through);
    let cases: [(&str, &[GrantWhat], &str); 3] = [
        ("own", &[own], "plan"),
        ("through", &[through], "through"),
        ("both", &[own, through], "plan"),
    ];
    for (key, ticks, by) in cases {
        let top = lead(&mut w, key);
        tick(&w, top, true);
        let id = kid(&w, top, "一件");
        give(&w, id, None, "");
        for what in ticks {
            send(&w, id, *what, true, web(&w, id)).unwrap();
        }
        mark(&w, id, true);
        assert_eq!(off_by(&w, id), (Off::Grant, Some(by)), "{key}：方向");
        w.approve(id);
        give(&w, id, None, "甲");
        assert_eq!(off_by(&w, id), (Off::Grant, Some(by)), "{key}：在審");
        give(&w, id, NO, "");
        assert_eq!(off_by(&w, id), (Off::Go, Some(by)), "{key}：停著");
        mark(&w, id, false);
        assert_eq!(
            (at(&w, id), passed(&w, id)),
            ("code".into(), vec![by.into()]),
            "{key}"
        );
        assert!(ids(&w, top).is_empty(), "{key}：不是統籌放行的");
    }
}

/// 收到統籌工作底下；`editor` 是編輯器裡的 AI 下的。
fn attach(w: &World, job: JobId, under: JobId, editor: bool) -> Applied {
    let act = foreman::store::RearrangeAct {
        job,
        how: foreman::store::Rearrange::Attach { under },
        why: Words::new("同一件事").unwrap(),
        seen: version(w, job),
        by: By::Cli,
        editor,
    };
    w.h.rearrange(act).unwrap()
}

/// 不在誰底下的一件。
fn alone(w: &World, title: &str) -> JobId {
    w.h.open_job(kid_of(TABLE, title, ASKS, true)).unwrap()
}

/// 畫面說的跟過關用的是同一個答案：統籌的勾管不管得到它。
fn page_says(w: &World, id: JobId, want: bool) {
    let frozen = w.reader.frozen(&now(w, id).row.fingerprint).unwrap();
    assert_eq!(w.reader.lead_plan(id, &frozen).unwrap(), want);
}

/// 使用者本人收進勾著的統籌：審過停著的當場過，統籌記一筆、回的是最後的版本號、兩件都通知；還在寫計畫的之後審過也過。
/// 拿掉 `pass_now` 會紅。
#[test]
fn attach_by_the_user_lets_reviewed_plans_through() {
    let mut w = World::empty("lead-in-you");
    let (waiting, writing) = (alone(&w, "審過停著"), alone(&w, "還在寫"));
    to_ok(&w, waiting);
    to_plan(&w, writing);
    let top = lead(&mut w, "lead");
    tick(&w, top, true);
    let changes = w.h.subscribe().unwrap();
    let applied = attach(&w, waiting, top, false);
    assert_eq!(
        (at(&w, waiting).as_str(), ids(&w, top)),
        ("code", vec![waiting])
    );
    assert_eq!(applied.version, version(&w, waiting));
    let want = vec![(waiting, applied.version), (top, version(&w, top))];
    assert_eq!(told(&changes), want);

    attach(&w, writing, top, false);
    assert_eq!(at(&w, writing), "plan");
    page_says(&w, writing, true);
    plan_reviewed(&w, writing, NO);
    assert_eq!(
        (at(&w, writing).as_str(), ids(&w, top)),
        ("code", vec![waiting, writing])
    );
}

/// 收進來也不過的：標了要使用者本人看、審過之後用指令改過完成條件、換過步驟表；靠自己的授權才過得了的也不動（`pass_now` 改成不限哪一種會紅）。
#[test]
fn attach_leaves_what_must_stop() {
    let mut w = World::empty("lead-in-stops");
    publish(&w, ASKS);
    let marked = alone(&w, "標了");
    to_plan(&w, marked);
    mark(&w, marked, true);
    plan_reviewed(&w, marked, NO);
    let switched = alone(&w, "換過表");
    to_ok(&w, switched);
    let merging = alone(&w, "停在合併");
    to_ok(&w, merging);
    w.approve(merging);
    give(&w, merging, None, "");
    let own = alone(&w, "自己開著做到好");
    to_ok(&w, own);
    // 靠自己的授權才過得了的：直接寫進資料檔，不叫它自己判。
    let sql = "INSERT INTO grants (job_id, what, given, head, actor, at) VALUES (?1, ?2, 1, ?3, 'web', 1)";
    w.exec(sql, (merging, "merge", Some("a1")));
    w.exec(sql, (own, "through", None::<&str>));
    let edited = alone(&w, "條件換過");
    to_ok(&w, edited);
    edit_criteria(&w, edited, cli(&w, edited));
    publish(&w, "改過，也交 `look_first`。");
    switch(&w, switched);
    let top = lead(&mut w, "lead");
    tick(&w, top, true);
    for id in [marked, switched, edited, merging, own] {
        let before = at(&w, id);
        assert!(before.starts_with('停'), "{before}");
        attach(&w, id, top, false);
        assert_eq!(at(&w, id), before);
    }
    assert_eq!(noted(&w, top), []);
}

/// 編輯器裡的 AI 收進勾著的統籌：審過停著的不動，還沒審的審過也停；使用者取消再勾一次就過。
/// 拿掉 `lead_ticked` 多查的那段會紅。
#[test]
fn attach_by_the_editor_ai_does_not_approve_for_the_user() {
    let mut w = World::empty("lead-in-ai");
    let (waiting, writing) = (alone(&w, "審過停著"), alone(&w, "還在寫"));
    to_ok(&w, waiting);
    to_plan(&w, writing);
    let top = lead(&mut w, "lead");
    tick(&w, top, true);
    for id in [waiting, writing] {
        attach(&w, id, top, true);
        page_says(&w, id, false);
    }
    plan_reviewed(&w, writing, NO);
    look_again(&w, waiting);
    for id in [waiting, writing] {
        assert_eq!(at(&w, id), "停 ok");
    }
    tick(&w, top, false);
    tick(&w, top, true);
    assert_eq!(ids(&w, top), [waiting, writing]);
}

/// AI 先收、使用者後來才勾：照勾的算。AI 收的由使用者拿出來再收一次：也過。
#[test]
fn attach_by_the_editor_ai_is_fine_once_the_user_acts_after_it() {
    let mut w = World::empty("lead-in-later");
    let (first, again) = (alone(&w, "先收後勾"), alone(&w, "拿出來再收"));
    to_plan(&w, first);
    to_ok(&w, again);
    let top = lead(&mut w, "lead");
    attach(&w, first, top, true);
    tick(&w, top, true);
    plan_reviewed(&w, first, NO);
    assert_eq!(at(&w, first), "code");

    attach(&w, again, top, true);
    assert_eq!(at(&w, again), "停 ok");
    let act = foreman::store::RearrangeAct {
        job: again,
        how: foreman::store::Rearrange::Detach,
        why: Words::new("我自己收").unwrap(),
        seen: version(&w, again),
        by: By::Cli,
        editor: false,
    };
    w.h.rearrange(act).unwrap();
    attach(&w, again, top, false);
    assert_eq!(
        (at(&w, again).as_str(), ids(&w, top)),
        ("code", vec![first, again])
    );
}

/// 換過步驟表也繞不過：AI 收進來時那份表沒有審計畫，換到有的那一版之後，審過照停。
#[test]
fn attach_by_the_editor_ai_then_a_new_table_still_stops() {
    let mut w = World::empty("lead-in-switch");
    let plain = TABLE
        .replace("gives = [\"review\"]\n", "")
        .replace("ask = \"approve_plan\"\n", "");
    let first = Publish {
        snapshot: snapshot_of(&plain, ASKS),
        trial: false,
        why: Words::new("第一版").unwrap(),
    };
    w.h.publish_table(first, By::Cli).unwrap();
    let id = w.h.open_job(kid_of(&plain, "換過表", ASKS, true)).unwrap();
    give(&w, id, None, "");
    assert_eq!(at(&w, id), "停 dir");
    let top = lead(&mut w, "lead");
    tick(&w, top, true);
    attach(&w, id, top, true);
    publish(&w, ASKS);
    switch(&w, id);
    w.approve(id);
    plan_reviewed(&w, id, NO);
    assert_eq!((at(&w, id).as_str(), ids(&w, top)), ("停 ok", vec![]));
}

/// 說底下這件的計畫會不會停（`plan_will_stop`），跟真的走到底停沒停一樣：統籌工作寫計畫前勾的、交了計畫才勾的、沒勾的、標過要停的。
/// 眼前這份與之後寫的都要認統籌的勾，少認一邊會紅。
#[test]
fn what_is_said_about_a_plan_under_a_ticked_lead_is_what_happens() {
    use foreman::store::{WhichPlan, WillStop};
    let mut w = World::empty("lead-will-stop");
    for (key, early, late, held) in [
        ("early", true, false, false),
        ("late", false, true, false),
        ("none", false, false, false),
        ("held", true, false, true),
    ] {
        let top = lead(&mut w, key);
        let id = kid(&w, top, key);
        let says = |want: WillStop| {
            for which in [WhichPlan::Now, WhichPlan::Later] {
                let got = w.reader.plan_will_stop(&now(&w, id), which).unwrap();
                assert_eq!(got, want, "{key} {which:?} 在 {}", at(&w, id));
            }
        };
        let want = |ticked: bool| match ticked && !held {
            true => WillStop::Passes,
            false => WillStop::Stops,
        };
        if early {
            tick(&w, top, true);
        }
        to_plan(&w, id);
        if held {
            mark(&w, id, true);
        }
        says(want(early));
        give(&w, id, None, "甲");
        if late {
            tick(&w, top, true);
        }
        says(want(early || late));
        give(&w, id, NO, "");
        let went = at(&w, id) == "code";
        assert_eq!(went, want(early || late) == WillStop::Passes, "{key}");
    }
}

/// 換掉目標。
fn new_goal(w: &World, id: JobId) {
    let act = foreman::store::BriefAct {
        job: id,
        purpose: Words::new("看得到哪家店有貨"),
        about: None,
        clash: Words::new("計畫只查總倉"),
        why: Words::new("他說的").unwrap(),
        actor: cli(w, id),
        editor: true,
    };
    w.h.edit_brief(act).unwrap();
}

/// 面板「風險」那格讀的 `goal_old`：統籌的勾過不了眼前這份，因為它照舊目標寫的。
fn goal_old(w: &World, id: JobId) -> bool {
    let ask = foreman::web::source::Ask::Job(id);
    let Ok(all) = foreman::web::data::panel(&w.reader, ask, store_common::NOW) else {
        panic!("面板讀不到");
    };
    all["panel"]["risk"]["goal_old"].as_bool().unwrap()
}

/// 換目標換在哪裡，統籌的勾還代不代過：開始寫計畫之前換的照過；寫到一半、審到一半、審過之後換的，那份都停下等使用者；
/// 退回重寫、再審過的照過。每一種都比：換之前說的（`NowIfEdited`）、換之後說的（`Now`）、真的停不停。
/// 停著時再勾一次統籌也不過：那份還是照舊目標寫的。這件自己的勾、〔做到好〕不看這個，照過、也照說不會停。
#[test]
fn a_plan_written_for_the_old_goal_waits_for_the_user() {
    use foreman::store::{WhichPlan, WillStop};
    let mut w = World::empty("lead-goal");
    let says = |w: &World, id: JobId, which: WhichPlan, stops: bool| {
        let want = match stops {
            true => WillStop::Stops,
            false => WillStop::Passes,
        };
        let got = w.reader.plan_will_stop(&now(w, id), which).unwrap();
        assert_eq!(got, want, "{which:?} 在 {}", at(w, id));
    };
    let mut minutes = 2_900;
    let mut later = |w: &World| {
        minutes -= 1;
        w.at(minutes);
    };
    let cases = [
        ("direction", None, false),
        ("plan", None, true),
        ("plan-same-ms", None, true),
        ("review", None, true),
        ("own", Some(GrantWhat::Plan), false),
        ("through", Some(GrantWhat::Through), false),
    ];
    for (when, own, stops) in cases {
        let top = lead(&mut w, when);
        tick(&w, top, true);
        let id = kid(&w, top, when);
        let change = |w: &World, later: &mut dyn FnMut(&World)| {
            says(w, id, WhichPlan::NowIfEdited, stops);
            // 同一毫秒的當舊的。
            if when != "plan-same-ms" {
                later(w);
            }
            new_goal(w, id);
            assert_eq!(goal_old(w, id), stops, "{when}：畫面說的");
            later(w);
            says(w, id, WhichPlan::Now, stops);
            says(w, id, WhichPlan::Later, false);
        };
        give(&w, id, None, "");
        if let Some(what) = own {
            send(&w, id, what, true, web(&w, id)).unwrap();
        }
        if when == "direction" {
            change(&w, &mut later);
        }
        w.approve(id);
        if when.starts_with("plan") {
            change(&w, &mut later);
        }
        give(&w, id, None, "甲");
        later(&w);
        if !["direction", "plan", "plan-same-ms"].contains(&when) {
            change(&w, &mut later);
        }
        give(&w, id, NO, "");
        let went = if stops { "停 ok" } else { "code" };
        assert_eq!(at(&w, id), went, "{when}");
        if !stops {
            continue;
        }
        tick(&w, top, false);
        tick(&w, top, true);
        assert_eq!(at(&w, id), "停 ok", "{when}：再勾一次就過了");
        // 退回重寫的那份讀的是新的。
        later(&w);
        let (run, actor) = (w.run(id), web(&w, id));
        let note = "照新目標寫".to_string();
        w.h.apply(Act::new(id, Event::Reject { run, note }, actor))
            .unwrap();
        says(&w, id, WhichPlan::Now, false);
        assert!(!goal_old(&w, id), "{when}：重寫的");
        plan_reviewed(&w, id, NO);
        assert_eq!(at(&w, id), "code", "{when}：重寫的");
        assert_eq!(ids(&w, top), [id], "{when}");
    }

    // 審過、停著時才換，之後才勾：不過。沒換過的一起勾，照過。
    let top = lead(&mut w, "after");
    let (old, same) = (kid(&w, top, "換過"), kid(&w, top, "沒換"));
    for id in [old, same] {
        to_ok(&w, id);
    }
    later(&w);
    new_goal(&w, old);
    says(&w, old, WhichPlan::Now, true);
    later(&w);
    tick(&w, top, true);
    assert_eq!((at(&w, old), at(&w, same)), ("停 ok".into(), "code".into()));
    assert_eq!(ids(&w, top), [same]);
}

/// 審不過、自己退回重寫的那份，換目標之後才開始寫：審過照過。標了要使用者本人看的，拿掉標記會怎樣也照這個答案說。
#[test]
fn a_plan_sent_back_after_the_change_goes_through() {
    let mut w = World::empty("lead-goal-again");
    let top = lead(&mut w, "again");
    tick(&w, top, true);
    let id = kid(&w, top, "一件");
    to_plan(&w, id);
    give(&w, id, None, "甲");
    mark(&w, id, true);
    assert_eq!(off_by(&w, id), (Off::Grant, LEADS));
    w.at(2_000);
    new_goal(&w, id);
    assert_eq!(off_by(&w, id).1, None, "照舊目標寫的那份過不了");
    w.at(1_900);
    let (run, reason) = (w.run(id), "只查總倉".to_string());
    let said = Said::Gave(Gave {
        lines: [("look_first".to_string(), NO.unwrap().into())].into(),
        ..Gave::default()
    });
    let event = Event::Failed { run, reason };
    w.h.apply(Act {
        said: Some(said),
        ..Act::new(id, event, Actor::Program)
    })
    .unwrap();
    assert_eq!(off_by(&w, id), (Off::Grant, LEADS), "重寫的那份");
    mark(&w, id, false);
    plan_reviewed(&w, id, NO);
    assert_eq!(at(&w, id), "code");
}

/// 之後還會再寫一份的，換目標不讓它停下：退回去重問方向的、寫計畫那次沒做成的、問了題在等答案的，接著派出去的都讀到新的目標。
#[test]
fn a_plan_that_will_be_written_again_is_not_the_old_one() {
    use foreman::store::said::{SaidOption, SaidQuestion};
    use foreman::store::{WhichPlan, WillStop};
    let mut w = World::empty("lead-goal-redo");
    let from_the_start = TABLE.replace(
        "ask = \"approve_plan\"\nreject_to = \"plan\"",
        "ask = \"approve_plan\"\nreject_to = \"say\"",
    );
    for when in ["direction", "failed", "asked"] {
        let top = lead(&mut w, when);
        let new = kid_of(&from_the_start, when, ASKS, true);
        let id = w.h.open_job_under(new, Some(top)).unwrap();
        to_plan(&w, id);
        let run = w.run(id);
        match when {
            "direction" => {
                plan_reviewed(&w, id, NO);
                let (run, note) = (w.run(id), "重問".to_string());
                w.event(id, Event::Reject { run, note }, web(&w, id));
                assert_eq!(at(&w, id), "say");
            }
            "failed" => {
                let reason = "寫不出來".to_string();
                w.event(id, Event::Failed { run, reason }, Actor::Program);
            }
            _ => {
                let option = |key: &str| SaidOption {
                    key: key.to_string(),
                    text: key.to_string(),
                    outcome: "照做".to_string(),
                    recommended: key == "a",
                    goes: None,
                };
                let question = SaidQuestion {
                    text: "查哪些分店？".to_string(),
                    context: None,
                    options: vec![option("a"), option("b")],
                    default: "a".to_string(),
                    due_hours: 1,
                    undoable: true,
                };
                let said = Said::Gave(Gave {
                    questions: vec![question],
                    ..Gave::default()
                });
                w.h.apply(Act {
                    said: Some(said),
                    ..Act::new(id, Event::Asked { run, count: 1 }, Actor::Program)
                })
                .unwrap();
            }
        }
        tick(&w, top, true);
        new_goal(&w, id);
        let got = w.reader.plan_will_stop(&now(&w, id), WhichPlan::Now);
        assert_eq!(got.unwrap(), WillStop::Passes, "{when}");
    }
}
