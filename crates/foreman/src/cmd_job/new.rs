//! `foreman job new <步驟表> --project … --title … [--stream 主線] [--given 名字=值]… [--after 編號]…
//! [--not-before 時間]`：開一件工作。
//!
//! 開出來停著：還沒決定哪週做、還沒開始，要 `job start` 才動。`--after`、`--not-before` 是開始前要等的：
//! 按過開始後，要等的都做完、時間也到了，巡查才讓它真的開始。
//! `+2h` 這種從現在算，印的「2 小時後」用同一個現在，所以一定印得跟寫的一樣。

use super::args::NotBefore;
use super::text;
use super::{Ctx, report};
use crate::cmd_table::{print_problems, read_under, say};
use crate::store::writer::Writer;
use crate::store::{JobId, Millis, NewJob, Opening as Place, Words};
use foreman_core::snapshot;
use foreman_core::table::{FactType, Table, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// 指令給的、開工作要用的。
pub struct Opening {
    pub project: String,
    pub title: String,
    pub given: Vec<(String, String)>,
    pub stream: Option<String>,
    pub after: Vec<JobId>,
    pub not_before: Option<NotBefore>,
}

pub fn run(ctx: &Ctx, table_path: &Path, o: Opening) -> u8 {
    let Opening {
        project,
        title,
        given,
        stream,
        after,
        not_before,
    } = o;
    let now = super::now();
    let not_before = match not_before {
        None => None,
        Some(NotBefore::At(at)) => Some(at),
        Some(NotBefore::In(d)) => match now.checked_add(d) {
            Some(at) => Some(at),
            None => {
                eprintln!("--not-before 太久了，算不出是什麼時候");
                return 2;
            }
        },
    };
    // 在碰任何檔之前擋：主線空白什麼都不建。
    let stream = match stream.as_deref().map(Words::new) {
        None => None,
        Some(Some(w)) => Some(w),
        Some(None) => {
            eprintln!("主線名不能是空白");
            return 2;
        }
    };
    let text = match std::fs::read_to_string(table_path) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("讀不到 {}：{e}", table_path.display());
            return 2;
        }
    };
    // 提示詞與腳本的路徑相對於表所在的資料夾，跟查表同一套讀法。
    let dir = table_path.parent().unwrap_or(Path::new(""));
    let (snapshot, frozen) = match snapshot::freeze(&text, &|rel| read_under(dir, rel)) {
        Ok(pair) => pair,
        Err(problems) => {
            print_problems(&problems);
            return 1;
        }
    };
    if let Some(parent) = ctx.db.parent().filter(|p| !p.as_os_str().is_empty())
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        eprintln!("建不了放資料檔的資料夾 {}：{e}", parent.display());
        return 2;
    }
    let writer = match Writer::open(&ctx.db, super::clock()) {
        Ok(w) => w,
        Err(e) => return report(ctx, &e),
    };
    let new = NewJob {
        project,
        title: title.clone(),
        snapshot,
        given: typed(&frozen.table, &given),
        after: after.clone(),
        not_before,
        moved_from: None,
        opening: Place::Undecided,
        stream,
    };
    match writer.handle().open_job(new) {
        Ok(id) => {
            let wait = waits(&after, not_before, now)
                .map(|w| format!("；開始前{w}"))
                .unwrap_or_default();
            say(&format!(
                "開好了：工作 {id}「{title}」，還沒決定哪週做、還沒開始{wait}（第 1 版）。要它動：{}",
                ctx.cmd(&format!("start {id} --seen 1"))
            ));
            0
        }
        Err(e) => report(ctx, &e),
    }
}

/// 「要等工作 1、3 做完、最早 2 小時後」；兩樣都沒有回 `None`。重複的編號只印一次。
fn waits(after: &[JobId], not_before: Option<Millis>, now: Millis) -> Option<String> {
    let mut ids: Vec<JobId> = after.to_vec();
    ids.sort_unstable();
    ids.dedup();
    let mut parts = Vec::new();
    if !ids.is_empty() {
        let ids: Vec<String> = ids.iter().map(|i| format!("工作 {i}")).collect();
        parts.push(format!("要等{} 做完", ids.join("、")));
    }
    if let Some(at) = not_before {
        parts.push(text::earliest(now, at));
    }
    (!parts.is_empty()).then(|| parts.join("、"))
}

/// 照表宣告的型別轉：bool 收 true／false、int 收整數。名字表裡沒有、或轉不過去的，原樣當字串放進去，
/// 由開工作那一層回「給的資料不對」——判斷給得對不對只有那一處。
fn typed(table: &Table, given: &[(String, String)]) -> BTreeMap<String, Value> {
    given
        .iter()
        .map(|(name, raw)| {
            let ty = table.facts.get(name).map(|f| f.ty);
            let value = match ty {
                Some(FactType::Bool) => raw.parse::<bool>().ok().map(Value::Bool),
                Some(FactType::Int) => raw.parse::<i64>().ok().map(Value::Int),
                Some(FactType::String) | None => None,
            };
            (
                name.clone(),
                value.unwrap_or_else(|| Value::Str(raw.clone())),
            )
        })
        .collect()
}
