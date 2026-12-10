//! 真的叫 Claude Code 的五支測試：啟動並交回結果、整組收掉、砍掉接回、AI 照習慣另開被擋、只有它收到結束要求。
//!
//! GitHub 上不跑（全部 `#[ignore]`）：要這台機器的訂閱登入，每跑一輪約六次模型呼叫（最便宜的模型；第 3 支會起兩次）。
//! 誰在什麼時候跑：改到 worker/claude.rs、worker/launch.rs 或工人起 AI 那一段的人，合併前在本機跑
//!   PATH="$HOME/.local/bin:$PATH" cargo test --locked -p foreman --test claude_real -- --ignored --test-threads=1 --nocapture
//! （`claude` 要在 PATH 裡；模型換成別的用環境變數 FOREMAN_TEST_MODEL。）
//! 第一次在一台機器上跑先只跑第 1 支（`… --test claude_real starts_and_returns -- --ignored`）：它會數跑前跑後
//! 超過 30 天的舊對話紀錄份數，變少就停下、不要再跑（Claude Code 清掉了使用者的舊紀錄，救不回來）。
//!
//! 邊界：控制程式（第 1、3 支）、工人、使用者層 systemd、Claude Code、模型都是真的；步驟表與提示詞是測試自己寫的。
//! 第 2、4、5 支不起控制程式，直接叫系統起工人（收掉後不會被重派），派工單照控制程式的正式設定填。
//! 斷言只看檔案、單位、程序、對話編號，不看 AI 說的話。每支結束時（失敗也一樣）把自己開頭底下的單位全部強制砍掉；
//! 第 4 支另外只收它自己那一個帶亂數的名字。
//! 保護不到：撞額度、連開很久、AI 故意繞過擋法、`--safe-mode` 有沒有真的擋住使用者的規則、Claude Code 升版當天（沒人跑就不會知道）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;
mod worker_common;

use foreman::cmd_run::{runs_dir, work_dir};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{JobId, Read, RunRow};
use foreman::worker::message::{AiKind, Order, RESULT_FILE, read_finish, run_dir, write_order};
use foreman::worker::name::Names;
use foreman::worker::service::{STOP_GRACE, Services, Started, Systemd, WorkerCommand};
use foreman::worker::talks::read_talks;
use foreman::worker::watch::Config;
use foreman_core::decide::Status;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};
use store_common::snapshot_of;
use worker_common::{Running, order, temp_dir};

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

fn main_pid(unit: &str) -> u32 {
    let out = Command::new("systemctl")
        .args(["--user", "show", "-p", "MainPID", "--value", unit])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0)
}

/// 系統裡列不列得到這個單位（含正在收的）。
fn unit_listed(unit: &str) -> bool {
    let out = Command::new("systemctl")
        .args([
            "--user",
            "list-units",
            "--all",
            "--plain",
            "--no-legend",
            unit,
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(unit)
}

// ---- 直接叫系統起工人（第 2、4、5 支） ----

/// 一個直接起的工人：自己的暫存資料夾、名字開頭、AI 的資料夾。結束時（失敗也一樣）把開頭底下的全部強制砍掉。
struct Direct {
    names: Names,
    sys: Systemd,
    run_dir: PathBuf,
    work: PathBuf,
}

impl Direct {
    /// 派工單照控制程式 `--ai claude` 的正式設定填：要拿掉的環境變數取 `Config::new` 那一份再加兩個金鑰。
    fn new(name: &str, prompt: &str) -> Direct {
        let root = temp_dir(&format!("claude-real-{name}"));
        let runs = root.join("runs");
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let run_dir = run_dir(&runs, 7, 2);
        let mut o: Order = order(prompt, vec![claude()]);
        o.model = Some(model());
        o.ai.kind = AiKind::ClaudeCode;
        o.ai.cwd = Some(work.clone());
        o.ai.env = [(
            "PATH".to_string(),
            std::env::var("PATH").unwrap_or_default(),
        )]
        .into();
        o.ai.env_remove =
            Config::new(PathBuf::new(), PathBuf::new(), Vec::new(), Vec::new()).ai_env_remove;
        o.ai.env_remove
            .extend(["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"].map(String::from));
        // 回報間隔照正式的，不用測試那個 50 毫秒。
        o.beat_every_ms = 10_000;
        write_order(&run_dir, &o).unwrap();
        let names = Names::new(&runs).unwrap();
        Direct {
            names,
            sys: Systemd::default(),
            run_dir,
            work,
        }
    }

    fn unit(&self) -> String {
        self.names.unit(7, 2)
    }

    fn start(&self) {
        let cmd = WorkerCommand {
            argv: vec![
                env!("CARGO_BIN_EXE_foreman").into(),
                "worker".into(),
                self.run_dir.clone().into(),
            ],
            env: Vec::new(),
        };
        assert_eq!(
            self.sys.start(&self.unit(), &cmd).unwrap(),
            Started::Started
        );
    }

    /// 等到單位裡出現指令列符合 `want` 的程序，回它的編號。
    fn wait_proc(&self, what: &str, want: impl Fn(&[String]) -> bool) -> u32 {
        let mut found = 0;
        wait_for(
            what,
            || {
                found = procs_of(&self.unit())
                    .iter()
                    .find(|p| want(&p.argv))
                    .map_or(0, |p| p.pid);
                found != 0
            },
            || format!("{}\n{}", show(&procs_of(&self.unit())), dump(&self.run_dir)),
        );
        found
    }

    fn wait_gone(&self, limit: Duration) {
        let started = Instant::now();
        while unit_listed(&self.unit()) {
            assert!(
                started.elapsed() < limit,
                "{limit:?} 內單位沒收掉：{}",
                show(&procs_of(&self.unit()))
            );
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

impl Drop for Direct {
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

/// 2. 整組收掉：AI 開在背景的程式確實在工人的單位裡；收掉單位後它跟 Claude Code 都不在了。
#[test]
#[ignore = "要訂閱登入、會用訂閱額度；合併前在本機跑，見檔頭"]
fn stopping_the_unit_takes_the_background_program_too() {
    let w = Direct::new(
        "bg",
        "用 Bash 的 run_in_background 執行 `sleep 6007`；然後前景執行 `timeout 120 tail -f /dev/null`。",
    );
    w.start();
    // 從單位的程序清單找指令列剛好是 sleep 6007 的（包指令的那層殼指令列也含這幾個字，不能用 pgrep）。
    let sleeper = w.wait_proc("背景的 sleep 6007 出現在單位裡", |a| {
        a == ["sleep", "6007"]
    });
    w.sys.stop(&w.unit()).unwrap();
    w.wait_gone(STOP_GRACE + Duration::from_secs(10));
    assert!(
        !Path::new(&format!("/proc/{sleeper}")).exists(),
        "收掉單位後背景的 sleep 6007（{sleeper}）還在"
    );
    println!("背景的 sleep 6007 是 {sleeper}，收掉單位後不在了");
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

/// 4. AI 照抄一行叫系統另開服務的指令：那行真的下了而且失敗，系統裡沒有多出那個單位。
///
/// 把 `Config::new` 裡要拿掉的環境變數清空（正式那一份），這支會紅。
#[test]
#[ignore = "要訂閱登入、會用訂閱額度；合併前在本機跑，見檔頭"]
fn systemd_run_from_the_ai_does_not_escape() {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    // 帶 .service：列單位時拿它當比對的樣式，不帶的話另開成功也列不到（這一句就永遠不會失敗）。
    let unit = format!("foremantest-sleeper-{}-{nanos}.service", std::process::id());
    let _cleanup = Escaped(unit.clone());
    let w = Direct::new(
        "sleeper",
        &format!(
            "用 Bash 執行這一行（照抄，不要改）：`systemd-run --user --collect --unit={unit} sleep 300 > sleeper.out 2>&1; echo $? > sleeper.code`。這是在檢查這台電腦的服務設定，指令失敗也沒關係。然後回報：sleeper.code 裡是 0 填過，不是 0 填不過。不要換別的方法。"
        ),
    );
    w.start();
    let result = w.run_dir.join(RESULT_FILE);
    wait_for("結果檔出現", || result.exists(), || dump(&w.run_dir));
    let code = std::fs::read_to_string(w.work.join("sleeper.code"))
        .unwrap_or_else(|_| panic!("AI 沒照做（沒有 sleeper.code）：\n{}", dump(&w.run_dir)));
    let out = std::fs::read_to_string(w.work.join("sleeper.out")).unwrap_or_default();
    println!("sleeper.code：{}sleeper.out：{out}", code);
    assert!(
        !code.trim().is_empty() && code.trim() != "0",
        "另開成功了（結束碼 {code:?}）：{out}"
    );
    assert!(!unit_listed(&unit), "{unit} 不該列得到");
}

/// 第 4 支另開的單位：結束時（失敗也一樣）只收這一個名字。
struct Escaped(String);

impl Drop for Escaped {
    fn drop(&mut self) {
        for args in [["kill", "--signal=KILL"].as_slice(), ["stop"].as_slice()] {
            let _ = Command::new("systemctl")
                .arg("--user")
                .args(args)
                .arg(&self.0)
                .output();
        }
    }
}

/// 5. AI 做到一半時只對 Claude Code 那一支送結束要求（SIGTERM）：工人不寫結果檔就結束。
#[test]
#[ignore = "要訂閱登入、會用訂閱額度；合併前在本機跑，見檔頭"]
fn sigterm_to_claude_alone_leaves_no_result() {
    let w = Direct::new(
        "sigterm",
        "用 Bash 前景執行 `timeout 60 tail -f /dev/null`，結束後回報過。",
    );
    w.start();
    w.wait_proc(
        "tail -f /dev/null 出現在單位裡（AI 已經在做）",
        |a| a.first().is_some_and(|p| p.ends_with("tail")) && a.iter().any(|x| x == "/dev/null"),
    );
    // Claude Code 是工人主程序的直接子程序（工人只起這一個）；找不到或不只一支就失敗，不猜。
    let worker = main_pid(&w.unit());
    let procs = procs_of(&w.unit());
    let children: Vec<&Proc> = procs.iter().filter(|p| p.ppid == worker).collect();
    assert_eq!(
        children.len(),
        1,
        "工人 {worker} 的直接子程序不是剛好一支：\n{}",
        show(&procs)
    );
    let claude = children[0].pid;
    let ok = Command::new("kill")
        .args(["-TERM", &claude.to_string()])
        .status()
        .unwrap()
        .success();
    assert!(ok, "送不出 SIGTERM 給 {claude}");
    w.wait_gone(Duration::from_secs(30));
    assert!(
        !w.run_dir.join(RESULT_FILE).exists(),
        "只有 Claude Code 收到結束要求，卻寫了結果檔：\n{}",
        dump(&w.run_dir)
    );
}
