//! 收尾（`cleanup`）：都推上去了就刪兩份資料夾與這件工作改名留著的舊份；有沒推上去的提交就停下不刪，原因寫分支、
//! 幾個提交、資料夾在哪；已經合併、GitHub 上的分支還是這一版才刪 GitHub 上的。做兩次沒事。
//!
//! 紀錄寫已合併的一律照 GitHub 的回答走：真的合併才刪；沒合併、問不到的兩份資料夾與遠端分支都留著。
//!
//! 邊界：直接叫動作（`cleanup::run`），遠端是同一台機器上的裸 repo（tests/workspace_common）、GitHub 是假的。PR 的狀態直接寫在
//! 派工單裡（`prs` 表由推分支與合併那一步寫），假 GitHub 上那張由測試另外擺，兩邊可以不一樣。巡查派收尾時不叫 `prepare_work`、被砍掉重派的那條路在
//! tests/workspace_flow.rs；每個小步驟之間砍一次在 tests/workspace_crash.rs。
//!
//! 保護不到：真的 GitHub（分支保護、權限）；這裡用遠端的 `receive.denyDeletes` 模擬「刪不掉」。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{OrderPr, PrSaid, ProgramOrder, ProgramOutcome};
use foreman::worker::watch::claim_work;
use foreman::workspace::branch;
use std::path::Path;
use workspace_common::{Site, act_with, assert_passed, broken, sh_git, site};

/// AI 在實作那格改一個檔、取回存成提交（工作分支上 1 個提交）。
fn implemented(s: &Site) {
    s.opened(1);
    std::fs::write(s.ai(1).join("code.txt"), "實作\n").unwrap();
    assert_passed(s.act(1, 3, "collect-changes"));
    assert_eq!(s.commits(1), 1);
}

/// 收尾跑一次。紀錄寫已合併的，假 GitHub 上也真的合併成 `head` 那一版（兩邊不一樣的用 `ask`）。
fn cleanup(s: &Site, run: u64, pr: Option<(&str, &str)>) -> ProgramOutcome {
    if let Some(("merged", head)) = pr {
        let b = branch_of(s);
        s.hub_set(|st| st.prs.clear());
        s.hub_pr(1, &b, Some(head));
        return ask(s, run, Some(1), true);
    }
    let mut order: ProgramOrder = s.order(1, run, "cleanup");
    if let Some(ws) = &mut order.workspace {
        ws.pr = pr.map(|(state, head)| OrderPr {
            state: state.to_string(),
            head: head.to_string(),
        });
        ws.staging = Some(s.dir.join("out/.foreman-staging"));
    }
    act_with(&order, &mut |_| Ok(())).unwrap()
}

/// 要問 GitHub 的收尾派工單：紀錄的 PR 號碼（沒有是 `None`）、紀錄寫不寫已合併。紀錄寫的那一版故意是亂的：不該有人用它。
fn asking(s: &Site, run: u64, number: Option<i64>, claimed: bool) -> ProgramOrder {
    let state = if claimed { "merged" } else { "mergeable" };
    let head = "f".repeat(40);
    let said = number.map(|number| PrSaid {
        number,
        url: format!("https://github.com/fake/demo/pull/{number}"),
        state: state.to_string(),
        head: head.clone(),
        updated_at: None,
        carried: false,
        others: None,
        latest: false,
        local_only: false,
        resolved: None,
        only_you: None,
    });
    let mut order = s.gh_order(1, run, "cleanup", said, &[]);
    let ws = order.workspace.as_mut().unwrap();
    ws.pr = number.map(|_| OrderPr {
        state: state.to_string(),
        head,
    });
    ws.staging = Some(s.dir.join("out/.foreman-staging"));
    ws.github.as_mut().unwrap().errors_ms = Some(300);
    order
}

fn ask(s: &Site, run: u64, number: Option<i64>, claimed: bool) -> ProgramOutcome {
    act_with(&asking(s, run, number, claimed), &mut |_| Ok(())).unwrap()
}

/// 資料夾底下的名字，照字排。
fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|d| {
            d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn branch_of(s: &Site) -> String {
    branch(&s.control(1)).unwrap().unwrap()
}

#[test]
fn everything_pushed_is_removed_and_a_second_run_is_fine() {
    let s = site("clean-pushed");
    implemented(&s);
    let b = branch_of(&s);
    let head = s.push(1);
    // 寫交接時多留的檔（沒取回）、這件工作改名留著的舊份、上次刪到一半的、暫存處、跑檢查前留的紀錄。
    std::fs::write(s.ai(1).join("handoff-extra.md"), "交接\n").unwrap();
    std::fs::create_dir_all(s.places.work.join("j1.kept-5")).unwrap();
    std::fs::create_dir_all(s.places.work.join("j1.drop-r9")).unwrap();
    std::fs::create_dir_all(s.places.repos.join("j1.new-r9")).unwrap();
    std::fs::create_dir_all(s.dir.join("out/.foreman-staging/j1-r4/files")).unwrap();
    std::fs::write(s.places.repos.join("j1.checking"), "{}").unwrap();
    // 不是這件的：資料檔重建時搬開的舊工作（裡面有沒推的提交也不碰）、別件工作、別件工作的暫存處。
    std::fs::create_dir_all(s.places.repos.join("j1.old-1/.git")).unwrap();
    std::fs::create_dir_all(s.places.work.join("j1.old-2")).unwrap();
    std::fs::create_dir_all(s.places.work.join("j12")).unwrap();
    std::fs::create_dir_all(s.dir.join("out/.foreman-staging/j12-r1")).unwrap();
    std::fs::write(s.places.work.join("j1.owner"), "{}").unwrap();

    assert_passed(cleanup(&s, 10, None));
    assert_eq!(names(&s.places.work), ["j1.old-2", "j12"]);
    assert_eq!(names(&s.places.repos), ["j1.old-1"]);
    assert_eq!(names(&s.dir.join("out/.foreman-staging")), ["j12-r1"]);
    // 推了還沒合併：GitHub 上的分支留著。
    assert_eq!(s.remote_branch(&b), Some(head));
    // 做兩次沒事。
    assert_passed(cleanup(&s, 11, None));
    assert_eq!(names(&s.places.work), ["j1.old-2", "j12"]);
}

#[test]
fn unpushed_commits_stop_the_cleanup_until_they_are_pushed() {
    let s = site("clean-unpushed");
    implemented(&s);
    let b = branch_of(&s);
    let why = broken(cleanup(&s, 10, None));
    let control = s.control(1);
    assert!(
        why.contains(&format!("分支 {b} 還有 1 個提交沒推上去")),
        "{why}"
    );
    assert!(why.contains(&control.display().to_string()), "{why}");
    // 印「job retry 1」的話照貼會被拒（少帶 `--seen`）。
    assert!(
        why.contains("按重試") && !why.contains("job retry"),
        "{why}"
    );
    assert!(s.ai(1).exists() && control.exists(), "停下時不能刪");
    // 推了一部分（遠端在舊的一版）：照差幾個算。
    std::fs::write(s.ai(1).join("code.txt"), "實作二\n").unwrap();
    assert_passed(s.act(1, 11, "collect-changes"));
    let why = broken(cleanup(&s, 12, None));
    assert!(why.contains("還有 2 個提交"), "{why}");
    s.push(1);
    sh_git(&control, &["commit", "-q", "--allow-empty", "-m", "多一顆"]);
    let why = broken(cleanup(&s, 13, None));
    assert!(why.contains("還有 1 個提交"), "{why}");
    s.push(1);
    assert_passed(cleanup(&s, 14, None));
    assert!(!s.ai(1).exists() && !control.exists());
}

#[test]
fn a_merged_branch_is_deleted_on_the_remote_only_if_it_is_still_this_version() {
    // 已合併、遠端還是這一版：刪掉。
    let s = site("clean-merged");
    implemented(&s);
    let b = branch_of(&s);
    let head = s.push(1);
    assert_passed(cleanup(&s, 10, Some(("merged", &head))));
    assert_eq!(s.remote_branch(&b), None, "合併過的遠端分支該刪掉");
    assert!(!s.control(1).exists());

    // 已合併、遠端被推過新的：不刪遠端，本機照刪（合併的那一版已經在主分支）。
    let s = site("clean-moved");
    implemented(&s);
    let b = branch_of(&s);
    let head = s.push(1);
    let main = sh_git(&s.remote, &["rev-parse", "main"]).trim().to_string();
    sh_git(
        &s.remote,
        &["update-ref", &format!("refs/heads/{b}"), &main],
    );
    assert_passed(cleanup(&s, 10, Some(("merged", &head))));
    assert_eq!(s.remote_branch(&b), Some(main), "別人推過的不能刪");
    assert!(!s.control(1).exists());

    // 已合併、遠端不准刪：停下，本機兩份都還在；准了之後再試就刪。
    let s = site("clean-denied");
    implemented(&s);
    let b = branch_of(&s);
    let head = s.push(1);
    sh_git(&s.remote, &["config", "receive.denyDeletes", "true"]);
    // 被拒（結束碼 1）不是連不上：只推一次，不隔 5、20 秒再試（`workspace/git.rs` 只在 128 再試；改回「失敗就再試」這裡要 25 秒）。
    let began = std::time::Instant::now();
    let why = broken(cleanup(&s, 10, Some(("merged", &head))));
    let took = began.elapsed();
    assert!(
        took < std::time::Duration::from_secs(15),
        "被拒還等了再試：{took:?}"
    );
    assert!(
        why.contains(&format!("GitHub 上的分支 {b} 刪不掉")),
        "{why}"
    );
    assert!(s.ai(1).exists() && s.control(1).exists());
    assert_eq!(s.remote_branch(&b), Some(head.clone()));
    sh_git(&s.remote, &["config", "receive.denyDeletes", "false"]);
    assert_passed(cleanup(&s, 11, Some(("merged", &head))));
    assert_eq!(s.remote_branch(&b), None);

    // 還沒合併（開著的 PR）：推上去了就刪本機，遠端留著。
    let s = site("clean-open-pr");
    implemented(&s);
    let b = branch_of(&s);
    let head = s.push(1);
    assert_passed(cleanup(&s, 10, Some(("mergeable", &head))));
    assert_eq!(s.remote_branch(&b), Some(head));

    // PR 記著已合併、合併的就是這一版，遠端分支已經沒了：照刪本機。
    let s = site("clean-merged-gone");
    implemented(&s);
    let head = sh_git(&s.control(1), &["rev-parse", "HEAD"])
        .trim()
        .to_string();
    assert_passed(cleanup(&s, 10, Some(("merged", &head))));
    assert!(!s.control(1).exists());
}

#[test]
fn a_project_without_a_remote_checks_your_own_repo() {
    let s = site("clean-local");
    let mut order = s.order(1, 1, "open-workspace");
    let local = |o: &mut ProgramOrder| {
        if let Some(ws) = &mut o.workspace {
            ws.project.remote = None;
        }
    };
    local(&mut order);
    assert_passed(act_with(&order, &mut |_| Ok(())).unwrap());
    for (run, action) in [(2, "open-branch"), (3, "collect-changes"), (4, "cleanup")] {
        if action == "collect-changes" {
            std::fs::write(s.ai(1).join("code.txt"), "實作\n").unwrap();
        }
        let mut order = s.order(1, run, action);
        local(&mut order);
        let got = act_with(&order, &mut |_| Ok(())).unwrap();
        if action == "cleanup" {
            let why = broken(got);
            assert!(why.contains("還有 1 個提交不在你的 repo 裡"), "{why}");
            assert!(why.contains("把它併進你的 repo"), "{why}");
        } else {
            assert_passed(got);
        }
    }
    let b = branch_of(&s);
    sh_git(
        &s.control(1),
        &["push", "-q", "origin", &format!("HEAD:refs/heads/{b}")],
    );
    let mut order = s.order(1, 5, "cleanup");
    local(&mut order);
    assert_passed(act_with(&order, &mut |_| Ok(())).unwrap());
    assert!(!s.control(1).exists());
}

#[test]
fn read_only_folders_and_a_job_that_never_opened_are_removed() {
    use std::os::unix::fs::PermissionsExt;
    let s = site("clean-readonly");
    implemented(&s);
    s.push(1);
    // Go 的套件快取這類唯讀的資料夾。
    let cache = s.ai(1).join("target/pkg");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("a.go"), "package a\n").unwrap();
    for d in [&cache, &s.ai(1).join("target")] {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o555)).unwrap();
    }
    assert_passed(cleanup(&s, 10, None));
    assert!(!s.ai(1).exists());

    // 從來沒開過資料夾（表裡沒有開資料夾那格）：只有 AI 那份，照刪。
    let s = site("clean-never");
    std::fs::create_dir_all(s.ai(1)).unwrap();
    std::fs::write(s.ai(1).join("draft.md"), "草稿\n").unwrap();
    assert_passed(cleanup(&s, 1, None));
    assert!(!s.ai(1).exists());
}

#[test]
fn a_kept_copy_of_an_older_job_with_the_same_number_survives_a_rebuilt_database() {
    let s = site("clean-rebuilt");
    implemented(&s);
    s.push(1);
    // 重建資料檔前，工作 1 改名留著的舊份（裡面有沒取回的）。
    let old = s.places.work.join("j1.kept-5");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("pending.txt"), "舊工作沒取回的\n").unwrap();
    std::fs::write(
        s.places.work.join("j1.owner"),
        r#"{"format":1,"created_at":1}"#,
    )
    .unwrap();
    // 新的工作 1（建立時間不同）接手這個編號：舊的改名搬開。
    let runs = s.dir.join("db-runs");
    std::fs::create_dir_all(&runs).unwrap();
    claim_work(&s.places.work, &runs, 1, 2).unwrap();
    let moved: Vec<String> = names(&s.places.work)
        .into_iter()
        .filter(|n| n.starts_with("j1.old-") && n.ends_with("-kept-5"))
        .collect();
    assert_eq!(moved.len(), 1, "{:?}", names(&s.places.work));
    assert!(s.places.work.join(&moved[0]).join("pending.txt").exists());
    // 新工作收尾：舊的那份還在。
    assert_passed(cleanup(&s, 10, None));
    assert!(s.places.work.join(&moved[0]).join("pending.txt").exists());
}

#[test]
fn a_merge_of_a_version_someone_else_pushed_on_top_still_cleans_up() {
    // 你按〔合併〕時 PR 上有同事多推了一個提交，合的是那一版：控制程式那份最新的提交在它的歷史裡，照常刪兩份與遠端分支。
    let s = site("clean-merged-on-top");
    implemented(&s);
    let b = branch_of(&s);
    s.push(1);
    let at = s.push_other(&b, "colleague.txt");
    // 合併那格比對前抓過分支：合併的那一版已經在控制程式那份裡。
    sh_git(
        &s.control(1),
        &[
            "fetch",
            "-q",
            "origin",
            &format!("+refs/heads/{b}:refs/foreman/pr-head"),
        ],
    );
    assert_passed(cleanup(&s, 10, Some(("merged", &at))));
    assert_eq!(s.remote_branch(&b), None, "停在合併那一版的遠端分支該刪掉");
    assert!(!s.ai(1).exists() && !s.control(1).exists());

    // 合併的那一版要先抓才有：收尾自己抓一次，抓得到照常刪。
    let s = site("clean-merged-fetch");
    implemented(&s);
    let b = branch_of(&s);
    s.push(1);
    let at = s.push_other(&b, "colleague.txt");
    assert_passed(cleanup(&s, 10, Some(("merged", &at))));
    assert_eq!(s.remote_branch(&b), None);
    assert!(!s.control(1).exists());
}

#[test]
fn a_merged_version_that_does_not_contain_this_head_still_stops() {
    // 合併的那一版不在 HEAD 之後（分支被人換成別的內容）：控制程式那份的提交沒進主分支，照舊停下不刪。
    let s = site("clean-merged-other");
    implemented(&s);
    let b = branch_of(&s);
    let main = sh_git(&s.remote, &["rev-parse", "main"]).trim().to_string();
    sh_git(
        &s.remote,
        &["update-ref", &format!("refs/heads/{b}"), &main],
    );
    let at = s.push_other(&b, "other.txt");
    let why = broken(cleanup(&s, 10, Some(("merged", &at))));
    assert!(why.contains("還有 1 個提交沒推上去"), "{why}");
    assert!(s.ai(1).exists() && s.control(1).exists(), "停下時不能刪");
    assert_eq!(s.remote_branch(&b), Some(at), "別人的分支不能刪");

    // 合併的那一版抓不到（GitHub 合併後自動刪了分支、這邊沒抓過）：停下，原因寫查不到。
    let s = site("clean-merged-missing");
    implemented(&s);
    let why = broken(cleanup(
        &s,
        10,
        Some(("merged", "0123456789abcdef0123456789abcdef01234567")),
    ));
    assert!(why.contains("查不到合併的那一版 0123456"), "{why}");
    assert!(s.control(1).exists());
}

/// 停下的原因：開頭對得上、不印照貼會被拒的指令、兩份資料夾與 GitHub 上的分支都還在。
fn kept(s: &Site, got: ProgramOutcome, start: &str, case: &str) -> String {
    let why = broken(got);
    assert!(why.starts_with(start), "{case}：{why}");
    assert!(why.contains("分支和資料夾都沒有刪"), "{case}：{why}");
    assert!(!why.contains("job retry"), "{case}：{why}");
    assert!(s.ai(1).exists(), "{case}：AI 那份不能刪");
    assert!(s.control(1).exists(), "{case}：控制程式那份不能刪");
    why
}

const NOT: &str = "GitHub 上還沒合併：";
const UNSEEN: &str = "問不到 GitHub 合併了沒：";

#[test]
fn a_record_that_says_merged_deletes_nothing_when_github_disagrees() {
    // 每列：紀錄的號碼、紀錄寫不寫已合併、假 GitHub 上怎麼擺、原因開頭、原因裡要有的字。#1 是這件的，#77 是別人的。
    type Hub = fn(&Site, &str);
    let open: Hub = |s, b| s.hub_pr(1, b, None);
    let closed: Hub = |s, b| {
        s.hub_pr(1, b, None);
        s.hub_set(|st| st.prs[1].state = "CLOSED".to_string());
    };
    let elsewhere: Hub = |s, b| {
        s.hub_pr(1, b, Some(&s.remote_branch(b).unwrap()));
        s.hub_set(|st| st.prs[1].base = "develop".to_string());
    };
    let nothing: Hub = |_, _| {};
    let logged_out: Hub = |s, b| {
        s.hub_pr(1, b, None);
        s.hub_set(|st| st.faults.logged_out = true);
    };
    let unknown: Hub = |s, b| {
        s.hub_pr(1, b, Some(&s.remote_branch(b).unwrap()));
        s.hub_set(|st| st.prs[1].state = "QUEUED".to_string());
    };
    let anew = "按放棄、另開一件";
    for (case, number, claimed, hub, start, says) in [
        (
            "open",
            Some(1),
            true,
            open,
            NOT,
            [
                "紀錄寫 PR #1 已經合併，GitHub 上卻還開著",
                "要合就在那裡合併，再按重試；不要了就按放棄",
            ],
        ),
        // 走過合併那格、紀錄沒寫已合併：一樣要問、一樣停。
        (
            "unclaimed",
            Some(1),
            false,
            open,
            NOT,
            ["PR #1 還開著", "再按重試；不要了就按放棄"],
        ),
        (
            "closed",
            Some(1),
            true,
            closed,
            NOT,
            ["關掉了、沒有合併", "先重新打開"],
        ),
        (
            "elsewhere",
            Some(1),
            true,
            elsewhere,
            NOT,
            ["合進的是 develop，不是登記的主分支 main", "改回來再按重試"],
        ),
        (
            "others",
            Some(77),
            true,
            open,
            NOT,
            ["PR #77 是分支 someone/else 的，不是這件的", anew],
        ),
        (
            "missing",
            Some(9),
            true,
            nothing,
            NOT,
            ["找不到 PR #9", anew],
        ),
        (
            "no-number",
            None,
            true,
            nothing,
            NOT,
            ["紀錄裡沒有這件工作的 PR", anew],
        ),
        (
            "logged-out",
            Some(1),
            true,
            logged_out,
            UNSEEN,
            ["gh auth login", "按重試"],
        ),
        // GitHub 回了一個沒看過的狀態：不當成已合併。
        (
            "unknown",
            Some(1),
            true,
            unknown,
            UNSEEN,
            ["狀態看不懂", "按重試"],
        ),
    ] {
        let s = site(&format!("clean-ask-{case}"));
        implemented(&s);
        let b = branch_of(&s);
        let head = s.push(1);
        s.hub_pr(77, "someone/else", None);
        hub(&s, &b);
        let why = kept(&s, ask(&s, 10, number, claimed), start, case);
        for w in says {
            assert!(why.contains(w), "{case} 少了「{w}」：{why}");
        }
        assert_eq!(
            s.remote_branch(&b),
            Some(head),
            "{case}：GitHub 上的分支不能刪"
        );
    }
}

#[test]
fn github_that_keeps_failing_stops_the_cleanup_and_a_retry_goes_through() {
    let s = site("clean-ask-down");
    implemented(&s);
    let b = branch_of(&s);
    let head = s.push(1);
    s.hub_pr(1, &b, Some(&head));
    s.hub_set(|st| st.faults.fail_next = 1_000);
    // 「重試中」那個檔不寫：畫面只認得 GitHub 那四格的動作名。
    let mut order = asking(&s, 10, Some(1), true);
    let dir = s.dir.join("run-10");
    std::fs::create_dir_all(&dir).unwrap();
    order.dir = Some(dir.clone());
    let mut noted = false;
    let got = act_with(&order, &mut |_| {
        noted |= !names(&dir).is_empty();
        Ok(())
    })
    .unwrap();
    assert!(!noted, "寫了「重試中」那個檔");
    let why = kept(&s, got, UNSEEN, "down");
    assert!(why.contains("GitHub 一直回錯"), "{why}");
    assert_eq!(s.remote_branch(&b), Some(head));
    s.hub_set(|st| st.faults.fail_next = 0);
    assert_passed(ask(&s, 11, Some(1), true));
    assert_eq!(s.remote_branch(&b), None);
    assert!(!s.ai(1).exists() && !s.control(1).exists());
}

#[test]
fn a_job_that_really_merged_is_never_called_unmerged() {
    // 紀錄的號碼是別人的、在 GitHub 上找不到、沒記到；或 #1 關掉、同一條分支另開的 #2 才合併。
    for (case, number, second) in [
        ("others", Some(77), false),
        ("missing", Some(9), false),
        ("no-number", None, false),
        ("reopened", Some(1), true),
    ] {
        let s = site(&format!("clean-own-{case}"));
        implemented(&s);
        let b = branch_of(&s);
        let head = s.push(1);
        s.hub_pr(77, "someone/else", None);
        s.hub_pr(if second { 2 } else { 1 }, &b, Some(&head));
        if second {
            s.hub_pr(1, &b, None);
            s.hub_set(|st| st.prs[2].state = "CLOSED".to_string());
        }
        assert_passed(ask(&s, 10, number, true));
        assert_eq!(s.remote_branch(&b), None, "{case}");
        assert!(!s.ai(1).exists() && !s.control(1).exists(), "{case}");
        assert_eq!(s.hub_state().prs[0].state, "OPEN", "{case}：別人的不能動");
    }

    // 同一條分支合併過、之後又多了沒推的提交：不算合併過，照號碼那張說的停。
    let s = site("clean-own-older");
    implemented(&s);
    let b = branch_of(&s);
    let head = s.push(1);
    s.hub_pr(2, &b, Some(&head));
    s.hub_pr(1, &b, None);
    sh_git(
        &s.control(1),
        &["commit", "-q", "--allow-empty", "-m", "多一顆"],
    );
    kept(&s, ask(&s, 10, Some(1), true), NOT, "older");
}

#[test]
fn a_missing_control_copy_still_asks_github() {
    for (case, number, merged, start) in [
        ("open", Some(1), false, Some(NOT)),
        ("merged", Some(1), true, None),
        // 對不出哪張是這件的：不說還沒合併。
        ("others", Some(77), false, Some(UNSEEN)),
        ("no-number", None, false, Some(UNSEEN)),
    ] {
        let s = site(&format!("clean-gone-{case}"));
        implemented(&s);
        let b = branch_of(&s);
        let head = s.push(1);
        s.hub_pr(77, "someone/else", None);
        s.hub_pr(1, &b, merged.then_some(head.as_str()));
        std::fs::remove_dir_all(s.control(1)).unwrap();
        let Some(start) = start else {
            assert_passed(ask(&s, 10, number, true));
            assert!(!s.ai(1).exists(), "{case}");
            // 兩份都不在了再跑一次（刪完才被砍）：照樣過。
            assert_passed(ask(&s, 11, number, true));
            continue;
        };
        let why = broken(ask(&s, 10, number, true));
        assert!(why.starts_with(start), "{case}：{why}");
        assert!(s.ai(1).exists(), "{case}");
        // 把 AI 那份也刪掉再按重試：GitHub 上沒合併就還是沒合併，不能變成做完。
        std::fs::remove_dir_all(s.ai(1)).unwrap();
        for run in [11, 12] {
            let why = broken(ask(&s, run, number, true));
            assert!(why.starts_with(start), "{case} 第 {run} 次：{why}");
        }
        assert_eq!(s.remote_branch(&b), Some(head), "{case}");
    }

    // 控制程式那份不在、同一條分支有兩張：#1 還開著，合併過的 #2 是另一版 → 沒合併；#1 關掉的 → 照 #2 算合併。
    for (state, done) in [("OPEN", false), ("CLOSED", true)] {
        let s = site(&format!("clean-gone-two-{state}"));
        implemented(&s);
        let b = branch_of(&s);
        s.push(1);
        s.hub_pr(1, &b, None);
        s.hub_set(|st| st.prs[0].state = state.to_string());
        s.hub_pr(2, &b, Some(&"a".repeat(40)));
        std::fs::remove_dir_all(s.control(1)).unwrap();
        let got = ask(&s, 10, Some(1), true);
        if done {
            assert_passed(got);
        } else {
            assert!(broken(got).starts_with(NOT), "{state}");
        }
    }
}

#[test]
fn a_control_copy_off_its_branch_or_without_its_starting_point_is_kept() {
    // 沒切在工作分支上：GitHub 說沒合併就照說；合併了也比不出這份的提交進去了沒，停下叫人切回。
    for (case, merged, state, start) in [
        ("open", false, "OPEN", NOT),
        ("closed", false, "CLOSED", NOT),
        ("merged", true, "MERGED", UNSEEN),
    ] {
        let s = site(&format!("clean-off-{case}"));
        implemented(&s);
        let b = branch_of(&s);
        let head = s.push(1);
        s.hub_pr(1, &b, merged.then_some(head.as_str()));
        s.hub_set(|st| st.prs[0].state = state.to_string());
        sh_git(&s.control(1), &["checkout", "-q", "--detach"]);
        let why = kept(&s, ask(&s, 10, Some(1), true), start, case);
        assert_eq!(
            why.contains("切回 foreman/ 開頭的那條分支，再按重試"),
            merged,
            "{why}"
        );
        assert_eq!(s.remote_branch(&b), Some(head), "{case}");
        if merged {
            sh_git(&s.control(1), &["checkout", "-q", &b]);
            assert_passed(ask(&s, 11, Some(1), true));
        }
    }

    // 切在自己開的別條分支上：那條的名字不能拿來找 PR，一樣停下叫人切回。
    let s = site("clean-off-other");
    implemented(&s);
    let b = branch_of(&s);
    let head = s.push(1);
    s.hub_pr(1, &b, Some(&head));
    s.hub_pr(77, "someone/else", None);
    sh_git(&s.control(1), &["checkout", "-q", "-b", "other"]);
    let back = "切回 foreman/ 開頭的那條分支，再按重試";
    // 後一列的號碼還是別人的：這份明明在，不能說它不見了。
    for (run, number) in [(10, 1), (11, 77)] {
        let why = kept(&s, ask(&s, run, Some(number), true), UNSEEN, "other");
        assert!(
            why.contains(back) && why.contains("沒有切在工作分支上"),
            "{why}"
        );
    }
    assert_eq!(s.remote_branch(&b), Some(head));

    // 「從哪一版開的分支」那個記號不見：數不出有沒有沒推的，不能當成沒開過分支、直接刪。
    let s = site("clean-no-base");
    implemented(&s);
    let b = branch_of(&s);
    let head = s.push(1);
    s.hub_pr(1, &b, Some(&head));
    sh_git(&s.control(1), &["update-ref", "-d", "refs/foreman/base"]);
    let why = kept(&s, ask(&s, 10, Some(1), true), UNSEEN, "no-base");
    assert!(why.contains("再按〔保留不清理〕"), "{why}");
}

#[test]
fn an_order_that_cannot_ask_github_does_not_trust_the_record() {
    // 換版前寫的派工單沒帶 GitHub 那段：停下，按重試（新的派工單）就會問。
    let s = site("clean-old-order");
    implemented(&s);
    s.push(1);
    let mut old = asking(&s, 10, Some(1), true);
    old.workspace.as_mut().unwrap().github = None;
    let why = kept(&s, act_with(&old, &mut |_| Ok(())).unwrap(), UNSEEN, "old");
    assert!(why.contains("按重試就會問"), "{why}");

    // 用假 GitHub、專案的遠端卻在網路上：叫不到，一樣不刪。
    let mut far = asking(&s, 11, Some(1), true);
    far.workspace.as_mut().unwrap().project.remote = Some("https://github.com/a/b".to_string());
    kept(&s, act_with(&far, &mut |_| Ok(())).unwrap(), UNSEEN, "far");

    // 沒有遠端的專案沒有 GitHub 可問：紀錄寫已合併不算數，照沒合併走（提交不在你的 repo 裡就不刪）。
    let s = site("clean-local-record");
    let local = |run: u64, action: &str| {
        let mut o = s.order(1, run, action);
        o.workspace.as_mut().unwrap().project.remote = None;
        o
    };
    let act = |o: &ProgramOrder| act_with(o, &mut |_| Ok(())).unwrap();
    assert_passed(act(&local(1, "open-workspace")));
    assert_passed(act(&local(2, "open-branch")));
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 1; }\n").unwrap();
    assert_passed(act(&local(3, "collect-changes")));
    let mut local = asking(&s, 12, Some(1), true);
    let ws = local.workspace.as_mut().unwrap();
    ws.github = None;
    ws.project.remote = None;
    // 紀錄連合的那一版都寫成現在這一版，也不算。
    local.workspace.as_mut().unwrap().pr.as_mut().unwrap().head =
        sh_git(&s.control(1), &["rev-parse", "HEAD"])
            .trim()
            .to_string();
    let why = broken(act_with(&local, &mut |_| Ok(())).unwrap());
    assert!(why.contains("還有 1 個提交不在你的 repo 裡"), "{why}");
    assert!(s.ai(1).exists() && s.control(1).exists());
}
