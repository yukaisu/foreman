//! 每日整理的一則開成一件工作：查有沒有開過、開一件「討論」、放到「以後」、記下是哪一則，同一筆寫入。
//! 砍在哪裡都不會留下「開了卻沒記是哪一則」的半件；連按兩下、換一天同一個網址也只有一件。
//!
//! 題目由 `crate::digest::brief` 組好交進來，這裡不碰日報的檔。

use super::*;
use crate::store::{DigestOpened, OpenDigest, Shelf};
use rusqlite::Connection;

/// 開成工作用哪張步驟表：AI 查清楚、說看法，你回話；不改程式、不開 PR。
const TOPIC: &str = "topic";

/// 這一則（同一天同一個代號，或任一天同一個網址）開成的、還沒放棄的那件：編號與標題。面板與開工作都只問這裡。
pub(in crate::store) fn taken(
    conn: &Connection,
    date: &str,
    key: &str,
    url: &str,
) -> Result<Option<(JobId, String)>, StoreError> {
    let sql = "SELECT j.id, j.title FROM digest_jobs d JOIN jobs j ON j.id = d.job_id \
         WHERE ((d.date = ?1 AND d.key = ?2) OR (d.url <> '' AND d.url = ?3)) AND j.place <> 'dropped' \
         ORDER BY j.id LIMIT 1";
    let found = conn.query_row(sql, [date, key, url], |r| Ok((r.get(0)?, r.get(1)?)));
    Ok(found.optional()?)
}

/// `job` 是每日整理的一則開的，而且同一則另外有一件沒放棄的：那件的編號與標題。重新開啟時問。
pub(super) fn elsewhere(
    conn: &Connection,
    job: JobId,
) -> Result<Option<(JobId, String)>, StoreError> {
    let sql = "SELECT j.id, j.title FROM digest_jobs me \
         JOIN digest_jobs d ON (d.date = me.date AND d.key = me.key) OR (d.url <> '' AND d.url = me.url) \
         JOIN jobs j ON j.id = d.job_id \
         WHERE me.job_id = ?1 AND j.id <> ?1 AND j.place <> 'dropped' ORDER BY j.id LIMIT 1";
    let found = conn.query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)));
    Ok(found.optional()?)
}

/// 放棄的 `from` 重新開啟成 `to`：`to` 也記成同一則開的，不然清單上那一則又能再開一件。不是每日整理開的什麼都不寫。
pub(super) fn carry(tx: &Transaction, from: JobId, to: JobId) -> Result<(), StoreError> {
    let sql = "INSERT INTO digest_jobs (job_id, date, key, url) \
         SELECT ?2, date, key, url FROM digest_jobs WHERE job_id = ?1";
    tx.execute(sql, [from, to])?;
    Ok(())
}

/// 「討論」還沒發布回 `None`，什麼都沒寫。
pub(in crate::store) fn open(
    conn: &mut Connection,
    now: Millis,
    act: &OpenDigest,
) -> Result<Option<DigestOpened>, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some((job, _)) = taken(&tx, &act.date, &act.key, &act.url)? {
        let version = load(&tx, job)?.version;
        return Ok(Some(DigestOpened {
            job,
            version,
            new: false,
        }));
    }
    let Some(snapshot) = current_table(&tx, TOPIC)? else {
        return Ok(None);
    };
    let new = NewJob {
        project: crate::store::NO_PROJECT.to_string(),
        title: act.brief.title.clone(),
        snapshot,
        given: BTreeMap::new(),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        opening: Opening::Undecided,
        // 沒有專案；整理的是工具新聞，跟 foreman 專案同一條。認不出來時講的也是 foreman 還沒對到。
        stream: mainline::settle(&tx, "foreman", None)?
            .as_deref()
            .and_then(Words::new),
        by: By::Web,
        brief: Brief {
            purpose: Words::new(&act.brief.purpose),
            about: Words::new(&act.brief.about),
            ..Brief::default()
        },
    };
    let job = crate::store::writer::insert_job_in(&tx, now, &new)?;
    // 走平常改去處的那段，歷史才照樣記。
    let row = load(&tx, job)?;
    let moved = plan_move(&tx, now, &row, &Move::To(Shelf::Later));
    let seen = row.version;
    let version = checked(&tx, now, job, Actor::Web { seen }, &row, moved)?.version;
    tx.execute(
        "INSERT INTO digest_jobs (job_id, date, key, url) VALUES (?1, ?2, ?3, ?4)",
        params![job, act.date, act.key, act.url],
    )?;
    tx.commit()?;
    Ok(Some(DigestOpened {
        job,
        version,
        new: true,
    }))
}
