//! 〔做到好〕（through）：按一次，示意圖、計畫、等你按〔開始寫程式〕、合併都由程式同一筆過；方向、小修的〔開始〕、
//! 超出範圍照停。合併另有十種照樣停（還在談、剛談定另外兩種在 `store_still_talking.rs`），就算〔檢查過了就自己合〕也勾著同一版：PR 不是最新那一版、沒重審、審完改了完成條件、
//! 舊步驟表、改到檢查設定、審的人說要先給使用者看、開工前說不用畫示意圖卻改到畫面、混進別人的提交、改到專案指定要本人按的檔、使用者在〔對話〕說的話還沒有 AI 讀到。
//! 其中沒重審、審完改了完成條件、說的話還沒有 AI 讀到這三種，開著〔做到好〕時先自動退回寫程式那格，同一版再回來、退滿 3 次、或還有別的原因才停。沒按的時候每一關都停。哪幾版算你同意過（`approved_heads`）也在這裡。
//! 〔停〕收回三種合併的同意、把正在跑的合併停在要你按〔合併〕；在合併那關退回去修也關掉它。只勾〔檢查過了就自己合〕的，
//! 退回去修、送回去修都把勾拿掉。
//!
//! 邊界：真的資料檔與寫入的執行緒，GitHub 那幾格的結果由測試交。按鈕還沒有（下一條做），這裡直接送寫入那層。
//! `look_first` 直接寫進 `lines`、`latest` 直接交；AI 真的交得出那句、等檢查真的比得出是不是最新，在 `github_flow.rs`、
//! `worker_criteria.rs`、`github_others.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::engine::program::github::needs_merge_press;
use foreman::store::facts::ReturnedBy;
use foreman::store::{
    Act, Actor, AutoBlocked, Check, GrantAct, GrantWhat, JobId, MarkAct, Move, NewJob, OnlyYou,
    Opening, OtherCommit, PrSaid, Readable, Shelf, StoreError, ThroughStop, Words, through_stop,
};
use foreman_core::criteria::{Check as Line, Judged, Report, Verdict};
use foreman_core::decide::{AutoFrom, AutoWhy, Effect, Event, Note, Refusal, Status, Why};
use foreman_core::table::{Body, CONCLUSION, Value as Fact};
use std::collections::BTreeMap;
use store_common::{readable, snapshot_of};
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

/// 收回改動那格多算有沒有改到畫面（現在的小修）；這條測試裡一律算有。
fn with_ui() -> String {
    let fact = "[facts.ui_changed]\ntype = \"bool\"\nset_by = \"collect\"\n\n";
    let t = FULL.replace(GUARDED, &format!("{GUARDED}{fact}"));
    let t = t.replace("\"guarded\", ", "\"guarded\", \"ui_changed\", ");
    assert_eq!(t.matches("ui_changed").count(), 2);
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
    /// 其中前幾個審過了。
    seen: usize,
    /// PR 那一版是控制程式自己最後做出來的。
    latest: bool,
    /// 使用者在〔對話〕說了一句，沒有 AI 讀到。
    said: bool,
    /// 改到專案指定要本人按〔合併〕的檔：本人按過、蓋得到這一版的是哪一版，空字串是沒按過。
    yours: Option<&'static str>,
}

const FINE: How = How {
    head: "a1",
    look: Some("不用"),
    guarded: "",
    outside: false,
    others: 0,
    seen: 0,
    latest: true,
    said: false,
    yours: None,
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
        seen: n < how.seen,
        files: Vec::new(),
        cut: false,
    };
    PrSaid {
        number: 7,
        url: "https://github.com/example/shop/pull/7".to_string(),
        head: how.head.to_string(),
        state: state.to_string(),
        updated_at: None,
        carried: false,
        others: Some((0..how.others).map(other).collect()),
        latest: how.latest,
        local_only: false,
        resolved: None,
        only_you: how.yours.map(|pressed| {
            Box::new(OnlyYou {
                files: vec!["hooks/gate.py".to_string()],
                total: 1,
                pressed: (!pressed.is_empty()).then(|| pressed.to_string()),
                watched: Vec::new(),
                watched_total: 0,
            })
        }),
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
                    by_checks: None,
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
                    "ui_changed" => Fact::Bool(true),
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

/// 停在合併那關時在網頁按〔合併〕，走進合併那格。
fn press_merge(w: &World, id: JobId) {
    let run = w.run(id);
    let seen = now(w, id).row.version;
    let check = Check::Pr {
        number: 7,
        head: w.reader.pr_row(id).unwrap().map(|p| p.head),
        approve: true,
    };
    w.h.apply(Act {
        check: Some(check),
        ..Act::new(id, Event::Approve { run }, Actor::Web { seen })
    })
    .unwrap();
    running(w, id, "land");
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

/// 程式自己退回的每一筆：（從哪格, 退到哪格, 原因, 從哪裡退）。
fn auto_returns(w: &World, id: JobId) -> Vec<(String, String, AutoWhy, AutoFrom)> {
    let table = now(w, id).table.unwrap();
    let name = |s: usize| table.steps[s].id.clone();
    (w.reader.history(id).unwrap().into_iter())
        .filter_map(|h| match h.note {
            Note::AutoReturned {
                step,
                to,
                why,
                from,
                ..
            } => Some((name(step), name(to), why, from)),
            _ => None,
        })
        .collect()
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
    // 之前取消過〔檢查過了就自己合〕也一樣：現在開著的是做到好。
    send(&w, id, GrantWhat::Merge, true, None).unwrap();
    send(&w, id, GrantWhat::Merge, false, None).unwrap();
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

/// 別人推的提交都收進來審過了，而且是最新那一版：照樣自己合。
#[test]
fn commits_from_others_that_were_reviewed_do_not_stop_the_merge() {
    let mut w = World::empty("through_seen");
    let how = How {
        others: 2,
        seen: 2,
        ..FINE
    };
    let id = begin(&mut w, "seen", FULL, true, "land", &how);
    running(&w, id, "land");
}

/// 每一種關卡各自過不過。
#[test]
fn only_the_mockup_and_start_coding_gates_pass_without_looking_further() {
    let mut w = World::empty("through_gates");
    let cases = [
        ("confirm_direction", false),
        ("confirm_start", false),
        ("first_take", false),
        ("conclusion", false),
        ("over_size", false),
        ("outside", false),
        ("", false),
        ("mockup", true),
        ("start", true),
    ];
    for (ask, passes) in cases {
        let line = match ask {
            "" => String::new(),
            // 這一關要緊接在交結論的那格後面。
            CONCLUSION => "ask = \"conclusion\"\nreject_to = \"a\"\n".to_string(),
            a => format!("ask = \"{a}\"\n"),
        };
        let table = format!(
            "format = 17\nname = \"g\"\ntitle = \"一關\"\n\n\
             [[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"handoff\"]\n\n\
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

/// 十種停下（另外兩種見檔頭），〔檢查過了就自己合〕沒勾、勾著同一版各跑一次。拿掉任何一種判斷，那一列會自己合。
/// 沒重審、審完改了完成條件、說的話沒人讀到三種，程式先自己退回一次（`auto_returns`），同一版再來才停。
#[test]
fn ten_reasons_with_your_words_last_still_stop_at_the_merge_even_with_the_other_tick() {
    let mut w = World::empty("through_stops");
    let extra = "id = \"touch\"\nkind = \"ai\"\nprompt = \"p/a.md\"\nkeeps_changes = true\n\n\
                 [[step]]\nid = \"collect-again\"\nkind = \"program\"\naction = \"collect-changes\"";
    // 標了 keeps_changes 的格子後面一定要接收回改動。
    let touched = insert(FULL, "ci", extra);
    let retold = "id = \"retell\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"pr\"]";
    let retold = insert(FULL, "ci", retold);
    let bad = |edit: fn(&mut How)| {
        let mut how = FINE;
        edit(&mut how);
        how
    };
    use ThroughStop::*;
    let cases: Vec<(&str, String, How, ThroughStop)> = vec![
        ("沒審程式", without(FULL, "review"), FINE, NotReviewed(None)),
        ("審完又改", touched, FINE, NotReviewed(None)),
        ("審完又交 PR", retold, FINE, NotReviewed(None)),
        ("審完改條件", FULL.into(), FINE, CriteriaChanged(None)),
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
        ("沒看過畫面", with_ui(), FINE, UiNotSeen),
        (
            "沒看過畫面、審的人也說要先看：先講要先看",
            with_ui(),
            bad(|h| h.look = Some("要：改到登入")),
            LookFirst("要：改到登入".into()),
        ),
        (
            "沒看過畫面、別人也推了：先講沒看過",
            with_ui(),
            bad(|h| h.others = 1),
            UiNotSeen,
        ),
        ("別人推的", FULL.into(), bad(|h| h.others = 1), Others),
        (
            "別人推的只審過一個",
            FULL.into(),
            bad(|h| (h.others, h.seen) = (2, 1)),
            Others,
        ),
        (
            "別人推的都審過、分支被倒回舊版",
            FULL.into(),
            bad(|h| (h.others, h.seen, h.latest) = (2, 2, false)),
            NotLatest,
        ),
        (
            "不是最新",
            FULL.into(),
            bad(|h| h.latest = false),
            NotLatest,
        ),
        (
            "不是最新、也要先看：先講不是最新",
            FULL.into(),
            bad(|h| (h.latest, h.look) = (false, Some("要：改到登入"))),
            NotLatest,
        ),
        (
            "別人推在舊版上面：講別人推的",
            FULL.into(),
            bad(|h| (h.latest, h.others) = (false, 1)),
            Others,
        ),
        (
            "改到要本人按的檔",
            FULL.into(),
            bad(|h| h.yours = Some("")),
            OnlyYou,
        ),
        (
            "改到要本人按的檔、別人也推了：先講別人推的",
            FULL.into(),
            bad(|h| (h.yours, h.others) = (Some(""), 1)),
            Others,
        ),
        (
            "改到要本人按的檔、說的話也沒人照做：先講指定的檔",
            FULL.into(),
            bad(|h| (h.yours, h.said) = (Some(""), true)),
            OnlyYou,
        ),
        (
            "說的話沒人照做",
            FULL.into(),
            bad(|h| h.said = true),
            WordsWaiting(None),
        ),
        (
            "要先看、說的話也沒人照做：先講要先看",
            FULL.into(),
            bad(|h| (h.look, h.said) = (Some("要：改到登入"), true)),
            LookFirst("要：改到登入".into()),
        ),
    ];
    for (name, table, how, want) in cases {
        for tick in [false, true] {
            let key: &'static str = Box::leak(format!("{name}-{tick}").into_boxed_str());
            let id = begin(&mut w, key, &table, true, "ci", &how);
            running(&w, id, "ci");
            if tick {
                send(&w, id, GrantWhat::Merge, true, None).unwrap();
            }
            if how.said {
                w.you_said(id, "謝謝");
            }
            if want == CriteriaChanged(None) {
                let event = Event::SetCriteria {
                    items: vec!["乙".to_string()],
                    why: "講清楚".to_string(),
                };
                let seen = now(&w, id).row.version;
                w.event(id, event, Actor::Web { seen });
            }
            pass(&w, id, &how);
            if let NotReviewed(_) | CriteriaChanged(_) | WordsWaiting(_) = want {
                // 這三種程式自己退回寫程式那格一次；同一版（說的話：同一句）再走到合併就停下，原因多「已經退回過一次」。
                // 改了條件的，重審照新條件判過就合。
                running(&w, id, "code");
                assert_eq!(auto_returns(&w, id).len(), 1, "{key}");
                go(&w, id, "ci", &how);
                pass(&w, id, &how);
                if want == CriteriaChanged(None) {
                    running(&w, id, "land");
                    continue;
                }
                at_gate(&w, id, "merge");
                let again = match want {
                    NotReviewed(_) => NotReviewed(Some(AutoBlocked::SameRound)),
                    _ => WordsWaiting(Some(AutoBlocked::SameRound)),
                };
                assert_eq!(stop(&w, id), Some(again), "{key}");
                assert_eq!(auto_returns(&w, id).len(), 1, "{key}");
                continue;
            }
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
    // 改到畫面、拍過改完的畫面還是停（不是示意圖）；畫過示意圖的自己合。
    for (kind, stops) in [("shots", true), ("mockup", false)] {
        let key: &'static str = Box::leak(format!("畫面-{kind}").into_boxed_str());
        let id = begin(&mut w, key, &with_ui(), true, "ci", &FINE);
        w.mockup(id, 1, ["phone.png", "desktop.png"]);
        w.exec(
            "UPDATE mockups SET kind = ?2 WHERE job_id = ?1",
            rusqlite::params![id, kind],
        );
        pass(&w, id, &FINE);
        assert_eq!(step(&w, id) == "merge", stops, "{kind}");
        assert_eq!(stop(&w, id), stops.then_some(UiNotSeen), "{kind}");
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

/// 〔檢查過了就自己合〕勾著、沒開做到好：改到要本人按的檔照樣停，本人按過而且蓋得到的才過。
#[test]
fn the_other_tick_alone_never_stands_in_for_your_press_on_your_files() {
    let mut w = World::empty("through_yours_tick");
    for (key, yours, passes) in [
        ("沒改到", None, true),
        ("改到", Some(""), false),
        ("按的不是現在算數的那一下", Some("z9"), false),
    ] {
        let how = How { yours, ..FINE };
        let id = begin(&mut w, key, FULL, false, "ci", &how);
        for _ in 0..3 {
            w.approve(id);
            go(&w, id, "ci", &how);
        }
        running(&w, id, "ci");
        send(&w, id, GrantWhat::Merge, true, None).unwrap();
        pass(&w, id, &how);
        assert_eq!(is_running(&w, id), passes, "{key}");
        assert_eq!(step(&w, id), if passes { "land" } else { "merge" }, "{key}");
    }
}

/// 本人按過〔合併〕、程式接著併主分支做出的那一版再走到這一關：不用再按。等檢查算完之後才按〔停〕的，那一下不算了，再開也停。
/// 存的內容讀不懂當成要停；存的只有其他把關檔、沒有指定的檔不停。
#[test]
fn your_press_counts_until_you_take_it_back_and_an_unreadable_record_stops() {
    let mut w = World::empty("through_yours");
    let first = How {
        yours: Some(""),
        ..FINE
    };
    let again = How {
        head: "b2",
        yours: Some("a1"),
        ..FINE
    };
    // 合併那格還在等時碰到衝突、退回實作，走到等檢查。
    let pressed = |w: &mut World, key: &'static str| {
        let id = begin(w, key, FULL, true, "land", &first);
        at_gate(w, id, "merge");
        assert_eq!(stop(w, id), Some(ThroughStop::OnlyYou));
        press_merge(w, id);
        let conflict = Event::Conflicted {
            run: w.run(id),
            reason: "跟主分支衝突".to_string(),
        };
        w.event(id, conflict, Actor::Program);
        go(w, id, "ci", &again);
        running(w, id, "ci");
        id
    };
    let id = pressed(&mut w, "按過");
    pass(&w, id, &again);
    running(&w, id, "land");

    // 按的就是 PR 現在這一版、存的是按之前算的：再走到這一關（退回合併那關再往下）也算數。
    let id = begin(&mut w, "按過這一版", FULL, true, "land", &first);
    press_merge(&w, id);
    assert_eq!(stop(&w, id), None);

    let id = pressed(&mut w, "按過又停");
    send(&w, id, GrantWhat::Through, false, None).unwrap();
    press(&w, id);
    pass(&w, id, &again);
    at_gate(&w, id, "merge");
    assert_eq!(stop(&w, id), Some(ThroughStop::OnlyYou));

    let id = begin(&mut w, "讀不懂", FULL, false, "ci", &FINE);
    for _ in 0..3 {
        w.approve(id);
        go(&w, id, "ci", &FINE);
    }
    pass(&w, id, &FINE);
    at_gate(&w, id, "merge");
    w.exec("UPDATE prs SET only_you = '[1]' WHERE job_id = ?1", [id]);
    send(&w, id, GrantWhat::Merge, true, None).unwrap();
    at_gate(&w, id, "merge");
    assert_eq!(stop(&w, id), Some(ThroughStop::OnlyYou));
    // 同一件清掉那一欄就會過：擋的只有這一條。
    w.exec("UPDATE prs SET only_you = NULL WHERE job_id = ?1", [id]);
    send(&w, id, GrantWhat::Merge, false, None).unwrap();
    send(&w, id, GrantWhat::Merge, true, None).unwrap();
    running(&w, id, "land");

    // 存的只有其他把關檔（檢查腳本、`.github/`）、沒有指定的檔：只勾〔檢查過了就自己合〕也不停，那幾個檔只給合併後列出來。
    let id = begin(&mut w, "只動到把關檔", FULL, false, "ci", &FINE);
    for _ in 0..3 {
        w.approve(id);
        go(&w, id, "ci", &FINE);
    }
    pass(&w, id, &FINE);
    at_gate(&w, id, "merge");
    let watched =
        r#"{"files":[],"total":0,"watched":[".github/workflows/ci.yml"],"watched_total":1}"#;
    w.exec(
        &format!("UPDATE prs SET only_you = '{watched}' WHERE job_id = ?1"),
        [id],
    );
    send(&w, id, GrantWhat::Merge, true, None).unwrap();
    running(&w, id, "land");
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

    // 換到新版、那格改了名字：之前說過要看的照樣算（換版把對不到的格子編到 10000 以後）。
    let id = w.ids["改口"];
    let moved = "UPDATE runs SET step = step + ?2 WHERE job_id = ?1 AND run IN \
                 (SELECT run FROM lines WHERE job_id = ?1 AND value LIKE '%要%')";
    w.exec(moved, [id, 10_000]);
    assert!(matches!(stop(&w, id), Some(ThroughStop::LookFirst(_))));
    w.exec(moved, [id, -10_000]);
    // 改了名的格子本來就不答這句（審計畫）：不影響。
    let other = begin(&mut w, "改名的審計畫", FULL, true, "ci", &FINE);
    let sql = "UPDATE runs SET step = step + 10000 WHERE job_id = ?1 AND step = 7";
    w.exec(sql, [other]);
    pass(&w, other, &FINE);
    running(&w, other, "land");
    w.at(100);
    press_merge(&w, id);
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

/// 哪幾版算你同意過，PR 現在是 `now`。每列：做到好開著沒、它過的是哪一版、按過〔合併〕的、勾著〔檢查過了就自己合〕的、
/// 程式併主分支做出的 → 算同意過的。程式自己過的、自己併的舊版沒有人看過，換了新版就不算。
#[test]
fn only_the_version_you_agreed_to_counts() {
    let mut w = World::empty("through_agreed");
    let id = begin(&mut w, "a", FULL, true, "land", &FINE);
    type Row<'a> = (
        &'a str,
        Option<Option<&'a str>>,
        [Option<&'a str>; 3],
        &'a [&'a str],
    );
    let (now, old) = (Some("now"), Some("old"));
    let cases: [Row; 12] = [
        ("自己過關", Some(now), [None, None, None], &["now"]),
        (
            "換了新版，只剩你按的",
            Some(old),
            [now, None, None],
            &["now"],
        ),
        ("換了新版，沒人按過", Some(old), [None, None, None], &[]),
        ("你退回過的那版不列", Some(now), [old, None, None], &["now"]),
        (
            "沒過關，按過的照列",
            Some(None),
            [old, None, None],
            &["old"],
        ),
        ("開著，替舊版勾的不算", Some(None), [None, old, None], &[]),
        (
            "開著，替這版勾的算",
            Some(None),
            [None, now, None],
            &["now"],
        ),
        ("沒開，替舊版勾的照列", None, [None, old, None], &["old"]),
        ("併出來的就是這版", None, [old, None, now], &["old", "now"]),
        ("併出來的過期了", None, [now, None, old], &["now"]),
        ("開著，併出來的過期了", Some(old), [None, None, old], &[]),
        (
            "開著，併出來的就是這版",
            Some(old),
            [None, None, now],
            &["now"],
        ),
    ];
    for (name, through, [pressed, ticked, carried], want) in cases {
        let grant = |what: &str, head: Option<Option<&str>>| {
            let (given, head) = (head.is_some(), head.flatten());
            let sql = "INSERT INTO grants (job_id, what, given, head, actor, at) VALUES (?1, ?2, ?3, ?4, 'web', 1)";
            w.sql.execute(sql, (id, what, given, head)).unwrap();
        };
        w.exec("DELETE FROM grants WHERE job_id = ?1", [id]);
        grant("through", through);
        grant("merge", ticked.map(Some));
        let sql = "UPDATE prs SET head = 'now', approved_head = ?2, approved_at = ?3, carried_head = ?4 WHERE job_id = ?1";
        let at = pressed.map(|_| 1);
        w.sql.execute(sql, (id, pressed, at, carried)).unwrap();
        assert_eq!(w.reader.approved_heads(id).unwrap(), want, "{name}");
    }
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
        on: true,
        label: None,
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
    refused(&w, id, None, "上一層不是統籌工作");
}

/// 只有一格開著的子工作格（`tables/lead.toml` 的樣子）。
const LEAD: &str = r#"format = 12
name = "lead-demo"
title = "統籌"

[[step]]
id = "run"
kind = "children"
open = true
"#;

/// 統籌工作與開在它底下的一件（走 `FULL`，已經開始）。
fn under_a_lead(w: &mut World) -> (JobId, JobId) {
    let lead = w.open("lead", "把首頁的提醒補齊", LEAD, true);
    let kid = NewJob {
        snapshot: store_common::snapshot_of(FULL, "做一件事"),
        given: BTreeMap::new(),
        opening: Opening::StartNow,
        ..store_common::new_job("出錯時首頁看得到")
    };
    (lead, w.h.open_job_under(kid, Some(lead)).unwrap())
}

/// 統籌工作底下的跟一般工作一樣：按一次走到合併，方向照停；〔停〕收得回。
#[test]
fn a_job_under_a_lead_goes_through_like_any_other() {
    let mut w = World::empty("through_under");
    let (lead, id) = under_a_lead(&mut w);
    press(&w, id);
    go(&w, id, "land", &FINE);
    at_gate(&w, id, "dir");
    w.approve(id);
    go(&w, id, "land", &FINE);
    running(&w, id, "land");
    let all = ["look", "ok", "go", "merge"].map(|g| (g, "through"));
    assert_eq!(passed(&w, id), pairs(&all));
    halt(&w, id).unwrap();
    assert!(!is_running(&w, id) && step(&w, id) == "land");
    assert!(w.reader.approved_heads(id).unwrap().is_empty());
    assert!(matches!(
        now(&w, lead).row.job.status,
        Status::WaitingChildren { open: true, .. }
    ));
}

/// 底下的一樣停在審的人說要先給你看；同一件、只差上一層那格是照清單開的，就不收；開著的收得回。
#[test]
fn under_a_lead_the_stops_and_the_list_kind_stay_as_they_were() {
    let mut w = World::empty("through_under_stops");
    let (lead, id) = under_a_lead(&mut w);
    let list = "UPDATE jobs SET state = json_remove(state, '$.status.open'), version = version + 1 WHERE id = ?1";
    let open = "UPDATE jobs SET state = json_set(state, '$.status.open', json('true')), version = version + 1 WHERE id = ?1";
    w.exec(list, [lead]);
    let r = send(&w, id, GrantWhat::Through, true, None);
    assert!(
        matches!(r, Err(StoreError::Refused(Refusal::NotNow))),
        "{r:?}"
    );
    w.exec(open, [lead]);
    for actor in [
        Actor::Cli {
            seen: now(&w, id).row.version,
        },
        Actor::Program,
    ] {
        assert!(send(&w, id, GrantWhat::Through, true, Some(actor)).is_err());
    }
    press(&w, id);
    let how = How {
        look: Some("看一下：換成兩行"),
        ..FINE
    };
    go(&w, id, "land", &how);
    w.approve(id);
    go(&w, id, "land", &how);
    at_gate(&w, id, "merge");
}

/// 按〔停〕。
fn halt(w: &World, id: JobId) -> Result<(), StoreError> {
    send(w, id, GrantWhat::Through, false, None)
}

fn given(w: &World, id: JobId, what: &str) -> Option<bool> {
    let sql = "SELECT max(given) FROM grants WHERE job_id = ?1 AND what = ?2";
    w.sql.query_row(sql, (id, what), |r| r.get(0)).unwrap()
}

/// 叫系統收掉哪幾次執行。
fn told_to_stop(w: &World, id: JobId) -> Vec<u64> {
    (w.reader.open_effects().unwrap().into_iter())
        .filter_map(|e| match e.effect {
            Ok(Effect::Stop { run, .. }) if e.job == id => Some(run),
            _ => None,
        })
        .collect()
}

fn stopped_note() -> Note {
    Note::Granted {
        what: "through".to_string(),
        on: false,
        label: None,
    }
}

/// 三種同意都在、合併那格正在跑時按〔停〕：停在那格等你按〔合併〕、叫系統收掉那次執行，三種都收回；按了又接著合。
#[test]
fn stop_takes_back_every_agreement_to_merge_and_halts_the_running_merge() {
    let mut w = World::empty("through_stop_land");
    let look = How {
        look: Some("要：改到登入"),
        ..FINE
    };
    let id = w.open("a", "停", FULL, true);
    send(&w, id, GrantWhat::Plan, true, None).unwrap();
    press(&w, id);
    go(&w, id, "land", &look);
    w.approve(id);
    go(&w, id, "ci", &look);
    send(&w, id, GrantWhat::Merge, true, None).unwrap();
    pass(&w, id, &look);
    at_gate(&w, id, "merge");
    press_merge(&w, id);
    let carried = "UPDATE prs SET carried_head = 'c3', head = 'c3' WHERE job_id = ?1";
    w.exec(carried, [id]);
    assert_eq!(w.reader.approved_heads(id).unwrap(), ["a1", "c3"]);
    w.exec("UPDATE prs SET head = 'a1' WHERE job_id = ?1", [id]);
    let merging = w.run(id);

    w.at(90);
    halt(&w, id).unwrap();
    let r = now(&w, id);
    assert_eq!(step(&w, id), "land");
    let state = w.reader.pr_row(id).unwrap().map(|p| p.state);
    assert!(
        needs_merge_press(&r.row.job.status, r.table.as_ref(), state.as_deref()),
        "要給〔合併〕：{:?}",
        r.row.job.status
    );
    assert_eq!(told_to_stop(&w, id), [merging]);
    assert!(
        w.reader
            .history(id)
            .unwrap()
            .iter()
            .any(|h| h.note == stopped_note())
    );
    let ticks = ["through", "merge", "plan"].map(|what| given(&w, id, what));
    assert_eq!(ticks, [Some(false), Some(false), Some(true)]);
    assert!(w.reader.approved_heads(id).unwrap().is_empty());
    assert!(!w.reader.carried_allowed(id).unwrap());
    // 按過〔合併〕的時間也清掉：之後再按〔做到好〕，審的人每一輪說過什麼從頭算。
    let sql = "SELECT approved_at FROM prs WHERE job_id = ?1";
    let pressed: Option<i64> = w.sql.query_row(sql, [id], |r| r.get(0)).unwrap();
    assert_eq!(pressed, None);

    // 按〔合併〕（送的是重跑那格）：之後主分支往前走、程式自己併的那一版又算你同意的。
    w.at(80);
    let seen = now(&w, id).row.version;
    let check = Check::Pr {
        number: 7,
        head: Some("a1".to_string()),
        approve: true,
    };
    let event = Event::Retry { run: w.run(id) };
    w.h.apply(Act {
        check: Some(check),
        ..Act::new(id, event, Actor::Web { seen })
    })
    .unwrap();
    running(&w, id, "land");
    assert_eq!(w.reader.approved_heads(id).unwrap(), ["a1"]);
    assert!(w.reader.carried_allowed(id).unwrap());
}

/// 自己過了合併那關、還在合的時候改完成條件：停下、同一筆退回等檢查（開著〔做到好〕，不停在「看過再按」），綠了再退回寫程式那格，
/// 重審過就合；勾著〔檢查過了就自己合〕也一樣。你自己按過〔合併〕的照合。
#[test]
fn changing_the_criteria_while_it_merges_by_itself_stops_it() {
    let mut w = World::empty("through_criteria");
    let change = |w: &World, id| {
        let event = Event::SetCriteria {
            items: vec!["乙".to_string()],
            why: "講清楚".to_string(),
        };
        let seen = now(w, id).row.version;
        w.event(id, event, Actor::Web { seen });
    };
    let id = begin(&mut w, "自己過的", FULL, true, "ci", &FINE);
    send(&w, id, GrantWhat::Merge, true, None).unwrap();
    pass(&w, id, &FINE);
    let merging = w.run(id);
    w.exec("UPDATE prs SET carried_head = 'c3' WHERE job_id = ?1", [id]);
    change(&w, id);
    // 開著〔做到好〕：不停在「看過再按」，同一筆退回等檢查（合併可能已經在 GitHub 上合掉，等檢查那格先看）。
    running(&w, id, "ci");
    let back = ("land".to_string(), "ci".to_string());
    let running_back = (back.0, back.1, AutoWhy::CriteriaChanged, AutoFrom::Running);
    assert_eq!(auto_returns(&w, id), std::slice::from_ref(&running_back));
    assert_eq!(told_to_stop(&w, id), [merging]);
    assert!(w.reader.approved_heads(id).unwrap().is_empty());
    assert_eq!(given(&w, id, "through"), Some(true));
    // 綠了回到合併關卡：審的人看的是舊條件，再退回寫程式那格；退到等檢查那一筆不算「同一版退過」。重審照新條件判過就合。
    pass(&w, id, &FINE);
    running(&w, id, "code");
    let gate_back = (
        "merge".to_string(),
        "code".to_string(),
        AutoWhy::CriteriaChanged,
        AutoFrom::Gate,
    );
    assert_eq!(auto_returns(&w, id), [running_back, gate_back]);
    go(&w, id, "land", &FINE);
    running(&w, id, "land");

    // 其實已經合掉了：等檢查看到已合照過，到合併關卡因為 PR 不是可合而停下，由你按〔合併〕收尾。
    let id = begin(&mut w, "其實合掉了", FULL, true, "ci", &FINE);
    pass(&w, id, &FINE);
    change(&w, id);
    running(&w, id, "ci");
    let run = w.run(id);
    let event = Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    };
    w.h.apply(Act {
        pr: Some(pr(&FINE, "merged")),
        ..Act::new(id, event, Actor::Program)
    })
    .unwrap();
    at_gate(&w, id, "merge");
    assert_eq!(auto_returns(&w, id).len(), 1);

    // 沒開〔做到好〕、只勾〔檢查過了就自己合〕的：不自己退回，跟以前一樣。
    let id = begin(&mut w, "勾著沒開", FULL, false, "ci", &FINE);
    for _ in 0..3 {
        if step(&w, id) == "ci" {
            break;
        }
        w.approve(id);
        go(&w, id, "ci", &FINE);
    }
    send(&w, id, GrantWhat::Merge, true, None).unwrap();
    pass(&w, id, &FINE);
    running(&w, id, "land");
    change(&w, id);
    running(&w, id, "land");
    assert!(auto_returns(&w, id).is_empty());

    // 同一版先自己過、檢查紅了重做卻沒改到程式、審的人說要先看，最後是你按的：照合。
    let id = begin(&mut w, "你按的", FULL, true, "land", &FINE);
    fail(&w, id);
    fail(&w, id);
    go(&w, id, "land", &How { look: None, ..FINE });
    press_merge(&w, id);
    change(&w, id);
    running(&w, id, "land");
    assert_eq!(w.reader.approved_heads(id).unwrap(), ["a1"]);

    // 已經合掉的不收回、不叫停。
    let id = begin(&mut w, "合掉了", FULL, true, "land", &FINE);
    w.exec("UPDATE prs SET state = 'merged' WHERE job_id = ?1", [id]);
    change(&w, id);
    running(&w, id, "land");
}

/// 停在哪、放在哪都收；沒在跑合併那格的，工作照做、不叫停，之後每一關照舊問。
#[test]
fn stop_is_taken_anywhere_until_the_pr_is_merged() {
    let mut w = World::empty("through_stop_any");
    for (key, at) in [("寫程式時", "code"), ("等檢查時", "ci")] {
        let id = begin(&mut w, key, FULL, true, at, &FINE);
        let before = w.run(id);
        halt(&w, id).unwrap();
        running(&w, id, at);
        assert_eq!(w.run(id), before);
        assert!(told_to_stop(&w, id).is_empty());
        go(&w, id, "land", &FINE);
        at_gate(&w, id, "merge");
    }

    let id = begin(
        &mut w,
        "停在合併",
        FULL,
        true,
        "land",
        &How { others: 1, ..FINE },
    );
    at_gate(&w, id, "merge");
    halt(&w, id).unwrap();
    at_gate(&w, id, "merge");

    let id = begin(&mut w, "放在暫停", FULL, true, "code", &FINE);
    w.shelve(id, Shelf::Paused);
    halt(&w, id).unwrap();

    let refused = |w: &World, id, actor, what: &str| {
        let before = now(w, id).row.version;
        let r = send(w, id, GrantWhat::Through, false, actor);
        assert!(
            matches!(r, Err(StoreError::Refused(Refusal::NotNow))),
            "{what}：{r:?}"
        );
        assert_eq!(now(w, id).row.version, before, "{what}");
    };
    refused(&w, id, None, "已經停了");
    let id = begin(&mut w, "合掉了", FULL, true, "land", &FINE);
    let seen = now(&w, id).row.version;
    refused(&w, id, Some(Actor::Cli { seen }), "指令");
    w.exec("UPDATE prs SET state = 'merged' WHERE job_id = ?1", [id]);
    refused(&w, id, None, "已經合掉");
    assert_eq!(w.reader.approved_heads(id).unwrap(), ["a1"]);
}

/// 在合併那關退回去修：做到好關掉，改完、審過仍停在合併。退回方向、合併那格出錯送回去修：不關。
#[test]
fn sending_back_at_the_merge_gate_turns_it_off() {
    let mut w = World::empty("through_sent_back");
    let you = |w: &World, id| Actor::Web {
        seen: now(w, id).row.version,
    };
    let reject = |w: &World, id| {
        let event = Event::Reject {
            run: w.run(id),
            note: "不要這樣".to_string(),
        };
        w.event(id, event, you(w, id));
    };
    let id = begin(
        &mut w,
        "合併",
        FULL,
        true,
        "land",
        &How { others: 1, ..FINE },
    );
    at_gate(&w, id, "merge");
    reject(&w, id);
    running(&w, id, "code");
    assert_eq!(given(&w, id, "through"), Some(false));
    assert!(
        w.reader
            .history(id)
            .unwrap()
            .iter()
            .any(|h| h.note == stopped_note())
    );
    go(&w, id, "land", &How { head: "b2", ..FINE });
    at_gate(&w, id, "merge");

    // 已經關著：再退一次不多記一筆。
    reject(&w, id);
    let notes = w.reader.history(id).unwrap();
    assert_eq!(notes.iter().filter(|h| h.note == stopped_note()).count(), 1);

    // 先勾過〔檢查過了就自己合〕、AI 這次沒改到程式（PR 還是同一版）：一樣停下。
    let look = How { look: None, ..FINE };
    let id = begin(&mut w, "勾著", FULL, true, "ci", &look);
    send(&w, id, GrantWhat::Merge, true, None).unwrap();
    pass(&w, id, &look);
    w.exec("UPDATE prs SET carried_head = 'a1' WHERE job_id = ?1", [id]);
    reject(&w, id);
    assert!(w.reader.approved_heads(id).unwrap().is_empty());
    go(&w, id, "land", &FINE);
    at_gate(&w, id, "merge");

    let id = w.open("方向", "方向", FULL, true);
    press(&w, id);
    go(&w, id, "land", &FINE);
    at_gate(&w, id, "dir");
    reject(&w, id);
    running(&w, id, "say");
    assert_eq!(given(&w, id, "through"), Some(true));

    let id = begin(&mut w, "出錯", FULL, true, "land", &FINE);
    let reason = "GitHub 連不上".to_string();
    let run = w.run(id);
    w.event(id, Event::Broken { run, reason }, Actor::Program);
    let note = "再看一次".to_string();
    let event = Event::SendBack {
        run: w.run(id),
        note,
    };
    w.event(id, event, you(&w, id));
    assert_eq!(given(&w, id, "through"), Some(true));
}

/// 只勾〔檢查過了就自己合〕、沒開做到好：在合併那關退回、在哪一格〔送回去修〕都把勾拿掉。
/// AI 一行沒改、檢查又過（PR 還是勾的那一版）也停在合併等他再按一次。
#[test]
fn sending_back_takes_the_merge_tick_away_even_when_nothing_changed() {
    let mut w = World::empty("tick_sent_back");
    // 沒開做到好：路上的關卡一關一關按過，走到停在合併那關或在跑 `until`。
    let start = |w: &mut World, key, until: &str| {
        let id = begin(w, key, FULL, false, until, &FINE);
        while !matches!(step(w, id).as_str(), "merge" | "land") && step(w, id) != until {
            w.approve(id);
            go(w, id, until, &FINE);
        }
        id
    };
    let web = |w: &World, id| Actor::Web {
        seen: now(w, id).row.version,
    };
    let off = Note::Granted {
        what: "merge".to_string(),
        on: false,
        label: None,
    };
    let taken = |w: &World, id| {
        assert_eq!(given(w, id, "merge"), Some(false));
        let notes = w.reader.history(id).unwrap();
        assert_eq!(notes.iter().filter(|h| h.note == off).count(), 1);
        go(w, id, "land", &FINE);
        at_gate(w, id, "merge");
    };
    let note = || "不要這樣".to_string();
    let tick = |w: &World, id: JobId| {
        w.exec(
            "INSERT OR REPLACE INTO grants (job_id, what, given, head, actor, at) VALUES (?1, 'merge', 1, 'a1', 'web', 1)",
            [id],
        );
    };

    // 合併那關退回：停在那關時才勾會直接過，所以直接寫進資料檔。
    let id = start(&mut w, "合併那關", "merge");
    at_gate(&w, id, "merge");
    tick(&w, id);
    w.exec("UPDATE prs SET carried_head = 'a1' WHERE job_id = ?1", [id]);
    let run = w.run(id);
    w.event(id, Event::Reject { run, note: note() }, web(&w, id));
    assert!(w.reader.approved_heads(id).unwrap().is_empty());
    taken(&w, id);

    // 合併那格、等檢查那格出錯，按〔送回去修〕。
    for (key, stuck) in [("合併那格", "land"), ("等檢查", "ci")] {
        let id = start(&mut w, key, "ci");
        send(&w, id, GrantWhat::Merge, true, None).unwrap();
        if stuck == "land" {
            pass(&w, id, &FINE);
        }
        running(&w, id, stuck);
        let run = w.run(id);
        let reason = "GitHub 連不上".to_string();
        w.event(id, Event::Broken { run, reason }, Actor::Program);
        assert_eq!(given(&w, id, "merge"), Some(true), "停下不算他說要修");
        let run = w.run(id);
        w.event(id, Event::SendBack { run, note: note() }, web(&w, id));
        taken(&w, id);
    }

    // 別種關卡的退回不關：他說的不是這份程式。
    let id = w.open("方向", "方向", FULL, true);
    go(&w, id, "land", &FINE);
    at_gate(&w, id, "dir");
    tick(&w, id);
    let run = w.run(id);
    w.event(id, Event::Reject { run, note: note() }, web(&w, id));
    assert_eq!(given(&w, id, "merge"), Some(true));
}

/// 做到好開著、合併那格出錯停下，按〔送回去修〕：會不會自己合看的是重跑之後的樣子，不是按下去當時的。
/// 所以卡上只要開著做到好就提醒「可能自己合」（`web/js/views.js` 的 `sendBackFromMerge`），不能照當時的原因說會停。
#[test]
fn sending_back_from_the_merge_step_goes_by_what_the_rerun_finds() {
    let mut w = World::empty("through_after_checks");
    let guarded = How {
        guarded: "ci.yml",
        ..FINE
    };
    let others = How { others: 1, ..FINE };
    let rolled_back = How {
        latest: false,
        ..FINE
    };
    // （退回前、退回後那次檢查交的, 自己合了）。
    for (key, before, after, merges) in [
        ("順利", &FINE, &FINE, true),
        ("檢查設定", &guarded, &guarded, false),
        ("別人的提交還在", &others, &others, false),
        ("別人的提交拿掉了", &others, &FINE, true),
        ("這次補上最新", &rolled_back, &FINE, true),
        ("還是舊版", &rolled_back, &rolled_back, false),
    ] {
        let id = begin(&mut w, key, FULL, true, "land", before);
        if !is_running(&w, id) {
            press_merge(&w, id);
        }
        let (run, reason) = (w.run(id), "GitHub 連不上".to_string());
        w.event(id, Event::Broken { run, reason }, Actor::Program);
        let home = foreman::web::data::home(&w.reader, store_common::NOW).unwrap();
        let jobs = home["jobs"].as_array().unwrap();
        let job = jobs.iter().find(|j| j["id"] == id).unwrap();
        // 畫面靠這一欄不是空的提醒。
        assert!(job["through"].is_object(), "{key}：{job}");
        let (run, note) = (w.run(id), "再看一次".to_string());
        let seen = now(&w, id).row.version;
        w.event(id, Event::SendBack { run, note }, Actor::Web { seen });
        go(&w, id, "land", after);
        assert_eq!(is_running(&w, id), merges, "{key}");
    }
}

/// 沒開做到好、PR 被倒回舊版：面板說得出沒確認過是最新那一版，卡上才不會寫「之後 AI 沒有再改」。
#[test]
fn the_panel_tells_when_the_pr_is_not_the_latest_version() {
    let mut w = World::empty("facts_latest");
    for latest in [true, false] {
        let how = How { latest, ..FINE };
        let key = if latest { "最新" } else { "舊版" };
        let id = begin(&mut w, key, FULL, false, "land", &how);
        while step(&w, id) != "merge" {
            w.approve(id);
            go(&w, id, "land", &how);
        }
        let ask = foreman::web::source::Ask::Job(id);
        let got = foreman::web::data::panel(&w.reader, ask, store_common::NOW);
        let panel = got.unwrap_or_else(|_| panic!("面板讀不出來"));
        assert_eq!(panel["panel"]["facts"]["review"]["latest"], latest, "{key}");
    }
}

/// 每一格共用的題目裡問了「有沒有把檢查或權限放鬆」（`said::LOOSENED`）：只有審程式那格會拿它來認新題目。
const LOOSENED_PROMPT: &str = "做一件事。合併前寫有沒有把檢查或權限放鬆";

/// 跟 `begin` 一樣，題目換成 `prompt`。
fn begin_asking(
    w: &mut World,
    key: &'static str,
    prompt: &str,
    on: bool,
    until: &str,
    how: &How,
) -> JobId {
    let id = w.open_with(key, "做到好", FULL, true, |job| {
        job.snapshot = snapshot_of(FULL, prompt);
    });
    if on {
        press(w, id);
    }
    go(w, id, "land", how);
    at_gate(w, id, "dir");
    w.approve(id);
    go(w, id, until, how);
    id
}

/// 走到等檢查、（要的話）在〔對話〕說一句，交「過」：停在合併或走進合併那格。
fn to_merge(w: &mut World, key: &'static str, prompt: &str, how: &How) -> JobId {
    let id = begin_asking(w, key, prompt, true, "ci", how);
    if how.said {
        w.you_said(id, "謝謝");
    }
    pass(w, id, how);
    id
}

/// 換到題目是 `prompt` 的步驟表：凍結內容換掉、記一筆換版（跟真的換版一樣，不重跑已經過的格子）。
fn switch_to(w: &mut World, id: JobId, prompt: &str) {
    let key: &'static str = Box::leak(format!("新表-{id}").into_boxed_str());
    let donor = w.open_with(key, "新表", FULL, false, |job| {
        job.snapshot = snapshot_of(FULL, prompt);
    });
    w.exec(
        "UPDATE jobs SET fingerprint = (SELECT fingerprint FROM jobs WHERE id = ?2), version = version + 1 WHERE id = ?1",
        [id, donor],
    );
    w.exec(
        "INSERT INTO history (job_id, seq, at, version, actor, note) \
         SELECT ?1, max(seq) + 1, max(at), max(version), 'program', '{\"kind\":\"table_switched\"}' FROM history WHERE job_id = ?1",
        [id],
    );
}

/// 用問「有沒有放鬆」的題目審過、開著〔做到好〕：改到指定的檔或檢查腳本都自己合，審的人說放鬆了、多做了、或答的不是題目教的樣子才停。
/// 舊題目同樣的情況照停；「不用：動到…」在舊題目算要先看。拿掉 `by_lists`、或把收尾巴放到舊題目，對應那幾列會紅。
#[test]
fn with_the_new_review_only_loosening_stops_not_the_files_it_touches() {
    let mut w = World::empty("through_loosened");
    let how = |look: &'static str, guarded: &'static str, yours: Option<&'static str>| How {
        look: Some(look),
        guarded,
        yours,
        ..FINE
    };
    let touches = "不用：動到合併判斷，沒有放鬆";
    use ThroughStop::*;
    let cases: Vec<(&str, &str, How, Option<ThroughStop>)> = vec![
        (
            "新：改到檢查腳本",
            LOOSENED_PROMPT,
            how("不用", "scripts/checks.sh", None),
            None,
        ),
        (
            "新：改到指定的檔",
            LOOSENED_PROMPT,
            how("不用", "", Some("")),
            None,
        ),
        (
            "新：兩樣都改、答動到",
            LOOSENED_PROMPT,
            how(touches, ".github/workflows/ci.yml", Some("")),
            None,
        ),
        (
            "新：放鬆了",
            LOOSENED_PROMPT,
            how(
                "放鬆了：以前重畫超過 400 毫秒就擋下，合進去之後只印出時間",
                "",
                None,
            ),
            Some(LookFirst(
                "放鬆了：以前重畫超過 400 毫秒就擋下，合進去之後只印出時間".into(),
            )),
        ),
        (
            "新：多做了",
            LOOSENED_PROMPT,
            how("多做了：加了一顆匯出按鈕", "", None),
            Some(LookFirst("多做了：加了一顆匯出按鈕".into())),
        ),
        (
            "新：嘴上不用、後面寫放鬆了，卡上拿掉不用兩個字",
            LOOSENED_PROMPT,
            how("不用：放鬆了：逾時改算過", "", None),
            Some(LookFirst("放鬆了：逾時改算過".into())),
        ),
        (
            "新：不用，但…",
            LOOSENED_PROMPT,
            how("不用，但動到合併判斷", "", None),
            Some(LookFirst("不用，但動到合併判斷".into())),
        ),
        ("舊：都沒改到", "做一件事", how("不用", "", None), None),
        (
            "舊：改到檢查腳本",
            "做一件事",
            how("不用", "scripts/checks.sh", None),
            Some(Guarded("scripts/checks.sh".into())),
        ),
        (
            "舊：改到指定的檔",
            "做一件事",
            how("不用", "", Some("")),
            Some(OnlyYou),
        ),
        (
            "舊：答動到",
            "做一件事",
            how(touches, "", None),
            Some(LookFirst("動到合併判斷，沒有放鬆".into())),
        ),
        // 另外三種照舊停：話還在談、沒畫過示意圖（`with_ui` 的表，這裡用不到）、不是最新、別人推的。
        // 說的話沒人照做改成程式自己退回，見 `three_reasons_return_by_themselves_without_counting_as_yours`。
        (
            "新：不是最新",
            LOOSENED_PROMPT,
            How {
                latest: false,
                ..how("不用", "", Some(""))
            },
            Some(NotLatest),
        ),
        (
            "新：別人推的",
            LOOSENED_PROMPT,
            How {
                others: 1,
                ..how("不用", "", Some(""))
            },
            Some(Others),
        ),
    ];
    for (key, prompt, how, want) in cases {
        let id = to_merge(&mut w, key, prompt, &how);
        assert_eq!(stop(&w, id), want, "{key}");
        if want.is_none() {
            running(&w, id, "land");
            assert_eq!(head(&w, id).as_deref(), Some("a1"), "{key}");
            // 合併那格的派工單帶的那一版：只有新題目審過的才有，舊題目的過了關、之後才登記清單，合併那格照停。
            let carried = (prompt == LOOSENED_PROMPT).then(|| "a1".to_string());
            assert_eq!(w.reader.through_head(id).unwrap(), carried, "{key}");
        } else {
            at_gate(&w, id, "merge");
        }
    }

    // 沒開〔做到好〕、只勾〔檢查過了就自己合〕：新題目也照舊，改到指定的檔停；審的人答什麼本來就不看，答動到、放鬆了都照過。
    for (key, how, stops) in [
        (
            "新：只勾另一個、改到指定的檔",
            how("不用", "", Some("")),
            true,
        ),
        ("新：只勾另一個、答動到", how(touches, "", None), false),
        (
            "新：只勾另一個、答放鬆了",
            how("放鬆了：逾時改算過", "", None),
            false,
        ),
    ] {
        let id = begin_asking(&mut w, key, LOOSENED_PROMPT, false, "ci", &how);
        for _ in 0..3 {
            w.approve(id);
            go(&w, id, "ci", &how);
        }
        send(&w, id, GrantWhat::Merge, true, None).unwrap();
        pass(&w, id, &how);
        assert_eq!(step(&w, id), if stops { "merge" } else { "land" }, "{key}");
    }
    // 按〔停〕之後，同一件不再照〔做到好〕過。
    let id = to_merge(
        &mut w,
        "新：按停",
        LOOSENED_PROMPT,
        &how("不用", "", Some("")),
    );
    running(&w, id, "land");
    halt(&w, id).unwrap();
    assert_eq!(head(&w, id), None);
    assert_eq!(w.reader.through_head(id).unwrap(), None);
}

/// 用舊題目審過、之後才換到問「有沒有放鬆」的表：沒有人替它答過這題，改到指定的檔照停；換表之後才審的就照新題目。
#[test]
fn a_review_under_the_old_prompt_still_stops_after_switching_until_reviewed_again() {
    let mut w = World::empty("through_loosened_switch");
    let how = How {
        guarded: "scripts/checks.sh",
        yours: Some(""),
        ..FINE
    };
    let id = begin_asking(&mut w, "審過才換", "做一件事", true, "ci", &how);
    switch_to(&mut w, id, LOOSENED_PROMPT);
    pass(&w, id, &how);
    at_gate(&w, id, "merge");
    assert_eq!(
        stop(&w, id),
        Some(ThroughStop::Guarded("scripts/checks.sh".into()))
    );

    let id = begin_asking(&mut w, "換了才審", "做一件事", true, "review", &how);
    switch_to(&mut w, id, LOOSENED_PROMPT);
    go(&w, id, "land", &how);
    running(&w, id, "land");

    // 反過來，新題目審過又換回舊題目的表：凍結的題目沒有那幾個字，照清單停。
    let id = begin_asking(&mut w, "換回舊的", LOOSENED_PROMPT, true, "ci", &how);
    switch_to(&mut w, id, "做一件事");
    pass(&w, id, &how);
    at_gate(&w, id, "merge");
    assert_eq!(
        stop(&w, id),
        Some(ThroughStop::Guarded("scripts/checks.sh".into()))
    );
}

/// 程式自己退回不是你退的：各格退回次數接著算、〔做到好〕與〔檢查過了就自己合〕都還開著、合併卡寫「程式自己退回」、
/// 寫程式的 AI 拿到的原因不標成你說的。補的話那種比的是同一句：中間又說了新的一句照退（〔對話〕送一句那筆就退），
/// 一件第 4 次要退時停下。拿掉 `auto_blocked` 的次數上限，最後那段會一直退。
#[test]
fn three_reasons_return_by_themselves_without_counting_as_yours() {
    let mut w = World::empty("through_auto");
    let id = begin(&mut w, "補的話", FULL, true, "ci", &FINE);
    fail(&w, id);
    go(&w, id, "ci", &FINE);
    send(&w, id, GrantWhat::Merge, true, None).unwrap();
    let backs_before = now(&w, id).row.job.backs;
    assert!(!backs_before.is_empty());
    w.you_said(id, "標題改短一點");
    pass(&w, id, &FINE);
    running(&w, id, "code");
    let r = now(&w, id);
    assert_eq!(r.row.job.backs, backs_before, "退回次數接著算");
    let gate = r
        .table
        .as_ref()
        .unwrap()
        .steps
        .iter()
        .position(|s| s.id == "merge");
    let fed = (r.row.job.feedback.iter()).find(|f| Some(f.from) == gate);
    let fed = fed.expect("合併那關交給寫程式那格的原因");
    assert!(!fed.by_you, "不標成你說的");
    assert_eq!(fed.reason, AutoWhy::WordsWaiting.reason());
    assert_eq!(given(&w, id, "through"), Some(true));
    assert_eq!(given(&w, id, "merge"), Some(true));
    let walked = w.reader.walked(&r.row).unwrap();
    let facts = (w
        .reader
        .merge_facts(&r.row, r.table.as_ref().unwrap(), &walked))
    .unwrap();
    let returned = [(ReturnedBy::Step("ci".into()), 1), (ReturnedBy::Program, 1)];
    assert_eq!(facts.returned, returned);

    // 同一句還沒讀到（這裡沒有真的派工）：回到合併就停，原因多「已經退回過一次」。
    go(&w, id, "ci", &FINE);
    pass(&w, id, &FINE);
    at_gate(&w, id, "merge");
    let same = ThroughStop::WordsWaiting(Some(AutoBlocked::SameRound));
    assert_eq!(stop(&w, id), Some(same));
    // 又說了新的一句：〔對話〕送出那一筆就退。
    let text = "顏色也換一下".to_string();
    let said =
        w.h.mark(MarkAct::Say {
            job: id,
            text,
            now: 1,
        })
        .unwrap();
    running(&w, id, "code");
    assert_eq!(said, Some(now(&w, id).row.version), "回退回後的版本號");
    // 第 3 次照退；第 4 次停下。
    go(&w, id, "ci", &FINE);
    w.you_said(id, "再短一點");
    pass(&w, id, &FINE);
    running(&w, id, "code");
    go(&w, id, "ci", &FINE);
    w.you_said(id, "好像還是太長");
    pass(&w, id, &FINE);
    at_gate(&w, id, "merge");
    let many = ThroughStop::WordsWaiting(Some(AutoBlocked::TooMany));
    assert_eq!(stop(&w, id), Some(many));
    assert_eq!(auto_returns(&w, id).len(), 3);

    // 還有別的原因要停（審的人說要先看）：不退，卡上寫擋住的那個原因，不寫沒重審（沒重審等一下會自己退，要你看的是這個）。
    let extra = "id = \"touch\"\nkind = \"ai\"\nprompt = \"p/a.md\"\nkeeps_changes = true\n\n\
                 [[step]]\nid = \"collect-again\"\nkind = \"program\"\naction = \"collect-changes\"";
    let touched = insert(FULL, "ci", extra);
    let how = How {
        look: Some("要：改到登入"),
        ..FINE
    };
    let id = begin(&mut w, "也要先看", &touched, true, "ci", &how);
    pass(&w, id, &how);
    at_gate(&w, id, "merge");
    let look = ThroughStop::LookFirst("要：改到登入".into());
    assert_eq!(stop(&w, id), Some(look));
    assert!(auto_returns(&w, id).is_empty());

    // 沒開〔做到好〕、只勾〔檢查過了就自己合〕：補的話照停，不自己退回。
    let id = begin(&mut w, "沒開", FULL, false, "ci", &FINE);
    for _ in 0..3 {
        if step(&w, id) == "ci" {
            break;
        }
        w.approve(id);
        go(&w, id, "ci", &FINE);
    }
    send(&w, id, GrantWhat::Merge, true, None).unwrap();
    w.you_said(id, "標題改短一點");
    pass(&w, id, &FINE);
    at_gate(&w, id, "merge");
    assert!(auto_returns(&w, id).is_empty());
}
