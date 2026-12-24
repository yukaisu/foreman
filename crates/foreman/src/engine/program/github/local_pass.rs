//! GitHub 因為付款失敗或到花費上限沒開機器跑檢查時（`no_machine.rs`），拿這台電腦整套跑過同樣內容、過了的結果代替。
//! 等檢查（`wait_ci`）與合併（`merge`）共用 `stand_in`：沒開機器的要當成過，只准走這裡
//! （`tests/github_local_pass.rs` 每一種不成立各有一列，兩格都跑）。這裡不重跑檢查，只認「跑檢查」那格的結果。
//!
//! 照順序查，任一項不成立或查不出來就停下、寫為什麼，不合：
//! 1. 每一關都是付款那句。別關跑完了沒在 `settle` 就擋過了。
//! 2. 專案登記了檢查腳本；最近一次整套的結論是過；這次沒改到那支腳本；從那次開跑起沒重新登記過。
//! 3. 那次跑的內容跟 PR 這一版一模一樣（比 `tree_of`：推之前會把提交壓成一顆，編號不同、內容相同）。
//! 4. 沒改到 `.github/`：GitHub 上的檢查設定，腳本驗不到。
//! 5. 重問一次 GitHub：還是這一版（換了就等一輪重判），而且沒擋這張 PR（`mergeStateStatus`，不認得的字一律停）。
//! 6. 這一版在 PR 留過言。沒有就查金鑰、留言，然後等一輪：查金鑰最久兩分鐘，手上的檢查已經舊了，
//!    下一輪整個重問、重查一遍才算數。留言認裡面藏的記號，被砍重來、換到合併那格都不會再留一則。
//!
//! 保護不到：腳本沒包含 GitHub 上的哪幾步（留言寫明）；測試是 AI 寫的，結果可以謊報（`run_checks.rs` 檔頭）；
//! 有人按了重跑、GitHub 還沒建出第一關的那一兩秒。

use super::super::Mark;
use super::super::run_checks::git_path;
use super::no_machine::{PAID_OUT, is_payment, stopped};
use super::wait_ci::Off;
use super::{Ctx, MERGE, Step, body::code, gh_json, have, short};
use crate::outbound::{self, Blocked};
use crate::store::LocalPass;
use crate::taipei;
use crate::workspace::{changed_under, git_dir, tree_of};

/// GitHub 放檢查設定的資料夾。
const GITHUB_DIR: &str = ".github";
/// 停下的原因最多列幾個檔名：只要看得出是碰到檢查設定，全部列出來太長。
const MAX_LISTED: usize = 3;

/// 這台電腦的結果能不能代替 GitHub 沒跑的檢查。`None` 是可以，照綠的往下走；`Some` 照它回（停下或等一輪）。
/// `at` 是 PR 現在那一版；`posted` 是這次執行替哪一版留過言，GitHub 的清單晚一點才列出來時不會每一輪再留一則。
pub(super) fn stand_in(
    ctx: &Ctx,
    number: i64,
    at: &str,
    off: &Off,
    posted: &mut Option<String>,
    mark: Mark,
) -> Result<Option<Step>, String> {
    let stop = |why: Option<&str>| Ok(Some(stopped(number, off, why, false)));
    if !is_payment(&off.said) {
        return stop(None);
    }
    let (script, local) = match same_content(ctx, at)? {
        Ok(found) => found,
        Err(why) => {
            return stop(Some(&format!("這台電腦的檢查結果不能代替：{why}。")));
        }
    };
    let n = number.to_string();
    let fields = "headRefOid,mergeStateStatus,comments";
    let v = match gh_json(ctx.gh.call(&["pr", "view", &n, "--json", fields], None)) {
        Ok(v) => v,
        Err(step) => return Ok(Some(step)),
    };
    mark("ci:looked")?;
    if v["headRefOid"] != at {
        return Ok(Some(Step::Wait));
    }
    let passed = format!("這台電腦整套跑過同樣的內容，過了（{}）", counts(local));
    match v["mergeStateStatus"].as_str().unwrap_or("讀不到") {
        "CLEAN" | "UNSTABLE" | "HAS_HOOKS" => {}
        // 落後或衝突：合併那格自己會併主分支。那格走到這裡時已經併好了，是 GitHub 還沒算完。
        "BEHIND" | "DIRTY" if ctx.action != MERGE => {}
        "BEHIND" | "DIRTY" | "UNKNOWN" => return Ok(Some(Step::Wait)),
        state => {
            let rule = state == "BLOCKED";
            let guess = if rule {
                "，多半是設了「檢查沒過不准合」"
            } else {
                ""
            };
            let why = format!("{passed}，但 GitHub 不讓這張 PR 合（狀態 {state}{guess}）。");
            return Ok(Some(stopped(number, off, Some(&why), rule)));
        }
    }
    let sign = format!("<!-- foreman 本機檢查 {at} -->");
    let listed = (v["comments"].as_array().into_iter().flatten())
        .any(|c| c["body"].as_str().is_some_and(|b| b.contains(&sign)));
    if listed || posted.as_deref() == Some(at) {
        return Ok(None);
    }
    let repo = std::path::Path::new(&ctx.ws.project.path);
    let text = comment(at, off, &script, local, &sign);
    let why = match outbound::pr_comment(&ctx.gh, ctx.outbound, repo, &n, &text) {
        Ok(_) => {
            *posted = Some(at.to_string());
            mark("ci:commented")?;
            return Ok(Some(Step::Wait));
        }
        Err(Blocked::Gh(step)) => return Ok(Some(step)),
        Err(Blocked::Hit(found)) => outbound::say_found(&found),
        Err(Blocked::Error(why)) => format!("留言前查金鑰沒做完：{why}"),
    };
    stop(Some(&format!(
        "{passed}，但要寫在 PR 上的留言沒送，所以先不往下：{why}。"
    )))
}

/// 檔頭第 2～4 項。成立回登記的腳本與那次的結果，不成立回哪裡不成立（裡層的 `Err`）。
fn same_content<'a>(
    ctx: &'a Ctx,
    at: &str,
) -> Result<Result<(String, &'a LocalPass), String>, String> {
    let project = &ctx.ws.project;
    let control = &ctx.ws.control;
    let no = |why: String| Ok(Err(why));
    let Some(script) = project.checks.as_deref().map(git_path) else {
        return no("專案沒有登記檢查腳本".to_string());
    };
    let Some(local) = &ctx.gh_order.local else {
        return no("最近一次整套檢查沒有過，或沒有整套跑過".to_string());
    };
    if local.script_changed {
        return no(format!(
            "這次改到登記的檢查腳本（{script}），跑的是主分支上舊的那份"
        ));
    }
    if local.re_registered {
        return no("那次檢查開始之後專案重新登記過，跑的不一定是現在登記的那支腳本".to_string());
    }
    if !git_dir(control).is_dir() || !have(control, &local.head)? || !have(control, at)? {
        return no("那次跑的內容或 PR 這一版已經不在這台電腦上，比不了".to_string());
    }
    if tree_of(control, &local.head)? != tree_of(control, at)? {
        return no(format!(
            "這台電腦整套跑過的內容跟 PR 現在這一版（{}）不一樣",
            short(at)
        ));
    }
    let changed = changed_under(control, &project.branch, at, GITHUB_DIR)?;
    if !changed.is_empty() {
        let more = match changed.len() {
            n if n > MAX_LISTED => format!(" 等 {n} 個檔"),
            _ => String::new(),
        };
        let shown = changed[..changed.len().min(MAX_LISTED)].join("、");
        return no(format!(
            "這次改到 GitHub 的檢查設定（{shown}{more}），腳本驗不到它"
        ));
    }
    Ok(Ok((script, local)))
}

fn counts(l: &LocalPass) -> String {
    format!(
        "共 {} 個，過 {} 個，跳過 {} 個",
        l.total,
        l.total - l.skipped,
        l.skipped
    )
}

/// PR 上那則留言。不放測試名與輸出：那是 AI 寫的字。
fn comment(at: &str, off: &Off, script: &str, l: &LocalPass, sign: &str) -> String {
    let flaky = match l.flaky {
        0 => String::new(),
        n => format!("，{n} 個第一次紅、單獨重跑才過"),
    };
    let names: Vec<String> = off.names.iter().map(|n| code(n)).collect();
    format!(
        "GitHub 沒有開機器跑這一版的檢查（{PAID_OUT}），foreman 改看跑 foreman 那台電腦上的結果：過了。\n\n\
         - 這一版：{at}\n\
         - 跑了什麼：專案登記的檢查腳本 {}，主分支上那一版，整套\n\
         - 結果：{}{flaky}；{} {}（台北時間）跑完\n\
         - GitHub 沒開機器的：{}\n\
         - 腳本不一定包含 GitHub 上的每一步，沒包含的這次沒有跑\n\n{sign}\n",
        code(script),
        counts(l),
        taipei::date(l.at),
        taipei::clock(l.at, l.at),
        names.join("、")
    )
}
