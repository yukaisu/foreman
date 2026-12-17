//! 程式格子放到背景做時（動作名單標 `background` 的），控制程式與那支背景程式（`foreman program`，`cmd_program.rs`）
//! 之間的兩種訊息：派工單與結果。回報跟工人共用 `beat.json`（`worker::message::Beat`）。
//! 起、看期限、重開後接回跟 AI 格子同一套（`worker/watch.rs`）。
//!
//! 規則跟工人那三種訊息一樣（`worker/message.rs` 檔頭）：多一個不認得的欄位照樣讀、格式號不認得才拒讀；
//! 只加欄位不換格式號，新欄位給 `#[serde(default)]`。各動作自己要交回的東西（例如 PR 號、網址）由做那個動作的程式加選填欄位。
//! 檔放在同一次執行的資料夾（`worker::message::run_dir`），名字跟工人的不同，不會互相蓋掉。

pub use crate::store::PrSaid;
use crate::store::{JobId, Millis, Project};
use crate::worker::message::{ReadError, head, read_json, write_json};
use foreman_core::check_report::CheckReport;
use foreman_core::table::Value;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// 兩種訊息現在的格式號。
pub const FORMAT: u32 = 1;
pub const ORDER_FILE: &str = "program-order.json";
pub const RESULT_FILE: &str = "program-result.json";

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
    /// 跑哪幾種檢查（步驟表 `pick` 挑出來的）；空的是全跑。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<String>,
    /// 只重跑這幾個測試；空的是不限。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<String>,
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
}

/// 碰程式碼的動作要知道的（`engine/program/workspace/`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderWorkspace {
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
    /// GitHub 那四個動作（推分支、開 PR、等 CI、合併）要的；別的動作沒有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<OrderGithub>,
}

/// GitHub 那四個動作要知道的（`engine/program/github/`）。組派工單時從資料檔讀（`watch.rs` 的 `program_order`）。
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
    /// 合併那一格才有：你同意合的那幾版（按〔合併〕時看到的、〔先同意合併〕勾著時的、程式併主分支後推的），沒有的不列。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approved: Vec<String>,
    /// 多久查一次 GitHub、回錯後第一次隔多久再試（毫秒）；空的是 15 秒。只有測試給。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_ms: Option<u64>,
    /// PR 上一個檢查都沒出現多久算「沒有檢查」（毫秒，從 `pr.updated_at` 算）；空的是 10 分鐘。只有測試給。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_checks_ms: Option<u64>,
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
    },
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
    match report.and_then(|r| r.problem()) {
        Some(why) => {
            let text = std::fs::read_to_string(dir.join(RESULT_FILE)).map_err(ReadError::Io)?;
            Err(ReadError::Bad {
                why,
                head: head(&text),
            })
        }
        None => Ok(finish),
    }
}
