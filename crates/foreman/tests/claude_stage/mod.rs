//! 真的叫 Claude Code 的測試共用的現場（tests/claude_real.rs、tests/claude_long.rs）：找 `claude`、一格真的 AI 的步驟表、
//! 經過 `foreman run --ai claude` 開工作與看結果、結束時收掉自己開頭的單位。
//! 用它的測試檔要在最上層宣告 `mod engine_common; mod store_common; mod worker_common;`。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

pub mod idle;

use super::engine_common;
use super::store_common::snapshot_of;
use super::worker_common::{Running, temp_dir};
use foreman::claude_keeper::{IDLE_HEAD, READY_HEAD};
use foreman::cmd_run::{runs_dir, work_dir};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{JobId, Read, RunRow};
use foreman::worker::message::{RESULT_FILE, run_dir};
use foreman::worker::name::Names;
use foreman::worker::service::{Services, Systemd};
use foreman::worker::talks::read_talks;
use foreman_core::decide::Status;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 測試用的模型：現在最便宜的那個。換掉用環境變數 FOREMAN_TEST_MODEL。
pub const MODEL: &str = "claude-haiku-5-5";

/// 每支等 AI 做完的上限。
pub const LIMIT: Duration = Duration::from_secs(180);

/// 等 Claude Code 重驗完的上限。平常約 3 分半（210 秒），留將近三倍給機器忙的時候；確定驗不過的不等滿（`idle::gave_up`）。
/// 什麼時候放寬：機器忙時常等滿，看控制程式印的卻還在驗。
const VERIFY_LIMIT: Duration = Duration::from_secs(600);

pub fn model() -> String {
    std::env::var("FOREMAN_TEST_MODEL").unwrap_or_else(|_| MODEL.to_string())
}

/// 照 PATH 找 `claude`，規則跟 `foreman run --ai claude` 一樣：只看絕對路徑的資料夾、第一個能執行的一般檔；
/// 找不到這支失敗，不略過。
pub fn claude() -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join("claude"))
        .find(|f| {
            std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .map(|f| f.to_string_lossy().into_owned())
        .expect("PATH 裡找不到 claude：先裝好 Claude Code，或在指令前加 PATH=\"$HOME/.local/bin:$PATH\"")
}

/// 四支共用一份 Claude Code 版本紀錄（資料檔旁邊的 `-claude/` 換成指到同一個資料夾的捷徑）：第 1、3、4 支經過
/// `foreman run --ai claude`，沒有驗過的版本時會先在背景跑一輪 `claude-check`、過了才起 AI；共用之後整輪只驗一次（照名字排第 4 支最前面，
/// 它開場那輪驗過之後，第 2 支再整套跑一次）。
/// 紀錄裡驗過的那份記的是經過這支捷徑的路徑，所以這支測試的資料夾過了也不刪（`scratch::keep`）：
/// 刪了的話下一支看到「複製的那份不見了」又從頭驗一輪（約 3 分半）。留著也會不見：上一輪測試留下的資料夾一小時後會被
/// 別的測試程式清掉，所以 `Stage::run` 遇到重驗會等它驗完。
pub fn share_versions(db: &Path) {
    let shared = Path::new(env!("CARGO_TARGET_TMPDIR")).join("claude-real-versions");
    std::fs::create_dir_all(&shared).unwrap();
    let link = foreman::claude_versions::Paths::for_db(db).root;
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&shared, &link).unwrap();
    if let Some(dir) = db.parent() {
        super::worker_common::scratch::keep(dir);
    }
}

/// 一格真的 AI 的步驟表（同一份對話、最便宜的模型）。不寫時限，照正式的樣子：有人看的 AI 格子沒有時限，
/// 改由另一個 AI 每做滿 90 分鐘看一次（`claude_long` 靠這個驗看的 AI 不會把正常在做的判錯）。
pub fn table() -> String {
    format!(
        r#"title = "一格真的 AI"
name = "claude1"
format = 1

[[step]]
id = "x"
kind = "ai"
prompt = "p/a.md"
model = "{}"
"#,
        model()
    )
}

/// 等 `check` 成立，`LIMIT` 內沒等到就失敗，訊息帶 `why()` 給的現場。
pub fn wait_for(what: &str, check: impl FnMut() -> bool, why: impl Fn() -> String) {
    wait_within(what, LIMIT, check, why);
}

/// 同 `wait_for`，上限是 `limit`。
pub fn wait_within(
    what: &str,
    limit: Duration,
    mut check: impl FnMut() -> bool,
    why: impl Fn() -> String,
) {
    let started = Instant::now();
    while !check() {
        assert!(
            started.elapsed() < limit,
            "等了 {limit:?} 還沒等到：{what}\n{}",
            why()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// 一個執行資料夾裡的 AI 錯誤輸出與結果檔，失敗時貼出來。
pub fn dump(dir: &Path) -> String {
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    format!(
        "執行資料夾 {}\nai-stderr.log：\n{}\nresult.json：{}",
        dir.display(),
        read("ai-stderr.log"),
        read(RESULT_FILE)
    )
}

// ---- 經過控制程式（第 1、3 支） ----

/// 一個經過 `foreman run --ai claude` 的現場（照 tests/run_restart.rs 的骨架）。
pub struct Stage {
    pub dir: PathBuf,
    pub db: PathBuf,
    pub names: Names,
    pub sys: Systemd,
}

impl Stage {
    pub fn new(name: &str) -> Stage {
        let dir = temp_dir(&format!("claude-real-{name}"));
        let db = dir.join("foreman.db");
        let runs = runs_dir(&db);
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::create_dir_all(dir.join("tables")).unwrap();
        share_versions(&db);
        let names = Names::new(&runs).unwrap();
        Stage {
            dir,
            db,
            names,
            sys: Systemd::default(),
        }
    }

    /// 開一件一格真的 AI、馬上開始的工作（開完放掉寫入權，`foreman run` 才拿得到）。
    pub fn open(&self, prompt: &str) -> JobId {
        self.open_table(&table(), prompt)
    }

    /// 同 `open`，那一格准派 `max` 個小幫手。
    pub fn open_with_helpers(&self, prompt: &str, max: u32) -> JobId {
        let table = table().replace("format = 1\n", "format = 13\n");
        self.open_table(&format!("{table}helpers = {max}\n"), prompt)
    }

    fn open_table(&self, table: &str, prompt: &str) -> JobId {
        let writer = Writer::open(&self.db, foreman::cmd_job::clock()).unwrap();
        let mut new = engine_common::started(table, "真的 Claude Code");
        new.snapshot = snapshot_of(table, prompt);
        writer.handle().open_job(new).unwrap()
    }

    /// 控制程式要 7 天那道擋才肯起 AI，所以真的跑時一定要給。
    /// 起好、AI 可以跑了才回：正在重驗 Claude Code 時等它驗完，那段時間不算進各支等 AI 的上限。
    pub fn run(&self) -> Running {
        let running = self.start();
        let said = || std::fs::read_to_string(self.dir.join("run.out")).unwrap_or_default();
        let why = || {
            let err = std::fs::read_to_string(self.dir.join("run.err")).unwrap_or_default();
            format!("foreman run 印的：\n{}{err}", said())
        };
        // 「AI 沒在跑」印在「巡查開始」那行之前（見 `cmd_run`）：等到那行就知道這次要不要重驗。
        let up = || said().contains("巡查開始：");
        wait_within("控制程式起好", LIMIT, up, why);
        if said().contains(IDLE_HEAD) {
            let ready = || {
                let said = said();
                if let Some(line) = idle::gave_up(&said) {
                    panic!("Claude Code 驗不過，不用等了：{line}\n{}", why());
                }
                said.contains(READY_HEAD)
            };
            wait_within("Claude Code 重驗完", VERIFY_LIMIT, ready, why);
        }
        running
    }

    fn start(&self) -> Running {
        let out = std::fs::File::create(self.dir.join("run.out")).unwrap();
        let err = std::fs::File::create(self.dir.join("run.err")).unwrap();
        Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args([
                "run",
                "--web-port",
                "0",
                "--ai",
                "claude",
                "--every",
                "200",
                "--ledger",
            ])
            .arg(self.dir.join("outside.log"))
            .arg("--tables")
            .arg(self.dir.join("tables"))
            .arg("--db")
            .arg(&self.db)
            .arg("--ai-path-prepend")
            .arg(prepend())
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err))
            .spawn()
            .map(Running)
            .unwrap()
    }

    pub fn work(&self, job: JobId) -> PathBuf {
        work_dir(&self.db).join(format!("j{job}"))
    }

    pub fn run_dir(&self, job: JobId, run: u64) -> PathBuf {
        run_dir(&runs_dir(&self.db), job, run)
    }

    pub fn talk(&self, job: JobId) -> Option<String> {
        read_talks(&runs_dir(&self.db), job).ok()?.get("x").cloned()
    }

    pub fn rows(&self, job: JobId) -> Vec<RunRow> {
        Reader::open(&self.db).unwrap().runs(job).unwrap()
    }

    pub fn status(&self, job: JobId) -> Status {
        match Reader::open(&self.db).unwrap().job(job).unwrap() {
            Some(Read::Ok(r)) => r.row.job.status,
            other => panic!("工作 {job} 讀不出來：{other:?}"),
        }
    }

    /// 控制程式印的、每次執行資料夾的錯誤輸出與結果，失敗時貼出來。
    pub fn scene(&self, job: JobId) -> String {
        let read = |n: &str| std::fs::read_to_string(self.dir.join(n)).unwrap_or_default();
        let runs: Vec<String> = self
            .rows(job)
            .iter()
            .map(|r| dump(&self.run_dir(job, r.run)))
            .collect();
        format!(
            "狀態：{:?}\nforeman run 印的：\n{}{}\n{}",
            self.status(job),
            read("run.out"),
            read("run.err"),
            runs.join("\n")
        )
    }

    /// 等工作走完；停下等人就直接失敗、貼出現場。
    pub fn wait_done(&self, job: JobId) {
        self.wait_done_within(job, LIMIT);
    }

    /// 同 `wait_done`，上限是 `limit`。
    pub fn wait_done_within(&self, job: JobId, limit: Duration) {
        wait_within(
            "工作走完",
            limit,
            || match self.status(job) {
                Status::Done => true,
                Status::WaitingYou { .. } => panic!("停下等人：\n{}", self.scene(job)),
                _ => false,
            },
            || self.scene(job),
        );
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        match self.sys.alive(&self.names.all_prefix()) {
            Ok(units) => {
                for unit in units {
                    let _ = self.sys.kill(&unit);
                }
            }
            Err(e) => eprintln!(
                "列不到要收的單位（{e}）；可能留下開頭是 {} 的單位，要手動收",
                self.names.all_prefix()
            ),
        }
    }
}

pub fn content(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("讀不到 {}：{e}", path.display()))
        .trim()
        .to_string()
}

/// 放 7 天那道擋的資料夾（環境變數 `FOREMAN_TEST_AI_PATH_PREPEND`）。沒給就停：控制程式少了它一支 AI 都不起，
/// 開場驗版本時第 1 項也不會過，跑下去只會空等到逾時。
pub fn prepend() -> std::ffi::OsString {
    std::env::var_os("FOREMAN_TEST_AI_PATH_PREPEND").unwrap_or_else(|| {
        panic!("要先給 FOREMAN_TEST_AI_PATH_PREPEND（放「新版套件滿 7 天才准裝」那道擋的資料夾）：控制程式少了它一支 AI 都不起")
    })
}
