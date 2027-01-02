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
//!   程式格子重做前先查外面做過沒，在 `foreman` 的 `engine/program/mod.rs`（鑰匙就是上一點那把）。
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
//! - 撞額度（`QuotaHit`）跟工人不見同一條路重做，但連續不見的次數不加也不歸零：額度用完不是這一格的錯，
//!   算進去的話一天撞幾次就會停下等你；歸零的話撞額度會蓋掉「工人一直死」的訊號。
//! - `Job.lost` 舊資料沒有，讀的時候給空的、空的時候不寫出來：「少一個欄位就拒讀」對這一欄不成立。
//! - 另一個 AI 看過判定卡住（`Stalled`）也是同一次進格換編號重做，但要發 `Effect::Stop`：跟 `Lost` 相反，工人還活著。
//!   同一次進格只自動重做一次（`Job.stalled` 記那次的 `entry`），第二次停下等你；你按再試重新算，被停掉後按開始不重新算（同 `lost`）。
//! - 要等的工作被取消（`AfterCancelled`）停在第 0 格等你，這時還沒進過任何一格；核准＝現在就從第 0 格開始，
//!   其餘還在等的、最早時間沒到的一併不等（不走 `after`，不會跳過第 0 格）。這裡不知道要等誰：
//!   能不能送由資料檔那層照 `start::gate` 判。
//!   做到一半放著等別件、那件被取消時也停在這裡（`was` 記停下前的樣子），停在原本那一格；核准從那一格接，前面做好的不重做。
//! - 完成條件（`Job.criteria`）：交條件的格子過了只記成草稿；鎖的關卡核准或被條件跳過時，還沒鎖就拿草稿鎖成第 1 版。
//!   已經鎖了、計畫重寫後又走回那一關：草稿跟鎖住的不同（`replaces_locked`）一定停下等人核准，核准才換成下一版；
//!   一樣就清掉草稿、照平常走。程式與 AI 不能替人換掉核准過的條件，風險低會跳過的關卡也不例外。
//!   改條件只收 `SetCriteria`，版本加一、狀態不動；誰能送由資料檔那層擋。
//!   停在會鎖條件的關卡、按核准會鎖成草稿時，改的是草稿（鎖住的不動），按核准時鎖成改過的那份；
//!   之後 AI 重寫計畫又交一份草稿會蓋掉它（核准頁攤的是新草稿，看得到）。
//!   檢查格交的逐條結果決定怎麼走：有沒達到的照表的「不過」走；沒有沒達到、有看不出來的直接停下等你（不自動退回）；
//!   全達到才算過。例外只有一種：看不出來的每一條都標了「只差檢查有沒有過」（`Check::by_checks`），後面又有一定會走到、
//!   排在合併之前的等檢查那格（`table::ci_answers`）→ 當過往下走，那格由程式回答、交回整份改好的逐條結果（版號對不上就不記、照過）。
//!   等檢查那格先放行、測試留到合併前才在這台跑的，那格不回答，改由合併那格合了之後回答（所以合併那格交的也收）。
//!   AI 自己說不過時不看逐條結果。跟 `lost` 一樣，舊資料沒有這一欄，空的時候不寫出來。
//! - 跟主分支衝突（`Conflicted`，只有等檢查與合併會送）照那一格的 `on_conflict` 退回，次數記在 `Job.conflicts`，
//!   跟不過的退回次數（`backs`）分開算、規則一樣。沒寫 `on_conflict` 或次數用完 → 照沒做完停下：你按再試重跑同一格，
//!   這一格的衝突次數歸零（還衝突就再退回）。`conflicts` 跟 `lost` 一樣，舊資料沒有、空的時候不寫出來。
//! - 改太多行那一關（`ask = "over_size"`）只問一次：它的 `entries` 是核准時才加（別種關卡停下時就加），走到時大於 0
//!   就是你選過「照樣做完」，跳過不停。停下時就加的話，停著時換版、換回會被當成核准過。
//!   改到不能改的地方那一關（`ask = "outside"`）核准也不收：往下走就會推上 GitHub。兩關都不收退回：
//!   沒寫 `reject_to` 的退回等於取消整件，要收掉走放棄（留得下原因）。
//! - 統籌工作叫 AI 起來看（`Job.wake`）是這件自己的一次執行，但狀態照舊是等子工作：編號記在 `wake.run`，
//!   跟狀態裡那個（底下工作指回來的）是兩個。帶編號的事先比 `wake.run`，對得上的一律走 `wake_ended`，不改狀態、不停下等你。
//!   「看過了」（`wake.seen`）只在看成時換掉；沒看成的再試隔多久見 `wake_again_after`，到了沒由資料檔那層判。

use crate::criteria::{self, Criteria, Judged, Locked, Report, Verdict};
use crate::needs_you::{GateAsk, GateKind, ask_at, gate_ask};
use crate::place::Place;
use crate::table::{
    Body, CI_FILES, CONCLUSION, FactSource, MERGE, OUTSIDE, OVER_SIZE, Op, Step, Table, Value,
    WAIT_CI, WRAP_UP, ci_answers,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// 退回次數記在哪一份：不過（`on_fail`）或衝突（`on_conflict`）。
#[derive(Clone, Copy)]
enum Counter {
    Backs,
    Conflicts,
}

/// 同一格工人連續不見，最多重派幾次；再不見一次就停下等你。照 Machinist（現成的 AI 工作排程工具）的 3 次。
/// 在健康的機器上也常用完三次的話再調，調之前先查工人為什麼一直死。
/// 步驟表第 1 版沒有欄位放它，要逐格設等步驟表改格式。
pub const MAX_LOST: u32 = 3;

/// 統籌工作連續沒看成第 `fails` 次之後，隔幾分鐘再試；`None` 是先不試，等有新的事才再叫。
/// 10、30、之後 60 分鐘：多半是 AI 逾時或伺服器有狀況，太密只是多花額度。連續 5 次還不成，再試多半一樣。
/// 沒有量過；看紀錄多半是第一次再試就成，可以縮短；試滿 5 次還常事後自己好，就多試幾次。
pub fn wake_again_after(fails: u32) -> Option<i64> {
    match fails {
        0 => Some(0),
        1 => Some(10),
        2 => Some(30),
        3 | 4 => Some(60),
        _ => None,
    }
}

/// 底下的工作停下等你滿幾小時，叫統籌工作的 AI 起來看。
/// 沒有量過。AI 被叫醒卻多半沒事可判斷就加長，卡著的事常拖到隔天才有人看就縮短。
/// 改這裡，`tables/prompts/lead-wake.md`（測試會比）、`tables/lead.toml` 與 README 也要改。
pub const STUCK_HOURS: i64 = 4;

/// 統籌工作叫 AI 起來看的紀錄。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wake {
    /// 正在看的那次執行；沒有在看是空的。同一時間只有一次，由 `Walk::wake` 擋。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<u64>,
    /// 最近一次叫醒的進格次數；換編號重派時不變。
    pub entry: u32,
    /// 最近一次看成時，題目裡印給 AI 的。
    pub seen: WakeSeen,
    /// 連續幾次沒看成。
    pub fails: u32,
    /// 最近一次為什麼叫；換編號重派時照用。
    pub why: Vec<WakeWhy>,
    /// 最近一次叫的那一刻有哪些事：分得出「等再試」與「有新的事」。
    pub tried: WakeSeen,
    /// AI 上次看完時排的「幾點再看」。每次看成整個換掉，沒重排就清掉；沒看成的留著。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_at: Option<i64>,
    /// 上次看完時要加的工作、要改的先後沒有做，為什麼。下次看成就清掉，沒看成的留著。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// 沒做成的，幾點自動再叫一次讓它改；空的是不自動叫。跟 `next_at` 分開記，AI 自己排的才不會被蓋掉。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub again_at: Option<i64>,
}

impl Wake {
    fn is_empty(&self) -> bool {
        *self == Wake::default()
    }

    /// `why` 裡有沒有上次叫的時候還沒有的事：有就馬上叫，不等再試的間隔。
    pub fn has_news(&self, why: &[WakeWhy]) -> bool {
        why.iter().any(|w| match w {
            WakeWhy::Ended { job } => !self.tried.ended.contains(job),
            WakeWhy::Said { upto } => *upto > self.tried.said,
            WakeWhy::AllDone => !self.tried.all_done,
            WakeWhy::Stuck { job, run } => self.tried.stuck.get(job).is_none_or(|r| run > r),
            WakeWhy::Due { at } => self.tried.due != Some(*at),
            // 同一件沒做成的事再試一次，不是新的事：沒看成時照原本的間隔。
            WakeWhy::AddAgain { .. } => false,
        })
    }
}

/// 給 AI 看過哪些事。停下的認執行編號，不認停了多久：題目在排隊之後才組，用時間會漏掉或重複中間那段。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WakeSeen {
    /// 結束了的子工作。
    pub ended: BTreeSet<i64>,
    /// 你說的話到第幾句（`chat` 表的編號）。
    pub said: i64,
    /// 那時底下全部結束了。
    pub all_done: bool,
    /// 停下等你太久的：哪一件、停下那次的執行編號。每次停下編號都不同，同一次停只叫一次靠它。
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub stuck: BTreeMap<i64, u64>,
    /// 為了哪個排的時間叫的；只有 `Wake.tried` 會填，看成時 `Wake.next_at` 整個換掉，不必另外記看過哪個。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<i64>,
}

/// 為什麼叫 AI 起來看。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum WakeWhy {
    /// 底下這件結束了（做完、放棄、停在收尾）。
    Ended { job: i64 },
    /// 你說了話，最新一句是 `upto`。
    Said { upto: i64 },
    /// 底下全部結束了。
    AllDone,
    /// 底下這件停下等你滿 `STUCK_HOURS` 小時，停在第 `run` 次執行。
    Stuck { job: i64, run: u64 },
    /// AI 上次排的時間 `at` 到了。
    Due { at: i64 },
    /// 上次要加的工作、要改的先後沒做成，`at` 到了再叫它看一次。
    AddAgain { at: i64 },
}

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
    /// 每一格「因為卡住自動重做過」那次的 `entry`（第幾次進格）。存 `entry` 不存次數：退回再進來 `entry` 變了，自然從頭算。
    /// 舊資料沒有這一欄；空的時候不寫出來（同 `lost`）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stalled: BTreeMap<usize, u32>,
    /// 完成條件：草稿與鎖住的那一版。舊資料沒有這一欄；空的時候不寫出來（同 `lost`）。
    #[serde(default, skip_serializing_if = "Criteria::is_empty")]
    pub criteria: Criteria,
    /// 每一格因為跟主分支衝突自動退回了幾次（`on_conflict`）；你出手後重新算。
    /// 舊資料沒有這一欄；空的時候不寫出來（同 `lost`）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub conflicts: BTreeMap<usize, u32>,
    /// 你在「推上去前看一眼」那一關看過的那份 `.github/` 改動的指紋；沒看過是空字串。
    /// 舊資料沒有這一欄；空的時候不寫出來（同 `lost`）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub looked: String,
    /// 統籌工作叫 AI 起來看的紀錄。舊資料沒有這一欄；空的時候不寫出來（同 `lost`）。
    #[serde(default, skip_serializing_if = "Wake::is_empty")]
    pub wake: Wake,
    /// 這件的計畫標了要使用者本人看：核准計畫那一關不照條件跳過（`next`）。
    /// 不存進狀態：標記只有資料檔的 `plan_looks` 一份，讀出工作的那一方填；別處讀出來的都是 false。
    #[serde(skip)]
    pub plan_held: bool,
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
    WaitingChildren {
        step: usize,
        run: u64,
        /// 開著：底下的工作隨時加，都結束也不自己往下，核准才往下。進格那一刻照表定下，之後只看這裡、不再看表。
        /// 舊資料沒有這一欄；false 時不寫出來，所以舊狀態寫出來一字不差。
        #[serde(default, skip_serializing_if = "is_false")]
        open: bool,
    },
    /// 第 `step` 格做到一半被停掉（移出本週）。沒有編號：舊的回報一律不收；按開始從這一格重做，進格次數不變。
    Halted { step: usize },
    /// 終點：走完最後一格。
    Done,
    /// 終點：取消了。
    Cancelled,
}

/// 停下的七種原因，各自能做的事不同。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Why {
    /// 表裡安排的關卡。能做：核准、退回。
    Gate,
    /// 這一格不過，而且沒得退了（表裡沒寫退回，或退回次數用完）。能做：再試。
    Failed { reason: String },
    /// 這一格沒做完（逾時、動作自己出錯、交回的東西跟表對不上、子工作開不成）。能做：再試。
    /// `doubt`：收尾那格問過 GitHub 才有，是哪一種（`merge_doubt` 讀它）。舊資料沒有；空的時候不寫出來。
    Broken {
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        doubt: Option<MergeDoubt>,
    },
    /// 條件要用的資料還沒有值。能做：補上那個值。
    MissingFact { fact: String },
    /// 有子工作被取消。能做：核准。
    ChildCancelled { count: u32 },
    /// 要等的工作有 `count` 件被取消。能做：核准（＝現在就做）。`was` 是空的：還沒開始，停在第 0 格；
    /// 有值：做到一半放著等別件的，停在原本那一格，從哪一格接看 `WaitingYou.step`（換版會跟著對）。
    /// 舊資料沒有 `was`；空的時候不寫出來。
    AfterCancelled {
        count: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        was: Option<Was>,
    },
    /// 停在收尾關卡（`ask = "wrap_up"`）：程式已合併，等剩下的事都處理完。能做：核准；還有沒處理的由資料檔那層擋。
    /// 不寫成 `Gate`：資料檔要不讀表就查得出「停在收尾」（放行等它的工作），而且它不算等你。
    WrapUp,
}

/// 做到一半的工作停下之前是哪一種（`Why::AfterCancelled`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Was {
    /// 那一格做到一半被停掉：核准重做那一格。
    Halted,
    /// 前一格做完、該走下一格：核准接著那一格。
    Ready,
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
        /// AI 交的完成條件與逐條結果；程式格子、沒被要求的格子一律空的。
        report: Report,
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
    /// 收尾那格沒做完，因為 GitHub 沒說這件合併了：同 `Broken`，多帶是哪一種（`doubt`）。
    Unmerged {
        run: u64,
        reason: String,
        doubt: MergeDoubt,
    },
    /// 這一格做完、結果是跟主分支有文字衝突（等檢查與合併）：照表的 `on_conflict` 退回；沒寫或次數用完照沒做完停下。
    Conflicted {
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
    /// 查停下原因的 AI 查完，程式照它的判斷動手（`recover::plan` 判、資料檔那層送，只收程式送的）。
    /// 跟 `Retry` 分開：歷史要記成程式做的，「這一格自動處理過一次」才算得出來；也不清退回次數與衝突次數。
    /// 重跑：停在 AI 格子不過時不收（`recover::ai_failed`）。退回去修：退到哪一格狀態機自己叫 `recover::fix_to` 算，算不出來不收。
    Recover {
        run: u64,
        how: Recover,
    },
    /// 停在程式格子「沒做完」時，帶一句話退回那一格表裡寫的退回那格（`on_fail.back_to`）重做，不加退回次數。
    /// 歷史記成一般的退回（`Note::Rejected`）。那格沒寫退回到哪、或不是停在沒做完，不收（`NotNow`）。
    SendBack {
        run: u64,
        note: String,
    },
    /// 合併之後的那一格做不完（停在不過或沒做完）：記一筆跳過，往下一格走。什麼時候收見 `can_skip`。
    /// 只收網頁按的，留一件剩事給人決定也在同一筆寫（都在 `foreman` 的 `store/apply.rs`）。
    SkipAfterMerge {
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
    /// 跑這一格的 AI 撞到額度、被收掉了（沒交結果）。由確認工人已經停了的那一方送。
    /// 跟 `Lost` 一樣同一次進格換編號重做，但不算進連續不見的次數、不算退回次數：額度用完不是這一格的錯。
    QuotaHit {
        run: u64,
    },
    /// 另一個 AI 看過，判定跑這一格的 AI 卡住了（工人還活著）。只收有人看的 AI 格子（`Table::watched`）；
    /// 只收程式送的由資料檔那層擋。這次進格第一次：叫停、帶著 `found` 重做；第二次：停下等你。跟 `Lost` 不同，要發叫停。
    Stalled {
        run: u64,
        found: String,
    },
    /// 開始前要等的工作有 `count` 件被取消（由巡查送；資料檔那層照 `start::gate` 再驗一次）。
    AfterCancelled {
        count: u32,
    },
    /// 人改完成條件（附理由）。不帶編號：條件跟哪一格在跑無關。程式、AI 送的由資料檔那層拒絕。
    SetCriteria {
        items: Vec<String>,
        why: String,
    },
    /// 這次執行的 AI 問了 `count` 題、已經結束：狀態不變，等題目答完（能當場答的資料檔那層同一筆答掉）。只收程式送的（資料檔那層擋）。
    Asked {
        run: u64,
        count: u32,
    },
    /// 這次執行問的題全答完了（資料檔那層在寫最後一個答案的同一筆交易送，一般入口送的拒絕）：
    /// 同一格同一次進格換編號、接著做。
    Answered {
        run: u64,
    },
    /// 停在開著的子工作格、底下有還沒看過的事：叫 AI 起來看。只收程式送的，為什麼由資料檔那層在同一筆交易重算。
    Wake {
        why: Vec<WakeWhy>,
    },
    /// 叫起來的 AI 看完了：`judged` 是判斷、`memo` 是留給下次的備忘（沒有是空的）、`cut` 是備忘太長被截、
    /// `seen` 是題目裡真的印給它的，`next_at` 是它排的下次幾點再看、`next_bad` 是寫了卻沒排成的原因。只收程式送的。
    /// `add` 是要在底下加的工作、`may_add` 是那份題目教過怎麼加；這裡都不看，資料檔那層在同一筆交易驗過才加（`lead_add.rs`）。
    WakeDone {
        run: u64,
        seen: WakeSeen,
        judged: String,
        memo: String,
        cut: bool,
        next_at: Option<i64>,
        next_bad: Option<String>,
        add: Vec<ChildSpec>,
        may_add: bool,
    },
    /// 使用者在編輯器改完程式、交還了：從寫程式那格或取回那格接著走（`hand_back`）。
    /// `collected` 是最後一次開分支之後取回那格過過沒有，由資料檔那層查好帶進來（這裡只看得到進格次數）。
    /// 只收資料檔那層交還那筆交易送的（`foreman` 的 `store/loan.rs`），一般入口送的拒絕（同 `Answered`）。
    HandBack {
        collected: bool,
    },
    /// 使用者把照預設答掉的一題改選了：回到問那題的第 `to` 格重做，`note` 是給那一格 AI 的一句（程式組的）。
    /// 在跑的叫停。`to` 不能在現在這一格之後，也不能在走過的合併那格（含）之前：合併過就不准退回合併之前，
    /// 擋在這裡（`redo`），之後別的入口送也一樣。只收資料檔那層改選那筆交易送的（`foreman` 的 `store/apply.rs`
    /// 的 `repick`），一般入口送的拒絕（同 `Answered`）。
    Redo {
        to: usize,
        note: String,
    },
    /// 開著〔做到好〕、停在合併的工作，程式照 `why` 自己退回（只收程式送的，`foreman` 的 `store/grant.rs` 在判斷的同一筆交易送，
    /// 一般入口送的拒絕）。停在合併關卡：退到那一關的 `reject_to`；正在合時改完成條件、合併那格停成沒做完：退到那格的 `on_fail.back_to`。
    /// 跟你按的退回不同：退回次數（含衝突的）不歸零、原因不算你說的、歷史記 `AutoReturned` 不記 `Rejected`。
    /// `head` 是退回時 PR 那一版，`said` 是補的話那種還沒讀到的最後一句的編號（其他種是 `None`），只照抄進歷史，防繞圈用。
    AutoReturn {
        run: u64,
        why: AutoWhy,
        head: String,
        said: Option<i64>,
    },
}

/// 程式自己退回（`Event::AutoReturn`）的原因，序列化名跟〔做到好〕停下原因的代號一樣（`foreman` 的 `ThroughStop::code`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoWhy {
    /// 你在〔對話〕說的話還沒有 AI 讀到。
    WordsWaiting,
    /// 審完之後完成條件改了。
    CriteriaChanged,
    /// 最後一次改完之後沒有再審過。
    NotReviewed,
}

impl AutoWhy {
    /// 交給退回到的那一格的原因（不算你說的）。
    pub fn reason(self) -> &'static str {
        match self {
            AutoWhy::WordsWaiting => {
                "使用者在〔對話〕補了話，還沒有 AI 照做：照那幾句改，不用改的就不動程式"
            }
            AutoWhy::CriteriaChanged => {
                "審完之後完成條件改了：照新的完成條件再看一次程式，缺的補上"
            }
            AutoWhy::NotReviewed => "最後一次改完之後還沒有另一個 AI 審過：照原路走完檢查與審查",
        }
    }
}

/// 程式自己退回時停在哪（`Note::AutoReturned` 的 `from`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoFrom {
    /// 停在合併關卡。
    Gate,
    /// 正在合的時候改了完成條件，合併那格停成沒做完。
    Running,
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

/// 改版工作裡編輯器裡的 AI 替使用者選的一件：哪件舊工作、選的做法代號、那個做法的字。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditorPick {
    pub job: i64,
    pub choice: String,
    pub text: String,
}

/// 一個檔裡解衝突的地方：共幾處、解完那幾處共幾行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedIn {
    pub path: String,
    pub n: u32,
    pub lines: u32,
}

/// 一段文字的改前改後；`from` 是 `None` 是原本沒寫。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Swap {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub to: String,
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
    /// 程式照查停下原因的 AI 的判斷動手（`Event::Recover`）：第 `step` 格停下，從第 `to` 格接著做。
    Recovered {
        step: usize,
        to: usize,
        how: RecoverHow,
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
    /// 第 `step` 格帶編號 `run` 的 AI 撞到額度被收掉，同一次進格換編號重做（不計次）。
    QuotaHit {
        step: usize,
        run: u64,
    },
    /// 另一個 AI 看過，判定第 `step` 格帶編號 `run` 的 AI 卡住了：叫停、同一次進格換編號重做。
    Stalled {
        step: usize,
        run: u64,
    },
    /// 使用者放棄了這件（`merged_into` 有值是併進那件）。`from`、`was` 是放棄前的去處與狀態，
    /// 留給之後的〔復原〕還原。資料檔那層記的，`decide` 不發；同一次寫入後面接 `Cancelled`。
    Dropped {
        reason: String,
        merged_into: Option<i64>,
        from: Place,
        was: Status,
    },
    /// 已結束的重新開啟。`from` 是空的：接回這件，去處回 `to`；有值：這件是從工作 `from` 另開的。
    /// `left` 只有接回時會有：上面那件已經不管它了，從那件底下拿掉。資料檔那層記的，`decide` 不發。
    Reopened {
        to: Place,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        left: Option<i64>,
    },
    /// 這件是合併後（或做完後）改選另開的：工作 `from` 的第 `question` 題（題目原文 `text`）當時的答案是 `was`
    /// （AI 先照建議選的；合併前被〔確定改選〕改過就是改過的那個，所以畫面不寫成「AI 的建議」），
    /// 使用者改成 `now`（key 是 `now_key`，認「連按兩下還是換了選項」拿它比，字只給人看）。不記成從 `from` 重新開啟的
    /// （`came_from` 是空的），原本那件靠這筆查「已另開」。資料檔那層記的，`decide` 不發。
    RepickedLater {
        from: i64,
        question: i64,
        text: String,
        was: String,
        now: String,
        now_key: String,
    },
    /// 標題改了。資料檔那層記的，`decide` 不發。
    Retitled {
        from: String,
        to: String,
    },
    /// 主線改了；`None` 是沒有主線。`why` 是使用者為什麼要改，`editor` 是編輯器裡的 AI 下的；
    /// 登記主線時程式補的兩個都沒有，舊紀錄缺了照讀。資料檔那層記的，`decide` 不發。
    StreamChanged {
        from: Option<String>,
        to: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        editor: bool,
    },
    /// 目標、說明換了；`None` 是那樣沒動。`who` 是 `you`、`editor`（使用者、編輯器裡的 AI）；`clash` 是照舊目標寫的
    /// 哪裡對不上，沒有寫好的東西時可以沒有。資料檔那層記的（`foreman` 的 `store/brief.rs`），`decide` 不發。
    BriefChanged {
        who: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        purpose: Option<Swap>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        about: Option<Swap>,
        why: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clash: Option<String>,
    },
    /// 每日整理那天又按了一則〔現在就想試〕，加進這件（同一天還沒開始的那件）：`key` 是那一則的代號，`title` 是它自己開成
    /// 一件時會用的標題。標題與說明跟著換成整批的，但不記成 `Retitled`、`BriefChanged`：那兩種是使用者或編輯器裡的 AI 改的，
    /// 記了之後再按的一則會以為手改過而另開。資料檔那層記的（`foreman` 的 `store/digest.rs`），`decide` 不發。
    DigestJoined {
        key: String,
        title: String,
    },
    /// 工作類型改了（代號）；`from` 是 `None` 是原本沒標。資料檔那層記的，`decide` 不發。
    TypeChanged {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        to: String,
    },
    /// 有人用指令、或統籌工作的 AI 在這件（停在開著的子工作格）底下加了工作 `job`；`title` 是它開的時候的標題。
    /// `why` 只有 AI 加的有，累計加了幾件靠它數。
    /// 照清單一次開完的不記這筆，每週數字靠它分辨兩種。資料檔那層記的，`decide` 不發。
    ChildAdded {
        job: i64,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    /// 統籌工作的 AI 要加的 `count` 件、要改先後的 `changes` 筆整批都沒有做；`again_at` 是幾點自動再叫它看，空的是不自動叫。
    /// 資料檔那層記的，`decide` 不發。
    AddRefused {
        count: u32,
        #[serde(default, skip_serializing_if = "is_zero")]
        changes: u32,
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        again_at: Option<i64>,
    },
    /// 從統籌工作 `from` 底下拿出來；`title` 是那件當時的標題。資料檔那層記的，`decide` 不發。
    Detached {
        from: i64,
        title: String,
        why: String,
    },
    /// 同一次，記在統籌工作這邊：底下的 `job` 拿出去了。資料檔那層記的，`decide` 不發。
    ChildDetached {
        job: i64,
        title: String,
        why: String,
    },
    /// 已經開著的這件收到統籌工作 `to` 底下；`title` 是那件當時的標題。資料檔那層記的，`decide` 不發。
    Attached {
        to: i64,
        title: String,
        why: String,
    },
    /// 同一次，記在統籌工作這邊：`job` 收到底下了。`by_editor` 是編輯器裡的 AI 收的：
    /// 先前的〔子線計畫審過就直接做〕不替它過計畫（`store/grant.rs` 的 `lead_ticked`）。資料檔那層記的，`decide` 不發。
    ChildAttached {
        job: i64,
        title: String,
        why: String,
        #[serde(default, skip_serializing_if = "is_false")]
        by_editor: bool,
    },
    /// 記在統籌工作這邊：底下的 `job` 計畫審過，照它勾的〔子線計畫審過就直接做〕由程式過了核准計畫那一關。
    /// 那件自己記 `GrantPassed`（`what` 是 `children_plan`）。資料檔那層記的，`decide` 不發。
    ChildPlanPassed {
        job: i64,
        title: String,
    },
    /// 還沒開始時改了要等哪幾件做完：`added` 多等的、`removed` 不等的；`gone` 是 `removed` 裡當時已經放棄的
    /// （之後編輯器裡的 AI、統籌工作的 AI 再改時要查，見 `store/rearrange.rs`）。資料檔那層記的，`decide` 不發。
    WaitsChanged {
        added: Vec<i64>,
        removed: Vec<i64>,
        gone: Vec<i64>,
        why: String,
        /// 統籌工作的 AI 改的；使用者或編輯器裡的 AI 下的是假、不寫出來。
        #[serde(default, skip_serializing_if = "is_false")]
        by_ai: bool,
    },
    /// 同一次，記在統籌工作這邊：底下的 `job` 改了先後。資料檔那層記的，`decide` 不發。
    ChildWaitsChanged {
        job: i64,
        title: String,
        added: Vec<i64>,
        removed: Vec<i64>,
        why: String,
        /// 同上。
        #[serde(default, skip_serializing_if = "is_false")]
        by_ai: bool,
    },
    /// 放著等。`on` 是 `outside`、`notice`、`date`、`job`（資料檔 `waits.kind` 的字）；`what` 是等誰、等到什麼時候的字，
    /// `until` 是等到那天的時間，`job` 是等的那件；`picked` 有值是選了帶去向的選項，那個選項的字。資料檔那層記的，`decide` 不發。
    WaitSet {
        on: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        what: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        job: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        picked: Option<String>,
    },
    /// 不再等。`why` 是 `you`（使用者按的）、`met`（條件到了）、`cancelled`（等的那件 `job` 被放棄）。
    /// 編輯器裡的 AI、統籌工作的 AI 之後改先後時要查 `cancelled`（`store/rearrange.rs`）。資料檔那層記的，`decide` 不發。
    WaitOver {
        why: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        job: Option<i64>,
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
    /// 第 `step` 格（交條件的格子）交了 `count` 條完成條件；`after_lock` 是已經鎖了之後才交的（跟鎖住的不同時，要人核准才換上）。
    CriteriaGiven {
        step: usize,
        run: u64,
        count: usize,
        after_lock: bool,
    },
    /// 第 `step` 格（鎖的關卡）把草稿鎖成第 `version` 版；`approved` 假的是被條件跳過、沒經過核准照表鎖住。
    CriteriaLocked {
        step: usize,
        version: u32,
        items: Vec<String>,
        approved: bool,
    },
    /// 第 `step` 格（鎖的關卡）要鎖時還沒有人交過條件，照常往下走。
    NoCriteria {
        step: usize,
    },
    /// 人改了完成條件，換成第 `version` 版（全文在 `items`）。舊版全文在前面那筆鎖住或改的紀錄裡。
    CriteriaChanged {
        version: u32,
        items: Vec<String>,
        why: String,
    },
    /// 第 `step` 格照完成條件第 `version` 版逐條判完：幾條達到、沒達到、看不出來。
    Judged {
        step: usize,
        run: u64,
        version: u32,
        met: u32,
        not_met: u32,
        cant_tell: u32,
        /// 看不出來的裡面，有幾條只差檢查結果、往下走由程式查。停下或退回的那次一律是 0。
        #[serde(default, skip_serializing_if = "is_zero")]
        by_checks: u32,
    },
    /// 人在方向確認那一關改了風險（`risk` 這項資料，`low`／`high`）。資料檔那層記的，`decide` 不發。
    /// 改成低只收網頁送的（`foreman` 的 `store/risk.rs`）；第一筆的 `from` 就是開工作時標的值，畫面與題目照它接理由。
    RiskSet {
        from: String,
        to: String,
    },
    /// 這件的計畫標成要使用者本人看。`who` 是 `you`、`editor`、`review`（使用者、編輯器裡的 AI、審計畫的 AI）；
    /// `risk_from` 有值是同一筆把風險從它改成高（這時不另記 `RiskSet`）。資料檔那層記的（`foreman` 的 `store/look.rs`），`decide` 不發。
    PlanLookSet {
        who: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        risk_from: Option<String>,
    },
    /// 使用者拿掉那個標記；`risk_to` 有值是同一筆把風險從高改成它。資料檔那層記的，`decide` 不發。
    PlanLookCleared {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        risk_to: Option<String>,
    },
    /// 人勾或取消勾一格授權（`what` 是 `plan`、`merge`、`through`、`children_plan`，資料檔 `grants.what` 的字）；`through` 是按〔做到好〕與〔停〕。資料檔那層記的，`decide` 不發。
    /// 「計畫審過就直接做」只認這一筆（`on` 真的）之後才交、才審過的計畫（`foreman` 的 `store/grant.rs`）。
    Granted {
        what: String,
        on: bool,
        /// 按〔方向對〕時照標籤一起勾上的才有：`skip`、`gist`（`foreman` 的 `store/grant.rs` 的 `tick_by_label`）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// 第 `step` 格關卡照 `what` 那格授權由程式過了（`through` 是〔做到好〕）；同一次寫入後面接 `Approved`。資料檔那層記的，`decide` 不發。
    GrantPassed {
        step: usize,
        what: String,
    },
    /// 第 `step` 格合併關卡照先前的同意由程式過了：從你同意的那一版（`from`）起，只多了主分支的內容（到 `main`）與
    /// 解衝突的那幾處；同一次寫入後面接 `Approved`。資料檔那層記的，`decide` 不發。
    AgreedPassed {
        step: usize,
        from: String,
        main: String,
        places: Vec<ResolvedIn>,
    },
    /// 第 `step` 格合併關卡照你先前按過〔合併〕（或勾過〔檢查過了就自己合〕）由程式過了：你 `agreed_at`（毫秒）同意的是 `from` 那一版，
    /// 之後 AI 改過、另一個 AI 審過、沒說要先給你看；同一次寫入後面接 `Approved`。資料檔那層記的，`decide` 不發。
    AgreedReviewed {
        step: usize,
        from: String,
        agreed_at: i64,
    },
    /// 開著〔做到好〕停在合併（`from`），程式照 `why` 自己從第 `step` 格退回第 `to` 格（`Event::AutoReturn`）；
    /// `head` 是當時 PR 那一版，`said` 是補的話那種的最後一句編號（其他種沒有、不寫出來）。
    AutoReturned {
        step: usize,
        to: usize,
        why: AutoWhy,
        head: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        said: Option<i64>,
        from: AutoFrom,
    },
    /// 第 `step` 格收尾關卡因為剩下的事都處理完，由程式過了；同一次寫入後面接 `Approved`。資料檔那層記的，`decide` 不發。
    WrapUpPassed {
        step: usize,
    },
    /// 第 `step` 格〔開始〕由程式過了：程式從剩下的事開的、AI 說能自己做、專案設了不用等人。同一次寫入後面接 `Approved`。
    /// 資料檔那層記的，`decide` 不發。
    AutoStarted {
        step: usize,
    },
    /// 第 `step` 格改版那關由編輯器裡的 AI 代按；同一次寫入後面接 `Approved` 或 `Rejected`。資料檔那層記的，`decide` 不發。
    ByEditor {
        step: usize,
    },
    /// 這次是使用者在編輯器親口說了、那段對話的 AI 替他按的；`said` 是他打的整則，`said_at` 是他按下送出的時間（毫秒）。
    /// 同一次寫入後面接核准或退回那幾筆。資料檔那層記的，`decide` 不發。
    PressedForYou {
        said: String,
        said_at: i64,
    },
    /// 核准第 `step` 格改版那關時，拿不準的件裡由編輯器裡的 AI 代選的（核准的是誰不管）；同一次寫入後面接 `Approved`。
    /// 資料檔那層記的，`decide` 不發。
    EditorPicked {
        step: usize,
        picks: Vec<EditorPick>,
    },
    /// 人在會鎖條件的關卡改了還沒鎖的草稿（全文在 `items`）；按核准時鎖成這一份。
    CriteriaDraftEdited {
        items: Vec<String>,
        why: String,
    },
    /// 第 `step` 格帶編號 `run` 的 AI 問了你 `count` 題；能當場答的同一筆接著答掉，其他等你答。
    Asked {
        step: usize,
        run: u64,
        count: u32,
    },
    /// 第 `step` 格帶編號 `run` 那次問的題全答完了；後面接新編號的 `Entered`，接回同一段對話。
    Answered {
        step: usize,
        run: u64,
    },
    /// 答了一題。`question` 是資料檔題目表的編號；`text` 是題目原文、`key` 選了哪個、`picked` 那個選項的字，
    /// `how` 是 `chosen`（人選的）、`default`（沒回，到期照預設）、`auto`（交題目當下照建議）或 `kept`（沿用你之前選的）。歷史只拿得到這筆，字要帶在這裡。
    /// 資料檔那層記的，`decide` 不發；同一次寫入答完最後一題時後面接 `Answered`。
    QuestionAnswered {
        question: i64,
        text: String,
        key: String,
        picked: String,
        how: String,
        /// 改選時原本那個選項的字；第一次答（含到期照預設）沒有。舊紀錄沒有這欄。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        was: Option<String>,
    },
    /// 改選了一題，從第 `step` 格回到問那題的第 `to` 格重做（`Event::Redo`）。不是使用者的話：使用者按的那下記在
    /// 同一筆的 `QuestionAnswered`（`how` 是 `chosen`），這筆只記工作往回走；先前按過的〔合併〕同意也認它收回（`store/grant.rs`）。
    Redone {
        step: usize,
        to: usize,
    },
    /// 統籌工作（停在第 `step` 格）叫 AI 起來看；`run` 是那次執行、`entry` 是第幾次進格。
    WakeStarted {
        step: usize,
        run: u64,
        entry: u32,
        why: Vec<WakeWhy>,
    },
    /// 看到一半撞額度或工人不見，換編號接著看：同一次叫醒（`entry` 一樣），不是又叫一次。
    WakeResumed {
        step: usize,
        run: u64,
        entry: u32,
    },
    /// 那次看完了。
    WakeDone {
        step: usize,
        run: u64,
        judged: String,
        memo: String,
        cut: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next_at: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next_bad: Option<String>,
    },
    /// 那次沒看成，連續第 `nth` 次；隔多久再試照 `wake_again_after`。
    WakeFailed {
        step: usize,
        run: u64,
        nth: u32,
        reason: String,
    },
    /// 使用者把停在第 `step` 格的程式拿到編輯器改。資料檔那層記的，`decide` 不發。
    TakenToEditor {
        step: usize,
    },
    /// 改完交還了；`note` 是編輯器的 AI 寫的改了什麼、為什麼（不是使用者的原話）。資料檔那層記的，`decide` 不發；
    /// 同一次寫入後面接 `HandBack` 走出來的那幾筆。
    HandedBack {
        step: usize,
        note: String,
    },
    /// 不改了：資料夾還原成拿走時的樣子，停在第 `step` 格照拿走前的走法接著走。資料檔那層記的，`decide` 不發。
    EditorDropped {
        step: usize,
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
    /// 改太多行那一關你核准過了，不再問第二次。
    ApprovedBefore,
    /// 合併之後的那一格做不完，你按了跳過。
    ByYou,
    /// 推上去前看一眼那一關：沒改到 `.github/`（或還沒算過）；`seen` 真的是你看過、內容沒再變。
    CiFiles { seen: bool },
}

/// 程式照查到的答案怎麼動手（`Event::Recover` 帶的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recover {
    /// 再跑一次多半會過：重跑停下的那一格。
    Again,
    /// 做事的 AI 改得了：帶著 `note`（查到的原因與建議，資料檔那層組好）退回去修。不帶格子：外面送不了別的格子。
    Fix { note: String },
}

/// 程式照查到的答案動了哪一種手（`Note::Recovered` 記的，只是種類）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoverHow {
    Again,
    Fix,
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
    /// 改的完成條件不收：理由空白、條目不合限制、跟現在一字不差。
    BadCriteria { detail: String },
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
            Refusal::BadCriteria { detail } => write!(f, "完成條件不收：{detail}"),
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

impl Job {
    /// 第 `run` 次執行是不是現在正在做第 `step` 格：一般的格子看狀態，統籌工作叫起來看的那次看 `wake.run`。
    /// 領要做的事、起工人、判逾時都問這一支。
    pub fn is_running(&self, step: usize, run: u64) -> bool {
        match self.status {
            Status::Running { step: s, run: r } => (s, r) == (step, run),
            Status::WaitingChildren { step: s, .. } => s == step && self.wake.run == Some(run),
            _ => false,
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
            | Event::Unmerged { run, .. }
            | Event::Conflicted { run, .. }
            | Event::ChildrenDone { run, .. }
            | Event::Approve { run }
            | Event::Reject { run, .. }
            | Event::Retry { run }
            | Event::Recover { run, .. }
            | Event::SendBack { run, .. }
            | Event::SkipAfterMerge { run }
            | Event::GiveFact { run, .. }
            | Event::Lost { run }
            | Event::QuotaHit { run }
            | Event::Stalled { run, .. }
            | Event::Asked { run, .. }
            | Event::WakeDone { run, .. }
            | Event::Answered { run }
            | Event::AutoReturn { run, .. } => Some(*run),
            Event::Start
            | Event::Next
            | Event::Cancel
            | Event::Halt
            | Event::Wake { .. }
            | Event::AfterCancelled { .. }
            | Event::SetCriteria { .. }
            | Event::HandBack { .. }
            | Event::Redo { .. } => None,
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
        stalled: BTreeMap::new(),
        criteria: Criteria::default(),
        conflicts: BTreeMap::new(),
        looked: String::new(),
        wake: Wake::default(),
        plan_held: false,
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
        Status::Running { step, run } | Status::WaitingChildren { step, run, .. } => {
            d.effects.push(Effect::Stop { step, run });
            // 正在看的那個也叫停。
            if let Some(run) = d.job.wake.run.take() {
                d.effects.push(Effect::Stop { step, run });
            }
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

/// 還沒做過任何一格的工作，改要等誰時照它的樣子重排：等著開始的原樣；要等的被取消而停下的，換回等著開始。
/// 其他（做過了、結束了）是 `None`。
pub fn not_started(job: &Job) -> Option<Job> {
    match job.status {
        Status::Pending => Some(job.clone()),
        Status::WaitingYou {
            why: Why::AfterCancelled { was: None, .. },
            ..
        } => Some(Job {
            status: Status::Pending,
            ..job.clone()
        }),
        _ => None,
    }
}

/// 停在第 `step` 格不過或沒做完時，按再試會從哪一格重做：不過照 `on_fail` 退回，沒寫就原格；沒做完一律原格。
/// 畫面寫「〔重試〕會從哪重來」也用它，寫的跟實際做的才不會兩套。關卡與開子工作的格子不會不過、退回的那格不在表裡是 `TableBroken`。
pub fn retry_to(table: &Table, step: usize, why: &Why) -> Result<usize, Refusal> {
    if !matches!(why, Why::Failed { .. }) {
        return Ok(step);
    }
    let on_fail = match table.steps.get(step).map(|s| &s.body) {
        Some(Body::Ai { on_fail, .. } | Body::Program { on_fail, .. }) => on_fail,
        _ => return Err(broken(format!("第 {step} 格不是 AI 或程式格子，不會不過"))),
    };
    let Some(b) = on_fail else {
        return Ok(step);
    };
    let found = table.steps.iter().position(|s| s.id == b.back_to);
    found.ok_or_else(|| broken(format!("表裡沒有 {} 這一格", b.back_to)))
}

/// 收尾那格停下的原因開頭：GitHub 明白說沒合併（還開著、關掉了、合到別處、不是這件的、找不到）。
/// 這兩句只有收尾那格（`engine/program/workspace/cleanup.rs`）能用來開頭。新的紀錄看 `Why::Broken.doubt`，不看字；
/// 字還是不能改：沒有 `doubt` 的舊紀錄只剩這兩句可認（`old_merge_doubt`），改了，停在那裡的舊工作會認不出來。
pub const NOT_MERGED: &str = "GitHub 上還沒合併";
/// 收尾那格停下的原因開頭：問不到 GitHub，不知道合了沒。
pub const MERGE_UNSEEN: &str = "問不到 GitHub 合併了沒";

/// 收尾那格停下時，GitHub 是怎麼說的。寫法跟著 `Why::Broken.doubt` 存進資料檔（`tests/state_format.rs` 釘著）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeDoubt {
    /// 明白說沒合併。
    NotMerged,
    /// 問不到、對不出是哪張。
    Unseen,
}

/// 停下的原因是不是「紀錄寫合併了，GitHub 不這樣說」。給不給〔跳過〕（`can_skip`）、剩事擋不擋放棄（`store/apply.rs` 的
/// `write`）、畫面寫不寫「已經合併」（`web/data/job.rs`）都問這一支，不各自比字。
pub fn merge_doubt(status: &Status) -> Option<MergeDoubt> {
    let Status::WaitingYou {
        why: Why::Broken { reason, doubt },
        ..
    } = status
    else {
        return None;
    };
    doubt.or_else(|| old_merge_doubt(reason))
}

/// 還沒有 `doubt` 那一欄時存下的紀錄只有文字，認原因開頭那兩句。只給舊紀錄用，新的停法一律帶種類。
fn old_merge_doubt(reason: &str) -> Option<MergeDoubt> {
    if reason.starts_with(NOT_MERGED) {
        Some(MergeDoubt::NotMerged)
    } else if reason.starts_with(MERGE_UNSEEN) {
        Some(MergeDoubt::Unseen)
    } else {
        None
    }
}

/// 停下的那一格能不能跳過往下走，四樣都要成立：停在 AI 或程式格子；程式已經合併（`passed_one_way`，停在合併那格不算；
/// 收尾問過 GitHub 說沒合的也不算）；
/// 後面還有收尾那關，跳過留下的那件剩事才有地方處理。後面有看結論那關的不給跳：寫結論那格跳過了就沒有東西可看。
/// 網頁畫不畫〔跳過〕、`decide` 收不收都問這裡。
pub fn can_skip(table: &Table, job: &Job) -> bool {
    let Status::WaitingYou {
        step,
        why: Why::Failed { .. } | Why::Broken { .. },
        ..
    } = job.status
    else {
        return false;
    };
    // 走過合併那格、GitHub 卻說沒合：跳過會把沒合併的收成做完。拿掉 tests/decide_scenarios.rs 會紅。
    if merge_doubt(&job.status) == Some(MergeDoubt::NotMerged) {
        return false;
    }
    let works = |s: &Step| matches!(s.body, Body::Ai { .. } | Body::Program { .. });
    let wraps = |k| ask_at(table, k) == Some(WRAP_UP);
    let shows_conclusion = |k| ask_at(table, k) == Some(CONCLUSION);
    table.steps.get(step).is_some_and(works)
        && crate::switch::passed_one_way(job, table).is_some()
        && (step + 1..table.steps.len()).any(wraps)
        && !(step + 1..table.steps.len()).any(shows_conclusion)
}

/// 停在第 `s` 格時，前面（含 `s`）最後一格寫程式的格子：標 `keeps_changes`、緊接的下一格是不帶 `when` 的取回。
/// 沒有這種格子（討論、量測），或它在 `s` 後面（還沒開始寫）是 `None`。交還（`hand_back`）與資料檔那層判能不能拿都問它。
pub fn code_step(table: &Table, s: usize) -> Option<usize> {
    let collects = |i: usize| {
        table.steps.get(i).is_some_and(|st| {
            st.when.is_empty()
                && matches!(&st.body, Body::Program { action, .. } if action == crate::table::COLLECT_CHANGES)
        })
    };
    (0..=s).rev().find(|&i| {
        matches!(
            table.steps.get(i).map(|st| &st.body),
            Some(Body::Ai {
                keeps_changes: true,
                ..
            })
        ) && collects(i + 1)
    })
}

/// 走一步時的草稿。中途拒絕就整份丟掉，所以拒絕時工作一定沒動。
struct Walk<'a> {
    table: &'a Table,
    job: Job,
    notes: Vec<Note>,
    effects: Vec<Effect>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde 的 skip_serializing_if 一定傳參考"
)]
fn is_false(b: &bool) -> bool {
    !b
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde 的 skip_serializing_if 一定傳參考"
)]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn broken(detail: String) -> Refusal {
    Refusal::TableBroken { detail }
}

impl<'a> Walk<'a> {
    #[expect(
        clippy::too_many_lines,
        reason = "「現在的狀態 × 發生的事」一條一段，全在這裡才看得出哪些組合不收"
    )]
    fn apply(&mut self, event: &Event) -> Result<(), Refusal> {
        use Status as S;
        if matches!(self.job.status, S::Done | S::Cancelled) {
            return Err(Refusal::Finished);
        }
        // 「亂序、重複、過期的回報進不來」靠這一段：帶編號的事，編號要跟現在的一樣。
        // 放在套用事件的同一個函式裡，拿掉它 `decide_scenarios.rs` 編號那一組會紅。
        // 叫起來看的那次執行另外算：狀態一直是等子工作，編號記在 `wake.run`。
        if let Some(run) = self.job.wake.run.filter(|r| event.run() == Some(*r)) {
            return self.wake_ended(run, event);
        }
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
            (S::Pending, Event::AfterCancelled { count }) if *count > 0 => self.stop(
                0,
                Why::AfterCancelled {
                    count: *count,
                    was: None,
                },
            )?,
            // 做到一半放著等別件，那件被取消：停在原本那一格。
            (S::Halted { step }, Event::AfterCancelled { count }) if *count > 0 => self.stop(
                step,
                Why::AfterCancelled {
                    count: *count,
                    was: Some(Was::Halted),
                },
            )?,
            (S::Ready { step }, Event::AfterCancelled { count }) if *count > 0 => self.stop(
                step,
                Why::AfterCancelled {
                    count: *count,
                    was: Some(Was::Ready),
                },
            )?,
            (S::Ready { step }, Event::Next) => self.next(step)?,
            (
                S::Running { step, run },
                Event::Passed {
                    facts,
                    children,
                    report,
                    ..
                },
            ) => {
                self.job.lost.remove(&step);
                self.passed(step, run, facts, children, report)?;
            }
            (S::Running { step, .. }, Event::Failed { reason, .. }) => {
                self.job.lost.remove(&step);
                self.failed(step, reason)?;
            }
            (S::Running { step, run }, Event::Conflicted { reason, .. }) => {
                self.job.lost.remove(&step);
                self.conflicted(step, run, reason)?;
            }
            (
                // 開著的格子不收沒做完：它沒有清單可以重開，收下就只剩放棄。
                S::Running { step, run }
                | S::WaitingChildren {
                    step,
                    run,
                    open: false,
                },
                Event::Broken { reason, .. },
            ) => {
                self.job.lost.remove(&step);
                self.broken(step, run, reason.clone(), None)?;
            }
            (
                S::Running { step, run }
                | S::WaitingChildren {
                    step,
                    run,
                    open: false,
                },
                Event::Unmerged { reason, doubt, .. },
            ) => {
                self.job.lost.remove(&step);
                self.broken(step, run, reason.clone(), Some(*doubt))?;
            }
            (S::Running { step, run }, Event::Lost { .. }) => self.lost(step, run)?,
            // 撞額度：換編號重做，不碰 `lost`（不歸零也不加）、不碰退回次數。等帳號放開才真的叫 AI，那是派工那層的事。
            (S::Running { step, run }, Event::QuotaHit { .. }) => {
                self.notes.push(Note::QuotaHit { step, run });
                self.rerun(step)?;
            }
            (S::Running { step, run }, Event::Stalled { found, .. }) => {
                self.stalled(step, run, found)?;
            }
            // 問了題：那次執行結束，狀態不變（照樣算在跑），等題目答完。
            (S::Running { step, run }, Event::Asked { count, .. }) => {
                self.notes.push(Note::Asked {
                    step,
                    run,
                    count: *count,
                });
            }
            // 題全答完：同一次進格換編號接著做（對話名字照舊，所以接回同一段對話）；不見次數歸零、不算退回。
            (S::Running { step, run }, Event::Answered { .. }) => {
                self.job.lost.remove(&step);
                self.notes.push(Note::Answered { step, run });
                self.rerun(step)?;
            }
            (
                S::WaitingChildren {
                    step,
                    run,
                    open: false,
                },
                Event::ChildrenDone { cancelled, .. },
            ) => {
                if *cancelled == 0 {
                    self.notes.push(Note::Passed { step, run });
                    self.after(step);
                } else {
                    let count = *cancelled;
                    self.stop(step, Why::ChildCancelled { count })?;
                }
            }
            // 開著的格子只有核准才往下；底下還有沒結束的由資料檔那層擋（`foreman` 的 `store/apply.rs`）。
            (
                S::WaitingChildren {
                    step, open: true, ..
                },
                Event::Approve { .. },
            ) => {
                self.stop_wake(step);
                self.job.lost.remove(&step);
                self.notes.push(Note::Approved { step });
                self.after(step);
            }
            (
                S::WaitingChildren {
                    step, open: true, ..
                },
                Event::Wake { why },
            ) => self.wake(step, why)?,
            // 移出本週：底下的工作、狀態都不動，只叫停正在看的那個。
            (
                S::WaitingChildren {
                    step, open: true, ..
                },
                Event::Halt,
            ) => {
                let Some(run) = self.stop_wake(step) else {
                    return Err(Refusal::NotNow);
                };
                self.job.lost.remove(&step);
                self.notes.push(Note::Halted { step, run });
            }
            (
                S::WaitingYou {
                    step,
                    why: Why::Gate | Why::WrapUp | Why::ChildCancelled { .. },
                    ..
                },
                Event::Approve { .. },
            ) => {
                match self.gate_ask(step) {
                    Some(OUTSIDE) => return Err(Refusal::NotNow),
                    Some(OVER_SIZE) => {
                        self.bump(step)?;
                    }
                    // 記下看過的是哪一份：內容沒再變就不再問，推之前那道也比它。
                    Some(CI_FILES) => self.job.looked = self.ci_files().to_string(),
                    _ => {}
                }
                self.notes.push(Note::Approved { step });
                self.lock(step, true)?;
                self.after(step);
            }
            // 核准＝現在就從停的那一格開始（還沒開始的是第 0 格），不走 `after`：那一格還沒做完。
            (
                S::WaitingYou {
                    step,
                    why: Why::AfterCancelled { was, .. },
                    ..
                },
                Event::Approve { .. },
            ) => {
                self.notes.push(Note::Approved { step });
                self.notes.push(Note::Started);
                match was {
                    Some(Was::Halted) => self.rerun(step)?,
                    Some(Was::Ready) | None => self.job.status = S::Ready { step },
                }
            }
            (
                S::WaitingYou {
                    step,
                    why: Why::Gate,
                    ..
                },
                Event::Reject { note, .. },
            ) => {
                if matches!(self.gate_ask(step), Some(OUTSIDE | OVER_SIZE)) {
                    return Err(Refusal::NotNow);
                }
                self.reject(step, note)?
            }
            (
                S::WaitingYou {
                    step,
                    why: Why::Gate,
                    ..
                },
                Event::AutoReturn {
                    why, head, said, ..
                },
            ) if self.gate_ask(step) == Some(crate::table::MERGE) => {
                self.auto_return(step, AutoFrom::Gate, *why, head, *said)?;
            }
            (
                S::WaitingYou {
                    step,
                    why: Why::Broken { .. },
                    ..
                },
                Event::AutoReturn {
                    why, head, said, ..
                },
            ) => self.auto_return(step, AutoFrom::Running, *why, head, *said)?,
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
                    why: Why::Broken { reason, .. },
                    ..
                },
                Event::Retry { .. },
            ) => self.retry_broken(step, reason)?,
            (
                S::WaitingYou {
                    step,
                    why: why @ (Why::Failed { .. } | Why::Broken { .. }),
                    ..
                },
                Event::Recover { how, .. },
            ) => self.recover(step, why, how)?,
            (
                S::WaitingYou {
                    step,
                    why: Why::Broken { .. },
                    ..
                },
                Event::SendBack { note, .. },
            ) => self.send_back(step, note)?,
            // 合併之後的格子做不完：記一筆跳過往下走。留一件剩事由資料檔那層同一筆寫。
            (
                S::WaitingYou {
                    step,
                    why: Why::Failed { .. } | Why::Broken { .. },
                    ..
                },
                Event::SkipAfterMerge { .. },
            ) if can_skip(self.table, &self.job) => {
                self.job.lost.remove(&step);
                // 上一輪交過的子工作清單不留：後面開子工作那格會照它再開一次。
                self.job.lists.remove(&step);
                self.skip(step, Skip::ByYou);
            }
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
            // 收尾關卡停在合併之後，`hand_back` 的合併過那道也擋得到；這裡先排除，免得它跟關卡核准混在一起。
            (
                S::Halted { step } | S::Ready { step } | S::WaitingYou { step, .. },
                Event::HandBack { collected },
            ) if !matches!(
                self.job.status,
                S::WaitingYou {
                    why: Why::WrapUp,
                    ..
                }
            ) =>
            {
                self.hand_back(step, *collected)?;
            }
            // 改選：在跑的叫停（那次執行由資料檔那層收成 halted），回到問那題的那一格。
            (S::Running { step, run }, Event::Redo { to, note }) => {
                self.redo(step, *to, note)?;
                self.effects.push(Effect::Stop { step, run });
            }
            (
                S::Ready { step }
                | S::WaitingYou {
                    step,
                    why: Why::Gate | Why::Failed { .. } | Why::Broken { .. },
                    ..
                },
                Event::Redo { to, note },
            ) => self.redo(step, *to, note)?,
            (_, Event::SetCriteria { items, why }) => self.set_criteria(items, why)?,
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

    /// 叫 AI 起來看。同一時間只看一次靠這裡：正在看的時候不收，發生的事留給下一次。
    /// 拿掉那個檢查 `decide_scenarios.rs` 的 `wake_only_one_at_a_time` 會紅。
    fn wake(&mut self, s: usize, why: &[WakeWhy]) -> Result<(), Refusal> {
        let asks = matches!(&self.step(s)?.body, Body::Children { wake: Some(_), .. });
        if !asks || why.is_empty() || self.job.wake.run.is_some() {
            return Err(Refusal::NotNow);
        }
        if self.job.wake.has_news(why) {
            self.job.wake.fails = 0;
        }
        let mut tried = self.job.wake.seen.clone();
        tried.all_done = false;
        for w in why {
            match w {
                WakeWhy::Ended { job } => {
                    tried.ended.insert(*job);
                }
                WakeWhy::Said { upto } => tried.said = tried.said.max(*upto),
                WakeWhy::AllDone => tried.all_done = true,
                WakeWhy::Stuck { job, run } => {
                    tried.stuck.insert(*job, *run);
                }
                WakeWhy::Due { at } => tried.due = Some(*at),
                WakeWhy::AddAgain { .. } => {}
            }
        }
        let entry = self.bump(s)?;
        let run = self.issue()?;
        let wake = &mut self.job.wake;
        (wake.run, wake.entry, wake.tried) = (Some(run), entry, tried);
        wake.why = why.to_vec();
        self.job.lost.remove(&s);
        self.notes.push(Note::WakeStarted {
            step: s,
            run,
            entry,
            why: why.to_vec(),
        });
        self.effects.push(Effect::Run {
            step: s,
            run,
            entry,
        });
        Ok(())
    }

    /// 正在看的那次執行 `run` 發生的事。狀態一律不動：看不成不能讓底下的工作停下，也不停下等你。
    fn wake_ended(&mut self, run: u64, event: &Event) -> Result<(), Refusal> {
        let Status::WaitingChildren { step, .. } = self.job.status else {
            return Err(broken("有正在看的執行，卻不是停在等子工作".to_string()));
        };
        match event {
            Event::WakeDone {
                seen,
                judged,
                memo,
                cut,
                next_at,
                next_bad,
                ..
            } => {
                self.job.lost.remove(&step);
                self.job.wake = Wake {
                    seen: seen.clone(),
                    next_at: *next_at,
                    ..Wake::default()
                };
                self.notes.push(Note::WakeDone {
                    step,
                    run,
                    judged: judged.clone(),
                    memo: memo.clone(),
                    cut: *cut,
                    next_at: *next_at,
                    next_bad: next_bad.clone(),
                });
            }
            Event::Failed { reason, .. }
            | Event::Broken { reason, .. }
            | Event::Unmerged { reason, .. }
            | Event::Conflicted { reason, .. } => {
                self.stop_wake(step);
                self.wake_failed(step, run, reason.clone());
            }
            Event::Asked { .. } => {
                self.stop_wake(step);
                self.wake_failed(step, run, "AI 停下來問問題，這一步不收問題".to_string());
            }
            Event::QuotaHit { .. } => {
                self.notes.push(Note::QuotaHit { step, run });
                self.wake_again(step)?;
            }
            // 送這件事的一方已經確認工人停了，不發叫停（見檔頭）。
            Event::Lost { .. } => {
                let nth = self.job.lost.get(&step).copied().unwrap_or(0) + 1;
                self.job.lost.insert(step, nth);
                self.notes.push(Note::WorkerLost {
                    step,
                    run,
                    nth,
                    max: MAX_LOST,
                });
                if nth <= MAX_LOST {
                    return self.wake_again(step);
                }
                self.job.wake.run = None;
                let reason = format!("跑這一格的工人連續不見 {nth} 次（最多重派 {MAX_LOST} 次）");
                self.wake_failed(step, run, reason);
            }
            _ => return Err(Refusal::NotNow),
        }
        Ok(())
    }

    fn wake_failed(&mut self, step: usize, run: u64, reason: String) {
        self.job.lost.remove(&step);
        self.job.wake.fails = self.job.wake.fails.saturating_add(1);
        let nth = self.job.wake.fails;
        self.notes.push(Note::WakeFailed {
            step,
            run,
            nth,
            reason,
        });
    }

    /// 同一次叫醒換編號接著看。
    fn wake_again(&mut self, step: usize) -> Result<(), Refusal> {
        let run = self.issue()?;
        let entry = self.job.wake.entry;
        self.job.wake.run = Some(run);
        self.notes.push(Note::WakeResumed { step, run, entry });
        self.effects.push(Effect::Run { step, run, entry });
        Ok(())
    }

    /// 叫停正在看的那個、清掉編號，回那個編號；沒有在看就什麼都不做。
    fn stop_wake(&mut self, step: usize) -> Option<u64> {
        let run = self.job.wake.run.take()?;
        self.effects.push(Effect::Stop { step, run });
        Some(run)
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

    /// 第 `s` 格關卡標的 `ask`；不是關卡、沒標是 `None`。
    fn gate_ask(&self, s: usize) -> Option<&'a str> {
        crate::needs_you::ask_at(self.table, s)
    }

    /// 這件現在改到 `.github/` 的那份指紋；沒有值、不是字串都當空的。
    fn ci_files(&self) -> &str {
        match self.job.facts.get(CI_FILES) {
            Some(Value::Str(s)) => s,
            _ => "",
        }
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
    fn broken(
        &mut self,
        step: usize,
        old_run: u64,
        reason: String,
        doubt: Option<MergeDoubt>,
    ) -> Result<(), Refusal> {
        self.stop(step, Why::Broken { reason, doubt })?;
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
                    // 核准過的條件變了：會跳過的關卡也要停下給人看。
                    // 拿掉 `tests/criteria_again.rs` 風險低那兩列會紅。
                    // 標了要使用者本人看計畫的，核准計畫那一關也一樣：換過步驟表、之後才補的資料都可能讓條件不成立。
                    // 拿掉 `foreman` 的 `tests/store_look.rs`「換表」那支會紅。
                    if replaces_locked(self.table, &self.job, s) || self.held_here(s) {
                        self.bump(s)?;
                        return self.stop(s, Why::Gate);
                    }
                    // 鎖的關卡被跳過也照表鎖住：鎖防的是之後 AI 放寬，跟有沒有人看過無關。
                    self.lock(s, false)?;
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
            Body::Gate { ask, .. } if ask.as_deref() == Some(OVER_SIZE) => {
                // 只問一次：這一關的進格次數是核准時才加的，大於 0 就是你選過「照樣做完」（見檔頭）。
                if self.job.entries.get(&s).copied().unwrap_or(0) > 0 {
                    self.skip(s, Skip::ApprovedBefore);
                } else {
                    self.stop(s, Why::Gate)?;
                }
            }
            Body::Gate { ask, .. } if ask.as_deref() == Some(CI_FILES) => {
                let now = self.ci_files();
                if now.is_empty() || now == self.job.looked {
                    let seen = !now.is_empty();
                    self.skip(s, Skip::CiFiles { seen });
                } else {
                    self.bump(s)?;
                    self.stop(s, Why::Gate)?;
                }
            }
            Body::Gate { ask, .. } => {
                self.bump(s)?;
                let wrap = ask.as_deref() == Some(WRAP_UP);
                self.stop(s, if wrap { Why::WrapUp } else { Why::Gate })?;
            }
            // 開著的：不看清單、不發開子工作，停在這裡等人加。
            Body::Children { open: true, .. } => {
                let entry = self.bump(s)?;
                let run = self.issue()?;
                self.notes.push(Note::Entered {
                    step: s,
                    run,
                    entry,
                });
                self.job.status = Status::WaitingChildren {
                    step: s,
                    run,
                    open: true,
                };
            }
            Body::Children { from, .. } => {
                let from = self.list_from(s, from.as_deref())?;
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

    /// 照清單開的格子，清單取自第幾格。
    fn list_from(&self, s: usize, from: Option<&str>) -> Result<usize, Refusal> {
        match from {
            Some(from) => self.index(from),
            None => Err(broken(format!("第 {s} 格是開著的子工作格，沒有清單"))),
        }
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
        self.job.status = Status::WaitingChildren {
            step,
            run,
            open: false,
        };
        Ok(())
    }

    fn passed(
        &mut self,
        s: usize,
        run: u64,
        facts: &BTreeMap<String, Value>,
        children: &Option<Vec<ChildSpec>>,
        report: &Report,
    ) -> Result<(), Refusal> {
        // 交回的東西跟表對不上，一樣都不收、算沒做完（AI 說的話一律不當真）。
        let wrong = match self.mismatch(s, facts, children)? {
            Some(reason) => Some(reason),
            None => self.report_mismatch(s, report)?,
        };
        if let Some(reason) = wrong {
            self.broken(s, run, reason, None)?;
            return Ok(());
        }
        // 逐條結果（只有檢查格、而且有鎖住的條件才看）：沒全達到就不算過，見 `judge`。
        // 同一格也交剩下的事的照樣過：程式已經合併，停住也退不回去，沒達到的由 AI 列成一件剩事。判定留在歷史。
        let hands_over = self.step(s)?.gives_leftovers();
        if let Some(fail) = self.judge(s, run, report)?.filter(|_| !hands_over) {
            return match fail {
                Verdict::NotMet => self.failed(s, &fail_reason(self, report)),
                Verdict::CantTell | Verdict::Met => {
                    let reason = fail_reason(self, report);
                    self.stop(s, Why::Failed { reason })
                }
            };
        }
        for (name, v) in facts {
            self.job.facts.insert(name.clone(), v.clone());
        }
        // 沒有格子要用的清單不存：AI 順手多填的（`mismatch` 放過的那種）。
        if let Some(list) = children
            && self.feeds_children(s)?
        {
            self.job.lists.insert(s, list.clone());
        }
        if let Some(items) = &report.criteria {
            let after_lock = self.job.criteria.locked.is_some();
            self.notes.push(Note::CriteriaGiven {
                step: s,
                run,
                count: items.len(),
                after_lock,
            });
            self.keep_draft(trimmed(items));
        }
        // 等檢查（或合併）那格回答的「只差檢查有沒有過」。等的時候條件被改了就對不上：不記、照過，不拿新條件配舊的判定。
        if self.answers_checks(s)?
            && let (Some(j), Some(l)) = (&report.judged, &self.job.criteria.locked)
            && j.version == l.version
            && j.checks.len() == l.items.len()
        {
            self.notes.push(judged_note(s, run, j, 0));
        }
        self.notes.push(Note::Passed { step: s, run });
        self.after(s);
        Ok(())
    }

    /// 這一格的完成條件標記（交、判）；不是 AI 格子都是 false。
    fn marks(&self, s: usize) -> Result<(bool, bool), Refusal> {
        Ok(match &self.step(s)?.body {
            Body::Ai {
                gives_criteria,
                checks_criteria,
                ..
            } => (*gives_criteria, *checks_criteria),
            _ => (false, false),
        })
    }

    /// 第 `s` 格是不是由程式回答只差檢查結果那幾條的格子：等檢查那格，與合併那格（等檢查先放行、合併前才在這台跑測試的，
    /// 合了之後由它回答）。程式格子只有這兩種交逐條結果；不收合併那格的話，PR 已經合了，工作卻卡在合併。
    fn answers_checks(&self, s: usize) -> Result<bool, Refusal> {
        Ok(matches!(&self.step(s)?.body, Body::Program { action, .. }
            if action == WAIT_CI || action == MERGE))
    }

    /// 交的條件與逐條結果哪裡跟表、跟鎖住的條件對不上；對得上回 `None`。
    fn report_mismatch(&self, s: usize, report: &Report) -> Result<Option<String>, Refusal> {
        let (gives, checks) = self.marks(s)?;
        match (&report.criteria, gives) {
            (None, true) => return Ok(Some("該交完成條件卻沒交".to_string())),
            (Some(_), false) => {
                return Ok(Some("交了完成條件，表裡這一格不是交條件的格子".to_string()));
            }
            (Some(items), true) => {
                if let Some(why) = criteria::problem(items) {
                    return Ok(Some(why));
                }
            }
            (None, false) => {}
        }
        if self.answers_checks(s)? {
            return Ok(None);
        }
        let locked = self.job.criteria.locked.as_ref();
        match (&report.judged, checks, locked) {
            (Some(_), false, _) => Ok(Some("交了逐條結果，表裡這一格不是逐條判的格子".to_string())),
            // 還沒鎖：沒有條件可判，不看逐條結果。
            (_, true, None) | (None, false, _) => Ok(None),
            (None, true, Some(l)) => Ok(Some(format!(
                "該照完成條件第 {} 版逐條判，卻沒交逐條結果",
                l.version
            ))),
            (Some(j), true, Some(l)) if j.version != l.version => Ok(Some(format!(
                "逐條結果是照完成條件第 {} 版判的，現在是第 {} 版（判到一半條件被改了），按再試照新版重判",
                j.version, l.version
            ))),
            (Some(j), true, Some(l)) if j.checks.len() != l.items.len() => Ok(Some(format!(
                "逐條結果有 {} 條，完成條件第 {} 版有 {} 條",
                j.checks.len(),
                l.version,
                l.items.len()
            ))),
            (Some(_), true, Some(_)) => Ok(None),
        }
    }

    /// 檢查格的逐條結果：記一筆 `Judged`，回最嚴重的那種（有沒達到回 `NotMet`、只有看不出來回 `CantTell`）；
    /// 全達到、看不出來的全都由等檢查那格回答（檔頭「完成條件」那條）、或這一格不用判回 `None`。`report_mismatch` 已經確認版本與條數對得上。
    fn judge(&mut self, s: usize, run: u64, report: &Report) -> Result<Option<Verdict>, Refusal> {
        let (_, checks) = self.marks(s)?;
        let (true, Some(j), Some(_)) = (checks, &report.judged, &self.job.criteria.locked) else {
            return Ok(None);
        };
        let has = |v: Verdict| j.checks.iter().any(|c| c.verdict == v);
        let marked = (j.checks.iter())
            .filter(|c| c.verdict == Verdict::CantTell)
            .all(|c| c.by_checks.is_some());
        let (fail, by_checks) = if has(Verdict::NotMet) {
            (Some(Verdict::NotMet), 0)
        } else if !has(Verdict::CantTell) {
            (None, 0)
        } else if marked && ci_answers(self.table, s) {
            (None, count(j, Verdict::CantTell))
        } else {
            (Some(Verdict::CantTell), 0)
        };
        self.notes.push(judged_note(s, run, j, by_checks));
        Ok(fail)
    }

    /// 第 `s` 格是核准計畫，而這件標了要使用者本人看。
    fn held_here(&self, s: usize) -> bool {
        self.job.plan_held
            && gate_ask(ask_at(self.table, s)) == GateAsk::Kind(GateKind::ApprovePlan)
    }

    /// 鎖的關卡核准或被跳過時鎖住完成條件。已經鎖了：草稿不同就換成下一版（要有人核准）、一樣就只清掉草稿；
    /// 沒有草稿記一筆 `NoCriteria`。不是鎖的關卡什麼都不做。
    fn lock(&mut self, s: usize, approved: bool) -> Result<(), Refusal> {
        if !locks_criteria(self.table, s) {
            return Ok(());
        }
        let version = match &self.job.criteria.locked {
            None => 1,
            Some(_) if !replaces_locked(self.table, &self.job, s) => {
                // 這條規則之前留下、內容一樣的草稿。
                self.job.criteria.draft = None;
                return Ok(());
            }
            // `next` 已經先停下了，走到這裡是程式寫錯。
            Some(_) if !approved => {
                return Err(broken("換掉鎖住的完成條件要有人核准".to_string()));
            }
            Some(old) => next_version(old)?,
        };
        let Some(items) = self.job.criteria.draft.take() else {
            self.notes.push(Note::NoCriteria { step: s });
            return Ok(());
        };
        self.notes.push(Note::CriteriaLocked {
            step: s,
            version,
            items: items.clone(),
            approved,
        });
        self.job.criteria.locked = Some(Locked { version, items });
        Ok(())
    }

    /// 人改完成條件：有理由、條目合限制、跟現在不一樣（鎖了跟鎖的那一版比，還沒鎖跟草稿比）。
    /// 已經鎖了：版本加一，狀態不動。還沒鎖：只在停在會鎖條件的關卡、有草稿時改草稿（`edit_draft`），
    /// 按核准時鎖成你改的這份；其他時候不收（還沒有畫面看得到草稿，改了也不知道核准的是哪份）。
    /// 鎖了、但停在按核准會換掉它的關卡（`replacing`）：畫面給你看的是草稿，改的也是草稿。
    fn set_criteria(&mut self, items: &[String], why: &str) -> Result<(), Refusal> {
        let bad = |detail: String| Err(Refusal::BadCriteria { detail });
        if why.trim_matches(criteria::BLANK).is_empty() {
            return bad("要附理由".to_string());
        }
        if let Some(detail) = criteria::problem(items) {
            return bad(detail);
        }
        let items = trimmed(items);
        let why = why.trim_matches(criteria::BLANK).to_string();
        if replacing(self.table, &self.job) {
            return self.edit_draft(items, why);
        }
        let Some(old) = &self.job.criteria.locked else {
            return self.edit_draft(items, why);
        };
        if items == old.items {
            return bad(format!("跟現在的第 {} 版一字不差", old.version));
        }
        let version = next_version(old)?;
        self.notes.push(Note::CriteriaChanged {
            version,
            items: items.clone(),
            why,
        });
        self.job.criteria.locked = Some(Locked { version, items });
        Ok(())
    }

    /// 記下草稿，草稿只從這裡寫。跟鎖住的一樣就不留：留著的話，之後有人改了鎖住的那版，
    /// 這份舊草稿會被當成「變了」，按核准就把他改的換回去。
    fn keep_draft(&mut self, items: Vec<String>) {
        let locked = self.job.criteria.locked.as_ref();
        let same = locked.is_some_and(|l| criteria::same_items(&l.items, &items));
        self.job.criteria.draft = (!same).then_some(items);
    }

    /// 改草稿：停在會鎖條件的關卡（`locks_criteria`）、有草稿才收；跟草稿一字不差不收。鎖住的那版不動。
    fn edit_draft(&mut self, items: Vec<String>, why: String) -> Result<(), Refusal> {
        let Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } = self.job.status
        else {
            return Err(Refusal::NotNow);
        };
        let Some(draft) = &self.job.criteria.draft else {
            return Err(Refusal::NotNow);
        };
        if !locks_criteria(self.table, step) {
            return Err(Refusal::NotNow);
        }
        if items == *draft {
            return Err(Refusal::BadCriteria {
                detail: "跟現在的草稿一字不差".to_string(),
            });
        }
        self.notes.push(Note::CriteriaDraftEdited {
            items: items.clone(),
            why,
        });
        self.keep_draft(items);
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
        Ok(match (self.feeds_children(s)?, children) {
            (true, None) => Some("該交子工作清單卻沒交".to_string()),
            // AI 偶爾順手多填，不看就好（`passed` 也不存）；程式格子多交是我們自己寫錯，照舊停下。
            (false, Some(_)) if matches!(step.body, Body::Program { .. }) => {
                Some("交了子工作清單，表裡沒有格子要用它".to_string())
            }
            _ => None,
        })
    }

    /// 表裡有沒有開子工作的格子要用第 `s` 格交的清單。
    fn feeds_children(&self, s: usize) -> Result<bool, Refusal> {
        let id = &self.step(s)?.id;
        Ok(self
            .table
            .steps
            .iter()
            .any(|st| matches!(&st.body, Body::Children { from: Some(from), .. } if from == id)))
    }

    fn failed(&mut self, s: usize, reason: &str) -> Result<(), Refusal> {
        let on_fail = match &self.step(s)?.body {
            Body::Ai { on_fail, .. } | Body::Program { on_fail, .. } => on_fail.as_ref(),
            Body::Gate { .. } | Body::Children { .. } => {
                return Err(broken(format!("第 {s} 格不是 AI 或程式格子，不會回報結果")));
            }
        };
        let on_fail = on_fail.cloned();
        if !self.go_back(s, on_fail.as_ref(), reason, Counter::Backs)? {
            let reason = reason.to_string();
            self.stop(s, Why::Failed { reason })?;
        }
        Ok(())
    }

    /// 跟主分支衝突：照 `on_conflict` 退回；沒寫或次數用完照沒做完停下（你按再試重跑同一格，見 `retry_broken`）。
    fn conflicted(&mut self, s: usize, run: u64, reason: &str) -> Result<(), Refusal> {
        let (on_conflict, again) = match &self.step(s)?.body {
            // 表上寫了不過時退回哪裡的格子，畫面上那顆按鈕叫〔放行重跑〕（`table::send_back_to`、`web/js/views.js`）。
            Body::Program {
                on_conflict,
                on_fail: Some(_),
                ..
            } => (on_conflict.clone(), "放行重跑"),
            Body::Program { on_conflict, .. } => (on_conflict.clone(), "重試"),
            _ => (None, "重試"),
        };
        if self.go_back(s, on_conflict.as_ref(), reason, Counter::Conflicts)? {
            return Ok(());
        }
        let why = match &on_conflict {
            Some(b) => format!(
                "這一格已經把衝突退回給 AI {n} 次（步驟表的上限）：按〔{again}〕再交給 AI {n} 次，或自己在 GitHub 上解掉推上去後按〔{again}〕",
                n = b.max
            ),
            None => {
                format!("步驟表沒寫衝突時退回哪裡：自己在 GitHub 上解掉推上去後按〔{again}〕")
            }
        };
        self.broken(s, run, format!("跟主分支衝突，{why}。{reason}"), None)
    }

    /// 退回 `b` 指的那一格，次數記在這一格名下（`which` 那一份）；還沒到 `max` 才退，回 true。沒寫或用完回 false。
    fn go_back(
        &mut self,
        s: usize,
        b: Option<&crate::table::BackTo>,
        reason: &str,
        which: Counter,
    ) -> Result<bool, Refusal> {
        let counts = match which {
            Counter::Backs => &self.job.backs,
            Counter::Conflicts => &self.job.conflicts,
        };
        let done = counts.get(&s).copied().unwrap_or(0);
        let Some(b) = b.filter(|b| done < b.max) else {
            return Ok(false);
        };
        let to = self.index(&b.back_to)?;
        let nth = done + 1;
        match which {
            Counter::Backs => self.job.backs.insert(s, nth),
            Counter::Conflicts => self.job.conflicts.insert(s, nth),
        };
        self.give_feedback(s, reason.to_string(), false);
        self.notes.push(Note::WentBack {
            step: s,
            to,
            nth,
            max: b.max,
            reason: reason.to_string(),
        });
        self.job.status = Status::Ready { step: to };
        Ok(true)
    }

    fn reject(&mut self, s: usize, note: &str) -> Result<(), Refusal> {
        let Body::Gate { reject_to, .. } = &self.step(s)?.body else {
            return Err(broken(format!("第 {s} 格不是關卡")));
        };
        match reject_to {
            Some(name) => {
                let t = self.index(name)?;
                self.give_feedback(s, note.to_string(), true);
                // 你出手後，從退回到的那一格到這個關卡之間，每一格的退回次數（含衝突的）都重新算。
                self.job.backs.retain(|k, _| !(t..=s).contains(k));
                self.job.conflicts.retain(|k, _| !(t..=s).contains(k));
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

    /// 程式自己退回（`Event::AutoReturn`）：停在合併關卡退到 `reject_to`，合併那格沒做完退到 `on_fail.back_to`（只收合併那格）。
    /// 退回次數（含衝突的）不動：「重審幾次不過就停」照樣算得到；原因交給退回到的那一格、不算你說的。
    fn auto_return(
        &mut self,
        s: usize,
        from: AutoFrom,
        why: AutoWhy,
        head: &str,
        said: Option<i64>,
    ) -> Result<(), Refusal> {
        let to = match (from, &self.step(s)?.body) {
            (
                AutoFrom::Gate,
                Body::Gate {
                    reject_to: Some(name),
                    ..
                },
            ) => self.index(name)?,
            (
                AutoFrom::Running,
                Body::Program {
                    action,
                    on_fail: Some(b),
                    ..
                },
            ) if action == crate::table::MERGE => self.index(&b.back_to)?,
            _ => return Err(Refusal::NotNow),
        };
        self.job.lost.remove(&s);
        self.give_feedback(s, why.reason().to_string(), false);
        self.notes.push(Note::AutoReturned {
            step: s,
            to,
            why,
            head: head.to_string(),
            said,
            from,
        });
        self.job.status = Status::Ready { step: to };
        Ok(())
    }

    /// 改選：從第 `s` 格回到第 `to` 格。「合併過就不准退回合併之前」擋在這裡，跟狀態改寫放同一個函式：
    /// 不管哪個入口送都擋得到（拿掉 `tests/decide_random.rs` 的改選斷言會紅）。
    /// 從回到的那一格到現在這一格的退回次數（含衝突的）重新算，跟關卡退回一樣。
    fn redo(&mut self, s: usize, to: usize, note: &str) -> Result<(), Refusal> {
        if to > s || to >= self.table.steps.len() {
            return Err(Refusal::NotNow);
        }
        if let Some(name) = crate::switch::passed_one_way(&self.job, self.table)
            && to <= self.index(name)?
        {
            return Err(Refusal::NotNow);
        }
        self.job.backs.retain(|k, _| !(to..=s).contains(k));
        self.job.conflicts.retain(|k, _| !(to..=s).contains(k));
        self.job.lost.remove(&s);
        self.give_feedback(to, note.to_string(), false);
        self.notes.push(Note::Redone { step: s, to });
        self.job.status = Status::Ready { step: to };
        Ok(())
    }

    fn retry_failed(&mut self, s: usize, reason: String) -> Result<(), Refusal> {
        let failed = Why::Failed {
            reason: reason.clone(),
        };
        let to = retry_to(self.table, s, &failed)?;
        // 你按再試，這一格的退回次數（含衝突的）、工人不見次數重新算。
        self.job.backs.remove(&s);
        self.job.conflicts.remove(&s);
        self.job.lost.remove(&s);
        self.give_feedback(s, reason, false);
        self.notes.push(Note::Retried { step: s, to });
        self.job.status = Status::Ready { step: to };
        Ok(())
    }

    /// 程式照查到的答案動手。AI 格子不過不收：跟重跑放在同一個函式，從哪個入口送都擋得住
    /// （拿掉 `tests/decide_scenarios.rs` 的 `recover_refuses_ai_failed` 會紅）。
    /// 跟你按的再試差在：不清退回次數與衝突次數（程式不給新的次數，再不過照原規矩停）、歷史記 `Recovered`。
    /// 工人不見次數照樣清掉，不然連續不見停下的那種一重跑就又停。停下的原因照樣帶給下一次的 AI。
    fn recover(&mut self, s: usize, why: Why, how: &Recover) -> Result<(), Refusal> {
        if let Recover::Fix { note } = how {
            return self.recover_fix(s, &why, note);
        }
        if crate::recover::ai_failed(&self.step(s)?.body, &why) {
            return Err(Refusal::NotNow);
        }
        let (Why::Failed { reason } | Why::Broken { reason, .. }) = why else {
            return Err(Refusal::NotNow);
        };
        match how {
            Recover::Fix { .. } => Err(Refusal::NotNow),
            Recover::Again => {
                if !self.job.entries.contains_key(&s) {
                    return Err(broken(format!("第 {s} 格沒進過，卻停在這一格")));
                }
                self.job.lost.remove(&s);
                self.give_feedback(s, reason, false);
                self.notes.push(Note::Recovered {
                    step: s,
                    to: s,
                    how: RecoverHow::Again,
                });
                // 沒做完：同一次進格換編號重做（同 `retry_broken`）；不過：從這一格重新判（同 `retry_failed` 退回原格）。
                if matches!(
                    self.job.status,
                    Status::WaitingYou {
                        why: Why::Broken { .. },
                        ..
                    }
                ) {
                    self.rerun(s)
                } else {
                    self.job.status = Status::Ready { step: s };
                    Ok(())
                }
            }
        }
    }

    /// 程式照查到「做事的 AI 改得了」帶著原因退回去修。退到哪一格自己叫 `recover::fix_to`，算不出來（沒人讀得到建議、
    /// 審查的 AI 沒寫退回處……）不收：跟退回這個動作在同一個函式，從哪個入口送都擋得住。
    /// 給 AI 的那段話先接原本的停下原因（跟你按〔重試〕時一樣：審查次數用完那次的問題只在這裡），再接查到的；記成不是你給的。
    /// 退回次數、衝突次數不加也不清（程式不給新的次數，再不過照原規矩停）；退到原格而且停在沒做完時同一次進格換編號重做。
    fn recover_fix(&mut self, s: usize, why: &Why, note: &str) -> Result<(), Refusal> {
        let to = crate::recover::fix_to(self.table, s, why).map_err(|_| Refusal::NotNow)?;
        let (Why::Failed { reason } | Why::Broken { reason, .. }) = why else {
            return Err(Refusal::NotNow);
        };
        if !self.job.entries.contains_key(&s) {
            return Err(broken(format!("第 {s} 格沒進過，卻停在這一格")));
        }
        self.job.lost.remove(&s);
        // 查到的縮兩格接在停下原因下面：題目裡每條退回原因前面是「- 」，縮排才看得出是同一條的補充。
        let note: Vec<String> = note.lines().map(|l| format!("  {l}")).collect();
        self.give_feedback(s, format!("{reason}\n{}", note.join("\n")), false);
        self.notes.push(Note::Recovered {
            step: s,
            to,
            how: RecoverHow::Fix,
        });
        if to == s && matches!(why, Why::Broken { .. }) {
            self.rerun(s)
        } else {
            self.job.status = Status::Ready { step: to };
            Ok(())
        }
    }

    /// 沒做完的程式格子送回去修：照表退到 `on_fail.back_to`，那句話給退回那格（跟關卡退回一樣算你給的），
    /// 不加退回次數（你看過才送的，不是這一格又不過一次）。
    fn send_back(&mut self, s: usize, note: &str) -> Result<(), Refusal> {
        let Body::Program {
            on_fail: Some(b), ..
        } = &self.step(s)?.body
        else {
            return Err(Refusal::NotNow);
        };
        let to = self.index(&b.back_to)?;
        self.job.lost.remove(&s);
        self.give_feedback(s, note.to_string(), true);
        self.notes.push(Note::Rejected {
            step: s,
            to: Some(to),
            note: note.to_string(),
        });
        self.job.status = Status::Ready { step: to };
        Ok(())
    }

    fn retry_broken(&mut self, s: usize, reason: String) -> Result<(), Refusal> {
        if !self.job.entries.contains_key(&s) {
            return Err(broken(format!("第 {s} 格沒進過，卻停在沒做完")));
        }
        // 你按再試，工人不見次數、衝突退回次數、卡住自動重做過重新算（衝突次數用完停在這裡的，再試＝再交給 AI 那麼多次）。
        self.job.lost.remove(&s);
        self.job.conflicts.remove(&s);
        self.job.stalled.remove(&s);
        self.give_feedback(s, reason, false);
        self.notes.push(Note::Retried { step: s, to: s });
        self.rerun(s)
    }

    /// 另一個 AI 判定卡住：這次進格還沒因為卡住重做過就叫停、帶著查到的重做，重做過就停下等你。判斷和動作放一起：
    /// 沒人看的格子（程式格子、紅隊練習）不收，拿掉 `decide_scenarios.rs` 卡住那組會紅。不碰 `lost`、`backs`、`conflicts`。
    fn stalled(&mut self, s: usize, old_run: u64, found: &str) -> Result<(), Refusal> {
        if !self.table.watched(s) {
            return Err(Refusal::NotNow);
        }
        let Some(entry) = self.job.entries.get(&s).copied() else {
            return Err(broken(format!("第 {s} 格沒進過，卻在跑")));
        };
        if self.job.stalled.get(&s) == Some(&entry) {
            let reason = format!("這次進這一格已經因為卡住重做過一次，又被判卡住。{found}");
            return self.broken(s, old_run, reason, None);
        }
        self.job.stalled.insert(s, entry);
        let reason = format!("上一次做這一步卡住了，被停掉重做。{found}");
        self.give_feedback(s, reason, false);
        self.notes.push(Note::Stalled {
            step: s,
            run: old_run,
        });
        self.effects.push(Effect::Stop {
            step: s,
            run: old_run,
        });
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
        self.stop(
            s,
            Why::Broken {
                reason,
                doubt: None,
            },
        )
    }

    /// 交還：停在第 `s` 格，從寫程式那格（`k`，標 `keeps_changes`、下一格是取回）或取回那格接著走。
    /// 第一次寫、還沒取回過（`s == k` 而且 `collected` 是否）：同一次進格換編號，AI 把剩下的做完；其他一律從取回那格走。
    /// `s < k`（還沒開始寫，或計畫退回重寫）與合併過的不收：放行的話交還會跳過核准計畫那關、或改到已經合進去的。
    /// 資料檔那層拿走時已經擋過一次，這裡是第二道；拿掉 `tests/decide_scenarios.rs` 的交還那組會紅。
    /// 從接著走的那格到 `s` 的退回次數、工人不見次數重新算（你出手過，同重試）。
    fn hand_back(&mut self, s: usize, collected: bool) -> Result<(), Refusal> {
        let Some(k) = code_step(self.table, s) else {
            return Err(Refusal::NotNow);
        };
        if crate::switch::passed_one_way(&self.job, self.table).is_some()
            || !self.job.entries.contains_key(&k)
        {
            return Err(Refusal::NotNow);
        }
        let again = s == k && !collected;
        let to = if again { k } else { k + 1 };
        for i in to.min(s)..=s.max(to) {
            self.job.backs.remove(&i);
            self.job.lost.remove(&i);
        }
        if again {
            self.rerun(k)
        } else {
            self.job.status = Status::Ready { step: to };
            Ok(())
        }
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
            Body::Children { from, .. } => {
                let from = self.list_from(s, from.as_deref())?;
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

/// 下一版的版號。
fn next_version(old: &Locked) -> Result<u32, Refusal> {
    (old.version.checked_add(1)).ok_or_else(|| broken("完成條件版本用完了".to_string()))
}

/// 在第 `step` 格按核准會不會換掉核准過的完成條件：那格是鎖條件的關卡、已經鎖了、草稿跟鎖住的不同。
/// 會換的一定要人親手核准：`next` 不跳過、`foreman` 的 `store/grant.rs` 不照授權代過，畫面與指令也照它顯示，都問這一支。
pub fn replaces_locked(table: &Table, job: &Job, step: usize) -> bool {
    let c = &job.criteria;
    locks_criteria(table, step)
        && matches!((&c.locked, &c.draft), (Some(l), Some(d)) if !criteria::same_items(&l.items, d))
}

/// 第 `step` 格是不是鎖條件的關卡。
pub fn locks_criteria(table: &Table, step: usize) -> bool {
    let body = table.steps.get(step).map(|s| &s.body);
    matches!(
        body,
        Some(Body::Gate {
            locks_criteria: true,
            ..
        })
    )
}

/// 現在就停在 `replaces_locked` 為真的那一關。
fn replacing(table: &Table, job: &Job) -> bool {
    matches!(job.status, Status::WaitingYou { step, why: Why::Gate, .. } if replaces_locked(table, job, step))
}

/// 現在該給人看的那份完成條件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownCriteria<'a> {
    /// 鎖住的版號；草稿是 0。
    pub version: u32,
    pub items: &'a [String],
    /// 按核准會換掉的那一版；平常是 `None`。
    pub replaces: Option<&'a Locked>,
}

impl<'a> ShownCriteria<'a> {
    /// 鎖住那版有、這份沒有的。
    pub fn gone(&self) -> Vec<&'a str> {
        let old = self.replaces.map_or(&[][..], |l| &l.items);
        (old.iter().filter(|i| !self.items.contains(i)))
            .map(String::as_str)
            .collect()
    }

    /// 這份裡第幾條（從 0 算）是鎖住那版沒有的。
    pub fn added(&self) -> Vec<usize> {
        let Some(old) = self.replaces else {
            return Vec::new();
        };
        (self.items.iter().enumerate())
            .filter(|(_, i)| !old.items.contains(i))
            .map(|(k, _)| k)
            .collect()
    }
}

/// 給人看哪一份：停在按核准會換條件的那一關給草稿；其他時候鎖住的優先，還沒鎖給草稿，都沒有是 `None`。
/// 表讀不回來時當成不會換。
pub fn shown_criteria<'a>(table: Option<&Table>, job: &'a Job) -> Option<ShownCriteria<'a>> {
    let c = &job.criteria;
    let replaces = (c.locked.as_ref()).filter(|_| table.is_some_and(|t| replacing(t, job)));
    let draft = |items: &'a Vec<String>| ShownCriteria {
        version: 0,
        items,
        replaces,
    };
    match &c.locked {
        Some(l) if replaces.is_none() => Some(ShownCriteria {
            version: l.version,
            items: &l.items,
            replaces,
        }),
        _ => c.draft.as_ref().map(draft),
    }
}

/// 每條拿掉頭尾空白再存：比對、顯示都不用再管頭尾。
fn trimmed(items: &[String]) -> Vec<String> {
    items
        .iter()
        .map(|i| i.trim_matches(criteria::BLANK).to_string())
        .collect()
}

/// 逐條結果裡判成 `v` 的有幾條。
fn count(j: &Judged, v: Verdict) -> u32 {
    let n = j.checks.iter().filter(|c| c.verdict == v).count();
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// 逐條判完記進歷史的那一筆；`by_checks` 是往下走、由程式查的有幾條。
fn judged_note(step: usize, run: u64, j: &Judged, by_checks: u32) -> Note {
    Note::Judged {
        step,
        run,
        version: j.version,
        met: count(j, Verdict::Met),
        not_met: count(j, Verdict::NotMet),
        cant_tell: count(j, Verdict::CantTell),
        by_checks,
    }
}

/// 逐條結果沒全達到時的原因：「沒達到 N 條（完成條件第 V 版）：」或「看不出來 N 條…」，接每條原文與證據。
fn fail_reason(w: &Walk, report: &Report) -> String {
    let (Some(j), Some(l)) = (&report.judged, &w.job.criteria.locked) else {
        return String::new();
    };
    let mut parts = Vec::new();
    for (want, head) in [(Verdict::NotMet, "沒達到"), (Verdict::CantTell, "看不出來")] {
        let hits: Vec<String> = j
            .checks
            .iter()
            .zip(&l.items)
            .enumerate()
            .filter(|(_, (c, _))| c.verdict == want)
            .map(|(k, (c, item))| format!("- 第 {} 條「{item}」：{}", k + 1, c.evidence))
            .collect();
        if !hits.is_empty() {
            parts.push(format!(
                "{head} {} 條（完成條件第 {} 版）：\n{}",
                hits.len(),
                l.version,
                hits.join("\n")
            ));
        }
    }
    parts.join("\n")
}

/// 條件成不成立。資料的型別在三個入口都驗過，比的時候型別一定對；真的對不上回 `TableBroken`，不 panic。
pub(crate) fn holds(op: Op, have: &Value, want: &Value) -> Result<bool, Refusal> {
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
