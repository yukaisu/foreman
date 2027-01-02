//! 程式格子放到背景做時（動作名單標 `background` 的），控制程式與那支背景程式（`foreman program`，`cmd_program.rs`）
//! 之間的兩種訊息：派工單與結果。回報跟工人共用 `beat.json`（`worker::message::Beat`）。
//! 起、看期限、重開後接回跟 AI 格子同一套（`worker/watch.rs`）。
//!
//! 規則跟工人那三種訊息一樣（`worker/message.rs` 檔頭）：多一個不認得的欄位照樣讀、格式號不認得才拒讀；
//! 只加欄位不換格式號，新欄位給 `#[serde(default)]`。各動作自己要交回的東西（例如 PR 號、網址）由做那個動作的程式加選填欄位。
//! 檔放在同一次執行的資料夾（`worker::message::run_dir`），名字跟工人的不同，不會互相蓋掉。

use super::github::title::SaidTitle;
use crate::guard::prints::Watch;
use crate::read_file::RUN_FILE_MAX;
use crate::store::probe::ProbeSaid;
use crate::store::{JobId, Millis, Project};
pub use crate::store::{LocalPass, LocalRed, PrSaid};
use crate::worker::message::{
    ReadError, head, read_json, read_text, write_json, write_json_unsynced,
};
use foreman_core::check_report::CheckReport;
use foreman_core::criteria::Judged;
use foreman_core::decide::MergeDoubt;
use foreman_core::table::Value;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// 兩種訊息現在的格式號。
pub const FORMAT: u32 = 1;
pub const ORDER_FILE: &str = "program-order.json";
pub const RESULT_FILE: &str = "program-result.json";
/// GitHub 那四格重試時寫的「卡在哪」（`RetryNote`）。跟派工單、結果同一個執行資料夾。
pub const RETRY_FILE: &str = "retry.json";

/// 派工單：控制程式寫好才起背景程式，背景程式只讀。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramOrder {
    pub format: u32,
    pub job: JobId,
    pub run: u64,
    pub step_name: String,
    /// 第幾次進這一格。
    pub entry: u32,
    /// 防重做的鑰匙（`Turn::key`）。
    pub key: String,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<OrderScript>,
    /// 跑哪幾種檢查（照專案登記的 `pick` 挑出來的）；空的是全跑。跑檢查那格由背景程式照 `pick` 自己算（要看 git），控制程式不填。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<String>,
    /// 只重跑這幾個測試；空的是不限。跑檢查那格由背景程式自己算，控制程式不填。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<String>,
    /// 改到哪些路徑先跑哪幾種檢查：專案登記的那份（`store::ProjectPick`），步驟表的 `pick` 不算。空的是全跑。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pick: Vec<OrderPick>,
    /// 這件工作之前不穩過、還算數的測試（你放行之後的）：同一個再不穩就停下。跑檢查與合併那兩格有。
    /// 正本是資料檔 `checks` 表，每次組派工單現讀（`Reader::flaky_seen`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flaky_before: Vec<FlakyBefore>,
    pub started_at: Millis,
    /// 幾點前要做完；沒寫是不限。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline: Option<Millis>,
    /// 這一格會算出哪些資料（步驟表 `sets`）：只交這幾個，多交的會被當成跟表對不上。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<String>,
    /// 多久寫一次回報（毫秒）；沒寫是 10 秒。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat_every_ms: Option<u64>,
    /// 碰程式碼的動作要的：專案、兩份資料夾、工作標題。別的動作沒有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<OrderWorkspace>,
    /// 送上 GitHub 前查金鑰的設定（`outbound`）：每張程式派工單都帶，啟動時沒給 `--gitleaks` 是空的，
    /// 這時推送、開 PR、放棄收尾都不送。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbound: Option<crate::outbound::OutboundSpec>,
    /// 這一格前後要比的檔（`guard::prints`）：跑檢查、查專案、合併那三格才有（會跑專案的測試）。
    /// 合併那格只在重跑測試那一段比（`engine::program::watches_itself`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<Watch>,
    /// 誘餌登入的資料夾（`worker/decoy.rs`），跟給 AI 的同一個。跑檢查、查專案、合併那三格才有；叫假 AI 時、換版前派的沒有，
    /// 那一格改放在這次執行的資料夾裡，不會退回用真的登入。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decoy: Option<std::path::PathBuf>,
    /// `--ai-path-prepend` 給的防護資料夾：查專案那格才有，看 PATH 有沒有指到專案裡時放過它本身（`probe.rs` 的 `own_paths`）。
    /// 啟動時沒給、換版前派的沒有，那時一個都不放過。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_prepend: Option<std::path::PathBuf>,
    /// AI 最新一份 PR 說明的標題寫了什麼：收回改動那格、專案登記了標題格式、有交過 PR 說明才有，不合就當場退回
    /// （`github/title.rs` 的 `refuse`）。沒有就不查。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said_title: Option<SaidTitle>,
    /// 本機檢查的鎖檔（`checks_queue`）：跑檢查、查專案、合併三格起腳本前握住，跑完才放。正式版才有；開發版、換版前派的沒有，
    /// 那時不握，跟以前一樣跟別人同時跑。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks_lock: Option<std::path::PathBuf>,
    /// 這次執行的資料夾：背景程式讀派工單之後自己填，不寫進檔（跑檢查把腳本、回報、輸出放這裡）。
    #[serde(skip)]
    pub dir: Option<std::path::PathBuf>,
}

/// 專案登記的一條 `pick`：改到 `paths` 任何一個就跑 `run` 那幾種。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderPick {
    pub paths: Vec<String>,
    pub run: Vec<String>,
}

/// 之前不穩過的一個測試：名字與那次第一次紅的最後幾行（停下的原因要引它）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlakyBefore {
    pub name: String,
    #[serde(default)]
    pub first_red: String,
}

/// 碰程式碼的動作要知道的（`engine/program/workspace/`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderWorkspace {
    /// 這份步驟表收不收別人推的提交（`github::takes_in`）。沒寫（舊的派工單）當不收，照舊列在合併卡上。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub take_in: bool,
    /// 這份步驟表不能改 `.github/` 與登記的檢查腳本（有 `ask = "outside"` 那一關）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_judging: bool,
    /// 登記的專案（repo 在哪、遠端、主分支）。
    pub project: Project,
    /// AI 那份。
    pub ai: std::path::PathBuf,
    /// 控制程式那份。
    pub control: std::path::PathBuf,
    /// 工作標題（提交訊息第一行）。
    pub title: String,
    /// 這件工作的 PR（推分支與合併那一步記的狀態與 `head`）：收尾判「推上去了沒」「要不要刪 GitHub 上的分支」用。沒有 PR 是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<OrderPr>,
    /// 放這件工作暫存處的上層（`<產出資料夾的上層>/.foreman-staging/`）：收尾刪 `j<工作>-*`。沒設產出資料夾是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staging: Option<std::path::PathBuf>,
    /// GitHub 那四個動作（推分支、開 PR、等 CI、合併）與兩種收尾要的（刪東西、關 PR 之前自己問 GitHub）；
    /// 跑檢查那格只帶 `repo` 與 `fake`（問專案公不公開，步驟表有等 CI 與合併兩格才帶）；別的動作沒有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<OrderGithub>,
    /// 放棄的收尾才有（`workspace/tidy.rs`）：存好的放哪、這次放棄的時間、這次是不是第二段（比過才刪）。
    /// 沒有這一格（舊的派工單）當成第一段，只存、不刪。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped: Option<OrderDropped>,
}

/// 放棄的收尾那一格（巡查組，`worker/watch.rs` 的 `tidy_order`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderDropped {
    /// 存好的檔放哪，不帶副檔名：`<資料檔>-dropped/j<工作>-<建立時間>`，接 `.bundle` 是存好的程式、接 `.left.json` 是記下的樣子。
    pub keep: std::path::PathBuf,
    /// 這次放棄的時間（`jobs.place_since`）：記下的樣子帶著它，同一件又放棄一次時重新量。
    pub since: crate::store::Millis,
    /// `true` 是第二段：資料夾跟存好那刻一樣才刪，不關 PR、不連 GitHub。
    pub delete: bool,
}

/// GitHub 那四個動作（`engine/program/github/`）與兩種收尾（`engine/program/workspace/` 的 `cleanup`、`tidy`）要知道的。組派工單時從資料檔讀（`watch.rs` 的 `program_order`）。
/// 跑檢查那格只填 `repo` 與 `fake`，其他欄位是空的。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderGithub {
    /// `owner/name`：從專案登記的遠端網址解出來；用假 GitHub 時是 `fake/<專案名>`。
    pub repo: String,
    /// 用假 GitHub 時它的狀態檔；空的是叫真的 `gh`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fake: Option<std::path::PathBuf>,
    /// 資料檔裡這件工作的 PR（`prs` 那一列）；還沒開過是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<PrSaid>,
    /// 開 PR 那一格才有：控制程式組好的內文（`github/body.rs`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// 開 PR 那一格、專案登記了標題格式才有：AI 寫的標題，沒寫是空字串（算不合，不會退成工作標題）。
    /// 沒有就用工作標題，跟沒登記一樣。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// 開 PR 那一格、這件有對應的 GitHub 工作單才有：單號。合併後關掉它的那行由程式寫進內文（`open_pr.rs`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<i64>,
    /// 合併那一格才有：你同意合的那幾版（按〔合併〕時看到的、〔先同意合併〕勾著時的、〔做到好〕過合併那關時的、程式併主分支後推的），沒有的不列。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approved: Vec<String>,
    /// 等檢查那一格、先前的同意還算數才有：你最近一次同意合的是哪一版（`Reader::agreed`）。
    /// 綠了就比現在這一版是不是只多了解衝突的那幾處（`since_agreed.rs`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agreed: Option<String>,
    /// 合併那一格、與帶著 `only_you` 的等檢查那一格才有：程式自己把主分支併進來的那一版（上一個提交是你同意的）能不能算你同意的。
    /// 你收回同意（取消〔先同意合併〕、按〔停〕）之後沒再按過〔合併〕是 false（`Reader::carried_allowed`）。沒寫（舊的派工單）當 false：寧可停下等你。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub carried_allowed: bool,
    /// 等檢查與合併兩格、專案登記了才有：改到就一定要使用者本人按〔合併〕的檔（`only_you::list_for`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only_you: Vec<String>,
    /// 有 `only_you` 才帶：使用者本人在網頁按〔合併〕時看到的那一版，之後退回過就沒有（`Reader::pressed_head`）。
    /// `approved` 混著程式自己記的，分不出是不是本人按的，所以另開一欄。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressed: Option<String>,
    /// 有 `only_you`、開著〔做到好〕、而且審程式的題目問過「有沒有把檢查或權限放鬆」才帶：〔做到好〕過合併那關時的那一版
    /// （`grants` 裡 `through` 的 `head`，`Reader::through_head`）。合併那格改到指定的檔時，`pressed` 或它蓋得到就合。
    /// 跟 `pressed` 分兩欄：混在一起的話，卡上「本人按過」會說謊。按〔停〕之後就沒有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub through: Option<String>,
    /// 有 `only_you`、面板的〔工具自己合〕管得到、而且審程式的題目問過「有沒有把檢查或權限放鬆」才帶：總開關讓這件過合併那關時的那一版
    /// （`prs.own_head`，`Reader::own_head`）。跟 `through` 同一個用法，分開一欄：卡上寫的「是誰同意的」才不會混。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<String>,
    /// 推分支那格才有：你看過的那份 `.github/` 改動的指紋（`Job::looked`）。沒寫（沒看過、舊的派工單）當空的：改到就不推。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub looked: String,
    /// 推分支那格才有：這件的步驟表有沒有「推上去前看一眼」那一關，停下的字照它寫能按什麼。沒寫當沒有。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks_ci: bool,
    /// 等檢查、合併兩格才有：這台電腦最近一次整套檢查，結論是過的才帶。沒有（含舊的派工單）就不能代替 GitHub 的檢查。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<LocalPass>,
    /// 等檢查那一格才有：同一次檢查，結論是沒過的才帶。跟 `local` 分兩欄：漏讀一欄只會停下，不會把沒過的當成過。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_red: Option<LocalRed>,
    /// 合併那一格才有：等檢查那格是靠這台電腦的結果判過的（`prs.local_only`），已經等過一次「沒有檢查」，不必再等。
    /// 沒寫（舊的派工單）當 false：照等。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_only: bool,
    /// 等檢查與合併兩格才有：最近一次跑檢查那格的腳本留給 GitHub 跑的關名（`Reader::left_to_github`）。
    /// 有名字時，判綠之後逐台核對這幾關真的綠了（`github/left.rs`）；空的（含舊的派工單）不核對。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
    /// 等檢查那一格、有條件「只差檢查有沒有過」才有：整份逐條結果，判綠時由程式回答標了的那幾條（`github/only_checks.rs`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<Judged>,
    /// 多久查一次 GitHub、回錯後第一次隔多久再試（毫秒）；空的是 15 秒。只有測試給。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_ms: Option<u64>,
    /// PR 上一個檢查都沒出現多久算「沒有檢查」（毫秒，從 `pr.updated_at` 算）；空的是 10 分鐘。只有測試給。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_checks_ms: Option<u64>,
    /// GitHub 連續回錯多久就停下（毫秒）；空的是 28 分鐘。收尾那格給 2 分鐘，其餘只有測試給。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errors_ms: Option<u64>,
}

/// 派工單帶的 PR：狀態（`prs.state`）與那時的那一版（`prs.head`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderPr {
    pub state: String,
    pub head: String,
}

/// 格子 `script` 指的檔：表裡寫的路徑與凍結的內容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderScript {
    pub path: String,
    pub text: String,
}

/// 結果：只寫一次。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramFinish {
    pub format: u32,
    pub run: u64,
    pub outcome: ProgramOutcome,
    /// 檢查腳本的回報（跑檢查、等 GitHub 檢查的動作才有）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<CheckReport>,
    /// 跟 `report` 一起交的其他檢查結果（不穩、測的是哪一顆、是不是全套……）；有 `report` 才看。
    /// 舊的結果檔沒有這欄：當成本機、看不出其他的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<CheckFacts>,
    /// 查專案那格查到的（`engine/program/probe.rs`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<ProbeSaid>,
    /// 改到 `.github/` 的內容（`workspace/ci.rs` 的 `CiNote`，JSON）：取回那格有改到、步驟表有列 `ci_files` 才有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci: Option<String>,
    /// 等檢查那格回答了「只差檢查有沒有過」的條件才有：整份改好的逐條結果。結果是過才看。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judged: Option<Judged>,
    /// 盯著的檔變了時頁頂那一句，與這次執行的起點比過了沒：同工人的結果（`worker::message::Finish`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compared: bool,
}

/// 檢查在哪裡跑的：本機（控制程式那份）或 GitHub 上的自動檢查。資料檔 `checks.place` 的寫法。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckPlace {
    #[default]
    Local,
    Ci,
}

impl CheckPlace {
    pub fn as_str(self) -> &'static str {
        match self {
            CheckPlace::Local => "local",
            CheckPlace::Ci => "ci",
        }
    }
}

/// 一格檢查交回的（`report` 以外）。存進資料檔 `checks` 那一列（`017_check_head.sql`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckFacts {
    #[serde(default)]
    pub place: CheckPlace,
    /// 這一格的結論：`passed`、`failed`、`stopped`（`foreman_core::check_run::Verdict::code`）。
    pub outcome: String,
    /// 紅了單獨重跑就過的；同一格兩輪都不穩的名字出現兩次。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flaky: Vec<String>,
    /// 不穩那輪第一次跑輸出的最後幾行。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_red: Option<String>,
    /// 測的是哪一顆提交（跑前跑後核對過沒變）。
    pub head: String,
    /// 交的那份是不是全套（沒照 `pick` 挑）。
    pub full: bool,
    /// 這次的改動有動到專案登記的檢查腳本（跑的是主分支那版）。
    #[serde(default)]
    pub script_changed: bool,
    /// 跑檢查那格才有：腳本說留給 GitHub 跑的關名（回報的 `left`），空的是什麼都沒留。合併那格的重跑與舊的結果檔沒有
    /// （資料檔存成 `NULL`，不當名單）。存進 `checks.left_to`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<Vec<String>>,
}

/// 過（帶算出來的資料）、不過（照步驟表退回）、沒做完（停下等你）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProgramOutcome {
    Passed {
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        facts: BTreeMap<String, Value>,
        /// GitHub 那幾個動作看到的 PR：跟這件事同一筆寫進資料檔的 `prs`（事件被拒就不寫）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pr: Option<PrSaid>,
    },
    Failed {
        reason: String,
        /// 同上（合併時發現 PR 多了你沒看過的一版，退回等 CI，同一筆記下新的那一版）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pr: Option<PrSaid>,
    },
    Broken {
        reason: String,
        /// 收尾那格問過 GitHub 才有：是哪一種（`decide::merge_doubt` 讀它，不看 `reason` 的字）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        doubt: Option<MergeDoubt>,
    },
    /// 跟主分支有文字衝突（等檢查與合併會交）：帶衝突記號的內容已經放進 AI 那份，照步驟表的 `on_conflict` 退回。
    /// `reason` 是給 AI 看的那句（衝突的檔與怎麼解）。
    Conflict {
        reason: String,
        /// 等檢查那格一律帶（PR 那一版可能是別人剛推的）；合併那格算出的「不是控制程式推的提交」跟資料檔記的不一樣時才帶：解完衝突它們就進了控制程式那份，之後算不出來。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pr: Option<PrSaid>,
    },
}

/// 背景程式正在重試的那個動作卡在哪：GitHub 那四格連續回錯第 2 次起寫進執行資料夾的 `retry.json`，
/// 接回或停下時刪掉；巡查每次讀到新回報時讀它，原文存進資料檔 `runs.retry`，網頁後端再讀成 `ai.retry`。
/// 三處都用這一個型別序列化，欄位只加不改（同檔頭的規則）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetryNote {
    pub format: u32,
    /// 動作名（`push-branch`、`open-pr`、`wait-ci`、`merge`）。
    pub action: String,
    /// 這一串連續失敗到第幾次（GitHub 回「還在跑」就從頭數）。
    pub attempt: u32,
    /// 這一串第一次失敗的時間。
    pub since: Millis,
    /// 下一次重試的時間。
    pub next_at: Millis,
    /// 再不行就停下的時間（派工單時限前 1 分鐘，或連續回錯滿 28 分鐘，先到的那個）。
    pub give_up_at: Millis,
    /// 最後一次的錯，原文（跟停下原因引的是同一句）。
    pub raw: String,
}

impl RetryNote {
    pub fn new(
        action: &str,
        attempt: u32,
        since: Millis,
        next_at: Millis,
        give_up_at: Millis,
        raw: &str,
    ) -> RetryNote {
        RetryNote {
            format: FORMAT,
            action: action.to_string(),
            attempt,
            since,
            next_at,
            give_up_at,
            raw: raw.to_string(),
        }
    }

    /// 存進資料檔的那一份原文（JSON）。
    pub fn to_text(&self) -> String {
        // 只有字串與數字，序列化不會失敗。
        serde_json::to_string(self).unwrap_or_default()
    }

    /// 從資料檔的原文讀回來；格式號不對或欄位缺了回錯（給人看的一句）。
    pub fn parse(raw: &str) -> Result<RetryNote, String> {
        let note: RetryNote =
            serde_json::from_str(raw).map_err(|_| "內容的格式不對".to_string())?;
        if note.format != FORMAT {
            return Err(format!("格式號 {} 不認得", note.format));
        }
        Ok(note)
    }
}

/// 寫 `retry.json`：整檔改名換掉，讀的人不會讀到一半。不等磁碟：停電後那次執行會重起、從頭數，舊的這份沒有用。
pub fn write_retry(dir: &Path, note: &RetryNote) -> std::io::Result<()> {
    write_json_unsynced(dir, RETRY_FILE, note)
}

/// 刪 `retry.json`；本來就不在不算錯。
pub fn clear_retry(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(dir.join(RETRY_FILE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// 讀 `retry.json` 的原文（存進資料檔用）：檔不在回 `Ok(None)`；格式號不對、讀不懂回錯。
pub fn read_retry(dir: &Path) -> Result<Option<String>, ReadError> {
    let note: Option<RetryNote> = read_json(dir, RETRY_FILE, FORMAT)?;
    Ok(note.map(|n| n.to_text()))
}

/// 寫派工單（資料夾不在會先建）。等磁碟：背景程式做的是對外的事，停電後要認得出它做過什麼。
pub fn write_order(dir: &Path, order: &ProgramOrder) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    write_json(dir, ORDER_FILE, order)
}

pub fn write_finish(dir: &Path, finish: &ProgramFinish) -> std::io::Result<()> {
    write_json(dir, RESULT_FILE, finish)
}

/// 檔不在回 `Ok(None)`。
pub fn read_order(dir: &Path) -> Result<Option<ProgramOrder>, ReadError> {
    read_json(dir, ORDER_FILE, FORMAT)
}

/// 裡面帶的檢查回報說不通時，整份算讀不懂（跟單獨讀回報同一套規則）。
pub fn read_finish(dir: &Path) -> Result<Option<ProgramFinish>, ReadError> {
    let finish: Option<ProgramFinish> = read_json(dir, RESULT_FILE, FORMAT)?;
    let report = finish.as_ref().and_then(|f| f.report.as_ref());
    match report.and_then(foreman_core::check_report::CheckReport::problem) {
        Some(why) => {
            let text = read_text(dir, RESULT_FILE, RUN_FILE_MAX).map_err(ReadError::Io)?;
            Err(ReadError::Bad {
                why,
                head: head(&text),
            })
        }
        None => Ok(finish),
    }
}
