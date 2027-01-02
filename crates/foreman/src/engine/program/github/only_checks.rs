//! 審程式時只差「檢查有沒有過」的完成條件（派工單的 `waiting`，標了 `by_checks` 的那幾條）：等檢查那格判綠時由這裡回答。
//!
//! 兩邊都過、而且是同一份內容才算達到：GitHub 那邊由 `wait_ci` 判好才叫這裡，這台電腦看最近一次整套檢查，照順序查：
//! 1. 同樣的內容在這台電腦沒過 → 沒過，跟 GitHub 紅一樣退回。
//! 2. 沒有整套過、跑完之後專案重新登記過、或跑的是別的內容 → 停下（`local_pass::usable`）。
//!    那次只查了排版和語法（測試留給 GitHub）或只跑了挑出來的那幾類、GitHub 又全過 → 算測過了，證據寫測試在 GitHub 跑。
//! 3. GitHub 沒有跑（綠是靠這台電腦判的），條件點名的指令卻說是 GitHub 跑到的 → 停下。
//! 4. 其餘 → 標了的那幾條都改成達到，標記留著：合併那格退回這裡時照新的那一版再問一次，不沿用上次的。
//!
//! 等檢查那格先放行、測試要到合併前才在這台跑的（`Stand::Later`）：那格不回答，合併那格這次執行自己合了之後才回答（`after_merge`），
//! 證據照實寫靠 GitHub 全綠還是這台補跑。
//!
//! 保護不到：審的 AI 說「某個檢查會跑到這個指令」是不是真的（README〈AI 逐條判完成條件〉）。

use super::local_pass::{Not, counts, just_failed, usable};
use super::{Ctx, have, short};
use crate::guard::prints::AGAIN;
use foreman_core::criteria::{Check, Judged, RunPlace, Verdict};

/// 使用者自己先在 GitHub 上合併時，收回的那句。
pub(super) const MERGED_FIRST: &str = "這張 PR 已經先在 GitHub 上合併，程式沒有再查";
/// GitHub 沒跑、合併那格才在這台跑測試時，收回的那句。
pub(super) const RUN_AT_MERGE: &str = "GitHub 沒有跑這一版，合併前會在這台跑完";

pub(super) enum Answer {
    /// 都算達到：整份逐條結果。
    Met(Judged),
    /// 同樣的內容在這台電腦沒過，帶還紅的測試名（腳本沒交出結果是空的）。
    Red(Vec<String>),
    /// 查不到：停下的原因。
    Stop(String),
}

/// 見檔頭。`want` 是 PR 現在那一版；`local_only` 是綠燈靠這台電腦判的。
pub(super) fn answer(
    ctx: &Ctx,
    waiting: &Judged,
    want: &str,
    local_only: bool,
) -> Result<Answer, String> {
    if let Some(red) = just_failed(ctx, want)? {
        return Ok(Answer::Red(red.names.clone()));
    }
    let marked = |place: Option<RunPlace>| -> Vec<usize> {
        (waiting.checks.iter().enumerate())
            .filter_map(|(k, c)| Some((k, c.by_checks.as_ref()?)))
            .filter(|(_, b)| place.is_none_or(|p| b.runs.iter().any(|r| r.place == p)))
            .map(|(k, _)| k)
            .collect()
    };
    if !have(&ctx.ws.control, want)? {
        let why = "PR 這一版已經不在這台電腦上，比不了";
        return Ok(Answer::Stop(stopped(&marked(None), why)));
    }
    let local = match usable(ctx, want, None)? {
        Ok(local) => Ok(local),
        // 這台那次只查了排版和語法、或只跑了挑出來的那幾類：GitHub 全過（留給它的每一台都綠，`left.rs`）就是測過了。
        Err(why) if why.partial() && !local_only => Err(why),
        Err(why) => return Ok(Answer::Stop(stopped(&marked(None), why.text()))),
    };
    let on_github = marked(Some(RunPlace::Github));
    if local_only && !on_github.is_empty() {
        let why = "條件點名的指令是靠 GitHub 的自動檢查跑的，這一版 GitHub 沒有跑";
        return Ok(Answer::Stop(stopped(&on_github, why)));
    }
    let at = short(want);
    let github = if local_only {
        format!(
            "等自動檢查過關時的那一版（{at}）GitHub 沒有跑（沒開機器，或專案沒有自動檢查），只看這台電腦"
        )
    } else {
        format!("等自動檢查過關時的那一版（{at}）在 GitHub 全過")
    };
    let seen = match local {
        Ok(local) => format!(
            "檢查全過。{github}；這台電腦對同樣的內容跑過專案登記的檢查，{}。",
            counts(local)
        ),
        Err(Not::OnlyPicked) => {
            format!("檢查全過。{github}，測試在 GitHub 跑；這台電腦只跑了改到的那幾類。")
        }
        Err(_) => format!("檢查全過。{github}，測試在 GitHub 跑；這台電腦只查了排版和語法。"),
    };
    let mut judged = waiting.clone();
    for c in &mut judged.checks {
        if let Some(b) = &c.by_checks {
            c.verdict = Verdict::Met;
            c.evidence = format!("{seen}{}", b.say());
        }
    }
    Ok(Answer::Met(judged))
}

/// 合併那格這次執行自己合的那一版，檢查是靠哪一邊判過的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Relied {
    /// GitHub 全綠（留給它的每一台都綠，`left.rs`）。
    Github,
    /// GitHub 沒跑，這台電腦跑過同樣內容的整套檢查（合併那格補跑的、或先前就跑過的）。
    Here,
}

/// 合併那格這次執行自己合了之後，回答還沒答的那幾條（等檢查那格先放行、合併前才補跑，`Stand::Later`）：
/// 標了只差檢查結果、還不是達到的都改成達到，證據照實寫靠哪一邊。`at` 是合的那一版。都答過了回 `None`，不用交。
/// 一進來就看到已經合了的（使用者自己在 GitHub 合、合完被中斷重來）不叫這裡：看不出當時靠哪一邊，條件留著。
pub(super) fn after_merge(waiting: &Judged, relied: Relied, at: &str) -> Option<Judged> {
    let open = |c: &Check| c.by_checks.is_some() && c.verdict != Verdict::Met;
    if !waiting.checks.iter().any(open) {
        return None;
    }
    let at = short(at);
    let seen = match relied {
        Relied::Github => format!("檢查全過。合併的那一版（{at}）測試在 GitHub 全過。"),
        Relied::Here => format!(
            "檢查全過。合併的那一版（{at}）GitHub 沒有跑，合併前在這台電腦跑完專案登記的檢查。"
        ),
    };
    let mut judged = waiting.clone();
    for c in &mut judged.checks {
        if let Some(b) = &c.by_checks {
            c.verdict = Verdict::Met;
            c.evidence = format!("{seen}{}", b.say());
        }
    }
    Some(judged)
}

/// 等檢查那格這次不回答（使用者自己先在 GitHub 上合併了、GitHub 沒跑要等合併那格補跑）：上次（合併那格退回來之前）答過「達到」的改回看不出來：
/// 那是舊的那一版的結果，留著的話寫交接時會拿它當這一版的。`why` 是為什麼不回答，接在證據最前面。沒有答過的回 `None`，不用交。
pub(super) fn take_back(waiting: &Judged, why: &str) -> Option<Judged> {
    let answered = |c: &Check| c.by_checks.is_some() && c.verdict == Verdict::Met;
    if !waiting.checks.iter().any(answered) {
        return None;
    }
    let mut judged = waiting.clone();
    for c in &mut judged.checks {
        if let Some(b) = &c.by_checks {
            c.verdict = Verdict::CantTell;
            c.evidence = format!("只差檢查有沒有過；{why}。{}", b.say());
        }
    }
    Some(judged)
}

/// 停下的那段話：第幾條、為什麼查不到、可以按什麼。`at` 從 0 算。
fn stopped(at: &[usize], why: &str) -> String {
    let which: Vec<String> = at.iter().map(|k| (k + 1).to_string()).collect();
    format!(
        "完成條件第 {} 條只差檢查有沒有過，但程式查不到這一版的結果：{why}。\n\
         要再檢查一次：按〔送回修正〕，會從寫程式那步重走、重跑檢查。\
         看過改動、確定要合：自己在 GitHub 上合併，再{AGAIN}。",
        which.join("、")
    )
}
