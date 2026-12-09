//! 釘住一件工作的狀態存成 JSON 的寫法：資料檔的 `jobs.state` 欄存的就是這串字。
//! 這裡寫死的字串一變，等於改了資料檔結構——已經存在資料檔裡的舊狀態會讀不回來。
//!
//! 邊界：七種狀態、五種等你的原因各一件（一張表跑一個迴圈），外加一件各欄位都有值的工作；
//! 轉成 JSON 要等於寫死的字串、轉回來要等於原本那件；多一個欄位、少一個欄位、不認得的種類都要拒絕。
//! 保護不到：不帶欄位的那幾種（`pending`、`done`、`cancelled`、`gate`）多了欄位照樣讀得進來——
//! `serde` 的 `deny_unknown_fields` 對內部帶種類、又沒有欄位的那幾種不生效。
//! `today_these_slip_through` 把這個缺口釘住：哪天 serde 修掉了會紅，到時把它們搬進拒絕的那張表。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman_core::decide::{ChildSpec, Feedback, Job, Status, Why};
use foreman_core::table::Value;
use std::collections::BTreeMap;

const CHANGED: &str = "這等於改資料檔結構：加一號改版檔把舊資料轉過來，再更新這裡";

fn job(status: Status) -> Job {
    Job {
        status,
        facts: BTreeMap::new(),
        lists: BTreeMap::new(),
        entries: BTreeMap::new(),
        backs: BTreeMap::new(),
        feedback: Vec::new(),
        last_run: 0,
    }
}

fn wait(why: Why) -> Status {
    Status::WaitingYou {
        step: 2,
        run: 7,
        why,
    }
}

const EMPTY_TAIL: &str =
    r#""facts":{},"lists":{},"entries":{},"backs":{},"feedback":[],"last_run":0}"#;

/// （狀態, 那件工作寫出來時 `"status":` 後面那一段）
fn cases() -> Vec<(Status, &'static str)> {
    vec![
        (Status::Pending, r#"{"kind":"pending"}"#),
        (Status::Ready { step: 3 }, r#"{"kind":"ready","step":3}"#),
        (
            Status::Running { step: 1, run: 4 },
            r#"{"kind":"running","step":1,"run":4}"#,
        ),
        (
            wait(Why::Gate),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"gate"}}"#,
        ),
        (
            wait(Why::Failed {
                reason: "測試沒過".to_string(),
            }),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"failed","reason":"測試沒過"}}"#,
        ),
        (
            wait(Why::Broken {
                reason: "逾時".to_string(),
            }),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"broken","reason":"逾時"}}"#,
        ),
        (
            wait(Why::MissingFact {
                fact: "ui".to_string(),
            }),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"missing_fact","fact":"ui"}}"#,
        ),
        (
            wait(Why::ChildCancelled { count: 2 }),
            r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"child_cancelled","count":2}}"#,
        ),
        (
            Status::WaitingChildren { step: 5, run: 9 },
            r#"{"kind":"waiting_children","step":5,"run":9}"#,
        ),
        (Status::Done, r#"{"kind":"done"}"#),
        (Status::Cancelled, r#"{"kind":"cancelled"}"#),
    ]
}

fn status_index(status: &Status) -> usize {
    match status {
        Status::Pending => 0,
        Status::Ready { .. } => 1,
        Status::Running { .. } => 2,
        Status::WaitingYou { .. } => 3,
        Status::WaitingChildren { .. } => 4,
        Status::Done => 5,
        Status::Cancelled => 6,
    }
}

fn why_index(why: &Why) -> usize {
    match why {
        Why::Gate => 0,
        Why::Failed { .. } => 1,
        Why::Broken { .. } => 2,
        Why::MissingFact { .. } => 3,
        Why::ChildCancelled { .. } => 4,
    }
}

#[test]
fn every_status_and_reason_has_a_pinned_form() {
    let cases = cases();
    for (status, form) in &cases {
        let job = job(status.clone());
        let want = format!(r#"{{"status":{form},{EMPTY_TAIL}"#);
        let got = serde_json::to_string(&job).unwrap();
        assert_eq!(got, want, "{status:?} 寫出來的樣子變了。{CHANGED}");
        let back: Job = serde_json::from_str(&want).unwrap();
        assert_eq!(back, job, "{form} 讀回來跟原本不一樣。{CHANGED}");
    }
    // 七種狀態、五種原因都要在表裡：下面兩個 match 沒有萬用分支，多一種就編譯不過，提醒補進表。
    let mut kinds = std::collections::BTreeSet::new();
    let mut whys = std::collections::BTreeSet::new();
    for (status, _) in &cases {
        kinds.insert(status_index(status));
        if let Status::WaitingYou { why, .. } = status {
            whys.insert(why_index(why));
        }
    }
    assert_eq!(kinds.len(), 7, "表裡缺了某種狀態");
    assert_eq!(whys.len(), 5, "表裡缺了某種等你的原因");
    println!("釘住了 {} 種寫法（七種狀態、五種等你的原因）", cases.len());
}

#[test]
fn a_job_with_every_field_filled() {
    let mut facts = BTreeMap::new();
    facts.insert("lines".to_string(), Value::Int(120));
    facts.insert("name".to_string(), Value::Str("x".to_string()));
    facts.insert("ui".to_string(), Value::Bool(true));
    let child = ChildSpec {
        table: "code-change".to_string(),
        title: "子".to_string(),
        facts: facts.clone(),
    };
    let job = Job {
        status: wait(Why::Gate),
        facts,
        lists: BTreeMap::from([(1, vec![child])]),
        entries: BTreeMap::from([(0, 1), (2, 3)]),
        backs: BTreeMap::from([(2, 1)]),
        feedback: vec![Feedback {
            from: 3,
            reason: "再改".to_string(),
            by_you: true,
        }],
        last_run: 7,
    };
    let want = concat!(
        r#"{"status":{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"gate"}},"#,
        r#""facts":{"lines":120,"name":"x","ui":true},"#,
        r#""lists":{"1":[{"table":"code-change","title":"子","facts":{"lines":120,"name":"x","ui":true}}]},"#,
        r#""entries":{"0":1,"2":3},"backs":{"2":1},"#,
        r#""feedback":[{"from":3,"reason":"再改","by_you":true}],"last_run":7}"#
    );
    assert_eq!(serde_json::to_string(&job).unwrap(), want, "{CHANGED}");
    assert_eq!(serde_json::from_str::<Job>(want).unwrap(), job, "{CHANGED}");
}

#[test]
fn extra_missing_or_unknown_is_refused() {
    let ok = format!(r#"{{"status":{{"kind":"ready","step":3}},{EMPTY_TAIL}"#);
    assert!(serde_json::from_str::<Job>(&ok).is_ok());
    let bad = [
        // 工作本身多一個欄位
        ok.replace(r#""last_run":0}"#, r#""last_run":0,"extra":1}"#),
        // 工作本身少一個欄位
        ok.replace(r#","last_run":0"#, ""),
        // 帶欄位的狀態多一個欄位
        ok.replace(r#""step":3}"#, r#""step":3,"extra":1}"#),
        // 帶欄位的狀態少一個欄位
        ok.replace(r#","step":3"#, ""),
        // 不認得的狀態
        ok.replace("ready", "paused"),
        // 等你的原因多一個欄位、不認得的原因
        format!(
            r#"{{"status":{{"kind":"waiting_you","step":2,"run":7,"why":{{"kind":"failed","reason":"x","extra":1}}}},{EMPTY_TAIL}"#
        ),
        format!(
            r#"{{"status":{{"kind":"waiting_you","step":2,"run":7,"why":{{"kind":"lost"}}}},{EMPTY_TAIL}"#
        ),
        // 子工作與退回原因多一個欄位
        ok.replace(
            r#""lists":{}"#,
            r#""lists":{"1":[{"table":"t","title":"x","facts":{},"extra":1}]}"#,
        ),
        ok.replace(
            r#""feedback":[]"#,
            r#""feedback":[{"from":1,"reason":"x","by_you":false,"extra":1}]"#,
        ),
    ];
    for text in &bad {
        assert_ne!(text, &ok, "改寫沒生效，這一筆沒驗到東西");
        assert!(
            serde_json::from_str::<Job>(text).is_err(),
            "這串應該讀不進來：{text}"
        );
    }
}

#[test]
fn today_these_slip_through() {
    for status in [
        r#"{"kind":"pending","extra":1}"#,
        r#"{"kind":"done","extra":1}"#,
        r#"{"kind":"waiting_you","step":2,"run":7,"why":{"kind":"gate","extra":1}}"#,
    ] {
        let text = format!(r#"{{"status":{status},{EMPTY_TAIL}"#);
        assert!(
            serde_json::from_str::<Job>(&text).is_ok(),
            "serde 現在會擋這串了：把它搬進 extra_missing_or_unknown_is_refused，再改檔頭：{text}"
        );
    }
}
