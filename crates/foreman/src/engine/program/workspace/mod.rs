//! 碰程式碼的四個背景動作，一個動作一個檔：開資料夾（`open`）、開分支（`branch`）、取回改動（`collect`）、收尾（`cleanup`）。
//! 共用的位置、git 指令、存內容與換新 AI 那份在 `crate::workspace`。
//!
//! 被砍掉重來：四個都不靠流水帳，靠控制程式那份裡的東西認做到哪（資料夾在不在、`refs/foreman/` 底下的 ref）。
//! 每個動作開頭先刪 `.git` 底下留下的鎖檔（`workspace::git::clear_locks`），每個小步驟之間叫一次 `mark`
//! （`tests/workspace_crash.rs` 讓第 k 個回錯、換執行編號重來，比結果跟沒被砍一樣）。

pub mod branch;
pub mod cleanup;
pub mod collect;
pub mod open;

use super::message::{OrderWorkspace, ProgramOrder, ProgramOutcome};

/// 要知道專案與兩份資料夾的動作（GitHub 那四個也是：推的是控制程式那份，`engine/program/github/`）：派工單帶 `workspace`，專案沒登記時派不出去、停下等你（`watch.rs` 的 `program_order`）。
pub const NEEDS_WORKSPACE: &[&str] = &[
    "open-workspace",
    "open-branch",
    "collect-changes",
    "push-branch",
    "open-pr",
    "wait-ci",
    "merge",
    "cleanup",
    "run-checks",
];

/// 收尾那個動作的名字：巡查派它時不叫 `prepare_work`（見 `cleanup.rs` 檔頭）。
pub const CLEANUP: &str = "cleanup";

/// 派工單裡的專案與資料夾；沒有（組派工單時就該有，`watch.rs` 擋）回「沒做完」的原因。
// 「沒做完」的結果比 clippy 的門檻大一點（PR 那一列帶了好幾個字串）：每格只在開頭查一次，不在熱路徑上，不另外包一層。
#[allow(clippy::result_large_err)]
pub(super) fn need(order: &ProgramOrder) -> Result<&OrderWorkspace, ProgramOutcome> {
    order
        .workspace
        .as_ref()
        .ok_or_else(|| ProgramOutcome::Broken {
            reason: format!("動作 {} 要知道專案與資料夾，派工單裡沒有", order.action),
        })
}

/// 停下等你的那種結果。
pub(super) fn broken(reason: impl Into<String>) -> ProgramOutcome {
    ProgramOutcome::Broken {
        reason: reason.into(),
    }
}
