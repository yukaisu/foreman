//! 真的叫 Claude Code 的三支測試：經過控制程式啟動並交回結果、跑 `foreman claude-check` 每一項、砍掉接回。
//!
//! GitHub 上不跑（全部 `#[ignore]`）：要這台機器的訂閱登入，每跑一輪約十七次模型呼叫（最便宜的模型；第 2 支每一項約一兩次、共約十二次，第 3 支會起兩次）。
//! 誰在什麼時候跑：改到 worker/claude.rs、worker/launch.rs、工人起 AI 那一段或 `claude-check` 的人，合併前在本機跑
//!   PATH="$HOME/.local/bin:$PATH" cargo test --locked -p foreman --test claude_real -- --ignored --test-threads=1 --nocapture
//! （`claude` 要在 PATH 裡；模型換成別的用環境變數 FOREMAN_TEST_MODEL；第 2 支要驗 7 天那道擋時，用環境變數
//! FOREMAN_TEST_AI_PATH_PREPEND 給那個資料夾。）
//! 第一次在一台機器上跑先只跑第 1 支（`… --test claude_real starts_and_returns -- --ignored`）：它會數跑前跑後
//! 超過 30 天的舊對話紀錄份數，變少就停下、不要再跑（Claude Code 清掉了使用者的舊紀錄，救不回來）。
//!
//! 邊界：控制程式、工人、使用者層 systemd、Claude Code、模型都是真的；步驟表與提示詞是測試自己寫的。
//! 斷言只看檔案、單位、程序、對話編號，不看 AI 說的話。每支結束時（失敗也一樣）把自己開頭底下的單位全部強制砍掉。
//! 保護不到：撞額度、連開很久、AI 故意繞過擋法、`--safe-mode` 有沒有真的擋住使用者的規則。
//! 升版當天由控制程式自己跑 `foreman claude-check`；這裡第 2 支跑同一套，每一項要全過。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;
mod worker_common;

use foreman::cmd_run::{runs_dir, work_dir};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{JobId, Read, RunRow};
use foreman::worker::message::{RESULT_FILE, read_finish, run_dir};
use foreman::worker::name::Names;
use foreman::worker::service::{Services, Systemd};
use foreman::worker::talks::read_talks;
use foreman_core::decide::Status;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};
use store_common::snapshot_of;
use worker_common::{Running, temp_dir};

/// 測試用的模型：現在最便宜的那個。換掉用環境變數 FOREMAN_TEST_MODEL。
const MODEL: &str = "claude-haiku-5-5";

/// 每支等 AI 做完的上限。
const LIMIT: Duration = Duration::from_secs(180);

fn model() -> String {
    std::env::var("FOREMAN_TEST_MODEL").unwrap_or_else(|_| MODEL.to_string())
}

/// 照 PATH 找 `claude`，規則跟 `foreman run --ai claude` 一樣：只看絕對路徑的資料夾、第一個能執行的一般檔；
/// 找不到這支失敗，不略過。
fn claude() -> String {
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

/// 三支共用一份 Claude Code 版本紀錄（資料檔旁邊的 `-claude/` 換成指到同一個資料夾的捷徑）：第 1、3 支經過
/// `foreman run --ai claude`，沒有驗過的版本時會先驗每一項；共用之後整輪只驗一次（第 2 支照名字排在前面，先驗）。
fn share_versions(db: &Path) {
    let shared = Path::new(env!("CARGO_TARGET_TMPDIR")).join("claude-real-versions");
    std::fs::create_dir_all(&shared).unwrap();
    let link = foreman::claude_versions::Paths::for_db(db).root;
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&shared, &link).unwrap();
}

/// 一格真的 AI 的步驟表（同一份對話、最便宜的模型）。
fn table() -> String {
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
fn wait_for(what: &str, mut check: impl FnMut() -> bool, why: impl Fn() -> String) {
    let started = Instant::now();
    while !check() {
        assert!(
            started.elapsed() < LIMIT,
            "等了 {LIMIT:?} 還沒等到：{what}\n{}",
            why()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// 一個執行資料夾裡的 AI 錯誤輸出與結果檔，失敗時貼出來。
fn dump(dir: &Path) -> String {
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    format!(
        "執行資料夾 {}\nai-stderr.log：\n{}\nresult.json：{}",
        dir.display(),
        read("ai-stderr.log"),
        read(RESULT_FILE)
    )
}

// ---- 一個單位裡有哪些程序 ----

/// 單位裡每個程序：編號、上層程序編號、指令列（拆好的）。
struct Proc {
    pid: u32,
    ppid: u32,
    argv: Vec<String>,
}

/// 單位的程序清單（從它在 cgroup 的位置讀）。單位不在、讀不到回空的。
fn procs_of(unit: &str) -> Vec<Proc> {
    let out = Command::new("systemctl")
        .args(["--user", "show", "-p", "ControlGroup", "--value", unit])
        .output()
        .unwrap();
    let group = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if group.is_empty() {
        return Vec::new();
    }
    let list =
        std::fs::read_to_string(format!("/sys/fs/cgroup{group}/cgroup.procs")).unwrap_or_default();
    list.lines()
        .filter_map(|l| l.trim().parse::<u32>().ok())
        .filter_map(|pid| {
            let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // 第二欄（程式名）在括號裡、可能有空白：從最後一個右括號後面數，第 2 個是上層程序編號。
            let ppid = stat
                .rsplit_once(')')?
                .1
                .split_whitespace()
                .nth(1)?
                .parse()
                .ok()?;
            let argv = cmdline
                .split(|b| *b == 0)
                .filter(|a| !a.is_empty())
                .map(|a| String::from_utf8_lossy(a).into_owned())
                .collect();
            Some(Proc { pid, ppid, argv })
        })
        .collect()
}

fn show(procs: &[Proc]) -> String {
    procs
        .iter()
        .map(|p| format!("{} (上層 {}) {:?}", p.pid, p.ppid, p.argv))
        .collect::<Vec<_>>()
        .join("\n")
}

// ---- 經過控制程式（第 1、3 支） ----

/// 一個經過 `foreman run --ai claude` 的現場（照 tests/run_restart.rs 的骨架）。
struct Stage {
    dir: PathBuf,
    db: PathBuf,
    names: Names,
    sys: Systemd,
}

impl Stage {
    fn new(name: &str) -> Stage {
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
    fn open(&self, prompt: &str) -> JobId {
        let writer = Writer::open(&self.db, foreman::cmd_job::clock()).unwrap();
        let table = table();
        let mut new = engine_common::started(&table, "真的 Claude Code");
        new.snapshot = snapshot_of(&table, prompt);
        writer.handle().open_job(new).unwrap()
    }

    fn run(&self) -> Running {
        let out = std::fs::File::create(self.dir.join("run.out")).unwrap();
        let err = std::fs::File::create(self.dir.join("run.err")).unwrap();
        Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["run", "--ai", "claude", "--every", "200", "--ledger"])
            .arg(self.dir.join("outside.log"))
            .arg("--tables")
            .arg(self.dir.join("tables"))
            .arg("--db")
            .arg(&self.db)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err))
            .spawn()
            .map(Running)
            .unwrap()
    }

    fn work(&self, job: JobId) -> PathBuf {
        work_dir(&self.db).join(format!("j{job}"))
    }

    fn run_dir(&self, job: JobId, run: u64) -> PathBuf {
        run_dir(&runs_dir(&self.db), job, run)
    }

    fn talk(&self, job: JobId) -> Option<String> {
        read_talks(&runs_dir(&self.db), job).ok()?.get("x").cloned()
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

    /// 控制程式印的、每次執行資料夾的錯誤輸出與結果，失敗時貼出來。
    fn scene(&self, job: JobId) -> String {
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
    fn wait_done(&self, job: JobId) {
        wait_for(
            "工作走完",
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

/// `~/.claude/projects` 底下超過 30 天沒改過的對話紀錄（`*.jsonl`）份數；資料夾不在回 `None`。
fn old_talk_logs(cutoff: SystemTime) -> Option<usize> {
    let home = std::env::var_os("HOME")?;
    let root = PathBuf::from(home).join(".claude/projects");
    if !root.is_dir() {
        return None;
    }
    let mut count = 0;
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "jsonl")
                && meta.modified().is_ok_and(|m| m < cutoff)
            {
                count += 1;
            }
        }
    }
    Some(count)
}

fn content(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("讀不到 {}：{e}", path.display()))
        .trim()
        .to_string()
}

/// 1. 啟動並交回結果：工作走完、AI 寫的檔在、只有 1 次執行、結果檔的對話編號就是紀錄檔記的；
///    跑前跑後超過 30 天的舊對話紀錄份數一樣。
#[test]
#[ignore = "要訂閱登入、會用訂閱額度；合併前在本機跑，見檔頭"]
fn starts_and_returns_a_result() {
    // 前後用同一個分界時間：各自用當下算的話，剛好跨過 30 天的檔會讓後一次多算，蓋掉少掉的那份。
    let cutoff = SystemTime::now() - Duration::from_secs(30 * 24 * 3600);
    let before = old_talk_logs(cutoff);
    if before.is_none() {
        println!("沒數：找不到對話紀錄資料夾");
    }
    let stage = Stage::new("hello");
    let job = stage.open("在目前資料夾建立 hello.txt，內容只有 OK。做完回報過。");
    let run = stage.run();
    stage.wait_done(job);
    let _ = run.stop();
    println!("{}", stage.scene(job));
    assert_eq!(content(&stage.work(job).join("hello.txt")), "OK");
    let rows = stage.rows(job);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].result.as_deref(), Some("passed"));
    let finish = read_finish(&stage.run_dir(job, 1)).unwrap().unwrap();
    let id = finish.conversation_id.expect("結果檔沒有對話編號");
    assert_eq!(stage.talk(job), Some(id));
    let after = old_talk_logs(cutoff);
    if let (Some(b), Some(a)) = (before, after) {
        assert!(
            a >= b,
            "超過 30 天的舊對話紀錄變少了（{b} → {a}）：可能是 Claude Code 清掉了你的舊紀錄。先停下、不要再跑；\
             確認這段時間有沒有別的 Claude Code 對話在跑（接回舊對話會讓舊檔變新）再決定"
        );
        println!("超過 30 天的對話紀錄：跑前 {b} 份、跑後 {a} 份");
    }
}

/// 3. 砍掉接回：AI 寫完第一個檔、在等的時候整組強制砍掉；重派後接回同一段對話做完。
#[test]
#[ignore = "要訂閱登入、會用訂閱額度；合併前在本機跑，見檔頭"]
fn killed_halfway_resumes_the_same_conversation() {
    let stage = Stage::new("resume");
    let job = stage.open(
        // 「內容 A」曾被 AI 讀成「內容待提供」而停下：寫明檔案內容就是那一個字母。
        "依序做，每步分開做：1) 建立檔案 part1.txt，檔案內容就是一個大寫英文字母 A；2) 用 Bash 前景執行 `timeout 20 tail -f /dev/null`（會等 20 秒，這是正常的）；3) 建立檔案 part2.txt，檔案內容就是一個大寫英文字母 B。三步都做完回報過。",
    );
    let run = stage.run();
    let part1 = stage.work(job).join("part1.txt");
    wait_for(
        "part1.txt 出現、對話編號記下",
        || part1.exists() && stage.talk(job).is_some(),
        || stage.scene(job),
    );
    // 等 AI 真的在跑中間那道等待的指令才砍：part1.txt 剛出現時，那一步可能還沒寫進對話紀錄。
    let unit = stage.names.unit(job, 1);
    wait_for(
        "中間那道 tail -f /dev/null 出現在單位裡",
        || {
            procs_of(&unit).iter().any(|p| {
                p.argv.first().is_some_and(|x| x.ends_with("tail"))
                    && p.argv.iter().any(|x| x == "/dev/null")
            })
        },
        || format!("{}\n{}", show(&procs_of(&unit)), stage.scene(job)),
    );
    let first_talk = stage.talk(job).unwrap();
    stage.sys.kill(&unit).unwrap();
    stage.wait_done(job);
    let _ = run.stop();
    println!("{}", stage.scene(job));
    let results: Vec<_> = stage.rows(job).iter().map(|r| r.result.clone()).collect();
    assert_eq!(
        results,
        [Some("lost".to_string()), Some("passed".to_string())],
        "{}",
        stage.scene(job)
    );
    assert_eq!(content(&part1), "A");
    assert_eq!(content(&stage.work(job).join("part2.txt")), "B");
    let second = read_finish(&stage.run_dir(job, 2)).unwrap().unwrap();
    assert_eq!(second.conversation_id.as_deref(), Some(first_talk.as_str()));
    assert_eq!(stage.talk(job), Some(first_talk));
}

/// 2. 跑 `foreman claude-check`：每一項全過（升版當天控制程式自己跑的就是這一套），而且跑完 PATH 上那支 `claude`
///    指到的檔沒變（控制程式叫起來的 AI 帶了關自動更新的設定，沒有把 Claude Code 升版）。
#[test]
#[ignore = "要訂閱登入、會用訂閱額度；合併前在本機跑，見檔頭"]
fn claude_check_passes_every_item() {
    let dir = temp_dir("claude-real-check");
    let db = dir.join("foreman.db");
    share_versions(&db);
    let candidate = claude();
    let target = |p: &str| std::fs::canonicalize(p).ok();
    let before = target(&candidate);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
    cmd.args([
        "claude-check",
        "--candidate",
        &candidate,
        "--model",
        &model(),
        "--db",
    ])
    .arg(&db);
    if let Some(dir) = std::env::var_os("FOREMAN_TEST_AI_PATH_PREPEND") {
        cmd.arg("--ai-path-prepend").arg(dir);
    }
    let out = cmd.output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    println!("{text}");
    assert_eq!(out.status.code(), Some(0), "沒有每一項都過：\n{text}");
    for n in foreman::cmd_claude_check::items() {
        assert!(
            text.lines()
                .any(|l| l.contains(&format!("：{n:>2} ")) && l.contains("  過")),
            "第 {n} 項沒有寫過：\n{text}"
        );
    }
    assert_eq!(
        target(&candidate),
        before,
        "跑完之後 {candidate} 指到的檔變了：Claude Code 可能被升版（關自動更新的設定沒生效）"
    );
}
