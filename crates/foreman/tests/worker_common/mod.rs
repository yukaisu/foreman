//! 工人那幾支測試共用的小工具：暫存資料夾、派工單、起工人（有時限）、等檔出現、等條件成立；
//! 真的砍的那幾支（`run_kill`、`worker_kill`、`run_restart`、`run_and_worker_kill`、`swap_kill`；後兩支的砍法另在 `kill_common`）共用的亂數、
//! 起好的 `foreman run`、對整個單位送訊號、三格 AI 表與照題目開工作；測試自己問系統時的重試（`ask_system`）。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

// 同一支測試同時引兩個共用模組時 scratch 會編兩份：各自有清單與 panic hook（hook 串起來、各記各的），行為一樣。
#[allow(clippy::duplicate_mod)]
#[path = "../scratch/mod.rs"]
pub mod scratch;

// 同一支測試同時引兩個共用模組時 exec_file 會編兩份：只有兩個函式、沒有狀態，行為一樣。
#[allow(clippy::duplicate_mod)]
#[path = "../exec_file/mod.rs"]
pub mod exec_file;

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
/// 這是防工人卡死、測試永遠等下去的保險，不是要測的事：要驗「幾秒內結束」的列各自另外檢查（例如 5 秒內）。
/// 原本 10 秒。同一顆磁碟被大量寫入時（例如別的程式同時在編譯），工人寫檔會被檔案系統拖住：
/// 2026-12-15 整套同時跑、限 2 核時量到一個工人記底花 3.4 秒（平常不到 0.1 秒）、寫一次回報被拖 4.2 秒，
/// 10 秒內沒做完而紅。放到 30 秒；代價是工人真的卡死時那列 30 秒才紅。
pub const WORKER_LIMIT: Duration = Duration::from_secs(30);

/// 寫一支 sh 腳本（`body` 前面自動加開頭行）。交給子程序寫（理由見 `exec_file`）：寫完馬上執行也不會
/// 碰到「檔案忙碌」，讀版本號、數重試次數的測試驗的是程式本身怎麼處理。
pub fn ready_script(path: &Path, body: &str) {
    exec_file::write(path, &format!("#!/bin/sh\n{body}"));
}

/// 這支測試自己的空資料夾（帶程序編號與名字，跑之前先清空）。測試過了就刪，沒過留著給查（見 `scratch`）。
pub fn temp_dir(name: &str) -> PathBuf {
    scratch::make("foreman-worker", name)
}

/// 開控制程式之前，算執行資料夾 `runs` 底下工人共同的名字開頭，算完回到原狀。
/// 名字只由 `runs` 的實際位置算（要先有這個資料夾才找得到實際位置），所以先建、算完把這次建的那層刪掉：
/// 控制程式第一次開時照樣看到「還沒有這個資料夾」，走的路跟正式第一次開一樣（不會因為資料夾已經在而多問系統）。
/// 刪掉重建後位置不變、開頭也不變，之後問系統都用回的這個值，不要在控制程式跑著時再建資料夾來算
/// （控制程式背景驗開始時會刪掉重建 `check/`，兩邊撞到會回「File exists」或清不掉）。
pub fn prefix_before_start(runs: &Path) -> String {
    let mut created = runs;
    while let Some(parent) = created.parent() {
        if parent.exists() {
            break;
        }
        created = parent;
    }
    let existed = created.exists();
    std::fs::create_dir_all(runs).unwrap();
    let prefix = foreman::worker::name::Names::new(runs)
        .unwrap()
        .all_prefix();
    if !existed {
        std::fs::remove_dir_all(created).unwrap();
    }
    prefix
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
        outage_wait_ms: None,
        account_limit_ms: None,
        account_every_ms: None,
        collect: CollectKind::Off,
        check_files: false,
        retried: false,
        control: None,
        restore: false,
        criteria: None,
        gives_criteria: false,
        checks_criteria: false,
        brief: None,
        reads: Vec::new(),
        gives: Vec::new(),
        lines: Vec::new(),
        avoid: Vec::new(),
        staging: None,
        quota_pause: false,
        answers: Vec::new(),
        picks: Vec::new(),
        may_ask: false,
        asking: None,
        chat: Vec::new(),
        waiting_words: Vec::new(),
        sorted: Vec::new(),
        to_sort: Vec::new(),
        code: None,
        rules_note: false,
        check_first: false,
        explain: false,
        opinion: false,
        asked: Vec::new(),
        helpers: 0,
        watch: None,
        pr_title: None,
        took_over: None,
        lead: None,
        card: None,
        deadline: None,
        limit_min: None,
        card_wait_ms: None,
        prevent: None,
        must_criteria: Vec::new(),
        shared_rules: Vec::new(),
        answered: Vec::new(),
        only_checks: None,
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

/// 同 `run_worker`，自己給上限：只給事情真的多、電腦忙時 30 秒做不完的那種列用。
/// 共用的 `WORKER_LIMIT` 不放寬：有的列靠它先到，才抓得到該砍的沒砍。
pub fn run_worker_within(dir: &Path, limit: Duration) -> Ran {
    let mut worker = start_worker(dir);
    worker.limit = limit;
    worker.wait()
}

/// 一個在跑的工人。自己一個程序群組：逾時時連它起的 AI、孫程序一起砍，失敗的列不會留下孤兒。
pub struct Worker {
    child: Child,
    dir: PathBuf,
    started: Instant,
    /// 多久沒結束算卡死；平常是 `WORKER_LIMIT`。
    limit: Duration,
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
        // 測試由工作裡的 AI 跑時環境有工作記號，留著工人會拒絕。
        .env_remove("FOREMAN_JOB")
        .env_remove("FOREMAN_RUN")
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
        limit: WORKER_LIMIT,
    }
}

impl Worker {
    /// 工人結束了沒；從起的那一刻算超過 `limit` 就整組砍掉並讓這列失敗。
    pub fn exited(&mut self) -> bool {
        if self.child.try_wait().unwrap().is_some() {
            return true;
        }
        if self.started.elapsed() > self.limit {
            // 整組砍掉交給 Drop（panic 時也會跑）。
            panic!("工人 {:?} 內沒結束：{}", self.limit, self.dir.display());
        }
        false
    }

    /// 對工人整組送訊號（例 `-STOP`、`-CONT`：學機器忙時整組搶不到 CPU），不等。
    pub fn signal_group(&self, sig: &str) {
        let ok = Command::new("kill")
            .args([sig, "--", &format!("-{}", self.child.id())])
            .status()
            .unwrap()
            .success();
        assert!(ok, "對工人整組送 {sig} 失敗");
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

/// 測試自己問系統時，暫時連不上（`Transport endpoint is not connected`）最多重試多久。
/// 控制程式那邊問不到是下一輪再問（不判不見、不判過期），測試這邊問不到就停，會把測試弄紅、跟要查的事無關。
/// 只包查詢（列名單、問主程序）；起、收、砍不包：重做一次不保證沒事（例如同名單位多起一次）。
pub const ASK_LIMIT: Duration = Duration::from_secs(5);

/// 測試自己問系統：問不到就隔 200 毫秒再問，`ASK_LIMIT` 內都問不到才讓測試失敗（訊息寫最後一次的錯）。
/// 每次重試印一行帶時間（1970 起算毫秒），對得上系統紀錄那一刻在做什麼。
pub fn ask_system<T>(
    what: &str,
    mut ask: impl FnMut() -> Result<T, foreman::worker::service::ServiceError>,
) -> T {
    let began = Instant::now();
    loop {
        match ask() {
            Ok(v) => return v,
            Err(e) if began.elapsed() < ASK_LIMIT => {
                println!(
                    "  （{} {what}暫時問不到，重試：{e}）",
                    foreman::cmd_job::now()
                );
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => panic!("{what}：{ASK_LIMIT:?} 內都問不到系統：{e}"),
        }
    }
}

/// 每 50 毫秒看一次 `check`，成立就回來；`limit` 內都不成立就讓這列失敗，訊息寫等的是什麼。
pub fn wait_until(limit: Duration, what: &str, check: impl FnMut() -> bool) {
    wait_until_or(limit, what, check, String::new);
}

/// 同 `wait_until`，等不到時訊息後面接上 `explain` 組的現場（控制程式印了什麼、資料檔記了什麼），
/// 紅了看得出卡在哪一步，不用重跑一次猜。
pub fn wait_until_or(
    limit: Duration,
    what: &str,
    mut check: impl FnMut() -> bool,
    explain: impl FnOnce() -> String,
) {
    let started = Instant::now();
    while !check() {
        if started.elapsed() >= limit {
            panic!("等了 {limit:?} 還沒等到：{what}\n{}", explain());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// 等不到時印的現場裡「這次執行」那一段：資料檔那一列、執行資料夾裡工人記的各階段時間、系統名單上有哪些工人。
pub fn run_scene(
    rows: &[foreman::store::RunRow],
    runs: &std::path::Path,
    job: foreman::store::JobId,
    run: u64,
    alive: Result<Vec<String>, foreman::worker::service::ServiceError>,
) -> String {
    use foreman::worker::message::{STEPS_FILE, run_dir};
    let row = rows.iter().find(|r| r.run == run);
    let steps = std::fs::read_to_string(run_dir(runs, job, run).join(STEPS_FILE))
        .unwrap_or_else(|e| format!("讀不到：{e}"));
    format!(
        "工作 {job} 執行 {run} 在資料檔：{row:?}\n工人各階段（1970 起算毫秒）：\n{steps}\n系統名單：{alive:?}（現在 {}）",
        foreman::cmd_job::now()
    )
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
        brief: Default::default(),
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
/// 用英文環境叫：錯誤訊息裡「連不上」那句是系統錯誤碼的說明，中文環境會被翻譯，呼叫的一方就認不出來。
pub fn signal_unit(sig: &str, unit: &str) -> Result<(), String> {
    let out = Command::new("systemctl")
        .args(["--user", "kill", "-s", sig, unit])
        .env("LC_ALL", "C")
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
