//! 進度格：一件工作在進度條上走到哪一段（畫面 `progress` 的 `{track, at}`）。
//!
//! 只看凍結的步驟表與工作狀態算：步驟表每一格可以標「算進度條哪一段」（格式 2 的 `progress`），
//! 照工作現在停在哪一格查那一格標的段。不看去處（哪些去處要把進度格清空，由組畫面資料那層決定）。
//!
//! 刻意這樣，改之前先讀：
//! - 停的那格沒標時往前找最近有標的一格，前面都沒有才往後找：步驟表的格子通常比進度段多
//!   （寫程式後面接一格跑測試），沒標的跟著前一段算，進度條不會在那格突然消失。
//! - 做完的畫全滿（那組最後一段），取消的不畫。
//! - 段的順序直接用 `table::PROGRESS_WORK`／`PROGRESS_TOPIC` 的位置，不另抄一份。

use crate::decide::{Job, Status};
use crate::table::{PROGRESS_TOPIC, PROGRESS_WORK, Table};

/// 進度條的兩種：一般工作五段、討論類三段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Track {
    Work,
    Topic,
}

impl Track {
    /// 畫面格式裡 `progress.track` 的寫法。
    pub fn code(self) -> &'static str {
        match self {
            Track::Work => "work",
            Track::Topic => "topic",
        }
    }

    /// 這種進度條由左到右的段。
    pub fn stages(self) -> &'static [&'static str] {
        match self {
            Track::Work => PROGRESS_WORK,
            Track::Topic => PROGRESS_TOPIC,
        }
    }
}

/// 進度格：哪一種進度條、走到第幾段（從 0 算）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub track: Track,
    pub at: usize,
}

/// 這件工作的進度格。表裡沒有任何格子標進度段（格式 1 一律如此）、取消的、
/// 或停的格子序號超出表（只有手改的工作會這樣），回 `None`。
pub fn progress(table: &Table, job: &Job) -> Option<Progress> {
    let first = table.steps.iter().find_map(|s| s.progress.as_deref())?;
    let track = if PROGRESS_WORK.contains(&first) {
        Track::Work
    } else {
        Track::Topic
    };
    // 不寫 `_`：狀態多一種時這裡編不過，逼著想清楚它畫在哪。
    let step = match &job.status {
        Status::Pending => 0,
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => *step,
        Status::Done => {
            return Some(Progress {
                track,
                at: track.stages().len() - 1,
            });
        }
        Status::Cancelled => return None,
    };
    table.steps.get(step)?;
    let before = table.steps[..=step].iter().rev();
    let after = table.steps[step + 1..].iter();
    let word = before.chain(after).find_map(|s| s.progress.as_deref())?;
    let at = track.stages().iter().position(|w| *w == word)?;
    Some(Progress { track, at })
}
