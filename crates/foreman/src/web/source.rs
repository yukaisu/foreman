//! 網頁要的資料從哪來：網頁後端只認 `Source` 這四支。控制程式用 `Live`，從資料檔把真的工作整理成畫面要的樣子
//! （`web/data/`）；測試用自己的。

use crate::paused_work;
use crate::store::read::Reader;
use crate::store::{Changed, JobId, Millis, StoreError};
use crate::web::data;
use crate::worker::gate::Gate;
use crate::workspace::Places;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

/// 網頁格式的版本，正本是 `web/format/README.md` 第一行（`tests/web_server.rs` 對回去）。
pub const FORMAT: i64 = 4;

/// 面板要哪一份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Job(JobId),
    Revision(i64),
    Report(i64),
    Digest(String),
    Standup(i64),
    Prevent,
}

/// 拿不到：沒有那一份，或讀的時候出錯。字是給人看的原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Miss {
    NotFound(String),
    Server(String),
}

/// 產出的檔是哪一種。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Text,
    Table,
    Image,
    Other,
}

pub trait Source: Send + Sync + 'static {
    /// 整包。`boot`、`paired`、`buttons_open`、`buttons_off_raw`、`web_version`、`discuss` 六欄由網頁後端蓋掉。
    fn home(&self, reader: &Reader, now: Millis) -> Result<Value, StoreError>;
    /// 一份面板，回整個成功回應（含 `format`、`ok`）。
    fn panel(&self, reader: &Reader, ask: Ask, now: Millis) -> Result<Value, Miss>;
    /// 一件工作產出資料夾裡的一個檔：在哪、是哪一種。檔名合不合格由這裡查。
    fn output(&self, reader: &Reader, job: JobId, name: &str) -> Result<(PathBuf, FileKind), Miss>;
    /// 一件工作第 `n` 版示意圖裡的一張。
    fn mockup_image(
        &self,
        reader: &Reader,
        job: JobId,
        n: i64,
        name: &str,
    ) -> Result<PathBuf, Miss>;
    /// 不經過資料檔的變動（起 AI 前那幾關的結果）：變了收到一則，網頁照樣跟瀏覽器說一聲。沒有是空的。
    fn changes(&self) -> Option<Receiver<Changed>> {
        None
    }
    /// 起 AI 前那幾關的結果；按鈕成功後讀回那一件要帶上。沒有是 `None`（當作都過）。
    fn gate(&self) -> Option<Gate> {
        None
    }
}

/// 資料檔裡真的工作，加上看工人的那一塊每輪算的起 AI 前那幾關（`worker/gate.rs`，每件工作的 `ai.blocked`、
/// 沒設 7 天那道擋的頁頂提醒）。`places` 是兩份程式碼放哪；沒給的，面板的 `paused_work` 一律 null。
pub struct Live {
    pub gate: Gate,
    pub places: Option<Places>,
}

impl Source for Live {
    fn home(&self, reader: &Reader, now: Millis) -> Result<Value, StoreError> {
        data::home_gated(reader, now, &self.gate)
    }

    fn changes(&self) -> Option<Receiver<Changed>> {
        Some(self.gate.subscribe())
    }

    fn gate(&self) -> Option<Gate> {
        Some(self.gate.clone())
    }

    fn panel(&self, reader: &Reader, ask: Ask, now: Millis) -> Result<Value, Miss> {
        let (mut all, paused) = data::panel_gated(reader, &self.gate, ask, now)?;
        // 要叫 git、讀 AI 的資料夾，所以等讀完資料檔、放掉唯讀交易才算。
        if let (Some(asked), Some(places)) = (paused, &self.places) {
            all["panel"]["paused_work"] = paused_work::shown(places, &asked, now);
        }
        Ok(all)
    }

    fn output(&self, reader: &Reader, job: JobId, name: &str) -> Result<(PathBuf, FileKind), Miss> {
        data::output(reader, job, name)
    }

    fn mockup_image(
        &self,
        reader: &Reader,
        job: JobId,
        n: i64,
        name: &str,
    ) -> Result<PathBuf, Miss> {
        data::mockup_image(reader, job, n, name)
    }
}
