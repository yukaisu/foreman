//! 自動檢查沒過而退回、又回到寫程式那格時，工人在 AI 起來之前問一次 GitHub：PR 現在最新一版是哪一版、檢查過了沒。
//! 題目（`worker/parts.rs` 的 `push_ci`）照問到的寫第一句（`told`），AI 才不會把舊的失敗當成現在的、白修一次。
//!
//! 刻意這樣，改之前先讀：
//! - 只在派工單有 `ci`（退回原因裡有「檢查沒過」那句）時問；沒有就不問、題目一字不差。
//! - 工人問，不沿用等檢查那一步存下的狀態：那是退回當時的，之後可能已經重跑、推了新的。
//! - 最多 10 秒（`LIMIT`），問不到不重試、照樣起 AI，題目寫問不到與原因：擋下 AI 的話 GitHub 一壞，所有退回的工作都停住。
//! - 判過了沒跟等檢查那一格同一套（`no_machine::settle_by`、`left::check`）：GitHub 沒開機器跑的不會被寫成沒過。
//! - 最新一版也沒過時只寫哪幾關，不當場抓紀錄：抓加查金鑰可能要好幾分鐘。紀錄照舊等走到等檢查那一步才抓。
//! - 「不用再修」只寫給當初是 GitHub 上沒過、現在 GitHub 過了的（`fixed`）：當初是這台電腦沒過、或不知道當初怎麼沒過的，
//!   GitHub 過了證明不了當初的問題好了。
//! - 外來的字（`gh` 的錯、檢查名字）清成一行、限長才放進題目。
//!
//! 只讀 GitHub：`Gh::peek_until` 只准 `pr view` 與 `api`，在假 GitHub 裡也不動任何狀態。

use super::ci_log::{OrderCi, RedLog};
use super::no_machine::{Known, settle_by};
use super::wait_ci::Ci;
use super::{NO_CHECKS, Step, gh_json, left, short};
use crate::github::gh::{Gh, Mode};
use crate::worker::message::Order;
use crate::worker::run::now_ms;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// 最多問多久。常常問不到（步驟紀錄「問過 GitHub」那行）再放寬：巡查 60 秒沒回報就收工人，讀帳號也要最多 10 秒。
pub const LIMIT: Duration = Duration::from_secs(10);
/// 問不到的原因最多幾個字；檢查名字一個最多幾個字、最多列幾個。
const WHY: usize = 200;
const NAME: usize = 100;
const NAMES: usize = 5;

/// 巡查組派工單時寫的：問哪個 repo、真的還是假的 GitHub（假的時 `state`、`remote` 都有；真的時都是空的）、
/// 留給 GitHub 跑的關名（`left`，判過了沒要看）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiAsk {
    pub repo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
}

impl CiAsk {
    pub fn of(repo: String, mode: Mode, left: Vec<String>) -> CiAsk {
        let (state, remote) = match mode {
            Mode::Fake { state, remote } => (Some(state), Some(remote)),
            Mode::Gh => (None, None),
        };
        CiAsk {
            repo,
            state,
            remote,
            left,
        }
    }

    fn gh(&self) -> Gh {
        let mode = match (&self.state, &self.remote) {
            (Some(state), Some(remote)) => Mode::Fake {
                state: state.clone(),
                remote: remote.clone(),
            },
            _ => Mode::Gh,
        };
        Gh::new(mode, &self.repo)
    }
}

/// 問到的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CiNow {
    /// PR 開著：GitHub 上現在那一版（`headRefOid`，40 碼）與檢查的樣子。
    Open {
        head: String,
        checks: Checks,
    },
    Merged,
    Closed,
    /// 問不到：原因（已清成一行）。
    Unknown(String),
}

/// 最新一版的檢查。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checks {
    Green,
    /// 沒過的關名。
    Red(Vec<String>),
    Running,
    /// GitHub 沒開機器跑的關名。
    NotStarted(Vec<String>),
    /// 留給 GitHub 跑、卻沒跑的關名。
    NotRun(Vec<String>),
    AllSkipped,
    Nothing,
}

impl From<Ci> for Checks {
    fn from(ci: Ci) -> Checks {
        match ci {
            Ci::Green => Checks::Green,
            Ci::Red(names) => Checks::Red(names),
            Ci::Running => Checks::Running,
            Ci::NotStarted(off) => Checks::NotStarted(off.names),
            Ci::NotRun(names) => Checks::NotRun(names),
            Ci::AllSkipped => Checks::AllSkipped,
            Ci::Nothing => Checks::Nothing,
        }
    }
}

impl CiNow {
    /// 步驟紀錄那一行。
    fn summary(&self) -> String {
        match self {
            CiNow::Open { head, checks } => {
                let word = match checks {
                    Checks::Green => "過了".to_string(),
                    Checks::Red(n) => format!("沒過：{}", names(n)),
                    Checks::Running => "還在跑".to_string(),
                    Checks::NotStarted(n) => format!("沒開機器：{}", names(n)),
                    Checks::NotRun(n) => format!("留給 GitHub 的沒跑：{}", names(n)),
                    Checks::AllSkipped => "全部跳過".to_string(),
                    Checks::Nothing => "沒有檢查".to_string(),
                };
                format!("PR 現在是 {}，{word}", short(head))
            }
            CiNow::Merged => "PR 已經合併".to_string(),
            CiNow::Closed => "PR 已經被關掉".to_string(),
            CiNow::Unknown(why) => format!("問不到：{why}"),
        }
    }
}

/// 派工單有 `ci` 時問一次（最多 `LIMIT`），結果放進 `ci.now`，回步驟紀錄那一句；沒有 `ci` 回 `None`、不問。
/// 工人在讀完帳號之後、起 AI 之前叫（`worker/run.rs`）：AI 起來之後才問，它會空等題目。
pub fn fill(order: &mut Order) -> Option<String> {
    let ci = order.brief.as_mut()?.ci.as_mut()?;
    let began = Instant::now();
    let (now, said) = match &ci.ask {
        Ok(a) => {
            let now = ask(&a.gh().peek_until(began + LIMIT), ci.number, &a.left);
            let ms = began.elapsed().as_millis();
            let said = format!("問過 GitHub（{ms} 毫秒）：{}", now.summary());
            (now, said)
        }
        Err(why) => {
            let why = one_line(why, WHY);
            (CiNow::Unknown(why.clone()), format!("沒問 GitHub：{why}"))
        }
    };
    ci.now = Some(now);
    Some(said)
}

/// 問 PR 現在怎樣。回錯一律變成問不到，不重試（只有 10 秒）。
pub fn ask(gh: &Gh, number: i64, left_to_github: &[String]) -> CiNow {
    look(gh, number, left_to_github).unwrap_or_else(|why| CiNow::Unknown(one_line(&why, WHY)))
}

fn look(gh: &Gh, number: i64, left_to_github: &[String]) -> Result<CiNow, String> {
    let n = number.to_string();
    // 參數寫成字面：`tests/only_outbound_sends.rs` 掃 `gh.call(&[…])` 的前兩個字，放進變數就掃不到。
    let v = gh_json(gh.call(
        &[
            "pr",
            "view",
            &n,
            "--json",
            "state,headRefOid,statusCheckRollup",
        ],
        None,
    ))
    .map_err(step_why)?;
    match v["state"].as_str() {
        Some("OPEN") => {}
        Some("MERGED") => return Ok(CiNow::Merged),
        Some("CLOSED") => return Ok(CiNow::Closed),
        other => {
            return Err(format!(
                "GitHub 回的 PR 狀態認不得：{}",
                other.unwrap_or("（沒有這一欄）")
            ));
        }
    }
    let head = (v["headRefOid"].as_str())
        // 外來的字：不是 16 進位的不收（取短號是照位元組切，中文會讓工人當掉；換行會把題目第一句拆開）。
        .filter(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or("GitHub 回的沒有版本號，或版本號認不得")?
        .to_string();
    let rows = (v["statusCheckRollup"].as_array())
        .ok_or("GitHub 回的沒有檢查清單")?
        .clone();
    let ci = settle_by(gh, &rows, &head, &mut Known::default()).map_err(step_why)?;
    // 從現在起算：沒出現的那幾台當成還沒排上（還在跑），被跳過的照實寫沒跑。
    let ci = left::check(left_to_github, NO_CHECKS, &rows, now_ms(), ci);
    Ok(CiNow::Open {
        head,
        checks: ci.into(),
    })
}

fn step_why(step: Step) -> String {
    match step {
        Step::Flaky(why) => why,
        Step::LoggedOut => "gh 沒登入".to_string(),
        Step::NoGh => "這台機器找不到 gh".to_string(),
        Step::Wait => "GitHub 還沒給答案".to_string(),
        Step::Done(_) => "判讀到一半停下".to_string(),
    }
}

/// 外來的字清成一行：控制字元換成空白、連續空白併成一個，超過 `most` 個字截掉。
fn one_line(text: &str, most: usize) -> String {
    let spaced: String = (text.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.chars().count() <= most {
        return joined;
    }
    let mut out: String = joined.chars().take(most - 1).collect();
    out.push('…');
    out
}

/// 檢查名字：每個清成一行、限長，最多列 `NAMES` 個，其餘寫還有幾個。
fn names(all: &[String]) -> String {
    let shown: Vec<String> = (all.iter().take(NAMES))
        .map(|n| one_line(n, NAME))
        .collect();
    match all.len() - shown.len() {
        0 => shown.join("、"),
        more => format!("{}，還有 {more} 個", shown.join("、")),
    }
}

/// 當初那一版怎麼沒過（看存下來的紀錄）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Github,
    /// 這台電腦的檢查沒過（GitHub 過了或沒跑）。
    Here,
    /// 紀錄沒存下來。
    Unknown,
}

fn origin(log: Option<&RedLog>) -> Origin {
    match log {
        Some(l) if l.here.is_some() => Origin::Here,
        Some(l) if !l.checks.is_empty() => Origin::Github,
        _ => Origin::Unknown,
    }
}

/// 題目「沒過的自動檢查」那段開頭怎麼寫。
pub struct Told {
    /// 第一句（問到什麼或問不到），帶換行。
    pub first: String,
    /// 接著那幾句（舊的一版、這台電腦沒過的提醒），帶換行；沒有是空的。
    pub old: String,
    /// 舊的失敗已經不用再修：不印「先看沒過的是不是這次改壞的」。
    pub fixed: bool,
    /// 退回原因說的那一版就是現在那一版時，那一句（「就是最後推上去的那一版」或「就是 GitHub 上現在那一版」）。
    pub same: Option<String>,
}

/// 見檔頭。問到的跟 GitHub 現在那一版比（`told_open`）；問不到、PR 已經不開著的跟程式最後推的比。比之前一律取短號（GitHub 回 40 碼）。
pub fn told(ci: &OrderCi) -> Told {
    let OrderCi {
        number,
        said: x,
        head: h,
        now,
        ..
    } = ci;
    let pr = if *number > 0 {
        format!("PR #{number}")
    } else {
        "PR".to_string()
    };
    let first = match now {
        Some(CiNow::Open { head, checks }) => return told_open(ci, &pr, short(head), checks),
        Some(CiNow::Merged) => format!("開始前剛問過 GitHub：{pr} 已經合併了。\n"),
        Some(CiNow::Closed) => format!("開始前剛問過 GitHub：{pr} 已經被關掉了。\n"),
        Some(CiNow::Unknown(why)) => unanswered(&pr, why, h),
        None => unanswered(&pr, "沒問", h),
    };
    Told {
        first,
        old: if x == h {
            String::new()
        } else {
            format!("版本 {x} 是舊的一版，之後推了 {h}。\n")
        },
        fixed: false,
        same: (x == h).then(|| same_line(x, "最後推上去的那一版")),
    }
}

fn unanswered(pr: &str, why: &str, pushed: &str) -> String {
    format!(
        "開始前問 GitHub {pr} 現在怎樣，問不到（{why}）。程式最後推上去的是 {pushed}，它過了沒不知道：\
         不要當成過了，也不要當成還沒過。\n"
    )
}

/// 「版本 X，就是…那一版」那句。
fn same_line(x: &str, which: &str) -> String {
    format!("版本 {x}，就是{which}；你手上的可能已經改過，先看改了沒。\n")
}

/// PR 開著、問到了：`head` 是 GitHub 上現在那一版（短號）。
fn told_open(ci: &OrderCi, pr: &str, head: &str, checks: &Checks) -> Told {
    let OrderCi {
        said: x,
        head: h,
        log,
        ..
    } = ci;
    let same = head == x;
    let from = origin(log.as_ref());
    let fixed = fixed(checks, from);
    let version = if same {
        format!("現在還是 {x}")
    } else {
        format!("現在是 {head}")
    };
    let state = state_words(checks, same, from);
    let pushed = if head == h {
        String::new()
    } else {
        format!("程式最後推的是 {h}。")
    };
    let which = if head == h {
        "最後推上去的那一版"
    } else {
        " GitHub 上現在那一版"
    };
    Told {
        first: format!("開始前剛問過 GitHub：{pr} {version}{state}{pushed}\n"),
        old: after_words(x, head, checks, same, (from, fixed)),
        fixed,
        same: (same && !fixed).then(|| same_line(x, which)),
    }
}

/// 第一句裡「檢查怎樣」那半句。`same`：那句說的版本就是 GitHub 上現在那一版。
fn state_words(checks: &Checks, same: bool, from: Origin) -> String {
    let wait = "先照退回原因改；檢查結果走到等自動檢查那一步會再看。";
    let neither = "這不算沒過，也不算過。";
    match checks {
        Checks::Green if same && fixed(checks, from) => "，後來重跑過，檢查都過了。".to_string(),
        Checks::Green if from == Origin::Here => "，GitHub 上的檢查過了。".to_string(),
        Checks::Green => "，檢查都過了。".to_string(),
        Checks::Red(n) if same => format!("，檢查還是沒過：{}。", names(n)),
        Checks::Red(n) => format!("，檢查沒過：{}。", names(n)),
        Checks::Running if same => format!("，同一版正在重跑，還不知道過了沒。{wait}"),
        Checks::Running => format!("，檢查還在跑，還不知道過了沒。{wait}"),
        Checks::NotStarted(n) => format!(
            "，GitHub 沒有開機器跑 {}（帳號額度用完、付款出問題這類），{neither}",
            names(n)
        ),
        Checks::NotRun(n) => format!(
            "，留給 GitHub 跑的 {} 沒跑（被跳過、沒出現或一直在排隊），{neither}",
            names(n)
        ),
        Checks::AllSkipped => format!("，檢查全部被跳過，{neither}"),
        Checks::Nothing => format!(
            "，一個檢查都沒有（可能還沒排上，或跟主分支衝突：衝突時 GitHub 不跑檢查），{neither}"
        ),
    }
}

/// 舊的失敗已經不用再修：當初是 GitHub 上沒過、現在 GitHub 過了。只在這裡判，題目每一處照它（拿掉當初的條件，表格測試會紅）。
fn fixed(checks: &Checks, from: Origin) -> bool {
    matches!(checks, Checks::Green) && from == Origin::Github
}

/// 第一句後面那幾句：舊的一版怎麼看、這台電腦沒過的提醒。「不用再修」只在 `fixed` 時寫。
fn after_words(
    x: &str,
    head: &str,
    checks: &Checks,
    same: bool,
    (from, fixed): (Origin, bool),
) -> String {
    let mut old = match checks {
        Checks::Green if fixed && same => {
            "下面的紀錄是重跑前的，不用再修；退回原因裡有別的意見就照那些改。\n".to_string()
        }
        _ if same => String::new(),
        Checks::Green if fixed => format!(
            "版本 {x} 是舊的一版，它在 GitHub 上沒過的地方已經不用再修；退回原因裡有別的意見就照那些改。\n"
        ),
        Checks::Red(_) => format!(
            "版本 {x} 是舊的一版，可能跟現在是同一個原因；{head} 的紀錄要等走到等自動檢查那一步才會抓。\n"
        ),
        _ => format!("版本 {x} 是舊的一版。\n"),
    };
    if matches!(checks, Checks::Green) && from == Origin::Here {
        old.push_str(&format!(
            "但版本 {x} 退回是因為這台電腦的檢查沒過，GitHub 過了不代表這台電腦會過；哪幾個沒過寫在退回原因裡，照那些修。\n"
        ));
    }
    old
}
