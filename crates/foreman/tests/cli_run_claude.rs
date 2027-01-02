//! `foreman run --ai claude` 只用驗過的 Claude Code：有驗過的就用複製的那一份、PATH 上是沒驗過的新版時先用舊版並在背景驗；
//! 一份能用的都沒有（沒驗過、沒過、沒驗成、紀錄讀不到、別人在驗、鎖檔開不了）時網頁照開、一支 AI 都不起，過了自己接上；
//! 驗到一半 Ctrl-C 或被強制砍；開著時人手動驗過的新版換過去、背景驗沒過不換也只印一次、
//! 正在用的那份被刪掉時退回上一個（沒有就先停 AI，已經在跑的做完）；
//! 以及派工單裡「AI 怎麼啟動」跟 `claude-check` 驗的時候寫的一樣（`--ai-path-prepend`、關自動更新都在）；
//! 沒給 `--ai-path-prepend` 時照開、一支 AI 都不起，開場與背景都不驗。
//! 換正式版前那道 `claude-check --if-needed`：開場用得到驗過的就不驗、回 0；其他一律真的驗，沒驗過、紀錄沒存成都不能回 0。
//!
//! 邊界：真的起編好的執行檔、真的經過使用者層 systemd 起工人；Claude Code 是假扮的小腳本（tests/claude_fake/）。
//! 每次起執行檔都把 `HOME` 指到這支測試自己的暫存資料夾。每支結束時把驗的工人與正式工人的開頭底下全部強制砍掉。
//! 保護不到：真的 Claude Code（tests/claude_real.rs）；背景驗與正式工人並存時被強制砍再開（tests/check_alongside.rs）；
//! 什麼時候看版本、只印一次、退回的每一種情況（tests/claude_keeper.rs，假的驗）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_fake;
mod worker_common;

use claude_fake::{
    fake_claude, fake_claude_version, seed_passed, seed_passed_with, take_lock_retrying,
};
use foreman::claude_keeper::{IDLE_HEAD, READY_HEAD};
use foreman::claude_versions::{Paths, read_record};
use foreman::cmd_claude_check::{Setup, check_print, verify_items};
use foreman::cmd_run::runs_dir;
use foreman::exit;
use foreman::worker::message::{Launch, read_order, run_dir};
use foreman::worker::name::Names;
use foreman::worker::service::{Services, Systemd};
use foreman::workspace::Places;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use worker_common::{prefix_before_start, temp_dir, wait_until};

/// 一支測試的現場：資料檔（含一件一格 AI、馬上開始的工作）、步驟表資料夾、放假 Claude Code 的資料夾、7 天那道擋。
struct Scene {
    dir: PathBuf,
    db: PathBuf,
    bin: PathBuf,
    guard: PathBuf,
    paths: Paths,
    /// 驗的工人共同的開頭。開控制程式之前算一次存起來：名字只由 `check/runs` 的位置算，控制程式背景驗開始時
    /// 把整個 `check/` 刪掉重建，位置不變、開頭也不變；每次問都自己去建 `check/runs` 的話，會跟刪掉重建撞到。
    check_prefix: String,
}

impl Scene {
    fn new(name: &str) -> Scene {
        Scene::with(name, "", false)
    }

    /// 資料檔放在這支測試的資料夾（也是家目錄）底下的 `at`；`stage`：先用 `foreman stage init` 建成帶測試環境記號的。
    fn with(name: &str, at: &str, stage: bool) -> Scene {
        let dir = temp_dir(&format!("cli-run-claude-{name}"));
        let at = dir.join(at);
        std::fs::create_dir_all(&at).unwrap();
        let db = at.join("foreman.db");
        let tables = dir.join("tables");
        std::fs::create_dir_all(tables.join("p")).unwrap();
        std::fs::write(
            tables.join("one-ai.toml"),
            "title = \"一格 AI\"\nname = \"one-ai\"\nformat = 13\n\n[[step]]\nid = \"x\"\nkind = \"ai\"\nprompt = \"p/a.md\"\nhelpers = 4\n",
        )
        .unwrap();
        std::fs::write(tables.join("p/a.md"), "做一件事").unwrap();
        let guard = dir.join("guard");
        std::fs::create_dir_all(&guard).unwrap();
        worker_common::exec_file::write(&guard.join("uv"), "#!/bin/sh\n");
        let paths = Paths::for_db(&db);
        let s = Scene {
            bin: dir.join("bin"),
            check_prefix: prefix_before_start(&paths.check().join("runs")),
            paths,
            dir,
            db,
            guard,
        };
        if stage {
            let out = (s.cmd().args(["stage", "init", "--db"]).arg(&s.db))
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
        }
        let out = s
            .cmd()
            .args(["job", "new"])
            .arg(tables.join("one-ai.toml"))
            .args(["--project", "foreman", "--title", "一格", "--now", "--db"])
            .arg(&s.db)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        s
    }

    /// PATH：放假 Claude Code 的資料夾在最前面，後面是系統的（假 Claude Code 要 sh、sed、timeout）。
    fn path(&self) -> String {
        format!("{}:/usr/bin:/bin", self.bin.display())
    }

    fn cmd(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
        // 第 6 項（交了結果還留著背景程式，等滿才收）正式等 60 秒，這個檔只驗「驗過才用、換版、被砍後重來」，
        // 等多久不影響，縮成 3 秒；守真的 60 秒的是 tests/claude_check.rs。開關沒生效時下面查第 6 項秒數的那支會紅。
        c.env("FOREMAN_TEST_LINGER_MS", "3000");
        claude_fake::put_handbook(&self.bin);
        c.env("HOME", &self.dir)
            .env_remove("XDG_DATA_HOME")
            // 本機保護清單在 `HOME` 底下的 `.config`：不讀這台機器真的那份。
            .env_remove("XDG_CONFIG_HOME")
            .env("PATH", self.path())
            // 升版檢查第 13 項與編輯器偵測讀的登記資料夾：假 Claude Code 寫在它旁邊的 sessions/（`claude_fake`）。
            .env("CLAUDE_CONFIG_DIR", &self.bin);
        c
    }

    fn run(&self) -> Running {
        self.run_with(&[])
    }

    /// 同 `run`，後面多帶 `extra`。
    fn run_with(&self, extra: &[&str]) -> Running {
        self.spawn(true, extra, &[])
    }

    /// 同 `run`，但不給 7 天那道擋（`--ai-path-prepend`）。
    fn run_without_prepend(&self) -> Running {
        self.spawn(false, &[], &[])
    }

    fn spawn(&self, prepend: bool, extra: &[&str], env: &[(&str, &str)]) -> Running {
        let mut cmd = self.cmd();
        cmd.envs(env.iter().copied());
        cmd.args([
            "run",
            "--web-port",
            "0",
            "--ai",
            "claude",
            "--every",
            "100",
            "--ledger",
        ])
        .arg(self.dir.join("ledger.log"))
        .arg("--tables")
        .arg(self.dir.join("tables"))
        .arg("--db")
        .arg(&self.db);
        if prepend {
            cmd.arg("--ai-path-prepend").arg(&self.guard);
        }
        let child = cmd
            .args(extra)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Running::from(child)
    }

    /// 換版前那道：`claude-check --if-needed`，拿鎖最多等 `ms` 毫秒。
    fn check_if_needed(&self, ms: u64) -> Running {
        let child = self
            .cmd()
            .env("FOREMAN_TEST_PIN_WAIT_MS", ms.to_string())
            .args(["claude-check", "--if-needed", "--db"])
            .arg(&self.db)
            .arg("--candidate")
            .arg(self.bin.join("claude"))
            .arg("--ai-path-prepend")
            .arg(&self.guard)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Running::from(child)
    }

    fn alive_checkers(&self) -> Vec<String> {
        Systemd::default().alive(&self.check_prefix).unwrap()
    }

    /// PATH 上的 `claude` 換成 `version`（另外寫好再改名蓋過去，像安裝程式升版；不就地改寫正在被執行的檔）。
    fn put_on_path(&self, mode: &str, version: &str) -> PathBuf {
        let staged = fake_claude_version(&self.dir.join(format!("new-{version}")), mode, version);
        std::fs::create_dir_all(&self.bin).unwrap();
        let dest = self.bin.join("claude");
        std::fs::rename(&staged, &dest).unwrap();
        dest
    }

    /// 控制程式開著時開一件新工作（經指令通道），回它的編號。
    fn new_job(&self) -> i64 {
        let out = self
            .cmd()
            .args(["job", "new"])
            .arg(self.dir.join("tables").join("one-ai.toml"))
            .args(["--project", "foreman", "--title", "再一格", "--now", "--db"])
            .arg(&self.db)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let id = text
            .split(|c: char| !c.is_ascii_digit())
            .find(|w| !w.is_empty())
            .unwrap_or_else(|| panic!("讀不到新工作的編號：{text}"));
        id.parse().unwrap()
    }

    /// 等工作 `job` 第一次執行的派工單出現，回它的 AI 程式（`ai.argv[0]`）。
    fn order_program(&self, job: i64, run: &Running) -> String {
        let dir = run_dir(&runs_dir(&self.db), job, 1);
        let until = Instant::now() + Duration::from_secs(20);
        while !dir.join("order.json").exists() {
            assert!(
                Instant::now() < until,
                "工作 {job} 沒派工：\n{}",
                run.text()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        read_order(&dir).unwrap().unwrap().ai.argv[0].clone()
    }

    /// 工作 1 有沒有派過工。
    fn dispatched(&self) -> bool {
        run_dir(&runs_dir(&self.db), 1, 1).exists()
    }

    /// PATH 上那支每次被叫，都先在 `calls` 檔記一行「在哪個資料夾、帶什麼參數」（複製去驗的那份也記同一個檔）。
    fn log_calls(&self) {
        let (link, real) = (self.bin.join("claude"), self.bin.join("claude-real"));
        std::fs::rename(&link, &real).unwrap();
        let body = format!(
            "#!/bin/sh\nprintf '%s\\t%s\\n' \"$PWD\" \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
            self.dir.join("calls").display(),
            real.display()
        );
        worker_common::exec_file::write(&link, &body);
    }

    /// 等到有驗的工人活著。
    fn wait_checkers(&self, run: &Running) {
        let until = Instant::now() + Duration::from_secs(60);
        while self.alive_checkers().is_empty() {
            assert!(Instant::now() < until, "沒看到驗的工人：\n{}", run.text());
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let sys = Systemd::default();
        let mut prefixes = vec![self.check_prefix.clone()];
        let runs = runs_dir(&self.db);
        if runs.is_dir() {
            prefixes.push(Names::new(&runs).unwrap().all_prefix());
        }
        for p in prefixes {
            for u in sys.alive(&p).unwrap_or_default() {
                let _ = sys.kill(&u);
            }
        }
    }
}

/// 一支跑著的 `foreman run`：標準輸出與錯誤輸出一行一行收進來；丟掉時一定收掉。
struct Running {
    child: Child,
    lines: Arc<Mutex<Vec<String>>>,
    /// 收標準輸出與錯誤輸出的那兩條執行緒：行程結束後等它們讀完最後幾行。
    readers: Vec<JoinHandle<()>>,
}

impl From<Child> for Running {
    fn from(mut child: Child) -> Running {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let mut readers = Vec::new();
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        for pipe in [
            Box::new(out) as Box<dyn std::io::Read + Send>,
            Box::new(err) as Box<dyn std::io::Read + Send>,
        ] {
            let sink = Arc::clone(&lines);
            readers.push(std::thread::spawn(move || {
                for l in BufReader::new(pipe).lines().map_while(Result::ok) {
                    sink.lock().unwrap().push(l);
                }
            }));
        }
        Running {
            child,
            lines,
            readers,
        }
    }
}

impl Running {
    /// 行程已經結束：等兩條執行緒把管道裡剩下的讀完，之後 `text` 就是它印的全部。
    /// 前提：行程結束後沒有別的程式還握著它的輸出（例如它起的子程序活得比它久），
    /// 不然讀的一方等不到結尾，10 秒後在這裡紅；碰到時先查是誰握著，不要加長上限。
    fn read_all(&self) {
        wait_until(
            Duration::from_secs(10),
            "讀完結束前印的最後幾行",
            || self.readers.iter().all(JoinHandle::is_finished),
        );
    }

    fn text(&self) -> String {
        self.lines.lock().unwrap().join("\n")
    }

    /// 送 TERM，等它照常停下（結束碼 0），回它印的全部。
    fn stop(&mut self) -> String {
        self.signal("TERM");
        // 60 秒：背景驗要先收掉驗的工人。
        let status = self.wait(Duration::from_secs(60));
        assert_eq!(status.code(), Some(0), "{}", self.text());
        self.text()
    }

    /// 首頁現在的資料。網頁打不開就紅。
    fn home(&self) -> serde_json::Value {
        let text = self.text();
        let url = (text.lines().find_map(|l| l.strip_prefix("網頁：")))
            .unwrap_or_else(|| panic!("沒印網址：\n{text}"));
        let out = Command::new("curl")
            .args(["-sf", "--max-time", "10"])
            .arg(format!("{url}api/home"))
            .output()
            .unwrap();
        assert!(out.status.success(), "網頁打不開：{out:?}\n{text}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// 首頁頁頂的系統提醒裡，「AI 沒在跑」的那幾句。
    fn idle_alerts(&self) -> Vec<String> {
        (self.home()["health"].as_array().unwrap().iter())
            .map(|h| h["raw"].as_str().unwrap().to_string())
            .filter(|raw| raw.starts_with(IDLE_HEAD))
            .collect()
    }

    /// 等到印出含 `what` 的一行；`limit` 內沒等到就紅。
    fn wait_line(&mut self, what: &str, limit: Duration) {
        let until = Instant::now() + limit;
        while Instant::now() < until {
            if self.text().contains(what) {
                return;
            }
            if let Some(s) = self.child.try_wait().unwrap() {
                self.read_all();
                assert!(
                    self.text().contains(what),
                    "結束了（{s}）還沒印「{what}」：\n{}",
                    self.text()
                );
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("{limit:?} 內沒印「{what}」：\n{}", self.text());
    }

    fn signal(&self, sig: &str) {
        let ok = Command::new("kill")
            .args([format!("-{sig}"), self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(ok.success());
    }

    /// 等它結束（`limit` 內），回結束狀態。
    fn wait(&mut self, limit: Duration) -> ExitStatus {
        let until = Instant::now() + limit;
        while Instant::now() < until {
            if let Some(s) = self.child.try_wait().unwrap() {
                self.read_all();
                return s;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("{limit:?} 內沒結束：\n{}", self.text());
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn code(c: u8) -> Option<i32> {
    Some(i32::from(c))
}

/// 有驗過的：從複製的那一份起 AI；派工單的 AI 啟動設定帶 7 天那道擋、關自動更新、拿掉金鑰，
/// 而且跟 `claude-check` 驗的時候寫的那份一模一樣（兩邊都叫同一個 `claude_config`）。
#[test]
fn verified_copy_is_used_and_launch_matches_claude_check() {
    // 資料檔跟正式的一樣放：這一整區 AI 不能寫，只放出它自己的資料夾。
    let s = Scene::with("verified", ".local/share/foreman", false);
    let fake = fake_claude(&s.bin, "good");
    let copy = seed_passed(&s.paths, &fake, "2.1.346", 1);
    // 這台電腦自己的保護清單，經正式的路徑進得了派工單。
    // gitleaks 不在 PATH 裡，設定與資料的資料夾也換了位置：看得出是照啟動參數與環境算的。
    let gitleaks = s.dir.join("scan/gitleaks");
    std::fs::create_dir_all(s.dir.join("scan")).unwrap();
    worker_common::exec_file::write(&gitleaks, "#!/bin/sh\n");
    let (conf, share) = (s.dir.join("conf"), s.dir.join("share"));
    let backups = s.dir.join("disk/backups");
    let config = conf.join("foreman");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("guard.toml"),
        "format = 1\n[[place]]\npath = \"~/本機的\"\nread = true\nwrite = true\nwhy = \"x\"\n",
    )
    .unwrap();
    let mut run = s.spawn(
        true,
        &[
            "--gitleaks",
            gitleaks.to_str().unwrap(),
            "--backups",
            backups.to_str().unwrap(),
        ],
        &[
            ("XDG_CONFIG_HOME", conf.to_str().unwrap()),
            ("XDG_DATA_HOME", share.to_str().unwrap()),
        ],
    );
    run.wait_line("處，本機清單 1 處", Duration::from_secs(10));
    let order_dir = run_dir(&runs_dir(&s.db), 1, 1);
    let until = Instant::now() + Duration::from_secs(10);
    while !order_dir.join("order.json").exists() {
        assert!(Instant::now() < until, "沒派工：\n{}", run.text());
        std::thread::sleep(Duration::from_millis(50));
    }
    run.signal("TERM");
    assert_eq!(
        run.wait(Duration::from_secs(10)).code(),
        Some(0),
        "{}",
        run.text()
    );
    let order = read_order(&order_dir).unwrap().unwrap();
    // 步驟表准派幾個進得了派工單；小幫手怎麼跑的設定放進 AI 的環境，會改掉它們的拿掉（下面看 `from_run`）。
    assert_eq!(order.helpers, 4);
    // 正式派工才比盯著的檔：帶執行檔、步驟表與控制程式自己的 PATH。
    let watch = order.watch.expect("正式派工要帶要比的檔");
    for path in [
        Path::new(env!("CARGO_BIN_EXE_foreman")),
        &s.dir.join("tables"),
    ] {
        assert!(watch.spots.iter().any(|x| x.path == path), "{watch:?}");
    }
    assert_eq!(watch.path_env, s.path());
    // 換版紀錄在資料檔旁邊：換版腳本寫的是同一個（tests/stage_script.rs 對）。少了它，換正式版時在跑的工作都會停。
    let mut note = s.db.clone().into_os_string();
    note.push(".installed-sha256");
    let installed = watch.installed.expect("正式派工要帶換版紀錄在哪");
    assert_eq!(installed.note, PathBuf::from(note));
    assert_eq!(installed.exe, Path::new(env!("CARGO_BIN_EXE_foreman")));
    let mut list = s.db.clone().into_os_string();
    list.push(".installed-tables-sha256");
    let tables = installed.tables.expect("正式派工要帶步驟表的換版清單");
    assert_eq!(tables.list, PathBuf::from(list));
    assert_eq!(tables.dir, s.dir.join("tables"));
    let from_run: Launch = order.ai;
    assert_eq!(from_run.argv, vec![copy.to_string_lossy().into_owned()]);
    let path = &from_run.env["PATH"];
    assert_eq!(path, &format!("{}:{}", s.guard.display(), s.path()));
    assert_eq!(from_run.env["DISABLE_AUTOUPDATER"], "1");
    // 步驟表寫 opus 的格子跑哪一版。
    assert_eq!(
        from_run.env["ANTHROPIC_DEFAULT_OPUS_MODEL"],
        "claude-opus-5-5"
    );
    // 模型有一次沒回判決時，不把做完的整次標成出錯。
    assert_eq!(
        from_run.env["CLAUDE_CODE_DISABLE_UNCHECKED_ACTIONS_ERROR"],
        "1"
    );
    assert!(!from_run.no_model_rules, "平常要帶規則");
    // 派工單的保護位置：執行檔、資料檔那組（放得出 AI 自己的資料夾）、步驟表、流水帳、PATH 裡寫得進去的每個資料夾。
    let places = &from_run.guard.as_ref().unwrap().places;
    let place = |path: &Path| places.iter().find(|p| p.path == path && p.write);
    for path in [
        Path::new(env!("CARGO_BIN_EXE_foreman")),
        &s.dir.join("tables"),
        &s.dir.join("ledger.log"),
        &s.guard,
        &s.bin,
        &gitleaks,
        &backups,
        &conf.join("systemd"),
        &share.join("foreman"),
    ] {
        assert!(place(path).is_some(), "少了 {}", path.display());
    }
    assert!(place(Path::new("/usr/bin")).is_none());
    let work = from_run.cwd.as_ref().unwrap();
    let db = place(&s.db).expect("少了資料檔");
    assert!(db.prefix && db.except.contains(work), "{db:?}");
    // 控制程式那份程式碼在擋寫的位置裡：少了它，AI 用 git、用改檔工具都改得到那份。
    let repos = Places::beside_work(work.parent().unwrap()).repos;
    let ctx = foreman::guard::Context::from_spec(from_run.guard.as_ref().unwrap());
    let hit = foreman::guard::files::place_hit(&ctx, foreman::guard::files::Act::Write, &repos);
    assert!(hit.unwrap().is_some(), "控制程式那份沒擋");
    let area = place(Path::new(".local/share/foreman")).expect("少了控制程式的資料夾");
    assert!(area.except.contains(work), "{area:?}");
    assert!(place(&work.join(".claude")).is_some());
    assert!(place(&s.bin.join(".credentials.json")).is_some_and(|p| p.read));
    for path in [config, s.dir.join("本機的")] {
        assert!(places.iter().any(|p| p.path == path), "{places:?}");
    }
    assert!(
        from_run
            .env_remove
            .contains(&"ANTHROPIC_API_KEY".to_string())
    );
    // 誘餌登入：位置是這套控制程式的那個，會蓋過它的變數拿掉，讀寫檔工具不准碰它。
    let decoy = s.paths.decoy();
    assert_eq!(
        from_run.env["GH_CONFIG_DIR"],
        decoy.to_string_lossy().into_owned()
    );
    for name in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "SSH_AUTH_SOCK",
        "CLAUDE_CODE_SIMPLE",
        "CLAUDE_CODE_SUBAGENT_MODEL",
        "CLAUDE_CODE_SUBAGENT_MODEL_FORCE",
        "CLAUDE_AUTO_BACKGROUND_TASKS",
        "CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS",
    ] {
        assert!(from_run.env_remove.contains(&name.to_string()), "{name}");
    }
    for (name, value) in [
        ("CLAUDE_CODE_FORK_SUBAGENT", "0"),
        ("CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH", "1"),
        ("CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS", "2"),
        ("CLAUDE_CODE_SUBAGENT_EFFORT", "high"),
    ] {
        assert_eq!(from_run.env[name], value, "{name}");
    }
    let places = &from_run.guard.as_ref().unwrap().places;
    assert!(
        places.iter().any(|p| p.path == decoy && p.read && p.write),
        "{places:?}"
    );
    assert!(
        !run.text().contains("少了「新版套件滿 7 天才准裝」那道保護"),
        "{}",
        run.text()
    );

    // claude-check 用同一份 PATH 與那道擋驗同一版（已經驗過，拿那一份驗）：派工單的 AI 啟動設定一樣。
    let setup = Setup {
        exe: PathBuf::from(env!("CARGO_BIN_EXE_foreman")),
        path_env: s.path(),
        prepend: Some(s.guard.to_string_lossy().into_owned()),
        model: "claude-haiku-5-5".to_string(),
        sessions: None,
        fault: None,
        wait_at_most: None,
        linger_ms: None,
    };
    let _ = verify_items(
        &s.paths,
        &fake,
        &setup,
        &AtomicBool::new(false),
        true,
        &[7],
        &mut |_| {},
    );
    let checked = s.paths.check().join("runs");
    let from_check: Launch = read_order(&run_dir(&checked, 1, 1)).unwrap().unwrap().ai;
    assert_eq!(from_check.kind, from_run.kind);
    assert_eq!(from_check.argv, from_run.argv);
    assert_eq!(from_check.env, from_run.env);
    assert_eq!(from_check.env_remove, from_run.env_remove);
}

/// `--model-rules off`（AI 看不到自己寫的規則）：一般資料檔直接拒絕、寫原因，一支 AI 都不起；測試環境的才開，
/// 開場印一行、派工單記著。拿掉 `cmd_run::no_model_rules` 裡看記號那一關，前半段紅。
#[test]
fn model_rules_off_needs_a_stage_db() {
    let start = |s: &Scene| {
        let fake = fake_claude(&s.bin, "good");
        seed_passed(&s.paths, &fake, "2.1.346", 1);
        s.run_with(&["--model-rules", "off"])
    };
    let s = Scene::new("bare-refused");
    let mut run = start(&s);
    let status = run.wait(Duration::from_secs(10));
    assert_eq!(status.code(), code(exit::BAD_INPUT), "{}", run.text());
    assert!(
        run.text()
            .contains("--model-rules off 只准用在測試環境的資料檔"),
        "{}",
        run.text()
    );
    assert!(!runs_dir(&s.db).exists(), "拒絕了還是開始派工");

    let s = Scene::with("bare-stage", "", true);
    let mut run = start(&s);
    run.wait_line("沒帶規則", Duration::from_secs(10));
    // 測試環境的工作從 100001 號起算。
    let order_dir = run_dir(&runs_dir(&s.db), 100_001, 1);
    wait_until(Duration::from_secs(10), "派工", || {
        order_dir.join("order.json").exists()
    });
    run.signal("TERM");
    let _ = run.wait(Duration::from_secs(10));
    let ai: Launch = read_order(&order_dir).unwrap().unwrap().ai;
    assert!(ai.no_model_rules);
    assert!(ai.guard.is_some(), "先問控制程式那一層照樣在");
}

/// 假 Claude Code 照錄到的開場行走完一件：`job show` 那格的「開始做」寫得出實際的模型。
#[test]
fn job_show_prints_the_model_the_ai_reported() {
    let s = Scene::new("model");
    let fake = fake_claude(&s.bin, "good");
    seed_passed(&s.paths, &fake, "2.1.346", 1);
    let mut run = s.run();
    let show = || {
        let out = s
            .cmd()
            .args(["job", "show", "1", "--db"])
            .arg(&s.db)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    wait_until(Duration::from_secs(20), "工作走完", || {
        show().contains("走完了")
    });
    run.signal("TERM");
    run.wait(Duration::from_secs(10));
    let text = show();
    let want = "第 1 格 x 開始做（第 1 次進這一格，執行編號 1），模型 claude-haiku-5-5";
    assert!(text.lines().any(|l| l.ends_with(want)), "{text}");
}

/// PATH 上是沒驗過的新版、有驗過的舊版：先用舊版、印一行說新版在背景驗，不前景驗；
/// 背景驗到一半按 Ctrl-C：照常收尾、結束碼 0、驗的工人都收掉、紀錄沒寫。
#[test]
fn unverified_new_version_keeps_the_old_one_and_ctrl_c_stops_the_background_check() {
    let s = Scene::new("keep-old");
    let old = fake_claude_version(&s.dir.join("old"), "good", "2.1.345");
    let copy = seed_passed(&s.paths, &old, "2.1.345", 1);
    fake_claude_version(&s.bin, "good", "2.1.347");
    let before = read_record(&s.paths).unwrap().0;
    let mut run = s.run();
    run.wait_line("驗過的那一份", Duration::from_secs(10));
    s.wait_checkers(&run);
    run.signal("INT");
    assert_eq!(
        run.wait(Duration::from_secs(60)).code(),
        Some(0),
        "{}",
        run.text()
    );
    let text = run.text();
    assert!(
        text.contains(
            "Claude Code 有新版 2.1.347，還沒驗：先用驗過的 2.1.345，新版在背景驗（約 3 分鐘）"
        ),
        "{text}"
    );
    assert!(text.contains("等背景驗收掉驗的工人"), "{text}");
    assert!(text.contains("停了：共巡"), "照常收尾：{text}");
    assert!(s.alive_checkers().is_empty(), "驗的工人沒收掉");
    assert_eq!(read_record(&s.paths).unwrap().0, before, "紀錄沒寫");
    assert!(
        text.contains(&format!(
            "真的 Claude Code 2.1.345，驗過的那一份：{}",
            copy.display()
        )),
        "{text}"
    );
    assert!(!text.contains(IDLE_HEAD), "{text}");
}

/// 一份驗過的都沒有：巡查與網頁先開、說正在驗，在背景驗，每一項都過了自己接上、用新複製的那一份派工。
#[test]
fn nothing_verified_opens_first_then_connects_when_passed() {
    let s = Scene::new("check-first");
    fake_claude(&s.bin, "good");
    let mut run = s.run();
    run.wait_line("網頁：", Duration::from_secs(10));
    let text = run.text();
    let (idle, began) = (
        text.find("AI 沒在跑：正在驗 Claude Code 2.1.346"),
        text.find("巡查開始"),
    );
    assert!(idle.is_some() && idle < began, "要先說 AI 沒在跑：{text}");
    assert_eq!(run.idle_alerts().len(), 1);
    assert!(!s.dispatched(), "還沒驗過就派工：{text}");
    run.wait_line(READY_HEAD, Duration::from_secs(400));
    let copy = s.paths.copy("2.1.346");
    assert_eq!(s.order_program(1, &run), copy.to_string_lossy());
    assert!(run.idle_alerts().is_empty(), "接上就收");
    let text = run.stop();
    assert!(text.contains("驗 2.1.346：過了"), "{text}");
    // 測試帶了 FOREMAN_TEST_LINGER_MS=3000：第 6 項那行印的秒數要少於 60，不然開關沒生效、又回到真的等 60 秒。
    let six = text
        .lines()
        .find(|l| l.starts_with("驗 2.1.346： 6 "))
        .unwrap_or_else(|| panic!("沒印第 6 項：\n{text}"));
    let secs: u64 = six
        .trim_end()
        .strip_suffix(" 秒")
        .and_then(|l| l.rsplit(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("第 6 項那行讀不到秒數：{six}"));
    assert!(
        secs < 60,
        "FOREMAN_TEST_LINGER_MS 沒生效，第 6 項等了 {secs} 秒：{six}"
    );
    assert_eq!(text.matches(IDLE_HEAD).count(), 1, "同一句只印一次：{text}");
    let (record, _) = read_record(&s.paths).unwrap();
    assert_eq!(record.passed.len(), 1);
}

/// 只有用舊檢查驗過的紀錄（學舊程式寫的，沒有檢查指紋）：當成沒驗過，照開、在背景驗同一版，過之前不派工，
/// 拿已經複製好的那一份驗，過了記成用現在這套檢查驗過。拿掉 `Record::passed` 比指紋這列會紅（直接用舊紀錄、不先驗）。
#[test]
fn passes_from_an_old_check_are_checked_again() {
    let s = Scene::new("old-print");
    let fake = fake_claude(&s.bin, "good");
    let copy = seed_passed_with(&s.paths, &fake, "2.1.346", 1, "");
    let mut run = s.run();
    run.wait_line(
        "檢查改過了，用舊檢查驗過的 Claude Code 2.1.346 不算，要重驗",
        Duration::from_secs(10),
    );
    run.wait_line("已經驗過，拿驗過的那一份再驗", Duration::from_secs(20));
    assert!(!s.dispatched(), "舊檢查驗過的不算，還沒重驗就派工");
    run.wait_line(READY_HEAD, Duration::from_secs(400));
    assert_eq!(s.order_program(1, &run), copy.to_string_lossy());
    let text = run.stop();
    assert!(text.contains("已經驗過，拿驗過的那一份再驗"), "{text}");
    let (record, _) = read_record(&s.paths).unwrap();
    // 舊檢查那筆留著（換版前先驗時，還在跑的舊版靠它），現在這套另記一筆，兩筆是同一份檔。
    let prints: Vec<&str> = (record.passed.iter())
        .map(|p| p.check_print.as_str())
        .collect();
    assert_eq!(prints, ["", check_print().as_str()]);
    assert!(record.passed.iter().all(|p| p.path == copy));
}

/// 一份驗過的都沒有、背景驗又沒過：網頁照開、看得到工作與原因、沒有任何一步交給 AI，不叫 AI 的工作照樣走完；
/// 重開也一樣、不自動重驗；人手動驗過之後不用重開就接著做。
/// 假 Claude Code 記下自己每次怎麼被叫：除了問版本、問登入的是誰、驗的那幾次，不能有別的。
#[test]
fn a_failed_check_keeps_the_web_up_and_starts_no_ai() {
    let s = Scene::new("check-fails");
    let fake = fake_claude(&s.bin, "broken");
    s.log_calls();
    let mut run = s.run();
    run.wait_line(
        "AI 沒在跑：Claude Code 2.1.346 沒過",
        Duration::from_secs(300),
    );
    std::fs::write(
        s.dir.join("tables/program.toml"),
        "title = \"只有程式\"\nname = \"program\"\nformat = 1\n\n[[step]]\nid = \"p\"\nkind = \"program\"\naction = \"fake-external\"\n",
    )
    .unwrap();
    let out = (s.cmd().args(["job", "new"]))
        .arg(s.dir.join("tables/program.toml"))
        .args(["--project", "foreman", "--title", "程式", "--now", "--db"])
        .arg(&s.db)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    wait_until(
        Duration::from_secs(20),
        "程式格子的工作走完",
        || {
            let out = (s.cmd().args(["job", "show", "2", "--db"]).arg(&s.db))
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).contains("走完了")
        },
    );
    let home = run.home();
    assert!(home.to_string().contains("claude_unverified"), "{home}");
    let raw = run.idle_alerts().pop().expect("頁頂要有原因");
    for part in [
        env!("CARGO_BIN_EXE_foreman"),
        &format!("--db {}", s.db.display()),
        &format!("--ai-path-prepend {}", s.guard.display()),
    ] {
        assert!(raw.contains(part), "少了 {part}：{raw}");
    }
    assert!(!s.dispatched(), "不該派工：{}", run.text());
    run.stop();
    // 再開一次：沒過的不自動重驗，照開。
    let mut again = s.run();
    again.wait_line("網頁：", Duration::from_secs(10));
    assert!(!s.dispatched());
    assert_eq!(read_record(&s.paths).unwrap().0.failed.len(), 1);
    assert!(!again.text().contains("驗 2.1.346："), "{}", again.text());
    let calls = std::fs::read_to_string(s.dir.join("calls")).unwrap();
    let checking = s.paths.root.to_string_lossy().into_owned();
    for call in calls.lines() {
        let (at, args) = call.split_once('\t').unwrap();
        assert!(
            args == "--version" || args.starts_with("auth status") || at.starts_with(&checking),
            "拿沒驗過的那支做事了：{call}"
        );
    }
    // 人手動驗過（正式每分鐘看一次，這裡 `--every` 不影響，等到就往下）。
    let copy = seed_passed(&s.paths, &fake, "2.1.346", 1);
    again.wait_line(READY_HEAD, Duration::from_secs(90));
    assert_eq!(s.order_program(1, &again), copy.to_string_lossy());
    again.stop();
}

/// 一份驗過的都沒有、背景驗到一半按 Ctrl-C：結束碼 0、不寫紀錄、驗的工人收掉。
#[test]
fn ctrl_c_during_the_check_stops_clean() {
    let s = Scene::new("ctrl-c");
    fake_claude(&s.bin, "good");
    let mut run = s.run();
    // 第 2 項開背景程式、前景等兩分鐘：那時一定有驗的工人活著。
    run.wait_line("驗 2.1.346： 1 ", Duration::from_secs(60));
    let until = Instant::now() + Duration::from_secs(30);
    while s.alive_checkers().is_empty() {
        assert!(Instant::now() < until, "沒看到驗的工人：\n{}", run.text());
        std::thread::sleep(Duration::from_millis(100));
    }
    run.signal("INT");
    let status = run.wait(Duration::from_secs(60));
    assert_eq!(status.code(), Some(0), "{}", run.text());
    assert!(run.text().contains("被中斷"), "{}", run.text());
    assert!(s.alive_checkers().is_empty(), "驗的工人沒收掉");
    let (record, _) = read_record(&s.paths).unwrap();
    assert!(record.passed.is_empty() && record.failed.is_empty() && record.unverified.is_empty());
}

/// 一份驗過的都沒有、背景驗到一半被強制砍：留下的驗的工人，下次開 `foreman run --ai claude` 一開場就收掉（那次不用驗也收）；紀錄沒寫。
#[test]
fn killed_during_the_check_leftovers_are_swept_at_next_start() {
    let s = Scene::new("kill");
    let fake = fake_claude(&s.bin, "good");
    let mut run = s.run();
    // 第 6 項交了結果還要再等 3 秒才收（`cmd` 帶的 FOREMAN_TEST_LINGER_MS；正式是 60 秒），緊接著第 5 項跑；
    // 砍之前由 `wait_checkers` 等到真的有驗的工人活著，不靠那幾秒夠長。
    run.wait_line("驗 2.1.346： 5 ", Duration::from_secs(300));
    s.wait_checkers(&run);
    run.signal("KILL");
    run.wait(Duration::from_secs(10));
    assert!(
        !s.alive_checkers().is_empty(),
        "強制砍之後驗的工人應該還在（被砍的程式收不了）"
    );
    assert!(read_record(&s.paths).unwrap().0.passed.is_empty());
    // 再開之前人手動驗過（直接記成驗過）：這次開場不用驗，留下的驗的工人只有開場那一步收得掉。
    seed_passed(&s.paths, &fake, "2.1.346", 1);
    let mut again = s.run();
    again.wait_line("巡查開始", Duration::from_secs(20));
    // 收是「送砍就回」、系統還在收的也算活著：等到不在，最多 5 秒（沒收的話會一直活著，不會等成假綠）。
    let until = Instant::now() + Duration::from_secs(5);
    while !s.alive_checkers().is_empty() {
        assert!(
            Instant::now() < until,
            "上次留下的驗的工人沒收掉：\n{}",
            again.text()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    again.signal("TERM");
    assert_eq!(
        again.wait(Duration::from_secs(10)).code(),
        Some(0),
        "{}",
        again.text()
    );
    assert!(!again.text().contains("背景驗"), "{}", again.text());
}

/// 只驗過一版、跑著的時候那一份被刪掉：程式不停、說 AI 沒在跑，已經派出去的做完、收得到結果，之後開的工作才等。
#[test]
fn only_copy_deleted_holds_new_ai_steps_and_lets_the_running_one_finish() {
    let s = Scene::new("deleted");
    let fake = fake_claude(&s.bin, "good");
    let copy = seed_passed(&s.paths, &fake, "2.1.346", 1);
    let mut run = s.run();
    assert_eq!(s.order_program(1, &run), copy.to_string_lossy());
    // 派工單寫好到工人真的起 AI 還有一小段：等到 AI 起來了才刪（結果檔出現或已經走完）。
    let show = || {
        let out = (s.cmd().args(["job", "show", "1", "--db"]).arg(&s.db))
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    wait_until(Duration::from_secs(30), "AI 起來了", || {
        let t = show();
        t.contains("模型") || t.contains("走完了")
    });
    // PATH 上換成會驗不過的：接不回來，看得出之後開的真的在等。
    s.put_on_path("broken", "2.1.347");
    std::fs::remove_dir_all(copy.parent().unwrap()).unwrap();
    run.wait_line(
        "正在用的 Claude Code 2.1.346 那一份不見了，也沒有別的驗過的版本",
        Duration::from_secs(10),
    );
    run.wait_line(IDLE_HEAD, Duration::from_secs(10));
    wait_until(Duration::from_secs(20), "工作 1 走完", || {
        show().contains("走完了")
    });
    let job = s.new_job();
    wait_until(
        Duration::from_secs(20),
        "首頁寫出為什麼沒起",
        || run.home().to_string().contains("claude_unverified"),
    );
    assert!(
        !run_dir(&runs_dir(&s.db), job, 1).exists(),
        "{}",
        run.text()
    );
    run.stop();
}

/// 換到一版時只留正在用的與上一個驗過的：驗過三版、PATH 上是最新那版，開場後最舊那版的複製和紀錄都刪掉。
#[test]
fn switching_keeps_only_two_copies() {
    let s = Scene::new("keep-two");
    for (n, v) in [(1, "2.1.344"), (2, "2.1.345")] {
        let old = fake_claude_version(&s.dir.join(v), "good", v);
        seed_passed(&s.paths, &old, v, n);
    }
    let fake = fake_claude(&s.bin, "good");
    seed_passed(&s.paths, &fake, "2.1.346", 3);
    let mut run = s.run();
    run.wait_line("巡查開始", Duration::from_secs(10));
    run.signal("TERM");
    assert_eq!(
        run.wait(Duration::from_secs(10)).code(),
        Some(0),
        "{}",
        run.text()
    );
    let text = run.text();
    assert!(text.contains("刪掉不再用的 Claude Code 2.1.344"), "{text}");
    let left: std::collections::BTreeSet<String> = std::fs::read_dir(s.paths.bin())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        left,
        ["2.1.345", "2.1.346"]
            .map(String::from)
            .into_iter()
            .collect(),
        "{text}"
    );
    let (record, _) = read_record(&s.paths).unwrap();
    let kept: Vec<&str> = record.passed.iter().map(|p| p.version.as_str()).collect();
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert!(
        kept.contains(&"2.1.345") && kept.contains(&"2.1.346"),
        "{kept:?}"
    );
}

/// 有驗過的、有人正在手動驗（拿著鎖）：不等，照開、照派工。
#[test]
fn a_busy_lock_does_not_delay_a_verified_start() {
    let s = Scene::new("lock");
    let fake = fake_claude(&s.bin, "good");
    let copy = seed_passed(&s.paths, &fake, "2.1.346", 1);
    let _held = take_lock_retrying(&s.paths);
    let mut run = s.run();
    assert_eq!(s.order_program(1, &run), copy.to_string_lossy());
    let text = run.stop();
    assert!(!text.contains("正在跑，等它跑完"), "{text}");
    assert!(!text.contains(IDLE_HEAD), "{text}");
}

/// 沒有驗過的、別人在驗，或鎖檔開不了（這裡放成資料夾，跟權限、磁碟壞掉同一條路）：照開、不派工，各說各的原因。
#[test]
fn nothing_verified_and_no_lock_opens_without_ai() {
    let s = Scene::new("lock-none");
    fake_claude(&s.bin, "good");
    let held = take_lock_retrying(&s.paths);
    let mut run = s.run();
    run.wait_line(
        "AI 沒在跑：另一個驗 Claude Code 正在跑，等它跑完",
        Duration::from_secs(10),
    );
    run.wait_line("網頁：", Duration::from_secs(10));
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(run.idle_alerts().len(), 1);
    let text = run.stop();
    assert_eq!(text.matches(IDLE_HEAD).count(), 1, "不能來回換句子：{text}");
    assert!(!s.dispatched());
    drop(held);

    std::fs::remove_file(s.paths.lock()).unwrap();
    std::fs::create_dir_all(s.paths.lock()).unwrap();
    let mut run = s.run();
    run.wait_line(
        "AI 沒在跑：驗 Claude Code 之前要先占住的檔開不了（",
        Duration::from_secs(10),
    );
    run.wait_line("網頁：", Duration::from_secs(10));
    let raw = run.idle_alerts().pop().expect("頁頂要有原因");
    assert!(raw.contains(&s.paths.lock().display().to_string()), "{raw}");
    run.stop();
    assert!(!s.dispatched());
}

/// 換版前那道等不到鎖（這裡縮成 1.5 秒，正式 10 分鐘）：印一次在等，等滿才以 75 結束。
#[test]
fn if_needed_gives_up_after_waiting_for_the_lock() {
    let s = Scene::new("if-needed-lock");
    let fake = fake_claude(&s.bin, "good");
    seed_passed(&s.paths, &fake, "2.1.346", 1);
    let _held = take_lock_retrying(&s.paths);
    let began = Instant::now();
    let mut run = s.check_if_needed(1500);
    let status = run.wait(Duration::from_secs(20));
    let text = run.text();
    assert_eq!(status.code(), code(exit::TRY_AGAIN), "{text}");
    assert!(
        began.elapsed() >= Duration::from_millis(1500),
        "沒等就結束了：{text}"
    );
    assert_eq!(
        text.matches("另一個驗 Claude Code 正在跑，等它跑完")
            .count(),
        1,
        "{text}"
    );
    assert!(text.contains("等它跑完再來一次"), "{text}");
}

/// 換版前那道等鎖時，還在跑的舊版剛好驗完放掉：接著照常判，不以 75 結束。拿掉 `wait_lock` 的等待這支紅。
#[test]
fn if_needed_goes_on_when_the_lock_is_released() {
    let s = Scene::new("lock-wait");
    let fake = fake_claude(&s.bin, "good");
    seed_passed(&s.paths, &fake, "2.1.346", 1);
    let held = take_lock_retrying(&s.paths);
    let mut run = s.check_if_needed(30_000);
    run.wait_line(
        "另一個驗 Claude Code 正在跑，等它跑完",
        Duration::from_secs(10),
    );
    drop(held);
    let status = run.wait(Duration::from_secs(30));
    let text = run.text();
    assert_eq!(status.code(), Some(0), "{text}");
    assert!(text.contains("不用重驗：開場會用驗過的 2.1.346"), "{text}");
}

/// 換版前那道：現在這套檢查驗過、那份還在，就不起 AI、回 0。
#[test]
fn if_needed_skips_a_version_this_check_already_passed() {
    let s = Scene::new("if-needed-skip");
    // 真的去驗的話，這支假的每一項都不過。
    let fake = fake_claude(&s.bin, "broken");
    seed_passed(&s.paths, &fake, "2.1.346", 1);
    let mut run = s.check_if_needed(1000);
    let status = run.wait(Duration::from_secs(20));
    let text = run.text();
    assert_eq!(status.code(), Some(0), "{text}");
    assert_eq!(text, "不用重驗：開場會用驗過的 2.1.346");
    assert!(!s.paths.check().join("foreman.db").exists(), "開了場地去驗");
}

/// 換版前那道：只有舊檢查驗過的，要真的驗；沒過就不是 0，而且舊檢查驗過的那筆與那一份都還在，還在跑的舊版照用。
#[test]
fn if_needed_checks_when_only_an_old_check_passed() {
    let s = Scene::new("if-needed-check");
    let fake = fake_claude(&s.bin, "broken");
    let copy = seed_passed_with(&s.paths, &fake, "2.1.346", 1, "舊檢查");
    let mut run = s.check_if_needed(1000);
    let status = run.wait(Duration::from_secs(300));
    let text = run.text();
    assert_eq!(status.code(), code(exit::NOT_PASSED), "{text}");
    assert!(
        text.contains("驗 2.1.346：") && !text.contains("不用重驗"),
        "{text}"
    );
    let (record, _) = read_record(&s.paths).unwrap();
    let old: Vec<&str> = (record.passed.iter())
        .map(|p| p.check_print.as_str())
        .collect();
    assert_eq!(old, ["舊檢查"]);
    assert!(copy.is_file(), "還在跑的舊版用的那一份被刪了");
}

/// 換版前那道：PATH 上是沒驗過的新版、但有現在這套檢查驗過的舊版，開場會先用舊版，不必驗。
#[test]
fn if_needed_accepts_an_older_verified_version() {
    let s = Scene::new("if-needed-older");
    let old = fake_claude_version(&s.dir.join("old"), "good", "2.1.345");
    seed_passed(&s.paths, &old, "2.1.345", 1);
    fake_claude(&s.bin, "broken");
    let mut run = s.check_if_needed(1000);
    let status = run.wait(Duration::from_secs(20));
    let text = run.text();
    assert_eq!(status.code(), Some(0), "{text}");
    assert_eq!(text, "不用重驗：開場會用驗過的 2.1.345");
}

/// 換版前那道：現在這套檢查記著「沒過」、又沒有別的能用，開場會停著。要真的再驗，不能當成不用驗。
#[test]
fn if_needed_checks_again_after_a_recorded_failure() {
    let s = Scene::new("if-needed-failed");
    fake_claude(&s.bin, "broken");
    for _ in 0..2 {
        let mut run = s.check_if_needed(1000);
        let status = run.wait(Duration::from_secs(300));
        let text = run.text();
        assert_eq!(status.code(), code(exit::NOT_PASSED), "{text}");
        assert!(text.contains("驗 2.1.346："), "{text}");
        assert_eq!(read_record(&s.paths).unwrap().0.failed.len(), 1);
    }
}

/// 每一項都過、紀錄卻存不進去：不是 0。開場看不到這次的結果，回 0 會變成裝好重起才驗。
#[test]
fn a_pass_that_was_not_saved_is_not_a_pass() {
    let s = Scene::new("if-needed-unsaved");
    fake_claude(&s.bin, "good");
    // 紀錄先寫到這個暫存檔再換名：放成有東西的資料夾就寫不進去。
    std::fs::create_dir_all(s.paths.root.join(".versions.json.tmp/x")).unwrap();
    let mut run = s.check_if_needed(1000);
    let status = run.wait(Duration::from_secs(300));
    let text = run.text();
    assert_eq!(status.code(), code(exit::TRY_AGAIN), "{text}");
    assert!(text.contains("紀錄沒存成"), "{text}");
}

/// 換版前那道等鎖時被叫停：75，不是 0。0 會被當成驗過、接著裝。
#[test]
fn if_needed_stopped_while_waiting_is_not_a_pass() {
    let s = Scene::new("if-needed-stop");
    let fake = fake_claude(&s.bin, "good");
    seed_passed(&s.paths, &fake, "2.1.346", 1);
    let _held = take_lock_retrying(&s.paths);
    let mut run = s.check_if_needed(60_000);
    run.wait_line(
        "另一個驗 Claude Code 正在跑，等它跑完",
        Duration::from_secs(10),
    );
    let asked = Instant::now();
    run.signal("TERM");
    let status = run.wait(Duration::from_secs(30));
    assert_eq!(status.code(), code(exit::TRY_AGAIN), "{}", run.text());
    // 60 秒的等待沒等滿：拿掉 `wait_lock` 迴圈尾端看停止訊號那段會空轉到等滿才停。
    assert!(asked.elapsed() < Duration::from_secs(30), "{}", run.text());
}

/// 鎖檔開不了（這裡放成資料夾，跟權限、磁碟壞掉同一條路）：換版前那道再等也一樣，馬上以 75 結束，不印「在等」；
/// 控制程式有驗過的就照開、照派工。
#[test]
fn an_unopenable_lock_stops_if_needed_at_once_but_not_the_controller() {
    let s = Scene::new("lock-io");
    let fake = fake_claude(&s.bin, "good");
    let copy = seed_passed(&s.paths, &fake, "2.1.346", 1);
    // 記驗過的紀錄時已經建了鎖檔：換成資料夾。
    let _ = std::fs::remove_file(s.paths.lock());
    std::fs::create_dir_all(s.paths.lock()).unwrap();
    let began = Instant::now();
    let mut check = s.check_if_needed(60_000);
    let status = check.wait(Duration::from_secs(30));
    let text = check.text();
    assert_eq!(status.code(), code(exit::TRY_AGAIN), "{text}");
    assert!(began.elapsed() < Duration::from_secs(30), "{text}");
    assert!(text.contains("開不了"), "{text}");
    assert!(!text.contains("正在跑，等它跑完"), "{text}");
    let mut run = s.run();
    assert_eq!(s.order_program(1, &run), copy.to_string_lossy());
    let text = run.stop();
    assert!(!text.contains(IDLE_HEAD), "{text}");
}

/// 紀錄檔讀不到（這裡放成資料夾，跟權限、磁碟壞掉同一條路）：照開、不驗、不派工，寫是哪個檔。
/// 當成空的會把驗過的全部重驗一次，那是讀得懂但真的空時才該做的事。
#[test]
fn unreadable_record_opens_without_checking() {
    let s = Scene::new("unreadable");
    fake_claude(&s.bin, "good");
    std::fs::create_dir_all(s.paths.record()).unwrap();
    let mut run = s.run();
    run.wait_line("網頁：", Duration::from_secs(10));
    let raw = run.idle_alerts().pop().expect("頁頂要有原因");
    assert!(
        raw.contains(&s.paths.record().display().to_string()),
        "{raw}"
    );
    let text = run.stop();
    assert!(!text.contains("驗 2.1.346："), "{text}");
    assert!(!s.dispatched());
}

/// 一份驗過的都沒有、背景驗沒驗成（API 一直回 529）：照開、不派工、記沒驗成第 1 次、寫幾點再試；
/// 馬上再開：還沒到再試的時間，不重驗。
#[test]
fn check_not_verified_waits_for_the_next_try() {
    let s = Scene::new("not-verified");
    fake_claude(&s.bin, "busy");
    let mut run = s.run();
    run.wait_line(
        "AI 沒在跑：Claude Code 2.1.346 沒驗成",
        Duration::from_secs(300),
    );
    let text = run.stop();
    assert!(
        !text.contains("NotVerified"),
        "不該把程式內部的結構印給人看：{text}"
    );
    let (record, _) = read_record(&s.paths).unwrap();
    assert_eq!(record.unverified["2.1.346"].tries, 1);
    let mut again = s.run();
    again.wait_line("網頁：", Duration::from_secs(10));
    assert!(run.text().contains(&again.idle_alerts()[0]), "重開同一句");
    let text = again.stop();
    assert!(!text.contains("驗 2.1.346："), "{text}");
    assert!(!s.dispatched());
    assert_eq!(
        read_record(&s.paths).unwrap().0.unverified["2.1.346"].tries,
        1
    );
}

/// 紀錄裡驗過、但複製的那份不見了：當成沒驗過、改紀錄，接著在背景驗（這裡用會沒過的假 Claude Code），過之前不派工。
#[test]
fn missing_copy_is_forgotten_then_checked() {
    let s = Scene::new("copy-gone");
    let fake = fake_claude(&s.bin, "broken");
    let copy = seed_passed(&s.paths, &fake, "2.1.346", 1);
    std::fs::remove_dir_all(copy.parent().unwrap()).unwrap();
    let mut run = s.run();
    run.wait_line(
        "AI 沒在跑：Claude Code 2.1.346 沒過",
        Duration::from_secs(300),
    );
    let text = run.stop();
    assert!(
        text.contains("驗過的 Claude Code 2.1.346 複製的那份不見了，當成沒驗過"),
        "{text}"
    );
    assert!(
        text.contains("AI 沒在跑：正在驗 Claude Code 2.1.346"),
        "{text}"
    );
    assert!(!s.dispatched());
    let (record, _) = read_record(&s.paths).unwrap();
    assert!(record.passed.is_empty(), "{record:?}");
    assert_eq!(record.failed.len(), 1);
}

/// 停下之後總結行裡的「共巡 N 輪」。
fn rounds(text: &str) -> u64 {
    let tail = text
        .split("共巡 ")
        .nth(1)
        .unwrap_or_else(|| panic!("沒有總結行：\n{text}"));
    tail.split(' ').next().unwrap().parse().unwrap()
}

/// 空巡要巡過幾輪才算「不派工」：有驗過、有給擋時第一輪就派工（`verified_copy_is_used…` 那支），5 輪是寬裕的。
/// 重來時不像 tests/cli_run.rs 跟著空巡時間放大門檻：這三支只證明巡過幾輪、該派的早就派了，不守巡查間隔。
const QUIET_ROUNDS: u64 = 5;

/// 沒有事會發生要等一段時間才看得出來：開一個新場景，`start` 擺好、起控制程式、等到開場那句，空巡一段時間再停，
/// 總結行要巡過至少 `QUIET_ROUNDS` 輪才算數，不然「沒派工」可能只是還沒輪到。回場景與停下後印的字。
/// 巡不滿不算紅：機器忙時光寫一次資料檔就要 1～4 秒，1.5 秒可能只巡 1 輪。換一個新場景、空巡久一點重來
/// （tests/cli_run.rs `demo_job_prints_only_busy_rounds_and_stops_after_the_round` 同一種做法）；三次都巡不滿才紅。
fn quiet_run(name: &str, start: impl Fn(&Scene) -> Running) -> (Scene, String) {
    let idles = [1500, 6000, 20000];
    for (i, idle) in idles.into_iter().enumerate() {
        let s = Scene::new(&format!("{name}-{i}"));
        let mut run = start(&s);
        std::thread::sleep(Duration::from_millis(idle));
        run.signal("TERM");
        assert_eq!(
            run.wait(Duration::from_secs(10)).code(),
            Some(0),
            "{}",
            run.text()
        );
        let text = run.text();
        let n = rounds(&text);
        if n >= QUIET_ROUNDS {
            return (s, text);
        }
        assert!(
            i + 1 < idles.len(),
            "空巡 {idle} 毫秒只巡了 {n} 輪（要 {QUIET_ROUNDS} 輪），看不出有沒有派工：\n{text}"
        );
        println!("空巡 {idle} 毫秒只巡了 {n} 輪，換新場景空巡久一點重來");
    }
    unreachable!("最後一次巡不滿上面就紅了")
}

/// 沒給 --ai-path-prepend、有驗過的：開場印少了哪道保護與補法，控制程式照跑，但一支 AI 都不起（沒有派工單）。
/// 拿掉 `watch.rs` 第 5.5 步這支會紅。
#[test]
fn missing_prepend_starts_no_ai() {
    let (s, text) = quiet_run("no-prepend", |s| {
        let fake = fake_claude(&s.bin, "good");
        seed_passed(&s.paths, &fake, "2.1.346", 1);
        let mut run = s.run_without_prepend();
        run.wait_line(
            // 開頭那四個字也要：換版腳本靠它認 AI 沒起來。
            &format!("{IDLE_HEAD}少了「新版套件滿 7 天才准裝」那道保護，AI 一支都不起。補法：啟動時加 --ai-path-prepend"),
            Duration::from_secs(10),
        );
        run
    });
    assert!(!text.contains(READY_HEAD), "{text}");
    assert!(
        !run_dir(&runs_dir(&s.db), 1, 1).exists(),
        "沒給擋還派了工：\n{text}"
    );
}

/// 沒給 --ai-path-prepend、一份驗過的都沒有：開場不驗（驗了第 1 項一定不過、還會把這版記成沒過），
/// 照開、一支 AI 都不起；紀錄不動、沒有驗的工人。拿掉 `claude_keeper.rs` 的 `start_idle` 看 `cannot` 那段，這支會紅。
#[test]
fn missing_prepend_and_nothing_verified_skips_the_check() {
    let (s, text) = quiet_run("no-prepend-unverified", |s| {
        fake_claude_version(&s.bin, "good", "2.1.346");
        let mut run = s.run_without_prepend();
        run.wait_line("PATH 上的 2.1.346 先不驗", Duration::from_secs(10));
        assert!(s.alive_checkers().is_empty());
        run
    });
    assert!(!text.contains("驗 2.1.346："), "{text}");
    assert!(!text.contains(READY_HEAD), "{text}");
    assert!(
        !run_dir(&runs_dir(&s.db), 1, 1).exists(),
        "沒給擋還派了工：\n{text}"
    );
    let (record, _) = read_record(&s.paths).unwrap();
    assert!(
        record.passed.is_empty() && record.failed.is_empty(),
        "{record:?}"
    );
}

/// 沒給 --ai-path-prepend、PATH 上是沒驗過的新版：不在背景驗（只印一次原因），紀錄裡不會多一筆沒過。
#[test]
fn missing_prepend_new_version_is_not_checked_in_background() {
    let (s, text) = quiet_run("no-prepend-new", |s| {
        let old = fake_claude_version(&s.bin, "good", "2.1.345");
        seed_passed(&s.paths, &old, "2.1.345", 1);
        s.put_on_path("good", "2.1.346");
        let mut run = s.run_without_prepend();
        run.wait_line(
            "Claude Code 有新版 2.1.346，不在背景驗",
            Duration::from_secs(10),
        );
        assert!(s.alive_checkers().is_empty());
        run
    });
    assert_eq!(text.matches("不在背景驗").count(), 1, "{text}");
    let (record, _) = read_record(&s.paths).unwrap();
    assert!(record.failed.is_empty(), "{record:?}");
    assert!(record.passed("2.1.346").is_none());
}

/// 開著時人手動驗過新版（直接記成驗過）、PATH 換成新版：一兩秒內換過去，之後開的工作用新版那一份，
/// 之前派出去的照舊是舊版那一份。先記驗過再換 PATH：反過來的話背景驗可能先拿走鎖。
#[test]
fn manually_verified_new_version_is_switched_to_while_running() {
    let s = Scene::new("hot-switch");
    let old = fake_claude_version(&s.bin, "good", "2.1.345");
    let old_copy = seed_passed(&s.paths, &old, "2.1.345", 1);
    let mut run = s.run_with(&["--claude-every", "1000"]);
    run.wait_line("驗過的那一份", Duration::from_secs(10));
    assert_eq!(s.order_program(1, &run), old_copy.to_string_lossy());
    let new = fake_claude_version(&s.dir.join("manual"), "good", "2.1.346");
    let new_copy = seed_passed(&s.paths, &new, "2.1.346", 2);
    s.put_on_path("good", "2.1.346");
    run.wait_line("換到 Claude Code 2.1.346", Duration::from_secs(10));
    let job = s.new_job();
    assert_eq!(s.order_program(job, &run), new_copy.to_string_lossy());
    assert_eq!(
        s.order_program(1, &run),
        old_copy.to_string_lossy(),
        "之前的派工單不動"
    );
    run.signal("TERM");
    assert_eq!(
        run.wait(Duration::from_secs(10)).code(),
        Some(0),
        "{}",
        run.text()
    );
    assert!(!run.text().contains("新版在背景驗"), "{}", run.text());
}

/// 開著時 PATH 換成會沒過的新版：背景驗跑完、原因只印一次、繼續用舊版，之後開的工作仍是舊版那一份。
#[test]
fn failing_new_version_is_said_once_and_not_used() {
    let s = Scene::new("hot-broken");
    let old = fake_claude_version(&s.bin, "good", "2.1.345");
    let old_copy = seed_passed(&s.paths, &old, "2.1.345", 1);
    let mut run = s.run_with(&["--claude-every", "1000"]);
    run.wait_line("驗過的那一份", Duration::from_secs(10));
    s.put_on_path("broken", "2.1.346");
    run.wait_line("新版在背景驗", Duration::from_secs(10));
    let said = "Claude Code 2.1.346 沒過第";
    run.wait_line(said, Duration::from_secs(300));
    // 多看幾次版本（每秒一次）：不再印、也不再驗。
    // 固定等：證明不會再印、不會再驗，等的是不該發生的事，沒有訊號可以等到。
    // 3 秒是看版本間隔（--claude-every 1000）的 3 倍。機器慢時看得次數少，只會比較鬆，不會冤枉變紅。
    std::thread::sleep(Duration::from_secs(3));
    let job = s.new_job();
    assert_eq!(s.order_program(job, &run), old_copy.to_string_lossy());
    run.signal("TERM");
    assert_eq!(
        run.wait(Duration::from_secs(10)).code(),
        Some(0),
        "{}",
        run.text()
    );
    let text = run.text();
    assert_eq!(
        text.lines()
            .filter(|l| l.starts_with(said) && l.contains("：先用驗過的 2.1.345"))
            .count(),
        1,
        "{text}"
    );
    assert_eq!(
        text.matches("驗 2.1.346：複製一份").count(),
        1,
        "只驗一次：{text}"
    );
    assert_eq!(read_record(&s.paths).unwrap().0.failed.len(), 1);
}

/// 驗過兩版、刪掉正在用的那一份：退回上一個、程式不停，之後的派工單是上一個那一份。
/// 退回後 PATH 上那版的複製不在了，當成沒驗過、在背景重驗（測試看到這行就 Ctrl-C 收掉）。
#[test]
fn in_use_copy_deleted_falls_back_to_the_previous_one() {
    let s = Scene::new("fallback");
    let old = fake_claude_version(&s.dir.join("old"), "good", "2.1.345");
    let old_copy = seed_passed(&s.paths, &old, "2.1.345", 1);
    let fake = fake_claude(&s.bin, "good");
    let copy = seed_passed(&s.paths, &fake, "2.1.346", 2);
    let mut run = s.run_with(&["--claude-every", "1000"]);
    run.wait_line("驗過的那一份", Duration::from_secs(10));
    std::fs::remove_dir_all(copy.parent().unwrap()).unwrap();
    run.wait_line(
        "正在用的 Claude Code 2.1.346 那一份不見了：退回上一個驗過的 2.1.345",
        Duration::from_secs(10),
    );
    run.wait_line(
        "Claude Code 有新版 2.1.346，還沒驗",
        Duration::from_secs(10),
    );
    let job = s.new_job();
    assert_eq!(s.order_program(job, &run), old_copy.to_string_lossy());
    run.signal("INT");
    assert_eq!(
        run.wait(Duration::from_secs(60)).code(),
        Some(0),
        "{}",
        run.text()
    );
    assert!(s.alive_checkers().is_empty(), "驗的工人沒收掉");
}

/// 資料檔裡升版檢查那則提醒：（原文, 開始時間, 開著沒）照開的順序。
fn check_alerts(db: &std::path::Path) -> Vec<(String, i64, bool)> {
    let conn = rusqlite::Connection::open(db).unwrap();
    conn.prepare(
        "SELECT raw, since, cleared_at IS NULL FROM alerts WHERE kind = 'claude_check' ORDER BY id",
    )
    .unwrap()
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// 開場就看到 PATH 上的新版沒過：資料檔開一則升版檢查的提醒（新首頁頁頂）；重開控制程式還是同一則、開始的時間不變
/// （頁頂「幾分鐘前開始」不歸零）；人手動驗過新版之後再開，開場就收掉。
#[test]
fn failed_new_version_alert_survives_restart_and_clears_once_verified() {
    use foreman::claude_versions::{Failed, write_record};
    let s = Scene::new("alert");
    let old = fake_claude_version(&s.dir.join("old"), "good", "2.1.345");
    seed_passed(&s.paths, &old, "2.1.345", 1);
    let new = fake_claude_version(&s.bin, "good", "2.1.346");
    {
        let held = take_lock_retrying(&s.paths);
        let (mut r, _) = read_record(&s.paths).unwrap();
        r.fail(Failed {
            version: "2.1.346".to_string(),
            at: 2,
            item: 6,
            reason: "背景程式還在".to_string(),
            report: s.paths.reports().join("failed.txt"),
            check_print: check_print(),
        });
        write_record(&held, &s.paths, &r).unwrap();
    }
    let mut since = None;
    for round in 0..2 {
        let mut run = s.run();
        run.wait_line("巡查開始", Duration::from_secs(20));
        run.signal("TERM");
        assert_eq!(
            run.wait(Duration::from_secs(10)).code(),
            Some(0),
            "{}",
            run.text()
        );
        let rows = check_alerts(&s.db);
        assert_eq!(rows.len(), 1, "第 {round} 次開：{rows:?}");
        let (raw, at, open) = &rows[0];
        assert!(*open, "{rows:?}");
        assert!(
            raw.starts_with("Claude Code 2.1.346 沒過第 6 項（背景程式還在）：先用驗過的 2.1.345"),
            "{raw}"
        );
        assert!(
            run.text().contains(raw.as_str()),
            "原文就是印的那行：{}",
            run.text()
        );
        assert_eq!(*since.get_or_insert(*at), *at, "重開後開始的時間不變");
        std::thread::sleep(Duration::from_millis(20));
    }
    seed_passed(&s.paths, &new, "2.1.346", 3);
    let mut run = s.run();
    run.wait_line("巡查開始", Duration::from_secs(20));
    run.signal("TERM");
    assert_eq!(
        run.wait(Duration::from_secs(10)).code(),
        Some(0),
        "{}",
        run.text()
    );
    let rows = check_alerts(&s.db);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(!rows[0].2, "驗過了就收掉：{rows:?}");
}
