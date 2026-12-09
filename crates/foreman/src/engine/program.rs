//! 程式格子：照動作名做，回一件要送給資料檔的事。
//!
//! 先查跟做寫在同一個函式：被砍掉重開時，外面可能已經做了、資料檔還沒記，
//! 同一把鑰匙做過就不再做。鑰匙是「工作:格子:第幾次進這一格」，不用執行編號：
//! 沒做完再試時執行編號會換、第幾次進來不變，外面上一次可能其實做完了，用執行編號就查不到。
//! 退回後再進這一格才是新的一次、新鑰匙（該再做一次）。

use super::outside::Outside;
use crate::store::JobId;
use foreman_core::decide::Event;
use std::collections::BTreeMap;

/// 做第 `step` 格的動作 `action`。回要送給資料檔的事；外面出錯回錯誤（這一輪不送事，下一輪再來）。
/// 還沒有程式的動作回「沒做完」，工作停下等你（可以按再試）。
pub fn run(
    outside: &mut impl Outside,
    action: &str,
    job: JobId,
    step: usize,
    run: u64,
    entry: u32,
) -> Result<Event, String> {
    match action {
        "fake-external" => {
            let key = format!("{job}:{step}:{entry}");
            // 先查：被砍重來時同一把鑰匙已經做過就不再做。拿掉這一行 engine_crash 第 2 種交界紅。
            if !outside.done(&key)? {
                outside.record(&key)?;
            }
            Ok(Event::Passed {
                run,
                facts: BTreeMap::new(),
                children: None,
            })
        }
        other => Ok(Event::Broken {
            run,
            reason: format!("動作 {other} 還沒有程式"),
        }),
    }
}
