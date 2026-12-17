//! 配對、按鈕的門、`foreman web pair|off`：真的起 `foreman run`，從外面用連線與指令試。
//!
//! 取碼的指令要在終端機裡下：用系統的 `script` 給它一個。測試常常就是在 Claude Code 裡跑，所以每次都拿掉那幾個
//! 環境變數、另給一個假的 `/proc`（`FOREMAN_TEST_PROC`，只有開發建置認），該擋的那幾項再各自加回來。
//!
//! 保護不到：AI 自己連指令通道要碼、直接改資料檔塞鑰匙（擋不住，歸「退不回的動作要你點頭」那一關）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_common;
mod store_common;

use foreman::cmd_web::under_claude;
use foreman::inbox::door::Door;
use http_common::{home, post};
use serde_json::{Value, json};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use store_common::{clock, open_writer, temp_dir};

const BIN: &str = env!("CARGO_BIN_EXE_foreman");
/// 這幾個在的話取碼一定被擋；測試自己可能就在這種環境裡跑。
const AI_VARS: [&str; 3] = ["CLAUDECODE", "FOREMAN_JOB", "FOREMAN_RUN"];

/// 起子程式與在這支程式裡開資料檔輪流來：剛分出去、還沒換成別的程式的那一瞬間，子程式也握著這裡開著的鎖檔，
/// 別的測試起的控制程式就會以為有人在寫。（同 `cli_job_inbox.rs` 的 `forking`。）
static FORKING: Mutex<()> = Mutex::new(());
fn forking() -> MutexGuard<'static, ()> {
    FORKING.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Site {
    dir: PathBuf,
    db: PathBuf,
}

/// 跑著的控制程式；測試中途紅了也一定收掉。
struct Daemon {
    child: Child,
    out: PathBuf,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Daemon {
    /// 客氣地請它停、等它結束。
    fn stop(mut self) {
        let pid = self.child.id().to_string();
        let sent = {
            let _guard = forking();
            Command::new("kill").args(["-TERM", &pid]).status().unwrap()
        };
        assert!(sent.success());
        assert!(self.child.wait().unwrap().success());
    }
    fn said(&self) -> String {
        std::fs::read_to_string(&self.out).unwrap()
    }
}

impl Site {
    fn new(name: &str) -> Site {
        let dir = temp_dir(name);
        std::fs::create_dir_all(dir.join("t")).unwrap();
        std::fs::create_dir_all(dir.join("proc")).unwrap();
        {
            let _guard = forking();
            drop(open_writer(&dir));
        }
        let db = dir.join("foreman.db");
        Site { dir, db }
    }

    /// 起控制程式（標準輸出、錯誤輸出都收進同一個檔），等到印出「網頁」那行；回它與那行。
    fn run(&self, port: &str) -> (Daemon, String) {
        let out = self.dir.join("run.out");
        let file = std::fs::File::options()
            .create(true)
            .append(true)
            .open(&out)
            .unwrap();
        let from = std::fs::read_to_string(&out).unwrap().len();
        let guard = forking();
        let child = Command::new(BIN)
            .args(["run", "--web-port", port, "--every", "100", "--ledger"])
            .arg(self.dir.join("ledger"))
            .arg("--tables")
            .arg(self.dir.join("t"))
            .arg("--db")
            .arg(&self.db)
            .stdout(file.try_clone().unwrap())
            .stderr(file)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        drop(guard);
        let d = Daemon { child, out };
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let said = d.said();
            if let Some(line) = said[from..]
                .lines()
                .find(|l| l.starts_with("網頁") && said.ends_with('\n'))
            {
                return (d, line.to_string());
            }
            assert!(Instant::now() < until, "沒等到「網頁」那行：{said}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn up(&self) -> (Daemon, SocketAddr) {
        let (d, line) = self.run("0");
        let at = line
            .strip_prefix("網頁：http://")
            .and_then(|l| l.strip_suffix('/'))
            .unwrap_or_else(|| panic!("這行不是網址：{line}"));
        (d, at.parse().unwrap())
    }

    /// 在終端機裡下 `foreman web <what>`，另加 `vars`。回（結束碼, 畫面上的字）。
    fn web(&self, what: &str, vars: &[(&str, &str)]) -> (i32, String) {
        let line = format!("'{BIN}' web {what} --db '{}'", self.db.display());
        let mut c = Command::new("script");
        c.args(["-qec", &line, "/dev/null"]);
        self.finish(c, vars)
    }

    fn finish(&self, mut c: Command, vars: &[(&str, &str)]) -> (i32, String) {
        for v in AI_VARS {
            c.env_remove(v);
        }
        c.env("FOREMAN_TEST_PROC", self.dir.join("proc"))
            .envs(vars.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = {
            let _guard = forking();
            c.spawn().unwrap()
        };
        let out = child.wait_with_output().unwrap();
        let both = [out.stdout, out.stderr].concat();
        (
            out.status.code().unwrap(),
            String::from_utf8(both).unwrap().replace('\r', ""),
        )
    }

    /// 照使用者的做法取一組碼。
    fn code(&self) -> String {
        let (code, said) = self.web("pair", &[]);
        assert_eq!(code, 0, "{said}");
        let digits: String = said
            .split("配對碼：")
            .nth(1)
            .unwrap()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        assert_eq!(digits.len(), 8, "{said}");
        digits
    }
}

fn pair(at: SocketAddr, code: &str) -> Value {
    post(at, "/api/pair", None, &json!({"code": code})).json()
}

fn press(at: SocketAddr, key: Option<&str>) -> Value {
    let body = json!({"format": 4, "button": "B14", "action": "plan_approve", "job": 1,
        "version": 1, "check": null, "input": null});
    post(at, "/api/press", key, &body).json()
}

/// 一定跟 `code` 不一樣的 8 位數。
fn wrong(code: &str) -> String {
    format!("{:08}", (code.parse::<u32>().unwrap() + 1) % 100_000_000)
}

#[test]
fn a_code_pairs_one_browser_and_the_key_lives_until_buttons_are_turned_off() {
    let s = Site::new("pair-life");
    let (d, at) = s.up();
    let mut secrets = Vec::new();

    // 還沒開按鈕：配不了、按不動。
    assert_eq!(pair(at, "12345678")["error"], "buttons_off");
    assert_eq!(press(at, None)["error"], "not_paired");

    let (code, said) = s.web("pair", &[]);
    assert_eq!(code, 0, "{said}");
    assert!(said.starts_with("網頁按鈕打開了。配對碼："), "{said}");
    assert!(
        said.contains(&format!("到 http://{at}/ 頁頂輸入")),
        "{said}"
    );
    assert_eq!(home(at, None)["buttons_open"], true);

    // 再取一次，上面那組就作廢。
    let code = s.code();
    let old = said.split("配對碼：").nth(1).unwrap()[..8].to_string();
    assert_eq!(pair(at, &old)["error"], "bad_code");
    let got = pair(at, &format!(" {code} "));
    assert_eq!(got["ok"], true, "前後空白要去掉再比：{got}");
    assert_eq!(got["boot"], home(at, None)["boot"]);
    let first = got["key"].as_str().unwrap().to_string();
    assert_eq!(pair(at, &code)["error"], "code_used");
    secrets.extend([old, code, first.clone()]);

    assert_eq!(home(at, Some(&first))["paired"], true);
    assert_eq!(home(at, None)["paired"], false);
    let passed = press(at, Some(&first));
    assert_eq!(
        (&passed["error"], &passed["reason"]),
        (&json!("refused"), &json!("failed"))
    );
    // 過了門交給按鈕處理那一層：這份資料檔沒有工作 1。
    assert_eq!(passed["raw"], "工作 1 不存在");
    let long = first.repeat(50);
    for bad in [None, Some("x"), Some(long.as_str()), Some(&first[1..])] {
        assert_eq!(press(at, bad)["error"], "not_paired", "{bad:?}");
    }
    let odd = post(at, "/api/press", Some(&first), &json!({"format": 3})).json();
    assert!(odd["raw"].as_str().unwrap().contains("舊版"), "{odd}");

    // 猜錯 5 次只鎖新的配對：對的碼也不收，配好的照用；再取一次碼就解開。
    let code = s.code();
    for bad in [&wrong(&code), "123", "", "abcdefgh", &wrong(&code)] {
        assert_eq!(pair(at, bad)["error"], "bad_code", "{bad:?}");
    }
    assert_eq!(pair(at, &code)["error"], "locked");
    assert_eq!(home(at, Some(&first))["paired"], true);
    secrets.push(code);
    let code = s.code();
    let second = pair(at, &code)["key"].as_str().unwrap().to_string();
    secrets.extend([code.clone(), second.clone()]);

    // 重起：按鈕開關與配好的鑰匙都在，碼不在。
    d.stop();
    let (d, at) = s.up();
    let all = home(at, Some(&second));
    assert_eq!(
        (&all["paired"], &all["buttons_open"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(home(at, Some(&first))["paired"], true);
    assert_eq!(pair(at, &code)["error"], "code_used");

    // 關掉：配過的兩個一起失效；這個指令不挑人，輸出不是終端機也收。
    let mut off = Command::new(BIN);
    off.args(["web", "off", "--db"]).arg(&s.db);
    let (code, said) = s.finish(off, &[("CLAUDECODE", "1")]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("配過的 2 個瀏覽器一起失效"), "{said}");
    for key in [&first, &second] {
        assert_eq!(press(at, Some(key))["error"], "not_paired");
        assert_eq!(home(at, Some(key))["paired"], false);
    }
    assert_eq!(home(at, None)["buttons_open"], false);
    // 再打開也不會讓舊的活過來。
    secrets.push(s.code());
    assert_eq!(home(at, Some(&first))["paired"], false);

    let said = d.said();
    d.stop();
    assert!(said.contains("指令：取配對碼 → 照做了\n"), "{said}");
    assert!(said.contains("網頁：配好一個瀏覽器"), "{said}");
    assert!(said.contains("網頁：配對碼不對（第 5 次）"), "{said}");
    assert!(said.contains("網頁：猜錯 5 次，先不收新的配對"), "{said}");
    assert!(said.contains("網頁：按鈕送出被擋（沒配對）"), "{said}");
    for secret in &secrets {
        assert!(!said.contains(secret), "控制程式把碼或鑰匙印出來了：{said}");
    }
    let db = store_common::dump(&s.db);
    for secret in &secrets {
        assert!(!db.contains(secret), "資料檔裡有碼或鑰匙的原文");
    }
}

#[test]
fn two_browsers_with_the_same_code_get_one_key() {
    let s = Site::new("pair-race");
    let (_d, at) = s.up();
    for _ in 0..5 {
        let code = s.code();
        let got: Vec<Value> = std::thread::scope(|t| {
            let all: Vec<_> = (0..4).map(|_| t.spawn(|| pair(at, &code))).collect();
            all.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let ok = got.iter().filter(|g| g["ok"] == true).count();
        assert_eq!(ok, 1, "{got:?}");
        assert!(
            got.iter()
                .all(|g| g["ok"] == true || g["error"] == "code_used"),
            "{got:?}"
        );
    }
}

#[test]
fn codes_are_only_given_to_a_person_at_a_terminal() {
    let s = Site::new("pair-refuse");
    let (_d, at) = s.up();
    for (what, vars, want) in [
        (
            "Claude Code 的環境",
            vec![("CLAUDECODE", "1")],
            "這裡是 Claude Code 的環境",
        ),
        (
            "控制程式起的 AI",
            vec![("FOREMAN_JOB", "7")],
            "環境裡有 FOREMAN_JOB",
        ),
        (
            "控制程式起的 AI",
            vec![("FOREMAN_RUN", "2")],
            "環境裡有 FOREMAN_RUN",
        ),
    ] {
        let (code, said) = s.web("pair", &vars);
        assert_eq!(code, 2, "{what}：{said}");
        assert!(
            said.starts_with("不收：配對碼只能在你自己的終端機取"),
            "{said}"
        );
        assert!(said.contains(want), "{what}：{said}");
        assert!(said.contains("沒有產生碼，也沒有打開按鈕"), "{said}");
    }
    let mut piped = Command::new(BIN);
    piped.args(["web", "pair", "--db"]).arg(&s.db);
    let (code, said) = s.finish(piped, &[]);
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("輸出不是終端機"), "{said}");
    // 真的從名叫 claude 的程式底下起：用真的 /proc 認。
    let fake = s.dir.join("claude/versions/2.0.0");
    std::fs::create_dir_all(fake.parent().unwrap()).unwrap();
    std::fs::copy("/bin/bash", &fake).unwrap();
    let line = format!(
        "'{}' -c \"'{BIN}' web pair --db '{}'; exit \\$?\"",
        fake.display(),
        s.db.display()
    );
    let mut c = Command::new("script");
    c.args(["-qec", &line, "/dev/null"]);
    let (code, said) = s.finish(c, &[("FOREMAN_TEST_PROC", "/proc")]);
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("從 Claude Code 底下起的"), "{said}");
    assert_eq!(home(at, None)["buttons_open"], false, "沒收卻打開了按鈕");
}

#[test]
fn claude_is_found_anywhere_above_by_path_or_by_name() {
    let dir = temp_dir("pair-proc");
    let put = |pid: u32, name: &str, up: u32, exe: &str| {
        let p = dir.join(pid.to_string());
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("stat"), format!("{pid} ({name}) S {up} 1 1 0")).unwrap();
        if !exe.is_empty() {
            std::os::unix::fs::symlink(exe, p.join("exe")).unwrap();
        }
    };
    // 人自己的終端機：家目錄裡有 .claude、路徑裡有像的字都不算。
    put(10, "foreman", 11, "/home/me/.claude/bin/foreman");
    put(11, "bash) S 99 (", 12, "/bin/bash");
    put(12, "node", 1, "/opt/claude-desktop/node");
    put(1, "systemd", 0, "");
    assert!(!under_claude(&dir, 10));
    // 執行檔叫版本號，路徑有一段是 claude。
    put(20, "foreman", 21, "/x/foreman");
    put(21, "bash", 22, "/bin/bash");
    put(
        22,
        "2.1.351",
        1,
        "/home/me/.local/share/claude/versions/2.1.351",
    );
    assert!(under_claude(&dir, 20));
    // 讀不到執行檔在哪，只剩名字。
    put(30, "foreman", 31, "/x/foreman");
    put(31, "claude", 1, "");
    assert!(under_claude(&dir, 30));
    // 上一層剛好結束、父行程繞成圈：不當掉、不算。
    put(40, "foreman", 4_000, "/x/foreman");
    assert!(!under_claude(&dir, 40));
    put(50, "a", 51, "/x/a");
    put(51, "b", 50, "/x/b");
    assert!(!under_claude(&dir, 50));
}

#[test]
fn without_the_daemon_a_code_is_refused_but_off_still_works() {
    let s = Site::new("pair-down");
    let (code, said) = s.web("pair", &[]);
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("控制程式沒在跑，先起它"), "{said}");
    let state = || {
        let r = foreman::store::read::Reader::open(&s.db).unwrap();
        r.web_state().unwrap().buttons_open
    };
    assert!(!state(), "沒給碼卻打開了按鈕");
    let guard = forking();
    let w = open_writer(&s.dir);
    w.handle().web_open().unwrap();
    assert!(w.handle().add_key("c".repeat(64)).unwrap());
    drop(w);
    drop(guard);
    let (code, said) = s.web("off", &[]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("配過的 1 個瀏覽器一起失效"), "{said}");
    assert!(!state());
    let (_, said) = s.web("off", &[]);
    assert!(said.contains("沒有配過的瀏覽器"), "{said}");
    std::fs::remove_file(&s.db).unwrap();
    for what in ["pair", "off"] {
        let (code, said) = s.web(what, &[]);
        assert_eq!(code, 1, "{said}");
        assert!(said.contains("資料檔還不在"), "{said}");
        assert!(!Path::new(&s.db).exists(), "悄悄建了一個空的資料檔");
    }
    for (args, want) in [
        ("", "web 後面要接 pair 或 off"),
        ("open", "給的是 open"),
        ("off --now", "不認得的參數：--now"),
        ("off --db", "--db 後面要接一個值"),
    ] {
        let mut c = Command::new(BIN);
        c.arg("web").args(args.split_whitespace());
        let (code, said) = s.finish(c, &[]);
        assert_eq!(code, 2, "{args}：{said}");
        assert!(said.contains(want), "{args}：{said}");
    }
}

/// 埠被佔：印一行、巡查與指令照常；取碼不給，因為配了也用不到。
#[test]
fn a_taken_port_leaves_the_rest_running_and_gives_no_code() {
    let s = Site::new("pair-taken");
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let (d, line) = s.run(&port);
    assert!(line.starts_with("網頁開不了：綁不上 127.0.0.1:"), "{line}");
    let (code, said) = s.web("pair", &[]);
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("網頁沒起來：綁不上"), "{said}");
    assert!(!said.contains("配對碼："), "{said}");
    let door = Door::open(&s.db, clock()).unwrap();
    assert_eq!(door.web_off().unwrap(), 0, "指令通道照常收");
    d.stop();
}
