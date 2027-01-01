//! 工人與控制程式之間的三種訊息（派工單、回報、結果）長相固定、讀得回來；
//! 多一個不認得的欄位照樣讀（兩支程式換新版時會混著跑），格式號不認得、不是 JSON 才拒讀；
//! AI 的一行輸出分得出維持連線、對話開了、結果行、讀不懂的結果行與一般輸出；
//! 對話編號紀錄檔讀寫來回、檔不在是空的、亂寫是讀不懂。
//!
//! 邊界：全是真的函式、真的檔（暫存資料夾）；沒有起任何程序。
//! 保護不到：工人真的照這些長相做事（tests/worker_run.rs）；經系統的服務管理起與收工人（tests/worker_systemd.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::worker::line::{
    KEEP_ALIVE_LINE, Line, classify, parse_prompt_line, parse_prompt_uuid, prompt_line,
    result_line, session_line,
};
use foreman::worker::message::{
    AI_SAID_FILE, AiError, AiKind, AiSaid, BEAT_FILE, BadForm, Beat, ChatLine, CollectKind,
    CriteriaSaid, Finish, FormSaid, Heard, HeardFile, HeardId, Launch, ORDER_FILE, Order, Outcome,
    RESULT_FILE, ReadError, SaidCheck, SaidText, TookOver, append_ai_said, chat_uuid,
    parse_heard_id, prompt_uuid, read_ai_said, read_beat, read_finish, read_heard, read_order,
    read_says, run_dir, write_beat, write_finish, write_heard, write_order, write_say,
};
use foreman::worker::parts::TOOK_OVER_TITLE;
use foreman::worker::run::prompt_text;
use foreman::worker::talks::{read_talks, remember, talks_path};
use foreman_core::decide::ChildSpec;
use foreman_core::table::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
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
        ai: Launch {
            argv: vec!["claude".to_string(), "-p".to_string()],
            ..Launch::default()
        },
        opened_at: None,
        interrupted: false,
        wait_after_result_ms: None,
        outage_wait_ms: None,
        account_limit_ms: None,
        account_every_ms: None,
        collect: CollectKind::Off,
        check_files: false,
        retried: false,
        control: None,
        restore: false,
        criteria: None,
        gives_criteria: false,
        checks_criteria: false,
        brief: None,
        reads: Vec::new(),
        gives: Vec::new(),
        lines: Vec::new(),
        avoid: Vec::new(),
        staging: None,
        quota_pause: false,
        answers: Vec::new(),
        picks: Vec::new(),
        may_ask: false,
        asking: None,
        chat: Vec::new(),
        waiting_words: Vec::new(),
        sorted: Vec::new(),
        to_sort: Vec::new(),
        code: None,
        rules_note: true,
        check_first: false,
        explain: false,
        opinion: false,
        asked: Vec::new(),
        helpers: 0,
        watch: None,
        pr_title: None,
        took_over: None,
        lead: None,
        card: None,
        deadline: None,
        limit_min: None,
        card_wait_ms: None,
        prevent: None,
        must_criteria: Vec::new(),
        shared_rules: Vec::new(),
        answered: Vec::new(),
        only_checks: None,
    }
}

const ORDER_TEXT: &str = r#"{"format":1,"job":7,"run":2,"step":1,"step_name":"審查","entry":1,"prompt":"請審查","feedback":["少了測試"],"model":"opus","conversation":null,"beat_every_ms":50,"ai":{"kind":"fake","argv":["claude","-p"]}}"#;

/// 這條線之前的控制程式寫的派工單：沒有 `kind`、`env`、`env_remove`、`cwd`、`interrupted`、`wait_after_result_ms`。
const OLD_ORDER_TEXT: &str = r#"{"format":1,"job":7,"run":2,"step":1,"step_name":"審查","entry":1,"prompt":"請審查","feedback":["少了測試"],"model":"opus","conversation":null,"beat_every_ms":50,"ai":{"argv":["claude","-p"]}}"#;

fn a_beat() -> Beat {
    Beat {
        model: None,
        model_asked: None,
        format: 1,
        seq: 4,
        at: 1_796_774_400_000,
        ai_alive: true,
        last_output_at: Some(1_796_774_399_000),
        account: None,
        quota: None,
        doing: None,
        repeats: Vec::new(),
    }
}

const BEAT_TEXT: &str =
    r#"{"format":1,"seq":4,"at":1796774400000,"ai_alive":true,"last_output_at":1796774399000}"#;

fn a_finish() -> Finish {
    Finish {
        no_model_rules: false,
        model: None,
        model_asked: None,
        format: 1,
        run: Some(2),
        outcome: Outcome::Failed {
            reason: "少了測試".to_string(),
        },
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

const FINISH_TEXT: &str = r#"{"format":1,"run":2,"outcome":{"kind":"failed","reason":"少了測試"}}"#;

/// 交了完成條件與逐條結果的那兩欄。
fn crit() -> CriteriaSaid {
    CriteriaSaid {
        criteria: Some(vec!["甲".to_string()]),
        check: Some(vec![SaidCheck {
            quote: "甲".to_string(),
            verdict: foreman_core::criteria::Verdict::CantTell,
            evidence: "沒跑測試".to_string(),
            only_checks: None,
        }]),
    }
}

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

/// 盯著的檔那幾欄：寫了讀得回來；沒有的舊派工單、舊結果檔照讀，當成不比、沒比過（上面 `ORDER_TEXT`、`FINISH_TEXT`）。
#[test]
fn watched_files_fields_have_fixed_text() {
    use foreman::guard::prints::{Installed, Skip, Spot, Tables, Watch};
    let dir = temp_dir("watch-fields");
    let order = Order {
        watch: Some(Watch {
            spots: vec![Spot {
                path: PathBuf::from("/h/a"),
                committed_ok: true,
                settings: false,
            }],
            skip: vec![Skip {
                path: PathBuf::from("/h/k"),
                prefix: true,
            }],
            path_env: "/bin".to_string(),
            installed: Some(Installed {
                exe: PathBuf::from("/h/f"),
                note: PathBuf::from("/s/f"),
                tables: Some(Tables {
                    dir: PathBuf::from("/s/t"),
                    list: PathBuf::from("/s/l"),
                }),
            }),
        }),
        ..an_order()
    };
    write_order(&dir, &order).unwrap();
    let text = std::fs::read_to_string(dir.join(ORDER_FILE)).unwrap();
    let want = r#","watch":{"spots":[{"path":"/h/a","committed_ok":true,"settings":false}],"skip":[{"path":"/h/k","prefix":true}],"path_env":"/bin","installed":{"exe":"/h/f","note":"/s/f","tables":{"dir":"/s/t","list":"/s/l"}}}}"#;
    assert_eq!(
        text,
        format!("{}{want}", ORDER_TEXT.strip_suffix('}').unwrap())
    );
    assert_eq!(read_order(&dir).unwrap(), Some(order));
    // 舊版寫的沒有步驟表那一項：照讀。
    let old = text.replace(r#","tables":{"dir":"/s/t","list":"/s/l"}"#, "");
    std::fs::write(dir.join(ORDER_FILE), old).unwrap();
    let watch = read_order(&dir).unwrap().unwrap().watch.unwrap();
    assert_eq!(watch.installed.unwrap().tables, None);
    let finish = Finish {
        changed: Some("變了".to_string()),
        compared: true,
        ..a_finish()
    };
    write_finish(&dir, &finish).unwrap();
    let text = std::fs::read_to_string(dir.join(RESULT_FILE)).unwrap();
    let want = r#","changed":"變了","compared":true}"#;
    assert_eq!(
        text,
        format!("{}{want}", FINISH_TEXT.strip_suffix('}').unwrap())
    );
    assert_eq!(read_finish(&dir).unwrap(), Some(finish));
}

/// 模型那兩欄：沒有就不寫（上面那支的固定字串沒有它），有就照抄、讀得回來。
#[test]
fn model_is_written_only_when_known() {
    let dir = temp_dir("model");
    let (model, asked) = (
        Some("claude-opus-5-6".to_string()),
        Some("opus".to_string()),
    );
    let beat = Beat {
        model: model.clone(),
        model_asked: asked.clone(),
        ..a_beat()
    };
    let finish = Finish {
        model,
        model_asked: asked,
        ..a_finish()
    };
    write_beat(&dir, &beat).unwrap();
    write_finish(&dir, &finish).unwrap();
    for name in [BEAT_FILE, RESULT_FILE] {
        let text = std::fs::read_to_string(dir.join(name)).unwrap();
        let want = r#""model":"claude-opus-5-6","model_asked":"opus""#;
        assert!(text.contains(want), "{name}：{text}");
    }
    assert_eq!(read_beat(&dir).unwrap(), Some(beat));
    assert_eq!(read_finish(&dir).unwrap(), Some(finish));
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
    let line = prompt_line(text, "00000000-0000-4001-8000-000000000002");
    assert!(!line.contains('\n'), "題目要擠成一行：{line}");
    assert_eq!(
        parse_prompt_line(&format!("{line}\n")).as_deref(),
        Some(text)
    );
    // 帶的 uuid 解得回來：假 AI 讀到題目時照它印「讀到了」。
    assert_eq!(
        parse_prompt_uuid(&line).as_deref(),
        Some("00000000-0000-4001-8000-000000000002")
    );
    assert_eq!(parse_prompt_line("就是一段字"), None);
    assert_eq!(parse_prompt_line(r#"{"type":"system","text":"x"}"#), None);
}

#[test]
fn classify_tells_the_kinds_of_line_apart() {
    let failed = Outcome::Failed {
        reason: "甲".to_string(),
    };
    let bad = |problems: &[&str]| {
        Line::BadResult(Box::new(BadForm {
            problems: problems.iter().map(ToString::to_string).collect(),
            ..BadForm::default()
        }))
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
            result_line(&Outcome::Passed { children: None }, None, &CriteriaSaid::default(), None),
            Line::Result(Outcome::Passed { children: None }, None, CriteriaSaid::default(), Box::default()),
        ),
        (
            "結果不過",
            result_line(&failed, None, &CriteriaSaid::default(), None),
            Line::Result(failed.clone(), None, CriteriaSaid::default(), Box::default()),
        ),
        (
            "結果沒做完",
            r#"{"type":"result","outcome":{"kind":"broken","reason":"乙"}}"#.to_string(),
            Line::Result(
                Outcome::Broken {
                    reason: "乙".to_string(),
                },
                None,
                CriteriaSaid::default(),
                Box::default(),
            ),
        ),
        (
            "結果過，帶完成條件與逐條結果",
            result_line(&Outcome::Passed { children: None }, None, &crit(), None),
            Line::Result(Outcome::Passed { children: None }, None, crit(), Box::default()),
        ),
        (
            "結果過，帶一份文字",
            result_line(&Outcome::Passed { children: None }, None, &CriteriaSaid::default(), Some(&serde_json::json!({"texts": [{"kind": "plan", "body": "甲"}]}))),
            Line::Result(
                Outcome::Passed { children: None },
                None,
                CriteriaSaid::default(),
                Box::new(FormSaid {
                    texts: vec![SaidText {
                        kind: "plan".to_string(),
                        body: "甲".to_string(),
                    }],
                    ..FormSaid::default()
                }),
            ),
        ),
        (
            "文字的種類不認得",
            r#"{"type":"result","outcome":{"kind":"passed"},"form":{"texts":[{"kind":"poem","body":"甲"}]}}"#.to_string(),
            bad(&["texts 第 1 筆的 kind 不認得：poem"]),
        ),
        (
            "逐條結果的 verdict 不認得",
            r#"{"type":"result","outcome":{"kind":"passed"},"criteria_check":[{"quote":"甲","verdict":"maybe","evidence":""}]}"#.to_string(),
            bad(&["完成條件或逐條結果的格式不對：unknown variant `maybe`, expected one of `met`, `not_met`, `cant_tell`"]),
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
            bad(&["outcome 的格式不對：missing field `reason`"]),
        ),
        (
            "結果沒有 outcome",
            r#"{"type":"result"}"#.to_string(),
            bad(&["outcome 沒填"]),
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

#[test]
fn old_messages_without_new_fields_still_read() {
    let dir = temp_dir("old-fields");
    std::fs::write(dir.join(ORDER_FILE), OLD_ORDER_TEXT).unwrap();
    std::fs::write(dir.join(RESULT_FILE), FINISH_TEXT).unwrap();
    let order = read_order(&dir).unwrap().unwrap();
    assert_eq!(order, an_order());
    assert_eq!(order.ai.kind, AiKind::Fake);
    assert_eq!(order.ai.cwd, None);
    assert!(!order.interrupted);
    assert!(!order.explain);
    assert_eq!(order.helpers, 0);
    assert_eq!(order.outage_wait_ms, None);
    // 出錯原值多兩欄之前寫的。
    let old: AiError =
        serde_json::from_str(r#"{"subtype":"success","api_error_status":500}"#).unwrap();
    assert_eq!((&old.terminal_reason, &old.api_error), (&None, &None));
    assert_eq!(old.outage(), None);
    assert_eq!(read_finish(&dir).unwrap().unwrap().conversation_id, None);
}

/// 接手審的那段：第一次多兩點（從頭審、逐條交代），之後幾次只有開頭與後兩點；沒換過人的題目一字不多。
#[test]
fn the_new_reviewer_is_told_what_to_do() {
    let mut order = an_order();
    let plain = prompt_text(&order);
    assert!(!plain.contains(TOOK_OVER_TITLE));
    let mut ask = |first| {
        order.took_over = Some(TookOver { after: 4, first });
        prompt_text(&order)
    };
    let (first, later) = (ask(true), ask(false));
    for text in [&first, &later] {
        assert!(text.contains("前一個審的 AI 累計退回 4 次還沒過，換你審。"));
        assert!(text.contains("標準跟平常一樣"));
        assert!(text.contains("這句不要寫進 reason"));
        assert_eq!(text.matches("少了測試").count(), 1, "前一個的原因只印一次");
    }
    for only_first in ["從頭審一遍", "那裡的每一條"] {
        assert!(first.contains(only_first) && !later.contains(only_first));
    }
}

#[test]
fn new_fields_are_written_when_set_and_read_back() {
    let dir = temp_dir("new-fields");
    let mut order = an_order();
    order.ai.env = BTreeMap::from([("A".to_string(), "1".to_string())]);
    order.ai.env_remove = vec!["B".to_string()];
    order.ai.cwd = Some(PathBuf::from("/w/j7"));
    order.interrupted = true;
    order.explain = true;
    order.helpers = 4;
    order.took_over = Some(TookOver {
        after: 6,
        first: true,
    });
    order.wait_after_result_ms = Some(300);
    order.outage_wait_ms = Some(0);
    order.collect = CollectKind::Git;
    order.control = Some(PathBuf::from("/d/foreman.db-repos/j7"));
    order.restore = true;
    write_order(&dir, &order).unwrap();
    let text = std::fs::read_to_string(dir.join(ORDER_FILE)).unwrap();
    for part in [
        r#""env":{"A":"1"}"#,
        r#""env_remove":["B"]"#,
        r#""cwd":"/w/j7""#,
        r#""interrupted":true"#,
        r#""explain":true"#,
        r#""helpers":4"#,
        r#""took_over":{"after":6,"first":true}"#,
        r#""wait_after_result_ms":300"#,
        r#""outage_wait_ms":0"#,
        r#""collect":"git""#,
        r#""control":"/d/foreman.db-repos/j7""#,
        r#""restore":true"#,
    ] {
        assert!(text.contains(part), "少了 {part}：{text}");
    }
    assert_eq!(read_order(&dir).unwrap(), Some(order));

    let mut finish = a_finish();
    finish.conversation_id = Some("abc".to_string());
    finish.ai_error = Some(AiError {
        terminal_reason: Some("api_error".to_string()),
        api_error: Some("connection_failed".to_string()),
        ..AiError::default()
    });
    write_finish(&dir, &finish).unwrap();
    let text = std::fs::read_to_string(dir.join(RESULT_FILE)).unwrap();
    assert!(text.contains(r#""conversation_id":"abc""#), "{text}");
    assert_eq!(read_finish(&dir).unwrap(), Some(finish));
}

#[test]
fn unknown_ai_kind_makes_the_order_unreadable() {
    let dir = temp_dir("unknown-kind");
    let text = ORDER_TEXT.replace(r#""kind":"fake""#, r#""kind":"robot""#);
    std::fs::write(dir.join(ORDER_FILE), text).unwrap();
    let (why, _) = bad_head(read_order(&dir).unwrap_err());
    assert!(why.contains("欄位不對"), "{why}");
}

#[test]
fn session_line_is_told_apart() {
    let cases: Vec<(&str, String, Line)> = vec![
        (
            "對話開了",
            session_line("8e60fbca"),
            Line::Session("8e60fbca".to_string()),
        ),
        ("沒有 id", r#"{"type":"session"}"#.to_string(), Line::Output),
        (
            "id 是空的",
            r#"{"type":"session","id":""}"#.to_string(),
            Line::Output,
        ),
        (
            "id 不是字串",
            r#"{"type":"session","id":3}"#.to_string(),
            Line::Output,
        ),
    ];
    for (name, line, want) in cases {
        assert_eq!(classify(&line), want, "{name}");
    }
}

#[test]
fn talks_round_trip_missing_is_empty_and_junk_is_unreadable() {
    let root = temp_dir("talks");
    assert_eq!(talks_path(&root, 7), root.join("j7-talks.json"));
    assert!(read_talks(&root, 7).unwrap().is_empty());

    remember(&root, 7, "寫程式", "id-1").unwrap();
    remember(&root, 7, "審查", "id-2").unwrap();
    remember(&root, 7, "寫程式", "id-3").unwrap();
    let want = BTreeMap::from([
        ("審查".to_string(), "id-2".to_string()),
        ("寫程式".to_string(), "id-3".to_string()),
    ]);
    assert_eq!(read_talks(&root, 7).unwrap(), want);
    assert_eq!(
        std::fs::read_to_string(talks_path(&root, 7)).unwrap(),
        r#"{"format":1,"talks":{"審查":"id-2","寫程式":"id-3"}}"#
    );
    // 別件工作是別的檔。
    assert!(read_talks(&root, 8).unwrap().is_empty());
    // 寫完沒有暫存檔。
    let names: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["j7-talks.json"]);

    std::fs::write(talks_path(&root, 7), "亂寫").unwrap();
    let (why, _) = bad_head(read_talks(&root, 7).unwrap_err());
    assert!(why.contains("不是合法 JSON"), "{why}");
    assert!(remember(&root, 7, "寫程式", "id-4").is_err());
}

/// 插話與題目的 uuid 解得回是哪一句、哪一輪；Claude Code 自己的訊息不認。
#[test]
fn chat_and_prompt_uuids_round_trip() {
    assert_eq!(chat_uuid(42), "00000000-0000-4000-8000-00000000002a");
    assert_eq!(parse_heard_id(&chat_uuid(42)), Some(HeardId::Chat(42)));
    assert_eq!(prompt_uuid(7, 1), "00000000-0000-4001-8001-000000000007");
    assert_eq!(parse_heard_id(&prompt_uuid(7, 1)), Some(HeardId::Prompt(1)));
    assert_eq!(parse_heard_id("cb30a633-3c98-4f88-8a15-137ec7a48418"), None);
}

/// 插話檔同名已在不重寫；讀回照編號排、暫存檔不讀、讀不懂的另外回；AI 說的話沒換行結尾的最後一行不算。
#[test]
fn say_heard_and_said_files() {
    let dir = temp_dir("chat-files");
    let line = |id, text: &str| ChatLine {
        id,
        text: text.to_string(),
        at: 1,
    };
    assert!(write_say(&dir, &line(12, "後")).unwrap());
    assert!(write_say(&dir, &line(3, "前")).unwrap());
    assert!(!write_say(&dir, &line(3, "改過")).unwrap());
    std::fs::write(dir.join("say/.4.json.tmp"), "寫一半").unwrap();
    std::fs::write(dir.join("say/5.json"), "壞的").unwrap();
    let (got, bad) = read_says(&dir);
    assert_eq!(got, vec![line(3, "前"), line(12, "後")]);
    assert_eq!(bad.len(), 1, "{bad:?}");
    let heard = HeardFile {
        format: 1,
        prompt_at: Some(9),
        heard: vec![Heard { id: 3, at: 10 }],
    };
    write_heard(&dir, &heard).unwrap();
    assert_eq!(read_heard(&dir).unwrap(), Some(heard));
    append_ai_said(
        &dir,
        &AiSaid {
            n: 1,
            at: 1,
            text: "甲".into(),
        },
    )
    .unwrap();
    std::fs::OpenOptions::new()
        .append(true)
        .open(dir.join(AI_SAID_FILE))
        .and_then(|mut f| std::io::Write::write_all(&mut f, br#"{"n":2,"at":2,"te"#))
        .unwrap();
    let said = read_ai_said(&dir).unwrap();
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].text, "甲");
}

/// 派工單的「先問控制程式」設定讀寫得回來；舊版派工單（沒這欄）讀成沒帶（Claude Code 那一種就不起，`claude.rs`）。
#[test]
fn order_guard_round_trips_and_old_orders_have_none() {
    let mut o = an_order();
    o.ai.guard = Some(foreman::guard::GuardSpec {
        places: foreman::guard::places::defaults(),
        read_only: false,
        hello_limit_ms: Some(10),
        fault: None,
    });
    let text = serde_json::to_string(&o).unwrap();
    assert!(
        text.contains(r#""places":[{"path":".ssh","read":true,"write":true"#),
        "{text}"
    );
    let back: Order = serde_json::from_str(&text).unwrap();
    assert_eq!(back, o);
    let old: Order = serde_json::from_str(OLD_ORDER_TEXT).unwrap();
    assert_eq!(old.ai.guard, None);
    // 位置只有最早那四欄的派工單：讀得懂、照舊擋。
    let place: foreman::guard::Place =
        serde_json::from_str(r#"{"path":".ssh","read":true,"write":true,"why":"SSH 金鑰"}"#)
            .unwrap();
    assert_eq!(place, foreman::guard::Place::secret(".ssh", "SSH 金鑰"));
}

/// 編輯器裡談過的筆記：沒有就不寫進派工單，沒有那一欄的舊派工單照讀、讀成沒有；有就讀得回來。
#[test]
fn old_orders_have_no_editor_note() {
    use foreman::worker::message::{EditorTalk, LeadBrief, OrderBrief};
    let old: OrderBrief = serde_json::from_str(r#"{"title":"t"}"#).unwrap();
    assert_eq!(old.editor_talk, None);
    assert!(!serde_json::to_string(&old).unwrap().contains("editor_talk"));
    let lead = serde_json::to_string(&LeadBrief::default()).unwrap();
    assert!(!lead.contains("editor_talk"), "{lead}");
    let back: LeadBrief = serde_json::from_str(&lead).unwrap();
    assert_eq!(back.editor_talk, None);
    let talk = EditorTalk {
        n: 2,
        at: 5,
        note: "談定：這樣做".to_string(),
        of_plan: true,
    };
    let new = OrderBrief {
        editor_talk: Some(talk),
        ..old
    };
    let text = serde_json::to_string(&new).unwrap();
    assert_eq!(serde_json::from_str::<OrderBrief>(&text).unwrap(), new);
}

/// 結果檔的 `again`：沒有就不寫（舊版讀的跟以前一字不差）、沒寫照讀，有就讀得回來。
#[test]
fn again_is_optional_in_the_result_file() {
    let none = serde_json::to_string(&a_finish()).unwrap();
    assert!(!none.contains("again"), "{none}");
    assert_eq!(serde_json::from_str::<Finish>(&none).unwrap(), a_finish());
    let some = Finish {
        again: vec!["結果讀不懂，請 AI 重交：outcome 沒填".to_string()],
        ..a_finish()
    };
    let text = serde_json::to_string(&some).unwrap();
    assert_eq!(serde_json::from_str::<Finish>(&text).unwrap(), some);
}

/// 不合格的太多、太長時截短：這些會送回給 AI、也寫進停下的原因。
#[test]
fn problems_are_capped() {
    let many: Vec<String> = (1..=23).map(|k| format!("第 {k} 條")).collect();
    let got = BadForm::new(many, None, CriteriaSaid::default(), FormSaid::default()).problems;
    assert_eq!(got.len(), 21);
    assert_eq!(got[19], "第 20 條");
    assert_eq!(got[20], "還有 3 處");
    let long = vec!["長".repeat(501)];
    let got = BadForm::new(long, None, CriteriaSaid::default(), FormSaid::default()).problems;
    assert_eq!(got[0], format!("{}…", "長".repeat(500)));
}

/// 最後一格交代的去處：舊派工單沒有 `settle`、舊結果沒有 `settled` 都照讀成沒有，沒有就不寫進派工單；
/// 寫錯的（兩種寫法都寫）整份當沒交、原因記著，其他部分照收，不算在讀不懂的那幾欄裡。
#[test]
fn settle_at_end_old_orders_and_results_read_without_it() {
    use foreman::worker::message::{FormSaid, OrderBrief, SaidSettled};
    use serde_json::json;
    let old: OrderBrief = serde_json::from_str(r#"{"title":"t"}"#).unwrap();
    assert_eq!(old.settle, None);
    let text = serde_json::to_string(&old).unwrap();
    assert!(!text.contains("settle"), "{text}");
    let handoff = json!([{"kind": "handoff", "body": "交接"}]);
    let (form, bad) = FormSaid::read(Some(&json!({ "texts": handoff })));
    assert!(bad.is_empty(), "{bad:?}");
    assert_eq!((form.settled, form.settled_bad), (None, None));
    let both = json!([{"said": [1], "topic": "主題", "body": "內容", "only_here": "這件"}]);
    let (form, bad) = FormSaid::read(Some(&json!({ "texts": handoff, "settled": both })));
    assert!(bad.is_empty(), "{bad:?}");
    assert_eq!(form.texts.len(), 1);
    assert!(
        form.settled_bad
            .as_deref()
            .is_some_and(|w| w.starts_with("settled 第 1 筆")),
        "{:?}",
        form.settled_bad
    );
    let one = json!([{"said": [1], "rows": [2], "only_here": "這件"}]);
    let (form, _) = FormSaid::read(Some(&json!({ "settled": one })));
    let want = SaidSettled {
        said: vec![1],
        rows: vec![2],
        only_here: Some("這件".to_string()),
        ..SaidSettled::default()
    };
    assert_eq!(form.settled, Some(vec![want]));
    assert_eq!(form.settled_bad, None);
}
