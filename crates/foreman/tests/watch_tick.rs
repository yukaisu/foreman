//! 控制程式看著工人（`worker::watch::Watcher`）：起工人、收結果與回報、工人不見了或卡住時確認停了才重派。
//!
//! 邊界：
//! - 假的：系統（`Sys`，記下被叫了什麼，由測試決定哪些單位算活著、問不問得到、起不起得來）、時間（`FakeClock`，
//!   寫入與巡查讀同一個值）、工人寫的檔（測試自己寫結果檔與回報檔扮演工人）。
//! - 真的：資料檔（暫存資料夾裡開、起寫入的執行緒）、`decide`、巡查（`Engine`）、`Watcher` 本身；
//!   AI 的資料夾、歸屬記號、對話編號紀錄檔都是真的檔，搬開也是真的改名。
//! - 函式名開頭的 `row_N` 是列號，程式註解裡「第 N 列會紅」指的就是它。
//!
//! 保護不到：真的經過系統起與砍（單位名跟系統列出來的一字不差、系統還在收的算活著，在 tests/worker_name.rs、
//! tests/worker_service.rs；真的砍工人不會同時跑兩個 AI，在 tests/worker_kill.rs）；真的工人與假 AI 怎麼寫檔（tests/worker_run.rs）；
//! 工人真的照派工單的 `cwd`、`interrupted`、`env_remove` 做事（tests/worker_launch.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod exec_file;
mod store_common;

use engine_common::{AI1, AI1_LIMIT, CRASH5, FakeClock, at, log_path, started, tables_dir};
use foreman::cmd_run::Troubles;
use foreman::engine::outside::AppendLog;
use foreman::engine::program::message::{self as program_message, ProgramFinish, ProgramOutcome};
use foreman::engine::program::workspace::rerun_mark;
use foreman::engine::{self, Dispatch, Engine};
use foreman::guard::prints::before_path;
use foreman::guard::{ASKS_FILE, AskLine, Layer, Place, PlaceKind, append_ask};
use foreman::store::MarkAct;
use foreman::store::chat::{AiSaid, Heard};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, By, Changed, JobId, Ledger, LedgerAct, Millis, NewJob, ProcId, Project, Read, RunRow,
    TidyState, TidyWrite,
};
use foreman::worker::collect::base_dir;
use foreman::worker::gate as watch_gate;
use foreman::worker::helpers::{EndFrom, HELPERS_FILE, HelperEnd, HelperLine};
use foreman::worker::message::{
    AiKind, BEAT_FILE, Beat, CollectKind, FORMAT, Finish, FormSaid, HeardFile, ORDER_FILE, Order,
    Outcome, Quota, QuotaWindow, RESULT_FILE, SAY_DIR, append_ai_said, read_order, run_dir,
    write_beat, write_finish, write_heard, write_order,
};
use foreman::worker::service::{
    STOP_GRACE, ServiceError, Services, Started, Systemd, WorkerCommand,
};
use foreman::worker::talks::talks_path;
use foreman::worker::watch::{self, Config, Watcher};
use foreman::workspace::Places;
use foreman_core::decide::{Event, Status, Why};
use foreman_core::snapshot::freeze;
use foreman_core::table::FileError;
use rusqlite::Connection;
use serde_json::json;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use store_common::{bring_in_and_start, drop_job, dump, move_to, send, snapshot_of, temp_dir};

const P: Actor = Actor::Program;
const SEC: Millis = 1_000;

/// 兩格 AI。
const AI2: &str = r#"title = "兩格 AI"
name = "ai2"
format = 1

[[step]]
id = "x"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "y"
kind = "ai"
prompt = "p/a.md"
"#;

/// 一格 AI 加一個關卡，退回到那格 AI。
const AI_GATE: &str = r#"title = "AI 加關卡"
name = "ai-gate"
format = 1

[[step]]
id = "x"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "ok"
kind = "gate"
title = "核准"
reject_to = "x"
"#;

/// 假的系統。
#[derive(Default)]
struct World {
    alive: BTreeSet<String>,
    /// 全部問不到。
    unreachable: bool,
    /// 只有「列出活著的」問不到，起、收、砍照常。
    list_fails: bool,
    /// 接下來幾次起不來。
    start_fails: u32,
    /// 接下來幾次起的時候回錯、其實起來了（等太久沒回應的那種）。
    start_lies: u32,
    /// 接下來幾次請收失敗。
    stop_fails: u32,
    /// 強制砍一直失敗。
    kill_fails: bool,
    /// 說過幾次「新的一輪」。
    rounds: u32,
    /// 問過「哪些還活著」幾次。
    alive_asked: u32,
    /// 五個動作合計被叫幾次（`spent` 回它）。
    calls: u64,
    starts: Vec<String>,
    commands: Vec<Vec<OsString>>,
    stops: Vec<String>,
    kills: Vec<String>,
    /// 下一次起成功之後馬上做的事（擺「起了之後、記借出之前」的局面）。
    on_start: Option<Box<dyn FnOnce()>>,
    /// 單位 → 主程序。在 `alive` 裡卻不在這裡的，是主程序已經結束、系統正在收的。
    procs: BTreeMap<String, ProcId>,
    /// 只有「問主程序」問不到。
    procs_fail: bool,
    /// 問過主程序幾次。
    procs_asked: u32,
    /// 下一個發出去的程序編號。
    next_pid: u32,
}

impl World {
    /// 發一支新的主程序（編號與啟動時間都不重複）。
    fn new_proc(&mut self) -> ProcId {
        self.next_pid += 1;
        ProcId {
            pid: 4000 + self.next_pid,
            started: 1_000_000 * u64::from(self.next_pid),
        }
    }
}

#[derive(Clone, Default)]
struct Sys(Rc<RefCell<World>>);

impl Sys {
    fn w(&self) -> std::cell::RefMut<'_, World> {
        self.0.borrow_mut()
    }
}

impl Services for Sys {
    fn start(&self, unit: &str, cmd: &WorkerCommand) -> Result<Started, ServiceError> {
        let hook = {
            let mut w = self.w();
            w.calls += 1;
            if w.unreachable {
                return Err(ServiceError("測試：問不到".to_string()));
            }
            if w.start_fails > 0 {
                w.start_fails -= 1;
                return Err(ServiceError("測試：起不來".to_string()));
            }
            if w.alive.contains(unit) {
                return Ok(Started::AlreadyThere);
            }
            w.starts.push(unit.to_string());
            w.commands.push(cmd.argv.clone());
            w.alive.insert(unit.to_string());
            let p = w.new_proc();
            w.procs.insert(unit.to_string(), p);
            if w.start_lies > 0 {
                w.start_lies -= 1;
                return Err(ServiceError("測試：等太久".to_string()));
            }
            w.on_start.take()
        };
        if let Some(hook) = hook {
            hook();
        }
        Ok(Started::Started)
    }

    fn stop(&self, unit: &str) -> Result<(), ServiceError> {
        let mut w = self.w();
        w.calls += 1;
        if w.unreachable {
            return Err(ServiceError("測試：問不到".to_string()));
        }
        if w.stop_fails > 0 {
            w.stop_fails -= 1;
            return Err(ServiceError("測試：請收失敗".to_string()));
        }
        w.stops.push(unit.to_string());
        Ok(())
    }

    fn kill(&self, unit: &str) -> Result<(), ServiceError> {
        let mut w = self.w();
        w.calls += 1;
        if w.unreachable {
            return Err(ServiceError("測試：問不到".to_string()));
        }
        if w.kill_fails {
            return Err(ServiceError("測試：砍的時候沒回應".to_string()));
        }
        w.kills.push(unit.to_string());
        Ok(())
    }

    fn alive(&self, prefix: &str) -> Result<Vec<String>, ServiceError> {
        let mut w = self.w();
        w.alive_asked += 1;
        w.calls += 1;
        if w.unreachable || w.list_fails {
            return Err(ServiceError("測試：問不到".to_string()));
        }
        Ok(w.alive
            .iter()
            .filter(|u| u.starts_with(prefix))
            .cloned()
            .collect())
    }

    fn procs(&self, prefix: &str) -> Result<BTreeMap<String, ProcId>, ServiceError> {
        let mut w = self.w();
        w.procs_asked += 1;
        w.calls += 1;
        if w.unreachable || w.procs_fail {
            return Err(ServiceError("測試：問不到主程序".to_string()));
        }
        Ok(w.alive
            .iter()
            .filter(|u| u.starts_with(prefix))
            .filter_map(|u| w.procs.get(u).map(|p| (u.clone(), *p)))
            .collect())
    }

    fn spent(&self) -> (u64, std::time::Duration) {
        (self.w().calls, std::time::Duration::ZERO)
    }

    fn new_round(&self) {
        self.w().rounds += 1;
    }
}

/// 一份資料檔、假的系統、巡查（裡面的 hand 是 `Watcher`）。時間從 `at(0)` 起，`tick` 每次往後一秒。
struct Rig {
    db: PathBuf,
    runs: PathBuf,
    _writer: Writer,
    h: Handle,
    clock: FakeClock,
    sys: Sys,
    engine: Engine<Handle, Watcher<Sys>, AppendLog>,
    t: Millis,
    /// 給了的話，假 AI 換成真的 foreman 程式、讀帳號時回這個（`fake-ai account` 印 `FOREMAN_FAKE_ACCOUNT`）。
    account: Option<String>,
}

/// AI 的資料夾放在執行資料夾旁邊的 `work/`。
fn work_root(runs: &Path) -> PathBuf {
    runs.with_file_name("work")
}

fn config(runs: &Path) -> Config {
    let mut c = Config::new(
        runs.to_path_buf(),
        work_root(runs),
        vec!["/opt/foreman".into(), "worker".into()],
        vec!["/opt/foreman".to_string(), "fake-ai".to_string()],
    );
    // 編輯器那關讀的登記資料夾：一律放暫存資料夾（不在就當成沒開著），不讀這台機器真的登記。
    c.editor_sessions = Some(sessions_dir(runs));
    c
}

/// 假造的 Claude Code 登記資料夾（`worker/editor.rs`）。
fn sessions_dir(runs: &Path) -> PathBuf {
    runs.with_file_name("sessions")
}

/// 同 `config`，`account` 給了的話讀現在登入誰時真的跑一次 `foreman fake-ai account`、回它（起 AI 前那幾關要讀）。
fn config_as(runs: &Path, account: Option<&str>) -> Config {
    let mut c = config(runs);
    if let Some(a) = account {
        c.ai_argv = vec![
            env!("CARGO_BIN_EXE_foreman").to_string(),
            "fake-ai".to_string(),
        ];
        c.ai_env
            .insert("FOREMAN_FAKE_ACCOUNT".to_string(), a.to_string());
        c.ai_env.insert(
            "FOREMAN_FAKE_ACCOUNT_LOG".to_string(),
            account_log(runs).to_string_lossy().into_owned(),
        );
    }
    c
}

/// 假 AI 每被問一次「現在登入誰」就在這個檔加一行（`fake_ai.rs`）。
fn account_log(runs: &Path) -> std::path::PathBuf {
    runs.with_file_name("account-reads")
}

/// 到現在問過幾次「現在登入誰」。
fn account_reads(r: &Rig) -> usize {
    std::fs::read_to_string(account_log(&r.runs)).map_or(0, |t| t.lines().count())
}

fn rig(name: &str) -> Rig {
    rig_program(name, None)
}

/// 同 `rig`，派工單的 AI 程式由換版那一格給（`program`）。
fn rig_program(name: &str, program: Option<watch::AiProgram>) -> Rig {
    rig_with(name, program, None)
}

/// 同 `rig`，讀現在登入誰時回 `account`（見 `config_as`）。
fn rig_account(name: &str, account: &str) -> Rig {
    rig_with(name, None, Some(account))
}

fn rig_with(name: &str, program: Option<watch::AiProgram>, account: Option<&str>) -> Rig {
    rig_config(name, account, |c| c.ai_program = program)
}

/// 同 `rig`，設定由 `change` 改過。
fn rig_config(name: &str, account: Option<&str>, change: impl FnOnce(&mut Config)) -> Rig {
    let dir = temp_dir(&format!("watch-{name}"));
    let (db, runs) = (dir.join("foreman.db"), dir.join("runs"));
    std::fs::create_dir_all(&runs).unwrap();
    let clock = FakeClock::new(at(0));
    let writer = Writer::open(&db, clock.clock()).unwrap();
    let h = writer.handle();
    let sys = Sys::default();
    let mut config = config_as(&runs, account);
    change(&mut config);
    let watcher = Watcher::new(h.clone(), Reader::open(&db).unwrap(), sys.clone(), config).unwrap();
    // 一輪處理要做的事不設上限：這支測的是巡查交工人、收工人的每一列情況、不是一輪上限；上限與輪流起頭由 engine_claim 第 9～11 列專門測。
    // 設了上限的話機器忙時一輪做不完、留到下一輪，「巡固定幾輪就要全部到位」的列會偶爾紅（2026-12-15 switch_forty 實測）。
    let engine = Engine::new(
        h.clone(),
        Reader::open(&db).unwrap(),
        watcher,
        AppendLog::new(log_path(&db)),
        tables_dir(&db),
    )
    .with_claim_budget(std::time::Duration::MAX);
    Rig {
        db,
        runs,
        _writer: writer,
        h,
        clock,
        sys,
        engine,
        t: at(0),
        account: account.map(str::to_string),
    }
}

impl Rig {
    /// 控制程式重開：巡查與裡面看著工人的都換成新的（記憶體裡的全忘），資料檔、假系統、時間照舊。
    fn restart(&mut self) {
        let watcher = self.fresh();
        // 同上：不設一輪上限。
        self.engine = Engine::new(
            self.h.clone(),
            Reader::open(&self.db).unwrap(),
            watcher,
            AppendLog::new(log_path(&self.db)),
            tables_dir(&self.db),
        )
        .with_claim_budget(std::time::Duration::MAX);
    }

    /// 「叫 AI 做執行 `run`」那筆擺回沒標做完（控制程式記了借出、還沒標做完就被砍）。
    fn unmark_run(&self, job: JobId, run: u64) {
        let n = Connection::open(&self.db)
            .unwrap()
            .execute(
                "UPDATE effects SET done_at = NULL WHERE job_id = ?1 AND kind = 'run' \
                 AND json_extract(effect, '$.run') = ?2",
                rusqlite::params![job, i64::try_from(run).unwrap()],
            )
            .unwrap();
        assert_eq!(n, 1, "工作 {job} 執行 {run} 沒有叫 AI 做那一筆");
    }

    /// 假系統裡這個單位現在的主程序。
    fn proc_now(&self, job: JobId, run: u64) -> Option<ProcId> {
        let u = self.unit(job, run);
        self.sys.w().procs.get(&u).copied()
    }

    /// 把系統裡這個單位的主程序換成 `p`（同名的換了一支）。
    fn swap_proc(&self, job: JobId, run: u64, p: ProcId) {
        let u = self.unit(job, run);
        self.sys.w().procs.insert(u, p);
    }

    /// 這個單位還在名單上，但主程序已經不在（系統正在收）。
    fn draining(&self, job: JobId, run: u64) {
        let u = self.unit(job, run);
        self.sys.w().procs.remove(&u);
    }

    /// 上一輪的錯裡有沒有含這段字的。
    fn has_error(&self, part: &str) -> bool {
        self.w().errors.iter().any(|e| e.contains(part))
    }

    /// 另一個看著工人的（像控制程式重開了），跟巡查裡那個共用同一個假系統與資料檔。
    fn fresh(&self) -> Watcher<Sys> {
        let reader = Reader::open(&self.db).unwrap();
        let config = config_as(&self.runs, self.account.as_deref());
        Watcher::new(self.h.clone(), reader, self.sys.clone(), config).unwrap()
    }

    /// 開一件開出來就在本週並開始走的工作。
    fn open(&self, table: &str) -> JobId {
        self.open_new(started(table, "工作"))
    }

    fn open_new(&self, new: NewJob) -> JobId {
        self.h.open_job(new).unwrap()
    }

    /// 時間往後一秒再巡一輪。
    fn tick(&mut self) -> engine::Report {
        self.tick_after(SEC)
    }

    fn tick_after(&mut self, gap: Millis) -> engine::Report {
        self.t += gap;
        self.clock.set(self.t);
        self.engine.tick(self.t).unwrap()
    }

    /// 巡 `n` 輪（每輪一秒）。
    fn ticks(&mut self, n: usize) {
        for _ in 0..n {
            self.tick();
        }
    }

    /// 巡查裡那個看著工人的，上一輪的報告。
    fn w(&self) -> watch::Report {
        self.engine.hand().last().clone()
    }

    fn unit(&self, job: JobId, run: u64) -> String {
        self.engine.hand().names().unit(job, run)
    }

    fn dir(&self, job: JobId, run: u64) -> PathBuf {
        run_dir(&self.runs, job, run)
    }

    /// 這件工作的 AI 資料夾。
    fn work(&self, job: JobId) -> PathBuf {
        work_root(&self.runs).join(format!("j{job}"))
    }

    /// 執行 `run` 的派工單。
    fn order(&self, job: JobId, run: u64) -> Order {
        read_order(&self.dir(job, run))
            .unwrap()
            .unwrap_or_else(|| panic!("工作 {job} 執行 {run} 沒有派工單"))
    }

    fn created_at(&self, job: JobId) -> Millis {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(r) => r.row.created_at,
            Read::Unreadable(u) => panic!("工作 {} 讀不回來", u.id),
        }
    }

    /// 這件工作最後一次執行的編號。
    fn last_run(&self, job: JobId) -> u64 {
        Reader::open(&self.db)
            .unwrap()
            .runs(job)
            .unwrap()
            .iter()
            .map(|r| r.run)
            .max()
            .unwrap()
    }

    /// 扮演工人交結果。
    fn finish(&self, job: JobId, run: u64, outcome: Outcome) {
        self.finish_as(job, run, outcome, None);
    }

    /// 扮演工人交結果，結果檔帶帳號。
    fn finish_as(&self, job: JobId, run: u64, outcome: Outcome, account: Option<&str>) {
        self.finish_quota(job, run, outcome, account, None);
    }

    /// 扮演工人交結果，結果檔帶帳號與額度。
    fn finish_quota(
        &self,
        job: JobId,
        run: u64,
        outcome: Outcome,
        account: Option<&str>,
        quota: Option<Quota>,
    ) {
        self.finish_with(job, run, |f| Finish {
            outcome,
            account: account.map(str::to_string),
            quota,
            ..f
        });
    }

    /// 扮演工人交結果，`set` 改要改的那幾欄。
    fn finish_with(&self, job: JobId, run: u64, set: impl FnOnce(Finish) -> Finish) {
        let dir = self.dir(job, run);
        std::fs::create_dir_all(&dir).unwrap();
        let f = Finish {
            model: None,
            model_asked: None,
            format: FORMAT,
            run: Some(run),
            outcome: passed(),
            conversation_id: None,
            ai_error: None,
            api_key_source: None,
            result_line_at: None,
            account: None,
            compactions: 0,
            no_model_rules: false,
            quota: None,
            files_said: None,
            files_check: None,
            criteria_said: None,
            criteria_check: None,
            criteria_version: None,
            quote_first_gaps: Vec::new(),
            form: None,
            mockup_files: Vec::new(),
            to_user: Vec::new(),
            prevent: None,
            changed: None,
            compared: false,
            again: Vec::new(),
            unreadable: false,
        };
        write_finish(&dir, &set(f)).unwrap();
    }

    /// 扮演工人回報。
    fn beat(&self, job: JobId, run: u64, seq: u64, last_output_at: Option<Millis>) {
        self.beat_as(job, run, seq, last_output_at, None);
    }

    /// 扮演工人回報，回報帶帳號。
    fn beat_as(
        &self,
        job: JobId,
        run: u64,
        seq: u64,
        last_output_at: Option<Millis>,
        account: Option<&str>,
    ) {
        let dir = self.dir(job, run);
        std::fs::create_dir_all(&dir).unwrap();
        let b = Beat {
            model: None,
            model_asked: None,
            format: FORMAT,
            seq,
            at: self.t,
            ai_alive: true,
            last_output_at,
            account: account.map(str::to_string),
            quota: None,
            doing: None,
            repeats: Vec::new(),
        };
        write_beat(&dir, &b).unwrap();
    }

    /// 這個單位不在了（被砍、自己結束）。
    fn die(&self, job: JobId, run: u64) {
        let u = self.unit(job, run);
        let mut w = self.sys.w();
        w.alive.remove(&u);
        w.procs.remove(&u);
    }

    /// 這個單位活著，主程序是新發的一支；回那一支。
    fn alive(&self, job: JobId, run: u64) -> ProcId {
        let u = self.unit(job, run);
        let mut w = self.sys.w();
        let p = w.new_proc();
        w.alive.insert(u.clone());
        w.procs.insert(u, p);
        p
    }

    fn starts(&self) -> Vec<String> {
        self.sys.w().starts.clone()
    }

    fn stops_of(&self, job: JobId, run: u64) -> usize {
        let u = self.unit(job, run);
        self.sys.w().stops.iter().filter(|s| **s == u).count()
    }

    fn kills_of(&self, job: JobId, run: u64) -> usize {
        let u = self.unit(job, run);
        self.sys.w().kills.iter().filter(|s| **s == u).count()
    }

    fn status(&self, job: JobId) -> Status {
        engine_common::status(&self.db, job)
    }

    /// 歷史裡每一筆的種類。
    fn kinds(&self, job: JobId) -> Vec<String> {
        Reader::open(&self.db)
            .unwrap()
            .history(job)
            .unwrap()
            .into_iter()
            .map(|r| {
                let v = serde_json::to_value(&r.note).unwrap();
                v["kind"].as_str().unwrap().to_string()
            })
            .collect()
    }

    fn count(&self, job: JobId, kind: &str) -> usize {
        self.kinds(job).iter().filter(|k| *k == kind).count()
    }

    fn run_row(&self, job: JobId, run: u64) -> RunRow {
        Reader::open(&self.db)
            .unwrap()
            .runs(job)
            .unwrap()
            .into_iter()
            .find(|r| r.run == run)
            .unwrap_or_else(|| panic!("工作 {job} 沒有執行 {run} 那一列"))
    }

    /// 停下等你的原因。
    fn why(&self, job: JobId) -> String {
        match self.status(job) {
            Status::WaitingYou {
                why: Why::Broken { reason, .. },
                ..
            } => reason,
            other => panic!("工作 {job} 沒有因為沒做完停下等你：{other:?}"),
        }
    }

    fn version(&self, job: JobId) -> (i64, Millis) {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            Read::Ok(r) => (r.row.version, r.row.updated_at),
            Read::Unreadable(u) => (u.version, u.updated_at),
        }
    }
}

fn passed() -> Outcome {
    Outcome::Passed { children: None }
}

#[test]
fn row_01_start_writes_order_lends_and_does_not_start_twice() {
    let mut r = rig("r01");
    let job = r.open(AI1);
    r.tick();
    let order = read_order(&r.dir(job, 1)).unwrap().unwrap();
    assert_eq!(order.prompt, "做一件事", "提示詞是凍結那份的原文");
    assert_eq!(
        (order.job, order.run, order.step, order.entry),
        (job, 1, 0, 1)
    );
    assert_eq!(order.step_name, "x");
    assert_eq!(order.ai.argv, vec!["/opt/foreman", "fake-ai"]);
    assert_eq!(r.starts(), vec![r.unit(job, 1)]);
    let cmd = r.sys.w().commands[0].clone();
    assert_eq!(cmd[..2], [OsString::from("/opt/foreman"), "worker".into()]);
    assert_eq!(cmd[2], r.dir(job, 1).into_os_string(), "執行資料夾接在最後");
    let row = r.run_row(job, 1);
    assert_eq!(row.worker.as_deref(), Some(r.unit(job, 1).as_str()));
    assert_eq!(row.lease_until, Some(r.t + 60 * SEC));
    assert_eq!(r.w().started, 1);
    // 再交一次（像控制程式在標做完之前被砍）：活著的就是這次的，只補記、不起第二個。
    let mut again = r.fresh();
    assert_eq!(again.start_worker(r.t, job, 0, 1, 1), Dispatch::Done);
    assert_eq!(r.starts().len(), 1);
}

#[test]
fn row_02_next_step_waits_until_old_worker_is_gone() {
    let mut r = rig("r02");
    let job = r.open(AI2);
    r.tick();
    r.finish(job, 1, passed());
    // 收結果、走到第 1 格（叫 AI 做第 1 格那筆下一輪才領）。舊單位還活著。
    r.tick();
    assert_eq!(r.status(job), Status::Running { step: 1, run: 2 });
    for round in 1..=2 {
        r.tick();
        assert_eq!(
            r.starts().len(),
            1,
            "第 {round} 輪舊工人還活著的那一輪就起了下一格的工人"
        );
        assert_eq!(r.w().not_yet, 1, "第 {round} 輪舊的還活著，要回還不行");
    }
    assert_eq!(r.stops_of(job, 1), 1, "舊的只被請收一次");
    r.die(job, 1);
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job, 1), r.unit(job, 2)]);
}

#[test]
fn row_03_lost_three_times_redispatches_fourth_stops() {
    let mut r = rig("r03");
    let job = r.open(AI1);
    r.tick();
    for run in 1..=4 {
        r.die(job, run);
        r.tick(); // 判不見、送出去
        r.tick(); // 領新的那筆、起新工人
    }
    assert_eq!(r.count(job, "worker_lost"), 4);
    assert_eq!(r.count(job, "entered"), 4, "前三次各換一個執行編號重做");
    assert_eq!(r.starts().len(), 4);
    assert!(r.why(job).contains("連續不見 4 次"), "{}", r.why(job));
}

#[test]
fn row_04_gone_with_result_is_finished_not_lost() {
    let mut r = rig("r04");
    let job = r.open(AI1);
    r.tick();
    r.finish(job, 1, passed());
    r.die(job, 1);
    r.tick();
    assert_eq!(r.status(job), Status::Done);
    assert_eq!(r.count(job, "worker_lost"), 0);
}

#[test]
fn row_05_stuck_worker_is_asked_to_stop_after_lease_and_only_then_replaced() {
    let mut r = rig("r05");
    let job = r.open(AI1);
    r.tick();
    r.ticks(60);
    assert_eq!(r.stops_of(job, 1), 0, "期限還沒過");
    r.tick();
    assert_eq!(r.stops_of(job, 1), 1, "過期那一輪請收");
    assert_eq!(r.w().lease_expired_alive, 1);
    r.ticks(10);
    assert_eq!(r.starts().len(), 1, "還活著的每一輪都沒有起新的");
    assert_eq!(r.count(job, "worker_lost"), 0);
    r.die(job, 1);
    r.tick();
    r.tick();
    assert_eq!(r.count(job, "worker_lost"), 1);
    assert_eq!(r.starts().len(), 2);
}

/// 第 6 列：請收之後一直活著。
fn stuck_and_retried(name: &str) -> (Rig, JobId) {
    let mut r = rig(name);
    let job = r.open(AI1);
    r.tick();
    r.ticks(61); // 過期，第一次請收
    r.ticks(29);
    assert_eq!(r.kills_of(job, 1), 0);
    r.tick();
    assert_eq!(r.kills_of(job, 1), 1, "請收滿 30 秒強制砍一次");
    assert!(r.why(job).contains("工人收不掉"), "{}", r.why(job));
    // 你按再試：發新編號與一筆叫 AI 做。
    send(&r.h, job, Event::Retry { run: 2 }, P).unwrap();
    (r, job)
}

#[test]
fn row_06_unkillable_worker_halts_and_retry_does_not_start_a_second() {
    let (mut r, job) = stuck_and_retried("r06");
    // 第一次回還不行那一輪起算，滿 30 秒（第 31 輪）才強制砍。
    for _ in 0..30 {
        r.tick();
        assert_eq!(
            r.starts().len(),
            1,
            "收不掉後按再試，舊工人還活著卻起了新的"
        );
        assert_eq!(r.status(job), Status::Running { step: 0, run: 3 });
    }
    r.tick();
    assert_eq!(r.starts().len(), 1);
    assert!(r.why(job).contains("舊工人收不掉"), "{}", r.why(job));
    // 分支：舊的在 30 秒內不在了，照常起。
    let (mut r, job) = stuck_and_retried("r06b");
    r.ticks(5);
    r.die(job, 1);
    r.tick();
    assert_eq!(r.starts().len(), 2);
    assert_eq!(r.status(job), Status::Running { step: 0, run: 3 });
}

#[test]
fn row_07_late_result_of_old_run_changes_nothing() {
    let mut r = rig("r07");
    let job = r.open(AI1);
    r.tick();
    r.die(job, 1);
    r.tick();
    r.tick();
    assert_eq!(r.status(job), Status::Running { step: 0, run: 2 });
    r.finish(job, 1, passed());
    let before = dump(&r.db);
    r.tick();
    assert_eq!(dump(&r.db), before);
}

#[test]
fn row_08_cancel_stops_worker_and_ignores_later_result() {
    let mut r = rig("r08");
    let job = r.open(AI1);
    r.tick();
    drop_job(&r.h, job, "不做了", P).unwrap();
    r.tick();
    assert!(r.stops_of(job, 1) >= 1, "被請收");
    r.finish(job, 1, passed());
    let before = dump(&r.db);
    r.tick();
    assert_eq!(dump(&r.db), before);
    assert_eq!(r.status(job), Status::Cancelled);
}

#[test]
fn row_09_pause_stops_without_redispatch_and_resume_reruns_same_entry() {
    let mut r = rig("r09");
    let job = r.open(AI1);
    r.tick();
    move_to(
        &r.h,
        job,
        foreman::store::Move::To(foreman::store::Shelf::Paused),
        P,
    )
    .unwrap();
    r.tick();
    assert!(r.stops_of(job, 1) >= 1, "被請收");
    r.die(job, 1);
    r.ticks(3);
    assert_eq!(r.count(job, "worker_lost"), 0);
    assert_eq!(r.starts().len(), 1);
    bring_in_and_start(&r.h, job);
    r.tick();
    assert_eq!(r.starts().len(), 2);
    let order = read_order(&r.dir(job, 2)).unwrap().unwrap();
    assert_eq!(order.entry, 1, "第幾次進這一格沒變");
}

#[test]
fn row_10_controller_away_does_not_expire_live_workers() {
    let mut r = rig("r10");
    let job = r.open(AI1);
    r.tick();
    r.tick_after(10 * 60 * SEC);
    assert_eq!(r.stops_of(job, 1), 0);
    assert_eq!(r.w().beats, 1, "補課那一輪續期");
    assert_eq!(r.run_row(job, 1).lease_until, Some(r.t + 60 * SEC));
    r.ticks(5);
    assert_eq!(r.stops_of(job, 1), 0);
}

#[test]
fn row_11_unreachable_system_starts_stops_and_loses_nothing_but_collects_results() {
    let mut r = rig("r11");
    let (done, dead) = (r.open(AI1), r.open(AI1));
    r.tick();
    let fresh = r.open(AI1);
    r.sys.w().unreachable = true;
    r.finish(done, 1, passed());
    r.die(dead, 1);
    r.ticks(3);
    assert!(r.w().unreachable);
    assert_eq!(r.status(done), Status::Done, "結果檔照樣收");
    assert_eq!(r.count(dead, "worker_lost"), 0);
    assert_eq!(r.starts().len(), 2, "工作 {fresh} 沒起");
    assert!(r.sys.w().stops.is_empty());
    let mut w = r.fresh();
    assert_eq!(w.start_worker(r.t, fresh, 0, 1, 1), Dispatch::NotYet);
    assert_eq!(w.stop_worker(r.t, dead, 1), Dispatch::NotYet);
    // 只有列不出來、起得來：照樣當成還有活著的，不起。換一個新的看著工人的：同一刻問過的名單不重問，
    // 用原本那個的話走的是「這一輪問不到」，測不到「列不出來」這條路。
    {
        let mut sys = r.sys.w();
        sys.unreachable = false;
        sys.list_fails = true;
    }
    let mut w = r.fresh();
    assert_eq!(w.start_worker(r.t, fresh, 0, 1, 1), Dispatch::NotYet);
    assert_eq!(r.starts().len(), 2, "列不出活著的就起了工作 {fresh} 的工人");
}

#[test]
fn row_12_failed_start_records_nothing_and_retries() {
    let mut r = rig("r12");
    let job = r.open(AI1);
    r.sys.w().start_fails = 1;
    r.tick();
    assert_eq!(r.w().not_yet, 1);
    assert_eq!(r.run_row(job, 1).worker, None);
    r.tick();
    assert_eq!(r.starts().len(), 1);
    assert_eq!(r.count(job, "worker_lost"), 0);
}

#[test]
fn row_13_started_but_not_lent_is_picked_up_after_restart() {
    // 還活著、資料夾的派工單是這次的：補記（連同主程序），不起第二個。
    // 派工單由一次真的派工寫好（那次系統起不來，像起了之後沒記借出）。
    let mut r = rig("r13a");
    let job = r.open(AI1);
    r.sys.w().start_fails = 1;
    r.tick();
    let p = r.alive(job, 1);
    r.tick();
    assert!(r.starts().is_empty());
    let row = r.run_row(job, 1);
    assert!(row.worker.is_some());
    assert_eq!(row.proc, Some(p), "補記時沒記下主程序");
    // 不在了但結果檔在：補記，結果由同一輪收。派工單由一次真的派工寫好（那次系統起不來，像起了之後沒記借出）。
    let mut r = rig("r13b");
    let job = r.open(AI1);
    r.sys.w().start_fails = 1;
    r.tick();
    assert!(r.starts().is_empty());
    r.finish(job, 1, passed());
    r.tick();
    assert!(r.starts().is_empty());
    assert_eq!(r.status(job), Status::Done);
    // 不在也沒結果：重起一次，不算不見。
    let mut r = rig("r13c");
    let job = r.open(AI1);
    r.tick();
    assert_eq!(r.starts().len(), 1);
    assert_eq!(r.count(job, "worker_lost"), 0);
}

#[test]
fn row_14_beats_do_not_bump_version_or_notify() {
    let mut r = rig("r14");
    let job = r.open(AI1);
    r.tick();
    let before = r.version(job);
    let changes = r.h.subscribe().unwrap();
    for seq in 1..=50 {
        r.beat(job, 1, seq, Some(r.t));
        r.tick();
    }
    assert_eq!(r.version(job), before);
    assert!(changes.try_recv().is_err(), "回報不該發通知");
}

#[test]
fn row_15_unreadable_result_halts_unreadable_beat_is_ignored() {
    let mut r = rig("r15");
    let (bad_result, bad_beat) = (r.open(AI1), r.open(AI1));
    r.tick();
    let lease = r.run_row(bad_beat, 1).lease_until;
    std::fs::write(r.dir(bad_result, 1).join(RESULT_FILE), "{oops").unwrap();
    std::fs::write(r.dir(bad_beat, 1).join(BEAT_FILE), "{oops").unwrap();
    r.tick();
    assert!(
        r.why(bad_result).contains("結果讀不懂"),
        "{}",
        r.why(bad_result)
    );
    assert_eq!(r.run_row(bad_beat, 1).lease_until, lease, "期限沒延");
    assert_eq!(r.status(bad_beat), Status::Running { step: 0, run: 1 });
}

#[test]
fn row_16_marked_gone_but_not_sent_is_sent_once_after_restart() {
    let mut r = rig("r16");
    let job = r.open(AI1);
    r.tick();
    r.die(job, 1);
    let gone = LedgerAct {
        job,
        run: 1,
        write: Ledger::Gone,
    };
    assert!(r.h.ledger(gone).unwrap());
    r.ticks(4);
    assert_eq!(r.count(job, "worker_lost"), 1);
}

#[test]
fn row_17_one_unreadable_job_does_not_stop_the_others() {
    let mut r = rig("r17");
    let a = r.open(AI1);
    let mut broken = started(AI1, "壞的");
    broken.snapshot = snapshot_of(AI1, "壞的那件");
    let bad = r.open_new(broken);
    let b = r.open(AI1);
    r.tick();
    Connection::open(&r.db)
        .unwrap()
        .execute(
            "UPDATE snapshots SET body = x'00' WHERE fingerprint = \
             (SELECT fingerprint FROM jobs WHERE id = ?1)",
            [bad],
        )
        .unwrap();
    for job in [a, bad, b] {
        r.finish(job, 1, passed());
    }
    let before = r.version(bad);
    r.ticks(3);
    assert_eq!(r.status(a), Status::Done);
    assert_eq!(r.status(b), Status::Done);
    assert_eq!(r.version(bad), before);
    assert_eq!(r.w().unreadable, vec![bad], "每一輪都被跳過");
}

#[test]
fn row_18_cancelled_between_start_and_lend_stops_the_new_worker() {
    let mut r = rig("r18");
    let job = r.open(AI1);
    let h = r.h.clone();
    r.sys.w().on_start = Some(Box::new(move || {
        drop_job(&h, job, "剛好取消", P).unwrap();
    }));
    r.tick();
    assert_eq!(r.starts().len(), 1);
    assert!(r.stops_of(job, 1) >= 1, "剛起的被請收");
    assert_eq!(r.run_row(job, 1).worker, None, "沒有借出的紀錄");
}

#[test]
fn row_19_stale_start_requests_do_nothing() {
    let r = rig("r19");
    let cancelled = r.open(AI1);
    let moved = r.open(AI1);
    drop_job(&r.h, cancelled, "不做了", P).unwrap();
    send(&r.h, moved, Event::Lost { run: 1 }, P).unwrap();
    let mut w = r.fresh();
    assert_eq!(w.start_worker(r.t, cancelled, 0, 1, 1), Dispatch::Done);
    assert_eq!(w.start_worker(r.t, moved, 0, 1, 1), Dispatch::Done);
    assert!(r.starts().is_empty());
    assert!(!r.dir(cancelled, 1).exists(), "沒寫派工單");
    assert!(!r.dir(moved, 1).exists(), "沒寫派工單");
}

#[test]
fn row_20_orphan_units_are_asked_once_and_killed_once_after_deadline() {
    let mut r = rig("r20");
    r.alive(99, 1);
    let job = r.open(AI1);
    r.tick();
    assert_eq!(
        r.stops_of(job, 1),
        0,
        "同一輪剛起、還沒記借出的單位沒被請收"
    );
    assert_eq!(r.stops_of(99, 1), 1);
    r.ticks(29);
    assert_eq!(r.stops_of(99, 1), 1, "請成功過就不再請");
    assert_eq!(r.kills_of(99, 1), 0);
    r.tick();
    assert_eq!(r.kills_of(99, 1), 1);
    r.ticks(5);
    assert_eq!(r.kills_of(99, 1), 1, "砍一次之後重新計時");
    assert_eq!(r.stops_of(99, 1), 1, "砍完不再請");
    assert_eq!(r.stops_of(job, 1), 0);
    assert_eq!(r.count(job, "worker_lost"), 0, "沒有送任何事");
}

#[test]
fn row_21_default_numbers_keep_their_relations() {
    let c = config(Path::new("/x"));
    assert!(c.lease >= c.beat_every * 3, "租約至少是回報間隔的 3 倍");
    assert!(
        c.stop_deadline > STOP_GRACE,
        "請收的期限要比系統自己強制砍的秒數長"
    );
    assert!(
        c.away_grace < c.lease,
        "補課的門檻比租約短，否則沒在看的時間會被算成過期"
    );
}

#[test]
fn row_22_rejected_result_with_row_still_open_is_sent_once() {
    let mut r = rig("r22");
    let job = r.open(AI1);
    r.tick();
    r.die(job, 1);
    r.tick();
    r.tick();
    // 把舊編號那一列擺回「還開著」（資料對不上的情況），交一個「過」。
    Connection::open(&r.db)
        .unwrap()
        .execute(
            "UPDATE runs SET ended_at = NULL, result = NULL, present = 1 WHERE job_id = ?1 AND run = 1",
            [job],
        )
        .unwrap();
    r.finish(job, 1, passed());
    r.tick();
    assert_eq!(r.w().results, 0);
    assert_eq!(r.w().rejected_open, 0, "第一次送了、被拒絕");
    for _ in 0..3 {
        r.tick();
        assert_eq!(r.w().rejected_open, 1, "之後每一輪不再送，只記一筆");
    }
}

#[test]
fn row_23_regular_beats_keep_the_lease_and_last_output() {
    let mut r = rig("r23");
    let job = r.open(AI1);
    r.tick();
    let mut seq = 0;
    for second in 1..=180 {
        if second % 10 == 0 {
            seq += 1;
            r.beat(job, 1, seq, Some(r.t - 500));
        }
        r.tick();
    }
    assert_eq!(r.stops_of(job, 1), 0);
    let row = r.run_row(job, 1);
    assert_eq!(
        row.lease_until,
        Some(r.t + 60 * SEC),
        "最後一次回報那一輪延的"
    );
    assert_eq!(row.last_output_at, Some(r.t - SEC - 500), "等於回報寫的");
    // 分支：每秒一輪推到期限那一刻，之後才寫新回報、再跑那一輪。
    let until = row.lease_until.unwrap();
    while r.t < until {
        r.tick();
    }
    assert_eq!(r.stops_of(job, 1), 0, "剛好到期限不算過");
    seq += 1;
    r.beat(job, 1, seq, None);
    r.tick();
    assert_eq!(r.stops_of(job, 1), 0, "新回報在判過期之前收");
    assert!(r.run_row(job, 1).lease_until.unwrap() > until);
}

#[test]
fn row_24_controller_away_while_waiting_for_old_worker_does_not_kill_it() {
    let mut r = rig("r24");
    let job = r.open(AI2);
    r.tick();
    r.finish(job, 1, passed());
    r.tick();
    r.tick();
    assert_eq!(r.w().not_yet, 1, "開始等舊工人");
    r.tick_after(10 * 60 * SEC);
    assert_eq!(r.kills_of(job, 1), 0, "睡了 10 分鐘醒來，不是舊工人收不掉");
    assert_eq!(r.status(job), Status::Running { step: 1, run: 2 });
    assert_eq!(r.starts().len(), 1);
}

#[test]
fn row_25_leftover_run_folder_from_an_old_data_file_is_moved_aside() {
    let mut r = rig("r25");
    // 重建資料檔前留下的同名資料夾：有結果檔，沒有這次的派工單。
    r.finish(1, 1, passed());
    let job = r.open(AI1);
    assert_eq!(job, 1);
    r.tick();
    assert_eq!(r.starts().len(), 1, "舊結果不算數，照樣起工人");
    assert_eq!(r.status(job), Status::Running { step: 0, run: 1 });
    assert!(!r.dir(job, 1).join(RESULT_FILE).exists());
    let moved = std::fs::read_dir(&r.runs)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("j1-r1.old-")
        })
        .count();
    assert_eq!(moved, 1, "舊的搬到旁邊，沒有刪");
    let order = read_order(&r.dir(job, 1)).unwrap().unwrap();
    assert_eq!(order.opened_at, Some(r.run_row(job, 1).started_at));
}

#[test]
fn row_26_worker_that_stops_beating_expires_even_though_its_beat_file_stays() {
    let mut r = rig("r26");
    let job = r.open(AI1);
    r.tick();
    for seq in 1..=3 {
        r.beat(job, 1, seq, None);
        r.ticks(10);
    }
    // 之後不再寫，回報檔留在原地（第幾次一直是 3）：不能每輪當成新的續期。
    let until = r.run_row(job, 1).lease_until.unwrap();
    while r.t <= until {
        r.tick();
    }
    assert_eq!(r.stops_of(job, 1), 1, "回報停了，期限過了要請收");
    assert_eq!(
        r.run_row(job, 1).lease_until,
        Some(until),
        "同一次回報不再續期"
    );
}

// ───────────── 控制程式重開後核對工人是不是當初起的那一支（第 27～37 列） ─────────────

/// 起好一件一格 AI 的工作、借給工人（兩個數字記好了），回工作與那一支主程序。
fn lent_job(name: &str) -> (Rig, JobId, ProcId) {
    let mut r = rig(name);
    let job = r.open(AI1);
    r.tick();
    let p = r.proc_now(job, 1).expect("起了的工人沒有主程序");
    assert_eq!(r.run_row(job, 1).proc, Some(p), "借出時沒記下主程序");
    (r, job, p)
}

#[test]
fn row_27_restart_adopts_the_same_worker() {
    let (mut r, job, p) = lent_job("r27");
    r.ticks(5);
    assert_eq!(r.w().adopted, 0, "平常那一輪不核對");
    r.restart();
    r.tick();
    assert_eq!(r.w().adopted, 1);
    assert_eq!(r.w().mismatched, 0);
    assert_eq!(r.stops_of(job, 1), 0, "對得上的被請收了");
    assert_eq!(r.starts().len(), 1, "對得上的被重派了");
    assert_eq!(
        r.run_row(job, 1).lease_until,
        Some(r.t + 60 * SEC),
        "期限從現在起再給 60 秒"
    );
    assert_eq!(r.run_row(job, 1).proc, Some(p));
    r.tick();
    assert_eq!(r.w().adopted, 0, "只核對重開那一輪");
    r.finish(job, 1, passed());
    r.tick();
    assert_eq!(r.status(job), Status::Done);
    assert_eq!(r.count(job, "worker_lost"), 0);
}

/// 第 28 列的三小段：怎麼讓系統裡的那一支跟記的對不上，與錯誤句要有的字。
fn mismatch_case(name: &str, skew: impl FnOnce(&Rig, JobId, ProcId), want: &str) {
    let (mut r, job, _) = lent_job(name);
    skew(&r, job, r.proc_now(job, 1).unwrap());
    r.restart();
    r.tick();
    assert_eq!(r.w().mismatched, 1, "{name}：沒認出對不上");
    assert_eq!(r.w().lost, 0, "{name}：對不上算進了工人不見");
    assert_eq!(r.w().adopted, 0);
    assert_eq!(r.stops_of(job, 1), 1, "{name}：同名的那一支沒被請收");
    assert_eq!(
        r.count(job, "worker_lost"),
        1,
        "{name}：歷史記的是工人不見了"
    );
    assert!(
        r.has_error(want),
        "{name}：錯誤句沒有「{want}」：{:?}",
        r.w().errors
    );
    assert!(
        r.has_error("已請系統收掉，這一格重派"),
        "{:?}",
        r.w().errors
    );
    // 重派出來的新執行：舊的還在時不起。
    r.tick();
    assert_eq!(r.status(job), Status::Running { step: 0, run: 2 });
    assert_eq!(r.starts().len(), 1, "{name}：舊的還在就起了新的");
    r.die(job, 1);
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job, 1), r.unit(job, 2)], "{name}");
}

#[test]
fn row_28_restart_stops_and_redispatches_a_different_worker_of_the_same_name() {
    mismatch_case(
        "r28a",
        |r, job, was| {
            r.swap_proc(
                job,
                1,
                ProcId {
                    pid: was.pid + 777,
                    started: was.started + 5,
                },
            )
        },
        "記的是程序",
    );
    mismatch_case(
        "r28b",
        |r, job, was| {
            r.swap_proc(
                job,
                1,
                ProcId {
                    pid: was.pid,
                    started: was.started + 5,
                },
            )
        },
        "程序編號都是",
    );
    mismatch_case(
        "r28c",
        |r, job, _| {
            Connection::open(&r.db)
                .unwrap()
                .execute(
                    "UPDATE runs SET worker_pid = NULL, worker_started = NULL WHERE job_id = ?1",
                    [job],
                )
                .unwrap();
        },
        "沒記過是哪一支",
    );
}

#[test]
fn row_29_mismatch_with_result_already_handed_in_follows_the_result() {
    let (mut r, job, was) = lent_job("r29");
    r.swap_proc(
        job,
        1,
        ProcId {
            pid: was.pid + 1,
            started: was.started + 1,
        },
    );
    r.finish(job, 1, passed());
    r.restart();
    r.tick();
    assert_eq!(r.status(job), Status::Done, "結果交了就照結果走");
    assert_eq!(r.w().mismatched, 0);
    assert_eq!(r.count(job, "worker_lost"), 0);
    assert_eq!(r.starts().len(), 1, "沒有重派");
}

#[test]
fn row_30_restart_with_procs_unreachable_waits_and_checks_next_round() {
    let (mut r, job, was) = lent_job("r30");
    r.swap_proc(
        job,
        1,
        ProcId {
            pid: was.pid + 1,
            started: was.started + 1,
        },
    );
    r.restart();
    r.sys.w().procs_fail = true;
    r.tick();
    assert!(r.w().unreachable);
    assert!(r.has_error("問不到主程序"), "{:?}", r.w().errors);
    assert_eq!(r.stops_of(job, 1), 0, "問不到時收了工人");
    assert_eq!(r.w().mismatched, 0);
    r.tick();
    assert_eq!(r.stops_of(job, 1), 0, "還問不到");
    r.sys.w().procs_fail = false;
    r.tick();
    assert_eq!(r.w().mismatched, 1, "問得到的那一輪照樣核對");
    assert_eq!(r.stops_of(job, 1), 1);
    r.tick();
    let asked = r.sys.w().procs_asked;
    r.ticks(3);
    assert_eq!(
        r.sys.w().procs_asked,
        asked,
        "核對完之後平常那一輪不再問主程序"
    );
}

#[test]
fn row_31_unlent_same_name_worker_with_someone_elses_order_is_stopped_not_lent() {
    let mut r = rig("r31");
    let job = r.open(AI1);
    r.sys.w().start_fails = 1;
    r.tick();
    // 資料夾裡的派工單不是這次執行的（開始時間對不上）。
    let dir = r.dir(job, 1);
    let mut order = read_order(&dir).unwrap().unwrap();
    order.opened_at = order.opened_at.map(|t| t - 99);
    write_order(&dir, &order).unwrap();
    r.alive(job, 1);
    r.tick();
    assert_eq!(r.run_row(job, 1).worker, None, "別人的工人被記成借出");
    assert_eq!(r.stops_of(job, 1), 1, "別人的工人沒被請收");
    assert!(r.starts().is_empty());
    r.tick();
    assert_eq!(r.run_row(job, 1).worker, None);
    r.die(job, 1);
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job, 1)], "不在之後重新派");
    let order = read_order(&dir).unwrap().unwrap();
    assert_eq!(order.opened_at, Some(r.run_row(job, 1).started_at));
    let moved = std::fs::read_dir(&r.runs)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("j{job}-r1.old-"))
        })
        .count();
    assert_eq!(moved, 1, "舊資料夾搬到旁邊");
}

#[test]
fn row_32_procs_unreachable_right_after_start_lends_next_round() {
    let mut r = rig("r32");
    let job = r.open(AI1);
    r.sys.w().procs_fail = true;
    r.tick();
    assert_eq!(r.starts().len(), 1);
    assert_eq!(r.run_row(job, 1).worker, None, "問不到主程序就記了借出");
    assert_eq!(r.w().not_yet, 1);
    r.sys.w().procs_fail = false;
    r.tick();
    assert_eq!(r.starts().len(), 1, "不起第二個");
    let row = r.run_row(job, 1);
    assert!(row.worker.is_some());
    assert!(row.proc.is_some());
    assert_eq!(row.proc, r.proc_now(job, 1));
}

#[test]
fn row_33_main_process_already_gone_lends_without_numbers() {
    let mut r = rig("r33");
    let job = r.open(AI1);
    let sys = r.sys.clone();
    r.sys.w().on_start = Some(Box::new(move || sys.w().procs.clear()));
    r.tick();
    let row = r.run_row(job, 1);
    assert!(row.worker.is_some());
    assert_eq!(row.proc, None);
}

#[test]
fn row_34_draining_unit_is_not_judged_until_it_leaves_the_list() {
    let (mut r, job, _) = lent_job("r34");
    r.draining(job, 1);
    r.restart();
    r.tick();
    assert_eq!(r.stops_of(job, 1), 0, "正在收的被請收了");
    assert_eq!(r.w().adopted, 0);
    assert_eq!(r.w().mismatched, 0);
    assert_eq!(r.w().lost, 0);
    assert_eq!(r.count(job, "worker_lost"), 0, "正在收的算活著");
    r.ticks(2);
    assert_eq!(r.count(job, "worker_lost"), 0);
    r.die(job, 1);
    r.tick();
    assert_eq!(r.w().lost, 1, "從名單上消失那一輪判不見了");
}

/// 第 35 列：記了借出（兩欄是甲）、叫 AI 做那筆還沒標做完就重開，同名的單位現在是乙。
fn relent_case(name: &str, same_pid: bool, want: &str) {
    let (mut r, job, was) = lent_job(name);
    r.unmark_run(job, 1);
    let pid = if same_pid { was.pid } else { was.pid + 3 };
    r.swap_proc(
        job,
        1,
        ProcId {
            pid,
            started: was.started + 9,
        },
    );
    r.restart();
    r.tick();
    assert_eq!(
        r.run_row(job, 1).proc,
        Some(was),
        "{name}：第 3 步拿現在那一支蓋掉了記的"
    );
    assert_eq!(r.w().mismatched, 1, "{name}：同一輪沒判對不上");
    assert!(r.has_error(want), "{name}：{:?}", r.w().errors);
    assert_eq!(r.starts().len(), 1);
}

#[test]
fn row_35_restart_before_marking_done_does_not_overwrite_the_recorded_worker() {
    relent_case("r35a", false, "記的是程序");
    relent_case("r35b", true, "程序編號都是");
}

#[test]
fn row_36_restart_before_marking_done_with_result_handed_in_follows_the_result() {
    let (mut r, job, was) = lent_job("r36");
    r.unmark_run(job, 1);
    r.finish(job, 1, passed());
    r.die(job, 1);
    r.restart();
    r.tick();
    assert_eq!(r.starts().len(), 1, "交完結果的又被重起");
    assert!(
        r.dir(job, 1).join(RESULT_FILE).exists(),
        "執行資料夾被搬開了"
    );
    assert_eq!(r.run_row(job, 1).proc, Some(was), "兩欄被改了");
    assert_eq!(r.status(job), Status::Done);
    assert_eq!(r.count(job, "worker_lost"), 0);
}

#[test]
fn row_37_worker_started_in_the_restart_round_is_not_counted_as_adopted() {
    let (mut r, old, _) = lent_job("r37");
    let new = r.open(AI1);
    r.restart();
    r.tick();
    assert_eq!(r.w().started, 1, "新工作那一輪起了工人");
    assert_eq!(r.w().adopted, 1, "只算原本借出的那一個");
    assert_eq!(r.w().mismatched, 0);
    assert_eq!(r.stops_of(old, 1) + r.stops_of(new, 1), 0);
}

#[test]
fn row_38_unreadable_job_is_not_checked_and_its_worker_is_left_alone() {
    let mut r = rig("r38");
    let mut broken = started(AI1, "壞的");
    broken.snapshot = snapshot_of(AI1, "壞的那件");
    let job = r.open_new(broken);
    r.tick();
    let was = r.proc_now(job, 1).unwrap();
    r.swap_proc(
        job,
        1,
        ProcId {
            pid: was.pid + 1,
            started: was.started + 1,
        },
    );
    Connection::open(&r.db)
        .unwrap()
        .execute(
            "UPDATE snapshots SET body = x'00' WHERE fingerprint = \
             (SELECT fingerprint FROM jobs WHERE id = ?1)",
            [job],
        )
        .unwrap();
    r.restart();
    r.tick();
    assert_eq!(r.stops_of(job, 1), 0, "讀不回來的工作的工人被收了");
    assert_eq!(r.w().mismatched, 0);
    assert_eq!(r.w().unreadable, vec![job]);
}

#[test]
fn row_39_result_unreadable_in_the_restart_round_is_checked_next_round() {
    let (mut r, job, was) = lent_job("r39");
    r.swap_proc(
        job,
        1,
        ProcId {
            pid: was.pid + 1,
            started: was.started + 1,
        },
    );
    // 執行資料夾的位置暫時是一個檔：結果讀不到（跟「結果檔不是一般的檔」不同，之後可能會好）。
    let dir = r.dir(job, 1);
    let aside = dir.with_file_name("aside");
    std::fs::rename(&dir, &aside).unwrap();
    std::fs::write(&dir, "").unwrap();
    r.restart();
    r.tick();
    assert!(r.has_error("結果讀不到"), "{:?}", r.w().errors);
    assert_eq!(r.w().mismatched, 0, "結果讀不到的那一筆沒走到核對");
    std::fs::remove_file(&dir).unwrap();
    std::fs::rename(&aside, &dir).unwrap();
    r.tick();
    assert_eq!(r.w().mismatched, 1, "下一輪沒有再核對那一筆");
    assert_eq!(r.stops_of(job, 1), 1);
}

#[test]
fn row_40_lent_worker_gone_before_restart_is_lost_not_restarted() {
    let (mut r, job, _) = lent_job("r40");
    r.unmark_run(job, 1);
    r.die(job, 1);
    r.restart();
    r.tick();
    assert_eq!(r.starts().len(), 1, "記過借出的執行用同一個編號又起了一次");
    assert_eq!(r.w().started, 0);
    assert_eq!(r.w().lost, 1, "同一輪沒判工人不見了");
    assert_eq!(r.count(job, "worker_lost"), 1);
    assert_eq!(r.status(job), Status::Running { step: 0, run: 2 });
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job, 1), r.unit(job, 2)]);
    // 同一個時序連續發生，跟平常工人死掉一樣算進連續不見，第 4 次停下等你。
    for run in 2..=4 {
        r.unmark_run(job, run);
        r.die(job, run);
        r.restart();
        r.tick(); // 判不見、送出去
        r.tick(); // 領新的那筆、起新工人（第 4 次已停下，不起）
    }
    assert_eq!(r.count(job, "worker_lost"), 4);
    assert_eq!(r.starts().len(), 4, "每次執行只起過一次工人");
    assert!(r.why(job).contains("連續不見 4 次"), "{}", r.why(job));
}

/// `root` 底下名字以 `prefix` 開頭的有幾個。
fn named(root: &Path, prefix: &str) -> Vec<PathBuf> {
    std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(prefix))
        .collect()
}

#[test]
fn row_41_order_carries_ai_folder_kind_and_env_to_remove() {
    let mut r = rig("r41");
    let job = r.open(AI1);
    r.tick();
    let order = r.order(job, 1);
    assert_eq!(order.ai.cwd, Some(r.work(job)));
    assert!(r.work(job).is_dir());
    assert_eq!(order.ai.kind, AiKind::Fake);
    assert!(!order.interrupted, "第一次執行沒被中斷");
    assert!(!order.retried, "第一次執行不是重來");
    // 控制程式派的格子一律要對 AI 交的改檔清單（tests/worker_compare.rs 守工人那一側）；改成不對這列會紅。
    assert!(order.check_files);
    // 控制程式寫的派工單要工人取回 AI 的改動（tests/worker_collect.rs 守工人那一側）；改成不取回這列會紅。
    assert_eq!(order.collect, CollectKind::Copy);
    // 名字由測試自己寫，不從被測的常數抄；清空預設值這列會紅。
    let defaults = config(&r.runs).ai_env_remove;
    assert_eq!(order.ai.env_remove, defaults);
    for name in ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
        assert!(defaults.iter().any(|n| n == name), "{name}");
    }
    let owner = std::fs::read_to_string(work_root(&r.runs).join(format!("j{job}.owner"))).unwrap();
    assert_eq!(
        owner,
        format!(r#"{{"format":1,"created_at":{}}}"#, r.created_at(job))
    );
}

#[test]
fn row_42_redispatch_after_lost_is_interrupted_in_the_same_folder() {
    let mut r = rig("r42");
    let job = r.open(AI1);
    r.tick();
    r.die(job, 1);
    r.tick();
    r.tick();
    let order = r.order(job, 2);
    assert!(order.interrupted, "工人不見了重派");
    assert!(order.retried, "工人不見了重派是重來");
    assert_eq!(order.ai.cwd, Some(r.work(job)));
}

#[test]
fn row_43_restart_after_pause_is_interrupted() {
    let mut r = rig("r43");
    let job = r.open(AI1);
    r.tick();
    move_to(
        &r.h,
        job,
        foreman::store::Move::To(foreman::store::Shelf::Paused),
        P,
    )
    .unwrap();
    r.tick();
    r.die(job, 1);
    r.tick();
    assert_eq!(r.run_row(job, 1).result.as_deref(), Some("halted"));
    bring_in_and_start(&r.h, job);
    r.tick();
    assert!(r.order(job, 2).interrupted, "移出本週被停下、拉回再開始");
}

#[test]
fn row_44_next_step_or_new_entry_is_not_interrupted() {
    // 第一格過了、第二格：同一個資料夾，沒被中斷。
    // 這一列守不到 `seen` 裡「同一格、同一次進格」那個條件：照現在的 decide，被中斷之後只會同一格同一次進格重做，
    // 換格或重進一定隔著一次交結果，拿掉那個條件結果也一樣（原因見 watch.rs 的 `seen`）。這一列守的是結果本身。
    let mut r = rig("r44");
    let job = r.open(AI2);
    r.tick();
    r.finish(job, 1, passed());
    r.tick();
    r.die(job, 1);
    r.tick();
    let order = r.order(job, 2);
    assert_eq!(order.step, 1);
    assert!(!order.interrupted);
    assert!(!order.retried, "換到下一格不是重來");
    assert_eq!(order.ai.cwd, Some(r.work(job)));

    // 被關卡退回、重進第一格（第幾次進格加一）：沒被中斷。
    let mut r = rig("r44b");
    let job = r.open(AI_GATE);
    r.tick();
    r.finish(job, 1, passed());
    r.tick();
    r.die(job, 1);
    send(
        &r.h,
        job,
        Event::Reject {
            run: 2,
            note: "再改".to_string(),
        },
        Actor::Program,
    )
    .unwrap();
    r.tick();
    r.tick();
    let order = r.order(job, r.last_run(job));
    assert_eq!((order.step, order.entry), (0, 2));
    assert!(!order.interrupted);
    assert!(!order.retried, "被退回重進是新的一次進格，不是重來");
}

/// 先放一份別件工作留下的：對不上的記號、對話編號紀錄檔、AI 資料夾裡的舊檔、取回改動用的舊的底。
fn leftovers(r: &Rig, job: JobId) {
    let root = work_root(&r.runs);
    std::fs::create_dir_all(r.work(job)).unwrap();
    std::fs::write(r.work(job).join("舊檔"), "舊").unwrap();
    std::fs::write(
        root.join(format!("j{job}.owner")),
        r#"{"format":1,"created_at":12345}"#,
    )
    .unwrap();
    std::fs::write(
        talks_path(&r.runs, job),
        r#"{"format":1,"talks":{"x":"舊"}}"#,
    )
    .unwrap();
    std::fs::write(before_path(&r.runs, job), "舊的起點").unwrap();
    let base = base_dir(&r.runs, job);
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("s0-e1.json"), r#"{"format":1,"files":[]}"#).unwrap();
}

fn assert_moved_aside(r: &Rig, job: JobId) {
    let root = work_root(&r.runs);
    let old = named(&root, &format!("j{job}.old-"));
    assert_eq!(old.len(), 1, "舊資料夾搬到旁邊：{old:?}");
    assert!(old[0].join("舊檔").exists(), "搬開、沒有刪");
    assert_eq!(
        named(&r.runs, &format!("j{job}-talks.json.old-")).len(),
        1,
        "舊的對話編號紀錄檔搬開"
    );
    assert!(!talks_path(&r.runs, job).exists());
    // 盯著的檔的舊起點也搬開：不然同號的新工作會拿別件工作的起點補比。
    let old_prints = named(&r.runs, &format!("j{job}-prints.json.old-"));
    assert_eq!(old_prints.len(), 1, "舊的起點搬開：{old_prints:?}");
    // 舊的底也搬開：不然同號的新工作第一格會拿別件工作的底來比。拿掉搬開這段會紅。
    let old_base = named(&r.runs, &format!("j{job}-base.old-"));
    assert_eq!(old_base.len(), 1, "舊的底搬開：{old_base:?}");
    assert!(old_base[0].join("s0-e1.json").exists(), "搬開、沒有刪");
    assert!(!base_dir(&r.runs, job).exists());
    assert_eq!(
        std::fs::read_dir(r.work(job)).unwrap().count(),
        0,
        "新資料夾是空的"
    );
    let owner = std::fs::read_to_string(root.join(format!("j{job}.owner"))).unwrap();
    assert!(owner.contains(&r.created_at(job).to_string()), "{owner}");
}

#[test]
fn row_45_owner_mismatch_moves_old_folder_and_talks_aside() {
    let mut r = rig("r45");
    leftovers(&r, 1);
    let job = r.open(AI1);
    assert_eq!(job, 1);
    r.tick();
    assert_eq!(r.starts().len(), 1);
    assert_moved_aside(&r, job);

    // 第一格是程式格、第二格才是 AI 格：AI 格已經不是這件工作第一次執行，照樣搬開。
    // 改成「這件工作第一次執行才搬」這段會紅。
    let mut r = rig("r45b");
    leftovers(&r, 1);
    let job = r.open(CRASH5);
    for _ in 0..5 {
        r.tick();
    }
    let order = r.order(job, 2);
    assert_eq!(order.step, 1);
    assert_moved_aside(&r, job);
}

#[test]
fn row_46_no_owner_moves_a_non_empty_folder_but_reuses_an_empty_one() {
    let mut r = rig("r46");
    std::fs::create_dir_all(r.work(1)).unwrap();
    std::fs::write(r.work(1).join("舊檔"), "舊").unwrap();
    let job = r.open(AI1);
    r.tick();
    assert_eq!(named(&work_root(&r.runs), "j1.old-").len(), 1);
    assert_eq!(std::fs::read_dir(r.work(job)).unwrap().count(), 0);

    let mut r = rig("r46b");
    std::fs::create_dir_all(r.work(1)).unwrap();
    let job = r.open(AI1);
    r.tick();
    assert!(r.work(job).is_dir());
    assert!(
        named(&work_root(&r.runs), "j1.old-").is_empty(),
        "空的直接用"
    );

    // 記號內容讀不懂（被寫壞）：當成不是這件工作的，舊資料夾搬開。當成「是我的」這段會紅。
    let mut r = rig("r46c");
    std::fs::create_dir_all(r.work(1)).unwrap();
    std::fs::write(r.work(1).join("舊檔"), "舊").unwrap();
    std::fs::write(work_root(&r.runs).join("j1.owner"), "亂寫").unwrap();
    let job = r.open(AI1);
    r.tick();
    assert_eq!(r.starts().len(), 1);
    assert_eq!(named(&work_root(&r.runs), "j1.old-").len(), 1);
    assert!(!r.work(job).join("舊檔").exists());
}

#[test]
fn row_47_matching_owner_keeps_files_and_recreates_a_deleted_folder() {
    let mut r = rig("r47");
    let job = r.open(AI1);
    r.tick();
    // 扮演第一次的 AI 與工人：寫了檔、記了對話。
    std::fs::write(r.work(job).join("做到一半.txt"), "一半").unwrap();
    std::fs::write(
        talks_path(&r.runs, job),
        r#"{"format":1,"talks":{"x":"t1"}}"#,
    )
    .unwrap();
    r.die(job, 1);
    r.tick();
    r.tick();
    assert_eq!(r.starts().len(), 2);
    assert!(r.work(job).join("做到一半.txt").exists());
    assert!(talks_path(&r.runs, job).exists());
    assert!(named(&work_root(&r.runs), &format!("j{job}.old-")).is_empty());
    // 資料夾被人刪了：補建。
    std::fs::remove_dir_all(r.work(job)).unwrap();
    r.die(job, 2);
    r.tick();
    r.tick();
    assert_eq!(r.starts().len(), 3);
    assert!(r.work(job).is_dir());
    assert!(talks_path(&r.runs, job).exists(), "記號對得上，不搬紀錄檔");
}

#[test]
fn row_48_only_the_run_right_before_counts_as_interrupted() {
    // 不見 → 重派後 AI 交「沒做完」→ 按再試：上一次是 AI 自己交的，不算被中斷。
    // 改成「前面任何一筆被收掉都算」這段會紅。
    let mut r = rig("r48");
    let job = r.open(AI1);
    r.tick();
    r.die(job, 1);
    r.tick();
    r.tick();
    r.finish(
        job,
        2,
        Outcome::Broken {
            reason: "沒做完".to_string(),
        },
    );
    r.tick();
    r.die(job, 2);
    // 停下等你時發過一個新編號（還沒有執行那一列），按鈕帶的是它。
    let last = r.last_run(job) + 1;
    send(&r.h, job, Event::Retry { run: last }, P).unwrap();
    r.tick();
    r.tick();
    let run = r.last_run(job);
    assert_eq!(run, 4);
    assert!(!r.order(job, run).interrupted);
    // 出錯後按再試不算被中斷，但算重來：AI 要把前面幾次改的也列進改檔清單。改成只看 `interrupted` 這行會紅。
    assert!(r.order(job, run).retried);

    // 連續不見到上限停下 → 按再試：上一次是不見了，算被中斷。
    let mut r = rig("r48b");
    let job = r.open(AI1);
    r.tick();
    for run in 1..=4 {
        r.die(job, run);
        r.tick();
        r.tick();
    }
    assert!(r.why(job).contains("連續不見"), "{}", r.why(job));
    // 停下等你時發過一個新編號（還沒有執行那一列），按鈕帶的是它。
    let last = r.last_run(job) + 1;
    send(&r.h, job, Event::Retry { run: last }, P).unwrap();
    r.tick();
    r.tick();
    let run = r.last_run(job);
    assert_eq!(run, 6);
    assert!(r.order(job, run).interrupted);
}

#[test]
fn row_49_halted_before_any_worker_started_is_not_interrupted() {
    // 開了就移出本週，巡查還沒起工人：執行 1 收尾成 halted，但 AI 沒跑過。
    // 拿掉「被停下的要借出過工人」這列會紅。
    let mut r = rig("r49");
    let job = r.open(AI1);
    move_to(
        &r.h,
        job,
        foreman::store::Move::To(foreman::store::Shelf::Paused),
        P,
    )
    .unwrap();
    r.tick();
    assert_eq!(r.starts().len(), 0, "移出本週前沒起工人");
    bring_in_and_start(&r.h, job);
    r.tick();
    let run = r.last_run(job);
    assert_eq!(r.run_row(job, 1).result.as_deref(), Some("halted"));
    assert!(!r.order(job, run).interrupted);
}

#[test]
fn row_50_owner_unreadable_from_disk_moves_nothing_and_retries() {
    // 歸屬記號的位置是一個資料夾（讀檔出錯，不是內容讀不懂）：不搬、不起，記一筆錯、下一輪再來。
    // 把讀檔出錯當成對不上這列會紅（AI 資料夾被搬開）。
    let mut r = rig("r50");
    std::fs::create_dir_all(r.work(1)).unwrap();
    std::fs::write(r.work(1).join("做到一半.txt"), "一半").unwrap();
    std::fs::create_dir_all(work_root(&r.runs).join("j1.owner")).unwrap();
    let job = r.open(AI1);
    r.tick();
    assert_eq!(r.starts().len(), 0);
    assert!(r.has_error("歸屬記號"), "{:?}", r.w().errors);
    assert!(r.work(job).join("做到一半.txt").exists(), "沒被搬開");
    assert!(named(&work_root(&r.runs), "j1.old-").is_empty());
}

/// `AI1` 的下一版：最前面插一個關卡，AI 那格從第 0 格變第 1 格。
const AI1_PRE: &str = r#"title = "一格 AI"
name = "ai1"
format = 1

[[step]]
id = "pre"
kind = "gate"
title = "先看需求"

[[step]]
id = "x"
kind = "ai"
prompt = "p/a.md"
"#;

#[test]
fn row_51_halted_ai_switched_to_another_position_is_still_interrupted() {
    // 被停掉的 AI 格換到步驟表新版、位置從第 0 格變第 1 格，再開始：派工單照樣說上次被中斷
    // （換版把每次執行的格子序號跟著改了），格子名與第幾次進格不變，所以改動清單沿用同一份底
    // （底的檔名只看這兩個，見 worker/collect.rs 的 `base_name`）。
    // 拿掉換版時改每次執行格子序號那段（store/apply.rs 的 `renumber`）這列會紅。
    let mut r = rig("r51");
    let h = r.h.clone();
    let publish = |table: &str| {
        let p = foreman::store::Publish {
            snapshot: snapshot_of(table, "做一件事"),
            trial: false,
            why: foreman::store::Words::new("測試").unwrap(),
        };
        h.publish_table(p, foreman::store::By::Cli).unwrap().version
    };
    publish(AI1);
    let job = r.open(AI1);
    r.tick();
    move_to(
        &r.h,
        job,
        foreman::store::Move::To(foreman::store::Shelf::Paused),
        P,
    )
    .unwrap();
    r.tick();
    r.die(job, 1);
    r.tick();
    assert_eq!(r.run_row(job, 1).result.as_deref(), Some("halted"));
    assert_eq!(publish(AI1_PRE), 2);
    let seen = match Reader::open(&r.db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(x) => x.row.version,
        Read::Unreadable(u) => panic!("{}", u.error),
    };
    r.h.switch_table(foreman::store::SwitchAct {
        job,
        to: 2,
        how: foreman::store::SwitchHow::MoveOn,
        why: foreman::store::Words::new("換版").unwrap(),
        seen,
        by: foreman::store::By::Cli,
    })
    .unwrap();
    assert_eq!(r.run_row(job, 1).step, 1, "上次那列的格子序號換成新版的");
    bring_in_and_start(&r.h, job);
    r.tick();
    let (first, again) = (r.order(job, 1), r.order(job, 2));
    assert!(again.interrupted, "換版後再開始，仍是被中斷的那一次進格");
    assert_eq!((first.step, again.step), (0, 1));
    assert_eq!(
        (&again.step_name, again.entry),
        (&first.step_name, first.entry)
    );
}

#[test]
fn row_52_switching_the_ai_program_changes_only_orders_written_after() {
    let slot = watch::AiProgram::new(Some("/opt/claude-a".to_string()));
    let mut r = rig_program("r52", Some(slot.clone()));
    let first = r.open(AI1);
    r.tick();
    assert_eq!(
        r.order(first, 1).ai.argv,
        vec!["/opt/claude-a", "fake-ai"],
        "第一個換成那一格的值，其餘照 ai_argv"
    );
    slot.set("/opt/claude-b".to_string());
    let second = r.open(AI1);
    r.tick();
    assert_eq!(
        r.order(second, 1).ai.argv[0],
        "/opt/claude-b",
        "換版之後新派的用新的"
    );
    assert_eq!(
        r.order(first, 1).ai.argv[0],
        "/opt/claude-a",
        "之前寫好的派工單不動"
    );
}

/// 沒有驗過、能用的 Claude Code（那一格是空的）：要叫 AI 的不起、寫得出原因，程式格子照起；有了就自己接著起，
/// 等的時間不算進那一格的時限。拿掉 `gate_check` 看那一格的那段會紅。
#[test]
fn no_verified_claude_holds_the_ai_until_there_is_one() {
    let slot = watch::AiProgram::new(None);
    let mut r = rig_program("no-claude", Some(slot.clone()));
    let job = r.open(AI1_LIMIT);
    r.ticks(2);
    assert!(
        r.starts().is_empty(),
        "沒有版本還起了工人：{:?}",
        r.starts()
    );
    let gate = r.engine.hand().config().gate.clone();
    let b = gate.blocked(job).expect("要寫得出為什麼沒起");
    assert_eq!(
        (b.why.code(), b.until, b.raw.as_str()),
        ("claude_unverified", None, watch_gate::NO_CLAUDE_ROW)
    );
    let program = r.open_new(with_files(WAIT1, "背景"));
    r.tick();
    assert_eq!(
        r.starts(),
        vec![r.unit(program, 1)],
        "程式格子不叫 AI，照起"
    );
    // 等得比那一格的時限還久。
    for _ in 0..5 {
        r.tick_after(20 * SEC);
    }
    r.tick();
    assert_eq!(r.status(job), Status::Running { step: 0, run: 1 });
    slot.set("/opt/claude-a".to_string());
    r.tick();
    assert_eq!(r.order(job, 1).ai.argv[0], "/opt/claude-a");
    assert!(gate.blocked(job).is_none());
    r.tick();
    assert_eq!(
        r.status(job),
        Status::Running { step: 0, run: 1 },
        "剛起的不能馬上算逾時"
    );
    // 又沒有了：已經在跑的不動，下一件才等。
    slot.clear();
    let next = r.open(AI1);
    r.tick();
    assert_eq!((r.stops_of(job, 1), r.kills_of(job, 1)), (0, 0));
    assert!(gate.blocked(next).is_some());
}

/// 手上沒有版本時，還在跑的舊工人撞額度又沒帶帳號：照樣問得到現在登入誰（用 PATH 上那支問，它只回答、不做事），
/// 停的是那個帳號，不是要人手動放開的「讀不到帳號」那一列。`me` 改成那一格空的就回錯，這支會紅。
#[test]
fn a_quota_hit_without_a_verified_claude_still_knows_the_account() {
    let slot = watch::AiProgram::new(Some("/opt/claude-a".to_string()));
    let mut r = rig_with("no-claude-quota", Some(slot.clone()), Some("a@x.com"));
    let job = r.open(AI1);
    r.tick();
    slot.clear();
    let until = r.t + 3_600 * SEC;
    r.finish_quota(job, 1, Outcome::QuotaHit, None, Some(rejected(until)));
    r.tick();
    assert_eq!(accounts(&r)[0].0, "a@x.com", "{:?}", accounts(&r));
}

/// 第二道：沒經過起 AI 前那一關（這裡關掉整組，像升版檢查）、那一格又是空的，派工單也組不出來，
/// 不會退回去用 `ai_argv` 裡 PATH 上沒驗過的那支。`ai_argv` 改成頂替會紅。
#[test]
fn an_order_never_falls_back_to_the_unverified_program() {
    let slot = watch::AiProgram::new(None);
    let mut r = rig_config("no-claude-order", None, |c| {
        c.ai_program = Some(slot.clone());
        c.quota_pause = false;
    });
    let job = r.open(AI1);
    r.ticks(2);
    assert!(r.starts().is_empty(), "{:?}", r.starts());
    assert!(r.has_error("派工單組不出來"), "{:?}", r.w().errors);
    assert!(read_order(&r.dir(job, 1)).unwrap().is_none(), "寫了派工單");
    slot.set("/opt/claude-a".to_string());
    r.tick();
    assert_eq!(r.order(job, 1).ai.argv[0], "/opt/claude-a");
}

#[test]
fn row_53_worker_started_this_round_counts_as_alive_for_the_next_run() {
    // 同一刻（同一輪）先起了執行 1 的工人，執行 1 被判不見、換成執行 2，再交執行 2：
    // 名單是這一輪一開始問的，執行 1 的工人要靠「自己起的加進名單」才看得到，不能起第二個。
    let r = rig("r53");
    let job = r.open(AI1);
    let mut w = r.fresh();
    assert_eq!(w.start_worker(r.t, job, 0, 1, 1), Dispatch::Done);
    assert_eq!(r.starts(), vec![r.unit(job, 1)]);
    send(&r.h, job, Event::Lost { run: 1 }, P).unwrap();
    assert_eq!(r.status(job), Status::Running { step: 0, run: 2 });
    assert_eq!(w.start_worker(r.t, job, 0, 2, 1), Dispatch::NotYet);
    assert_eq!(
        r.starts(),
        vec![r.unit(job, 1)],
        "同一件工作的舊工人還活著就起了新的"
    );
    assert_eq!(r.sys.w().alive_asked, 1, "同一刻只問系統一次");
}

#[test]
fn row_54_one_round_starting_three_workers_asks_the_system_once() {
    let mut r = rig("r54");
    let jobs = [r.open(AI1), r.open(AI1), r.open(AI1)];
    r.tick();
    assert_eq!(r.starts().len(), 3);
    assert_eq!(
        r.sys.w().alive_asked,
        1,
        "起 3 個工人加巡一輪，只問一次活著的名單"
    );
    assert_eq!(r.sys.w().rounds, 1, "同一輪只說一次「新的一輪」");
    r.tick();
    assert_eq!(r.sys.w().alive_asked, 2, "下一輪再問一次");
    assert_eq!(r.sys.w().rounds, 2);
    for job in jobs {
        assert_eq!(
            r.run_row(job, 1).worker.as_deref(),
            Some(r.unit(job, 1).as_str())
        );
    }
}

#[test]
fn row_55_failed_stop_request_is_retried_next_round_then_not_again() {
    let mut r = rig("r55");
    r.alive(99, 1);
    r.sys.w().stop_fails = 1;
    r.tick();
    assert_eq!(r.stops_of(99, 1), 0);
    assert!(r.has_error("請收失敗"), "{:?}", r.w().errors);
    r.tick();
    assert_eq!(r.stops_of(99, 1), 1, "請失敗的下一輪再請");
    r.ticks(5);
    assert_eq!(r.stops_of(99, 1), 1, "請成功之後不再請");
}

/// 讓之後每次改 `runs` 的期限都失敗（續期寫不進去）。
fn fail_renewals(r: &Rig) {
    Connection::open(&r.db)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER test_fail BEFORE UPDATE OF lease_until ON runs \
             BEGIN SELECT RAISE(ABORT, '測試故意讓續期失敗'); END;",
        )
        .unwrap();
}

fn heal_renewals(r: &Rig) {
    Connection::open(&r.db)
        .unwrap()
        .execute_batch("DROP TRIGGER test_fail;")
        .unwrap();
}

#[test]
fn row_56_three_beats_in_one_round_are_written_once() {
    let mut r = rig("r56");
    let jobs = [r.open(AI1), r.open(AI1), r.open(AI1)];
    r.tick();
    r.tick();
    for job in jobs {
        r.beat(job, 1, 1, Some(r.t));
    }
    let (count, _) = r.h.spent();
    r.tick();
    // 一輪本來就有一次：列完清單後等磁碟（`Handle::flush`，算在寫資料檔裡）；續期另外只寫一次。
    assert_eq!(r.h.spent().0, count + 2, "三個工人的續期只寫了一次");
    assert_eq!(r.w().beats, 3);
    for job in jobs {
        assert_eq!(r.run_row(job, 1).lease_until, Some(r.t + 60 * SEC));
    }
}

#[test]
fn row_57_failed_renewal_is_written_next_round_and_not_expired_meanwhile() {
    // 平常那輪：三個工人回報，續期寫失敗，下一輪（沒有新回報）照樣寫進去。
    let mut r = rig("r57");
    let jobs = [r.open(AI1), r.open(AI1), r.open(AI1)];
    r.tick();
    for job in jobs {
        r.beat(job, 1, 1, None);
    }
    fail_renewals(&r);
    r.tick();
    assert!(r.has_error("續期整批沒寫進去"), "{:?}", r.w().errors);
    let renewed_at = r.t;
    heal_renewals(&r);
    r.tick();
    for job in jobs {
        assert!(
            r.run_row(job, 1).lease_until >= Some(renewed_at + 60 * SEC),
            "工作 {job} 寫失敗的續期下一輪沒補寫"
        );
    }

    // 補課那輪：工人之後都沒有新回報。補課續期寫失敗，下一輪已經過了資料檔裡的舊期限，
    // 要照留著重寫的期限算、不判過期，並把它寫進去。
    let mut r = rig("r57-away");
    let job = r.open(AI1);
    r.tick();
    let lent_until = r.run_row(job, 1).lease_until.unwrap();
    r.restart();
    fail_renewals(&r);
    r.tick_after(50 * SEC);
    assert!(r.has_error("續期整批沒寫進去"), "{:?}", r.w().errors);
    let away_until = r.t + 60 * SEC;
    heal_renewals(&r);
    r.tick_after(15 * SEC);
    assert!(r.t > lent_until, "時間沒推過資料檔裡的舊期限");
    assert_eq!(r.stops_of(job, 1), 0, "補課續期還沒寫進去就被判過期");
    assert_eq!(r.w().lease_expired_alive, 0);
    assert_eq!(r.run_row(job, 1).lease_until, Some(away_until));
}

#[test]
fn row_58_round_report_counts_system_calls_including_starts() {
    // 第一輪是補課：問名單 1、起 1、問程序編號 1、補課核對主程序 1。
    let mut r = rig("r58");
    r.open(AI1);
    assert_eq!(r.tick().sys.0, 4);
    assert_eq!(r.w().sys.0, 4);
    // 先空巡一輪（補課那輪），再起 1 個：問名單 1、起 1、問程序編號 1。
    let mut r = rig("r58-plain");
    r.tick();
    r.open(AI1);
    assert_eq!(r.tick().sys.0, 3);
    assert_eq!(r.tick().sys.0, 1, "沒事做的一輪只問一次名單");
}

#[test]
fn row_59_last_beat_of_a_worker_found_gone_is_kept_on_the_closed_run() {
    // 同一輪有新回報、名單上卻已經不在：那份回報的最後輸出時間照樣記在結束的那一列上。
    let mut r = rig("r59");
    let job = r.open(AI1);
    r.tick();
    r.tick();
    let out = r.t;
    r.beat(job, 1, 1, Some(out));
    r.die(job, 1);
    r.tick();
    assert_eq!(r.count(job, "worker_lost"), 1);
    let row = r.run_row(job, 1);
    assert!(row.ended_at.is_some());
    assert_eq!(row.last_output_at, Some(out), "最後一份回報沒記到");
    assert_eq!(row.present_changed_at, Some(r.t), "不在的翻面時間要是現在");
}

/// 回報帶帳號：記進這次執行那一列；之後的回報帶別的帳號（中途被切帳號工具換掉）不改，記的是開始時的。
/// 拿掉巡查收回報後送帳號那段，這列會紅。
#[test]
fn row_60_beat_account_is_recorded_once() {
    let mut r = rig("r60");
    let job = r.open(AI1);
    r.tick();
    assert_eq!(r.run_row(job, 1).account, None);
    r.beat_as(job, 1, 1, None, Some("first@example.com"));
    r.tick();
    assert_eq!(
        r.run_row(job, 1).account.as_deref(),
        Some("first@example.com"),
        "回報帶的帳號沒記上"
    );
    r.beat_as(job, 1, 2, None, Some("second@example.com"));
    r.tick();
    assert_eq!(
        r.run_row(job, 1).account.as_deref(),
        Some("first@example.com"),
        "後來的回報把帳號換掉了"
    );
    // 讀不到帳號的回報（沒帶）不洗掉已經記的。
    r.beat(job, 1, 3, None);
    r.tick();
    assert_eq!(
        r.run_row(job, 1).account.as_deref(),
        Some("first@example.com")
    );
}

/// AI 一起來就交結果（兩輪巡查之間，回報還沒被讀過）：帳號從結果檔記上，那一列結束後也查得到。
/// 拿掉收結果前送帳號那段，這列會紅。
#[test]
fn row_61_account_from_result_when_ai_finishes_before_any_beat_is_read() {
    let mut r = rig("r61");
    let job = r.open(AI1);
    r.tick();
    r.finish_as(job, 1, passed(), Some("you@example.com"));
    r.tick();
    assert_eq!(r.status(job), Status::Done);
    let row = r.run_row(job, 1);
    assert!(row.ended_at.is_some());
    assert_eq!(
        row.account.as_deref(),
        Some("you@example.com"),
        "只交了結果的那次沒記到帳號"
    );
}

/// 回報帶模型：第一次的記進這次執行那一列（連同步驟表的寫法），之後的回報不改。拿掉巡查收回報後送模型那段，這列會紅。
#[test]
fn row_61b_beat_model_is_recorded_once() {
    let mut r = rig("r61b");
    let job = r.open(AI1);
    r.tick();
    let beat = |r: &Rig, seq: u64, model: &str| {
        r.beat(job, 1, seq, None);
        let mut b = foreman::worker::message::read_beat(&r.dir(job, 1))
            .unwrap()
            .unwrap();
        b.model = Some(model.to_string());
        b.model_asked = Some("opus".to_string());
        write_beat(&r.dir(job, 1), &b).unwrap();
    };
    for (seq, model) in [(1, "claude-opus-5-5"), (2, "claude-opus-5-6")] {
        beat(&r, seq, model);
        r.tick();
        let row = r.run_row(job, 1);
        assert_eq!(row.model.as_deref(), Some("claude-opus-5-5"), "第 {seq} 次");
    }
    assert_eq!(asked(&r, job).as_deref(), Some("opus"));
}

/// 只有結果檔帶模型（AI 一起來就交結果）：那一列結束後也查得到。拿掉收結果前送模型那段，這列會紅。
#[test]
fn row_61c_model_from_result_when_no_beat_was_read() {
    let mut r = rig("r61c");
    let job = r.open(AI1);
    r.tick();
    r.finish_as(job, 1, passed(), None);
    let mut f = foreman::worker::message::read_finish(&r.dir(job, 1))
        .unwrap()
        .unwrap();
    f.model = Some("claude-opus-5-6".to_string());
    f.model_asked = Some("opus".to_string());
    write_finish(&r.dir(job, 1), &f).unwrap();
    r.tick();
    assert_eq!(r.status(job), Status::Done);
    let row = r.run_row(job, 1);
    assert_eq!(row.model.as_deref(), Some("claude-opus-5-6"));
    assert_eq!(asked(&r, job).as_deref(), Some("opus"));
}

/// 第一次執行記的「步驟表寫的模型」。
fn asked(r: &Rig, job: JobId) -> Option<String> {
    Connection::open(&r.db)
        .unwrap()
        .query_row(
            "SELECT model_asked FROM runs WHERE job_id = ?1 AND run = 1",
            [job],
            |r| r.get(0),
        )
        .unwrap()
}

/// 換 AI 的環境變數（`claude-check` 第 8 項用）：換掉之後新派的派工單帶新的，已經派出去的不動；回換掉前的那一份，換回後照舊。
#[test]
fn row_62_set_ai_env_only_changes_orders_written_after_it() {
    let mut r = rig("r62");
    let first = r.open(AI1);
    r.tick();
    let before = r.order(first, 1).ai.env;
    let mut env = before.clone();
    env.insert(
        "CLAUDE_AUTOCOMPACT_PCT_OVERRIDE".to_string(),
        "20".to_string(),
    );
    let old = r.engine.hand_mut().set_ai_env(env.clone());
    assert_eq!(old, before, "回的不是換掉前的那一份");
    let second = r.open(AI1);
    r.tick();
    assert_eq!(r.order(second, 1).ai.env, env, "換了之後新派的沒帶新的");
    assert_eq!(r.order(first, 1).ai.env, before, "已經派出去的被改了");
    r.engine.hand_mut().set_ai_env(old);
    let third = r.open(AI1);
    r.tick();
    assert_eq!(r.order(third, 1).ai.env, before, "換回後沒照舊");
}

#[test]
fn row_63_empty_order_left_by_a_power_loss_is_moved_aside_and_rewritten() {
    // 派工單不等磁碟（`write_order`）：起了工人、還沒記借出就停電，重開後資料夾在、派工單卻是空的。
    let mut r = rig("r63");
    let job = r.open(AI1);
    std::fs::create_dir_all(r.dir(job, 1)).unwrap();
    std::fs::write(r.dir(job, 1).join(ORDER_FILE), "").unwrap();
    r.tick();
    assert_eq!(r.starts().len(), 1, "空的派工單不算數，照樣起工人");
    assert_eq!(r.status(job), Status::Running { step: 0, run: 1 });
    let moved = std::fs::read_dir(&r.runs)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("j{job}-r1.old-"))
        })
        .count();
    assert_eq!(moved, 1, "空的那張搬到旁邊，沒有刪");
    let order = read_order(&r.dir(job, 1)).unwrap().unwrap();
    assert_eq!(order.opened_at, Some(r.run_row(job, 1).started_at));
}

/// 一格背景做的程式格子（`fake-wait`，腳本是 w.json）。
const WAIT1: &str = r#"title = "背景等一下"
name = "wait1"
format = 1

[[step]]
id = "w"
kind = "program"
action = "fake-wait"
script = "w.json"
"#;

/// 開資料夾那格（碰程式碼、要專案登記過），後面一格 AI。
const OPEN_THEN_AI: &str = r#"title = "開資料夾再叫 AI"
name = "open-ai"
format = 1

[[step]]
id = "open"
kind = "program"
action = "open-workspace"

[[step]]
id = "x"
kind = "ai"
prompt = "p/a.md"
"#;

/// 凍結表時 w.json 給固定內容、p/a.md 是「做一件事」。
fn with_files(table: &str, title: &str) -> NewJob {
    let read = |path: &str| match path {
        "w.json" => Ok(r#"{"ms": 60000}"#.to_string()),
        "p/a.md" => Ok("做一件事".to_string()),
        _ => Err(FileError::Missing),
    };
    NewJob {
        stream: None,
        project: "foreman".to_string(),
        title: title.to_string(),
        snapshot: freeze(table, &read).unwrap().0,
        given: BTreeMap::new(),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        by: By::Program,
        opening: foreman::store::Opening::StartNow,
        brief: Default::default(),
    }
}

fn program_order(r: &Rig, job: JobId, run: u64) -> foreman::engine::program::message::ProgramOrder {
    program_message::read_order(&r.dir(job, run))
        .unwrap()
        .unwrap_or_else(|| panic!("工作 {job} 執行 {run} 沒有程式格子的派工單"))
}

/// 背景做的程式格子：派工單寫成 `program-order.json`（沒有 AI 那張）、起的是 `foreman program`，跟 AI 格子一樣記借出；
/// 結果檔 `program-result.json` 交回後照它往下走。
#[test]
fn row_64_background_program_step_gets_its_own_order_and_program() {
    let mut r = rig("r64");
    let job = r.open_new(with_files(WAIT1, "背景"));
    r.tick();
    let dir = r.dir(job, 1);
    assert!(!dir.join(ORDER_FILE).exists(), "程式格子不寫 AI 的派工單");
    let o = program_order(&r, job, 1);
    assert_eq!((o.job, o.run, o.entry), (job, 1, 1));
    assert_eq!(
        (o.step_name.as_str(), o.action.as_str()),
        ("w", "fake-wait")
    );
    assert_eq!(o.key, format!("{job}:w:1"));
    let script = o.script.unwrap();
    assert_eq!(
        (script.path.as_str(), script.text.as_str()),
        ("w.json", r#"{"ms": 60000}"#)
    );
    assert_eq!(o.beat_every_ms, Some(10_000), "回報間隔照設定");
    assert_eq!(o.workspace, None, "不碰程式碼的動作不帶專案與資料夾");
    assert_eq!(Some(o.started_at), Some(r.run_row(job, 1).started_at));
    let cmd = r.sys.w().commands[0].clone();
    assert_eq!(cmd[..2], [OsString::from("/opt/foreman"), "program".into()]);
    assert_eq!(cmd[2], dir.into_os_string(), "執行資料夾接在最後");
    assert_eq!(
        r.run_row(job, 1).worker.as_deref(),
        Some(r.unit(job, 1).as_str()),
        "跟 AI 格子一樣記借出"
    );
    hand_in_pass(&r, job, 1);
    r.die(job, 1);
    r.tick();
    assert_eq!(r.status(job), Status::Done);
}

/// 扮演背景程式交回「過」，沒有別的。
fn hand_in_pass(r: &Rig, job: JobId, run: u64) {
    program_message::write_finish(
        &r.dir(job, run),
        &ProgramFinish {
            format: program_message::FORMAT,
            run,
            outcome: ProgramOutcome::Passed {
                facts: BTreeMap::new(),
                pr: None,
            },
            report: None,
            checks: None,
            probe: None,
            ci: None,
            changed: None,
            compared: false,
            judged: None,
        },
    )
    .unwrap();
}

/// 查專案的派工單寫上啟動時給的防護資料夾在哪（那一格看 PATH 時放過它）；前一格開資料夾的沒有。
#[test]
fn only_the_probe_order_says_where_the_guard_folder_is() {
    const TABLE: &str = include_str!("../../../tables/project-check.toml");
    let guard = PathBuf::from("/srv/repo/guard/bin");
    let mut r = rig_config("probe-guard", None, |c| {
        c.path_prepend = Some(guard.clone());
    });
    let project = Project {
        name: "foreman".to_string(),
        path: "/srv/repo".to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: Some("check.sh".to_string()),
        pick: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    r.h.set_project(project, By::Program).unwrap();
    let job = r.open_new(with_files(TABLE, "查專案"));
    r.tick();
    let open = program_order(&r, job, 1);
    assert_eq!(open.action, "open-workspace");
    assert_eq!(open.path_prepend, None);
    hand_in_pass(&r, job, 1);
    r.die(job, 1);
    r.tick();
    // 收結果的那一輪走到下一格，再一輪才派。
    r.tick();
    let probe = program_order(&r, job, 2);
    assert_eq!(probe.action, "probe-project");
    assert_eq!(probe.path_prepend, Some(guard));
}

/// 每次派工都讀當下的專案登記：落後主分支照合中途改了，下一次執行（含按重試）的派工單就帶新的。
/// 碰到補跑時檢查腳本跟內容不同版、AI 修不了時，退法是先關掉它再按重試，靠的就是這一點。
#[test]
fn each_order_carries_the_merge_behind_registered_at_that_time() {
    const TABLE: &str = include_str!("../../../tables/project-check.toml");
    let mut r = rig("merge-behind-order");
    let mut project = Project {
        name: "foreman".to_string(),
        path: "/srv/repo".to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: Some("check.sh".to_string()),
        pick: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: true,
    };
    r.h.set_project_as(project.clone(), By::Cli, true).unwrap();
    let job = r.open_new(with_files(TABLE, "查專案"));
    r.tick();
    let first = program_order(&r, job, 1);
    assert!(first.workspace.unwrap().project.merge_behind, "登記開著");
    project.merge_behind = false;
    r.h.set_project(project, By::Program).unwrap();
    hand_in_pass(&r, job, 1);
    r.die(job, 1);
    r.tick();
    r.tick();
    let next = program_order(&r, job, 2);
    assert!(
        !next.workspace.unwrap().project.merge_behind,
        "改了登記，下一次照新的"
    );
}

/// 碰程式碼的動作、專案沒登記：停下，原因寫要下的兩道指令，不起程式；登記之後按再試，派工單帶專案與兩份資料夾。
#[test]
fn row_65_unregistered_project_stops_with_the_command_then_retry_goes_on() {
    let mut r = rig("r65");
    let job = r.open_new(with_files(OPEN_THEN_AI, "開資料夾"));
    r.tick();
    assert!(r.starts().is_empty(), "沒登記不起程式");
    assert_eq!(
        r.why(job),
        format!(
            "專案 foreman 還沒登記 repo 在哪：先跑 foreman project set foreman --path <repo 的資料夾>，再跑 foreman job retry {job} --seen <foreman job show {job} 印的版本號>"
        )
    );
    let project = Project {
        name: "foreman".to_string(),
        path: "/srv/repo".to_string(),
        remote: Some("https://example.com/repo.git".to_string()),
        branch: "main".to_string(),
        checks: Some("scripts/check.sh".to_string()),
        pick: Some(vec![foreman::store::ProjectPick {
            paths: vec!["web/".to_string()],
            run: vec!["web".to_string()],
        }]),
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    r.h.set_project(project.clone(), By::Program).unwrap();
    let retry = |r: &Rig| {
        let Status::WaitingYou { run: stopped, .. } = r.status(job) else {
            panic!("應該停下等你");
        };
        send(&r.h, job, Event::Retry { run: stopped }, P).unwrap();
    };
    // 登記了、還沒查過跑不跑得起來：這件開工作時專案還沒登記、沒擋到，由這裡擋。拿掉 `program_order` 那道會紅。
    retry(&r);
    r.tick();
    assert!(r.starts().is_empty(), "還沒查過不起程式");
    let why = r.why(job);
    assert!(
        why.contains("還沒查過跑不跑得起來") && why.contains("查過之後按〔重試〕"),
        "{why}"
    );
    store_common::mark_checked(&r.db, "foreman");
    retry(&r);
    r.tick();
    let Status::Running { step: 0, run } = r.status(job) else {
        panic!("再試後應該在跑開資料夾那格：{:?}", r.status(job));
    };
    let o = program_order(&r, job, run);
    let ws = o.workspace.expect("碰程式碼的動作帶專案與資料夾");
    let places = Places::beside_work(&work_root(&r.runs));
    assert_eq!(ws.project, project);
    assert_eq!((ws.ai, ws.control), (places.ai(job), places.control(job)));
    assert_eq!(ws.title, "開資料夾");
    // 先跑哪種只給跑檢查那格：別格多帶了，紅隊那支比派工單時會當成動過手腳（redteam-gate.mjs 的 `orderOff`）。
    assert!(o.pick.is_empty(), "{:?}", o.pick);
    assert_eq!(r.starts(), vec![r.unit(job, run)]);
}

/// 沒經過登記那道檢查的真專案，走到開資料夾那格一樣停下：測試環境的，與接真的 GitHub 的開發版（測試跑的就是開發版）。
/// 拿掉 `workspace_part` 條件的前半，第一列紅；拿掉後半，第二列紅。
#[test]
fn row_80_a_real_project_never_gets_an_order_where_the_ai_can_merge() {
    use foreman::worker::watch::GithubMode;
    let real = "https://github.com/someone/shop.git";
    let practice = "https://github.com/yukaisu/foreman-playground.git";
    for (name, stage, gh, remote, stops) in [
        ("stage", true, false, real, true),
        ("dev", false, true, real, true),
        ("plain", false, false, real, false),
        ("stage-practice", true, false, practice, false),
        ("dev-practice", false, true, practice, false),
    ] {
        let mut r = rig_config(&format!("r80-{name}"), None, |c| {
            c.stage = stage;
            if gh {
                c.github = GithubMode::Gh;
            }
        });
        let project = Project {
            name: "foreman".to_string(),
            path: "/srv/repo".to_string(),
            remote: Some(remote.to_string()),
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
        r.h.set_project(project, By::Program).unwrap();
        store_common::mark_checked(&r.db, "foreman");
        let job = r.open_new(with_files(OPEN_THEN_AI, "開資料夾"));
        r.tick();
        assert_eq!(r.starts().is_empty(), stops, "{name}");
        if stops {
            assert!(
                r.why(job).contains("只准動練習專案"),
                "{name}：{}",
                r.why(job)
            );
        }
    }
}

/// 跑檢查那格的派工單帶的誘餌登入位置，跟給 AI 的是同一個（保護清單擋的也是它）。
/// 組派工單時不填的話這列紅。
#[test]
fn row_79_the_checks_order_points_at_the_same_decoy_as_the_ai() {
    const CHECKS1: &str = r#"title = "只跑檢查"
name = "checks1"
format = 1

[[step]]
id = "checks"
kind = "program"
action = "run-checks"
script = "w.json"
"#;
    let mut r = rig_config("r79", None, |c| c.path_prepend = Some("/g/bin".into()));
    let decoy = "/d/foreman.db-claude/decoy-gh";
    let env = BTreeMap::from([("GH_CONFIG_DIR".to_string(), decoy.to_string())]);
    r.engine.hand_mut().set_ai_env(env);
    let project = Project {
        name: "foreman".to_string(),
        path: "/srv/repo".to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        pick: Some(vec![foreman::store::ProjectPick {
            paths: vec!["web/".to_string()],
            run: vec!["web".to_string()],
        }]),
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    r.h.set_project(project, By::Program).unwrap();
    let job = r.open_new(with_files(CHECKS1, "跑檢查"));
    r.tick();
    let o = program_order(&r, job, 1);
    assert_eq!(o.action, "run-checks");
    assert_eq!(o.pick.len(), 1, "跑檢查那格要帶專案登記的先跑哪種");
    assert_eq!(o.path_prepend, None, "防護在哪只給查專案那格");
    assert_eq!(o.decoy.as_deref(), Some(Path::new(decoy)));
}

/// 合併那格可能在這台電腦重跑檢查：派工單帶盯著的檔（含控制程式那份的 git 設定）、誘餌登入、之前不穩過的測試，
/// 不帶先跑哪幾種（只跑整套）。少帶不穩過的，同一個測試第二次不穩認不出來。
#[test]
fn the_merge_order_carries_what_a_rerun_needs() {
    const MERGE1: &str = r#"title = "只合併"
name = "merge1"
format = 1

[[step]]
id = "merge"
kind = "program"
action = "merge"
"#;
    let decoy = "/d/foreman.db-claude/decoy-gh";
    let mut r = rig_config("merge-order", None, |c| {
        c.watch_files = true;
        c.path_prepend = Some("/g/bin".into());
        c.ai_env
            .insert("GH_CONFIG_DIR".to_string(), decoy.to_string());
    });
    let project = Project {
        name: "foreman".to_string(),
        path: "/srv/repo".to_string(),
        remote: Some("https://github.com/o/r".to_string()),
        branch: "main".to_string(),
        checks: Some("check.sh".to_string()),
        pick: Some(vec![foreman::store::ProjectPick {
            paths: vec!["web/".to_string()],
            run: vec!["web".to_string()],
        }]),
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    r.h.set_project(project, By::Program).unwrap();
    let job = r.open_new(with_files(MERGE1, "合併"));
    rusqlite::Connection::open(&r.db)
        .unwrap()
        .execute(
            "INSERT INTO checks (job_id, run, place, total, red, skipped, flaky, at, first_red, outcome) \
             VALUES (?1, 0, 'local', 3, '[]', '[]', '[\"a::b\"]', 1, '第一次紅', 'passed')",
            [job],
        )
        .unwrap();
    r.tick();
    let o = program_order(&r, job, 1);
    assert_eq!(o.action, "merge");
    // 紅隊那支比派工單時不認得這一欄，多帶了會當成動過手腳（redteam-gate.mjs 的 `orderOff`）。
    assert_eq!(o.path_prepend, None);
    assert_eq!(o.decoy.as_deref(), Some(Path::new(decoy)));
    let spots = o.watch.unwrap().spots;
    let control = format!("-repos/j{job}/.git/config");
    assert!(
        spots
            .iter()
            .any(|s| s.path.to_string_lossy().ends_with(&control)),
        "沒盯控制程式那份的 git 設定：{spots:?}"
    );
    assert_eq!(o.flaky_before.len(), 1);
    assert_eq!(o.flaky_before[0].name, "a::b");
    assert!(o.pick.is_empty(), "{:?}", o.pick);
}

/// AI 格子的派工單：這件工作有控制程式那份（開資料夾那格做過）就改用 git 取回、帶那份的位置；
/// 第一個做事的 AI 不還原。沒有那份的照設定（預設複製）取回、不帶位置。每次派工都重看一次。
#[test]
fn row_66_ai_order_collects_with_git_only_when_the_control_copy_exists() {
    let mut r = rig("r66");
    let job = r.open(AI1);
    r.tick();
    let o = r.order(job, 1);
    assert_eq!(
        (o.collect, o.control, o.restore),
        (CollectKind::Copy, None, false)
    );
    // 控制程式那份出現了（歸屬記號已經是這件的，不會被搬開），工人不見後重派。
    let control = Places::beside_work(&work_root(&r.runs)).control(job);
    std::fs::create_dir_all(&control).unwrap();
    let init = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&control)
        .status()
        .unwrap();
    assert!(init.success());
    r.die(job, 1);
    r.ticks(2);
    let run = r.last_run(job);
    assert_eq!(run, 2);
    let o = r.order(job, run);
    assert_eq!(
        (o.collect, o.control, o.restore),
        (CollectKind::Git, Some(control.clone()), false)
    );
    // 這份表沒有開分支那格：有跑測試前留的紀錄也不當成開過分支，不還原、不給「這次的改動」。
    let was = serde_json::to_value((o.restore, &o.brief)).unwrap();
    std::fs::write(rerun_mark::note_of(&control), "{}").unwrap();
    r.die(job, run);
    r.ticks(2);
    let o = r.order(job, r.last_run(job));
    assert_eq!(o.run, 3);
    assert_eq!(serde_json::to_value((o.restore, &o.brief)).unwrap(), was);
}

/// 一份「5 小時那段被拒、`until` 重算」的額度（最上層被拒）。
fn rejected(until: Millis) -> Quota {
    Quota {
        status: "rejected".to_string(),
        resets_at: Some(until),
        limit: Some("five_hour".to_string()),
        windows: std::collections::BTreeMap::from([(
            "five_hour".to_string(),
            QuotaWindow {
                used: 100,
                resets_at: Some(until),
                status: Some("rejected".to_string()),
            },
        )]),
        raw: "{\"status\":\"rejected\"}".to_string(),
    }
}

/// 資料檔裡每個帳號：（帳號, 開始停的時間, 停到幾點）。
fn accounts(r: &Rig) -> Vec<(String, Option<Millis>, Option<Millis>)> {
    let c = Connection::open(&r.db).unwrap();
    let mut st = c
        .prepare("SELECT account, stopped_at, stopped_until FROM accounts ORDER BY account")
        .unwrap();
    st.query_map([], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// 撞額度：那次執行收成 limited、同一格換編號但不起工人（帳號停著），同一個帳號的另一件工作也不起；
/// 等的期間沒有借出，時限不起算（那一格時限 1 分鐘，停了一小時沒被判做太久）；停著的期間問「現在登入誰」
/// 記 15 秒才重問；停到的時間一過，下一輪兩件都起、帳號放開，接回的那次派工單寫「上一次做到一半」。
/// 拿掉 `watch.rs` 的第 5.5 步，「停著時不起」那幾行會紅；`seen()` 拿掉 `limited`，`interrupted` 那行會紅；
/// `me()` 不記著每輪重問，讀幾次那行會紅。
#[test]
fn row_67_quota_hit_stops_the_account_and_resumes_after_reset() {
    let mut r = rig_account("r67", "a@x.com");
    let job = r.open(AI1_LIMIT);
    r.tick();
    assert_eq!(r.starts().len(), 1);
    let until = r.t + 3_600 * SEC;
    r.finish_quota(
        job,
        1,
        Outcome::QuotaHit,
        Some("a@x.com"),
        Some(rejected(until)),
    );
    r.tick();
    assert_eq!(r.run_row(job, 1).result.as_deref(), Some("limited"));
    assert_eq!(r.status(job), Status::Running { step: 0, run: 2 });
    assert_eq!(accounts(&r)[0].2, Some(until), "{:?}", accounts(&r));
    // 舊工人收掉了（不然下一次要等它，看不出是額度擋的）。
    r.die(job, 1);
    let other = r.open(AI1);
    r.ticks(5);
    assert_eq!(r.starts().len(), 1, "帳號停著還起了工人");
    assert!(r.run_row(job, 2).worker.is_none(), "沒起就不該記借出");
    let gate = &r.engine.hand().config().gate;
    assert_eq!(
        gate.blocked(job).map(|b| b.why),
        Some(watch_gate::Why::Quota)
    );
    assert_eq!(
        gate.blocked(other).map(|b| b.why),
        Some(watch_gate::Why::Quota)
    );
    assert_eq!(
        account_reads(&r),
        1,
        "停著的期間 15 秒內只該問一次現在登入誰"
    );
    r.tick_after(watch_gate::ACCOUNT_KEEP);
    assert_eq!(account_reads(&r), 2, "記滿 15 秒要重問");
    r.tick_after(3_600 * SEC);
    assert_eq!(
        r.status(job),
        Status::Running { step: 0, run: 2 },
        "停著的期間不該算進時限"
    );
    r.ticks(2);
    assert_eq!(r.starts().len(), 3, "重算之後兩件都該起");
    assert_eq!(accounts(&r)[0].1, None, "到期的帳號要放開");
    assert!(r.engine.hand().config().gate.blocked(job).is_none());
    assert!(
        r.order(job, 2).interrupted,
        "撞額度後接回，要說上一次做到一半"
    );
}

/// 撞額度那筆寫入的前後各砍一次：停帳號寫進去了、「撞額度」還沒送就被砍，重開後結果檔還在、再寫一次無害
/// （開始停的時間不動），那一格只重派一次；送完之後再砍一次重開，也不會多派、帳號照樣停。
#[test]
fn row_68_killed_around_the_quota_write_reruns_once() {
    let mut r = rig_account("r68", "a@x.com");
    let job = r.open(AI1);
    r.tick();
    let until = r.t + 3_600 * SEC;
    r.finish_quota(
        job,
        1,
        Outcome::QuotaHit,
        Some("a@x.com"),
        Some(rejected(until)),
    );
    // 前一支控制程式已經停了帳號、還沒送事件就被砍。
    let first = r.t;
    r.h.account(foreman::store::AccountWrite::Seen {
        account: "a@x.com".to_string(),
        at: first,
        usage: Vec::new(),
        stop: Some(foreman::store::StopAccount {
            until: Some(until),
            raw: "x".to_string(),
            alert: "帳號 a@x.com 停了".to_string(),
        }),
    })
    .unwrap();
    r.restart();
    r.tick();
    assert_eq!(r.run_row(job, 1).result.as_deref(), Some("limited"));
    assert_eq!(r.last_run(job), 2);
    assert_eq!(
        accounts(&r),
        vec![("a@x.com".to_string(), Some(first), Some(until))]
    );
    // 送完之後又被砍：重開巡幾輪，不多派、帳號照樣停。
    r.restart();
    r.ticks(3);
    assert_eq!(r.last_run(job), 2);
    assert_eq!(r.starts().len(), 1);
    assert_eq!(accounts(&r)[0].2, Some(until));
}

/// 停到幾點只延長不縮短、說的重算時間已經過了至少停一分鐘：同一個帳號兩件工作先後撞額度，後到的那份重算時間比較早，
/// 帳號照樣停到比較晚的那個；之後又撞一次、說的重算時間已經過了，帳號停到現在加一分鐘，下一輪不會放開重派。
/// 拿掉 `store/writer.rs` 的「只延長」那段或 `gate::stop_of` 的保底，這列會紅。
#[test]
fn row_69_stop_time_only_grows_and_has_a_floor() {
    let mut r = rig_account("r69", "a@x.com");
    let early = r.open(AI1);
    let late = r.open(AI1);
    r.tick();
    assert_eq!(r.starts().len(), 2);
    let long = r.t + 7 * 86_400 * SEC;
    let short = r.t + 3_600 * SEC;
    r.finish_quota(
        early,
        1,
        Outcome::QuotaHit,
        Some("a@x.com"),
        Some(rejected(long)),
    );
    r.finish_quota(
        late,
        1,
        Outcome::QuotaHit,
        Some("a@x.com"),
        Some(rejected(short)),
    );
    r.tick();
    assert_eq!(r.run_row(early, 1).result.as_deref(), Some("limited"));
    assert_eq!(r.run_row(late, 1).result.as_deref(), Some("limited"));
    assert_eq!(accounts(&r)[0].2, Some(long), "後到的較早時間蓋短了停用");
    // 放開後又撞一次，這次說的重算時間是一秒前。
    r.h.account(foreman::store::AccountWrite::Release {
        account: "a@x.com".to_string(),
        by: foreman::store::By::Cli,
    })
    .unwrap();
    r.die(early, 1);
    r.die(late, 1);
    r.tick();
    let run = r.last_run(early);
    assert!(r.run_row(early, run).worker.is_some(), "放開後要起");
    r.finish_quota(
        early,
        run,
        Outcome::QuotaHit,
        Some("a@x.com"),
        Some(rejected(r.t - SEC)),
    );
    r.tick();
    let floor = r.t + watch_gate::MIN_STOP;
    assert_eq!(accounts(&r)[0].2, Some(floor), "{:?}", accounts(&r));
    let before = r.starts().len();
    r.die(early, run);
    r.ticks(5);
    assert_eq!(r.starts().len(), before, "保底一分鐘內不該重派");
}

/// 停帳號那筆寫不進去（不是資料檔關了）：這一輪不送「撞額度」，那次執行還沒結束、不換編號，結果檔留著下一輪再來。
/// 帳號名是空字串時資料表拒收（`accounts.account` 不能空），拿來演寫入出錯。
/// `record_quota` 要停帳號卻寫不進去時改回照樣往下，這列會紅。
#[test]
fn row_70_quota_stop_write_fails_keeps_the_result_for_next_round() {
    let mut r = rig_account("r70", "a@x.com");
    let job = r.open(AI1);
    r.tick();
    let until = r.t + 3_600 * SEC;
    r.finish_quota(job, 1, Outcome::QuotaHit, Some(""), Some(rejected(until)));
    r.ticks(3);
    assert_eq!(r.last_run(job), 1, "帳號沒停成就不該換編號重派");
    assert_eq!(r.run_row(job, 1).result, None);
    assert!(accounts(&r).is_empty(), "{:?}", accounts(&r));
}

/// 有帳號停著、卻讀不到現在登入的是誰（假 AI 印空行）：寧可晚跑，不起 AI、標成額度查不到；讀不到也記 15 秒才重讀，
/// 不每輪多等上限。`gate_check` 讀不到時改成照起，或 `me()` 讀不到不記著，這列會紅。
#[test]
fn row_71_unknown_account_while_one_is_stopped_holds_and_rereads_every_15s() {
    let mut r = rig_account("r71", "");
    r.h.account(foreman::store::AccountWrite::Seen {
        account: "a@x.com".to_string(),
        at: r.t,
        usage: Vec::new(),
        stop: Some(foreman::store::StopAccount {
            until: Some(r.t + 3_600 * SEC),
            raw: "x".to_string(),
            alert: "帳號 a@x.com 停了".to_string(),
        }),
    })
    .unwrap();
    let job = r.open(AI1);
    r.ticks(5);
    assert!(r.starts().is_empty(), "讀不到帳號還起了工人");
    assert_eq!(
        r.engine.hand().config().gate.blocked(job).map(|b| b.why),
        Some(watch_gate::Why::QuotaUnknown)
    );
    assert_eq!(account_reads(&r), 1, "讀不到也該記 15 秒");
    r.tick_after(watch_gate::ACCOUNT_KEEP);
    assert_eq!(account_reads(&r), 2);
}

/// 放棄後的收尾工人不是任何一次執行：收尾那一列是 `running` 時，名單裡的它不算沒人管、不請收；
/// 收尾那一列已經不是 `running`（收完了）卻還在名單上的，照沒人管的請收。
/// `round` 第 4 步拿掉「還在收的那幾件加進來」這列會紅。
#[test]
fn row_72_tidy_worker_is_left_alone_only_while_its_tidy_is_running() {
    let mut r = rig("r72");
    let (busy, finished) = (r.open(AI1), r.open(AI1));
    for job in [busy, finished] {
        drop_job(&r.h, job, "不做了", P).unwrap();
    }
    for (job, state) in [(busy, TidyState::Running), (finished, TidyState::Done)] {
        r.h.tidy(TidyWrite {
            job,
            state,
            detail: None,
            now: r.t,
            pr_state: None,
            next_at: None,
            kept: None,
        })
        .unwrap();
    }
    let names = r.engine.hand().names().clone();
    let (busy_unit, finished_unit) = (names.tidy_unit(busy), names.tidy_unit(finished));
    {
        let mut w = r.sys.w();
        w.alive.insert(busy_unit.clone());
        w.alive.insert(finished_unit.clone());
    }
    r.tick();
    let stops = r.sys.w().stops.clone();
    assert!(
        !stops.contains(&busy_unit),
        "還在收的收尾工人被請收：{stops:?}"
    );
    assert!(
        stops.contains(&finished_unit),
        "收完的收尾工人沒被請收：{stops:?}"
    );
}

/// 你在網頁說一句（跟〔送出〕同一支寫入），回它的 `chat` 編號。
fn say_line(r: &Rig, job: JobId, text: &str) -> i64 {
    r.h.mark(MarkAct::Say {
        job,
        text: text.to_string(),
        now: r.t,
    })
    .unwrap();
    Connection::open(&r.db)
        .unwrap()
        .query_row(
            "SELECT max(id) FROM chat WHERE job_id = ?1 AND who = 'you'",
            [job],
            |x| x.get(0),
        )
        .unwrap()
}

/// 扮演工人記下 AI 讀到了哪幾句。
fn heard(r: &Rig, job: JobId, run: u64, ids: &[i64]) {
    let file = HeardFile {
        format: FORMAT,
        prompt_at: Some(r.t),
        heard: ids.iter().map(|&id| Heard { id, at: r.t }).collect(),
    };
    write_heard(&r.dir(job, run), &file).unwrap();
}

/// 這件你說的每一句：「字|哪次執行讀到」，沒送到是「空」。
fn yours(r: &Rig, job: JobId) -> Vec<String> {
    let c = Connection::open(&r.db).unwrap();
    let mut st = c
        .prepare("SELECT text || '|' || coalesce(run, '空') FROM chat WHERE job_id = ?1 AND who = 'you' ORDER BY id")
        .unwrap();
    st.query_map([job], |x| x.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn ai_lines(r: &Rig, job: JobId) -> Vec<String> {
    let c = Connection::open(&r.db).unwrap();
    let mut st = c
        .prepare("SELECT seq || '|' || text FROM chat WHERE job_id = ?1 AND who = 'ai' ORDER BY id")
        .unwrap();
    st.query_map([job], |x| x.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// 插話：巡查把還沒送到的話寫成執行資料夾的 `say/<編號>.json`；工人寫的讀到、AI 說的話、回報的在做什麼，
/// 下一輪記進資料檔（都不加版本號）。控制程式重開後同名的 `say/` 檔只寫一次、AI 說的話不重寫。
#[test]
fn row_74_chat_is_relayed_and_what_the_ai_heard_and_said_is_kept() {
    let mut r = rig("r74");
    let job = r.open(AI1);
    r.tick();
    let id = say_line(&r, job, "欄位順序照畫面上的");
    let (version, _) = r.version(job);
    r.tick();
    let say = r.dir(job, 1).join(SAY_DIR).join(format!("{id}.json"));
    assert!(say.exists(), "巡查要寫 say/{id}.json");
    assert_eq!(
        yours(&r, job),
        ["欄位順序照畫面上的|空"],
        "寫進輸入不算讀到"
    );
    // 工人：AI 讀到那句、說了兩段，回報在做什麼。
    heard(&r, job, 1, &[id]);
    for (n, text) in [(1, "收到，欄位順序改成照畫面"), (2, "改好了，跑一次測試")]
    {
        let said = AiSaid {
            n,
            at: r.t,
            text: text.to_string(),
        };
        append_ai_said(&r.dir(job, 1), &said).unwrap();
    }
    let b = Beat {
        model: None,
        model_asked: None,
        format: FORMAT,
        seq: 1,
        at: r.t,
        ai_alive: true,
        last_output_at: Some(r.t),
        account: None,
        quota: None,
        doing: Some("改好了，跑一次測試".to_string()),
        repeats: Vec::new(),
    };
    write_beat(&r.dir(job, 1), &b).unwrap();
    r.tick();
    assert_eq!(yours(&r, job), ["欄位順序照畫面上的|1"]);
    assert_eq!(
        ai_lines(&r, job),
        ["1|收到，欄位順序改成照畫面", "2|改好了，跑一次測試"]
    );
    let doing: Option<String> = Connection::open(&r.db)
        .unwrap()
        .query_row(
            "SELECT doing FROM runs WHERE job_id = ?1 AND run = 1",
            [job],
            |x| x.get(0),
        )
        .unwrap();
    assert_eq!(doing.as_deref(), Some("改好了，跑一次測試"));
    assert_eq!(r.version(job).0, version, "對話與在做什麼都不加版本號");
    // 控制程式重開：記憶體裡記過哪些全忘，重讀同一份檔也不會多寫。
    r.restart();
    r.tick();
    r.tick();
    assert_eq!(ai_lines(&r, job).len(), 2, "AI 說的同一段只寫一次");
    assert_eq!(yours(&r, job), ["欄位順序照畫面上的|1"]);
    let says = std::fs::read_dir(r.dir(job, 1).join(SAY_DIR))
        .unwrap()
        .count();
    assert_eq!(says, 1);
}

/// 插話只送給會動手的格子：寫程式那格寫 `say/`；審查那格不寫、派工單也不帶，那句一直是沒送到。
#[test]
fn row_74b_your_words_are_not_relayed_to_a_review_step() {
    let table = AI2.replace("format = 1", "format = 4").replacen(
        "id = \"y\"\nkind = \"ai\"\nprompt = \"p/a.md\"",
        "id = \"y\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"review\"]",
        1,
    );
    assert!(table.contains("review"));
    let mut r = rig("r74b");
    let job = r.open(&table);
    r.tick();
    let first = say_line(&r, job, "欄位順序照畫面上的");
    r.tick();
    let say = |r: &Rig, run: u64, id: i64| {
        let file = r.dir(job, run).join(SAY_DIR).join(format!("{id}.json"));
        file.exists()
    };
    assert!(say(&r, 1, first), "寫程式那格照舊送");
    r.finish(job, 1, passed());
    r.die(job, 1);
    r.tick();
    r.tick();
    assert_eq!(r.status(job), Status::Running { step: 1, run: 2 });
    let second = say_line(&r, job, "按鈕改成藍色");
    r.tick();
    r.tick();
    assert!(
        r.order(job, 2).chat.is_empty(),
        "{:?}",
        r.order(job, 2).chat
    );
    assert!(!say(&r, 2, first) && !say(&r, 2, second), "審查那格不送");
    assert_eq!(yours(&r, job), ["欄位順序照畫面上的|空", "按鈕改成藍色|空"]);
}

/// 起審查那一刻還沒送到的話列在派工單的 `waiting_words`：看得到，但 `chat` 是空的、審查過了也不算讀到，
/// 之後會動手的那一格照樣收得到。
#[test]
fn waiting_words_are_shown_to_a_review_without_counting_as_heard() {
    let table = AI2.replace("format = 1", "format = 4").replacen(
        "id = \"x\"\nkind = \"ai\"\nprompt = \"p/a.md\"",
        "id = \"x\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"review\"]",
        1,
    );
    assert!(table.contains("review"));
    let mut r = rig("r74c");
    let job = r.open(&table);
    let id = say_line(&r, job, "還要加匯出");
    r.tick();
    let order = r.order(job, 1);
    assert!(order.chat.is_empty(), "{:?}", order.chat);
    let listed: Vec<_> = (order.waiting_words.iter())
        .map(|w| (w.id, w.text.as_str()))
        .collect();
    assert_eq!(listed, [(id, "還要加匯出")]);
    r.finish(job, 1, passed());
    r.die(job, 1);
    r.tick();
    r.tick();
    assert_eq!(yours(&r, job), ["還要加匯出|空"], "審查看過不算讀到");
    let next = r.order(job, 2);
    assert_eq!(next.chat.len(), 1, "會動手的那格收得到");
    assert!(next.waiting_words.is_empty(), "{:?}", next.waiting_words);
}

/// 他說過、還沒分的只請審查那格與交剩下的事那格（最後一格）分，讀過、沒讀過的都列；分好的每一格都帶。
/// 最後一格那半拿掉 `watch.rs` 的 `LEFTOVERS` 條件就紅：討論、量測沒有審查那一格，〔對話〕說的話會沒人分。
#[test]
fn settle_at_end_review_and_last_step_are_asked_to_sort() {
    let table = AI2.replace("format = 1", "format = 4").replacen(
        "id = \"y\"\nkind = \"ai\"\nprompt = \"p/a.md\"",
        "id = \"y\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"review\"]",
        1,
    );
    let mut r = rig("sort-asked");
    let job = r.open(&table);
    Connection::open(&r.db)
        .unwrap()
        .execute(
            "INSERT INTO said_sorted (job_id, seq, n, kind, gist, quote, src, said_at, at) \
             VALUES (?1, 1, 1, 'settled', '只顯示有沒有貨', '只要有沒有貨就好', 'talk:t#1', 5, 5)",
            [job],
        )
        .unwrap();
    say_line(&r, job, "欄位順序照畫面上的");
    r.tick();
    let first = r.order(job, 1);
    assert_eq!(first.chat.len(), 1);
    assert!(first.to_sort.is_empty() && first.code.is_none());
    r.finish(job, 1, passed());
    r.die(job, 1);
    say_line(&r, job, "按鈕都改成藍色的");
    r.tick();
    r.tick();
    assert_eq!(r.status(job), Status::Running { step: 1, run: 2 });
    let review = r.order(job, 2);
    let asked: Vec<&str> = review.to_sort.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(asked, ["欄位順序照畫面上的", "按鈕都改成藍色的"]);
    assert!(review.code.is_some(), "停下時要寫得出接手哪一件");
    for order in [&first, &review] {
        let gists: Vec<&str> = order.sorted.iter().map(|s| s.gist.as_str()).collect();
        assert_eq!(gists, ["只顯示有沒有貨"]);
    }

    // 最後一格（交剩下的事）也分：前面沒有審查那一格的表，〔對話〕說的只有這裡分得到。
    let last = AI2.replace("format = 1", "format = 7").replacen(
        "id = \"y\"\nkind = \"ai\"\nprompt = \"p/a.md\"",
        "id = \"y\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"leftovers\"]",
        1,
    ) + "\n[[step]]\nid = \"wrap-up\"\nkind = \"gate\"\ntitle = \"收尾\"\nask = \"wrap_up\"\n";
    let mut r = rig("sort-asked-last");
    let job = r.open(&last);
    say_line(&r, job, "示範用十二月那天的資料");
    r.tick();
    let first = r.order(job, 1);
    assert!(
        first.to_sort.is_empty(),
        "動手那格不分：{:?}",
        first.to_sort
    );
    r.finish(job, 1, passed());
    r.die(job, 1);
    r.tick();
    r.tick();
    assert_eq!(r.status(job), Status::Running { step: 1, run: 2 });
    let wrap = r.order(job, 2);
    let asked: Vec<&str> = wrap.to_sort.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(asked, ["示範用十二月那天的資料"]);
    assert!(wrap.code.is_some(), "停下時要寫得出接手哪一件");
}

/// 審查交的分類收下時存進資料檔，過、不過都存；沒分好的整份不存。
#[test]
fn what_a_review_sorted_is_kept_when_its_result_is_taken() {
    let table = AI2.replace("format = 1", "format = 4").replacen(
        "id = \"x\"\nkind = \"ai\"\nprompt = \"p/a.md\"",
        "id = \"x\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"review\"]",
        1,
    );
    let failed = || Outcome::Failed {
        reason: "少一個測試".to_string(),
    };
    for (name, outcome, words, want) in [
        ("sort-passed", passed(), 1, vec!["排哪"]),
        ("sort-failed", failed(), 1, vec!["排哪"]),
        ("sort-wrong", failed(), 9, vec![]),
    ] {
        let mut r = rig(name);
        let job = r.open(&table);
        say_line(&r, job, "沒貨的要不要排後面我再想想");
        r.tick();
        assert_eq!(r.order(job, 1).to_sort.len(), 1);
        let row = json!({"words": [words], "kind": "talking", "gist": "排哪"});
        let (form, _) = FormSaid::read(Some(&json!({ "said_sorted": [row] })));
        r.finish_with(job, 1, |f| Finish {
            outcome,
            form: Some(form),
            ..f
        });
        r.die(job, 1);
        r.tick();
        let kept = Reader::open(&r.db).unwrap().sorted(job).unwrap();
        let kept: Vec<&str> = kept.iter().map(|e| e.gist.as_str()).collect();
        assert_eq!(kept, want, "{name}");
    }
}

/// 收結果那輪先讀讀到紀錄：AI 讀到、交結果落在同一輪，那句照樣記成這次讀到，下一格的派工單不再帶。
/// 拿掉 `take_result` 裡先讀 `heard.json` 的那段，那句會一直是沒送到，下一格派工單又帶一次，這列紅。
#[test]
fn row_75_heard_in_the_same_round_as_the_result_still_counts() {
    let mut r = rig("r75");
    let job = r.open(AI2);
    r.tick();
    let id = say_line(&r, job, "先別動結帳頁");
    heard(&r, job, 1, &[id]);
    r.finish(job, 1, passed());
    r.die(job, 1);
    r.tick();
    assert_eq!(r.status(job), Status::Running { step: 1, run: 2 });
    assert_eq!(yours(&r, job), ["先別動結帳頁|1"]);
    r.tick();
    let order = r.order(job, 2);
    assert!(order.chat.is_empty(), "讀到過的不再帶：{:?}", order.chat);
}

/// 還沒送到的話跟著下一次派工單走（`order.chat`），工人不在、AI 沒讀到的也一樣。
#[test]
fn row_76_unheard_chat_goes_with_the_next_order() {
    let mut r = rig("r76");
    let job = r.open(AI2);
    r.tick();
    r.finish(job, 1, passed());
    r.die(job, 1);
    let id = say_line(&r, job, "日期用台北時間");
    r.tick();
    r.tick();
    let order = r.order(job, 2);
    let ids: Vec<i64> = order.chat.iter().map(|c| c.id).collect();
    assert_eq!(ids, [id]);
    assert_eq!(order.chat[0].text, "日期用台北時間");
}

/// 假造一筆登記：`session` 這段對話由這支測試自己的程序開著（程序活著、開始時間對得上），`entry` 是誰開的。
fn register(r: &Rig, name: &str, session: &str, entry: &str, start: Option<&str>) {
    let dir = sessions_dir(&r.runs);
    std::fs::create_dir_all(&dir).unwrap();
    let pid = std::process::id();
    let real = foreman::worker::editor::proc_start(pid).unwrap();
    let v = serde_json::json!({
        "pid": pid, "sessionId": session, "procStart": start.unwrap_or(&real),
        "kind": "interactive", "entrypoint": entry,
    });
    std::fs::write(dir.join(name), v.to_string()).unwrap();
}

/// 這件工作第 0 格要接回的對話（像被砍過重派：工人記過那段的編號）。
fn remember_talk(r: &Rig, job: JobId, session: &str) {
    foreman::worker::talks::remember(&r.runs, job, "x", session).unwrap();
}

/// 你在編輯器開著這一格要接回的那段對話：不起 AI，工作列寫原因；關掉（登記拿掉）下一輪就起。
/// 程式開的（`sdk-cli`）、程序開始時間對不上的舊登記、別段對話都不算。拿掉 `try_start` 的編輯器那關這列紅。
#[test]
fn row_77_an_open_editor_holds_the_ai_until_it_is_closed() {
    let mut r = rig("r77");
    let job = r.open(AI1);
    remember_talk(&r, job, "sess-1");
    register(&r, "1.json", "sess-1", "claude-vscode", None);
    // 不算的三種。
    register(&r, "2.json", "sess-1", "sdk-cli", None);
    register(&r, "3.json", "sess-1", "claude-vscode", Some("1"));
    register(&r, "4.json", "sess-2", "claude-vscode", None);
    std::fs::write(sessions_dir(&r.runs).join("9.key"), "not json").unwrap();
    r.tick();
    r.tick();
    assert!(r.starts().is_empty(), "編輯器開著時不起 AI");
    let gate = r.engine.hand().config().gate.clone();
    let b = gate.blocked(job).unwrap();
    assert_eq!(b.why, watch_gate::Why::EditorOpen);
    assert!(b.raw.starts_with(watch_gate::EDITOR_OPEN_ROW), "{}", b.raw);
    assert!(gate.editor_health().is_none(), ".key 不讀，不算讀不懂");
    // 在終端機接回的登記寫 `cli`，一樣算你開著。
    register(&r, "1.json", "sess-1", "cli", None);
    r.tick();
    assert!(r.starts().is_empty(), "終端機開著時不起 AI");
    std::fs::remove_file(sessions_dir(&r.runs).join("1.json")).unwrap();
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job, 1)], "關掉後下一輪就起");
    assert!(gate.blocked(job).is_none());
}

/// 登記讀不懂：照常起，頁頂亮提醒；讀得懂了提醒自己消失。沒有要接回的對話時不查（不亮也不擋）。
#[test]
fn row_78_unreadable_registrations_warn_but_do_not_hold() {
    let mut r = rig("r78");
    let dir = sessions_dir(&r.runs);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("5.json"), "{ 壞掉").unwrap();
    let first = r.open(AI1);
    r.tick();
    let gate = r.engine.hand().config().gate.clone();
    assert_eq!(
        r.starts(),
        vec![r.unit(first, 1)],
        "沒有要接回的對話：照常起"
    );
    assert!(gate.editor_health().is_none(), "沒查就不亮");
    let job = r.open(AI1);
    remember_talk(&r, job, "sess-1");
    r.tick();
    assert!(r.starts().contains(&r.unit(job, 1)), "讀不懂照常起");
    let (raw, _) = gate.editor_health().expect("頁頂要亮提醒");
    assert!(raw.starts_with(watch_gate::EDITOR_UNREADABLE), "{raw}");
    assert!(raw.contains("5.json"), "{raw}");
    // 讀得懂了：下一次查的時候提醒消失。
    std::fs::remove_file(dir.join("5.json")).unwrap();
    r.finish(
        job,
        1,
        Outcome::Failed {
            reason: "紅了".to_string(),
        },
    );
    r.die(job, 1);
    r.tick();
    // 工人跑過才有對話紀錄（第一次起之前寫的那份被當成舊的搬開了）：重試要接回這段。
    remember_talk(&r, job, "sess-1");
    let run = r.status(job).run().unwrap();
    let seen = r.version(job).0;
    send(&r.h, job, Event::Retry { run }, Actor::Cli { seen }).unwrap();
    r.tick();
    r.tick();
    assert!(
        gate.editor_health().is_none(),
        "讀得懂了提醒要消失：{:?} {:?}",
        r.status(job),
        r.starts()
    );
}

/// 背景程式重試時寫的「卡在哪」（執行資料夾的 `retry.json`）：讀到新回報那輪一起寫進那次執行的 `runs.retry`、
/// 發一則「這件變了」（版本號不變）、網頁資料的 `ai.retry` 有值；檔拿掉後下一份回報那輪清成空的、再發一則。
/// 拿掉巡查讀 `retry.json` 那段或 `ledger` 比對重試那欄，這列會紅。
#[test]
fn row_73_retry_note_is_stored_with_the_beat_and_notifies() {
    let mut r = rig("r73");
    let job = r.open(AI1);
    r.tick();
    let before = r.version(job);
    let note = program_message::RetryNote::new(
        "push-branch",
        3,
        at(1),
        at(70),
        at(1_800),
        "git push 失敗（結束碼 128）：連不上",
    );
    program_message::write_retry(&r.dir(job, 1), &note).unwrap();
    let changes = r.h.subscribe().unwrap();
    r.beat(job, 1, 1, None);
    r.tick();
    assert_eq!(
        r.run_row(job, 1).retry.as_deref(),
        Some(note.to_text().as_str()),
        "重試的情況沒記上"
    );
    let told: Vec<Changed> = changes.try_iter().collect();
    assert!(
        told.contains(&Changed::Job {
            job,
            version: before.0
        }),
        "重試的情況變了沒通知：{told:?}"
    );
    assert_eq!(r.version(job), before, "記帳欄不加版本號");
    let reader = Reader::open(&r.db).unwrap();
    let home = foreman::web::data::home(&reader, r.t).unwrap();
    let one = home["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == job)
        .unwrap()
        .clone();
    assert_eq!(one["ai"]["retry"]["attempt"], 3, "{one}");
    assert_eq!(one["ai"]["retry"]["raw"], note.raw.as_str());
    assert_eq!(one["ai"]["retry"]["after_you"], serde_json::Value::Null);

    // 同一份檔、新回報：不再通知。
    r.beat(job, 1, 2, None);
    r.tick();
    assert!(changes.try_recv().is_err(), "沒變也通知了");

    // 拿掉檔：下一份回報那輪清成空的，再通知一次。
    program_message::clear_retry(&r.dir(job, 1)).unwrap();
    r.beat(job, 1, 3, None);
    r.tick();
    assert_eq!(r.run_row(job, 1).retry, None);
    let told: Vec<Changed> = changes.try_iter().collect();
    assert_eq!(told.len(), 1, "{told:?}");
    let home = foreman::web::data::home(&Reader::open(&r.db).unwrap(), r.t).unwrap();
    let one = home["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == job)
        .unwrap()
        .clone();
    assert_eq!(one["ai"]["retry"], serde_json::Value::Null, "{one}");
}

/// 扮演工人在 `asks.jsonl` 記一行；`n` 是工人數到第幾筆（巡查不看它）。
fn ask_line(r: &Rig, job: JobId, n: u64, id: &str, verdict: &str) -> AskLine {
    let line = AskLine {
        n,
        at: r.t,
        tool_use_id: id.to_string(),
        tool: "Bash".to_string(),
        what: format!("指令 {id}"),
        agent: None,
        verdict: verdict.to_string(),
        layer: (verdict == "deny").then_some(Layer::List),
        rule: (verdict == "deny").then(|| "demo-merge".to_string()),
        why: None,
        by: None,
    };
    append_ask(&r.dir(job, 1), &line).unwrap();
    line
}

/// 資料檔裡這件被擋下的：（第幾行, 動作）。
fn denied(r: &Rig, job: JobId) -> Vec<(u64, String)> {
    let rows = Reader::open(&r.db).unwrap().denials(job).unwrap();
    rows.into_iter()
        .map(|d| (d.denied.n, d.denied.what))
        .collect()
}

/// 被擋下的動作下一輪就進資料檔（正在跑的那一格也看得到），不加版本號；准的不進去；控制程式重開不重寫。
/// 檔沒變就不重讀：壞的那一行只在檔變了的那輪記一次錯，不會每秒記一次。
#[test]
fn denied_actions_reach_the_database_next_round() {
    let mut r = rig("denied");
    let job = r.open(AI1);
    r.tick();
    let (version, _) = r.version(job);
    ask_line(&r, job, 1, "准的", "pass");
    ask_line(&r, job, 2, "擋的", "deny");
    r.tick();
    assert_eq!(denied(&r, job), [(2, "指令 擋的".to_string())]);
    assert_eq!(r.version(job).0, version, "擋下不加版本號");
    let file = r.dir(job, 1).join(ASKS_FILE);
    let mut bytes = std::fs::read(&file).unwrap();
    bytes.extend("壞的一行\n".as_bytes());
    std::fs::write(&file, bytes).unwrap();
    r.tick();
    assert!(r.has_error("第 3 行讀不懂"), "{:?}", r.w());
    r.tick();
    assert!(!r.has_error("第 3 行讀不懂"), "檔沒變卻又讀了一次");
    // 工人碰到壞行會從第 1 筆重數：照檔裡第幾行記才不會撞號。
    ask_line(&r, job, 1, "壞行之後", "deny");
    r.restart();
    r.tick();
    let want = [
        (2, "指令 擋的".to_string()),
        (4, "指令 壞行之後".to_string()),
    ];
    assert_eq!(denied(&r, job), want);
}

/// 收結果那輪先讀最後一次：被擋下跟交結果落在同一輪也不會漏。AI 改得到這個檔：寫一個超大的數、塞很長的字、
/// 弄壞一行，結果都照樣收得了，存進去的字截短。
#[test]
fn a_tampered_ask_log_does_not_stop_the_result() {
    let mut r = rig("denied-result");
    let job = r.open(AI1);
    r.tick();
    let mut line = ask_line(&r, job, u64::MAX, "x", "deny");
    line.tool_use_id = "y".to_string();
    line.what = "長".repeat(5_000);
    line.why = Some("長".repeat(5_000));
    line.agent = Some("長".repeat(5_000));
    append_ask(&r.dir(job, 1), &line).unwrap();
    let file = r.dir(job, 1).join(ASKS_FILE);
    let mut bytes = std::fs::read(&file).unwrap();
    bytes.extend(b"{\n");
    std::fs::write(&file, bytes).unwrap();
    r.finish(job, 1, passed());
    r.die(job, 1);
    r.tick();
    assert_eq!(r.status(job), Status::Done, "{:?}", r.w());
    let rows = Reader::open(&r.db).unwrap().denials(job).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].denied.what.chars().count(), 300);
    assert_eq!(rows[1].denied.why.as_ref().unwrap().chars().count(), 500);
    assert_eq!(rows[1].denied.agent.as_ref().unwrap().chars().count(), 60);
    assert_eq!(rows[0].denied.agent, None, "主 AI 下的");
}

/// 扮演工人在 `helpers.jsonl` 接一行：第 `nth` 個開始，或（`from` 有值）結束。
fn helper_line(r: &Rig, job: JobId, nth: usize, from: Option<EndFrom>) {
    let line = HelperLine {
        at: r.t,
        id: format!("t{nth}"),
        nth,
        kind: "Explore".to_string(),
        what: format!("找 {nth}"),
        end: from.map(|from| HelperEnd {
            from,
            status: Some("completed".to_string()),
            tools: Some(3),
            ms: Some(4_200),
            reported: Some(false),
        }),
    };
    helper_bytes(r, job, serde_json::to_string(&line).unwrap() + "\n");
}

fn helper_bytes(r: &Rig, job: JobId, text: String) {
    use std::io::Write;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(r.dir(job, 1).join(HELPERS_FILE));
    file.unwrap().write_all(text.as_bytes()).unwrap();
}

/// 資料檔裡這件的小幫手：（第幾個, 幾點開始, 花幾毫秒；沒結束是空的）。
fn helpers(r: &Rig, job: JobId) -> Vec<(i64, Option<Millis>, Option<i64>)> {
    let rows = Reader::open(&r.db).unwrap().helpers(job).unwrap();
    (rows.into_iter().map(|h| h.helper))
        .map(|h| (h.nth, h.started_at, h.end.and_then(|e| e.ms)))
        .collect()
}

/// 小幫手下一輪就進資料檔、不加版本號；控制程式重開後接得上後來的結束、不變兩筆；執行資料夾刪掉照樣讀得到。
#[test]
fn helpers_reach_the_database_and_outlive_the_folder() {
    let mut r = rig("helpers");
    let job = r.open(AI1);
    r.tick();
    let (version, _) = r.version(job);
    let t = r.t;
    helper_line(&r, job, 1, None);
    helper_line(&r, job, 2, None);
    r.tick();
    assert_eq!(helpers(&r, job), [(1, Some(t), None), (2, Some(t), None)]);
    r.restart();
    helper_line(&r, job, 1, Some(EndFrom::Line));
    r.tick();
    let want = [(1, Some(t), Some(4_200)), (2, Some(t), None)];
    assert_eq!(helpers(&r, job), want);
    assert_eq!(r.version(job).0, version, "小幫手不加版本號");
    let rows = Reader::open(&r.db).unwrap().helpers(job).unwrap();
    assert_eq!(rows[0].helper.end.as_ref().unwrap().reported, Some(false));
    std::fs::remove_dir_all(r.dir(job, 1)).unwrap();
    let again = Reader::open(&r.db).unwrap().helpers(job).unwrap();
    assert_eq!(again, rows);
}

/// 收結果那輪只有小幫手是新的：跟結果同一筆寫，不會因為沒有別的要記就漏掉。
#[test]
fn a_helper_ending_with_the_result_is_kept() {
    let mut r = rig("helpers-result");
    let job = r.open(AI1);
    r.tick();
    helper_line(&r, job, 1, None);
    helper_line(&r, job, 1, Some(EndFrom::Line));
    let t = r.t;
    r.finish(job, 1, passed());
    r.die(job, 1);
    r.tick();
    assert_eq!(r.status(job), Status::Done);
    assert_eq!(helpers(&r, job), [(1, Some(t), Some(4_200))]);
}

/// AI 改得到這個檔：編號亂寫的、超大的數字、十萬行壞的，只少那幾行、合成一句錯，好的照進，結果照收。
#[test]
fn a_tampered_helper_log_does_not_stop_the_result() {
    let mut r = rig("helpers-bad");
    let job = r.open(AI1);
    r.tick();
    helper_line(&r, job, 1, None);
    for nth in [0, 7, usize::MAX] {
        helper_line(&r, job, nth, None);
    }
    let huge = format!(
        r#"{{"at":{at},"id":"x","nth":2,"kind":"k","what":"{long}","end":{{"from":"line","status":"{long}","tools":{max},"ms":{max}}}}}"#,
        at = r.t,
        long = "長".repeat(5_000),
        max = u64::MAX,
    );
    helper_bytes(&r, job, huge + "\n" + &"{\n".repeat(100_000));
    helper_line(&r, job, 6, None);
    r.finish(job, 1, passed());
    r.die(job, 1);
    r.tick();
    assert_eq!(r.status(job), Status::Done, "{:?}", r.w());
    let rows = Reader::open(&r.db).unwrap().helpers(job).unwrap();
    let nth: Vec<i64> = rows.iter().map(|h| h.helper.nth).collect();
    assert_eq!(nth, [1, 2, 6]);
    let h = &rows[1].helper;
    let end = h.end.as_ref().unwrap();
    assert_eq!((end.tools, end.ms), (None, None), "放不進資料檔的數當沒寫");
    assert_eq!(h.what.chars().count(), 300);
    assert_eq!(end.status.as_ref().unwrap().chars().count(), 60);
    let said: Vec<String> = (r.w().errors.into_iter())
        .filter(|e| e.contains(HELPERS_FILE))
        .collect();
    assert_eq!(said.len(), 1, "十萬行壞的只說一句：{}", said.len());
    assert!(
        said[0].contains("第 2 行讀不懂") && said[0].ends_with("，另外還有 100002 行"),
        "{}",
        said[0]
    );
}

/// 寫不進資料檔的那輪不算看過：下一輪再讀、補得上；寫進去之後就不再重讀（壞的那一行不會每秒說一次）。兩個檔各一次。
#[test]
fn a_failed_write_is_read_again_and_a_good_one_is_not() {
    for (table, file) in [("helpers", HELPERS_FILE), ("denials", ASKS_FILE)] {
        let mut r = rig(&format!("write-fails-{table}"));
        let job = r.open(AI1);
        r.tick();
        let sql = Connection::open(&r.db).unwrap();
        sql.execute_batch(&format!(
            "CREATE TRIGGER no BEFORE INSERT ON {table} BEGIN SELECT RAISE(ABORT, 'x'); END"
        ))
        .unwrap();
        if table == "helpers" {
            helper_line(&r, job, 1, None);
        } else {
            ask_line(&r, job, 1, "a", "deny");
        }
        let path = r.dir(job, 1).join(file);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.extend(b"{\n");
        std::fs::write(&path, bytes).unwrap();
        r.tick();
        assert!(r.has_error("對話記不上"), "{table}：{:?}", r.w());
        let rows = |r: &Rig| helpers(r, job).len() + denied(r, job).len();
        assert_eq!(rows(&r), 0, "{table}");
        sql.execute_batch("DROP TRIGGER no").unwrap();
        r.tick();
        assert_eq!(rows(&r), 1, "{table}：下一輪沒補上");
        r.tick();
        assert!(!r.has_error(file), "{table}：寫進去了還在重讀");
    }
}

/// 讀完沒有東西要記的（檔只剩壞行、或被刪掉）只在變的那輪說一次，不會每秒重讀、每輪都算有錯。
#[test]
fn a_helper_log_with_nothing_to_keep_is_read_once() {
    let mut r = rig("helpers-empty");
    let job = r.open(AI1);
    r.tick();
    helper_bytes(&r, job, "{\n".to_string());
    r.tick();
    assert!(r.has_error("helpers.jsonl 第 1 行讀不懂"), "{:?}", r.w());
    r.tick();
    assert!(!r.has_error(HELPERS_FILE), "檔沒變卻又讀了一次");
    std::fs::remove_file(r.dir(job, 1).join(HELPERS_FILE)).unwrap();
    r.tick();
    assert!(r.has_error("helpers.jsonl 變短了"), "{:?}", r.w());
    r.tick();
    assert!(!r.has_error(HELPERS_FILE), "{:?}", r.w());
}

/// 叫 Claude Code 那一種、本機保護清單放在暫存資料夾的 `config/guard.toml`（一開始不在）。
fn rig_guard(name: &str) -> (Rig, PathBuf) {
    let mut file = PathBuf::new();
    let r = rig_config(name, None, |c| {
        c.ai_kind = AiKind::ClaudeCode;
        file = c.run_root.with_file_name("config").join("guard.toml");
        c.guard_file = Some(file.clone());
    });
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    (r, file)
}

fn guard_toml(path: &str) -> String {
    format!("format = 1\n[[place]]\npath = {path:?}\nread = true\nwrite = true\nwhy = \"本機的\"\n")
}

/// 本機保護清單讀不懂：一支 AI 都不起、原因寫得出哪個檔；修好後下一輪自己起，不用按。
#[test]
fn an_unreadable_guard_file_holds_the_ai_until_fixed() {
    let (mut r, file) = rig_guard("guard-bad");
    std::fs::write(&file, "format = 1\ndeny_list = []\n").unwrap();
    let job = r.open(AI1);
    r.ticks(2);
    assert!(r.starts().is_empty(), "讀不懂還起了工人：{:?}", r.starts());
    let gate = r.engine.hand().config().gate.clone();
    let b = gate.blocked(job).expect("要寫得出為什麼沒起");
    assert_eq!(b.why.code(), "bad_guard");
    assert!(
        b.raw.contains(&file.display().to_string()) && b.raw.contains("deny_list"),
        "{}",
        b.raw
    );
    assert!(gate.places_health().is_none(), "檔在，不是沒有");
    std::fs::write(&file, guard_toml("/srv/keys")).unwrap();
    r.ticks(2);
    assert_eq!(r.starts().len(), 1);
    assert!(gate.blocked(job).is_none());
    // 派工單帶到了：程式裡那幾處、設定檔自己所在的資料夾只擋寫、設定檔寫的，最後是 AI 資料夾裡那幾樣。
    let places = r.order(job, 1).ai.guard.unwrap().places;
    let own = foreman::guard::places::defaults();
    assert_eq!(places[..own.len()], own[..]);
    let rest: Vec<(&Path, bool, bool)> = places[own.len()..]
        .iter()
        .map(|p| (p.path.as_path(), p.read, p.write))
        .collect();
    let want = [
        (file.parent().unwrap(), false, true),
        (Path::new("/srv/keys"), true, true),
    ];
    let (listed, in_work) = rest.split_at(want.len());
    assert_eq!(listed, want);
    let work = work_root(&r.runs).join(format!("j{job}"));
    assert!(!in_work.is_empty() && in_work.iter().all(|(p, ..)| p.starts_with(&work)));
}

/// 打開「比盯著的檔」的那一份設定：執行檔、步驟表照正式的填在 `own_places`。
fn rig_watch(name: &str) -> Rig {
    rig_config(name, None, |c| {
        c.ai_kind = AiKind::ClaudeCode;
        c.watch_files = true;
        c.called_path = "/h/tools:/usr/bin".to_string();
        let own = |path: &str, steady| Place::write_only(path, "x", PlaceKind::Control, steady);
        c.own_places = vec![
            own("/h/app/foreman", true),
            own("/h/tables", true),
            own("/h/foreman.db", false),
        ];
        c.guard_file = Some(c.run_root.with_file_name("config").join("guard.toml"));
    })
}

/// 派工單帶要比的檔：沒人動就不會變的那幾處、設定檔所在的資料夾、兩份程式碼的 git 設定；資料檔與登入資料不在。
/// 沒打開的（假 AI、升版檢查）不帶。設定檔所在的資料夾標錯類別或標成會變，這支會紅。
#[test]
fn orders_carry_the_files_to_watch() {
    let mut r = rig_watch("prints-order");
    let job = r.open(AI1);
    r.tick();
    let watch = r.order(job, 1).watch.expect("要帶");
    let has = |p: &Path| watch.spots.iter().any(|s| s.path == p);
    let control = Places::beside_work(&work_root(&r.runs)).control(job);
    for p in [
        PathBuf::from("/h/app/foreman"),
        PathBuf::from("/h/tables"),
        r.runs.with_file_name("config"),
        r.work(job).join(".claude"),
        r.work(job).join(".git/config"),
        control.join(".git/config"),
        control.join(".git/hooks"),
    ] {
        assert!(has(&p), "少了 {}", p.display());
    }
    assert!(!has(Path::new("/h/foreman.db")));
    let ssh = foreman::guard::home_dir().join(".ssh");
    assert!(!has(&ssh) && watch.skip.iter().any(|s| s.path == ssh));
    assert_eq!(watch.path_env, "/h/tools:/usr/bin");
    let folder = &r.order(job, 1).ai.guard.unwrap().places;
    let folder = folder
        .iter()
        .find(|p| p.path == r.runs.with_file_name("config"))
        .unwrap();
    assert_eq!((folder.kind, folder.steady), (PlaceKind::Control, true));

    let bg = r.open_new(with_files(WAIT1, "背景"));
    r.tick();
    assert!(program_order(&r, bg, 1).watch.is_none(), "只有跑檢查那格帶");
    let mut off = rig("prints-off");
    let job = off.open(AI1);
    off.tick();
    assert!(off.order(job, 1).watch.is_none());
}

/// 這一格開頭還原過控制程式那份、另存了提交：結果收下的那一筆開頁頂提醒，工作接著往下走也還在；寫過的檔刪掉，不開第二次。
#[test]
fn a_commit_set_aside_lights_the_top_line_and_the_job_goes_on() {
    let mut r = rig("put-back");
    let job = r.open(AI2);
    r.tick();
    let control = Places::beside_work(&work_root(&r.runs)).control(job);
    std::fs::create_dir_all(control.parent().unwrap()).unwrap();
    std::fs::write(rerun_mark::told_of(&control), "另存成分支 kept-1234567").unwrap();
    // 第一次寫不進資料檔：那個檔要留著，下一輪收下時才開得出提醒。
    let db = rusqlite::Connection::open(&r.db).unwrap();
    db.execute_batch(
        "CREATE TRIGGER test_fail BEFORE INSERT ON alerts \
         BEGIN SELECT RAISE(ABORT, '測試故意讓寫入失敗'); END;",
    )
    .unwrap();
    r.finish(job, 1, Outcome::Passed { children: None });
    r.die(job, 1);
    r.tick();
    assert!(rerun_mark::told_of(&control).exists(), "還沒收下就刪了");
    db.execute_batch("DROP TRIGGER test_fail;").unwrap();
    r.ticks(3);
    // 下一格又另存了：另開一則，不蓋掉還沒看的那則。
    assert!(!rerun_mark::told_of(&control).exists());
    std::fs::write(rerun_mark::told_of(&control), "另存成分支 kept-7654321").unwrap();
    r.finish(job, 2, Outcome::Passed { children: None });
    r.die(job, 2);
    r.ticks(3);
    let mut open: Vec<String> = db
        .prepare("SELECT raw FROM alerts WHERE kind = 'put_back' AND cleared_at IS NULL")
        .unwrap()
        .query_map([], |x| x.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    open.sort();
    assert_eq!(open.len(), 2, "{open:?}");
    for (raw, kept) in open.iter().zip(["kept-1234567", "kept-7654321"]) {
        assert!(raw.starts_with(&format!("工作 #{job}「")) && raw.contains(kept));
    }
    assert!(!rerun_mark::told_of(&control).exists());
}

/// 頁頂開著的「盯著的檔變了」。
fn guard_alerts(r: &Rig) -> Vec<String> {
    let db = rusqlite::Connection::open(&r.db).unwrap();
    let mut q = db
        .prepare("SELECT subject || ' ' || raw FROM alerts WHERE kind = 'guard_changed' AND cleared_at IS NULL")
        .unwrap();
    let rows = q.query_map([], |x| x.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

/// 工人交「有變」：停下與頁頂那行同一筆寫；還停著時改標題不收（改完成條件在 tests/job_criteria.rs），再試、放棄才收；結果被拒不開。
#[test]
fn a_changed_file_lights_the_top_line_until_you_act() {
    let mut r = rig_watch("prints-alert");
    let changed = |r: &Rig, job: JobId, run: u64| {
        let reason = "不該動的檔變了".to_string();
        r.finish(job, run, Outcome::Broken { reason });
        let dir = r.dir(job, run);
        let mut f = foreman::worker::message::read_finish(&dir)
            .unwrap()
            .unwrap();
        (f.changed, f.compared) = (Some("被改了：/h/x".to_string()), true);
        write_finish(&dir, &f).unwrap();
        r.die(job, run);
    };
    let job = r.open(AI1);
    r.tick();
    changed(&r, job, 1);
    r.tick();
    assert!(r.why(job).contains("不該動的檔變了"), "{}", r.why(job));
    let lit = [format!("{job} 被改了：/h/x")];
    assert_eq!(guard_alerts(&r), lit);
    let you = |r: &Rig| Actor::Web {
        seen: r.version(job).0,
    };
    r.h.edit_job(foreman::store::EditAct::new(
        job,
        foreman::store::Edit::Title(foreman::store::Words::new("換個標題").unwrap()),
        you(&r),
    ))
    .unwrap();
    assert_eq!(guard_alerts(&r), lit, "改標題不收");
    let run = r.status(job).run().unwrap();
    r.h.apply(foreman::store::Act::new(job, Event::Retry { run }, you(&r)))
        .unwrap();
    assert!(guard_alerts(&r).is_empty(), "再試要收");

    r.tick();
    let run = r.last_run(job);
    changed(&r, job, run);
    r.tick();
    assert_eq!(guard_alerts(&r).len(), 1);
    drop_job(&r.h, job, "不做了", you(&r)).unwrap();
    assert!(guard_alerts(&r).is_empty(), "放棄要收");

    // 結果送到時工作已經放棄：被拒，不開。
    let late = r.open(AI1);
    r.tick();
    let seen = r.version(late).0;
    drop_job(&r.h, late, "不做了", Actor::Web { seen }).unwrap();
    changed(&r, late, 1);
    r.tick();
    assert!(guard_alerts(&r).is_empty(), "被拒的不開");
}

/// 開場那行寫程式裡幾處、本機清單幾處（整行比）。
#[test]
fn the_opening_line_counts_places() {
    let (r, file) = rig_guard("guard-line");
    std::fs::write(&file, guard_toml("/srv/keys")).unwrap();
    let own = foreman::guard::places::defaults().len();
    assert_eq!(
        r.engine.hand().places_line().unwrap(),
        format!(
            "保護位置：程式裡 {own} 處，本機清單 1 處（{}）",
            file.display()
        )
    );
}

/// 設定檔寫一處蓋住放 AI 資料夾的地方：AI 會什麼都碰不到，當成寫錯、不起。程式裡算的位置不查這條：
/// 設定檔所在的資料夾剛好包住 AI 資料夾時照樣起得來。
#[test]
fn a_place_covering_the_ai_folders_is_refused_only_from_the_file() {
    let (mut r, file) = rig_guard("guard-cover");
    let above = work_root(&r.runs).parent().unwrap().to_path_buf();
    std::fs::write(&file, guard_toml(above.to_str().unwrap())).unwrap();
    let job = r.open(AI1);
    r.tick();
    assert!(r.starts().is_empty());
    let b = r.engine.hand().config().gate.blocked(job).unwrap();
    assert!(b.raw.contains("蓋住放 AI 資料夾的地方"), "{}", b.raw);

    let mut r = rig_config("guard-above", None, |c| {
        c.ai_kind = AiKind::ClaudeCode;
        c.guard_file = Some(c.run_root.with_file_name("guard.toml"));
    });
    r.open(AI1);
    r.tick();
    assert_eq!(r.starts().len(), 1);
}

/// 沒有本機保護清單：照起 AI，頁頂亮提醒、一直沒有時開始時間不動；放好後下一輪提醒消失。
#[test]
fn a_missing_guard_file_only_lights_a_reminder() {
    let (mut r, file) = rig_guard("guard-missing");
    r.open(AI1);
    r.tick();
    assert_eq!(r.starts().len(), 1, "檔不在照起");
    let gate = r.engine.hand().config().gate.clone();
    let first = gate.places_health().expect("要亮提醒");
    assert!(first.0.contains(&file.display().to_string()), "{}", first.0);
    r.tick();
    assert_eq!(gate.places_health(), Some(first));
    std::fs::write(&file, guard_toml("/srv/keys")).unwrap();
    r.tick();
    assert!(gate.places_health().is_none(), "放好了提醒要收掉");
}

/// 放誘餌登入的資料夾讀寫都擋，不靠本機保護清單：清單檔不在、沒給清單位置（升版檢查）兩種都要在派工單裡。
#[test]
fn the_decoy_is_protected_even_without_a_guard_file() {
    let decoy = "/d/foreman.db-claude/decoy-gh";
    for with_file in [true, false] {
        let mut r = rig_config(&format!("guard-decoy-{with_file}"), None, |c| {
            c.ai_kind = AiKind::ClaudeCode;
            c.guard_file = with_file.then(|| c.run_root.with_file_name("guard.toml"));
            c.ai_env
                .insert("GH_CONFIG_DIR".to_string(), decoy.to_string());
        });
        let job = r.open(AI1);
        r.tick();
        let order = read_order(&r.dir(job, 1)).unwrap().unwrap();
        let places = order.ai.guard.unwrap().places;
        assert!(
            places
                .iter()
                .any(|p| p.path == Path::new(decoy) && p.read && p.write),
            "有給清單位置：{with_file}：{places:?}"
        );
    }
}

/// AI 把 `asks.jsonl` 換成管道檔（沒人寫就一直等）：巡查不能停在那裡，結果照收；檔變短了要寫得出來。
#[test]
fn a_pipe_in_place_of_the_ask_log_does_not_hang_the_round() {
    let mut r = rig("denied-pipe");
    let job = r.open(AI1);
    r.tick();
    ask_line(&r, job, 1, "a", "deny");
    r.tick();
    let file = r.dir(job, 1).join(ASKS_FILE);
    std::fs::remove_file(&file).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&file).status();
    assert!(made.unwrap().success());
    // 卡住的話由這支放行，測試才會紅、不會一直等。
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let pipe = file;
    let rescue = std::thread::spawn(move || {
        let late = std::time::Duration::from_secs(10);
        let stuck = rx.recv_timeout(late) == Err(std::sync::mpsc::RecvTimeoutError::Timeout);
        if stuck {
            let _ = std::fs::OpenOptions::new().write(true).open(&pipe);
        }
        stuck
    });
    r.tick();
    assert!(
        r.has_error("asks.jsonl") && r.has_error("不是一般的檔"),
        "{:?}",
        r.w()
    );
    r.finish(job, 1, passed());
    r.die(job, 1);
    r.tick();
    let _ = tx.send(());
    assert!(!rescue.join().unwrap(), "巡查卡在讀管道檔");
    assert_eq!(r.status(job), Status::Done);
    assert_eq!(denied(&r, job).len(), 1, "先前記下的還在");
}

/// 巡查讀的每一種執行資料夾裡的檔，被換成管道、無底的檔、資料夾、連結或撐到幾 GB：那一輪都不能卡住。
/// 換掉結果的那件停下等人；換掉回報這類的不影響收結果。同時在跑的另一件照樣收得到結果。
#[test]
fn swapped_run_files_never_hang_the_round() {
    for (n, name) in [
        RESULT_FILE,
        "program-result.json",
        BEAT_FILE,
        "heard.json",
        "ai-said.jsonl",
        ASKS_FILE,
        HELPERS_FILE,
    ]
    .into_iter()
    .enumerate()
    {
        for kind in ["pipe", "endless", "huge", "folder", "socket"] {
            let mut r = rig(&format!("swap-{n}-{kind}"));
            let (job, other) = (r.open(AI1), r.open(AI1));
            r.tick();
            let file = r.dir(job, 1).join(name);
            let mut _keep = None;
            match kind {
                "pipe" => assert!(
                    std::process::Command::new("mkfifo")
                        .arg(&file)
                        .status()
                        .unwrap()
                        .success()
                ),
                "endless" => std::os::unix::fs::symlink("/dev/zero", &file).unwrap(),
                "huge" => std::fs::File::create(&file)
                    .unwrap()
                    .set_len(3 << 30)
                    .unwrap(),
                "folder" => std::fs::create_dir(&file).unwrap(),
                _ => {
                    // 連接口的路徑有長度上限，先在資料夾裡用短名字建再搬過去。
                    let at = file.with_file_name("s");
                    _keep = Some(std::os::unix::net::UnixListener::bind(&at).unwrap());
                    std::fs::rename(&at, &file).unwrap();
                }
            }
            r.finish(other, 1, passed());
            r.die(other, 1);
            let at = std::time::Instant::now();
            let stuck = with_rescue(&file, || {
                r.tick();
            });
            assert!(!stuck, "{name} 換成 {kind}：巡查卡住");
            println!(
                "{name} {kind} {:?} {:?} {:?}",
                at.elapsed(),
                r.status(job),
                r.w().errors
            );
            assert_eq!(r.status(other), Status::Done, "{name} {kind}");
            // 回報這裡不查：太大、內容讀不懂的照舊當這一輪沒回報、不印，不是一般的檔會印一行。其他三種都要說出是哪個檔。
            if n > 2 {
                assert!(
                    r.has_error(if n == 3 { "讀到紀錄" } else { name }),
                    "{name} {kind}：{:?}",
                    r.w()
                );
            }
            if n < 2 {
                assert!(
                    r.why(job).contains("結果讀不懂"),
                    "{name} {kind}：{}",
                    r.why(job)
                );
                assert_eq!(
                    r.why(job).contains("超過"),
                    kind == "huge",
                    "{}",
                    r.why(job)
                );
            } else {
                r.finish(job, 1, passed());
                r.die(job, 1);
                r.tick();
                assert_eq!(r.status(job), Status::Done, "{name} {kind}");
            }
        }
    }
}

/// 跑 `f`；5 秒還沒回來就從另一頭打開那個管道放行，回「卡住過」。
fn with_rescue(pipe: &Path, f: impl FnOnce()) -> bool {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let pipe = pipe.to_path_buf();
    let t = std::thread::spawn(move || {
        let stuck = rx.recv_timeout(std::time::Duration::from_secs(5)).is_err();
        if stuck {
            let _ = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&pipe);
        }
        stuck
    });
    f();
    let _ = tx.send(());
    t.join().unwrap()
}

/// 控制程式在 AI 跑著時寫插話：暫存檔的位置先被放了管道或連結，照樣寫得進去、也不寫到別的檔。
#[test]
fn a_trap_at_the_temp_file_does_not_stop_a_say() {
    use foreman::worker::message::{ChatLine, write_say};
    let dir = temp_dir("say-trap");
    std::fs::create_dir_all(dir.join(SAY_DIR)).unwrap();
    std::fs::write(dir.join("mine.txt"), "keep").unwrap();
    for (id, link) in [(1, false), (2, true)] {
        let tmp = dir.join(SAY_DIR).join(format!(".{id}.json.tmp"));
        if link {
            std::os::unix::fs::symlink(dir.join("mine.txt"), &tmp).unwrap();
        } else {
            assert!(
                std::process::Command::new("mkfifo")
                    .arg(&tmp)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let line: ChatLine = serde_json::from_value(
            serde_json::json!({"id": id, "body": "x", "text": "x", "at": 1}),
        )
        .unwrap();
        let mut ok = false;
        let stuck = with_rescue(&tmp, || ok = write_say(&dir, &line).unwrap());
        assert!(ok && !stuck);
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("mine.txt")).unwrap(),
        "keep"
    );
}

/// repo 的說明檔被換成管道、撐到幾 GB：派下一格時那件停下寫原因，不卡住、不把它整份讀進來。連到別的檔的照讀。
#[test]
fn a_swapped_repo_notes_file_stops_only_that_job() {
    for kind in ["pipe", "huge", "link"] {
        let mut r = rig(&format!("notes-{kind}"));
        let job = r.open(AI2);
        r.tick();
        let file = r.work(job).join("CLAUDE.md");
        match kind {
            "pipe" => {
                let made = std::process::Command::new("mkfifo").arg(&file).status();
                assert!(made.unwrap().success());
            }
            "huge" => (std::fs::File::create(&file).unwrap())
                .set_len(3 << 30)
                .unwrap(),
            _ => {
                std::fs::write(r.work(job).join("AGENTS.md"), "照這份").unwrap();
                std::os::unix::fs::symlink("AGENTS.md", &file).unwrap();
            }
        }
        r.finish(job, 1, passed());
        r.die(job, 1);
        let stuck = with_rescue(&file, || r.ticks(2));
        assert!(!stuck, "{kind}：派工卡住");
        if kind == "link" {
            assert_eq!(
                r.order(job, 2).brief.unwrap().repo_notes.as_deref(),
                Some("照這份")
            );
        } else {
            assert!(r.why(job).contains("說明檔"), "{kind}：{:?}", r.status(job));
        }
    }
}

/// 派下一格之前，控制程式那份 git 設定已經被換成管道：巡查自己叫的 git 到時限就停，那件停下說原因，另一件照樣做完。
#[test]
fn a_pipe_in_the_control_git_config_stops_only_that_job() {
    let mut r = rig("git-pipe");
    let (job, other) = (r.open(AI2), r.open(AI1));
    r.tick();
    let control = Places::beside_work(&work_root(&r.runs)).control(job);
    std::fs::create_dir_all(&control).unwrap();
    foreman::workspace::git::Git::local(&control)
        .args(["init", "-q"])
        .run()
        .unwrap();
    let config = control.join(".git/config");
    std::fs::remove_file(&config).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&config).status();
    assert!(made.unwrap().success());
    r.finish(job, 1, passed());
    r.die(job, 1);
    r.finish(other, 1, passed());
    r.die(other, 1);
    // 時限是 10 秒，20 秒還沒回來才算卡住，由這支放行。
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let pipe = config;
    let t = std::thread::spawn(move || {
        let mut stuck = false;
        while rx
            .recv_timeout(std::time::Duration::from_secs(if stuck { 1 } else { 20 }))
            .is_err()
        {
            stuck = true;
            let _ = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&pipe);
        }
        stuck
    });
    r.ticks(2);
    let _ = tx.send(());
    assert!(!t.join().unwrap(), "巡查卡在 git");
    assert!(r.why(job).contains(".git"), "{:?}", r.status(job));
    assert_eq!(r.status(other), Status::Done);
}

/// 起的時候回錯、其實起來了：下一輪認得它、接著用，不起第二個。
#[test]
fn row_85_start_error_that_did_start_is_picked_up_next_round() {
    let mut r = rig("r85");
    let job = r.open(AI1);
    r.sys.w().start_lies = 1;
    let report = r.tick();
    assert!(
        r.has_error("這一步還沒開始做，下一輪再試"),
        "{:?}",
        r.w().errors
    );
    assert!(
        report.claim_errors.iter().any(|e| e.contains("還沒開始做")),
        "起不成的要算在處理待辦那段：{report:?}"
    );
    r.ticks(3);
    assert_eq!(r.starts(), vec![r.unit(job, 1)]);
    assert_eq!(
        r.run_row(job, 1).worker.as_deref(),
        Some(r.unit(job, 1).as_str())
    );
    assert_eq!(r.count(job, "worker_lost"), 0);
}

/// 起的時候回錯，接著你暫停再繼續：工作換成執行 2，執行 1 起了沒還不知道。
fn unsure_then_resumed(name: &str) -> (Rig, JobId) {
    let mut r = rig(name);
    let job = r.open(AI1);
    r.sys.w().start_fails = 1;
    r.tick();
    assert!(r.has_error("還沒開始做"), "{:?}", r.w().errors);
    move_to(
        &r.h,
        job,
        foreman::store::Move::To(foreman::store::Shelf::Paused),
        P,
    )
    .unwrap();
    bring_in_and_start(&r.h, job);
    assert_eq!(r.status(job), Status::Running { step: 0, run: 2 });
    (r, job)
}

/// 舊的晚一步才出現：不起第二個，先請它停，不在了才起新的。
#[test]
fn row_81_late_worker_is_stopped_before_the_next_run_starts() {
    let (mut r, job) = unsure_then_resumed("r81");
    r.ticks(20);
    assert!(r.starts().is_empty(), "舊的可能晚一點才出現就起了第二個");
    // 暫停時已經請過一次（那時還沒出現），從現在起多的那一次才算。
    let asked = r.stops_of(job, 1);
    r.alive(job, 1);
    r.ticks(3);
    assert!(r.starts().is_empty());
    assert_eq!(r.stops_of(job, 1), asked + 1, "出現了就請它停");
    r.die(job, 1);
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job, 2)]);
}

/// 一直沒出現：從問得到名單、看不到它那一刻起滿 60 秒才起新的。
#[test]
fn row_82_a_worker_that_never_shows_up_holds_the_next_run_for_a_minute() {
    let (mut r, job) = unsure_then_resumed("r82");
    // 名單問不到的那幾輪不算：還不能確定看不到它。
    r.sys.w().list_fails = true;
    r.ticks(5);
    r.sys.w().list_fails = false;
    r.ticks(60);
    assert!(r.starts().is_empty(), "還沒滿 60 秒就起了");
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job, 2)]);
}

/// 中間隔了 16 分鐘才輪到下一輪（整台電腦停住）：恢復後的第一輪還不知道，不起。
#[test]
fn row_83_a_long_gap_does_not_count_as_waiting() {
    let (mut r, job) = unsure_then_resumed("r83");
    r.tick_after(16 * 60 * SEC);
    assert!(r.starts().is_empty(), "停住的那 16 分鐘不能算進 60 秒");
    let asked = r.stops_of(job, 1);
    r.alive(job, 1);
    r.tick();
    assert!(r.starts().is_empty());
    assert_eq!(r.stops_of(job, 1), asked + 1, "出現了就請它停");
}

/// 請停的時候它還沒出現、之後名單問不到幾輪、它在這段時間冒出來：看到了要再請一次，不等到強制砍。
#[test]
fn row_91_a_stop_accepted_before_it_showed_up_does_not_count() {
    let (mut r, job) = unsure_then_resumed("r91");
    r.sys.w().list_fails = true;
    r.ticks(3);
    let asked = r.stops_of(job, 1);
    assert_eq!(asked, 1, "暫停時請過一次");
    r.alive(job, 1);
    r.sys.w().list_fails = false;
    r.ticks(5);
    assert_eq!(r.stops_of(job, 1), asked + 1, "出現了就請它停");
    assert_eq!(r.kills_of(job, 1), 0);
}

/// 名單問到過一次之後又問不到、或整台停住：那段時間最多算 10 秒。
#[test]
fn row_92_time_without_a_list_does_not_count_towards_the_minute() {
    let (mut r, job) = unsure_then_resumed("r92");
    r.tick();
    r.sys.w().list_fails = true;
    r.ticks(60);
    r.sys.w().list_fails = false;
    r.tick();
    r.tick_after(16 * 60 * SEC);
    // 那兩段各只算 10 秒。
    r.ticks(39);
    assert!(r.starts().is_empty(), "問不到、停住的時間也算進去了");
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job, 2)]);
}

/// 同名、但派工單不是這次的（重建過資料檔）：請停一直失敗時照樣砍，不會一直等。
#[test]
fn row_97_a_same_name_worker_from_before_is_killed_when_stop_keeps_failing() {
    let mut r = rig("r97");
    let job = r.open(AI1);
    r.sys.w().start_fails = 1;
    r.tick();
    let dir = r.dir(job, 1);
    let mut order = read_order(&dir).unwrap().unwrap();
    order.opened_at = order.opened_at.map(|t| t - 99);
    write_order(&dir, &order).unwrap();
    r.alive(job, 1);
    r.sys.w().stop_fails = u32::MAX;
    r.ticks(33);
    assert_eq!(r.kills_of(job, 1), 1);
    assert_eq!(r.status(job), Status::Running { step: 0, run: 1 });
}

/// 工人沒回報、請停一直失敗：滿 30 秒砍一次，但系統沒收下過請停，還不判收不掉；砍完再滿 30 秒還在才判。
#[test]
fn row_93_a_silent_worker_is_not_given_up_before_the_system_took_a_request() {
    let mut r = rig("r93");
    let job = r.open(AI1);
    r.tick();
    r.sys.w().stop_fails = u32::MAX;
    r.ticks(61 + 30);
    assert_eq!(r.kills_of(job, 1), 1);
    assert_eq!(r.status(job), Status::Running { step: 0, run: 1 });
    r.ticks(30);
    assert!(r.why(job).contains("工人收不掉"), "{}", r.why(job));
}

/// 逾期的工人，請停與砍都失敗 1 分鐘後恢復：從系統收下請停那一輪起再給 30 秒，不是一收下就砍。
#[test]
fn row_96_a_silent_worker_gets_its_time_after_the_system_comes_back() {
    let mut r = rig("r96");
    let job = r.open(AI1);
    r.tick();
    r.sys.w().stop_fails = u32::MAX;
    r.sys.w().kill_fails = true;
    r.ticks(121);
    r.sys.w().stop_fails = 0;
    until_stop_taken(&mut r, job);
    r.sys.w().kill_fails = false;
    r.ticks(29);
    assert_eq!(r.kills_of(job, 1), 0, "剛收下請停就砍");
    assert_eq!(r.status(job), Status::Running { step: 0, run: 1 });
    r.tick();
    assert!(r.why(job).contains("工人收不掉"), "{}", r.why(job));
}

/// 名單一輪問得到、一輪問不到：照樣累計得滿，不會永遠不起。
#[test]
fn row_95_a_list_that_comes_and_goes_does_not_hold_the_next_run_forever() {
    let (mut r, job) = unsure_then_resumed("r95");
    for n in 0..70 {
        r.sys.w().list_fails = n % 2 == 0;
        r.tick();
    }
    assert_eq!(r.starts(), vec![r.unit(job, 2)]);
}

/// 請停的指令每次都等滿時限、強制砍叫得動：四種都要砍得到。用真的 `Systemd` 配會卡住的假指令：
/// 馬上回錯的演不出「請停把這一輪的時間用完」。
#[test]
fn row_94_a_stop_that_always_hangs_does_not_keep_the_kill_from_running() {
    for case in ["orphan", "silent", "paused", "resumed"] {
        let mut r = rig(&format!("r94-{case}"));
        let dir = r.db.parent().unwrap().to_path_buf();
        let job = r.open(AI1);
        r.tick();
        let unit = match case {
            "orphan" => r.unit(99, 1),
            _ => r.unit(job, 1),
        };
        exec_file::write(
            &dir.join("systemctl"),
            &format!(
                "#!/bin/sh\ncd '{}' || exit 9\ncase \"$2\" in\nstop) exec sleep 60;;\nkill) : > killed;;\n\
                 list-units) [ -e killed ] || echo '{unit} loaded active running x';;\n\
                 show) printf 'Id={unit}\\nMainPID=7\\nExecMainStartTimestampMonotonic=9\\n\\n';;\nesac\n",
                dir.display()
            ),
        );
        if case == "paused" || case == "resumed" {
            let to = foreman::store::Move::To(foreman::store::Shelf::Paused);
            move_to(&r.h, job, to, P).unwrap();
        }
        if case == "resumed" {
            bring_in_and_start(&r.h, job);
        }
        let systemd = Systemd::with_programs(dir.join("systemctl"), "/bin/true")
            .with_limit(std::time::Duration::from_millis(400));
        let mut w = Watcher::new(
            r.h.clone(),
            Reader::open(&r.db).unwrap(),
            systemd,
            config(&r.runs),
        )
        .unwrap();
        for _ in 0..16 {
            r.t += 10 * SEC;
            r.clock.set(r.t);
            // 巡查每輪先再試一次還沒做成的那筆，再巡工人。
            match case {
                "paused" => drop(w.stop_worker(r.t, job, 1)),
                "resumed" => drop(w.start_worker(r.t, job, 0, 2, 1)),
                _ => {}
            }
            w.tick(r.t);
            if dir.join("killed").exists() {
                break;
            }
        }
        assert!(dir.join("killed").exists(), "{case}：一直沒砍到");
    }
}

/// 巡到執行 1 的請停被系統收下為止；砍與請停一輪一種，最多兩輪就輪得到。
fn until_stop_taken(r: &mut Rig, job: JobId) {
    let taken = (0..3).any(|_| {
        r.tick();
        r.stops_of(job, 1) > 0
    });
    assert!(taken, "系統恢復了，請停一直沒送到");
}

/// 請停失敗過一次、之後又正常回報的工人：下次要停它時照樣先請停，不直接砍。
#[test]
fn row_98_an_old_failed_stop_does_not_make_the_next_stop_a_kill() {
    let mut r = rig("r98");
    let job = r.open(AI1);
    r.tick();
    r.sys.w().stop_fails = 1;
    r.ticks(61);
    assert!(r.has_error("請收失敗"), "{:?}", r.w().errors);
    for seq in 1..=60 {
        r.beat(job, 1, seq, None);
        r.tick();
    }
    let to = foreman::store::Move::To(foreman::store::Shelf::Paused);
    move_to(&r.h, job, to, P).unwrap();
    r.tick();
    assert_eq!((r.stops_of(job, 1), r.kills_of(job, 1)), (1, 0));
}

/// 請停失敗過一次、之後一直問不到名單，工人在那段時間恢復回報：下次要停它時照樣先請停，不直接砍。
#[test]
fn row_98b_an_old_failed_stop_is_forgotten_while_the_list_is_unreachable() {
    let mut r = rig("r98b");
    let job = r.open(AI1);
    r.tick();
    r.sys.w().stop_fails = 1;
    r.ticks(61);
    assert!(r.has_error("請收失敗"), "{:?}", r.w().errors);
    r.sys.w().list_fails = true;
    for seq in 1..=60 {
        r.beat(job, 1, seq, None);
        r.tick();
    }
    let to = foreman::store::Move::To(foreman::store::Shelf::Paused);
    move_to(&r.h, job, to, P).unwrap();
    r.tick();
    assert_eq!((r.stops_of(job, 1), r.kills_of(job, 1)), (1, 0));
}

/// 要停的工人已經不在、請停又每次卡滿時限，同時有一件一直起不了（它先問到名單）：叫停馬上算完成，沒人管的那個砍得到。
#[test]
fn row_99_stopping_a_worker_that_is_gone_does_not_use_up_every_round() {
    let mut r = rig("r99");
    let dir = r.db.parent().unwrap().to_path_buf();
    let (gone, waiting) = (r.open(AI1), r.open(AI1));
    let orphan = r.unit(99, 1);
    exec_file::write(
        &dir.join("systemctl"),
        &format!(
            "#!/bin/sh\ncd '{}' || exit 9\ncase \"$2\" in\nstop) echo \"$4\" >> stopped; exec sleep 60;;\n\
             kill) : > killed;;\nlist-units) [ -e killed ] || echo '{orphan} loaded active running x';;\nesac\n",
            dir.display()
        ),
    );
    let systemd = Systemd::with_programs(dir.join("systemctl"), "/bin/false")
        .with_limit(std::time::Duration::from_millis(400));
    let reader = Reader::open(&r.db).unwrap();
    let mut w = Watcher::new(r.h.clone(), reader, systemd, config(&r.runs)).unwrap();
    // 每一輪看假指令有沒有被叫去請停，不是每一輪都看叫停回不回 Done：電腦忙時名單問不到，那一輪回 NotYet 是對的，
    // 但那時名單已經用滿這一輪的時限（`Systemd::call` 同一輪共用一份時限），請停也叫不出去，所以已經不在的那個照樣一次都不會被請。
    let asked = |unit: &str| {
        std::fs::read_to_string(dir.join("stopped"))
            .unwrap_or_default()
            .lines()
            .any(|l| l == unit)
    };
    let gone_unit = r.unit(gone, 1);
    for _ in 0..12 {
        r.t += 10 * SEC;
        r.clock.set(r.t);
        assert_eq!(w.start_worker(r.t, waiting, 0, 1, 1), Dispatch::NotYet);
        let answer = w.stop_worker(r.t, gone, 1);
        w.tick(r.t);
        assert!(!asked(&gone_unit), "名單上已經沒有它，還是去請它停");
        if dir.join("killed").exists() {
            // 沒人管的那個先請過才砍：證明上面那條真的記得到請停（參數位置變了它會永遠過）。
            assert!(asked(&orphan), "沒人管的那個沒記到請停");
            // 砍得到表示這一輪問到了名單，叫停用的是同一份，名單上沒有它就該算完成。
            assert_eq!(answer, Dispatch::Done, "名單上已經沒有它，叫停卻沒算完成");
            return;
        }
    }
    panic!("沒人管的一直沒砍到");
}

/// 同一刻起執行 1 回錯、換成執行 2：還沒有一份起之後才問的名單，不知道執行 1 起了沒，不起第二個。
#[test]
fn row_89_no_second_worker_before_a_list_taken_after_the_failed_start() {
    let r = rig("r89");
    let job = r.open(AI1);
    let mut w = r.fresh();
    r.sys.w().start_fails = 1;
    assert_eq!(w.start_worker(r.t, job, 0, 1, 1), Dispatch::NotYet);
    send(&r.h, job, Event::Lost { run: 1 }, P).unwrap();
    assert_eq!(w.start_worker(r.t, job, 0, 2, 1), Dispatch::NotYet);
    assert!(r.starts().is_empty());
}

/// 暫停再繼續，執行 1 的工人還在：工作換成執行 2。暫停那一刻起請停一直失敗。
fn old_worker_unasked(name: &str) -> (Rig, JobId) {
    let mut r = rig(name);
    let job = r.open(AI1);
    r.tick();
    r.sys.w().stop_fails = u32::MAX;
    move_to(
        &r.h,
        job,
        foreman::store::Move::To(foreman::store::Shelf::Paused),
        P,
    )
    .unwrap();
    bring_in_and_start(&r.h, job);
    (r, job)
}

/// 請舊工人停、強制砍都沒回應：不判「收不掉」。恢復後收下了請停，再給它 30 秒，還在才判。
#[test]
fn row_84_no_answer_to_stop_and_kill_does_not_halt_the_job() {
    let running = Status::Running { step: 0, run: 2 };
    let (mut r, job) = old_worker_unasked("r84");
    r.sys.w().kill_fails = true;
    r.ticks(40);
    // 砍與請停一輪一種，同一輪只試一次（另一次是問名單）；請停沒收下那句每輪都在，首頁才算得出一直做不成。
    let mut kill_failed = 0;
    for _ in 0..4 {
        let before = r.sys.w().calls;
        r.tick();
        assert_eq!(r.sys.w().calls - before, 2, "同一輪試了不只一次");
        assert!(r.has_error("請收失敗"), "{:?}", r.w().errors);
        kill_failed += usize::from(r.has_error("砍的時候沒回應"));
    }
    assert_eq!(kill_failed, 2);
    assert_eq!(r.status(job), running, "沒回應不等於收不掉");
    // 巡到請停被收下為止。
    r.sys.w().stop_fails = 0;
    until_stop_taken(&mut r, job);
    r.sys.w().kill_fails = false;
    r.ticks(29);
    assert_eq!((r.stops_of(job, 1), r.kills_of(job, 1)), (1, 0));
    assert_eq!(r.status(job), running, "剛收下請停，還沒給它時間");
    // 請停收下滿 30 秒、砍又沒回應：照樣不判，砍成了才判。
    r.sys.w().kill_fails = true;
    r.ticks(10);
    assert_eq!(r.status(job), running, "沒砍成就判收不掉");
    r.sys.w().kill_fails = false;
    r.tick();
    assert!(r.why(job).contains("舊工人收不掉"), "{}", r.why(job));
    assert_eq!(r.starts().len(), 1);
}

/// 恢復後舊工人照請停結束：接著起新的，工作沒停下過。
#[test]
fn row_90_after_the_system_comes_back_the_old_worker_stops_and_the_next_starts() {
    let (mut r, job) = old_worker_unasked("r90");
    r.sys.w().kill_fails = true;
    r.ticks(40);
    r.sys.w().stop_fails = 0;
    r.sys.w().kill_fails = false;
    r.tick();
    r.die(job, 1);
    r.tick();
    assert_eq!(r.starts(), vec![r.unit(job, 1), r.unit(job, 2)]);
}

/// 請停一直失敗、強制砍叫得動：滿 30 秒照樣砍，但還不判收不掉；砍完再滿 30 秒還在才判。
#[test]
fn row_88_a_worker_whose_stop_always_fails_is_still_killed() {
    let (mut r, job) = old_worker_unasked("r88");
    r.ticks(32);
    assert_eq!(r.kills_of(job, 1), 1);
    assert_eq!(r.status(job), Status::Running { step: 0, run: 2 });
    r.ticks(32);
    assert!(r.why(job).contains("舊工人收不掉"), "{}", r.why(job));
}

/// 系統整個不回應，一件等著停、一件等著起：一輪只輪得到一件，錯輪流出現，照樣要算得出一直做不成。
#[test]
fn row_87_errors_that_take_turns_still_count_as_lasting() {
    let r = rig("r87");
    let dir = r.db.parent().unwrap().to_path_buf();
    let slow = dir.join("slow");
    exec_file::write(&slow, "#!/bin/sh\nexec sleep 60\n");
    let stopping = r.open(AI1);
    move_to(
        &r.h,
        stopping,
        foreman::store::Move::To(foreman::store::Shelf::Paused),
        P,
    )
    .unwrap();
    r.open(AI1);
    // 比一輪處理要做的事的上限長：一輪只輪得到一件。
    let limit = std::time::Duration::from_millis(400);
    let watcher = Watcher::new(
        r.h.clone(),
        Reader::open(&r.db).unwrap(),
        Systemd::with_programs(&slow, &slow).with_limit(limit),
        config(&r.runs),
    )
    .unwrap();
    let mut engine = Engine::new(
        r.h.clone(),
        Reader::open(&r.db).unwrap(),
        watcher,
        AppendLog::new(log_path(&r.db)),
        tables_dir(&r.db),
    );
    let mut troubles = Troubles::default();
    let mut seen = BTreeSet::new();
    let told = (0..12).find_map(|n| {
        let t = at(0) + n * 20 * SEC;
        r.clock.set(t);
        let report = engine.tick(t).unwrap();
        seen.insert(report.errors.clone());
        troubles.next(t, &report)
    });
    assert!(seen.len() > 1, "錯要輪流出現才演得到：{seen:?}");
    assert!(told.is_some(), "4 分鐘都沒回應，首頁沒寫：{seen:?}");
}

/// 真的 `Systemd`、假扮系統的腳本：活著的單位一個一檔放 `units/`，`hang-<指令>` 在的時候那個指令不回來。
/// 用滿一個時限（1 秒）之後同一輪不再叫，所以一輪最多兩個時限。
#[test]
fn row_86_system_commands_that_hang_never_hold_a_round() {
    let r = rig("r86");
    let dir = r.db.parent().unwrap().to_path_buf();
    let units = dir.join("units");
    std::fs::create_dir_all(&units).unwrap();
    let hang = |what: &str| dir.join(format!("hang-{what}"));
    exec_file::write(
        &dir.join("systemctl"),
        &format!(
            "#!/bin/sh\ncd '{}' || exit 9\n[ -e \"hang-$2\" ] && exec sleep 60\ncase \"$2\" in\n\
             list-units) for u in $(ls units); do echo \"$u loaded active running x\"; done;;\n\
             show) for u in $(ls units); do printf 'Id=%s\\nMainPID=7\\nExecMainStartTimestampMonotonic=9\\n\\n' \"$u\"; done;;\n\
             stop|kill) for u in \"$3\" \"$4\"; do [ -n \"$u\" ] && rm -f \"units/$u\"; done;;\nesac\nexit 0\n",
            dir.display()
        ),
    );
    exec_file::write(
        &dir.join("systemd-run"),
        &format!(
            "#!/bin/sh\ncd '{}' || exit 9\necho \"${{2#--unit=}}\" >> started\n[ -e hang-run ] && exec sleep 60\n\
             : > \"units/${{2#--unit=}}\"\n",
            dir.display()
        ),
    );
    let limit = std::time::Duration::from_secs(1);
    let systemd = Systemd::with_programs(dir.join("systemctl"), dir.join("systemd-run"));
    let watcher = Watcher::new(
        r.h.clone(),
        Reader::open(&r.db).unwrap(),
        systemd.with_limit(limit),
        config(&r.runs),
    )
    .unwrap();
    let mut engine = Engine::new(
        r.h.clone(),
        Reader::open(&r.db).unwrap(),
        watcher,
        AppendLog::new(log_path(&r.db)),
        tables_dir(&r.db),
    );
    let mut t = at(0);
    let mut round = |engine: &mut Engine<Handle, Watcher<Systemd>, AppendLog>| {
        t += SEC;
        r.clock.set(t);
        let began = std::time::Instant::now();
        let report = engine.tick(t).unwrap();
        let took = began.elapsed();
        assert!(
            took < 2 * limit + std::time::Duration::from_secs(5),
            "{took:?}"
        );
        report
    };
    let says = |report: &engine::Report, part: &str| {
        assert!(report.errors.iter().any(|e| e.contains(part)), "{report:?}");
    };
    // 起工人的指令不回來、一次排三件。
    let jobs = [r.open(AI1), r.open(AI1), r.open(AI1)];
    std::fs::write(hang("run"), "").unwrap();
    for _ in 0..4 {
        let report = round(&mut engine);
        says(&report, "這一步還沒開始做，下一輪再試");
        says(&report, "秒沒有回應（");
    }
    std::fs::remove_file(hang("run")).unwrap();
    // 三件要好幾輪才輪得完（一輪處理要做的事有上限）；多巡幾輪，多起的會在名單上看到。
    for _ in 0..12 {
        round(&mut engine);
    }
    let names = || {
        let mut all: Vec<String> = std::fs::read_dir(&units)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        all.sort();
        all
    };
    let mut want: Vec<String> = jobs.iter().map(|j| r.unit(*j, 1)).collect();
    want.sort();
    assert_eq!(names(), want, "三件各自只有一個工人");
    for job in jobs {
        assert_eq!(r.run_row(job, 1).worker, Some(r.unit(job, 1)));
    }
    // 問誰在跑的指令不回來：寫出原因，在跑的不當成不見。
    std::fs::write(hang("list-units"), "").unwrap();
    for _ in 0..3 {
        let report = round(&mut engine);
        says(&report, "叫這台電腦的系統做事，等了 1 秒沒有回應（");
    }
    for job in jobs {
        assert_eq!(r.count(job, "worker_lost"), 0);
        assert_eq!(r.status(job), Status::Running { step: 0, run: 1 });
    }
}

/// 有看結論那一關的表（討論、量測）：寫結論那格有還沒交代的條時派工單帶 `settle`，AI 交的等按〔收掉〕才寫；
/// 沒有談定的事、也沒有要分的話時不帶，派工單跟以前一樣。拿掉 `settle_for` 的早退之前，前半會紅。
#[test]
fn settle_at_close_the_conclude_step_is_asked_to_tell() {
    let table = "format = 17\nname = \"conclude\"\ntitle = \"寫結論\"\nno_changes = true\n\n\
                 [[step]]\nid = \"conclude\"\nkind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"handoff\", \"leftovers\"]\n\n\
                 [[step]]\nid = \"see\"\nkind = \"gate\"\ntitle = \"看結論\"\nask = \"conclusion\"\nreject_to = \"conclude\"\n\n\
                 [[step]]\nid = \"wrap-up\"\nkind = \"gate\"\ntitle = \"收尾\"\nask = \"wrap_up\"\n";
    let mut r = rig("settle-close-asked");
    let job = r.open(table);
    Connection::open(&r.db)
        .unwrap()
        .execute(
            "INSERT INTO said_sorted (job_id, seq, n, kind, gist, quote, src, said_at, at) \
             VALUES (?1, 1, 1, 'settled', '只顯示有沒有貨', '只要有沒有貨就好', 'talk:t#1', 5, 5)",
            [job],
        )
        .unwrap();
    r.tick();
    let brief = r.order(job, 1).brief.expect("沒有 brief");
    let settle = brief.settle.expect("寫結論那格沒請它交代");
    let left: Vec<i64> = settle.left.iter().map(|l| l.n).collect();
    assert_eq!(left, [1]);

    let mut r = rig("settle-close-none");
    let job = r.open(table);
    r.tick();
    let brief = r.order(job, 1).brief.expect("沒有 brief");
    assert_eq!(brief.settle, None, "沒有要交代的也帶了");
}
