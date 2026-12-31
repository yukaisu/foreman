//! 首頁的「小事清單」：AI 做完工作時順便發現、收進清單還沒清掉的。欄位見 `web/format/README.md` 的 `chores`。

use super::job::named;
use crate::store::snap::Snap;
use crate::store::{JobId, Millis, StoreError};
use serde_json::{Value, json};

/// 照專案、號碼排。`job` 有值時 `waits` 是 null：「在哪一批」由畫面組，編號才點得下去。
pub fn chores(s: &Snap, now: Millis) -> Result<Vec<Value>, StoreError> {
    let all = s.chores(now)?;
    let ids: Vec<JobId> = (all.iter())
        .flat_map(|c| c.sources.iter().copied().chain(c.job))
        .collect();
    let heads = s.heads(&ids)?;
    let one = all.iter().map(|c| {
        let from: Vec<Value> = (c.sources.iter())
            .filter_map(|id| named(*id, &heads))
            .collect();
        let job = c.job.and_then(|id| named(id, &heads));
        let waits = job.is_none().then_some(&c.status);
        json!({"id": c.id, "project": c.project, "what": c.what, "from": from, "job": job, "waits": waits})
    });
    Ok(one.collect())
}
