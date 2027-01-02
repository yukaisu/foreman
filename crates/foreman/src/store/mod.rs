//! 資料檔：所有工作的狀態存在一個 SQLite 檔裡，程式關掉重開還在。
//!
//! - 結構（有哪些表、哪些欄位）寫在 `crates/foreman/migrations/`，一個編號一個檔，由 `schema` 照順序跑。
//! - 寫只走 `writer`：要寫的程式先在資料檔旁邊的鎖檔掛上記號，同一時間只有一支掛得上；
//!   寫入由一條專門的執行緒一次做一件。整個 repo 只有 `writer.rs` 開「可寫」的連線，
//!   寫入的 SQL 只在它、`apply.rs`（一件事發生時的寫入）、`grant.rs`（授權）、`leftovers.rs`（剩下的事）、
//!   `digest.rs`（每日整理開成工作）、`probe.rs`（查專案查到的）、`look.rs`（計畫要使用者本人看的標記）、
//!   `reopen.rs`（已結束的重新開啟）、`codes.rs`（給人看的編號）、`chores.rs`（小事清單）、
//!   `waits.rs`（放著等什麼）、`pace.rs`（每天額度與開關）、`mainline.rs`（有哪些主線）、`subproject.rs`（有哪些子專案）、`due.rs`（截止日）、
//!   `prevent.rs`（避免再犯）十六個檔，後十五個只用 `writer` 開好的連線（`tests/store_single_writer.rs` 守）。
//! - 讀走 `read`：用只能讀的方式開，不掛鎖、不會被擋。
//! - `wake`：統籌工作底下有哪些還沒給 AI 看過的事、現在能不能叫；只讀，寫入前後都問它。

mod apply;
pub(crate) mod aside;
pub mod chat;
pub mod checkup;
pub mod codes;
pub mod denials;
pub mod facts;
pub mod helpers;
pub mod notes;
pub mod opinion;
pub mod picks;
pub mod prevent_rows;
pub mod private;
pub mod probe;
pub mod read;
pub mod risk;
pub mod said;
pub mod schema;
pub mod search;
pub mod snap;
pub mod sorted;
pub mod spoken;
pub mod stall;
pub mod talks;
mod wake;
pub mod writer;

/// 換目標與說明。
pub use apply::brief::{BriefLook, GoalChanged, MOVED_HEAD, is_ours, said_before};
/// 給寫交接的 AI 看的：要改別的專案的檔的小事能歸到哪裡。
pub use apply::chore_home::Elsewhere;
/// 結論現在是第幾版、給使用者看過沒有。
pub use apply::conclusion::{Conclusion, SAID_MAX, SeenWrite};
pub use apply::due::DueRow;
/// 〔做到好〕開著、停在合併那關時照樣停的原因。
pub use apply::grant::{AutoBlocked, MOST_AUTO, ThroughStop, is_plan_review, through_stop};
pub use apply::lane::{
    LaneChoices, LaneProject, PURPOSE_MAX as LANE_PURPOSE_MAX, SAME_MS as LANE_SAME_MS,
    TABLES as LANE_TABLES, TITLE_MAX as LANE_TITLE_MAX,
};
pub use apply::lead_add::{
    ABOUT_MAX, ADD_AGAIN_MIN, ADD_EACH, ADD_TOTAL, FIELDS, GOAL_MAX, Kinds, MAY_OPEN, REASON_MAX,
    Room, TITLE_MAX,
};
pub use apply::lead_waits::{CHANGE_EACH, CHANGE_FIELDS, CHANGE_KIND};
/// 剩下的事開成工作用哪張步驟表；正式的檔對不對得上由 `tests/table_real.rs` 查。
pub use apply::leftovers::{PUT_BACK, SMALL_FIX, skip_kind, unstopped};
pub use apply::loan::{Loan, LoanDone, LoanEnd, LoanRefusal, LoanWrite};
/// 「計畫要使用者本人看」的標記。
pub use apply::look::{
    EDITOR as LOOK_EDITOR, Look, Mark, Off, PlanStops, REVIEW as LOOK_REVIEW, WhichPlan, WillStop,
    YOU as LOOK_YOU, at_plan_gate, page_may_mark, plan_passed, review_may_hold, step_of,
};

/// 專案還沒對到主線時怎麼補。
pub use apply::mainline::fix as mainline_fix;
pub use apply::pace::{Held as PaceHeld, IGNORE_PACE, PaceRow, START_WHEN_MET, too_new};
pub use apply::prevent::asks_here;
pub use apply::prevent::{
    Added, AddedHow, CHECK_MUST, CHECK_TABLE, PreventAct, PreventDone, PreventWrite, RuleAt,
    rule_must,
};
pub use apply::settle_wait::{AtClose, SettleDoneAtEnd};
/// 談定的事寫回主線、只管這件。
pub use apply::settled::{
    Cover, Gone, Lapse, Lapsed, MainFact, MainSettled, OrderSettle, SettleFile, SettleLeft,
    SettleTopic, SettledDone, SettledGo, SettledLine, SettledView, SettledWrite, judge_cover,
    topic_key,
};
/// 從舊看板抄定案進來。
pub use apply::settled_pull::{BoardRow, BoardTable, PullCount, PullDone};
pub use apply::waits::{WHAT_MAX as WAIT_WHAT_MAX, WaitRow};

use crate::cmd_job::shell_word;
use foreman_core::decide::{Effect, Event, Job, Note, Refusal, ResolvedIn};
use foreman_core::needs_you::YouNeed;
use foreman_core::place::Place;
use foreman_core::progress::Progress;
use foreman_core::snapshot::{Snapshot, ThawError};
use foreman_core::table::{Table, Value};
use foreman_core::upgrade::Verdict;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

/// 工作的編號，從 1 起、不重用。
pub type JobId = i64;
/// 時間：UTC、從 1970 起算的毫秒數。
pub type Millis = i64;
/// 一筆要做的事的編號（`effects.id`），從 1 起、不重用。
pub type EffectId = i64;

/// 一筆還沒做完的要做的事。`effect` 讀不懂（檔被繞過程式改壞）時是 `Err`，帶讀不懂的原因；
/// 一筆讀不懂不影響其他筆。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectRow {
    pub id: EffectId,
    pub job: JobId,
    pub effect: Result<Effect, String>,
    pub created_at: Millis,
}

/// 不屬於哪個專案的工作，專案那欄寫的字。
pub const NO_PROJECT: &str = "不分專案";

/// 開一件工作要給的東西。`snapshot` 由送要求的人先凍結好（寫入的執行緒不讀檔），寫入前會再驗一次。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewJob {
    pub project: String,
    pub title: String,
    pub snapshot: Snapshot,
    /// 開工作時給的資料，要跟表裡宣告成開工作時給的那幾個一樣。
    pub given: BTreeMap<String, Value>,
    /// 要等哪幾件做完才開始；只能是已經開好的工作。
    pub after: Vec<JobId>,
    /// 最早何時開始；`None` 是隨時。
    pub not_before: Option<Millis>,
    /// 從哪條舊線搬來（舊編號）；空白組不出來。
    pub moved_from: Option<Words>,
    /// 開出來放哪：使用者明說要做的直接本週並開始，其他還沒決定。
    pub opening: Opening,
    /// 主線；沒給是 `None`，由寫入那層照專案帶上（`mainline.rs` 的 `settle`）。
    pub stream: Option<Words>,
    /// 誰開的；開工作那次寫入的歷史記成他。
    pub by: By,
    /// 目標、說明、風險的理由；都選填。
    pub brief: Brief,
}

/// 登記一條主線要給的東西。JSON 長相是指令通道格式的一部分（`inbox/wire.rs`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MainlineSet {
    pub name: Words,
    /// 屬於它的專案；原本屬於別條的改過來。
    pub projects: Vec<Words>,
    /// 舊看板上現在算它的主線：（代號, 原本的名字）。
    pub olds: Vec<(Words, Words)>,
}

/// 登記好之後：是不是新的一條、哪些專案從哪條改過來、哪些專案名沒登記過也沒有工作用過、
/// 這一刻補上主線的工作、存的狀態讀不出來沒補的工作（工作, 代號）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MainlineDone {
    pub new: bool,
    pub moved: Vec<(String, String)>,
    pub unheard: Vec<String>,
    pub filled: Vec<Filled>,
    pub skipped: Vec<(JobId, Option<String>)>,
}

/// 登記主線時補上主線的一件：代號給人看，版本號給開著的畫面知道它變了。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filled {
    pub job: JobId,
    pub code: Option<String>,
    pub version: i64,
}

/// 一條主線與它在舊看板上的（代號, 原本的名字）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mainline {
    pub name: String,
    pub olds: Vec<(String, String)>,
}

/// `mainline list` 的一條：屬於它的專案、掛在它底下幾件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainlineRow {
    pub line: Mainline,
    pub projects: Vec<String>,
    pub jobs: i64,
}

/// 主線空白（`said` 是 `None`）、或寫的不是現在名單上名字的一件工作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OffLine {
    pub job: JobId,
    pub code: Option<String>,
    pub said: Option<String>,
}

/// 登記一個子專案要給的東西（規則在 `subproject.rs`）。JSON 長相是指令通道格式的一部分（`inbox/wire.rs`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubprojectSet {
    pub project: Words,
    pub name: Words,
    /// 標題括號裡的字；結尾 `*` 的比開頭。原本給別的子專案的改過來。
    pub scopes: Vec<Words>,
    /// 整個別的專案都算這個子專案；原本算別的專案的改過來。
    pub projects: Vec<Words>,
    /// 標題都沒對到的算不算這個；原本是別的子專案的改過來。`None` 是不動。
    pub rest: Option<SubRest>,
}

/// 標題都沒對到的算這個子專案時，用指令開工作要不要自己選。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubRest {
    /// 直接算這個。
    Plain,
    /// 也算這個，但用指令開工作時要自己選（`cmd_job/new.rs` 擋）；程式與網頁開的照算這個。
    Ask,
}

/// 登記好之後：是不是新的子專案、哪些從別的子專案改過來、哪些專案名沒登記過也沒有工作用過。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubprojectDone {
    pub new: bool,
    pub moved: Vec<SubMoved>,
    pub unheard: Vec<String>,
}

/// 登記時從別的子專案改過來的一樣。`was` 是原本的子專案；整個專案改過來時另寫原本屬於哪個專案。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SubMoved {
    Scope {
        word: String,
        was: String,
    },
    Rest {
        was: String,
    },
    Project {
        project: String,
        home: String,
        was: String,
    },
}

/// 一件工作分到的子專案：`project` 是那個子專案屬於的專案（整個專案算別的專案的子專案時是那個專案）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sub {
    pub project: String,
    pub name: String,
    pub how: SubHow,
}

/// 怎麼分到的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubHow {
    /// 人或 AI 挑的，存在工作上。
    Picked,
    /// 照標題括號裡的字或整個專案的規則。
    Rule,
    /// 都沒對到，算「其他都算這個」那個；`ask` 是用指令開時要自己選。
    Rest { ask: bool },
}

/// `subproject list` 的一個子專案：規則與幾件（沒放棄、不是指揮線的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubprojectRow {
    pub project: String,
    pub name: String,
    pub scopes: Vec<String>,
    pub projects: Vec<String>,
    pub rest: Option<SubRest>,
    pub jobs: i64,
}

/// 挑的子專案為什麼不收（`StoreError::NoSub`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoSubWhy {
    /// 指揮線沒有子專案。
    Lead,
    /// 名單上沒有這個名字。
    NotListed,
    /// 那個專案沒登記子專案。
    NoneHere,
}

/// 開工作時寫給 AI 看的三句、對應的 GitHub 工作單、使用者懂多少與要懂到多深，都選填。
/// JSON 長相是指令通道格式的一部分（`inbox/wire.rs`），改了那邊的格式號要加一。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brief {
    /// 目標：做完要得到什麼。
    pub purpose: Option<Words>,
    /// 說明：背景、為什麼要做。
    pub about: Option<Words>,
    /// 風險為什麼標成這樣。會跳過核准計畫的工作一定要有（`writer.rs` 的 `prepare_job` 擋）。
    pub risk_why: Option<Words>,
    /// 對應的 GitHub 工作單，同一個專案的號碼；合併後由程式寫進 PR 的那行關掉（`engine/program/github/body.rs`）。
    #[serde(default)]
    pub issue: Option<i64>,
    /// 使用者現在懂多少、要懂到多深（`foreman_core::said` 的 `KNOW`、`DEPTH`），可以只給一個。清單外的字資料檔的 `CHECK` 不收。
    /// 只有指令帶 `--now` 開的會給；在首頁決定要不要做的由 `Grasp` 寫。
    #[serde(default)]
    pub know: Option<String>,
    #[serde(default)]
    pub depth: Option<String>,
    /// 是哪一種工作（`foreman_core::card::WORK_TYPES`）；沒給用步驟表寫的（`writer.rs` 的 `write_job`）。
    #[serde(default)]
    pub work_type: Option<String>,
    /// 從哪件開出來的；不是就空著。
    #[serde(default)]
    pub came_from: Option<JobId>,
    /// 人或 AI 挑的子專案；沒挑是空的，照標題現算（`subproject.rs`）。要在名單上，指揮線不收（`writer.rs` 的 `write_job` 擋）。
    #[serde(default)]
    pub sub: Option<String>,
    /// 截止日（台北日期 `2027-01-08`）；開好的同一筆寫進 `dues`（`store/due.rs`），日期不對整件不開。只有指令帶 `--due` 的會給。
    #[serde(default)]
    pub due: Option<String>,
}

/// 開一批子工作：大工作第 `run` 次執行那一格照清單開出來的。子工作的表由送要求的一方讀好、凍結好。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenChildren {
    /// 「開子工作」那一筆要做的事：開好的同一筆寫入裡標做完。
    pub effect: EffectId,
    pub parent: JobId,
    pub run: u64,
    /// 照清單的順序，第幾件就是 `parent_index`。
    pub children: Vec<NewChild>,
}

/// 一件子工作。專案、主線取大工作的；去處本週、算按過開始，開出來就走。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewChild {
    pub title: Words,
    pub snapshot: Snapshot,
    pub given: BTreeMap<String, Value>,
}

/// 把每日整理的一則開成工作（`store/digest.rs`）。題目由 `crate::digest::brief` 組。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenDigest {
    pub date: String,
    pub key: String,
    /// 沒有是空字串。
    pub url: String,
    pub brief: crate::digest::Brief,
    /// 按〔現在就想試〕開的是 true：同一天還沒開始的那件有的話加進去，不另開（`store/digest.rs` 的 `open`）。
    /// 按〔變成工作〕是 false：使用者點名要單獨開一件。
    pub gather: bool,
}

/// 從新面板開一件工作（`store/lane.rs`）。字照使用者打的，寫法對不對由那裡判。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneNew {
    pub title: String,
    pub purpose: String,
    pub project: String,
    /// 選「不分專案（某條主線）」時那條的名字；其他是 `None`，由專案或子專案帶。
    pub stream: Option<String>,
    /// `foreman_core::card::WORK_TYPES` 的代號。
    pub work_type: String,
    /// 放進哪個子專案。
    pub parent: Option<JobId>,
    /// 馬上開始；不是的話先放著。
    pub start: bool,
}

/// 開好的、或剛才就開過的那件。`lead` 是它上面那件與新的版本號。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaneOpened {
    pub job: JobId,
    pub version: i64,
    pub new: bool,
    pub lead: Option<(JobId, i64)>,
}

/// 把一件工作升級成子專案：另開一件統籌、把它收進去（`store/lane.rs`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneWrap {
    pub job: JobId,
    /// 子專案的名字。
    pub title: String,
    pub seen: i64,
}

/// 升級好了：原本那件的版本號，新開的統籌與它的版本號。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaneWrapped {
    pub version: i64,
    pub lane: JobId,
    pub lane_version: i64,
}

/// 開好的、或本來就開過的那件。`new` 是剛開的，`joined` 是剛加進同一天那件的；兩個都不是就是本來就開過。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DigestOpened {
    pub job: JobId,
    pub version: i64,
    pub new: bool,
    pub joined: bool,
}

/// 開一批子工作的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    /// 開好了，照清單順序的編號。
    Opened(Vec<JobId>),
    /// 這一批已經開過（被砍掉重開後再領到同一筆）：只標那筆做完，不再開。
    Already,
    /// 大工作現在不能往下走（不在本週或沒按過開始）：什麼都沒寫，拉回本週按開始後再開。
    NotNow,
}

/// 開工作時放哪。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Opening {
    /// 去處還沒決定，停在等開始；要移到本週、按〔開始〕才會動。
    Undecided,
    /// 使用者明說要做：去處本週、算按過開始，開工作的同一筆寫入裡就開始走。
    StartNow,
    /// 去處本週、還沒開始：按〔開始〕才會動。
    ThisWeek,
}

/// 把已結束的一件重新開啟（`store/reopen.rs`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReopenAct {
    pub job: JobId,
    pub actor: Actor,
}

/// 合併後（或收尾、做完後）改選 AI 先照建議選掉的一題，另開一件去改（網頁〔另開一件去改〕，規則在 `repick_later.rs`）。
/// `now_key` 是畫面看到的答案：跟資料檔不一樣回畫面過期（原本那件的版本不動，不比版本號）。只有網頁按得到，記成網頁。
#[derive(Debug, Clone)]
pub struct RepickLaterAct {
    pub job: JobId,
    pub question: i64,
    pub key: String,
    pub now_key: String,
}

/// 重新開啟的結果。`Refused` 是不收的原因，給人看；什麼都沒寫。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reopening {
    Done(Reopened),
    Refused(String),
}

/// `job` 是接下來要顯示的那件：接回的是原本那件，不然是另開的（或先前已經另開、還沒開始的）那件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reopened {
    pub job: JobId,
    pub version: i64,
    /// 這次寫到的每一件與它的新版本號，發通知用；回先前另開的那件時是空的。
    pub wrote: Vec<(JobId, i64)>,
}

/// 人能直接移到的四個去處。做完由週回顧收工寫、放棄走 `Move::Drop`／`Move::MergeInto`，不在這裡。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shelf {
    Undecided,
    Later,
    ThisWeek,
    Paused,
}

impl Shelf {
    pub fn place(self) -> Place {
        match self {
            Shelf::Undecided => Place::Undecided,
            Shelf::Later => Place::Later,
            Shelf::ThisWeek => Place::ThisWeek,
            Shelf::Paused => Place::Paused,
        }
    }
}

/// 放棄原因、主線名當成「空白」的字：半形空白、tab、換行（\n、\v、\f、\r）、全形空白。
/// 資料檔 007 的 CHECK 用同一組（`tests/store_drop.rs` 兩邊逐字比）。
/// 刻意不含不換行空格（U+00A0）、零寬字（U+200B）、NUL 這類：只有它們的原因照收，要擋得兩份一起加。
pub const BLANK: &[char] = &[' ', '\t', '\n', '\u{b}', '\u{c}', '\r', '\u{3000}'];

/// 不是空白的一段字：前後的 `BLANK` 拿掉後至少剩一個字，存的是拿掉後的。組不出空白的原因。
/// JSON 是一個字串；讀回時一樣經過 `Words::new`，空白的讀不回來。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Words(String);

impl TryFrom<String> for Words {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Words, &'static str> {
        Words::new(&s).ok_or("不能是空白")
    }
}

impl From<Words> for String {
    fn from(w: Words) -> String {
        w.0
    }
}

impl Words {
    /// 前後的空白拿掉；拿掉後是空的回 `None`。
    pub fn new(s: &str) -> Option<Words> {
        let t = s.trim_matches(BLANK);
        (!t.is_empty()).then(|| Words(t.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// 工作層的動作：不是步驟表裡的事，是這件工作放哪、要不要動。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Move {
    /// 按〔開始〕。
    Start,
    /// 改去處。移出本週等於停下：在跑的 AI 會被叫停，回本週要再按開始。
    To(Shelf),
    /// 放棄：狀態取消、去處放棄、原因，同一次寫入。不讀步驟表，讀不回表的工作也放得掉。
    Drop { reason: Words },
    /// 併進別件：跟放棄一樣，原因由程式寫成「併進：那件現在的標題」，另外記被併進哪件。
    /// 對象要是別件、存在、還沒被放棄；做完的可以。
    MergeInto { into: JobId },
}

/// 一次「這件工作被移動、按了開始、放棄或併進」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveAct {
    pub job: JobId,
    pub mv: Move,
    pub actor: Actor,
    /// 網頁新工作那排（〔本週做〕〔放棄〕）一起送的懂多少、要懂到多深：跟去處同一筆寫進 `jobs.know`、`jobs.depth`。
    /// 「懂透」審程式時多交一份講解（`facts::explains`）；「不用管」「抓重點」在照標籤放行打開時（現在關著）於方向確認卡按〔方向對〕一起勾上
    /// 〔計畫審過就直接做〕（`look.rs` 的 `by_label`）；「要能自己改」只存。其他入口一律 `None`（不動已經存的）。不序列化，指令通道格式不動。
    pub grasp: Option<Grasp>,
}

/// 使用者現在懂多少（`foreman_core::said::KNOW`）、要懂到多深（`DEPTH`）。只組得出清單裡的字。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grasp {
    know: &'static str,
    depth: &'static str,
}

impl Grasp {
    /// 兩個字都要在清單裡；不在回 `None`。
    pub fn new(know: &str, depth: &str) -> Option<Grasp> {
        let pick = |list: &[&'static str], s: &str| list.iter().copied().find(|w| *w == s);
        Some(Grasp {
            know: pick(foreman_core::said::KNOW, know)?,
            depth: pick(foreman_core::said::DEPTH, depth)?,
        })
    }

    pub fn know(&self) -> &'static str {
        self.know
    }

    pub fn depth(&self) -> &'static str {
        self.depth
    }
}

/// 標上（`on`）或拿掉「這件的計畫要使用者本人看」。准不准、風險跟著怎麼改都在 `store/look.rs`，跟寫入同一筆交易。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookAct {
    pub job: JobId,
    pub on: bool,
    /// 為什麼要使用者本人看；只有網頁標的可以沒有。
    pub why: Option<Words>,
    pub actor: Actor,
    /// 編輯器裡的 AI 下的（同 `Act::editor`）：標得上、拿不掉。
    pub editor: bool,
}

/// 換掉目標、說明（至少給一樣）。收不收都在 `store/brief.rs`，跟寫入同一筆交易。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefAct {
    pub job: JobId,
    pub purpose: Option<Words>,
    pub about: Option<Words>,
    /// 照舊目標寫好的哪裡對不上；有寫好的東西時一定要有。
    pub clash: Option<Words>,
    pub why: Words,
    pub actor: Actor,
    /// 編輯器裡的 AI 下的（同 `Act::editor`）：只記進歷史，一樣收。
    pub editor: bool,
}

/// 改截止日（`job edit --due`）；`due` 是 `None` 是拿掉。收不收在 `store/due.rs`，跟寫入同一筆交易。
/// 不加那件的版本號：`seen` 只用來確認他看到的是現在那件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueAct {
    pub job: JobId,
    pub due: Option<String>,
    pub why: Words,
    pub seen: i64,
    /// 編輯器裡的 AI 下的（同 `Act::editor`）：記進 `dues.who`，一樣收。
    pub editor: bool,
}

/// 改好截止日：原本是哪天（沒有是 `None`）、那件現在的版本號（改截止日不加它）。JSON 長相是指令通道格式的一部分。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DueSet {
    pub was: Option<String>,
    pub version: i64,
}

/// 授權那幾格裡接上的四格（資料檔 `grants.what` 的字）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantWhat {
    /// 計畫審過就直接做。
    Plan,
    /// 檢查過了就自己合（先同意合併）：只對勾的那一版 PR 有效。
    Merge,
    /// 做到好：從計畫一路自己走到合併，示意圖、計畫、合併這幾關不停；不綁哪一版，合併另有十三種照停。
    Through,
    /// 子線計畫審過就直接做：勾在統籌工作上，管它底下的每一件（`store/grant.rs` 的 `lead_ticked`）。
    ChildrenPlan,
}

impl GrantWhat {
    /// 資料檔 `grants.what` 裡的寫法。
    pub fn as_str(self) -> &'static str {
        match self {
            GrantWhat::Plan => "plan",
            GrantWhat::Merge => "merge",
            GrantWhat::Through => "through",
            GrantWhat::ChildrenPlan => "children_plan",
        }
    }
}

/// 勾 merge 時記的那一版還算不算數：PR 現在那一版就是它。照授權過關（`grant.rs`）與整包的 `grants.merge` 共用；
/// 合併那格自己的 `approved_heads`（含程式自己併主分支那版）是另一條規則，不併進來。
pub fn grant_head_current(granted: Option<&str>, pr_head: Option<&str>) -> bool {
    granted.is_some() && granted == pr_head
}

/// 人勾或取消勾一格授權。准不准、寫什麼、勾了之後走到關卡怎麼過，都在 `store/grant.rs`，跟寫入同一筆交易。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantAct {
    pub job: JobId,
    pub what: GrantWhat,
    pub on: bool,
    /// 勾 merge 時 PR 那一刻的那一版；其他一律 `None`。
    pub head: Option<String>,
    pub actor: Actor,
    /// 網頁送的比對值（merge 那格比 PR 號與那一版，不記成按了合併）；指令沒有。
    pub check: Option<Check>,
}

/// 收掉一件剩下的事（規則與寫入在 `leftovers.rs`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettleAct {
    /// 剩下的事的編號（`leftovers.id`）。
    pub item: i64,
    pub how: SettleHow,
    /// 使用者的原話；沒有是空的。
    pub said: Option<Words>,
    pub by: By,
}

/// 怎麼收的。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettleHow {
    Done {
        how: Words,
    },
    Dropped {
        why: Words,
    },
    /// 變成另一件工作：開出來就算，不等它做完。
    Job {
        id: JobId,
    },
}

/// 收掉一件之後。`applied` 有值是那件工作因此結束了。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settled {
    pub job: JobId,
    pub version: i64,
    /// 那件剩下的事是什麼（印回去讓人看得出編號打錯）。
    pub what: String,
    /// 還有幾件沒處理。
    pub left: i64,
    pub applied: Option<Applied>,
}

/// 把處理過的一件拿回來（規則在 `leftovers.rs`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakeBackAct {
    pub item: i64,
    pub why: Words,
    pub by: By,
}

/// 拿回來之後。`opened` 有值：原本那件已經結束，另開了這件小修。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TookBack {
    pub job: JobId,
    pub version: i64,
    pub what: String,
    /// 原本那件還有幾件沒處理。
    pub left: i64,
    pub opened: Option<JobId>,
}

/// 使用者對一塊剩下的事做的（規則在 `leftovers.rs`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockWrite {
    /// 把這一件拿出來：自成一塊，之後不收新的。
    Split { item: i64 },
    /// 這一塊談到哪，蓋掉上一次的。
    Talk { block: i64, note: Words },
}

/// `BlockWrite` 之後。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockDone {
    pub block: i64,
    /// 拿出來的那件的內容，或那塊的名字。
    pub name: String,
    /// 其中一件的來源與它的修改次數：發通知用，畫面才會重抓。
    pub job: JobId,
    pub version: i64,
}

/// 一塊剩下的事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockRow {
    pub id: i64,
    pub project: String,
    pub name: String,
    pub why: Option<String>,
    /// 使用者拿出來過：不收新的。
    pub alone: bool,
    /// 上次談到哪、什麼時候。
    pub talk: Option<(String, Millis)>,
    /// 裡面每一件，處理過的也在；交接重做時換掉的不在。
    pub items: Vec<LeftoverRow>,
}

/// 巡查對剩下的事的寫入（規則在 `leftovers.rs`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeftoverWrite {
    /// 把這一件「AI 做得了」的收進小事清單，或「時候沒到」的開成一件小修。
    Open { item: i64 },
    /// 把這個專案清單上最舊的幾件湊成一批，開成一件小修（規則在 `chores.rs`）。
    Batch { project: String },
}

/// `LeftoverWrite` 之後。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeftoverDone {
    /// 開成了 `job`；`from` 是剩下它的那件工作，`version` 是那件現在的修改次數。
    Opened {
        from: JobId,
        version: i64,
        job: JobId,
    },
    /// 收進小事清單了；`from`、`version` 同上。
    Listed { from: JobId, version: i64 },
    /// 清單湊成的一批開成了 `job`。
    Batched { job: JobId },
    /// 這一批現在開不成，原因寫在清單那幾件上：過一陣子再試。
    Stuck,
    /// 現在開不成，原因寫在那一件上：過一陣子再試，或已經改成交給使用者。
    Held { from: JobId, version: i64 },
    /// 寫入前又變了（處理過了、移出本週、名額滿了）：什麼都沒寫。
    NotNow,
}

/// 用指令從小事清單拿掉一件（規則在 `chores.rs`）。`editor`：編輯器裡的 AI 下的，要記下是誰拿的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoreDrop {
    pub chore: i64,
    pub why: Words,
    pub editor: bool,
}

/// 拿掉之後：是什麼、哪幾件工作碰到的（「工作 17、工作 18」），印回去讓人看得出號打錯。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoreDropped {
    pub chore: i64,
    pub what: String,
    pub from: String,
}

/// 把一件工作記的產出資料夾從 `from` 改成 `to`（`foreman outputs move|back`，資料夾本身由下指令的一方先對調好）。
/// `was` 是要記進 `outputs.was` 的舊位置：搬過去時是 `from`，搬回時是 `None`。JSON 長相是指令通道格式的一部分。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputsMove {
    pub job: JobId,
    pub from: String,
    pub to: String,
    pub was: Option<String>,
}

/// 改了沒：改好了；這件有還沒結束的執行（暫存處跟著產出資料夾的上層走，跑到一半換位置會放不進去），沒改；
/// 資料檔記的已經不是 `from`（`now` 是現在記的，沒記過是 `None`），沒改。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum OutputsMoved {
    Done,
    Running,
    Changed { now: Option<String> },
}

/// 小事清單的一件（還沒清掉的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoreRow {
    pub id: i64,
    pub project: String,
    pub what: String,
    /// 哪幾件工作碰到：「工作 17、工作 18」。
    pub from: String,
    /// 同 `from`，給網頁點的編號。
    pub sources: Vec<JobId>,
    /// 現在在哪一批裡做；放回清單的不算，是空的。
    pub job: Option<JobId>,
    /// 在哪一批，或在等什麼。
    pub status: String,
}

/// 一件剩下的事（`leftovers` 一列，加上它指到的工作的標題）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftoverRow {
    pub id: i64,
    /// 哪件工作剩下的，與它的標題。
    pub from: (JobId, String),
    /// 要使用者處理：還沒處理、程式也不會自動開；或變成的那件停著等人、放棄了。
    pub you: bool,
    /// 還沒有結果：還沒處理，或變成的那件工作還在走、放棄了。
    pub live: bool,
    pub what: String,
    pub why: String,
    pub kind: String,
    pub kind_why: String,
    pub advice: String,
    pub drop_as: Option<String>,
    /// AI 說在做它的那件與標題；沒有那件工作時標題是空的。
    pub by_job: Option<(JobId, Option<String>)>,
    pub doubt: Option<String>,
    /// `open`、`done`、`dropped`、`job`。
    pub state: String,
    pub became_job: Option<(JobId, Option<String>)>,
    pub how: Option<String>,
    pub said: Option<String>,
    /// 誰收的：`web`、`cli`、`program`；還沒處理是空的。
    pub actor: Option<String>,
    /// 寫給人看的一句：為什麼還沒自動開、拿回來的理由。
    pub note: Option<String>,
    /// AI 寫要改的是哪個別的專案的檔；自己專案的是空的。
    pub other_project: Option<String>,
    /// 收進小事清單的第幾件；不在清單上了的，後面是一句去了哪裡。
    pub chore: Option<(i64, Option<String>)>,
    /// 程式會接手、現在卻沒去做的原因：原本那件不在本週。讀的時候現算，不存。
    pub queue: Option<String>,
    /// 變成的那件工作動手前，AI 說不該自己做的原因。
    pub not_alone: Option<String>,
    /// 換日子時另外那件開不成：程式寫的一句，不是 AI 說的。
    pub not_made: Option<String>,
    /// 到了日子看過、還沒到，現在換到下一個日子等著（看過幾次、看到什麼寫在 `note`）。
    pub looked: bool,
    /// 人現在收得了（記成做好了、不用做）：還沒處理，或變成的那件已經放棄。跟寫入那筆同一句條件（`leftovers::settleable`）。
    pub can_settle: bool,
}

/// 停在收尾的工作，剩下的事現在怎樣。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WrapUp {
    /// 沒交過清單（換版過來才會）：不知道有沒有剩，要人看過再核准。
    NoList,
    /// 還有幾件沒處理；0 還停著的是不在本週、或沒按開始。
    Open(i64),
    /// 剩下的事都處理完了（或沒交過清單），但談定的事還沒交代去處，或（交過清單的）還有在談的：程式不自己結束。
    Settled(SettledPending),
}

/// 停在收尾、還差的那幾句（`settled.rs` 的 `pending`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettledPending {
    /// 「定了」、還沒交代去處的幾件。
    pub left: usize,
    /// 還在談的幾件（沒交過清單的不數，見 `pending`）。
    pub talking: usize,
    /// 第一條的白話：沒交代的優先，沒有才拿還在談的。
    pub first: String,
}

/// 人按的時候看到的是哪一份：寫入那一筆交易裡跟資料檔現在的比，對不上回 `Stale`、什麼都不寫。
/// 版本號管不到的變動（AI 交了新版文字或示意圖、GitHub 上 PR 多推一版）靠它擋。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// 給網頁看的那幾種文字各是哪一份：（種類, 指紋）；`None` 是畫面上那時還沒有這種文字。
    Texts(Vec<(String, Option<String>)>),
    /// 最新一版示意圖：第幾版、整版的指紋。
    Mockup { n: i64, sha: String },
    /// PR：號碼要一樣；`head` 有值時 PR 現在那一版也要一樣。`approve` 為真時，收下的同一筆寫入記下
    /// 「你同意的是 `head` 那一版」（`prs.approved_head`、`approved_at`）。
    Pr {
        number: i64,
        head: Option<String>,
        approve: bool,
    },
}

/// 改工作的標題、主線或類型。不動狀態、去處。改成跟現在一樣的不收。標題與主線做完、放棄了的也改得了。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edit {
    Title(Words),
    /// `None` 是拿掉主線。
    Stream(Option<Words>),
    /// 是哪一種工作（`foreman_core::card::WORK_TYPES` 的代號）。只改類型與看板放哪一欄，不換步驟表；
    /// 結束了的、統籌工作不收。
    Type(String),
}

/// 一次「改這件工作的標題、主線或類型」。`why`、`editor` 只有改主線時記進歷史（使用者為什麼要改、
/// 是不是編輯器裡的 AI 下的）；`editor` 由收的一方認，不信送來的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditAct {
    pub job: JobId,
    pub edit: Edit,
    pub actor: Actor,
    pub why: Option<Words>,
    pub editor: bool,
}

impl EditAct {
    /// 沒有原因、不是編輯器下的。
    pub fn new(job: JobId, edit: Edit, actor: Actor) -> EditAct {
        EditAct {
            job,
            edit,
            actor,
            why: None,
            editor: false,
        }
    }
}

/// 發布一份步驟表：成為現行版，或帶 `trial` 成為試用版。表名從凍結內容讀回的表拿，不另給。
/// `snapshot` 由送要求的人先凍結好，寫入前會再驗一次。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publish {
    pub snapshot: Snapshot,
    pub trial: bool,
    pub why: Words,
}

/// 取消一張表的試用版。已經用試用版開的工作照它的版本走完。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DropTrial {
    pub name: String,
    pub why: Words,
}

/// 登記的專案：工作的 `project` 那個字查到 repo 在哪（`projects` 表一列）。由 `foreman project set` 寫，
/// 查不到 repo 在哪的工作走到開資料夾那一格會停下。路徑、腳本的對不對由指令那一側查（`cmd_project.rs`），
/// 資料檔只擋空的與相對路徑（表的 CHECK）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub name: String,
    /// repo 最上層的絕對路徑。
    pub path: String,
    /// 遠端網址；只留本機的是空的。
    pub remote: Option<String>,
    /// 主分支。
    pub branch: String,
    /// 檢查腳本，相對於 repo；空的用步驟表那份。
    pub checks: Option<String>,
    /// 改了哪裡先跑哪幾種檢查；`None` 是沒登記，全跑。
    #[serde(default)]
    pub pick: Option<Vec<ProjectPick>>,
    /// 哪些路徑算畫面（`/` 結尾是整個資料夾，其他是那個檔；資料夾漏了 `/` 也當整個資料夾）；`None` 是沒登記，空清單是沒有畫面。
    #[serde(default)]
    pub ui_paths: Option<Vec<String>>,
    /// 以前踩過的坑記在哪份檔（絕對路徑，走到底的真正位置）；`None` 是沒登記。用法見 `worker/lessons.rs`。
    #[serde(default)]
    pub lessons: Option<String>,
    /// PR 標題用哪種格式（`engine/program/github/title.rs` 的名字，登記指令查過認得）；`None` 是沒登記，標題就是工作標題。
    #[serde(default)]
    pub pr_title: Option<String>,
    /// 換檔時不用等的程式（一直開著的；寫法同 `ui_paths`）；`None` 是沒登記，不會有空清單。用法見 `local_repo/update.rs` 的 `unused`。
    #[serde(default)]
    pub keep_running: Option<Vec<String>>,
    /// 改到就一定要使用者本人按〔合併〕的檔；`None` 是沒登記，不會有空清單。寫法與怎麼比見 `only_you.rs`。
    #[serde(default)]
    pub only_you: Option<Vec<String>>,
    /// 主分支往前走、跟這件沒有衝突時照合，不先併主分支、不重等檢查（`engine/program/github/merge.rs` 第 7 步）。
    /// 預設關；打開只收使用者本人下的，換到別的 repo 不是本人下的就關掉（`store/writer.rs` 的 `set_project`）。
    #[serde(default)]
    pub merge_behind: bool,
}

impl Project {
    /// 照現在登記的內容再登記一次要打的字（`set 名字 --path …`，值已經加好引號）。主分支與遠端沒給會重新從 repo 讀，
    /// 所以一律帶上：少帶 `--local`，只用本機的專案會變成連遠端。
    /// 教訓檔不帶：位置沒變本來就沿用，帶了的話，那份檔剛好不見時整行會被退回。
    /// 一定要本人按合併的檔也不帶：一律沿用，帶了的話，之後加長了、照舊的那行再打一次會變成改短。
    /// 落後主分支照合也不帶：沒給本來就沿用；帶了的話，關掉之後再貼一次存著的舊指令會被重新打開。
    pub fn set_words(&self) -> Vec<String> {
        let mut words = vec!["set".to_string(), shell_word(&self.name)];
        let mut flag = |name: &str, value: &str| {
            words.push(name.to_string());
            words.push(shell_word(value));
        };
        flag("--path", &self.path);
        flag("--branch", &self.branch);
        if let Some(r) = &self.remote {
            flag("--remote", r);
        }
        if let Some(c) = &self.checks {
            flag("--checks", c);
        }
        for x in self.pick.iter().flatten() {
            flag(
                "--pick",
                &format!("{}={}", x.paths.join(","), x.run.join(",")),
            );
        }
        match self.ui_paths.as_deref() {
            None => {}
            Some([]) => words.push("--no-ui".to_string()),
            Some(ui) => {
                words.push("--ui-paths".to_string());
                words.push(shell_word(&ui.join(",")));
            }
        }
        if let Some(rule) = &self.pr_title {
            words.push("--pr-title".to_string());
            words.push(shell_word(rule));
        }
        if let Some(keep) = &self.keep_running {
            words.push("--keep-running".to_string());
            words.push(shell_word(&keep.join(",")));
        }
        if self.remote.is_none() {
            words.push("--local".to_string());
        }
        words
    }
}

/// 改到 `paths` 任何一個，就先跑 `run` 那幾種檢查（路徑與名字的寫法跟步驟表的 `pick` 同一套，`foreman_core::table`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectPick {
    pub paths: Vec<String>,
    pub run: Vec<String>,
}

/// 發布的結果。`version` 是這份內容的號碼（每個表名自己從 1 起編）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Published {
    pub name: String,
    pub version: i64,
    pub outcome: PublishOutcome,
    /// 有沒有開改版工作（規則見 `writer.rs` 的 `open_upgrade`）。
    pub upgrade: UpgradeOpening,
}

/// 改版用的步驟表的表名：發布過它，發布別張表的現行版才會開改版工作；它自己發布新版不開。
pub const UPGRADE_TABLE: &str = "upgrade";
/// 改版用的表裡「先看 AI 怎麼判」那關的格子名（`tables/upgrade.toml`）。停在這關時，網頁出改版報告、收那三顆按鈕。
pub const UPGRADE_LOOK: &str = "look";

/// 停在表裡叫 `UPGRADE_LOOK` 的關卡。是不是改版工作另外看 `upgrades` 有沒有那一列：普通工作的表也可能有一格叫這個。
/// 停不停在那關只有這一份：寫入那邊、網頁、指令那兩頭認誰按得過都問這裡。
pub fn upgrade_look(
    table: &foreman_core::table::Table,
    status: &foreman_core::decide::Status,
) -> bool {
    use foreman_core::decide::{Status, Why};
    match status {
        Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } => table.steps.get(*step).is_some_and(|s| s.id == UPGRADE_LOOK),
        _ => false,
    }
}

/// 發布之後有沒有開改版工作。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum UpgradeOpening {
    /// 開了：改版工作的編號、用舊版還沒結束的件數（登記過版號的）。
    Opened { job: JobId, old: i64 },
    /// 沒開，原因。
    Skipped { why: NoUpgrade },
}

/// 沒開改版工作的原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum NoUpgrade {
    /// 這次沒有換現行版（發試用版、跟現行版或試用版一樣）。
    NotCurrent,
    /// 發布的就是改版用的表。
    IsUpgrade,
    /// 沒有用舊版、還沒結束的工作（沒登記版號的不算）。
    NoOld,
    /// 改版用的表還沒發布過；`old` 是用舊版、還沒結束的件數。
    NoUpgradeTable { old: i64 },
    /// 改版用的表開不成工作（它宣告的開工作資料不是 `table`、`to` 兩個）；`detail` 是原因。
    BadUpgradeTable { old: i64, detail: String },
}

/// 改版工作每件舊工作的判斷（AI 寫的代號，正本是 `foreman_core::upgrade::Verdict`）。資料檔 012 的 CHECK
/// 收同一組字（`tests/store_open.rs` 比），網頁格式的改版報告面板也用這四個字（`tests/upgrade_table.rs` 比）。
pub const VERDICTS: [&str; 4] = [
    Verdict::KeepOld.as_str(),
    Verdict::MoveOn.as_str(),
    Verdict::MoveBack.as_str(),
    Verdict::Unsure.as_str(),
];

/// 改版工作每件舊工作最後怎樣。資料檔 012 的 CHECK 收同一組字（`tests/store_open.rs` 比）。
/// 照順序：列出還沒判、列出時 AI 正在跑、換了、照舊做完、拿不準照舊、判斷後動過或換不過去、判斷後被手動換過。
pub const ITEM_OUTCOMES: [&str; 7] = [
    "listed",
    "running",
    "applied",
    "kept",
    "unsure",
    "moved",
    "switched_by_hand",
];

/// 發布之後變成怎樣。「跟現行版一樣」「跟試用版一樣」什麼都沒記。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PublishOutcome {
    /// 成為現行版；`replaced` 是原本的現行版（第一次發布是 `None`）。試用版還在就留著。
    Current { replaced: Option<i64> },
    /// 試用版轉正：現行換成它、試用清空。`replaced` 是原本的現行版。
    Promoted { replaced: i64 },
    /// 成為試用版；`current` 是現行版，`replaced` 是被蓋掉的前一個試用版。
    Trial { current: i64, replaced: Option<i64> },
    /// 跟現行版同一份，沒記。
    SameAsCurrent,
    /// 帶 `trial` 而跟試用版同一份，沒記。
    SameAsTrial { current: i64 },
}

/// 取消試用的結果：取消的是第幾版、現行是第幾版。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dropped {
    pub name: String,
    pub dropped: i64,
    pub current: i64,
}

/// 發布、取消試用不收的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TableRefusal {
    /// 這個表名還沒有現行版，不能先發試用版。
    NoCurrent,
    /// 帶 `trial` 而內容跟現行版一樣。
    TrialIsCurrent,
    /// 取消試用，但沒有試用版。
    NoTrial,
}

/// `table_publishes.role` 的三種寫法：成為現行版（含試用轉正）、成為試用版、取消試用。
/// 資料檔 010 的 CHECK 收同一組字（`tests/store_open.rs` 從升級後的資料檔讀出來逐字比）。
pub const PUBLISH_ROLES: [&str; 3] = ["current", "trial", "drop_trial"];

/// 改版工作 list 那格列出的一件舊工作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    pub target: JobId,
    pub from_version: i64,
    pub from_fp: String,
    /// 列出那一刻那件的整份狀態（判斷的依據）。
    pub listed: Job,
    /// 那時停的格子名。
    pub cell: Option<String>,
    /// 列出那一刻 AI 正在跑：不給 AI 判。
    pub running: bool,
    /// 給你看的原因（補判列到又在跑的那件寫為什麼照舊版）；沒有是 `None`。
    pub problem: Option<String>,
}

/// 改版工作 list 那格遇到存的狀態讀不出來、這次跳過沒判也沒換的一件舊工作（記進 `upgrades.skipped`，
/// JSON 長相 `{job, title, raw}` 就是網頁改版報告面板 `skipped` 的一筆）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skipped {
    pub job: JobId,
    pub title: String,
    /// 錯誤原文。
    pub raw: String,
}

/// 改版工作 check 那格記下的一件判斷。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemVerdict {
    pub target: JobId,
    /// `VERDICTS` 其中一個。
    pub verdict: &'static str,
    pub back_to: Option<String>,
    pub reason: String,
    /// 拿不準時的做法，JSON 陣列原文；沒有是 `None`。
    pub choices: Option<String>,
    /// 判了兩次都做不到、改成拿不準的原因；沒有是 `None`。
    pub problem: Option<String>,
}

/// check 那格交回什麼：過（帶要不要停下給你看）或不過（帶退回給 AI 的原因）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckResult {
    Pass { stop: bool },
    Fail { reason: String },
}

/// 改版工作三格程式動作的寫入：每一種都把那一格的結果（交回的事）跟要記的東西寫進同一筆交易，
/// 改版工作那一件換了執行編號、已經結束時整筆不收（`Refused`）。規則在 `apply.rs` 的 `upgrade`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpgradeWrite {
    /// list：記列出的每件（已經記過的不重記）、讀不出來跳過的（記過就不改）、
    /// AI 不用判時記一句話；交回 `judge`。
    List {
        job: JobId,
        run: u64,
        items: Vec<NewItem>,
        skipped: Vec<Skipped>,
        summary: Option<String>,
        judge: i64,
    },
    /// check：不過的每件記下這次進格（`entry`，同一次進格只記一次）與原因；全部過時記每件判斷與一句話。
    Check {
        job: JobId,
        run: u64,
        entry: u32,
        failed: Vec<(JobId, String)>,
        verdicts: Vec<ItemVerdict>,
        summary: Option<String>,
        result: CheckResult,
    },
    /// apply：照判斷逐件換，換過的不再換；這次沒停下、停下後由編輯器裡的 AI 代核、或你退回後重判全判得出來的，又有判過或跳過的件時，同一筆寫一則系統通知。
    Apply { job: JobId, run: u64 },
}

impl UpgradeWrite {
    pub fn job(&self) -> JobId {
        match self {
            UpgradeWrite::List { job, .. }
            | UpgradeWrite::Check { job, .. }
            | UpgradeWrite::Apply { job, .. } => *job,
        }
    }
}

/// 改版寫入成功後：改版工作那一件的樣子，與這次被換的每件（工作, 換完的修改次數）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradeDone {
    pub applied: Applied,
    pub switched: Vec<Changed>,
}

/// 一件改版工作（`upgrades` 那一列）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradeRow {
    pub job: JobId,
    pub table: String,
    pub to: i64,
    /// 不是 `None` 就是 list 那格做完了（分「沒有列出」與「還沒列出」）。值沒有別的用處：
    /// 以前記的是要不要先停下給使用者看，現在一律記 0，停不停只看有沒有拿不準的（`engine/upgrade.rs` 的 `check`）。
    pub preview: Option<bool>,
    pub summary: Option<String>,
    /// 開這件的那一刻。補判從這一刻照時鐘算 `AGAIN_WAIT`。
    pub at: Millis,
    /// 這件是補判，補的是哪一件改版工作；一般改版是 `None`。
    pub again_of: Option<JobId>,
    /// list 那格跳過的讀不出來的件；還沒列或沒有是空的。
    pub skipped: Vec<Skipped>,
}

/// 補判最多等要再判的那幾件停下多久（從開補判那一刻照時鐘算，控制程式關著的時間也算）：24 小時。
/// 到了不再等，還在跑的照舊版、報告附手動換的指令。README「步驟表改版」寫同一個數。
/// 為什麼是 24 小時：2026-12-15 使用者選的做法（另兩個是當場叫停正在跑的 AI 換過去、不處理），一天內多半會停在關卡。
/// 什麼時候改：連著好幾格都是 AI、等滿 24 小時才照舊版走的情況變多時，改評估「當場叫停」，不是單純把數字調大。
pub const AGAIN_WAIT: Millis = 24 * 60 * 60 * 1000;

/// 改版工作列出的一件（`upgrade_items` 那一列）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemRow {
    pub target: JobId,
    pub from_version: i64,
    pub from_fp: String,
    /// 列出那一刻的狀態，JSON 原文。
    pub listed: String,
    pub cell: Option<String>,
    pub verdict: Option<String>,
    pub back_to: Option<String>,
    pub reason: Option<String>,
    pub choices: Option<String>,
    /// 哪幾次進 check 那格時這件不過。
    pub failed_at: Vec<u32>,
    pub problem: Option<String>,
    pub outcome: String,
    pub switch_id: Option<i64>,
    /// 拿不準時你選的做法代號（`choices` 裡的 `key`）；沒選是 `None`。
    pub picked: Option<String>,
    /// 做法是編輯器裡的 AI 替你選的；沒選、你自己選的是 `false`。
    pub picked_by_editor: bool,
    /// 這件要等它停下由補判再判一輪（列出時 AI 正在跑、判斷後動過沒換；apply 那格記）。
    pub again: bool,
    /// 你在核准前按〔判錯了，退回〕把這件留在舊版（`keep_upgrade` 記）：核准時不管 AI 怎麼判都不換。
    pub kept_by_you: bool,
}

/// 改版工作停在「先看 AI 怎麼判」那關時，替一件拿不準的舊工作選做法（核准時才照它換）。
/// `seen` 是改版工作的修改次數；選了不加修改次數（網頁格式 B67），同一個數字可以連選好幾件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickAct {
    pub upgrade: JobId,
    pub job: JobId,
    pub choice: String,
    pub seen: i64,
    pub by: By,
    /// 編輯器裡的 AI 替你選的（同 `Act::editor`）：記在 `picked_by_editor`，不能改你自己選過的。
    pub editor: bool,
}

/// 改版工作停在「先看 AI 怎麼判」那關時，把一件 AI 判要換的舊工作留在舊版（網頁 B61〔判錯了，退回〕）。
/// `seen` 是改版工作的修改次數；留了不加修改次數（跟選做法一樣），同一個數字可以連按好幾件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeepAct {
    pub upgrade: JobId,
    pub job: JobId,
    pub seen: i64,
    pub by: By,
}

/// 核准前能不能把這件留在舊版（網頁 B61）：結果還是列出（`listed`，還沒換也不是列出時在跑）、
/// AI 判換新版（接著走或退回重做；照舊做完的不用留、拿不準的用選做法）、還沒留過。
/// 寫入那邊（`apply.rs` 的 `keep_upgrade`）與網頁面板畫不畫 B61 都問這裡；不行回給人看的原因。
pub fn keepable(
    outcome: &str,
    verdict: Option<&str>,
    kept_by_you: bool,
) -> Result<(), &'static str> {
    if outcome != ITEM_OUTCOMES[0] {
        return Err("這件已經有結果（或列出時 AI 正在跑），不能留");
    }
    if kept_by_you {
        return Err("這件已經留在舊版了");
    }
    match verdict.and_then(Verdict::parse) {
        Some(Verdict::MoveOn | Verdict::MoveBack) => Ok(()),
        Some(Verdict::KeepOld) => Err("AI 已經判照舊做完，不用留"),
        Some(Verdict::Unsure) => Err("這件拿不準，用選做法決定"),
        None => Err("AI 還沒判這件"),
    }
}

/// 一則回報（`reports` 那一列）。第 4 關只有改版做完的系統通知，`job` 是空的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportRow {
    pub id: i64,
    pub job: Option<JobId>,
    pub title: String,
    pub gist: Option<String>,
    pub body: String,
    pub at: Millis,
    pub seen_at: Option<Millis>,
}

/// 把改版工作換過的一件換回去：照那件改版紀錄的換版那一筆，回到換之前停的那一格。
/// `seen` 是被換那件舊工作的修改次數。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoAct {
    pub upgrade: JobId,
    pub job: JobId,
    pub why: Words,
    pub seen: i64,
    pub by: By,
}

/// 舊工作換到步驟表另一版的換法（規則在 `foreman_core::switch`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SwitchHow {
    /// 照新版、從同名的格子接著走。
    MoveOn,
    /// 換到新版、退回 `to` 那格重做。
    MoveBack { to: String },
}

/// 一次「把這件工作換到同一張表的第 `to` 版」。`seen` 是判斷時看到的修改次數，程式送的也帶：
/// 判斷時看到的跟換的那一刻不同就不收，免得照過期的判斷換。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchAct {
    pub job: JobId,
    pub to: i64,
    pub how: SwitchHow,
    pub why: Words,
    pub seen: i64,
    pub by: By,
}

/// 一次「把最後那次換版原樣換回」。只在換過去之後還沒動過時收。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchBack {
    pub job: JobId,
    pub why: Words,
    pub seen: i64,
    pub by: By,
}

/// 一次「改統籌工作底下的安排」（規則在 `rearrange.rs`）。`seen` 是那件的修改次數。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RearrangeAct {
    pub job: JobId,
    pub how: Rearrange,
    pub why: Words,
    pub seen: i64,
    pub by: By,
    /// 編輯器裡的 AI 下的（同 `Act::editor`）：等過的那件被放棄之後，不能改成什麼都不用等；
    /// 它收到統籌工作底下的，計畫不由先前的勾代過。
    pub editor: bool,
}

/// 改哪一種。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Rearrange {
    /// 從統籌工作底下拿出來，自己接著走。
    Detach,
    /// 收到統籌工作 `under` 底下（規則在 `attach.rs`）。
    Attach { under: JobId },
    /// 還沒開始的改要等誰：`after` 多等的、`not_after` 不等的。
    Wait {
        after: Vec<JobId>,
        not_after: Vec<JobId>,
    },
}

/// 沒收的是哪一種（`StoreError::RearrangeRefused` 挑句子用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RearrangeWhat {
    Detach,
    Attach,
    Wait,
}

/// 放著等什麼。前兩種要使用者說不等了，後兩種程式看得出來。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitOn {
    /// 等外部：等誰。
    Outside(String),
    /// 等使用者通知：等到什麼時候。
    Notice(String),
    Date(Millis),
    Job(JobId),
}

/// 放著等、不再等、條件到了（規則在 `waits.rs`）。`seen` 是那件的修改次數。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitWrite {
    Set {
        job: JobId,
        seen: i64,
        on: WaitOn,
    },
    Clear {
        job: JobId,
        seen: i64,
    },
    /// 巡查看到條件到了；寫入那筆再驗一次。
    Arrive {
        job: JobId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitDone {
    Applied(Box<Applied>),
    /// 條件到了，額度或開關不准自己開始；`noted` 是這次才記下到了的時間。
    Held {
        noted: bool,
    },
}

/// 「條件到了自己開始」的兩個開關與 7 天用量的讀數（規則在 `pace.rs`）。
#[derive(Debug, Clone, PartialEq)]
pub enum PaceWrite {
    StartWhenMet(bool),
    IgnorePace(bool),
    /// 讀到一份；`read_at` 是那份讀數自己的時間，不是現在。
    Read {
        account: String,
        used: f64,
        expected: Option<f64>,
        read_at: Millis,
    },
    /// 這次讀不到。
    Missed {
        why: String,
    },
}

/// `job_switches.how` 的三種寫法：照新版接著走、退回重做、換回。資料檔 011 的 CHECK 收同一組字
/// （`tests/store_open.rs` 從升級後的資料檔讀出來逐字比）。
pub const SWITCH_HOWS: [&str; 3] = ["move_on", "move_back", "undo"];

/// 一個發布過的表名現在的樣子，給 `foreman table list`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRow {
    pub name: String,
    pub current: TableVersion,
    pub trial: Option<TableVersion>,
}

/// 一個發布過的表名跟某一份內容對起來的樣子（`Reader::table_mark`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableMark {
    pub current: i64,
    /// 現行版最近一次成為現行版的時間。
    pub current_at: Millis,
    pub trial: Option<i64>,
    /// 那份內容登記成第幾版；沒登記過是 `None`。
    pub this: Option<i64>,
    /// 那份內容當過現行版沒有；只試用過不算。
    pub was_current: bool,
}

/// 登記的一版：第幾版、步驟表的格式號、用它開的還沒結束的工作件數。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableVersion {
    pub version: i64,
    /// 凍結內容讀不回來時是 `None`。
    pub format: Option<u32>,
    pub open_jobs: i64,
}

/// 讀回來的一件工作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRow {
    pub id: JobId,
    /// 工作這一列每改一次加 1（一件事連走幾格只加一次）；開工作時是 1。
    /// 不該讓它動的資料放別張表，資料檔自己擋（002 的 jobs_write_bumps_version）。
    pub version: i64,
    pub project: String,
    pub title: String,
    /// 開工作那一刻凍結的步驟表的指紋。
    pub fingerprint: String,
    /// 這件工作的整份狀態。
    pub job: Job,
    /// 要等的工作，照編號排。
    pub waits: Vec<JobId>,
    pub not_before: Option<Millis>,
    pub waiting_since: Option<Millis>,
    /// 子工作：誰開的、從那件的第幾格開的。
    pub parent: Option<(JobId, usize)>,
    /// 子工作：父工作哪一次執行開的、清單第幾件（從 0 起）。有值時 `parent` 一定有值。
    pub batch: Option<(u64, u32)>,
    pub moved_from: Option<String>,
    /// 去處、什麼時候換到這個去處、這次進本週後按過〔開始〕沒有。
    pub place: Place,
    pub place_since: Millis,
    pub started: bool,
    pub created_at: Millis,
    /// 版本號最後一次加一的時間（畫面的 `changed_at` 從這裡來）。
    pub updated_at: Millis,
    /// 主線名；沒有是 `None`。
    pub stream: Option<String>,
    /// 放棄原因；只有放棄的才有。升級前就取消的、關卡退回變取消的沒有。
    pub dropped_reason: Option<String>,
    /// 被併進哪件；只有併進的才有。
    pub merged_into: Option<JobId>,
    /// 開工作時給的目標、說明、風險的理由；沒給的是 `None`。
    pub purpose: Option<String>,
    pub about: Option<String>,
    pub risk_why: Option<String>,
    /// 對應的 GitHub 工作單。
    pub issue: Option<i64>,
    /// 要懂到多深（`foreman_core::said::DEPTH`）；沒標是 `None`。
    pub depth: Option<String>,
    /// 從哪件開出來的（重新開啟時另開的那件）。
    pub came_from: Option<JobId>,
    /// 是哪一種工作（`foreman_core::card::WORK_TYPES`）；第 46 版以前開的、表沒寫又沒給的是 `None`。
    pub work_type: Option<String>,
    /// 給人看的編號（`C1004`，見 `codes.rs`）；還沒編到是 `None`，印的時候用 `id`。
    pub code: Option<String>,
}

impl JobRow {
    /// 使用者自己寫過的字：標題、目標、說明，加上鎖住的完成條件（他核准過或親手改的，重寫計畫時要逐字照抄）。裡面出現過的詞不算黑話。
    pub fn own_words(&self) -> String {
        let more = [&self.purpose, &self.about];
        let more = more.into_iter().flatten().map(String::as_str);
        let locked =
            (self.job.criteria.locked.iter()).flat_map(|l| l.items.iter().map(String::as_str));
        let all: Vec<&str> = (std::iter::once(self.title.as_str()).chain(more))
            .chain(locked)
            .collect();
        all.join("\n")
    }
}

/// 讀一件工作的結果：讀得出來，或讀不出來（只壞這一件，其他件照常）。
/// 「讀不出來」不存進資料檔，每次讀的時候現算：程式換版後舊的凍結表可能過不了新版的檢查，
/// 沒人碰的工作也要在讀的時候被發現。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    Ok(Box<Readable>),
    Unreadable(Box<Unreadable>),
}

/// 讀得出來的一件工作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readable {
    pub row: JobRow,
    /// 讀回來的凍結步驟表；做完、取消的工作判等你不讀回（它們不會再等你，也不收任何回應），是 `None`。
    /// 做完的只為進度格另讀一次，讀壞不連累，也不放進這一欄。
    pub table: Option<Table>,
    /// 要不要你出手；不要是 `None`。
    pub you: Option<You>,
    /// 進度格；步驟表沒標進度段、取消的、或做完但表讀不回來，是 `None`。
    pub progress: Option<Progress>,
    /// 停在標「等你按開始」的關卡（畫面 `approved_waiting_start`）。不看去處：不在本週時給不給 true 由組畫面那層決定。
    pub waiting_start: bool,
    /// 停在收尾時剩下的事怎樣；其他時候是 `None`。
    pub wrap_up: Option<WrapUp>,
}

/// 要你出手的事，加上從何時開始等你。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct You {
    pub need: YouNeed,
    /// 停下等你：轉進等你那次寫入的時間；選一個：這次執行最早那題被問的時間。
    pub since: Option<Millis>,
    /// 另一個 AI 在查這次停下、查完可能由程式自己處理：先不列給你，藏到幾點、藏到哪一刻結束（`checkup::hidden_until`）。
    /// 只有停下出錯（`Waiting::Failed`）才可能有值；本來就馬上列給你的是 `None`。
    pub hidden: Option<checkup::Hidden>,
}

impl You {
    /// 現在還在「先不列給你」的期間：網頁把它放在做組（`checking`）、通知不算、`job list` 不說等你，都問這一支。
    pub fn checking(&self, now: Millis) -> bool {
        self.hidden.is_some_and(|h| h.checking(now))
    }

    /// 藏過、現在列出來了的那一刻（畫面判「新的」要看）；沒藏過、還在藏是 `None`。
    pub fn listed_at(&self, now: Millis) -> Option<Millis> {
        self.hidden.and_then(|h| h.listed_at(now))
    }
}

/// 讀不出來的一件工作：直接存在 `jobs` 表上的欄位照原樣給（欄位名就是表的欄位名），加上錯誤。
/// 要從狀態算的都不給。`tests/store_read_each.rs` 拿轉成 JSON 的鍵對 `jobs` 表的欄位，表多一欄沒跟上就紅。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unreadable {
    pub id: JobId,
    pub version: i64,
    pub project: String,
    pub title: String,
    pub fingerprint: String,
    pub waiting_since: Option<Millis>,
    pub not_before: Option<Millis>,
    /// 父工作兩欄照原樣給：壞的可能就是它們。
    pub parent_job: Option<JobId>,
    pub parent_step: Option<i64>,
    pub parent_run: Option<i64>,
    pub parent_index: Option<i64>,
    pub moved_from: Option<String>,
    pub created_at: Millis,
    pub updated_at: Millis,
    /// 去處照存的原文給：壞的可能就是它。
    pub place: String,
    pub place_since: Millis,
    pub started: bool,
    pub stream: Option<String>,
    pub dropped_reason: Option<String>,
    pub merged_into: Option<JobId>,
    pub purpose: Option<String>,
    pub about: Option<String>,
    pub risk_why: Option<String>,
    /// 對應的 GitHub 工作單。
    pub issue: Option<i64>,
    /// 要懂到多深（`foreman_core::said::DEPTH`）；沒標是 `None`。
    pub depth: Option<String>,
    /// 是哪一種工作（`foreman_core::card::WORK_TYPES`）；沒標是 `None`。
    pub work_type: Option<String>,
    /// 從哪件開出來的。
    pub came_from: Option<JobId>,
    /// 開工作時挑的子專案；沒挑的是 `None`（照標題現算，見 `store/subproject.rs`）。
    pub sub: Option<String>,
    /// 給人看的編號；還沒編到是 `None`。存在 `job_codes`，不是 `jobs` 的欄位。
    #[serde(skip)]
    pub code: Option<String>,
    /// `BadState`、`BadSnapshot`、`NoSuchSnapshot` 三種之一；畫面的錯誤原文是它印出來的那句。
    #[serde(skip)]
    pub error: StoreError,
}

/// 誰讓這次寫入發生。人按的兩種一定帶他看到的版本號，組不出沒帶的；資料檔裡寫 web、cli、program。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    /// 網頁按的；`seen` 是他畫面上那件工作的版本號。
    Web { seen: i64 },
    /// 指令下的；`seen` 是指令讀到那件工作時的版本號（不是送出前再讀一次，那樣永遠對得上）。
    Cli { seen: i64 },
    /// 程式自己（工人回報、巡查）：不比版本號，靠事件裡的執行編號擋。
    Program,
    /// 使用者在編輯器親口說了、那段對話的 AI 替他按的；`id` 是核對過那句話記下的那一列（`spoken` 表）。
    /// 歷史記成指令（`Cli`）：記成網頁的話，AI 補的退回原因會被當成他在面板說的（`sorted.rs` 的 `pressed`）。
    Spoken { seen: i64, id: i64 },
}

impl Actor {
    /// 帶來的版本號；程式送的是 `None`。
    pub fn seen(&self) -> Option<i64> {
        match self {
            Actor::Web { seen } | Actor::Cli { seen } | Actor::Spoken { seen, .. } => Some(*seen),
            Actor::Program => None,
        }
    }

    /// 誰（不帶版本號）；資料檔裡的寫法見 `By::as_str`。
    pub fn by(&self) -> By {
        match self {
            Actor::Web { .. } => By::Web,
            Actor::Cli { .. } | Actor::Spoken { .. } => By::Cli,
            Actor::Program => By::Program,
        }
    }
}

/// 誰，不帶版本號：開工作沒有舊版本可比，用這個；歷史 `history.actor` 也只記到這一層。
/// 資料檔 002 的 CHECK 收同一組字（`tests/store_open.rs` 從升級後的資料檔讀出來逐字比）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Web,
    Cli,
    Program,
}

impl By {
    pub const ALL: [By; 3] = [By::Web, By::Cli, By::Program];

    /// 資料檔 `history.actor` 裡的寫法；三個字只寫在這裡。
    pub fn as_str(self) -> &'static str {
        match self {
            By::Web => "web",
            By::Cli => "cli",
            By::Program => "program",
        }
    }

    /// 資料檔裡的寫法讀回來；不認得回 `None`。
    pub fn parse(s: &str) -> Option<By> {
        By::ALL.into_iter().find(|b| b.as_str() == s)
    }
}

/// 一張 PR 在資料檔裡的樣子（`prs` 那一列的號碼、網址、這一版、狀態），也是 GitHub 那幾個動作交回的。
/// `updated_at` 只有派工單裡有（資料檔記的時間）；交回時是空的，寫入時用寫入那一刻。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrSaid {
    pub number: i64,
    pub url: String,
    pub head: String,
    /// `prs.state` 那五個字其中一個（`checking`、`mergeable`、`merged`、`draft`、`closed`）。
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<Millis>,
    /// `head` 是合併那格自己把主分支併進來做出的那一版：真的才把它寫進資料檔的 `prs.carried_head`，假的不動那一欄。
    /// 從資料檔讀出來的（`Reader::pr_row`）一律是假：要知道同意過哪幾版看 `approved_heads`。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub carried: bool,
    /// PR 裡不是控制程式推的提交（舊的在前）：`Some` 整份換掉資料檔的 `prs.others`，`None` 不動那一欄。
    /// 從資料檔讀出來的（`Reader::pr_row`）一律是 `Some`，所以派工單自然帶著上次的清單。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub others: Option<Vec<OtherCommit>>,
    /// `head` 就是控制程式自己最後做出來的那一版：只有等檢查判過的那一刻填真（`wait_ci.rs`），其他交回的、
    /// 從資料檔讀出來的（`Reader::pr_row`）一律是假。每次交回都整個換掉資料檔的 `prs.latest`，不沿用舊值。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub latest: bool,
    /// GitHub 上沒有 `head` 完整的檢查結果（沒開機器跑、或專案沒有自動檢查）、是靠這台電腦的結果判過的：只有等檢查判綠的那一刻填真（`wait_ci.rs`），其他交回的、
    /// 從資料檔讀出來的（`Reader::pr_row`）一律是假。每次交回都整個換掉資料檔的 `prs.local_only`，不沿用舊值。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_only: bool,
    /// `head` 比使用者同意的那一版只多了主分支的內容與解衝突的那幾處：只有等檢查判綠的那一刻可能有值
    /// （`github/since_agreed.rs`），其他交回的、從資料檔讀出來的一律是 `None`。每次交回都整個換掉資料檔的 `prs.resolved`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<Box<Resolved>>,
    /// 改到專案指定「一定要使用者本人按〔合併〕」的檔與其他把關檔：只有等檢查判綠的那一刻可能有值（`github/merge.rs` 的 `only_you_in`），
    /// 其他交回的、從資料檔讀出來的一律是 `None`。每次交回都整個換掉資料檔的 `prs.only_you`；
    /// 例外是交回已合併、這裡又是 `None` 的，留著原本的（`apply.rs` 的 `write_pr`），合併後才列得出動到哪些把關檔。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_you: Option<Box<OnlyYou>>,
}

/// PR 那一版改到專案指定要使用者本人按〔合併〕的檔，與本人按過的那一下蓋不蓋得到這一版。
/// 等檢查那格算好存著，合併那關照它停（`store/grant.rs` 的 `waits_for_your_press`）；合併那格自己再算一次，不讀存的。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlyYou {
    /// 改到的檔，最多 `only_you::SHOWN` 個。
    pub files: Vec<String>,
    /// 全部改到幾個。
    pub total: usize,
    /// 本人按〔合併〕時看到的那一版，而且蓋得到這一版（就是它，或程式從它接著併主分支做出的）；蓋不到是 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressed: Option<String>,
    /// 這一版改到的把關檔：上面那些指定的檔、登記的檢查腳本、`.github/` 底下的，最多 `only_you::SHOWN` 個。
    /// 專案沒登記清單也算。不拿來判停不停（停不停只看 `files`），合併後給「剛做完」那行列出來（`Snap::handed_over`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watched: Vec<String>,
    /// 把關檔全部改到幾個。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub watched_total: usize,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde 的 skip_serializing_if 一定傳參考"
)]
fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// 程式重算一次「使用者同意的那一版」跟主分支怎麼合，認得 PR 那一版只多了解衝突的那幾處（怎麼認見 `github/since_agreed.rs`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolved {
    /// 使用者同意的那一版。
    pub from: String,
    /// 比的是 PR 的哪一版。
    pub at: String,
    /// 併進來的主分支到哪個提交。
    pub main: String,
    pub places: Vec<ResolvedIn>,
}

/// 這台電腦最近一次檢查，結論是過（`Reader::last_full_local`）；只挑一部分的那種 `picked` 是 true。等檢查與合併碰到 GitHub 沒開機器時看它能不能代替
/// （`engine/program/github/local_pass.rs`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalPass {
    /// 跑的是哪一顆提交。推上去之前會壓成一顆，編號會變、內容不變，所以拿它比內容，不比編號。
    pub head: String,
    pub total: i64,
    pub skipped: i64,
    /// 第一次紅、單獨重跑才過的有幾個。
    pub flaky: i64,
    /// 這次改到登記的檢查腳本：跑的是主分支那版。
    pub script_changed: bool,
    /// 那次開跑之後專案重新登記過（或查不到那次執行）：跑的可能不是現在登記的那支。
    pub re_registered: bool,
    /// 跑完的時間。
    pub at: Millis,
    /// 那次腳本留給 GitHub 跑的關名（`checks.left_to`）：有名字就是只查了排版與語法、沒跑測試，不能代替 GitHub 的檢查。
    /// 空的是什麼都沒留（含舊資料與合併那格的重跑）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
    /// 那次只跑了專案登記的 `pick` 挑出來的那幾類（`checks.full = 0`），整套沒跑：過了也不能代替 GitHub 的檢查，
    /// 等檢查那格照「只查了排版和語法」那樣處理（`local_pass::Not::OnlyPicked`）。沒寫（舊的派工單）當整套。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub picked: bool,
}

/// 這台電腦最近一次整套檢查，結論是沒過（`Reader::last_full_local`）：等檢查那格看內容一樣就直接退給 AI。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalRed {
    /// 跑的是哪一顆提交，用法同 `LocalPass`。
    pub head: String,
    /// 還紅的測試名；腳本沒交出結果是空的。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// 同 `LocalPass`。
    pub re_registered: bool,
}

/// PR 裡一個不是控制程式推的提交：沒經過推上去前那道金鑰檢查，審過沒看 `seen`（怎麼認見 `engine/program/github/others.rs`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtherCommit {
    pub sha: String,
    /// 提交說明的第一段，最多 200 個字。外面來的文字，只能當純文字顯示。
    pub title: String,
    /// 已經收進控制程式那份、重新取回過，之後一定走過審程式才回得到合併（怎麼算見 `github/others.rs` 檔頭）。
    /// 沒寫（舊資料、不會收的表）當沒審過。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub seen: bool,
    /// 改到哪些檔（跟第一個上一個比，最多 20 個，控制字元換成空白；兩個上一個的留空）。只給題目用。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// `files` 沒列完。不記還有幾個：幾個提交改到同一個檔時，加起來會多算。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

/// 一次「這件工作發生了一件事」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Act {
    pub job: JobId,
    pub event: Event,
    pub actor: Actor,
    /// 跟這件事一起交的文字、短句、示意圖：同一筆寫入，事件被拒就不寫（`apply.rs` 的 `write_said`）。只有程式送的才有。
    pub said: Option<said::Said>,
    /// GitHub 那幾格看到的 PR：同一筆寫進 `prs`（沒有那列就新增，有就只改號碼、網址、這一版、狀態），事件被拒就不寫。
    /// 不動你按〔合併〕時看到的那一版（`approved_head`）；`carried_head` 只在 `carried` 是真時寫（寫成 `head`）。只有程式送的才有。
    pub pr: Option<PrSaid>,
    /// 查專案那格查到的：同一筆記在專案上（`probe.rs` 的 `write`），事件被拒就不記。只有程式送的才有。
    pub probed: Option<probe::ProbeSaid>,
    /// 人按的時候看到的是哪一份（計畫、示意圖、PR 那一版）：`apply.rs` 的 `apply_in` 在同一筆交易比，
    /// 對不上回 `Stale`。程式送的一律 `None`。
    pub check: Option<Check>,
    /// 你在〔對話〕說的一句，跟這件事同一筆存（AI 格子失敗停下時按〔送出〕＝存這句＋重試）；事件被拒就不存。
    pub you_said: Option<String>,
    /// 這次執行讀到了哪幾句、AI 說的話、在做什麼：巡查收結果那輪最後讀一次，跟結果同一筆寫（`store/chat.rs`），
    /// 不然 AI 讀到、交結果、結束落在同一秒時那句會一直算沒送到。事件被拒時巡查另外記（`Ledger::Chat`）。
    pub chat: Option<chat::RunChat>,
    /// 這一格跑的時候盯著的檔變了：頁頂那一句，跟「停下」同一筆開提醒（`ALERT_GUARD_CHANGED`）；事件被拒就不開。
    pub changed: Option<String>,
    /// 這一格照紀錄還原控制程式那份時另存了提交：頁頂那一句，同一筆開提醒（`ALERT_PUT_BACK`）；事件被拒就不開。
    pub put_back: Option<String>,
    /// 合併卡上看到的最後一句是哪一句（`chat` 表的編號）：會合進去的那一下，這句與更早的，還沒有 AI 照做的算你說不用了、沒有人分過的算你看過了
    /// （`apply.rs` 的 `words_left`）。只有網頁帶。
    pub words_seen: Option<i64>,
    /// 編輯器裡的 AI 下的（指令那兩頭照 `who` 認出來填，不看送的一方自己說的）。核准、退回只准它在改版工作停在
    /// 「先看 AI 怎麼判」那關時下（`apply.rs` 的 `for_you_at_look`）。
    pub editor: bool,
    /// 網頁〔方向對〕帶的：卡上畫了「計畫審過就直接做」那行字，按下去同一筆照標籤勾上〔計畫審過就直接做〕
    /// （`grant.rs` 的 `tick_by_label`）。不該勾時整筆不收。只有網頁帶。
    pub plan_pass: bool,
}

impl Act {
    /// 只有一件事、沒有一起交的東西。
    pub fn new(job: JobId, event: Event, actor: Actor) -> Act {
        Act {
            job,
            event,
            actor,
            said: None,
            pr: None,
            probed: None,
            check: None,
            you_said: None,
            chat: None,
            changed: None,
            put_back: None,
            words_seen: None,
            editor: false,
            plan_pass: false,
        }
    }
}

/// 寫成功之後這件工作的樣子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Applied {
    pub version: i64,
    pub job: Job,
    pub place: Place,
    pub started: bool,
}

/// 歷史裡的一筆。同一次寫入的幾筆 `version`、`actor`、`at` 一樣。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRow {
    /// 這件工作的第幾筆，從 1 起。
    pub seq: i64,
    pub at: Millis,
    /// 這一筆屬於哪一次寫入（寫完後的版本號）。
    pub version: i64,
    /// `web`、`cli`、`program`。
    pub actor: String,
    pub note: Note,
}

/// 記帳的寫入。都不碰 `jobs`、版本號不加（工人每幾秒回報一次，要是加版本號，使用者按什麼都會被擋成畫面過期）。
/// 平常不發通知；「在不在」翻面、重試那欄變了發那件，記模型時開了提醒發整頁。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ledger {
    /// 借給一個工人（單位名）、幾點前要回報；同時標成在。再記一次無害。
    /// `proc` 是那個工人的主程序（起了之後問系統得到的）；`None` 不動已經記的。
    Lend {
        worker: String,
        lease_until: Millis,
        proc: Option<ProcId>,
    },
    /// 工人回報還活著：期限延後、記 AI 最後一次有輸出的時間（`None` 是這次沒有新輸出）。
    Renew {
        lease_until: Millis,
        last_output_at: Option<Millis>,
        /// 背景程式重試時的「卡在哪」原文（`RetryNote`，執行資料夾的 `retry.json`）；檔不在是 `None`，照樣蓋掉（清成空的）。
        retry: Option<String>,
    },
    /// 確認工人不在了。
    Gone,
    /// 這次執行起 AI 前讀到的訂閱帳號。只在帳號欄還空著時寫：一次執行記的是開始時的帳號，
    /// 跑到一半被切帳號工具換掉也不改（換成哪個記在執行資料夾，`worker/account_switch.rs`）。不變量放在寫入那句 SQL（`coalesce`），不靠呼叫的一方先讀再判；
    /// 改成直接蓋掉 tests/store_runs.rs「帳號記上就不變」那列會紅。
    Account { account: String },
    /// 這次執行 AI 開場時報的模型，與那一格步驟表寫的模型（沒寫是 `None`）。只在還空著時寫，之後不改。
    /// 真的寫了才跟「同一個寫法上一次用的」比，不同就在同一筆交易開一則提醒
    /// （`ALERT_MODEL`；這次開始之後你才看過收掉的同一種換法不再開）。
    Model {
        model: String,
        asked: Option<String>,
    },
    /// 這件工作的產出資料夾（絕對路徑）：巡查第一次要放產出時建好資料夾才記。一件工作一記就不變（寫入那句 SQL
    /// `ON CONFLICT DO NOTHING`，不靠呼叫的一方先讀）；記過了照樣回成功，呼叫的一方重讀一次、以資料檔的為準。
    OutputDir { dir: String },
    /// 這次放進產出資料夾最上層的檔（`worker/outputs.rs` 的 `place_files` 回的）。同一個檔名記過的整列換成這次的
    /// （AI 重交、蓋掉了那份）；沒放到的檔名不動。放好才記：記帳前被砍，下次放時認得出是自己放的（硬連結同一份）。
    OutputFiles { files: Vec<PlacedFile> },
    /// 這次執行讀到了哪幾句、AI 說的話、在做什麼（`store/apply.rs` 的 `write_run`）。讀到與 AI 說的話在執行結束後也寫
    /// （那是已經發生的事）；在做什麼只寫還沒結束的那一列。
    Chat(chat::RunChat),
}

/// 頁頂提醒（`alerts` 表）的種類。新首頁 `upgrade` 那種放 `upgrade_raw`，其他放 `health`（`web/data`）。
/// 帳號撞額度停下：`subject` 是帳號。
pub const ALERT_ACCOUNT: &str = "account";
/// Claude Code 新版沒過檢查、正在用的那份退回上一個這類（控制程式開著時看版本的那一塊寫）：`subject` 一律空字串，同時只開一則。
pub const ALERT_CLAUDE_CHECK: &str = "claude_check";
/// 換新版控制程式前的試跑沒過（`foreman selfcheck` 經通道交給開著的控制程式寫）：`subject` 一律空字串。
pub const ALERT_UPGRADE: &str = "upgrade";

/// 等 10 秒的選擇（`held`）到時送不出去：`subject` 是 `held:<那一筆的編號>`，每筆各一則。
/// 那件之後任何一次讓版本號加一的寫入同一筆收掉（`apply.rs` 的 `write`），一直沒動的 7 天後巡查收掉。
pub const ALERT_HELD_REFUSED: &str = "held_refused";
/// 某一格跑的時候盯著的檔變了（`guard/prints.rs`）：`subject` 是工作編號，一件一則，跟「停下等你」同一筆開。
/// 那件離開「停下等你」（再試、送回去修、放棄）的那一筆收掉（`apply.rs` 的 `write`）；改標題、改完成條件不收。
pub const ALERT_GUARD_CHANGED: &str = "guard_changed";
/// 步驟表同一個寫法實際用的模型換了一版：`subject` 是 `<寫法>|<舊版>|<新版>`，每種換法各一則、時間各自對。
/// 你按〔全部看過〕就收掉（`MarkAct::SeenAll`）。
pub const ALERT_MODEL: &str = "model";
/// 檢查之後還原控制程式那份時，另存了原本那版的提交（`workspace/rerun_mark.rs`）：`subject` 是 `<工作編號>|<執行編號>`，
/// 每次各一則。你按〔全部看過〕就收掉。工作照樣往下走，所以不像上面那種跟著工作的狀態收。
pub const ALERT_PUT_BACK: &str = "put_back";
/// 每天的備份沒做成、卡住、或沒設定放哪（`backup_daily.rs`）：`subject` 一律空字串。做成就收掉。
pub const ALERT_BACKUP: &str = "backup";
/// 合併後你電腦上那份沒跟著更新（`local_repo/`）：`subject` 是專案名，一個專案一則。更新好了收掉。
pub const ALERT_LOCAL_REPO: &str = "local_repo";
/// 通知送不到 Google Chat（`notify/`）：`subject` 一律空字串。送到了、或不送了就收掉。
pub const ALERT_NOTIFY: &str = "notify";
/// 這一版程式附的步驟表跟登記的現行版不同（`shipped.rs`）：`subject` 是 `new`（附的還沒發布）或 `other`（現行的可能比較新），
/// 各一則。發布了、或兩邊又一樣就收掉。
pub const ALERT_TABLES: &str = "tables";
/// 大檢查沒過、沒有新結果、或它的定時停了這些（`batch_watch.rs`）：`subject` 是 `batch_watch::KEYS` 的一個，各一則。好了就收掉。
pub const ALERT_BATCH: &str = "batch";
/// 電腦上其他定時工作停了、沒做成（`timer_watch.rs`）：`subject` 是清單裡的 `key`，一件一則；清單不在、讀不懂、讀檔卡住共用一則、
/// 是空字串。好了、從清單刪掉就收掉。
pub const ALERT_TIMER: &str = "timer";
/// 這台電腦多了你沒認過的登入鑰匙、開機自動執行，或看不出來（`access.rs`）：`subject` 是 `access::Spot::name`，一處一則；
/// 還沒認過、認得的名單讀不懂、檢查卡住共用一則、是空字串。刪掉、認了、讀得到了就收掉。
pub const ALERT_ACCESS: &str = "access";
/// 同一種「看 AI 有沒有卡住」的訊號滿 3 件不同的執行看完都說沒卡住（`store/stall.rs` 的 `talk`）：`subject` 是訊號種類
/// （`stall::Ring::as_str`），一種一則，原文附那幾件與同一段時間可能漏抓的。你按〔全部看過〕就收掉，收掉的時間就是「談過」，
/// 之後從 0 重新數。程式不自己改標準。
pub const ALERT_STALL_FINE: &str = "stall_fine";
/// 送不出去的提醒最多開幾天（毫秒）。
pub const HELD_ALERT_KEEP: Millis = 7 * 24 * 60 * 60 * 1000;

/// 使用者自己的記帳：晚點提醒、看過、網頁按鈕的次數。都不動工作的版本號（格式說明「版本號」那節
/// 「不讓它加一的七個欄位」），也就不比版本號。規則（晚點提醒只收停著等你的、擋住 AI 的不收有新動靜）
/// 寫在寫入那一筆交易裡（`writer.rs` 的 `mark`），從哪個入口送都擋。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkAct {
    /// 晚點提醒（覆蓋這件原本的）：`until` 有值是選時間，`None` 是「有新動靜再說」。
    Snooze {
        job: JobId,
        until: Option<Millis>,
        now: Millis,
    },
    /// 拿回來：刪掉這件的晚點提醒；沒有的回做不了。
    Unsnooze { job: JobId },
    /// 標優先（`on` 真）或取消：等電腦時排在沒標的前面（`worker/queue.rs`）。做完、取消、放棄的不收；
    /// 已經標了再標不動，沒標去取消回做不了。
    Priority { job: JobId, on: bool, now: Millis },
    /// 看過這件（覆蓋）。
    Seen { job: JobId, now: Millis },
    /// 全部看過。
    SeenAll { now: Millis },
    /// 網頁按鈕按了一次：`day` 是台北日期（2026-12-17），`stale` 是回了畫面過期。
    CountPress { day: String, stale: bool },
    /// 你在〔對話〕說一句（〔送出〕，不重試的那幾種）：存著，巡查送給 AI 或下一次叫 AI 時帶。
    Say {
        job: JobId,
        text: String,
        now: Millis,
    },
}

/// 記帳寫完：動到的那件現在是第幾版（頁面層的是 `None`）。
pub type Marked = Option<i64>;

/// 按了先等 10 秒、還能復原的選擇（`held` 表）的寫入。按下、復原由網頁送，到時送出與清提醒由巡查送。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeldWrite {
    /// 按下：記一筆，版本號不動。`seen` 是按下時畫面上的版本號，同一筆交易再比一次；
    /// `into` 有值時（〔併進〕）先驗對象（不是自己、存在、沒放棄），不合當場回錯、不記。
    /// 同一個 `slot` 還在等的那筆收成 `replaced`。
    Hold {
        job: JobId,
        seen: i64,
        slot: String,
        press: String,
        now: Millis,
        due_at: Millis,
        into: Option<JobId>,
    },
    /// 復原：只收還沒結束、還沒到時的那筆（`due_at` 晚於 `now`）；沒有回做不了。
    /// `held` 有值時（〔選項〕旁的〔復原〕指名哪一筆）還要是那一筆：舊分頁指到已被換掉的那筆，不收掉換上來的新那筆。
    Undo {
        job: JobId,
        slot: String,
        now: Millis,
        held: Option<i64>,
    },
    /// 到時送出：同一筆交易先看那筆還沒結束、再照 `act` 寫、再標 `sent`；寫入被拒就標 `refused`、
    /// 開一則 `held_refused` 提醒（原文 `say`＋原因）。被砍在交易前，下一輪再送；交易後那筆已結束、不再送。
    Fire {
        held: i64,
        act: FireAct,
        say: String,
    },
    /// 收掉 `before` 之前開的送不出去提醒。
    Sweep { before: Millis },
}

/// 等 10 秒到時要送的動作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FireAct {
    /// 〔併進〕這類改去處的：比按下時看到的版本號。
    Move(MoveAct),
    /// 〔選項〕答一題：不比版本號（連答兩題時第一題送出就讓版本號加一），只比「還沒答、題目原文沒變」。
    Answer(Answer),
}

impl FireAct {
    /// 動到哪件工作。
    pub fn job(&self) -> JobId {
        match self {
            FireAct::Move(m) => m.job,
            FireAct::Answer(a) => a.job,
        }
    }
}

/// 答 AI 問的一題（`apply.rs` 的 `answer`：網頁〔選項〕到時送出、巡查到期照預設、交題目當下程式答，都走這一支）。
/// 寫答案、版本號加一、歷史記一筆 `QuestionAnswered`；這次執行的題全答完，同一筆交易送 `Event::Answered`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub job: JobId,
    /// 資料檔 `questions.id`。
    pub question: i64,
    /// 選項的 `key`。
    pub key: String,
    pub how: AnswerHow,
    /// 人按的時候看到的題目原文；送出那一刻跟資料檔的不一樣就不收。照預設到期的是 `None`。
    pub text: Option<String>,
}

/// 這一題是怎麼答的。寫進資料檔 `questions.answered_as` 的字見 `column`，寫進歷史 `QuestionAnswered.how` 的見 `history`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerHow {
    /// 人選的（網頁、指令）。
    Chosen(By),
    /// 沒回，到期照預設。
    Default,
    /// 交題目當下由程式照 AI 的建議答掉（改得回來又不用你動手的題，`picks::go_on`）。
    Auto,
    /// 交題目當下由程式照你之前選的答掉：同一件裡你親手選過一字不差的同一題，`from` 是那一題的 `questions.id`。
    Kept { from: i64 },
}

/// 歷史 `QuestionAnswered.how` 的兩種新寫法：交題目當下照建議答、沿用你之前選的。
/// 讀「使用者說過什麼」的幾處只認 `chosen`，這兩種不會被當成你又說了一次。
/// 舊的 `chosen`、`default` 還是字面值，散在 stats、said、sorted、brief、apply 幾處，不要模仿；新加的寫法照這裡做成常數。
pub const HOW_AUTO: &str = "auto";
pub const HOW_KEPT: &str = "kept";

impl AnswerHow {
    /// 寫進 `questions.answered_as`（CHECK 只收 `chosen`、`default`）：照建議答的算 `default`、沿用的算 `chosen`。
    pub fn column(&self) -> &'static str {
        match self {
            AnswerHow::Chosen(_) | AnswerHow::Kept { .. } => "chosen",
            AnswerHow::Default | AnswerHow::Auto => "default",
        }
    }

    /// 寫進歷史 `QuestionAnswered.how`：只有 `chosen` 算使用者說的。
    pub fn history(&self) -> &'static str {
        match self {
            AnswerHow::Chosen(_) => "chosen",
            AnswerHow::Default => "default",
            AnswerHow::Auto => HOW_AUTO,
            AnswerHow::Kept { .. } => HOW_KEPT,
        }
    }

    pub fn by(&self) -> By {
        match self {
            AnswerHow::Chosen(by) => *by,
            AnswerHow::Default | AnswerHow::Auto | AnswerHow::Kept { .. } => By::Program,
        }
    }
}

/// 照預設答之前，那題被〔復原〕或 10 秒送不出去之後要再等多久（給人改選的時間）。
pub const RECHOOSE_MS: Millis = 60_000;

/// AI 問的題的寫入（不經過等 10 秒的那幾種）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestionWrite {
    /// 直接答（測試、之後的指令；網頁的〔選項〕走 `HeldWrite::Hold` 等 10 秒）。
    Answer(Answer),
    /// 〔再討論〕開或關：開著時到期不自己答。版本號不動。題目還在等 10 秒送出的不收。
    Rediscuss { job: JobId, question: i64, on: bool },
    /// 巡查看到這題過期了：退得掉的照預設答；退不掉的、晚點提醒是在期限之前按的，清掉晚點提醒（卡回到等你清單）。
    /// 寫入那一筆再驗一次全部條件（巡查列出來到寫入之間網頁可能剛選）。`now` 是巡查這一輪的時間（跟 `held` 一樣由叫的一方給）。
    Due {
        job: JobId,
        question: i64,
        now: Millis,
    },
    /// 網頁〔確定改選〕：把照預設答掉（或改選過）的一題換成 `key`。`now_key` 是畫面上看到的現在答案，
    /// 跟資料檔不一樣就回畫面過期（不比版本號：背景工作的版本號一直在加）。能不能改、工作怎麼走照 `picks::where_to`。
    Repick {
        job: JobId,
        question: i64,
        key: String,
        now_key: String,
    },
}

/// `QuestionWrite` 寫完。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestionDone {
    /// 答了：寫完後那件的樣子。
    Answered(Box<Applied>),
    /// 再討論改了、或過期的退不掉題清掉了晚點提醒；那件現在的版本號（沒變）。
    Kept { version: i64 },
    /// 再驗一次不符合（剛被答了、剛按了再討論、還在等 10 秒…），什麼都沒做。
    Nothing,
}

/// `HeldWrite` 寫完。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeldDone {
    /// 按下或復原成功；那件現在的版本號（沒變）。
    Kept { version: i64 },
    /// 到時送出了。
    Sent(Box<Applied>),
    /// 到時送不出去，已標 `refused`、開了提醒：`version` 是那件現在的版本號（那件不見了是 `None`）。
    Refused { version: Option<i64>, why: String },
    /// 那筆已經結束（復原了、送過了），什麼都沒做。
    Gone,
    /// 收掉幾則提醒。
    Swept(usize),
}

/// 頁頂提醒的寫入（帳號那種跟著 `AccountWrite` 寫，不走這裡）。同種類加 `subject` 同時只開一則。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlertWrite {
    /// 開著就只換原文（開始的時間不動），沒有就新開一則。原文不能是空的（空的頁頂不會提醒，等於沒開）。
    Set {
        kind: String,
        subject: String,
        raw: String,
    },
    /// 收掉開著的那則；沒有開著的不動。
    Clear { kind: String, subject: String },
}

/// 訂閱帳號那幾張表（`accounts`、`account_usage`、`alerts` 裡 `account` 那種）的寫入。控制程式自己寫，或人用
/// `foreman account release` 放開；不動任何工作、不加版本號，有變才發 `Changed::Page`（網頁左欄的額度、頁頂提醒會變）。
/// 每一種都在一個交易裡寫完：停帳號與開提醒、放開與收提醒不會只寫一半。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountWrite {
    /// 讀到這個帳號的用量：`usage` 不是空的就整份換掉（沒給的段拿掉）、`read_at` 記 `at`；空的不動用量。
    /// `stop` 有值時同一筆停帳號：沒停過記 `at` 為開始停的時間；停到幾點只延長不縮短（要人放開的維持要人放開），
    /// 新的這份成了生效的那份才換原文與提醒（同一個帳號開著的提醒換成新原文，沒有就開一則），不然留原本的。
    Seen {
        account: String,
        at: Millis,
        usage: Vec<Usage>,
        stop: Option<StopAccount>,
    },
    /// 停到的時間已經過了（`stopped_until <= now`）的帳號全部放開、提醒收掉。停到幾點不知道的不放。
    Expire { now: Millis },
    /// 人放開一個帳號（不管停到幾點），提醒收掉。
    Release { account: String, by: By },
}

/// 一段用量：哪一段（`five_hour`、`seven_day`…）、用了百分之幾、幾點重算。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    pub span: String,
    pub used: u32,
    pub resets_at: Option<Millis>,
}

/// 停一個帳號：停到幾點（不知道是 `None`，要人放開）、Claude Code 給的原文、頁頂提醒的那句。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopAccount {
    pub until: Option<Millis>,
    pub raw: String,
    pub alert: String,
}

/// 系統裡的一支程序：程序編號加啟動時間。編號會被系統拿去給後來的程序用，兩個一起才認得出是不是同一支。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcId {
    pub pid: u32,
    /// 系統記的啟動時間（開機後第幾微秒）。
    pub started: u64,
}

/// 產出資料夾最上層的一份檔（`output_files` 一列，不含是哪次執行）：真的檔名、AI 交的原名、第幾份、放好時量的大小與修改時間。
/// 硬碟上的大小或修改時間跟這裡記的不一樣，就當成使用者改過（`worker/outputs.rs` 的 `touched`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedFile {
    pub name: String,
    pub base: String,
    pub n: i64,
    pub size: i64,
    pub mtime_us: i64,
}

/// 讀回的 `output_files` 一列，加放它的那次執行與那次執行什麼時候開始（`runs.started_at`；那次執行的列不在是 0）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFile {
    pub file: PlacedFile,
    pub run: u64,
    pub run_started_at: Millis,
}

/// 一次記帳：哪件工作的哪一次執行、寫什麼。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerAct {
    pub job: JobId,
    pub run: u64,
    pub write: Ledger,
}

/// 每次執行那張表的一列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRow {
    pub job: JobId,
    pub run: u64,
    pub step: usize,
    /// 第幾次進這一格（審查第幾輪看這裡）。
    pub entry: u32,
    pub started_at: Millis,
    /// 還沒結束是 `None`。
    pub ended_at: Option<Millis>,
    /// `passed`、`failed`、`broken`、`children_done`、`cancelled`、`lost`、`halted`、`limited`、`asked`；還沒結束是 `None`。
    pub result: Option<String>,
    pub reason: Option<String>,
    /// 交回的東西，JSON 原文。
    pub returned: Option<String>,
    pub account: Option<String>,
    pub reported_by: Option<String>,
    pub worker: Option<String>,
    pub lease_until: Option<Millis>,
    pub beat_at: Option<Millis>,
    pub last_output_at: Option<Millis>,
    /// 工人在不在；`None` 是還沒借出。
    pub present: Option<bool>,
    pub present_changed_at: Option<Millis>,
    /// 借給的工人的主程序；兩欄都記了才是 `Some`。
    pub proc: Option<ProcId>,
    /// 背景程式重試時的「卡在哪」原文（`RetryNote`）；沒在重試是 `None`。
    pub retry: Option<String>,
    /// AI 開場時報的模型；沒拿到（還沒回報、沒寫、不叫 AI 的格子、第 22 版之前的執行）是 `None`。
    pub model: Option<String>,
}

/// AI 現在在不在做這件工作。`running` 是 `None` 表示不知道。
/// `since` 是記帳裡「在不在最後一次翻面」的時間；沒有就是 `None`（那時改變的那次寫入加了版本號，
/// 時間在工作的 `updated_at`）。畫面的 `changed_at` 取 `max(updated_at, since)`，由組畫面資料的那一層算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiNow {
    pub running: Option<bool>,
    pub since: Option<Millis>,
}

/// 放棄的工作收尾做到哪（`tidies.state`；正本是 `migrations/018_tidies.sql` 的 CHECK，`tests/store_stage_four.rs` 六種各寫一次）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TidyState {
    /// 剛放棄，等巡查下一輪派收尾工人。
    Todo,
    /// 收尾工人在做。
    Running,
    /// 連不上、`gh` 沒登入或沒裝、收尾工人沒交結果：隔一段時間（`watch.rs` 的 `Config::tidy_retry`）再派。
    Retry,
    Done,
    /// 再試也一樣（分岔、提交不在你的 repo、分支名不對）：停下，`detail` 寫自己刪的指令。
    Stuck,
    /// 工作不再是放棄的（防著之後做「放棄後復原」）。
    Skipped,
}

impl TidyState {
    pub const ALL: [TidyState; 6] = [
        TidyState::Todo,
        TidyState::Running,
        TidyState::Retry,
        TidyState::Done,
        TidyState::Stuck,
        TidyState::Skipped,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TidyState::Todo => "todo",
            TidyState::Running => "running",
            TidyState::Retry => "retry",
            TidyState::Done => "done",
            TidyState::Stuck => "stuck",
            TidyState::Skipped => "skipped",
        }
    }

    pub fn parse(s: &str) -> Option<TidyState> {
        TidyState::ALL.into_iter().find(|t| t.as_str() == s)
    }
}

/// 收尾看到的 PR 結局：跟收尾那一列同一筆把 `prs.state` 改成它（015 的 CHECK 裡現有的字）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrEnd {
    Closed,
    Merged,
}

impl PrEnd {
    pub fn as_str(self) -> &'static str {
        match self {
            PrEnd::Closed => "closed",
            PrEnd::Merged => "merged",
        }
    }

    pub fn parse(s: &str) -> Option<PrEnd> {
        [PrEnd::Closed, PrEnd::Merged]
            .into_iter()
            .find(|p| p.as_str() == s)
    }
}

/// 寫收尾那一列（巡查的工人層寫，`worker/watch.rs` 的 `tidy_round`）。不動工作、不加版本號。
/// 排進收尾（`todo`）不走這裡：跟放棄同一筆寫（`apply.rs` 的 `write`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TidyWrite {
    pub job: JobId,
    pub state: TidyState,
    pub detail: Option<String>,
    pub now: Millis,
    /// 有值時同一筆把這件的 `prs.state` 改成它（收尾關掉了 PR、或看到它已經合併）。
    pub pr_state: Option<PrEnd>,
    /// 記 `retry` 時算好的下次派的時間（記的時間加 `tidy_retry`）；其他狀態不看。
    /// 寫 `retry` 的那幾處都走 `worker/watch.rs` 的 `tidy_write`，由它填，漏填 `tests/drop_tidy_flow.rs` 會紅。
    pub next_at: Option<Millis>,
    /// 記 `todo` 時一定要帶：（存好之後那句, 幾點可以刪），同一筆寫進 `saved`、`delete_at`（`migrations/062_tidy_keep.sql`）。
    /// 沒帶就拒寫（`StoreError::TidyNotSaved`）；其他狀態不看、不動這兩欄。
    pub kept: Option<(String, Millis)>,
}

/// 收尾那一列，加上工作現在的樣子（`jobs` 表直接存的欄位：狀態讀不出來的工作也組得出收尾的派工單）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tidy {
    pub job: JobId,
    pub state: TidyState,
    pub detail: Option<String>,
    pub at: Millis,
    /// 工作現在還是放棄的。
    pub dropped: bool,
    pub project: String,
    pub title: String,
    pub created_at: Millis,
    /// 這一串連續記了幾次 `retry`；收好、卡住、不再放棄、重新排進收尾歸零。
    pub tries: i64,
    /// 這一串第一次記 `retry` 的時間；歸零時清掉。
    pub failing_since: Option<Millis>,
    /// 最後一次記 `retry` 時算的下次派的時間。
    pub next_at: Option<Millis>,
    /// 存好之後那句（關了哪張 PR、程式存在哪、怎麼拿回來）；還沒存好是空的。
    pub saved: Option<String>,
    /// 存好之後幾點可以刪；空的＝還在第一段（關 PR、存），有值＝第二段（比過才刪）。
    pub delete_at: Option<Millis>,
    /// 工作這次放棄的時間（`jobs.place_since`）：收尾記下的樣子帶著它，同一件又放棄一次時認得出是新的一次。
    pub since: Millis,
}

/// 寫成功之後發給訂閱者的通知：新首頁那一整包的哪裡變了。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changed {
    /// 一件工作寫成功，變成第幾版；或它的 AI「在不在」翻面（那是記帳，版本號跟原本一樣）。
    Job { job: JobId, version: i64 },
    /// 網頁按鈕開關、配對的鑰匙、頁頂提醒、〔全部看過〕變了。
    Page,
}

/// 網頁的開關：按鈕開著沒、上次按「全部看過」的時間。還沒開過（資料檔沒有那一列）兩個都是空的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WebState {
    pub buttons_open: bool,
    pub seen_all_at: Option<Millis>,
}

/// 資料檔的錯。測試比種類，不比句子。
/// 這裡（含 `Applied`、`Move`、`Edit`、`Shelf`、`Opening`、`Words`）的 JSON 長相是指令通道格式的一部分
/// （`inbox/wire.rs`）：改了要把那邊的 `FORMAT` 加一。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StoreError {
    /// 已經有另一支程式掛著鎖在寫。
    Locked {
        lock_file: PathBuf,
    },
    /// 資料檔的結構比這支程式新：檔沒被動。
    TooNew {
        file: i64,
        program: i64,
    },
    /// 唯讀開到的檔不是這支程式最新的結構（讀的這一邊不升級）。
    NotCurrent {
        file: i64,
        program: i64,
    },
    /// 凍結的內容讀不回來（跟指紋對不上、不完整、表過不了查表）。
    BadSnapshot(ThawError),
    /// 開工作用的這份表讀得回來，但過不了只查新表的規則（`table::check_new`，多半是這條規則之前發布的版本）。
    OldTable(Vec<foreman_core::table::Problem>),
    /// 資料檔裡沒有這個指紋的凍結內容。
    NoSuchSnapshot(String),
    /// 開工作時給的資料跟表宣告的不合。
    BadGiven(String),
    /// 指到的工作不存在（開工作時是要等的那件，送事時是要動的那件）。
    NoSuchJob(JobId),
    /// 帶來的版本號跟現在的不一樣：他看到的已經是舊的，這次什麼都沒寫。
    Stale {
        job: JobId,
        current: i64,
        seen: i64,
    },
    /// 照步驟表算，這件事現在不收。
    Refused(Refusal),
    /// 專案是空的。
    EmptyProject,
    /// 存的狀態讀不回來。
    BadState {
        job: JobId,
        detail: String,
    },
    /// 沒有這筆要做的事（標做完時）。
    NoSuchEffect(EffectId),
    /// 併進的對象不行：是自己，或已經被放棄。（不存在的是 `NoSuchJob`。）
    BadMergeTarget {
        into: JobId,
        detail: String,
    },
    /// 收尾記 `todo` 卻沒帶存好的那句與幾點刪（`TidyWrite::kept`）。這次確定沒寫。
    TidyNotSaved(JobId),
    /// 寫入的執行緒已經結束。
    Closed,
    Db(String),
    Io(String),
    /// 要求從通道送給控制程式了，卻沒等到讀得懂的回覆（被砍、逾時、版本不同回了讀不懂的）：
    /// 不知道寫進去沒有。`job` 是要動的那件；開工作時是 `None`。
    NoReply {
        job: Option<JobId>,
    },
    /// 控制程式不收這個要求（版本不同、讀不懂、太大）；字串是它回的原因。這次確定沒寫。
    Inbox(String),
    /// 開工作用的這份步驟表沒發布過：表名發布過之後，開工作用的那份要等於現行版或試用版
    /// （子工作只准現行版）。讀到之後、寫進去之前剛好有人發布新版時也是這個，再開一次就好。
    NotPublished {
        name: String,
        /// 這份內容登記過是第幾版（舊版、取消掉的試用版）；從沒發布過是 `None`。
        this: Option<i64>,
        current: i64,
        trial: Option<i64>,
    },
    /// 發布、取消試用不收。
    Table {
        name: String,
        why: TableRefusal,
    },
    /// 換版：這張表沒有登記第 `version` 版。
    NoSuchVersion {
        name: String,
        version: i64,
    },
    /// 換版：這個換法做不到（每條一句，`foreman_core::switch::SwitchProblem` 印出來的）。這次確定沒寫。
    SwitchRefused {
        job: JobId,
        problems: Vec<String>,
    },
    /// 換回：換過去之後已經動過（修改次數變了，或開始做過格子），不能原樣換回；`old` 是換之前那份的版號
    /// （沒登記的版本是 `None`）。
    SwitchMoved {
        job: JobId,
        old: Option<i64>,
    },
    /// 換回：這件工作最後一次的換版已經換回了，或從來沒換過。
    NoSwitch {
        job: JobId,
    },
    /// 改版工作的選做法、換回不收；`job` 是那件舊工作，`why` 是給人看的原因。這次確定沒寫。
    UpgradeRefused {
        job: JobId,
        why: String,
    },
    /// 資料檔不在：只改既有工作的指令（`Door::open_existing`）不建新檔，多半是 `--db` 路徑打錯。
    Missing(PathBuf),
    /// 系統通知標看過不收：沒有這則、不是系統通知（有所屬工作）、已經看過。這次確定沒寫。
    ReportRefused {
        report: i64,
        why: String,
    },
    /// 開工作時就算得出會跳過核准計畫，卻沒寫理由。`gate` 是那一關的標題，`because` 是哪個條件不成立；
    /// `child` 有值是子工作清單的第幾件（從 1 算）：子工作沒有地方寫理由，會跳過的一律開不了。
    NoRiskWhy {
        gate: String,
        because: String,
        child: Option<usize>,
    },
    /// 新工作不能加在 `under` 底下（`job new --under`）：沒有這件、它沒停在能加的那一格，或兩邊會互相等。這次確定沒寫。
    BadUnder {
        under: JobId,
        why: String,
    },
    /// 收不進去（`job attach`）、拿不出來（`job detach`）、不能這樣改先後（`job wait`）。`why` 是原因。這次確定沒寫。
    RearrangeRefused {
        job: JobId,
        what: RearrangeWhat,
        why: String,
    },
    /// 這件拿到編輯器改、還沒交還（`store/loan.rs`）：foreman 不派 AI 動它，〔開始〕、核准、退回、重試、換步驟表、設等待都不收。
    /// `taken_at` 是拿走的時間。這次確定沒寫。
    Lent {
        job: JobId,
        taken_at: Millis,
    },
    /// 不能這樣放著等（日期已過、互相等、那件已經放棄）。`why` 是原因。這次確定沒寫。
    WaitRefused {
        job: JobId,
        why: String,
    },
    /// 標不上、拿不掉「計畫要使用者本人看」（`job hold-plan`）。`why` 是原因。這次確定沒寫。
    LookRefused {
        job: JobId,
        why: String,
    },
    /// 目標、說明不能這樣改（`job edit`）。`why` 是原因。這次確定沒寫。
    BriefRefused {
        job: JobId,
        why: String,
    },
    /// 截止日不能這樣改（`job edit --due`：日期認不得、已經過了、跟現在一樣）。`why` 是給人看的整句。這次確定沒寫。
    DueRefused {
        job: JobId,
        why: String,
    },
    /// 新面板的〔新增工作〕〔升級成子專案〕不收；字串是給使用者看的整句原因。這次確定沒寫。
    LaneRefused(String),
    /// 專案登記過、還沒查過跑不跑得起來（或查過沒過）：不開會碰程式碼的工作。`why` 是現在怎樣，怎麼辦由印的一方接（`probe::next_steps`）。
    ProjectNotReady {
        project: String,
        why: String,
    },
    /// 看不出這件掛哪條主線：沒寫、專案也沒對到（`given` 是 `None`），或寫的名單上沒有。`all` 是登記過的；
    /// 怎麼補由印的一方接（`cmd_job` 的 `report`、`new.rs`）。這次確定沒寫。
    NoMainline {
        project: String,
        given: Option<String>,
        all: Vec<String>,
    },
    /// 主線不能這樣登記（撞名）；字串是原因。這次確定沒寫。
    MainlineRefused(String),
    /// 挑的子專案不收（`why`）：名單外、指揮線、那個專案沒登記子專案。`project` 是子專案屬於的專案，`all` 是它登記過的。
    /// 標題分不出來時要自己選由 `cmd_job/new.rs` 擋，不走這裡。這次確定沒寫。
    NoSub {
        project: String,
        given: String,
        all: Vec<String>,
        why: NoSubWhy,
    },
    /// 子專案不能這樣登記（成串、成圈、`*` 不在結尾…）；字串是原因。這次確定沒寫。
    SubprojectRefused(String),
    /// 停在合併那關、有 PR，核准卻沒帶你看到的是哪一版（指令都帶不了）：請到網頁按。這次確定沒寫。
    MergeOnWeb {
        job: JobId,
        pr: i64,
    },
    /// 替使用者按的這一下不收：他那句話核對不過（`spoken::No`），或寫入那一筆找不到核對過的那一列。這次確定沒寫。
    SpokenRefused {
        job: JobId,
        why: String,
    },
    /// 停在小修的〔開始〕，核准卻沒帶你看到的是哪一份（指令都帶不了）：請到網頁按。這次確定沒寫。
    StartOnWeb {
        job: JobId,
    },
    /// 停在推上去前看一眼，核准卻沒帶你看到的是哪一份 `.github/` 改動（指令都帶不了）：請到網頁按。這次確定沒寫。
    CiOnWeb {
        job: JobId,
    },
    /// 停在看結論那關，核准卻沒帶你看到的是哪一份（指令都帶不了）：請到網頁按。這次確定沒寫。
    ConclusionOnWeb {
        job: JobId,
    },
    /// 記不下「這一版結論給使用者看過了」（`job conclusion-seen`）。`why` 是原因。這次確定沒寫。
    ConclusionRefused {
        job: JobId,
        why: String,
    },
    /// 按了就會合進去，你說過的話卻還有 `count` 句沒有 AI 照做、你也沒看過（指令都帶不了）：請到網頁看過再按。這次確定沒寫。
    WordsWaiting {
        job: JobId,
        count: usize,
    },
    /// 按了就會合進去，你說過的話卻有 `count` 句 AI 讀過、沒有人分過談定了沒（只有指令會收到）。這次確定沒寫。
    Unsorted {
        job: JobId,
        count: usize,
    },
    /// 按了就會合進去，卻還有沒談定的事（`sorted.rs`）；字串是整句：哪幾件、怎麼談定。這次確定沒寫。
    StillTalking(String),
    /// 談定的事還沒交代去處，工作不能結束（只擋結束，放棄、併進別件照收）；字串是整句：哪幾件、怎麼補（`settled.rs` 的 `holds`）。這次確定沒寫。
    SettledLeft(String),
    /// 還有 `count` 件剩下的事沒處理，工作不能結束（核准、放棄、併進別件都不收）。這次確定沒寫。
    LeftoversOpen {
        job: JobId,
        count: i64,
    },
    /// 沒有這件剩下的事。
    NoSuchLeftover(i64),
    /// 沒有這一塊剩下的事。
    NoSuchBlock(i64),
    /// 這件剩下的事已經處理過了。這次確定沒寫。
    LeftoverSettled(i64),
    /// 剩下的事不能這樣收（變成的那件是它自己、已經放棄，或程式要替人判斷）。這次確定沒寫。
    BadLeftover {
        item: i64,
        detail: String,
    },
    /// 這件談到哪已經存到第 `current` 份，帶的是看過第 `seen` 份：先讀過新的再存。這次確定沒寫。
    TalkStale {
        job: JobId,
        current: i64,
        seen: i64,
    },
    /// 談到哪那份太長（上限 `talks::TALK_MAX`）。這次確定沒寫。
    TalkTooLong {
        job: JobId,
        chars: usize,
    },
    /// 分類的第 `line` 行不收，整份都沒有存（`sorted.rs`）。`why` 是哪裡不對、怎麼改。
    SaidRefused {
        line: usize,
        why: String,
    },
    /// 小事清單的這一件現在拿不掉（在一批裡、已經清掉、沒有這個號）。這次確定沒寫。
    ChoreRefused {
        chore: i64,
        why: String,
    },
    /// 「避免再犯」沒有這一筆。
    NoSuchPrevent(i64),
    /// 「避免再犯」這一筆在你看過之後改過了。這次確定沒寫。
    PreventStale(i64),
    /// 「避免再犯」不收，字串是給人看的整句原因。這次確定沒寫。
    PreventRefused(String),
}

impl fmt::Display for StoreError {
    #[expect(
        clippy::too_many_lines,
        reason = "每一種錯誤配一句給人看的話，寫在一起才看得出哪種沒講清楚"
    )]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Locked { lock_file } => write!(
                f,
                "這個資料檔已經有另一支程式在寫（鎖檔 {}），這一支不寫",
                lock_file.display()
            ),
            StoreError::TooNew { file, program } => write!(
                f,
                "這個資料檔的結構是第 {file} 版，這支程式只懂到第 {program} 版，不開；請用新一點的程式"
            ),
            StoreError::NotCurrent { file, program } => write!(
                f,
                "這個資料檔的結構是第 {file} 版，這支程式要第 {program} 版；先讓會寫的那支程式開一次把它升上來"
            ),
            StoreError::BadSnapshot(e) => write!(f, "凍結的步驟表讀不回來：{e}"),
            StoreError::OldTable(problems) => {
                let all: Vec<String> = problems.iter().map(ToString::to_string).collect();
                write!(
                    f,
                    "這份步驟表過不了現在開工作要過的查表：{}；先發布改好的那份再開",
                    all.join("；")
                )
            }
            StoreError::NoSuchSnapshot(fp) => write!(f, "資料檔裡沒有指紋 {fp} 的凍結內容"),
            StoreError::BadGiven(detail) => write!(f, "開工作時給的資料不對：{detail}"),
            StoreError::NoSuchJob(id) => write!(f, "工作 {id} 不存在"),
            StoreError::Stale { job, current, seen } => write!(
                f,
                "工作 {job} 現在是第 {current} 版，這次帶來的是第 {seen} 版：畫面上看到的已經是舊的，這次沒有照做"
            ),
            StoreError::Refused(why) => write!(f, "這件事現在不收：{why}"),
            StoreError::EmptyProject => write!(f, "專案不能是空的"),
            StoreError::BadState { job, detail } => {
                write!(f, "工作 {job} 存的狀態讀不回來：{detail}")
            }
            StoreError::NoSuchEffect(id) => write!(f, "沒有第 {id} 筆要做的事"),
            StoreError::BadMergeTarget { into, detail } => {
                write!(f, "不能併進工作 {into}：{detail}")
            }
            StoreError::TidyNotSaved(job) => write!(
                f,
                "工作 {job} 的收尾記成等著刪，卻沒帶存好的那句與幾點刪，這次沒有寫"
            ),
            StoreError::Closed => write!(f, "寫入資料檔的執行緒已經結束，這次沒有寫"),
            StoreError::Db(detail) => write!(f, "資料檔出錯：{detail}"),
            StoreError::Io(detail) => write!(f, "讀寫檔案出錯：{detail}"),
            StoreError::NoReply { .. } => write!(
                f,
                "送給控制程式了，但它沒有回覆就斷了，不知道這次寫進去沒有"
            ),
            StoreError::Inbox(why) => write!(f, "控制程式不收這個要求：{why}"),
            StoreError::NotPublished {
                name,
                this,
                current,
                trial,
            } => {
                match this {
                    Some(v) => write!(f, "{name} 這份是表第 {v} 版，不是現行版也不是試用版")?,
                    None => write!(f, "{name} 這份內容沒發布過")?,
                }
                write!(f, "；現行版是表第 {current} 版")?;
                if let Some(t) = trial {
                    write!(f, "、試用版是表第 {t} 版")?;
                }
                write!(
                    f,
                    "。要用就先 foreman table publish <檔案> --why <原因>，或用表名開"
                )
            }
            StoreError::Table { name, why } => match why {
                TableRefusal::NoCurrent => {
                    write!(f, "{name} 還沒有現行版，先發一次不帶 --trial 的")
                }
                TableRefusal::TrialIsCurrent => {
                    write!(f, "{name} 這份跟現行版一樣，試用版不能跟現行版一樣")
                }
                TableRefusal::NoTrial => write!(f, "{name} 沒有試用版"),
            },
            StoreError::NoSuchVersion { name, version } => {
                write!(f, "{name} 表沒有登記第 {version} 版")
            }
            StoreError::SwitchRefused { job, problems } => {
                write!(
                    f,
                    "工作 {job} 換不了：{}；資料檔沒有改",
                    problems.join("；")
                )
            }
            StoreError::SwitchMoved { job, old } => {
                write!(f, "工作 {job} 換過去之後已經動過，不能原樣換回")?;
                match old {
                    Some(v) => write!(
                        f,
                        "；要回舊版改用 job switch {job} --to {v}（照舊版接著走）"
                    ),
                    None => write!(f, "；換之前那份沒登記版號，回不去了"),
                }
            }
            StoreError::NoSwitch { job } => {
                write!(
                    f,
                    "工作 {job} 沒有可以換回的換版（最後一次已經換回，或沒換過）"
                )
            }
            StoreError::UpgradeRefused { job, why } => {
                write!(f, "工作 {job} 這次不收：{why}；資料檔沒有改")
            }
            StoreError::Missing(path) => write!(
                f,
                "資料檔不在：{}；路徑打錯了嗎？第一次用先 foreman job new",
                path.display()
            ),
            StoreError::LeftoversOpen { job, count } => write!(
                f,
                "工作 {job} 還有 {count} 件剩下的事沒處理，要先一件件處理完才能結束；資料檔沒有改"
            ),
            StoreError::NoSuchLeftover(id) => write!(f, "沒有第 {id} 件剩下的事"),
            StoreError::NoSuchBlock(id) => write!(f, "沒有第 {id} 塊剩下的事"),
            StoreError::LeftoverSettled(id) => {
                write!(f, "第 {id} 件剩下的事已經處理過了；資料檔沒有改")
            }
            StoreError::BadLeftover { item, detail } => {
                write!(
                    f,
                    "第 {item} 件剩下的事不能這樣處理：{detail}；資料檔沒有改"
                )
            }
            StoreError::TalkStale { job, current, seen } => write!(
                f,
                "工作 {job} 談到哪已經是第 {current} 份，你看過的是第 {seen} 份；資料檔沒有改"
            ),
            StoreError::TalkTooLong { job, chars } => write!(
                f,
                "工作 {job} 談到哪這份有 {chars} 個字，上限 {} 個字；資料檔沒有改",
                talks::TALK_MAX
            ),
            StoreError::SaidRefused { line, why } => {
                write!(f, "第 {line} 行{why}；整份都沒有存")
            }
            StoreError::ChoreRefused { chore, why } => write!(f, "清單 {chore} {why}"),
            StoreError::NoSuchPrevent(id) => write!(f, "「避免再犯」沒有第 {id} 筆"),
            StoreError::PreventStale(id) => write!(
                f,
                "「避免再犯」第 {id} 筆在你看過之後改過了，畫面上看到的已經是舊的，這次沒有照做"
            ),
            StoreError::PreventRefused(why) => write!(f, "{why}；什麼都沒改"),
            StoreError::ProjectNotReady { project, why } => {
                let cmd = |rest: &str| format!("foreman project {rest}");
                write!(f, "{why}。{}", probe::next_steps(project, cmd))
            }
            // 「不分專案」不是一個能對到主線的專案，換個說法。
            StoreError::NoMainline {
                project,
                given: None,
                ..
            } if project == NO_PROJECT => write!(f, "「{project}」看不出屬於哪條主線"),
            StoreError::NoMainline {
                project,
                given: None,
                ..
            } => write!(f, "專案「{project}」還沒對到主線"),
            StoreError::NoMainline {
                given: Some(said), ..
            } => write!(f, "沒有叫「{said}」的主線"),
            StoreError::MainlineRefused(why) => write!(f, "{why}"),
            StoreError::NoSub {
                why: NoSubWhy::Lead,
                ..
            } => write!(f, "指揮線沒有子專案"),
            StoreError::NoSub {
                project,
                why: NoSubWhy::NoneHere,
                ..
            } => write!(f, "「{project}」沒有登記子專案"),
            StoreError::NoSub {
                project,
                given,
                why: NoSubWhy::NotListed,
                ..
            } => write!(f, "「{project}」沒有叫「{given}」的子專案"),
            StoreError::SubprojectRefused(why) => write!(f, "{why}"),
            StoreError::BadUnder { under, why } => {
                write!(f, "不能加在工作 {under} 底下：{why}；這件沒有開")
            }
            StoreError::RearrangeRefused { job, what, why } => match what {
                RearrangeWhat::Detach => write!(f, "工作 {job} 拿不出來：{why}；什麼都沒改"),
                RearrangeWhat::Attach => write!(f, "工作 {job} 收不進去：{why}；什麼都沒改"),
                RearrangeWhat::Wait => {
                    write!(f, "工作 {job} 的先後不能這樣改：{why}；什麼都沒改")
                }
            },
            StoreError::WaitRefused { job, why } => {
                write!(f, "工作 {job} 不能這樣等：{why}；什麼都沒改")
            }
            StoreError::Lent { job, taken_at } => write!(
                f,
                "工作 {job} {} 拿到編輯器改，還沒交還。到編輯器說「交還」或「不改了」；什麼都沒改",
                crate::taipei::day_clock(*taken_at)
            ),
            StoreError::LookRefused { job, why } => {
                write!(f, "工作 {job} 不能這樣標：{why}；什麼都沒改")
            }
            StoreError::BriefRefused { job, why } => {
                write!(f, "工作 {job} 的目標和說明不能這樣改：{why}；什麼都沒改")
            }
            StoreError::DueRefused { job, why } => {
                write!(f, "工作 {job} 的截止日不能這樣改：{why}；什麼都沒改")
            }
            StoreError::LaneRefused(why) => write!(f, "{why}"),
            StoreError::MergeOnWeb { job, pr } => write!(
                f,
                "合併只在網頁收，請到新首頁打開工作 {job} 按〔合併〕（PR #{pr}）。\
                 指令記不下你看到的是哪一版，所以不收；資料檔沒有改"
            ),
            StoreError::SpokenRefused { job, why } => write!(f, "不替使用者按工作 {job}：{why}"),
            StoreError::StartOnWeb { job } => write!(
                f,
                "這一步只在網頁收，請到新首頁打開工作 {job} 按〔開始〕。\
                 指令記不下你看到的是哪一份，所以不收；資料檔沒有改"
            ),
            StoreError::CiOnWeb { job } => write!(
                f,
                "這一步只在網頁收，請到新首頁打開工作 {job}，看過改到 .github/ 的內容再按〔看過了，推上去〕。\
                 指令記不下你看到的是哪一份，所以不收；資料檔沒有改"
            ),
            StoreError::ConclusionOnWeb { job } => write!(
                f,
                "看結論這一關只在網頁按〔收掉〕才收。請到新首頁打開工作 {job}；\
                 指令記不下你看到的是哪一版，資料檔沒有改"
            ),
            StoreError::ConclusionRefused { why, .. } => write!(f, "{why}"),
            StoreError::WordsWaiting { job, count } => write!(
                f,
                "你在〔對話〕說的話還有 {count} 句沒有 AI 照做，請到新首頁打開工作 {job}，看過那幾句再按。\
                 指令記不下你看到的是哪幾句，所以不收；資料檔沒有改"
            ),
            StoreError::Unsorted { job, count } => write!(
                f,
                "你在〔對話〕說的話有 {count} 句沒有人看過談定了沒。在編輯器跑 foreman job said {job} 分好，\
                 或到新首頁打開工作 {job}，看過那幾句再按；資料檔沒有改"
            ),
            StoreError::StillTalking(why) | StoreError::SettledLeft(why) => {
                write!(f, "{why}；資料檔沒有改")
            }
            StoreError::ReportRefused { report, why } => {
                write!(f, "回報 {report} 這次不收：{why}；資料檔沒有改")
            }
            StoreError::NoRiskWhy {
                gate,
                because,
                child: None,
            } => write!(
                f,
                "這件會跳過{gate}（{because}），要用 --risk-why 寫理由才開得了"
            ),
            StoreError::NoRiskWhy {
                gate,
                because,
                child: Some(n),
            } => write!(
                f,
                "第 {n} 件會跳過{gate}（{because}），子工作沒有地方寫理由；改成不會跳過的再開"
            ),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Db(e.to_string())
    }
}
