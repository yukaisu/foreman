//! 推之前把還沒推的提交壓成一顆（`github/push.rs` 的 `squash_unpushed`）：AI 第一輪寫進誘餌、第二輪刪掉，
//! 推上去的分支歷史裡每一顆都找不到它；衝突解完那顆帶的主分支那個照樣是壓出來那顆的上一個；
//! 壓完下一輪取回照常（`ai-head` 跟著換）；在每個小步驟之間被砍、重來結果一樣，改按〔送回去修〕也照常推得上去。
//! 衝突解完那顆（兩個上一個，走 `--remerge-diff`）裡 AI 寫的誘餌照樣查到；合併那格自己併、還沒推上去的那顆不被壓掉
//! （合併那格靠它的編號認版本）。
//!
//! 邊界：假 gitleaks、假遠端（光禿 repo）、假 GitHub。拿掉壓成一顆，第一列會紅（第二輪也推不上去：舊那顆還帶著誘餌）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::PrSaid;
use foreman::engine::program::message::ProgramOutcome;
use foreman::workspace::{REF_AI_HEAD, REF_BASE, REF_CARRIED, REF_COLLECTED, read_ref, set_ref};
use std::cell::Cell;
use workspace_common::fake_gitleaks::MARK;
use workspace_common::{
    Site, act_with, assert_passed, broken, failed, now_ms, pr_of, sh_git, site,
};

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

/// 衝突解完那顆（兩個上一個）：解衝突那一行、解衝突時另加的新檔裡的誘餌都查得到，遠端不動。
/// 拿掉兩個上一個那條路（`--remerge-diff`）改成跟一個上一個一樣比，這支會紅。
#[test]
fn a_decoy_in_a_conflict_resolution_is_caught() {
    for (k, files) in [
        vec![("src/lib.rs", format!("pub fn a() {{ \"{MARK}ffff\"; }}\n"))],
        vec![
            ("src/lib.rs", "pub fn a() { 10; }\n".to_string()),
            ("src/new.rs", format!("// {MARK}gggg\n")),
        ],
    ]
    .into_iter()
    .enumerate()
    {
        let s = site(&format!("sq-resolve-{k}"));
        let h = s.coded(1, "pub fn a() { 1; }\n");
        assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
        let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
        s.on_main("same", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
        let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
        assert!(matches!(o, ProgramOutcome::Conflict { .. }), "{o:?}");
        for (path, text) in &files {
            std::fs::write(s.ai(1).join(path), text).unwrap();
        }
        assert_passed(s.act(1, 7, "collect-changes"));
        assert_eq!(
            parents(&s.control(1), "HEAD").len(),
            2,
            "第 {k} 種：該是衝突解完那顆"
        );
        let why = failed(s.gh_act(&s.gh_order(1, 8, "push-branch", None, &[])));
        let want = ["src/lib.rs 第 1 行", "src/new.rs 第 1 行"][k];
        assert!(why.contains(want), "第 {k} 種：{why}");
        assert_eq!(
            s.remote_branch(BRANCH).as_deref(),
            Some(h.as_str()),
            "第 {k} 種：推了"
        );
    }
}

/// 合併那格自己併主分支做出的那顆（`refs/foreman/carried`）還沒推上去，AI 又改一輪：這次不壓，
/// 那顆照樣在推上去的歷史裡、`carried` 還指著它（合併那格靠它認「這一版是程式自己併的」）。
/// 拿掉「範圍裡有 carried 那顆就不壓」，壓出來那顆換掉它，這支會紅。
#[test]
fn the_merge_steps_own_commit_is_not_squashed_away() {
    let s = site("sq-carried");
    let h = s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let pr = PrSaid {
        updated_at: Some(now_ms()),
        ..pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])))
    };
    s.on_main("news", &[("news.txt", Some("別件的\n".as_bytes()))]);
    // 沒給 gitleaks：併好了、推不上去，停在這裡（`carried` 記著、遠端還是 h）。
    let mut o = s.gh_order(1, 6, "merge", Some(pr), &[&h]);
    o.outbound = None;
    broken(s.gh_act(&o));
    let control = s.control(1);
    let x = read_ref(&control, REF_CARRIED)
        .unwrap()
        .expect("合併那格該記下自己併的那顆");
    assert_eq!(s.remote_branch(BRANCH).as_deref(), Some(h.as_str()));
    std::fs::write(s.ai(1).join("src/more.rs"), "pub fn b() {}\n").unwrap();
    assert_passed(s.act(1, 7, "collect-changes"));
    assert_passed(s.gh_act(&s.gh_order(1, 8, "push-branch", None, &[])));
    let pushed = s.remote_branch(BRANCH).unwrap();
    assert_eq!(
        parents(&control, &pushed),
        vec![x.clone()],
        "自己併的那顆被壓掉了"
    );
    assert_eq!(read_ref(&control, REF_CARRIED).unwrap(), Some(x));
}

/// 壓成一顆每個小步驟之間被砍、換執行編號重來：推上去的一樣只有一顆、內容一樣、ai-head 與 collected 對得上、記號收乾淨。
#[test]
fn squashing_crashed_anywhere_ends_the_same() {
    let mut k = 1;
    loop {
        let s = site(&format!("sq-crash-{k}"));
        let tree = wrote_then_removed(&s);
        set_ref(&s.control(1), REF_COLLECTED, &rev(&s, "HEAD")).unwrap();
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
        for name in [REF_AI_HEAD, REF_COLLECTED] {
            assert_eq!(
                read_ref(&control, name).unwrap().as_deref(),
                Some(pushed.as_str()),
                "第 {k} 個：{name}"
            );
        }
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

/// 壓成一顆每個小步驟之間被砍，接著不重來、按〔送回去修〕：AI 又改了內容、取回、推分支都要過，
/// 推上去的是新內容、記號收乾淨，誘餌照樣不在遠端歷史裡。不數顆數：被砍在推完之後那一點，遠端本來就會多一顆。
#[test]
fn squashing_crashed_anywhere_then_sent_back_still_pushes() {
    let mut k = 1;
    loop {
        let s = site(&format!("sq-back-{k}"));
        wrote_then_removed(&s);
        set_ref(&s.control(1), REF_COLLECTED, &rev(&s, "HEAD")).unwrap();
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
        if !hit {
            assert_passed(r.unwrap());
            break;
        }
        assert!(r.is_err(), "第 {k} 個 mark 回錯卻沒停：{r:?}");
        // 送回去修：AI 又改一次。
        std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 7; }\n").unwrap();
        let got = s.act(1, 7, "collect-changes");
        assert!(
            matches!(got, ProgramOutcome::Passed { .. }),
            "第 {k} 個：取回 {got:?}"
        );
        let got = s.gh_act(&s.gh_order(1, 8, "push-branch", None, &[]));
        assert!(
            matches!(got, ProgramOutcome::Passed { .. }),
            "第 {k} 個：推分支 {got:?}"
        );
        let control = s.control(1);
        let pushed = s.remote_branch(BRANCH).unwrap();
        assert_eq!(rev(&s, "HEAD"), pushed, "第 {k} 個");
        let file = sh_git(&s.remote, &["show", &format!("{pushed}:src/lib.rs")]);
        assert_eq!(file, "pub fn a() { 7; }\n", "第 {k} 個");
        let log = sh_git(&s.remote, &["log", "-p", BRANCH, "--not", "main"]);
        assert!(!log.contains(MARK), "第 {k} 個：誘餌在推上去的歷史裡");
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
        k += 1;
    }
    assert!(k > 3, "壓成一顆該經過好幾個 mark，只有 {k}");
}

/// 換版前就卡住的工作：補完 `ai-head` 之後、刪記號之前被砍，舊版的取回不收拾，已經在壓出來那顆上又存了一顆。
/// 換新版之後推分支要認得出補過了（`ai-head` 已經不是舊 HEAD）、刪記號照常推。
#[test]
fn a_job_stuck_before_the_upgrade_after_the_ai_head_was_fixed_still_pushes() {
    let s = site("sq-old-stuck");
    wrote_then_removed(&s);
    let control = s.control(1);
    let old = rev(&s, "HEAD");
    // 停在 push:squash-ai-head：分支與 ai-head 都換到 S，記號還在。
    let r = act_with(&s.gh_order(1, 6, "push-branch", None, &[]), &mut |m| {
        if m == "push:squash-ai-head" {
            Err("被砍了".to_string())
        } else {
            Ok(())
        }
    });
    assert!(r.is_err(), "{r:?}");
    assert_eq!(
        read_ref(&control, "refs/foreman/squash-from").unwrap(),
        Some(old.clone())
    );
    // 舊版取回：不看記號，照常在 S 上存一顆。
    sh_git(&control, &["update-ref", "-d", "refs/foreman/squash-from"]);
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 7; }\n").unwrap();
    assert_passed(s.act(1, 7, "collect-changes"));
    set_ref(&control, "refs/foreman/squash-from", &old).unwrap();
    assert_passed(s.gh_act(&s.gh_order(1, 8, "push-branch", None, &[])));
    let pushed = s.remote_branch(BRANCH).unwrap();
    assert_eq!(rev(&s, "HEAD"), pushed);
    assert_eq!(
        read_ref(&control, "refs/foreman/squash-from").unwrap(),
        None
    );
    let log = sh_git(&s.remote, &["log", "-p", BRANCH, "--not", "main"]);
    assert!(!log.contains(MARK), "誘餌在推上去的歷史裡");
}

/// 停在 `push:squashed` 之後送回去修，取回收拾到一半又被砍：要回錯（正式環境被砍不寫結果、控制程式重派），不能變成那句說明。
#[test]
fn cut_while_collect_finishes_the_squash_is_retried_not_stopped() {
    let s = site("sq-cut-collect");
    wrote_then_removed(&s);
    let r = act_with(&s.gh_order(1, 6, "push-branch", None, &[]), &mut |m| {
        if m == "push:squashed" {
            Err("被砍了".to_string())
        } else {
            Ok(())
        }
    });
    assert!(r.is_err(), "{r:?}");
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 7; }\n").unwrap();
    let got = act_with(&s.order(1, 7, "collect-changes"), &mut |m| {
        if m == "push:squash-ai-head" {
            Err("被砍了".to_string())
        } else {
            Ok(())
        }
    });
    assert!(got.is_err(), "被砍在取回的收拾裡卻回了結果：{got:?}");
}

/// 分支換到 S 之後被別的東西換成內容不同的一顆、`ai-head` 還是舊 HEAD：說不出發生什麼，推分支與取回都停下，記號留著。
#[test]
fn an_unexplained_half_squash_still_stops() {
    let s = site("sq-unclear");
    wrote_then_removed(&s);
    let control = s.control(1);
    let old = rev(&s, "HEAD");
    let r = act_with(&s.gh_order(1, 6, "push-branch", None, &[]), &mut |m| {
        if m == "push:squashed" {
            Err("被砍了".to_string())
        } else {
            Ok(())
        }
    });
    assert!(r.is_err(), "{r:?}");
    // 別的東西在 S 上動了分支（內容不同），ai-head 還是舊 HEAD。
    std::fs::write(control.join("src/lib.rs"), "pub fn a() { 9; }\n").unwrap();
    sh_git(&control, &["commit", "-qam", "someone else"]);
    let got = act_with(&s.gh_order(1, 7, "push-branch", None, &[]), &mut |_| Ok(()));
    assert!(
        got.as_ref()
            .is_err_and(|e| e.contains("AI 那份記的還是舊的")),
        "推分支 {got:?}"
    );
    assert_eq!(
        read_ref(&control, "refs/foreman/squash-from").unwrap(),
        Some(old.clone())
    );
    // 字也要對：取回沒收拾的話一樣是沒做完，只是說成「AI 那份沒跟上」。
    let why = broken(s.act(1, 8, "collect-changes"));
    assert!(why.contains("AI 那份記的還是舊的"), "取回 {why}");
    assert_eq!(
        read_ref(&control, "refs/foreman/squash-from").unwrap(),
        Some(old)
    );
}
