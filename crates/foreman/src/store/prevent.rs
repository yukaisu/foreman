//! 避免再犯：存每件工作結束前交的「以後怎麼防」、記誰結束了還沒答到、你怎麼決定、開成的工作做完之後結不結案。
//! 是 `apply.rs` 的子模組，只收寫入那條開好的連線；讀與合不合格在 `prevent_rows.rs`。
//!
//! ```text
//! 交接（結論）那格交答案 → save：一種事一筆，同一種併成一筆 → 記這件答過了
//! 工作變成做完／取消（write）→ ended：沒答過 → 記欠答，或跟著接手那件；開成的那件結束 → 結案或回到等你決定
//! 巡查 → open_ask：替一件欠答的開補答 → 答了記到原本那件；它停下等人 → ask_stuck：記成補不到、收掉自己
//! ```
//!
//! 刻意這樣，改之前先讀：
//! - `ended` 只記欠答、不拒絕：升級前走過交接、升級後才結束的工作，拒絕會讓它出不去。真的擋的是交接那一格過不了（`save`）。
//! - 記成 `with`（跟著接手那件一起答）的，指到的那件一定還沒答、也還沒結束。會讓這句不成立的三處都在這裡處理：
//!   接手那件答了（`save`）、結束了（`ended`）、又併進別件（也是 `ended`）。
//!   拿掉任一處 `tests/prevent_owed.rs` 的 `every_ended_job_has_an_answer_or_a_debt` 會紅。
//! - 一筆只有你決定了才離開「等你決定」：這裡沒有任何到期、自動刪除。
//! - 已結案的檢查、寫好的規則又發生，表示沒擋住，回到等你決定；規則在你重新決定之前照舊附給 AI（`shared_rules`），
//!   不因為擋不完就先拿掉。你說「不要」的、還在做的只加次數。
//! - 擋不擋得住只看審程式那格最後一次的逐條判定，不看交接那格：那時已經合併，看不到檢查紅。
//!   程式不自己放壞例子去跑：每個專案的檢查寫法不同，不知道該放什麼。
//! - 工作裡的 AI 不能替你決定（`who.rs`）；編輯器裡的 AI 代你記的一定要附你的原話。

use super::*;
use crate::store::prevent_rows::{
    ASK_TABLE, Evidence, LINK, Prevented, SeenNew, asked, count, rule_line,
};
use crate::store::probe;
use crate::store::risk;
use foreman_core::criteria::{Verdict as Met, problem, same};
use foreman_core::said::REVIEW;
use foreman_core::table::{Body, Step};
use serde::{Deserialize, Serialize};

/// 做成檢查開哪一種工作：會先停下給你看方向與計畫的那種。小修不准改檢查腳本，檢查寫錯又會讓之後每件都誤紅。
pub const CHECK_TABLE: &str = "code-change";

/// 做成檢查的那件一定要有的完成條件。
pub const CHECK_MUST: &str =
    "故意放一個會犯這種錯的例子，檢查會紅，而且寫得出是哪裡；拿掉那個例子就過。";

/// 只跟一個專案有關的規則，那件小修一定要有的完成條件。
pub fn rule_must(text: &str) -> String {
    format!("專案最上層的 `CLAUDE.md` 有這一句，一字不差：『{text}』")
}

const CAME_BACK: &str = "處理後再次發生";

/// 規則寫到哪。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleAt {
    /// 只跟一個專案有關：開小修寫進它的 `CLAUDE.md`。沒寫哪個專案就用發生過的那一個。
    Project(Option<String>),
    /// 每個專案都用得到：之後派的每一個 AI 都收到。
    All,
}

/// 人對「避免再犯」做的。`rev` 是他看到的是第幾次改過的樣子，沒給不比（指令）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PreventWrite {
    /// `mainline`：開出來的工作掛哪條主線；沒給照 `stream_for` 的順序取。
    Check {
        item: i64,
        rev: Option<i64>,
        project: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mainline: Option<String>,
    },
    Rule {
        item: i64,
        rev: Option<i64>,
        text: String,
        at: RuleAt,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mainline: Option<String>,
    },
    No {
        item: i64,
        rev: Option<i64>,
        why: String,
    },
    /// 拿回來重新決定：只收「不要」與每個專案都用得到的規則。
    Back {
        item: i64,
        rev: Option<i64>,
    },
    /// 漏併的併起來：`from` 併進 `into`。
    Merge {
        from: i64,
        into: i64,
    },
    /// 併錯的拆開：把這一次發生自己開成一筆。
    Split {
        seen: i64,
    },
    /// 從檔案送進來（舊看板、第一批）；有一筆不合格就整份不收。
    Add {
        seen: Vec<SeenNew>,
    },
    /// 補不到的那件：再補答一次、不用補。
    Again {
        job: JobId,
    },
    Waive {
        job: JobId,
    },
}

impl PreventWrite {
    /// 是不是在替使用者決定：編輯器裡的 AI 要附他的原話。併起來要看併進哪一筆，在 `write` 裡判。
    fn decides(&self) -> bool {
        match self {
            PreventWrite::Check { .. }
            | PreventWrite::Rule { .. }
            | PreventWrite::No { .. }
            | PreventWrite::Back { .. }
            | PreventWrite::Waive { .. } => true,
            PreventWrite::Merge { .. }
            | PreventWrite::Split { .. }
            | PreventWrite::Add { .. }
            | PreventWrite::Again { .. } => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreventAct {
    pub what: PreventWrite,
    pub said: Option<Words>,
    pub by: By,
    /// 編輯器裡的 AI 下的。
    pub editor: bool,
}

/// 做完之後。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreventDone {
    /// 動到的那一筆與它的標題（補答那兩種是那件工作的標題）。
    pub item: Option<i64>,
    pub title: String,
    /// 開出來的工作。
    pub opened: Option<JobId>,
    /// 從檔案送進來的，照檔裡的順序。
    pub added: Vec<Added>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Added {
    pub item: i64,
    pub title: String,
    pub how: AddedHow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddedHow {
    New,
    /// 併進現有的一筆。
    Joined,
    /// 送過了，什麼都沒寫。
    Had,
}

fn no<T>(why: impl Into<String>) -> Result<T, StoreError> {
    Err(StoreError::PreventRefused(why.into()))
}

fn json(v: &impl Serialize) -> Result<String, StoreError> {
    serde_json::to_string(v).map_err(json_error)
}

fn answered(tx: &Connection, job: JobId) -> Result<bool, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM prevent_answers WHERE job_id = ?1)";
    Ok(tx.query_row(sql, [job], |r| r.get(0))?)
}

/// 這件結束前要不要答。步驟表讀不回來的當成要：寧可多問一次，不能不聲不響漏掉。
fn job_asked(tx: &Transaction, job: JobId) -> Result<bool, StoreError> {
    let sql = "SELECT fingerprint FROM jobs WHERE id = ?1";
    let fp: String = tx.query_row(sql, [job], |r| r.get(0))?;
    match frozen(tx, &fp) {
        Ok(f) => Ok(asked(&f.table)),
        Err(StoreError::BadSnapshot(_) | StoreError::NoSuchSnapshot(_)) => Ok(true),
        Err(e) => Err(e),
    }
}

/// 併進 `into` 的能不能跟著它一起答：它要答、還沒答、還沒結束。
fn can_follow(tx: &Transaction, into: JobId) -> Result<bool, StoreError> {
    let sql =
        "SELECT EXISTS (SELECT 1 FROM jobs WHERE id = ?1 AND status NOT IN ('done', 'cancelled'))";
    let going: bool = tx.query_row(sql, [into], |r| r.get(0))?;
    Ok(going && !answered(tx, into)? && job_asked(tx, into)?)
}

/// 這一格要不要交這一題：交剩下的事的格子就在那格問，加上補答那張表。不寫進步驟表：已經凍結的舊工作才問得到。
pub fn asks_here(table: &Table, step: &Step) -> bool {
    (asked(table) && step.gives_leftovers()) || is_ask(table)
}

fn is_ask(table: &Table) -> bool {
    table.name == ASK_TABLE
}

/// 存第 `run` 次執行交的答案，跟收下結果同一筆交易；只在說「過」時叫。沒交就整筆拒絕：工人會先請它補，這裡是底線。
pub(super) fn save(
    tx: &Transaction,
    now: Millis,
    (job, run): (JobId, i64),
    table: &Table,
    said: Option<&Prevented>,
) -> Result<(), StoreError> {
    let Some(said) = said else {
        return Err(StoreError::Db(format!(
            "工作 {job} 第 {run} 次執行回報通過，卻未回答預防措施：不予接受"
        )));
    };
    if said.not_asked || said.gave_up {
        return Ok(());
    }
    let (of, how) = if is_ask(table) {
        let sql = "SELECT job_id FROM prevent_owed WHERE ask_job = ?1";
        let of: Option<JobId> = tx.query_row(sql, [job], |r| r.get(0)).optional()?;
        // 補答到一半你按了〔無需補答〕這類：那件已經不欠了，答案沒有地方放。
        let Some(of) = of else { return Ok(()) };
        (of, "asked")
    } else {
        (job, "step")
    };
    let project: String =
        tx.query_row("SELECT project FROM jobs WHERE id = ?1", [of], |r| r.get(0))?;
    let mut written = Vec::new();
    for one in &said.items {
        let one = SeenNew {
            project: Some(project.clone()),
            from: None,
            at: None,
            ..one.clone()
        };
        see(tx, now, Some(of), &one, &mut written)?;
    }
    let over = (!said.passed_over.is_empty())
        .then(|| json(&said.passed_over))
        .transpose()?;
    tx.execute(
        "INSERT OR REPLACE INTO prevent_answers (job_id, run, at, how, none_why, passed_over) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![of, run, now, how, said.none_why, over],
    )?;
    tx.execute("DELETE FROM prevent_owed WHERE job_id = ?1", [of])?;
    // 題目列到的那幾件一起答掉了；派工之後才併進來、題目沒列到的各自補問。
    for id in with(tx, of)? {
        if said.covers.contains(&id) {
            tx.execute(
                "INSERT OR REPLACE INTO prevent_answers (job_id, run, at, how, with_job) \
                 VALUES (?1, ?2, ?3, 'with', ?4)",
                params![id, run, now, of],
            )?;
            tx.execute("DELETE FROM prevent_owed WHERE job_id = ?1", [id])?;
        } else {
            owe(tx, now, id)?;
        }
    }
    Ok(())
}

/// 跟著 `job` 一起答的那幾件。
fn with(tx: &Transaction, job: JobId) -> Result<Vec<JobId>, StoreError> {
    let mut stmt = tx.prepare(
        "SELECT job_id FROM prevent_owed WHERE state = 'with' AND with_job = ?1 ORDER BY job_id",
    )?;
    let rows = stmt.query_map([job], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 記成等著在背景補問。
fn owe(tx: &Transaction, now: Millis, job: JobId) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO prevent_owed (job_id, state, at) VALUES (?1, 'todo', ?2) ON CONFLICT (job_id) \
         DO UPDATE SET state = 'todo', with_job = NULL, ask_job = NULL, why = NULL, at = ?2",
        params![job, now],
    )?;
    Ok(())
}

/// 記成跟著 `into` 一起答；`into` 已經答過、結束、或不用答的，改成各自補問。
fn follow(tx: &Transaction, now: Millis, job: JobId, into: JobId) -> Result<(), StoreError> {
    if !can_follow(tx, into)? {
        return owe(tx, now, job);
    }
    tx.execute(
        "INSERT INTO prevent_owed (job_id, state, with_job, at) VALUES (?1, 'with', ?2, ?3) ON CONFLICT (job_id) \
         DO UPDATE SET state = 'with', with_job = ?2, ask_job = NULL, why = NULL, at = ?3",
        params![job, into, now],
    )?;
    Ok(())
}

/// 一件工作剛變成做完或取消（`write` 寫好、歷史也記了之後叫）。`into` 是這次併進哪件。
pub(super) fn ended(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    state: &Job,
    into: Option<JobId>,
) -> Result<(), StoreError> {
    settle_became(tx, now, job, state, into)?;
    // 補答那件自己被收掉（你放棄了它）：原本那件列成補不到，不然永遠停在「補答中」。
    tx.execute(
        "UPDATE prevent_owed SET state = 'failed', why = '補答工作已放棄' \
         WHERE ask_job = ?1 AND state = 'running'",
        [job],
    )?;
    let quiet = answered(tx, job)?;
    if !quiet && job_asked(tx, job)? {
        if reopen::never_began(tx, job, state)?.is_some() {
            tx.execute(
                "INSERT INTO prevent_answers (job_id, at, how) VALUES (?1, ?2, 'never')",
                params![job, now],
            )?;
        } else if let Some(into) = into {
            follow(tx, now, job, into)?;
        } else {
            owe(tx, now, job)?;
        }
    }
    // 跟著它的：它併進別件就改跟那件，不然各自補問。
    for id in with(tx, job)? {
        match into {
            Some(into) => follow(tx, now, id, into)?,
            None => owe(tx, now, id)?,
        }
    }
    Ok(())
}

/// 接回從沒開始過的那件：它「沒開始過」那列不算數了。
pub(super) fn taken_up(tx: &Transaction, job: JobId) -> Result<(), StoreError> {
    tx.execute(
        "DELETE FROM prevent_answers WHERE job_id = ?1 AND how = 'never'",
        [job],
    )?;
    Ok(())
}

/// 替一件欠答的開補答工作（巡查叫）。已經有一件在跑、那件不欠了回 `None`。
pub(in crate::store) fn open_ask(
    conn: &mut Connection,
    now: Millis,
    job: JobId,
    snapshot: Snapshot,
) -> Result<Option<JobId>, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let sql = "SELECT j.project, j.title, j.stream FROM prevent_owed o JOIN jobs j ON j.id = o.job_id \
         WHERE o.job_id = ?1 AND o.state = 'todo' \
         AND NOT EXISTS (SELECT 1 FROM prevent_owed WHERE state = 'running')";
    let found: Option<(String, String, Option<String>)> = tx
        .query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let Some((project, title, stream)) = found else {
        return Ok(None);
    };
    // 補答接被補答那件自己的主線；那條後來不在了，交給 `write_job` 照專案找。子專案帶那件挑過的。
    let stream = super::mainline::inherited(&tx, stream.as_deref())?;
    // 補答的表是剛在記憶體裡凍結的，資料檔可能還沒有這一份：直接解開手上這份看。
    let leads = snapshot::thaw(&snapshot.fingerprint, snapshot.body.as_bytes())
        .is_ok_and(|f| f.table.leads());
    let sub = super::subproject::inherited(&tx, job, &project, leads)?;
    let new = NewJob {
        project,
        title: format!("補問預防措施：{title}"),
        snapshot,
        given: BTreeMap::new(),
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        opening: Opening::StartNow,
        stream,
        by: By::Program,
        brief: Brief {
            purpose: Words::new("此工作已結束，尚未回答如何預防同樣的錯誤：請補答。"),
            came_from: Some(job),
            sub,
            ..Brief::default()
        },
    };
    let ask = match crate::store::writer::insert_job_in(&tx, now, &new) {
        // 認不出主線不會自己好：記成補不到、列進「沒補答到」，不每 10 分鐘重試。
        // 拿掉這段 tests/prevent_owed.rs 的 `no_mainline_is_listed_not_retried` 會紅。
        Err(e @ StoreError::NoMainline { .. }) => {
            let why = format!("無法辨識主線，無法建立補答：{e}");
            tx.execute(
                "UPDATE prevent_owed SET state = 'failed', why = ?1, at = ?2 WHERE job_id = ?3",
                params![why, now, job],
            )?;
            tx.commit()?;
            return Ok(None);
        }
        other => other?,
    };
    tx.execute(
        "UPDATE prevent_owed SET state = 'running', ask_job = ?1, at = ?2 WHERE job_id = ?3",
        params![ask, now, job],
    )?;
    tx.commit()?;
    Ok(Some(ask))
}

/// 補答的那件停下等人：同一筆記成補不到、把它收掉，不放進「需要你處理」。回收掉之後的樣子。
pub(super) fn ask_stuck(
    tx: &Transaction,
    now: Millis,
    job: JobId,
) -> Result<Option<Applied>, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM prevent_owed WHERE ask_job = ?1 AND state = 'running')";
    if !tx.query_row(sql, [job], |r| r.get::<_, bool>(0))? {
        return Ok(None);
    }
    let row = load(tx, job)?;
    let why = match parse_state(&row)?.status {
        Status::WaitingYou {
            why: Why::Failed { reason } | Why::Broken { reason, .. },
            ..
        } => reason,
        Status::WaitingYou { .. } => "已停止，等待處理".to_string(),
        _ => return Ok(None),
    };
    tx.execute(
        "UPDATE prevent_owed SET state = 'failed', why = ?1 WHERE ask_job = ?2",
        params![why, job],
    )?;
    let reason = Words::new(&format!("無法補答，已列入「避免再犯」的未補答：{why}"));
    let reason = reason.ok_or_else(|| StoreError::Db("原因為空".to_string()))?;
    let gone = plan_move(tx, now, &row, &Move::Drop { reason });
    checked(tx, now, job, Actor::Program, &row, gone).map(Some)
}

/// 一種事，寫入要看的那幾欄。
struct Item {
    id: i64,
    title: String,
    state: String,
    rule_at: Option<String>,
    decided_at: Option<Millis>,
}

/// 併掉的跟著走到現在那一筆。
fn item(tx: &Transaction, id: i64) -> Result<Option<Item>, StoreError> {
    let sql = "WITH RECURSIVE up (id, into_id) AS (SELECT id, merged_into FROM prevent_items WHERE id = ?1 \
         UNION SELECT p.id, p.merged_into FROM up JOIN prevent_items p ON p.id = up.into_id) \
         SELECT i.id, i.title, i.state, i.rule_at, i.decided_at FROM up JOIN prevent_items i ON i.id = up.id \
         WHERE i.merged_into IS NULL";
    let found = tx.query_row(sql, [id], |r| {
        Ok(Item {
            id: r.get(0)?,
            title: r.get(1)?,
            state: r.get(2)?,
            rule_at: r.get(3)?,
            decided_at: r.get(4)?,
        })
    });
    Ok(found.optional()?)
}

/// 你看到的那一筆：併掉的、改過的（`rev` 不同）都算畫面過期。
fn picked_item(tx: &Transaction, id: i64, rev: Option<i64>) -> Result<Item, StoreError> {
    let found = item(tx, id)?.ok_or(StoreError::NoSuchPrevent(id))?;
    let now: i64 = tx.query_row(
        "SELECT rev FROM prevent_items WHERE id = ?1",
        [found.id],
        |r| r.get(0),
    )?;
    if found.id != id || rev.is_some_and(|rev| rev != now) {
        return Err(StoreError::PreventStale(id));
    }
    Ok(found)
}

/// 記一次發生：併進同一種的那筆，沒有就開新的一筆。同一件工作重交的換掉原本那次，次數不變。
/// `written` 是這一次交的、已經寫好的那幾列：同一次交的兩筆指到同一筆時（派工之後那兩種剛好被併起來）各留一列，不互相蓋掉。
fn see(
    tx: &Transaction,
    now: Millis,
    job: Option<JobId>,
    s: &SeenNew,
    written: &mut Vec<i64>,
) -> Result<Added, StoreError> {
    let mut into = match s.same_as {
        Some(id) => item(tx, id)?,
        None => None,
    };
    if into.is_none()
        && let Some(job) = job
    {
        // 重做交接時沒說是同一種、標題卻一樣：就是自己上次交的那筆。
        let sql = "SELECT item_id FROM prevent_seen WHERE job_id = ?1 AND title = ?2 LIMIT 1";
        let mine: Option<i64> = tx
            .query_row(sql, params![job, s.title], |r| r.get(0))
            .optional()?;
        into = match mine {
            Some(id) => item(tx, id)?,
            None => None,
        };
    }
    let at = s.at.unwrap_or(now);
    let (to, how) = match &into {
        Some(i) => (i.id, AddedHow::Joined),
        None => (new_item(tx, now, s)?, AddedHow::New),
    };
    let before: Option<i64> = match job {
        Some(job) => {
            let sql = "SELECT id FROM prevent_seen WHERE item_id = ?1 AND job_id = ?2 ORDER BY id";
            let mut stmt = tx.prepare(sql)?;
            let mine = stmt.query_map([to, job], |r| r.get(0))?;
            let mine = mine.collect::<Result<Vec<i64>, _>>()?;
            mine.into_iter().find(|id| !written.contains(id))
        }
        None => None,
    };
    let evidence = json(&s.evidence)?;
    if let Some(id) = before {
        tx.execute(
            "UPDATE prevent_seen SET title = ?1, happened = ?2, again = ?3, proposal = ?4, make = ?5, scope = ?6, \
             evidence = ?7 WHERE id = ?8",
            params![s.title, s.happened, s.again, s.proposal, s.make, s.scope, evidence, id],
        )?;
        written.push(id);
    } else {
        tx.execute(
            "INSERT INTO prevent_seen (item_id, job_id, from_code, project, at, title, happened, again, proposal, \
             make, scope, evidence) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                to, job, s.from, s.project, at, s.title, s.happened, s.again, s.proposal, s.make, s.scope, evidence
            ],
        )?;
        written.push(tx.last_insert_rowid());
        if let Some(i) = &into {
            happened_again(tx, now, i, at)?;
        }
    }
    refresh(tx, to)?;
    let title = into.map_or_else(|| s.title.clone(), |i| i.title);
    Ok(Added {
        item: to,
        title,
        how,
    })
}

fn new_item(tx: &Transaction, now: Millis, s: &SeenNew) -> Result<i64, StoreError> {
    tx.execute(
        "INSERT INTO prevent_items (title, make, scope, again, proposal, state, waiting_since) \
         VALUES (?1, ?2, ?3, ?4, ?5, 'open', ?6)",
        params![s.title, s.make, s.scope, s.again, s.proposal, now],
    )?;
    Ok(tx.last_insert_rowid())
}

/// 建議、以後哪裡會再犯照最近一次寫的；版本加一。
fn refresh(tx: &Transaction, id: i64) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE prevent_items SET rev = rev + 1, (make, scope, again, proposal) = \
         (SELECT make, scope, again, proposal FROM prevent_seen WHERE item_id = ?1 ORDER BY at DESC, id DESC LIMIT 1) \
         WHERE id = ?1",
        [id],
    )?;
    Ok(())
}

/// 決定過的又發生：已結案的檢查、寫好的規則回到等你決定；決定之前就發生過的（舊看板補送的）不算。
fn happened_again(tx: &Transaction, now: Millis, i: &Item, at: Millis) -> Result<(), StoreError> {
    let done = matches!(i.state.as_str(), "closed" | "rule");
    if done && i.decided_at.is_none_or(|d| at >= d) {
        reopen_item(tx, now, i.id, CAME_BACK, true)?;
    }
    Ok(())
}

/// 回到等你決定。`keep`：每個專案都用得到的規則先照舊附著，等你重新決定（見檔頭）。
fn reopen_item(
    tx: &Transaction,
    now: Millis,
    id: i64,
    note: &str,
    keep: bool,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE prevent_items SET state = 'open', waiting_since = ?1, note = ?2, rev = rev + 1, \
         became_job = NULL, must = NULL, proof = NULL, project = NULL, said = NULL, by_editor = 0, \
         text = CASE WHEN ?4 AND rule_at = 'all' THEN text END, \
         rule_at = CASE WHEN ?4 AND rule_at = 'all' THEN rule_at END WHERE id = ?3",
        params![now, note, id, keep],
    )?;
    Ok(())
}

/// 開成的那件結束了：擋得住就結案（規則就算寫好了），不然回到等你決定並寫原因。
fn settle_became(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    state: &Job,
    into: Option<JobId>,
) -> Result<(), StoreError> {
    let code = crate::store::codes::code_of(tx, job)?;
    let name = crate::store::codes::label(job, code.as_deref());
    let sql = "SELECT id, must, rule_at FROM prevent_items WHERE became_job = ?1 AND state = 'job'";
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt.query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let all = rows.collect::<Result<Vec<(i64, String, Option<String>)>, _>>()?;
    for (id, must, rule_at) in all {
        let proven = match (&state.status, into) {
            (Status::Done, _) => proof_of(tx, job, state, &must)?,
            (_, Some(into)) => {
                let code = crate::store::codes::code_of(tx, into)?;
                let into = crate::store::codes::label(into, code.as_deref());
                Err(format!("已併入工作 {into}，該工作不一定處理此項"))
            }
            _ => {
                let sql = "SELECT dropped_reason FROM jobs WHERE id = ?1";
                let why: Option<String> = tx.query_row(sql, [job], |r| r.get(0))?;
                Err(format!(
                    "已放棄：{}",
                    why.as_deref().unwrap_or("未說明原因")
                ))
            }
        };
        match proven {
            Ok(proof) => {
                let state = if rule_at.is_some() { "rule" } else { "closed" };
                tx.execute(
                    "UPDATE prevent_items SET state = ?1, proof = ?2, rev = rev + 1 WHERE id = ?3",
                    params![state, proof, id],
                )?;
            }
            Err(why) => reopen_item(tx, now, id, &format!("工作 {name} {why}"), false)?,
        }
    }
    Ok(())
}

/// 審程式那格最後一次的逐條判定裡，`must` 那一條達到沒有：達到回證據，沒有回為什麼。
fn proof_of(
    tx: &Transaction,
    job: JobId,
    state: &Job,
    must: &str,
) -> Result<Result<String, String>, StoreError> {
    let has = |items: &[String]| items.iter().any(|i| same(must, i));
    if !(state.criteria.locked.as_ref()).is_some_and(|l| has(&l.items)) {
        return Ok(Err("已完成，但必要的完成條件已被移除".to_string()));
    }
    // 歷史從頭走一遍：每一版條件的全文、審程式那格進過的每一次。換過步驟表就跟著換表。
    let sql = "SELECT note FROM history WHERE job_id = ?1 ORDER BY seq";
    let mut stmt = tx.prepare(sql)?;
    let notes = stmt
        .query_map([job], |r| r.get::<_, String>(0))?
        .map(|n| serde_json::from_str::<Note>(&n?).map_err(json_error))
        .collect::<Result<Vec<Note>, StoreError>>()?;
    let first = notes.iter().find_map(|n| match n {
        Note::TableSwitched { from, .. } => Some(from.clone()),
        _ => None,
    });
    let fp = match first {
        Some(fp) => fp,
        None => load(tx, job)?.fingerprint,
    };
    let mut table = frozen(tx, &fp)?.table;
    let mut versions: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    let mut reviewed: Vec<u64> = Vec::new();
    for n in notes {
        match n {
            Note::TableSwitched { to, .. } => table = frozen(tx, &to)?.table,
            Note::CriteriaLocked { version, items, .. }
            | Note::CriteriaChanged { version, items, .. } => {
                versions.insert(version, items);
            }
            Note::Entered { step, run, .. } if table.steps.get(step).is_some_and(judges_code) => {
                reviewed.push(run);
            }
            _ => {}
        }
    }
    // `judged_json` 寫的樣子。
    #[derive(Deserialize)]
    struct Returned {
        judged: Option<JudgedRow>,
    }
    #[derive(Deserialize)]
    struct JudgedRow {
        version: u32,
        checks: Vec<CheckRow>,
    }
    #[derive(Deserialize)]
    struct CheckRow {
        verdict: Met,
        evidence: String,
    }
    let sql = "SELECT returned FROM runs WHERE job_id = ?1 AND run = ?2";
    for run in reviewed.into_iter().rev() {
        let found = tx.query_row(sql, params![job, sql_int(run)?], |r| {
            r.get::<_, Option<String>>(0)
        });
        let Some(text) = found.optional()?.flatten() else {
            continue;
        };
        let Some(judged) = serde_json::from_str::<Returned>(&text)
            .map_err(json_error)?
            .judged
        else {
            continue;
        };
        let items = versions.get(&judged.version).map_or(&[][..], Vec::as_slice);
        let check = (items.iter().zip(&judged.checks)).find(|(i, _)| same(must, i));
        return Ok(match check {
            Some((_, c)) if c.verdict == Met::Met => Ok(c.evidence.clone()),
            Some((_, c)) => Err(format!(
                "已完成，但審查 AI 判定該條件未達成：{}",
                c.evidence
            )),
            None => Err("已完成，但審查 AI 判定時尚無該條件".to_string()),
        });
    }
    Ok(Err("已完成，但該條件未經審查 AI 判定".to_string()))
}

/// 審程式的格子：交審查、又逐條判完成條件的。審計畫那格不判條件，交接那格不交審查。
fn judges_code(s: &Step) -> bool {
    matches!(&s.body, Body::Ai { gives, checks_criteria: true, .. } if gives.iter().any(|g| g == REVIEW))
}

/// 人（網頁、指令）做的。
pub(in crate::store) fn write(
    conn: &mut Connection,
    now: Millis,
    act: &PreventAct,
) -> Result<PreventDone, StoreError> {
    // 拿掉 tests/cli_prevent.rs「代記決定沒附原話」會紅。
    if act.editor && act.what.decides() && act.said.is_none() {
        return no("編輯器裡的 AI 代使用者記決定，要用 --said 附他的原話");
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let one = |i: Item, opened: Option<JobId>| PreventDone {
        item: Some(i.id),
        title: i.title,
        opened,
        added: Vec::new(),
    };
    let done = match &act.what {
        PreventWrite::Check {
            item,
            rev,
            project,
            mainline,
        } => {
            let i = to_decide(&tx, *item, *rev)?;
            let project = project_for(&tx, i.id, project.as_deref())?;
            let stream = stream_for(&tx, i.id, &project, mainline.as_deref())?;
            let job = open_check(&tx, now, &i, (&project, stream), act.by)?;
            let set = "state = 'job', became_job = ?2, must = ?3, project = ?4, text = NULL, rule_at = NULL";
            decide(&tx, now, act, i.id, set, &[&job, &CHECK_MUST, &project])?;
            one(i, Some(job))
        }
        PreventWrite::Rule {
            item,
            rev,
            text,
            at,
            mainline,
        } => {
            let i = to_decide(&tx, *item, *rev)?;
            let text = rule_line(text).or_else(no)?;
            match at {
                RuleAt::All => {
                    let set = "state = 'rule', text = ?2, rule_at = 'all', project = NULL";
                    decide(&tx, now, act, i.id, set, &[&text])?;
                    one(i, None)
                }
                RuleAt::Project(project) => {
                    let project = project_for(&tx, i.id, project.as_deref())?;
                    let must = rule_must(&text);
                    let stream = stream_for(&tx, i.id, &project, mainline.as_deref())?;
                    let job = open_rule(&tx, now, &i, (&project, stream), &text, act.by)?;
                    let set = "state = 'job', became_job = ?2, must = ?3, project = ?4, text = ?5, rule_at = 'project'";
                    decide(&tx, now, act, i.id, set, &[&job, &must, &project, &text])?;
                    one(i, Some(job))
                }
            }
        }
        PreventWrite::No { item, rev, why } => {
            let i = to_decide(&tx, *item, *rev)?;
            let Some(why) = Words::new(why).filter(|w| count(w.as_str()) > 0) else {
                return no("選擇不採用時必須填寫理由，以便日後查詢");
            };
            let set = "state = 'no', text = ?2, rule_at = NULL, project = NULL";
            decide(&tx, now, act, i.id, set, &[&why.as_str()])?;
            one(i, None)
        }
        PreventWrite::Back { item, rev } => {
            let i = picked_item(&tx, *item, *rev)?;
            match (i.state.as_str(), i.rule_at.as_deref()) {
                ("no", _) | ("rule", Some("all")) => {}
                ("open", _) => return no("此項原本就在等待你決定"),
                ("job", _) => return no("進行中：放棄該工作後才會移回"),
                _ => return no("已合併進程式，如需移除請另建工作"),
            }
            reopen_item(&tx, now, i.id, "已取回重新決定", false)?;
            one(i, None)
        }
        PreventWrite::Merge { from, into } => one(merge_items(&tx, now, act, *from, *into)?, None),
        PreventWrite::Split { seen } => one(split(&tx, now, *seen)?, None),
        PreventWrite::Add { seen } => PreventDone {
            added: add(&tx, now, seen)?,
            ..PreventDone::default()
        },
        PreventWrite::Again { job } => {
            let title = failed(&tx, *job)?;
            owe(&tx, now, *job)?;
            PreventDone {
                title,
                ..PreventDone::default()
            }
        }
        PreventWrite::Waive { job } => {
            let title = failed(&tx, *job)?;
            tx.execute("DELETE FROM prevent_owed WHERE job_id = ?1", [job])?;
            tx.execute(
                "INSERT OR REPLACE INTO prevent_answers (job_id, at, how) VALUES (?1, ?2, 'waived')",
                params![job, now],
            )?;
            PreventDone {
                title,
                ..PreventDone::default()
            }
        }
    };
    tx.commit()?;
    Ok(done)
}

/// 把 `from` 那筆的每一次併進 `into`（人按的〔併成一筆〕或編輯器裡的 AI 代下）。回併進去的那筆。
fn merge_items(
    tx: &Transaction,
    now: Millis,
    act: &PreventAct,
    from: i64,
    into: i64,
) -> Result<Item, StoreError> {
    let (from, into) = (picked_item(tx, from, None)?, picked_item(tx, into, None)?);
    if from.id == into.id {
        return no("不能併進自己");
    }
    if from.state != "open" {
        return no(format!(
            "第 {} 筆已經決定了，只有等你決定的能併進別筆",
            from.id
        ));
    }
    // 又發生、等使用者重新決定的規則照舊附給每個 AI；併掉就悄悄沒了。拿掉 tests/prevent_items.rs 的 `merging_never_loses_a_decision` 會紅。
    if from.rule_at.as_deref() == Some("all") {
        return no(format!(
            "第 {} 筆的規則還附給每個 AI，併掉就沒有了：反過來把第 {} 筆併進第 {} 筆；第 {} 筆不能併的話，先請使用者重新決定第 {} 筆",
            from.id, into.id, from.id, into.id, from.id
        ));
    }
    // 併進決定過的，等決定的那筆就跟著算決定了：等於替使用者決定。拿掉同一支測試會紅。
    if into.state != "open" && act.editor && act.said.is_none() {
        return no(format!(
            "第 {} 筆已經決定過了，併進去就不再等使用者決定：先跟他談，用 --said 附他的原話",
            into.id
        ));
    }
    let last: Millis = tx.query_row(
        "SELECT max(at) FROM prevent_seen WHERE item_id = ?1",
        [from.id],
        |r| r.get(0),
    )?;
    tx.execute(
        "UPDATE prevent_seen SET item_id = ?1 WHERE item_id = ?2",
        [into.id, from.id],
    )?;
    // 兩筆都在等的，從比較早的那筆開始算。
    tx.execute(
        "UPDATE prevent_items SET waiting_since = min(waiting_since, \
         (SELECT waiting_since FROM prevent_items WHERE id = ?2)) WHERE id = ?1 AND state = 'open'",
        [into.id, from.id],
    )?;
    let said = act.said.as_ref().map(Words::as_str);
    let by_editor = act.editor && said.is_some();
    tx.execute(
        "UPDATE prevent_items SET merged_into = ?1, said = ?3, by_editor = ?4, rev = rev + 1 WHERE id = ?2",
        params![into.id, from.id, said, by_editor],
    )?;
    happened_again(tx, now, &into, last)?;
    refresh(tx, into.id)?;
    Ok(into)
}

/// 補不到的那件的標題；不在那框裡的不收。
fn failed(tx: &Transaction, job: JobId) -> Result<String, StoreError> {
    let sql = "SELECT j.title FROM prevent_owed o JOIN jobs j ON j.id = o.job_id \
         WHERE o.job_id = ?1 AND o.state = 'failed'";
    match tx.query_row(sql, [job], |r| r.get(0)).optional()? {
        Some(title) => Ok(title),
        None => {
            let code = crate::store::codes::code_of(tx, job)?;
            let name = crate::store::codes::label(job, code.as_deref());
            no(format!("工作 {name} 目前不在「未補答」中"))
        }
    }
}

fn to_decide(tx: &Transaction, id: i64, rev: Option<i64>) -> Result<Item, StoreError> {
    let i = picked_item(tx, id, rev)?;
    if i.state != "open" {
        return no(format!("第 {id} 筆已決定；如需修改請先取回"));
    }
    Ok(i)
}

/// 決定的那一句寫入：`set` 是 SQL 的欄位（`?1` 是那一筆，其他從 `?2` 起照 `more` 的順序）。
fn decide(
    tx: &Transaction,
    now: Millis,
    act: &PreventAct,
    id: i64,
    set: &str,
    more: &[&dyn rusqlite::ToSql],
) -> Result<(), StoreError> {
    let said = act.said.as_ref().map(Words::as_str);
    let mut all: Vec<&dyn rusqlite::ToSql> = vec![&id];
    all.extend(more);
    all.push(&said);
    // 原話跟「AI 代記的」要同一句寫：分兩句，中間那一刻有代記、沒原話，資料檔不收。
    let at = all.len();
    tx.execute(
        &format!("UPDATE prevent_items SET waiting_since = NULL, note = NULL, proof = NULL, decided_at = {now}, \
             actor = '{}', by_editor = {}, said = ?{at}, rev = rev + 1, {set} WHERE id = ?1", act.by.as_str(), i32::from(act.editor)),
        all.as_slice(),
    )?;
    Ok(())
}

/// 做在哪個專案：你選的；沒選而只在一個專案發生過，就是那個。要登記過才開得了工作。
fn project_for(tx: &Transaction, id: i64, picked: Option<&str>) -> Result<String, StoreError> {
    let name = match picked.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => p.to_string(),
        None => {
            let sql = "SELECT DISTINCT project FROM prevent_seen WHERE item_id = ?1 AND project IS NOT NULL";
            let mut stmt = tx.prepare(sql)?;
            let all = stmt
                .query_map([id], |r| r.get(0))?
                .collect::<Result<Vec<String>, _>>()?;
            match all.as_slice() {
                [one] => one.clone(),
                _ => return no("此項不只發生在單一專案，請選擇要在哪個專案處理"),
            }
        }
    };
    if probe::read(tx, &name)?.is_none() {
        return no(format!("專案 {name} 尚未登記，無法建立工作"));
    }
    Ok(name)
}

fn open_check(
    tx: &Transaction,
    now: Millis,
    i: &Item,
    (project, stream): (&str, Option<Words>),
    by: By,
) -> Result<JobId, StoreError> {
    let last = last_seen(tx, i.id)?;
    let about = format!(
        "由「避免再犯」建立，同類問題已發生 {} 次。最近一次：{}。日後可能再犯之處：{}。建議：{}。\
         完成條件必須包含這一條，一字不差：{CHECK_MUST}",
        last.times,
        tidy(&last.happened),
        tidy(&last.again),
        tidy(&last.proposal),
    );
    let purpose = format!("日後再發生「{}」時，檢查會先失敗，無須等人發現。", i.title);
    open(
        tx,
        now,
        (project, stream, by),
        CHECK_TABLE,
        format!("做成檢查：{}", i.title),
        (&purpose, &about, last.job),
        CHECK_MUST,
    )
}

fn open_rule(
    tx: &Transaction,
    now: Millis,
    i: &Item,
    (project, stream): (&str, Option<Words>),
    text: &str,
    by: By,
) -> Result<JobId, StoreError> {
    let last = last_seen(tx, i.id)?;
    let purpose = format!("在專案最上層的 CLAUDE.md 新增這一句規則，一字不差：{text}");
    let about = format!(
        "由「避免再犯」建立：{}。只新增這一句，放在最相關的章節；若無 CLAUDE.md 則新建一份。請勿改寫句子。",
        tidy(&last.happened),
    );
    let must = rule_must(text);
    let table = leftovers::SMALL_FIX;
    open(
        tx,
        now,
        (project, stream, by),
        table,
        format!("寫成規則：{}", i.title),
        (&purpose, &about, last.job),
        &must,
    )
}

/// 開出來的工作掛哪條主線，照 `mainline::pick` 的先後：明寫的；這一筆在選定專案最近一次發生的那件的
/// （跨專案的那筆只看選定專案的那幾次）；都沒有留空，交給 `write_job` 的 `settle` 用專案唯一的那條。
/// 都認不出來時 `settle` 回 `NoMainline`，`open` 照原種類往上丟：整筆不寫，畫面回原因，指令教怎麼補。
fn stream_for(
    tx: &Transaction,
    item: i64,
    project: &str,
    given: Option<&str>,
) -> Result<Option<Words>, StoreError> {
    if let Some(name) = given {
        return Ok(Words::new(name));
    }
    let sql = "SELECT j.stream FROM prevent_seen s JOIN jobs j ON j.id = s.job_id \
         WHERE s.item_id = ?1 AND s.project = ?2 ORDER BY s.at DESC, s.id DESC LIMIT 1";
    let stream: Option<Option<String>> = tx
        .query_row(sql, params![item, project], |r| r.get(0))
        .optional()?;
    super::mainline::inherited(tx, stream.flatten().as_deref())
}

fn tidy(text: &str) -> &str {
    leftovers::unstopped(text)
}

/// 開一件工作。開不成就整筆不寫，原因回給畫面。中間那組是卡片上的目標、說明與從哪一件來。
fn open(
    tx: &Transaction,
    now: Millis,
    (project, stream, by): (&str, Option<Words>, By),
    table: &str,
    title: String,
    (purpose, about, came_from): (&str, &str, Option<JobId>),
    must: &str,
) -> Result<JobId, StoreError> {
    if let Some(why) = problem(&[must.to_string()]) {
        return no(format!("無法建立工作：{why}"));
    }
    let Some(snapshot) = current_table(tx, table)? else {
        return no(format!("步驟表 {table} 尚未發布，無法建立工作"));
    };
    let frozen = snapshot::thaw(&snapshot.fingerprint, snapshot.body.as_bytes())
        .map_err(StoreError::BadSnapshot)?;
    let p = crate::store::read::project_in(tx, project)?;
    let new = NewJob {
        project: project.to_string(),
        title,
        given: risk::cautious(&frozen.table, p.as_ref()),
        snapshot,
        after: Vec::new(),
        not_before: None,
        moved_from: None,
        opening: Opening::StartNow,
        stream,
        by,
        brief: Brief {
            purpose: Words::new(purpose),
            about: Words::new(about),
            came_from,
            ..Brief::default()
        },
    };
    match crate::store::writer::insert_job_in(tx, now, &new) {
        // 認不出主線照原種類往上丟：指令印得出怎麼補（`cmd_prevent` 多教 `--mainline`），網頁回原因；交易沒寫完，整筆不寫。
        // 拿掉 `NoMainline` 這一種 tests/cli_prevent.rs 的 `no_mainline_says_how_to_pick_one` 會紅。
        Err(e @ (StoreError::Db(_) | StoreError::Io(_) | StoreError::NoMainline { .. })) => Err(e),
        Err(e) => no(format!("無法建立工作：{e}")),
        Ok(id) => Ok(id),
    }
}

struct Last {
    happened: String,
    again: String,
    proposal: String,
    job: Option<JobId>,
    times: i64,
}

fn last_seen(tx: &Transaction, id: i64) -> Result<Last, StoreError> {
    let sql = "SELECT happened, again, proposal, \
         (SELECT job_id FROM prevent_seen WHERE item_id = ?1 AND job_id IS NOT NULL ORDER BY at DESC, id DESC LIMIT 1), \
         (SELECT count(DISTINCT coalesce('j' || job_id, 'c' || from_code, 's' || id)) FROM prevent_seen WHERE item_id = ?1) \
         FROM prevent_seen WHERE item_id = ?1 ORDER BY at DESC, id DESC LIMIT 1";
    Ok(tx.query_row(sql, [id], |r| {
        Ok(Last {
            happened: r.get(0)?,
            again: r.get(1)?,
            proposal: r.get(2)?,
            job: r.get(3)?,
            times: r.get(4)?,
        })
    })?)
}

/// 把一次發生拆成自己的一筆。那一筆只有這一次的不用拆。
fn split(tx: &Transaction, now: Millis, seen: i64) -> Result<Item, StoreError> {
    let sql = "SELECT s.item_id, s.title, s.make, s.scope, s.again, s.proposal, \
         (SELECT count(*) FROM prevent_seen o WHERE o.item_id = s.item_id) FROM prevent_seen s WHERE s.id = ?1";
    type Found = (i64, SeenNew, i64);
    let found: Option<Found> = tx
        .query_row(sql, [seen], |r| {
            let one = SeenNew {
                title: r.get(1)?,
                happened: String::new(),
                make: r.get(2)?,
                scope: r.get(3)?,
                again: r.get(4)?,
                proposal: r.get(5)?,
                evidence: Vec::new(),
                same_as: None,
                project: None,
                from: None,
                at: None,
            };
            Ok((r.get(0)?, one, r.get(6)?))
        })
        .optional()?;
    let Some((from, one, n)) = found else {
        return no(format!("沒有第 {seen} 次發生"));
    };
    if n < 2 {
        return no("那一筆只有這一次，不用拆");
    }
    let to = new_item(tx, now, &one)?;
    tx.execute(
        "UPDATE prevent_seen SET item_id = ?1 WHERE id = ?2",
        [to, seen],
    )?;
    refresh(tx, from)?;
    item(tx, to)?.ok_or(StoreError::NoSuchPrevent(to))
}

/// 從檔案送進來的：先整份查過，有一筆不合格就全部不收。
fn add(tx: &Transaction, now: Millis, all: &[SeenNew]) -> Result<Vec<Added>, StoreError> {
    let mut bad = Vec::new();
    for (n, s) in (1..).zip(all) {
        let mut why = s.trouble();
        let said = |e: &Evidence| match e {
            Evidence::Link { url, .. } => url.starts_with(LINK),
            Evidence::Words { say } => count(say) > 0,
            // 那件工作的事、檔只有工人查得到真假，從檔案送的不收。
            Evidence::Setback { .. } | Evidence::Text { .. } | Evidence::File { .. } => false,
        };
        if s.evidence.is_empty() || !s.evidence.iter().all(said) {
            why.push(format!(
                "evidence 要有證據：{LINK} 開頭的連結，或一句寫明出處的話"
            ));
        }
        if let Some(id) = s.same_as
            && item(tx, id)?.is_none()
        {
            why.push(format!("same_as 寫的第 {id} 筆不存在"));
        }
        if !why.is_empty() {
            bad.push(format!("第 {n} 筆「{}」：{}", s.title, why.join("；")));
        }
    }
    if all.is_empty() {
        return no("檔裡一筆都沒有");
    }
    if !bad.is_empty() {
        return no(format!("整份不收，照這幾筆改好再送：{}", bad.join("。")));
    }
    let mut out = Vec::new();
    for s in all {
        // 送過的：舊看板同一條線、同一個標題；沒寫編號的看專案加標題。
        let sql = "SELECT item_id FROM prevent_seen WHERE job_id IS NULL AND from_code IS ?1 AND title = ?2 \
             AND (?1 IS NOT NULL OR project IS ?3) LIMIT 1";
        let had: Option<i64> = tx
            .query_row(sql, params![s.from, s.title, s.project], |r| r.get(0))
            .optional()?;
        if let Some(id) = had {
            let title = s.title.clone();
            out.push(Added {
                item: id,
                title,
                how: AddedHow::Had,
            });
            continue;
        }
        out.push(see(tx, now, None, s, &mut Vec::new())?);
    }
    Ok(out)
}
