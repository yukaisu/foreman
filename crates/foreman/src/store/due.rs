//! 工作的截止日（`dues` 表，`job edit --due`、`job new --due`）。是 `apply.rs` 的子模組，只收它開好的交易。
//!
//! 刻意這樣，改之前先讀：
//! - 不動 `jobs`：改截止日不加那件的版本號、不換 `updated_at`。畫面的「最後有動靜」、「有新動靜再說」的晚點提醒、
//!   原本首頁的「新的」都看 `updated_at`，改個日期不該連帶解除提醒、把「停了幾天」歸零。網頁靠寫入執行緒發的通知重拿整包，
//!   不靠版本號。拿掉這個保證（改走 `checked`），`tests/store_due.rs` 會紅。
//! - 只增不改：每改一次一列，現在的截止日是 `id` 最大那列；改前改後與原話都留著，不另寫歷史。
//! - 日期認不認、早於今天（台北）、跟現在一樣，只在 `put_due` 查，查過才插：改截止日與開工作都只叫它，不各自先查再插。
//! - `--seen` 比的是工作的版本號；改截止日不加它，所以兩邊同時改截止日擋不住，後下的蓋掉先下的（兩列都留著）。

use super::look::{EDITOR, YOU};
use super::parse_state;
use crate::store::{DueAct, DueSet, JobId, Millis, StoreError};
use crate::taipei;
use foreman_core::decide::{Refusal, Status};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

/// 改截止日（`job edit --due`）：一筆交易裡讀那件、查收不收、插一列。回改之前是哪天與那件現在的版本號（沒動過）。
pub(in crate::store) fn set_due(
    conn: &mut Connection,
    now: Millis,
    act: &DueAct,
) -> Result<DueSet, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = super::load(&tx, act.job)?;
    let job = parse_state(&row)?;
    if matches!(job.status, Status::Done | Status::Cancelled) {
        return Err(StoreError::Refused(Refusal::Finished));
    }
    if act.seen != row.version {
        return Err(StoreError::Stale {
            job: act.job,
            current: row.version,
            seen: act.seen,
        });
    }
    let who = if act.editor { EDITOR } else { YOU };
    let why = Some(act.why.as_str());
    let was = put_due(&tx, now, act.job, act.due.as_deref(), why, who)?;
    tx.commit()?;
    Ok(DueSet {
        was,
        version: row.version,
    })
}

/// 替 `job` 記一列截止日（`None` 是拿掉），回原本是哪天。`why` 空的是開工作時就填的。認不得的日期、早於今天（台北）、跟現在一樣都回 `DueRefused`、
/// 什麼都不插。開工作那條（`writer.rs` 的 `write_job`）把它換成 `BadGiven`，字一樣。
pub(in crate::store) fn put_due(
    conn: &Connection,
    now: Millis,
    job: JobId,
    due: Option<&str>,
    why: Option<&str>,
    who: &str,
) -> Result<Option<String>, StoreError> {
    let refuse = |why: String| StoreError::DueRefused { job, why };
    if let Some(day) = due {
        check_day(now, day).map_err(refuse)?;
    }
    let was = current(conn, job)?;
    if was.as_deref() == due {
        return Err(refuse(match due {
            Some(day) => format!("截止日本來就是 {day}"),
            None => "本來就沒有截止日".to_string(),
        }));
    }
    conn.execute(
        "INSERT INTO dues (job_id, due, at, why, who) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![job, due, now, why, who],
    )?;
    Ok(was)
}

/// 這件現在的截止日；沒填過、拿掉了是 `None`。
pub(in crate::store) fn current(
    conn: &Connection,
    job: JobId,
) -> Result<Option<String>, StoreError> {
    let sql = "SELECT due FROM dues WHERE job_id = ?1 ORDER BY id DESC LIMIT 1";
    let due: Option<Option<String>> = conn.query_row(sql, [job], |r| r.get(0)).optional()?;
    Ok(due.flatten())
}

/// 日期收不收：要寫成 `2027-01-08`、真的有那天、不早於今天（台北）。不收回給人看的整句。
pub(in crate::store) fn check_day(now: Millis, day: &str) -> Result<(), String> {
    let shaped = day.len() == 10
        && day.char_indices().all(|(i, c)| match i {
            4 | 7 => c == '-',
            _ => c.is_ascii_digit(),
        });
    if !shaped {
        return Err(format!("看不懂「{day}」，日期寫成 2027-01-08 這樣"));
    }
    let Some(at) = taipei::midnight(day) else {
        return Err(format!("{day} 這天不存在"));
    };
    if at < taipei::day_start(now) {
        return Err(format!("{day} 已經過了，年份打錯了嗎"));
    }
    Ok(())
}

/// 現在的截止日那列：哪天、什麼時候改的、原話（開工作時就填的是 `None`）、是不是編輯器裡的 AI 改的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueRow {
    pub due: String,
    pub at: Millis,
    pub why: Option<String>,
    pub editor: bool,
}

impl crate::store::read::Reader {
    /// 這件現在的截止日那列（`job show`）；沒填過、最後一次是拿掉的是 `None`。
    pub fn due_of(&self, job: JobId) -> Result<Option<DueRow>, StoreError> {
        let sql = "SELECT due, at, why, who FROM dues WHERE job_id = ?1 ORDER BY id DESC LIMIT 1";
        let row: Option<(Option<String>, Millis, Option<String>, String)> = self
            .conn()
            .query_row(sql, [job], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()?;
        Ok(row.and_then(|(due, at, why, who)| {
            let editor = who == EDITOR;
            due.map(|due| DueRow {
                due,
                at,
                why,
                editor,
            })
        }))
    }
}
