//! 出錯停下時派查原因的 AI（`store/apply.rs` 的 `write` 排進去、`worker/watch/checkup_round.rs` 派與收）：
//! 停下排 todo、派查的 AI、收答案存 done；不查的兩類；按重試讓開；逾時、等太久、起不來、各種失敗都放手；
//! 同時最多 2 件；重開時認得自己起的工人；第 4 步不收在查的工人；寫入發整頁通知、不動工作。
//!
//! 邊界：
//! - 假的：系統（`Sys`，起的單位當場加進活著的名單，收掉當場拿掉）、時間（`FakeClock`，寫入與巡查讀同一個值）、
//!   查的工人（測試自己寫結果檔）、整理紀錄（`Gather` 換成當場寫一個檔的，或故意慢、出錯的）。
//! - 真的：資料檔、寫入的執行緒、`Watcher` 本身、派工單與結果檔。不經巡查（`Engine`），直接叫 `Watcher::tick`；
//!   停下、重試由測試直接送事件。
//!
//! 保護不到：查的 AI 本身怎麼整理紀錄、怎麼讀答案（tests/checkup.rs）；真的經過系統起與收（tests/worker_service.rs）；
//! 起 AI 前那兩關（額度與帳號、本機保護清單）：這裡關掉額度那關、用假 AI 不查保護清單，沒過就等的那段沒人跑到。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

pub(crate) use engine_common::AI1;
use engine_common::{FakeClock, at, started};
use foreman::engine::program::github::{MERGEABLE, NOT_PRESSED};
use foreman::store::checkup::{Action, Checkup, Shown, State};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, By, Changed, JobId, Millis, ProcId, Project, Read};
use foreman::worker::checkup::Verdict;
use foreman::worker::message::{Finish, read_order, write_finish};
use foreman::worker::service::{ServiceError, Services, Started, WorkerCommand};
use foreman::worker::watch::{Checkups, Config, Watcher, check_dir};
use foreman_core::decide::{Event, Status};
use foreman_core::recover::Hold;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use store_common::{send, snapshot_of, temp_dir};

const SEC: Millis = 1_000;
const MIN: Millis = 60 * SEC;

#[derive(Default)]
struct World {
    alive: BTreeSet<String>,
    starts: Vec<String>,
    stops: Vec<String>,
    /// 接下來起的時候系統回錯。
    refuse: bool,
    /// 請收也不走的（還沒停完的舊工人）。
    stubborn: BTreeSet<String>,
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
        if w.refuse {
            return Err(ServiceError("測試：起不來".to_string()));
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
        if !w.stubborn.contains(unit) {
            w.alive.remove(unit);
        }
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

/// 整理紀錄：當場寫一個檔。
pub(crate) fn quick(
    _: &Path,
    _: &Path,
    _: (JobId, u64),
    into: &Path,
) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(into).unwrap();
    std::fs::write(into.join("log.txt"), "測試紅了").unwrap();
    Ok(vec!["log.txt".to_string()])
}

/// 故意慢的整理：等測試放行才整理，整理完記下來。只有 `gathering_does_not_hold_the_round` 用。
static GO: AtomicBool = AtomicBool::new(false);
static GATHERED: AtomicBool = AtomicBool::new(false);

fn fake_slow(
    db: &Path,
    runs: &Path,
    key: (JobId, u64),
    into: &Path,
) -> Result<Vec<String>, String> {
    let end = Instant::now() + Duration::from_secs(10);
    // 秒數只防卡死：等測試放行，測試忘了放也會在 10 秒後自己整理完。
    while !GO.load(Ordering::SeqCst) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    let files = quick(db, runs, key, into);
    GATHERED.store(true, Ordering::SeqCst);
    files
}

fn broken(_: &Path, _: &Path, _: (JobId, u64), _: &Path) -> Result<Vec<String>, String> {
    Err("服務紀錄讀不到".to_string())
}

/// `recover_flow.rs` 也用這套（`pub(crate)` 的那幾個）。
pub(crate) struct Rig {
    pub(crate) db: PathBuf,
    runs: PathBuf,
    _writer: Writer,
    pub(crate) h: Handle,
    clock: FakeClock,
    sys: Sys,
    cfg: Config,
    watcher: Watcher<Sys>,
    t: Millis,
}

pub(crate) fn rig(name: &str, gather: foreman::worker::watch::Gather) -> Rig {
    let dir = temp_dir(&format!("checkup-flow-{name}"));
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
    let mut checkups = Checkups::new(db.clone());
    checkups.gather = gather;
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

    pub(crate) fn tick(&mut self) {
        self.tick_after(SEC);
    }

    /// 控制程式砍掉重開：新的 `Watcher`（整理到一半的表是空的），資料檔與系統照舊。
    fn restart(&mut self) {
        self.watcher = watch(&self.h, &self.db, &self.sys, &self.cfg);
    }

    /// 開一件照 `table` 走、第 0 格在跑的工作。
    pub(crate) fn open_with(&self, table: &str) -> JobId {
        let mut job = started(AI1, "會停下的那件");
        job.snapshot = snapshot_of(table, "做一件事");
        self.h.open_job(job).unwrap()
    }

    /// 開一件一格 AI 的工作，讓它沒過停下；回停下那次的編號。
    fn stopped(&self) -> (JobId, u64) {
        let job = self.open_with(AI1);
        (job, self.fail(job, 1))
    }

    fn fail(&self, job: JobId, run: u64) -> u64 {
        let reason = "測試紅了".to_string();
        send(&self.h, job, Event::Failed { run, reason }, Actor::Program).unwrap();
        self.stop_run(job)
    }

    pub(crate) fn status(&self, job: JobId) -> (Status, i64) {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(r) => (r.row.job.status, r.row.version),
            Read::Unreadable(u) => panic!("{}", u.error),
        }
    }

    pub(crate) fn stop_run(&self, job: JobId) -> u64 {
        match self.status(job).0 {
            Status::WaitingYou { run, .. } => run,
            other => panic!("應該停下等你，拿到 {other:?}"),
        }
    }

    pub(crate) fn row(&self, job: JobId, run: u64) -> Option<Checkup> {
        Reader::open(&self.db).unwrap().checkup(job, run).unwrap()
    }

    fn state(&self, job: JobId, run: u64) -> State {
        self.row(job, run).expect("沒排進去").state
    }

    pub(crate) fn sql(&self, sql: &str) {
        Connection::open(&self.db)
            .unwrap()
            .execute(sql, [])
            .unwrap();
    }

    fn unit(&self, job: JobId) -> String {
        self.watcher.names().check_unit(job)
    }

    fn up(&self, job: JobId) -> bool {
        self.sys.w().alive.contains(&self.unit(job))
    }

    /// 巡到這件不再是 todo（整理紀錄在另一條執行緒，最多等 5 秒），回那一列。
    fn until_left(&mut self, job: JobId, run: u64) -> Checkup {
        let end = Instant::now() + Duration::from_secs(5);
        while self.state(job, run) == State::Todo {
            // 秒數只防卡死：等另一條執行緒把紀錄整理完。
            assert!(Instant::now() < end, "5 秒還沒派出去");
            std::thread::sleep(Duration::from_millis(20));
            self.tick();
        }
        self.row(job, run).unwrap()
    }

    pub(crate) fn until_running(&mut self, job: JobId, run: u64) {
        assert_eq!(self.until_left(job, run).state, State::Running);
    }

    /// 沒查出來或跳過的原因。
    fn why(&self, job: JobId, run: u64) -> String {
        self.row(job, run).unwrap().why.expect("沒寫原因")
    }

    /// 按重試，回新的那次編號。
    fn retried(&self, job: JobId, run: u64) -> u64 {
        send(&self.h, job, Event::Retry { run }, Actor::Program).unwrap();
        match self.status(job).0 {
            Status::Running { run, .. } => run,
            other => panic!("按了重試應該在跑，拿到 {other:?}"),
        }
    }

    /// 查的工人交「查到」：查到的寫「原因」。
    pub(crate) fn found(&self, job: JobId, run: u64, take: &str) {
        self.answer(job, run, passed(), "原因", Some(take));
    }

    /// 查的工人交結果：`outcome` 是結果的種類，`take` 是交的判斷那段。
    fn answer(&self, job: JobId, run: u64, outcome: Value, did: &str, take: Option<&str>) {
        let texts: Vec<Value> = take
            .iter()
            .map(|b| json!({"kind": "take", "body": b}))
            .collect();
        let f: Finish = serde_json::from_value(json!({
            "format": foreman::worker::message::FORMAT, "run": run, "outcome": outcome,
            "files_said": {"did": did, "files": []}, "form": {"texts": texts},
        }))
        .unwrap();
        self.answer_with(job, &f);
    }

    fn answer_with(&self, job: JobId, f: &Finish) {
        write_finish(&check_dir(&self.runs, job), f).unwrap();
    }
}

fn passed() -> Value {
    json!({"kind": "passed"})
}

/// 停下 → 排 todo → 派 → 收「查到」存 done；工作、版本號都不動，第 4 步不收在查的工人，每次寫都發整頁通知。
#[test]
fn a_stop_is_checked_and_the_answer_kept() {
    let mut r = rig("found", quick);
    let (job, run) = r.stopped();
    let before = r.status(job);
    let row = r.row(job, run).unwrap();
    assert_eq!(
        (row.state, row.ran, row.at),
        (State::Todo, Some(run - 1), at(0))
    );
    let changes = r.h.subscribe().unwrap();

    r.until_running(job, run);
    let dir = check_dir(&r.runs, job);
    let order = read_order(&dir).unwrap().unwrap();
    assert_eq!((order.job, order.run), (job, run));
    assert!(dir.join(format!("pack-r{run}/log.txt")).exists());
    assert_eq!(r.sys.w().starts, [r.unit(job)]);
    for _ in 0..5 {
        r.tick();
    }
    assert!(
        r.sys.w().stops.is_empty() && r.up(job),
        "第 4 步把在查的收掉了"
    );

    r.answer(
        job,
        run,
        passed(),
        "紅的是凍住的工人",
        Some("判斷：碰巧\n按〔重試〕"),
    );
    r.tick();
    let row = r.row(job, run).unwrap();
    assert_eq!(row.state, State::Done);
    assert_eq!(row.verdict, Some(Verdict::Again));
    assert_eq!(row.found.as_deref(), Some("紅的是凍住的工人"));
    assert_eq!(row.advice.as_deref(), Some("按〔重試〕"));
    // 判「碰巧」，但停在 AI 格子不過：程式不重跑，記等你（照答案動手的其他情況在 recover_flow）。
    assert_eq!(row.action, Some(Action::Wait));
    assert_eq!(row.action_why.as_deref(), Some(Hold::AiFailed.code()));
    assert_eq!(r.status(job), before, "AI 格子不過，查完工作不能動");
    let got: Vec<Changed> = changes.try_iter().collect();
    let pages = got.iter().filter(|c| matches!(c, Changed::Page)).count();
    assert_eq!(
        pages, 3,
        "記在查、記查完、記判了什麼各一則整頁通知：{got:?}"
    );
    assert!(
        !got.iter().any(|c| matches!(c, Changed::Job { .. })),
        "{got:?}"
    );
}

/// 改完成條件把同樣的停下再寫一次，不補排；按重試之後真的又停下，照排新的一列。
#[test]
fn only_a_real_stop_is_queued() {
    let r = rig("rewrite", quick);
    let (job, run) = r.stopped();
    // 已經鎖了條件的（真的走要先過交條件的格子與鎖的關卡，這裡直接寫進去）。
    r.sql("DELETE FROM checkups");
    r.sql(
        "UPDATE jobs SET version = version + 1, state = json_set(state, '$.criteria', \
         json('{\"locked\":{\"version\":1,\"items\":[\"測試要過\"]}}'))",
    );
    let seen = r.status(job).1;
    let edit = Event::SetCriteria {
        items: vec!["畫面對".to_string()],
        why: "漏寫".to_string(),
    };
    send(&r.h, job, edit, Actor::Cli { seen }).unwrap();
    assert_eq!(r.stop_run(job), run);
    assert_eq!(r.row(job, run), None, "改條件補排了");

    let again = r.retried(job, run);
    let next = r.fail(job, again);
    assert_eq!(
        r.row(job, next).map(|c| (c.state, c.ran)),
        Some((State::Todo, Some(again)))
    );
}

/// 紅隊練習與改版工作停下不排；照樣是一格 AI 的普通工作照排。
#[test]
fn redteam_and_upgrade_are_not_queued() {
    let r = rig("kinds", quick);
    let redteam = AI1.replace("format = 1\n", "format = 6\nredteam = true\n");
    let upgrade = AI1.replace("name = \"ai1\"", "name = \"upgrade\"");
    for table in [redteam, upgrade] {
        let job = r.open_with(&table);
        let run = r.fail(job, 1);
        assert_eq!(r.row(job, run), None, "{table}");
    }
    let (job, run) = r.stopped();
    assert_eq!(r.state(job, run), State::Todo);
}

pub(crate) const MERGE1: &str = r#"title = "一格合併"
name = "merge1"
format = 1

[[step]]
id = "m"
kind = "program"
action = "merge"
"#;

/// 只差按〔合併〕的跳過；PR 被關的照派。
#[test]
fn only_waiting_for_the_merge_press_is_skipped() {
    let mut r = rig("merge", quick);
    let mut jobs = Vec::new();
    for state in [MERGEABLE, "closed"] {
        let job = r.open_with(MERGE1);
        let reason = format!("{NOT_PRESSED}：測試");
        send(&r.h, job, Event::Broken { run: 1, reason }, Actor::Program).unwrap();
        r.sql(&format!(
            "INSERT INTO prs (job_id, number, url, head, state, updated_at) \
             VALUES ({job}, 1, 'https://github.com/o/p/pull/1', 'abc', '{state}', 0)"
        ));
        jobs.push((job, r.stop_run(job)));
    }
    r.until_running(jobs[1].0, jobs[1].1);
    assert_eq!(r.state(jobs[0].0, jobs[0].1), State::Skipped);
    assert!(r.why(jobs[0].0, jobs[0].1).contains("〔合併〕"));
}

/// 查的時候按重試、放棄：跳過、請查的工人收（新執行才起得來），晚到的答案不存。
#[test]
fn retry_while_checking_steps_aside() {
    let mut r = rig("retry", quick);
    let (job, run) = r.stopped();
    r.until_running(job, run);
    send(&r.h, job, Event::Retry { run }, Actor::Program).unwrap();
    r.tick();
    assert_eq!(r.state(job, run), State::Skipped);
    assert_eq!(r.sys.w().stops, [r.unit(job)]);
    let prefix = r.watcher.names().job_prefix(job);
    assert!(
        !r.sys.w().alive.iter().any(|u| u.starts_with(&prefix)),
        "這件還有工人擋著新執行"
    );

    r.found(job, run, "判斷：碰巧\n重試");
    r.tick();
    let row = r.row(job, run).unwrap();
    assert_eq!(
        (row.state, row.verdict),
        (State::Skipped, None),
        "晚到的答案存進去了"
    );

    // 按〔放棄〕也一樣讓開。
    let (job, run) = r.stopped();
    r.until_running(job, run);
    store_common::drop_job(&r.h, job, "不做了", Actor::Program).unwrap();
    r.tick();
    assert_eq!(r.state(job, run), State::Skipped);
    assert!(!r.up(job), "放棄了查的工人還在");
}

/// 查超過 20 分鐘收掉；停下 30 分鐘還沒派出去（這件還有別的工人活著，一直等）放手。
#[test]
fn too_long_and_never_sent_give_up() {
    let mut r = rig("timeouts", quick);
    let (job, run) = r.stopped();
    r.until_running(job, run);
    r.tick_after(20 * MIN);
    assert_eq!(r.state(job, run), State::GaveUp);
    assert!(r.why(job, run).contains("查超過 20 分鐘"));
    assert!(!r.up(job), "查太久的工人沒收掉");

    let (other, stop) = r.stopped();
    let old = r.watcher.names().unit(other, stop - 1);
    r.sys.w().alive.insert(old.clone());
    r.sys.w().stubborn.insert(old);
    for _ in 0..10 {
        r.tick();
    }
    assert_eq!(r.state(other, stop), State::Todo, "別的工人還在就派了");
    // 也還沒開始整理紀錄：整理要讀那次的資料夾，舊工人還在寫。
    assert!(!check_dir(&r.runs, other).exists(), "別的工人還在就整理了");
    r.tick_after(30 * MIN);
    assert_eq!(r.state(other, stop), State::GaveUp);
    assert!(r.why(other, stop).contains("停下 30 分鐘還沒派出去"));
}

/// 同時最多 2 件：第 3 件等到前面查完有空位才派。
#[test]
fn at_most_two_at_once() {
    let mut r = rig("two", quick);
    let three: Vec<(JobId, u64)> = (0..3).map(|_| r.stopped()).collect();
    r.until_running(three[0].0, three[0].1);
    r.until_running(three[1].0, three[1].1);
    for _ in 0..5 {
        r.tick();
    }
    assert_eq!(
        r.state(three[2].0, three[2].1),
        State::Todo,
        "第 3 件擠進去了"
    );
    // `job show` 與失敗卡看得出第 3 件是在排隊（在查的已經滿了），不是單純等著。
    let (j3, r3) = three[2];
    let (status, _) = r.status(j3);
    let reader = Reader::open(&r.db).unwrap();
    let shown = |status: &Status| {
        (reader.checkup_at_stop(j3, status, None, None).unwrap()).map(|c| c.shown)
    };
    assert_eq!(shown(&status), Some(Shown::Queued));
    assert!(
        r.checkup_part(j3)
            .starts_with("另一個 AI：排隊等著查原因（同時只查 2 件），")
    );
    assert_eq!(r.state(j3, r3), State::Todo);
    let (job, run) = three[0];
    r.found(job, run, "判斷：修得了\n退回去");
    r.tick();
    r.until_running(three[2].0, three[2].1);
}

/// 起工人時系統回錯：同一輪記沒查出來，不留在在查。
#[test]
fn refused_start_gives_up_in_the_same_round() {
    let mut r = rig("refuse", quick);
    let (job, run) = r.stopped();
    r.sys.w().refuse = true;
    assert_eq!(r.until_left(job, run).state, State::GaveUp);
    assert!(r.why(job, run).contains("起查的工人時系統回錯"));
}

/// 整理紀錄放在另一條執行緒：故意慢的整理還沒完，巡查照樣轉完兩輪（同步做的話，巡查回來時整理一定已經完了）。
/// 整理出錯直接放手。
#[test]
fn gathering_does_not_hold_the_round() {
    let mut r = rig("slow", fake_slow);
    let (job, run) = r.stopped();
    r.tick();
    r.tick();
    assert!(!GATHERED.load(Ordering::SeqCst), "巡查等整理完才回來");
    assert_eq!(r.state(job, run), State::Todo);
    GO.store(true, Ordering::SeqCst);
    r.until_running(job, run);

    let mut r = rig("broken-gather", broken);
    let (job, run) = r.stopped();
    assert_eq!(r.until_left(job, run).state, State::GaveUp);
    assert!(r.why(job, run).contains("服務紀錄讀不到"));
    assert!(r.sys.w().starts.is_empty());
}

/// 查的 AI 怎麼失敗都記沒查出來、原因寫清楚，它寫過的發現照存，工作不動。
#[test]
fn every_failure_gives_up_with_a_reason() {
    // （名字, 結果的種類, 交的判斷，空的是沒交, 原因要有的字）
    let t = "判斷：碰巧\n重試";
    let cases: [(&str, Value, &str, &str); 6] = [
        (
            "failed",
            json!({"kind": "failed", "reason": "看不完"}),
            t,
            "它說沒查完：看不完",
        ),
        (
            "broken",
            json!({"kind": "broken", "reason": "當掉"}),
            t,
            "沒做完：當掉",
        ),
        ("quota", json!({"kind": "quota_hit"}), t, "撞到額度"),
        ("asking", json!({"kind": "asking"}), t, "它反問了問題"),
        ("unread", passed(), "判斷：大概吧\n重試", "看不懂它的判斷"),
        ("no-take", passed(), "", "沒交判斷"),
    ];
    for (name, outcome, take, want) in cases {
        let mut r = rig(name, quick);
        let (job, run) = r.stopped();
        let before = r.status(job);
        r.until_running(job, run);
        let take = (!take.is_empty()).then_some(take);
        r.answer(job, run, outcome, "看了一半", take);
        r.tick();
        let row = r.row(job, run).unwrap();
        assert_eq!(row.state, State::GaveUp, "{name}");
        assert!(
            row.why.as_deref().unwrap().contains(want),
            "{name}：{row:?}"
        );
        assert_eq!(row.found.as_deref(), Some("看了一半"), "{name}");
        assert_eq!(r.status(job), before, "{name}：工作動了");
    }

    // Claude Code 自己回報出錯：原值接在原因前面。
    let mut r = rig("ai-error", quick);
    let (job, run) = r.stopped();
    r.until_running(job, run);
    let f: Finish = serde_json::from_value(json!({
        "format": foreman::worker::message::FORMAT, "run": run,
        "outcome": {"kind": "broken", "reason": "連不上"}, "ai_error": {"api_error_status": 529},
    }))
    .unwrap();
    r.answer_with(job, &f);
    r.tick();
    let why = r.why(job, run);
    assert!(
        why.contains("Claude Code 出錯") && why.contains("529"),
        "{why}"
    );

    // 工人沒交結果就不在了；找不到真的跑過的那次。
    let mut r = rig("vanish", quick);
    let (job, run) = r.stopped();
    r.until_running(job, run);
    r.sys.w().alive.clear();
    r.tick();
    assert!(r.why(job, run).contains("沒交結果就不在了"));
    let (job, run) = r.stopped();
    r.sql("UPDATE checkups SET ran = NULL WHERE state = 'todo'");
    r.tick();
    assert!(r.why(job, run).contains("找不到真的跑過的那次"));
}

/// 控制程式在每個交界被砍掉重開：排進去還沒派、派了還沒回、答案寫好還沒收。最後都收得到、不派第二次。
#[test]
fn a_restart_at_each_point_ends_once() {
    for point in ["todo", "running", "answered"] {
        let mut r = rig(&format!("restart-{point}"), quick);
        let (job, run) = r.stopped();
        if point == "todo" {
            r.tick(); // 已經開始整理紀錄、還沒派出去
        } else {
            r.until_running(job, run);
        }
        if point == "answered" {
            r.found(job, run, "判斷：等使用者\n看一下");
        }
        r.restart();
        r.until_running(job, run);
        if point != "answered" {
            r.found(job, run, "判斷：等使用者\n看一下");
        }
        r.tick();
        let row = r.row(job, run).unwrap();
        assert_eq!(
            (row.state, row.verdict),
            (State::Done, Some(Verdict::You)),
            "{point}"
        );
        assert_eq!(r.sys.w().starts.len(), 1, "{point}：派了第二次");
    }
}

/// 重開後 todo 遇到這件的查的工人活著：派工單是這一次的當成在查、不重起；是上一次停下留下的就請它收。
#[test]
fn a_restart_adopts_only_its_own_worker() {
    let mut r = rig("adopt", quick);
    let (job, run) = r.stopped();
    r.until_running(job, run);
    r.sql("UPDATE checkups SET state = 'todo'");
    r.restart();
    r.tick();
    assert_eq!(r.state(job, run), State::Running);
    assert_eq!(r.sys.w().starts.len(), 1, "自己起的又起了一次");
    assert!(r.sys.w().stops.is_empty());

    // 上一次停下的工人還活著：這一次的排進來時，先請它收。
    r.sql("DELETE FROM checkups");
    let again = r.retried(job, run);
    let next = r.fail(job, again);
    r.tick();
    assert_eq!(
        r.state(job, next),
        State::Todo,
        "把上一次的工人當成這一次的"
    );
    assert_eq!(r.sys.w().stops, [r.unit(job)], "上一次的工人沒請它收");
    r.until_running(job, next);
}

const BACK2: &str = r#"title = "寫程式再檢查"
name = "back2"
format = 1

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "checks"
kind = "program"
action = "run-checks"
on_fail = { back_to = "code", max = 3 }
"#;

impl Rig {
    /// `foreman job show` 印的全文（真的執行檔）。
    fn show(&self, job: JobId) -> String {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["job", "show", &job.to_string(), "--db"])
            .arg(&self.db)
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(
            out.status.success(),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        text
    }

    /// `job show` 印的「另一個 AI」那段（從那行起到最後）；沒印是空的。
    fn checkup_part(&self, job: JobId) -> String {
        let text = self.show(job);
        text.find("另一個 AI")
            .map_or(String::new(), |i| text[i..].to_string())
    }
}

/// `job show` 只印現在停著的這一次：等著、正在查、查完都看得到；按重試之後不印舊的，再停下印新的那次。
#[test]
fn job_show_prints_only_this_stop() {
    let mut r = rig("show", quick);
    let (job, run) = r.stopped();
    // 真時鐘比假時鐘晚很多，「最晚」已經過了：寫的是過了預計時間那句。
    assert_eq!(
        r.checkup_part(job),
        "另一個 AI：等著查原因，已經過了預計時間，還沒有結果\n"
    );
    r.until_running(job, run);
    assert!(r.checkup_part(job).starts_with("另一個 AI：正在查原因，"));
    r.answer(
        job,
        run,
        passed(),
        "紅的是凍住的工人",
        Some("判斷：碰巧\n按〔重試〕"),
    );
    r.tick();
    assert_eq!(
        r.checkup_part(job),
        "另一個 AI 查到（這是它的看法，原本的原因照舊在上面）\n  判斷：再跑一次多半會過\n  查到：紅的是凍住的工人\n  建議：按〔重試〕\n"
    );

    let again = r.retried(job, run);
    assert_eq!(r.checkup_part(job), "", "按了重試還印舊的");
    let next = r.fail(job, again);
    assert_eq!(r.state(job, next), State::Todo);
    assert!(r.checkup_part(job).starts_with("另一個 AI：等著查原因，"));
    // 舊的那列照樣在資料檔。
    assert_eq!(r.state(job, run), State::Done);
}

/// 放棄、送回去修之後不印；巡查標了略過的不印；沒查出來照存的原因印。
#[test]
fn job_show_leaves_out_dropped_sent_back_and_skipped() {
    let r = rig("show-gone", quick);
    let (job, _) = r.stopped();
    store_common::drop_job(&r.h, job, "不做了", Actor::Program).unwrap();
    assert_eq!(r.checkup_part(job), "", "放棄了還印");

    let job = r.open_with(BACK2);
    send(&r.h, job, store_common::passed(1, None), Actor::Program).unwrap();
    let run = match r.status(job).0 {
        Status::Running { run, .. } => run,
        other => panic!("該在跑檢查那格，拿到 {other:?}"),
    };
    let reason = "去背_同時十張 時好時壞".to_string();
    send(&r.h, job, Event::Broken { run, reason }, Actor::Program).unwrap();
    let stop = r.stop_run(job);
    assert!(r.checkup_part(job).starts_with("另一個 AI：等著查原因，"));
    let seen = r.status(job).1;
    let back = Event::SendBack {
        run: stop,
        note: "看一下等待時間".to_string(),
    };
    send(&r.h, job, back, Actor::Cli { seen }).unwrap();
    assert_eq!(r.checkup_part(job), "", "送回去修了還印");

    let (job, run) = r.stopped();
    r.sql(&format!(
        "UPDATE checkups SET state = 'skipped', why = '測試' WHERE job_id = {job} AND run = {run}"
    ));
    assert_eq!(r.checkup_part(job), "", "略過的還印");
    r.sql(&format!(
        "UPDATE checkups SET state = 'gave_up', why = '查超過 20 分鐘', found = '看了測試紀錄' \
         WHERE job_id = {job} AND run = {run}"
    ));
    assert_eq!(
        r.checkup_part(job),
        "另一個 AI 沒查出來：查超過 20 分鐘\n  查到一半寫下的：看了測試紀錄\n"
    );
}

/// 只差按〔合併〕的：巡查還沒跑、那一列還是 todo，`job show` 也不印（同網頁那顆〔合併〕的判法）；PR 被關的照印。
#[test]
fn job_show_leaves_out_waiting_for_the_merge_press_before_the_round() {
    let r = rig("show-merge", quick);
    for (state, shown) in [(MERGEABLE, false), ("closed", true)] {
        let job = r.open_with(MERGE1);
        let reason = format!("{NOT_PRESSED}：測試");
        send(&r.h, job, Event::Broken { run: 1, reason }, Actor::Program).unwrap();
        r.sql(&format!(
            "INSERT INTO prs (job_id, number, url, head, state, updated_at) \
             VALUES ({job}, 1, 'https://github.com/o/p/pull/1', 'abc', '{state}', 0)"
        ));
        let run = r.stop_run(job);
        assert_eq!(r.state(job, run), State::Todo);
        assert_eq!(!r.checkup_part(job).is_empty(), shown, "{state}");
    }
}
