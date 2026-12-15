//! 資料檔：所有工作的狀態存在一個 SQLite 檔裡，程式關掉重開還在。
//!
//! - 結構（有哪些表、哪些欄位）寫在 `crates/foreman/migrations/`，一個編號一個檔，由 `schema` 照順序跑。
//! - 寫只走 `writer`：要寫的程式先在資料檔旁邊的鎖檔掛上記號，同一時間只有一支掛得上；
//!   寫入由一條專門的執行緒一次做一件。整個 repo 只有 `writer.rs` 開「可寫」的連線，
//!   寫入的 SQL 只在它和 `apply.rs`（一件事發生時的寫入，用 `writer` 開好的連線）兩個檔
//!   （`tests/store_single_writer.rs` 守）。
//! - 讀走 `read`：用只能讀的方式開，不掛鎖、不會被擋。

mod apply;
pub mod read;
pub mod schema;
pub mod writer;

use foreman_core::decide::{Effect, Event, Job, Note, Refusal};
use foreman_core::needs_you::YouNeed;
use foreman_core::place::Place;
use foreman_core::progress::Progress;
use foreman_core::snapshot::{Snapshot, ThawError};
use foreman_core::table::{Table, Value};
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
    /// 主線；沒有是 `None`。
    pub stream: Option<Words>,
    /// 誰開的；開工作那次寫入的歷史記成他。
    pub by: By,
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
}

/// 改工作的標題或主線。不動狀態、去處；做完、放棄了的也改得了。改成跟現在一樣的不收。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edit {
    Title(Words),
    /// `None` 是拿掉主線。
    Stream(Option<Words>),
}

/// 一次「改這件工作的標題或主線」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditAct {
    pub job: JobId,
    pub edit: Edit,
    pub actor: Actor,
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

/// 發布的結果。`version` 是這份內容的號碼（每個表名自己從 1 起編）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Published {
    pub name: String,
    pub version: i64,
    pub outcome: PublishOutcome,
}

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
}

/// 要你出手的事，加上從何時開始等你。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct You {
    pub need: YouNeed,
    /// 停下等你：轉進等你那次寫入的時間；選一個：這次執行最早那題被問的時間。
    pub since: Option<Millis>,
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
}

impl Actor {
    /// 帶來的版本號；程式送的是 `None`。
    pub fn seen(&self) -> Option<i64> {
        match self {
            Actor::Web { seen } | Actor::Cli { seen } => Some(*seen),
            Actor::Program => None,
        }
    }

    /// 誰（不帶版本號）；資料檔裡的寫法見 `By::as_str`。
    pub fn by(&self) -> By {
        match self {
            Actor::Web { .. } => By::Web,
            Actor::Cli { .. } => By::Cli,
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

/// 一次「這件工作發生了一件事」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Act {
    pub job: JobId,
    pub event: Event,
    pub actor: Actor,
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

/// 記帳的四種寫入。只改每次執行那一列裡還沒結束的，不碰 `jobs`、版本號不加、不發通知
/// （工人每幾秒回報一次，要是加版本號，使用者按什麼都會被擋成畫面過期）。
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
    },
    /// 確認工人不在了。
    Gone,
    /// 這次執行起 AI 前讀到的訂閱帳號。只在帳號欄還空著時寫：一次執行記的是開始時的帳號，
    /// 跑到一半被切帳號工具換掉也不改。不變量放在寫入那句 SQL（`coalesce`），不靠呼叫的一方先讀再判；
    /// 改成直接蓋掉 tests/store_runs.rs「帳號記上就不變」那列會紅。
    Account { account: String },
}

/// 系統裡的一支程序：程序編號加啟動時間。編號會被系統拿去給後來的程序用，兩個一起才認得出是不是同一支。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcId {
    pub pid: u32,
    /// 系統記的啟動時間（開機後第幾微秒）。
    pub started: u64,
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
    /// `passed`、`failed`、`broken`、`children_done`、`cancelled`、`lost`、`halted`；還沒結束是 `None`。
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
}

/// AI 現在在不在做這件工作。`running` 是 `None` 表示不知道。
/// `since` 是記帳裡「在不在最後一次翻面」的時間；沒有就是 `None`（那時改變的那次寫入加了版本號，
/// 時間在工作的 `updated_at`）。畫面的 `changed_at` 取 `max(updated_at, since)`，由組畫面資料的那一層算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiNow {
    pub running: Option<bool>,
    pub since: Option<Millis>,
}

/// 寫成功之後發給訂閱者的通知：哪件工作變了、變成第幾版。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Changed {
    pub job: JobId,
    pub version: i64,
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
}

impl fmt::Display for StoreError {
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
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Db(e.to_string())
    }
}
