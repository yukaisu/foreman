//! 留給 GitHub 跑的那幾關（派工單的 `left`，跑檢查那格的腳本寫的）要真的綠，才算檢查過。
//! 這台電腦只查了排版和語法時，測試只在 GitHub 跑；GitHub 上看起來全綠、卻有一台被跳過或根本沒出現，就等於沒人測過。
//! `settle` 判完最後叫這裡：等檢查與合併兩格判紅綠只准走 `settle`，繞不過（`tests/github_left.rs` 兩格各走一遍）。
//!
//! | `settle` 原本的結論 | 留給 GitHub 的關 | 改成 |
//! |---|---|---|
//! | 紅、全部跳過、沒開機器 | 不看 | 照舊 |
//! | 綠 | 都有一列 `SUCCESS`（只看 GitHub Actions 的關：舊式狀態回報、別家 App 建的同名檢查不算） | 綠 |
//! | 綠 | 有一台只有跳過的列；或沒有 `X (…)`，卻有一列 `X` 是跳過（分份的關整關跳過時 GitHub 只列一列） | 沒跑，馬上算 |
//! | 綠 | 有一台沒出現 | 等；從 `since` 起滿 `no_checks`（正式 10 分鐘）→ 沒跑 |
//! | 還在跑 | 一關都沒在跑（沒跑完的全在排隊），從 `since` 起滿 `no_checks` | 沒跑 |
//! | 一個都沒有 | 從 `since` 起滿 `no_checks` | 沒跑 |
//!
//! `since` 由叫的一方給：這一版從哪一刻開始等；給 0 是不用等（例如同樣的內容剛在這台電腦沒過）。
//! 名單是空的（沒留東西給 GitHub、舊的派工單）就原樣交回。只看清單、不問 GitHub。

use super::wait_ci::{Ci, name, word};
use crate::worker::run::now_ms;
use serde_json::Value;
use std::time::Duration;

/// 見檔頭。`left` 是留給 GitHub 的關名（派工單的 `left`），`no_checks` 是等多久算沒跑。
pub(super) fn check(
    left: &[String],
    no_checks: Duration,
    rows: &[Value],
    since: i64,
    ci: Ci,
) -> Ci {
    if left.is_empty() {
        return ci;
    }
    let limit = i64::try_from(no_checks.as_millis()).unwrap_or(i64::MAX);
    let due = now_ms().saturating_sub(since) >= limit;
    let not_passed = || -> Vec<String> {
        (left.iter())
            .filter(|n| seen(rows, n) != Seen::Passed)
            .cloned()
            .collect()
    };
    match ci {
        Ci::Green => {
            let (mut skipped, mut missing) = (Vec::new(), Vec::new());
            for n in left {
                match seen(rows, n) {
                    Seen::Passed => {}
                    Seen::Skipped => skipped.push(n.clone()),
                    Seen::Missing => missing.push(n.clone()),
                }
            }
            if !skipped.is_empty() || (!missing.is_empty() && due) {
                Ci::NotRun(not_passed())
            } else if missing.is_empty() {
                Ci::Green
            } else {
                Ci::Running
            }
        }
        // 有一關在跑就等它：GitHub 開始跑了，結果要用它的。留給 GitHub 的都綠了、只剩別的在排隊，照舊等。
        Ci::Running if due && !rows.iter().any(|r| word(r) == "IN_PROGRESS") => {
            let names = not_passed();
            if names.is_empty() {
                Ci::Running
            } else {
                Ci::NotRun(names)
            }
        }
        Ci::Nothing if due => Ci::NotRun(left.to_vec()),
        other => other,
    }
}

/// 這一列是 GitHub Actions 跑的關：別家 App 建的 `CheckRun` 沒有 `workflowName`，舊式狀態回報不是 `CheckRun`。
fn from_actions(row: &Value) -> bool {
    row["__typename"] == "CheckRun" && row["workflowName"].as_str().is_some_and(|w| !w.is_empty())
}

#[derive(PartialEq, Eq)]
enum Seen {
    Passed,
    Skipped,
    Missing,
}

/// 清單上這一關的樣子。`settle` 判綠或只剩排隊時才看，所以沒有紅的列；排隊中的算「沒過」（`Skipped`），只用來列名字。
fn seen(rows: &[Value], want: &str) -> Seen {
    // 只看 GitHub Actions 跑的關：`CheckRun` 而且帶著工作流程名稱。別家用舊式狀態回報（`StatusContext`）、
    // 或別家 App 自己建的 `CheckRun`（沒有工作流程名稱），剛好同名也不能頂替被跳過的那台。
    let jobs = || (rows.iter()).filter(|r| from_actions(r));
    let same: Vec<&Value> = jobs().filter(|r| name(r) == want).collect();
    if same.iter().any(|r| word(r) == "SUCCESS") {
        return Seen::Passed;
    }
    if !same.is_empty() {
        return Seen::Skipped;
    }
    // `rust (1)` 那種：整關被跳過時 GitHub 只列一列 `rust`，沒有 `rust (1)`。
    let whole = want.split_once(" (").map(|(job, _)| job);
    let whole_skipped = whole.is_some_and(|job| {
        jobs().any(|r| name(r) == job && matches!(word(r), "SKIPPED" | "NEUTRAL"))
    });
    if whole_skipped {
        Seen::Skipped
    } else {
        Seen::Missing
    }
}
