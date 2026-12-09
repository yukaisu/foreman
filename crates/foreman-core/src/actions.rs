//! 程式動作的名單。步驟表裡 `kind = "program"` 的 `action` 只能從這裡挑，
//! 所以改表加不出新的對外動作。動作的名字只有這一份，別處不另抄。

pub struct Action {
    pub name: &'static str,
    /// 第幾關才有程式。
    pub stage: u8,
    pub about: &'static str,
}

/// 現在做到第幾關。`stage` 比它大的動作只有名字、還沒有程式，查表時列成提醒，不算錯。
pub const CURRENT_STAGE: u8 = 1;

// 一個動作一列，不讓排版工具拆成多行。
#[rustfmt::skip]
pub const ACTIONS: &[Action] = &[
    Action { name: "fake-external", stage: 1, about: "假的對外動作，驗「同一個動作不做兩次」用" },
    Action { name: "fake-facts", stage: 1, about: "交回腳本裡寫死的資料與子工作清單，測試用" },
    Action { name: "open-workspace", stage: 4, about: "開這件工作的資料夾與分支" },
    Action { name: "run-checks", stage: 4, about: "跑檢查腳本，結果是過或不過" },
    Action { name: "collect-changes", stage: 4, about: "取回 AI 的改動，算出改了幾行" },
    Action { name: "push-branch", stage: 4, about: "把分支推上遠端" },
    Action { name: "open-pr", stage: 4, about: "開 PR（先查開過沒）" },
    Action { name: "wait-ci", stage: 4, about: "等自動檢查跑完，結果是過或不過" },
    Action { name: "merge", stage: 4, about: "合併 PR" },
    Action { name: "cleanup", stage: 4, about: "刪掉工作資料夾與分支" },
];

pub fn find(name: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.name == name)
}
