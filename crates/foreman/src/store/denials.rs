//! AI 的動作被擋下的紀錄（`denials` 表）：一筆一列，`foreman job show` 照時間插進歷史，新首頁的面板列最近幾筆。
//!
//! 來源是執行資料夾的 `asks.jsonl`（工人寫的，`crate::guard`）；巡查讀新的幾行，跟對話走同一條路寫進來
//! （`chat::RunChat::denied`）：收結果那輪跟結果同一筆寫、不加工作的版本號、同一行重讀只寫一次。

use super::{JobId, Millis, StoreError};
use rusqlite::{Connection, Row, params};

/// 一筆擋下。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Denied {
    /// `asks.jsonl` 的第幾行（從 1 數）。
    pub n: u64,
    pub at: Millis,
    pub tool: String,
    /// 指令或檔案路徑，工人寫的時候遮過字；其他工具是空的。
    pub what: String,
    /// 誰擋的：`list`、`claude_code`。
    pub layer: String,
    /// `claude_code` 再細分（`guard::BY_AUTO_MODE` 是模型判斷）；不知道是空的。
    pub by: Option<String>,
    pub rule: Option<String>,
    pub why: Option<String>,
    /// 哪個小幫手下的；空的是主 AI 下的，或資料檔第 41 版之前記的。
    pub agent: Option<String>,
}

/// 讀出來的一列：多了哪一次執行、第幾格（從 0 數；執行紀錄對不到是空的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeniedRow {
    pub run: u64,
    pub step: Option<usize>,
    pub denied: Denied,
}

/// 資料檔的整數換成從 0 起的數；負的（只有手改資料檔）當 0。
pub(super) fn count(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

const SELECT: &str = "SELECT d.run, r.step, d.n, d.at, d.tool, d.what, d.layer, d.by, d.rule, d.why, d.agent \
     FROM denials d LEFT JOIN runs r ON r.job_id = d.job_id AND r.run = d.run \
     WHERE d.job_id = ?1";

/// `SELECT` 的一列。
fn row(r: &Row) -> rusqlite::Result<DeniedRow> {
    Ok(DeniedRow {
        run: count(r.get(0)?),
        step: r
            .get::<_, Option<i64>>(1)?
            .and_then(|s| usize::try_from(s).ok()),
        denied: Denied {
            n: count(r.get(2)?),
            at: r.get(3)?,
            tool: r.get(4)?,
            what: r.get(5)?,
            layer: r.get(6)?,
            by: r.get(7)?,
            rule: r.get(8)?,
            why: r.get(9)?,
            agent: r.get(10)?,
        },
    })
}

/// 這件工作被擋下的每一筆，照執行與先後。
pub(super) fn of_job(conn: &Connection, job: JobId) -> Result<Vec<DeniedRow>, StoreError> {
    let mut stmt = conn.prepare(&format!("{SELECT} ORDER BY d.run, d.n"))?;
    let rows = stmt.query_map([job], row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 這件工作共被擋下幾次，與最近 `limit` 筆（新的在前）。
/// 照執行與行數排，不看 `at`：那是 AI 改得到的檔裡寫的，`n` 是巡查自己數的。
pub(super) fn recent_of_job(
    conn: &Connection,
    job: JobId,
    limit: u32,
) -> Result<(u64, Vec<DeniedRow>), StoreError> {
    let total = conn.query_row(
        "SELECT COUNT(*) FROM denials WHERE job_id = ?1",
        [job],
        |r| Ok(count(r.get(0)?)),
    )?;
    let sql = format!("{SELECT} ORDER BY d.run DESC, d.n DESC LIMIT ?2");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![job, limit], row)?;
    Ok((total, rows.collect::<Result<_, _>>()?))
}
