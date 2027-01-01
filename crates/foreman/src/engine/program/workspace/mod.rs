//! 碰程式碼的四個背景動作，一個動作一個檔：開資料夾（`open`）、開分支（`branch`）、取回改動（`collect`）、收尾（`cleanup`）；
//! 另有放棄的工作的收尾（`tidy`），不是步驟表的動作，只有巡查的工人層派得到它。
//! 共用的位置、git 指令、存內容與換新 AI 那份在 `crate::workspace`；跑專案的測試之前記下分支與記號、跑完或被砍之後還原在 `rerun_mark`。
//!
//! 被砍掉重來：四個都不靠流水帳，靠控制程式那份裡的東西認做到哪（資料夾在不在、`refs/foreman/` 底下的 ref）。
//! 每個動作開頭先刪 `.git` 底下留下的鎖檔、整理 git 設定、還原上一次檢查弄亂的（`ready`），每個小步驟之間叫一次 `mark`
//! （`tests/workspace_crash.rs` 讓第 k 個回錯、換執行編號重來，比結果跟沒被砍一樣）。

pub mod branch;
pub mod ci;
pub mod cleanup;
pub mod collect;
pub mod left;
pub mod open;
pub mod rerun_mark;
pub mod tidy;

use super::github::{NOT_FOUND_PR, Step, gh_json};
use super::message::{OrderPr, OrderWorkspace, ProgramOrder, ProgramOutcome};
use crate::github::gh::Gh;
use crate::guard::prints::AGAIN;
use crate::workspace::own_config;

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

/// 專案登記的網址；沒有遠端的專案，控制程式那份的 origin 就是使用者的 repo。
fn origin_url(ws: &OrderWorkspace) -> &str {
    ws.project.remote.as_deref().unwrap_or(&ws.project.path)
}

/// 連外之前把控制程式那份的 git 設定整理回來（`workspace::own_config`）。整理不了回停下的原因：照走會推到別處。
pub(crate) fn point_origin(ws: &OrderWorkspace) -> Option<String> {
    own_config::point_origin(&ws.control, Some(origin_url(ws)))
        .err()
        .map(|why| format!("{why}。沒有往下做，處理好再{AGAIN}。"))
}

/// 會連外、會讓分支或記號往前走的格子開頭都叫這支：清鎖檔、整理 git 設定，再把上一次檢查弄亂的還原。
/// 有原因就停下。先整理設定：還原也要下 git 指令，設定可能把它帶到別的資料夾。
pub(super) fn ready(ws: &OrderWorkspace) -> Result<Option<String>, String> {
    if let Some(why) = point_origin(ws) {
        return Ok(Some(why));
    }
    rerun_mark::undo_or_say(&ws.control)
}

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
            doubt: None,
        })
}

/// 決定 GitHub 自動跑什麼的資料夾：推上去就可能照新的內容跑。小修改到就停（`collect.rs`），放棄時沒推過的不推（`tidy.rs`），
/// 其他的使用者看過才推（`ci.rs`）。
pub(super) const CI_DIR: &str = ".github/";

/// 停下等你的那種結果。
pub(super) fn broken(reason: impl Into<String>) -> ProgramOutcome {
    ProgramOutcome::Broken {
        reason: reason.into(),
        doubt: None,
    }
}

/// 控制程式那份不在，`before`（「跑檢查」「開 PR」）做不了。開好之後才不見的、跟從來沒開過的，這裡分不出來
/// （整顆硬碟換掉時 AI 那份也一起沒了），所以兩種都寫。查專案那格的出路不一樣，自己寫（`probe.rs`）。
pub(crate) fn no_control(control: &std::path::Path, before: &str) -> ProgramOutcome {
    broken(format!(
        "控制程式那份專案資料夾不在：{}。開好之後才不見的，找得回來就放回原位再按〔重試〕，找不回來就按〔放棄〕、另開一件；\
從來沒開過的，是步驟表在{before}之前少了開資料夾那格（open-workspace）",
        control.display()
    ))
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
    use super::github::{fetch_branch, have, is_ancestor, short};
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

/// GitHub 上這張 PR 現在的樣子（`pr_now`）。
pub(super) struct PrNow {
    /// 從哪條分支開的。
    pub branch: String,
    /// 現在那一版；合併過的是合併的那一版。
    pub head: String,
    pub state: PrState,
}

pub(super) enum PrState {
    Open,
    Closed,
    /// 合進登記的主分支。
    Merged,
    /// 合進了別的分支（哪一條）。
    Elsewhere(String),
}

/// 向 GitHub 問這張 PR 現在怎樣；GitHub 說找不到是 `None`。兩種收尾都用它：資料檔記的 PR 狀態可能是假的或舊的，
/// 刪東西、關 PR 之前都要現在問過。
pub(super) fn pr_now(gh: &Gh, number: i64, main: &str) -> Result<Option<PrNow>, Step> {
    let n = number.to_string();
    let fields = "state,headRefOid,headRefName,baseRefName";
    let viewed = gh.call(&["pr", "view", &n, "--json", fields], None);
    if let Ok(o) = &viewed
        && o.code != 0
        && NOT_FOUND_PR.iter().any(|w| o.stderr.contains(w))
    {
        return Ok(None);
    }
    let v = gh_json(viewed)?;
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let base = text("baseRefName");
    let state = match v["state"].as_str() {
        Some("OPEN") => PrState::Open,
        Some("CLOSED") => PrState::Closed,
        Some("MERGED") if base == main => PrState::Merged,
        Some("MERGED") => PrState::Elsewhere(base),
        other => return Err(Step::Flaky(format!("gh pr view 回的狀態看不懂：{other:?}"))),
    };
    Ok(Some(PrNow {
        branch: text("headRefName"),
        head: text("headRefOid"),
        state,
    }))
}

/// 從分支 `b` 開、已經合進主分支的那幾張：（號碼, 合併的那一版）。
pub(super) fn merged_from(gh: &Gh, b: &str, main: &str) -> Result<Vec<(i64, String)>, Step> {
    let fields = "number,headRefOid,baseRefName";
    let args = [
        "pr", "list", "--head", b, "--state", "merged", "--json", fields,
    ];
    let v = gh_json(gh.call(&args, None))?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["baseRefName"] == main)
        .filter_map(|p| Some((p["number"].as_i64()?, p["headRefOid"].as_str()?.to_string())))
        .collect())
}

/// 照分支名找自己合併過的那張：合的那一版就是 `at`、或 `at` 在它的歷史裡才認。
/// 紀錄的號碼記錯、沒記到、或同一條分支後來另開一張才合併時用。
pub(super) fn merged_own(
    gh: &Gh,
    ws: &OrderWorkspace,
    b: &str,
    at: &str,
) -> Result<Option<(i64, String)>, Step> {
    for (number, head) in merged_from(gh, b, &ws.project.branch)? {
        let pr = OrderPr {
            state: MERGED.to_string(),
            head,
        };
        let merged = merged_with(&ws.control, Some(&pr), at, Some(b)).map_err(Step::Flaky)?;
        if merged.yes() {
            return Ok(Some((number, pr.head)));
        }
    }
    Ok(None)
}
