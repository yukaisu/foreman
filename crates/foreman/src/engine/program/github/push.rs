//! `push-branch`：把控制程式那份的工作分支推上遠端同名分支。只往前推、不強推。
//!
//! 每一輪（回錯時整輪重來，見 `mod.rs`）：
//! 1. 控制程式那份要切在 `foreman/` 開頭的工作分支上，不然停下（沒有開分支那格的表會把主分支推上去）。
//! 2. 查遠端同名分支（`ls-remote`）：不在、或是 HEAD 的祖先 → `git push origin HEAD:refs/heads/<分支>`（不帶 `--force`）；
//!    就是 HEAD → 過（上次推完才被砍）。
//! 3. 遠端那顆不在控制程式那份的歷史裡（別人往這條分支推過）→ 停下說明，不蓋掉。
//!    會收別人提交的表（派工單的 `take_in`）先抓下來比：那顆是 HEAD 的後代（這一輪 AI 沒改東西）→ 過、不推，等檢查那格會收；
//!    真的分岔才停。
//!    收進來過的（`refs/foreman/taken`）在 HEAD 的歷史裡、卻不在遠端那顆的歷史裡＝你從 PR 拿掉了 → 停下，不推回去，附一行照貼的指令。
//!    不分表：收過之後換回不收的表、不收的表解衝突或併主分支時帶進來的也算。
//!    比記號不比清單：提交不在 PR 之後，清單重算就沒有它。排在壓成一顆之前：壓過就認不出來。
//!
//! 4. 推之前把這件工作「還沒推上 GitHub」的自己的提交壓成一顆（`squash_unpushed`，見下面）。
//! 5. 推之前交給送出前的關口（`outbound::push`）查金鑰、家目錄路徑、email，查過才推：查到的全在 AI 這一輪的改動裡
//!    → 不過（照步驟表退回實作）；有在標題、提交說明這類 AI 改不了的地方 → 停下；沒查完（沒給 gitleaks、gitleaks 出錯）→ 停下。
//!
//!    推之前同一支另查 `.github/`：改到、還沒推過、又不是使用者看過的那份（`OrderGithub::looked`）→ 停下，寫能按什麼。
//!
//! 推的是控制程式那份的 HEAD（取回時存的那顆），不在 AI 那份下 git 指令。
//! 已經有 PR、還沒合併的，過的時候交回那張 PR 現在是這一版：等開 PR 那格才記的話，那格退回時題目會把舊的說成最後推的。
//!
//! 壓成一顆（`squash_unpushed`）：不壓的話，AI 某一輪寫進金鑰、下一輪刪掉，寫進去的那顆還在歷史裡，一推就跟著上去。
//! - 範圍＝`HEAD` 不在遠端同名分支、主分支、`refs/foreman/base` 裡的提交（送出前的關口查的那段不看 `refs/foreman/base`：這裡少算只是不壓，每個提交照樣會查）；≥ 2 顆、
//!   而且裡面沒有 `refs/foreman/carried` 那顆（合併那格自己併的，合併那格靠它的編號認版本）才壓。
//! - 壓出來的 S：內容＝HEAD 的；第一個上一個＝遠端同名分支那顆（沒有就 `base`）；範圍裡有兩個上一個的提交（衝突解完那顆）時，
//!   另加它們在範圍外的上一個（主分支那顆）裡最新的那個，已經在第一個上一個歷史裡的不加；認不出哪個最新就不壓。
//!   說明＝工作標題＋「壓成一顆」＋原本每顆說明的第二行起（含「併進主分支」）。作者照你的 repo 設的姓名信箱（`Cmd::signed_as`，跟取回存的一樣）。
//! - 順序：記 `refs/foreman/squash-from`＝舊 HEAD → 分支換到 S（比對舊值）→ `ai-head` 原本是舊 HEAD 就換成 S
//!   （內容相同，`ai-tree` 不動；不換的話下次取回會說控制程式那份往前走過），`collected` 同樣換 → 刪 `squash-from`，每步之間 `mark`。
//!   中途停下留著 `squash-from`，推分支與取回開始前都先收拾（`settle_squash`），三種情況：分支還沒換 → 刪記號、照常壓；
//!   分支換了 → 補 `ai-head` 與 `collected`（補過、之後又往上存了的只差刪記號）、刪記號；說不出發生什麼 → 停下。
//! - 放棄收尾不壓（`workspace/tidy.rs`）：它把 AI 的舊份接成第二個上一個，這裡的規則會把它當成主分支的提交。

use super::super::Mark;
use super::super::message::{PrSaid, ProgramOrder, ProgramOutcome};
use super::{
    CHECKING, MERGED, Step, broken, failed, have, is_ancestor, need, passed, retrying, short,
};
use crate::engine::program::workspace::branch::PREFIX;
use crate::engine::program::workspace::{ci, no_control, ready};
use crate::outbound::diff::commits;
use crate::outbound::{self, Ci, Sent};
use crate::workspace::git::Git;
use crate::workspace::{
    REF_AI_HEAD, REF_BASE, REF_CARRIED, REF_COLLECTED, REF_TAKEN, branch, delete_ref, git_dir,
    head, parents, read_ref, set_ref, tree_of,
};
use std::path::Path;

/// 推完交回的那張 PR：已經有 PR，就換成剛推的那一版、狀態寫檢查中；沒有 PR、已經合併的是 `None`。
/// 推上去的那一刻就記，之後開 PR 那格不過退回時才不會還說舊的那版是最後推的。
/// 已經合併的不動：那張 PR 不會再有新的一版，寫成檢查中就改不回來。
fn pr_at(pr: Option<&PrSaid>, now: &str) -> Option<PrSaid> {
    let open = pr.filter(|pr| pr.state != MERGED)?;
    Some(PrSaid {
        head: now.to_string(),
        state: CHECKING.to_string(),
        updated_at: None,
        carried: false,
        others: None,
        latest: false,
        local_only: false,
        resolved: None,
        only_you: None,
        ..open.clone()
    })
}

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ctx = match need(order) {
        Ok(c) => c,
        Err(o) => return Ok(o),
    };
    let control = &ctx.ws.control;
    if !git_dir(control).is_dir() {
        return Ok(no_control(control, "推分支"));
    }
    if let Some(why) = ready(ctx.ws)? {
        return Ok(broken(why));
    }
    let Some(b) = work_branch(control)? else {
        return Ok(broken(
            "控制程式那份沒有切在工作分支上：步驟表在推分支之前要有開分支那格（open-branch），不然會推到主分支",
        ));
    };
    let told = |now: &str| pr_at(ctx.gh_order.pr.as_ref(), now);
    retrying(&ctx, "推分支", mark, |mark| {
        // 每輪重讀：前一輪可能已經壓成一顆。
        let now = head(control)?;
        let there = match remote_head(control, &b) {
            Ok(t) => t,
            Err(e) => return Ok(Step::Flaky(e)),
        };
        match there {
            Some(t) if t == now => return Ok(Step::done(passed(told(&now)))),
            Some(t) if !(have(control, &t)? && is_ancestor(control, &t, &now)?) => {
                if ctx.ws.take_in {
                    // 會收的表：這輪 AI 沒改東西的話，那幾個等檢查那格會收，不用在這裡停。
                    if let Err(step) = super::fetch_branch(control, &b) {
                        return Ok(step);
                    }
                    if !have(control, &t)? {
                        // 查完遠端到抓之間又換了一顆：下一輪再看。
                        return Ok(Step::Wait);
                    }
                    if is_ancestor(control, &now, &t)? {
                        return Ok(Step::done(passed(None)));
                    }
                    return Ok(Step::done(broken(format!(
                        "PR 上有別人推的提交（{}），跟這件自己的改動分岔了，先不蓋掉。把別人的那幾個從 PR 拿掉再按〔放行重跑〕（要留就先存到別的分支），或按〔放棄〕另開一件",
                        short(&t)
                    ))));
                }
                return Ok(Step::done(broken(format!(
                    "遠端分支 {b} 上有不是控制程式推的提交（{}），先不蓋掉；確定不要那顆的話自己在 GitHub 上處理掉再按重試",
                    short(&t)
                ))));
            }
            _ => {}
        }
        // 收進來過、後來從 PR 拿掉的：不默默推回去（檔頭第 3 點）。
        if let Some(taken) = taken_out(control, &now, there.as_deref())? {
            return Ok(Step::done(broken(format!(
                "別人推的提交已經收進來，卻從 PR 拿掉了，先不推回去。不要那段：先按〔送回去修〕寫一句要拿掉什麼，AI 改完會再停在這裡，這時貼下面那行、按〔放行重跑〕。要留：現在就貼下面那行、按〔放行重跑〕。\ngit -C {} push origin {taken}:refs/heads/{b}",
                crate::cmd_job::shell_word(&control.to_string_lossy())
            ))));
        }
        mark("push:checked")?;
        let there = there.filter(|t| have(control, t).unwrap_or(false));
        let now = squash_unpushed(
            control,
            Path::new(&ctx.ws.project.path),
            &ctx.ws.title,
            there.as_deref(),
            &ctx.ws.project.branch,
            mark,
        )?;
        let p = outbound::Push {
            control,
            repo: Path::new(&ctx.ws.project.path),
            tip: &now,
            branch: &b,
            there: there.as_deref(),
            main: &ctx.ws.project.branch,
            ci: Ci::Own {
                looked: &ctx.gh_order.looked,
                pushed: there.as_deref(),
            },
        };
        match outbound::push(ctx.outbound, &p)? {
            Sent::Pushed => {}
            Sent::CiUnseen(files) => {
                let why = ci::say_unseen(&files, ctx.gh_order.asks_ci, order.job);
                return Ok(Step::done(broken(why)));
            }
            Sent::Hit(found) if found.iter().any(|f| !f.fixable) => {
                return Ok(Step::done(broken(outbound::say_stuck(&found))));
            }
            Sent::Hit(found) => return Ok(Step::done(failed(outbound::say_fix(&found)))),
            Sent::Error(why) | Sent::Timeout(why) => {
                return Ok(Step::done(broken(format!(
                    "推之前查金鑰沒做完，不推：{why}"
                ))));
            }
            Sent::Flaky(why) => return Ok(Step::Flaky(why)),
        }
        mark("push:pushed")?;
        Ok(Step::done(passed(told(&now))))
    })
}

/// 收進來過、`now` 的歷史裡有、遠端那顆（`there`）的歷史裡卻沒有＝你從 PR 拿掉了：推上去等於放回 GitHub。回是哪一顆。
/// 遠端沒有這條分支時分不出來（合併後會自動刪），不算。推分支與放棄收尾（`workspace/tidy.rs`）共用；
/// 不看派工單的 `take_in`：記號只有收過才有，換回不收的表也要停；放棄收尾的那欄固定是假。
pub(crate) fn taken_out(
    control: &Path,
    now: &str,
    there: Option<&str>,
) -> Result<Option<String>, String> {
    let (Some(there), Some(taken)) = (there, read_ref(control, REF_TAKEN)?) else {
        return Ok(None);
    };
    let out = is_ancestor(control, &taken, now)? && !is_ancestor(control, &taken, there)?;
    Ok(out.then_some(taken))
}

/// 控制程式那份現在切的工作分支；切在別條（主分支、測試自己開的）或沒切在分支上回 `None`。
/// 推之前都要先認：照現在的分支名推，切在主分支上就會推進 GitHub 的主分支。推分支與合併（`merge.rs`）兩格共用。
pub(super) fn work_branch(control: &Path) -> Result<Option<String>, String> {
    Ok(branch(control)?.filter(|b| b.starts_with(PREFIX)))
}

/// 壓到一半的記號：壓之前的 HEAD（見檔頭）。
pub const REF_SQUASH_FROM: &str = "refs/foreman/squash-from";

/// 還沒推的自己的提交壓成一顆（見檔頭）；回壓完（或不用壓）的 HEAD。`there` 是遠端同名分支那顆（控制程式那份有的才給），`repo` 是使用者的 repo。
pub fn squash_unpushed(
    control: &Path,
    repo: &Path,
    title: &str,
    there: Option<&str>,
    main: &str,
    mark: Mark,
) -> Result<String, String> {
    match settle_squash(control, mark)? {
        Settled::Finished => return head(control),
        Settled::Unclear(why) => return Err(why),
        Settled::Clear => {}
    }
    let now = head(control)?;
    let base = read_ref(control, REF_BASE)?;
    let mut not = vec![format!("refs/remotes/origin/{main}")];
    not.extend(base.clone());
    not.extend(there.map(str::to_string));
    let range = commits(control, &now, &not)?;
    if range.len() < 2 {
        delete_ref(control, REF_SQUASH_FROM)?;
        return Ok(now);
    }
    if let Some(c) = read_ref(control, REF_CARRIED)?
        && range.contains(&c)
    {
        delete_ref(control, REF_SQUASH_FROM)?;
        return Ok(now);
    }
    let Some(first) = there.map(str::to_string).or(base) else {
        return Ok(now);
    };
    // 範圍裡兩個上一個的提交：它們在範圍外的上一個（主分支那顆）。
    let mut outside: Vec<String> = Vec::new();
    for c in &range {
        let ps = parents(control, c)?;
        if ps.len() >= 2 {
            for p in ps {
                if !range.contains(&p) && !outside.contains(&p) {
                    outside.push(p);
                }
            }
        }
    }
    let mut keep: Vec<String> = Vec::new();
    for o in &outside {
        if is_ancestor(control, o, &first)? {
            continue;
        }
        let mut newest = true;
        for other in &outside {
            if other != o && is_ancestor(control, o, other)? {
                newest = false;
            }
        }
        if newest {
            keep.push(o.clone());
        }
    }
    if keep.len() > 1 {
        // 認不出哪個最新（主分支不是一直線往前走）：不壓，照原樣推。
        return Ok(now);
    }
    let mut message = format!(
        "{}\n\n壓成一顆（原本 {} 顆）：\n",
        title.trim(),
        range.len()
    );
    for c in range.iter().rev() {
        let body = Git::local(control)
            .args(["log", "-1", "--format=%B", c])
            .run()?
            .stdout;
        for line in String::from_utf8_lossy(&body).lines().skip(1) {
            if !line.trim().is_empty() {
                message.push_str(line.trim_end());
                message.push('\n');
            }
        }
    }
    let tree = tree_of(control, &now)?;
    let mut cmd = Git::local(control).args(["commit-tree", &tree, "-p", &first]);
    for k in &keep {
        cmd = cmd.args(["-p", k]);
    }
    let squashed = cmd
        .args(["-F", "-"])
        .signed_as(repo)
        .input(message.into_bytes())
        .run()?
        .line();
    set_ref(control, REF_SQUASH_FROM, &now)?;
    mark("push:squash-from")?;
    Git::local(control)
        .args([
            "update-ref",
            "-m",
            "foreman squash",
            "HEAD",
            &squashed,
            &now,
        ])
        .run()?;
    mark("push:squashed")?;
    finish(control, &now, &squashed, mark)?;
    Ok(squashed)
}

/// 收拾的結果。被砍與 git 出錯走 `Err`，跟其他步驟一樣處理（被砍由控制程式重派，git 出錯停成沒做完）；
/// 說不出發生什麼才是 `Unclear`，由呼叫的那格停在那句說明。
pub(crate) enum Settled {
    /// 沒有記號，或收掉了：照常壓。
    Clear,
    /// 剛補完：分支已經是壓出來那顆。
    Finished,
    /// 說不出發生什麼：停下，附原因。
    Unclear(String),
}

/// 上次壓成一顆停在一半留下的 `squash-from`：補完或收掉（回什麼見 `Settled`）。
/// 推分支壓之前叫；取回開始前也叫：停在一半之後按〔送回去修〕，先到的是取回，那時不收，取回會說 AI 那份沒跟上、
/// 推分支會說內容不一樣，每次重試都一樣。
/// - 分支還沒換（舊 HEAD 在現在的歷史裡，含就是它；之後取回可能又往上存了）→ 什麼都沒動到，刪記號。先判這條：
///   換版前卡住、之後改回原內容的，不會被當成已經壓完。
/// - 分支換到 S 了（內容跟舊 HEAD 一樣）→ 補 `ai-head`、`collected`、刪記號。
/// - 分支換過、之後又往上存了，`ai-head` 也不是舊 HEAD 了（補完那步做了、只差刪記號）→ 刪記號。
/// - 其他（分支換了、`ai-head` 還是舊 HEAD、內容又不一樣）→ 說不出發生什麼，停下。
pub(crate) fn settle_squash(control: &Path, mark: Mark) -> Result<Settled, String> {
    let Some(from) = read_ref(control, REF_SQUASH_FROM)? else {
        return Ok(Settled::Clear);
    };
    let now = head(control)?;
    if is_ancestor(control, &from, &now)? {
        delete_ref(control, REF_SQUASH_FROM)?;
        return Ok(Settled::Clear);
    }
    if tree_of(control, &from)? == tree_of(control, &now)? {
        finish(control, &from, &now, mark)?;
        return Ok(Settled::Finished);
    }
    if read_ref(control, REF_AI_HEAD)?.as_deref() != Some(from.as_str()) {
        delete_ref(control, REF_SQUASH_FROM)?;
        return Ok(Settled::Clear);
    }
    Ok(Settled::Unclear(format!(
        "壓成一顆做到一半（{REF_SQUASH_FROM}={}），分支換過了、AI 那份記的還是舊的，內容卻不一樣，先不推。看過控制程式那份的分支再決定，或按〔放棄〕另開一件",
        short(&from)
    )))
}

/// 分支已經換到 `to`：`ai-head`、`collected` 原本是 `from` 就換成 `to`，再刪記號。內容一樣，審過的範圍沒有變大；
/// `collected` 不換的話，之後主分支往前走時它不在歷史裡，審過的別人的提交會白白重審（`merge.rs` 的 `point_head`）。
fn finish(control: &Path, from: &str, to: &str, mark: Mark) -> Result<(), String> {
    if read_ref(control, REF_AI_HEAD)?.as_deref() == Some(from) {
        set_ref(control, REF_AI_HEAD, to)?;
    }
    if read_ref(control, REF_COLLECTED)?.as_deref() == Some(from) {
        set_ref(control, REF_COLLECTED, to)?;
    }
    mark("push:squash-ai-head")?;
    delete_ref(control, REF_SQUASH_FROM)
}

/// 遠端上同名分支現在在哪一版；不在回 `Ok(None)`，查不到回錯。
pub(crate) fn remote_head(control: &Path, b: &str) -> Result<Option<String>, String> {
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
