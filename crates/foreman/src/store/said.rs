//! AI 交的文字、短句、示意圖：型別，與照格子名讀回來。寫在 `apply.rs` 的 `write_said`（跟收下事件同一筆交易）。
//!
//! 讀的時候一律照格子名，不照序號：換版後格子的位置會動。

use super::apply::{json_error, sql_int};
use super::read::Reader;
use super::{JobId, JobRow, StoreError};
use foreman_core::decide::{Note, Skip};
use foreman_core::snapshot::Frozen;
use foreman_core::table::Table;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 跟一件事一起寫進資料檔的東西。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// 這次執行的 AI 交的。
    Gave(Gave),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Gave {
    /// （種類, 全文）。
    pub texts: Vec<(String, String)>,
    /// （哪一句, 內容）：一句是字串，怎麼做是字串陣列，刪掉的測試是 `[{test, why}]`。
    pub lines: Vec<(String, serde_json::Value)>,
    pub mockups: Vec<Image>,
}

/// 一張示意圖：檔名（不帶資料夾）、內容的 SHA-256、長寬。資料檔 `mockups.images` 與工人的結果檔用同一個長相。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Image {
    pub name: String,
    pub sha: String,
    pub w: u32,
    pub h: u32,
}

/// 一個格子走過的樣子。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Visit {
    /// 進過的每次執行與那是第幾次進格，舊的在前。
    pub runs: Vec<(u64, u32)>,
    /// 最後一次走到它時跳過了：為什麼（「changed_lines 不大於 50」）。之後又進過就是空的。
    pub skipped: Option<String>,
}

/// 前面一格交的，給後面那格的題目用。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Handed {
    pub step: String,
    /// 第幾次進那一格時交的。
    pub entry: u32,
    /// （種類, 全文）。
    pub texts: Vec<(String, String)>,
    /// 示意圖的檔名。
    pub mockups: Vec<String>,
    /// 沒有東西可以讀的原因。
    pub missing: Option<String>,
}

impl Reader {
    /// 這件工作走過的每個格子，照名字。從歷史走一遍，遇到換版就換表；讀不回來的舊版那幾段認不出名字，略過。
    pub fn visits(&self, row: &JobRow) -> Result<BTreeMap<String, Visit>, StoreError> {
        let history = self.history(row.id)?;
        let first = history.iter().find_map(|h| match &h.note {
            Note::TableSwitched { from, .. } => Some(from.as_str()),
            _ => None,
        });
        let mut table = self.table_or_none(first.unwrap_or(&row.fingerprint))?;
        let mut out: BTreeMap<String, Visit> = BTreeMap::new();
        for h in &history {
            let step = match &h.note {
                Note::TableSwitched { to, .. } => {
                    table = self.table_or_none(to)?;
                    continue;
                }
                Note::Entered { step, .. } | Note::Skipped { step, .. } => *step,
                _ => continue,
            };
            let Some(s) = table.as_ref().and_then(|t| t.steps.get(step)) else {
                continue;
            };
            let visit = out.entry(s.id.clone()).or_default();
            match &h.note {
                Note::Entered { run, entry, .. } => {
                    visit.runs.push((*run, *entry));
                    visit.skipped = None;
                }
                Note::Skipped { why, .. } => {
                    visit.skipped = Some(match why {
                        Skip::NoChildren => "沒有要開的子工作".to_string(),
                        // 同一筆資料寫了兩條條件時分不出是哪一條，都列。
                        Skip::CondFalse { fact } => (s.when.iter())
                            .filter(|c| c.fact == *fact)
                            .map(|c| c.unmet())
                            .collect::<Vec<_>>()
                            .join("，或 "),
                    });
                }
                _ => {}
            }
        }
        Ok(out)
    }

    fn table_or_none(&self, fingerprint: &str) -> Result<Option<Table>, StoreError> {
        match self.frozen(fingerprint) {
            Ok(Frozen { table, .. }) => Ok(Some(table)),
            Err(StoreError::NoSuchSnapshot(_) | StoreError::BadSnapshot(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// `steps` 這幾格最近一次交的，照給的順序。最後一次走到時跳過的不拿更早那次的：那份講的已經不是現在這一輪。
    pub fn handed(&self, row: &JobRow, steps: &[String]) -> Result<Vec<Handed>, StoreError> {
        let visits = self.visits(row)?;
        steps
            .iter()
            .map(|step| {
                let none = |why: String| Handed {
                    step: step.clone(),
                    missing: Some(why),
                    ..Handed::default()
                };
                let Some(visit) = visits.get(step) else {
                    return Ok(none("還沒交：還沒走到那格。".to_string()));
                };
                if let Some(why) = &visit.skipped {
                    return Ok(none(format!("跳過了：{why}。")));
                }
                for (run, entry) in visit.runs.iter().rev() {
                    let texts = self.texts_of(row.id, *run)?;
                    let mockups = self.mockups_of(row.id, *run)?;
                    if !texts.is_empty() || !mockups.is_empty() {
                        return Ok(Handed {
                            step: step.clone(),
                            entry: *entry,
                            texts,
                            mockups,
                            missing: None,
                        });
                    }
                }
                Ok(none("那格做過，但沒有存下它交的。".to_string()))
            })
            .collect()
    }

    fn texts_of(&self, job: JobId, run: u64) -> Result<Vec<(String, String)>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT kind, body FROM texts WHERE job_id = ?1 AND run = ?2 ORDER BY kind")?;
        let rows = stmt
            .query_map(params![job, sql_int(run)?], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    fn mockups_of(&self, job: JobId, run: u64) -> Result<Vec<String>, StoreError> {
        let images: Option<String> = (self.conn)
            .query_row(
                "SELECT images FROM mockups WHERE job_id = ?1 AND run = ?2",
                params![job, sql_int(run)?],
                |r| r.get(0),
            )
            .optional()?;
        let images: Vec<Image> = match images {
            None => return Ok(Vec::new()),
            Some(text) => serde_json::from_str(&text).map_err(json_error)?,
        };
        Ok(images.into_iter().map(|i| i.name).collect())
    }
}
