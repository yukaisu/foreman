//! `fake-wait`：在背景照腳本等幾毫秒再交「過」，測試背景程式格子用（巡查不等它、砍掉重開接得回）。
//! 腳本是 `{"ms": 等幾毫秒}`，沒寫 `script` 等於 `{"ms": 0}`。不碰外面，重做無妨。

use super::Mark;
use super::message::{ProgramOrder, ProgramOutcome};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitScript {
    #[serde(default)]
    ms: u64,
}

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let text = order.script.as_ref().map_or("{}", |s| s.text.as_str());
    let script: WaitScript = match serde_json::from_str(text) {
        Ok(s) => s,
        Err(e) => {
            return Ok(ProgramOutcome::Broken {
                reason: format!("fake-wait 的腳本讀不懂：{e}"),
                doubt: None,
            });
        }
    };
    std::thread::sleep(Duration::from_millis(script.ms));
    mark("fake-wait:waited")?;
    Ok(ProgramOutcome::Passed {
        facts: BTreeMap::new(),
        pr: None,
    })
}
