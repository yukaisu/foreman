//! 本機檢查排隊：這台一次只跑一條（`scripts/queue.sh` 與 foreman 那份 `checks_queue.rs`，兩邊拿同一個鎖檔）。
//! - 兩條同時：後到的排隊、印「排隊：」，兩段不重疊。
//! - 外面已經握著（上一層握著、`FOREMAN_CHECKS_HELD_BY` 指到真的握著的）不等自己；指到沒握著的照排。
//! - 包的指令留在背景的程式、被 `kill -9` 的握著的，都不會把位置帶走。
//! - 握著卻沒在跑：只剩睡覺印「異常：」，一直吃處理器不印，在等測試那把鎖、截圖那把鎖、在排號碼牌各印那句、不算異常；
//!   Rust 的 `Idle` 判法一樣。號碼牌的 foreman 那份（`ticket.rs`）數得對空牌與排隊的。
//! - 逾時：排滿上限結束碼 75、說前面是誰；排隊時被外層停掉說檢查沒有跑。
//! - 狀態檔兩邊讀得懂對方寫的；預設的鎖檔路徑、門檻兩份一樣；號碼牌的資料夾、張數、欄位名三份
//!   （`ticket.mjs`、`cargo-ticket`、`ticket.rs`）一樣。
//! - `Guard` 放鎖時先明講放：別條執行緒剛複製出來的子程序手上還有這個檔，也馬上拿得到。
//!
//! 邊界：每支用自己暫存資料夾裡的鎖檔與牌資料夾（`FOREMAN_CHECKS_LOCK`、`FOREMAN_TEST_LOCK`、`FOREMAN_BROWSER_LOCK`、
//! `FOREMAN_TICKETS` 指過去），不碰真的那把；在排號碼牌用自己寫的排隊檔扮演，不起 `ticket.mjs`；
//! 握著的另一方是 `lock_common::Holder` 起的 bash。門檻與每圈間隔用腳本的測試變數縮短。
//! 保護不到：真的 `checks.sh` 接上排隊（`checks_script.rs`）、foreman 巡查看鎖（`worker_queue.rs`）、
//! 起腳本前握住（`run_checks.rs`）；`try_free` 放鎖先明講放（它自己拿、自己放，中間撞不到別人複製）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod lock_common;
#[path = "scratch/mod.rs"]
mod scratch;

use foreman::checks_queue::{
    self, BROWSER_LOCK, Doing, Free, HELD_ENV, IDLE_AFTER, IDLE_CPU, Idle, LOCK, LOCK_ENV, Late,
    Rule, TEST_LOCK,
};
use foreman::ticket;
use lock_common::{Holder, KillLater, until};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

fn repo_file(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// 一支測試自己的資料夾：鎖檔、測試那把鎖、截圖那把鎖、牌資料夾都在裡面。
struct Place {
    dir: PathBuf,
    lock: PathBuf,
    test_lock: PathBuf,
    browser_lock: PathBuf,
    tickets: PathBuf,
}

fn place(name: &str) -> Place {
    let dir = scratch::make("foreman-ws", &format!("queue-{name}"))
        .canonicalize()
        .unwrap();
    Place {
        lock: dir.join("checks.lock"),
        test_lock: dir.join("test.lock"),
        browser_lock: dir.join("browser.lock"),
        tickets: dir.join("tickets"),
        dir,
    }
}

impl Place {
    /// `bash scripts/queue.sh <args>`：在這個資料夾跑、認這裡的兩把鎖；外面帶進來的排隊變數都拿掉。
    fn queue(&self, args: &[&str]) -> Command {
        self.wrapped(&[], args)
    }

    /// 同上，外面再包一層（`flock -o 鎖`、`timeout 2`）。
    fn wrapped(&self, outer: &[&str], args: &[&str]) -> Command {
        let mut c = match outer.split_first() {
            Some((first, rest)) => {
                let mut c = Command::new(first);
                c.args(rest).arg("bash");
                c
            }
            None => Command::new("bash"),
        };
        c.arg(repo_file("scripts/queue.sh"))
            .args(args)
            .current_dir(&self.dir)
            .env(LOCK_ENV, &self.lock)
            .env("FOREMAN_TEST_LOCK", &self.test_lock)
            .env("FOREMAN_BROWSER_LOCK", &self.browser_lock)
            .env("FOREMAN_TICKETS", &self.tickets)
            .env_remove(HELD_ENV)
            .env_remove("GITHUB_ACTIONS")
            .env_remove("FOREMAN_QUEUE_IDLE_SEC")
            .env_remove("FOREMAN_QUEUE_IDLE_CPU")
            .env_remove("FOREMAN_QUEUE_TICK")
            // 只防卡死：該排到的一直排不到時 60 秒後結束碼 75，不會讓整支測試停住。
            .env("FOREMAN_QUEUE_MAX_WAIT", "60")
            .stdin(Stdio::null());
        c
    }

    /// 放背景跑，stderr 寫進 `<名字>.err`，邊跑邊讀得到。
    fn spawn(&self, name: &str, mut cmd: Command) -> Bg {
        let err = self.dir.join(format!("{name}.err"));
        let child = cmd
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&err).unwrap())
            .spawn()
            .unwrap();
        Bg { child, err }
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).unwrap_or_default()
    }

    fn rule(&self) -> Rule {
        Rule {
            idle_after: 3_000,
            idle_cpu: Duration::from_millis(200),
            look_every: 0,
            test_lock: self.test_lock.clone(),
            browser_lock: self.browser_lock.clone(),
            tickets: self.tickets.clone(),
        }
    }

    /// 握著位置的那支自己寫一個排隊檔（`wait/<毫秒>-<自己>-<起始時間>`）之後只會睡：扮演在排號碼牌。
    fn ticket_waiter(&self) -> Holder {
        let body = format!(
            "w='{}/wait' && mkdir -p \"$w\" && s=$(sed 's/.*) //' /proc/$$/stat | cut -d ' ' -f 20) \
             && : > \"$w/1-$$-$s\" && while :; do sleep 1; done",
            self.tickets.display()
        );
        let holder = Holder::start(&self.lock, &body);
        until(
            "排隊檔寫好",
            || ticket::waiting(&self.tickets) == [holder.pid],
            || format!("{:?}", ticket::waiting(&self.tickets)),
        );
        holder
    }

    /// 握著位置的那支在等截圖那把鎖（另一支握著它）。丟掉時兩支一起收。
    fn browser_waiter(&self) -> (Holder, Holder) {
        let shots = Holder::sleeping(&self.browser_lock);
        let body = format!(
            "flock '{}' true; while :; do sleep 1; done",
            self.browser_lock.display()
        );
        let holder = Holder::start(&self.lock, &body);
        until(
            "有程序在等截圖那把鎖",
            || !checks_queue::waiters(&self.browser_lock).is_empty(),
            String::new,
        );
        (holder, shots)
    }
}

struct Bg {
    child: Child,
    err: PathBuf,
}

impl Bg {
    fn err(&self) -> String {
        std::fs::read_to_string(&self.err).unwrap_or_default()
    }

    fn says(&self, what: &str) {
        until(
            &format!("「{what}」"),
            || self.err().contains(what),
            || self.err(),
        );
    }

    /// 等它結束：結束碼與 stderr 全文。
    fn end(mut self) -> (Option<i32>, String) {
        let status = self.child.wait().unwrap();
        (status.code(), self.err())
    }
}

fn err_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// 另一支程序現在拿不拿得到這把鎖（`flock -n`）。
fn free_for_others(lock: &Path) -> bool {
    Command::new("flock")
        .arg("-n")
        .arg(lock)
        .arg("true")
        .status()
        .unwrap()
        .success()
}

/// 等前面那支真的握著（狀態檔寫了它、系統也記它拿到了）。
fn wait_held_by(lock: &Path, pid: u32) {
    until(
        &format!("程序 {pid} 握住 {}", lock.display()),
        || checks_queue::read_state(lock).pid == Some(pid) && checks_queue::holds(pid, lock),
        || format!("{:?}", checks_queue::read_state(lock)),
    );
}

/// 最常用的包法：等 `GO` 這個檔出現才結束。
const UNTIL_GO: &str = "until [ -e GO ]; do sleep 0.05; done";

/// 兩條同時：先到的跑、後到的印「排隊：」等，前面那條結束後才開始，兩段不重疊。拿掉 `queue_take` 裡的排隊就紅。
#[test]
fn two_at_once_take_turns() {
    let p = place("two");
    let job = |me: &str| {
        let body = format!(
            "echo {me} start $(date +%s%N) >> T; {UNTIL_GO}; echo {me} end $(date +%s%N) >> T"
        );
        p.queue(&["sh", "-c", &body])
    };
    let a = p.spawn("a", job("a"));
    until("a 開始", || p.file("T").contains("a start"), || a.err());
    let b = p.spawn("b", job("b"));
    b.says("排隊：");
    assert!(
        !p.file("T").contains("b start"),
        "後到的沒等就開始：{}",
        p.file("T")
    );
    std::fs::write(p.dir.join("GO"), "").unwrap();
    let (a_code, a_err) = a.end();
    let (b_code, b_err) = b.end();
    assert_eq!((a_code, b_code), (Some(0), Some(0)), "{a_err}\n{b_err}");
    assert!(!a_err.contains("排隊："), "先到的不該排：{a_err}");
    assert!(b_err.contains("輪到這一條"), "{b_err}");
    let lines: Vec<(String, u128)> = (p.file("T").lines())
        .map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            (format!("{} {}", f[0], f[1]), f[2].parse().unwrap())
        })
        .collect();
    let order: Vec<&str> = lines.iter().map(|(w, _)| w.as_str()).collect();
    assert_eq!(order, ["a start", "a end", "b start", "b end"]);
    assert!(lines[2].1 >= lines[1].1, "兩段重疊：{lines:?}");
}

/// 外面已經握著就不等自己：上一層握著（`flock -o` 只留上一層拿著）、`FOREMAN_CHECKS_HELD_BY` 指到真的握著的那支，
/// 都馬上跑；指到沒握著的程序照排。等自己的話會一直等到上限（這裡設 60 秒，結束碼 75）。
#[test]
fn held_outside_does_not_wait_for_itself() {
    let p = place("outside");
    let lock = p.lock.to_str().unwrap();
    let out = p
        .wrapped(&["flock", "-o", lock], &["true"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", err_of(&out));
    assert!(!err_of(&out).contains("排隊："), "{}", err_of(&out));

    let holder = Holder::sleeping(&p.lock);
    let out = p
        .queue(&["true"])
        .env(HELD_ENV, holder.pid.to_string())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", err_of(&out));
    assert!(!err_of(&out).contains("排隊："), "{}", err_of(&out));

    // 指到的那支沒握著（這支測試程式自己）：照排，排滿 2 秒結束。
    let out = (p.queue(&["true"]))
        .env(HELD_ENV, std::process::id().to_string())
        .env("FOREMAN_QUEUE_MAX_WAIT", "2")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(75), "{}", err_of(&out));
    assert!(err_of(&out).contains("排隊："), "{}", err_of(&out));
}

/// Rust 那份：自己已經握著時再 `hold` 一次不等、回說自己握著；丟掉第二個不放鎖（外面握著的不動），丟掉第一個才放。
#[test]
fn hold_does_not_wait_when_this_program_already_holds() {
    let p = place("rust-outside");
    let first = checks_queue::hold(&p.lock, "第一次", &p.dir, None).unwrap();
    let me = std::process::id();
    assert_eq!(first.held().map(|h| h.pid), Some(me));
    // 截止時間就是現在：要等的話馬上回 `Late`。
    let second = checks_queue::hold(&p.lock, "第二次", &p.dir, Some(Instant::now())).unwrap();
    assert_eq!(second.held().map(|h| h.pid), Some(me));
    drop(second);
    assert!(!free_for_others(&p.lock), "丟掉外面握著的那份把鎖放了");
    assert_eq!(
        checks_queue::read_state(&p.lock).what.as_deref(),
        Some("第一次")
    );
    drop(first);
    assert!(free_for_others(&p.lock));
    assert!(
        !checks_queue::state_path(&p.lock).exists(),
        "放了還留著狀態檔"
    );
}

/// 包的指令起了背景程式就結束：背景那支拿不到鎖檔代號，後面排隊的馬上輪到。拿掉包指令那段的 `queue_let_go` 就紅。
#[test]
fn a_program_left_in_the_background_does_not_keep_the_place() {
    let p = place("background");
    let out = p
        .queue(&["sh", "-c", "sleep 300 > /dev/null 2>&1 & echo $! > PID"])
        .output()
        .unwrap();
    let _kill = KillLater(vec![p.file("PID").trim().parse().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{}", err_of(&out));
    assert!(free_for_others(&p.lock), "背景那支把位置帶走了");
    let out = p.queue(&["true"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", err_of(&out));
    assert!(!err_of(&out).contains("排隊："), "{}", err_of(&out));
}

/// 握著的那支被 `kill -9`：排隊的馬上輪到（它包的指令還在跑也一樣，那支手上沒有鎖檔代號）。
#[test]
fn killing_the_holder_lets_the_next_one_in() {
    let p = place("kill");
    let mut a = p.spawn("a", p.queue(&["sh", "-c", UNTIL_GO]));
    wait_held_by(&p.lock, a.child.id());
    let b = p.spawn("b", p.queue(&["true"]));
    b.says("排隊：");
    a.child.kill().unwrap();
    let (code, err) = b.end();
    std::fs::write(p.dir.join("GO"), "").unwrap();
    let _ = a.child.wait();
    assert_eq!(code, Some(0), "{err}");
    assert!(err.contains("輪到這一條"), "{err}");
}

/// 判「握著卻沒在跑」的門檻縮短：3 秒、1 秒處理器、每秒看一次。
fn idle_quick(mut cmd: Command) -> Command {
    cmd.env("FOREMAN_QUEUE_IDLE_SEC", "3")
        .env("FOREMAN_QUEUE_IDLE_CPU", "1")
        .env("FOREMAN_QUEUE_TICK", "1");
    cmd
}

/// 排了幾秒（每圈那行「排了 N 秒；在跑的：…」裡最大的 N）。
fn waited(err: &str) -> u64 {
    (err.lines())
        .filter_map(|l| {
            l.trim_start()
                .strip_prefix("排了 ")?
                .split(" 秒；")
                .next()?
                .parse()
                .ok()
        })
        .max()
        .unwrap_or(0)
}

/// 握著的只剩一直睡：印「異常：」，寫出是哪一支、底下只剩 `sleep`。
#[test]
fn a_holder_that_only_sleeps_is_called_out() {
    let p = place("idle-sleep");
    let holder = Holder::sleeping(&p.lock);
    let pid = holder.pid;
    let b = p.spawn("b", idle_quick(p.queue(&["true"])));
    b.says("異常：");
    drop(holder);
    let (code, err) = b.end();
    assert_eq!(code, Some(0), "{err}");
    let line = err.lines().find(|l| l.starts_with("異常：")).unwrap();
    assert!(line.contains(&format!("程序 {pid}，")), "{err}");
    assert!(line.contains("sleep"), "{line}");
}

/// 最底下那支已經結束、還沒被上一層收掉時（指令讀出來是空的），改寫它的程式名，不寫「看不到」。
/// `exec sleep 300` 之後不會去收子程序，`sleep 0` 就一直停在結束還沒被收的樣子，每次都一樣。
#[test]
fn a_finished_but_unreaped_leaf_is_named_by_its_program() {
    let p = place("idle-zombie");
    let holder = Holder::start(&p.lock, "{ sleep 0 & exec sleep 300; }");
    let b = p.spawn("b", idle_quick(p.queue(&["true"])));
    b.says("異常：");
    drop(holder);
    let (code, err) = b.end();
    assert_eq!(code, Some(0), "{err}");
    let line = err.lines().find(|l| l.starts_with("異常：")).unwrap();
    assert!(line.ends_with("只剩：sleep"), "{line}");
    assert!(!line.contains("看不到"), "{line}");
}

/// 握著的一直在吃處理器：排了超過門檻也不印「異常：」。
/// 門檻放寬到 8 秒內用滿 1 秒處理器：機器很忙時，一直吃處理器的那支 3 秒內可能真的分不到 1 秒，會被判成沒在跑。
#[test]
fn a_busy_holder_is_not_called_out() {
    let p = place("idle-busy");
    let holder = Holder::busy(&p.lock);
    // 先等它真的用掉 1 秒處理器（100 個時脈）再開始排：機器忙到連這都等很久，下面那段也分得到才算數。
    until(
        "握著的那支吃掉 1 秒處理器",
        || ticks(holder.pid) > 100,
        || ticks(holder.pid).to_string(),
    );
    let mut cmd = idle_quick(p.queue(&["true"]));
    cmd.env("FOREMAN_QUEUE_IDLE_SEC", "8");
    let b = p.spawn("b", cmd);
    // 門檻 8 秒：排到第 10 秒那圈時，前面至少判過一次。
    until("排了 10 秒", || waited(&b.err()) >= 10, || b.err());
    drop(holder);
    let (code, err) = b.end();
    assert_eq!(code, Some(0), "{err}");
    assert!(!err.contains("異常："), "{err}");
}

/// 握著的那串裡有程序在等測試那把鎖（大檢查在跑測試）：印「在等測試那把鎖」，不算異常。
/// 認不出來的話，它整串都在睡，會印「異常：」。
#[test]
fn a_holder_waiting_for_the_test_lock_is_not_called_out() {
    let p = place("idle-tests");
    let tests = Holder::sleeping(&p.test_lock);
    let body = format!(
        "flock '{}' true; while :; do sleep 1; done",
        p.test_lock.display()
    );
    let holder = Holder::start(&p.lock, &body);
    let b = p.spawn("b", idle_quick(p.queue(&["true"])));
    b.says("在等測試那把鎖");
    drop(holder);
    drop(tests);
    let (code, err) = b.end();
    assert_eq!(code, Some(0), "{err}");
    assert!(!err.contains("異常："), "{err}");
}

/// 握著的那串在等截圖那把鎖（別人在截圖）：印那句，不算異常。認不出來的話整串都在睡，會印「異常：」。
#[test]
fn a_holder_waiting_for_the_browser_lock_is_not_called_out() {
    let p = place("idle-browser");
    let held = p.browser_waiter();
    let b = p.spawn("b", idle_quick(p.queue(&["true"])));
    b.says("在等截圖那把鎖");
    drop(held);
    let (code, err) = b.end();
    assert_eq!(code, Some(0), "{err}");
    assert!(!err.contains("異常："), "{err}");
}

/// 握著的那串在排號碼牌（這台的重活排滿了）：印那句，不算異常。
#[test]
fn a_holder_waiting_for_a_ticket_is_not_called_out() {
    let p = place("idle-ticket");
    let holder = p.ticket_waiter();
    let b = p.spawn("b", idle_quick(p.queue(&["true"])));
    b.says("在排號碼牌");
    drop(holder);
    let (code, err) = b.end();
    assert_eq!(code, Some(0), "{err}");
    assert!(!err.contains("異常："), "{err}");
}

/// Rust 的 `Idle`，同上面三種：只剩睡覺是 `Stuck`、一直吃處理器是 `Running`、在等測試那把鎖是 `WaitingTests`。
/// 時間由這裡給（第一次看在 0、第二次在門檻那麼久之後），處理器時間是真的量。
#[test]
fn idle_tells_sleeping_from_running_and_from_waiting_for_tests() {
    let p = place("idle-rust");
    let rule = p.rule();
    let look = |holder: &Holder, between: &dyn Fn()| {
        let mut idle = Idle::default();
        let first = idle.look(&p.lock, &rule, 0);
        assert_eq!(
            (first.pid, &first.doing),
            (Some(holder.pid), &Doing::Running),
            "還沒記滿門檻那麼久"
        );
        between();
        idle.look(&p.lock, &rule, rule.idle_after).doing
    };

    let holder = Holder::sleeping(&p.lock);
    assert_eq!(look(&holder, &|| {}), Doing::Stuck);
    drop(holder);

    let holder = Holder::busy(&p.lock);
    // 等它真的又用掉比門檻多的處理器（門檻 0.2 秒＝20 個時脈）。
    let start = ticks(holder.pid);
    let used = || {
        until(
            "握著的那支吃掉 0.3 秒處理器",
            || ticks(holder.pid) >= start + 30,
            || ticks(holder.pid).to_string(),
        )
    };
    assert_eq!(look(&holder, &used), Doing::Running);
    drop(holder);

    let tests = Holder::sleeping(&p.test_lock);
    let body = format!(
        "flock '{}' true; while :; do sleep 1; done",
        p.test_lock.display()
    );
    let holder = Holder::start(&p.lock, &body);
    until(
        "有程序在等測試那把鎖",
        || !checks_queue::waiters(&p.test_lock).is_empty(),
        String::new,
    );
    assert_eq!(look(&holder, &|| {}), Doing::WaitingTests);
    drop(holder);
    drop(tests);

    let held = p.browser_waiter();
    assert_eq!(look(&held.0, &|| {}), Doing::WaitingBrowser);
    drop(held);

    let holder = p.ticket_waiter();
    assert_eq!(look(&holder, &|| {}), Doing::WaitingTicket);
    drop(holder);
}

/// 號碼牌的 foreman 那份：空牌數照真的鎖算（另一支拿著的不算空）、張數 0 是不擋、沒有資料夾是 3 張都空；
/// 排隊的只算那支還在、起始時間對得上的，照先後排。
#[test]
fn ticket_counts_free_slots_and_live_waiters() {
    let p = place("ticket-count");
    let dir = &p.tickets;
    assert_eq!(ticket::free(dir), ticket::SLOTS_DEFAULT, "沒有資料夾");
    std::fs::create_dir_all(dir.join("wait")).unwrap();
    std::fs::write(dir.join("slots"), "2\n").unwrap();
    let holder = Holder::sleeping(&dir.join("slot-1"));
    assert_eq!(ticket::free(dir), 1);
    std::fs::write(dir.join("slots"), "0").unwrap();
    assert_eq!(ticket::free(dir), usize::MAX, "張數 0 是關掉排隊");
    std::fs::write(dir.join("slots"), "亂寫").unwrap();
    assert_eq!(ticket::slots(dir), ticket::SLOTS_DEFAULT);
    std::fs::write(dir.join("slots"), "300").unwrap();
    assert_eq!(ticket::slots(dir), ticket::SLOTS_MAX);

    let start = |pid: u32| {
        let t = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        t[t.rfind(") ").unwrap() + 2..]
            .split_whitespace()
            .nth(19)
            .unwrap()
            .to_string()
    };
    let me = std::process::id();
    let wait = dir.join("wait");
    for name in [
        format!("20-{me}-{}", start(me)),
        format!("10-{}-{}", holder.pid, start(holder.pid)),
        format!("5-{me}-1"),
        format!("6-{me}-{}.{me}.tmp", start(me)),
        "壞檔".to_string(),
    ] {
        std::fs::write(wait.join(name), "").unwrap();
    }
    assert_eq!(ticket::waiting(dir), [holder.pid, me]);
    drop(holder);
    assert_eq!(ticket::waiting(dir), [me], "排隊的那支結束了就不算");
}

/// 程序自己用掉的處理器時間（`/proc/<pid>/stat` 第 14–17 欄，時脈數）。
fn ticks(pid: u32) -> u64 {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let rest = &text[text.rfind(") ").unwrap() + 2..];
    let f: Vec<u64> = rest
        .split_whitespace()
        .map(|x| x.parse().unwrap_or(0))
        .collect();
    f[11] + f[12] + f[13] + f[14]
}

/// 排滿上限還沒輪到：結束碼 75，寫出前面是誰。
#[test]
fn waiting_too_long_gives_up_and_says_who() {
    let p = place("max-wait");
    let holder = Holder::sleeping(&p.lock);
    let out = p
        .queue(&["true"])
        .env("FOREMAN_QUEUE_MAX_WAIT", "2")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(75), "{}", err_of(&out));
    let err = err_of(&out);
    assert!(err.contains("還沒輪到：前面是"), "{err}");
    assert!(err.contains(&format!("程序 {}", holder.pid)), "{err}");
}

/// 排隊時被外層 `timeout` 停掉：說檢查沒有跑。
#[test]
fn stopped_while_waiting_says_nothing_ran() {
    let p = place("stopped");
    let _holder = Holder::sleeping(&p.lock);
    let out = p.wrapped(&["timeout", "2"], &["true"]).output().unwrap();
    assert_eq!(out.status.code(), Some(124), "{}", err_of(&out));
    assert!(
        err_of(&out).contains("排隊時被停掉，檢查沒有跑"),
        "{}",
        err_of(&out)
    );
}

/// 狀態檔兩邊對得上，一：foreman（`hold`）握著，`queue.sh` 排隊時印出的是 foreman 寫的那件與資料夾。
/// `queue.sh` 要放到這支測試程式底下以外跑（丟到背景、上一層結束）：不然往上找到這支握著，就當成自己人不排。
#[test]
fn the_script_reads_what_foreman_wrote() {
    let p = place("state-rust");
    let _held = checks_queue::hold(&p.lock, "foreman 工作 9 跑檢查", &p.dir, None).unwrap();
    let script =
        "( FOREMAN_QUEUE_MAX_WAIT=2 bash \"$1\" true 2> E; echo $? > RC.tmp; mv RC.tmp RC ) &";
    let status = Command::new("sh")
        .args(["-c", script, "sh"])
        .arg(repo_file("scripts/queue.sh"))
        .current_dir(&p.dir)
        .env(LOCK_ENV, &p.lock)
        .env_remove(HELD_ENV)
        .env_remove("GITHUB_ACTIONS")
        .status()
        .unwrap();
    assert!(status.success());
    until("排隊那支結束", || !p.file("RC").is_empty(), || p.file("E"));
    let err = p.file("E");
    assert_eq!(p.file("RC").trim(), "75", "{err}");
    let want = format!("前面是 foreman 工作 9 跑檢查（{}）", p.dir.display());
    assert!(err.contains(&want), "{err}");
}

/// 狀態檔兩邊對得上，二：`queue.sh` 握著，foreman 讀到的那件與資料夾是它寫的，認得出真的握著的是它；
/// 這時 `hold` 等到截止時間回 `Late`。
#[test]
fn foreman_reads_what_the_script_wrote() {
    let p = place("state-bash");
    let mut a = p.spawn("a", p.queue(&["sh", "-c", UNTIL_GO]));
    let pid = a.child.id();
    wait_held_by(&p.lock, pid);
    let state = checks_queue::read_state(&p.lock);
    assert_eq!(state.what, Some(format!("queue.sh sh -c {UNTIL_GO}")));
    assert_eq!(state.dir, Some(p.dir.display().to_string()));
    assert!(state.since.is_some(), "{state:?}");
    assert_eq!(checks_queue::holder(&p.lock), Some(pid));
    assert_eq!(checks_queue::try_free(&p.lock), Free::Held);
    let late = checks_queue::hold(
        &p.lock,
        "foreman",
        &p.dir,
        Some(Instant::now() + Duration::from_millis(300)),
    );
    assert_eq!(late.err(), Some(Late));
    std::fs::write(p.dir.join("GO"), "").unwrap();
    assert!(a.child.wait().unwrap().success(), "{}", a.err());
    assert_eq!(checks_queue::try_free(&p.lock), Free::Free);
}

/// `${名字:-預設}` 裡的預設。
fn default_of<'a>(text: &'a str, name: &str) -> &'a str {
    let head = format!("${{{name}:-");
    let (_, rest) = text
        .split_once(&head)
        .unwrap_or_else(|| panic!("找不到 {head}"));
    rest.split('}').next().unwrap()
}

/// 預設值兩份（三份）一樣：鎖檔路徑、測試那把鎖（`test-parallel.sh` 也有一份）、異常門檻 600 秒與 10 秒處理器、
/// 往下傳的兩個變數名。改了一邊沒改另一邊，兩邊會各拿各的鎖、各判各的。
#[test]
fn the_defaults_match_the_script() {
    let queue = std::fs::read_to_string(repo_file("scripts/queue.sh")).unwrap();
    let parallel = std::fs::read_to_string(repo_file("scripts/test-parallel.sh")).unwrap();
    assert_eq!(default_of(&queue, LOCK_ENV), LOCK);
    assert_eq!(default_of(&queue, "FOREMAN_TEST_LOCK"), TEST_LOCK);
    assert_eq!(default_of(&parallel, "FOREMAN_TEST_LOCK"), TEST_LOCK);
    assert_eq!(
        default_of(&queue, "FOREMAN_QUEUE_IDLE_SEC"),
        (IDLE_AFTER / 1000).to_string()
    );
    assert_eq!(
        default_of(&queue, "FOREMAN_QUEUE_IDLE_CPU"),
        IDLE_CPU.as_secs().to_string()
    );
    let export = format!("export {HELD_ENV}=$BASHPID {LOCK_ENV}=$QUEUE_LOCK");
    assert!(
        queue.contains(&export),
        "queue.sh 往下傳的變數名跟 Rust 那份不一樣：找不到 {export}"
    );
    assert_eq!(Rule::default().idle_after, IDLE_AFTER);
    assert_eq!(Rule::default().test_lock, Path::new(TEST_LOCK));
    let web_check = std::fs::read_to_string(repo_file("scripts/web-check.mjs")).unwrap();
    assert_eq!(default_of(&queue, "FOREMAN_BROWSER_LOCK"), BROWSER_LOCK);
    assert!(
        web_check.contains(&format!("const BROWSER_LOCK = '{BROWSER_LOCK}';")),
        "web-check.mjs 的截圖鎖跟 Rust 那份不一樣"
    );
    assert_eq!(Rule::default().browser_lock, Path::new(BROWSER_LOCK));
    assert_eq!(Rule::default().tickets, Path::new(ticket::DIR));
}

/// 排隊檔的寫法三份對得上：起真的 `ticket.mjs take`（唯一一張被另一支握著，它只能排隊），foreman 這份看得到它在排、
/// 照這份判讓牌與不算卡住。`ticket.mjs` 改了排隊檔的名字而這邊沒跟上，這格就紅。
#[test]
fn foreman_sees_a_real_ticket_waiter() {
    let p = place("ticket-real");
    std::fs::create_dir_all(&p.tickets).unwrap();
    std::fs::write(p.tickets.join("slots"), "1\n").unwrap();
    let _slot = Holder::sleeping(&p.tickets.join("slot-0"));
    let owner = Holder::sleeping(&p.dir.join("owner.lock"));
    let mut take = Command::new("node")
        .arg(repo_file("scripts/ticket.mjs"))
        .args(["take", "--for", &owner.pid.to_string()])
        .env("FOREMAN_TICKETS", &p.tickets)
        .env("FOREMAN_TICKET_LOG", p.dir.join("tickets.log"))
        .env("FOREMAN_TICKET_MAX_WAIT", "60")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("FOREMAN_TICKET_SKIP")
        .env_remove("FOREMAN_TICKET_HELD_BY")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = take.id();
    until(
        "foreman 看到真的排隊程式",
        || ticket::waiting(&p.tickets) == [pid],
        || format!("{:?}", ticket::waiting(&p.tickets)),
    );
    assert_eq!(ticket::free(&p.tickets), 0);
    let _ = take.kill();
    let _ = take.wait();
}

/// 號碼牌三份（`ticket.mjs` 發牌、`cargo-ticket` 快查、`ticket.rs` 首頁看）的資料夾、張數、欄位名一樣，CPU 門檻與壓力檔兩份一樣；`queue.sh` 看排隊的
/// 那份資料夾也一樣。改了一邊沒改另一邊，首頁與 cargo 會看錯資料夾、當成沒人拿。
#[test]
fn the_ticket_defaults_match_the_scripts() {
    let mjs = std::fs::read_to_string(repo_file("scripts/ticket.mjs")).unwrap();
    let sh = std::fs::read_to_string(repo_file("scripts/cargo-ticket")).unwrap();
    let queue = std::fs::read_to_string(repo_file("scripts/queue.sh")).unwrap();
    let constant = |name: &str| -> String {
        let head = format!("const {name} = ");
        let (_, rest) =
            (mjs.split_once(&head)).unwrap_or_else(|| panic!("ticket.mjs 找不到 {head}"));
        rest.split(';')
            .next()
            .unwrap()
            .trim_matches('\'')
            .to_string()
    };
    assert_eq!(constant("DIR"), ticket::DIR);
    assert_eq!(constant("SLOTS_DEFAULT"), ticket::SLOTS_DEFAULT.to_string());
    assert_eq!(constant("SLOTS_MAX"), ticket::SLOTS_MAX.to_string());
    assert_eq!(constant("PSI_MAX"), ticket::PSI_MAX.to_string());
    assert_eq!(constant("PSI_MAX_FILE"), ticket::PSI_MAX_FILE);
    assert_eq!(constant("PSI_FILE"), format!("{}/cpu", foreman::load::DIR));
    assert_eq!(default_of(&sh, "FOREMAN_TICKETS"), ticket::DIR);
    assert_eq!(default_of(&queue, "FOREMAN_TICKETS"), ticket::DIR);
    // cargo-ticket 快查時讀的欄位，ticket.mjs 都有寫。
    let fields = constant("WHO_FIELDS");
    for name in ["owner", "owner_start", "holder"] {
        assert!(
            sh.contains(&format!("{name}=")),
            "cargo-ticket 沒讀 {name}（快查改了要一起看這格）"
        );
        assert!(
            fields.contains(&format!("'{name}'")),
            "ticket.mjs 的 WHO_FIELDS 沒有 {name}：{fields}"
        );
    }
}

/// 握著時別條執行緒剛好開新程式：複製出來的子程序在換程式之前手上也有鎖檔。這時丟掉 `Guard`，別的程序要馬上拿得到
/// （放鎖時要明講放；只關自己這邊，鎖會留到子程序換掉才放）。子程序換程式前送一個位元組、再睡 2 秒，保證撞得到。
#[test]
fn dropping_the_guard_lets_go_even_while_a_forked_child_holds_a_copy() {
    let p = place("unlock");
    let guard = checks_queue::hold(&p.lock, "放鎖", &p.dir, None).unwrap();
    assert!(!free_for_others(&p.lock));

    let (mut said, say) = std::io::pipe().unwrap();
    let say_fd = say.as_raw_fd();
    // 寫入端交給起子程序的那條執行緒、起完就丟：子程序起不來時這邊讀到結尾就紅，不會一直等。
    let child = std::thread::spawn(move || {
        let mut cmd = Command::new("/bin/true");
        // SAFETY: 閉包在複製出來的子程序裡、換程式之前跑，只能做 async-signal-safe 的事。這裡只有兩個系統呼叫：
        // 往 pipe 寫一個位元組（write(2)，`ManuallyDrop` 讓它不關這個 fd、不配置記憶體）與睡 2 秒（nanosleep）。
        unsafe {
            cmd.pre_exec(move || {
                let mut pipe = std::mem::ManuallyDrop::new(std::fs::File::from_raw_fd(say_fd));
                let _ = pipe.write_all(b"x");
                std::thread::sleep(Duration::from_secs(2));
                Ok(())
            });
        }
        let status = cmd.status();
        drop(say);
        status.unwrap()
    });
    let mut byte = [0u8; 1];
    said.read_exact(&mut byte)
        .expect("子程序沒在換程式前送出那一個位元組（起不來？）");

    drop(guard);
    let free = free_for_others(&p.lock);
    assert!(child.join().unwrap().success());
    assert!(
        free,
        "子程序還拿著鎖檔的副本時，丟掉 Guard 後別的程序拿不到：放鎖前沒有先 unlock"
    );
}

/// 正式版用固定的那把，開發版不排（不讀任何環境變數）。
#[test]
fn only_the_release_build_has_a_lock() {
    assert_eq!(checks_queue::lock_for(true), Some(PathBuf::from(LOCK)));
    assert_eq!(checks_queue::lock_for(false), None);
}
