//! `open-branch`：核准計畫後那一格。抓最新的主分支、從它開工作分支、記 `refs/foreman/base`，AI 那份整個換新
//! （計畫階段 AI 留下的檔不會混進實作；位置不變，同一段對話接得下去）。
//!
//! 分支名 `foreman/<月日>-<工作編號>`（台北時間的開工作那一格開始那天，使用者 12-17 選甲），開頭跟舊工具的不同。
//! 撞到遠端已有的（重建過資料檔、編號重來）就接 `-2`、`-3`。名字以控制程式那份現在切在哪條為準，不另外存：
//! 切到分支之後、記 `base` 之前被砍，重來時沿用現在這條。
//!
//! 分支開過、`base` 卻不見（`open.rs` 的 `lost_base`）：停下，不從頭開；附一行補回來的指令，記號清不掉時改寫要先處理哪個位置。
//!
//! 分支開過了（`base` 在）：
//! - 第一次開分支還沒做完（`refs/foreman/branch-done` 不在：記完 `base`、換新 AI 那份之前被砍）：換新、不留舊的
//!   （計畫階段的草稿本來就要丟）。
//! - 做完過、又走回這一格（改版或退回把工作退到開分支之前）：只把 AI 那份換成分支現況；工作分支上已經有提交、
//!   或 AI 那份有還沒取回的改動（實作做到一半被退回）、或取回存好提交還沒推進分支，舊的改名留著不刪。拿掉後一個條件，
//!   tests/workspace_git.rs「再走回開分支，沒取回的改動留著」那列會紅。
//!
//! 合併那格重跑檢查被砍、測試把控制程式那份切走時，先換回工作分支（`rerun_mark.rs`）：不換的話 AI 那份會換成別條的內容。

use super::super::Mark;
use super::super::message::{ProgramOrder, ProgramOutcome};
use super::open::{base_gone, fetch_main, lost_base};
use super::{broken, need, rerun_mark};
use crate::store::{JobId, Millis};
use crate::workspace::git::{Git, clear_locks};
use crate::workspace::{
    REF_AI_HEAD, REF_BASE, REF_BRANCH_DONE, ai_has_unsaved, branch, git_dir, head, main_ref,
    read_ref, renew_ai, set_ref,
};
use std::collections::BTreeMap;

/// 工作分支名的開頭。舊工具的分支是 `feat/`、`fix/` 這類，用不同開頭分得出是誰開的。
pub const PREFIX: &str = "foreman/";

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ws = match need(order) {
        Ok(ws) => ws,
        Err(o) => return Ok(o),
    };
    let (control, ai, p) = (&ws.control, &ws.ai, &ws.project);
    if !git_dir(control).is_dir() {
        return Ok(broken(
            "還沒有控制程式那份：步驟表在開分支之前要有開資料夾那格（open-workspace）",
        ));
    }
    let tag = format!("r{}", order.run);
    clear_locks(&git_dir(control))?;
    if let Some(why) = rerun_mark::undo_or_say(control)? {
        return Ok(broken(why));
    }
    if let Some(base) = read_ref(control, REF_BASE)? {
        let done = read_ref(control, REF_BRANCH_DONE)?.is_some();
        let now = head(control)?;
        // 取回存好提交、分支還沒推進就被退回來（ai-head 跑在分支前面）：實作只在那顆提交與 AI 那份裡，也要留。
        let ahead = read_ref(control, REF_AI_HEAD)?.is_some_and(|h| h != now);
        let keep = now != base || (done && (ahead || ai_has_unsaved(control, ai)?));
        renew_ai(control, ai, &tag, keep, mark)?;
        if !done {
            set_ref(control, REF_BRANCH_DONE, &base)?;
        }
        return Ok(passed());
    }
    if lost_base(control)? {
        return Ok(broken(base_gone(control, &p.branch)));
    }
    fetch_main(control, &p.branch)?;
    mark("branch:fetched")?;
    let name = match branch(control)?.filter(|b| b.starts_with(PREFIX)) {
        Some(b) => b,
        None => free_name(control, &first_name(order.started_at, order.job))?,
    };
    Git::local(control)
        .args(["checkout", "-q", "-f", "-B", &name])
        .arg(main_ref(&p.branch))
        .run()?;
    mark("branch:checked-out")?;
    set_ref(control, REF_BASE, &head(control)?)?;
    mark("branch:base")?;
    renew_ai(control, ai, &tag, false, mark)?;
    set_ref(control, REF_BRANCH_DONE, &head(control)?)?;
    Ok(passed())
}

fn passed() -> ProgramOutcome {
    ProgramOutcome::Passed {
        facts: BTreeMap::new(),
        pr: None,
    }
}

/// 還沒撞名的分支名。改這裡或 `free_name` 的接法，`named_for` 要一起改。
fn first_name(started_at: Millis, job: JobId) -> String {
    format!("{PREFIX}{}-{job}", month_day(started_at))
}

/// 只看名字，認這條分支是不是工作 `job` 開的（`foreman/<月日>-<工作編號>`，撞名時多 `-2`）。控制程式那份不在、
/// 沒切在工作分支上，讀不到自己的分支名時用；放棄後的收尾也拿它認有沒有開過分支（認錯只會停下、不刪）。重建過資料檔、編號重來的舊分支分不出來。
/// 跟上面的命名對不上時 tests/drop_tidy.rs、tests/workspace_cleanup.rs「控制程式那份不在」那幾列會紅。
pub(super) fn named_for(name: &str, job: JobId) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let Some(rest) = name.strip_prefix(PREFIX) else {
        return false;
    };
    let mut parts = rest.split('-');
    parts
        .next()
        .is_some_and(|day| day.len() == 4 && digits(day))
        && parts.next() == Some(job.to_string().as_str())
        && parts.next().is_none_or(digits)
        && parts.next().is_none()
}

/// `base` 沒被遠端（沒遠端時是你本機的 repo）用掉就用它，用掉了接 `-2`、`-3`…
fn free_name(control: &std::path::Path, base: &str) -> Result<String, String> {
    let out = Git::remote(control)
        .args(["ls-remote", "--heads", "origin"])
        .arg(format!("refs/heads/{base}*"))
        .run()?;
    let taken: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split('\t').nth(1))
        .filter_map(|r| r.strip_prefix("refs/heads/"))
        .map(str::to_string)
        .collect();
    let mut name = base.to_string();
    let mut n = 1;
    while taken.contains(&name) {
        n += 1;
        name = format!("{base}-{n}");
    }
    Ok(name)
}

/// 台北時間的月日（`1217`）。
fn month_day(at: Millis) -> String {
    let days = (at + 8 * 3_600_000).div_euclid(86_400_000);
    // 從 1970-01-01 起的天數換成年月日（Howard Hinnant 的 civil_from_days）。
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{m:02}{d:02}")
}
