//! 記下的事（`notes` 表，`078_notes.sql`）：想到、還沒決定要不要做的一句話。新面板〔尚未建立工作的事項〕列的就是它。
//! 網頁記一句（B01 `note_add`）、移除（B48 `note_delete`）、三天內取回（B48 `note_restore`）、從一條建立工作（B92 `job_new` 帶 `note`），
//! 指令 `foreman note drop`／`open`，寫入都在這裡，只收寫入的執行緒開好的連線。
//!
//! 刻意這樣，改之前先讀：
//! - 不掛在哪件工作上，所以不寫 `history`（那張表每列都要有工作）：誰劃掉、誰拿回來記在這張表自己的欄位。
//! - 不動 `jobs`、不加任何版本號：清單在整包的外層，畫面靠寫入執行緒發的整頁通知重抓。
//! - 「只有還在清單上的能開成工作」只在 `open_in` 判：網頁開工作那條路（`lane.rs` 的 `open_new`）與指令都呼叫它，
//!   同一條在兩個分頁各按一次〔建立工作〕，第二次整筆退回、不會多開一件。
//! - 「三天內拿得回來」只在 `restore` 判；「最近移除」列到哪天用同一個 `RESTORE_DAYS`，兩邊不各寫一份。
//! - 寫入這側不擋「同一句記兩次」：隔久了記同一句是正常的。網頁連按靠 `web/press/dedupe.rs` 擋 5 秒內內容一字不差的。
//!   所以 5 秒內「劃掉 → 拿回來 → 再劃掉」第三下會回上一次劃掉的成功、其實沒劃；「記一句 → 劃掉 → 再記同一句」
//!   第二次記也一樣。人手 5 秒內按完三下的機會很小，做到了畫面照實顯示還在，再按一次就好。
//! - 不收的回 `NoteDone::Refused`（種類見 `NoteRefusal`），什麼都沒寫；資料檔本身的錯才走 `StoreError`。
//!   不加 `StoreError` 的種類：那個 enum 的長相是指令通道格式的一部分，網頁用不到通道。
//!
//! 每條規則拿掉，`tests/store_notes.rs` 都有一列會紅。

use super::read::Reader;
use super::{By, JobId, Millis, StoreError};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

/// 一句最多幾個字（照字元算，不是位元組）。一句話用不到這麼長；超過多半是貼錯東西。沒有量過。
/// 之後帶舊看板那批過來、有整段的原文要放進 `text` 而被擋時再放寬。
pub const NOTE_MAX: usize = 1_000;
/// 移除之後幾天內取得回來、「最近移除」列幾天。3 天是代定（使用者沒親口選），照〔收尾〕「最近關閉」的天數；
/// 有人反映按錯過了三天才發現時再放寬。
pub const RESTORE_DAYS: i64 = 3;
const DAY: Millis = 86_400_000;

/// 網頁按〔移除〕時記的原因（畫面沒有地方寫）。
pub const DROPPED_ON_WEB: &str = "你在網頁按了〔移除〕";
/// 開成工作時記的原因；開成哪件在 `job_id`。
pub const OPENED_WHY: &str = "開成工作";

/// 對記下的事做的一件事。`by` 是誰按的，照 `history.actor` 的寫法存。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteWrite {
    /// 記一句；`project` 是 `None` 是不分專案。
    Add {
        text: String,
        project: Option<String>,
        by: By,
    },
    /// 劃掉還在清單上的一條。
    Drop { note: i64, why: String, by: By },
    /// 三天內劃掉的拿回清單。
    Restore { note: i64, by: By },
    /// 記成開成哪件工作（剛開的或早就在做的）；只收還在清單上的。
    Open { note: i64, job: JobId, by: By },
}

impl NoteWrite {
    pub fn by(&self) -> By {
        match self {
            NoteWrite::Add { by, .. }
            | NoteWrite::Drop { by, .. }
            | NoteWrite::Restore { by, .. }
            | NoteWrite::Open { by, .. } => *by,
        }
    }
}

/// 不收的原因。畫面與指令照 `Display` 那句寫。指令開著控制程式時這個會走通道（`inbox/wire.rs` 的 `FORMAT`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteRefusal {
    Empty,
    TooLong,
    NoProject,
    NoSuchNote,
    NotOpen,
    NotDropped,
    TooOld,
    NoSuchJob,
}

impl std::fmt::Display for NoteRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoteRefusal::Empty => write!(f, "未輸入內容，未記錄"),
            NoteRefusal::TooLong => write!(f, "內容最多 {NOTE_MAX} 字，超過上限，未記錄"),
            NoteRefusal::NoProject => write!(f, "foreman 未登記此專案，未記錄"),
            NoteRefusal::NoSuchNote => write!(f, "找不到此項目"),
            NoteRefusal::NotOpen => write!(f, "此項目已不在清單上"),
            NoteRefusal::NotDropped => write!(f, "此項目未被移除"),
            NoteRefusal::TooOld => write!(f, "移除已超過 {RESTORE_DAYS} 天，無法取回"),
            NoteRefusal::NoSuchJob => write!(f, "找不到此工作"),
        }
    }
}

/// 做完的結果：寫了哪一條，或不收的原因（什麼都沒寫）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteDone {
    Done(i64),
    Refused(NoteRefusal),
}

/// 做一件；讀與寫在同一筆交易。
pub(super) fn write(
    conn: &mut Connection,
    now: Millis,
    w: &NoteWrite,
) -> Result<NoteDone, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let done = match w {
        NoteWrite::Add { text, project, by } => add(&tx, now, text, project.as_deref(), *by)?,
        NoteWrite::Drop { note, why, by } => drop_note(&tx, now, *note, why, *by)?,
        NoteWrite::Restore { note, by } => restore(&tx, now, *note, *by)?,
        NoteWrite::Open { note, job, by } => open_in(&tx, now, *note, *job, *by)?,
    };
    if matches!(done, NoteDone::Done(_)) {
        tx.commit()?;
    }
    Ok(done)
}

fn add(
    conn: &Connection,
    now: Millis,
    text: &str,
    project: Option<&str>,
    by: By,
) -> Result<NoteDone, StoreError> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(NoteDone::Refused(NoteRefusal::Empty));
    }
    if text.chars().count() > NOTE_MAX {
        return Ok(NoteDone::Refused(NoteRefusal::TooLong));
    }
    if let Some(p) = project {
        let sql = "SELECT 1 FROM projects WHERE name = ?1";
        let found: Option<i64> = conn.query_row(sql, [p], |r| r.get(0)).optional()?;
        if found.is_none() {
            return Ok(NoteDone::Refused(NoteRefusal::NoProject));
        }
    }
    conn.execute(
        "INSERT INTO notes (text, project, source, actor, at) VALUES (?1, ?2, 'mine', ?3, ?4)",
        params![text, project, by.as_str(), now],
    )?;
    Ok(NoteDone::Done(conn.last_insert_rowid()))
}

/// 這一條現在的狀態與劃掉的時間；沒有這條是 `None`。
fn state_of(conn: &Connection, note: i64) -> Result<Option<(String, Option<Millis>)>, StoreError> {
    let sql = "SELECT state, closed_at FROM notes WHERE id = ?1";
    let row = conn.query_row(sql, [note], |r| Ok((r.get(0)?, r.get(1)?)));
    Ok(row.optional()?)
}

/// 開成哪件；沒開成過是 `None`。
fn opened_as(conn: &Connection, note: i64) -> Result<Option<JobId>, StoreError> {
    let sql = "SELECT job_id FROM notes WHERE id = ?1";
    Ok(conn.query_row(sql, [note], |r| r.get(0))?)
}

fn drop_note(
    conn: &Connection,
    now: Millis,
    note: i64,
    why: &str,
    by: By,
) -> Result<NoteDone, StoreError> {
    match state_of(conn, note)? {
        None => return Ok(NoteDone::Refused(NoteRefusal::NoSuchNote)),
        Some((state, _)) if state != "open" => return Ok(NoteDone::Refused(NoteRefusal::NotOpen)),
        Some(_) => {}
    }
    conn.execute(
        "UPDATE notes SET state = 'dropped', closed_at = ?2, closed_by = ?3, closed_why = ?4 WHERE id = ?1",
        params![note, now, by.as_str(), why],
    )?;
    Ok(NoteDone::Done(note))
}

fn restore(conn: &Connection, now: Millis, note: i64, by: By) -> Result<NoteDone, StoreError> {
    let closed_at = match state_of(conn, note)? {
        None => return Ok(NoteDone::Refused(NoteRefusal::NoSuchNote)),
        Some((state, at)) if state == "dropped" => at.unwrap_or(Millis::MIN),
        Some(_) => return Ok(NoteDone::Refused(NoteRefusal::NotDropped)),
    };
    if closed_at < restore_since(now) {
        return Ok(NoteDone::Refused(NoteRefusal::TooOld));
    }
    conn.execute(
        "UPDATE notes SET state = 'open', closed_at = NULL, closed_by = NULL, closed_why = NULL, \
         restored_at = ?2, restored_by = ?3 WHERE id = ?1",
        params![note, now, by.as_str()],
    )?;
    Ok(NoteDone::Done(note))
}

/// 把還在清單上的一條記成開成 `job` 那件。移除的、已建立其他工作的不收（`NotOpen`），工作不在不收（`NoSuchJob`），都什麼都沒寫。
/// 早就記成開成同一件的回照做了、不重寫：斷線後重送（網頁 10 分鐘內重送回原本那件、指令經通道逾時重下）不該說「沒有開」。
/// 不自己開交易：`write` 的 `Open` 與網頁開工作（`lane.rs` 的 `open_new`，開工作與記成開成同一筆）都在交易裡呼叫它。
pub(super) fn open_in(
    conn: &Connection,
    now: Millis,
    note: i64,
    job: JobId,
    by: By,
) -> Result<NoteDone, StoreError> {
    match state_of(conn, note)? {
        None => return Ok(NoteDone::Refused(NoteRefusal::NoSuchNote)),
        Some((state, _)) if state == "opened" && opened_as(conn, note)? == Some(job) => {
            return Ok(NoteDone::Done(note));
        }
        Some((state, _)) if state != "open" => return Ok(NoteDone::Refused(NoteRefusal::NotOpen)),
        Some(_) => {}
    }
    let sql = "SELECT 1 FROM jobs WHERE id = ?1";
    let found: Option<i64> = conn.query_row(sql, [job], |r| r.get(0)).optional()?;
    if found.is_none() {
        return Ok(NoteDone::Refused(NoteRefusal::NoSuchJob));
    }
    conn.execute(
        "UPDATE notes SET state = 'opened', closed_at = ?2, closed_by = ?3, closed_why = ?4, job_id = ?5 \
         WHERE id = ?1",
        params![note, now, by.as_str(), OPENED_WHY, job],
    )?;
    Ok(NoteDone::Done(note))
}

/// 移除的時間不早於這一刻才取得回來、才列在「最近移除」。
pub fn restore_since(now: Millis) -> Millis {
    now.saturating_sub(RESTORE_DAYS * DAY)
}

/// 清單上的一條。`dropped_at` 只有「最近移除」那份有。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteRow {
    pub id: i64,
    pub text: String,
    pub title: Option<String>,
    pub project: Option<String>,
    /// 專案登記在哪條主線；不分專案、專案沒登記主線是 `None`。
    pub stream: Option<String>,
    pub source: String,
    pub at: Millis,
    pub dropped_at: Option<Millis>,
}

const COLUMNS: &str = "SELECT n.id, n.text, n.title, n.project, m.mainline, n.source, n.at, n.closed_at \
     FROM notes n LEFT JOIN mainline_projects m ON m.project = n.project";

fn rows(
    conn: &Connection,
    sql: &str,
    args: impl rusqlite::Params,
) -> Result<Vec<NoteRow>, StoreError> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(args, |r| {
        Ok(NoteRow {
            id: r.get(0)?,
            text: r.get(1)?,
            title: r.get(2)?,
            project: r.get(3)?,
            stream: r.get(4)?,
            source: r.get(5)?,
            at: r.get(6)?,
            dropped_at: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl Reader {
    /// 還在清單上的，新記的在前；同一刻記的照編號大到小。
    pub fn notes(&self) -> Result<Vec<NoteRow>, StoreError> {
        let sql = format!("{COLUMNS} WHERE n.state = 'open' ORDER BY n.at DESC, n.id DESC");
        rows(self.conn(), &sql, [])
    }

    /// 一條，不管還在不在清單上；沒有這條是 `None`。
    pub fn note(&self, id: i64) -> Result<Option<NoteRow>, StoreError> {
        let sql = format!("{COLUMNS} WHERE n.id = ?1");
        Ok(rows(self.conn(), &sql, [id])?.pop())
    }

        /// 三天內移除的（還取得回來的），最近移除的在前。
    pub fn notes_dropped(&self, now: Millis) -> Result<Vec<NoteRow>, StoreError> {
        let sql = format!(
            "{COLUMNS} WHERE n.state = 'dropped' AND n.closed_at >= ?1 ORDER BY n.closed_at DESC, n.id DESC"
        );
        rows(self.conn(), &sql, [restore_since(now)])
    }
}
