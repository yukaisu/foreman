//! `cleanup`：工作收尾那一格。刪掉 AI 那份、控制程式那份與這件工作改名留著的舊份；還有沒推上去的提交就停下不刪。
//! 已經合併、GitHub 上的工作分支還停在推上去的那一版或合併的那一版才刪 GitHub 上的。產出資料夾不刪。
//!
//! 順序（改之前先讀；每一步之後 `mark`，被砍掉重來照控制程式那份裡的東西認做到哪）：
//! 1. 合併過了沒以現在向 GitHub 查到的為準（`confirmed`），資料檔記的不算：那格紀錄可能是假的或舊的。派工單帶了 GitHub
//!    那段就問（走過合併那格、或紀錄寫已合併的才帶，`watch.rs`）。沒合併 → 停下（`NOT_MERGED`）；問不到、對不出是哪張
//!    → 停下（`MERGE_UNSEEN`）；兩種都什麼都不刪。控制程式那份不在也照問，不然刪掉它再試就變成做完。
//!    問過了、控制程式那份不在 → 跳到第 4 步（上次刪到一半、或從來沒開過；AI 那份可能還在，照刪；GitHub 上的分支不刪）。
//! 2. 分支開過（`refs/foreman/base` 在）而且 HEAD 不是它（多了提交）：推上去了嗎？GitHub 上同名分支就是 HEAD，
//!    或合併過了（`workspace::merged_with`：GitHub 說合併了，HEAD 就是合併的那一版或在它的歷史裡——你按〔合併〕時
//!    PR 上有人多推過，合的是那一版）。都不是（含沒有遠端、連不上）→ 沒做完，原因寫分支、幾個提交、資料夾在哪。
//!    只看控制程式那份：取回後它只有提交、沒有沒存的改動；AI 那份裡沒取回的（寫交接時多留的檔）不算，照刪。
//! 3. 合併過了、GitHub 上的分支還在而且停在 HEAD 或合併的那一版 → 刪掉（`--force-with-lease` 用它那時指的那一顆，
//!    上面換了別的就不刪）；失敗再查一次，已經不在算刪好了（上次其實刪掉、只是回應沒收到）；還在而且還是那一顆 → 沒做完，本機兩份先不刪。
//! 4. 其餘交給 `workspace::remove_copies`：AI 那份 → 它旁邊這件工作的 `.new-`、`.kept-`、`.drop-` → 控制程式那份與它旁邊的
//!    → 歸屬記號（最後才刪：巡查派這一格時不叫 `prepare_work`，見 `watch.rs`）→ 暫存處。不碰 `.old-*`（資料檔重建時搬開的別件工作）。
//!
//! 本機的工作分支只在控制程式那份裡，刪那份就刪掉了，不碰你的 repo。

use super::super::Mark;
use super::super::github::{self, Ctx, Step, retrying};
use super::super::message::{OrderPr, OrderWorkspace, ProgramOrder, ProgramOutcome};
use super::branch::{PREFIX, named_for};
use super::{
    MERGED, Merged, PrNow, PrState, broken, merged_from, merged_own, merged_with, need,
    point_origin, pr_now, rerun_mark,
};
use crate::workspace::git::Git;
use crate::workspace::{self, Places, REF_BASE, branch, git_dir, head, read_ref};
use foreman_core::decide::{MERGE_UNSEEN, MergeDoubt, NOT_MERGED};
use std::collections::BTreeMap;
use std::path::Path;

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ws = match need(order) {
        Ok(ws) => ws,
        Err(o) => return Ok(o),
    };
    let control = &ws.control;
    let here = git_dir(control).is_dir();
    let name = if here {
        if let Some(why) = point_origin(ws) {
            return Ok(broken(why));
        }
        branch(control)?
    } else {
        None
    };
    // 紀錄可能是假的或舊的：要不要當成合併過，以現在向 GitHub 查到的為準；沒合併、問不到在這裡就停。
    let pr = match confirmed(order, ws, here, name.as_deref(), mark)? {
        Confirmed::Go(pr) => pr,
        Confirmed::Stop(doubt, why) => return Ok(unmerged(doubt, why)),
    };
    let base = if here {
        read_ref(control, REF_BASE)?
    } else {
        None
    };
    if here && base.is_none() && ws.github.is_some() {
        // 走過合併那格的一定開過分支。數不出有沒有沒推的，不能當成「沒開過分支」整段跳過、直接刪。
        return Ok(unmerged(
            MergeDoubt::Unseen,
            unseen(
                &format!(
                    "控制程式那份（{}）裡「從哪一版開的分支」那個記號不見了，看不出有沒有還沒推的",
                    control.display()
                ),
                "再試也一樣；要留的先自己拿出來，再按〔保留不清理〕，資料夾與分支都留著（沒有這顆就按〔放棄〕）",
            ),
        ));
    }
    if let Some(base) = base {
        let now = head(control)?;
        let merged = match merged_with(control, pr.as_ref(), &now, name.as_deref()) {
            Ok(m) => m,
            Err(e) => {
                return Ok(broken(format!(
                    "查不到 GitHub 上的分支：{e}。資料夾 {} 先不刪；連得上之後按重試",
                    control.display()
                )));
            }
        };
        // GitHub 上同名分支現在在哪一版：不在是 `Ok(None)`，查不到（連不上、沒切在分支上）是 `Err`。
        let there = match &name {
            Some(b) => on_remote(control, b),
            None => Err("控制程式那份沒有切在分支上".to_string()),
        };
        // 要刪的話 lease 用哪一顆：停在 HEAD，或合併過而且停在合併的那一版。都不是＝沒推上去（或別人推過新的）。
        let lease = match &there {
            Ok(Some(t)) if *t == now => Some(now.clone()),
            Ok(Some(t)) if merged.yes() && pr.as_ref().is_some_and(|p| p.head == *t) => {
                Some(t.clone())
            }
            _ => None,
        };
        let pushed = lease.is_some();
        let missing = match &merged {
            Merged::Unknown(why) => Some(why.clone()),
            _ => None,
        };
        let merged = merged.yes();
        // 合併過的也要查得到 GitHub 上的分支：要不要刪它靠這一查，連不上就停下等你按再試，不留一條沒人管的分支。
        if let (true, true, Err(e)) = (now != base, merged, &there) {
            return Ok(broken(format!(
                "查不到 GitHub 上的分支：{e}。資料夾 {} 先不刪；連得上之後按重試",
                control.display()
            )));
        }
        if now != base && !merged && !pushed {
            let at = there.as_ref().ok().cloned().flatten();
            let n = unpushed(control, &base, at.as_deref())?;
            let mut why = not_pushed(order, &ws.project.remote, name.as_deref(), n, &there);
            if let Some(m) = missing {
                why = format!("{why}（GitHub 上已合併，{m}）");
            }
            return Ok(broken(why));
        }
        mark("cleanup:checked")?;
        if let (true, Some(b), Some(at)) = (merged, &name, &lease)
            && let Err(why) = delete_remote(control, b, at)
        {
            return Ok(broken(format!(
                "GitHub 上的分支 {b} 刪不掉：{why}。本機的資料夾 {} 先不刪；處理完之後按重試",
                control.display()
            )));
        }
        mark("cleanup:remote")?;
    }
    let work = ws.ai.parent().ok_or("AI 那份沒有上層資料夾")?;
    let places = Places::beside_work(work);
    workspace::remove_copies(&places, order.job, ws.staging.as_deref(), mark)?;
    Ok(ProgramOutcome::Passed {
        facts: BTreeMap::new(),
        pr: None,
    })
}

/// 遠端（沒有遠端的專案是你本機的 repo）上同名分支現在在哪一版；不在回 `Ok(None)`，查不到回錯。
fn on_remote(control: &Path, b: &str) -> Result<Option<String>, String> {
    let out = Git::remote(control)
        .args(["ls-remote", "--heads", "origin"])
        .arg(format!("refs/heads/{b}"))
        .output()?;
    if out.code != 0 {
        return Err(format!(
            "git ls-remote 失敗（結束碼 {}）：{}",
            out.code,
            out.stderr.trim()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let want = format!("refs/heads/{b}");
    Ok(text
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .find(|(_, r)| *r == want)
        .map(|(sha, _)| sha.to_string()))
}

/// 還有幾個提交沒推上去：遠端上那一版這裡認得就從它算，不然從分支開始那顆算。
fn unpushed(control: &Path, base: &str, there: Option<&str>) -> Result<u64, String> {
    let count = |from: &str| {
        Git::local(control)
            .args(["rev-list", "--count"])
            .arg(format!("{from}..HEAD"))
            .output()
            .map(|o| {
                (o.code == 0)
                    .then(|| o.line().parse::<u64>().ok())
                    .flatten()
            })
    };
    if let Some(t) = there
        && let Some(n) = count(t)?
    {
        return Ok(n);
    }
    count(base)?.ok_or_else(|| "數不出有幾個提交沒推上去".to_string())
}

/// 停下不刪的原因：分支、幾個提交、資料夾在哪、之後怎麼做。
fn not_pushed(
    order: &ProgramOrder,
    remote: &Option<String>,
    name: Option<&str>,
    n: u64,
    there: &Result<Option<String>, String>,
) -> String {
    let control = order
        .workspace
        .as_ref()
        .map(|w| w.control.display().to_string())
        .unwrap_or_default();
    let b = name.unwrap_or("（沒有切在分支上）");
    let why = match there {
        Err(e) => format!("（查 GitHub 上的分支時失敗：{e}）"),
        Ok(_) => String::new(),
    };
    match remote {
        Some(_) => format!(
            "分支 {b} 還有 {n} 個提交沒推上去{why}，資料夾在 {control}，先不刪；推上去之後按重試"
        ),
        None => format!(
            "還有 {n} 個提交不在你的 repo 裡（分支 {b}）{why}，資料夾在 {control}，先不刪；把它併進你的 repo 或推過去之後按重試"
        ),
    }
}

/// 刪 GitHub 上的分支，只在它還是 `head` 那一版時（lease）。失敗再查一次：已經不在、或已經不是這一版都算不用刪了
/// （上次其實刪掉、只是回應沒收到；別人推過新的就留著）。還在而且還是這一版回錯。
fn delete_remote(control: &Path, b: &str, head: &str) -> Result<(), String> {
    let out = Git::remote(control)
        .args(["push", "-q", "--no-verify"])
        .arg(format!("--force-with-lease=refs/heads/{b}:{head}"))
        .args(["origin", &format!(":refs/heads/{b}")])
        .output()?;
    if out.code == 0 {
        return Ok(());
    }
    match on_remote(control, b) {
        Ok(Some(still)) if still == head => Err(format!(
            "git push 失敗（結束碼 {}）：{}",
            out.code,
            out.stderr.trim()
        )),
        Ok(_) => Ok(()),
        Err(e) => Err(e),
    }
}

/// 要不要當成合併過（`confirmed`）。
enum Confirmed {
    /// 往下走，合併過了沒照這個算（不是資料檔記的那個）。
    Go(Option<OrderPr>),
    /// 停下，什麼都沒刪：是哪一種、原因。
    Stop(MergeDoubt, String),
}

impl Confirmed {
    /// 問不到、對不出來而停下（`unseen`）。
    fn unseen(why: &str, then: &str) -> Confirmed {
        Confirmed::Stop(MergeDoubt::Unseen, unseen(why, then))
    }
}

/// 停下等你，帶著種類：給不給〔跳過〕、放不放得掉都看它（`decide::merge_doubt`）。
fn unmerged(doubt: MergeDoubt, reason: String) -> ProgramOutcome {
    ProgramOutcome::Broken {
        reason,
        doubt: Some(doubt),
    }
}

const KEPT: &str = "分支和資料夾都沒有刪";

/// 問不到、對不出來的原因：以 `MERGE_UNSEEN` 開頭，`then` 是之後怎麼做（原因裡已經寫了就空著）。
pub(crate) fn unseen(why: &str, then: &str) -> String {
    let why = why.trim_end_matches('。');
    let then = if then.is_empty() {
        String::new()
    } else {
        format!("\n{then}。")
    };
    format!("{MERGE_UNSEEN}：{why}。{KEPT}。{then}")
}

/// 紀錄寫了什麼都要問 GitHub（見檔頭第 1 步）。`here` 是控制程式那份在不在，`name` 是它切在哪條分支。
fn confirmed(
    order: &ProgramOrder,
    ws: &OrderWorkspace,
    here: bool,
    name: Option<&str>,
    mark: Mark,
) -> Result<Confirmed, String> {
    let claimed = ws.pr.as_ref().is_some_and(|p| p.state == MERGED);
    if ws.github.is_none() {
        return Ok(match &ws.project.remote {
            _ if !claimed => Confirmed::Go(ws.pr.clone()),
            // 沒有遠端的專案沒有 GitHub 可問：寫已合併的不算數，照沒合併走。
            None => Confirmed::Go(None),
            Some(_) => {
                Confirmed::unseen("這次派工是換版前開的，沒有帶怎麼問 GitHub", "按重試就會問")
            }
        });
    }
    // 不寫 `retry.json`：畫面只認得 GitHub 那四格的動作名。
    let ctx = match github::need(order) {
        Ok(c) => Ctx { dir: None, ..c },
        Err(o) => return Ok(Confirmed::unseen(&reason_of(o), "")),
    };
    let name = name.filter(|b| b.starts_with(PREFIX));
    let mut found = None;
    let out = retrying(&ctx, "問合併了沒", mark, |_| {
        Ok(match ask(&ctx, order.job, here, name, claimed) {
            Ok(c) => {
                found = Some(c);
                Step::done(github::passed(None))
            }
            Err(step) => step,
        })
    })?;
    Ok(found.unwrap_or_else(|| Confirmed::unseen(&reason_of(out), "")))
}

fn reason_of(o: ProgramOutcome) -> String {
    match o {
        ProgramOutcome::Broken { reason, .. }
        | ProgramOutcome::Failed { reason, .. }
        | ProgramOutcome::Conflict { reason, .. } => reason,
        ProgramOutcome::Passed { .. } => "沒有查到結果".to_string(),
    }
}

/// 問一次。`Err` 是連不上、沒登入這類，由 `retrying` 決定再試還是停。
fn ask(
    ctx: &Ctx,
    job: crate::store::JobId,
    here: bool,
    name: Option<&str>,
    claimed: bool,
) -> Result<Confirmed, Step> {
    let (gh, ws) = (&ctx.gh, ctx.ws);
    let main = &ws.project.branch;
    let number = ctx.gh_order.pr.as_ref().map(|p| p.number);
    let seen = match number {
        Some(n) => pr_now(gh, n, main)?,
        None => None,
    };
    // 是這件的才算：號碼跟紀錄一樣不可信。讀不到自己的分支名時照命名規則認。
    let ours = |s: &&PrNow| name.map_or_else(|| named_for(&s.branch, job), |b| b == s.branch);
    let mine = seen.as_ref().filter(ours);
    let merged = match mine {
        Some(s) if matches!(s.state, PrState::Merged) => Some(s.head.clone()),
        // 說還沒合併之前，先照分支名找自己合併過的那張：號碼可能記錯，也可能同一條分支另開一張才合。
        _ => match (name, mine) {
            (Some(b), _) => {
                let at = head(&ws.control).map_err(Step::Flaky)?;
                merged_own(gh, ws, b, &at)?.map(|(_, head)| head)
            }
            // 沒有自己的提交可比：這張還開著時，要另一張合的就是同一版才算。
            (None, Some(s)) => merged_from(gh, &s.branch, main)?
                .into_iter()
                .map(|(_, head)| head)
                .find(|head| !matches!(s.state, PrState::Open) || *head == s.head),
            (None, None) => None,
        },
    };
    // 那份還在、卻沒切在工作分支上：比不出它的提交進去了沒。
    let off = || -> Result<Confirmed, Step> {
        Ok(Confirmed::unseen(
            &rerun_mark::off_branch(&ws.control).map_err(Step::Flaky)?,
            &format!("在那個資料夾切回 {PREFIX} 開頭的那條分支，再按重試"),
        ))
    };
    if let Some(head) = merged {
        if here && name.is_none() {
            return off();
        }
        return Ok(Confirmed::Go(Some(OrderPr {
            state: MERGED.to_string(),
            head,
        })));
    }
    let record = number.map_or("紀錄裡沒有 PR".to_string(), |n| {
        format!("紀錄寫的是 PR #{n}")
    });
    if name.is_none() && mine.is_none() {
        if here {
            return off();
        }
        return Ok(Confirmed::unseen(
            &format!(
                "控制程式那份（{}）不見了，對不出哪張 PR 是這件的（{record}）",
                ws.control.display()
            ),
            "再試也一樣；到 GitHub 看這件的 PR：沒合併的，要合就在那裡合併、不要了就在那裡關掉。處理好再按〔保留不清理〕（沒有這顆就按〔放棄〕）",
        ));
    }
    let (why, then) = not_merged(number, seen.as_ref(), mine, claimed, main);
    Ok(Confirmed::Stop(
        MergeDoubt::NotMerged,
        format!("{NOT_MERGED}：{why}。{KEPT}。\n{then}。"),
    ))
}

/// GitHub 答得很清楚、就是沒合併：（怎麼回事, 之後怎麼做）。
fn not_merged(
    number: Option<i64>,
    seen: Option<&PrNow>,
    mine: Option<&PrNow>,
    claimed: bool,
    main: &str,
) -> (String, String) {
    let n = number.unwrap_or_default();
    let look = |how: &str| format!("到 GitHub 看這張 PR：{how}，再按重試；不要了就按放棄");
    let anew = "按放棄、另開一件；還沒推的改動會推到這件的分支，推不了就留在資料夾裡，找得回來"
        .to_string();
    let record = if claimed {
        format!("紀錄寫 PR #{n} 已經合併，GitHub 上卻")
    } else {
        format!("PR #{n} ")
    };
    match (mine.map(|s| &s.state), seen) {
        (Some(PrState::Closed), _) => (
            format!("{record}關掉了、沒有合併"),
            look("要合就先重新打開、在那裡合併"),
        ),
        (Some(PrState::Elsewhere(base)), _) => (
            format!("PR #{n} 合進的是 {base}，不是登記的主分支 {main}"),
            "登記的主分支改過名的，改回來再按重試；不是的話按放棄、另開一件".to_string(),
        ),
        (Some(PrState::Open | PrState::Merged), _) => {
            (format!("{record}還開著"), look("要合就在那裡合併"))
        }
        (None, Some(other)) => (
            format!("紀錄寫的 PR #{n} 是分支 {} 的，不是這件的", other.branch),
            anew,
        ),
        (None, None) if number.is_some() => (format!("GitHub 上找不到 PR #{n}"), anew),
        (None, None) => ("紀錄裡沒有這件工作的 PR".to_string(), anew),
    }
}
