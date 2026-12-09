//! 按過開始的工作能不能真的開始：要等的工作各自結束了沒、最早開始時間到了沒。
//!
//! 只看輸入算答案：要等的各自怎樣、最早時間、現在幾點都由呼叫的一方給。巡查挑該推的、按〔開始〕、
//! 開工作就要開始、資料檔寫入前再驗，四處都問這一個函式，不各寫一套。
//!
//! 刻意這樣，改之前先讀：
//! - 要等的有一件被取消（放棄、併進別件），不管其他還在等的與時間，先回 `Cancelled`：前提多半變了，
//!   停下等你，不自動開始。併進別件也照取消，不改成等它併進的那件。
//! - 要等的那件還在等你、放在「以後」、讀不出來，都算還沒做完，一直等。
//! - 最早時間剛好等於現在算到了（`<=`）。

/// 要等的一件工作現在怎樣。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waited {
    Done,
    Cancelled,
    /// 還沒結束（含讀不出來）。
    NotYet,
}

impl Waited {
    /// 照資料檔 `jobs.status`（狀態種類的代號）轉：`done`、`cancelled` 之外一律還沒結束；讀不出來是 `None`。
    pub fn from_kind(kind: Option<&str>) -> Waited {
        match kind {
            Some("done") => Waited::Done,
            Some("cancelled") => Waited::Cancelled,
            _ => Waited::NotYet,
        }
    }
}

/// 能不能開始。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// 要等的都做完了、時間也到了。
    Go,
    /// 還要等。
    Wait,
    /// 要等的有 `count` 件被取消：停下等你。
    Cancelled { count: u32 },
}

/// 能不能開始。`not_before` 是 `None` 表示隨時。
pub fn gate(waits: &[Waited], not_before: Option<i64>, now: i64) -> Gate {
    let cancelled = waits.iter().filter(|w| **w == Waited::Cancelled).count();
    if cancelled > 0 {
        return Gate::Cancelled {
            count: u32::try_from(cancelled).unwrap_or(u32::MAX),
        };
    }
    let all_done = waits.iter().all(|w| *w == Waited::Done);
    let time_ok = not_before.is_none_or(|t| t <= now);
    if all_done && time_ok {
        Gate::Go
    } else {
        Gate::Wait
    }
}
