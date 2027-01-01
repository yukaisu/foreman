//! 等檢查那格碰到跟主分支衝突：GitHub 有衝突就不跑檢查，等不到，所以用合併那格的解法（`merge.rs` 的 `both_changed`）提早交給 AI。
//! 文字衝突 → 帶記號的內容放進 AI 那份、交回「衝突」（步驟表 `on_conflict` 退回實作）；別種衝突 → 停下列檔名。
//! 沒有衝突時不把主分支併進來：檢查照跑，併了只是多跑一輪。
//!
//! 別人推的提交先查金鑰才交（同 `merge.rs` 檔頭第 6 點），清單跟著衝突一起交回：AI 解完它們就進了控制程式那份，之後減不出來。
//! 交回之前控制程式那份會先對齊到 PR 那一版，這中間被砍、重來時一減也是 0 個，所以動手前記下原本在哪（`REF_HANDING`），
//! 重來先退回去再從頭查（`undo_half`）。拿掉它，`tests/github_crash.rs` 等檢查那幾支會紅。
//! 交的時候記 `REF_TAKEN`（最後一個別人的提交，`merge.rs` 的 `point_head`），不分表：推分支那格靠它認出「收進來又被拿掉」。
//! 會收別人提交的表（`take_in.rs`）：收不進來的（`refuse`）先停下、不交。這樣進來的還沒審過，
//! 清單照 `collected` 算得出來，解完那一輪本來就會重審。

use super::super::Mark;
use super::super::message::{PrSaid, ProgramOutcome};
use super::super::workspace::open::fetch_main;
use super::merge::{both_changed, can_point, keys_first, remote_ahead};
use super::push::taken_out;
use super::{CHECKING, Ctx, Step, broken, is_ancestor, others, take_in};
use crate::store::OtherCommit;
use crate::workspace::git::Git;
use crate::workspace::merge_tree::merge_tree;
use crate::workspace::{
    REF_AI_HEAD, REF_AI_TREE, REF_CARRIED, REF_HANDING, REF_HANDING_TAKEN, REF_MERGING,
    REF_PLACING, REF_TAKEN, delete_ref, head, put_back, read_ref, set_ref, swap_refs, tree_of,
};
use std::path::Path;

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
        return Ok(Some(e.into()));
    }
    let m = Git::local(control)
        .args(["rev-parse", "--verify"])
        .arg(format!("refs/remotes/origin/{main}^{{commit}}"))
        .run()?
        .line();
    if is_ancestor(control, &m, at)? || merge_tree(control, at, &m)?.clean() {
        return Ok(None);
    }
    if let Some(step) = remote_ahead(control, at)? {
        return Ok(Some(step));
    }
    // PR 被退回自己這份較早的一版、又衝突：對齊回去會丟掉後面那幾個，AI 也接不上，重試只會停在同一句。
    if others::in_ours(control, at)?
        && !can_point(control, at, read_ref(control, REF_CARRIED)?.as_deref())?
    {
        let n = pr.number;
        let gone = taken_out(control, &head(control)?, Some(at))?.is_some();
        return Ok(Some(Step::done(broken(if gone {
            // 推分支那格會講怎麼選。
            format!(
                "PR #{n} 上別人推的提交收進來之後又被拿掉，剩下的跟主分支衝突。按〔送回去修〕寫一句要不要留那段，AI 改完會停在推分支，再照那裡寫的做"
            )
        } else {
            format!(
                "PR #{n} 被退回較早的一版，又跟主分支衝突。按〔送回去修〕寫一句接下來要怎麼改，AI 會從 foreman 最新的那一版接著做，做完推回 PR"
            )
        }))));
    }
    // 不能收的跟著解衝突進來，之後會停在沒有按鈕能走的那關（小修改到不能改的檔）。
    if ctx.ws.take_in
        && let Some(why) = take_in::refuse(ctx, at)?
    {
        return Ok(Some(Step::done(broken(format!(
            "PR #{} 跟主分支衝突，先不交給 AI 解：{why}{}",
            pr.number,
            take_in::WAY_AT_WAIT
        )))));
    }
    let known = others::list(control, main, at, before, ctx.ws.take_in)?;
    let ways = (NOT_A_KEY, take_in::WAY_AT_WAIT);
    if let Err(stop) = keys_first(ctx, pr.number, at, &known, &mut Vec::new(), ways)? {
        return Ok(Some(stop));
    }
    mark("wait-ci:keys")?;
    note_handing(control)?;
    mark("wait-ci:handing")?;
    let prev = read_ref(control, REF_CARRIED)?;
    let theirs = known.last().map(|c| c.sha.as_str());
    let step = both_changed(ctx, at, prev.as_deref(), &m, theirs, mark)?.err();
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

/// 控制程式那份要對齊到 PR 那一版之前叫：記下原本在哪、原本的 `REF_TAKEN`，做到一半時 `undo_half` 照它們退回。
/// `REF_HANDING` 最後寫：它在，另一個就是這次的。
pub(super) fn note_handing(control: &Path) -> Result<(), String> {
    match read_ref(control, REF_TAKEN)? {
        Some(taken) => set_ref(control, REF_HANDING_TAKEN, &taken)?,
        None => delete_ref(control, REF_HANDING_TAKEN)?,
    }
    set_ref(control, REF_HANDING, &head(control)?)
}

/// 上次交到一半被砍：退回交之前的樣子（`REF_TAKEN` 也是）。做到一半再被砍，重來結果一樣，所以記號最後才刪。
/// `HEAD` 就是派工單那一版＝已經交回、資料檔記好了，不退。不查原本那顆是不是 `HEAD` 的祖先：合併那格併好主分支、還沒推上去時，
/// 別人推的那一版不是從它長出來的，查了就不退，那個提交會從清單上消失。
/// 原本那顆比 `HEAD` 還新就不是交之前記的，不照它換：退只會往回退。
/// 記號一次換完：停在 `ai-tree` 退了、`merging` 還在，取回會說不清 AI 那份有沒有主分支的改動；停在 `HEAD` 還沒退，取回會說沒跟上。
/// `placing` 留到控制程式那份的檔也對齊了才刪，重來才會補做。
pub(super) fn undo_half(ctx: &Ctx, pr: &PrSaid, mark: Mark) -> Result<(), String> {
    undo_handing(&ctx.ws.control, &ctx.ws.ai, &pr.head, mark)
}

/// `undo_half` 本體，只收兩份資料夾與 PR 那一版：編輯器拿走前整理資料夾（`cmd_job/loan.rs`）也叫它。
/// 幾個記號一筆換完（#479）在這裡，不拆開。
pub fn undo_handing(control: &Path, ai: &Path, pr_head: &str, mark: Mark) -> Result<(), String> {
    let now = head(control)?;
    let to = match read_ref(control, REF_HANDING)? {
        Some(from) if now != pr_head && !is_ancestor(control, &now, &from)? => from,
        _ => now.clone(),
    };
    let left = |name| read_ref(control, name).map(|r| r.is_some());
    if to != now || left(REF_MERGING)? || left(REF_PLACING)? {
        let tree = tree_of(control, &to)?;
        set_ref(control, REF_PLACING, &to)?;
        put_back(control, ai, &tree)?;
        mark("wait-ci:undo-ai")?;
        let moved = format!("{to} {now}");
        let mut sets = vec![
            ("HEAD", moved.as_str()),
            (REF_AI_HEAD, &to),
            (REF_AI_TREE, &tree),
        ];
        // 跟分支同一次還原：先還原的話，換檔又失敗時分支還含著新帶進來的，記號卻已經不是它。
        let mut taken = None;
        if read_ref(control, REF_HANDING)?.as_deref() == Some(to.as_str()) {
            taken = read_ref(control, REF_HANDING_TAKEN)?;
        }
        sets.extend(taken.iter().map(|t| (REF_TAKEN, t.as_str())));
        swap_refs(control, &sets, &[REF_MERGING])?;
        mark("wait-ci:undo-refs")?;
        Git::local(control).args(["reset", "-q", "--hard"]).run()?;
        mark("wait-ci:undo-files")?;
        delete_ref(control, REF_PLACING)?;
    }
    delete_ref(control, REF_HANDING)
}
