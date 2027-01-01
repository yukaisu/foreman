//! 一件工作在本週的哪一組（畫面 `state`）。順序就是格式說明「foreman 的情況對到哪」那張表由上往下，
//! 先對到先算；`tests/web_fixtures_store.rs` 拿那張表逐列對。讀不出來的那一列在 `job.rs`（它沒有狀態可看）。

use crate::store::snap::SnoozeRow;
use crate::store::{Millis, Readable};
use foreman_core::decide::Status;
use foreman_core::needs_you::YouKind;
use foreman_core::place::Place;

/// `ai_running` 是 AI 現在在不在（不知道是 `None`），`snoozed` 是晚點提醒還算不算數。
/// `parked` 是放著等（有 `waits` 那一列），停在哪一關都算在等。不在本週、也沒在等的回 `None`。
pub fn state(
    r: &Readable,
    ai_running: Option<bool>,
    snoozed: bool,
    parked: bool,
    now: Millis,
) -> Option<&'static str> {
    if parked {
        return Some("waiting");
    }
    if r.row.place != Place::ThisWeek {
        return None;
    }
    if !r.row.started {
        return Some("not_started");
    }
    if let Some(you) = &r.you {
        return Some(match you.need.kind() {
            // 另一個 AI 還在查這次停下、查完可能由程式自己處理：先放在做組，不算等你、不送通知（`checkup::hidden_until`）。
            // 排在晚點提醒前面：查的期間本來就不吵你。
            _ if you.checking(now) => "checking",
            _ if snoozed => "snoozed",
            YouKind::Failed => "failed",
            _ => "needs_you",
        });
    }
    // 停在收尾：程式合併了，等人把剩下的事談完。不放 `finished`：每週收工會想收它，資料檔會擋。
    if r.wrap_up.is_some() {
        return Some("waiting");
    }
    // 不寫 `_`：狀態多一種時這裡編不過，逼著想清楚它在哪一組。
    Some(match r.row.job.status {
        // 走到這裡的 `waiting_you` 只有標「等你按開始」的關卡（其他都有 `you`）。
        Status::WaitingYou { .. } | Status::Halted { .. } => "not_started",
        Status::Running { .. } if ai_running == Some(false) => "ai_gone",
        Status::Running { .. } | Status::Ready { .. } | Status::WaitingChildren { .. } => "working",
        Status::Pending => "waiting",
        Status::Done => "finished",
        // 取消的去處一定是放棄（資料檔擋著），到不了這裡。
        Status::Cancelled => return None,
    })
}

/// 晚點提醒還算不算數：選時間的看到了沒，選「有新動靜再說」的看按下之後這件變過沒。
pub fn snoozing(z: &SnoozeRow, changed_at: Millis, now: Millis) -> bool {
    match z.until {
        Some(until) => until > now,
        None => changed_at <= z.pressed_at,
    }
}
