//! 這台電腦多了使用者沒認過的登入鑰匙、開機自動執行時首頁看得到：每分鐘看三處，跟認過的名單比整行，
//! 多出來的開提醒（`ALERT_ACCESS`），刪掉或認了就收。什麼時候看、怎麼開與收用 `timer_watch.rs` 那一塊。
//!
//! 三處：`~/.ssh/authorized_keys`、`~/.ssh/authorized_keys2`、`crontab -l` 裡 `@reboot` 開頭的行。
//! 名單放資料檔旁邊（`known_path`），只有 `foreman access accept`（`cmd_access.rs`）寫，工作裡的 AI 改不到（`guard/machine.rs`）。
//!
//! 只比整行、不解析鑰匙格式：限制被拿掉也看得出來，也沒有「這行看不懂」；代價是只改備註也會說一次。
//! 讀不到的不當成沒事：滿 `GRACE` 就說。
//!
//! 重試：讀檔、叫 `crontab` 都當暫時的，下一分鐘再試、不設上限；只讀不改，重做沒有副作用。
//!
//! 每分鐘叫一次 `crontab -l`，系統紀錄一天多約 1,440 行，是刻意的：少跑就晚知道，使用者認了也晚消失。
//!
//! 刻意不處理（README 各寫一句）：少了一把不說；系統服務、桌面登入自動開的、一般定時、別的帳號、
//! 改過位置的登入名單都不看；編輯器裡的 AI 存心改名單檔擋不住。

use crate::cmd_job::text::odd_char;
use crate::guard;
use crate::read_file::{RUN_FILE_MAX, new_tmp, read_linked, text};
use crate::run_limited::{self, Ran};
use crate::store::{ALERT_ACCESS, private, writer};
use crate::timer_watch::{About, Look, Seen, State};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

/// 叫哪一支 `crontab`、最多等多久。測試給假的。
#[derive(Debug, Clone, Copy)]
pub struct Crontab {
    pub program: &'static str,
    pub limit: Duration,
}

/// 正式用的：照 PATH 找，它在 `prints::CALLED` 裡，被換成假的那一格會停下。
/// 平常幾毫秒就回來；常看到「10 秒沒回來」、電腦其實沒壞時再加。
pub const CRONTAB: Crontab = Crontab {
    program: "crontab",
    limit: Duration::from_secs(10),
};
/// 一處最多寫幾行，其餘寫「另外還有 N 行」：頁頂那行放不下更多。
const SHOW: usize = 3;
/// 鑰匙備註最多留結尾幾個字、`@reboot` 最多留開頭幾個字。
const NOTE_CHARS: usize = 40;
const JOB_CHARS: usize = 80;
const FORMAT: u32 = 1;

pub const ABOUT: About = About {
    kind: ALERT_ACCESS,
    thread: "access-watch",
    what: "登入鑰匙與開機自動執行",
    name: "登入鑰匙與開機自動執行",
    stuck: "檢查登入鑰匙與開機自動執行時卡住了，現在沒在盯。請編輯器裡的 AI 看 foreman 的系統紀錄\
            （journalctl --user -u foreman）寫了什麼、家目錄讀不讀得到。",
};

const ACCEPT: &str = "在你自己的終端機跑 foreman access accept";

// ---- 三處 ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Keys,
    Keys2,
    Crontab,
}

pub const SPOTS: [Spot; 3] = [Spot::Keys, Spot::Keys2, Spot::Crontab];

impl Spot {
    /// 提醒的 `subject`，也是給人看的名字。
    pub fn name(self) -> &'static str {
        match self {
            Spot::Keys => "authorized_keys",
            Spot::Keys2 => "authorized_keys2",
            Spot::Crontab => "crontab",
        }
    }

    fn kind(self) -> &'static str {
        match self {
            Spot::Keys | Spot::Keys2 => "登入鑰匙",
            Spot::Crontab => "開機自動執行",
        }
    }
}

/// 一行：第幾行（從 1 算）、去掉頭尾空白的整行。
pub type Line = (usize, String);

/// 一處讀到的；讀不到是原因。
pub type Lines = Result<Vec<Line>, String>;

/// 讀三處，照 `SPOTS` 的順序。
pub fn read(ssh_dir: &Path, crontab: Crontab) -> [(Spot, Lines); 3] {
    SPOTS.map(|spot| {
        let lines = match spot {
            Spot::Keys | Spot::Keys2 => keys(&ssh_dir.join(spot.name())),
            Spot::Crontab => reboots(crontab),
        };
        (spot, lines)
    })
}

/// 照 sshd 讀登入名單的規則切行：只認 `\n`，頭尾的空白、tab、`\r` 不算，空行與 `#` 開頭的不是鑰匙。
/// 不是 UTF-8 的位元組用替代字補：備註裡的怪位元組不影響 sshd 放行，不能讓那把看不出來。
fn split(bytes: &[u8]) -> Vec<Line> {
    String::from_utf8_lossy(bytes)
        .split('\n')
        .map(|l| l.trim_matches([' ', '\t', '\r']))
        .enumerate()
        .filter(|(_, l)| !l.is_empty() && !l.starts_with('#'))
        .map(|(i, l)| (i + 1, l.to_string()))
        .collect()
}

fn keys(file: &Path) -> Lines {
    match read_linked(file, RUN_FILE_MAX) {
        Ok(bytes) => Ok(split(&bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn reboots(crontab: Crontab) -> Lines {
    let mut cmd = Command::new(crontab.program);
    // 訊息固定用英文，才認得出「沒有 crontab」。
    cmd.arg("-l").env("LC_ALL", "C").stderr(Stdio::piped());
    let out = match run_limited::run(cmd, None, Some(crontab.limit)) {
        Ok(Ran::Done(out)) => out,
        Ok(Ran::TooLong { .. }) => return Err(format!("{} 秒沒回來", crontab.limit.as_secs())),
        Err(e) => return Err(format!("起不來：{e}")),
    };
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        if out.status.code() == Some(1) && said.contains("no crontab") {
            return Ok(Vec::new());
        }
        let first = said.lines().map(str::trim).find(|l| !l.is_empty());
        let first: String = first.unwrap_or("沒說原因").chars().take(200).collect();
        return Err(shown(&first));
    }
    let mut lines = split(&out.stdout);
    lines.retain(|(_, l)| l.starts_with("@reboot"));
    Ok(lines)
}

/// 控制字元與會讓文字左右顛倒、看不見的字元換成看得見的代碼（`\x1b`、`\u202e`）：使用者才看得出那行動過手腳。
pub fn shown(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match u32::from(c) {
            n if odd_char(c) && n < 0x100 => out.push_str(&format!("\\x{n:02x}")),
            n if odd_char(c) => out.push_str(&format!("\\u{n:04x}")),
            _ => out.push(c),
        }
    }
    out
}

// ---- 認過的名單 ----

/// 認過的名單放哪：資料檔旁邊的 `<資料檔名>-known-access.json`。
/// 不放 `~/.config/foreman/`：那裡工作裡的 AI 改得到。不進每天的備份，丟了就照「還沒認過」說、重認一次。
pub fn known_path(db: &Path) -> PathBuf {
    writer::beside(db, "-known-access.json")
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Known {
    authorized_keys: BTreeSet<String>,
    authorized_keys2: BTreeSet<String>,
    crontab: BTreeSet<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u32,
    lines: Known,
}

impl Known {
    pub fn of(&self, spot: Spot) -> &BTreeSet<String> {
        match spot {
            Spot::Keys => &self.authorized_keys,
            Spot::Keys2 => &self.authorized_keys2,
            Spot::Crontab => &self.crontab,
        }
    }

    pub fn put(&mut self, spot: Spot, lines: &[Line]) {
        let to = match spot {
            Spot::Keys => &mut self.authorized_keys,
            Spot::Keys2 => &mut self.authorized_keys2,
            Spot::Crontab => &mut self.crontab,
        };
        *to = lines.iter().map(|(_, l)| l.clone()).collect();
    }
}

/// 讀名單。檔不在回 `None`；讀不懂回原因。
pub fn load(file: &Path) -> Result<Option<Known>, String> {
    let text = match read_linked(file, RUN_FILE_MAX).and_then(text) {
        Ok(t) => t,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let got: File = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if got.format != FORMAT {
        return Err(format!("format 是 {}，只認得 {FORMAT}", got.format));
    }
    Ok(Some(got.lines))
}

/// 寫名單：先寫暫存檔、收成只有本人讀寫，再改名，被砍也不會留半份。
pub fn save(file: &Path, known: Known) -> Result<(), String> {
    let mut tmp = file.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let all = File {
        format: FORMAT,
        lines: known,
    };
    let text = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
    new_tmp(&tmp)
        .and_then(|mut f| {
            private::only_mine(&tmp)?;
            f.write_all(&text)?;
            f.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, file))
        .map_err(|e| format!("{}：{e}", file.display()))
}

// ---- 看一次 ----

/// 巡查用的「看一次」。
pub fn looker(db: &Path, ssh_dir: PathBuf, crontab: Crontab) -> Look {
    let db = db.to_path_buf();
    Arc::new(move |_| look(&known_path(&db), &ssh_dir, crontab))
}

fn look(known: &Path, ssh_dir: &Path, crontab: Crontab) -> Seen {
    let known = match load(known) {
        Ok(known) => known,
        Err(why) => {
            return Seen::BadList(format!(
                "記下你認得哪些的那份檔讀不懂（{}），現在看不出多了什麼。在你自己的終端機重跑 foreman access accept。",
                shown(&why)
            ));
        }
    };
    let now = read(ssh_dir, crontab);
    let any = |lines: &Lines| lines.as_ref().is_ok_and(|l| !l.is_empty());
    if known.is_none() && now.iter().any(|(_, lines)| any(lines)) {
        return Seen::NoList(format!(
            "還沒記下你認得的登入鑰匙與開機自動執行，多了別人的也看不出來。{ACCEPT}，看過它列的、沒問題就打 yes。"
        ));
    }
    let known = known.unwrap_or_default();
    let each = now.into_iter().map(|(spot, lines)| {
        let state = match lines {
            Err(why) => State::Bad(unread(spot, &why)),
            Ok(lines) => {
                let new: Vec<&Line> = lines
                    .iter()
                    .filter(|(_, l)| !known.of(spot).contains(l))
                    .collect();
                if new.is_empty() {
                    State::Good
                } else {
                    State::Now(more(spot, &new))
                }
            }
        };
        (spot.name().to_string(), state)
    });
    Seen::Each(each.collect())
}

fn unread(spot: Spot, why: &str) -> String {
    format!(
        "讀不到 {}（{why}），多了{}也看不出來。請編輯器裡的 AI 查原因。",
        spot.name(),
        spot.kind()
    )
}

/// 多了哪幾行，與怎麼辦。
fn more(spot: Spot, new: &[&Line]) -> String {
    let (name, kind) = (spot.name(), spot.kind());
    let mut which: Vec<String> = new
        .iter()
        .take(SHOW)
        .map(|(n, line)| match (spot, note(line)) {
            (Spot::Crontab, _) => format!("{name} 第 {n} 行（{}）", job(line)),
            (_, Some(note)) => format!("{name} 第 {n} 行（結尾是「{note}」）"),
            (_, None) => format!("{name} 第 {n} 行"),
        })
        .collect();
    if new.len() > SHOW {
        which.push(format!("另外還有 {} 行", new.len() - SHOW));
    }
    let which = which.join("、");
    let ask = "刪掉那一行，再請編輯器裡的 AI 查是被什麼加的";
    match spot {
        Spot::Keys | Spot::Keys2 => format!(
            "這台電腦多了你沒認過的{kind}：{which}。拿著它的人能從遠端登入這台電腦。\
             是你自己加的，{ACCEPT}；不是的話，在你自己的終端機跑 nano ~/.ssh/{name} {ask}；\
             刪之前先記下這行寫的開始時間（後來才多的會比它晚），查的時候要用。"
        ),
        Spot::Crontab => format!(
            "這台電腦多了你沒認過的{kind}：{which}。每次開機它都會自己跑。\
             是你自己加的，{ACCEPT}；不是的話，跑 crontab -e {ask}。"
        ),
    }
}

/// 鑰匙那行的備註：最後一個空白之後那段，最多留結尾 `NOTE_CHARS` 字。沒有備註時最後那段是鑰匙本體
/// （每一種鑰匙的本體都是 `AAAA` 開頭），回 `None`。不遮字：遮掉就說不出是哪一把。
fn note(line: &str) -> Option<String> {
    let last = line.split([' ', '\t']).next_back()?;
    if last.starts_with("AAAA") || line.split_whitespace().count() < 3 {
        return None;
    }
    let skip = last.chars().count().saturating_sub(NOTE_CHARS);
    Some(shown(&last.chars().skip(skip).collect::<String>()))
}

/// `@reboot` 那行的開頭。先遮字：那行可能帶密碼，而頁頂那句會進資料檔與備份。
fn job(line: &str) -> String {
    let masked = guard::mask(line);
    shown(&masked.chars().take(JOB_CHARS).collect::<String>())
}
