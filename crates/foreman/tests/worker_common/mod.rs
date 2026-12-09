//! 工人那兩支測試共用的小工具：暫存資料夾、派工單、起工人（有時限）、等檔出現。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use foreman::worker::message::{Launch, Order, write_order};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 測試用的回報間隔。
pub const BEAT_MS: u64 = 50;

/// 起工人時最多等多久；超過就砍掉工人、這列失敗（改壞時不會讓 CI 卡滿 15 分鐘）。
pub const WORKER_LIMIT: Duration = Duration::from_secs(10);

/// 這支測試自己的空資料夾（帶程序編號與名字，跑之前先清空；跑完不刪，留著給失敗時查）。
pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("foreman-worker-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 假 AI 的啟動指令。
pub fn fake_ai() -> Vec<String> {
    vec![
        env!("CARGO_BIN_EXE_foreman").to_string(),
        "fake-ai".to_string(),
    ]
}

/// 一段 `sh` 當 AI。工作資料夾就是執行資料夾，記號檔寫相對路徑就落在裡面。
pub fn sh(script: &str) -> Vec<String> {
    vec!["/bin/sh".to_string(), "-c".to_string(), script.to_string()]
}

/// 一份派工單：第 7 件工作、執行編號 2。
pub fn order(prompt: &str, argv: Vec<String>) -> Order {
    Order {
        format: 1,
        job: 7,
        run: 2,
        step: 1,
        step_name: "審查".to_string(),
        entry: 1,
        prompt: prompt.to_string(),
        feedback: Vec::new(),
        model: None,
        conversation: None,
        beat_every_ms: BEAT_MS,
        ai: Launch { argv },
    }
}

/// 放好派工單的執行資料夾。
pub fn prepared(name: &str, order: &Order) -> PathBuf {
    let dir = temp_dir(name).join("j7-r2");
    write_order(&dir, order).unwrap();
    dir
}

/// 工人跑完的樣子。
pub struct Ran {
    /// 工人的結束碼；被訊號砍掉是 `None`。
    pub code: Option<i32>,
    pub stderr: String,
    pub took: Duration,
}

/// 起工人，等它結束（最多 `WORKER_LIMIT`，超過就砍掉並讓這列失敗）。
pub fn run_worker(dir: &Path) -> Ran {
    let child = start_worker(dir);
    wait_worker(child, dir)
}

/// 只起工人、不等。
pub fn start_worker(dir: &Path) -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_foreman"))
        .arg("worker")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

pub fn wait_worker(mut child: std::process::Child, dir: &Path) -> Ran {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let mut stderr = String::new();
            std::io::Read::read_to_string(child.stderr.as_mut().unwrap(), &mut stderr).unwrap();
            return Ran {
                code: status.code(),
                stderr,
                took: started.elapsed(),
            };
        }
        if started.elapsed() > WORKER_LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            panic!("工人 {WORKER_LIMIT:?} 內沒結束：{}", dir.display());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// 等一個檔出現（最多 5 秒），回它的內容。
pub fn wait_file(path: &Path) -> String {
    let started = Instant::now();
    loop {
        if let Ok(text) = std::fs::read_to_string(path) {
            if !text.is_empty() {
                return text;
            }
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "等不到 {}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// 對一個程序送 SIGTERM（不為了測試加套件，叫系統的 kill）。
pub fn sigterm(pid: &str) {
    let ok = Command::new("kill")
        .args(["-TERM", pid.trim()])
        .status()
        .unwrap()
        .success();
    assert!(ok, "送不出 SIGTERM 給 {pid}");
}
