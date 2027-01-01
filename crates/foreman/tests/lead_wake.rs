//! 統籌工作底下有事時叫 AI 起來看：叫的時機、一次一個、看成才記、沒看成再試。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒、跑巡查；AI 不真的起（`NoHand`），結果由測試照 `Event` 直接送。
//! 砍掉重開那幾支的工人是 `Looker`：起過、交回過都記在它自己的檔，跟真的工人一樣重開後照檔接。
//! 題目印了什麼、派工單、時限、擋下的紀錄在 `lead_wake_flow.rs`；規則逐條在 `foreman-core` 的 `decide_scenarios.rs`（`wake_`）。
//! 保護不到：真的 Claude Code 答得對不對。
//! 統籌底下一律先開過工作：不然 `store/apply.rs` 的 `walk` 那道「開過子工作就不收沒做完」擋錯了也看不出來。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{Crash, DyingOutside, DyingStore, Point, Switch, at, log_path, tables_dir};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Dispatch, Engine, Hand, NoHand, Store};
use foreman::store::read::Reader;
use foreman::store::said::{Gave, Said, SaidOption, SaidQuestion};
use foreman::store::talks::TalkWrite;
use foreman::store::writer::Writer;
use foreman::store::{
    Act, Actor, By, CHANGE_KIND, JobId, MarkAct, Millis, Move, NewJob, Opening, Publish, Rearrange,
    RearrangeAct, Shelf, StoreError, Words,
};
use foreman::worker::lead::brief;
use foreman_core::decide::{
    ChildSpec, Event, Job, MAX_LOST, Note, Refusal, STUCK_HOURS, Status, WakeSeen, WakeWhy,
};
use foreman_core::snapshot::freeze;
use foreman_core::table::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use store_common::{bring_in_and_start, drop_job, move_to, readable, send, temp_dir};

const P: Actor = Actor::Program;
const LEAD: &str = r#"title = "統籌"
name = "lead-demo"
format = 15

[[step]]
id = "run"
kind = "children"
open = true
prompt = "p/wake.md"
"#;
const GATE: &str = "title = \"等\"\nname = \"gate1\"\nformat = 1\n\n[[step]]\nid = \"look\"\nkind = \"gate\"\ntitle = \"看\"\n";

struct World {
    db: PathBuf,
    writer: Writer,
    /// 巡查與寫入看同一個鐘，跟正式的一樣。
    clock: Arc<AtomicI64>,
    now: Millis,
}

impl World {
    /// 一件統籌、底下開了 `n` 件，都還沒結束；底下的沒按過開始，放著再久也不算停太久。
    fn new(name: &str, lead: &str, n: usize) -> (World, JobId, Vec<JobId>) {
        let db = temp_dir(name).join("foreman.db");
        std::fs::create_dir_all(tables_dir(&db)).unwrap();
        let clock = Arc::new(AtomicI64::new(at(0)));
        let see = clock.clone();
        let writer = Writer::open(&db, Box::new(move || see.load(SeqCst))).unwrap();
        let w = World {
            db,
            writer,
            clock,
            now: at(0),
        };
        let h = w.writer.handle();
        let id = h.open_job(new(lead)).unwrap();
        let kids = (0..n).map(|_| h.open_job_under(idle(GATE), Some(id)).unwrap());
        let kids = kids.collect();
        (w, id, kids)
    }

    /// 過 `minutes` 分鐘後巡三輪。
    fn tick(&mut self, minutes: i64) {
        self.now += minutes * 60_000;
        let crash = Crash::armed(None);
        let mut e = Engine::new(
            DyingStore {
                inner: self.writer.handle(),
                crash: crash.clone(),
            },
            Reader::open(&self.db).unwrap(),
            NoHand,
            DyingOutside {
                inner: AppendLog::new(log_path(&self.db)),
                crash,
            },
            tables_dir(&self.db),
        );
        for _ in 0..3 {
            self.now += 1;
            self.clock.store(self.now, SeqCst);
            let r = e.tick(self.now).unwrap();
            assert!(r.errors.is_empty(), "{:?}", r.errors);
        }
    }

    fn job(&self, lead: JobId) -> Job {
        let read = Reader::open(&self.db).unwrap().job(lead).unwrap();
        readable(read.unwrap()).row.job
    }

    fn running(&self, lead: JobId) -> Option<u64> {
        self.job(lead).wake.run
    }

    /// 每次叫起來的原因，照先後。
    fn woken(&self, lead: JobId) -> Vec<Vec<WakeWhy>> {
        let all = Reader::open(&self.db).unwrap().history(lead).unwrap();
        all.into_iter()
            .filter_map(|h| match h.note {
                Note::WakeStarted { why, .. } => Some(why),
                _ => None,
            })
            .collect()
    }

    fn end(&self, kid: JobId) {
        drop_job(&self.writer.handle(), kid, "測試", P).unwrap();
    }

    /// 你對它說一句，回那句的編號。
    fn say(&self, lead: JobId, text: &str) -> i64 {
        let now = self.clock.load(SeqCst);
        let text = text.to_string();
        let act = MarkAct::Say {
            job: lead,
            text,
            now,
        };
        self.writer.handle().mark(act).unwrap();
        self.sql("SELECT max(id) FROM chat")
    }

    /// 你說過的都改成不用了。
    fn done_all_said_off(&self, lead: JobId) {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql = "UPDATE chat SET settled_at = 1 WHERE job_id = ?1 AND who = 'you'";
        assert!(conn.execute(sql, [lead]).unwrap() > 0);
    }

    fn sql(&self, sql: &str) -> i64 {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn done(&self, lead: JobId, ended: &[JobId], all_done: bool) {
        self.done_said(lead, ended, 0, all_done);
    }

    fn done_said(&self, lead: JobId, ended: &[JobId], said: i64, all_done: bool) {
        self.done_seen(
            lead,
            WakeSeen {
                ended: ended.iter().copied().collect(),
                said,
                all_done,
                ..WakeSeen::default()
            },
        );
    }

    /// 現在組題目的話，印的原因與看成時要記的。
    fn facts(&self, lead: JobId) -> (Vec<WakeWhy>, WakeSeen) {
        let reader = Reader::open(&self.db).unwrap();
        let row = readable(reader.job(lead).unwrap().unwrap()).row;
        let f = reader.wake_facts(self.now, &row).unwrap();
        (f.why, f.seen)
    }

    /// 照正式的題目看完。
    fn looked(&self, lead: JobId) {
        self.done_seen(lead, self.facts(lead).1);
    }

    fn done_seen(&self, lead: JobId, seen: WakeSeen) {
        self.done_next(lead, seen, None);
    }

    /// 看完，排了 `next_at` 再看。
    fn done_next(&self, lead: JobId, seen: WakeSeen, next_at: Option<Millis>) {
        let ev = Event::WakeDone {
            run: self.running(lead).unwrap(),
            seen,
            judged: "照排的走".to_string(),
            memo: String::new(),
            cut: false,
            next_at,
            next_bad: None,
            add: Vec::new(),
            may_add: false,
        };
        send(&self.writer.handle(), lead, ev, P).unwrap();
    }

    fn broken(&self, lead: JobId) {
        let run = self.running(lead).unwrap();
        let reason = "做超過時限 30 分鐘".to_string();
        send(
            &self.writer.handle(),
            lead,
            Event::Broken { run, reason },
            P,
        )
        .unwrap();
    }

    /// 每次執行的結果，照編號；還開著是空的。
    fn results(&self, lead: JobId) -> Vec<Option<String>> {
        let runs = Reader::open(&self.db).unwrap().runs(lead).unwrap();
        runs.into_iter().map(|r| r.result).collect()
    }
}

fn new(table: &str) -> NewJob {
    NewJob {
        stream: None,
        project: "foreman".to_string(),
        title: "一件".to_string(),
        snapshot: freeze(table, &|_: &str| Ok("看一下".to_string()))
            .unwrap()
            .0,
        given: BTreeMap::new(),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        opening: Opening::StartNow,
        by: By::Program,
        brief: Default::default(),
    }
}

fn idle(table: &str) -> NewJob {
    NewJob {
        opening: Opening::Undecided,
        ..new(table)
    }
}

fn ended(job: JobId) -> WakeWhy {
    WakeWhy::Ended { job }
}

#[test]
fn one_ending_and_then_all_wake_it_once_each() {
    let (mut w, lead, kids) = World::new("wake-each", LEAD, 2);
    w.tick(0);
    assert!(w.woken(lead).is_empty(), "沒有事卻叫了");
    w.end(kids[0]);
    w.tick(0);
    assert_eq!(w.woken(lead), [vec![ended(kids[0])]]);
    // 看的時候又結束一件：不起第二個，看完後剛好再叫一次。
    w.end(kids[1]);
    w.tick(0);
    assert_eq!(w.woken(lead).len(), 1);
    w.done(lead, &kids[..1], false);
    w.tick(0);
    let last = vec![ended(kids[1]), WakeWhy::AllDone];
    assert_eq!(w.woken(lead)[1..], [last]);
    w.done(lead, &kids, true);
    w.tick(600);
    assert_eq!(w.woken(lead).len(), 2, "看過的又叫了");
    let passed = Some("passed".to_string());
    assert_eq!(w.results(lead), [None, passed.clone(), passed]);
}

#[test]
fn a_failed_look_leaves_the_lead_alone_and_tries_again_later() {
    let (mut w, lead, kids) = World::new("wake-again", LEAD, 2);
    w.end(kids[0]);
    w.tick(0);
    let was = w.job(lead).status;
    w.broken(lead);
    let row = w.job(lead);
    assert_eq!((row.status, row.wake.run), (was, None));
    assert_eq!(w.results(lead), [None, Some("broken".to_string())]);
    w.tick(5);
    assert_eq!(w.woken(lead).len(), 1, "還沒到就再試");
    // 等再試時又結束一件：馬上叫，次數從頭數。
    w.end(kids[1]);
    w.tick(0);
    assert_eq!(w.woken(lead).len(), 2);
    for n in 3..=6 {
        w.broken(lead);
        w.tick(24 * 60);
        assert_eq!(w.woken(lead).len(), n, "隔夠久該再試");
    }
    w.broken(lead);
    w.tick(24 * 60);
    assert_eq!(w.woken(lead).len(), 6, "連續 5 次沒看成還在叫");
}

#[test]
fn stopping_the_lead_closes_both_runs() {
    let (mut w, lead, kids) = World::new("wake-stop", LEAD, 2);
    w.end(kids[0]);
    w.tick(0);
    let run = w.running(lead).unwrap();
    drop_job(&w.writer.handle(), lead, "不做了", P).unwrap();
    let cancelled = Some("cancelled".to_string());
    assert_eq!(w.results(lead), [cancelled.clone(), cancelled]);
    let late = Event::Lost { run };
    assert!(
        send(&w.writer.handle(), lead, late, P).is_err(),
        "晚到的結果不收"
    );
    assert_eq!(w.job(lead).status, Status::Cancelled);
}

#[test]
fn a_table_without_a_prompt_never_wakes() {
    let old = LEAD
        .replace("format = 15", "format = 12")
        .replace("prompt = \"p/wake.md\"\n", "");
    let (mut w, lead, kids) = World::new("wake-old", &old, 1);
    w.end(kids[0]);
    w.tick(0);
    assert!(w.woken(lead).is_empty());
}

#[test]
fn a_word_from_you_wakes_it_even_while_it_waits_to_try_again() {
    let (mut w, lead, kids) = World::new("wake-said", LEAD, 1);
    let first = w.say(lead, "先做匯出");
    w.tick(0);
    assert_eq!(w.woken(lead), [vec![WakeWhy::Said { upto: first }]]);
    // 看的途中又說一句：留給下一次。
    let second = w.say(lead, "日期用台北時間");
    w.tick(0);
    assert_eq!(w.woken(lead).len(), 1);
    w.done_said(lead, &[], first, false);
    w.tick(0);
    assert_eq!(w.woken(lead)[1..], [vec![WakeWhy::Said { upto: second }]]);
    for _ in 0..5 {
        w.broken(lead);
        w.tick(24 * 60);
    }
    let tried = w.woken(lead).len();
    assert_eq!((w.running(lead), tried), (None, 6), "連續 5 次之後先不試");
    // 有新的一句：馬上叫，之後又試得了 5 次。
    let third = w.say(lead, "再看一次");
    w.tick(0);
    assert_eq!(
        w.woken(lead)[tried..],
        [vec![WakeWhy::Said { upto: third }]]
    );
    w.broken(lead);
    assert_eq!(w.job(lead).wake.fails, 1);
    // 說不用了的不算有事。
    w.done_all_said_off(lead);
    w.tick(24 * 60);
    assert_eq!(w.woken(lead).len(), tried + 1);
    assert!(kids.iter().all(|k| w.job(*k).status != Status::Cancelled));
}

/// 為什麼叫由寫入那邊自己算；人送的一律不收，不然沒有事也叫得起來、沒看過也記得成看過。
#[test]
fn only_the_program_may_wake_it_or_say_it_looked() {
    let (mut w, lead, kids) = World::new("wake-who", LEAD, 1);
    let h = w.writer.handle();
    let wake = || Event::Wake {
        why: vec![ended(kids[0])],
    };
    let not_now = |r: Result<_, StoreError>| {
        assert!(
            matches!(r, Err(StoreError::Refused(Refusal::NotNow))),
            "{r:?}"
        );
    };
    not_now(send(&h, lead, wake(), P));
    w.end(kids[0]);
    let seen = |w: &World| {
        let read = Reader::open(&w.db).unwrap().job(lead).unwrap();
        readable(read.unwrap()).row.version
    };
    not_now(send(&h, lead, wake(), Actor::Cli { seen: seen(&w) }));
    w.tick(0);
    let run = w.running(lead).unwrap();
    let looked = Event::WakeDone {
        run,
        seen: WakeSeen::default(),
        judged: "x".to_string(),
        memo: String::new(),
        cut: false,
        next_at: None,
        next_bad: None,
        add: Vec::new(),
        may_add: false,
    };
    not_now(send(&h, lead, looked, Actor::Cli { seen: seen(&w) }));
    assert_eq!(w.running(lead), Some(run));
}

/// 撞額度、工人不見：同一次叫醒換編號，歷史寫的是接著看；連續不見太多次才算沒看成。
#[test]
fn quota_and_a_lost_worker_carry_on_with_the_same_look() {
    let (mut w, lead, kids) = World::new("wake-carry", LEAD, 2);
    w.end(kids[0]);
    w.tick(0);
    let h = w.writer.handle();
    let run = w.running(lead).unwrap();
    send(&h, lead, Event::QuotaHit { run }, P).unwrap();
    for _ in 0..=MAX_LOST {
        let run = w.running(lead).unwrap();
        send(&h, lead, Event::Lost { run }, P).unwrap();
    }
    assert_eq!(w.woken(lead).len(), 1, "接著看，不是又叫一次");
    let some = |s: &str| Some(s.to_string());
    let mut want = vec![None, some("limited")];
    want.extend((0..=MAX_LOST).map(|_| some("lost")));
    assert_eq!(w.results(lead), want);
    let entries = "SELECT count(DISTINCT entry) FROM runs WHERE entry > 1";
    assert_eq!(w.sql(entries), 1, "同一次叫醒的進格次數不變");
    let job = w.job(lead);
    assert_eq!((job.wake.run, job.wake.fails), (None, 1));
    w.tick(5);
    assert_eq!(w.woken(lead).len(), 1);
    w.tick(5);
    assert_eq!(w.woken(lead).len(), 2, "隔 10 分鐘再試");
}

#[test]
fn moving_it_out_of_this_week_stops_only_the_look() {
    let (mut w, lead, kids) = World::new("wake-shelf", LEAD, 2);
    w.end(kids[0]);
    w.tick(0);
    let status = w.job(lead).status;
    let h = w.writer.handle();
    move_to(&h, lead, Move::To(Shelf::Later), P).unwrap();
    let halted = Some("halted".to_string());
    assert_eq!(w.results(lead), [None, halted]);
    assert_eq!((w.job(lead).status, w.running(lead)), (status, None));
    // 不在本週時又結束一件：不叫；移回來按開始才叫，兩件都在。
    w.end(kids[1]);
    w.tick(60);
    assert_eq!(w.woken(lead).len(), 1);
    bring_in_and_start(&h, lead);
    w.tick(0);
    let all = vec![ended(kids[0]), ended(kids[1]), WakeWhy::AllDone];
    assert_eq!(w.woken(lead)[1..], [all]);
}

#[test]
fn approving_the_lead_closes_both_runs() {
    let (mut w, lead, kids) = World::new("wake-approve", LEAD, 1);
    w.end(kids[0]);
    w.tick(0);
    let Status::WaitingChildren { run, .. } = w.job(lead).status else {
        panic!("{:?}", w.job(lead).status);
    };
    let read = Reader::open(&w.db).unwrap().job(lead).unwrap().unwrap();
    let seen = readable(read).row.version;
    let h = w.writer.handle();
    send(&h, lead, Event::Approve { run }, Actor::Cli { seen }).unwrap();
    let some = |s: &str| Some(s.to_string());
    assert_eq!(w.results(lead), [some("children_done"), some("cancelled")]);
    assert_eq!(w.job(lead).status, Status::Done);
}

/// 最後一件沒結束的被拿出去：剩下的都結束了，叫一次；再加一件、那件也結束，又算一次全部結束。
#[test]
fn taking_the_last_open_one_out_counts_as_all_done() {
    let (mut w, lead, kids) = World::new("wake-out", LEAD, 2);
    w.end(kids[0]);
    w.tick(0);
    w.done(lead, &kids[..1], false);
    let h = w.writer.handle();
    let act = RearrangeAct {
        job: kids[1],
        how: Rearrange::Detach,
        why: Words::new("無關").unwrap(),
        seen: w.sql(&format!("SELECT version FROM jobs WHERE id = {}", kids[1])),
        by: By::Cli,
        editor: false,
    };
    h.rearrange(act).unwrap();
    w.tick(0);
    assert_eq!(w.woken(lead)[1..], [vec![WakeWhy::AllDone]]);
    w.done(lead, &kids[..1], true);
    let more = h.open_job_under(idle(GATE), Some(lead)).unwrap();
    w.tick(600);
    assert_eq!(w.woken(lead).len(), 2, "加一件不叫");
    w.end(more);
    w.tick(0);
    let again = vec![ended(more), WakeWhy::AllDone];
    assert_eq!(w.woken(lead)[2..], [again]);
}

/// 先開好、後來才收進來的：收進來那一刻不叫，它結束了才叫。
#[test]
fn one_put_under_it_later_wakes_it_when_it_ends() {
    let (mut w, lead, _) = World::new("wake-in", LEAD, 0);
    let h = w.writer.handle();
    let job = h.open_job(idle(GATE)).unwrap();
    let act = RearrangeAct {
        job,
        how: Rearrange::Attach { under: lead },
        why: Words::new("同一件事").unwrap(),
        seen: 1,
        by: By::Cli,
        editor: false,
    };
    h.rearrange(act).unwrap();
    w.tick(60);
    assert!(w.woken(lead).is_empty(), "收進來不叫");
    w.end(job);
    w.tick(0);
    assert_eq!(w.woken(lead), [vec![ended(job), WakeWhy::AllDone]]);
}

/// 剩下的那件讀不出來：不知道它結束了沒，不算全部做完。
#[test]
fn one_that_cannot_be_read_is_not_counted_as_done() {
    let (mut w, lead, kids) = World::new("wake-bad", LEAD, 2);
    let conn = rusqlite::Connection::open(&w.db).unwrap();
    let sql =
        "UPDATE jobs SET version = version + 1, state = json_set(state, '$.x', 1) WHERE id = ?1";
    conn.execute(sql, [kids[1]]).unwrap();
    w.end(kids[0]);
    w.tick(0);
    assert_eq!(w.woken(lead), [vec![ended(kids[0])]]);
}

/// 底下一件都沒有：不算全部做完，不叫。
#[test]
fn an_empty_lead_is_left_alone() {
    let (mut w, lead, _) = World::new("wake-empty", LEAD, 0);
    w.tick(600);
    assert!(w.woken(lead).is_empty());
}

/// 停下兩次的：核准第一格之後停在第二格。
const TWICE: &str = "title = \"等兩次\"\nname = \"gate2\"\nformat = 1\n\n[[step]]\nid = \"a\"\nkind = \"gate\"\ntitle = \"看\"\n\n[[step]]\nid = \"b\"\nkind = \"gate\"\ntitle = \"再看\"\n";
const MAKE: &str = "title = \"做\"\nname = \"one\"\nformat = 1\n\n[[step]]\nid = \"make\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n";
/// 停太久差一分鐘。
const ALMOST: i64 = STUCK_HOURS * 60 - 1;

fn stuck(job: JobId, run: u64) -> WakeWhy {
    WakeWhy::Stuck { job, run }
}

impl World {
    /// 底下再加一件、按開始；`GATE`、`TWICE` 這一刻就停下等你。
    fn add(&self, lead: JobId, table: &str) -> JobId {
        let h = self.writer.handle();
        h.open_job_under(new(table), Some(lead)).unwrap()
    }

    fn shelve(&self, job: JobId) {
        move_to(&self.writer.handle(), job, Move::To(Shelf::Later), P).unwrap();
    }

    fn start(&self, job: JobId) {
        bring_in_and_start(&self.writer.handle(), job);
    }

    /// 你按了核准。
    fn approve(&self, job: JobId) {
        let read = Reader::open(&self.db).unwrap().job(job).unwrap().unwrap();
        let row = readable(read).row;
        let run = row.job.status.run().unwrap();
        let seen = row.version;
        let ev = Event::Approve { run };
        send(&self.writer.handle(), job, ev, Actor::Cli { seen }).unwrap();
    }

    /// AI 停下來問一題，回那次執行的編號。
    fn ask(&self, kid: JobId) -> u64 {
        let option = |key: &str| SaidOption {
            key: key.to_string(),
            text: key.to_string(),
            outcome: "看得到".to_string(),
            recommended: key == "a",
            goes: None,
        };
        let gave = Gave {
            questions: vec![SaidQuestion {
                text: "用哪一種".to_string(),
                context: None,
                options: vec![option("a"), option("b")],
                default: "a".to_string(),
                due_hours: 4,
                undoable: false,
                needs_you: None,
                why: None,
                redo: None,
            }],
            lines: vec![("asks".to_string(), serde_json::json!("用哪一種"))],
            ..Gave::default()
        };
        let run = self.job(kid).status.run().unwrap();
        let act = Act {
            said: Some(Said::Gave(gave)),
            ..Act::new(kid, Event::Asked { run, count: 1 }, P)
        };
        self.writer.handle().apply(act).unwrap();
        run
    }

    /// 直接改底下那件存的狀態。
    fn patch(&self, job: JobId, path: &str, json: &str) {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql = "UPDATE jobs SET version = version + 1, state = json_set(state, ?2, json(?3)) WHERE id = ?1";
        assert_eq!(conn.execute(sql, (job, path, json)).unwrap(), 1);
    }
}

#[test]
fn stuck_for_four_hours_wakes_it_once() {
    let (mut w, lead, _) = World::new("stuck-once", LEAD, 0);
    let kid = w.add(lead, GATE);
    // 剛好滿的那一毫秒才算。
    let full = at(0) + STUCK_HOURS * 3_600_000;
    let reader = Reader::open(&w.db).unwrap();
    let due = |now| reader.wake_due(now, lead, &w.job(lead)).unwrap();
    assert!(due(full - 1).is_empty());
    assert_eq!(due(full), [stuck(kid, 1)]);
    w.tick(ALMOST);
    assert!(w.woken(lead).is_empty(), "差一分鐘就叫了");
    w.tick(1);
    assert_eq!(w.woken(lead), [vec![stuck(kid, 1)]]);
    w.looked(lead);
    for _ in 0..3 {
        w.tick(24 * 60);
    }
    assert_eq!(w.woken(lead).len(), 1, "同一次停又叫了");
}

/// AI 問了題還沒答的，從問的那一刻算；做很久但沒問的不算。
#[test]
fn stuck_on_a_question_counts_from_when_it_was_asked() {
    let (mut w, lead, _) = World::new("stuck-ask", LEAD, 0);
    let (kid, busy) = (w.add(lead, MAKE), w.add(lead, MAKE));
    w.tick(120);
    let run = w.ask(kid);
    w.tick(ALMOST);
    assert!(w.woken(lead).is_empty(), "從開始做那刻算了");
    w.tick(1);
    assert_eq!(w.woken(lead), [vec![stuck(kid, run)]]);
    w.looked(lead);
    w.tick(24 * 60);
    assert_eq!(w.woken(lead).len(), 1);
    assert!(matches!(w.job(busy).status, Status::Running { .. }));
}

/// 問了題沒答就移出本週，再開始是重新做：舊的那題不算，又問了才從頭算。
#[test]
fn stuck_on_a_question_of_an_earlier_run_does_not_count() {
    let (mut w, lead, _) = World::new("stuck-old-ask", LEAD, 0);
    let kid = w.add(lead, MAKE);
    w.tick(0);
    let old = w.ask(kid);
    w.shelve(kid);
    w.start(kid);
    w.tick(24 * 60);
    assert!(w.woken(lead).is_empty(), "拿舊的那題去叫了");
    let run = w.ask(kid);
    assert_ne!(run, old);
    w.tick(ALMOST + 1);
    assert_eq!(w.woken(lead), [vec![stuck(kid, run)]]);
}

#[test]
fn stuck_again_after_you_pressed_is_a_new_stop() {
    let (mut w, lead, _) = World::new("stuck-again", LEAD, 0);
    let kid = w.add(lead, TWICE);
    w.tick(ALMOST + 1);
    w.looked(lead);
    w.approve(kid);
    w.tick(ALMOST);
    assert_eq!(w.woken(lead).len(), 1, "第二次停沒有從頭算");
    w.tick(1);
    assert_eq!(w.woken(lead)[1..], [vec![stuck(kid, 2)]]);
    w.looked(lead);
    w.tick(24 * 60);
    assert_eq!(w.woken(lead).len(), 2);
}

/// 移出本週不歸零、也不算新的一次；沒按開始、不在本週的時候不叫。
#[test]
fn stuck_time_survives_leaving_this_week() {
    let (mut w, lead, _) = World::new("stuck-shelf", LEAD, 0);
    let kid = w.add(lead, GATE);
    w.tick(120);
    w.shelve(kid);
    w.tick(ALMOST);
    assert!(w.woken(lead).is_empty(), "不在本週也叫了");
    move_to(&w.writer.handle(), kid, Move::To(Shelf::ThisWeek), P).unwrap();
    w.tick(0);
    assert!(w.woken(lead).is_empty(), "還沒按開始就叫了");
    move_to(&w.writer.handle(), kid, Move::Start, P).unwrap();
    w.tick(0);
    assert_eq!(w.woken(lead), [vec![stuck(kid, 1)]], "滿了就該叫");
    w.looked(lead);
    w.shelve(kid);
    w.tick(60);
    w.start(kid);
    w.tick(24 * 60);
    assert_eq!(w.woken(lead).len(), 1, "同一次停又叫了");
}

/// 停在收尾的已經合併了，當成結束，不算停太久；按過〔稍後提醒〕的照算。
#[test]
fn stuck_skips_wrapping_up_but_not_snoozed() {
    let (mut w, lead, _) = World::new("stuck-which", LEAD, 0);
    let (wrapping, snoozed) = (w.add(lead, GATE), w.add(lead, GATE));
    w.patch(wrapping, "$.status.why", r#"{"kind":"wrap_up"}"#);
    let (now, until) = (w.now, Some(w.now + 1_000 * 3_600_000));
    let job = snoozed;
    let act = MarkAct::Snooze { job, until, now };
    w.writer.handle().mark(act).unwrap();
    w.tick(0);
    assert_eq!(w.woken(lead), [vec![ended(wrapping)]]);
    w.looked(lead);
    w.tick(24 * 60);
    assert_eq!(w.woken(lead)[1..], [vec![stuck(snoozed, 1)]]);
}

#[test]
fn stuck_at_the_same_time_is_one_look_and_later_ones_another() {
    let (mut w, lead, _) = World::new("stuck-many", LEAD, 0);
    let (a, b) = (w.add(lead, GATE), w.add(lead, GATE));
    w.tick(60);
    let c = w.add(lead, GATE);
    w.tick(ALMOST - 59);
    assert_eq!(w.woken(lead), [vec![stuck(a, 1), stuck(b, 1)]]);
    w.looked(lead);
    w.tick(59);
    assert_eq!(w.woken(lead).len(), 1);
    w.tick(1);
    assert_eq!(w.woken(lead)[1..], [vec![stuck(c, 1)]]);
    w.looked(lead);
    w.tick(24 * 60);
    assert_eq!(w.woken(lead).len(), 2);
}

/// 排隊時那件被移走：題目照叫的時候記的印，就算看過，移回來不重叫。
#[test]
fn stuck_and_moved_while_queued_counts_as_shown() {
    let (mut w, lead, _) = World::new("stuck-queue", LEAD, 0);
    let kid = w.add(lead, GATE);
    w.tick(ALMOST + 1);
    w.shelve(kid);
    assert_eq!(w.facts(lead).0, [stuck(kid, 1)]);
    w.looked(lead);
    w.start(kid);
    w.tick(24 * 60);
    assert_eq!(w.woken(lead).len(), 1, "印過的又叫了");
}

/// 同時還有別的原因、停太久那件排隊時被移走：題目沒印到它，不算看過，移回來再叫。
#[test]
fn stuck_and_moved_but_not_shown_wakes_it_later() {
    let (mut w, lead, kids) = World::new("stuck-unshown", LEAD, 1);
    let kid = w.add(lead, GATE);
    w.tick(ALMOST);
    w.end(kids[0]);
    w.tick(1);
    let both = vec![ended(kids[0]), stuck(kid, 1)];
    assert_eq!(w.woken(lead), [both]);
    w.shelve(kid);
    assert_eq!(w.facts(lead).0, [ended(kids[0])]);
    w.looked(lead);
    w.start(kid);
    w.tick(0);
    assert_eq!(w.woken(lead)[1..], [vec![stuck(kid, 1)]], "沒印過就漏了");
}

/// 沒看成：同一次停照間隔再試；又有一件停太久是新的事，馬上叫。
#[test]
fn stuck_that_was_not_seen_is_tried_again() {
    let (mut w, lead, _) = World::new("stuck-retry", LEAD, 0);
    let a = w.add(lead, GATE);
    w.tick(5);
    let b = w.add(lead, GATE);
    w.tick(ALMOST - 4);
    assert_eq!(w.woken(lead), [vec![stuck(a, 1)]]);
    w.broken(lead);
    w.tick(4);
    assert_eq!(w.woken(lead).len(), 1, "還沒到就再試");
    w.tick(1);
    assert_eq!(w.woken(lead)[1..], [vec![stuck(a, 1), stuck(b, 1)]]);
    w.broken(lead);
    assert_eq!(w.job(lead).wake.fails, 1, "有新的事，次數從頭數");
    w.tick(9);
    assert_eq!(w.woken(lead).len(), 2);
    w.tick(1);
    assert_eq!(w.woken(lead).len(), 3, "隔 10 分鐘再試");
}

/// 換回舊版步驟表時執行編號會變小：還是同一次停，不再叫。
#[test]
fn stuck_with_a_smaller_run_is_not_a_new_stop() {
    let (mut w, lead, _) = World::new("stuck-smaller", LEAD, 0);
    let kid = w.add(lead, GATE);
    w.tick(ALMOST + 1);
    let (_, mut seen) = w.facts(lead);
    seen.stuck.insert(kid, 3);
    w.done_seen(lead, seen);
    w.tick(24 * 60);
    assert_eq!(w.woken(lead).len(), 1);
    assert_eq!(w.facts(lead).1.stuck[&kid], 3, "看過的編號只增不減");
}

/// 要加的工作沒加成：10 分鐘後自動再叫一次讓它改；那次沒看成照原本的間隔再試，連續第二次沒加成就不再自動叫。
/// AI 自己排的時間不會被蓋掉。
#[test]
fn what_could_not_be_added_is_asked_about_once_more() {
    let (mut w, lead, kids) = World::new("wake-add-again", LEAD, 2);
    let tomorrow = at(0) + 86_400_000;
    let refused = |w: &World| {
        let bad = ChildSpec {
            table: "lead".to_string(),
            title: "再開一件統籌".to_string(),
            facts: BTreeMap::new(),
        };
        let ev = Event::WakeDone {
            run: w.running(lead).unwrap(),
            seen: w.facts(lead).1,
            judged: "缺一件".to_string(),
            memo: String::new(),
            cut: false,
            next_at: Some(tomorrow),
            next_bad: None,
            add: vec![bad],
            may_add: true,
        };
        send(&w.writer.handle(), lead, ev, P).unwrap();
    };
    w.end(kids[0]);
    w.tick(0);
    refused(&w);
    let again = w.job(lead).wake.again_at.unwrap();
    w.tick(9);
    assert_eq!(w.woken(lead).len(), 1, "還沒到就叫了");
    w.tick(1);
    assert_eq!(w.woken(lead)[1..], [vec![WakeWhy::AddAgain { at: again }]]);
    assert_eq!(w.job(lead).wake.next_at, Some(tomorrow));
    // 沒看成：原因還在，隔 10 分鐘再試，不是每一輪都叫。
    w.broken(lead);
    w.tick(5);
    assert_eq!(w.woken(lead).len(), 2, "沒看成馬上又叫");
    assert!(w.job(lead).wake.refused.is_some());
    w.tick(6);
    assert_eq!(w.woken(lead).len(), 3);
    refused(&w);
    w.tick(120);
    assert_eq!(w.woken(lead).len(), 3, "連續第二次還自動叫");
    // 有新的事照叫。
    w.end(kids[1]);
    w.tick(0);
    assert_eq!(w.woken(lead).len(), 4);
}

fn due(at: Millis) -> Vec<WakeWhy> {
    vec![WakeWhy::Due { at }]
}

/// 一件統籌剛看完一次、排了一小時後再看；回那個時間。
fn planned(name: &str) -> (World, JobId, JobId, Millis) {
    let (mut w, lead, kids) = World::new(name, LEAD, 1);
    w.say(lead, "開始吧");
    w.tick(0);
    let at = w.now + 3_600_000;
    let seen = w.facts(lead).1;
    w.done_next(lead, seen, Some(at));
    (w, lead, kids[0], at)
}

#[test]
fn due_time_wakes_it_once() {
    let (mut w, lead, _, at) = planned("due-once");
    let reader = Reader::open(&w.db).unwrap();
    let why = |now| reader.wake_due(now, lead, &w.job(lead)).unwrap();
    assert!(why(at - 1).is_empty());
    assert_eq!(why(at), due(at));
    w.tick(59);
    assert_eq!(w.woken(lead).len(), 1, "還沒到就叫了");
    w.tick(1);
    assert_eq!(w.woken(lead)[1..], [due(at)]);
    w.looked(lead);
    w.tick(24 * 60);
    assert_eq!(w.woken(lead).len(), 2, "看過的時間又叫了");
}

/// 題目只在還沒到時說「你上次排了」；到了的那次，那個時間已經過去。
#[test]
fn due_time_is_told_as_planned_only_before_it_comes() {
    let (w, lead, _, at) = planned("due-told");
    let reader = Reader::open(&w.db).unwrap();
    let row = readable(reader.job(lead).unwrap().unwrap());
    let told = |now| brief(&reader, now, &row, "").unwrap().0.next_at;
    assert_eq!(told(at - 1), Some(at));
    assert_eq!(told(at), None);
}

/// 編輯器裡談過的筆記：下次叫醒時帶最新一份，存了不會多叫醒一次。
#[test]
fn an_editor_note_is_read_on_the_next_look_and_wakes_nobody() {
    let (mut w, lead, _, _) = planned("editor-note");
    let reader = Reader::open(&w.db).unwrap();
    let row = readable(reader.job(lead).unwrap().unwrap());
    let told = || brief(&reader, w.now, &row, "").unwrap().0.editor_talk;
    assert_eq!(told(), None);
    for (seen, note) in [(0, "談定：先做匯出"), (1, "談定：先做匯入")] {
        let note = Words::new(note).unwrap();
        let write = TalkWrite {
            job: lead,
            note,
            seen,
        };
        w.writer.handle().job_talk(write).unwrap();
    }
    let got = told().unwrap();
    assert_eq!(
        (got.n, got.note.as_str(), got.of_plan),
        (2, "談定：先做匯入", false)
    );
    let before = w.woken(lead).len();
    w.tick(5);
    assert_eq!(w.woken(lead).len(), before, "存筆記叫醒了它");
}

/// 還沒到就因為別的事先看了一次：沒重寫就取消。
#[test]
fn due_time_not_written_again_is_dropped() {
    let (mut w, lead, _, _) = planned("due-drop");
    w.say(lead, "再看一次");
    w.tick(0);
    w.looked(lead);
    w.tick(24 * 60);
    assert_eq!(w.woken(lead).len(), 2);
}

#[test]
fn due_while_out_of_this_week_waits_until_it_is_back() {
    let (mut w, lead, _, at) = planned("due-shelf");
    w.shelve(lead);
    w.tick(24 * 60);
    assert_eq!(w.woken(lead).len(), 1, "不在本週也叫了");
    w.start(lead);
    w.tick(0);
    assert_eq!(w.woken(lead)[1..], [due(at)]);
}

/// 沒看成：同一個時間照間隔再試、試滿 5 次就停，時間留著；有別的事再叫時一起看。
#[test]
fn due_that_was_not_seen_is_kept_and_tried_again() {
    let (mut w, lead, kid, at) = planned("due-retry");
    w.tick(60);
    w.broken(lead);
    w.tick(9);
    assert_eq!(w.woken(lead).len(), 2, "還沒到就再試");
    w.tick(1);
    assert_eq!(w.woken(lead)[2..], [due(at)]);
    for _ in 0..4 {
        w.broken(lead);
        w.tick(24 * 60);
    }
    assert_eq!((w.running(lead), w.woken(lead).len()), (None, 6));
    assert_eq!(w.job(lead).wake.next_at, Some(at));
    w.end(kid);
    w.tick(0);
    let all = vec![ended(kid), WakeWhy::Due { at }, WakeWhy::AllDone];
    assert_eq!(w.woken(lead)[6..], [all]);
}

/// 替身工人：起過哪個編號、那時印了哪些事、交回過沒，都記在自己的檔；重開後照檔接，跟真的工人一樣。
struct Looker {
    store: DyingStore,
    db: PathBuf,
    crash: Switch,
    /// 第幾次起了之後就死（標做完之前）；0 是不死。
    die_at_start: usize,
}

impl Looker {
    fn file(&self, run: u64, what: &str) -> PathBuf {
        self.db.with_file_name(format!("look-{run}.{what}"))
    }
}

impl Hand for Looker {
    fn start(&mut self, now: Millis, job: JobId, _: usize, run: u64, _: u32) -> Dispatch {
        if self.crash.borrow().dead {
            return Dispatch::NotYet;
        }
        if self.file(run, "seen").exists() {
            return Dispatch::Done;
        }
        let reader = Reader::open(&self.db).unwrap();
        let row = readable(reader.job(job).unwrap().unwrap()).row;
        let f = reader.wake_facts(now, &row).unwrap();
        // 看到停太久的就排 10 分鐘後再看一次。
        let stuck = f.why.iter().any(|w| matches!(w, WakeWhy::Stuck { .. }));
        let next = stuck.then_some(now + 600_000);
        // 看到有一件結束、又有發布過的種類就加一件；不看加過沒，重複開才看得出來。
        let ended = f.why.iter().any(|w| matches!(w, WakeWhy::Ended { .. }));
        let kinds = reader.may_add(&row).unwrap().kinds;
        let mut add: Vec<ChildSpec> = (kinds.iter().filter(|_| ended))
            .map(|(table, _)| ChildSpec {
                table: (*table).to_string(),
                title: "AI 加的".to_string(),
                facts: ["目標", "為什麼"]
                    .map(|k| (k.to_string(), Value::Str("缺一塊".to_string())))
                    .into(),
            })
            .collect();
        // 加了的話，底下還在等別件的都多等新加的那件；一樣不看改過沒。
        #[expect(
            clippy::needless_collect,
            reason = "迴圈裡要改 `add`，篩選還借著它，不先收起來編不過"
        )]
        for kid in f
            .under
            .iter()
            .filter(|_| !add.is_empty())
            .copied()
            .collect::<Vec<_>>()
        {
            let row = readable(reader.job(kid).unwrap().unwrap()).row;
            if row.job.status == Status::Pending && !row.waits.is_empty() {
                let text = |v: &str| Value::Str(v.to_string());
                add.push(ChildSpec {
                    table: CHANGE_KIND.to_string(),
                    title: format!("工作 {kid}"),
                    facts: [
                        ("工作", Value::Int(kid)),
                        ("等", text("新1")),
                        ("為什麼", text("缺一塊")),
                    ]
                    .map(|(k, v)| (k.to_string(), v))
                    .into(),
                });
            }
        }
        let text = serde_json::to_string(&(job, f.seen, next, add)).unwrap();
        std::fs::write(self.file(run, "seen"), text).unwrap();
        if self.die_at_start > 0 {
            self.die_at_start -= 1;
            if self.die_at_start == 0 {
                self.crash.borrow_mut().dead = true;
                return Dispatch::NotYet;
            }
        }
        Dispatch::Done
    }
    fn stop(&mut self, _: Millis, _: JobId, _: u64) -> Dispatch {
        Dispatch::Done
    }
    fn tick(&mut self, _: Millis) {
        for run in 1..50 {
            let Ok(text) = std::fs::read_to_string(self.file(run, "seen")) else {
                continue;
            };
            if self.file(run, "sent").exists() {
                continue;
            }
            let (job, seen, next_at, add): (JobId, WakeSeen, Option<Millis>, Vec<ChildSpec>) =
                serde_json::from_str(&text).unwrap();
            let ev = Event::WakeDone {
                run,
                seen,
                judged: "照排的走".to_string(),
                memo: String::new(),
                cut: false,
                next_at,
                next_bad: None,
                add,
                may_add: true,
            };
            match self.store.apply(Act::new(job, ev, P)) {
                // 重開後再送一次被拒：之前其實收下了。
                Ok(_) | Err(StoreError::Refused(Refusal::StaleRun { .. })) => {
                    std::fs::write(self.file(run, "sent"), "").unwrap();
                }
                Err(StoreError::Io(_)) => return,
                Err(e) => panic!("交回編號 {run} 被拒絕：{e}"),
            }
        }
    }
}

/// 砍在哪：第幾次經過 `at_point`、第幾次起了 AI 之後（0 是不砍）。
type Kill = (Option<(Point, usize)>, usize);

/// 巡 30 輪，每輪先做 `happens`；死了就丟掉整份巡查、重開一份好的，只留檔。最後查每次叫都剛好看完一次，回死了沒。
fn run_through(
    w: &mut World,
    lead: JobId,
    (at_point, die_at_start): Kill,
    mut happens: impl FnMut(&mut World, usize),
) -> bool {
    let crash = Crash::armed(at_point);
    let mut left = die_at_start;
    let mut died = false;
    for round in 0..30 {
        happens(w, round);
        let switch = if crash.borrow().dead {
            Crash::armed(None)
        } else {
            crash.clone()
        };
        let store = DyingStore {
            inner: w.writer.handle(),
            crash: switch.clone(),
        };
        let hand = Looker {
            store: store.clone(),
            db: w.db.clone(),
            crash: switch.clone(),
            die_at_start: left,
        };
        let outside = DyingOutside {
            inner: AppendLog::new(log_path(&w.db)),
            crash: switch.clone(),
        };
        let reader = Reader::open(&w.db).unwrap();
        let mut e = Engine::new(store, reader, hand, outside, tables_dir(&w.db));
        w.now += 1_000;
        w.clock.store(w.now, SeqCst);
        // 死的那一輪回錯是當然的。
        let ticked = e.tick(w.now);
        assert!(ticked.is_ok() || switch.borrow().dead, "{ticked:?}");
        left = e.hand().die_at_start;
        died |= switch.borrow().dead;
    }
    assert_eq!(w.running(lead), None);
    // 看成的紀錄不重複：叫幾次就看完幾次，每次執行都收成過。
    let all = Reader::open(&w.db).unwrap().history(lead).unwrap();
    let looked = all
        .iter()
        .filter(|h| matches!(h.note, Note::WakeDone { .. }));
    assert_eq!(looked.count(), w.woken(lead).len());
    let results = w.results(lead);
    let passed = Some("passed".to_string());
    assert!(results[1..].iter().all(|r| *r == passed), "{results:?}");
    died
}

/// 三處各砍掉重開：決定要叫（寫進去了、還沒回報）、起了 AI（還沒標做完）、AI 交了結果（寫進去了、還沒回報）。
/// 前後兩種都是「寫進去之後」，第 k 次剛好輪流，砍到乾淨跑一次經過的最後一次為止。
fn kill_everywhere(look: impl Fn(&str, Kill) -> bool) {
    assert!(!look("0", (None, 0)));
    let mut applied = 0;
    while look(
        &format!("a{}", applied + 1),
        (Some((Point::AfterApply, applied + 1)), 0),
    ) {
        applied += 1;
    }
    assert!(applied >= 4, "叫與看完合起來只經過 {applied} 次");
    let mut started = 0;
    while look(&format!("s{}", started + 1), (None, started + 1)) {
        started += 1;
    }
    assert!(started >= 2, "只起了 {started} 次");
}

/// 兩件先後結束、中間說一句，走到都看過。
#[test]
fn killed_anywhere_it_still_sees_everything_once() {
    kill_everywhere(|name, kill| {
        let (mut w, lead, kids) = World::new(&format!("wake-kill-{name}"), LEAD, 2);
        let mut said = 0;
        let died = run_through(&mut w, lead, kill, |w, round| match round {
            2 => w.end(kids[0]),
            3 => said = w.say(lead, "先做匯出"),
            9 => w.end(kids[1]),
            _ => {}
        });
        let want = WakeSeen {
            ended: kids.iter().copied().collect(),
            said,
            all_done: true,
            ..WakeSeen::default()
        };
        assert_eq!(w.job(lead).wake.seen, want, "{name}");
        died
    });
}

/// 底下一件停太久，看完排 10 分鐘後再看：兩種都看過、各叫一次。
#[test]
fn timers_killed_anywhere_are_each_seen_once() {
    kill_everywhere(|name, kill| {
        let (mut w, lead, _) = World::new(&format!("timers-kill-{name}"), LEAD, 0);
        let kid = w.add(lead, GATE);
        let died = run_through(&mut w, lead, kill, |w, round| match round {
            2 => w.now += STUCK_HOURS * 3_600_000,
            12 => w.now += 600_000,
            _ => {}
        });
        let woken = w.woken(lead);
        assert!(
            matches!(&woken[..], [first, second]
                if *first == [stuck(kid, 1)] && matches!(second[..], [WakeWhy::Due { .. }])),
            "{name}：{woken:?}"
        );
        let wake = w.job(lead).wake;
        assert_eq!((wake.seen.stuck[&kid], wake.next_at), (1, None), "{name}");
        died
    });
}

/// AI 看到一件結束就在底下加一件：砍在哪裡，加的都剛好一件。
#[test]
fn killed_anywhere_what_it_adds_is_opened_once() {
    kill_everywhere(|name, kill| {
        let (mut w, lead, kids) = World::new(&format!("add-kill-{name}"), LEAD, 2);
        let publish = Publish {
            snapshot: new(&GATE.replace("gate1", "topic")).snapshot,
            trial: false,
            why: Words::new("第一版").unwrap(),
        };
        (w.writer.handle().publish_table(publish, By::Cli)).unwrap();
        let died = run_through(&mut w, lead, kill, |w, round| match round {
            2 => w.end(kids[0]),
            9 => drop(w.say(lead, "先做匯出")),
            _ => {}
        });
        let added = "SELECT count(*) FROM jobs WHERE title = 'AI 加的'";
        assert_eq!(w.sql(added), 1, "{name}");
        died
    });
}

/// 同一次交了要加的與要改的：砍在哪裡，加的剛好一件、先後剛好改一次，等的剛好是原本的加新的那件。
#[test]
fn killed_anywhere_what_it_changes_is_changed_once() {
    kill_everywhere(|name, kill| {
        let (mut w, lead, kids) = World::new(&format!("change-kill-{name}"), LEAD, 2);
        let h = w.writer.handle();
        let publish = Publish {
            snapshot: new(&GATE.replace("gate1", "topic")).snapshot,
            trial: false,
            why: Words::new("第一版").unwrap(),
        };
        h.publish_table(publish, By::Cli).unwrap();
        // 等的是不會先結束的那件：等的被取消的話，後面要測的就變成別的事。
        let waits = NewJob {
            after: vec![kids[1]],
            ..new(GATE)
        };
        let job = h.open_job_under(waits, Some(lead)).unwrap();
        let died = run_through(&mut w, lead, kill, |w, round| match round {
            2 => w.end(kids[0]),
            9 => drop(w.say(lead, "先做匯出")),
            _ => {}
        });
        let added = w.sql("SELECT count(*) FROM jobs WHERE title = 'AI 加的'");
        let new = w.sql("SELECT coalesce(max(id), 0) FROM jobs WHERE title = 'AI 加的'");
        let reader = Reader::open(&w.db).unwrap();
        let waits = readable(reader.job(job).unwrap().unwrap()).row.waits;
        let all = reader.history(job).unwrap();
        let ours = |n: &Note| matches!(n, Note::WaitsChanged { by_ai: true, .. });
        let changed = all.iter().filter(|h| ours(&h.note)).count();
        // 一起比：紅的時候看得出是多加了、還是多改了。
        assert_eq!(
            (added, changed, waits),
            (1, 1, vec![kids[1], new]),
            "{name}"
        );
        died
    });
}

/// AI 問了題、你設了放著等的，不算卡住：再久也不叫統籌的 AI。沒設等待的那件照樣叫。
/// 用問題題測：停在關卡的設了等待就不算按過開始，本來就排除了，測不到這道。
#[test]
fn one_put_aside_to_wait_is_not_stuck() {
    use foreman::store::{WaitOn, WaitWrite};
    let (mut w, lead, _) = World::new("stuck-waits", LEAD, 0);
    let (aside, asked) = (w.add(lead, MAKE), w.add(lead, MAKE));
    w.tick(0);
    w.ask(aside);
    let run = w.ask(asked);
    let read = Reader::open(&w.db).unwrap().job(aside).unwrap().unwrap();
    let seen = readable(read).row.version;
    let on = WaitOn::Notice("設備到貨".to_string());
    let set = WaitWrite::Set {
        job: aside,
        seen,
        on,
    };
    w.writer.handle().wait(set).unwrap();
    w.tick(24 * 60);
    assert_eq!(w.woken(lead), [vec![stuck(asked, run)]]);
}

/// 換過目標的統籌：下次叫醒時只有新的目標，換之前說的話有標記，寫明底下的沒有跟著改；沒換過的不提。
#[test]
fn a_changed_goal_is_told_on_the_next_look() {
    let (mut w, lead, _, _) = planned("goal");
    let text = |w: &World| {
        let reader = Reader::open(&w.db).unwrap();
        let row = readable(reader.job(lead).unwrap().unwrap());
        let mut text = String::new();
        let told = brief(&reader, w.now, &row, "").unwrap().0;
        foreman::worker::lead::push(&mut text, &told);
        (row.row.version, text)
    };
    let change = |w: &World, to: &str| {
        let act = foreman::store::BriefAct {
            job: lead,
            purpose: Words::new(to),
            about: None,
            clash: None,
            why: Words::new("他說的").unwrap(),
            actor: Actor::Cli { seen: text(w).0 },
            editor: true,
        };
        w.writer.handle().edit_brief(act).unwrap();
    };
    let plain = text(&w).1;
    assert!(!plain.contains("改過"), "{plain}");
    w.tick(1);
    let woken = w.woken(lead).len();
    change(&w, "先做匯出");
    w.tick(1);
    change(&w, "先做匯入");
    w.tick(1);
    assert_eq!(w.woken(lead).len(), woken, "換目標叫醒了它");
    w.say(lead, "客戶在催");
    let told = text(&w).1;
    let day = foreman::taipei::month_day(w.now);
    for want in [
        format!(
            "為什麼要做：先做匯入\n（目標在 {day} 改過，上面是現在的。標題，或標了（改目標之前說的）的話跟它不同時，照上面的。底下已經開的工作沒有跟著改。）\n"
        ),
        format!("- {day}（改目標之前說的）：開始吧\n"),
        format!("- {day}：客戶在催\n"),
    ] {
        assert!(told.contains(&want), "少了：{want}\n{told}");
    }
    assert!(!told.contains("先做匯出"), "{told}");
}
