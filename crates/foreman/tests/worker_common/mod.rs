//! 工人那幾支測試共用的小工具：暫存資料夾、派工單、起工人（有時限）、等檔出現、等條件成立。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use foreman::worker::message::{Launch, Order, write_order};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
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

/// 一段 `sh` 當 AI。派工單沒寫 `cwd` 時工作資料夾就是執行資料夾，記號檔寫相對路徑就落在裡面。
/// 工人會在指令後面接對話編號的兩個參數，`sh -c` 把它們當成 `$0`、`$1`，不影響腳本。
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
        ai: Launch {
            argv,
            ..Launch::default()
        },
        opened_at: None,
        interrupted: false,
        wait_after_result_ms: None,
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

/// 起工人，等它結束（從起的那一刻算最多 `WORKER_LIMIT`，超過就整組砍掉並讓這列失敗）。
pub fn run_worker(dir: &Path) -> Ran {
    start_worker(dir).wait()
}

/// 一個在跑的工人。自己一個程序群組：逾時時連它起的 AI、孫程序一起砍，失敗的列不會留下孤兒。
pub struct Worker {
    child: Child,
    dir: PathBuf,
    started: Instant,
}

/// 只起工人、不等。
pub fn start_worker(dir: &Path) -> Worker {
    start_worker_env(dir, &[])
}

/// 只起工人、不等；工人的環境多 `env` 這幾個變數（AI 會繼承）。
pub fn start_worker_env(dir: &Path, env: &[(&str, &str)]) -> Worker {
    let child = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .arg("worker")
        .arg(dir)
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .unwrap();
    Worker {
        child,
        dir: dir.to_path_buf(),
        started: Instant::now(),
    }
}

impl Worker {
    /// 工人結束了沒；從起的那一刻算超過 `WORKER_LIMIT` 就整組砍掉並讓這列失敗。
    pub fn exited(&mut self) -> bool {
        if self.child.try_wait().unwrap().is_some() {
            return true;
        }
        if self.started.elapsed() > WORKER_LIMIT {
            // 整組砍掉交給 Drop（panic 時也會跑）。
            panic!("工人 {WORKER_LIMIT:?} 內沒結束：{}", self.dir.display());
        }
        false
    }

    /// 工人連它起的 AI 整組強制砍掉（學系統收整個單位），回它跑完的樣子。
    pub fn kill_group(self) -> Ran {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{}", self.child.id())])
            .status();
        self.wait()
    }

    /// 等工人結束，回它跑完的樣子。
    pub fn wait(mut self) -> Ran {
        while !self.exited() {
            std::thread::sleep(Duration::from_millis(10));
        }
        let status = self.child.wait().unwrap();
        let mut stderr = String::new();
        std::io::Read::read_to_string(self.child.stderr.as_mut().unwrap(), &mut stderr).unwrap();
        Ran {
            code: status.code(),
            stderr,
            took: self.started.elapsed(),
        }
    }
}

/// 測試在任何地方失敗（逾時、等不到檔）時，還沒結束的工人連它起的 AI、孫程序整組砍掉，不留孤兒。
/// 工人已經結束（被收過）的不動：那時程序群組編號可能已經被別的程序拿去用。
impl Drop for Worker {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            // 程序群組編號就是工人的程序編號；負號代表整組。
            let _ = Command::new("kill")
                .args(["-KILL", "--", &format!("-{}", self.child.id())])
                .status();
            let _ = self.child.wait();
        }
    }
}

/// 等一個檔出現（最多 5 秒），回它的內容。
pub fn wait_file(path: &Path) -> String {
    let started = Instant::now();
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && !text.is_empty()
        {
            return text;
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

/// 每 50 毫秒看一次 `check`，成立就回來；`limit` 內都不成立就讓這列失敗，訊息寫等的是什麼。
pub fn wait_until(limit: Duration, what: &str, mut check: impl FnMut() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(started.elapsed() < limit, "等了 {limit:?} 還沒等到：{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}
