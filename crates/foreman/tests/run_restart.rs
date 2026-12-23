//! 真的 `foreman run` 被強制砍掉再起：還在跑的工人是當初起的那一支就接回、不重做；
//! 同名的換成了別支程式就收掉、重派那一格。
//!
//! 邊界：真的起編好的執行檔（`--every 100`）、真的 SIGKILL（`Child::kill`）、真的使用者層 systemd、真的工人與假 AI。
//! 工作由測試自己用 `Writer` 開（開完放掉寫入權，`foreman run` 才拿得到）。查的是資料檔（每次執行那幾列、歷史）、
//! 系統回報的主程序與 `foreman run` 印的那幾行；`foreman run` 起假 AI 時沒帶起落紀錄，所以不靠它。
//! 每個劇本自己一個暫存資料夾（工人名字的開頭從它算，不撞名）；結束時（失敗也一樣）把自己開頭底下的單位全部強制砍掉。
//! 要能用 `systemctl --user`：本機登入就有；GitHub 上由 CI 的「打開使用者層 systemd」那步打開。
//! 把重開後的核對改成一律對不上（不接回），劇本一會紅；拿掉核對（一律對得上），劇本二會紅。
//! 劇本一另看重開時重試中的「卡在哪」（`retry.json`）：接回那輪讀進來、網頁資料看得到，那次執行結束後不再出現。
//! 劇本三借這裡的現場，看控制程式起的工人每一格都取回了 AI 的改動（取回本身的各種情況在 tests/worker_collect.rs）。
//!
//! 保護不到：隨機砍很多次（tests/run_and_worker_kill.rs）；控制程式停著時工人剛好做完（劇本一留 6 秒給慢的機器，正常重開不到 1 秒）；
//! 裝成常駐服務、被系統自己重起（`service_install.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;
mod worker_common;

use engine_common::AI1;
use foreman::cmd_run::runs_dir;
use foreman::engine::program::message::{RetryNote, write_retry};
use foreman::store::read::Reader;
use foreman::store::writer::{Writer, lock_path};
use foreman::store::{JobId, ProcId, Read, RunRow};
use foreman::worker::collect::CHANGES_FILE;
use foreman::worker::message::run_dir;
use foreman::worker::name::Names;
use foreman::worker::service::{Services, Systemd};
use foreman_core::decide::{Status, Why};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use store_common::snapshot_of;
use worker_common::{AI3, Running, ask_system, run_scene, temp_dir, wait_until, wait_until_or};

/// 一個劇本的現場：自己的資料夾、資料檔、工人名字的開頭。結束時把這個開頭底下的單位全部強制砍掉。
struct Stage {
    dir: PathBuf,
    db: PathBuf,
    names: Names,
    sys: Systemd,
}

impl Stage {
    fn new(name: &str) -> Stage {
        let dir = temp_dir(&format!("run-restart-{name}"));
        let db = dir.join("foreman.db");
        let runs = runs_dir(&db);
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::create_dir_all(dir.join("tables")).unwrap();
        // 名字的組法跟 `foreman run` 一樣從執行資料夾算，不自己拼。
        let names = Names::new(&runs).unwrap();
        Stage {
            dir,
            db,
            names,
            sys: Systemd::default(),
        }
    }

    /// 開一件一格 AI、馬上開始的工作，題目是 `prompt`（假 AI 照它演）。
    fn open(&self, prompt: &str) -> JobId {
        let writer = Writer::open(&self.db, foreman::cmd_job::clock()).unwrap();
        let mut new = engine_common::started(AI1, "重開");
        new.snapshot = snapshot_of(AI1, prompt);
        writer.handle().open_job(new).unwrap()
    }

    /// 開一件三格 AI、馬上開始的工作，三格題目都是 `prompt`。
    fn open_ai3(&self, prompt: &str) -> JobId {
        let writer = Writer::open(&self.db, foreman::cmd_job::clock()).unwrap();
        let prompts = [("p/a.md", prompt), ("p/b.md", prompt), ("p/c.md", prompt)];
        let new = worker_common::job(AI3, &prompts, "三格取回", None);
        writer.handle().open_job(new).unwrap()
    }

    /// 剛被強制砍掉的 `foreman run` 放掉資料檔的鎖之前不往下走：每 20 毫秒叫一次 `flock -n` 試，最多 2 秒。
    /// 為什麼要等：被砍的那一刻它可能正在開子程序，子程序剛複製出來、還沒換成要跑的程式，手上有鎖檔的副本；
    /// 它自己被砍來不及先放鎖，鎖要等那個子程序換掉才放（幾毫秒）。緊接著起的第二支就會說「有人在寫」。
    /// 正式服務被砍後系統隔 1 秒才重起（服務檔的 `RestartSec=1`），碰不到這種。
    /// 用子程序試，不在這支測試程式自己開鎖檔：自己開會變成這邊握著鎖檔，別的測試開子程序時又帶出去。
    /// 2 秒：換程式平常幾毫秒，機器很忙時量到近 100 毫秒，約 20 倍餘裕；到 2 秒還拿不到就是真的有人沒放，
    /// 讓這列紅，不要調大。
    fn wait_lock_released(&self) {
        let lock = lock_path(&self.db);
        let began = Instant::now();
        loop {
            let free = Command::new("flock")
                .arg("-n")
                .arg(&lock)
                .arg("true")
                .status()
                .unwrap()
                .success();
            if free {
                return;
            }
            assert!(
                began.elapsed() < Duration::from_secs(2),
                "被砍掉的 foreman run 2 秒後還沒放掉資料檔的鎖（{}）",
                lock.display()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// 起 `foreman run`（輸出寫進 `run-<n>.out`），等到它印「巡查開始」（已經拿到資料檔的寫入權）才回來。
    /// 還沒開始巡查就結束、或 10 秒都沒印「巡查開始」，讓這列紅，訊息貼它印的全部。
    fn run(&self, n: usize) -> Running {
        let mut running = self.spawn_run(n);
        let began = Instant::now();
        loop {
            if self.output(n).contains("巡查開始") {
                return running;
            }
            if let Some(status) = running.0.try_wait().unwrap() {
                panic!(
                    "第 {n} 支 foreman run 還沒開始巡查就結束了（{status}）：\n{}",
                    self.output(n)
                );
            }
            assert!(
                began.elapsed() < Duration::from_secs(10),
                "第 {n} 支 foreman run 10 秒都沒印「巡查開始」：\n{}",
                self.output(n)
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// 起一支 `foreman run`，標準輸出寫進 `run-<n>.out`。
    fn spawn_run(&self, n: usize) -> Running {
        let out = std::fs::File::create(self.out_path(n)).unwrap();
        let err = std::fs::File::create(self.dir.join(format!("run-{n}.err"))).unwrap();
        Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["run", "--web-port", "0", "--every", "100", "--ledger"])
            .arg(self.dir.join("outside.log"))
            .arg("--tables")
            .arg(self.dir.join("tables"))
            .arg("--db")
            .arg(&self.db)
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err))
            .spawn()
            .map(Running)
            .unwrap()
    }

    fn out_path(&self, n: usize) -> PathBuf {
        self.dir.join(format!("run-{n}.out"))
    }

    /// 那一次 `foreman run` 印的全部（含錯誤輸出），失敗時貼出來看。
    fn output(&self, n: usize) -> String {
        let out = std::fs::read_to_string(self.out_path(n)).unwrap_or_default();
        let err =
            std::fs::read_to_string(self.dir.join(format!("run-{n}.err"))).unwrap_or_default();
        format!("{out}{err}")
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

    fn history_kinds(&self, job: JobId) -> Vec<String> {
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

    /// 等到這次執行記了借出、兩個數字也有了，回那一支。
    fn wait_recorded(&self, job: JobId, run: u64) -> ProcId {
        let mut got = None;
        wait_until_or(
            Duration::from_secs(10),
            "借出時記下主程序",
            || {
                got = self
                    .rows(job)
                    .into_iter()
                    .find(|r| r.run == run)
                    .and_then(|r| r.proc);
                got.is_some()
            },
            || self.scene(job, run),
        );
        got.unwrap()
    }

    /// 等不到時印的現場：每一支 `foreman run` 印的全部、這次執行那一列、工人各階段時間、系統名單。
    fn scene(&self, job: JobId, run: u64) -> String {
        let mut text = String::new();
        for n in 1.. {
            if !self.out_path(n).exists() {
                break;
            }
            text.push_str(&format!(
                "第 {n} 支 foreman run 印的：\n{}\n",
                self.output(n)
            ));
        }
        let alive = self.sys.alive(&self.names.all_prefix());
        text.push_str(&run_scene(
            &self.rows(job),
            &runs_dir(&self.db),
            job,
            run,
            alive,
        ));
        text
    }

    /// 系統現在回報的主程序。
    fn proc_now(&self, unit: &str) -> Option<ProcId> {
        ask_system("問主程序", || self.sys.procs(unit))
            .get(unit)
            .copied()
    }

    fn listed(&self, unit: &str) -> bool {
        ask_system("列出工人", || self.sys.alive(&self.names.all_prefix()))
            .iter()
            .any(|u| u == unit)
    }

    /// 網頁資料裡這件的 `ai.retry`。
    fn ai_retry(&self, job: JobId) -> serde_json::Value {
        let home = foreman::web::data::home(&Reader::open(&self.db).unwrap(), 0).unwrap();
        home["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["id"] == job)
            .map_or(serde_json::Value::Null, |j| j["ai"]["retry"].clone())
    }

    fn wait_done(&self, job: JobId) {
        wait_until(Duration::from_secs(30), "工作做完", || {
            self.status(job) == Status::Done
        });
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if let Ok(units) = self.sys.alive(&self.names.all_prefix()) {
            for unit in units {
                let _ = self.sys.kill(&unit);
            }
        }
    }
}

fn wait_out(stage: &Stage, n: usize, want: &str) {
    wait_until(Duration::from_secs(10), want, || {
        stage.output(n).contains(want)
    });
}

#[test]
fn scene_1_restart_halfway_adopts_the_worker_and_does_not_redo() {
    let stage = Stage::new("adopt");
    // 6 秒：停掉到再起中間通常不到 1 秒，留長是給慢的 CI，免得假 AI 在控制程式停著時就做完、那一輪沒有工人可接。
    let job = stage.open("fake: work 6000");
    let unit = stage.names.unit(job, 1);
    let first = stage.run(1);
    let recorded = stage.wait_recorded(job, 1);
    assert_eq!(
        stage.proc_now(&unit),
        Some(recorded),
        "記下的跟系統回報的主程序不一樣"
    );
    let _ = first.kill();
    assert!(stage.listed(&unit), "控制程式被砍，工人跟著不見了");
    // 控制程式停著時，那次執行資料夾裡有一份重試中的「卡在哪」（正式是 GitHub 那幾格寫的；讀的那段不分哪種工人）。
    let note = RetryNote::new("merge", 4, 1, 2, 3, "gh: HTTP 502");
    write_retry(&run_dir(&runs_dir(&stage.db), job, 1), &note).unwrap();
    stage.wait_lock_released();
    let second = stage.run(2);
    wait_out(&stage, 2, "接回工人 1 個");
    assert_eq!(
        stage.proc_now(&unit),
        Some(recorded),
        "重開後工人的主程序換了一支"
    );
    // 重開後接回那一輪就讀進來，網頁資料看得到；那次執行結束後不再出現（只看還沒結束的那次）。
    wait_until_or(
        Duration::from_secs(10),
        "重開後網頁資料有重試的情況",
        || stage.ai_retry(job)["attempt"] == 4,
        || stage.scene(job, 1),
    );
    stage.wait_done(job);
    assert_eq!(
        stage.ai_retry(job),
        serde_json::Value::Null,
        "結束後還留著舊的"
    );
    let _ = second.stop();
    let out = stage.output(2);
    println!("重開後 foreman run 印的：\n{out}");
    assert!(!out.contains("對不上收掉"), "同一支被當成對不上：\n{out}");
    let rows = stage.rows(job);
    assert_eq!(rows.len(), 1, "重做了：{rows:?}");
    assert_eq!(rows[0].result.as_deref(), Some("passed"));
    assert_eq!(rows[0].proc, Some(recorded), "記的主程序被改了");
    assert!(
        !stage.history_kinds(job).iter().any(|k| k == "worker_lost"),
        "歷史有工人不見了"
    );
}

#[test]
fn scene_2_same_name_replaced_while_stopped_is_stopped_and_redone() {
    let stage = Stage::new("replaced");
    let job = stage.open("fake: work 4000");
    let unit = stage.names.unit(job, 1);
    let first = stage.run(1);
    let recorded = stage.wait_recorded(job, 1);
    let _ = first.kill();
    // 控制程式停著時，把工人換成同名的另一支程式。
    stage.sys.kill(&unit).unwrap();
    wait_until(Duration::from_secs(5), "原本的工人不在", || {
        !stage.listed(&unit)
    });
    let ok = Command::new("systemd-run")
        .args(["--user", "--quiet", "--collect"])
        .arg(format!("--unit={unit}"))
        .args(["sleep", "60"])
        .status()
        .unwrap()
        .success();
    assert!(ok, "起不了同名的另一支程式");
    let other = stage.proc_now(&unit).expect("同名的另一支問不到主程序");
    assert_ne!(other, recorded);
    stage.wait_lock_released();
    let second = stage.run(2);
    wait_out(&stage, 2, "對不上收掉 1 個");
    wait_until(
        Duration::from_secs(15),
        "同名的另一支被收掉",
        || stage.proc_now(&unit) != Some(other),
    );
    stage.wait_done(job);
    let _ = second.stop();
    let out = stage.output(2);
    println!("重開後 foreman run 印的：\n{out}");
    assert!(
        out.contains("系統裡同名的工人不是當初起的那一個"),
        "沒印為什麼收掉：\n{out}"
    );
    let rows = stage.rows(job);
    let results: Vec<_> = rows.iter().map(|r| r.result.as_deref()).collect();
    assert_eq!(results, [Some("lost"), Some("passed")], "{rows:?}");
}

#[test]
fn scene_3_every_ai_step_collects_its_changes() {
    let stage = Stage::new("collect");
    let job = stage.open_ai3("fake: sh echo x >> made.txt");
    let running = stage.run(1);
    stage.wait_done(job);
    let _ = running.stop();
    let rows = stage.rows(job);
    assert_eq!(rows.len(), 3, "{rows:?}\n{}", stage.output(1));
    let mut changes = Vec::new();
    for r in &rows {
        let file = run_dir(&runs_dir(&stage.db), job, r.run).join(CHANGES_FILE);
        let list: serde_json::Value = serde_json::from_slice(
            &std::fs::read(&file).unwrap_or_else(|e| panic!("{}：{e}", file.display())),
        )
        .unwrap();
        let files = list["files"].as_array().unwrap();
        assert_eq!(files.len(), 1, "{list}");
        assert_eq!(files[0]["path"], "made.txt", "{list}");
        changes.push(files[0]["change"].as_str().unwrap().to_string());
    }
    assert_eq!(changes, ["added", "modified", "modified"]);
}

/// 交剩下的事的工人做到一半、停在收尾之後，控制程式各被砍一次再起：清單只有一份，工作照樣停在收尾。
#[test]
fn scene_4_leftovers_are_kept_once_across_restarts() {
    const WRAP: &str = r#"format = 7
name = "wrap"
title = "收尾"
[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
gives = ["leftovers"]
[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;
    let stage = Stage::new("leftovers");
    let item = |what: &str| serde_json::json!({"what": what, "why": "舊的", "kind": "you", "kind_why": "要選", "advice": "重畫"});
    let form = serde_json::json!({"leftovers": [item("示意圖"), item("提示的字")]});
    let prompt = format!("fake: work 6000\nfake: form {form}");
    let job = {
        let writer = Writer::open(&stage.db, foreman::cmd_job::clock()).unwrap();
        let new = worker_common::job(WRAP, &[("p/a.md", &prompt)], "收尾", None);
        writer.handle().open_job(new).unwrap()
    };
    let first = stage.run(1);
    stage.wait_recorded(job, 1);
    let _ = first.kill();
    stage.wait_lock_released();
    let second = stage.run(2);
    let at_wrap_up = || {
        let why = Why::WrapUp;
        matches!(stage.status(job), Status::WaitingYou { why: w, .. } if w == why)
    };
    wait_until_or(Duration::from_secs(30), "停在收尾", at_wrap_up, || {
        stage.scene(job, 1)
    });
    let _ = second.kill();
    stage.wait_lock_released();
    let third = stage.run(3);
    // 每 100 毫秒巡一輪，留 1 秒讓它多巡幾輪。
    std::thread::sleep(Duration::from_secs(1));
    let _ = third.stop();
    assert!(at_wrap_up(), "{:?}", stage.status(job));
    assert_eq!(stage.rows(job).len(), 1, "重做了");
    let left = Reader::open(&stage.db).unwrap().leftovers(job).unwrap();
    let got: Vec<_> = left.iter().map(|l| (&*l.what, &*l.state)).collect();
    assert_eq!(got, [("示意圖", "open"), ("提示的字", "open")]);
}
