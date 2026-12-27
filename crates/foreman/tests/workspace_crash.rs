//! 開資料夾、開分支、取回在任何兩個小步驟中間被砍，換一個執行編號重來，結果跟沒被砍一樣：
//! 提交不多一顆、工作分支的內容一樣、AI 那份的檔一樣、資料夾旁邊不留半份。
//!
//! 邊界：三個動作每個小步驟之間叫一次 `mark`（正式是空的）。這裡讓第 k 個回錯——動作就停在那裡、不做後面的
//! （跟被強制砍掉一樣，只是沒真的砍行程）——再用新的執行編號從頭叫一次。每個動作從第 1 個砍到最後一個。
//! 另有一列：git 寫到一半被強制砍會留下的鎖檔（`index.lock`、工作分支與 `refs/foreman/` 的 `.lock`）先放好再重來，要照樣過。
//! 另有一列：合併那格遇到文字衝突、AI 解好之後，取回（帶主分支那個提交當第二個上一個）每兩步中間各砍一次，
//! 重來後取回的提交仍只有一個、兩個上一個是原本的與主分支那個、`refs/foreman/merging` 刪掉了。
//! 保護不到：git 自己寫到一半的那一刻（靠它留下的鎖檔那一列）；工人與巡查那一側被砍（tests/workspace_flow.rs、
//! run_and_worker_kill.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::workspace::{REF_AI_HEAD, REF_AI_TREE, REF_BASE, read_ref, tree_of};
use std::cell::Cell;
use std::collections::BTreeMap;
use workspace_common::{Site, act_with, assert_passed, files, sh_git, site};

const ACTIONS: [&str; 3] = ["open-workspace", "open-branch", "collect-changes"];

/// 走完的樣子：工作分支上的提交數與內容、AI 那份的檔、放兩份資料夾的上層各有哪些項目。
#[derive(Debug, PartialEq, Eq)]
struct End {
    commits: usize,
    tree: String,
    branch: Option<String>,
    ai: BTreeMap<String, String>,
    control: BTreeMap<String, String>,
    beside: Vec<String>,
    /// `ai-tree` 是 `ai-head` 那顆的內容（下一格開始前的還原照 `ai-tree`，停在舊的會把取回的改動倒退）。
    synced: bool,
}

fn end(s: &Site) -> End {
    let control = s.control(1);
    let list = |dir: &std::path::Path| {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let mut beside = list(&s.places.work);
    beside.extend(list(&s.places.repos));
    End {
        commits: s.commits(1),
        tree: sh_git(&control, &["rev-parse", "HEAD^{tree}"])
            .trim()
            .to_string(),
        branch: foreman::workspace::branch(&control).unwrap(),
        ai: files(&s.ai(1)),
        control: files(&control),
        beside,
        synced: match (
            read_ref(&control, REF_AI_HEAD).unwrap(),
            read_ref(&control, REF_AI_TREE).unwrap(),
        ) {
            (Some(head), Some(tree)) => tree_of(&control, &head).unwrap() == tree,
            _ => false,
        },
    }
}

/// AI 在兩格之間做的事：計畫階段寫草稿，實作階段改檔、加可執行檔、刪檔。
fn ai_plans(s: &Site) {
    std::fs::write(s.ai(1).join("draft.md"), "草稿\n").unwrap();
}

fn ai_codes(s: &Site) {
    let ai = s.ai(1);
    std::fs::write(ai.join("src/lib.rs"), "pub fn a() { b() }\n").unwrap();
    workspace_common::write_exec(&ai.join("tool.sh"), "#!/bin/sh\n");
    std::fs::remove_file(ai.join("README.md")).unwrap();
}

/// 照順序走三個動作。`crash`：在第幾個動作（0～2）的第幾個 `mark`（從 1 算）砍一次，重來用新的執行編號。
/// 回各動作經過幾個 `mark`、砍到了沒。
fn walk(s: &Site, crash: Option<(usize, usize)>) -> (Vec<usize>, bool) {
    let mut counts = Vec::new();
    let mut hit = false;
    let mut run = 1;
    for (i, action) in ACTIONS.iter().enumerate() {
        match i {
            1 => ai_plans(s),
            2 => ai_codes(s),
            _ => {}
        }
        if let Some((at, k)) = crash
            && at == i
        {
            let seen = Cell::new(0);
            let order = s.order(1, run, action);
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
        }
        let seen = Cell::new(0);
        let order = s.order(1, run, action);
        let outcome = act_with(&order, &mut |_| {
            seen.set(seen.get() + 1);
            Ok(())
        })
        .unwrap_or_else(|e| panic!("{action} 重來出錯：{e}"));
        assert_passed(outcome);
        counts.push(seen.get());
        run += 1;
    }
    (counts, hit)
}

#[test]
fn crash_between_every_small_step_and_redo_gives_the_same_result() {
    let clean_site = site("crash-clean");
    let (counts, _) = walk(&clean_site, None);
    let clean = end(&clean_site);
    assert_eq!(clean.commits, 1);
    assert!(clean.synced, "沒砍時 ai-tree 就該是 ai-head 的內容");
    assert!(clean.ai.contains_key("tool.sh") && !clean.ai.contains_key("draft.md"));
    assert!(
        counts.iter().all(|n| *n >= 3),
        "每個動作至少三個小步驟：{counts:?}"
    );

    let mut failures = Vec::new();
    let mut runs = 0;
    for (i, action) in ACTIONS.iter().enumerate() {
        for k in 1..=counts[i] {
            let s = site(&format!("crash-{i}-{k}"));
            let (_, hit) = walk(&s, Some((i, k)));
            if !hit {
                failures.push(format!("{action} 第 {k} 個：沒砍到"));
                continue;
            }
            runs += 1;
            let got = end(&s);
            // 兩個場地的路徑不同，分支名、內容、檔都只跟輸入有關，可以直接比。
            if got != clean {
                failures.push(format!(
                    "{action} 第 {k} 個之後砍掉重來：\n  乾淨：{clean:?}\n  現在：{got:?}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    println!(
        "三個動作各經過 {counts:?} 個小步驟，從第 1 個砍到最後一個，真的砍到 {runs} 次，結果都跟沒砍一樣"
    );
}

#[test]
fn leftover_git_lock_files_do_not_block_a_redo() {
    let s = site("locks");
    assert_passed(s.act(1, 1, "open-workspace"));
    assert_passed(s.act(1, 2, "open-branch"));
    ai_codes(&s);
    let git = s.control(1).join(".git");
    let branch = foreman::workspace::branch(&s.control(1)).unwrap().unwrap();
    // git 寫到一半被強制砍會留下這幾個。
    let locks = [
        git.join("index.lock"),
        git.join(format!("refs/heads/{branch}.lock")),
        git.join("refs/foreman/ai-head.lock"),
        git.join("HEAD.lock"),
    ];
    for l in &locks {
        std::fs::create_dir_all(l.parent().unwrap()).unwrap();
        std::fs::write(l, "").unwrap();
    }
    assert_passed(s.act(1, 3, "collect-changes"));
    assert_eq!(s.commits(1), 1);
    for l in &locks {
        assert!(!l.exists(), "{} 該刪掉", l.display());
    }
    assert!(read_ref(&s.control(1), REF_BASE).unwrap().is_some());
}

/// 收尾在每個小步驟中間被砍、換執行編號重來：結果跟沒被砍一樣（兩份資料夾與改名留著的舊份都不在、
/// 重建資料檔留下的 `.old-` 還在、合併過的遠端分支刪掉）。
#[test]
fn cleanup_crashed_between_any_two_steps_ends_the_same() {
    fn ready(name: &str) -> (workspace_common::Site, String) {
        let s = site(name);
        s.opened(1);
        ai_codes(&s);
        assert_passed(s.act(1, 3, "collect-changes"));
        let head = s.push(1);
        std::fs::create_dir_all(s.places.work.join("j1.kept-5")).unwrap();
        std::fs::create_dir_all(s.places.repos.join("j1.old-1")).unwrap();
        std::fs::write(s.places.work.join("j1.owner"), "{}").unwrap();
        // 收尾刪東西之前自己問 GitHub：那裡也真的合併成這一版。
        let b = foreman::workspace::branch(&s.control(1)).unwrap().unwrap();
        s.hub_pr(1, &b, Some(&head));
        (s, head)
    }
    fn order(
        s: &workspace_common::Site,
        run: u64,
        head: &str,
    ) -> foreman::engine::program::message::ProgramOrder {
        let said = foreman::store::PrSaid {
            number: 1,
            url: "https://github.com/fake/demo/pull/1".to_string(),
            head: head.to_string(),
            state: "merged".to_string(),
            updated_at: None,
            carried: false,
            others: None,
            latest: false,
            local_only: false,
            resolved: None,
            only_you: None,
        };
        let mut o = s.gh_order(1, run, "cleanup", Some(said), &[]);
        if let Some(ws) = &mut o.workspace {
            ws.pr = Some(foreman::engine::program::message::OrderPr {
                state: "merged".to_string(),
                head: head.to_string(),
            });
        }
        o
    }
    fn end(s: &workspace_common::Site, b: &str) -> (Vec<String>, Vec<String>, Option<String>) {
        let list = |dir: &std::path::Path| {
            let mut v: Vec<String> = std::fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        };
        (
            list(&s.places.work),
            list(&s.places.repos),
            s.remote_branch(b),
        )
    }
    let (clean_site, head) = ready("cleanup-clean");
    let b = foreman::workspace::branch(&clean_site.control(1))
        .unwrap()
        .unwrap();
    let seen = Cell::new(0);
    assert_passed(
        act_with(&order(&clean_site, 10, &head), &mut |_| {
            seen.set(seen.get() + 1);
            Ok(())
        })
        .unwrap(),
    );
    let steps = seen.get();
    assert!(steps >= 4, "收尾至少四個小步驟：{steps}");
    let clean = end(&clean_site, &b);
    assert_eq!(clean, (Vec::new(), vec!["j1.old-1".to_string()], None));
    for k in 1..=steps {
        let (s, head) = ready(&format!("cleanup-crash-{k}"));
        let n = Cell::new(0);
        let cut = act_with(&order(&s, 10, &head), &mut |_| {
            n.set(n.get() + 1);
            if n.get() == k {
                Err("被砍了".to_string())
            } else {
                Ok(())
            }
        });
        assert!(cut.is_err(), "第 {k} 個 mark 回錯，收尾卻沒停");
        assert_passed(act_with(&order(&s, 11, &head), &mut |_| Ok(())).unwrap());
        assert_eq!(end(&s, &b), clean, "第 {k} 個之後砍掉重來");
    }
}

/// 衝突解好取回之後的樣子。
#[derive(Debug)]
struct Resolved {
    /// 工作分支那一顆的上一個提交們。
    parents: Vec<String>,
    /// 你同意的那一版、主分支那個提交。
    h: String,
    m: String,
    /// `refs/foreman/merging` 還在不在。
    merging: bool,
    /// 工作分支上 `src/lib.rs` 的內容。
    text: String,
}

/// 合併那格交回衝突、AI 把衝突解好之後的取回：第 `crash` 個 mark 砍一次（`None` 不砍）再重來。
/// 回經過幾個 mark、砍到了沒、（工作分支那一顆的上一個提交們, 你同意的那一版, 主分支那個, merging 還在不在, 內容）。
fn resolved_collect(s: &Site, crash: Option<usize>) -> (usize, bool, Resolved) {
    use foreman::engine::program::message::ProgramOutcome;
    use foreman::workspace::REF_MERGING;
    let h = s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let pr = workspace_common::pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
    let m = s.on_main("same", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
    assert!(matches!(o, ProgramOutcome::Conflict { .. }), "{o:?}");
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 10; }\n").unwrap();
    let mut hit = false;
    let mut run = 7;
    if let Some(k) = crash {
        let seen = Cell::new(0);
        let r = act_with(&s.order(1, run, "collect-changes"), &mut |_| {
            seen.set(seen.get() + 1);
            if seen.get() == k {
                Err("被砍了".to_string())
            } else {
                Ok(())
            }
        });
        if seen.get() >= k {
            assert!(r.is_err(), "第 {k} 個 mark 回錯卻沒停：{r:?}");
            hit = true;
        }
        run += 10;
    }
    let seen = Cell::new(0);
    let o = act_with(&s.order(1, run, "collect-changes"), &mut |_| {
        seen.set(seen.get() + 1);
        Ok(())
    })
    .unwrap();
    assert_passed(o);
    let control = s.control(1);
    let head = sh_git(&control, &["rev-parse", "HEAD"]).trim().to_string();
    let parents: Vec<String> = sh_git(&control, &["rev-list", "--parents", "-n", "1", &head])
        .split_whitespace()
        .skip(1)
        .map(str::to_string)
        .collect();
    let merging = read_ref(&control, REF_MERGING).unwrap().is_some();
    let text = sh_git(&control, &["show", "HEAD:src/lib.rs"]);
    (
        seen.get(),
        hit,
        Resolved {
            parents,
            h,
            m,
            merging,
            text,
        },
    )
}

#[test]
fn collecting_a_resolved_conflict_crashed_anywhere_makes_one_commit_with_both_parents() {
    let (
        count,
        _,
        Resolved {
            parents,
            h,
            m,
            merging,
            text,
        },
    ) = resolved_collect(&site("wsc-merging-clean"), None);
    assert_eq!(parents, [h, m]);
    assert!(!merging, "存好、推進之後刪掉 merging");
    assert_eq!(text, "pub fn a() { 10; }\n");
    let mut runs = 0;
    for k in 1..=count {
        let (
            _,
            hit,
            Resolved {
                parents,
                h,
                m,
                merging,
                text,
            },
        ) = resolved_collect(&site(&format!("wsc-merging-{k}")), Some(k));
        assert!(hit, "第 {k} 個沒砍到");
        runs += 1;
        assert_eq!(
            parents,
            [h, m],
            "第 {k} 個之後砍掉重來：上一個提交們不對（多做了一個或少帶主分支）"
        );
        assert!(!merging, "第 {k} 個之後砍掉重來：merging 沒刪");
        assert_eq!(text, "pub fn a() { 10; }\n");
    }
    assert!(runs >= 6, "取回經過 {count} 個小步驟");
}
