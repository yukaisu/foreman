//! 工人與完成條件：題目接上鎖住的原文與要交什麼；逐條判的格子抄的原文跟派工單帶的逐字比，抄錯接回同一段對話
//! 補正一輪（跟改檔清單對不上那種合在同一輪），還錯算沒做完；控制程式只轉派工單要求的欄位。
//!
//! 邊界：AI 是一小段 `/bin/sh`（照題目是不是補正那一句決定演哪一輪，同 `worker_compare.rs`），派工單是測試手寫的，
//! 工人程式、檔都是真的。不取回改動、不對改檔清單（那一套在 `worker_compare.rs`）。
//! 「控制程式只轉要求的」直接叫 `watch::event_of`。
//! 保護不到：控制程式從資料檔填派工單（`watch.rs` 的 `order`，靠 `job_criteria.rs` 與本機真跑）；
//! Claude Code 交的表格長相（`worker_claude.rs`、`claude_real.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::worker::message::{
    Finish, Order, OrderCriteria, Outcome, SaidCheck, read_finish, write_order,
};
use foreman::worker::quote::check_quotes;
use foreman::worker::watch::event_of;
use foreman_core::criteria::{Report, Verdict};
use foreman_core::decide::Event;
use std::path::{Path, PathBuf};
use worker_common::{order, run_worker, sh, temp_dir};

/// 補正那一輪的題目裡一定有的字（工人寫的）。
const FIX_WORDS: &str = "抄的完成條件跟原文不同";

fn items() -> Vec<String> {
    vec![
        "a.txt 的內容是 alpha".to_string(),
        "讀這份檔的人看了會覺得滿意，不用再問。".to_string(),
    ]
}

/// 照 `quotes` 抄、每條填 `verdict` 的結果行。
fn passed_with(quotes: &[&str], verdict: &str) -> String {
    let checks: Vec<String> = quotes
        .iter()
        .map(|q| format!(r#"{{"quote":"{q}","verdict":"{verdict}","evidence":"看了檔"}}"#))
        .collect();
    format!(
        r#"{{"type":"result","outcome":{{"kind":"passed"}},"criteria_check":[{}]}}"#,
        checks.join(",")
    )
}

/// 執行資料夾與派工單：逐條判的格子、帶第 3 版條件。第一輪演 `first`、補正那一輪演 `fix`；
/// 每一輪收到的題目存成 `prompt-1`、`prompt-2`。
fn case(name: &str, first: &str, fix: &str) -> (PathBuf, Order) {
    let dir = temp_dir(&format!("criteria-{name}"));
    let p = dir.display();
    let script = format!(
        r#"P='{p}'; printf '{{"type":"session","id":"%s"}}\n' "$1"; IFS= read -r line;
case "$line" in
  *{FIX_WORDS}*) printf '%s' "$line" > "$P/prompt-2"; {fix} ;;
  *) printf '%s' "$line" > "$P/prompt-1"; {first} ;;
esac"#
    );
    let mut o = order("請審查", sh(&script));
    o.ai.cwd = Some(dir.clone());
    o.criteria = Some(OrderCriteria {
        version: 3,
        items: items(),
    });
    o.checks_criteria = true;
    write_order(&dir, &o).unwrap();
    (dir, o)
}

/// 印 `result`，等輸入被關才結束。
fn say(result: &str) -> String {
    format!("echo '{result}'; cat > /dev/null")
}

fn finish(dir: &Path) -> Finish {
    read_finish(dir).unwrap().unwrap()
}

fn prompt(dir: &Path, round: u32) -> String {
    std::fs::read_to_string(dir.join(format!("prompt-{round}"))).unwrap_or_default()
}

#[test]
fn correct_quotes_pass_in_one_round_and_the_prompt_has_the_text() {
    let quotes = [
        "a.txt 的內容是 alpha",
        "讀這份檔的人看了會覺得滿意，不用再問。",
    ];
    let (dir, _) = case("ok", &say(&passed_with(&quotes, "met")), "exit 9");
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = finish(&dir);
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert_eq!(f.criteria_version, Some(3));
    assert_eq!(f.criteria_check.as_ref().map(Vec::len), Some(2));
    assert!(f.quote_first_gaps.is_empty());
    let p1 = prompt(&dir, 1);
    assert!(p1.contains("核准時鎖住的第 3 版，原文"), "{p1}");
    assert!(
        p1.contains("2. 讀這份檔的人看了會覺得滿意，不用再問。"),
        "{p1}"
    );
    assert!(p1.contains("criteria_check 要照順序逐條寫"), "{p1}");
    assert_eq!(prompt(&dir, 2), "", "對上了還補正");
}

#[test]
fn a_changed_punctuation_mark_gets_one_fix_round() {
    // 全形句號換成半形、逗號換成半形：算不同，接回對話補正；補正後對上算過。
    let wrong = [
        "a.txt 的內容是 alpha",
        "讀這份檔的人看了會覺得滿意,不用再問.",
    ];
    let right = [
        "a.txt 的內容是 alpha",
        "讀這份檔的人看了會覺得滿意，不用再問。",
    ];
    let (dir, _) = case(
        "fixed",
        &say(&passed_with(&wrong, "met")),
        &say(&passed_with(&right, "met")),
    );
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = finish(&dir);
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert_eq!(f.quote_first_gaps.len(), 1, "{:?}", f.quote_first_gaps);
    assert!(f.quote_first_gaps[0].starts_with("第 2 條跟原文不同"));
    let p2 = prompt(&dir, 2);
    assert!(p2.contains("（1 處）"), "{p2}");
    assert!(
        p2.contains("你抄的是「讀這份檔的人看了會覺得滿意,不用再問.」"),
        "{p2}"
    );
}

#[test]
fn still_wrong_after_the_fix_round_is_broken() {
    let wrong = ["a.txt 的內容是 alpha"];
    let (dir, _) = case(
        "still",
        &say(&passed_with(&wrong, "met")),
        &say(&passed_with(&wrong, "met")),
    );
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let Outcome::Broken { reason } = finish(&dir).outcome else {
        panic!("該是沒做完");
    };
    assert!(
        reason.starts_with("補正後還是抄的完成條件跟原文不同（1 處）"),
        "{reason}"
    );
    assert!(reason.contains("少了第 2 條"), "{reason}");
}

#[test]
fn blanks_at_both_ends_do_not_count() {
    let quotes = [
        "  a.txt 的內容是 alpha",
        "讀這份檔的人看了會覺得滿意，不用再問。\u{3000}",
    ];
    let (dir, _) = case("blank", &say(&passed_with(&quotes, "cant_tell")), "exit 9");
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(matches!(finish(&dir).outcome, Outcome::Passed { .. }));
    assert_eq!(prompt(&dir, 2), "");
}

#[test]
fn quote_rules_each_have_a_line() {
    let said = |qs: &[&str]| -> Vec<SaidCheck> {
        qs.iter()
            .map(|q| SaidCheck {
                quote: q.to_string(),
                verdict: Verdict::Met,
                evidence: String::new(),
            })
            .collect()
    };
    let it = items();
    assert!(check_quotes(&it, Some(&said(&[&it[0], &it[1]]))).is_empty());
    assert_eq!(
        check_quotes(&it, None),
        ["沒交逐條結果 criteria_check（完成條件有 2 條）"]
    );
    assert_eq!(check_quotes(&it, Some(&said(&[&it[0]]))), ["少了第 2 條"]);
    let three = said(&[&it[0], &it[1], "多的"]);
    assert_eq!(check_quotes(&it, Some(&three)), ["多了第 3 條「多的」"]);
    let gaps = check_quotes(&it, Some(&said(&["a.txt 的內容是 Alpha", &it[1]])));
    assert_eq!(
        gaps,
        ["第 1 條跟原文不同：原文「a.txt 的內容是 alpha」，你抄的是「a.txt 的內容是 Alpha」"]
    );
}

#[test]
fn giving_step_prompt_asks_for_criteria_and_the_result_keeps_them() {
    let dir = temp_dir("criteria-give");
    let line = r#"{"type":"result","outcome":{"kind":"passed"},"criteria":["甲做到了"]}"#;
    let script = format!(
        r#"printf '{{"type":"session","id":"%s"}}\n' "$1"; IFS= read -r line; printf '%s' "$line" > '{}/prompt-1'; {}"#,
        dir.display(),
        say(line)
    );
    let mut o = order("寫計畫", sh(&script));
    o.ai.cwd = Some(dir.clone());
    o.gives_criteria = true;
    write_order(&dir, &o).unwrap();
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(prompt(&dir, 1).contains("交結果時在 criteria 逐條寫怎樣算做完"));
    assert_eq!(
        finish(&dir).criteria_said,
        Some(vec!["甲做到了".to_string()])
    );
}

/// 控制程式收結果：只轉派工單要求的。寫程式那格（不交、不判）多交了逐條結果與條件，照常過、報告是空的。
#[test]
fn only_what_the_order_asked_for_is_passed_on() {
    let checks = vec![SaidCheck {
        quote: "甲".to_string(),
        verdict: Verdict::NotMet,
        evidence: "沒做".to_string(),
    }];
    let f = Finish {
        format: 1,
        run: Some(2),
        outcome: Outcome::Passed { children: None },
        conversation_id: None,
        ai_error: None,
        api_key_source: None,
        result_line_at: None,
        files_said: None,
        files_check: None,
        criteria_said: Some(vec!["放寬".to_string()]),
        criteria_check: Some(checks),
        criteria_version: Some(1),
        quote_first_gaps: Vec::new(),
    };
    let report = |o: &Order| match event_of(2, f.clone(), Some(o)) {
        Event::Passed { report, .. } => report,
        other => panic!("{other:?}"),
    };
    let plain = order("寫程式", sh("true"));
    assert_eq!(report(&plain), Report::default(), "多交的轉進去了");
    let mut give = plain.clone();
    give.gives_criteria = true;
    assert_eq!(report(&give).criteria, Some(vec!["放寬".to_string()]));
    assert!(report(&give).judged.is_none());
    // 逐條判、但派工單沒帶鎖住的條件（還沒鎖）：不轉。
    let mut check = plain.clone();
    check.checks_criteria = true;
    assert!(report(&check).judged.is_none());
    check.criteria = Some(OrderCriteria {
        version: 1,
        items: vec!["甲".to_string()],
    });
    let judged = report(&check).judged.expect("該轉逐條結果");
    assert_eq!(
        (judged.version, judged.checks[0].verdict),
        (1, Verdict::NotMet)
    );
    // 讀不到派工單：當成沒要求。
    assert!(matches!(
        event_of(2, f.clone(), None),
        Event::Passed { report, .. } if report == Report::default()
    ));
}
