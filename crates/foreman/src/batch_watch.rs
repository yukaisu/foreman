//! 大檢查出錯、合併前的小檢查變慢時首頁看得到：讀定時那支（`scripts/batch-local.mjs`）的紀錄檔，有事就開提醒（`ALERT_BATCH`）。
//!
//! 由控制程式去讀、不等那支來通知：它整個停掉時沒有人會來通知，讀檔才看得出來。要顯示的整句多半由那支寫好放在
//! 紀錄檔的 `alerts`，這裡只多判一則「定時很久沒動靜」（`quiet`）。沒有紀錄檔、檔裡沒有 `at`（沒裝過定時、拿掉了）
//! 八則都收。
//!
//! 直接在巡查那條執行緒讀：本機小檔、跟資料檔同一顆硬碟，資料檔每輪都在讀，它卡住時巡查本來就停了。
//!
//! 重試：讀不了紀錄檔、提醒寫不進去都當成暫時的，`LOOK` 後再試、不設次數上限。只讀一個小檔、寫一列，重做沒有副作用。
//! 讀不了、讀不懂時另外七則不動，連續 `GRACE` 還是這樣才在 `quiet` 那則說。

use crate::read_file::read_regular;
use crate::shipped::Tell;
use crate::store::Millis;
use crate::taipei;
use serde_json::Value;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 這種提醒的 `subject`。前七個是紀錄檔 `alerts` 的鍵（跟 `batch-local.mjs` 的 `ALERTS` 同一份），最後一個是這裡判的。
pub const KEYS: [&str; 8] = [
    "result", "untested", "late", "stuck", "offline", "minutes", "slow", "quiet",
];
/// 定時超過這麼久沒動就算停了。跟 `batch.mjs` 的 `STALE_MIN` 同一個數字。
pub const STALE_MIN: i64 = 90;
/// 多久看一次。定時 10 分鐘才寫一次，30 秒夠快；什麼時候改：讀它拖慢巡查時。
pub const LOOK: Duration = Duration::from_secs(30);
/// 過期或讀不懂要連續看到這麼久才說：剛開機、剛睡醒時定時還沒來得及跑。定時每 10 分鐘一次，20 分鐘夠它跑到。
pub const GRACE: Duration = Duration::from_secs(20 * 60);
/// 紀錄檔最多讀多大。平常不到 20 KB，多半是小檢查最近 40 輪各花幾分鐘。
const MAX_BYTES: u64 = 64 << 10;

/// 紀錄檔現在的樣子。
enum Record {
    /// 沒裝定時：八則都收。
    Off,
    Seen {
        at: Millis,
        alerts: [Option<String>; 7],
        unknown: Vec<String>,
    },
}

/// 一則提醒這次要交什麼：`None` 不交（不收也不開），`Some(None)` 收，`Some(Some(原文))` 開。
type Want = Option<Option<String>>;

/// 巡查用的那一塊。
pub struct BatchWatch {
    /// `None`：資料檔不在預設位置（測試環境、測試），不看這台的大檢查。
    file: Option<PathBuf>,
    next: Option<Instant>,
    /// 從什麼時候起一直是過期或讀不懂的。
    bad_since: Option<Instant>,
    /// 上次交出去的八則，照 `KEYS`；`None` 是這次開著還沒交過（關著時好了的，舊的那則要收）。
    told: [Want; 8],
    /// 上次印的行，一樣就不再印。
    said: Vec<String>,
}

impl BatchWatch {
    pub fn new(file: Option<PathBuf>) -> BatchWatch {
        BatchWatch {
            file,
            next: None,
            bad_since: None,
            told: Default::default(),
            said: Vec::new(),
        }
    }

    /// 控制程式每一輪叫這支，回要印的行。`now` 是現在幾點，`at` 是量間隔用的。
    pub fn patrol(&mut self, now: Millis, at: Instant, tell: Tell) -> Vec<String> {
        if self.next.is_some_and(|t| at < t) {
            return Vec::new();
        }
        let Some(file) = self.file.clone() else {
            return Vec::new();
        };
        self.next = Some(at + LOOK);
        let mut lines = Vec::new();
        let want: [Want; 8] = match read(&file) {
            Ok(Record::Off) => {
                self.bad_since = None;
                std::array::from_fn(|_| Some(None))
            }
            Ok(Record::Seen {
                at: seen,
                alerts,
                unknown,
            }) => {
                if !unknown.is_empty() {
                    lines.push(format!(
                        "大檢查的紀錄檔有不認得的提醒，沒顯示：{}",
                        unknown.join("、")
                    ));
                }
                let quiet = if now.saturating_sub(seen) > STALE_MIN * 60_000 {
                    self.lasted(at).then(|| Some(stopped(seen)))
                } else {
                    self.bad_since = None;
                    Some(None)
                };
                let mut alerts = alerts.into_iter();
                std::array::from_fn(|_| match alerts.next() {
                    Some(text) => Some(text),
                    None => quiet.clone(),
                })
            }
            Err(why) => {
                lines.push(format!("讀不了大檢查的紀錄檔：{why}"));
                let mut want: [Want; 8] = Default::default();
                want[7] = self.lasted(at).then(|| Some(unreadable(&file)));
                want
            }
        };
        for ((told, want), subject) in self.told.iter_mut().zip(want).zip(KEYS) {
            let Some(open) = want else { continue };
            if told.as_ref() == Some(&open) {
                continue;
            }
            // 沒寫進去的不記成交過，下次再交。
            match tell(subject, open.clone()) {
                Ok(()) => *told = Some(open),
                Err(why) => lines.push(why),
            }
        }
        lines.dedup();
        if lines == self.said {
            return Vec::new();
        }
        self.said.clone_from(&lines);
        lines
    }

    /// 過期、讀不懂是不是已經連續看到 `GRACE` 了。
    fn lasted(&mut self, at: Instant) -> bool {
        at.duration_since(*self.bad_since.get_or_insert(at)) >= GRACE
    }
}

/// 一律帶日期：這句會留在畫面上好幾天，過了半夜字不能變。
fn stopped(seen: Millis) -> String {
    format!(
        "看大檢查結果的定時從 {} 起沒動靜，現在不知道大檢查好不好。\
         請編輯器裡的 AI 看 systemctl --user status foreman-batch.timer。",
        taipei::day_clock(seen)
    )
}

fn unreadable(file: &Path) -> String {
    format!(
        "大檢查的紀錄檔讀不懂，現在不知道大檢查好不好。請編輯器裡的 AI 看 {}，刪掉它、下一次定時會重建。",
        file.display()
    )
}

/// 讀紀錄檔；讀不了、讀不懂回原因。
fn read(file: &Path) -> Result<Record, String> {
    let bytes = match read_regular(file, MAX_BYTES) {
        Ok((bytes, _)) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Record::Off),
        Err(e) if e.kind() == ErrorKind::InvalidData => return Err("超過 64 KB".to_string()),
        Err(e) => return Err(e.to_string()),
    };
    let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let top = value.as_object().ok_or("最外層不是物件")?;
    let Some(at) = top.get("at") else {
        return Ok(Record::Off);
    };
    let at = at.as_i64().ok_or("at 不是整數")?;
    let (mut alerts, mut unknown) = (<[Option<String>; 7]>::default(), Vec::new());
    if let Some(all) = top.get("alerts") {
        for (key, text) in all.as_object().ok_or("alerts 不是物件")? {
            let Some((slot, _)) = alerts.iter_mut().zip(KEYS).find(|(_, k)| k == key) else {
                unknown.push(key.clone());
                continue;
            };
            let text = text
                .as_str()
                .ok_or_else(|| format!("alerts.{key} 不是文字"))?;
            // 空的寫不進提醒那張表，當沒有。
            *slot = Some(text.to_string()).filter(|t| !t.trim().is_empty());
        }
    }
    Ok(Record::Seen {
        at,
        alerts,
        unknown,
    })
}
