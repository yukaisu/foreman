//! 放棄後的收尾程式（`tidy-dropped`），分兩段：第一段關掉開著的 PR、沒推的改動（控制程式那份的提交、AI 那份沒取回的、
//! 改名留著的舊份）存起來（只有你看得到的專案推到 GitHub 上這件工作的分支，別人也看得到的存成這台的檔、不推）、
//! 記下資料夾當時的樣子，不刪；第二段（一天後）整份比過、跟存好那刻一樣才刪，
//! 不一樣就停下、資料夾都留著。推不上去、再試也一樣的停下附指令；連不上、沒登入的交「再試」。
//! 紀錄的 PR 號碼與狀態可能是假的或舊的：照 GitHub 的回答走，別人的 PR 一律不碰。
//!
//! 邊界：直接叫收尾程式（`tidy::run`），兩段用同一張派工單、第二段只把 `delete` 打開（`run_both`）；兩份資料夾、
//! 遠端（同一台機器上的裸 repo）、假 GitHub 照 tests/workspace_common 造。
//! 派收尾的那一層（排進收尾、起收尾工人、存好後等一天才派第二段、30 分鐘、5 分鐘再試）在 tests/drop_tidy_flow.rs。
//!
//! 保護不到：真的 GitHub（權限、分支保護、合併後自動刪分支的時間差）；這裡用遠端上直接刪分支模擬。
//! 第二段工人自己那道「有程式待在資料夾裡就先不刪」看的是真的 `/proc`，這裡造不出別的程式待在裡面（巡查那層同一道在
//! tests/drop_tidy_flow.rs 測）；兩道都只看兩份資料夾，不看改名留著的舊份。只有 AI 一份時量的是每個檔的路徑、大小與兩種時間，
//! 不讀內容：有人連檔案狀態改變時間都改回去（要動系統時間或直接改磁碟）就認不出來。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{
    OrderDropped, OrderPr, PrSaid, ProgramOrder, ProgramOutcome,
};
use foreman::engine::program::workspace::{ci, rerun_mark, tidy};
use foreman::workspace::{
    REF_AI_HEAD, REF_AI_TREE, REF_BASE, REF_BRANCH_DONE, REF_COLLECTED, REF_MERGING, REF_PLACING,
    REF_TAKEN, renew_ai, set_ref, snapshot, tree_of,
};
use foreman_core::table::Value;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use workspace_common::{Site, assert_passed, now_ms, pr_of, sh_git, site};

const BRANCH: &str = "foreman/1217-1";

/// 收尾交回的三樣：狀態、那句話、看到的 PR 結局。
#[derive(Debug)]
struct Said {
    state: String,
    detail: String,
    pr: Option<String>,
    /// 第一段存好時交回的那句（`tidy_saved`）。
    saved: Option<String>,
}

fn said(o: ProgramOutcome) -> Said {
    let ProgramOutcome::Passed { facts, .. } = o else {
        panic!("收尾一律交「過」：{o:?}");
    };
    let text = |k: &str| match facts.get(k) {
        Some(Value::Str(s)) => Some(s.clone()),
        None => None,
        other => panic!("{k} 該是字串：{other:?}"),
    };
    Said {
        state: text(tidy::STATE).expect("沒交 tidy_state"),
        detail: text(tidy::DETAIL).expect("沒交 tidy_detail"),
        pr: text(tidy::PR),
        saved: text(tidy::SAVED),
    }
}

/// 收尾的派工單：`pr` 是資料檔裡的 PR（沒有是 `None`）；沒有 PR 也帶 GitHub 那段（同 `watch.rs`）。
fn order(s: &Site, run: u64, pr: Option<&PrSaid>) -> ProgramOrder {
    let mut o = s.gh_order(1, run, tidy::ACTION, pr.cloned(), &[]);
    o.step_name = "tidy".to_string();
    o.sets = Vec::new();
    let ws = o.workspace.as_mut().unwrap();
    ws.pr = pr.map(|p| OrderPr {
        state: p.state.clone(),
        head: p.head.clone(),
    });
    ws.staging = Some(s.dir.join("out/.foreman-staging"));
    ws.dropped = Some(OrderDropped {
        keep: keep_path(s),
        since: 1,
        delete: false,
    });
    o
}

/// 存好的檔放哪（不帶副檔名）。
fn keep_path(s: &Site) -> std::path::PathBuf {
    s.dir.join("foreman.db-dropped/j1-1")
}

/// 跑一次第一段；存好了（`todo`）就斷言資料夾都還在，再跑第二段。回兩段接起來的：狀態照第二段，
/// 那句是第一段存好的那句接第二段的（同 `job show`），PR 結局照第一段。
fn run(s: &Site, run_no: u64, pr: Option<&PrSaid>) -> Said {
    run_both(s, order(s, run_no, pr))
}

/// 同 `run`，派工單由呼叫的人給（第二段用同一張、只把 `delete` 打開）。
fn run_both(s: &Site, o: ProgramOrder) -> Said {
    let before = [s.ai(1).exists(), s.control(1).exists()];
    let first = said(tidy::run(&o, &mut |_| Ok(())).unwrap());
    if first.state != "todo" {
        return first;
    }
    assert_eq!(
        [s.ai(1).exists(), s.control(1).exists()],
        before,
        "第一段不刪資料夾：{first:?}"
    );
    let second = said(tidy::run(&to_delete(o), &mut |_| Ok(())).unwrap());
    let detail = [first.saved.clone().unwrap_or_default(), second.detail]
        .into_iter()
        .filter(|d| !d.is_empty())
        .collect::<Vec<_>>()
        .join("；");
    Said {
        state: second.state,
        detail,
        pr: first.pr.or(second.pr),
        saved: first.saved,
    }
}

/// 把第一段的派工單改成第二段的（一天後巡查派的那張）。
fn to_delete(mut o: ProgramOrder) -> ProgramOrder {
    o.workspace
        .as_mut()
        .unwrap()
        .dropped
        .as_mut()
        .unwrap()
        .delete = true;
    o
}

fn head(s: &Site) -> String {
    sh_git(&s.control(1), &["rev-parse", "HEAD"])
        .trim()
        .to_string()
}

/// 控制程式那份某條分支在哪一版（不管現在切在哪）。
fn head_of(s: &Site, b: &str) -> String {
    sh_git(&s.control(1), &["rev-parse", &format!("refs/heads/{b}")])
        .trim()
        .to_string()
}

fn gone(s: &Site) -> bool {
    !s.ai(1).exists() && !s.control(1).exists() && kept_names(s).is_empty()
}

fn kept_names(s: &Site) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(&s.places.work)
        .map(|d| {
            d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with("j1.kept-"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// 推上遠端、開 PR。回 PR。
fn opened_pr(s: &Site) -> PrSaid {
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let o = s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[]));
    PrSaid {
        updated_at: Some(now_ms()),
        ..pr_of(&o)
    }
}

/// AI 那份改一個檔（不取回）。
fn ai_writes(s: &Site, file: &str, text: &str) {
    let p = s.ai(1).join(file);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// 把 AI 那份整份換新、舊的改名留著（開分支那格走回來時做的事）。兩次之間隔幾毫秒，名字裡的時間才不撞。
fn keep_old(s: &Site) {
    std::thread::sleep(std::time::Duration::from_millis(3));
    renew_ai(&s.control(1), &s.ai(1), "r9", true, &mut |_| Ok(())).unwrap();
}

/// 遠端分支上某一版某個檔的內容；沒有回 `None`。
fn file_on(s: &Site, rev: &str, path: &str) -> Option<String> {
    let o = std::process::Command::new("git")
        .args(["show", &format!("{rev}:{path}")])
        .current_dir(&s.remote)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    o.status
        .success()
        .then(|| String::from_utf8(o.stdout).unwrap())
}

/// 遠端分支從主分支起的每個提交的第一行，新到舊。
fn subjects(s: &Site, tip: &str) -> Vec<String> {
    sh_git(&s.remote, &["log", "--format=%s", &format!("main..{tip}")])
        .lines()
        .map(str::to_string)
        .collect()
}

/// 一個 `git ls-tree -r` 的整份清單（比內容一不一樣）。
fn tree_list(dir: &Path, rev: &str) -> String {
    sh_git(dir, &["ls-tree", "-r", rev])
}

#[test]
fn a_job_dropped_before_its_branch_is_just_removed() {
    let s = site("tidy-plan");
    assert_passed(s.act(1, 1, "open-workspace"));
    ai_writes(&s, "plan.md", "計畫草稿\n");
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(got.detail, "兩份資料夾已刪");
    assert!(gone(&s));
    assert_eq!(s.remote_branch(BRANCH), None, "沒開分支不推");
}

/// 專案最上層有檔名叫 `HEAD`，放棄時跟沒有那個檔一樣：什麼都沒寫的直接刪掉。
#[test]
fn a_file_called_head_does_not_keep_an_empty_job() {
    let s = site("tidy-head-file");
    s.on_main("head", &[("HEAD", Some(b"x\n"))]);
    assert_passed(s.act(1, 1, "open-workspace"));
    assert!(s.control(1).join("HEAD").is_file(), "現場沒做出來");
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(got.detail, "兩份資料夾已刪");
    assert!(gone(&s));
}

/// 同上：被切到別條分支的指回去，沒取回的照樣推到自己的分支。
#[test]
fn a_file_called_head_does_not_hide_a_moved_copy() {
    let s = site("tidy-head-file-moved");
    s.on_main("head", &[("HEAD", Some(b"x\n"))]);
    s.opened(1);
    meddle(&s, &[&["checkout", "-q", "-b", "elsewhere"]]);
    ai_writes(&s, "src/lib.rs", "pub fn a() { 7; }\n");
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    let tip = s.remote_branch(BRANCH).expect("該推到自己的分支");
    assert_eq!(subjects(&s, &tip), ["放棄時 AI 那份還沒取回的改動"]);
    assert_eq!(s.remote_branch("elsewhere"), None);
}

/// 同上：查 `.github/` 的改動推過沒有。
#[test]
fn a_file_called_head_does_not_hide_unpushed_ci_settings() {
    let s = site("tidy-head-file-ci");
    s.on_main("head", &[("HEAD", Some(b"x\n"))]);
    s.opened(1);
    ai_writes(&s, WF, "on: push\n");
    assert_passed(s.act(1, 3, "collect-changes"));
    let control = s.control(1);
    let now = sh_git(&control, &["rev-parse", "HEAD"]).trim().to_string();
    let before = sh_git(&control, &["rev-parse", "HEAD~1"])
        .trim()
        .to_string();
    let new = |pushed: &str| ci::not_yet_pushed(&control, "main", Some(pushed));
    assert_eq!((new(&now), new(&before)), (Ok(false), Ok(true)));
}

#[test]
fn unsaved_ai_work_on_a_fresh_branch_is_saved_and_pushed() {
    let s = site("tidy-fresh");
    s.opened(1);
    ai_writes(&s, "src/lib.rs", "pub fn a() { 7; }\n");
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert!(
        got.detail
            .contains(&format!("還沒推的 1 個提交推到分支 {BRANCH}")),
        "{got:?}"
    );
    assert!(got.detail.contains(&format!("git fetch origin {BRANCH}")));
    let tip = s.remote_branch(BRANCH).expect("該推上去");
    assert_eq!(
        file_on(&s, &tip, "src/lib.rs").as_deref(),
        Some("pub fn a() { 7; }\n")
    );
    assert_eq!(subjects(&s, &tip), ["放棄時 AI 那份還沒取回的改動"]);
    assert!(gone(&s));
}

/// 開了 PR、之後又取回一次（沒推）、AI 那份換新過一次留著舊份（舊份裡有沒取回的）、AI 那份又改了：
/// 回（場地, PR, 取回後的 HEAD）。
fn busy(name: &str) -> (Site, PrSaid, String) {
    let s = site(name);
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    ai_writes(&s, "src/lib.rs", "pub fn a() { 2; }\n");
    assert_passed(s.act(1, 6, "collect-changes"));
    let collected = head(&s);
    ai_writes(&s, "kept.txt", "舊份裡沒取回的\n");
    keep_old(&s);
    ai_writes(&s, "ai.txt", "AI 那份沒取回的\n");
    (s, pr, collected)
}

#[test]
fn an_open_pr_is_closed_and_everything_unpushed_lands_on_the_branch() {
    let (s, pr, collected) = busy("tidy-busy");
    let got = run(&s, 10, Some(&pr));
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(got.pr.as_deref(), Some("closed"));
    assert!(
        got.detail.starts_with(&format!(
            "已關掉 PR #{}；還沒推的 4 個提交推到分支",
            pr.number
        )),
        "{got:?}"
    );
    assert!(got.detail.ends_with("兩份資料夾已刪"), "{got:?}");
    assert_eq!(s.hub_state().prs[0].state, "CLOSED");
    let tip = s.remote_branch(BRANCH).unwrap();
    // 取回的那顆、舊份、AI 那份都找得到。
    let log = sh_git(&s.remote, &["rev-list", &tip]);
    assert!(log.contains(&collected), "取回的那顆要在分支上");
    assert_eq!(
        file_on(&s, &tip, "ai.txt").as_deref(),
        Some("AI 那份沒取回的\n")
    );
    let kept_change = sh_git(&s.remote, &["log", "--all", "--format=%H %s", &tip])
        .lines()
        .find(|l| l.contains("放棄時舊份"))
        .map(|l| l.split(' ').next().unwrap().to_string())
        .expect("舊份的改動要存成提交");
    assert_eq!(
        file_on(&s, &kept_change, "kept.txt").as_deref(),
        Some("舊份裡沒取回的\n")
    );
    // 舊份接進來不改分支的內容：最前面的內容是 AI 那份的（接在後面），沒有舊份的檔。
    assert_eq!(
        file_on(&s, &tip, "kept.txt"),
        None,
        "分支內容不能倒退成舊份的"
    );
    assert!(gone(&s));
    // 再收一次（上次收完才被砍）：PR 不再關、什麼都不動。
    let again = run(&s, 11, Some(&pr));
    assert_eq!(again.state, "done");
    assert_eq!(
        s.hub_state()
            .calls
            .iter()
            .filter(|c| c.starts_with("closed"))
            .count(),
        1
    );
}

#[test]
fn a_clean_kept_copy_is_skipped_and_a_dirty_one_never_moves_the_branch_back() {
    let s = site("tidy-two-kept");
    s.coded(1, "pub fn a() { 1; }\n");
    // 第一份舊份：乾淨（走回開資料夾那格、分支上有提交就會留下這種）。
    keep_old(&s);
    // 第二份：有改動。
    ai_writes(&s, "src/lib.rs", "pub fn a() { 0; }\n");
    keep_old(&s);
    let before = head(&s);
    let before_tree = tree_list(&s.control(1), &before);
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    let tip = s.remote_branch(BRANCH).unwrap();
    assert_eq!(
        tree_list(&s.remote, &tip),
        before_tree,
        "分支最前面的內容要跟存之前一樣"
    );
    let subs = subjects(&s, &tip);
    let joined = subs.iter().filter(|l| l.starts_with("接上舊份")).count();
    assert_eq!(joined, 1, "只存有改動的那份：{subs:?}");
    let saved = sh_git(&s.remote, &["log", "--format=%H %s", &tip])
        .lines()
        .find(|l| l.contains("放棄時舊份"))
        .map(|l| l.split(' ').next().unwrap().to_string())
        .unwrap();
    assert_eq!(
        file_on(&s, &saved, "src/lib.rs").as_deref(),
        Some("pub fn a() { 0; }\n"),
        "推上去的找得到舊份的改動"
    );
}

#[test]
fn killed_after_every_step_it_still_ends_the_same_way() {
    // 先數這個局面一共叫幾次 `mark`。
    let (s, pr, _) = busy("tidy-crash-count");
    ai_writes(&s, "kept2.txt", "第二份舊份\n");
    // 兩段串起來數：第二段（一天後）的 `mark` 接在第一段後面。
    let mut marks = Vec::new();
    let mut log = |m: &str| {
        marks.push(m.to_string());
        Ok(())
    };
    tidy::run(&order(&s, 10, Some(&pr)), &mut log).unwrap();
    tidy::run(&to_delete(order(&s, 10, Some(&pr))), &mut log).unwrap();
    for want in [
        "tidy:pr",
        "tidy:saved",
        "tidy:pushed",
        "tidy:deleting",
        "cleanup:ai",
        "cleanup:control",
    ] {
        assert!(marks.iter().any(|m| m == want), "沒經過 {want}：{marks:?}");
    }
    for k in 1..=marks.len() {
        let (s, pr, _) = busy(&format!("tidy-crash-{k}"));
        let mut n = 0;
        let mut kill = |m: &str| {
            n += 1;
            if n == k {
                Err(format!("砍在第 {k} 個（{m}）"))
            } else {
                Ok(())
            }
        };
        // 砍在第一段：巡查從第一段重派、存好後照樣等一天；砍在第二段：`delete_at` 已經寫了，重派的還是第二段。
        let got = if tidy::run(&order(&s, 10, Some(&pr)), &mut kill).is_err() {
            run(&s, 11, Some(&pr))
        } else {
            let second = tidy::run(&to_delete(order(&s, 10, Some(&pr))), &mut kill);
            assert!(second.is_err(), "第 {k} 個該被砍");
            said(tidy::run(&to_delete(order(&s, 11, Some(&pr))), &mut |_| Ok(())).unwrap())
        };
        assert_eq!(
            got.state,
            "done",
            "砍在第 {k} 個（{}）：{got:?}",
            marks[k - 1]
        );
        assert!(gone(&s), "砍在第 {k} 個：資料夾要刪掉");
        let hub = s.hub_state();
        assert_eq!(hub.prs[0].state, "CLOSED");
        assert_eq!(
            hub.calls.iter().filter(|c| c.starts_with("closed")).count(),
            1,
            "砍在第 {k} 個：PR 只關一次"
        );
        let tip = s.remote_branch(BRANCH).unwrap();
        let subs = subjects(&s, &tip);
        let count = |w: &str| subs.iter().filter(|l| l.starts_with(w)).count();
        assert_eq!(
            (
                count("接上舊份"),
                count("放棄時舊份"),
                count("放棄時 AI 那份")
            ),
            (1, 1, 1),
            "砍在第 {k} 個：每份只存一次：{subs:?}"
        );
        assert_eq!(
            file_on(&s, &tip, "ai.txt").as_deref(),
            Some("AI 那份沒取回的\n")
        );
    }
}

#[test]
fn a_branch_someone_else_moved_stops_with_commands_but_a_branch_ahead_is_fine() {
    // 分岔：遠端有控制程式那份沒有的提交、控制程式那份也有遠端沒有的。PR 已經關了，結果照樣帶上。
    let s = site("tidy-diverged");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let other = s.push_other(BRANCH, "other.txt");
    ai_writes(&s, "src/lib.rs", "pub fn a() { 2; }\n");
    assert_passed(s.act(1, 6, "collect-changes"));
    let got = run(&s, 10, Some(&pr));
    assert_eq!(got.state, "stuck", "{got:?}");
    assert_eq!(
        got.pr.as_deref(),
        Some("closed"),
        "關了 PR 之後才卡住也要帶"
    );
    assert!(
        got.detail.contains(&format!(
            "分支 {BRANCH} 上有不是控制程式推的提交（{}），還沒推的 1 個提交存不上去",
            &other[..7]
        )),
        "{got:?}"
    );
    assert!(
        got.detail
            .contains(&format!("push origin HEAD:refs/heads/{BRANCH}-kept"))
    );
    assert!(got.detail.contains("確定不要了就自己刪：rm -rf"));
    assert!(got.detail.contains(&s.control(1).display().to_string()));
    assert!(got.detail.contains(".kept-'*"));
    assert!(s.ai(1).exists() && s.control(1).exists(), "卡住時不刪");
    assert_eq!(s.remote_branch(BRANCH), Some(other), "不蓋掉別人的");

    // 同事在 PR 上多推過、控制程式那份的都在上面：不推、照刪。
    let s = site("tidy-ahead");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let other = s.push_other(BRANCH, "other.txt");
    let got = run(&s, 10, Some(&pr));
    assert_eq!(got.state, "done", "{got:?}");
    assert!(!got.detail.contains("推到分支"), "{got:?}");
    assert_eq!(s.remote_branch(BRANCH), Some(other));
    assert!(gone(&s));
}

#[test]
fn a_merged_pr_is_not_pushed_back_unless_something_new_was_saved() {
    // 已合併、GitHub 自動刪了分支、沒有新東西：不推回去。
    let s = site("tidy-merged");
    let h = s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let merged = pr_of(&s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h])));
    sh_git(
        &s.remote,
        &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
    );
    let got = run(&s, 10, Some(&merged));
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(s.remote_branch(BRANCH), None, "合併過的不推回去");
    assert!(gone(&s));

    // 資料檔還記著開著、GitHub 上其實合了：照實記成已合併，一樣不推回去。
    let s = site("tidy-merged-late");
    let h = s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    s.gh_act(&s.gh_order(1, 6, "merge", Some(pr.clone()), &[&h]));
    sh_git(
        &s.remote,
        &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
    );
    let got = run(&s, 10, Some(&pr));
    assert_eq!(
        (got.state.as_str(), got.pr.as_deref()),
        ("done", Some("merged")),
        "{got:?}"
    );
    assert!(got.detail.contains(&format!("PR #{} 已經合併", pr.number)));
    assert_eq!(s.remote_branch(BRANCH), None);

    // 已合併、舊份裡有沒取回的：照推（不推就丟了）。
    let s = site("tidy-merged-kept");
    let h = s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let merged = pr_of(&s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h])));
    ai_writes(&s, "late.txt", "合併後才改的\n");
    keep_old(&s);
    sh_git(
        &s.remote,
        &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
    );
    let got = run(&s, 10, Some(&merged));
    assert_eq!(got.state, "done", "{got:?}");
    let tip = s.remote_branch(BRANCH).expect("有新存的要推");
    assert!(subjects(&s, &tip).iter().any(|l| l.starts_with("接上舊份")));
}

#[test]
fn a_branch_with_a_strange_name_or_a_vanished_pr() {
    let s = site("tidy-name");
    s.coded(1, "pub fn a() { 1; }\n");
    sh_git(&s.control(1), &["branch", "-m", "mine"]);
    let got = run(&s, 10, None);
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(got.detail.contains("沒有切在這件工作自己的分支"), "{got:?}");
    assert!(s.control(1).exists());

    // GitHub 上找不到這個 PR（repo 被刪、換過名）：當成沒有要關的，往下走。
    let s = site("tidy-no-pr");
    s.coded(1, "pub fn a() { 1; }\n");
    let mut pr = opened_pr(&s);
    pr.number = 99;
    s.hub_set(|st| st.prs.clear());
    let got = run(&s, 10, Some(&pr));
    assert_eq!(got.state, "done", "{got:?}");
    assert!(got.detail.contains("GitHub 上找不到 PR #99"), "{got:?}");
    assert_eq!(got.pr, None);
    assert!(gone(&s));
}

/// 開 PR 那格開好了、還沒交結果就被收掉：資料檔沒有 PR，照分支名找到那張關掉。連不上、沒登入照樣再試，不會先刪資料夾；
/// 分支沒推過的不查（沒登入也收得完）。
#[test]
fn a_pr_the_store_never_heard_of_is_closed_too() {
    let s = site("tidy-unseen-pr");
    s.coded(1, "pub fn a() { 1; }\n");
    opened_pr(&s);
    s.hub_set(|st| st.faults.logged_out = true);
    let got = run(&s, 10, None);
    assert_eq!(got.state, "retry", "{got:?}");
    assert!(s.control(1).exists());
    s.hub_set(|st| st.faults.logged_out = false);
    let got = run(&s, 11, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert!(got.detail.starts_with("已關掉 PR #1；"), "{got:?}");
    assert_eq!(s.hub_state().prs[0].state, "CLOSED");
    assert!(gone(&s));

    // 記著的那張早就關了、送回去修後又開好一張沒記下：第二張也關。
    for state in ["checking", "closed"] {
        let s = site(&format!("tidy-second-pr-{state}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let mut old = opened_pr(&s);
        s.hub_set(|st| st.prs[0].state = "CLOSED".to_string());
        opened_pr(&s);
        old.state = state.to_string();
        let got = run(&s, 10, Some(&old));
        assert_eq!(got.state, "done", "{got:?}");
        assert!(got.detail.contains("已關掉 PR #2"), "{got:?}");
        assert_eq!(got.pr.as_deref(), Some("closed"));
        assert_eq!(s.hub_state().prs[1].state, "CLOSED");
    }

    // 同事在這條分支上多推過，還是自己的：照關。上次被砍掉留下的鎖檔不耽誤抓分支。
    let s = site("tidy-unseen-ahead");
    s.coded(1, "pub fn a() { 1; }\n");
    opened_pr(&s);
    s.push_other(BRANCH, "other.txt");
    let lock = s.control(1).join(".git/refs/foreman/pr-head.lock");
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    std::fs::write(lock, "").unwrap();
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(s.hub_state().prs[0].state, "CLOSED");

    // 遠端同名分支是別人的（跟自己的分岔）：那張 PR 不動。
    let s = site("tidy-foreign-pr");
    s.coded(1, "pub fn a() { 1; }\n");
    opened_pr(&s);
    sh_git(
        &s.remote,
        &["update-ref", &format!("refs/heads/{BRANCH}"), "main"],
    );
    s.push_other(BRANCH, "theirs.txt");
    let got = run(&s, 10, None);
    assert_eq!(got.state, "stuck", "{got:?}");
    assert_eq!(s.hub_state().prs[0].state, "OPEN", "別人的 PR 不關");

    // 推過之後又取回一次、還沒推：遠端比這裡舊，還是自己的。
    let s = site("tidy-unseen-behind");
    s.coded(1, "pub fn a() { 1; }\n");
    opened_pr(&s);
    ai_writes(&s, "late.txt", "取回了還沒推的\n");
    assert_passed(s.act(1, 6, "collect-changes"));
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(s.hub_state().prs[0].state, "CLOSED", "{got:?}");

    let s = site("tidy-never-pushed");
    s.opened(1);
    s.hub_set(|st| st.faults.logged_out = true);
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
}

#[test]
fn offline_or_logged_out_comes_back_later_without_delete_commands() {
    let s = site("tidy-offline");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    s.hub_set(|st| st.faults.fail_next = 1);
    let got = run(&s, 10, Some(&pr));
    assert_eq!(got.state, "retry", "{got:?}");
    assert!(got.detail.starts_with("連不上，5 分鐘後再試："), "{got:?}");
    assert!(!got.detail.contains("rm -rf"));
    assert!(s.control(1).exists());

    s.hub_set(|st| st.faults.logged_out = true);
    let got = run(&s, 11, Some(&pr));
    assert_eq!(got.state, "retry", "{got:?}");
    assert_eq!(
        got.detail,
        "gh 沒登入，在這台機器跑 gh auth login，登入後 5 分鐘內自己接著收"
    );
    assert!(s.control(1).exists());

    s.hub_set(|st| st.faults.logged_out = false);
    let got = run(&s, 12, Some(&pr));
    assert_eq!(got.state, "done", "{got:?}");
    assert!(gone(&s));
}

#[test]
fn a_project_without_a_remote_never_writes_your_repo() {
    let local = |o: &mut ProgramOrder| {
        o.workspace.as_mut().unwrap().project.remote = None;
    };
    let act = |s: &Site, run: u64, action: &str| {
        let mut o = s.order(1, run, action);
        local(&mut o);
        assert_passed(workspace_common::act_with(&o, &mut |_| Ok(())).unwrap());
    };
    let refs = |s: &Site| sh_git(&s.user, &["for-each-ref"]);
    // 提交都不在你的 repo：卡住，你的 repo 前後一字不差。
    let s = site("tidy-local-stuck");
    act(&s, 1, "open-workspace");
    act(&s, 2, "open-branch");
    ai_writes(&s, "code.txt", "實作\n");
    act(&s, 3, "collect-changes");
    let before = refs(&s);
    let mut o = order(&s, 10, None);
    local(&mut o);
    let got = said(tidy::run(&o, &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(
        got.detail
            .contains(&format!("分支 {BRANCH} 還有 1 個提交不在你的 repo 裡")),
        "{got:?}"
    );
    assert!(got.detail.contains(&format!(
        "要留：git -C '{}' fetch '{}' {BRANCH}:{BRANCH}",
        s.user.display(),
        s.control(1).display()
    )));
    assert_eq!(refs(&s), before, "控制程式不寫你的 repo");
    assert!(s.control(1).exists());

    // 照它印的指令抓進你的 repo 之後：照刪。
    sh_git(
        &s.user,
        &[
            "fetch",
            s.control(1).to_str().unwrap(),
            &format!("{BRANCH}:{BRANCH}"),
        ],
    );
    let mut o = order(&s, 11, None);
    local(&mut o);
    let got = run_both(&s, o);
    assert_eq!(got.state, "done", "{got:?}");
    assert!(gone(&s));
}

#[test]
fn conflict_markers_are_saved_only_if_the_ai_touched_them() {
    // 合併那格遇到文字衝突：帶記號的內容放進 AI 那份、記 `ai-tree`。AI 還沒動手就放棄：跟上次同步的一樣，不存。
    let marked = |name: &str| {
        let s = site(name);
        s.coded(1, "pub fn a() { 1; }\n");
        s.push(1);
        let main = s.on_main("m", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
        ai_writes(
            &s,
            "src/lib.rs",
            "<<<<<<< ours\n1\n=======\n9\n>>>>>>> main\n",
        );
        let control = s.control(1);
        let from = tree_of(&control, &head(&s)).unwrap();
        let snap = snapshot(&control, &s.ai(1), &from).unwrap();
        set_ref(&control, REF_AI_TREE, &snap.tree).unwrap();
        sh_git(&control, &["fetch", "-q", "origin", "main"]);
        set_ref(&control, REF_MERGING, &main).unwrap();
        s
    };
    let s = marked("tidy-marked");
    let pushed = s.remote_branch(BRANCH).unwrap();
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(s.remote_branch(BRANCH), Some(pushed), "沒新東西不推");

    // AI 改過帶記號的檔：照存一個提交。
    let s = marked("tidy-marked-edited");
    ai_writes(&s, "src/lib.rs", "pub fn a() { 10; }\n");
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    let tip = s.remote_branch(BRANCH).unwrap();
    assert_eq!(
        file_on(&s, &tip, "src/lib.rs").as_deref(),
        Some("pub fn a() { 10; }\n")
    );
}

/// 控制程式正在換 AI 那份的檔、換到一半就放棄：那半份不是 AI 改的，不存、不推；帶不走的檔照樣列。
#[test]
fn files_half_swapped_are_not_saved_as_the_ais_work() {
    for placing in [true, false] {
        let s = site(&format!("tidy-half-swapped-{placing}"));
        let head = s.coded(1, "pub fn a() { 1; }\n");
        s.push(1);
        let pushed = s.remote_branch(BRANCH).unwrap();
        ai_writes(&s, "news.txt", "換到一半的\n");
        let big = std::fs::File::create(s.ai(1).join("big.bin")).unwrap();
        big.set_len(51 * 1024 * 1024).unwrap();
        if placing {
            set_ref(&s.control(1), REF_PLACING, &head).unwrap();
        }
        let got = run(&s, 10, None);
        assert_eq!(got.state, "done", "{got:?}");
        assert!(format!("{got:?}").contains("big.bin"), "{got:?}");
        let tip = s.remote_branch(BRANCH).unwrap();
        assert_eq!(tip == pushed, placing, "真的是 AI 改的照樣存");
    }
}

#[test]
fn the_delete_command_works_when_pasted_even_with_spaces_in_the_path() {
    // 資料夾路徑有空格、分岔卡住：照印出來的刪除指令貼到終端機跑，刪掉的正好是這件工作的東西，旁邊別件的不動。
    let s = site("tidy spaced path");
    s.coded(1, "pub fn a() { 1; }\n");
    s.push(1);
    s.push_other(BRANCH, "other.txt");
    ai_writes(&s, "src/lib.rs", "pub fn a() { 2; }\n");
    assert_passed(s.act(1, 6, "collect-changes"));
    keep_old(&s);
    std::fs::create_dir_all(s.places.work.join("j12")).unwrap();
    std::fs::create_dir_all(s.dir.join("out/.foreman-staging/j1-r4")).unwrap();
    std::fs::create_dir_all(s.dir.join("out/.foreman-staging/j12-r1")).unwrap();
    let got = run(&s, 10, None);
    assert_eq!(got.state, "stuck", "{got:?}");
    let cmd = got
        .detail
        .lines()
        .find_map(|l| l.strip_prefix("確定不要了就自己刪："))
        .expect("該附刪除指令")
        .to_string();
    let out = std::process::Command::new("sh")
        .args(["-c", &cmd])
        .output()
        .unwrap();
    assert!(out.status.success(), "{cmd}：{out:?}");
    assert!(gone(&s), "照指令刪完，這件的資料夾與舊份都不在：{cmd}");
    assert!(!s.places.work.join("j1.owner").exists());
    assert!(s.places.work.join("j12").exists(), "別件的不能刪");
    assert!(s.dir.join("out/.foreman-staging/j12-r1").exists());
    assert!(!s.dir.join("out/.foreman-staging/j1-r4").exists());
    assert!(s.user.exists() && s.remote.exists());
}

#[test]
fn a_file_too_big_to_keep_is_named_even_when_nothing_else_changed() {
    let s = site("tidy-too-big");
    s.coded(1, "pub fn a() { 1; }\n");
    s.push(1);
    let big = std::fs::File::create(s.ai(1).join("big.bin")).unwrap();
    big.set_len(60 * 1024 * 1024).unwrap();
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert!(
        got.detail.contains("帶不走、沒存的檔：big.bin（60 MB"),
        "資料夾刪掉之前要說哪個檔沒存：{got:?}"
    );
}

const WF: &str = ".github/workflows/x.yml";

/// 沒推過的 `.github/` 改動放棄時不推（按過〔看過了，推上去〕、還沒推的也一樣）：推上去 GitHub 就可能照新的跑。
/// 資料夾留著，寫得出怎麼抓回來。
#[test]
fn unpushed_ci_settings_are_never_pushed_when_dropped() {
    let cases = ["從沒推過", "看過、還沒推", "推過別的", "推過再改"];
    for (n, case) in cases.into_iter().enumerate() {
        let s = site(&format!("drop-ci-{n}"));
        s.opened(1);
        let pr = match case {
            "從沒推過" | "看過、還沒推" => None,
            "推過別的" => {
                ai_writes(&s, "src/lib.rs", "pub fn a() { 1; }\n");
                assert_passed(s.act(1, 3, "collect-changes"));
                Some(opened_pr(&s))
            }
            _ => {
                ai_writes(&s, WF, "on: push\n");
                assert_passed(s.act(1, 3, "collect-changes"));
                Some(opened_pr(&s))
            }
        };
        let before = s.remote_branch(BRANCH);
        ai_writes(&s, WF, "on: [push, pull_request]\n");
        let mut order = order(&s, 10, pr.as_ref());
        if case == "看過、還沒推" {
            assert_passed(s.act(1, 3, "collect-changes"));
            let gh = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
            gh.looked = ci::fingerprint(&s.control(1), "main").unwrap();
            assert_ne!(gh.looked, "");
        }
        let got = said(tidy::run(&order, &mut |_| Ok(())).unwrap());
        assert_eq!(got.state, "stuck", "{case}：{got:?}");
        assert_eq!(s.remote_branch(BRANCH), before, "{case}：推上去了");
        assert!(s.control(1).exists(), "{case}：資料夾刪了");
        // 收尾自己那道寫得出為什麼不推；拿掉它還有 `outbound::push` 那道擋著，但沒有這句。
        let why =
            got.detail.contains("改到 .github/") && got.detail.contains("推上去就可能照新的跑");
        assert!(why, "{case}：{got:?}");
        // 印的那行照貼，分支就進了使用者的 repo。
        let line = (got.detail.lines()).find_map(|l| l.strip_prefix("要留："));
        let ok = std::process::Command::new("sh")
            .args(["-c", line.unwrap()])
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()
            .unwrap();
        assert!(ok.success());
        assert_eq!(
            file_on(&s, sh_git(&s.control(1), &["rev-parse", "HEAD"]).trim(), WF),
            None,
            "{case}：遠端找得到那一版"
        );
        assert!(sh_git(&s.user, &["show", &format!("{BRANCH}:{WF}")]).contains("pull_request"));
    }
}

/// 早就推過、只剩別的沒推，或別人從主分支併進來的：照舊推上去、清乾淨。合併後遠端分支被刪的拿 PR 記的那一版比。
#[test]
fn ci_settings_already_pushed_do_not_hold_the_rest() {
    let s = site("drop-ci-pushed");
    s.opened(1);
    ai_writes(&s, WF, "on: push\n");
    assert_passed(s.act(1, 3, "collect-changes"));
    let pr = opened_pr(&s);
    ai_writes(&s, "src/lib.rs", "pub fn a() { 2; }\n");
    let got = run(&s, 10, Some(&pr));
    assert_eq!(got.state, "done", "{got:?}");
    assert!(gone(&s));

    // 併主分支併到一半放棄：主分支那次改的 `.github/` 不是這件改的，照推；這件自己又改了就不推。
    for (mine, state) in [(false, "done"), (true, "stuck")] {
        let s = site(&format!("drop-ci-merging-{mine}"));
        s.coded(1, "pub fn a() { 1; }\n");
        s.push(1);
        let theirs: [(&str, Option<&[u8]>); 2] = [
            ("src/lib.rs", Some(b"pub fn a() { 9; }\n")),
            (WF, Some(b"on: push\n")),
        ];
        let main = s.on_main("m", &theirs);
        ai_writes(&s, "src/lib.rs", "pub fn a() { 10; }\n");
        ai_writes(&s, WF, if mine { "on: [push]\n" } else { "on: push\n" });
        let control = s.control(1);
        sh_git(&control, &["fetch", "-q", "origin", "main"]);
        set_ref(&control, REF_MERGING, &main).unwrap();
        let got = run(&s, 10, None);
        assert_eq!(got.state, state, "自己又改了：{mine}：{got:?}");
    }

    let s = site("drop-ci-merged");
    s.opened(1);
    ai_writes(&s, WF, "on: push\n");
    assert_passed(s.act(1, 3, "collect-changes"));
    let h = head(&s);
    let pr = opened_pr(&s);
    let merged = pr_of(&s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h])));
    sh_git(
        &s.remote,
        &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
    );
    ai_writes(&s, "late.txt", "x\n");
    let got = run(&s, 10, Some(&merged));
    assert_eq!(got.state, "done", "{got:?}");
}

/// PR 被合進別的分支、分支又被 GitHub 刪了：不記成已合併，改動推回工作分支才刪資料夾。
#[test]
fn a_pr_merged_into_another_branch_keeps_the_work() {
    let s = site("tidy-merged-elsewhere");
    let h = s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    s.gh_act(&s.gh_order(1, 6, "merge", Some(pr.clone()), &[&h]));
    s.hub_set(|st| st.prs[0].base = "release".to_string());
    sh_git(
        &s.remote,
        &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
    );
    let got = run(&s, 10, Some(&pr));
    assert_eq!(
        (got.state.as_str(), got.pr.as_deref()),
        ("done", Some("closed")),
        "{got:?}"
    );
    assert!(got.detail.contains("合進了 release"), "{got:?}");
    assert_eq!(s.remote_branch(BRANCH), Some(h), "改動要留在工作分支上");
}

/// 別人開著的 PR #77（同一個 repo、別條分支）。
fn someone_elses(s: &Site) {
    s.hub_set(|st| {
        let mut p = st.prs[0].clone();
        p.number = 77;
        p.head_ref = "someone/else".to_string();
        p.state = "OPEN".to_string();
        p.merged_head = None;
        st.prs.push(p);
    });
}

fn state_of(s: &Site, n: i64) -> String {
    (s.hub_state().prs.iter())
        .find(|p| p.number == n)
        .unwrap()
        .state
        .clone()
}

/// 紀錄寫的那一列：號碼、狀態換掉，那一版換成亂的（不該有人用它）。
fn record(pr: &PrSaid, n: i64, state: &str) -> PrSaid {
    PrSaid {
        number: n,
        state: state.to_string(),
        head: "f".repeat(40),
        ..pr.clone()
    }
}

/// 在假 GitHub 真的合併掉，工作分支跟著刪（GitHub 合併後自動刪）。
fn really_merged(s: &Site, pr: &PrSaid, head: &str) {
    s.gh_act(&s.gh_order(1, 6, "merge", Some(pr.clone()), &[head]));
    assert_eq!(state_of(s, pr.number), "MERGED");
    sh_git(
        &s.remote,
        &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
    );
}

#[test]
fn a_record_that_says_merged_is_asked_again_before_anything_is_dropped() {
    // 紀錄寫已合併、GitHub 上還開著：PR 關掉，還沒取回的也推上去，不會不見。
    let s = site("tidy-claimed-open");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    ai_writes(&s, "late.txt", "還沒取回的\n");
    let got = run(&s, 10, Some(&record(&pr, pr.number, "merged")));
    assert_eq!(
        (got.state.as_str(), got.pr.as_deref()),
        ("done", Some("closed")),
        "{got:?}"
    );
    assert_eq!(state_of(&s, pr.number), "CLOSED");
    let tip = s.remote_branch(BRANCH).unwrap();
    assert!(file_on(&s, &tip, "late.txt").is_some(), "{got:?}");

    // 專案接不上 GitHub（派工單沒有那段）：當成沒合併；也問不到誰看得到，當成別人看得到，存這台、不推。
    let s = site("tidy-claimed-nowhere");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = record(&opened_pr(&s), 1, "merged");
    ai_writes(&s, "late.txt", "還沒取回的\n");
    let mut o = order(&s, 10, Some(&pr));
    let ws = o.workspace.as_mut().unwrap();
    ws.github = None;
    ws.pr.as_mut().unwrap().head = head(&s);
    let refs = remote_refs(&s);
    let got = run_both(&s, o);
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(remote_refs(&s), refs, "不推：{got:?}");
    assert!(got.detail.contains("查不出這個專案誰看得到"), "{got:?}");
    assert_eq!(
        taken_back(&s, &got, "late.txt").as_deref(),
        Some("還沒取回的\n")
    );

    // 同上，改動已經取回成提交、紀錄寫合的就是那一版：一樣要存，不能當成已經在主分支。
    let s = site("tidy-claimed-nowhere-saved");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = record(&opened_pr(&s), 1, "merged");
    ai_writes(&s, "late.txt", "取回了還沒推的\n");
    assert_passed(s.act(1, 6, "collect-changes"));
    let mut o = order(&s, 10, Some(&pr));
    let ws = o.workspace.as_mut().unwrap();
    ws.github = None;
    ws.pr.as_mut().unwrap().head = head(&s);
    let refs = remote_refs(&s);
    let got = run_both(&s, o);
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(remote_refs(&s), refs, "不推：{got:?}");
    assert_eq!(
        taken_back(&s, &got, "late.txt").as_deref(),
        Some("取回了還沒推的\n")
    );
}

/// 紀錄的號碼是別人的、自己那張已經合併，AI 那份還有沒取回的：存成提交之後才被砍，重來照樣認得出自己那張合併過
/// （比的是存之前的那一版，不是多存了一顆的 HEAD）。
#[test]
fn killed_after_saving_the_merged_pr_is_still_recognised() {
    let mut saved = 0;
    for k in 1.. {
        let s = site(&format!("tidy-number-saved-{k}"));
        let h = s.coded(1, "pub fn a() { 1; }\n");
        let pr = opened_pr(&s);
        really_merged(&s, &pr, &h);
        someone_elses(&s);
        ai_writes(&s, "late.txt", "還沒取回的\n");
        let row = record(&pr, 77, "open");
        let mut n = 0;
        let first = tidy::run(&order(&s, 10, Some(&row)), &mut |_| {
            n += 1;
            if n == k { Err("砍".into()) } else { Ok(()) }
        });
        if first.is_ok() {
            break;
        }
        // 控制程式那份刪掉之後才被砍的，沒有分支名可以找，不在這支看。
        if !s.control(1).exists() {
            continue;
        }
        saved += usize::from(head(&s) != h);
        let got = run(&s, 11, Some(&row));
        assert_eq!(got.pr.as_deref(), Some("merged"), "第 {k} 步：{got:?}");
    }
    assert!(saved > 0, "沒有一次砍在存好之後");
}

#[test]
fn a_wrong_number_never_touches_someone_elses_pr() {
    // 紀錄的號碼是別人的（#77）或 GitHub 上找不到（#99）；自己那張 #1 還開著 → 關 #1；已經合併 → 分支不推回去。
    for number in [77, 99] {
        for merged in [false, true] {
            let s = site(&format!("tidy-number-{number}-{merged}"));
            let h = s.coded(1, "pub fn a() { 1; }\n");
            let pr = opened_pr(&s);
            if merged {
                really_merged(&s, &pr, &h);
            }
            someone_elses(&s);
            let got = run(&s, 10, Some(&record(&pr, number, "merged")));
            let (own, end) = if merged {
                ("MERGED", "merged")
            } else {
                ("CLOSED", "closed")
            };
            assert_eq!(
                (got.state.as_str(), got.pr.as_deref()),
                ("done", Some(end)),
                "{got:?}"
            );
            assert_eq!(state_of(&s, 77), "OPEN", "{got:?}");
            assert_eq!(state_of(&s, pr.number), own, "{got:?}");
            assert_eq!(s.remote_branch(BRANCH).is_none(), merged, "{got:?}");
            assert!(gone(&s));
        }
    }
}

#[test]
fn without_the_control_copy_only_a_pr_named_after_this_job_is_closed() {
    for (case, number, state, own, end) in [
        // 認得出是這件的：照關。
        ("open", 1, "open", "CLOSED", Some("closed")),
        // 紀錄寫已合併、GitHub 說開著：號碼也可能不對，不關，請使用者自己看。
        ("claimed", 1, "merged", "OPEN", None),
        ("others", 77, "open", "OPEN", None),
    ] {
        let s = site(&format!("tidy-gone-{case}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let pr = opened_pr(&s);
        someone_elses(&s);
        std::fs::remove_dir_all(s.control(1)).unwrap();
        let got = run(&s, 10, Some(&record(&pr, number, state)));
        assert_eq!(
            (got.state.as_str(), got.pr.as_deref()),
            ("stuck", end),
            "{got:?}"
        );
        assert!(got.detail.contains("不見了"), "{got:?}");
        assert!(s.ai(1).exists(), "{got:?}");
        assert_eq!(state_of(&s, pr.number), own, "{got:?}");
        assert_eq!(state_of(&s, 77), "OPEN", "{got:?}");
        if case == "claimed" {
            assert!(got.detail.contains("PR #1 還開著"), "{got:?}");
        }
    }

    // 撞名時接 `-2` 的也認得（真的走一次開分支那格造出來的名字）；別件工作的（編號只有開頭一樣）不認。
    let s = site("tidy-gone-second");
    sh_git(
        &s.remote,
        &["update-ref", &format!("refs/heads/{BRANCH}"), "main"],
    );
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    assert_eq!(s.hub_state().prs[0].head_ref, format!("{BRANCH}-2"));
    std::fs::remove_dir_all(s.control(1)).unwrap();
    s.hub_set(|st| {
        let mut p = st.prs[0].clone();
        p.number = 12;
        p.head_ref = "foreman/1217-12".to_string();
        st.prs.push(p);
    });
    run(&s, 10, Some(&record(&pr, 12, "open")));
    assert_eq!(state_of(&s, 12), "OPEN");
    run(&s, 11, Some(&record(&pr, pr.number, "open")));
    assert_eq!(state_of(&s, pr.number), "CLOSED");
}

#[test]
fn unpushed_ci_settings_stay_put_whatever_the_record_says() {
    // 沒推過的 `.github/` 改動、GitHub 上的分支又不在：紀錄寫的那一版不能拿來當「推過了」。
    for (state, number) in [("merged", 1), ("closed", 1), ("open", 77)] {
        let s = site(&format!("tidy-ci-{state}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let pr = opened_pr(&s);
        someone_elses(&s);
        let c = s.control(1);
        std::fs::create_dir_all(c.join(".github/workflows")).unwrap();
        std::fs::write(c.join(".github/workflows/x.yml"), "on: push\n").unwrap();
        sh_git(&c, &["add", "-A"]);
        sh_git(&c, &["commit", "-q", "-m", "ci"]);
        sh_git(
            &s.remote,
            &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
        );
        let row = PrSaid {
            head: head(&s),
            ..record(&pr, number, state)
        };
        let got = run(&s, 10, Some(&row));
        assert_eq!(got.state, "stuck", "{state}：{got:?}");
        assert!(got.detail.contains(".github/"), "{got:?}");
        assert_eq!(s.remote_branch(BRANCH), None, "{state}：不能推");
        assert!(s.control(1).exists());
    }
}

#[test]
fn killed_anywhere_with_a_wrong_number_someone_elses_pr_stays_open() {
    for merged in [true, false] {
        for k in 1.. {
            let s = site(&format!("tidy-number-kill-{merged}-{k}"));
            let h = s.coded(1, "pub fn a() { 1; }\n");
            let pr = opened_pr(&s);
            if merged {
                really_merged(&s, &pr, &h);
            }
            someone_elses(&s);
            let row = record(&pr, 77, "open");
            let mut n = 0;
            let first = tidy::run(&order(&s, 10, Some(&row)), &mut |_| {
                n += 1;
                if n == k { Err("砍".into()) } else { Ok(()) }
            });
            let done = first.is_ok();
            let got = if done {
                // 第一段一步都沒砍到：接著跑第二段刪資料夾。
                said(tidy::run(&to_delete(order(&s, 11, Some(&row))), &mut |_| Ok(())).unwrap())
            } else {
                run(&s, 11, Some(&row))
            };
            assert_eq!(got.state, "done", "第 {k} 步：{got:?}");
            assert_eq!(state_of(&s, 77), "OPEN", "第 {k} 步");
            let own = if merged { "MERGED" } else { "CLOSED" };
            assert_eq!(state_of(&s, pr.number), own, "第 {k} 步");
            assert_eq!(s.remote_branch(BRANCH).is_none(), merged, "第 {k} 步");
            assert!(gone(&s), "第 {k} 步");
            if done {
                assert!(k > 1, "一步都沒砍到");
                break;
            }
        }
    }
}

#[test]
fn a_folder_turned_into_a_link_is_left_alone_until_the_link_is_removed() {
    // AI 那份、AI 那份指到不在的位置、改名留著的舊份。
    for case in ["ai", "nowhere", "kept"] {
        let s = site(&format!("tidy-link-{case}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let pr = opened_pr(&s);
        let before = s.remote_branch(BRANCH);
        let away = s.dir.join("away");
        std::fs::create_dir_all(&away).unwrap();
        std::fs::write(away.join("mine.txt"), "我的").unwrap();
        let link = if case == "kept" {
            s.places.work.join("j1.kept-5")
        } else {
            std::fs::remove_dir_all(s.ai(1)).unwrap();
            s.ai(1)
        };
        let to = if case == "nowhere" {
            s.dir.join("nowhere")
        } else {
            away.clone()
        };
        std::os::unix::fs::symlink(&to, &link).unwrap();
        let got = run(&s, 10, Some(&pr));
        assert_eq!(got.state, "retry", "{case}：{got:?}");
        assert!(
            got.detail.contains(&format!("指到 {}", to.display()))
                && got.detail.contains("只刪捷徑就好"),
            "{got:?}"
        );
        assert_eq!(state_of(&s, pr.number), "OPEN", "{case}：什麼都還沒動");
        assert_eq!(s.remote_branch(BRANCH), before, "{case}");
        assert!(s.control(1).exists(), "{case}");
        let left: Vec<_> = std::fs::read_dir(&away).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "{case}：捷徑指去的資料夾不能動");

        std::fs::remove_file(&link).unwrap();
        let got = run(&s, 11, Some(&pr));
        assert_eq!(got.state, "done", "{case}：{got:?}");
        assert_eq!(state_of(&s, pr.number), "CLOSED", "{case}");
        assert!(gone(&s) && away.join("mine.txt").exists(), "{case}");
    }
}

/// 「從哪一版開的分支」那個記號不見：看得出開過分支的不能當成沒開過、直接刪，資料夾留著等人看。沒開過的照舊刪。
#[test]
fn a_lost_starting_point_never_deletes_unpushed_work() {
    for case in ["marker", "commits", "detached"] {
        let s = site(&format!("tidy-lost-base-{case}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let pr = opened_pr(&s);
        let pushed = s.remote_branch(BRANCH);
        ai_writes(&s, "late.txt", "取回了還沒推的\n");
        assert_passed(s.act(1, 6, "collect-changes"));
        let c = s.control(1);
        sh_git(&c, &["update-ref", "-d", "refs/foreman/base"]);
        if case != "marker" {
            sh_git(&c, &["update-ref", "-d", REF_BRANCH_DONE]);
        }
        if case == "detached" {
            sh_git(&c, &["checkout", "-q", "--detach", "origin/main"]);
        }
        let work = head_of(&s, BRANCH);
        let got = run(&s, 10, Some(&record(&pr, pr.number, "merged")));
        // 只有起點不見：主分支重抓就算得回來，推上去才刪。
        if case == "marker" {
            assert_eq!(got.state, "done", "{got:?}");
            assert_eq!(s.remote_branch(BRANCH), Some(work), "{got:?}");
            assert_eq!(state_of(&s, pr.number), "CLOSED");
            assert!(gone(&s));
            continue;
        }
        assert_eq!(got.state, "stuck", "{case}：{got:?}");
        assert!(got.detail.contains("記號不見了"), "{case}：{got:?}");
        assert!(s.ai(1).exists() && c.exists(), "{case}");
        assert_eq!(s.remote_branch(BRANCH), pushed, "{case}");
        // 讀得到自己的分支名就關掉；讀不到又跟紀錄不合的不關，要說得出來。
        let (end, says) = if case == "detached" {
            ("OPEN", "請自己到 GitHub 關")
        } else {
            ("CLOSED", "已關掉 PR #1")
        };
        assert_eq!(state_of(&s, pr.number), end, "{case}");
        assert!(got.detail.contains(says), "{case}：{got:?}");
    }

    // 自己的分支也不在了：提交只掛在 HEAD 上、或連主分支在哪都查不到，一樣留著。
    for case in ["head-only", "no-main"] {
        let s = site(&format!("tidy-lost-branch-{case}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let c = s.control(1);
        if case == "no-main" {
            sh_git(&c, &["checkout", "-q", "--detach", "origin/main"]);
            sh_git(&c, &["update-ref", "-d", "refs/remotes/origin/main"]);
        } else {
            sh_git(&c, &["checkout", "-q", "--detach"]);
        }
        for r in [
            &format!("refs/heads/{BRANCH}"),
            "refs/foreman/base",
            REF_BRANCH_DONE,
        ] {
            sh_git(&c, &["update-ref", "-d", r]);
        }
        let got = run(&s, 10, None);
        assert_eq!(got.state, "stuck", "{case}：{got:?}");
        assert!(s.ai(1).exists() && c.exists(), "{case}");
    }

    // 分支不在、HEAD 也停在主分支，只剩開分支那格做完的記號：一樣留著。
    let s = site("tidy-lost-only-mark");
    s.coded(1, "pub fn a() { 1; }\n");
    let c = s.control(1);
    sh_git(&c, &["checkout", "-q", "--detach", "origin/main"]);
    for r in [&format!("refs/heads/{BRANCH}"), "refs/foreman/base"] {
        sh_git(&c, &["update-ref", "-d", r]);
    }
    let got = run(&s, 10, None);
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(s.ai(1).exists() && c.exists());

    // 開過分支、還沒有提交，只有 AI 那份有沒取回的改動，兩個記號都不見：一樣留著。
    let s = site("tidy-lost-base-fresh");
    s.opened(1);
    ai_writes(&s, "late.txt", "還沒取回的\n");
    sh_git(&s.control(1), &["update-ref", "-d", REF_BRANCH_DONE]);
    sh_git(&s.control(1), &["update-ref", "-d", "refs/foreman/base"]);
    let got = run(&s, 10, None);
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(s.ai(1).join("late.txt").exists());
}

/// 紀錄的那張關掉了、同一條分支另開的一張才合併：算合併過，分支不推回去。
#[test]
fn a_branch_merged_through_a_later_pr_is_not_pushed_back() {
    let s = site("tidy-reopened");
    let h = s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    s.hub_set(|st| {
        let mut p = st.prs[0].clone();
        p.number = 2;
        p.state = "MERGED".to_string();
        p.merged_head = Some(h.clone());
        st.prs[0].state = "CLOSED".to_string();
        st.prs.push(p);
    });
    sh_git(
        &s.remote,
        &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
    );
    // 找那張的時候斷線：不當成沒有那張、把分支推回去，等一下再試。
    s.hub_set(|st| st.faults.list_down = 1);
    let got = run(&s, 9, Some(&pr));
    assert_eq!(got.state, "retry", "{got:?}");
    assert_eq!(s.remote_branch(BRANCH), None, "{got:?}");
    let got = run(&s, 10, Some(&pr));
    assert_eq!(
        (got.state.as_str(), got.pr.as_deref()),
        ("done", Some("merged")),
        "{got:?}"
    );
    assert_eq!(s.remote_branch(BRANCH), None, "{got:?}");
    assert!(gone(&s));
}

/// 你的 repo 正切在別條還沒合併的分支上（複製時會跟來）、計畫階段就放棄：沒有東西要留，照舊刪，不能卡住。
/// 別件工作的分支也不算這件的。
#[test]
fn your_own_unmerged_branch_does_not_block_a_job_dropped_while_planning() {
    for b in ["my-feature", "foreman/1217-12"] {
        let s = site(&format!("tidy-plan-on-{}", b.replace('/', "-")));
        sh_git(&s.user, &["checkout", "-q", "-b", b]);
        sh_git(
            &s.user,
            &["commit", "-q", "--allow-empty", "-m", "你自己的"],
        );
        assert_passed(s.act(1, 1, "open-workspace"));
        let got = run(&s, 10, None);
        assert_eq!(got.state, "done", "{b}：{got:?}");
        assert!(gone(&s), "{b}");
    }
}

/// 遠端上看得到的每一條分支與它在哪一版（比「遠端沒有新東西」）。
fn remote_refs(s: &Site) -> String {
    sh_git(&s.remote, &["for-each-ref"])
}

/// 遠端那條工作分支的歷史裡有沒有這一顆。
fn landed(s: &Site, commit: &str) -> bool {
    s.remote_branch(BRANCH)
        .is_some_and(|t| sh_git(&s.remote, &["rev-list", &t]).contains(commit))
}

/// 在控制程式那份下幾個 git 指令（學專案的測試動它）。
fn meddle(s: &Site, commands: &[&[&str]]) {
    for c in commands {
        sh_git(&s.control(1), c);
    }
}

const WORK: &str = "refs/heads/foreman/1217-1";
const MAIN: &str = "refs/remotes/origin/main";

type Meddle = fn(&Site, &str);

/// 專案的測試動過控制程式那份，但看得出這件的提交在哪：接回自己的分支、推上去，資料夾才刪。
#[test]
fn work_moved_out_of_sight_is_pushed_before_the_folders_go() {
    let cases: [(&str, Meddle); 19] = [
        ("切到主分支", |s, _| {
            meddle(s, &[&["checkout", "-q", "main"]])
        }),
        ("重開主分支", |s, _| {
            meddle(s, &[&["checkout", "-q", "-B", "main", "origin/main"]]);
        }),
        ("不在任何分支", |s, _| {
            meddle(s, &[&["checkout", "-q", "--detach", "origin/main"]]);
        }),
        ("退回主分支", |s, _| {
            meddle(s, &[&["reset", "-q", "--hard", "origin/main"]]);
        }),
        ("起點移到最新", |s, _| {
            meddle(s, &[&["update-ref", REF_BASE, "HEAD"]])
        }),
        ("切到別件的分支", |s, _| {
            meddle(
                s,
                &[&["checkout", "-q", "-b", "foreman/1217-9", "origin/main"]],
            );
        }),
        ("重跑檢查被砍", |s, _| {
            rerun_mark::write(&s.control(1), Some("main")).unwrap();
            meddle(
                s,
                &[
                    &["checkout", "-q", "main"],
                    &["commit", "-q", "--allow-empty", "-m", "測試多存的"],
                ],
            );
        }),
        ("檢查被砍，記號與分支全刪又切走", |s, _| {
            rerun_mark::write(&s.control(1), Some("main")).unwrap();
            let c = s.control(1);
            sh_git(&c, &["checkout", "-q", "--detach", MAIN]);
            let marks = ["for-each-ref", "--format=%(refname)", "refs/foreman/", WORK];
            for name in sh_git(&c, &marks).lines() {
                sh_git(&c, &["update-ref", "-d", name]);
            }
        }),
        ("分支落後取回的", |s, _| {
            meddle(s, &[&["reset", "-q", "--soft", "HEAD~1"]]);
        }),
        ("起點刪掉", |s, _| {
            meddle(s, &[&["update-ref", "-d", REF_BASE]])
        }),
        ("起點刪掉又切走", |s, _| {
            meddle(
                s,
                &[
                    &["update-ref", "-d", REF_BASE],
                    &["checkout", "-q", "--detach"],
                ],
            );
        }),
        ("開好了沒刪掉又切走", |s, _| {
            meddle(
                s,
                &[
                    &["update-ref", "-d", REF_BRANCH_DONE],
                    &["checkout", "-q", "main"],
                ],
            );
        }),
        ("取回的記號不見", |s, _| {
            meddle(s, &[&["update-ref", "-d", REF_AI_HEAD]]);
        }),
        ("主分支往前走過才退回", |s, _| {
            s.on_main("more", &[("more.txt", Some(b"x\n"))]);
            meddle(
                s,
                &[
                    &["fetch", "-q", "origin"],
                    &["reset", "-q", "--hard", "origin/main"],
                ],
            );
        }),
        ("遠端刪掉又切到主分支", |s, _| {
            meddle(
                s,
                &[&["remote", "remove", "origin"], &["checkout", "-q", "main"]],
            );
        }),
        ("切到還沒有提交的新分支", |s, _| {
            meddle(s, &[&["checkout", "-q", "--orphan", "x"]]);
        }),
        ("遠端網址換成別的", |s, _| {
            let other = s.dir.join("elsewhere.git");
            let other = other.to_str().unwrap();
            sh_git(&s.dir, &["clone", "-q", "--bare", "remote.git", other]);
            meddle(
                s,
                &[
                    &["remote", "set-url", "origin", other],
                    &["remote", "set-url", "--push", "origin", other],
                ],
            );
        }),
        ("本機的主分支記號移到最新", |s, _| {
            meddle(s, &[&["update-ref", MAIN, "HEAD"]]);
        }),
        (
            "主分支最新的提交被寫成接在這件後面",
            |s, work| {
                let main = sh_git(&s.control(1), &["rev-parse", MAIN]);
                let info = s.control(1).join(".git/info");
                std::fs::create_dir_all(&info).unwrap();
                std::fs::write(info.join("grafts"), format!("{} {work}\n", main.trim())).unwrap();
            },
        ),
    ];
    for (n, (case, change)) in cases.into_iter().enumerate() {
        let s = site(&format!("drop-moved-{n}"));
        let work = s.coded(1, "pub fn a() { 1; }\n");
        // 一列帶開著的 PR、還有沒推的：切走也認得出自己的 PR。
        let (pr, work) = if ["退回主分支", "切到別件的分支"].contains(&case) {
            let pr = opened_pr(&s);
            ai_writes(&s, "late.txt", "取回了還沒推的\n");
            assert_passed(s.act(1, 6, "collect-changes"));
            (Some(pr), head(&s))
        } else {
            (None, work)
        };
        change(&s, &work);
        let got = run(&s, 10, pr.as_ref());
        assert_eq!(got.state, "done", "{case}：{got:?}");
        assert!(landed(&s, &work), "{case}：提交不在遠端：{got:?}");
        assert_eq!(s.remote_branch("foreman/1217-9"), None, "{case}");
        assert!(gone(&s), "{case}");
        if let Some(pr) = pr {
            assert_eq!(state_of(&s, pr.number), "CLOSED", "{case}：{got:?}");
        } else {
            assert!(
                got.detail.starts_with("還沒推的 1 個提交推到分支"),
                "{case}：{got:?}"
            );
        }
    }
}

/// 跑測試前留的紀錄讀不懂：不推、不刪、紀錄留著，資料檔記著的 PR 照樣先關掉；沒記著的寫出可能還開著。
#[test]
fn an_unreadable_note_closes_the_pr_then_stops() {
    for known in [true, false] {
        let s = site(&format!("drop-note-{known}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let pr = known.then(|| opened_pr(&s));
        let was = remote_refs(&s);
        let note = rerun_mark::note_of(&s.control(1));
        std::fs::write(&note, "亂字").unwrap();
        let got = run(&s, 10, pr.as_ref());
        assert_eq!(got.state, "stuck", "{got:?}");
        assert!(got.detail.contains("讀不懂"), "{got:?}");
        assert!(got.detail.contains("不推，資料夾先不刪"), "{got:?}");
        assert_eq!(got.detail.contains("可能還開著"), !known, "{got:?}");
        if let Some(pr) = pr {
            assert_eq!(state_of(&s, pr.number), "CLOSED", "{got:?}");
        }
        assert_eq!(remote_refs(&s), was, "{got:?}");
        assert!(s.ai(1).exists() && s.control(1).exists() && note.exists());
    }
}

/// 檢查被砍之後有人在控制程式那份存了提交、接著按放棄：那個提交沒有推去哪裡，資料夾留著、寫出存在哪條分支。
#[test]
fn a_commit_made_after_a_kill_is_not_deleted_when_dropped() {
    let s = site("drop-kept");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    let c = s.control(1);
    rerun_mark::write(&c, Some("main")).unwrap();
    meddle(
        &s,
        &[&["commit", "-q", "--allow-empty", "-m", "我自己修的"]],
    );
    let mine = head(&s);
    let got = run(&s, 10, Some(&pr));
    assert_eq!(state_of(&s, pr.number), "CLOSED", "{got:?}");
    assert_eq!(got.state, "stuck", "{got:?}");
    let name = format!("kept-{}", &mine[..7]);
    assert!(got.detail.contains(&name), "{got:?}");
    // 停下的原因是這個，不是看不出來；工作放棄了，不說還會往下做。
    for no in ["看不出有沒有還沒推的", "接著往下做"] {
        assert!(!got.detail.contains(no), "{got:?}");
    }
    assert_eq!(sh_git(&c, &["rev-parse", &name]).trim(), mine);
}

/// 紀錄讀得懂、還原到一半 git 自己做不下去（測試把它的檔弄壞）：一樣先關 PR 再停，寫得出怎麼留、怎麼刪。
#[test]
fn a_copy_git_cannot_work_in_still_closes_the_pr() {
    for file in ["HEAD", "index"] {
        let s = site(&format!("drop-half-{file}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let pr = opened_pr(&s);
        rerun_mark::write(&s.control(1), Some("main")).unwrap();
        std::fs::write(s.control(1).join(".git").join(file), "亂字\n").unwrap();
        let got = run(&s, 10, Some(&pr));
        assert_eq!(state_of(&s, pr.number), "CLOSED", "{file}：{got:?}");
        assert_eq!(got.state, "stuck", "{file}：{got:?}");
        assert!(got.detail.contains("不推，資料夾先不刪"), "{file}：{got:?}");
        assert!(got.detail.contains("\n要留："), "{file}：{got:?}");
        assert!(got.detail.contains("rm -rf"), "{file}：{got:?}");
        assert!(s.ai(1).exists() && s.control(1).exists());
    }
}

/// 分支與「上次取回」的記號一起退回去：那顆提交找不到了，內容還在 AI 那份，存成新的提交推上去。
#[test]
fn work_whose_commit_was_dropped_is_saved_again_from_the_ai_copy() {
    for back in ["origin/main", "HEAD~1"] {
        let s = site(&format!("drop-both-back-{}", back.len()));
        s.coded(1, "pub fn a() { 1; }\n");
        ai_writes(&s, "late.txt", "第二次取回的\n");
        assert_passed(s.act(1, 6, "collect-changes"));
        meddle(
            &s,
            &[
                &["reset", "-q", "--hard", back],
                &["update-ref", REF_AI_HEAD, "HEAD"],
            ],
        );
        let got = run(&s, 10, None);
        assert_eq!(got.state, "done", "{back}：{got:?}");
        let tip = s.remote_branch(BRANCH).expect("該推上去");
        assert!(file_on(&s, &tip, "late.txt").is_some(), "{back}：{got:?}");
        assert_eq!(
            file_on(&s, &tip, "src/lib.rs").as_deref(),
            Some("pub fn a() { 1; }\n"),
            "{back}"
        );
        assert!(gone(&s));
    }
}

/// 上次取回的那顆不在分支裡、東西卻沒有少：照樣收完，不用停下。
#[test]
fn a_missing_commit_with_nothing_lost_does_not_stop() {
    // 內容一樣、只是重寫過（推之前壓成一顆，做到一半被砍）。
    let s = site("drop-same-content");
    s.coded(1, "pub fn a() { 1; }\n");
    meddle(&s, &[&["commit", "-q", "--amend", "-m", "換個說明"]]);
    let now = head(&s);
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(s.remote_branch(BRANCH), Some(now));

    // 已經合進主分支，那份卻停在主分支合併之前的一版：不推回去。
    let s = site("drop-merged-behind");
    let work = s.coded(1, "pub fn a() { 1; }\n");
    s.push(1);
    s.on_main("before", &[("before.txt", Some(b"x\n"))]);
    meddle(
        &s,
        &[&["fetch", "-q", "origin"], &["reset", "-q", "--hard", MAIN]],
    );
    let other = s.other_clone("main", "merger");
    sh_git(&other, &["merge", "-q", "--no-ff", "-m", "合併", &work]);
    sh_git(&other, &["push", "-q", "origin", "main"]);
    sh_git(&s.remote, &["update-ref", "-d", WORK]);
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(s.remote_branch(BRANCH), None, "合併過的不推回去");
    assert!(gone(&s));
}

/// 資料檔沒記到的 PR、分支又被退回主分支：靠上次取回的那顆認得出是自己的，照關。
#[test]
fn an_unrecorded_pr_is_closed_even_after_the_branch_was_reset() {
    let s = site("drop-unseen-reset");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    meddle(&s, &[&["reset", "-q", "--hard", "origin/main"]]);
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(state_of(&s, pr.number), "CLOSED", "{got:?}");
}

/// 看不出有沒有還沒推的：資料夾留著、遠端一點都不動，寫得出原因，不叫人按已經沒有的按鈕。
#[test]
fn work_that_cannot_be_told_apart_is_left_alone() {
    const NOT_OURS: &str = "沒有切在這件工作自己的分支";
    const LOST: &str = "找不到上次從 AI 那份取回的那一版";
    const NO_MARK: &str = "記號不見了";
    let cases: [(&str, bool, Meddle, &str); 17] = [
        (
            "分支改名",
            true,
            |s, _| meddle(s, &[&["branch", "-m", "x"]]),
            NOT_OURS,
        ),
        (
            "切走又多存提交",
            true,
            |s, _| {
                meddle(
                    s,
                    &[
                        &["checkout", "-q", "main"],
                        &["commit", "-q", "--allow-empty", "-m", "測試多存的"],
                    ],
                );
            },
            NOT_OURS,
        ),
        (
            "改寫提交",
            true,
            |s, _| {
                std::fs::write(s.control(1).join("src/lib.rs"), "pub fn b() {}\n").unwrap();
                meddle(s, &[&["commit", "-q", "-a", "--amend", "-m", "改寫"]]);
            },
            LOST,
        ),
        (
            "取回的記號不見又退回主分支",
            true,
            |s, _| {
                meddle(
                    s,
                    &[
                        &["update-ref", "-d", REF_AI_HEAD],
                        &["reset", "-q", "--hard", "origin/main"],
                    ],
                );
            },
            LOST,
        ),
        (
            "三個記號寫成亂字",
            true,
            |s, _| {
                meddle(s, &[&["checkout", "-q", "--detach", "origin/main"]]);
                for r in [REF_BASE, REF_BRANCH_DONE, WORK] {
                    std::fs::write(s.control(1).join(".git").join(r), "亂字\n").unwrap();
                }
            },
            NO_MARK,
        ),
        (
            "亂字而且取回的記號不見",
            true,
            |s, _| {
                meddle(
                    s,
                    &[
                        &["checkout", "-q", "--detach", "origin/main"],
                        &["update-ref", "-d", REF_AI_HEAD],
                    ],
                );
                for r in [REF_BASE, REF_BRANCH_DONE, WORK] {
                    std::fs::write(s.control(1).join(".git").join(r), "亂字\n").unwrap();
                }
            },
            NO_MARK,
        ),
        (
            "三個記號刪掉",
            true,
            |s, _| {
                meddle(
                    s,
                    &[
                        &["checkout", "-q", "--detach", "origin/main"],
                        &["update-ref", "-d", REF_BASE],
                        &["update-ref", "-d", REF_BRANCH_DONE],
                        &["update-ref", "-d", WORK],
                    ],
                );
            },
            NO_MARK,
        ),
        (
            "三個記號一起移到最新",
            true,
            |s, _| {
                for r in [REF_BASE, REF_BRANCH_DONE, MAIN] {
                    meddle(s, &[&["update-ref", r, "HEAD"]]);
                }
            },
            "主分支上卻沒有它",
        ),
        (
            "主分支歷史換掉",
            true,
            |s, _| {
                let t = sh_git(&s.user, &["commit-tree", "main^{tree}", "-m", "新的開頭"]);
                let to = format!("{}:refs/heads/main", t.trim());
                sh_git(&s.user, &["push", "-q", "-f", "origin", &to]);
            },
            "沒有共同的起點",
        ),
        (
            "工作分支刪掉",
            true,
            |s, _| meddle(s, &[&["update-ref", "-d", WORK]]),
            "讀不出現在在哪一版",
        ),
        (
            "HEAD 不見",
            true,
            |s, _| std::fs::remove_file(s.control(1).join(".git/HEAD")).unwrap(),
            "讀不出現在在哪一版",
        ),
        (
            "主分支的記號放在捷徑裡",
            true,
            |s, _| s.link_mains(1),
            "被換成捷徑",
        ),
        (
            "開好了沒不見、AI 有沒取回的",
            false,
            |s, _| {
                meddle(s, &[&["update-ref", "-d", REF_BRANCH_DONE]]);
                ai_writes(s, "late.txt", "真的改動\n");
            },
            "開分支那一步沒做完",
        ),
        (
            "什麼都不見，只剩一個壞掉的起點",
            true,
            |s, _| only_broken(s, REF_BASE),
            NO_MARK,
        ),
        (
            "什麼都不見，只剩一個壞掉的開好了沒",
            true,
            |s, _| only_broken(s, REF_BRANCH_DONE),
            NO_MARK,
        ),
        (
            "這件有兩條分支，切在別件的",
            true,
            |s, _| {
                let twin = format!("{BRANCH}-2");
                meddle(
                    s,
                    &[
                        &["branch", &twin],
                        &["checkout", "-q", "-b", "foreman/1217-9"],
                    ],
                );
            },
            NOT_OURS,
        ),
        (
            "這件有兩條分支，切在主分支",
            true,
            |s, _| {
                let twin = format!("{BRANCH}-2");
                meddle(s, &[&["branch", &twin], &["checkout", "-q", "main"]]);
            },
            NOT_OURS,
        ),
    ];
    for (n, (case, wrote, change, why)) in cases.into_iter().enumerate() {
        left_alone(&format!("drop-unsure-{n}"), case, wrote, change, why);
    }
}

/// 這件的分支與全部記號都刪掉、切到主分支那一版，只留 `mark` 這個檔、內容是亂字。
fn only_broken(s: &Site, mark: &str) {
    let c = s.control(1);
    sh_git(&c, &["checkout", "-q", "--detach", MAIN]);
    let names = ["for-each-ref", "--format=%(refname)", "refs/foreman/", WORK];
    for name in sh_git(&c, &names).lines() {
        sh_git(&c, &["update-ref", "-d", name]);
    }
    break_ref(s, mark, "亂字\n");
}

/// 某個記號的檔直接寫成這個內容。
fn break_ref(s: &Site, name: &str, text: &str) {
    let at = s.control(1).join(".git").join(name);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

/// 動過之後放棄：停下、資料夾在、遠端一點都沒動，原因裡有 `why`、沒有按鈕名。
fn left_alone(name: &str, case: &str, wrote: bool, change: Meddle, why: &str) {
    let s = site(name);
    let work = if wrote {
        s.coded(1, "pub fn a() { 1; }\n")
    } else {
        s.opened(1);
        head(&s)
    };
    change(&s, &work);
    let before = remote_refs(&s);
    let got = run(&s, 10, None);
    assert_eq!(got.state, "stuck", "{case}：{got:?}");
    assert!(got.detail.contains(why), "{case}：{got:?}");
    assert!(got.detail.contains("確定不要了就自己刪：rm -rf"), "{case}");
    assert!(got.detail.contains("\n要留："), "{case}：{got:?}");
    assert!(got.detail.contains("j1.checking'*"), "{case}：{got:?}");
    assert!(!got.detail.contains('〔'), "{case}：{got:?}");
    assert!(s.ai(1).exists() && s.control(1).exists(), "{case}");
    assert_eq!(remote_refs(&s), before, "{case}：遠端動了");
}

/// 控制程式那份讀不出現在在哪一版：停下。資料檔記得號碼的 PR 照樣關掉；沒記到的認不出來，留著、請使用者自己看。
#[test]
fn a_copy_without_a_head_still_closes_its_pr() {
    for known in [true, false] {
        let s = site(&format!("drop-no-head-{known}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let pr = opened_pr(&s);
        meddle(&s, &[&["update-ref", "-d", WORK]]);
        let got = run(&s, 10, known.then_some(&pr));
        assert_eq!(got.state, "stuck", "{got:?}");
        assert!(got.detail.contains("讀不出現在在哪一版"), "{got:?}");
        let want = if known { "CLOSED" } else { "OPEN" };
        assert_eq!(state_of(&s, pr.number), want, "{got:?}");
        assert!(s.ai(1).exists() && s.control(1).exists());
    }
}

/// 遠端上沒有登記的主分支（改過名）：連得上、再試也一樣，停下。抓不到要等三輪（約 25 秒），所以每種各一支、一起跑。
fn main_renamed(wrote: bool) {
    let rename: Meddle = |s, _| {
        sh_git(&s.remote, &["branch", "-m", "main", "trunk"]);
    };
    let name = format!("drop-main-renamed-{wrote}");
    left_alone(&name, &name, wrote, rename, "沒有登記的主分支 main");
}

#[test]
fn a_renamed_main_stops_a_job_that_wrote_something() {
    main_renamed(true);
}

#[test]
fn a_renamed_main_stops_a_job_that_wrote_nothing() {
    main_renamed(false);
}

/// 這件一個字都沒寫：別人同名分支開著的 PR 不動；主分支後來拿掉的提交不推回 GitHub。
#[test]
fn a_job_that_wrote_nothing_touches_nothing_on_github() {
    let s = site("drop-empty-other");
    s.opened(1);
    sh_git(&s.remote, &["branch", BRANCH, "main"]);
    s.push_other(BRANCH, "theirs.txt");
    s.hub_pr(5, BRANCH, None);
    let before = remote_refs(&s);
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(got.detail, "兩份資料夾已刪");
    assert_eq!(state_of(&s, 5), "OPEN", "別人的 PR 不關");
    assert_eq!(remote_refs(&s), before);
}

/// 開分支之後，主分支拿掉了它最新那顆，這件一個字都沒寫：拿掉的不推回 GitHub，別人從那顆長出來的同名分支與 PR 也不動。
/// 起點在中間被別格重記過（跑檢查會重抓主分支）、開分支只做到一半，都一樣。
#[test]
fn a_commit_taken_off_main_is_never_put_back() {
    let taken = |name: &str, open: &dyn Fn(&Site)| {
        let s = site(name);
        let old = sh_git(&s.user, &["rev-parse", "main"]).trim().to_string();
        s.on_main("leak", &[("leak.txt", Some(b"x\n"))]);
        open(&s);
        (s, old)
    };
    let left = |s: &Site, case: &str| {
        let before = remote_refs(s);
        let got = run(s, 10, None);
        assert_eq!(got.state, "stuck", "{case}：{got:?}");
        assert_eq!(remote_refs(s), before, "{case}：遠端動了");
        assert!(s.control(1).exists(), "{case}");
        got.detail
    };
    let (s, old) = taken("drop-taken", &|s| s.opened(1));
    s.reset_remote("main", &old);
    assert!(left(&s, "剛開好").contains("主分支上卻沒有它"));

    // 跑檢查時起點照新的主分支重記了。
    let (s, old) = taken("drop-taken-settled", &|s| s.opened(1));
    s.reset_remote("main", &old);
    meddle(&s, &[&["update-ref", REF_BASE, &old]]);
    assert!(left(&s, "起點重記過").contains("主分支上卻沒有它"));

    for at in ["branch:base", "renew:placed", "renew:refs"] {
        let name = format!("drop-taken-{}", at.replace(':', "-"));
        let (s, old) = taken(&name, &|s| {
            assert_passed(s.act(1, 1, "open-workspace"));
            ai_writes(s, "plan-draft.md", "計畫草稿\n");
            cut_open_branch(s, at);
        });
        s.reset_remote("main", &old);
        left(&s, at);
    }

    let (s, old) = taken("drop-taken-other", &|s| s.opened(1));
    sh_git(&s.remote, &["branch", BRANCH, "main"]);
    s.push_other(BRANCH, "theirs.txt");
    s.hub_pr(5, BRANCH, None);
    s.reset_remote("main", &old);
    left(&s, "別人的 PR");
    assert_eq!(state_of(&s, 5), "OPEN", "別人的 PR 不關");
}

/// 開分支那格砍在 `at`。
fn cut_open_branch(s: &Site, at: &str) {
    let o = s.order(1, 2, "open-branch");
    let cut = workspace_common::act_with(&o, &mut |m| {
        if m == at { Err("砍".into()) } else { Ok(()) }
    });
    assert!(cut.is_err(), "沒砍在 {at}");
}

/// 測試切到別件工作已經推上去的那條分支：那件開著的 PR 不能當成這件的關掉，這件自己的照關。
#[test]
fn another_jobs_open_pr_is_not_closed_when_the_copy_sits_on_its_branch() {
    let s = site("drop-on-another-job");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    sh_git(&s.remote, &["branch", "foreman/1217-9", "main"]);
    s.push_other("foreman/1217-9", "nine.txt");
    s.hub_pr(9, "foreman/1217-9", None);
    meddle(
        &s,
        &[
            &["fetch", "-q", "origin", "foreman/1217-9"],
            &["checkout", "-q", "-b", "foreman/1217-9", "FETCH_HEAD"],
        ],
    );
    let got = run(&s, 10, Some(&pr));
    assert_eq!(got.state, "stuck", "{got:?}");
    assert_eq!(state_of(&s, 9), "OPEN", "{got:?}");
    assert!(!got.detail.contains("#9"), "別件的不用提：{got:?}");
    assert_eq!(state_of(&s, pr.number), "CLOSED", "{got:?}");
    assert!(s.control(1).exists());
}

/// 控制程式那份整個不見：AI 那份（或改名留著的舊份）還在就比不出改了什麼，留著。兩份都不在、或 AI 那份從來不是複製來的，照舊收完。
#[test]
fn without_the_control_copy_the_ai_copy_is_never_deleted() {
    for (case, state) in [
        ("改過", "stuck"),
        ("只剩舊份", "stuck"),
        ("都不在", "done"),
        ("沒有複製過", "done"),
    ] {
        let s = site(&format!("drop-no-control-{}", case.len()));
        if case == "沒有複製過" {
            std::fs::create_dir_all(s.ai(1)).unwrap();
            ai_writes(&s, "note.md", "討論用的\n");
        } else {
            s.opened(1);
            ai_writes(&s, "late.txt", "還沒取回的\n");
            if case == "只剩舊份" {
                keep_old(&s);
            }
            std::fs::remove_dir_all(s.control(1)).unwrap();
            if case != "改過" {
                std::fs::remove_dir_all(s.ai(1)).unwrap();
            }
        }
        let got = run(&s, 10, None);
        assert_eq!(got.state, state, "{case}：{got:?}");
        assert_eq!(gone(&s), state == "done", "{case}：{got:?}");
        if state == "stuck" {
            let c = s.control(1).display().to_string();
            assert!(
                got.detail.contains(&format!("控制程式那份（{c}）不見了")),
                "{got:?}"
            );
        }
    }
}

/// 開分支做到一半就放棄：計畫草稿不上 GitHub（repo 可能是公開的）。AI 那份還是舊的就留著，已經換新、沒有多的就刪。
#[test]
fn a_plan_draft_is_never_pushed_when_dropped_while_opening_the_branch() {
    for (at, state) in [
        ("branch:base", "stuck"),
        ("renew:placed", "done"),
        ("renew:refs", "done"),
    ] {
        let s = site(&format!("drop-half-{}", at.replace(':', "-")));
        assert_passed(s.act(1, 1, "open-workspace"));
        ai_writes(&s, "plan-draft.md", "計畫草稿\n");
        cut_open_branch(&s, at);
        let before = remote_refs(&s);
        let got = run(&s, 10, None);
        assert_eq!(got.state, state, "{at}：{got:?}");
        assert_eq!(remote_refs(&s), before, "{at}：草稿上了遠端");
        assert_eq!(s.ai(1).exists(), state == "stuck", "{at}");
        if state == "stuck" {
            assert!(got.detail.contains("開分支那一步沒做完"), "{got:?}");
            assert!(s.ai(1).join("plan-draft.md").exists());
        }
    }

    // 又退回開資料夾那格：草稿那份改名成舊份，一樣不推。
    let s = site("drop-half-kept");
    assert_passed(s.act(1, 1, "open-workspace"));
    ai_writes(&s, "plan-draft.md", "計畫草稿\n");
    cut_open_branch(&s, "branch:base");
    assert_passed(s.act(1, 3, "open-workspace"));
    assert_eq!(kept_names(&s).len(), 1);
    let before = remote_refs(&s);
    let got = run(&s, 10, None);
    assert_eq!(got.state, "stuck", "{got:?}");
    assert_eq!(remote_refs(&s), before, "草稿上了遠端");
    assert_eq!(kept_names(&s).len(), 1);
}

/// 派工單改成沒有遠端的專案。
fn local(mut o: ProgramOrder) -> ProgramOrder {
    let ws = o.workspace.as_mut().unwrap();
    ws.project.remote = None;
    ws.github = None;
    o
}

/// 沒有遠端的專案，你的 repo 還在、只是主分支改了名：照實說，不叫人把 repo 搬回來。
#[test]
fn a_local_repo_whose_main_was_renamed_says_so() {
    let s = site("drop-local-renamed");
    for (n, a) in [(1, "open-workspace"), (2, "open-branch")] {
        let o = local(s.order(1, n, a));
        assert_passed(workspace_common::act_with(&o, &mut |_| Ok(())).unwrap());
    }
    sh_git(&s.user, &["branch", "-m", "main", "trunk"]);
    let got = said(tidy::run(&local(order(&s, 10, None)), &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(got.detail.contains("沒有登記的主分支 main"), "{got:?}");
    assert!(!got.detail.contains("搬回來"), "{got:?}");
}

/// 沒有遠端的專案讀不到你的 repo：再試一樣，停下、附搬回來之後抓的指令。每種各一支的理由同 `main_renamed`。
fn repo_moved_away(wrote: bool) {
    let s = site(&format!("drop-repo-moved-{wrote}"));
    for (n, a) in [(1, "open-workspace"), (2, "open-branch")] {
        let o = local(s.order(1, n, a));
        assert_passed(workspace_common::act_with(&o, &mut |_| Ok(())).unwrap());
    }
    if wrote {
        ai_writes(&s, "a.txt", "寫了\n");
    }
    std::fs::rename(&s.user, s.dir.join("moved")).unwrap();
    let got = said(tidy::run(&local(order(&s, 10, None)), &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "stuck", "{got:?}");
    for want in [
        format!("讀不到你電腦上的 repo（{}）", s.user.display()),
        format!("fetch '{}' {BRANCH}:{BRANCH}", s.control(1).display()),
        format!("AI 的資料夾 '{}'", s.ai(1).display()),
    ] {
        assert!(got.detail.contains(&want), "少了「{want}」：{got:?}");
    }
    assert!(
        !got.detail.contains("Please make sure"),
        "git 的長篇英文：{got:?}"
    );
    assert!(s.ai(1).exists() && s.control(1).exists());
}

#[test]
fn a_repo_that_moved_away_stops_a_job_that_wrote_something() {
    repo_moved_away(true);
}

#[test]
fn a_repo_that_moved_away_stops_a_job_that_wrote_nothing() {
    repo_moved_away(false);
}

/// 有遠端、只是連不上：照舊再試，接回來就收得完。
#[test]
fn an_unreachable_remote_is_tried_again() {
    let s = site("drop-remote-away");
    s.opened(1);
    let away = s.dir.join("away.git");
    std::fs::rename(&s.remote, &away).unwrap();
    let got = run(&s, 10, None);
    assert_eq!(got.state, "retry", "{got:?}");
    assert!(s.control(1).exists());
    std::fs::rename(&away, &s.remote).unwrap();
    assert_eq!(run(&s, 11, None).state, "done");
}

/// GitHub 回了一個沒看過的 PR 狀態：不當成已合併，什麼都不刪，等一下再試。
#[test]
fn a_pr_state_nobody_knows_is_not_taken_as_merged() {
    let s = site("drop-unknown-state");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    s.hub_set(|st| st.prs[0].state = "QUEUED".to_string());
    let got = run(&s, 10, Some(&pr));
    assert_eq!((got.state.as_str(), got.pr), ("retry", None));
    assert!(got.detail.contains("狀態看不懂"), "{}", got.detail);
    assert!(s.ai(1).exists() && s.control(1).exists());
}

/// 停下時寫的「改動可能在哪」只列還在的，改名留著的舊份也列：下一行的刪除指令會連它們一起刪。
#[test]
fn a_stop_says_every_place_that_may_hold_changes() {
    for (ai, control) in [(true, true), (false, true), (false, false)] {
        let s = site(&format!("drop-places-{ai}-{control}"));
        s.coded(1, "pub fn a() { 1; }\n");
        ai_writes(&s, "late.txt", "舊份裡沒取回的\n");
        keep_old(&s);
        meddle(&s, &[&["branch", "-m", "x"]]);
        for (there, dir) in [(ai, s.ai(1)), (control, s.control(1))] {
            if !there {
                std::fs::remove_dir_all(dir).unwrap();
            }
        }
        let got = run(&s, 10, None);
        assert_eq!(got.state, "stuck", "{got:?}");
        let kept = s.places.work.join(&kept_names(&s)[0]);
        let say = |mark: &str| {
            let line = got.detail.lines().find(|l| l.starts_with(mark));
            line.unwrap_or_else(|| panic!("少了「{mark}」：{got:?}"))
                .to_string()
        };
        assert!(say("改名留著的舊份").contains(&format!("'{}'", kept.display())));
        if control {
            let line = say("要留：");
            assert!(line.contains(&format!("'{}'", s.control(1).display())));
            let named = line.contains(&format!("'{}'", s.ai(1).display()));
            assert_eq!(named, ai, "{line}");
        }
    }
}

/// 讀不出現在在哪一版、資料檔又沒記到 PR：關不了，至少說出來。
#[test]
fn a_pr_that_could_not_be_looked_up_is_mentioned() {
    let s = site("drop-no-head-said");
    s.coded(1, "pub fn a() { 1; }\n");
    opened_pr(&s);
    meddle(&s, &[&["update-ref", "-d", WORK]]);
    let got = run(&s, 10, None);
    assert!(got.detail.contains("自己到 GitHub 看一下"), "{got:?}");
}

/// 這件的 PR 在放棄時是什麼情況。
#[derive(Clone, Copy, PartialEq, Debug)]
enum Pushed {
    Never,
    /// 推過、開了 PR，資料檔記著號碼。
    Known,
    /// 推過、開了 PR，資料檔沒記到。
    Unseen,
    /// 同上，別人又在 PR 上多推過一個。
    UnseenAhead,
}

/// 控制程式那份有一個記號壞掉，抓什麼都會失敗：停下、說是哪一個，不說成連不上、一直再試。不推不刪，附的指令貼了真的留得住；
/// 記著號碼的 PR 照樣先關掉，沒記到的說可能還開著；AI 那份沒取回的也要提。
/// 照記號分成四支，同時跑比較快。
fn a_broken_mark_stops_and_says_which_one(mark: &str) {
    const MISSING: &str = "0123456789012345678901234567890123456789\n";
    let ways = [
        Pushed::Never,
        Pushed::Known,
        Pushed::Unseen,
        Pushed::UnseenAhead,
    ];
    let short = mark.rsplit('/').next().unwrap();
    for text in ["亂字\n", MISSING] {
        for way in ways {
            let case = format!("{mark}、{}、{way:?}", text.trim());
            let s = site(&format!("drop-mark-{short}-{}-{way:?}", text.len()));
            s.coded(1, "pub fn a() { 1; }\n");
            let pr = (way != Pushed::Never).then(|| opened_pr(&s));
            if way == Pushed::UnseenAhead {
                s.push_other(BRANCH, "other.txt");
            }
            ai_writes(&s, "late.txt", "還沒取回的\n");
            let (work, was) = (head(&s), remote_refs(&s));
            break_ref(&s, mark, text);
            let got = run(&s, 10, pr.as_ref().filter(|_| way == Pushed::Known));
            assert_eq!(got.state, "stuck", "{case}：{got:?}");
            let says = format!("記號 {mark} 壞了，不是連不上");
            assert!(got.detail.contains(&says), "{case}：{got:?}");
            assert_eq!(remote_refs(&s), was, "{case}：遠端動了");
            assert!(s.ai(1).join("late.txt").exists() && s.control(1).exists());
            assert_eq!(
                got.detail.contains("可能還開著"),
                way != Pushed::Known,
                "{case}：{got:?}"
            );
            if let Some(pr) = pr {
                let want = if way == Pushed::Known {
                    "CLOSED"
                } else {
                    "OPEN"
                };
                assert_eq!(state_of(&s, pr.number), want, "{case}");
            }
            let keep = (got.detail.lines())
                .find_map(|l| l.strip_prefix("要留："))
                .unwrap_or_else(|| panic!("{case}：{got:?}"));
            let (paste, rest) = keep.split_once('；').unwrap();
            let ai = format!("'{}' 裡可能還有沒取回的", s.ai(1).display());
            assert!(rest.contains(&ai), "{case}：{rest}");
            let ran = std::process::Command::new("sh")
                .args(["-c", paste])
                .output()
                .unwrap();
            assert!(ran.status.success(), "{case}：{ran:?}");
            assert_eq!(sh_git(&s.user, &["rev-parse", BRANCH]).trim(), work);
        }
    }
}

#[test]
fn a_broken_starting_point_stops_and_says_so() {
    a_broken_mark_stops_and_says_which_one(REF_BASE);
}

#[test]
fn a_broken_collected_mark_stops_and_says_so() {
    a_broken_mark_stops_and_says_which_one(REF_COLLECTED);
}

#[test]
fn a_broken_taken_mark_stops_and_says_so() {
    a_broken_mark_stops_and_says_which_one(REF_TAKEN);
}

#[test]
fn a_broken_main_mark_stops_and_says_so() {
    a_broken_mark_stops_and_says_which_one(MAIN);
}

/// 記號壞掉、遠端也真的連不上：照舊再試，接回來再停。
#[test]
fn a_broken_mark_does_not_hide_a_remote_that_is_away() {
    let s = site("drop-mark-away");
    s.coded(1, "pub fn a() { 1; }\n");
    break_ref(&s, REF_COLLECTED, "亂字\n");
    let away = s.dir.join("away.git");
    std::fs::rename(&s.remote, &away).unwrap();
    // 不帶 GitHub 那段：帶了的話，找 PR 那步就先說連不上，走不到抓主分支。
    let mut o = order(&s, 10, None);
    o.workspace.as_mut().unwrap().github = None;
    let got = said(tidy::run(&o, &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "retry", "{got:?}");
    std::fs::rename(&away, &s.remote).unwrap();
    let got = run(&s, 11, None);
    assert!(got.detail.contains("壞了，不是連不上"), "{got:?}");
}

/// 記號壞掉：專案沒有遠端的不說成讀不到你的 repo；要抓分支才認得出的那張合併過的 PR，也不會讓它一直再試。
#[test]
fn a_broken_mark_is_named_without_a_remote_and_with_a_merged_pr() {
    let s = site("drop-mark-local");
    s.coded(1, "pub fn a() { 1; }\n");
    break_ref(&s, REF_COLLECTED, "亂字\n");
    let got = said(tidy::run(&local(order(&s, 10, None)), &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(got.detail.contains("壞了，不是連不上"), "{got:?}");
    assert!(!got.detail.contains("讀不到"), "{got:?}");

    let s = site("drop-mark-merged");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    s.hub_set(|st| st.prs[0].state = "CLOSED".to_string());
    let more = s.push_other(BRANCH, "other.txt");
    s.hub_pr(2, BRANCH, Some(&more));
    break_ref(&s, REF_COLLECTED, "亂字\n");
    let got = run(&s, 10, Some(&pr));
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(got.detail.contains("壞了，不是連不上"), "{got:?}");
}

/// 「收進來過」的記號被移到跟這件無關的提交：不算從 PR 拿掉，還沒推的照推。
#[test]
fn a_taken_mark_on_someone_elses_work_does_not_stop_the_push() {
    let s = site("drop-taken-elsewhere");
    s.coded(1, "pub fn a() { 1; }\n");
    let pr = opened_pr(&s);
    sh_git(&s.remote, &["branch", "theirs", "main"]);
    let x = s.push_other("theirs", "theirs.txt");
    let c = s.control(1);
    sh_git(&c, &["fetch", "-q", "origin", "theirs"]);
    sh_git(&c, &["update-ref", REF_TAKEN, &x]);
    ai_writes(&s, "late.txt", "還沒推的\n");
    let got = run(&s, 10, Some(&pr));
    assert_eq!(got.state, "done", "{got:?}");
    let tip = s.remote_branch(BRANCH).unwrap();
    assert!(file_on(&s, &tip, "late.txt").is_some());
}

/// 別人推的提交收進來過、你又從 PR 拿掉：放棄時不推回去，停下。沒拿掉的照舊推、照舊刪。
#[test]
fn a_commit_taken_out_of_the_pr_is_not_pushed_back_when_dropped() {
    for out in [true, false] {
        let s = site(&format!("drop-taken-{out}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let pr = opened_pr(&s);
        s.push_other(BRANCH, "theirs.txt");
        let mut o = s.gh_order(1, 8, "wait-ci", Some(pr.clone()), &[]);
        o.workspace.as_mut().unwrap().take_in = true;
        workspace_common::failed(s.gh_act(&o));
        ai_writes(&s, "late.txt", "收進來之後 AI 又改的\n");
        if out {
            s.reset_remote(BRANCH, &pr.head);
        }
        let was = remote_refs(&s);
        let got = run(&s, 10, Some(&pr));
        assert_eq!(state_of(&s, pr.number), "CLOSED", "{got:?}");
        if !out {
            assert_eq!(got.state, "done", "{got:?}");
            let tip = s.remote_branch(BRANCH).unwrap();
            assert!(file_on(&s, &tip, "late.txt").is_some());
            assert!(file_on(&s, &tip, "theirs.txt").is_some());
            assert!(gone(&s));
            continue;
        }
        assert_eq!(got.state, "stuck", "{got:?}");
        assert!(got.detail.contains("卻從 PR 拿掉了"), "{got:?}");
        assert!(got.detail.contains("\n要留：git -C "), "{got:?}");
        assert_eq!(remote_refs(&s), was, "{got:?}");
        assert!(s.ai(1).exists() && s.control(1).exists());
    }
}

// ───── 放棄後留一天：第一段只存不刪，一天後的第二段跟存好那刻比過才刪 ─────

/// 只跑第一段：交回 `todo`、帶存好的那句，兩份資料夾都還在。
fn first_only(s: &Site, pr: Option<&PrSaid>) -> Said {
    let got = said(tidy::run(&order(s, 10, pr), &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "todo", "{got:?}");
    assert!(got.saved.is_some(), "存好了要交那句：{got:?}");
    assert!(s.control(1).exists(), "第一段不刪：{got:?}");
    got
}

/// 一天後的第二段。GitHub 一叫就算失敗（設成沒登入），遠端前後一樣、假 GitHub 沒有多記任何一筆。
fn a_day_later(s: &Site, pr: Option<&PrSaid>) -> Said {
    s.hub_set(|st| st.faults.logged_out = true);
    let (refs, hub) = (remote_refs(s), s.hub_state());
    let got = said(tidy::run(&to_delete(order(s, 12, pr)), &mut |_| Ok(())).unwrap());
    let after = s.hub_state();
    assert_eq!(remote_refs(s), refs, "第二段不碰遠端：{got:?}");
    assert_eq!(
        (after.calls, after.asked, after.peeked),
        (hub.calls, hub.asked, hub.peeked),
        "第二段不叫 gh：{got:?}"
    );
    s.hub_set(|st| st.faults.logged_out = false);
    got
}

/// 在某一份資料夾下 git 指令（學你或別的程式在裡面動手）。
fn git_in(dir: &Path, commands: &[&[&str]]) {
    for c in commands {
        sh_git(dir, c);
    }
}

/// 第一段之後、到期之前在資料夾裡做的事。
type Touch = fn(&Site);

/// 第一段之後動過哪一份，一天後都不刪、停下，資料夾都在，原因寫得出是哪一份；GitHub 上什麼都沒多。
#[test]
fn anything_touched_after_saving_keeps_the_folders() {
    let cases: [(&str, Touch, &str); 17] = [
        (
            "AI 那份改檔",
            |s| ai_writes(s, "src/lib.rs", "pub fn a() { 9; }\n"),
            "AI 那份改了 src/lib.rs",
        ),
        (
            "AI 那份另開分支提交再切回來",
            |s| {
                git_in(
                    &s.ai(1),
                    &[
                        &["checkout", "-q", "-b", "rescue"],
                        &["commit", "-q", "--allow-empty", "-m", "救回來的"],
                        &["checkout", "-q", "-"],
                    ],
                );
            },
            "AI 那份",
        ),
        (
            "存過的舊份改檔",
            |s| {
                let k = s.places.work.join(&kept_names(s)[0]);
                std::fs::write(k.join("kept.txt"), "又改了\n").unwrap();
            },
            "舊份 j1.kept-",
        ),
        (
            "foreman 那份改檔不提交",
            |s| std::fs::write(s.control(1).join("src/lib.rs"), "pub fn z() {}\n").unwrap(),
            "foreman 那份改了 src/lib.rs",
        ),
        (
            "foreman 那份多一個提交",
            |s| meddle(s, &[&["commit", "-q", "--allow-empty", "-m", "多的"]]),
            "foreman 那份",
        ),
        (
            "foreman 那份停在另一條分支",
            |s| meddle(s, &[&["checkout", "-q", "-b", "other"]]),
            "foreman 那份切到別的分支或版本",
        ),
        (
            "foreman 那份另開分支提交再切回來",
            |s| {
                meddle(
                    s,
                    &[
                        &["checkout", "-q", "-b", "rescue"],
                        &["commit", "-q", "--allow-empty", "-m", "救回來的"],
                        &["checkout", "-q", "-"],
                    ],
                );
            },
            "多了分支 rescue",
        ),
        (
            "foreman 那份 git stash",
            |s| {
                std::fs::write(s.control(1).join("src/lib.rs"), "pub fn s() {}\n").unwrap();
                meddle(s, &[&["stash", "-q"]]);
            },
            "多了 git stash",
        ),
        (
            "多一份舊份",
            |s| {
                let k = s.places.work.join("j1.kept-9");
                std::fs::create_dir_all(&k).unwrap();
                std::fs::write(k.join("x.txt"), "x\n").unwrap();
            },
            "多了舊份 j1.kept-9\n",
        ),
        (
            "foreman 那份加 git notes",
            |s| meddle(s, &[&["notes", "add", "-m", "記一筆", "HEAD"]]),
            "多了筆記（git notes）",
        ),
        (
            "foreman 那份提交後退回",
            |s| {
                meddle(
                    s,
                    &[
                        &["commit", "-q", "--allow-empty", "-m", "後來退掉的"],
                        &["reset", "-q", "--hard", "HEAD~1"],
                    ],
                );
            },
            "有新的 git 動作",
        ),
        (
            "AI 那份放一個 51 MB 的檔",
            |s| {
                let f = std::fs::File::create(s.ai(1).join("big.bin")).unwrap();
                f.set_len(51 * 1024 * 1024).unwrap();
            },
            "帶不走的檔",
        ),
        (
            "改另開的 repo 裡的檔",
            |s| std::fs::write(s.ai(1).join("vendor/lib/x.txt"), "改過\n").unwrap(),
            "帶不走的檔",
        ),
        (
            "git worktree 另開出去提交",
            |s| {
                let away = s.dir.join("away");
                meddle(
                    s,
                    &[&["worktree", "add", "-q", "--detach", away.to_str().unwrap()]],
                );
                git_in(
                    &away,
                    &[&["commit", "-q", "--allow-empty", "-m", "在外面提交"]],
                );
            },
            "git worktree",
        ),
        (
            "弄壞記下的樣子",
            |s| std::fs::write(tidy::left_file(&keep_path(s)), "亂字").unwrap(),
            "記下的樣子讀不懂",
        ),
        (
            "刪掉記下的樣子",
            |s| std::fs::remove_file(tidy::left_file(&keep_path(s))).unwrap(),
            "記下的樣子",
        ),
        (
            "AI 那份整份刪掉",
            |s| std::fs::remove_dir_all(s.ai(1)).unwrap(),
            "AI 那份不見了",
        ),
    ];
    for (i, (case, touch, why)) in cases.into_iter().enumerate() {
        let (s, pr, _) = busy(&format!("keep-touch-{i}"));
        nested_repo(&s);
        first_only(&s, Some(&pr));
        let pushed = s.remote_branch(BRANCH);
        touch(&s);
        let got = a_day_later(&s, Some(&pr));
        assert_eq!(got.state, "stuck", "{case}：{got:?}");
        assert!(got.detail.contains(why), "{case}：{got:?}");
        assert!(s.control(1).exists(), "{case}：資料夾刪了");
        assert_eq!(s.remote_branch(BRANCH), pushed, "{case}：GitHub 上多了東西");
        assert!(
            got.detail
                .contains(&format!("{}", tidy::left_file(&keep_path(&s)).display())),
            "{case}：自己刪的指令要帶記下的樣子：{got:?}"
        );
    }
}

/// AI 那份裡另開一個 repo（`vendor/lib`，帶不走、只記樣子）。
fn nested_repo(s: &Site) {
    let n = s.ai(1).join("vendor/lib");
    std::fs::create_dir_all(&n).unwrap();
    sh_git(&n, &["init", "-q"]);
    std::fs::write(n.join("x.txt"), "另開的\n").unwrap();
}

/// 第一段之後只做不算動過的事：照樣刪得掉。
#[test]
fn looking_around_after_saving_does_not_keep_the_folders() {
    let cases: [(&str, Touch); 6] = [
        ("git status", |s| {
            git_in(&s.ai(1), &[&["status", "--short"]]);
            git_in(&s.ai(1).join("vendor/lib"), &[&["status", "--short"]]);
            meddle(s, &[&["status", "--short"]]);
        }),
        ("git fetch 帶回新標籤", |s| {
            sh_git(&s.remote, &["tag", "v9", "main"]);
            meddle(s, &[&["fetch", "-q", "--tags", "origin"]]);
        }),
        ("git gc", |s| meddle(s, &[&["gc", "-q"]])),
        ("編譯結果多了檔", |s| {
            for dir in [s.ai(1), s.control(1)] {
                std::fs::create_dir_all(dir.join("target/debug")).unwrap();
                std::fs::write(dir.join("target/debug/app"), "編出來的").unwrap();
            }
        }),
        ("編譯結果被清掉", |s| {
            std::fs::remove_dir_all(s.ai(1).join("target")).unwrap();
        }),
        ("什麼都沒做", |_| {}),
    ];
    for (i, (case, touch)) in cases.into_iter().enumerate() {
        let (s, pr, _) = busy(&format!("keep-look-{i}"));
        nested_repo(&s);
        std::fs::create_dir_all(s.ai(1).join("target")).unwrap();
        std::fs::write(s.ai(1).join("target/old"), "舊的編譯結果").unwrap();
        first_only(&s, Some(&pr));
        touch(&s);
        let got = a_day_later(&s, Some(&pr));
        assert_eq!(got.state, "done", "{case}：{got:?}");
        assert_eq!(got.detail, "兩份資料夾已刪", "{case}");
        assert!(gone(&s), "{case}");
        assert!(
            !tidy::left_file(&keep_path(&s)).exists(),
            "{case}：記下的樣子要一起刪"
        );
    }
}

/// 這一天裡你拿同一條分支開了新 PR、或在 GitHub 刪掉分支：一天後不關、不推，分支不會回來。
#[test]
fn what_you_did_on_github_during_the_day_is_left_alone() {
    for deleted in [false, true] {
        let (s, pr, _) = busy(&format!("keep-github-{deleted}"));
        first_only(&s, Some(&pr));
        if deleted {
            sh_git(
                &s.remote,
                &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
            );
        } else {
            let tip = s.remote_branch(BRANCH).unwrap();
            s.hub_pr(2, BRANCH, None);
            assert_eq!(s.remote_branch(BRANCH).as_deref(), Some(tip.as_str()));
        }
        let got = a_day_later(&s, Some(&pr));
        assert_eq!(got.state, "done", "{got:?}");
        if deleted {
            assert_eq!(s.remote_branch(BRANCH), None, "分支不會回來");
        } else {
            assert_eq!(state_of(&s, 2), "OPEN", "你開的 PR 不關");
        }
    }
}

/// 推上去的途中（`tidy:pushed` 那一刻）又改了檔：AI 那份與舊份會再存一次、推上去的找得到；
/// foreman 那份的檔存不了，一天後不刪。
#[test]
fn files_changed_while_pushing_are_never_taken_as_saved() {
    for place in ["ai", "kept", "control"] {
        let (s, pr, _) = busy(&format!("keep-midway-{place}"));
        let mut once = true;
        let got = said(
            tidy::run(&order(&s, 10, Some(&pr)), &mut |m| {
                if m == "tidy:pushed" && once {
                    once = false;
                    match place {
                        "ai" => ai_writes(&s, "late.txt", "推的途中寫的\n"),
                        "kept" => {
                            let k = s.places.work.join(&kept_names(&s)[0]);
                            std::fs::write(k.join("late.txt"), "推的途中寫的\n").unwrap();
                        }
                        _ => {
                            std::fs::write(s.control(1).join("late.txt"), "推的途中寫的\n").unwrap()
                        }
                    }
                }
                Ok(())
            })
            .unwrap(),
        );
        assert!(!once, "{place}：沒經過 tidy:pushed");
        assert_eq!(got.state, "todo", "{place}：{got:?}");
        let later = a_day_later(&s, Some(&pr));
        if place == "control" {
            assert_eq!(later.state, "stuck", "{place}：{later:?}");
            assert!(later.detail.contains("foreman 那份"), "{later:?}");
            assert!(s.control(1).join("late.txt").exists());
            continue;
        }
        // 舊份存成接進分支的第二個上一顆，不在分支最前面的內容裡：整段歷史找。
        let tip = s.remote_branch(BRANCH).unwrap();
        let found = sh_git(&s.remote, &["log", "--format=%H", &format!("main..{tip}")])
            .lines()
            .any(|c| file_on(&s, c, "late.txt").as_deref() == Some("推的途中寫的\n"));
        assert!(found, "{place}：再存一次、推上去了");
        assert_eq!(later.state, "done", "{place}：{later:?}");
    }
}

/// 第 1 步問 PR 那次斷線、沒登入（交 `retry`），等的時候在 foreman 那份動手，再接著跑完：一天後不刪
/// （量是在問 GitHub 之前做的，斷線那段時間改的不會被當成原本就有的）。
#[test]
fn changes_made_while_offline_are_not_taken_as_saved() {
    let touches: [(&str, Touch); 4] = [
        ("改檔", |s| {
            std::fs::write(s.control(1).join("src/lib.rs"), "pub fn o() {}\n").unwrap();
        }),
        ("另開分支提交再切回來", |s| {
            meddle(
                s,
                &[
                    &["checkout", "-q", "-b", "rescue"],
                    &["commit", "-q", "--allow-empty", "-m", "救回來的"],
                    &["checkout", "-q", "-"],
                ],
            );
        }),
        ("提交後退回", |s| {
            meddle(
                s,
                &[
                    &["commit", "-q", "--allow-empty", "-m", "後來退掉的"],
                    &["reset", "-q", "--hard", "HEAD~1"],
                ],
            );
        }),
        ("stash", |s| {
            std::fs::write(s.control(1).join("src/lib.rs"), "pub fn s() {}\n").unwrap();
            meddle(s, &[&["stash", "-q"]]);
        }),
    ];
    for offline in [true, false] {
        for (i, (case, touch)) in touches.into_iter().enumerate() {
            let (s, pr, _) = busy(&format!("keep-offline-{offline}-{i}"));
            s.hub_set(|st| {
                if offline {
                    st.faults.fail_next = 1;
                } else {
                    st.faults.logged_out = true;
                }
            });
            let got = said(tidy::run(&order(&s, 10, Some(&pr)), &mut |_| Ok(())).unwrap());
            assert_eq!(got.state, "retry", "{case}：{got:?}");
            s.hub_set(|st| st.faults.logged_out = false);
            touch(&s);
            let got = said(tidy::run(&order(&s, 11, Some(&pr)), &mut |_| Ok(())).unwrap());
            assert_eq!(got.state, "todo", "{case}：{got:?}");
            let later = a_day_later(&s, Some(&pr));
            assert_eq!(later.state, "stuck", "{case}（斷線 {offline}）：{later:?}");
            assert!(s.control(1).exists());
        }
    }
}

/// 寫了「正在刪」的記號、AI 那份還沒搬開就被砍，之後 AI 那份又被改：重新比、不刪。
#[test]
fn a_kill_before_anything_was_deleted_compares_again() {
    let (s, pr, _) = busy("keep-deleting-kill");
    first_only(&s, Some(&pr));
    let mut killed = false;
    let got = tidy::run(&to_delete(order(&s, 12, Some(&pr))), &mut |m| {
        if m == "tidy:deleting" {
            killed = true;
            Err("砍".to_string())
        } else {
            Ok(())
        }
    });
    assert!(killed && got.is_err(), "{got:?}");
    ai_writes(&s, "after.txt", "被砍之後寫的\n");
    let got = a_day_later(&s, Some(&pr));
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(got.detail.contains("AI 那份"), "{got:?}");
    assert!(s.ai(1).join("after.txt").exists());
}

/// 派工單沒有 `dropped` 那格（升級前排的）：當成第一段，只存、不刪。帶了 `delete` 卻沒記過樣子的：不刪。
#[test]
fn an_order_without_the_keep_part_never_deletes() {
    let (s, pr, _) = busy("keep-old-order");
    let mut o = order(&s, 10, Some(&pr));
    o.workspace.as_mut().unwrap().dropped = None;
    let got = said(tidy::run(&o, &mut |_| Ok(())).unwrap());
    assert_ne!(got.state, "done", "{got:?}");
    assert!(s.ai(1).exists() && s.control(1).exists(), "{got:?}");

    let (s, pr, _) = busy("keep-never-measured");
    let got = a_day_later(&s, Some(&pr));
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(s.ai(1).exists() && s.control(1).exists(), "{got:?}");
}

/// 放棄、存好、改檔、又放棄一次（`since` 不同）：第二次重新量，一天後照刪。
#[test]
fn dropped_again_is_measured_again() {
    let (s, pr, _) = busy("keep-again");
    first_only(&s, Some(&pr));
    ai_writes(&s, "second.txt", "第二次放棄之前寫的\n");
    let mut o = order(&s, 20, Some(&pr));
    o.workspace
        .as_mut()
        .unwrap()
        .dropped
        .as_mut()
        .unwrap()
        .since = 2;
    let got = said(tidy::run(&o, &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "todo", "{got:?}");
    let tip = s.remote_branch(BRANCH).unwrap();
    assert!(file_on(&s, &tip, "second.txt").is_some(), "第二次也存了");
    let got = said(tidy::run(&to_delete(o), &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "done", "{got:?}");
    assert!(gone(&s));
}

/// 沒有 foreman 那份、只有 AI 的資料夾（專案沒登記）：沒動過一天後刪、改過一個檔不刪；
/// 沒動過的第二段每個 `mark` 各砍一次，再跑也刪得乾淨。
#[test]
fn a_job_with_only_the_ai_copy_waits_a_day_too() {
    // 專案沒登記時 AI 的資料夾只是一般資料夾（沒有 `.git`），也沒有 foreman 那份。
    let planning = |name: &str| {
        let s = site(name);
        ai_writes(&s, "plan.md", "計畫草稿\n");
        s
    };
    let s = planning("keep-ai-only");
    let got = said(tidy::run(&order(&s, 10, None), &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "todo", "{got:?}");
    assert!(s.ai(1).exists());
    let got = said(tidy::run(&to_delete(order(&s, 12, None)), &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "done", "{got:?}");
    assert!(!s.ai(1).exists());

    let s = planning("keep-ai-only-touched");
    said(tidy::run(&order(&s, 10, None), &mut |_| Ok(())).unwrap());
    ai_writes(&s, "plan.md", "又改了計畫\n");
    let got = said(tidy::run(&to_delete(order(&s, 12, None)), &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(got.detail.contains("AI 那份有檔改過"), "{got:?}");
    assert!(s.ai(1).exists());

    // 檔數、總大小、最晚修改時間都不變的兩種動法：改檔名；刪一個、另放一個同大小又帶舊修改時間的。都要認得出來、不刪。
    let s = planning("keep-ai-only-renamed");
    said(tidy::run(&order(&s, 10, None), &mut |_| Ok(())).unwrap());
    std::fs::rename(s.ai(1).join("plan.md"), s.ai(1).join("plan-v1.md")).unwrap();
    let got = said(tidy::run(&to_delete(order(&s, 12, None)), &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "stuck", "改名：{got:?}");
    assert!(got.detail.contains("改了名"), "{got:?}");
    assert!(s.ai(1).exists());

    let s = planning("keep-ai-only-swapped");
    let old_file = s.ai(1).join("plan.md");
    let was = std::fs::metadata(&old_file).unwrap().modified().unwrap();
    said(tidy::run(&order(&s, 10, None), &mut |_| Ok(())).unwrap());
    std::fs::remove_file(&old_file).unwrap();
    let new_file = s.ai(1).join("note.md");
    std::fs::write(&new_file, "另一份草\n").unwrap();
    assert_eq!(
        std::fs::metadata(&new_file).unwrap().len(),
        "計畫草稿\n".len() as u64,
        "造情境：新檔要跟舊檔一樣大"
    );
    std::fs::File::options()
        .write(true)
        .open(&new_file)
        .unwrap()
        .set_modified(was)
        .unwrap();
    let got = said(tidy::run(&to_delete(order(&s, 12, None)), &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "stuck", "換掉一個檔：{got:?}");
    assert!(s.ai(1).join("note.md").exists());

    // 同一個檔改內容（大小不變），再把修改時間設回去（`cp -p`、`touch -r` 會這樣）：狀態改變時間設不回去，認得出來。
    let s = planning("keep-ai-only-rewritten");
    let file = s.ai(1).join("plan.md");
    let before = std::fs::metadata(&file).unwrap();
    let was = before.modified().unwrap();
    said(tidy::run(&order(&s, 10, None), &mut |_| Ok(())).unwrap());
    // 檔案系統的時間有粒度：重寫到狀態改變時間真的跟存之前不一樣為止（最多試 10 萬次）。
    let changed = |m: &std::fs::Metadata| (m.ctime(), m.ctime_nsec());
    let mut tries = 0;
    loop {
        std::fs::write(&file, "另一份草\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(was)
            .unwrap();
        tries += 1;
        if changed(&std::fs::metadata(&file).unwrap()) != changed(&before) {
            break;
        }
        assert!(tries < 100_000, "狀態改變時間一直沒變");
    }
    let got = said(tidy::run(&to_delete(order(&s, 12, None)), &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "stuck", "改內容再設回修改時間：{got:?}");
    assert!(file.exists());

    let s = planning("keep-ai-only-count");
    said(tidy::run(&order(&s, 10, None), &mut |_| Ok(())).unwrap());
    let mut marks = 0;
    said(
        tidy::run(&to_delete(order(&s, 12, None)), &mut |_| {
            marks += 1;
            Ok(())
        })
        .unwrap(),
    );
    assert!(marks >= 2, "第二段至少記「正在刪」與搬開 AI 那份：{marks}");
    for k in 1..=marks {
        let s = planning(&format!("keep-ai-only-kill-{k}"));
        said(tidy::run(&order(&s, 10, None), &mut |_| Ok(())).unwrap());
        let mut n = 0;
        let first = tidy::run(&to_delete(order(&s, 12, None)), &mut |_| {
            n += 1;
            if n == k { Err("砍".into()) } else { Ok(()) }
        });
        assert!(first.is_err(), "第 {k} 個該被砍");
        let got = said(tidy::run(&to_delete(order(&s, 13, None)), &mut |_| Ok(())).unwrap());
        assert_eq!(got.state, "done", "砍在第 {k} 個：{got:?}");
        assert!(!s.ai(1).exists(), "砍在第 {k} 個");
        let left: Vec<_> = std::fs::read_dir(&s.places.work)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("j1"))
            .collect();
        assert!(left.is_empty(), "砍在第 {k} 個：留下 {left:?}");
    }
}

/// 存的時候 `.left.json` 寫不進去：PR 照關、交 `retry`、不往下存；好了之後接著存。
/// 資料夾裡有打不開的資料夾：PR 照關、卡住，寫怎麼留、怎麼刪。
#[test]
fn a_shape_that_cannot_be_written_or_measured_still_closes_the_pr() {
    use std::os::unix::fs::PermissionsExt;
    // 先寫的暫存名被一個資料夾佔走：讀得到（還沒記過），寫不進去。
    let (s, pr, _) = busy("keep-unwritable");
    let part = std::path::PathBuf::from(format!("{}.left.json.part", keep_path(&s).display()));
    std::fs::create_dir_all(part.join("x")).unwrap();
    let got = said(tidy::run(&order(&s, 10, Some(&pr)), &mut |_| Ok(())).unwrap());
    std::fs::remove_dir_all(&part).unwrap();
    assert_eq!(got.state, "retry", "{got:?}");
    assert_eq!(state_of(&s, pr.number), "CLOSED", "{got:?}");
    assert!(s.ai(1).exists() && s.control(1).exists());
    let got = run(&s, 11, Some(&pr));
    assert_eq!(got.state, "done", "{got:?}");

    let (s, pr, _) = busy("keep-unreadable");
    let locked = s.ai(1).join("locked");
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::write(locked.join("x"), "x").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let got = said(tidy::run(&order(&s, 10, Some(&pr)), &mut |_| Ok(())).unwrap());
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(got.state, "stuck", "{got:?}");
    assert_eq!(state_of(&s, pr.number), "CLOSED", "{got:?}");
    assert!(got.detail.contains("要留："), "{got:?}");
    assert!(got.detail.contains("rm -rf"), "{got:?}");
    assert!(s.ai(1).exists() && s.control(1).exists());
}

/// 放棄時 foreman 正在換 AI 那份的檔（`placing` 記號在）：那份存不了，照開始存之前量的記；之後改了它，一天後不刪。
#[test]
fn a_copy_being_swapped_when_dropped_is_compared_as_it_was() {
    let (s, pr, _) = busy("keep-placing");
    let at = head(&s);
    set_ref(&s.control(1), REF_PLACING, &at).unwrap();
    let got = said(tidy::run(&order(&s, 10, Some(&pr)), &mut |_| Ok(())).unwrap());
    assert_eq!(got.state, "todo", "{got:?}");
    ai_writes(&s, "after.txt", "換到一半之後寫的\n");
    let got = a_day_later(&s, Some(&pr));
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(got.detail.contains("AI 那份"), "{got:?}");
    assert!(s.ai(1).join("after.txt").exists());
}

/// 記下的樣子拿 `snapshot` 量 foreman 那份自己（AI 那格給同一個資料夾）：量完清單檔（`.git/index`）與裡面每個檔一字不變，
/// 只多了 git 的物件。量的是現在的檔，改過沒提交的、新檔都算進去。
#[test]
fn measuring_the_control_copy_changes_nothing_in_it() {
    let s = site("keep-snapshot-self");
    s.coded(1, "pub fn a() { 1; }\n");
    let c = s.control(1);
    std::fs::write(c.join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    std::fs::write(c.join("new.txt"), "新檔\n").unwrap();
    // git 的物件與 `snapshot` 自己的暫存清單（`foreman-ai-index`，每次都先照起點重讀）不算。
    let outside_objects = |m: std::collections::BTreeMap<String, String>| {
        m.into_iter()
            .filter(|(k, _)| !k.starts_with(".git/objects") && k != ".git/foreman-ai-index")
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    // `git status` 自己會更新清單檔，先下完再記。
    let status = sh_git(&c, &["status", "--porcelain"]);
    let before = outside_objects(workspace_common::fingerprint(&c));
    let from = tree_of(&c, "HEAD").unwrap();
    let snap = snapshot(&c, &c, &from).unwrap();
    assert_eq!(outside_objects(workspace_common::fingerprint(&c)), before);
    assert_eq!(sh_git(&c, &["status", "--porcelain"]), status);
    assert!(
        status.contains("src/lib.rs") && status.contains("new.txt"),
        "{status}"
    );
    let listed = tree_list(&c, &snap.tree);
    assert!(listed.contains("new.txt"), "{listed}");
    assert_ne!(snap.tree, from, "改過沒提交的要算進去");
}

// ── 別人看得到的專案：存成這台的檔、不推 ──────────────────────────────────────────────

/// 這次放棄存好的檔（派工單的 `since` 是 1）。
fn bundle_path(s: &Site) -> std::path::PathBuf {
    tidy_bundle(s, 1)
}

fn tidy_bundle(s: &Site, since: i64) -> std::path::PathBuf {
    foreman::engine::program::workspace::left::bundle_file(&keep_path(s), since)
}

/// 假 GitHub 問誰看得到的三條各回什麼（`Faults::seen`，沒列的照預設：私人、一個帳號、沒邀請）。
fn seen_as(s: &Site, answers: &[(&str, serde_json::Value)]) {
    s.hub_set(|st| {
        st.faults.seen.clear();
        for (k, v) in answers {
            st.faults.seen.insert((*k).to_string(), v.clone());
        }
    });
}

fn public(s: &Site) {
    seen_as(
        s,
        &[(
            "repo",
            serde_json::json!({"visibility": "public", "private": false}),
        )],
    );
}

/// 存好那句裡「要拿回來：」後面到「；」之前那段（整行指令）。
fn take_back_line(saved: &str) -> String {
    let rest = saved
        .split("要拿回來：")
        .nth(1)
        .unwrap_or_else(|| panic!("沒寫怎麼拿回來：{saved}"));
    rest.split('；').next().unwrap().trim().to_string()
}

/// 照存好那句的指令原樣貼進終端機跑（進的是派工單登記的你的 repo），回拿回來的分支上某個檔。
fn taken_back(s: &Site, got: &Said, file: &str) -> Option<String> {
    let saved = got.saved.as_deref().unwrap_or(&got.detail);
    let line = take_back_line(saved);
    let out = std::process::Command::new("sh")
        .args(["-c", &line])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{line}：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let o = std::process::Command::new("git")
        .args(["show", &format!("{BRANCH}:{file}")])
        .current_dir(&s.user)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    o.status
        .success()
        .then(|| String::from_utf8(o.stdout).unwrap())
}

/// 第一段跑一次（中間不砍）。
fn first(o: &ProgramOrder) -> Said {
    said(tidy::run(o, &mut |_| Ok(())).unwrap())
}

/// 一張表：GitHub 怎麼回答誰看得到 → 推、存這台、再試。
#[test]
fn who_can_see_the_project_decides_push_or_keep_here() {
    use serde_json::json;
    let public = json!({"visibility": "public", "private": false});
    let internal = json!({"visibility": "internal", "private": true});
    let two = json!([{"login": "you"}, {"login": "them"}]);
    let invited = json!([{"id": 1}]);
    let refused = json!({"error": "gh: Must have admin rights to Repository. (HTTP 403)"});
    let missing = json!({"error": "gh: Not Found (HTTP 404)"});
    let logged_out =
        json!({"error": "To get started with GitHub CLI, please run:  gh auth login", "code": 4});
    #[derive(Debug, PartialEq)]
    enum Want {
        Push,
        Here(&'static str),
        Retry(&'static str),
    }
    const SEEN: &str = "這個專案別人也看得到";
    const UNKNOWN: &str = "查不出這個專案誰看得到";
    type Answers<'a> = Vec<(&'a str, serde_json::Value)>;
    let cases: Vec<(&str, Answers, Want)> = vec![
        ("公開", vec![("repo", public)], Want::Here(SEEN)),
        ("內部", vec![("repo", internal)], Want::Here(SEEN)),
        ("私人一人", vec![], Want::Push),
        (
            "私人一人加邀請",
            vec![("invitations", invited)],
            Want::Here(SEEN),
        ),
        ("私人兩人", vec![("collaborators", two)], Want::Here(SEEN)),
        (
            "沒權限",
            vec![("collaborators", refused)],
            Want::Here(UNKNOWN),
        ),
        ("找不到", vec![("repo", missing)], Want::Here(UNKNOWN)),
        (
            "403 在第二行",
            vec![(
                "repo",
                json!({"error": "warning: x\ngh: Forbidden (HTTP 403)"}),
            )],
            Want::Here(UNKNOWN),
        ),
        (
            "看不懂",
            vec![("repo", json!("<html>"))],
            Want::Here(UNKNOWN),
        ),
        ("不在 GitHub", vec![], Want::Here(UNKNOWN)),
        (
            "斷線",
            vec![("invitations", serde_json::Value::Null)],
            Want::Retry("連不上"),
        ),
        (
            "沒登入",
            vec![("repo", logged_out)],
            Want::Retry("gh auth login"),
        ),
    ];
    for (n, (case, answers, want)) in cases.into_iter().enumerate() {
        let s = site(&format!("seen-{n}"));
        s.opened(1);
        ai_writes(&s, "src/lib.rs", "pub fn a() { 7; }\n");
        seen_as(&s, &answers);
        let mut o = order(&s, 10, None);
        if case == "不在 GitHub" {
            o.workspace.as_mut().unwrap().github = None;
        }
        let refs = remote_refs(&s);
        let got = first(&o);
        match want {
            Want::Push => {
                assert_eq!(got.state, "todo", "{case}：{got:?}");
                assert!(s.remote_branch(BRANCH).is_some(), "{case}：該推：{got:?}");
                assert!(!bundle_path(&s).exists(), "{case}：推了就不存檔");
            }
            Want::Here(why) => {
                assert_eq!(got.state, "todo", "{case}：{got:?}");
                assert_eq!(remote_refs(&s), refs, "{case}：不推：{got:?}");
                let saved = got.saved.clone().unwrap();
                assert!(
                    saved.contains("還沒推的 1 個提交存在這台電腦，沒有推上去")
                        && saved.contains(why),
                    "{case}：{saved}"
                );
                assert!(bundle_path(&s).is_file(), "{case}：存好的檔");
                assert_eq!(
                    taken_back(&s, &got, "src/lib.rs").as_deref(),
                    Some("pub fn a() { 7; }\n"),
                    "{case}"
                );
            }
            Want::Retry(words) => {
                assert_eq!(got.state, "retry", "{case}：{got:?}");
                assert!(got.detail.contains(words), "{case}：{got:?}");
                assert_eq!(remote_refs(&s), refs, "{case}：不推");
                assert!(!bundle_path(&s).exists(), "{case}：不存");
                assert!(s.control(1).exists(), "{case}：不刪");
            }
        }
    }

    // 沒東西要推的放棄不問 GitHub 誰看得到。
    let s = site("seen-nothing");
    s.coded(1, "pub fn a() { 1; }\n");
    s.push(1);
    let got = first(&order(&s, 10, None));
    assert_eq!(got.state, "todo", "{got:?}");
    let asked = s.hub_state().asked;
    assert!(!asked.iter().any(|a| a.starts_with("repos/")), "{asked:?}");
}

/// 升級前排進去的派工單沒有 `dropped` 那格，專案又是公開的：沒地方放存好的檔，卡住、不推、資料夾留著。
#[test]
fn an_old_order_for_a_public_project_stops_without_pushing() {
    let s = site("here-old-order");
    s.opened(1);
    ai_writes(&s, "src/lib.rs", "pub fn a() { 7; }\n");
    public(&s);
    let mut o = order(&s, 10, None);
    o.workspace.as_mut().unwrap().dropped = None;
    let got = first(&o);
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(got.detail.contains("不推"), "{got:?}");
    assert_eq!(s.remote_branch(BRANCH), None);
    assert!(s.ai(1).exists() && s.control(1).exists());
}

/// 公開專案、AI 那份有帶不走的檔：存這台，那句照樣寫出沒存的檔（一天後資料夾刪掉就沒了）。
#[test]
fn a_file_too_big_is_still_named_when_kept_here() {
    let s = site("here-too-big");
    s.opened(1);
    ai_writes(&s, "src/lib.rs", "pub fn a() { 7; }\n");
    let big = std::fs::File::create(s.ai(1).join("big.bin")).unwrap();
    big.set_len(60 * 1024 * 1024).unwrap();
    public(&s);
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    let saved = got.saved.unwrap();
    assert!(
        saved.contains("帶不走、沒存的檔：big.bin（60 MB") && saved.contains("存在這台電腦"),
        "{saved}"
    );
}

/// 照印出來的指令原樣貼進另一份 clone（路徑有空格）：拿得回全部改動，含取回了沒推的、AI 那份沒取回的、舊份裡的。
#[test]
fn everything_kept_here_comes_back_with_the_printed_command() {
    let (s, pr, _) = busy("here-take-back");
    public(&s);
    let other = s.dir.join("my other clone");
    let out = std::process::Command::new("git")
        .args(["clone", "-q"])
        .arg(&s.remote)
        .arg(&other)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(out.status.success());
    sh_git(&other, &["config", "user.name", "使用者"]);
    sh_git(&other, &["config", "user.email", "me@example.com"]);
    let mut o = order(&s, 10, Some(&pr));
    o.workspace.as_mut().unwrap().project.path = other.to_str().unwrap().to_string();
    let refs = remote_refs(&s);
    let got = run_both(&s, o);
    assert_eq!(got.state, "done", "{got:?}");
    assert_eq!(got.pr.as_deref(), Some("closed"));
    assert_eq!(remote_refs(&s), refs, "GitHub 上的分支不動：{got:?}");
    assert!(gone(&s), "一天後照刪");
    assert!(bundle_path(&s).is_file(), "存好的檔不刪");
    let line = take_back_line(got.saved.as_deref().unwrap());
    assert!(line.contains("'"), "路徑要加引號：{line}");
    let ok = std::process::Command::new("sh")
        .args(["-c", &line])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(ok.status.success(), "{line}：{ok:?}");
    let show = |f: &str| sh_git(&other, &["show", &format!("{BRANCH}:{f}")]);
    assert_eq!(show("src/lib.rs"), "pub fn a() { 2; }\n");
    assert_eq!(show("ai.txt"), "AI 那份沒取回的\n");
    let subs = sh_git(&other, &["log", "--format=%s", &format!("main..{BRANCH}")]);
    assert!(subs.contains("放棄時舊份"), "{subs}");
    let kept = sh_git(
        &other,
        &["log", "--all", "--format=%H", &format!("main..{BRANCH}")],
    );
    assert!(
        kept.lines()
            .any(|c| sh_git(&other, &["ls-tree", "-r", "--name-only", c]).contains("kept.txt")),
        "舊份裡的改動也拿得回來"
    );
}

/// 公開專案的半成品改到 `.github/`、帶假金鑰、跟遠端分支分岔：那幾道是推上去才要擋的，存這台不卡住，一天後照刪。
#[test]
fn what_would_block_a_push_does_not_block_keeping_here() {
    use workspace_common::fake_gitleaks::MARK;
    for case in ["ci", "decoy", "diverged"] {
        let s = site(&format!("here-{case}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let pr = opened_pr(&s);
        match case {
            "ci" => ai_writes(&s, WF, "on: [push, pull_request]\n"),
            "decoy" => ai_writes(
                &s,
                "src/lib.rs",
                &format!("pub fn a() {{ \"{MARK}jjjj\"; }}\n"),
            ),
            _ => {
                s.push_other(BRANCH, "other.txt");
                ai_writes(&s, "src/lib.rs", "pub fn a() { 2; }\n");
            }
        }
        public(&s);
        let refs = remote_refs(&s);
        let got = run(&s, 10, Some(&pr));
        assert_eq!(got.state, "done", "{case}：{got:?}");
        assert_eq!(remote_refs(&s), refs, "{case}：不推");
        assert!(gone(&s), "{case}：一天後照刪");
        assert!(got.saved.unwrap().contains("存在這台電腦"), "{case}");
    }
}

/// 存好之後檔不見了、換成別的分支打包的、檔頭後面壞掉的：一天後不刪、停下寫原因。
#[test]
fn a_kept_file_that_went_missing_or_changed_keeps_the_folders() {
    for case in ["gone", "other", "cut"] {
        let s = site(&format!("here-lost-{case}"));
        s.opened(1);
        ai_writes(&s, "src/lib.rs", "pub fn a() { 7; }\n");
        public(&s);
        first_only(&s, None);
        let file = bundle_path(&s);
        if case == "gone" {
            std::fs::remove_file(&file).unwrap();
        } else if case == "cut" {
            // 只留檔頭（到第一個空行）再多幾個位元組：讀得出那一顆，拿不回東西。
            let bytes = std::fs::read(&file).unwrap();
            let end = bytes.windows(2).position(|w| w == b"\n\n").unwrap() + 2;
            std::fs::write(&file, &bytes[..end + 10]).unwrap();
        } else {
            let c = s.control(1);
            let tree = sh_git(&c, &["rev-parse", "origin/main^{tree}"]);
            let side = sh_git(
                &c,
                &[
                    "commit-tree",
                    tree.trim(),
                    "-p",
                    "origin/main",
                    "-m",
                    "別的",
                ],
            );
            sh_git(&c, &["update-ref", "refs/heads/side", side.trim()]);
            std::fs::remove_file(&file).unwrap();
            let f = file.to_str().unwrap();
            sh_git(
                &c,
                &[
                    "bundle",
                    "create",
                    "-q",
                    f,
                    "refs/heads/side",
                    "--not",
                    "origin/main",
                ],
            );
            sh_git(&c, &["update-ref", "-d", "refs/heads/side"]);
        }
        let got = a_day_later(&s, None);
        assert_eq!(got.state, "stuck", "{case}：{got:?}");
        assert!(
            got.detail
                .contains("存好的檔不見了、壞了，或裡面不是存好的那一顆"),
            "{case}：{got:?}"
        );
        assert!(s.ai(1).exists() && s.control(1).exists(), "{case}");
    }
}

/// 打包完到核對之間又改了：改 AI 那份的再存一次、檔裡有；提交到控制程式那份的重打包。都不會被當成存過。
#[test]
fn changes_made_while_keeping_here_are_kept_too() {
    for case in ["ai", "control"] {
        let s = site(&format!("here-late-{case}"));
        s.opened(1);
        ai_writes(&s, "src/lib.rs", "pub fn a() { 7; }\n");
        public(&s);
        let mut once = true;
        let o = order(&s, 10, None);
        let got = said(
            tidy::run(&o, &mut |m| {
                if m == "tidy:saved-here" && std::mem::take(&mut once) {
                    if case == "ai" {
                        ai_writes(&s, "late.txt", "打包時寫的\n");
                    } else {
                        let c = s.control(1);
                        sh_git(&c, &["commit", "-q", "--allow-empty", "-m", "打包時提交的"]);
                    }
                }
                Ok(())
            })
            .unwrap(),
        );
        assert_eq!(got.state, "todo", "{case}：{got:?}");
        let inside = sh_git(
            &s.control(1),
            &["bundle", "list-heads", bundle_path(&s).to_str().unwrap()],
        );
        assert!(
            inside.starts_with(&head(&s)),
            "{case}：檔裡是最後那一顆：{inside}"
        );
        if case == "ai" {
            assert_eq!(
                taken_back(&s, &got, "late.txt").as_deref(),
                Some("打包時寫的\n")
            );
            let got = a_day_later(&s, None);
            assert_eq!(got.state, "done", "{case}：{got:?}");
        } else {
            // 不是收尾自己寫的操作紀錄：照現有的規矩當成有人動過，一天後資料夾留著（東西都已經在檔裡）。
            let got = a_day_later(&s, None);
            assert_eq!(got.state, "stuck", "{case}：{got:?}");
        }
    }
}

/// 上次存到一半留下鎖檔：照樣存得成。放存好的檔的資料夾寫不進去：再試，之後接著存。
#[test]
fn a_leftover_lock_or_an_unwritable_folder_does_not_lose_anything() {
    let s = site("here-lock");
    s.opened(1);
    ai_writes(&s, "src/lib.rs", "pub fn a() { 7; }\n");
    public(&s);
    let lock = std::path::PathBuf::from(format!("{}.part.lock", bundle_path(&s).display()));
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    std::fs::write(&lock, "").unwrap();
    let got = run(&s, 10, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert!(!lock.exists());
    assert!(bundle_path(&s).is_file());

    use std::os::unix::fs::PermissionsExt;
    let s = site("here-unwritable");
    s.opened(1);
    ai_writes(&s, "src/lib.rs", "pub fn a() { 7; }\n");
    public(&s);
    let dir = bundle_path(&s).parent().unwrap().to_path_buf();
    let o = order(&s, 10, None);
    // 記下的樣子寫好（`tidy:pr` 之前）之後才把資料夾改成只能讀。
    let got = said(
        tidy::run(&o, &mut |m| {
            if m == "tidy:pr" {
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
            }
            Ok(())
        })
        .unwrap(),
    );
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(got.state, "retry", "{got:?}");
    assert!(
        got.detail.contains("沒有權限寫") && got.detail.contains("分鐘後再試"),
        "{got:?}"
    );
    assert_eq!(s.remote_branch(BRANCH), None);
    let got = run(&s, 11, None);
    assert_eq!(got.state, "done", "{got:?}");
    assert!(bundle_path(&s).is_file());
}

/// 同一次放棄第一段重試，上次留下的檔跟現在的分支接不起來：卡住、不蓋掉，附那份的拿回指令。
#[test]
fn a_kept_file_that_does_not_fit_is_never_overwritten() {
    let s = site("here-misfit");
    s.opened(1);
    ai_writes(&s, "src/lib.rs", "pub fn a() { 7; }\n");
    public(&s);
    let c = s.control(1);
    let tree = sh_git(&c, &["rev-parse", "origin/main^{tree}"]);
    let side = sh_git(
        &c,
        &[
            "commit-tree",
            tree.trim(),
            "-p",
            "origin/main",
            "-m",
            "別的",
        ],
    );
    sh_git(&c, &["update-ref", "refs/heads/side", side.trim()]);
    let file = bundle_path(&s);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    sh_git(
        &c,
        &[
            "bundle",
            "create",
            "-q",
            file.to_str().unwrap(),
            "refs/heads/side",
            "--not",
            "origin/main",
        ],
    );
    sh_git(&c, &["update-ref", "-d", "refs/heads/side"]);
    let before = std::fs::read(&file).unwrap();
    let got = first(&order(&s, 10, None));
    assert_eq!(got.state, "stuck", "{got:?}");
    assert!(
        got.detail.contains("接不起來") && got.detail.contains("要拿回上次那份：git -C"),
        "{got:?}"
    );
    assert_eq!(std::fs::read(&file).unwrap(), before, "不蓋掉");
    assert_eq!(s.remote_branch(BRANCH), None);
}

/// 上一輪存成檔之後被砍，重試前專案改成只有你看得到、AI 那份又改了：這一輪走推，照常寫好記下的樣子，一天後照刪。
#[test]
fn a_project_turned_private_before_the_retry_is_pushed_and_removed() {
    let s = site("here-then-private");
    s.opened(1);
    ai_writes(&s, "src/lib.rs", "pub fn a() { 7; }\n");
    public(&s);
    let o = order(&s, 10, None);
    let killed = tidy::run(&o, &mut |m| {
        if m == "tidy:saved-here" {
            Err("砍在存好之後".to_string())
        } else {
            Ok(())
        }
    });
    assert!(killed.is_err());
    assert!(bundle_path(&s).is_file());
    seen_as(&s, &[]);
    ai_writes(&s, "late.txt", "重試前寫的\n");
    let got = first(&order(&s, 11, None));
    assert_eq!(got.state, "todo", "{got:?}");
    assert!(
        got.saved.as_deref().unwrap().contains("推到分支"),
        "{got:?}"
    );
    let tip = s.remote_branch(BRANCH).unwrap();
    assert!(file_on(&s, &tip, "late.txt").is_some());
    let got = a_day_later(&s, None);
    assert_eq!(got.state, "done", "{got:?}");
}

/// 同一件放棄、改回來、再放棄：兩個檔都在，第二次的拿回指令指第二個檔。
#[test]
fn dropped_twice_keeps_two_files() {
    let s = site("here-twice");
    s.opened(1);
    ai_writes(&s, "src/lib.rs", "pub fn a() { 7; }\n");
    public(&s);
    first_only(&s, None);
    ai_writes(&s, "second.txt", "第二次放棄之前寫的\n");
    let mut o = order(&s, 20, None);
    o.workspace
        .as_mut()
        .unwrap()
        .dropped
        .as_mut()
        .unwrap()
        .since = 2;
    let got = first(&o);
    assert_eq!(got.state, "todo", "{got:?}");
    assert!(tidy_bundle(&s, 1).is_file() && tidy_bundle(&s, 2).is_file());
    let line = take_back_line(got.saved.as_deref().unwrap());
    assert!(
        line.contains(tidy_bundle(&s, 2).to_str().unwrap()),
        "{line}"
    );
    assert_eq!(
        taken_back(&s, &got, "second.txt").as_deref(),
        Some("第二次放棄之前寫的\n")
    );
}

/// 公開專案，兩段的每個 `mark` 各砍一次：結果一樣，拿回來的指令也一樣。
#[test]
fn killed_after_every_step_a_public_project_ends_the_same_way() {
    let setup = |name: &str| {
        let (s, pr, _) = busy(name);
        public(&s);
        (s.remote_branch(BRANCH), s, pr)
    };
    let (_, s, pr) = setup("here-crash-count");
    let mut marks = Vec::new();
    let mut log = |m: &str| {
        marks.push(m.to_string());
        Ok(())
    };
    let whole = said(tidy::run(&order(&s, 10, Some(&pr)), &mut log).unwrap());
    tidy::run(&to_delete(order(&s, 10, Some(&pr))), &mut log).unwrap();
    assert!(marks.iter().any(|m| m == "tidy:saved-here"), "{marks:?}");
    assert!(!marks.iter().any(|m| m == "tidy:pushed"), "{marks:?}");
    // 只比存好那句（前面關 PR 那句被砍在關完之後會變成「已經關掉」）。
    let plain = |got: &str, s: &Site| {
        let at = got.find("還沒推的").unwrap_or(0);
        got[at..].replace(s.dir.to_str().unwrap(), "<場地>")
    };
    let want = plain(whole.saved.as_deref().unwrap(), &s);
    for k in 1..=marks.len() {
        let (before, s, pr) = setup(&format!("here-crash-{k}"));
        let mut n = 0;
        let mut kill = |m: &str| {
            n += 1;
            if n == k {
                Err(format!("砍在第 {k} 個（{m}）"))
            } else {
                Ok(())
            }
        };
        let got = match tidy::run(&order(&s, 10, Some(&pr)), &mut kill) {
            Err(_) => run(&s, 11, Some(&pr)),
            Ok(o) => {
                let saved = said(o).saved;
                let second = tidy::run(&to_delete(order(&s, 10, Some(&pr))), &mut kill);
                assert!(second.is_err(), "第 {k} 個該被砍");
                let o = to_delete(order(&s, 11, Some(&pr)));
                Said {
                    saved,
                    ..said(tidy::run(&o, &mut |_| Ok(())).unwrap())
                }
            }
        };
        assert_eq!(
            got.state,
            "done",
            "砍在第 {k} 個（{}）：{got:?}",
            marks[k - 1]
        );
        assert!(gone(&s), "砍在第 {k} 個：資料夾要刪掉");
        assert_eq!(s.remote_branch(BRANCH), before, "砍在第 {k} 個：不推");
        assert_eq!(
            plain(got.saved.as_deref().unwrap(), &s),
            want,
            "砍在第 {k} 個"
        );
        assert_eq!(
            taken_back(&s, &got, "ai.txt").as_deref(),
            Some("AI 那份沒取回的\n"),
            "砍在第 {k} 個"
        );
    }
}
