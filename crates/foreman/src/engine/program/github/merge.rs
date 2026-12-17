//! `merge`：你按〔合併〕之後合併 PR。合併退不回來，所以只合你看過的那一版，而且把那一版交給 GitHub 比。
//!
//! 每一輪（回錯時整輪重來，見 `mod.rs`）：
//! 1. 抓主分支最新那一顆、`gh pr view --json state,headRefOid,mergeable`。
//! 2. 已經合併：合的那一版在 `approved` 裡（上次合完才被砍）、或就是資料檔記的那一版（有人在 GitHub 上先合了同一版）→ 過；
//!    都不是 → 停下。被關掉 → 停下。
//! 3. 還開著、派工單裡卻沒有你同意的版本（`approved`：按〔合併〕時看到的、〔先同意合併〕勾著時的、程式併主分支後推的）
//!    → 停下請你到網頁按。用 `foreman job approve` 核准合併那一關不會記下你看到哪一版，所以走到這裡會停；不算退回次數。
//! 4. `mergeable` 是 `CONFLICTING` → 停下（主分支有衝突的改動，先併進來的程式還沒做）；`UNKNOWN` → GitHub 還在算，等一下再查。
//! 5. PR 現在那一版不在 `approved` 裡（你按完之後又有人推了）→ 不過，照步驟表退回等 CI，原因寫兩個版本號，
//!    同一筆把 PR 那一版記成新的、狀態改回檢查中：新那一版的 CI 綠了、你重按之後才合。
//! 6. 主分支最新那一顆不是 PR 分支的祖先（主分支往前走了）→ 停下：兩件各自測過，合起來不一定對；把主分支併進來的程式還沒做。
//! 7. `gh pr merge <號> --squash --match-head-commit <那一版>`：GitHub 那一側再比一次，查完到合併之間有人推了也會拒合。
//!    要排隊合併的 repo → 停下（還不支援）。合完再查一次確定已合併才交回。

use super::super::Mark;
use super::super::message::{PrSaid, ProgramOrder, ProgramOutcome};
use super::{
    CHECKING, MERGED, Step, broken, fetch_branch, gh_json, gh_ok, have, is_ancestor,
    merged_elsewhere, need, passed, retrying, short,
};
use crate::workspace::git::{Git, clear_locks};
use crate::workspace::git_dir;

/// 合併方式：壓成一顆提交（12-17 照預設先做；改這一個常數就換，已合併的不受影響）。
pub const HOW: &str = "--squash";

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ctx = match need(order) {
        Ok(c) => c,
        Err(o) => return Ok(o),
    };
    let control = &ctx.ws.control;
    let Some(pr) = ctx.gh_order.pr.clone() else {
        return Ok(broken(
            "這件工作還沒有 PR：步驟表在合併之前要有開 PR 那格（open-pr）",
        ));
    };
    let approved = &ctx.gh_order.approved;
    if !git_dir(control).is_dir() {
        return Ok(broken("控制程式那份不在了，查不了主分支有沒有往前走"));
    }
    clear_locks(&git_dir(control))?;
    let main = ctx.ws.project.branch.clone();
    let seen = approved.first().cloned().unwrap_or_default();
    retrying(&ctx, "合併", mark, |mark| {
        let n = pr.number.to_string();
        let fetched = Git::remote(control)
            .args(["fetch", "-q", "--no-tags", "origin"])
            .arg(format!("+refs/heads/{main}:refs/remotes/origin/{main}"))
            .output()?;
        if fetched.code != 0 {
            return Ok(Step::Flaky(format!(
                "git fetch 主分支失敗（結束碼 {}）：{}",
                fetched.code,
                fetched.stderr.trim()
            )));
        }
        let v = match gh_json(ctx.gh.call(
            &["pr", "view", &n, "--json", "state,headRefOid,mergeable"],
            None,
        )) {
            Ok(v) => v,
            Err(step) => return Ok(step),
        };
        mark("merge:viewed")?;
        let at = v["headRefOid"].as_str().unwrap_or("").to_string();
        let said = |head: &str, state: &str| PrSaid {
            head: head.to_string(),
            state: state.to_string(),
            updated_at: None,
            ..pr.clone()
        };
        match v["state"].as_str() {
            // 已經合了：合的是你同意的那一版，或就是資料檔記的那一版（有人在 GitHub 上先合了，內容跟這件工作推的一樣），
            // 照實記成已合併；沒按合併紀錄也一樣，合併已經發生，停下也收不回來，只會讓工作卡在這格。
            Some("MERGED") if approved.contains(&at) || at == pr.head => {
                return Ok(Step::done(passed(Some(said(&at, MERGED)))));
            }
            Some("MERGED") => return Ok(Step::done(merged_elsewhere(pr.number))),
            Some("CLOSED") => {
                return Ok(Step::done(broken(format!(
                    "PR #{} 在 GitHub 上被關掉了，沒有合併；要接著做請在 GitHub 上重新打開再按重試",
                    pr.number
                ))));
            }
            Some("OPEN") => {}
            other => return Ok(Step::Flaky(format!("gh pr view 回的狀態看不懂：{other:?}"))),
        }
        if approved.is_empty() {
            return Ok(Step::done(broken(format!(
                "沒有你在網頁按〔合併〕的紀錄（用指令核准不會記下你看到的是哪一版），請到新首頁的工作面板按〔合併〕；PR #{}",
                pr.number
            ))));
        }
        match v["mergeable"].as_str() {
            Some("CONFLICTING") => {
                return Ok(Step::done(broken(format!(
                    "PR #{} 跟主分支的新改動衝突，把主分支併進來的程式還沒做；先別合，等那支程式做好再按重試",
                    pr.number
                ))));
            }
            Some("UNKNOWN") | None => return Ok(Step::Wait),
            Some(_) => {}
        }
        if !approved.contains(&at) {
            return Ok(Step::done(ProgramOutcome::Failed {
                reason: format!(
                    "PR #{} 在你按合併之後又多了改動（你看的是 {}，現在是 {}），等新那一版的檢查跑完，重新看過再按",
                    pr.number,
                    short(&seen),
                    short(&at)
                ),
                pr: Some(said(&at, CHECKING)),
            }));
        }
        let b = crate::workspace::branch(control)?;
        if !have(control, &at)?
            && let Some(b) = &b
            && let Err(step) = fetch_branch(control, b)
        {
            return Ok(step);
        }
        if !have(control, &at)? {
            return Ok(Step::Flaky(format!("抓不到 PR 那一版（{}）", short(&at))));
        }
        let tip = format!("refs/remotes/origin/{main}");
        if !is_ancestor(control, &tip, &at)? {
            return Ok(Step::done(broken(format!(
                "主分支有新的改動，先把它併進來的程式還沒做；PR #{} 先不合，那支程式做好後按重試",
                pr.number
            ))));
        }
        mark("merge:checked")?;
        let out = ctx
            .gh
            .call(&["pr", "merge", &n, HOW, "--match-head-commit", &at], None);
        if let Ok(o) = &out
            && (o.stderr.contains("merge queue") || o.stdout.contains("merge queue"))
        {
            return Ok(Step::done(broken(format!(
                "這個 repo 要排隊合併（merge queue），還不支援；PR #{} 請到 GitHub 上自己合，合完按重試",
                pr.number
            ))));
        }
        if let Err(step) = gh_ok(out) {
            // 被拒（版本對不上、別人剛合）或斷線：下一輪重查會分出是哪一種。
            return Ok(step);
        }
        mark("merge:merged")?;
        let v = match gh_json(
            ctx.gh
                .call(&["pr", "view", &n, "--json", "state,headRefOid"], None),
        ) {
            Ok(v) => v,
            Err(step) => return Ok(step),
        };
        if v["state"] == "MERGED" && v["headRefOid"] == at.as_str() {
            return Ok(Step::done(passed(Some(said(&at, MERGED)))));
        }
        Ok(Step::Flaky(format!(
            "gh pr merge 說好了，PR #{} 卻還沒合併",
            pr.number
        )))
    })
}
