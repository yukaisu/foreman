//! 本機檢查排隊的 foreman 這一份：這台一次只跑一條本機檢查。跟 `scripts/queue.sh` 拿同一個鎖檔、讀寫同一份狀態檔
//! （`<鎖檔>.who`，一行一欄 `名=值`），判「握著位置卻沒在跑」的方法也一樣；數字與預設路徑兩邊各一份，
//! tests/checks_queue.rs 讀那支腳本比對。
//!
//! - 巡查放行跑檢查、查專案之前看一眼（`try_free`，拿到馬上放）：別人握著就不起工人（`worker/queue.rs`），
//!   首頁寫在等誰、是不是卡住（`Idle`）。
//! - 那兩格與合併那格補跑時，起腳本之前握住（`hold`），跑完才放。腳本認得外面握著（往上找得到這支，或看 `HELD_ENV`），不再排。
//! - 開發版不排也不握（`lock_for`）：測試起的開發版 foreman 會繼承到外面真的鎖檔路徑（`checks.sh` 握著時往下傳），
//!   再把跑檢查那格交給使用者層 systemd 起，往上找不到握著的那支，就會一直等到測試的時間上限。
//!
//! 放鎖一律先 `unlock()` 再關檔（跟 `claude_versions::Held` 同一個理由）：控制程式一直在起子程序，只關自己這邊的話，
//! 剛複製出來、還沒換成別的程式的子程序手上還有這個檔，鎖會在它那裡多留一下。
//!
//! 刻意不處理：讀 `/proc` 讀不到某個程序（剛結束）就跳過那支；狀態檔讀不懂就只認程序編號；鎖檔開不了、拿鎖出錯時
//! 照不排的走（寧可同時跑，也不停住）。

use crate::store::Millis;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 正式版的鎖檔。`scripts/queue.sh` 沒設 `FOREMAN_CHECKS_LOCK` 時也用它。
pub const LOCK: &str = "/tmp/foreman-checks.lock";
/// 測試那把鎖（`scripts/test-parallel.sh`）：握著位置的那條在等它，是大檢查在跑測試，不算卡住。
pub const TEST_LOCK: &str = "/tmp/foreman-full-test.lock";
/// 截圖那把鎖（`scripts/web-check.mjs`）：握著位置的那條在等它，是別人在截圖、輪到才開瀏覽器，不算卡住。
pub const BROWSER_LOCK: &str = "/tmp/foreman-browser.lock";
/// 握著的那支的程序編號，給腳本認「外面已經握著」。
pub const HELD_ENV: &str = "FOREMAN_CHECKS_HELD_BY";
/// 握著的是哪個鎖檔，跟 `HELD_ENV` 一起給：腳本才認得同一把。
pub const LOCK_ENV: &str = "FOREMAN_CHECKS_LOCK";
/// 握著多久以上才判卡住。
pub const IDLE_AFTER: Millis = 600_000;
/// 握著的那支往下整串，在 `IDLE_AFTER` 這段時間裡用不到這麼多處理器就算沒在跑。
pub const IDLE_CPU: Duration = Duration::from_secs(10);
/// 首頁那邊多久掃一次 `/proc`（每輪只做 `try_free`）。判卡住要 10 分鐘的紀錄，一分鐘一筆就夠；掃一次要讀全部程序，
/// 不能每輪（約一秒）掃。首頁「可能卡住」常常晚出現好幾分鐘時縮短。
pub const LOOK_EVERY: Millis = 60_000;
/// `hold` 拿不到時多久再試一次：搶鎖的快慢與一直開檔的負擔之間取的數。合併那格常常排到截止時間才拿到時縮短
/// （編輯器那邊是擋住在等、放開就醒，這邊每 2 秒才看一次，比較搶不到）。
const HOLD_RETRY: Duration = Duration::from_secs(2);
/// `/proc/<pid>/stat` 的時間單位：Linux 給程式看的一律是每秒 100（USER_HZ），跟核心設定無關。
const TICKS_PER_SEC: u64 = 100;

/// 這支控制程式用哪個鎖檔：正式版 `LOCK`，開發版沒有（見檔頭）。呼叫處傳 `!cfg!(debug_assertions)`。
pub fn lock_for(release: bool) -> Option<PathBuf> {
    release.then(|| PathBuf::from(LOCK))
}

/// 判卡住用的幾個數。正式用 `Default`，測試給小的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub idle_after: Millis,
    pub idle_cpu: Duration,
    pub look_every: Millis,
    pub test_lock: PathBuf,
    pub browser_lock: PathBuf,
    /// 號碼牌資料夾（`ticket.rs`）：握著位置的那條有人在排號碼牌，是這台的重活排滿了，不算卡住。
    pub tickets: PathBuf,
}

impl Default for Rule {
    fn default() -> Rule {
        Rule {
            idle_after: IDLE_AFTER,
            idle_cpu: IDLE_CPU,
            look_every: LOOK_EVERY,
            test_lock: PathBuf::from(TEST_LOCK),
            browser_lock: PathBuf::from(BROWSER_LOCK),
            tickets: PathBuf::from(crate::ticket::DIR),
        }
    }
}

fn open(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        // 是連結就不跟，位置被放了管道時馬上回錯。
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

/// 現在有沒有人握著。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Free {
    Free,
    Held,
}

/// 看一眼：拿得到就馬上放、回 `Free`。開不了、拿鎖出錯也回 `Free`（照不排的走）。
pub fn try_free(path: &Path) -> Free {
    let Ok(file) = open(path) else {
        return Free::Free;
    };
    match file.try_lock() {
        Ok(()) => {
            let _ = file.unlock();
            Free::Free
        }
        Err(TryLockError::WouldBlock) => Free::Held,
        Err(TryLockError::Error(_)) => Free::Free,
    }
}

/// 真的握著位置的那一方：程序編號與哪一把。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub pid: u32,
    pub path: PathBuf,
}

/// `hold` 拿到的。丟掉時放鎖（自己拿的才放；外面握著的不動）。
#[derive(Debug)]
pub struct Guard {
    file: Option<File>,
    held: Option<Held>,
}

/// 到 `hold` 的截止時間還沒輪到。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Late;

impl Guard {
    /// 沒握著：派工單沒給鎖檔，或開不了、拿鎖出錯。
    pub fn none() -> Guard {
        Guard {
            file: None,
            held: None,
        }
    }

    /// 真的握著位置的那一方（自己，或外面握著的那支）；沒握著是空的。
    pub fn held(&self) -> Option<&Held> {
        self.held.as_ref()
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let Some(file) = &self.file else {
            return;
        };
        // 還握著時先刪自己寫的狀態檔：放了之後別人可能已經寫了新的。
        if let Some(held) = &self.held
            && read_state(&held.path).pid == Some(held.pid)
        {
            let _ = std::fs::remove_file(state_path(&held.path));
        }
        let _ = file.unlock();
    }
}

/// 握住位置：外面已經握著就不拿（回說外面那支握著）；不然每 `HOLD_RETRY` 試一次，拿到寫狀態檔。
/// `until` 到了還沒拿到回 `Late`；空的是一直等。
pub fn hold(path: &Path, what: &str, dir: &Path, until: Option<Instant>) -> Result<Guard, Late> {
    if let Some(pid) = held_outside(path) {
        return Ok(Guard {
            file: None,
            held: Some(Held {
                pid,
                path: path.to_path_buf(),
            }),
        });
    }
    let Ok(file) = open(path) else {
        return Ok(Guard::none());
    };
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(_)) => return Ok(Guard::none()),
        }
        let now = Instant::now();
        let wait = match until {
            Some(u) if now >= u => return Err(Late),
            Some(u) => HOLD_RETRY.min(u - now),
            None => HOLD_RETRY,
        };
        std::thread::sleep(wait);
    }
    let pid = std::process::id();
    write_state(path, pid, dir, what);
    Ok(Guard {
        file: Some(file),
        held: Some(Held {
            pid,
            path: path.to_path_buf(),
        }),
    })
}

/// 從自己往上一層一層找，有沒有程序握著這一把；有就回最近的那支。
pub fn held_outside(path: &Path) -> Option<u32> {
    let mut p = std::process::id();
    while p > 1 {
        if holds(p, path) {
            return Some(p);
        }
        p = parent_of(p)?;
    }
    None
}

/// 程序 `pid` 有沒有握著這一把：開著這個檔，而且系統記它拿到了（還在排隊的不算）。
pub fn holds(pid: u32, path: &Path) -> bool {
    let Ok(lock) = std::fs::metadata(path) else {
        return false;
    };
    let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    fds.flatten().any(|fd| {
        std::fs::metadata(fd.path()).is_ok_and(|m| m.dev() == lock.dev() && m.ino() == lock.ino())
            && std::fs::read_to_string(format!(
                "/proc/{pid}/fdinfo/{}",
                fd.file_name().to_string_lossy()
            ))
            .is_ok_and(|t| t.lines().any(|l| l.starts_with("lock:")))
    })
}

fn parent_of(pid: u32) -> Option<u32> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let line = status.lines().find_map(|l| l.strip_prefix("PPid:"))?;
    line.trim().parse().ok()
}

/// 真正握著的程序：狀態檔寫的那支還握著就是它；不然掃一遍，取最上面那支（它的上一層沒握著）。
pub fn holder(path: &Path) -> Option<u32> {
    let top = |p: u32| holds(p, path) && parent_of(p).is_none_or(|up| !holds(up, path));
    if let Some(pid) = read_state(path).pid
        && top(pid)
    {
        return Some(pid);
    }
    let lock = std::fs::metadata(path).ok()?;
    let opened = |pid: u32| {
        std::fs::read_dir(format!("/proc/{pid}/fd")).is_ok_and(|fds| {
            fds.flatten().any(|fd| {
                std::fs::metadata(fd.path())
                    .is_ok_and(|m| m.dev() == lock.dev() && m.ino() == lock.ino())
            })
        })
    };
    pids().into_iter().find(|&p| opened(p) && top(p))
}

fn pids() -> Vec<u32> {
    let Ok(all) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    (all.flatten())
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .collect()
}

/// 狀態檔放哪：鎖檔旁邊多一個 `.who`。
pub fn state_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".who");
    PathBuf::from(name)
}

/// 狀態檔寫了什麼。讀不到、讀不懂的欄位是空的。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub pid: Option<u32>,
    pub dir: Option<String>,
    pub what: Option<String>,
    /// 幾點開始握（從 1970 年起的秒數）。
    pub since: Option<i64>,
    pub step: Option<String>,
}

pub fn read_state(path: &Path) -> State {
    let text = std::fs::read_to_string(state_path(path)).unwrap_or_default();
    let field = |name: &str| -> Option<String> {
        let v = text
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix('='))?;
        (!v.is_empty()).then(|| v.to_string())
    };
    State {
        pid: field("pid").and_then(|v| v.parse().ok()),
        dir: field("dir"),
        what: field("what"),
        since: field("since").and_then(|v| v.parse().ok()),
        step: field("step"),
    }
}

/// 寫整份狀態檔（先寫暫存檔再換上去）。欄位跟 `scripts/queue.sh` 的 `queue_write` 一樣。寫不成不算錯：排隊的人只是少看到幾個字。
fn write_state(path: &Path, pid: u32, dir: &Path, what: &str) {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let one_line = |s: &str| s.replace('\n', " ");
    let text = format!(
        "pid={pid}\ndir={}\nwhat={}\nsince={since}\nstep=\nstep_since=\n",
        one_line(&dir.to_string_lossy()),
        one_line(what)
    );
    let to = state_path(path);
    let mut tmp = to.clone().into_os_string();
    tmp.push(format!(".{pid}"));
    let tmp = PathBuf::from(tmp);
    if std::fs::write(&tmp, text).is_err() || std::fs::rename(&tmp, &to).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// 握著的那條現在怎樣。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doing {
    /// 在跑，或還看不出來（記不滿 `idle_after` 那麼久）。
    Running,
    /// 握著位置，最近 `idle_after` 底下整串幾乎沒用處理器。
    Stuck,
    /// 整串裡有程序在等測試那把鎖：大檢查在跑測試，不算卡住。
    WaitingTests,
    /// 整串裡有程序在等截圖那把鎖：別人在截圖，不算卡住。
    WaitingBrowser,
    /// 整串裡有程序在排號碼牌：這台的重活排滿了，不算卡住。
    WaitingTicket,
}

/// 首頁要的：誰握著、在做什麼。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub pid: Option<u32>,
    /// 狀態檔對得上才有。
    pub state: Option<State>,
    pub doing: Doing,
}

/// 看握著的那條有沒有在跑：每 `look_every` 才掃一次 `/proc`，中間回上次看到的。紀錄只放記憶體，握著的換人就清掉重算。
#[derive(Debug, Default)]
pub struct Idle {
    who: Option<u32>,
    /// 每次掃記一筆：幾點、整串用了多少處理器（時脈數）。
    seen: Vec<(Millis, u64)>,
    last: Option<(Millis, Seen)>,
}

impl Idle {
    pub fn look(&mut self, path: &Path, rule: &Rule, now: Millis) -> Seen {
        if let Some((at, seen)) = &self.last
            && now >= *at
            && now - at < rule.look_every
        {
            return seen.clone();
        }
        let pid = holder(path);
        if pid != self.who {
            self.seen.clear();
            self.who = pid;
        }
        let state = read_state(path);
        let seen = Seen {
            pid,
            state: (pid.is_some() && state.pid == pid).then_some(state),
            doing: match pid {
                Some(p) => self.doing(p, rule, now),
                None => Doing::Running,
            },
        };
        self.last = Some((now, seen.clone()));
        seen
    }

    /// 鎖空了：下一次有人握著時重新記。
    pub fn forget(&mut self) {
        *self = Idle::default();
    }

    fn doing(&mut self, pid: u32, rule: &Rule, now: Millis) -> Doing {
        let Some(tree) = Tree::of(pid) else {
            return Doing::Running;
        };
        self.seen.retain(|(at, _)| *at <= now);
        self.seen.push((now, tree.ticks));
        // 拿「門檻那麼久以前」最近的那一筆比；還沒記滿那麼久就不判。只留比得到的最舊那筆之後的。
        let then = (self.seen.iter())
            .rev()
            .find(|(at, _)| now - at >= rule.idle_after)
            .copied();
        if let Some((at, _)) = then {
            self.seen.retain(|(t, _)| *t >= at);
        }
        let Some((_, before)) = then else {
            return Doing::Running;
        };
        let waiting = waiters(&rule.test_lock);
        if tree.pids.iter().any(|p| waiting.contains(p)) {
            return Doing::WaitingTests;
        }
        let waiting = waiters(&rule.browser_lock);
        if tree.pids.iter().any(|p| waiting.contains(p)) {
            return Doing::WaitingBrowser;
        }
        let queued = crate::ticket::waiting(&rule.tickets);
        if tree.pids.iter().any(|p| queued.contains(p)) {
            return Doing::WaitingTicket;
        }
        let cpu =
            u64::try_from(rule.idle_cpu.as_millis()).unwrap_or(u64::MAX) * TICKS_PER_SEC / 1000;
        if tree.ticks.saturating_sub(before) < cpu {
            Doing::Stuck
        } else {
            Doing::Running
        }
    }
}

/// 一支程序往下整串：程序編號與加起來的處理器時間（`/proc/<pid>/stat` 第 14–17 欄）。
struct Tree {
    pids: Vec<u32>,
    ticks: u64,
}

impl Tree {
    fn of(root: u32) -> Option<Tree> {
        let mut kids: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        let mut ticks: BTreeMap<u32, u64> = BTreeMap::new();
        for pid in pids() {
            let Some((parent, t)) = stat(pid) else {
                continue;
            };
            kids.entry(parent).or_default().push(pid);
            ticks.insert(pid, t);
        }
        ticks.get(&root)?;
        let mut todo = vec![root];
        let mut tree = Tree {
            pids: Vec::new(),
            ticks: 0,
        };
        while let Some(p) = todo.pop() {
            tree.ticks += ticks.get(&p).copied().unwrap_or(0);
            tree.pids.push(p);
            todo.extend(kids.get(&p).into_iter().flatten());
        }
        Some(tree)
    }
}

/// 上一層的編號與處理器時間。第二欄是程式名，裡面可能有空白與括號：從最後一個「) 」之後才照空白切。
fn stat(pid: u32) -> Option<(u32, u64)> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &text[text.rfind(") ")? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    let num = |i: usize| f.get(i)?.parse::<u64>().ok();
    let parent = u32::try_from(num(1)?).ok()?;
    Some((parent, num(11)? + num(12)? + num(13)? + num(14)?))
}

/// 在等這個檔的鎖的程序編號（`/proc/locks` 的「->」那幾行，同一個 inode）。
pub fn waiters(path: &Path) -> Vec<u32> {
    let Ok(ino) = std::fs::metadata(path).map(|m| m.ino()) else {
        return Vec::new();
    };
    let text = std::fs::read_to_string("/proc/locks").unwrap_or_default();
    let tail = format!(":{ino}");
    (text.lines())
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.get(1) == Some(&"->") && f.get(6).is_some_and(|d| d.ends_with(&tail)))
                .then(|| f.get(5)?.parse().ok())
                .flatten()
        })
        .collect()
}
