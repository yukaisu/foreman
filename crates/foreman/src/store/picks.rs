//! AI 問的一題能不能照預設答（交題目當下或到期）：程式照這裡判，不只看 AI 自己標的「退得掉」。
//!
//! - 只判、不寫：`apply.rs` 的 `write_asked` 照判出來的原因存 `questions.held_why`，有原因的 `undoable` 存 0（一直等你）。
//! - 到期、答題、畫面都不看這裡：它們看 `undoable` 那一欄，存 0 就自己換成「一直等你」。
//! - 原因的字同時寫在 `migrations/075_question_held.sql` 的 CHECK，`tests/store_picks.rs` 逐個對回。

use super::StoreError;
use super::said::{Picked, SaidOption, SaidQuestion};
use foreman_core::said::HANDOFF;
use foreman_core::table::{Body, MERGE, Step, Table};
use rusqlite::{Connection, OptionalExtension};

/// 這題為什麼一直等你、不照預設答。判斷的先後見 `held_why`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// AI 自己標退不掉。
    Undoable,
    /// AI 答要使用者動手、或答案只有他知道。
    NeedsYou,
    /// AI 沒答要不要使用者動手：寧可多問一次，當成要。
    Unmarked,
    /// 討論的步驟表問的：交看法時他沒回不算同意。
    Topic,
    /// 寫交接或結論那一格問的：改選只能另開一件。
    Closing,
    /// 合併那一格之後問的：改選只能另開一件。
    AfterMerge,
    /// 讀不到這次執行或步驟表：認不出在哪一格，寧可多等。
    Unknown,
}

impl Held {
    /// 全部原因，只是列出來給測試對資料檔的 CHECK；判斷的先後見 `held_why`。
    pub const ALL: [Held; 7] = [
        Held::Undoable,
        Held::NeedsYou,
        Held::Unmarked,
        Held::Topic,
        Held::Closing,
        Held::AfterMerge,
        Held::Unknown,
    ];

    /// 存進 `questions.held_why` 的字。
    pub fn as_str(self) -> &'static str {
        match self {
            Held::Undoable => "undoable",
            Held::NeedsYou => "needs_you",
            Held::Unmarked => "unmarked",
            Held::Topic => "topic",
            Held::Closing => "closing",
            Held::AfterMerge => "after_merge",
            Held::Unknown => "unknown",
        }
    }
}

/// 這題要不要一直等你：第一個成立的就是原因；都不成立回 `None`，再由 `go_on` 判要不要當場答。
///
/// `at` 是這次執行的步驟表與第幾格；讀不到（升級補列前的舊工作、表讀不出來）給 `None`，
/// 前兩點照判，其他一律 `Unknown`。
pub fn held_why(at: Option<(&Table, usize)>, q: &SaidQuestion) -> Option<Held> {
    if !q.undoable {
        return Some(Held::Undoable);
    }
    match q.needs_you {
        Some(true) => return Some(Held::NeedsYou),
        None => return Some(Held::Unmarked),
        Some(false) => {}
    }
    let Some((table, step)) = at else {
        return Some(Held::Unknown);
    };
    let Some(here) = table.steps.get(step) else {
        return Some(Held::Unknown);
    };
    if table.work_type.as_deref() == Some("topic") {
        return Some(Held::Topic);
    }
    let merge_at = table.steps.iter().position(is_merge);
    if merge_at.is_some_and(|m| step > m) {
        return Some(Held::AfterMerge);
    }
    if gives_handoff(here) {
        return Some(Held::Closing);
    }
    None
}

/// 已經合併、收尾、做完或放棄的：`Ok` 是要另開的哪一種，`Err` 是不能改的原因；還在做的回 `None`，照 `where_to` 往下判。
fn ended(now: &Now) -> Option<Result<Ended, &'static str>> {
    use foreman_core::decide::{Status as S, Why};
    use foreman_core::place::Place;
    let status = &now.job.status;
    let done = matches!(status, S::Done) || now.place == Place::Done;
    let dropped = matches!(status, S::Cancelled) || now.place == Place::Dropped;
    if now.merged || foreman_core::switch::passed_one_way(now.job, now.table).is_some() {
        return Some(Ok(Ended::Merged));
    }
    // 放棄而沒合併過：沒有改動進過 main，要做就〔重新開啟〕，不多一條路。
    if dropped {
        return Some(Err(DROPPED));
    }
    if done {
        return Some(Ok(Ended::Done));
    }
    let wrapping = matches!(
        status,
        S::WaitingYou {
            why: Why::WrapUp,
            ..
        }
    );
    wrapping.then_some(Ok(Ended::Wrapped))
}

fn is_merge(s: &Step) -> bool {
    matches!(&s.body, Body::Program { action, .. } if action == MERGE)
}

/// 交接（改程式的）或結論（討論與量測的）都交 `said::HANDOFF`。
fn gives_handoff(s: &Step) -> bool {
    matches!(&s.body, Body::Ai { gives, .. } if gives.iter().any(|g| g == HANDOFF))
}

/// 同一格同一次進格，最多幾次交題目被當場答掉；到了之後這次進格再問的題都停下等你（防 AI 一直問、一直燒額度）。
/// 一次交好幾題算一次；沿用你之前選的也算。3 是估的，常看到 AI 停在第 4 次、題目又都合理時再放寬。
pub const AUTO_ROUNDS: i64 = 3;

/// `held_why` 沒原因的題，交題目當下怎麼處理（`go_on` 回的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Go {
    /// 停下等你：這一步當場答太多次、你上次選的這次對不上，或會替你暫停、等別件、不做。
    Hold,
    /// 照你之前選的答：`key` 是這次選項裡同樣字的那個，`from` 是你選過的那一題的 `questions.id`。
    Kept { key: String, from: i64 },
    /// 照 AI 的建議（`default`）答。
    Auto,
}

/// `held_why` 回 `None` 的題要不要當場答（`apply.rs` 的 `write_asked` 在還沒寫這次任何一列時叫）。先後：
/// 1. 這件第 `step` 格第 `entry` 次進格、這次執行以外，已經有 `AUTO_ROUNDS` 次執行的題被當場答掉 → `Hold`。
///    排在沿用前面：AI 一直重問你選過的同一題也要停（拿掉先後 `tests/store_picks.rs`「一直重問同一題第 4 次也停」會紅）。
/// 2. 這件裡你親手選過（答或改選）、或沿用過的同一題（題目原文一字不差，不比在哪一格）：取最新那列。
///    你選的那個、或這次同樣字的那個選項帶去向 → `Hold`；這次的選項裡有一字不差的 → `Kept`；沒有 → `Hold`。
/// 3. 其他 → `Auto`。`SaidQuestion::trouble` 已擋「退得掉的題 `default` 帶去向」，照建議答不會動工作去向。
pub(super) fn go_on(
    conn: &Connection,
    job: super::JobId,
    run: i64,
    (step, entry): (i64, i64),
    q: &SaidQuestion,
) -> Result<Go, StoreError> {
    let rounds: i64 = conn.query_row(
        "SELECT count(DISTINCT q.run) FROM questions q JOIN runs r ON r.job_id = q.job_id AND r.run = q.run \
         WHERE q.job_id = ?1 AND r.step = ?2 AND r.entry = ?3 AND q.run <> ?4 AND q.auto_at IS NOT NULL",
        rusqlite::params![job, step, entry, run],
        |r| r.get(0),
    )?;
    if rounds >= AUTO_ROUNDS {
        return Ok(Go::Hold);
    }
    let before: Option<(i64, String, String)> = conn
        .query_row(
            "SELECT id, coalesce(options, '[]'), answer FROM questions \
             WHERE job_id = ?1 AND question = ?2 AND answer IS NOT NULL \
             AND (answered_by IN ('web', 'cli') OR kept_from IS NOT NULL) ORDER BY id DESC LIMIT 1",
            rusqlite::params![job, q.text],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((from, options, key)) = before else {
        return Ok(Go::Auto);
    };
    // 選項讀不懂（只有手改資料檔）當成對不上：寧可等你。
    let old: Vec<SaidOption> = serde_json::from_str(&options).unwrap_or_default();
    let Some(old) = old.into_iter().find(|o| o.key == key) else {
        return Ok(Go::Hold);
    };
    if old.goes.is_some() {
        return Ok(Go::Hold);
    }
    Ok(match q.options.iter().find(|o| o.text == old.text) {
        Some(o) if o.goes.is_none() => Go::Kept {
            key: o.key.clone(),
            from,
        },
        _ => Go::Hold,
    })
}

/// 改選時工作要怎麼走（`where_to` 回的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Can {
    /// 回到第幾格（問那題的那一格）重做：在跑的叫停。
    Redo(usize),
    /// 只換答案、不動工作。
    Keep(Keep),
    /// 不能改，畫面寫這句原因。
    Not(&'static str),
    /// 這件已經合併、收尾或做完：改選會另開一件工作去改（`repick_later.rs`），畫面寫 `Ended::says`。
    Elsewhere(Ended),
    /// 這題已經另開過、那件還沒結束：選一樣的回那件，選別的不收。
    Fixed(Fixed),
}

/// 改選要另開一件的三種：新那件的說明照這個寫（`repick_later.rs`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// PR 已合併、走過合併那格。
    Merged,
    /// 停在收尾、沒有合併過。
    Wrapped,
    /// 做完、沒有合併過（量測、報告這類）。
    Done,
}

impl Ended {
    /// 畫面寫的那句。
    pub fn says(self) -> &'static str {
        match self {
            Ended::Merged => MERGED,
            Ended::Wrapped => WRAPPED,
            Ended::Done => DONE,
        }
    }
}

/// 這題合併後改選另開的那件（`repick_later.rs` 的 `fixed_for` 查的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fixed {
    pub job: super::JobId,
    /// 那件的編號（C1004 這種）；還沒編到是 `None`。
    pub code: Option<String>,
    /// 新那件改成的選項 key 與字。
    pub now_key: String,
    pub now: String,
    /// 那件已經做完。
    pub done: bool,
}

/// 只換答案的兩種。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// 同一次執行還有別題沒答：這題的答案 AI 還沒拿到，跟另一題一起交給它。
    SameRun,
    /// 被退回到問那題之前的格子：走到那一格時派工單會帶。
    NotYet,
}

/// 這件工作現在的樣子，`where_to` 要看的那幾樣。
pub struct Now<'a> {
    pub table: &'a Table,
    pub job: &'a foreman_core::decide::Job,
    pub place: foreman_core::place::Place,
    pub started: bool,
    /// PR 已經合併。
    pub merged: bool,
    /// 狀態裡現在這次執行（在跑的那次）還有幾題沒答。
    pub left_now: i64,
    /// 這題合併後改選另開過的那件（放棄而沒重新開啟的不算）。
    pub fixed: Option<&'a Fixed>,
    /// 照這件另開一件會被擋的原因（併進別件、步驟表改版、統籌工作）。
    pub no_copy: Option<&'static str>,
}

pub const MERGED: &str = "此工作已合併。變更選項將另建一件工作處理。";
pub const DONE: &str = "此工作已完成。變更選項將另建一件工作處理。";
pub const MERGING: &str = "正在合併，目前無法修改";
pub const WRAPPED: &str = "此工作已收尾。變更選項將另建一件工作處理。";
pub const DROPPED: &str = "此工作已放棄，如需繼續請按〔重新開啟〕";
/// 合併後改選另開時，選項帶去向（先不做、暫停）不收：那是對原本那件的處置，合併後沒意義。
pub const GOES_LATER: &str = "此選項在合併後不適用，無法選擇";
pub const RESUME: &str = "請先恢復工作再修改";
pub const CHILDREN: &str = "子工作尚未完成，完成後再修改";
pub const STUCK: &str = "請先處理此工作目前待處理的事項再修改";
pub const GONE: &str = "步驟已變更，請直接在〔對話〕說明";
pub const OTHER: &str = "AI 正在等待另一題的回答，請先回答該題再修改";
pub const NEWER: &str = "此題 AI 之後又問了一次，請修改最新的那筆";

/// 「同一句題目有較新、而且答了的一列」（表名要叫 `q`）：`superseded`、`for_order`、合併卡（`facts.rs` 的 `defaulted`）共用，
/// 三處對「較新的列」說法才一致。不算還沒答的：現在這次執行還在等的那列由 `asked_again_now` 另外擋，
/// 永遠不會答的（那次執行停了、移出本週）不該讓舊答案卡住、派工單也要照舊列舊的
/// （拿掉 `n.answer IS NOT NULL` `tests/store_picks.rs`「還沒答的新一列不蓋掉舊的」會紅）。
pub(super) const NEWER_ANSWERED: &str = "EXISTS (SELECT 1 FROM questions n WHERE n.job_id = q.job_id \
     AND n.question = q.question AND n.id > q.id AND n.answer IS NOT NULL)";

/// 這件裡有同一句題目、較新而且答了的一列：較舊那列不能再改（改了也沒人讀），畫面不畫、寫入不收（`apply.rs` 的 `repick_at` 先問這支）。
pub(super) fn superseded(
    conn: &Connection,
    job: super::JobId,
    id: i64,
) -> Result<bool, StoreError> {
    let sql = format!(
        "SELECT EXISTS (SELECT 1 FROM questions q WHERE q.id = ?1 AND q.job_id = ?2 AND {NEWER_ANSWERED})"
    );
    Ok(conn.query_row(&sql, rusqlite::params![id, job], |r| r.get(0))?)
}

/// 同一句題目 AI 後來又問了、現在在跑的這次執行還在等你答：舊那列不給改（`apply.rs` 的 `repick_at` 在 `superseded` 之後問）。
/// 不擋的話舊列在後面的格子、工作退回前面又問同一題時，`where_to` 會回「還沒輪到」放行，你一答新那題剛改的就被蓋掉
/// （拿掉這道 `tests/store_repick.rs`「又問同一題還在等」會紅）。
pub(super) fn asked_again_now(
    conn: &Connection,
    job: super::JobId,
    id: i64,
    now: &foreman_core::decide::Job,
) -> Result<bool, StoreError> {
    let foreman_core::decide::Status::Running { run, .. } = now.status else {
        return Ok(false);
    };
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM questions q JOIN questions n ON n.job_id = q.job_id AND n.question = q.question \
         AND n.id > q.id WHERE q.id = ?1 AND q.job_id = ?2 AND n.run = ?3 AND n.answer IS NULL)",
        rusqlite::params![id, job, super::apply::sql_int(run)?],
        |r| r.get(0),
    )?)
}

/// 照預設答掉（或改選過）的一題，現在改選的話工作怎麼走。畫面（要不要畫〔改選〕、寫什麼原因）與寫入（`apply.rs` 的 `repick`、
/// `repick_later.rs` 的 `open_for_pick`）問同一支，由上往下第一個對到的算。`q_step` 是問那題那次執行的格子（`runs.step`；
/// 換過步驟表對不到的是 `GONE_STEP` 以後），`q_run` 是那次執行的編號。合併過不准退回合併之前：這裡擋一次（改成另開一件），
/// `decide` 的 `redo` 再擋一次（之後別的入口送也一樣）。
pub fn where_to(now: &Now, q_step: usize, q_run: u64) -> Can {
    use foreman_core::decide::{Status as S, Why};
    let status = &now.job.status;
    // 排第一：合併那格在跑時 `passed_one_way` 已經有值，排在後面會被當成已合併、另開一件。
    if let S::Running { step, .. } = status
        && now.table.steps.get(*step).is_some_and(is_merge)
    {
        return Can::Not(MERGING);
    }
    if let Some(elsewhere) = ended(now) {
        let why = match elsewhere {
            Ok(why) => why,
            Err(why) => return Can::Not(why),
        };
        if let Some(f) = now.fixed.filter(|f| !f.done) {
            return Can::Fixed(f.clone());
        }
        if let Some(no) = now.no_copy {
            return Can::Not(no);
        }
        return Can::Elsewhere(why);
    }
    if matches!(status, S::Pending | S::Halted { .. })
        || !foreman_core::place::may_go(now.place, now.started)
    {
        return Can::Not(RESUME);
    }
    if matches!(status, S::WaitingChildren { .. }) {
        return Can::Not(CHILDREN);
    }
    let here = match status {
        S::Ready { step } => *step,
        S::Running { step, .. } => *step,
        S::WaitingYou {
            step,
            why: Why::Gate | Why::Failed { .. } | Why::Broken { .. },
            ..
        } => *step,
        _ => return Can::Not(STUCK),
    };
    if q_step >= now.table.steps.len() {
        return Can::Not(GONE);
    }
    let running = match status {
        S::Running { run, .. } => Some(*run),
        _ => None,
    };
    if running == Some(q_run) && now.left_now > 0 {
        return Can::Keep(Keep::SameRun);
    }
    if here < q_step {
        return Can::Keep(Keep::NotYet);
    }
    if running.is_some() && now.left_now > 0 {
        return Can::Not(OTHER);
    }
    Can::Redo(q_step)
}

/// 這件 AI 先替使用者選的題（到期或當場照建議答掉的、沿用使用者之前選的、之後改選過的），照問的順序，給派工單「AI 先替使用者選的」那段。
/// 第 `step` 格第 `entry` 次進格問的不列：那幾題在「你問過的題」那段（`Reader::answered_in`）。
/// 同一句題目只列最新那列（`NEWER_ANSWERED`）：AI 後來又問了一次、也答了的，之前那列不能再改、答案也以新的為準。
pub(super) fn for_order(
    conn: &Connection,
    job: super::JobId,
    step: usize,
    entry: u32,
) -> Result<Vec<Picked>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT q.question, q.options, q.answer, q.was, q.kept_from IS NOT NULL FROM questions q \
         LEFT JOIN runs r ON r.job_id = q.job_id AND r.run = q.run \
         WHERE q.job_id = ?1 AND q.answer IS NOT NULL \
         AND (q.answered_as = 'default' OR q.was IS NOT NULL OR q.kept_from IS NOT NULL) \
         AND NOT (coalesce(r.step, -1) = ?2 AND coalesce(r.entry, -1) = ?3) \
         AND NOT {NEWER_ANSWERED} ORDER BY q.id"
    ))?;
    let step = super::apply::sql_int(step)?;
    let rows = stmt.query_map(rusqlite::params![job, step, entry], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, bool>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (text, options, key, was, kept) = row?;
        out.push(Picked {
            text,
            picked: super::read::picked(options.as_deref(), &key),
            was: was.map(|w| super::read::picked(options.as_deref(), &w)),
            kept,
        });
    }
    Ok(out)
}
