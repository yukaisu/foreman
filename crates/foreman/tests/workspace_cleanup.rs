//! 收尾（`cleanup`）：都推上去了就刪兩份資料夾與這件工作改名留著的舊份；有沒推上去的提交就停下不刪，原因寫分支、
//! 幾個提交、資料夾在哪；已經合併、GitHub 上的分支還是這一版才刪 GitHub 上的。做兩次沒事。
//!
//! 邊界：直接叫動作（`cleanup::run`），遠端是同一台機器上的裸 repo（tests/workspace_common）。PR 的狀態直接寫在派工單裡
//! （推分支與合併那一步還沒做，`prs` 表由它寫）。巡查派收尾時不叫 `prepare_work`、被砍掉重派的那條路在
//! tests/workspace_flow.rs；每個小步驟之間砍一次在 tests/workspace_crash.rs。
//!
//! 保護不到：真的 GitHub（分支保護、權限）；這裡用遠端的 `receive.denyDeletes` 模擬「刪不掉」。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{OrderPr, ProgramOrder, ProgramOutcome};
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

fn cleanup(s: &Site, run: u64, pr: Option<(&str, &str)>) -> ProgramOutcome {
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
    // 寫交接時多留的檔（沒取回）、這件工作改名留著的舊份、上次刪到一半的、暫存處。
    std::fs::write(s.ai(1).join("handoff-extra.md"), "交接\n").unwrap();
    std::fs::create_dir_all(s.places.work.join("j1.kept-5")).unwrap();
    std::fs::create_dir_all(s.places.work.join("j1.drop-r9")).unwrap();
    std::fs::create_dir_all(s.places.repos.join("j1.new-r9")).unwrap();
    std::fs::create_dir_all(s.dir.join("out/.foreman-staging/j1-r4/files")).unwrap();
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
    assert!(why.contains("foreman job retry 1"), "{why}");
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
