//! 你在〔對話〕打的一句：照一份步驟表真的走（資料檔、巡查、派工單、題目、收結果、網頁按鈕的處理都是真的，
//! AI 換成測試的函式；工人那一側由 `flow_common` 扮演：派工單帶的話跟題目一起讀到、寫 `heard.json`，跟結果檔同一刻寫好）。
//!
//! 1. AI 格子失敗停下時送一句：跟〔重試〕同一筆，工作回到在做；重做那一格的題目有那句，AI 只讀到一次，
//!    之後再叫 AI 不再帶（讀到與交結果同一刻，巡查收結果那輪先記讀到）。
//! 2. 有題目沒答時送一句：存著、不叫 AI、版本號不動；答完接回時跟答案一起帶給 AI。
//! 3. 停在關卡時送一句：存著；退回重寫那次叫 AI 時帶給它。
//! 4. 你在編輯器開著要接回的那段對話時送一句（帶著重做）：AI 沒被起，首頁那件寫〔等你關對話〕、輸入框照「先存著」；
//!    登記拿掉後下一輪就起，題目帶著那句。登記壞掉時照常起、頁頂亮提醒。
//!
//! 保護不到：做到一半插話（工人與假 AI 在 `worker_run.rs`，巡查送檔與收讀到在 `watch_tick.rs`）；
//! 程式格子失敗時送一句只存著不重跑（`web_press_table.rs` 的 `chat_mode_follows_where_the_job_is`）；
//! 真的 Claude Code 讀不讀得到（`claude_real.rs` 的 `hears_midway`、升版檢查第 13 項）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, Flow, brief, flow};
use foreman::store::{Actor, AnswerHow, By, JobId, QuestionWrite};
use foreman::worker::message::Order;
use foreman::worker::parts::CHAT_TITLE;
use foreman_core::decide::{Event, Status, Why};
use serde_json::{Value, json};
use std::cell::Cell;
use std::rc::Rc;
use store_common::send;

const TABLE: &str = r#"format = 4
name = "c"
title = "對話"
[[step]]
id = "make"
kind = "ai"
prompt = "make.md"
[[step]]
id = "ok"
kind = "gate"
title = "看一下"
reject_to = "make"
"#;

const LINE: &str = "匯出的日期要用台北時間，不要用 UTC";

fn open(f: &Flow) -> JobId {
    let read = |rel: &str| Ok(format!("（{rel} 的內容）"));
    f.open(TABLE, &read, &[], brief("能匯出成表格檔", "", ""))
}

/// 在網頁按〔送出〕（`press::once`，跟網頁後端同一支）。
fn send_line(f: &Flow, job: JobId, text: &str) -> Value {
    let all = json!({
        "format": 4, "button": "B37", "action": "chat_send", "job": job,
        "version": f.row(job).version, "check": null, "input": {"text": text},
    });
    let (reply, _) = foreman::web::press::once(&f.db, &f.h, &all, f.now());
    assert_eq!(reply["ok"], true, "送出沒成功：{reply}");
    reply
}

/// 這件你說的每一句：（字, 哪次執行讀到）；還沒送到的執行是「空」。
fn yours(f: &Flow, job: JobId) -> Vec<String> {
    f.sql(&format!(
        "SELECT text || '|' || coalesce(run, '空') FROM chat WHERE job_id = {job} AND who = 'you' ORDER BY id"
    ))
}

/// 叫 `make` 那一格第 n 次（從 0 算）的題目。
fn prompt(f: &Flow, n: usize) -> String {
    (f.sys.asked.borrow().iter())
        .filter(|(s, _, _)| s == "make")
        .nth(n)
        .map(|(_, _, t)| t.clone())
        .unwrap_or_else(|| panic!("make 沒有第 {n} 次"))
}

#[test]
fn a_line_after_an_ai_failure_redoes_the_step_with_it() {
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    let mut f = flow("chat-retry", move |_: &Order| {
        seen.set(seen.get() + 1);
        if seen.get() == 1 {
            Answer::failed("匯出的日期跟畫面上的差 8 小時", json!({}))
        } else {
            Answer::passed(json!({}))
        }
    });
    let job = open(&f);
    let stopped = f.until_it_stops(job);
    assert!(
        matches!(stopped, Status::WaitingYou { .. }),
        "AI 那一格失敗該停下：{stopped:?}"
    );
    let before = f.row(job).version;
    let reply = send_line(&f, job, LINE);
    assert_eq!(reply["job"]["version"], before + 1, "跟重試同一筆，只加一");
    assert_eq!(reply["job"]["state"], "working", "回到在做：{reply}");
    assert_eq!(reply["job"]["ai"]["chat_mode"], "live");
    assert_eq!(yours(&f, job), [format!("{LINE}|空")]);
    f.until_gate(job, "ok");
    assert_eq!(calls.get(), 2, "失敗一次、帶話重做一次");
    assert!(!prompt(&f, 0).contains(CHAT_TITLE), "第一次沒有對話那段");
    let again = prompt(&f, 1);
    assert!(
        again.contains(&format!("{CHAT_TITLE}\n")) && again.contains(LINE),
        "重做那次的題目要有那句：\n{again}"
    );
    assert_eq!(f.sys.heard.borrow().len(), 1, "AI 只讀到一次");
    // 讀到記在重做那次執行（讀到與交結果同一刻，收結果那輪先記讀到）。
    let redo = f.sql(&format!(
        "SELECT max(run) FROM runs WHERE job_id = {job} AND step = 0"
    ));
    assert_eq!(yours(&f, job), [format!("{LINE}|{}", redo[0])]);
    assert!(f.reader().unsent_chat(job).unwrap().is_empty());
    // 退回重寫再叫一次 AI：讀到過的不再帶。
    let Status::WaitingYou { run, .. } = f.status(job) else {
        panic!("該停在關卡");
    };
    let reject = Event::Reject {
        run,
        note: "再看一次".to_string(),
    };
    send(
        &f.h,
        job,
        reject,
        Actor::Cli {
            seen: f.row(job).version,
        },
    )
    .unwrap();
    f.until_gate(job, "ok");
    assert!(!prompt(&f, 2).contains(CHAT_TITLE), "讀到過的不再帶");
    assert_eq!(f.sys.heard.borrow().len(), 1);
}

#[test]
fn a_line_while_a_question_is_open_waits_for_the_answer() {
    let mut f = flow("chat-asked", |order: &Order| {
        if order.answers.is_empty() {
            let options = json!([
                {"key": "csv", "text": "CSV", "outcome": "做成 CSV", "recommended": true},
                {"key": "xlsx", "text": "Excel", "outcome": "做成 Excel", "recommended": false},
            ]);
            Answer::asking(json!({
                "summary": {"asks": "匯出前要問一件事"},
                "questions": [{"text": "要匯出成哪種格式？", "options": options, "default": "csv",
                               "due_hours": 12, "undoable": true, "needs_you": false}],
            }))
        } else {
            Answer::passed(json!({}))
        }
    });
    let job = open(&f);
    f.tick_after(1_000);
    f.tick_after(1_000);
    let before = f.row(job).version;
    let reply = send_line(&f, job, LINE);
    assert_eq!(reply["job"]["ai"]["chat_mode"], "asked");
    assert_eq!(f.row(job).version, before, "存著，版本號不動");
    f.tick_after(1_000);
    assert_eq!(f.sys.asked.borrow().len(), 1, "有題目沒答時不叫 AI");
    f.h.question(QuestionWrite::Answer(foreman::store::Answer {
        job,
        question: 1,
        key: "xlsx".to_string(),
        how: AnswerHow::Chosen(By::Web),
        text: Some("要匯出成哪種格式？".to_string()),
    }))
    .unwrap();
    f.until_gate(job, "ok");
    let resumed = prompt(&f, 1);
    assert!(resumed.contains(LINE), "答完接回時帶那句：\n{resumed}");
    assert!(resumed.contains("→ Excel（使用者選的）"));
    assert_eq!(f.sys.heard.borrow().len(), 1);
    assert!(f.reader().unsent_chat(job).unwrap().is_empty());
}

#[test]
fn a_line_at_a_gate_goes_with_the_next_ai_call() {
    let mut f = flow("chat-gate", |_: &Order| Answer::passed(json!({})));
    let job = open(&f);
    f.until_gate(job, "ok");
    let before = f.row(job).version;
    let reply = send_line(&f, job, LINE);
    assert_eq!(reply["job"]["ai"]["chat_mode"], "later");
    assert_eq!(f.row(job).version, before, "存著，版本號不動");
    assert!(matches!(
        f.status(job),
        Status::WaitingYou { why: Why::Gate, .. }
    ));
    f.tick_after(1_000);
    assert_eq!(f.sys.asked.borrow().len(), 1, "停在關卡時不叫 AI");
    let Status::WaitingYou { run, .. } = f.status(job) else {
        panic!("該停在關卡");
    };
    let reject = Event::Reject {
        run,
        note: "再改一下".to_string(),
    };
    send(&f.h, job, reject, Actor::Cli { seen: before }).unwrap();
    f.until_gate(job, "ok");
    assert!(prompt(&f, 1).contains(LINE), "退回重寫那次帶那句");
    assert_eq!(f.sys.heard.borrow().len(), 1);
}

/// 假造一筆「這支測試的程序在編輯器開著 `session`」的登記。
fn register(f: &Flow, name: &str, session: &str) {
    let dir = f.root.join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let pid = std::process::id();
    let start = foreman::worker::editor::proc_start(pid).unwrap();
    let v = json!({"pid": pid, "sessionId": session, "procStart": start, "entrypoint": "claude-vscode"});
    std::fs::write(dir.join(name), v.to_string()).unwrap();
}

/// 首頁那件現在的樣子（帶巡查算的被擋原因）。
fn home_job(f: &Flow, job: JobId) -> Value {
    let home = foreman::web::data::home_gated(&f.reader(), f.now(), &f.gate()).unwrap();
    (home["jobs"].as_array().unwrap().iter())
        .find(|j| j["id"] == job)
        .unwrap()
        .clone()
}

#[test]
fn an_open_editor_holds_the_redo_until_it_is_closed() {
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    let mut f = flow("chat-editor", move |_: &Order| {
        seen.set(seen.get() + 1);
        if seen.get() == 1 {
            Answer::failed("匯出的日期跟畫面上的差 8 小時", json!({}))
        } else {
            Answer::passed(json!({}))
        }
    });
    let job = open(&f);
    f.until_it_stops(job);
    // 工人跑過那一格會記下對話編號；你在編輯器打開了那一段。
    foreman::worker::talks::remember(&f.root.join("runs"), job, "make", "sess-1").unwrap();
    register(&f, "1.json", "sess-1");
    send_line(&f, job, LINE);
    f.tick_after(1_000);
    f.tick_after(1_000);
    assert_eq!(calls.get(), 1, "編輯器開著時不起 AI");
    let row = home_job(&f, job);
    assert_eq!(row["ai"]["blocked"]["why"], "editor_open", "{row}");
    assert_eq!(row["ai"]["chat_mode"], "live");
    std::fs::remove_file(f.root.join("sessions").join("1.json")).unwrap();
    f.until_gate(job, "ok");
    assert_eq!(calls.get(), 2, "關掉後就起");
    assert!(prompt(&f, 1).contains(LINE));
    assert!(home_job(&f, job)["ai"]["blocked"].is_null());
    assert!(f.gate().editor_health().is_none());
}
