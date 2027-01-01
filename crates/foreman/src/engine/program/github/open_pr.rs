//! `open-pr`：替工作分支開一張 PR，開過就沿用。內文由控制程式組好放在派工單（`body.rs`），這裡只送出去。
//!
//! 每一輪（回錯時整輪重來，見 `mod.rs`）先用分支名查開過沒（`gh pr list --head <分支> --state all`）：
//! - 有開著的 → 沿用，內文換成最新的（`gh pr edit --body-file -`）；標題是 AI 寫的就一起換。
//! - 有已合併的 → 合的就是控制程式那份現在這一顆：交回已合併（之後合併那格直接過）；不是：停下（之後的改動合不進去）。
//! - 上面兩種的目標不是登記的主分支（有人在 GitHub 上改過）→ 停下（`wrong_base`）。
//! - 只有關掉的或沒有 → `gh pr create`（不開成草稿：有些 repo 草稿不跑 CI，等 CI 會等不到）。GitHub 沒收、工作分支又沒有
//!   自己的提交（AI 只交產出的檔、沒改程式）→ 停下（`NOTHING`），不重試。放在送出之後：說明裡的金鑰照樣先查到。
//!   拿掉這道 tests/github_actions.rs 的 `open_pr_stops_at_once_when_no_code_changed` 會紅。
//!
//! 開完、記進資料檔之前被砍：重來時查得到剛開的那張，沿用，不會開第二張。交回的 `head` 一律是控制程式那份 HEAD。
//!
//! 標題：派工單帶了 AI 寫的（專案登記過格式）就用它，送之前再查一次合不合（`title.rs`），不合 → 不過（照步驟表退回實作），
//! GitHub 上什麼都沒開、沒改；沒帶就用工作標題，沿用開著的 PR 時不換標題。已經合併的那條路不查標題。
//!
//! 對應的工作單：派工單帶了單號，送之前查一次單，內文多程式寫的那一行（`issue.rs`）；查不到、已經關了都照樣送。
//!
//! 開 PR、改內文之前都交給送出前的關口（`outbound::pr_create`、`pr_edit`）查標題與內文：查到的全在 AI 寫的說明、AI 寫的標題裡
//! → 不過（照步驟表退回實作）；有在工作標題或控制程式量的那段 → 停下；沒查完 → 停下。

use super::super::Mark;
use super::super::message::{PrSaid, ProgramOrder, ProgramOutcome};
use super::{
    CHECKING, MERGED, Step, body, broken, failed, gh_json, is_ancestor, issue, merged_elsewhere,
    need, passed, retrying, title, wrong_base,
};
use crate::engine::program::workspace::branch::PREFIX;
use crate::engine::program::workspace::no_control;
use crate::outbound::{self, Blocked, PrTitle};
use crate::workspace::git::clear_locks;
use crate::workspace::{branch, git_dir, head};
use serde_json::Value;
use std::path::Path;

/// 沒有東西可以開 PR 時停下的原因。
const NOTHING: &str = "這次沒有改到程式碼，不用開 PR。要 AI 改程式：按〔送回修正〕寫一句要改什麼；\
只要產出的檔：到產出資料夾拿，再按〔放棄〕收掉";

#[expect(
    clippy::too_many_lines,
    reason = "開 PR 的準備與重試的那一圈共用同一份標題與內文，拆開要整組傳"
)]
pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ctx = match need(order) {
        Ok(c) => c,
        Err(o) => return Ok(o),
    };
    let control = &ctx.ws.control;
    if !git_dir(control).is_dir() {
        return Ok(no_control(control, "開 PR "));
    }
    clear_locks(&git_dir(control))?;
    let Some(b) = branch(control)?.filter(|b| b.starts_with(PREFIX)) else {
        return Ok(broken(
            "控制程式那份沒有切在工作分支上：步驟表在開 PR 之前要有開分支那格（open-branch）",
        ));
    };
    let now = head(control)?;
    // 每一輪重新接，不接在上一輪接過的後面：重試時那行只有一條。
    let body = || {
        let text = ctx.gh_order.body.clone().unwrap_or_default();
        match ctx.gh_order.issue {
            Some(n) => body::with_issue(&text, &issue::line(&ctx.gh, n)),
            None => text,
        }
    };
    let base = ctx.ws.project.branch.clone();
    let ai_title = ctx.gh_order.title.as_deref();
    let job_title = ctx.ws.title.trim();
    // 收回改動時查過；擋不經過那格的（見 `title.rs` 檔頭）。拿掉 tests/pr_title.rs 會紅。
    let bad_title = || Some(Step::done(failed(title::say(&title::trouble(ai_title?)?))));
    let repo = Path::new(&ctx.ws.project.path);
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
                "number,url,state,headRefOid,baseRefName",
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
            if let Some(stop) = wrong_base(&open, &base, pr.number) {
                return Ok(stop);
            }
            if let Some(back) = bad_title() {
                return Ok(back);
            }
            let n = pr.number.to_string();
            let new = ai_title.map(PrTitle::Ai);
            if let Err(b) = outbound::pr_edit(&ctx.gh, ctx.outbound, repo, &n, new, &body()) {
                return Ok(blocked(b));
            }
            mark("open-pr:edited")?;
            return Ok(Step::done(passed(Some(pr))));
        }
        if let Some(done) = pick("MERGED") {
            let Some(pr) = pr_of(&done, &now, MERGED) else {
                return Ok(Step::Flaky(format!("gh pr list 的輸出少了欄位：{done}")));
            };
            if let Some(stop) = wrong_base(&done, &base, pr.number) {
                return Ok(stop);
            }
            return Ok(Step::done(if done["headRefOid"] == now.as_str() {
                passed(Some(pr))
            } else {
                merged_elsewhere(pr.number)
            }));
        }
        if let Some(back) = bad_title() {
            return Ok(back);
        }
        let title = ai_title.map_or(PrTitle::Job(job_title), PrTitle::Ai);
        let made = match outbound::pr_create(&ctx.gh, ctx.outbound, repo, &b, &base, title, &body())
        {
            Ok(o) => o,
            // GitHub 沒收，而且這一顆本來就在主分支裡：再試也一樣。看提交、不認錯誤訊息的字。控制程式那份的主分支可能比
            // GitHub 舊，但主分支只往前走：舊的那份裡有的，GitHub 上一定也有。
            // 比不出來（推完才改了登記的主分支，那份沒有它）當成不確定，照舊重試，不蓋掉 GitHub 原本那句。
            Err(Blocked::Gh(Step::Flaky(_)))
                if matches!(
                    is_ancestor(control, &now, &format!("refs/remotes/origin/{base}")),
                    Ok(true)
                ) =>
            {
                return Ok(Step::done(broken(NOTHING)));
            }
            Err(b) => return Ok(blocked(b)),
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
                others: None,
                latest: false,
                local_only: false,
                resolved: None,
                only_you: None,
            })))),
            // 開了但讀不出號碼：下一輪 list 查得到它，沿用。
            _ => Ok(Step::Flaky(format!(
                "gh pr create 沒印出 PR 網址：{}",
                made.stdout.trim()
            ))),
        }
    })
}

/// 送出前的關口沒送的結果：查到的全在 AI 寫的說明、標題裡 → 不過（照步驟表退回實作重寫）；有在工作標題、
/// 控制程式量的那段 → 停下；沒查完 → 停下；`gh` 回錯照 `mod.rs` 的規矩。
fn blocked(b: Blocked) -> Step {
    match b {
        Blocked::Hit(found) if found.iter().any(|f| !f.fixable) => {
            Step::done(broken(outbound::say_stuck(&found)))
        }
        Blocked::Hit(found) => Step::done(failed(outbound::say_fix(&found))),
        Blocked::Error(why) => Step::done(broken(format!("開 PR 前查金鑰沒做完，不送：{why}"))),
        Blocked::Gh(step) => step,
    }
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
        others: None,
        latest: false,
        local_only: false,
        resolved: None,
        only_you: None,
    })
}
