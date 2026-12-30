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
//! 叫真的 Claude Code（`--ai claude`，這裡用假扮的 `claude`）：服務檔抄的 PATH 讓服務裡的工人起得到它；
//! 重起、強制砍、換一支新程式重裝之後，開著的新首頁用同一把配對鑰匙照樣是「已配對、按鈕開著」。
//!
//! 停了的通知（`scene_7`）：砍一次由起來的那支說「停過」；換版重起不說停了；砍到系統不再起它，`<名字>.down.service` 說一次。
//!
//! 保護不到：隨機砍很多次（tests/run_kill.rs、tests/run_and_worker_kill.rs、tests/swap_kill.rs）；開機自己起（要真的重開機，只驗 `enable` 之後系統記成開機會起）；
//! Google Chat 那頭（收件端是測試自己開的假的）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod chat_common;
mod claude_fake;
mod engine_common;
mod http_common;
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
use std::sync::Once;
use std::time::Duration;
use store_common::snapshot_of;
use worker_common::scratch;
use worker_common::{ask_system, run_scene, temp_dir, wait_until, wait_until_or};

/// 這支測試裝的服務名字開頭（`Stage::new` 組名字、`stop_orphans` 列服務都用它）。
/// `service_unit.rs` 裝的 `fmsvc-test-args-<編號>` 也是這個開頭，`stop_orphans` 一併收。
const TEST_UNIT_PREFIX: &str = "fmsvc-test-";

/// 每支測試程式第一次建場地時收一次孤兒服務。
static STOP_ORPHANS: Once = Once::new();

/// `--runtime` 那處（重開機就清掉的使用者層服務檔資料夾）。
fn runtime_units() -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").expect("要有 XDG_RUNTIME_DIR");
    Path::new(&runtime).join("systemd/user")
}

/// 收掉一個測試服務：停掉、刪服務檔與補充設定、reload、清失敗狀態；有給工人開頭就強制砍掉那開頭底下的工人。
/// 每一步失敗都不管（本來就可能沒裝、已經停了）。
fn tear_down(unit_name: &str, units_dir: &Path, workers: &Systemd, worker_prefix: Option<&str>) {
    let quiet = |args: &[&str]| {
        let _ = Command::new("systemctl").arg("--user").args(args).output();
    };
    let unit = format!("{unit_name}.service");
    quiet(&["disable", "--runtime", "--now", &unit]);
    // 停了送通知的那份也收：主要那份先停掉，才不會又叫起它。
    let down = foreman::cmd_service::down_name(unit_name);
    quiet(&["stop", &down]);
    for unit in [&unit, &down] {
        let _ = std::fs::remove_file(units_dir.join(unit));
        let _ = std::fs::remove_dir_all(units_dir.join(format!("{unit}.d")));
    }
    quiet(&["daemon-reload"]);
    for unit in [&unit, &down] {
        quiet(&["reset-failed", unit]);
    }
    if let Some(prefix) = worker_prefix
        && let Ok(units) = workers.alive(prefix)
    {
        for u in units {
            let _ = workers.kill(&u);
        }
    }
}

/// 服務名字是 `Stage` 裝的 `fmsvc-test-<工人開頭那 8 個小寫十六進位字>` 時，回它的工人開頭 `foreman-<8 字>-`；
/// 其他（例如 `service_unit.rs` 的 `fmsvc-test-args-<編號>`）沒有工人，回 `None`。
fn worker_prefix_of(unit_name: &str) -> Option<String> {
    unit_name
        .strip_prefix(TEST_UNIT_PREFIX)
        .filter(|h| h.len() == 8 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .map(|h| format!("foreman-{h}-"))
}

/// 收掉「起它的測試程式已經不在」的測試服務。測試程式被整支砍掉時（指令逾時、Ctrl-C、kill）`Stage` 的收尾不會跑，
/// 服務檔寫了「掛了自動重起」，沒人收就一直跑。從服務的啟動指令裡 `/foreman-worker-<編號>-`（場地資料夾的名字）
/// 認出起它的測試程式；認不出編號、或那支程式還在的都不碰。
fn stop_orphans(units_dir: &Path) {
    let Ok(listed) = Command::new("systemctl")
        .args(["--user", "list-units", "--all", "--plain", "--no-legend"])
        .arg(format!("{TEST_UNIT_PREFIX}*"))
        .output()
    else {
        return;
    };
    for line in String::from_utf8_lossy(&listed.stdout).lines() {
        let Some(name) = line
            .split_whitespace()
            .next()
            .and_then(|u| u.strip_suffix(".service"))
        else {
            continue;
        };
        let Ok(shown) = Command::new("systemctl")
            .args(["--user", "show", "-p", "ExecStart", "--value"])
            .arg(format!("{name}.service"))
            .output()
        else {
            continue;
        };
        let Some(owner) = scratch::owner_in(&String::from_utf8_lossy(&shown.stdout)) else {
            continue;
        };
        if scratch::alive(owner) {
            continue;
        }
        let workers = worker_prefix_of(name);
        println!("收掉孤兒服務 {name}（起它的測試程式 {owner} 已不在）");
        tear_down(name, units_dir, &Systemd::default(), workers.as_deref());
    }
}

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
        let units = runtime_units();
        STOP_ORPHANS.call_once(|| stop_orphans(&units));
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
        let stage = Stage {
            dir,
            db,
            names,
            workers: Systemd::default(),
            ctl: Systemctl::default(),
            name: format!("{TEST_UNIT_PREFIX}{hash}"),
            units,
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

    /// 測試自己拿寫入權。
    fn writer(&self) -> Writer {
        Writer::open(&self.db, foreman::cmd_job::clock()).unwrap()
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
            .env("FOREMAN_TEST_INSTALL", "1")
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
        tear_down(
            &self.name,
            &self.units,
            &self.workers,
            Some(&self.names.all_prefix()),
        );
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

#[test]
#[ignore = "只給 scene_5 起子程式用：建一次場地就結束"]
fn helper_build_a_stage() {
    if std::env::var_os("ORPHAN_PROBE").is_none() {
        return;
    }
    let _stage = Stage::new("orphan-probe");
}

/// 收尾時把兩個假服務都收掉（測試失敗也一樣）。
struct Fakes<'a>(&'a Path, [&'a str; 2]);

impl Drop for Fakes<'_> {
    fn drop(&mut self) {
        for name in self.1 {
            tear_down(name, self.0, &Systemd::default(), None);
        }
    }
}

#[test]
fn scene_5_building_a_stage_stops_services_whose_test_program_is_gone() {
    let units = runtime_units();
    // 這支測試程式自己先收過一次：之後同一支程式裡別的場景建場地不會再收，收掉假孤兒的一定是下面那支子程式。
    STOP_ORPHANS.call_once(|| stop_orphans(&units));
    std::fs::create_dir_all(&units).unwrap();
    let mut gone_child = Command::new("true").spawn().unwrap();
    let gone_pid = gone_child.id();
    gone_child.wait().unwrap();
    assert!(!scratch::alive(gone_pid));
    let me = std::process::id();
    let gone = format!("{TEST_UNIT_PREFIX}orphan-{me}-gone");
    let live = format!("{TEST_UNIT_PREFIX}orphan-{me}-live");
    let _fakes = Fakes(&units, [&gone, &live]);
    for (name, owner) in [(&gone, gone_pid), (&live, me)] {
        // 沒有 [Install] 段：`disable --runtime --now` 會印警告但照樣停掉。
        std::fs::write(
            units.join(format!("{name}.service")),
            format!(
                "[Unit]\nDescription=foreman 測試的假孤兒\n[Service]\nExecStart=/bin/sh -c \"exec sleep 600\" /tmp/foreman-worker-{owner}-x\n"
            ),
        )
        .unwrap();
    }
    let ctl = |args: &[&str]| -> String {
        let out = Command::new("systemctl")
            .arg("--user")
            .args(args)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    ctl(&["daemon-reload"]);
    for name in [&gone, &live] {
        ctl(&["start", &format!("{name}.service")]);
        assert_eq!(ctl(&["is-active", &format!("{name}.service")]), "active");
    }
    // 走真的接線：另起一支測試程式，只建一次場地。
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            &scratch::test_name(module_path!(), "helper_build_a_stage"),
            "--nocapture",
        ])
        .env("ORPHAN_PROBE", "1")
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "建場地的子程式沒過：\n{text}");
    assert_ne!(
        ctl(&["is-active", &format!("{gone}.service")]),
        "active",
        "起它的程式已不在的服務要停掉：\n{text}"
    );
    assert!(
        !units.join(format!("{gone}.service")).exists(),
        "停掉的服務檔要刪掉"
    );
    assert_eq!(
        ctl(&["is-active", &format!("{live}.service")]),
        "active",
        "起它的程式還在的服務不能碰：\n{text}"
    );
}

#[test]
fn only_stage_services_have_workers_to_kill() {
    assert_eq!(
        worker_prefix_of("fmsvc-test-37aeee74").as_deref(),
        Some("foreman-37aeee74-")
    );
    assert_eq!(worker_prefix_of("fmsvc-test-args-4143349"), None);
    assert_eq!(worker_prefix_of("fmsvc-test-orphan-1-gone"), None);
    assert_eq!(worker_prefix_of("fmsvc-test-37AEEE74"), None, "大寫");
    assert_eq!(worker_prefix_of("fmsvc-test-37aeee7"), None, "7 個字");
    assert_eq!(worker_prefix_of("fmsvc-test-37aeee741"), None, "9 個字");
    assert_eq!(worker_prefix_of("foreman-37aeee74"), None, "不是測試服務");
}

/// 一個現在沒人用的本機埠（綁一下就放掉）：服務重起後網址要一樣，開著的網頁才接得回同一個地方。
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// 讀新首頁那一包；連不上（控制程式正在重起）回 `None`。
fn try_home(at: std::net::SocketAddr, key: Option<&str>) -> Option<serde_json::Value> {
    std::net::TcpStream::connect(at).ok()?;
    let key = key.map(str::to_string);
    std::panic::catch_unwind(move || http_common::home(at, key.as_deref())).ok()
}

/// 在終端機裡（系統的 `script`）下 `foreman web pair`，回 8 位數的配對碼。測試常在 Claude Code 裡跑：
/// 拿掉那幾個環境變數、給假的 `/proc`（同 `web_pair.rs`）。
fn pair_code(stage: &Stage) -> String {
    let proc_dir = stage.dir.join("proc");
    std::fs::create_dir_all(&proc_dir).unwrap();
    let line = format!(
        "'{}' web pair --db '{}'",
        env!("CARGO_BIN_EXE_foreman"),
        stage.db.display()
    );
    let mut c = Command::new("script");
    c.args(["-qec", &line, "/dev/null"]);
    for v in ["CLAUDECODE", "FOREMAN_JOB", "FOREMAN_RUN"] {
        c.env_remove(v);
    }
    let out = c
        .env("FOREMAN_TEST_PROC", &proc_dir)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).replace('\r', "");
    let digits: String = said
        .split("配對碼：")
        .nth(1)
        .unwrap_or_else(|| panic!("沒拿到配對碼：{said}"))
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    assert_eq!(digits.len(), 8, "{said}");
    digits
}

#[test]
fn scene_6_real_ai_service_reaches_claude_and_keeps_pairing_through_restart_kill_and_new_binary() {
    use claude_fake::{HANDBOOK_WORDS, fake_claude_version, put_handbook, seed_passed};
    use foreman::claude_versions::Paths;
    use foreman::worker::message::{read_order, run_dir};
    let stage = Stage::new("real-ai");
    stage.empty_db();
    // 假扮的 claude 只在裝的當下的 PATH 裡（系統給服務的那串沒有它）；先記成驗過，不跑檢查。
    let bin = stage.dir.join("bin");
    let fake = fake_claude_version(&bin, "good", "2.1.352");
    let copy = seed_passed(&Paths::for_db(&stage.db), &fake, "2.1.352", 1);
    let gate = stage.dir.join("gate");
    std::fs::create_dir_all(&gate).unwrap();
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let port = free_port();
    let at: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    stage.log_to_file();
    // 系統起的控制程式拿不到測試的環境變數：手冊讀假的那份，用補充設定指過去。
    let config = stage.dir.join("config");
    put_handbook(&config);
    let set = format!(
        "[Service]\nEnvironment=\"CLAUDE_CONFIG_DIR={}\"\n",
        config.display()
    );
    std::fs::write(stage.extra().join("config.conf"), set).unwrap();
    // 工作先開（開完放掉寫入權），服務裡的控制程式才拿得到。
    let job = stage.open("做一件事");
    let install = |exe: &Path| {
        let out = Command::new(exe)
            .args([
                "service",
                "install",
                "--runtime",
                "--name",
                &stage.name,
                "--tables",
            ])
            .arg(stage.dir.join("tables"))
            .arg("--db")
            .arg(&stage.db)
            .args([
                "--web-port",
                &port.to_string(),
                "--ai",
                "claude",
                "--ai-path-prepend",
            ])
            .arg(&gate)
            .arg("--outputs")
            .arg(stage.dir.join("outputs"))
            .env("PATH", &path)
            .env("FOREMAN_TEST_INSTALL", "1")
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        println!(
            "service install（{}）→ {:?}\n{text}",
            exe.display(),
            out.status.code()
        );
        assert_eq!(
            out.status.code(),
            Some(0),
            "{text}\n服務印的：\n{}",
            stage.printed()
        );
        assert!(
            text.contains("AI：真的 Claude Code，驗過的 2.1.352"),
            "{text}"
        );
    };
    install(Path::new(env!("CARGO_BIN_EXE_foreman")));
    let unit_text = std::fs::read_to_string(stage.file()).unwrap();
    assert!(
        unit_text
            .lines()
            .any(|l| l == format!("Environment=\"PATH={path}\"")),
        "{unit_text}"
    );
    // 服務裡的工人照服務檔的 PATH 起到驗過的那份 claude。
    let order = run_dir(&runs_dir(&stage.db), job, 1);
    wait_until_or(
        Duration::from_secs(20),
        "服務派工給真的 AI",
        || order.join("order.json").exists(),
        || stage.printed(),
    );
    let sent = read_order(&order).unwrap().unwrap();
    // 補充設定沒生效時會讀到這台真的手冊、照樣派工，所以查假手冊才有的字。
    let asking = sent.asking.expect("准問的派工單要帶全文");
    assert!(asking.contains(HANDBOOK_WORDS), "{asking}");
    let ai = sent.ai;
    assert_eq!(ai.argv, vec![copy.to_string_lossy().into_owned()]);
    assert_eq!(ai.env["PATH"], format!("{}:{path}", gate.display()));

    // 配對一個瀏覽器。
    wait_until(Duration::from_secs(10), "網頁起來", || {
        try_home(at, None).is_some()
    });
    let code = pair_code(&stage);
    let got = http_common::post(at, "/api/pair", None, &serde_json::json!({"code": code})).json();
    assert_eq!(got["ok"], true, "{got}");
    let key = got["key"].as_str().unwrap().to_string();
    let mut boot = http_common::home(at, Some(&key))["boot"].clone();
    let mut check = |what: &str| {
        let mut seen = None;
        wait_until_or(
            Duration::from_secs(20),
            &format!("{what}之後網頁換了一次開機"),
            || {
                seen = try_home(at, Some(&key)).filter(|h| h["boot"] != boot);
                seen.is_some()
            },
            || stage.printed(),
        );
        let h = seen.unwrap();
        assert_eq!(
            (&h["paired"], &h["buttons_open"]),
            (&serde_json::json!(true), &serde_json::json!(true)),
            "{what}之後配對或按鈕不見了"
        );
        boot = h["boot"].clone();
    };
    stage.systemctl(&["restart", &stage.unit()]);
    check("重起");
    stage.systemctl(&["kill", "--signal=SIGKILL", &stage.unit()]);
    check("強制砍");
    // 換一支新程式：複製到別處，用它重裝（服務檔的執行檔換掉、重起）。
    let next = stage.dir.join("next").join("foreman");
    std::fs::create_dir_all(next.parent().unwrap()).unwrap();
    worker_common::exec_file::copy(Path::new(env!("CARGO_BIN_EXE_foreman")), &next);
    install(&next);
    assert!(
        std::fs::read_to_string(stage.file())
            .unwrap()
            .contains(&format!("ExecStart=\"{}\"", next.display())),
        "服務檔沒換成新程式"
    );
    check("換新程式");
}

/// 換版時補 `--gitleaks`（`service add-gitleaks`）：補完的服務檔認得是這裡寫的（之後重裝、拿掉照常）、
/// 跟用同樣參數新裝的一字不差、路徑含空白與 `%` 照跳脫；再補一次不變；手改過的不動。
/// 只呼叫寫服務檔的那段、`daemon-reload` 換成不做事的程式：不碰這台機器真的服務檔。
#[test]
fn add_gitleaks_keeps_the_unit_ours_and_leaves_edited_ones_alone() {
    use foreman::cmd_service::{
        Owned, Places, Unit, add_gitleaks, owned, unit_text, with_gitleaks,
    };
    let dir = temp_dir("add-gitleaks");
    let gitleaks = dir.join("my tools %1/gitleaks");
    std::fs::create_dir_all(gitleaks.parent().unwrap()).unwrap();
    worker_common::exec_file::write(&gitleaks, "#!/bin/sh\nexit 0\n");
    let p = gitleaks.to_str().unwrap();
    let base = Unit::new(
        Path::new("/opt/run foreman/bin/foreman"),
        Path::new("/d/out.log"),
        Path::new("/d/tables"),
        Path::new("/d/foreman.db"),
    )
    .unwrap();
    let old = unit_text(&Unit {
        github: Some("gh".to_string()),
        ..base.clone()
    });
    let new = with_gitleaks(&old, p).unwrap().expect("該補上");
    assert_eq!(owned(&new), Owned::Ours, "{new}");
    assert_eq!(
        new,
        unit_text(&Unit {
            github: Some("gh".to_string()),
            gitleaks: Some(p.to_string()),
            ..base
        }),
        "跟新裝的不一樣"
    );
    assert!(
        new.contains("run --gitleaks \"") && new.contains("%%1"),
        "{new}"
    );
    assert_eq!(with_gitleaks(&new, p).unwrap(), None, "再補一次該不變");

    // 整支指令：寫在設定資料夾那處。
    let units = dir.join("config/systemd/user");
    std::fs::create_dir_all(&units).unwrap();
    let places = Places {
        runtime: None,
        config: Some(dir.join("config/systemd/user")),
        home: Some(dir.join("home")),
        path: None,
    };
    let sys = Systemctl::with_program("true");
    let file = units.join("fmsvc-x.service");
    std::fs::write(&file, &old).unwrap();
    assert_eq!(add_gitleaks("fmsvc-x", false, &gitleaks, &places, &sys), 0);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), new);
    assert_eq!(add_gitleaks("fmsvc-x", false, &gitleaks, &places, &sys), 0);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), new, "第二次動了");
    // 手改過：不動、回 1。
    let edited = old.replace("RestartSec=1", "RestartSec=5");
    std::fs::write(&file, &edited).unwrap();
    assert_eq!(add_gitleaks("fmsvc-x", false, &gitleaks, &places, &sys), 1);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), edited);
    // 找不到 gitleaks：不動、回 2。
    std::fs::write(&file, &old).unwrap();
    assert_eq!(
        add_gitleaks("fmsvc-x", false, &dir.join("nope"), &places, &sys),
        2
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), old);
}

/// `--backups` 補進服務檔（`service add-backups`）：跟用同樣參數重裝的一字不差（有沒有 `--gitleaks` 都是、先補哪個都是）、
/// 再補一次不變、不一樣就換掉並回舊的；值裡夾著 ` --backups "`、空白、`%`、`$`、反斜線也讀得回來；手改過的不動。
#[test]
fn add_backups_matches_a_fresh_install_and_replaces_the_old_place() {
    use foreman::cmd_service::{
        Owned, Places, Unit, add_backups, owned, unit_text, with_backups, with_gitleaks,
    };
    let base = Unit::new(
        Path::new("/opt/run foreman/bin/foreman"),
        Path::new("/d/out.log"),
        Path::new("/d/tables"),
        Path::new("/d/foreman.db"),
    )
    .unwrap();
    let unit = |backups: Option<&str>, gitleaks: Option<&str>| {
        unit_text(&Unit {
            backups: backups.map(String::from),
            gitleaks: gitleaks.map(String::from),
            ..base.clone()
        })
    };
    let odd = r#"/a b/%h $X/x --backups "y" --gitleaks z\"#;
    for path in ["/disk/backups", odd] {
        for g in [None, Some("/t/gitleaks")] {
            let (new, old) = with_backups(&unit(None, g), path).unwrap().unwrap();
            assert_eq!((new.as_str(), old), (unit(Some(path), g).as_str(), None));
            assert_eq!(owned(&new), Owned::Ours);
            assert_eq!(with_backups(&new, path).unwrap(), None, "再補一次該不變");
            let (moved, old) = with_backups(&new, "/new").unwrap().unwrap();
            assert_eq!(moved, unit(Some("/new"), g));
            assert_eq!(old.as_deref(), Some(path), "舊的讀錯");
        }
        let both = with_gitleaks(&unit(Some(path), None), "/t/gitleaks").unwrap();
        assert_eq!(both, Some(unit(Some(path), Some("/t/gitleaks"))));
    }

    let dir = temp_dir("add-backups");
    let units = dir.join("config/systemd/user");
    std::fs::create_dir_all(&units).unwrap();
    let places = Places {
        runtime: None,
        config: Some(units.clone()),
        home: Some(dir.join("home")),
        path: None,
    };
    let sys = Systemctl::with_program("true");
    let file = units.join("fmsvc-x.service");
    let add = |to: &str| add_backups("fmsvc-x", false, Path::new(to), &places, &sys);
    let now = || std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, unit(None, None)).unwrap();
    // 放備份的硬碟現在不在也收。
    for (to, code, want) in [
        ("/disk/backups", 0, "/disk/backups"),
        ("/disk/backups", 0, "/disk/backups"),
        ("/new", 0, "/new"),
        ("backups", 2, "/new"),
    ] {
        assert_eq!(add(to), code, "{to}");
        assert_eq!(now(), unit(Some(want), None), "{to}");
    }
    let edited = unit(None, None).replace("RestartSec=1", "RestartSec=5");
    std::fs::write(&file, &edited).unwrap();
    assert_eq!(add("/disk/backups"), 1);
    assert_eq!(now(), edited, "手改過的被動了");
}

/// `--digest`、`--cswap`、`--board` 補進服務檔（`service add-digest`、`add-cswap`、`add-board`）：五種參數不管先補哪個，都跟用同樣參數重裝的一字不差；
/// 再補一次不變、不一樣就換掉並回舊的；手改過的不動。
#[test]
fn add_digest_matches_a_fresh_install_whichever_comes_first() {
    use foreman::cmd_service::{
        Owned, Places, Unit, add_board, add_cswap, add_digest, owned, unit_text, with_backups,
        with_board, with_cswap, with_digest, with_gitleaks,
    };
    let base = Unit::new(
        Path::new("/opt/run foreman/bin/foreman"),
        Path::new("/d/out.log"),
        Path::new("/d/tables"),
        Path::new("/d/foreman.db"),
    )
    .unwrap();
    // 值裡夾著別的旗標、空白、`%`、`$`、反斜線：不能認錯段落。
    let odd =
        |flag: &str| format!(r#"/a b/%h $X/x --digest "y" --gitleaks "z" --backups "w" {flag}\"#);
    let (b, g) = (odd("b"), odd("g"));
    // 每日整理、cswap、舊看板那三格不夾 ` --gitleaks `：`with_gitleaks` 看到這幾個字就當成補過了，真的路徑不會有。
    let d = r#"/a b/%h $X/x --digest "y" --backups "w"\"#.to_string();
    let c = r#"/a b/%h $X/x --cswap "y" --digest "z"\"#.to_string();
    let o = r#"/a b/%h $X/x --board "y" --cswap "z"\"#.to_string();
    let with_o = |has: [bool; 5], digest: &str, cswap: &str, board: &str| {
        unit_text(&Unit {
            backups: has[0].then(|| b.clone()),
            gitleaks: has[1].then(|| g.clone()),
            digest: has[2].then(|| digest.to_string()),
            cswap: has[3].then(|| cswap.to_string()),
            board: has[4].then(|| board.to_string()),
            ..base.clone()
        })
    };
    let unit = |has: [bool; 5], digest: &str, cswap: &str| with_o(has, digest, cswap, &o);
    // 五個旗標的每一種先後。
    let orders = (0..3125)
        .map(|n| [n % 5, n / 5 % 5, n / 25 % 5, n / 125 % 5, n / 625])
        .filter(|o| (0..5).all(|w| o.contains(&w)));
    let mut tried = 0;
    for order in orders {
        tried += 1;
        let mut has = [false; 5];
        let mut text = unit(has, &d, &c);
        for which in order {
            text = match which {
                0 => with_backups(&text, &b).unwrap().unwrap().0,
                1 => with_gitleaks(&text, &g).unwrap().unwrap(),
                2 => with_digest(&text, &d).unwrap().unwrap().0,
                3 => with_cswap(&text, &c).unwrap().unwrap().0,
                _ => with_board(&text, &o).unwrap().unwrap().0,
            };
            has[which] = true;
            assert_eq!(text, unit(has, &d, &c), "照 {order:?} 補到 {which}");
        }
        assert_eq!(owned(&text), Owned::Ours);
        assert_eq!(with_digest(&text, &d).unwrap(), None, "再補一次該不變");
        assert_eq!(with_cswap(&text, &c).unwrap(), None, "再補一次該不變");
        assert_eq!(with_board(&text, &o).unwrap(), None, "再補一次該不變");
        let (moved, old) = with_board(&text, "/new").unwrap().unwrap();
        assert_eq!((moved, old), (with_o(has, &d, &c, "/new"), Some(o.clone())));
        let (moved, old) = with_digest(&text, "/new").unwrap().unwrap();
        assert_eq!((moved, old), (unit(has, "/new", &c), Some(d.clone())));
        let (moved, old) = with_cswap(&text, "/new").unwrap().unwrap();
        assert_eq!((moved, old), (unit(has, &d, "/new"), Some(c.clone())));
    }
    assert_eq!(tried, 120);

    let dir = temp_dir("add-digest");
    let units = dir.join("config/systemd/user");
    std::fs::create_dir_all(&units).unwrap();
    let places = Places {
        runtime: None,
        config: Some(units.clone()),
        home: Some(dir.join("home")),
        path: None,
    };
    let sys = Systemctl::with_program("true");
    let file = units.join("fmsvc-x.service");
    let add = |to: &str| add_digest("fmsvc-x", false, Path::new(to), &places, &sys);
    let now = || std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, unit([false; 5], "", "")).unwrap();
    // 資料夾現在不在也收：首頁會自己寫找不到。
    for (to, code, want) in [
        ("/days", 0, "/days"),
        ("/new", 0, "/new"),
        ("days", 2, "/new"),
    ] {
        assert_eq!(add(to), code, "{to}");
        assert_eq!(
            now(),
            unit([false, false, true, false, false], want, ""),
            "{to}"
        );
    }
    // cswap 要是能執行的檔才寫：不在、不能執行、相對路徑都不動。
    let (ok, plain) = (dir.join("cswap"), dir.join("plain"));
    worker_common::exec_file::write(&ok, "#!/bin/sh\nexit 0\n");
    std::fs::write(&plain, "").unwrap();
    let add_c = |to: &Path| add_cswap("fmsvc-x", false, to, &places, &sys);
    let before = now();
    for bad in [dir.join("nope"), plain, dir.clone(), "cswap".into()] {
        assert_eq!(add_c(&bad), 2, "{}", bad.display());
        assert_eq!(now(), before, "{}", bad.display());
    }
    assert_eq!(add_c(&ok), 0);
    let with_both = unit(
        [false, false, true, true, false],
        "/new",
        ok.to_str().unwrap(),
    );
    assert_eq!(now(), with_both);
    // 舊看板的資料夾裡要有鎖檔才寫：指錯的話編號會一直空著。
    let board = dir.join("board");
    std::fs::create_dir(&board).unwrap();
    let add_b = |to: &Path| add_board("fmsvc-x", false, to, &places, &sys);
    for bad in [&board, Path::new("board")] {
        assert_eq!(add_b(bad), 2, "{}", bad.display());
        assert_eq!(now(), with_both, "{}", bad.display());
    }
    std::fs::write(board.join(".board.lock"), "").unwrap();
    assert_eq!(add_b(&board), 0);
    let (c_now, b_now) = (ok.to_str().unwrap(), board.to_str().unwrap());
    let with_all = with_o([false, false, true, true, true], "/new", c_now, b_now);
    assert_eq!(now(), with_all);
    let edited = now().replace("RestartSec=1", "RestartSec=5");
    std::fs::write(&file, &edited).unwrap();
    assert_eq!(add("/days"), 1);
    assert_eq!(add_b(&board), 1);
    assert_eq!(add_c(&ok), 1);
    assert_eq!(now(), edited, "手改過的被動了");
}

/// 停了的通知補進已經裝好的服務（`service add-down-notice`）：兩份都跟用同樣參數重裝的一字不差；
/// 少一份補那份、只補了送通知那份也重新載入、都對就什麼都不做；哪一份被手改過都不動。
#[test]
fn add_down_notice_matches_a_fresh_install_and_mends_either_half() {
    use foreman::cmd_service::{Places, Unit, add_down_notice, unit_text, with_down_notice};
    // 資料檔、步驟表的路徑夾著別的參數的樣子：認得出哪一段才是資料檔。
    let unit = Unit {
        name: "fmsvc-x".to_string(),
        backups: Some(r#"/b/x" --db "/no"#.to_string()),
        ..Unit::new(
            Path::new("/opt/run foreman/bin/foreman"),
            Path::new("/d/out.log"),
            Path::new(r#"/d/ta --db "bles"#),
            Path::new("/d/%h $X/foreman.db"),
        )
        .unwrap()
    };
    let new = unit_text(&unit);
    assert_eq!(with_down_notice(&new, "fmsvc-x").unwrap(), None);
    // 舊版寫的：少那兩行，指紋照內容重算。
    let old = without_down_notice(&new);

    let dir = temp_dir("add-down-notice");
    let units = dir.join("config/systemd/user");
    std::fs::create_dir_all(&units).unwrap();
    let places = Places {
        runtime: None,
        config: Some(units.clone()),
        home: Some(dir.join("home")),
        path: None,
    };
    let called = dir.join("called");
    let fake = dir.join("systemctl");
    worker_common::exec_file::write(
        &fake,
        &format!("#!/bin/sh\necho \"$*\" >> '{}'\n", called.display()),
    );
    let sys = Systemctl::with_program(&fake);
    let (main, down) = (
        units.join("fmsvc-x.service"),
        units.join("fmsvc-x.down.service"),
    );
    // 回（結束碼, 有沒有重新載入）。
    let add = || {
        let _ = std::fs::remove_file(&called);
        let code = add_down_notice("fmsvc-x", false, &places, &sys);
        let calls = std::fs::read_to_string(&called).unwrap_or_default();
        (code, calls.contains("daemon-reload"))
    };
    let read = |file: &Path| std::fs::read_to_string(file).unwrap();
    std::fs::write(&main, &old).unwrap();
    assert_eq!(add(), (0, true));
    assert_eq!(read(&main), new);
    let notice = read(&down);
    assert!(
        notice.contains(
            "\nExecStart=\"/opt/run foreman/bin/foreman\" notify down --db \"/d/%%h $$X/foreman.db\" --name fmsvc-x\n"
        ),
        "{notice}"
    );
    assert_eq!(add(), (0, false), "都對了還動");
    std::fs::remove_file(&down).unwrap();
    assert_eq!(add(), (0, true), "只補送通知那份也要重新載入");
    assert_eq!((read(&main), read(&down)), (new.clone(), notice.clone()));

    let edited = notice.replace("Type=oneshot", "Type=exec");
    std::fs::write(&down, &edited).unwrap();
    std::fs::write(&main, &old).unwrap();
    assert_eq!(add(), (1, false), "送通知那份被手改過");
    assert_eq!((read(&main), read(&down)), (old.clone(), edited));
    let edited = old.replace("RestartSec=1", "RestartSec=5");
    std::fs::remove_file(&down).unwrap();
    std::fs::write(&main, &edited).unwrap();
    assert_eq!(add(), (1, false), "主要那份被手改過");
    assert_eq!(read(&main), edited);
    assert!(!down.exists());
}

/// 上一版寫的服務檔：沒有停了送通知的那兩行，標記是那份內容自己的指紋。
fn without_down_notice(new: &str) -> String {
    let (mark, body) = new.split_once('\n').unwrap();
    let old: String = body
        .lines()
        .filter(|l| !l.starts_with("OnFailure=") && *l != "RestartMode=direct")
        .map(|l| format!("{l}\n"))
        .collect();
    let print = |text: &str| foreman_core::snapshot::fingerprint(text.as_bytes())[..16].to_string();
    assert!(mark.contains(&print(body)), "{mark}");
    format!("{}\n{old}", mark.replace(&print(body), &print(&old)))
}

#[test]
fn scene_7_only_a_service_that_stays_down_is_reported_as_down() {
    const DOWN: &str = "foreman 停了，不會自己起來";
    let stage = Stage::new("notice");
    stage.empty_db();
    let chat = chat_common::Chat::open();
    std::fs::write(
        stage.dir.join("foreman.db-chat-webhook"),
        chat.url("A", "t"),
    )
    .unwrap();
    stage.log_to_file();
    let down = foreman::cmd_service::down_name(&stage.name);
    let extra = |unit: &str, text: &str| {
        let dir = stage.units.join(format!("{unit}.d"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("test.conf"), text).unwrap();
    };
    // 停下時先卡住 5 秒、系統只等 1 秒：演「重起時舊的那支逾時」。
    extra(
        &stage.unit(),
        "[Service]\nEnvironment=FOREMAN_TEST_NOTIFY_SPEED=300\nExecStop=/bin/sleep 5\nTimeoutStopSec=1\n",
    );
    extra(
        &down,
        &format!(
            "[Service]\nEnvironment=FOREMAN_TEST_NOTIFY_SPEED=5\nStandardError=append:{}\n",
            stage.out_path().display()
        ),
    );
    let (code, out) = stage.install();
    assert_eq!(code, Some(0), "{out}");
    chat.wait(1, "接好了");
    let count = |text: &str| chat.got().iter().filter(|t| t.contains(text)).count();
    let all = || format!("{:#?}\n{}", chat.got(), stage.printed());
    // 送通知那份叫起過幾次看它的編號：沒叫過是空的。
    let called = || {
        let p = stage.ctl.show(&down, &["InvocationID"]).unwrap();
        p["InvocationID"].clone()
    };
    let kill = || {
        let before = stage.main_pid();
        stage.systemctl(&["kill", "--signal=SIGKILL", &stage.unit()]);
        let mut state = String::new();
        wait_until(Duration::from_secs(15), "砍掉之後的下一步", || {
            let p = stage.show(&["MainPID", "ActiveState"]);
            state = p["ActiveState"].clone();
            let pid: u32 = p["MainPID"].parse().unwrap();
            state == "failed" || (state == "active" && pid != 0 && pid != before)
        });
        state
    };

    // 當掉一次、系統起回來：起來的那支自己說「停過」，不叫送通知那份。
    stage.systemctl(&["reset-failed", &stage.unit()]);
    assert_eq!(kill(), "active");
    chat_common::until("停過那則", || count("foreman 停過，大約 ") == 1, all);
    assert_eq!(called(), "", "當掉一次就叫了送「停了」的那份");

    // 重起時舊的逾時：系統叫了送通知那份，但新的已經在跑，不說停了。
    stage.systemctl(&["reset-failed", &stage.unit()]);
    stage.systemctl(&["restart", &stage.unit()]);
    let gone = || stage.ctl.show(&down, &["ActiveState"]).unwrap()["ActiveState"] == "inactive";
    wait_until(Duration::from_secs(30), "送通知那份跑完", || {
        !called().is_empty() && gone()
    });
    assert_eq!(stage.state("ActiveState"), "active");
    assert_eq!(count(DOWN), 0, "{}", all());

    // 一直砍到系統不再起它：說一次。
    stage.systemctl(&["reset-failed", &stage.unit()]);
    let kills = (1..=10).find(|_| kill() == "failed");
    assert!(kills.is_some(), "砍了十次系統還在起它");
    chat_common::until("停了那則", || count(DOWN) == 1, all);
    wait_until(Duration::from_secs(30), "送通知那份跑完", gone);
    assert_eq!(count(DOWN), 1, "{}", all());

    // 送通知那份被手改過：重裝不動它；改回來，移除時兩份都拿掉。
    let file = stage.units.join(&down);
    let ours = std::fs::read_to_string(&file).unwrap();
    let edited = ours.replace("Type=oneshot", "Type=exec");
    std::fs::write(&file, &edited).unwrap();
    let (code, out) = stage.install();
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("不動它"), "{out}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), edited);
    std::fs::write(&file, &ours).unwrap();
    let (code, out) = stage.remove();
    assert_eq!(code, Some(0), "{out}");
    assert!(!file.exists() && !stage.file().exists(), "{out}");
}
