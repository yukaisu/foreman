//! 工作裡的 AI 派了哪幾個小幫手（`helpers` 表）：一個一列，`foreman job show` 照時間插進歷史。
//!
//! 來源是執行資料夾的 `helpers.jsonl`（工人寫的，`worker::helpers`）；檔有變時巡查整份讀、用 `merge` 併成一個一筆，
//! 跟對話走同一條路寫進來（`chat::RunChat::helpers`）：收結果那輪跟結果同一筆寫、不加工作的版本號。
//!
//! 同一個小幫手的幾筆怎麼併，`merge` 與寫入那句（`apply.rs` 的 `write_helper`）各寫一次，要一樣（`tests/store_helpers.rs` 比）：
//! 開始與「做什麼」用第一筆的；結束用第一筆的，但原本不是 `line`、後來有 `line` 就換成它（只有它有次數與時間）。
//! 所以整份重送幾次、控制程式抄到一半重開，結果都一樣。

use super::denials::count;
use super::{JobId, Millis, StoreError};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

/// `HelperEnd::from`：Claude Code 印的結束行（三種各是什麼見 `worker::helpers::EndFrom`）。
pub const LINE: &str = "line";
/// `HelperEnd::from`：主 AI 收到它的回報。
pub const REPLY: &str = "reply";
/// `HelperEnd::from`：AI 斷線或重交、換了一支，它跟著停了。
pub const ROUND: &str = "round";

/// 一個小幫手。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HelperNote {
    /// 那次執行的第幾個，從 1 數。
    pub nth: i64,
    pub kind: String,
    /// 派工時寫的「做什麼」，工人寫的時候遮過字。
    pub what: String,
    /// 開始那行壞了是空的。
    pub started_at: Option<Millis>,
    /// 沒記到結束是空的。
    pub end: Option<HelperEnd>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HelperEnd {
    pub at: Millis,
    /// 從哪裡看出它結束（`LINE`、`REPLY`、`ROUND`）。
    pub from: String,
    /// Claude Code 寫的狀態原字；沒寫是空的。
    pub status: Option<String>,
    /// 主 AI 拿不拿得到它的回報；不知道是空的。
    pub reported: Option<bool>,
    pub tools: Option<i64>,
    pub ms: Option<i64>,
}

/// 讀出來的一列：多了哪一次執行，與那次執行現在怎樣。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperRow {
    pub run: u64,
    pub helper: HelperNote,
    /// 找不到那次執行的紀錄是空的。
    pub place: Option<RunPlace>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunPlace {
    /// 第幾格，從 0 數。
    pub step: usize,
    pub ended_at: Option<Millis>,
    /// 同 `RunRow::result`。
    pub result: Option<String>,
}

/// 照先後給的幾筆併成每個小幫手一筆，照第幾個排。
pub fn merge(notes: impl IntoIterator<Item = HelperNote>) -> Vec<HelperNote> {
    let mut out: BTreeMap<i64, HelperNote> = BTreeMap::new();
    for n in notes {
        match out.entry(n.nth) {
            Entry::Vacant(e) => {
                e.insert(n);
            }
            Entry::Occupied(mut e) => {
                let old = &mut e.get_mut().end;
                let better = |new: &HelperEnd| match old {
                    None => true,
                    Some(old) => old.from != LINE && new.from == LINE,
                };
                if n.end.as_ref().is_some_and(better) {
                    *old = n.end;
                }
            }
        }
    }
    out.into_values().collect()
}

/// 這件工作派過的每一個，照執行與第幾個。
pub(super) fn of_job(conn: &Connection, job: JobId) -> Result<Vec<HelperRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT h.run, h.nth, h.kind, h.what, h.started_at, h.ended_at, h.end_from, h.status, h.reported, \
         h.tools, h.ms, r.step, r.ended_at, r.result \
         FROM helpers h LEFT JOIN runs r ON r.job_id = h.job_id AND r.run = h.run \
         WHERE h.job_id = ?1 ORDER BY h.run, h.nth",
    )?;
    let rows = stmt.query_map([job], |r| {
        let end = match r.get::<_, Option<Millis>>(5)? {
            Some(at) => Some(HelperEnd {
                at,
                from: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
                status: r.get(7)?,
                reported: r.get(8)?,
                tools: r.get(9)?,
                ms: r.get(10)?,
            }),
            None => None,
        };
        let step = r.get::<_, Option<i64>>(11)?;
        let place = match step.and_then(|s| usize::try_from(s).ok()) {
            Some(step) => Some(RunPlace {
                step,
                ended_at: r.get(12)?,
                result: r.get(13)?,
            }),
            None => None,
        };
        Ok(HelperRow {
            run: count(r.get(0)?),
            helper: HelperNote {
                nth: r.get(1)?,
                kind: r.get(2)?,
                what: r.get(3)?,
                started_at: r.get(4)?,
                end,
            },
            place,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
