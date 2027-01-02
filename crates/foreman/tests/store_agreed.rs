//! 使用者同意過合併（按過〔合併〕、或勾著〔檢查過了就自己合〕）之後，只因為跟主分支衝突而換了一版：檢查過、審過就照先前的同意過關
//! （`store/grant.rs` 的 `conflict_agreed`）；不是解衝突、AI 又改過的，審的人答剛好「不用」也照過（`reviewed_agreed`）。該停的一種一列：〔做到好〕的十種（還在談、剛談定在 `store_still_talking.rs`）、認不出多了什麼、比的不是這兩版、
//! 同意之後你又按過或說過什麼、升級前就開的。過關之後、還沒合掉時：改完成條件、取消勾當場停下；暫停再開始、說過話不再算；
//! 〔放行重跑〕接著合。首頁〔檢查過了就自己合〕那格什麼時候勾著也在這裡。
//!
//! 邊界：真的資料檔與寫入的執行緒；AI、GitHub 那幾格的結果由測試交，「只多了解衝突那幾處」直接給（`resolved`）。
//! 保護不到：真的認不認得出來（`github_since_agreed.rs`）；整條走完、GitHub 收到幾次合併（`github_flow.rs`）。
//! 「回答題目」「換步驟表」直接寫一筆歷史：看的是歷史裡有沒有人按過，不看是哪一種。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::engine::program::github::needs_merge_press;
use foreman::store::{
    Act, Actor, By, Check, GrantAct, GrantWhat, JobId, LookAct, Move, NewJob, OnlyYou, Opening,
    OtherCommit, PrSaid, Readable, Rearrange, RearrangeAct, Resolved, Shelf, ThroughStop, Words,
    through_stop,
};
use foreman::web::data;
use foreman_core::criteria::{Check as Line, Judged, Report, Verdict};
use foreman_core::decide::{Effect, Event, Note, ResolvedIn, Status, Why};
use foreman_core::table::{Body, Value as Fact};
use std::collections::BTreeMap;
use store_common::{readable, snapshot_of};
use web_store::World;

/// 開資料夾與分支 → 計畫 → 核准（鎖條件）→ 實作 → 收回 → 審程式 → 等檢查 → 合併那關 → 合併。
const TABLE: &str = r#"format = 5
name = "agreed"
title = "解完衝突照先前的同意合"

[facts.guarded]
type = "string"
set_by = "collect"

[facts.ui_changed]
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
id = "code"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]
keeps_changes = true

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"
sets = ["guarded", "ui_changed"]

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
action = "wait-ci"
on_fail = { back_to = "code", max = 3 }
on_conflict = { back_to = "code", max = 2 }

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

/// 拿掉審程式那格。
fn without_review() -> String {
    let steps: Vec<&str> = (TABLE.split("[[step]]\n"))
        .filter(|s| !s.starts_with("id = \"review\""))
        .collect();
    steps.join("[[step]]\n")
}

/// 判不了有沒有改到檢查設定的表。
fn old_table() -> String {
    TABLE
        .replace(
            "[facts.guarded]\ntype = \"string\"\nset_by = \"collect\"\n\n",
            "",
        )
        .replace("\"guarded\", ", "")
}

/// 解完衝突那一輪，各格交什麼。
#[derive(Clone)]
struct How {
    head: &'static str,
    look: &'static str,
    guarded: &'static str,
    ui: bool,
    latest: bool,
    others: Vec<OtherCommit>,
    /// 改到專案指定要本人按〔合併〕的檔、沒有按過。
    yours: bool,
    resolved: Option<Resolved>,
}

fn resolved(from: &str, at: &str) -> Option<Resolved> {
    Some(Resolved {
        from: from.to_string(),
        at: at.to_string(),
        main: "m9".to_string(),
        places: vec![ResolvedIn {
            path: "src/a.rs".to_string(),
            n: 2,
            lines: 14,
        }],
    })
}

/// 第一輪：PR 是 `a1`。
fn first() -> How {
    How {
        head: "a1",
        look: "不用",
        guarded: "",
        ui: false,
        latest: true,
        others: Vec::new(),
        yours: false,
        resolved: None,
    }
}

/// 解完衝突的那一輪：PR 是 `b2`，認得出只多了解衝突的那幾處。
fn fine() -> How {
    How {
        head: "b2",
        resolved: resolved("a1", "b2"),
        ..first()
    }
}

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

fn running(w: &World, id: JobId, name: &str, what: &str) {
    let s = now(w, id).row.job.status;
    assert!(
        matches!(s, Status::Running { .. }) && step(w, id) == name,
        "{what}：要在跑 {name}：{s:?}"
    );
}

/// 停在合併那關、沒有自己過。
fn stopped(w: &World, id: JobId, what: &str) {
    let s = now(w, id).row.job.status;
    assert!(
        matches!(s, Status::WaitingYou { why: Why::Gate, .. }) && step(w, id) == "merge",
        "{what}：要停在合併：{s:?}"
    );
}

/// 在跑的那格交「過」。
fn pass(w: &World, id: JobId, how: &How) {
    let r = now(w, id);
    let (name, run) = (step(w, id), w.run(id));
    let mut report = Report::default();
    let mut facts = BTreeMap::new();
    let table = r.table.unwrap();
    match &table.steps.iter().find(|s| s.id == name).unwrap().body {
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
                    _ => Fact::Bool(how.ui),
                };
                facts.insert(name.clone(), v);
            }
        }
        other => panic!("{other:?}"),
    }
    if name == "review" {
        w.say(id, run, serde_json::json!({ "look_first": how.look }));
    }
    let event = Event::Passed {
        run,
        facts,
        children: None,
        report,
    };
    let pr = (name == "ci").then(|| PrSaid {
        number: 7,
        url: "https://github.com/example/shop/pull/7".to_string(),
        head: how.head.to_string(),
        state: "mergeable".to_string(),
        updated_at: None,
        carried: false,
        others: Some(how.others.clone()),
        latest: how.latest,
        local_only: false,
        resolved: how.resolved.clone().map(Box::new),
        only_you: how.yours.then(|| {
            Box::new(OnlyYou {
                files: vec!["hooks/gate.py".to_string()],
                total: 1,
                pressed: None,
                watched: Vec::new(),
                watched_total: 0,
            })
        }),
    });
    w.h.apply(Act {
        pr,
        ..Act::new(id, event, Actor::Program)
    })
    .unwrap();
}

/// 一格一格過，走到在跑 `until` 或停下。
fn go(w: &World, id: JobId, until: &str, how: &How) {
    for _ in 0..12 {
        if !matches!(now(w, id).row.job.status, Status::Running { .. }) || step(w, id) == until {
            return;
        }
        pass(w, id, how);
    }
    panic!("走了 12 格還沒停");
}

fn you(w: &World, id: JobId) -> Actor {
    Actor::Web {
        seen: now(w, id).row.version,
    }
}

fn grant(w: &World, id: JobId, what: GrantWhat, on: bool) {
    let head = match what {
        GrantWhat::Merge if on => w.reader.pr_row(id).unwrap().map(|p| p.head),
        _ => None,
    };
    let act = GrantAct {
        job: id,
        what,
        on,
        head,
        actor: you(w, id),
        check: None,
    };
    w.h.grant(act).unwrap();
}

fn press_merge(w: &World, id: JobId) {
    let check = Check::Pr {
        number: 7,
        head: w.reader.pr_row(id).unwrap().map(|p| p.head),
        approve: true,
    };
    let event = Event::Approve { run: w.run(id) };
    w.h.apply(Act {
        check: Some(check),
        ..Act::new(id, event, you(w, id))
    })
    .unwrap();
}

fn conflict(w: &World, id: JobId) {
    let event = Event::Conflicted {
        run: w.run(id),
        reason: "跟主分支衝突".to_string(),
    };
    w.event(id, event, Actor::Program);
    running(w, id, "code", "衝突退回實作");
}

/// 開一件走到停在合併那關，按〔合併〕，合併那格碰到衝突、退回實作。`then` 是怎麼再同意一次。
fn pressed(w: &mut World, key: &str, table: &str) -> JobId {
    pressed_asking(w, key, table, "做一件事")
}

/// 同上，每一格的題目換成 `prompt`。
fn pressed_asking(w: &mut World, key: &str, table: &str, prompt: &str) -> JobId {
    let key: &'static str = Box::leak(key.to_string().into_boxed_str());
    let id = w.open_with(key, "解衝突", table, true, |job| {
        job.snapshot = snapshot_of(table, prompt);
    });
    go(w, id, "land", &first());
    w.approve(id);
    go(w, id, "land", &first());
    stopped(w, id, key);
    press_merge(w, id);
    running(w, id, "land", key);
    conflict(w, id);
    id
}

/// 同上，但按〔退回去修〕收回之後改勾〔檢查過了就自己合〕，等檢查時才碰到衝突。
fn ticked(w: &mut World, key: &str) -> JobId {
    let id = pressed(w, key, TABLE);
    go(w, id, "ci", &first());
    grant(w, id, GrantWhat::Merge, true);
    conflict(w, id);
    id
}

fn stop(w: &World, id: JobId) -> Option<ThroughStop> {
    let r = now(w, id);
    through_stop(&w.sql, id, r.table.as_ref().unwrap(), &r.row.job).unwrap()
}

/// 當成剛剛才同意：只留 `through_stop` 擋得住。
fn agree_again(w: &World, id: JobId) {
    w.exec(
        "UPDATE prs SET agreed_seq = (SELECT max(seq) FROM history WHERE job_id = ?1), \
         agreed_chat = (SELECT coalesce(max(id), 0) FROM chat WHERE job_id = ?1) WHERE job_id = ?1",
        [id],
    );
}

fn note(w: &World, id: JobId, actor: &str, note: &str) {
    w.exec(
        "INSERT INTO history (job_id, seq, at, version, actor, note) \
         SELECT ?1, max(seq) + 1, max(at), max(version), ?2, ?3 FROM history WHERE job_id = ?1",
        rusqlite::params![id, actor, note],
    );
}

fn criteria(w: &World, id: JobId) {
    let event = Event::SetCriteria {
        items: vec!["乙".to_string()],
        why: "講清楚".to_string(),
    };
    w.event(id, event, you(w, id));
}

fn heads(w: &World, id: JobId) -> Vec<String> {
    w.reader.approved_heads(id).unwrap()
}

#[test]
fn a_resolved_conflict_passes_on_the_earlier_agreement() {
    let mut w = World::empty("agreed_pass");
    let by_press = pressed(&mut w, "按過", TABLE);
    let by_tick = ticked(&mut w, "勾過");
    for (name, id) in [("按過", by_press), ("勾過", by_tick)] {
        go(&w, id, "land", &fine());
        running(&w, id, "land", name);
        let notes = w.reader.history(id).unwrap();
        let merge = 8;
        let r = resolved("a1", "b2").unwrap();
        let want = Note::AgreedPassed {
            step: merge,
            from: r.from,
            main: r.main,
            places: r.places,
        };
        let at = notes.iter().position(|h| h.note == want).expect(name);
        assert_eq!(notes[at].actor, "program");
        assert_eq!(notes[at + 1].note, Note::Approved { step: merge });
        assert!(heads(&w, id).contains(&"b2".to_string()), "{name}");
    }
}

/// 〔做到好〕的十種停下（另外兩種見檔頭），每一種都只靠 `through_stop` 擋（同意算是剛剛才給的）。
#[test]
fn each_of_the_ten_stops_still_stops() {
    let mut w = World::empty("agreed_nine");
    let bad = |edit: fn(&mut How)| {
        let mut how = fine();
        edit(&mut how);
        how
    };
    let other = OtherCommit {
        sha: "c".repeat(40),
        title: "別人推的".to_string(),
        seen: false,
        files: Vec::new(),
        cut: false,
    };
    let others = How {
        others: vec![other],
        ..fine()
    };
    use ThroughStop::*;
    let (normal, blind, old) = (TABLE.to_string(), without_review(), old_table());
    let cases = [
        ("不是最新", &normal, bad(|h| h.latest = false), NotLatest),
        ("沒有審程式那格", &blind, fine(), NotReviewed(None)),
        ("審完改條件", &normal, fine(), CriteriaChanged(None)),
        ("舊步驟表", &old, fine(), OldTable),
        (
            "改到檢查設定",
            &normal,
            bad(|h| h.guarded = ".github/ci.yml"),
            Guarded(".github/ci.yml".to_string()),
        ),
        (
            "審的人說先看",
            &normal,
            bad(|h| h.look = "要：改到登入"),
            LookFirst("要：改到登入".to_string()),
        ),
        ("沒看過畫面", &normal, bad(|h| h.ui = true), UiNotSeen),
        ("別人推的沒審過", &normal, others, Others),
        (
            "改到要本人按的檔",
            &normal,
            bad(|h| h.yours = true),
            ThroughStop::OnlyYou,
        ),
        ("說的話沒人讀到", &normal, fine(), WordsWaiting(None)),
    ];
    for (name, table, how, want) in cases {
        let id = pressed(&mut w, name, table);
        go(&w, id, "ci", &how);
        if want == CriteriaChanged(None) {
            criteria(&w, id);
        }
        if want == WordsWaiting(None) {
            w.you_said(id, "謝謝");
        }
        agree_again(&w, id);
        pass(&w, id, &how);
        stopped(&w, id, name);
        assert_eq!(stop(&w, id), Some(want), "{name}");
    }
}

/// 審程式的題目問了「有沒有把檢查或權限放鬆」也一樣：解完衝突照先前同意過關的沒開〔做到好〕，改到檢查設定、
/// 要本人按的檔照停，審的人答「不用：動到…」也算要先看（只有開著〔做到好〕才收這種答法）。
#[test]
fn the_new_review_prompt_does_not_loosen_a_resolved_conflict() {
    let mut w = World::empty("agreed_loosened");
    let bad = |edit: fn(&mut How)| {
        let mut how = fine();
        edit(&mut how);
        how
    };
    let prompt = "做一件事。合併前寫有沒有把檢查或權限放鬆";
    use ThroughStop::*;
    let cases = [
        (
            "改到檢查設定",
            bad(|h| h.guarded = ".github/ci.yml"),
            Guarded(".github/ci.yml".to_string()),
        ),
        ("改到要本人按的檔", bad(|h| h.yours = true), OnlyYou),
        (
            "答動到",
            bad(|h| h.look = "不用：動到合併判斷，沒有放鬆"),
            LookFirst("動到合併判斷，沒有放鬆".to_string()),
        ),
    ];
    for (name, how, want) in cases {
        let id = pressed_asking(&mut w, name, TABLE, prompt);
        go(&w, id, "ci", &how);
        agree_again(&w, id);
        pass(&w, id, &how);
        stopped(&w, id, name);
        assert_eq!(stop(&w, id), Some(want), "{name}");
    }
    // 對照：一樣的題目、什麼都沒中就照先前的同意過關。
    let id = pressed_asking(&mut w, "都好", TABLE, prompt);
    go(&w, id, "land", &fine());
    running(&w, id, "land", "都好");
}

/// 認不出多了什麼、或比的不是「同意的那一版」與「PR 現在那一版」：不算解衝突，改看 AI 改過、另一個 AI 審過（`reviewed_agreed`）：
/// 審的人答剛好「不用」照先前的同意過、記成 `agreed_reviewed`；答別的停。升級前就開的（沒記過同意）也停。
#[test]
fn an_unrecognised_or_mismatched_version_goes_by_the_review() {
    let mut w = World::empty("agreed_versions");
    for (name, found) in [
        ("認不出來", None),
        ("比的是別的同意", resolved("a0", "b2")),
        ("比的不是 PR 現在那一版", resolved("a1", "b1")),
    ] {
        for look in ["不用", "要：改到登入"] {
            let key = format!("{name}，答{look}");
            let id = pressed(&mut w, &key, TABLE);
            let how = How {
                resolved: found.clone(),
                look,
                ..fine()
            };
            go(&w, id, "land", &how);
            let reviewed = w.reader.history(id).unwrap().into_iter().any(
                |h| matches!(&h.note, Note::AgreedReviewed { step: 8, from, .. } if from == "a1"),
            );
            if look == "不用" {
                running(&w, id, "land", &key);
                assert!(reviewed, "{key}：記成 AI 改過、另一個 AI 審過");
            } else {
                stopped(&w, id, &key);
                assert!(!reviewed, "{key}");
                let want = ThroughStop::LookFirst(look.to_string());
                assert_eq!(stop(&w, id), Some(want), "{key}");
            }
        }
    }
    let id = pressed(&mut w, "升級前", TABLE);
    w.exec(
        "UPDATE prs SET agreed_head = NULL, agreed_seq = NULL, agreed_chat = NULL WHERE job_id = ?1",
        [id],
    );
    go(&w, id, "land", &fine());
    stopped(&w, id, "升級前");
}

/// 開一件走到停在合併那關，按〔合併〕，合併那格檢查紅了、等檢查又紅，退回實作讓 AI 修。`tick` 是真時改成按〔退回去修〕、等檢查時只勾〔檢查過了就自己合〕。
fn red_after(w: &mut World, key: &str, prompt: &str, tick: bool) -> JobId {
    let key: &'static str = Box::leak(key.to_string().into_boxed_str());
    let id = w.open_with(key, "修紅燈", TABLE, true, |job| {
        job.snapshot = snapshot_of(TABLE, prompt);
    });
    go(w, id, "land", &first());
    w.approve(id);
    let fail = |w: &World| {
        let reason = "紅了".to_string();
        let run = w.run(id);
        w.event(id, Event::Failed { run, reason }, Actor::Program);
    };
    go(w, id, "land", &first());
    stopped(w, id, key);
    if tick {
        // 先退回去修（PR 已經開了），等檢查時才勾。
        let event = Event::Reject {
            run: w.run(id),
            note: "再看一下".to_string(),
        };
        w.event(id, event, you(w, id));
        go(w, id, "ci", &first());
        grant(w, id, GrantWhat::Merge, true);
    } else {
        press_merge(w, id);
        running(w, id, "land", key);
        fail(w);
        running(w, id, "ci", key);
    }
    fail(w);
    running(w, id, "code", key);
    id
}

/// 按過〔合併〕（或只勾〔檢查過了就自己合〕，使用者 01-01 選兩種都算）之後檢查紅了、AI 修過（不是解衝突）：
/// 審的人答剛好「不用」照先前的同意合，記成 `agreed_reviewed`、寫同意的是哪一版；
/// 答「不用：動到…」、改到要本人按的檔、有別人推的提交、之後你又說過一句：照停。拿掉 `reviewed_agreed` 頭兩列會紅。
#[test]
fn an_ai_fix_after_you_agreed_passes_on_the_review() {
    let mut w = World::empty("agreed_reviewed");
    let prompt = "做一件事。合併前寫有沒有把檢查或權限放鬆";
    let fixed = How {
        head: "b2",
        ..first()
    };
    let reviewed = |w: &World, id: JobId| {
        (w.reader.history(id).unwrap().into_iter())
            .filter(
                |h| matches!(&h.note, Note::AgreedReviewed { step: 8, from, .. } if from == "a1"),
            )
            .count()
    };
    for (key, tick) in [("按過", false), ("只勾", true)] {
        let id = red_after(&mut w, key, prompt, tick);
        go(&w, id, "land", &fixed);
        running(&w, id, "land", key);
        assert_eq!(reviewed(&w, id), 1, "{key}");
        assert!(
            heads(&w, id).contains(&"b2".to_string()),
            "{key}：合併那格認這一版"
        );
    }
    let other = OtherCommit {
        sha: "c".repeat(40),
        title: "別人推的".to_string(),
        seen: true,
        files: Vec::new(),
        cut: false,
    };
    let others = How {
        others: vec![other],
        ..fixed.clone()
    };
    let touched = How {
        look: "不用：動到合併判斷，沒有放鬆",
        ..fixed.clone()
    };
    let yours = How {
        yours: true,
        ..fixed.clone()
    };
    for (key, how) in [
        ("答動到", touched),
        ("改到要本人按的檔", yours),
        ("別人推的", others),
        ("說過一句", fixed),
    ] {
        let id = red_after(&mut w, key, prompt, false);
        if key == "說過一句" {
            w.you_said(id, "謝謝");
            w.all_heard(id);
            w.all_sorted(id);
        }
        go(&w, id, "land", &how);
        stopped(&w, id, key);
        assert_eq!(reviewed(&w, id), 0, "{key}");
    }
}

/// 同意之後你又按過任何一樣、說過任何一句，舊的同意就不算。十種停下都沒中，只靠這一條擋。
#[test]
fn anything_you_press_or_say_after_agreeing_takes_it_back() {
    type Do = fn(&World, JobId);
    let mut w = World::empty("agreed_back");
    let cases: [(&str, Do); 8] = [
        ("取消勾", |w, id| {
            grant(w, id, GrantWhat::Merge, false);
        }),
        ("按〔做到好〕又按〔停〕", |w, id| {
            grant(w, id, GrantWhat::Through, true);
            grant(w, id, GrantWhat::Through, false);
        }),
        ("改完成條件", criteria),
        ("暫停再開始", |w, id| {
            w.shelve(id, Shelf::Paused);
            w.shelve(id, Shelf::ThisWeek);
            w.mv(id, Move::Start);
        }),
        ("回答題目", |w, id| {
            note(w, id, "web", r#"{"kind":"answered","step":2,"run":1}"#);
        }),
        ("換步驟表", |w, id| {
            note(w, id, "program", r#"{"kind":"table_switched"}"#);
        }),
        ("說過一句、AI 讀過也分過了", |w, id| {
            w.you_said(id, "先不要合");
            w.all_heard(id);
            w.all_sorted(id);
        }),
        ("按重試", |w, id| {
            let event = Event::Broken {
                run: w.run(id),
                reason: "出錯".to_string(),
            };
            w.event(id, event, Actor::Program);
            let event = Event::Retry { run: w.run(id) };
            w.event(id, event, you(w, id));
        }),
    ];
    for (name, back) in cases {
        let id = ticked(&mut w, name);
        back(&w, id);
        go(&w, id, "land", &fine());
        stopped(&w, id, name);
        assert_eq!(stop(&w, id), None, "{name}");
    }
    // 說過一句、還沒有 AI 讀到。
    let id = ticked(&mut w, "沒讀到");
    go(&w, id, "ci", &fine());
    w.you_said(id, "先不要合");
    pass(&w, id, &fine());
    stopped(&w, id, "沒讀到");
    // 停在合併那關按〔退回去修〕：再解好也停。
    let id = pressed(&mut w, "退回去修", TABLE);
    let unseen = How {
        resolved: None,
        look: "要：改到登入",
        ..fine()
    };
    go(&w, id, "land", &unseen);
    let event = Event::Reject {
        run: w.run(id),
        note: "不要這樣".to_string(),
    };
    w.event(id, event, you(&w, id));
    go(&w, id, "land", &fine());
    stopped(&w, id, "退回去修");
}

/// 勾完的下一筆歷史就是收回，中間沒隔別的：照樣算收回，之後才碰到衝突、解完也停。
#[test]
fn taking_it_back_right_after_agreeing_counts() {
    type Do = fn(&World, JobId);
    let mut w = World::empty("agreed_right_after");
    let cases: [(&str, Do); 2] = [
        ("緊接著取消勾", |w, id| {
            grant(w, id, GrantWhat::Merge, false);
        }),
        ("緊接著改完成條件", criteria),
    ];
    for (name, back) in cases {
        let id = pressed(&mut w, name, TABLE);
        go(&w, id, "ci", &first());
        grant(&w, id, GrantWhat::Merge, true);
        let agreed = w.reader.history(id).unwrap().len();
        back(&w, id);
        let after = w.reader.history(id).unwrap().len();
        assert_eq!(after, agreed + 1, "{name}：只多一筆，才驗得到緊接著的那筆");
        conflict(&w, id);
        go(&w, id, "land", &fine());
        stopped(&w, id, name);
        assert_eq!(stop(&w, id), None, "{name}");
    }
}

/// 同意之後 AI 說的話不算你收回：AI 解衝突時每次都會說話，算進去等於這條規則從來不會生效。
#[test]
fn what_the_ai_says_does_not_take_it_back() {
    let mut w = World::empty("agreed_ai_talks");
    let id = ticked(&mut w, "AI 說過話");
    let line = serde_json::json!({
        "job_id": id, "who": "ai", "text": "衝突解好了", "at": web_store::ago(0),
        "run": w.run(id), "seq": 1,
    });
    w.put("chat", line);
    go(&w, id, "land", &fine());
    running(&w, id, "land", "AI 說過話");
}

/// 走到照先前的同意過了關、合併那格正在跑。
fn landing(w: &mut World, key: &str) -> JobId {
    let id = ticked(w, key);
    go(w, id, "land", &fine());
    running(w, id, "land", key);
    id
}

/// 過關之後、還沒合掉：改完成條件、取消勾，正在跑的合併當場停下、等你按〔合併〕；按了又算你同意的。
#[test]
fn taking_it_back_while_it_merges_halts_the_running_merge() {
    type Do = fn(&World, JobId);
    let mut w = World::empty("agreed_halt");
    let cases: [(&str, Do); 2] = [
        ("改完成條件", criteria),
        ("取消勾", |w, id| grant(w, id, GrantWhat::Merge, false)),
    ];
    for (name, back) in cases {
        let id = landing(&mut w, name);
        // 合併那格自己併過主分支、又重來的：PR 已經不是過關的那一版，一樣要停。
        w.exec(
            "UPDATE prs SET head = 'c3', carried_head = 'c3' WHERE job_id = ?1",
            [id],
        );
        let merging = w.run(id);
        back(&w, id);
        let r = now(&w, id);
        let state = Some("mergeable");
        assert!(
            needs_merge_press(&r.row.job.status, r.table.as_ref(), state),
            "{name}：{:?}",
            r.row.job.status
        );
        let told = w.reader.open_effects().unwrap().into_iter().any(|e| {
            e.job == id && matches!(e.effect, Ok(Effect::Stop { run, .. }) if run == merging)
        });
        assert!(told, "{name}：要收掉正在跑的合併");
        let left = heads(&w, id);
        assert!(!left.iter().any(|h| h == "b2" || h == "c3"), "{left:?}");
    }
    // 之後你自己按過〔合併〕的：改完成條件照合。
    let id = landing(&mut w, "自己按的");
    grant(&w, id, GrantWhat::Merge, false);
    let check = Check::Pr {
        number: 7,
        head: Some("b2".to_string()),
        approve: true,
    };
    let event = Event::Retry { run: w.run(id) };
    w.h.apply(Act {
        check: Some(check),
        ..Act::new(id, event, you(&w, id))
    })
    .unwrap();
    criteria(&w, id);
    running(&w, id, "land", "自己按的");
}

/// 開一件統籌工作（編號要比底下的小，先開）。
fn lead(w: &World) -> JobId {
    const LEAD: &str = "title = \"統籌\"\nname = \"lead-demo\"\nformat = 12\n\n\
         [[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\n";
    let lead = NewJob {
        snapshot: store_common::snapshot_of(LEAD, "x"),
        given: BTreeMap::new(),
        opening: Opening::StartNow,
        ..store_common::new_job("統籌")
    };
    w.h.open_job(lead).unwrap()
}

/// 掛到統籌工作 `lead` 底下，再拿出來。
fn take_out(w: &World, lead: JobId, id: JobId) {
    w.exec(
        "UPDATE jobs SET parent_job = ?2, parent_step = 0, parent_index = 0, version = version + 1, \
         parent_run = (SELECT run FROM jobs WHERE id = ?2) WHERE id = ?1",
        [id, lead],
    );
    let act = RearrangeAct {
        job: id,
        how: Rearrange::Detach,
        why: Words::new("無關").unwrap(),
        seen: now(w, id).row.version,
        by: By::Cli,
        editor: false,
    };
    w.h.rearrange(act).unwrap();
}

/// 收到統籌工作底下。
fn put_in(w: &World, lead: JobId, id: JobId) {
    let act = RearrangeAct {
        job: id,
        how: Rearrange::Attach { under: lead },
        why: Words::new("同一件事").unwrap(),
        seen: now(w, id).row.version,
        by: By::Cli,
        editor: false,
    };
    w.h.rearrange(act).unwrap();
}

/// 收到統籌工作底下也不是收回同意。拿掉 `agreed` 放過 `attached` 那句會紅。
#[test]
fn putting_it_under_a_lead_keeps_the_agreement() {
    let mut w = World::empty("agreed_in");
    let lead = lead(&w);
    let id = pressed(&mut w, "解衝突途中", TABLE);
    put_in(&w, lead, id);
    go(&w, id, "land", &fine());
    running(&w, id, "land", "解衝突途中");
    let id = landing(&mut w, "正在合併");
    put_in(&w, lead, id);
    running(&w, id, "land", "正在合併");
    assert!(heads(&w, id).contains(&"b2".to_string()));
}

/// 從統籌工作底下拿出來不是收回同意：解衝突途中、合併正在跑時都一樣。拿掉 `agreed` 放過 `detached` 那句會紅。
#[test]
fn taking_it_out_of_a_lead_keeps_the_agreement() {
    let mut w = World::empty("agreed_out");
    let lead = lead(&w);
    let id = pressed(&mut w, "解衝突途中", TABLE);
    take_out(&w, lead, id);
    go(&w, id, "land", &fine());
    running(&w, id, "land", "解衝突途中");
    let id = landing(&mut w, "正在合併");
    take_out(&w, lead, id);
    running(&w, id, "land", "正在合併");
    assert!(heads(&w, id).contains(&"b2".to_string()));
}

/// 過關之後再派合併那格時，哪幾版算你同意的：暫停再開始、說過話的都不算（程式接著併主分支的那版也一起），〔放行重跑〕照算。
#[test]
fn after_passing_only_a_retry_keeps_the_agreement() {
    let mut w = World::empty("agreed_again");
    let has = |w: &World, id: JobId, what: &str, want: bool| {
        assert_eq!(heads(w, id).contains(&"b2".to_string()), want, "{what}");
        w.exec(
            "UPDATE prs SET head = 'c3', carried_head = 'c3' WHERE job_id = ?1",
            [id],
        );
        let left = heads(w, id);
        assert!(!left.contains(&"b2".to_string()), "{what}：換過版");
        assert_eq!(left.contains(&"c3".to_string()), want, "{what}：併過主分支");
    };
    let broken = |w: &World, id: JobId| {
        let reason = "GitHub 連不上".to_string();
        let run = w.run(id);
        w.event(id, Event::Broken { run, reason }, Actor::Program);
    };
    let retry = |w: &World, id: JobId| {
        w.event(id, Event::Retry { run: w.run(id) }, you(w, id));
        running(w, id, "land", "重跑");
    };
    let id = landing(&mut w, "什麼都沒做");
    has(&w, id, "什麼都沒做", true);

    let id = landing(&mut w, "放行重跑");
    broken(&w, id);
    retry(&w, id);
    has(&w, id, "放行重跑", true);

    let id = landing(&mut w, "暫停再開始");
    w.shelve(id, Shelf::Paused);
    w.shelve(id, Shelf::ThisWeek);
    w.mv(id, Move::Start);
    has(&w, id, "暫停再開始", false);

    let id = landing(&mut w, "說過話再放行重跑");
    broken(&w, id);
    w.you_said(id, "先不要合");
    w.all_heard(id);
    w.all_sorted(id);
    retry(&w, id);
    has(&w, id, "說過話再放行重跑", false);
}

/// 首頁〔檢查過了就自己合〕那格：解完衝突、AI 改過的新版都還勾著，走到合併停下等你才變回沒勾。
#[test]
fn the_tick_stays_on_while_the_agreement_still_counts() {
    let mut w = World::empty("agreed_tick");
    let tick = |w: &World, id: JobId| {
        let home = data::home(&w.reader, web_store::ago(0)).unwrap();
        let jobs = home["jobs"].as_array().unwrap();
        let job = jobs.iter().find(|j| j["id"] == id).unwrap();
        job["grants"]["merge"].clone()
    };
    let push = |w: &World, id: JobId| {
        w.exec("UPDATE prs SET head = 'b2' WHERE job_id = ?1", [id]);
    };
    let unseen = How {
        resolved: None,
        look: "要：改到登入",
        ..fine()
    };
    let id = ticked(&mut w, "解完");
    push(&w, id);
    assert_eq!(tick(&w, id), true, "解完推上新版");
    let kept = tick(&w, id);
    go(&w, id, "land", &unseen);
    assert_eq!(
        (kept, tick(&w, id)),
        (true.into(), false.into()),
        "停在合併"
    );

    let id = ticked(&mut w, "收回");
    push(&w, id);
    grant(&w, id, GrantWhat::Merge, false);
    assert_eq!(tick(&w, id), false, "取消勾");
    let id = ticked(&mut w, "說過");
    push(&w, id);
    w.you_said(id, "先不要合");
    assert_eq!(tick(&w, id), false, "說過一句");

    // AI 正在解衝突時才勾的，推上新版後也勾著。
    let id = pressed(&mut w, "解到一半才勾", TABLE);
    grant(&w, id, GrantWhat::Merge, true);
    push(&w, id);
    assert_eq!(tick(&w, id), true, "解到一半才勾");

    // 沒碰過衝突、AI 重做的新版：先前勾的還算數、審過會照它合（`reviewed_agreed`），也還勾著；再說一句就不算。
    let id = w.open("沒衝突", "沒衝突", TABLE, true);
    go(&w, id, "land", &first());
    w.approve(id);
    go(&w, id, "land", &first());
    press_merge(&w, id);
    let fail = |w: &World| {
        let reason = "紅了".to_string();
        let run = w.run(id);
        w.event(id, Event::Failed { run, reason }, Actor::Program);
    };
    fail(&w);
    running(&w, id, "ci", "沒衝突");
    grant(&w, id, GrantWhat::Merge, true);
    fail(&w);
    push(&w, id);
    assert_eq!(tick(&w, id), true, "沒碰過衝突");
    w.you_said(id, "先不要合");
    assert_eq!(tick(&w, id), false, "沒碰過衝突、說過一句");
}

/// 標上、拿掉「計畫要使用者本人看」只管計畫那一關，不是收回同意：解衝突途中、合併正在跑時都一樣。
/// 拿掉 `agreed` 放過 `plan_look_set`、`plan_look_cleared` 那句會紅。
#[test]
fn marking_the_plan_keeps_the_agreement() {
    let mark = |w: &World, id: JobId, on: bool| {
        w.h.look(LookAct {
            job: id,
            on,
            why: on.then(|| Words::new("先看計畫").unwrap()),
            actor: Actor::Cli {
                seen: now(w, id).row.version,
            },
            editor: false,
        })
        .unwrap();
    };
    let mut w = World::empty("agreed_mark");
    for (key, off) in [("只標上", false), ("標上又拿掉", true)] {
        let id = pressed(&mut w, key, TABLE);
        mark(&w, id, true);
        if off {
            mark(&w, id, false);
        }
        go(&w, id, "land", &fine());
        running(&w, id, "land", key);
    }
    let id = landing(&mut w, "正在合併");
    mark(&w, id, true);
    mark(&w, id, false);
    running(&w, id, "land", "正在合併");
    assert!(heads(&w, id).contains(&"b2".to_string()));
}
