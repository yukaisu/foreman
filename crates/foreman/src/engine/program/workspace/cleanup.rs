//! `cleanup`：工作收尾那一格。刪掉 AI 那份、控制程式那份與這件工作改名留著的舊份；還有沒推上去的提交就停下不刪。
//! 已經合併、GitHub 上的工作分支還停在推上去的那一版或合併的那一版才刪 GitHub 上的。產出資料夾不刪。
//!
//! 順序（改之前先讀；每一步之後 `mark`，被砍掉重來照控制程式那份裡的東西認做到哪）：
//! 1. 控制程式那份不在 → 跳到第 4 步（上次刪到一半、或從來沒開過；AI 那份可能還在，照刪）。
//! 2. 分支開過（`refs/foreman/base` 在）而且 HEAD 不是它（多了提交）：推上去了嗎？GitHub 上同名分支就是 HEAD，
//!    或合併過了（`workspace::merged_with`：PR 記著已合併，HEAD 就是合併的那一版或在它的歷史裡——你按〔合併〕時
//!    PR 上有人多推過，合的是那一版）。都不是（含沒有遠端、連不上）→ 沒做完，原因寫分支、幾個提交、資料夾在哪。
//!    只看控制程式那份：取回後它只有提交、沒有沒存的改動；AI 那份裡沒取回的（寫交接時多留的檔）不算，照刪。
//! 3. 合併過了、GitHub 上的分支還在而且停在 HEAD 或合併的那一版 → 刪掉（`--force-with-lease` 用它那時指的那一顆，
//!    上面換了別的就不刪）；失敗再查一次，已經不在算刪好了（上次其實刪掉、只是回應沒收到）；還在而且還是那一顆 → 沒做完，本機兩份先不刪。
//! 4. 其餘交給 `workspace::remove_copies`：AI 那份 → 它旁邊這件工作的 `.new-`、`.kept-`、`.drop-` → 控制程式那份與它旁邊的
//!    → 歸屬記號（最後才刪：巡查派這一格時不叫 `prepare_work`，見 `watch.rs`）→ 暫存處。不碰 `.old-*`（資料檔重建時搬開的別件工作）。
//!
//! 本機的工作分支只在控制程式那份裡，刪那份就刪掉了，不碰你的 repo。

use super::super::Mark;
use super::super::message::{ProgramOrder, ProgramOutcome};
use super::{Merged, broken, merged_with, need};
use crate::workspace::git::{Git, clear_locks};
use crate::workspace::{self, Places, REF_BASE, branch, git_dir, head, read_ref};
use std::collections::BTreeMap;
use std::path::Path;

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ws = match need(order) {
        Ok(ws) => ws,
        Err(o) => return Ok(o),
    };
    let control = &ws.control;
    if git_dir(control).is_dir() {
        clear_locks(&git_dir(control))?;
        if let Some(base) = read_ref(control, REF_BASE)? {
            let now = head(control)?;
            let name = branch(control)?;
            let merged = match merged_with(control, ws.pr.as_ref(), &now, name.as_deref()) {
                Ok(m) => m,
                Err(e) => {
                    return Ok(broken(format!(
                        "查不到 GitHub 上的分支：{e}。資料夾 {} 先不刪；連得上之後跑 foreman job retry {}",
                        control.display(),
                        order.job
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
                Ok(Some(t)) if merged.yes() && ws.pr.as_ref().is_some_and(|p| p.head == *t) => {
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
                    "查不到 GitHub 上的分支：{e}。資料夾 {} 先不刪；連得上之後跑 foreman job retry {}",
                    control.display(),
                    order.job
                )));
            }
            if now != base && !merged && !pushed {
                let at = there.as_ref().ok().cloned().flatten();
                let n = unpushed(control, &base, at.as_deref())?;
                let mut why = not_pushed(order, &ws.project.remote, name.as_deref(), n, &there);
                if let Some(m) = missing {
                    why = format!("{why}（PR 記著已合併，{m}）");
                }
                return Ok(broken(why));
            }
            mark("cleanup:checked")?;
            if let (true, Some(b), Some(at)) = (merged, &name, &lease)
                && let Err(why) = delete_remote(control, b, at)
            {
                return Ok(broken(format!(
                    "GitHub 上的分支 {b} 刪不掉：{why}。本機的資料夾 {} 先不刪；處理完之後跑 foreman job retry {}",
                    control.display(),
                    order.job
                )));
            }
            mark("cleanup:remote")?;
        }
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
            "分支 {b} 還有 {n} 個提交沒推上去{why}，資料夾在 {control}，先不刪；推上去之後跑 foreman job retry {}",
            order.job
        ),
        None => format!(
            "還有 {n} 個提交不在你的 repo 裡（分支 {b}）{why}，資料夾在 {control}，先不刪；把它併進你的 repo 或推過去之後跑 foreman job retry {}",
            order.job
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
