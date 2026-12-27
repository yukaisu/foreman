//! 統籌工作底下有事時叫 AI 起來看：叫的時機、一次一個、看成才記、沒看成再試。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒、跑巡查；AI 不真的起（`NoHand`），結果由測試照 `Event` 直接送。
//! 砍掉重開那支的工人是 `Looker`：起過、交回過都記在它自己的檔，跟真的工人一樣重開後照檔接。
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
use foreman::store::writer::Writer;
use foreman::store::{
    Act, Actor, By, JobId, MarkAct, Millis, Move, NewJob, Opening, Rearrange, RearrangeAct, Shelf,
    StoreError, Words,
};
use foreman_core::decide::{Event, Job, MAX_LOST, Note, Refusal, Status, WakeSeen, WakeWhy};
use foreman_core::snapshot::freeze;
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
    /// 一件統籌、底下開了 `n` 件，都還沒結束。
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
        let kids = (0..n).map(|_| h.open_job_under(new(GATE), Some(id)).unwrap());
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
        let ev = Event::WakeDone {
            run: self.running(lead).unwrap(),
            seen: WakeSeen {
                ended: ended.iter().copied().collect(),
                said,
                all_done,
            },
            judged: "照排的走".to_string(),
            memo: String::new(),
            cut: false,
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
    assert_eq!(w.results(lead), [None, halted.clone()]);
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
    let more = h.open_job_under(new(GATE), Some(lead)).unwrap();
    w.tick(600);
    assert_eq!(w.woken(lead).len(), 2, "加一件不叫");
    w.end(more);
    w.tick(0);
    let again = vec![ended(more), WakeWhy::AllDone];
    assert_eq!(w.woken(lead)[2..], [again]);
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
    fn start(&mut self, _: Millis, job: JobId, _: usize, run: u64, _: u32) -> Dispatch {
        if self.crash.borrow().dead {
            return Dispatch::NotYet;
        }
        if self.file(run, "seen").exists() {
            return Dispatch::Done;
        }
        let reader = Reader::open(&self.db).unwrap();
        let row = readable(reader.job(job).unwrap().unwrap()).row;
        let seen = reader.wake_facts(&row).unwrap().seen;
        let text = serde_json::to_string(&(job, seen)).unwrap();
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
            let (job, seen): (JobId, WakeSeen) = serde_json::from_str(&text).unwrap();
            let ev = Event::WakeDone {
                run,
                seen,
                judged: "照排的走".to_string(),
                memo: String::new(),
                cut: false,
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

/// 兩件先後結束、中間說一句，走到都看過；`at_point`、`die_at_start` 決定死在哪。回死了沒。
fn look_through(name: &str, at_point: Option<(Point, usize)>, die_at_start: usize) -> bool {
    let (mut w, lead, kids) = World::new(name, LEAD, 2);
    let crash = Crash::armed(at_point);
    let mut left = die_at_start;
    let mut said = 0;
    for round in 0..30 {
        match round {
            2 => w.end(kids[0]),
            3 => said = w.say(lead, "先做匯出"),
            9 => w.end(kids[1]),
            _ => {}
        }
        // 死了：丟掉整份巡查、重開一份好的，只留檔。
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
    }
    let job = w.job(lead);
    let want = WakeSeen {
        ended: kids.iter().copied().collect(),
        said,
        all_done: true,
    };
    assert_eq!((job.wake.run, &job.wake.seen), (None, &want), "{name}");
    // 看成的紀錄不重複：叫幾次就看完幾次，每次執行都收成過。
    let all = Reader::open(&w.db).unwrap().history(lead).unwrap();
    let looked = all
        .iter()
        .filter(|h| matches!(h.note, Note::WakeDone { .. }));
    assert_eq!(looked.count(), w.woken(lead).len(), "{name}");
    let results = w.results(lead);
    let passed = Some("passed".to_string());
    assert!(results[1..].iter().all(|r| *r == passed), "{results:?}");
    crash.borrow().dead
}

/// 三處各砍掉重開：決定要叫（寫進去了、還沒回報）、起了 AI（還沒標做完）、AI 交了結果（寫進去了、還沒回報）。
/// 前後兩種都是「寫進去之後」，第 k 次剛好輪流，砍到乾淨跑一次經過的最後一次為止。
#[test]
fn killed_anywhere_it_still_sees_everything_once() {
    assert!(!look_through("wake-kill-0", None, 0));
    let mut applied = 0;
    while look_through(
        &format!("wake-kill-a{}", applied + 1),
        Some((Point::AfterApply, applied + 1)),
        0,
    ) {
        applied += 1;
    }
    assert!(applied >= 4, "叫與看完合起來只經過 {applied} 次");
    let mut started = 0;
    while look_through(&format!("wake-kill-s{}", started + 1), None, started + 1) {
        started += 1;
    }
    assert!(started >= 2, "只起了 {started} 次");
}
