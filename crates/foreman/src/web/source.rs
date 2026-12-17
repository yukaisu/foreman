//! 網頁要的資料從哪來。「把工作整理成畫面要的樣子」是另一件在做的事（`web/data/`），這裡只定兩邊怎麼接：
//! 網頁後端只認 `Source` 這四支，那邊做好之前用 `Empty`，測試用自己的。
//!
//! `Empty` 給的是格式說明「一包首頁資料」裡一定要有的欄位、沒有任何工作；可以整欄不給的那九欄不給，
//! 畫面就會寫「還沒接上」，不會讓人以為真的沒有。

use crate::store::read::Reader;
use crate::store::{JobId, Millis, StoreError};
use serde_json::{Value, json};
use std::path::PathBuf;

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
    /// 整包。`boot`、`paired`、`buttons_open`、`buttons_off_raw`、`web_version` 五欄由網頁後端蓋掉。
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
}

/// 還沒接上時的樣子。
pub struct Empty;

const NOT_WIRED: &str = "這一塊還沒接上";

impl Source for Empty {
    fn home(&self, reader: &Reader, now: Millis) -> Result<Value, StoreError> {
        Ok(json!({
            "format": FORMAT,
            "at": now,
            "mode": "normal",
            "last_seen_all_at": reader.web_state()?.seen_all_at,
            "buttons": {},
            "revisions": [],
            "jobs": [],
            "upgrade_raw": null,
            "health": [],
            "accounts": [],
        }))
    }

    fn panel(&self, _: &Reader, _: Ask, _: Millis) -> Result<Value, Miss> {
        Err(Miss::NotFound(NOT_WIRED.to_string()))
    }

    fn output(&self, _: &Reader, _: JobId, _: &str) -> Result<(PathBuf, FileKind), Miss> {
        Err(Miss::NotFound(NOT_WIRED.to_string()))
    }

    fn mockup_image(&self, _: &Reader, _: JobId, _: i64, _: &str) -> Result<PathBuf, Miss> {
        Err(Miss::NotFound(NOT_WIRED.to_string()))
    }
}
