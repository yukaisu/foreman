//! `wait-ci`：等 PR 上的自動檢查跑完。每隔一段時間（正式 15 秒）`gh pr view --json state,headRefOid,baseRefName,mergeable,statusCheckRollup`。
//! PR 的目標不是登記的主分支 → 停下（`wrong_base`）。
//!
//! 先看 GitHub 上 PR 現在是哪一版（`headRefOid`），跟資料檔記的那一版（`head`，控制程式推的）比：
//! | GitHub 那一版 | 怎麼辦 |
//! |---|---|
//! | 就是 `head` | 往下看檢查 |
//! | 是 `head` 的祖先（GitHub 還沒換過來） | 繼續等：剛推完那幾秒，查到的是上一版的檢查，不能拿來算。另問一次遠端分支：它也停在這一版＝後面的被從 PR 拿掉了，改等它 |
//! | `head` 是它的祖先（有人在我們之後往 PR 推了一顆） | 改等新那一顆，交回時記新的；合併前一定會停下讓你看到這一版 |
//! | `head` 本來就不是控制程式推的（不在控制程式那份 HEAD 的歷史裡） | GitHub 換成什麼就改等什麼：例如你把帶金鑰的提交從 PR 拿掉、改寫成別的 |
//! | 兩邊不是祖先關係 | 停下：分支被改寫過。會收的表改等新的，之後收不進來、合併那格停下：這樣你自己到 GitHub 合了也認得 |
//! 「會收的表」＝派工單的 `take_in`（`github::takes_in`）：有還沒審過的別人的提交就收進來、退回去重審，不等檢查（`take_in.rs`）；
//! 收不進來的照舊看檢查，綠了走到合併那格停下，紅了在這裡停下（AI 改不到，退了只會空轉）。
//! 最後那種，GitHub 短暫回舊的一版時也會跟著換回舊的：不會合錯，合併那格看到不是你同意的那一版會退回。
//! GitHub 說跟主分支衝突、這台電腦算也有 → 不看檢查，交回「衝突」（`wait_conflict.rs`）；這台電腦算沒有、GitHub 還在算 → 照舊看檢查。
//! 判出紅或綠、要交回前算一次 PR 裡哪些提交不是控制程式推的（`others.rs`），一起交回。
//! 判綠時再比一次：這一版就是控制程式那份的 HEAD 才算「最新那一版」（`PrSaid.latest`）。分支被倒回這件更早推的一版時，
//! 檢查照樣是綠的、也沒有別人的提交，只有這一項看得出來；開著〔做到好〕就靠它停下。
//! 使用者先前同意過更早的一版的，判綠時再比一次多了什麼（`since_agreed.rs`，`PrSaid.resolved`）：只多了解衝突的那幾處，合併那關照先前的同意過。
//! 專案登記了「一定要本人按〔合併〕」的檔的，判綠時算一次改到哪幾個、本人按過的那一下蓋不蓋得到這一版（`merge.rs` 的 `only_you_in`，
//! `PrSaid.only_you`）：先答應過的都停在合併那關，卡上列得出檔名。
//! 開頭先把合併那格重跑檢查被砍、沒換回的換回工作分支（`rerun_mark.rs`）；換不回來、還切在別條就停下：上面的比法都拿控制程式那份的 HEAD，
//! 照切走的比會把這件自己的提交記成別人推的。
//! PR 已經合併：合的就是 `head` → 過；不是 → 停下（之後的改動沒合進去）。PR 被關掉 → 停下。
//!
//! 審程式時有條件「只差檢查有沒有過」的（派工單的 `waiting`），判綠時由程式回答（`only_checks.rs`）：都過就把整份逐條結果一起交回，
//! 這台電腦沒過照紅的走，查不到就停下。PR 已經被合併的那條路不回答：使用者自己合的，寫交接的 AI 照它看到的判；
//! 之前答過、又退回來等的那幾條改回看不出來，不留舊版的「達到」。
//!
//! 檢查怎麼算（`judge`）：有紅 → 先問 GitHub 是不是沒開機器跑（`no_machine.rs`），是就看這台電腦跑過同樣內容沒有（`local_pass.rs`，過了照綠的走，同樣的內容剛才沒過就照紅的走，不能代替就停下），不是就不過（照步驟表退回實作）；靠這台電腦判過的一起交回（`PrSaid.local_only`），合併卡寫明；沒有在跑的、至少一個綠 → 過，PR 狀態記成可以合併；
//! 不過的那一刻抓沒過那幾關的紀錄給 AI（`ci_log.rs`），抓不到照樣退回；
//! 還有在跑的 → 繼續等；被取消的那關先看同一份設定檔有沒有較新的一輪（`newer`），有就看新的那輪，沒有照舊算紅；全部跳過 → 停下（跳過不算過：草稿時那一輪全是跳過）；
//! 從 `head` 記進資料檔那刻起（`prs.updated_at`）一段時間（正式 10 分鐘）一個檢查都沒出現 → 看專案是不是真的沒有自動檢查（`no_ci.rs`）：沒有的跟沒開機器一樣看這台電腦的結果，
//! 有的、看不清楚的停下（沒有檢查不算過）。合併那格剛檢查沒過、退回來的不等這段時間，直接看：交回時 `updated_at` 重寫過，等也不會好。
//! 判綠之後再逐台核對留給 GitHub 跑的關（派工單的 `left`，`left.rs`）：被跳過、沒出現、一直排隊的跟沒開機器一樣看這台電腦的結果；
//! 這台那次只查了排版和語法的不能代替，停下。

use super::super::message::{PrSaid, ProgramOrder, ProgramOutcome};
use super::super::workspace::open::fetch_main;
use super::super::workspace::{ready, rerun_mark};
use super::super::{BackgroundDone, Mark};
use super::ci_log::{self, RedFrom};
use super::local_pass::{Gap, Stand};
use super::merge::only_you_in;
use super::no_ci::{self, Look};
use super::no_machine::{Known, More, settle};
use super::only_checks::{self, Answer};
use super::push::{remote_head, work_branch};
use super::{
    CHECKING, MERGEABLE, MERGED, Step, broken, fetch_branch, gh_json, have, is_ancestor,
    local_pass, merged_elsewhere, need, others, passed, retrying, short, since_agreed, take_in,
    wait_conflict, wrong_base,
};
use crate::store::OtherCommit;
use crate::worker::run::now_ms;
use crate::workspace::{REF_COLLECTED, delete_ref, git_dir, head};
use foreman_core::criteria::Judged;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<BackgroundDone, String> {
    let mut judged = None;
    let outcome = wait(order, &mut judged, mark)?;
    let judged = judged.filter(|_| matches!(outcome, ProgramOutcome::Passed { .. }));
    Ok(BackgroundDone {
        judged,
        ..outcome.into()
    })
}

/// `judged` 是判綠那一輪回答的完成條件（`only_checks.rs`）；每一輪重算，不留上一輪的。
#[expect(
    clippy::too_many_lines,
    reason = "等檢查那一圈每一輪看 GitHub 一次、依結果分路，共用一組看過什麼的變數"
)]
fn wait(
    order: &ProgramOrder,
    judged: &mut Option<Judged>,
    mark: Mark,
) -> Result<ProgramOutcome, String> {
    let ctx = match need(order) {
        Ok(c) => c,
        Err(o) => return Ok(o),
    };
    let control = &ctx.ws.control;
    let Some(pr) = ctx.gh_order.pr.clone() else {
        return Ok(broken(
            "這件工作還沒有 PR：步驟表在等 CI 之前要有開 PR 那格（open-pr）",
        ));
    };
    if git_dir(control).is_dir() {
        // 跟 `undo_half` 的記號不會同時在；先換回分支，之後的比法都拿 HEAD。
        if let Some(why) = ready(ctx.ws)? {
            return Ok(broken(why));
        }
        if work_branch(control)?.is_none() {
            return Ok(broken(rerun_mark::not_on_work_branch(control)?));
        }
        wait_conflict::undo_half(&ctx, &pr, mark)?;
        // 不會收的表不記「取回到哪」：留著的話，換回會收的表時，中間沒審過的會被算成審過。
        if !ctx.ws.take_in {
            delete_ref(control, REF_COLLECTED)?;
        }
    }
    // 「多久沒出現檢查」從這一版記進資料檔那刻算；跟著換成更新的一版時從換的那刻重算（新一版的檢查要重新排隊）。
    let mut since = pr.updated_at.unwrap_or(order.started_at);
    let no_checks = i64::try_from(ctx.no_checks.as_millis()).unwrap_or(i64::MAX);
    let mut want = pr.head.clone();
    let before = pr.others.clone().unwrap_or_default();
    let mut known = Known::default();
    let mut posted = None;
    // 看過收不收得進來的那一版，與收不進來的原因：好幾輪之後檢查才紅時還要講。
    let mut settled: Option<(String, Option<String>)> = None;
    retrying(&ctx, "等 CI ", mark, |mark| {
        *judged = None;
        let n = pr.number.to_string();
        let v = match gh_json(ctx.gh.call(
            &[
                "pr",
                "view",
                &n,
                "--json",
                "state,headRefOid,baseRefName,mergeable,statusCheckRollup",
            ],
            None,
        )) {
            Ok(v) => v,
            Err(step) => return Ok(step),
        };
        mark("wait-ci:viewed")?;
        if let Some(stop) = wrong_base(&v, &ctx.ws.project.branch, pr.number) {
            return Ok(stop);
        }
        let at = v["headRefOid"].as_str().unwrap_or("").to_string();
        let said = |head: &str, state: &str, others: Option<Vec<OtherCommit>>| PrSaid {
            head: head.to_string(),
            state: state.to_string(),
            updated_at: None,
            carried: false,
            others,
            latest: false,
            local_only: false,
            resolved: None,
            only_you: None,
            ..pr.clone()
        };
        match v["state"].as_str() {
            Some("MERGED") if at == want => {
                *judged = (ctx.gh_order.waiting.as_ref())
                    .and_then(|w| only_checks::take_back(w, only_checks::MERGED_FIRST));
                return Ok(Step::done(passed(Some(said(&want, MERGED, None)))));
            }
            Some("MERGED") => return Ok(Step::done(merged_elsewhere(pr.number))),
            Some("CLOSED") => {
                return Ok(Step::done(broken(format!(
                    "PR #{} 在 GitHub 上被關掉了；要接著做請在 GitHub 上重新打開再按重試",
                    pr.number
                ))));
            }
            Some("OPEN") => {}
            other => return Ok(Step::Flaky(format!("gh pr view 回的狀態看不懂：{other:?}"))),
        }
        if at != want {
            match follow(control, &want, &at, pr.number, ctx.ws.take_in) {
                Ok(Follow::Wait) => return Ok(Step::Wait),
                Ok(Follow::Newer) => {
                    want = at.clone();
                    since = now_ms();
                }
                Ok(Follow::Stop(o)) => return Ok(Step::done(o)),
                Err(step) => return Ok(step),
            }
        }
        // 有衝突時 GitHub 不跑檢查，等不到：這台電腦也算有，就直接交給 AI 解，不看檢查。
        let says_conflict = v["mergeable"] == "CONFLICTING";
        if says_conflict
            && git_dir(control).is_dir()
            && let Some(step) = wait_conflict::hand_over(&ctx, &pr, &want, &before, mark)?
        {
            return Ok(step);
        }
        // 同一版這次執行只試一次：收不進來的不用每一輪重查金鑰。
        if ctx.ws.take_in
            && git_dir(control).is_dir()
            && settled.as_ref().is_none_or(|(at, _)| *at != want)
        {
            let why = match take_in::take_in(&ctx, &pr, &want, &before, mark)? {
                take_in::Taken::Step(step) => return Ok(step),
                take_in::Taken::Refused(why) => Some(why),
                take_in::Taken::Nothing => None,
            };
            settled = Some((want.clone(), why));
        }
        let checks = v["statusCheckRollup"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        // 同樣的內容剛在這台電腦沒過（合併那格補跑完退回來的）：留給 GitHub 的那幾關沒跑時不再等，直接交給下面退回 AI。
        let wait_from =
            if !ctx.gh_order.left.is_empty() && local_pass::just_failed(&ctx, &want)?.is_some() {
                0
            } else {
                since
            };
        let ci = match settle(&ctx, &checks, &want, wait_from, &mut known) {
            Ok(ci) => ci,
            Err(step) => return Ok(step),
        };
        // 綠是靠這台電腦的結果判的：合併卡要寫明。
        let mut local_only = false;
        // 先放行、合併那格才在這台跑測試（`Stand::Later`）：只差檢查結果的條件這次不回答。
        let mut later = false;
        // 紅是哪一條路來的：決定有沒有 GitHub 的紀錄可抓（`ci_log.rs`）。
        let mut red_from = RedFrom::Github;
        let mut due = true;
        let ci = match ci {
            Ci::NotStarted(off) => Err(Gap::NotStarted(off)),
            Ci::NotRun(names) => Err(Gap::NotRun(names)),
            Ci::Nothing => {
                due = now_ms() - since >= no_checks;
                // 還沒等滿就看，只為了合併那格剛檢查沒過、退回來的：交回時重算了等的時間，不先看會白等。
                if !due && local_pass::just_failed(&ctx, &want)?.is_none() {
                    return Ok(Step::Wait);
                }
                if git_dir(control).is_dir()
                    && let Err(e) = fetch_main(control, &ctx.ws.project.branch)
                {
                    return Ok(e.into());
                }
                match no_ci::look(&ctx, &want)? {
                    Err(step) => return Ok(step),
                    Ok(Look::None) => Err(Gap::NoChecks),
                    Ok(Look::Has(_)) if !due => return Ok(Step::Wait),
                    Ok(Look::Has(why)) => {
                        return Ok(Step::done(broken(format!(
                            "PR #{} 一個檢查都沒有，不算過{}：{why}",
                            pr.number,
                            if says_conflict {
                                "（GitHub 說跟主分支衝突，這台電腦算沒有）"
                            } else {
                                ""
                            }
                        ))));
                    }
                }
            }
            other => Ok(other),
        };
        let ci = match ci {
            Ok(ci) => ci,
            Err(gap) => {
                match local_pass::stand_in(&ctx, pr.number, &want, &gap, None, &mut posted, mark)? {
                    // 還沒等滿的只認「剛才沒過」，停下的話等滿了再說。
                    Stand::Step(_) if !due => return Ok(Step::Wait),
                    Stand::Step(step) => return Ok(step),
                    Stand::Green => {
                        local_only = true;
                        Ci::Green
                    }
                    Stand::Later => {
                        local_only = true;
                        later = true;
                        Ci::Green
                    }
                    Stand::Red(names) => {
                        red_from = RedFrom::NotRun;
                        Ci::Red(vec![red_here(&gap, &names)])
                    }
                    // 只有合併那格會拿到；真的走到就停下。
                    Stand::Rerun => return Ok(gap.stopped(pr.number, None, More::Usual)),
                }
            }
        };
        // 審程式時只差檢查結果的條件：這一刻由程式回答（`only_checks.rs`）。排在算紅綠之前，這台電腦沒過的才照紅的走。
        let ci = match (&ctx.gh_order.waiting, ci) {
            // 測試還沒人跑：不回答，上次答過的收回；合併那格合了之後再答（`merge.rs`）。
            (Some(waiting), Ci::Green) if later => {
                *judged = only_checks::take_back(waiting, only_checks::RUN_AT_MERGE);
                Ci::Green
            }
            (Some(waiting), Ci::Green) if git_dir(control).is_dir() => {
                match only_checks::answer(&ctx, waiting, &want, local_only)? {
                    Answer::Met(all) => {
                        *judged = Some(all);
                        Ci::Green
                    }
                    Answer::Red(names) => {
                        // GitHub 沒跑的在上面就判紅了，走不到這裡。
                        red_from = RedFrom::GithubGreen;
                        Ci::Red(vec![format!(
                            "同樣的內容在這台電腦檢查，{}",
                            red_names(&names)
                        )])
                    }
                    Answer::Stop(why) => return Ok(Step::done(broken(why))),
                }
            }
            (_, ci) => ci,
        };
        let mut theirs = None;
        // 控制程式那份不在（只有收尾後手動重跑）就不動清單：合併那格一開頭就會停下。
        if matches!(ci, Ci::Red(_) | Ci::Green) && git_dir(control).is_dir() {
            match others::fetch_then_list(
                control,
                &ctx.ws.project.branch,
                &want,
                &before,
                ctx.ws.take_in,
            ) {
                Ok(list) => theirs = Some(list),
                Err(step) => return Ok(step),
            }
        }
        // 收不進來的那一版紅了：AI 改不到，停下講為什麼收不進來、怎麼往下走。
        if ctx.ws.take_in
            && let Ci::Red(names) = &ci
            && git_dir(control).is_dir()
            && !others::in_ours(control, &want)?
        {
            return Ok(Step::done(broken(format!(
                "PR #{} 的檢查沒過：{}。這一版有別人推的提交、收不進來，AI 改不到。{}",
                pr.number,
                names.join("、"),
                settled
                    .as_ref()
                    .and_then(|(_, why)| why.as_deref())
                    .unwrap_or(take_in::WAY_AT_WAIT)
            ))));
        }
        Ok(match ci {
            Ci::Red(names) => Step::done(ProgramOutcome::Failed {
                // 抓不到也照樣退回；原因寫在那一筆裡。
                reason: ci_log::keep(&ctx, pr.number, &want, &names, red_from, &checks, &known),
                pr: Some(said(&want, CHECKING, theirs)),
            }),
            // 控制程式那份不在就當成不是最新：寧可停下等你。
            Ci::Green => {
                let latest = git_dir(control).is_dir() && head(control)? == want;
                // 先前同意的是更早的一版：比現在這一版是不是只多了解衝突的那幾處。
                let resolved = match (&ctx.gh_order.agreed, &theirs) {
                    (Some(agreed), Some(theirs)) if latest && *agreed != want => {
                        let p = &ctx.ws.project;
                        match since_agreed::only_conflicts(control, p, agreed, &want, theirs) {
                            Ok(found) => found.map(Box::new),
                            Err(step) => return Ok(step),
                        }
                    }
                    _ => None,
                };
                // 改到要本人按的檔先記下來，合併那關才停得住；控制程式那份不在就不記：合併那格一開頭就會停下。
                let only_you = if git_dir(control).is_dir() {
                    only_you_in(&ctx, &want)?
                } else {
                    None
                };
                let pr = said(&want, MERGEABLE, theirs);
                Step::done(passed(Some(PrSaid {
                    latest,
                    local_only,
                    resolved,
                    only_you: only_you.map(Box::new),
                    ..pr
                })))
            }
            Ci::Running => Step::Wait,
            // 上面換掉了，走不到；真的走到就停下，不當成過。
            Ci::NotStarted(_) | Ci::NotRun(_) | Ci::Nothing => Step::done(broken(format!(
                "PR #{} 在 GitHub 上沒有檢查結果，不算過；到 PR 頁看過再按重試",
                pr.number
            ))),
            Ci::AllSkipped => Step::done(broken(format!(
                "PR #{} 的檢查全部跳過，不算過（草稿 PR 有些 repo 不跑檢查）；讓它真的跑一輪再按重試",
                pr.number
            ))),
        })
    })
}

/// 同樣的內容剛才在這台電腦檢查沒過，退給 AI 的說法。輸出不再抄一次：合併那格退回的原因還在，AI 兩段都看得到。
fn red_here(gap: &Gap, names: &[String]) -> String {
    format!(
        "{}，同樣的內容剛才在這台電腦檢查，{}。輸出在合併那一步退回的原因裡",
        gap.cause(),
        red_names(names)
    )
}

fn red_names(names: &[String]) -> String {
    if names.is_empty() {
        "腳本沒交出結果".to_string()
    } else {
        format!("沒過的是 {}", names.join("、"))
    }
}

/// GitHub 那一版跟資料檔那一版不一樣時怎麼辦（見檔頭的表）。
enum Follow {
    Wait,
    Newer,
    Stop(ProgramOutcome),
}

fn follow(
    control: &Path,
    want: &str,
    at: &str,
    number: i64,
    take_in: bool,
) -> Result<Follow, Step> {
    let flaky = |e: String| Step::Flaky(e);
    // 等的那一版不在控制程式那份的歷史裡＝本來就是別人推的：GitHub 換成什麼就跟什麼（例如你把帶金鑰的提交拿掉了）。
    let theirs = !others::in_ours(control, want).map_err(flaky)?;
    if !theirs
        && have(control, at).map_err(flaky)?
        && is_ancestor(control, at, want).map_err(flaky)?
    {
        // 遠端分支真的退回舊的那一版（後面的提交被拿掉了），不是 GitHub 慢：改等它，不然會等到時限。
        if let Some(b) = crate::workspace::branch(control).map_err(flaky)?
            && remote_head(control, &b).map_err(flaky)?.as_deref() == Some(at)
        {
            return Ok(Follow::Newer);
        }
        return Ok(Follow::Wait);
    }
    let b = crate::workspace::branch(control).map_err(flaky)?;
    if let Some(b) = b {
        fetch_branch(control, &b)?;
    }
    if !have(control, at).map_err(flaky)? {
        // 抓了還沒有：GitHub 回的那一顆遠端分支上也沒有（GitHub 那邊落後或超前一點），下一輪再看。
        return Ok(Follow::Wait);
    }
    // 會收的表：改寫過的也改等新那一版，之後 `take_in::refuse` 判不收、合併那格停下。
    if theirs || take_in || is_ancestor(control, want, at).map_err(flaky)? {
        return Ok(Follow::Newer);
    }
    Ok(Follow::Stop(broken(format!(
        "PR #{number} 的分支被改寫過（GitHub 上是 {}，控制程式推的是 {}），先不往下",
        short(at),
        short(want)
    ))))
}

/// 一輪檢查的結論。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ci {
    /// 有紅的：名字（沒見過的狀態字也算紅，原字附在名字後面）。
    Red(Vec<String>),
    Green,
    Running,
    /// 沒有真的紅，但有幾關 GitHub 沒開機器跑（只有 `no_machine::settle` 會回）。要當成過只准走 `local_pass::stand_in`。
    NotStarted(Off),
    /// 留給 GitHub 跑的關（派工單的 `left`）有幾台沒跑：被跳過、沒出現、一直排隊（只有 `left.rs` 會回）。帶那幾台的名字。
    /// 要當成過只准走 `local_pass::stand_in`。
    NotRun(Vec<String>),
    AllSkipped,
    Nothing,
}

/// GitHub 沒開機器的那幾關。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Off {
    pub names: Vec<String>,
    /// GitHub 那句說明；有一關不是付款原因時是它的。
    pub said: String,
    /// 有沒有別關是綠的。
    pub some_green: bool,
}

/// 清單上一列的名字。
pub(super) fn name(r: &Value) -> String {
    (r["name"].as_str())
        .or_else(|| r["context"].as_str())
        .unwrap_or("（沒有名字的檢查）")
        .to_string()
}

/// 清單上一列現在的狀態字：跑完的是結論，還沒跑完的是狀態。
pub(super) fn word(r: &Value) -> &str {
    let text = |key: &str| r[key].as_str().unwrap_or("");
    if r["__typename"] == "StatusContext" {
        return text("state");
    }
    match r["status"].as_str() {
        Some(s) if s != "COMPLETED" => s,
        _ => text("conclusion"),
    }
}

/// `https://github.com/<repo>/actions/runs/<輪>/job/<關>` → （repo, 輪, 關）。
pub(super) fn place(r: &Value) -> Option<(&str, u64, u64)> {
    let rest = r["detailsUrl"]
        .as_str()?
        .strip_prefix("https://github.com/")?;
    let (repo, rest) = rest.split_once("/actions/runs/")?;
    let (run, job) = rest.split_once("/job/")?;
    Some((repo, run.parse().ok()?, job.parse().ok()?))
}

/// 哪一輪是哪一份檢查設定檔：輪號 → GitHub 的 `workflow_id`（`no_machine.rs` 問來的）。清單上只有顯示用的名稱，
/// 兩份設定檔可以同名，光看名稱會拿一份只印一句話就綠的蓋掉真的測試那份。
pub type Flows = BTreeMap<u64, u64>;

/// 同一版、同一份檢查設定檔裡，比這一列新的一輪跑到這一關了沒。
pub(super) enum Newer {
    /// 有同一關的結果（或正在跑）：那一列自己會算。
    SameCheck,
    /// 有較新的一輪，還沒跑到這一關。
    NotThereYet,
    /// 沒有較新的一輪、它只是把這一關跳過、或看不出是哪一輪哪一份設定檔。
    None,
}

/// 跳過的不算較新的結果：草稿那輪整輪跳過，拿它蓋掉被取消的就等於沒檢查過也放行。
pub(super) fn newer(rows: &[Value], r: &Value, flows: &Flows) -> Newer {
    let run_of = |r: &Value| place(r).map(|(_, run, _)| run);
    let flow_of = |r: &Value| run_of(r).and_then(|run| flows.get(&run));
    let (Some(flow), Some(_)) = (flow_of(r), r["name"].as_str()) else {
        return Newer::None;
    };
    let ran = |x: &&Value| !matches!(word(x), "SKIPPED" | "NEUTRAL");
    let same = |x: &&Value| x["name"] == r["name"];
    let later: Vec<&Value> = rows
        .iter()
        .filter(|x| flow_of(x) == Some(flow) && run_of(x) > run_of(r))
        .collect();
    if later.iter().any(|x| ran(x) && same(x)) {
        return Newer::SameCheck;
    }
    let not_there = later
        .iter()
        .filter(|x| ran(x))
        .any(|x| !later.iter().any(|y| run_of(y) == run_of(x) && same(y)));
    if not_there {
        Newer::NotThereYet
    } else {
        Newer::None
    }
}

/// `statusCheckRollup` 的每一列歸類。兩種列：CheckRun 看 `status`／`conclusion`，舊式狀態（StatusContext）看 `state`。
/// 沒見過的值算紅並把原字寫進去：寧可退回，不放過。
/// 只看清單，所以被取消的一律算紅；有沒有較新的一輪要先問 GitHub（`no_machine::settle`）。
pub fn judge(rows: &[Value]) -> Ci {
    judge_except(rows, &[], &Flows::new())
}

/// 同 `judge`，但被取消的有較新的一輪時看那一輪；真的跑過而紅的，後面有較新的一輪也照舊算紅。
/// `off` 那幾列（沒開機器的）不算，找「有沒有較新的一輪」時仍看得到它們。
pub fn judge_except(rows: &[Value], off: &[usize], flows: &Flows) -> Ci {
    let (mut red, mut green, mut running, mut skipped) = (Vec::new(), 0, 0, 0);
    for (i, r) in rows.iter().enumerate() {
        if off.contains(&i) {
            continue;
        }
        if word(r) == "CANCELLED" {
            match newer(rows, r, flows) {
                Newer::SameCheck => continue,
                // 還沒跑到這一關：等，不能當過。
                Newer::NotThereYet => {
                    running += 1;
                    continue;
                }
                Newer::None => {}
            }
        }
        match word(r) {
            "SUCCESS" => green += 1,
            "NEUTRAL" | "SKIPPED" => skipped += 1,
            "FAILURE" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE"
            | "STALE" | "ERROR" => red.push(name(r)),
            "QUEUED" | "IN_PROGRESS" | "PENDING" | "WAITING" | "REQUESTED" | "EXPECTED" => {
                running += 1;
            }
            other => red.push(format!("{}（狀態「{other}」沒見過）", name(r))),
        }
    }
    if !red.is_empty() {
        Ci::Red(red)
    } else if running > 0 {
        Ci::Running
    } else if green > 0 {
        Ci::Green
    } else if skipped > 0 {
        Ci::AllSkipped
    } else {
        Ci::Nothing
    }
}
