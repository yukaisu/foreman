//! 工人與控制程式之間的三種訊息（派工單、回報、結果）長相固定、讀得回來；
//! 多一個不認得的欄位照樣讀（兩支程式換新版時會混著跑），格式號不認得、不是 JSON 才拒讀；
//! AI 的一行輸出分得出維持連線、結果行、讀不懂的結果行與一般輸出。
//!
//! 邊界：全是真的函式、真的檔（暫存資料夾）；沒有起任何程序。
//! 保護不到：工人真的照這些長相做事（tests/worker_run.rs）；經系統的服務管理起與收工人（tests/worker_systemd.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::worker::line::{
    KEEP_ALIVE_LINE, Line, classify, parse_prompt_line, prompt_line, result_line,
};
use foreman::worker::message::{
    BEAT_FILE, Beat, Finish, ORDER_FILE, Order, Outcome, RESULT_FILE, ReadError, read_beat,
    read_finish, read_order, run_dir, write_beat, write_finish, write_order,
};
use foreman_core::decide::ChildSpec;
use foreman_core::table::Value;
use std::collections::BTreeMap;
use std::path::Path;
use worker_common::temp_dir;

fn an_order() -> Order {
    Order {
        format: 1,
        job: 7,
        run: 2,
        step: 1,
        step_name: "審查".to_string(),
        entry: 1,
        prompt: "請審查".to_string(),
        feedback: vec!["少了測試".to_string()],
        model: Some("opus".to_string()),
        conversation: None,
        beat_every_ms: 50,
        ai: foreman::worker::message::Launch {
            argv: vec!["claude".to_string(), "-p".to_string()],
        },
        opened_at: None,
    }
}

const ORDER_TEXT: &str = r#"{"format":1,"job":7,"run":2,"step":1,"step_name":"審查","entry":1,"prompt":"請審查","feedback":["少了測試"],"model":"opus","conversation":null,"beat_every_ms":50,"ai":{"argv":["claude","-p"]}}"#;

fn a_beat() -> Beat {
    Beat {
        format: 1,
        seq: 4,
        at: 1_796_774_400_000,
        ai_alive: true,
        last_output_at: Some(1_796_774_399_000),
    }
}

const BEAT_TEXT: &str =
    r#"{"format":1,"seq":4,"at":1796774400000,"ai_alive":true,"last_output_at":1796774399000}"#;

fn a_finish() -> Finish {
    Finish {
        format: 1,
        run: Some(2),
        outcome: Outcome::Failed {
            reason: "少了測試".to_string(),
        },
    }
}

const FINISH_TEXT: &str = r#"{"format":1,"run":2,"outcome":{"kind":"failed","reason":"少了測試"}}"#;

fn child(title: &str) -> ChildSpec {
    ChildSpec {
        table: "fix".to_string(),
        title: title.to_string(),
        facts: BTreeMap::from([("n".to_string(), Value::Int(3))]),
    }
}

#[test]
fn three_messages_have_fixed_text_and_read_back() {
    let dir = temp_dir("fixed-text");
    write_order(&dir, &an_order()).unwrap();
    write_beat(&dir, &a_beat()).unwrap();
    write_finish(&dir, &a_finish()).unwrap();
    let text = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    assert_eq!(text(ORDER_FILE), ORDER_TEXT);
    assert_eq!(text(BEAT_FILE), BEAT_TEXT);
    assert_eq!(text(RESULT_FILE), FINISH_TEXT);
    assert_eq!(read_order(&dir).unwrap(), Some(an_order()));
    assert_eq!(read_beat(&dir).unwrap(), Some(a_beat()));
    assert_eq!(read_finish(&dir).unwrap(), Some(a_finish()));
}

#[test]
fn every_outcome_kind_has_fixed_text() {
    let cases = [
        (Outcome::Passed { children: None }, r#"{"kind":"passed"}"#),
        (
            Outcome::Passed {
                children: Some(vec![child("子一")]),
            },
            r#"{"kind":"passed","children":[{"table":"fix","title":"子一","facts":{"n":3}}]}"#,
        ),
        (
            Outcome::Failed {
                reason: "甲".to_string(),
            },
            r#"{"kind":"failed","reason":"甲"}"#,
        ),
        (
            Outcome::Broken {
                reason: "乙".to_string(),
            },
            r#"{"kind":"broken","reason":"乙"}"#,
        ),
    ];
    for (outcome, text) in cases {
        assert_eq!(serde_json::to_string(&outcome).unwrap(), text);
        assert_eq!(serde_json::from_str::<Outcome>(text).unwrap(), outcome);
    }
}

#[test]
fn missing_file_is_none_not_error() {
    let dir = temp_dir("missing");
    assert!(read_order(&dir).unwrap().is_none());
    assert!(read_beat(&dir).unwrap().is_none());
    assert!(read_finish(&dir).unwrap().is_none());
}

fn bad_head(err: ReadError) -> (String, String) {
    match err {
        ReadError::Bad { why, head } => (why, head),
        ReadError::Io(e) => panic!("該是讀不懂，卻是讀檔出錯：{e}"),
    }
}

#[test]
fn unknown_format_or_not_json_is_unreadable_with_head_of_text() {
    let dir = temp_dir("unreadable");
    let format2 = FINISH_TEXT.replace(r#""format":1"#, r#""format":2"#);
    std::fs::write(dir.join(RESULT_FILE), &format2).unwrap();
    let (why, head) = bad_head(read_finish(&dir).unwrap_err());
    assert!(why.contains("格式號 2"), "{why}");
    assert_eq!(head, format2);

    // 不是 JSON，而且很長：原文只帶前 200 個字（照字數算，中文不會被切半）。
    let junk = "亂".repeat(300);
    std::fs::write(dir.join(ORDER_FILE), &junk).unwrap();
    let (why, head) = bad_head(read_order(&dir).unwrap_err());
    assert!(why.contains("不是合法 JSON"), "{why}");
    assert_eq!(head, "亂".repeat(200));

    // 少了格式號也拒讀。
    std::fs::write(dir.join(BEAT_FILE), r#"{"seq":1}"#).unwrap();
    let (why, _) = bad_head(read_beat(&dir).unwrap_err());
    assert!(why.contains("沒有格式號"), "{why}");
}

/// 在一段 JSON 物件文字的最後一個 `}` 前面插一個不認得的欄位。
fn with_extra(text: &str) -> String {
    let cut = text.rfind('}').unwrap();
    format!(r#"{},"from_newer_version":true}}"#, &text[..cut])
}

#[test]
fn one_unknown_field_still_reads() {
    let dir = temp_dir("extra-field");
    std::fs::write(dir.join(ORDER_FILE), with_extra(ORDER_TEXT)).unwrap();
    std::fs::write(dir.join(BEAT_FILE), with_extra(BEAT_TEXT)).unwrap();
    std::fs::write(dir.join(RESULT_FILE), with_extra(FINISH_TEXT)).unwrap();
    assert_eq!(read_order(&dir).unwrap(), Some(an_order()));
    assert_eq!(read_beat(&dir).unwrap(), Some(a_beat()));
    assert_eq!(read_finish(&dir).unwrap(), Some(a_finish()));

    // 結果種類那一層多一個欄位。
    let outcome_extra =
        r#"{"format":1,"run":2,"outcome":{"kind":"failed","reason":"少了測試","why_more":1}}"#;
    std::fs::write(dir.join(RESULT_FILE), outcome_extra).unwrap();
    assert_eq!(read_finish(&dir).unwrap(), Some(a_finish()));

    // 子工作清單照舊拒讀多出的欄位：清單跟步驟表一起改，改時換格式號。
    let child_extra = r#"{"format":1,"run":2,"outcome":{"kind":"passed","children":[{"table":"fix","title":"子一","facts":{},"extra":1}]}}"#;
    std::fs::write(dir.join(RESULT_FILE), child_extra).unwrap();
    let (why, _) = bad_head(read_finish(&dir).unwrap_err());
    assert!(why.contains("欄位不對"), "{why}");
}

#[test]
fn writing_leaves_no_temp_file() {
    let root = temp_dir("no-tmp");
    let dir = run_dir(&root, 7, 2);
    assert_eq!(dir, root.join("j7-r2"));
    // write_order 會自己建資料夾。
    write_order(&dir, &an_order()).unwrap();
    write_beat(&dir, &a_beat()).unwrap();
    write_beat(&dir, &a_beat()).unwrap();
    write_finish(&dir, &a_finish()).unwrap();
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, [BEAT_FILE, ORDER_FILE, RESULT_FILE]);
}

#[test]
fn prompt_line_round_trips_and_rejects_others() {
    let text = "第一行\nfake: work 10\n\"引號\"";
    let line = prompt_line(text);
    assert!(!line.contains('\n'), "題目要擠成一行：{line}");
    assert_eq!(
        parse_prompt_line(&format!("{line}\n")).as_deref(),
        Some(text)
    );
    assert_eq!(parse_prompt_line("就是一段字"), None);
    assert_eq!(parse_prompt_line(r#"{"type":"system","text":"x"}"#), None);
}

#[test]
fn classify_tells_the_kinds_of_line_apart() {
    let failed = Outcome::Failed {
        reason: "甲".to_string(),
    };
    let cases: Vec<(&str, String, Line)> = vec![
        ("一般文字", "正在讀檔".to_string(), Line::Output),
        ("維持連線", KEEP_ALIVE_LINE.to_string(), Line::KeepAlive),
        (
            "維持連線帶換行",
            format!("{KEEP_ALIVE_LINE}\r\n"),
            Line::KeepAlive,
        ),
        (
            "結果過",
            result_line(&Outcome::Passed { children: None }),
            Line::Result(Outcome::Passed { children: None }),
        ),
        (
            "結果不過",
            result_line(&failed),
            Line::Result(failed.clone()),
        ),
        (
            "結果沒做完",
            r#"{"type":"result","outcome":{"kind":"broken","reason":"乙"}}"#.to_string(),
            Line::Result(Outcome::Broken {
                reason: "乙".to_string(),
            }),
        ),
        ("不是 JSON", "{這不是".to_string(), Line::Output),
        (
            "type 是別的",
            r#"{"type":"assistant","text":"x"}"#.to_string(),
            Line::Output,
        ),
        ("JSON 但不是物件", "[1,2]".to_string(), Line::Output),
        (
            "結果缺欄位",
            r#"{"type":"result","outcome":{"kind":"failed"}}"#.to_string(),
            Line::BadResult(r#"{"type":"result","outcome":{"kind":"failed"}}"#.to_string()),
        ),
        (
            "結果沒有 outcome",
            r#"{"type":"result"}"#.to_string(),
            Line::BadResult(r#"{"type":"result"}"#.to_string()),
        ),
    ];
    for (name, line, want) in cases {
        assert_eq!(classify(&line), want, "{name}");
    }
}

#[test]
fn result_dir_helper_is_under_root() {
    // run_dir 只拼路徑、不碰磁碟。
    assert_eq!(
        run_dir(Path::new("/x"), 12, 30),
        Path::new("/x").join("j12-r30")
    );
}
