//! 停在核准計畫、合併這兩關時，該給你看的短句都有值，沒有的說得出為什麼。
//!
//! 邊界：走的是 repo 附的範例表 `code-change`，條件、查詞、退回都是真的；還沒有程式的動作換成假的對外動作，
//! 改了幾行由腳本給。保護不到：網頁怎麼畫這幾句；AI 寫的短句講得清不清楚。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, Flow, brief, flow, full};
use foreman::store::JobId;
use foreman::store::said::Image;
use foreman::worker::message::Order;
use foreman_core::table::{FileError, Value};

/// 範例表，碰程式碼與還沒有程式的動作換成假的；`collect` 照 `facts.json` 交改了幾行。
/// 實作那格不標改的檔要留：這支看關卡摘要，不走真的取回（那條在 tests/workspace_flow.rs）。
fn table() -> String {
    let mut t = include_str!("../../../examples/tables/code-change.toml").to_string();
    for (from, to) in [
        ("action = \"open-workspace\"", "action = \"fake-external\""),
        ("action = \"open-branch\"", "action = \"fake-external\""),
        ("keeps_changes = true", "keeps_changes = false"),
        ("\"run-checks\"", "\"fake-external\""),
        (
            "\"collect-changes\"",
            "\"fake-facts\"\nscript = \"facts.json\"",
        ),
        ("\"push-branch\"", "\"fake-external\""),
        ("action = \"open-pr\"", "action = \"fake-external\""),
        ("action = \"wait-ci\"", "action = \"fake-external\""),
    ] {
        assert!(t.contains(from), "範例表沒有 {from}，這支測試要跟著改");
        t = t.replace(from, to);
    }
    t
}

/// 開一件要畫面、風險高的工作：兩個關卡都會停。
fn open(f: &Flow, changed_lines: u32) -> JobId {
    let read = |rel: &str| -> Result<String, FileError> {
        Ok(match rel {
            "facts.json" => format!(r#"{{"facts":{{"changed_lines":{changed_lines}}}}}"#),
            "style/jargon.txt" => include_str!("../../../examples/tables/style/jargon.txt").into(),
            other => format!("（{other} 的內容）"),
        })
    };
    let given = [
        ("touches_ui", Value::Bool(true)),
        ("risk", Value::Str("high".to_string())),
    ];
    f.open(&table(), &read, &given, brief("", "", ""))
}

/// 要什麼交什麼，示意圖也交。
fn gives_all(o: &Order) -> Answer {
    let mut answer = Answer::passed(full(o));
    if o.gives.iter().any(|g| g == "mockup") {
        answer.mockups = vec![Image {
            name: "a.png".to_string(),
            sha: "0".repeat(64),
            w: 1,
            h: 1,
        }];
    }
    answer
}

/// 一路同意到停在 `gate`。
fn walk_to(f: &mut Flow, job: JobId, gate: &str) {
    for at in ["confirm-ok", "approve-mockup", "approve-plan"] {
        f.until_gate(job, at);
        if at == gate {
            return;
        }
        f.approve(job);
    }
    f.until_gate(job, gate);
}

/// 每句一行：「哪一句｜哪一格｜內容」，沒有的內容寫「沒有：原因」。
fn summary(f: &Flow, job: JobId, gate: &str) -> Vec<String> {
    let reader = f.reader();
    let row = f.row(job);
    let steps = reader.frozen(&row.fingerprint).unwrap().table.steps;
    let at = steps.iter().position(|s| s.id == gate).unwrap();
    let lines = reader.gate_summary(&row, at).unwrap();
    (lines.into_iter())
        .map(|l| {
            let value = match l.value {
                Ok(serde_json::Value::String(s)) => s,
                Ok(other) => other.to_string(),
                Err(why) => format!("沒有：{why}"),
            };
            format!("{}｜{}｜{value}", l.name, l.step)
        })
        .collect()
}

const PLAN: [&str; 6] = [
    "want｜confirm｜confirm第 1 次寫的want",
    "how｜plan｜[\"plan第 1 次寫的how\"]",
    "not_doing｜plan｜plan第 1 次寫的not_doing",
    "outcome｜plan｜plan第 1 次寫的outcome",
    "intended｜plan｜plan第 1 次寫的intended",
    "review_note｜plan-review｜plan-review第 1 次寫的review_note",
];

#[test]
fn both_gates_have_every_line() {
    let mut f = flow("gate-all", gives_all);
    let job = open(&f, 80);
    walk_to(&mut f, job, "approve-plan");
    assert_eq!(summary(&f, job, "approve-plan"), PLAN);
    // 還沒走到的關卡也問得：後面那幾格說還沒走到。
    let early = summary(&f, job, "approve-merge");
    assert!(
        early.contains(&"changes｜implement｜沒有：還沒走到 implement 那格".to_string()),
        "{early:?}"
    );
    f.approve(job);
    f.until_gate(job, "approve-merge");
    let mut want: Vec<String> = PLAN[..5].iter().map(|s| (*s).to_string()).collect();
    want.push("review_note｜code-review｜code-review第 1 次寫的review_note".to_string());
    want.push("changes｜implement｜implement第 1 次寫的changes".to_string());
    assert_eq!(summary(&f, job, "approve-merge"), want);
}

/// 50 行以內不審程式：「審查一句」要說沒審，不能拿審計畫那句來頂，不然你會以為程式審過了。
#[test]
fn a_skipped_code_review_says_so_instead_of_borrowing_the_plan_review() {
    let mut f = flow("gate-skip", gives_all);
    let job = open(&f, 30);
    walk_to(&mut f, job, "approve-merge");
    let got = summary(&f, job, "approve-merge");
    assert_eq!(f.times("code-review"), 0);
    assert_eq!(
        got[5],
        "review_note｜code-review｜沒有：code-review 那格跳過：changed_lines 不大於 50"
    );
    assert!(got.iter().filter(|l| l.contains("沒有：")).count() == 1);
}

/// 三份都有黑話而停下時，那幾句不給看，說沒過。
#[test]
fn a_line_that_failed_the_word_check_is_not_given() {
    let mut f = flow("gate-words", |o| {
        let mut answer = gives_all(o);
        if o.step_name == "confirm" {
            answer.form["summary"]["want"] = "做一層抽象層".into();
        }
        answer
    });
    let job = open(&f, 80);
    f.stopped_because(job);
    let got = summary(&f, job, "confirm-ok");
    assert_eq!(
        got[0],
        "want｜confirm｜沒有：confirm 那格交的用了黑話，沒過"
    );
    assert_eq!(got.len(), 4);
}
