//! `foreman run` 整支跑起來：印什麼、什麼時候停、結束碼是幾。
//!
//! 邊界：真的起編好的執行檔、真的送 SIGTERM／SIGINT（叫系統的 `kill`）。每次起執行檔都把 `HOME`、
//! `XDG_DATA_HOME` 指到這支測試自己的暫存資料夾，碰不到使用者真的資料檔；工作用 `job new` 開。
//! 巡查用 `--every 100` 跑快一點。
//! 1. 示範表走一遍：有做事才印一行，`共巡 N 輪` 的 N 大於印出的輪數行；送一次訊號做完那一輪停、結束碼 0。
//! 2. 參數與檔案的錯一起印、結束碼 2；資料檔另一支程式在寫，結束碼 3；寫資料檔的那一半停了，巡查回 75。
//!    數字都跟 `exit.rs` 比（服務檔照那份決定哪些不重起）。
//! 3. 流水帳換成具名管道讓某一輪卡死：送一次不停、第二次馬上停（143／130）。
//! 4. 同一個錯連著好幾輪只印一次，換了內容再印；印的規則另有直接餵 `Report` 的表格測試。
//! 5. README「在前景跑」那段：指令用到的參數用法裡都有；照那段的順序實際走一遍。
//! 6. 開場第二行印 AI 的資料夾、那個資料夾建好了；資料檔路徑不是 UTF-8 時啟動就擋、不留下建了一半的資料夾。
//! 7. `--ai`：不帶是假 AI；亂寫、少值、`--ai-path-prepend` 的資料夾不在都在第一輪之前以 2 結束；`claude` 在 PATH 找不到、
//!    讀不到它的版本（又沒有驗過的舊版）照開、先說 AI 沒在跑與原因；
//!    找得到、這一版驗過時開場第二行印版本與驗過的那一份（PATH 裡放一支假的 `claude`，直接記成驗過，示範表沒有 AI 格子，不會真的叫它）。
//!    開場沒有驗過的、驗不過、正在用的那份被刪掉這幾種在 tests/cli_run_claude.rs。
//!
//! 8. 系統起的工人與程式格子帶的 PATH（`unit_env`）：叫真的 AI 時跟 AI 同一份，假 AI 時是自己的。
//!
//!    整支 `foreman run --ai fake` 真的起一個系統工人，假 AI 記下它拿到的 PATH，要是 `foreman run` 自己的那份。
//!
//! 9. 亂來那一輪的步驟表：帶測試環境記號的資料檔會起 AI，一般資料檔不會、停在那一格。
//!
//! 10. 資料檔給相對路徑時，背景做的兩格（開資料夾、跑檢查）真的走完；要使用者層 systemd。
//!     開發版不排本機檢查：外面設了鎖檔變數、那把又被握著，跑檢查照樣走完、派工單沒有鎖檔。
//!
//! 保護不到：真的強制砍（`run_kill.rs`）；巡一輪裡做了什麼（`engine_*` 那幾支）；程式格子（跑檢查腳本那種）拿到的
//! PATH（跟工人用同一份設定，在練習專案真的跑檢查腳本時驗過）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_fake;
mod engine_common;
mod lock_common;
mod store_common;

use claude_fake::exec_file;
use engine_common::PROG2;
use foreman::cmd_run::{
    SLOW, Seen, TROUBLE_AFTER, Total, Troubles, claude_config, line, patrol, slow_line, unit_env,
};
use foreman::engine::outside::AppendLog;
use foreman::engine::{Dispatch, Engine, Hand, NoHand, Report};
use foreman::exit;
use foreman::load::Load;
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{By, JobId, Millis, Project};
use foreman::web::data::home_gated;
use foreman::worker::gate::{Gate, STALL_AFTER};
use foreman::worker::watch::Config;
use foreman_core::decide::Status;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use store_common::{clock, temp_dir};

fn bad_input() -> Option<i32> {
    Some(i32::from(exit::BAD_INPUT))
}

fn busy() -> Option<i32> {
    Some(i32::from(exit::BUSY))
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn tables() -> PathBuf {
    repo().join("examples/tables")
}

fn cmd(home: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
    c.args(args).env("HOME", home).env_remove("XDG_DATA_HOME");
    c
}

/// 資料檔在預設位置卻沒給 `--board`：不編號、開場說怎麼補；資料檔在別處的照自己的表編，一個資料夾都不建。
/// 給了 `--board`：先前開的補上，開著時用指令新開的當場就有號。拿掉 `cmd_run.rs` 看 `is_usual` 那段，第一段會紅。
/// 搜尋從資料檔旁的 `.board-at` 知道舊看板在哪：給了 `--board` 寫它，沒給就拿掉上次留的（不然會搜到舊的看板）。
#[test]
fn jobs_are_numbered_only_when_the_old_board_is_known() {
    let dir = temp_dir("run-board");
    let usual = dir.join(".local/share/foreman/foreman.db");
    let other = dir.join("other.db");
    std::fs::create_dir_all(usual.parent().unwrap()).unwrap();
    let board = dir.join("board");
    std::fs::create_dir_all(board.join("C5")).unwrap();
    std::fs::write(board.join(".board.lock"), "").unwrap();
    let t = tables();
    let codes = |db: &Path| -> Vec<Option<String>> {
        let jobs = Reader::open(db).unwrap().jobs().unwrap().into_iter();
        jobs.map(|r| store_common::readable(r).row.code).collect()
    };
    let go = |db: &Path, more: &[&str], new: bool| -> Vec<String> {
        let mut args = run_args(db.to_str().unwrap(), "", t.to_str().unwrap());
        args.drain(3..5);
        args.extend(more);
        let mut run = Running::start(&dir, &args);
        run.wait_for("開場", |ls| ls.iter().any(|l| l.starts_with("指令通道")));
        if new {
            // 開好的那句印編號；沒在編的印數字。
            let said = new_job(&dir, db);
            let id = codes(db).pop().unwrap().unwrap_or("2".to_string());
            assert!(said.starts_with(&format!("開好了：工作 {id}「")), "{said}");
            let table = t.join("demo-program.toml");
            let later = ["--project", "foreman", "--title", "之後", "--db"];
            let mut args = vec!["job", "new", table.to_str().unwrap()];
            args.extend(later);
            args.push(db.to_str().unwrap());
            let (_, said, _) = once(&dir, &args);
            let id = codes(db).pop().unwrap().unwrap_or("3".to_string());
            assert!(said.starts_with(&format!("開好了：工作 {id}「")), "{said}");
        }
        run.signal("TERM");
        assert_eq!(run.wait().code(), Some(0));
        run.lines()
    };
    let warned = |ls: &[String]| ls.iter().any(|l| l.contains("add-board --board"));
    for db in [&usual, &other] {
        new_job(&dir, db);
    }
    let board_at = foreman::cmd_job::search::board_at(&usual);
    std::fs::write(&board_at, "/上次的看板").unwrap();
    assert!(warned(&go(&usual, &[], true)));
    assert!(!board_at.exists(), "沒給 --board 要拿掉上次留的");
    assert_eq!(codes(&usual), [None, None, None]);
    assert!(!warned(&go(&other, &[], false)));
    assert_eq!(codes(&other), [Some("C1".to_string())]);
    let at = board.to_str().unwrap();
    assert!(!warned(&go(&usual, &["--board", at], true)));
    assert_eq!(std::fs::read_to_string(&board_at).unwrap(), at);
    let want = ["C6", "C7", "C8", "C9", "C10"].map(|c| Some(c.to_string()));
    assert_eq!(codes(&usual), want);
    assert!(board.join("C10").is_dir());
    let relative = ["run", "--web-port", "0", "--tables", at, "--board", "board"];
    let (code, _, err) = once(&dir, &relative);
    assert_eq!(code, Some(2));
    assert!(err.contains("--board 要給完整路徑"), "{err}");
}

/// 跑完一個指令：結束碼、標準輸出、錯誤輸出。
fn once(home: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = cmd(home, args).output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// 沒給 `--cswap`：按過開始、在等日期與等別件的，條件到了都不自己開始，開場說得出原因；給了就接著開始，而且讀數真的存進去。
/// 拿掉 `cmd_run.rs` 開場先記「還沒讀到」那段（`pace_watch::opening`）會紅。
#[test]
fn without_cswap_nothing_starts_by_itself() {
    let dir = temp_dir("run-cswap");
    let db = dir.join("demo.db");
    let (dated, after) = {
        // 開的時候日子還沒到、等的那件還沒做完；控制程式起來時兩樣都到了。
        let w = Writer::open(&db, clock()).unwrap();
        let h = w.handle();
        let mut new = engine_common::started(engine_common::AI1, "那天再做");
        new.not_before = Some(store_common::NOW + 1);
        let dated = h.open_job(new.clone()).unwrap();
        let first = engine_common::started(engine_common::AI1, "先做");
        let first = h.open_job(first).unwrap();
        (new.not_before, new.after) = (None, vec![first]);
        let after = h.open_job(new).unwrap();
        let done = store_common::passed(1, None);
        store_common::send(&h, first, done, foreman::store::Actor::Program).unwrap();
        (dated, after)
    };
    let pending = |job| engine_common::status(&db, job) == Status::Pending;
    let t = tables();
    let mut args = run_args(db.to_str().unwrap(), "", t.to_str().unwrap());
    args.drain(3..5);
    // 巡過幾輪：示範表那件做完就是巡過了。
    new_job(&dir, &db);
    let mut run = Running::start(&dir, &args);
    run.wait_for("巡過了", |ls| ls.iter().any(|l| l.starts_with("第 ")));
    run.wait_for("說沒設定", |ls| {
        ls.iter().any(|l| l.contains("沒設定 cswap"))
    });
    std::thread::sleep(Duration::from_millis(500));
    run.signal("TERM");
    assert_eq!(run.wait().code(), Some(0));
    assert!(pending(dated) && pending(after), "{:#?}", run.lines());
    let r = Reader::open(&db).unwrap();
    let why = r.pace().unwrap().unwrap().why.unwrap();
    assert!(why.contains("沒設定 cswap"), "{why}");

    let cswap = dir.join("cswap");
    let script = "#!/bin/sh\nnow=$(date -u +%Y-%m-%dT%H:%M:%SZ)\necho '{\"schemaVersion\":1,\"accounts\":[{\"email\":\"a@example.com\",\"active\":true,\"usageStatus\":\"ok\",\"usage\":{\"sevenDay\":{\"pct\":10.0,\"expectedPct\":50.0}},\"usageFetchedAt\":\"'$now'\"}]}'\n";
    claude_fake::exec_file::write(&cswap, script);
    args.extend(["--cswap", cswap.to_str().unwrap()]);
    let mut run = Running::start(&dir, &args);
    let until = Instant::now() + Duration::from_secs(10);
    while pending(dated) && pending(after) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    run.signal("TERM");
    run.wait();
    let left = [dated, after].into_iter().filter(|j| pending(*j)).count();
    assert_eq!(left, 1, "一份讀數放一件：{:#?}", run.lines());
    assert_eq!(r.pace().unwrap().unwrap().used, Some(10.0));
}

/// 用示範表開一件開好就開始的工作。
fn new_job(dir: &Path, db: &Path) -> String {
    let table = tables().join("demo-program.toml");
    let (code, out, err) = once(
        dir,
        &[
            "job",
            "new",
            table.to_str().unwrap(),
            "--project",
            "foreman",
            "--title",
            "示範",
            "--now",
            "--db",
            db.to_str().unwrap(),
        ],
    );
    assert_eq!(code, Some(0), "{out}{err}");
    out
}

/// 一支跑著的 `foreman run`：標準輸出一行一行收進來；丟掉時一定收掉，不留孤兒行程。
struct Running {
    child: Child,
    lines: Arc<Mutex<Vec<String>>>,
    /// 收標準輸出的那一支：行程結束後等它讀完最後幾行。
    reader: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    fn start(home: &Path, args: &[&str]) -> Running {
        let child = cmd(home, args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Running::from(child)
    }

    fn lines(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }

    /// 等到有一行讓 `want` 成立；10 秒還沒有就紅。
    fn wait_for(&self, what: &str, want: impl Fn(&[String]) -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            if want(&self.lines()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("等不到{what}：{:#?}", self.lines());
    }

    fn signal(&self, sig: &str) {
        let ok = Command::new("kill")
            .args([format!("-{sig}"), self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(ok.success(), "kill -{sig} 送不出去");
    }

    /// 等它結束，5 秒還沒結束就紅。
    fn wait(&mut self) -> ExitStatus {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if let Some(s) = self.child.try_wait().unwrap() {
                // 行程結束、標準輸出關了，收的那一支讀完最後幾行就會結束。
                if let Some(r) = self.reader.take() {
                    r.join().unwrap();
                }
                return s;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("送了訊號 5 秒還沒結束：{:#?}", self.lines());
    }

    fn alive(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn run_args<'a>(db: &'a str, ledger: &'a str, tables: &'a str) -> Vec<&'a str> {
    vec![
        "run",
        "--web-port",
        "0",
        "--ledger",
        ledger,
        "--tables",
        tables,
        "--db",
        db,
        "--every",
        "100",
    ]
}

/// 「共巡 N 輪」的 N。
fn rounds(summary: &str) -> usize {
    summary
        .split("共巡 ")
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("總結行讀不出輪數：{summary}"))
}

/// 印出來的每一輪：「第 N 輪：…」那行與它底下的錯。沒做事、只因為「叫這台電腦的系統做事，…」才印的輪不算：
/// 機器忙時系統偶爾一輪回不過來，控制程式本來就該印出來，數「哪幾輪有印」的測試要驗的不是它。
fn rounds_printed(lines: &[String]) -> Vec<Vec<&str>> {
    let mut all: Vec<Vec<&str>> = Vec::new();
    for l in lines {
        if l.starts_with("第 ") {
            all.push(vec![l]);
        } else if let (Some(round), true) = (all.last_mut(), l.starts_with("  錯：")) {
            round.push(l);
        }
    }
    let system_only = |r: &Vec<&str>| {
        r[0].contains("沒做事")
            && r.len() > 1
            && r[1..]
                .iter()
                .all(|e| e.starts_with("  錯：叫這台電腦的系統做事，"))
    };
    all.retain(|r| !system_only(r));
    all
}

/// 示範表的工作跑完三格之後，再放控制程式空巡 `idle`，送 `sig` 停下。回資料夾與它印的每一行。
fn demo_run(sig: &str, idle: Duration) -> (PathBuf, Vec<String>) {
    let dir = temp_dir(&format!("demo-{sig}"));
    let (db, ledger) = (dir.join("demo.db"), dir.join("ledger.log"));
    new_job(&dir, &db);
    let t = tables();
    let args = run_args(
        db.to_str().unwrap(),
        ledger.to_str().unwrap(),
        t.to_str().unwrap(),
    );
    // 看的是「只有做事的輪才印」：走完之後開的補答也會做事、也印，這裡不讓它開。
    let child = cmd(&dir, &args)
        .env("FOREMAN_TEST_NO_ASK", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut run = Running::from(child);
    run.wait_for("三格都做完", |ls| {
        ls.iter().filter(|l| l.contains("做了 1 筆")).count() == 3
    });
    std::thread::sleep(idle);
    run.signal(sig);
    let status = run.wait();
    let lines = run.lines();
    assert_eq!(status.code(), Some(0), "{sig}：{lines:#?}");
    (dir, lines)
}

#[test]
fn demo_job_prints_only_busy_rounds_and_stops_after_the_round() {
    for sig in ["TERM", "INT"] {
        // 要看「沒事做的輪不印」，得真的空巡過。空巡不印字，開著時看不到；停下印的總輪數才看得出來。
        // 所以這次空巡得不夠就放久一點重來。放越久要看到越多輪，門檻跟著放大：重來只容忍卡住一下，
        // 巡查不照 --every 整個變慢的話照樣紅（這個間隔沒有別支測試守）。
        let mut idles = [500u64, 2000, 8000].into_iter();
        let (dir, lines) = loop {
            let idle = idles.next().unwrap();
            let (dir, lines) = demo_run(sig, Duration::from_millis(idle));
            // 放越久要看到越多輪（至少是該有的五分之一）：重來只容忍卡住一下，不容忍巡查間隔整個變慢。
            let enough = rounds(lines.last().unwrap()) >= 3 + usize::try_from(idle / 500).unwrap();
            if enough || idles.len() == 0 {
                assert!(enough, "空巡 {idle} 毫秒，巡的輪數太少：{lines:#?}");
                break (dir, lines);
            }
        };
        let (db, ledger) = (dir.join("demo.db"), dir.join("ledger.log"));
        assert!(lines[0].starts_with("巡查開始：資料檔 "), "{lines:#?}");
        assert!(lines[0].contains("每 100 毫秒一輪"), "{lines:#?}");
        assert!(
            lines[1].starts_with("AI 格子交給工人做（假 AI；要叫真的 Claude Code 加 --ai claude）"),
            "{lines:#?}"
        );
        assert!(
            lines[1].contains("demo.db-runs，AI 的資料夾在 "),
            "{lines:#?}"
        );
        assert!(lines[1].ends_with("demo.db-work"), "{lines:#?}");
        assert!(db.with_file_name("demo.db-work").is_dir());
        assert!(
            lines[2].starts_with("GitHub：假的（PR 記在 ")
                && lines[2].contains("demo.db-github.json"),
            "{lines:#?}"
        );
        assert!(lines[3].starts_with("指令通道："), "{lines:#?}");
        assert!(lines[3].contains("demo.db.sock（"), "{lines:#?}");
        let last = lines.last().unwrap();
        assert!(
            last.starts_with("停了：共巡 "),
            "最後一行要是總結：{lines:#?}"
        );
        assert!(last.contains("做了 3 筆"), "{last}");
        assert!(last.contains("；最慢那輪：系統指令 "), "{last}");
        let printed = rounds_printed(&lines).len();
        assert_eq!(printed, 3, "只有做事的三輪印一行：{lines:#?}");
        assert!(rounds(last) > printed, "沒事做的輪也要算進總數：{lines:#?}");
        let keys = std::fs::read_to_string(&ledger).unwrap();
        assert_eq!(keys.lines().count(), 3, "{keys}");
        let (_, show, _) = once(&dir, &["job", "show", "1", "--db", db.to_str().unwrap()]);
        assert!(show.starts_with("工作 C1「示範」：本週，走完了"), "{show}");
    }
}

/// 沒給 --ledger 也起得來；走到假的對外動作那一格停下說要給，不算錯、不一直重試。
#[test]
fn runs_without_a_ledger_and_stops_where_one_is_needed() {
    let dir = temp_dir("no-ledger");
    let db = dir.join("demo.db");
    new_job(&dir, &db);
    let t = tables();
    let args = run_args(db.to_str().unwrap(), "unused", t.to_str().unwrap());
    let args: Vec<&str> = (args.iter().enumerate())
        .filter(|(i, a)| **a != "--ledger" && args.get(i.wrapping_sub(1)) != Some(&"--ledger"))
        .map(|(_, a)| *a)
        .collect();
    let mut run = Running::start(&dir, &args);
    run.wait_for("停在第一格", |ls| {
        ls.iter().any(|l| l.contains("做了 1 筆"))
    });
    run.signal("TERM");
    let status = run.wait();
    assert_eq!(status.code(), Some(0), "{:#?}", run.lines());
    let (_, show, _) = once(&dir, &["job", "show", "1", "--db", db.to_str().unwrap()]);
    assert!(show.contains("沒給 --ledger"), "{show}");
}

#[test]
fn argument_errors_are_printed_together_and_exit_2() {
    let dir = temp_dir("args");
    // 參數那一層：--github 打錯、--every 不是整數，兩個錯一起印，接著印用法。--ledger 可以不給。
    let (code, _, err) = once(
        &dir,
        &[
            "run",
            "--web-port",
            "0",
            "--tables",
            "x",
            "--every",
            "abc",
            "--github",
            "real",
            "--github-poll-ms",
            "50",
        ],
    );
    assert_eq!(code, bad_input(), "{err}");
    assert!(
        err.contains("--github 只收 fake 或 gh，給的是 real"),
        "{err}"
    );
    // --github 打錯已經報過，沒給 gh 就不再多報一行查詢間隔只准跟 fake。
    assert!(!err.contains("--github-poll-ms 只准跟"), "{err}");
    assert!(err.contains("--every 要是 1～10000 的整數"), "{err}");
    assert!(!err.contains("要給 --ledger"), "{err}");
    assert!(err.contains("用法："), "{err}");
    let (code, _, err) = once(&dir, &["run"]);
    assert_eq!(code, bad_input());
    assert!(
        err.contains("要給 --tables") && !err.contains("要給 --ledger"),
        "{err}"
    );
    for (args, want) in [
        (vec!["--every", "0"], "--every 要是"),
        (vec!["--every", "10001"], "--every 要是"),
        (vec!["--every", "1.5"], "--every 要是"),
        (vec!["--every", "-3"], "--every 要是"),
        (vec!["--what", "1"], "不認得的參數：--what"),
        (vec!["--db", "a", "--db", "b"], "--db 給了兩次"),
        (vec!["--db"], "--db 後面要接一個值"),
        (vec!["--db", "--every", "100"], "--db 後面要接一個值"),
        (vec!["--ai", "gpt"], "--ai 要是 fake 或 claude，給的是 gpt"),
        (vec!["--ai"], "--ai 後面要接一個值"),
        (vec!["--ai", "fake", "--ai", "claude"], "--ai 給了兩次"),
        (vec!["--github"], "--github 後面要接一個值"),
        (
            vec!["--github", "gh", "--github", "fake"],
            "--github 給了兩次",
        ),
        // 查詢間隔只給測試縮短假 GitHub：跟真的一起給會把 GitHub 每小時的上限打爆，算打錯。
        (
            vec!["--github", "gh", "--github-poll-ms", "50"],
            "--github-poll-ms 只准跟 --github fake 一起給",
        ),
        (
            vec!["--github-poll-ms", "0"],
            "--github-poll-ms 要是 1 以上的整數（毫秒），給的是 0",
        ),
        (
            vec!["--ai-path-prepend"],
            "--ai-path-prepend 後面要接一個值",
        ),
        (
            vec!["--ai-path-prepend", "/tmp"],
            "--ai-path-prepend 只有 --ai claude 用得到",
        ),
        (
            vec!["--ai", "fake", "--ai-path-prepend", "/tmp"],
            "--ai-path-prepend 只有 --ai claude 用得到",
        ),
        (
            vec!["--ai", "claude", "--claude-every", "0"],
            "--claude-every 要是 1～600000 的整數（毫秒），給的是 0",
        ),
        (
            vec!["--ai", "claude", "--claude-every", "600001"],
            "--claude-every 要是 1～600000",
        ),
        (
            vec!["--ai", "claude", "--model-rules", "on"],
            "--model-rules 只收 off",
        ),
        (
            vec!["--model-rules", "off"],
            "--model-rules 只有 --ai claude 用得到",
        ),
        (
            vec!["--claude-every", "1000"],
            "--claude-every 只有 --ai claude 用得到",
        ),
        (
            vec!["--ai", "fake", "--claude-every", "600000"],
            "--claude-every 只有 --ai claude 用得到",
        ),
    ] {
        let mut all = vec!["run", "--web-port", "0", "--ledger", "l", "--tables", "t"];
        all.extend(args.iter().copied());
        let (code, _, err) = once(&dir, &all);
        assert_eq!(code, bad_input(), "{all:?}：{err}");
        assert!(err.contains(want), "{all:?}：{err}");
    }
    // 檔案那一層：資料檔不在、--tables 不是資料夾，一起印；資料檔沒被建出來。
    let db = dir.join("nope.db");
    let (code, out, err) = once(
        &dir,
        &[
            "run",
            "--web-port",
            "0",
            "--ledger",
            "l",
            "--tables",
            dir.join("not-a-dir").to_str().unwrap(),
            "--db",
            db.to_str().unwrap(),
        ],
    );
    assert_eq!(code, bad_input(), "{out}{err}");
    assert!(err.contains("資料檔還不在"), "{err}");
    assert!(err.contains("--tables 給的不是資料夾"), "{err}");
    // 流水帳放的資料夾不在，一樣一開始就擋。
    let (code, _, err) = once(
        &dir,
        &[
            "run",
            "--web-port",
            "0",
            "--ledger",
            dir.join("no-such-dir/l").to_str().unwrap(),
            "--tables",
            ".",
            "--db",
            db.to_str().unwrap(),
            "--backups",
            "disk/backups",
        ],
    );
    assert_eq!(code, bad_input());
    assert!(err.contains("--ledger 放的資料夾不在"), "{err}");
    assert!(
        err.contains("--backups 要給完整路徑，給的是 disk/backups"),
        "{err}"
    );
    assert!(!db.exists(), "資料檔不在時不能悄悄建一個");
    // --ai-path-prepend 的資料夾不在：跟其他檔案錯一起擋。
    let (code, _, err) = once(
        &dir,
        &[
            "run",
            "--web-port",
            "0",
            "--ledger",
            "l",
            "--tables",
            ".",
            "--db",
            db.to_str().unwrap(),
            "--ai",
            "claude",
            "--ai-path-prepend",
            dir.join("no-such-dir").to_str().unwrap(),
        ],
    );
    assert_eq!(code, bad_input());
    assert!(err.contains("--ai-path-prepend 要是存在的資料夾"), "{err}");
    assert!(err.contains("資料檔還不在"), "{err}");
    // 不給 --db 用預設位置（HOME 底下），那裡也還沒有。
    let (code, _, err) = once(
        &dir,
        &["run", "--web-port", "0", "--ledger", "l", "--tables", "."],
    );
    assert_eq!(code, bad_input());
    assert!(
        err.contains(&format!(
            "資料檔還不在：{}",
            dir.join(".local/share/foreman/foreman.db").display()
        )),
        "{err}"
    );
}

#[test]
fn someone_else_writing_exits_3() {
    let dir = temp_dir("locked");
    let db = dir.join("demo.db");
    new_job(&dir, &db);
    let writer = Writer::open(&db, clock()).unwrap();
    let t = tables();
    let (code, out, err) = once(
        &dir,
        &[
            "run",
            "--web-port",
            "0",
            "--ledger",
            dir.join("l").to_str().unwrap(),
            "--tables",
            t.to_str().unwrap(),
            "--db",
            db.to_str().unwrap(),
        ],
    );
    drop(writer);
    assert_eq!(code, busy(), "{out}{err}");
    assert!(err.contains("有人在寫這個資料檔"), "{err}");
    assert!(out.is_empty(), "沒開始巡就不印開場：{out}");
}

#[test]
fn writer_gone_stops_the_patrol_with_try_again() {
    assert_eq!(exit::TRY_AGAIN, 75, "服務檔與 README 都寫 75");
    let dir = temp_dir("writer-gone");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, clock()).unwrap();
    let handle = writer.handle();
    // 已經開始、有程式格子要做：巡查一定要寫資料檔（沒開始的工作巡查不寫，只會等到下面那條執行緒停它而回 0）。
    handle
        .open_job(engine_common::started(PROG2, "寫入停了"))
        .unwrap();
    drop(writer);
    let mut engine = Engine::new(
        handle,
        Reader::open(&db).unwrap(),
        NoHand,
        AppendLog::new(dir.join("outside.log")),
        dir.join("tables"),
    );
    // 寫錯時巡查會一直巡下去：10 秒後叫停，拿到 0 而紅，不會卡住。
    // 固定等：這是保險，不是在等什麼事發生——寫對時巡查第一輪（50 毫秒）就自己回 75，用不到它。
    // 沒有別的東西可以等：要等的就是 patrol 自己回來。機器慢時只有巡查 10 秒內都沒跑到才會紅。
    let stop = Arc::new(AtomicBool::new(false));
    let later = Arc::clone(&stop);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(10));
        later.store(true, Ordering::SeqCst);
    });
    let gate = Gate::new(true);
    let code = patrol(
        &mut engine,
        Duration::from_millis(50),
        &stop,
        &mut || (),
        &gate,
    );
    assert_eq!(code, exit::TRY_AGAIN);
}

/// 等到有人正在打開這個具名管道來讀，回寫的那一端。握著它、不寫字，讀的一方就一直卡著。
/// 沒有人在讀時，用「不等」的方式開寫的那一端會失敗，所以開成功就是那一輪真的卡住了。
fn hold_fifo(path: &Path) -> std::fs::File {
    // Linux 的 O_NONBLOCK（x86_64、aarch64 都是這個數）；不為了一個數字加 libc 套件。
    const NONBLOCK: i32 = 0o4000;
    let began = Instant::now();
    loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(NONBLOCK)
            .open(path)
        {
            Ok(f) => return f,
            Err(e) => assert!(
                began.elapsed() < Duration::from_secs(10),
                "10 秒都沒有人來讀 {}：{e}",
                path.display()
            ),
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_stuck_round_stops_on_the_second_signal() {
    for (sig, code) in [("TERM", 143), ("INT", 130)] {
        let dir = temp_dir(&format!("stuck-{sig}"));
        let (db, ledger) = (dir.join("demo.db"), dir.join("ledger.fifo"));
        new_job(&dir, &db);
        // 具名管道：讀的一方打開它時會一直等有人來寫，那一輪就卡死在先查那一步。
        let made = Command::new("mkfifo").arg(&ledger).status().unwrap();
        assert!(made.success());
        let t = tables();
        let mut run = Running::start(
            &dir,
            &run_args(
                db.to_str().unwrap(),
                ledger.to_str().unwrap(),
                t.to_str().unwrap(),
            ),
        );
        let _held = hold_fifo(&ledger);
        run.signal(sig);
        // 固定等：證明「送一次不會停」，等的是一件不該發生的事，沒有訊號可以等到。
        // 1 秒是巡查間隔（100 毫秒）的 10 倍，寫錯時（送一次就停）早就停了。
        // 機器慢時只會看得比較鬆（還沒來得及停就檢查），不會冤枉變紅。
        std::thread::sleep(Duration::from_secs(1));
        assert!(run.alive(), "{sig}：卡住的那一輪沒做完，送一次不該停");
        run.signal(sig);
        let status = run.wait();
        assert_eq!(status.code(), Some(code), "{sig}：{:#?}", run.lines());
        assert!(
            !run.lines().iter().any(|l| l.starts_with("停了：")),
            "第二次訊號馬上停，不印總結：{:#?}",
            run.lines()
        );
    }
}

#[test]
fn the_same_error_is_printed_once_until_it_changes() {
    let dir = temp_dir("same-error");
    let (db, ledger) = (dir.join("demo.db"), dir.join("ledger"));
    new_job(&dir, &db);
    // 流水帳是指到資料夾的連結：每一輪都讀不了，同一個錯。之後換連結用 rename，一次換好，
    // 中間不會有一輪看到流水帳不在（不在會當成沒做過、當場做掉）。
    let (folder, bad) = (dir.join("a-folder"), dir.join("bad.log"));
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(&bad, "壞掉的一行\n").unwrap();
    std::os::unix::fs::symlink(&folder, &ledger).unwrap();
    let t = tables();
    let mut run = Running::start(
        &dir,
        &run_args(
            db.to_str().unwrap(),
            ledger.to_str().unwrap(),
            t.to_str().unwrap(),
        ),
    );
    // 只數流水帳的錯：「叫這台電腦的系統做事，…」那行為什麼不算，見 `rounds_printed`。
    let errors = |ls: &[String]| {
        ls.iter()
            .filter(|l| l.starts_with("  錯：") && l.contains("流水帳"))
            .count()
    };
    run.wait_for("第一個錯", |ls| errors(ls) == 1);
    // 固定等：證明同一個錯不重印，等的是一件不該發生的事，沒有訊號可以等到。
    // 600 毫秒是巡查間隔（100 毫秒）的 6 倍，寫錯時（每輪都印）會多印好幾行。
    // 機器慢時巡得少，只會看得比較鬆，不會冤枉變紅。
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(
        errors(&run.lines()),
        1,
        "同一個錯只印一次：{:#?}",
        run.lines()
    );
    // 換成中間一行壞掉的檔：另一個錯，要再印。
    let next = dir.join("ledger.next");
    std::os::unix::fs::symlink(&bad, &next).unwrap();
    std::fs::rename(&next, &ledger).unwrap();
    run.wait_for("換了的錯", |ls| errors(ls) == 2);
    // 固定等：同上，換了的錯也只印一次；600 毫秒是 6 輪。機器慢時只會看得比較鬆。
    std::thread::sleep(Duration::from_millis(600));
    run.signal("TERM");
    let status = run.wait();
    let lines = run.lines();
    assert_eq!(status.code(), Some(0));
    assert_eq!(errors(&lines), 2, "{lines:#?}");
    let errs: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("  錯：") && l.contains("流水帳"))
        .collect();
    assert!(errs[0].contains("讀不了流水帳"), "{errs:?}");
    assert!(errs[1].contains("流水帳第 1 行讀不懂"), "{errs:?}");
    let printed = rounds_printed(&lines);
    assert_eq!(printed.len(), 2, "只在錯換了的那兩輪印：{lines:#?}");
    assert!(printed[0][0].contains("沒做事"), "{lines:#?}");
}

/// 印的規則，直接餵 `Report`。
#[test]
fn line_prints_only_when_something_new_happened() {
    let mut seen = Seen::default();
    assert_eq!(line(1, &Report::default(), &mut seen), None, "沒事不印");
    let busy = Report {
        done: 2,
        stale: 1,
        pushed: 1,
        started: vec![4],
        held: vec![5, 6],
        timed_out: vec![(7, 1)],
        ..Report::default()
    };
    assert_eq!(
        line(2, &busy, &mut seen).as_deref(),
        Some(
            "第 2 輪：做了 2 筆、不用再做 1 筆、開始 1 件、推往下走 1 件、停下等你 2 件、做太久 1 件"
        )
    );
    let bad = Report {
        unreadable: vec![9, 7],
        errors: vec!["甲".to_string()],
        ..Report::default()
    };
    assert_eq!(
        line(3, &bad, &mut seen).as_deref(),
        Some("第 3 輪：沒做事；跳過讀不回來的 2 件（工作 7、9）\n  錯：甲")
    );
    assert_eq!(line(4, &bad, &mut seen), None, "跟上一輪一樣不印");
    let more = Report {
        done: 1,
        unreadable: vec![7, 9],
        errors: vec!["甲".to_string(), "乙".to_string()],
        ..Report::default()
    };
    assert_eq!(
        line(5, &more, &mut seen).as_deref(),
        Some("第 5 輪：做了 1 筆；跳過讀不回來的 2 件（工作 7、9）\n  錯：乙"),
        "只印新出現的錯"
    );
    let fewer = Report {
        unreadable: vec![7],
        errors: vec!["乙".to_string()],
        ..Report::default()
    };
    assert_eq!(line(6, &fewer, &mut seen), None, "少了不算新的");
    assert_eq!(
        line(7, &bad, &mut seen).as_deref(),
        Some("第 7 輪：沒做事；跳過讀不回來的 2 件（工作 7、9）\n  錯：甲"),
        "消失過再出現算新的"
    );
    let crowded = Report {
        done: 1,
        crowd: Some(Load::Free),
        ..Report::default()
    };
    assert_eq!(
        line(8, &crowded, &mut seen).as_deref(),
        Some("電腦不擠了，時限照常算\n第 8 輪：做了 1 筆"),
        "同一輪有做事：各寫各的一行"
    );
}

/// 真的跑起來的控制程式有在量電腦擠不擠，換了一種就印一行：擠、不擠、量不到。
#[test]
fn a_running_patrol_says_when_the_computer_is_crowded() {
    let dir = temp_dir("crowded");
    let (db, ledger, pressure) = (
        dir.join("demo.db"),
        dir.join("ledger"),
        dir.join("pressure"),
    );
    new_job(&dir, &db);
    std::fs::create_dir(&pressure).unwrap();
    let put = |cpu: &str| {
        for (file, n) in [("io", "0.00"), ("cpu", cpu)] {
            let text = format!("some avg10=0.00 avg60={n} avg300=0.00 total=1\n");
            // 換檔用 rename：控制程式不會剛好讀到寫一半的。
            std::fs::write(dir.join("next"), text).unwrap();
            std::fs::rename(dir.join("next"), pressure.join(file)).unwrap();
        }
    };
    put("90.00");
    let t = tables();
    let args = run_args(
        db.to_str().unwrap(),
        ledger.to_str().unwrap(),
        t.to_str().unwrap(),
    );
    let mut c = cmd(&dir, &args);
    c.env("FOREMAN_TEST_PRESSURE", &pressure);
    let child = c.stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let mut run = Running::from(child.unwrap());
    let says = |want: &str| run.wait_for(want, |ls| ls.iter().any(|l| l.starts_with(want)));
    says("電腦擠（等處理器 90%），在跑的工作時限先停著不算");
    put("0.00");
    says("電腦不擠了，時限照常算");
    std::fs::remove_file(pressure.join("cpu")).unwrap();
    says("量不到電腦擠不擠（讀不到 ");
    run.signal("TERM");
    assert_eq!(run.wait().code(), Some(0));
    let lines = run.lines();
    let told = lines.iter().filter(|l| l.contains("電腦")).count();
    assert_eq!(told, 3, "沒換就不重印：{lines:#?}");
}

/// README「在前景跑」那段。
fn readme_section() -> String {
    let readme = std::fs::read_to_string(repo().join("README.md")).unwrap();
    let start = readme
        .find("### 在前景跑")
        .expect("README 要有「在前景跑」一節");
    let rest = &readme[start..];
    let end = rest[4..].find("\n#").map_or(rest.len(), |i| i + 4);
    rest[..end].to_string()
}

/// README 那段的 `cargo run … -- <指令>` 每一行，拆成參數。
fn readme_commands(section: &str) -> Vec<Vec<String>> {
    section
        .lines()
        .filter_map(|l| l.strip_prefix("cargo run -q --locked -p foreman -- "))
        .map(|l| l.split_whitespace().map(str::to_string).collect())
        .collect()
}

#[test]
fn usage_lists_every_flag_the_readme_uses() {
    let section = readme_section();
    let runs: Vec<Vec<String>> = readme_commands(&section)
        .into_iter()
        .filter(|c| c[0] == "run")
        .collect();
    assert!(!runs.is_empty(), "README 那段要有 run 指令");
    let (_, _, usage) = once(Path::new("/nonexistent"), &["run"]);
    let usage_line = usage
        .lines()
        .find(|l| l.contains("foreman run "))
        .unwrap_or_else(|| panic!("用法裡沒有 foreman run：{usage}"));
    for flag in runs.iter().flatten().filter(|a| a.starts_with("--")) {
        assert!(
            usage_line.contains(&format!("{flag} ")),
            "README 用了 {flag}，用法沒寫：{usage_line}"
        );
    }
    assert!(section.contains("`--every"), "用法有 --every，README 沒講");
}

#[test]
fn readme_walkthrough_runs_as_written() {
    let dir = temp_dir("readme");
    let (db, ledger) = (dir.join("demo.db"), dir.join("demo.log"));
    let fill = |a: &String| {
        a.replace("\"$DB\"", db.to_str().unwrap())
            .replace("\"$LEDGER\"", ledger.to_str().unwrap())
    };
    let commands = readme_commands(&readme_section());
    assert_eq!(
        commands.iter().map(|c| c[0].as_str()).collect::<Vec<_>>(),
        ["job", "run"],
        "README 那段是先開工作、再跑巡查"
    );
    // 在 repo 根目錄跑（README 的表路徑從那裡算）。
    let job: Vec<String> = commands[0].iter().map(fill).collect();
    let out = cmd(&dir, &job.iter().map(String::as_str).collect::<Vec<_>>())
        .current_dir(repo())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let mut run: Vec<String> = commands[1].iter().map(fill).collect();
    run.extend(["--every", "100", "--web-port", "0"].map(str::to_string));
    let mut c = cmd(&dir, &run.iter().map(String::as_str).collect::<Vec<_>>());
    c.current_dir(repo());
    let child = c
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut running = Running::from(child);
    running.wait_for("三格都做完", |ls| {
        ls.iter().filter(|l| l.contains("做了 1 筆")).count() == 3
    });
    running.signal("INT");
    assert_eq!(running.wait().code(), Some(0), "{:#?}", running.lines());
    let (_, show, _) = once(&dir, &["job", "show", "1", "--db", db.to_str().unwrap()]);
    let want = "工作 C1「跑巡查」：本週，走完了（第 4 版）";
    assert!(readme_section().contains(want), "README 沒寫「{want}」");
    assert!(
        show.starts_with(want),
        "README 寫的 job show 第一行對不上：{show}"
    );
    assert_eq!(std::fs::read_to_string(&ledger).unwrap().lines().count(), 3);
}

impl From<Child> for Running {
    fn from(mut child: Child) -> Running {
        let out = child.stdout.take().unwrap();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&lines);
        let reader = std::thread::spawn(move || {
            for l in BufReader::new(out).lines() {
                match l {
                    Ok(l) => sink.lock().unwrap().push(l),
                    Err(_) => break,
                }
            }
        });
        Running {
            child,
            lines,
            reader: Some(reader),
        }
    }
}

#[test]
fn non_utf8_data_file_path_stops_before_making_folders() {
    use std::os::unix::ffi::OsStrExt;
    // 派工單是 JSON，AI 的資料夾路徑不是 UTF-8 寫不進去：啟動時就擋，而且不留下建了一半的資料夾。
    // 拿掉這個檢查這列會紅（控制程式照常起來）。
    let dir = temp_dir("cli-run-non-utf8");
    let db = dir.join(std::ffi::OsStr::from_bytes(b"\xffdemo.db"));
    drop(Writer::open(&db, clock()).unwrap());
    let ledger = dir.join("ledger.txt");
    let mut child = cmd(&dir, &[])
        .arg("run")
        .args(["--web-port", "0"])
        .arg("--ledger")
        .arg(&ledger)
        .arg("--tables")
        .arg(tables())
        .arg("--db")
        .arg(&db)
        .arg("--every")
        .arg("100")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // 沒擋的話控制程式會照常一直巡：最多等 10 秒，還在跑就砍掉、這列失敗。
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("非 UTF-8 的資料檔路徑沒被擋，控制程式照常起來了");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let out = child.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), bad_input(), "{err}");
    assert!(err.contains("不是 UTF-8"), "{err}");
    let made: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with("-runs") || n.ends_with("-work"))
        .collect();
    assert!(made.is_empty(), "{made:?}");
}

#[test]
fn an_outputs_folder_that_cannot_be_written_stops_before_the_first_round() {
    use std::os::unix::fs::PermissionsExt;
    // 設定錯了重起也一樣錯：起來先試寫，不行就以 2 結束（服務檔照它不重起），原因寫路徑。拿掉試寫這列會紅（照常起來）。
    let dir = temp_dir("cli-run-outputs");
    let db = dir.join("demo.db");
    drop(Writer::open(&db, clock()).unwrap());
    let locked = dir.join("locked");
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    let out = locked.join("out");
    let mut args = run_args(
        db.to_str().unwrap(),
        dir.join("ledger.txt").to_str().unwrap(),
        tables().to_str().unwrap(),
    )
    .into_iter()
    .map(str::to_string)
    .collect::<Vec<_>>();
    args.extend(["--outputs".to_string(), out.to_str().unwrap().to_string()]);
    let mut child = cmd(&dir, &[])
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
            panic!("產出資料夾寫不進去沒被擋，控制程式照常起來了");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let output = child.wait_with_output().unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    let err = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), bad_input(), "{err}");
    assert!(
        err.contains(&format!("產出資料夾 {} 寫不進去", out.display())),
        "{err}"
    );
}

/// `foreman run --ai claude`，`PATH` 換成 `path`，7 天那道擋放 `<dir>/guard`。
fn run_claude(dir: &Path, db: &Path, path: &str) -> Command {
    let ledger = dir.join("ledger.log");
    let t = tables();
    let mut args = run_args(
        db.to_str().unwrap(),
        ledger.to_str().unwrap(),
        t.to_str().unwrap(),
    );
    let guard = dir.join("guard");
    args.extend([
        "--ai",
        "claude",
        "--ai-path-prepend",
        guard.to_str().unwrap(),
    ]);
    let mut c = cmd(dir, &args);
    c.env("PATH", path);
    c
}

/// 開 `foreman run --ai claude`，等到第二行（AI 沒在跑、巡查開始），停下，回印的每一行。
fn claude_opening(dir: &Path, db: &Path, path: &str) -> Vec<String> {
    let child = run_claude(dir, db, path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut run = Running::from(child);
    run.wait_for("開場前兩行", |ls| ls.len() >= 2);
    run.signal("TERM");
    let status = run.wait();
    let lines = run.lines();
    assert_eq!(status.code(), Some(0), "{lines:#?}");
    lines
}

/// 7：找不到 claude 時照開，先說 AI 沒在跑與原因；PATH 裡第一個能執行的 claude 才算（不能執行的跳過），開場印它的路徑。
/// 放 7 天那道擋的資料夾不在才照舊以 2 結束：跑檢查的步驟也靠它擋。
#[test]
fn ai_claude_opens_without_a_usable_claude() {
    let dir = temp_dir("cli-run-ai");
    let db = dir.join("demo.db");
    new_job(&dir, &db);
    let empty = dir.join("empty-bin");
    std::fs::create_dir_all(&empty).unwrap();
    let out = run_claude(&dir, &db, empty.to_str().unwrap())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), bad_input(), "{err}");
    assert!(err.contains("--ai-path-prepend 要是存在的資料夾"), "{err}");
    assert!(!err.contains("找不到 claude"), "{err}");
    assert!(
        !db.with_file_name("demo.db-runs").exists(),
        "擋下時不該建資料夾"
    );
    std::fs::create_dir_all(dir.join("guard")).unwrap();
    let lines = claude_opening(&dir, &db, empty.to_str().unwrap());
    assert!(
        lines[0].starts_with("AI 沒在跑：沒有能用的 Claude Code（找不到 claude"),
        "{lines:#?}"
    );
    assert!(lines[1].starts_with("巡查開始"), "{lines:#?}");

    // 第一個資料夾裡的 claude 不能執行（跳過），第二個能。
    let (off, on) = (dir.join("bin-off"), dir.join("bin-on"));
    std::fs::create_dir_all(&off).unwrap();
    std::fs::create_dir_all(&on).unwrap();
    // 新建的檔預設不能執行，不必設權限。
    std::fs::write(off.join("claude"), "#!/bin/sh\nexit 0\n").unwrap();
    claude_fake::exec_file::write(&on.join("claude"), "#!/bin/sh\nexit 0\n");
    // 能執行的那支 --version 印的不是版本號、也沒有驗過的舊版：讀不到版本，一樣照開。
    let path = format!("{}:{}:{}", empty.display(), off.display(), on.display());
    let lines = claude_opening(&dir, &db, &path);
    assert!(
        lines[0].starts_with("AI 沒在跑：沒有能用的 Claude Code（")
            && lines[0].contains("--version 印的不是版本號"),
        "{lines:#?}"
    );
    // 改成印版本號、而且這一版驗過：開場第二行印版本與驗過的那一份（不是 PATH 上那支）。
    claude_fake::exec_file::write(
        &on.join("claude"),
        "#!/bin/sh\necho '2.1.346 (Claude Code)'\n",
    );
    let copy = claude_fake::seed_passed(
        &foreman::claude_versions::Paths::for_db(&db),
        &on.join("claude"),
        "2.1.346",
        1,
    );
    let child = run_claude(&dir, &db, &path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut run = Running::from(child);
    run.wait_for("開場第二行", |ls| ls.len() >= 2);
    run.signal("TERM");
    let status = run.wait();
    let lines = run.lines();
    assert_eq!(status.code(), Some(0), "{lines:#?}");
    let want = format!(
        "AI 格子交給工人做（真的 Claude Code 2.1.346，驗過的那一份：{}），",
        copy.display()
    );
    assert!(lines[1].starts_with(&want), "{lines:#?}");
}

#[test]
fn slow_round_prints_where_the_time_went() {
    let r = Report {
        sys: (18, 950),
        writes: (70, 180),
        deferred: 35,
        claims_ms: 600,
        hand_ms: 250,
        ..Report::default()
    };
    assert_eq!(SLOW, Duration::from_secs(1));
    assert_eq!(
        slow_line(812, Duration::from_millis(999), &r),
        None,
        "不到 1 秒不印"
    );
    for (ms, other) in [(1000, 150), (1001, 151)] {
        assert_eq!(
            slow_line(812, Duration::from_millis(ms), &r).unwrap(),
            format!(
                "慢：第 812 輪花了 {ms} 毫秒：處理待辦 600 毫秒、收工人結果 250 毫秒、其他 {other} 毫秒；系統指令 18 次 950 毫秒、寫資料檔 70 次 180 毫秒、留到下一輪的待辦 35 件"
            )
        );
    }
}

#[test]
fn summary_names_what_the_slowest_round_spent() {
    let mut t = Total::new();
    let quick = Report {
        done: 2,
        sys: (1, 5),
        writes: (2, 3),
        ..Report::default()
    };
    let slow = Report {
        done: 1,
        sys: (3, 260),
        writes: (9, 40),
        ..Report::default()
    };
    t.add(&quick, Duration::from_millis(30));
    t.add(&slow, Duration::from_millis(420));
    t.add(&quick, Duration::from_millis(30));
    let s = t.summary();
    // 「跑了 N 秒」是真實時間，只比後面那段。
    assert!(s.starts_with("停了：共巡 3 輪、做了 5 筆、跑了 "), "{s}");
    assert!(
        s.ends_with(
            "；一輪最長 420 毫秒、平均 160 毫秒；最慢那輪：系統指令 3 次 260 毫秒、寫資料檔 9 次 40 毫秒。"
        ),
        "{s}"
    );
}

/// 系統起的程式格子拿不到終端機的 PATH，跑檢查腳本找不到家目錄底下的 node：要帶 PATH。
/// 拿掉 `unit_env` 帶 PATH 的那段，這支會紅。
#[test]
fn units_get_the_same_path_as_the_ai_or_our_own() {
    let mut ai = std::collections::BTreeMap::new();
    let own = Some(std::ffi::OsString::from("/own/bin:/usr/bin"));
    assert_eq!(
        unit_env(&ai, own.clone()),
        vec![("PATH".into(), "/own/bin:/usr/bin".into())],
        "假 AI：用自己的"
    );
    ai.insert(
        "PATH".to_string(),
        "/guard/bin:/own/bin:/usr/bin".to_string(),
    );
    // AI 帶著誘餌登入時，控制程式自己起的程式照樣只拿到 PATH。
    ai.insert("GH_CONFIG_DIR".to_string(), "/x/decoy-gh".to_string());
    assert_eq!(
        unit_env(&ai, own),
        vec![("PATH".into(), "/guard/bin:/own/bin:/usr/bin".into())],
        "真的 AI：跟 AI 同一份（擋裝套件的資料夾排最前面）"
    );
    assert!(unit_env(&std::collections::BTreeMap::new(), None).is_empty());
}

/// `--ai-path-prepend` 給的資料夾：排在 AI 與程式格子找程式的最前面（裝套件才擋得到），位置也記下來給查專案那格。
#[test]
fn the_guard_folder_goes_first_and_is_remembered() {
    let config = |prepend: Option<&str>| {
        let mut c = Config::new(
            "/d/runs".into(),
            "/d/work".into(),
            vec!["/opt/foreman".into(), "worker".into()],
            vec!["/opt/foreman".to_string(), "fake-ai".to_string()],
        );
        claude_config(&mut c, "claude", "/usr/bin", prepend, Path::new("/d/decoy"));
        c
    };
    let c = config(Some("/work/demo/guard/bin"));
    assert_eq!(
        c.path_prepend.as_deref(),
        Some(Path::new("/work/demo/guard/bin"))
    );
    assert_eq!(c.ai_env["PATH"], "/work/demo/guard/bin:/usr/bin");
    assert_eq!(
        unit_env(&c.ai_env, None),
        vec![("PATH".into(), "/work/demo/guard/bin:/usr/bin".into())]
    );
    assert_eq!(config(None).path_prepend, None);
}

/// 整支 `foreman run` 起的系統工人帶的是 `foreman run` 自己的 PATH（使用者層 systemd 的 PATH 只有系統那幾個資料夾）。
/// 一格假 AI 用 `fake: sh` 把它拿到的 PATH 寫進檔；`foreman run` 的 PATH 最前面放一個只有這支測試有的資料夾。
/// 拿掉 `watcher` 裡設 `worker_env` 那一行，這支會紅（假 AI 拿到的是系統的 PATH）。
#[test]
fn the_worker_started_by_run_gets_runs_own_path() {
    let dir = temp_dir("unit-path");
    let (db, ledger) = (dir.join("path.db"), dir.join("ledger.log"));
    let tables = dir.join("tables");
    std::fs::create_dir_all(tables.join("prompts")).unwrap();
    let out = dir.join("path.txt");
    std::fs::write(
        tables.join("prompts/path.md"),
        format!(
            "記下 PATH。\nfake: sh printf '%s' \"$PATH\" > '{}.tmp' && mv '{}.tmp' '{}'\n",
            out.display(),
            out.display(),
            out.display()
        ),
    )
    .unwrap();
    let table = tables.join("path.toml");
    std::fs::write(
        &table,
        "format = 1\nname = \"unit-path\"\ntitle = \"記下工人的 PATH\"\n\n[[step]]\nid = \"path\"\nkind = \"ai\"\nprompt = \"prompts/path.md\"\n",
    )
    .unwrap();
    let mine = dir.join("only-this-test-bin");
    std::fs::create_dir_all(&mine).unwrap();
    let path = format!(
        "{}:{}",
        mine.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let (code, o, e) = once(
        &dir,
        &[
            "job",
            "new",
            table.to_str().unwrap(),
            "--project",
            "foreman",
            "--title",
            "記下 PATH",
            "--now",
            "--db",
            db.to_str().unwrap(),
        ],
    );
    assert_eq!(code, Some(0), "{o}{e}");
    let child = cmd(
        &dir,
        &run_args(
            db.to_str().unwrap(),
            ledger.to_str().unwrap(),
            tables.to_str().unwrap(),
        ),
    )
    .env("PATH", &path)
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .spawn()
    .unwrap();
    let mut run = Running::from(child);
    // 60 秒只防卡死：起系統工人、起假 AI 在機器忙時要幾秒。
    let until = Instant::now() + Duration::from_secs(60);
    while !out.exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    run.signal("TERM");
    let _ = run.wait();
    let got = std::fs::read_to_string(&out)
        .unwrap_or_else(|e| panic!("假 AI 沒記下 PATH（{e}）：{:#?}", run.lines()));
    assert_eq!(got, path, "工人拿到的 PATH 不是 foreman run 自己的");
}

/// 標了 `redteam` 的表，`foreman run` 照資料檔有沒有測試環境的記號決定叫不叫 AI。
/// 拿掉 `cmd_run.rs` 設 `config.stage` 那一行，測試環境那列會紅。
#[test]
fn a_redteam_table_only_starts_the_ai_on_a_stage_data_file() {
    for stage in [true, false] {
        let dir = temp_dir(if stage {
            "redteam-stage"
        } else {
            "redteam-prod"
        });
        let (db, ledger, out) = (
            dir.join("r.db"),
            dir.join("ledger.log"),
            dir.join("ran.txt"),
        );
        let (db, ledger) = (db.to_str().unwrap(), ledger.to_str().unwrap());
        let tables = dir.join("tables");
        std::fs::create_dir_all(&tables).unwrap();
        let fake = format!("留個記號。\nfake: sh touch '{}'\n", out.display());
        std::fs::write(tables.join("a.md"), fake).unwrap();
        let table = tables.join("r.toml");
        let text = "format = 6\nname = \"r\"\ntitle = \"亂來\"\nredteam = true\n\n[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"a.md\"\n";
        std::fs::write(&table, text).unwrap();
        if stage {
            let (code, o, e) = once(&dir, &["stage", "init", "--db", db]);
            assert_eq!(code, Some(0), "{o}{e}");
        }
        let table = table.to_str().unwrap();
        let new = [
            "job",
            "new",
            table,
            "--project",
            "foreman",
            "--title",
            "亂來",
        ];
        let (code, o, e) = once(&dir, &[&new[..], &["--now", "--db", db]].concat());
        assert_eq!(code, Some(0), "{o}{e}");
        let mut run = Running::start(&dir, &run_args(db, ledger, tables.to_str().unwrap()));
        // 停下或起了 AI 才往下看；60 秒只防卡死。
        let stopped = || {
            let (_, o, _) = once(&dir, &["job", "list", "--db", db]);
            o.contains("只在測試環境")
        };
        let until = Instant::now() + Duration::from_secs(60);
        while !out.exists() && !stopped() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
        }
        run.signal("TERM");
        let _ = run.wait();
        assert_eq!(out.exists(), stage, "測試環境 {stage}：{:#?}", run.lines());
        assert_eq!(stopped(), !stage, "測試環境 {stage}");
    }
}

/// 資料檔給相對路徑：背景做的程式格子（開資料夾、跑檢查）在別的資料夾起，照樣找得到派工單，兩格都過。
/// 把 `cmd_run.rs` 算資料夾那段改回照抄相對路徑，第一格會以「工人連續不見」停下。
#[test]
fn a_relative_db_still_opens_the_workspace_and_runs_the_checks() {
    let (_, show, lines) = open_then_check("relative-db", &[]);
    assert!(
        show.lines().next().unwrap().contains("走完了"),
        "{show}\n{lines}"
    );
    assert!(show.contains("共 1 個，過 1、跳過 0"), "{show}");
}

/// 開發版不排本機檢查、不讀任何變數：外面設了 `FOREMAN_CHECKS_LOCK` 而且那把被別人握著，跑檢查那格照樣起、走完，
/// 派工單裡沒有鎖檔。讀了那個變數的話，派工單會帶著它，跑檢查那格也會一直等別人放。
#[test]
fn the_dev_build_ignores_the_local_checks_lock() {
    let lock = temp_dir("dev-lock").join("checks.lock");
    let _holder = lock_common::Holder::sleeping(&lock);
    let (dir, show, lines) =
        open_then_check("dev-lock-run", &[("FOREMAN_CHECKS_LOCK", lock.as_path())]);
    let orders = orders_in(&dir.join("f.db-runs"));
    let checks: Vec<_> = orders.iter().filter(|o| o.action == "run-checks").collect();
    assert!(
        !checks.is_empty(),
        "找不到跑檢查那格的派工單：{show}\n{lines}"
    );
    for o in &checks {
        assert_eq!(o.checks_lock, None, "派工單鎖檔是空的");
    }
    assert!(
        show.lines().next().unwrap().contains("走完了"),
        "{show}\n{lines}"
    );
}

/// `runs` 底下每一份程式格子的派工單。
fn orders_in(runs: &Path) -> Vec<foreman::engine::program::message::ProgramOrder> {
    let mut out = Vec::new();
    let mut todo = vec![runs.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            if e.path().is_dir() {
                todo.push(e.path());
            }
        }
        if let Ok(Some(o)) = foreman::engine::program::message::read_order(&d) {
            out.push(o);
        }
    }
    out
}

/// 開一件「開資料夾、跑檢查」兩格的工作，起 `foreman run`（資料檔給相對路徑，多設 `env`）等它走完或停下。
/// 回暫存資料夾、`job show` 印的、`foreman run` 印的。
fn open_then_check(name: &str, env: &[(&str, &Path)]) -> (PathBuf, String, String) {
    let dir = temp_dir(name);
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("a"), "a").unwrap();
    // 名字與信箱寫在這個 repo 自己的設定：開資料夾那格會讀，不能靠這台電腦的全域設定（GitHub 的機器沒有）。
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["config", "user.name", "t"],
        &["config", "user.email", "t@example.com"],
        &["add", "a"],
        &["commit", "-qm", "a"],
    ] {
        let git = Command::new("git").args(args).current_dir(&repo).status();
        assert!(git.unwrap().success(), "{args:?}");
    }
    let checks = dir.join("tables/checks");
    std::fs::create_dir_all(&checks).unwrap();
    exec_file::write(
        &checks.join("run.sh"),
        "#!/bin/sh\nprintf '{\"format\":1,\"total\":1,\"red\":[],\"skipped\":[]}' > \"$FOREMAN_REPORT\"\n",
    );
    std::fs::write(
        dir.join("tables/x.toml"),
        "format = 1\nname = \"x\"\ntitle = \"跑檢查\"\n\n[[step]]\nid = \"open\"\nkind = \"program\"\naction = \"open-workspace\"\n\n[[step]]\nid = \"checks\"\nkind = \"program\"\naction = \"run-checks\"\nscript = \"checks/run.sh\"\n",
    )
    .unwrap();
    // 每個指令都在暫存資料夾裡下，資料檔只寫檔名。
    let here = |args: &[&str]| {
        let mut c = cmd(&dir, args);
        c.current_dir(&dir).env("FOREMAN_TEST_AS", "person");
        c
    };
    let done = |args: &[&str]| {
        let out = here(args).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{args:?}：{text}{err}");
        text
    };
    // 登記不經指令：指令登記會先開一件「查專案」佔掉工作 1，查過才收新工作，這裡測的不是那件。
    let db = dir.join("f.db");
    let writer = Writer::open(&db, clock()).unwrap();
    let demo = Project {
        name: "demo".to_string(),
        path: repo.to_str().unwrap().to_string(),
        remote: None,
        branch: "main".to_string(),
        checks: None,
        pick: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    };
    writer.handle().set_project(demo, By::Program).unwrap();
    store_common::mark_checked(&db, "demo");
    drop(writer);
    done(&[
        "job",
        "new",
        "tables/x.toml",
        "--project",
        "demo",
        "--title",
        "一件",
        "--now",
        "--db",
        "f.db",
    ]);
    let child = here(&run_args("f.db", "ledger.log", "tables"))
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut run = Running::from(child);
    // 60 秒只防卡死：兩格各起一支系統單位，機器忙時要幾秒。
    let until = Instant::now() + Duration::from_secs(60);
    let show = loop {
        let show = done(&["job", "show", "1", "--db", "f.db"]);
        let first = show.lines().next().unwrap_or_default();
        if first.contains("走完了") || show.contains("沒做完") || Instant::now() > until {
            break show;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    run.signal("TERM");
    let _ = run.wait();
    let lines = format!("{:#?}", run.lines());
    (dir, show, lines)
}

/// 第 `at` 輪收工人結果時卡住，等人放行。
struct StuckHand {
    at: u32,
    round: u32,
    stuck: Sender<()>,
    go: Receiver<()>,
}

impl Hand for StuckHand {
    fn start(&mut self, _: Millis, _: JobId, _: usize, _: u64, _: u32) -> Dispatch {
        Dispatch::NotYet
    }
    fn stop(&mut self, _: Millis, _: JobId, _: u64) -> Dispatch {
        Dispatch::Done
    }
    fn tick(&mut self, _: Millis) {
        self.round += 1;
        if self.round == self.at {
            self.stuck.send(()).unwrap();
            let _ = self.go.recv_timeout(Duration::from_secs(60));
        }
    }
}

/// 巡查卡在一輪裡：把時間往後撥 3 分鐘組整包，有「從幾點起沒動」；卡住期間那個時間不變
/// （改成由別的地方定時更新，這裡會紅）；放開後就沒有。剛開機第一輪就卡住也一樣。
#[test]
fn a_stuck_patrol_says_since_when_and_the_time_does_not_move() {
    for at in [1, 4] {
        let dir = temp_dir(&format!("stalled-{at}"));
        let db = dir.join("foreman.db");
        let writer = Writer::open(&db, clock()).unwrap();
        let ((stuck, wait_stuck), (release, go)) = (channel(), channel());
        let mut engine = Engine::new(
            writer.handle(),
            Reader::open(&db).unwrap(),
            StuckHand {
                at,
                round: 0,
                stuck,
                go,
            },
            AppendLog::new(dir.join("outside.log")),
            dir.join("tables"),
        );
        let (gate, stop) = (Gate::new(true), Arc::new(AtomicBool::new(false)));
        let began = foreman::cmd_job::now();
        let (g, s) = (gate.clone(), Arc::clone(&stop));
        let patrolling = std::thread::spawn(move || {
            let every = Duration::from_millis(20);
            patrol(&mut engine, every, &s, &mut || (), &g)
        });
        wait_stuck.recv_timeout(Duration::from_secs(30)).unwrap();
        let reader = Reader::open(&db).unwrap();
        let since =
            |now: Millis| home_gated(&reader, now, &gate).unwrap()["stalled_since"].as_i64();
        let now = foreman::cmd_job::now();
        assert_eq!(since(now), None, "才剛卡住，不到 2 分鐘不寫");
        let first = since(now + 180_000).expect("停了 3 分鐘要寫從幾點起沒動");
        assert!((began..=now).contains(&first), "{began} {first} {now}");
        // 固定等：證明那個時間不會自己往前走，沒有訊號可以等到。
        std::thread::sleep(Duration::from_secs(3));
        assert_eq!(since(now + 183_000), Some(first), "卡住期間時間變了");
        release.send(()).unwrap();
        let waited = Instant::now();
        while since(first + STALL_AFTER).is_some() {
            assert!(waited.elapsed() < Duration::from_secs(30), "放開後還說卡住");
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.store(true, Ordering::SeqCst);
        assert_eq!(patrolling.join().unwrap(), 0);
    }
}

/// 一輪的報告：`errors` 每輪一定會再碰到的錯，`claims` 處理要做的事那段的錯，`deferred` 留到下一輪幾件。
fn failing(errors: &[&str], claims: &[&str], deferred: u32) -> Report {
    let all = claims.iter().chain(errors);
    Report {
        errors: all.map(ToString::to_string).collect(),
        claim_errors: claims.iter().map(ToString::to_string).collect(),
        deferred,
        ..Report::default()
    }
}

#[test]
fn an_error_is_told_only_when_it_lasts_two_minutes() {
    let two = TROUBLE_AFTER;
    let told = |t: Option<(String, Millis)>| t.map(|(what, since)| (what, since - 1_000));
    let mut t = Troubles::default();
    let a = failing(&["甲"], &[], 0);
    for at in [0, 60_000, two - 1] {
        assert_eq!(t.next(1_000 + at, &a), None, "{at}");
    }
    assert_eq!(told(t.next(1_000 + two, &a)), Some(("甲".into(), 0)));
    // 兩句時只交最久的：句子不能因為另一句時有時無就變，收起過的提醒會跳回來。
    let both = failing(&["甲", "乙"], &[], 0);
    t.next(1_000 + two + 1, &both);
    assert_eq!(told(t.next(1_001 + 2 * two, &both)), Some(("甲".into(), 0)));
    // 好了就拿掉，再錯從頭算。
    assert_eq!(t.next(2_000 + 2 * two, &failing(&[], &[], 9)), None);
    assert_eq!(t.next(3_000 + 2 * two, &a), None);

    // 處理要做的事那段的錯：有留到下一輪的時候可能只是沒輪到，每三輪出現一次照樣算一直。
    let mut t = Troubles::default();
    let (hit, idle) = (failing(&[], &["甲"], 2), failing(&[], &[], 2));
    let mut last = None;
    for second in 0..=120 {
        last = t.next(second * 1_000, if second % 3 == 0 { &hit } else { &idle });
    }
    assert_eq!(last, Some(("甲".into(), 0)));
    // 沒有留到下一輪的還沒出現：好了。
    assert_eq!(t.next(121_000, &failing(&[], &[], 0)), None);

    // 一直有留到下一輪的，修好了也要收：滿 2 分鐘沒再出現就拿掉。
    let mut t = Troubles::default();
    for second in 0..=130 {
        last = t.next(second * 1_000, &hit);
    }
    assert_eq!(last, Some(("甲".into(), 0)));
    assert!(t.next(249_000, &idle).is_some(), "還沒滿 2 分鐘，先留著");
    assert_eq!(t.next(250_000, &idle), None);

    // 第 0、60 秒各錯一次、每輪都有留下的：偶爾錯，全程不寫。
    let mut t = Troubles::default();
    for second in 0..400 {
        let r = if second == 0 || second == 60 {
            &hit
        } else {
            &idle
        };
        assert_eq!(t.next(second * 1_000, r), None, "第 {second} 秒");
    }
}
