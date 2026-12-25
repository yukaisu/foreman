//! 程式動作的名單。步驟表裡 `kind = "program"` 的 `action` 只能從這裡挑，
//! 所以改表加不出新的對外動作。動作的名字只有這一份，別處不另抄。

pub struct Action {
    pub name: &'static str,
    /// 第幾關排進來的（只當說明，程式不看）。
    pub stage: u8,
    /// 已經有程式。沒有的只有名字，查表時列成提醒，不算錯；走到那一格停下說「還沒有程式」。
    /// 有程式的一定在 `foreman` 的 `PROGRAMS` 或 `BACKGROUND` 其中一份（`readme_actions` 對）。
    pub ready: bool,
    /// 交給另一支程式在背景做（`foreman program`），巡查不等它；跟 AI 格子走同一條路（起、回報、砍掉重開接得回）。
    /// 會跑幾秒以上的（碰 git、跑檢查、等 GitHub）標 `true`，巡查裡當場做的一輪最多卡它那麼久。
    /// 很吃電腦的（跑整套測試那種）還要加進 `foreman` 的 `worker::queue::kind_of`，電腦忙時才會先等；忘了加沒有程式會提醒。
    pub background: bool,
    /// 再進一次這格會在外面多做一份：只靠流水帳的鑰匙防重做、或根本查不到做過沒有。
    /// 換版時會讓它再做一次的換法不收（`switch::plan`）。README「巡查」表「換版退回時擋不擋」那欄由測試對回這裡。
    /// 開 PR、合併這類先查外面做過沒的標 `false`：再進一次不會做出第二份，但做過的收不回來，那種標 `one_way`。
    pub repeat_unsafe: bool,
    /// 做了就回不去（合併）：工作走到這格（正在做、或已經過了）之後，不准換回舊版、不准退回它前面
    /// （`switch::passed_one_way`，換版 `switch::plan`、換回 `store/apply.rs` 的 `put_back`、查表 `BackPastOneWay`、收尾要不要再問 GitHub `worker/watch.rs` 四處用）。
    /// 停在這格等你的不算：程式查過 GitHub 上真的沒合才會停在那裡。
    pub one_way: bool,
    /// 會回報「跟主分支衝突」（`Event::Conflicted`）：只有這種動作的格子能寫 `on_conflict`（查表 `ConflictNotPossible`）。
    /// README「程式動作」表的「回報衝突」那欄由 `readme_actions` 對回這裡。
    pub conflicts: bool,
    pub about: &'static str,
}

// 一個動作一列，不讓排版工具拆成多行。
#[rustfmt::skip]
pub const ACTIONS: &[Action] = &[
    Action { name: "fake-external", stage: 1, ready: true, background: false, repeat_unsafe: true, one_way: false, conflicts: false, about: "假的對外動作，驗「同一個動作不做兩次」用" },
    Action { name: "fake-facts", stage: 1, ready: true, background: false, repeat_unsafe: false, one_way: false, conflicts: false, about: "交回腳本裡寫死的資料與子工作清單，測試用" },
    Action { name: "fake-wait", stage: 4, ready: true, background: true, repeat_unsafe: false, one_way: false, conflicts: false, about: "在背景照腳本等幾毫秒再交結果，測試背景程式格子用" },
    Action { name: "upgrade-wait", stage: 3, ready: true, background: false, repeat_unsafe: false, one_way: false, conflicts: false, about: "補判先等改版時在跑的那幾件停下（最多 24 小時、有新改版在排就不等），一般改版直接過" },
    Action { name: "upgrade-list", stage: 3, ready: true, background: false, repeat_unsafe: false, one_way: false, conflicts: false, about: "列出還沒做完的舊工作、各停在哪、哪些換法做得到，寫成給 AI 的題目檔" },
    Action { name: "upgrade-check", stage: 3, ready: true, background: false, repeat_unsafe: false, one_way: false, conflicts: false, about: "檢查 AI 交的每個判斷做不做得到，做不到的退回 AI 重判一次" },
    Action { name: "upgrade-apply", stage: 3, ready: true, background: false, repeat_unsafe: false, one_way: false, conflicts: false, about: "照 AI 的判斷把舊工作換到新版（換過的不再換、判斷後動過的不換），列出時在跑、判斷後動過的開補判" },
    Action { name: "open-workspace", stage: 4, ready: true, background: true, repeat_unsafe: false, one_way: false, conflicts: false, about: "開這件工作的兩份資料夾（照最新的主分支）" },
    Action { name: "open-branch", stage: 4, ready: true, background: true, repeat_unsafe: false, one_way: false, conflicts: false, about: "AI 那份換成最新的主分支、開工作分支" },
    Action { name: "check-words", stage: 4, ready: true, background: false, repeat_unsafe: false, one_way: false, conflicts: false, about: "查前面的格子交的文字有沒有用了沒人看得懂的詞，有就退回請 AI 重寫" },
    Action { name: "run-checks", stage: 4, ready: true, background: true, repeat_unsafe: false, one_way: false, conflicts: false, about: "在控制程式那份跑檢查腳本，紅的單獨重跑一次，結果是過、不過或停下" },
    Action { name: "probe-project", stage: 6, ready: true, background: true, repeat_unsafe: false, one_way: false, conflicts: false, about: "在全新的資料夾跑一次專案的檢查腳本，看套件裝不裝得起來、測試過不過，結果記在專案上" },
    Action { name: "collect-changes", stage: 4, ready: true, background: true, repeat_unsafe: false, one_way: false, conflicts: false, about: "取回 AI 的改動存成一個提交，算出改了幾行" },
    Action { name: "push-branch", stage: 4, ready: true, background: true, repeat_unsafe: false, one_way: false, conflicts: false, about: "把分支推上遠端" },
    Action { name: "open-pr", stage: 4, ready: true, background: true, repeat_unsafe: false, one_way: false, conflicts: false, about: "開 PR（先查開過沒）" },
    Action { name: "wait-ci", stage: 4, ready: true, background: true, repeat_unsafe: false, one_way: false, conflicts: true, about: "等自動檢查跑完，結果是過或不過；跟主分支有衝突時回報衝突" },
    Action { name: "merge", stage: 4, ready: true, background: true, repeat_unsafe: false, one_way: true, conflicts: true, about: "合併 PR（帶你按合併時看到的版本給 GitHub 比）；主分支往前走時先併進來，有衝突回報衝突；走到這格就不准退回它前面、不准換回舊版" },
    Action { name: "cleanup", stage: 4, ready: true, background: true, repeat_unsafe: false, one_way: false, conflicts: false, about: "刪掉工作資料夾與分支（還有沒推上去的就停下不刪）" },
];

pub fn find(name: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.name == name)
}

/// 這個動作交給背景程式做（名單上沒有的算不是）。還沒有程式的（`ready` 是 false）也不交出去：
/// 巡查當場停下說「還沒有程式」，不起一支背景程式只為了回同一句。
pub fn in_background(name: &str) -> bool {
    find(name).is_some_and(|a| a.background && a.ready)
}
