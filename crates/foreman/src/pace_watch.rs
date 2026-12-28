//! 每分鐘讀一次現在登入的帳號 7 天用了幾 %、到現在該用幾 %，存進資料檔；准不准自己開始由 `store/pace.rs` 判。
//! 叫的是 `cswap list --json`（`foreman run --cswap`），自己一條執行緒，不擋巡查。
//!
//! 刻意這樣，改之前先讀：
//! - 開場、巡查開始之前就先記一筆「還沒讀到」（`opening`），寫不進去就不啟動：資料檔沒有任何一列時 `store/pace.rs` 會放行。
//! - 讀不到、看不懂都存原因、不猜數字：當成可以的話，會在最不該開的時候一直開。
//! - 讀數的時間用 `cswap` 抓到用量的那一刻，不是現在：它有快取，同一份讀十次也只算一次讀數。
//! - 沒有 `expectedPct` 有兩種：剛重算不到 24 小時（這段沒有「該用幾 %」，只看原有上限），或重算時間讀不懂（當讀不到）。
//! - 不看旁邊的 `aheadOfPace`：它多 15 個百分點以上才算，這裡沒有這個寬限。
//! - 失敗都當暫時的，下一分鐘再讀、不設上限：只讀不寫外面，重做沒有副作用。
//! - 看過 `cswap` 0.26 的程式：`list` 不更新正在登入的那個帳號的登入資料（只更新沒在用的），不影響正在跑的 AI。

use crate::cmd_job::args::days_from_civil;
use crate::run_limited::{self, Ran};
use crate::store::writer::Handle;
use crate::store::{Millis, PaceWrite, StoreError, too_new};
use crate::worker::run::now_ms;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

/// 隔多久讀一次。`cswap` 自己幾分鐘才真的問一次外面，叫得勤不會多問。一分鐘沒有量過；
/// 什麼時候放寬：`cswap` 改成每次都真的去問外面，或起它開始拖慢這台電腦。
const EVERY: Duration = Duration::from_secs(60);
/// 一次最多等多久；有快取時 0.1 秒內回來，要問外面時幾秒。20 秒沒有量過；
/// 什麼時候放寬：紀錄裡常出現「cswap 20 秒沒回來」，手動跑卻跑得完。
const LIMIT: Duration = Duration::from_secs(20);
const DAY: Millis = 86_400_000;
const WEEK: Millis = 7 * DAY;

const NOT_SET: &str = "沒設定 cswap，讀不到用量（啟動時加 --cswap <路徑>）";
const NOT_YET: &str = "剛開起來，還沒讀到用量";

/// 一份讀數。
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub account: String,
    pub used: f64,
    /// 到現在該用幾 %；剛重算不到 24 小時是空的。
    pub expected: Option<f64>,
    pub read_at: Millis,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct List {
    schema_version: u32,
    accounts: Vec<Account>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    email: String,
    active: bool,
    usage_status: String,
    usage: Option<Usage>,
    usage_fetched_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    seven_day: Option<Window>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    pct: Option<f64>,
    expected_pct: Option<f64>,
    resets_at: Option<String>,
}

/// 讀 `cswap list --json` 印的；讀不出現在登入那個帳號的用量回原因。
pub fn reading(json: &[u8]) -> Result<Reading, String> {
    // 先只看版本：改了版本的，其他欄位對不上時要說得出是哪一種。
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Head {
        schema_version: u32,
    }
    let bad = |e: serde_json::Error| format!("cswap 印的看不懂：{e}");
    let head: Head = serde_json::from_slice(json).map_err(bad)?;
    if head.schema_version != 1 {
        return Err(format!(
            "cswap 的格式換成第 {} 版，這裡只看得懂第 1 版",
            head.schema_version
        ));
    }
    let list: List = serde_json::from_slice(json).map_err(bad)?;
    debug_assert_eq!(list.schema_version, 1);
    let a = (list.accounts.into_iter())
        .find(|a| a.active)
        .ok_or("cswap 說現在沒有登入中的帳號")?;
    if a.usage_status != "ok" {
        return Err(format!("cswap 讀不到這個帳號的用量：{}", a.usage_status));
    }
    let week = (a.usage.and_then(|u| u.seven_day)).ok_or("cswap 沒給 7 天用量")?;
    let used = week.pct.ok_or("cswap 沒給 7 天用了幾 %")?;
    let read_at = (a.usage_fetched_at.as_deref().and_then(instant))
        .ok_or("cswap 沒說這份用量是什麼時候讀的")?;
    let expected = match week.expected_pct {
        Some(e) => Some(e),
        None => {
            let reset = (week.resets_at.as_deref().and_then(instant))
                .ok_or("cswap 沒給到現在該用幾 %，也看不出什麼時候重算")?;
            // 這一輪過了多久：重算時間往前推整數個 7 天，跟 cswap 自己的算法一樣。
            if (read_at - reset).rem_euclid(WEEK) >= DAY {
                return Err("cswap 沒給到現在該用幾 %".to_string());
            }
            None
        }
    };
    Ok(Reading {
        account: a.email,
        used,
        expected,
        read_at,
    })
}

/// 「2026-12-28T04:55:02Z」「2026-12-28T06:50:00.917725+00:00」這種寫法的時刻；別的寫法回 `None`。
fn instant(text: &str) -> Option<Millis> {
    let (date, rest) = text.split_once('T')?;
    let num = |s: &str| -> Option<i64> {
        let digits = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| s.parse().ok()).flatten()
    };
    let three = |s: &str, by: char| -> Option<(i64, i64, i64)> {
        let mut it = s.split(by).map(num);
        let all = (it.next()??, it.next()??, it.next()??);
        it.next().is_none().then_some(all)
    };
    let (time, offset) = match rest.strip_suffix('Z') {
        Some(time) => (time, 0),
        None => {
            let at = rest.rfind(['+', '-'])?;
            let (time, zone) = rest.split_at(at);
            let (h, m) = zone.get(1..)?.split_once(':')?;
            let minutes = num(h)? * 60 + num(m)?;
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            (time, sign * minutes)
        }
    };
    let time = time.split_once('.').map_or(time, |(whole, _)| whole);
    let (y, mo, d) = three(date, '-')?;
    let (h, mi, s) = three(time, ':')?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    let seconds = days_from_civil(y, mo, d) * 86_400 + h * 3_600 + (mi - offset) * 60 + s;
    Some(seconds * 1_000)
}

/// 叫一次 `cswap list --json`。
pub fn read(cswap: &Path, limit: Duration) -> Result<Reading, String> {
    let mut cmd = Command::new(cswap);
    cmd.args(["list", "--json"]).stderr(Stdio::piped());
    match run_limited::run(cmd, None, Some(limit)) {
        Ok(Ran::Done(out)) if out.status.success() => reading(&out.stdout),
        Ok(Ran::Done(out)) => {
            let said = String::from_utf8_lossy(&out.stderr);
            let last = said.lines().map(str::trim).rfind(|l| !l.is_empty());
            let last: String = last.unwrap_or("沒說原因").chars().take(200).collect();
            Err(format!("cswap 沒跑成（{}）：{last}", out.status))
        }
        Ok(Ran::TooLong { .. }) => Err(format!("cswap {} 秒沒回來", limit.as_secs())),
        Err(e) => Err(format!("cswap 起不來：{e}")),
    }
}

/// 這次讀到的要存什麼；第二個是讀不到的原因（要印的），讀得到是 `None`。時間在未來的也算讀不到，跟存的那邊同一個判斷。
pub fn to_write(now: Millis, got: Result<Reading, String>) -> (PaceWrite, Option<String>) {
    let got = got.and_then(|r| match too_new(now, r.read_at) {
        Some(why) => Err(why.to_string()),
        None => Ok(r),
    });
    match got {
        Ok(r) => {
            let write = PaceWrite::Read {
                account: r.account,
                used: r.used,
                expected: r.expected,
                read_at: r.read_at,
            };
            (write, None)
        }
        Err(why) => (PaceWrite::Missed { why: why.clone() }, Some(why)),
    }
}

/// 開場先記「還沒讀到」，回要印的那行。寫不進去就不能開始巡。
pub fn opening(cswap: Option<&Path>, h: &Handle) -> Result<String, StoreError> {
    let (why, line) = match cswap {
        Some(p) => (
            NOT_YET,
            format!("7 天用量：每分鐘用 {} 讀一次", p.display()),
        ),
        None => (
            NOT_SET,
            format!("{NOT_SET}；在等日期、等別件的工作，條件到了也不會自己開始"),
        ),
    };
    let why = why.to_string();
    h.pace(PaceWrite::Missed { why })?;
    Ok(line)
}

/// 每分鐘讀的那條執行緒；丟掉就停。停的時候不等它：正在等 `cswap` 的話最多 20 秒，它只讀。
pub struct Watch {
    _stop: Sender<()>,
}

/// 起那條執行緒。`say` 印一行：原因換了才印。起不來回錯，資料檔照開場那筆「還沒讀到」。
pub fn start(cswap: PathBuf, h: Handle, say: fn(&str)) -> std::io::Result<Watch> {
    let (stop, stopped) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("pace-watch".to_string())
        .spawn(move || {
            let mut said = None;
            loop {
                let got = read(&cswap, LIMIT);
                let (write, why) = to_write(now_ms(), got);
                if h.pace(write) == Err(StoreError::Closed) {
                    return;
                }
                if why != said {
                    match &why {
                        Some(why) => say(&format!("讀不到 7 天用量，會再試：{why}")),
                        None => say("7 天用量又讀得到了"),
                    }
                    said = why;
                }
                if stopped.recv_timeout(EVERY) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        })?;
    Ok(Watch { _stop: stop })
}
