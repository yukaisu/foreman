//! 推分支、開 PR、等 CI、合併在任何兩個小步驟中間被砍，換一個執行編號重來，結果跟沒被砍一樣：
//! PR 剛好一張（假 GitHub 只收到一次開 PR）、合併剛好一次、遠端工作分支停在同一顆、主分支的內容一樣。
//!
//! 邊界：四個動作每個小步驟之間叫一次 `mark`（正式是空的），GitHub 回錯重查前也叫一次。這裡讓第 k 個回錯——動作就停在
//! 那裡、不做後面的（跟被強制砍掉一樣，只是沒真的砍行程）——再用新的執行編號從頭叫一次。被砍那次沒交回結果，所以重來
//! 那張派工單帶的 PR 是上一格交回的那一列（開 PR 被砍時資料檔還沒有 PR，重來照樣帶 `None`）。
//! 另走一遍「每格開頭 GitHub 先回錯一次」，把重查前那個 `mark` 也砍到。
//! 主分支往前走時合併那格自己併主分支：每個小步驟（算合併結果 → 存提交 → 換掉控制程式那份 → 同步 AI 那份 → 推上去 → 看 CI →
//! 合併）各砍一次重來，合併仍一次、併主分支的提交只做一個、主分支內容一樣；另砍在換掉控制程式那份之後、重來前主分支再多一個提交，
//! 最後只推新做的那一個。文字衝突那條（放進 AI 那份前後）各砍一次，重來交回同一個衝突、AI 那份有記號。
//! 保護不到：git 或 gh 自己寫到一半的那一刻；巡查那一側被砍（tests/github_flow.rs、run_and_worker_kill.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{PrSaid, ProgramOutcome};
use std::cell::Cell;
use workspace_common::{Site, act_with, now_ms, pr_of, sh_git, site};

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

#[test]
fn crash_around_handing_a_conflict_to_the_ai_reports_the_same_conflict() {
    use foreman::workspace::{REF_AI_HEAD, REF_MERGING, read_ref};
    let mut count = 0;
    for k in 1.. {
        let s = site(&format!("ghc-conflict-{k}"));
        let h = s.coded(1, "pub fn a() { 1; }\n");
        s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[]));
        let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
        let m = s.on_main("same", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
        let seen = Cell::new(0);
        let first = act_with(
            &s.gh_order(1, 6, "merge", Some(pr.clone()), &[&h]),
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
            count = k - 1;
            break;
        }
        let again = act_with(
            &s.gh_order(1, 16, "merge", Some(pr), &[&h]),
            &mut |_| Ok(()),
        )
        .unwrap();
        assert!(
            matches!(&again, ProgramOutcome::Conflict { reason, .. } if reason.contains("src/lib.rs")),
            "第 {k} 個砍掉重來：{again:?}"
        );
        let text = std::fs::read_to_string(s.ai(1).join("src/lib.rs")).unwrap();
        assert!(text.contains("<<<<<<< "), "第 {k} 個砍掉重來：{text}");
        assert_eq!(
            read_ref(&s.control(1), REF_MERGING).unwrap().as_deref(),
            Some(m.as_str())
        );
        assert_eq!(
            read_ref(&s.control(1), REF_AI_HEAD).unwrap().as_deref(),
            Some(h.as_str())
        );
        assert!(k < 20, "停不下來");
    }
    assert!(
        count >= 2,
        "衝突那條至少經過看 PR、放進 AI 那份兩個小步驟：{count}"
    );
}
