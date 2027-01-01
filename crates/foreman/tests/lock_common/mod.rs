//! 本機檢查排隊（`checks_queue.rs`、`scripts/queue.sh`）的測試共用：另起一支程序握住某個鎖檔，丟掉時整組收掉。
//!
//! 為什麼要另一支程序、不在測試程式裡開檔拿鎖：兩邊都「從自己往上一層一層找，有程序握著就當成外面已經握著、不再排」，
//! 測試程式自己握著時，它起的 `queue.sh`、`checks.sh`、`hold` 全都會當成自己人、不排，要測的排隊就看不到。
//! 另起的這支是測試程式的子程序，往上找找不到它。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

/// 等事情發生最多等多久。只防卡死：正常幾秒內就等到。
pub const LIMIT: Duration = Duration::from_secs(60);

/// 一支握著鎖檔的 bash（自己一個程序群組）。握住之後照 `body` 做；它起的子程序也拿著同一個代號。
pub struct Holder {
    child: Child,
    _out: BufReader<ChildStdout>,
    /// 握著的那支 bash 的程序編號。
    pub pid: u32,
    /// 握著的鎖檔：丟掉時等到它真的空了才回來。
    lock: PathBuf,
}

impl Holder {
    /// 握住 `lock`（沒有就建）之後跑 `body` 這段 bash。拿到鎖才回來。
    pub fn start(lock: &Path, body: &str) -> Holder {
        let script = format!("exec 9>> \"$1\" && flock 9 && echo held && {body}");
        let mut child = Command::new("bash")
            .args(["-c", &script, "holder"])
            .arg(lock)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        assert_eq!(line, "held\n", "握鎖的那支沒拿到 {}", lock.display());
        let pid = child.id();
        Holder {
            child,
            _out: out,
            pid,
            lock: lock.to_path_buf(),
        }
    }

    /// 握著之後只會睡：每秒起一支 `sleep 1`，整串幾乎不用處理器。
    /// `sleep` 起的時候關掉鎖的代號（`9>&-`）：鎖只在 bash 手上，丟掉時 `wait` 到 bash 結束，鎖就一定放開了。
    /// 不關的話 `sleep` 也帶著鎖，丟掉後它可能還沒死透，機器忙時下一輪看鎖還是有人握著（「放開之後沒起」誤紅）。
    pub fn sleeping(lock: &Path) -> Holder {
        Holder::start(lock, "while :; do sleep 1 9>&-; done")
    }

    /// 握著之後一直吃處理器。
    pub fn busy(lock: &Path) -> Holder {
        Holder::start(lock, "while :; do :; done")
    }
}

/// 整組收掉之後，等到鎖檔空了、或整組都不在了才回來：`sleeping` 每秒起的 `sleep 1` 也拿著同一把鎖，
/// `wait` 只等得到 bash 本身，那支 `sleep` 可能還沒死；機器忙時下一輪就會看到鎖還被握著、又認不出是誰。
/// 不只等鎖空：有別支在排這把鎖時，這組一死它就拿走，鎖不會空，要靠「整組都不在了」回來。
impl Drop for Holder {
    fn drop(&mut self) {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{}", self.pid)])
            .status();
        let _ = self.child.wait();
        let Ok(file) = std::fs::File::open(&self.lock) else {
            return;
        };
        let until = Instant::now() + LIMIT;
        // 秒數只防卡死：等佔鎖那組程序死掉、放開鎖，正常幾毫秒就等到。
        while Instant::now() < until {
            if file.try_lock().is_ok() {
                let _ = file.unlock();
                return;
            }
            let group = Command::new("kill")
                .args(["-0", "--", &format!("-{}", self.pid)])
                .stderr(Stdio::null())
                .status();
            if !group.is_ok_and(|s| s.success()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// 收掉一支不是這裡直接起的程序（腳本丟到背景的 `sleep 300` 這種），丟掉時才收：測試中途紅了也收得到。
pub struct KillLater(pub Vec<u32>);

impl Drop for KillLater {
    fn drop(&mut self) {
        for pid in &self.0 {
            let _ = Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .status();
        }
    }
}

/// 每 50 毫秒看一次 `ok`，成立就回來；等不到就紅，訊息接上 `scene` 組的現場。
pub fn until(what: &str, mut ok: impl FnMut() -> bool, scene: impl Fn() -> String) {
    let started = Instant::now();
    while !ok() {
        // 秒數只防卡死：等的是另一支程序拿到鎖、印出一行，正常幾秒內就到。
        assert!(started.elapsed() < LIMIT, "等不到{what}：{}", scene());
        std::thread::sleep(Duration::from_millis(50));
    }
}
