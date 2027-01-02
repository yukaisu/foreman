//! 這台電腦現在擠不擠，與每次執行期間擠了多久：擠的時候做得慢不是工作的錯，時限先停著不算（`engine/mod.rs` 的
//! `check_timeouts`）。同一個判法也給 `worker/queue.rs` 決定下一步現在起還是先等。
//!
//! 看的是 Linux 自己記的：最近一分鐘裡，有百分之幾的時間有程式在等硬碟、等處理器（`/proc/pressure`）。
//! 工作自己把電腦塞滿也算擠，所以不算的時間最多跟時限一樣長：再擠也只是兩倍，一定停得下來。
//! 只加不減：電腦忽忙忽閒時，時限不會來回跳。
//! 量不到（系統沒開、檔壞了）當成不擠，照原本的時限算；是量不到不是不擠，紀錄要說得出來（`cmd_run.rs` 的 `line`）。

use crate::store::{JobId, Millis};
use std::collections::BTreeMap;
use std::path::Path;

/// 正式讀的資料夾。
pub const DIR: &str = "/proc/pressure";

/// 百分比到了就算擠。跟本機大檢查（`scripts/batch-local.mjs` 的 `busy`）同一套，tests/load.rs 對著，改要兩邊一起改。
/// 什麼時候調：控制程式紀錄的「電腦擠」那幾行跟實際感覺對不上時。太鬆最多多等一倍，太緊等於沒做。
pub const IO_BUSY: f64 = 20.0;
pub const CPU_BUSY: f64 = 40.0;

/// 看一次的結果。字串是給人看的：在等什麼、為什麼量不到。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Load {
    Crowded(String),
    Free,
    Unknown(String),
}

/// 現在擠不擠。兩個裡有一個擠就是擠，另一個讀不讀得到都一樣。
pub fn look(dir: &Path) -> Load {
    let mut unknown = None;
    for (file, what, busy) in [("io", "硬碟", IO_BUSY), ("cpu", "處理器", CPU_BUSY)] {
        match last_minute(&dir.join(file)) {
            Ok(share) if share >= busy => return Load::Crowded(format!("等{what} {share:.0}%")),
            Ok(_) => {}
            Err(why) => unknown = Some(why),
        }
    }
    unknown.map_or(Load::Free, Load::Unknown)
}

/// `some … avg60=<百分比> …` 那一格。
pub(crate) fn last_minute(file: &Path) -> Result<f64, String> {
    let at = file.display();
    let text = std::fs::read_to_string(file).map_err(|e| format!("讀不到 {at}：{e}"))?;
    (text.lines())
        .find_map(|l| l.strip_prefix("some "))
        .and_then(|l| l.split(' ').find_map(|x| x.strip_prefix("avg60=")))
        .and_then(|n| n.parse().ok())
        .filter(|n| (0.0..=100.0).contains(n))
        .ok_or_else(|| format!("{at} 的內容看不懂"))
}

/// 每次執行期間電腦擠了多久。只在記憶體裡：控制程式重開時時限的起點本來就重算，一起丟掉剛好一致。
#[derive(Debug, Default)]
pub struct Slack {
    /// 上一輪的時間。
    last: Option<Millis>,
    /// 到現在為止一共擠了多久。
    total: Millis,
    /// 每次執行開始計時的時候，`total` 是多少。
    from: BTreeMap<(JobId, u64), Millis>,
}

impl Slack {
    /// 每輪叫一次：這一輪看到擠，上一輪到現在這一段就算擠。時鐘往回調的那一段當 0。
    pub fn see(&mut self, now: Millis, crowded: bool) {
        if let (true, Some(last)) = (crowded, self.last) {
            self.total += now.saturating_sub(last).max(0);
        }
        self.last = Some(now);
    }

    /// 這次執行有多久不算，最多 `limit`。第一次問的那一刻開始算，所以要從開始計時的那一輪就每輪問。
    pub fn of(&mut self, run: (JobId, u64), limit: Millis) -> Millis {
        let from = *self.from.entry(run).or_insert(self.total);
        (self.total - from).min(limit)
    }

    /// 全部從頭：巡查停過一陣子、時限的起點重算的那一輪，在 `see` 之前叫，停著的那一段才不會算成擠。
    pub fn forget_all(&mut self) {
        *self = Slack::default();
    }

    /// 只留還沒結束的執行。
    pub fn keep(&mut self, open: impl Fn((JobId, u64)) -> bool) {
        self.from.retain(|run, _| open(*run));
    }
}
