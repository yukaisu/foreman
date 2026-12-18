//! 對話編號紀錄檔：每件工作一個，`<放執行資料夾的上層>/j<工作>-talks.json`，只記「對話名字 → 對話編號」，
//! 不存對話內容。工人被砍後重派的那一次，拿它把 AI 接回同一段對話。
//!
//! 誰寫：只有工人，而且只在 AI 印出「對話開了」那一行的時候（起 AI 之前就記的話，AI 還沒真的開對話就被砍，
//! 下一次會去接一段不存在的對話）。同一件工作同時最多一個工人（`watch.rs` 的不變量），所以不加鎖、暫存檔名固定。
//! 控制程式只讀不寫：起 AI 前查你在編輯器開著要接回的那段沒（`watch.rs` 的 `editor_check`），`job show` 印打開的做法；
//! 這件工作的歸屬記號對不上時把它改名搬開（`watch.rs` 的 `prepare_work`）。
//!
//! 格式號自己一個（`TALKS_FORMAT`），不跟三種訊息共用：訊息改格式時，舊的紀錄檔不該跟著全部讀不懂。

use super::message::{ReadError, read_json, write_json};
use crate::store::JobId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 對話編號紀錄檔現在的格式號。
pub const TALKS_FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Talks {
    format: u32,
    talks: BTreeMap<String, String>,
}

fn file_name(job: JobId) -> String {
    format!("j{job}-talks.json")
}

/// 紀錄檔在哪：`root` 是放執行資料夾的上層。只在這裡拼。
pub fn talks_path(root: &Path, job: JobId) -> PathBuf {
    root.join(file_name(job))
}

/// 讀這件工作記過的對話。檔不在回空的表。
pub fn read_talks(root: &Path, job: JobId) -> Result<BTreeMap<String, String>, ReadError> {
    let talks: Option<Talks> = read_json(root, &file_name(job), TALKS_FORMAT)?;
    Ok(talks.map(|t| t.talks).unwrap_or_default())
}

/// 記一筆（同名蓋掉），整檔換掉。
pub fn remember(root: &Path, job: JobId, name: &str, id: &str) -> Result<(), String> {
    let mut talks = read_talks(root, job).map_err(|e| e.to_string())?;
    talks.insert(name.to_string(), id.to_string());
    let value = Talks {
        format: TALKS_FORMAT,
        talks,
    };
    write_json(root, &file_name(job), &value).map_err(|e| e.to_string())
}
