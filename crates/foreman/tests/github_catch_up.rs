//! 合併那格遇到主分支往前走：自己把主分支併進來、等那一版的 CI 綠了才合；文字衝突交回 AI；別種衝突停下。
//! 直接叫合併那格（`engine/program/github/merge.rs`），用本機的假遠端（光禿 repo）加假 GitHub（`github/fake.rs`）。
//! 另守 `git merge-tree` 輸出的分法（拿這台 git 實際的輸出，`tests/fixtures/merge_tree/`）。
//!
//! 邊界：動作與假 GitHub 是正式程式，git 是真的。保護不到：巡查怎麼組派工單、衝突退回實作後取回（`github_flow.rs`）、
//! 每兩步中間被砍（`github_crash.rs`）、真的 GitHub（第 12 條在練習 repo 驗）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{PrSaid, ProgramOutcome};
use foreman::github::fake::Ci as FakeCi;
use foreman::workspace::merge_tree::parse;
use foreman::workspace::{REF_AI_HEAD, REF_MERGING, read_ref};
use std::path::Path;
use workspace_common::{Site, assert_passed, broken, failed, now_ms, pr_of, sh_git, site};

const BRANCH: &str = "foreman/1217-1";

/// 推上去、開好 PR：回那一列。
fn opened_pr(s: &Site) -> PrSaid {
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let o = s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[]));
    PrSaid {
        updated_at: Some(now_ms()),
        ..pr_of(&o)
    }
}

/// 開資料夾與分支，AI 那份照 `files` 改（內容是 `None` 的刪掉），取回：回工作分支上那一版。
fn coded_with(s: &Site, files: &[(&str, Option<&[u8]>)]) -> String {
    s.opened(1);
    for (p, body) in files {
        let full = s.ai(1).join(p);
        match body {
            Some(b) => {
                std::fs::create_dir_all(full.parent().unwrap()).unwrap();
                std::fs::write(full, b).unwrap();
            }
            None => std::fs::remove_file(full).unwrap(),
        }
    }
    assert_passed(s.act(1, 3, "collect-changes"));
    git(&s.control(1), &["rev-parse", "HEAD"])
}

/// 在主分支上直接多一個提交（學別件工作先合進去）：照 `files` 改，內容是 `None` 的刪掉。回那一個提交。
fn on_main(s: &Site, tag: &str, files: &[(&str, Option<&[u8]>)]) -> String {
    let tmp = s.dir.join(format!("main-{tag}"));
    let _ = std::fs::remove_dir_all(&tmp);
    sh_git(
        &s.dir,
        &[
            "clone",
            "-q",
            "-b",
            "main",
            s.remote.to_str().unwrap(),
            tmp.to_str().unwrap(),
        ],
    );
    for (p, body) in files {
        let full = tmp.join(p);
        match body {
            Some(b) => {
                std::fs::create_dir_all(full.parent().unwrap()).unwrap();
                std::fs::write(full, b).unwrap();
            }
            None => std::fs::remove_file(full).unwrap(),
        }
    }
    sh_git(&tmp, &["add", "-A"]);
    sh_git(&tmp, &["commit", "-q", "-m", &format!("別件先合進主分支 {tag}")]);
    sh_git(&tmp, &["push", "-q", "origin", "main"]);
    git(&tmp, &["rev-parse", "HEAD"])
}

fn git(dir: &Path, args: &[&str]) -> String {
    sh_git(dir, args).trim().to_string()
}

/// 遠端某個提交裡某個檔的內容；沒有回 `None`。
fn file_in(s: &Site, commit: &str, path: &str) -> Option<String> {
    let o = std::process::Command::new("git")
        .args(["show", &format!("{commit}:{path}")])
        .current_dir(&s.remote)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

fn parents_in_remote(s: &Site, commit: &str) -> Vec<String> {
    let o = std::process::Command::new("git")
        .args(["rev-list", "--parents", "-n", "1", commit])
        .current_dir(&s.remote)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout)
        .split_whitespace()
        .skip(1)
        .map(str::to_string)
        .collect()
}

fn merges(s: &Site) -> usize {
    s.hub_state()
        .calls
        .iter()
        .filter(|c| c.starts_with("merged"))
        .count()
}

/// 合併那格的派工單，時限設成只夠查一兩輪（CI 一直在跑時很快停下）。
fn short_merge(s: &Site, run: u64, pr: &PrSaid, approved: &[&str]) -> ProgramOutcome {
    let mut order = s.gh_order(1, run, "merge", Some(pr.clone()), approved);
    order.deadline = Some(now_ms() + 60_000 + 300);
    s.gh_act(&order)
}

#[test]
fn main_moved_without_conflict_is_merged_in_and_merged_after_ci_is_green() {
    let s = site("cu-clean");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    let m = on_main(&s, "news", &[("news.txt", Some("別件的\n".as_bytes()))]);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
    let got = pr_of(&o);
    assert_eq!(got.state, "merged", "{o:?}");
    let x = got.head.clone();
    assert_eq!(got.carried.as_deref(), Some(x.as_str()), "交回自己併的那一版");
    assert_eq!(parents_in_remote(&s, &x), [h.clone(), m], "從你同意的那一版併主分支");
    assert!(
        git(&s.control(1), &["log", "-1", "--format=%s", &x]).starts_with("併進主分支 "),
        "提交訊息寫是自己併的"
    );
    // 主分支上兩件的改動都在，合了一次。
    let main = s.remote_branch("main").unwrap();
    assert_eq!(file_in(&s, &main, "news.txt").as_deref(), Some("別件的\n"));
    assert_eq!(
        file_in(&s, &main, "src/lib.rs").as_deref(),
        Some("pub fn a() { 1; }\n")
    );
    assert_eq!(merges(&s), 1);
    // 控制程式那份與 AI 那份都換成併好的那一版，AI 那份記好同步到哪（之後取回不會說沒跟上）。
    assert_eq!(git(&s.control(1), &["rev-parse", "HEAD"]), x);
    assert_eq!(read_ref(&s.control(1), REF_AI_HEAD).unwrap().as_deref(), Some(x.as_str()));
    assert_eq!(
        std::fs::read_to_string(s.ai(1).join("news.txt")).unwrap(),
        "別件的\n"
    );
}

/// 拿掉合併前看 CI（`merge.rs` 的 `if ours` 那段）這支會紅：CI 還在跑、紅了都會照合。
#[test]
fn the_merged_in_version_is_not_merged_while_ci_runs_or_is_red_even_on_a_second_try() {
    let s = site("cu-ci");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    let before = on_main(&s, "news", &[("news.txt", Some(b"x\n"))]);
    s.hub_set(|st| st.faults.ci_default = FakeCi::Running);
    let why = broken(short_merge(&s, 6, &pr, &[&h]));
    assert!(why.contains("還沒有結果"), "{why}");
    let x = s.remote_branch(BRANCH).unwrap();
    assert_ne!(x, h, "併好的那一版推上去了");
    assert_eq!(s.remote_branch("main").unwrap(), before, "CI 在跑時不合");
    // 再叫一次（學被砍重來、你按重試）：還是不合，也不再併第二次。
    let why = broken(short_merge(&s, 7, &pr, &[&h]));
    assert!(why.contains("還沒有結果"), "{why}");
    assert_eq!(s.remote_branch(BRANCH).unwrap(), x, "沒有再做一個");
    assert_eq!(merges(&s), 0);
    // CI 紅了：不合，退回等 CI，同一筆記下這一版是自己併的。
    s.hub_set(|st| st.faults.ci_default = FakeCi::Red);
    let o = s.gh_act(&s.gh_order(1, 8, "merge", Some(pr.clone()), &[&h]));
    let why = failed(o.clone());
    assert!(why.contains("把主分支併進來的那一版") && why.contains("檢查沒過"), "{why}");
    let got = pr_of(&o);
    assert_eq!(
        (got.head.as_str(), got.state.as_str(), got.carried.as_deref()),
        (x.as_str(), "checking", Some(x.as_str()))
    );
    assert_eq!(merges(&s), 0);
    // 全部跳過、沒有檢查：停下。
    s.hub_set(|st| st.faults.ci_default = FakeCi::Skipped);
    let why = broken(s.gh_act(&s.gh_order(1, 9, "merge", Some(pr.clone()), &[&h])));
    assert!(why.contains("全部跳過"), "{why}");
    s.hub_set(|st| st.faults.ci_default = FakeCi::None);
    let why = broken(s.gh_act(&s.gh_order(1, 10, "merge", Some(pr.clone()), &[&h])));
    assert!(why.contains("一個檢查都沒有"), "{why}");
    // 綠了才合。
    s.hub_set(|st| st.faults.ci_default = FakeCi::Green);
    let o = s.gh_act(&s.gh_order(1, 11, "merge", Some(pr), &[&h]));
    assert_eq!(pr_of(&o).state, "merged");
    assert_eq!(merges(&s), 1);
}

#[test]
fn a_push_to_the_pr_after_the_merge_in_sends_it_back_to_wait_for_ci() {
    let s = site("cu-sneak");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    on_main(&s, "news", &[("news.txt", Some(b"x\n"))]);
    s.hub_set(|st| st.faults.ci_default = FakeCi::Running);
    broken(short_merge(&s, 6, &pr, &[&h]));
    let other = s.push_other(BRANCH, "other.txt");
    s.hub_set(|st| st.faults.ci_default = FakeCi::Green);
    let o = s.gh_act(&s.gh_order(1, 7, "merge", Some(pr), &[&h]));
    let why = failed(o.clone());
    assert!(why.contains("在你按合併之後又多了改動"), "{why}");
    let got = pr_of(&o);
    assert_eq!((got.head.as_str(), got.carried), (other.as_str(), None));
    assert_eq!(merges(&s), 0);
}

#[test]
fn main_moving_again_while_waiting_for_ci_is_merged_in_again() {
    let s = site("cu-again");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    on_main(&s, "one", &[("one.txt", Some(b"1\n"))]);
    s.hub_set(|st| st.faults.ci_default = FakeCi::Running);
    broken(short_merge(&s, 6, &pr, &[&h]));
    let x1 = s.remote_branch(BRANCH).unwrap();
    let m2 = on_main(&s, "two", &[("two.txt", Some(b"2\n"))]);
    s.hub_set(|st| st.faults.ci_default = FakeCi::Green);
    let o = s.gh_act(&s.gh_order(1, 7, "merge", Some(pr), &[&h]));
    let x2 = pr_of(&o).head;
    assert_eq!(pr_of(&o).state, "merged", "{o:?}");
    assert_eq!(parents_in_remote(&s, &x2), [x1, m2], "上一個是剛才自己併的那個，也算同意");
    let main = s.remote_branch("main").unwrap();
    for f in ["one.txt", "two.txt"] {
        assert!(file_in(&s, &main, f).is_some(), "{f}");
    }
    assert_eq!(merges(&s), 1);
}

#[test]
fn after_you_take_back_merge_ahead_the_merged_in_version_does_not_count() {
    let s = site("cu-allowed");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    let before = on_main(&s, "news", &[("news.txt", Some(b"x\n"))]);
    let mut order = s.gh_order(1, 6, "merge", Some(pr), &[&h]);
    order
        .workspace
        .as_mut()
        .unwrap()
        .github
        .as_mut()
        .unwrap()
        .carried_allowed = false;
    let o = s.gh_act(&order);
    let why = failed(o.clone());
    assert!(why.contains("在你按合併之後又多了改動"), "{why}");
    let got = pr_of(&o);
    assert_ne!(got.head, h, "併好推上去了，要你重新看過那一版");
    assert_eq!(got.carried, None);
    assert_eq!(s.remote_branch("main").unwrap(), before, "沒合");
}

#[test]
fn the_version_someone_else_pushed_and_you_pressed_is_merged_in_from() {
    let s = site("cu-other");
    coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    let other = s.push_other(BRANCH, "other.txt");
    let m = on_main(&s, "news", &[("news.txt", Some(b"x\n"))]);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&other]));
    let got = pr_of(&o);
    assert_eq!(got.state, "merged", "{o:?}");
    assert_eq!(parents_in_remote(&s, &got.head), [other, m]);
    let main = s.remote_branch("main").unwrap();
    assert!(file_in(&s, &main, "other.txt").is_some());
    assert!(file_in(&s, &main, "news.txt").is_some());
}

#[test]
fn a_text_conflict_puts_markers_in_the_ai_copy_and_reports_a_conflict() {
    let s = site("cu-text");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    let m = on_main(&s, "same", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
    let ProgramOutcome::Conflict { reason } = &o else {
        panic!("該回報衝突：{o:?}");
    };
    assert!(reason.contains("src/lib.rs") && reason.contains("<<<<<<<"), "{reason}");
    let text = std::fs::read_to_string(s.ai(1).join("src/lib.rs")).unwrap();
    assert!(text.contains("<<<<<<< ") && text.contains(">>>>>>> "), "{text}");
    let control = s.control(1);
    assert!(!control.join(".git/MERGE_HEAD").exists(), "控制程式那份不留合到一半");
    assert_eq!(git(&control, &["rev-parse", "HEAD"]), h);
    assert_eq!(read_ref(&control, REF_MERGING).unwrap().as_deref(), Some(m.as_str()));
    assert_eq!(read_ref(&control, REF_AI_HEAD).unwrap().as_deref(), Some(h.as_str()));
    assert_eq!(s.remote_branch(BRANCH).unwrap(), h, "沒推");
    assert_eq!(merges(&s), 0);
}

#[test]
fn a_binary_or_modify_delete_conflict_stops_without_asking_the_ai() {
    // 二進位檔兩邊都改。
    let s = site("cu-bin");
    on_main(&s, "logo", &[("logo.png", Some(b"\x00\x01png"))]);
    let h = coded_with(&s, &[("logo.png", Some(b"\x00\x02mine"))]);
    let pr = opened_pr(&s);
    on_main(&s, "logo2", &[("logo.png", Some(b"\x00\x03main"))]);
    let before = std::fs::read(s.ai(1).join("logo.png")).unwrap();
    let why = broken(s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h])));
    assert!(
        why.contains("AI 解不了") && why.contains("logo.png 兩邊都改了、不是文字"),
        "{why}"
    );
    assert_eq!(std::fs::read(s.ai(1).join("logo.png")).unwrap(), before, "AI 那份沒動");
    assert_eq!(read_ref(&s.control(1), REF_MERGING).unwrap(), None);

    // 主分支刪掉、這件改了。
    let s = site("cu-del");
    let h = coded_with(&s, &[("README.md", Some("改過的說明\n".as_bytes()))]);
    let pr = opened_pr(&s);
    on_main(&s, "del", &[("README.md", None)]);
    let why = broken(s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h])));
    assert!(why.contains("README.md 一邊刪掉、一邊改了"), "{why}");
    assert_eq!(merges(&s), 0);
}

/// 這台 git 實際的輸出：文字衝突（含一個沒衝突、只是自動合起來的檔與檔名有空白的檔）、四種衝突混在一起。
#[test]
fn merge_tree_output_is_sorted_into_text_and_other() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/merge_tree");
    let text = parse(&std::fs::read(dir.join("text.bin")).unwrap(), false).unwrap();
    assert_eq!(text.text, ["t.txt", "two words.md"]);
    assert!(text.other.is_empty(), "{:?}", text.other);
    assert_eq!(text.tree.len(), 40);

    let mixed =
        parse(&std::fs::read(dir.join("text-binary-delete-rename.bin")).unwrap(), false).unwrap();
    assert_eq!(mixed.text, ["t.txt"]);
    let other: Vec<(&str, Vec<&str>)> = mixed
        .other
        .iter()
        .map(|(p, k)| (p.as_str(), k.iter().map(String::as_str).collect()))
        .collect();
    assert_eq!(
        other,
        [
            ("b.bin", vec!["CONFLICT (binary)", "CONFLICT (contents)"]),
            ("del.txt", vec!["CONFLICT (modify/delete)"]),
            ("ren.txt", vec!["CONFLICT (rename/rename)"]),
            ("ren_main.txt", vec!["CONFLICT (rename/rename)"]),
            ("ren_side.txt", vec!["CONFLICT (rename/rename)"]),
        ]
    );
    // 沒衝突：只有內容。讀不懂的：算別種，不當文字。
    let clean = parse(b"0123456789abcdef0123456789abcdef01234567\0", true).unwrap();
    assert!(clean.clean());
    let odd = parse(b"0123456789abcdef0123456789abcdef01234567\0a.txt\0\0x\0", false).unwrap();
    assert!(odd.text.is_empty() && odd.other.contains_key("a.txt"), "{odd:?}");
    assert!(parse(b"not a tree\0", false).is_err());
}
