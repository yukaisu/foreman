//! 一件工作在看板上那張卡：是哪一種、放哪一欄、AI 寫的說明。給網頁的 `card`（格式說明「`card`」那節）。
//! 規則在 `foreman_core::card`，這裡只把資料檔讀出來的東西交給它。

use crate::store::JobId;
use crate::store::Read;
use crate::store::snap::{Head, Side, WaitNow};
use crate::web::data::named;
use foreman_core::card::{self, Card};
use foreman_core::decide::Status;
use foreman_core::place::Place;
use foreman_core::said::CARD;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// `written` 是 AI 最後一次寫的說明；沒寫過就只有類型與欄，字都是空的。
/// `state` 是畫面落在哪一組（`web/data/sort.rs`）。讀不出來的工作是 null。
pub fn of(
    read: &Read,
    side: &Side,
    written: Option<&Card>,
    state: Option<&str>,
    heads: &BTreeMap<JobId, Head>,
) -> Value {
    let Read::Ok(r) = read else {
        return Value::Null;
    };
    let (row, table) = (&r.row, r.table.as_ref());
    let kind = row.work_type.as_deref();
    let not_begun =
        matches!(row.place, Place::Undecided | Place::Later) || state == Some("not_started");
    let column = table.and_then(|t| card::column(t, &row.job, kind, not_begun));
    // 核准與執行開始比歷史第幾筆，不比時間：同一次寫入的時間一樣。
    // 找不到寫卡那次執行開始那筆（只有手改的資料），當成最前面：核准過就算過期。
    let wrote = side.lines.iter().find(|l| l.name == CARD);
    let from = wrote.and_then(|l| side.entered.get(&l.run)).copied();
    let approved_since = side.approved.is_some_and(|seq| seq > from.unwrap_or(0));
    let words = written.cloned().unwrap_or_default();
    let words = card::shown(table, &row.job, words, approved_since);
    let finished =
        matches!(row.job.status, Status::Done | Status::Cancelled) || row.place == Place::Dropped;
    let mut out = json!({
        "type": kind,
        "column": column.map(|(c, _)| c),
        "guessed": column.is_some_and(|(_, guessed)| guessed),
        "incomplete": words.incomplete,
        "wait": side.wait.as_ref().map(|w| wait(w, heads)),
        "came_from": row.came_from.and_then(|id| named(id, heads)),
        // 做完、放棄的不畫優先：資料檔裡那列留著也不再排電腦。
        "priority": side.priority.is_some() && !finished,
        "due": side.due,
        "behind": side.behind,
    });
    for (key, text) in words.each() {
        out[key] = json!(text);
    }
    out
}

/// 在等什麼（格式說明「`card`」那節的 `wait`）。
fn wait(w: &WaitNow, heads: &BTreeMap<JobId, Head>) -> Value {
    let (what, until, job) = w.on.parts();
    json!({
        "kind": w.on.code(),
        "what": what,
        "until": until,
        "job": job.and_then(|id| named(id, heads)),
        "set_by": if w.picked.is_some() { "option" } else { "you" },
        "picked": w.picked,
        "since": w.since,
        "met_at": w.met_at,
        "held_by": w.held_by,
    })
}
