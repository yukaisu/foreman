//! 最後一格（寫交接、寫結論那格）的 AI 交的「談定的事去了哪裡」（`069_settled_wait.sql`）。
//! 是 `apply.rs` 的子模組，只收 `apply_in` 開好的交易；核對與寫進主線照舊由 `settled.rs` 的 `settle_in` 做，不另寫一份。
//!
//! 刻意這樣，改之前先讀：
//! - 先記一列（`wait`），再寫進主線（`apply`）：沒有看結論那一關的（改程式、小修）同一筆當場寫；
//!   有的（討論、量測）等他按〔接受結論〕才寫。記在交的那次執行上：退回重寫的舊列永遠不寫。
//! - 編輯器那邊先動的算數：這一格開始之後，在編輯器交代過的條、他改過內容的條（最後一列不是交件時那列）、
//!   這件從編輯器寫過的主題，AI 那份裡碰到它們的整行跳過，其餘行照寫。只拿掉一行裡的一條不行：
//!   那段內容講的是整行的幾條，剩下的會掛著已經不對的內容（同 `settled.rs` 檔頭「一列引好幾條、只動一條，整列都算」）。
//! - 主線那邊不收（`SaidRefused`，多半是別件剛把同一個主題寫成別的）：只退掉這份（savepoint）、記原因，
//!   結論、剩下的事照收；其他錯（資料檔讀寫失敗這類）照樣往外丟。拿掉 savepoint `tests/store_settled.rs` 會紅。
//! - 被跳過、沒存進去的條照舊算還沒交代：照 `settled.rs` 的 `holds` 停在收尾等人補，`then` 照印。

use super::settled::{SettledGo, SettledLine, settle_in};
use crate::store::said::GaveSettled;
use crate::store::sorted::Reviewed;
use crate::store::{JobId, Millis, StoreError};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::collections::{BTreeMap, BTreeSet};

/// 寫完的結果：寫進去的行、跳過的行與原因、整份不收的原因。交接全文最後那段照這個寫（`section`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettleDoneAtEnd {
    pub written: Vec<SettledLine>,
    pub skipped: Vec<(SettledLine, &'static str)>,
    pub refused: Option<String>,
}

/// 跳過的原因，照判的先後。
const BY_EDITOR: &str = "編輯器端已先交代，以該份為準";
const CHANGED: &str = "使用者後來修改了其中一條的內容，需依新內容重新交代";
const TOPIC_BY_EDITOR: &str = "此工作已從編輯器寫過此主題，以該份為準";
const NOT_SORTED: &str = "引用的分類或本次修改的紀錄未儲存成功，這幾條仍視為尚未交代";

/// 把 AI 交的換成要存的一份、記一列；回記下的行與存不成的行。`sorted` 是這次分類、`kept` 是它每一筆存成 S 幾（`sorted::from_review`）。
///
/// - 引的筆沒存成（隨口、被 `from_review` 略過），或引到的 S（直接寫的、從筆換過來的都算）這次有一筆改它、
///   那一筆沒存成：整行拿掉（`unsaved_targets`）。
///   那句沒變成「定了」，內容卻會掛在同一行其他條的名下。
/// - 新分出來的、這次改過內容的 S，記的最後一列取剛寫的；其餘用派工單記的。
pub(super) fn wait(
    tx: &Transaction,
    now: Millis,
    (job, run): (JobId, i64),
    gave: &[GaveSettled],
    (sorted, kept): (&[Reviewed], &BTreeMap<usize, i64>),
) -> Result<Vec<(SettledLine, &'static str)>, StoreError> {
    let fresh: BTreeSet<i64> = kept.values().copied().collect();
    let mut lines = Vec::new();
    let mut seqs: BTreeMap<i64, i64> = BTreeMap::new();
    let mut lost = Vec::new();
    let unsaved = unsaved_targets(sorted, kept);
    for (i, g) in gave.iter().enumerate() {
        let rows: Option<Vec<i64>> = g.rows.iter().map(|r| kept.get(r).copied()).collect();
        let mut said: Vec<i64> = g.said.iter().map(|(n, _)| *n).collect();
        let ok = rows.is_some();
        said.extend(rows.unwrap_or_default());
        said.sort_unstable();
        said.dedup();
        let ok = ok && !said.iter().any(|n| unsaved.contains(n));
        let line = SettledLine {
            line: i + 1,
            said,
            to: g.to.clone(),
        };
        if !ok {
            lost.push((line, NOT_SORTED));
            continue;
        }
        for &n in &line.said {
            let seq = match g.said.iter().find(|(m, _)| *m == n) {
                Some((_, seq)) if !fresh.contains(&n) => *seq,
                _ => last_seq(tx, job, n)?,
            };
            seqs.insert(n, seq);
        }
        lines.push(line);
    }
    let since: Millis = tx
        .query_row(
            "SELECT started_at FROM runs WHERE job_id = ?1 AND run = ?2",
            params![job, run],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(now);
    let lines = serde_json::to_string(&lines).map_err(super::json_error)?;
    let seqs = serde_json::to_string(&seqs).map_err(super::json_error)?;
    tx.execute(
        "INSERT OR REPLACE INTO settled_wait (job_id, run, lines, seqs, at, since) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![job, run, lines, seqs, now, since],
    )?;
    Ok(lost)
}

/// 這次有一筆要改它、那一筆卻沒存成的 S。改哪一條照 `from_review` 的算法追：寫了 `change` 用它，
/// 寫了 `from` 就跟著指回去的那一筆（存成了用存成的號，沒存成再往回追）。
/// 只看 `change` 的話，「第 0 筆新開成還在談、第 1 筆 `from: 0` 改成定了卻沒存成」那條會被當成已經定了，
/// 寫進主線時 `settle_in` 整份不收；拿掉 `from` 這段 `tests/store_settled.rs` 會紅。
fn unsaved_targets(sorted: &[Reviewed], kept: &BTreeMap<usize, i64>) -> BTreeSet<i64> {
    let mut target: Vec<Option<i64>> = Vec::with_capacity(sorted.len());
    for r in sorted {
        let via = |f: usize| kept.get(&f).copied().or(target.get(f).copied().flatten());
        let t = r.change.or(r.from.and_then(via));
        target.push(t);
    }
    (target.iter().enumerate())
        .filter(|(j, _)| !kept.contains_key(j))
        .filter_map(|(_, t)| *t)
        .collect()
}

fn last_seq(conn: &Connection, job: JobId, n: i64) -> Result<i64, StoreError> {
    let sql = "SELECT coalesce(max(seq), 0) FROM said_sorted WHERE job_id = ?1 AND n = ?2";
    Ok(conn.query_row(sql, params![job, n], |r| r.get(0))?)
}

/// 照記的那一列寫進主線（檔頭）。沒有那一列、已經寫過的回空的 `SettleDoneAtEnd`。
pub(super) fn apply(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    run: i64,
) -> Result<SettleDoneAtEnd, StoreError> {
    let row: Option<(String, String, Millis)> = tx
        .query_row(
            "SELECT lines, seqs, since FROM settled_wait WHERE job_id = ?1 AND run = ?2 AND done_at IS NULL",
            params![job, run],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((lines, seqs, since)) = row else {
        return Ok(SettleDoneAtEnd::default());
    };
    let lines: Vec<SettledLine> = serde_json::from_str(&lines).map_err(super::json_error)?;
    let seqs: BTreeMap<i64, i64> = serde_json::from_str(&seqs).map_err(super::json_error)?;
    let mut done = SettleDoneAtEnd::default();
    for line in lines {
        match skip_why(tx, job, since, &seqs, &line)? {
            Some(why) => done.skipped.push((line, why)),
            None => done.written.push(line),
        }
    }
    if !done.written.is_empty() {
        tx.execute_batch("SAVEPOINT settle_wait")?;
        match settle_in(tx, now, job, &done.written) {
            Ok(_) => tx.execute_batch("RELEASE settle_wait")?,
            Err(StoreError::SaidRefused { line, why }) => {
                tx.execute_batch("ROLLBACK TO settle_wait; RELEASE settle_wait")?;
                done.refused = Some(format!("第 {line} 行{why}"));
            }
            Err(e) => return Err(e),
        }
    }
    tx.execute(
        "UPDATE settled_wait SET done_at = ?3, refused = ?4 WHERE job_id = ?1 AND run = ?2",
        params![job, run, now, done.refused],
    )?;
    Ok(done)
}

/// 這一行要不要跳過、為什麼（檔頭「編輯器那邊先動的算數」）。
fn skip_why(
    conn: &Connection,
    job: JobId,
    since: Millis,
    seqs: &BTreeMap<i64, i64>,
    line: &SettledLine,
) -> Result<Option<&'static str>, StoreError> {
    for &n in &line.said {
        let sql =
            "SELECT EXISTS (SELECT 1 FROM settled_to WHERE job_id = ?1 AND n = ?2 AND at > ?3)";
        if conn.query_row(sql, params![job, n, since], |r| r.get(0))? {
            return Ok(Some(BY_EDITOR));
        }
    }
    for &n in &line.said {
        if seqs.get(&n) != Some(&last_seq(conn, job, n)?) {
            return Ok(Some(CHANGED));
        }
    }
    if let SettledGo::Main { topic, .. } = &line.to {
        let key = super::settled::topic_key(topic);
        let sql = "SELECT EXISTS (SELECT 1 FROM mainline_settled WHERE job_id = ?1 AND key = ?2 AND at > ?3)";
        if conn.query_row(sql, params![job, key, since], |r| r.get(0))? {
            return Ok(Some(TOPIC_BY_EDITOR));
        }
    }
    Ok(None)
}

/// 最近一次最後一格交的沒存進去的原因；補完了（沒有還沒交代的）、沒有這種紀錄是 `None`。
/// `job settled`、接手、`job show` 印（「最後一格的 AI 交的去處沒存進去：…」）。
pub(in crate::store) fn refused(
    conn: &Connection,
    job: JobId,
) -> Result<Option<String>, StoreError> {
    let sql = "SELECT refused FROM settled_wait WHERE job_id = ?1 AND done_at IS NOT NULL ORDER BY run DESC LIMIT 1";
    let why: Option<Option<String>> = conn.query_row(sql, [job], |r| r.get(0)).optional()?;
    let Some(why) = why.flatten() else {
        return Ok(None);
    };
    Ok((!super::settled::left(conn, job)?.is_empty()).then_some(why))
}

/// 交接全文最後接的那段。`line` 是主線名（空白是 `None`）；`title` 寫什麼時候算數。
pub(super) fn section(done: &SettleDoneAtEnd, line: Option<&str>, title: &str) -> String {
    let ns = |l: &SettledLine| {
        let all: Vec<String> = l.said.iter().map(|n| format!("S{n}")).collect();
        all.join("、")
    };
    let mut main = String::new();
    let mut here = String::new();
    for l in &done.written {
        match &l.to {
            SettledGo::Main {
                topic,
                body,
                replace,
            } => {
                let over = if *replace { "（換掉舊的）" } else { "" };
                main.push_str(&format!("  - {topic}{over}：{body}（{}）\n", ns(l)));
            }
            SettledGo::Here { why } => here.push_str(&format!("  - {why}（{}）\n", ns(l))),
        }
    }
    let mut out = format!("\n\n## 已定案事項的去處{title}\n");
    if let Some(why) = &done.refused {
        out.push_str(&format!(
            "未儲存：{why}。這幾條仍視為尚未交代（{}）\n",
            done.written.iter().map(ns).collect::<Vec<_>>().join("、")
        ));
    } else {
        if !main.is_empty() {
            match line {
                Some(name) => out.push_str(&format!("寫回主線「{name}」：\n{main}")),
                None => out.push_str(&format!("寫回此工作（無主線）：\n{main}")),
            }
        }
        if !here.is_empty() {
            out.push_str(&format!("僅限此工作：\n{here}"));
        }
    }
    for (l, why) in &done.skipped {
        out.push_str(&format!("第 {} 行（{}）未寫入：{why}\n", l.line, ns(l)));
    }
    out
}

impl crate::store::read::Reader {
    /// 最近一次最後一格交的去處沒存進去的原因（`refused`）；`job settled`、接手、`job show` 印。
    pub fn settle_refused(&self, job: JobId) -> Result<Option<String>, StoreError> {
        refused(self.conn(), job)
    }
}
