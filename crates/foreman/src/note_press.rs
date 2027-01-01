//! 記下的事的三顆按鈕按下去做什麼：〔記下〕（B01 `note_add`）、〔移除〕（B48 `note_delete`）、〔取回〕（B48 `note_restore`）。
//! 由 `web/press/outer.rs` 轉過來；收不收、寫什麼都在 `store/notes.rs`，這裡只讀送出的內容。
//! 三顆都不屬於哪件工作：`job`、`version`、`check` 都是 null，是哪一條放在 `input.note`。

use crate::store::notes::{DROPPED_ON_WEB, NoteDone, NoteRefusal, NoteWrite};
use crate::store::writer::Handle;
use crate::store::{By, StoreError};
use crate::web::press::outer::Outer;
use serde_json::Value;

/// 這三顆送什麼（抄格式說明動作表那幾列，`tests/web_press_table.rs` 對回正本）。
pub const ROWS: &[Outer] = &[
    Outer {
        button: "B01",
        action: "note_add",
        check_fields: &[],
        input: &["text", "project"],
    },
    Outer {
        button: "B48",
        action: "note_delete",
        check_fields: &[],
        input: &["note"],
    },
    Outer {
        button: "B48",
        action: "note_restore",
        check_fields: &[],
        input: &["note"],
    },
];

/// 沒做成的原因。
#[derive(Debug)]
pub enum Bad {
    /// 送出的內容少了欄位、型別不對；字串給人看。
    Sent(&'static str),
    /// 規則不收（`store/notes.rs`）。
    Refused(NoteRefusal),
    Store(StoreError),
}

/// 做一筆，成功回寫到的那一條的編號。`project` 沒帶或是 null 是不分專案。
pub fn press(h: &Handle, action: &str, input: &Value) -> Result<i64, Bad> {
    let by = By::Web;
    let note = || {
        input["note"]
            .as_i64()
            .ok_or(Bad::Sent("送出內容缺少項目編號"))
    };
    let w = match action {
        "note_add" => {
            let Some(text) = input["text"].as_str() else {
                return Err(Bad::Sent("送出內容缺少要記錄的文字"));
            };
            let project = match &input["project"] {
                Value::Null => None,
                Value::String(p) => Some(p.clone()),
                _ => return Err(Bad::Sent("送出內容的專案格式錯誤")),
            };
            let text = text.to_string();
            NoteWrite::Add { text, project, by }
        }
        "note_delete" => NoteWrite::Drop {
            note: note()?,
            why: DROPPED_ON_WEB.to_string(),
            by,
        },
        "note_restore" => NoteWrite::Restore { note: note()?, by },
        _ => return Err(Bad::Sent("記下的事不支援此動作")),
    };
    match h.note(w).map_err(Bad::Store)? {
        NoteDone::Done(id) => Ok(id),
        NoteDone::Refused(why) => Err(Bad::Refused(why)),
    }
}
