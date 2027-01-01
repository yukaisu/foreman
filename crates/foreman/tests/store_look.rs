//! 「計畫要使用者本人看」的標記：標了的，計畫審過也一定停在核准計畫，〔計畫審查通過後直接執行〕、〔做到好〕都過不了，
//! 風險低也不會跳過；只有使用者本人拿得掉，拿掉會怎樣跟按之前算給畫面的一樣。
//! 審計畫的 AI 每一輪都答「要不要先給使用者看」：答要、沒答都標上，答剛好「不用」才不標。
//!
//! 邊界：真的資料檔與寫入的執行緒，直接從寫入那層送，不經網頁與指令的判斷。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::said::{Gave, Said};
use foreman::store::{
    Act, Actor, By, GrantAct, GrantWhat, JobId, LookAct, Mark, Move, MoveAct, Off, Publish,
    Readable, Shelf, StoreError, SwitchAct, SwitchBack, SwitchHow, WhichPlan, WillStop, Words,
};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Note, Refusal, Status, Why};
use foreman_core::table::Value as Fact;
use std::collections::BTreeMap;
use store_common::{readable, snapshot_of};
use web_store::World;

/// 方向 → 計畫 → 審計畫 → 核准計畫（風險低跳過）→ 寫程式 → 合併（退回到寫計畫）。
const TABLE: &str = r#"format = 4
name = "look"
title = "計畫要不要看"

[facts.risk]
type = "string"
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

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
gives = ["review"]
on_fail = { back_to = "plan", max = 3 }

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"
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
"#;

/// 題目問過「要不要先給使用者看」的，與舊版沒問的。
const ASKS: &str = "審一次，交 `look_first`。";
const SILENT: &str = "審一次。";

fn now(w: &World, id: JobId) -> Readable {
    readable(w.reader.job(id).unwrap().unwrap())
}

fn web(w: &World, id: JobId) -> Actor {
    let seen = now(w, id).row.version;
    Actor::Web { seen }
}

fn cli(w: &World, id: JobId) -> Actor {
    let seen = now(w, id).row.version;
    Actor::Cli { seen }
}

fn open(w: &mut World, key: &'static str, risk: &str, prompt: &str) -> JobId {
    w.open_with(key, "計畫要不要看", TABLE, true, |j| {
        j.given = BTreeMap::from([("risk".to_string(), Fact::Str(risk.to_string()))]);
        j.snapshot = snapshot_of(TABLE, prompt);
        j.brief.risk_why = Words::new("改字而已");
    })
}

/// 停或跑在哪一格；停著的前面加「停」。
fn at(w: &World, id: JobId) -> String {
    let r = now(w, id);
    let name = |s: usize| r.table.as_ref().unwrap().steps[s].id.clone();
    match r.row.job.status {
        Status::Running { step, .. } => name(step),
        Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } => format!("停 {}", name(step)),
        other => panic!("{other:?}"),
    }
}

/// 在跑的那格交回過或不過；`look` 是它答「要不要先給使用者看」的那句。
fn give(w: &World, id: JobId, ok: bool, look: Option<&str>) {
    let run = w.run(id);
    let event = if ok {
        Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report: Report::default(),
        }
    } else {
        Event::Failed {
            run,
            reason: "要改".to_string(),
        }
    };
    let lines = look.map(|l| ("look_first".to_string(), l.into()));
    let said = Said::Gave(Gave {
        lines: lines.into_iter().collect(),
        ..Gave::default()
    });
    w.h.apply(Act {
        said: Some(said),
        ..Act::new(id, event, Actor::Program)
    })
    .unwrap();
}

/// 走到方向確認；`past` 是真時確認方向，走到在寫計畫。
fn to_direction(w: &World, id: JobId, past: bool) {
    give(w, id, true, None);
    assert_eq!(at(w, id), "停 dir");
    if past {
        let run = w.run(id);
        w.event(id, Event::Approve { run }, web(w, id));
        assert_eq!(at(w, id), "plan");
    }
}

/// 寫完計畫、審過（答 `look`）。
fn plan_reviewed(w: &World, id: JobId, look: Option<&str>) {
    assert_eq!(at(w, id), "plan");
    give(w, id, true, None);
    give(w, id, true, look);
}

fn grant(w: &World, id: JobId, what: GrantWhat) {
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

fn look(
    w: &World,
    id: JobId,
    on: bool,
    why: Option<&str>,
    actor: Actor,
    editor: bool,
) -> Result<(), StoreError> {
    let act = LookAct {
        job: id,
        on,
        why: why.map(|t| Words::new(t).unwrap()),
        actor,
        editor,
    };
    w.h.look(act).map(|_| ())
}

fn hold(w: &World, id: JobId) {
    look(w, id, true, Some("會用到正式帳號"), cli(w, id), true).unwrap();
}

fn mark(w: &World, id: JobId) -> Option<Mark> {
    w.reader.plan_mark(id).unwrap()
}

/// 誰標的、為什麼、審計畫的 AI 也說的。
fn said(w: &World, id: JobId) -> (String, Option<String>, Option<String>) {
    let m = mark(w, id).expect("沒有標上");
    (m.who, m.why, m.review_why)
}

fn risk(w: &World, id: JobId) -> String {
    match &now(w, id).row.job.facts["risk"] {
        Fact::Str(s) => s.clone(),
        other => panic!("{other:?}"),
    }
}

/// 畫面拿到的：計畫過了沒、拿掉會怎樣。
fn shown(w: &World, id: JobId) -> (bool, Off) {
    let side = w
        .reader
        .one_read(|s| s.sides(&[id], store_common::NOW))
        .unwrap();
    let look = side[&id].look.clone().expect("畫面沒拿到標記");
    (look.late, look.off)
}

/// 標了 × 哪種授權 × 風險：標了的一律停；沒標的，低風險跳過、高風險只有授權過得了。
/// 拿掉 `grant.rs` 的 `pass_one` 那道，標了又有授權的三種會紅。
#[test]
fn a_marked_plan_stops_whatever_was_agreed() {
    let mut w = World::empty("look-stops");
    let (plan, through) = (GrantWhat::Plan, GrantWhat::Through);
    let cases: [(&str, bool, &[GrantWhat], &str, &str); 16] = [
        ("h", false, &[], "high", "停 ok"),
        ("hp", false, &[plan], "high", "code"),
        ("ht", false, &[through], "high", "code"),
        ("hpt", false, &[plan, through], "high", "code"),
        ("l", false, &[], "low", "code"),
        ("lp", false, &[plan], "low", "code"),
        ("lt", false, &[through], "low", "code"),
        ("lpt", false, &[plan, through], "low", "code"),
        ("mh", true, &[], "high", "停 ok"),
        ("mhp", true, &[plan], "high", "停 ok"),
        ("mht", true, &[through], "high", "停 ok"),
        ("mhpt", true, &[plan, through], "high", "停 ok"),
        ("ml", true, &[], "low", "停 ok"),
        ("mlp", true, &[plan], "low", "停 ok"),
        ("mlt", true, &[through], "low", "停 ok"),
        ("mlpt", true, &[plan, through], "low", "停 ok"),
    ];
    for (key, marked, grants, given, want) in cases {
        let id = open(&mut w, key, given, ASKS);
        for what in grants {
            grant(&w, id, *what);
        }
        if marked {
            hold(&w, id);
        }
        to_direction(&w, id, true);
        plan_reviewed(&w, id, Some("不用"));
        assert_eq!(at(&w, id), want, "{key}");
    }
}

/// 審計畫的 AI 答什麼 → 停不停、記下什麼。低風險的也停得住（拿掉 `apply_in` 先改風險那段會紅）。
#[test]
fn the_plan_reviewer_can_hold_the_plan() {
    let mut w = World::empty("look-review");
    let none = "審計畫的 AI 沒回答要不要先給你看";
    let cases = [
        ("no", ASKS, Some("不用"), "code", None),
        ("yes", ASKS, Some("會刪資料"), "停 ok", Some("會刪資料")),
        ("blank", ASKS, None, "停 ok", Some(none)),
        ("empty", ASKS, Some("  "), "停 ok", Some(none)),
        (
            "long",
            ASKS,
            Some("不用，沒事"),
            "停 ok",
            Some("不用，沒事"),
        ),
        ("silent", SILENT, None, "code", None),
    ];
    for (key, prompt, answer, want, why) in cases {
        let id = open(&mut w, key, "low", prompt);
        to_direction(&w, id, true);
        plan_reviewed(&w, id, answer);
        assert_eq!(at(&w, id), want, "{key}");
        let got = mark(&w, id).map(|m| (m.who, m.why.unwrap()));
        let want = why.map(|t| ("review".to_string(), t.to_string()));
        assert_eq!(got, want, "{key}");
        let r = if why.is_some() { "high" } else { "low" };
        assert_eq!(risk(&w, id), r, "{key}");
    }
}

/// 不過那輪答要，下一輪答不用：標記照留。使用者拿掉後，新一輪又答要：重新標、原因是新的。
#[test]
fn taking_it_back_in_a_later_round_does_not_count() {
    let mut w = World::empty("look-rounds");
    let id = open(&mut w, "a", "low", ASKS);
    to_direction(&w, id, true);
    give(&w, id, true, None);
    give(&w, id, false, Some("會刪資料"));
    assert_eq!(at(&w, id), "plan");
    plan_reviewed(&w, id, Some("不用"));
    assert_eq!(at(&w, id), "停 ok");
    let first = ("review".to_string(), Some("會刪資料".to_string()), None);
    assert_eq!(said(&w, id), first);

    look(&w, id, false, None, web(&w, id), false).unwrap();
    assert_eq!((mark(&w, id), at(&w, id).as_str()), (None, "停 ok"));
    let back = Event::Reject {
        run: w.run(id),
        note: "重寫".to_string(),
    };
    w.event(id, back, web(&w, id));
    plan_reviewed(&w, id, Some("要換資料表"));
    let again = ("review".to_string(), Some("要換資料表".to_string()), None);
    assert_eq!(said(&w, id), again);
}

/// 編輯器裡的 AI 先標、審計畫的 AI 也說要：誰標的不變，兩個原因都在。
#[test]
fn both_reasons_are_kept() {
    let mut w = World::empty("look-both");
    let id = open(&mut w, "a", "low", ASKS);
    hold(&w, id);
    to_direction(&w, id, true);
    plan_reviewed(&w, id, Some("會刪資料"));
    let want = (
        "editor".to_string(),
        Some("會用到正式帳號".to_string()),
        Some("會刪資料".to_string()),
    );
    assert_eq!(said(&w, id), want);
}

/// 誰標得上、誰拿得掉，從寫入那層直接送；不收的什麼都沒寫。
#[test]
fn anyone_can_mark_and_only_the_user_can_take_it_off() {
    let mut w = World::empty("look-who");
    let id = open(&mut w, "a", "high", ASKS);
    to_direction(&w, id, false);
    let why = Some("會用到正式帳號");
    let not_now = |r: Result<(), StoreError>| {
        assert!(matches!(r, Err(StoreError::Refused(Refusal::NotNow))));
    };
    let refused = |r: Result<(), StoreError>, says: &str| match r {
        Err(StoreError::LookRefused { why, .. }) => assert!(why.contains(says), "{why}"),
        other => panic!("{says}：{other:?}"),
    };
    not_now(look(&w, id, true, why, Actor::Program, false));
    refused(look(&w, id, true, None, cli(&w, id), false), "--why");
    refused(look(&w, id, true, None, cli(&w, id), true), "--why");
    refused(look(&w, id, false, None, cli(&w, id), false), "它沒有標");
    assert_eq!(mark(&w, id), None);

    for (actor, editor, who) in [
        (cli(&w, id), true, "editor"),
        (cli(&w, id), false, "you"),
        (web(&w, id), false, "you"),
    ] {
        // 上一輪拿掉會加版本號，這裡重讀。
        let actor = match actor {
            Actor::Cli { .. } => cli(&w, id),
            _ => web(&w, id),
        };
        let web_marks = matches!(actor, Actor::Web { .. });
        look(&w, id, true, why.filter(|_| !web_marks), actor, editor).unwrap();
        assert_eq!(said(&w, id).0, who);
        refused(look(&w, id, true, why, cli(&w, id), false), "已經標過");
        not_now(look(&w, id, false, None, Actor::Program, false));
        refused(
            look(&w, id, false, None, cli(&w, id), true),
            "只有使用者本人",
        );
        assert!(mark(&w, id).is_some());
        look(&w, id, false, None, cli(&w, id), false).unwrap();
        assert_eq!(mark(&w, id), None);
    }
}

/// 標不上的：表裡沒有核准計畫、工作已經放棄；網頁只在方向確認那一頁標得上，指令隨時。
#[test]
fn where_a_plan_can_be_marked() {
    let mut w = World::empty("look-where");
    let why = Some("先看");
    let table = TABLE.replace("ask = \"approve_plan\"", "ask = \"mockup\"");
    let bare = w.open_with("bare", "沒有核准計畫", &table, true, |j| {
        j.given = BTreeMap::from([("risk".to_string(), Fact::Str("high".to_string()))]);
    });
    match look(&w, bare, true, why, cli(&w, bare), false) {
        Err(StoreError::LookRefused { why, .. }) => assert!(why.contains("沒有核准計畫那一關")),
        other => panic!("{other:?}"),
    }
    let id = open(&mut w, "a", "low", ASKS);
    let r = look(&w, id, true, None, web(&w, id), false);
    assert!(matches!(r, Err(StoreError::Refused(Refusal::NotNow))));
    to_direction(&w, id, false);
    look(&w, id, true, None, web(&w, id), false).unwrap();
    assert_eq!(
        (said(&w, id).0.as_str(), risk(&w, id).as_str()),
        ("you", "high")
    );
    let gone = open(&mut w, "gone", "low", ASKS);
    store_common::drop_job(&w.h, gone, "不做了", web(&w, gone)).unwrap();
    let r = look(&w, gone, true, why, cli(&w, gone), false);
    assert!(matches!(r, Err(StoreError::Refused(Refusal::Finished))));
}

/// 拿掉之前畫面說會怎樣（`Off`），拿掉之後就真的那樣。
#[test]
fn taking_it_off_does_what_the_page_said() {
    let mut w = World::empty("look-off");
    let off = |w: &World, id: JobId| look(w, id, false, None, web(w, id), false).unwrap();
    // 走到哪、有沒有授權 → 代號、拿掉之後在哪、風險、計畫再審過之後在哪。
    let cases = [
        ("early", 0, None, Off::High, "say", "high", "停 ok"),
        (
            "early-g",
            0,
            Some(GrantWhat::Through),
            Off::Grant,
            "say",
            "high",
            "code",
        ),
        ("dir", 1, None, Off::Low, "停 dir", "low", "code"),
        (
            "dir-g",
            1,
            Some(GrantWhat::Plan),
            Off::Grant,
            "停 dir",
            "high",
            "code",
        ),
        ("plan", 2, None, Off::High, "plan", "high", "停 ok"),
        (
            "plan-g",
            2,
            Some(GrantWhat::Through),
            Off::Grant,
            "plan",
            "high",
            "code",
        ),
        ("ok", 3, None, Off::Stay, "停 ok", "high", "停 ok"),
        (
            "ok-g",
            3,
            Some(GrantWhat::Plan),
            Off::Go,
            "code",
            "high",
            "code",
        ),
        (
            "ok-t",
            3,
            Some(GrantWhat::Through),
            Off::Go,
            "code",
            "high",
            "code",
        ),
    ];
    for (key, far, agreed, want, then, now_risk, end) in cases {
        let id = open(&mut w, key, "low", ASKS);
        if let Some(what) = agreed {
            grant(&w, id, what);
        }
        hold(&w, id);
        if far >= 1 {
            to_direction(&w, id, far >= 2);
        }
        if far >= 3 {
            plan_reviewed(&w, id, Some("不用"));
        }
        assert_eq!(shown(&w, id), (false, want), "{key}");
        off(&w, id);
        assert_eq!(
            (at(&w, id).as_str(), risk(&w, id).as_str()),
            (then, now_risk),
            "{key}"
        );
        assert_eq!(mark(&w, id), None, "{key}");
        if far == 0 {
            to_direction(&w, id, true);
        } else if far == 1 {
            let run = w.run(id);
            w.event(id, Event::Approve { run }, web(&w, id));
        }
        if far < 3 {
            plan_reviewed(&w, id, Some("不用"));
        }
        assert_eq!(at(&w, id), end, "{key}");
    }
}

/// 計畫交了、審到一半才勾〔計畫審查通過後直接執行〕：眼前這份審過照舊停，不能說會直接開始做（拿掉 `agreed_after_plan` 會紅）；
/// 審的 AI 退回重寫的那份是勾了之後才交的，就會自己過。
#[test]
fn agreeing_after_the_plan_came_in_does_not_cover_it() {
    let mut w = World::empty("look-off-after");
    // 有沒有另外開〔做到好〕、審的 AI 有沒有退回重寫 → 代號、最後停在哪。
    for (key, through, again, want, end) in [
        ("once", false, false, Off::Once, "停 ok"),
        ("again", false, true, Off::Once, "code"),
        ("through", true, false, Off::Grant, "code"),
        // 那一關不看風險的表：拿掉就整關跳過，不能說眼前這份會停。
        ("small", false, false, Off::Rule, "code"),
    ] {
        let id = if key == "small" {
            open_small(&mut w, key)
        } else {
            open(&mut w, key, "low", ASKS)
        };
        to_direction(&w, id, true);
        give(&w, id, true, None);
        for mv in [Move::To(Shelf::Paused), Move::To(Shelf::ThisWeek)] {
            shelve(&w, id, mv);
        }
        grant(&w, id, GrantWhat::Plan);
        shelve(&w, id, Move::Start);
        if through {
            grant(&w, id, GrantWhat::Through);
        }
        hold(&w, id);
        assert_eq!(shown(&w, id), (false, want), "{key}");
        if again {
            give(&w, id, false, Some("不用"));
            assert_eq!(shown(&w, id), (false, Off::Grant), "{key}：重寫的會自己過");
        }
        look(&w, id, false, None, web(&w, id), false).unwrap();
        if again {
            give(&w, id, true, None);
        }
        give(&w, id, true, Some("不用"));
        assert_eq!(at(&w, id), end, "{key}");
    }
}

fn shelve(w: &World, id: JobId, mv: Move) {
    let act = MoveAct {
        job: id,
        mv,
        actor: web(w, id),
        grasp: None,
    };
    w.h.move_job(act).unwrap();
}

/// 核准計畫那一關不看風險的表：風險還是高，拿掉之後卻整關跳過。不能說照舊會停（拿掉 `look_of` 的 `will_stop` 會紅）。
#[test]
fn taking_it_off_may_skip_a_plan_gate_that_ignores_risk() {
    let mut w = World::empty("look-off-rule");
    for (key, past) in [("dir", false), ("plan", true)] {
        let id = open_small(&mut w, key);
        hold(&w, id);
        to_direction(&w, id, past);
        assert_eq!(shown(&w, id), (false, Off::Rule), "{key}");
        look(&w, id, false, None, web(&w, id), false).unwrap();
        assert_eq!(risk(&w, id), "high", "{key}");
        if !past {
            let run = w.run(id);
            w.event(id, Event::Approve { run }, web(&w, id));
        }
        plan_reviewed(&w, id, Some("不用"));
        assert_eq!(at(&w, id), "code", "{key}");
    }
}

/// 計畫過了才標：正在做的不動，拿掉也不動；標著時退回重寫，審過會停。
#[test]
fn marking_after_the_plan_passed_waits_for_a_rewrite() {
    let mut w = World::empty("look-late");
    let id = open(&mut w, "a", "low", ASKS);
    to_direction(&w, id, true);
    plan_reviewed(&w, id, Some("不用"));
    let before = now(&w, id).row.job.status;
    hold(&w, id);
    assert_eq!(shown(&w, id), (true, Off::Later));
    look(&w, id, false, None, web(&w, id), false).unwrap();
    hold(&w, id);
    assert_eq!(now(&w, id).row.job.status, before);
    give(&w, id, true, None);
    assert_eq!(at(&w, id), "停 merge");
    let back = Event::Reject {
        run: w.run(id),
        note: "計畫重寫".to_string(),
    };
    w.event(id, back, web(&w, id));
    assert!(!shown(&w, id).0);
    plan_reviewed(&w, id, Some("不用"));
    assert_eq!(at(&w, id), "停 ok");
}

/// 換到新版步驟表之後標的，計畫審過照樣停；這時用 `job switch-back` 換回不收（換過去之後動過了）。
#[test]
fn the_mark_survives_switching_tables() {
    let mut w = World::empty("look-switch");
    let h = w.h.clone();
    let publish = |prompt: &str| {
        let p = Publish {
            snapshot: snapshot_of(TABLE, prompt),
            trial: false,
            why: Words::new("改題目").unwrap(),
        };
        h.publish_table(p, By::Cli).unwrap();
    };
    publish(ASKS);
    let id = open(&mut w, "a", "low", ASKS);
    publish("新版也交 `look_first`。");
    to_direction(&w, id, false);
    let why = Words::new("照新版").unwrap();
    let to_new = SwitchAct {
        job: id,
        to: 2,
        how: SwitchHow::MoveOn,
        why: why.clone(),
        seen: now(&w, id).row.version,
        by: By::Cli,
    };
    w.h.switch_table(to_new).unwrap();
    hold(&w, id);
    assert_eq!(risk(&w, id), "high");
    let back = SwitchBack {
        job: id,
        why,
        seen: now(&w, id).row.version,
        by: By::Cli,
    };
    assert!(matches!(
        w.h.switch_back(back),
        Err(StoreError::SwitchMoved { .. })
    ));
    let run = w.run(id);
    w.event(id, Event::Approve { run }, web(&w, id));
    plan_reviewed(&w, id, Some("不用"));
    assert_eq!(
        (at(&w, id).as_str(), mark(&w, id).is_some()),
        ("停 ok", true)
    );
}

/// 歷史記得下誰標的、同一筆改了風險；算不算使用者改的照它分。
#[test]
fn the_history_tells_who_raised_the_risk() {
    use foreman::store::risk::{Origin, origin, raised_by_mark};
    let mut w = World::empty("look-history");
    for (key, editor) in [("ai", true), ("you", false)] {
        let id = open(&mut w, key, "low", ASKS);
        look(&w, id, true, Some("先看"), cli(&w, id), editor).unwrap();
        let history = w.reader.history(id).unwrap();
        let set = Note::PlanLookSet {
            who: if editor { "editor" } else { "you" }.to_string(),
            why: Some("先看".to_string()),
            risk_from: Some("low".to_string()),
        };
        assert_eq!(history.last().unwrap().note, set);
        let job = now(&w, id).row.job;
        let o = origin(&history, &job);
        let want = Origin {
            first: Some("low"),
            by_you: !editor,
        };
        assert_eq!((o, raised_by_mark(&o, &job)), (want, editor), "{key}");
    }
}

/// 沒標、風險高，換版前就開著的分頁送來取消勾：改成低，計畫審過就往下做，歷史記的是改風險。
/// 指令、程式、編輯器裡的 AI、不在方向確認、已經是低的都不收，什麼都沒寫。拿掉 `plan_off` 的 `may_lower` 會紅。
#[test]
fn an_old_tab_can_still_lower_an_unmarked_high_risk() {
    let mut w = World::empty("look-lower");
    let id = open(&mut w, "a", "high", ASKS);
    let no = |w: &World, actor: Actor, editor: bool, what: &str| {
        let before = now(w, id).row.version;
        assert!(look(w, id, false, None, actor, editor).is_err(), "{what}");
        assert_eq!(now(w, id).row.version, before, "{what}");
    };
    no(&w, web(&w, id), false, "還沒到方向確認");
    to_direction(&w, id, false);
    no(&w, cli(&w, id), false, "指令送的");
    no(&w, cli(&w, id), true, "編輯器裡的 AI 送的");
    no(&w, Actor::Program, false, "程式送的");
    look(&w, id, false, None, web(&w, id), false).unwrap();
    assert_eq!((mark(&w, id), risk(&w, id).as_str()), (None, "low"));
    let lowered = Note::RiskSet {
        from: "high".to_string(),
        to: "low".to_string(),
    };
    assert_eq!(w.reader.history(id).unwrap().last().unwrap().note, lowered);
    no(&w, web(&w, id), false, "已經是低");
    let run = w.run(id);
    w.event(id, Event::Approve { run }, web(&w, id));
    plan_reviewed(&w, id, Some("不用"));
    assert_eq!(at(&w, id), "code");
}

/// 標了之後才換到條件不一樣的新版步驟表：核准計畫那一關的條件不成立也照停，審計畫的 AI 答的「要」也記得下來。
/// 換表：新版才有風險、之後補成低；新版多一個條件而這件不符合。沒標的照條件跳過。拿掉 `decide` 的 `held_here` 會紅。
#[test]
fn a_marked_plan_stops_after_switching_to_a_table_with_other_conditions() {
    let when = "when = [{ fact = \"risk\", op = \"ne\", value = \"low\" }]\n";
    let fact = "[facts.risk]\ntype = \"string\"\ngiven = true\n";
    let no_risk = TABLE.replace(when, "").replace(fact, "");
    let sized = (TABLE.replace(
        when,
        "when = [{ fact = \"size\", op = \"eq\", value = \"big\" }]\n",
    ))
    .replace(
        fact,
        &format!("{fact}\n[facts.size]\ntype = \"string\"\ngiven = true\n"),
    );
    for (name, old, new, given, missing, value) in [
        ("risk", no_risk.as_str(), TABLE, None, "risk", "low"),
        ("size", TABLE, sized.as_str(), Some("high"), "size", "small"),
    ] {
        for marked in [true, false] {
            let mut w = World::empty(&format!("look-switch-{name}-{marked}"));
            let publish = |w: &World, table: &str| {
                let p = Publish {
                    snapshot: snapshot_of(table, ASKS),
                    trial: false,
                    why: Words::new("改條件").unwrap(),
                };
                w.h.publish_table(p, By::Cli).unwrap();
            };
            publish(&w, old);
            let id = w.open_with("a", "計畫要不要看", old, true, |j| {
                j.given = (given.iter())
                    .map(|r| ("risk".to_string(), Fact::Str((*r).to_string())))
                    .collect();
                j.snapshot = snapshot_of(old, ASKS);
            });
            publish(&w, new);
            to_direction(&w, id, false);
            if marked {
                hold(&w, id);
            }
            let to_new = SwitchAct {
                job: id,
                to: 2,
                how: SwitchHow::MoveOn,
                why: Words::new("照新版").unwrap(),
                seen: now(&w, id).row.version,
                by: By::Cli,
            };
            w.h.switch_table(to_new).unwrap();
            let run = w.run(id);
            w.event(id, Event::Approve { run }, web(&w, id));
            let answer = if marked { "會刪資料" } else { "不用" };
            plan_reviewed_any(&w, id, answer);
            if let Status::WaitingYou {
                run,
                why: Why::MissingFact { fact },
                ..
            } = now(&w, id).row.job.status
            {
                assert_eq!(fact, missing);
                let value = Fact::Str(value.to_string());
                w.event(id, Event::GiveFact { run, fact, value }, cli(&w, id));
            }
            let want = if marked { "停 ok" } else { "code" };
            assert_eq!(at(&w, id), want, "{name}，標了：{marked}");
            if marked {
                assert_eq!(said(&w, id).2.as_deref(), Some("會刪資料"), "{name}");
                let run = w.run(id);
                w.event(id, Event::Approve { run }, web(&w, id));
                assert_eq!(at(&w, id), "code", "{name}：你核准就往下走");
            }
        }
    }
}

/// 寫完計畫、審過；停在哪不管（可能停下要補資料）。
fn plan_reviewed_any(w: &World, id: JobId, look: &str) {
    give(w, id, true, None);
    give(w, id, true, Some(look));
}

/// 放棄的工作，標記拿不掉也標不上：已經結束了。
#[test]
fn a_dropped_job_keeps_its_mark() {
    let mut w = World::empty("look-dropped");
    let id = open(&mut w, "a", "low", ASKS);
    hold(&w, id);
    store_common::drop_job(&w.h, id, "不做了", web(&w, id)).unwrap();
    let r = look(&w, id, false, None, cli(&w, id), false);
    assert!(matches!(r, Err(StoreError::Refused(Refusal::Finished))));
    assert!(mark(&w, id).is_some());
}

/// 核准計畫那一關只看大小的表：風險改高擋不住，只靠標記停。
fn sized() -> String {
    let fact = "[facts.risk]\ntype = \"string\"\ngiven = true\n";
    TABLE
        .replace(
            "fact = \"risk\", op = \"ne\", value = \"low\"",
            "fact = \"size\", op = \"eq\", value = \"big\"",
        )
        .replace(
            fact,
            &format!("{fact}\n[facts.size]\ntype = \"string\"\ngiven = true\n"),
        )
}

fn open_small(w: &mut World, key: &'static str) -> JobId {
    let table = sized();
    w.open_with(key, "計畫要不要看", &table, true, |j| {
        j.given = [("risk", "high"), ("size", "small")]
            .map(|(k, v)| (k.to_string(), Fact::Str(v.to_string())))
            .into();
        j.snapshot = snapshot_of(&table, ASKS);
        j.brief.risk_why = Words::new("改字而已");
    })
}

/// 先前沒標、審計畫的 AI 才說要：同一筆就要停。拿掉 `apply_in` 的 `row.held = true` 會紅。
#[test]
fn the_reviewer_holds_a_plan_whose_gate_ignores_risk() {
    let mut w = World::empty("look-size-review");
    for (key, answer, want) in [("yes", "會刪資料", "停 ok"), ("no", "不用", "code")] {
        let id = open_small(&mut w, key);
        to_direction(&w, id, true);
        plan_reviewed(&w, id, Some(answer));
        assert_eq!(at(&w, id), want, "{key}");
    }
}

/// 計畫過了才標，換版時退回到核准計畫：照停。拿掉 `switch.rs` 帶著 `plan_held` 會紅。
#[test]
fn moving_back_to_the_plan_gate_stops_when_marked() {
    let mut w = World::empty("look-move-back");
    let publish = |w: &World, prompt: &str| {
        let p = Publish {
            snapshot: snapshot_of(&sized(), prompt),
            trial: false,
            why: Words::new("改題目").unwrap(),
        };
        w.h.publish_table(p, By::Cli).unwrap();
    };
    publish(&w, ASKS);
    let id = open_small(&mut w, "a");
    publish(&w, "新版也交 `look_first`。");
    to_direction(&w, id, true);
    plan_reviewed(&w, id, Some("不用"));
    give(&w, id, true, None);
    assert_eq!(at(&w, id), "停 merge");
    hold(&w, id);
    let back = SwitchAct {
        job: id,
        to: 2,
        how: SwitchHow::MoveBack {
            to: "ok".to_string(),
        },
        why: Words::new("重看計畫").unwrap(),
        seen: now(&w, id).row.version,
        by: By::Cli,
    };
    w.h.switch_table(back).unwrap();
    assert_eq!(at(&w, id), "停 ok");
}

/// 眼前這份、之後寫的那份會不會停。
fn will(w: &World, id: JobId) -> (WillStop, WillStop) {
    let r = now(w, id);
    let ask = |which| w.reader.plan_will_stop(&r, which).unwrap();
    (ask(WhichPlan::Now), ask(WhichPlan::Later))
}

/// 說會不會停，跟真的走到底停沒停一樣：風險低、每一種授權、標了的、都沒有的。過了那一關就不再問。
#[test]
fn what_is_said_about_stopping_is_what_happens() {
    use WillStop::{Passes, Past, Stops};
    let through = Some(GrantWhat::Through);
    let plan = Some(GrantWhat::Plan);
    let cases = [
        ("high", "high", None, false, Stops),
        ("low", "low", None, false, Passes),
        ("plan", "high", plan, false, Passes),
        ("through", "high", through, false, Passes),
        ("held-low", "low", None, true, Stops),
        ("held-plan", "high", plan, true, Stops),
        ("held-through", "high", through, true, Stops),
    ];
    let mut w = World::empty("will-stop");
    for (key, risk, what, held, want) in cases {
        let id = open(&mut w, key, risk, ASKS);
        to_direction(&w, id, true);
        if let Some(what) = what {
            grant(&w, id, what);
        }
        if held {
            hold(&w, id);
        }
        assert_eq!(will(&w, id), (want, want), "{key} 寫計畫時");
        give(&w, id, true, None);
        assert_eq!(will(&w, id), (want, want), "{key} 審計畫時");
        give(&w, id, true, Some("不用"));
        let stopped = at(&w, id) == "停 ok";
        assert_eq!(
            stopped,
            want == Stops,
            "{key} 說的跟做的不同：{}",
            at(&w, id)
        );
        let then = if stopped { Stops } else { Past };
        assert_eq!(will(&w, id).0, then, "{key} 審完");
    }
}

/// 計畫交了才勾〔計畫審過就直接做〕：眼前這份會停，退回重寫的那份不會。
#[test]
fn ticking_after_the_plan_came_in_only_covers_the_next_one() {
    use WillStop::{Passes, Stops};
    let mut w = World::empty("will-stop-late");
    let id = open(&mut w, "late", "high", ASKS);
    to_direction(&w, id, true);
    give(&w, id, true, None);
    grant(&w, id, GrantWhat::Plan);
    assert_eq!(will(&w, id), (Stops, Passes));
    give(&w, id, true, Some("不用"));
    assert_eq!(
        (at(&w, id).as_str(), will(&w, id)),
        ("停 ok", (Stops, Passes))
    );
    let run = w.run(id);
    let note = "再想想".to_string();
    w.event(id, Event::Reject { run, note }, web(&w, id));
    assert_eq!(will(&w, id), (Passes, Passes));
    plan_reviewed(&w, id, Some("不用"));
    assert_eq!(at(&w, id), "code");
}

/// 完成條件鎖過、重寫後交了不同的：〔做到好〕、風險低都不代過，眼前這份會停。
#[test]
fn a_rewrite_that_changes_locked_criteria_is_said_to_stop() {
    use WillStop::{Passes, Stops};
    let table = TABLE
        .replace(
            "gives = [\"plan\"]\n",
            "gives = [\"plan\"]\ngives_criteria = true\n",
        )
        .replace(
            "ask = \"approve_plan\"\n",
            "ask = \"approve_plan\"\nlocks_criteria = true\n",
        );
    let mut w = World::empty("will-stop-criteria");
    for (key, risk) in [("through", "high"), ("low", "low")] {
        let id = w.open_with(key, "條件會換", &table, true, |j| {
            j.given = BTreeMap::from([("risk".to_string(), Fact::Str(risk.to_string()))]);
            j.snapshot = snapshot_of(&table, ASKS);
            j.brief.risk_why = Words::new("改字而已");
        });
        let plan = |item: &str| {
            assert_eq!(at(&w, id), "plan", "{key}");
            w.pass(id, web_store::criteria(&[item]), serde_json::json!({}));
        };
        to_direction(&w, id, true);
        let through = || {
            if risk == "high" {
                grant(&w, id, GrantWhat::Through);
            }
        };
        through();
        plan("看得到庫存");
        give(&w, id, true, Some("不用"));
        assert_eq!(at(&w, id), "code", "{key}");
        give(&w, id, true, None);
        assert_eq!(at(&w, id), "停 merge", "{key}");
        let (run, note) = (w.run(id), "改條件".to_string());
        w.event(id, Event::Reject { run, note }, web(&w, id));
        // 退回會連〔做到好〕一起收掉。
        through();
        plan("看得到數量");
        assert_eq!(will(&w, id), (Stops, Passes), "{key}");
        give(&w, id, true, Some("不用"));
        assert_eq!(at(&w, id), "停 ok", "{key}");
    }
}

/// 沒有核准計畫那一關、那一關要看之後才有的資料。
#[test]
fn a_gate_that_is_missing_or_not_decided_yet_is_said_so() {
    use WillStop::{NoGate, Passes, Unsure};
    let mut w = World::empty("will-stop-table");
    let none = TABLE.replace("ask = \"approve_plan\"\n", "");
    let id = w.open_with("none", "沒有那一關", &none, true, |j| {
        j.given = BTreeMap::from([("risk".to_string(), Fact::Str("high".to_string()))]);
    });
    assert_eq!(will(&w, id), (NoGate, NoGate));
    let count = "id = \"count\"\nkind = \"program\"\naction = \"fake-facts\"\nsets = [\"size\"]\n\n[[step]]\nid = \"ok\"";
    let size = "[facts.size]\ntype = \"string\"\n";
    let later = sized()
        .replace(
            &format!("{size}given = true"),
            &format!("{size}set_by = \"count\""),
        )
        .replace("id = \"ok\"", count);
    let id = w.open_with("sized", "之後才知道", &later, true, |j| {
        j.given = BTreeMap::from([("risk".to_string(), Fact::Str("high".to_string()))]);
        j.snapshot = snapshot_of(&later, ASKS);
    });
    assert_eq!(will(&w, id), (Unsure, Unsure));
    grant(&w, id, GrantWhat::Plan);
    assert_eq!(will(&w, id), (Passes, Passes));
}

/// 照 `open` 開，另外標要懂到多深（`jobs.depth`）。
fn open_labeled(
    w: &mut World,
    key: &'static str,
    risk: &str,
    prompt: &str,
    depth: Option<&str>,
) -> JobId {
    w.open_with(key, "計畫要不要看", TABLE, true, |j| {
        j.given = BTreeMap::from([("risk".to_string(), Fact::Str(risk.to_string()))]);
        j.snapshot = snapshot_of(TABLE, prompt);
        j.brief.risk_why = Words::new("改字而已");
        j.brief.depth = depth.map(str::to_string);
    })
}

/// 方向確認卡上按〔方向對〕；`card` 是真時帶記號（卡上畫了「計畫」那列才帶）。
fn press_direction(w: &World, id: JobId, actor: Actor, card: bool) -> Result<(), StoreError> {
    let run = w.run(id);
    w.h.apply(Act {
        plan_pass: card,
        ..Act::new(id, Event::Approve { run }, actor)
    })
    .map(|_| ())
}

/// 畫面拿到的 `label_pass`，與編輯器問的 `label_ahead`。
fn label(w: &World, id: JobId) -> (Option<&'static str>, Option<&'static str>) {
    let side = w
        .reader
        .one_read(|s| s.sides(&[id], store_common::NOW))
        .unwrap();
    (
        side[&id].label_pass,
        w.reader.label_ahead(&now(w, id)).unwrap(),
    )
}

/// 照標籤勾上的那筆歷史。
fn ticked_by_label(w: &World, id: JobId) -> Vec<Note> {
    let history = w.reader.history(id).unwrap();
    (history.into_iter().map(|h| h.note))
        .filter(|n| matches!(n, Note::Granted { label: Some(_), .. }))
        .collect()
}

/// 標「不用管」「抓重點」的，從方向確認卡按〔方向對〕之後，計畫審過就直接往下做，歷史寫是照標籤勾的、排在核准前面；
/// 沒標、「要能自己改」「懂透」的照舊停在核准計畫，硬送記號整筆不收（方向沒核准、歷史沒多）。
/// 拿掉 `grant.rs` 的 `tick_by_label` 那道判斷，「懂透硬送」會紅；不勾，前兩列會停在核准計畫。
#[test]
fn a_light_label_passes_the_plan_after_direction_ok_on_the_card() {
    let mut w = World::empty("label-pass");
    let cases = [
        ("skip", Some("skip"), true),
        ("gist", Some("gist"), true),
        ("edit", Some("edit"), false),
        ("deep", Some("deep"), false),
        ("none", None, false),
    ];
    for (key, depth, passes) in cases {
        let id = open_labeled(&mut w, key, "high", ASKS, depth);
        assert_eq!(
            label(&w, id),
            (None, depth.filter(|_| passes)),
            "{key} 方向還在寫"
        );
        give(&w, id, true, None);
        assert_eq!(at(&w, id), "停 dir");
        let want = depth.filter(|_| passes);
        assert_eq!(label(&w, id), (want, want), "{key} 停在方向確認");
        if !passes {
            let before = w.reader.history(id).unwrap().len();
            let forced = press_direction(&w, id, web(&w, id), true);
            assert!(
                matches!(forced, Err(StoreError::Refused(Refusal::NotNow))),
                "{key} 硬送：{forced:?}"
            );
            assert_eq!(at(&w, id), "停 dir", "{key} 硬送不能核准方向");
            assert_eq!(
                w.reader.history(id).unwrap().len(),
                before,
                "{key} 硬送不能留歷史"
            );
        }
        press_direction(&w, id, web(&w, id), passes).unwrap();
        assert_eq!(label(&w, id), (None, None), "{key} 按過之後");
        plan_reviewed(&w, id, Some("不用"));
        let end = if passes { "code" } else { "停 ok" };
        assert_eq!(at(&w, id), end, "{key}");
        let history: Vec<Note> = (w.reader.history(id).unwrap().into_iter())
            .map(|h| h.note)
            .collect();
        let tick = history
            .iter()
            .position(|n| matches!(n, Note::Granted { label: Some(_), .. }));
        if passes {
            let tick = tick.expect("歷史要寫是照標籤勾的");
            assert_eq!(
                history[tick],
                Note::Granted {
                    what: "plan".to_string(),
                    on: true,
                    label: depth.map(str::to_string),
                },
                "{key}"
            );
            assert!(
                matches!(history[tick + 1], Note::Approved { .. }),
                "{key} 勾上要排在方向核准前面：{:?}",
                history[tick + 1]
            );
        } else {
            assert_eq!(tick, None, "{key}");
        }
    }
}

/// 標了「抓重點」也照停的：審計畫的 AI 說要先看、按之前勾了先停下給我看、按之後才標要使用者看、
/// 指令核准方向（沒有記號）、沒帶記號的舊分頁。
#[test]
fn a_light_label_still_stops_when_someone_asks_or_the_card_was_not_seen() {
    let mut w = World::empty("label-stops");
    // 審計畫的 AI 說要先看。
    let id = open_labeled(&mut w, "review", "high", ASKS, Some("gist"));
    to_direction(&w, id, false);
    press_direction(&w, id, web(&w, id), true).unwrap();
    plan_reviewed(&w, id, Some("會動到正式帳號"));
    assert_eq!(at(&w, id), "停 ok", "審計畫的 AI 說要先看");

    // 按之前勾了〔計畫寫好先停下給我看〕：卡上沒那行字，硬送不收，沒帶照停。
    let id = open_labeled(&mut w, "held-before", "high", ASKS, Some("gist"));
    to_direction(&w, id, false);
    look(&w, id, true, None, web(&w, id), false).unwrap();
    assert_eq!(label(&w, id), (None, None), "標了要你看");
    let forced = press_direction(&w, id, web(&w, id), true);
    assert!(
        matches!(forced, Err(StoreError::Refused(Refusal::NotNow))),
        "{forced:?}"
    );
    press_direction(&w, id, web(&w, id), false).unwrap();
    plan_reviewed(&w, id, Some("不用"));
    assert_eq!(at(&w, id), "停 ok", "按之前勾了先停下給我看");

    // 按之後才標要使用者看。
    let id = open_labeled(&mut w, "held-after", "high", ASKS, Some("gist"));
    to_direction(&w, id, false);
    press_direction(&w, id, web(&w, id), true).unwrap();
    hold(&w, id);
    plan_reviewed(&w, id, Some("不用"));
    assert_eq!(at(&w, id), "停 ok", "按之後才標");

    // 指令核准：帶了記號不收，沒帶照停。
    let id = open_labeled(&mut w, "cli", "high", ASKS, Some("gist"));
    to_direction(&w, id, false);
    let forced = press_direction(&w, id, cli(&w, id), true);
    assert!(
        matches!(forced, Err(StoreError::Refused(Refusal::NotNow))),
        "{forced:?}"
    );
    press_direction(&w, id, cli(&w, id), false).unwrap();
    assert_eq!(label(&w, id), (None, None), "沒帶記號核准過方向");
    plan_reviewed(&w, id, Some("不用"));
    assert_eq!(at(&w, id), "停 ok", "指令核准");
    assert!(ticked_by_label(&w, id).is_empty());

    // 換版前就開著的舊分頁：不帶記號，照停。
    let id = open_labeled(&mut w, "old-tab", "high", ASKS, Some("skip"));
    to_direction(&w, id, false);
    press_direction(&w, id, web(&w, id), false).unwrap();
    plan_reviewed(&w, id, Some("不用"));
    assert_eq!(at(&w, id), "停 ok", "舊分頁");
}

/// 卡上那行字只在按下去真的會放行時出現；不出現的硬送整筆不收。本來就不會停的（開著〔做到好〕、風險低）略過記號照常核准、不另外勾。
#[test]
fn the_label_only_counts_when_pressing_would_tick() {
    let mut w = World::empty("label-when");
    // 審計畫的題目沒問「要不要先給使用者看」。
    let id = open_labeled(&mut w, "silent", "high", SILENT, Some("gist"));
    to_direction(&w, id, false);
    assert_eq!(label(&w, id), (None, None), "題目沒問過");
    assert!(press_direction(&w, id, web(&w, id), true).is_err());

    // 取消過〔計畫審過就直接做〕。
    let id = open_labeled(&mut w, "untick", "high", ASKS, Some("gist"));
    grant(&w, id, GrantWhat::Plan);
    let act = GrantAct {
        job: id,
        what: GrantWhat::Plan,
        on: false,
        head: None,
        actor: web(&w, id),
        check: None,
    };
    w.h.grant(act).unwrap();
    to_direction(&w, id, false);
    assert_eq!(label(&w, id), (None, None), "取消過勾");
    assert!(press_direction(&w, id, web(&w, id), true).is_err());

    // 表裡沒有核准計畫那一關。
    let none = TABLE.replace("ask = \"approve_plan\"\n", "");
    let id = w.open_with("no-gate", "沒有那一關", &none, true, |j| {
        j.given = BTreeMap::from([("risk".to_string(), Fact::Str("high".to_string()))]);
        j.snapshot = snapshot_of(&none, ASKS);
        j.brief.depth = Some("gist".to_string());
    });
    to_direction(&w, id, false);
    assert_eq!(label(&w, id), (None, None), "沒有核准計畫那一關");
    assert!(press_direction(&w, id, web(&w, id), true).is_err());

    // 表裡沒有方向確認那一關：不會有人看到那行字。
    let no_dir = TABLE.replace(
        "[[step]]\nid = \"dir\"\nkind = \"gate\"\ntitle = \"方向確認\"\nask = \"confirm_direction\"\nreject_to = \"say\"\n\n",
        "",
    );
    assert_ne!(no_dir, TABLE);
    let id = w.open_with("no-dir", "沒有方向那一關", &no_dir, true, |j| {
        j.given = BTreeMap::from([("risk".to_string(), Fact::Str("high".to_string()))]);
        j.snapshot = snapshot_of(&no_dir, ASKS);
        j.brief.depth = Some("gist".to_string());
    });
    assert_eq!(label(&w, id), (None, None), "沒有方向確認那一關");

    // 本來就不會停：略過記號、照常核准，不另外勾。
    for (key, risk, through) in [("through", "high", true), ("low", "low", false)] {
        let id = open_labeled(&mut w, key, risk, ASKS, Some("gist"));
        if through {
            grant(&w, id, GrantWhat::Through);
        }
        to_direction(&w, id, false);
        assert_eq!(label(&w, id), (None, None), "{key}");
        press_direction(&w, id, web(&w, id), true).unwrap();
        assert_eq!(at(&w, id), "plan", "{key}");
        assert!(ticked_by_label(&w, id).is_empty(), "{key}");
        plan_reviewed(&w, id, Some("不用"));
        assert_eq!(at(&w, id), "code", "{key}");
    }
}

/// 照標籤勾上之後，計畫重寫、完成條件跟核准過的不同：照停。
#[test]
fn a_light_label_stops_when_the_rewrite_changes_locked_criteria() {
    let table = TABLE
        .replace(
            "gives = [\"plan\"]\n",
            "gives = [\"plan\"]\ngives_criteria = true\n",
        )
        .replace(
            "ask = \"approve_plan\"\n",
            "ask = \"approve_plan\"\nlocks_criteria = true\n",
        );
    let mut w = World::empty("label-criteria");
    let id = w.open_with("gist", "條件會換", &table, true, |j| {
        j.given = BTreeMap::from([("risk".to_string(), Fact::Str("high".to_string()))]);
        j.snapshot = snapshot_of(&table, ASKS);
        j.brief.risk_why = Words::new("改字而已");
        j.brief.depth = Some("gist".to_string());
    });
    let plan = |item: &str| {
        assert_eq!(at(&w, id), "plan");
        w.pass(id, web_store::criteria(&[item]), serde_json::json!({}));
    };
    to_direction(&w, id, false);
    press_direction(&w, id, web(&w, id), true).unwrap();
    plan("看得到庫存");
    give(&w, id, true, Some("不用"));
    assert_eq!(at(&w, id), "code");
    give(&w, id, true, None);
    assert_eq!(at(&w, id), "停 merge");
    let (run, note) = (w.run(id), "改條件".to_string());
    w.event(id, Event::Reject { run, note }, web(&w, id));
    plan("看得到數量");
    give(&w, id, true, Some("不用"));
    assert_eq!(at(&w, id), "停 ok", "完成條件變了");
}

/// 拿掉「要你先看」的標記：有標籤、方向還沒確認的，畫面不說照舊停（`rule`），按〔方向對〕時帶記號就不停；
/// 沒帶記號核准過方向的，畫面說照舊停（`high`），最後也真的停在核准計畫。
#[test]
fn taking_it_off_with_a_light_label_says_what_will_happen() {
    let mut w = World::empty("label-off");
    let off = |w: &World, id: JobId| look(w, id, false, None, web(w, id), false).unwrap();

    let id = open_labeled(&mut w, "writing", "low", ASKS, Some("gist"));
    hold(&w, id);
    assert_eq!(shown(&w, id), (false, Off::Rule), "方向還在寫");
    off(&w, id);
    assert_eq!(
        (at(&w, id), risk(&w, id)),
        ("say".to_string(), "high".to_string())
    );
    give(&w, id, true, None);
    assert_eq!(label(&w, id).0, Some("gist"));
    press_direction(&w, id, web(&w, id), true).unwrap();
    plan_reviewed(&w, id, Some("不用"));
    assert_eq!(at(&w, id), "code", "方向還在寫時拿掉");

    let id = open_labeled(&mut w, "planning", "low", ASKS, Some("gist"));
    hold(&w, id);
    to_direction(&w, id, true);
    assert_eq!(shown(&w, id), (false, Off::High), "沒帶記號核准過方向");
    off(&w, id);
    plan_reviewed(&w, id, Some("不用"));
    assert_eq!(at(&w, id), "停 ok", "沒帶記號核准過方向後拿掉");
}
