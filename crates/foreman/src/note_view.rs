//! 記下的事給網頁的長相：整包的 `notes`（還在清單上的）與 `notes_dropped`（三天內劃掉的），見格式說明「記下的事」。
//! 讀與規則在 `store/notes.rs`，這裡只組 JSON。

use crate::store::notes::NoteRow;
use crate::store::snap::Snap;
use crate::store::{Millis, StoreError};
use serde_json::{Value, json};

/// 還在清單上的，新記的在前。每則都能劃掉（B48）；〔開成工作〕還沒接，AI 也還沒猜要併進哪件（`guess` 一律 null）。
pub fn open(s: &Snap) -> Result<Vec<Value>, StoreError> {
    Ok(s.notes()?.iter().map(|n| {
        json!({
            "id": n.id, "source": n.source, "text": n.text, "title": n.title, "project": n.project,
            "at": n.at, "stream": n.stream, "guess": null, "buttons": {"B48": {"can": true}},
        })
    }).collect())
}

/// 三天內劃掉、還拿得回來的，最近劃掉的在前。
pub fn dropped(s: &Snap, now: Millis) -> Result<Vec<Value>, StoreError> {
    Ok(s.notes_dropped(now)?.iter().map(dropped_one).collect())
}

fn dropped_one(n: &NoteRow) -> Value {
    json!({
        "id": n.id, "text": n.text, "title": n.title, "project": n.project, "at": n.at,
        "dropped_at": n.dropped_at, "buttons": {"B48": {"can": true}},
    })
}
