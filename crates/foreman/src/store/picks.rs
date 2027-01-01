//! AI 問的一題能不能到期照預設答：程式照這裡判，不只看 AI 自己標的「退得掉」。
//!
//! - 只判、不寫：`apply.rs` 的 `write_asked` 照判出來的原因存 `questions.held_why`，有原因的 `undoable` 存 0（一直等你）。
//! - 到期、答題、畫面都不看這裡：它們看 `undoable` 那一欄，存 0 就自己換成「一直等你」。
//! - 原因的字同時寫在 `migrations/075_question_held.sql` 的 CHECK，`tests/store_picks.rs` 逐個對回。

use super::said::SaidQuestion;
use foreman_core::said::HANDOFF;
use foreman_core::table::{Body, MERGE, Step, Table};

/// 這題為什麼一直等你、不到期照預設答。判斷的先後見 `held_why`。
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

/// 這題要不要一直等你：第一個成立的就是原因；都不成立回 `None`，照 AI 標的到期照預設答。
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

fn is_merge(s: &Step) -> bool {
    matches!(&s.body, Body::Program { action, .. } if action == MERGE)
}

/// 交接（改程式的）或結論（討論與量測的）都交 `said::HANDOFF`。
fn gives_handoff(s: &Step) -> bool {
    matches!(&s.body, Body::Ai { gives, .. } if gives.iter().any(|g| g == HANDOFF))
}
