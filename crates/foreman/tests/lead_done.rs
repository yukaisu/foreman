//! 統籌工作底下全部結束就列進「等你」：什麼時候列、從幾點起算、通知送幾次、按〔結束這件〕，與面板上 AI 最近一次的判斷。
//!
//! 邊界：真的資料檔與寫入的執行緒；整包與面板直接組（不起 HTTP），按鈕直接叫 `press::once`，通知用真的 `waits` 與 `Notifier`、不送出去。
//! AI 不真的起：叫起來、看完由測試照 `Event` 送。
//! 保護不到：畫面怎麼畫（`web/tests/`、`scripts/web-check.mjs`）；什麼時候叫 AI（`lead_wake.rs`）。
//! 每週收工還沒接上，那支照它會改的欄位直接改資料檔。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod web_store;

use foreman::notify::chat::Sent;
use foreman::notify::{Notifier, Times, waits};
use foreman::store::said::{Gave, Said};
use foreman::store::{
    Act, Actor, By, Edit, EditAct, JobId, MarkAct, Millis, NewJob, Opening, Publish, Rearrange,
    RearrangeAct, SettleAct, SettleHow, Shelf, StoreError, SwitchAct, SwitchHow, Words,
};
use foreman::web::data;
use foreman::web::press;
use foreman::web::source::Ask;
use foreman::worker::gate::Gate;
use foreman_core::decide::{Event, Refusal, Status};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use store_common::{KID, NOW, drop_job, new_job, passed, readable, send, snapshot_of};
use web_store::{World, ago, left};

const P: Actor = Actor::Program;
const MIN: Millis = 60_000;
/// 會叫 AI 起來看的統籌工作。
const LEAD: &str = r#"format = 15
name = "lead-demo"
title = "統籌"

[[step]]
id = "run"
kind = "children"
open = true
prompt = "p/a.md"
"#;
/// 交接到收尾：停在收尾就是程式已經合併、只剩零碎事。
const WRAP: &str = r#"format = 7
name = "kid-wrap"
title = "交接到收尾"

[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
gives = ["leftovers"]

[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 不叫 AI 的舊版統籌表。
fn old_lead() -> String {
    LEAD.replace("format = 15", "format = 12")
        .replace("prompt = \"p/a.md\"\n", "")
}

fn lead(w: &mut World) -> JobId {
    w.open("lead", "門市庫存上線", LEAD, true)
}

fn new(table: &str, title: &str) -> NewJob {
    NewJob {
        snapshot: snapshot_of(table, "做一件事"),
        given: BTreeMap::new(),
        opening: Opening::StartNow,
        ..new_job(title)
    }
}

/// 底下加一件，停在一個關卡、核准就做完。
fn kid(w: &World, lead: JobId) -> JobId {
    w.h.open_job_under(new(KID, "底下的一件"), Some(lead))
        .unwrap()
}

/// 底下加一件，現在就停在收尾、剩一件要使用者決定的。
fn wrapping_kid(w: &World, lead: JobId) -> JobId {
    let id =
        w.h.open_job_under(new(WRAP, "合併了的一件"), Some(lead))
            .unwrap();
    wrap(w, id);
    id
}

/// 那件交出一件剩事，停在收尾。
fn wrap(w: &World, id: JobId) {
    let said = Some(Said::Gave(Gave {
        leftovers: Some(vec![left("說明頁的截圖要重拍", "you", "照新畫面重拍")]),
        prevent: Some(store_common::no_lesson()),
        ..Gave::default()
    }));
    let act = Act::new(id, passed(w.run(id), None), P);
    w.h.apply(Act { said, ..act }).unwrap();
}

/// 使用者把那件的零碎事談完，那件就做完。
fn settle(w: &World, id: JobId) {
    for l in w.reader.leftovers(id).unwrap() {
        w.h.settle(SettleAct {
            item: l.id,
            how: SettleHow::Done {
                how: Words::new("拍好了").unwrap(),
            },
            said: None,
            by: By::Cli,
        })
        .unwrap();
    }
    assert_eq!(status(w, id), Status::Done);
}

fn status(w: &World, id: JobId) -> Status {
    readable(w.reader.job(id).unwrap().unwrap()).row.job.status
}

fn version(w: &World, id: JobId) -> i64 {
    readable(w.reader.job(id).unwrap().unwrap()).row.version
}

fn job(w: &World, id: JobId, now: Millis) -> Value {
    let job = data::one_job(&w.reader, id, now, &Gate::new(true)).unwrap();
    job.unwrap()
}

/// 列著時是從幾點起；沒列是 `None`。列著的一起確認其他幾格。
fn since(w: &World, id: JobId) -> Option<Millis> {
    let job = job(w, id, NOW);
    if job["you"].is_null() {
        assert_ne!(job["state"], "needs_you", "{job}");
        return None;
    }
    let you = &job["you"];
    assert_eq!(
        (&job["state"], &you["kind"], &you["blocks_ai"]),
        (&json!("needs_you"), &json!("all_done"), &json!(false)),
        "{job}"
    );
    Some(you["since"].as_i64().unwrap())
}

fn listed(w: &World, id: JobId) -> bool {
    since(w, id).is_some()
}

fn counts(w: &World, id: JobId) -> [i64; 3] {
    let all = job(w, id, NOW)["children"].clone();
    ["done", "cancelled", "total"].map(|k| all[k].as_i64().unwrap())
}

/// 照畫面現在的樣子按一顆。
fn press(w: &World, shown: &Value, button: &str, action: &str, input: Value) -> Value {
    let sent = json!({
        "format": 4, "button": button, "action": action, "job": shown["id"],
        "version": shown["version"], "check": null, "input": input,
    });
    press::once(&w.db, &w.h, &sent, NOW).0
}

fn finish(w: &World, shown: &Value) -> Value {
    press(w, shown, "B85", "lead_finish", Value::Null)
}

#[test]
fn listed_only_when_there_is_one_and_all_have_ended() {
    let mut w = World::empty("lead-done-listed");
    let lead = lead(&mut w);
    assert!(!listed(&w, lead), "底下一件都沒有");
    let (one, two) = (kid(&w, lead), kid(&w, lead));
    w.approve(one);
    assert_eq!((listed(&w, lead), counts(&w, lead)), (false, [1, 0, 2]));
    drop_job(&w.h, two, "不要了", P).unwrap();
    assert_eq!((listed(&w, lead), counts(&w, lead)), (true, [1, 1, 2]));
    // 又加一件就離開；那件停在收尾也算結束，算在做完裡。
    let three = wrapping_kid(&w, lead);
    assert!(matches!(status(&w, three), Status::WaitingYou { .. }));
    assert_eq!((listed(&w, lead), counts(&w, lead)), (true, [2, 1, 3]));
    let four = kid(&w, lead);
    assert_eq!((listed(&w, lead), counts(&w, lead)), (false, [2, 1, 4]));
    w.approve(four);
    assert_eq!((listed(&w, lead), counts(&w, lead)), (true, [3, 1, 4]));
}

#[test]
fn listed_with_every_child_dropped_or_wrapping() {
    for wrap in [false, true] {
        let mut w = World::empty(&format!("lead-done-one-kind-{wrap}"));
        let lead = w.open("lead", "舊版的統籌", &old_lead(), true);
        if wrap {
            wrapping_kid(&w, lead);
        } else {
            drop_job(&w.h, kid(&w, lead), "不要了", P).unwrap();
        }
        assert!(listed(&w, lead), "wrap = {wrap}");
    }
}

/// 讀不出來的那件不知道結束了沒；底下那件自己也是統籌、停在全部結束的，還沒收，也不算。
#[test]
fn listed_waits_for_one_that_cannot_be_read_and_for_a_lead_below() {
    let mut w = World::empty("lead-done-unsure");
    let top = lead(&mut w);
    let bad = kid(&w, top);
    w.approve(bad);
    let state: String = w
        .sql
        .query_row("SELECT state FROM jobs WHERE id = ?1", [bad], |r| r.get(0))
        .unwrap();
    let put = "UPDATE jobs SET version = version + 1, state = ?2 WHERE id = ?1";
    w.exec(put, rusqlite::params![bad, r#"{"x":1}"#]);
    assert!(!listed(&w, top), "讀不出來的那件");
    w.exec(put, rusqlite::params![bad, state]);
    assert!(listed(&w, top));

    let below = w.h.open_job_under(new(LEAD, "下一層"), Some(top)).unwrap();
    w.approve(kid(&w, below));
    assert_eq!((listed(&w, below), listed(&w, top)), (true, false));
    let shown = job(&w, below, NOW);
    assert_eq!(finish(&w, &shown)["ok"], true);
    assert!(listed(&w, top));
}

/// 不在本週、沒按過開始的不列；照步驟表清單一次開完的大工作自己會往下走，也不列。
#[test]
fn listed_only_this_week_and_only_for_an_open_step() {
    let mut w = World::empty("lead-done-place");
    let lead = lead(&mut w);
    w.approve(kid(&w, lead));
    assert!(listed(&w, lead));
    w.shelve(lead, Shelf::Later);
    assert!(!listed(&w, lead), "收在以後");
    w.shelve(lead, Shelf::ThisWeek);
    assert!(!listed(&w, lead), "移回來還沒按開始");
    w.mv(lead, foreman::store::Move::Start);
    assert!(listed(&w, lead));

    let (big, kids) = w.parent("big", "照清單開的", &["一", "二"]);
    for k in kids {
        w.approve(k);
    }
    assert_eq!((listed(&w, big), counts(&w, big)), (false, [2, 0, 2]));
}

#[test]
fn since_is_when_the_last_one_ended_and_nothing_else_moves_it() {
    let mut w = World::empty("lead-done-since");
    w.at(900);
    let lead = lead(&mut w);
    let (one, two) = (kid(&w, lead), kid(&w, lead));
    w.at(800);
    drop_job(&w.h, two, "不要了", P).unwrap();
    w.at(700);
    let three = wrapping_kid(&w, lead);
    w.at(750);
    w.approve(one);
    assert_eq!(since(&w, lead), Some(ago(700)), "三件裡最晚結束的那件");

    // 談完零碎事、改標題、每週收工、移出本週再移回來，都不變。
    w.at(600);
    settle(&w, three);
    assert_eq!(since(&w, lead), Some(ago(700)), "談完零碎事");
    let title = Edit::Title(Words::new("換個名字").unwrap());
    let edit = EditAct {
        job: one,
        edit: title,
        actor: P,
    };
    w.h.edit_job(edit).unwrap();
    assert_eq!(since(&w, lead), Some(ago(700)), "改標題");
    w.exec(
        "UPDATE jobs SET place = 'done', started = 0, place_since = ?2, updated_at = ?2, version = version + 1 WHERE id = ?1",
        rusqlite::params![one, ago(500)],
    );
    assert_eq!(since(&w, lead), Some(ago(700)), "收工");
    w.shelve(lead, Shelf::Later);
    w.shelve(lead, Shelf::ThisWeek);
    w.mv(lead, foreman::store::Move::Start);
    assert_eq!(since(&w, lead), Some(ago(700)), "移出再移回");

    w.at(400);
    let four = kid(&w, lead);
    w.at(300);
    w.approve(four);
    assert_eq!(since(&w, lead), Some(ago(300)), "又一次全部結束");
}

/// 換步驟表讓一般關卡直接變成收尾：歷史沒有「停在收尾」，用停下那刻，不是開工作那刻。
#[test]
fn since_of_one_that_became_wrapping_by_a_new_table_is_when_it_stopped() {
    let mut w = World::empty("lead-done-switched");
    let plain = WRAP
        .replace("gives = [\"leftovers\"]\n", "")
        .replace("ask = \"wrap_up\"\n", "");
    let publish = |w: &World, table: &str| {
        let act = Publish {
            snapshot: snapshot_of(table, "做一件事"),
            trial: false,
            why: Words::new("多一關收尾").unwrap(),
        };
        w.h.publish_table(act, By::Cli).unwrap();
    };
    publish(&w, &plain);
    w.at(900);
    let lead = lead(&mut w);
    let id = w.h.open_job_under(new(&plain, "一件"), Some(lead)).unwrap();
    w.at(700);
    w.event(id, passed(w.run(id), None), P);
    assert!(!listed(&w, lead));
    w.at(500);
    publish(&w, WRAP);
    w.h.switch_table(SwitchAct {
        job: id,
        to: 2,
        how: SwitchHow::MoveOn,
        why: Words::new("照新版").unwrap(),
        seen: version(&w, id),
        by: By::Cli,
    })
    .unwrap();
    assert_eq!(since(&w, lead), Some(ago(700)));
}

/// 每分鐘照現在在等你的問一次、送的都成功，收到幾則。
fn hear(w: &World, n: &mut Notifier, from: i64, minutes: i64) -> Vec<String> {
    let mut out = Vec::new();
    for m in from..from + minutes {
        let now = NOW + m * MIN;
        let all = waits(&w.reader, now).unwrap();
        if let Some(text) = n.next(now, "room", Some(all), None) {
            n.done(now, &Sent::Ok);
            out.push(text);
        }
    }
    out
}

/// 已經說過「接好了」的通知。
fn notifier(w: &World) -> Notifier {
    let mut n = Notifier::open(None, NOW - 60 * MIN, None, Times::normal());
    assert_eq!(hear(w, &mut n, -60, 30).len(), 1);
    n
}

#[test]
fn told_once_each_time_all_have_ended() {
    let mut w = World::empty("lead-done-told");
    w.at(100);
    let lead = lead(&mut w);
    let one = wrapping_kid(&w, lead);
    let two = kid(&w, lead);
    let mut n = notifier(&w);
    // 底下那件自己停在關卡，先說過了。
    assert_eq!(hear(&w, &mut n, -30, 30).len(), 0);
    w.at(0);
    w.approve(two);
    let told = hear(&w, &mut n, 0, 30);
    assert_eq!(told.len(), 1, "{told:?}");
    let line = format!("• #{lead} 底下的工作都結束了，等你看結果");
    assert!(told[0].contains(&line), "{told:?}");
    // 談完零碎事、收工都不算新的一次。
    w.at(-40);
    settle(&w, one);
    w.exec(
        "UPDATE jobs SET place = 'done', started = 0, place_since = ?2, updated_at = ?2, version = version + 1 WHERE id = ?1",
        rusqlite::params![two, ago(-40)],
    );
    assert_eq!(hear(&w, &mut n, 41, 60), Vec::<String>::new());
    w.at(-120);
    let three = kid(&w, lead);
    let told = hear(&w, &mut n, 121, 30);
    assert!(told.iter().all(|t| !t.contains(&line)), "{told:?}");
    w.at(-160);
    w.approve(three);
    let told = hear(&w, &mut n, 161, 30);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains(&line), "{told:?}");
}

/// 按過晚點提醒到明天，又加一件：那次提醒到此為止，再次全部結束照樣列、照樣說。
#[test]
fn told_again_even_after_putting_it_off() {
    let mut w = World::empty("lead-done-put-off");
    w.at(100);
    let lead = lead(&mut w);
    w.approve(kid(&w, lead));
    let mut n = notifier(&w);
    let until = Some(NOW + 24 * 60 * MIN);
    let put_off = MarkAct::Snooze {
        job: lead,
        until,
        now: NOW - 20 * MIN,
    };
    w.h.mark(put_off).unwrap();
    assert_eq!(job(&w, lead, NOW)["state"], "snoozed");
    assert_eq!(hear(&w, &mut n, -20, 20), Vec::<String>::new());
    w.at(0);
    let more = kid(&w, lead);
    w.at(-30);
    w.approve(more);
    assert_eq!(since(&w, lead), Some(ago(-30)));
    let told = hear(&w, &mut n, 31, 20);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains(&format!("#{lead} ")), "{told:?}");
}

#[test]
fn pressed_finish_ends_the_lead_and_the_ai_still_looking() {
    let mut w = World::empty("lead-done-pressed");
    let lead = lead(&mut w);
    w.approve(kid(&w, lead));
    wake(&w, lead);
    assert_eq!(w.reader.runs(lead).unwrap().last().unwrap().result, None);
    let shown = job(&w, lead, NOW);
    assert_eq!(shown["buttons"]["B85"]["can"], true, "{shown}");
    let reply = finish(&w, &shown);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(status(&w, lead), Status::Done);
    let last = w.reader.runs(lead).unwrap().last().unwrap().result.clone();
    assert_eq!(last.as_deref(), Some("cancelled"));
}

/// 剛好又加一件：舊畫面按下去說過期；版本號對、底下還有沒結束的，網頁與寫入那層都不收。
#[test]
fn pressed_finish_is_refused_when_one_was_just_added() {
    let mut w = World::empty("lead-done-just-added");
    let lead = lead(&mut w);
    w.approve(kid(&w, lead));
    let old = job(&w, lead, NOW);
    kid(&w, lead);
    assert_eq!(finish(&w, &old)["error"], "stale");
    let fresh = job(&w, lead, NOW);
    assert!(fresh["buttons"].get("B85").is_none(), "{fresh}");
    let reply = finish(&w, &fresh);
    assert_eq!(reply["ok"], false, "{reply}");
    let seen = version(&w, lead);
    let approve = Event::Approve { run: w.run(lead) };
    let got = send(&w.h, lead, approve, Actor::Web { seen });
    assert!(matches!(got, Err(StoreError::Refused(_))), "{got:?}");
    assert!(matches!(status(&w, lead), Status::WaitingChildren { .. }));
}

/// 列進去之後還有退路：放棄、晚點提醒兩種都收；沒有〔暫停〕與〔子線計畫審過就直接做〕，再加一件那格就回來。
#[test]
fn pressed_ways_out_while_it_is_listed() {
    let mut w = World::empty("lead-done-ways-out");
    let lead = lead(&mut w);
    let has = |w: &World, b: &str| job(w, lead, NOW)["buttons"].get(b).is_some();
    assert_eq!(
        ["B16", "B22", "B85"].map(|b| has(&w, b)),
        [true, false, false]
    );
    let one = kid(&w, lead);
    w.approve(one);
    assert_eq!(
        ["B11", "B16", "B22", "B23", "B85"].map(|b| has(&w, b)),
        [true, false, false, true, true]
    );
    for until in [json!(NOW + 60 * MIN), Value::Null] {
        let input = json!({"until": until, "on_news": until.is_null()});
        let reply = press(&w, &job(&w, lead, NOW), "B11", "snooze_set", input);
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(reply["job"]["state"], "snoozed", "{reply}");
    }
    kid(&w, lead);
    assert_eq!(["B16", "B85"].map(|b| has(&w, b)), [true, false]);
    // 還沒全部結束時不收晚點提醒。
    let early = MarkAct::Snooze {
        job: lead,
        until: Some(NOW + MIN),
        now: NOW,
    };
    let got = w.h.mark(early);
    assert!(
        matches!(got, Err(StoreError::Refused(Refusal::NotNow))),
        "{got:?}"
    );

    let mut w = World::empty("lead-done-dropped");
    let lead = self::lead(&mut w);
    let one = kid(&w, lead);
    w.approve(one);
    let input = json!({"reason": "方向換了"});
    let reply = press(&w, &job(&w, lead, NOW), "B23", "place_drop", input);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(
        (status(&w, lead), status(&w, one)),
        (Status::Cancelled, Status::Done)
    );
}

/// 叫 AI 起來看（為什麼由寫入那筆自己算）。
fn wake(w: &World, lead: JobId) {
    w.event(lead, Event::Wake { why: Vec::new() }, P);
}

/// 現在組題目的話，看成時要記的。
fn seen(w: &World, lead: JobId) -> foreman_core::decide::WakeSeen {
    let row = readable(w.reader.job(lead).unwrap().unwrap()).row;
    w.reader.wake_facts(NOW, &row).unwrap().seen
}

fn looked(
    w: &World,
    lead: JobId,
    seen: foreman_core::decide::WakeSeen,
    text: &str,
    next_at: Option<Millis>,
) {
    let run = readable(w.reader.job(lead).unwrap().unwrap())
        .row
        .job
        .wake
        .run
        .unwrap();
    let event = Event::WakeDone {
        run,
        seen,
        judged: text.to_string(),
        memo: String::new(),
        cut: false,
        next_at,
        next_bad: None,
        add: Vec::new(),
        may_add: false,
    };
    w.event(lead, event, P);
}

fn judged(w: &World, id: JobId) -> Value {
    let all = data::panel(&w.reader, Ask::Job(id), NOW).unwrap();
    all["panel"]
        .get("judged")
        .expect("面板少了 judged 這欄")
        .clone()
}

#[test]
fn judged_shows_the_last_look_and_whether_something_ended_since() {
    let mut w = World::empty("lead-done-judged");
    let lead = lead(&mut w);
    let (one, two) = (kid(&w, lead), kid(&w, lead));
    assert_eq!(judged(&w, lead), Value::Null, "還沒看過");
    assert_eq!(judged(&w, one), Value::Null, "一般工作");
    w.approve(one);
    wake(&w, lead);
    let first = seen(&w, lead);
    // 它看的途中第二件才結束：看完的時間比較晚，但它沒看到。
    w.at(50);
    w.approve(two);
    assert_eq!(judged(&w, lead), Value::Null, "第一次還沒看完");
    w.at(40);
    let next = NOW + 600 * MIN;
    looked(&w, lead, first, "第一件\n做完了", Some(next));
    let want = json!({"at": ago(40), "text": "第一件 做完了", "next_at": next, "stale": true});
    assert_eq!(judged(&w, lead), want);
    w.at(30);
    wake(&w, lead);
    assert_eq!(judged(&w, lead), want, "第二次還在看");
    w.at(20);
    let all = seen(&w, lead);
    looked(&w, lead, all, "都合併了，目標達到。", None);
    let want =
        json!({"at": ago(20), "text": "都合併了，目標達到。", "next_at": null, "stale": false});
    assert_eq!(judged(&w, lead), want);
    assert_eq!(finish(&w, &job(&w, lead, NOW))["ok"], true);
    assert_eq!(judged(&w, lead), Value::Null, "結束之後不再給");
}

#[test]
fn judged_is_cut_after_300_characters() {
    for (n, cut) in [(300, false), (301, true)] {
        let mut w = World::empty(&format!("lead-done-cut-{n}"));
        let lead = lead(&mut w);
        w.approve(kid(&w, lead));
        wake(&w, lead);
        let all = seen(&w, lead);
        looked(&w, lead, all, &"字".repeat(n), None);
        let text = judged(&w, lead)["text"].as_str().unwrap().to_string();
        let want = "字".repeat(300) + if cut { "…" } else { "" };
        assert_eq!(text, want, "{n}");
    }
}

/// 從統籌工作底下拿出來。
fn take_out(w: &World, id: JobId) {
    let act = RearrangeAct {
        job: id,
        how: Rearrange::Detach,
        why: Words::new("無關").unwrap(),
        seen: version(w, id),
        by: By::Cli,
        editor: false,
    };
    w.h.rearrange(act).unwrap();
}

/// 把最後一件還在做的拿出去，剩下的都結束了：照樣列。
#[test]
fn listed_after_the_last_open_one_was_taken_out() {
    let mut w = World::empty("lead-done-out");
    let lead = lead(&mut w);
    let (one, two) = (kid(&w, lead), kid(&w, lead));
    w.at(50);
    w.approve(one);
    w.at(10);
    take_out(&w, two);
    assert_eq!((listed(&w, lead), counts(&w, lead)), (true, [1, 0, 1]));
    assert_eq!(since(&w, lead), Some(ago(10)), "拿出去那刻才全部結束");
}

#[test]
fn told_not_again_when_a_wrapping_one_is_taken_out() {
    let mut w = World::empty("lead-done-out-wrapping");
    let lead = lead(&mut w);
    let one = kid(&w, lead);
    let mut n = notifier(&w);
    w.at(50);
    w.approve(one);
    w.at(20);
    let wrapping = wrapping_kid(&w, lead);
    assert_eq!(hear(&w, &mut n, 1, 20).len(), 1);
    let first = since(&w, lead);
    w.at(5);
    take_out(&w, wrapping);
    assert!(listed(&w, lead));
    assert_eq!(since(&w, lead), first);
    assert_eq!(hear(&w, &mut n, 31, 20), Vec::<String>::new());
}

/// 拿出去之後它才在外面停在收尾，不算底下的事。
#[test]
fn since_stays_when_one_taken_out_wraps_up_later() {
    let mut w = World::empty("lead-done-out-then-wraps");
    let lead = lead(&mut w);
    let one = kid(&w, lead);
    let two =
        w.h.open_job_under(new(WRAP, "合併了的一件"), Some(lead))
            .unwrap();
    w.at(50);
    w.approve(one);
    w.at(10);
    take_out(&w, two);
    w.at(5);
    wrap(&w, two);
    assert_eq!(since(&w, lead), Some(ago(10)));
}

/// 停在收尾之後換版退回重做的，又在做了：之後拿出去，從那刻才算全部結束。
#[test]
fn since_of_one_sent_back_from_wrapping_is_when_it_left() {
    let mut w = World::empty("lead-done-sent-back");
    let publish = |w: &World, table: &str| {
        let act = Publish {
            snapshot: snapshot_of(table, "做一件事"),
            trial: false,
            why: Words::new("換說法").unwrap(),
        };
        w.h.publish_table(act, By::Cli).unwrap();
    };
    publish(&w, WRAP);
    w.at(900);
    let lead = lead(&mut w);
    w.approve(kid(&w, lead));
    w.at(700);
    let id = wrapping_kid(&w, lead);
    assert_eq!(since(&w, lead), Some(ago(700)));
    w.at(500);
    publish(
        &w,
        &WRAP.replace("title = \"收尾\"", "title = \"收尾看一眼\""),
    );
    let back = SwitchAct {
        job: id,
        to: 2,
        how: SwitchHow::MoveBack {
            to: "handoff".into(),
        },
        why: Words::new("重做交接").unwrap(),
        seen: version(&w, id),
        by: By::Cli,
    };
    w.h.switch_table(back).unwrap();
    assert!(!listed(&w, lead));
    w.at(10);
    take_out(&w, id);
    assert_eq!(since(&w, lead), Some(ago(10)));
}
