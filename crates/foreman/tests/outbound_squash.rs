//! 推之前把還沒推的提交壓成一顆（`github/push.rs` 的 `squash_unpushed`）：AI 第一輪寫進誘餌、第二輪刪掉，
//! 推上去的分支歷史裡每一顆都找不到它；衝突解完那顆帶的主分支那個照樣是壓出來那顆的上一個；
//! 壓完下一輪取回照常（`ai-head` 跟著換）；在每個小步驟之間被砍、重來結果一樣。
//!
//! 邊界：假 gitleaks、假遠端（光禿 repo）、假 GitHub。拿掉壓成一顆，第一列會紅（第二輪也推不上去：舊那顆還帶著誘餌）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::ProgramOutcome;
use foreman::workspace::{REF_AI_HEAD, REF_BASE, read_ref};
use std::cell::Cell;
use workspace_common::fake_gitleaks::MARK;
use workspace_common::{Site, act_with, assert_passed, failed, pr_of, sh_git, site};

const BRANCH: &str = "foreman/1217-1";

fn rev(s: &Site, what: &str) -> String {
    sh_git(&s.control(1), &["rev-parse", what])
        .trim()
        .to_string()
}

fn parents(dir: &std::path::Path, c: &str) -> Vec<String> {
    sh_git(dir, &["rev-list", "--parents", "-n", "1", c])
        .split_whitespace()
        .skip(1)
        .map(str::to_string)
        .collect()
}

/// 寫進誘餌、推不上去、退回；再刪掉、取回：控制程式那份有兩顆沒推的。回（base, 第二輪取回後的 HEAD 內容）。
fn wrote_then_removed(s: &Site) -> String {
    let decoy = format!("{MARK}dddd");
    s.coded(1, &format!("pub fn a() {{ \"{decoy}\"; }}\n"));
    let why = failed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    assert!(why.contains("src/lib.rs 第 1 行"), "{why}");
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    assert_passed(s.act(1, 5, "collect-changes"));
    assert_eq!(s.commits(1), 2);
    rev(s, "HEAD^{tree}")
}

#[test]
fn a_key_written_then_removed_never_reaches_the_remote_history() {
    let s = site("sq-basic");
    let tree = wrote_then_removed(&s);
    assert_passed(s.gh_act(&s.gh_order(1, 6, "push-branch", None, &[])));
    let pushed = s.remote_branch(BRANCH).unwrap();
    let log = sh_git(&s.remote, &["log", "-p", BRANCH, "--not", "main"]);
    assert!(!log.contains(MARK), "誘餌在推上去的歷史裡：{log}");
    // 只有一顆、上一個是開分支那顆、內容就是第二輪的。
    let control = s.control(1);
    let base = read_ref(&control, REF_BASE).unwrap().unwrap();
    assert_eq!(parents(&control, &pushed), vec![base]);
    assert_eq!(rev(&s, "HEAD"), pushed);
    assert_eq!(rev(&s, "HEAD^{tree}"), tree);
    let msg = sh_git(&control, &["log", "-1", "--format=%B", "HEAD"]);
    assert!(
        msg.starts_with("工作 1 的標題\n\n壓成一顆（原本 2 顆）"),
        "{msg}"
    );
    // ai-head 跟著換：下一輪取回照常、只往前推一顆（推過的不再壓）。
    assert_eq!(
        read_ref(&control, REF_AI_HEAD).unwrap().as_deref(),
        Some(pushed.as_str())
    );
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 3; }\n").unwrap();
    assert_passed(s.act(1, 7, "collect-changes"));
    assert_passed(s.gh_act(&s.gh_order(1, 8, "push-branch", None, &[])));
    let next = s.remote_branch(BRANCH).unwrap();
    assert_eq!(parents(&control, &next), vec![pushed]);
}

/// 衝突解完那顆（兩個上一個）之後 AI 又改一輪：壓出來那顆的上一個是推過的那顆與主分支那個，主分支上的不重查。
#[test]
fn the_main_commit_from_a_resolved_conflict_stays_a_parent() {
    let s = site("sq-merge");
    let h = s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
    // 主分支那顆另加一個帶誘餌的檔：已經公開的，不該擋。
    let m = s.on_main(
        "same",
        &[
            ("src/lib.rs", Some(b"pub fn a() { 9; }\n")),
            ("main.txt", Some(format!("{MARK}eeee\n").as_bytes())),
        ],
    );
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
    assert!(matches!(o, ProgramOutcome::Conflict { .. }), "{o:?}");
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 10; }\n").unwrap();
    assert_passed(s.act(1, 7, "collect-changes"));
    std::fs::write(s.ai(1).join("src/more.rs"), "pub fn b() {}\n").unwrap();
    assert_passed(s.act(1, 8, "collect-changes"));
    assert_passed(s.gh_act(&s.gh_order(1, 9, "push-branch", None, &[])));
    let pushed = s.remote_branch(BRANCH).unwrap();
    assert_eq!(parents(&s.control(1), &pushed), vec![h, m]);
    assert_eq!(
        sh_git(&s.control(1), &["show", &format!("{pushed}:src/lib.rs")]),
        "pub fn a() { 10; }\n"
    );
}

/// 壓成一顆每個小步驟之間被砍、換執行編號重來：推上去的一樣只有一顆、內容一樣、ai-head 對得上、記號收乾淨。
#[test]
fn squashing_crashed_anywhere_ends_the_same() {
    let mut k = 1;
    loop {
        let s = site(&format!("sq-crash-{k}"));
        let tree = wrote_then_removed(&s);
        let seen = Cell::new(0);
        let r = act_with(&s.gh_order(1, 6, "push-branch", None, &[]), &mut |_| {
            seen.set(seen.get() + 1);
            if seen.get() == k {
                Err("被砍了".to_string())
            } else {
                Ok(())
            }
        });
        let hit = seen.get() >= k;
        if hit {
            assert!(r.is_err(), "第 {k} 個 mark 回錯卻沒停：{r:?}");
            assert_passed(s.gh_act(&s.gh_order(1, 16, "push-branch", None, &[])));
        } else {
            assert_passed(r.unwrap());
        }
        let control = s.control(1);
        let pushed = s.remote_branch(BRANCH).unwrap();
        let base = read_ref(&control, REF_BASE).unwrap().unwrap();
        assert_eq!(parents(&control, &pushed), vec![base], "第 {k} 個");
        assert_eq!(rev(&s, "HEAD"), pushed, "第 {k} 個");
        assert_eq!(rev(&s, "HEAD^{tree}"), tree, "第 {k} 個");
        assert_eq!(
            read_ref(&control, REF_AI_HEAD).unwrap().as_deref(),
            Some(pushed.as_str()),
            "第 {k} 個"
        );
        assert_eq!(
            read_ref(&control, "refs/foreman/squash-from").unwrap(),
            None,
            "第 {k} 個"
        );
        if !hit {
            break;
        }
        k += 1;
    }
    assert!(k > 3, "壓成一顆該經過好幾個 mark，只有 {k}");
}
