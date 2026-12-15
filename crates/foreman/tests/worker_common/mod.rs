//! 工人那幾支測試共用的小工具：暫存資料夾、派工單、起工人（有時限）、等檔出現、等條件成立；
//! 真的砍的那幾支（`run_kill`、`worker_kill`、`run_restart`、`run_and_worker_kill`、`swap_kill`；後兩支的砍法另在 `kill_common`）共用的亂數、
//! 起好的 `foreman run`、對整個單位送訊號、三格 AI 表與照題目開工作。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use foreman::store::{By, Millis, NewJob, Opening};
use foreman::worker::message::{CollectKind, Launch, Order, write_order};
use foreman_core::snapshot::freeze;
use foreman_core::table::FileError;
use std::collections::BTreeMap;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// 測試用的回報間隔。
pub const BEAT_MS: u64 = 50;

/// 起工人時最多等多久；超過就砍掉工人、這列失敗（改壞時不會讓 CI 卡滿 15 分鐘）。
pub const WORKER_LIMIT: Duration = Duration::from_secs(10);

/// 寫一支 sh 腳本（`body` 前面自動加開頭行與 `--warm` 就結束那行），先反覆用 `--warm` 執行到起得來才回。
/// 剛寫好的檔，同一支測試程式裡別的測試開子程序那一瞬間會暫時帶著它的寫入端，這時執行回「檔案忙碌」、
/// 腳本根本沒跑到。讀版本號、數重試次數的測試要驗的是程式本身怎麼處理，所以先把這種起不來排除在外。
/// 每 20 毫秒試一次、最多 2 秒：子程序換成別的程式只要幾毫秒，2 秒是留百倍餘裕；真的到 2 秒還起不來
/// 就不是這種暫時的忙碌，直接讓測試紅，不要調大。
pub fn ready_script(path: &Path, body: &str) {
    std::fs::write(
        path,
        format!("#!/bin/sh\n[ \"$1\" = --warm ] && exit 0\n{body}"),
    )
    .unwrap();
    std::fs::set_permissions(
        path,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .unwrap();
    for _ in 0..100 {
        if Command::new(path).arg("--warm").status().is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("{} 2 秒內都起不來", path.display());
}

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
        account_limit_ms: None,
        collect: CollectKind::Off,
        check_files: false,
        retried: false,
        criteria: None,
        gives_criteria: false,
        checks_criteria: false,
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

/// 三格 AI。
pub const AI3: &str = r#"title = "三格 AI"
name = "ai3"
format = 1

[[step]]
id = "a"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "b"
kind = "ai"
prompt = "p/b.md"

[[step]]
id = "c"
kind = "ai"
prompt = "p/c.md"
"#;

/// 一件按過開始的工作；`prompts` 是每個題目檔的內容。`not_before` 有給就到那時才開始（巡查自己送開始）。
pub fn job(
    table: &str,
    prompts: &[(&str, &str)],
    title: &str,
    not_before: Option<Millis>,
) -> NewJob {
    let files: BTreeMap<String, String> = prompts
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    let read = move |path: &str| files.get(path).cloned().ok_or(FileError::Missing);
    NewJob {
        stream: None,
        project: "foreman".to_string(),
        title: title.to_string(),
        snapshot: freeze(table, &read).unwrap().0,
        given: BTreeMap::new(),
        after: Vec::new(),
        not_before,
        moved_from: None,
        by: By::Program,
        opening: Opening::StartNow,
    }
}

/// 測試裡的亂數（xorshift64）。種子不能是 0（0 會一直是 0），呼叫的一方用 `seed.max(1)`。
pub struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    /// `lo` 到 `hi`（含頭尾）之間挑一個。
    pub fn between(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
    }
}

/// 叫系統對整個單位送訊號。成功只代表單位還在系統裡（正在收的也算），不代表一定打到了程序；
/// 失敗回 `systemctl` 的錯誤輸出（單位已經不在、或問不到系統，呼叫的一方自己分）。
pub fn signal_unit(sig: &str, unit: &str) -> Result<(), String> {
    let out = Command::new("systemctl")
        .args(["--user", "kill", "-s", sig, unit])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("叫不起 systemctl：{e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "systemctl --user kill -s {sig} {unit} 結束碼 {:?}：{}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// 起好的 `foreman run`；測試中途丟例外時也一定收掉，不留握著寫入權的孤兒行程。
pub struct Running(pub Child);

impl Running {
    /// 強制砍掉（SIGKILL）並等它真的結束，回它怎麼結束的。
    pub fn kill(mut self) -> ExitStatus {
        self.0.kill().unwrap();
        self.0.wait().unwrap()
    }

    /// 客氣地請它停（SIGTERM，做完這一輪就停），等它結束，讓印的東西都寫完。回它怎麼結束的。
    pub fn stop(mut self) -> ExitStatus {
        let ok = Command::new("kill")
            .args(["-TERM", &self.0.id().to_string()])
            .status()
            .unwrap()
            .success();
        assert!(ok, "送不出 SIGTERM");
        for _ in 0..100 {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("foreman run 收到 SIGTERM 5 秒還沒停");
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
