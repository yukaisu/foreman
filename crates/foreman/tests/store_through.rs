//! 〔做到好〕（through）：按一次，示意圖、計畫、等你按〔開始寫程式〕、合併都由程式同一筆過；方向、小修的〔開始〕、
//! 超出範圍照停。合併另有五種照樣停，就算〔檢查過了就自己合〕也勾著同一版：沒重審（或審完改了完成條件）、
//! 改到檢查設定、審的人說要先給使用者看、混進別人的提交、舊步驟表。沒按的時候每一關都停。
//!
//! 邊界：真的資料檔與寫入的執行緒，GitHub 那幾格的結果由測試交。按鈕還沒有（下一條做），這裡直接送寫入那層。
//! `look_first` 還沒有 AI 交得出來，直接寫進 `lines`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::{
    Act, Actor, Check, GrantAct, GrantWhat, JobId, Move, OtherCommit, PrSaid, Readable, Shelf,
    StoreError, ThroughStop, Words, through_stop,
};
use foreman_core::criteria::{Check as Line, Judged, Report, Verdict};
use foreman_core::decide::{Event, Note, Refusal, Status, Why};
use foreman_core::table::{Body, Value as Fact};
use std::collections::BTreeMap;
use store_common::readable;
use web_store::World;

/// 開資料夾與分支 → 方向 → 示意圖 → 計畫 → 審計畫 → 核准計畫 → 等你按〔開始寫程式〕 → 實作 → 收回 → 推 → 審程式 → 等檢查 → 合併。
const FULL: &str = r#"format = 5
name = "through"
title = "做到好走一遍"

[facts.guarded]
type = "string"
set_by = "collect"

[facts.outside]
type = "bool"
set_by = "collect"

[[step]]
id = "workspace"
kind = "program"
action = "open-workspace"

[[step]]
id = "branch"
kind = "program"
action = "open-branch"

[[step]]
id = "say"
kind = "ai"
prompt = "p/a.md"
gives = ["direction"]

[[step]]
id = "dir"
kind = "gate"
title = "方向"
ask = "confirm_direction"
reject_to = "say"

[[step]]
id = "draw"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "look"
kind = "gate"
title = "示意圖"
ask = "mockup"
reject_to = "draw"

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives = ["plan"]
gives_criteria = true

[[step]]
id = "plan-review"
kind = "ai"
prompt = "p/a.md"
gives = ["review"]

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
reject_to = "plan"
locks_criteria = true

[[step]]
id = "go"
kind = "gate"
title = "開始寫程式"
ask = "start"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]
keeps_changes = true

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"
sets = ["guarded", "outside"]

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

const GUARDED: &str = "[facts.guarded]\ntype = \"string\"\nset_by = \"collect\"\n\n";
const OUTSIDE: &str = "[facts.outside]\ntype = \"bool\"\nset_by = \"collect\"\n\n";

/// 收回改動那格只算有沒有超出範圍（現在的小修）。
fn outside_only() -> String {
    let t = FULL.replace(GUARDED, "").replace("\"guarded\", ", "");
    assert!(!t.contains("guarded"));
    t
}

/// 兩樣都不算（現在的一般工作）。
fn old_table() -> String {
    let t = outside_only().replace(OUTSIDE, "");
    let t = t.replace("sets = [\"outside\"]\n", "");
    assert!(!t.contains("outside"));
    t
}

/// 整格拿掉。
fn without(table: &str, id: &str) -> String {
    let steps: Vec<&str> = table.split("[[step]]\n").collect();
    let head = format!("id = \"{id}\"\n");
    let left: Vec<&str> = (steps.iter().copied())
        .filter(|s| !s.starts_with(&head))
        .collect();
    assert_eq!(left.len() + 1, steps.len());
    left.join("[[step]]\n")
}

/// `before` 那格前面插一格。
fn insert(table: &str, before: &str, step: &str) -> String {
    let at = format!("[[step]]\nid = \"{before}\"\n");
    assert_eq!(table.matches(&at).count(), 1);
    table.replace(&at, &format!("[[step]]\n{step}\n\n{at}"))
}

/// AI、程式各格交什麼。
#[derive(Clone)]
struct How {
    head: &'static str,
    /// 審程式答「要不要先給使用者看」；沒答是 `None`。
    look: Option<&'static str>,
    guarded: &'static str,
    outside: bool,
    others: usize,
}

const FINE: How = How {
    head: "a1",
    look: Some("不用"),
    guarded: "",
    outside: false,
    others: 0,
};

fn now(w: &World, id: JobId) -> Readable {
    readable(w.reader.job(id).unwrap().unwrap())
}

/// 在跑或停著的那格叫什麼。
fn step(w: &World, id: JobId) -> String {
    let r = now(w, id);
    match r.row.job.status {
        Status::Running { step, .. } | Status::WaitingYou { step, .. } => {
            r.table.unwrap().steps[step].id.clone()
        }
        other => panic!("沒停在哪一格：{other:?}"),
    }
}

fn is_running(w: &World, id: JobId) -> bool {
    matches!(now(w, id).row.job.status, Status::Running { .. })
}

/// 停在關卡 `gate`。
fn at_gate(w: &World, id: JobId, gate: &str) {
    let s = now(w, id).row.job.status;
    assert!(
        matches!(s, Status::WaitingYou { why: Why::Gate, .. }) && step(w, id) == gate,
        "要停在 {gate}：{s:?}"
    );
}

fn running(w: &World, id: JobId, name: &str) {
    assert!(
        is_running(w, id) && step(w, id) == name,
        "要在跑 {name}：{:?}",
        now(w, id).row.job.status
    );
}

fn pr(how: &How, state: &str) -> PrSaid {
    let other = |n: usize| OtherCommit {
        sha: format!("{n:040}"),
        title: "別人推的".to_string(),
    };
    PrSaid {
        number: 7,
        url: "https://github.com/example/shop/pull/7".to_string(),
        head: how.head.to_string(),
        state: state.to_string(),
        updated_at: None,
        carried: false,
        others: Some((0..how.others).map(other).collect()),
    }
}

/// 在跑的那格交「過」。
fn pass(w: &World, id: JobId, how: &How) {
    let r = now(w, id);
    let (name, run) = (step(w, id), w.run(id));
    let table = r.table.unwrap();
    let at = table.steps.iter().find(|s| s.id == name).unwrap();
    let mut report = Report::default();
    let mut facts = BTreeMap::new();
    match &at.body {
        Body::Ai {
            gives_criteria,
            checks_criteria,
            ..
        } => {
            report.criteria = gives_criteria.then(|| vec!["甲".to_string()]);
            if let (true, Some(l)) = (*checks_criteria, &r.row.job.criteria.locked) {
                let met = |_: &String| Line {
                    verdict: Verdict::Met,
                    evidence: "看過".to_string(),
                };
                report.judged = Some(Judged {
                    version: l.version,
                    checks: l.items.iter().map(met).collect(),
                });
            }
        }
        Body::Program { sets, .. } => {
            for name in sets {
                let v = match name.as_str() {
                    "guarded" => Fact::Str(how.guarded.to_string()),
                    _ => Fact::Bool(how.outside),
                };
                facts.insert(name.clone(), v);
            }
        }
        other => panic!("{other:?}"),
    }
    if name == "review" {
        look(w, id, run, how.look);
    }
    let event = Event::Passed {
        run,
        facts,
        children: None,
        report,
    };
    let said = match name.as_str() {
        "push" => Some(pr(how, "checking")),
        "ci" => Some(pr(how, "mergeable")),
        _ => None,
    };
    w.h.apply(Act {
        pr: said,
        ..Act::new(id, event, Actor::Program)
    })
    .unwrap();
}

fn look(w: &World, id: JobId, run: u64, said: Option<&str>) {
    if let Some(v) = said {
        w.say(id, run, serde_json::json!({ "look_first": v }));
    }
}

fn fail(w: &World, id: JobId) {
    let reason = "不過".to_string();
    let run = w.run(id);
    w.event(id, Event::Failed { run, reason }, Actor::Program);
}

/// 一格一格過，走到在跑 `until` 或停下。
fn go(w: &World, id: JobId, until: &str, how: &How) {
    for _ in 0..30 {
        if !is_running(w, id) || step(w, id) == until {
            return;
        }
        pass(w, id, how);
    }
    panic!("走了 30 格還沒停");
}

fn send(
    w: &World,
    id: JobId,
    what: GrantWhat,
    on: bool,
    actor: Option<Actor>,
) -> Result<(), StoreError> {
    let seen = now(w, id).row.version;
    let head = match what {
        GrantWhat::Merge if on => w.reader.pr_row(id).unwrap().map(|p| p.head),
        _ => None,
    };
    w.h.grant(GrantAct {
        job: id,
        what,
        on,
        head,
        actor: actor.unwrap_or(Actor::Web { seen }),
        check: None,
    })
    .map(|_| ())
}

fn press(w: &World, id: JobId) {
    send(w, id, GrantWhat::Through, true, None).unwrap();
}

/// 開一件、按〔做到好〕（`on` 是真時）、確認方向，走到在跑 `until`。
fn begin(w: &mut World, key: &'static str, table: &str, on: bool, until: &str, how: &How) -> JobId {
    let id = w.open(key, "做到好", table, true);
    if on {
        press(w, id);
    }
    go(w, id, "land", how);
    at_gate(w, id, "dir");
    w.approve(id);
    go(w, id, until, how);
    id
}

/// 由程式過的每一關：（關卡, 照哪一格）。
fn passed(w: &World, id: JobId) -> Vec<(String, String)> {
    let table = now(w, id).table.unwrap();
    (w.reader.history(id).unwrap().into_iter())
        .filter_map(|h| match h.note {
            Note::GrantPassed { step, what } => Some((table.steps[step].id.clone(), what)),
            _ => None,
        })
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    (list.iter())
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

fn stop(w: &World, id: JobId) -> Option<ThroughStop> {
    let r = now(w, id);
    through_stop(&w.sql, id, r.table.as_ref().unwrap(), &r.row.job).unwrap()
}

/// 照〔做到好〕過的那一版。
fn head(w: &World, id: JobId) -> Option<String> {
    let sql = "SELECT head FROM grants WHERE job_id = ?1 AND what = 'through'";
    w.sql.query_row(sql, [id], |r| r.get(0)).unwrap()
}

#[test]
fn one_press_goes_from_the_plan_to_the_merge_and_only_stops_at_the_direction() {
    let mut w = World::empty("through_whole");
    let id = begin(&mut w, "on", FULL, true, "land", &FINE);
    // 核准計畫與緊接著的〔開始寫程式〕是同一筆過的：中間沒有別的寫入來叫它。
    running(&w, id, "land");
    let all = [
        ("look", "through"),
        ("ok", "through"),
        ("go", "through"),
        ("merge", "through"),
    ];
    assert_eq!(passed(&w, id), pairs(&all));
    assert_eq!(head(&w, id).as_deref(), Some("a1"));
    assert_eq!(w.reader.approved_heads(id).unwrap(), ["a1"]);
    assert!(w.reader.carried_allowed(id).unwrap());

    // 〔計畫審過就直接做〕也勾著：照它過，後面那關照樣接著過。
    let both = w.open("both", "兩個都勾", FULL, true);
    send(&w, both, GrantWhat::Plan, true, None).unwrap();
    press(&w, both);
    go(&w, both, "land", &FINE);
    w.approve(both);
    go(&w, both, "land", &FINE);
    running(&w, both, "land");
    let all = [
        ("look", "through"),
        ("ok", "plan"),
        ("go", "through"),
        ("merge", "through"),
    ];
    assert_eq!(passed(&w, both), pairs(&all));

    // 沒按的那件每一關都停。
    let off = begin(&mut w, "off", FULL, false, "land", &FINE);
    for gate in ["look", "ok", "go"] {
        at_gate(&w, off, gate);
        w.approve(off);
        go(&w, off, "land", &FINE);
    }
    at_gate(&w, off, "merge");
    assert!(passed(&w, off).is_empty());
}

/// 每一種關卡各自過不過。
#[test]
fn only_the_mockup_and_start_coding_gates_pass_without_looking_further() {
    let mut w = World::empty("through_gates");
    let cases = [
        ("confirm_direction", false),
        ("confirm_start", false),
        ("first_take", false),
        ("over_size", false),
        ("outside", false),
        ("", false),
        ("mockup", true),
        ("start", true),
    ];
    for (ask, passes) in cases {
        let line = match ask {
            "" => String::new(),
            a => format!("ask = \"{a}\"\n"),
        };
        let table = format!(
            "format = 8\nname = \"g\"\ntitle = \"一關\"\n\n\
             [[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n\n\
             [[step]]\nid = \"gate\"\nkind = \"gate\"\ntitle = \"停\"\n{line}\n\
             [[step]]\nid = \"b\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n\n\
             [[step]]\nid = \"merge\"\nkind = \"gate\"\ntitle = \"合併\"\nask = \"merge\"\n"
        );
        for on in [true, false] {
            let key: &'static str = Box::leak(format!("{ask}-{on}").into_boxed_str());
            let id = w.open(key, key, &table, true);
            if on {
                press(&w, id);
            }
            pass(&w, id, &FINE);
            if on && passes {
                running(&w, id, "b");
            } else {
                at_gate(&w, id, "gate");
            }
        }
    }
}

/// 五種停下，〔檢查過了就自己合〕沒勾、勾著同一版各跑一次。拿掉任何一種判斷，那一列會自己合。
#[test]
fn five_reasons_still_stop_at_the_merge_even_with_the_other_tick() {
    let mut w = World::empty("through_stops");
    let extra = "id = \"touch\"\nkind = \"ai\"\nprompt = \"p/a.md\"\nkeeps_changes = true\n\n\
                 [[step]]\nid = \"collect-again\"\nkind = \"program\"\naction = \"collect-changes\"";
    // 標了 keeps_changes 的格子後面一定要接收回改動。
    let touched = insert(FULL, "ci", extra);
    let bad = |edit: fn(&mut How)| {
        let mut how = FINE;
        edit(&mut how);
        how
    };
    use ThroughStop::*;
    let cases: Vec<(&str, String, How, ThroughStop)> = vec![
        ("沒審程式", without(FULL, "review"), FINE, NotReviewed),
        ("審完又改", touched, FINE, NotReviewed),
        ("審完改條件", FULL.into(), FINE, CriteriaChanged),
        ("舊步驟表", old_table(), FINE, OldTable),
        (
            "改到檢查設定",
            FULL.into(),
            bad(|h| h.guarded = ".github/workflows/ci.yml"),
            Guarded(".github/workflows/ci.yml".into()),
        ),
        (
            "超出小修範圍",
            outside_only(),
            bad(|h| h.outside = true),
            Guarded(String::new()),
        ),
        (
            "要先看",
            FULL.into(),
            bad(|h| h.look = Some("要：改到登入")),
            LookFirst("要：改到登入".into()),
        ),
        (
            "沒答",
            FULL.into(),
            bad(|h| h.look = None),
            LookFirst(String::new()),
        ),
        ("別人推的", FULL.into(), bad(|h| h.others = 1), Others),
    ];
    for (name, table, how, want) in cases {
        for tick in [false, true] {
            let key: &'static str = Box::leak(format!("{name}-{tick}").into_boxed_str());
            let id = begin(&mut w, key, &table, true, "ci", &how);
            running(&w, id, "ci");
            if tick {
                send(&w, id, GrantWhat::Merge, true, None).unwrap();
            }
            if want == CriteriaChanged {
                let event = Event::SetCriteria {
                    items: vec!["乙".to_string()],
                    why: "講清楚".to_string(),
                };
                let seen = now(&w, id).row.version;
                w.event(id, event, Actor::Web { seen });
            }
            pass(&w, id, &how);
            at_gate(&w, id, "merge");
            assert_eq!(stop(&w, id), Some(want.clone()), "{key}");
            assert_eq!(head(&w, id), None, "{key}");
        }
    }
    // 一種都沒中就過；只算有沒有超出範圍的表（小修），沒超出也過。
    for (key, table) in [("都好", FULL.to_string()), ("小修", outside_only())] {
        let id = begin(&mut w, key, &table, true, "land", &FINE);
        running(&w, id, "land");
    }
    // PR 還不能合：不過，也沒有原因。
    let id = begin(&mut w, "在檢查", FULL, true, "ci", &FINE);
    let run = w.run(id);
    let event = Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    };
    w.event(id, event, Actor::Program);
    at_gate(&w, id, "merge");
    assert_eq!(stop(&w, id), None);
}

/// 審程式的人有一輪說要看，後面改口也停；後面漏答也停。使用者按過〔合併〕之後重算。
#[test]
fn every_review_round_must_say_no_until_you_press_merge() {
    let mut w = World::empty("through_rounds");
    let key = [
        ("改口", "要：改到登入", FINE),
        ("漏答", "不用", How { look: None, ..FINE }),
    ];
    for (name, first, then) in key {
        let id = begin(&mut w, name, FULL, true, "review", &FINE);
        look(&w, id, w.run(id), Some(first));
        fail(&w, id);
        running(&w, id, "code");
        go(&w, id, "land", &then);
        at_gate(&w, id, "merge");
        let want = if name == "改口" { first } else { "" };
        assert_eq!(stop(&w, id), Some(ThroughStop::LookFirst(want.into())));
    }

    let id = w.ids["改口"];
    w.at(100);
    let run = w.run(id);
    let seen = now(&w, id).row.version;
    let check = Check::Pr {
        number: 7,
        head: Some("a1".to_string()),
        approve: true,
    };
    w.h.apply(Act {
        check: Some(check),
        ..Act::new(id, Event::Approve { run }, Actor::Web { seen })
    })
    .unwrap();
    running(&w, id, "land");
    w.at(90);
    let conflict = Event::Conflicted {
        run: w.run(id),
        reason: "跟主分支衝突".to_string(),
    };
    w.event(id, conflict, Actor::Program);
    running(&w, id, "code");
    go(&w, id, "land", &How { head: "b2", ..FINE });
    running(&w, id, "land");
    assert_eq!(head(&w, id).as_deref(), Some("b2"));
}

/// 審完檢查紅了、AI 又改：重審過才合，記下的是新的那一版。
#[test]
fn a_redone_version_is_reviewed_again_and_that_version_is_recorded() {
    let mut w = World::empty("through_redone");
    let id = begin(&mut w, "a", FULL, true, "ci", &FINE);
    fail(&w, id);
    running(&w, id, "code");
    go(&w, id, "land", &How { head: "b2", ..FINE });
    running(&w, id, "land");
    assert_eq!(head(&w, id).as_deref(), Some("b2"));
    assert_eq!(w.reader.approved_heads(id).unwrap(), ["b2"]);
}

#[test]
fn pressing_at_the_plan_gate_passes_the_reviewed_plan_at_once() {
    let mut w = World::empty("through_at_plan");
    let id = begin(&mut w, "審過", FULL, false, "land", &FINE);
    w.approve(id);
    go(&w, id, "land", &FINE);
    at_gate(&w, id, "ok");
    press(&w, id);
    running(&w, id, "code");

    // 審完又重寫、沒再審：停著。
    let again = "id = \"again\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"plan\"]";
    let table = insert(FULL, "ok", again);
    let id = begin(&mut w, "重寫", &table, true, "land", &FINE);
    at_gate(&w, id, "ok");
}

#[test]
fn pressing_before_the_start_also_starts_it() {
    let mut w = World::empty("through_start");
    let id = w.open("a", "還沒開始", FULL, false);
    w.shelve(id, Shelf::ThisWeek);
    press(&w, id);
    running(&w, id, "workspace");
    let notes: Vec<Note> = (w.reader.history(id).unwrap().into_iter())
        .map(|h| h.note)
        .collect();
    assert!(notes.contains(&Note::StartPressed));
    assert!(notes.contains(&Note::Granted {
        what: "through".to_string(),
        on: true
    }));
}

/// 不收的每一種，資料檔不變。
#[test]
fn what_it_does_not_take() {
    let mut w = World::empty("through_refused");
    let cli = |w: &World, id| Actor::Cli {
        seen: now(w, id).row.version,
    };
    let refused = |w: &World, id, actor: Option<Actor>, what: &str| {
        let before = now(w, id).row.version;
        let had = w.reader.history(id).unwrap().len();
        let r = send(w, id, GrantWhat::Through, true, actor);
        assert!(
            matches!(
                r,
                Err(StoreError::Refused(Refusal::NotNow | Refusal::Finished))
            ),
            "{what}：{r:?}"
        );
        assert_eq!(
            (now(w, id).row.version, w.reader.history(id).unwrap().len()),
            (before, had)
        );
    };
    let id = w.open("a", "a", FULL, true);
    refused(&w, id, Some(cli(&w, id)), "指令");
    refused(&w, id, Some(Actor::Program), "程式");
    press(&w, id);
    refused(&w, id, None, "已經開著");

    let id = w.open("later", "以後", FULL, false);
    w.shelve(id, Shelf::Later);
    refused(&w, id, None, "不在本週");
    let reason = Words::new("不做了").unwrap();
    w.mv(id, Move::Drop { reason });
    refused(&w, id, None, "放棄了");

    let id = begin(&mut w, "gate", FULL, false, "land", &FINE);
    for _ in 0..3 {
        w.approve(id);
        go(&w, id, "land", &FINE);
    }
    at_gate(&w, id, "merge");
    refused(&w, id, None, "已經停在合併");

    let id = w.open("no-merge", "沒有合併", web_store::BACK, true);
    refused(&w, id, None, "表裡沒有合併");

    let id = w.open("child", "子工作", FULL, true);
    w.exec(
        "UPDATE jobs SET parent_job = 1, parent_step = 0, version = version + 1 WHERE id = ?1",
        [id],
    );
    refused(&w, id, None, "有上一層");
}
