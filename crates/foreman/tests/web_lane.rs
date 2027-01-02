//! 新面板的〔新增工作〕（B92 `job_new`）與〔升級成子專案〕（B91 `lane_wrap`）從按鈕送出到回應，與整包的 `new_job`。
//! 底下全部做完的子專案列進「需要你處理」、卡片放「看結果」也在這裡看。
//!
//! 邊界：真的資料檔與寫入的執行緒，直接叫 `press::once`，不起 HTTP。規則本身在 `store_lane.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::store::notes::{NoteDone, NoteWrite};
use foreman::store::{Actor, By, JobId, MainlineSet, Publish, Words};
use foreman::web::data;
use foreman::web::press;
use serde_json::{Value, json};
use store_common::{NOW, dump, new_job, passed, send, snapshot_of, started_walk_job};
use web_store::World;

/// 一格 AI 的表；`name` 換成要的表名。
const ONE: &str = r#"format = 1
name = "NAME"
title = "做一件事"

[[step]]
id = "do"
kind = "ai"
prompt = "p/a.md"
"#;

const LEAD: &str = r#"format = 12
name = "lead"
title = "統籌"

[[step]]
id = "run"
kind = "children"
open = true
"#;

fn world(name: &str) -> World {
    let w = World::empty(name);
    for table in ["topic", "report"] {
        publish(&w, &ONE.replace("NAME", table));
    }
    publish(&w, LEAD);
    w
}

fn publish(w: &World, table: &str) {
    let p = Publish {
        snapshot: snapshot_of(table, "做一件事"),
        trial: false,
        why: Words::new("第一版").unwrap(),
    };
    w.h.publish_table(p, By::Cli).unwrap();
}

fn press_new(w: &World, input: Value) -> Value {
    let all = json!({"format": 4, "button": "B92", "action": "job_new", "job": null, "version": null,
        "check": null, "input": input});
    press::once(&w.db, &w.h, &all, NOW).0
}

fn press_wrap(w: &World, job: JobId, version: &Value, title: &str) -> Value {
    let all = json!({"format": 4, "button": "B91", "action": "lane_wrap", "job": job, "version": version,
        "check": null, "input": {"title": title}});
    press::once(&w.db, &w.h, &all, NOW).0
}

fn topic(title: &str) -> Value {
    json!({"title": title, "purpose": "想清楚再做", "project": "不分專案", "type": "topic",
        "parent": null, "start": true})
}

fn shown(w: &World, id: &Value) -> Value {
    let home = data::home(&w.reader, NOW).unwrap();
    let jobs = home["jobs"].as_array().unwrap();
    jobs.iter().find(|j| j["id"] == *id).unwrap().clone()
}

/// 回的是新開的那件，畫面靠它打開說明；一樣的再送一次回同一件。
#[test]
fn a_new_job_comes_back_ready_to_open() {
    let w = world("web-lane-new");
    let first = press_new(&w, topic("選哪個地圖"));
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["job"]["title"], "選哪個地圖");
    assert_eq!(first["job"], shown(&w, &first["job"]["id"]));
    let again = press_new(&w, topic("選哪個地圖"));
    assert_eq!(again["job"]["id"], first["job"]["id"]);
}

/// 不收的原因整句給畫面照寫，後面的欄位少了也不會當掉。
#[test]
fn a_refused_new_job_says_why_and_writes_nothing() {
    let w = world("web-lane-no");
    let before = dump(&w.db);
    let said = press_new(&w, topic(" "));
    let want = json!({"format": 4, "ok": false, "error": "refused", "reason": "told", "raw": "要做什麼還沒寫"});
    assert_eq!(said, want);
    for (key, value) in [("start", Value::Null), ("parent", json!("12"))] {
        let mut input = topic("甲");
        input[key] = value;
        let said = press_new(&w, input);
        assert_eq!(
            (&said["ok"], &said["reason"]),
            (&json!(false), &json!("failed"))
        );
    }
    assert_eq!(press_new(&w, Value::Null)["ok"], false);
    assert_eq!(dump(&w.db), before);
}

/// 從記下的事開的（〔開成工作〕帶 `note`）：開好那條記成開成那件；那條已經不在清單上整句照回、什麼都沒寫；
/// `note` 不是編號不收。
#[test]
fn a_new_job_from_a_note_takes_it_off_the_list() {
    let w = world("web-lane-note");
    let add = NoteWrite::Add {
        text: "地圖要不要換一家".to_string(),
        project: None,
        by: By::Web,
    };
    let NoteDone::Done(note) = w.h.note(add).unwrap() else {
        panic!("記一句該收");
    };
    let mut input = topic("選哪個地圖");
    input["note"] = json!(note);
    let first = press_new(&w, input.clone());
    assert_eq!(first["ok"], true, "{first}");
    assert!(w.reader.notes().unwrap().is_empty(), "開成的該從清單拿掉");
    let before = dump(&w.db);
    input["title"] = json!("別的標題");
    let said = press_new(&w, input.clone());
    let want = json!({"format": 4, "ok": false, "error": "refused", "reason": "told",
        "raw": "這一條已經不在清單上了，沒有開"});
    assert_eq!(said, want);
    input["note"] = json!("3");
    assert_eq!(press_new(&w, input)["reason"], "failed");
    assert_eq!(dump(&w.db), before);
}

/// 有〔升級成子專案〕的按了真的升級；升級後那件、子專案自己、結束的都沒有這顆。
#[test]
fn the_wrap_button_is_there_only_when_it_works() {
    let w = world("web-lane-wrap");
    let job = press_new(&w, topic("首頁"))["job"].clone();
    assert_eq!(job["buttons"]["B91"], json!({"can": true}));
    let id = job["id"].as_i64().unwrap();
    let said = press_wrap(&w, id, &job["version"], " ");
    assert_eq!(said["reason"], "told", "{said}");
    let said = press_wrap(&w, id, &json!(99), "首頁改版");
    assert_eq!(said["error"], "stale", "{said}");
    let said = press_wrap(&w, id, &job["version"], "首頁改版");
    assert_eq!(said["ok"], true, "{said}");
    assert_eq!(said["job"]["id"], job["id"]);
    assert_eq!(
        said["job"]["version"].as_i64(),
        job["version"].as_i64().map(|v| v + 1)
    );
    assert!(said["job"]["buttons"].get("B91").is_none());
    let lane = &said["job"]["parent"];
    let lane = shown(&w, if lane.is_object() { &lane["id"] } else { lane });
    assert_eq!(lane["title"], "首頁改版");
    assert!(lane["buttons"].get("B91").is_none());

    let ended = w.h.open_job(new_job("結束的")).unwrap();
    store_common::drop_job(&w.h, ended, "不做了", Actor::Program).unwrap();
    assert!(shown(&w, &json!(ended))["buttons"].get("B91").is_none());
}

/// 底下全部做完：停下等使用者按結束，卡片在「看結果」。`card.rs` 沒分出統籌的話會在「做出來」。
#[test]
fn a_finished_lane_waits_for_you_under_results() {
    let w = world("web-lane-done");
    let kid = w.h.open_job(started_walk_job("底下的", true)).unwrap();
    let version = shown(&w, &json!(kid))["version"].clone();
    let said = press_wrap(&w, kid, &version, "首頁改版");
    let lane = &said["job"]["parent"];
    let lane = if lane.is_object() { &lane["id"] } else { lane }.clone();
    let before = shown(&w, &lane);
    assert_eq!(
        (&before["you"], &before["card"]["column"]),
        (&Value::Null, &json!("result"))
    );
    let topic = w.h.open_job(foreman::store::NewJob {
        snapshot: snapshot_of(&ONE.replace("NAME", "topic"), "做一件事"),
        given: Default::default(),
        ..started_walk_job("討論", true)
    });
    // 只留做得完的那件在底下。
    store_common::drop_job(&w.h, kid, "不做了", Actor::Program).unwrap();
    let topic = topic.unwrap();
    let act = foreman::store::RearrangeAct {
        job: topic,
        how: foreman::store::Rearrange::Attach {
            under: lane.as_i64().unwrap(),
        },
        why: Words::new("同一件事").unwrap(),
        seen: shown(&w, &json!(topic))["version"].as_i64().unwrap(),
        by: By::Cli,
        editor: false,
    };
    w.h.rearrange(act).unwrap();
    assert_eq!(shown(&w, &lane)["you"], Value::Null);
    let read = w.reader.job(topic).unwrap().unwrap();
    let run = store_common::readable(read).row.job.status.run().unwrap();
    send(&w.h, topic, passed(run, None), Actor::Program).unwrap();
    let done = shown(&w, &lane);
    assert_eq!(done["you"]["kind"], "all_done", "{done}");
    assert_eq!(done["buttons"]["B85"]["can"], true);
    assert_eq!(done["card"]["column"], "result");
}

/// 整包的 `new_job`：照規則那支給；一張步驟表都沒發布時是 null，畫面不放入口。
#[test]
fn the_home_carries_the_form_choices() {
    let empty = World::empty("web-lane-none");
    let home = |w: &World| data::home(&w.reader, NOW).unwrap()["new_job"].clone();
    assert_eq!(home(&empty), Value::Null);
    let w = world("web-lane-choices");
    assert_eq!(home(&w)["types"], json!(["topic", "measure", "document"]));
    assert!(home(&w)["projects"].is_array());
    assert_eq!(home(&w)["mainlines"], json!([]));
    let line = MainlineSet {
        name: Words::new("書店").unwrap(),
        projects: Vec::new(),
        olds: Vec::new(),
    };
    w.h.set_mainline(line).unwrap();
    assert_eq!(home(&w)["mainlines"], json!(["書店"]));
}

/// 選「不分專案（某條）」送出的主線收得到（`outer.rs` 讀 `stream` 那一行），沒帶的照錯誤本身的字回。
#[test]
fn a_new_job_carries_the_mainline_picked() {
    let w = world("web-lane-mainline");
    for name in ["工具與流程", "書店"] {
        let line = MainlineSet {
            name: Words::new(name).unwrap(),
            projects: Vec::new(),
            olds: Vec::new(),
        };
        w.h.set_mainline(line).unwrap();
    }
    let before = dump(&w.db);
    let said = press_new(&w, topic("選哪個地圖"));
    let raw = "「不分專案」看不出屬於哪條主線";
    let want = json!({"format": 4, "ok": false, "error": "refused", "reason": "told", "raw": raw});
    assert_eq!(said, want);
    assert_eq!(dump(&w.db), before);
    let mut input = topic("選哪個地圖");
    input["stream"] = json!("書店");
    let got = press_new(&w, input);
    assert_eq!(got["ok"], true, "{got}");
    assert_eq!(got["job"]["stream"], "書店");
}
