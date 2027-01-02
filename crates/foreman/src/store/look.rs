//! 「這件的計畫要使用者本人看」（`plan_looks` 表）：誰能標、誰能拿掉、拿掉會怎樣。是 `apply.rs` 的子模組，
//! 用它讀出、比版本號寫入那幾支，只收它開好的交易。指令 `job hold-plan` 走 `write_look`，審計畫的 AI 走 `from_review`。
//! 網頁的〔計畫完成後由我檢視〕（B76）也走 `write_look`；沒標的列不列由 `page_may_mark` 決定，畫面跟寫入問同一支。
//!
//! 刻意這樣，改之前先讀：
//! - 標了一定停靠兩道。一道是 `grant.rs` 的 `pass_one`：有標記，哪一種授權都不能代使用者過核准計畫那一關。
//!   另一道是 `foreman-core` 的 `decide`：讀出工作時把標了沒填進 `Job::plan_held`，那一關有條件要跳過也照停。
//!   只在標上那一刻看條件不夠：之後換到別版步驟表、補了資料，條件都可能變成不成立。
//!   標上的同一筆把低風險改成高，是讓題目、`job show` 與畫面照「會停」寫；換回舊版步驟表時補回高（`keep_high`）。
//! - 誰都能標，只有使用者本人拿得掉。這裡也擋編輯器裡的 AI 與程式，不只靠指令那層。
//! - 審計畫的 AI 沒答當成要：漏答就放過的話，這一題等於沒問。舊版題目沒問過這題的不算漏答，不標（`asked`）。
//!   這輪說要、下一輪說不用，標記照留：它改口時使用者還沒看過。
//! - 拿掉會怎樣（`Off`）先算給畫面看，按下去走的是同一組判斷：方向確認那關問 `lowers`，停在核准計畫問 `grant::plan_would_pass`。
//!   兩邊各寫一套的話，畫面會說「會開始做」、實際卻沒開始。
//!
//! - 照標籤放行現在關著（`PASSING_DEPTHS` 是空的）：使用者沒同意打開，每件計畫都照舊停下。下面講的是打開之後的走法。
//! - 標「不用管」「抓重點」的（`by_label`），使用者在方向確認卡上看到「計畫審過就直接做」那行字、按了〔確認方向〕，
//!   同一筆替他勾上〔計畫審查通過後直接執行〕（`grant.rs` 的 `tick_by_label`）。畫面、寫入、題目、編輯器的提醒都問這裡的
//!   `label_ahead`、`label_pass`，各寫一套的話卡上說不停、實際卻停。標上就算數的話等於開工作的 AI 替他放行，所以要等他按。
//!
//! 拿掉檢查會紅的測試多半在 `tests/store_look.rs`；`keep_high` 在 `tests/job_upgrade.rs`，指令那層在 `tests/cli_job.rs`。
//! `from_review` 比執行編號那句拿掉不會紅：舊的執行編號後面 `decide` 會再擋。

use super::{
    Change, Loaded, change_state, checked, frozen, grant, load, parse_state, thaw, unchanged,
};
use crate::store::said::Said;
use crate::store::{Act, Actor, Applied, By, GrantWhat, JobId, LookAct, Millis, StoreError, risk};
use foreman_core::decide::{Event, Job, Note, Refusal, Status, Why, replaces_locked};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask};
use foreman_core::place::Place;
use foreman_core::plan_gate::{PlanGate, plan_gate};
use foreman_core::said::{LOOK_FIRST, LOOK_FIRST_NO};
use foreman_core::snapshot::Frozen;
use foreman_core::table::{Body, Table, Value};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;

/// `plan_looks.who` 的三種寫法。
pub const YOU: &str = "you";
pub const EDITOR: &str = "editor";
pub const REVIEW: &str = "review";

/// 審計畫的 AI 沒答時寫的原因。
const NO_ANSWER: &str = "審計畫的 AI 沒回答要不要先給你看";

/// 標了哪幾種「希望了解程度」的，按〔確認方向〕會一起勾上〔計畫審查通過後直接執行〕。空的＝沒有任何標籤會放行。
/// 打開要使用者本人同意（這是放寬核准）：改回 `&["skip", "gist"]`（「不用管」「抓重點」）。
/// `snap.rs` 查標籤的那句 SQL 與 `web/js/views.js` 的 `labelName` 也寫死這兩個，填別的要一起改。
/// 打開時把 `scripts/test-removals.txt` 裡寫「照標籤放行改成關著」的那幾支測試從 git 歷史找回來，不然放行沒有測試守。
const PASSING_DEPTHS: &[&str] = &[];

/// `plan_looks` 的一列。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Mark {
    /// `YOU`、`EDITOR`、`REVIEW`。
    pub who: String,
    pub why: Option<String>,
    /// 別人先標了、審計畫的 AI 也說要時，它的原因。
    pub review_why: Option<String>,
}

/// 給畫面的：標記，加上計畫是不是已經過了、現在拿掉會怎樣。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Look {
    #[serde(flatten)]
    pub mark: Mark,
    /// 已經走過核准計畫那一關：正在做的不受影響，退回重寫時才會停。
    pub late: bool,
    pub off: Off,
    /// `off` 是 `Grant`、`Go` 時，由哪一種授權代過（`GrantWhat` 的寫法）；其他是 `None`。畫面照它寫是誰放行的。
    pub by: Option<&'static str>,
}

/// 使用者在網頁拿掉標記會怎樣。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Off {
    /// 風險改成低，計畫審過就直接開始。
    Low,
    /// 只拿掉標記；勾著〔計畫審查通過後直接執行〕或〔做到好〕，或上面的統籌工作勾著〔子工作計畫審查通過後直接執行〕，審過就直接開始。
    Grant,
    /// 只拿掉標記；風險還是高，照舊停下等核准。
    High,
    /// 只拿掉標記；眼前這份計畫交了才勾〔計畫審查通過後直接執行〕：這份照舊停，退回重寫的審過就直接開始。
    Once,
    /// 只拿掉標記；停不停照步驟表的條件，可能整關跳過（那一關不看風險的表）。
    Rule,
    /// 停在核准計畫，照授權當場過。
    Go,
    /// 停在核准計畫，授權過不了，照舊停著。
    Stay,
    /// 計畫已經過了，只拿掉標記。
    Later,
}

/// 這件標了沒。
pub(super) fn marked(conn: &Connection, job: JobId) -> Result<bool, StoreError> {
    Ok(mark_of(conn, job)?.is_some())
}

pub(in crate::store) fn mark_of(conn: &Connection, job: JobId) -> Result<Option<Mark>, StoreError> {
    let sql = "SELECT who, why, review_why FROM plan_looks WHERE job_id = ?1";
    let row = conn.query_row(sql, [job], |r| {
        Ok(Mark {
            who: r.get(0)?,
            why: r.get(1)?,
            review_why: r.get(2)?,
        })
    });
    Ok(row.optional()?)
}

/// 給畫面的那一份；沒標的是 `None`。
pub(in crate::store) fn look_of(
    conn: &Connection,
    job: JobId,
    frozen: &Frozen,
    state: &Job,
) -> Result<Option<Look>, StoreError> {
    let table = &frozen.table;
    let Some(mark) = mark_of(conn, job)? else {
        return Ok(None);
    };
    let late = plan_passed(table, state);
    let at_gate = stops_at(table, state, GateKind::ApprovePlan);
    let by = if late {
        None
    } else if at_gate {
        grant::plan_would_pass(conn, job, frozen, state)?
    } else {
        grant::plan_passes_by(conn, job, frozen, &state.status, false)?
    };
    let off = if late {
        Off::Later
    } else if at_gate {
        by.map_or(Off::Stay, |_| Off::Go)
    } else if by.is_some() {
        Off::Grant
    } else if grant::plan_agreed(conn, job, table)? {
        // 這件自己有放行，卻過不了眼前這份：交了才勾的。
        match risk::will_stop(table, state) {
            Some(true) => Off::Once,
            _ => Off::Rule,
        }
    } else if lowers(conn, job, frozen, state, By::Web)? {
        Off::Low
    } else if risk::will_stop(table, state) == Some(true)
        && !(by_label(conn, job, frozen)?.is_some() && before_direction(table, state))
    {
        Off::High
    } else {
        // 標「不用管」「抓重點」、方向還沒確認的也在這裡：按〔確認方向〕時可能替他勾上，不能寫照舊會停。
        // 那一關的條件不成立、或現在還算不出來：不能寫照舊會停。
        Off::Rule
    };
    let by = by.map(GrantWhat::as_str);
    Ok(Some(Look {
        mark,
        late,
        off,
        by,
    }))
}

/// 標上或拿掉：讀出 → 准不准 → 比版本號寫入 → 拿掉的，停在核准計畫、照授權過得了就同一筆過。一筆交易。
pub(in crate::store) fn write_look(
    conn: &mut Connection,
    now: Millis,
    act: &LookAct,
) -> Result<Applied, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let row = load(&tx, act.job)?;
    let computed = if act.on {
        plan_on(&tx, &row, act)
    } else {
        plan_off(&tx, &row, act)
    };
    let applied = checked(&tx, now, act.job, act.actor, &row, computed)?;
    if act.on {
        let mark = Mark {
            who: who(act).to_string(),
            why: act.why.as_ref().map(|w| w.as_str().to_string()),
            review_why: None,
        };
        save(&tx, now, act.job, &mark)?;
        tx.commit()?;
        return Ok(applied);
    }
    clear(&tx, act.job)?;
    let applied = grant::pass_by_grant(&tx, now, act.job)?.unwrap_or(applied);
    tx.commit()?;
    Ok(applied)
}

fn who(act: &LookAct) -> &'static str {
    if act.editor { EDITOR } else { YOU }
}

/// 不收：指令送的寫明原因；網頁那顆按不動時本來就不列，照「現在不能這樣做」回。
fn refuse<T>(act: &LookAct, why: &str) -> Result<T, StoreError> {
    Err(match act.actor {
        Actor::Cli { .. } => StoreError::LookRefused {
            job: act.job,
            why: why.to_string(),
        },
        Actor::Web { .. } | Actor::Spoken { .. } | Actor::Program => {
            StoreError::Refused(Refusal::NotNow)
        }
    })
}

fn still_open(row: &Loaded, job: &Job) -> Result<(), StoreError> {
    if matches!(job.status, Status::Done | Status::Cancelled) || row.place == Place::Dropped {
        return Err(StoreError::Refused(Refusal::Finished));
    }
    Ok(())
}

fn plan_on(tx: &Transaction, row: &Loaded, act: &LookAct) -> Result<Change, StoreError> {
    // 程式不自己判斷該不該標；審計畫的 AI 說的走 `from_review`。
    if act.actor == Actor::Program {
        return refuse(act, "程式不能標");
    }
    let (table, job) = thaw(tx, row)?;
    still_open(row, &job)?;
    if marked(tx, row.id)? {
        return refuse(act, "它已經標過了");
    }
    match act.actor {
        // 網頁那個框只在方向確認那一頁勾得上。
        Actor::Web { .. } if !page_may_mark(&table, &job) => {
            return refuse(act, "不在方向確認那一關");
        }
        Actor::Cli { .. } if act.why.is_none() => {
            return refuse(act, "要寫為什麼要使用者本人看（--why）");
        }
        _ => {}
    }
    if approve_gate(&table).is_none() {
        return refuse(act, "它的步驟表沒有核准計畫那一關，標了沒有用");
    }
    let (state, risk_from) = raised(&job);
    let note = Note::PlanLookSet {
        who: who(act).to_string(),
        why: act.why.as_ref().map(|w| w.as_str().to_string()),
        risk_from,
    };
    Ok(change_state(row, state, note))
}

/// 沒標的，網頁現在標不標得上：停在方向確認、表裡有核准計畫那一關。標過沒有由叫的人先看。
pub fn page_may_mark(table: &Table, job: &Job) -> bool {
    stops_at(table, job, GateKind::ConfirmDirection) && approve_gate(table).is_some()
}

fn plan_off(tx: &Transaction, row: &Loaded, act: &LookAct) -> Result<Change, StoreError> {
    if act.actor == Actor::Program || act.editor {
        return refuse(act, "只有使用者本人拿得掉");
    }
    let (frozen, job) = (frozen(tx, &row.fingerprint)?, parse_state(row)?);
    still_open(row, &job)?;
    if !marked(tx, row.id)? {
        // 換版前就開著的分頁把風險高畫成勾著，取消勾是改成低；現在的網頁沒標就是空框，不會送這個。
        if risk::may_lower(&frozen.table, &job, act.actor.by()).is_err() {
            return refuse(act, "它沒有標");
        }
        let note = Note::RiskSet {
            from: risk::HIGH.to_string(),
            to: risk::LOW.to_string(),
        };
        return Ok(change_state(row, with_risk(&job, risk::LOW), note));
    }
    if lowers(tx, row.id, &frozen, &job, act.actor.by())? {
        let risk_to = Some(risk::LOW.to_string());
        let note = Note::PlanLookCleared { risk_to };
        return Ok(change_state(row, with_risk(&job, risk::LOW), note));
    }
    Ok(unchanged(row, Note::PlanLookCleared { risk_to: None }))
}

/// 拿掉標記時風險一起改成低：網頁在方向確認那關按的、沒有會自己過的授權。有授權時不用改低，審過就會往下做。
fn lowers(
    conn: &Connection,
    job: JobId,
    frozen: &Frozen,
    state: &Job,
    by: By,
) -> Result<bool, StoreError> {
    Ok(!grant::plan_will_pass(conn, job, frozen)?
        && risk::may_lower(&frozen.table, state, by).is_ok())
}

/// 審計畫那格這一筆交回的，要標上（或補上原因）時：改過風險的狀態、要存的標記、要記的歷史。
/// 由 `apply_in` 在算下一步之前叫。答的剛好是「不用」、題目沒問過、不是審計畫那格都是 `None`。
pub(super) fn from_review(
    tx: &Transaction,
    row: &Loaded,
    act: &Act,
) -> Result<Option<(String, Mark, Note)>, StoreError> {
    let (Actor::Program, Event::Passed { run, .. } | Event::Failed { run, .. }) =
        (act.actor, &act.event)
    else {
        return Ok(None);
    };
    // 讀不出狀態、表的，後面的 `walk` 用同一份資料照樣拒絕。
    let (Ok(job), Ok(frozen)) = (parse_state(row), frozen(tx, &row.fingerprint)) else {
        return Ok(None);
    };
    let Status::Running { step, run: now } = job.status else {
        return Ok(None);
    };
    let table = &frozen.table;
    if now != *run || !asks_to_look(&frozen, step) {
        return Ok(None);
    }
    let said = match &act.said {
        Some(Said::Gave(g)) => (g.lines.iter())
            .find(|(name, _)| name == LOOK_FIRST)
            .and_then(|(_, v)| v.as_str()),
        _ => None,
    };
    let said = said.map(str::trim).filter(|s| !s.is_empty());
    if said == Some(LOOK_FIRST_NO) || approve_gate(table).is_none() {
        return Ok(None);
    }
    let why = said.unwrap_or(NO_ANSWER).to_string();
    let mark = match mark_of(tx, row.id)? {
        // 使用者、編輯器裡的 AI 先標的：誰標的不動，它的原因另外存。
        Some(m) if m.who != REVIEW => Mark {
            review_why: Some(why.clone()),
            ..m
        },
        _ => Mark {
            who: REVIEW.to_string(),
            why: Some(why.clone()),
            review_why: None,
        },
    };
    let (state, risk_from) = raised(&job);
    let state = serde_json::to_string(&state).map_err(|e| StoreError::BadState {
        job: row.id,
        detail: e.to_string(),
    })?;
    let note = Note::PlanLookSet {
        who: REVIEW.to_string(),
        why: Some(why),
        risk_from,
    };
    Ok(Some((state, mark, note)))
}

/// 刪掉標記；沒有的不動。
pub(super) fn clear(tx: &Transaction, job: JobId) -> Result<(), StoreError> {
    tx.execute("DELETE FROM plan_looks WHERE job_id = ?1", [job])?;
    Ok(())
}

/// 存標記（有舊的就換掉）。
pub(super) fn save(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    mark: &Mark,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT OR REPLACE INTO plan_looks (job_id, who, why, review_why, at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![job, mark.who, mark.why, mark.review_why, now],
    )?;
    Ok(())
}

/// 改版換回（`apply.rs` 的 `undo_upgrade`）會連風險一起還原：標著的補回高，不然核准計畫那一關會整個跳過。要在接著走之前叫。
/// `switch_back` 不用叫：換過去之後才標的，版本號動過，它本來就不收。
pub(super) fn keep_high(tx: &Transaction, id: JobId, job: &mut Job) -> Result<(), StoreError> {
    if marked(tx, id)? {
        *job = raised(job).0;
        job.plan_held = true;
    }
    Ok(())
}

/// 低風險的改成高，回改完的與原本是什麼；不是低的（高、表沒宣告風險）不動。
fn raised(job: &Job) -> (Job, Option<String>) {
    match risk::value(job) {
        Some(risk::LOW) => (with_risk(job, risk::HIGH), Some(risk::LOW.to_string())),
        _ => (job.clone(), None),
    }
}

pub(super) fn with_risk(job: &Job, to: &str) -> Job {
    let mut job = job.clone();
    job.facts
        .insert(risk::RISK.to_string(), Value::Str(to.to_string()));
    job
}

/// 計畫審過之後停不停，步驟表以外還要看的。
#[derive(Debug, Clone, Copy)]
pub struct PlanStops {
    /// 使用者開著〔做到好〕。
    pub through: bool,
    /// 開著〔計畫審查通過後直接執行〕或〔做到好〕，而且表裡有審計畫的格子。
    pub agreed: bool,
    /// 上面的統籌工作勾著〔子工作計畫審查通過後直接執行〕，管得到這件。
    pub lead: bool,
    /// 標了「計畫要使用者本人看」：哪一種授權都過不了，一定停。
    pub marked: bool,
    /// 審計畫的 AI 會被問「要不要先給使用者看」：它說要，本來不停的也會停。
    pub review_may_hold: bool,
    /// 標了「不用管」「抓重點」、按〔確認方向〕時會替使用者勾上〔計畫審查通過後直接執行〕的（`by_label`）：`skip`、`gist`。
    pub label: Option<&'static str>,
}

impl PlanStops {
    pub(in crate::store) fn read(
        conn: &Connection,
        job: JobId,
        frozen: &Frozen,
    ) -> Result<PlanStops, StoreError> {
        Ok(PlanStops {
            through: grant::through_on(conn, job)?,
            agreed: grant::plan_agreed(conn, job, &frozen.table)?,
            lead: grant::lead_plan(conn, job, frozen)?,
            marked: marked(conn, job)?,
            review_may_hold: review_may_hold(frozen),
            label: by_label(conn, job, frozen)?,
        })
    }

    /// 有一種授權會代使用者過核准計畫那一關（不看標記）。不算標籤：按過沒帶記號的〔確認方向〕之後，標籤已經不會勾上。
    fn agreed_by_any(self) -> bool {
        self.through || self.agreed || self.lead
    }

    /// 說得出不會停、或還不知道停不停；本來就會停、沒有那一關的是假的。標籤算進來：只給寫方向的題目用，那時還沒按〔確認方向〕。
    pub fn passes(&self, gate: &PlanGate) -> bool {
        match gate {
            PlanGate::NoPlan | PlanGate::NoGate => false,
            _ if self.marked => false,
            PlanGate::Stops { .. } => self.agreed_by_any() || self.label.is_some(),
            PlanGate::Skips { .. } | PlanGate::Later { .. } => true,
        }
    }
}

/// 問的是哪一份計畫。計畫交了才勾〔計畫審查通過後直接執行〕的，兩份答案相反。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhichPlan {
    /// 眼前這份；還沒寫的，就是正要寫的那份。
    Now,
    /// 同上，假設現在就換掉目標或說明（`job edit` 只看的那次）。
    NowIfEdited,
    /// 之後寫的（還沒交出題目的、退回重寫的）。
    Later,
}

/// 計畫會不會停下給使用者看。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WillStop {
    /// 步驟表沒有核准計畫那一關。
    NoGate,
    /// 已經過了那一關，或工作結束了。
    Past,
    Stops,
    /// 審過就往下做；審計畫的 AI 說要先給使用者看時還是會停。
    Passes,
    /// 要看之後才有的資料。
    Unsure,
}

/// 見 `WillStop`。由上往下，中了就停。
pub(in crate::store) fn plan_will_stop(
    conn: &Connection,
    job: JobId,
    frozen: &Frozen,
    state: &Job,
    which: WhichPlan,
) -> Result<WillStop, StoreError> {
    let table = &frozen.table;
    if matches!(state.status, Status::Done | Status::Cancelled) || plan_passed(table, state) {
        return Ok(WillStop::Past);
    }
    let Some(gate) = approve_gate(table) else {
        return Ok(WillStop::NoGate);
    };
    let stops = PlanStops::read(conn, job, frozen)?;
    if stops.marked {
        return Ok(WillStop::Stops);
    }
    let agreed = match which {
        WhichPlan::Later => stops.agreed_by_any(),
        // 已經停在那裡、或交回的完成條件跟核准過的不同：哪一種授權、風險低都不代過。
        _ if at_plan_gate(table, state) || replaces_locked(table, state, gate) => {
            return Ok(WillStop::Stops);
        }
        _ => {
            let edited = which == WhichPlan::NowIfEdited;
            grant::plan_passes_by(conn, job, frozen, &state.status, edited)?.is_some()
        }
    };
    if agreed {
        return Ok(WillStop::Passes);
    }
    let gate = plan_gate(table, &state.facts).map_err(StoreError::Refused)?;
    Ok(match gate {
        PlanGate::Skips { .. } => WillStop::Passes,
        PlanGate::Later { .. } => WillStop::Unsure,
        PlanGate::NoPlan | PlanGate::NoGate | PlanGate::Stops { .. } => WillStop::Stops,
    })
}

/// 照標籤會替使用者勾〔計畫審查通過後直接執行〕的：`jobs.depth` 在 `PASSING_DEPTHS` 裡、審計畫的每一格都問過
/// 「要不要先給使用者看」（跟統籌工作的勾一樣嚴，`every_review_asks`）、他沒取消過這件的〔計畫審查通過後直接執行〕。
/// 跟停在哪一關無關；三個都成立才回 `skip`／`gist`。
pub(in crate::store) fn by_label(
    conn: &Connection,
    job: JobId,
    frozen: &Frozen,
) -> Result<Option<&'static str>, StoreError> {
    let depth: Option<String> =
        conn.query_row("SELECT depth FROM jobs WHERE id = ?1", [job], |r| r.get(0))?;
    let Some(label) = (PASSING_DEPTHS.iter().copied()).find(|d| depth.as_deref() == Some(*d))
    else {
        return Ok(None);
    };
    if !every_review_asks(frozen) {
        return Ok(None);
    }
    let taken_off: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM grants WHERE job_id = ?1 AND what = 'plan' AND given = 0)",
        [job],
        |r| r.get(0),
    )?;
    Ok((!taken_off).then_some(label))
}

/// 表裡有方向確認那一關，而且還沒走過（還沒開始、還在前面、正停在那裡）。沒有那一關的（自訂的表）是假的。
pub(in crate::store) fn before_direction(table: &Table, state: &Job) -> bool {
    let is = |s: &usize| gate_ask(ask_at(table, *s)) == GateAsk::Kind(GateKind::ConfirmDirection);
    let Some(gate) = (0..table.steps.len()).find(is) else {
        return false;
    };
    match state.status {
        Status::Pending => true,
        Status::Done | Status::Cancelled => false,
        _ => step_of(&state.status).is_some_and(|at| at <= gate),
    }
}

/// 方向還沒確認、按〔確認方向〕時會照標籤替他勾上的：回標籤。標了要使用者本人看、本來就不停、沒有那一關的都是 `None`。
pub(in crate::store) fn label_ahead(
    conn: &Connection,
    job: JobId,
    frozen: &Frozen,
    state: &Job,
) -> Result<Option<&'static str>, StoreError> {
    if !before_direction(&frozen.table, state) || marked(conn, job)? {
        return Ok(None);
    }
    let Some(label) = by_label(conn, job, frozen)? else {
        return Ok(None);
    };
    let stops = plan_will_stop(conn, job, frozen, state, WhichPlan::Now)?;
    Ok((stops == WillStop::Stops).then_some(label))
}

/// 同 `label_ahead`，而且正停在方向確認：卡上畫那行字、按下去會勾上。
pub(in crate::store) fn label_pass(
    conn: &Connection,
    job: JobId,
    frozen: &Frozen,
    state: &Job,
) -> Result<Option<&'static str>, StoreError> {
    if !at_direction(&frozen.table, state) {
        return Ok(None);
    }
    label_ahead(conn, job, frozen, state)
}

/// 正停在方向確認那一關。
pub(in crate::store) fn at_direction(table: &Table, state: &Job) -> bool {
    stops_at(table, state, GateKind::ConfirmDirection)
}

/// 已經走過核准計畫那一關。
pub fn plan_passed(table: &Table, state: &Job) -> bool {
    let at = step_of(&state.status);
    at.zip(approve_gate(table))
        .is_some_and(|(at, gate)| at > gate)
}

/// 正停在核准計畫那一關。
pub fn at_plan_gate(table: &Table, state: &Job) -> bool {
    stops_at(table, state, GateKind::ApprovePlan)
}

/// 核准計畫那一關是第幾格。
fn approve_gate(table: &Table) -> Option<usize> {
    let is = |s: &usize| gate_ask(ask_at(table, *s)) == GateAsk::Kind(GateKind::ApprovePlan);
    (0..table.steps.len()).find(is)
}

/// 停在 `kind` 那種關卡。
fn stops_at(table: &Table, job: &Job, kind: GateKind) -> bool {
    matches!(
        job.status,
        Status::WaitingYou { step, why: Why::Gate, .. }
            if gate_ask(ask_at(table, step)) == GateAsk::Kind(kind)
    )
}

/// 現在在第幾格；還沒開始、結束了的是 `None`。
pub fn step_of(status: &Status) -> Option<usize> {
    match status {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => Some(*step),
        Status::Pending | Status::Done | Status::Cancelled => None,
    }
}

/// 這件有審計畫的格子，而且那格的題目問過「要不要先給使用者看」：答「要」就會停。
pub fn review_may_hold(frozen: &Frozen) -> bool {
    (grant::reviews_plan(&frozen.table).into_iter()).any(|s| asked(frozen, s, LOOK_FIRST))
}

/// 至少有一格審計畫，而且每一格的題目都問過：統籌工作的勾只代過這種（`grant.rs` 的 `lead_plan`），沒問過的照停。
pub(super) fn every_review_asks(frozen: &Frozen) -> bool {
    let reviews = grant::reviews_plan(&frozen.table);
    !reviews.is_empty() && reviews.into_iter().all(|s| asked(frozen, s, LOOK_FIRST))
}

/// 第 `step` 格是審計畫、題目問過「要不要先給使用者看」。
fn asks_to_look(frozen: &Frozen, step: usize) -> bool {
    grant::reviews_plan(&frozen.table).contains(&step) && asked(frozen, step, LOOK_FIRST)
}

/// 第 `step` 格凍結的題目裡有 `word`：有 `LOOK_FIRST` 是問過「要不要先給使用者看」（舊版題目沒問的，沒答不算漏答）；
/// 有 `said::LOOSENED` 是問的是「有沒有把檢查或權限放鬆」（`grant.rs` 的 `asked_loosened`）。不是 AI 格、讀不到題目都是假的。
pub(super) fn asked(frozen: &Frozen, step: usize, word: &str) -> bool {
    match frozen.table.steps.get(step).map(|s| &s.body) {
        Some(Body::Ai { prompt, .. }) => {
            (frozen.files.get(prompt)).is_some_and(|text| text.contains(word))
        }
        _ => false,
    }
}
