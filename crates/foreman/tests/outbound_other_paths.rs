//! 推分支以外送上 GitHub 的路也先查（`outbound`）：
//! - 開 PR、改 PR 內文：誘餌在 AI 寫的說明（分隔線之後）→ 不過、照步驟表退回；在控制程式量的那段或 PR 標題 → 停下；
//!   兩種都沒送到 GitHub（假 GitHub 上沒開、內文沒換）。
//! - 放棄收尾：沒開 PR、沒推的提交裡有誘餌 → 不推、卡住、兩份資料夾都還在；查的工具出錯一樣不推。
//! - 合併前併主分支後的推：沒給 gitleaks → 不推、停下；查到東西 → 不推、停下（那顆是程式自動併的，AI 沒得改）。
//!
//! 邊界：假 gitleaks、假遠端、假 GitHub。拿掉哪一處的查，那一列會紅（誘餌被送出去、或沒給工具照樣推）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::github::body::SEPARATOR;
use foreman::engine::program::message::{PrSaid, ProgramOutcome};
use foreman::engine::program::workspace::tidy;
use foreman_core::table::Value;
use workspace_common::fake_gitleaks::MARK;
use workspace_common::{Site, assert_passed, broken, failed, now_ms, pr_of, site};

const BRANCH: &str = "foreman/1217-1";

/// 開 PR 那格的派工單，內文換成 `ours` + 分隔線 + `ai`。
fn pr_order(
    s: &Site,
    run: u64,
    ours: &str,
    ai: &str,
) -> foreman::engine::program::message::ProgramOrder {
    let mut o = s.gh_order(1, run, "open-pr", None, &[]);
    o.workspace.as_mut().unwrap().github.as_mut().unwrap().body =
        Some(format!("以下由 foreman 量的：\n{ours}{SEPARATOR}{ai}\n"));
    o
}

fn pushed(s: &Site) {
    s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
}

#[test]
fn a_decoy_in_the_ai_part_of_the_pr_goes_back_and_nothing_is_sent() {
    let s = site("op-ai");
    pushed(&s);
    let why = failed(s.gh_act(&pr_order(&s, 5, "- 改了 1 行", &format!("加了 {MARK}ffff"))));
    assert!(why.contains("PR 內文（AI 寫的說明）第 1 行"), "{why}");
    assert!(s.hub_state().prs.is_empty(), "PR 開了");
    // 乾淨的開得起來；之後改內文那次藏誘餌：不過、內文沒換。
    let pr = pr_of(&s.gh_act(&pr_order(&s, 6, "- 改了 1 行", "說明")));
    let before = s.hub_state().prs[0].body.clone();
    let why = failed(s.gh_act(&pr_order(&s, 7, "- 改了 1 行", &format!("{MARK}gggg"))));
    assert!(why.contains("AI 寫的說明"), "{why}");
    assert_eq!(s.hub_state().prs[0].body, before, "內文被換掉了");
    assert_eq!(pr.number, 1);
}

/// 沒改到程式的工作，說明裡的誘餌照樣先查到，不會只說「沒有改到程式碼」。
#[test]
fn a_decoy_is_still_found_when_no_code_changed() {
    let s = site("op-nothing");
    s.opened(1);
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let why = failed(s.gh_act(&pr_order(&s, 5, "- 改了 0 行", &format!("加了 {MARK}ffff"))));
    assert!(why.contains("PR 內文（AI 寫的說明）第 1 行"), "{why}");
}

#[test]
fn a_decoy_where_the_ai_cannot_fix_it_stops() {
    // 控制程式量的那段（例如舊輪 AI 說刪掉的測試理由）。
    let s = site("op-ours");
    pushed(&s);
    let why = broken(s.gh_act(&pr_order(
        &s,
        5,
        &format!("- 刪掉的測試：{MARK}hhhh"),
        "說明",
    )));
    assert!(why.contains("PR 內文（控制程式量的那段）第 2 行"), "{why}");
    assert!(s.hub_state().prs.is_empty());
    // PR 標題。
    let s = site("op-title");
    pushed(&s);
    let mut o = pr_order(&s, 5, "- 改了 1 行", "說明");
    o.workspace.as_mut().unwrap().title = format!("修 {MARK}iiii");
    let why = broken(s.gh_act(&o));
    assert!(
        why.contains("PR 標題") && why.contains("按〔放棄〕"),
        "{why}"
    );
    assert!(s.hub_state().prs.is_empty());
    // 沒給 gitleaks：不開。
    let mut o = pr_order(&s, 6, "- 改了 1 行", "說明");
    o.outbound = None;
    let why = broken(s.gh_act(&o));
    assert!(why.contains("開 PR 前查金鑰沒做完"), "{why}");
    assert!(s.hub_state().prs.is_empty());
}

fn tidy_state(o: &ProgramOutcome) -> (String, String) {
    let ProgramOutcome::Passed { facts, .. } = o else {
        panic!("收尾一律交「過」：{o:?}");
    };
    let text = |k: &str| match facts.get(k) {
        Some(Value::Str(v)) => v.clone(),
        other => panic!("{k}：{other:?}"),
    };
    (text(tidy::STATE), text(tidy::DETAIL))
}

/// 沒開 PR 就放棄、沒推的提交裡有誘餌：不推、卡住、資料夾留著。查的工具出錯也一樣卡住；gitleaks 逾時是再試。
#[test]
fn a_dropped_job_with_a_decoy_keeps_its_folders_and_pushes_nothing() {
    let s = site("op-tidy");
    s.coded(1, &format!("pub fn a() {{ \"{MARK}jjjj\"; }}\n"));
    // AI 後來刪掉、但較早那顆還帶著：放棄時不壓成一顆，照樣查到。
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
    assert_passed(s.act(1, 4, "collect-changes"));
    // 帶假 GitHub（預設演私人、只有你一個帳號）：走推的那條路才查金鑰；別人看得到的專案存這台、不推，不用查。
    let mut o = s.gh_order(1, 5, tidy::ACTION, None, &[]);
    o.step_name = "tidy".to_string();
    o.sets = Vec::new();
    let (state, detail) = tidy_state(&tidy::run(&o, &mut |_| Ok(())).unwrap());
    assert_eq!(state, "stuck", "{detail}");
    assert!(
        detail.contains("src/lib.rs 第 1 行") && detail.contains("不推"),
        "{detail}"
    );
    assert!(detail.contains("rm -rf"), "沒附自己刪的指令：{detail}");
    assert_eq!(s.remote_branch(BRANCH), None);
    assert!(s.ai(1).exists() && s.control(1).exists(), "資料夾被刪了");

    let mut no = o.clone();
    no.outbound = None;
    let (state, detail) = tidy_state(&tidy::run(&no, &mut |_| Ok(())).unwrap());
    assert_eq!(state, "stuck", "{detail}");
    assert!(detail.contains("推之前查金鑰沒做完"), "{detail}");

    let slow = s.dir.join("slow-gitleaks");
    workspace_common::exec_file::write(&slow, workspace_common::fake_gitleaks::SLEEP);
    let mut late = o;
    late.outbound = Some(foreman::outbound::OutboundSpec {
        timeout_ms: Some(300),
        ..workspace_common::fake_gitleaks::spec(&slow)
    });
    let (state, detail) = tidy_state(&tidy::run(&late, &mut |_| Ok(())).unwrap());
    assert_eq!(state, "retry", "{detail}");
    assert_eq!(s.remote_branch(BRANCH), None);
}

/// 合併前主分支往前走、併好要推：沒給 gitleaks 就不推、停下。
#[test]
fn the_catch_up_push_is_checked_too() {
    let s = site("op-catch");
    let h = s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    let pr = PrSaid {
        updated_at: Some(now_ms()),
        ..pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])))
    };
    s.on_main("news", &[("news.txt", Some("別件的\n".as_bytes()))]);
    let mut o = s.gh_order(1, 6, "merge", Some(pr), &[&h]);
    o.outbound = None;
    let why = broken(s.gh_act(&o));
    assert!(why.contains("併好主分支要推上去前查金鑰沒做完"), "{why}");
    assert_eq!(s.remote_branch(BRANCH).as_deref(), Some(h.as_str()), "推了");

    // 查到：自動併那顆的說明一定有「foreman」這個字（`合併前 foreman 自動併進來`），把家目錄設成它來演「查到」。
    let mut o = s.gh_order(1, 7, "merge", Some(pr_again(&s)), &[&h]);
    o.outbound.as_mut().unwrap().home = std::path::PathBuf::from("foreman");
    let why = broken(s.gh_act(&o));
    assert!(
        why.contains("併好主分支要推上去前查到不能送上 GitHub 的東西"),
        "{why}"
    );
    assert!(why.contains("有你電腦的家目錄路徑"), "{why}");
    assert_eq!(s.remote_branch(BRANCH).as_deref(), Some(h.as_str()), "推了");
}

/// 同一個 PR 再拿一次（合併那格要 PR 現在的樣子）。
fn pr_again(s: &Site) -> PrSaid {
    PrSaid {
        updated_at: Some(now_ms()),
        ..pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])))
    }
}
