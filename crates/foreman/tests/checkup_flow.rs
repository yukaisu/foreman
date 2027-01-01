//! 出錯停下時派查原因的 AI（`store/apply.rs` 的 `write` 排進去、`worker/watch/checkup_round.rs` 派與收）：
//! 停下排 todo、派查的 AI、收答案存 done；不查的兩類；按重試讓開；逾時、等太久、各種失敗都放手、各記是誰的原因；
//! 連不上、撞額度、起工人回錯隔 5 分鐘再派、停下滿 30 分鐘為止；上一次的工人還沒退出不再派；
//! 查的這一套自己連續 3 次沒查成時網頁頂端提醒；同時最多 2 件；重開時認得自己起的工人；第 4 步不收在查的工人；
//! 寫入發整頁通知、不動工作。每支結尾（`Rig` 收掉時）都斷言沒查出來的列記了是誰的原因。
//!
//! 邊界：
//! - 假的：系統（`Sys`，起的單位當場加進活著的名單，收掉當場拿掉）、時間（`FakeClock`，寫入與巡查讀同一個值）、
//!   查的工人（測試自己寫結果檔）、整理紀錄（`Gather` 換成當場寫一個檔的，或故意慢、出錯的）。
//! - 真的：資料檔、寫入的執行緒、`Watcher` 本身、派工單與結果檔。不經巡查（`Engine`），直接叫 `Watcher::tick`；
//!   停下、重試由測試直接送事件。
//!
//! 保護不到：查的 AI 本身怎麼整理紀錄、怎麼讀答案（tests/checkup.rs）；真的經過系統起與收（tests/worker_service.rs）；
//! 起 AI 前那兩關（額度與帳號、本機保護清單）：這裡多半關掉額度那關、用假 AI 不查保護清單；只有撞額度那支打開額度那關，
//! 驗帳號停著時等、恢復後再派。工人怎麼照派工單的 `quota_pause` 收掉 AI、交撞額度由 tests/quota.rs 守，這裡只看派工單開著。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

pub(crate) use engine_common::AI1;
use engine_common::{FakeClock, at, started};
use foreman::engine::program::github::{MERGEABLE, NOT_PRESSED};
use foreman::store::checkup::{Action, Checkup, Fault, Shown, State};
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

const RETRY: Millis = 5 * MIN;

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
    pub(crate) t: Millis,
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

/// 每支流程測試結尾：沒查出來的列都記了是誰的原因（漏寫的話頁頂提醒會漏算或誤算）。
impl Drop for Rig {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let missing: i64 = Connection::open(&self.db)
            .unwrap()
            .query_row(
                "SELECT count(*) FROM checkups WHERE state = 'gave_up' AND fault IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(missing, 0, "有沒查出來的列沒記是誰的原因");
    }
}

impl Rig {
    pub(crate) fn tick_after(&mut self, gap: Millis) {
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

    /// 巡到第一次起查的工人被系統拒絕（記了在查又改回等著、寫了原因）。整理紀錄在另一條執行緒，最多等 5 秒。
    fn until_refused(&mut self, job: JobId, run: u64) {
        let end = Instant::now() + Duration::from_secs(5);
        while self.row(job, run).unwrap().why.is_none() {
            // 秒數只防卡死：等另一條執行緒把紀錄整理完。
            assert!(Instant::now() < end, "5 秒還沒起工人");
            std::thread::sleep(Duration::from_millis(20));
            self.tick();
        }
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

    /// 查的工人交「Claude Code 出錯」：`ai_error` 是 Claude Code 結果裡那幾欄。
    fn ai_error(&self, job: JobId, run: u64, ai_error: Value) {
        let f: Finish = serde_json::from_value(json!({
            "format": foreman::worker::message::FORMAT, "run": run,
            "outcome": {"kind": "broken", "reason": "AI 出錯"}, "ai_error": ai_error,
        }))
        .unwrap();
        self.answer_with(job, &f);
    }

    /// 查的工人交「連不上 AI 伺服器」並退出（工人遇到斷線不自己等，`outage_wait_ms = 0`）。
    fn outage(&self, job: JobId, run: u64) {
        self.ai_error(job, run, outage());
        self.sys.w().alive.remove(&self.unit(job));
    }

    fn fault(&self, job: JobId, run: u64) -> Option<Fault> {
        self.row(job, run).unwrap().fault
    }

    /// 網頁頁頂那幾則裡，查停下原因的那則（沒有是 `None`）；`later` 是組資料時比現在晚多久。
    fn alert(&self, later: Millis) -> Option<String> {
        let home =
            foreman::web::data::home(&Reader::open(&self.db).unwrap(), self.t + later).unwrap();
        let all: Vec<String> = home["health"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| h["raw"].as_str().unwrap().to_string())
            .collect();
        let mine: Vec<&String> = all
            .iter()
            .filter(|h| h.contains("調查停止原因的 AI"))
            .collect();
        assert!(mine.len() <= 1, "{all:?}");
        mine.first().map(|h| (*h).clone())
    }

    /// 停一件、派出去、讓它交「Claude Code 起不來」：算查的這一套自己的沒查出來。
    fn own_failure(&mut self) -> (JobId, u64) {
        let (job, run) = self.stopped();
        self.until_running(job, run);
        self.ai_error(job, run, startup_failure());
        self.tick();
        assert_eq!(self.fault(job, run), Some(Fault::Own));
        (job, run)
    }

    /// 停一件、派出去、讓它交「查到」。
    fn checked(&mut self) {
        let (job, run) = self.stopped();
        self.until_running(job, run);
        self.found(job, run, "判斷：碰巧\n重試");
        self.tick();
        assert_eq!(self.state(job, run), State::Done);
    }

    /// 停一件、派出去、工人沒交結果就不在：算外面的原因。
    fn outside_failure(&mut self) {
        let (job, run) = self.stopped();
        self.until_running(job, run);
        self.sys.w().alive.remove(&self.unit(job));
        self.tick();
        assert_eq!(self.fault(job, run), Some(Fault::Outside));
    }
}

/// 連線斷了（Claude Code 2.1.358 錄的長相，`AiError::outage` 認得）。
fn outage() -> Value {
    json!({"terminal_reason": "api_error", "api_error": "connection_failed"})
}

/// Claude Code 起不來（例如只准讀檔那組設定在新版壞了）。
fn startup_failure() -> Value {
    json!({"startup_failure_reason": "settings_invalid"})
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
    assert_eq!(r.fault(job, run), Some(Fault::Own));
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
    assert_eq!(r.fault(other, stop), Some(Fault::Outside));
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
            .starts_with("另一個 AI：排隊等著查原因（查的 AI 同時最多 2 支），")
    );
    assert_eq!(r.state(j3, r3), State::Todo);
    let (job, run) = three[0];
    r.found(job, run, "判斷：修得了\n退回去");
    r.tick();
    r.until_running(three[2].0, three[2].1);
}

/// 起工人時系統回錯：同一輪改回等著（不留在在查），隔 5 分鐘再起；一直起不來到停下滿 30 分鐘，記沒查出來、算外面的原因。
#[test]
fn refused_start_is_sent_again() {
    let mut r = rig("refuse", quick);
    let (job, run) = r.stopped();
    r.sys.w().refuse = true;
    r.until_refused(job, run);
    let row = r.row(job, run).unwrap();
    assert_eq!((row.state, row.tries), (State::Todo, 1), "{row:?}");
    assert_eq!(row.next_at, Some(r.t + RETRY));
    assert!(r.why(job, run).contains("起查的工人時系統回錯"));
    r.sys.w().refuse = false;
    // 被拒那次寫的派工單還在，表示還沒開始再派（再派的第一步是同一輪清掉那個資料夾）。
    let order = check_dir(&r.runs, job).join("order.json");
    r.tick_after(RETRY - SEC);
    assert!(order.exists(), "不到 5 分鐘就開始再起");
    assert_eq!(r.state(job, run), State::Todo, "不到 5 分鐘就再起");
    r.tick_after(SEC);
    assert!(!order.exists(), "到了 5 分鐘還沒開始再起");
    r.until_running(job, run);
    assert_eq!(r.row(job, run).unwrap().tries, 2);

    let mut r = rig("refuse-cap", quick);
    let (job, run) = r.stopped();
    r.sys.w().refuse = true;
    // 先等到第一次起工人被拒（之後每一列都帶著上一次的錯），再每分鐘巡一次到過了 30 分鐘。
    r.until_refused(job, run);
    for _ in 0..40 {
        r.tick_after(MIN);
    }
    let row = r.row(job, run).unwrap();
    assert_eq!(
        (row.state, row.fault),
        (State::GaveUp, Some(Fault::Outside)),
        "{row:?}"
    );
    let why = row.why.unwrap();
    assert!(
        why.contains("停下滿 30 分鐘還沒查成；上一次：起查的工人時系統回錯"),
        "{why}"
    );
    assert!(r.sys.w().starts.is_empty());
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
    assert_eq!(r.fault(job, run), Some(Fault::Own));
    assert!(r.sys.w().starts.is_empty());
}

/// 查的 AI 怎麼失敗都記沒查出來、原因寫清楚，它寫過的發現照存，工作不動。
#[test]
fn every_failure_gives_up_with_a_reason() {
    // （名字, 結果的種類, 交的判斷，空的是沒交, 原因要有的字）
    let t = "判斷：碰巧\n重試";
    let cases: [(&str, Value, &str, &str); 5] = [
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
        assert_eq!(row.fault, Some(Fault::Own), "{name}");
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
    // 沒有 `terminal_reason` 的 529 認不出是斷線：不再派，算它自己的。
    assert_eq!(r.fault(job, run), Some(Fault::Own));

    // 工人沒交結果就不在了；找不到真的跑過的那次。
    let mut r = rig("vanish", quick);
    let (job, run) = r.stopped();
    r.until_running(job, run);
    r.sys.w().alive.clear();
    r.tick();
    assert!(r.why(job, run).contains("沒交結果就不在了"));
    assert_eq!(r.fault(job, run), Some(Fault::Outside));
    let (job, run) = r.stopped();
    r.sql("UPDATE checkups SET ran = NULL WHERE state = 'todo'");
    r.tick();
    assert!(r.why(job, run).contains("找不到真的跑過的那次"));
    assert_eq!(r.fault(job, run), Some(Fault::Outside));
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
    assert_eq!(
        r.row(job, run).unwrap().tries,
        1,
        "認回自己起的算成又派了一次"
    );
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

/// 查的時候連不上伺服器：改回等著，隔 5 分鐘才派第二次（不到 5 分鐘不派），再派那次逾時從那次起算；
/// 伺服器回來後查到的照存、派了幾次記對。
#[test]
fn outage_is_sent_again_after_the_gap() {
    let mut r = rig("outage", quick);
    let (job, run) = r.stopped();
    r.until_running(job, run);
    let first = r.row(job, run).unwrap().started_at.unwrap();
    r.outage(job, run);
    r.tick();
    let row = r.row(job, run).unwrap();
    assert_eq!(
        (row.state, row.tries, row.fault),
        (State::Todo, 1, None),
        "{row:?}"
    );
    assert_eq!(row.next_at, Some(r.t + RETRY));
    assert!(r.why(job, run).contains("連不上 AI 伺服器（連線斷了）"));
    // 再派的第一步是同一輪清掉查原因的資料夾（上一次的結果檔跟著不見），不靠另一條執行緒整理多快：
    // 不到 5 分鐘時上一次的結果檔一定還在。
    let spent = check_dir(&r.runs, job).join("result.json");
    let due = r.t + RETRY;
    while r.t + MIN < due {
        r.tick_after(MIN);
        assert!(spent.exists(), "不到 5 分鐘就開始再派");
    }
    r.tick_after(due - SEC - r.t);
    assert!(spent.exists(), "不到 5 分鐘就開始再派");
    assert_eq!(r.state(job, run), State::Todo, "不到 5 分鐘就再派");
    assert_eq!(r.sys.w().starts.len(), 1);
    r.tick_after(SEC);
    assert!(!spent.exists(), "到了 5 分鐘還沒開始再派");
    r.until_running(job, run);
    let row = r.row(job, run).unwrap();
    assert_eq!((row.tries, row.next_at), (2, None));
    assert!(row.started_at.unwrap() > first, "再派沒換開始查的時間");
    assert_eq!(r.sys.w().starts.len(), 2);
    // 從第一次算已經超過 20 分鐘、從這次算還沒：不算查太久。
    r.tick_after(16 * MIN);
    assert_eq!(r.state(job, run), State::Running, "再派那次提早被當成逾時");
    r.found(job, run, "判斷：碰巧\n重試");
    r.tick();
    let row = r.row(job, run).unwrap();
    assert_eq!(
        (row.state, row.verdict, row.tries),
        (State::Done, Some(Verdict::Again), 2)
    );
}

/// Claude Code 起不來、沒登入也會在結果裡留下錯誤，但等 5 分鐘不會好：只派一次，記沒查出來、算查的這一套自己的。
#[test]
fn startup_failure_and_no_login_are_sent_once() {
    let no_login = json!({"terminal_reason": "api_error", "api_error": "no_credential"});
    for (name, err) in [("startup", startup_failure()), ("no-login", no_login)] {
        let mut r = rig(name, quick);
        let (job, run) = r.stopped();
        r.until_running(job, run);
        r.ai_error(job, run, err);
        r.sys.w().alive.remove(&r.unit(job));
        r.tick();
        r.tick_after(RETRY + MIN);
        let row = r.row(job, run).unwrap();
        assert_eq!(
            (row.state, row.fault, row.tries),
            (State::GaveUp, Some(Fault::Own), 1),
            "{name}：{row:?}"
        );
        assert!(row.why.unwrap().contains("Claude Code 出錯"), "{name}");
        assert_eq!(r.sys.w().starts.len(), 1, "{name}：派了第二次");
    }
}

/// 斷線一直沒好：每 5 分鐘派一次，停下滿 30 分鐘還沒查成就記沒查出來、算外面的原因，原因帶上一次的錯；不再派。
#[test]
fn thirty_minutes_is_the_cap() {
    let mut r = rig("cap", quick);
    let (job, run) = r.stopped();
    let end = r.t + 30 * MIN;
    while r.t < end + 10 * MIN {
        match r.state(job, run) {
            State::Running => r.outage(job, run),
            State::GaveUp => break,
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(5));
        r.tick_after(10 * SEC);
    }
    let row = r.row(job, run).unwrap();
    assert_eq!(
        (row.state, row.fault),
        (State::GaveUp, Some(Fault::Outside)),
        "{row:?}"
    );
    let why = row.why.unwrap();
    assert!(
        why.contains("停下滿 30 分鐘還沒查成；上一次：連不上 AI 伺服器（連線斷了）"),
        "{why}"
    );
    assert!(r.t <= end + MIN, "滿 30 分鐘還在派：{}", (r.t - end) / SEC);
    let sent = r.sys.w().starts.len();
    assert!((5..=7).contains(&sent), "30 分鐘內派了 {sent} 次");
    assert_eq!(row.tries as usize, sent);
    r.tick_after(RETRY);
    assert_eq!(r.sys.w().starts.len(), sent, "放手後又派了");

    // 第 29 分鐘派出去的那次照樣查，過了 30 分鐘才交「連不上」：同一輪就放手，不改回等著。
    // 查多久收掉拉長到 40 分鐘，才有第 31 分鐘還在查的那次。
    let mut r = rig("cap-late", quick);
    r.cfg.checkups.as_mut().unwrap().limit = Duration::from_secs(40 * 60);
    r.restart();
    let (job, run) = r.stopped();
    r.until_running(job, run);
    r.tick_after(31 * MIN);
    r.outage(job, run);
    r.tick();
    let row = r.row(job, run).unwrap();
    assert_eq!(
        (row.state, row.fault),
        (State::GaveUp, Some(Fault::Outside)),
        "{row:?}"
    );
    assert!(
        row.why
            .unwrap()
            .contains("停下滿 30 分鐘還沒查成；上一次：連不上")
    );
}

/// 撞額度照平常 AI 格子：派工單開著撞額度開關，交撞額度後帳號記停、那一列改回等著；
/// 帳號停著時過了 5 分鐘也不派，額度恢復後才派。撞了不算查的這一套自己的。
#[test]
fn quota_hit_stops_the_account_and_sends_again() {
    let mut r = rig("quota", quick);
    r.cfg.quota_pause = true;
    r.restart();
    let (job, run) = r.stopped();
    r.until_running(job, run);
    let dir = check_dir(&r.runs, job);
    assert!(
        read_order(&dir).unwrap().unwrap().quota_pause,
        "查的 AI 的派工單沒開撞額度開關"
    );
    let resets = r.t + 20 * MIN;
    let f: Finish = serde_json::from_value(json!({
        "format": foreman::worker::message::FORMAT, "run": run, "outcome": {"kind": "quota_hit"},
        "account": "a@example.com",
        "quota": {"status": "rejected", "resets_at": resets, "raw": "測試：用量上限"},
    }))
    .unwrap();
    r.answer_with(job, &f);
    r.sys.w().alive.remove(&r.unit(job));
    r.tick();
    let row = r.row(job, run).unwrap();
    assert_eq!((row.state, row.fault), (State::Todo, None), "{row:?}");
    assert!(r.why(job, run).contains("撞到額度"));
    let accounts = Reader::open(&r.db).unwrap().accounts().unwrap();
    let a = accounts
        .iter()
        .find(|a| a.account == "a@example.com")
        .expect("帳號沒記");
    assert!(a.stopped.is_some(), "撞額度帳號沒停：{a:?}");
    r.tick_after(RETRY + MIN);
    r.tick();
    assert_eq!(r.state(job, run), State::Todo, "帳號停著就派了");
    assert_eq!(r.sys.w().starts.len(), 1);
    r.t = resets;
    r.until_running(job, run);
    assert_eq!(r.sys.w().starts.len(), 2);
}

/// 再派前上一次試的工人交完結果還沒退出：不當成還在查，請它收、等它不在才派，同一件不會同時有兩個查的工人。
#[test]
fn a_spent_worker_is_waited_for() {
    let mut r = rig("spent", quick);
    let (job, run) = r.stopped();
    r.until_running(job, run);
    let unit = r.unit(job);
    r.sys.w().stubborn.insert(unit.clone());
    r.ai_error(job, run, outage());
    r.tick();
    assert_eq!(r.state(job, run), State::Todo);
    for _ in 0..3 {
        r.tick_after(RETRY);
        assert_eq!(r.state(job, run), State::Todo, "把交完結果的工人當成還在查");
    }
    assert_eq!(r.sys.w().starts.len(), 1, "上一次的工人還在就派了");
    assert!(r.sys.w().stops.contains(&unit), "上一次的工人沒請它收");
    r.sys.w().stubborn.clear();
    r.sys.w().alive.remove(&unit);
    r.until_running(job, run);
    assert_eq!(r.sys.w().starts.len(), 2);
    assert_eq!(r.row(job, run).unwrap().tries, 2);
}

/// 查的這一套自己連續 3 次沒查成：頁頂多一則（最近那次是哪件、原因）；中間夾一筆外面原因的照樣響；
/// 下一次查出來就沒了。只有 2 次自己的、或最早那次滿 7 天：沒有。
#[test]
fn three_own_failures_raise_an_alert() {
    let mut r = rig("alert", quick);
    let (j1, r1) = r.own_failure();
    r.own_failure();
    assert_eq!(r.alert(0), None, "2 次就響了");
    r.outside_failure();
    assert_eq!(r.alert(0), None, "外面的原因算進去了");
    let first = r.row(j1, r1).map(|c| c.at);
    let (job, _) = r.own_failure();
    let raw = r.alert(0).expect("連續 3 次沒提醒");
    assert!(
        raw.starts_with("調查停止原因的 AI 已連續 3 次未查出原因"),
        "{raw}"
    );
    assert!(
        raw.contains(&format!(
            "最近一次為工作 #{job}「會停下的那件」：Claude Code 出錯"
        )),
        "{raw}"
    );
    assert!(raw.contains("settings_invalid"), "{raw}");
    let home = foreman::web::data::home(&Reader::open(&r.db).unwrap(), r.t).unwrap();
    let since = home["health"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["raw"] == raw)
        .unwrap()["since"]
        .clone();
    assert_eq!(since.as_i64(), first, "since 不是 3 次裡最早那次");
    // 只讓最早那次剛好滿 7 天（另外兩次還在 7 天內）：就不算。
    let week = 7 * 24 * 60 * MIN;
    let just_out = first.unwrap() + week + 1 - r.t;
    assert!(r.alert(just_out - 2).is_some(), "最早那次還沒滿 7 天就收了");
    assert_eq!(r.alert(just_out), None, "7 天前的算進去了");
    r.checked();
    assert_eq!(r.alert(0), None, "查出來了還在");
}

/// 斷線一小時、期間停 3 件：每件都等到停下滿 30 分鐘才放手，算外面的原因，頁頂沒有提醒。
#[test]
fn an_hour_outage_raises_no_alert() {
    let mut r = rig("hour", quick);
    let mut stops = Vec::new();
    let end = r.t + 60 * MIN;
    while r.t < end {
        if stops.len() < 3 && (r.t - at(0)) % (15 * MIN) < 10 * SEC {
            stops.push(r.stopped());
        }
        for &(job, run) in &stops {
            if r.state(job, run) == State::Running {
                r.outage(job, run);
            }
        }
        std::thread::sleep(Duration::from_millis(2));
        r.tick_after(10 * SEC);
    }
    assert_eq!(stops.len(), 3);
    for (job, run) in stops {
        let row = r.row(job, run).unwrap();
        assert_eq!(
            (row.state, row.fault),
            (State::GaveUp, Some(Fault::Outside)),
            "{row:?}"
        );
    }
    assert_eq!(r.alert(0), None);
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
    // 停在 AI 格子判不過：程式不重跑，最後一行寫為什麼。
    assert_eq!(
        r.checkup_part(job),
        "另一個 AI 查到（這是它的看法，原本的原因照舊在上面）\n  判斷：再跑一次多半會過\n  查到：紅的是凍住的工人\n  建議：按〔重試〕\n  程式沒自己動手：由 AI 判定未通過，重新執行等於由另一個 AI 重新判定\n"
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
        "UPDATE checkups SET state = 'gave_up', why = '查超過 20 分鐘', found = '看了測試紀錄', fault = 'own' \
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

/// 這次控制程式不派人查（假 AI、沒帶 `--ai claude`）：巡一輪就把還沒查的那一列記成沒查出來（外面的原因），
/// 工作照常列給你，不會掛著「另一個 AI 在查」藏到最晚。拿掉 `nobody_checks`，那一列一直是 todo、網頁一直是 checking。
#[test]
fn nobody_checks_gives_up_at_once() {
    let mut r = rig("nobody-checks", quick);
    r.cfg.checkups = None;
    r.restart();
    let (job, run) = r.stopped();
    let home = |r: &Rig| foreman::web::data::home(&Reader::open(&r.db).unwrap(), r.t).unwrap();
    let state = |r: &Rig| {
        let h = home(r);
        let j = h["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["id"] == job)
            .cloned()
            .unwrap();
        j["state"].as_str().unwrap().to_string()
    };
    assert_eq!(state(&r), "checking", "巡之前還沒人收");
    r.tick();
    assert_eq!(r.state(job, run), State::GaveUp);
    assert_eq!(r.fault(job, run), Some(Fault::Outside));
    assert!(
        r.why(job, run).contains("--ai claude"),
        "{}",
        r.why(job, run)
    );
    assert_eq!(state(&r), "failed", "沒人會查，照常列給你");
}

/// 不派人查、停下後還沒巡就按了重試：那一列照正常模式記略過，不算沒查出來。
#[test]
fn nobody_checks_skips_a_retried_stop() {
    let mut r = rig("nobody-checks-retried", quick);
    r.cfg.checkups = None;
    r.restart();
    let (job, run) = r.stopped();
    r.retried(job, run);
    r.tick();
    assert_eq!(r.state(job, run), State::Skipped);
}
