//! 新面板的幾塊接起來才測得到的：在網頁按下去 → 巡查真的走 → 再看網頁拿到什麼。
//! 等待、選項的去向、自動開始、子專案、重新開啟各自的規則不在這裡重測。
//!
//! 邊界：真的資料檔、寫入、巡查、派工單與題目，AI 換成測試的函式，時間由測試撥，7 天用量的讀數由測試直接寫；按鈕直接叫 `press::once`，不起 HTTP。
//! 已經在別支守著、這裡不重寫的：
//! - 一份讀數最多放一件、三件同時等到、砍在開始前後：`engine_waits.rs`、`store_pace.rs`。
//! - 7 天用量超過每天進度就不自己開始（差一點點、剛好相等）：`store_pace.rs`。
//! - 四種等待各自的規則、互相等、好幾題的先後：`store_waits.rs`；網頁寫得出被什麼擋：`web_waits.rs`。
//! - 升級成子專案後，原本那件的狀態與授權一個字不變：`store_lane.rs`；重新開啟的各種來歷：`store_reopen.rs`。
//!
//! 保護不到：真的瀏覽器（`scripts/web-check-work-real.mjs`）、真的 Claude Code。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, Flow, brief, flow_moving};
use foreman::store::{Actor, By, JobId, PaceWrite, Publish, Words};
use foreman::web::{data, press};
use foreman::worker::message::Order;
use serde_json::{Value, json};
use store_common::{NOW, drop_job, snapshot_of};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
const AI2: &str = r#"format = 12
name = "two"
title = "兩格"
[[step]]
id = "make"
kind = "ai"
prompt = "p/a.md"
[[step]]
id = "more"
kind = "ai"
prompt = "p/a.md"
"#;
const LEAD: &str = r#"title = "統籌"
name = "lead"
format = 12
[[step]]
id = "run"
kind = "children"
open = true
"#;

/// 做完一格就停在 `ask` 那一關，過了關還有一格。
fn gated(ask: &str) -> String {
    format!(
        "{}[[step]]\nid = \"look\"\nkind = \"gate\"\ntitle = \"看一眼\"\nask = \"{ask}\"\n[[step]]\nid = \"after\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n",
        AI2.split_inclusive("prompt = \"p/a.md\"\n").next().unwrap()
    )
}

fn easy(name: &str) -> Flow {
    flow_moving(name, |_: &Order| Answer::passed(json!({})))
}

fn open(f: &Flow, table: &str) -> JobId {
    let read = |_: &str| Ok("做一件事".to_string());
    f.open(table, &read, &[], brief("能匯出成表格檔", "", ""))
}

/// 重新開啟、升級要照步驟表現在的版本開，得先發布。
fn publish(f: &Flow, table: &str) {
    let p = Publish {
        snapshot: snapshot_of(table, "做一件事"),
        trial: false,
        why: Words::new("第一版").unwrap(),
    };
    f.h.publish_table(p, By::Cli).unwrap();
}

fn home(f: &Flow) -> Value {
    data::home(&f.reader(), f.now()).unwrap()
}

fn job(f: &Flow, id: JobId) -> Value {
    let all = home(f);
    let jobs = all["jobs"].as_array().unwrap();
    jobs.iter().find(|j| j["id"] == id).unwrap().clone()
}

/// 照網頁送：版本號與「看到的那一版」都從整包拿，按不到的就是失敗。
fn press(f: &Flow, id: JobId, button: &str, action: &str, input: Value) -> Value {
    let j = job(f, id);
    let b = &j["buttons"][button];
    assert_eq!(b["can"], true, "{button} 按不到：{j}");
    let sent = json!({"format": 4, "button": button, "action": action, "job": id,
        "version": j["version"], "check": b["check"], "input": input});
    let back = press::once(&f.db, &f.h, &sent, f.now()).0;
    assert_eq!(back["ok"], true, "{back}");
    back
}

fn flip(f: &Flow, button: &str, action: &str, on: bool) {
    let sent = json!({"format": 4, "button": button, "action": action, "job": null,
        "version": null, "check": null, "input": {"on": on}});
    let back = press::once(&f.db, &f.h, &sent, f.now()).0;
    assert_eq!(back["ok"], true, "{back}");
}

fn wait(f: &Flow, id: JobId, kind: &str, until: Option<i64>, on: Option<JobId>) {
    let what = ["outside", "notice"].contains(&kind).then_some("設備到貨");
    let input = json!({"kind": kind, "what": what, "until": until, "job": on});
    press(f, id, "B87", "wait_set", input);
}

fn rounds(f: &mut Flow, n: usize) {
    for _ in 0..n {
        f.tick_after(1_000);
    }
}

fn usage(f: &Flow, used: f64) {
    let read = PaceWrite::Read {
        account: "main".to_string(),
        used,
        expected: Some(50.0),
        read_at: f.now(),
    };
    f.h.pace(read).unwrap();
}

/// 選了「延後到某天」：10 秒後收進等待中、AI 停著；到了那天巡查自己接著做，派工單帶著你選的那個。
#[test]
fn a_put_off_choice_comes_back_with_the_answer() {
    let mut f = flow_moving("together-choice", |o: &Order| {
        if !o.answers.is_empty() {
            return Answer::passed(json!({}));
        }
        Answer::asking(
            json!({"summary": {"asks": "現在測還是等設備？"}, "questions": [{
            "text": "現在測還是等設備？", "context": "設備月底到", "due_hours": 24, "undoable": true, "needs_you": false, "default": "now",
            "options": [
                {"key": "now", "text": "現在測", "outcome": "先用舊的測", "recommended": true},
                {"key": "later", "text": "延後", "outcome": "到貨再測", "recommended": false,
                    "goes": {"to": "date", "date": "2026-12-20"}},
            ]}]}),
        )
    });
    let id = open(&f, AI2);
    rounds(&mut f, 3);
    let asked = job(&f, id);
    assert_eq!(asked["you"]["kind"], "choose", "{asked}");
    press(&f, id, "B12", "question_answer", json!({"key": "later"}));
    assert_eq!(job(&f, id)["card"]["wait"], Value::Null, "10 秒內還能復原");
    f.tick_after(11_000);
    rounds(&mut f, 2);
    let j = job(&f, id);
    let w = &j["card"]["wait"];
    assert_eq!(
        (&j["state"], &j["you"], &w["kind"], &w["set_by"]),
        (
            &json!("waiting"),
            &Value::Null,
            &json!("date"),
            &json!("option")
        ),
        "{j}"
    );
    assert_eq!(f.times("make"), 1, "等的時候不叫 AI");
    let until = w["until"].as_i64().unwrap();
    f.tick_after(until - f.now() - 1);
    assert_eq!(f.times("make"), 1, "差一點點還沒到");
    f.tick_after(1);
    rounds(&mut f, 4);
    let asked = f.sys.asked.borrow().clone();
    let again = &asked.iter().filter(|(s, _, _)| s == "make").nth(1);
    let text = &again.expect("到了那天該接著做").2;
    assert!(text.contains("延後"), "派工單沒帶你選的：\n{text}");
}

/// 停在核准計畫、合併的，等到的那天只回到需要你處理：沒有替你核准，後面那格沒有跑。
#[test]
fn a_gate_is_never_passed_when_the_day_comes() {
    let mut f = easy("together-gate");
    for ask in ["approve_plan", "merge"] {
        let id = open(&f, &gated(ask));
        f.until_gate(id, "look");
        let was = f.status(id);
        wait(&f, id, "date", Some(f.now() + DAY), None);
        rounds(&mut f, 2);
        let j = job(&f, id);
        assert_eq!((&j["state"], &j["you"]), (&json!("waiting"), &Value::Null));
        f.tick_after(DAY);
        rounds(&mut f, 3);
        let j = job(&f, id);
        assert_eq!(
            (&j["state"], &j["you"]["kind"], &j["card"]["wait"]),
            (&json!("needs_you"), &json!(ask), &Value::Null),
            "{j}"
        );
        assert_eq!(f.status(id), was, "關卡不該動");
    }
    assert_eq!(f.times("after"), 0);
}

/// 網頁上的兩個開關真的管到巡查：關著時到期只寫原因，〔不再等待〕照樣走；超過每天進度時不走，開「不管每天額度」才走。
#[test]
fn the_switches_on_the_page_reach_the_patrol() {
    let mut f = easy("together-switch");
    let ids = [(); 3].map(|()| open(&f, AI2));
    for id in ids {
        wait(&f, id, "date", Some(f.now() + DAY), None);
    }
    let ran = |f: &Flow| f.times("make");
    let by = |f: &Flow, id| job(f, id)["card"]["wait"]["held_by"].clone();
    let before = ran(&f);
    flip(&f, "B93", "start_when_met_set", false);
    f.pass(DAY);
    usage(&f, 10.0);
    rounds(&mut f, 3);
    assert_eq!(ran(&f), before);
    assert!(ids.iter().all(|&id| by(&f, id) == "switch"));
    assert_eq!(home(&f)["when_met"]["held"], 3);
    press(&f, ids[0], "B88", "wait_clear", Value::Null);
    f.until_it_stops(ids[0]);
    assert_eq!(ran(&f), before + 1, "使用者按的不看開關");

    flip(&f, "B93", "start_when_met_set", true);
    f.pass(1_000);
    usage(&f, 60.0);
    rounds(&mut f, 3);
    assert_eq!(
        (ran(&f), by(&f, ids[1])),
        (before + 1, json!("pace")),
        "超過每天進度"
    );
    flip(&f, "B94", "pace_ignore_set", true);
    rounds(&mut f, 6);
    assert_eq!(ran(&f), before + 3);
    assert_eq!(home(&f)["when_met"]["held"], 0);
}

/// 等的那件被放棄：一定出現在需要你處理、不自己開始；按〔照樣開始〕，還沒開始的從頭、做到一半的從停下那格接。
#[test]
fn when_the_awaited_job_is_dropped_you_are_told() {
    let mut f = easy("together-dropped");
    let other = open(&f, &gated("approve_plan"));
    f.until_gate(other, "look");
    // 開出來就按過開始，第一格的 AI 已經在做；設等待會請它停。
    let first_step = open(&f, AI2);
    wait(&f, first_step, "job", None, Some(other));
    // 過了關、第二格的 AI 正在做的時候設等待。
    let half = open(&f, &gated("approve_plan"));
    f.until_gate(half, "look");
    f.sys.hang.set(true);
    f.approve(half);
    rounds(&mut f, 3);
    assert_eq!(f.times("after"), 1);
    wait(&f, half, "job", None, Some(other));
    rounds(&mut f, 3);
    assert_eq!(f.sys.units.borrow().len(), 0, "正在做的那個 AI 要停下");
    f.sys.hang.set(false);

    let made = f.times("make");
    drop_job(&f.h, other, "不做了", Actor::Program).unwrap();
    rounds(&mut f, 4);
    for id in [first_step, half] {
        let j = job(&f, id);
        assert_eq!(
            (&j["state"], &j["you"]["other"], &j["card"]["wait"]),
            (&json!("needs_you"), &json!("after_cancelled"), &Value::Null),
            "{j}"
        );
    }
    assert_eq!((f.times("make"), f.times("after")), (made, 1));
    press(&f, half, "B72", "start_anyway", Value::Null);
    f.until_it_stops(half);
    assert_eq!(
        (f.times("make"), f.times("after")),
        (made, 2),
        "做到一半的從停下那格接，前一格不重做"
    );
    press(&f, first_step, "B72", "start_anyway", Value::Null);
    f.until_it_stops(first_step);
    assert_eq!(f.times("make"), made + 1);
}

/// 等待中的收進子專案：還在等、時候到了照樣自己開始；底下全做完，子專案停下來等你按結束，沒有自己結束。
#[test]
fn a_waiting_job_keeps_waiting_inside_a_lane() {
    let mut f = easy("together-lane");
    publish(&f, LEAD);
    let id = open(&f, AI2);
    wait(&f, id, "date", Some(f.now() + DAY), None);
    let before = job(&f, id)["card"]["wait"].clone();
    press(&f, id, "B91", "lane_wrap", json!({"title": "首頁改版"}));
    let j = job(&f, id);
    assert_eq!(
        (&j["card"]["wait"], &j["state"]),
        (&before, &json!("waiting"))
    );
    let lane = j["parent"]["id"].as_i64().unwrap_or_else(|| panic!("{j}"));
    rounds(&mut f, 2);
    assert_ne!(job(&f, lane)["state"], "needs_you");
    f.tick_after(DAY);
    f.until_it_stops(id);
    rounds(&mut f, 3);
    assert_eq!(job(&f, id)["state"], "finished");
    let l = job(&f, lane);
    assert_eq!(
        (&l["state"], &l["you"]["kind"]),
        (&json!("needs_you"), &json!("all_done")),
        "{l}"
    );
    press(&f, lane, "B85", "lead_finish", Value::Null);
    assert_eq!(job(&f, lane)["state"], "finished");
}

/// 做完的重新開啟：另開一件、寫得出從哪件來，巡查幾輪都不自己開始；原本那件不動。
#[test]
fn a_reopened_job_does_not_start_by_itself() {
    let mut f = easy("together-reopen");
    publish(&f, AI2);
    let old = open(&f, AI2);
    f.until_it_stops(old);
    let version = job(&f, old)["version"].clone();
    let back = press(&f, old, "B90", "job_reopen", Value::Null);
    let new = back["job"]["id"].as_i64().unwrap();
    assert_ne!(new, old);
    let ran = f.times("make");
    usage(&f, 1.0);
    rounds(&mut f, 5);
    let j = job(&f, new);
    assert_eq!(j["card"]["came_from"]["id"], old);
    assert_eq!(
        (j["state"].clone(), f.times("make")),
        (json!("not_started"), ran),
        "{j}"
    );
    assert_eq!(job(&f, old)["version"], version);
    assert!(f.now() > NOW);
}
