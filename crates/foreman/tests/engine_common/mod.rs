//! 巡查那幾支測試共用的：幾份步驟表、記下交了什麼的假 hand、「死掉」開關與包了它的資料檔與外界、
//! 會自己交回結果的假工人、一直巡到全部結束的小工具、寫入與巡查讀同一個值的假時鐘。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use super::store_common::{NOW, snapshot_of};
use foreman::engine::outside::{AppendLog, Outside};
use foreman::engine::{Dispatch, Engine, Hand, Report, Store};
use foreman::store::read::Reader;
use foreman::store::writer::{Clock, Handle};
use foreman::store::{
    Act, Actor, Applied, By, EffectId, JobId, Millis, MoveAct, NewJob, OpenChildren, Opened,
    Opening, Read, StoreError,
};
use foreman::store::{
    HeldDone, HeldWrite, LeftoverDone, LeftoverWrite, QuestionDone, QuestionWrite, UpgradeDone,
    UpgradeWrite,
};
use foreman_core::criteria::Report as AiReport;
use foreman_core::decide::{Event, Refusal, Status};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

/// 一直巡到全部結束，最多巡幾輪；超過就紅。上限只是為了卡住時停得下來、印出卡在哪，不是等待時間：
/// 這裡的表最長五格，乾淨跑一次 5 輪就結束，200 留了幾十倍餘裕。表加到上百格時再調。
pub const MAX_ROUNDS: i64 = 200;

/// 兩格都是假的對外動作。
pub const PROG2: &str = r#"title = "兩格程式"
name = "prog2"
format = 1

[[step]]
id = "a"
kind = "program"
action = "fake-external"

[[step]]
id = "b"
kind = "program"
action = "fake-external"
"#;

/// 程式格子 → 關卡（退回到程式格子）。
pub const PROG_GATE: &str = r#"title = "程式加關卡"
name = "prog-gate"
format = 1

[[step]]
id = "p"
kind = "program"
action = "fake-external"

[[step]]
id = "ok"
kind = "gate"
title = "核准"
reject_to = "p"
"#;

/// 一格 AI。
pub const AI1: &str = r#"title = "一格 AI"
name = "ai1"
format = 1

[[step]]
id = "x"
kind = "ai"
prompt = "p/a.md"
"#;

/// 一格 `run-checks` 的表。原本用來演「還沒有程式的動作」；動作都有程式之後借來當「另一份表」（讀不回來那支）與背景做的程式格子（時限那支，後面自己接 `timeout_min`）。
pub const NO_CODE1: &str = r#"title = "還沒有程式的動作"
name = "no-code1"
format = 1

[[step]]
id = "m"
kind = "program"
action = "run-checks"
"#;

/// 砍掉重開那支用的五格：程式、AI、程式、程式、AI。
pub const CRASH5: &str = r#"title = "五格"
name = "crash5"
format = 1

[[step]]
id = "p1"
kind = "program"
action = "fake-external"

[[step]]
id = "a1"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "p2"
kind = "program"
action = "fake-external"

[[step]]
id = "p3"
kind = "program"
action = "fake-external"

[[step]]
id = "a2"
kind = "ai"
prompt = "p/a.md"
"#;

/// 五格再多一格背景做的程式格子（`fake-wait`，動作名單標 `background`）：巡查把它交給 hand，跟 AI 格子同一條路。
pub const CRASH6: &str = r#"title = "六格"
name = "crash6"
format = 1

[[step]]
id = "p1"
kind = "program"
action = "fake-external"

[[step]]
id = "a1"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "w"
kind = "program"
action = "fake-wait"

[[step]]
id = "p2"
kind = "program"
action = "fake-external"

[[step]]
id = "p3"
kind = "program"
action = "fake-external"

[[step]]
id = "a2"
kind = "ai"
prompt = "p/a.md"
"#;

/// 一格 AI，寫了時限 1 分鐘。
pub const AI1_LIMIT: &str = r#"title = "一格 AI，有時限"
name = "ai1-limit"
format = 1

[[step]]
id = "x"
kind = "ai"
prompt = "p/a.md"
timeout_min = 1
"#;

/// 一格假的對外動作，寫了時限 1 分鐘。
pub const PROG1_LIMIT: &str = r#"title = "一格程式，有時限"
name = "prog1-limit"
format = 1

[[step]]
id = "p"
kind = "program"
action = "fake-external"
timeout_min = 1
"#;

/// 測試能調的共用假時鐘：寫入的執行緒（`clock()`）與巡查（`now()`）讀同一個值，才寫得出「差一毫秒」。
#[derive(Clone)]
pub struct FakeClock(Arc<AtomicI64>);

impl FakeClock {
    pub fn new(at: Millis) -> FakeClock {
        FakeClock(Arc::new(AtomicI64::new(at)))
    }
    pub fn set(&self, at: Millis) {
        self.0.store(at, Ordering::SeqCst);
    }
    pub fn now(&self) -> Millis {
        self.0.load(Ordering::SeqCst)
    }
    /// 給寫入的執行緒用的時鐘。
    pub fn clock(&self) -> Clock {
        let c = self.0.clone();
        Box::new(move || c.load(Ordering::SeqCst))
    }
}

/// 照 `table` 走、開出來就在本週並開始走的一件工作。
pub fn started(table: &str, title: &str) -> NewJob {
    NewJob {
        stream: None,
        project: "foreman".to_string(),
        title: title.to_string(),
        snapshot: snapshot_of(table, "做一件事"),
        given: BTreeMap::new(),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        by: By::Program,
        opening: Opening::StartNow,
        brief: Default::default(),
    }
}

/// 第 `round` 輪巡查的時間。
pub fn at(round: i64) -> Millis {
    NOW + 1_000_000 + round * 1_000
}

/// 放子工作步驟表的資料夾（巡查啟動時給的）；不一定有建。
pub fn tables_dir(db: &Path) -> PathBuf {
    db.with_file_name("tables")
}

/// 流水帳的檔放哪。
pub fn log_path(db: &Path) -> PathBuf {
    db.with_file_name("outside.log")
}

pub fn log_keys(db: &Path) -> Vec<String> {
    AppendLog::new(log_path(db)).keys().unwrap()
}

/// 每把鑰匙出現幾次。
pub fn key_counts(db: &Path) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for k in log_keys(db) {
        *counts.entry(k).or_insert(0) += 1;
    }
    counts
}

pub fn status(db: &Path, job: JobId) -> Status {
    match Reader::open(db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(r) => r.row.job.status,
        Read::Unreadable(u) => panic!("工作 {job} 讀不出來：{}", u.error),
    }
}

/// 還沒做完的要做的事，一筆一句。
pub fn open_effects(db: &Path) -> Vec<String> {
    Reader::open(db)
        .unwrap()
        .open_effects()
        .unwrap()
        .into_iter()
        .map(|r| format!("#{} 工作 {}：{:?}", r.id, r.job, r.effect))
        .collect()
}

/// 全部結束：每件都做完或停下等你，而且沒有沒做完的要做的事。
/// （只看清單空了不夠：叫 AI 做的那筆交出去就標做完，結果晚一輪才回來。）
pub fn settled(db: &Path, jobs: &[JobId]) -> bool {
    jobs.iter().all(|j| {
        matches!(
            status(db, *j),
            Status::Done | Status::WaitingYou { .. } | Status::Cancelled
        )
    }) && open_effects(db).is_empty()
}

/// 從第 `from` 輪起一直巡到全部結束，回巡了幾輪；超過 `MAX_ROUNDS` 就紅，印卡在哪一件、哪一格、還有哪幾筆沒做完。
pub fn settle<S: Store, H: Hand, O: Outside>(
    engine: &mut Engine<S, H, O>,
    db: &Path,
    jobs: &[JobId],
    from: i64,
) -> i64 {
    for n in 0..MAX_ROUNDS {
        if settled(db, jobs) {
            return n;
        }
        engine.tick(at(from + n)).unwrap();
    }
    let stuck: Vec<String> = jobs
        .iter()
        .map(|j| format!("工作 {j}：{:?}", status(db, *j)))
        .collect();
    panic!(
        "巡了 {MAX_ROUNDS} 輪還沒結束。{stuck:?}；沒做完的要做的事：{:?}",
        open_effects(db)
    );
}

/// 記下交了什麼的假 hand。`answers` 依序回給 `start`，用完之後一律回「做完了」。
/// `delay`：`start`、`stop` 每次睡這麼久（扮演系統服務慢；測試留一份，兩輪之間改得到）。
/// `never`：這幾件工作的 `start` 一律回「還不行」（一直起不來的工人）。
#[derive(Default)]
pub struct ScriptHand {
    pub answers: VecDeque<Dispatch>,
    pub starts: Vec<(JobId, usize, u64, u32)>,
    pub stops: Vec<(JobId, u64)>,
    pub ticks: u32,
    pub delay: Rc<std::cell::Cell<std::time::Duration>>,
    pub never: BTreeSet<JobId>,
}

impl Hand for ScriptHand {
    fn start(&mut self, _: Millis, job: JobId, step: usize, run: u64, entry: u32) -> Dispatch {
        std::thread::sleep(self.delay.get());
        self.starts.push((job, step, run, entry));
        if self.never.contains(&job) {
            return Dispatch::NotYet;
        }
        self.answers.pop_front().unwrap_or(Dispatch::Done)
    }
    fn stop(&mut self, _: Millis, job: JobId, run: u64) -> Dispatch {
        std::thread::sleep(self.delay.get());
        self.stops.push((job, run));
        Dispatch::Done
    }
    fn tick(&mut self, _: Millis) {
        self.ticks += 1;
    }
}

/// 交界：前三種給 `engine_crash`，後三種給 `engine_children`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Point {
    /// 要做的事記了、還沒做：`Outside::done` 被叫之前。
    BeforeCheck,
    /// 外面做了、資料檔還沒記：`Outside::record` 寫進去之後。
    AfterRecord,
    /// 資料檔記了結果、還沒標做完：`Store::apply` 寫進去之後（假工人交回結果也算）。
    AfterApply,
    /// 要開子工作、還沒送給資料檔：`Store::open_children` 被叫、還沒寫之前。
    BeforeOpen,
    /// 資料檔開好了子工作，巡查還沒收到結果：`Store::open_children` 寫進去之後。
    AfterOpen,
    /// 放棄大工作時放掉一件子工作之後：`Store::move_job` 寫進去之後。
    AfterDrop,
    /// 改版那幾格算好、還沒送給資料檔：`Store::upgrade` 被叫、還沒寫之前。
    BeforeUpgrade,
    /// 改版那幾格寫進去了，巡查還沒收到結果：`Store::upgrade` 寫進去之後。
    AfterUpgrade,
    /// 等 10 秒的選擇到時了、還沒送：`Store::held` 被叫、還沒寫之前。
    BeforeFire,
    /// 到時送出寫進去了，巡查還沒收到結果：`Store::held` 寫進去之後。
    AfterFire,
    /// AI 問的題到期了、還沒送：`Store::question` 被叫、還沒寫之前。
    BeforeDue,
    /// 到期照預設答寫進去了，巡查還沒收到結果：`Store::question` 寫進去之後。
    AfterDue,
    /// 挑好一件剩下的事要開成工作、還沒送：`Store::leftover` 被叫、還沒寫之前。
    BeforeLeftover,
    /// 放著等的條件到了、寫進去之前與之後。
    BeforeWait,
    AfterWait,
    /// 開成工作寫進去了，巡查還沒收到結果：`Store::leftover` 寫進去之後。
    AfterLeftover,
}

pub const POINTS: [Point; 3] = [Point::BeforeCheck, Point::AfterRecord, Point::AfterApply];

/// 開子工作的兩種交界（不加進 `POINTS`：`engine_crash` 的次數寫死在 README）。
pub const CHILD_POINTS: [Point; 2] = [Point::BeforeOpen, Point::AfterOpen];

/// 「死了」的開關：第 `k` 次經過交界 `at` 時打開，之後每個動作都失敗。也數乾淨跑一次每種交界經過幾次。
#[derive(Debug, Default)]
pub struct Crash {
    pub at: Option<(Point, usize)>,
    pub passed: BTreeMap<String, usize>,
    pub dead: bool,
}

pub type Switch = Rc<RefCell<Crash>>;

impl Crash {
    pub fn armed(at: Option<(Point, usize)>) -> Switch {
        Rc::new(RefCell::new(Crash {
            at,
            ..Crash::default()
        }))
    }

    /// 經過一次交界 `p`；這一次是要死的那一次就打開開關並回 true。
    fn pass(&mut self, p: Point) -> bool {
        let n = self.passed.entry(format!("{p:?}")).or_insert(0);
        *n += 1;
        if self.at == Some((p, *n)) {
            self.dead = true;
        }
        self.dead
    }
}

fn died() -> StoreError {
    StoreError::Io("測試：程式已經死了".to_string())
}

/// 包了「死了」開關的資料檔寫入。
#[derive(Clone)]
pub struct DyingStore {
    pub inner: Handle,
    pub crash: Switch,
}

impl Store for DyingStore {
    fn open_ask(
        &self,
        job: JobId,
        table: foreman_core::snapshot::Snapshot,
    ) -> Result<Option<JobId>, StoreError> {
        if self.crash.borrow().dead {
            return Err(died());
        }
        self.inner.open_ask(job, table)
    }
    fn apply(&self, act: Act) -> Result<Applied, StoreError> {
        if self.crash.borrow().dead {
            return Err(died());
        }
        let r = self.inner.apply(act)?;
        // 寫成功了，這一次就回錯誤：做了、還沒回報就死。
        if self.crash.borrow_mut().pass(Point::AfterApply) {
            return Err(died());
        }
        Ok(r)
    }
    fn mark_done(&self, effect: EffectId) -> Result<(), StoreError> {
        if self.crash.borrow().dead {
            return Err(died());
        }
        self.inner.mark_done(effect)
    }
    fn open_children(&self, req: OpenChildren) -> Result<Opened, StoreError> {
        let dead = self.crash.borrow().dead;
        if dead || self.crash.borrow_mut().pass(Point::BeforeOpen) {
            return Err(died());
        }
        let r = self.inner.open_children(req)?;
        if self.crash.borrow_mut().pass(Point::AfterOpen) {
            return Err(died());
        }
        Ok(r)
    }
    fn upgrade(&self, w: UpgradeWrite) -> Result<UpgradeDone, StoreError> {
        let dead = self.crash.borrow().dead;
        if dead || self.crash.borrow_mut().pass(Point::BeforeUpgrade) {
            return Err(died());
        }
        let r = self.inner.upgrade(w)?;
        if self.crash.borrow_mut().pass(Point::AfterUpgrade) {
            return Err(died());
        }
        Ok(r)
    }
    fn move_job(&self, act: MoveAct) -> Result<Applied, StoreError> {
        if self.crash.borrow().dead {
            return Err(died());
        }
        let r = self.inner.move_job(act)?;
        if self.crash.borrow_mut().pass(Point::AfterDrop) {
            return Err(died());
        }
        Ok(r)
    }
    /// 死了回錯（跟寫入那支停了一樣，巡查整輪停下）；活著轉給裡面那層。
    fn flush(&self) -> Result<(), StoreError> {
        if self.crash.borrow().dead {
            return Err(died());
        }
        self.inner.flush()
    }
    /// 死了不做事。
    fn flush_soon(&self) {
        if !self.crash.borrow().dead {
            self.inner.flush_soon();
        }
    }
    fn held(&self, w: HeldWrite) -> Result<HeldDone, StoreError> {
        let dead = self.crash.borrow().dead;
        if dead || self.crash.borrow_mut().pass(Point::BeforeFire) {
            return Err(died());
        }
        let r = self.inner.held(w)?;
        if self.crash.borrow_mut().pass(Point::AfterFire) {
            return Err(died());
        }
        Ok(r)
    }
    fn question(&self, w: QuestionWrite) -> Result<QuestionDone, StoreError> {
        let dead = self.crash.borrow().dead;
        if dead || self.crash.borrow_mut().pass(Point::BeforeDue) {
            return Err(died());
        }
        let r = self.inner.question(w)?;
        if self.crash.borrow_mut().pass(Point::AfterDue) {
            return Err(died());
        }
        Ok(r)
    }
    fn wait(&self, w: foreman::store::WaitWrite) -> Result<foreman::store::WaitDone, StoreError> {
        let dead = self.crash.borrow().dead;
        if dead || self.crash.borrow_mut().pass(Point::BeforeWait) {
            return Err(died());
        }
        let r = self.inner.wait(w);
        if self.crash.borrow_mut().pass(Point::AfterWait) {
            return Err(died());
        }
        r
    }
    fn leftover(&self, w: LeftoverWrite) -> Result<LeftoverDone, StoreError> {
        let dead = self.crash.borrow().dead;
        if dead || self.crash.borrow_mut().pass(Point::BeforeLeftover) {
            return Err(died());
        }
        let r = self.inner.leftover(w)?;
        if self.crash.borrow_mut().pass(Point::AfterLeftover) {
            return Err(died());
        }
        Ok(r)
    }
}

/// 包了「死了」開關的流水帳。
pub struct DyingOutside {
    pub inner: AppendLog,
    pub crash: Switch,
}

impl Outside for DyingOutside {
    fn done(&self, key: &str) -> Result<bool, String> {
        let dead = self.crash.borrow().dead;
        if dead || self.crash.borrow_mut().pass(Point::BeforeCheck) {
            return Err("測試：程式已經死了".to_string());
        }
        self.inner.done(key)
    }
    fn record(&mut self, key: &str) -> Result<(), String> {
        if self.crash.borrow().dead {
            return Err("測試：程式已經死了".to_string());
        }
        self.inner.record(key)?;
        if self.crash.borrow_mut().pass(Point::AfterRecord) {
            return Err("測試：程式已經死了".to_string());
        }
        Ok(())
    }
}

/// 假工人：叫它做一格就記一行「起了」，在它的 `tick` 把結果（過）交回資料檔（跟真工人一樣晚一輪）。
/// 起過哪個執行編號、交回過沒，都記在它自己的只能往後加的檔，重開後照檔判斷：同一個編號不起第二次、
/// 交回過的不再交。也看同一個「死了」開關：死了就不再寫自己的檔。
pub struct FakeWorker {
    store: DyingStore,
    file: PathBuf,
    crash: Switch,
    /// 起過、還沒交回的（工作, 執行編號）；編號是每件工作各自往上加的。
    pending: BTreeSet<(JobId, u64)>,
    reported: BTreeSet<(JobId, u64)>,
}

impl FakeWorker {
    /// 照自己的檔接回之前的樣子。
    pub fn open(store: DyingStore, file: PathBuf) -> FakeWorker {
        let crash = store.crash.clone();
        let mut w = FakeWorker {
            store,
            file,
            crash,
            pending: BTreeSet::new(),
            reported: BTreeSet::new(),
        };
        let text = std::fs::read_to_string(&w.file).unwrap_or_default();
        for line in text.lines() {
            let parts: Vec<&str> = line.split(' ').collect();
            let (job, run): (JobId, u64) = (parts[1].parse().unwrap(), parts[2].parse().unwrap());
            match parts[0] {
                "start" => {
                    w.pending.insert((job, run));
                }
                "report" => {
                    w.pending.remove(&(job, run));
                    w.reported.insert((job, run));
                }
                other => panic!("假工人的檔有不認得的一行：{other}"),
            }
        }
        w
    }

    /// 寫自己的檔；死了就不寫、回 false。
    fn note(&self, what: &str, job: JobId, run: u64) -> bool {
        if self.crash.borrow().dead {
            return false;
        }
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file)
            .unwrap();
        f.write_all(format!("{what} {job} {run}\n").as_bytes())
            .unwrap();
        true
    }
}

impl Hand for FakeWorker {
    fn start(&mut self, _: Millis, job: JobId, _: usize, run: u64, _: u32) -> Dispatch {
        if self.pending.contains(&(job, run)) || self.reported.contains(&(job, run)) {
            return Dispatch::Done;
        }
        if !self.note("start", job, run) {
            return Dispatch::NotYet;
        }
        self.pending.insert((job, run));
        Dispatch::Done
    }

    fn stop(&mut self, _: Millis, _: JobId, _: u64) -> Dispatch {
        Dispatch::Done
    }

    fn tick(&mut self, _: Millis) {
        let pending: Vec<(JobId, u64)> = self.pending.iter().copied().collect();
        for (job, run) in pending {
            let act = Act::new(
                job,
                Event::Passed {
                    run,
                    facts: BTreeMap::new(),
                    children: None,
                    report: AiReport::default(),
                },
                Actor::Program,
            );
            match self.store.apply(act) {
                // 重開後再送一次被拒絕：之前其實交回了。
                Ok(_) | Err(StoreError::Refused(Refusal::StaleRun { .. } | Refusal::Finished)) => {
                    if self.note("report", job, run) {
                        self.pending.remove(&(job, run));
                        self.reported.insert((job, run));
                    }
                }
                Err(StoreError::Io(_)) => {}
                Err(e) => panic!("假工人交回工作 {job} 編號 {run} 被拒絕：{e}"),
            }
        }
    }
}

/// 照 `report` 印一行（`--nocapture` 看得到）。
pub fn say(round: i64, report: &Report) {
    println!(
        "第 {round} 輪：做了 {}、不該做 {}、還不行 {}、放著 {}、讀不回來 {:?}、錯 {:?}",
        report.done, report.stale, report.not_yet, report.parked, report.unreadable, report.errors
    );
}
