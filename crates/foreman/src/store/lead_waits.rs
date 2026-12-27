//! 統籌工作的 AI 看完時一起交的「改底下的工作要等誰」：逐筆驗過、照寫的順序改，一筆不合就回原因，由 `lead_add.rs` 整批退掉。
//!
//! 刻意這樣，改之前先讀：
//! - 這裡只查「在不在底下」與寫法；先後本身的規則（開始了沒、互相等、等過的被放棄後至少留一件）只有 `rearrange.rs` 的 `plan_wait` 一份。
//! - 等的是外面的工作：還沒做完的拿不掉，多半是使用者特地排的；已經放棄的可以，不然那件永遠停著，AI 怎麼寫都不收。
//! - 照順序改、不自動重排：要對調兩件，先寫「不等」的那筆；反了會被「互相等」擋下。教 AI 怎麼寫的時候要講明照順序。
//!
//! 規矩一條一種測試在 `tests/lead_waits.rs`。

use super::lead_add::{Named, No, REASON, WAITS, named, no, nth, quote, reason, under, waitable};
use super::leftovers::unstopped;
use super::rearrange::wait_by_lead;
use crate::store::{JobId, Millis, StoreError};
use foreman_core::decide::ChildSpec;
use rusqlite::Transaction;

/// 清單裡是改先後的那種，寫在種類那一欄。步驟表的名字只收小寫英文、數字、`-`，不會撞名。
pub const CHANGE_KIND: &str = "改先後";
/// 一次最多改幾筆。沒有量過；歷史常寫「一次最多改」而那幾筆真的都要，就調大。
/// 題目檔（`tables/prompts/lead-wake.md`）還沒教改先後；教的時候要寫同一個數字，並補測試比對。
pub const CHANGE_EACH: usize = 10;

const JOB: &str = "工作";
const NOT: &str = "不等";
pub const CHANGE_FIELDS: [&str; 4] = [JOB, WAITS, NOT, REASON];

pub(super) fn is_change(spec: &ChildSpec) -> bool {
    spec.table.trim() == CHANGE_KIND
}

/// 照清單改先後；`opened` 是同一次剛加的那幾件。不合的那筆回原因，前面改的由呼叫的一方退掉。
pub(super) fn change_all(
    tx: &Transaction,
    now: Millis,
    lead: (JobId, i64),
    specs: &[&ChildSpec],
    opened: &[JobId],
) -> Result<(), No> {
    if specs.len() > CHANGE_EACH {
        let n = specs.len();
        return no(format!("一次最多改 {CHANGE_EACH} 筆先後，這次 {n} 筆"));
    }
    let mut seen: Vec<JobId> = Vec::new();
    for (i, spec) in specs.iter().enumerate() {
        let job = job_of(spec);
        let which = match &job {
            Ok(job) => format!("（工作 {job}）"),
            Err(_) => String::new(),
        };
        let done = job.and_then(|job| {
            if let Some(first) = seen.iter().position(|j| *j == job) {
                return no(format!("同一件只能寫一筆，第 {} 筆寫過了", first + 1));
            }
            seen.push(job);
            change_one(tx, now, lead, job, spec, opened)
        });
        done.map_err(|e| match e {
            No::Rule(why) => {
                // 跟「加工作」共用的句子接在「第 N 件」後面，開頭是「的」。
                let why = why.strip_prefix('的').unwrap_or(&why);
                No::Rule(format!("改先後第 {} 筆{which}：{}", i + 1, unstopped(why)))
            }
            file => file,
        })?;
    }
    Ok(())
}

/// 要改哪一件：一個編號。
fn job_of(spec: &ChildSpec) -> Result<JobId, No> {
    let all = named(JOB, spec.facts.get(JOB))?;
    match &all.into_iter().collect::<Result<Vec<_>, _>>()?[..] {
        [] => no(format!("沒寫「{JOB}」")),
        [Named::Id(id)] => Ok(*id),
        _ => no(format!("「{JOB}」只能寫一個工作編號")),
    }
}

fn change_one(
    tx: &Transaction,
    now: Millis,
    lead: (JobId, i64),
    job: JobId,
    spec: &ChildSpec,
    opened: &[JobId],
) -> Result<(), No> {
    if let Some(other) = (spec.facts.keys()).find(|k| !CHANGE_FIELDS.contains(&k.as_str())) {
        let all = CHANGE_FIELDS.join("、");
        return no(format!("寫了不收的欄位「{}」，只收 {all}", quote(other)));
    }
    let why = reason(&spec.facts)?;
    if under(tx, lead, job)?.is_none() {
        return no("它不在底下");
    }
    let mut after = Vec::new();
    for one in named(WAITS, spec.facts.get(WAITS))? {
        after.push(match one? {
            Named::Id(id) => waitable(tx, lead, id)?,
            Named::New(k, wrote) => match nth(opened, k) {
                Some(id) => id,
                None => {
                    let n = opened.len();
                    return no(format!("要等「{}」，這次只加 {n} 件", quote(&wrote)));
                }
            },
        });
    }
    let mut not_after = Vec::new();
    for one in named(NOT, spec.facts.get(NOT))? {
        let id = match one? {
            Named::Id(id) => id,
            Named::New(_, wrote) => {
                return no(format!("「{NOT}」只能寫編號，不能寫「{}」", quote(&wrote)));
            }
        };
        if under(tx, lead, id)?.is_none() && !given_up(tx, id)? {
            return no(format!("不等工作 {id}，它不在底下，已經放棄的才拿得掉"));
        }
        not_after.push(id);
    }
    if after.is_empty() && not_after.is_empty() {
        return no(format!("「{WAITS}」與「{NOT}」至少要寫一個"));
    }
    wait_by_lead(tx, now, job, &after, &not_after, &why).map_err(|e| match e {
        StoreError::RearrangeRefused { why, .. } => No::Rule(why),
        StoreError::Db(_) | StoreError::Io(_) => No::File(e),
        e => No::Rule(format!("改不成：{e}")),
    })
}

fn given_up(tx: &Transaction, id: JobId) -> Result<bool, No> {
    let sql = "SELECT EXISTS (SELECT 1 FROM jobs WHERE id = ?1 AND status = 'cancelled')";
    Ok(tx.query_row(sql, [id], |r| r.get(0))?)
}
