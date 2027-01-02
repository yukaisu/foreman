//! 放著等在網頁上看得到、按得到：`card.wait`、`card.came_from`、整包的 `when_met`，與按鈕 B87、B88、B93、B94。
//!
//! 邊界：真的資料檔與寫入的執行緒，直接叫 `press::once`，不起 HTTP（兩個開關連按開、關、開三次都算數在 `digest.rs`，跟反應鈕同一支）。
//! 等待與額度的規則在 `store_waits.rs`、`store_pace.rs`，這裡只看網頁拿到什麼、按了有沒有送到。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{AI1, FakeClock, started};
use foreman::store::read::Reader;
use foreman::store::said::{Gave, Said, SaidOption, SaidQuestion};
use foreman::store::writer::Writer;
use foreman::store::{
    Act, Actor, By, JobId, Millis, Opening, PaceWrite, Publish, Rearrange, RearrangeAct, WaitWrite,
    Words,
};
use foreman::web::{data, press};
use foreman_core::decide::Event;
use serde_json::{Value, json};
use std::path::PathBuf;
use store_common::{drop_job, passed, readable, send, temp_dir};

const T0: Millis = 1_798_434_000_000;
const DAY: Millis = 86_400_000;

struct T {
    db: PathBuf,
    clock: FakeClock,
    w: Writer,
    now: std::cell::Cell<Millis>,
}

impl T {
    fn new(name: &str) -> T {
        let db = temp_dir(name).join("foreman.db");
        let clock = FakeClock::new(T0);
        let w = Writer::open(&db, clock.clock()).unwrap();
        let now = std::cell::Cell::new(T0);
        T { db, clock, w, now }
    }

    fn at(&self, now: Millis) {
        self.clock.set(now);
        self.now.set(now);
    }

    fn home(&self) -> Value {
        data::home(&Reader::open(&self.db).unwrap(), self.now.get()).unwrap()
    }

    fn job(&self, id: JobId) -> Value {
        let all = self.home();
        let jobs = all["jobs"].as_array().unwrap();
        jobs.iter().find(|j| j["id"] == id).unwrap().clone()
    }

    fn version(&self, id: JobId) -> i64 {
        let read = Reader::open(&self.db).unwrap().job(id).unwrap().unwrap();
        readable(read).row.version
    }

    fn press(&self, button: &str, action: &str, job: Option<JobId>, input: Value) -> Value {
        let version = job.map(|id| self.version(id));
        let all = json!({"format": 4, "button": button, "action": action, "job": job,
            "version": version, "check": null, "input": input});
        press::once(&self.db, &self.w.handle(), &all, self.now.get()).0
    }

    /// AI 做到一半問了一題，停著等你答。
    fn asking(&self) -> JobId {
        let h = self.w.handle();
        let job = h.open_job(started(AI1, "問一題")).unwrap();
        let option = |key: &str| SaidOption {
            key: key.to_string(),
            text: key.to_string(),
            outcome: "照做".to_string(),
            recommended: key == "a",
            goes: None,
        };
        let q = SaidQuestion {
            text: "用哪一種？".to_string(),
            context: None,
            options: vec![option("a"), option("b")],
            default: "a".to_string(),
            due_hours: 24,
            undoable: true,
            needs_you: Some(false),
            why: None,
            redo: None,
        };
        let said = Said::Gave(Gave {
            questions: vec![q],
            ..Gave::default()
        });
        h.apply(Act {
            said: Some(said),
            ..Act::new(job, Event::Asked { run: 1, count: 1 }, Actor::Program)
        })
        .unwrap();
        job
    }

    fn wait(&self, job: JobId, kind: &str, what: Value, until: Value, on: Value) -> Value {
        let input = json!({"kind": kind, "what": what, "until": until, "job": on});
        self.press("B87", "wait_set", Some(job), input)
    }

    /// 做完一格、停在 `ask` 那一關。
    fn at_gate(&self, ask: &str) -> JobId {
        let table = format!(
            "title = \"有關卡\"\nname = \"gated\"\nformat = 12\n\n[[step]]\nid = \"one\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n\n\
             [[step]]\nid = \"look\"\nkind = \"gate\"\ntitle = \"看一眼\"\nask = \"{ask}\"\n\n\
             [[step]]\nid = \"two\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n"
        );
        let h = self.w.handle();
        let job = h.open_job(started(&table, "示範")).unwrap();
        send(&h, job, passed(1, None), Actor::Program).unwrap();
        job
    }
}

fn can(j: &Value, button: &str) -> bool {
    j["buttons"][button]["can"] == true
}

/// 四種都從按鈕設得了：畫面寫在等什麼、不列在需要你處理，核准與暫停都按不到；按〔結束等待〕回到原本那一關、沒有被核准。
#[test]
fn a_job_at_a_gate_shows_what_it_waits_for_and_comes_back() {
    let t = T::new("web_waits_gate");
    let other = t.w.handle().open_job(started(AI1, "先做的那件")).unwrap();
    let job = t.at_gate("approve_plan");
    let until = T0 + DAY;
    let named = json!({"id": other, "code": null, "title": "先做的那件"});
    let before = t.job(job);
    assert!(can(&before, "B87") && can(&before, "B14") && can(&before, "B22"));
    let none = Value::Null;
    for (kind, what, until, on, shown, waits_for) in [
        (
            "outside",
            json!("設備到貨"),
            none.clone(),
            none.clone(),
            none.clone(),
            none.clone(),
        ),
        (
            "notice",
            json!("主管點頭"),
            none.clone(),
            none.clone(),
            none.clone(),
            none.clone(),
        ),
        (
            "date",
            none.clone(),
            json!(until),
            none.clone(),
            none.clone(),
            json!({"jobs": [], "until": until, "leftovers": null, "settled": null}),
        ),
        (
            "job",
            none.clone(),
            none,
            json!(other),
            named.clone(),
            json!({"jobs": [named], "until": null, "leftovers": null, "settled": null}),
        ),
    ] {
        let back = t.wait(job, kind, what.clone(), until.clone(), on);
        assert_eq!(back["ok"], true, "{kind}：{back}");
        let j = t.job(job);
        assert_eq!(back["job"], j, "回給畫面的跟整包同一份");
        assert_eq!(
            j["card"]["wait"],
            json!({"kind": kind, "what": what, "until": until, "job": shown,
            "set_by": "you", "picked": null, "since": T0, "met_at": null, "held_by": null})
        );
        assert_eq!((&j["state"], &j["you"]), (&json!("waiting"), &Value::Null));
        assert_eq!(j["waits_for"], waits_for, "{kind}");
        for b in ["B87", "B14", "B22"] {
            assert!(j["buttons"][b].is_null(), "{kind} 不該列 {b}");
        }
        let back = t.press("B88", "wait_clear", Some(job), Value::Null);
        assert_eq!(back["ok"], true, "{back}");
        let j = &back["job"];
        assert_eq!(
            (&j["state"], &j["you"]["kind"]),
            (&json!("needs_you"), &json!("approve_plan"))
        );
        assert_eq!(j["card"]["wait"], Value::Null);
        assert!(can(j, "B14") && !can(j, "B88"));
    }
}

/// 停著等你答題的，去處還是本週：一樣寫成在等、答題的按鈕收起來。
#[test]
fn a_question_that_waits_is_not_shown_as_needing_you() {
    let t = T::new("web_waits_question");
    let job = t.asking();
    assert!(can(&t.job(job), "B12"));
    t.wait(job, "notice", json!("想清楚"), Value::Null, Value::Null);
    let j = t.job(job);
    assert_eq!(j["place"], "this_week");
    assert_eq!((&j["state"], &j["you"]), (&json!("waiting"), &Value::Null));
    assert!(j["buttons"]["B12"].is_null() && can(&j, "B88"));
}

/// 停在答題時按〔暫停〕：那題不留；移回本週按〔開始〕，AI 從那一步重新跑一次，不會停在舊的那題。
#[test]
fn pausing_at_a_question_drops_it_and_the_step_runs_again() {
    let t = T::new("web_waits_pause_question");
    let job = t.asking();
    assert!(can(&t.job(job), "B22"));
    let back = t.press("B22", "place_pause", Some(job), Value::Null);
    assert_eq!(back["ok"], true, "{back}");
    let j = &back["job"];
    assert_eq!((&j["place"], &j["you"]), (&json!("paused"), &Value::Null));
    assert!(j["buttons"]["B12"].is_null() && can(j, "B38"), "{j}");
    let back = t.press("B38", "place_this_week", Some(job), Value::Null);
    assert_eq!(back["ok"], true, "{back}");
    assert_eq!(back["job"]["you"], Value::Null, "舊的那題不會回來");
    let back = t.press("B33", "job_start", Some(job), Value::Null);
    assert_eq!(back["ok"], true, "{back}");
    let row = readable(Reader::open(&t.db).unwrap().job(job).unwrap().unwrap()).row;
    let entered: Vec<_> = row.job.entries.keys().copied().collect();
    assert_eq!(
        (row.job.last_run, entered),
        (2, vec![0]),
        "同一步、第二次執行"
    );
    assert_eq!(back["job"]["state"], "working", "{back}");
}

/// 不收的原因照寫給人看，前面不加「依步驟表無法執行」（`told`）；沒選日期、沒選哪件也是。
#[test]
fn what_cannot_be_waited_for_is_told() {
    let t = T::new("web_waits_told");
    let job = t.at_gate("merge");
    let (n, past) = (Value::Null, json!(T0 - 1));
    for (kind, until, on, want) in [
        ("job", &n, json!(job), "不可等待此工作本身"),
        ("date", &past, json!(null), "指定日期已過"),
        ("date", &n, json!(null), "請選擇等待日期"),
        ("job", &n, json!(null), "請選擇前置工作"),
        ("outside", &n, json!(null), "請輸入等待內容"),
    ] {
        let back = t.wait(job, kind, n.clone(), until.clone(), on);
        assert_eq!(back["reason"], "told", "{back}");
        assert!(back["raw"].as_str().unwrap().contains(want), "{back}");
    }
}

/// 條件到了被擋著的寫得出是被什麼擋；兩個開關從網頁按得動、整包看得到現在的樣子；〔結束等待〕不看額度。
#[test]
fn held_back_jobs_say_why_and_the_switches_work() {
    let t = T::new("web_waits_held");
    let h = t.w.handle();
    let mut parked = started(AI1, "放著等的");
    parked.opening = Opening::Undecided;
    let parked = h.open_job(parked).unwrap();
    // 開工時就排了日期的：沒有放著等那一筆，條件到了被擋著才寫得出來。
    let mut dated = started(AI1, "排了日期的");
    dated.not_before = Some(T0 + DAY);
    let dated = h.open_job(dated).unwrap();
    let day = json!(T0 + DAY);
    t.wait(parked, "date", Value::Null, day, Value::Null);
    let when = t.home()["when_met"].clone();
    assert_eq!(
        when,
        json!({"on": true, "ignore_pace": false, "held": 0, "pace": null})
    );
    assert_eq!(t.job(dated)["card"]["wait"], Value::Null);

    t.at(T0 + DAY);
    let read = |used: f64| PaceWrite::Read {
        account: "main".to_string(),
        used,
        expected: Some(50.0),
        read_at: T0 + DAY,
    };
    h.pace(read(60.0)).unwrap();
    h.wait(WaitWrite::Arrive { job: parked }).unwrap();
    let by = |id| t.job(id)["card"]["wait"]["held_by"].clone();
    assert_eq!((by(parked), by(dated)), (json!("pace"), json!("pace")));
    let wait = t.job(dated)["card"]["wait"].clone();
    assert_eq!(
        (&wait["kind"], &wait["until"], &wait["met_at"]),
        (&json!("date"), &json!(T0 + DAY), &json!(T0 + DAY))
    );
    let when = t.home()["when_met"].clone();
    assert_eq!(when["held"], 2);
    assert_eq!(
        when["pace"],
        json!({"account": "main", "used": 60.0, "expected": 50.0, "read_at": T0 + DAY, "why": null})
    );

    h.pace(PaceWrite::Missed {
        why: "沒設定".to_string(),
    })
    .unwrap();
    assert_eq!(
        (by(parked), by(dated)),
        (json!("pace_unknown"), json!("pace_unknown"))
    );
    assert_eq!(t.home()["when_met"]["pace"]["why"], "沒設定");

    let flip = |b: &str, a: &str, on: bool| {
        let back = t.press(b, a, None, json!({"on": on}));
        assert_eq!(back["ok"], true, "{back}");
        t.home()["when_met"].clone()
    };
    assert_eq!(flip("B93", "start_when_met_set", false)["on"], false);
    assert_eq!((by(parked), by(dated)), (json!("switch"), json!("switch")));
    flip("B93", "start_when_met_set", true);
    let when = flip("B94", "pace_ignore_set", true);
    assert_eq!(
        (&when["ignore_pace"], &when["held"]),
        (&json!(true), &json!(0))
    );
    flip("B94", "pace_ignore_set", false);

    for id in [parked, dated] {
        let back = t.press("B88", "wait_clear", Some(id), Value::Null);
        assert_eq!(back["ok"], true, "{back}");
        assert_eq!(back["job"]["state"], "working", "{back}");
        assert_eq!(back["job"]["card"]["wait"], Value::Null);
    }
}

/// 重新開啟的那件寫得出是從哪件來的。
#[test]
fn a_reopened_job_says_where_it_came_from() {
    let t = T::new("web_waits_from");
    let one = started(AI1, "放棄過的");
    let p = Publish {
        snapshot: one.snapshot.clone(),
        trial: false,
        why: Words::new("第一版").unwrap(),
    };
    t.w.handle().publish_table(p, By::Cli).unwrap();
    let job = t.w.handle().open_job(one).unwrap();
    drop_job(&t.w.handle(), job, "先不做", Actor::Program).unwrap();
    let back = t.press("B90", "job_reopen", Some(job), Value::Null);
    assert_eq!(back["ok"], true, "{back}");
    assert_ne!(back["job"]["id"], job);
    assert_eq!(
        back["job"]["card"]["came_from"],
        json!({"id": job, "code": null, "title": "放棄過的"})
    );
}

/// AI 拿掉最後一件要等的、又被開關擋著：沒有條件可寫也要說得出被什麼擋，按得到〔結束等待〕。
#[test]
fn nothing_left_to_wait_for_but_held_still_shows_why() {
    let t = T::new("web_waits_nothing_left");
    let h = t.w.handle();
    let other = h.open_job(started(AI1, "先做的那件")).unwrap();
    let mut after = started(AI1, "等著的");
    after.after = vec![other];
    let job = h.open_job(after).unwrap();
    h.pace(PaceWrite::StartWhenMet(false)).unwrap();
    h.rearrange(RearrangeAct {
        job,
        how: Rearrange::Wait {
            after: vec![],
            not_after: vec![other],
        },
        why: Words::new("不用等了").unwrap(),
        seen: t.version(job),
        by: By::Cli,
        editor: true,
    })
    .unwrap();
    let j = t.job(job);
    assert_eq!(j["card"]["wait"]["held_by"], "switch", "{j}");
    assert_eq!(t.home()["when_met"]["held"], 1);
    let back = t.press("B88", "wait_clear", Some(job), Value::Null);
    assert_eq!(
        (&back["ok"], &back["job"]["state"]),
        (&json!(true), &json!("working"))
    );
}
