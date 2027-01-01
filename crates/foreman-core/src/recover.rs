//! 查停下原因的 AI 查完之後，程式要不要自己動手：判斷表。只看輸入算答案，資料檔那層把要查的事查好放進 `Seen`，
//! 照回的 `Plan` 送 `decide::Event::Recover` 或不送。每一列的例子在 `tests/recover_rules.rs`。
//!
//! 刻意這樣，改之前先讀：
//! - 只有「再跑一次多半會過」會自己動手；「做事的 AI 改得了」先等使用者（退回去修由之後的線加），「要你決定」一律等。
//! - AI 格子判「不過」不重跑：那是那一格的 AI 自己判的結果，重跑等於換一個 AI 再判一次，可能把該擋的放過去。
//!   狀態機（`decide` 收 `Recover` 那段）自己也擋一次，從別的入口送也不收。
//! - 不該動的檔變了、一個測試都沒跑到（含全部跳過）、這一格自動重跑過一次、不在本週或沒按過開始：不管查到什麼都等。
//! - 合併那格只在使用者本人按過〔合併〕的就是現在這一版時才重跑；停在「不過」不重跑：合併前那兩道擋照「按重試退回哪一格」
//!   判會不會合進去，退回點跨過合併關卡時會判成不會合而放行，程式重跑卻是直接重做合併。
//! - 每格最多自動重跑一次：再停多半不是碰巧，不再讓查的 AI 判第二次。使用者本人按過回答才重算；
//!   要放寬先看巡查紀錄裡「自動重跑後又停、再跑一次就過」的有幾次。
//! - `match` 都不寫萬用分支：多一種停下原因、格子種類就編不過，逼人決定那一種要不要自己動手。

use crate::decide::{Status, Why};
use crate::table::{Body, MERGE, Table};

/// 查的 AI 的判斷（`foreman` 的 `worker/checkup.rs` 的 `Verdict` 一對一轉過來）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// 再跑一次多半會過。
    Again,
    /// 做事的 AI 改得了。
    Fixable,
    /// 要你決定。
    You,
}

/// 資料檔那層查好的事。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Seen {
    /// 不該動的檔變了（或比不出有沒有變）。
    pub tools_changed: bool,
    /// 真的跑過的那次，檢查一個測試都沒跑到，或全部跳過。
    pub no_tests: bool,
    /// 停在合併那格時：使用者本人按〔合併〕時看到的那一版就是 PR 現在這一版。別的格子不看。
    pub merge_pressed: bool,
    /// 這一格自動重跑過、之後使用者本人沒按過任何回答。
    pub done_once: bool,
    /// 放在本週、而且按過〔開始〕（`place::may_go`）。
    pub may_go: bool,
}

/// 判斷的結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// 程式自己重跑停下的那一格。
    Again,
    /// 不動，等使用者；為什麼記進資料檔（`foreman` 的 `store/checkup.rs` 轉成代號）。
    Wait(Hold),
}

/// 等使用者的原因，一種一個值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// 不是停在沒過或沒做完，或那一格在表裡找不到、是關卡（防呆，排進「要查」的只有這兩種）。
    NotAStop,
    /// 不該動的檔變了。
    ToolsChanged,
    /// 一個測試都沒跑到或全部跳過。
    NoTests,
    /// 這一格自動重跑過一次，使用者之後還沒按過。
    DoneOnce,
    /// 查的 AI 判「要你決定」。
    Asked,
    /// 查的 AI 判「做事的 AI 改得了」：還不會自己退回去修。
    FixLater,
    /// 不在本週，或這次進本週後沒按過〔開始〕。
    NotThisWeek,
    /// AI 格子判不過。
    AiFailed,
    /// 合併那格，使用者本人沒按過現在這一版的〔合併〕。
    MergeNotPressed,
    /// 合併那格判不過。
    MergeFailed,
}

impl Hold {
    pub const ALL: [Hold; 10] = [
        Hold::NotAStop,
        Hold::ToolsChanged,
        Hold::NoTests,
        Hold::DoneOnce,
        Hold::Asked,
        Hold::FixLater,
        Hold::NotThisWeek,
        Hold::AiFailed,
        Hold::MergeNotPressed,
        Hold::MergeFailed,
    ];

    /// 存進資料檔（`checkups.action_why`）的英文代號，網頁與指令照它印字；`tests/recover_rules.rs` 釘著每一種。
    pub fn code(self) -> &'static str {
        match self {
            Hold::NotAStop => "not_a_stop",
            Hold::ToolsChanged => "tools_changed",
            Hold::NoTests => "no_tests",
            Hold::DoneOnce => "done_once",
            Hold::Asked => "asked",
            Hold::FixLater => "fix_later",
            Hold::NotThisWeek => "not_this_week",
            Hold::AiFailed => "ai_failed",
            Hold::MergeNotPressed => "merge_not_pressed",
            Hold::MergeFailed => "merge_failed",
        }
    }

    pub fn parse(code: &str) -> Option<Hold> {
        Hold::ALL.into_iter().find(|h| h.code() == code)
    }
}

/// 停在 `why` 的這一格是不是 AI 格子判不過：這種不自己重跑。狀態機收 `Recover` 時也問這一支。
pub fn ai_failed(body: &Body, why: &Why) -> bool {
    matches!((body, why), (Body::Ai { .. }, Why::Failed { .. }))
}

/// 照判斷表算要不要自己重跑，先後見檔頭。
pub fn plan(table: &Table, status: &Status, answer: Answer, seen: &Seen) -> Plan {
    let Status::WaitingYou { step, why, .. } = status else {
        return Plan::Wait(Hold::NotAStop);
    };
    let stopped = match why {
        Why::Failed { .. } | Why::Broken { .. } => true,
        Why::Gate
        | Why::MissingFact { .. }
        | Why::ChildCancelled { .. }
        | Why::AfterCancelled { .. }
        | Why::WrapUp => false,
    };
    let Some(body) = table.steps.get(*step).map(|s| &s.body).filter(|_| stopped) else {
        return Plan::Wait(Hold::NotAStop);
    };
    let merge = match body {
        Body::Program { action, .. } => action == MERGE,
        Body::Ai { .. } | Body::Children { .. } => false,
        Body::Gate { .. } => return Plan::Wait(Hold::NotAStop),
    };
    let hold = if seen.tools_changed {
        Hold::ToolsChanged
    } else if seen.no_tests {
        Hold::NoTests
    } else if seen.done_once {
        Hold::DoneOnce
    } else {
        match answer {
            Answer::You => Hold::Asked,
            Answer::Fixable => Hold::FixLater,
            Answer::Again if !seen.may_go => Hold::NotThisWeek,
            Answer::Again if ai_failed(body, why) => Hold::AiFailed,
            Answer::Again if merge && !seen.merge_pressed => Hold::MergeNotPressed,
            Answer::Again if merge && matches!(why, Why::Failed { .. }) => Hold::MergeFailed,
            Answer::Again => return Plan::Again,
        }
    };
    Plan::Wait(hold)
}
