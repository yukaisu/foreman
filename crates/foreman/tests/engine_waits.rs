//! 巡查讓等到條件的工作自己開始：放著等的（`waits`）與開工作時寫好要等的，一起照條件到的先後放。
//!
//! 邊界：真的資料檔、寫入的執行緒與巡查，時間用假的時鐘推，讀數由測試直接寫；寫入那邊的規則在 `store_waits.rs`、`store_pace.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{
    AI1, Crash, DyingStore, FakeClock, Point, ScriptHand, log_path, started, status, tables_dir,
};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Engine, Report, Store};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{JobId, Millis, PaceWrite, WaitOn, WaitWrite};
use foreman_core::decide::Status;
use std::path::PathBuf;
use store_common::{NOW, readable, temp_dir};

const DAY: Millis = 86_400_000;

struct T {
    db: PathBuf,
    clock: FakeClock,
    w: Writer,
}

fn t(name: &str) -> T {
    let db = temp_dir(name).join("foreman.db");
    let clock = FakeClock::new(NOW);
    let w = Writer::open(&db, clock.clock()).unwrap();
    T { db, clock, w }
}

impl T {
    fn engine<S: Store>(&self, store: S) -> Engine<S, ScriptHand, AppendLog> {
        let (reader, log) = (
            Reader::open(&self.db).unwrap(),
            AppendLog::new(log_path(&self.db)),
        );
        let hand = ScriptHand::default();
        Engine::new(store, reader, hand, log, tables_dir(&self.db))
    }

    /// 時鐘撥到 `at`，巡一輪。
    fn tick(&self, at: Millis) -> Report {
        self.clock.set(at);
        self.engine(self.w.handle()).tick(at).unwrap()
    }

    fn version(&self, job: JobId) -> i64 {
        let r = Reader::open(&self.db).unwrap();
        readable(r.job(job).unwrap().unwrap()).row.version
    }

    fn set(&self, job: JobId, on: WaitOn) {
        let seen = self.version(job);
        self.w
            .handle()
            .wait(WaitWrite::Set { job, seen, on })
            .unwrap();
    }

    /// 做到一半、放著等到 `at` 的。
    fn until(&self, at: Millis) -> JobId {
        let job = self.w.handle().open_job(started(AI1, "放著")).unwrap();
        self.set(job, WaitOn::Date(at));
        job
    }

    fn read(&self, read_at: Millis) {
        let read = PaceWrite::Read {
            account: "a".to_string(),
            used: 10.0,
            expected: Some(50.0),
            read_at,
        };
        self.w.handle().pace(read).unwrap();
    }

    fn running(&self, job: JobId) -> bool {
        matches!(status(&self.db, job), Status::Running { .. })
    }

    /// 開始過幾次：歷史裡進第一格的筆數。
    fn entered(&self, job: JobId) -> usize {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql = "SELECT count(*) FROM runs WHERE job_id = ?1";
        conn.query_row(sql, [job], |r| r.get::<_, i64>(0))
            .unwrap()
            .try_into()
            .unwrap()
    }
}

/// 差一毫秒不動，剛好到就接著做。
#[test]
fn it_goes_on_by_itself_when_the_day_comes() {
    let t = t("ewaits_day");
    let job = t.until(NOW + DAY);
    assert!(t.tick(NOW + DAY - 1).started.is_empty());
    assert_eq!(status(&t.db, job), Status::Halted { step: 0 });
    assert_eq!(t.tick(NOW + DAY).started, [job]);
    assert!(t.running(job));
}

/// 開關關著：條件到了只記時間，之後幾輪什麼都不寫；打開的下一輪就開始。使用者按〔結束等待〕不看開關。
#[test]
fn switched_off_it_only_notes_the_time() {
    let t = t("ewaits_off");
    let (a, b) = (t.until(NOW + DAY), t.until(NOW + DAY));
    let mut opened = started(AI1, "那天再做");
    opened.not_before = Some(NOW + DAY);
    let opened = t.w.handle().open_job(opened).unwrap();
    t.w.handle().pace(PaceWrite::StartWhenMet(false)).unwrap();
    assert!(t.tick(NOW + DAY).started.is_empty());
    let r = Reader::open(&t.db).unwrap();
    assert_eq!(r.wait_of(a).unwrap().unwrap().met_at, Some(NOW + DAY));
    let seen = t.version(a);
    assert!(t.tick(NOW + DAY + 1_000).started.is_empty());
    assert_eq!((t.version(a), t.running(opened)), (seen, false));

    let clear = WaitWrite::Clear { job: a, seen };
    t.w.handle().wait(clear).unwrap();
    assert!(t.running(a));
    t.w.handle().pace(PaceWrite::StartWhenMet(true)).unwrap();
    assert_eq!(t.tick(NOW + DAY + 2_000).started, [b, opened]);
}

/// 三件同時等到、只有一份讀數：只開條件最早到的那件，不管編號、不管是哪一種等；下一份讀數才放下一件。
#[test]
fn one_reading_lets_only_the_longest_waiting_go() {
    let t = t("ewaits_turn");
    let (third, first) = (t.until(NOW + 3 * DAY), t.until(NOW + DAY));
    let mut second = started(AI1, "那天再做");
    second.not_before = Some(NOW + 2 * DAY);
    let second = t.w.handle().open_job(second).unwrap();
    let now = NOW + 4 * DAY;
    t.clock.set(now);
    for (n, job) in [first, second, third].into_iter().enumerate() {
        let n = Millis::try_from(n).unwrap();
        t.read(now + n);
        assert_eq!(t.tick(now + n * 1_000).started, [job]);
        assert!(t.tick(now + n * 1_000 + 500).started.is_empty());
    }
}

/// 砍在「條件到了」寫進去之前與之後，再重開：不漏開、也不開兩次，讀數只用掉一份。
#[test]
fn a_kill_around_the_start_neither_loses_nor_repeats_it() {
    for (n, at) in [Point::BeforeWait, Point::AfterWait]
        .into_iter()
        .enumerate()
    {
        let t = t(&format!("ewaits_kill_{n}"));
        let (job, other) = (t.until(NOW + DAY), t.until(NOW + DAY));
        t.clock.set(NOW + DAY);
        t.read(NOW + DAY);
        let store = DyingStore {
            inner: t.w.handle(),
            crash: Crash::armed(Some((at, 1))),
        };
        let crash = store.crash.clone();
        let _ = t.engine(store).tick(NOW + DAY);
        assert!(crash.borrow().dead, "沒砍到");
        for i in 1..4 {
            t.tick(NOW + DAY + i * 1_000);
        }
        assert!(t.running(job));
        assert_eq!(t.entered(job), 2, "停下前一次、接著做一次");
        assert!(!t.running(other), "同一份讀數放了兩件");
    }
}
