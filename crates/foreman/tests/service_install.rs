//! 真的 `foreman service install --runtime`：裝成使用者層服務，被強制砍掉由系統起回來、接回還在跑的工人；
//! 換參數重裝、不動被手改過或不是它寫的服務檔、拿不到寫入權時照實說沒起來、`remove` 拿乾淨。
//!
//! 邊界：真的起編好的執行檔、真的使用者層 systemd（`--runtime` 那處，重開機就清掉，不碰你的設定資料夾）、
//! 真的工人與假 AI。工作由測試自己用 `Writer` 開（開完放掉寫入權，服務裡的 `foreman run` 才拿得到）。
//! 為了讀得到控制程式印的字又不靠系統紀錄（CI 上不一定讀得到），每個劇本在 `<名字>.service.d/log.conf`
//! 放 `StandardOutput=append:…`（測試自己放的補充設定，不是產品功能）。
//! 每個劇本自己一個暫存資料夾、自己的服務名字 `fmsvc-test-<資料夾雜湊>`；結束時（失敗也一樣）停掉、
//! 刪服務檔與補充設定、reload、清失敗狀態，並強制砍掉自己開頭底下的工人。
//! 要能用 `systemctl --user`：本機登入就有；GitHub 上由 CI 的「打開使用者層 systemd」那步打開。
//!
//! 保護不到：隨機砍很多次（tests/run_kill.rs、tests/run_and_worker_kill.rs、tests/swap_kill.rs）；開機自己起（要真的重開機，只驗 `enable` 之後系統記成開機會起）；
//! 撞到 60 秒 5 次的上限（只驗服務檔寫了，`service_unit.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;
mod worker_common;

use engine_common::AI1;
use foreman::cmd_run::runs_dir;
use foreman::cmd_service::{Props, Systemctl};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{JobId, ProcId, Read, RunRow};
use foreman::worker::name::Names;
use foreman::worker::service::{Services, Systemd};
use foreman_core::decide::Status;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use store_common::snapshot_of;
use worker_common::{ask_system, run_scene, temp_dir, wait_until, wait_until_or};

/// 一個劇本的現場。
struct Stage {
    dir: PathBuf,
    db: PathBuf,
    names: Names,
    workers: Systemd,
    ctl: Systemctl,
    /// 服務名字（不含 `.service`）。
    name: String,
    /// `--runtime` 那處。
    units: PathBuf,
}

impl Stage {
    fn new(label: &str) -> Stage {
        let dir = temp_dir(&format!("service-install-{label}"));
        let db = dir.join("foreman.db");
        let runs = runs_dir(&db);
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::create_dir_all(dir.join("tables")).unwrap();
        let names = Names::new(&runs).unwrap();
        // 工人開頭是 `foreman-<8 字>-`，服務用同樣 8 個字，不跟別的劇本撞名。
        let hash = names
            .all_prefix()
            .trim_start_matches("foreman-")
            .trim_end_matches('-')
            .to_string();
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").expect("要有 XDG_RUNTIME_DIR");
        let stage = Stage {
            dir,
            db,
            names,
            workers: Systemd::default(),
            ctl: Systemctl::default(),
            name: format!("fmsvc-test-{hash}"),
            units: Path::new(&runtime).join("systemd/user"),
        };
        println!(
            "{label}：服務名字 {}，資料夾 {}",
            stage.name,
            stage.dir.display()
        );
        stage
    }

    fn unit(&self) -> String {
        format!("{}.service", self.name)
    }

    fn file(&self) -> PathBuf {
        self.units.join(self.unit())
    }

    fn extra(&self) -> PathBuf {
        self.units.join(format!("{}.d", self.unit()))
    }

    fn out_path(&self) -> PathBuf {
        self.dir.join("service.out")
    }

    /// 控制程式印的全部（起回來好幾次都接在同一個檔）。
    fn printed(&self) -> String {
        std::fs::read_to_string(self.out_path()).unwrap_or_default()
    }

    /// 放補充設定：控制程式印的字寫進 `service.out`。
    fn log_to_file(&self) {
        std::fs::create_dir_all(self.extra()).unwrap();
        let to = self.out_path();
        std::fs::write(
            self.extra().join("log.conf"),
            format!(
                "[Service]\nStandardOutput=append:{0}\nStandardError=append:{0}\n",
                to.display()
            ),
        )
        .unwrap();
    }

    /// 測試自己拿寫入權。這支測試剛放掉的鎖，別的測試開子程序那一瞬間會跟著握住（理由同 `cli_job.rs` 的 `FORK`），
    /// 這時再拿會說「有人在寫」：每 20 毫秒再試，最多 2 秒；到 2 秒還拿不到就是真的有人在寫，讓測試紅。
    /// 2 秒的理由同 `ready_script`：子程序換成別的程式只要幾毫秒，這是留百倍餘裕，還不夠就不是這種情況，不要調大。
    fn writer(&self) -> Writer {
        let start = std::time::Instant::now();
        loop {
            match Writer::open(&self.db, foreman::cmd_job::clock()) {
                Err(foreman::store::StoreError::Locked { .. }) if start.elapsed().as_secs() < 2 => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                other => return other.unwrap(),
            }
        }
    }

    /// 只建資料檔，不開工作。
    fn empty_db(&self) {
        drop(self.writer());
    }

    /// 開一件一格 AI、馬上開始的工作，題目是 `prompt`（假 AI 照它演）。
    fn open(&self, prompt: &str) -> JobId {
        let writer = self.writer();
        let mut new = engine_common::started(AI1, "裝成服務");
        new.snapshot = snapshot_of(AI1, prompt);
        writer.handle().open_job(new).unwrap()
    }

    fn foreman(&self, args: &[&str]) -> (Option<i32>, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .arg("service")
            .args(args)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        println!("foreman service {args:?} → {:?}\n{text}", out.status.code());
        (out.status.code(), text)
    }

    fn install_with(&self, tables: &Path, db: &Path) -> (Option<i32>, String) {
        let ledger = self.dir.join("outside.log");
        self.foreman(&[
            "install",
            "--web-port",
            "0",
            "--runtime",
            "--name",
            &self.name,
            "--ledger",
            ledger.to_str().unwrap(),
            "--tables",
            tables.to_str().unwrap(),
            "--db",
            db.to_str().unwrap(),
        ])
    }

    fn install(&self) -> (Option<i32>, String) {
        self.install_with(&self.dir.join("tables"), &self.db)
    }

    fn remove(&self) -> (Option<i32>, String) {
        self.foreman(&["remove", "--runtime", "--name", &self.name])
    }

    fn show(&self, keys: &[&str]) -> Props {
        self.ctl.show(&self.unit(), keys).unwrap()
    }

    fn state(&self, key: &str) -> String {
        self.show(&[key]).remove(key).unwrap_or_default()
    }

    fn main_pid(&self) -> u32 {
        self.state("MainPID").parse().unwrap()
    }

    fn systemctl(&self, args: &[&str]) {
        let out = Command::new("systemctl")
            .arg("--user")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "systemctl --user {args:?}：{}",
            String::from_utf8_lossy(&out.stderr)
        );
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

    /// 等到這次執行記了借出與工人的主程序，回那一支。
    fn wait_recorded(&self, job: JobId, run: u64) -> ProcId {
        let mut got = None;
        wait_until_or(
            Duration::from_secs(15),
            "工人起來、記下主程序",
            || {
                got = self
                    .rows(job)
                    .into_iter()
                    .find(|r| r.run == run)
                    .and_then(|r| r.proc);
                got.is_some()
            },
            || {
                let alive = self.workers.alive(&self.names.all_prefix());
                format!(
                    "服務裡的控制程式印的：\n{}\n服務狀態：{:?}\n{}",
                    self.printed(),
                    self.ctl.show(
                        &self.unit(),
                        &[
                            "ActiveState",
                            "SubState",
                            "Result",
                            "ExecMainCode",
                            "ExecMainStatus",
                            "NRestarts"
                        ]
                    ),
                    run_scene(&self.rows(job), &runs_dir(&self.db), job, run, alive)
                )
            },
        );
        got.unwrap()
    }

    /// 系統現在回報的工人主程序。
    fn worker_now(&self, unit: &str) -> Option<ProcId> {
        ask_system("問主程序", || self.workers.procs(unit))
            .get(unit)
            .copied()
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let quiet = |args: &[&str]| {
            let _ = Command::new("systemctl").arg("--user").args(args).output();
        };
        let unit = self.unit();
        quiet(&["disable", "--runtime", "--now", &unit]);
        let _ = std::fs::remove_file(self.file());
        let _ = std::fs::remove_dir_all(self.extra());
        quiet(&["daemon-reload"]);
        quiet(&["reset-failed", &unit]);
        if let Ok(units) = self.workers.alive(&self.names.all_prefix()) {
            for u in units {
                let _ = self.workers.kill(&u);
            }
        }
    }
}

#[test]
fn scene_1_killed_twice_the_system_restarts_it_and_it_adopts_the_worker() {
    let stage = Stage::new("killed");
    // 20 秒：砍兩次加起回來每次約 1.5 秒，留長是給慢的 CI，免得工人在中間就做完、沒有工人可接。
    let job = stage.open("fake: work 20000");
    let worker = stage.names.unit(job, 1);
    stage.log_to_file();
    let (code, out) = stage.install();
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("另有補充設定"), "{out}");
    assert_eq!(stage.state("UnitFileState"), "enabled-runtime");
    let recorded = stage.wait_recorded(job, 1);
    for round in 1..=2 {
        let before = stage.main_pid();
        // 每次砍之前把重起次數歸零，才看得出這一次是系統起回來的（NRestarts 從 0 變 1）。
        stage.systemctl(&["reset-failed", &stage.unit()]);
        assert_eq!(stage.state("NRestarts"), "0");
        stage.systemctl(&["kill", "--signal=SIGKILL", &stage.unit()]);
        wait_until(
            Duration::from_secs(10),
            "系統把控制程式起回來",
            || {
                let p = stage.show(&["MainPID", "NRestarts", "ActiveState"]);
                let pid: u32 = p["MainPID"].parse().unwrap();
                pid != 0 && pid != before && p["NRestarts"] == "1" && p["ActiveState"] == "active"
            },
        );
        assert_eq!(
            stage.worker_now(&worker),
            Some(recorded),
            "第 {round} 次砍控制程式後工人換了一支"
        );
        wait_until(
            Duration::from_secs(10),
            "起回來那一輪接回工人",
            || stage.printed().matches("接回工人 1 個").count() == round,
        );
    }
    wait_until(Duration::from_secs(40), "工作做完", || {
        stage.status(job) == Status::Done
    });
    let printed = stage.printed();
    println!("服務裡的控制程式印的：\n{printed}");
    assert!(!printed.contains("對不上收掉"), "{printed}");
    let rows = stage.rows(job);
    assert_eq!(rows.len(), 1, "重做了：{rows:?}");
    assert_eq!(rows[0].result.as_deref(), Some("passed"));
    assert!(
        !stage.history_kinds(job).iter().any(|k| k == "worker_lost"),
        "歷史有工人不見了"
    );
    let (code, out) = stage.remove();
    assert_eq!(code, Some(0), "{out}");
}

#[test]
fn scene_2_remove_while_a_worker_runs_leaves_the_worker_alone() {
    let stage = Stage::new("remove");
    let job = stage.open("fake: work 30000");
    let worker = stage.names.unit(job, 1);
    stage.log_to_file();
    let (code, out) = stage.install();
    assert_eq!(code, Some(0), "{out}");
    let recorded = stage.wait_recorded(job, 1);
    let (code, out) = stage.remove();
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("停了、取消開機自己起、刪掉服務檔"), "{out}");
    assert!(out.contains("補充設定") && out.contains("留著"), "{out}");
    assert!(!stage.file().exists(), "服務檔還在");
    let p = stage.show(&["LoadState", "ActiveState"]);
    assert_eq!(p["LoadState"], "not-found", "{p:?}");
    assert_eq!(p["ActiveState"], "inactive", "{p:?}");
    assert_eq!(stage.worker_now(&worker), Some(recorded), "工人被收掉了");
}

#[test]
fn scene_3_reinstall_replaces_ours_and_leaves_anything_else_alone() {
    let stage = Stage::new("reinstall");
    stage.empty_db();
    let (code, out) = stage.install();
    assert_eq!(code, Some(0), "{out}");
    let first = stage.main_pid();
    // 換一個步驟表資料夾再裝：換掉服務檔、控制程式換一支。
    let other_tables = stage.dir.join("tables-2");
    std::fs::create_dir_all(&other_tables).unwrap();
    let (code, out) = stage.install_with(&other_tables, &stage.db);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("換好服務檔"), "{out}");
    let exec = stage.state("ExecStart");
    assert!(
        exec.contains(other_tables.to_str().unwrap()),
        "ExecStart 不是新路徑：{exec}"
    );
    let second = stage.main_pid();
    assert_ne!(second, first, "重裝沒有換一支控制程式");
    // 被手改過一個字、沒有標記：install 與 remove 都不動。
    let ours = std::fs::read_to_string(stage.file()).unwrap();
    let edited = ours.replace("RestartSec=1", "RestartSec=2");
    let (_, body) = ours.split_once('\n').unwrap();
    for (what, text) in [("手改過", edited.as_str()), ("沒標記", body)] {
        std::fs::write(stage.file(), text).unwrap();
        for (verb, (code, out)) in [("install", stage.install()), ("remove", stage.remove())] {
            assert_eq!(code, Some(1), "{what} {verb}：{out}");
            assert!(out.contains("不動它"), "{what} {verb}：{out}");
            assert!(
                out.contains(&format!(
                    "systemctl --user disable --runtime --now {}",
                    stage.name
                )),
                "{what} {verb}：印的指令要帶 --runtime：{out}"
            );
            assert_eq!(
                std::fs::read_to_string(stage.file()).unwrap(),
                text,
                "{what} {verb} 動了檔"
            );
            assert_eq!(
                stage.state("ActiveState"),
                "active",
                "{what} {verb} 停了服務"
            );
            assert_eq!(stage.main_pid(), second, "{what} {verb} 換了控制程式");
        }
    }
    // 資料檔不在：回 2，檔不動。
    let (code, out) = stage.install_with(&other_tables, &stage.dir.join("nope.db"));
    assert_eq!(code, Some(2), "{out}");
    assert!(out.contains("資料檔還不在"), "{out}");
    assert_eq!(std::fs::read_to_string(stage.file()).unwrap(), body);
    // 拿掉沒標記的那份（照它印的兩行自己下），再在另一支握著寫入權時裝：沒起來、說出結束碼 3。
    stage.systemctl(&["disable", "--runtime", "--now", &stage.unit()]);
    std::fs::remove_file(stage.file()).unwrap();
    stage.systemctl(&["daemon-reload"]);
    let writer = stage.writer();
    let (code, out) = stage.install();
    drop(writer);
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains("沒起來：控制程式起來後馬上結束了，結束碼 3（另一支程式正在寫同一個資料檔）"),
        "{out}"
    );
    assert!(stage.file().exists(), "沒起來時服務檔要留著");
}

#[test]
fn scene_4_remove_cleans_up_a_service_that_already_failed() {
    let stage = Stage::new("failed");
    stage.empty_db();
    let writer = stage.writer();
    let (code, out) = stage.install();
    assert_eq!(code, Some(1), "{out}");
    assert_eq!(stage.state("ActiveState"), "failed");
    let (code, out) = stage.remove();
    drop(writer);
    assert_eq!(code, Some(0), "{out}");
    let p = stage.show(&["LoadState", "ActiveState"]);
    assert_eq!(p["LoadState"], "not-found", "{p:?}");
    assert_eq!(p["ActiveState"], "inactive", "{p:?}");
    let failed = Command::new("systemctl")
        .args(["--user", "--failed", "--no-legend", "--plain"])
        .output()
        .unwrap();
    let listed = String::from_utf8_lossy(&failed.stdout);
    assert!(
        !listed.contains(&stage.unit()),
        "還列在失敗的單位裡：{listed}"
    );
}
