//! 統籌工作（停在開著的子工作格的工作）：底下沒有工作、或全部結束了都不自己往下，你核准才往下；
//! 底下還有沒結束的、或它不在本週時核准不收；放棄它，底下還沒結束的跟著放棄。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒、跑巡查。統籌工作照 `LEAD` 走（開著的格子 → 假的對外動作）。
//! 底下的工作用 `Handle::open_job_under` 加（`under`、`add`）；指令那一段在 `cli_job_lead.rs`。
//! 加的兩個檢查在 `store/writer.rs` 的 `place_under`：拿掉「對象不對」`only_an_open_step_takes_more` 紅，
//! 拿掉「互相等」（怎麼找在 `store/rearrange.rs` 的 `way_to`）`one_that_would_wait_for_its_own_lead_is_refused` 紅。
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
use foreman::store::{
    Actor, By, Changed, JobId, Move, NewJob, OpenChildren, Opening, Publish, Shelf, StoreError,
    Words,
};
use foreman_core::decide::{Event, Note, Refusal, Status};
use foreman_core::snapshot::freeze;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use store_common::{bring_in_and_start, drop_job, dump, move_to, send, temp_dir, ticking_clock};
use store_common::{new_child, readable, snapshot_of, to_children};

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
        (self.writer.handle()).open_job(new(table, title)).unwrap()
    }

    /// 在 `lead` 底下加一件。
    fn under(&self, lead: JobId, table: &str, title: &str) -> JobId {
        self.add(lead, new(table, title)).unwrap()
    }

    fn add(&self, lead: JobId, job: NewJob) -> Result<JobId, StoreError> {
        self.writer.handle().open_job_under(job, Some(lead))
    }

    /// 加不進去、什麼都沒寫；原因裡有 `why`。
    fn not_added(&self, lead: JobId, job: NewJob, why: &str) {
        let before = dump(&self.db);
        match self.add(lead, job) {
            Err(StoreError::BadUnder { under, why: got }) => {
                assert_eq!(under, lead);
                assert!(got.contains(why), "原因要有「{why}」：{got}");
            }
            other => panic!("應該不收（{why}）：{other:?}"),
        }
        assert_eq!(dump(&self.db), before, "被拒卻寫了東西");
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

/// 照 `table` 走、當場開始的一件。
fn new(table: &str, title: &str) -> NewJob {
    let snapshot = freeze(table, &|_: &str| Ok("做一件事".to_string()));
    NewJob {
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
    }
}

/// 照兩格程式走、要等 `after` 的一件。
fn waits(after: &[JobId]) -> NewJob {
    NewJob {
        after: after.to_vec(),
        ..new(PROG2, "要等的")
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
    let undecided = NewJob {
        opening: Opening::Undecided,
        ..new(PROG2, "還沒決定哪週做")
    };
    let undecided = w.add(lead, undecided).unwrap();
    w.tick(6);
    drop_job(&w.writer.handle(), lead, "不做了", P).unwrap();
    w.tick(4);
    assert_eq!(status(&w.db, done), Status::Done, "做完的不動");
    for (job, parent) in [
        (busy, lead),
        (inner, lead),
        (grand, inner),
        (undecided, lead),
    ] {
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

/// 會開 PR 的表：標題寫了會關單的字，存進去時會改寫。
const PR: &str = r#"title = "開 PR"
name = "pr"
format = 7

[[step]]
id = "open"
kind = "program"
action = "open-workspace"

[[step]]
id = "branch"
kind = "program"
action = "open-branch"

[[step]]
id = "push"
kind = "program"
action = "push-branch"

[[step]]
id = "pr"
kind = "program"
action = "open-pr"
"#;

/// 這件掛在哪：（父工作, 哪一次執行, 第幾件）。
fn hangs(db: &Path, job: JobId) -> (JobId, u64, i64) {
    Connection::open(db)
        .unwrap()
        .query_row(
            "SELECT parent_job, parent_run, parent_index FROM jobs WHERE id = ?1",
            [job],
            |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64, r.get(2)?)),
        )
        .unwrap()
}

fn version(db: &Path, job: JobId) -> i64 {
    let read = Reader::open(db).unwrap().job(job).unwrap().unwrap();
    readable(read).row.version
}

#[test]
fn adding_hangs_it_under_the_lead_and_the_lead_remembers() {
    let w = World::new("lead-add");
    let lead = w.open(LEAD, "統籌");
    let (run, seen) = (run_of(&w.db, lead), version(&w.db, lead));
    let changes = w.writer.handle().subscribe().unwrap();
    let kids = [
        w.under(lead, PROG2, "一"),
        w.under(lead, PR, "Fix #12 登入"),
    ];
    let told: Vec<Changed> = changes.try_iter().collect();
    let changed = |job, version| Changed::Job { job, version };
    let want = [
        changed(kids[0], 1),
        changed(lead, seen + 1),
        changed(kids[1], 1),
        changed(lead, seen + 2),
    ];
    assert_eq!(told, want, "新的那件與統籌工作各一則");
    assert_eq!(hangs(&w.db, kids[0]), (lead, run, 0));
    assert_eq!(hangs(&w.db, kids[1]), (lead, run, 1));
    assert_eq!(version(&w.db, lead), seen + 2);
    let history = Reader::open(&w.db).unwrap().history(lead).unwrap();
    let added: Vec<(JobId, String)> = (history.into_iter())
        .filter_map(|h| match h.note {
            Note::ChildAdded { job, title, .. } => Some((job, title)),
            _ => None,
        })
        .collect();
    let title = "Fix 工作單 #12 登入".to_string();
    assert_eq!(
        added,
        [(kids[0], "一".to_string()), (kids[1], title)],
        "記存進去的標題"
    );
}

#[test]
fn both_are_written_or_neither() {
    let w = World::new("lead-atomic");
    let lead = w.open(LEAD, "統籌");
    let sql = format!(
        "CREATE TRIGGER no_note BEFORE INSERT ON history WHEN NEW.job_id = {lead} \
         BEGIN SELECT RAISE(ABORT, '寫不進去'); END"
    );
    Connection::open(&w.db).unwrap().execute(&sql, []).unwrap();
    let before = dump(&w.db);
    let got = w.add(lead, new(PROG2, "一"));
    assert!(matches!(got, Err(StoreError::Db(_))), "{got:?}");
    assert_eq!(dump(&w.db), before, "統籌工作記不進去，新的那件也不能在");
}

#[test]
fn only_an_open_step_takes_more() {
    let w = World::new("lead-wrong");
    let h = w.writer.handle();
    let one = || new(PROG2, "一");
    w.not_added(999, one(), "沒有這件工作");
    let pending = NewJob {
        opening: Opening::Undecided,
        ..new(LEAD, "還沒開始")
    };
    let pending = h.open_job(pending).unwrap();
    w.not_added(pending, one(), "還沒開始");
    let done = w.open(AGAIN, "會做完");
    w.approve(done).unwrap();
    w.not_added(done, one(), "沒停在能加工作的那一格");
    let run = status(&w.db, done).run().unwrap();
    send(&h, done, Event::Approve { run }, P).unwrap();
    w.not_added(done, one(), "已經結束了");
    let dropped = w.open(LEAD, "放棄的");
    drop_job(&h, dropped, "不要了", P).unwrap();
    w.not_added(dropped, one(), "已經結束了");
    let (listed, _, _) = to_children(&h, &w.db, "照清單開的");
    w.not_added(listed, one(), "照清單一次開好的");
    // 開始過、後來移出本週的照收。
    let later = w.open(LEAD, "以後再說");
    move_to(&h, later, Move::To(Shelf::Later), P).unwrap();
    w.add(later, one()).unwrap();
}

#[test]
fn one_that_would_wait_for_its_own_lead_is_refused() {
    let w = World::new("lead-circle");
    let h = w.writer.handle();
    let top = w.open(LEAD, "最上層");
    let lead = w.under(top, LEAD, "統籌");
    let circle = "互相等";
    w.not_added(lead, waits(&[lead]), circle);
    w.not_added(lead, waits(&[top]), circle);
    // 經過還沒開始的。
    let pending = h.open_job(waits(&[lead])).unwrap();
    let further = h.open_job(waits(&[pending])).unwrap();
    w.not_added(lead, waits(&[further]), circle);
    // 經過另一件統籌：它底下有一件在等這件統籌。
    let other = w.open(LEAD, "另一件統籌");
    let inner = w.add(other, waits(&[lead])).unwrap();
    w.not_added(lead, waits(&[other]), circle);
    // 底下那件放棄了就不等了，照收。
    drop_job(&h, inner, "不要了", P).unwrap();
    w.add(lead, waits(&[other])).unwrap();
}

#[test]
fn waiting_for_a_sibling_or_one_already_running_is_fine() {
    let w = World::new("lead-sibling");
    let h = w.writer.handle();
    let lead = w.open(LEAD, "統籌");
    let first = w.under(lead, AI1, "先做");
    let second = w.add(lead, waits(&[first])).unwrap();
    // 兩條路都通到同一件，查得完。
    let third = w.add(lead, waits(&[first, second])).unwrap();
    w.add(lead, waits(&[second, third])).unwrap();
    // 已經在跑的不再等誰：等過統籌工作的紀錄還在，也不算互相等。
    let running = h.open_job(new(AI1, "在跑")).unwrap();
    Connection::open(&w.db)
        .unwrap()
        .execute(
            "INSERT INTO job_waits (job_id, waits_for) VALUES (?1, ?2)",
            [running, lead],
        )
        .unwrap();
    w.add(lead, waits(&[running])).unwrap();
}

#[test]
fn a_second_batch_counts_from_zero() {
    let w = World::new("lead-second");
    let lead = w.open(AGAIN, "統籌");
    let old = w.under(lead, AI1, "第一批");
    drop_job(&w.writer.handle(), old, "不要了", P).unwrap();
    w.approve(lead).unwrap();
    let run = status(&w.db, lead).run().unwrap();
    let note = "再來".to_string();
    send(&w.writer.handle(), lead, Event::Reject { run, note }, P).unwrap();
    let kid = w.under(lead, AI1, "第二批");
    assert_eq!(hangs(&w.db, kid), (lead, run_of(&w.db, lead), 0));
}

/// 用指令加的照一般開工作，試用版也收；照清單開的只收現行版。
#[test]
fn a_trial_table_opens_under_a_lead_but_not_from_a_list() {
    let w = World::new("lead-trial");
    let h = w.writer.handle();
    let lead = w.open(LEAD, "統籌");
    let (listed, run, effect) = to_children(&h, &w.db, "照清單開的");
    let trial = snapshot_of(store_common::WALK, "試用的提示詞");
    for (snapshot, trial) in [(new_child("一").snapshot, false), (trial.clone(), true)] {
        let why = Words::new("測試").unwrap();
        let publish = Publish {
            snapshot,
            trial,
            why,
        };
        h.publish_table(publish, By::Cli).unwrap();
    }
    let job = NewJob {
        snapshot: trial.clone(),
        ..store_common::started_walk_job("試用", true)
    };
    w.add(lead, job).unwrap();
    let mut child = new_child("一");
    child.snapshot = trial;
    let got = h.open_children(OpenChildren {
        effect,
        parent: listed,
        run,
        children: vec![child],
    });
    assert!(
        matches!(got, Err(StoreError::NotPublished { .. })),
        "{got:?}"
    );
}
