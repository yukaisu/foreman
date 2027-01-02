//! 查停下原因的 AI 查完之後，程式要不要自己動手：判斷表。只看輸入算答案，資料檔那層把要查的事查好放進 `Seen`，
//! 照回的 `Plan` 送 `decide::Event::Recover` 或不送。每一列的例子在 `tests/recover_rules.rs`。
//!
//! 刻意這樣，改之前先讀：
//! - 「再跑一次多半會過」重跑停下那一格；「做事的 AI 改得了」帶著查到的原因退回去給 AI 改，退到哪一格只照 `fix_to`；
//!   「要你決定」一律等。
//! - 退到哪一格照步驟表，不讓查的 AI 挑：退回路線都寫在表上、可預期。退回處到停下那格之間沒有做事的 AI 讀得到建議、
//!   審查的 AI 沒寫退回處（原格重做等於換一個 AI 重判）時等使用者。狀態機收 `Recover::Fix` 時自己再叫一次 `fix_to`。
//! - AI 格子判「不過」不重跑：那是那一格的 AI 自己判的結果，重跑等於換一個 AI 再判一次，可能把該擋的放過去。
//!   狀態機（`decide` 收 `Recover` 那段）自己也擋一次，從別的入口送也不收。
//! - 不該動的檔變了、一個測試都沒跑到（含全部跳過）、這一格自動重跑過一次、不在本週或沒按過開始：不管查到什麼都等。
//! - 合併那格只在使用者本人按過〔合併〕的就是現在這一版時才重跑；停在「不過」不重跑：合併前那兩道擋照「按重試退回哪一格」
//!   判會不會合進去，退回點跨過合併關卡時會判成不會合而放行，程式重跑卻是直接重做合併。
//! - 停在合併那格、PR 已經合進去了（`Seen.merged`）：改得了也等，退回去改進不了這個 PR。寫在判斷表裡，
//!   查完照答案動手與還沒查完先不列給你（`may_act`）才看同一份。
//! - 每格最多自動重跑一次：再停多半不是碰巧，不再讓查的 AI 判第二次。使用者本人按過回答才重算；
//!   要放寬先看巡查紀錄裡「自動重跑後又停、再跑一次就過」的有幾次。
//! - `match` 都不寫萬用分支：多一種停下原因、格子種類就編不過，逼人決定那一種要不要自己動手。

use crate::decide::{Status, Why};
use crate::needs_you::merge_gate;
use crate::table::{BackTo, Body, MERGE, Table};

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

impl Answer {
    /// 查的 AI 會回的每一種（`may_act` 逐一代進判斷表）；`tests/recover_rules.rs` 釘著三種都在。
    pub const ALL: [Answer; 3] = [Answer::Again, Answer::Fixable, Answer::You];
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
    /// 停在合併那格時：PR 已經合進去了（查原因那段時間有人在 GitHub 上合掉）。退回去改也進不了這個 PR。別的格子不看。
    pub merged: bool,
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
    /// 程式帶著查到的原因，從第 `to` 格接著做（`fix_to` 算的）。
    Fix { to: usize },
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
    /// 查的 AI 判「做事的 AI 改得了」，當時還不會自己退回去修。現在不再判出這一種；第 65 版起到退回去修上線前
    /// 存進資料檔的還是這個代號，留著才讀得回來、印得出中文。
    FixLater,
    /// 不在本週，或這次進本週後沒按過〔開始〕。
    NotThisWeek,
    /// AI 格子判不過。
    AiFailed,
    /// 合併那格，使用者本人沒按過現在這一版的〔合併〕。
    MergeNotPressed,
    /// 合併那格判不過。
    MergeFailed,
    /// 改得了，但這一格沒寫退回處、是沒寫退回處的審查 AI、開子工作那格或關卡：退到哪要你決定。
    NoWayBack,
    /// 改得了，但退回處到停下那格之間沒有做事的 AI 讀得到建議。
    NoReader,
    /// 改得了，但停在合併那格時 PR 已經合進去了（查原因那段時間有人在 GitHub 上合掉）。
    AlreadyMerged,
}

impl Hold {
    pub const ALL: [Hold; 13] = [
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
        Hold::NoWayBack,
        Hold::NoReader,
        Hold::AlreadyMerged,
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
            Hold::NoWayBack => "no_way_back",
            Hold::NoReader => "no_reader",
            Hold::AlreadyMerged => "already_merged",
        }
    }

    /// 給人看的一句（巡查紀錄、`job show`、網頁失敗卡）：為什麼程式沒自己動手、在等你。
    pub fn said(self) -> &'static str {
        match self {
            Hold::NotAStop => "工作並非因未通過或未完成而停止",
            Hold::ToolsChanged => "此步驟執行時修改了不應變更的檔案",
            Hold::NoTests => "檢查未執行任何測試，或測試全部略過",
            Hold::DoneOnce => "此步驟已自動處理過一次，之後你尚未處理",
            Hold::Asked => "調查原因的 AI 判定需由你決定",
            Hold::FixLater => "調查原因的 AI 判定執行 AI 可修正，但當時尚不支援自動退回修正",
            Hold::NotThisWeek => "不在本週，或本次排入本週後尚未按〔開始〕",
            Hold::AiFailed => "由 AI 判定未通過，重新執行等於由另一個 AI 重新判定",
            Hold::MergeNotPressed => "你尚未對目前版本按〔合併〕",
            Hold::MergeFailed => "合併步驟判定未通過，重新執行會直接再次合併",
            Hold::NoWayBack => {
                "此步驟未設定退回目標（或為審查 AI、建立子工作的步驟），退回需由你決定"
            }
            Hold::NoReader => "退回目標沒有可讀取調查建議的執行 AI",
            Hold::AlreadyMerged => "PR 已合併",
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
            Answer::Fixable if !seen.may_go => Hold::NotThisWeek,
            Answer::Fixable => match fix_to(table, *step, why) {
                Ok(_) if merge && seen.merged => Hold::AlreadyMerged,
                Ok(to) => return Plan::Fix { to },
                Err(NoFix::NoWayBack) => Hold::NoWayBack,
                Err(NoFix::NoReader) => Hold::NoReader,
            },
            Answer::Again if !seen.may_go => Hold::NotThisWeek,
            Answer::Again if ai_failed(body, why) => Hold::AiFailed,
            Answer::Again if merge && !seen.merge_pressed => Hold::MergeNotPressed,
            Answer::Again if merge && matches!(why, Why::Failed { .. }) => Hold::MergeFailed,
            Answer::Again => return Plan::Again,
        }
    };
    Plan::Wait(hold)
}

/// 還沒查完之前：查的 AI 不管回哪一種，有沒有一種會讓程式自己動手（不是 `Plan::Wait`）。
/// 停下後先不列給使用者（`foreman` 的 `store/checkup.rs` 的 `hidden_until`）只看這一支：三種都會等你的，
/// 藏起來只會讓他晚幾分鐘知道。寫成「不是 Wait」：判斷表多一種動手的 `Plan` 時這裡自動算進去。
pub fn may_act(table: &Table, status: &Status, seen: &Seen) -> bool {
    Answer::ALL
        .into_iter()
        .any(|a| !matches!(plan(table, status, a, seen), Plan::Wait(_)))
}

/// 改得了卻退不回去的原因，`plan` 依種類對到不同的 `Hold`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoFix {
    /// 沒寫退回處的程式格子、沒寫退回處的審查 AI、開子工作那格、關卡、不是停在不過或沒做完、表裡找不到。
    NoWayBack,
    /// 退回處到停下那格之間沒有做事的 AI 讀得到建議（也找不到範圍內的合併關卡可以借它的退回處）。
    NoReader,
}

/// 停在第 `step` 格、查到「做事的 AI 改得了」時，帶著原因退到第幾格。判斷表與狀態機都叫這一支，退到哪一格只有這一份：
/// - 程式格子：照 `on_fail.back_to`，之間要有做事的 AI；沒有（合併那格退回等檢查）就借範圍內最近一道合併關卡的
///   `reject_to`（跟你在合併卡按〔送回修正〕、有話還沒人照做時去的同一格），都沒有是 `NoReader`。
/// - AI 格子：做事的沒做完 → 原格；做事的不過 → 有退回處照它、沒寫原格；審查的（`Step::reviews`）不管怎麼停都照退回處，
///   沒寫是 `NoWayBack`（審查改不了工作本身，原格重做等於換人重判）。
///
/// 「之間有沒有做事的 AI」只看表，不看條件會不會把它跳過（正式表裡寫程式、寫計畫那兩格都沒有條件）。
pub fn fix_to(table: &Table, step: usize, why: &Why) -> Result<usize, NoFix> {
    let failed = match why {
        Why::Failed { .. } => true,
        Why::Broken { .. } => false,
        Why::Gate
        | Why::MissingFact { .. }
        | Why::ChildCancelled { .. }
        | Why::AfterCancelled { .. }
        | Why::WrapUp => return Err(NoFix::NoWayBack),
    };
    let cell = table.steps.get(step).ok_or(NoFix::NoWayBack)?;
    let at = |id: &str| table.steps.iter().position(|s| s.id == id);
    let back = |on_fail: &Option<BackTo>| {
        on_fail
            .as_ref()
            .map(|b| at(&b.back_to).ok_or(NoFix::NoWayBack))
    };
    match &cell.body {
        Body::Gate { .. } | Body::Children { .. } => Err(NoFix::NoWayBack),
        Body::Program { on_fail, .. } => {
            let to = back(on_fail).ok_or(NoFix::NoWayBack)??;
            if doer_between(table, to, step) {
                return Ok(to);
            }
            let gate = (to..step).rev().find(|i| merge_gate(table, *i));
            let gate_to = gate.and_then(|g| match &table.steps[g].body {
                Body::Gate {
                    reject_to: Some(r), ..
                } => at(r),
                _ => None,
            });
            gate_to
                .filter(|r| doer_between(table, *r, step))
                .ok_or(NoFix::NoReader)
        }
        Body::Ai { on_fail, .. } => {
            let reviews = cell.reviews();
            if !reviews && !failed {
                return Ok(step);
            }
            match back(on_fail) {
                Some(to) => {
                    let to = to?;
                    // 做事的格子退回處在它前面或就是它，它自己都會再做一次、讀得到；審查的自己不算（它不改工作）。
                    let reads = if reviews {
                        doer_between(table, to, step)
                    } else {
                        to <= step
                    };
                    if reads { Ok(to) } else { Err(NoFix::NoReader) }
                }
                None if reviews => Err(NoFix::NoWayBack),
                None => Ok(step),
            }
        }
    }
}

/// 第 `from` 格（含）到第 `to` 格（不含）之間有沒有做事的 AI 格子（AI 格子、不是審查）。
fn doer_between(table: &Table, from: usize, to: usize) -> bool {
    (from..to).any(|i| {
        let s = &table.steps[i];
        matches!(s.body, Body::Ai { .. }) && !s.reviews()
    })
}
