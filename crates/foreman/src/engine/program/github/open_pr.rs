//! `open-pr`：替工作分支開一張 PR，開過就沿用。內文由控制程式組好放在派工單（`body.rs`），這裡只送出去。
//!
//! 每一輪（回錯時整輪重來，見 `mod.rs`）先用分支名查開過沒（`gh pr list --head <分支> --state all`）：
//! - 有開著的 → 沿用，內文換成最新的（`gh pr edit --body-file -`）。
//! - 有已合併的 → 合的就是控制程式那份現在這一顆：交回已合併（之後合併那格直接過）；不是：停下（之後的改動合不進去）。
//! - 只有關掉的或沒有 → `gh pr create`（不開成草稿：有些 repo 草稿不跑 CI，等 CI 會等不到）。
//!
//! 開完、記進資料檔之前被砍：重來時查得到剛開的那張，沿用，不會開第二張。交回的 `head` 一律是控制程式那份 HEAD。

use super::super::Mark;
use super::super::message::{PrSaid, ProgramOrder, ProgramOutcome};
use super::{
    CHECKING, MERGED, Step, broken, gh_json, gh_ok, merged_elsewhere, need, passed, retrying,
};
use crate::engine::program::workspace::branch::PREFIX;
use crate::workspace::git::clear_locks;
use crate::workspace::{branch, git_dir, head};
use serde_json::Value;

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ctx = match need(order) {
        Ok(c) => c,
        Err(o) => return Ok(o),
    };
    let control = &ctx.ws.control;
    if !git_dir(control).is_dir() {
        return Ok(broken(
            "還沒有控制程式那份：步驟表在開 PR 之前要有開資料夾那格（open-workspace）",
        ));
    }
    clear_locks(&git_dir(control))?;
    let Some(b) = branch(control)?.filter(|b| b.starts_with(PREFIX)) else {
        return Ok(broken(
            "控制程式那份沒有切在工作分支上：步驟表在開 PR 之前要有開分支那格（open-branch）",
        ));
    };
    let now = head(control)?;
    let body = ctx.gh_order.body.clone().unwrap_or_default();
    let base = ctx.ws.project.branch.clone();
    let title = ctx.ws.title.trim().to_string();
    retrying(&ctx, "開 PR", mark, |mark| {
        let list = match gh_json(ctx.gh.call(
            &[
                "pr",
                "list",
                "--head",
                &b,
                "--state",
                "all",
                "--json",
                "number,url,state,headRefOid",
            ],
            None,
        )) {
            Ok(v) => v,
            Err(step) => return Ok(step),
        };
        let rows = list.as_array().cloned().unwrap_or_default();
        let pick = |state: &str| rows.iter().find(|r| r["state"] == state).cloned();
        mark("open-pr:listed")?;
        if let Some(open) = pick("OPEN") {
            let Some(pr) = pr_of(&open, &now, CHECKING) else {
                return Ok(Step::Flaky(format!("gh pr list 的輸出少了欄位：{open}")));
            };
            let n = pr.number.to_string();
            if let Err(step) = gh_ok(
                ctx.gh
                    .call(&["pr", "edit", &n, "--body-file", "-"], Some(&body)),
            ) {
                return Ok(step);
            }
            mark("open-pr:edited")?;
            return Ok(Step::done(passed(Some(pr))));
        }
        if let Some(done) = pick("MERGED") {
            let Some(pr) = pr_of(&done, &now, MERGED) else {
                return Ok(Step::Flaky(format!("gh pr list 的輸出少了欄位：{done}")));
            };
            return Ok(Step::done(if done["headRefOid"] == now.as_str() {
                passed(Some(pr))
            } else {
                merged_elsewhere(pr.number)
            }));
        }
        let made = match gh_ok(ctx.gh.call(
            &[
                "pr",
                "create",
                "--head",
                &b,
                "--base",
                &base,
                "--title",
                &title,
                "--body-file",
                "-",
            ],
            Some(&body),
        )) {
            Ok(o) => o,
            Err(step) => return Ok(step),
        };
        mark("open-pr:created")?;
        // gh pr create 印的最後一行是網址（前面可能有提示）。
        let url = made
            .stdout
            .lines()
            .map(str::trim)
            .rfind(|l| l.starts_with("https://github.com/"));
        let number = url
            .and_then(|u| u.rsplit('/').next())
            .and_then(|n| n.parse::<i64>().ok());
        match (url, number) {
            (Some(url), Some(number)) => Ok(Step::done(passed(Some(PrSaid {
                number,
                url: url.to_string(),
                head: now.clone(),
                state: CHECKING.to_string(),
                updated_at: None,
                carried: false,
            })))),
            // 開了但讀不出號碼：下一輪 list 查得到它，沿用。
            _ => Ok(Step::Flaky(format!(
                "gh pr create 沒印出 PR 網址：{}",
                made.stdout.trim()
            ))),
        }
    })
}

/// `gh pr list` 的一列換成要交回的 PR；`head` 用控制程式那份的。
fn pr_of(row: &Value, head: &str, state: &str) -> Option<PrSaid> {
    Some(PrSaid {
        number: row["number"].as_i64()?,
        url: row["url"].as_str()?.to_string(),
        head: head.to_string(),
        state: state.to_string(),
        updated_at: None,
        carried: false,
    })
}
