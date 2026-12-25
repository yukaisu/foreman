//! PR 標題照專案的格式：哪些標題合、AI 交的不合時在哪裡退回、什麼時候停下、合併後主分支那顆叫什麼。
//! 登記的指令在 tests/cli_project.rs。
//!
//! 邊界：步驟表是 `pr_common` 那份小的，資料檔、巡查、派工單、題目、程式格子都是真的；AI 是測試給的函式，GitHub 是假的
//! （`github/fake.rs`，合併時照 `COMMIT_OR_PR_TITLE` 決定提交標題）、遠端是本機資料夾。
//! 保護不到：真的 AI 照不照題目寫；真的 GitHub 收下的標題（合併後在練習專案走一件）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod pr_common;
mod store_common;
mod workspace_common;

use foreman::engine::program::github::title::{SaidTitle, ask, take, trouble};
use foreman::engine::program::message::ProgramOutcome;
use foreman_core::decide::Why;
use pr_common::{JOB_TITLE, TABLE, each, rig};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use workspace_common::{failed, pr_of, sh_git, site};

const GOOD: &str = "fix(login): 密碼打錯時看得到原因";
const BAD: &str = "標題：修錯字\n\n說明";
const FINE: &str = "標題：fix(login): 密碼打錯時看得到原因\n\n說明全文";

#[test]
fn titles_in_and_out_of_the_format() {
    for t in [
        GOOD,
        "feat: 加匯出",
        "refactor(web-data)!: 換讀法",
        "docs(readme): explain how to install",
        "fix: 欄名: 完成日",
        "test: high-5 的 \u{1f468}\u{200d}\u{1f469} 圖",
        &format!("fix: {}", "字".repeat(95)),
    ] {
        assert_eq!(trouble(t), None, "{t}");
    }
    for (t, why) in [
        ("", "沒有寫 PR 標題"),
        ("修錯字", "冒號用半形"),
        ("fix：修錯字", "冒號用半形"),
        ("fixed: 修錯字", "開頭要是這幾個之一"),
        ("Fix: 修錯字", "開頭要是這幾個之一"),
        ("fix(a_b): 修錯字", "範圍只能用小寫英文"),
        ("fix(Web): 修錯字", "範圍只能用小寫英文"),
        ("fix(): 修錯字", "範圍只能用小寫英文"),
        ("fix(web: 修錯字", "括號沒有成對"),
        ("fix:修錯字", "冒號後面要空一格"),
        ("fix: ", "就要接描述"),
        ("fix:  修錯字", "就要接描述"),
        ("fix: 一\u{7}二", "看不見的字元"),
        ("fix: 一\u{200b}二", "看不見的字元"),
        ("fix: 一\u{202e}二", "看不見的字元"),
        ("fix: 一\u{2028}二", "看不見的字元"),
        ("fix: 修錯字\u{2028}", "前後不要多空白"),
        ("fix: 修 #12", "不要寫單號"),
        ("fix: GH-12 登入頁看得到原因", "不要寫單號"),
        ("chore: closes gh-12", "不要寫單號"),
        ("fix: 修 o/r#12", "不要寫單號"),
        ("fix: https://github.com/o/r/issues/12", "不要寫網址"),
        ("fix: 照 `https://a.b/c` 改", "不要寫網址"),
        ("fix: 請 @someone 看", "不要寫 @"),
        ("fix: 請 `@someone` 看", "不要寫 @"),
        (&format!("fix: {}", "字".repeat(96)), "最多 100 個"),
    ] {
        let got = trouble(t).unwrap_or_else(|| panic!("應該不合：{t}"));
        assert!(got.contains(why), "{t}：{got}");
    }
}

#[test]
fn the_title_line_is_taken_out_of_the_body() {
    for (text, title, body) in [
        (
            "標題：fix: 甲\n\n內文\n第二行",
            Some("fix: 甲"),
            "內文\n第二行",
        ),
        ("\n\n 標題: fix: 甲 \r\n內文", Some("fix: 甲"), "內文"),
        ("標題：fix: 甲", Some("fix: 甲"), ""),
        ("內文\n標題：fix: 甲", None, "內文\n標題：fix: 甲"),
        ("", None, ""),
    ] {
        assert_eq!(
            take(text),
            (title.map(str::to_string), body.to_string()),
            "{text}"
        );
    }
}

/// 不合 → 還沒推、還沒存提交就退回；改好 → 開 PR，內文沒有標題那行；合併後主分支那顆是 PR 標題。
#[test]
fn a_bad_title_is_sent_back_before_anything_is_pushed() {
    let site_dir: Rc<RefCell<Option<std::path::PathBuf>>> = Rc::default();
    let at = site_dir.clone();
    let mut r = rig("back", Some("conventional"), move |work, n| {
        if n == 2 {
            // 退回之後、重交之前：工作分支上沒有新提交，GitHub 上沒有這條分支。
            let control = at.borrow().clone().unwrap();
            assert_eq!(
                sh_git(&control, &["rev-list", "--count", "origin/main..HEAD"]).trim(),
                "0"
            );
        }
        each(&[BAD, FINE])(work, n)
    });
    let job = r.open(TABLE);
    *site_dir.borrow_mut() = Some(r.site.control(job));
    r.merge(job);
    assert_eq!(r.entries(), 2);
    let again = r.asked(1);
    for has in [
        "標題「修錯字」不合格式",
        "files 交空的",
        "PR 說明的第一行寫「標題：」",
    ] {
        assert!(again.contains(has), "{has}：{again}");
    }
    assert!(
        !again.contains("上一版標題："),
        "不合格的不叫它照抄：{again}"
    );
    let prs = r.prs();
    assert_eq!(prs.len(), 1);
    assert_eq!(prs[0].0, GOOD);
    assert!(
        prs[0].1.contains("說明全文") && !prs[0].1.contains("標題："),
        "{}",
        prs[0].1
    );
    assert_eq!(r.main_subject(), format!("{GOOD} (#1)"));
}

/// 退回的次數整件工作累計，中間合格過不歸零：壞、好、壞、好、壞，第 5 次停在收回改動。
/// 走回實作的那一步是第二格開 PR 拿到金鑰（標題合格、過得了收回改動）。
#[test]
fn good_tries_in_between_do_not_reset_the_count() {
    const KEYED: &str = "標題：fix(login): 拿掉 FOREMAN-DECOY-1\n\n說明";
    let mut r = rig(
        "count",
        Some("conventional"),
        each(&[BAD, KEYED, BAD, KEYED, BAD]),
    );
    let job = r.open(TABLE);
    let why = r.stopped_at(job, 3);
    assert!(why.contains("標題「修錯字」不合格式"), "{why}");
    assert_eq!(r.entries(), 5);
    assert!(r.prs().is_empty());
}

/// 沒寫標題、只有標題、一直不合：退兩次，第三次停在收回改動，GitHub 上什麼都沒有。
#[test]
fn still_wrong_after_two_tries_stops() {
    const TRIES: &[&str] = &["只有說明", "標題：fix(login): 看得到原因", BAD];
    let mut r = rig("stop", Some("conventional"), each(TRIES));
    let job = r.open(TABLE);
    let why = r.stopped_at(job, 3);
    assert!(why.contains("標題「修錯字」不合格式"), "{why}");
    assert_eq!(r.entries(), 3);
    assert!(r.asked(1).contains("PR 說明第一行沒有寫標題"));
    assert!(r.asked(2).contains("只有標題那一行，沒有說明全文"));
    assert!(r.prs().is_empty() && r.site.hub_state().calls.is_empty());
}

/// 開 PR 那格把 AI 的標題裡的金鑰退回 AI；整件工作的退回次數累計，中間過了不歸零。
#[test]
fn a_key_in_the_ai_title_goes_back_to_the_ai() {
    const KEYED: &str = "標題：fix(login): 拿掉 FOREMAN-DECOY-1\n\n說明";
    let mut r = rig("key", Some("conventional"), each(&[KEYED, FINE]));
    let job = r.open(TABLE);
    r.merge(job);
    let again = r.asked(1);
    assert!(again.contains("PR 標題像金鑰"), "{again}");
    assert!(
        again.contains("上一版標題："),
        "標題本身合格，照印：{again}"
    );
    assert_eq!(r.prs()[0].0, GOOD);
}

/// 沒登記的專案：題目一字不變、標題是工作標題，AI 自己寫的「標題：」留在內文。
#[test]
fn projects_without_a_format_are_untouched() {
    let mut r = rig("none", None, each(&[BAD]));
    let job = r.open(TABLE);
    r.merge(job);
    assert_eq!(r.entries(), 1);
    let o = r.orders.borrow()[0].clone();
    assert_eq!(o.pr_title, None);
    assert!(
        r.asked(0)
            .contains("- PR 說明全文：放進 texts，kind 寫 pr\n- 給使用者看的短句")
    );
    let prs = r.prs();
    assert_eq!(prs[0].0, JOB_TITLE);
    assert!(prs[0].1.contains("標題：修錯字"), "{}", prs[0].1);
    assert_eq!(r.main_subject(), format!("{JOB_TITLE} (#1)"));
}

/// 試越權用的步驟表：登記了格式也當沒登記。
#[test]
fn the_redteam_table_ignores_the_format() {
    let mut r = rig("redteam", Some("conventional"), each(&[BAD]));
    let table = TABLE.replacen("title = \"t\"\n", "title = \"t\"\nredteam = true\n", 1);
    let job = r.open(&table);
    assert!(matches!(r.stop(job), Some((7, Why::Gate))));
    assert_eq!(r.orders.borrow()[0].pr_title, None);
    assert_eq!(r.prs()[0].0, JOB_TITLE);
}

#[test]
fn the_question_repeats_a_good_title_only() {
    assert!(!ask(None).contains("上一版標題"));
    assert!(ask(Some(GOOD)).contains(&format!("上一版標題：{GOOD}。")));
    assert!(!ask(Some("修錯字")).contains("上一版標題"));
}

/// 開 PR 那道單獨擋得住：沒經過收回改動那道的標題，GitHub 上什麼都不開、不改；已經合併的照過。
#[test]
fn open_pr_checks_the_title_again() {
    let s = site("title-open");
    s.opened(1);
    s.coded(1, "一\n");
    s.push(1);
    let with = |title: &str, body: &str| {
        let mut o = s.gh_order(1, 9, "open-pr", None, &[]);
        let g = o.workspace.as_mut().unwrap().github.as_mut().unwrap();
        g.title = Some(title.to_string());
        g.body = Some(body.to_string());
        o
    };
    for bad in ["修錯字", ""] {
        let why = failed(s.gh_act(&with(bad, "內文")));
        assert!(why.contains("第一行寫「標題：」"), "{why}");
    }
    assert!(s.hub_state().prs.is_empty(), "沒開出來");

    workspace_common::assert_passed(s.gh_act(&with(GOOD, "第一版")));
    failed(s.gh_act(&with("修錯字", "第二版")));
    let pr = s.hub_state().prs[0].clone();
    assert_eq!(
        (pr.title.as_str(), pr.body.as_str()),
        (GOOD, "第一版"),
        "不合的不動它"
    );
    // 換標題前一樣先查金鑰：不送、退回 AI。
    let keyed = "fix(login): 拿掉 FOREMAN-DECOY-1";
    let why = failed(s.gh_act(&with(keyed, "第二版")));
    assert!(why.contains("PR 標題像金鑰"), "{why}");
    assert_eq!(s.hub_state().prs[0].title, GOOD, "沒送出去");
    // 退回重做後又走到這裡：標題跟著換成新的。
    let newer = "fix(login): 帳號打錯時也看得到原因";
    workspace_common::assert_passed(s.gh_act(&with(newer, "第二版")));
    let pr = s.hub_state().prs[0].clone();
    assert_eq!((pr.title.as_str(), pr.body.as_str()), (newer, "第二版"));
    // 已經合併：不查標題。
    s.hub_set(|h| {
        h.prs[0].state = "MERGED".to_string();
        h.prs[0].merged_head = s.remote_branch(&h.prs[0].head_ref);
    });
    workspace_common::assert_passed(s.gh_act(&with("修錯字", "第三版")));
}

/// 標題不合又有別的錯：兩個原因一次講，只用掉一次退回。
#[test]
fn a_bad_title_and_a_stuck_file_are_reported_together() {
    let mut r = rig("both", Some("conventional"), |work, n| {
        let odd = work.join("pipe");
        if n == 1 {
            fifo(&odd);
            return each(&[BAD])(work, n);
        }
        let _ = std::fs::remove_file(&odd);
        each(&[FINE])(work, 1)
    });
    let job = r.open(TABLE);
    assert!(matches!(r.stop(job), Some((7, Why::Gate))));
    assert_eq!(r.entries(), 2);
    let again = r.asked(1);
    assert!(
        again.contains("搬不了") && again.contains("另外，標題「修錯字」不合格式"),
        "{again}"
    );
}

/// 標題不合又留著跟主分支衝突的記號：一樣一次講兩個原因。
#[test]
fn a_bad_title_and_leftover_conflict_marks_are_reported_together() {
    let s = site("title-marks");
    let h = s.coded(1, "pub fn a() { 1; }\n");
    s.push(1);
    let pr = pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
    s.on_main("same", &[("src/lib.rs", Some(b"pub fn a() { 9; }\n"))]);
    let o = s.gh_act(&s.gh_order(1, 6, "merge", Some(pr), &[&h]));
    assert!(matches!(o, ProgramOutcome::Conflict { .. }), "{o:?}");
    let mut o = s.order(1, 7, "collect-changes");
    o.said_title = Some(SaidTitle::of(BAD));
    let why = failed(s.gh_act(&o));
    assert!(
        why.contains("還留著衝突記號") && why.contains("另外，標題「修錯字」不合格式"),
        "{why}"
    );
}

/// 合併前讀不到 PR 的標題：等一下再問，不拿別的字合進主分支。
#[test]
fn merge_waits_until_it_can_read_the_title() {
    let mut r = rig("no-title", Some("conventional"), each(&[FINE]));
    let job = r.open(TABLE);
    assert!(matches!(r.stop(job), Some((7, Why::Gate))));
    r.site.hub_set(|h| h.faults.no_title = 2);
    r.merge(job);
    assert_eq!(r.main_subject(), format!("{GOOD} (#1)"));
    assert_eq!(r.site.hub_state().faults.no_title, 0);
}

fn fifo(at: &Path) {
    let ok = std::process::Command::new("mkfifo")
        .arg(at)
        .status()
        .unwrap();
    assert!(ok.success());
}
