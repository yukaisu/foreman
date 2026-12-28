//! 「避免再犯」那一頁的六顆按鈕按下去做什麼：做成檢查、寫成規則、不要、拿回來、再補答一次、不用補。
//! 由 `web/press/outer.rs` 轉過來；收不收、寫什麼都在 `store/prevent.rs`，這裡只讀送出的內容。
//! 成功回開出來的那件工作的編號（沒開是 `None`）；不收回資料檔那層的錯，送出的內容不完整回那一句。

use crate::store::writer::Handle;
use crate::store::{By, JobId, PreventAct, PreventWrite, RuleAt, StoreError};
use serde_json::Value;

/// 送出的內容少了一格：畫面接錯了才會遇到。
pub enum Bad {
    Sent(&'static str),
    Store(StoreError),
}

pub fn press(h: &Handle, action: &str, check: &Value, input: &Value) -> Result<Option<JobId>, Bad> {
    let what =
        read(action, check, input).ok_or(Bad::Sent("送出的內容沒寫是哪一筆，或少了要填的"))?;
    let act = PreventAct {
        what,
        said: None,
        by: By::Web,
        editor: false,
    };
    h.prevent(act).map(|d| d.opened).map_err(Bad::Store)
}

fn read(action: &str, check: &Value, input: &Value) -> Option<PreventWrite> {
    let text = |k: &str| input[k].as_str().map(str::to_string);
    if let "prevent_again" | "prevent_waive" = action {
        let job = check["owed"].as_i64()?;
        return Some(match action {
            "prevent_again" => PreventWrite::Again { job },
            _ => PreventWrite::Waive { job },
        });
    }
    let (item, rev) = (check["item"].as_i64()?, Some(check["rev"].as_i64()?));
    let project = text("project").filter(|p| !p.is_empty());
    Some(match action {
        "prevent_check" => PreventWrite::Check { item, rev, project },
        "prevent_rule" => PreventWrite::Rule {
            item,
            rev,
            text: text("text")?,
            at: match input["at"].as_str()? {
                "all" => RuleAt::All,
                "project" => RuleAt::Project(project),
                _ => return None,
            },
        },
        "prevent_no" => PreventWrite::No {
            item,
            rev,
            why: text("why")?,
        },
        "prevent_back" => PreventWrite::Back { item, rev },
        _ => return None,
    })
}
