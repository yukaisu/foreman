//! 推分支、開 PR、等 CI、合併在任何兩個小步驟中間被砍，換一個執行編號重來，結果跟沒被砍一樣：
//! PR 剛好一張（假 GitHub 只收到一次開 PR）、合併剛好一次、遠端工作分支停在同一顆、主分支的內容一樣。
//!
//! 邊界：四個動作每個小步驟之間叫一次 `mark`（正式是空的），GitHub 回錯重查前也叫一次。這裡讓第 k 個回錯——動作就停在
//! 那裡、不做後面的（跟被強制砍掉一樣，只是沒真的砍行程）——再用新的執行編號從頭叫一次。被砍那次沒交回結果，所以重來
//! 那張派工單帶的 PR 是上一格交回的那一列（開 PR 被砍時資料檔還沒有 PR，重來照樣帶 `None`）。
//! 另走一遍「每格開頭 GitHub 先回錯一次」，把重查前那個 `mark` 也砍到。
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
