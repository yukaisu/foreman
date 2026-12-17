//! 背景做的程式格子（動作名單標 `background`）：要跑很久的那一格交給另一支程式，巡查每一輪照樣很快巡完、別件工作照常往下走；
//! 控制程式被砍掉重開，接回同一支、不重起；那一支被砍掉，換執行編號重派。
//!
//! 邊界：正式的巡查（`Engine` 裡的 `Watcher<Systemd>`）、真的使用者層 systemd、真的 `foreman program`；巡查由測試一輪一輪叫，
//! 用真的時間。背景那一格是 `fake-wait`，腳本寫等 60 秒，測試不等它做完（看完接回、重派就收掉）。
//! 「控制程式被砍」是丟掉巡查與寫入的執行緒、只留檔再重開一份（跟 tests/run_restart.rs 真的砍 `foreman run` 是同一件事的程式內版本）。
//! 每支測試自己一個暫存資料夾，工人名字開頭從它算；結束時（失敗也一樣）把自己開頭底下的單位全部強制砍掉。
//! 要能用 `systemctl --user`：本機登入就有；GitHub 上由 CI 的「打開使用者層 systemd」那步打開。
//! 把 `engine/mod.rs` `claim` 交給背景那一臂拿掉，`fake-wait` 只有背景版、巡查裡找不到程式就停下，「背景那格還在跑」那條會紅
//! （12-17 實測）；每輪 10 秒那條擋的是「交出去了卻還在巡查裡等」這種卡住，這支造不出來。
//! 一輪多久：一律擋 10 秒以上（被背景那格卡住才會這麼久）；第 4 關的判準 1.5 秒照 tests/swap_kill.rs 的做法，
//! 設了 `FOREMAN_PROGRAM_BG_MAX_TICK_MS=1500` 才擋，沒設只印最久與超過 1.5 秒的輪數——整套測試同時跑、機器負載 20 以上時，
//! 光是問系統與等磁碟一輪就會到 1.6～3.4 秒（12-17 本機整套跑紅過三次，單獨跑最久 0.26～0.87 秒）。
//!
//! 保護不到：碰程式碼那三個動作本身（tests/workspace_git.rs、workspace_crash.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod worker_common;

use foreman::cmd_job;
use foreman::engine::Engine;
use foreman::engine::outside::AppendLog;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{JobId, NewJob, Opening, ProcId, Read, RunRow};
use foreman::worker::name::Names;
use foreman::worker::service::{Services, Systemd};
use foreman::worker::watch::{Config, Watcher};
use foreman_core::decide::Status;
use foreman_core::snapshot::freeze;
use foreman_core::table::FileError;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use store_common::temp_dir;
use worker_common::ask_system;

/// 一格背景做的程式格子：等 60 秒。
const WAIT: &str = r#"title = "等很久"
name = "wait"
format = 1

[[step]]
id = "w"
kind = "program"
action = "fake-wait"
script = "w.json"
"#;

/// 別件工作：一格一格往下走的巡查裡當場做的程式格子。
fn steps(n: usize) -> String {
    let mut t = "title = \"一直往下走\"\nname = \"steps\"\nformat = 1\n".to_string();
    for i in 0..n {
        t.push_str(&format!(
            "\n[[step]]\nid = \"s{i}\"\nkind = \"program\"\naction = \"fake-external\"\n"
        ));
    }
    t
}

const OTHERS: usize = 20;
const ROUNDS: usize = 15;
/// 第 4 關的判準：每一輪在這之內巡完。設了 `FOREMAN_PROGRAM_BG_MAX_TICK_MS` 才擋（見檔頭）。
const TARGET: Duration = Duration::from_millis(1500);
/// 一律擋：一輪到這麼久就是被背景那格（要跑 60 秒）卡住了。
const STUCK: Duration = Duration::from_secs(10);

/// 這一次要擋的上限：設了環境變數照它，沒設是 `STUCK`。
fn limit() -> Duration {
    std::env::var("FOREMAN_PROGRAM_BG_MAX_TICK_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(STUCK, Duration::from_millis)
}

fn job(table: &str, title: &str) -> NewJob {
    let read = |path: &str| match path {
        "w.json" => Ok(r#"{"ms": 60000}"#.to_string()),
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
        by: foreman::store::By::Program,
        opening: Opening::StartNow,
        brief: Default::default(),
    }
}

struct Rig {
    dir: PathBuf,
    db: PathBuf,
    names: Names,
    sys: Systemd,
}

/// 一份控制程式（寫入的執行緒加巡查）。丟掉它＝控制程式被砍，只留檔。
struct Control {
    _writer: Writer,
    h: Handle,
    engine: Engine<Handle, Watcher<Systemd>, AppendLog>,
}

impl Rig {
    fn new(name: &str) -> Rig {
        let dir = temp_dir(&format!("program-bg-{name}"));
        let db = dir.join("foreman.db");
        let runs = foreman::cmd_run::runs_dir(&db);
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::create_dir_all(dir.join("tables")).unwrap();
        let names = Names::new(&runs).unwrap();
        println!("{name}：這支測試的工人名字開頭 {}", names.all_prefix());
        Rig {
            dir,
            db,
            names,
            sys: Systemd::default(),
        }
    }

    fn control(&self) -> Control {
        let exe = env!("CARGO_BIN_EXE_foreman");
        let config = Config::new(
            foreman::cmd_run::runs_dir(&self.db),
            self.dir.join("work"),
            vec![exe.into(), "worker".into()],
            vec![exe.to_string(), "fake-ai".to_string()],
        );
        let writer = Writer::open(&self.db, cmd_job::clock()).unwrap();
        let h = writer.handle();
        let watcher = Watcher::new(
            h.clone(),
            Reader::open(&self.db).unwrap(),
            self.sys.clone(),
            config,
        )
        .unwrap();
        let engine = Engine::new(
            h.clone(),
            Reader::open(&self.db).unwrap(),
            watcher,
            AppendLog::new(self.dir.join("outside.log")),
            self.dir.join("tables"),
        );
        Control {
            _writer: writer,
            h,
            engine,
        }
    }

    fn rows(&self, job: JobId) -> Vec<RunRow> {
        Reader::open(&self.db).unwrap().runs(job).unwrap()
    }

    fn status(&self, job: JobId) -> Status {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row.job.status,
            other => panic!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    fn proc_now(&self, unit: &str) -> Option<ProcId> {
        ask_system("問主程序", || self.sys.procs(unit))
            .get(unit)
            .copied()
    }

    /// 這次執行記下的主程序（借出時記）。
    fn recorded(&self, job: JobId, run: u64) -> Option<ProcId> {
        self.rows(job)
            .into_iter()
            .find(|r| r.run == run)
            .and_then(|r| r.proc)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Ok(units) = self.sys.alive(&self.names.all_prefix()) {
            for unit in units {
                let _ = self.sys.kill(&unit);
            }
        }
    }
}

impl Control {
    /// 巡一輪，回花了多久；巡查回報錯就紅。
    fn round(&mut self) -> Duration {
        let began = Instant::now();
        let report = self.engine.tick(cmd_job::now()).unwrap();
        let took = began.elapsed();
        let errors = &self.engine.hand().last().errors;
        assert!(errors.is_empty(), "巡查回報錯：{errors:?}");
        assert!(report.errors.is_empty(), "巡查回報錯：{:?}", report.errors);
        took
    }

    /// 一輪一輪巡（每輪補睡到一秒的十分之一），直到 `done` 成立；`limit` 內沒成立就紅。
    fn until(&mut self, limit: Duration, what: &str, mut done: impl FnMut() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < limit, "{limit:?} 內等不到：{what}");
            let took = self.round();
            std::thread::sleep(Duration::from_millis(100).saturating_sub(took));
        }
    }
}

#[test]
fn a_long_background_step_does_not_hold_up_the_round_and_survives_a_restart() {
    let rig = Rig::new("long");
    let mut c = rig.control();
    let waiting = c.h.open_job(job(WAIT, "等很久")).unwrap();
    let others: Vec<JobId> = (0..OTHERS)
        .map(|i| {
            c.h.open_job(job(&steps(ROUNDS + 5), &format!("別件 {i}")))
                .unwrap()
        })
        .collect();
    let unit = rig.names.unit(waiting, 1);

    // 正式是每秒巡一輪：量 15 輪，每輪都在 1.5 秒內巡完，別件每輪往下走一格。
    let mut longest = Duration::ZERO;
    let mut over = 0;
    let limit = limit();
    for _ in 0..ROUNDS {
        let took = c.round();
        longest = longest.max(took);
        over += usize::from(took >= TARGET);
        assert!(
            took < limit,
            "有一輪花了 {took:?}（上限 {limit:?}），背景那格卡住了巡查"
        );
        std::thread::sleep(Duration::from_secs(1).saturating_sub(took));
    }
    println!(
        "巡 {ROUNDS} 輪、{OTHERS} 件別的工作一直往下走，最久的一輪 {longest:?}，{over} 輪超過 {TARGET:?}（上限 {limit:?}）"
    );
    for j in &others {
        let Status::Running { step, .. } = rig.status(*j) else {
            panic!("別件 {j} 該還在走：{:?}", rig.status(*j));
        };
        // 被背景那格卡住的話一輪就要等 60 秒、上面的秒數先紅；這裡只看有沒有一直往下走。不要求每輪剛好一格：
        // 巡查每輪處理有時間上限（`with_claim_budget`），機器忙時會把幾件挪到下一輪（12-17 整套測試同時跑時有一件 15 輪走 12 格）。
        assert!(
            step >= ROUNDS / 2,
            "別件 {j} 只走到第 {step} 格：巡查被拖住了"
        );
    }
    assert!(matches!(
        rig.status(waiting),
        Status::Running { step: 0, .. }
    ));
    let first = rig.recorded(waiting, 1).expect("背景那一格要記下主程序");
    assert_eq!(rig.proc_now(&unit), Some(first), "背景那一格不在系統裡");

    // 控制程式被砍：丟掉巡查與寫入的執行緒，只留檔。背景那一支照樣在跑。
    drop(c);
    assert_eq!(
        rig.proc_now(&unit),
        Some(first),
        "控制程式被砍，背景那一支跟著不見了"
    );
    let mut c = rig.control();
    for _ in 0..5 {
        c.round();
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(
        rig.proc_now(&unit),
        Some(first),
        "重開後主程序換了一支：重起了"
    );
    let rows = rig.rows(waiting);
    assert_eq!(rows.len(), 1, "重開後不該重派：{rows:?}");
    assert!(
        rows[0].worker.is_some(),
        "重開後該接回、照樣借給那一支：{rows:?}"
    );

    // 把背景那一支砍掉：控制程式發現不見了，換執行編號重派。
    ask_system("砍背景那一支", || rig.sys.kill(&unit));
    c.until(
        Duration::from_secs(30),
        "背景那一格換執行編號重派",
        || rig.rows(waiting).len() == 2,
    );
    let unit2 = rig.names.unit(waiting, 2);
    c.until(Duration::from_secs(10), "重派的那一支起來", || {
        rig.proc_now(&unit2).is_some()
    });
    assert!(matches!(
        rig.status(waiting),
        Status::Running { step: 0, .. }
    ));
}

#[test]
fn a_short_background_step_passes_and_the_job_moves_on() {
    let rig = Rig::new("short");
    let mut c = rig.control();
    let table = WAIT.replace("w.json", "short.json");
    let read = |path: &str| match path {
        "short.json" => Ok(r#"{"ms": 300}"#.to_string()),
        _ => Err(FileError::Missing),
    };
    let new = NewJob {
        snapshot: freeze(&format!("{table}\n[[step]]\nid = \"after\"\nkind = \"program\"\naction = \"fake-external\"\n"), &read)
            .unwrap()
            .0,
        ..job(WAIT, "短的")
    };
    let id = c.h.open_job(new).unwrap();
    c.until(Duration::from_secs(30), "工作做完", || {
        rig.status(id) == Status::Done
    });
    let rows = rig.rows(id);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0].result.as_deref(), Some("passed"));
    // 背景那一支寫了回報與結果在自己的執行資料夾。
    let dir = foreman::worker::message::run_dir(&foreman::cmd_run::runs_dir(&rig.db), id, 1);
    assert!(dir.join("program-result.json").exists());
    assert!(dir.join("beat.json").exists());
    assert!(
        !Path::new(&dir).join("result.json").exists(),
        "背景那一格不寫工人的結果檔"
    );
}
