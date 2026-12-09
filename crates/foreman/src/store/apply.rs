//! 一件事發生時的寫入：讀出工作、照凍結的步驟表算、連走到要等外面、比對版本號、一次寫進去。
//!
//! 只收 `writer.rs` 開好的連線，自己不開（`tests/store_single_writer.rs` 守）。
//!
//! 刻意這樣，改之前先讀：
//! - 比對版本號只有一處：`write` 裡 UPDATE 的條件。比對和它保護的寫入放同一個函式，
//!   拿掉條件 `tests/store_apply.rs` 的「人帶舊版本號、照表會收」那列會紅。
//! - 版本號對不上、照表也不收，兩種同時成立時回 `Stale`：重新整理後他才看得到真正該按什麼。
//! - 連走在同一筆交易裡做完：程式在任何一刻被砍掉，工作不是「這件事發生前」就是「走到要等外面」，
//!   存下來的狀態不會是「該走下一格」。
//! - 每次都讀回凍結的表、不快取（先量，慢了再另開線）。讀不回來的工作送什麼都拒絕、什麼都不寫，
//!   其他工作照常；「讀不出來、等你處理」由讀的那一邊現算，這裡不另存錯誤原文。
//! - 程式送的事（`Actor::Program`）不比版本號：版本號會因為跟那次回報無關的事變動，帶了會被誤擋；
//!   它靠事件裡的執行編號擋。把人按的事標成程式送進來擋不到，靠呼叫的那一邊。

use super::{Act, Applied, JobId, Millis, StoreError};
use foreman_core::decide::{self, Decision, Event, Job, Refusal, Status};
use foreman_core::snapshot;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

/// 從資料檔讀出來、還沒照表算的一件工作。
struct Loaded {
    id: JobId,
    version: i64,
    fingerprint: String,
    state: String,
}

/// 照順序：開交易 → 讀出這件工作 → 讀回凍結的表、decide、連走 → 比對版本號並寫入 → 提交。
/// 任何一步不過，交易整筆丟掉，什麼都沒寫。
pub(super) fn apply(conn: &mut Connection, now: Millis, act: &Act) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = load(&tx, act.job)?;
    let expected = act.actor.seen().unwrap_or(row.version);
    let stale = StoreError::Stale {
        job: act.job,
        current: row.version,
        seen: expected,
    };
    let walked = match walk(&tx, &row, &act.event) {
        // 資料庫、讀寫檔出錯照原樣回：那是後端壞了，重新整理也沒用，不能說成畫面過期。
        Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => return Err(e),
        // 他看到的已經是舊的：照表收不收都先叫他重新整理。這裡只挑回哪一種錯，擋寫入的是 write 裡的條件。
        Err(_) if expected != row.version => return Err(stale),
        other => other?,
    };
    let version = write(&tx, now, act, expected, &walked)?.ok_or(stale)?;
    tx.commit()?;
    Ok(Applied {
        version,
        job: walked.job,
    })
}

fn load(tx: &Transaction, id: JobId) -> Result<Loaded, StoreError> {
    let row = tx
        .query_row(
            "SELECT version, fingerprint, state FROM jobs WHERE id = ?1",
            [id],
            |r| {
                Ok(Loaded {
                    id,
                    version: r.get(0)?,
                    fingerprint: r.get(1)?,
                    state: r.get(2)?,
                })
            },
        )
        .optional()?;
    row.ok_or(StoreError::NoSuchJob(id))
}

/// 讀回凍結的表、照表算、連走到要等外面。只讀。
fn walk(tx: &Transaction, row: &Loaded, event: &Event) -> Result<Decision, StoreError> {
    let body: Option<Vec<u8>> = tx
        .query_row(
            "SELECT body FROM snapshots WHERE fingerprint = ?1",
            [&row.fingerprint],
            |r| r.get(0),
        )
        .optional()?;
    let body = body.ok_or_else(|| StoreError::NoSuchSnapshot(row.fingerprint.clone()))?;
    let table = snapshot::thaw(&row.fingerprint, &body)
        .map_err(StoreError::BadSnapshot)?
        .table;
    let job: Job = serde_json::from_str(&row.state).map_err(|e| StoreError::BadState {
        job: row.id,
        detail: e.to_string(),
    })?;
    let mut d = decide::decide(&table, &job, event).map_err(StoreError::Refused)?;
    // 每送一次 Next 不是往後一格就是停下，所以最多送「格數＋1」次；超過代表表跟工作對不上。
    let limit = table.steps.len() + 1;
    let mut sent = 0;
    while matches!(d.job.status, Status::Ready { .. }) {
        if sent == limit {
            return Err(StoreError::Refused(Refusal::TableBroken {
                detail: format!("連走送了 {limit} 次「下一格」還停在該走下一格"),
            }));
        }
        sent += 1;
        let next = decide::decide(&table, &d.job, &Event::Next).map_err(StoreError::Refused)?;
        d.job = next.job;
        d.notes.extend(next.notes);
        d.effects.extend(next.effects);
    }
    Ok(d)
}

/// 比對版本號和它保護的寫入放在同一個函式：UPDATE 的條件就是比對，改到的不是剛好 1 列就什麼都不寫、回 `None`。
/// 成功回寫完後的版本號。
fn write(
    tx: &Transaction,
    now: Millis,
    act: &Act,
    expected: i64,
    d: &Decision,
) -> Result<Option<i64>, StoreError> {
    let state = serde_json::to_string(&d.job).map_err(json_error)?;
    // 停下等你那次寫入寫上時間；每次停下都換新的執行編號，沒有「同一次等待被再寫一次」，所以不留保留原值那一支。
    let waiting_since = matches!(d.job.status, Status::WaitingYou { .. }).then_some(now);
    let changed = tx.execute(
        "UPDATE jobs SET state = ?1, version = version + 1, waiting_since = ?2, updated_at = ?3 \
         WHERE id = ?4 AND version = ?5",
        params![state, waiting_since, now, act.job, expected],
    )?;
    if changed != 1 {
        return Ok(None);
    }
    let version = expected + 1;
    let last: i64 = tx.query_row(
        "SELECT coalesce(max(seq), 0) FROM history WHERE job_id = ?1",
        [act.job],
        |r| r.get(0),
    )?;
    for (seq, note) in (last + 1..).zip(&d.notes) {
        tx.execute(
            "INSERT INTO history (job_id, seq, at, version, actor, note) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                act.job,
                seq,
                now,
                version,
                act.actor.as_str(),
                serde_json::to_string(note).map_err(json_error)?
            ],
        )?;
    }
    for effect in &d.effects {
        tx.execute(
            "INSERT INTO effects (job_id, effect, created_at) VALUES (?1, ?2, ?3)",
            params![
                act.job,
                serde_json::to_string(effect).map_err(json_error)?,
                now
            ],
        )?;
    }
    Ok(Some(version))
}

/// 轉 JSON 失敗只會是程式自己的型別寫錯，當資料檔的錯回出去。
fn json_error(e: serde_json::Error) -> StoreError {
    StoreError::Db(e.to_string())
}
