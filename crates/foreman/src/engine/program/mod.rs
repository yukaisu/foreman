//! 程式格子：照動作名做，回一件要送給資料檔的事（與跟它一起存的東西）。一個動作一個檔，分派是下面的 `PROGRAMS`。
//!
//! 先查跟做寫在同一個函式（`once`）：被砍掉重開時，外面可能已經做了、資料檔還沒記，
//! 同一把鑰匙做過就不再做。鑰匙是「工作:格子名:第幾次進這一格」，不用執行編號：
//! 沒做完再試時執行編號會換、第幾次進來不變，外面上一次可能其實做完了，用執行編號就查不到。
//! 退回後再進這一格才是新的一次、新鑰匙（該再做一次）。
//! 格子用名字不用序號：工作換到步驟表新版後格子位置會動，用序號同一個動作會被當成沒做過。
//!
//! `upgrade-` 開頭的四個不在這裡：它們共用同一組讀寫，回的是巡查接著往哪走、不是一件事（`engine/upgrade.rs`），
//! 巡查領到時先分走。
//!
//! 動作名單標了 `background` 的不在巡查裡做：巡查交給看著工人的那一塊起另一支程式（`foreman program`），
//! 那支照下面的 `BACKGROUND` 挑函式做。它們不靠流水帳防重做，靠自己查外面（git 的 ref、資料夾）做過沒。

pub mod check_words;
mod fake_external;
mod fake_facts;
mod fake_wait;
pub mod github;
pub mod message;
pub(crate) mod pen;
pub mod probe;
pub mod run_checks;
pub mod workspace;

use super::outside::Outside;
use crate::store::JobId;
use crate::store::probe::{PROBE_PROJECT, ProbeSaid};
use crate::store::said::{Said, ToCheck};
use foreman_core::check_report::CheckReport;
use foreman_core::criteria::{Judged, Report};
use foreman_core::decide::Event;
use foreman_core::table::{RUN_CHECKS, Value};
use std::collections::BTreeMap;

/// 格子 `script` 指的檔：表裡寫的路徑與凍結的內容。
#[derive(Debug, Clone, Copy)]
pub struct Script<'a> {
    pub path: &'a str,
    pub text: &'a str,
}

/// 這一次要做的：哪件工作、格子名、執行編號、第幾次進這一格、腳本、步驟表寫這一格會交哪幾筆資料（`sets`）。`gave`、`own` 只有 `check-words` 有：
/// 要查的、使用者自己寫過的字（標題、目標、說明、鎖住的完成條件）。
#[derive(Debug, Clone, Copy)]
pub struct Turn<'a> {
    pub job: JobId,
    pub id: &'a str,
    pub run: u64,
    pub entry: u32,
    pub script: Option<Script<'a>>,
    pub sets: &'a [String],
    pub gave: &'a [ToCheck],
    pub own: &'a str,
}

impl Turn<'_> {
    /// 防重做的鑰匙（見檔頭）。
    pub fn key(&self) -> String {
        format!("{}:{}:{}", self.job, self.id, self.entry)
    }

    /// 過了，沒有要交回的資料。
    fn passed(&self) -> Event {
        Event::Passed {
            run: self.run,
            facts: BTreeMap::new(),
            children: None,
            report: Report::default(),
        }
    }

    /// 過了，交 `name` 這一筆；步驟表的 `sets` 沒列就不交：換版前開的工作凍結的表沒宣告它，交了會被判成沒做完。
    fn passed_setting(&self, name: &str, value: Value) -> Event {
        let mut event = self.passed();
        if let Event::Passed { facts, .. } = &mut event
            && self.sets.iter().any(|s| s == name)
        {
            facts.insert(name.to_string(), value);
        }
        event
    }
}

/// 一個動作做完：要送的事，與跟它同一筆寫入的東西（查詞的結論）。
#[derive(Debug)]
pub struct Done {
    pub event: Event,
    pub said: Option<Said>,
}

impl From<Event> for Done {
    fn from(event: Event) -> Done {
        Done { event, said: None }
    }
}

/// 一個動作的程式：回要送給資料檔的事；外面出錯回錯誤（這一輪不送事，下一輪再來）。
pub type Program = fn(&mut dyn Outside, &Turn) -> Result<Done, String>;

/// 加動作：在這個資料夾加一個檔，這裡加一列。名單正本是 `foreman_core::actions::ACTIONS`
/// （`readme_actions` 對：這裡有的名單一定有，名單說做好了的這裡一定有）。
pub const PROGRAMS: &[(&str, Program)] = &[
    ("fake-external", fake_external::run),
    ("fake-facts", fake_facts::run),
    ("check-words", check_words::run),
];

/// 背景做的一個動作：讀派工單、回結果。`mark` 每個小步驟之間叫一次：正式是空的，測試讓它在第 k 個回錯（模擬被砍在那裡）。
/// 回 `Err` 是外面出錯或被叫停在中間：`foreman program` 把它寫成「沒做完」；測試把它當成被砍、換執行編號重來。
pub type Background = fn(&message::ProgramOrder, Mark) -> Result<BackgroundDone, String>;

/// 背景動作做完交回的：結果，跑檢查的動作另帶檢查回報與其他結果（`foreman program` 照它寫結果檔）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundDone {
    pub outcome: message::ProgramOutcome,
    pub report: Option<CheckReport>,
    pub checks: Option<message::CheckFacts>,
    pub probe: Option<ProbeSaid>,
    /// 意思同 `message::ProgramFinish::ci`。
    pub ci: Option<String>,
    /// 意思同 `message::ProgramFinish::judged`。
    pub judged: Option<Judged>,
    /// 那格自己比了盯著的檔（`watches_itself`）時的結果；別格由 `cmd_program.rs` 在外面比，這裡是空的。
    pub watched: Watched,
}

/// 盯著的檔比的結果，意思同 `message::ProgramFinish` 的同名欄位。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Watched {
    pub changed: Option<String>,
    pub compared: bool,
}

impl From<message::ProgramOutcome> for BackgroundDone {
    fn from(outcome: message::ProgramOutcome) -> BackgroundDone {
        BackgroundDone {
            outcome,
            report: None,
            checks: None,
            probe: None,
            ci: None,
            judged: None,
            watched: Watched::default(),
        }
    }
}

/// 小步驟之間叫的那一個（見 `Background`）。
pub type Mark<'a> = &'a mut dyn FnMut(&str) -> Result<(), String>;

/// 背景做的動作。名單上標 `background` 而且 `ready` 的都要在這裡（`readme_actions` 對）。
/// 只回結果、不交檢查回報的動作照舊回 `ProgramOutcome`，在這裡包一層（`|o, m| x::run(o, m).map(Into::into)`）。
pub const BACKGROUND: &[(&str, Background)] = &[
    ("fake-wait", |o, m| fake_wait::run(o, m).map(Into::into)),
    ("open-workspace", |o, m| {
        workspace::open::run(o, m).map(Into::into)
    }),
    ("open-branch", |o, m| {
        workspace::branch::run(o, m).map(Into::into)
    }),
    ("collect-changes", workspace::collect::run),
    ("push-branch", |o, m| {
        github::push::run(o, m).map(Into::into)
    }),
    ("open-pr", |o, m| github::open_pr::run(o, m).map(Into::into)),
    ("wait-ci", github::wait_ci::run),
    ("merge", github::merge::run),
    ("cleanup", |o, m| {
        workspace::cleanup::run(o, m).map(Into::into)
    }),
    (RUN_CHECKS, run_checks::run),
    (PROBE_PROJECT, probe::run),
];

/// 會跑專案的檢查腳本的動作：派工單要帶誘餌登入與盯檔的清單。跑檢查、查專案拿到的環境一樣，查過了真的跑才不會紅
/// （tests/run_checks_who.rs 同一支測試比兩邊）；合併那格主分支往前走、GitHub 沒開機器時才跑，走同一段程式。
pub fn runs_checks(action: &str) -> bool {
    matches!(action, RUN_CHECKS | PROBE_PROJECT | github::MERGE)
}

/// 盯著的檔由那格自己比、只包住跑測試那一段，`cmd_program.rs` 不在外面整格比：合併那格自己會把主分支併進 AI 那份，
/// 整格包住會當成有人動過，合完才停下。
pub fn watches_itself(action: &str) -> bool {
    action == github::MERGE
}

/// 不是步驟表的動作、只有巡查的工人層派得到的背景程式：放棄的工作的收尾（`workspace/tidy.rs`）。
/// 不放進 `BACKGROUND`：那張表的名字都要在動作清單上（`readme_actions` 對），清單上的步驟表都能用。
pub const OFF_TABLE: &[(&str, Background)] = &[(workspace::tidy::ACTION, |o, m| {
    workspace::tidy::run(o, m).map(Into::into)
})];

/// 在背景那支程式裡做 `order.action`（先找 `BACKGROUND` 再找 `OFF_TABLE`）。都不在回「沒做完」。
pub fn run_background(order: &message::ProgramOrder, mark: Mark) -> BackgroundDone {
    let found = BACKGROUND
        .iter()
        .chain(OFF_TABLE)
        .find(|(name, _)| *name == order.action);
    match found {
        Some((_, program)) => match program(order, mark) {
            Ok(done) => done,
            Err(reason) => message::ProgramOutcome::Broken {
                reason,
                doubt: None,
            }
            .into(),
        },
        None => message::ProgramOutcome::Broken {
            reason: format!("動作 {} 不能在背景做", order.action),
            doubt: None,
        }
        .into(),
    }
}

/// 做動作 `action`。還沒有程式的動作回「沒做完」，工作停下等你（可以按再試）。
pub fn run(outside: &mut dyn Outside, action: &str, turn: &Turn) -> Result<Done, String> {
    match PROGRAMS.iter().find(|(name, _)| *name == action) {
        Some((_, program)) => program(outside, turn),
        None => {
            let reason = format!("動作 {action} 還沒有程式");
            Ok(Event::Broken {
                run: turn.run,
                reason,
            }
            .into())
        }
    }
}

/// 先查再做：同一把鑰匙做過就不再做。
/// 拿掉先查那一行 engine_crash 第 2 種交界與 run_kill 都紅。
fn once(outside: &mut dyn Outside, turn: &Turn) -> Result<(), String> {
    let key = turn.key();
    if !outside.done(&key)? {
        outside.record(&key)?;
    }
    Ok(())
}
