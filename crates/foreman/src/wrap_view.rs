//! 首頁的「收尾」：還沒談完的塊、最近關掉的（劃掉、記成做好了的）、做完還沒按〔標示已讀〕的工作。欄位見 `web/format/README.md` 的「收尾」。
//! 只組資料、不碰連線，放在網頁後端外面（`web/data/mod.rs` 接上）。

use crate::store::snap::Snap;
use crate::store::{JobId, LeftoverRow, Millis, StoreError};
use serde_json::{Value, json};

/// 最近關掉的（劃掉、記成做好了）留在首頁幾天（使用者定的三天）。還沒談完的塊、還沒看的結果不看這個，一直留著。
const DAYS: i64 = 3;
const DAY: Millis = 86_400_000;

pub fn wrap_up(s: &Snap, now: Millis) -> Result<Value, StoreError> {
    let since = now - DAYS * DAY;
    let blocks = s.blocks()?;
    // 做完的結果沒按〔標示已讀〕就一直留著（`Snap::results`）；`since` 只剩最近關掉的在用。
    let done: Vec<Value> = (s.results(now)?.into_iter())
        .map(|r| {
            let d = r.done;
            let job = d.job;
            // 這件剩下的、還沒有結果的，各在哪一塊。
            let mut left: Vec<i64> = Vec::new();
            for b in &blocks {
                let mine = b.items.iter().filter(|l| l.live && l.from.0 == job);
                left.extend(mine.map(|_| b.id));
            }
            let count = left.len();
            left.dedup();
            let touched = r
                .touched
                .map(|t| json!({"files": t.files, "total": t.total, "said": t.said}));
            json!({
                "job": named(job, &d.title), "project": d.project, "at": d.at, "merged": r.merged,
                "left": count, "blocks": left, "touched": touched,
                "buttons": {"B100": {"can": true, "check": {"job": job}}},
            })
        })
        .collect();
    let blocks: Vec<Value> = (blocks.iter())
        .map(|b| {
            let talk = (b.talk.as_ref()).map(|(note, at)| json!({"note": note, "at": at}));
            let items: Vec<Value> = b.items.iter().map(item).collect();
            json!({
                "id": b.id, "project": b.project, "name": b.name, "why": b.why,
                "alone": b.alone, "talk": talk, "items": items,
            })
        })
        .collect();
    let dropped: Vec<Value> = (s.leftovers_closed(since)?.iter())
        .map(|l| {
            let mut one = item(l);
            // 〔取回〕：真的收不收由寫入那筆判斷，這裡一律畫。關掉的不會還收得了，蓋掉 B98、B99 不會漏。
            one["buttons"] = json!({"B81": {"can": true, "check": {"leftover": l.id}}});
            one
        })
        .collect();
    Ok(json!({"blocks": blocks, "dropped": dropped, "done": done}))
}

fn named(id: JobId, title: &str) -> Value {
    json!({"id": id, "title": title})
}

fn item(l: &LeftoverRow) -> Value {
    let became = l.became_job.as_ref();
    let mut one = json!({
        "id": l.id, "from": named(l.from.0, &l.from.1), "what": l.what, "why": l.why,
        "kind": l.kind, "kind_why": l.kind_why, "advice": l.advice, "state": l.state,
        "you": l.you, "live": l.live,
        "job": became.map(|(id, title)| named(*id, title.as_deref().unwrap_or_default())),
        "how": l.how, "note": l.not_alone.as_ref().or(l.queue.as_ref()).or(l.doubt.as_ref()).or(l.note.as_ref()),
        "buttons": null,
    });
    // 〔標示完成〕〔標示不處理〕：還收得了的才給，真的收不收由寫入那筆判斷。
    if l.can_settle {
        let b = json!({"can": true, "check": {"leftover": l.id}});
        one["buttons"] = json!({"B98": b, "B99": b});
    }
    one
}
