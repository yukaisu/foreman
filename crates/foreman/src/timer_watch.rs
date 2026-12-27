//! 電腦上其他定時工作（備份、日報、寄信這類）停了或沒做成時首頁看得到：照一份清單讀它們本來就會留下的紀錄檔，
//! 有事就開提醒（`ALERT_TIMER`），好了自己收。要盯哪些寫在本機的 `~/.config/foreman/timers.toml`，不寫在程式裡；
//! 每一欄的意思見 README〈盯你電腦的定時工作〉。
//!
//! 清單有兩種段落：`[[timer]]` 盯一件定時工作；`[[errors]]` 盯一份「出錯才加一行」的紀錄（編輯器裡的檢查程式自己壞掉時寫的），
//! 同一支短時間內一直出錯才說。
//!
//! 三塊：`load` 讀清單；`judge`、`judge_errors` 判一件（不碰檔、不看時鐘）；`TimerWatch::patrol` 巡查，跟資料檔裡開著的比，有差才寫。
//!
//! 巡查那一塊也給 `access.rs` 用（多了沒認過的登入鑰匙），兩邊各一個 `TimerWatch`、各一條執行緒，差別寫在 `About`：
//! 紀錄檔的硬碟卡住不會讓鑰匙那邊停盯。
//!
//! 讀清單與紀錄檔在另一條執行緒：紀錄檔可能在沒接上的硬碟，讀它卡住時巡查不能跟著停。
//!
//! 重試：讀不了、起不了執行緒、看到一半當掉、提醒寫不進去都當成暫時的，`LOOK` 後再試、不設次數上限。只讀檔、寫一列，
//! 重做沒有副作用。上一次還沒回來就不起新的；離上一次看成滿 `STUCK` 就在頁頂說沒在盯。
//!
//! 刻意不處理（README 各寫一句）：
//! - 做到一半停掉的那輪會跟下一輪混成一輪：下一輪少了 `need` 時可能判成沒事，前一輪印過 `bad` 時會多亮一輪。
//! - 一直寫、從不收尾也不停的一直算還在跑；一輪超過 `TAIL` 又少了 `need` 的判沒事（只看得到後半）。
//! - 紀錄裡先印收尾那行、之後還接著做事的，連壞幾天時提醒每輪會先消失一下再亮。
//! - `[[errors]]` 的那支壞了、但一直沒人用到，次數湊不滿就不說；紀錄檔剛換新檔時次數從頭算。
//! - 關機很久再開，間隔比 `GRACE` 長的那幾件可能誤亮到下一次跑完。

use crate::access::shown;
use crate::cmd_job::args::moment;
use crate::read_file::{RUN_FILE_MAX, Tail, read_linked, tail, text};
use crate::store::read::Reader;
use crate::store::{ALERT_TIMER, Millis};
use crate::taipei;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// 多久看一次。最勤的定時每分鐘一次，看得更勤也不會更早知道。
pub const LOOK: Duration = Duration::from_secs(60);
/// 一件要連續看到這麼久都不對才說：下一輪自己好的不吵人。
pub use crate::batch_watch::GRACE;
/// 離上一次看成這麼久，就說沒在盯。平常看一次不到一秒，5 分鐘是連五次都沒成。
pub const STUCK: Duration = Duration::from_secs(5 * 60);
/// 紀錄檔只看尾端這麼多。2026-12-27 量過的定時工作，最長一輪 32 KB。
pub const TAIL: u64 = 64 << 10;
/// 還沒收尾、但這麼久以內還在寫的，算還在跑（毫秒）。
pub const WRITING: Millis = 15 * 60_000;
/// 暫停檔寫的時間最遠收到多久以後（毫秒）：寫錯成很久以後的不能讓它一直不判。
const PAUSE_MAX: Millis = 24 * 60 * 60_000;
/// `[[errors]]` 一則最多寫幾支、一支的名字最多幾個字：頁頂那行放不下更多。
const SHOW: usize = 3;
const NAME_CHARS: usize = 40;
const FORMAT: u32 = 1;

const NO_LIST_FIX: &str = "請編輯器裡的 AI 照 README〈盯你電腦的定時工作〉";
const STUCK_TEXT: &str = "讀定時工作的紀錄檔卡住了，現在沒在盯。請編輯器裡的 AI 看清單裡有沒有檔放在沒接上的硬碟，\
     改好之後重開 foreman。";

// ---- 清單 ----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u32,
    #[serde(default, rename = "timer")]
    timers: Vec<Timer>,
    #[serde(default)]
    errors: Vec<Errors>,
}

/// 讀懂的清單。
#[derive(Debug, Clone)]
pub struct List {
    pub timers: Vec<Timer>,
    pub errors: Vec<Errors>,
}

/// 清單的一段 `[[timer]]`。打錯字的欄位要擋：略過等於默默少盯。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timer {
    /// 提醒的 `subject`。
    pub key: String,
    pub name: String,
    pub file: PathBuf,
    pub stale_minutes: u32,
    /// 一輪正常收尾那行有其中一個；沒寫的話整份檔就是最近一輪。
    #[serde(default)]
    pub ok: Vec<String>,
    /// 有這些字的行當沒看到。
    #[serde(default)]
    pub skip: Vec<String>,
    /// 一輪裡出現其中一個就算沒做成。
    #[serde(default)]
    pub bad: Vec<String>,
    /// 一輪裡每一組至少要出現一個，少一組就算沒做成。
    #[serde(default)]
    pub need: Vec<Vec<String>>,
    /// 連續幾輪沒做成才說。
    #[serde(default = "one")]
    pub bad_rounds: u32,
    /// 裡面是未來 24 小時內的秒數（Unix 時間）就先不判。
    #[serde(default)]
    pub pause_file: Option<PathBuf>,
    pub impact: String,
    pub fix: String,
}

/// 清單的一段 `[[errors]]`：出錯才加一行的紀錄檔，一行用 tab 隔開：帶時差的時間、哪一支、給人看的名字、原因。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Errors {
    /// 提醒的 `subject`；跟 `[[timer]]` 的合起來不能重複。
    pub key: String,
    pub name: String,
    pub file: PathBuf,
    /// 同一支在 `within_minutes` 內滿幾次才說。
    pub times: u32,
    pub within_minutes: u32,
    pub impact: String,
    pub fix: String,
}

fn one() -> u32 {
    1
}

/// 讀清單。檔不在回 `None`；讀不懂回錯，寫哪個檔、哪裡錯。TOML 本身讀不懂一次只說第一個錯；讀得懂之後的一次全列。
pub fn load(file: &Path, home: &Path) -> Result<Option<List>, String> {
    let at = file.display();
    let text = match read_linked(file, RUN_FILE_MAX).and_then(text) {
        Ok(t) => t,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{at} 讀不到（{e}）")),
    };
    let mut parsed: File = toml::from_str(&text).map_err(|e| {
        let line = e.span().map_or(String::new(), |s| {
            let before = text.get(..s.start).unwrap_or(&text);
            format!(" 第 {} 行", before.matches('\n').count() + 1)
        });
        format!("{at}{line}：{}", e.message().replace('\n', "，"))
    })?;
    if parsed.format != FORMAT {
        return Err(format!(
            "{at}：format 是 {}，只認得 {FORMAT}",
            parsed.format
        ));
    }
    let (mut keys, mut wrong) = (BTreeSet::new(), Vec::new());
    let timers = parsed.timers.iter_mut().map(|t| {
        let mut bad = t.settle_paths(home);
        bad.extend(t.problems());
        (t.key.clone(), bad)
    });
    let errors = parsed.errors.iter_mut().map(|e| {
        let mut bad: Vec<String> = settle("file", &mut e.file, home).into_iter().collect();
        bad.extend(e.problems());
        (e.key.clone(), bad)
    });
    for (key, mut bad) in timers.chain(errors) {
        if !keys.insert(key.clone()) {
            bad.push("key 跟前面的重複".to_string());
        }
        wrong.extend(bad.iter().map(|why| format!("「{key}」的 {why}")));
    }
    if wrong.is_empty() {
        Ok(Some(List {
            timers: parsed.timers,
            errors: parsed.errors,
        }))
    } else {
        Err(format!("{at}：{}", wrong.join("；")))
    }
}

/// `~/` 開頭的換成家目錄底下；換完還不是絕對路徑的回錯。
fn settle(field: &str, path: &mut PathBuf, home: &Path) -> Option<String> {
    if let Ok(rest) = path.strip_prefix("~") {
        *path = home.join(rest);
    }
    (!path.is_absolute()).then(|| format!("{field} 要寫絕對路徑或 ~/ 開頭"))
}

/// 兩種段落都有的：`key` 用的字、給人看的三句不能空、次數與分鐘不能是 0。
fn basics(key: &str, texts: [&str; 3], counts: [(&str, u32); 2]) -> Vec<String> {
    let mut wrong = Vec::new();
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    if key.is_empty() || !key.chars().all(plain) {
        wrong.push("key 只能用英文字母、數字與 -".to_string());
    }
    for (field, text) in ["name", "impact", "fix"].into_iter().zip(texts) {
        if text.trim().is_empty() {
            wrong.push(format!("{field} 是空的"));
        }
    }
    for (field, n) in counts {
        if n == 0 {
            wrong.push(format!("{field} 不能是 0"));
        }
    }
    wrong
}

/// 頁頂那一整行。
fn words(name: &str, what: &str, impact: &str, fix: &str, file: &Path) -> String {
    format!("{name}：{what}{impact}{fix}（紀錄檔：{}）", file.display())
}

impl Errors {
    fn problems(&self) -> Vec<String> {
        basics(
            &self.key,
            [&self.name, &self.impact, &self.fix],
            [
                ("times", self.times),
                ("within_minutes", self.within_minutes),
            ],
        )
    }

    fn words(&self, what: &str) -> String {
        words(&self.name, what, &self.impact, &self.fix, &self.file)
    }
}

impl Timer {
    fn settle_paths(&mut self, home: &Path) -> Vec<String> {
        let paths = [
            ("file", Some(&mut self.file)),
            ("pause_file", self.pause_file.as_mut()),
        ];
        paths
            .into_iter()
            .filter_map(|(field, path)| settle(field, path?, home))
            .collect()
    }

    fn problems(&self) -> Vec<String> {
        let mut wrong = basics(
            &self.key,
            [&self.name, &self.impact, &self.fix],
            [
                ("stale_minutes", self.stale_minutes),
                ("bad_rounds", self.bad_rounds),
            ],
        );
        // 空字串什麼都比得到，空的一組永遠湊不到。
        let blank = |words: &[String]| words.iter().any(|w| w.trim().is_empty());
        for (field, hit) in [
            ("ok", blank(&self.ok)),
            ("skip", blank(&self.skip)),
            ("bad", blank(&self.bad)),
            ("need", self.need.iter().any(|g| g.is_empty() || blank(g))),
        ] {
            if hit {
                wrong.push(format!("{field} 裡有空的"));
            }
        }
        if self.bad_rounds > 1 && self.ok.is_empty() {
            wrong.push("bad_rounds 大於 1 時要寫 ok，不然分不出一輪一輪".to_string());
        }
        wrong
    }

    fn words(&self, what: &str) -> String {
        words(&self.name, what, &self.impact, &self.fix, &self.file)
    }
}

// ---- 判一件 ----

/// 一件工作現在怎樣。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Good,
    /// 還在寫這一輪：不開也不收。
    Running,
    /// 不對，與要說的那句；連續滿 `GRACE` 才說。
    Bad(String),
    /// 不對，馬上說：等了也不會自己好的，或判的時候已經看了一段時間。
    Now(String),
}

impl State {
    /// 把要說的那句換成整行。
    fn map(self, whole: impl FnOnce(&str) -> String) -> State {
        match self {
            State::Bad(what) => State::Bad(whole(&what)),
            State::Now(what) => State::Now(whole(&what)),
            fine @ (State::Good | State::Running) => fine,
        }
    }
}

fn failed() -> State {
    State::Bad("最近一次沒做成。".to_string())
}

fn unreadable(why: &str) -> State {
    State::Bad(format!("紀錄檔讀不了（{why}），不知道有沒有在跑。"))
}

fn has(line: &str, words: &[String]) -> bool {
    words.iter().any(|w| line.contains(w.as_str()))
}

/// 照紀錄檔尾端的字判一件。`cut`：前面還有、沒讀進來的；`modified`：檔最後一次被寫的時間。
/// 句子裡不放次數與經過多久：字變了會當成新的一則，使用者收起來的那行又冒出來。
pub fn judge(t: &Timer, text: &str, cut: bool, modified: Millis, now: Millis) -> State {
    let age = now.saturating_sub(modified);
    if age > Millis::from(t.stale_minutes) * 60_000 {
        let since = taipei::day_clock(modified);
        return State::Bad(format!("從 {since} 之後就沒再跑。"));
    }
    let lines = text
        .lines()
        .filter(|l| !l.trim().is_empty() && !has(l, &t.skip));
    // 前半沒讀到的那一輪不看 `need`：該有的字可能就在前半。
    let went_wrong = |round: &[&str], cut: bool| {
        round.iter().any(|l| has(l, &t.bad))
            || (!cut && t.need.iter().any(|g| !round.iter().any(|l| has(l, g))))
    };
    if t.ok.is_empty() {
        if cut {
            return unreadable("超過 64 KB");
        }
        let all: Vec<&str> = lines.collect();
        return if went_wrong(&all, false) {
            failed()
        } else {
            State::Good
        };
    }
    let (mut rounds, mut rest) = (Vec::new(), Vec::new());
    for line in lines {
        rest.push(line);
        if has(line, &t.ok) {
            rounds.push(std::mem::take(&mut rest));
        }
    }
    // 尾端沒收尾，或整段找不到收尾（含空檔）：還在寫就等它，不然就是做到一半停了。
    // 這種不看 `bad_rounds`：連停好幾天也分不出是幾輪。
    if !rest.is_empty() || rounds.is_empty() {
        return if age <= WRITING {
            State::Running
        } else {
            failed()
        };
    }
    let row = rounds
        .iter()
        .enumerate()
        .rev()
        .take_while(|(i, round)| went_wrong(round, cut && *i == 0))
        .count();
    if row < t.bad_rounds as usize {
        State::Good
    } else if t.bad_rounds > 1 {
        State::Bad("連續好幾次沒做成。".to_string())
    } else {
        failed()
    }
}

/// 使用者自己按了暫停：檔裡是未來 24 小時內的秒數。檔不在、讀不懂都當沒暫停。
fn paused(file: &Path, now: Millis) -> bool {
    let until = read_linked(file, 1024)
        .and_then(text)
        .ok()
        .and_then(|t| t.trim().parse::<Millis>().ok())
        .and_then(|secs| secs.checked_mul(1000));
    until.is_some_and(|u| u > now && u - now <= PAUSE_MAX)
}

/// 讀一件的紀錄檔再判。
fn check(t: &Timer, now: Millis) -> State {
    if t.pause_file.as_deref().is_some_and(|f| paused(f, now)) {
        return State::Good;
    }
    match tail(&t.file, TAIL) {
        // 不成字的位元組用替代字補：紀錄裡混進一個怪檔名，不該整份讀不了。
        Ok(Tail {
            bytes,
            cut,
            modified,
        }) => judge(t, &String::from_utf8_lossy(&bytes), cut, modified, now),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            State::Bad("紀錄檔不在，不知道有沒有在跑。".to_string())
        }
        Err(e) => unreadable(&e.to_string()),
    }
}

/// 照出錯紀錄檔尾端的字判：同一支在 `within_minutes` 內滿 `times` 次就馬上說，那段時間本身就是緩衝。
/// 讀不懂的行跳過；有字卻一行都讀不懂是紀錄檔的寫法變了。
pub fn judge_errors(e: &Errors, text: &str, now: Millis) -> State {
    let from = now.saturating_sub(Millis::from(e.within_minutes) * 60_000);
    let (mut any, mut read) = (false, false);
    // 哪一支 → （給人看的名字, 次數）。
    let mut count: BTreeMap<&str, (&str, u32)> = BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        any = true;
        let mut cells = line.split('\t');
        let at = cells.next().and_then(|t| moment(t.trim()).ok());
        let which = cells.next().map(str::trim).filter(|w| !w.is_empty());
        let (Some(at), Some(which)) = (at, which) else {
            continue;
        };
        read = true;
        if (from..=now).contains(&at) {
            let name = cells.next().map(str::trim).filter(|n| !n.is_empty());
            let entry = count.entry(which).or_default();
            *entry = (name.unwrap_or(which), entry.1 + 1);
        }
    }
    if any && !read {
        return errors_unread("看不懂它的寫法");
    }
    // 兩支同名的寫一次就好；先去重複再截短，前面一樣的兩支才不會併成一支。
    let names: BTreeSet<&str> = count
        .into_values()
        .filter(|(_, n)| *n >= e.times)
        .map(|(name, _)| name)
        .collect();
    if names.is_empty() {
        return State::Good;
    }
    let more = match names.len().saturating_sub(SHOW) {
        0 => String::new(),
        n => format!("、另外還有 {n} 支，"),
    };
    let names: Vec<String> = names
        .into_iter()
        .take(SHOW)
        .map(|name| {
            let name: String = name.chars().take(NAME_CHARS).collect();
            format!("「{}」", shown(&name))
        })
        .collect();
    State::Now(format!(
        "{}{more}{} 分鐘內出錯 {} 次以上。",
        names.join("、"),
        e.within_minutes,
        e.times
    ))
}

fn errors_unread(why: &str) -> State {
    State::Bad(format!("紀錄檔讀不了（{why}），不知道有沒有在出錯。"))
}

/// 讀一份出錯紀錄再判。檔不在是還沒出過錯；連資料夾都不在，多半是路徑寫錯。
fn check_errors(e: &Errors, now: Millis) -> State {
    match tail(&e.file, TAIL) {
        Ok(got) => judge_errors(e, &String::from_utf8_lossy(&got.bytes), now),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            if e.file.parent().is_some_and(Path::is_dir) {
                State::Good
            } else {
                errors_unread("放它的資料夾不在")
            }
        }
        Err(err) => errors_unread(&err.to_string()),
    }
}

// ---- 巡查 ----

/// 看一次的結果。
#[derive(Debug, Clone)]
pub enum Seen {
    /// 沒有清單，與要說的整句。
    NoList(String),
    /// 清單讀不懂，與要說的整句。
    BadList(String),
    /// 清單裡每一件的（`key`, 現在怎樣）；`Bad` 裡已經是整行。
    Each(Vec<(String, State)>),
}

/// 看一次（測試換成卡住、當掉的）。
pub type Look = Arc<dyn Fn(Millis) -> Seen + Send + Sync>;
/// 開（`Some`）或收（`None`）哪一件的提醒，寫不進資料檔回那句話。
pub type Tell<'a> = &'a mut dyn FnMut(&str, Option<String>) -> Result<(), String>;

/// 讀清單、逐件判。
fn look(list: &Path, home: &Path, now: Millis) -> Seen {
    match load(list, home) {
        Ok(None) => Seen::NoList(format!(
            "沒有定時工作的清單（{}），現在沒在盯電腦的定時工作。{NO_LIST_FIX}寫一份；不需要盯就只寫一行 format = 1。",
            list.display()
        )),
        Err(why) => Seen::BadList(format!(
            "定時工作的清單讀不懂，改好之前沒在盯：{why}。{NO_LIST_FIX}改。"
        )),
        Ok(Some(list)) => {
            let timers = list.timers.iter().map(|t| {
                let state = check(t, now).map(|what| t.words(what));
                (t.key.clone(), state)
            });
            let errors = list.errors.iter().map(|e| {
                let state = check_errors(e, now).map(|what| e.words(what));
                (e.key.clone(), state)
            });
            Seen::Each(timers.chain(errors).collect())
        }
    }
}

/// 盯的是哪一種東西：提醒的種類、執行緒的名字、印錯誤時怎麼稱呼、卡住時頁頂那句。
#[derive(Debug)]
pub struct About {
    pub kind: &'static str,
    pub thread: &'static str,
    pub what: &'static str,
    /// 「讀不了…的提醒」中間那個稱呼。
    pub name: &'static str,
    pub stuck: &'static str,
}

const TIMERS: About = About {
    kind: ALERT_TIMER,
    thread: "timer-watch",
    what: "定時工作的紀錄檔",
    name: "定時工作",
    stuck: STUCK_TEXT,
};

/// 巡查用的那一塊。清單本身的事（不在、讀不懂、卡住）共用一則，`subject` 是空字串。
pub struct TimerWatch {
    db: PathBuf,
    about: &'static About,
    /// `None`：資料檔不在預設位置（測試環境、測試），不看這台電腦的。
    look: Option<Look>,
    going: Option<Receiver<Seen>>,
    next: Option<Instant>,
    /// 上一次看成的時間；還沒看成過就是第一次開始看的時間。
    seen: Option<Instant>,
    /// 上一次沒看成（當掉、起不了）。
    lost: bool,
    /// 每一件從什麼時候起一直不對。
    bad_since: BTreeMap<String, Instant>,
    /// 上次印的行，一樣就不再印。
    said: Vec<String>,
}

impl TimerWatch {
    /// `list`：清單放哪，`None` 就不看；`home`：清單裡 `~/` 換成哪裡。
    pub fn new(db: &Path, list: Option<PathBuf>, home: PathBuf) -> TimerWatch {
        let look = list.map(|list| -> Look { Arc::new(move |now| look(&list, &home, now)) });
        TimerWatch::with(db, look)
    }

    /// 測試換掉「看一次」用。
    pub fn with(db: &Path, look: Option<Look>) -> TimerWatch {
        TimerWatch::about(db, look, &TIMERS)
    }

    /// 盯別種東西。
    pub fn about(db: &Path, look: Option<Look>, about: &'static About) -> TimerWatch {
        TimerWatch {
            db: db.to_path_buf(),
            about,
            look,
            going: None,
            next: None,
            seen: None,
            lost: false,
            bad_since: BTreeMap::new(),
            said: Vec::new(),
        }
    }

    /// 有沒有一次正在看（測試等它看完用）。
    pub fn busy(&self) -> bool {
        self.going.is_some()
    }

    /// 控制程式每一輪叫這支，回要印的行；看的動作在另一條執行緒，這裡不等它。
    pub fn patrol(&mut self, now: Millis, at: Instant, tell: Tell) -> Vec<String> {
        let Some(look) = self.look.clone() else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        let mut news = false;
        match self.going.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => {}
            Some(Ok(seen)) => {
                (self.going, self.lost, self.seen, news) = (None, false, Some(at), true);
                lines.extend(self.settle(seen, at, tell));
            }
            Some(Err(TryRecvError::Disconnected)) => {
                (self.going, self.lost, news) = (None, true, true);
                lines.push(format!("看{}看到一半程式自己出錯，會再試", self.about.what));
            }
        }
        if self.next.is_none_or(|t| at >= t) {
            self.next = Some(at + LOOK);
            let since = *self.seen.get_or_insert(at);
            if (self.lost || self.busy()) && at.duration_since(since) >= STUCK {
                // 中間斷了一段沒看，不算連續。
                self.bad_since.clear();
                let want = BTreeMap::from([(String::new(), self.about.stuck.to_string())]);
                let unwritten = self.hand_over(want, &|_| true, tell);
                news |= !unwritten.is_empty();
                lines.extend(unwritten);
            }
            if !self.busy() {
                let (send, back) = mpsc::channel();
                let started = std::thread::Builder::new()
                    .name(self.about.thread.to_string())
                    // 收的那頭先走了（控制程式停下）也沒關係：整支程式跟著結束。
                    .spawn(move || drop(send.send(look(now))));
                match started {
                    Ok(_) => self.going = Some(back),
                    Err(e) => {
                        (self.lost, news) = (true, true);
                        lines.push(format!("看不了{}，會再試：{e}", self.about.what));
                    }
                }
            }
        }
        if !news || lines == self.said {
            return Vec::new();
        }
        self.said.clone_from(&lines);
        lines
    }

    /// 收下看到的：哪幾則該開、哪幾則先不動，其餘開著的收掉。
    fn settle(&mut self, seen: Seen, at: Instant, tell: Tell) -> Vec<String> {
        let (mut want, mut keep) = (BTreeMap::new(), BTreeSet::new());
        let each = match seen {
            Seen::NoList(text) => {
                self.bad_since.clear();
                want.insert(String::new(), text);
                return self.hand_over(want, &|_| false, tell);
            }
            Seen::BadList(text) => {
                self.bad_since.clear();
                want.insert(String::new(), text);
                return self.hand_over(want, &|_| true, tell);
            }
            Seen::Each(each) => each,
        };
        self.bad_since
            .retain(|key, _| each.iter().any(|(k, _)| k == key));
        for (key, state) in each {
            match state {
                State::Good => {
                    self.bad_since.remove(&key);
                }
                State::Running => {
                    keep.insert(key);
                }
                // 多了一把鑰匙這種，等 20 分鐘沒有好處。
                State::Now(text) => {
                    self.bad_since.remove(&key);
                    want.insert(key, text);
                }
                State::Bad(text) => {
                    let since = *self.bad_since.entry(key.clone()).or_insert(at);
                    if at.duration_since(since) >= GRACE {
                        want.insert(key, text);
                    } else {
                        keep.insert(key);
                    }
                }
            }
        }
        self.hand_over(want, &|key| keep.contains(key), tell)
    }

    /// 跟資料檔裡開著的比，有差才寫；回寫不進去的原因。開著哪些每次從資料檔讀、不自己記：重開之後才接得上。
    fn hand_over(
        &self,
        mut want: BTreeMap<String, String>,
        keep: &dyn Fn(&str) -> bool,
        tell: Tell,
    ) -> Vec<String> {
        let open = match Reader::open(&self.db).and_then(|r| r.open_alerts(self.about.kind)) {
            Ok(open) => open,
            Err(e) => return vec![format!("讀不了{}的提醒開著哪些：{e}", self.about.name)],
        };
        let mut lines = Vec::new();
        for (subject, raw) in open {
            match want.get(&subject) {
                Some(text) if *text == raw => {
                    want.remove(&subject);
                }
                Some(_) => {}
                None if keep(&subject) => {}
                None => lines.extend(tell(&subject, None).err()),
            }
        }
        for (subject, text) in want {
            lines.extend(tell(&subject, Some(text)).err());
        }
        lines.dedup();
        lines
    }
}
