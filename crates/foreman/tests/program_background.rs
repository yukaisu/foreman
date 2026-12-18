//! 背景做的程式格子（動作名單標 `background`）：要跑很久的那一格交給另一支程式，巡查每一輪照樣很快巡完、別件工作照常往下走；
//! 控制程式被砍掉重開，接回同一支、不重起；那一支被砍掉，換執行編號重派。
//!
//! 邊界：正式的巡查（`Engine` 裡的 `Watcher<Systemd>`）、真的使用者層 systemd、真的 `foreman program`；巡查由測試一輪一輪叫，
//! 用真的時間。背景那一格是 `fake-wait`，腳本寫等 10 分鐘，測試不等它做完（看完接回、重派就收掉）。
//! 「控制程式被砍」是丟掉巡查與寫入的執行緒、只留檔再重開一份（跟 tests/run_restart.rs 真的砍 `foreman run` 是同一件事的程式內版本）。
//! 每支測試自己一個暫存資料夾，工人名字開頭從它算；結束時（失敗也一樣）把自己開頭底下的單位全部強制砍掉。
//! 要能用 `systemctl --user`：本機登入就有；GitHub 上由 CI 的「打開使用者層 systemd」那步打開。
//! 把 `engine/mod.rs` `claim` 交給背景那一臂拿掉，`fake-wait` 只有背景版、巡查裡找不到程式就停下，「背景那格還在跑」那條會紅
//! （12-17 實測）。「交出去了卻還在巡查裡等」這種卡住，這支造不出來，靠兩條擋：巡完之後背景那一支還是同一支在跑
//! （巡查等過它的話它已經做完），以及一輪超過 2 分鐘就紅（只等一段就放手、但等超過 2 分鐘的也抓得到；2 分鐘以內的抓不到）。
//! 一輪多久：一律只擋 2 分鐘以上；第 4 關的判準 1.5 秒照 tests/swap_kill.rs 的做法，
//! 設了 `FOREMAN_PROGRAM_BG_MAX_TICK_MS=1500` 才擋，沒設只印最久與超過 1.5 秒的輪數——整套測試同時跑、機器負載 20 以上時，
//! 光是問系統與等磁碟一輪就會到 1.6～3.4 秒（12-17 本機整套跑紅過三次，單獨跑最久 0.26～0.87 秒）；
//! 旁邊一直寫 2 GB 大檔時一輪 10～24 秒，而且每輪只來得及做 1 筆（12-18 實測）。
//! 所以「別件一直往下走」數的是輪：每一輪別件合計至少走一格、每件都至少走一格，不要求幾秒內走幾格；
//! 等重派、等工作做完也一樣，巡滿輪數、也過了秒數都還沒等到才紅。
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

/// 一格背景做的程式格子：等 10 分鐘（`job` 給的腳本）。旁邊塞磁碟時，從第 1 輪到最後一次確認「還是同一支」量到 112～171 秒，背景那一支要撐到那之後還在。
/// 測試行程被硬砍（`Rig` 的 Drop 沒跑到）時，使用者層 systemd 上那一支會多活到 10 分鐘自己結束。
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
/// 別件的表有幾格：比巡的輪數多，量完時還在走。
const STEPS: usize = ROUNDS + 5;
/// 別件之間走的格數最多差幾格。巡查照編號輪流做，閒時、旁邊塞磁碟時量到的都最多差 1 格（12-18 實測 22 次），留 1 格餘裕。
/// 這條紅了要放寬之前，先看紅字裡各件走了幾格：是不是有一件明顯落後（被漏掉），而不是大家差不多。
const SPREAD: usize = 2;
/// 第 4 關的判準：每一輪在這之內巡完。設了 `FOREMAN_PROGRAM_BG_MAX_TICK_MS` 才擋（見檔頭）。
const TARGET: Duration = Duration::from_millis(1500);
/// 一律擋：一輪到這麼久就是被背景那格（要跑 10 分鐘）卡住了。旁邊塞磁碟時量到最久一輪 24 秒，留 5 倍。
const STUCK: Duration = Duration::from_secs(120);

/// 這一次要擋的上限：設了環境變數照它，沒設是 `STUCK`。
fn limit() -> Duration {
    std::env::var("FOREMAN_PROGRAM_BG_MAX_TICK_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(STUCK, Duration::from_millis)
}

/// 別件各走了幾格（照 `others` 的順序）。走完全部格子的算走滿（表上的格數）。
fn steps_walked(rig: &Rig, others: &[JobId]) -> Vec<usize> {
    others
        .iter()
        .map(|j| match rig.status(*j) {
            Status::Running { step, .. } => step,
            Status::Done => STEPS,
            other => panic!("別件 {j} 該還在走：{other:?}"),
        })
        .collect()
}

fn job(table: &str, title: &str) -> NewJob {
    let read = |path: &str| match path {
        "w.json" => Ok(r#"{"ms": 600000}"#.to_string()),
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

    /// 一輪一輪巡（每輪補睡到一秒的十分之一），直到 `done` 成立；巡滿 `rounds` 輪、也過了 `limit` 還沒成立才紅。
    /// 兩個都要：機器忙時一輪十幾秒，秒數先到、輪數還不夠；機器閒時一輪很快，輪數先到、系統起一支程式的時間還不夠。
    fn until(
        &mut self,
        rounds: usize,
        limit: Duration,
        what: &str,
        mut done: impl FnMut() -> bool,
    ) {
        let began = Instant::now();
        let mut n = 0;
        while !done() {
            assert!(
                n < rounds || began.elapsed() < limit,
                "巡了 {n} 輪、{:?} 還等不到：{what}",
                began.elapsed()
            );
            let took = self.round();
            n += 1;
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
            c.h.open_job(job(&steps(STEPS), &format!("別件 {i}")))
                .unwrap()
        })
        .collect();
    let unit = rig.names.unit(waiting, 1);

    // 正式是每秒巡一輪：至少量 15 輪，量每輪多久；每一輪別件合計至少往下走一格，巡到每件都至少走過一格為止。
    // 不要求幾輪內走幾格：巡查每輪處理有時間上限（`with_claim_budget`），機器忙時一輪只做 1 筆、其餘挪到下一輪，
    // 照編號輪流做，所以別件全部走過一格最多要 `OTHERS` 輪（第 1 輪可能被背景那格占掉，再多 1 輪）；
    // 再多 `ROUNDS` 輪還沒走到就是巡查被拖住了。輪流做也讓各件走的格數差不多，差超過 `SPREAD` 就是有一件被漏掉。
    let mut longest = Duration::ZERO;
    let mut over = 0;
    let limit = limit();
    let mut round = 0;
    let mut walked = steps_walked(&rig, &others);
    while round < ROUNDS || walked.contains(&0) {
        assert!(
            round < ROUNDS + OTHERS,
            "巡了 {round} 輪還有別件一格都沒走（各件走了 {walked:?} 格）：巡查被拖住了"
        );
        let took = c.round();
        round += 1;
        longest = longest.max(took);
        over += usize::from(took >= TARGET);
        assert!(
            took < limit,
            "有一輪花了 {took:?}（上限 {limit:?}），背景那格卡住了巡查"
        );
        let before: usize = walked.iter().sum();
        walked = steps_walked(&rig, &others);
        // 第 1 輪那一筆可能是背景那格本身（它的工作最先開）；之後每一輪做的都是別件的格子。
        assert!(
            round == 1 || walked.iter().sum::<usize>() > before,
            "第 {round} 輪別件一格都沒走（各件走了 {walked:?} 格）：巡查被拖住了"
        );
        std::thread::sleep(Duration::from_secs(1).saturating_sub(took));
    }
    println!(
        "巡 {round} 輪、{OTHERS} 件別的工作一直往下走（各件走了 {walked:?} 格），最久的一輪 {longest:?}，{over} 輪超過 {TARGET:?}（上限 {limit:?}）"
    );
    let (most, least) = (walked.iter().max().unwrap(), walked.iter().min().unwrap());
    assert!(
        most - least <= SPREAD,
        "別件走的格數差了 {} 格（上限 {SPREAD}，各件走了 {walked:?} 格）：有一件被巡查漏掉了",
        most - least
    );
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
        20,
        Duration::from_secs(30),
        "背景那一格換執行編號重派",
        || rig.rows(waiting).len() == 2,
    );
    let unit2 = rig.names.unit(waiting, 2);
    c.until(
        20,
        Duration::from_secs(10),
        "重派的那一支起來",
        || rig.proc_now(&unit2).is_some(),
    );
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
    c.until(20, Duration::from_secs(30), "工作做完", || {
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
