//! AI 還在跑、但看起來卡住時排一列「看有沒有卡住」（`worker/watch/stall_round.rs` 的 `ring_stalls`，寫入在 `store/stall.rs`）：
//! 滿 15 分鐘沒動作排一列、做事那支照常跑；有新動作、還沒交給工人、程式格子、紅隊練習不排；同一段安靜每秒重算只寫一次；
//! 重開不重排、控制程式停著的時間不算；看完 3 次再響記 `capped`；兩種查的 AI 合起來同時最多 2 支（查停下原因那邊等）。
//!
//! 邊界：
//! - 假的：系統（`Sys`，起的單位當場加進活著的名單）、時間（`FakeClock`，寫入與巡查讀同一個值）、做事的工人
//!   （測試自己寫回報檔 `beat.json`，帶最後一次有動作的時刻）、查停下原因的整理紀錄（當場寫一個檔）。
//! - 真的：資料檔、寫入的執行緒、`Watcher` 本身（起做事的工人走 `start_worker`，交給工人那筆由測試標做完，同巡查領完標的）。
//!   不經巡查（`Engine`），直接叫 `Watcher::tick`。
//!
//! 保護不到：派看卡住的 AI、收答案（這一版還沒有）；統籌工作起來看那格（要整套統籌工作才演得出來，`ai_at_work` 只認 AI 格子）；
//! 響的時間邊界本身（tests/stall.rs 用純函式測）；「那格已經不在跑」那道（執行列還開著、工作已經換格的那一瞬間演不出來）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{AI1, FakeClock, NO_CODE1, at, started};
use foreman::store::read::Reader;
use foreman::store::stall::{Key, Ring, StallCheck, StallWrite, State};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, By, Changed, JobId, Millis, ProcId, Project, Read};
use foreman::worker::message::{Beat, FORMAT, run_dir, write_beat};
use foreman::worker::service::{ServiceError, Services, Started, WorkerCommand};
use foreman::worker::stall::Look;
use foreman::worker::watch::{Checkups, Config, Stalls, Watcher};
use foreman_core::decide::{Event, Status};
use rusqlite::Connection;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use store_common::{send, snapshot_of, temp_dir};

const SEC: Millis = 1_000;
const MIN: Millis = 60 * SEC;
/// 隔多久巡一次：比「控制程式停過」的門檻（測試設 20 分鐘）短，時間往後跳不會被當成停過。
const STEP: Millis = 5 * MIN;

#[derive(Default)]
struct World {
    alive: BTreeSet<String>,
    starts: Vec<String>,
    stops: Vec<String>,
}

#[derive(Clone, Default)]
struct Sys(Rc<RefCell<World>>);

impl Sys {
    fn w(&self) -> std::cell::RefMut<'_, World> {
        self.0.borrow_mut()
    }
}

impl Services for Sys {
    fn start(&self, unit: &str, _cmd: &WorkerCommand) -> Result<Started, ServiceError> {
        let mut w = self.w();
        if !w.alive.insert(unit.to_string()) {
            return Ok(Started::AlreadyThere);
        }
        w.starts.push(unit.to_string());
        Ok(Started::Started)
    }
    fn stop(&self, unit: &str) -> Result<(), ServiceError> {
        let mut w = self.w();
        w.stops.push(unit.to_string());
        w.alive.remove(unit);
        Ok(())
    }
    fn kill(&self, unit: &str) -> Result<(), ServiceError> {
        self.stop(unit)
    }
    fn alive(&self, prefix: &str) -> Result<Vec<String>, ServiceError> {
        let w = self.w();
        Ok(w.alive
            .iter()
            .filter(|u| u.starts_with(prefix))
            .cloned()
            .collect())
    }
    fn procs(&self, _prefix: &str) -> Result<BTreeMap<String, ProcId>, ServiceError> {
        Ok(BTreeMap::new())
    }
}

/// 查停下原因的整理紀錄：當場寫一個檔。
fn quick(_: &Path, _: &Path, _: (JobId, u64), into: &Path) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(into).unwrap();
    std::fs::write(into.join("log.txt"), "測試紅了").unwrap();
    Ok(vec!["log.txt".to_string()])
}

struct Rig {
    db: PathBuf,
    runs: PathBuf,
    _writer: Writer,
    h: Handle,
    clock: FakeClock,
    sys: Sys,
    cfg: Config,
    watcher: Watcher<Sys>,
    t: Millis,
    /// 每次執行的回報序號（回報要比上一份新才算數）。
    seq: BTreeMap<(JobId, u64), u64>,
}

fn rig(name: &str) -> Rig {
    let dir = temp_dir(&format!("stall-flow-{name}"));
    let (db, runs) = (dir.join("foreman.db"), dir.join("runs"));
    std::fs::create_dir_all(&runs).unwrap();
    let clock = FakeClock::new(at(0));
    let writer = Writer::open(&db, clock.clock()).unwrap();
    let h = writer.handle();
    let mut cfg = Config::new(
        runs.clone(),
        runs.with_file_name("work"),
        vec!["/opt/foreman".into(), "worker".into()],
        vec!["/opt/foreman".to_string(), "fake-ai".to_string()],
    );
    cfg.quota_pause = false;
    // 一次往後跳 `STEP`：停過的門檻比它長、借出的期限更長，做事那支不會因為跳時間被當成不見。
    cfg.away_grace = Duration::from_secs(20 * 60);
    cfg.lease = Duration::from_secs(3 * 60 * 60);
    cfg.stalls = Some(Stalls::default());
    let mut checkups = Checkups::new(db.clone());
    checkups.gather = quick;
    cfg.checkups = Some(checkups);
    let sys = Sys::default();
    let watcher = watch(&h, &db, &sys, &cfg);
    let p = Project {
        name: "foreman".to_string(),
        path: "/srv/repo".to_string(),
        remote: Some("https://github.com/someone/repo.git".to_string()),
        branch: "main".to_string(),
        checks: None,
        pick: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
    };
    h.set_project(p, By::Program).unwrap();
    Rig {
        db,
        runs,
        _writer: writer,
        h,
        clock,
        sys,
        cfg,
        watcher,
        t: at(0),
        seq: BTreeMap::new(),
    }
}

fn watch(h: &Handle, db: &Path, sys: &Sys, cfg: &Config) -> Watcher<Sys> {
    Watcher::new(
        h.clone(),
        Reader::open(db).unwrap(),
        sys.clone(),
        cfg.clone(),
    )
    .unwrap()
}

impl Rig {
    fn tick_after(&mut self, gap: Millis) {
        self.t += gap;
        self.clock.set(self.t);
        self.watcher.tick(self.t);
    }

    /// 往後走 `total`，每 `STEP` 巡一輪；每輪之前做事那幾支各交一份回報，最後一次有動作照 `last`。
    fn quiet(&mut self, runs: &[(JobId, u64)], total: Millis, last: Option<Millis>) {
        let mut left = total;
        while left > 0 {
            let gap = left.min(STEP);
            for &(job, run) in runs {
                self.beat(job, run, self.t + gap, last);
            }
            self.tick_after(gap);
            left -= gap;
        }
    }

    /// 控制程式砍掉重開：新的 `Watcher`，資料檔與系統照舊。
    fn restart(&mut self) {
        self.watcher = watch(&self.h, &self.db, &self.sys, &self.cfg);
    }

    fn open_with(&self, table: &str) -> JobId {
        let mut job = started(table, "在跑的那件");
        job.snapshot = snapshot_of(table, "做一件事");
        self.h.open_job(job).unwrap()
    }

    fn status(&self, job: JobId) -> Status {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(r) => r.row.job.status,
            Read::Unreadable(u) => panic!("{}", u.error),
        }
    }

    fn running(&self, job: JobId) -> (usize, u64) {
        match self.status(job) {
            Status::Running { step, run } => (step, run),
            other => panic!("應該在跑，拿到 {other:?}"),
        }
    }

    /// 開一件照 `table` 走的工作，起它的工人、標交給工人了（時刻是現在）；回（工作, 執行）。
    fn handed(&mut self, table: &str) -> (JobId, u64) {
        let (job, run) = self.lent(table);
        self.sql(&format!(
            "UPDATE effects SET done_at = {} WHERE job_id = {job} AND done_at IS NULL \
             AND json_extract(effect, '$.kind') = 'run'",
            self.t
        ));
        (job, run)
    }

    /// 同 `handed`，只起工人、記了借出，交給工人那筆還沒標做完（巡查領完標之前）。
    fn lent(&mut self, table: &str) -> (JobId, u64) {
        let job = self.open_with(table);
        let (step, run) = self.running(job);
        let got = self.watcher.start_worker(self.t, job, step, run, 1);
        assert_eq!(got, foreman::engine::Dispatch::Done, "做事那支起不來");
        (job, run)
    }

    /// 扮演做事的工人回報：回報時刻 `at`，最後一次有動作 `last`。
    fn beat(&mut self, job: JobId, run: u64, at: Millis, last: Option<Millis>) {
        let seq = self.seq.entry((job, run)).or_default();
        *seq += 1;
        let dir = run_dir(&self.runs, job, run);
        std::fs::create_dir_all(&dir).unwrap();
        let b = Beat {
            format: FORMAT,
            seq: *seq,
            at,
            ai_alive: true,
            last_output_at: last,
            account: None,
            quota: None,
            doing: None,
            model: None,
            model_asked: None,
        };
        write_beat(&dir, &b).unwrap();
    }

    fn sql(&self, sql: &str) {
        Connection::open(&self.db)
            .unwrap()
            .execute(sql, [])
            .unwrap();
    }

    fn rows(&self, job: JobId, run: u64) -> Vec<StallCheck> {
        Reader::open(&self.db)
            .unwrap()
            .stall_checks(job, run)
            .unwrap()
    }

    fn worker(&self, job: JobId, run: u64) -> String {
        self.watcher.names().unit(job, run)
    }

    /// 巡查紀錄裡看有沒有卡住那幾行（這一輪的）。
    fn notes(&self) -> Vec<String> {
        (self.watcher.last().checked.iter())
            .filter(|l| l.starts_with("看有沒有卡住"))
            .cloned()
            .collect()
    }

    /// 直接寫一列「看有沒有卡住」走到 `state`（演之前看過的、正在看的）。
    fn put(&self, key: Key, state: State) {
        assert!(
            self.h
                .stall(StallWrite::Queue { key, now: self.t })
                .unwrap()
        );
        if state == State::Todo {
            return;
        }
        let look = (state == State::Done).then_some(Look::Fine);
        let set = |state| StallWrite::Set {
            key,
            state,
            look,
            found: None,
            advice: None,
            why: None,
            now: self.t,
        };
        assert!(self.h.stall(set(State::Running)).unwrap());
        if state != State::Running {
            assert!(self.h.stall(set(state)).unwrap());
        }
    }
}

fn quiet_key(job: JobId, run: u64, mark: Millis) -> Key {
    Key {
        job,
        run,
        ring: Ring::Quiet,
        mark,
    }
}

/// 交給工人後 14 分多鐘不排，滿 15 分鐘排一列 todo（第幾回＝交給工人的時刻）；做事那支照常活著、沒被請走。
#[test]
fn fifteen_quiet_minutes_queue_one_row() {
    let mut r = rig("quiet");
    let (job, run) = r.handed(AI1);
    let handed_at = r.t;
    r.quiet(&[(job, run)], 14 * MIN, None);
    r.beat(job, run, r.t + 59 * SEC, None);
    r.tick_after(59 * SEC);
    assert!(r.rows(job, run).is_empty(), "14:59 就排了");

    r.beat(job, run, r.t + SEC, None);
    r.tick_after(SEC);
    let rows = r.rows(job, run);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (rows[0].key, rows[0].state, rows[0].at),
        (quiet_key(job, run, handed_at), State::Todo, r.t)
    );
    let w = r.sys.w();
    assert!(w.alive.contains(&r.worker(job, run)), "做事那支不見了");
    assert!(w.stops.is_empty(), "請走了：{:?}", w.stops);
    assert_eq!(w.starts, [r.worker(job, run)], "多起了工人");
}

/// 中間有新動作就從那一刻重算（第幾回換成那一刻）；還沒起工人、交給工人那筆還沒標做完、背景程式格子、紅隊練習都不排。
#[test]
fn only_a_quiet_handed_ai_step_is_queued() {
    let mut r = rig("kinds");
    // 測試環境才會叫紅隊練習的 AI（正式的控制程式讓它停在「只在測試環境叫 AI」，根本不會在跑）。
    r.cfg.stage = true;
    r.restart();
    let (job, run) = r.handed(AI1);
    let program = r.handed(NO_CODE1);
    let redteam = r.handed(&AI1.replace("format = 1\n", "format = 6\nredteam = true\n"));
    let waiting = r.open_with(AI1);
    let (_, wrun) = r.running(waiting);
    let lent = r.lent(AI1);
    let all = [(job, run), program, redteam, lent];

    r.quiet(&all, 10 * MIN, None);
    let moved = r.t;
    r.quiet(&all, 10 * MIN, Some(moved));
    assert!(r.rows(job, run).is_empty(), "有新動作照樣排了");
    r.quiet(&all, 5 * MIN, Some(moved));
    assert_eq!(
        r.rows(job, run).iter().map(|c| c.key).collect::<Vec<_>>(),
        [quiet_key(job, run, moved)]
    );
    for (what, (j, n)) in [
        ("程式格子", program),
        ("紅隊練習", redteam),
        ("還沒起工人", (waiting, wrun)),
        ("交給工人那筆還沒標做完", lent),
    ] {
        assert!(r.rows(j, n).is_empty(), "{what}排了");
    }
}

/// 同一段安靜每輪都再響：排過的不再送寫入（寫入次數跟還沒響的時候一樣），資料檔只多那一列、整頁通知只發一次。
#[test]
fn a_quiet_stretch_is_written_once() {
    let mut r = rig("once");
    let (job, run) = r.handed(AI1);
    // 一輪寫幾次：做事那支每輪回報一次，續期照樣要寫；拿還沒響的 30 輪當基準。
    let thirty = |r: &mut Rig| {
        let before = r.h.spent().0;
        for _ in 0..30 {
            r.beat(job, run, r.t + SEC, None);
            r.tick_after(SEC);
        }
        r.h.spent().0 - before
    };
    r.quiet(&[(job, run)], 10 * MIN, None);
    let quiet_writes = thirty(&mut r);
    let changes = r.h.subscribe().unwrap();
    r.quiet(&[(job, run)], 5 * MIN, None);
    assert_eq!(r.rows(job, run).len(), 1);
    assert_eq!(thirty(&mut r), quiet_writes, "排過的每輪又送寫入");
    assert_eq!(r.rows(job, run).len(), 1);
    // 真的送了同一列：寫入那層不多一列、不發通知。
    let key = r.rows(job, run)[0].key;
    assert!(!r.h.stall(StallWrite::Queue { key, now: r.t }).unwrap());
    let pages = changes
        .try_iter()
        .filter(|c| matches!(c, Changed::Page))
        .count();
    assert_eq!(pages, 1, "每輪都發整頁通知");
}

/// 控制程式重開：同一段安靜讀回排過的、不重排；停著的那段不算成沒動作，回來後再滿 15 分鐘才排。
#[test]
fn a_restart_neither_requeues_nor_counts_downtime() {
    let mut r = rig("restart");
    let (job, run) = r.handed(AI1);
    r.quiet(&[(job, run)], 15 * MIN, None);
    assert_eq!(r.rows(job, run).len(), 1);
    r.restart();
    let changes = r.h.subscribe().unwrap();
    r.quiet(&[(job, run)], 2 * MIN, None);
    assert_eq!(r.rows(job, run).len(), 1, "重開後重排了");
    assert_eq!(changes.try_iter().count(), 0, "重開後重寫了");

    // 另一件：交給工人 5 分鐘後控制程式停了 40 分鐘，回來那一刻起算。
    let (other, orun) = r.handed(AI1);
    let last = r.t;
    r.quiet(&[(other, orun)], 5 * MIN, Some(last));
    r.restart();
    r.beat(other, orun, r.t + 40 * MIN, Some(last));
    r.tick_after(40 * MIN);
    assert!(r.rows(other, orun).is_empty(), "停著的時間算成沒動作了");
    r.quiet(&[(other, orun)], 14 * MIN, Some(last));
    assert!(r.rows(other, orun).is_empty(), "回來不到 15 分鐘就排了");
    r.quiet(&[(other, orun)], MIN, Some(last));
    assert_eq!(
        r.rows(other, orun)
            .iter()
            .map(|c| c.key)
            .collect::<Vec<_>>(),
        [quiet_key(other, orun, last)],
        "第幾回要是安靜開始的時刻，不是回來那一刻"
    );
}

/// 同一次執行已經真的看完 3 次，再響直接記滿 3 次、巡查紀錄寫一行；沒看成的不算進 3 次。
#[test]
fn three_looks_cap_the_next_ring() {
    let mut r = rig("capped");
    let (job, run) = r.handed(AI1);
    for (i, state) in [State::Done, State::Done, State::GaveUp]
        .into_iter()
        .enumerate()
    {
        r.put(quiet_key(job, run, i64::try_from(i).unwrap() + 1), state);
    }
    r.quiet(&[(job, run)], 15 * MIN, None);
    let now = r.rows(job, run).into_iter().last().unwrap();
    assert_eq!(now.state, State::Todo, "沒看成的算進去了");

    let (job, run) = r.handed(AI1);
    for mark in 1..=3 {
        r.put(quiet_key(job, run, mark), State::Done);
    }
    let mark = r.t;
    let mut notes = Vec::new();
    for _ in 0..3 {
        r.quiet(&[(job, run)], 5 * MIN, None);
        notes.extend(r.notes());
    }
    let now = r.rows(job, run).into_iter().find(|c| c.key.mark == mark);
    assert_eq!(now.map(|c| c.state), Some(State::Capped));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("滿 3 次不派"), "{notes:?}");
}

/// 兩種查的 AI 合起來同時最多 2 支：看卡住的已經有 2 支在看，停下的那件查原因等著；剩 1 支時照派。
#[test]
fn stall_lookers_take_checkup_places() {
    let mut r = rig("places");
    let (a, arun) = r.handed(AI1);
    let (b, brun) = r.handed(AI1);
    r.put(quiet_key(a, arun, 1), State::Running);
    r.put(quiet_key(b, brun, 1), State::Running);

    let stopped = r.open_with(AI1);
    let reason = "測試紅了".to_string();
    send(
        &r.h,
        stopped,
        Event::Failed { run: 1, reason },
        Actor::Program,
    )
    .unwrap();
    let Status::WaitingYou { run: stop, .. } = r.status(stopped) else {
        panic!("應該停下等你");
    };
    let checkup = |r: &Rig| {
        let c = Reader::open(&r.db).unwrap().checkup(stopped, stop).unwrap();
        c.expect("沒排查原因").state
    };
    for _ in 0..10 {
        r.tick_after(SEC);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        checkup(&r),
        foreman::store::checkup::State::Todo,
        "兩支看卡住的在看，查原因還擠進去"
    );

    let set = StallWrite::Set {
        key: quiet_key(a, arun, 1),
        state: State::Done,
        look: Some(Look::Fine),
        found: None,
        advice: None,
        why: None,
        now: r.t,
    };
    assert!(r.h.stall(set).unwrap());
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while checkup(&r) == foreman::store::checkup::State::Todo {
        // 秒數只防卡死：等另一條執行緒把紀錄整理完。
        assert!(std::time::Instant::now() < end, "有空位了還不派");
        std::thread::sleep(Duration::from_millis(20));
        r.tick_after(SEC);
    }
    assert_eq!(checkup(&r), foreman::store::checkup::State::Running);
}
