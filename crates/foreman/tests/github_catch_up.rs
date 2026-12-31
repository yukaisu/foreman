//! 合併那格遇到主分支往前走：自己把主分支併進來、等那一版的 CI 綠了才合；文字衝突交回 AI；別種衝突停下。
//! 直接叫合併那格（`engine/program/github/merge.rs`），用本機的假遠端（光禿 repo）加假 GitHub（`github/fake.rs`）。
//! 另守 `git merge-tree` 輸出的分法（拿這台 git 實際的輸出，`tests/fixtures/merge_tree/`）。
//!
//! 邊界：動作與假 GitHub 是正式程式，git 是真的。保護不到：巡查怎麼組派工單、衝突退回實作後取回（`github_flow.rs`）、
//! 每兩步中間被砍（`github_crash.rs`）、真的 GitHub（之後讓真的 AI 在練習用的 repo 走到合併時驗）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{PrSaid, ProgramOutcome};
use foreman::github::fake::Ci as FakeCi;
use foreman::workspace::merge_tree::parse;
use foreman::workspace::{REF_AI_HEAD, REF_MERGING, changes_text, read_ref};
use std::path::Path;
use workspace_common::{
    Site, act_with, assert_passed, broken, failed, now_ms, pr_of, sh_git, site,
};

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
    let m = s.on_main("news", &[("news.txt", Some("別件的\n".as_bytes()))]);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
    let got = pr_of(&o);
    assert_eq!(got.state, "merged", "{o:?}");
    let x = got.head.clone();
    assert!(got.carried, "交回自己併的那一版");
    assert_eq!(
        parents_in_remote(&s, &x),
        [h, m],
        "從你同意的那一版併主分支"
    );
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
    assert_eq!(
        read_ref(&s.control(1), REF_AI_HEAD).unwrap().as_deref(),
        Some(x.as_str())
    );
    assert_eq!(
        std::fs::read_to_string(s.ai(1).join("news.txt")).unwrap(),
        "別件的\n"
    );
}

/// 主分支上別人合進去的 `.github/` 跟著併進來：程式自己併的，不停下來問，照推照合。
/// 這件自己看過、推過的那個檔，主分支改了別段也一樣（合併那格的派工單不帶看過哪一份）。
#[test]
fn ci_changes_already_on_main_are_merged_in_and_pushed_without_asking() {
    const WF: &str = ".github/workflows/x.yml";
    let base = "a: 1\nb: 1\nc: 1\nd: 1\ne: 1\nf: 1\ng: 1\n";
    for both in [false, true] {
        let s = site(&format!("cu-ci-{both}"));
        s.on_main("base", &[(WF, Some(base.as_bytes()))]);
        sh_git(&s.user, &["pull", "-q", "origin", "main"]);
        let mine = base.replace("a: 1", "a: 2");
        let h = if both {
            coded_with(&s, &[(WF, Some(mine.as_bytes()))])
        } else {
            coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))])
        };
        let pr = opened_pr(&s);
        let theirs = base.replace("g: 1", "g: 2");
        s.on_main("ci", &[(WF, Some(theirs.as_bytes()))]);
        let order = s.gh_order(1, 6, "merge", Some(pr), &[&h]);
        let gh = order.workspace.as_ref().unwrap().github.as_ref().unwrap();
        assert_eq!(gh.looked, "", "合併那格不帶看過哪一份");
        let got = pr_of(&s.gh_act(&order));
        assert_eq!(
            (got.state.as_str(), got.carried),
            ("merged", true),
            "{both}"
        );
        let main = s.remote_branch("main").unwrap();
        let want = if both {
            mine.replace("g: 1", "g: 2")
        } else {
            theirs
        };
        assert_eq!(file_in(&s, &main, WF), Some(want), "{both}");
    }
}

/// 拿掉合併前看 CI（`merge.rs` 的 `if ours` 那段）這支會紅：CI 還在跑、紅了都會照合。
#[test]
fn the_merged_in_version_is_not_merged_while_ci_runs_or_is_red_even_on_a_second_try() {
    let s = site("cu-ci");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    // 專案有自動檢查：下面「沒有檢查」那段才是「該有卻沒有」。
    let before = s.on_main(
        "news",
        &[
            ("news.txt", Some(b"x\n")),
            (".github/workflows/ci.yml", Some(b"on: push\n")),
        ],
    );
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
    assert!(
        why.contains("把主分支併進來的那一版") && why.contains("檢查沒過"),
        "{why}"
    );
    let got = pr_of(&o);
    assert_eq!(
        (got.head.as_str(), got.state.as_str(), got.carried),
        (x.as_str(), "checking", true)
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
    s.on_main("news", &[("news.txt", Some(b"x\n"))]);
    s.hub_set(|st| st.faults.ci_default = FakeCi::Running);
    broken(short_merge(&s, 6, &pr, &[&h]));
    let other = s.push_other(BRANCH, "other.txt");
    s.hub_set(|st| st.faults.ci_default = FakeCi::Green);
    let o = s.gh_act(&s.gh_order(1, 7, "merge", Some(pr), &[&h]));
    let why = failed(o.clone());
    assert!(why.contains("在同意合併之後換了一版"), "{why}");
    let got = pr_of(&o);
    assert_eq!((got.head.as_str(), got.carried), (other.as_str(), false));
    assert_eq!(merges(&s), 0);
}

#[test]
fn main_moving_again_while_waiting_for_ci_is_merged_in_again() {
    let s = site("cu-again");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    s.on_main("one", &[("one.txt", Some(b"1\n"))]);
    s.hub_set(|st| st.faults.ci_default = FakeCi::Running);
    broken(short_merge(&s, 6, &pr, &[&h]));
    let x1 = s.remote_branch(BRANCH).unwrap();
    let m2 = s.on_main("two", &[("two.txt", Some(b"2\n"))]);
    s.hub_set(|st| st.faults.ci_default = FakeCi::Green);
    let o = s.gh_act(&s.gh_order(1, 7, "merge", Some(pr), &[&h]));
    let x2 = pr_of(&o).head;
    assert_eq!(pr_of(&o).state, "merged", "{o:?}");
    assert_eq!(
        parents_in_remote(&s, &x2),
        [x1, m2],
        "上一個是剛才自己併的那個，也算同意"
    );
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
    let before = s.on_main("news", &[("news.txt", Some(b"x\n"))]);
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
    assert!(why.contains("在同意合併之後換了一版"), "{why}");
    let got = pr_of(&o);
    assert_ne!(got.head, h, "併好推上去了，要你重新看過那一版");
    assert!(!got.carried);
    assert_eq!(s.remote_branch("main").unwrap(), before, "沒合");
}

#[test]
fn the_version_someone_else_pushed_and_you_pressed_is_merged_in_from() {
    let s = site("cu-other");
    coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    let other = s.push_other(BRANCH, "other.txt");
    let m = s.on_main("news", &[("news.txt", Some(b"x\n"))]);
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
    let m = s.on_main("same", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
    let ProgramOutcome::Conflict { reason, .. } = &o else {
        panic!("該回報衝突：{o:?}");
    };
    assert!(
        reason.contains("src/lib.rs") && reason.contains("<<<<<<<"),
        "{reason}"
    );
    let text = std::fs::read_to_string(s.ai(1).join("src/lib.rs")).unwrap();
    assert!(
        text.contains("<<<<<<< ") && text.contains(">>>>>>> "),
        "{text}"
    );
    let control = s.control(1);
    assert!(
        !control.join(".git/MERGE_HEAD").exists(),
        "控制程式那份不留合到一半"
    );
    assert_eq!(git(&control, &["rev-parse", "HEAD"]), h);
    assert_eq!(
        read_ref(&control, REF_MERGING).unwrap().as_deref(),
        Some(m.as_str())
    );
    assert_eq!(
        read_ref(&control, REF_AI_HEAD).unwrap().as_deref(),
        Some(h.as_str())
    );
    assert_eq!(s.remote_branch(BRANCH).unwrap(), h, "沒推");
    assert_eq!(merges(&s), 0);
}

#[test]
fn a_binary_or_modify_delete_conflict_stops_without_asking_the_ai() {
    // 二進位檔兩邊都改。
    let s = site("cu-bin");
    s.on_main("logo", &[("logo.png", Some(b"\x00\x01png"))]);
    let h = coded_with(&s, &[("logo.png", Some(b"\x00\x02mine"))]);
    let pr = opened_pr(&s);
    s.on_main("logo2", &[("logo.png", Some(b"\x00\x03main"))]);
    let before = std::fs::read(s.ai(1).join("logo.png")).unwrap();
    let why = broken(s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h])));
    assert!(
        why.contains("AI 解不了") && why.contains("logo.png 兩邊都改了、不是文字"),
        "{why}"
    );
    assert_eq!(
        std::fs::read(s.ai(1).join("logo.png")).unwrap(),
        before,
        "AI 那份沒動"
    );
    assert_eq!(read_ref(&s.control(1), REF_MERGING).unwrap(), None);

    // 主分支刪掉、這件改了。
    let s = site("cu-del");
    let h = coded_with(&s, &[("README.md", Some("改過的說明\n".as_bytes()))]);
    let pr = opened_pr(&s);
    s.on_main("del", &[("README.md", None)]);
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

    let mixed = parse(
        &std::fs::read(dir.join("text-binary-delete-rename.bin")).unwrap(),
        false,
    )
    .unwrap();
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
    let odd = parse(
        b"0123456789abcdef0123456789abcdef01234567\0a.txt\0\0x\0",
        false,
    )
    .unwrap();
    assert!(
        odd.text.is_empty() && odd.other.contains_key("a.txt"),
        "{odd:?}"
    );
    assert!(parse(b"not a tree\0", false).is_err());
}

/// 推上去之後 GitHub 慢兩次才換成新的那一版，而且重查隔了超過一秒（提交的時間只記到秒，同一秒內重做出來的編號會一樣）：
/// 重查時認得出已經做過的那個提交，不做第二個。拿掉 `catch_up` 開頭認出做過的那段，這支會紅（做出第二個推不上去）。
#[test]
fn a_slow_github_after_the_push_does_not_make_a_second_merged_in_commit() {
    let s = site("cu-lag");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    s.on_main("news", &[("news.txt", Some(b"x\n"))]);
    s.hub_set(|st| st.faults.lag = 2);
    let order = s.gh_order(1, 6, "merge", Some(pr), &[&h]);
    let o = act_with(&order, &mut |m| {
        if m == "merge:pushed" || m == "github:again" {
            std::thread::sleep(std::time::Duration::from_millis(1_100));
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(pr_of(&o).state, "merged", "{o:?}");
    let made = sh_git(
        &s.remote,
        &["rev-list", "--merges", &format!("{h}..refs/heads/{BRANCH}")],
    );
    assert_eq!(made.lines().count(), 1, "{made}");
}

/// 控制程式那份有還沒推上去的別的提交（不是自己併主分支做的）：不丟掉它，停下說對不上。
/// 拿掉 `point_head` 的判斷這支會紅（那個提交被默默換掉）。
#[test]
fn an_unpushed_commit_in_the_control_copy_is_not_thrown_away() {
    let s = site("cu-unpushed");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    assert_passed(s.act(1, 6, "collect-changes"));
    let local = git(&s.control(1), &["rev-parse", "HEAD"]);
    s.on_main("news", &[("news.txt", Some(b"x\n"))]);
    let why = broken(s.gh_act(&s.gh_order(1, 7, "merge", Some(pr), &[&h])));
    assert!(why.contains("對不上"), "{why}");
    assert_eq!(
        git(&s.control(1), &["rev-parse", "HEAD"]),
        local,
        "沒推的那個還在"
    );
    assert_eq!(merges(&s), 0);
}

/// 自己併的那一版在 GitHub 上已經合了（合完、交回之前被砍）：算合過；你取消〔先同意合併〕之後不算，停下。
#[test]
fn a_merged_in_version_already_merged_on_github_counts_only_while_allowed() {
    let s = site("cu-merged");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    s.on_main("news", &[("news.txt", Some(b"x\n"))]);
    s.hub_set(|st| st.faults.ci_default = FakeCi::Running);
    broken(short_merge(&s, 6, &pr, &[&h]));
    let x = s.remote_branch(BRANCH).unwrap();
    s.hub_set(|st| {
        st.prs[0].state = "MERGED".to_string();
        st.prs[0].merged_head = Some(x.clone());
    });
    let mut order = s.gh_order(1, 7, "merge", Some(pr.clone()), &[&h]);
    order
        .workspace
        .as_mut()
        .unwrap()
        .github
        .as_mut()
        .unwrap()
        .carried_allowed = false;
    let why = broken(s.gh_act(&order));
    assert!(why.contains("已經在 GitHub 上被合併"), "{why}");
    let o = s.gh_act(&s.gh_order(1, 8, "merge", Some(pr), &[&h]));
    let got = pr_of(&o);
    assert_eq!(
        (got.head.as_str(), got.state.as_str(), got.carried),
        (x.as_str(), "merged", true)
    );
}

/// 衝突過一次、主分支後來又改成跟這件一樣：這次沒衝突就併完，上次記的合到一半刪掉（留著取回會多帶一個上一個提交）。
#[test]
fn a_clean_merge_in_after_an_earlier_conflict_forgets_the_old_one() {
    let s = site("cu-stale");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    s.on_main("same", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr.clone()), &[&h]));
    assert!(matches!(o, ProgramOutcome::Conflict { .. }), "{o:?}");
    assert!(read_ref(&s.control(1), REF_MERGING).unwrap().is_some());
    s.on_main("back", &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let o = s.gh_act(&s.gh_order(1, 7, "merge", Some(pr), &[&h]));
    assert_eq!(pr_of(&o).state, "merged", "{o:?}");
    assert_eq!(read_ref(&s.control(1), REF_MERGING).unwrap(), None);
}

#[test]
fn a_conflicted_file_whose_name_is_not_utf8_is_not_handed_to_the_ai() {
    let out = b"0123456789abcdef0123456789abcdef01234567\0bad\xff.txt\0\0\x31\0bad\xff.txt\0CONFLICT (contents)\0msg\0";
    let m = parse(out, false).unwrap();
    assert!(m.text.is_empty(), "{m:?}");
    assert_eq!(m.other.len(), 1, "{m:?}");
}

/// 推上去之後 GitHub 還回舊的那一版、這時主分支又動了：先等 GitHub 追上，再從推上去的那一版接著併，不卡在「對不上」。
#[test]
fn main_moving_while_github_still_shows_the_old_version_is_merged_in_after_it_catches_up() {
    let s = site("cu-lag-again");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    s.on_main("one", &[("one.txt", Some(b"1\n"))]);
    s.hub_set(|st| st.faults.lag = 2);
    let moved = std::cell::Cell::new(false);
    let order = s.gh_order(1, 6, "merge", Some(pr), &[&h]);
    let o = act_with(&order, &mut |m| {
        if m == "merge:pushed" && !moved.replace(true) {
            s.on_main("two", &[("two.txt", Some(b"2\n"))]);
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(pr_of(&o).state, "merged", "{o:?}");
    let main = s.remote_branch("main").unwrap();
    assert!(file_in(&s, &main, "one.txt").is_some() && file_in(&s, &main, "two.txt").is_some());
    assert_eq!(merges(&s), 1);
}

/// 衝突交給 AI、取回存好兩個上一個的提交、還沒推就又叫合併那格：那個提交不是自己併的，不丟掉它，停下說對不上。
#[test]
fn an_unpushed_resolved_commit_is_not_thrown_away_either() {
    let s = site("cu-unpushed-merge");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    s.on_main("same", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr.clone()), &[&h]));
    assert!(matches!(o, ProgramOutcome::Conflict { .. }), "{o:?}");
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 10; }\n").unwrap();
    assert_passed(s.act(1, 7, "collect-changes"));
    let resolved = git(&s.control(1), &["rev-parse", "HEAD"]);
    let why = broken(s.gh_act(&s.gh_order(1, 8, "merge", Some(pr), &[&h])));
    assert!(why.contains("對不上"), "{why}");
    assert_eq!(git(&s.control(1), &["rev-parse", "HEAD"]), resolved);
}

/// 審程式、交接看的「這次的改動」（`workspace::changes_text`）：合併那格自己併進主分支後，只列這件改的檔、
/// 不混進主分支別人的改動；合併後再抓一次主分支（主分支已經多了這件），算出來一字不差。
#[test]
fn the_changes_after_merging_main_in_list_only_this_job_and_do_not_move() {
    let s = site("cu-changes");
    let h = coded_with(
        &s,
        &[
            ("src/lib.rs", Some(b"pub fn a() { 1; }\n")),
            ("docs/new.md", Some("新加的\n".as_bytes())),
        ],
    );
    let pr = opened_pr(&s);
    s.on_main("news", &[("news.txt", Some("別件的\n".as_bytes()))]);
    let before = changes_text(&s.control(1), "main").unwrap();
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
    assert_eq!(pr_of(&o).state, "merged", "{o:?}");
    let merged = changes_text(&s.control(1), "main").unwrap();
    for want in [
        " src/lib.rs ",
        " docs/new.md ",
        "+pub fn a() { 1; }",
        "+新加的",
    ] {
        assert!(merged.contains(want), "少了「{want}」：\n{merged}");
    }
    assert!(
        !merged.contains("news.txt"),
        "混進主分支別人的改動：\n{merged}"
    );
    // 合併前後內容一樣（自己併進來的那一版只多了主分支的，比的起點跟著往前），只有「比到哪一版」那行換了。
    let body = |t: &str| t.split_once('\n').unwrap().1.to_string();
    assert_eq!(body(&before), body(&merged));
    let old_main = git(&s.control(1), &["rev-parse", "origin/main"]);
    sh_git(
        &s.control(1),
        &["fetch", "-q", "origin", "main:refs/remotes/origin/main"],
    );
    assert_ne!(
        git(&s.control(1), &["rev-parse", "origin/main"]),
        old_main,
        "抓到合併後的主分支"
    );
    assert_eq!(
        changes_text(&s.control(1), "main").unwrap(),
        merged,
        "再抓一次主分支後要一字不差"
    );
}

/// 等檢查時主分支一直往前走，自己併了 25 次：仍認得是從你同意的那一版併出來的，不叫你重按。
#[test]
fn twenty_five_merge_ins_in_a_row_still_count_as_what_you_pressed() {
    let s = site("cu-many");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    s.on_main("n0", &[("n0.txt", Some(b"0\n"))]);
    let mut order = s.gh_order(1, 6, "merge", Some(pr), &[&h]);
    // 只是防卡死：程式會扣掉 1 分鐘餘裕，電腦忙時併入 25 次要一分鐘以上。平常 4～5 秒，閒的時候也要幾分鐘時是程式變慢，不再放寬。
    order.deadline = Some(now_ms() + 600_000);
    let mut pushed = 0;
    let o = act_with(&order, &mut |m| {
        if m == "merge:pushed" {
            pushed += 1;
            if pushed < 25 {
                let f = format!("n{pushed}.txt");
                s.on_main(&f, &[(&f, Some(b"x\n"))]);
            }
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(pr_of(&o).state, "merged", "{o:?}");
    assert_eq!(pushed, 25);
    assert_eq!(merges(&s), 1);
}

/// 專案登記了落後主分支照合（`project set --merge-behind`）的合併派工單。
fn behind_order(
    s: &Site,
    run: u64,
    pr: &PrSaid,
    approved: &[&str],
) -> foreman::engine::program::message::ProgramOrder {
    let mut order = s.gh_order(1, run, "merge", Some(pr.clone()), approved);
    order.workspace.as_mut().unwrap().project.merge_behind = true;
    order
}

/// 打開了：主分支往前走、沒衝突、這一版的檢查綠 → 一輪就合你同意的那一版，不做「併進主分支」的提交、不推。
/// 拿掉合併那格第 7 步打開時的判斷，這支會紅（會多推一個提交、合的是併好的那一版）。
#[test]
fn merge_behind_main_moved_without_conflict_is_merged_as_is() {
    let s = site("cu-behind");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    let m = s.on_main("news", &[("news.txt", Some("別件的\n".as_bytes()))]);
    let o = s.gh_act(&behind_order(&s, 6, &pr, &[&h]));
    let got = pr_of(&o);
    assert_eq!(got.state, "merged", "{o:?}");
    assert_eq!(got.head, h, "合的是你同意的那一版");
    assert!(!got.carried, "不是自己併的");
    assert_eq!(s.remote_branch(BRANCH).as_deref(), Some(h.as_str()), "沒推");
    assert_eq!(
        git(&s.control(1), &["rev-parse", "HEAD"]),
        h,
        "控制程式那份沒換"
    );
    assert_eq!(
        s.hub_state().prs[0].merged_head.as_deref(),
        Some(h.as_str()),
        "--match-head-commit 帶的是你同意的那一版"
    );
    assert_eq!(merges(&s), 1);
    // GitHub 合的時候自己把兩邊合起來：主分支上兩件的改動都在，上一個是 m。
    let main = s.remote_branch("main").unwrap();
    assert_eq!(parents_in_remote(&s, &main), [m]);
    assert_eq!(file_in(&s, &main, "news.txt").as_deref(), Some("別件的\n"));
    assert_eq!(
        file_in(&s, &main, "src/lib.rs").as_deref(),
        Some("pub fn a() { 1; }\n")
    );
}

/// 打開了也一樣：主分支改到同一段 → 照舊把帶記號的內容交給 AI、回報衝突，不推、不合。
#[test]
fn merge_behind_a_text_conflict_still_goes_to_the_ai() {
    let s = site("cu-behind-text");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    let m = s.on_main("same", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
    let o = s.gh_act(&behind_order(&s, 6, &pr, &[&h]));
    let ProgramOutcome::Conflict { reason, .. } = &o else {
        panic!("該回報衝突：{o:?}");
    };
    assert!(reason.contains("<<<<<<<"), "{reason}");
    let text = std::fs::read_to_string(s.ai(1).join("src/lib.rs")).unwrap();
    assert!(text.contains("<<<<<<< "), "{text}");
    assert_eq!(
        read_ref(&s.control(1), REF_MERGING).unwrap().as_deref(),
        Some(m.as_str())
    );
    assert_eq!(s.remote_branch(BRANCH).unwrap(), h, "沒推");
    assert_eq!(merges(&s), 0);
}

/// 打開了：GitHub 說可以合、本機算卻有衝突 → 照舊交給 AI 解，不直接合。拿掉第 7 步「本機算沒衝突」那道，這支會紅。
#[test]
fn merge_behind_a_local_conflict_is_not_merged_even_if_github_says_mergeable() {
    let s = site("cu-behind-local");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    s.on_main("same", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
    // 一直說可以合：不然合不進去、重試幾輪之後 GitHub 改口說衝突，就測不到本機那道。
    s.hub_set(|st| st.faults.say_mergeable = u32::MAX);
    let mut order = behind_order(&s, 6, &pr, &[&h]);
    order.deadline = Some(now_ms() + 60_000 + 300);
    let o = s.gh_act(&order);
    assert!(
        matches!(o, ProgramOutcome::Conflict { .. }),
        "該回報衝突：{o:?}"
    );
    assert_eq!(s.remote_branch(BRANCH).unwrap(), h, "沒推");
    assert_eq!(merges(&s), 0);
}

/// 打開了：本機算沒衝突、GitHub 卻說衝突 → 兩邊說法不一樣，照舊併主分支、推上去，等那一版的檢查綠了才合。
#[test]
fn merge_behind_falls_back_to_merging_main_in_when_github_says_conflict() {
    let s = site("cu-behind-gh");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    let m = s.on_main("news", &[("news.txt", Some(b"x\n"))]);
    s.hub_set(|st| st.faults.say_conflict = 1);
    let o = s.gh_act(&behind_order(&s, 6, &pr, &[&h]));
    let got = pr_of(&o);
    assert_eq!(got.state, "merged", "{o:?}");
    assert!(got.carried, "合的是自己併的那一版");
    assert_eq!(parents_in_remote(&s, &got.head), [h, m]);
    assert_eq!(
        s.remote_branch(BRANCH).as_deref(),
        Some(got.head.as_str()),
        "推過"
    );
    assert_eq!(merges(&s), 1);
}

/// 打開了：不併主分支也照樣看這一版的檢查（第 8 步沒被跳過）：在跑不合、紅了退回等 CI。
#[test]
fn merge_behind_still_waits_for_the_checks_of_this_version() {
    let s = site("cu-behind-ci");
    let h = coded_with(&s, &[("src/lib.rs", Some(b"pub fn a() { 1; }\n"))]);
    let pr = opened_pr(&s);
    let before = s.on_main("news", &[("news.txt", Some(b"x\n"))]);
    s.hub_set(|st| st.faults.ci_default = FakeCi::Running);
    let mut order = behind_order(&s, 6, &pr, &[&h]);
    order.deadline = Some(now_ms() + 60_000 + 300);
    let why = broken(s.gh_act(&order));
    assert!(why.contains("還沒有結果"), "{why}");
    s.hub_set(|st| st.faults.ci_default = FakeCi::Red);
    let o = s.gh_act(&behind_order(&s, 7, &pr, &[&h]));
    let why = failed(o.clone());
    assert!(
        why.contains("現在這一版") && why.contains("檢查沒過"),
        "{why}"
    );
    assert_eq!(pr_of(&o).head, h);
    assert_eq!(s.remote_branch(BRANCH).unwrap(), h, "沒推");
    assert_eq!(s.remote_branch("main").unwrap(), before, "沒合");
    assert_eq!(merges(&s), 0);
}
