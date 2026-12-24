//! 等檢查那格碰到跟主分支衝突：GitHub 有衝突就不跑檢查，等不到，所以用合併那格的解法（`merge.rs` 的 `both_changed`）提早交給 AI。
//! 文字衝突 → 帶記號的內容放進 AI 那份、交回「衝突」（步驟表 `on_conflict` 退回實作）；別種衝突 → 停下列檔名。
//! 沒有衝突時不把主分支併進來：檢查照跑，併了只是多跑一輪。
//!
//! 別人推的提交先查金鑰才交（同 `merge.rs` 檔頭第 5 點），清單跟著衝突一起交回：AI 解完它們就進了控制程式那份，之後減不出來。
//! 交回之前控制程式那份會先對齊到 PR 那一版，這中間被砍、重來時一減也是 0 個，所以動手前記下原本在哪（`REF_HANDING`），
//! 重來先退回去再從頭查（`undo_half`）。拿掉它，`tests/github_crash.rs` 等檢查那幾支會紅。

use super::super::Mark;
use super::super::message::{PrSaid, ProgramOutcome};
use super::super::workspace::open::fetch_main;
use super::merge::{both_changed, keys_first};
use super::{CHECKING, Ctx, Step, is_ancestor, others};
use crate::store::OtherCommit;
use crate::workspace::git::Git;
use crate::workspace::merge_tree::merge_tree;
use crate::workspace::{
    REF_AI_HEAD, REF_AI_TREE, REF_CARRIED, REF_HANDING, REF_MERGING, delete_ref, head, put_back,
    read_ref, set_ref, tree_of,
};

/// 看錯了、其實不是金鑰時怎麼走。不能照合併那格叫人自己合：有衝突要先解，解了再合就是別的版本，會停在「要再改請另開一件」。
const NOT_A_KEY: &str = "看過確定不是金鑰，就到 GitHub 上解掉衝突（先不要合），再按〔放行重跑〕。不要按〔送回去修〕：AI 改不到別人推的提交。";

/// GitHub 說 PR 那一版 `at` 跟主分支衝突：這台電腦算也有就交出去；算沒有回 `None`，照舊看檢查。`before` 是資料檔記的別人的提交。
pub(super) fn hand_over(
    ctx: &Ctx,
    pr: &PrSaid,
    at: &str,
    before: &[OtherCommit],
    mark: Mark,
) -> Result<Option<Step>, String> {
    let control = &ctx.ws.control;
    let main = &ctx.ws.project.branch;
    if let Err(e) = fetch_main(control, main) {
        return Ok(Some(Step::Flaky(e)));
    }
    let m = Git::local(control)
        .args(["rev-parse", "--verify"])
        .arg(format!("refs/remotes/origin/{main}^{{commit}}"))
        .run()?
        .line();
    if is_ancestor(control, &m, at)? || merge_tree(control, at, &m)?.clean() {
        return Ok(None);
    }
    let known = others::list(control, main, at, before)?;
    if let Err(stop) = keys_first(ctx, pr.number, at, &known, &mut Vec::new(), NOT_A_KEY)? {
        return Ok(Some(stop));
    }
    mark("wait-ci:keys")?;
    set_ref(control, REF_HANDING, &head(control)?)?;
    mark("wait-ci:handing")?;
    let prev = read_ref(control, REF_CARRIED)?;
    let step = match both_changed(ctx, at, prev.as_deref(), &m, mark)? {
        Ok(_) => None,
        Err(step) => Some(step),
    };
    if let Some(Step::Done(o)) = &step
        && let ProgramOutcome::Conflict { reason, .. } = o.as_ref()
    {
        // 清單沒變也帶 PR：`at` 可能是別人剛推的那一版，資料檔要跟著記。
        return Ok(Some(Step::done(ProgramOutcome::Conflict {
            reason: reason.clone(),
            pr: Some(PrSaid {
                head: at.to_string(),
                state: CHECKING.to_string(),
                others: Some(known),
                carried: false,
                updated_at: None,
                ..pr.clone()
            }),
        })));
    }
    // 沒交出去（別種衝突停下、等遠端追上、連不上）：什麼都沒動，記號收掉。
    delete_ref(control, REF_HANDING)?;
    Ok(step)
}

/// 上次交到一半被砍：退回交之前的樣子。做到一半再被砍，重來結果一樣，所以兩個記號最後才刪。
/// `HEAD` 就是派工單那一版＝已經交回、資料檔記好了，不退。
pub(super) fn undo_half(ctx: &Ctx, pr: &PrSaid, mark: Mark) -> Result<(), String> {
    let control = &ctx.ws.control;
    let now = head(control)?;
    let to = match read_ref(control, REF_HANDING)? {
        Some(from) if now != pr.head && is_ancestor(control, &from, &now)? => from,
        _ => now.clone(),
    };
    if to != now || read_ref(control, REF_MERGING)?.is_some() {
        let tree = tree_of(control, &to)?;
        put_back(control, &ctx.ws.ai, &tree)?;
        mark("wait-ci:undo-ai")?;
        set_ref(control, REF_AI_HEAD, &to)?;
        mark("wait-ci:undo-ai-head")?;
        set_ref(control, REF_AI_TREE, &tree)?;
        mark("wait-ci:undo-ai-tree")?;
        Git::local(control)
            .args(["reset", "-q", "--hard", &to])
            .run()?;
        mark("wait-ci:undo-head")?;
        delete_ref(control, REF_MERGING)?;
        mark("wait-ci:undo-merging")?;
    }
    delete_ref(control, REF_HANDING)
}
