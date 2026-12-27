//! 等檢查那格碰到跟主分支衝突：GitHub 這時不跑檢查，等不到，所以直接交回衝突（步驟表退回實作），不管檢查是沒有、綠還是紅。
//! 直接叫那一格（`engine/program/github/wait_ci.rs`），用本機的假遠端、假 GitHub（`github/fake.rs`）、假 gitleaks。
//!
//! 保護不到：退回之後整條走完（`github_flow.rs`）；交到一半被砍（`github_crash.rs`）；真的 GitHub 有衝突時是不是真的不跑檢查。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{PrSaid, ProgramOutcome};
use foreman::github::fake::Ci as FakeCi;
use foreman::workspace::{REF_AI_HEAD, REF_MERGING, read_ref};
use workspace_common::{
    Site, act_with, assert_passed, broken, fake_gitleaks, now_ms, pr_of, sh_git, site,
};

const BRANCH: &str = "foreman/1217-1";
const MINE: &str = "pub fn a() { 1; }\n";
const THEIRS: &[u8] = b"pub fn a() { 9; }\n";

/// 改 `files`、推上去、開好 PR。
fn opened_with(name: &str, files: &[(&str, &[u8])]) -> (Site, PrSaid) {
    let s = site(name);
    s.opened(1);
    for (path, body) in files {
        std::fs::write(s.ai(1).join(path), body).unwrap();
    }
    assert_passed(s.act(1, 3, "collect-changes"));
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
    (s, kept(&pr))
}

fn opened(name: &str) -> (Site, PrSaid) {
    opened_with(name, &[("src/lib.rs", MINE.as_bytes())])
}

/// 資料檔收下之後派工單會帶的那一列。
fn kept(pr: &PrSaid) -> PrSaid {
    PrSaid {
        updated_at: Some(now_ms()),
        others: Some(pr.others.clone().unwrap_or_default()),
        ..pr.clone()
    }
}

fn wait_ci(s: &Site, pr: &PrSaid) -> ProgramOutcome {
    s.gh_act(&s.gh_order(1, 6, "wait-ci", Some(pr.clone()), &[]))
}

/// 交回的衝突：（原因, PR）。
fn conflict(o: ProgramOutcome) -> (String, PrSaid) {
    match o {
        ProgramOutcome::Conflict {
            reason,
            pr: Some(pr),
        } => (reason, pr),
        other => panic!("該交回衝突、帶著 PR：{other:?}"),
    }
}

fn shas(pr: &PrSaid) -> Vec<String> {
    let list = pr.others.clone().expect("該交回清單");
    list.into_iter().map(|c| c.sha).collect()
}

fn ai_file(s: &Site) -> String {
    std::fs::read_to_string(s.ai(1).join("src/lib.rs")).unwrap()
}

/// AI 那份沒動、沒有合到一半的記號、沒推沒合。
fn untouched(s: &Site, head: &str) {
    assert!(!ai_file(s).contains("<<<<<<<"), "{}", ai_file(s));
    let control = s.control(1);
    assert_eq!(read_ref(&control, REF_MERGING).unwrap(), None);
    assert_eq!(sh_git(&control, &["rev-parse", "HEAD"]).trim(), head);
    let calls = s.hub_state().calls;
    assert!(!calls.iter().any(|c| c.starts_with("merged ")), "{calls:?}");
}

#[test]
fn a_conflict_goes_to_the_ai_whatever_the_checks_say() {
    // 一個檢查都沒有（GitHub 真的樣子）、早就綠了、紅的、還在跑。
    for ci in [
        None,
        Some(FakeCi::Green),
        Some(FakeCi::Red),
        Some(FakeCi::Running),
    ] {
        let (s, pr) = opened(&format!("wc-kinds-{ci:?}"));
        let m = s.on_main("same", &[("src/lib.rs", Some(THEIRS))]);
        if let Some(ci) = ci {
            s.hub_set(|st| {
                st.faults.ci.insert(pr.head.clone(), ci);
            });
        }
        let (why, said) = conflict(wait_ci(&s, &pr));
        assert!(
            why.contains("src/lib.rs") && why.contains("<<<<<<<") && why.contains(&m[..7]),
            "{ci:?}：{why}"
        );
        assert_eq!((&said.head, said.state.as_str()), (&pr.head, "checking"));
        assert!(!said.carried && shas(&said).is_empty(), "{said:?}");
        let text = ai_file(&s);
        assert!(text.contains("<<<<<<< ") && text.contains(">>>>>>> "));
        let read = |name| read_ref(&s.control(1), name).unwrap();
        assert_eq!(read(REF_MERGING), Some(m));
        assert_eq!(read(REF_AI_HEAD).as_ref(), Some(&pr.head));
        assert_eq!(s.remote_branch(BRANCH).as_ref(), Some(&pr.head), "沒推");
        let calls = s.hub_state().calls;
        assert_eq!(calls, ["opened 1"], "沒合");
    }
}

/// 主分支的記號整理不了（上層被換成捷徑）：再試一樣，馬上停下，不當成 GitHub 回錯一直重試。
#[test]
fn a_main_mark_that_cannot_be_tidied_stops_at_once() {
    let (s, pr) = opened("wc-link");
    s.on_main("same", &[("src/lib.rs", Some(THEIRS))]);
    s.link_mains(1);
    let why = broken(wait_ci(&s, &pr));
    assert!(why.starts_with("主分支的記號整理不了"), "{why}");
}

#[test]
fn a_conflict_the_ai_cannot_see_stops_and_names_the_files() {
    let (s, pr) = opened_with("wc-bin", &[("logo.png", b"\x00\x02mine")]);
    s.on_main("logo", &[("logo.png", Some(b"\x00\x03main"))]);
    let why = broken(wait_ci(&s, &pr));
    assert!(
        why.contains("AI 解不了") && why.contains("logo.png"),
        "{why}"
    );
    untouched(&s, &pr.head);

    let (s, pr) = opened_with("wc-del", &[("README.md", "改過的說明\n".as_bytes())]);
    s.on_main("del", &[("README.md", None)]);
    let why = broken(wait_ci(&s, &pr));
    assert!(why.contains("README.md 一邊刪掉、一邊改了"), "{why}");
    untouched(&s, &pr.head);
}

/// GitHub 說有衝突、這台電腦算沒有（它還沒算完）：照檢查的結果走；一直沒有檢查才停，原因寫得出兩邊說的不一樣。
#[test]
fn when_github_and_this_machine_disagree_the_checks_decide() {
    for moved in [false, true] {
        let (s, pr) = opened(&format!("wc-say-{moved}"));
        if moved {
            s.on_main("news", &[("news.txt", Some(b"x\n"))]);
        }
        s.hub_set(|st| st.faults.say_conflict = 1);
        assert_eq!(pr_of(&wait_ci(&s, &pr)).state, "mergeable");
        untouched(&s, &pr.head);
    }

    // 沒有真的衝突就不交，也不在這一格先查別人的提交有沒有金鑰（那是合併那格的事，停下的話也不一樣）。
    let (s, pr) = opened("wc-say-key");
    let key = format!("{}abc123\n", fake_gitleaks::MARK);
    s.push_other_with(BRANCH, "key.txt", &key, "範例設定");
    s.hub_set(|st| st.faults.say_conflict = u32::MAX);
    assert_eq!(pr_of(&wait_ci(&s, &pr)).state, "mergeable");

    let words = "GitHub 說跟主分支衝突，這台電腦算沒有";
    for (say, told) in [(u32::MAX, true), (0, false)] {
        let (s, pr) = opened(&format!("wc-say-none-{told}"));
        // 專案有自動檢查，才是「該有卻沒有」。
        s.on_main("ci", &[(".github/workflows/ci.yml", Some(b"on: push\n"))]);
        s.hub_set(|st| {
            st.faults.say_conflict = say;
            st.faults.ci_default = FakeCi::None;
        });
        let why = broken(wait_ci(&s, &pr));
        assert!(why.contains("一個檢查都沒有"), "{why}");
        assert_eq!(why.contains(words), told, "{why}");
    }
}

/// GitHub 還在算合不合得起來：照舊看檢查，不多等。
#[test]
fn an_unknown_answer_does_not_hold_up_the_checks() {
    let (s, pr) = opened("wc-unknown");
    s.hub_set(|st| st.faults.unknown_mergeable = u32::MAX);
    assert_eq!(pr_of(&wait_ci(&s, &pr)).state, "mergeable");
}

/// 別人推的提交跟著衝突一起交回：AI 解完它就進了控制程式那份，之後算不出來。
#[test]
fn someone_elses_commit_is_handed_back_with_the_conflict() {
    let (s, pr) = opened("wc-other");
    let other = s.push_other(BRANCH, "a.txt");
    s.on_main("same", &[("src/lib.rs", Some(THEIRS))]);
    let (_, said) = conflict(wait_ci(&s, &pr));
    assert_eq!(shas(&said), std::slice::from_ref(&other));
    assert_eq!(said.head, other, "資料檔要跟著記別人推的那一版");
    // 已經記過的（清單沒變）也要帶：`head` 變了。
    assert_eq!(shas(&conflict(wait_ci(&s, &kept(&said))).1), [other]);
}

/// 有金鑰就停，不交給 AI。照停下那句做（到 GitHub 上解掉衝突、不合）之後再跑，照常等檢查、走到可以合。
#[test]
fn a_key_in_someone_elses_commit_stops_before_the_ai_gets_it() {
    let (s, pr) = opened("wc-key");
    let key = format!("{}abc123", fake_gitleaks::MARK);
    s.push_other_with(BRANCH, "key.txt", &format!("{key}\n"), "範例設定");
    s.on_main("same", &[("src/lib.rs", Some(THEIRS))]);
    let why = broken(wait_ci(&s, &pr));
    assert!(why.contains("查到金鑰") && !why.contains(&key), "{why}");
    assert!(
        why.contains("解掉衝突（先不要合）") && !why.contains("自己合"),
        "這裡叫人自己合會走不下去：{why}"
    );
    untouched(&s, &pr.head);

    let theirs = s.other_clone(BRANCH, "solve");
    sh_git(&theirs, &["fetch", "-q", "origin", "main"]);
    sh_git(
        &theirs,
        &["merge", "-q", "-X", "ours", "-m", "解掉", "FETCH_HEAD"],
    );
    sh_git(&theirs, &["push", "-q", "origin", BRANCH]);
    let said = pr_of(&wait_ci(&s, &pr));
    assert_eq!(said.state, "mergeable");
    assert_eq!(shas(&said).len(), 2, "金鑰那個與解衝突那個都列著");
}

/// 遠端已經比 GitHub 回的那一版新（剛推完）：等它換過來，不從舊的那一版交。
#[test]
fn a_newer_version_on_the_branch_is_waited_for() {
    let (s, pr) = opened("wc-lag");
    // GitHub 先看過舊的那一版，之後慢幾次才換。
    s.hub_set(|st| st.faults.ci_default = FakeCi::Running);
    let mut rounds = 0;
    let order = s.gh_order(1, 6, "wait-ci", Some(pr.clone()), &[]);
    let _ = act_with(&order, &mut |m| {
        rounds += usize::from(m == "wait-ci:viewed");
        if rounds == 2 {
            Err("夠了".into())
        } else {
            Ok(())
        }
    });
    let newer = s.push_other(BRANCH, "a.txt");
    sh_git(
        &s.control(1),
        &["fetch", "-q", "origin", &format!("refs/heads/{BRANCH}")],
    );
    s.on_main("same", &[("src/lib.rs", Some(THEIRS))]);
    s.hub_set(|st| st.faults.lag = 3);
    assert_eq!(conflict(wait_ci(&s, &pr)).1.head, newer);
}

/// 控制程式那份不在：算不了衝突，照檢查走。
#[test]
fn without_the_control_copy_the_checks_decide() {
    let (s, pr) = opened("wc-no-control");
    s.on_main("same", &[("src/lib.rs", Some(THEIRS))]);
    s.hub_set(|st| {
        st.faults.ci.insert(pr.head.clone(), FakeCi::Green);
    });
    std::fs::remove_dir_all(s.control(1)).unwrap();
    assert_passed(wait_ci(&s, &pr));
}
