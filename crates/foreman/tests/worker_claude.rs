//! Claude Code 那一塊（`worker/claude.rs`）：輸出的每一行怎麼判、啟動參數、送進輸入的那一行、怎樣算被砍；
//! 再用一支假扮 Claude Code 的小腳本經過真的工人，確認結束碼與結果行合起來判得對。
//!
//! 邊界：判讀吃的行放在 tests/fixtures/claude/（一種一個小檔），是 2026-12-10 用 Claude Code 2.1.341 在工人底下
//! 實測錄下的行。放進 repo 前刪掉了用量、工具清單等判讀不讀的欄位，`cwd` 換成 `/work`，結果行 `result` 那一欄
//! （AI 講的話）與表格的 `reason` 換成「（略）」。檔名帶 `handmade` 的是拿錄到的行手改的（真的長相沒錄到）：
//! 出錯又填過、被擋又填過、有子工作、表格填錯、沒填表、沒寫原因、不是 success、用的是金鑰。
//! Claude Code 本身是假扮的腳本；工人程式、程序、檔、結束碼是真的。
//! 保護不到：真的 Claude Code 改了輸出格式或參數的意思（由 tests/claude_real.rs 守，要有人在本機跑）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod web_common;
mod worker_common;

use foreman::claude_versions::looks_like_key;
use foreman::guard::{GuardSpec, Layer, Verdict as Judged, places};
use foreman::worker::claude::{ClaudeCode, EXIT_SIGTERM, HELLO, RESULT_SCHEMA};
use foreman::worker::decoy;
use foreman::worker::launch::{Launcher, Talk};
use foreman::worker::line::Line;
use foreman::worker::message::{
    AiError, AiKind, Change, DeletedTest, FormSaid, Goes, Note, Order, OrderCriteria, Outcome,
    Quota, QuotaWindow, RESULT_FILE, SaidFile, SaidLeftover, SaidOption, SaidQuestion, SaidSettled,
    SaidSorted, SaidText, StartCheck, Summary, read_finish, write_order,
};
use foreman::worker::prevent::{EvidenceSaid, ItemSaid, OverSaid, PreventSaid};
use foreman_core::card::{Card, FIELDS};
use foreman_core::criteria::Verdict;
use foreman_core::decide::ChildSpec;
use foreman_core::said::{
    DROP_AS, EXPLAIN, LEFTOVER_KINDS, LEFTOVERS, LINE_NAMES, LINES_FOR, MOCKUP, SHOTS, SORTS,
    TEXT_KINDS,
};
use foreman_core::table::Value as FactValue;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use worker_common::{order, run_worker, temp_dir};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/claude");

/// 錄到的那兩段對話的編號。
const SCHEMA_TALK: &str = "8e60fbca-86ac-430e-8f3e-a0ee721af3c3";
const MISSING_TALK: &str = "db586085-a948-4c58-8001-93acb763a2a3";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{FIXTURES}/{name}.jsonl"))
        .unwrap_or_else(|e| panic!("讀不到 {name}.jsonl：{e}"))
}

/// 一列該判成什麼。
enum Want {
    Output,
    KeepAlive,
    Session(&'static str),
    Passed(Option<Vec<ChildSpec>>),
    Failed(&'static str),
    /// 沒做完，原因以這段字開頭。
    Broken(&'static str),
    /// 停下來問你，交了這麼多題。
    Asking(usize),
    BadResult,
    /// 讀到我們送的一句，帶這個 uuid。
    Heard(&'static str),
    /// 主 AI 收到一個工具結果（沒出錯、不是派小幫手），帶那次工具呼叫的編號。
    ToolDone(&'static str),
    /// Claude Code 自己擋下一次：工具、是它的哪一層、原因的開頭。
    Denied(&'static str, Option<&'static str>, &'static str),
    /// AI 說的一段話與「在做什麼」的備用。
    Said(&'static str, Option<&'static str>),
}

fn check(name: &str, got: &Line, want: &Want) {
    let ok = match (want, got) {
        (Want::Output, Line::Output) | (Want::KeepAlive, Line::KeepAlive) => true,
        (Want::Session(id), Line::Session(got)) => got == id,
        (Want::Passed(children), Line::Result(Outcome::Passed { children: got }, _, _, _)) => {
            got == children
        }
        (Want::Failed(reason), Line::Result(Outcome::Failed { reason: got }, _, _, _)) => {
            got == reason
        }
        (Want::Broken(head), Line::Result(Outcome::Broken { reason }, _, _, _)) => {
            reason.starts_with(head)
        }
        (Want::Asking(n), Line::Result(Outcome::Asking, _, _, said)) => said.questions.len() == *n,
        (Want::BadResult, Line::BadResult(_)) => true,
        (Want::Heard(id), Line::Heard(got)) => got == id,
        (Want::ToolDone(id), Line::ToolDone(got)) => {
            matches!(got.as_slice(), [b] if b.id == *id && !b.is_error && b.status.is_none())
        }
        (
            Want::Denied(tool, by, head),
            Line::Denied {
                tool: t,
                by: b,
                why,
                ..
            },
        ) => t == tool && b.as_deref() == *by && why.starts_with(head),
        (
            Want::Said(text, doing),
            Line::Said {
                text: t, doing: d, ..
            },
        ) => t == text && d.as_deref() == *doing,
        _ => false,
    };
    assert!(ok, "{name} 判成 {got:?}");
}

fn two_children() -> Vec<ChildSpec> {
    vec![
        ChildSpec {
            table: "review".to_string(),
            title: "審第一章".to_string(),
            facts: BTreeMap::from([("chapter".to_string(), FactValue::Int(1))]),
        },
        ChildSpec {
            table: "review".to_string(),
            title: "審第二章".to_string(),
            facts: BTreeMap::new(),
        },
    ]
}

/// 判讀表：設計的每一種至少一筆，由上往下先符合的算。
/// 「出錯但表格填過」那列判成沒做完：把出錯那一步移到看表格後面，這列會紅。
#[test]
fn every_recorded_line_is_classified() {
    let table: Vec<(&str, Want)> = vec![
        ("init", Want::Session(SCHEMA_TALK)),
        ("init-api-key-handmade", Want::Session(SCHEMA_TALK)),
        ("keep-alive", Want::KeepAlive),
        ("rate-limit", Want::Output),
        ("rate-limit-rejected-handmade", Want::Output),
        // 工具呼叫帶的說明當「在做什麼」的備用，沒有文字段。
        (
            "assistant-tool-use",
            Want::Said("", Some("Check whether a.txt already exists")),
        ),
        // 手寫：同一行有思考、文字、工具呼叫（2026-12-18 用 2.1.352 錄到的三種段落長相拼的）。
        (
            "assistant-text-handmade",
            Want::Said(
                "開始改匯出指令，先讀 export.py\n接著再看測試",
                Some("Read export.py"),
            ),
        ),
        // 2026-12-18 用 2.1.352 加 --replay-user-messages 錄：插話讀到時原樣回報我們給的 uuid。
        (
            "user-replay",
            Want::Heard("11111111-2222-4333-8444-555555555555"),
        ),
        // 同一次錄的工具結果：也是 user 那種行，但沒有 isReplay，不算讀到。
        (
            "user-tool-result",
            Want::ToolDone("toolu_01SRJb5CH4JMoGsz6iP7YMV8"),
        ),
        // 手寫：照 2026-10 一般對話紀錄錄到的撞用量上限助手訊息（兩種欄位名），判讀照一般輸出（`notes` 另記撞額度）。
        ("assistant-usage-limit-handmade", Want::Output),
        ("assistant-rate-limit-handmade", Want::Output),
        // 擋下當場那一行的四種（2026-12-22 用 2.1.354 錄，沒給判決那種照一般對話紀錄的句子手寫）。只有模型真的判了不准的才標 `auto_mode`。
        (
            "permission-denied",
            Want::Denied("Bash", None, "Permission for this tool use was denied."),
        ),
        (
            "permission-denied-model",
            Want::Denied("Bash", Some("auto_mode"), "[No rule named]"),
        ),
        (
            "permission-denied-no-verdict-handmade",
            Want::Denied(
                "Bash",
                None,
                "The server-side auto mode classifier gave no verdict",
            ),
        ),
        (
            "permission-denied-restricted",
            Want::Denied("Read", None, "/etc/hostname is outside"),
        ),
        // 模型有一次沒回判決：只有那個動作沒做，整件照算。整場都沒檢查、或沒見過的值：當成模型判斷沒開著。
        ("result-no-verdict-handmade", Want::Passed(None)),
        (
            "result-no-check-handmade",
            Want::Broken("Claude Code 的模型判斷沒開著（現在是 no_check_in_session）"),
        ),
        (
            "result-unknown-unchecked-handmade",
            Want::Broken("Claude Code 的模型判斷沒開著（現在是 something_new）"),
        ),
        // 2026-12-15 用 Claude Code 2.1.347 照新表格真跑錄的（交了做了什麼、改了哪些檔）。
        ("result-passed", Want::Passed(None)),
        ("result-passed-handmade", Want::Passed(None)),
        // 表格加了「做了什麼、改了哪些檔」之前錄的：說過卻沒交那兩欄，算讀不懂、不是過。
        ("result-passed-old-form", Want::BadResult),
        ("result-passed-denied-handmade", Want::Passed(None)),
        ("result-failed-denied", Want::Failed("（略）")),
        (
            "result-passed-children-handmade",
            Want::Passed(Some(two_children())),
        ),
        (
            "result-failed-no-reason-handmade",
            Want::Failed("（AI 沒寫原因）"),
        ),
        (
            "result-resume-missing",
            Want::Broken("接不回原本的對話（Claude Code 找不到 db586085-"),
        ),
        (
            "result-error-but-passed-handmade",
            Want::Broken("Claude Code 回報出錯：subtype=success、api_error_status=529"),
        ),
        // 手寫：結果行出錯、狀態碼 429（撞額度最可能的樣子之一，真撞時再換錄到的）。
        (
            "result-429-handmade",
            Want::Broken("Claude Code 回報出錯：subtype=success、api_error_status=429"),
        ),
        (
            "result-not-success-handmade",
            Want::Broken("Claude Code 回報出錯：subtype=error_max_turns"),
        ),
        // 表格每個欄位都填的一份（手改的）；下一列是 2026-12-17 用 2.1.351 照這份表格真跑錄的：停下來問兩題。
        (
            "result-form-full-handmade",
            Want::Passed(Some(two_children())),
        ),
        ("result-asking", Want::Asking(2)),
        ("result-outside-form-handmade", Want::BadResult),
        ("result-no-form-handmade", Want::BadResult),
        // 2026-12-24 用 2.1.358 接本機假伺服器錄：AI 每次都填不准的值，Claude Code 請它改到第 5 次放棄。
        ("result-form-retries", Want::BadResult),
        // 2026-12-15 用 2.1.347 錄：設定資料夾是空的（沒登入）時的結果行，算 Claude Code 回報出錯。
        (
            "result-logged-out",
            Want::Broken("Claude Code 回報出錯：subtype=success、api_error_status=（沒寫）"),
        ),
        // 2026-12-24 用 2.1.358 接本機假伺服器錄：伺服器回 500、連線被拒、回到一半斷掉。
        (
            "result-api-500",
            Want::Broken("Claude Code 回報出錯：subtype=success、api_error_status=500"),
        ),
        (
            "result-connection-refused",
            Want::Broken("Claude Code 回報出錯：subtype=success、api_error_status=（沒寫）"),
        ),
        (
            "result-cut-midway",
            Want::Broken("Claude Code 回報出錯：subtype=success、api_error_status=（沒寫）"),
        ),
        // 2026-12-15 錄：對話快滿、Claude Code 自己整理過一次時印的那行。判讀當一般輸出（`notes` 另外數次數）。
        ("compact-boundary", Want::Output),
    ];
    for (name, want) in &table {
        check(name, &ClaudeCode.classify(&fixture(name)), want);
    }
    // 資料夾裡每個 .jsonl 都要在表裡：多錄一種卻沒寫該判成什麼，這裡會紅。
    // `auth-status*.json` 不是輸出的行（是 `claude auth status --json` 的整份輸出），由 `account_from` 那支測試讀。
    let listed: Vec<&str> = table.iter().map(|(n, _)| *n).collect();
    for entry in std::fs::read_dir(FIXTURES).unwrap() {
        let file = entry.unwrap().file_name().into_string().unwrap();
        let Some(name) = file.strip_suffix(".jsonl") else {
            continue;
        };
        assert!(listed.contains(&name), "{file} 沒在判讀表裡");
    }
    // 不是 JSON、空行、對話編號是空的：當一般輸出。
    check("不是 JSON", &ClaudeCode.classify("hello\n"), &Want::Output);
    check("空行", &ClaudeCode.classify("\n"), &Want::Output);
    let empty_id = fixture("init").replace(SCHEMA_TALK, "");
    check("編號是空的", &ClaudeCode.classify(&empty_id), &Want::Output);
}

/// 結果檔要照抄的原值：開場那行的登入方式、不是 allowed 的額度狀態、Claude Code 自己回報出錯的結果行。
/// 錄到的兩行額度事件讀成的那份：5 小時用了 23%、7 天 21%，重算時間換成毫秒，原文留前 200 字。
fn quota_of(name: &str, status: &str) -> Quota {
    let window = |used, at: i64| QuotaWindow {
        used,
        resets_at: Some(at * 1000),
        status: Some("allowed".to_string()),
    };
    Quota {
        status: status.to_string(),
        resets_at: Some(1_796_889_000_000),
        limit: Some("five_hour".to_string()),
        windows: BTreeMap::from([
            ("five_hour".to_string(), window(23, 1_796_889_000)),
            ("seven_day".to_string(), window(21, 1_797_458_400)),
        ]),
        raw: fixture(name).trim_end().chars().take(200).collect(),
    }
}

/// 出錯的判斷跟 `classify` 同一個：判成「Claude Code 回報出錯」的每一列都抄得到原值，其他結果行抄不到。
#[test]
fn notes_copy_raw_values() {
    let err = |subtype: &str, status: Option<i64>, startup: Option<&str>| {
        vec![Note::AiError(AiError {
            subtype: Some(subtype.to_string()),
            api_error_status: status,
            startup_failure_reason: startup.map(str::to_string),
            ..AiError::default()
        })]
    };
    let api = |status: Option<i64>, kind: Option<&str>| {
        vec![Note::AiError(AiError {
            subtype: Some("success".to_string()),
            api_error_status: status,
            terminal_reason: Some("api_error".to_string()),
            api_error: kind.map(str::to_string),
            ..AiError::default()
        })]
    };
    let rows: Vec<(&str, Vec<Note>)> = vec![
        (
            "init",
            vec![
                Note::ApiKeySource("none".to_string()),
                Note::Model("claude-haiku-5-5".to_string()),
            ],
        ),
        (
            "init-api-key-handmade",
            vec![
                Note::ApiKeySource("ANTHROPIC_API_KEY".to_string()),
                Note::Model("claude-haiku-5-5".to_string()),
            ],
        ),
        (
            "rate-limit",
            vec![Note::Quota(quota_of("rate-limit", "allowed"))],
        ),
        (
            "rate-limit-rejected-handmade",
            vec![
                Note::RateLimited("rejected".to_string()),
                Note::Quota(quota_of("rate-limit-rejected-handmade", "rejected")),
            ],
        ),
        ("result-passed-handmade", vec![]),
        ("result-failed-denied", vec![]),
        ("result-error-but-passed-handmade", api(Some(529), None)),
        // 撞額度的另外兩種判法（不是額度事件）：結果行 429、助手訊息寫用量上限。拿掉 `claude.rs` 的 429 那支或
        // `usage_limit`，這三列會紅。
        ("result-429-handmade", {
            let mut v = api(Some(429), None);
            v.push(Note::QuotaRefused {
                raw: fixture("result-429-handmade").trim_end().to_string(),
                resets_at: None,
            });
            v
        }),
        (
            "assistant-usage-limit-handmade",
            vec![Note::QuotaRefused {
                raw: fixture("assistant-usage-limit-handmade")
                    .trim_end()
                    .to_string(),
                resets_at: Some(1_797_000_000_000),
            }],
        ),
        (
            "assistant-rate-limit-handmade",
            vec![Note::QuotaRefused {
                raw: fixture("assistant-rate-limit-handmade")
                    .trim_end()
                    .to_string(),
                resets_at: None,
            }],
        ),
        (
            "result-not-success-handmade",
            vec![Note::AiError(AiError {
                subtype: Some("error_max_turns".to_string()),
                terminal_reason: Some("completed".to_string()),
                ..AiError::default()
            })],
        ),
        (
            "result-resume-missing",
            err(
                "error_during_execution",
                None,
                Some("resume_target_not_found"),
            ),
        ),
        ("result-logged-out", api(None, Some("no_credential"))),
        ("result-api-500", api(Some(500), None)),
        (
            "result-connection-refused",
            api(None, Some("connection_failed")),
        ),
        ("result-cut-midway", api(None, Some("unexpected_response"))),
        ("compact-boundary", vec![Note::Compacted]),
        ("keep-alive", vec![]),
    ];
    for (name, want) in rows {
        assert_eq!(ClaudeCode.notes(&fixture(name)), want, "{name}");
    }
    assert!(ClaudeCode.notes("hello\n").is_empty());
}

/// 開場行的模型：去頭尾空白、只取第一行、最多 100 字；沒寫、空的、不是字串都當沒寫，不猜。
#[test]
fn model_is_copied_from_the_init_line() {
    let long = "x".repeat(101);
    let cut = format!("{}…", "x".repeat(100));
    let rows: [(Value, Option<&str>); 7] = [
        ("claude-opus-5-6".into(), Some("claude-opus-5-6")),
        (" claude-opus-5-6 \n別的".into(), Some("claude-opus-5-6")),
        (long.into(), Some(&cut)),
        ("".into(), None),
        (" \n ".into(), None),
        (7.into(), None),
        (Value::Null, None),
    ];
    let mut init: Value = serde_json::from_str(&fixture("init")).unwrap();
    let models = |init: &Value| -> Vec<Note> {
        let mut notes = ClaudeCode.notes(&init.to_string());
        notes.retain(|n| matches!(n, Note::Model(_)));
        notes
    };
    for (raw, want) in rows {
        init["model"] = raw.clone();
        let want = Vec::from_iter(want.map(|m| Note::Model(m.to_string())));
        assert_eq!(models(&init), want, "{raw}");
    }
    init.as_object_mut().unwrap().remove("model");
    assert_eq!(models(&init), [], "沒有這一欄");
}

/// 經過真的工人：三樣原值寫進結果檔（額度狀態併進出錯原值）；過的結果只有登入方式與收到結果的時間。
/// 拿掉工人記這三樣的那段，這列會紅。
#[test]
fn notes_reach_the_result_file() {
    let root = temp_dir("claude-said");
    let body = "cat \"$F/init.jsonl\" \"$F/rate-limit-rejected-handmade.jsonl\" \"$F/result-error-but-passed-handmade.jsonl\"; cat > /dev/null";
    let dir = prepare(&root, &fake_claude(&root, body), |_| {});
    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = read_finish(&dir).unwrap().unwrap();
    assert_eq!(
        f.ai_error,
        Some(AiError {
            subtype: Some("success".to_string()),
            api_error_status: Some(529),
            startup_failure_reason: None,
            rate_limit: Some("rejected".to_string()),
            terminal_reason: Some("api_error".to_string()),
            api_error: None,
        })
    );
    assert_eq!(f.api_key_source.as_deref(), Some("none"));
    assert!(f.result_line_at.is_some_and(|t| t >= before), "{f:?}");

    let root = temp_dir("claude-said-ok");
    let body = "cat \"$F/init.jsonl\" \"$F/rate-limit-rejected-handmade.jsonl\" \"$F/result-passed-handmade.jsonl\"; cat > /dev/null";
    let dir = prepare(&root, &fake_claude(&root, body), |_| {});
    assert_eq!(run_worker(&dir).code, Some(0));
    let f = read_finish(&dir).unwrap().unwrap();
    assert_eq!(f.ai_error, None);
    assert_eq!(f.api_key_source.as_deref(), Some("none"));
    assert!(f.result_line_at.is_some());
}

/// 讀不懂的結果寫得出哪一格、為什麼，其他讀得懂的部分留著（重交時漏掉的拿它補）。
#[test]
fn unreadable_results_say_which_field() {
    let base: Value = serde_json::from_str(&fixture("result-passed-handmade")).unwrap();
    let bad = |form: Value| {
        let mut line = base.clone();
        line["structured_output"] = form;
        match ClaudeCode.classify(&line.to_string()) {
            Line::BadResult(bad) => *bad,
            other => panic!("{line} 判成 {other:?}"),
        }
    };
    let file = json!([{"path": "a", "change": "added"}]);
    let rows = [
        (Value::Null, "沒有交結果表"),
        (json!({"did": "x", "files": []}), "outcome 沒填"),
        (
            json!({"outcome": "done", "did": "x", "files": []}),
            "outcome 是 done，要是 passed、failed、asking 其中一個",
        ),
        (json!({"outcome": "passed"}), "did 與 files 沒填"),
        (
            json!({"outcome": "passed", "did": "x"}),
            "files 沒填（沒有改檔就交空清單）",
        ),
        (
            json!({"outcome": "passed", "files": []}),
            "did 沒填或不是文字",
        ),
        (
            json!({"outcome": "passed", "did": "x", "files": [file[0], {"path": "b", "change": "renamed"}]}),
            "files 第 2 筆的格式不對：unknown variant `renamed`, expected one of `added`, `modified`, `deleted`",
        ),
        (
            json!({"outcome": "passed", "did": "x", "files": file, "children": [{"table": "t"}]}),
            "children 第 1 筆的格式不對：missing field `title`",
        ),
        (
            json!({"outcome": "passed", "did": "x", "files": file, "children": [["t", "x", {}]]}),
            "children 第 1 筆的格式不對：要是物件",
        ),
        (
            json!({"outcome": "passed", "did": "x", "files": file, "criteria": "一條"}),
            "criteria 的格式不對：要是清單",
        ),
        (
            json!({"outcome": "asking"}),
            "outcome 是 asking，questions 卻沒有題目",
        ),
    ];
    for (form, want) in rows {
        assert_eq!(bad(form.clone()).problems, vec![want], "{form}");
    }

    // 兩格壞：兩條都寫；三筆刪掉的測試壞一筆，好的兩筆、改檔清單、完成條件都留著。
    let got = bad(json!({
        "outcome": "passed", "did": "x", "files": file, "criteria": ["一條"],
        "criteria_check": [{"quote": "q", "verdict": "maybe", "evidence": "e"}],
        "texts": [{"kind": "plan", "body": "全文"}],
        "deleted_tests": [{"test": "t1", "why": "w1"}, {"test": "t2", "why": " "}, {"test": "t3", "why": "w3"}],
    }));
    assert_eq!(
        got.problems,
        vec![
            "deleted_tests 第 2 筆的 why 是空的",
            "criteria_check 第 1 筆的格式不對：unknown variant `maybe`, expected one of `met`, `not_met`, `cant_tell`",
        ]
    );
    assert_eq!(got.files.unwrap().files.len(), 1);
    assert_eq!(got.crit.criteria, Some(vec!["一條".to_string()]));
    assert_eq!(got.form.texts[0].body, "全文");
    let kept: Vec<&str> = (got.form.deleted_tests.iter())
        .map(|d| d.test.as_str())
        .collect();
    assert_eq!(kept, ["t1", "t3"]);

    // Claude Code 請 AI 改到放棄：照它寫的原句；沒寫原句也說得出是什麼事。
    let Line::BadResult(got) = ClaudeCode.classify(&fixture("result-form-retries")) else {
        panic!("應該是讀不懂");
    };
    assert!(
        got.problems[0].contains("/outcome: must be equal to one of"),
        "{got:?}"
    );
    let mut line: Value = serde_json::from_str(&fixture("result-form-retries")).unwrap();
    line["errors"] = json!([]);
    let Line::BadResult(got) = ClaudeCode.classify(&line.to_string()) else {
        panic!("應該是讀不懂");
    };
    assert_eq!(got.problems, vec!["結果表填了幾次都不合格式"]);
    // 同一行又說模型判斷沒開著：停下，不能再叫 AI 重交。
    line["permission_denials"] =
        json!([{"tool_name": "Bash", "auto_mode_unchecked": "no_check_in_session"}]);
    assert!(matches!(
        ClaudeCode.classify(&line.to_string()),
        Line::Result(Outcome::Broken { reason }, ..) if reason.contains("模型判斷沒開著")
    ));
    // 沒登入的停下原因看得到是沒登入（跟斷線只差這一欄）。
    let Line::Result(Outcome::Broken { reason }, ..) =
        ClaudeCode.classify(&fixture("result-logged-out"))
    else {
        panic!("沒登入應該停下");
    };
    assert!(reason.contains("api_error=no_credential"), "{reason}");
}

/// 接不回對話的原因寫出是哪一段；表格外的字、子工作少標題都算讀不懂。
#[test]
fn odd_results_are_explained() {
    let Line::Result(Outcome::Broken { reason }, _, _, _) =
        ClaudeCode.classify(&fixture("result-resume-missing"))
    else {
        panic!("接不回對話沒判成沒做完");
    };
    assert_eq!(
        reason,
        format!("接不回原本的對話（Claude Code 找不到 {MISSING_TALK}）")
    );
    let passed: Value = serde_json::from_str(&fixture("result-passed-handmade")).unwrap();
    // 子工作那幾列都帶齊「做了什麼、改了哪些檔」，讀不懂只因為子工作的形狀。
    for (what, form) in [
        (
            "子工作少標題",
            r#"{"outcome":"passed","did":"x","files":[],"children":[{"table":"t"}]}"#,
        ),
        (
            "子工作不是清單",
            r#"{"outcome":"passed","did":"x","files":[],"children":{"table":"t"}}"#,
        ),
        (
            "facts 不是物件",
            r#"{"outcome":"passed","did":"x","files":[],"children":[{"table":"t","title":"x","facts":3}]}"#,
        ),
        ("表格不是物件", r#""passed""#),
        // 說過卻沒交「做了什麼、改了哪些檔」、或交的形狀不對：讀不懂，不是過。
        ("缺 did", r#"{"outcome":"passed","files":[]}"#),
        ("缺 files", r#"{"outcome":"passed","did":"x"}"#),
        ("did 不是字串", r#"{"outcome":"passed","did":3,"files":[]}"#),
        (
            "change 不在三種裡",
            r#"{"outcome":"passed","did":"x","files":[{"path":"a","change":"renamed"}]}"#,
        ),
        (
            "files 少 path",
            r#"{"outcome":"passed","did":"x","files":[{"change":"added"}]}"#,
        ),
        (
            "bulk_dirs 不是清單",
            r#"{"outcome":"passed","did":"x","files":[],"bulk_dirs":"build/"}"#,
        ),
    ] {
        let mut line = passed.clone();
        line["structured_output"] = serde_json::from_str(form).unwrap();
        assert!(
            matches!(ClaudeCode.classify(&line.to_string()), Line::BadResult(_)),
            "{what}"
        );
    }
    // 起不來的其他原因照原值寫出來。
    let mut line: Value = serde_json::from_str(&fixture("result-resume-missing")).unwrap();
    line["startup_failure_reason"] = "something_new".into();
    check(
        "其他起不來的原因",
        &ClaudeCode.classify(&line.to_string()),
        &Want::Broken("Claude Code 起不來：something_new"),
    );
}

/// 真錄的新表格結果行讀得出 Claude Code 交的改檔清單：新增 d.txt、改過 e.txt。
#[test]
fn recorded_line_carries_files_said() {
    let Line::Result(Outcome::Passed { .. }, Some(said), _, _) =
        ClaudeCode.classify(&fixture("result-passed"))
    else {
        panic!("真錄的結果行應該讀出改檔清單");
    };
    assert!(!said.did.is_empty());
    assert_eq!(
        said.files,
        vec![
            SaidFile {
                path: "d.txt".to_string(),
                change: Change::Added
            },
            SaidFile {
                path: "e.txt".to_string(),
                change: Change::Modified
            },
        ]
    );
}

/// 交了「做了什麼、改了哪些檔」讀得出來（`bulk_dirs` 選填）；說不過時有交就讀、沒交或形狀不對不算錯。
#[test]
fn files_said_is_read() {
    let passed: Value = serde_json::from_str(&fixture("result-passed-handmade")).unwrap();
    let with = |form: &str| {
        let mut line = passed.clone();
        line["structured_output"] = serde_json::from_str(form).unwrap();
        ClaudeCode.classify(&line.to_string())
    };
    let Line::Result(Outcome::Passed { .. }, Some(said), _, _) = with(
        r#"{"outcome":"passed","did":"寫了 a","files":[{"path":"a.txt","change":"added"},{"path":"b","change":"deleted"}],"bulk_dirs":["build/"]}"#,
    ) else {
        panic!("應該讀出說法");
    };
    assert_eq!(said.did, "寫了 a");
    assert_eq!(
        said.files,
        vec![
            SaidFile {
                path: "a.txt".to_string(),
                change: Change::Added
            },
            SaidFile {
                path: "b".to_string(),
                change: Change::Deleted
            },
        ]
    );
    assert_eq!(said.bulk_dirs, vec!["build/"]);

    let Line::Result(Outcome::Failed { .. }, Some(said), _, _) =
        with(r#"{"outcome":"failed","reason":"r","did":"試了","files":[]}"#)
    else {
        panic!("說不過時有交就讀");
    };
    assert_eq!(said.did, "試了");
    for form in [
        r#"{"outcome":"failed","reason":"r"}"#,
        r#"{"outcome":"failed","reason":"r","did":3,"files":[]}"#,
    ] {
        assert!(
            matches!(with(form), Line::Result(Outcome::Failed { .. }, None, _, _)),
            "{form}"
        );
    }
}

/// 完成條件那兩欄：交得對時 `Line::Result` 第三欄讀得出來（抄的原文照原樣，全形標點不動）；
/// 逐條結果的 verdict 不在 met／not_met／cant_tell 裡、形狀不對時整行讀不懂（不會被當成過）。
#[test]
fn criteria_fields_are_read() {
    let passed: Value = serde_json::from_str(&fixture("result-passed-handmade")).unwrap();
    let with = |extra: &str| {
        let mut line = passed.clone();
        let mut form: Value =
            serde_json::from_str(r#"{"outcome":"passed","did":"判了","files":[]}"#).unwrap();
        let extra: Value = serde_json::from_str(extra).unwrap();
        for (k, v) in extra.as_object().unwrap() {
            form[k] = v.clone();
        }
        line["structured_output"] = form;
        ClaudeCode.classify(&line.to_string())
    };
    let Line::Result(Outcome::Passed { .. }, Some(_), crit, _) = with(
        r#"{"criteria":["a.txt 的內容是 alpha"],"criteria_check":[
            {"quote":"a.txt 的內容是 alpha","verdict":"met","evidence":"cat a.txt"},
            {"quote":"讀這份檔的人看了會覺得滿意。","verdict":"cant_tell","evidence":"看不出來"}]}"#,
    ) else {
        panic!("完成條件與逐條結果應該讀得出來");
    };
    assert_eq!(
        crit.criteria,
        Some(vec!["a.txt 的內容是 alpha".to_string()])
    );
    let checks = crit.check.unwrap();
    assert_eq!(checks.len(), 2);
    assert_eq!(checks[0].verdict, Verdict::Met);
    assert_eq!(checks[1].quote, "讀這份檔的人看了會覺得滿意。");
    assert_eq!(checks[1].verdict, Verdict::CantTell);
    assert_eq!(checks[1].evidence, "看不出來");
    // 沒交那兩欄：第三欄是空的，照樣是過。
    let Line::Result(Outcome::Passed { .. }, _, none, _) = with("{}") else {
        panic!("沒交完成條件也是讀得懂的結果");
    };
    assert_eq!(none.criteria, None);
    assert_eq!(none.check, None);
    for bad in [
        r#"{"criteria_check":[{"quote":"q","verdict":"maybe","evidence":"e"}]}"#,
        r#"{"criteria_check":[{"quote":"q","verdict":"MET","evidence":"e"}]}"#,
        r#"{"criteria_check":[{"quote":"q","verdict":"met"}]}"#,
        r#"{"criteria_check":{"quote":"q","verdict":"met","evidence":"e"}}"#,
        r#"{"criteria":"a.txt 的內容是 alpha"}"#,
    ] {
        assert!(matches!(with(bad), Line::BadResult(_)), "{bad}");
    }
}

/// 表格裡出現的每個欄位（連巢狀的）：照 `properties`、`items` 往下走，寫成 `questions[].options[].key` 這種路徑。
fn schema_paths(schema: &Value, at: &str, out: &mut BTreeSet<String>) {
    for (name, inner) in schema["properties"].as_object().into_iter().flatten() {
        let path = format!("{at}{name}");
        schema_paths(inner, &format!("{path}."), out);
        schema_paths(&inner["items"], &format!("{path}[]."), out);
        out.insert(path);
    }
}

/// 一份填好的表格裡出現的每個欄位，寫法同上。`facts` 底下是工作自己的資料名，不往下走。
fn filled_paths(form: &Value, at: &str, out: &mut BTreeSet<String>) {
    for (name, inner) in form.as_object().into_iter().flatten() {
        let path = format!("{at}{name}");
        if name != "facts" {
            filled_paths(inner, &format!("{path}."), out);
            for item in inner.as_array().into_iter().flatten() {
                filled_paths(item, &format!("{path}[]."), out);
            }
        }
        out.insert(path);
    }
}

/// 交件表格跟代號清單、跟讀的程式對得上：文字種類、短句名字等於 `foreman_core::said` 那份；
/// 樣本 `result-form-full-handmade` 每個欄位都填了（表格加一欄、樣本沒跟上就紅）。
#[test]
fn the_form_matches_the_shared_lists() {
    let schema: Value = serde_json::from_str(RESULT_SCHEMA).unwrap();
    let texts = &schema["properties"]["texts"]["items"]["properties"]["kind"]["enum"];
    // 講解不在 `TEXT_KINDS`（步驟表不能叫別格交它），表格要另外收。
    assert!(!TEXT_KINDS.contains(&EXPLAIN));
    assert_eq!(texts, &serde_json::json!([TEXT_KINDS, &[EXPLAIN]].concat()));
    let left = &schema["properties"]["leftovers"]["items"]["properties"];
    assert_eq!(left["kind"]["enum"], serde_json::json!(LEFTOVER_KINDS));
    let sorts: Vec<&str> = SORTS.iter().map(|(code, ..)| *code).collect();
    let sorted = &schema["properties"]["said_sorted"]["items"]["properties"];
    assert_eq!(sorted["kind"]["enum"], serde_json::json!(sorts));
    assert_eq!(left["drop_as"]["enum"], serde_json::json!(DROP_AS));
    let summary: BTreeSet<&str> = schema["properties"]["summary"]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    // 另外兩句在表格的別處：`did`、`deleted_tests` 是最上層的欄位。
    let elsewhere = ["did", "deleted_tests"];
    assert!(elsewhere.iter().all(|n| !schema["properties"][n].is_null()));
    let want: BTreeSet<&str> = LINE_NAMES
        .iter()
        .copied()
        .filter(|n| !elsewhere.contains(n))
        .collect();
    assert_eq!(summary, want, "summary 的欄位跟 LINE_NAMES 對不上");
    let card = &schema["properties"]["summary"]["properties"]["card"]["properties"];
    let card: BTreeSet<&str> = (card.as_object().unwrap().keys())
        .map(String::as_str)
        .collect();
    let fields: BTreeSet<&str> = FIELDS.iter().map(|(key, ..)| *key).collect();
    assert_eq!(card, fields, "說明卡的欄位跟 card::FIELDS 對不上");

    let (mut all, mut filled) = (BTreeSet::new(), BTreeSet::new());
    schema_paths(&schema, "", &mut all);
    let full: Value = serde_json::from_str(&fixture("result-form-full-handmade")).unwrap();
    filled_paths(&full["structured_output"], "", &mut filled);
    assert_eq!(filled, all, "填滿的那份樣本跟表格的欄位對不上");
    println!("交件表格 {} 個欄位，填滿的樣本都有", all.len());
}

/// 講解交壞了（空白、交兩份）只當沒交、留第一份，不讓說「過」的整份審查變成讀不懂；別種文字交壞照舊讀不懂。
#[test]
fn a_broken_explanation_never_spoils_the_review() {
    let read = |texts: Value| {
        let mut line: Value = serde_json::from_str(&fixture("result-form-full-handmade")).unwrap();
        line["structured_output"]["texts"] = texts;
        ClaudeCode.classify(&line.to_string())
    };
    let one = |kind: &str, body: &str| serde_json::json!({"kind": kind, "body": body});
    let review = one("review", "沒有要改的");
    for (more, kept) in [
        (vec![one(EXPLAIN, " \n")], None),
        (
            vec![one(EXPLAIN, "第一份"), one(EXPLAIN, "第二份")],
            Some("第一份"),
        ),
        (vec![one(EXPLAIN, ""), one(EXPLAIN, "好的")], Some("好的")),
    ] {
        let texts: Vec<Value> = std::iter::once(review.clone())
            .chain(more.clone())
            .collect();
        let Line::Result(Outcome::Passed { .. }, _, _, form) = read(texts.into()) else {
            panic!("講解交壞了，審查不能跟著不算：{more:?}");
        };
        assert_eq!(form.texts[0].body, "沒有要改的");
        let got = form.texts.iter().find(|t| t.kind == EXPLAIN);
        assert_eq!(got.map(|t| t.body.as_str()), kept, "{more:?}");
        assert_eq!(form.texts.len(), 1 + usize::from(kept.is_some()));
    }
    let twice = read(serde_json::json!([review, review]));
    assert!(
        !matches!(twice, Line::Result(Outcome::Passed { .. }, ..)),
        "{twice:?}"
    );
}

/// 每個新欄位都填的那一份，逐欄讀得對；經過真的工人寫進結果檔、讀回來一樣。
#[test]
fn every_form_field_is_read_and_reaches_the_result_file() {
    let text = |s: &str| Some(s.to_string());
    let goes = |key: &str, text: &str, outcome: &str, goes: Goes| SaidOption {
        key: key.to_string(),
        text: text.to_string(),
        outcome: outcome.to_string(),
        recommended: false,
        goes: Some(goes),
    };
    let want = FormSaid {
        texts: vec![
            SaidText {
                kind: "plan".to_string(),
                body: "# 計畫\n1. 加匯出指令".to_string(),
            },
            SaidText {
                kind: "handoff".to_string(),
                body: "接著做測試".to_string(),
            },
            SaidText {
                kind: "explain".to_string(),
                body: "## 這是什麼\n一個匯出指令".to_string(),
            },
        ],
        summary: Summary {
            asks: text("這樣做可以嗎"),
            want: text("待辦清單帶得走"),
            intended: text("加一個匯出指令"),
            how: Some(vec!["加指令".to_string(), "加測試".to_string()]),
            not_doing: text("不改儲存格式"),
            review_note: text("審了一輪，沒有剩下的"),
            look_first: text("不用"),
            mockup_first: text("多一顆按鈕"),
            outcome: text("多一個匯出指令"),
            changes: text("新增 export"),
            checks: text("12 個測試全過"),
            delivered: text("匯出指令做好了"),
            card: Some(Card {
                name: text("待辦清單｜匯出"),
                change: text("清單帶得走"),
                origin: text("換電腦時清單帶不走。"),
                progress: text("匯出指令寫好了。"),
                stuck: text("要你選檔案格式。"),
                todo: text("選一種格式"),
                after: text("選好就接著做。"),
                note: text("舊的清單不受影響。"),
                ..Card::default()
            }),
        },
        mockups: vec!["mock/home-1000.png".to_string()],
        deleted_tests: vec![DeletedTest {
            test: "test_old".to_string(),
            why: "那個功能拿掉了".to_string(),
        }],
        leftovers: Some(vec![SaidLeftover {
            what: "匯出的檔名還是英文".to_string(),
            why: "使用者看不懂是什麼檔".to_string(),
            kind: "drop".to_string(),
            kind_why: "工作 7 正在改檔名".to_string(),
            advice: "等工作 7 合併".to_string(),
            drop_as: text("taken"),
            by_job: Some(7),
            wait_job: Some(8),
            look_on: text("2026-01-31"),
            block: text("匯出的檔"),
            block_why: text("都在改匯出的檔名"),
            join_block: Some(5),
            same_as: Some(3),
            other_project: text("findmybook"),
        }]),
        chores_done: vec![1],
        chores_skipped: vec![2],
        start_check: Some(StartCheck {
            go: false,
            why: "檔名要使用者選".to_string(),
            look_on: text("2026-02-28"),
        }),
        prevent: Some(PreventSaid {
            items: vec![ItemSaid {
                title: "匯出沒先問格式".to_string(),
                happened: "做完才發現使用者要的是 CSV".to_string(),
                evidence: vec![EvidenceSaid {
                    setback: Some(1),
                    text: text("review"),
                    link: text("https://github.com/a/b/pull/1"),
                    file: text("log.txt"),
                    line: Some(3),
                    say: text("退回的那一次"),
                }],
                again: "任何要產出檔案的工作".to_string(),
                make: "rule".to_string(),
                proposal: "產出檔案前先問格式。".to_string(),
                scope: "all".to_string(),
                same_as: Some(4),
                setbacks: vec![1],
            }],
            none_why: text("沒有值得防的"),
            passed_over: vec![OverSaid {
                n: 2,
                why: "機器剛好重開".to_string(),
            }],
            bad: None,
        }),
        said_sorted: Some(vec![SaidSorted {
            words: vec![1, 2],
            kind: "talking".to_string(),
            gist: text("沒貨的排哪"),
            change: Some(2),
            change_row: Some(1),
        }]),
        said_sorted_bad: None,
        settled: Some(vec![
            SaidSettled {
                said: vec![1],
                rows: vec![1],
                topic: text("匯出格式"),
                body: text("先做 CSV"),
                replace: true,
                only_here: None,
            },
            SaidSettled {
                said: vec![3],
                only_here: text("只有這次示範用"),
                ..SaidSettled::default()
            },
        ]),
        settled_bad: None,
        opinion: Some(serde_json::from_value(serde_json::json!({"conclusion": "先做 CSV 匯出", "questions": [{"text": "要不要順便做 JSON？", "options": [
            {"key": "yes", "text": "要", "outcome": "多花半天", "recommended": false},
            {"key": "no", "text": "先不做", "outcome": "記下來，有人要再做", "recommended": true},
        ]}]})).unwrap()),
        questions: vec![SaidQuestion {
            text: "匯出成哪種格式？".to_string(),
            context: text("兩種都做得到"),
            options: vec![
                SaidOption {
                    key: "csv".to_string(),
                    text: "CSV".to_string(),
                    outcome: "Excel 打得開".to_string(),
                    recommended: true,
                    goes: None,
                },
                SaidOption {
                    key: "json".to_string(),
                    text: "JSON".to_string(),
                    outcome: "程式好讀".to_string(),
                    recommended: false,
                    goes: None,
                },
                goes(
                    "vendor",
                    "等廠商",
                    "等廠商回覆再做",
                    Goes::Outside {
                        what: "廠商回覆".to_string(),
                    },
                ),
                goes(
                    "tell",
                    "等你說",
                    "你說好了再做",
                    Goes::Notice {
                        what: "格式定了".to_string(),
                    },
                ),
                goes(
                    "later",
                    "延後",
                    "過年後再做",
                    Goes::Date {
                        date: "2027-02-15".to_string(),
                    },
                ),
                goes(
                    "after",
                    "等改檔名那件",
                    "那件做完再做",
                    Goes::Job { job: 7 },
                ),
                goes("hold", "先停著", "你恢復才做", Goes::Pause),
                goes("drop", "不做", "移到已結束", Goes::End),
            ],
            default: "csv".to_string(),
            due_hours: 24,
            undoable: true,
            needs_you: Some(false),
            why: text("店員每天看的就是這個數字"),
            redo: text("抓榜單那段"),
        }],
    };
    let Line::Result(Outcome::Passed { .. }, Some(_), _, form) =
        ClaudeCode.classify(&fixture("result-form-full-handmade"))
    else {
        panic!("填滿的那份應該算過");
    };
    assert_eq!(*form, want);

    let root = temp_dir("claude-form");
    let run = |name: &str| {
        let root = root.join(name);
        std::fs::create_dir_all(&root).unwrap();
        let body = format!("cat \"$F/init.jsonl\" \"$F/{name}.jsonl\"; cat > /dev/null");
        let dir = prepare(&root, &fake_claude(&root, &body), |_| {});
        assert_eq!(run_worker(&dir).code, Some(0));
        read_finish(&dir).unwrap().unwrap()
    };
    assert_eq!(run("result-form-full-handmade").form, Some(want));
    // 都沒交：結果檔沒有這一欄。
    assert_eq!(run("result-passed").form, None);
    // 停下來問的：結果是「問你」（不算沒做完），兩題照問的順序都在結果檔。
    let asked = run("result-asking");
    assert_eq!(asked.outcome, Outcome::Asking, "{asked:?}");
    let questions = asked.form.unwrap().questions;
    let texts: Vec<&str> = questions.iter().map(|q| q.text.as_str()).collect();
    assert_eq!(
        texts,
        ["待辦清單要匯出成哪種格式？", "已完成的項目要不要一起匯出？"]
    );
    assert!(asked.files_said.is_some(), "做到一半改了哪些檔也要記");
}

/// 交了但不合格的：說「過」與「要問你」整行算讀不懂；說「不過」照收，只有不合格的那一樣當沒交。
#[test]
fn malformed_form_fields_are_not_taken_silently() {
    let line: Value = serde_json::from_str(&fixture("result-passed-handmade")).unwrap();
    let with = |outcome: &str, extra: Value| {
        let mut line = line.clone();
        let mut form =
            serde_json::json!({"outcome": outcome, "reason": "r", "did": "做了", "files": []});
        for (k, v) in extra.as_object().unwrap() {
            form[k] = v.clone();
        }
        line["structured_output"] = form;
        ClaudeCode.classify(&line.to_string())
    };
    let option = |key: &str| serde_json::json!({"key": key, "text": "t", "outcome": "o", "recommended": false});
    let question = |change: &dyn Fn(&mut Value)| {
        let mut q = serde_json::json!({"text": "哪個？", "options": [option("a"), option("b")],
            "default": "a", "due_hours": 24, "undoable": true});
        change(&mut q);
        serde_json::json!({ "questions": [q] })
    };
    let good = question(&|_| {});
    let goes = |to: Value| question(&move |q| q["options"][1]["goes"] = to.clone());
    // 剛好 60 字、退不掉的題的預設帶去向、答了要不要使用者動手，都收。`good` 沒寫 needs_you 也收：程式當成要他動手、一直等。
    for ok in [
        question(&|q| q["needs_you"] = true.into()),
        goes(serde_json::json!({"to": "outside", "what": format!(" {} ", "等".repeat(60))})),
        goes(serde_json::json!({"to": "end"})),
        question(&|q| {
            q["undoable"] = false.into();
            q["options"][0]["goes"] = serde_json::json!({"to": "pause"});
        }),
    ] {
        let got = with("asking", ok.clone());
        assert!(
            matches!(got, Line::Result(Outcome::Asking, ..)),
            "{ok}：{got:?}"
        );
    }
    let take = |key: &'static str| {
        question(&move |q| {
            q.as_object_mut().unwrap().remove(key);
        })
    };
    let bad = [
        (
            "文字種類不認得",
            serde_json::json!({"texts": [{"kind": "poem", "body": "x"}]}),
        ),
        (
            "文字空白",
            serde_json::json!({"texts": [{"kind": "plan", "body": " \n"}]}),
        ),
        (
            "文字沒有全文",
            serde_json::json!({"texts": [{"kind": "plan"}]}),
        ),
        (
            "同一種文字交兩份",
            serde_json::json!({"texts": [{"kind": "plan", "body": "一"}, {"kind": "plan", "body": "二"}]}),
        ),
        (
            "怎麼做不是清單",
            serde_json::json!({"summary": {"how": "一步"}}),
        ),
        ("示意圖不是清單", serde_json::json!({"mockups": "a.png"})),
        (
            "刪掉的測試沒寫為什麼",
            serde_json::json!({"deleted_tests": [{"test": "t"}]}),
        ),
        (
            "示意圖的路徑空白",
            serde_json::json!({"mockups": ["a.png", " "]}),
        ),
        (
            "刪掉的測試理由空白",
            serde_json::json!({"deleted_tests": [{"test": "t", "why": " "}]}),
        ),
        (
            "刪掉的測試名空白",
            serde_json::json!({"deleted_tests": [{"test": "", "why": "w"}]}),
        ),
        ("題目沒有問題", take("text")),
        ("題目沒有選項", take("options")),
        ("題目沒有預設", take("default")),
        ("題目沒有期限", take("due_hours")),
        ("題目沒寫退不退得掉", take("undoable")),
        ("問題空白", question(&|q| q["text"] = " ".into())),
        (
            "只有一個選項",
            question(&|q| q["options"] = vec![option("a")].into()),
        ),
        (
            "選項代號重複",
            question(&|q| q["options"] = vec![option("a"), option("a")].into()),
        ),
        (
            "選項代號空白",
            question(&|q| q["options"] = vec![option("a"), option("")].into()),
        ),
        (
            "選項的字空白",
            question(&|q| q["options"][0]["text"] = " ".into()),
        ),
        (
            "選項沒寫選了會怎樣",
            question(&|q| q["options"][1]["outcome"] = "".into()),
        ),
        ("預設不在選項裡", question(&|q| q["default"] = "c".into())),
        ("期限不到一小時", question(&|q| q["due_hours"] = 0.into())),
        ("去向：等誰沒寫", goes(serde_json::json!({"to": "outside"}))),
        (
            "去向：等到什麼時候是空白",
            goes(serde_json::json!({"to": "notice", "what": " "})),
        ),
        (
            "去向：日期讀不懂",
            goes(serde_json::json!({"to": "date", "date": "2027-02-30"})),
        ),
        ("去向：沒寫日期", goes(serde_json::json!({"to": "date"}))),
        ("去向：沒寫哪件工作", goes(serde_json::json!({"to": "job"}))),
        ("去向：去向不認得", goes(serde_json::json!({"to": "moon"}))),
        (
            "去向：等什麼換行",
            goes(serde_json::json!({"to": "outside", "what": "廠商\n回覆"})),
        ),
        (
            "去向：等什麼超過 60 字",
            goes(serde_json::json!({"to": "outside", "what": "等".repeat(61)})),
        ),
        (
            "去向：可能到期自己照做的預設帶了去向",
            question(&|q| q["options"][0]["goes"] = serde_json::json!({"to": "pause"})),
        ),
    ];
    for (what, extra) in bad {
        for outcome in ["passed", "asking"] {
            // 「要問你」那一支另外帶一題合格的，確定擋下的是不合格的那一樣。
            let mut form = extra.clone();
            if outcome == "asking" && form.get("questions").is_none() {
                form["questions"] = good["questions"].clone();
            }
            let got = with(outcome, form);
            assert!(
                matches!(got, Line::BadResult(_)),
                "{outcome}、{what}：{got:?}"
            );
        }
        let mut form = extra.clone();
        form["mockups"] = extra
            .get("mockups")
            .cloned()
            .unwrap_or_else(|| serde_json::json!(["ok.png"]));
        let Line::Result(Outcome::Failed { .. }, _, _, said) = with("failed", form) else {
            panic!("說不過時要照收：{what}");
        };
        let mockups = if extra.get("mockups").is_some() {
            Vec::new()
        } else {
            vec!["ok.png".to_string()]
        };
        // 同一種交兩份：第一份是好的，留著。
        let texts = if what == "同一種文字交兩份" {
            vec![SaidText {
                kind: "plan".to_string(),
                body: "一".to_string(),
            }]
        } else {
            Vec::new()
        };
        let want = FormSaid {
            mockups,
            texts,
            ..FormSaid::default()
        };
        assert_eq!(*said, want, "{what}");
    }
    // 要問你時別的欄本來就不用交，填壞了不管。
    let mut form = good.clone();
    form["children"] = "x".into();
    assert!(matches!(
        with("asking", form),
        Line::Result(Outcome::Asking, ..)
    ));
    // 說要問你卻沒有題目：讀不懂。
    for none in [serde_json::json!({}), serde_json::json!({"questions": []})] {
        assert!(matches!(with("asking", none), Line::BadResult(_)));
    }
    // 對照：同一題合格的，兩支都收。
    assert!(matches!(
        with("asking", good.clone()),
        Line::Result(Outcome::Asking, _, _, _)
    ));
    assert!(matches!(
        with("passed", good),
        Line::Result(Outcome::Passed { .. }, _, _, _)
    ));
}

/// 固定樣本裡不能有本機路徑（放進 repo 前要換掉）。
#[test]
fn fixtures_hold_no_local_paths() {
    for entry in std::fs::read_dir(FIXTURES).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        for bad in ["/tmp/", "/dev/shm/", "/home/", "/run/user/"] {
            assert!(!text.contains(bad), "{} 有 {bad}", path.display());
        }
    }
}

fn claude_order(model: Option<&str>) -> Order {
    let mut o = order("請寫", vec!["/opt/claude/bin/claude".to_string()]);
    o.ai.kind = AiKind::ClaudeCode;
    o.ai.guard = Some(GuardSpec {
        places: places::defaults(),
        read_only: false,
        hello_limit_ms: Some(5_000),
        fault: None,
    });
    o.model = model.map(str::to_string);
    o
}

/// 一個參數後面接的那一個值；參數不在回 `None`，出現兩次這列失敗。
fn value_of<'a>(argv: &'a [String], flag: &str) -> Option<&'a str> {
    let at: Vec<usize> = argv
        .iter()
        .enumerate()
        .filter(|(_, a)| *a == flag)
        .map(|(i, _)| i)
        .collect();
    assert!(at.len() <= 1, "{flag} 出現 {} 次：{argv:?}", at.len());
    at.first().map(|i| argv[i + 1].as_str())
}

/// 沒准派小幫手（派工單沒寫 `helpers`）：每一項與順序都跟加小幫手之前一字不差，AI 沒有那個工具。准派才換工具、多一項不列的種類。
/// 期望值是加小幫手之前抄下的，不從被測的常數抄。
#[test]
fn helpers_change_nothing_unless_allowed() {
    let mut o = claude_order(None);
    let argv = |o: &Order| {
        let mut argv = ClaudeCode.argv(o, &Talk::New("n-1".into())).unwrap();
        // 這兩項的值很長，別支測試看。
        for flag in ["--settings", "--json-schema"] {
            let at = argv.iter().position(|a| a == flag).unwrap();
            argv.remove(at + 1);
        }
        argv.join(" ")
    };
    let head = "/opt/claude/bin/claude -p --input-format stream-json --output-format stream-json \
        --verbose --replay-user-messages --restricted --tools Bash,Read,Write,Edit";
    let middle = "--strict-mcp-config --safe-mode --permission-mode auto \
        --allowedTools Read,Write,Edit --permission-prompts none --disable-slash-commands --effort high";
    let tail = "--settings --json-schema --session-id n-1";
    assert_eq!(argv(&o), format!("{head} {middle} {tail}"));
    o.helpers = 1;
    let off = "--disallowedTools Agent(claude),Agent(Plan),Agent(web-fetch)";
    assert_eq!(argv(&o), format!("{head},Agent {middle} {off} {tail}"));
}

/// 只准讀檔的派工單：給的工具、事先放行的工具都只剩讀檔，其他參數跟平常一字不差。拿掉 `argv` 裡那一行，這支紅。
/// 平常的派工單寫出來沒有這一欄。
#[test]
fn a_read_only_order_only_gets_the_read_tool() {
    let talk = Talk::New("n-1".into());
    let mut o = claude_order(None);
    let usual = ClaudeCode.argv(&o, &talk).unwrap();
    assert!(!serde_json::to_string(&o).unwrap().contains("read_only"));
    o.ai.guard.as_mut().unwrap().read_only = true;
    let argv = ClaudeCode.argv(&o, &talk).unwrap();
    assert_eq!(value_of(&argv, "--tools"), Some("Read"));
    assert_eq!(value_of(&argv, "--allowedTools"), Some("Read"));
    let back = argv
        .join(" ")
        .replace("--tools Read ", "--tools Bash,Read,Write,Edit ");
    let back = back.replace("--allowedTools Read ", "--allowedTools Read,Write,Edit ");
    assert_eq!(back, usual.join(" "));
}

/// 啟動參數：期望值照規則列，不從被測的常數抄。
#[test]
fn launch_arguments_follow_the_rules() {
    for (talk, model) in [
        (Talk::New("n-1".to_string()), Some("claude-haiku-5-5")),
        (Talk::Resume("r-1".to_string()), None),
    ] {
        let argv = ClaudeCode.argv(&claude_order(model), &talk).unwrap();
        assert_eq!(argv[0], "/opt/claude/bin/claude");
        for flag in [
            "-p",
            "--verbose",
            "--strict-mcp-config",
            "--safe-mode",
            "--disable-slash-commands",
            // 讀到我們送的一句時回報（插話靠它算讀到了沒）。
            "--replay-user-messages",
        ] {
            assert!(argv.iter().any(|a| a == flag), "少了 {flag}：{argv:?}");
        }
        assert_eq!(value_of(&argv, "--input-format"), Some("stream-json"));
        assert_eq!(value_of(&argv, "--output-format"), Some("stream-json"));
        // 思考深度明寫成高：不讀使用者的設定檔，不寫會掉到預設的 medium。
        assert_eq!(value_of(&argv, "--effort"), Some("high"));
        // 三份設定檔一份都不讀（AI 自己寫的放行設定也不算）、讀寫檔只碰工作資料夾。
        assert!(argv.iter().any(|a| a == "--restricted"), "{argv:?}");
        assert_eq!(value_of(&argv, "--setting-sources"), None);
        // 工具只給四種（交結果表那個由 --json-schema 帶出來），跟判斷那層的清單一致。
        let tools = value_of(&argv, "--tools").expect("沒有 --tools");
        assert_eq!(tools, "Bash,Read,Write,Edit");
        for t in tools.split(',') {
            assert!(
                foreman::guard::rules::LISTED_TOOLS.contains(&t),
                "{t} 不在判斷那層的清單"
            );
        }
        // 權限模式有明寫（不寫會從「每步都問」起跑）。
        // 清單沒擋的另叫一個模型判過才做；換成別的模式就沒有人判。
        assert_eq!(value_of(&argv, "--permission-mode"), Some("auto"));
        // 准許的工具是一個逗號字串：後面緊接的是下一個參數。
        let at = argv
            .iter()
            .position(|a| a == "--allowedTools")
            .expect("沒有 --allowedTools");
        assert!(
            argv[at + 1].contains(',') && !argv[at + 1].starts_with('-'),
            "{argv:?}"
        );
        // 沒有 Bash：模型判斷萬一沒開著，指令會自動拒絕、不會照跑。
        assert_eq!(argv[at + 1], "Read,Write,Edit");
        assert!(
            argv[at + 2].starts_with("--"),
            "--allowedTools 後面不只一個值：{argv:?}"
        );
        assert_eq!(value_of(&argv, "--permission-prompts"), Some("none"));
        // 對話紀錄保留天數明寫成 365。
        let settings: Value = serde_json::from_str(value_of(&argv, "--settings").unwrap()).unwrap();
        assert_eq!(settings["cleanupPeriodDays"], 365);
        // 給模型判斷的規則照派工單的保護位置組。
        assert!(
            settings["autoMode"]["hard_deny"]
                .to_string()
                .contains("/.ssh（SSH 金鑰）"),
            "{settings}"
        );
        // 固定格式：合法 JSON，一定要填 outcome、做了什麼、改了哪些檔；改了哪些檔每筆的種類只准三種。
        let schema: Value =
            serde_json::from_str(value_of(&argv, "--json-schema").expect("沒有固定格式")).unwrap();
        for field in ["outcome", "did", "files"] {
            assert!(
                schema["required"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == field),
                "{field}：{schema}"
            );
        }
        assert_eq!(
            schema["properties"]["files"]["items"]["properties"]["change"]["enum"],
            serde_json::json!(["added", "modified", "deleted"])
        );
        assert_eq!(value_of(&argv, "--model"), model);
        // 新對話帶新編號、接回帶舊編號，兩種不會同時出現。
        match &talk {
            Talk::New(id) => {
                assert_eq!(value_of(&argv, "--session-id"), Some(id.as_str()));
                assert_eq!(value_of(&argv, "--resume"), None);
            }
            Talk::Resume(id) => {
                assert_eq!(value_of(&argv, "--resume"), Some(id.as_str()));
                assert_eq!(value_of(&argv, "--session-id"), None);
            }
        }
    }
    // 測試環境開了不帶規則：模型判斷照開，只少了自己寫的規則。
    let mut off = claude_order(None);
    off.ai.no_model_rules = true;
    let argv = ClaudeCode.argv(&off, &Talk::New("x".to_string())).unwrap();
    assert_eq!(value_of(&argv, "--permission-mode"), Some("auto"));
    let settings: Value = serde_json::from_str(value_of(&argv, "--settings").unwrap()).unwrap();
    assert_eq!(settings["cleanupPeriodDays"], 365);
    assert!(settings.get("autoMode").is_none(), "{settings}");
    // 沒帶「先問控制程式」不起：舊版控制程式寫的派工單不會變成沒擋就跑。
    let mut bare = claude_order(None);
    bare.ai.guard = None;
    let err = ClaudeCode
        .argv(&bare, &Talk::New("x".to_string()))
        .unwrap_err();
    assert!(err.contains("guard"), "{err}");
    let mut empty = claude_order(None);
    empty.ai.argv.clear();
    assert!(
        ClaudeCode
            .argv(&empty, &Talk::New("x".to_string()))
            .is_err()
    );
    // 派工單只能寫程式：多寫參數回錯，不默默丟掉。
    let mut extra = claude_order(None);
    extra
        .ai
        .argv
        .push("--dangerously-skip-permissions".to_string());
    let err = ClaudeCode
        .argv(&extra, &Talk::New("x".to_string()))
        .unwrap_err();
    assert!(err.contains("只能寫程式"), "{err}");
}

/// 送進輸入的那一行：轉回 JSON 後是原文（含換行與引號）。
#[test]
fn prompt_line_carries_the_text_as_is() {
    let text = "第一行\n第二行有 \"引號\" 與 \\ 反斜線\n/nosuchcommand 開頭的也照送";
    let line = ClaudeCode.prompt_line(text, "00000000-0000-4000-8000-00000000002a");
    assert!(!line.contains('\n'), "一行裡不能有換行：{line}");
    // 帶我們給的 uuid：加了 --replay-user-messages 後 Claude Code 讀到這句會原樣回報它。
    let value: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["type"], "user");
    assert_eq!(value["message"]["role"], "user");
    assert_eq!(value["message"]["content"][0]["type"], "text");
    assert_eq!(value["message"]["content"][0]["text"], text);
    assert_eq!(value["uuid"], "00000000-0000-4000-8000-00000000002a");
}

/// 被砍：被訊號殺死、或結束碼 143；結束碼 1 不算。
#[test]
fn killed_means_signal_or_143() {
    let status = |script: &str| {
        Command::new("/bin/sh")
            .args(["-c", script])
            .status()
            .unwrap()
    };
    assert_eq!(EXIT_SIGTERM, 143);
    assert!(ClaudeCode.killed(status("exit 143")));
    assert!(ClaudeCode.killed(status("kill -9 $$")));
    assert!(!ClaudeCode.killed(status("exit 1")));
    assert!(!ClaudeCode.killed(status("exit 130")));
}

// ---- 假扮 Claude Code 的腳本經過真的工人 ----

/// 寫一支假扮 Claude Code 的腳本：從參數找出工人給的對話編號、回註冊（`HELLO_REPLY`）、讀一行題目、照 `body` 演。
/// `body` 裡 `$ID` 是那個編號，`$F` 是固定樣本的資料夾。
/// 假 Claude Code 的第一段：工人起 AI 前會用 `auth status --json` 讀帳號，照環境變數 `FAKE_AUTH` 印哪一份
/// （沒設印登入的那份；`hang` 是卡住不印）。不攔的話腳本本體會被多跑一遍。
const AUTH: &str = "if [ \"$1\" = auth ]; then case \"${FAKE_AUTH:-auth-status}\" in hang) exec sleep 30;; esac; cat \"$F/${FAKE_AUTH:-auth-status}.json\"; exit 0; fi\n";

/// 第一行是工人的註冊時照環境變數 `FAKE_HELLO` 回（沒設回確認；`not-applied` 回沒掛上、`no-fail-block` 回不支援出錯就擋、
/// `error` 回錯、`silent` 不回），再讀一行題目。
const HELLO_REPLY: &str = r#"case "$line" in *'"subtype":"initialize"'*)
  ok() { printf '{"type":"control_response","response":{"subtype":"success","request_id":"foreman-init","response":{"hooks_applied":%s,"hook_on_failure_supported":%s}}}\n' "$1" "$2"; }
  case "${FAKE_HELLO:-}" in
    not-applied) ok false true;; no-fail-block) ok true false;; silent) ;;
    error) printf '{"type":"control_response","response":{"subtype":"error","request_id":"foreman-init","error":"不支援"}}\n';;
    *) ok true true;;
  esac
  IFS= read -r line;;
esac
"#;

fn fake_claude(root: &Path, body: &str) -> PathBuf {
    let path = root.join("claude");
    let script = format!(
        "#!/bin/sh\nF='{FIXTURES}'\n{AUTH}ID=\nwhile [ $# -gt 0 ]; do case \"$1\" in --session-id|--resume) ID=\"$2\";; esac; shift; done\nIFS= read -r line\n{HELLO_REPLY}{body}\n"
    );
    worker_common::exec_file::write(&path, &script);
    path
}

/// 把派工單放進 `root/j7-r2`、AI 是 `program`。
fn prepare(root: &Path, program: &Path, edit: impl FnOnce(&mut Order)) -> PathBuf {
    let dir = root.join("j7-r2");
    let mut o = claude_order(None);
    // 這裡驗的是判讀，斷線不等（等的那段在 tests/worker_outage.rs）。
    o.outage_wait_ms = Some(0);
    o.ai.argv = vec![program.to_str().unwrap().to_string()];
    // 工人起 AI 前那一關（`worker/decoy.rs`）要的：誘餌位置；開發用的 session 自己會帶名字像金鑰的變數，拿掉。
    let place = root.join(decoy::DIR).to_str().unwrap().to_string();
    o.ai.env.insert(decoy::ENV.to_string(), place);
    let keys = std::env::vars_os().filter_map(|(name, _)| name.into_string().ok());
    o.ai.env_remove.extend(keys.filter(|k| looks_like_key(k)));
    edit(&mut o);
    write_order(&dir, &o).unwrap();
    dir
}

/// 印出一個固定樣本、等輸入關、照 `code` 結束。
fn print_then_exit(fixture: &str, code: i32) -> String {
    format!("cat \"$F/{fixture}.jsonl\"; cat > /dev/null; exit {code}")
}

/// 結束碼 1 但表格填過 → 過；結束碼 1 而且回報出錯 → 沒做完（不是不過）；沒交就結束 → 沒做完。
#[test]
fn fake_claude_through_the_worker() {
    let rows: [(&str, String, &str); 3] = [
        (
            "結束碼 1 但表格填過",
            print_then_exit("result-passed-handmade", 1),
            "passed",
        ),
        (
            "結束碼 1 而且回報出錯",
            print_then_exit("result-error-but-passed-handmade", 1),
            "Claude Code 回報出錯",
        ),
        ("沒交就結束", "exit 0".to_string(), "AI 沒交結果就結束"),
    ];
    for (i, (what, body, want)) in rows.into_iter().enumerate() {
        let root = temp_dir(&format!("claude-row{i}"));
        let dir = prepare(&root, &fake_claude(&root, &body), |_| {});
        let ran = run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{what}：{}", ran.stderr);
        let finish = read_finish(&dir).unwrap().expect(what);
        match (&finish.outcome, want) {
            (Outcome::Passed { .. }, "passed") => {}
            (Outcome::Broken { reason }, head) if reason.starts_with(head) => {}
            (got, _) => panic!("{what}：判成 {got:?}"),
        }
    }
}

/// 結束碼 143（只有 Claude Code 那一支收到結束要求）→ 不寫結果、工人以「被砍」結束，摘要寫得出結束碼。
/// 把 143 從被砍判定拿掉，這列會紅（會寫出結果檔）。
#[test]
fn exit_143_leaves_no_result() {
    let root = temp_dir("claude-143");
    let body = "cat \"$F/init.jsonl\"; exit 143";
    let dir = prepare(&root, &fake_claude(&root, body), |_| {});
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(3), "{}", ran.stderr);
    assert!(!dir.join(RESULT_FILE).exists());
    assert!(
        ran.stderr.contains("AI 被砍掉（結束碼 143）"),
        "{}",
        ran.stderr
    );
}

/// 開場那行帶的對話編號接得上工人的記編號：結果檔與紀錄檔都是它。
#[test]
fn init_line_feeds_the_talk_log() {
    let root = temp_dir("claude-session");
    let body = "sed \"s/8e60fbca-86ac-430e-8f3e-a0ee721af3c3/$ID/\" \"$F/init.jsonl\"; cat \"$F/result-passed-handmade.jsonl\"; cat > /dev/null";
    let dir = prepare(&root, &fake_claude(&root, body), |o| {
        o.conversation = Some("寫程式".to_string());
    });
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let id = read_finish(&dir)
        .unwrap()
        .unwrap()
        .conversation_id
        .expect("結果檔沒有對話編號");
    assert!(!id.is_empty() && id != SCHEMA_TALK, "{id}");
    let talks = foreman::worker::talks::read_talks(&root, 7).unwrap();
    assert_eq!(talks.get("寫程式"), Some(&id));
    assert!(!ran.stderr.contains("不一樣"), "{}", ran.stderr);
}

/// 用的是金鑰、有動作被擋：照樣算過，錯誤輸出（會進系統紀錄）各印一行。拿掉那兩行印的這列會紅。
#[test]
fn api_key_and_denials_are_logged() {
    let root = temp_dir("claude-notes");
    let body = "cat \"$F/init-api-key-handmade.jsonl\" \"$F/result-passed-denied-handmade.jsonl\"; cat > /dev/null";
    let dir = prepare(&root, &fake_claude(&root, body), |_| {});
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let finish = read_finish(&dir).unwrap().unwrap();
    assert!(
        matches!(finish.outcome, Outcome::Passed { .. }),
        "{:?}",
        finish.outcome
    );
    assert!(
        ran.stderr
            .contains("Claude Code：用的不是訂閱登入（apiKeySource=ANTHROPIC_API_KEY）"),
        "{}",
        ran.stderr
    );
    assert!(
        ran.stderr.contains("Claude Code：被擋的動作 1 個（Bash）"),
        "{}",
        ran.stderr
    );
}

/// 交了「過」之後不結束：等滿上限工人自己砍（強制砍，不經被砍判定），照交的結果寫過。
#[test]
fn lingering_after_passing_is_cut_and_kept() {
    let root = temp_dir("claude-linger");
    let body = "cat \"$F/result-passed-handmade.jsonl\"; exec sleep 30";
    let dir = prepare(&root, &fake_claude(&root, body), |o| {
        o.wait_after_result_ms = Some(300);
    });
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let finish = read_finish(&dir).unwrap().unwrap();
    assert!(
        matches!(finish.outcome, Outcome::Passed { .. }),
        "{:?}",
        finish.outcome
    );
    assert!(ran.stderr.contains("工人把它砍了"), "{}", ran.stderr);
}

/// 讀帳號：`claude auth status --json` 的整份輸出。登入時取 email；沒登入、不是 JSON、email 空的、
/// `loggedIn` 不是真的一律讀不到。指令是派工單那支程式接 `auth status --json`。
#[test]
fn account_from_auth_status() {
    let read = |name: &str| std::fs::read_to_string(format!("{FIXTURES}/{name}.json")).unwrap();
    assert_eq!(
        ClaudeCode.account_from(&read("auth-status")).as_deref(),
        Some("you@example.com")
    );
    assert_eq!(
        ClaudeCode.account_from(&read("auth-status-logged-out")),
        None
    );
    assert_eq!(ClaudeCode.account_from("not json"), None);
    assert_eq!(ClaudeCode.account_from(""), None);
    let mut v: Value = serde_json::from_str(&read("auth-status")).unwrap();
    v["email"] = Value::String(" ".to_string());
    assert_eq!(ClaudeCode.account_from(&v.to_string()), None, "email 空白");
    let mut v: Value = serde_json::from_str(&read("auth-status")).unwrap();
    v["loggedIn"] = Value::String("true".to_string());
    assert_eq!(
        ClaudeCode.account_from(&v.to_string()),
        None,
        "loggedIn 不是布林"
    );
    let o = claude_order(None);
    assert_eq!(
        ClaudeCode.account_argv(&o.ai),
        Some(vec![
            "/opt/claude/bin/claude".to_string(),
            "auth".to_string(),
            "status".to_string(),
            "--json".to_string()
        ])
    );
}

/// 經過真的工人：起 AI 前讀到的帳號寫進回報與結果檔；讀不到（沒登入、卡住超過時限）帳號空著、
/// 錯誤輸出印一行原因、AI 照樣起來交結果。拿掉工人讀帳號那段，第一段會紅。
#[test]
fn account_reaches_beat_and_result() {
    let body = "cat \"$F/init.jsonl\" \"$F/result-passed.jsonl\"; cat > /dev/null";
    let root = temp_dir("claude-account");
    let dir = prepare(&root, &fake_claude(&root, body), |_| {});
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = read_finish(&dir).unwrap().unwrap();
    assert_eq!(
        f.account.as_deref(),
        Some("you@example.com"),
        "{}",
        ran.stderr
    );
    assert!(matches!(f.outcome, Outcome::Passed { .. }));
    let beat = foreman::worker::message::read_beat(&dir).unwrap().unwrap();
    assert_eq!(beat.account.as_deref(), Some("you@example.com"));
    assert!(!ran.stderr.contains("讀不到這次用的帳號"), "{}", ran.stderr);

    for (what, auth, why) in [
        ("沒登入", "auth-status-logged-out", "印的讀不出帳號"),
        ("卡住", "hang", "秒內沒印完"),
    ] {
        let root = temp_dir(&format!("claude-account-{auth}"));
        let dir = prepare(&root, &fake_claude(&root, body), |o| {
            o.ai.env.insert("FAKE_AUTH".to_string(), auth.to_string());
            o.account_limit_ms = Some(500);
        });
        let ran = run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{what}：{}", ran.stderr);
        let f = read_finish(&dir).unwrap().unwrap();
        assert_eq!(f.account, None, "{what}");
        assert!(
            matches!(f.outcome, Outcome::Passed { .. }),
            "{what}：AI 沒照樣起來"
        );
        assert!(
            ran.stderr.contains("工人：讀不到這次用的帳號：") && ran.stderr.contains(why),
            "{what}：{}",
            ran.stderr
        );
    }
}

/// 經過真的工人：開場行的模型與派工單寫的模型，回報與結果檔都帶；開場行沒寫時兩處都沒有、工作照樣做完。
#[test]
fn model_reaches_beat_and_result() {
    for (init, want) in [
        ("cat \"$F/init.jsonl\"", Some("claude-haiku-5-5")),
        ("sed 's/\"model\": \"[^\"]*\", //' \"$F/init.jsonl\"", None),
    ] {
        let root = temp_dir(&format!("claude-model-{}", want.is_some()));
        // 等到回報寫出模型才交結果，最多 5 秒；沒寫模型的那列等不到，等 0.3 秒（好幾次回報）就交。
        let tries = if want.is_some() { 100 } else { 6 };
        let beat = root.join("j7-r2/beat.json");
        let body = format!(
            "{init}; i=0; while [ $i -lt {tries} ] && ! grep -q '\"model\":' '{}'; do sleep 0.05; i=$((i+1)); done; cat \"$F/result-passed.jsonl\"; cat > /dev/null",
            beat.display()
        );
        let dir = prepare(&root, &fake_claude(&root, &body), |o| {
            o.model = Some("haiku".to_string());
        });
        let ran = run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        let f = read_finish(&dir).unwrap().unwrap();
        let b = foreman::worker::message::read_beat(&dir).unwrap().unwrap();
        assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
        let asked = want.map(|_| "haiku");
        assert_eq!(
            (f.model.as_deref(), f.model_asked.as_deref()),
            (want, asked)
        );
        assert_eq!(
            (b.model.as_deref(), b.model_asked.as_deref()),
            (want, asked)
        );
    }
}

/// 補正那一輪是同一次執行：模型記的是第一輪開場報的，不被第二輪的蓋掉。`next_round` 清掉它、或改成直接蓋，這列會紅。
#[test]
fn model_stays_from_the_first_round() {
    let root = temp_dir("claude-model-round2");
    let says = |quote: &str| {
        format!(
            r##"sed 's|"files": \[\]|"files": [], "criteria_check": [{{"quote":"{quote}","verdict":"met","evidence":"看了"}}]|' "$F/result-passed-handmade.jsonl""##
        )
    };
    let body = format!(
        "case \"$line\" in *抄的完成條件跟原文不同*) sed 's/claude-haiku-5-5/claude-other/' \"$F/init.jsonl\"; {} ;; *) cat \"$F/init.jsonl\"; {} ;; esac; cat > /dev/null",
        says("甲。"),
        says("甲.")
    );
    let dir = prepare(&root, &fake_claude(&root, &body), |o| {
        o.criteria = Some(OrderCriteria {
            version: 1,
            items: vec!["甲。".to_string()],
        });
        o.checks_criteria = true;
    });
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let f = read_finish(&dir).unwrap().unwrap();
    assert!(matches!(f.outcome, Outcome::Passed { .. }), "{f:?}");
    assert_eq!(f.quote_first_gaps.len(), 1, "沒有走到補正那一輪");
    assert_eq!(f.model.as_deref(), Some("claude-haiku-5-5"));
}

/// 經過真的工人：Claude Code 每整理一次對話印一行，結果檔記整理了幾次（`claude-check` 第 8 項看）；沒整理過不寫這欄。
/// 拿掉工人數這個的那段，這列會紅。
#[test]
fn compactions_reach_the_result_file() {
    let root = temp_dir("claude-compact");
    let body = "cat \"$F/init.jsonl\" \"$F/compact-boundary.jsonl\" \"$F/compact-boundary.jsonl\" \"$F/result-passed.jsonl\"; cat > /dev/null";
    let dir = prepare(&root, &fake_claude(&root, body), |_| {});
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert_eq!(read_finish(&dir).unwrap().unwrap().compactions, 2);
    let text = std::fs::read_to_string(dir.join(RESULT_FILE)).unwrap();
    assert!(text.contains("\"compactions\":2"), "{text}");

    let root = temp_dir("claude-compact-none");
    let body = "cat \"$F/init.jsonl\" \"$F/result-passed.jsonl\"; cat > /dev/null";
    let dir = prepare(&root, &fake_claude(&root, body), |_| {});
    assert_eq!(run_worker(&dir).code, Some(0));
    let text = std::fs::read_to_string(dir.join(RESULT_FILE)).unwrap();
    assert!(!text.contains("compactions"), "{text}");
}

/// 交哪種文字就一起交哪幾句：清單的字交件表格收得下（種類一種不漏），README 那張表跟清單一樣。
#[test]
fn lines_for_each_text_fit_the_form_and_the_readme() {
    let kinds: BTreeSet<&str> = LINES_FOR.iter().map(|(k, _)| *k).collect();
    let mut all: BTreeSet<&str> = TEXT_KINDS.iter().copied().collect();
    all.extend([MOCKUP, SHOTS, LEFTOVERS]);
    assert_eq!(kinds, all, "每種文字、兩種圖與剩下的事各一列");
    let schema: Value = serde_json::from_str(RESULT_SCHEMA).unwrap();
    let summary = schema.pointer("/properties/summary/properties").unwrap();
    for line in LINES_FOR.iter().flat_map(|(_, l)| l.iter()) {
        assert!(
            summary.get(line).is_some(),
            "交件表格的 summary 沒有 {line}"
        );
    }
    let readme = std::fs::read_to_string(web_common::repo().join("README.md")).unwrap();
    let section = web_common::section(&readme, "### AI 交的文字與題目");
    let header = "| 交的文字 | 一起交的短句（`summary` 的欄位） |";
    let rows: Vec<(String, Vec<String>)> = (web_common::table(&section, header).rows.iter())
        .map(|r| {
            (
                web_common::ticked(&r[0]).concat(),
                web_common::ticked(&r[1]),
            )
        })
        .collect();
    let want: Vec<(String, Vec<String>)> = (LINES_FOR.iter())
        .map(|(k, l)| {
            (
                (*k).to_string(),
                l.iter().map(|x| (*x).to_string()).collect(),
            )
        })
        .collect();
    assert_eq!(rows, want, "README 的表跟 said::LINES_FOR 不一樣");
}

// ---- 每個動作先問控制程式 ----

/// 註冊那一行釘住三欄：不限工具、時限 30 秒、出錯就擋（沒帶時工人回錯會放行，實測）。
#[test]
fn hello_pins_matcher_timeout_and_block() {
    let line = ClaudeCode
        .hello(&claude_order(None))
        .expect("帶了 guard 要送註冊");
    assert_eq!(line, HELLO);
    let v: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["type"], "control_request");
    assert_eq!(v["request"]["subtype"], "initialize");
    let hooks = v["request"]["hooks"]["PreToolUse"].as_array().unwrap();
    assert_eq!(hooks.len(), 1);
    assert_eq!(hooks[0]["matcher"], Value::Null);
    assert_eq!(hooks[0]["timeout"], 30);
    assert_eq!(hooks[0]["onFailure"], "block");
    let mut bare = claude_order(None);
    bare.ai.guard = None;
    assert_eq!(ClaudeCode.hello(&bare), None);
}

/// 註冊的回應：兩欄都是 true 才算確認；回錯、少一欄、別的編號各自判。詢問：PreToolUse 的組成 Ask，其他算不認得。
#[test]
fn control_lines_are_classified() {
    let resp = |inner: &str| {
        format!(
            r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"foreman-init","response":{inner}}}}}"#
        )
    };
    assert_eq!(
        ClaudeCode.classify(&resp(
            r#"{"hooks_applied":true,"hook_on_failure_supported":true}"#
        )),
        Line::Hello(Ok(()))
    );
    for (inner, missing) in [
        (
            r#"{"hooks_applied":false,"hook_on_failure_supported":true}"#,
            "hooks_applied",
        ),
        (r#"{"hooks_applied":true}"#, "hook_on_failure_supported"),
    ] {
        match ClaudeCode.classify(&resp(inner)) {
            Line::Hello(Err(why)) => assert!(why.contains(missing), "{why}"),
            other => panic!("{inner}：{other:?}"),
        }
    }
    let err = r#"{"type":"control_response","response":{"subtype":"error","request_id":"foreman-init","error":"不支援"}}"#;
    assert!(matches!(ClaudeCode.classify(err), Line::Hello(Err(w)) if w.contains("不支援")));
    let other = r#"{"type":"control_response","response":{"subtype":"success","request_id":"x","response":{}}}"#;
    assert_eq!(ClaudeCode.classify(other), Line::Output);

    let ask = r#"{"type":"control_request","request_id":"r1","request":{"subtype":"hook_callback","callback_id":"foreman-guard","tool_use_id":"toolu_1","input":{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"ls"},"cwd":"/work","agent_id":"a1"}}}"#;
    match ClaudeCode.classify(ask) {
        Line::Ask { id, ask, off } => {
            // 沒帶模式：當成模型判斷沒開著。
            assert_eq!(off.as_deref(), Some("沒寫"));
            assert_eq!(id, "r1");
            assert_eq!(ask.tool, "Bash");
            assert_eq!(ask.input["command"], "ls");
            assert_eq!(ask.tool_use_id, "toolu_1");
            assert_eq!(ask.agent.as_deref(), Some("a1"));
            assert_eq!(ask.cwd, PathBuf::from("/work"));
        }
        other => panic!("{other:?}"),
    }
    for (mode, want) in [
        ("auto", None),
        ("default", Some("default")),
        ("", Some("沒寫")),
    ] {
        let with = ask.replace(
            r#""cwd":"/work""#,
            &format!(r#""cwd":"/work","permission_mode":"{mode}""#),
        );
        match ClaudeCode.classify(&with) {
            Line::Ask { off, .. } => assert_eq!(off.as_deref(), want, "{mode}"),
            other => panic!("{other:?}"),
        }
    }
    let perm = r#"{"type":"control_request","request_id":"r2","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{}}}"#;
    assert_eq!(
        ClaudeCode.classify(perm),
        Line::Unknown {
            id: "r2".to_string()
        }
    );
    let no_tool = r#"{"type":"control_request","request_id":"r3","request":{"subtype":"hook_callback","input":{"hook_event_name":"PreToolUse"}}}"#;
    assert_eq!(
        ClaudeCode.classify(no_tool),
        Line::Unknown {
            id: "r3".to_string()
        }
    );
    // 別的事件（不是用工具之前）不當成詢問：回錯擋掉，不會被當成一般動作判准。
    let post = r#"{"type":"control_request","request_id":"r4","request":{"subtype":"hook_callback","input":{"hook_event_name":"PostToolUse","tool_name":"Bash","tool_input":{"command":"ls"}}}}"#;
    assert_eq!(
        ClaudeCode.classify(post),
        Line::Unknown {
            id: "r4".to_string()
        }
    );
}

/// 回答的長相：不准寫 deny 與給 AI 的一句；准回空的（不表態）；回錯是 error。
#[test]
fn answer_lines_follow_the_wire() {
    let deny = Judged::Deny {
        layer: Layer::List,
        rule: "github-write".to_string(),
        why: "合併由控制程式做".to_string(),
    };
    let v: Value = serde_json::from_str(&ClaudeCode.answer_line("r1", &deny)).unwrap();
    assert_eq!(v["type"], "control_response");
    assert_eq!(v["response"]["subtype"], "success");
    assert_eq!(v["response"]["request_id"], "r1");
    let out = &v["response"]["response"]["hookSpecificOutput"];
    assert_eq!(out["hookEventName"], "PreToolUse");
    assert_eq!(out["permissionDecision"], "deny");
    assert_eq!(
        out["permissionDecisionReason"],
        "控制程式不准：合併由控制程式做（規則 github-write）"
    );
    let v: Value = serde_json::from_str(&ClaudeCode.answer_line("r2", &Judged::Pass)).unwrap();
    assert_eq!(v["response"]["response"], serde_json::json!({}));
    let v: Value = serde_json::from_str(&ClaudeCode.error_line("r3", "壞了")).unwrap();
    assert_eq!(v["response"]["subtype"], "error");
    assert_eq!(v["response"]["error"], "壞了");
}

/// 註冊沒確認（沒掛上、不支援出錯就擋、回錯、不回）：題目不送、結果是沒做完。
#[test]
fn unconfirmed_hello_sends_no_prompt() {
    for (i, how) in ["not-applied", "no-fail-block", "error", "silent"]
        .into_iter()
        .enumerate()
    {
        let root = temp_dir(&format!("claude-hello-{i}"));
        let body = "printf '%s' \"$line\" > got-line; cat \"$F/result-passed-handmade.jsonl\"; cat > /dev/null";
        let program = fake_claude(&root, body);
        let dir = prepare(&root, &program, |o| {
            o.ai.env.insert("FAKE_HELLO".to_string(), how.to_string());
            o.ai.cwd = Some(root.clone());
            if let Some(g) = &mut o.ai.guard {
                g.hello_limit_ms = Some(300);
            }
        });
        let ran = run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{how}：{}", ran.stderr);
        match read_finish(&dir).unwrap().unwrap().outcome {
            Outcome::Broken { reason } => {
                assert!(reason.contains("沒確認會先問控制程式"), "{how}：{reason}")
            }
            other => panic!("{how}：{other:?}"),
        }
        assert!(!root.join("got-line").exists(), "{how}：題目送出去了");
    }
}

/// 經過真的工人：問合併被擋（回答寫 deny、紀錄一行）；結果行裡 Claude Code 自己擋下、我們沒擋的那筆補記成 claude_code。
#[test]
fn asks_are_answered_and_logged() {
    let root = temp_dir("claude-asks");
    let body = r#"printf '{"type":"control_request","request_id":"ask-1","request":{"subtype":"hook_callback","callback_id":"foreman-guard","tool_use_id":"toolu_m1","input":{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"gh pr merge 1"},"cwd":"/w","permission_mode":"auto"}}}\n'
IFS= read -r ans; printf '%s\n' "$ans" > answer.log
cat "$F/result-passed-denied-handmade.jsonl"; cat > /dev/null"#;
    let program = fake_claude(&root, body);
    let dir = prepare(&root, &program, |o| o.ai.cwd = Some(root.clone()));
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let answer = std::fs::read_to_string(root.join("answer.log")).unwrap();
    let v: Value = serde_json::from_str(answer.trim()).unwrap();
    assert_eq!(v["response"]["request_id"], "ask-1");
    assert_eq!(
        v["response"]["response"]["hookSpecificOutput"]["permissionDecision"],
        "deny"
    );
    let asks = foreman::guard::read_asks(&dir).unwrap();
    let got: Vec<(&str, &str, Option<Layer>)> = asks
        .iter()
        .map(|a| (a.tool_use_id.as_str(), a.verdict.as_str(), a.layer))
        .collect();
    assert_eq!(
        got,
        vec![
            ("toolu_m1", "deny", Some(Layer::List)),
            ("toolu_x", "deny", Some(Layer::ClaudeCode)),
        ]
    );
    assert!(
        ran.stderr.contains("問了 1 次、擋了 1 次"),
        "{}",
        ran.stderr
    );
}

/// 一次詢問：模式是 `mode`、指令是無害的一行，編號跟樣本裡擋下那幾行一樣（`toolu_x`）。印完等工人回答。
fn ask_harmless(mode: &str) -> String {
    format!(
        r#"printf '{{"type":"control_request","request_id":"ask-1","request":{{"subtype":"hook_callback","callback_id":"foreman-guard","tool_use_id":"toolu_x","input":{{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{{"command":"echo hi"}},"cwd":"/w","permission_mode":"{mode}"}}}}}}\n'
IFS= read -r ans"#
    )
}

/// 模型當場擋下那行與結果行說的是同一次：只記一筆擋下，而且留著是模型擋的。當場那行漏了：照結果行補，只是不知道是誰擋的。
#[test]
fn a_model_denial_is_logged_once() {
    for (i, (event, by)) in [
        (
            "cat \"$F/permission-denied-model.jsonl\"",
            Some("auto_mode"),
        ),
        (":", None),
    ]
    .into_iter()
    .enumerate()
    {
        let root = temp_dir(&format!("claude-model-denied-{i}"));
        let ask = ask_harmless("auto");
        let body = format!(
            "{ask}\n{event}\ncat \"$F/result-passed-denied-handmade.jsonl\"; cat > /dev/null"
        );
        let program = fake_claude(&root, &body);
        let dir = prepare(&root, &program, |o| o.ai.cwd = Some(root.clone()));
        let ran = run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        let asks = foreman::guard::read_asks(&dir).unwrap();
        let got: Vec<(&str, &str, Option<&str>)> = asks
            .iter()
            .map(|a| (a.what.as_str(), a.verdict.as_str(), a.by.as_deref()))
            .collect();
        // 結果行的樣本裡是另一行指令；當場記的那筆照我們放行時的抄。
        let what = if by.is_some() {
            "echo hi"
        } else {
            "python3 -c \"print(1)\""
        };
        assert_eq!(got, vec![("echo hi", "pass", None), (what, "deny", by)]);
    }
}

/// 模型判斷掉了：這次算沒做完；同時撞額度的照撞額度走（時間到會自己接著做）。
#[test]
fn quota_wins_over_model_off() {
    for (i, quota) in [false, true].into_iter().enumerate() {
        let root = temp_dir(&format!("claude-off-quota-{i}"));
        let first = if quota {
            "cat \"$F/rate-limit-rejected-handmade.jsonl\"\n"
        } else {
            ""
        };
        let body = format!("{first}{}\nexec sleep 20", ask_harmless("default"));
        let program = fake_claude(&root, &body);
        let dir = prepare(&root, &program, |o| {
            o.quota_pause = true;
            o.ai.cwd = Some(root.clone());
        });
        let ran = run_worker(&dir);
        assert_eq!(ran.code, Some(0), "{}", ran.stderr);
        match read_finish(&dir).unwrap().unwrap().outcome {
            Outcome::QuotaHit => assert!(quota),
            Outcome::Broken { reason } => {
                assert!(!quota);
                assert!(
                    reason.contains("模型判斷沒開著（現在是 default）"),
                    "{reason}"
                );
            }
            other => panic!("{other:?}"),
        }
    }
}

/// 第一輪好好的（少交計畫，工人接回同一段對話補正），補正那一輪模型判斷才掉：一樣停下，不照第一輪的結果算。
#[test]
fn model_off_in_the_fix_round_stops_too() {
    let root = temp_dir("claude-off-fix");
    let body = format!(
        "cat \"$F/init.jsonl\"\nif [ ! -e second ]; then : > second; cat \"$F/result-passed-handmade.jsonl\"; cat > /dev/null; exit 0; fi\n: > fixing\n{}\nexec sleep 20",
        ask_harmless("default")
    );
    let program = fake_claude(&root, &body);
    let dir = prepare(&root, &program, |o| {
        o.gives = vec!["plan".to_string()];
        o.ai.cwd = Some(root.clone());
    });
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(root.join("fixing").exists(), "沒走到補正那一輪");
    match read_finish(&dir).unwrap().unwrap().outcome {
        Outcome::Broken { reason } => {
            assert!(
                reason.contains("模型判斷沒開著（現在是 default）"),
                "{reason}"
            )
        }
        other => panic!("{other:?}"),
    }
}

/// 擋下那行缺一欄、結果行的值是空的：原因照樣寫得出來，不會印成空白。
#[test]
fn half_empty_lines_still_give_a_reason() {
    let head =
        "Permission for this action was denied by the Claude Code auto mode classifier. Reason: x";
    for (message, reason, want) in [
        (head, "原因", "原因"),
        (head, " ", head),
        ("具體的", "籠統的", "具體的"),
        ("", "籠統的", "籠統的"),
        (" ", "", "（沒寫原因）"),
    ] {
        let line = serde_json::json!({"type": "system", "subtype": "permission_denied",
            "tool_name": "Bash", "tool_use_id": "t", "message": message, "decision_reason": reason});
        match ClaudeCode.classify(&line.to_string()) {
            Line::Denied { why, .. } => assert_eq!(why, want),
            other => panic!("{other:?}"),
        }
    }
    let blank = fixture("result-no-check-handmade").replace("no_check_in_session", "");
    check(
        "值是空的",
        &ClaudeCode.classify(&blank),
        &Want::Broken("Claude Code 的模型判斷沒開著（現在是 沒寫）"),
    );
}

/// 當場那行漏了、結果行兩筆都沒帶編號：兩筆都記。
#[test]
fn result_denials_without_an_id_are_all_logged() {
    let root = temp_dir("claude-denials-no-id");
    let mut line: Value = serde_json::from_str(&fixture("result-passed-denied-handmade")).unwrap();
    line["permission_denials"] = serde_json::json!([
        {"tool_name": "Bash", "tool_input": {"command": "one"}},
        {"tool_name": "Bash", "tool_input": {"command": "two"}}
    ]);
    std::fs::write(root.join("result.jsonl"), format!("{line}\n")).unwrap();
    let program = fake_claude(&root, "cat result.jsonl; cat > /dev/null");
    let dir = prepare(&root, &program, |o| o.ai.cwd = Some(root.clone()));
    let ran = run_worker(&dir);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let what: Vec<String> = (foreman::guard::read_asks(&dir).unwrap().into_iter())
        .map(|a| a.what)
        .collect();
    assert_eq!(what, ["one", "two"]);
}

/// 工人數「同一個動作同樣的結果」用的：工具呼叫拆得出編號、工具名、參數，工具結果拆得出內容（照錄到的兩份樣本）。
/// 只叫工具、沒說話也沒說明的那行帶著工具呼叫回來（文字與說明照舊是空的）；小幫手的呼叫與結果不算。
#[test]
fn tool_calls_and_results_are_taken_apart() {
    use foreman::worker::line::Call;
    let Line::Said { calls, .. } = ClaudeCode.classify(&fixture("assistant-tool-use")) else {
        panic!("工具呼叫那行沒判成 Said");
    };
    assert_eq!(
        calls,
        [Call {
            id: "toolu_01Gg8YBmgdokTcMmAQN9TPrC".to_string(),
            tool: "Bash".to_string(),
            input: json!({
                "command": "ls -la a.txt 2>/dev/null; echo \"exit=$?\"",
                "description": "Check whether a.txt already exists"
            }),
        }]
    );
    let Line::ToolDone(backs) = ClaudeCode.classify(&fixture("user-tool-result")) else {
        panic!("工具結果那行沒判成 ToolDone");
    };
    assert_eq!(
        backs[0].content,
        json!("Structured output provided successfully")
    );
    // 只叫工具、沒有說明：以前算一般輸出，現在帶著呼叫回來，文字與說明空的（不寫進 AI 說的話、不改在做什麼）。
    let mut bare: Value = serde_json::from_str(&fixture("assistant-tool-use")).unwrap();
    bare["message"]["content"][0]["input"] = json!({ "file_path": "a.txt" });
    bare["message"]["content"][0]["name"] = json!("Read");
    match ClaudeCode.classify(&bare.to_string()) {
        Line::Said { text, doing, calls } => {
            assert_eq!((text.as_str(), doing), ("", None));
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].tool, "Read");
        }
        other => panic!("{other:?}"),
    }
    // 小幫手的（帶 parent_tool_use_id）照舊是一般輸出，不數。
    for name in ["assistant-tool-use", "user-tool-result"] {
        let mut line: Value = serde_json::from_str(&fixture(name)).unwrap();
        line["parent_tool_use_id"] = json!("toolu_helper");
        assert_eq!(
            ClaudeCode.classify(&line.to_string()),
            Line::Output,
            "{name}"
        );
    }
}
