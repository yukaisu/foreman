//! `tidy-dropped`：放棄的工作的收尾。關掉開著的 PR、把還沒推的改動推到 GitHub 上這件工作的分支（之後找得回）、刪兩份資料夾。
//! 不是步驟表的動作（放棄的工作在資料檔裡已經是取消，不能再走格子）：不在動作清單上，只有巡查的工人層派得到它
//! （`worker/watch.rs` 的 `tidy_round`），步驟表寫這個名字照樣報「沒有這個動作」。
//!
//! 順序（改之前先讀；每一步都先查再做，被砍掉重來不會做出兩份；每一步之後 `mark`）：
//! 0. AI 那份（或它的舊份）變成捷徑：什麼都不動、交 `retry`，捷徑拿掉後自己接著收。
//! 1. 有 PR 就 `gh pr view`，不管資料檔記的是什麼狀態（可能是假的或舊的）：先認是不是這件的（分支名對得上；控制程式那份
//!    不在、讀不到自己的分支名時照命名規則認，`branch::named_for`），不是的不碰。是的 → 開著就 `gh pr close`（不刪分支、不留言），
//!    只有讀不到自己的分支名、紀錄又寫已合併的不關（認不準）；已合併、已關掉照實記；
//!    那張不是已合併的（號碼是別人的、找不到、關掉了）→ 照分支名找自己合併過的那張（`own_merged`），找到就不把分支推回去；
//!    合進的不是登記的主分支 → 當成沒合過、記已關掉（主分支上沒有這件的改動，2b 照樣把改動推回工作分支）；
//!    開 PR 那格可能開好了還沒交結果就被收掉：分支推上去過的，再用分支名查一次開著的來關（`opened_unseen`）。
//!    兩種不查：已經合併的（不會再開一張）、遠端同名分支跟自己的分岔時（是別人的）。
//!    GitHub 回找不到這個 PR 當成沒有要關的，往下走（repo 被刪、換名時 gh 回的字沒驗過，認不出就當連不上、5 分鐘後再試）。`mark("tidy:pr")`。專案的遠端不是 GitHub → 沒有 PR 可關。
//! 2. 分支開過（`refs/foreman/base` 在；記號不見、卻看得出開過分支的 → 卡住，不能當成沒開過直接刪，`lost_base`）：
//!    a. 先記下存之前的 HEAD（`refs/foreman/tidy-from`，已經有就沿用）。舊份（`j<工作>.kept-*`，`renew_ai` 換新 AI 那份時改名留著的）
//!    由舊到新：內容跟它自己的 HEAD 那顆（K0）、`base` 或分支上（`base..HEAD`）某一版一樣就是取回過、不存
//!    （舊份自己的 HEAD 停在它被複製出來那時，取回不會動它）；不一樣存成 K1（上一顆是 K0），再用一個
//!    「內容照 HEAD、兩個上一顆（HEAD、K1）」的提交接進分支——分支最前面的內容不會倒退成舊份的。讀不到 K0 → 上一顆改用 `base`。
//!    AI 那份有沒取回的改動 → 存成一個提交接在 HEAD 後面。每存一個 `mark("tidy:saved")`。重來時認得做過：舊份看
//!    `base..HEAD` 的提交訊息裡有沒有它的名字，AI 那份看快照是不是已經是 HEAD 的內容。
//!    b. PR 已合併、存之前的 HEAD 在合併的那一版的歷史裡、2a 沒存出新提交 → 不用推（GitHub 合併後自動刪掉的分支不推回去）。
//!    分支名不是 `foreman/` 開頭 → 卡住。HEAD 不是 `base`：看遠端同名分支——不在、或是 HEAD 的祖先 → 推（只往前推）；
//!    就是 HEAD、或 HEAD 是它的祖先（同事在 PR 上多推過）→ 不用推；兩邊分岔 → 卡住。
//!    要推的改到 `.github/`、GitHub 上還沒有 → 不推、卡住、資料夾留著（`ci::not_yet_pushed`；所有步驟表都這樣，使用者看過也不推）。
//!    推之前交給送出前的關口（`outbound::push`）：查到金鑰、家目錄路徑、email → 不推、卡住、資料夾留著；
//!    gitleaks 逾時 → 再試；其他沒查完（沒給 gitleaks、被換過、讀不懂）→ 卡住。`mark("tidy:pushed")`。
//!    c. 專案沒有遠端（只登記本機 repo）：不推。控制程式那份的 origin 就是你的 repo，只讀地抓同名分支來比：
//!    HEAD 是它的祖先或就是它 → 照刪；不是 → 卡住，印要留時自己抓的指令。控制程式不寫你的 repo。
//! 3. `workspace::remove_copies`：AI 那份、控制程式那份、`.kept-` 舊份、暫存處、歸屬記號（`cleanup:ai`、`cleanup:control`）。
//! 4. 結果一律交「過」，`facts` 帶 `tidy_state`（`done`／`retry`／`stuck`）、`tidy_detail`（給人看的那句）、
//!    `tidy_pr`（這次看到 PR 已關掉或已合併才有）。連不上、`gh` 沒登入或沒裝 → `retry`（不附刪除指令：沒推的可能還沒推）；
//!    再試也一樣的 → `stuck`，附要留的指令與自己刪的指令。
//!
//! 之後要做「放棄後復原」的線注意：收完資料夾就不在了，接著做得從 GitHub 上的分支重開。

use super::super::Mark;
use super::super::github::push::remote_head;
use super::super::github::{
    Step, fetch_branch, gh_json, gh_ok, have, is_ancestor, is_local, short,
};
use super::super::message::{OrderPr, OrderWorkspace, ProgramOrder, ProgramOutcome};
use super::branch::{PREFIX, named_for};
use super::{CI_DIR, MERGED, PrNow, PrState, ci, merged_own, merged_with, need, pr_now};
use crate::github::gh::{Gh, Mode};
use crate::outbound::{self, Ci, Sent};
use crate::store::{PrEnd, TidyState};
use crate::workspace::git::{Git, clear_locks};
use crate::workspace::{
    self, Places, REF_AI_HEAD, REF_AI_TREE, REF_BASE, REF_BRANCH_DONE, branch, git_dir, head,
    read_ref, set_ref, snapshot, tree_of,
};
use foreman_core::table::Value;
use std::collections::BTreeMap;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 這個動作的名字（不在動作清單上，見檔頭）。
pub const ACTION: &str = "tidy-dropped";
/// 結果 `facts` 的三個鍵（工人層照這三個讀，`watch.rs`）。
pub const STATE: &str = "tidy_state";
pub const DETAIL: &str = "tidy_detail";
pub const PR: &str = "tidy_pr";

/// 連不上、沒登入隔多久再派（巡查設定 `Config::tidy_retry` 的預設）。5 分鐘：登入、網路恢復後不用等太久，
/// 一直壞的時候一小時也只打 12 次。之後新首頁有〔重試〕按鈕、或收尾要趕在別的事之前做完時再縮短。
pub const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);
/// 收尾一次做超過這麼久就收掉、當成連不上（`Config::tidy_limit` 的預設）。30 分鐘：正常幾秒做完，`gh` 卡住才會這麼久。
/// 很大的 repo 推一次要超過幾分鐘、常被這個時限打斷時再放寬。
pub const LIMIT: Duration = Duration::from_secs(30 * 60);

/// 存之前的 HEAD（見檔頭第 2a 步）。
const REF_FROM: &str = "refs/foreman/tidy-from";

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ws = match need(order) {
        Ok(ws) => ws,
        Err(o) => return Ok(o),
    };
    let mut said: Vec<String> = Vec::new();
    // 上次被砍掉留下的鎖檔先清：第 1 步就可能要抓分支。
    let control = &ws.control;
    if git_dir(control).is_dir() {
        clear_locks(&git_dir(control))?;
    }
    // 資料夾是捷徑：不關 PR、不存、不刪，過幾分鐘再看。走到 `snapshot` 才回錯會變成卡住、之後沒有東西重派。
    for dir in std::iter::once(ws.ai.clone()).chain(kept_copies(&ws.ai, order.job)?) {
        if let Err(why) = workspace::own_dir(&dir) {
            let mins = RETRY_AFTER.as_secs() / 60;
            let detail = format!(
                "{why}，什麼都沒動。把捷徑刪掉、原本的搬回來，{mins} 分鐘內自己接著收；找不到原本的，只刪捷徑就好"
            );
            return Ok(outcome(TidyState::Retry, detail, None));
        }
    }
    // 第 1 步：PR。紀錄不直接信：有 GitHub 可問就一律問，查到是這件的才填 `pr`。沒有 GitHub 可問、紀錄卻寫已合併的當成沒合併。
    let claimed = ws.pr.as_ref().is_some_and(|p| p.state == MERGED);
    let mut pr = (ws.pr.clone()).filter(|_| ws.github.is_none() && !claimed);
    let known = ws.github.as_ref().and_then(|g| g.pr.as_ref());
    let mut seen_pr: Option<PrEnd> = None;
    // 這件的分支名；讀不到（控制程式那份不在、沒切在工作分支上）是 `None`。
    let name = if git_dir(control).is_dir() {
        branch(control)?.filter(|b| b.starts_with(PREFIX))
    } else {
        None
    };
    for look in [Look::Known, Look::MergedByName, Look::OpenByName] {
        let number = match look {
            Look::Known => Ok(known.map(|p| p.number)),
            // 號碼可能記錯，也可能同一條分支另開一張才合：說沒合過之前先找。已經合併的不用再找，只是少問一次。
            Look::MergedByName if known.is_some() && seen_pr != Some(PrEnd::Merged) => {
                own_merged(ws, name.as_deref())?
            }
            Look::OpenByName if seen_pr != Some(PrEnd::Merged) => opened_unseen(ws)?,
            Look::MergedByName | Look::OpenByName => Ok(None),
        };
        let number = match number {
            Ok(Some(n)) => n,
            Ok(None) => continue,
            Err(step) => return Ok(retry(step, seen_pr)),
        };
        let gh = match gh_of(ws) {
            Ok(gh) => gh,
            Err(why) => return Ok(stuck(ws, order, why, seen_pr)),
        };
        let main = &ws.project.branch;
        let (seen, head) = match pr_now(&gh, number, main) {
            Ok(None) => (PrSeen::Missing, None),
            Ok(Some(now)) => {
                let ours = (name.as_ref())
                    .map_or_else(|| named_for(&now.branch, order.job), |b| *b == now.branch);
                if ours {
                    // 讀不到自己的分支名、紀錄又跟 GitHub 不合：號碼也可能不對，不關。
                    let unsure = name.is_none() && claimed;
                    let head = now.head.clone();
                    match close_pr(&gh, number, now, unsure) {
                        Ok(seen) => (seen, Some(head)),
                        Err(step) => return Ok(retry(step, seen_pr)),
                    }
                } else {
                    (PrSeen::NotOurs(now.branch), None)
                }
            }
            Err(step) => return Ok(retry(step, seen_pr)),
        };
        // GitHub 說的那一版：後面比 `.github/` 推過哪一版要用，不能用紀錄寫的。
        if let Some(head) = head {
            let end = match seen {
                PrSeen::Merged => PrEnd::Merged,
                _ => PrEnd::Closed,
            };
            pr = Some(OrderPr {
                state: end.as_str().to_string(),
                head,
            });
        }
        match seen {
            PrSeen::Closed(already) => {
                seen_pr = Some(PrEnd::Closed);
                said.push(if already {
                    format!("PR #{number} 已經關掉")
                } else {
                    format!("已關掉 PR #{number}")
                });
            }
            PrSeen::Merged => {
                seen_pr = Some(PrEnd::Merged);
                said.push(format!("PR #{number} 已經合併"));
            }
            PrSeen::Elsewhere(base) => {
                seen_pr = Some(PrEnd::Closed);
                said.push(format!("PR #{number} 合進了 {base}，不是主分支"));
            }
            PrSeen::NotOurs(b) => said.push(format!(
                "PR #{number} 是分支 {b} 的，不是這件的，沒有動"
            )),
            PrSeen::Unsure => said.push(format!(
                "PR #{number} 還開著，但讀不到這件自己的分支名，認不準是不是這件的，沒有關：不要了請自己到 GitHub 關"
            )),
            PrSeen::Missing => {
                said.push(format!("GitHub 上找不到 PR #{number}，沒有關"));
            }
        }
    }
    mark("tidy:pr")?;
    // 第 2 步：分支。
    if git_dir(control).is_dir() {
        let kept = match read_ref(control, REF_BASE)? {
            Some(base) => keep_branch(order, ws, &base, pr.as_ref(), mark)?,
            None if lost_base(ws, order.job)? => Kept::Stuck(
                "控制程式那份裡「從哪一版開的分支」那個記號不見了，看不出有沒有還沒推的，不推，資料夾先不刪。"
                    .to_string(),
            ),
            None => Kept::Fine(Vec::new()),
        };
        match kept {
            Kept::Fine(mut more) => said.append(&mut more),
            Kept::Retry(step) => return Ok(retry(step, seen_pr)),
            // 前面做過什麼、哪張 PR 沒關也要看得到：卡住之後不會再跑一次。
            Kept::Stuck(why) => {
                said.push(why);
                return Ok(stuck(ws, order, said.join("；"), seen_pr));
            }
        }
    }
    // 第 3 步：刪。
    let work = ws.ai.parent().ok_or("AI 那份沒有上層資料夾")?;
    let places = Places::beside_work(work);
    workspace::remove_copies(&places, order.job, ws.staging.as_deref(), mark)?;
    said.push("兩份資料夾已刪".to_string());
    Ok(outcome(TidyState::Done, said.join("；"), seen_pr))
}

/// 關 PR 的結果。
enum PrSeen {
    /// 關掉了；`true` 是本來就關著。
    Closed(bool),
    /// 已經合併。
    Merged,
    /// 合進了別的分支：主分支上沒有這件的改動，分支照沒合過的留。
    Elsewhere(String),
    /// GitHub 上找不到這個 PR。
    Missing,
    /// 是別條分支的 PR（哪一條）：不碰。
    NotOurs(String),
    /// 還開著，但認不準是不是這件的：不碰，請使用者自己看。
    Unsure,
}

/// 三次找 PR：紀錄的號碼、照分支名找合併過的、照分支名找開著的。
#[derive(Clone, Copy)]
enum Look {
    Known,
    MergedByName,
    OpenByName,
}

/// 紀錄的號碼不是這件的時，照分支名找自己合併過的那張：找到就不把分支推回去。比的是存之前的 HEAD（被砍掉重來時 HEAD 可能已經多存了）。
fn own_merged(
    ws: &OrderWorkspace,
    name: Option<&str>,
) -> Result<Result<Option<i64>, Step>, String> {
    let (Some(b), Ok(gh)) = (name, gh_of(ws)) else {
        return Ok(Ok(None));
    };
    let from = match read_ref(&ws.control, REF_FROM)? {
        Some(f) => f,
        None => head(&ws.control)?,
    };
    Ok(merged_own(&gh, ws, b, &from).map(|found| found.map(|(number, _)| number)))
}

/// 資料檔沒記著的、這條分支開著的 PR。只有自己的提交已經推上去才查：沒推過的不會有 PR，不為它多要一次 GitHub 登入；
/// 遠端同名分支跟自己的分岔時是別人的，不關它的 PR（拿掉 tests/drop_tidy.rs 會紅）。
fn opened_unseen(ws: &OrderWorkspace) -> Result<Result<Option<i64>, Step>, String> {
    let control = &ws.control;
    if ws.github.is_none() || !git_dir(control).is_dir() {
        return Ok(Ok(None));
    }
    let base = read_ref(control, REF_BASE)?;
    let now = head(control)?;
    let Some(b) = branch(control)?.filter(|b| b.starts_with(PREFIX)) else {
        return Ok(Ok(None));
    };
    if base.is_none() || base.as_ref() == Some(&now) {
        return Ok(Ok(None));
    }
    let there = match remote_head(control, &b) {
        Ok(Some(t)) => t,
        Ok(None) => return Ok(Ok(None)),
        Err(e) => return Ok(Err(Step::Flaky(e))),
    };
    if !have(control, &there)?
        && let Err(step) = fetch_branch(control, &b)
    {
        return Ok(Err(step));
    }
    let ours = have(control, &there)?
        && (is_ancestor(control, &there, &now)? || is_ancestor(control, &now, &there)?);
    if !ours {
        return Ok(Ok(None));
    }
    // 專案接不上 GitHub 的走不到這裡（派工單沒有那段），其他組不出來的照沒有 PR 走。
    let Ok(gh) = gh_of(ws) else {
        return Ok(Ok(None));
    };
    let args = [
        "pr", "list", "--head", &b, "--state", "open", "--json", "number",
    ];
    Ok(gh_json(gh.call(&args, None)).map(|v| v[0]["number"].as_i64()))
}

/// 第 1 步：是這件的那張，開著就關。`unsure` 是認不準，開著的不關。
fn close_pr(gh: &Gh, number: i64, now: PrNow, unsure: bool) -> Result<PrSeen, Step> {
    Ok(match now.state {
        PrState::Open if unsure => PrSeen::Unsure,
        PrState::Open => {
            gh_ok(gh.call(&["pr", "close", &number.to_string()], None))?;
            PrSeen::Closed(false)
        }
        PrState::Closed => PrSeen::Closed(true),
        PrState::Elsewhere(base) => PrSeen::Elsewhere(base),
        PrState::Merged => PrSeen::Merged,
    })
}

/// 叫 `gh` 的那一個：假 GitHub 時遠端要是本機資料夾（同 `github::need`）。
fn gh_of(ws: &OrderWorkspace) -> Result<Gh, String> {
    let g = ws.github.as_ref().ok_or("派工單沒有 GitHub 那段")?;
    let remote = ws
        .project
        .remote
        .as_deref()
        .ok_or("專案沒有遠端，卻有 PR")?;
    let mode = match &g.fake {
        Some(state) if is_local(remote) => Mode::Fake {
            state: state.clone(),
            remote: remote.strip_prefix("file://").unwrap_or(remote).into(),
        },
        Some(_) => {
            return Err(format!(
                "用的是假 GitHub，專案 {} 的遠端卻在網路上（{remote}），沒辦法關 PR",
                ws.project.name
            ));
        }
        None => Mode::Gh,
    };
    Ok(Gh::new(mode, &g.repo))
}

/// 第 2 步的結果。
enum Kept {
    /// 做完了：給人看的幾句。
    Fine(Vec<String>),
    Retry(Step),
    Stuck(String),
}

/// `refs/foreman/base` 不在時，是不是其實開過分支：開分支那格做完的記號在、有這件工作自己的分支，
/// 或 HEAD 上有主分支沒有的提交（數不出來也算）。
/// 都沒有的是計畫階段就放棄的，沒有東西要留。只認自己的分支：控制程式那份是從你的 repo 複製來的，你當時切著的分支也會跟來。
/// 開分支做到一半（切好、還沒記下 base）就被砍、接著放棄的也會停在這裡：跟記號不見分不出來，寧可留著。
/// 各個條件拿掉 tests/drop_tidy.rs 都會紅。
fn lost_base(ws: &OrderWorkspace, job: crate::store::JobId) -> Result<bool, String> {
    let control = &ws.control;
    if read_ref(control, REF_BRANCH_DONE)?.is_some() {
        return Ok(true);
    }
    let names = Git::local(control)
        .args([
            "for-each-ref",
            "--format=%(refname:lstrip=2)",
            "refs/heads/",
        ])
        .run()?;
    let names = String::from_utf8_lossy(&names.stdout).into_owned();
    if names.lines().any(|b| named_for(b, job)) {
        return Ok(true);
    }
    let main = format!("refs/remotes/origin/{}", ws.project.branch);
    let own = Git::local(control)
        .args(["rev-list", "-n", "1", "HEAD", "--not", &main])
        .output()?;
    Ok(own.code != 0 || !own.stdout.is_empty())
}

/// 第 2 步：存沒取回的、推沒推的（見檔頭）。
fn keep_branch(
    order: &ProgramOrder,
    ws: &OrderWorkspace,
    base: &str,
    pr: Option<&OrderPr>,
    mark: Mark,
) -> Result<Kept, String> {
    let control = &ws.control;
    let mut said = Vec::new();
    let from = match read_ref(control, REF_FROM)? {
        Some(f) => f,
        None => {
            let h = head(control)?;
            set_ref(control, REF_FROM, &h)?;
            h
        }
    };
    // 2a：舊份由舊到新，再 AI 那份。
    let mut stuck_files: Vec<String> = Vec::new();
    for kept in kept_copies(&ws.ai, order.job)? {
        if let Some(s) = save_kept(control, base, &kept)? {
            stuck_files.extend(s);
            mark("tidy:saved")?;
        }
    }
    if let Some(s) = save_ai(control, &ws.ai)? {
        stuck_files.extend(s);
        mark("tidy:saved")?;
    }
    if !stuck_files.is_empty() {
        said.push(format!("帶不走、沒存的檔：{}", stuck_files.join("、")));
    }
    let now = head(control)?;
    if now == base {
        return Ok(Kept::Fine(said));
    }
    let name = branch(control)?;
    // 2b、2c 共用：已合併、存之前的 HEAD 在合併那一版的歷史裡、2a 沒存出新提交 → 不用推。
    let merged = match merged_with(control, pr, &from, name.as_deref()) {
        Ok(m) => m.yes(),
        Err(e) => return Ok(Kept::Retry(Step::Flaky(e))),
    };
    if merged && now == from {
        return Ok(Kept::Fine(said));
    }
    let Some(b) = name.filter(|b| b.starts_with(PREFIX)) else {
        return Ok(Kept::Stuck(format!(
            "控制程式那份沒有切在 {PREFIX} 開頭的工作分支上，不推，資料夾先不刪。"
        )));
    };
    let local = ws.project.remote.is_none();
    let there = match remote_head(control, &b) {
        Ok(t) => t,
        Err(e) => return Ok(Kept::Retry(Step::Flaky(e))),
    };
    if let Some(t) = &there
        && !have(control, t)?
        && let Err(step) = fetch_branch(control, &b)
    {
        return Ok(Kept::Retry(step));
    }
    let count = |from: &str| -> Result<u64, String> {
        Ok(Git::local(control)
            .args(["rev-list", "--count"])
            .arg(format!("{from}..HEAD"))
            .run()?
            .line()
            .parse::<u64>()
            .unwrap_or(0))
    };
    match &there {
        // 就是 HEAD、或 HEAD 在它的歷史裡（同事在 PR 上多推過）：控制程式那份的都在上面了。
        Some(t) if *t == now || (have(control, t)? && is_ancestor(control, &now, t)?) => {
            return Ok(Kept::Fine(said));
        }
        // 它在 HEAD 的歷史裡：照推（只往前推）。
        Some(t) if have(control, t)? && is_ancestor(control, t, &now)? => {}
        None => {}
        Some(t) => {
            let n = if have(control, t)? {
                count(t)?
            } else {
                count(base)?
            };
            return Ok(Kept::Stuck(if local {
                outside_your_repo(ws, &b, n)
            } else {
                format!(
                    "分支 {b} 上有不是控制程式推的提交（{}），還沒推的 {n} 個提交存不上去，資料夾先不刪。\n要留：git -C {} push origin HEAD:refs/heads/{b}-kept",
                    short(t),
                    quote(control.as_os_str())
                )
            }));
        }
    }
    let n = match &there {
        Some(t) => count(t)?,
        None => count(base)?,
    };
    if local {
        return Ok(Kept::Stuck(outside_your_repo(ws, &b, n)));
    }
    // 推上去 GitHub 就可能照新的設定跑：沒推過的 `.github/` 改動不推。拿掉 tests/drop_tidy.rs 會紅。
    // 遠端分支已經刪掉（合併後 GitHub 自動刪）時，拿 PR 記得推過的那一版比。
    let pushed = match (&there, pr) {
        (Some(t), _) => Some(t.as_str()),
        (None, Some(p)) if have(control, &p.head)? => Some(p.head.as_str()),
        (None, _) => None,
    };
    if ci::not_yet_pushed(control, &ws.project.branch, pushed)? {
        return Ok(Kept::Stuck(format!(
            "還沒推的 {n} 個提交改到 {CI_DIR}（決定 GitHub 自動跑什麼的設定），推上去就可能照新的跑，所以不推，資料夾先不刪。\n{}",
            fetch_hint(ws, &b)
        )));
    }
    // 推之前交給送出前的關口查（`outbound`）。放棄的工作不壓成一顆（2a 接舊份那顆會被當成主分支的提交），
    // 所以 AI 後來刪掉、較早那顆還帶著的也會查到。查到一律不推、資料夾留著；只有 gitleaks 逾時再試，
    // 其他出錯再試也一樣，卡住等你（不讓它每 5 分鐘重派）。
    let p = outbound::Push {
        control,
        repo: Path::new(&ws.project.path),
        tip: &now,
        branch: &b,
        there: there.as_deref(),
        main: &ws.project.branch,
        ci: Ci::Own { looked: "", pushed },
    };
    match outbound::push(order.outbound.as_ref(), &p)? {
        Sent::Pushed => {}
        // 上面那道先擋掉了，走不到；走到了一樣不推。
        Sent::CiUnseen(_) => {
            return Ok(Kept::Stuck(format!(
                "還沒推的 {n} 個提交改到 {CI_DIR}，不推，資料夾先不刪。\n{}",
                fetch_hint(ws, &b)
            )));
        }
        Sent::Hit(found) => {
            return Ok(Kept::Stuck(format!(
                "還沒推的 {n} 個提交裡{}，不推，資料夾先不刪。",
                outbound::say_found(&found)
            )));
        }
        Sent::Timeout(why) => return Ok(Kept::Retry(Step::Flaky(why))),
        Sent::Error(why) => {
            return Ok(Kept::Stuck(format!(
                "推之前查金鑰沒做完（{why}），還沒推的 {n} 個提交不推，資料夾先不刪。"
            )));
        }
        Sent::Flaky(why) => return Ok(Kept::Retry(Step::Flaky(why))),
    }
    mark("tidy:pushed")?;
    said.push(format!(
        "還沒推的 {n} 個提交推到分支 {b}（{}），要找回就 git fetch origin {b}",
        short(&now)
    ));
    Ok(Kept::Fine(said))
}

/// 沒有遠端的專案還有提交不在你的 repo 裡（見檔頭 2c）。
fn outside_your_repo(ws: &OrderWorkspace, b: &str, n: u64) -> String {
    format!(
        "分支 {b} 還有 {n} 個提交不在你的 repo 裡，資料夾先不刪。\n{}",
        fetch_hint(ws, b)
    )
}

/// 把分支抓進你的 repo 的整行指令。
fn fetch_hint(ws: &OrderWorkspace, b: &str) -> String {
    format!("要留：{}", fetch_cmd(ws, b))
}

/// 你自己把這件工作的分支抓進你的 repo（控制程式不寫你的 repo）。
pub(super) fn fetch_cmd(ws: &OrderWorkspace, b: &str) -> String {
    format!(
        "git -C {} fetch {} {b}:{b}",
        quote(std::ffi::OsStr::new(&ws.project.path)),
        quote(ws.control.as_os_str())
    )
}

/// 這件工作改名留著的舊份（`j<工作>.kept-<時間>`），照名字裡的時間由舊到新。
fn kept_copies(ai: &Path, job: crate::store::JobId) -> Result<Vec<PathBuf>, String> {
    let parent = ai.parent().ok_or("AI 那份沒有上層資料夾")?;
    let start = format!("j{job}.kept-");
    let entries = match std::fs::read_dir(parent) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("讀不了 {}：{e}", parent.display())),
    };
    let mut found: Vec<(u64, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(rest) = name.as_bytes().strip_prefix(start.as_bytes()) else {
            continue;
        };
        let at = std::str::from_utf8(rest)
            .ok()
            .and_then(|r| r.parse().ok())
            .unwrap_or(u64::MAX);
        found.push((at, entry.path()));
    }
    found.sort();
    Ok(found.into_iter().map(|(_, p)| p).collect())
}

/// 舊份自己的 HEAD 那顆：只讀 `.git` 裡的檔（不在舊份裡下 git 指令，同 AI 那份）。讀不到回 `None`。
fn kept_head(kept: &Path) -> Option<String> {
    let git = kept.join(".git");
    let text = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let text = text.trim();
    let sha = match text.strip_prefix("ref: ") {
        None => text.to_string(),
        Some(name) => match std::fs::read_to_string(git.join(name)) {
            Ok(t) => t.trim().to_string(),
            Err(_) => {
                let packed = std::fs::read_to_string(git.join("packed-refs")).ok()?;
                packed
                    .lines()
                    .filter_map(|l| l.split_once(' '))
                    .find(|(_, r)| *r == name)
                    .map(|(s, _)| s.to_string())?
            }
        },
    };
    (sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then_some(sha)
}

/// 存一份舊份（見檔頭 2a）。沒改動、已經存過回 `None`；存了回帶不走的檔。
fn save_kept(control: &Path, base: &str, kept: &Path) -> Result<Option<Vec<String>>, String> {
    let name = kept
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let joined = format!("接上舊份 {name}（分支內容不變）");
    let subjects = Git::local(control)
        .args(["log", "--format=%s"])
        .arg(format!("{base}..HEAD"))
        .run()?;
    if String::from_utf8_lossy(&subjects.stdout)
        .lines()
        .any(|l| l == joined)
    {
        return Ok(None);
    }
    let k0 = kept_head(kept)
        .filter(|k| have(control, k).unwrap_or(false))
        .unwrap_or_else(|| base.to_string());
    let from = tree_of(control, &k0)?;
    let snap = snapshot(control, kept, &from)?;
    // 沒改動＝內容跟分支歷史上某一版一樣（取回過）。不能只跟 K0 比：取回只把提交存進控制程式那份，
    // 舊份自己的 HEAD 一直停在它被複製出來那時，取回過的內容跟 K0 也不一樣。
    let saved_trees = Git::local(control)
        .args(["log", "--format=%T"])
        .arg(format!("{base}..HEAD"))
        .run()?;
    if snap.tree == from
        || snap.tree == tree_of(control, base)?
        || String::from_utf8_lossy(&saved_trees.stdout)
            .lines()
            .any(|t| t == snap.tree)
    {
        return Ok((!snap.stuck.is_empty()).then(|| snap.stuck.iter().map(|s| s.say()).collect()));
    }
    let k1 = commit(
        control,
        &snap.tree,
        &[&k0],
        &format!("放棄時舊份 {name} 裡沒取回的改動"),
    )?;
    let now = head(control)?;
    let tree = tree_of(control, &now)?;
    let m = commit(control, &tree, &[&now, &k1], &joined)?;
    move_head(control, &m, &now)?;
    Ok(Some(snap.stuck.iter().map(|s| s.say()).collect()))
}

/// 存 AI 那份沒取回的（見檔頭 2a）。沒有、已經存過回 `None`；存了回帶不走的檔。
fn save_ai(control: &Path, ai: &Path) -> Result<Option<Vec<String>>, String> {
    if std::fs::symlink_metadata(ai).is_err() {
        return Ok(None);
    }
    let now = head(control)?;
    let at_head = tree_of(control, &now)?;
    let synced = read_ref(control, REF_AI_TREE)?.unwrap_or_else(|| at_head.clone());
    let snap = snapshot(control, ai, &synced)?;
    if snap.tree == synced || snap.tree == at_head {
        // 沒有東西要存，帶不走的檔照樣列出來（資料夾刪掉之後就沒了）。
        return Ok((!snap.stuck.is_empty()).then(|| snap.stuck.iter().map(|s| s.say()).collect()));
    }
    let c = commit(control, &snap.tree, &[&now], "放棄時 AI 那份還沒取回的改動")?;
    move_head(control, &c, &now)?;
    set_ref(control, REF_AI_HEAD, &c)?;
    set_ref(control, REF_AI_TREE, &snap.tree)?;
    Ok(Some(snap.stuck.iter().map(|s| s.say()).collect()))
}

fn commit(control: &Path, tree: &str, parents: &[&str], message: &str) -> Result<String, String> {
    let mut cmd = Git::local(control).args(["commit-tree", tree]);
    for p in parents {
        cmd = cmd.args(["-p", p]);
    }
    Ok(cmd
        .args(["-F", "-"])
        .input(format!("{message}\n").into_bytes())
        .run()?
        .line())
}

/// 分支往前移到 `to`（比對舊值 `old`：被砍重來不會移兩次）。
fn move_head(control: &Path, to: &str, old: &str) -> Result<(), String> {
    Git::local(control)
        .args(["update-ref", "-m", "foreman tidy", "HEAD", to, old])
        .run()
        .map(|_| ())
}

/// 再試的結果：沒登入、沒裝 `gh` 各一句，其他是連不上。
fn retry(step: Step, pr: Option<PrEnd>) -> ProgramOutcome {
    let mins = RETRY_AFTER.as_secs() / 60;
    let detail = match step {
        Step::LoggedOut => {
            format!("gh 沒登入，在這台機器跑 gh auth login，登入後 {mins} 分鐘內自己接著收")
        }
        Step::NoGh => format!(
            "這台機器找不到 gh，裝好（https://cli.github.com）並跑 gh auth login 之後 {mins} 分鐘內自己接著收"
        ),
        Step::Flaky(why) => format!("連不上，{mins} 分鐘後再試：{why}"),
        Step::Wait | Step::Done(_) => format!("{mins} 分鐘後再試"),
    };
    outcome(TidyState::Retry, detail, pr)
}

/// 卡住：原因加自己刪的指令（照 README「工作的資料夾」列的全部，都寫完整路徑）。
fn stuck(
    ws: &OrderWorkspace,
    order: &ProgramOrder,
    why: String,
    pr: Option<PrEnd>,
) -> ProgramOutcome {
    // 跟 README「怎麼手動清」列的一樣：兩份資料夾與它們旁邊這件工作的 `.kept-`、`.new-`、`.drop-`、歸屬記號、暫存處。
    // 路徑一律加引號（資料夾路徑裡可能有空格），萬用字元放在引號外面。
    let (ai, control) = (ws.ai.as_os_str(), ws.control.as_os_str());
    let beside = |dir: &std::ffi::OsStr, suffix: &str| {
        let mut p = dir.to_os_string();
        p.push(suffix);
        format!("{}*", quote(&p))
    };
    let mut owner = ws.ai.as_os_str().to_os_string();
    owner.push(".owner");
    let mut paths: Vec<String> = vec![
        quote(ai),
        beside(ai, ".kept-"),
        beside(ai, ".new-"),
        beside(ai, ".drop-"),
        quote(&owner),
        quote(control),
        beside(control, ".new-"),
        beside(control, ".drop-"),
    ];
    if let Some(s) = &ws.staging {
        paths.push(beside(s.join(format!("j{}-", order.job)).as_os_str(), ""));
    }
    outcome(
        TidyState::Stuck,
        format!("{why}\n確定不要了就自己刪：rm -rf {}", paths.join(" ")),
        pr,
    )
}

/// 給人貼到終端機的路徑：包單引號，裡面的單引號換成 `'\''`。
fn quote(p: &std::ffi::OsStr) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"))
}

fn outcome(state: TidyState, detail: String, pr: Option<PrEnd>) -> ProgramOutcome {
    let mut facts = BTreeMap::new();
    facts.insert(STATE.to_string(), Value::Str(state.as_str().to_string()));
    facts.insert(DETAIL.to_string(), Value::Str(detail));
    if let Some(p) = pr {
        facts.insert(PR.to_string(), Value::Str(p.as_str().to_string()));
    }
    ProgramOutcome::Passed { facts, pr: None }
}
