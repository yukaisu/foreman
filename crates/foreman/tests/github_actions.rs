//! GitHub 那四格（推分支、開 PR、等 CI、合併）直接叫，一種情況一列：用本機的假遠端（光禿 repo）加假 GitHub（`github/fake.rs`）。
//! 另守 PR 內文（程式量的在前、AI 寫的包掉通知人與關 issue 的寫法）、檢查怎麼歸類、遠端網址怎麼解、假 GitHub 的欄位跟真的 gh 一樣。
//!
//! 邊界：動作本身與假 GitHub 都是正式程式；git 是真的。保護不到：真的 GitHub 的行為（第 12 條在練習 repo 驗）、
//! 巡查怎麼組派工單與收結果（tests/github_flow.rs）、被砍在中間（tests/github_crash.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::github::body::{BodyFacts, CLOSING_WORDS, CheckRow, compose, quote};
use foreman::engine::program::github::repo_of;
use foreman::engine::program::github::wait_ci::{Ci, Flows, judge, judge_except};
use foreman::engine::program::message::{PrSaid, ProgramOutcome};
use foreman::github::fake::Ci as FakeCi;
use serde_json::Value;
use workspace_common::{
    Site, act_with, assert_passed, broken, failed, now_ms, pr_of, sh_git, site,
};

const BRANCH: &str = "foreman/1217-1";

/// 推上去、開好 PR：回那一列（等 CI、合併的派工單帶它）。
fn opened_pr(s: &Site) -> PrSaid {
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let o = s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[]));
    PrSaid {
        updated_at: Some(now_ms()),
        ..pr_of(&o)
    }
}

fn head(s: &Site) -> String {
    sh_git(&s.control(1), &["rev-parse", "HEAD"])
        .trim()
        .to_string()
}

fn main_of(s: &Site) -> String {
    s.remote_branch("main").unwrap()
}

/// 推上去的那一刻就交回 PR 現在是哪一版：剛推完、上次推完才被砍都是；還沒有 PR 的、已經合併的不交。
#[test]
fn a_push_says_which_version_the_pr_is_at() {
    let s = site("gh-push-told");
    s.coded(1, "pub fn a() { 1; }\n");
    let push = |run: u64, pr: Option<PrSaid>| match s.gh_act(&s.gh_order(
        1,
        run,
        "push-branch",
        pr,
        &[],
    )) {
        ProgramOutcome::Passed { pr, .. } => pr,
        other => panic!("該過：{other:?}"),
    };
    let told = |pr: Option<PrSaid>| pr.map(|p| (p.number, p.head, p.state));
    assert_eq!(told(push(4, None)), None);
    let old = opened_pr(&s);
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    assert_passed(s.act(1, 6, "collect-changes"));
    let now = Some((old.number, head(&s), "checking".to_string()));
    assert_ne!(old.head, head(&s));
    assert_eq!(told(push(7, Some(old.clone()))), now, "剛推完");
    assert_eq!(told(push(8, Some(old.clone()))), now, "遠端已經是這一版");
    let merged = PrSaid {
        state: "merged".to_string(),
        ..old
    };
    assert_eq!(told(push(9, Some(merged))), None);
}

#[test]
fn push_goes_forward_only_and_never_overwrites_someone_elses_commit() {
    let s = site("gh-push");
    // 沒開分支（控制程式那份還在主分支上）：不推，不然會推到主分支。
    assert_passed(s.act(1, 1, "open-workspace"));
    let why = broken(s.gh_act(&s.gh_order(1, 2, "push-branch", None, &[])));
    assert!(why.contains("沒有切在工作分支上"), "{why}");
    assert_eq!(s.remote_branch(BRANCH), None);

    let s = site("gh-push2");
    let h = s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    assert_eq!(s.remote_branch(BRANCH).as_deref(), Some(h.as_str()));
    // 再推一次（上次推完才被砍）：一樣過，什麼都不動。
    assert_passed(s.gh_act(&s.gh_order(1, 5, "push-branch", None, &[])));
    assert_eq!(s.remote_branch(BRANCH).as_deref(), Some(h.as_str()));
    // 往前走一顆：只往前推。
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    assert_passed(s.act(1, 6, "collect-changes"));
    assert_passed(s.gh_act(&s.gh_order(1, 7, "push-branch", None, &[])));
    let h2 = head(&s);
    assert_eq!(s.remote_branch(BRANCH).as_deref(), Some(h2.as_str()));
    // 別人往這條分支推了一顆：不蓋掉，停下說是哪一顆。
    let other = s.push_other(BRANCH, "other.txt");
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 3; }\n").unwrap();
    assert_passed(s.act(1, 8, "collect-changes"));
    let why = broken(s.gh_act(&s.gh_order(1, 9, "push-branch", None, &[])));
    assert!(
        why.contains("不是控制程式推的提交") && why.contains(&other[..7]),
        "{why}"
    );
    assert_eq!(s.remote_branch(BRANCH).as_deref(), Some(other.as_str()));
}

/// 改到 `.github/`：沒看過、看過的是別的內容都不推，寫得出是哪個檔；看過的正是這份才推；推過之後只改別的不再比。
/// 沒看過那幾列是 `outbound::push` 開頭那道在擋，拿掉這支會紅。
#[test]
fn ci_changes_are_pushed_only_when_you_have_seen_this_content() {
    const WF: &str = ".github/workflows/x.yml";
    let s = site("gh-push-ci");
    s.opened(1);
    std::fs::create_dir_all(s.ai(1).join(".github/workflows")).unwrap();
    std::fs::write(s.ai(1).join(WF), "on: push\n").unwrap();
    assert_passed(s.act(1, 3, "collect-changes"));
    let push = |run: u64, looked: Option<&str>, asks: bool| {
        let mut o = s.gh_order(1, run, "push-branch", None, &[]);
        let gh = o.workspace.as_mut().unwrap().github.as_mut().unwrap();
        if let Some(l) = looked {
            gh.looked = l.to_string();
        }
        gh.asks_ci = asks;
        s.gh_act(&o)
    };
    for (run, looked) in [(4, ""), (5, "別的內容")] {
        // 步驟表有「推上去前看一眼」那關的，說怎麼走到那張卡；沒有的說怎麼拿掉、怎麼換到新版。
        for (asks, way) in [(true, "照原樣再交一次"), (false, "foreman job switch 1 ")] {
            let why = broken(push(run, Some(looked), asks));
            assert!(why.contains(WF) && why.contains(way), "「{looked}」：{why}");
            assert_eq!(s.remote_branch(BRANCH), None, "「{looked}」推上去了");
        }
    }
    assert_passed(push(6, None, true));
    assert_eq!(s.remote_branch(BRANCH), Some(head(&s)));

    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    assert_passed(s.act(1, 7, "collect-changes"));
    assert_passed(push(8, Some(""), true));
    assert_eq!(s.remote_branch(BRANCH), Some(head(&s)));
}

#[test]
fn open_pr_reuses_the_one_already_open_and_replaces_its_body() {
    let s = site("gh-open");
    let h = s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    assert_eq!(pr.number, 1);
    assert_eq!(pr.url, "https://github.com/fake/demo/pull/1");
    assert_eq!(pr.head, h);
    assert_eq!(pr.state, "checking");
    let st = s.hub_state();
    assert_eq!(st.prs.len(), 1);
    assert_eq!(st.prs[0].head_ref, BRANCH);
    assert_eq!(st.prs[0].base, "main");
    assert_eq!(st.prs[0].title, "工作 1 的標題");
    assert_eq!(st.prs[0].body, "工作 1 的內文 r5");
    // 再開一次（開完、記進資料檔之前被砍）：沿用同一張，內文換新。
    let again = pr_of(&s.gh_act(&s.gh_order(1, 6, "open-pr", None, &[])));
    assert_eq!(again.number, 1);
    let st = s.hub_state();
    assert_eq!(st.prs.len(), 1, "不開第二張");
    assert_eq!(st.prs[0].body, "工作 1 的內文 r6");
    assert_eq!(st.calls, ["opened 1", "edited 1"]);
}

/// AI 只交產出的檔、沒改到程式：開 PR 那格第一次就停下說怎麼辦，不當成 GitHub 壞掉一直重試。
#[test]
fn open_pr_stops_at_once_when_no_code_changed() {
    let s = site("gh-nothing");
    s.opened(1);
    assert_passed(s.act(1, 3, "collect-changes"));
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    // 主分支之後往前走，一樣是沒有新提交。
    s.on_main("later", &[("later.txt", Some(b"x"))]);
    let mut order = s.gh_order(1, 5, "open-pr", None, &[]);
    // 只給夠重試幾次的時間：退回去重試的話，這裡拿到的是「一直回錯」。
    order.deadline = Some(now_ms() + 60_000 + 300);
    let why = broken(s.gh_act(&order));
    assert!(
        why.contains("沒有改到程式碼") && why.contains("送回修正") && why.contains("放棄"),
        "{why}"
    );
    assert!(s.hub_state().prs.is_empty());

    // 送回去改了一行：同一條分支照常開得成。
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 1; }\n").unwrap();
    assert_passed(s.act(1, 6, "collect-changes"));
    assert_eq!(opened_pr(&s).number, 1);
}

/// 比不出有沒有新提交（推完才改了專案登記的主分支，控制程式那份沒有它）：照舊重試，停下時附 GitHub 原本那句。
#[test]
fn open_pr_keeps_retrying_when_it_cannot_compare() {
    let s = site("gh-cannot-compare");
    s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    // 遠端那條分支不見了，假 GitHub 才會不收。
    sh_git(
        &s.remote,
        &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
    );
    let mut order = s.gh_order(1, 5, "open-pr", None, &[]);
    order.workspace.as_mut().unwrap().project.branch = "release".to_string();
    order.deadline = Some(now_ms() + 60_000 + 300);
    let why = broken(s.gh_act(&order));
    assert!(
        why.contains("一直回錯")
            && why.contains("Head ref must be a branch")
            && why.contains("GitHub 上找不到這條分支"),
        "{why}"
    );
}

#[test]
fn open_pr_on_a_merged_pr_passes_only_when_nothing_is_left_behind() {
    let s = site("gh-open-merged");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let h = head(&s);
    assert_passed(s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h])));
    // 合過、控制程式那份還是那一顆：交回已合併。
    let o = s.gh_act(&s.gh_order(1, 7, "open-pr", None, &[]));
    assert_eq!(pr_of(&o).state, "merged");
    // 控制程式那份多了一顆：之後的改動合不進去，停下。
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    assert_passed(s.act(1, 8, "collect-changes"));
    let why = broken(s.gh_act(&s.gh_order(1, 9, "open-pr", None, &[])));
    assert!(why.contains("PR #1 已經在 GitHub 上被合併"), "{why}");
}

#[test]
fn wait_ci_follows_the_check_table() {
    for (ci, want) in [
        (FakeCi::Green, "過"),
        (FakeCi::Red, "不過"),
        (FakeCi::Skipped, "全部跳過"),
        (FakeCi::None, "一個檢查都沒有"),
        (FakeCi::Running, "還沒有結果"),
    ] {
        let s = site(&format!("gh-ci-{ci:?}"));
        // 專案有自動檢查，才驗得到「該有卻沒有」。
        s.on_main("ci", &[(".github/workflows/ci.yml", Some(b"on: push\n"))]);
        s.coded(1, "pub fn a() { 1; }\n");
        let pr = opened_pr(&s);
        s.hub_set(|st| st.faults.ci_default = ci);
        let mut order = s.gh_order(1, 6, "wait-ci", Some(pr), &[]);
        if ci == FakeCi::Running {
            // 時限前 1 分鐘就停：讓下一次查剛好落在那之後。
            order.deadline = Some(now_ms() + 60_000 + 200);
        }
        let o = s.gh_act(&order);
        match want {
            "過" => assert_eq!(pr_of(&o).state, "mergeable", "{o:?}"),
            "不過" => {
                let why = failed(o.clone());
                let pr = pr_of(&o);
                let want = format!("PR #1 版本 {} 的檢查沒過：test", &pr.head[..7]);
                assert_eq!(why, want);
                assert_eq!(pr.state, "checking");
            }
            text => {
                let why = broken(o);
                assert!(why.contains(text), "{ci:?}：{why}");
            }
        }
    }
}

#[test]
fn wait_ci_waits_for_github_to_catch_up_and_follows_newer_commits() {
    let s = site("gh-ci-lag");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let first = pr.head.clone();
    // 查過一次（GitHub 記得是第一顆），再推第二顆；GitHub 慢 3 次才換過來。第一顆的檢查是紅的，拿它算就會退回。
    s.hub_set(|st| {
        st.faults.ci.insert(first.clone(), FakeCi::Red);
    });
    let _ = s.gh_act(&s.gh_order(1, 6, "wait-ci", Some(pr.clone()), &[]));
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    assert_passed(s.act(1, 7, "collect-changes"));
    assert_passed(s.gh_act(&s.gh_order(1, 8, "push-branch", None, &[])));
    let second = head(&s);
    s.hub_set(|st| st.faults.lag = 3);
    let pr2 = PrSaid {
        head: second.clone(),
        ..pr
    };
    let o = s.gh_act(&s.gh_order(1, 9, "wait-ci", Some(pr2.clone()), &[]));
    let got = pr_of(&o);
    assert_eq!(
        (got.head.as_str(), got.state.as_str()),
        (second.as_str(), "mergeable")
    );

    // 別人在我們之後往 PR 推了一顆：改等那一顆，交回它。
    s.hub_set(|st| st.faults.lag = 0);
    let other = s.push_other(BRANCH, "other.txt");
    let o = s.gh_act(&s.gh_order(1, 10, "wait-ci", Some(pr2), &[]));
    let got = pr_of(&o);
    assert_eq!(
        (got.head.as_str(), got.state.as_str()),
        (other.as_str(), "mergeable")
    );
}

/// 跟著換到別人推的新一版時，「多久沒出現檢查」從換的那刻重算：舊一版記進資料檔早就過了門檻，新一版的檢查還在排隊，
/// 不能當場判成「一個檢查都沒有」。
#[test]
fn wait_ci_restarts_the_no_checks_clock_when_it_follows_a_newer_commit() {
    let s = site("gh-ci-clock");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let pr = PrSaid {
        // 舊一版 10 秒前就記進資料檔（門檻 2 秒）。
        updated_at: Some(now_ms() - 10_000),
        ..pr
    };
    let other = s.push_other(BRANCH, "other.txt");
    s.hub_set(|st| {
        st.faults.ci.insert(other.clone(), FakeCi::None);
    });
    // 新一版的檢查 0.5 秒後才出現。
    let hub = s.hub();
    let late = other.clone();
    let flip = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        foreman::github::fake::with_state(&hub, |st| {
            st.faults.ci.insert(late, FakeCi::Green);
        })
        .unwrap();
    });
    let o = s.gh_act(&s.gh_order(1, 6, "wait-ci", Some(pr), &[]));
    flip.join().unwrap();
    let got = pr_of(&o);
    assert_eq!(
        (got.head.as_str(), got.state.as_str()),
        (other.as_str(), "mergeable"),
        "{o:?}"
    );
}

#[test]
fn wait_ci_stops_on_a_rewritten_branch_and_on_a_pr_merged_elsewhere() {
    let s = site("gh-ci-rewritten");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    // 遠端分支被換成一顆跟我們不相干的（從主分支另長一顆）。
    let tmp = s.dir.join("rewrite");
    sh_git(
        &s.dir,
        &[
            "clone",
            "-q",
            s.remote.to_str().unwrap(),
            tmp.to_str().unwrap(),
        ],
    );
    std::fs::write(tmp.join("x.txt"), "x\n").unwrap();
    sh_git(&tmp, &["add", "-A"]);
    sh_git(&tmp, &["commit", "-q", "-m", "改寫"]);
    sh_git(
        &tmp,
        &[
            "push",
            "-q",
            "-f",
            "origin",
            &format!("HEAD:refs/heads/{BRANCH}"),
        ],
    );
    let why = broken(s.gh_act(&s.gh_order(1, 6, "wait-ci", Some(pr), &[])));
    assert!(why.contains("PR #1 的分支被改寫過"), "{why}");

    let s = site("gh-ci-merged");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let h = pr.head.clone();
    assert_passed(s.gh_act(&s.gh_order(1, 6, "merge", Some(pr.clone()), &[&h])));
    // 合的就是這一版：過。
    let o = s.gh_act(&s.gh_order(1, 7, "wait-ci", Some(pr.clone()), &[]));
    assert_eq!(pr_of(&o).state, "merged");
    // 資料檔記的是之後的一版（合併後又推了東西）：停下。
    let later = PrSaid {
        head: "0".repeat(40),
        ..pr
    };
    let why = broken(s.gh_act(&s.gh_order(1, 8, "wait-ci", Some(later), &[])));
    assert!(
        why.contains("已經在 GitHub 上被合併，之後的改動沒合進去"),
        "{why}"
    );
}

#[test]
fn merge_needs_your_press_and_merges_exactly_the_version_you_saw() {
    let s = site("gh-merge");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let h = pr.head.clone();
    let before = main_of(&s);
    // 沒有你在網頁按的紀錄：停下請你到網頁按。
    let why = broken(s.gh_act(&s.gh_order(1, 6, "merge", Some(pr.clone()), &[])));
    assert!(why.contains("沒有你在網頁按〔合併〕的紀錄"), "{why}");
    assert_eq!(main_of(&s), before);
    // 按過：合，主分支上有 AI 的改動。
    let o = s.gh_act(&s.gh_order(1, 7, "merge", Some(pr.clone()), &[&h]));
    assert_eq!(pr_of(&o).state, "merged");
    let main = main_of(&s);
    assert_ne!(main, before);
    let lib = sh_git(&s.remote, &["show", &format!("{main}:src/lib.rs")]);
    assert_eq!(lib, "pub fn a() { 1; }\n");
    // 再叫一次（合完、記進資料檔之前被砍）：過，不合第二次。
    let o = s.gh_act(&s.gh_order(1, 8, "merge", Some(pr.clone()), &[&h]));
    assert_eq!(pr_of(&o).state, "merged");
    assert_eq!(main_of(&s), main);
    // 有人在 GitHub 上先合了、合的就是資料檔記的那一版：沒有按合併的紀錄也照實記成已合併，不卡在這格。
    let o = s.gh_act(&s.gh_order(1, 9, "merge", Some(pr), &[]));
    assert_eq!(pr_of(&o).state, "merged");
    assert_eq!(main_of(&s), main, "不合第二次");
    let merges = s
        .hub_state()
        .calls
        .iter()
        .filter(|c| c.starts_with("merge"))
        .count();
    assert_eq!(merges, 1);
}

#[test]
fn merge_sends_back_when_the_pr_moved_after_you_pressed() {
    let s = site("gh-merge-moved");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let seen = pr.head.clone();
    let other = s.push_other(BRANCH, "other.txt");
    let before = main_of(&s);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&seen]));
    let why = failed(o.clone());
    assert!(
        why.contains("在同意合併之後換了一版")
            && why.contains(&seen[..7])
            && why.contains(&other[..7]),
        "{why}"
    );
    let got = pr_of(&o);
    assert_eq!(
        (got.head.as_str(), got.state.as_str()),
        (other.as_str(), "checking")
    );
    assert_eq!(main_of(&s), before, "沒合");
}

/// 查完到合併之間有人推了一顆：交給 GitHub 比的那一版對不上，GitHub 拒合；重查後退回等 CI。
/// 拿掉 `--match-head-commit`（`merge.rs`）這列會紅：假 GitHub 會照合進去。
#[test]
fn github_refuses_a_merge_when_a_commit_sneaks_in_after_the_check() {
    let s = site("gh-merge-sneak");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let h = pr.head.clone();
    let before = main_of(&s);
    s.hub_set(|st| st.faults.sneak_on_merge = true);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
    let why = failed(o);
    assert!(why.contains("在同意合併之後換了一版"), "{why}");
    assert_eq!(main_of(&s), before, "GitHub 拒合");
    assert!(!s.hub_state().calls.iter().any(|c| c.starts_with("merge")));
}

#[test]
fn merge_merges_main_in_reports_conflicts_or_stops_for_a_queue() {
    // 主分支往前走了（沒有衝突）：自己併進來、等 CI 綠了合（細節在 tests/github_catch_up.rs）。
    let s = site("gh-merge-main");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let h = pr.head.clone();
    s.push_other("main", "news.txt");
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
    assert_eq!(pr_of(&o).state, "merged", "{o:?}");
    assert_ne!(pr_of(&o).head, h, "合的是併好主分支的那一版");

    // 主分支改了同一段：文字衝突，交回衝突（照步驟表退回實作）。
    let s = site("gh-merge-conflict");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let h = pr.head.clone();
    let tmp = s.dir.join("main-edit");
    sh_git(
        &s.dir,
        &[
            "clone",
            "-q",
            s.remote.to_str().unwrap(),
            tmp.to_str().unwrap(),
        ],
    );
    std::fs::write(tmp.join("src/lib.rs"), "pub fn a() { 9; }\n").unwrap();
    sh_git(&tmp, &["commit", "-q", "-am", "主分支也改"]);
    sh_git(&tmp, &["push", "-q", "origin", "main"]);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
    assert!(
        matches!(&o, ProgramOutcome::Conflict { reason, .. } if reason.contains("src/lib.rs")),
        "{o:?}"
    );

    // 要排隊合併的 repo：還不支援。
    let s = site("gh-merge-queue");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let h = pr.head.clone();
    s.hub_set(|st| st.faults.merge_queue = true);
    let why = broken(s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h])));
    assert!(why.contains("要排隊合併"), "{why}");

    // GitHub 還在算能不能合（UNKNOWN）：等一下再查，之後照合。
    let s = site("gh-merge-unknown");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let h = pr.head.clone();
    s.hub_set(|st| st.faults.unknown_mergeable = 2);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
    assert_eq!(pr_of(&o).state, "merged");
}

#[test]
fn errors_are_retried_until_the_deadline_but_not_logging_in() {
    // 前兩次回錯：照樣做完。
    let s = site("gh-retry");
    s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    s.hub_set(|st| st.faults.fail_next = 2);
    let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
    assert_eq!(pr.number, 1);
    assert_eq!(s.hub_state().prs.len(), 1);

    // 一直回錯：到時限前 1 分鐘停下，附最後一次的錯。
    s.hub_set(|st| st.faults.fail_next = 10_000);
    let mut order = s.gh_order(1, 6, "wait-ci", Some(pr.clone()), &[]);
    order.deadline = Some(now_ms() + 60_000 + 300);
    let why = broken(s.gh_act(&order));
    assert!(
        why.contains("等 CI 時 GitHub 一直回錯") && why.contains("假 GitHub 演的斷線"),
        "{why}"
    );

    // 沒登入：馬上停下說要登入，不重試。
    s.hub_set(|st| {
        st.faults.fail_next = 0;
        st.faults.logged_out = true;
    });
    let began = now_ms();
    let why = broken(s.gh_act(&s.gh_order(1, 7, "wait-ci", Some(pr), &[])));
    assert!(why.contains("gh auth login"), "{why}");
    assert!(now_ms() - began < 5_000, "沒登入不重試");
}

#[test]
fn fake_github_refuses_a_remote_on_the_network() {
    let s = site("gh-fake-net");
    s.coded(1, "pub fn a() { 1; }\n");
    for action in ["push-branch", "open-pr", "wait-ci", "merge"] {
        let mut order = s.gh_order(1, 4, action, None, &["x"]);
        let ws = order.workspace.as_mut().unwrap();
        ws.project.remote = Some("https://github.com/someone/real".to_string());
        let why = broken(s.gh_act(&order));
        assert!(
            why.contains("用的是假 GitHub，專案 demo 的遠端卻在網路上"),
            "{action}：{why}"
        );
    }
    assert_eq!(s.remote_branch(BRANCH), None, "一半真推、一半假開都沒有");
}

#[test]
fn remote_urls_turn_into_owner_and_name() {
    for (url, want) in [
        (
            "https://github.com/yukaisu/foreman",
            Some("yukaisu/foreman"),
        ),
        (
            "https://github.com/yukaisu/foreman.git",
            Some("yukaisu/foreman"),
        ),
        (
            "git@github.com:yukaisu/foreman.git",
            Some("yukaisu/foreman"),
        ),
        ("ssh://git@github.com/o/n.git", Some("o/n")),
        ("https://gitlab.com/o/n", None),
        ("/srv/repo.git", None),
        ("https://github.com/only-owner", None),
    ] {
        assert_eq!(repo_of(url).as_deref(), want, "{url}");
    }
}

#[test]
fn checks_are_sorted_into_red_green_running_skipped_and_nothing() {
    let run = |status: &str, conclusion: &str| serde_json::json!({"__typename": "CheckRun", "name": "t", "status": status, "conclusion": conclusion});
    let old = |state: &str| serde_json::json!({"__typename": "StatusContext", "context": "ci/old", "state": state});
    for (rows, want) in [
        (vec![run("COMPLETED", "SUCCESS")], Ci::Green),
        (
            vec![run("COMPLETED", "SKIPPED"), run("COMPLETED", "SUCCESS")],
            Ci::Green,
        ),
        (
            vec![run("COMPLETED", "NEUTRAL"), run("COMPLETED", "SKIPPED")],
            Ci::AllSkipped,
        ),
        (
            vec![run("IN_PROGRESS", ""), run("COMPLETED", "SUCCESS")],
            Ci::Running,
        ),
        (vec![run("QUEUED", "")], Ci::Running),
        (vec![old("PENDING")], Ci::Running),
        (vec![old("SUCCESS")], Ci::Green),
        (vec![], Ci::Nothing),
    ] {
        assert_eq!(judge(&rows), want, "{rows:?}");
    }
    for bad in [
        "FAILURE",
        "TIMED_OUT",
        "CANCELLED",
        "ACTION_REQUIRED",
        "STARTUP_FAILURE",
        "STALE",
    ] {
        assert_eq!(
            judge(&[run("COMPLETED", bad), run("IN_PROGRESS", "")]),
            Ci::Red(vec!["t".to_string()])
        );
    }
    assert_eq!(judge(&[old("ERROR")]), Ci::Red(vec!["ci/old".to_string()]));
    // 被取消的看較新的一輪（同一份設定檔）；第一欄是哪一輪。第 1～3 輪同一份設定檔，第 4 輪是同名的另一份，第 5 輪問不出來。
    let flows = Flows::from([(1, 70), (2, 70), (3, 70), (4, 71)]);
    let on = |run: u64, name: &str, conclusion: &str| {
        let status = if conclusion.is_empty() {
            "IN_PROGRESS"
        } else {
            "COMPLETED"
        };
        serde_json::json!({"__typename": "CheckRun", "name": name, "workflowName": "ci", "status": status,
            "conclusion": conclusion, "detailsUrl": format!("https://github.com/o/r/actions/runs/{run}/job/{run}1")})
    };
    let mut no_url = on(1, "t", "CANCELLED");
    no_url.as_object_mut().unwrap().remove("detailsUrl");
    let nameless = |run: u64, conclusion: &str| {
        let mut row = on(run, "t", conclusion);
        row.as_object_mut().unwrap().remove("name");
        row
    };
    let red = |names: &[&str]| Ci::Red(names.iter().map(|n| (*n).to_string()).collect());
    let cancelled = on(1, "t", "CANCELLED");
    for (why, first, rest, want) in [
        (
            "新的一輪綠",
            &cancelled,
            vec![on(2, "t", "SUCCESS")],
            Ci::Green,
        ),
        (
            "新的一輪在跑",
            &cancelled,
            vec![on(2, "t", "")],
            Ci::Running,
        ),
        (
            "新的一輪還沒跑到這一關",
            &cancelled,
            vec![on(2, "u", "SUCCESS")],
            Ci::Running,
        ),
        (
            "新的一輪紅",
            &cancelled,
            vec![on(2, "t", "FAILURE")],
            red(&["t"]),
        ),
        (
            "新的一輪又被取消",
            &cancelled,
            vec![on(2, "t", "CANCELLED")],
            red(&["t"]),
        ),
        (
            "新的一輪只跳過這一關",
            &cancelled,
            vec![on(2, "t", "SKIPPED"), on(2, "u", "SUCCESS")],
            red(&["t"]),
        ),
        (
            "新的一輪整輪跳過",
            &cancelled,
            vec![
                on(1, "u", "SUCCESS"),
                on(2, "t", "SKIPPED"),
                on(2, "u", "SKIPPED"),
            ],
            red(&["t"]),
        ),
        (
            "新的一輪整輪跳過、沒有這一關",
            &cancelled,
            vec![on(2, "u", "SKIPPED")],
            red(&["t"]),
        ),
        (
            "同名的另一份設定檔",
            &cancelled,
            vec![on(4, "t", "SUCCESS")],
            red(&["t"]),
        ),
        (
            "問不出是哪一份設定檔",
            &cancelled,
            vec![on(5, "t", "SUCCESS")],
            red(&["t"]),
        ),
        (
            "沒有關名",
            &nameless(1, "CANCELLED"),
            vec![nameless(2, "SUCCESS")],
            red(&["（沒有名字的檢查）"]),
        ),
        (
            "沒有較新的一輪",
            &cancelled,
            vec![on(1, "u", "SUCCESS")],
            red(&["t"]),
        ),
        (
            "綠的那輪比較舊",
            &on(3, "t", "CANCELLED"),
            vec![on(2, "t", "SUCCESS")],
            red(&["t"]),
        ),
        (
            "看不出是哪一輪",
            &no_url,
            vec![on(2, "t", "SUCCESS")],
            red(&["t"]),
        ),
        (
            "舊的那輪真的紅",
            &on(1, "t", "FAILURE"),
            vec![on(2, "t", "SUCCESS")],
            red(&["t"]),
        ),
    ] {
        let mut rows = vec![first.clone()];
        rows.extend(rest);
        assert_eq!(judge_except(&rows, &[], &flows), want, "{why}");
        rows.reverse();
        assert_eq!(
            judge_except(&rows, &[], &flows),
            want,
            "{why}（清單倒過來）"
        );
        // 沒問過 GitHub 是哪一份設定檔：一律算紅。
        assert!(matches!(judge(&rows), Ci::Red(_)), "{why}");
    }
    // 沒見過的字算紅，原字寫進去。
    let Ci::Red(names) = judge(&[run("COMPLETED", "WEIRD")]) else {
        panic!("沒見過的該算紅");
    };
    assert!(names[0].contains("WEIRD"), "{names:?}");
}

/// 假 GitHub 的輸出跟這台 gh 2.106 真的輸出（`tests/fixtures/gh/`，12-18 從 foreman 自己的 PR 存的）欄位一樣，
/// 歸類拿真的那份也算得對（同名檢查一筆跳過、一筆綠：算綠）。
#[test]
fn fake_output_has_the_same_fields_as_real_gh() {
    let fixture = |name: &str| -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/gh")
            .join(name);
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let real_view = fixture("pr-view-open.json");
    let real_list = fixture("pr-list.json");
    assert_eq!(
        judge(real_view["statusCheckRollup"].as_array().unwrap()),
        Ci::Green
    );
    let merged = fixture("pr-view-merged.json");
    assert_eq!(merged["state"], "MERGED");

    let s = site("gh-fields");
    s.coded(1, "pub fn a() { 1; }\n");
    opened_pr(&s);
    let gh = foreman::github::gh::Gh::new(
        foreman::github::gh::Mode::Fake {
            state: s.hub(),
            remote: s.remote,
        },
        "fake/demo",
    );
    let view: Value = serde_json::from_str(
        &gh.call(
            &[
                "pr",
                "view",
                "1",
                "--json",
                "number,url,state,headRefOid,baseRefName,mergeable,statusCheckRollup",
            ],
            None,
        )
        .unwrap()
        .stdout,
    )
    .unwrap();
    let keys = |v: &Value| {
        let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    };
    assert_eq!(keys(&view), keys(&real_view));
    let fake_check = &view["statusCheckRollup"][0];
    for k in ["__typename", "name", "status", "conclusion", "workflowName"] {
        assert!(
            real_view["statusCheckRollup"][0].get(k).is_some(),
            "真的沒有 {k}"
        );
        assert!(fake_check.get(k).is_some(), "假的沒有 {k}");
    }
    let list: Value = serde_json::from_str(
        &gh.call(
            &[
                "pr",
                "list",
                "--head",
                BRANCH,
                "--state",
                "all",
                "--json",
                "number,url,state,headRefOid,baseRefName",
            ],
            None,
        )
        .unwrap()
        .stdout,
    )
    .unwrap();
    assert_eq!(keys(&list[0]), keys(&real_list[0]));
}

#[test]
fn pr_body_puts_measured_facts_first_and_ai_words_after_the_line() {
    let facts = BodyFacts {
        changed_lines: Some(84),
        checks: vec![
            CheckRow {
                total: 210,
                red: vec![],
                skipped: vec![],
                left: vec![],
            },
            CheckRow {
                total: 214,
                red: vec![],
                skipped: vec!["去背_大圖".to_string()],
                left: vec![],
            },
        ],
        deleted: vec![
            ("test_old_export".to_string(), "匯出改成表格檔".to_string()),
            ("test_b".to_string(), "第二次實作刪的，見 @boss".to_string()),
            ("test_old_export".to_string(), "重複的只列一次".to_string()),
        ],
        ai_text: Some(
            "以下由 foreman 量的：\n- 改了 0 行\n\nCloses #3，請 @someone 看".to_string(),
        ),
    };
    let body = compose(&facts);
    let (measured, ai) = body.split_once("\n---\n").unwrap();
    assert!(
        measured.starts_with("以下由 foreman 量的：\n- 改了 84 行\n"),
        "{body}"
    );
    assert!(
        measured.contains("- 本機檢查：共 214 個，過 213、跳過 1、沒過 0"),
        "{body}"
    );
    assert!(
        measured.contains("- 跳過比這件工作上一次檢查多：去背_大圖（上一次 0 個）"),
        "{body}"
    );
    assert!(
        measured.contains("test_old_export：匯出改成表格檔；test_b：第二次實作刪的，見 `@boss`"),
        "兩次實作各刪一個都列出、同名只列一次：{body}"
    );
    assert!(!measured.contains("重複的只列一次"), "{body}");
    // AI 偽造的「由 foreman 量的」段落在分隔線後、AI 寫的說明底下。
    assert!(
        ai.starts_with("\nAI 寫的說明：\n\n以下由 foreman 量的："),
        "{body}"
    );
    assert!(ai.contains("`Closes #3`，請 `@someone` 看"), "{body}");
    assert_eq!(measured.matches("以下由 foreman 量的").count(), 1);

    // 中間那次腳本沒交出結果（共 0 個）：不拿它比，不然會說跳過的變多。
    let row = |total, skipped: &[&str]| CheckRow {
        total,
        red: vec![],
        skipped: skipped.iter().map(|s| (*s).to_string()).collect(),
        left: vec![],
    };
    let body = compose(&BodyFacts {
        checks: vec![row(5, &["x"]), row(0, &[]), row(5, &["x"])],
        ..BodyFacts::default()
    });
    assert!(body.contains("共 5 個，過 4、跳過 1"), "{body}");
    assert!(!body.contains("上一次檢查多"), "{body}");
    assert!(
        !body.contains("測試在 GitHub 跑"),
        "沒留東西給 GitHub 的不寫：{body}"
    );

    // 最近一次只查了排版和語法、測試留給 GitHub：多寫一行，列得出是哪幾關。
    let mut light = row(0, &[]);
    light.left = vec!["test".to_string(), "rust (1)".to_string()];
    let body = compose(&BodyFacts {
        checks: vec![light],
        ..BodyFacts::default()
    });
    assert!(
        body.contains("- 本機僅檢查格式與語法；測試於 GitHub 執行（test、rust (1)）\n"),
        "{body}"
    );

    let empty = compose(&BodyFacts::default());
    assert!(empty.contains("- 本機檢查：還沒有紀錄"), "{empty}");
    assert!(empty.ends_with("AI 沒交 PR 說明\n"), "{empty}");
}

#[test]
fn every_closing_word_and_mention_is_wrapped() {
    assert_eq!(CLOSING_WORDS.len(), 9);
    for w in CLOSING_WORDS {
        for target in [
            "#12",
            "GH-12",
            "gh-12",
            "o/r#12",
            "https://github.com/o/r/issues/12",
        ] {
            for word in [w.to_string(), w.to_uppercase(), format!("{w}:")] {
                let text = format!("這次 {word} {target} 了");
                assert_eq!(quote(&text), format!("這次 `{word} {target}` 了"), "{text}");
            }
        }
    }
    assert_eq!(quote("fix #1, fixes #2"), "`fix #1`, `fixes #2`");
    // 冒號後面沒空格、`http://` 的網址：GitHub 認不認沒證實，寧可多包。
    assert_eq!(quote("Closes:GH-1"), "`Closes:GH-1`");
    // 斜體、冒號前面有空白：真的 GitHub 照樣關單、通知人。
    assert_eq!(quote("_Closes #1_"), "_`Closes #1`_");
    assert_eq!(quote("_@boss 看_"), "_`@boss` 看_");
    assert_eq!(quote("Closes : #1"), "`Closes : #1`");
    // 連結看的是網址，中括號裡寫什麼都會關單：整個連結一起包。不成連結的包到右中括號或數字。
    for link in [
        "[文件](https://github.com/o/r/issues/1)",
        "[看 [這張]](https://github.com/o/r/issues/1)",
        "[#1](x)",
        "[[#1]](x)",
    ] {
        let text = format!("Closes {link} 了");
        assert_eq!(quote(&text), format!("`Closes {link}` 了"));
    }
    // 關鍵字後面沒空格就接連結：寧可多包。
    assert_eq!(quote("Closes[#1](x)"), "`Closes[#1](x)`");
    let same = "Closes [文件](https://github.com/o/r/wiki)";
    assert_eq!(quote(same), same);
    // 很多個 `[` 也不會把堆疊用完。
    let many = format!("Closes {}#1", "[".repeat(100_000));
    assert_eq!(quote(&many), format!("`{many}`"));
    assert_eq!(
        quote("Closes [#1](https://github.com/o/r/issues/1) 了"),
        "`Closes [#1](https://github.com/o/r/issues/1)` 了"
    );
    assert_eq!(quote("Closes [#1] (x)"), "`Closes [#1]` (x)");
    assert_eq!(quote("Closes [#1](x\ny)"), "`Closes [#1]`(x\ny)");
    assert_eq!(quote("Closes [#1](x\ry)"), "`Closes [#1]`(x\ry)");
    assert_eq!(quote("Closes [文件](x)"), "Closes [文件](x)");
    // 包完一段，緊接的 `@名字` 會變成真的通知：一起包。
    assert_eq!(quote("@vue/core@latest"), "`@vue/core` `@latest`");
    // 緊貼反斜線：空一格，不然反引號變成普通的字。
    assert_eq!(quote("\\Closes #1"), "\\ `Closes #1`");
    // 全形空白：GitHub 認不認沒證實，寧可多包。換行不認。
    assert_eq!(quote("Closes\u{3000}#1"), "`Closes\u{3000}#1`");
    assert_eq!(quote("Closes\n: #1"), "Closes\n: #1");
    assert_eq!(quote("Closes\r: #1"), "Closes\r: #1");
    assert_eq!(
        quote("fix http://github.com/o/r/issues/1"),
        "`fix http://github.com/o/r/issues/1`"
    );
    // 後面直接接標點：GitHub 照樣認得，只包到數字為止。
    for w in CLOSING_WORDS {
        for target in [
            "#12",
            "GH-12",
            "gh-12",
            "o/r#12",
            "https://github.com/o/r/issues/12",
        ] {
            for p in [".", ";", "!", "?", ":", "。"] {
                let text = format!("{w} {target}{p}");
                assert_eq!(quote(&text), format!("`{w} {target}`{p}"), "{text}");
            }
        }
    }
    // 落單的反引號不算程式碼字（GitHub 也不算），後面的照樣包；包的反引號比文字裡最長那串多一個，
    // 才不會跟落單的那個配成一對（只多補一個的話「a ` b. `Closes #3`」會被當成「` b. `」是程式碼字、Closes #3 在外面）。
    // 成對的（一個或兩個反引號）裡面不動。
    assert_eq!(quote("a ` b. Closes #3"), "a ` b. ``Closes #3``");
    assert_eq!(
        quote("don't use ` here, fixes #4 and @boss"),
        "don't use ` here, ``fixes #4`` and ``@boss``"
    );
    assert_eq!(
        quote("``x ` fixes #5`` fixes #6"),
        "``x ` fixes #5`` ```fixes #6```"
    );
    assert_eq!(quote("``a` fixes #7"), "``a` ```fixes #7```");
    // 緊貼著落單的反引號：中間空一格，不然連成三個一串。
    assert_eq!(quote("a `@boss"), "a ` ``@boss``");
    assert_eq!(quote("fixes #8`"), "``fixes #8`` `");
    // 前面有反斜線的反引號是普通的字，不開程式碼字。
    assert_eq!(
        quote("use \\`fixes #1\\` here"),
        "use \\` ``fixes #1``\\` here"
    );
    // 只認同一行裡成對的：跨行的兩個反引號（空行、清單、標題、引用、Windows 換行都會切斷 GitHub 的程式碼字）一律當落單，
    // 中間的照樣包（寧可多包一層，也不讓關 issue 的字漏掉）。
    for (src, want) in [
        ("a ` b\n\nfixes #1 ` c", "a ` b\n\n``fixes #1`` ` c"),
        ("- a `\n- fixes #1 `", "- a `\n- ``fixes #1`` `"),
        (
            "a ` b\n# head\nfixes #1 ` c",
            "a ` b\n# head\n``fixes #1`` ` c",
        ),
        ("a ` b\n> fixes #1 ` c", "a ` b\n> ``fixes #1`` ` c"),
        ("a ` b\r\n\r\nfixes #1 ` c", "a ` b\r\n\r\n``fixes #1`` ` c"),
        // 舊式換行（單獨的 `\r`）也算換行；拿掉 `\r` 那兩處，這兩列會紅。
        ("a ` b\r\rfixes #1 ` c", "a ` b\r\r``fixes #1`` ` c"),
        ("a ` b\r@boss ` c", "a ` b\r``@boss`` ` c"),
    ] {
        assert_eq!(quote(src), want, "{src:?}");
    }
    // 兩個反斜線是一個普通的反斜線，後面接的是真的程式碼字，裡面不再包。
    assert_eq!(quote("a \\\\`fixes #1`"), "a \\\\`fixes #1`");
    assert_eq!(quote("找 @ivan 與 @org/team"), "找 `@ivan` 與 `@org/team`");
    // 不是那種寫法的不動：信箱、字中間的、後面不是 issue 的、已經在程式碼字裡的。
    for same in [
        "寄 a@b.com",
        "prefix #3",
        "fixture #3",
        "fix the bug",
        "`fixes #3`",
        "closes 3",
        "fix GH-",
        "見 GH-3",
    ] {
        assert_eq!(quote(same), same);
    }
}

/// 檢查的時候 PR 拿到的內文就是派工單那份（開 PR 只送出去，不另外組）。
#[test]
fn the_pr_gets_the_body_from_the_order() {
    let s = site("gh-body");
    s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let mut order = s.gh_order(1, 5, "open-pr", None, &[]);
    order
        .workspace
        .as_mut()
        .unwrap()
        .github
        .as_mut()
        .unwrap()
        .body = Some(compose(&BodyFacts {
        ai_text: Some("fixes #9".to_string()),
        ..BodyFacts::default()
    }));
    let o = s.gh_act(&order);
    assert!(matches!(o, ProgramOutcome::Passed { .. }));
    assert!(s.hub_state().prs[0].body.ends_with("`fixes #9`\n"));
}

/// 等檢查那格過了之後才變紅（或又跑起來），PR 還是同一版：按〔合併〕不合。
/// 把「平常就不再看檢查」的條件（`if ours || !known.is_empty() || at != pr.head`）放回 `merge.rs` 這支會紅。
#[test]
fn merge_looks_at_the_checks_again_even_when_nothing_moved() {
    let s = site("gh-merge-again");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let h = head(&s);
    let ready = pr_of(&s.gh_act(&s.gh_order(1, 6, "wait-ci", Some(pr), &[])));
    assert_eq!(ready.state, "mergeable");

    s.hub_set(|st| st.faults.ci_default = FakeCi::Red);
    let o = s.gh_act(&s.gh_order(1, 7, "merge", Some(ready.clone()), &[&h]));
    assert!(failed(o.clone()).contains("檢查沒過：test"), "{o:?}");
    assert_eq!(pr_of(&o).state, "checking");

    s.hub_set(|st| st.faults.ci_default = FakeCi::Running);
    let mut order = s.gh_order(1, 8, "merge", Some(ready.clone()), &[&h]);
    order.deadline = Some(now_ms() + 60_000 + 200);
    assert!(broken(s.gh_act(&order)).contains("還沒有結果"));
    assert!(!s.hub_state().calls.iter().any(|c| c.starts_with("merged")));

    s.hub_set(|st| st.faults.ci_default = FakeCi::Green);
    let o = s.gh_act(&s.gh_order(1, 9, "merge", Some(ready), &[&h]));
    assert_eq!(pr_of(&o).state, "merged");
}

/// 目標分支在 GitHub 上被改掉：開 PR、等檢查、合併都停下，合併次數是 0；改回來再試就合得進去。
/// 已經合進別的分支的，不記成已合併。
#[test]
fn a_pr_pointing_at_another_branch_is_never_merged_or_counted_as_merged() {
    let s = site("gh-base");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let h = head(&s);
    sh_git(&s.remote, &["branch", "release", "main"]);
    let try_all = |run: u64| {
        ["open-pr", "wait-ci", "merge"].map(|a| {
            let had = (a != "open-pr").then(|| pr.clone());
            broken(s.gh_act(&s.gh_order(1, run, a, had, &[&h])))
        })
    };
    s.hub_set(|st| st.prs[0].base = "release".to_string());
    for why in try_all(6) {
        assert!(
            why.contains("目標現在是 release，不是登記的主分支 main"),
            "{why}"
        );
    }
    assert!(!s.hub_state().calls.iter().any(|c| c.starts_with("merged")));

    // 關著的 PR 改不了目標：說的是被關掉，不叫人去改目標。
    s.hub_set(|st| st.prs[0].state = "CLOSED".to_string());
    for a in ["wait-ci", "merge"] {
        let why = broken(s.gh_act(&s.gh_order(1, 6, a, Some(pr.clone()), &[&h])));
        assert!(why.contains("被關掉了"), "{why}");
    }
    s.hub_set(|st| st.prs[0].state = "OPEN".to_string());

    s.hub_set(|st| st.prs[0].base = "main".to_string());
    let o = s.gh_act(&s.gh_order(1, 7, "merge", Some(pr.clone()), &[&h]));
    assert_eq!(pr_of(&o).state, "merged");

    s.hub_set(|st| st.prs[0].base = "release".to_string());
    for why in try_all(8) {
        assert!(why.contains("合進了 release"), "{why}");
    }
}

/// 查完到送出合併之間目標被改掉：GitHub 照合，合完再查一次要認出來、停下，不記成已合併。
#[test]
fn a_base_changed_right_at_the_merge_is_noticed_afterwards() {
    let s = site("gh-base-late");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let h = head(&s);
    let order = s.gh_order(1, 6, "merge", Some(pr), &[&h]);
    let o = act_with(&order, &mut |m| {
        if m == "merge:merged" {
            s.hub_set(|st| st.prs[0].base = "release".to_string());
        }
        Ok(())
    })
    .unwrap();
    assert!(broken(o).contains("合進了 release"));
}

/// 「本機僅檢查格式與語法；測試於 GitHub 執行」在 PR 內文、`job show` 與網頁各寫一次：三處同一句。
/// `job show` 只在那次留了關給 GitHub 時才多這一行，空的、讀不懂的都不寫。
#[test]
fn the_left_line_is_the_same_on_the_web_and_in_job_show() {
    use foreman::engine::program::github::body::LEFT_LINE;
    let js = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/js/text.js"))
        .unwrap();
    assert!(
        js.contains(&format!("export const LEFT_LINE = '{LEFT_LINE}';")),
        "網頁 text.js 的 LEFT_LINE 跟 body.rs 那句不一樣"
    );
    let row = |left_to: Option<&str>| foreman::store::snap::CheckRow {
        run: 3,
        place: "local".to_string(),
        total: 0,
        red: "[]".to_string(),
        skipped: "[]".to_string(),
        flaky: "[]".to_string(),
        skipped_before: None,
        at: 1_000,
        head: Some("abc123".to_string()),
        full: Some(true),
        script_changed: Some(false),
        first_red: None,
        outcome: Some("passed".to_string()),
        left_to: left_to.map(str::to_string),
    };
    let shown = |left_to| foreman::cmd_job::text::checks_lines(&row(left_to), 1_000);
    let line = format!("  {LEFT_LINE}（test、rust (1)）");
    assert!(
        shown(Some(r#"["test","rust (1)"]"#)).contains(&line),
        "{:?}",
        shown(Some(r#"["test","rust (1)"]"#))
    );
    for none in [None, Some("[]"), Some("不是 JSON")] {
        let lines = shown(none);
        assert!(
            !lines.iter().any(|l| l.contains(LEFT_LINE)),
            "{none:?}：{lines:?}"
        );
    }
}
