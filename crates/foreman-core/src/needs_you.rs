//! 要不要你出手：給一件工作的狀態、它凍結的步驟表、還沒答的題，回「要的話是哪一類、停在哪一格、
//! 在等什麼、照步驟表現在收哪幾種回應」，不要就回 `None`。
//!
//! 只看輸入算答案：不看時間（「從何時開始等你」由讀資料檔那層補）、不看去處（組畫面資料時才合）。
//! 網頁與指令要畫「等你」都問這裡，不各寫一套。
//!
//! 刻意這樣，改之前先讀：
//! - 類別、`other`、擋不擋 AI 都從「在等什麼」推，不另存，組不出「類別說失敗、在等的是補資料」這種不一致。
//! - 「收哪幾種回應」不另寫一張「哪種狀態收什麼」的表：直接拿 `decide` 對四種回應各試一次，收的就是能做。
//!   只代表照步驟表收不收；去處、按過開始沒這類條件由組畫面那層再擋。
//! - 停在缺資料、但步驟表沒宣告那項資料（只有手改過的工作會這樣）時照樣回補資料、型別給 `None`：
//!   回 `None` 會讓停住的工作從等你清單消失。讀資料檔那層看到型別是 `None` 就把那件標成讀不出來。
//! - 停在標 start 的關卡（等你按開始）刻意回 None：畫面格式對照表把它放在「還沒開始」組、寫「等你按開始」，不算等你；另由 waiting_start 給真假。
//! - 停在收尾（`Why::WrapUp`）也回 None：剩下的事集中在一處談，工作放在「在等」組。
//! - 一件現在最多一類在等你（選一個只在跑的時候、其他只在停下時），所以不做「同一件還有哪幾類」。

use crate::decide::{Event, Job, Status, Why, decide, holds, locks_criteria, replaces_locked};
use crate::table::{
    Body, CI_FILES, CONCLUSION, CONFIRM_START, FactType, OUTSIDE, OVER_SIZE, Table, Value, WRAP_UP,
};

/// 一題還沒答的題：題目編號，與哪一次執行問的。讀資料檔那層給。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenQuestion {
    pub id: i64,
    pub run: u64,
}

/// 在等你什麼。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waiting {
    /// 這次執行問了題、還沒答（題目編號照傳進來的順序）。
    Choose { questions: Vec<i64> },
    /// 缺一項資料；`ty` 是步驟表宣告的型別，表裡查不到時是 `None`。
    MissingFact { fact: String, ty: Option<FactType> },
    /// 有 `count` 件子工作被取消。
    ChildCancelled { count: u32 },
    /// 開始前要等的工作有 `count` 件被取消。
    AfterCancelled { count: u32 },
    /// 這一格不過（沒得退了）或沒做完；`raw` 是原文。
    Failed { how: FailedHow, raw: String },
    /// 停在關卡，步驟表標了這一關問你什麼（`table::ASKS` 扣掉 `start`、`wrap_up`）。
    Gate { kind: GateKind },
    /// 統籌工作底下至少一件、全部結束了：等你看結果、結束它。
    AllDone,
    /// 停在關卡，沒標種類：格式 1 的表，或格式 2 沒寫 `ask` 的關卡。
    GateUnknown,
}

/// 關卡標的種類。只收算「等你」的十種：等你按開始不算等你（見檔頭），失敗那類不是關卡。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateKind {
    ConfirmDirection,
    ApprovePlan,
    Mockup,
    FirstTake,
    Merge,
    /// 小修開始前看一眼。
    ConfirmStart,
    /// 改太多行：能照樣做完。
    OverSize,
    /// 改到不能改的地方：往下走不收。
    Outside,
    /// 推上去前看改到 `.github/` 的內容。
    CiFiles,
    /// 結論寫好了，收掉之前給你看。
    Conclusion,
}

impl GateKind {
    /// 對到的等你類別：同名那類；超出範圍的兩種（改太多行、改到不能改的地方）合成一類。
    pub fn you_kind(self) -> YouKind {
        match self {
            GateKind::ConfirmDirection => YouKind::ConfirmDirection,
            GateKind::ApprovePlan => YouKind::ApprovePlan,
            GateKind::Mockup => YouKind::Mockup,
            GateKind::FirstTake => YouKind::FirstTake,
            GateKind::Merge => YouKind::Merge,
            GateKind::ConfirmStart => YouKind::ConfirmStart,
            GateKind::OverSize | GateKind::Outside => YouKind::Scope,
            GateKind::CiFiles => YouKind::CiFiles,
            GateKind::Conclusion => YouKind::Conclusion,
        }
    }

    /// 照畫面格式 `you.kind` 那張表：合併時 AI 已經做完，不擋；其他的 AI 停在這關等你。
    pub fn blocks_ai(self) -> bool {
        match self {
            GateKind::Merge => false,
            GateKind::ConfirmDirection
            | GateKind::ApprovePlan
            | GateKind::Mockup
            | GateKind::FirstTake
            | GateKind::ConfirmStart
            | GateKind::OverSize
            | GateKind::Outside
            | GateKind::CiFiles
            | GateKind::Conclusion => true,
        }
    }
}

/// 關卡 `ask` 的字讀成什麼。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateAsk {
    /// 沒標（或標了不認得的字，只有手改的表會這樣）。
    Unknown,
    /// 等你按開始。
    Start,
    /// 收尾（停在它時原因是 `Why::WrapUp`，不是 `Why::Gate`）。
    WrapUp,
    Kind(GateKind),
}

/// 字對種類。字串比對避不開 `_`，所以 `tests/needs_you.rs` 另查 `table::ASKS` 每個字都不落到 `Unknown`。
pub fn gate_ask(ask: Option<&str>) -> GateAsk {
    match ask {
        Some("confirm_direction") => GateAsk::Kind(GateKind::ConfirmDirection),
        Some("approve_plan") => GateAsk::Kind(GateKind::ApprovePlan),
        Some("mockup") => GateAsk::Kind(GateKind::Mockup),
        Some("first_take") => GateAsk::Kind(GateKind::FirstTake),
        Some("merge") => GateAsk::Kind(GateKind::Merge),
        Some(CONFIRM_START) => GateAsk::Kind(GateKind::ConfirmStart),
        Some(OVER_SIZE) => GateAsk::Kind(GateKind::OverSize),
        Some(OUTSIDE) => GateAsk::Kind(GateKind::Outside),
        Some(CI_FILES) => GateAsk::Kind(GateKind::CiFiles),
        Some(CONCLUSION) => GateAsk::Kind(GateKind::Conclusion),
        Some("start") => GateAsk::Start,
        Some(WRAP_UP) => GateAsk::WrapUp,
        _ => GateAsk::Unknown,
    }
}

/// 第 `step` 格關卡標的 `ask`；那格不是關卡、或序號超出表（手改的工作），回 `None`（照沒標處理）。
pub fn ask_at(table: &Table, step: usize) -> Option<&str> {
    match &table.steps.get(step)?.body {
        Body::Gate { ask, .. } => ask.as_deref(),
        Body::Ai { .. } | Body::Program { .. } | Body::Children { .. } => None,
    }
}

/// 合併那一關（`ask = "merge"` 的關卡）是不是在第 `step` 格。`foreman` 的 `github::fix_from_merge` 與
/// `recover::fix_to` 叫同一份：兩邊認的合併關卡不一樣，程式自動退回跟你按〔送回去修〕會退到不同格。
pub fn merge_gate(table: &Table, step: usize) -> bool {
    gate_ask(ask_at(table, step)) == GateAsk::Kind(GateKind::Merge)
}

/// 合併那關還在前面：停著、在跑的那一格已經到了，不算。按〔做到好〕收不收（`store/grant.rs` 的 `plan_through`）
/// 與首頁那顆畫不畫都問這支，兩邊才不會不一樣。
pub fn merge_ahead(table: &Table, status: &Status) -> bool {
    let from = match status {
        Status::Pending => 0,
        Status::Ready { step } => *step,
        Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => step + 1,
        Status::Done | Status::Cancelled => return false,
    };
    let merge = |step: usize| gate_ask(ask_at(table, step)) == GateAsk::Kind(GateKind::Merge);
    !(from > 0 && merge(from - 1)) && (from..table.steps.len()).any(merge)
}

/// 現在在第幾格（還沒開始的是第 0 格）；做完、取消的沒有。
fn here(status: &Status) -> Option<usize> {
    match status {
        Status::Pending => Some(0),
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => Some(*step),
        Status::Done | Status::Cancelled => None,
    }
}

/// 現在這格（含）往後有沒有問 `ask` 的關卡。跟 `merge_ahead` 不同：停在那一關時也算有。
pub fn gate_ahead(table: &Table, status: &Status, ask: &str) -> bool {
    here(status)
        .is_some_and(|from| (from..table.steps.len()).any(|i| ask_at(table, i) == Some(ask)))
}

/// 從現在這格（含）往後，還會問你的哪幾關（只算〔做到好〕確認句要講的四種），照表的順序。
/// 那關的條件有一條已經有值、而且不成立的不算（會跳過）；資料還沒有值的算有：寧可多講一關。
/// 核准計畫那關另有一種 `approve_plan_changed`：核准過的完成條件變了要停，做到好、風險低都不代過。停在那格時看真的變了沒；
/// 還沒走到時，條件鎖過就算（重寫中的計畫還沒交，看不出會不會變），平常會跳過的也列。
pub fn gates_ahead(table: &Table, job: &Job) -> Vec<&'static str> {
    let Some(from) = here(&job.status) else {
        return Vec::new();
    };
    let skipped = |step: usize| {
        table.steps[step].when.iter().any(|c| {
            let have = job.facts.get(&c.fact);
            have.is_some_and(|v| holds(c.op, v, &c.value) == Ok(false))
        })
    };
    let told = |step: usize| match gate_ask(ask_at(table, step)) {
        GateAsk::Kind(GateKind::ConfirmDirection) => Some("confirm_direction"),
        GateAsk::Kind(GateKind::ConfirmStart) => Some("confirm_start"),
        GateAsk::Kind(GateKind::Mockup) => Some("mockup"),
        GateAsk::Kind(GateKind::ApprovePlan) => Some("approve_plan"),
        GateAsk::Kind(
            GateKind::FirstTake
            | GateKind::Merge
            | GateKind::OverSize
            | GateKind::Outside
            | GateKind::CiFiles
            | GateKind::Conclusion,
        )
        | GateAsk::Start
        | GateAsk::WrapUp
        | GateAsk::Unknown => None,
    };
    let here = |step: usize| matches!(&job.status, Status::WaitingYou { step: at, why: Why::Gate, .. } if *at == step);
    let may_change = |step: usize| {
        if here(step) {
            return replaces_locked(table, job, step);
        }
        locks_criteria(table, step) && job.criteria.locked.is_some()
    };
    (from..table.steps.len())
        .filter_map(|step| match told(step) {
            Some("approve_plan") if may_change(step) => Some("approve_plan_changed"),
            what => what.filter(|_| !skipped(step)),
        })
        .collect()
}

/// 停在標「等你按開始」的關卡（畫面 `approved_waiting_start`）。跟 `needs_you` 用同一個判斷。
pub fn waiting_start(table: &Table, job: &Job) -> bool {
    match &job.status {
        Status::WaitingYou {
            step,
            why: Why::Gate,
            ..
        } => gate_ask(ask_at(table, *step)) == GateAsk::Start,
        Status::WaitingYou { .. }
        | Status::Pending
        | Status::Ready { .. }
        | Status::Running { .. }
        | Status::WaitingChildren { .. }
        | Status::Halted { .. }
        | Status::Done
        | Status::Cancelled => false,
    }
}

/// 失敗的兩種。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailedHow {
    /// 這一格不過，而且沒得退了。
    NotPassed,
    /// 這一格沒做完：逾時、出錯。
    NotFinished,
}

impl FailedHow {
    /// 畫面格式裡 `you.detail.how` 的寫法。
    pub fn code(self) -> &'static str {
        match self {
            FailedHow::NotPassed => "not_passed",
            FailedHow::NotFinished => "not_finished",
        }
    }
}

/// 照步驟表能送的四種回應。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Can {
    Approve,
    Reject,
    Retry,
    GiveFact,
}

impl Can {
    pub const ALL: [Can; 4] = [Can::Approve, Can::Reject, Can::Retry, Can::GiveFact];
}

/// 要你出手的一件事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YouNeed {
    /// 停在第幾格（從 0 算）；選一個是正在跑的那一格。
    pub step: usize,
    pub waiting: Waiting,
    /// 照步驟表現在收哪幾種回應，照 `Can::ALL` 的順序。
    pub can: Vec<Can>,
}

/// 等你的類別，照畫面格式 `you.kind` 那張表的順序（不含只用來排位置的改版報告）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YouKind {
    Choose,
    ConfirmDirection,
    ConfirmStart,
    ApprovePlan,
    MissingFact,
    Mockup,
    FirstTake,
    Conclusion,
    Scope,
    CiFiles,
    ChildCancelled,
    AllDone,
    Failed,
    Unreadable,
    Merge,
    Report,
    ByHand,
    Other,
}

impl YouKind {
    /// 照畫面格式的順序；`crates/foreman/tests/needs_you_format.rs` 拿它對說明那張表。
    pub const ALL: [YouKind; 18] = [
        YouKind::Choose,
        YouKind::ConfirmDirection,
        YouKind::ConfirmStart,
        YouKind::ApprovePlan,
        YouKind::MissingFact,
        YouKind::Mockup,
        YouKind::FirstTake,
        YouKind::Conclusion,
        YouKind::Scope,
        YouKind::CiFiles,
        YouKind::ChildCancelled,
        YouKind::AllDone,
        YouKind::Failed,
        YouKind::Unreadable,
        YouKind::Merge,
        YouKind::Report,
        YouKind::ByHand,
        YouKind::Other,
    ];

    /// 畫面格式裡 `you.kind` 的寫法。
    pub fn code(self) -> &'static str {
        match self {
            YouKind::Choose => "choose",
            YouKind::ConfirmDirection => "confirm_direction",
            YouKind::ConfirmStart => "confirm_start",
            YouKind::ApprovePlan => "approve_plan",
            YouKind::MissingFact => "missing_fact",
            YouKind::Mockup => "mockup",
            YouKind::FirstTake => "first_take",
            YouKind::Conclusion => "conclusion",
            YouKind::Scope => "scope",
            YouKind::CiFiles => "ci_files",
            YouKind::ChildCancelled => "child_cancelled",
            YouKind::AllDone => "all_done",
            YouKind::Failed => "failed",
            YouKind::Unreadable => "unreadable",
            YouKind::Merge => "merge",
            YouKind::Report => "report",
            YouKind::ByHand => "by_hand",
            YouKind::Other => "other",
        }
    }
}

impl YouNeed {
    pub fn kind(&self) -> YouKind {
        match self.waiting {
            Waiting::Choose { .. } => YouKind::Choose,
            Waiting::MissingFact { .. } => YouKind::MissingFact,
            Waiting::ChildCancelled { .. } => YouKind::ChildCancelled,
            Waiting::AllDone => YouKind::AllDone,
            Waiting::Failed { .. } => YouKind::Failed,
            Waiting::Gate { kind } => kind.you_kind(),
            Waiting::GateUnknown | Waiting::AfterCancelled { .. } => YouKind::Other,
        }
    }

    /// 類別是 `Other` 時的種類（畫面 `you.other`），其他時候 `None`。
    pub fn other(&self) -> Option<&'static str> {
        match self.waiting {
            Waiting::GateUnknown => Some("gate_unknown"),
            Waiting::AfterCancelled { .. } => Some("after_cancelled"),
            Waiting::Choose { .. }
            | Waiting::MissingFact { .. }
            | Waiting::ChildCancelled { .. }
            | Waiting::AllDone
            | Waiting::Failed { .. }
            | Waiting::Gate { .. } => None,
        }
    }

    /// 這件事沒處理，AI 是不是做不下去。選一個時 AI 停在那題等，其他幾種是工作停在那一格
    /// （要等的被取消時是還沒開始）；標了合併的關卡、統籌底下全部結束不擋（AI 已經做完，或照樣會被叫起來看）。
    pub fn blocks_ai(&self) -> bool {
        match self.waiting {
            Waiting::Choose { .. }
            | Waiting::MissingFact { .. }
            | Waiting::ChildCancelled { .. }
            | Waiting::Failed { .. }
            | Waiting::GateUnknown
            | Waiting::AfterCancelled { .. } => true,
            Waiting::AllDone => false,
            Waiting::Gate { kind } => kind.blocks_ai(),
        }
    }
}

/// 要不要你出手；不要回 `None`。`open` 是這件工作還沒答的題（不分哪次執行，這裡挑）；
/// `all_done` 是它底下至少一件、而且全部結束了（讀資料檔那層算，`store/wake.rs` 的 `all_done_since`），只有停在開著的那一格時看。
pub fn needs_you(
    table: &Table,
    job: &Job,
    open: &[OpenQuestion],
    all_done: bool,
) -> Option<YouNeed> {
    // 不寫 `_`：狀態多一種時這裡編不過，逼著想清楚它要不要你出手。
    let (step, run, waiting) = match &job.status {
        Status::Running { step, run } => {
            // 只認這次執行問的；舊的一次執行留下沒答的題不算。
            let questions: Vec<i64> = open
                .iter()
                .filter(|q| q.run == *run)
                .map(|q| q.id)
                .collect();
            if questions.is_empty() {
                return None;
            }
            (*step, *run, Waiting::Choose { questions })
        }
        Status::WaitingYou { step, run, why } => {
            let waiting = match why {
                // 剩下的事集中在收尾區塊談，不各自跳出來等你。
                Why::WrapUp => return None,
                Why::Gate => match gate_ask(ask_at(table, *step)) {
                    GateAsk::Unknown => Waiting::GateUnknown,
                    GateAsk::Start | GateAsk::WrapUp => return None,
                    GateAsk::Kind(kind) => Waiting::Gate { kind },
                },
                Why::Failed { reason } => Waiting::Failed {
                    how: FailedHow::NotPassed,
                    raw: reason.clone(),
                },
                Why::Broken { reason, .. } => Waiting::Failed {
                    how: FailedHow::NotFinished,
                    raw: reason.clone(),
                },
                Why::MissingFact { fact } => Waiting::MissingFact {
                    fact: fact.clone(),
                    ty: table.facts.get(fact).map(|f| f.ty),
                },
                Why::ChildCancelled { count } => Waiting::ChildCancelled { count: *count },
                Why::AfterCancelled { count, .. } => Waiting::AfterCancelled { count: *count },
            };
            (*step, *run, waiting)
        }
        // 照步驟表清單一次開出來的（`open` 是 false）底下結束會自己往下走，不等你。
        Status::WaitingChildren {
            step,
            run,
            open: true,
            ..
        } if all_done => (*step, *run, Waiting::AllDone),
        // 被停掉（做到一半被移出本週）在畫面上屬於「還沒開始」組，不是等你。
        Status::Pending
        | Status::Ready { .. }
        | Status::Halted { .. }
        | Status::WaitingChildren { .. }
        | Status::Done
        | Status::Cancelled => return None,
    };
    let can = Can::ALL
        .into_iter()
        .filter(|c| event(*c, run, &waiting).is_some_and(|e| decide(table, job, &e).is_ok()))
        .collect();
    Some(YouNeed { step, waiting, can })
}

/// 試送用的事。`decide` 不看退回原因的內容、補資料只看名字與型別，所以試的結果跟真的送一樣。
/// 不是停在缺資料、或缺的資料型別查不到，就不試補資料。
fn event(can: Can, run: u64, waiting: &Waiting) -> Option<Event> {
    Some(match can {
        Can::Approve => Event::Approve { run },
        Can::Reject => Event::Reject {
            run,
            note: String::new(),
        },
        Can::Retry => Event::Retry { run },
        Can::GiveFact => {
            let Waiting::MissingFact { fact, ty: Some(ty) } = waiting else {
                return None;
            };
            let value = match ty {
                FactType::Bool => Value::Bool(false),
                FactType::Int => Value::Int(0),
                FactType::String => Value::Str(String::new()),
            };
            Event::GiveFact {
                run,
                fact: fact.clone(),
                value,
            }
        }
    })
}

/// 要不要改畫面（畫面 `touches_ui`）：工作的資料 `touches_ui` 是真假時給那個值；
/// 步驟表沒宣告這項資料、或還沒有值，給 `None`。正式步驟表宣告的就是這個名字，有測試守著。
pub fn touches_ui(job: &Job) -> Option<bool> {
    match job.facts.get("touches_ui") {
        Some(Value::Bool(b)) => Some(*b),
        _ => None,
    }
}
