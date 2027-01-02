//! AI 還在跑、但看起來卡住時派另一個 AI 去看（`worker/watch/stall_round.rs`，寫入在 `store/stall.rs`）：
//! 滿 15 分鐘沒動作排一列、做事那支照常跑；有新動作、還沒交給工人、程式格子、紅隊練習不排；同一段安靜每秒重算只寫一次；
//! 重開不重排、控制程式停著的時間不算；看完 3 次再響記 `capped`；同一個動作同樣的結果滿 6 次也排一列（一種一列、帶細節、
//! 一直有新動作照樣派）；每做滿 90 分鐘也排一列（帶做滿幾分鐘、一直有新動作照樣派、判沒卡住再做滿 90 分鐘排下一列）；
//! 派查的 AI、收答案、各種沒看成；
//! 查的 AI 跟做事的 AI 同時在，不擋也不收做事那支；兩種查的 AI 合起來同時最多 2 支（兩個方向）；同一次執行一次只看一列。
//!
//! 邊界：
//! - 假的：系統（`Sys`，起的單位當場加進活著的名單）、時間（`FakeClock`，寫入與巡查讀同一個值）、做事的工人
//!   （測試自己寫回報檔 `beat.json`，帶最後一次有動作的時刻）、兩種查的 AI 的整理紀錄（當場寫一個檔）與交的結果（測試寫結果檔）。
//! - 真的：資料檔、寫入的執行緒、`Watcher` 本身（起做事的工人走 `start_worker`，交給工人那筆由測試標做完，同巡查領完標的）。不經巡查（`Engine`），直接叫 `Watcher::tick`。
//!
//! 保護不到：統籌工作起來看那格（要整套統籌工作才演得出來，`ai_at_work` 只認 AI 格子）；
//! 響的時間邊界本身（tests/stall.rs 用純函式測）；「那格已經不在跑」那道（執行列還開著、工作已經換格的那一瞬間演不出來）；
//! 看卡住的起成功時不清掉做事那支「起的時候回錯」的紀錄（兩者同時成立要做事那支回錯、執行卻還開著，演不出來，靠 `start_unit` 的註解）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

pub(crate) use engine_common::AI1;
use engine_common::{FakeClock, NO_CODE1, at, started};
use foreman::store::read::Reader;
use foreman::store::stall::{Key, Ring, StallCheck, StallWrite, State};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, By, Changed, JobId, Millis, ProcId, Project, Read};
use foreman::worker::message::{
    Beat, FORMAT, Finish, RESULT_FILE, read_order, run_dir, write_beat, write_finish,
};
use foreman::worker::repeat::Repeat;
use foreman::worker::service::{ServiceError, Services, Started, WorkerCommand};
use foreman::worker::stall::{LONG_MIN, Look, Why, long_words};
use foreman::worker::watch::{Checkups, Config, Stalls, Watcher, stall_dir};
use foreman_core::decide::{Event, Status};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use store_common::{send, snapshot_of, temp_dir};

pub(crate) const SEC: Millis = 1_000;
pub(crate) const MIN: Millis = 60 * SEC;
/// 隔多久巡一次：比「控制程式停過」的門檻（測試設 20 分鐘）、借出的期限（3 小時）都短，往後跳不會被當成停過或不見。
const STEP: Millis = 5 * MIN;

#[derive(Default)]
pub(crate) struct World {
    pub(crate) alive: BTreeSet<String>,
    starts: Vec<String>,
    pub(crate) stops: Vec<String>,
    /// 起看卡住的工人時系統回錯。
    fail_stall: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Sys(Rc<RefCell<World>>);

impl Sys {
    pub(crate) fn w(&self) -> std::cell::RefMut<'_, World> {
        self.0.borrow_mut()
    }
}

impl Services for Sys {
    fn start(&self, unit: &str, _cmd: &WorkerCommand) -> Result<Started, ServiceError> {
        let mut w = self.w();
        if w.fail_stall && unit.contains("-stall-") {
            return Err(ServiceError("起不來".to_string()));
        }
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

/// 看卡住的整理紀錄：把「這次之前看過的」寫成一個檔，測試讀它確認有帶過去。
fn quick_live(
    _: &Path,
    _: &Path,
    _: (JobId, u64),
    why: &Why,
    into: &Path,
) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(into).unwrap();
    std::fs::write(into.join("before.txt"), why.before.join("\n")).unwrap();
    std::fs::write(into.join("why.txt"), format!("{}\n{}", why.ring, why.since)).unwrap();
    Ok(vec!["before.txt".to_string(), "why.txt".to_string()])
}

/// 測試放行之前一直在整理（只有 `a_quiet_ai_is_looked_at_beside_it` 用）。
static GO: AtomicBool = AtomicBool::new(false);

fn slow(
    db: &Path,
    runs: &Path,
    key: (JobId, u64),
    why: &Why,
    into: &Path,
) -> Result<Vec<String>, String> {
    let end = Instant::now() + Duration::from_secs(10);
    // 秒數只防卡死：測試沒放行就一直整理。
    while !GO.load(Ordering::SeqCst) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    quick_live(db, runs, key, why, into)
}

pub(crate) struct Rig {
    pub(crate) db: PathBuf,
    pub(crate) runs: PathBuf,
    _writer: Writer,
    pub(crate) h: Handle,
    clock: FakeClock,
    pub(crate) sys: Sys,
    pub(crate) cfg: Config,
    watcher: Watcher<Sys>,
    pub(crate) t: Millis,
    /// 每次執行的回報序號（回報要比上一份新才算數）。
    seq: BTreeMap<(JobId, u64), u64>,
    /// 每次執行的回報帶的重複（`beat` 每次照這份寫）。
    reps: BTreeMap<(JobId, u64), Vec<Repeat>>,
}

pub(crate) fn rig(name: &str) -> Rig {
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
    cfg.away_grace = Duration::from_secs(20 * 60);
    cfg.lease = Duration::from_secs(3 * 60 * 60);
    cfg.stalls = Some(Stalls {
        gather: quick_live,
        ..Stalls::new(db.clone())
    });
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
        merge_behind: false,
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
        reps: BTreeMap::new(),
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
    pub(crate) fn tick_after(&mut self, gap: Millis) {
        self.t += gap;
        self.clock.set(self.t);
        self.watcher.tick(self.t);
    }

    /// 往後走 `total`，每 `STEP` 巡一輪；每輪之前做事那幾支各交一份回報，最後一次有動作照 `last`。
    pub(crate) fn quiet(&mut self, runs: &[(JobId, u64)], total: Millis, last: Option<Millis>) {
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

    /// 往後走 `total`，每 `STEP` 巡一輪；每輪之前做事那幾支各交一份回報，最後一次有動作就是回報那一刻（一直在動）。
    pub(crate) fn busy(&mut self, runs: &[(JobId, u64)], total: Millis) {
        let mut left = total;
        while left > 0 {
            let gap = left.min(STEP);
            for &(job, run) in runs {
                self.beat(job, run, self.t + gap, Some(self.t + gap));
            }
            self.tick_after(gap);
            left -= gap;
        }
    }

    /// 每秒巡一輪、巡 `n` 輪（回報同 `quiet`）。
    pub(crate) fn ticks(&mut self, runs: &[(JobId, u64)], n: usize, last: Option<Millis>) {
        for _ in 0..n {
            self.quiet(runs, SEC, last);
        }
    }

    /// 過 1 秒（新的一輪，系統名單重問）再起做事那支的第 `run` 次。
    pub(crate) fn start(&mut self, job: JobId, run: u64) -> foreman::engine::Dispatch {
        self.t += SEC;
        self.clock.set(self.t);
        let step = self.running(job).0;
        self.watcher.start_worker(self.t, job, step, run, 1)
    }

    /// 控制程式砍掉重開：新的 `Watcher`，資料檔與系統照舊。
    pub(crate) fn restart(&mut self) {
        self.watcher = watch(&self.h, &self.db, &self.sys, &self.cfg);
    }

    pub(crate) fn open_with(&self, table: &str) -> JobId {
        let mut job = started(table, "在跑的那件");
        job.snapshot = snapshot_of(table, "做一件事");
        self.h.open_job(job).unwrap()
    }

    pub(crate) fn status(&self, job: JobId) -> Status {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(r) => r.row.job.status,
            Read::Unreadable(u) => panic!("{}", u.error),
        }
    }

    pub(crate) fn running(&self, job: JobId) -> (usize, u64) {
        match self.status(job) {
            Status::Running { step, run } => (step, run),
            other => panic!("應該在跑，拿到 {other:?}"),
        }
    }

    /// 開一件照 `table` 走的工作，起它的工人、標交給工人了（時刻是現在）；回（工作, 執行）。
    pub(crate) fn handed(&mut self, table: &str) -> (JobId, u64) {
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
            repeats: self.reps.get(&(job, run)).cloned().unwrap_or_default(),
        };
        write_beat(&dir, &b).unwrap();
    }

    /// 等巡查把 `what` 做到（每次往後走 1 秒）。
    pub(crate) fn until(&mut self, what: &str, done: impl Fn(&Rig) -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !done(self) {
            // 秒數只防卡死：等另一條執行緒把紀錄整理完。
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(20));
            self.tick_after(SEC);
        }
    }

    fn state(&self, key: Key) -> State {
        let rows = self.rows(key.job, key.run);
        rows.iter().find(|c| c.key == key).expect("沒這一列").state
    }

    fn unit(&self, key: Key) -> String {
        (self.watcher.names()).stall_unit(key.job, key.run, key.ring.as_str(), key.mark)
    }

    /// 演一支重開前就起了、還在看的查卡住工人。
    pub(crate) fn looking(&self, key: Key) {
        self.put(key, State::Running);
        self.sys.w().alive.insert(self.unit(key));
    }

    /// 查卡住的工人交結果：`outcome` 是結果的種類，`take` 是交的判斷那段。
    pub(crate) fn answer(&self, key: Key, outcome: Value, take: &str) {
        let f: Finish = serde_json::from_value(json!({
            "format": FORMAT, "run": key.run, "outcome": outcome,
            "files_said": {"did": "在等鎖", "files": []}, "form": {"texts": [{"kind": "take", "body": take}]},
        }))
        .unwrap();
        let dir = stall_dir(&self.runs, &key);
        std::fs::create_dir_all(&dir).unwrap();
        write_finish(&dir, &f).unwrap();
    }

    /// 停下一件（查停下原因會排一列），回（工作, 停下那次）。
    fn stop_one(&self) -> (JobId, u64) {
        let job = self.open_with(AI1);
        let reason = "測試紅了".to_string();
        send(
            &self.h,
            job,
            Event::Failed { run: 1, reason },
            Actor::Program,
        )
        .unwrap();
        let Status::WaitingYou { run, .. } = self.status(job) else {
            panic!("應該停下等你");
        };
        (job, run)
    }

    /// 做事那支結束、按了重試：回新的那次執行。
    fn retry(&self, job: JobId, run: u64) -> u64 {
        self.sys.w().alive.remove(&self.worker(job, run));
        let reason = "做完了".to_string();
        send(&self.h, job, Event::Failed { run, reason }, Actor::Program).unwrap();
        let Status::WaitingYou { run, .. } = self.status(job) else {
            panic!("應該停下等你");
        };
        send(&self.h, job, Event::Retry { run }, Actor::Program).unwrap();
        self.running(job).1
    }

    pub(crate) fn sql(&self, sql: &str) {
        Connection::open(&self.db)
            .unwrap()
            .execute(sql, [])
            .unwrap();
    }

    pub(crate) fn rows(&self, job: JobId, run: u64) -> Vec<StallCheck> {
        Reader::open(&self.db)
            .unwrap()
            .stall_checks(job, run)
            .unwrap()
    }

    pub(crate) fn worker(&self, job: JobId, run: u64) -> String {
        self.watcher.names().unit(job, run)
    }

    /// 巡查紀錄裡看有沒有卡住那幾行（這一輪的）。
    fn notes(&self) -> Vec<String> {
        (self.watcher.last().checked.iter())
            .filter(|l| l.starts_with("看有沒有卡住"))
            .cloned()
            .collect()
    }

    /// 直接寫一列「看有沒有卡住」走到 `state`（演之前看過的、正在看的）。看完的判「沒卡住」；
    /// 沒看成的演排不到（不算那件的錯）：兩種都不動手，工作照跑。
    pub(crate) fn put(&self, key: Key, state: State) {
        assert!(
            self.h
                .stall(StallWrite::Queue {
                    key,
                    now: self.t,
                    detail: None
                })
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
            no_fault: state == State::GaveUp,
            now: self.t,
        };
        assert!(self.h.stall(set(State::Running)).unwrap());
        if state != State::Running {
            assert!(self.h.stall(set(state)).unwrap());
        }
    }
}

pub(crate) fn long_key(job: JobId, run: u64, k: Millis) -> Key {
    Key {
        job,
        run,
        ring: Ring::Long,
        mark: k,
    }
}

pub(crate) fn quiet_key(job: JobId, run: u64, mark: Millis) -> Key {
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
    // 兩支查原因占滿位置：這一列一直是 todo，不派（派出去那一次會多寫一次）。
    let _ = (r.stop_one(), r.stop_one());
    r.until("查原因沒派", |r| {
        Reader::open(&r.db).unwrap().running_lookers().unwrap() == 2
    });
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
    let again = StallWrite::Queue {
        key,
        now: r.t,
        detail: None,
    };
    assert!(!r.h.stall(again).unwrap());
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
    // 前 3 列「照答案：不打斷」各一行；滿 3 次那行只寫一次。
    let capped = notes.iter().filter(|n| n.contains("滿 3 次不派")).count();
    assert_eq!(capped, 1, "{notes:?}");
}

/// 兩種查的 AI 合起來同時最多 2 支：看卡住的已經有 2 支在看，停下的那件查原因等著；剩 1 支時照派。
#[test]
fn stall_lookers_take_checkup_places() {
    let mut r = rig("places");
    let (a, arun) = r.handed(AI1);
    let (b, brun) = r.handed(AI1);
    r.looking(quiet_key(a, arun, 1));
    r.looking(quiet_key(b, brun, 1));
    let (stopped, stop) = r.stop_one();
    let checkup = |r: &Rig| {
        let c = Reader::open(&r.db).unwrap().checkup(stopped, stop).unwrap();
        c.expect("沒排查原因").state
    };
    for _ in 0..10 {
        r.tick_after(SEC);
    }
    assert!(!foreman::worker::watch::check_dir(&r.runs, stopped).exists());
    assert_eq!(
        checkup(&r),
        foreman::store::checkup::State::Todo,
        "兩支看卡住的在看，查原因還擠進去"
    );

    r.sql(&format!(
        "UPDATE stall_checks SET state = 'done', look = 'fine' WHERE job_id = {a} AND run = {arun}"
    ));
    r.until("有空位了還不派", |r| {
        checkup(r) == foreman::store::checkup::State::Running
    });
}

/// 滿 15 分鐘沒動作：整理紀錄在另一條執行緒（整理很慢時巡查照樣每輪轉、還不派），整理好起查的 AI，跟做事那支同時在；
/// 在看的不被第 4 步收掉；答案存成看完、資料夾刪掉。第 2 次看時那包帶著第 1 次的判斷。
#[test]
fn a_quiet_ai_is_looked_at_beside_it() {
    let mut r = rig("look");
    r.cfg.stalls.as_mut().unwrap().gather = slow;
    r.cfg.quota_pause = true;
    r.restart();
    let (job, run) = r.handed(AI1);
    let key = quiet_key(job, run, r.t);
    r.quiet(&[(job, run)], 15 * MIN, None);
    r.ticks(&[(job, run)], 3, None);
    assert_eq!(r.state(key), State::Todo, "整理還沒好就派了");
    GO.store(true, Ordering::SeqCst);
    r.until("整理好了還不派", |r| r.state(key) == State::Running);
    let order = read_order(&stall_dir(&r.runs, &key)).unwrap().unwrap();
    assert!(order.quota_pause, "查的 AI 的派工單沒開撞額度開關");
    r.ticks(&[(job, run)], 3, None);
    {
        let w = r.sys.w();
        assert!(w.alive.contains(&r.worker(job, run)), "做事那支不見了");
        assert!(w.alive.contains(&r.unit(key)), "查的沒起：{:?}", w.starts);
        assert!(w.stops.is_empty(), "請走了：{:?}", w.stops);
    }

    // 判「沒卡住」：不動手，同一次執行接著做，才看得到第 2 次（判卡住的動手在 stall_act_flow）。
    r.answer(key, json!({"kind": "passed"}), "判斷：沒卡住\n再等等");
    r.tick_after(SEC);
    let c = r.rows(job, run).remove(0);
    assert_eq!(
        (c.state, c.look, c.found.as_deref(), c.advice.as_deref()),
        (
            State::Done,
            Some(Look::Fine),
            Some("在等鎖"),
            Some("再等等")
        )
    );
    assert!(
        r.notes().iter().any(|n| n.contains("→ 看完")),
        "{:?}",
        r.notes()
    );
    assert!(!stall_dir(&r.runs, &key).exists(), "資料夾沒刪");

    let moved = r.t;
    r.quiet(&[(job, run)], 15 * MIN, Some(moved));
    let second = quiet_key(job, run, moved);
    r.until("第 2 次沒派", |r| r.state(second) == State::Running);
    let before =
        std::fs::read_to_string(stall_dir(&r.runs, &second).join("pack/before.txt")).unwrap();
    assert!(
        before.contains("判斷：沒卡住") && before.contains("在等鎖"),
        "{before}"
    );
}

/// 做事那支結束、按了重試：新的一次照樣起得來（看卡住的不算這件的工人），看卡住的被請走、記不用看了、晚到的答案不存。
/// 起看卡住的時系統回錯：記沒看成、不派第二次、停下等你，按重試後也不擋做事那支下一次起（不記成這件工作「起的時候回錯」）。
#[test]
fn a_failed_looker_stops_the_job_but_never_blocks_the_worker() {
    let mut r = rig("beside");
    let (job, run) = r.handed(AI1);
    let key = quiet_key(job, run, r.t);
    r.quiet(&[(job, run)], 15 * MIN, None);
    r.until("沒派", |r| r.state(key) == State::Running);
    let new = r.retry(job, run);
    assert_eq!(
        r.start(job, new),
        foreman::engine::Dispatch::Done,
        "看卡住的擋住做事那支"
    );
    r.tick_after(SEC);
    assert_eq!(r.state(key), State::Skipped);
    assert!(r.sys.w().stops.contains(&r.unit(key)), "查的沒被請走");
    r.answer(key, json!({"kind": "passed"}), "判斷：卡住了\n停掉重做");
    r.tick_after(SEC);
    assert_eq!(r.rows(job, run)[0].look, None, "晚到的答案存了");

    r.sql(&format!(
        "UPDATE effects SET done_at = {} WHERE job_id = {job} AND done_at IS NULL",
        r.t
    ));
    r.sys.w().fail_stall = true;
    let key = quiet_key(job, new, r.t);
    r.quiet(&[(job, new)], 15 * MIN, None);
    r.until("起不來沒記", |r| r.state(key) == State::GaveUp);
    let c = r.rows(job, new).remove(0);
    assert!(c.why.as_deref().unwrap_or("").contains("系統回錯"), "{c:?}");
    r.ticks(&[(job, new)], 3, None);
    assert_eq!(r.rows(job, new).len(), 1, "派了第二次");
    // 看的 AI 沒看成會停下等你；按重試後做事那支照樣起得來。
    let Status::WaitingYou { run: stopped, .. } = r.status(job) else {
        panic!("沒看成應該停下等你");
    };
    r.sys.w().alive.remove(&r.worker(job, new));
    send(&r.h, job, Event::Retry { run: stopped }, Actor::Program).unwrap();
    let third = r.running(job).1;
    let got = r.start(job, third);
    assert_eq!(
        got,
        foreman::engine::Dispatch::Done,
        "看卡住的回錯擋住做事那支"
    );
}

/// 兩支查停下原因在查：看卡住的等，30 輪裡不寫資料檔、不發通知、不建資料夾；一支查原因的工人不見了（讓出位置）就派。
#[test]
fn checkups_hold_stall_lookers_back() {
    let mut r = rig("held");
    let (job, run) = r.handed(AI1);
    let key = quiet_key(job, run, r.t);
    r.quiet(&[(job, run)], 10 * MIN, None);
    let stopped: Vec<(JobId, u64)> = (0..2).map(|_| r.stop_one()).collect();
    r.until("查原因沒派", |r| {
        Reader::open(&r.db).unwrap().running_lookers().unwrap() == 2
    });
    r.quiet(&[(job, run)], 5 * MIN, None);
    let changes = r.h.subscribe().unwrap();
    r.ticks(&[(job, run)], 30, None);
    assert_eq!(r.state(key), State::Todo, "滿位還派");
    assert!(!stall_dir(&r.runs, &key).exists(), "滿位還建資料夾");
    let pages = changes
        .try_iter()
        .filter(|c| matches!(c, Changed::Page))
        .count();
    assert_eq!(pages, 0, "滿位時每輪寫資料檔");
    let gone = r.watcher.names().check_unit(stopped[0].0);
    r.sys.w().alive.remove(&gone);
    r.until("有空位了還不派", |r| r.state(key) == State::Running);
}

/// 同一次執行已有一列在看：另一列等，排了 30 分鐘還沒派出去就放手。派之前又有新動作：記不用看了。
#[test]
fn one_look_per_run_and_the_rest_waits_or_lapses() {
    let mut r = rig("one");
    r.cfg.stalls.as_mut().unwrap().limit = Duration::from_secs(3 * 60 * 60);
    r.restart();
    let (job, run) = r.handed(AI1);
    r.looking(quiet_key(job, run, 1));
    let key = quiet_key(job, run, r.t);
    r.quiet(&[(job, run)], 15 * MIN, None);
    r.ticks(&[(job, run)], 3, None);
    assert_eq!(r.state(key), State::Todo, "同一次看兩列");
    assert!(!stall_dir(&r.runs, &key).exists());
    r.quiet(&[(job, run)], 30 * MIN, None);
    let c = r.rows(job, run).into_iter().find(|c| c.key == key).unwrap();
    assert_eq!(c.state, State::GaveUp);
    assert!(c.why.unwrap().contains("排了 30 分鐘"));

    let (other, orun) = r.handed(AI1);
    let key = quiet_key(other, orun, r.t);
    r.quiet(&[(other, orun)], 15 * MIN, None);
    let moved = r.t;
    r.ticks(&[(other, orun)], 2, Some(moved));
    let c = r.rows(other, orun).remove(0);
    assert_eq!((c.key, c.state), (key, State::Skipped));
    assert_eq!(c.why.as_deref(), Some("派之前已經有新動作"));
    assert!(!r.sys.w().starts.contains(&r.unit(key)), "有新動作還派");
}

/// 查的 AI 各種沒看成：都記沒看成、附原因，走到最後，不會一直停在正在看。
#[test]
fn every_failed_look_is_recorded() {
    let mut r = rig("fail");
    // 結果種類：null 是不寫結果檔，字串是結果檔裡就是這段字。
    let cases: [(&str, Value, &str); 6] = [
        (
            "出錯",
            json!({"kind": "broken", "reason": "當掉"}),
            "沒做完：當掉",
        ),
        (
            "說沒看完",
            json!({"kind": "failed", "reason": "看不完"}),
            "它說沒查完",
        ),
        ("反問", json!({"kind": "asking"}), "它反問了問題"),
        ("判斷讀不懂", json!({"kind": "passed"}), "看不懂它的判斷"),
        ("結果讀不懂", json!("{"), "讀不懂"),
        ("工人不見了", Value::Null, "沒交結果就不在了"),
    ];
    let mut keys = Vec::new();
    for (what, outcome, _) in &cases {
        let (job, run) = r.handed(AI1);
        let key = quiet_key(job, run, 1);
        r.looking(key);
        match outcome {
            Value::Null => drop(r.sys.w().alive.remove(&r.unit(key))),
            Value::String(text) => {
                let dir = stall_dir(&r.runs, &key);
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join(RESULT_FILE), text).unwrap();
            }
            _ => r.answer(key, outcome.clone(), "判斷：也許\n再看看"),
        }
        keys.push((*what, key));
    }
    r.tick_after(SEC);
    for ((what, key), (.., want)) in keys.iter().zip(&cases) {
        let c = r.rows(key.job, key.run).remove(0);
        assert_eq!(c.state, State::GaveUp, "{what}");
        assert!(
            c.why.as_deref().unwrap_or("").contains(want),
            "{what}：{c:?}"
        );
    }

    let (job, run) = r.handed(AI1);
    let key = quiet_key(job, run, r.t);
    r.looking(key);
    r.quiet(&[(job, run)], 20 * MIN, Some(r.t));
    let c = r.rows(job, run).remove(0);
    assert!(c.why.unwrap().contains("看超過 20 分鐘"));
    assert!(r.sys.w().stops.contains(&r.unit(key)), "看太久沒收掉");
}

/// 整理紀錄出錯：記沒看成，不派查的 AI。
#[test]
fn a_gather_error_gives_up() {
    let mut r = rig("gather");
    r.cfg.stalls.as_mut().unwrap().gather = |_, _, _, _, _| Err("壞了".to_string());
    r.restart();
    let (job, run) = r.handed(AI1);
    let key = quiet_key(job, run, r.t);
    r.quiet(&[(job, run)], 15 * MIN, None);
    r.until("整理出錯沒記", |r| r.state(key) == State::GaveUp);
    let c = r.rows(job, run).remove(0);
    assert_eq!(c.why.as_deref(), Some("紀錄整理不出來：壞了"));
    assert!(!r.sys.w().starts.contains(&r.unit(key)));
}

/// 撞額度：工人當場收掉 AI、交結果，那次執行就結束了，之後再安靜多久都不排。
#[test]
fn a_quota_hit_is_not_a_stall() {
    let mut r = rig("quota");
    let (job, run) = r.handed(AI1);
    let f: Finish = serde_json::from_value(json!({
        "format": FORMAT, "run": run, "outcome": {"kind": "quota_hit"},
    }))
    .unwrap();
    write_finish(&run_dir(&r.runs, job, run), &f).unwrap();
    r.quiet(&[], 20 * MIN, None);
    assert!(r.rows(job, run).is_empty(), "撞額度那次也排了");
}

/// 等別列看完的那段時間剛好湊滿 3 次：還沒派的那列改記滿 3 次，不派。
#[test]
fn a_waiting_row_is_capped_when_the_third_look_ends() {
    let mut r = rig("capwait");
    let (job, run) = r.handed(AI1);
    for mark in 1..=2 {
        r.put(quiet_key(job, run, mark), State::Done);
    }
    let third = quiet_key(job, run, 3);
    r.looking(third);
    let key = quiet_key(job, run, r.t);
    r.quiet(&[(job, run)], 15 * MIN, None);
    assert_eq!(r.state(key), State::Todo);
    r.answer(third, json!({"kind": "passed"}), "判斷：沒卡住\n不用管");
    r.ticks(&[(job, run)], 2, None);
    assert_eq!((r.state(third), r.state(key)), (State::Done, State::Capped));
    assert!(!r.sys.w().starts.contains(&r.unit(key)), "湊滿 3 次還派");
}

/// 查的 AI 撞額度：照平常 AI 格子停帳號（做事那支卡著時不會替你停），這一列記沒看成「撞到額度」、不重派。
#[test]
fn a_looker_quota_hit_stops_the_account() {
    let mut r = rig("lquota");
    r.cfg.quota_pause = true;
    r.restart();
    let (job, run) = r.handed(AI1);
    let key = quiet_key(job, run, 1);
    r.looking(key);
    let f: Finish = serde_json::from_value(json!({
        "format": FORMAT, "run": run, "outcome": {"kind": "quota_hit"}, "account": "a@example.com",
        "quota": {"status": "rejected", "resets_at": r.t + 20 * MIN, "raw": "測試：用量上限"},
    }))
    .unwrap();
    let dir = stall_dir(&r.runs, &key);
    std::fs::create_dir_all(&dir).unwrap();
    write_finish(&dir, &f).unwrap();
    r.tick_after(SEC);
    let c = r.rows(job, run).remove(0);
    assert_eq!(c.state, State::GaveUp);
    assert!(c.why.as_deref().unwrap_or("").contains("撞到額度"), "{c:?}");
    let accounts = Reader::open(&r.db).unwrap().accounts().unwrap();
    let stopped = (accounts.iter()).any(|a| a.account == "a@example.com" && a.stopped.is_some());
    assert!(stopped, "撞額度帳號沒停：{accounts:?}");
}

/// 真的看完一次之後，你看得到：`job show` 的歷史有「看卡住」那筆（判斷、查到的、建議），網頁點開那件的摘要有「另一個 AI」那欄。
/// 判「沒卡住」：判「卡住了」會停掉換下一次執行重做，網頁那欄只畫現在這次執行，就看不到了。
#[test]
fn a_finished_look_shows_in_job_show_and_the_panel() {
    let mut r = rig("shown");
    let (job, run) = r.handed(AI1);
    let key = quiet_key(job, run, r.t);
    r.quiet(&[(job, run)], 15 * MIN, None);
    r.until("沒派", |r| r.state(key) == State::Running);
    r.answer(key, json!({"kind": "passed"}), "判斷：沒卡住\n不用動它");
    r.tick_after(SEC);
    assert_eq!(r.state(key), State::Done);

    let o = std::process::Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args([
            "job",
            "show",
            &job.to_string(),
            "--db",
            r.db.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{out}{}",
        String::from_utf8_lossy(&o.stderr)
    );
    for want in [
        "「看卡住」是另一個 AI 看這一步有沒有卡住",
        "看卡住  ",
        "另一個 AI 看有沒有卡住：15 分",
        "判斷：沒卡住（這是它的看法）",
        "查到：在等鎖",
        "建議：不用動它",
    ] {
        assert!(out.contains(want), "job show 少了「{want}」：\n{out}");
    }

    let reader = Reader::open(&r.db).unwrap();
    let reply =
        foreman::web::data::panel(&reader, foreman::web::source::Ask::Job(job), r.t).unwrap();
    let s = &reply["panel"]["stall"];
    assert_eq!(
        (
            &s["state"],
            &s["look"],
            &s["found"],
            &s["advice"],
            &s["looked"]
        ),
        (
            &json!("seen"),
            &json!("fine"),
            &json!("在等鎖"),
            &json!("不用動它"),
            &json!(1)
        ),
        "{s}"
    );
}

/// 一種重複：出現 `times` 次，第一次在 `first`、最近一次在 `last`。
fn kind(times: u32, first: Millis, last: Millis, action: &str) -> Repeat {
    Repeat {
        times,
        first_at: first,
        last_at: last,
        action: action.to_string(),
        result: "flock: failed to get lock".to_string(),
    }
}

fn repeat_key(job: JobId, run: u64, mark: Millis) -> Key {
    Key {
        job,
        run,
        ring: Ring::Repeat,
        mark,
    }
}

/// 派查的 AI 時帶過去的那句（整行比，改了寫法要重考查的 AI）。
fn detail_of(times: u32, last: Millis, action: &str) -> String {
    let clock = format!(
        "{}:{:02}",
        foreman::taipei::date_clock(last),
        last.div_euclid(1_000).rem_euclid(60)
    );
    format!(
        "同一個動作、同樣的結果出現了 {times} 次，最近一次在 {clock}。動作：{action}。回來的開頭：「flock: failed to get lock」"
    )
}

/// 同一個動作同樣的結果：5 次不排、滿 6 次排一列（第幾回＝第一次回來的時刻、帶細節），7、8 次不再排；
/// 另一種之後也滿 6 次（比前一種少）照樣再排一列；控制程式重開後不重排。
#[test]
fn six_repeats_queue_one_row_per_kind() {
    let mut r = rig("repeat");
    let (job, run) = r.handed(AI1);
    // 兩支查原因占滿位置：排了的列一直是 todo，只看排不排。
    let _ = (r.stop_one(), r.stop_one());
    let (first, lock) = (r.t + SEC, "Bash flock -w 600 /tmp/x.lock make");
    r.reps
        .insert((job, run), vec![kind(5, first, r.t + 2 * SEC, lock)]);
    r.ticks(&[(job, run)], 3, Some(r.t));
    assert!(r.rows(job, run).is_empty(), "5 次就排了");

    let last = r.t;
    r.reps.insert((job, run), vec![kind(6, first, last, lock)]);
    r.ticks(&[(job, run)], 1, Some(r.t));
    let rows = r.rows(job, run);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (rows[0].key, rows[0].state),
        (repeat_key(job, run, first), State::Todo)
    );
    assert_eq!(
        rows[0].detail.as_deref(),
        Some(detail_of(6, last, lock).as_str())
    );

    for times in [7, 8] {
        r.reps
            .insert((job, run), vec![kind(times, first, r.t, lock)]);
        r.ticks(&[(job, run)], 2, Some(r.t));
    }
    assert_eq!(r.rows(job, run).len(), 1, "7、8 次又排了");

    let (second, read) = (r.t, "Read /tmp/shot.png");
    r.reps.insert(
        (job, run),
        vec![kind(8, first, r.t, lock), kind(6, second, r.t, read)],
    );
    r.ticks(&[(job, run)], 1, Some(r.t));
    let keys: Vec<Key> = r.rows(job, run).iter().map(|c| c.key).collect();
    assert_eq!(
        keys,
        [repeat_key(job, run, first), repeat_key(job, run, second)]
    );

    r.restart();
    let changes = r.h.subscribe().unwrap();
    r.ticks(&[(job, run)], 2, Some(r.t));
    assert_eq!(r.rows(job, run).len(), 2, "重開後重排了");
    assert_eq!(changes.try_iter().count(), 0, "重開後重寫了");
}

/// 重複那種排了之後，做事的 AI 一直有新動作照樣派出去、帶著細節，走到看完（拿掉「只有安靜那種看有沒有被打斷」這裡紅）。
#[test]
fn a_repeat_row_is_sent_while_the_ai_keeps_moving() {
    let mut r = rig("repeat-send");
    let (job, run) = r.handed(AI1);
    // 第一次回來在 10 秒前；之後每份回報的最後一次有動作都是當下，比第幾回新。
    let (first, action) = (r.t - 10 * SEC, "Bash cargo test");
    let last = r.t - 6 * SEC;
    r.reps
        .insert((job, run), vec![kind(6, first, last, action)]);
    let key = repeat_key(job, run, first);
    let end = Instant::now() + Duration::from_secs(5);
    while r.rows(job, run).iter().all(|c| c.state != State::Running) {
        // 秒數只防卡死：等另一條執行緒把紀錄整理完。
        assert!(
            Instant::now() < end,
            "重複那列沒派出去：{:?}",
            r.rows(job, run)
        );
        std::thread::sleep(Duration::from_millis(20));
        r.ticks(&[(job, run)], 1, Some(r.t));
    }
    assert_eq!(r.state(key), State::Running);
    let why = std::fs::read_to_string(stall_dir(&r.runs, &key).join("pack/why.txt")).unwrap();
    assert_eq!(why, format!("{}\n{first}", detail_of(6, last, action)));
    r.answer(key, json!({"kind": "passed"}), "判斷：卡住了\n停掉重做");
    r.tick_after(SEC);
    assert_eq!(r.state(key), State::Done);
}

/// 重複那列還沒派出去、那次執行就結束了：記不用看了。15 分鐘那種已經看完 3 次，重複再響記滿 3 次、不派。
#[test]
fn a_repeat_row_ends_with_the_run_and_counts_toward_three() {
    let mut r = rig("repeat-end");
    let (job, run) = r.handed(AI1);
    let _ = (r.stop_one(), r.stop_one());
    let first = r.t + SEC;
    r.reps
        .insert((job, run), vec![kind(6, first, first, "Bash ls")]);
    r.ticks(&[(job, run)], 1, Some(r.t));
    let key = repeat_key(job, run, first);
    assert_eq!(r.state(key), State::Todo);
    let _ = r.retry(job, run);
    r.tick_after(SEC);
    assert_eq!(r.state(key), State::Skipped);

    let (job, run) = r.handed(AI1);
    for mark in 1..=3 {
        r.put(quiet_key(job, run, mark), State::Done);
    }
    let first = r.t + SEC;
    r.reps
        .insert((job, run), vec![kind(6, first, first, "Bash ls")]);
    r.ticks(&[(job, run)], 1, Some(r.t));
    assert_eq!(r.state(repeat_key(job, run, first)), State::Capped);
}

/// 一直有新動作、做滿 90 分鐘：排一列第 1 回、帶「這一格做滿 90 分鐘」，照樣派出去（不當成安靜被打斷），
/// 帶給查的 AI 的起算時刻是交給工人那刻。判沒卡住不打斷，做滿 180 分鐘排第 2 回、那包帶著第 1 回的判斷。
/// 把 `stall_round.rs` 的 `interrupted` 裡做滿幾分鐘那種改成跟安靜一樣，這裡派不出去而紅。
#[test]
fn a_long_row_is_sent_while_the_ai_keeps_moving() {
    let mut r = rig("long-send");
    let (job, run) = r.handed(AI1);
    let handed = r.t;
    r.busy(&[(job, run)], LONG_MIN * MIN - SEC);
    assert!(
        r.rows(job, run).is_empty(),
        "不到 90 分鐘就排了：{:?}",
        r.rows(job, run)
    );
    r.busy(&[(job, run)], SEC);
    let key = long_key(job, run, 1);
    let sent = |r: &Rig, key: Key| {
        r.rows(key.job, key.run)
            .iter()
            .any(|c| c.key == key && c.state == State::Running)
    };
    let end = Instant::now() + Duration::from_secs(5);
    while !sent(&r, key) {
        // 秒數只防卡死：等另一條執行緒把紀錄整理完。
        assert!(
            Instant::now() < end,
            "做滿 90 分鐘那列沒派出去：{:?}",
            r.rows(job, run)
        );
        std::thread::sleep(Duration::from_millis(20));
        r.busy(&[(job, run)], SEC);
    }
    let rows = r.rows(job, run);
    assert!(
        rows.iter().all(|c| c.key.ring == Ring::Long),
        "一直在動還排了別種：{rows:?}"
    );
    assert_eq!(rows[0].detail.as_deref(), Some("這一格做滿 90 分鐘"));
    let why = std::fs::read_to_string(stall_dir(&r.runs, &key).join("pack/why.txt")).unwrap();
    assert_eq!(why, format!("這一格做滿 90 分鐘\n{handed}"));

    r.answer(key, json!({"kind": "passed"}), "判斷：沒卡住\n再等等");
    r.busy(&[(job, run)], SEC);
    assert_eq!(r.state(key), State::Done);
    assert_eq!(r.running(job).1, run, "判沒卡住卻打斷了");

    r.busy(&[(job, run)], handed + 2 * LONG_MIN * MIN - r.t);
    let second = long_key(job, run, 2);
    let end = Instant::now() + Duration::from_secs(5);
    while !sent(&r, second) {
        // 秒數只防卡死：等另一條執行緒把紀錄整理完。
        assert!(
            Instant::now() < end,
            "做滿 180 分鐘那列沒派出去：{:?}",
            r.rows(job, run)
        );
        std::thread::sleep(Duration::from_millis(20));
        r.busy(&[(job, run)], SEC);
    }
    let why = std::fs::read_to_string(stall_dir(&r.runs, &second).join("pack/why.txt")).unwrap();
    assert!(why.starts_with(&long_words(2)), "{why}");
    let before =
        std::fs::read_to_string(stall_dir(&r.runs, &second).join("pack/before.txt")).unwrap();
    assert!(
        before.contains("這一格做滿 90 分鐘") && before.contains("判斷：沒卡住"),
        "{before}"
    );
    assert_eq!(r.running(job).1, run);
}
