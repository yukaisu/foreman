//! 背景驗與正式工作在同一支控制程式裡並存（`foreman run --ai claude` 開著時驗新版）：驗的工人與正式工人同時活著時
//! 強制砍掉控制程式，再開：開場收掉上次驗的工人、正式工人被接回、兩件正式工作都做完、版本紀錄沒寫半套；
//! 背景重驗跑完後換到新版。
//!
//! 邊界：真的起編好的執行檔、真的經過使用者層 systemd 起兩套工人；Claude Code 是假扮的小腳本（tests/claude_fake/），
//! 新版驗的是完整的每一項（只跑部分項不會記成驗過，就測不到換版），約 25 秒（第 6 項的等待縮短過，見 `cmd`）。
//! 每次起執行檔都把 `HOME` 指到這支測試的暫存資料夾。
//! 保護不到：真的 Claude Code（tests/claude_real.rs）；什麼時候看版本、只印一次、退回（tests/claude_keeper.rs）；
//! 上次的驗的工人是開場那一步收的、還是背景重驗開始時收的，這裡分不出來（兩步都會收），守「開場先收」的是
//! tests/cli_run_claude.rs 被砍那列（第二次開不用驗）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_fake;
mod worker_common;

use claude_fake::{fake_claude_version, seed_passed};
use foreman::claude_versions::{Paths, read_record};
use foreman::cmd_run::{runs_dir, work_dir};
use foreman::store::ProcId;
use foreman::store::read::Reader;
use foreman::worker::message::run_dir;
use foreman::worker::service::{Services, Systemd};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use worker_common::{prefix_before_start, temp_dir, wait_until};

/// 正式工作的題目：假扮的 Claude Code 看到 `go.txt` 就一直等那個檔出現，兩邊工人才會同時活著一段時間。
const WAIT_PROMPT: &str = "等 go.txt 出現再交";

struct Scene {
    dir: PathBuf,
    db: PathBuf,
    bin: PathBuf,
    paths: Paths,
    /// 驗的工人共同的開頭。開控制程式之前算一次存起來：名字只由 `check/runs` 的位置算，控制程式背景驗開始時
    /// 把整個 `check/` 刪掉重建，位置不變、開頭也不變；測試若每次問都自己去建 `check/runs`，會跟刪掉重建撞到
    /// （建到一半資料夾被刪，回「File exists」；或刪到一半被測試建回，控制程式清不掉 `check/`）。
    check_prefix: String,
    /// 正式工人共同的開頭，同樣開場算一次。
    work_prefix: String,
}

impl Scene {
    fn new() -> Scene {
        let dir = temp_dir("check-alongside");
        let tables = dir.join("tables");
        std::fs::create_dir_all(tables.join("p")).unwrap();
        std::fs::write(
            tables.join("wait.toml"),
            "title = \"等檔\"\nname = \"wait\"\nformat = 1\n\n[[step]]\nid = \"x\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n",
        )
        .unwrap();
        std::fs::write(tables.join("p/a.md"), WAIT_PROMPT).unwrap();
        // 看電腦放行讀這幾個檔：一律當成很閒。讀真的那台忙的時候，第二件正式工作會等 10 分鐘才起。
        for file in ["io", "cpu"] {
            std::fs::write(
                dir.join(file),
                "some avg10=0.00 avg60=0.00 avg300=0.00 total=1\n",
            )
            .unwrap();
        }
        std::fs::write(
            dir.join("meminfo"),
            "MemTotal: 100 kB\nMemAvailable: 90 kB\n",
        )
        .unwrap();
        // 7 天那道擋：沒給的話控制程式一支 AI 都不起、也不在背景驗。
        let guard = dir.join("guard");
        std::fs::create_dir_all(&guard).unwrap();
        worker_common::exec_file::write(&guard.join("uv"), "#!/bin/sh\n");
        let db = dir.join("foreman.db");
        let paths = Paths::for_db(&db);
        let s = Scene {
            bin: dir.join("bin"),
            check_prefix: prefix_before_start(&paths.check().join("runs")),
            work_prefix: prefix_before_start(&runs_dir(&db)),
            paths,
            dir,
            db,
        };
        for title in ["一", "二"] {
            let out = s
                .cmd()
                .args(["job", "new"])
                .arg(tables.join("wait.toml"))
                .args(["--project", "foreman", "--title", title, "--now", "--db"])
                .arg(&s.db)
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
        }
        s
    }

    fn cmd(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
        // 第 6 項正式等 60 秒，這裡縮成 15 秒：驗的工人大半時間只在這段等待裡活著，要趁這時候砍控制程式，
        // 再短的話慢機器上可能還沒砍、驗就跑完了。守真的 60 秒的是 tests/claude_check.rs。
        c.env("FOREMAN_TEST_LINGER_MS", "15000");
        c.env("FOREMAN_TEST_PRESSURE", &self.dir)
            .env("FOREMAN_TEST_MEMINFO", self.dir.join("meminfo"));
        claude_fake::put_handbook(&self.bin);
        c.env("HOME", &self.dir)
            .env_remove("XDG_DATA_HOME")
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            // 升版檢查第 13 項與編輯器偵測讀的登記資料夾：在背景驗的那支假 Claude Code（`self.bin`）寫在它旁邊的
            // sessions/（`claude_fake`）。沒給的話讀 `HOME` 底下的 .claude/sessions，找不到登記、第 13 項沒過。
            .env("CLAUDE_CONFIG_DIR", &self.bin);
        c
    }

    fn run(&self) -> Running {
        let child = self
            .cmd()
            .args([
                "run",
                "--web-port",
                "0",
                "--ai",
                "claude",
                "--every",
                "100",
                "--claude-every",
                "1000",
            ])
            .arg("--ledger")
            .arg(self.dir.join("ledger.log"))
            .arg("--tables")
            .arg(self.dir.join("tables"))
            .arg("--db")
            .arg(&self.db)
            .arg("--ai-path-prepend")
            .arg(self.bin.with_file_name("guard"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Running::from(child)
    }

    /// 資料檔記下的正式工人主程序，排法同 `procs`。系統裡看得到工人之後，控制程式還要再記一筆「是哪一支」才接得回；
    /// 在那之前砍掉，重開會認不得。
    fn recorded(&self) -> Vec<ProcId> {
        let reader = Reader::open(&self.db).unwrap();
        let mut all: Vec<ProcId> = [1, 2]
            .into_iter()
            .flat_map(|job| reader.runs(job).unwrap())
            .filter_map(|r| r.proc)
            .collect();
        all.sort_by_key(|p| (p.pid, p.started));
        all
    }

    /// 開頭是 `prefix` 的工人與它們的主程序（程序編號＋啟動時間，認得出是不是同一支）。
    fn procs(&self, prefix: &str) -> Vec<ProcId> {
        let mut all: Vec<ProcId> = Systemd::default()
            .procs(prefix)
            .unwrap_or_default()
            .into_values()
            .collect();
        all.sort_by_key(|p| (p.pid, p.started));
        all
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let sys = Systemd::default();
        for p in [&self.check_prefix, &self.work_prefix] {
            for u in sys.alive(p).unwrap_or_default() {
                let _ = sys.kill(&u);
            }
        }
    }
}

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

    fn wait_line(&mut self, what: &str, limit: Duration) {
        let until = Instant::now() + limit;
        while Instant::now() < until {
            if self.text().contains(what) {
                return;
            }
            if let Some(s) = self.child.try_wait().unwrap() {
                panic!("結束了（{s}）還沒印「{what}」：\n{}", self.text());
            }
            std::thread::sleep(Duration::from_millis(100));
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

    fn wait(&mut self, limit: Duration) -> Option<i32> {
        let until = Instant::now() + limit;
        while Instant::now() < until {
            if let Some(s) = self.child.try_wait().unwrap() {
                self.read_all();
                return s.code();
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

#[test]
fn killed_while_both_kinds_of_workers_run_then_restart_cleans_up_and_switches() {
    let s = Scene::new();
    let old = fake_claude_version(&s.dir.join("old"), "good", "2.1.345");
    seed_passed(&s.paths, &old, "2.1.345", 1);
    fake_claude_version(&s.bin, "good", "2.1.346");
    let before = read_record(&s.paths).unwrap().0;

    let mut run = s.run();
    run.wait_line("新版在背景驗", Duration::from_secs(20));
    // 等到兩件正式工作的工人與驗的工人同時活著。
    let until = Instant::now() + Duration::from_secs(120);
    let (checkers, workers) = loop {
        let (c, w) = (s.procs(&s.check_prefix), s.procs(&s.work_prefix));
        if !c.is_empty() && w.len() == 2 && s.recorded() == w {
            break (c, w);
        }
        assert!(
            Instant::now() < until,
            "沒等到兩邊工人同時活著（驗的 {c:?}、正式 {w:?}）：\n{}",
            run.text()
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    // 兩件一起開始，叫 AI 要隔 5 秒放一件（`worker/queue.rs`）：這裡只抓 2 秒，留給系統起程式的快慢差。
    // `cmd_run.rs` 沒把排隊打開的話兩件同一輪就起，這裡會紅。
    let apart = workers[0].started.abs_diff(workers[1].started);
    assert!(apart >= 2_000_000, "兩件正式工作只差 {apart} 微秒就起了");
    run.signal("KILL");
    run.wait(Duration::from_secs(10));
    assert_eq!(
        s.procs(&s.work_prefix),
        workers,
        "強制砍之後正式工人照樣在跑"
    );
    assert_eq!(
        read_record(&s.paths).unwrap(),
        (before.clone(), None),
        "紀錄沒寫半套"
    );

    let mut again = s.run();
    again.wait_line("巡查開始", Duration::from_secs(20));
    // 上次的驗的工人（同一支程序）一個都不在。之後背景重驗會起新的，名字可能一樣、程序不一樣。
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let left: Vec<ProcId> = s
            .procs(&s.check_prefix)
            .into_iter()
            .filter(|p| checkers.contains(p))
            .collect();
        if left.is_empty() {
            break;
        }
        assert!(
            Instant::now() < until,
            "上次的驗的工人沒收掉：{left:?}\n{}",
            again.text()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    again.wait_line("接回工人 2 個", Duration::from_secs(20));
    assert_eq!(s.procs(&s.work_prefix), workers, "正式工人是接回、不是重起");
    for job in [1, 2] {
        std::fs::write(work_dir(&s.db).join(format!("j{job}")).join("go.txt"), "go").unwrap();
    }
    let until = Instant::now() + Duration::from_secs(60);
    for job in [1, 2] {
        let result = run_dir(&runs_dir(&s.db), job, 1).join("result.json");
        while !result.exists() {
            assert!(
                Instant::now() < until,
                "工作 {job} 沒做完：\n{}",
                again.text()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    again.wait_line("換到 Claude Code 2.1.346", Duration::from_secs(400));
    again.signal("TERM");
    assert_eq!(
        again.wait(Duration::from_secs(60)),
        Some(0),
        "{}",
        again.text()
    );
    let (record, note) = read_record(&s.paths).unwrap();
    assert_eq!(note, None);
    assert!(record.passed("2.1.346").is_some(), "{record:?}");
    assert!(s.procs(&s.check_prefix).is_empty(), "驗的工人沒收掉");
}
