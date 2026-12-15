//! `foreman run --ai claude` 開場只用驗過的 Claude Code：有驗過的就用複製的那一份、PATH 上是沒驗過的新版時先用舊版、
//! 一份驗過的都沒有就先在前景驗（過了用、沒過結束碼 78）、驗到一半 Ctrl-C 或被強制砍、正在用的那份被刪掉；
//! 以及派工單裡「AI 怎麼啟動」跟 `claude-check` 驗的時候寫的一樣（`--ai-path-prepend`、關自動更新都在）。
//!
//! 邊界：真的起編好的執行檔、真的經過使用者層 systemd 起工人；Claude Code 是假扮的小腳本（tests/claude_fake/）。
//! 每次起執行檔都把 `HOME` 指到這支測試自己的暫存資料夾。每支結束時把驗的工人與正式工人的開頭底下全部強制砍掉。
//! 保護不到：真的 Claude Code（tests/claude_real.rs）；開著時發現新版、背景驗、中途換版（之後的功能）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_fake;
mod worker_common;

use claude_fake::{
    fake_claude, fake_claude_version, seed_passed, seed_passed_with, take_lock_retrying,
};
use foreman::claude_versions::{Paths, read_record};
use foreman::cmd_claude_check::{Setup, check_print, verify_items};
use foreman::cmd_run::runs_dir;
use foreman::exit;
use foreman::worker::message::{Launch, read_order, run_dir};
use foreman::worker::name::Names;
use foreman::worker::service::{Services, Systemd};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use worker_common::temp_dir;

/// 一支測試的現場：資料檔（含一件一格 AI、馬上開始的工作）、步驟表資料夾、放假 Claude Code 的資料夾、7 天那道擋。
struct Scene {
    dir: PathBuf,
    db: PathBuf,
    bin: PathBuf,
    guard: PathBuf,
    paths: Paths,
}

impl Scene {
    fn new(name: &str) -> Scene {
        let dir = temp_dir(&format!("cli-run-claude-{name}"));
        let db = dir.join("foreman.db");
        let tables = dir.join("tables");
        std::fs::create_dir_all(tables.join("p")).unwrap();
        std::fs::write(
            tables.join("one-ai.toml"),
            "title = \"一格 AI\"\nname = \"one-ai\"\nformat = 1\n\n[[step]]\nid = \"x\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n",
        )
        .unwrap();
        std::fs::write(tables.join("p/a.md"), "做一件事").unwrap();
        let guard = dir.join("guard");
        std::fs::create_dir_all(&guard).unwrap();
        std::fs::write(guard.join("uv"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(guard.join("uv"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let s = Scene {
            bin: dir.join("bin"),
            paths: Paths::for_db(&db),
            dir,
            db,
            guard,
        };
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
        c.env("HOME", &self.dir)
            .env_remove("XDG_DATA_HOME")
            .env("PATH", self.path());
        c
    }

    fn run(&self) -> Running {
        let child = self
            .cmd()
            .args(["run", "--ai", "claude", "--every", "100", "--ledger"])
            .arg(self.dir.join("ledger.log"))
            .arg("--tables")
            .arg(self.dir.join("tables"))
            .arg("--db")
            .arg(&self.db)
            .arg("--ai-path-prepend")
            .arg(&self.guard)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Running::from(child)
    }

    /// 驗的工人共同的開頭。
    fn check_prefix(&self) -> String {
        let runs = self.paths.check().join("runs");
        std::fs::create_dir_all(&runs).unwrap();
        Names::new(&runs).unwrap().all_prefix()
    }

    fn alive_checkers(&self) -> Vec<String> {
        Systemd::default().alive(&self.check_prefix()).unwrap()
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let sys = Systemd::default();
        let mut prefixes = vec![self.check_prefix()];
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
}

impl From<Child> for Running {
    fn from(mut child: Child) -> Running {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        for pipe in [
            Box::new(out) as Box<dyn std::io::Read + Send>,
            Box::new(err) as Box<dyn std::io::Read + Send>,
        ] {
            let sink = Arc::clone(&lines);
            std::thread::spawn(move || {
                for l in BufReader::new(pipe).lines().map_while(Result::ok) {
                    sink.lock().unwrap().push(l);
                }
            });
        }
        Running { child, lines }
    }
}

impl Running {
    fn text(&self) -> String {
        self.lines.lock().unwrap().join("\n")
    }

    /// 等到印出含 `what` 的一行；`limit` 內沒等到就紅。
    fn wait_line(&mut self, what: &str, limit: Duration) {
        let until = Instant::now() + limit;
        while Instant::now() < until {
            if self.text().contains(what) {
                return;
            }
            if let Some(s) = self.child.try_wait().unwrap() {
                std::thread::sleep(Duration::from_millis(200));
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
                std::thread::sleep(Duration::from_millis(200));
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
    let s = Scene::new("verified");
    let fake = fake_claude(&s.bin, "good");
    let copy = seed_passed(&s.paths, &fake, "2.1.346", 1);
    let mut run = s.run();
    run.wait_line("驗過的那一份", Duration::from_secs(10));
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
    let from_run: Launch = read_order(&order_dir).unwrap().unwrap().ai;
    assert_eq!(from_run.argv, vec![copy.to_string_lossy().into_owned()]);
    let path = &from_run.env["PATH"];
    assert_eq!(path, &format!("{}:{}", s.guard.display(), s.path()));
    assert_eq!(from_run.env["DISABLE_AUTOUPDATER"], "1");
    assert!(
        from_run
            .env_remove
            .contains(&"ANTHROPIC_API_KEY".to_string())
    );
    assert!(
        !run.text().contains("沒設 --ai-path-prepend"),
        "{}",
        run.text()
    );

    // claude-check 用同一份 PATH 與那道擋驗同一版（已經驗過，拿那一份驗）：派工單的 AI 啟動設定一樣。
    let setup = Setup {
        exe: PathBuf::from(env!("CARGO_BIN_EXE_foreman")),
        path_env: s.path(),
        prepend: Some(s.guard.to_string_lossy().into_owned()),
        model: "claude-haiku-5-5".to_string(),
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

/// PATH 上是沒驗過的新版、有驗過的舊版：先用舊版、印一行提醒手動驗，不前景驗。
#[test]
fn unverified_new_version_keeps_the_old_one() {
    let s = Scene::new("keep-old");
    let old = fake_claude_version(&s.dir.join("old"), "good", "2.1.345");
    let copy = seed_passed(&s.paths, &old, "2.1.345", 1);
    fake_claude_version(&s.bin, "good", "2.1.347");
    let mut run = s.run();
    run.wait_line("驗過的那一份", Duration::from_secs(10));
    run.signal("TERM");
    assert_eq!(run.wait(Duration::from_secs(10)).code(), Some(0));
    let text = run.text();
    assert!(
        text.contains("Claude Code 有新版 2.1.347，還沒驗：先用驗過的 2.1.345；要換過去先跑 foreman claude-check"),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "真的 Claude Code 2.1.345，驗過的那一份：{}",
            copy.display()
        )),
        "{text}"
    );
    assert!(!text.contains("先驗"), "{text}");
}

/// 一份驗過的都沒有：先在前景驗，每一項都過了用新複製的那一份。
#[test]
fn nothing_verified_checks_first_then_uses_the_copy() {
    let s = Scene::new("check-first");
    fake_claude(&s.bin, "good");
    let mut run = s.run();
    run.wait_line(
        "還沒有驗過的 Claude Code：先驗 2.1.346",
        Duration::from_secs(10),
    );
    run.wait_line("驗過的那一份", Duration::from_secs(400));
    run.signal("TERM");
    assert_eq!(
        run.wait(Duration::from_secs(10)).code(),
        Some(0),
        "{}",
        run.text()
    );
    let text = run.text();
    assert!(text.contains("驗 2.1.346：過了"), "{text}");
    assert!(
        text.contains(&format!(
            "驗過的那一份：{}",
            s.paths.copy("2.1.346").display()
        )),
        "{text}"
    );
    let (record, _) = read_record(&s.paths).unwrap();
    assert_eq!(record.passed.len(), 1);
}

/// 只有用舊檢查驗過的紀錄（學舊程式寫的，沒有檢查指紋）：當成沒驗過，開場先在前景驗同一版，
/// 拿已經複製好的那一份驗，過了記成用現在這套檢查驗過。拿掉 `Record::passed` 比指紋這列會紅（直接用舊紀錄、不先驗）。
#[test]
fn passes_from_an_old_check_are_checked_again() {
    let s = Scene::new("old-print");
    let fake = fake_claude(&s.bin, "good");
    let copy = seed_passed_with(&s.paths, &fake, "2.1.346", 1, "");
    let mut run = s.run();
    run.wait_line(
        "還沒有驗過的 Claude Code：先驗 2.1.346",
        Duration::from_secs(10),
    );
    // 不能等「驗過的那一份」：重驗開頭那行「拿驗過的那一份再驗」也含這幾個字，會在驗到一半就停掉。
    run.wait_line("驗 2.1.346：過了", Duration::from_secs(400));
    run.wait_line("AI 格子交給工人做", Duration::from_secs(10));
    run.signal("TERM");
    assert_eq!(
        run.wait(Duration::from_secs(10)).code(),
        Some(0),
        "{}",
        run.text()
    );
    let text = run.text();
    assert!(text.contains("已經驗過，拿驗過的那一份再驗"), "{text}");
    let (record, _) = read_record(&s.paths).unwrap();
    assert_eq!(record.passed.len(), 1);
    assert_eq!(record.passed[0].path, copy);
    assert_eq!(record.passed[0].check_print, check_print());
}

/// 一份驗過的都沒有、先驗沒過：印原因、結束碼 78，不起 AI 格子。
#[test]
fn nothing_verified_and_check_fails_exits_78() {
    let s = Scene::new("check-fails");
    fake_claude(&s.bin, "broken");
    let mut run = s.run();
    let status = run.wait(Duration::from_secs(300));
    let text = run.text();
    assert_eq!(status.code(), code(exit::CLAUDE_UNTESTED), "{text}");
    assert!(text.contains("沒有驗過，不起 AI 格子"), "{text}");
    assert!(!text.contains("巡查開始"), "{text}");
    assert!(!runs_dir(&s.db).join("j1-r1").exists(), "不該派工");
    let (record, _) = read_record(&s.paths).unwrap();
    assert_eq!(record.failed.len(), 1);
    // 再開一次：沒過的不自動重驗，直接 78。
    let mut again = s.run();
    let status = again.wait(Duration::from_secs(10));
    assert_eq!(
        status.code(),
        code(exit::CLAUDE_UNTESTED),
        "{}",
        again.text()
    );
    assert!(again.text().contains("沒過第"), "{}", again.text());
}

/// 前景驗到一半按 Ctrl-C：結束碼 0、不寫紀錄、驗的工人收掉。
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

/// 前景驗到一半被強制砍：留下的驗的工人，下次開始驗時收掉；紀錄沒寫。
#[test]
fn killed_during_the_check_leftovers_are_swept_next_time() {
    let s = Scene::new("kill");
    fake_claude(&s.bin, "good");
    let mut run = s.run();
    // 第 6 項交了結果還要等 60 秒才收：那段期間一定有驗的工人活著。
    run.wait_line("驗 2.1.346： 5 ", Duration::from_secs(300));
    let until = Instant::now() + Duration::from_secs(30);
    while s.alive_checkers().is_empty() {
        assert!(Instant::now() < until, "沒看到驗的工人：\n{}", run.text());
        std::thread::sleep(Duration::from_millis(100));
    }
    run.signal("KILL");
    run.wait(Duration::from_secs(10));
    assert!(
        !s.alive_checkers().is_empty(),
        "強制砍之後驗的工人應該還在（被砍的程式收不了）"
    );
    assert!(read_record(&s.paths).unwrap().0.passed.is_empty());
    // 換成會沒過的假 Claude Code 再開：一開始驗就先收掉上次留下的。
    fake_claude(&s.bin, "broken");
    let mut again = s.run();
    let status = again.wait(Duration::from_secs(300));
    assert_eq!(
        status.code(),
        code(exit::CLAUDE_UNTESTED),
        "{}",
        again.text()
    );
    assert!(s.alive_checkers().is_empty(), "上次留下的驗的工人沒收掉");
}

/// 跑著的時候正在用的那一份被刪掉：印原因、結束碼 78。
#[test]
fn in_use_copy_deleted_exits_78() {
    let s = Scene::new("deleted");
    let fake = fake_claude(&s.bin, "good");
    let copy = seed_passed(&s.paths, &fake, "2.1.346", 1);
    let mut run = s.run();
    run.wait_line("驗過的那一份", Duration::from_secs(10));
    std::fs::remove_dir_all(copy.parent().unwrap()).unwrap();
    let status = run.wait(Duration::from_secs(10));
    assert_eq!(status.code(), code(exit::CLAUDE_UNTESTED), "{}", run.text());
    assert!(
        run.text().contains("正在用的 Claude Code 那一份不見了"),
        "{}",
        run.text()
    );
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

/// 另一個驗正拿著鎖：開場印一句、結束碼 75，不派工。
#[test]
fn busy_lock_exits_75() {
    let s = Scene::new("lock");
    let fake = fake_claude(&s.bin, "good");
    seed_passed(&s.paths, &fake, "2.1.346", 1);
    let _held = take_lock_retrying(&s.paths);
    let mut run = s.run();
    let status = run.wait(Duration::from_secs(10));
    let text = run.text();
    assert_eq!(status.code(), code(exit::TRY_AGAIN), "{text}");
    assert!(text.contains("等它跑完再開"), "{text}");
    assert!(!text.contains("巡查開始"), "{text}");
}

/// 紀錄檔讀不到（這裡放成資料夾，跟權限、磁碟壞掉同一條路）：結束碼 75、不先驗也不巡；
/// 當成空的會把驗過的全部重驗一次，那是讀得懂但真的空時才該做的事。
#[test]
fn unreadable_record_exits_75() {
    let s = Scene::new("unreadable");
    fake_claude(&s.bin, "good");
    std::fs::create_dir_all(s.paths.record()).unwrap();
    let mut run = s.run();
    let status = run.wait(Duration::from_secs(10));
    let text = run.text();
    assert_eq!(status.code(), code(exit::TRY_AGAIN), "{text}");
    assert!(text.contains("讀不到"), "{text}");
    assert!(!text.contains("先驗"), "{text}");
    assert!(!text.contains("巡查開始"), "{text}");
}

/// 一份驗過的都沒有、先驗沒驗成（API 一直回 529）：結束碼 78、記沒驗成第 1 次；
/// 馬上再開：還沒到再試的時間，不重驗、直接 78。
#[test]
fn check_not_verified_exits_78_and_waits() {
    let s = Scene::new("not-verified");
    fake_claude(&s.bin, "busy");
    let mut run = s.run();
    let status = run.wait(Duration::from_secs(300));
    let text = run.text();
    assert_eq!(status.code(), code(exit::CLAUDE_UNTESTED), "{text}");
    assert!(
        text.contains("沒驗成") && text.contains("沒有驗過，不起 AI 格子"),
        "{text}"
    );
    assert!(
        !text.contains("NotVerified"),
        "不該把程式內部的結構印給人看：{text}"
    );
    let (record, _) = read_record(&s.paths).unwrap();
    assert_eq!(record.unverified["2.1.346"].tries, 1);
    let mut again = s.run();
    let status = again.wait(Duration::from_secs(10));
    let text = again.text();
    assert_eq!(status.code(), code(exit::CLAUDE_UNTESTED), "{text}");
    assert!(!text.contains("先驗"), "{text}");
    assert_eq!(
        read_record(&s.paths).unwrap().0.unverified["2.1.346"].tries,
        1
    );
}

/// 紀錄裡驗過、但複製的那份不見了：當成沒驗過、改紀錄，接著先驗（這裡用會沒過的假 Claude Code，結束碼 78）。
#[test]
fn missing_copy_is_forgotten_then_checked() {
    let s = Scene::new("copy-gone");
    let fake = fake_claude(&s.bin, "broken");
    let copy = seed_passed(&s.paths, &fake, "2.1.346", 1);
    std::fs::remove_dir_all(copy.parent().unwrap()).unwrap();
    let mut run = s.run();
    let status = run.wait(Duration::from_secs(300));
    let text = run.text();
    assert_eq!(status.code(), code(exit::CLAUDE_UNTESTED), "{text}");
    assert!(
        text.contains("驗過的 Claude Code 2.1.346 複製的那份不見了，當成沒驗過"),
        "{text}"
    );
    assert!(text.contains("先驗 2.1.346"), "{text}");
    let (record, _) = read_record(&s.paths).unwrap();
    assert!(record.passed.is_empty(), "{record:?}");
    assert_eq!(record.failed.len(), 1);
}

/// 沒給 --ai-path-prepend：開場印一行提醒。
#[test]
fn missing_prepend_is_mentioned() {
    let s = Scene::new("no-prepend");
    let fake = fake_claude(&s.bin, "good");
    seed_passed(&s.paths, &fake, "2.1.346", 1);
    let child = s
        .cmd()
        .args(["run", "--ai", "claude", "--every", "100", "--ledger"])
        .arg(s.dir.join("ledger.log"))
        .arg("--tables")
        .arg(s.dir.join("tables"))
        .arg("--db")
        .arg(&s.db)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut run = Running::from(child);
    run.wait_line("沒設 --ai-path-prepend", Duration::from_secs(10));
    run.signal("TERM");
    assert_eq!(run.wait(Duration::from_secs(10)).code(), Some(0));
}
