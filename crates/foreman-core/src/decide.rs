//! 照步驟表走：給「一件工作現在的狀態」與「剛發生的一件事」，回新的狀態、要記進歷史的事、
//! 接下來要做的事，或拒絕並說原因。
//!
//! 只看輸入算答案：不讀檔、不看時鐘、不起程序，同樣的輸入一定得到同樣的結果。之後存資料、派工、
//! 網頁按鈕都只問這裡，不各寫一套走法。
//! 每種狀態收哪些事、狀態能怎麼變，正本在測試裡（`tests/decide_scenarios.rs` 的「收／不收」表、
//! `tests/decide_random.rs` 的轉移表），這裡不另抄一張。
//!
//! 刻意這樣，改之前先讀：
//! - 沒做完之後再試，`entry`（第幾次進這一格）不變、只換編號：對外動作的鑰匙是「工作＋格子＋`entry`」，
//!   同一把才查得到上一次其實做完了沒（例：合併做了、回報沒送到）。不過之後退回再進來才是新的 `entry`。
//! - `Effect::Stop` 只是「要做的事」。舊的真的停了沒，由 `foreman` 的 `worker/watch.rs` 保證：
//!   它的 `start_worker` 起新工人前先確認這件工作的舊工人都停了，沒停就不起。
//!   程式格子重做前先查外面做過沒，在 `foreman` 的 `engine/program.rs`（鑰匙就是上一點那把）。
//! - 退回之後舊的資料值留著，不清掉（算它的格子再做一次會蓋掉；那一格這次被跳過就沿用舊值）。
//!   子工作清單不一樣：交清單的那一格這次被跳過，舊清單就拿掉，不會照上一輪的清單再開一次。
//! - 退回、或你退回到一個開子工作的格子，會照同一份清單再開一批：執行編號不同就是新的一批。
//!   上一批一定都結束了（子工作全結束才離開這一格），不會兩批同時在跑。
//! - 終點（做完、取消）不收任何事，取消一件已經取消的工作也是拒絕。
//! - 已經被判成沒做完之後才到的「過」，一律拒絕（編號已經換了），不回頭補認。
//! - 被停掉（移出本週）的那一格，按開始重做時跟「沒做完再試」一樣：`entry` 不變、只換編號。
//!   被停掉時沒有編號，停下之前發的那個編號帶來的回報一律拒絕。
//! - 這裡不知道去處：能不能往下走由呼叫的一方決定要不要送 `Start`／`Next`／`Halt`。
//! - 工人不見了（`Lost`）重派時不發 `Effect::Stop`、到上限停下時也不發：送這件事的一方已經確認工人停了。
//!   重派跟沒做完再試一樣，`entry` 不變、只換編號。連續不見的次數只有交回結果（過、不過、沒做完）或你按再試
//!   才歸零；被停掉後按開始不歸零，不然一直移出本週再拉回就能無限重派。
//! - `Job.lost` 舊資料沒有，讀的時候給空的、空的時候不寫出來：「少一個欄位就拒讀」對這一欄不成立。
//! - 要等的工作被取消（`AfterCancelled`）停在第 0 格等你，這時還沒進過任何一格；核准＝現在就從第 0 格開始，
//!   其餘還在等的、最早時間沒到的一併不等（不走 `after`，不會跳過第 0 格）。這裡不知道要等誰：
//!   能不能送由資料檔那層照 `start::gate` 判。

use crate::place::Place;
use crate::table::{Body, FactSource, Op, Step, Table, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 同一格工人連續不見，最多重派幾次；再不見一次就停下等你。照 Machinist（現成的 AI 工作排程工具）的 3 次。
/// 在健康的機器上也常用完三次的話再調，調之前先查工人為什麼一直死。
/// 步驟表第 1 版沒有欄位放它，要逐格設等步驟表改格式。
pub const MAX_LOST: u32 = 3;

/// 一件工作。全是普通資料，不指回步驟表，整份能存起來；格子一律用序號（從 0 算）。
/// 時間不在這裡：歷史每一筆的時間由存的那一方加。
/// 欄位名與種類名就是資料檔裡的寫法，改名等於改資料檔結構（`tests/state_format.rs` 釘著）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub status: Status,
    /// 條件用的資料：開工作時給的，加上程式格子算出來的、你補的。
    pub facts: BTreeMap<String, Value>,
    /// 哪一格交回的子工作清單（鍵是交清單的那一格）。
    pub lists: BTreeMap<usize, Vec<ChildSpec>>,
    /// 每一格進過幾次。
    pub entries: BTreeMap<usize, u32>,
    /// 每一格因為不過自動退回了幾次；你出手後重新算。
    pub backs: BTreeMap<usize, u32>,
    /// 還有效的退回原因，同一格只留最新一筆。
    pub feedback: Vec<Feedback>,
    /// 發過的最後一個編號；0 是還沒發過。
    pub last_run: u64,
    /// 每一格連續幾次工人不見（沒交結果就不在了）。交回結果或你按再試歸零。
    /// 舊資料沒有這一欄；空的時候不寫出來，所以「少一個欄位就拒讀」對這一欄不成立。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lost: BTreeMap<usize, u32>,
}

/// 八種狀態。帶 `run` 的三種，回報與你的回答都要帶同一個編號才收。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Status {
    /// 開好了，還沒輪到。
    Pending,
    /// 要判斷第 `step` 格做不做。
    Ready { step: usize },
    /// AI 或程式正在做第 `step` 格。
    Running { step: usize, run: u64 },
    /// 停在第 `step` 格等你出手。
    WaitingYou { step: usize, run: u64, why: Why },
    /// 第 `step` 格開出去的子工作還沒全部結束。
    WaitingChildren { step: usize, run: u64 },
    /// 第 `step` 格做到一半被停掉（移出本週）。沒有編號：舊的回報一律不收；按開始從這一格重做，進格次數不變。
    Halted { step: usize },
    /// 終點：走完最後一格。
    Done,
    /// 終點：取消了。
    Cancelled,
}

/// 停下等你的六種原因，各自能做的事不同。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Why {
    /// 表裡安排的關卡。能做：核准、退回。
    Gate,
    /// 這一格不過，而且沒得退了（表裡沒寫退回，或退回次數用完）。能做：再試。
    Failed { reason: String },
    /// 這一格沒做完（逾時、動作自己出錯、交回的東西跟表對不上、子工作開不成）。能做：再試。
    Broken { reason: String },
    /// 條件要用的資料還沒有值。能做：補上那個值。
    MissingFact { fact: String },
    /// 有子工作被取消。能做：核准。
    ChildCancelled { count: u32 },
    /// 開始前要等的工作有 `count` 件被取消，還沒開始（停在第 0 格）。能做：核准（＝現在開始）。
    AfterCancelled { count: u32 },
}

/// 一件子工作：走哪份表、一句標題、開工作時給的資料。表名與資料對不對這裡不驗（這裡只有自己這份表）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChildSpec {
    pub table: String,
    pub title: String,
    pub facts: BTreeMap<String, Value>,
}

/// 一筆退回原因。給退回路上的每一格看，走過提出它的那一格（`from`）才丟掉。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feedback {
    pub from: usize,
    pub reason: String,
    /// 是你給的（關卡退回）還是格子自己回報的。
    pub by_you: bool,
}

/// 發生的事。帶 `run` 的要跟現在的編號一樣才收。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 開始走；也用在被停掉的工作接著做（資料檔那層在〔開始〕時送）。
    Start,
    /// 判斷下一格（由之後的控制程式送）。
    Next,
    /// 這一格做完、結果是過。程式格子交回算出的資料；被開子工作那一格指到的格子交回子工作清單。
    Passed {
        run: u64,
        facts: BTreeMap<String, Value>,
        children: Option<Vec<ChildSpec>>,
    },
    /// 這一格做完、結果是不過。
    Failed {
        run: u64,
        reason: String,
    },
    /// 這一格沒做完：逾時、動作自己出錯、子工作開不成。
    Broken {
        run: u64,
        reason: String,
    },
    /// 開出去的子工作都結束了（每一件都是做完或取消），其中 `cancelled` 件是取消。
    ChildrenDone {
        run: u64,
        cancelled: u32,
    },
    Approve {
        run: u64,
    },
    Reject {
        run: u64,
        note: String,
    },
    Retry {
        run: u64,
    },
    GiveFact {
        run: u64,
        fact: String,
        value: Value,
    },
    Cancel,
    /// 停下在跑的那一格（資料檔那層在移出本週時送）。
    Halt,
    /// 跑這一格的工人不見了（沒交結果就不在了）。由確認工人已經停了的那一方送。
    Lost {
        run: u64,
    },
    /// 開始前要等的工作有 `count` 件被取消（由巡查送；資料檔那層照 `start::gate` 再驗一次）。
    AfterCancelled {
        count: u32,
    },
}

/// 接下來要做的事。動手的一方自己從表讀提示詞、時限，這裡不抄。
/// 種類名與欄位名就是資料檔 `effects.effect` 裡的寫法（`tests/state_format.rs` 釘著）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Effect {
    /// 叫 AI 或程式做第 `step` 格。`entry` 是第幾次進這一格，對外動作拿「工作＋格子＋`entry`」當鑰匙。
    Run { step: usize, run: u64, entry: u32 },
    /// 照清單開子工作並等它們。
    OpenChildren {
        step: usize,
        run: u64,
        entry: u32,
        children: Vec<ChildSpec>,
    },
    /// 叫停帶這個編號、可能還在跑的那個。
    Stop { step: usize, run: u64 },
}

/// 要記進歷史的事。
/// 種類名與欄位名就是資料檔 `history.note` 裡的寫法（`tests/state_format.rs` 釘著）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Note {
    /// 開了這件工作。資料檔那層記的，`decide` 不發；開工作那次寫入的第一筆。
    Opened,
    Started,
    Skipped {
        step: usize,
        why: Skip,
    },
    Entered {
        step: usize,
        run: u64,
        entry: u32,
    },
    Passed {
        step: usize,
        run: u64,
    },
    WentBack {
        step: usize,
        to: usize,
        nth: u32,
        max: u32,
        reason: String,
    },
    Stopped {
        step: usize,
        run: u64,
        why: Why,
    },
    Approved {
        step: usize,
    },
    Rejected {
        step: usize,
        to: Option<usize>,
        note: String,
    },
    Retried {
        step: usize,
        to: usize,
    },
    FactGiven {
        step: usize,
        fact: String,
    },
    Finished,
    Cancelled,
    /// 第 `step` 格做到一半被停掉，`run` 是被叫停的那個編號。
    Halted {
        step: usize,
        run: u64,
    },
    /// 去處換了。資料檔那層記的，`decide` 不發。
    Moved {
        to: Place,
    },
    /// 按了〔開始〕。資料檔那層記的，`decide` 不發。
    StartPressed,
    /// 第 `step` 格帶編號 `run` 的工人不見了，這一格連續第 `nth` 次；`max` 是最多重派幾次。
    WorkerLost {
        step: usize,
        run: u64,
        nth: u32,
        max: u32,
    },
    /// 使用者放棄了這件（`merged_into` 有值是併進那件）。`from`、`was` 是放棄前的去處與狀態，
    /// 留給之後的〔復原〕還原。資料檔那層記的，`decide` 不發；同一次寫入後面接 `Cancelled`。
    Dropped {
        reason: String,
        merged_into: Option<i64>,
        from: Place,
        was: Status,
    },
    /// 標題改了。資料檔那層記的，`decide` 不發。
    Retitled {
        from: String,
        to: String,
    },
    /// 主線改了；`None` 是沒有主線。資料檔那層記的，`decide` 不發。
    StreamChanged {
        from: Option<String>,
        to: Option<String>,
    },
    /// 換了步驟表的版本。`from`、`to` 是兩份凍結內容的指紋；`how` 是 `move_on`、`move_back`、`undo`
    /// （資料檔 `job_switches.how` 那三個字）；`step` 是退回到的格子（新版的序號），其他是 `None`。
    /// 這一筆之後的歷史，格子序號照 `to` 那份表。資料檔那層記的，`decide` 不發。
    TableSwitched {
        from: String,
        to: String,
        how: String,
        step: Option<usize>,
        why: String,
    },
}

/// 一格被跳過的原因。
/// 種類名與欄位名就是資料檔裡 `history.note` 的 `why` 那一段的寫法（`tests/state_format.rs` 釘著）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Skip {
    /// 這條條件確定不成立。
    CondFalse { fact: String },
    /// 開子工作的格子沒有清單可開（交清單的那一格被跳過，或清單是空的）。
    NoChildren,
}

/// 拒絕的原因。拒絕時工作完全不動。
/// JSON 長相是指令通道格式的一部分（`foreman` 的 `inbox/wire.rs`），改了那邊的格式號要加一。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Refusal {
    /// 工作已經做完或取消。
    Finished,
    /// 現在的狀態不收這種事。
    NotNow,
    /// 帶的編號跟現在的不一樣：重複、過期、還沒發過的回報與回答。
    StaleRun { current: u64, got: u64 },
    /// 補的資料不是缺的那個，或型別不對。
    WrongFact { detail: String },
    /// 開工作時給的資料跟表宣告的不一樣。
    BadGiven { detail: String },
    /// 表跟工作對不上（查表合格的表走不到這裡）。
    TableBroken { detail: String },
}

/// 給人看的一句話（資料檔的 `StoreError::Refused` 印這句）。
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Finished => write!(f, "工作已經做完或取消"),
            Refusal::NotNow => write!(f, "工作現在的狀態不收這種事"),
            Refusal::StaleRun { current, got } => write!(
                f,
                "帶的執行編號 {got} 跟現在的 {current} 不一樣（重複或過期的回報）"
            ),
            Refusal::WrongFact { detail } => write!(f, "補的資料不對：{detail}"),
            Refusal::BadGiven { detail } => write!(f, "開工作時給的資料不對：{detail}"),
            Refusal::TableBroken { detail } => write!(f, "步驟表跟工作對不上：{detail}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub job: Job,
    pub notes: Vec<Note>,
    pub effects: Vec<Effect>,
}

impl Status {
    /// 現在的編號；沒有編號的狀態是 `None`。
    pub fn run(&self) -> Option<u64> {
        match self {
            Status::Running { run, .. }
            | Status::WaitingYou { run, .. }
            | Status::WaitingChildren { run, .. } => Some(*run),
            Status::Pending
            | Status::Ready { .. }
            | Status::Halted { .. }
            | Status::Done
            | Status::Cancelled => None,
        }
    }
}

impl Event {
    /// 帶的編號；不帶編號的事是 `None`。
    pub fn run(&self) -> Option<u64> {
        match self {
            Event::Passed { run, .. }
            | Event::Failed { run, .. }
            | Event::Broken { run, .. }
            | Event::ChildrenDone { run, .. }
            | Event::Approve { run }
            | Event::Reject { run, .. }
            | Event::Retry { run }
            | Event::GiveFact { run, .. }
            | Event::Lost { run } => Some(*run),
            Event::Start
            | Event::Next
            | Event::Cancel
            | Event::Halt
            | Event::AfterCancelled { .. } => None,
        }
    }
}

/// 建一件「等開始」的工作。`given` 的名字要剛好是表裡宣告成開工作時給的那幾個，型別也要一樣。
pub fn new_job(table: &Table, given: BTreeMap<String, Value>) -> Result<Job, Refusal> {
    let bad = |detail: String| Err(Refusal::BadGiven { detail });
    for (name, fact) in &table.facts {
        if fact.source != FactSource::Given {
            continue;
        }
        match given.get(name) {
            None => return bad(format!("少了開工作時要給的 {name}")),
            Some(v) if v.ty() != fact.ty => {
                let (want, got) = (fact.ty.as_str(), v.ty().as_str());
                return bad(format!("{name} 宣告成 {want}，給的是 {got}"));
            }
            Some(_) => {}
        }
    }
    for name in given.keys() {
        let declared = table.facts.get(name);
        if declared.is_none_or(|f| f.source != FactSource::Given) {
            return bad(format!("{name} 不是表裡宣告成開工作時給的資料"));
        }
    }
    Ok(Job {
        status: Status::Pending,
        facts: given,
        lists: BTreeMap::new(),
        entries: BTreeMap::new(),
        backs: BTreeMap::new(),
        feedback: Vec::new(),
        last_run: 0,
        lost: BTreeMap::new(),
    })
}

/// 照表算這件事發生後的樣子。不改傳進來的 `job`，回的是新的一份；拒絕時沒有新的。
pub fn decide(table: &Table, job: &Job, event: &Event) -> Result<Decision, Refusal> {
    let mut w = Walk {
        table,
        job: job.clone(),
        notes: Vec::new(),
        effects: Vec::new(),
    };
    w.apply(event)?;
    Ok(Decision {
        job: w.job,
        notes: w.notes,
        effects: w.effects,
    })
}

/// 取消不用看表：讀不回步驟表的工作也收得掉。`decide` 的取消也走這裡，只有一套。
/// 做完、取消的回 `Finished`；在跑、等子工作的叫停那個編號。
pub fn cancel(job: &Job) -> Result<Decision, Refusal> {
    let mut d = Decision {
        job: job.clone(),
        notes: Vec::new(),
        effects: Vec::new(),
    };
    match job.status {
        Status::Done | Status::Cancelled => return Err(Refusal::Finished),
        Status::Running { step, run } | Status::WaitingChildren { step, run } => {
            d.effects.push(Effect::Stop { step, run })
        }
        Status::Pending
        | Status::Ready { .. }
        | Status::WaitingYou { .. }
        | Status::Halted { .. } => {}
    }
    d.notes.push(Note::Cancelled);
    d.job.status = Status::Cancelled;
    Ok(d)
}

/// 走一步時的草稿。中途拒絕就整份丟掉，所以拒絕時工作一定沒動。
struct Walk<'a> {
    table: &'a Table,
    job: Job,
    notes: Vec<Note>,
    effects: Vec<Effect>,
}

fn broken(detail: String) -> Refusal {
    Refusal::TableBroken { detail }
}

impl<'a> Walk<'a> {
    fn apply(&mut self, event: &Event) -> Result<(), Refusal> {
        use Status as S;
        if matches!(self.job.status, S::Done | S::Cancelled) {
            return Err(Refusal::Finished);
        }
        // 「亂序、重複、過期的回報進不來」靠這一段：帶編號的事，編號要跟現在的一樣。
        // 放在套用事件的同一個函式裡，拿掉它 `decide_scenarios.rs` 編號那一組會紅。
        if let Some(got) = event.run() {
            let Some(current) = self.job.status.run() else {
                return Err(Refusal::NotNow);
            };
            if got != current {
                return Err(Refusal::StaleRun { current, got });
            }
        }
        match (self.job.status.clone(), event) {
            (S::Pending, Event::Start) => {
                self.notes.push(Note::Started);
                self.job.status = S::Ready { step: 0 };
            }
            (S::Pending, Event::AfterCancelled { count }) if *count > 0 => {
                self.stop(0, Why::AfterCancelled { count: *count })?
            }
            (S::Ready { step }, Event::Next) => self.next(step)?,
            (
                S::Running { step, run },
                Event::Passed {
                    facts, children, ..
                },
            ) => {
                self.job.lost.remove(&step);
                self.passed(step, run, facts, children)?;
            }
            (S::Running { step, .. }, Event::Failed { reason, .. }) => {
                self.job.lost.remove(&step);
                self.failed(step, reason)?;
            }
            (
                S::Running { step, run } | S::WaitingChildren { step, run },
                Event::Broken { reason, .. },
            ) => {
                self.job.lost.remove(&step);
                self.broken(step, run, reason.clone())?;
            }
            (S::Running { step, run }, Event::Lost { .. }) => self.lost(step, run)?,
            (S::WaitingChildren { step, run }, Event::ChildrenDone { cancelled, .. }) => {
                if *cancelled == 0 {
                    self.notes.push(Note::Passed { step, run });
                    self.after(step);
                } else {
                    let count = *cancelled;
                    self.stop(step, Why::ChildCancelled { count })?;
                }
            }
            (
                S::WaitingYou {
                    step,
                    why: Why::Gate | Why::ChildCancelled { .. },
                    ..
                },
                Event::Approve { .. },
            ) => {
                self.notes.push(Note::Approved { step });
                self.after(step);
            }
            // 核准＝現在就從第 0 格開始，不走 `after`（第 0 格還沒做過）。
            (
                S::WaitingYou {
                    why: Why::AfterCancelled { .. },
                    ..
                },
                Event::Approve { .. },
            ) => {
                self.notes.push(Note::Approved { step: 0 });
                self.notes.push(Note::Started);
                self.job.status = S::Ready { step: 0 };
            }
            (
                S::WaitingYou {
                    step,
                    why: Why::Gate,
                    ..
                },
                Event::Reject { note, .. },
            ) => self.reject(step, note)?,
            (
                S::WaitingYou {
                    step,
                    why: Why::Failed { reason },
                    ..
                },
                Event::Retry { .. },
            ) => self.retry_failed(step, reason)?,
            (
                S::WaitingYou {
                    step,
                    why: Why::Broken { reason },
                    ..
                },
                Event::Retry { .. },
            ) => self.retry_broken(step, reason)?,
            (
                S::WaitingYou {
                    step,
                    why: Why::MissingFact { fact: want },
                    ..
                },
                Event::GiveFact { fact, value, .. },
            ) => self.give_fact(step, &want, fact, value)?,
            (S::Running { step, run }, Event::Halt) => {
                self.effects.push(Effect::Stop { step, run });
                self.notes.push(Note::Halted { step, run });
                self.job.status = S::Halted { step };
            }
            (S::Halted { step }, Event::Start) => {
                self.notes.push(Note::Started);
                self.rerun(step)?;
            }
            (_, Event::Cancel) => {
                let d = cancel(&self.job)?;
                self.notes.extend(d.notes);
                self.effects.extend(d.effects);
                self.job = d.job;
            }
            _ => return Err(Refusal::NotNow),
        }
        Ok(())
    }

    fn step(&self, s: usize) -> Result<&'a Step, Refusal> {
        let table: &'a Table = self.table;
        table.steps.get(s).ok_or_else(|| {
            broken(format!(
                "工作停在第 {s} 格（從 0 算），表只有 {} 格",
                table.steps.len()
            ))
        })
    }

    /// 表裡指到別格的名字換成序號。
    fn index(&self, id: &str) -> Result<usize, Refusal> {
        let found = self.table.steps.iter().position(|st| st.id == id);
        found.ok_or_else(|| broken(format!("表裡沒有 {id} 這一格")))
    }

    /// 發一個新編號。數字用完（只有手改過的工作會這樣）回 `TableBroken`，不 panic、也不繞回去重用舊號。
    fn issue(&mut self) -> Result<u64, Refusal> {
        let next = self.job.last_run.checked_add(1);
        self.job.last_run = next.ok_or_else(|| broken("編號用完了".to_string()))?;
        Ok(self.job.last_run)
    }

    fn after(&mut self, s: usize) {
        if s + 1 < self.table.steps.len() {
            self.job.status = Status::Ready { step: s + 1 };
        } else {
            self.notes.push(Note::Finished);
            self.job.status = Status::Done;
        }
    }

    fn stop(&mut self, step: usize, why: Why) -> Result<(), Refusal> {
        let run = self.issue()?;
        self.notes.push(Note::Stopped {
            step,
            run,
            why: why.clone(),
        });
        self.job.status = Status::WaitingYou { step, run, why };
        Ok(())
    }

    /// 沒做完：停下等你，並叫停可能還在跑的那個（逾時時它可能還在跑）。
    fn broken(&mut self, step: usize, old_run: u64, reason: String) -> Result<(), Refusal> {
        self.stop(step, Why::Broken { reason })?;
        self.effects.push(Effect::Stop { step, run: old_run });
        Ok(())
    }

    fn give_feedback(&mut self, from: usize, reason: String, by_you: bool) {
        self.job.feedback.retain(|f| f.from != from);
        self.job.feedback.push(Feedback {
            from,
            reason,
            by_you,
        });
    }

    fn skip(&mut self, step: usize, why: Skip) {
        self.notes.push(Note::Skipped { step, why });
        self.after(step);
    }

    fn next(&mut self, s: usize) -> Result<(), Refusal> {
        self.job.feedback.retain(|f| f.from >= s);
        let step = self.step(s)?;
        // 有一條確定不成立就跳過，就算另一條要用的資料還沒有值：算那個值的格子常跟這一格
        // 帶同一個條件一起被跳過，只要缺值就停的話，每件工作都會停。
        let mut missing = None;
        for c in &step.when {
            match self.job.facts.get(&c.fact) {
                Some(v) if !holds(c.op, v, &c.value)? => {
                    let fact = c.fact.clone();
                    self.job.lists.remove(&s);
                    self.skip(s, Skip::CondFalse { fact });
                    return Ok(());
                }
                Some(_) => {}
                None => {
                    missing.get_or_insert_with(|| c.fact.clone());
                }
            }
        }
        if let Some(fact) = missing {
            self.stop(s, Why::MissingFact { fact })?;
            return Ok(());
        }
        match &step.body {
            Body::Ai { .. } | Body::Program { .. } => {
                let entry = self.bump(s)?;
                let run = self.issue()?;
                self.notes.push(Note::Entered {
                    step: s,
                    run,
                    entry,
                });
                self.effects.push(Effect::Run {
                    step: s,
                    run,
                    entry,
                });
                self.job.status = Status::Running { step: s, run };
            }
            Body::Gate { .. } => {
                self.bump(s)?;
                self.stop(s, Why::Gate)?;
            }
            Body::Children { from } => {
                let from = self.index(from)?;
                match self.job.lists.get(&from).filter(|l| !l.is_empty()).cloned() {
                    None => self.skip(s, Skip::NoChildren),
                    Some(children) => {
                        let entry = self.bump(s)?;
                        self.open_children(s, entry, children)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn bump(&mut self, s: usize) -> Result<u32, Refusal> {
        let n = self.job.entries.entry(s).or_insert(0);
        *n = n
            .checked_add(1)
            .ok_or_else(|| broken(format!("第 {s} 格進格次數用完了")))?;
        Ok(*n)
    }

    fn open_children(
        &mut self,
        step: usize,
        entry: u32,
        children: Vec<ChildSpec>,
    ) -> Result<(), Refusal> {
        let run = self.issue()?;
        self.notes.push(Note::Entered { step, run, entry });
        self.effects.push(Effect::OpenChildren {
            step,
            run,
            entry,
            children,
        });
        self.job.status = Status::WaitingChildren { step, run };
        Ok(())
    }

    fn passed(
        &mut self,
        s: usize,
        run: u64,
        facts: &BTreeMap<String, Value>,
        children: &Option<Vec<ChildSpec>>,
    ) -> Result<(), Refusal> {
        // 交回的東西跟表對不上，一樣都不收、算沒做完（AI 說的話一律不當真）。
        if let Some(reason) = self.mismatch(s, facts, children)? {
            self.broken(s, run, reason)?;
            return Ok(());
        }
        for (name, v) in facts {
            self.job.facts.insert(name.clone(), v.clone());
        }
        if let Some(list) = children {
            self.job.lists.insert(s, list.clone());
        }
        self.notes.push(Note::Passed { step: s, run });
        self.after(s);
        Ok(())
    }

    /// 交回的東西哪裡跟表對不上；對得上回 `None`。
    fn mismatch(
        &self,
        s: usize,
        facts: &BTreeMap<String, Value>,
        children: &Option<Vec<ChildSpec>>,
    ) -> Result<Option<String>, Refusal> {
        let step = self.step(s)?;
        match &step.body {
            Body::Program { sets, .. } => {
                for name in sets {
                    if !facts.contains_key(name) {
                        return Ok(Some(format!("該交的資料 {name} 沒交")));
                    }
                }
                for (name, v) in facts {
                    if !sets.contains(name) {
                        return Ok(Some(format!("交了表裡這一格沒列的資料 {name}")));
                    }
                    let Some(decl) = self.table.facts.get(name) else {
                        return Err(broken(format!("{name} 列在 sets 卻沒宣告")));
                    };
                    if v.ty() != decl.ty {
                        let (want, got) = (decl.ty.as_str(), v.ty().as_str());
                        return Ok(Some(format!("{name} 宣告成 {want}，交回的是 {got}")));
                    }
                }
            }
            Body::Ai { .. } => {
                if let Some(name) = facts.keys().next() {
                    return Ok(Some(format!(
                        "AI 格子交了資料 {name}，只有程式格子能算資料"
                    )));
                }
            }
            Body::Gate { .. } | Body::Children { .. } => {
                return Err(broken(format!("第 {s} 格不是 AI 或程式格子，不會回報結果")));
            }
        }
        let feeds = self
            .table
            .steps
            .iter()
            .any(|st| matches!(&st.body, Body::Children { from } if *from == step.id));
        Ok(match (feeds, children) {
            (true, None) => Some("該交子工作清單卻沒交".to_string()),
            (false, Some(_)) => Some("交了子工作清單，表裡沒有格子要用它".to_string()),
            _ => None,
        })
    }

    fn failed(&mut self, s: usize, reason: &str) -> Result<(), Refusal> {
        let on_fail = match &self.step(s)?.body {
            Body::Ai { on_fail, .. } | Body::Program { on_fail, .. } => on_fail.as_ref(),
            Body::Gate { .. } | Body::Children { .. } => {
                return Err(broken(format!("第 {s} 格不是 AI 或程式格子，不會回報結果")));
            }
        };
        let done = self.job.backs.get(&s).copied().unwrap_or(0);
        match on_fail {
            // 次數記在不過的這一格名下；超過 max 才停下等你。
            Some(b) if done < b.max => {
                let to = self.index(&b.back_to)?;
                let nth = done + 1;
                self.job.backs.insert(s, nth);
                self.give_feedback(s, reason.to_string(), false);
                self.notes.push(Note::WentBack {
                    step: s,
                    to,
                    nth,
                    max: b.max,
                    reason: reason.to_string(),
                });
                self.job.status = Status::Ready { step: to };
            }
            _ => self.stop(
                s,
                Why::Failed {
                    reason: reason.to_string(),
                },
            )?,
        }
        Ok(())
    }

    fn reject(&mut self, s: usize, note: &str) -> Result<(), Refusal> {
        let Body::Gate { reject_to, .. } = &self.step(s)?.body else {
            return Err(broken(format!("第 {s} 格不是關卡")));
        };
        match reject_to {
            Some(name) => {
                let t = self.index(name)?;
                self.give_feedback(s, note.to_string(), true);
                // 你出手後，從退回到的那一格到這個關卡之間，每一格的退回次數都重新算。
                self.job.backs.retain(|k, _| !(t..=s).contains(k));
                self.notes.push(Note::Rejected {
                    step: s,
                    to: Some(t),
                    note: note.to_string(),
                });
                self.job.status = Status::Ready { step: t };
            }
            // 表裡沒寫退回哪裡：退回就是取消這件工作（前一條線定的格式）。
            None => {
                self.notes.push(Note::Rejected {
                    step: s,
                    to: None,
                    note: note.to_string(),
                });
                self.notes.push(Note::Cancelled);
                self.job.status = Status::Cancelled;
            }
        }
        Ok(())
    }

    fn retry_failed(&mut self, s: usize, reason: String) -> Result<(), Refusal> {
        let to = match &self.step(s)?.body {
            Body::Ai { on_fail, .. } | Body::Program { on_fail, .. } => match on_fail {
                Some(b) => self.index(&b.back_to)?,
                None => s,
            },
            Body::Gate { .. } | Body::Children { .. } => {
                return Err(broken(format!("第 {s} 格不是 AI 或程式格子，不會不過")));
            }
        };
        // 你按再試，這一格的退回次數、工人不見次數重新算。
        self.job.backs.remove(&s);
        self.job.lost.remove(&s);
        self.give_feedback(s, reason, false);
        self.notes.push(Note::Retried { step: s, to });
        self.job.status = Status::Ready { step: to };
        Ok(())
    }

    fn retry_broken(&mut self, s: usize, reason: String) -> Result<(), Refusal> {
        if !self.job.entries.contains_key(&s) {
            return Err(broken(format!("第 {s} 格沒進過，卻停在沒做完")));
        }
        // 你按再試，工人不見次數重新算。
        self.job.lost.remove(&s);
        self.give_feedback(s, reason, false);
        self.notes.push(Note::Retried { step: s, to: s });
        self.rerun(s)
    }

    /// 工人不見了：不到上限就同一次進格重做（換編號），到了就停下等你。判斷和重派放一起。
    fn lost(&mut self, s: usize, old_run: u64) -> Result<(), Refusal> {
        let before = self.job.lost.get(&s).copied().unwrap_or(0);
        let nth = before
            .checked_add(1)
            .ok_or_else(|| broken(format!("第 {s} 格不見次數用完了")))?;
        self.job.lost.insert(s, nth);
        self.notes.push(Note::WorkerLost {
            step: s,
            run: old_run,
            nth,
            max: MAX_LOST,
        });
        if nth <= MAX_LOST {
            return self.rerun(s);
        }
        let reason = format!("跑這一格的工人連續不見 {nth} 次（最多重派 {MAX_LOST} 次）");
        self.stop(s, Why::Broken { reason })
    }

    /// 同一次進格再做一次：entry 不加、只換編號（鑰匙同一把，見檔頭）。沒做完再試、被停掉後開始、工人不見重派共用。
    fn rerun(&mut self, s: usize) -> Result<(), Refusal> {
        let Some(entry) = self.job.entries.get(&s).copied() else {
            return Err(broken(format!("第 {s} 格沒進過，卻要重做")));
        };
        let step = self.step(s)?;
        match &step.body {
            Body::Ai { .. } | Body::Program { .. } => {
                let run = self.issue()?;
                self.notes.push(Note::Entered {
                    step: s,
                    run,
                    entry,
                });
                self.effects.push(Effect::Run {
                    step: s,
                    run,
                    entry,
                });
                self.job.status = Status::Running { step: s, run };
            }
            Body::Children { from } => {
                let from = self.index(from)?;
                let Some(children) = self.job.lists.get(&from).cloned() else {
                    return Err(broken(format!("第 {s} 格要重開子工作，清單卻不見了")));
                };
                self.open_children(s, entry, children)?;
            }
            Body::Gate { .. } => return Err(broken(format!("第 {s} 格是關卡，不會重做"))),
        }
        Ok(())
    }

    fn give_fact(
        &mut self,
        s: usize,
        want: &str,
        fact: &str,
        value: &Value,
    ) -> Result<(), Refusal> {
        let wrong = |detail: String| Err(Refusal::WrongFact { detail });
        if fact != want {
            return wrong(format!("缺的是 {want}，補的是 {fact}"));
        }
        let Some(decl) = self.table.facts.get(fact) else {
            return Err(broken(format!("{fact} 沒宣告")));
        };
        if value.ty() != decl.ty {
            let (w, g) = (decl.ty.as_str(), value.ty().as_str());
            return wrong(format!("{fact} 宣告成 {w}，補的是 {g}"));
        }
        self.job.facts.insert(fact.to_string(), value.clone());
        self.notes.push(Note::FactGiven {
            step: s,
            fact: fact.to_string(),
        });
        self.job.status = Status::Ready { step: s };
        Ok(())
    }
}

/// 條件成不成立。資料的型別在三個入口都驗過，比的時候型別一定對；真的對不上回 `TableBroken`，不 panic。
fn holds(op: Op, have: &Value, want: &Value) -> Result<bool, Refusal> {
    if have.ty() != want.ty() {
        let (h, w) = (have.ty().as_str(), want.ty().as_str());
        return Err(broken(format!("條件要比 {w}，資料是 {h}")));
    }
    let ordered = |cmp: fn(&i64, &i64) -> bool| match (have, want) {
        (Value::Int(a), Value::Int(b)) => Ok(cmp(a, b)),
        _ => Err(broken("比大小只能用在整數".to_string())),
    };
    match op {
        Op::Eq => Ok(have == want),
        Op::Ne => Ok(have != want),
        Op::Gt => ordered(i64::gt),
        Op::Ge => ordered(i64::ge),
        Op::Lt => ordered(i64::lt),
        Op::Le => ordered(i64::le),
    }
}
