//! 檢查判紅時再多問 GitHub 一次：是真的跑過而紅，還是 GitHub 根本沒開機器跑（付款失敗、到花費上限），
//! 或是被取消、沒開機器之後另有較新的一輪（同一份設定檔才算，`wait_ci::newer`）。
//! 等檢查（`wait_ci`）與合併（`merge`）共用：這兩格判紅綠只准走 `settle`，直接叫 `judge` 會把沒開機器的當成 AI 寫錯退回去修
//! （`tests/github_no_machine.rs` 兩格各有一支守）。
//!
//! 一關要同時符合下面每一項才算沒開機器，少一項、少一欄、拿不齊都照舊算真的紅：
//! 1. 清單上是 `COMPLETED`／`FAILURE`，網址解得出這個 repo 的哪一輪、哪一關。
//! 2. 那一輪每次重跑的每一關都拿到了（`total_count` 等於拿到的筆數；一頁最多 100 筆，更多就算拿不齊）。
//! 3. 這一關跑完、沒過、一個步驟都沒有、沒分到機器，查的就是 PR 現在這一版。
//! 4. 同一輪裡同名的關，沒有一次真的跑過而紅。
//! 5. GitHub 附的說明剛好一筆，開頭是 `NOT_STARTED`。
//!
//! 第 4、5 項之間：同一輪有更新的一次重跑，就是「正在重跑、清單還列著舊的那筆」，等它，不停在同一句話。
//! 判出沒開機器之後能不能拿這台電腦的檢查結果代替，在 `local_pass.rs`。會往下走，所以多兩條：
//! - 付款那種，別關還在跑、或有關正在重跑就等：還在跑的可能是真的紅。
//! - 要回「沒開機器」之前，記住的答案不算數，重問一次（`settle`）：有人剛按重跑時，清單還列著舊的那筆。
//!
//! 全部只讀。`gh` 自己回錯（斷線、限流、404）照 `retrying` 重試，不當成哪一種。

use super::wait_ci::{Ci, Flows, Newer, Off, judge, judge_except, name, newer, place, word};
use super::{Ctx, Step, broken, gh_json, left};
use crate::github::gh::Gh;
use crate::guard::prints::AGAIN;
use serde_json::Value;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

/// GitHub 沒開始跑一關時那句說明的開頭，與付款失敗、到花費上限那種的開頭。正本在 GitHub（2026-12-24 抄自真的回應，
/// `tests/fixtures/gh/no-machine-annotations.json`）。GitHub 改字時：開頭認不出就照舊退回給 AI，只有後半不同就停下附原文。
const NOT_STARTED: &str = "The job was not started because";
const PAYMENT: &str =
    "The job was not started because recent account payments have failed or your spending limit";

/// `PAYMENT` 那種給人看的講法。
pub(super) const PAID_OUT: &str = "付款失敗或到花費上限";

/// 問過、答案不會再變的，每 15 秒一輪不必重問。
#[derive(Clone, Default)]
pub(super) struct Known {
    /// （版本號, 關號）→ 沒開機器那句說明，`None` 是真的紅。關跑完就不會變、重跑會換新的關號。「正在重跑」會變，不記。
    jobs: BTreeMap<(String, u64), Option<String>>,
    flows: Flows,
}

impl Known {
    /// 清單上這一列是不是算進「沒過」的（`settle` 判紅之後問，要抓紀錄用）：沒開機器的、被較新的一輪蓋掉的都不是。
    pub(super) fn is_red(&self, repo: &str, rows: &[Value], r: &Value, at: &str) -> bool {
        if !matches!(judge(std::slice::from_ref(r)), Ci::Red(_)) {
            return false;
        }
        match (word(r), place(r)) {
            ("CANCELLED", _) => matches!(newer(rows, r, &self.flows), Newer::None),
            ("FAILURE", Some((on, _, job))) if on.eq_ignore_ascii_case(repo) => {
                self.jobs.get(&(at.to_string(), job)) == Some(&None)
            }
            _ => true,
        }
    }

    fn has_off(&self, at: &str) -> bool {
        (self.jobs.iter()).any(|((head, _), said)| head == at && said.is_some())
    }

    /// 忘掉這一版「沒開機器」的答案；真的紅的留著。
    fn forget_off(&mut self, at: &str) {
        (self.jobs).retain(|(head, _), said| head != at || said.is_none());
    }
}

/// 一關紅的到底是哪一種。
enum Asked {
    Red,
    /// 沒開機器，但同一輪已經在重跑了。
    Rerunning,
    /// 沒開機器：GitHub 那句說明。
    Off(String),
}

/// 一輪檢查的結論。這一輪之前就記著「沒開機器」、又判成沒開機器的，忘掉重問一次再算（只重一次）：記住的那筆可能剛被重跑，
/// 拿它往下走會合進正在重跑的一版（`tests/github_local_pass.rs` 留言後變成重跑中那支）。回別種結論的照舊用記住的，不多問。
/// 最後核對留給 GitHub 的那幾關（`left.rs`）；`since` 是這一版從哪一刻開始等，給 0 是不用等。
pub(super) fn settle(
    ctx: &Ctx,
    rows: &[Value],
    at: &str,
    since: i64,
    known: &mut Known,
) -> Result<Ci, Step> {
    let ci = settle_by(&ctx.gh, rows, at, known)?;
    // 留給 GitHub 的那幾關要真的綠；拿掉這行，tests/github_left.rs 會紅。
    Ok(left::check(
        &ctx.gh_order.left,
        ctx.no_checks,
        rows,
        since,
        ci,
    ))
}

/// 同 `settle` 的前半（沒開機器那段），只要 `gh`：工人在 AI 起來之前問最新狀態用（`ci_now.rs`），判法同一份。
pub(super) fn settle_by(gh: &Gh, rows: &[Value], at: &str, known: &mut Known) -> Result<Ci, Step> {
    let had = known.has_off(at);
    let ci = settle_once(gh, rows, at, known)?;
    if had && matches!(ci, Ci::NotStarted(_)) {
        known.forget_off(at);
        return settle_once(gh, rows, at, known);
    }
    Ok(ci)
}

/// `judge` 沒判紅就原樣交回，不多問 GitHub；判紅才逐關問，把沒開機器的拿掉再判一次。
fn settle_once(gh: &Gh, rows: &[Value], at: &str, known: &mut Known) -> Result<Ci, Step> {
    let seen = judge(rows);
    if !matches!(seen, Ci::Red(_)) {
        return Ok(seen);
    }
    // 問到一半斷線就整輪重問：只記一半的話，中間有人按了重跑會看不到。
    let mut now = known.clone();
    let mut runs = BTreeMap::new();
    let (mut off, mut names) = (Vec::new(), Vec::new());
    let (mut said, mut waiting) = (None::<String>, false);
    // 已經有一關真的紅也問完：原因只列真的紅的。
    for (i, r) in rows.iter().enumerate() {
        let asked = ask(gh, r, at, &mut runs, &mut now.jobs)?;
        if !matches!(asked, Asked::Red) || word(r) == "CANCELLED" {
            learn_flows(gh, rows, r, &mut now.flows)?;
        }
        if matches!(asked, Asked::Red) {
            continue;
        }
        off.push(i);
        match (newer(rows, r, &now.flows), asked) {
            // 較新的一輪（付款恢復後另開的）有同一關的結果：看那一列。
            (Newer::SameCheck, _) => {}
            (Newer::None, Asked::Off(text)) => {
                names.push(name(r));
                // 有一關不是付款原因就用它的：那種不能拿這台電腦的結果代替。
                if said.as_deref().is_none_or(is_payment) {
                    said = Some(text);
                }
            }
            _ => waiting = true,
        }
    }
    let left = judge_except(rows, &off, &now.flows);
    *known = now;
    if matches!(left, Ci::Red(_)) {
        return Ok(left);
    }
    Ok(match said {
        Some(said) if is_payment(&said) && (waiting || matches!(left, Ci::Running)) => Ci::Running,
        Some(said) => Ci::NotStarted(Off {
            names,
            said,
            some_green: rows.iter().any(|r| word(r) == "SUCCESS"),
        }),
        None if waiting => Ci::Running,
        None => left,
    })
}

/// 清單上有比這一列新、設定檔名稱一樣的輪時，問清楚各是哪一份設定檔。回應少了那一欄就不記，`newer` 照舊當成沒有較新的一輪。
fn learn_flows(gh: &Gh, rows: &[Value], r: &Value, flows: &mut Flows) -> Result<(), Step> {
    let run_of = |x: &Value| {
        place(x)
            .filter(|(repo, ..)| repo.eq_ignore_ascii_case(gh.repo()))
            .map(|(_, run, _)| run)
    };
    let Some(mine) = run_of(r) else {
        return Ok(());
    };
    let alike = rows
        .iter()
        .filter(|x| x["workflowName"] == r["workflowName"]);
    let runs: BTreeSet<u64> = alike.filter_map(run_of).filter(|n| *n >= mine).collect();
    if runs.len() < 2 {
        return Ok(());
    }
    for run in runs {
        if let Entry::Vacant(new) = flows.entry(run) {
            let v = gh_json(gh.api(&format!("actions/runs/{run}")))?;
            if let Some(id) = v["workflow_id"].as_u64() {
                new.insert(id);
            }
        }
    }
    Ok(())
}

/// 這一關是哪一種。`runs` 是這次判讀裡問過的輪（一輪只問一次）。
fn ask(
    gh: &Gh,
    r: &Value,
    at: &str,
    runs: &mut BTreeMap<u64, Value>,
    known: &mut BTreeMap<(String, u64), Option<String>>,
) -> Result<Asked, Step> {
    let Some((repo, run, job)) = place(r) else {
        return Ok(Asked::Red);
    };
    if word(r) != "FAILURE" || !repo.eq_ignore_ascii_case(gh.repo()) {
        return Ok(Asked::Red);
    }
    let key = (at.to_string(), job);
    if let Some(before) = known.get(&key) {
        return Ok(before.clone().map_or(Asked::Red, Asked::Off));
    }
    let jobs = match runs.entry(run) {
        Entry::Occupied(had) => had.into_mut(),
        Entry::Vacant(new) => {
            let path = format!("actions/runs/{run}/jobs?filter=all&per_page=100");
            new.insert(gh_json(gh.api(&path))?)
        }
    };
    let asked = match look(jobs, job, at) {
        None => {
            let notes = gh_json(gh.api(&format!("check-runs/{job}/annotations")))?;
            match notes.as_array().map(Vec::as_slice) {
                Some([one]) => one["message"]
                    .as_str()
                    .filter(|m| m.starts_with(NOT_STARTED))
                    .map_or(Asked::Red, |m| Asked::Off(m.to_string())),
                _ => Asked::Red,
            }
        }
        Some(other) => other,
    };
    match &asked {
        Asked::Red => known.insert(key, None),
        Asked::Off(text) => known.insert(key, Some(text.clone())),
        Asked::Rerunning => None,
    };
    Ok(asked)
}

/// 只看那一輪的關判得出的部分（檔頭第 2～4 項）；`None` 是看起來沒開機器，要再查說明那句。
fn look(run: &Value, job: u64, at: &str) -> Option<Asked> {
    let jobs = run["jobs"].as_array().map_or(&[][..], Vec::as_slice);
    let attempts: Option<Vec<u64>> = jobs.iter().map(|j| j["run_attempt"].as_u64()).collect();
    let (Some(attempts), Some(me)) = (attempts, jobs.iter().find(|j| j["id"] == job)) else {
        return Some(Asked::Red);
    };
    let no_steps = |j: &Value| j["steps"].as_array().is_some_and(Vec::is_empty);
    let never_ran = me["status"] == "completed"
        && me["conclusion"] == "failure"
        && me["runner_id"] == 0
        && me["head_sha"] == at;
    // 真的跑過而紅的一次：這一關自己有步驟（或少步驟那一欄）也算在內。
    let really_failed = |j: &Value| {
        j["name"] == me["name"]
            && !no_steps(j)
            && (j["conclusion"] == "failure" || j["conclusion"] == "timed_out")
    };
    if run["total_count"] != jobs.len() || !never_ran || jobs.iter().any(really_failed) {
        return Some(Asked::Red);
    }
    if attempts
        .iter()
        .any(|a| Some(*a) > me["run_attempt"].as_u64())
    {
        return Some(Asked::Rerunning);
    }
    None
}

/// 是不是付款失敗、到花費上限那句。
pub(super) fn is_payment(said: &str) -> bool {
    said.starts_with(PAYMENT)
}

/// 停下時那段話要多寫、少寫什麼。沒開機器的在下面 `stopped`，沒有自動檢查的在 `local_pass::Gap::stopped`。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum More {
    /// 有別關真的綠了（`some_green`）才提可以自己合；一關都沒跑過時不寫，免得像是叫人合一份沒檢查過的。
    Usual,
    /// 專案沒有登記檢查腳本。沒開機器時跟 `Usual` 一樣。
    /// `reruns`：這一格登記好之後會自己重跑（合併那格）。
    Unregistered { reruns: bool },
    /// 這台電腦過了，卡在別的（PR 還是草稿、留言沒送出去）：處理好就能往下。沒開機器時跟 `Usual` 一樣。
    Passed,
    /// 這台電腦過了，是 GitHub 的規則不讓合：寫有權限的話可以自己合。
    Rule,
    /// 等檢查那格，手上沒有能用的結果：可能是合併那格檢查沒過退回來的，要說怎麼交給 AI 改。
    NoResult,
    /// 合併那格，主分支併進來的這一版還沒有人檢查過：不提自己合。
    NotChecked,
}

/// 沒開機器時停下的那段話，兩格共用。`why` 是這台電腦的檢查結果為什麼不能代替。
pub(super) fn stopped(number: i64, off: &Off, why: Option<&str>, more: More) -> Step {
    let (cause, fix) = if is_payment(&off.said) {
        (PAID_OUT.to_string(), "到 GitHub 的 Billing 頁處理好付款")
    } else {
        (
            format!("GitHub 的原文：{}", off.said),
            "照 GitHub 那句處理好",
        )
    };
    let why = why.map(|w| format!("{w}\n")).unwrap_or_default();
    let (blame, back) = if more == More::NoResult {
        (
            "",
            "從合併那步退回來、要 AI 改的：按〔送回去修〕，寫上哪裡沒過。不用改的：",
        )
    } else {
        ("，不是程式寫錯，沒有叫 AI 改", "不用按〔送回去修〕。")
    };
    let mut text = format!(
        "PR #{number}：GitHub 沒有開機器跑檢查（{cause}）{blame}：{}。\n\
         {why}{back}{fix}，在 PR 頁的 Checks 按 Re-run jobs，看到檢查開始跑了，再回這裡{AGAIN}，\
         會重看一次檢查，不會直接放過。",
        off.names.join("、")
    );
    if more == More::Rule {
        text.push_str(&format!(
            "你有略過這道規則的權限的話，也可以自己在 GitHub 上合併，再回這裡{AGAIN}。"
        ));
    } else if off.some_green && more != More::NotChecked {
        text.push_str("其他關都過了的話，也可以自己在 GitHub 上合併，再按同一顆。");
    }
    Step::done(broken(text))
}
