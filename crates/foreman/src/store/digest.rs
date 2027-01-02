//! 每日整理的一則開成一件工作：查有沒有開過、開一件「討論」、放到「以後」、記下是哪一則，同一筆寫入。
//! 砍在哪裡都不會留下「開了卻沒記是哪一則」的半件；連按兩下、換一天同一個網址也只有一件。
//!
//! 題目由 `crate::digest::brief` 組好交進來，這裡不碰日報的檔。
//!
//! 同一天按〔現在就想試〕的幾則攢成一件（`gathering`）：那件還沒開始、沒人手改過時加進去、換成整批的標題與說明；
//! 開始了、改過、滿 10 則就另開，後面按的再加進新的那件。〔變成工作〕是使用者點名單獨開，照舊一則一件。

use super::*;
use crate::store::{DigestOpened, OpenDigest, Shelf};
use rusqlite::Connection;

/// 開成工作用哪張步驟表：AI 查清楚、說看法，你回話；不改程式、不開 PR。
const TOPIC: &str = "topic";

/// 攢成一件最多幾則，第 11 則另開：再多一次談不完（估的）。
/// 什麼時候可以調：實際攢滿 10 則的那件還談得完（AI 分得清主題、他一次回得完）就調高；常談不完就調低。
const GATHER_MAX: i64 = 10;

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
    let sql = "INSERT INTO digest_jobs (job_id, date, key, url, quote, gather) \
         SELECT ?2, date, key, url, quote, gather FROM digest_jobs WHERE job_id = ?1 ORDER BY rowid";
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
            joined: false,
        }));
    }
    if act.gather
        && let Some(job) = gathering(&tx, &act.date)?
    {
        let opened = join(&tx, now, job, act)?;
        tx.commit()?;
        return Ok(Some(opened));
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
    insert(&tx, job, act)?;
    tx.commit()?;
    Ok(Some(DigestOpened {
        job,
        version,
        new: true,
        joined: false,
    }))
}

fn insert(tx: &Transaction, job: JobId, act: &OpenDigest) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO digest_jobs (job_id, date, key, url, quote, gather) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![job, act.date, act.key, act.url, act.brief.quote, act.gather],
    )?;
    Ok(())
}

/// 那天（每日整理上寫的那天）按〔現在就想試〕可以加進去的那件：還在「以後」、沒按過開始也沒跑過、不到 10 則、
/// 每一則都是那天按〔現在就想試〕開或加的而且存了引用（第 81 版之前開的沒存，不重組）、
/// 使用者或編輯器裡的 AI 沒改過標題或說明、沒重開過（重開時寫過說明）。改過的加進去會蓋掉他寫的，所以另開。
/// 兩件都符合取編號小的：只會在把一件移出「以後」又移回來時發生，取哪件都不會錯。
fn gathering(conn: &Connection, date: &str) -> Result<Option<JobId>, StoreError> {
    let sql = "SELECT j.id FROM jobs j WHERE j.place = 'later' AND j.started = 0 \
         AND EXISTS (SELECT 1 FROM digest_jobs d WHERE d.job_id = j.id AND d.date = ?1) \
         AND NOT EXISTS (SELECT 1 FROM digest_jobs d WHERE d.job_id = j.id \
             AND (d.date <> ?1 OR d.quote IS NULL OR d.gather = 0)) \
         AND (SELECT count(*) FROM digest_jobs d WHERE d.job_id = j.id) < ?2 \
         AND NOT EXISTS (SELECT 1 FROM runs r WHERE r.job_id = j.id) \
         AND NOT EXISTS (SELECT 1 FROM history h WHERE h.job_id = j.id \
             AND h.kind IN ('retitled', 'brief_changed', 'reopened')) \
         ORDER BY j.id LIMIT 1";
    let found = conn.query_row(sql, params![date, GATHER_MAX], |r| r.get(0));
    Ok(found.optional()?)
}

/// 把這一則加進 `job`：記是哪一則、照加進來的先後重組整批的標題與說明，走平常改工作的路（版本號照加），
/// 歷史只記一筆 `DigestJoined`。
fn join(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    act: &OpenDigest,
) -> Result<DigestOpened, StoreError> {
    insert(tx, job, act)?;
    let mut stmt = tx.prepare("SELECT quote FROM digest_jobs WHERE job_id = ?1 ORDER BY rowid")?;
    let quotes = stmt
        .query_map([job], |r| r.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    let all = crate::digest::gathered_brief(&quotes);
    let row = load(tx, job)?;
    let change = Change {
        state: None,
        place: row.place,
        place_since: row.place_since,
        started: row.started,
        dropped_reason: None,
        merged_into: None,
        title: Some(all.title),
        stream: None,
        brief: Some((Some(all.purpose), Some(all.about))),
        notes: vec![Note::DigestJoined {
            key: act.key.clone(),
            title: act.brief.title.clone(),
        }],
        effects: Vec::new(),
        close: Vec::new(),
        fingerprint: None,
        work_type: None,
        waiting_since: None,
        grasp: None,
        seat: Seat::Keep,
    };
    let seen = row.version;
    let version = checked(tx, now, job, Actor::Web { seen }, &row, Ok(change))?.version;
    Ok(DigestOpened {
        job,
        version,
        new: false,
        joined: true,
    })
}
