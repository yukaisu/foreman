//! 等檢查那格看到 PR 裡有沒審過的別人的提交（`others.rs` 的 `seen`）：收進控制程式那份，交回「不過」，
//! 照步驟表退回實作，重走檢查與審程式。只有 `github::takes_in` 說會收的表才走（派工單的 `take_in`）。
//!
//! 順序（改之前先讀）：
//! 1. PR 那一版這份還沒有 → 抓；抓了還沒有 → 等一輪。
//! 2. 算清單，都審過 → 沒事，照舊看檢查。
//! 3. 遠端分支已經比這一版新 → 等一輪，讓 GitHub 追上。
//! 4. `refuse` 說收不進來、金鑰查到或沒查完 → 不收，把原因交回：檢查綠了照走到合併，那格停下講同一個原因；紅了在等檢查停下。
//!    金鑰要在對齊之前查：進了控制程式那份再從 PR 拿掉，兩邊就對不上。
//! 5. 還不在控制程式那份的歷史裡 → 記 `REF_HANDING`、對齊過去。已經在裡面（解衝突帶進來的、上次收到一半的）→ 不動。
//! 6. 記 `REF_TAKEN`（之前記的那個被你從 PR 拿掉了就不改）；AI 那份沒跟上就換成一樣的：先記好同步到哪與 `placing`、後換檔（原因見 `merge.rs` 的 `point_head`），換完刪 `placing`。
//! 7. 交回「不過」，帶 PR 與清單。不等 GitHub 的檢查。
//!
//! 被砍重來：第 5 步之後、資料檔還是舊的一版 → `wait_conflict::undo_half` 照 `REF_HANDING` 退回，從頭收；
//! 資料檔已經是新的一版 → 不退，但 `refs/foreman/collected` 不含它，還是算沒審過，第 6 步補好照樣交回。
//! 拿掉任一種，`tests/github_crash.rs` 的 `crash_while_taking_in_is_still_reviewed` 會紅。

use super::super::Mark;
use super::super::message::{PrSaid, ProgramOutcome};
use super::super::run_checks::git_path;
use super::super::workspace::collect::judging_files;
use super::merge::{can_point, keys_why, point_head, remote_ahead};
use super::push::taken_out;
use super::wait_conflict::note_handing;
use super::{CHECKING, Ctx, Step, fetch_branch, have, others};
use crate::store::OtherCommit;
use crate::workspace::{
    REF_AI_HEAD, REF_AI_TREE, REF_CARRIED, REF_HANDING, REF_MERGING, REF_PLACING, REF_TAKEN,
    branch, changed_paths_at, delete_ref, head, parents, put_back, read_ref, set_ref, swap_refs,
    tree_of,
};
use std::path::Path;

/// 停在合併那格時怎麼往下走：只有那格認得你自己合掉的。
pub(super) const WAY_AT_MERGE: &str = "不要這幾個提交，就從 PR 拿掉再按〔放行重跑〕；要留，就自己看過、到 GitHub 上合，再按〔放行重跑〕，程式會記成已合併。";

/// 停在等檢查那格時怎麼往下走。這時就合掉的話，那格會說「已經在 GitHub 上被合併，要再改請另開一件」，記不成已合併。
pub(super) const WAY_AT_WAIT: &str = "不要這幾個提交，就從 PR 拿掉再按〔放行重跑〕；要留，就在 GitHub 上先處理好（先不要合），再按〔放行重跑〕，走到合併那一步再自己合。不要按〔送回去修〕：AI 改不到這幾個提交。";

/// 同上，查到金鑰、你看過其實不是的時候（怎麼拿掉，`merge.rs` 的 `say_keys` 已經寫了）。
const NOT_A_KEY: &str = "看過確定不是金鑰，就在 GitHub 上先處理好（先不要合），再按〔放行重跑〕，走到合併那一步再自己合。不要按〔送回去修〕：AI 改不到這幾個提交。";

/// 收別人的提交收得怎樣。
pub(super) enum Taken {
    /// 沒有還沒審過的。
    Nothing,
    /// 收不進來：為什麼、怎麼往下走。檢查紅了停下時照印，不含金鑰的值。
    Refused(String),
    /// 收好了（不過，退回實作），或這一輪先等、先重試。
    Step(Step),
}

/// 等檢查那格叫：`at` 是 PR 現在那一版，`before` 是資料檔記的別人的提交。
pub(super) fn take_in(
    ctx: &Ctx,
    pr: &PrSaid,
    at: &str,
    before: &[OtherCommit],
    mark: Mark,
) -> Result<Taken, String> {
    let control = &ctx.ws.control;
    if !have(control, at)?
        && let Some(b) = branch(control)?
        && let Err(step) = fetch_branch(control, &b)
    {
        return Ok(Taken::Step(step));
    }
    if !have(control, at)? {
        return Ok(Taken::Step(Step::Wait));
    }
    let main = &ctx.ws.project.branch;
    let known = match others::fetch_then_list(control, main, at, before, true) {
        Ok(k) => k,
        Err(step) => return Ok(Taken::Step(step)),
    };
    let unseen: Vec<OtherCommit> = known.iter().filter(|c| !c.seen).cloned().collect();
    if unseen.is_empty() {
        return Ok(Taken::Nothing);
    }
    if let Some(step) = remote_ahead(control, at)? {
        return Ok(Taken::Step(step));
    }
    if let Some(why) = refuse(ctx, at)? {
        return Ok(Taken::Refused(format!("{why}{WAY_AT_WAIT}")));
    }
    if let Err(stop) = keys_why(ctx, at, &unseen, &mut Vec::new(), NOT_A_KEY)? {
        let way = if stop.found { "" } else { WAY_AT_WAIT };
        return Ok(Taken::Refused(format!("{}{way}", stop.why)));
    }
    mark("take-in:keys")?;
    if !others::in_ours(control, at)? {
        note_handing(control)?;
        mark("take-in:handing")?;
        let prev = read_ref(control, REF_CARRIED)?;
        if let Some(stop) = point_head(control, at, prev.as_deref(), at, None, Some(at), mark)? {
            delete_ref(control, REF_HANDING)?;
            return Ok(Taken::Step(stop));
        }
        mark("take-in:pointed")?;
    }
    // 之前收過、你從 PR 拿掉的那個還在這一份裡：記號留著它，不改成 `at`，推分支那格才停得下來。
    if taken_out(control, &head(control)?, Some(at))?.is_none() {
        set_ref(control, REF_TAKEN, at)?;
    }
    // AI 那份沒跟上的話，取回會說沒做完（`workspace/collect.rs` 第 3 步）。
    let now = head(control)?;
    let tree = tree_of(control, &now)?;
    if read_ref(control, REF_AI_HEAD)?.as_deref() != Some(now.as_str())
        || read_ref(control, REF_AI_TREE)?.as_deref() != Some(tree.as_str())
        || read_ref(control, REF_PLACING)?.is_some()
    {
        swap_refs(
            control,
            &[
                (REF_PLACING, &now),
                (REF_AI_HEAD, &now),
                (REF_AI_TREE, &tree),
            ],
            &[REF_MERGING],
        )?;
        mark("take-in:refs")?;
        put_back(control, &ctx.ws.ai, &tree)?;
        mark("take-in:ai")?;
        delete_ref(control, REF_PLACING)?;
    }
    mark("take-in:synced")?;
    Ok(Taken::Step(Step::done(ProgramOutcome::Failed {
        reason: say(control, &unseen)?,
        pr: Some(PrSaid {
            head: at.to_string(),
            state: CHECKING.to_string(),
            others: Some(known),
            carried: false,
            updated_at: None,
            ..pr.clone()
        }),
    })))
}

/// 原因最多列幾個檔。
const LISTED: usize = 20;

/// 交回的原因：寫程式的 AI 看，次數用完時卡片也照印。不放提交標題：外面來的字不當指示給 AI。
fn say(control: &Path, unseen: &[OtherCommit]) -> Result<String, String> {
    let mut files: Vec<&str> = Vec::new();
    let (mut merges, mut cut) = (0, false);
    for c in unseen {
        cut |= c.cut;
        if parents(control, &c.sha)?.len() > 1 {
            merges += 1;
        }
        for f in &c.files {
            if !files.contains(&f.as_str()) {
                files.push(f);
            }
        }
    }
    let mut text = format!(
        "PR 上多了 {} 個不是這件工作推的提交，已經收進來。",
        unseen.len()
    );
    if !files.is_empty() {
        let more = match cut || files.len() > LISTED {
            true => "，還有沒列出的",
            false => "",
        };
        files.truncate(LISTED);
        text.push_str(&format!("改到：{}{more}。", files.join("、")));
    }
    if merges > 0 {
        text.push_str(&format!("其中 {merges} 個是合併提交。"));
    }
    text.push_str(
        "看一遍：有問題就改好，沒問題不用改、照常交。它們做了計畫沒有的事不要拿掉，會交給審的人看",
    );
    Ok(text)
}

/// 收不進來的原因；怎麼往下走由叫的一方接，收得進來是 `None`。等檢查（收、解衝突）與合併兩格問同一支：
/// 答案不一樣的話，會一格退回、一格不收，來回繞。
pub(super) fn refuse(ctx: &Ctx, at: &str) -> Result<Option<String>, String> {
    let control = &ctx.ws.control;
    if !others::in_ours(control, at)?
        && !can_point(control, at, read_ref(control, REF_CARRIED)?.as_deref())?
    {
        return Ok(Some(
            "PR 的分支被改寫過，跟 foreman 推的對不上，收不進來重審。".to_string(),
        ));
    }
    if ctx.ws.no_judging {
        // 從跟主分支分岔的地方比：主分支併進來的 `.github/` 不算。
        let p = &ctx.ws.project;
        let paths = changed_paths_at(control, &p.branch, at)?;
        let script = p.checks.as_deref().map(git_path);
        let (ci, script) = judging_files(&paths, script.as_deref());
        if !ci.is_empty() || !script.is_empty() {
            return Ok(Some(
                "別人推的提交改到小修不能改的檔（.github/ 或檢查腳本），收不進來重審。".to_string(),
            ));
        }
    }
    Ok(None)
}
