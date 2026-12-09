//! 資料檔：所有工作的狀態存在一個 SQLite 檔裡，程式關掉重開還在。
//!
//! - 結構（有哪些表、哪些欄位）寫在 `crates/foreman/migrations/`，一個編號一個檔，由 `schema` 照順序跑。
//! - 寫只走 `writer`：要寫的程式先在資料檔旁邊的鎖檔掛上記號，同一時間只有一支掛得上；
//!   寫入由一條專門的執行緒一次做一件。整個 repo 只有 `writer.rs` 開「可寫」的連線
//!   （`tests/store_single_writer.rs` 守）。
//! - 讀走 `read`：用只能讀的方式開，不掛鎖、不會被擋。

pub mod read;
pub mod schema;
pub mod writer;

use foreman_core::decide::Job;
use foreman_core::snapshot::{Snapshot, ThawError};
use foreman_core::table::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

/// 工作的編號，從 1 起、不重用。
pub type JobId = i64;
/// 時間：UTC、從 1970 起算的毫秒數。
pub type Millis = i64;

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
    /// 從哪條舊線搬來（舊編號）。
    pub moved_from: Option<String>,
}

/// 讀回來的一件工作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRow {
    pub id: JobId,
    /// 每寫一次加 1；開工作時是 1。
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
    pub moved_from: Option<String>,
    pub created_at: Millis,
    pub updated_at: Millis,
}

/// 寫成功之後發給訂閱者的通知：哪件工作變了、變成第幾版。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Changed {
    pub job: JobId,
    pub version: i64,
}

/// 資料檔的錯。測試比種類，不比句子。
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// 要等的工作不存在。
    NoSuchJob(JobId),
    /// 專案是空的。
    EmptyProject,
    /// 存的狀態讀不回來。
    BadState {
        job: JobId,
        detail: String,
    },
    /// 寫入的執行緒已經結束。
    Closed,
    Db(String),
    Io(String),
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
            StoreError::NoSuchJob(id) => write!(f, "要等的工作 {id} 不存在"),
            StoreError::EmptyProject => write!(f, "專案不能是空的"),
            StoreError::BadState { job, detail } => {
                write!(f, "工作 {job} 存的狀態讀不回來：{detail}")
            }
            StoreError::Closed => write!(f, "寫入資料檔的執行緒已經結束，這次沒有寫"),
            StoreError::Db(detail) => write!(f, "資料檔出錯：{detail}"),
            StoreError::Io(detail) => write!(f, "讀寫檔案出錯：{detail}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Db(e.to_string())
    }
}
