//! 統籌工作底下有事時叫 AI 起來看：叫的時機、一次一個、看成才記、沒看成再試。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒、跑巡查；AI 不真的起（`NoHand`），結果由測試照 `Event` 直接送。
//! 保護不到：題目印了什麼、真的起假 AI 走一遍（還沒寫）。
//! 統籌底下一律先開過工作：不然 `store/apply.rs` 的 `walk` 那道「開過子工作就不收沒做完」擋錯了也看不出來。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{Crash, DyingOutside, DyingStore, at, log_path, tables_dir};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Engine, NoHand};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{Actor, By, JobId, Millis, NewJob, Opening};
use foreman_core::decide::{Event, Job, Note, Status, WakeSeen, WakeWhy};
use foreman_core::snapshot::freeze;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use store_common::{drop_job, readable, send, temp_dir};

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

    fn done(&self, lead: JobId, ended: &[JobId], all_done: bool) {
        let ev = Event::WakeDone {
            run: self.running(lead).unwrap(),
            seen: WakeSeen {
                ended: ended.iter().copied().collect(),
                said: 0,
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
