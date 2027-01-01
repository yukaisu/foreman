//! 工人與完成條件：題目接上鎖住的原文與要交什麼；逐條判的格子抄的原文跟派工單帶的逐字比，抄錯接回同一段對話
//! 補正一輪（跟改檔清單對不上那種合在同一輪），還錯算沒做完；證據是空的、說跑過卻沒跑過也用那一輪請它補，
//! 補不好的「達到」變成看不出來；標了只差檢查結果、標記站不住的也用那一輪；交接沿用程式查到的證據；控制程式只轉派工單要求的欄位。
//!
//! 邊界：AI 是一小段 `/bin/sh`（照題目是不是補正那一句決定演哪一輪，同 `worker_compare.rs`），派工單是測試手寫的，
//! 工人程式、檔都是真的。取回改動、對改檔清單只測跟完成條件一起發生的（那一套在 `worker_compare.rs`）。
//! 「控制程式只轉要求的」直接叫 `watch::event_of`。
//! 保護不到：控制程式從資料檔填派工單（`watch.rs` 的 `order`，靠 `job_criteria.rs` 與本機真跑）；
//! Claude Code 交的表格長相（`worker_claude.rs`、`claude_real.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::guard::{ASKS_FILE, GuardSpec, places};
use foreman::store::said::Said;
use foreman::worker::message::{
    AnsweredByChecks, ChatLine, CollectKind, Finish, FormSaid, OnlyChecks, Order, OrderCriteria,
    Outcome, SaidCheck, Verdict as FilesVerdict, chat_uuid, read_finish, write_order, write_say,
};
use foreman::worker::quote::check_quotes;
use foreman::worker::run::prompt_text;
use foreman::worker::watch::event_of;
use foreman_core::criteria::{ByChecks, Report, Verdict};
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
    let o = case_in(&dir, &dir, first, fix);
    (dir, o)
}

/// 在執行資料夾 `dir` 寫派工單，AI 的工作資料夾是 `work`。
fn case_in(dir: &Path, work: &Path, first: &str, fix: &str) -> Order {
    let p = dir.display();
    let script = format!(
        r#"P='{p}'; printf '{{"type":"session","id":"%s"}}\n' "$1"; IFS= read -r line;
case "$line" in
  *{FIX_WORDS}*) printf '%s' "$line" > "$P/prompt-2"; {fix} ;;
  *) printf '%s' "$line" > "$P/prompt-1"; {first} ;;
esac"#
    );
    let mut o = order("請審查", sh(&script));
    o.ai.cwd = Some(work.to_path_buf());
    o.criteria = Some(OrderCriteria {
        version: 3,
        items: items(),
    });
    o.checks_criteria = true;
    write_order(dir, &o).unwrap();
    o
}

/// 同 `case`，但要取回改動、對改檔清單：執行資料夾與 AI 的工作資料夾分開放（不能互相包住）。
fn case_files(name: &str, first: &str, fix: &str) -> (PathBuf, Order) {
    let top = temp_dir(&format!("criteria-{name}"));
    let (dir, work) = (top.join("runs").join("j7-r2"), top.join("work"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    let mut o = case_in(&dir, &work, first, fix);
    o.collect = CollectKind::Copy;
    o.check_files = true;
    write_order(&dir, &o).unwrap();
    (dir, o)
}

/// 過、照 `quotes` 抄、改檔清單是 `files`（JSON 陣列原文）的結果行。
fn passed_files(quotes: &[&str], files: &str) -> String {
    let line = passed_with(quotes, "met");
    line.replacen(
        r#""outcome":{"kind":"passed"}"#,
        &format!(
            r#""outcome":{{"kind":"passed"}},"files_said":{{"did":"改了檔","files":{files}}}"#
        ),
        1,
    )
}

const RIGHT: [&str; 2] = [
    "a.txt 的內容是 alpha",
    "讀這份檔的人看了會覺得滿意，不用再問。",
];
const WRONG: [&str; 2] = [
    "a.txt 的內容是 alpha",
    "讀這份檔的人看了會覺得滿意,不用再問。",
];
const LIST_A: &str = r#"[{"path":"a.txt","change":"added"}]"#;
const LIST_AB: &str = r#"[{"path":"a.txt","change":"added"},{"path":"b.txt","change":"added"}]"#;

/// 印 `result`，等輸入被關才結束。
fn say(result: &str) -> String {
    format!("echo '{result}'; cat > /dev/null")
}

fn finish(dir: &Path) -> Finish {
    read_finish(dir).unwrap().unwrap()
}

/// 第 2 次執行說過、什麼都沒交的結果。
fn bare() -> Finish {
    Finish {
        model: None,
        model_asked: None,
        format: 1,
        run: Some(2),
        outcome: Outcome::Passed { children: None },
        conversation_id: None,
        ai_error: None,
        api_key_source: None,
        result_line_at: None,
        files_said: None,
        files_check: None,
        criteria_said: None,
        criteria_check: None,
        criteria_version: None,
        quote_first_gaps: Vec::new(),
        form: None,
        account: None,
        compactions: 0,
        no_model_rules: false,
        quota: None,
        mockup_files: Vec::new(),
        to_user: Vec::new(),
        prevent: None,
        changed: None,
        compared: false,
        again: Vec::new(),
        unreadable: false,
    }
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

/// 逐條結果交對了、只少交剩下的事：補正那一輪的題目叫它「已經交過的不用再交」，只補剩下的事就算數。
#[test]
fn what_was_judged_survives_when_only_the_leftovers_were_missing() {
    let fix = r#"{"type":"result","outcome":{"kind":"passed"},"form":{"leftovers":[]}}"#;
    let (dir, mut o) = case("short", &say(&passed_with(&RIGHT, "met")), &say(fix));
    o.gives = vec!["leftovers".to_string()];
    o.ai.argv[2] = o.ai.argv[2].replace(FIX_WORDS, "已經交過、沒列在上面的不用再交");
    write_order(&dir, &o).unwrap();
    let ran = run_worker(&dir);
    let f = finish(&dir);
    let passed = matches!(f.outcome, Outcome::Passed { .. });
    assert!(passed, "{:?}（{}）", f.outcome, ran.stderr);
    assert_eq!(f.criteria_check.map(|c| c.len()), Some(2));
    assert_eq!(f.form.unwrap().leftovers, Some(Vec::new()));
}

/// 判了沒達到或看不出來、剩下的事卻交空的：請它補一次，補了就過，還是空的就停在這格；都達到的交空的照過。
#[test]
fn an_unmet_condition_cannot_come_with_an_empty_list() {
    let empty = r#"{"leftovers":[]}"#;
    let one = r#"{"leftovers":[{"what":"第二條沒達到","why":"會看錯","kind":"you","kind_why":"要選","advice":"照畫面改"}]}"#;
    let judged = |verdict: &str, form: &str| {
        let line = passed_with(&RIGHT, verdict);
        say(&format!(
            "{},\"form\":{form}}}",
            line.strip_suffix('}').unwrap()
        ))
    };
    // 最後兩種：沒叫它逐條判（小修的交接）、條件還沒鎖，多交了判定不管。
    for (name, verdict, again, passes, asked) in [
        ("empty-not-met", "not_met", one, true, true),
        ("empty-cant-tell", "cant_tell", empty, false, true),
        ("empty-met", "met", empty, true, true),
        ("empty-not-asked", "cant_tell", empty, true, false),
        ("empty-not-locked", "cant_tell", empty, true, true),
    ] {
        let fix = format!(r#"{{"type":"result","outcome":{{"kind":"passed"}},"form":{again}}}"#);
        let (dir, mut o) = case(name, &judged(verdict, empty), &say(&fix));
        o.gives = vec!["leftovers".to_string()];
        o.checks_criteria = asked;
        if name == "empty-not-locked" {
            o.criteria = None;
        }
        o.ai.argv[2] = o.ai.argv[2].replace(FIX_WORDS, "每一條各列成一件");
        write_order(&dir, &o).unwrap();
        let ran = run_worker(&dir);
        let f = finish(&dir);
        let passed = matches!(f.outcome, Outcome::Passed { .. });
        assert_eq!(passed, passes, "{name}：{:?}（{}）", f.outcome, ran.stderr);
        let once = verdict == "met" || !asked || o.criteria.is_none();
        assert_eq!(prompt(&dir, 2).is_empty(), once, "{name}");
        assert_eq!(f.criteria_check.map(|c| c.len()), Some(2), "{name}");
    }
}

#[test]
fn quote_rules_each_have_a_line() {
    let said = |qs: &[&str]| -> Vec<SaidCheck> {
        qs.iter()
            .map(|q| SaidCheck {
                quote: q.to_string(),
                verdict: Verdict::Met,
                evidence: String::new(),
                only_checks: None,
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

/// 交的完成條件寫了提交編號：在同一段對話請 AI 改一次，改好用新的那份；改完還有照收、不停下（編號可能本來就是要講的）。
/// 沒寫編號、照抄鎖住那版的（使用者核准過的字）、這一格不交條件的，不多問這一輪；鎖住之後新寫的照樣問。
#[test]
fn a_commit_id_in_the_criteria_gets_one_rewrite_and_never_stops_the_job() {
    let pinned = "跑 git diff --stat 442b2a8，只列出 a.txt";
    let clean = "這件工作的改動只有 a.txt 一個檔";
    let line = |item: &str| {
        say(&format!(
            r#"{{"type":"result","outcome":{{"kind":"passed"}},"criteria":["甲做到了","{item}"]}}"#
        ))
    };
    for (name, first, fix, gives, locked, asked, kept) in [
        ("rewritten", pinned, clean, true, false, true, clean),
        ("kept", pinned, pinned, true, false, true, pinned),
        ("clean", clean, "沒人問", true, false, false, clean),
        ("locked-new", pinned, clean, true, true, true, clean),
        ("locked-copied", pinned, "沒人問", true, true, false, pinned),
        ("not-giving", pinned, "沒人問", false, false, false, pinned),
    ] {
        let (dir, mut o) = case(&format!("pinned-{name}"), &line(first), &line(fix));
        o.ai.argv[2] = o.ai.argv[2].replace(FIX_WORDS, "你交的完成條件寫了提交編號");
        o.gives_criteria = gives;
        o.checks_criteria = false;
        if !locked {
            o.criteria = None;
        } else if name == "locked-copied" {
            o.criteria.as_mut().unwrap().items[1] = pinned.to_string();
        }
        write_order(&dir, &o).unwrap();
        let ran = run_worker(&dir);
        let f = finish(&dir);
        let passed = matches!(f.outcome, Outcome::Passed { .. });
        assert!(passed, "{name}：{:?}（{}）", f.outcome, ran.stderr);
        assert_eq!(f.criteria_said.unwrap()[1], kept, "{name}");
        let p2 = prompt(&dir, 2);
        assert_eq!(!p2.is_empty(), asked, "{name}：{p2}");
        assert_eq!(f.again.len(), usize::from(asked), "{name}：{:?}", f.again);
        if asked {
            assert!(p2.contains("第 2 條的 442b2a8"), "{name}：{p2}");
            assert!(p2.contains("全文整份重交"), "{name}：{p2}");
            assert!(f.again[0].contains("第 2 條的 442b2a8"), "{:?}", f.again);
        }
    }
}

/// 只為了提交編號多問的那一輪沒交好（沒交就結束、條件形狀不對、交空的、其中一條只有空白、漏交、改檔清單沒交或列錯）：用第一輪那份，照樣過。
/// AI 改口說不過的，照它說的走；那一輪真的動了檔的，停下。
#[test]
fn a_failed_rewrite_falls_back_to_the_first_answer() {
    let line = |rest: &str| {
        format!(
            r#"{{"type":"result","outcome":{{"kind":"passed"}},"files_said":{{"did":"讀了","files":[]}}{rest}}}"#
        )
    };
    let first = line(r#","criteria":["甲做到了","跑 git diff --stat 442b2a8"]"#);
    let no_files =
        r#"{"type":"result","outcome":{"kind":"passed"},"criteria":["甲做到了","乙做到了"]}"#;
    let wrong_list = r#"{"type":"result","outcome":{"kind":"passed"},"files_said":{"did":"讀了","files":[{"path":"plan.md","change":"added"}]},"criteria":["甲做到了","乙做到了"]}"#;
    let failed = r#"{"type":"result","outcome":{"kind":"failed","reason":"方向做不出來"}}"#;
    for (name, fix, passes) in [
        ("gone", "exit 0".to_string(), true),
        ("bad-shape", say(&line(r#","criteria":"甲做到了""#)), true),
        ("empty", say(&line(r#","criteria":[]"#)), true),
        // 條數一樣、其中一條只有空白
        ("blank", say(&line(r#","criteria":["甲做到了"," "]"#)), true),
        ("fewer", say(&line(r#","criteria":["甲做到了"]"#)), true),
        ("no-files", say(no_files), true),
        // 條件改好了，清單多列一個沒動過的檔：只是列錯，不停下
        ("wrong-list", say(wrong_list), true),
        ("failed", say(failed), false),
        // 多問那一輪動了檔又沒交好：第一輪的清單蓋不住，照樣停下
        ("gone-edited", "echo b > b.txt; exit 0".to_string(), false),
        (
            "fewer-edited",
            format!(
                "echo b > b.txt; {}",
                say(&line(r#","criteria":["甲做到了"]"#))
            ),
            false,
        ),
    ] {
        let (dir, mut o) = case_files(&format!("rewrite-{name}"), &say(&first), &fix);
        o.ai.argv[2] = o.ai.argv[2].replace(FIX_WORDS, "你交的完成條件寫了提交編號");
        o.gives_criteria = true;
        o.checks_criteria = false;
        o.criteria = None;
        write_order(&dir, &o).unwrap();
        let ran = run_worker(&dir);
        let f = finish(&dir);
        assert!(!prompt(&dir, 2).is_empty(), "{name} 沒有多問");
        let passed = matches!(f.outcome, Outcome::Passed { .. });
        assert_eq!(passed, passes, "{name}：{:?}（{}）", f.outcome, ran.stderr);
        if passes {
            let kept = f.criteria_said.unwrap();
            assert_eq!(kept, ["甲做到了", "跑 git diff --stat 442b2a8"], "{name}");
            // 查得出是 AI 堅持不改，還是那一輪沒交好被丟掉
            let last = f.again.last().unwrap();
            assert!(last.contains("用改寫之前那份"), "{name}：{:?}", f.again);
        }
    }
}

/// 改寫那一輪條數變少、卻不能換回第一輪的兩種：AI 讀到你剛說的話才拿掉一條（換回就沒人照你的話做）；第一輪那份本來就不合格。
/// 同一條裡重複的編號只列一次。
#[test]
fn fewer_criteria_are_kept_when_you_asked_or_the_first_were_unusable() {
    let line = |criteria: &str| {
        format!(r#"{{"type":"result","outcome":{{"kind":"passed"}},"criteria":{criteria}}}"#)
    };
    let pinned = "從 442b2a8 到 4cc6d57，git diff 442b2a8 4cc6d57";
    let two = line(&format!(r#"["甲做到了","{pinned}"]"#));
    let blank = line(&format!(r#"["甲做到了"," ","{pinned}"]"#));
    // 你那句在改寫那一輪才到：AI 讀到、回報讀到，再交少一條的。
    let hear = format!(
        r#"mv "$P/later/say" "$P/say"; IFS= read -r l2; echo '{{"type":"heard","id":"{}"}}'; "#,
        chat_uuid(5)
    );
    let fixed = say(&line(r#"["甲做到了"]"#));
    for (name, first, fix) in [
        ("you-asked", two, format!("{hear}{fixed}")),
        ("unusable", blank, fixed),
    ] {
        let (dir, mut o) = case(&format!("fewer-{name}"), &say(&first), &fix);
        o.ai.argv[2] = o.ai.argv[2].replace(FIX_WORDS, "你交的完成條件寫了提交編號");
        o.gives_criteria = true;
        o.checks_criteria = false;
        o.criteria = None;
        write_order(&dir, &o).unwrap();
        let word = ChatLine {
            id: 5,
            text: "第 2 條不要了".to_string(),
            at: 1,
        };
        std::fs::create_dir_all(dir.join("later")).unwrap();
        write_say(&dir.join("later"), &word).unwrap();
        let ran = run_worker(&dir);
        let f = finish(&dir);
        let passed = matches!(f.outcome, Outcome::Passed { .. });
        assert!(passed, "{name}：{:?}（{}）", f.outcome, ran.stderr);
        assert_eq!(f.criteria_said.unwrap(), ["甲做到了"], "{name}");
        assert_eq!(f.again.len(), 1, "{name}：{:?}", f.again);
        assert!(
            f.again[0].ends_with("條的 442b2a8、4cc6d57"),
            "{:?}",
            f.again
        );
    }
}

/// 控制程式收結果：只轉派工單要求的。寫程式那格（不交、不判）多交了逐條結果與條件，照常過、報告是空的。
#[test]
fn only_what_the_order_asked_for_is_passed_on() {
    let checks = vec![SaidCheck {
        quote: "甲".to_string(),
        verdict: Verdict::NotMet,
        evidence: "沒做".to_string(),
        only_checks: None,
    }];
    let f = Finish {
        criteria_said: Some(vec!["放寬".to_string()]),
        criteria_check: Some(checks),
        criteria_version: Some(1),
        ..bare()
    };
    let report = |o: &Order| match event_of(2, f.clone(), Some(o)).0 {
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
    let mut check = plain;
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
        event_of(2, f.clone(), None).0,
        Event::Passed { report, .. } if report == Report::default()
    ));
}

/// AI 說不過的那次也轉逐條結果（查得到它判哪條沒過）；抄的跟條件對不上時整份不轉，判定會配到別條；沒要它判的不轉。
#[test]
fn a_refusal_carries_its_verdicts_only_when_the_quotes_match() {
    let kept = |quotes: &[&str], asked: bool| {
        let line = |q: &&str| SaidCheck {
            quote: (*q).to_string(),
            verdict: Verdict::NotMet,
            evidence: "沒做".to_string(),
            only_checks: None,
        };
        let f = Finish {
            outcome: Outcome::Failed {
                reason: "少一條".to_string(),
            },
            criteria_check: Some(quotes.iter().map(line).collect()),
            criteria_version: Some(1),
            ..bare()
        };
        let mut o = order("審", sh("true"));
        o.checks_criteria = asked;
        o.criteria = Some(OrderCriteria {
            version: 1,
            items: vec!["甲".to_string(), "乙".to_string()],
        });
        match event_of(2, f, Some(&o)) {
            (Event::Failed { .. }, Some(Said::Gave(g))) => g.judged.map(|j| j.checks.len()),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(kept(&["甲", "乙"], true), Some(2));
    assert_eq!(kept(&["乙", "甲"], true), None, "順序對不上");
    assert_eq!(kept(&["甲"], true), None, "少一條");
    assert_eq!(kept(&["甲", "乙"], false), None, "沒要它判");
}

/// 「要不要先給你看」：交審查的格子不管過或不過都留（審了說不過的那一輪說要看，也算數）；別的格子多交的不留。
#[test]
fn whether_to_look_first_is_kept_only_from_a_review() {
    let passed = Outcome::Passed { children: None };
    let failed = Outcome::Failed {
        reason: "少一條".to_string(),
    };
    let asks = "合併前要不要先給使用者看（放進 `summary` 的 `look_first`）";
    for (gives, prompt, outcome, kept) in [
        ("review", asks, passed.clone(), true),
        ("review", asks, failed, true),
        ("pr", asks, passed.clone(), false),
        // 換版前開的工作：題目沒問，表格上卻有這一欄。
        ("review", "審程式", passed, false),
    ] {
        let mut o = order("審", sh("true"));
        o.prompt = prompt.to_string();
        o.gives = vec![gives.to_string()];
        let form = serde_json::json!({"summary": {"look_first": "改到登入"}});
        let (form, bad) = FormSaid::read(Some(&form));
        assert!(bad.is_empty(), "{bad:?}");
        let finish = Finish {
            outcome,
            form: Some(form),
            ..bare()
        };
        let Some(Said::Gave(gave)) = event_of(2, finish, Some(&o)).1 else {
            panic!("沒帶要存的");
        };
        let want: Vec<(String, serde_json::Value)> = match kept {
            true => vec![("look_first".to_string(), "改到登入".into())],
            false => Vec::new(),
        };
        assert_eq!(gave.lines, want, "{gives}：{prompt}");
    }
}

/// 補正那一輪整張表重交：第一輪說過要先給使用者看的，改口成「不用」（或「不用：動到…」）也照第一輪的；其他照這一輪交的。
#[test]
fn a_fix_round_cannot_take_back_look_first() {
    for (first, again, want) in [
        (Some("改到登入"), Some("不用"), Some("改到登入")),
        (Some("改到登入"), None, Some("改到登入")),
        (
            Some("改到登入"),
            Some("改到登入，也關掉測試"),
            Some("改到登入，也關掉測試"),
        ),
        (Some("不用"), Some("改到登入"), Some("改到登入")),
        (Some(" 不用 "), Some("不用"), Some("不用")),
        (None, Some("不用"), Some("不用")),
        (None, None, None),
        // 新題目的「不用：動到…」：這一輪改口成它也算收回，留前面說的放鬆；前面說的是它，
        // 這一輪說放鬆了就照放鬆，只剩兩個字的「不用」不蓋掉它（那句要寫進合併後的結果）。
        (
            Some("放鬆了：逾時改算過"),
            Some("不用：動到合併判斷"),
            Some("放鬆了：逾時改算過"),
        ),
        (
            Some("放鬆了：逾時改算過"),
            Some("不用"),
            Some("放鬆了：逾時改算過"),
        ),
        (
            Some("不用：動到合併判斷"),
            Some("放鬆了：逾時改算過"),
            Some("放鬆了：逾時改算過"),
        ),
        (
            Some("不用：動到合併判斷"),
            Some("不用"),
            Some("不用：動到合併判斷"),
        ),
    ] {
        let read = |said: Option<&str>| {
            FormSaid::read(Some(&serde_json::json!({"summary": {"look_first": said}}))).0
        };
        let mut form = read(again);
        form.fill_from(read(first), &[]);
        let got = form.summary.look_first;
        assert_eq!(got.as_deref(), want, "{first:?} 之後 {again:?}");
    }
}

/// 補正那輪重交剩下的事是整組換：寫了 `same_as` 的，只有在交代這一批的那幾號才留著沒講到的。
#[test]
fn a_fix_round_keeps_only_what_the_batch_owes() {
    let read = |same: &[Option<i64>]| {
        let one = |n: &Option<i64>| {
            serde_json::json!({"what": "甲", "why": "錯", "kind": "ai",
                "kind_why": "改字", "advice": "改", "same_as": n})
        };
        let list: Vec<_> = same.iter().map(one).collect();
        FormSaid::read(Some(&serde_json::json!({"leftovers": list}))).0
    };
    let batch = [(5, "舊圖".to_string())];
    for (batch, again, want) in [
        (&[][..], vec![Some(6)], vec![Some(6)]),
        (&[][..], vec![None], vec![None]),
        (&[][..], vec![], vec![]),
        (&batch[..], vec![Some(6)], vec![Some(6), Some(5)]),
        (&batch[..], vec![Some(5)], vec![Some(5)]),
    ] {
        let mut form = read(&again);
        form.fill_from(read(&[Some(5), None]), batch);
        let got: Vec<_> = (form.leftovers.iter().flatten())
            .map(|x| x.same_as)
            .collect();
        assert_eq!(got, want, "{batch:?} {again:?}");
    }
    // 這一輪沒重交剩下的事、只說 5 做完了：上一輪說沒做成的那件不留，別的照舊。
    let done = serde_json::json!({"chores_done": [5]});
    let mut form = FormSaid::read(Some(&done)).0;
    form.fill_from(read(&[Some(5), None]), &batch);
    let left = form.leftovers.unwrap();
    assert_eq!((left.len(), left[0].same_as), (1, None));
    // 上一輪同一號兩邊都寫、這一輪只交別的：沒做成的那件留著，不會變成做完。
    let mut first = read(&[Some(5)]);
    first.chores_done = vec![5];
    let mut form = read(&[None]);
    form.fill_from(first, &batch);
    let left = form.leftovers.unwrap();
    assert_eq!((left.len(), left[1].same_as), (2, Some(5)));
}

/// 抄錯與改檔清單合在同一輪補正：每一列是（第一輪、補正那一輪、預期結果的種類、原因要有的字）。
#[test]
fn quote_and_file_list_fixes_share_one_round() {
    let a = "echo a > a.txt";
    let b = "echo b > b.txt";
    let act = |cmd: &str, line: &str| format!("{cmd}; {}", say(line));
    let rows: Vec<(&str, String, String, &str, &str)> = vec![
        // 只抄錯、補正後抄對但清單漏列新改的 b.txt：照清單對不上算沒做完（不是「沒法補正」）。
        (
            "quote-then-files",
            act(a, &passed_files(&WRONG, LIST_A)),
            act(b, &passed_files(&RIGHT, LIST_A)),
            "broken",
            "對不上",
        ),
        // 只抄錯、補正那輪沒交清單：算沒做完。
        (
            "quote-then-no-list",
            act(a, &passed_files(&WRONG, LIST_A)),
            say(&passed_with(&RIGHT, "met")),
            "broken",
            "沒交改檔清單",
        ),
        // 兩者都錯，補正都修好：過。
        (
            "both-fixed",
            act(&format!("{a}; {b}"), &passed_files(&WRONG, LIST_A)),
            say(&passed_files(&RIGHT, LIST_AB)),
            "passed",
            "",
        ),
        // 兩者都錯，補正只修好清單：照抄錯算。
        (
            "both-quote-left",
            act(&format!("{a}; {b}"), &passed_files(&WRONG, LIST_A)),
            say(&passed_files(&WRONG, LIST_AB)),
            "broken",
            "補正後還是抄的完成條件跟原文不同",
        ),
        // 補正那一輪說不過：照它說的走。
        (
            "fix-says-failed",
            act(a, &passed_files(&WRONG, LIST_A)),
            say(r#"{"type":"result","outcome":{"kind":"failed","reason":"其實沒做完"}}"#),
            "failed",
            "其實沒做完",
        ),
    ];
    for (name, first, fix, want, words) in rows {
        let (dir, _) = case_files(name, &first, &fix);
        let ran = run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{name}：{}", ran.stderr);
        let f = finish(&dir);
        let (kind, reason) = match &f.outcome {
            Outcome::Passed { .. } => ("passed", String::new()),
            Outcome::Failed { reason } => ("failed", reason.clone()),
            Outcome::Broken { reason } => ("broken", reason.clone()),
            Outcome::QuotaHit => ("quota_hit", String::new()),
            Outcome::Asking => ("asking", String::new()),
        };
        assert_eq!(kind, want, "{name}：{reason}");
        assert!(reason.contains(words), "{name}：{reason}");
        // 補正過了，原因不能說成「沒法補正」。
        assert!(!reason.contains("沒報對話編號"), "{name}：{reason}");
        assert!(!prompt(&dir, 2).is_empty(), "{name}：沒有補正那一輪");
    }
    // 第一輪清單就對上、只為抄錯補正：清單對照照這一輪的說法、記兩輪。
    let (dir, _) = case_files(
        "quote-only",
        &act(a, &passed_files(&WRONG, LIST_A)),
        &say(&passed_files(&RIGHT, LIST_A)),
    );
    assert_eq!(run_worker(&dir).code, Some(0));
    let ck = finish(&dir).files_check.unwrap();
    assert_eq!((ck.verdict, ck.rounds), (FilesVerdict::Matched, 2));
    assert_ne!(ck.why, "補正後改檔清單對上了");
}

/// AI 沒報對話編號：抄錯沒法補正，算沒做完、原因寫清楚。
#[test]
fn wrong_quote_without_a_conversation_cannot_be_fixed() {
    let dir = temp_dir("criteria-no-session");
    let mut o = order("請審查", sh(&say(&passed_with(&WRONG, "met"))));
    o.ai.cwd = Some(dir.clone());
    o.criteria = Some(OrderCriteria {
        version: 1,
        items: items(),
    });
    o.checks_criteria = true;
    write_order(&dir, &o).unwrap();
    assert_eq!(run_worker(&dir).code, Some(0));
    let Outcome::Broken { reason } = finish(&dir).outcome else {
        panic!("該是沒做完");
    };
    assert!(
        reason.starts_with("AI 沒報對話編號、沒法補正，抄的完成條件跟原文不同"),
        "{reason}"
    );
}

/// 請 AI 補證據的題目裡一定有的字。
const PROOF_WORDS: &str = "這幾條的證據不能用";
const RAN: &str = "自己跑 bash scripts/check.sh，全部過";

/// 第一條的證據是 `evidence`、第二條照常的結果行。
fn judged(verdict: &str, evidence: &str) -> String {
    let line = passed_with(&RIGHT, "met");
    let first = r#""verdict":"met","evidence":"看了檔""#;
    line.replacen(
        first,
        &format!(r#""verdict":"{verdict}","evidence":"{evidence}""#),
        1,
    )
}

/// 學 AI 要跑 `cmd`：問一次、等回答（真的跑不跑不重要，工人只看問了什麼、准不准）。
fn ask(id: &str, cmd: &str) -> String {
    format!(
        r#"echo '{{"type":"ask","id":"{id}","tool":"Bash","input":{{"command":"{cmd}"}},"cwd":"/"}}'; IFS= read -r _; "#
    )
}

/// 同 `case`，帶「先問控制程式」：每一輪先回確認再收題目。補正那一輪認 `PROOF_WORDS`。
fn proof_case(name: &str, first: &str, fix: &str) -> (PathBuf, Order) {
    let (dir, mut o) = case(&format!("proof-{name}"), first, fix);
    let script = o.ai.argv[2].replace(FIX_WORDS, PROOF_WORDS);
    o.ai.argv[2] = format!(r#"IFS= read -r _; echo '{{"type":"hello","ok":true}}'; {script}"#);
    o.ai.guard = Some(GuardSpec {
        places: places::defaults(),
        read_only: false,
        hello_limit_ms: Some(5_000),
        fault: None,
    });
    write_order(&dir, &o).unwrap();
    (dir, o)
}

/// 跑完，回第一條最後的判定、證據、有沒有請 AI 補、`again`。結果一律是「過」（判定交給控制程式走）。
fn judged_first(name: &str, dir: &Path) -> (Verdict, String, bool, Vec<String>) {
    let ran = run_worker(dir);
    let f = finish(dir);
    let passed = matches!(f.outcome, Outcome::Passed { .. });
    assert!(passed, "{name}：{:?}（{}）", f.outcome, ran.stderr);
    let first = f.criteria_check.unwrap().swap_remove(0);
    let asked = !prompt(dir, 2).is_empty();
    (first.verdict, first.evidence, asked, f.again)
}

/// 證據是空的：請 AI 補一次；補好照過，還是空的「達到」變成看不出來，另外兩種判定不變。
#[test]
fn empty_evidence_is_asked_for_once() {
    for (name, verdict, first, fix, want, words) in [
        (
            "filled",
            "met",
            "",
            "看了 a.txt",
            Verdict::Met,
            "看了 a.txt",
        ),
        ("still", "met", "", "", Verdict::CantTell, "卻沒寫證據"),
        (
            "wide-blank",
            "met",
            "\u{3000}",
            " ",
            Verdict::CantTell,
            "卻沒寫證據",
        ),
        ("not-met", "not_met", "", "", Verdict::NotMet, "AI 沒寫原因"),
        (
            "cant-tell",
            "cant_tell",
            "",
            "",
            Verdict::CantTell,
            "AI 沒寫原因",
        ),
        (
            "why-given",
            "cant_tell",
            "",
            "連不出去",
            Verdict::CantTell,
            "連不出去",
        ),
    ] {
        let (first, fix) = (say(&judged(verdict, first)), say(&judged(verdict, fix)));
        let (dir, _) = proof_case(&format!("empty-{name}"), &first, &fix);
        let (got, evidence, asked, again) = judged_first(name, &dir);
        assert_eq!(got, want, "{name}");
        assert!(evidence.contains(words), "{name}：{evidence}");
        assert!(asked, "{name} 沒請 AI 補");
        assert!(prompt(&dir, 2).contains("第 1 條沒寫證據"), "{name}");
        assert!(again[0].starts_with("請 AI 補證據"), "{name}：{again:?}");
        let turned = again.iter().any(|a| a.contains("當成看不出來"));
        assert_eq!(turned, words == "卻沒寫證據", "{name}：{again:?}");
    }
}

/// 說跑過某個指令：拿這一次問過的指令對。每一列是（第一輪問的、補正那輪問的、補正那輪的證據、有沒有請它補、最後的判定）。
#[test]
fn a_command_said_to_have_run_must_be_in_the_record() {
    let run = "bash scripts/check.sh";
    let long = format!("true {}; {run}", "x".repeat(400));
    let denied =
        r#"echo '{"type":"denied","id":"t1","tool":"Bash","by":"auto_mode","why":"擋"}'; "#;
    // 我們的規則擋下整行：裡面的檢查也沒跑。
    let ours = ask("t1", &format!("{run}; gh pr merge 1 --repo example/none"));
    let theirs = format!("{}{denied}", ask("t1", run));
    let (met, cant) = (Verdict::Met, Verdict::CantTell);
    for (name, first, then, fix, asked, want) in [
        ("ran", ask("t1", run), String::new(), RAN, false, met),
        // 小幫手跑的也算跑過。
        (
            "helper-ran",
            ask("t1", run).replace("\"tool\"", "\"agent\":\"h1\",\"tool\""),
            String::new(),
            RAN,
            false,
            met,
        ),
        ("past-300", ask("t1", &long), String::new(), RAN, false, met),
        ("never", String::new(), String::new(), RAN, true, cant),
        ("ran-in-fix", String::new(), ask("t2", run), RAN, true, met),
        (
            "reworded",
            String::new(),
            String::new(),
            "作者跑過 bash scripts/check.sh",
            true,
            met,
        ),
        (
            "only-read",
            ask("t1", "cat scripts/check.sh"),
            String::new(),
            RAN,
            true,
            cant,
        ),
        ("we-denied", ours.clone(), String::new(), RAN, true, cant),
        ("claude-denied", theirs, String::new(), RAN, true, cant),
        (
            "denied-then-ran",
            format!("{ours}{}", ask("t2", run)),
            String::new(),
            RAN,
            false,
            met,
        ),
    ] {
        let first = format!("{first}{}", say(&judged("met", RAN)));
        let fix = format!("{then}{}", say(&judged("met", fix)));
        let (dir, _) = proof_case(name, &first, &fix);
        let (got, evidence, was_asked, again) = judged_first(name, &dir);
        assert_eq!(
            (was_asked, got),
            (asked, want),
            "{name}：{evidence}（{again:?}）"
        );
        assert_eq!(
            evidence.contains("AI 原本寫的證據：自己跑"),
            want == cant,
            "{name}"
        );
        if asked {
            let p2 = prompt(&dir, 2);
            assert!(
                p2.contains("第 1 條說跑過 bash scripts/check.sh"),
                "{name}：{p2}"
            );
            assert!(p2.contains("git push，一律不要跑"), "{name}：{p2}");
        }
    }
}

/// 紀錄不完整就不比有沒有跑過，只查空不空：沒帶先問控制程式的設定、做到一半重來過、工人重起過、有一次問的沒帶編號。
#[test]
fn an_incomplete_record_is_not_compared() {
    for name in ["no-guard", "interrupted", "retried", "restarted", "no-id"] {
        let asks = if name == "no-id" {
            ask("", "ls")
        } else {
            String::new()
        };
        let first = format!("{asks}{}", say(&judged("met", RAN)));
        let (dir, mut o) = proof_case(&format!("part-{name}"), &first, "exit 9");
        match name {
            "no-guard" => {
                o.ai.guard = None;
                // 沒帶設定時工人不送註冊那一行。
                let script = o.ai.argv[2].split_once("'; ").unwrap().1.to_string();
                o.ai.argv[2] = script;
            }
            "interrupted" => o.interrupted = true,
            "retried" => o.retried = true,
            "restarted" => std::fs::write(
                dir.join(ASKS_FILE),
                "{\"n\":5,\"at\":1,\"tool_use_id\":\"x\",\"tool\":\"Bash\",\"what\":\"ls\",\"agent\":null,\"verdict\":\"pass\",\"layer\":null,\"rule\":null,\"why\":null}\n",
            )
            .unwrap(),
            _ => {}
        }
        write_order(&dir, &o).unwrap();
        let (got, evidence, asked, _) = judged_first(name, &dir);
        assert_eq!(
            (got, evidence.as_str(), asked),
            (Verdict::Met, RAN, false),
            "{name}"
        );
    }
}

/// AI 沒報對話編號：沒法請它補，當場改成看不出來。
#[test]
fn without_a_conversation_it_is_settled_at_once() {
    let (dir, mut o) = proof_case("no-talk", &say(&judged("met", "")), "exit 9");
    o.ai.argv[2] = o.ai.argv[2].replace(r#""type":"session""#, r#""type":"other""#);
    write_order(&dir, &o).unwrap();
    let (got, _, asked, again) = judged_first("no-talk", &dir);
    assert_eq!((got, asked), (Verdict::CantTell, false));
    assert_eq!(again, ["第 1 條的「達到」當成看不出來"]);
}

/// 交接那一格退不回去重做：改成看不出來的那條列成一件剩下的事，AI 交了別件時也一樣。
/// AI 根本沒交清單、或自己判了沒達到卻交空的：照舊停下，不拿程式補的那件頂替。
#[test]
fn at_the_handover_each_changed_condition_becomes_a_leftover() {
    let other =
        r#"[{"what":"別件","why":"會看錯","kind":"you","kind_why":"要選","advice":"照畫面改"}]"#;
    let unmet = judged("met", "").replacen(
        "\"met\",\"evidence\":\"看了檔\"",
        "\"not_met\",\"evidence\":\"少一行\"",
        1,
    );
    let plain = judged("met", "");
    for (name, line, list, want) in [
        ("none", &plain, Some("[]"), Some(1)),
        ("other", &plain, Some(other), Some(2)),
        ("not-given", &plain, None, None),
        ("own-unlisted", &unmet, Some("[]"), None),
    ] {
        let line = match list {
            Some(l) => format!(
                "{},\"form\":{{\"leftovers\":{l}}}}}",
                line.strip_suffix('}').unwrap()
            ),
            None => line.clone(),
        };
        let (dir, mut o) = proof_case(&format!("hand-{name}"), &say(&line), &say(&line));
        o.gives = vec!["leftovers".to_string()];
        write_order(&dir, &o).unwrap();
        let ran = run_worker(&dir);
        let f = finish(&dir);
        let passed = matches!(f.outcome, Outcome::Passed { .. });
        assert_eq!(
            passed,
            want.is_some(),
            "{name}：{:?}（{}）",
            f.outcome,
            ran.stderr
        );
        let Some(count) = want else { continue };
        let left = f.form.unwrap().leftovers.unwrap();
        assert_eq!(left.len(), count, "{name}：{left:?}");
        let mine = left.last().unwrap();
        assert!(mine.complete(), "{name}：{mine:?}");
        assert_eq!(mine.kind, "you", "{name}");
        assert!(mine.what.contains(RIGHT[0]), "{name}：{mine:?}");
        let evidence = &f.criteria_check.unwrap()[0].evidence;
        assert!(evidence.ends_with("已列成剩下的事。"), "{name}：{evidence}");
    }
}

/// 題目講清楚證據要怎麼寫：不能空白、說跑過的要真的跑過、跑不起來時寫什麼。
#[test]
fn the_prompt_says_what_counts_as_evidence() {
    let mut o = order("請審查", sh("true"));
    o.checks_criteria = true;
    o.criteria = Some(OrderCriteria {
        version: 1,
        items: items(),
    });
    let text = prompt_text(&o);
    for words in ["不能空白", "真的跑過的", "為什麼跑不起來、使用者可以怎麼做"]
    {
        assert!(text.contains(words), "{words}：{text}");
    }
}

/// 只差檢查結果的那一條：`bash scripts/checks.sh small` 是條件點名的指令。
const CHECKED: &str = "`bash scripts/checks.sh small` 結束碼 0";

/// 第一條是 `CHECKED`、判看不出來、標記是 `mark`（JSON，空的是沒標）的結果行。
fn marked(mark: &str) -> String {
    let line = passed_with(&[CHECKED, RIGHT[1]], "met");
    let mark = match mark {
        "" => String::new(),
        m => format!(r#","only_checks":{m}"#),
    };
    line.replacen(
        r#""verdict":"met","evidence":"看了檔""#,
        &format!(r#""verdict":"cant_tell","evidence":"看不到 GitHub 的結果"{mark}"#),
        1,
    )
}

/// 標記站不住：請 AI 補一次；補好的留著，還是站不住就拿掉標記、維持看不出來、寫明程式為什麼不接手。
#[test]
fn a_mark_that_does_not_hold_is_asked_for_once_then_dropped() {
    let run = r#"{"command":"bash scripts/checks.sh small","place":"github","at":"ci.yml:12"}"#;
    let good = format!(r#"{{"rest":"看了 a.rs:3","runs":[{run}]}}"#);
    let bad = r#"{"rest":"看了 a.rs:3","runs":[]}"#;
    let (first, unsure) = ("看不到 GitHub 的結果", "其實還有別的看不出來");
    for (name, one, two, asked, kept) in [
        ("holds", good.as_str(), "", false, true),
        ("filled", bad, good.as_str(), true, true),
        ("still-bad", bad, bad, true, false),
        ("taken-off", bad, "", true, false),
    ] {
        let fix = marked(two);
        let fix = if two.is_empty() {
            fix.replacen(first, unsure, 1)
        } else {
            fix
        };
        let (dir, mut o) = proof_case(&format!("mark-{name}"), &say(&marked(one)), &say(&fix));
        o.criteria.as_mut().unwrap().items[0] = CHECKED.to_string();
        o.only_checks = Some(OnlyChecks::default());
        write_order(&dir, &o).unwrap();
        let ran = run_worker(&dir);
        let f = finish(&dir);
        let passed = matches!(f.outcome, Outcome::Passed { .. });
        assert!(passed, "{name}：{:?}（{}）", f.outcome, ran.stderr);
        let c = f.criteria_check.clone().unwrap().swap_remove(0);
        assert_eq!(c.verdict, Verdict::CantTell, "{name}");
        assert_eq!(c.only_checks.is_some(), kept, "{name}");
        let p2 = prompt(&dir, 2);
        assert_eq!(!p2.is_empty(), asked, "{name}：{p2}");
        if asked {
            for part in ["第 1 條標了只差檢查結果", "沒交代", "拿掉 only_checks"] {
                assert!(p2.contains(part), "{name} 少了「{part}」：{p2}");
            }
        }
        let refused = c.evidence.contains("程式沒有接手去查");
        assert_eq!(refused, name == "still-bad", "{name}：{}", c.evidence);
        if refused {
            assert!(c.evidence.starts_with(first), "{}", c.evidence);
            assert!(c.evidence.contains("沒交代"), "{}", c.evidence);
        }

        // 控制程式收結果：站得住的帶著標記、證據換成「由程式去查」；其他的照 AI 寫的。
        let Event::Passed { report, .. } = event_of(2, f, Some(&o)).0 else {
            panic!("{name}");
        };
        let c = report.judged.unwrap().checks.swap_remove(0);
        assert_eq!(c.by_checks.is_some(), kept, "{name}");
        let to_program = c
            .evidence
            .starts_with("只差檢查有沒有過，由程式去查。其餘部分：看了 a.rs:3。由檢查執行的指令：");
        assert_eq!(to_program, kept, "{name}：{}", c.evidence);
    }
}

/// 派工單沒說能標的、跟別種判定一起交的標記都丟掉：留著會被當成等程式查。
#[test]
fn a_mark_nobody_asked_for_is_dropped() {
    let mark = |verdict| SaidCheck {
        quote: "檢查全過".to_string(),
        verdict,
        evidence: "看了".to_string(),
        only_checks: Some(ByChecks {
            rest: "沒有其餘部分".to_string(),
            runs: Vec::new(),
        }),
    };
    for (asked, verdict, kept) in [
        (true, Verdict::CantTell, true),
        (false, Verdict::CantTell, false),
        (true, Verdict::Met, false),
        (true, Verdict::NotMet, false),
    ] {
        let mut o = order("審", sh("true"));
        o.checks_criteria = true;
        o.criteria = Some(OrderCriteria {
            version: 1,
            items: vec!["檢查全過".to_string()],
        });
        o.only_checks = asked.then(OnlyChecks::default);
        let f = Finish {
            criteria_check: Some(vec![mark(verdict)]),
            criteria_version: Some(1),
            ..bare()
        };
        let Event::Passed { report, .. } = event_of(2, f, Some(&o)).0 else {
            panic!("該是過");
        };
        let c = report.judged.unwrap().checks.swap_remove(0);
        assert_eq!(c.by_checks.is_some(), kept, "{asked} {verdict:?}");
        assert_eq!(c.verdict, verdict);
        assert_eq!(c.evidence != "看了", kept, "{}", c.evidence);
    }
}

/// 寫交接：程式查過、算達到的那一條，AI 填達到或看不出來的都沿用程式那份證據，不請它補、不多一件剩下的事；判沒達到的不動。
/// 證據裡的「自己跑」是審程式的 AI 跑的，交接這次的紀錄（完整的）沒有：沒跳過的話會被改回看不出來。
#[test]
fn the_handover_keeps_what_the_program_answered() {
    let ours = "檢查全過。等自動檢查過關時的那一版（1a2b3c4）在 GitHub 全過。\
        其餘部分：自己跑 `cargo fmt --all --check`，結束碼 0；\
        自己跑 `cargo clippy --workspace --all-targets --locked -- -D warnings`，結束碼 0。";
    let empty = r#""form":{"leftovers":[]}"#;
    let one = r#""form":{"leftovers":[{"what":"檢查其實沒過","why":"會壞","kind":"ai","kind_why":"改程式","advice":"改"}]}"#;
    let hand =
        |line: String, form: &str| say(&format!("{},{form}}}", line.strip_suffix('}').unwrap()));
    for (verdict, form, want, evidence, left) in [
        ("met", empty, Verdict::Met, ours, 0),
        ("cant_tell", empty, Verdict::Met, ours, 0),
        ("not_met", one, Verdict::NotMet, "我看到的", 1),
    ] {
        let first = hand(judged(verdict, "我看到的"), form);
        let (dir, mut o) = proof_case(&format!("carry-{verdict}"), &first, "exit 9");
        o.gives = vec!["leftovers".to_string()];
        o.answered = vec![AnsweredByChecks {
            at: 0,
            evidence: ours.to_string(),
        }];
        write_order(&dir, &o).unwrap();
        let ran = run_worker(&dir);
        let f = finish(&dir);
        let passed = matches!(f.outcome, Outcome::Passed { .. });
        assert!(passed, "{verdict}：{:?}（{}）", f.outcome, ran.stderr);
        assert_eq!(prompt(&dir, 2), "", "{verdict}：請 AI 補了一次");
        let checks = f.criteria_check.unwrap();
        assert_eq!(
            (checks[0].verdict, checks[0].evidence.as_str()),
            (want, evidence)
        );
        assert_eq!(checks[1].evidence, "看了檔", "別條不能動");
        assert_eq!(f.form.unwrap().leftovers.unwrap().len(), left, "{verdict}");
        let told = f.again.iter().any(|a| a.contains("第 1 條用程式查到的"));
        assert_eq!(told, want == Verdict::Met, "{:?}", f.again);
    }

    // 同一次交件裡，程式沒查過的那條說跑過卻沒跑過：照舊請它補。程式查過的那條不算在內。
    let lied = hand(judged("met", RAN), empty);
    let (dir, mut o) = proof_case(
        "carry-other",
        &lied,
        &hand(judged("met", "看了 a.txt"), empty),
    );
    o.gives = vec!["leftovers".to_string()];
    o.answered = vec![AnsweredByChecks {
        at: 1,
        evidence: ours.to_string(),
    }];
    write_order(&dir, &o).unwrap();
    let (got, evidence, asked, _) = judged_first("carry-other", &dir);
    assert_eq!(
        (got, evidence.as_str(), asked),
        (Verdict::Met, "看了 a.txt", true)
    );
    let p2 = prompt(&dir, 2);
    assert!(
        p2.contains("第 1 條說跑過") && !p2.contains("第 2 條"),
        "{p2}"
    );
    let second = finish(&dir).criteria_check.unwrap().swap_remove(1);
    assert_eq!(
        (second.verdict, second.evidence.as_str()),
        (Verdict::Met, ours)
    );
}
