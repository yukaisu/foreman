//! 程式格子：照動作名做，回一件要送給資料檔的事。
//!
//! 先查跟做寫在同一個函式：被砍掉重開時，外面可能已經做了、資料檔還沒記，
//! 同一把鑰匙做過就不再做。鑰匙是「工作:格子名:第幾次進這一格」，不用執行編號：
//! 沒做完再試時執行編號會換、第幾次進來不變，外面上一次可能其實做完了，用執行編號就查不到。
//! 退回後再進這一格才是新的一次、新鑰匙（該再做一次）。
//! 格子用名字不用序號：工作換到步驟表新版後格子位置會動，用序號同一個動作會被當成沒做過。

use super::outside::Outside;
use crate::store::JobId;
use foreman_core::criteria::Report;
use foreman_core::decide::{ChildSpec, Event};
use foreman_core::table::Value;
use serde::Deserialize;
use std::collections::BTreeMap;

/// 格子 `script` 指的檔：表裡寫的路徑與凍結的內容。
#[derive(Debug, Clone, Copy)]
pub struct Script<'a> {
    pub path: &'a str,
    pub text: &'a str,
}

/// 做名字是 `id` 那格的動作 `action`。回要送給資料檔的事；外面出錯回錯誤（這一輪不送事，下一輪再來）。
/// 還沒有程式的動作回「沒做完」，工作停下等你（可以按再試）。
pub fn run(
    outside: &mut impl Outside,
    action: &str,
    job: JobId,
    id: &str,
    run: u64,
    entry: u32,
    script: Option<Script>,
) -> Result<Event, String> {
    match action {
        "fake-external" => {
            let key = format!("{job}:{id}:{entry}");
            // 先查：被砍重來時同一把鑰匙已經做過就不再做。拿掉這一行 engine_crash 第 2 種交界與 run_kill 都紅。
            if !outside.done(&key)? {
                outside.record(&key)?;
            }
            Ok(Event::Passed {
                run,
                facts: BTreeMap::new(),
                children: None,
                report: Report::default(),
            })
        }
        // 不碰外面，重做無妨，不查流水帳。
        "fake-facts" => Ok(fake_facts(run, script)),
        other => Ok(Event::Broken {
            run,
            reason: format!("動作 {other} 還沒有程式"),
        }),
    }
}

/// `fake-facts` 的腳本：一個 JSON，兩個鍵都可以省略，多了別的鍵算讀不懂。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactsScript {
    #[serde(default)]
    facts: BTreeMap<String, Value>,
    #[serde(default)]
    children: Option<Vec<ChildSpec>>,
}

/// 照抄腳本交回資料與子工作清單；沒寫 `script` 等於 `{}`。交的跟表對不上由 `decide` 判成沒做完，這裡不另判。
/// 讀不懂回「沒做完」，原因寫哪個檔、哪裡讀不懂。
fn fake_facts(run: u64, script: Option<Script>) -> Event {
    let text = script.map_or("{}", |s| s.text);
    match serde_json::from_str::<FactsScript>(text) {
        Ok(s) => Event::Passed {
            run,
            facts: s.facts,
            children: s.children,
            report: Report::default(),
        },
        Err(e) => Event::Broken {
            run,
            reason: format!(
                "fake-facts 的腳本 {} 讀不懂：{e}",
                script.map_or("", |s| s.path)
            ),
        },
    }
}
