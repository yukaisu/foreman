//! 「避免再犯」那一頁的六顆按鈕按下去做什麼：做成檢查、寫成規則、不要、拿回來、再補答一次、不用補。
//! 由 `web/press/outer.rs` 轉過來；收不收、寫什麼都在 `store/prevent.rs`，這裡只讀送出的內容。
//! 成功回開出來的那件工作的編號（沒開是 `None`）；不收回資料檔那層的錯，送出的內容不完整回那一句。

use crate::store::writer::Handle;
use crate::store::{By, JobId, PreventAct, PreventWrite, RuleAt, StoreError};
use crate::web::press::outer::Outer;
use serde_json::Value;

/// 這六顆送什麼（抄格式說明動作表那幾列，`tests/web_press_table.rs` 對回正本）。按鈕編號固定三碼、空號不多，
/// 照 B47 的先例一個號碼對好幾個動作：B101 是對一筆做決定的四個（`check` 帶那一筆的 `{item, rev}`），
/// B102 是「沒補答到」的兩個（`check` 帶 `{owed}`）。辨認按鍵與防連按都看按鈕加動作。
pub const ROWS: &[Outer] = &[
    row("B101", "prevent_check", &["item", "rev"], &["project"]),
    row(
        "B101",
        "prevent_rule",
        &["item", "rev"],
        &["text", "at", "project"],
    ),
    row("B101", "prevent_no", &["item", "rev"], &["why"]),
    row("B101", "prevent_back", &["item", "rev"], &[]),
    row("B102", "prevent_again", &["owed"], &[]),
    row("B102", "prevent_waive", &["owed"], &[]),
];

const fn row(
    button: &'static str,
    action: &'static str,
    check_fields: &'static [&'static str],
    input: &'static [&'static str],
) -> Outer {
    Outer {
        button,
        action,
        check_fields,
        input,
    }
}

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
        "prevent_check" => PreventWrite::Check {
            item,
            rev,
            project,
            mainline: None,
        },
        "prevent_rule" => PreventWrite::Rule {
            item,
            rev,
            mainline: None,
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
