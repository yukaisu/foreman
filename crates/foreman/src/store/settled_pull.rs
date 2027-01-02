//! 把舊看板主線筆記裡的定案表抄進主線定過的事（`081_settled_board.sql`）。是 `apply.rs` 的子模組；
//! `pull_settled` 只收寫入那條連線，自己開交易。讀看板、切表格、抓日期由指令那層做，這裡只收切好的每一列。
//!
//! 刻意這樣，改之前先讀：
//! - 抄來的跟 foreman 自己談定的放同一張表，比誰算數照 `settled.rs` 同一套（檔頭）。這裡只負責三件事：
//!   認得抄過沒（代號與整列三格的指紋）、舊看板表裡不見了就記 `gone_at`（又出現改回空的）、新抄的記 `over` 或 `under`。
//! - 重跑幾次都一樣：指紋一樣的不再抄、已經記過不見的不再改時間，所以第二次抄什麼都不動。
//! - 新抄的那列只在「這個主題當下算數的是 foreman 寫的、而且新列不比它早」才記 `over`。
//!   不記的話舊看板之後拿掉這列，被它蓋過的 foreman 舊定案會回來；
//!   當下算數的是另一列抄來的就不記，不然同一條主線裡兩列抄來的同主題，晚的那列不見時早的會跟著消失，
//!   而早的那列還在舊看板的表裡。拿掉這個判斷 `tests/store_settled.rs` 會紅。
//! - 當下算數的是 foreman 寫的、新列比它早：記進新列的 `under`（舊看板放回來的也照這兩條補記）。他之後改口 foreman 那列（或一路換掉它的那列），
//!   這列也不回來（`settled.rs` 的 `covered`），跟先抄、後寫時靠 `over` 擋住的結果一樣。記在列上、不照主線現查：
//!   那件工作之後換主線，原本那條照樣擋、換進去那條不受影響。
//! - 比先後用的時間：出處寫的那天 23:59:59.999（台北）與抄的時間較早的那個；出處沒寫日期是空的（排最舊）。
//!   同一天兩邊都定同一個主題，多半算舊看板的：舊看板只有日期，分不出同一天誰先。
//! - 刻意不處理（都要三、四步照順序發生才碰得到，補要讓一列記得住好幾列 `over`／`under`，改動比碰到的機會大）：
//!   (1) 放回來的列已經記過 `over`（第一次抄進來時蓋的那列），放回來時另一列 foreman 定案在算數、比它早，記不進第二個 `over`；
//!   舊看板之後又拿掉它，那列 foreman 定案會回來。
//!   (2) foreman 兩列同主題 T1（早）、T2（晚，蓋 T1）都在時，抄進日期介於兩者之間的列只記壓在 T2 底下的 `under`，不記蓋過 T1 的 `over`（`over` 只記當下算數的那列）；
//!   之後 AI 重寫掉 T2（整列當沒寫過）、舊看板又拿掉這列，T1 會回來。
//! - 不套 AI 寫的字數上限（舊看板最長一條三千多字）；不加工作的版本號、不寫歷史（沒有工作）；網頁還沒有地方列，不發通知。

use super::mainline;
use super::settled::{Scope, latest_recanted, now, said_at, topic_key};
use crate::store::{Millis, StoreError};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// 台北一天幾毫秒（台北沒有日光節約，一天固定這麼長）。
const DAY: Millis = 86_400_000;

/// 舊看板一條主線的定案表。`code` 是舊看板的主線代號（例如 P7）；`rows` 照表裡的順序，表頭在、資料列刪光時是空的。
/// 讀不到筆記、沒有定案節的代號不要送：送了空的會當成清空，整條標成不算數。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardTable {
    pub code: String,
    pub rows: Vec<BoardRow>,
}

/// 定案表的一列：主題、定案、出處三格（`\|` 已還原），`day` 是出處裡最晚那個日期的台北零點，沒寫日期是 `None`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardRow {
    pub topic: String,
    pub body: String,
    pub source: String,
    pub day: Option<Millis>,
}

/// 抄完每個代號各動了幾列：新抄的、舊看板又放回來的、舊看板拿掉的。照送來的順序。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullDone {
    pub per: Vec<PullCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullCount {
    pub code: String,
    pub new: usize,
    pub back: usize,
    pub gone: usize,
}

/// 一份抄進來：先逐列核對，再每個代號處理見過的（回來、不見）、再照順序新增沒見過的。有一處不收整份不存。
pub(in crate::store) fn pull_settled(
    conn: &mut Connection,
    now_ms: Millis,
    boards: &[BoardTable],
) -> Result<PullDone, StoreError> {
    check(boards)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut per = Vec::new();
    for table in boards {
        per.push(pull_one(&tx, now_ms, table)?);
    }
    tx.commit()?;
    Ok(PullDone { per })
}

/// 守門：代號不重複、不是空的，每列主題與內容不是空的、主題比得出是哪個。指令那層已經挑掉，這裡防通道直接送。
fn check(boards: &[BoardTable]) -> Result<(), StoreError> {
    let no = |why: String| Err(StoreError::MainlineRefused(why));
    let mut codes = BTreeSet::new();
    for table in boards {
        let code = table.code.trim();
        if code.is_empty() {
            return no("不收：有一份舊看板定案表沒寫主線代號".to_string());
        }
        if !codes.insert(code) {
            return no(format!(
                "不收：舊看板代號 {code} 送了兩份，一個代號只送一份"
            ));
        }
        for (i, row) in table.rows.iter().enumerate() {
            let n = i + 1;
            if row.topic.trim().is_empty() || row.body.trim().is_empty() {
                return no(format!("不收：{code} 第 {n} 列的主題或定案是空的"));
            }
            if topic_key(&row.topic).is_empty() {
                return no(format!(
                    "不收：{code} 第 {n} 列的主題「{}」整個在括號裡，比不出是哪個主題",
                    row.topic.trim()
                ));
            }
        }
    }
    Ok(())
}

/// 一列的指紋：代號與三格（去頭尾空白）照 JSON 陣列算，格子裡有什麼字都分得開。
fn fingerprint(code: &str, row: &BoardRow) -> String {
    let cells = [code, row.topic.trim(), row.body.trim(), row.source.trim()];
    super::sha256(&serde_json::Value::from(cells.to_vec()).to_string())
}

fn pull_one(
    conn: &Connection,
    now_ms: Millis,
    table: &BoardTable,
) -> Result<PullCount, StoreError> {
    let code = table.code.trim();
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    for row in &table.rows {
        let fp = fingerprint(code, row);
        // 整列一模一樣的只抄一份。
        if seen.insert(fp.clone()) {
            rows.push((fp, row));
        }
    }
    let mut count = PullCount {
        code: code.to_string(),
        new: 0,
        back: 0,
        gone: 0,
    };
    let sql = "SELECT id, fp, gone_at FROM mainline_settled WHERE board = ?1";
    let mut stmt = conn.prepare(sql)?;
    let had = stmt.query_map([code], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let had: Vec<(i64, String, Option<Millis>)> = had.collect::<Result<_, _>>()?;
    let scope = Scope::Line(mainline::named(conn, code)?);
    let mut known = BTreeSet::new();
    let mut back = Vec::new();
    for (id, fp, gone_at) in had {
        let here = seen.contains(&fp);
        known.insert(fp);
        let set = match (here, gone_at) {
            (true, Some(_)) => {
                back.push(id);
                None
            }
            (false, None) => {
                count.gone += 1;
                Some(now_ms)
            }
            _ => continue,
        };
        conn.execute(
            "UPDATE mainline_settled SET gone_at = ?1 WHERE id = ?2",
            params![set, id],
        )?;
    }
    // 放回來的跟新抄的一樣，跟當下算數的 foreman 那列比一次：不見的那段時間 foreman 可能定了同主題。
    count.back = back.len();
    for id in back {
        relate(conn, &scope, id)?;
    }
    for (fp, row) in rows {
        if known.contains(&fp) {
            continue;
        }
        insert_row(conn, now_ms, code, &scope, &fp, row)?;
        count.new += 1;
    }
    Ok(count)
}

/// 新增一列抄來的，照檔頭那兩條記 `over` 或 `under`。
fn insert_row(
    conn: &Connection,
    now_ms: Millis,
    code: &str,
    scope: &Scope,
    fp: &str,
    row: &BoardRow,
) -> Result<(), StoreError> {
    let topic = row.topic.trim();
    let key = topic_key(topic);
    let on = row.day.map(|d| d.saturating_add(DAY - 1).min(now_ms));
    let sql = "INSERT INTO mainline_settled (job_id, topic, key, body, at, board, source, said_at, fp) \
         VALUES (NULL, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
    conn.execute(
        sql,
        params![
            topic,
            key,
            row.body.trim(),
            now_ms,
            code,
            row.source.trim(),
            on,
            fp
        ],
    )?;
    relate(conn, scope, conn.last_insert_rowid())
}

/// 這列（新抄的或舊看板放回來的）跟這個主題當下算數的那列（不算它自己）比：那列是 foreman 寫的才記，
/// 不比它早記 `over`、比它早記 `under`；已經記過的不蓋掉（只補空的）。
/// 當下算數的不是 foreman 寫的（或沒有）時，範圍裡他改口過、比它晚的 foreman 列記進 `under`：
/// 他說過不要那個定案，不代表要回到更早的，晚一點才抄進來（或放回來）的舊條也一樣。
fn relate(conn: &Connection, scope: &Scope, id: i64) -> Result<(), StoreError> {
    let key: String = conn.query_row(
        "SELECT key FROM mainline_settled WHERE id = ?1",
        [id],
        |r| r.get(0),
    )?;
    let top = now(conn, scope, &key, &[id])?;
    let sql = "SELECT job_id IS NOT NULL FROM mainline_settled WHERE id = ?1";
    let ours = |row: i64| -> Result<bool, StoreError> {
        Ok(conn.query_row(sql, [row], |r| r.get(0)).optional()? == Some(true))
    };
    let top = match top {
        Some(t) if ours(t)? => t,
        _ => {
            if let Some(r) = latest_recanted(conn, scope, &key, &[id])?
                && said_at(conn, r)? > said_at(conn, id)?
            {
                let sql = "UPDATE mainline_settled SET under = ?1 WHERE id = ?2 AND under IS NULL";
                conn.execute(sql, params![r, id])?;
            }
            return Ok(());
        }
    };
    let sql = match said_at(conn, id)? >= said_at(conn, top)? {
        true => "UPDATE mainline_settled SET over = ?1 WHERE id = ?2 AND over IS NULL",
        false => "UPDATE mainline_settled SET under = ?1 WHERE id = ?2 AND under IS NULL",
    };
    conn.execute(sql, params![top, id])?;
    Ok(())
}
