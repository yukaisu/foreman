//! 統籌工作（停在開著的子工作格的工作）：底下沒有工作、或全部結束了都不自己往下，你核准才往下；
//! 底下還有沒結束的、或它不在本週時核准不收；放棄它，底下還沒結束的跟著放棄。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒、跑巡查。統籌工作照 `LEAD` 走（開著的格子 → 假的對外動作）。
//! 底下的工作先照一般開，再直接在資料檔填父工作四欄（`under`）。
//! 核准的兩個擋在 `store/apply.rs` 的 `walk`：拿掉「還有沒結束的」`approval_waits_for_everything_under_it` 紅，
//! 拿掉「不能往下走」`out_of_this_week_it_cannot_be_approved` 紅。
//! 保護不到：誰能下核准（`inbox_who.rs`）、換版（`foreman-core` 的 `switch_rules.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{AI1, Crash, DyingOutside, DyingStore, PROG2, at, status, tables_dir};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Engine, NoHand};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{Actor, By, JobId, Move, NewJob, OpenChildren, Opening, Shelf, StoreError};
use foreman_core::decide::{Event, Refusal, Status};
use foreman_core::snapshot::freeze;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use store_common::new_child;
use store_common::{bring_in_and_start, drop_job, dump, move_to, send, temp_dir, ticking_clock};

const P: Actor = Actor::Program;

const LEAD: &str = r#"title = "統籌"
name = "lead-demo"
format = 12

[[step]]
id = "run"
kind = "children"
open = true

[[step]]
id = "end"
kind = "program"
action = "fake-external"
"#;

/// 只有一格收尾關卡：一開始做就停在收尾。
const WRAP1: &str = r#"title = "收尾"
name = "wrap1"
format = 7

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

/// 開著的格子後面一關，退回會再進開著的格子。
const AGAIN: &str = r#"title = "再來一批"
name = "again"
format = 12

[[step]]
id = "run"
kind = "children"
open = true

[[step]]
id = "look"
kind = "gate"
title = "看整體結果"
reject_to = "run"
"#;

type TestEngine = Engine<DyingStore, NoHand, DyingOutside>;

struct World {
    db: PathBuf,
    writer: Writer,
    round: i64,
}

impl World {
    fn new(name: &str) -> World {
        let db = temp_dir(name).join("foreman.db");
        std::fs::create_dir_all(tables_dir(&db)).unwrap();
        let writer = Writer::open(&db, ticking_clock()).unwrap();
        World {
            db,
            writer,
            round: 0,
        }
    }

    fn engine(&self) -> TestEngine {
        let crash = Crash::armed(None);
        Engine::new(
            DyingStore {
                inner: self.writer.handle(),
                crash: crash.clone(),
            },
            Reader::open(&self.db).unwrap(),
            NoHand,
            DyingOutside {
                inner: AppendLog::new(engine_common::log_path(&self.db)),
                crash,
            },
            tables_dir(&self.db),
        )
        .with_claim_budget(std::time::Duration::MAX)
    }

    /// 巡 `n` 輪，回推了幾件往下走。
    fn tick(&mut self, n: i64) -> u32 {
        let mut e = self.engine();
        let mut pushed = 0;
        for _ in 0..n {
            let r = e.tick(at(self.round)).unwrap();
            assert!(r.errors.is_empty(), "{:?}", r.errors);
            pushed += r.pushed;
            self.round += 1;
        }
        pushed
    }

    fn open(&self, table: &str, title: &str) -> JobId {
        let snapshot = freeze(table, &|_: &str| Ok("做一件事".to_string()));
        self.writer
            .handle()
            .open_job(NewJob {
                stream: None,
                project: "foreman".to_string(),
                title: title.to_string(),
                snapshot: snapshot.unwrap().0,
                given: BTreeMap::new(),
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                opening: Opening::StartNow,
                by: By::Program,
                brief: Default::default(),
            })
            .unwrap()
    }

    /// 在 `lead` 底下加一件。
    fn under(&self, lead: JobId, table: &str, title: &str) -> JobId {
        let job = self.open(table, title);
        let run = run_of(&self.db, lead);
        Connection::open(&self.db)
            .unwrap()
            .execute(
                "UPDATE jobs SET parent_job = ?1, parent_step = 0, parent_run = ?2, parent_index = \
                 (SELECT count(*) FROM jobs WHERE parent_job = ?1), version = version + 1 WHERE id = ?3",
                rusqlite::params![lead, i64::try_from(run).unwrap(), job],
            )
            .unwrap();
        job
    }

    fn approve(&self, lead: JobId) -> Result<(), StoreError> {
        let run = run_of(&self.db, lead);
        send(&self.writer.handle(), lead, Event::Approve { run }, P).map(|_| ())
    }

    /// 送 `ev`，要被拒絕、什麼都沒寫。
    fn refused(&self, lead: JobId, ev: Event) {
        let before = dump(&self.db);
        let got = send(&self.writer.handle(), lead, ev, P);
        assert!(
            matches!(got, Err(StoreError::Refused(Refusal::NotNow))),
            "{got:?}"
        );
        assert_eq!(dump(&self.db), before, "被拒卻寫了東西");
    }

    /// 最近那次執行收尾的結果與交回的內容。
    fn run_result(&self, lead: JobId) -> (Option<String>, Option<String>) {
        Connection::open(&self.db)
            .unwrap()
            .query_row(
                "SELECT result, returned FROM runs WHERE job_id = ?1 AND step = 0 ORDER BY run DESC LIMIT 1",
                [lead],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    }
}

/// 停在開著的那一格的執行編號；不是停在那裡就失敗。
fn run_of(db: &Path, lead: JobId) -> u64 {
    match status(db, lead) {
        Status::WaitingChildren {
            step: 0,
            run,
            open: true,
        } => run,
        other => panic!("工作 {lead} 應該停在開著的子工作格：{other:?}"),
    }
}

#[test]
fn with_nothing_under_it_it_stays_put() {
    let mut w = World::new("lead-empty");
    let lead = w.open(LEAD, "統籌");
    run_of(&w.db, lead);
    let before = dump(&w.db);
    assert_eq!(w.tick(20), 0);
    assert_eq!(dump(&w.db), before, "巡了 20 輪什麼都不該寫");
}

#[test]
fn all_done_under_it_still_waits_until_approved() {
    let mut w = World::new("lead-done");
    let lead = w.open(LEAD, "統籌");
    let kids = [w.under(lead, PROG2, "一"), w.under(lead, PROG2, "二")];
    assert_eq!(w.tick(8), 0);
    for k in kids {
        assert_eq!(status(&w.db, k), Status::Done);
    }
    // 巡查根本不列它（列了也會被拒，但每輪都白送一次）。
    let listed = Reader::open(&w.db).unwrap().waiting_parents().unwrap();
    assert!(listed.is_empty(), "開著的不該列給巡查推");
    // 巡查或換版誤送「子工作都結束了」、「沒做完」都不收。
    let run = run_of(&w.db, lead);
    w.refused(lead, Event::ChildrenDone { run, cancelled: 0 });
    let reason = "測試".to_string();
    w.refused(lead, Event::Broken { run, reason });
    w.approve(lead).unwrap();
    w.tick(3);
    assert_eq!(status(&w.db, lead), Status::Done, "核准後走完後面那格");
    let (result, returned) = w.run_result(lead);
    assert_eq!(result.as_deref(), Some("children_done"));
    assert_eq!(returned.as_deref(), Some(r#"{"cancelled":0}"#));
}

#[test]
fn approval_waits_for_everything_under_it() {
    let mut w = World::new("lead-busy");
    let lead = w.open(LEAD, "統籌");
    let done = w.under(lead, PROG2, "會做完");
    let busy = w.under(lead, AI1, "一直在跑");
    w.tick(6);
    assert_eq!(status(&w.db, done), Status::Done);
    let run = run_of(&w.db, lead);
    w.refused(lead, Event::Approve { run });
    // 放棄的不擋、也不會讓它停下等你。
    drop_job(&w.writer.handle(), busy, "不要了", P).unwrap();
    assert_eq!(w.tick(5), 0);
    w.approve(lead).unwrap();
    w.tick(3);
    assert_eq!(status(&w.db, lead), Status::Done);
    let (_, returned) = w.run_result(lead);
    assert_eq!(returned.as_deref(), Some(r#"{"cancelled":1}"#));
}

#[test]
fn out_of_this_week_it_cannot_be_approved() {
    let w = World::new("lead-out");
    let lead = w.open(LEAD, "統籌");
    let h = w.writer.handle();
    move_to(&h, lead, Move::To(Shelf::Later), P).unwrap();
    let run = run_of(&w.db, lead);
    w.refused(lead, Event::Approve { run });
    bring_in_and_start(&h, lead);
    w.approve(lead).unwrap();
}

#[test]
fn one_that_only_has_leftovers_counts_as_finished() {
    let mut w = World::new("lead-wrap");
    let lead = w.open(LEAD, "統籌");
    let kid = w.under(lead, WRAP1, "收尾中");
    let run = run_of(&w.db, lead);
    w.refused(lead, Event::Approve { run });
    // 交接那格交空的清單，走到收尾（交了清單的收尾靠人處理完才過，這裡直接改狀態停在那裡）。
    Connection::open(&w.db)
        .unwrap()
        .execute(
            r#"UPDATE jobs SET state = json_set(state, '$.status',
             json('{"kind":"waiting_you","step":1,"run":2,"why":{"kind":"wrap_up"}}')), version = version + 1
             WHERE id = ?1"#,
            [kid],
        )
        .unwrap();
    w.tick(2);
    w.approve(lead).unwrap();
}

#[test]
fn coming_back_starts_a_new_batch() {
    let mut w = World::new("lead-again");
    let lead = w.open(AGAIN, "統籌");
    let kid = w.under(lead, AI1, "第一批");
    drop_job(&w.writer.handle(), kid, "不要了", P).unwrap();
    w.approve(lead).unwrap();
    assert_eq!(w.run_result(lead).1.as_deref(), Some(r#"{"cancelled":1}"#));
    let run = status(&w.db, lead).run().unwrap();
    let note = "再來".to_string();
    send(&w.writer.handle(), lead, Event::Reject { run, note }, P).unwrap();
    w.tick(1);
    w.approve(lead).unwrap();
    let again = w.run_result(lead).1;
    let none = Some(r#"{"cancelled":0}"#);
    assert_eq!(again.as_deref(), none, "上一批放棄的不算進這一批");
}

/// 開著的格子不收整批開：那是照清單開的格子才有的要求。
#[test]
fn a_whole_batch_is_refused() {
    let w = World::new("lead-batch");
    let lead = w.open(LEAD, "統籌");
    let before = dump(&w.db);
    let got = w.writer.handle().open_children(OpenChildren {
        effect: 1,
        parent: lead,
        run: run_of(&w.db, lead),
        children: vec![new_child("子一")],
    });
    assert!(matches!(got, Err(StoreError::Refused(_))), "{got:?}");
    assert_eq!(dump(&w.db), before);
}

#[test]
fn dropping_it_drops_what_is_still_open_under_it() {
    let mut w = World::new("lead-drop");
    let lead = w.open(LEAD, "統籌");
    let done = w.under(lead, PROG2, "會做完");
    let busy = w.under(lead, AI1, "一直在跑");
    let inner = w.under(lead, LEAD, "底下的統籌");
    let grand = w.under(inner, AI1, "孫工作");
    w.tick(6);
    drop_job(&w.writer.handle(), lead, "不做了", P).unwrap();
    w.tick(4);
    assert_eq!(status(&w.db, done), Status::Done, "做完的不動");
    for (job, parent) in [(busy, lead), (inner, lead), (grand, inner)] {
        assert_eq!(status(&w.db, job), Status::Cancelled, "工作 {job}");
        let why: Option<String> = Connection::open(&w.db)
            .unwrap()
            .query_row(
                "SELECT dropped_reason FROM jobs WHERE id = ?1",
                [job],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(why, Some(format!("跟著父工作 {parent} 放棄")));
    }
}
