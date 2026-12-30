//! 審程式時只差「檢查有沒有過」的完成條件，等檢查那格判綠時由程式回答（`engine/program/github/only_checks.rs`）：
//! 兩邊都過才算達到；一邊沒過就退回；還在跑就等；這台電腦的結果查不到、不是同一份內容就停下。
//!
//! 邊界：直接叫等檢查那格的函式，git 與假 GitHub 都是真的在跑；派工單帶的「還欠哪幾條」與「這台電腦最近一次整套」由這裡給
//! （從資料檔讀出來、結果存回去的那段在 `github_flow.rs`）。
//! 保護不到：審的 AI 說「某個檢查會跑到這個指令」是不是真的；真的 GitHub。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::BackgroundDone;
use foreman::engine::program::github::wait_ci;
use foreman::engine::program::message::{LocalRed, ProgramOutcome};
use foreman::github::fake::Ci as FakeCi;
use foreman_core::criteria::{ByChecks, Check, Judged, NamedRun, RunPlace, Verdict};
use workspace_common::no_machine::{Desk, Scene, ready};
use workspace_common::{broken, failed};

const REST: &str = "fmt 與 clippy 都跑過，結束碼 0";

/// 三條：第 1 條達到，第 2、3 條只差檢查結果；第 3 條點名的指令由 `place` 跑到。
fn waiting(place: RunPlace) -> Judged {
    let marked = |runs| Check {
        verdict: Verdict::CantTell,
        evidence: "只差檢查有沒有過，由程式去查。".to_string(),
        by_checks: Some(ByChecks {
            rest: REST.to_string(),
            runs,
        }),
    };
    let run = NamedRun {
        command: "bash scripts/checks.sh small".to_string(),
        place,
        at: "ci.yml:12".to_string(),
    };
    let met = Check {
        verdict: Verdict::Met,
        evidence: "看了 a.rs:3".to_string(),
        by_checks: None,
    };
    Judged {
        version: 1,
        checks: vec![met, marked(Vec::new()), marked(vec![run])],
    }
}

fn act_marked(
    d: &mut Desk,
    waiting: Judged,
    short: bool,
    mark: &mut dyn FnMut(&Desk, &str),
) -> BackgroundDone {
    let mut order = d.order("wait-ci", short);
    let github = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
    github.waiting = Some(waiting);
    github.no_checks_ms = Some(30);
    wait_ci::run(&order, &mut |m| {
        mark(d, m);
        Ok(())
    })
    .unwrap()
}

fn act(d: &mut Desk, place: RunPlace) -> BackgroundDone {
    act_marked(d, waiting(place), false, &mut |_, _| {})
}

/// 過了，回答的那幾條都是達到、標記留著，沒標的一字不動。回第 2、3 條的證據。
fn answered(done: BackgroundDone) -> [String; 2] {
    assert!(
        matches!(done.outcome, ProgramOutcome::Passed { .. }),
        "{:?}",
        done.outcome
    );
    let judged = done.judged.expect("沒回答");
    let was = waiting(RunPlace::Github);
    assert_eq!((judged.version, judged.checks.len()), (1, 3));
    assert_eq!(judged.checks[0], was.checks[0]);
    for c in &judged.checks[1..] {
        assert_eq!(c.verdict, Verdict::Met);
        assert!(c.by_checks.is_some(), "標記要留著，退回來時才會重問");
    }
    [1, 2].map(|k| judged.checks[k].evidence.clone())
}

#[test]
fn green_on_both_sides_is_met() {
    let (mut d, _) = ready("oc-green", &[], |_| {});
    let at = d.head()[..7].to_string();
    let done = act(&mut d, RunPlace::Github);
    let [plain, named] = answered(done);
    let seen = format!(
        "檢查全過。等自動檢查過關時的那一版（{at}）在 GitHub 全過；\
         這台電腦對同樣的內容跑過專案登記的檢查，共 312 個，過 309 個，跳過 3 個。其餘部分：{REST}。"
    );
    assert_eq!(plain, seen);
    assert_eq!(
        named,
        format!("{seen}由檢查跑到的指令：`bash scripts/checks.sh small`（GitHub，ci.yml:12）。")
    );

    // 派工單沒帶要回答的：照過，不交逐條結果。
    let order = d.order("wait-ci", false);
    let done = wait_ci::run(&order, &mut |_| Ok(())).unwrap();
    assert!(matches!(done.outcome, ProgramOutcome::Passed { .. }));
    assert_eq!(done.judged, None);
}

#[test]
fn a_red_goes_back_and_a_running_one_waits() {
    let (mut d, _) = ready("oc-red", &[], |_| {});
    let ci = |d: &Desk, ci: FakeCi| d.site.hub_set(|st| st.faults.ci_default = ci);
    let good = d.local.clone();

    // GitHub 沒過：退回，跟平常一樣。
    ci(&d, FakeCi::Red);
    let done = act(&mut d, RunPlace::Github);
    assert_eq!(done.judged, None);
    let why = failed(done.outcome);
    let opening = format!("PR #1 版本 {} 的檢查沒過：", &d.head()[..7]);
    assert!(why.starts_with(&opening), "{why}");
    assert_eq!(d.red_log().here, None, "GitHub 有紀錄可抓");

    // GitHub 綠、同樣的內容在這台電腦沒過：也退回，寫哪一個沒過。
    ci(&d, FakeCi::Green);
    d.local_red = Some(LocalRed {
        head: good.as_ref().unwrap().head.clone(),
        names: vec!["a::b".to_string()],
        re_registered: false,
    });
    d.local = None;
    let done = act(&mut d, RunPlace::Github);
    assert_eq!(done.judged, None);
    let why = failed(done.outcome);
    assert!(why.contains("在這台電腦檢查，沒過的是 a::b"), "{why}");
    let said = d.red_log().here.unwrap();
    assert!(said.contains("GitHub 那邊過了"), "{said}");

    // 還在跑：等到時限都不算達到、不說查不到。
    (d.local, d.local_red) = (good, None);
    ci(&d, FakeCi::Running);
    let done = act_marked(&mut d, waiting(RunPlace::Github), true, &mut |_, _| {});
    assert_eq!(done.judged, None);
    let why = broken(done.outcome);
    assert!(why.contains("還沒有結果"), "{why}");
    assert!(!why.contains("完成條件"), "{why}");

    // 等到一半變綠：接著回答。
    let mut looks = 0;
    let done = act_marked(&mut d, waiting(RunPlace::Github), false, &mut |d, m| {
        looks += u32::from(m == "wait-ci:viewed");
        if looks == 2 {
            ci(d, FakeCi::Green);
        }
    });
    answered(done);
    assert!(looks > 2, "沒有等：只看了 {looks} 次");
}

#[test]
fn an_older_or_unknown_local_result_stops() {
    let (mut d, first) = ready("oc-old", &[], |_| {});
    let good = d.local.clone().unwrap();
    let mut other = good.clone();
    other.head = first;
    let mut moved = good.clone();
    moved.re_registered = true;
    for (local, words) in [
        (None, "最近一次專案登記的檢查沒有過，或還沒跑過"),
        (Some(other), "跟 PR 現在這一版"),
        (Some(moved), "專案重新登記過"),
    ] {
        d.local = local;
        let done = act(&mut d, RunPlace::Github);
        assert_eq!(done.judged, None, "{words}");
        let why = broken(done.outcome);
        for part in [
            "完成條件第 2、3 條只差檢查有沒有過，但程式查不到這一版的結果：",
            words,
            "按〔送回去修〕",
            "自己在 GitHub 上合併，再按〔重試〕",
        ] {
            assert!(why.contains(part), "少了「{part}」：{why}");
        }
    }
    // 換回能用的就回答得出來：上面停下是因為那一項，不是別的。
    d.local = Some(good);
    answered(act(&mut d, RunPlace::Github));
}

/// GitHub 沒開機器、專案沒有自動檢查：照合併前的規定只看這台電腦；點名的指令說是靠 GitHub 跑的就停下。
#[test]
fn github_without_machines_follows_the_merge_rule() {
    for no_checks in [false, true] {
        let (mut d, _) = ready(&format!("oc-none-{no_checks}"), &[], |_| {});
        if no_checks {
            d.site.hub_set(|st| st.faults.ci_default = FakeCi::None);
        } else {
            d.show(&Scene::whole(&d.head()));
        }
        let done = act(&mut d, RunPlace::Github);
        assert_eq!(done.judged, None, "{no_checks}");
        let why = broken(done.outcome);
        assert!(why.starts_with("完成條件第 3 條只差"), "{no_checks}：{why}");
        assert!(why.contains("這一版 GitHub 沒有跑"), "{no_checks}：{why}");

        for evidence in answered(act(&mut d, RunPlace::Local)) {
            assert!(evidence.contains("GitHub 沒有跑"), "{evidence}");
            assert!(!evidence.contains("在 GitHub 全過"), "{evidence}");
            assert!(evidence.contains("共 312 個，過 309 個"), "{evidence}");
        }
    }
}

/// 使用者自己先在 GitHub 上合併：程式不回答、照過。之前答過「達到」、合併那格又退回來重等的，改回看不出來：那是舊的那一版。
#[test]
fn merged_on_github_first_is_not_answered_with_an_old_result() {
    let (mut d, _) = ready("oc-merged", &[], |_| {});
    let once = act(&mut d, RunPlace::Github).judged.unwrap();
    let head = d.head();
    d.site.hub_set(|st| {
        st.prs[0].state = "MERGED".to_string();
        st.prs[0].merged_head = Some(head);
    });
    let done = act(&mut d, RunPlace::Github);
    assert!(matches!(done.outcome, ProgramOutcome::Passed { .. }));
    assert_eq!(done.judged, None, "沒答過的不用交");

    let done = act_marked(&mut d, once, false, &mut |_, _| {});
    assert!(matches!(done.outcome, ProgramOutcome::Passed { .. }));
    let judged = done.judged.expect("舊的達到要收回");
    assert_eq!(judged.checks[0].verdict, Verdict::Met, "沒標的不動");
    for c in &judged.checks[1..] {
        assert_eq!(c.verdict, Verdict::CantTell);
        assert!(!c.evidence.contains("檢查全過"), "{}", c.evidence);
        assert!(c.evidence.contains("程式沒有再查"), "{}", c.evidence);
    }
}
