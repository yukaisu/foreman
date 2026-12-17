//! `fake-facts`：照抄腳本交回資料與子工作清單，測試用。不碰外面，重做無妨，不查流水帳。

use super::{Done, Turn};
use crate::engine::outside::Outside;
use foreman_core::criteria::Report;
use foreman_core::decide::{ChildSpec, Event};
use foreman_core::table::Value;
use serde::Deserialize;
use std::collections::BTreeMap;

/// 腳本：一個 JSON，兩個鍵都可以省略，多了別的鍵算讀不懂。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactsScript {
    #[serde(default)]
    facts: BTreeMap<String, Value>,
    #[serde(default)]
    children: Option<Vec<ChildSpec>>,
}

/// 沒寫 `script` 等於 `{}`。交的跟表對不上由 `decide` 判成沒做完，這裡不另判。
/// 讀不懂回「沒做完」，原因寫哪個檔、哪裡讀不懂。
pub fn run(_outside: &mut dyn Outside, turn: &Turn) -> Result<Done, String> {
    let run = turn.run;
    let text = turn.script.map_or("{}", |s| s.text);
    let event = match serde_json::from_str::<FactsScript>(text) {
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
                turn.script.map_or("", |s| s.path)
            ),
        },
    };
    Ok(event.into())
}
