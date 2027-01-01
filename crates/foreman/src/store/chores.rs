//! 小事清單：「AI 做得了」的剩事先收進來，同一件只留一筆，湊成一批才開一件小修。
//!
//! 刻意這樣，改之前先讀：
//! - 收進清單就算那件剩事有著落，來源照樣可以結束（`collect`）。名額滿了也收：不收的話來源走不完。
//! - 能不能開一批只看 `why_not`：巡查、寫入那一刻、`foreman small list` 印的原因都用它。
//! - 一批一定停在〔開始〕：`leftovers.rs` 的 `opened_alone`、`start_by_itself` 只認剩事開的，不認這裡開的。
//! - 一件只歸裝過它、編號最大的那一批（`OWNED`）：舊的那批重做交接時，不能動到已經進了新一批的。
//! - `chore_batches` 一列都不刪：沒做成、放棄各幾次從列數來，存成另一個數字的話交接重做會重複加。
//! - 一批自己沒做成的那件，剩事不記 `chore_id`：記了這一批會變成那件的來源，層數（`leftovers.rs` 的 `layers`）多算一層。
//! - 用指令拿掉的（`REMOVED`）不再動：那一批重做交接、放棄都從頭算，不跳過就會寫回清單。又被報進來掛回那一筆，不變新的一件。
//! - 重新開啟一批時接回來的，跟開那件工作同一筆從清單上拿走（`taken_up`）：分兩筆的話，巡查會在中間又開一批裝同一件。
//! - 一件小事開在它要改的檔所在的專案，不一定是來源的（`chore_home.rs`）：湊批、等誰收完、列給 AI 的都看清單那件的專案。
//! - 沒交代的不算修好：這一批結束時還空著的放回清單（`ended`），〔跳過〕交接不經過 `account`，靠它接住。

use super::leftovers::{
    AUTO_AT_ONCE, SMALL_FIX, UNMERGED, auto_running_sql, insert_fix, list_it, one_line,
    opening_sql, unstopped,
};
use super::*;
use crate::store::codes::{code_of, label};
use crate::store::read::{busy_sql, child_busy};
use crate::store::said::SaidLeftover;
use crate::store::{Brief, ChoreDrop, ChoreDropped, ChoreRow, LeftoverDone};
use crate::taipei::day;
use foreman_core::table::Step;

/// 沒試過的滿幾件就開一批；放滿幾天也開（只有一件也開）。常常一批只有一件就調長天數。
const ENOUGH: i64 = 3;
const FULL_AFTER: Millis = 3 * 86_400_000;
/// 一批最多幾件：小修的完成條件最多五條，一件一條。
const AT_MOST: i64 = 5;
/// 沒做成、或開工後放棄，滿幾次就不再試。
const TWICE: i64 = 2;

/// 這一批（`?1`）還歸它管的那幾件（`b` 是 `chore_batches`）。
const OWNED: &str = "b.job_id = ?1 AND b.job_id = (SELECT max(job_id) FROM chore_batches n WHERE n.chore_id = b.chore_id)";

/// `OVER` 裡交給使用者的那種，開頭的字。
pub(super) const TO_YOU: &str = "已經交給你處理";

/// 不在清單上了的一件，去了哪裡的一句（接在「小事清單第 N 件」後面）；還在的是空的。交給使用者的還沒了結，不能說清掉了。
pub(in crate::store) const OVER: &str = "CASE WHEN settled_at IS NULL THEN NULL WHEN state = 'yours' \
     THEN '已經交給你處理（' || coalesce(how, '') || '）' ELSE '已經清掉了（' || coalesce(how, '') || '）' END";

/// 用指令拿掉的一件，`how` 開頭的字（後面接理由）；第一個是使用者下的，第二個是編輯器裡的 AI。`REMOVED` 認這兩句。
const TAKEN_OFF: [&str; 2] = ["你用指令拿掉：", "編輯器裡的 AI 拿掉："];

/// 放棄一批時不再做的兩種，`how` 寫的字（第一種前面接哪件工作）。只有這兩種，重新開啟時接得回來。
const NOT_BEGUN: &str = "還沒開始就放棄了";
const GAVE_UP_TWICE: &str = "放棄了兩次";

/// 換到別的專案、後來又收回來的那一筆（`chores` 的欄位），`how` 是 `call_back` 寫的那句。
const CALLED_BACK: &str =
    "(state = 'dropped' AND how LIKE '收回了：工作 %後來說不是改這個專案的檔')";

/// 用指令拿掉的（`chores` 的欄位）。
const REMOVED: &str = "(state = 'dropped' AND (instr(how, '你用指令拿掉：') = 1 OR instr(how, '編輯器裡的 AI 拿掉：') = 1))";

/// 拿掉過的再列給寫交接的 AI 看幾天：只為了題目不要越來越長。更久的又被報進來、變成新的一件時就調長。
const TELL_REMOVED: Millis = 30 * 86_400_000;

/// 用指令拿掉、或換過來又收回去的：裝過它的那一批重做交接、放棄，都不能再寫回清單。
fn removed(tx: &Transaction, chore: i64) -> Result<bool, StoreError> {
    let sql = format!(
        "SELECT EXISTS (SELECT 1 FROM chores WHERE id = ?1 AND ({REMOVED} OR {CALLED_BACK}))"
    );
    Ok(tx.query_row(&sql, [chore], |r| r.get(0))?)
}

fn named(conn: &Connection, job: JobId) -> Result<String, StoreError> {
    Ok(format!(
        "工作 {}",
        label(job, code_of(conn, job)?.as_deref())
    ))
}

fn ids(conn: &Connection, sql: &str, by: impl rusqlite::Params) -> Result<Vec<i64>, StoreError> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(by, |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 換一件的狀態。放回清單（`open`）從現在重算三天：不然滿三天的馬上又開出一樣的一批。
fn set(
    tx: &Transaction,
    now: Millis,
    chore: i64,
    state: &str,
    how: Option<&str>,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE chores SET state = ?1, how = ?2, note = NULL, since = iif(?1 = 'open', ?3, since), \
         settled_at = iif(?1 IN ('open', 'batch'), NULL, ?3) WHERE id = ?4",
        params![state, how, now, chore],
    )?;
    Ok(())
}

fn mark(tx: &Transaction, job: JobId, chore: i64, result: &str) -> Result<(), StoreError> {
    let sql = "UPDATE chore_batches SET result = ?1 WHERE job_id = ?2 AND chore_id = ?3";
    tx.execute(sql, params![result, job, chore])?;
    Ok(())
}

/// 這件有幾批是這個結果。
fn times(tx: &Transaction, chore: i64, result: &str) -> Result<i64, StoreError> {
    let sql = "SELECT count(*) FROM chore_batches WHERE chore_id = ?1 AND result = ?2";
    Ok(tx.query_row(sql, params![chore, result], |r| r.get(0))?)
}

// ---- 進清單 ----

/// AI 說是清單第 `same` 件：真的在這個專案的清單上、還沒清掉（或用指令拿掉過、
/// 收回去了：那件事記在原本那件上），回它的號。
pub(super) fn on_list(
    tx: &Transaction,
    project: &str,
    same: Option<i64>,
) -> Result<Option<i64>, StoreError> {
    let sql = format!(
        "SELECT id FROM chores WHERE id = ?1 AND project = ?2 AND (state IN ('open', 'batch') OR {REMOVED} OR {CALLED_BACK})"
    );
    Ok(tx
        .query_row(&sql, params![same, project], |r| r.get(0))
        .optional()?)
}

/// 清單第 `chore` 件換到別的專案之後，在那邊的清單是第幾件、哪個專案；沒換過、後來改口收回的（`CALLED_BACK`）不算。
/// `but`：不看哪件工作的哪一次交接（同一次交的兩件寫同一號，是兩件不同的事，不能疊成一件）。
fn copies(
    tx: &Transaction,
    chore: i64,
    but: (JobId, i64),
) -> Result<Vec<(i64, String)>, StoreError> {
    let sql = format!(
        "SELECT DISTINCT c.id, c.project FROM leftovers l JOIN chores c ON c.id = l.chore_id JOIN chores o ON o.id = l.same_as \
         WHERE l.same_as = ?1 AND l.other_project = c.project AND c.project <> o.project \
         AND NOT (l.job_id = ?2 AND l.run = ?3) \
         AND c.id NOT IN (SELECT id FROM chores WHERE {CALLED_BACK}) ORDER BY c.id DESC"
    );
    let mut stmt = tx.prepare(&sql)?;
    let all = stmt.query_map(params![chore, but.0, but.1], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(all.collect::<Result<_, _>>()?)
}

/// 第 `same` 件先前已經換到別的專案的清單：回那邊的號。重寫交接、另一件工作又報一次，不認回來就兩份；
/// 那邊做完的也算，做過了。`to`：這次說在哪個專案；空的是沒說，換到哪都算。
/// 沒說的，那個號要是自己專案的才算：寫了別的專案的號多半是打錯，掛上去等於默默吞掉。
/// 這次交接已經有一件掛上去、或另一件也寫同一號而這件（`what`）的內容跟它不一樣的不算：同一號說了兩件事，不然有一件沒有人看得到。
/// 原本那件換了說法、兩件又要去同一個專案，分不出是哪一件：兩件都另開，多一份看得到，比少一份好。
pub(super) fn moved_before(
    tx: &Transaction,
    (job, run): (JobId, i64),
    to: Option<&str>,
    same: Option<i64>,
    what: &str,
) -> Result<Option<i64>, StoreError> {
    let Some(same) = same else { return Ok(None) };
    let sql = "SELECT EXISTS (SELECT 1 FROM chores c JOIN jobs j ON j.project = c.project WHERE c.id = ?1 AND j.id = ?2)";
    if to.is_none() && !tx.query_row(sql, [same, job], |r| r.get::<_, bool>(0))? {
        return Ok(None);
    }
    let sql = "SELECT EXISTS (SELECT 1 FROM leftovers l JOIN chores c ON c.id = ?3 WHERE l.job_id = ?1 AND l.run = ?2 \
         AND (l.chore_id = c.id OR (l.same_as = ?4 AND c.what <> ?5 \
         AND (l.what = c.what OR (l.what <> ?5 AND l.kind = 'ai' AND l.other_project IS ?6)))))";
    for (id, project) in copies(tx, same, (job, run))? {
        let taken: bool = tx.query_row(sql, params![job, run, id, same, what, to], |r| r.get(0))?;
        if !taken && to.is_none_or(|to| to == project) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// 第 `same` 件在哪個專案的清單上；清掉了、沒這個號的是空的。
pub(super) fn listed_at(tx: &Transaction, same: Option<i64>) -> Result<Option<String>, StoreError> {
    let sql = "SELECT project FROM chores WHERE id = ?1 AND state IN ('open', 'batch')";
    Ok(tx.query_row(sql, [same], |r| r.get(0)).optional()?)
}

/// 這一批的第 `chore` 件換過去了，後來改口說不是：那邊還沒動、也只有這件工作報過的收回來，回 `true`；
/// 已經在一批裡、做完、別件也報過（含還沒收進清單）的收不回來，回 `false`。沒換過也是 `true`。`to`：這次說在哪個專案，那邊的留著。
fn call_back(
    tx: &Transaction,
    now: Millis,
    (job, chore): (JobId, i64),
    to: Option<&str>,
) -> Result<bool, StoreError> {
    let mut all = copies(tx, chore, (job, 0))?;
    all.retain(|(_, p)| Some(p.as_str()) != to);
    let sql = "SELECT state = 'open' AND NOT EXISTS (SELECT 1 FROM leftovers l WHERE l.job_id <> ?2 \
         AND (l.chore_id = chores.id OR (l.same_as = chores.id AND l.state = 'open'))) \
         FROM chores WHERE id = ?1";
    for (id, _) in &all {
        if !tx.query_row(sql, [*id, job], |r| r.get(0))? {
            return Ok(false);
        }
    }
    let how = format!("收回了：{} 後來說不是改這個專案的檔", named(tx, job)?);
    for (id, _) in all {
        set(tx, now, id, "dropped", Some(&how))?;
    }
    Ok(true)
}

/// 這個專案清單上的第 `chore` 件，要改的檔其實在專案 `to`：這邊不留，記著去了哪裡。
pub(super) fn leave_for(
    tx: &Transaction,
    now: Millis,
    chore: i64,
    to: &str,
) -> Result<(), StoreError> {
    let how = format!("要改的檔在 {to}，換到那邊的清單");
    set(tx, now, chore, "dropped", Some(&how))
}

/// 還在清單上等著、沒開成一批的。
pub(super) fn waiting(tx: &Transaction, chore: i64) -> Result<bool, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM chores WHERE id = ?1 AND state = 'open')";
    Ok(tx.query_row(sql, [chore], |r| r.get(0))?)
}

/// 第 `chore` 件裝進過工作 `job` 這一批：寫它的號是在交代這一批。
pub(super) fn held_by(tx: &Transaction, job: JobId, chore: i64) -> Result<bool, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM chore_batches WHERE job_id = ?1 AND chore_id = ?2)";
    Ok(tx.query_row(sql, [job, chore], |r| r.get(0))?)
}

/// 把一件「AI 做得了」的剩事收進清單，同一筆記成處理好了；是最後一件的話，來源同一筆結束。
/// `same`：AI 標了同一件、`on_list` 查過的，掛上去；沒有的在專案 `project`（不一定是來源的）開新的一筆。
pub(super) fn collect(
    tx: &Transaction,
    now: Millis,
    item: i64,
    project: &str,
    same: Option<i64>,
) -> Result<LeftoverDone, StoreError> {
    let chore = match same {
        Some(chore) => chore,
        None => {
            tx.execute(
                "INSERT INTO chores (project, what, why, advice, at, since, state) \
                 SELECT ?3, what, why, advice, ?2, ?2, 'open' FROM leftovers WHERE id = ?1",
                params![item, now, project],
            )?;
            tx.last_insert_rowid()
        }
    };
    let (from, version) = list_it(tx, now, item, chore)?;
    Ok(LeftoverDone::Listed { from, version })
}

/// 用指令拿掉一件：還在清單上、沒開成一批的才收。檢查與寫入同一筆，跟 `open_batch` 不會撞。
pub(in crate::store) fn remove(
    conn: &mut Connection,
    now: Millis,
    act: &ChoreDrop,
) -> Result<ChoreDropped, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let chore = act.chore;
    let no = |why: String| Err(StoreError::ChoreRefused { chore, why });
    let sql = format!(
        "SELECT what, state, {OVER}, (SELECT max(job_id) FROM chore_batches b WHERE b.chore_id = chores.id) \
         FROM chores WHERE id = ?1"
    );
    type Found = (String, String, Option<String>, Option<JobId>);
    let found: Option<Found> = tx
        .query_row(&sql, [chore], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    let Some((what, state, over, job)) = found else {
        return no("不存在".to_string());
    };
    if let Some(over) = over {
        return no(over);
    }
    if let ("batch", Some(job)) = (state.as_str(), job) {
        let job = named(&tx, job)?;
        return no(format!(
            "在{job} 那一批裡，在那件的〔開始〕說不要，或等它做完"
        ));
    }
    let who = TAKEN_OFF[usize::from(act.editor)];
    let how = format!("{who}{}", one_line(act.why.as_str()));
    set(&tx, now, chore, "dropped", Some(&how))?;
    let from = sources(&tx, chore)?;
    tx.commit()?;
    Ok(ChoreDropped { chore, what, from })
}

// ---- 開一批 ----

/// 這個專案現在為什麼不開一批；可以開回 `None`。
pub(in crate::store) fn why_not(
    conn: &Connection,
    now: Millis,
    project: &str,
) -> Result<Option<String>, StoreError> {
    // 裝進過哪一批的（放回來的）不算進三件：不然下一輪馬上又開出一樣的一批。
    let sql = "SELECT count(*) FILTER (WHERE NOT EXISTS (SELECT 1 FROM chore_batches b WHERE b.chore_id = c.id)), \
         min(c.since) FROM chores c WHERE c.project = ?1 AND c.state = 'open'";
    let (fresh, since): (i64, Option<Millis>) =
        conn.query_row(sql, [project], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let Some(full) = since.map(|at| at + FULL_AFTER) else {
        return Ok(Some("清單上沒有還沒開的".to_string()));
    };
    if fresh < ENOUGH && now < full {
        return Ok(Some(format!(
            "累積滿三件（尚差 {} 件）或放置滿三天（{}）後，將建立一件工作",
            ENOUGH - fresh,
            day(full)
        )));
    }
    let first = |sql: String| -> Result<Option<String>, StoreError> {
        let job = conn.query_row(&sql, [project], |r| r.get(0)).optional()?;
        job.map(|job| named(conn, job)).transpose()
    };
    // 停在收尾的那批算合併了：它可能在等使用者，算進來清單就整個停住。
    let batch = first(format!(
        "SELECT j.id FROM jobs j WHERE j.project = ?1 AND {} \
         AND EXISTS (SELECT 1 FROM chore_batches b WHERE b.job_id = j.id) ORDER BY j.id LIMIT 1",
        child_busy("j")
    ))?;
    if let Some(job) = batch {
        return Ok(Some(format!("等待前一批合併：{job}")));
    }
    // 差幾分鐘交接的兩件工作常報同一件事：等它們都收進來，才會在同一批裡只修一次。
    let coming = first(format!(
        "SELECT s.id FROM leftovers l JOIN jobs s ON s.id = l.job_id \
         WHERE coalesce(l.other_project, s.project) = ?1 AND l.kind = 'ai' AND {} ORDER BY s.id LIMIT 1",
        opening_sql("l", "s")
    ))?;
    if let Some(job) = coming {
        return Ok(Some(format!("等待{job} 的小事收齊")));
    }
    if let Some(job) = handing_over(conn, project)? {
        return Ok(Some(format!("等待{} 交接完成", named(conn, job)?)));
    }
    let running: i64 =
        conn.query_row(&format!("SELECT {}", auto_running_sql()), [], |r| r.get(0))?;
    Ok((running >= AUTO_AT_ONCE).then(|| format!("排隊中：自動建立的工作已有 {running} 件執行中")))
}

/// 這個專案有沒有工作正在做、或停在交剩下的事那一格。
fn handing_over(conn: &Connection, project: &str) -> Result<Option<JobId>, StoreError> {
    let sql = format!(
        "SELECT id, fingerprint, step FROM jobs WHERE project = ?1 AND {} \
         AND status IN ('running', 'waiting_you') AND step IS NOT NULL ORDER BY id",
        busy_sql("jobs")
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([project], |r| {
        Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
    })?;
    for row in rows {
        let (job, fingerprint, step) = row?;
        let table = match frozen(conn, &fingerprint) {
            Ok(f) => f.table,
            Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => return Err(e),
            // 表讀不回來的那件走不動，不為了它一直等。
            Err(_) => continue,
        };
        let step = usize::try_from(step).ok().and_then(|n| table.steps.get(n));
        if step.is_some_and(Step::gives_leftovers) {
            return Ok(Some(job));
        }
    }
    Ok(None)
}

/// 現在可以開一批的專案。
pub(in crate::store) fn ready(conn: &Connection, now: Millis) -> Result<Vec<String>, StoreError> {
    let mut stmt =
        conn.prepare("SELECT DISTINCT project FROM chores WHERE state = 'open' ORDER BY project")?;
    let all: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for project in all {
        if why_not(conn, now, &project)?.is_none() {
            out.push(project);
        }
    }
    Ok(out)
}

/// 拿最舊的幾件開一件小修，同一筆記下它裝了哪幾件：砍在前後都只會有一批。
/// 開不成的把原因寫在那幾件上、過一陣子再試。
pub(super) fn open_batch(
    tx: &Transaction,
    now: Millis,
    project: &str,
) -> Result<LeftoverDone, StoreError> {
    if why_not(tx, now, project)?.is_some() {
        return Ok(LeftoverDone::NotNow);
    }
    // 剛放回清單的也要放滿三天：拿來補滿五件的話，卡住的那件馬上又拖住這一批，使用者再放棄一次就永遠不做了。
    let sql = "SELECT id FROM chores c WHERE project = ?1 AND state = 'open' AND (since <= ?3 \
         OR NOT EXISTS (SELECT 1 FROM chore_batches b WHERE b.chore_id = c.id)) ORDER BY since, id LIMIT ?2";
    let picked = ids(tx, sql, params![project, AT_MOST, now - FULL_AFTER])?;
    let made = match current_table(tx, SMALL_FIX)? {
        None => Err(format!("小修的步驟表（{SMALL_FIX}）還沒發布")),
        Some(snapshot) => {
            let (title, about) = batch_words(tx, &picked)?;
            let new = NewJob {
                project: project.to_string(),
                title: title.clone(),
                snapshot,
                given: BTreeMap::new(),
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                opening: Opening::StartNow,
                stream: None,
                by: By::Program,
                brief: Brief {
                    purpose: Words::new(&title),
                    about: Words::new(&about),
                    ..Brief::default()
                },
            };
            insert_fix(tx, now, &new)?
        }
    };
    let (job, note) = match made {
        Ok(job) => (Some(job), None),
        Err(why) => (None, Some(format!("還沒開成一批：{why}"))),
    };
    for id in picked {
        if let Some(job) = job {
            put_in(tx, now, job, id)?;
        } else {
            tx.execute(
                "UPDATE chores SET note = ?1 WHERE id = ?2",
                params![note, id],
            )?;
        }
    }
    Ok(job.map_or(LeftoverDone::Stuck, |job| LeftoverDone::Batched { job }))
}

/// 裝這幾件的一批：標題與說明。
fn batch_words(conn: &Connection, picked: &[i64]) -> Result<(String, String), StoreError> {
    let title = batch_title(picked.len());
    let mut about =
        "AI 做完別的工作時順便發現的小事，湊成一批。逐件看，每件前面的號是小事清單的號："
            .to_string();
    for id in picked {
        about.push_str(&format!("\n- 清單 {id}：{}", story(conn, *id)?));
    }
    Ok((title, about))
}

fn batch_title(n: usize) -> String {
    format!("一次清掉 {n} 件小事")
}

/// 第 `chore` 件裝進工作 `job` 這一批；本來就裝著的（接回自己）從還沒交代算起。
fn put_in(tx: &Transaction, now: Millis, job: JobId, chore: i64) -> Result<(), StoreError> {
    let sql = "INSERT INTO chore_batches (job_id, chore_id) VALUES (?1, ?2) \
         ON CONFLICT (job_id, chore_id) DO UPDATE SET result = NULL";
    tx.execute(sql, [job, chore])?;
    set(tx, now, chore, "batch", None)
}

/// 一件寫成一行：是什麼、為什麼、建議、哪幾件工作碰到。
fn story(conn: &Connection, chore: i64) -> Result<String, StoreError> {
    let sql = "SELECT what, why, advice FROM chores WHERE id = ?1";
    let text = |r: &rusqlite::Row, n: usize| r.get(n).map(|t: String| one_line(&t));
    let (what, why, advice) = conn.query_row(sql, [chore], |r| {
        Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?))
    })?;
    Ok(format!(
        "{}。為什麼要處理：{}。建議：{}。碰到的：{}",
        unstopped(&what),
        unstopped(&why),
        unstopped(&advice),
        sources_told(conn, chore)?
    ))
}

/// 哪幾件工作碰到。
fn found_by(conn: &Connection, chore: i64) -> Result<Vec<JobId>, StoreError> {
    let sql = "SELECT DISTINCT job_id FROM leftovers WHERE chore_id = ?1 ORDER BY job_id";
    ids(conn, sql, [chore])
}

/// 寫進一批說明的來源：說明會寫進這個專案的 PR，別的專案的工作不寫是哪件（`small list` 只有本機看得到，照寫）。
fn sources_told(conn: &Connection, chore: i64) -> Result<String, StoreError> {
    let from = |same: &str| {
        let sql = format!(
            "SELECT DISTINCT j.id FROM leftovers l JOIN jobs j ON j.id = l.job_id JOIN chores c ON c.id = l.chore_id \
             WHERE c.id = ?1 AND j.project {same} c.project ORDER BY j.id"
        );
        ids(conn, &sql, [chore])
    };
    let mut all = Vec::new();
    for job in from("=")? {
        all.push(named(conn, job)?);
    }
    if !from("<>")?.is_empty() {
        all.push("別的專案的工作".to_string());
    }
    Ok(all.join("、"))
}

/// 哪幾件工作碰到：「工作 17、工作 18」。
fn sources(conn: &Connection, chore: i64) -> Result<String, StoreError> {
    let all = found_by(conn, chore)?;
    let all = all.into_iter().map(|job| named(conn, job));
    Ok(all.collect::<Result<Vec<_>, _>>()?.join("、"))
}

// ---- 一批的交代 ----

/// 一件剩事要改的檔在哪。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Theirs {
    /// 這個專案。
    No,
    /// 在這個別的專案，會收進那邊的清單。
    Moves(String),
    /// 在別的專案，歸不過去、交給使用者。
    Yours,
}

/// 交的一件剩事，是在說這一批裡的某一件：怎麼存。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fate {
    /// 沒做成，放回清單第幾件：剩事當場收掉。
    Back(i64),
    /// 不放回去（用指令拿掉過、從這個專案收回了，或已經換到別的專案、收不回來）：剩事當場劃掉，後面是那件怎麼了。
    Gone(i64, &'static str),
    /// 交給使用者的原因。
    Yours(&'static str),
}

/// 這一批交回來的，逐件記成做完、沒做成、不用做、交給使用者、這次沒動手；回每件剩事（照 `list` 的順序）怎麼存，
/// 沒有的照一般剩事存。每件帶著：要改的檔在別的專案時怎麼辦；說有人在做、程式查不過。
/// 每次都從頭算：交接會重做，照上一次的加下去會多算一次沒做成。
pub(super) fn account(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    list: &[(&SaidLeftover, Theirs, bool)],
    (done, skipped): (&[i64], &[i64]),
) -> Result<Vec<Option<Fate>>, StoreError> {
    let every = ids(
        tx,
        "SELECT chore_id FROM chore_batches WHERE job_id = ?1",
        [job],
    )?;
    let sql = format!("SELECT b.chore_id FROM chore_batches b WHERE {OWNED}");
    let mut twice = Vec::new();
    let owned = ids(tx, &sql, [job])?;
    let mut stays = Vec::new();
    for id in owned.iter().copied() {
        if removed(tx, id)? {
            continue;
        }
        let sql = "UPDATE chore_batches SET result = NULL WHERE job_id = ?1 AND chore_id = ?2";
        tx.execute(sql, [job, id])?;
        let about = || (list.iter()).filter(|(x, ..)| x.same_as == Some(id));
        let drop = about().find(|(x, ..)| x.kind == "drop");
        // 先前那次交接說要換到別的專案、已經收進那邊了，這次沒再這樣說：不處理就兩邊各一份。
        let moving = about().find_map(|(_, theirs, _)| match theirs {
            Theirs::Moves(to) => Some(to.as_str()),
            _ => None,
        });
        if !call_back(tx, now, (job, id), moving)? {
            mark(tx, job, id, "dropped")?;
            if let Some((_, to)) = copies(tx, id, (job, 0))?.first() {
                leave_for(tx, now, id, to)?;
            }
            stays.push(id);
            continue;
        }
        let how = named(tx, job)?;
        // 好幾件說同一號時，最需要人看的那種算數。
        if about()
            .any(|(x, theirs, doubted)| x.kind == "you" || *theirs == Theirs::Yours || *doubted)
        {
            mark(tx, job, id, "yours")?;
            set(tx, now, id, "yours", Some(&format!("{how} 交給使用者了")))?;
        } else if let Some(to) = moving {
            // 那件剩事照一般的收進那邊的清單，這邊不留第二份。
            mark(tx, job, id, "dropped")?;
            leave_for(tx, now, id, to)?;
        } else if about().any(|(x, ..)| x.kind != "drop") {
            mark(tx, job, id, "failed")?;
            if times(tx, id, "failed")? >= TWICE {
                twice.push(id);
                set(tx, now, id, "yours", Some(&format!("{how} 是第二次沒做成")))?;
            } else {
                set(tx, now, id, "open", None)?;
            }
        } else if let Some((x, ..)) = drop {
            mark(tx, job, id, "dropped")?;
            set(tx, now, id, "dropped", Some(&x.kind_why))?;
        } else if skipped.contains(&id) {
            mark(tx, job, id, "skipped")?;
            set(tx, now, id, "open", None)?;
        } else if done.contains(&id) {
            mark(tx, job, id, "done")?;
            set(tx, now, id, "done", Some(&format!("{how} 做完了")))?;
        } else {
            set(tx, now, id, "batch", None)?;
        }
    }
    let mut gone = Vec::new();
    let sql = format!("SELECT EXISTS (SELECT 1 FROM chores WHERE id = ?1 AND {CALLED_BACK})");
    for id in &every {
        if tx.query_row(&sql, [*id], |r| r.get(0))? {
            gone.push((*id, "已經從這個專案收回了"));
        } else if removed(tx, *id)? {
            gone.push((*id, "已經拿掉了"));
        }
    }
    let over = |id| gone.iter().find(|(g, _)| *g == id).map(|(_, over)| *over);
    Ok((list.iter())
        .map(|(x, theirs, _)| {
            let id = x.same_as.filter(|id| every.contains(id))?;
            match x.kind.as_str() {
                "ai" | "later" if over(id).is_some() => over(id).map(|over| Fate::Gone(id, over)),
                "ai" | "later" if stays.contains(&id) => {
                    Some(Fate::Gone(id, "已經換到別的專案的清單"))
                }
                // 已經進了更新的一批：那邊還在處理，再收進別的專案就兩份。
                "ai" if matches!(theirs, Theirs::Moves(_)) && !owned.contains(&id) => {
                    Some(Fate::Back(id))
                }
                "ai" | "later" if *theirs != Theirs::No => None,
                "ai" | "later" if twice.contains(&id) => {
                    Some(Fate::Yours("試了兩次沒做成，交給你看"))
                }
                "ai" | "later" => Some(Fate::Back(id)),
                _ => None,
            }
        })
        .collect())
}

/// 這一批結束了：還沒交代的放回清單，不算試過。
pub(super) fn ended(tx: &Transaction, now: Millis, job: JobId) -> Result<(), StoreError> {
    let sql = format!(
        "SELECT b.chore_id FROM chore_batches b JOIN chores c ON c.id = b.chore_id \
         WHERE b.result IS NULL AND c.state = 'batch' AND {OWNED}"
    );
    for id in ids(tx, &sql, [job])? {
        mark(tx, job, id, "skipped")?;
        set(tx, now, id, "open", None)?;
    }
    Ok(())
}

/// 這一批放棄了（`into` 是併進哪件），只動還沒交代的。沒按過〔開始〕的：裡面的都不做。開工之後的：多半是其中一件卡住，
/// 放回清單；同一件第二次就不再做。`unmerged`：其實沒合併，交接說做完的不算數；交給使用者、他還沒處理的也放回來，
/// 因為那件剩事同一筆被 `drop_unmerged` 記成不用做，不放回來就兩邊都沒有人管。
pub(super) fn given_up(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    into: Option<JobId>,
    unmerged: bool,
) -> Result<(), StoreError> {
    let sql = format!(
        "SELECT b.chore_id FROM chore_batches b \
         WHERE (b.result IS NULL OR (?2 AND (b.result = 'done' OR EXISTS (SELECT 1 FROM leftovers l \
         WHERE l.job_id = b.job_id AND l.same_as = b.chore_id AND l.how = ?3)))) AND {OWNED}"
    );
    let all = ids(tx, &sql, params![job, unmerged, UNMERGED])?;
    if all.is_empty() {
        return Ok(());
    }
    // 狀態讀不出來的當成開工了：放回清單，不默默丟掉。
    let locked = parse_state(&load(tx, job)?).map_or(true, |j| j.criteria.locked.is_some());
    let how = match into {
        Some(into) => Some(format!("併進{}", named(tx, into)?)),
        None => (!locked).then(|| format!("{} {NOT_BEGUN}", named(tx, job).unwrap_or_default())),
    };
    for id in all {
        if removed(tx, id)? {
            continue;
        }
        // 先前那次交接已經換到別的專案的：那邊會做，放回來就兩份。
        if let Some((_, to)) = copies(tx, id, (job, 0))?.first() {
            mark(tx, job, id, "dropped")?;
            leave_for(tx, now, id, to)?;
            continue;
        }
        if let Some(how) = &how {
            mark(tx, job, id, "dropped")?;
            set(tx, now, id, "dropped", Some(how))?;
            continue;
        }
        mark(tx, job, id, "abandoned")?;
        if times(tx, id, "abandoned")? >= TWICE {
            set(tx, now, id, "dropped", Some(GAVE_UP_TWICE))?;
        } else {
            set(tx, now, id, "open", None)?;
        }
    }
    Ok(())
}

// ---- 重新開啟一批 ----

/// 一批重新開啟時：接回哪幾件、標題、目的與說明換成什麼（空的是照原本的）。
#[derive(Debug, Default)]
pub(super) struct Again {
    picked: Vec<i64>,
    pub(super) title: Option<String>,
    pub(super) purpose: Option<String>,
    pub(super) about: Option<String>,
}

/// 工作 `job` 是一批的話，重新開啟時裡面哪幾件還要做；只讀。一件都沒有就回給人看的原因。不是一批的什麼都不換。
/// `itself`：接回自己，只收還歸它的（歸了更新一批的，它交代不到）；另開一件的，最後在哪一批放棄的都收。
/// `whole`：它或它從哪裡重新開啟來的有一件是做完的：使用者要的是整批重來，說明照抄，沒有可接的也照樣開。
pub(super) fn again(
    tx: &Transaction,
    job: JobId,
    title: &str,
    itself: bool,
    whole: bool,
) -> Result<Result<Again, String>, StoreError> {
    let sql = format!(
        "SELECT c.id, c.state, {OVER}, c.how, n.job_id, n.result FROM chore_batches b JOIN chores c ON c.id = b.chore_id \
         JOIN chore_batches n ON n.chore_id = c.id \
         AND n.job_id = (SELECT max(m.job_id) FROM chore_batches m WHERE m.chore_id = c.id) \
         WHERE b.job_id = ?1 ORDER BY c.id"
    );
    type Found = (
        i64,
        String,
        Option<String>,
        Option<String>,
        JobId,
        Option<String>,
    );
    let mut stmt = tx.prepare(&sql)?;
    let all = stmt
        .query_map([job], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?
        .collect::<Result<Vec<Found>, _>>()?;
    let (mut picked, mut gone) = (Vec::new(), Vec::new());
    for (id, state, over, how, last, result) in &all {
        let at = named(tx, *last)?;
        // 整句比對：AI 說不用做、你用指令拿掉的理由，也可能用同樣幾個字收尾。
        let given_up = state == "dropped"
            && match how.as_deref() {
                Some(GAVE_UP_TWICE) => result.as_deref() == Some("abandoned"),
                // 編號可能是放棄之後才補上的，兩種寫法都認。
                Some(how) => [at.clone(), format!("工作 {last}")]
                    .iter()
                    .any(|at| how == format!("{at} {NOT_BEGUN}")),
                None => false,
            };
        let can = state == "open" || given_up;
        match over {
            _ if can && (!itself || *last == job) => picked.push(*id),
            _ if can => gone.push(format!("清單 {id} 在{at} 那一批，從那件重新開啟")),
            Some(over) if state != "batch" => gone.push(format!("清單 {id} {over}")),
            _ => gone.push(format!("清單 {id} 在{at} 那一批裡")),
        }
    }
    if all.is_empty() || whole {
        return Ok(Ok(Again {
            picked,
            ..Again::default()
        }));
    }
    if picked.is_empty() {
        let gone = gone.join("、");
        return Ok(Err(format!("裡面的都不用這件做了：{gone}")));
    }
    let (new, about) = batch_words(tx, &picked)?;
    // 使用者改過的標題留著。
    let ours = (1..=all.len()).any(|n| title == batch_title(n));
    Ok(Ok(Again {
        picked,
        title: ours.then(|| new.clone()),
        purpose: Some(new),
        about: Some(about),
    }))
}

/// `again` 挑出來的接到工作 `to`（自己，或另開的那件）：從清單上拿走，不會又被湊進別批。舊那幾批的列不動。
pub(super) fn taken_up(
    tx: &Transaction,
    now: Millis,
    to: JobId,
    again: &Again,
) -> Result<(), StoreError> {
    for id in &again.picked {
        put_in(tx, now, to, *id)?;
    }
    Ok(())
}

// ---- 讀 ----

/// 清單上還沒清掉的，照專案、號碼排。
pub(in crate::store) fn list(conn: &Connection, now: Millis) -> Result<Vec<ChoreRow>, StoreError> {
    let sql = "SELECT id, project, what, note, state = 'batch', \
         (SELECT max(job_id) FROM chore_batches b WHERE b.chore_id = chores.id), since \
         FROM chores WHERE state IN ('open', 'batch') ORDER BY project, id";
    let mut stmt = conn.prepare(sql)?;
    type Found = (
        i64,
        String,
        String,
        Option<String>,
        bool,
        Option<JobId>,
        Millis,
    );
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get(6)?,
        ))
    })?;
    let mut why: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut out = Vec::new();
    for row in rows {
        let (id, project, what, note, batched, job, since): Found = row?;
        let status = if let (true, Some(job)) = (batched, job) {
            format!("這一批，{}", named(conn, job)?)
        } else if job.is_some() && now < since + FULL_AFTER {
            format!(
                "已移回清單，放置滿三天（{}）後再建立工作",
                day(since + FULL_AFTER)
            )
        } else {
            if !why.contains_key(&project) {
                why.insert(project.clone(), why_not(conn, now, &project)?);
            }
            let waits = why.get(&project).cloned().flatten();
            waits.or(note).unwrap_or_else(|| "即將建立工作".to_string())
        };
        out.push(ChoreRow {
            id,
            from: sources(conn, id)?,
            sources: found_by(conn, id)?,
            job: job.filter(|_| batched),
            project,
            what,
            status,
        });
    }
    Ok(out)
}

/// 給 AI 看的：（號, 內容）。`mine` 是真的列這一批的，否則列同專案清單上還沒清掉、不在這一批的，
/// 加上最近用指令拿掉的：不列的話，又碰到時會當成新的一件。
pub(in crate::store) fn told(
    conn: &Connection,
    now: Millis,
    job: JobId,
    project: &str,
    mine: bool,
) -> Result<Vec<(i64, String)>, StoreError> {
    let sql = if mine {
        format!(
            "SELECT b.chore_id FROM chore_batches b WHERE {OWNED} AND ?2 <> '' AND ?3 > 0 ORDER BY b.chore_id"
        )
    } else {
        format!(
            "SELECT id FROM chores WHERE project = ?2 AND (state IN ('open', 'batch') OR ({REMOVED} AND settled_at > ?3)) \
             AND id NOT IN (SELECT chore_id FROM chore_batches WHERE job_id = ?1) ORDER BY id"
        )
    };
    let all = ids(conn, &sql, params![job, project, now - TELL_REMOVED])?.into_iter();
    all.map(|id| {
        let sql = format!("SELECT what, why, iif({REMOVED}, how, NULL) FROM chores WHERE id = ?1");
        let text = conn.query_row(&sql, [id], |r| {
            let (what, why): (String, String) = (r.get(0)?, r.get(1)?);
            let text = format!("{}（{}）", one_line(&what), one_line(&why));
            let how: Option<String> = r.get(2)?;
            let why = how
                .as_deref()
                .and_then(|h| TAKEN_OFF.iter().find_map(|t| h.strip_prefix(t)));
            Ok(match why.filter(|_| !mine) {
                Some(why) => format!(
                    "{text}。拿掉過：{}。又碰到照樣寫這個號，不會再做",
                    unstopped(why)
                ),
                None => text,
            })
        })?;
        Ok((id, text))
    })
    .collect()
}
