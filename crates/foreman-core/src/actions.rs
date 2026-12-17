//! 程式動作的名單。步驟表裡 `kind = "program"` 的 `action` 只能從這裡挑，
//! 所以改表加不出新的對外動作。動作的名字只有這一份，別處不另抄。

pub struct Action {
    pub name: &'static str,
    /// 第幾關才有程式。
    pub stage: u8,
    /// 再進一次這格會在外面多做一份：只靠流水帳的鑰匙防重做、或根本查不到做過沒有。
    /// 換版時會讓它再做一次的換法不收（`switch::plan`）。README「巡查」表「換版退回時擋不擋」那欄由測試對回這裡。
    /// 改版換回（`foreman upgrade undo`）只擋標了這個的：開 PR、合併這類先查外面做過沒的標 `false`，換回不會做出第二份，
    /// 但做過的也收不回來（例如新版那段已經合併、工作卻回到舊版）。第 4 關真的做合併時，要決定換回擋不擋這類動作。
    pub repeat_unsafe: bool,
    pub about: &'static str,
}

/// 現在做到第幾關。`stage` 比它大的動作只有名字、還沒有程式，查表時列成提醒，不算錯。
pub const CURRENT_STAGE: u8 = 3;

// 一個動作一列，不讓排版工具拆成多行。
#[rustfmt::skip]
pub const ACTIONS: &[Action] = &[
    Action { name: "fake-external", stage: 1, repeat_unsafe: true, about: "假的對外動作，驗「同一個動作不做兩次」用" },
    Action { name: "fake-facts", stage: 1, repeat_unsafe: false, about: "交回腳本裡寫死的資料與子工作清單，測試用" },
    Action { name: "upgrade-wait", stage: 3, repeat_unsafe: false, about: "補判先等改版時在跑的那幾件停下（最多 24 小時、有新改版在排就不等），一般改版直接過" },
    Action { name: "upgrade-list", stage: 3, repeat_unsafe: false, about: "列出還沒做完的舊工作、各停在哪、哪些換法做得到，寫成給 AI 的題目檔" },
    Action { name: "upgrade-check", stage: 3, repeat_unsafe: false, about: "檢查 AI 交的每個判斷做不做得到，做不到的退回 AI 重判一次" },
    Action { name: "upgrade-apply", stage: 3, repeat_unsafe: false, about: "照 AI 的判斷把舊工作換到新版（換過的不再換、判斷後動過的不換），列出時在跑、判斷後動過的開補判" },
    Action { name: "open-workspace", stage: 4, repeat_unsafe: false, about: "開這件工作的資料夾與分支" },
    Action { name: "check-words", stage: 4, repeat_unsafe: false, about: "查前面的格子交的文字有沒有用了沒人看得懂的詞，有就退回請 AI 重寫" },
    Action { name: "run-checks", stage: 4, repeat_unsafe: false, about: "跑檢查腳本，結果是過或不過" },
    Action { name: "collect-changes", stage: 4, repeat_unsafe: false, about: "取回 AI 的改動，算出改了幾行" },
    Action { name: "push-branch", stage: 4, repeat_unsafe: false, about: "把分支推上遠端" },
    Action { name: "open-pr", stage: 4, repeat_unsafe: false, about: "開 PR（先查開過沒）" },
    Action { name: "wait-ci", stage: 4, repeat_unsafe: false, about: "等自動檢查跑完，結果是過或不過" },
    Action { name: "merge", stage: 4, repeat_unsafe: false, about: "合併 PR" },
    Action { name: "cleanup", stage: 4, repeat_unsafe: false, about: "刪掉工作資料夾與分支" },
];

pub fn find(name: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.name == name)
}
