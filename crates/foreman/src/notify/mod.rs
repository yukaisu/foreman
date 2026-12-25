//! 工作停下等你、foreman 停過、foreman 卡住時，送一則短訊到 Google Chat。沒貼收訊網址就完全不送。
//!
//! 送到公司外的服務，所以訊息只有工作編號、固定的字與時間：不寫標題、專案、題目、停下的原因原文。
//! 怎麼送、收訊網址放哪在 `chat.rs`；foreman 整支停掉、系統不再起它的那則由 `cmd_notify.rs` 送。
//!
//! 分兩半：`Notifier` 只看輸入判斷要不要送、送什麼（不碰檔案、時鐘），`start` 起一條自己的執行緒去讀、去送，
//! 巡查不等它。等你的判斷用首頁同一份（`web::data::seen`），首頁沒列的就不會通知。
//!
//! 規則：
//! - 停下滿 `Times::gather` 才送；任何兩則至少隔 `Times::gap`，這段時間停下的合成一則。
//! - 送過的記在 `told`，同一件不再送；處理掉（不在等你了）就忘掉，之後又停下會再送。
//! - 沒送到最多再試 `Times::retry` 那幾次，之後等有新的事才一起送；被拒收的等換了網址才再送。次數只放記憶體，
//!   重開從頭算；間隔存檔，所以一直當掉重開也不會洗版。
//! - 送之前先把這次的時間寫進檔，寫不進去就不送、頁頂提醒：那個檔寫不進去時若照送，每次重開都會忘了剛送過。
//!   送成功才記 `told`；兩次寫檔之間被砍會重送一次（使用者選過寧可多發）。
//! - 停過：起來時檔裡有上次活著的時間就算停過一次。你自己重開、換新版（收到停止訊號、好好停下）在 `Times::planned`
//!   內回來的不算。這次活滿 `gather` 或累積滿 `STOPS_ENOUGH` 次才送，兩則至少隔 `Times::stop_gap`。

pub mod chat;

use crate::cmd_table::say;
use crate::store::read::Reader;
use crate::store::{Changed, JobId, Millis, Read, StoreError, private, writer};
use crate::web::data::{looking, seen};
use crate::worker::gate::Gate;
use crate::{read_file, taipei};
use chat::{Load, Sent};
use foreman_core::needs_you::{Waiting, YouKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// 狀態檔的格式；不一樣的當成沒有。
const FORMAT: u32 = 1;
/// 狀態檔最多讀多大：一件約 40 個字，一萬件也放得下。
const STATE_MAX: u64 = 1 << 20;
/// 停過累積滿幾次就送，不等這次活滿 `gather`：每次都活不久時才說得出來。3：系統一分鐘內起 5 次就放棄，要趕在那之前。
const STOPS_ENOUGH: u32 = 3;
/// 一則最多列幾件，其餘寫「還有 N 件」。手機上看得完；你常看到「還有」時再加。
const SHOWN: usize = 10;
/// 停下控制程式時最多等它多久：正在送的那則送不完就不等。平常送一則不到 1 秒；停下常把送到一半的砍掉時再加。
const FINISH: Duration = Duration::from_secs(2);

/// 各種等待（毫秒）。數字是使用者看過計畫定的，通知太吵或太慢時改這裡。測試用 `FOREMAN_TEST_NOTIFY_SPEED` 整組除以同一個數。
#[derive(Debug, Clone)]
pub struct Times {
    /// 停下多久才送：一分鐘內就處理掉的不吵。
    pub gather: Millis,
    /// 任兩則至少隔多久。5 分鐘：好幾件接連停下合成一則，太常響會被關靜音。
    pub gap: Millis,
    /// 沒送到之後各等多久再試；用完就放棄。1、5、30 分鐘：短的斷線馬上補上，長的不一直試。
    pub retry: Vec<Millis>,
    /// 兩則「停過」至少隔多久。1 小時：一直當掉時說次數就好。
    pub stop_gap: Millis,
    /// 好好停下之後多久內回來算你自己重開。換新版要編譯，幾分鐘內會回來。
    pub planned: Millis,
    /// 執行緒多久醒一次。5 秒：貼上網址後很快看得到「接好了」，醒來多半只讀一個小檔。
    pub wake: Millis,
    /// 沒有變動時多久重讀一次資料檔、多久記一次「還活著」。
    pub beat: Millis,
}

impl Times {
    pub fn normal() -> Times {
        const MIN: Millis = 60_000;
        Times {
            gather: MIN,
            gap: 5 * MIN,
            retry: vec![MIN, 5 * MIN, 30 * MIN],
            stop_gap: 60 * MIN,
            planned: 10 * MIN,
            wake: 5_000,
            beat: MIN,
        }
    }

    /// 正式的；測試把它縮短。
    pub fn from_env() -> Times {
        let by = speed();
        let mut t = Times::normal();
        let fields = [
            &mut t.gather,
            &mut t.gap,
            &mut t.stop_gap,
            &mut t.planned,
            &mut t.wake,
            &mut t.beat,
        ];
        for v in fields.into_iter().chain(&mut t.retry) {
            *v = (*v / by).max(1);
        }
        t
    }
}

/// 所有等待除以多少：平常 1，測試用 `FOREMAN_TEST_NOTIFY_SPEED` 調快。
pub(crate) fn speed() -> Millis {
    std::env::var("FOREMAN_TEST_NOTIFY_SPEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|n| *n >= 1)
        .unwrap_or(1)
}

/// 一件在等你的工作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wait {
    pub job: JobId,
    /// 認「是不是同一次停下」。
    pub key: String,
    /// AI 問的題：還沒答的那幾題。答掉其中一題不算新的事。
    pub questions: BTreeSet<i64>,
    pub since: Option<Millis>,
    /// 在等什麼，固定的一句。
    pub what: &'static str,
}

impl Wait {
    /// 說過 `told` 那次，這次還要不要說。
    fn covered(&self, told: &Told) -> bool {
        if self.questions.is_empty() {
            told.key == self.key
        } else {
            self.questions.is_subset(&told.questions)
        }
    }
}

/// 每一類寫什麼。不寫 `_`：多一類時這裡編不過。
pub fn words(kind: YouKind) -> &'static str {
    match kind {
        YouKind::Choose => "AI 有一題要你選",
        YouKind::ConfirmDirection => "等你確認方向",
        YouKind::ConfirmStart => "等你看一眼再開始",
        YouKind::ApprovePlan => "等你核准計畫",
        YouKind::MissingFact => "缺一項資料要你補",
        YouKind::Mockup => "等你看示意圖",
        YouKind::FirstTake => "等你看第一版",
        YouKind::Scope => "改的範圍超出原本說的，等你決定",
        YouKind::CiFiles => "改到 GitHub 的自動流程，等你看過",
        YouKind::ChildCancelled => "有子工作取消了，等你決定",
        YouKind::Failed => "沒過或沒做完，停下了",
        YouKind::Unreadable => "資料讀不出來",
        YouKind::Merge => "做好了，等你合併",
        YouKind::Report => "有報告要你看",
        YouKind::ByHand => "有一件要你親手做",
        YouKind::Other => "停在一關，等你決定",
    }
}

/// 現在在等你的每一件：首頁列在「等你」與「沒過」的那些。
pub fn waits(reader: &Reader, now: Millis) -> Result<Vec<Wait>, StoreError> {
    reader.one_read(|s| {
        let all = s.jobs()?;
        let reports: BTreeSet<JobId> = (looking(s, &all)?.iter()).map(|(r, _)| r.row.id).collect();
        let id = |read: &Read| match read {
            Read::Ok(r) => r.row.id,
            Read::Unreadable(u) => u.id,
        };
        let ids: Vec<JobId> = all.iter().map(id).collect();
        let mut sides = s.sides(&ids)?;
        let mut out = Vec::new();
        for read in &all {
            let job = id(read);
            let side = sides.remove(&job).unwrap_or_default();
            let seen = seen(read, &side, now);
            if !matches!(seen.state, Some("needs_you" | "failed")) {
                continue;
            }
            let Some(you) = seen.you else {
                out.push(Wait {
                    job,
                    key: "unreadable".to_string(),
                    questions: BTreeSet::new(),
                    since: None,
                    what: words(YouKind::Unreadable),
                });
                continue;
            };
            let kind = you.need.kind();
            let questions = match &you.need.waiting {
                Waiting::Choose { questions } => questions.iter().copied().collect(),
                _ => BTreeSet::new(),
            };
            out.push(Wait {
                job,
                key: format!("{}:{}", kind.code(), you.since.unwrap_or(0)),
                questions,
                since: you.since,
                what: if reports.contains(&job) {
                    "改版報告等你看"
                } else {
                    words(kind)
                },
            });
        }
        Ok(out)
    })
}

/// 說過的一次。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Told {
    key: String,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    questions: BTreeSet<i64>,
}

/// 停過、還沒說的：幾次，最近一次從幾點停到幾點。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Stops {
    count: u32,
    last: Option<(Millis, Millis)>,
}

/// 存檔的那一份（`<資料檔名>-notify.json`）。沒有收訊網址時沒有這個檔。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    format: u32,
    /// 認收訊網址換了沒的短碼（`chat::Webhook::space`）；空的是還沒有過網址。
    space: String,
    /// 換了網址、還沒說「接好了」。
    hello: bool,
    told: BTreeMap<JobId, Told>,
    /// 上次還活著是幾點。
    alive: Option<Millis>,
    stops: Stops,
    /// 上次好好停下是幾點；一起來就清掉，之後很快當掉才不會被當成你自己重開。
    stopped: Option<Millis>,
    last_sent: Option<Millis>,
    last_stop_sent: Option<Millis>,
}

/// 狀態檔：資料檔旁邊的 `<資料檔名>-notify.json`。
pub fn state_path(db: &Path) -> PathBuf {
    writer::beside(db, "-notify.json")
}

/// 讀狀態檔；不在、讀不懂、格式不同都是 `None`（重新開始）。
pub fn read_saved(path: &Path) -> Option<Saved> {
    let (bytes, _) = read_file::read_regular(path, STATE_MAX).ok()?;
    let saved: Saved = serde_json::from_slice(&bytes).ok()?;
    (saved.format == FORMAT).then_some(saved)
}

impl Saved {
    /// foreman 上次還活著是幾點（`cmd_notify.rs` 拿來認這次停下說過沒）。
    pub fn alive(&self) -> Option<Millis> {
        self.alive
    }
}

/// 送出去的一則包了哪些事：送到了才記成說過。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Batch {
    told: Vec<(JobId, Told)>,
    /// 這則包的事各一個名字，認「放棄之後有沒有新的事」。
    names: BTreeSet<String>,
    stops: bool,
    stall: Option<Millis>,
    /// 這則之前的 `last_sent`、`last_stop_sent`：沒送就放回去。
    before: (Option<Millis>, Option<Millis>),
}

/// 要不要送、送什麼。不碰檔案、時鐘。
#[derive(Debug)]
pub struct Notifier {
    times: Times,
    saved: Saved,
    /// 這次幾點起來。
    opened: Millis,
    /// 首頁的網址；網頁沒開成是 `None`，訊息不帶連結。
    page: Option<String>,
    waits: Vec<Wait>,
    /// 沒有「從幾點起」的那幾件，這次開著第一次看到的時間。
    first: BTreeMap<JobId, Millis>,
    /// 上一次醒來看到的卡住：連兩次都一樣才算，整台電腦睡醒那一下不誤報。
    stall_seen: Option<Millis>,
    stall_told: Option<Millis>,
    tries: usize,
    /// 上一則沒送到的包了哪些事：下一則多了別的事，次數從頭算。
    tried: BTreeSet<String>,
    /// 沒送到之後，到這時候才再試。
    again: Option<Millis>,
    /// 試完還是沒送到的那幾件事：沒有新的就不再送。
    gave_up: BTreeSet<String>,
    /// 「停過」那則送了沒送到：重試、有新的事一起送時不受 `stop_gap` 限制。只放記憶體，一直當掉重開時照樣隔開。
    stops_unsent: bool,
    /// 被拒收：換了網址才再送。
    refused: bool,
    sending: Option<Batch>,
}

impl Notifier {
    /// 起來：算上次是不是意外停掉的。
    pub fn open(saved: Option<Saved>, now: Millis, page: Option<String>, times: Times) -> Notifier {
        let mut saved = saved.unwrap_or_default();
        saved.format = FORMAT;
        if let Some(alive) = saved.alive {
            // 時鐘被校正往回（`at` 在未來）也算剛停下。
            let back = |at: Millis| now - at <= times.planned;
            if !saved.stopped.is_some_and(back) {
                saved.stops.count = saved.stops.count.saturating_add(1);
                saved.stops.last = Some((saved.stopped.unwrap_or(alive), now));
            }
        }
        saved.stopped = None;
        saved.alive = Some(now);
        Notifier {
            times,
            saved,
            opened: now,
            page,
            waits: Vec::new(),
            first: BTreeMap::new(),
            stall_seen: None,
            stall_told: None,
            tries: 0,
            tried: BTreeSet::new(),
            again: None,
            gave_up: BTreeSet::new(),
            stops_unsent: false,
            refused: false,
            sending: None,
        }
    }

    /// 要存檔的那一份；沒有過收訊網址時不存。
    pub fn to_save(&self) -> Option<&Saved> {
        (!self.saved.space.is_empty()).then_some(&self.saved)
    }

    /// 還活著：滿 `beat` 才更新一次，更新了回真（要存檔）。
    pub fn beat(&mut self, now: Millis) -> bool {
        let old = self.saved.alive.unwrap_or(0);
        let due = !(0..self.times.beat).contains(&(now - old));
        if due {
            self.saved.alive = Some(now);
        }
        due
    }

    /// 好好停下（收到停止訊號、巡查做完那一輪）。
    pub fn stopping(&mut self, now: Millis) {
        self.saved.alive = Some(now);
        self.saved.stopped = Some(now);
    }

    /// 收訊網址拿掉了：全部忘掉，之後再貼就是新的一次。
    pub fn off(&mut self) {
        self.saved = Saved {
            format: FORMAT,
            alive: self.saved.alive,
            ..Saved::default()
        };
        self.fresh();
    }

    fn fresh(&mut self) {
        self.tries = 0;
        self.tried.clear();
        self.again = None;
        self.gave_up.clear();
        self.stops_unsent = false;
        self.refused = false;
        self.sending = None;
    }

    /// 現在要送的那一則；沒有要送的、還不到時候是 `None`。`space` 是現在的收訊網址的短碼，
    /// `waits` 是現在在等你的（讀不到資料檔時給 `None`，照上次的），`stalled` 是巡查從幾點起沒動。
    /// 回了 `Some` 就要接著叫 `done` 或 `cancel`。
    pub fn next(
        &mut self,
        now: Millis,
        space: &str,
        waits: Option<Vec<Wait>>,
        stalled: Option<Millis>,
    ) -> Option<String> {
        if self.saved.space != space {
            self.saved.space = space.to_string();
            self.saved.hello = true;
            self.saved.told.clear();
            self.saved.stops = Stops::default();
            // 換了地方，跟上一個隔多久無關：剛貼好就要看得到「接好了」。
            self.saved.last_sent = None;
            self.saved.last_stop_sent = None;
            self.fresh();
        }
        if let Some(waits) = waits {
            self.take(waits, now);
        }
        let stall = stalled.filter(|s| self.stall_seen == Some(*s) && self.stall_told != Some(*s));
        self.stall_seen = stalled;
        if self.refused {
            return None;
        }

        let new: Vec<&Wait> = (self.waits.iter())
            .filter(|w| !self.saved.told.get(&w.job).is_some_and(|t| w.covered(t)))
            .collect();
        let since = |w: &Wait| w.since.or_else(|| self.first.get(&w.job).copied());
        let gathered = |w: &&Wait| since(w).is_some_and(|at| now - at >= self.times.gather);
        let stops = self.saved.stops.count > 0
            && (self.stops_unsent || !within(now, self.saved.last_stop_sent, self.times.stop_gap))
            && (now - self.opened >= self.times.gather || self.saved.stops.count >= STOPS_ENOUGH);
        let hello = self.saved.hello;
        let mut names: BTreeSet<String> = (new.iter())
            .flat_map(|w| {
                // 題目一題一個名字：答掉其中一題不算新的事。
                let asked = (w.questions.iter()).map(|q| format!("{} 第 {q} 題", w.job));
                let whole = (w.questions.is_empty()).then(|| format!("{} {}", w.job, w.key));
                asked.chain(whole).collect::<Vec<_>>()
            })
            .collect();
        names.extend(hello.then(|| "hello".to_string()));
        names.extend(stops.then(|| format!("stops {}", self.saved.stops.count)));
        names.extend(stall.map(|at| format!("stall {at}")));
        // 放棄過的事處理掉了就忘掉：之後又停下（晚點提醒到期）是新的一次。
        self.gave_up.retain(|name| names.contains(name));
        if !(hello || stops || stall.is_some() || new.iter().any(gathered)) {
            // 要說的都處理掉了：之後的事不必等上一件的重試時間。
            self.again = None;
            self.tried.clear();
            return None;
        }
        // 正在重試時照重試的時間；其他時候任兩則至少隔 `gap`。
        let early = match self.again {
            Some(at) => now < at,
            None => within(now, self.saved.last_sent, self.times.gap),
        };
        if early {
            return None;
        }

        if names.is_subset(&self.gave_up) {
            return None;
        }

        let mut parts = Vec::new();
        if hello {
            parts.push("foreman 的通知接好了".to_string());
        }
        if stops {
            parts.push(stops_text(&self.saved.stops, now));
        }
        if let Some(at) = stall {
            let at = taipei::clock(now, at);
            parts.push(format!("foreman 卡住了，從 {at} 起沒動"));
        }
        if !new.is_empty() {
            parts.push(waits_text(&new));
        }
        if let Some(url) = &self.page {
            parts.push(format!("<{url}|打開首頁>（要在跑 foreman 的那台電腦上開）"));
        }
        self.sending = Some(Batch {
            told: (new.iter())
                .map(|w| {
                    let told = Told {
                        key: w.key.clone(),
                        questions: w.questions.clone(),
                    };
                    (w.job, told)
                })
                .collect(),
            names,
            stops,
            stall,
            before: (self.saved.last_sent, self.saved.last_stop_sent),
        });
        // 送之前就記下時間（叫的一方先存檔才送）：送到一半被砍、重開之後照樣隔得開。
        self.saved.last_sent = Some(now);
        if stops {
            self.saved.last_stop_sent = Some(now);
        }
        Some(parts.join("\n"))
    }

    /// 換成現在在等你的那幾件；不在等的忘掉。
    fn take(&mut self, waits: Vec<Wait>, now: Millis) {
        let jobs: BTreeSet<JobId> = waits.iter().map(|w| w.job).collect();
        self.saved.told.retain(|job, _| jobs.contains(job));
        self.first.retain(|job, _| jobs.contains(job));
        for w in waits.iter().filter(|w| w.since.is_none()) {
            self.first.entry(w.job).or_insert(now);
        }
        self.waits = waits;
    }

    /// 那一則沒送就放掉（時間沒存進檔）：時間放回去，寫得進去時馬上接著送。
    pub fn cancel(&mut self) {
        if let Some(batch) = self.sending.take() {
            (self.saved.last_sent, self.saved.last_stop_sent) = batch.before;
        }
    }

    /// 那一則送完的結果。
    pub fn done(&mut self, now: Millis, sent: &Sent) {
        let Some(batch) = self.sending.take() else {
            return;
        };
        match sent {
            Sent::Ok => {
                self.saved.hello = false;
                self.saved.told.extend(batch.told);
                if batch.stops {
                    self.saved.stops = Stops::default();
                }
                self.stall_told = batch.stall.or(self.stall_told);
                self.fresh();
            }
            Sent::Refused(_) => {
                self.fresh();
                self.refused = true;
            }
            Sent::Failed(_) => {
                if !batch.names.is_subset(&self.tried) {
                    self.tries = 0;
                }
                self.tried.clone_from(&batch.names);
                self.again = self.times.retry.get(self.tries).map(|wait| now + wait);
                self.tries += 1;
                if self.again.is_none() {
                    self.fresh();
                    self.gave_up = batch.names;
                }
                self.stops_unsent = batch.stops;
            }
        }
    }
}

/// `at` 到現在還不滿 `len`。時鐘被往回調（`at` 在未來）不算，不然會一直不送。
fn within(now: Millis, at: Option<Millis>, len: Millis) -> bool {
    at.is_some_and(|at| (0..len).contains(&(now - at)))
}

fn stops_text(stops: &Stops, now: Millis) -> String {
    let when = stops.last.map_or(String::new(), |(from, to)| {
        let (from, to) = (taipei::clock(now, from), taipei::clock(now, to));
        format!("大約 {from} 停、{to} 起來，")
    });
    if stops.count > 1 {
        let n = stops.count;
        format!("foreman 停過 {n} 次，最近一次{when}現在接著做。")
    } else {
        format!("foreman 停過，{when}現在接著做。")
    }
}

fn waits_text(new: &[&Wait]) -> String {
    let mut out = format!("foreman：{} 件在等你", new.len());
    for w in new.iter().take(SHOWN) {
        out.push_str(&format!("\n• #{} {}", w.job, w.what));
    }
    if new.len() > SHOWN {
        out.push_str(&format!("\n還有 {} 件", new.len() - SHOWN));
    }
    out
}

/// 起那條執行緒要的東西。
pub struct Setup {
    pub db: PathBuf,
    pub gate: Gate,
    /// 首頁的網址；沒開成是 `None`。
    pub page: Option<String>,
    /// 資料檔有變動就收到一則。
    pub changes: Receiver<Changed>,
    /// 頁頂那則提醒：`Some(原文)` 開、`None` 收。
    pub put: Box<dyn Fn(Option<String>) -> Result<(), String> + Send>,
    pub clock: fn() -> Millis,
    pub times: Times,
}

/// 開著的那條執行緒。
pub struct Running {
    core: Arc<Mutex<Notifier>>,
    state: PathBuf,
    clock: fn() -> Millis,
    stop: Arc<AtomicBool>,
    over: Receiver<()>,
}

impl Running {
    /// 停下：`clean` 是你叫停的（下次很快回來就不算停過）。正在送的最多等 `FINISH`。
    pub fn finish(self, clean: bool) {
        self.stop.store(true, Ordering::SeqCst);
        // 在這裡記，不等那條執行緒：它可能正卡在送。它之後存檔會帶著這一筆。
        if clean {
            let mut n = lock(&self.core);
            n.stopping((self.clock)());
            let _ = save(&self.state, n.to_save());
        }
        let _ = self.over.recv_timeout(FINISH);
    }
}

/// 建好放收訊網址的空檔、起執行緒。第二個是開場要印的那行。
pub fn start(setup: Setup) -> (Option<Running>, String) {
    let webhook = chat::webhook_path(&setup.db);
    if let Err(why) = chat::prepare(&webhook) {
        say(&why);
    }
    let at = webhook.display();
    let line = match chat::load(&webhook) {
        Load::Off => {
            format!("通知：沒設定；要停下等你時送到 Google Chat，把收訊網址貼進 {at}")
        }
        Load::Bad(why) => format!("通知：{}", bad_webhook(&webhook, why)),
        Load::On(_) => format!("通知：停下等你時送到 Google Chat（收訊網址在 {at}）"),
    };
    let state = state_path(&setup.db);
    let core = Notifier::open(
        read_saved(&state),
        (setup.clock)(),
        setup.page.clone(),
        setup.times.clone(),
    );
    // 一起來就存：馬上又當掉也數得到這一次。
    let _ = save(&state, core.to_save());
    let core = Arc::new(Mutex::new(core));
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, over) = mpsc::channel::<()>();
    let clock = setup.clock;
    let looper = Loop {
        core: Arc::clone(&core),
        state: state.clone(),
        webhook,
        reader: None,
        read_at: None,
        changed: false,
        loose: false,
        trouble: None,
        alert: None,
        unwritten: None,
        setup,
    };
    let stopping = Arc::clone(&stop);
    let started = std::thread::Builder::new()
        .name("foreman-notify".to_string())
        .spawn(move || {
            looper.run(&stopping);
            drop(tx);
        });
    match started {
        Ok(_) => {
            let running = Running {
                core,
                state,
                clock,
                stop,
                over,
            };
            (Some(running), line)
        }
        Err(e) => (None, format!("通知：起不了送通知的執行緒：{e}，不送")),
    }
}

fn bad_webhook(path: &Path, why: &str) -> String {
    format!(
        "Google Chat 的收訊網址用不了：{why}。請編輯器裡的 AI 照 README〈停下時送通知到 Google Chat〉看 {}",
        path.display()
    )
}

/// 鎖被弄壞（拿著的執行緒 panic）照樣拿：裡面每一欄單獨都說得通。
fn lock(core: &Mutex<Notifier>) -> MutexGuard<'_, Notifier> {
    core.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 存檔：先寫暫存檔再改名，被砍也不會留半份。`None` 是沒有要存的。
fn save(path: &Path, saved: Option<&Saved>) -> Result<(), String> {
    let Some(saved) = saved else {
        return Ok(());
    };
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let text = serde_json::to_vec(saved).map_err(|e| e.to_string())?;
    read_file::new_tmp(&tmp)
        .and_then(|mut f| f.write_all(&text))
        .and_then(|()| private::only_mine(&tmp))
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| format!("{}：{e}", path.display()))
}

struct Trouble {
    /// 哪個收訊網址的事：換了網址就不算。
    space: String,
    said: String,
    /// 是狀態檔寫不進去：寫得進去就好了。別的要等送到。
    unkept: bool,
}

struct Loop {
    setup: Setup,
    core: Arc<Mutex<Notifier>>,
    state: PathBuf,
    webhook: PathBuf,
    /// 自己開一條讀的連線；讀錯就丟掉、下次重開。
    reader: Option<Reader>,
    read_at: Option<Millis>,
    /// 上次讀完之後資料檔有沒有變動。
    changed: bool,
    /// 收訊網址的檔別人讀得到、收不緊：試過一次就不再試，不每輪印一行。
    loose: bool,
    /// 能用的網址現在有什麼毛病；頁頂提醒每輪照它寫，網址中間改壞過、又改回來也還在。
    trouble: Option<Trouble>,
    /// 上次寫進資料檔的頁頂提醒；`None` 是這次開著還沒寫過（上次開著留下的要收）。
    alert: Option<Option<String>>,
    /// 頁頂提醒寫不進去印過的那句。
    unwritten: Option<String>,
}

impl Loop {
    fn run(mut self, stop: &AtomicBool) {
        let wake = Duration::from_millis(self.setup.times.wake.unsigned_abs());
        while !stop.load(Ordering::SeqCst) {
            self.round();
            // 睡的時候每 0.1 秒看一次要不要停（跟巡查同一個長度）。
            let until = std::time::Instant::now() + wake;
            while !stop.load(Ordering::SeqCst) {
                let left = until.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() {
                    break;
                }
                std::thread::sleep(left.min(Duration::from_millis(100)));
            }
        }
    }

    fn round(&mut self) {
        let now = (self.setup.clock)();
        // 每輪都收：沒貼網址時也不收的話，資料檔每次變動都會堆在記憶體裡。
        self.changed |= self.setup.changes.try_iter().count() > 0;
        // 開著時換掉的檔也只留給本人。
        let loose = || private::open_to_others(&self.webhook);
        if loose() && !self.loose {
            private::file(&self.webhook);
        }
        self.loose = loose();
        let to = match chat::load(&self.webhook) {
            Load::Off => {
                let had = {
                    let mut n = lock(&self.core);
                    let had = n.to_save().is_some();
                    n.off();
                    had
                };
                if had || self.alert.is_none() {
                    let _ = std::fs::remove_file(&self.state);
                }
                self.read_at = None;
                self.trouble = None;
                return self.tell(None);
            }
            Load::Bad(why) => {
                self.beat(now);
                return self.tell(Some(bad_webhook(&self.webhook, why)));
            }
            Load::On(to) => to,
        };
        self.beat(now);
        let space = to.space();
        self.trouble = self.trouble.take().filter(|t| t.space == space);
        self.tell(self.trouble.as_ref().map(|t| t.said.clone()));
        // 卡住先判：讀資料檔可能就卡在同一顆硬碟上，所以卡住時不讀。
        let stalled = self.setup.gate.stalled_since(now);
        let waits = if stalled.is_none() {
            self.waits(now)
        } else {
            None
        };
        let (text, kept) = {
            let mut n = lock(&self.core);
            let Some(text) = n.next(now, &space, waits, stalled) else {
                return;
            };
            let kept = save(&self.state, n.to_save());
            if kept.is_err() {
                n.cancel();
            }
            (text, kept)
        };
        if let Err(why) = kept {
            let said = format!(
                "通知先不送：記「說過哪幾件」的檔寫不進去（{why}）。工作照做，寫得進去就自己接著送。"
            );
            return self.in_trouble(space, said, true);
        }
        // 送的時候不拿鎖：停下控制程式時要能馬上記「好好停下」。
        let sent = chat::send(&to, &text);
        {
            let mut n = lock(&self.core);
            n.done((self.setup.clock)(), &sent);
            // 這次沒寫進去不提醒：下一次 `beat` 會再存；一直寫不進去的話，下一則送之前就會擋下。
            let _ = save(&self.state, n.to_save());
        }
        let said = match sent {
            Sent::Ok => {
                self.trouble = None;
                return self.tell(None);
            }
            Sent::Failed(why) => format!(
                "通知送不到 Google Chat：{why}。工作照做；會再試幾次，都不行就等下次有新的事再送。"
            ),
            Sent::Refused(why) => format!(
                "通知送不到 Google Chat：{why}。先不送；網址要重貼的話，照 README〈停下時送通知到 Google Chat〉。"
            ),
        };
        self.in_trouble(space, said, false);
    }

    fn beat(&mut self, now: Millis) {
        let mut n = lock(&self.core);
        if n.beat(now) {
            // 寫不進去這裡不說：要送的時候寫不進去才擋、才提醒。
            let kept = save(&self.state, n.to_save()).is_ok();
            if kept && self.trouble.as_ref().is_some_and(|t| t.unkept) {
                self.trouble = None;
            }
        }
    }

    /// 有變動、或滿一陣子才重讀；讀不到回 `None`（照上次的）。
    fn waits(&mut self, now: Millis) -> Option<Vec<Wait>> {
        if !self.changed && within(now, self.read_at, self.setup.times.beat) {
            return None;
        }
        if self.reader.is_none() {
            self.reader = Reader::open(&self.setup.db).ok();
        }
        let got = waits(self.reader.as_ref()?, now);
        match got {
            Ok(waits) => {
                self.read_at = Some(now);
                self.changed = false;
                Some(waits)
            }
            Err(_) => {
                self.reader = None;
                self.read_at = None;
                None
            }
        }
    }

    fn in_trouble(&mut self, space: String, said: String, unkept: bool) {
        self.tell(Some(said.clone()));
        self.trouble = Some(Trouble {
            space,
            said,
            unkept,
        });
    }

    /// 頁頂提醒：跟上次寫進去的一樣就不動；沒寫進去下次醒來再寫，同一個原因只印一次。
    fn tell(&mut self, open: Option<String>) {
        if self.alert.as_ref() == Some(&open) {
            return;
        }
        match (self.setup.put)(open.clone()) {
            Ok(()) => {
                if let Some(raw) = &open {
                    say(raw);
                }
                self.alert = Some(open);
                self.unwritten = None;
            }
            Err(why) => {
                if self.unwritten.as_ref() != Some(&why) {
                    say(&why);
                }
                self.unwritten = Some(why);
            }
        }
    }
}
