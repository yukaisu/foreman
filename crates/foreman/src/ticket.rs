//! 號碼牌的 foreman 這一份：只看、不拿。號碼牌本身在 `scripts/ticket.mjs`（這台同時最多幾件重活，拿不到的排隊）。
//!
//! - 巡查起跑檢查那步之前看有沒有空牌、有沒有人在排、CPU 是不是擠到不發新牌（`free`、`waiting`、`crowded`）：
//!   沒空牌、有人在排或太擠就讓一陣子（`worker/queue.rs` 的 `TICKET_YIELD`）。起了之後 `checks.sh` 自己會拿牌。
//! - 首頁判握著本機檢查位置的那條是不是卡住時，它那串裡有人在排號碼牌就不算（`checks_queue.rs` 的 `Doing::WaitingTicket`）。
//!
//! 資料夾、預設張數、檔名的寫法在 `ticket.mjs` 與 `scripts/cargo-ticket` 也有一份，tests/checks_queue.rs 比對三份一樣；
//! CPU 門檻與壓力檔只有 `ticket.mjs` 另有一份，同一支測試比對。
//! 刻意不處理：讀不到、讀不懂的一律當成沒人拿、沒人排（寧可多起一件，也不停住）；不刪別人留下的排隊檔（那是
//! `ticket.mjs` 的事，這邊只看）。

use crate::load;
use std::fs::{OpenOptions, TryLockError};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// 正式的牌資料夾。`ticket.mjs` 沒設 `FOREMAN_TICKETS` 時也用它。
pub const DIR: &str = "/tmp/foreman-tickets";
/// 沒有 `slots` 檔、或讀不懂時的張數。
pub const SLOTS_DEFAULT: usize = 3;
/// 張數上限：打錯成 300 時不會去開 300 個檔。跟 `ticket.mjs` 的 `SLOTS_MAX` 一樣。
pub const SLOTS_MAX: usize = 64;

/// CPU 排隊超過百分之幾、而且有人拿著牌時，不發新牌。跟 `ticket.mjs` 的 `PSI_MAX` 一樣。
pub const PSI_MAX: u32 = 30;
/// 牌資料夾裡改門檻的檔名；內容 0 是不看。跟 `ticket.mjs` 的 `PSI_MAX_FILE` 一樣。
pub const PSI_MAX_FILE: &str = "psi-max";

/// CPU 太擠、發牌程式現在不發新牌：比例超過門檻、而且至少一張有人拿（`ticket.mjs` 的 `crowded` 同一套）。
/// `pressure` 是 `load::DIR` 那種資料夾；讀不到當成不擠。
pub fn crowded(dir: &Path, pressure: &Path) -> bool {
    let max = psi_max(dir);
    max > 0
        && free(dir) < slots(dir)
        && load::last_minute(&pressure.join("cpu")).is_ok_and(|share| share > f64::from(max))
}

/// 現在的門檻：環境變數 `FOREMAN_TICKET_PSI_MAX` → 牌資料夾的 `psi-max` 檔 → `PSI_MAX`。
fn psi_max(dir: &Path) -> u32 {
    let percent = |s: &str| digits(s).and_then(|n| u32::try_from(n).ok());
    std::env::var("FOREMAN_TICKET_PSI_MAX")
        .ok()
        .and_then(|v| percent(&v))
        .or_else(|| {
            let file = std::fs::read_to_string(dir.join(PSI_MAX_FILE)).unwrap_or_default();
            percent(file.trim())
        })
        .unwrap_or(PSI_MAX)
}

/// 現在設幾張；0 是關掉排隊。
pub fn slots(dir: &Path) -> usize {
    let text = std::fs::read_to_string(dir.join("slots")).unwrap_or_default();
    let text = text.trim();
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return SLOTS_DEFAULT;
    }
    text.parse::<usize>()
        .map_or(SLOTS_MAX, |n| n.min(SLOTS_MAX))
}

/// 空著幾張：每張試鎖一下、拿到馬上放。關掉排隊（張數 0）回 `usize::MAX`，照沒人擋的走。
/// 鎖檔不在、開不了、拿鎖出錯都算空著。
pub fn free(dir: &Path) -> usize {
    let total = slots(dir);
    if total == 0 {
        return usize::MAX;
    }
    (0..total)
        .filter(|i| slot_free(&dir.join(format!("slot-{i}"))))
        .count()
}

fn slot_free(file: &Path) -> bool {
    // 不建檔（那是 `ticket.mjs` 的事）；是連結就不跟，位置被放了管道時馬上回錯。
    let Ok(f) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file)
    else {
        return true;
    };
    match f.try_lock() {
        Ok(()) => {
            let _ = f.unlock();
            true
        }
        Err(TryLockError::WouldBlock) => false,
        Err(TryLockError::Error(_)) => true,
    }
}

/// 還在排的排隊程式的程序編號（`wait/<毫秒>-<程序編號>-<起始時間>`，那支還在、起始時間對得上才算），照先後排。
pub fn waiting(dir: &Path) -> Vec<u32> {
    let Ok(names) = std::fs::read_dir(dir.join("wait")) else {
        return Vec::new();
    };
    let mut out: Vec<(u64, u32)> = (names.flatten())
        .filter_map(|e| {
            let name = e.file_name();
            let mut parts = name.to_str()?.split('-');
            let ms = digits(parts.next()?)?;
            let pid = u32::try_from(digits(parts.next()?)?).ok()?;
            let start = parts.next()?;
            (parts.next().is_none() && digits(start).is_some() && start_of(pid)? == start)
                .then_some((ms, pid))
        })
        .collect();
    out.sort_unstable();
    out.into_iter().map(|(_, pid)| pid).collect()
}

/// 全是數字才算（`parse` 會收 `+3` 這種）。
fn digits(s: &str) -> Option<u64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// 程序的起始時間（`/proc/<pid>/stat` 第 22 欄）。第二欄是程式名，裡面可能有空白與括號：從最後一個「) 」之後才切。
fn start_of(pid: u32) -> Option<String> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &text[text.rfind(") ")? + 2..];
    rest.split_whitespace().nth(19).map(str::to_string)
}
