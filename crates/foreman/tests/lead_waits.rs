//! 統籌工作的 AI 看完時改底下的工作要等誰（`store/lead_waits.rs`）：改得成什麼樣、哪些不收、不收時退得乾不乾淨。
//! 最該守住的是：等過的那件被放棄之後，它改不出「什麼都不用等、自己開始」。
//!
//! 邊界：真的資料檔與寫入的執行緒；會不會自己開始那幾段跑真的巡查。AI 不真的起，叫起來與看完由測試照 `Event` 送。
//! 先後本身的規則一條一條在 `store_rearrange.rs`；收到一半出錯在這裡測；真的砍掉控制程式再重開在 `lead_wake.rs`。
//! 正式的題目檔（`tables/prompts/lead-wake.md`）教怎麼改的那一節也在這裡查：例子真的改得成、數字與欄位名跟程式一樣。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{Crash, DyingOutside, DyingStore, log_path, tables_dir};
use foreman::cmd_job::text::{Steps, note};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Engine, NoHand};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    ADD_AGAIN_MIN, Actor, Applied, By, CHANGE_EACH, CHANGE_FIELDS, CHANGE_KIND, Changed, JobId,
    JobRow, MarkAct, NewJob, Opening, Publish, REASON_MAX, Rearrange, RearrangeAct, StoreError,
    Words,
};
use foreman_core::decide::{ChildSpec, Event, Note, Status, Why};
use foreman_core::table::Value;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use store_common::{KID, NOW, drop_job, new_job, readable, send, snapshot_of, temp_dir};

const P: Actor = Actor::Program;
const LEAD: &str = r#"format = 15
name = "lead-demo"
title = "統籌"

[[step]]
id = "run"
kind = "children"
open = true
prompt = "p/a.md"
"#;

struct World {
    db: PathBuf,
    // 丟掉就停掉寫入的執行緒。
    _writer: Writer,
    h: Handle,
    clock: Arc<AtomicI64>,
    lead: JobId,
}

/// 停在一個關卡、核准就做完的一件；`after` 有東西就先等。
fn gate(title: &str, after: &[JobId]) -> NewJob {
    NewJob {
        snapshot: snapshot_of(KID, "看"),
        given: BTreeMap::new(),
        opening: Opening::StartNow,
        after: after.to_vec(),
        ..new_job(title)
    }
}

/// `改先後` 一筆；`after`、`not_after` 空的就不寫那欄。
fn change(job: JobId, after: &str, not_after: &str) -> ChildSpec {
    let mut facts = BTreeMap::from([
        ("工作".to_string(), Value::Int(job)),
        ("為什麼".to_string(), Value::Str("先補資料。".to_string())),
    ]);
    for (name, v) in [("等", after), ("不等", not_after)] {
        if !v.is_empty() {
            facts.insert(name.to_string(), Value::Str(v.to_string()));
        }
    }
    ChildSpec {
        table: CHANGE_KIND.to_string(),
        title: format!("工作 {job}"),
        facts,
    }
}

/// 要加的一件，合規矩。
fn add(title: &str) -> ChildSpec {
    ChildSpec {
        table: "topic".to_string(),
        title: title.to_string(),
        facts: ["目標", "為什麼"]
            .map(|k| (k.to_string(), Value::Str("缺一塊".to_string())))
            .into(),
    }
}

impl World {
    fn new(name: &str) -> World {
        let db = temp_dir(&format!("lead-waits-{name}")).join("foreman.db");
        std::fs::create_dir_all(tables_dir(&db)).unwrap();
        let clock = Arc::new(AtomicI64::new(NOW));
        let see = clock.clone();
        let writer = Writer::open(&db, Box::new(move || see.load(SeqCst))).unwrap();
        let h = writer.handle();
        let topic = Publish {
            snapshot: snapshot_of(&KID.replace("\"kid\"", "\"topic\""), ""),
            trial: false,
            why: Words::new("第一版").unwrap(),
        };
        h.publish_table(topic, By::Cli).unwrap();
        let lead = NewJob {
            snapshot: snapshot_of(LEAD, "看"),
            ..gate("訂單匯出", &[])
        };
        let lead = h.open_job(lead).unwrap();
        World {
            db,
            _writer: writer,
            h,
            clock,
            lead,
        }
    }

    fn kid(&self, title: &str, after: &[JobId]) -> JobId {
        (self.h.open_job_under(gate(title, after), Some(self.lead))).unwrap()
    }

    fn row(&self, id: JobId) -> JobRow {
        let read = Reader::open(&self.db).unwrap().job(id).unwrap().unwrap();
        readable(read).row
    }

    fn later(&self) -> i64 {
        self.clock.fetch_add(1_000, SeqCst) + 1_000
    }

    fn say(&self) {
        let (job, now, text) = (self.lead, self.later(), "再看一下".to_string());
        self.h.mark(MarkAct::Say { job, text, now }).unwrap();
    }

    /// 使用者說一句，叫 AI 起來看，看完交這份清單。
    fn give(&self, specs: Vec<ChildSpec>) -> Applied {
        self.say();
        self.look(specs)
    }

    fn look(&self, specs: Vec<ChildSpec>) -> Applied {
        send(&self.h, self.lead, self.looked(specs), P).unwrap()
    }

    /// 現在有事：叫 AI 起來看（巡查先叫了就用那次），回看完要送的那件事。
    fn looked(&self, add: Vec<ChildSpec>) -> Event {
        let now = self.later();
        if self.row(self.lead).job.wake.run.is_none() {
            send(&self.h, self.lead, Event::Wake { why: Vec::new() }, P).unwrap();
        }
        let row = self.row(self.lead);
        let facts = Reader::open(&self.db).unwrap().wake_facts(now, &row);
        Event::WakeDone {
            run: row.job.wake.run.unwrap(),
            seen: facts.unwrap().seen,
            judged: "先後改好了。".to_string(),
            memo: "等資料那件".to_string(),
            cut: false,
            next_at: None,
            next_bad: None,
            add,
            may_add: true,
        }
    }

    fn sql(&self, sql: &str) -> Vec<i64> {
        let conn = Connection::open(&self.db).unwrap();
        let mut q = conn.prepare(sql).unwrap();
        let rows = q.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    }

    fn waits(&self, job: JobId) -> Vec<JobId> {
        self.sql(&format!(
            "SELECT waits_for FROM job_waits WHERE job_id = {job} ORDER BY 1"
        ))
    }

    /// 跑幾輪真的巡查。
    fn tick(&self) {
        let crash = Crash::armed(None);
        let store = DyingStore {
            inner: self.h.clone(),
            crash: crash.clone(),
        };
        let outside = DyingOutside {
            inner: AppendLog::new(log_path(&self.db)),
            crash,
        };
        let reader = Reader::open(&self.db).unwrap();
        let mut e = Engine::new(store, reader, NoHand, outside, tables_dir(&self.db));
        for _ in 0..4 {
            let r = e.tick(self.later()).unwrap();
            assert!(r.errors.is_empty(), "{:?}", r.errors);
        }
    }

    /// 巡查跑過之後，這件自己開始了沒。
    fn begun(&self, job: JobId) -> bool {
        self.tick();
        !matches!(
            self.row(job).job.status,
            Status::Pending
                | Status::WaitingYou {
                    why: Why::AfterCancelled { .. },
                    ..
                }
        )
    }

    fn finish(&self, job: JobId) {
        let run = self.row(job).job.status.run().unwrap();
        send(&self.h, job, Event::Approve { run }, P).unwrap();
        assert_eq!(self.row(job).job.status, Status::Done);
    }

    fn give_up(&self, job: JobId) {
        drop_job(&self.h, job, "不做了", P).unwrap();
    }

    fn told(&self, job: JobId) -> Vec<String> {
        let all = Reader::open(&self.db).unwrap().history(job).unwrap();
        all.iter()
            .map(|h| note(&h.note, &Steps::new(None)))
            .collect()
    }

    fn last(&self, job: JobId) -> String {
        self.told(job).pop().unwrap()
    }

    /// 改成了：沒有留下「沒有做」的原因，`job` 現在等的是 `waits`。
    #[track_caller]
    fn changed(&self, specs: Vec<ChildSpec>, job: JobId, waits: &[JobId]) {
        let got = self.give(specs);
        let lead = self.row(self.lead);
        assert_eq!(lead.job.wake.refused, None);
        assert_eq!(got.version, lead.version, "回的是改完之後的版本");
        assert_eq!(self.waits(job), waits);
    }

    /// 工作、在等誰、改先後與加工作的紀錄各有多少：不收的時候要一樣。
    fn made(&self) -> Vec<i64> {
        self.sql(
            "SELECT count(*) FROM jobs UNION ALL \
             SELECT coalesce(sum(job_id * 1000 + waits_for), 0) FROM job_waits UNION ALL \
             SELECT count(*) FROM history WHERE kind IN ('waits_changed', 'child_waits_changed', 'child_added')",
        )
    }

    /// 整批不做：什麼都沒改、沒加，判斷與備忘照收，歷史與狀態寫得出原因。
    #[track_caller]
    fn refuses(&self, specs: Vec<ChildSpec>, head: &str, why: &str) {
        let before = self.made();
        self.give(specs);
        assert_eq!(self.made(), before, "留下了東西：{why}");
        assert_eq!(self.row(self.lead).job.wake.refused.as_deref(), Some(why));
        let said = self.told(self.lead);
        let [.., looked, last] = &said[..] else {
            panic!("{said:?}");
        };
        let want = "AI 看完了：先後改好了。\n  留給下次：等資料那件";
        assert_eq!(looked, want);
        assert!(last.starts_with(&format!("{head}：{why}。")), "{last}");
    }

    /// 一筆不收。
    #[track_caller]
    fn refuses_one(&self, spec: ChildSpec, why: &str) {
        self.refuses(vec![spec], "AI 要改先後的 1 筆沒有做", why);
    }

    /// 使用者自己下 `job wait`。
    fn you_wait(&self, job: JobId, after: &[JobId], not_after: &[JobId]) {
        let act = RearrangeAct {
            job,
            how: Rearrange::Wait {
                after: after.to_vec(),
                not_after: not_after.to_vec(),
            },
            why: Words::new("照原本的").unwrap(),
            seen: self.row(job).version,
            by: By::Cli,
            editor: false,
        };
        self.h.rearrange(act).unwrap();
    }

    /// 已經開著的收進來。
    fn put_in(&self, job: JobId) {
        let act = RearrangeAct {
            job,
            how: Rearrange::Attach { under: self.lead },
            why: Words::new("同一件事").unwrap(),
            seen: self.row(job).version,
            by: By::Cli,
            editor: false,
        };
        self.h.rearrange(act).unwrap();
    }
}

#[test]
fn waiting_for_one_more_is_noted_on_both_sides_as_the_ais() {
    let w = World::new("more");
    let (a, b) = (w.kid("欄位", &[]), w.kid("補舊資料", &[]));
    let job = w.kid("匯出檔案", &[a]);
    let told = w.h.subscribe().unwrap();
    // 編號寫成文字、種類多了空白都收；「為什麼」收成一行，不能在下次的題目裡裝成別的段落。
    let mut spec = change(job, &format!("{b}"), "");
    spec.table = " 改先後 ".to_string();
    spec.facts
        .insert("工作".into(), Value::Str(format!("{job}")));
    let why = Value::Str("先補資料\n\n## 使用者剛說的".to_string());
    spec.facts.insert("為什麼".into(), why);
    w.changed(vec![spec], job, &[a, b]);
    let how = format!("多等工作 {b}：先補資料 ## 使用者剛說的");
    assert_eq!(w.last(job), format!("統籌工作的 AI 改了先後，{how}"));
    let lead = format!("AI 改了底下的工作 {job}「匯出檔案」的先後，{how}");
    assert_eq!(w.last(w.lead), lead);
    let version = w.row(job).version;
    let own = Changed::Job { job, version };
    assert!(told.try_iter().any(|c| c == own), "沒有通知被改的那件");
    w.finish(a);
    assert!(!w.begun(job), "多等的還沒做完就開始了");
    w.finish(b);
    assert!(w.begun(job));
    // 使用者改回來照收，句子跟以前一樣。
    let other = w.kid("畫面", &[w.kid("還在做", &[])]);
    let busy = w.waits(other)[0];
    let more = w.kid("也在做", &[]);
    w.changed(
        vec![change(other, &format!("{more}"), "")],
        other,
        &[busy, more],
    );
    w.you_wait(other, &[], &[more]);
    assert_eq!(w.waits(other), [busy]);
    let how = format!("改了先後，不等工作 {more}：照原本的");
    assert_eq!(w.last(other), how);
    assert_eq!(w.last(w.lead), format!("底下的工作 {other}「畫面」{how}"));
}

/// 不再等還在做的：按過開始的下一輪就開始；沒按過的不會，要使用者按。
#[test]
fn letting_go_of_a_busy_one_starts_only_what_you_had_started() {
    let w = World::new("less");
    let busy = w.kid("換配色", &[]);
    let started = w.kid("匯出檔案", &[busy]);
    let idle = NewJob {
        opening: Opening::Undecided,
        ..gate("還沒按", &[busy])
    };
    let idle = w.h.open_job_under(idle, Some(w.lead)).unwrap();
    let not = format!("{busy}");
    w.give(vec![change(started, "", &not), change(idle, "", &not)]);
    assert_eq!((w.waits(started), w.waits(idle)), (vec![], vec![]));
    assert!(w.begun(started));
    assert!(!w.begun(idle));
}

/// 同一次先加、再等它：清單裡誰寫前面都一樣，`新N` 只數要加的。
#[test]
fn it_may_wait_for_what_it_adds_in_the_same_list() {
    let w = World::new("new");
    let busy = w.kid("欄位", &[]);
    let job = w.kid("匯出檔案", &[busy]);
    w.give(vec![change(job, "新2", ""), add("甲"), add("乙")]);
    let new = w.sql("SELECT id FROM jobs WHERE title IN ('甲', '乙') ORDER BY id");
    assert_eq!(w.waits(job), [busy, new[1]]);
    w.finish(busy);
    assert!(!w.begun(job));
    w.finish(new[1]);
    assert!(w.begun(job));
}

/// 照寫的順序一筆一筆改：先寫「不等」就對調得了，反過來會互相等。等已經做完的也收。
#[test]
fn changes_are_made_in_the_order_written() {
    let w = World::new("order");
    let busy = w.kid("欄位", &[]);
    let first = w.kid("一", &[busy]);
    let second = w.kid("二", &[first]);
    let (one, two) = (first.to_string(), second.to_string());
    let let_go = change(second, &busy.to_string(), &one);
    let wait = change(first, &two, "");
    let circle = format!(
        "改先後第 1 筆（工作 {first}）：會互相等，永遠不會開始：工作 {first} 等待工作 {second} 完成 → 工作 {second} 等待工作 {first} 完成"
    );
    let both = vec![wait.clone(), let_go.clone()];
    w.refuses(both, "AI 要改先後的 2 筆都沒有做", &circle);
    w.changed(vec![let_go, wait], first, &[busy, second]);
    assert_eq!(w.waits(second), [busy]);
    let done = w.kid("早就好了", &[]);
    w.finish(done);
    w.changed(
        vec![change(second, &format!("{done}"), "")],
        second,
        &[busy, done],
    );
}

/// 累計加滿之後，只改先後照收。
#[test]
fn a_full_quota_of_additions_does_not_stop_changes() {
    let w = World::new("full");
    let busy = w.kid("欄位", &[]);
    let job = w.kid("匯出檔案", &[busy]);
    let more = w.kid("資料", &[]);
    for n in [3, 3, 3, 1] {
        // 使用者說話會重新算，所以靠底下的結束叫它。
        w.give_up(w.kid("叫它起來", &[]));
        w.look(vec![add("缺的"); n]);
    }
    let left = Reader::open(&w.db)
        .unwrap()
        .may_add(&w.row(w.lead))
        .unwrap();
    assert_eq!(left.left, 0);
    w.give_up(w.kid("叫它起來", &[]));
    w.look(vec![change(job, &format!("{more}"), "")]);
    assert_eq!(w.waits(job), [busy, more]);
}

/// 等過的被放棄之後，改完至少要還有一件沒做完的在等，不然等於替使用者決定照做。
/// `rearrange.rs` 只看 `Asker::Editor` 會紅；不查歷史、只看現在的，最後一段會紅。
#[test]
fn after_one_was_given_up_it_can_never_start_by_the_ai_alone() {
    let w = World::new("gone");
    let (gone, busy, done) = (w.kid("放棄的", &[]), w.kid("資料", &[]), w.kid("好了", &[]));
    let job = w.kid("匯出檔案", &[gone]);
    let two = w.kid("另外也在等", &[gone, busy]);
    w.finish(done);
    w.give_up(gone);
    w.tick();
    let (g, b) = (gone.to_string(), busy.to_string());
    let held = |job| {
        format!(
            "改先後第 1 筆（工作 {job}）：等過的工作被放棄了，至少要留一件還沒做完的；要讓它現在就開始，請使用者本人來下"
        )
    };
    w.refuses_one(change(job, "", &g), &held(job));
    w.refuses_one(change(job, &done.to_string(), &g), &held(job));
    let kept = format!(
        "改先後第 1 筆（工作 {job}）：要等的還有已經放棄的，一起拿掉才改得了：「不等」要加上 {gone}"
    );
    w.refuses_one(change(job, &b, ""), &kept);
    assert!(!w.begun(job));
    // 換一件就回去排隊；同時還等著別件的，只拿掉放棄的那件也行。
    w.changed(vec![change(job, &b, &g), change(two, "", &g)], job, &[busy]);
    assert_eq!(w.waits(two), [busy]);
    for id in [job, two] {
        assert_eq!(w.row(id).job.status, Status::Pending, "沒有回去排隊");
    }
    // 換過之後再拿掉，一樣不收。
    w.refuses_one(change(job, "", &b), &held(job));
    w.refuses_one(change(two, "", &b), &held(two));
    assert!(!w.begun(job) && !w.begun(two), "自己開始了");
    w.finish(busy);
    assert!(w.begun(job) && w.begun(two));
}

/// 等著外面的工作：還沒做完的拿不掉，已經放棄的換得掉；只拿掉一樣不收。
#[test]
fn what_waits_for_an_outside_job_keeps_it_until_it_is_given_up() {
    let w = World::new("outside");
    let out = w.h.open_job(gate("外面的", &[])).unwrap();
    let busy = w.kid("資料", &[]);
    let job = w.kid("匯出檔案", &[out, busy]);
    let o = out.to_string();
    let at = format!("改先後第 1 筆（工作 {job}）：");
    let why = format!("{at}不等工作 {out}，它不在底下，已經放棄的才拿得掉");
    w.refuses_one(change(job, "", &o), &why);
    let only = w.kid("只等外面", &[out]);
    w.give_up(out);
    w.tick();
    w.changed(vec![change(job, "", &o)], job, &[busy]);
    let why = format!(
        "改先後第 1 筆（工作 {only}）：等過的工作被放棄了，至少要留一件還沒做完的；要讓它現在就開始，請使用者本人來下"
    );
    w.refuses_one(change(only, "", &o), &why);
    w.changed(vec![change(only, &format!("{busy}"), &o)], only, &[busy]);
}

/// 後來才收進來的，改先後的規矩跟一開始就在底下的一樣：沒收進來不能改，收了就改得動；
/// 收進來之前等過的已經放棄，照樣不能由 AI 改成什麼都不等。
#[test]
fn one_put_under_it_later_follows_the_same_rules() {
    let w = World::new("put-in");
    let open = |title: &str, after: &[JobId]| w.h.open_job(gate(title, after)).unwrap();
    let (gone, out) = (open("放棄的", &[]), open("外面的", &[]));
    let (stuck, plain) = (open("等過放棄的", &[gone, out]), open("一般的", &[out]));
    w.give_up(gone);
    w.tick();
    let (g, o) = (gone.to_string(), out.to_string());
    let own = w.kid("資料", &[]);
    let at = |job: JobId, why: &str| format!("改先後第 1 筆（工作 {job}）：{why}");
    let not_yet = at(plain, "它不在底下");
    w.refuses_one(change(plain, &own.to_string(), ""), &not_yet);

    w.put_in(stuck);
    w.put_in(plain);
    w.changed(
        vec![change(plain, &own.to_string(), "")],
        plain,
        &[out, own],
    );
    let outside = at(
        plain,
        &format!("不等工作 {out}，它不在底下，已經放棄的才拿得掉"),
    );
    w.refuses_one(change(plain, "", &o), &outside);
    w.changed(vec![change(stuck, "", &g)], stuck, &[out]);

    // 被等的那件也收進來：一般的拿得掉，等過放棄的還是要留一件。
    w.put_in(out);
    w.changed(vec![change(plain, "", &o)], plain, &[own]);
    let held = "等過的工作被放棄了，至少要留一件還沒做完的；要讓它現在就開始，請使用者本人來下";
    w.refuses_one(change(stuck, "", &o), &at(stuck, held));
    assert!(!w.begun(stuck), "自己開始了");
}

/// 一列一條規矩：什麼都沒改，歷史寫得出是第幾筆、哪一件、為什麼。
#[test]
fn each_rule_turns_the_whole_list_down() {
    let w = World::new("rules");
    let (busy, more) = (w.kid("欄位", &[]), w.kid("資料", &[]));
    let job = w.kid("匯出檔案", &[busy]);
    let gone = w.kid("放棄的", &[]);
    w.give_up(gone);
    let out = w.h.open_job(gate("外面的", &[])).unwrap();
    let out_waits = w.h.open_job(gate("外面在等的", &[busy])).unwrap();
    let m = more.to_string();
    let good = || change(job, &m, "");
    let with = |name: &str, v: Value| {
        let mut s = good();
        s.facts.insert(name.to_string(), v);
        s
    };
    let without = |name: &str| {
        let mut s = good();
        s.facts.remove(name);
        s
    };
    let text = |s: &str| Value::Str(s.to_string());
    let long = "字".repeat(REASON_MAX + 1);
    let none = "「等」與「不等」至少要寫一個";
    for (spec, why) in [
        (without("為什麼"), "沒寫「為什麼」".to_string()),
        (with("為什麼", text("。")), "沒寫「為什麼」".to_string()),
        (
            with("為什麼", text(&long)),
            format!("「為什麼」超過 {REASON_MAX} 字"),
        ),
        (
            with("risk", text("low")),
            "寫了不收的欄位「risk」，只收 工作、等、不等、為什麼".to_string(),
        ),
        (without("等"), none.to_string()),
        (with("等", text(" 、")), none.to_string()),
        (
            with("等", Value::Bool(true)),
            "「等」要寫工作編號".to_string(),
        ),
        (
            with("等", text("資料那件")),
            "「等」看不懂「資料那件」，要寫底下的工作編號或 新1".to_string(),
        ),
        (
            with("等", Value::Int(out)),
            format!("要等工作 {out}，它不在底下"),
        ),
        (
            with("等", Value::Int(gone)),
            format!("要等工作 {gone}，它已經放棄了"),
        ),
        (
            with("等", text("新1")),
            "要等「新1」，這次只加 0 件".to_string(),
        ),
        (
            with("等", text("新0")),
            "要等「新0」，這次只加 0 件".to_string(),
        ),
        (
            with("不等", text("新1")),
            "「不等」只能寫編號，不能寫「新1」".to_string(),
        ),
        (
            with("不等", text("配色")),
            "「不等」看不懂「配色」，要寫底下的工作編號".to_string(),
        ),
        (
            with("不等", Value::Int(more)),
            format!("工作 {more} 又要等又要不等，只能選一個"),
        ),
        (
            with("等", Value::Int(busy)),
            format!("它本來就在等工作 {busy}"),
        ),
    ] {
        w.refuses_one(spec, &format!("改先後第 1 筆（工作 {job}）：{why}"));
    }
    // 要改的那件：讀不出是哪件的不寫編號。
    for (which, why) in [
        (
            Value::Int(out_waits),
            format!("（工作 {out_waits}）：它不在底下"),
        ),
        (
            Value::Int(w.lead),
            format!("（工作 {}）：它不在底下", w.lead),
        ),
        (Value::Int(99), "（工作 99）：它不在底下".to_string()),
        (
            Value::Int(busy),
            format!("（工作 {busy}）：它已經開始做了，還沒開始的才改得了"),
        ),
        (text(" "), "：沒寫「工作」".to_string()),
        (text("新1"), "：「工作」只能寫一個工作編號".to_string()),
        (text("2、3"), "：「工作」只能寫一個工作編號".to_string()),
        (
            text("匯出"),
            "：「工作」看不懂「匯出」，要寫底下的工作編號".to_string(),
        ),
    ] {
        w.refuses_one(with("工作", which), &format!("改先後第 1 筆{why}"));
    }
    w.refuses_one(without("工作"), "改先後第 1 筆：沒寫「工作」");
    let twice = format!("改先後第 2 筆（工作 {job}）：同一件只能寫一筆，第 1 筆寫過了");
    let two = vec![good(), change(job, "", &busy.to_string())];
    w.refuses(two, "AI 要改先後的 2 筆都沒有做", &twice);
}

/// 剛好 10 筆收、第 11 筆整批不收。
#[test]
fn ten_at_once_and_no_more() {
    let w = World::new("ten");
    let (busy, more) = (w.kid("欄位", &[]), w.kid("資料", &[]));
    let kids: Vec<JobId> = (0..=CHANGE_EACH).map(|_| w.kid("匯出", &[busy])).collect();
    let all = |kids: &[JobId]| -> Vec<ChildSpec> {
        let one = |k: &JobId| change(*k, &format!("{more}"), "");
        kids.iter().map(one).collect()
    };
    let n = CHANGE_EACH + 1;
    let why = format!("一次最多改 {CHANGE_EACH} 筆先後，這次 {n} 筆");
    let head = format!("AI 要改先後的 {n} 筆都沒有做");
    w.refuses(all(&kids), &head, &why);
    w.changed(all(&kids[1..]), kids[CHANGE_EACH], &[busy, more]);
}

/// 加的合、改的不合，或第 1 筆改成了、第 2 筆不合：前面做的都退掉。`change_all` 移到存檔點放掉之後會紅。
#[test]
fn nothing_of_a_bad_list_stays() {
    let w = World::new("undo");
    let busy = w.kid("欄位", &[]);
    let job = w.kid("匯出檔案", &[busy]);
    let list = vec![
        add("甲"),
        change(job, "新1", ""),
        add("乙"),
        change(busy, "新3", ""),
    ];
    let why = format!("改先後第 2 筆（工作 {busy}）：要等「新3」，這次只加 2 件");
    w.refuses(list, "AI 要加的 2 件、要改先後的 2 筆都沒有做", &why);
    // 反過來：改的合、加的不合。
    let bad = ChildSpec {
        title: String::new(),
        ..add("")
    };
    let list = vec![change(job, "新1", ""), bad];
    let why = "第 1 件沒有標題";
    w.refuses(list, "AI 要加的 1 件、要改先後的 1 筆都沒有做", why);
}

/// 收到一半資料檔出錯（跟程式被砍一樣）：整筆退掉；再收同一份，剛好改一次。
#[test]
fn cut_off_halfway_leaves_nothing_and_the_same_result_works_again() {
    let w = World::new("halfway");
    let (busy, more) = (w.kid("欄位", &[]), w.kid("資料", &[]));
    let job = w.kid("匯出檔案", &[busy]);
    let run = |s: &str| {
        let conn = Connection::open(&w.db).unwrap();
        conn.execute_batch(s).unwrap();
    };
    w.say();
    let ev = w.looked(vec![change(job, &format!("{more}"), "")]);
    run(
        "CREATE TRIGGER boom BEFORE INSERT ON history WHEN NEW.kind = 'child_waits_changed' \
         BEGIN SELECT RAISE(ABORT, 'boom'); END",
    );
    let before = store_common::dump(&w.db);
    let r = send(&w.h, w.lead, ev.clone(), P);
    assert!(
        matches!(&r, Err(StoreError::Db(e)) if e.contains("boom")),
        "{r:?}"
    );
    assert_eq!(store_common::dump(&w.db), before, "留下了一半");
    run("DROP TRIGGER boom");
    send(&w.h, w.lead, ev.clone(), P).unwrap();
    assert!(send(&w.h, w.lead, ev, P).is_err(), "同一份收了兩次");
    assert_eq!(w.waits(job), [busy, more]);
    let all = Reader::open(&w.db).unwrap().history(job).unwrap();
    let ours = |n: &Note| matches!(n, Note::WaitsChanged { by_ai: true, .. });
    assert_eq!(all.iter().filter(|h| ours(&h.note)).count(), 1);
}

const PROMPT: &str = include_str!("../../../tables/prompts/lead-wake.md");

/// 題目檔「改底下的工作要等誰」那一節。
fn taught() -> &'static str {
    let (_, rest) = PROMPT.split_once("\n## 改底下的工作要等誰\n").unwrap();
    rest.split("\n## ").next().unwrap()
}

/// 題目裡的例子只把編號換成真的，配一件要加的一起交，就改得成。
#[test]
fn the_example_in_the_prompt_really_changes() {
    let w = World::new("example");
    let (old, more) = (w.kid("欄位", &[]), w.kid("新欄位", &[]));
    let job = w.kid("匯出檔案", &[old]);
    let text = taught();
    let from = text.find(r#"{"table":"改先後""#).unwrap();
    let to = from + text[from..].find("}}").unwrap() + 2;
    let mut spec: ChildSpec = serde_json::from_str(&text[from..to]).unwrap();
    let fields: Vec<&str> = spec.facts.keys().map(String::as_str).collect();
    assert!(CHANGE_FIELDS.iter().all(|f| fields.contains(f)));
    assert_eq!(spec.facts["工作"], Value::Int(23));
    spec.facts.insert("工作".into(), Value::Int(job));
    for (field, was, id) in [("等", "22", more), ("不等", "21", old)] {
        let Some(Value::Str(v)) = spec.facts.get_mut(field) else {
            panic!("例子沒寫「{field}」");
        };
        assert!(v.contains(was), "{v}");
        *v = v.replace(was, &id.to_string());
    }
    w.changed(vec![spec, add("補舊資料")], job, &[more, job + 1]);
}

/// 題目與 README 寫的上限、分鐘、字數、欄名跟程式用的是同一組。
#[test]
fn the_numbers_taught_match_the_code() {
    let text = taught();
    let [job, waits, not, reason] = CHANGE_FIELDS;
    for want in [
        format!("`table` 固定寫 `{CHANGE_KIND}`"),
        format!("只收這四欄：`{job}`、`{reason}` 必填，`{waits}`、`{not}` 至少寫一個。"),
        format!("`{reason}` 最多 {REASON_MAX} 字。"),
        format!("- 一次最多 {CHANGE_EACH} 筆，"),
        format!("{ADD_AGAIN_MIN} 分鐘後再叫你一次。"),
    ] {
        assert!(text.contains(&want), "題目檔沒有「{want}」");
    }
    let readme = include_str!("../../../README.md");
    let want = format!("一次最多改 {CHANGE_EACH} 件工作的先後");
    assert!(readme.contains(&want), "README 沒有「{want}」");
}

/// 底下全部結束時，題目請 AI 對著目標寫：做到哪些、還沒做到的、建議結束還是再加。
#[test]
fn the_prompt_asks_for_a_summary_when_all_is_done() {
    let line = (PROMPT.lines()).find(|l| l.starts_with("因為底下的工作全部結束了而叫你時"));
    let line = line.expect("沒有「全部結束」那段");
    for want in ["目標", "做到哪些", "看不出來", "建議結束", "再加什麼"] {
        assert!(line.contains(want), "沒寫「{want}」：{line}");
    }
}
