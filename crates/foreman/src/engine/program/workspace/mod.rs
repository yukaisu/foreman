//! 碰程式碼的四個背景動作，一個動作一個檔：開資料夾（`open`）、開分支（`branch`）、取回改動（`collect`）、收尾（`cleanup`）；
//! 另有放棄的工作的收尾（`tidy`），不是步驟表的動作，只有巡查的工人層派得到它。
//! 共用的位置、git 指令、存內容與換新 AI 那份在 `crate::workspace`；合併那格重跑檢查被砍後換回工作分支在 `rerun_mark`。
//!
//! 被砍掉重來：四個都不靠流水帳，靠控制程式那份裡的東西認做到哪（資料夾在不在、`refs/foreman/` 底下的 ref）。
//! 每個動作開頭先刪 `.git` 底下留下的鎖檔（`workspace::git::clear_locks`），每個小步驟之間叫一次 `mark`
//! （`tests/workspace_crash.rs` 讓第 k 個回錯、換執行編號重來，比結果跟沒被砍一樣）。

pub mod branch;
pub mod ci;
pub mod cleanup;
pub mod collect;
pub mod open;
pub mod rerun_mark;
pub mod tidy;

use super::message::{OrderPr, OrderWorkspace, ProgramOrder, ProgramOutcome};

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
    "probe-project",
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

/// 決定 GitHub 自動跑什麼的資料夾：推上去就可能照新的內容跑。小修改到就停（`collect.rs`），放棄時沒推過的不推（`tidy.rs`），
/// 其他的使用者看過才推（`ci.rs`）。
pub(super) const CI_DIR: &str = ".github/";

/// 停下等你的那種結果。
pub(super) fn broken(reason: impl Into<String>) -> ProgramOutcome {
    ProgramOutcome::Broken {
        reason: reason.into(),
    }
}

/// 收尾那格與放棄後的收尾共用的「合併過了嗎」：PR 記著已合併，而且控制程式那份的 `now` 就是合併的那一版、或在它的歷史裡
/// （你按〔合併〕時 PR 上有人多推過、合的是那一版）。合併的那一版不在控制程式那份時，先抓一次這件工作的分支再看。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Merged {
    Yes,
    No,
    /// PR 記著已合併，抓過分支還是找不到合併的那一版：當成沒合併過，停下的原因多寫這一句。
    Unknown(String),
}

impl Merged {
    pub(crate) fn yes(&self) -> bool {
        matches!(self, Merged::Yes)
    }
}

/// 見 `Merged`。抓分支時連不上回錯（呼叫的一方停下或再試）。
pub(crate) fn merged_with(
    control: &std::path::Path,
    pr: Option<&OrderPr>,
    now: &str,
    branch: Option<&str>,
) -> Result<Merged, String> {
    use super::github::{Step, fetch_branch, have, is_ancestor, short};
    let Some(pr) = pr.filter(|p| p.state == MERGED) else {
        return Ok(Merged::No);
    };
    if pr.head == now {
        return Ok(Merged::Yes);
    }
    // 先看分支還在不在（`ls-remote` 不在也回 0）：GitHub 合併後常自動刪掉分支，不在時 `fetch` 回 128、會被當成連不上再試兩輪。
    if !have(control, &pr.head)?
        && let Some(b) = branch
        && super::github::push::remote_head(control, b)?.is_some()
    {
        match fetch_branch(control, b) {
            Ok(_) => {}
            Err(Step::Flaky(e)) => return Err(e),
            Err(_) => return Err("抓分支時 git 回了看不懂的結果".to_string()),
        }
    }
    if !have(control, &pr.head)? {
        return Ok(Merged::Unknown(format!(
            "查不到合併的那一版 {}",
            short(&pr.head)
        )));
    }
    Ok(if is_ancestor(control, now, &pr.head)? {
        Merged::Yes
    } else {
        Merged::No
    })
}

/// `prs.state` 裡「已合併」那個字（正本在 `migrations/015_stage_four.sql` 的 CHECK）。
pub(crate) const MERGED: &str = "merged";
