//! 「避免再犯」那一頁（`web/prevent.html`）的內容、整包裡的件數、首頁頁尾那句提醒。欄位照格式說明「避免再犯」。
//! 只讀；怎麼寫在 `prevent_press.rs`。放在 `web/` 外面的理由同 `upgrade_view.rs`：網頁後端只接線。

use crate::store::codes::label;
use crate::store::prevent_rows::{Evidence, ItemRow, OwedRow, RULE_MAX, SeenRow, overdue};
use crate::store::snap::Snap;
use crate::store::{JobId, Millis, StoreError};
use crate::web::data::files::listed;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// 每件的產出資料夾；沒記過是 `None`。
type Dirs = BTreeMap<JobId, Option<String>>;

pub fn page(s: &Snap) -> Result<Value, StoreError> {
    let items = s.prevent_items()?;
    let mut with_files = BTreeSet::new();
    for e in items.iter().flat_map(|i| &i.seen).flat_map(|s| &s.evidence) {
        if let Evidence::File { job, .. } = e {
            with_files.insert(*job);
        }
    }
    let mut dirs = Dirs::new();
    for job in with_files {
        dirs.insert(job, s.output_dir(job)?);
    }
    let projects: Vec<String> = s.projects()?.into_iter().map(|p| p.name).collect();
    Ok(json!({
        "items": items.iter().map(|i| item(i, &dirs)).collect::<Vec<_>>(),
        "owed": s.prevent_failed()?.iter().map(owed).collect::<Vec<_>>(),
        "projects": projects,
        "rule_max": RULE_MAX,
    }))
}

/// 整包的 `prevent`：上方入口的件數。
pub fn count(s: &Snap) -> Result<Value, StoreError> {
    Ok(json!({"open": s.prevent_waiting()?.0}))
}

/// 首頁頁尾那句：最久的一筆等滿 7 天才有。現算、不寫進提醒表，審完那一刻就沒了。
pub fn reminder(s: &Snap, now: Millis) -> Result<Option<Value>, StoreError> {
    let waiting = s.prevent_waiting()?;
    let Some((n, days)) = overdue(waiting, now) else {
        return Ok(None);
    };
    Ok(Some(json!({
        "raw": format!("避免再犯有 {n} 筆等你決定，最久的放了 {days} 天"),
        "since": waiting.1,
        "link": "prevent.html",
    })))
}

fn job((id, code): &(JobId, Option<String>)) -> Value {
    json!({"id": id, "code": label(*id, code.as_deref())})
}

fn item(i: &ItemRow, dirs: &Dirs) -> Value {
    let last = i.seen.first();
    let decided = (i.state != "open").then(|| {
        json!({
            "at": i.decided_at, "by_ai": i.by_editor, "said": i.said, "text": i.text,
            "rule_at": i.rule_at, "project": i.project, "job": i.became.as_ref().map(job), "proof": i.proof,
        })
    });
    json!({
        "id": i.id,
        "rev": i.rev,
        "title": i.title,
        "make": i.make,
        "scope": i.scope,
        "state": i.state,
        "times": i.times(),
        "projects": i.projects(),
        "cross": i.seen.iter().any(|s| s.project.is_none()),
        "last": i.last(),
        "waiting_since": i.waiting_since,
        "note": i.note,
        "happened": last.map(|s| &s.happened),
        "evidence": last.map(|s| evidence(s, dirs)),
        "again": i.again,
        "proposal": i.proposal,
        "seen": i.seen.iter().map(|s| seen(s, dirs)).collect::<Vec<_>>(),
        "decided": decided,
        // 收不收由寫入那邊判；這裡跟 `store/prevent.rs` 的 `Back` 同一個條件，畫面才不會畫出按了沒用的。
        "back": i.state == "no" || (i.state == "rule" && i.rule_at.as_deref() == Some("all")),
    })
}

fn seen(s: &SeenRow, dirs: &Dirs) -> Value {
    json!({
        "id": s.id, "at": s.at, "job": s.job.as_ref().map(job), "from": s.from, "project": s.project,
        "title": s.title, "happened": s.happened, "evidence": evidence(s, dirs),
    })
}

/// `{say, url, job, file, gone}`：`url` 是 GitHub 的連結、`job` 是連到哪件工作、`file` 是當證據的檔 `{job, name}`（畫面用 `api/file` 打開）；
/// 三個都沒有的只有字。`gone` 是當證據的檔已經不在了。
fn evidence(s: &SeenRow, dirs: &Dirs) -> Vec<Value> {
    let one = |e: &Evidence| {
        let mut out = json!({"say": null, "url": null, "job": null, "file": null, "gone": false});
        let say = match e {
            Evidence::Setback { job, say } | Evidence::Text { job, say, .. } => {
                out["job"] = json!(job);
                say
            }
            Evidence::Link { url, say } => {
                out["url"] = json!(url);
                say
            }
            Evidence::File { job, name, say } => {
                let dir = dirs.get(job).and_then(Option::as_deref);
                if dir.is_some_and(|d| listed(d, name).is_some()) {
                    out["file"] = json!({"job": job, "name": name});
                } else {
                    out["gone"] = json!(true);
                }
                say
            }
            Evidence::Words { say } => say,
        };
        out["say"] = json!(say);
        out
    };
    s.evidence.iter().map(one).collect()
}

fn owed(o: &OwedRow) -> Value {
    json!({
        "job": job(&(o.job, o.code.clone())),
        "title": o.title,
        "project": o.project,
        "dropped": o.dropped,
        "why": o.why,
    })
}
