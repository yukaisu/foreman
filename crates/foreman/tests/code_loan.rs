//! 拿到編輯器改（`store/apply/loan.rs`）：停在哪裡拿得走、拿不走的什麼都沒寫、拿走期間什麼都不派、交還後從哪一格接、
//! 不改了照拿走前的走法、只有拿走的那個分頁能交還與還原、工作放棄時跟著關、在編輯器代按的也要等交還，與交還後審過的不算新。
//!
//! 邊界：真的資料檔與寫入的執行緒，AI 與程式格子的結果由測試交；拿、交還的指令還沒有（下一條做），直接送 `Handle::loan`。
//! 保護不到：誰是開著的編輯器分頁（呼叫的一方判）；AI 那份資料夾真的留著改的內容在 `workspace_flow.rs`；
//! 派工單印給 AI 的那段在 `prompt_parts.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::spoken::SpokenWrite;
use foreman::store::{
    Act, Actor, By, Check, GrantAct, GrantWhat, JobId, LoanDone, LoanEnd, LoanRefusal, LoanWrite,
    Move, PrSaid, Readable, Shelf, StoreError, SwitchAct, SwitchHow, ThroughStop, UndoAct, WaitOn,
    WaitWrite, Words, through_stop,
};
use foreman_core::criteria::{Check as Line, Judged, Report, Verdict};
use foreman_core::decide::{Event, Note, Refusal, Status, Why};
use foreman_core::place::Place;
use foreman_core::table::{Body, Value as Fact};
use serde_json::json;
use std::collections::BTreeMap;
use store_common::{drop_job, move_to, readable, snapshot_of};
use web_store::World;

/// 開資料夾 → 計畫 → 核准計畫 → 開分支 → 實作 → 取回 → 推 → 審程式 → 等檢查 → 合併關 → 合併。
/// 開分支緊接在實作前面，跟正式的兩份表一樣：計畫重寫、重新核准後會再過一次。
const TABLE: &str = r#"format = 5
name = "loan"
title = "拿去改走一遍"

[[step]]
id = "workspace"
kind = "program"
action = "open-workspace"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]
gives_criteria = true

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"
locks_criteria = true

[[step]]
id = "branch"
kind = "program"
action = "open-branch"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]
keeps_changes = true
on_fail = { back_to = "plan", max = 1 }

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"

[[step]]
id = "push"
kind = "program"
action = "fake-external"

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
gives = ["review"]
checks_criteria = true
on_fail = { back_to = "code", max = 3 }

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
action = "merge"
on_fail = { back_to = "ci", max = 3 }
on_conflict = { back_to = "code", max = 2 }
"#;

/// 討論：沒有寫程式那格。
const TOPIC: &str = r#"format = 5
name = "topic"
title = "談一件事"

[[step]]
id = "talk"
kind = "ai"
prompt = "p/a.md"
"#;

const TAB: &str = "talk-1";

/// 像小修：取回那格算改了幾行，超過 150 行停在那一關。
fn small() -> String {
    let fact = "[facts.changed_lines]\ntype = \"int\"\nset_by = \"collect\"\n\n[[step]]\nid = \"workspace\"";
    let t = TABLE.replacen("[[step]]\nid = \"workspace\"", fact, 1);
    let collect = "action = \"collect-changes\"\n";
    let gate = "action = \"collect-changes\"\nsets = [\"changed_lines\"]\n\n[[step]]\nid = \"over-size\"\nkind = \"gate\"\ntitle = \"改超過 150 行\"\nask = \"over_size\"\nwhen = [{ fact = \"changed_lines\", op = \"gt\", value = 150 }]\n";
    assert_eq!(t.matches(collect).count(), 1);
    t.replace(collect, gate)
        .replacen("format = 5", "format = 8", 1)
}

/// 取回那格交「過」，帶改了幾行。
fn collect_lines(w: &World, id: JobId, lines: i64) {
    assert_eq!(at(w, id), "running collect");
    let event = Event::Passed {
        run: w.run(id),
        facts: BTreeMap::from([("changed_lines".to_string(), Fact::Int(lines))]),
        children: None,
        report: Report::default(),
    };
    w.event(id, event, Actor::Program);
}

fn now(w: &World, id: JobId) -> Readable {
    readable(w.reader.job(id).unwrap().unwrap())
}

/// 現在在哪：「running code」「gate merge」「halted review」這種，其他照原樣印。
fn at(w: &World, id: JobId) -> String {
    let r = now(w, id);
    let name = |s: usize| r.table.as_ref().unwrap().steps[s].id.clone();
    match &r.row.job.status {
        Status::Running { step, .. } => format!("running {}", name(*step)),
        Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } => format!("gate {}", name(*step)),
        Status::WaitingYou { step, .. } => format!("stuck {}", name(*step)),
        Status::Halted { step } => format!("halted {}", name(*step)),
        Status::Ready { step } => format!("ready {}", name(*step)),
        other => format!("{other:?}"),
    }
}

fn pr(head: &str, state: &str) -> PrSaid {
    PrSaid {
        number: 7,
        url: "https://github.com/example/shop/pull/7".to_string(),
        head: head.to_string(),
        state: state.to_string(),
        updated_at: None,
        carried: false,
        others: Some(Vec::new()),
        latest: true,
        local_only: false,
        resolved: None,
        only_you: None,
    }
}

/// 在跑的那格交「過」；推上去那格交 PR 的 `head` 那一版。
fn pass_as(w: &World, id: JobId, head: &str) {
    let r = now(w, id);
    let Status::Running { step, run } = r.row.job.status else {
        panic!("沒有在跑：{}", at(w, id));
    };
    let table = r.table.unwrap();
    let s = &table.steps[step];
    let mut report = Report::default();
    if let Body::Ai {
        gives_criteria,
        checks_criteria,
        ..
    } = &s.body
    {
        report.criteria = gives_criteria.then(|| vec!["甲".to_string()]);
        if let (true, Some(l)) = (*checks_criteria, &r.row.job.criteria.locked) {
            let met = |_: &String| Line {
                verdict: Verdict::Met,
                evidence: "看過".to_string(),
                by_checks: None,
            };
            report.judged = Some(Judged {
                version: l.version,
                checks: l.items.iter().map(met).collect(),
            });
        }
    }
    if s.id == "review" {
        w.say(id, run, json!({ "look_first": "不用" }));
    }
    let said = match s.id.as_str() {
        "push" => Some(pr(head, "checking")),
        "ci" => Some(pr(head, "mergeable")),
        _ => None,
    };
    let event = Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report,
    };
    w.h.apply(Act {
        pr: said,
        ..Act::new(id, event, Actor::Program)
    })
    .unwrap();
}

fn fail(w: &World, id: JobId) {
    let run = w.run(id);
    let reason = "不過".to_string();
    w.event(id, Event::Failed { run, reason }, Actor::Program);
}

/// 一格一格過（核准計畫那關由你按），走到 `until`（「running code」「gate merge」這種）。
fn go_as(w: &World, id: JobId, until: &str, head: &str) {
    for _ in 0..30 {
        let here = at(w, id);
        if here == until {
            return;
        }
        if here == "gate ok" {
            w.approve(id);
        } else if here.starts_with("running ") {
            pass_as(w, id, head);
        } else {
            panic!("走不到 {until}：停在 {here}");
        }
    }
    panic!("走了 30 格還沒到 {until}");
}

fn go(w: &World, id: JobId, until: &str) {
    go_as(w, id, until, "a1");
}

fn open(w: &mut World, key: &'static str, until: &str) -> JobId {
    let id = w.open(key, "拿去改", TABLE, true);
    go(w, id, until);
    id
}

fn loan(w: &World, write: LoanWrite) -> LoanDone {
    w.h.loan(write).unwrap()
}

fn take(w: &World, id: JobId, talk: &str) -> LoanDone {
    loan(
        w,
        LoanWrite::Take {
            job: id,
            talk: talk.to_string(),
            switch: false,
        },
    )
}

fn hand_back(w: &World, id: JobId, talk: &str) -> LoanDone {
    loan(
        w,
        LoanWrite::HandBack {
            job: id,
            talk: talk.to_string(),
            note: "按鈕字改短".to_string(),
        },
    )
}

fn end_drop(w: &World, id: JobId, talk: Option<&str>) -> LoanDone {
    loan(
        w,
        LoanWrite::EndDrop {
            job: id,
            talk: talk.map(str::to_string),
        },
    )
}

fn refused(done: &LoanDone) -> &LoanRefusal {
    match done {
        LoanDone::Refused(why) => why,
        LoanDone::Done { .. } => panic!("該不收：{done:?}"),
    }
}

fn done(d: &LoanDone) {
    assert!(matches!(d, LoanDone::Done { .. }), "該收：{d:?}");
}

/// 修改次數、執行編號、拿過幾次：不收的時候三樣都不能動。
fn mark(w: &World, id: JobId) -> (i64, u64, usize) {
    let r = now(w, id);
    let loans = w.reader.loans(id).unwrap().len();
    (r.row.version, r.row.job.last_run, loans)
}

fn seen(w: &World, id: JobId) -> i64 {
    now(w, id).row.version
}

fn open_loan(w: &World, id: JobId) -> Option<foreman::store::Loan> {
    (w.reader.loans(id).unwrap().into_iter()).find(|l| l.ended_at.is_none())
}

fn code_entry(w: &World, id: JobId) -> u32 {
    let r = now(w, id);
    let k = r
        .table
        .as_ref()
        .unwrap()
        .steps
        .iter()
        .position(|s| s.id == "code");
    r.row.job.entries[&k.unwrap()]
}

/// 停在合併那關按〔合併〕（帶你看到的那一版）。
fn press_merge(w: &World, id: JobId) -> Result<foreman::store::Applied, StoreError> {
    let check = Check::Pr {
        number: 7,
        head: w.reader.pr_row(id).unwrap().map(|p| p.head),
        approve: true,
    };
    let run = w.run(id);
    w.h.apply(Act {
        check: Some(check),
        ..Act::new(id, Event::Approve { run }, Actor::Web { seen: seen(w, id) })
    })
}

/// 上半那張表裡拿不走的每一列：回那一種原因，修改次數、執行、拿過的紀錄都沒動。
#[test]
fn rows_that_cannot_be_taken_write_nothing() {
    let mut w = World::empty("loan_refused");
    let check = |w: &World, id: JobId, want: LoanRefusal| {
        let before = mark(w, id);
        let d = take(w, id, TAB);
        assert_eq!(refused(&d), &want, "{id}：{d:?}");
        assert_eq!(mark(w, id), before, "{id} 不收卻寫了東西");
    };

    let topic = w.open("topic", "談", TOPIC, true);
    check(&w, topic, LoanRefusal::NoCode);
    // 給人看的整句。
    assert_eq!(
        refused(&take(&w, topic, TAB)).to_string(),
        "這種工作沒有程式可改（討論、量數字、寫報告、管好幾件的指揮線）"
    );

    let plan = open(&mut w, "plan", "running plan");
    check(&w, plan, LoanRefusal::NotCoding);
    go(&w, plan, "gate ok");
    check(&w, plan, LoanRefusal::NotCoding);

    let asked = open(&mut w, "asked", "running code");
    let options = json!([
        {"key": "a", "text": "先做這個", "outcome": "比較快", "recommended": true},
        {"key": "b", "text": "先做那個", "outcome": "比較完整", "recommended": false},
    ]);
    w.question(asked, w.run(asked), "先做哪個？", options, None);
    check(&w, asked, LoanRefusal::Asking);

    let waits = open(&mut w, "waits", "running review");
    let on = WaitOn::Outside("設備到貨".to_string());
    let seen = seen(&w, waits);
    w.h.wait(WaitWrite::Set {
        job: waits,
        seen,
        on,
    })
    .unwrap();
    check(&w, waits, LoanRefusal::Waiting);

    let landing = open(&mut w, "landing", "gate merge");
    press_merge(&w, landing).unwrap();
    assert_eq!(at(&w, landing), "running land");
    check(&w, landing, LoanRefusal::Merging);

    let dropped = open(&mut w, "dropped", "running review");
    drop_job(&w.h, dropped, "不做了", Actor::Program).unwrap();
    check(&w, dropped, LoanRefusal::Ended);

    let blank = open(&mut w, "blank", "running review");
    let before = mark(&w, blank);
    let d = take(&w, blank, " ");
    assert_eq!(refused(&d), &LoanRefusal::NoTab, "{d:?}");
    assert_eq!(mark(&w, blank), before);
}

/// 上半那張表裡拿得走的每一列：拿走時移到暫停、在跑的叫停；交還後去處是本週、按過開始，從對的那格接。
/// 第一次寫還沒寫完的回寫程式那格、同一次進格接著做；其他回取回那格。
#[test]
fn each_row_that_can_be_taken_hands_back_to_the_right_step() {
    let cases: [(&'static str, &str, &str); 7] = [
        ("first", "running code", "running code"),
        ("collect", "running collect", "running collect"),
        ("push", "running push", "running collect"),
        ("review", "running review", "running collect"),
        ("ci", "running ci", "running collect"),
        ("merge", "gate merge", "running collect"),
        ("stuck", "stuck push", "running collect"),
    ];
    let mut w = World::empty("loan_rows");
    for (key, until, then) in cases {
        let id = w.open(key, "拿去改", TABLE, true);
        if until == "stuck push" {
            go(&w, id, "running push");
            fail(&w, id);
        } else {
            go(&w, id, until);
        }
        assert_eq!(at(&w, id), until, "{key}");
        let entry = code_entry(&w, id);
        let was_running = until.starts_with("running ");
        done(&take(&w, id, TAB));
        let r = now(&w, id);
        assert_eq!(r.row.place, Place::Paused, "{key}");
        if was_running {
            assert!(at(&w, id).starts_with("halted "), "{key}：{}", at(&w, id));
        } else {
            assert_eq!(at(&w, id), until, "{key}");
        }
        let l = open_loan(&w, id).unwrap();
        assert!(l.was_going, "{key}");
        let last = now(&w, id).row.job.last_run;

        done(&hand_back(&w, id, TAB));
        let r = now(&w, id);
        assert_eq!(at(&w, id), then, "{key}");
        assert_eq!(
            (r.row.place, r.row.started),
            (Place::ThisWeek, true),
            "{key}"
        );
        assert_eq!(code_entry(&w, id), entry, "{key}：交還不算新的一次進格");
        let all = w.reader.loans(id).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].how, Some(LoanEnd::HandedBack));
        assert_eq!(all[0].handed_run, Some(last), "{key}");
        assert_eq!(all[0].note.as_deref(), Some("按鈕字改短"));
        let notes: Vec<Note> = (w.reader.history(id).unwrap().into_iter())
            .map(|h| h.note)
            .collect();
        assert!(
            notes
                .iter()
                .any(|n| matches!(n, Note::TakenToEditor { .. }))
        );
        assert!(
            notes
                .iter()
                .any(|n| matches!(n, Note::HandedBack { note, .. } if note == "按鈕字改短"))
        );
    }
}

/// 你自己先按了〔暫停〕再拿：照它暫停在哪一列交還、會自己接著走；不改了則留在暫停。
#[test]
fn paused_first_goes_on_after_hand_back_and_stays_paused_after_drop() {
    let mut w = World::empty("loan_paused");
    let id = open(&mut w, "back", "running review");
    w.shelve(id, Shelf::Paused);
    done(&take(&w, id, TAB));
    assert!(!open_loan(&w, id).unwrap().was_going);
    done(&hand_back(&w, id, TAB));
    assert_eq!(at(&w, id), "running collect");
    assert_eq!(now(&w, id).row.place, Place::ThisWeek);

    let id = open(&mut w, "drop", "running review");
    w.shelve(id, Shelf::Paused);
    let held = at(&w, id);
    done(&take(&w, id, TAB));
    done(&end_drop(&w, id, Some(TAB)));
    assert_eq!(at(&w, id), held);
    assert_eq!(now(&w, id).row.place, Place::Paused);
    let all = w.reader.loans(id).unwrap();
    assert_eq!(all[0].how, Some(LoanEnd::Dropped));
}

/// 拿走期間〔開始〕、重試、設等待、換步驟表都不收，沒有 AI 被派出去；〔繼續〕只換去處照收，之後還交還得回來。
/// 按〔開始〕不收時的原因寫得出哪時拿走、到編輯器說哪兩句，面板收到的是做不了（`told`）加這整句。
#[test]
fn nothing_is_dispatched_while_lent() {
    let mut w = World::empty("loan_frozen");
    // 先登記第 1 版（開工作用的那份），再發第 2 版給換版用。
    w.publish(snapshot_of(TABLE, "做一件事"));
    let id = open(&mut w, "frozen", "running review");
    w.publish(snapshot_of(
        &TABLE.replace("title = \"合併\"", "title = \"合併了\""),
        "做一件事",
    ));
    done(&take(&w, id, TAB));
    let last = now(&w, id).row.job.last_run;
    let lent = |e: StoreError| {
        assert!(
            matches!(e, StoreError::Lent { job, .. } if job == id),
            "{e:?}"
        );
        let say = e.to_string();
        assert!(say.contains("交還") && say.contains("不改了"), "{say}");
        // 面板按下去收到的：做不了（told），原因整句照給。
        let reply = foreman::web::press::reply::of_store(&e);
        assert_eq!(
            (&reply["error"], &reply["reason"], &reply["raw"]),
            (&json!("refused"), &json!("told"), &json!(say)),
            "{reply}"
        );
    };

    // 〔繼續〕只換去處：照收，還是不派。
    move_to(
        &w.h,
        id,
        Move::To(Shelf::ThisWeek),
        Actor::Web { seen: seen(&w, id) },
    )
    .unwrap();
    let e = move_to(&w.h, id, Move::Start, Actor::Web { seen: seen(&w, id) }).unwrap_err();
    lent(e);
    let run = last;
    let retry = Act::new(id, Event::Retry { run }, Actor::Web { seen: seen(&w, id) });
    lent(w.h.apply(retry).unwrap_err());
    let on = WaitOn::Outside("設備到貨".to_string());
    let e = (w.h)
        .wait(WaitWrite::Set {
            job: id,
            seen: seen(&w, id),
            on,
        })
        .unwrap_err();
    lent(e);
    let switch = SwitchAct {
        job: id,
        to: 2,
        how: SwitchHow::MoveOn,
        why: Words::new("換新版").unwrap(),
        seen: seen(&w, id),
        by: By::Cli,
    };
    lent(w.h.switch_table(switch).unwrap_err());
    assert_eq!(now(&w, id).row.job.last_run, last, "拿走期間派出了 AI");
    assert!(at(&w, id).starts_with("halted "));

    // 先按過〔繼續〕的也還得回來。
    done(&hand_back(&w, id, TAB));
    assert_eq!(at(&w, id), "running collect");
}

/// 在編輯器說了、AI 替他按的（`Actor::Spoken`）也算人送的：拿走期間核准、退回都不收，
/// 什麼都沒寫、核對過的那一列也沒被算成用掉；不改了之後同一列照收。
/// 擋的條件是「不是程式送的」，改成只列網頁、指令兩種時這支會紅。
#[test]
fn pressing_for_you_waits_for_the_loan_too() {
    let mut w = World::empty("loan_spoken");
    let id = open(&mut w, "spoken", "gate merge");
    let said = SpokenWrite {
        job: id,
        action: "plan_approve".to_string(),
        said_id: "line-lent".to_string(),
        said: "可以".to_string(),
        said_at: web_store::ago(3_000),
    };
    let row = w.h.spoken(said).unwrap();
    let press = |w: &World, event: Event| {
        let check = Check::Pr {
            number: 7,
            head: w.reader.pr_row(id).unwrap().map(|p| p.head),
            approve: matches!(event, Event::Approve { .. }),
        };
        let actor = Actor::Spoken {
            seen: seen(w, id),
            id: row,
        };
        w.h.apply(Act {
            check: Some(check),
            ..Act::new(id, event, actor)
        })
    };

    done(&take(&w, id, TAB));
    let before = mark(&w, id);
    let run = w.run(id);
    for event in [
        Event::Approve { run },
        Event::Reject {
            run,
            note: "按鈕字改短".to_string(),
        },
    ] {
        let e = press(&w, event).unwrap_err();
        assert!(
            matches!(e, StoreError::Lent { job, .. } if job == id),
            "{e:?}"
        );
    }
    assert_eq!(mark(&w, id), before, "拿走期間代按寫了東西");
    assert!(
        w.reader.spoken_used().unwrap().is_empty(),
        "不收卻用掉了那一列"
    );

    done(&end_drop(&w, id, Some(TAB)));
    assert_eq!(at(&w, id), "gate merge");
    press(&w, Event::Approve { run: w.run(id) }).unwrap();
    assert_eq!(at(&w, id), "running land");
    assert_eq!(
        w.reader.spoken_used().unwrap(),
        vec![("line-lent".to_string(), id)]
    );
}

/// 換過步驟表的工作拿走之後，換回也不收。
#[test]
fn switching_back_is_refused_while_lent() {
    let mut w = World::empty("loan_switch_back");
    w.publish(snapshot_of(TABLE, "做一件事"));
    let id = open(&mut w, "back", "gate merge");
    w.publish(snapshot_of(
        &TABLE.replace("title = \"合併\"", "title = \"合併了\""),
        "做一件事",
    ));
    let switch = SwitchAct {
        job: id,
        to: 2,
        how: SwitchHow::MoveOn,
        why: Words::new("換新版").unwrap(),
        seen: seen(&w, id),
        by: By::Cli,
    };
    w.h.switch_table(switch).unwrap();
    done(&take(&w, id, TAB));
    let before = mark(&w, id);
    let back = foreman::store::SwitchBack {
        job: id,
        why: Words::new("換回舊版").unwrap(),
        seen: seen(&w, id),
        by: By::Cli,
    };
    let e = w.h.switch_back(back).unwrap_err();
    assert!(matches!(e, StoreError::Lent { .. }), "{e:?}");
    assert_eq!(mark(&w, id), before);
}

/// 改版工作換過步驟表的工作拿走之後，按改版的換回也不收，什麼都沒寫。
/// 改版工作整件走一遍要引擎與判斷的 AI（`job_upgrade.rs`），這裡手動換版，再補一筆改版紀錄說是那件改版換的。
#[test]
fn undoing_an_upgrade_is_refused_while_lent() {
    let mut w = World::empty("loan_undo_upgrade");
    w.publish(snapshot_of(TABLE, "做一件事"));
    let id = open(&mut w, "undo", "gate merge");
    let up = w.open("upgrade", "改版", TOPIC, false);
    w.publish(snapshot_of(
        &TABLE.replace("title = \"合併\"", "title = \"合併了\""),
        "做一件事",
    ));
    let switch = SwitchAct {
        job: id,
        to: 2,
        how: SwitchHow::MoveOn,
        why: Words::new("換新版").unwrap(),
        seen: seen(&w, id),
        by: By::Cli,
    };
    w.h.switch_table(switch).unwrap();
    w.exec(
        "INSERT INTO upgrades (job_id, table_name, to_version, at) VALUES (?1, 'loan', 2, 0)",
        [up],
    );
    w.exec(
        "INSERT INTO upgrade_items (upgrade, target, from_version, from_fp, listed, outcome, switch_id) \
         SELECT ?1, job_id, 1, from_fp, '{}', 'applied', id FROM job_switches WHERE job_id = ?2",
        rusqlite::params![up, id],
    );
    done(&take(&w, id, TAB));
    let before = mark(&w, id);
    let undo = UndoAct {
        upgrade: up,
        job: id,
        why: Words::new("判錯了").unwrap(),
        seen: seen(&w, id),
        by: By::Cli,
    };
    let e = w.h.undo_upgrade(undo).unwrap_err();
    assert!(
        matches!(e, StoreError::Lent { job, .. } if job == id),
        "{e:?}"
    );
    assert_eq!(mark(&w, id), before);
}

/// 交還只由交還那筆寫入自己送：從一般入口送 `Event::HandBack`，指令、網頁、程式送的都不收，什麼都沒寫。
/// 不然沒拿走也能叫 AI 從取回那格接著走。
#[test]
fn hand_back_from_the_general_entry_is_refused() {
    let mut w = World::empty("loan_general_entry");
    let id = open(&mut w, "general", "running review");
    w.shelve(id, Shelf::Paused);
    assert_eq!(at(&w, id), "halted review");
    let before = mark(&w, id);
    let v = seen(&w, id);
    for actor in [
        Actor::Cli { seen: v },
        Actor::Web { seen: v },
        Actor::Program,
    ] {
        let who = format!("{actor:?}");
        let event = Event::HandBack { collected: true };
        let e = w.h.apply(Act::new(id, event, actor)).unwrap_err();
        assert_eq!(e, StoreError::Refused(Refusal::NotNow), "{who}");
        assert_eq!(mark(&w, id), before, "{who}");
    }
}

/// 停在合併那關拿走：按〔合併〕不收；打勾〔檢查過了就自己合〕照存、按〔繼續〕都還停在那關。
/// 不改了（內容沒變）照勾的合；改了再交還不照舊的勾合，新的一版要重新走到合併那關。
#[test]
fn agreements_wait_for_the_loan_and_do_not_carry_over_a_hand_back() {
    let mut w = World::empty("loan_agree");
    let grant = |w: &World, id: JobId| {
        let head = w.reader.pr_row(id).unwrap().map(|p| p.head);
        w.h.grant(GrantAct {
            job: id,
            what: GrantWhat::Merge,
            on: true,
            head,
            actor: Actor::Web { seen: seen(w, id) },
            check: None,
        })
        .unwrap();
    };

    let dropped = open(&mut w, "dropped", "gate merge");
    done(&take(&w, dropped, TAB));
    let e = press_merge(&w, dropped).unwrap_err();
    assert!(matches!(e, StoreError::Lent { .. }), "{e:?}");
    grant(&w, dropped);
    assert_eq!(at(&w, dropped), "gate merge");
    move_to(
        &w.h,
        dropped,
        Move::To(Shelf::ThisWeek),
        Actor::Web {
            seen: seen(&w, dropped),
        },
    )
    .unwrap();
    assert_eq!(at(&w, dropped), "gate merge");
    done(&end_drop(&w, dropped, Some(TAB)));
    assert_eq!(at(&w, dropped), "running land", "不改了照勾的走");

    let handed = open(&mut w, "handed", "gate merge");
    done(&take(&w, handed, TAB));
    grant(&w, handed);
    done(&hand_back(&w, handed, TAB));
    assert_eq!(at(&w, handed), "running collect");
    go_as(&w, handed, "gate merge", "a2");
    assert_eq!(
        at(&w, handed),
        "gate merge",
        "勾的是舊的那一版，新的一版要停下"
    );
}

/// 交還等於又改過一次：之前審過的不算新，〔做到好〕要等新的一輪審過。
#[test]
fn a_review_before_the_hand_back_is_not_fresh() {
    let mut w = World::empty("loan_fresh");
    let stop = |w: &World, id: JobId| {
        let r = now(w, id);
        through_stop(&w.sql, id, r.table.as_ref().unwrap(), &r.row.job).unwrap()
    };
    let id = open(&mut w, "fresh", "gate merge");
    assert_ne!(stop(&w, id), Some(ThroughStop::NotReviewed));
    done(&take(&w, id, TAB));
    done(&hand_back(&w, id, TAB));
    assert_eq!(stop(&w, id), Some(ThroughStop::NotReviewed));
    go(&w, id, "running ci");
    assert_ne!(stop(&w, id), Some(ThroughStop::NotReviewed));
}

/// 只有拿走的那個分頁能交還、還原；別的分頁要明說換過來。還原開始後不收交還；換了分頁，新分頁做得完還原。
/// 不收的時候什麼都沒寫。
#[test]
fn only_the_tab_that_took_it_can_hand_back_or_drop() {
    let mut w = World::empty("loan_tabs");
    let id = open(&mut w, "tabs", "running review");
    done(&take(&w, id, TAB));
    // 同一個分頁再拿一次：回同一列，不再寫。
    let before = mark(&w, id);
    done(&take(&w, id, TAB));
    assert_eq!(mark(&w, id), before);

    let other = "talk-2";
    let before = mark(&w, id);
    let took = open_loan(&w, id).unwrap().taken_at;
    let d = take(&w, id, other);
    assert!(
        matches!(refused(&d), LoanRefusal::TakenByOther { taken_at } if *taken_at == took),
        "{d:?}"
    );
    // 給人看的整句帶拿走的時間、說要明說換過來。
    let say = refused(&d).to_string();
    assert!(
        say.contains("另一個編輯器分頁") && say.contains("明說換過來"),
        "{say}"
    );
    let not_tab = |d: &LoanDone| matches!(refused(d), LoanRefusal::NotTheTab { taken_at } if *taken_at == took);
    assert!(not_tab(&hand_back(&w, id, other)));
    assert!(not_tab(&end_drop(&w, id, Some(other))));
    let blank = LoanWrite::HandBack {
        job: id,
        talk: TAB.to_string(),
        note: "  ".to_string(),
    };
    assert!(matches!(refused(&loan(&w, blank)), LoanRefusal::NoNote));
    assert_eq!(mark(&w, id), before);

    done(&loan(
        &w,
        LoanWrite::BeginDrop {
            job: id,
            talk: Some(TAB.to_string()),
        },
    ));
    assert!(matches!(
        refused(&hand_back(&w, id, TAB)),
        LoanRefusal::Dropping
    ));
    done(&loan(
        &w,
        LoanWrite::Take {
            job: id,
            talk: other.to_string(),
            switch: true,
        },
    ));
    let l = open_loan(&w, id).unwrap();
    assert_eq!(l.talk, other);
    assert!(l.dropping_at.is_some(), "換分頁不清掉正在還原");
    assert!(matches!(
        refused(&hand_back(&w, id, other)),
        LoanRefusal::Dropping
    ));
    assert!(not_tab(&end_drop(&w, id, Some(TAB))));
    done(&end_drop(&w, id, Some(other)));
    assert_eq!(at(&w, id), "running review", "拿走前在跑的接著跑");
    assert!(open_loan(&w, id).is_none());
    // 本人在終端機只收還原，不收交還：交還一定要帶分頁，型別就擋住了；拿走之後終端機還原得了。
    done(&take(&w, id, TAB));
    done(&end_drop(&w, id, None));
}

/// 拿走期間放棄：那列跟著關成工作結束，不會留著「在編輯器手上」。
#[test]
fn dropping_the_job_closes_the_loan() {
    let mut w = World::empty("loan_job_ended");
    let id = open(&mut w, "ended", "running review");
    done(&take(&w, id, TAB));
    drop_job(&w.h, id, "不做了", Actor::Web { seen: seen(&w, id) }).unwrap();
    assert!(open_loan(&w, id).is_none());
    assert_eq!(w.reader.loans(id).unwrap()[0].how, Some(LoanEnd::JobEnded));
}

/// 審不過退回實作（取回過了）拿走再交還，走取回；之後實作又不過、計畫重寫重新核准，剛照新計畫開始寫就拿走，
/// 交還後由 AI 做完，不直接拿去取回（開分支那格又過了一次，之前的取回不算）。
#[test]
fn a_rewritten_plan_is_finished_by_the_ai() {
    let mut w = World::empty("loan_rewrite");
    let id = open(&mut w, "rewrite", "running review");
    fail(&w, id);
    assert_eq!(at(&w, id), "running code");
    done(&take(&w, id, TAB));
    done(&hand_back(&w, id, TAB));
    assert_eq!(at(&w, id), "running collect", "取回過的實作交還後走取回");

    go(&w, id, "running review");
    fail(&w, id);
    assert_eq!(at(&w, id), "running code");
    fail(&w, id);
    assert_eq!(at(&w, id), "running plan");
    go(&w, id, "running code");
    let entry = code_entry(&w, id);
    done(&take(&w, id, TAB));
    done(&hand_back(&w, id, TAB));
    assert_eq!(
        at(&w, id),
        "running code",
        "照新計畫第一次寫的交還後由 AI 做完"
    );
    assert_eq!(code_entry(&w, id), entry);
}

/// 換過步驟表、最後一次取回之後有新表認不出來的格子：當成沒取回過，交還後由 AI 做完（多跑一輪、不少檢查）。
#[test]
fn steps_the_table_no_longer_has_count_as_not_collected() {
    let mut w = World::empty("loan_gone");
    let id = open(&mut w, "gone", "running review");
    fail(&w, id);
    assert_eq!(at(&w, id), "running code");
    let review = 7;
    w.exec(
        "UPDATE runs SET step = 10000 + step WHERE job_id = ?1 AND step = ?2",
        rusqlite::params![id, review],
    );
    done(&take(&w, id, TAB));
    done(&hand_back(&w, id, TAB));
    assert_eq!(at(&w, id), "running code");
}

/// 小修停在「改超過 150 行」拿走、改小再交還：重新算有沒有超出範圍，改小了就不再停。
#[test]
fn an_over_size_stop_is_counted_again_after_hand_back() {
    let mut w = World::empty("loan_small");
    let t = small();
    let id = w.open("small", "小修", &t, true);
    go(&w, id, "running collect");
    collect_lines(&w, id, 200);
    assert_eq!(at(&w, id), "gate over-size");
    done(&take(&w, id, TAB));
    done(&hand_back(&w, id, TAB));
    collect_lines(&w, id, 120);
    assert_eq!(at(&w, id), "running push");
}
