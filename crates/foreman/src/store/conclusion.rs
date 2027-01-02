//! 看結論那一關（`GateKind::Conclusion`）：現在是第幾版、這一版在編輯器裡給使用者看過沒有（`conclusion_seen` 表）、
//! 沒看過就不收。是 `apply.rs` 的子模組，`write_seen` 自己開交易，`unseen` 只收 `apply_in` 開好的。
//!
//! 刻意這樣，改之前先讀：
//! - 記一筆不算核准，工作不會往下走。它是 AI 記的，可能記錯或亂記，所以連同那句話印給使用者看，收不收仍由他按。
//! - 記的時候不動工作的版本號、不寫歷史、不寫 `chat`：動了版本號，他正看著的卡會被打回「畫面過期」；
//!   寫進 `chat` 會被當成他親口說的。
//! - 記在交結論的那次執行上，不記在工作上：退回重寫、交出新的一版，舊的紀錄自然不算數。
//! - 收的時候兩樣都要：帶著「你看到的是哪一份」（只有網頁帶得了，對不對得上由 `apply.rs` 的 `seen_same` 比），
//!   而且最新那一版記過看過。連使用者本人在終端機下的核准也不收：編輯器裡的 AI 有辦法裝成他下指令。
//! - 會送出核准的有四處：`apply.rs` 的 `apply_in`（在這裡擋）、`grant.rs` 的 `pass_one`（先給的同意一律過不了這一關）、
//!   `leftovers.rs` 的 `pass_if_settled`（只收停在收尾的）與 `start_by_itself`（只收停在小修〔開始〕的）。
//!   `apply_in` 收下這一關時，同一筆把寫結論那格交的去處寫進主線（`closing`、`settle_wait.rs`）。
//!   多一處時，也要過得了這裡；會讓工作結束的，還要先問 `leftovers.rs` 的 `wrap_up`（談定的事沒交代時不過，見 `settled.rs` 檔頭），
//!   並加進 `tests/store_settled.rs` 掃原始碼那份名單。
//!
//! - 還沒收掉（`still_open`）之前，結論列的剩下的事他還沒看過：首頁先不列，放棄時同一筆記成不用做（`dropped_before`）。
//!   狀態或步驟表讀不回來的當成沒有這一關：首頁每件都會問到，往外丟的話一件壞掉整頁都出不來。
//!
//! 保護不到：AI 沒給他看就記。拿掉檢查會紅的測試在 `tests/conclusion.rs`。

use super::{Loaded, frozen, load, stopped_at, thaw};
use crate::store::read::{Reader, ended_at, wrapping};
use crate::store::{Act, Check, JobId, LeftoverRow, Millis, StoreError, Words};
use foreman_core::decide::{Event, Job, Note, Refusal, Status};
use foreman_core::needs_you::{GateKind, ask_at, gate_ahead};
use foreman_core::said::HANDOFF;
use foreman_core::table::{CONCLUSION, Table};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 記他說的那句最多幾個字：跟完成條件一條同長。沒有量過；常有人被擋就放寬。
pub const SAID_MAX: usize = 500;

/// 要記的一筆。`said` 還沒擋空白。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenWrite {
    pub job: JobId,
    /// 給他看的是第幾版。
    pub n: i64,
    pub said: String,
}

/// 現在這一版結論。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conclusion {
    /// 第幾版：這件交過、能給人看的結論由舊到新數，從 1 數。
    pub n: i64,
    /// 給他看過時，AI 記下他說的那句與記的時間；還沒看過是 `None`。
    pub seen: Option<(String, Millis)>,
}

/// 最新一版與它是哪一次執行交的；還沒交過是 `None`。能給人看的條件同 `read.rs` 的 `TEXTS_SHOWN`。
fn latest(conn: &Connection, job: JobId) -> Result<Option<(Conclusion, i64)>, StoreError> {
    let sql = "SELECT t.n, s.said, s.at, t.run FROM \
         (SELECT count(*) AS n, max(run) AS run FROM texts \
          WHERE job_id = ?1 AND kind = ?2 AND (words IS NULL OR words = 'passed')) t \
         LEFT JOIN conclusion_seen s ON s.job_id = ?1 AND s.run = t.run WHERE t.n > 0";
    let row = conn.query_row(sql, params![job, HANDOFF], |r| {
        let said: Option<String> = r.get(1)?;
        let at: Option<Millis> = r.get(2)?;
        let n = r.get(0)?;
        Ok((
            Conclusion {
                n,
                seen: said.zip(at),
            },
            r.get(3)?,
        ))
    });
    Ok(row.optional()?)
}

/// 記下「第 `n` 版給他看過了」，回那件的版本號（沒有加，通知網頁重抓要用）。查與寫在同一筆交易：分開的話，
/// 中間交了新的一版會記錯版。同一版再記一次，換成新的那句。
pub(in crate::store) fn write_seen(
    conn: &mut Connection,
    now: Millis,
    w: &SeenWrite,
) -> Result<i64, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = load(&tx, w.job)?;
    let refused = |why: String| StoreError::ConclusionRefused { job: w.job, why };
    let (_, job) = thaw(&tx, &row)?;
    let stopped = match job.status {
        Status::WaitingYou { run, .. } => stopped_at(&tx, &row, run, GateKind::Conclusion)?,
        _ => false,
    };
    let current = latest(&tx, w.job)?.filter(|_| stopped);
    let Some((Conclusion { n, .. }, run)) = current else {
        return Err(refused("它現在沒有停在看結論那一關，不用記".to_string()));
    };
    // 版號比現在大：不是他看了舊的，是填錯，沒有「新的那版」可看。
    if w.n > n {
        return Err(refused(format!(
            "現在是第 {n} 版，沒有第 {} 版：--n 填錯了，照 job show「結論第幾版」那行填。",
            w.n
        )));
    }
    if n != w.n {
        return Err(refused(format!(
            "現在是第 {n} 版，先再接手一次、把新的那版給他看。"
        )));
    }
    let said = Words::new(&w.said)
        .ok_or_else(|| refused("--said 是空白的，要寫他看完說了什麼".to_string()))?;
    let chars = said.as_str().chars().count();
    if chars > SAID_MAX {
        return Err(refused(format!(
            "--said 有 {chars} 個字，最多 {SAID_MAX} 個；只抄他說可以的那句"
        )));
    }
    tx.execute(
        "INSERT OR REPLACE INTO conclusion_seen (job_id, run, said, at) VALUES (?1, ?2, ?3, ?4)",
        params![w.job, run, said.as_str(), now],
    )?;
    tx.commit()?;
    Ok(row.version)
}

/// 最新一版結論是哪一次執行交的；還沒交過是 `None`（`settle_wait::at_close` 用）。
pub(in crate::store) fn latest_run(
    conn: &Connection,
    job: JobId,
) -> Result<Option<i64>, StoreError> {
    Ok(latest(conn, job)?.map(|(_, run)| run))
}

/// 這一筆是停在這一關按〔收掉〕：回交最新一版結論那次執行，收下後要把它交的去處寫進主線；其他是 `None`。
/// 要在算下一步之前問：收下之後狀態就換了。退回重寫的舊版不是最新那版，永遠不會回到這裡。
pub(super) fn closing(
    tx: &Transaction,
    row: &Loaded,
    act: &Act,
) -> Result<Option<i64>, StoreError> {
    let Event::Approve { run } = act.event else {
        return Ok(None);
    };
    if !stopped_at(tx, row, run, GateKind::Conclusion)? {
        return Ok(None);
    }
    latest_run(tx, act.job)
}

/// 停在這一關收到核准，卻沒帶他看到的是哪一份、或最新那一版還沒給他看過：回要回的錯；其他是 `None`。
pub(super) fn unseen(
    tx: &Transaction,
    row: &Loaded,
    act: &Act,
) -> Result<Option<StoreError>, StoreError> {
    let Event::Approve { run } = act.event else {
        return Ok(None);
    };
    if !stopped_at(tx, row, run, GateKind::Conclusion)? {
        return Ok(None);
    }
    let shown = match &act.check {
        Some(Check::Texts(seen)) => (seen.iter()).any(|(k, sha)| k == HANDOFF && sha.is_some()),
        _ => false,
    };
    if !shown {
        return Ok(Some(StoreError::ConclusionOnWeb { job: act.job }));
    }
    let seen = latest(tx, act.job)?.is_some_and(|(c, _)| c.seen.is_some());
    Ok((!seen).then_some(StoreError::Refused(Refusal::NotNow)))
}

/// 讀不回來的是 `None`；只有資料庫本身的錯往外丟。
fn table_of(conn: &Connection, fingerprint: &str) -> Result<Option<Table>, StoreError> {
    match frozen(conn, fingerprint) {
        Ok(f) => Ok(Some(f.table)),
        Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => Err(e),
        Err(_) => Ok(None),
    }
}

/// 這件的結論還沒收掉：看結論那一關還在前面，停在那裡、AI 重寫中、重寫失敗、移到「暫停」都算。
/// 做完、取消、停在收尾的不讀步驟表：首頁列的大多是這幾種。
pub(in crate::store) fn still_open(conn: &Connection, job: JobId) -> Result<bool, StoreError> {
    let sql = format!(
        "SELECT fingerprint, state FROM jobs j WHERE id = ?1 \
         AND status NOT IN ('done', 'cancelled') AND NOT {}",
        wrapping("j")
    );
    let row: Option<(String, String)> = conn
        .query_row(&sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((fingerprint, state)) = row else {
        return Ok(false);
    };
    let Ok(state) = serde_json::from_str::<Job>(&state) else {
        return Ok(false);
    };
    let table = table_of(conn, &fingerprint)?;
    Ok(table.is_some_and(|t| gate_ahead(&t, &state.status, CONCLUSION)))
}

/// 這種步驟表有看結論那一關（討論、量測）。最後一格交的去處，有的等按〔接受結論〕才寫（`settle_wait.rs`）。
pub(in crate::store) fn has_gate(table: &Table) -> bool {
    (0..table.steps.len()).any(|i| ask_at(table, i) == Some(CONCLUSION))
}

/// 已經取消、步驟表有這一關的：一定是結論沒收掉就放棄的。
pub(in crate::store) fn never_accepted(conn: &Connection, job: JobId) -> Result<bool, StoreError> {
    let sql = "SELECT fingerprint FROM jobs WHERE id = ?1 AND status = 'cancelled'";
    let fingerprint: Option<String> = conn.query_row(sql, [job], |r| r.get(0)).optional()?;
    let Some(fingerprint) = fingerprint else {
        return Ok(false);
    };
    Ok(table_of(conn, &fingerprint)?.is_some_and(|t| has_gate(&t)))
}

/// 這一筆放棄了結論還沒收掉的工作（`notes` 是要寫的歷史，帶放棄前的狀態）。
pub(super) fn dropped_before(
    tx: &Transaction,
    job: JobId,
    notes: &[Note],
) -> Result<bool, StoreError> {
    let was = notes.iter().find_map(|n| match n {
        Note::Dropped { was, .. } => Some(was),
        _ => None,
    });
    let Some(was) = was else {
        return Ok(false);
    };
    let table = table_of(tx, &load(tx, job)?.fingerprint)?;
    Ok(table.is_some_and(|t| gate_ahead(&t, was, CONCLUSION)))
}

/// 列在首頁時算哪一刻的：記過看過的，`at` 與停在收尾（或放棄）那刻取比較晚的，放了好幾天才收掉的才列得滿三天。
/// `job` 是 `jobs` 在那句查詢裡的名字。
pub(in crate::store) fn later(at: &str, job: &str) -> String {
    format!(
        "(CASE WHEN EXISTS (SELECT 1 FROM conclusion_seen c WHERE c.job_id = {job}.id) \
         THEN max({at}, {}) ELSE {at} END)",
        ended_at(job)
    )
}

impl Reader {
    /// 結論還沒收掉（`still_open`）。
    pub fn conclusion_open(&self, job: JobId) -> Result<bool, StoreError> {
        still_open(self.conn(), job)
    }

    /// 拿掉結論還沒收掉的工作列的。`asked` 記著問過的，同一次查詢裡一件只問一次。
    pub(in crate::store) fn without_open_conclusions(
        &self,
        rows: Vec<LeftoverRow>,
        asked: &mut BTreeMap<JobId, bool>,
    ) -> Result<Vec<LeftoverRow>, StoreError> {
        let mut kept = Vec::new();
        for l in rows {
            let open = match asked.get(&l.from.0) {
                Some(open) => *open,
                None => self.conclusion_open(l.from.0)?,
            };
            asked.insert(l.from.0, open);
            if !open {
                kept.push(l);
            }
        }
        Ok(kept)
    }

    /// 現在這一版結論、給使用者看過沒有；還沒交過是 `None`。停不停在這一關由呼叫的一方看。
    pub fn conclusion(&self, job: JobId) -> Result<Option<Conclusion>, StoreError> {
        Ok(latest(self.conn(), job)?.map(|(c, _)| c))
    }
}
