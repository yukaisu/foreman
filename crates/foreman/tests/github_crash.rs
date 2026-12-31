//! 推分支、開 PR、等 CI、合併在任何兩個小步驟中間被砍，換一個執行編號重來，結果跟沒被砍一樣：
//! PR 剛好一張（假 GitHub 只收到一次開 PR）、合併剛好一次、遠端工作分支停在同一顆、主分支的內容一樣。
//!
//! 邊界：四個動作每個小步驟之間叫一次 `mark`（正式是空的），GitHub 回錯重查前也叫一次。這裡讓第 k 個回錯——動作就停在
//! 那裡、不做後面的（跟被強制砍掉一樣，只是沒真的砍行程）——再用新的執行編號從頭叫一次。被砍那次沒交回結果，所以重來
//! 那張派工單帶的 PR 是上一格交回的那一列（開 PR 被砍時資料檔還沒有 PR，重來照樣帶 `None`）。
//! 另走一遍「每格開頭 GitHub 先回錯一次」，把重查前那個 `mark` 也砍到。
//! 主分支往前走時合併那格自己併主分支：每個小步驟（算合併結果 → 存提交 → 換掉控制程式那份 → 同步 AI 那份 → 推上去 → 看 CI →
//! 合併）各砍一次重來，合併仍一次、併主分支的提交只做一個、主分支內容一樣；另砍在換掉控制程式那份之後、重來前主分支再多一個提交，
//! 最後只推新做的那一個。文字衝突那條（放進 AI 那份前後）等檢查與合併兩格各砍一次，重來交回同一個衝突、AI 那份有記號；
//! 等檢查那格再加「PR 裡有別人推的提交」：重來時不管還衝不衝突，清單都要列得出它（退回去那段拿掉就會漏，合併卡不會說它沒審過）。
//! 停下之後不重來、改按〔送回去修〕的（`every_stop` 那幾支）：AI 改完都取回得過，提交記著含有誰的改動，那些檔就都在。
//! 保護不到：git 或 gh 自己寫到一半的那一刻；巡查那一側被砍（tests/github_flow.rs、run_and_worker_kill.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;
mod workspace_common;

use foreman::engine::program::message::{PrSaid, ProgramOrder, ProgramOutcome};
use foreman::store::OtherCommit;
use foreman::worker::collect::{Collector, GitChanged};
use foreman::worker::message::CollectKind;
use foreman::workspace::merge_tree::still_marked;
use foreman::workspace::{
    REF_AI_HEAD, REF_AI_TREE, REF_CARRIED, REF_HANDING, REF_MERGING, REF_PLACING, REF_TAKEN,
    put_back, read_ref, set_ref, snapshot,
};
use std::cell::Cell;
use workspace_common::{
    Site, act_with, assert_passed, fake_gitleaks, now_ms, pr_of, sh_git, site, write_exec,
};

const ACTIONS: [&str; 4] = ["push-branch", "open-pr", "wait-ci", "merge"];
const BRANCH: &str = "foreman/1217-1";

/// 走完的樣子。
#[derive(Debug, PartialEq, Eq)]
struct End {
    /// 假 GitHub 上有幾張 PR、收到幾次開 PR、幾次合併。
    prs: usize,
    creates: usize,
    merges: usize,
    pr_state: String,
    /// 遠端工作分支那一顆（內容只跟輸入有關，兩個場地一樣）。
    branch_tree: String,
    /// 主分支合併後的內容。
    main_tree: String,
    /// 最後交回的 PR 狀態。
    said: String,
}

fn end(s: &Site, said: &PrSaid) -> End {
    let st = s.hub_state();
    let count = |what: &str| st.calls.iter().filter(|c| c.starts_with(what)).count();
    let tree = |r: &str| {
        sh_git(&s.remote, &["rev-parse", &format!("{r}^{{tree}}")])
            .trim()
            .to_string()
    };
    End {
        prs: st.prs.len(),
        creates: count("opened "),
        merges: count("merged "),
        pr_state: st.prs.first().map(|p| p.state.clone()).unwrap_or_default(),
        branch_tree: tree(&format!("refs/heads/{BRANCH}")),
        main_tree: tree("refs/heads/main"),
        said: said.state.clone(),
    }
}

/// 照順序走四格。`crash`：在第幾格（0～3）的第幾個 `mark`（從 1 算）砍一次，重來用新的執行編號。
/// `flaky`：每格開頭假 GitHub 先回錯一次（推分支不叫 gh，不設）。回各格經過幾個 `mark`、砍到了沒、最後交回的 PR。
fn walk(s: &Site, crash: Option<(usize, usize)>, flaky: bool) -> (Vec<usize>, bool, PrSaid) {
    s.coded(1, "pub fn a() { 1; }\n");
    let mut counts = Vec::new();
    let mut hit = false;
    let mut run = 4;
    let mut pr: Option<PrSaid> = None;
    for (i, action) in ACTIONS.iter().enumerate() {
        let head = sh_git(&s.control(1), &["rev-parse", "HEAD"])
            .trim()
            .to_string();
        let approved: Vec<&str> = if *action == "merge" {
            vec![head.as_str()]
        } else {
            Vec::new()
        };
        let order_pr = if *action == "open-pr" {
            None
        } else {
            pr.clone()
        };
        if flaky && i > 0 {
            s.hub_set(|st| st.faults.fail_next = 1);
        }
        if let Some((at, k)) = crash
            && at == i
        {
            let seen = Cell::new(0);
            let order = s.gh_order(1, run, action, order_pr.clone(), &approved);
            let result = act_with(&order, &mut |_| {
                seen.set(seen.get() + 1);
                if seen.get() == k {
                    Err("被砍了".to_string())
                } else {
                    Ok(())
                }
            });
            if seen.get() >= k {
                assert!(
                    result.is_err(),
                    "{action} 第 {k} 個 mark 回錯，動作卻沒停：{result:?}"
                );
                hit = true;
            }
            run += 10;
            if flaky && i > 0 {
                // 被砍時那次回錯可能還沒用掉；重來那次一樣從回錯開始，算的是同一條路。
                s.hub_set(|st| st.faults.fail_next = 1);
            }
        }
        let seen = Cell::new(0);
        let order = s.gh_order(1, run, action, order_pr, &approved);
        let outcome = act_with(&order, &mut |_| {
            seen.set(seen.get() + 1);
            Ok(())
        })
        .unwrap_or_else(|e| panic!("{action} 重來出錯：{e}"));
        assert!(
            matches!(outcome, ProgramOutcome::Passed { .. }),
            "{action} 重來該過：{outcome:?}"
        );
        if *action != "push-branch" {
            pr = Some(PrSaid {
                // 收下結果時資料檔記的時間（等 CI 用它算多久沒出現檢查）。
                updated_at: Some(now_ms()),
                ..pr_of(&outcome)
            });
        }
        counts.push(seen.get());
        run += 1;
    }
    (counts, hit, pr.unwrap())
}

fn crash_everywhere(flaky: bool) {
    let tag = if flaky { "flaky" } else { "plain" };
    let clean_site = site(&format!("ghc-{tag}-clean"));
    let (counts, _, said) = walk(&clean_site, None, flaky);
    let clean = end(&clean_site, &said);
    assert_eq!((clean.prs, clean.creates, clean.merges), (1, 1, 1));
    assert_eq!(clean.pr_state, "MERGED");
    assert_eq!(clean.said, "merged");
    assert_eq!(
        clean.main_tree, clean.branch_tree,
        "主分支沒往前走，壓成一個合進去的內容就是工作分支的內容"
    );
    assert!(
        counts.iter().all(|n| *n >= 1),
        "每格至少一個小步驟：{counts:?}"
    );

    let mut failures = Vec::new();
    let mut runs = 0;
    for (i, action) in ACTIONS.iter().enumerate() {
        for k in 1..=counts[i] {
            let s = site(&format!("ghc-{tag}-{i}-{k}"));
            let (_, hit, said) = walk(&s, Some((i, k)), flaky);
            if !hit {
                failures.push(format!("{action} 第 {k} 個：沒砍到"));
                continue;
            }
            runs += 1;
            let got = end(&s, &said);
            if got != clean {
                failures.push(format!(
                    "{action} 第 {k} 個之後砍掉重來：\n  乾淨：{clean:?}\n  現在：{got:?}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    println!(
        "（{tag}）四格各經過 {counts:?} 個小步驟，從第 1 個砍到最後一個，真的砍到 {runs} 次，PR 都一張、合併都一次"
    );
}

#[test]
fn crash_between_every_small_step_and_redo_opens_one_pr_and_merges_once() {
    crash_everywhere(false);
}

#[test]
fn crash_also_right_before_a_retry_after_github_errored() {
    crash_everywhere(true);
}

/// 主分支往前走時合併那格的走法：`crash` 是第幾個 `mark` 砍一次（`None` 不砍），`again` 是被砍之後、重來之前主分支再多一個提交。
/// 回經過幾個 `mark`、砍到了沒、最後交回的 PR、工作分支上自己併的提交（從你同意的那一版算起）。
fn catch_up_walk(
    s: &Site,
    crash: Option<usize>,
    again: bool,
    other: bool,
) -> (usize, bool, PrSaid, Vec<String>) {
    s.coded(1, "pub fn a() { 1; }\n");
    let push = s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[]));
    assert!(matches!(push, ProgramOutcome::Passed { .. }), "{push:?}");
    let pr = PrSaid {
        updated_at: Some(now_ms()),
        ..pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])))
    };
    let pr = if other {
        // 別人往 PR 推了一個，等檢查那格記下它，你同意的是那一版。
        s.push_other(BRANCH, "other.txt");
        PrSaid {
            updated_at: Some(now_ms()),
            ..pr_of(&s.gh_act(&s.gh_order(1, 5, "wait-ci", Some(pr), &[])))
        }
    } else {
        pr
    };
    let h = pr.head.clone();
    s.on_main("news", &[("news.txt", Some(b"news\n"))]);
    let mut hit = false;
    let mut run = 6;
    if let Some(k) = crash {
        let seen = Cell::new(0);
        let order = s.gh_order(1, run, "merge", Some(pr.clone()), &[&h]);
        let result = act_with(&order, &mut |_| {
            seen.set(seen.get() + 1);
            if seen.get() == k {
                Err("被砍了".to_string())
            } else {
                Ok(())
            }
        });
        if seen.get() >= k {
            assert!(
                result.is_err(),
                "第 {k} 個 mark 回錯，動作卻沒停：{result:?}"
            );
            hit = true;
        }
        run += 10;
        if again {
            s.on_main("more", &[("more.txt", Some(b"more\n"))]);
        }
    }
    let seen = Cell::new(0);
    let order = s.gh_order(1, run, "merge", Some(pr), &[&h]);
    let outcome = act_with(&order, &mut |_| {
        seen.set(seen.get() + 1);
        Ok(())
    })
    .unwrap_or_else(|e| panic!("合併重來出錯：{e}"));
    let said = pr_of(&outcome);
    assert_eq!(said.state, "merged", "{outcome:?}");
    let merges = sh_git(
        &s.remote,
        &["rev-list", "--merges", &format!("{h}..refs/heads/{BRANCH}")],
    );
    let merges = merges.lines().map(str::to_string).collect();
    (seen.get(), hit, said, merges)
}

#[test]
fn crash_between_every_step_of_merging_main_in_merges_once_with_one_merged_in_commit() {
    crash_while_catching_up(false);
}

/// 同一條路，PR 裡有別人推的提交（多一步查金鑰，併主分支之後它就進了控制程式那份）。
#[test]
fn crash_between_every_step_with_someone_elses_commit_in_the_pr() {
    crash_while_catching_up(true);
}

fn crash_while_catching_up(other: bool) {
    let tag = if other { "cuo" } else { "cu" };
    let clean_site = site(&format!("ghc-{tag}-clean"));
    let (count, _, said, made) = catch_up_walk(&clean_site, None, false, other);
    let clean = end(&clean_site, &said);
    assert_eq!((clean.prs, clean.merges), (1, 1));
    assert_eq!(made.len(), 1, "併主分支的提交一個：{made:?}");
    assert!(said.carried && said.head == made[0]);
    let mut failures = Vec::new();
    let mut runs = 0;
    for k in 1..=count {
        let s = site(&format!("ghc-{tag}-{k}"));
        let (_, hit, said, got_made) = catch_up_walk(&s, Some(k), false, other);
        if !hit {
            failures.push(format!("第 {k} 個：沒砍到"));
            continue;
        }
        runs += 1;
        let got = end(&s, &said);
        if got != clean || got_made.len() != 1 || !(said.carried && said.head == got_made[0]) {
            failures.push(format!(
                "第 {k} 個之後砍掉重來：\n  乾淨：{clean:?}\n  現在：{got:?}，併主分支的提交 {got_made:?}，交回 {said:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        runs >= 7,
        "合併那格經過 {count} 個小步驟，砍到 {runs} 次，太少"
    );
    println!(
        "合併那格（主分支往前走）經過 {count} 個小步驟，每一個都砍過一次，合併都一次、併主分支的提交都一個"
    );
}

#[test]
fn crash_after_switching_the_control_copy_then_main_moves_again_pushes_only_the_new_one() {
    // 先數乾淨的走法第幾個 mark 是換掉控制程式那份（merge:advanced）。
    let names = std::cell::RefCell::new(Vec::new());
    let probe = site("ghc-cu-names");
    probe.coded(1, "pub fn a() { 1; }\n");
    probe.gh_act(&probe.gh_order(1, 4, "push-branch", None, &[]));
    let pr = pr_of(&probe.gh_act(&probe.gh_order(1, 5, "open-pr", None, &[])));
    let h = pr.head.clone();
    probe.on_main("news", &[("news.txt", Some(b"news\n"))]);
    act_with(&probe.gh_order(1, 6, "merge", Some(pr), &[&h]), &mut |m| {
        names.borrow_mut().push(m.to_string());
        Ok(())
    })
    .unwrap();
    let names = names.into_inner();
    for step in ["merge:advanced", "merge:synced"] {
        let k = names
            .iter()
            .position(|n| n == step)
            .unwrap_or_else(|| panic!("沒經過 {step}：{names:?}"))
            + 1;
        let s = site(&format!("ghc-cu-again-{step}").replace(':', "-"));
        let (_, hit, said, made) = catch_up_walk(&s, Some(k), true, false);
        assert!(hit);
        assert_eq!(
            made.len(),
            1,
            "砍在 {step} 之後：沒推上去的那個丟掉，只推新做的：{made:?}"
        );
        let main = s.remote_branch("main").unwrap();
        let parents = sh_git(&s.remote, &["rev-list", "--parents", "-n", "1", &made[0]]);
        assert!(
            parents.trim().ends_with(&main_before_merge(&s, &main)),
            "{parents}"
        );
        assert_eq!(said.state, "merged");
        let st = s.hub_state();
        assert_eq!(
            st.calls.iter().filter(|c| c.starts_with("merged ")).count(),
            1
        );
    }
}

/// 合併前的主分支（主分支最新那個提交的上一個：合併壓成一個提交接在它後面）。
fn main_before_merge(s: &Site, main: &str) -> String {
    sh_git(&s.remote, &["rev-parse", &format!("{main}^")])
        .trim()
        .to_string()
}

/// 開好 PR、資料檔記好的那一列。
fn opened(name: &str) -> (Site, PrSaid) {
    let s = site(name);
    s.coded(1, "pub fn a() { 1; }\n");
    s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[]));
    let pr = kept(&pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[]))));
    (s, pr)
}

fn kept(pr: &PrSaid) -> PrSaid {
    PrSaid {
        updated_at: Some(now_ms()),
        others: Some(pr.others.clone().unwrap_or_default()),
        ..pr.clone()
    }
}

/// 主分支把同一行改成 `n`。
fn same_line(s: &Site, tag: &str, n: u32) -> String {
    let text = format!("pub fn a() {{ {n}; }}\n");
    s.on_main(tag, &[("src/lib.rs", Some(text.as_bytes()))])
}

/// 做到名字是 `at` 的小步驟就砍；`Err` 是砍到了。
fn kill_at(s: &Site, pr: &PrSaid, at: &str) -> Result<ProgramOutcome, String> {
    act_with(
        &s.gh_order(1, 6, "wait-ci", Some(pr.clone()), &[]),
        &mut |m| {
            if m == at {
                Err("被砍了".into())
            } else {
                Ok(())
            }
        },
    )
}

fn wait_ci(s: &Site, pr: &PrSaid) -> ProgramOutcome {
    s.gh_act(&s.gh_order(1, 16, "wait-ci", Some(pr.clone()), &[]))
}

/// 交回的清單：不是控制程式推的那幾個。
fn listed(o: &ProgramOutcome) -> Vec<String> {
    let (ProgramOutcome::Conflict { pr: Some(pr), .. }
    | ProgramOutcome::Passed { pr: Some(pr), .. }
    | ProgramOutcome::Failed { pr: Some(pr), .. }) = o
    else {
        panic!("該交回 PR：{o:?}");
    };
    let list = pr.others.clone().expect("該交回清單");
    list.into_iter().map(|c| c.sha).collect()
}

fn ai_has_markers(s: &Site) -> bool {
    let text = std::fs::read_to_string(s.ai(1).join("src/lib.rs")).unwrap();
    text.contains("<<<<<<< ")
}

fn merging(s: &Site) -> Option<String> {
    read_ref(&s.control(1), REF_MERGING).unwrap()
}

/// 等檢查那格把衝突交出去的每個小步驟（照順序）。
fn handing_steps(tag: &str) -> Vec<String> {
    let (s, pr) = opened(&format!("ghc-{tag}-names"));
    s.push_other(BRANCH, "a.txt");
    same_line(&s, "same", 9);
    let mut names = Vec::new();
    let order = s.gh_order(1, 6, "wait-ci", Some(pr), &[]);
    let o = act_with(&order, &mut |m| {
        names.push(m.to_string());
        Ok(())
    });
    assert!(matches!(o, Ok(ProgramOutcome::Conflict { .. })), "{o:?}");
    for must in [
        "wait-ci:handing",
        "merge:advanced",
        "merge:placing",
        "merge:placed",
    ] {
        assert!(names.iter().any(|n| n == must), "沒經過 {must}：{names:?}");
    }
    names
}

#[test]
fn crash_around_handing_a_conflict_to_the_ai_reports_the_same_conflict() {
    for action in ["merge", "wait-ci"] {
        for k in 1.. {
            let (s, pr) = opened(&format!("ghc-conflict-{action}-{k}"));
            let h = pr.head.clone();
            let m = same_line(&s, "same", 9);
            let seen = Cell::new(0);
            let approved: &[&str] = if action == "merge" { &[&h] } else { &[] };
            let first = act_with(
                &s.gh_order(1, 6, action, Some(pr.clone()), approved),
                &mut |_| {
                    seen.set(seen.get() + 1);
                    if seen.get() == k {
                        Err("被砍了".to_string())
                    } else {
                        Ok(())
                    }
                },
            );
            if seen.get() < k {
                assert!(
                    matches!(first, Ok(ProgramOutcome::Conflict { .. })),
                    "{first:?}"
                );
                assert!(k >= 3, "{action} 至少經過看 PR、放進 AI 那份兩個小步驟");
                break;
            }
            let again = s.gh_act(&s.gh_order(1, 16, action, Some(pr), approved));
            assert!(
                matches!(&again, ProgramOutcome::Conflict { reason, .. } if reason.contains("src/lib.rs")),
                "{action} 第 {k} 個砍掉重來：{again:?}"
            );
            assert!(ai_has_markers(&s), "{action} 第 {k} 個砍掉重來");
            assert_eq!(merging(&s), Some(m));
            let ai_head = read_ref(&s.control(1), REF_AI_HEAD).unwrap();
            assert_eq!(ai_head, Some(h));
            assert_eq!(read_ref(&s.control(1), REF_PLACING).unwrap(), None);
            assert!(k < 20, "停不下來");
        }
    }
}

/// 重來時外面變成哪一種。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Then {
    /// 照舊衝突。
    Same,
    /// 主分支改回去，不衝突了。
    Back,
    /// GitHub 還在算合不合得起來，檢查早就綠了。
    Unknown,
}

/// 別人推的提交：交給 AI 之前控制程式那份會先對齊到它，中間被砍、重來時不先退回去，一減就變 0 個，合併卡不會說它沒審過。
#[test]
fn crash_while_handing_over_never_loses_someone_elses_commit() {
    for (i, step) in handing_steps("lose").iter().enumerate() {
        for then in [Then::Same, Then::Back, Then::Unknown] {
            let (s, pr) = opened(&format!("ghc-lose-{i}-{then:?}"));
            let other = s.push_other(BRANCH, "a.txt");
            same_line(&s, "same", 9);
            kill_at(&s, &pr, step).unwrap_err();
            match then {
                Then::Same => {}
                Then::Back => {
                    s.on_main("back", &[("src/lib.rs", Some(b"pub fn a() {}\n"))]);
                }
                Then::Unknown => s.hub_set(|st| {
                    st.faults.unknown_mergeable = u32::MAX;
                    let green = foreman::github::fake::Ci::Green;
                    st.faults.ci.insert(other.clone(), green);
                }),
            }
            let o = wait_ci(&s, &pr);
            let case = format!("砍在 {step}、{then:?}");
            assert_eq!(listed(&o), [other], "{case}");
            let conflict = matches!(o, ProgramOutcome::Conflict { .. });
            assert_eq!(conflict, then == Then::Same, "{case}：{o:?}");
            assert_eq!(merging(&s).is_some(), conflict, "{case}");
            assert_eq!(ai_has_markers(&s), conflict, "{case}");
        }
    }
}

/// 退回去做到一半又被砍（每個小步驟各一次），結果跟只砍一次一樣。
#[test]
fn crash_while_putting_a_half_handed_conflict_back_changes_nothing() {
    for first in ["merge:advanced", "merge:conflict"] {
        for undo in ["ai", "refs", "files"] {
            let (s, pr) = opened(&format!("ghc-undo-{}-{undo}", first.replace(':', "-")));
            let other = s.push_other(BRANCH, "a.txt");
            same_line(&s, "same", 9);
            for at in [first, &format!("wait-ci:undo-{undo}")] {
                kill_at(&s, &pr, at).unwrap_err();
            }
            s.on_main("back", &[("src/lib.rs", Some(b"pub fn a() {}\n"))]);
            assert_eq!(listed(&wait_ci(&s, &pr)), [other], "{first}、{undo}");
            assert_eq!(merging(&s), None);
            assert!(!ai_has_markers(&s));
            let control = s.control(1);
            assert_eq!(sh_git(&control, &["status", "--porcelain"]), "");
            assert_eq!(read_ref(&control, REF_HANDING).unwrap(), None);
            assert_eq!(read_ref(&control, REF_PLACING).unwrap(), None);
            // 下一次實作從這份內容開始：還是帶記號的那份的話，記號會被當成解好的交回來。
            let tree = sh_git(&control, &["rev-parse", "HEAD^{tree}"]);
            let ai = read_ref(&control, REF_AI_TREE).unwrap();
            assert_eq!(ai.as_deref(), Some(tree.trim()), "{first}、{undo}");
        }
    }
}

/// 記下原本在哪、還沒動到 AI 那份就被砍：AI 那份還沒取回的改動不能洗掉。
#[test]
fn crash_before_touching_the_ai_copy_keeps_what_is_in_it() {
    let (s, pr) = opened("ghc-keep-ai");
    same_line(&s, "same", 9);
    kill_at(&s, &pr, "wait-ci:handing").unwrap_err();
    std::fs::write(s.ai(1).join("new.txt"), "還沒取回\n").unwrap();
    s.on_main("back", &[("src/lib.rs", Some(b"pub fn a() {}\n"))]);
    assert_passed(wait_ci(&s, &pr));
    assert!(s.ai(1).join("new.txt").exists());
}

/// 合併那格把主分支併好、還沒推就停下，退回等檢查；別人又推一個、又衝突、交到一半被砍：那個提交照樣列得出來。
#[test]
fn crash_with_an_unpushed_merge_in_still_lists_someone_elses_commit() {
    for (i, step) in handing_steps("unpushed").iter().enumerate() {
        let (s, pr) = opened(&format!("ghc-unpushed-{i}"));
        s.on_main("news", &[("news.txt", Some(b"x\n"))]);
        write_exec(&s.gitleaks(), "#!/bin/sh\nexit 9\n");
        let o = s.gh_act(&s.gh_order(1, 7, "merge", Some(pr.clone()), &[&pr.head]));
        assert!(matches!(o, ProgramOutcome::Broken { .. }), "{o:?}");
        write_exec(&s.gitleaks(), fake_gitleaks::DECOY);
        assert_eq!(s.remote_branch(BRANCH).as_ref(), Some(&pr.head), "沒推");
        let now = sh_git(&s.control(1), &["rev-parse", "HEAD"]);
        assert_ne!(now.trim(), pr.head, "併好了");
        let other = s.push_other(BRANCH, "y.txt");
        same_line(&s, "same", 9);
        kill_at(&s, &pr, step).unwrap_err();
        assert_eq!(listed(&wait_ci(&s, &pr)), [other], "砍在 {step}");
    }
}

/// 資料檔記的是別人推的 Y，等檢查時 Y 被換成 Z、Z 又衝突：退回的要是移走之前那一顆，不能照資料檔記的那一顆猜。
#[test]
fn crash_after_someone_replaced_their_commit_lists_the_new_one() {
    for (i, step) in handing_steps("swap").iter().enumerate() {
        let (s, pr) = opened(&format!("ghc-swap-{i}"));
        let ours = pr.head.clone();
        let y = s.push_other(BRANCH, "y.txt");
        let pr = kept(&pr_of(&wait_ci(&s, &pr)));
        assert_eq!(pr.head, y);
        s.reset_remote(BRANCH, &ours);
        let z = s.push_other(BRANCH, "z.txt");
        same_line(&s, "same", 9);
        kill_at(&s, &pr, step).unwrap_err();
        let o = wait_ci(&s, &pr);
        assert!(
            matches!(o, ProgramOutcome::Conflict { .. }),
            "{step}：{o:?}"
        );
        assert_eq!(listed(&o), [z], "{step}");
    }
}

/// 合併那格併過主分支、AI 又解過一次衝突之後，別人再推一個、又衝突、交到一半被砍：只列新推的那一個。
#[test]
fn crash_after_an_earlier_merge_in_and_conflict_lists_only_the_new_commit() {
    let (s, pr) = opened("ghc-later");
    let a = pr.head.clone();
    s.on_main("news", &[("news.txt", Some(b"x\n"))]);
    s.hub_set(|st| st.faults.ci_default = foreman::github::fake::Ci::Skipped);
    // 併進來、推上去之後，檢查全部跳過就停在合併那格。
    let green = foreman::github::fake::Ci::Green;
    s.hub_set(|st| {
        st.faults.ci.insert(a.clone(), green);
    });
    let o = s.gh_act(&s.gh_order(1, 7, "merge", Some(pr.clone()), &[&a]));
    assert!(matches!(o, ProgramOutcome::Broken { .. }), "{o:?}");
    assert_ne!(s.remote_branch(BRANCH), Some(a), "併主分支的那個推上去了");
    same_line(&s, "same", 9);
    let o = wait_ci(&s, &pr);
    assert!(matches!(o, ProgramOutcome::Conflict { .. }), "{o:?}");
    assert!(listed(&o).is_empty(), "控制程式自己併的不算別人的");
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 10; }\n").unwrap();
    s.act(1, 9, "collect-changes");
    s.gh_act(&s.gh_order(1, 10, "push-branch", None, &[]));
    let pr = kept(&pr_of(&s.gh_act(&s.gh_order(1, 11, "open-pr", None, &[]))));
    let z = s.push_other(BRANCH, "z.txt");
    same_line(&s, "again", 11);
    for step in ["merge:advanced", "merge:conflict"] {
        kill_at(&s, &pr, step).unwrap_err();
        assert_eq!(
            listed(&wait_ci(&s, &pr)),
            std::slice::from_ref(&z),
            "{step}"
        );
    }
}

/// 換檔之前或換到一半被砍，你按〔送回去修〕：下一個 AI 開始前先換完，看得到衝突；解完取回的那一版有主分支的改動。
/// 不換完的話，AI 改的是沒有主分支改動的舊內容，取回卻存成併過主分支，主分支的改動就不見了。
#[test]
fn crash_while_swapping_files_then_sent_back_still_shows_the_conflict() {
    for action in ["merge", "wait-ci"] {
        for step in ["merge:placing", "merge:placed"] {
            let (s, pr) = opened(&format!("ghc-swap-back-{action}-{}", &step[6..]));
            let text: &[u8] = b"pub fn a() { 9; }\n";
            let news: &[u8] = b"n\n";
            let m = s.on_main("x", &[("src/lib.rs", Some(text)), ("news.txt", Some(news))]);
            let head = pr.head.clone();
            let order = s.gh_order(1, 6, action, Some(pr), &[&head]);
            let cut = act_with(&order, &mut |at| match at {
                at if at == step => Err("被砍了".into()),
                _ => Ok(()),
            });
            cut.unwrap_err();
            // 只換了一個檔。
            if step == "merge:placing" {
                std::fs::write(s.ai(1).join("news.txt"), news).unwrap();
            }
            let mut o = worker_common::order("接著改", Vec::new());
            o.job = 1;
            o.ai.cwd = Some(s.ai(1));
            o.collect = CollectKind::Git;
            o.control = Some(s.control(1));
            let runs = s.dir.join("runs");
            std::fs::create_dir_all(&runs).unwrap();
            GitChanged.before(&o, &runs).unwrap();
            let case = format!("{action} {step}");
            assert!(ai_has_markers(&s), "{case}");
            let control = s.control(1);
            assert_eq!(read_ref(&control, REF_PLACING).unwrap(), None, "{case}");
            std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 10; }\n").unwrap();
            assert_passed(s.act(1, 9, "collect-changes"));
            assert_eq!(sh_git(&control, &["rev-parse", "HEAD^2"]).trim(), m);
            let files = sh_git(&control, &["ls-tree", "-r", "--name-only", "HEAD"]);
            assert!(files.lines().any(|f| f == "news.txt"), "{case}：{files}");
        }
    }
}

/// 被砍、重來走到停下（主分支改成刪掉那個檔，AI 解不了），你按〔送回去修〕：停在推分支，別人那個不會悄悄帶上去。
#[test]
fn crash_then_stopped_then_sent_back_stops_at_the_push() {
    let (s, pr) = opened("ghc-sent-back");
    let other = s.push_other(BRANCH, "a.txt");
    same_line(&s, "same", 9);
    kill_at(&s, &pr, "merge:conflict").unwrap_err();
    s.on_main("del", &[("src/lib.rs", None), ("k.txt", Some(b"k\n"))]);
    let o = wait_ci(&s, &pr);
    assert!(matches!(o, ProgramOutcome::Broken { .. }), "{o:?}");
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 3; }\n").unwrap();
    s.act(1, 8, "collect-changes");
    let o = s.gh_act(&s.gh_order(1, 9, "push-branch", Some(pr), &[]));
    assert!(
        matches!(&o, ProgramOutcome::Broken { reason, .. } if reason.contains("有不是控制程式推的提交")),
        "{o:?}"
    );
    assert_eq!(s.remote_branch(BRANCH), Some(other));
}

/// 資料檔記著、還沒審過的別人的提交。
fn unseen(sha: &str) -> OtherCommit {
    OtherCommit {
        sha: sha.into(),
        title: "別人推的".into(),
        seen: false,
        files: Vec::new(),
        cut: false,
    }
}

/// 等檢查那格收別人的提交（會收的表），每個小步驟各砍一次、重來：都照樣交回重審，清單還在、AI 那份看得到；取回過之後才算審過。
/// 資料檔記的是舊的一版（等檢查時才看到）與已經是新的一版（合併那格退回來的）各走一輪。
#[test]
fn crash_while_taking_in_is_still_reviewed() {
    // 回砍到了沒；`k` 是第幾個小步驟。
    let go = |moved: bool, k: usize| {
        let tag = format!("{moved}-{k}");
        let (s, mut pr) = opened(&format!("ghc-take-{tag}"));
        let other = s.push_other(BRANCH, "a.txt");
        if moved {
            // 那格退回時清單一起交回，已經在資料檔裡。
            pr.head = other.clone();
            pr.others = Some(vec![unseen(&other)]);
        }
        let order = |run, action, pr: Option<PrSaid>| {
            let mut o = s.gh_order(1, run, action, pr, &[]);
            o.workspace.as_mut().unwrap().take_in = true;
            o
        };
        let wait = order(6, "wait-ci", Some(pr));
        let mut n = 0;
        let first = act_with(&wait, &mut |m| {
            n += 1;
            if n == k {
                Err(format!("砍在 {m}"))
            } else {
                Ok(())
            }
        });
        let killed = first.is_err();
        let end = first.unwrap_or_else(|_| s.gh_act(&wait));
        let ProgramOutcome::Failed { pr: Some(p), .. } = &end else {
            panic!("{tag}：該交回重審：{end:?}");
        };
        assert_eq!(listed(&end), std::slice::from_ref(&other), "{tag}");
        assert!(!p.others.as_ref().unwrap()[0].seen, "{tag}：還沒審");
        assert!(s.ai(1).join("a.txt").exists(), "{tag}");
        assert_passed(s.gh_act(&order(9, "collect-changes", None)));
        let p = pr_of(&s.gh_act(&order(10, "wait-ci", Some(kept(p)))));
        assert!(p.latest && p.others.unwrap()[0].seen, "{tag}");
        killed
    };
    for moved in [false, true] {
        let steps = (1..).take_while(|k| go(moved, *k)).count();
        assert!(steps > 6, "只砍到 {steps} 處");
    }
}

/// 下一個 AI 開始前那一段（工人的 `before`），接著 AI 把衝突那行改好。`restore`：接回舊對話時會先換成上次同步的內容。
fn ai_solves(s: &Site, restore: bool) {
    let mut o = worker_common::order("接著改", Vec::new());
    o.job = 1;
    o.ai.cwd = Some(s.ai(1));
    o.collect = CollectKind::Git;
    o.control = Some(s.control(1));
    o.restore = restore;
    let runs = s.dir.join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    GitChanged.before(&o, &runs).unwrap();
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 10; }\n").unwrap();
}

/// 主分支改了同一行、加一個檔、又把被忽略資料夾裡的一個檔收進版控。
const FROM_MAIN: [&str; 2] = ["news.txt", "target/from-main.txt"];
fn main_moves(s: &Site) -> String {
    let mut files: Vec<(&str, Option<&[u8]>)> = FROM_MAIN.map(|f| (f, Some(&b"m\n"[..]))).into();
    files.push(("src/lib.rs", Some(b"pub fn a() { 9; }\n")));
    s.on_main("x", &files)
}

/// `HEAD` 記著含有 `commit`；含有的話 `files` 一定都在，少一個就是把別人的檔刪掉了。
fn holds(s: &Site, commit: &str, files: &[&str], case: &str) -> bool {
    let c = s.control(1);
    let has = |args: &[&str], line: &str| sh_git(&c, args).lines().any(|l| l == line);
    let held = has(&["rev-list", "HEAD"], commit);
    for f in files.iter().filter(|_| held) {
        let there = has(&["ls-tree", "-r", "--name-only", "HEAD"], f);
        assert!(there, "{case}：記著含有那個提交，{f} 卻不見了");
    }
    held
}

/// 做到第 `k` 個小步驟就砍；回停在哪個名字，沒那麼多步是 `None`。
fn cut(o: &ProgramOrder, k: usize) -> Option<String> {
    let (mut n, mut at) = (0, None);
    let done = act_with(o, &mut |m| {
        n += 1;
        if n < k {
            return Ok(());
        }
        at.get_or_insert(m.to_string());
        Err("被砍了".into())
    });
    assert_eq!(done.is_err(), at.is_some(), "{done:?}");
    at
}

/// 主分支收進版控、放在被忽略資料夾裡的檔，解完衝突還在；AI 自己刪掉的才不在。
#[test]
fn a_solved_conflict_keeps_files_main_tracks_in_an_ignored_folder() {
    for deleted in [false, true] {
        let (s, pr) = opened(&format!("ghc-ignored-{deleted}"));
        let m = main_moves(&s);
        assert!(matches!(wait_ci(&s, &pr), ProgramOutcome::Conflict { .. }));
        ai_solves(&s, false);
        if deleted {
            std::fs::remove_file(s.ai(1).join(FROM_MAIN[1])).unwrap();
        }
        assert_passed(s.act(1, 9, "collect-changes"));
        let left = if deleted { &FROM_MAIN[..1] } else { &FROM_MAIN };
        assert!(holds(&s, &m, left, "解完"));
        let files = sh_git(&s.control(1), &["ls-tree", "-r", "--name-only", "HEAD"]);
        assert_eq!(files.contains(FROM_MAIN[1]), !deleted, "{files}");
    }
}

/// 停在任何一個小步驟、你按〔送回去修〕：AI 改完都取回得過，記著含有誰的提交，那些檔就都在。
/// 記號分開寫、先換檔後記、少記 `placing`，都會有幾個停法取回不過或弄丟檔。
fn every_stop(kind: &str, at_least: usize) {
    for restore in [false, true] {
        for k in 1.. {
            let (s, mut pr) = opened(&format!("ghc-stop-{kind}-{restore}-{k}"));
            let mut theirs: Vec<(String, &[&str])> = Vec::new();
            s.push_other_with(BRANCH, "target/other.txt", "o\n", "別人一");
            let other = s.push_other_with(BRANCH, "plain.txt", "p\n", "別人二");
            theirs.push((other.clone(), &["target/other.txt", "plain.txt"]));
            if kind.starts_with("merge-") {
                pr.head = other.clone();
            }
            let head = pr.head.clone();
            if kind == "merge-clean" {
                let files = FROM_MAIN.map(|f| (f, Some(&b"m\n"[..])));
                theirs.push((s.on_main("x", &files), &FROM_MAIN));
            } else if kind != "take-in" {
                theirs.push((main_moves(&s), &FROM_MAIN));
            }
            let mut o = match kind {
                "merge-clean" | "merge-conflict" => {
                    s.gh_order(1, 6, "merge", Some(pr), &[head.as_str()])
                }
                _ => s.gh_order(1, 6, "wait-ci", Some(pr), &[]),
            };
            o.workspace.as_mut().unwrap().take_in = kind == "take-in";
            let Some(at) = cut(&o, k) else {
                assert!(k > at_least, "{kind} 只砍到 {} 處", k - 1);
                break;
            };
            let case = format!("{kind} restore={restore} 停在 {at}");
            // 換檔之前就要記好：這時按〔送回去修〕、再從 PR 拿掉它，推分支那格才認得出來。
            if holds(&s, &other, &[], &case) {
                let taken = read_ref(&s.control(1), REF_TAKEN).unwrap();
                assert_eq!(taken, Some(other), "{case}：別人的提交進來了卻沒記");
            }
            ai_solves(&s, restore);
            let got = s.act(1, 9, "collect-changes");
            assert!(
                matches!(got, ProgramOutcome::Passed { .. }),
                "{case}：{got:?}"
            );
            for (commit, files) in &theirs {
                holds(&s, commit, files, &case);
            }
            assert_eq!(merging(&s), None, "{case}");
        }
    }
}

#[test]
fn sent_back_after_any_stop_while_taking_in_loses_nothing() {
    every_stop("take-in", 7);
}

#[test]
fn sent_back_after_any_stop_while_waiting_for_checks_loses_nothing() {
    every_stop("wait-conflict", 6);
}

#[test]
fn sent_back_after_any_stop_while_merging_with_a_conflict_loses_nothing() {
    every_stop("merge-conflict", 5);
}

#[test]
fn sent_back_after_any_stop_while_merging_main_in_loses_nothing() {
    every_stop("merge-clean", 6);
}

/// 換版前收到一半就停的：別人的提交已經在控制程式那份裡，AI 那份還是舊的。補換到一半又停、你按〔送回去修〕，別人的檔還在。
#[test]
fn sent_back_while_the_ai_copy_catches_up_keeps_someone_elses_file() {
    for stop in ["take-in:refs", "take-in:ai"] {
        let (s, mut pr) = opened(&format!("ghc-catching-up-{}", &stop[8..]));
        let c = s.control(1);
        pr.head = s.push_other(BRANCH, "a.txt");
        pr.others = Some(vec![unseen(&pr.head)]);
        sh_git(&c, &["fetch", "-q", "origin", BRANCH]);
        sh_git(&c, &["reset", "-q", "--hard", &pr.head]);
        let head = pr.head.clone();
        let mut o = s.gh_order(1, 6, "wait-ci", Some(pr), &[]);
        o.workspace.as_mut().unwrap().take_in = true;
        let cut = act_with(&o, &mut |at| match at {
            at if at == stop => Err("被砍了".into()),
            _ => Ok(()),
        });
        cut.unwrap_err();
        ai_solves(&s, false);
        assert_passed(s.act(1, 9, "collect-changes"));
        assert!(holds(&s, &head, &["a.txt"], stop));
    }
}

/// 自動併主分支停在記號換了、檔還沒換：重來要把兩份的檔都補換完。只看 HEAD 與 `ai-tree` 會以為換過了。
#[test]
fn merging_main_in_again_finishes_swapping_the_files() {
    let (s, pr) = opened("ghc-catch-up-again");
    s.on_main("x", &[("one.txt", Some(b"1\n"))]);
    let head = pr.head.clone();
    let o = s.gh_order(1, 6, "merge", Some(pr), &[head.as_str()]);
    for stop in ["merge:advanced", "merge:synced"] {
        let cut = act_with(&o, &mut |at| match at {
            at if at == stop => Err("被砍了".into()),
            _ => Ok(()),
        });
        cut.unwrap_err();
    }
    let c = s.control(1);
    for dir in [&c, &s.ai(1)] {
        assert!(dir.join("one.txt").exists(), "{}", dir.display());
    }
    assert_eq!(read_ref(&c, REF_PLACING).unwrap(), None);
}

/// 換版前併好、換好檔，只差沒記帶進了別人的哪個提交：重來會補記。
#[test]
fn merging_main_in_again_notes_someone_elses_commit() {
    let (s, mut pr) = opened("ghc-catch-up-note");
    pr.head = s.push_other(BRANCH, "a.txt");
    pr.others = Some(vec![unseen(&pr.head)]);
    s.on_main("x", &[("one.txt", Some(b"1\n"))]);
    let head = pr.head.clone();
    let o = s.gh_order(1, 6, "merge", Some(pr), &[head.as_str()]);
    let c = s.control(1);
    for _ in 0..2 {
        sh_git(&c, &["update-ref", "-d", REF_TAKEN]);
        let cut = act_with(&o, &mut |at| match at {
            "merge:synced" => Err("被砍了".into()),
            _ => Ok(()),
        });
        cut.unwrap_err();
        assert_eq!(read_ref(&c, REF_TAKEN).unwrap(), Some(head.clone()));
    }
}

/// 檔多到一個指令放不下時分批找，照樣列得出來。
#[test]
fn markers_are_found_among_very_many_files() {
    let s = site("ghc-many");
    s.coded(1, "<<<<<<< 甲\n");
    let c = s.control(1);
    let pad = "很長的資料夾名/".repeat(3);
    let mut files: Vec<String> = (0..40_000).map(|i| format!("{pad}{i}.txt")).collect();
    // 資料夾與它底下的檔分在兩批，也只列一次。
    files.insert(0, "src".into());
    files.push("src/lib.rs".into());
    let left = still_marked(&c, "HEAD", &c, "HEAD", &files).unwrap();
    assert_eq!(left, ["src/lib.rs"]);
}

/// 交到一半的衝突，重來時退回去、退到一半又停、你按〔送回去修〕。
#[test]
fn sent_back_after_any_stop_while_undoing_loses_nothing() {
    for others in [false, true] {
        let mut stops = 0;
        for k in 1.. {
            let (s, pr) = opened(&format!("ghc-undo-back-{others}-{k}"));
            let other = others.then(|| s.push_other(BRANCH, "a.txt"));
            let m = main_moves(&s);
            let c = s.control(1);
            set_ref(&c, REF_TAKEN, &pr.head).unwrap();
            let before = pr.head.clone();
            kill_at(&s, &pr, "merge:conflict").unwrap_err();
            let o = s.gh_order(1, 16, "wait-ci", Some(pr), &[]);
            let at = cut(&o, k).unwrap();
            // 分支退回了，記的也要是原本那個；還沒退就還是新的。
            let there = other.clone().filter(|x| holds(&s, x, &[], &at));
            let taken = read_ref(&c, REF_TAKEN).unwrap();
            assert_eq!(taken, there.or(Some(before)), "others={others} 停在 {at}");
            if stops > 0 && !at.starts_with("wait-ci:undo-") {
                break;
            }
            stops += usize::from(at.starts_with("wait-ci:undo-"));
            ai_solves(&s, false);
            let case = format!("others={others} 停在 {at}");
            let got = s.act(1, 19, "collect-changes");
            assert!(
                matches!(got, ProgramOutcome::Passed { .. }),
                "{case}：{got:?}"
            );
            holds(&s, &m, &FROM_MAIN, &case);
            if let Some(o) = &other {
                holds(&s, o, &["a.txt"], &case);
            }
            assert!(k < 20, "停不下來");
        }
        assert_eq!(stops, 3, "退回去的每個小步驟");
    }
}

/// 衝突交給 AI 之後，AI 那份整個換新、換到一半被砍：換好的那份沒有主分支的改動，就不能記著已經併過。
/// AI 那份不在的那幾刻，重跑那格走得完。
#[test]
fn renewing_the_ai_copy_mid_conflict_never_says_merged_without_the_files() {
    for action in ["open-branch", "open-workspace"] {
        for k in 1.. {
            let (s, pr) = opened(&format!("ghc-renew-{action}-{k}"));
            let m = main_moves(&s);
            assert!(matches!(wait_ci(&s, &pr), ProgramOutcome::Conflict { .. }));
            let at = cut(&s.order(1, 20, action), k);
            let case = format!("{action} 停在 {at:?}");
            if !s.ai(1).exists() {
                assert_passed(s.act(1, 21, action));
            }
            let renewed = !ai_has_markers(&s);
            assert_eq!(merging(&s).is_none(), renewed, "{case}：記號跟著換新");
            ai_solves(&s, false);
            let got = s.act(1, 29, "collect-changes");
            assert!(
                matches!(got, ProgramOutcome::Passed { .. }),
                "{case}：{got:?}"
            );
            assert_eq!(holds(&s, &m, &FROM_MAIN, &case), !renewed, "{case}");
            if at.is_none() {
                assert!(renewed && k > 4, "{case}：第 {k} 步");
                break;
            }
        }
    }
}

/// 換版前就停在半路的：AI 那份已經是這件自己的內容，`merging` 還在。當一般改動存，不說併過。
#[test]
fn a_leftover_mark_without_the_files_is_not_a_merge() {
    let (s, pr) = opened("ghc-leftover");
    let m = main_moves(&s);
    assert!(matches!(wait_ci(&s, &pr), ProgramOutcome::Conflict { .. }));
    let c = s.control(1);
    let tree = sh_git(&c, &["rev-parse", "HEAD^{tree}"]);
    set_ref(&c, REF_AI_TREE, tree.trim()).unwrap();
    put_back(&c, &s.ai(1), tree.trim()).unwrap();
    ai_solves(&s, false);
    assert_passed(s.act(1, 9, "collect-changes"));
    assert!(!holds(&s, &m, &FROM_MAIN, "換版前停在半路"));
    assert_eq!(merging(&s), None);
}

/// 分不出 AI 那份有沒有主分支的改動：停下、什麼都不動。還有沒解完的檔就列出來（重算說沒衝突的也列）；
/// 照原因裡那行做完再取回就過，不說併過。
#[test]
fn when_it_cannot_tell_it_stops_and_says_how_to_go_on() {
    let (s, pr) = opened("ghc-cannot-tell");
    let m = main_moves(&s);
    assert!(matches!(wait_ci(&s, &pr), ProgramOutcome::Conflict { .. }));
    let c = s.control(1);
    // 當初放的是別的內容：多一個這件跟主分支都沒有的檔。
    let ai = s.ai(1);
    std::fs::write(ai.join("run.sh"), "<<<<<<< 甲\n乙\n>>>>>>> 丙\n").unwrap();
    let was = read_ref(&c, REF_AI_TREE).unwrap().unwrap();
    let odd = snapshot(&c, &ai, &was).unwrap().tree;
    set_ref(&c, REF_AI_TREE, &odd).unwrap();
    let before = sh_git(&c, &["for-each-ref"]);
    let stopped = |files: &str| {
        let got = s.act(1, 9, "collect-changes");
        let ProgramOutcome::Broken { reason, .. } = got else {
            panic!("該停下：{got:?}");
        };
        assert!(
            reason.contains("分不出 AI 那份有沒有主分支的改動"),
            "{reason}"
        );
        assert_eq!(sh_git(&c, &["for-each-ref"]), before, "什麼都不動");
        if files.is_empty() {
            assert!(!reason.contains("衝突記號"), "{reason}");
        } else {
            assert!(reason.contains(&format!("衝突記號：{files}。")), "{reason}");
        }
        reason
    };
    stopped("run.sh、src/lib.rs");
    std::fs::write(ai.join("src/lib.rs"), "pub fn a() { 10; }\n").unwrap();
    let marked = stopped("run.sh");
    std::fs::write(ai.join("run.sh"), "echo\n").unwrap();
    let clean = stopped("");
    let line = |reason: &str| {
        let from = reason.find("git -C ").unwrap();
        reason[from..reason.find(" ，再按").unwrap()].to_string()
    };
    assert_eq!(line(&marked), line(&clean), "兩種都附同一行");
    let ran = std::process::Command::new("sh")
        .args(["-c", &line(&clean)])
        .status();
    assert!(ran.unwrap().success());
    assert_passed(s.act(1, 9, "collect-changes"));
    assert!(!holds(&s, &m, &FROM_MAIN, "跑完那行"));
    let kept = sh_git(&c, &["show", "HEAD:src/lib.rs"]);
    assert_eq!(kept, "pub fn a() { 10; }\n", "AI 改好的留著");
    let files = sh_git(&c, &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(
        !files.contains(FROM_MAIN[1]),
        "一般改動不收被忽略的：{files}"
    );
}

/// 專案改過衝突記號的長度（`conflict-marker-size`）：沒解完的照樣退回；檔裡本來就有平常長度那種行的不誤報。
/// 設定是主分支這次才帶來的時候，交給 AI 的檔裡還是平常的長度。`0` 與讀不懂的算沒設，跟 git 一樣。
/// `12x` 與超過範圍的，各版 git 讀的不一樣（12 或沒設）：兩種長度都認。
#[test]
fn a_custom_marker_length_is_followed() {
    for (i, (ours, theirs, sizes)) in [
        (Some("12"), None, vec![12]),
        (Some("12x"), None, vec![12, 7]),
        (Some("4294967308"), None, vec![12, 7]),
        (Some("0"), None, vec![7]),
        (Some("abc"), None, vec![7]),
        (Some("+12"), None, vec![12]),
        (Some("++12"), None, vec![7]),
        (Some("4294967303"), None, vec![7]),
        (Some("1000000000000"), None, vec![7]),
        (Some("200000"), None, vec![200_000]),
        (None, Some("12"), vec![7]),
    ]
    .into_iter()
    .enumerate()
    {
        let rule = |n: &str| format!("*.rs conflict-marker-size={n}\n");
        let s = site(&format!("ghc-size-{i}"));
        s.opened(1);
        if let Some(n) = ours {
            std::fs::write(s.ai(1).join(".gitattributes"), rule(n)).unwrap();
        }
        std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 1; }\n").unwrap();
        assert_passed(s.act(1, 3, "collect-changes"));
        s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[]));
        let pr = kept(&pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[]))));
        let text = theirs.map(rule);
        let mut files: Vec<(&str, Option<&[u8]>)> =
            vec![("src/lib.rs", Some(b"pub fn a() { 9; }\n"))];
        files.extend(
            text.as_ref()
                .map(|t| (".gitattributes", Some(t.as_bytes()))),
        );
        s.on_main("x", &files);
        assert!(matches!(wait_ci(&s, &pr), ProgramOutcome::Conflict { .. }));
        let file = s.ai(1).join("src/lib.rs");
        let given = std::fs::read_to_string(&file).unwrap();
        let size = given.find(|c| c != '<').unwrap();
        assert!(sizes.contains(&size), "第 {i} 種：{given}");
        // 設得很長時整段放進 `git grep` 會叫不起來，暫停的卡走這條。
        let c = s.control(1);
        let tree = read_ref(&c, REF_AI_TREE).unwrap().unwrap();
        let left = still_marked(&c, "HEAD", &c, &tree, &["src/lib.rs".to_string()]);
        assert_eq!(left.unwrap(), ["src/lib.rs"], "第 {i} 種");
        for n in &sizes {
            std::fs::write(&file, given.replacen(&"<".repeat(size), &"<".repeat(*n), 1)).unwrap();
            let got = s.act(1, 9, "collect-changes");
            assert!(
                matches!(&got, ProgramOutcome::Failed { reason, .. } if reason.contains("src/lib.rs 第 1 行")),
                "第 {i} 種、長度 {n}：{got:?}"
            );
        }
        let other = [7, 12, 9].into_iter().find(|n| !sizes.contains(n)).unwrap();
        let example = format!("{} 例子\npub fn a() {{ 10; }}\n", "<".repeat(other));
        std::fs::write(&file, example).unwrap();
        assert_passed(s.act(1, 9, "collect-changes"));
    }
}

/// 自己併好一次、還沒推，主分支又動，重併時在任何一步被停、主分支再動一次：重來都走得完。
#[test]
fn merging_main_in_again_after_main_moved_can_stop_anywhere() {
    let (mut stops, mut bad) = (Vec::new(), Vec::new());
    for k in 1.. {
        let (s, pr) = opened(&format!("ghc-cu-moved-{k}"));
        let h = pr.head.clone();
        let o = s.gh_order(1, 6, "merge", Some(pr), &[h.as_str()]);
        s.on_main("one", &[("one.txt", Some(b"1\n"))]);
        act_with(&o, &mut |at| match at {
            "merge:synced" => Err("被砍了".into()),
            _ => Ok(()),
        })
        .unwrap_err();
        s.on_main("two", &[("two.txt", Some(b"2\n"))]);
        let Some(at) = cut(&o, k) else { break };
        s.on_main("three", &[("three.txt", Some(b"3\n"))]);
        let end = s.gh_act(&o);
        if !matches!(end, ProgramOutcome::Passed { .. }) {
            bad.push(format!("停在 {at}：{end:?}"));
        }
        stops.push(at);
    }
    println!("停過 {stops:?}");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// 沒推上去的別的提交（接在自己併的上面的、只有形狀像自己併的）：主分支再動一次也不丟，停下，記的還是原本那個。
#[test]
fn merging_main_in_again_never_drops_what_was_not_noted_as_ours() {
    for alike in [false, true] {
        let (s, pr) = opened(&format!("ghc-cu-keep-{alike}"));
        let h = pr.head.clone();
        let o = s.gh_order(1, 6, "merge", Some(pr), &[h.as_str()]);
        s.on_main("one", &[("one.txt", Some(b"1\n"))]);
        act_with(&o, &mut |at| match at {
            "merge:synced" => Err("被砍了".into()),
            _ => Ok(()),
        })
        .unwrap_err();
        let c = s.control(1);
        let ours = read_ref(&c, REF_CARRIED).unwrap().unwrap();
        let args: &[&str] = if alike {
            &["commit", "-q", "--amend", "-m", "別的"]
        } else {
            &["commit", "-q", "--allow-empty", "-m", "別的"]
        };
        sh_git(&c, args);
        let kept = sh_git(&c, &["rev-parse", "HEAD"]);
        s.on_main("two", &[("two.txt", Some(b"2\n"))]);
        for _ in 0..2 {
            let end = s.gh_act(&o);
            let ProgramOutcome::Broken { reason, .. } = &end else {
                panic!("{end:?}")
            };
            assert!(reason.contains("對不上"), "{reason}");
            assert_eq!(sh_git(&c, &["rev-parse", "HEAD"]), kept, "alike={alike}");
            assert_eq!(read_ref(&c, REF_CARRIED).unwrap().as_ref(), Some(&ours));
        }
    }
}
