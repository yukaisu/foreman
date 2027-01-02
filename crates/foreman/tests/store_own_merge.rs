//! 面板的〔工具自己合〕總開關（`grant.rs` 的 `own_covers`、`own_switch`）：開著、專案標成自己的工具、這件沒記「不要自己合」，
//! 停在合併那關就照〔做到好〕同一支停下條件判（`through_stop`），沒中就自己過、只合過關那一版（`prs.own_head`）。
//! 開關關著、專案沒標、別的專案照舊停；停下條件每一種照停；打開那一下只重判停在合併那關的；關掉那一下收回還沒合的、
//! 正在合的停下，你按過〔合併〕的不動；在合併那關退回、按〔停〕、取消勾之後記成不要自己合；改完成條件收回；
//! 專案換 repo 標記不見；暫停中的只記過關、移回本週按〔開始〕才合。
//!
//! 邊界：真的資料檔與寫入的執行緒，GitHub 那幾格的結果由測試交；開關直接叫寫入那層（網頁那顆鍵在 `merge_on_web.rs`）。
//! 真的合進 GitHub 在 `github_flow.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::engine::program::github::needs_merge_press;
use foreman::store::{
    Act, Actor, By, Check, GrantAct, GrantWhat, JobId, Move, OtherCommit, PrSaid, Project,
    Readable, Shelf, ThroughStop, through_stop,
};
use foreman_core::criteria::{Check as Line, Judged, Report, Verdict};
use foreman_core::decide::{Effect, Event, Note, Status, Why};
use foreman_core::table::{Body, Value as Fact};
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

/// 每一格共用的題目裡問了「有沒有把檢查或權限放鬆」（`said::LOOSENED`）：總開關跟做到好一樣只認新題目。
const LOOSENED_PROMPT: &str = "做一件事。合併前寫有沒有把檢查或權限放鬆";

/// AI、程式各格交什麼。
#[derive(Clone)]
struct How {
    head: &'static str,
    /// 審程式答「要不要先給使用者看」。
    look: &'static str,
    guarded: &'static str,
    others: usize,
    latest: bool,
    /// 改到專案指定要本人按〔合併〕的檔（沒人按過）。
    yours: bool,
}

const FINE: How = How {
    head: "a1",
    look: "不用",
    guarded: "",
    others: 0,
    latest: true,
    yours: false,
};

fn now(w: &World, id: JobId) -> Readable {
    readable(w.reader.job(id).unwrap().unwrap())
}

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
        seen: false,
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
        only_you: how.yours.then(|| {
            Box::new(foreman::store::OnlyYou {
                files: vec!["hooks/gate.py".to_string()],
                total: 1,
                pressed: None,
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
                    _ => Fact::Bool(false),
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

fn you(w: &World, id: JobId) -> Actor {
    Actor::Web {
        seen: now(w, id).row.version,
    }
}

fn send(w: &World, id: JobId, what: GrantWhat, on: bool) {
    let head = match what {
        GrantWhat::Merge if on => w.reader.pr_row(id).unwrap().map(|p| p.head),
        _ => None,
    };
    w.h.grant(GrantAct {
        job: id,
        what,
        on,
        head,
        actor: you(w, id),
        check: None,
    })
    .unwrap();
}

/// 登記專案；`own` 是真時標成自己的工具（沒有指令打得開，跟資料檔改版一樣直接寫）。
fn project(w: &World, name: &str, remote: &str, own: bool) {
    project_on(w, name, remote, "main", own);
}

fn project_on(w: &World, name: &str, remote: &str, branch: &str, own: bool) {
    let p = Project {
        name: name.to_string(),
        path: format!("/work/{name}"),
        remote: Some(remote.to_string()),
        branch: branch.to_string(),
        checks: Some("scripts/check.sh".to_string()),
        ui_paths: None,
        lessons: None,
        pick: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    w.h.set_project(p, By::Cli).unwrap();
    // 查專案那一格在 `project_check.rs`，這裡直接記成查過、開得了工作。
    let checked = "UPDATE projects SET check_state = 'passed', check_at = 1 WHERE name = ?1";
    w.exec(checked, [name]);
    if own {
        w.exec("UPDATE projects SET own_tool = 1 WHERE name = ?1", [name]);
    }
}

/// foreman 標成自己的工具、playground 沒標，開關開著。
fn world(test: &str) -> World {
    let w = World::empty(test);
    project(&w, "foreman", "https://github.com/o/foreman", true);
    project(&w, "playground", "https://github.com/o/playground", false);
    w.h.own_switch(true).unwrap();
    w
}

/// 在 `project` 開一件（新題目、沒按做到好），確認方向、示意圖、核准計畫、〔開始〕都由你按，走到在跑 `until` 或停下。
fn begin(w: &mut World, key: &'static str, project: &str, until: &str, how: &How) -> JobId {
    begin_asking(w, key, project, LOOSENED_PROMPT, until, how)
}

fn begin_asking(
    w: &mut World,
    key: &'static str,
    project: &str,
    prompt: &str,
    until: &str,
    how: &How,
) -> JobId {
    let id = w.open_with(key, key, FULL, true, |job| {
        job.snapshot = snapshot_of(FULL, prompt);
        job.project = project.to_string();
    });
    for gate in ["dir", "look", "ok", "go"] {
        go(w, id, "land", how);
        at_gate(w, id, gate);
        w.approve(id);
    }
    go(w, id, until, how);
    id
}

/// 由程式照總開關過的關卡。
fn own_passed(w: &World, id: JobId) -> Vec<String> {
    let table = now(w, id).table.unwrap();
    (w.reader.history(id).unwrap().into_iter())
        .filter_map(|h| match h.note {
            Note::OwnPassed { step } => Some(table.steps[step].id.clone()),
            _ => None,
        })
        .collect()
}

fn own_head(w: &World, id: JobId) -> Option<String> {
    let sql = "SELECT own_head FROM prs WHERE job_id = ?1";
    w.sql.query_row(sql, [id], |r| r.get(0)).unwrap()
}

fn own_off(w: &World, id: JobId) -> bool {
    let sql = "SELECT EXISTS (SELECT 1 FROM own_off WHERE job_id = ?1)";
    w.sql.query_row(sql, [id], |r| r.get(0)).unwrap()
}

fn stop(w: &World, id: JobId) -> Option<ThroughStop> {
    let r = now(w, id);
    through_stop(&w.sql, id, r.table.as_ref().unwrap(), &r.row.job).unwrap()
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

fn waits_for_press(w: &World, id: JobId) -> bool {
    let r = now(w, id);
    let state = w.reader.pr_row(id).unwrap().map(|p| p.state);
    needs_merge_press(&r.row.job.status, r.table.as_ref(), state.as_deref())
}

fn reject(w: &World, id: JobId) {
    let event = Event::Reject {
        run: w.run(id),
        note: "不要這樣".to_string(),
    };
    w.event(id, event, you(w, id));
}

/// 開關開著、foreman 標著、新題目審過答不用、檢查綠：合併那關自己過，只認那一版；改到指定的檔、檢查腳本也一樣。
/// 開關關著、playground（沒標）、沒登記的專案照停。拿掉 `pass_one` 的總開關那條這支紅。
#[test]
fn own_tools_merge_by_themselves_after_a_clean_review() {
    let mut w = world("own_pass");
    for (key, how) in [
        ("乾淨", FINE),
        (
            "改到指定的檔",
            How {
                yours: true,
                ..FINE
            },
        ),
        (
            "改到檢查腳本",
            How {
                guarded: "scripts/checks.sh",
                ..FINE
            },
        ),
    ] {
        let id = begin(&mut w, key, "foreman", "land", &how);
        running(&w, id, "land");
        assert_eq!(own_passed(&w, id), ["merge"], "{key}");
        assert_eq!(own_head(&w, id).as_deref(), Some("a1"), "{key}");
        assert_eq!(w.reader.approved_heads(id).unwrap(), ["a1"], "{key}");
        assert!(w.reader.carried_allowed(id).unwrap(), "{key}");
        // 合併那格的派工單帶的那一版（改到指定的檔時第 5 步認它）。
        assert_eq!(w.reader.own_head(id).unwrap().as_deref(), Some("a1"));
        let side = w
            .reader
            .one_read(|s| s.sides(&[id], store_common::NOW))
            .unwrap();
        assert_eq!(side[&id].merge_by(), Some("job_own"), "{key}");
    }

    // PR 換了一版（程式自己併主分支以外的）：不算那次過關的。
    let id = begin(&mut w, "換版", "foreman", "land", &FINE);
    w.exec("UPDATE prs SET head = 'b2' WHERE job_id = ?1", [id]);
    assert!(w.reader.approved_heads(id).unwrap().is_empty());

    for (key, project) in [("沒標", "playground"), ("沒登記", "vfa")] {
        let id = begin(&mut w, key, project, "land", &FINE);
        at_gate(&w, id, "merge");
        assert!(own_passed(&w, id).is_empty(), "{key}");
        assert_eq!(w.reader.own_head(id).unwrap(), None);
    }

    w.h.own_switch(false).unwrap();
    let id = begin(&mut w, "關著", "foreman", "land", &FINE);
    at_gate(&w, id, "merge");
    assert_eq!(own_head(&w, id), None);
}

/// 〔做到好〕的停下條件在總開關這條路上每一種照停（同一支 `through_stop`）：放鬆了、多做了、還沒讀的話、不是最新、
/// 別人推的、舊題目改到指定的檔或檢查腳本、舊題目答動到。
#[test]
fn every_stop_of_the_press_through_button_still_stops() {
    let mut w = world("own_stops");
    use ThroughStop::*;
    let loosened = "放鬆了：以前重畫超過 400 毫秒就擋下，合進去之後只印出時間";
    let cases: Vec<(&'static str, &str, How, ThroughStop)> = vec![
        (
            "放鬆了",
            LOOSENED_PROMPT,
            How {
                look: loosened,
                ..FINE
            },
            LookFirst(loosened.into()),
        ),
        (
            "多做了",
            LOOSENED_PROMPT,
            How {
                look: "多做了：加了一顆匯出按鈕",
                ..FINE
            },
            LookFirst("多做了：加了一顆匯出按鈕".into()),
        ),
        (
            "不是最新",
            LOOSENED_PROMPT,
            How {
                latest: false,
                ..FINE
            },
            NotLatest,
        ),
        (
            "別人推的",
            LOOSENED_PROMPT,
            How { others: 1, ..FINE },
            Others,
        ),
        (
            "舊題目改到指定的檔",
            "做一件事",
            How {
                yours: true,
                ..FINE
            },
            OnlyYou,
        ),
        (
            "舊題目改到檢查腳本",
            "做一件事",
            How {
                guarded: "scripts/checks.sh",
                ..FINE
            },
            Guarded("scripts/checks.sh".into()),
        ),
    ];
    for (key, prompt, how, want) in cases {
        let id = begin_asking(&mut w, key, "foreman", prompt, "land", &how);
        at_gate(&w, id, "merge");
        assert_eq!(stop(&w, id), Some(want), "{key}");
        assert_eq!(own_head(&w, id), None, "{key}");
    }

    // 在〔對話〕說的話還沒有 AI 讀到。
    let id = begin(&mut w, "還沒讀的話", "foreman", "ci", &FINE);
    w.you_said(id, "謝謝");
    pass(&w, id, &FINE);
    at_gate(&w, id, "merge");
    assert_eq!(stop(&w, id), Some(WordsWaiting));
}

/// 打開那一下：停在合併那關的逐件重判，沒中停下條件就過；停在核准計畫、示意圖的不動，別的專案不動，中了條件的照停。
/// 已經開著再開一次什麼都不做。回改到的工作。
#[test]
fn turning_it_on_passes_only_the_merges_already_waiting() {
    let mut w = world("own_turn_on");
    w.h.own_switch(false).unwrap();
    let merge = begin(&mut w, "停在合併", "foreman", "land", &FINE);
    at_gate(&w, merge, "merge");
    let loose = How {
        look: "放鬆了：逾時改算過",
        ..FINE
    };
    let loosened = begin(&mut w, "放鬆了", "foreman", "land", &loose);
    let other = begin(&mut w, "別的專案", "playground", "land", &FINE);
    let plan = w.open_with("停在核准計畫", "計畫", FULL, true, |job| {
        job.snapshot = snapshot_of(FULL, LOOSENED_PROMPT);
    });
    for gate in ["dir", "look"] {
        go(&w, plan, "land", &FINE);
        at_gate(&w, plan, gate);
        w.approve(plan);
    }
    go(&w, plan, "land", &FINE);
    at_gate(&w, plan, "ok");
    let mockup = w.open_with("停在示意圖", "示意圖", FULL, true, |job| {
        job.snapshot = snapshot_of(FULL, LOOSENED_PROMPT);
    });
    go(&w, mockup, "land", &FINE);
    w.approve(mockup);
    go(&w, mockup, "land", &FINE);
    at_gate(&w, mockup, "look");

    let changed = w.h.own_switch(true).unwrap();
    assert_eq!(
        changed.iter().map(|(job, _)| *job).collect::<Vec<_>>(),
        [merge]
    );
    assert_eq!(changed[0].1, now(&w, merge).row.version);
    running(&w, merge, "land");
    assert_eq!(own_passed(&w, merge), ["merge"]);
    assert_eq!(w.reader.approved_heads(merge).unwrap(), ["a1"]);
    at_gate(&w, loosened, "merge");
    at_gate(&w, other, "merge");
    at_gate(&w, plan, "ok");
    at_gate(&w, mockup, "look");
    assert!(w.h.own_switch(true).unwrap().is_empty());
}

/// 關掉那一下：總開關過了關、還在合的停下等你按，那一版與程式自己併的那版都收回；你親手按過〔合併〕的照合；
/// 合掉了的不動。回改到的工作。
#[test]
fn turning_it_off_takes_back_what_it_let_through_but_not_your_press() {
    let mut w = world("own_turn_off");
    let mine = begin(&mut w, "總開關過的", "foreman", "land", &FINE);
    let merging = w.run(mine);
    w.exec(
        "UPDATE prs SET carried_head = 'a1' WHERE job_id = ?1",
        [mine],
    );
    let merged = begin(&mut w, "合掉了", "foreman", "land", &FINE);
    w.exec(
        "UPDATE prs SET state = 'merged' WHERE job_id = ?1",
        [merged],
    );
    let pressed = begin(&mut w, "你按的", "playground", "land", &FINE);
    let seen = now(&w, pressed).row.version;
    let check = Check::Pr {
        number: 7,
        head: Some("a1".to_string()),
        approve: true,
    };
    let event = Event::Approve {
        run: w.run(pressed),
    };
    w.h.apply(Act {
        check: Some(check),
        ..Act::new(pressed, event, Actor::Web { seen })
    })
    .unwrap();
    running(&w, pressed, "land");

    let changed = w.h.own_switch(false).unwrap();
    assert_eq!(
        changed.iter().map(|(job, _)| *job).collect::<Vec<_>>(),
        [mine]
    );
    assert!(waits_for_press(&w, mine), "要給〔合併〕");
    assert_eq!(told_to_stop(&w, mine), [merging]);
    assert_eq!(own_head(&w, mine), None);
    let carried: Option<String> = w
        .sql
        .query_row(
            "SELECT carried_head FROM prs WHERE job_id = ?1",
            [mine],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(carried, None);
    assert!(w.reader.approved_heads(mine).unwrap().is_empty());
    running(&w, pressed, "land");
    assert_eq!(w.reader.approved_heads(pressed).unwrap(), ["a1"]);
    assert_eq!(own_head(&w, merged).as_deref(), Some("a1"));
    assert!(w.h.own_switch(false).unwrap().is_empty());
}

/// 關掉那一下，你親手按過同一版〔合併〕的不動：總開關過了關、正在合，你也按過那一版，關掉照合、不叫停、那一版留著。
/// 拿掉關開關那段的 `approved_head IS NOT head` 這支紅。
#[test]
fn turning_it_off_leaves_one_you_pressed_as_well() {
    let mut w = world("own_turn_off_pressed");
    let id = begin(&mut w, "兩邊都同意", "foreman", "land", &FINE);
    assert_eq!(own_head(&w, id).as_deref(), Some("a1"));
    w.exec(
        "UPDATE prs SET approved_head = 'a1', approved_at = 1 WHERE job_id = ?1",
        [id],
    );
    assert!(w.h.own_switch(false).unwrap().is_empty());
    running(&w, id, "land");
    assert_eq!(own_head(&w, id).as_deref(), Some("a1"));
    assert!(told_to_stop(&w, id).is_empty());
}

/// 在合併那關退回、按〔停〕、勾過〔檢查過了就自己合〕又取消：記成不要自己合，改完審過回到合併照停；別的專案不記。
#[test]
fn sending_back_stopping_or_unticking_keeps_it_from_merging_itself() {
    let mut w = world("own_off");
    // 別人推的提交停在合併，退回去修：改完、審過、沒別人推的也停。
    let back = begin(
        &mut w,
        "退回",
        "foreman",
        "land",
        &How { others: 1, ..FINE },
    );
    at_gate(&w, back, "merge");
    reject(&w, back);
    running(&w, back, "code");
    assert!(own_off(&w, back));
    go(&w, back, "land", &How { head: "b2", ..FINE });
    at_gate(&w, back, "merge");
    assert!(own_passed(&w, back).is_empty());

    // 開著做到好、寫程式時按〔停〕。
    let halted = w.open_with("按停", "按停", FULL, true, |job| {
        job.snapshot = snapshot_of(FULL, LOOSENED_PROMPT);
    });
    send(&w, halted, GrantWhat::Through, true);
    go(&w, halted, "land", &FINE);
    w.approve(halted);
    go(&w, halted, "review", &FINE);
    send(&w, halted, GrantWhat::Through, false);
    assert!(own_off(&w, halted));
    go(&w, halted, "land", &FINE);
    at_gate(&w, halted, "merge");

    // 勾了又取消。
    let unticked = begin(&mut w, "取消勾", "foreman", "ci", &FINE);
    send(&w, unticked, GrantWhat::Merge, true);
    send(&w, unticked, GrantWhat::Merge, false);
    assert!(own_off(&w, unticked));
    pass(&w, unticked, &FINE);
    at_gate(&w, unticked, "merge");

    // 總開關過了關、正在合的時候取消勾：停下等你按。
    let merging = begin(&mut w, "合的時候取消勾", "foreman", "land", &FINE);
    let run = w.run(merging);
    send(&w, merging, GrantWhat::Merge, true);
    send(&w, merging, GrantWhat::Merge, false);
    assert!(waits_for_press(&w, merging));
    assert_eq!(told_to_stop(&w, merging), [run]);
    assert!(w.reader.approved_heads(merging).unwrap().is_empty());

    // playground 總開關本來就管不到，不記。
    let other = begin(&mut w, "別的專案退回", "playground", "land", &FINE);
    reject(&w, other);
    assert!(!own_off(&w, other));
}

/// 總開關過了關、還在合的時候改完成條件：那一版收回、停下等你按。
#[test]
fn changing_the_criteria_takes_back_what_it_let_through() {
    let mut w = world("own_criteria");
    let id = begin(&mut w, "改完成條件", "foreman", "land", &FINE);
    let merging = w.run(id);
    let event = Event::SetCriteria {
        items: vec!["乙".to_string()],
        why: "講清楚".to_string(),
    };
    w.event(id, event, you(&w, id));
    assert!(waits_for_press(&w, id));
    assert_eq!(told_to_stop(&w, id), [merging]);
    assert_eq!(own_head(&w, id), None);
    assert!(w.reader.approved_heads(id).unwrap().is_empty());
}

/// 專案換了 repo 位置或遠端，標記自動拿掉；只換主分支不動。
#[test]
fn moving_the_project_drops_the_mark() {
    let w = world("own_move");
    project(&w, "foreman", "https://github.com/o/foreman", false);
    assert!(w.reader.own_tool("foreman").unwrap());
    project_on(
        &w,
        "foreman",
        "https://github.com/o/foreman",
        "trunk",
        false,
    );
    assert!(w.reader.own_tool("foreman").unwrap(), "只換主分支不拿掉");
    project(&w, "foreman", "https://github.com/someone/foreman", false);
    assert!(!w.reader.own_tool("foreman").unwrap());
    assert!(!w.reader.own_tool("沒登記").unwrap());
}

/// 總開關過了關之後專案換了遠端：標記拿掉，合併那格不再認那一版。用暫停讓它過關後不真的去合。
/// 拿掉 `approved_heads` 裡的 `own_covers` 這支紅。
#[test]
fn moving_the_project_after_it_passed_drops_that_version() {
    let mut w = world("own_move_passed");
    w.h.own_switch(false).unwrap();
    let id = begin(&mut w, "過了關才搬", "foreman", "land", &FINE);
    at_gate(&w, id, "merge");
    w.shelve(id, Shelf::Paused);
    w.h.own_switch(true).unwrap();
    assert_eq!(w.reader.approved_heads(id).unwrap(), ["a1"]);
    project(&w, "foreman", "https://github.com/someone/foreman", false);
    assert!(w.reader.approved_heads(id).unwrap().is_empty());
    assert_eq!(w.reader.own_head(id).unwrap(), None);
}

/// 暫停著停在合併那關的，打開開關只記過關那一版、不去合；移回本週、按〔開始〕才合那一版。
#[test]
fn a_paused_one_passes_but_waits_to_merge() {
    let mut w = world("own_paused");
    w.h.own_switch(false).unwrap();
    let id = begin(&mut w, "暫停", "foreman", "land", &FINE);
    at_gate(&w, id, "merge");
    w.shelve(id, Shelf::Paused);
    w.h.own_switch(true).unwrap();
    assert!(!is_running(&w, id), "暫停中不該開始合");
    assert_eq!(own_head(&w, id).as_deref(), Some("a1"));
    w.shelve(id, Shelf::ThisWeek);
    assert!(!is_running(&w, id));
    w.mv(id, Move::Start);
    running(&w, id, "land");
    assert_eq!(w.reader.approved_heads(id).unwrap(), ["a1"]);
}

/// 登記專案（指令、通道、編輯器裡的 AI 都走這一條）帶 `own_tool` 讀不進來：那一欄沒有寫入的路，只有資料檔改版標。
/// 登記的內容拒收不認得的欄位；有人把 `own_tool` 加進 `Project`，這支會紅。
#[test]
fn registering_a_project_cannot_mark_it_as_own_tool() {
    let p = Project {
        name: "tool".to_string(),
        path: "/work/tool".to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        ui_paths: None,
        lessons: None,
        pick: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    let mut raw = serde_json::to_value(&p).unwrap();
    serde_json::from_value::<Project>(raw.clone()).expect("沒有 own_tool 的讀得進");
    raw["own_tool"] = serde_json::Value::Bool(true);
    assert!(serde_json::from_value::<Project>(raw).is_err());
}
