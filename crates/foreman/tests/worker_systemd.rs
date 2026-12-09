//! 真的交給系統（使用者層 systemd）起、收、強制砍工人：名字跟系統列出來的一字不差、同名不起第二個、
//! 做完的工人列不出來、收或砍不存在的回成功。
//!
//! 邊界：系統、工人程式、檔、訊號、時間都是真的；AI 是假 AI（`foreman fake-ai`）。
//! 每支測試自己一個暫存根目錄、自己的名字開頭，彼此不撞名；結束時（失敗也一樣）把這個開頭底下的全部強制砍掉。
//! 要能用 `systemctl --user`：本機登入就有；GitHub 上由 CI 的「打開使用者層 systemd」那步打開。
//! 保護不到：AI 自己用 `systemd-run --user` 另開、跑到工人外面的程序（不在工人的服務裡，收不到）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::worker::message::RESULT_FILE;
use foreman::worker::name::Names;
use foreman::worker::service::{Services, Started, Systemd, WorkerCommand};
use std::path::PathBuf;
use std::time::Duration;
use worker_common::{fake_ai, order, prepared, wait_until};

/// 一支測試的現場：自己的根目錄、名字、系統。結束時把自己開頭底下的全部強制砍掉。
struct Scene {
    names: Names,
    sys: Systemd,
    /// 工作 7、執行編號 2 的執行資料夾（`worker_common::prepared` 固定這兩個號碼）。
    run_dir: PathBuf,
}

impl Scene {
    /// 放好派工單（題目是 `prompt`、AI 是 `ai`）的現場。
    fn new(name: &str, prompt: &str, ai: Vec<String>) -> Scene {
        let run_dir = prepared(&format!("systemd-{name}"), &order(prompt, ai));
        let names = Names::new(run_dir.parent().unwrap()).unwrap();
        Scene {
            names,
            sys: Systemd::default(),
            run_dir,
        }
    }

    fn unit(&self) -> String {
        self.names.unit(7, 2)
    }

    /// 工人的指令：執行檔與資料夾都是絕對路徑（系統起的服務工作資料夾在家目錄）。
    fn worker(&self) -> WorkerCommand {
        WorkerCommand {
            argv: vec![
                env!("CARGO_BIN_EXE_foreman").into(),
                "worker".into(),
                self.run_dir.clone().into(),
            ],
            env: Vec::new(),
        }
    }

    fn start(&self) -> Started {
        self.sys.start(&self.unit(), &self.worker()).unwrap()
    }

    fn listed(&self) -> bool {
        self.sys
            .alive(&self.names.all_prefix())
            .unwrap()
            .contains(&self.unit())
    }

    /// 等到列得到（剛起的服務要一下子才列得出來）。
    fn wait_listed(&self) {
        wait_until(Duration::from_secs(5), "工人列得到", || self.listed());
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        if let Ok(names) = self.sys.alive(&self.names.all_prefix()) {
            for unit in names {
                let _ = self.sys.kill(&unit);
            }
        }
    }
}

/// 工人主程序的程序編號（服務不在時是 0）。
fn main_pid(unit: &str) -> u32 {
    let out = std::process::Command::new("systemctl")
        .args(["--user", "show", "-p", "MainPID", "--value", unit])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

fn signal(sig: &str, pid: u32) {
    let ok = std::process::Command::new("kill")
        .args([sig, &pid.to_string()])
        .status()
        .unwrap()
        .success();
    assert!(ok, "送不出 {sig} 給 {pid}");
}

#[test]
fn started_unit_is_listed_by_exactly_its_name_and_not_started_twice() {
    // 做 60 秒，不然工人一下就做完、列的時候已經不在。
    let scene = Scene::new("listed", "fake: work 60000", fake_ai());
    assert_eq!(scene.start(), Started::Started);
    scene.wait_listed();
    // 跟組出來的名字一字不差（含 .service）：上面 contains 比的就是整個字串。
    let mine = scene.sys.alive(&scene.names.job_prefix(7)).unwrap();
    assert_eq!(mine, [scene.unit()]);
    // 同名起第二次：不起第二個。
    assert_eq!(scene.start(), Started::AlreadyThere);
    assert_eq!(scene.sys.alive(&scene.names.all_prefix()).unwrap().len(), 1);
}

#[test]
fn finished_worker_is_not_listed() {
    let scene = Scene::new("finished", "fake: result passed", fake_ai());
    assert_eq!(scene.start(), Started::Started);
    let result = scene.run_dir.join(RESULT_FILE);
    wait_until(Duration::from_secs(5), "結果檔出現", || {
        result.exists()
    });
    wait_until(Duration::from_secs(2), "做完的工人列不到", || {
        !scene.listed()
    });
    // 同名的不在了，同一個名字再起得來（--collect 不留下失敗的單位佔名字）。
    assert_eq!(scene.start(), Started::Started);
}

#[test]
fn stop_and_kill_of_missing_unit_succeed() {
    let scene = Scene::new("missing", "fake: work 60000", fake_ai());
    scene.sys.stop(&scene.unit()).unwrap();
    scene.sys.kill(&scene.unit()).unwrap();
    assert!(!scene.listed());
}

#[test]
fn stopped_frozen_worker_goes_away() {
    let scene = Scene::new("frozen", "fake: work 60000", fake_ai());
    scene.start();
    scene.wait_listed();
    signal("-STOP", main_pid(&scene.unit()));
    scene.sys.stop(&scene.unit()).unwrap();
    wait_until(Duration::from_secs(2), "凍住的工人收掉", || {
        !scene.listed()
    });
}
