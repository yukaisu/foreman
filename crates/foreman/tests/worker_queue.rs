//! 好幾件工作同時要做時，下一步現在起還是先等（`worker/queue.rs`、`worker/gate.rs` 的 `near`）。
//!
//! 邊界：
//! - 假的：系統（`Sys`，叫它起就算活著、記下誰起過）、時間（`FakeClock`，每輪往後一秒）、壓力與記憶體（暫存資料夾裡的假檔）、
//!   工人寫的檔（測試自己寫）；現在登入誰問真的 `foreman fake-ai account`，它照抄環境變數。
//! - 真的：資料檔、巡查（`Engine`）、`Watcher`。
//!
//! 保護不到：數字抓得準不準（上線後看 README〈同時做幾件〉寫的那幾樣）；`foreman run` 有沒有真的打開排隊、讀真的
//! `/proc`（tests/check_alongside.rs 用假檔走真的執行檔）；首頁怎麼畫（tests/web_data.rs、web/tests）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod lock_common;
mod store_common;

use engine_common::{FakeClock, at, log_path, started, tables_dir};
use foreman::checks_queue::Rule;
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::engine::program::message::{self as program_message, ProgramFinish, ProgramOutcome};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    AccountWrite, Actor, By, JobId, MarkAct, Millis, NewJob, Opening, ProcId, Project, Read, Shelf,
    Usage,
};
use foreman::worker::gate::{Blocked, Why};
use foreman::worker::message::{
    Beat, FORMAT, Finish, Outcome, Quota, QuotaWindow, run_dir, write_beat, write_finish,
};
use foreman::worker::queue::{
    AI_GAP, ASK_OLD, CHECK_GAP, CROWDED_GAP, Look, TICKET_YIELD, kind_of,
};
use foreman::worker::service::{ServiceError, Services, Started, WorkerCommand};
use foreman::worker::watch::{AiProgram, Config, Watcher};
use foreman_core::actions::ACTIONS;
use foreman_core::decide::Status;
use foreman_core::snapshot::freeze;
use foreman_core::table::{Body, FileError};
use rusqlite::Connection;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use store_common::{drop_job, move_to, temp_dir};

const SEC: Millis = 1_000;
const MIN: Millis = 60 * SEC;
const ME: &str = "a@x.com";

/// 一份步驟表：每個字母一格，`a` 是叫 AI、`c` 是跑檢查；`end` 接在最後一格後面。
fn table(steps: &str, end: &str) -> String {
    let mut t = "title = \"測試\"\nname = \"q\"\nformat = 1\n".to_string();
    for (i, s) in steps.chars().enumerate() {
        t.push_str(&match s {
            'a' => format!("\n[[step]]\nid = \"s{i}\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n"),
            _ => format!(
                "\n[[step]]\nid = \"s{i}\"\nkind = \"program\"\naction = \"run-checks\"\nscript = \"c.sh\"\n"
            ),
        });
    }
    t + end
}

#[derive(Default)]
struct World {
    alive: BTreeSet<String>,
    starts: Vec<String>,
    stops: usize,
    /// 接下來幾次起的時候回錯。
    errors: u32,
    /// 接下來幾次問工人是哪一支程式時回錯。
    no_procs: u32,
}

#[derive(Clone, Default)]
struct Sys(Rc<RefCell<World>>);

impl Services for Sys {
    fn start(&self, unit: &str, _: &WorkerCommand) -> Result<Started, ServiceError> {
        let mut w = self.0.borrow_mut();
        if w.errors > 0 {
            w.errors -= 1;
            return Err(ServiceError("測試：等太久".to_string()));
        }
        w.starts.push(unit.to_string());
        w.alive.insert(unit.to_string());
        Ok(Started::Started)
    }
    fn stop(&self, _: &str) -> Result<(), ServiceError> {
        self.0.borrow_mut().stops += 1;
        Ok(())
    }
    fn kill(&self, _: &str) -> Result<(), ServiceError> {
        Ok(())
    }
    fn alive(&self, _: &str) -> Result<Vec<String>, ServiceError> {
        Ok(self.0.borrow().alive.iter().cloned().collect())
    }
    fn procs(&self, _: &str) -> Result<BTreeMap<String, ProcId>, ServiceError> {
        let one = ProcId {
            pid: 4000,
            started: 1,
        };
        if self.0.borrow().no_procs > 0 {
            self.0.borrow_mut().no_procs -= 1;
            return Err(ServiceError("測試：連不上".to_string()));
        }
        let w = self.0.borrow();
        Ok(w.alive.iter().map(|u| (u.clone(), one)).collect())
    }
}

struct Rig {
    dir: PathBuf,
    db: PathBuf,
    runs: PathBuf,
    _writer: Writer,
    h: Handle,
    reader: Reader,
    clock: FakeClock,
    sys: Sys,
    engine: Engine<Handle, Watcher<Sys>, AppendLog>,
    /// 現在能用的 Claude Code；清掉就是一個能用的都沒有。
    claude: AiProgram,
    t: Millis,
}

/// 排隊開著，電腦閒、記憶體夠。不看本機檢查的鎖（開發版的樣子）。
fn rig(name: &str) -> Rig {
    rig_on(name, None)
}

/// 同上，跑檢查另外看本機檢查的鎖與號碼牌：鎖檔是場地資料夾裡的 `checks.lock`（`Rig::lock`），牌資料夾是
/// `tickets`（`Rig::tickets`，一開始沒有，等於 3 張都空著），判卡住照 `rule`。
fn rig_on(name: &str, rule: Option<Rule>) -> Rig {
    let dir = temp_dir(&format!("queue-{name}"));
    let (db, runs) = (dir.join("foreman.db"), dir.join("runs"));
    std::fs::create_dir_all(&runs).unwrap();
    let clock = FakeClock::new(at(0));
    let writer = Writer::open(&db, clock.clock()).unwrap();
    let h = writer.handle();
    let sys = Sys::default();
    let mut config = Config::new(
        runs.clone(),
        dir.join("work"),
        vec!["/opt/foreman".into(), "worker".into()],
        vec![
            env!("CARGO_BIN_EXE_foreman").to_string(),
            "fake-ai".to_string(),
        ],
    );
    // 這裡測的是什麼時候起，工人不必每分鐘回報一次。
    config.lease = std::time::Duration::from_secs(7 * 86_400);
    config.queue = Some(Look {
        pressure: dir.clone(),
        meminfo: dir.join("meminfo"),
        checks_lock: rule.is_some().then(|| dir.join("checks.lock")),
        tickets: rule.is_some().then(|| dir.join("tickets")),
        checks_rule: rule.unwrap_or_default(),
    });
    let claude = AiProgram::new(config.ai_argv.first().cloned());
    config.ai_program = Some(claude.clone());
    let watcher = Watcher::new(h.clone(), Reader::open(&db).unwrap(), sys.clone(), config).unwrap();
    let engine = Engine::new(
        h.clone(),
        Reader::open(&db).unwrap(),
        watcher,
        AppendLog::new(log_path(&db)),
        tables_dir(&db),
    )
    .with_claim_budget(std::time::Duration::MAX);
    let project = Project {
        name: "foreman".to_string(),
        path: "/srv/repo".to_string(),
        remote: None,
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
    h.set_project(project, By::Program).unwrap();
    let mut r = Rig {
        reader: Reader::open(&db).unwrap(),
        dir,
        db,
        runs,
        _writer: writer,
        h,
        clock,
        sys,
        engine,
        claude,
        t: at(0),
    };
    r.cpu("0.00");
    r.memory(90);
    r.login(ME);
    r
}

impl Rig {
    /// 最近一分鐘等處理器的百分比；40 以上算忙。
    fn cpu(&self, share: &str) {
        for (file, n) in [("io", "0.00"), ("cpu", share)] {
            let text = format!("some avg10=0.00 avg60={n} avg300=0.00 total=1\n");
            std::fs::write(self.dir.join(file), text).unwrap();
        }
    }

    /// 能用的記憶體是全部的百分之幾。
    fn memory(&self, percent: u64) {
        let text = format!(
            "MemTotal:       1000 kB\nMemFree:           1 kB\nMemAvailable:    {} kB\n",
            percent * 10
        );
        std::fs::write(self.dir.join("meminfo"), text).unwrap();
    }

    /// 之後問現在登入誰都回這個（巡查記 15 秒才重問）。
    fn login(&mut self, account: &str) {
        let env = BTreeMap::from([("FOREMAN_FAKE_ACCOUNT".to_string(), account.to_string())]);
        self.engine.hand_mut().set_ai_env(env);
    }

    fn open(&self, table: &str) -> JobId {
        let read = |path: &str| match path {
            "p/a.md" => Ok("做一件事".to_string()),
            "c.sh" => Ok("true".to_string()),
            _ => Err(FileError::Missing),
        };
        let new = NewJob {
            snapshot: freeze(table, &read).unwrap().0,
            opening: Opening::StartNow,
            ..started(engine_common::AI1, "工作")
        };
        self.h.open_job(new).unwrap()
    }

    fn after(&mut self, gap: Millis) {
        self.t += gap;
        self.clock.set(self.t);
        self.engine.tick(self.t).unwrap();
    }

    /// 每輪一秒，巡到離現在 `span` 為止。
    fn pass(&mut self, span: Millis) {
        for _ in 0..span / SEC {
            self.after(SEC);
        }
    }

    fn status(&self, job: JobId) -> Status {
        match self.reader.job(job).unwrap().unwrap() {
            Read::Ok(r) => r.row.job.status,
            Read::Unreadable(u) => panic!("工作 {job} 讀不出來：{}", u.error),
        }
    }

    fn run(&self, job: JobId) -> u64 {
        match self.status(job) {
            Status::Running { run, .. } => run,
            other => panic!("工作 {job} 沒在跑：{other:?}"),
        }
    }

    /// 本機檢查的鎖檔（`rig_on` 才有人看）。
    fn lock(&self) -> PathBuf {
        self.dir.join("checks.lock")
    }

    /// 號碼牌資料夾（`rig_on` 才有人看）：設成 `slots` 張、建好 `wait/`。
    fn tickets(&self, slots: usize) -> PathBuf {
        let dir = self.dir.join("tickets");
        std::fs::create_dir_all(dir.join("wait")).unwrap();
        std::fs::write(dir.join("slots"), slots.to_string()).unwrap();
        dir
    }

    /// 這件現在這一步起了沒。
    fn up(&self, job: JobId) -> bool {
        let unit = self.engine.hand().names().unit(job, self.run(job));
        self.sys.0.borrow().starts.contains(&unit)
    }

    /// 起了的那幾件。
    fn ups(&self, jobs: &[JobId]) -> Vec<JobId> {
        jobs.iter().copied().filter(|j| self.up(*j)).collect()
    }

    fn blocked(&self, job: JobId) -> Option<Blocked> {
        self.engine.hand().config().gate.blocked(job)
    }

    fn why(&self, job: JobId) -> Option<Why> {
        self.blocked(job).map(|b| b.why)
    }

    fn raw(&self, job: JobId) -> String {
        self.blocked(job).map_or(String::new(), |b| b.raw)
    }

    /// 扮演工人把現在這一步做完、結束；照那次執行的派工單分得出是哪一種。
    fn finish(&self, job: JobId) {
        self.finish_with(job, None);
    }

    fn finish_with(&self, job: JobId, quota: Option<Quota>) {
        let run = self.run(job);
        let dir = run_dir(&self.runs, job, run);
        if matches!(program_message::read_order(&dir), Ok(Some(_))) {
            let f = ProgramFinish {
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
            };
            program_message::write_finish(&dir, &f).unwrap();
        } else {
            let hit = quota.as_ref().is_some_and(|q| q.status == "rejected");
            let f = Finish {
                model: None,
                model_asked: None,
                format: FORMAT,
                run: Some(run),
                outcome: if hit {
                    Outcome::QuotaHit
                } else {
                    Outcome::Passed { children: None }
                },
                conversation_id: None,
                ai_error: None,
                api_key_source: None,
                result_line_at: None,
                account: Some(ME.to_string()),
                compactions: 0,
                no_model_rules: false,
                quota,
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
            write_finish(&dir, &f).unwrap();
        }
        self.die(job, run);
    }

    /// 那次執行的工人不在了。
    fn die(&self, job: JobId, run: u64) {
        let unit = self.engine.hand().names().unit(job, run);
        self.sys.0.borrow_mut().alive.remove(&unit);
    }

    /// 扮演工人第 `seq` 次回報，帶 5 小時額度用了幾成。
    fn beat(&self, job: JobId, seq: u64, quota: Option<Quota>) {
        let b = Beat {
            model: None,
            model_asked: None,
            format: FORMAT,
            seq,
            at: self.t,
            ai_alive: true,
            last_output_at: None,
            account: Some(ME.to_string()),
            quota,
            doing: None,
            repeats: Vec::new(),
        };
        write_beat(&run_dir(&self.runs, job, self.run(job)), &b).unwrap();
    }

    /// 在面板按〔標優先〕（`on` 真）或〔取消優先〕。
    fn mark(&self, job: JobId, on: bool) {
        (self.h.mark(MarkAct::Priority {
            job,
            on,
            now: self.t,
        }))
        .unwrap();
    }

    /// 資料檔裡這個帳號的額度，現在讀到的：（段, 用了幾成, 幾點重算）。
    fn usage(&self, account: &str, usage: &[(&str, u32, Millis)]) {
        let usage = (usage.iter())
            .map(|(span, used, resets_at)| Usage {
                span: (*span).to_string(),
                used: *used,
                resets_at: Some(*resets_at),
            })
            .collect();
        self.h
            .account(AccountWrite::Seen {
                account: account.to_string(),
                at: self.t,
                usage,
                stop: None,
            })
            .unwrap();
    }
}

fn quota(used: u32, resets_at: Millis, status: &str) -> Quota {
    Quota {
        status: status.to_string(),
        resets_at: Some(resets_at),
        limit: Some("five_hour".to_string()),
        windows: BTreeMap::from([(
            "five_hour".to_string(),
            QuotaWindow {
                used,
                resets_at: Some(resets_at),
                status: Some(status.to_string()),
            },
        )]),
        raw: format!("{{\"used\":{used}}}"),
    }
}

/// 程式動作只有跑檢查、新專案第一次檢查要排。推分支、開 PR、你按過的合併、收尾一排，電腦忙時就會被擋在半路。
/// 名單加了新動作時這裡不會紅：很吃電腦的要自己加進 `kind_of` 與這裡。
#[test]
fn only_the_two_check_actions_line_up() {
    let lines_up: Vec<&str> = (ACTIONS.iter())
        .filter(|a| {
            let body = Body::Program {
                action: a.name.to_string(),
                script: None,
                sets: Vec::new(),
                timeout_min: None,
                on_fail: None,
                pick: Vec::new(),
                reads: Vec::new(),
                on_conflict: None,
            };
            kind_of(&body).is_some()
        })
        .map(|a| a.name)
        .collect();
    assert_eq!(lines_up, ["run-checks", "probe-project"]);
}

/// 電腦閒：叫 AI 隔 5 秒、跑檢查隔 60 秒放一件；跑檢查在等不擋叫 AI；編號小的先。
#[test]
fn when_idle_each_kind_keeps_its_own_gap() {
    let mut r = rig("idle");
    let ai: Vec<JobId> = (0..3).map(|_| r.open(&table("a", ""))).collect();
    r.after(SEC);
    assert_eq!(r.ups(&ai), ai[..1]);
    assert_eq!(r.why(ai[1]), Some(Why::Queued));
    assert_eq!(r.raw(ai[1]), "別件剛開始，隔 5 秒再做這件");
    assert_eq!(r.raw(ai[2]), "別件剛開始，隔 5 秒再做這件；前面還有 1 件");
    r.pass(AI_GAP - SEC);
    assert_eq!(r.ups(&ai), ai[..1], "還沒滿 5 秒");
    r.after(SEC);
    assert_eq!(r.ups(&ai), ai[..2]);
    assert_eq!(r.blocked(ai[1]), None, "起了就不寫在等");

    let mut r = rig("idle-checks");
    let checks = [r.open(&table("c", "")), r.open(&table("c", ""))];
    r.after(SEC);
    assert_eq!(r.ups(&checks), checks[..1]);
    let late = r.open(&table("a", ""));
    r.after(SEC);
    assert!(r.up(late), "跑檢查在等，擋住了叫 AI");
    assert_eq!(r.raw(checks[1]), "別件剛開始跑檢查，隔 1 分鐘再跑這件");
    r.pass(CHECK_GAP - 2 * SEC);
    assert_eq!(r.ups(&checks), checks[..1], "還沒滿 60 秒");
    r.after(SEC);
    assert_eq!(r.ups(&checks), checks);
}

/// 30 件一起開始，每件 5 步叫 AI、1 步跑檢查，每步 1 分鐘，電腦閒：40 分鐘內全部做完。
/// 兩種步驟都隔 60 秒的話要兩個多小時。
#[test]
fn thirty_jobs_finish_within_forty_minutes_when_idle() {
    let mut r = rig("thirty");
    let jobs: Vec<JobId> = (0..30).map(|_| r.open(&table("aaaaca", ""))).collect();
    let from = r.t;
    let mut up_at: BTreeMap<(JobId, u64), Millis> = BTreeMap::new();
    loop {
        // 每輪 5 秒：兩種間隔與一步的時間都是它的倍數，結果一樣，測試快五倍。
        r.after(AI_GAP);
        let mut left = 0;
        for &job in &jobs {
            let Status::Running { run, .. } = r.status(job) else {
                continue;
            };
            left += 1;
            if r.up(job) && r.t - *up_at.entry((job, run)).or_insert(r.t) == MIN {
                r.finish(job);
            }
        }
        if left == 0 {
            break;
        }
        assert!(r.t - from <= 40 * MIN, "40 分鐘還剩 {left} 件");
    }
}

/// 電腦忙：別件剛起就先等，閒下來那一輪起；一直忙，離上一件滿 10 分鐘才放一件，兩種步驟合起來算、起編號小的那件。
#[test]
fn when_crowded_one_goes_every_ten_minutes_lowest_first() {
    let mut r = rig("crowded");
    let first = r.open(&table("a", ""));
    let check = r.open(&table("c", ""));
    let ai = r.open(&table("a", ""));
    // 要做的事照編號先後問；把編號大的那筆換到最前面，先來問的就是它。
    Connection::open(&r.db)
        .unwrap()
        .execute("UPDATE effects SET id = -1 WHERE job_id = ?1", [ai])
        .unwrap();
    r.h.flush().unwrap();
    r.cpu("52.00");
    let all = [first, check, ai];
    // 編號大的先來問，手上又都沒有別件，它先起；之後照編號。
    r.after(SEC);
    assert_eq!(r.ups(&all), [ai]);
    assert_eq!(r.why(first), Some(Why::Busy));
    assert_eq!(
        r.raw(first),
        "電腦忙（等處理器），閒下來就做，最久隔 10 分鐘放一件"
    );
    assert_eq!(
        r.raw(check),
        "電腦忙（等處理器），閒下來就做，最久隔 10 分鐘放一件；前面還有 1 件"
    );
    r.pass(CROWDED_GAP - SEC);
    assert_eq!(r.ups(&all), [ai], "還沒滿 10 分鐘");
    r.after(SEC);
    assert_eq!(r.ups(&all), [first, ai]);
    r.pass(CROWDED_GAP - SEC);
    assert_eq!(r.ups(&all), [first, ai]);
    r.cpu("39.99");
    r.after(SEC);
    assert_eq!(r.ups(&all), all, "閒下來那一輪就該起");
    assert_eq!(r.sys.0.borrow().stops, 0, "起了的被請收了");
}

/// 忙的時候編號小的跑檢查不會被編號大的 AI 插到前面，就算 AI 每輪都先來問。
#[test]
fn a_low_numbered_check_is_not_overtaken_when_crowded() {
    let mut r = rig("overtake");
    let running = r.open(&table("a", ""));
    r.after(SEC);
    r.cpu("52.00");
    let check = r.open(&table("c", ""));
    let ai = r.open(&table("a", ""));
    Connection::open(&r.db)
        .unwrap()
        .execute("UPDATE effects SET id = -1 WHERE job_id = ?1", [ai])
        .unwrap();
    r.pass(CROWDED_GAP + SEC);
    assert_eq!(r.ups(&[running, check, ai]), [running, check]);
    // 編號小的被放棄就不擋；下一個輪到的照離上一件多久算。
    r.pass(CROWDED_GAP);
    assert!(r.up(ai));
}

/// 只有自己一件、一直忙：每一步第一次來問就起，首頁從頭到尾不寫在等。
#[test]
fn a_lone_job_never_waits() {
    let mut r = rig("lone");
    r.cpu("99.00");
    let job = r.open(&table("aca", ""));
    let rounds = r.engine.hand().config().gate.version();
    for _ in 0..3 {
        r.after(SEC);
        assert!(r.up(job), "自己一件還在等：{}", r.raw(job));
        r.pass(30 * SEC);
        r.finish(job);
        r.after(SEC);
    }
    assert_eq!(r.status(job), Status::Done);
    assert_eq!(r.engine.hand().config().gate.version(), rounds);
}

/// 記憶體剩不到三成也算忙，剛好三成不算；哪個檔讀不到都照不忙的走。
#[test]
fn low_memory_counts_as_crowded_and_unreadable_does_not() {
    let mut r = rig("memory");
    let jobs: Vec<JobId> = (0..5).map(|_| r.open(&table("a", ""))).collect();
    r.after(SEC);
    r.memory(29);
    r.pass(AI_GAP);
    assert_eq!(r.ups(&jobs), jobs[..1]);
    assert!(r.raw(jobs[1]).starts_with("電腦忙（記憶體不多）"));
    r.memory(30);
    r.after(SEC);
    assert_eq!(r.ups(&jobs), jobs[..2]);
    std::fs::remove_file(r.dir.join("meminfo")).unwrap();
    r.pass(AI_GAP);
    assert_eq!(r.ups(&jobs), jobs[..3]);
    std::fs::remove_file(r.dir.join("cpu")).unwrap();
    std::fs::remove_file(r.dir.join("io")).unwrap();
    r.pass(AI_GAP);
    assert_eq!(r.ups(&jobs), jobs[..4]);
}

/// 排在前面的被放棄、暫停就不擋；讀不回來、不會再來問的滿 60 秒不擋。
#[test]
fn whoever_leaves_the_line_stops_blocking() {
    let mut r = rig("leave");
    let running = r.open(&table("a", ""));
    let mut ahead: Vec<JobId> = (0..2).map(|_| r.open(&table("a", ""))).collect();
    // 步驟表跟別件不同：下面只弄壞它那一份。
    ahead.push(r.open(&table("aa", "")));
    let last = r.open(&table("a", ""));
    r.cpu("52.00");
    r.after(SEC);
    assert!(r.up(running));
    assert!(r.raw(last).ends_with("；前面還有 3 件"), "{}", r.raw(last));
    drop_job(&r.h, ahead[0], "不做了", Actor::Program).unwrap();
    let paused = foreman::store::Move::To(Shelf::Paused);
    move_to(&r.h, ahead[1], paused, Actor::Program).unwrap();
    r.pass(2 * SEC);
    assert!(r.raw(last).ends_with("；前面還有 1 件"), "{}", r.raw(last));
    Connection::open(&r.db)
        .unwrap()
        .execute(
            "UPDATE snapshots SET body = x'00' WHERE fingerprint = (SELECT fingerprint FROM jobs WHERE id = ?1)",
            [ahead[2]],
        )
        .unwrap();
    r.pass(ASK_OLD - SEC);
    assert!(r.raw(last).ends_with("；前面還有 1 件"), "{}", r.raw(last));
    r.pass(2 * SEC);
    assert!(r.raw(last).ends_with("放一件"), "{}", r.raw(last));
    r.cpu("0.00");
    r.after(SEC);
    assert!(r.up(last));
}

/// 叫系統起、它回錯：可能晚一點真的起來，所以照樣算這一件起了，後面的要隔開；一直起不來的那件每輪重試，不會把後面的一直往後推。
#[test]
fn a_start_that_errors_still_takes_the_turn() {
    let mut r = rig("error");
    r.cpu("52.00");
    let (stuck, next) = (r.open(&table("a", "")), r.open(&table("a", "")));
    r.sys.0.borrow_mut().errors = 599;
    r.pass(CROWDED_GAP - SEC);
    assert_eq!(r.sys.0.borrow().errors, 0, "起不來的那件每輪都要重試");
    assert!(!r.up(next), "前一件可能已經起來，還沒隔 10 分鐘");
    r.sys.0.borrow_mut().errors = 2;
    r.pass(2 * SEC);
    assert_eq!(r.ups(&[stuck, next]), [next], "被一直起不來的那件往後推了");
}

/// 起的時候回錯，下一輪換成被排隊擋下：那一輪沒叫系統起，位置要留著，後面的照樣算它一件。
#[test]
fn a_failed_start_keeps_its_place_when_it_has_to_wait_again() {
    let mut r = rig("again");
    let (stuck, next) = (r.open(&table("a", "")), r.open(&table("a", "")));
    let running = r.open(&table("a", ""));
    // 編號大的先來問、先起，後面兩件才有人要等。
    Connection::open(&r.db)
        .unwrap()
        .execute("UPDATE effects SET id = -1 WHERE job_id = ?1", [running])
        .unwrap();
    r.after(SEC);
    assert_eq!(r.ups(&[stuck, next, running]), [running]);
    r.sys.0.borrow_mut().errors = 1;
    r.pass(AI_GAP);
    assert_eq!(r.sys.0.borrow().errors, 0);
    assert!(!r.up(stuck));
    r.cpu("52.00");
    r.pass(3 * SEC);
    assert_eq!(r.why(stuck), Some(Why::Busy));
    assert!(r.raw(next).ends_with("；前面還有 1 件"), "{}", r.raw(next));
    // 一直忙：離上一件滿 10 分鐘它才真的起來，後面那件從這一刻再隔 10 分鐘，不是從它回錯那時算。
    while !r.up(stuck) {
        assert!(r.t < at(0) + CROWDED_GAP + MIN, "{}", r.raw(stuck));
        r.after(SEC);
    }
    r.pass(CROWDED_GAP - SEC);
    assert!(!r.up(next), "緊跟著起了");
    r.after(SEC);
    assert!(r.up(next), "{}", r.raw(next));
}

/// 起了、但接著幾輪問不到它是哪一支程式（借出記不上，每輪重試）：後面那件照樣從它起的那刻算，不會一直往後推。
#[test]
fn retrying_the_handover_does_not_push_the_next_one_back() {
    let mut r = rig("handover");
    r.sys.0.borrow_mut().no_procs = 4;
    let (first, next) = (r.open(&table("a", "")), r.open(&table("a", "")));
    r.after(SEC);
    assert!(r.up(first));
    r.pass(AI_GAP - SEC);
    assert_eq!(r.sys.0.borrow().no_procs, 0, "沒走到重試那段");
    assert!(!r.up(next));
    r.after(SEC);
    assert!(r.up(next), "{}", r.raw(next));
}

/// 你剛回話、剛答了題的那一步，忙的時候也馬上起；但額度快用完時還是要等。停著等你的工作不算手上有事。
#[test]
fn a_step_you_just_answered_goes_first() {
    const ASK_YOU: &str = "\n[[step]]\nid = \"ok\"\nkind = \"gate\"\ntitle = \"核准\"\n";
    let mut r = rig("answered");
    r.cpu("52.00");
    let waits = r.open(&table("a", ASK_YOU));
    r.after(SEC);
    r.finish(waits);
    r.pass(3 * SEC);
    assert!(matches!(r.status(waits), Status::WaitingYou { .. }));
    let busy = r.open(&table("a", ""));
    r.after(SEC);
    assert!(r.up(busy), "停著等你的那件擋住了別件：{}", r.raw(busy));

    // 兩件都做到一半工人不見了、換第 2 次重來；其中一件改成「上一次是停下來問你、你答了」。
    r.cpu("0.00");
    let (plain, answered) = (r.open(&table("a", "")), r.open(&table("a", "")));
    r.pass(3 * AI_GAP);
    assert_eq!(r.ups(&[plain, answered]), [plain, answered]);
    r.cpu("52.00");
    let spoke = r.open(&table("a", ""));
    r.die(plain, 1);
    r.die(answered, 1);
    r.usage(ME, &[("five_hour", 95, r.t + 5 * MIN)]);
    r.after(SEC);
    assert_eq!((r.run(plain), r.run(answered)), (2, 2));
    say(&r, spoke, "日期用台北時間");
    Connection::open(&r.db)
        .unwrap()
        .execute(
            "UPDATE runs SET result = 'asked' WHERE job_id = ?1 AND run = 1",
            [answered],
        )
        .unwrap();
    let three = [plain, answered, spoke];
    r.after(SEC);
    assert!(r.ups(&three).is_empty(), "額度快用完，回了話也要等");
    assert_eq!(r.why(spoke), Some(Why::QuotaNear));
    r.pass(5 * MIN);
    assert_eq!(r.ups(&three), [answered, spoke]);
    assert_eq!(r.why(plain), Some(Why::Busy));
}

/// 審查那幾步收不到你說的話，有話沒送到也照樣排；收得到話的那一步才先起。
#[test]
fn a_review_step_does_not_jump_the_line_for_unsent_words() {
    let mut r = rig("review");
    r.cpu("52.00");
    let running = r.open(&table("a", ""));
    r.after(SEC);
    assert!(r.up(running));
    let review = table("a", "gives = [\"review\"]\n").replace("format = 1", "format = 4");
    let (review, writes) = (r.open(&review), r.open(&table("a", "")));
    say(&r, review, "日期用台北時間");
    say(&r, writes, "日期用台北時間");
    r.pass(3 * SEC);
    assert_eq!(r.ups(&[review, writes]), [writes]);
    assert_eq!(r.why(review), Some(Why::Busy));
}

/// 在等電腦的那件改成等額度：離開隊伍，後面的跑檢查不再算它一件。
#[test]
fn waiting_for_quota_gives_up_the_place_in_line() {
    let mut r = rig("place");
    r.cpu("52.00");
    let running = r.open(&table("a", ""));
    r.after(SEC);
    assert!(r.up(running));
    let (ai, check) = (r.open(&table("a", "")), r.open(&table("c", "")));
    r.after(SEC);
    assert!(
        r.raw(check).ends_with("；前面還有 1 件"),
        "{}",
        r.raw(check)
    );
    r.usage(ME, &[("five_hour", 99, r.t + 60 * MIN)]);
    r.pass(2 * SEC);
    assert_eq!(r.why(ai), Some(Why::QuotaNear));
    assert!(r.raw(check).ends_with("放一件"), "{}", r.raw(check));
}

/// 電腦忙、兩件在等，編號大的標了優先：下一次放行輪到它，編號小的改寫「前面還有 1 件」；標了的照樣等滿間隔，
/// 已經在跑的不讓位。拿掉 `before` 裡看優先的那段會紅。
#[test]
fn marked_first_goes_before_a_smaller_number() {
    let mut r = rig("marked");
    r.cpu("52.00");
    let running = r.open(&table("a", ""));
    r.after(SEC);
    assert!(r.up(running));
    let (low, high) = (r.open(&table("a", "")), r.open(&table("a", "")));
    r.mark(high, true);
    // 第一輪編號小的先問時大的還沒進隊伍；第二輪起才看得到誰排前面。
    r.pass(2 * SEC);
    assert!(r.raw(low).ends_with("；前面還有 1 件"), "{}", r.raw(low));
    assert!(r.raw(high).ends_with("放一件"), "{}", r.raw(high));
    r.pass(CROWDED_GAP - 3 * SEC);
    assert!(r.ups(&[low, high]).is_empty(), "標了優先也要等滿 10 分鐘");
    r.after(SEC);
    assert_eq!(r.ups(&[low, high]), [high]);
    assert!(r.up(running), "已經在跑的被停下來讓位");
    assert_eq!(r.sys.0.borrow().stops, 0);
}

/// 兩件都標了優先：彼此照編號，編號小的先。
#[test]
fn two_marked_go_lowest_first() {
    let mut r = rig("marked-two");
    r.cpu("52.00");
    let running = r.open(&table("a", ""));
    r.after(SEC);
    assert!(r.up(running));
    let (low, high) = (r.open(&table("a", "")), r.open(&table("a", "")));
    r.mark(low, true);
    r.mark(high, true);
    r.pass(CROWDED_GAP);
    assert_eq!(r.ups(&[low, high]), [low]);
}

/// 取消優先：最慢下一輪就回到照編號排，取消的那件不會被自己上一輪留的那列擋住。
#[test]
fn unmarking_goes_back_to_number_order() {
    let mut r = rig("unmarked");
    r.cpu("52.00");
    let running = r.open(&table("a", ""));
    r.after(SEC);
    assert!(r.up(running));
    let (low, high) = (r.open(&table("a", "")), r.open(&table("a", "")));
    r.mark(high, true);
    r.pass(2 * SEC);
    assert!(r.raw(low).ends_with("；前面還有 1 件"), "{}", r.raw(low));
    r.mark(high, false);
    // 取消那一輪：high 看到 low 排在前面，不算自己上一輪留的那列（算進去會寫 2 件）。
    r.after(SEC);
    assert!(r.raw(high).ends_with("；前面還有 1 件"), "{}", r.raw(high));
    r.after(SEC);
    assert!(r.raw(low).ends_with("放一件"), "{}", r.raw(low));
    r.pass(CROWDED_GAP);
    assert_eq!(r.ups(&[low, high]), [low]);
}

/// 標了優先但卡在額度快用完：不占電腦的隊伍，編號小的跑檢查不寫在等它。
#[test]
fn a_marked_job_waiting_for_quota_does_not_hold_the_line() {
    let mut r = rig("marked-quota");
    r.cpu("52.00");
    let running = r.open(&table("a", ""));
    r.after(SEC);
    assert!(r.up(running));
    let (check, ai) = (r.open(&table("c", "")), r.open(&table("a", "")));
    r.mark(ai, true);
    r.pass(2 * SEC);
    assert!(
        r.raw(check).ends_with("；前面還有 1 件"),
        "{}",
        r.raw(check)
    );
    r.usage(ME, &[("five_hour", 99, r.t + 60 * MIN)]);
    r.pass(2 * SEC);
    assert_eq!(r.why(ai), Some(Why::QuotaNear));
    assert!(r.raw(check).ends_with("放一件"), "{}", r.raw(check));
}

/// 沒有能用的 Claude Code、額度快用完、電腦忙三樣同時成立：先寫沒有 Claude Code，不占電腦的隊伍、跑檢查照輪；
/// 好一樣就換寫下一樣，都好了自己起。
#[test]
fn without_a_usable_claude_ai_steps_say_so_first_and_do_not_hold_the_line() {
    let mut r = rig("no-claude");
    let running = r.open(&table("a", ""));
    r.after(SEC);
    assert!(r.up(running));
    r.claude.clear();
    r.cpu("52.00");
    let resets = r.t + 60 * MIN;
    r.usage(ME, &[("five_hour", 99, resets)]);
    let (ai, check) = (r.open(&table("a", "")), r.open(&table("c", "")));
    r.after(SEC);
    assert_eq!(r.why(ai), Some(Why::ClaudeUnverified));
    assert_eq!(r.why(check), Some(Why::Busy));
    assert!(r.raw(check).ends_with("放一件"), "{}", r.raw(check));
    r.pass(CROWDED_GAP);
    assert!(r.up(check), "沒起 AI 的那件擋到跑檢查了");
    r.claude.set(env!("CARGO_BIN_EXE_foreman").to_string());
    r.after(SEC);
    assert_eq!(r.why(ai), Some(Why::QuotaNear));
    r.pass(resets - r.t);
    assert!(r.up(ai), "{:?}", r.blocked(ai));
}

fn say(r: &Rig, job: JobId, text: &str) {
    r.h.mark(MarkAct::Say {
        job,
        text: text.to_string(),
        now: r.t,
    })
    .unwrap();
}

/// 排隊的時間不算進時限（這一格最多 1 分鐘，等了 5 分鐘才起）；等的期間同一個原因、同樣前面幾件，
/// 百分比每輪都變也不會一直叫網頁重拿。
#[test]
fn waiting_neither_counts_toward_the_limit_nor_keeps_notifying() {
    let mut r = rig("limit");
    r.cpu("52.00");
    let long = r.open(&table("a", ""));
    r.after(SEC);
    let short = r.open(&table("a", "timeout_min = 1\n"));
    r.after(SEC);
    let version = r.engine.hand().config().gate.version();
    for n in 0..300 {
        r.cpu(&format!("{}.00", 50 + n % 40));
        r.after(SEC);
    }
    assert_eq!(r.engine.hand().config().gate.version(), version);
    r.cpu("0.00");
    r.after(SEC);
    r.pass(30 * SEC);
    assert!(r.up(short), "被當成做太久了");
    assert_eq!(r.ups(&[long, short]), [long, short]);
}

/// 額度到門檻先不起新的 AI、寫幾點自己接著做；跑檢查照起、等額度的不擋編號大的；重算後、換到別的帳號就起。
#[test]
fn near_the_quota_ai_waits_and_checks_go_on() {
    let near = |usage: &[(&str, u32)], want: Option<&str>| {
        let mut r = rig("near");
        let resets = r.t + 30 * MIN;
        let usage: Vec<_> = usage.iter().map(|(s, u)| (*s, *u, resets)).collect();
        r.usage(ME, &usage);
        let (ai, check) = (r.open(&table("a", "")), r.open(&table("c", "")));
        r.after(SEC);
        assert!(r.up(check), "{usage:?}");
        assert_eq!(r.up(ai), want.is_none(), "{usage:?}");
        let Some(want) = want else { return };
        let b = r.blocked(ai).unwrap();
        assert_eq!((b.why, b.until), (Why::QuotaNear, Some(resets)));
        assert!(
            b.raw.starts_with(&format!("帳號 {ME} 的 {want}，")),
            "{b:?}"
        );
        assert!(b.raw.ends_with(" 重算後自己接著做"), "{b:?}");
        // 換到別的帳號（記 15 秒才重讀）。
        r.login("b@x.com");
        r.pass(16 * SEC);
        assert!(r.up(ai));
        // 換回來又擋；重算的時間一到就起。
        r.login(ME);
        let next = r.open(&table("a", ""));
        r.pass(16 * SEC);
        let next = if r.up(next) {
            r.open(&table("a", ""))
        } else {
            next
        };
        r.after(SEC);
        assert_eq!(r.why(next), Some(Why::QuotaNear));
        r.pass(resets - r.t);
        assert!(r.up(next));
    };
    near(&[("five_hour", 94), ("seven_day", 98)], None);
    near(&[("seven_day_opus", 100)], None);
    near(&[("five_hour", 95)], Some("5 小時額度用了 95%"));
    near(&[("seven_day", 99)], Some("7 天額度用了 99%"));
}

/// 讀不到現在登入誰就照起：這一關只是省得白做一半。
#[test]
fn an_unknown_login_does_not_hold_near_the_quota() {
    let mut r = rig("unknown");
    r.login("");
    r.usage(ME, &[("five_hour", 99, r.t + 30 * MIN)]);
    let ai = r.open(&table("a", ""));
    r.after(SEC);
    assert!(r.up(ai));
}

/// 額度數字滿一小時沒人問過：只放一件出去問；它問到同樣數字，後面的繼續等（那個數字不會寫進資料檔）。
/// 同一次執行一直重報同樣的數字不算問過，不然一小時那條不會再啟動，也會把別件剛問到的蓋掉。
#[test]
fn an_hour_old_reading_lets_one_out_to_ask_again() {
    let mut r = rig("old");
    let resets = r.t + 48 * 60 * MIN;
    let full = || Some(quota(99, resets, "allowed"));
    r.usage(ME, &[("five_hour", 99, resets)]);
    let jobs: Vec<JobId> = (0..4)
        .map(|_| r.open(&table("a", "timeout_min = 600\n")))
        .collect();
    r.pass(60 * MIN - SEC);
    assert!(r.ups(&jobs).is_empty());
    r.after(SEC);
    assert_eq!(r.ups(&jobs), jobs[..1]);
    r.pass(MIN);
    assert_eq!(r.ups(&jobs), jobs[..1], "還沒回報就又放了一件");
    r.beat(jobs[0], 1, full());
    let asked = r.t;
    // 每分鐘重報同一份。
    for seq in 2..60 {
        r.pass(MIN);
        r.beat(jobs[0], seq, full());
        assert_eq!(r.ups(&jobs), jobs[..1], "第 {seq} 分鐘");
    }
    while r.t < asked + 60 * MIN + SEC {
        r.after(SEC);
    }
    assert_eq!(r.ups(&jobs), jobs[..2], "重報的被當成剛問過");
    // 第二件隔 10 分鐘才問到，數字跟資料檔的一樣、不會寫進去：下一件照樣從問到那一刻起算一小時，不是從它起的時候。
    r.pass(10 * MIN);
    r.beat(jobs[1], 1, full());
    r.pass(55 * MIN);
    assert_eq!(r.ups(&jobs), jobs[..2], "問到同樣數字沒算問過");
    // 另一個 AI 帶著它先前看到的 93%：第一次報會記，之後重報不會再把 99% 蓋回去。
    r.beat(jobs[1], 2, Some(quota(93, resets, "allowed")));
    r.beat(jobs[0], 100, Some(quota(99, resets + 1, "allowed")));
    r.after(SEC);
    let used = |r: &Rig| r.reader.accounts().unwrap()[0].usage[0].1;
    r.usage(ME, &[("five_hour", 96, resets)]);
    r.beat(jobs[1], 3, Some(quota(93, resets, "allowed")));
    r.beat(jobs[0], 101, Some(quota(99, resets + 1, "allowed")));
    r.after(SEC);
    assert_eq!(used(&r), 96, "重報的舊數字蓋掉了新的");
}

/// 撞額度停下的帳號人工放開：下一輪就起，不會被剛寫進去的 100% 又擋住。
#[test]
fn releasing_an_account_really_lets_it_go() {
    let mut r = rig("release");
    let job = r.open(&table("a", ""));
    r.after(SEC);
    r.finish_with(job, Some(quota(100, r.t + 60 * MIN, "rejected")));
    r.pass(5 * SEC);
    assert_eq!(r.why(job), Some(Why::Quota));
    r.h.account(AccountWrite::Release {
        account: ME.to_string(),
        by: By::Cli,
    })
    .unwrap();
    r.after(SEC);
    assert!(r.up(job), "{}", r.raw(job));
}

/// 輪到了卻一直準備不好的那件（資料夾的位置被一個檔占住），不擋住後面的。
#[test]
fn a_job_that_cannot_be_prepared_does_not_block_the_next() {
    let mut r = rig("cannot-prepare");
    let (bad, next) = (r.open(&table("a", "")), r.open(&table("a", "")));
    // 讓一件先占掉第一輪：頭一次來問要排一輪，之後才輪到。
    let running = r.open(&table("a", ""));
    Connection::open(&r.db)
        .unwrap()
        .execute("UPDATE effects SET id = -1 WHERE job_id = ?1", [running])
        .unwrap();
    std::fs::create_dir_all(r.dir.join("work")).unwrap();
    std::fs::write(r.dir.join(format!("work/j{bad}")), "x").unwrap();
    r.pass(MIN);
    assert!(!r.up(bad));
    assert!(r.up(next), "{}", r.raw(next));
}

/// 撞額度的結果帶的數字跟上一次回報一樣，帳號照樣要停。
#[test]
fn a_quota_hit_repeating_the_last_numbers_still_stops_the_account() {
    let mut r = rig("same-numbers");
    let job = r.open(&table("a", ""));
    r.after(SEC);
    let q = quota(100, r.t + 60 * MIN, "rejected");
    r.beat(job, 1, Some(q.clone()));
    r.pass(2 * SEC);
    r.finish_with(job, Some(q));
    r.pass(3 * SEC);
    assert_eq!(r.why(job), Some(Why::Quota), "{:?}", r.blocked(job));
}

/// 電腦的時鐘往回調一小時：下一件照樣很快輪到，不等一小時。
#[test]
fn a_clock_set_back_does_not_hold_the_line() {
    let mut r = rig("clock-back");
    r.cpu("60.00");
    let jobs = [r.open(&table("a", "")), r.open(&table("a", ""))];
    r.after(SEC);
    assert_eq!(r.ups(&jobs), jobs[..1]);
    r.t -= 60 * MIN;
    r.pass(2 * SEC);
    assert_eq!(r.ups(&jobs), jobs);
}

/// 你剛回話的那件會先起，只算 AI 那幾格：跑檢查那格有沒送到的話也照排。
#[test]
fn a_check_step_does_not_jump_the_line_for_unsent_words() {
    let mut r = rig("check-words");
    r.cpu("60.00");
    let (a, c) = (r.open(&table("a", "")), r.open(&table("c", "")));
    r.after(SEC);
    assert!(r.up(a));
    say(&r, c, "日期用台北時間");
    r.pass(3 * SEC);
    assert!(!r.up(c));
}

/// 判卡住的幾個數：門檻 `idle_after`、1 秒處理器、每輪都重看。
fn lock_rule(r_dir: &std::path::Path, idle_after: Millis) -> Rule {
    Rule {
        idle_after,
        idle_cpu: std::time::Duration::from_secs(1),
        look_every: 0,
        test_lock: r_dir.join("test.lock"),
        browser_lock: r_dir.join("browser.lock"),
        tickets: r_dir.join("tickets"),
    }
}

/// 這台有別人握著本機檢查的位置：跑檢查不起、首頁寫等這台的檢查與是哪一支；放開後下一輪就起。
/// 拿掉 `Queue::turn` 看鎖那道就紅。
#[test]
fn a_check_waits_while_someone_else_runs_local_checks() {
    let dir = temp_dir("queue-lock-rule");
    let mut r = rig_on("lock-held", Some(lock_rule(&dir, 60 * MIN)));
    let check = r.open(&table("c", ""));
    let holder = lock_common::Holder::sleeping(&r.lock());
    r.after(SEC);
    assert!(!r.up(check), "別人握著位置還起了跑檢查");
    assert_eq!(r.why(check), Some(Why::LocalChecks));
    let raw = r.raw(check);
    assert!(
        raw.starts_with(&format!("這台有別的檢查在跑（程序 {}", holder.pid))
            && raw.ends_with("跑完就換這件"),
        "{raw}"
    );
    r.pass(3 * SEC);
    assert!(!r.up(check));
    drop(holder);
    r.after(SEC);
    assert!(r.up(check), "放開之後沒起");
    assert_eq!(r.blocked(check), None);
}

/// 握著位置的那支只剩睡覺，滿門檻（這裡 3 秒）就改寫可能卡住。
#[test]
fn a_holder_that_only_sleeps_is_shown_as_maybe_stuck() {
    let dir = temp_dir("queue-lock-stuck-rule");
    let mut r = rig_on("lock-stuck", Some(lock_rule(&dir, 3 * SEC)));
    let check = r.open(&table("c", ""));
    let _holder = lock_common::Holder::sleeping(&r.lock());
    r.after(SEC);
    assert_eq!(r.why(check), Some(Why::LocalChecks), "還沒滿門檻");
    r.pass(3 * SEC);
    assert_eq!(
        r.why(check),
        Some(Why::LocalChecksStuck),
        "{}",
        r.raw(check)
    );
    assert!(r.raw(check).contains("可能卡住"), "{}", r.raw(check));
    assert!(!r.up(check));
}

/// 電腦忙、跑檢查在等鎖：它不占電腦的隊伍，編號比它大的叫 AI 照樣起（放進隊伍的話會寫「前面還有 1 件」一直等）。
#[test]
fn when_crowded_an_ai_step_does_not_wait_behind_a_check_waiting_for_the_lock() {
    let dir = temp_dir("queue-lock-crowded-rule");
    let mut r = rig_on("lock-crowded", Some(lock_rule(&dir, 60 * MIN)));
    let check = r.open(&table("c", ""));
    let ai = r.open(&table("a", ""));
    r.cpu("52.00");
    let _holder = lock_common::Holder::sleeping(&r.lock());
    r.after(SEC);
    assert_eq!(r.ups(&[check, ai]), [ai]);
    assert_eq!(r.why(check), Some(Why::LocalChecks));
}

/// 兩件跑檢查都在等鎖：放開那一輪編號小的先起，就算編號大的先來問；大的寫它在等小的那件。
#[test]
fn two_checks_waiting_for_the_lock_go_lowest_first() {
    let dir = temp_dir("queue-lock-two-rule");
    let mut r = rig_on("lock-two", Some(lock_rule(&dir, 60 * MIN)));
    let low = r.open(&table("c", ""));
    let high = r.open(&table("c", ""));
    // 要做的事照編號先後問；把編號大的那筆換到最前面，先來問的就是它。
    Connection::open(&r.db)
        .unwrap()
        .execute("UPDATE effects SET id = -1 WHERE job_id = ?1", [high])
        .unwrap();
    r.h.flush().unwrap();
    let holder = lock_common::Holder::sleeping(&r.lock());
    r.after(SEC);
    assert!(r.ups(&[low, high]).is_empty());
    assert_eq!(
        (r.why(low), r.why(high)),
        (Some(Why::LocalChecks), Some(Why::LocalChecks))
    );
    drop(holder);
    r.after(SEC);
    assert_eq!(r.ups(&[low, high]), [low]);
    assert!(
        r.raw(high).contains("排在前面的那件先跑"),
        "{}",
        r.raw(high)
    );
}

/// 兩件跑檢查都在等鎖，編號大的標了優先：放開那一輪它先起，小的寫它在等排在前面的那件。
/// 拿掉 `local_checks` 裡看優先的那段（兩份隊伍共用的 `before`）會紅。
#[test]
fn a_marked_check_waiting_for_the_lock_goes_first() {
    let dir = temp_dir("queue-lock-marked-rule");
    let mut r = rig_on("lock-marked", Some(lock_rule(&dir, 60 * MIN)));
    let low = r.open(&table("c", ""));
    let high = r.open(&table("c", ""));
    r.mark(high, true);
    let holder = lock_common::Holder::sleeping(&r.lock());
    r.after(SEC);
    assert!(r.ups(&[low, high]).is_empty());
    drop(holder);
    r.after(SEC);
    assert_eq!(r.ups(&[low, high]), [high]);
    assert!(r.raw(low).contains("排在前面的那件先跑"), "{}", r.raw(low));
}

/// 這台的號碼牌都有人拿（1 張、另一支程序拿著）：跑檢查不起、首頁寫在等號碼牌；放出來後下一輪就起。
/// 拿掉 `local_checks` 看號碼牌那段就紅。
#[test]
fn a_check_waits_while_every_ticket_is_taken() {
    let dir = temp_dir("queue-ticket-rule");
    let mut r = rig_on("ticket-full", Some(lock_rule(&dir, 60 * MIN)));
    let tickets = r.tickets(1);
    let check = r.open(&table("c", ""));
    let holder = lock_common::Holder::sleeping(&tickets.join("slot-0"));
    r.after(SEC);
    assert!(!r.up(check), "號碼牌都有人拿還起了跑檢查");
    assert_eq!(r.why(check), Some(Why::LocalChecks));
    assert_eq!(r.raw(check), "這台的號碼牌都有人拿，有空出來才起這件");
    r.pass(3 * SEC);
    assert!(!r.up(check));
    drop(holder);
    r.after(SEC);
    assert!(r.up(check), "號碼牌放出來之後沒起");
    assert_eq!(r.blocked(check), None);
}

/// 有空牌但排隊的人一樣多：先讓他們，讓滿 `TICKET_YIELD` 照起（不會一直起不來）；沒人排就不讓。
/// 排隊的是這支測試程式自己（排隊檔寫它的程序編號與起始時間）。拿掉讓的上限就一直不起、紅。
#[test]
fn a_check_yields_to_the_ticket_queue_for_a_while_only() {
    let dir = temp_dir("queue-ticket-yield-rule");
    let mut r = rig_on("ticket-yield", Some(lock_rule(&dir, 60 * MIN)));
    let tickets = r.tickets(1);
    let me = std::process::id();
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    let start = stat[stat.rfind(") ").unwrap() + 2..]
        .split_whitespace()
        .nth(19)
        .unwrap()
        .to_string();
    let waiting = tickets.join("wait").join(format!("1-{me}-{start}"));
    std::fs::write(&waiting, "owner=1\n").unwrap();
    let check = r.open(&table("c", ""));
    r.after(SEC);
    assert!(!r.up(check), "有人在排號碼牌還馬上起了跑檢查");
    assert_eq!(r.raw(check), "這台的號碼牌都有人拿，有空出來才起這件");
    r.after(TICKET_YIELD - 2 * SEC);
    assert!(!r.up(check), "還沒讓滿就起了");
    r.after(2 * SEC);
    assert!(r.up(check), "讓滿 {TICKET_YIELD} 毫秒還沒起");

    // 沒人排（排隊檔的起始時間對不上，當成那支已經不在）：空牌一張也馬上起。
    std::fs::rename(&waiting, tickets.join("wait").join(format!("1-{me}-1"))).unwrap();
    let next = r.open(&table("c", ""));
    r.pass(CHECK_GAP + SEC);
    assert!(r.up(next), "{}", r.raw(next));
}

/// CPU 排隊超過號碼牌的門檻、而且有人拿著牌：還有空牌也先讓，讓滿照起；降下來、或沒人拿著牌，馬上起。比例放在號碼牌的
/// 30 與「電腦忙」的 40 中間：拿掉 `local_checks` 看 `ticket::crowded` 那段、或誤用 `load::CPU_BUSY` 都會紅。
#[test]
fn a_check_yields_while_the_cpu_is_too_busy_for_a_new_ticket() {
    let dir = temp_dir("queue-ticket-cpu-rule");
    let mut r = rig_on("ticket-cpu", Some(lock_rule(&dir, 60 * MIN)));
    let tickets = r.tickets(3);
    let holder = lock_common::Holder::sleeping(&tickets.join("slot-0"));
    r.cpu("35.00");
    let check = r.open(&table("c", ""));
    r.after(SEC);
    assert!(!r.up(check), "CPU 太擠還馬上起了跑檢查");
    assert_eq!(r.raw(check), "這台的號碼牌都有人拿，有空出來才起這件");
    r.after(TICKET_YIELD - 2 * SEC);
    assert!(!r.up(check), "還沒讓滿就起了");
    r.after(2 * SEC);
    assert!(r.up(check), "讓滿 {TICKET_YIELD} 毫秒還沒起");

    let next = r.open(&table("c", ""));
    r.pass(CHECK_GAP + SEC);
    assert!(!r.up(next));
    r.cpu("0.00");
    r.after(SEC);
    assert!(r.up(next), "{}", r.raw(next));

    // 沒人拿著牌：再擠也起。
    drop(holder);
    r.cpu("35.00");
    let last = r.open(&table("c", ""));
    r.pass(CHECK_GAP + SEC);
    assert!(r.up(last), "{}", r.raw(last));
}
