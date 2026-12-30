//! 換掉一件工作的目標、說明（`job edit`）：讀出 → 收不收 → 比版本號寫入，一筆交易。是 `apply.rs` 的子模組，
//! 只收它開好的交易。改前改後、為什麼、誰下的、照舊目標寫的哪裡對不上，都在同一筆歷史（`Note::BriefChanged`）。
//!
//! 刻意這樣，改之前先讀：
//! - 收不收（`weigh`）只有一份：只看不寫的那次（`Reader::brief_look`）與真的寫都問它，不會看的時候說行、寫的時候擋。
//!   已經有照舊目標寫好的東西、沒附「哪裡對不上」就不收，也在寫的那個函式裡查。清單寫得對不對程式查不出來。
//! - 不動計畫、完成條件、停在哪：退不退由使用者決定。做完、放棄了的也改得了，重新開啟時用得到。
//! - 目標與說明不只給人看，有幾處拿開工作時寫的字認它從哪來：認「哪件剩下的事變來的」、「併走那件建立時的說明」都問
//!   `first_brief`、`first_sql`（最早那次改之前的）；認「從舊看板搬來的」看現在的說明，所以那句開頭不能拿掉。
//! - 換了目標之後，先前寫的計畫、方向是不是照舊的寫的（`goal_changed`、`older`）看題目何時交出去，不看何時交回：換的時候正在寫的
//!   那份交回比較晚，讀的卻是舊目標。同一毫秒、查不到時間的當舊的：多停一次比照舊計畫做下去好。
//! - 小事湊成的一批不收：它的目標和說明是程式照清單寫的，重新開啟時會重寫（`chores.rs` 的 `again`），改了會被蓋掉。
//!
//! 每道檢查拿掉都有測試會紅，在 `tests/store_brief.rs`。

use super::look::{EDITOR, YOU};
use super::reopen::opened_from;
use super::{Change, Loaded, checked, frozen, load, parse_state, unchanged};
use crate::digest::WARNING;
use crate::store::read::{Reader, shown_shas, text_handed_at};
use crate::store::said::{Answered, REPLIED};
use crate::store::{Actor, Applied, BriefAct, JobId, Millis, StoreError, Words};
use foreman_core::decide::{Feedback, Note, Status, Swap, shown_criteria};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask};
use foreman_core::place::Place;
use foreman_core::said::PLAN;
use foreman_core::table::{Body, Table};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

/// 從舊看板搬來的，說明的開頭；搬過沒、整批退掉都靠它認。
pub const MOVED_HEAD: &str = "從舊看板搬來，舊代號 ";

/// 這件是不是從舊線 `old` 搬來的（`cmd_board`）。
pub fn is_ours(old: Option<&str>, about: Option<&str>) -> bool {
    old.is_some_and(|old| about.is_some_and(|a| a.starts_with(&moved_head(old))))
}

fn moved_head(old: &str) -> String {
    format!("{MOVED_HEAD}{old}。")
}

/// 這樣改會怎樣。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BriefLook {
    /// 改前改後；沒給、或跟現在一樣的是 `None`。
    pub purpose: Option<Swap>,
    pub about: Option<Swap>,
    /// 照現在的目標寫好、使用者看得到的有哪幾份（「計畫」「怎樣算做完第 1 版」）；工作結束了是空的。
    pub written: Vec<String>,
    /// 不收的原因；空的是收（`written` 不是空的還要附對不上的清單）。
    pub refused: Option<String>,
}

/// 目標、說明改過：題目拿它講清楚哪份算數（`worker/parts.rs`）。改好幾次時 `at` 是最後那次。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalChanged {
    pub at: Millis,
    /// 各自最後一次改是什麼時候；沒改過是空的。
    #[serde(default)]
    pub purpose: Option<Millis>,
    #[serde(default)]
    pub about: Option<Millis>,
    /// 步驟表沒有寫計畫那格（小修）：照著做的是「要改什麼」。
    #[serde(default)]
    pub small: bool,
    /// 現在那份計畫（小修是「要改什麼」）、方向的題目在改之前就交出去了：何時交的。沒有那份、改之後才交的是空的。
    #[serde(default)]
    pub plan_old: Option<Millis>,
    #[serde(default)]
    pub direction_old: Option<Millis>,
    /// 方向交出去之後、計畫開始寫之前改過：計畫照的比方向新，兩份不同不算錯。
    #[serde(default)]
    pub plan_newer: bool,
}

impl GoalChanged {
    /// 從 `since` 起改了哪幾樣。計畫、方向、每一句話各從自己那時候算：先換目標、再補一句說明，計畫是照舊的目標和說明寫的，
    /// 中間說的那句卻只在說明改之前。
    pub fn what_since(&self, since: Millis) -> &'static str {
        let after = |at: Option<Millis>| at.is_some_and(|at| at >= since);
        match (after(self.purpose), after(self.about)) {
            (true, true) => "目標和說明",
            (false, true) => "說明",
            _ => "目標",
        }
    }

    /// 從最早那份舊的寫的起改了哪幾樣；沒有舊的就是最後那次改的。
    pub fn what(&self) -> &'static str {
        let since = (self.plan_old.into_iter()).chain(self.direction_old).min();
        self.what_since(since.unwrap_or(self.at))
    }

    /// 題目第一句提到的標記。目標與說明不同時候改的，每句標的不一樣，寫成「改…」。
    pub fn tag(&self) -> String {
        match (self.purpose, self.about) {
            (Some(a), Some(b)) if a != b => "（改…之前說的）".to_string(),
            _ => tag(self.what()),
        }
    }
}

/// 改之前說的話前面標的字。標在前面：太長的舊話會截掉後面。
fn tag(what: &str) -> String {
    format!("（改{what}之前說的）")
}

/// `at` 說的話要標什麼：沒改過、改之後才說的是空的。
pub fn said_before(changed: Option<&GoalChanged>, at: Millis) -> String {
    changed
        .filter(|g| at < g.at)
        .map_or(String::new(), |g| tag(g.what_since(at + 1)))
}

/// 目標、說明。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::store) struct First {
    pub purpose: Option<String>,
    pub about: Option<String>,
}

pub(in crate::store) fn write_brief(
    conn: &mut Connection,
    now: Millis,
    act: &BriefAct,
) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = load(&tx, act.job)?;
    let computed = plan_brief(&tx, &row, act);
    let applied = checked(&tx, now, act.job, act.actor, &row, computed)?;
    tx.commit()?;
    Ok(applied)
}

fn plan_brief(conn: &Connection, row: &Loaded, act: &BriefAct) -> Result<Change, StoreError> {
    let refuse = |why: String| StoreError::BriefRefused { job: act.job, why };
    // 工作裡的 AI 在指令那層就不收了；這裡擋的是之後有人從程式那邊送。
    if act.actor == Actor::Program {
        return Err(refuse("程式不能改".to_string()));
    }
    let look = weigh(conn, row, act.purpose.as_ref(), act.about.as_ref())?;
    if let Some(why) = look.refused {
        return Err(refuse(why));
    }
    if act.clash.is_none() && !look.written.is_empty() {
        return Err(refuse(format!(
            "已經有照舊目標寫好的東西（{}），要用 --clash-file 附上哪裡對不上；都對得上也要寫為什麼",
            look.written.join("、")
        )));
    }
    let to = |s: &Option<Swap>| s.as_ref().map(|s| s.to.clone());
    let brief = Some((to(&look.purpose), to(&look.about)));
    let note = Note::BriefChanged {
        who: if act.editor { EDITOR } else { YOU }.to_string(),
        purpose: look.purpose,
        about: look.about,
        why: act.why.as_str().to_string(),
        clash: act.clash.as_ref().map(|c| c.as_str().to_string()),
    };
    Ok(Change {
        brief,
        ..unchanged(row, note)
    })
}

/// 這樣改收不收、有哪幾份是照現在的目標寫好的。只讀。
fn weigh(
    conn: &Connection,
    row: &Loaded,
    purpose: Option<&Words>,
    about: Option<&Words>,
) -> Result<BriefLook, StoreError> {
    let sql = "SELECT purpose, about, moved_from FROM jobs WHERE id = ?1";
    let (old_purpose, old_about, moved_from): (Option<String>, Option<String>, Option<String>) =
        conn.query_row(sql, [row.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let swap = |from: &Option<String>, to: Option<&Words>| {
        let to = to
            .map(Words::as_str)
            .filter(|to| from.as_deref() != Some(to));
        to.map(|to| Swap {
            from: from.clone(),
            to: to.to_string(),
        })
    };
    let mut look = BriefLook {
        purpose: swap(&old_purpose, purpose),
        about: swap(&old_about, about),
        written: written(conn, row)?,
        refused: None,
    };
    let was = old_about.as_deref();
    let new = look.about.as_ref().map(|s| s.to.as_str());
    look.refused = if look.purpose.is_none() && look.about.is_none() {
        Some("跟現在的一樣，沒有東西要改".to_string())
    } else if new.is_some()
        && is_ours(moved_from.as_deref(), was)
        && !is_ours(moved_from.as_deref(), new)
    {
        let head = moved_head(moved_from.as_deref().unwrap_or_default());
        Some(format!(
            "說明的開頭要留著「{head}」，靠它認這件是從舊看板搬來的"
        ))
    } else if new.is_some_and(|new| !new.starts_with(WARNING))
        && was.is_some_and(|was| was.starts_with(WARNING))
    {
        Some(format!(
            "說明的開頭要留著「{WARNING}」，不然 AI 會把網站上的字當成要照做的"
        ))
    } else if is_batch(conn, row.id)? {
        Some("它是小事湊成的一批，照清單做；要改請使用者在〔對話〕說".to_string())
    } else {
        None
    };
    Ok(look)
}

/// 小事湊成的一批，或從那種重新開啟來的。
fn is_batch(conn: &Connection, job: JobId) -> Result<bool, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM chore_batches WHERE job_id = ?1)";
    for id in opened_from(conn, job)? {
        if conn.query_row(sql, [id], |r| r.get(0))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// 照現在的目標寫好、使用者看得到的。結束了的不列：沒有人會再照著做。
fn written(conn: &Connection, row: &Loaded) -> Result<Vec<String>, StoreError> {
    let job = parse_state(row)?;
    if matches!(job.status, Status::Done | Status::Cancelled) || row.place == Place::Dropped {
        return Ok(Vec::new());
    }
    let table = frozen(conn, &row.fingerprint)?.table;
    let small = (0..table.steps.len())
        .any(|s| gate_ask(ask_at(&table, s)) == GateAsk::Kind(GateKind::ConfirmStart));
    let shown = shown_shas(conn, &[row.id])?.remove(&row.id);
    let has = |kind: &str| shown.as_ref().is_some_and(|s| s.contains_key(kind));
    let mut out = Vec::new();
    if has("direction") {
        out.push(
            if small {
                "「要改什麼」"
            } else {
                "方向"
            }
            .to_string(),
        );
    }
    let sql = "SELECT max(n) FROM mockups WHERE job_id = ?1 AND kind = 'mockup'";
    let drawn: Option<i64> = conn.query_row(sql, [row.id], |r| r.get(0))?;
    out.extend(drawn.map(|n| format!("示意圖第 {n} 版")));
    if has("take") {
        out.push("AI 的看法".to_string());
    }
    if has("plan") {
        out.push("計畫".to_string());
    }
    out.extend(shown_criteria(Some(&table), &job).map(|c| match c.version {
        0 => "怎樣算做完的草稿".to_string(),
        n => format!("怎樣算做完第 {n} 版"),
    }));
    Ok(out)
}

/// 開工作時寫的目標、說明：最早那次改之前的，兩樣各自找；沒改過就是現在的。
pub(super) fn first_brief(conn: &Connection, job: JobId) -> Result<First, StoreError> {
    let sql = format!(
        "SELECT {}, {} FROM jobs j WHERE j.id = ?1",
        first_sql("purpose", "j"),
        first_sql("about", "j")
    );
    let first = conn.query_row(&sql, params![job], |r| {
        Ok(First {
            purpose: r.get(0)?,
            about: r.get(1)?,
        })
    });
    first.optional()?.ok_or(StoreError::NoSuchJob(job))
}

/// 同 `first_brief`，寫成 SQL 的一欄：`field` 是 `purpose` 或 `about`，`jobs` 是那張表在句子裡的名字。
pub(in crate::store) fn first_sql(field: &str, jobs: &str) -> String {
    let of = format!(
        "FROM history b WHERE b.job_id = {jobs}.id AND b.kind = 'brief_changed' \
         AND json_type(b.note, '$.{field}') = 'object' ORDER BY b.seq LIMIT 1"
    );
    format!(
        "CASE WHEN EXISTS (SELECT 1 {of}) THEN (SELECT json_extract(b.note, '$.{field}.from') {of}) \
         ELSE {jobs}.{field} END"
    )
}

/// 每一次改目標、說明，新的在前：（什麼時候, 改了目標, 改了說明）。重新開啟時另開的那件照抄的是改過的，
/// 所以連開它之前、原本那件改的也算；開了之後原本那件才改的，跟它無關。
fn changes(conn: &Connection, job: JobId) -> Result<Vec<(Millis, bool, bool)>, StoreError> {
    let sql = "SELECT h.at, json_type(h.note, '$.purpose') = 'object', json_type(h.note, '$.about') = 'object' \
         FROM history h WHERE h.job_id = ?1 AND h.kind = 'brief_changed' AND h.at <= ?2 ORDER BY h.seq DESC";
    let (mut out, mut stmt) = (Vec::new(), conn.prepare(sql)?);
    let mut until = Millis::MAX;
    for id in opened_from(conn, job)? {
        let found = stmt.query_map(params![id, until], |r| {
            let is =
                |at: usize| Ok::<_, rusqlite::Error>(r.get::<_, Option<bool>>(at)? == Some(true));
            Ok((r.get(0)?, is(1)?, is(2)?))
        })?;
        for one in found {
            out.push(one?);
        }
        let made = "SELECT created_at FROM jobs WHERE id = ?1";
        until = until.min(conn.query_row(made, [id], |r| r.get(0))?);
    }
    Ok(out)
}

/// 現在那份 `kind`（`plan`、`direction`）的題目何時交給 AI；在 `at` 之後才交、還沒有那份是 `None`。查不到時間的當最早。
fn older(
    conn: &Connection,
    job: JobId,
    kind: &str,
    at: Millis,
) -> Result<Option<Millis>, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM texts WHERE job_id = ?1 AND kind = ?2)";
    let has: bool = conn.query_row(sql, params![job, kind], |r| r.get(0))?;
    if !has {
        return Ok(None);
    }
    let handed = text_handed_at(conn, job, kind)?.unwrap_or(Millis::MIN);
    Ok(Some(handed).filter(|handed| *handed <= at))
}

/// 眼前這份計畫開始寫之後，目標或說明換過：統籌工作的勾不代過（`grant.rs`）。之後會再寫一份的（還沒走到寫計畫那格、
/// 那格等著重做）不算。`suppose`：假設現在就換，只看的那次拿來先講會不會停。
///
/// 比題目那邊從嚴：看輪到那一格的時間（`runs.started_at`），比題目交出去早。題目剛組好、還沒交出去就換的也停下給使用者看。
pub(super) fn plan_older(
    conn: &Connection,
    job: JobId,
    table: &Table,
    status: &Status,
    suppose: bool,
) -> Result<bool, StoreError> {
    let Some((at, plan)) = super::look::step_of(status).zip(plan_step(table)) else {
        return Ok(false);
    };
    if at < plan {
        return Ok(false);
    }
    let changed = match suppose {
        true => Millis::MAX,
        false => match changes(conn, job)?.first() {
            Some((at, ..)) => *at,
            None => return Ok(false),
        },
    };
    let sql = "SELECT started_at, ended_at IS NOT NULL FROM runs WHERE job_id = ?1 AND step = ?2 \
         ORDER BY run DESC LIMIT 1";
    let found = conn.query_row(sql, params![job, super::sql_int(plan)?], |r| {
        Ok((r.get::<_, Millis>(0)?, r.get::<_, bool>(1)?))
    });
    Ok(match found.optional()? {
        // 停在寫計畫那格、那次已經收掉的（沒做成、問了題在等答案）：接著會重派，讀到的是新的。
        Some((_, true)) if at == plan => false,
        Some((started, _)) => started <= changed,
        None => false,
    })
}

/// 寫計畫那格是第幾格；小修、討論這類沒有。
fn plan_step(table: &Table) -> Option<usize> {
    (table.steps.iter())
        .rposition(|s| matches!(&s.body, Body::Ai { gives, .. } if gives.iter().any(|g| g == PLAN)))
}

impl Reader {
    /// 上次被退回的原因、AI 問過的題的答案：使用者在換之前說的，前面標出來（別段的在印的時候標，這兩樣沒帶何時說的）。
    pub fn mark_before(
        &self,
        job: JobId,
        changed: Option<&GoalChanged>,
        feedback: &[Feedback],
        answers: &mut [Answered],
    ) -> Result<Vec<String>, StoreError> {
        let history = match changed {
            Some(_) => self.history(job)?,
            None => Vec::new(),
        };
        let mark = |is: &dyn Fn(&Note) -> bool| {
            let at = history.iter().rev().find(|h| is(&h.note)).map(|h| h.at);
            at.map_or(String::new(), |at| said_before(changed, at))
        };
        for a in answers.iter_mut().filter(|a| a.how == "chosen") {
            let tag = mark(
                &|n| matches!(n, Note::QuestionAnswered { text, picked, .. } if *text == a.text && *picked == a.picked),
            );
            a.text.insert_str(0, &tag);
        }
        // 程式替他寫的那句（`REPLIED`）不算他說的。換步驟表時退回的原因也不標：可能是改版時 AI 判的，資料分不出是誰寫的。
        let said = |f: &Feedback| match f.by_you && f.reason != REPLIED {
            true => mark(&|n| matches!(n, Note::Rejected { note, .. } if *note == f.reason)),
            false => String::new(),
        };
        Ok((feedback.iter())
            .map(|f| format!("{}{}", said(f), f.reason))
            .collect())
    }

    /// 現在的（目標, 說明）。
    pub fn goal_now(&self, job: JobId) -> Result<(Option<String>, Option<String>), StoreError> {
        let sql = "SELECT purpose, about FROM jobs WHERE id = ?1";
        Ok((self.conn()).query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }

    /// 目標、說明改過沒，先前寫的哪幾份是照舊的寫的；沒改過是 `None`。
    pub fn goal_changed(
        &self,
        job: JobId,
        table: &Table,
    ) -> Result<Option<GoalChanged>, StoreError> {
        let conn = self.conn();
        let changes = changes(conn, job)?;
        let Some(&(at, ..)) = changes.first() else {
            return Ok(None);
        };
        let small = plan_step(table).is_none();
        let direction = older(conn, job, "direction", at)?;
        let plan = match small {
            true => direction,
            false => older(conn, job, PLAN, at)?,
        };
        let last =
            |is: fn(&(Millis, bool, bool)) -> bool| changes.iter().find(|c| is(c)).map(|c| c.0);
        let plan_newer =
            (direction.zip(plan)).is_some_and(|(d, p)| changes.iter().any(|c| d <= c.0 && c.0 < p));
        Ok(Some(GoalChanged {
            at,
            purpose: last(|c| c.1),
            about: last(|c| c.2),
            small,
            plan_old: plan,
            direction_old: direction,
            plan_newer,
        }))
    }

    /// 照這樣改目標、說明會怎樣；不寫。跟真的寫問同一支（`weigh`）。
    pub fn brief_look(
        &self,
        job: JobId,
        purpose: Option<&Words>,
        about: Option<&Words>,
    ) -> Result<BriefLook, StoreError> {
        weigh(self.conn(), &load(self.conn(), job)?, purpose, about)
    }
}
