//! `foreman job new <步驟表> --project … --title … [--stream 主線] [--moved-from 舊線代號] [--now] [--given 名字=值]…
//! [--after 編號]… [--not-before 時間]`：開一件工作。
//!
//! 開出來停著：還沒決定哪週做、還沒開始，要 `job start` 才動；帶 `--now` 直接放本週並開始，
//! 開工作與開始是同一次寫入，開始那步出錯就整件不開。
//! `--after`、`--not-before` 是開始前要等的：按過開始後（含 `--now`），要等的都做完、時間也到了，
//! 巡查才讓它真的開始。`+2h` 這種從現在算，印的「2 小時後」用同一個現在，所以一定印得跟寫的一樣。

use super::args::{NewCmd, NotBefore};
use super::{Ctx, open_reader, report, text};
use crate::cmd_table::{print_problems, read_under, say};
use crate::store::writer::Writer;
use crate::store::{By, JobId, Millis, NewJob, Opening, Words};
use foreman_core::snapshot;
use foreman_core::table::{FactType, Table, Value};
use std::collections::BTreeMap;
use std::path::Path;

pub fn run(ctx: &Ctx, cmd: NewCmd) -> u8 {
    let NewCmd {
        table,
        project,
        title,
        given,
        stream,
        moved_from,
        now,
        after,
        not_before,
    } = cmd;
    let table_path = table.as_path();
    let at = super::now();
    let not_before = match not_before {
        None => None,
        Some(NotBefore::At(t)) => Some(t),
        Some(NotBefore::In(d)) => match at.checked_add(d) {
            Some(t) => Some(t),
            None => {
                eprintln!("--not-before 太久了，算不出是什麼時候");
                return 2;
            }
        },
    };
    // 在碰任何檔之前擋：主線、舊線代號空白什麼都不建。
    let Ok(stream) = words(stream.as_deref(), "主線名不能是空白") else {
        return 2;
    };
    let Ok(moved_from) = words(moved_from.as_deref(), "舊線代號不能是空白") else {
        return 2;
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
        moved_from,
        opening: if now {
            Opening::StartNow
        } else {
            Opening::Undecided
        },
        stream,
        by: By::Cli,
    };
    let opened = writer.handle().open_job(new);
    let wait = waits(&after, not_before, at);
    match opened {
        Ok(id) if now => {
            // 先放掉寫入的那一支再讀回：讀的那一層開的是另一條只能讀的連線。
            drop(writer);
            let back = open_reader(&ctx.db).and_then(|r| match r {
                Some(r) => r.job(id),
                None => Ok(None),
            });
            say(&text::opened_now(
                id,
                &title,
                back,
                wait.as_deref(),
                &ctx.cmd(&format!("show {id}")),
            ));
            0
        }
        Ok(id) => {
            let wait = wait.map(|w| format!("；開始前{w}")).unwrap_or_default();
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

/// 選填的一段字：沒給是 `Ok(None)`；給了但是空白，印 `blank` 那句、回 `Err`（呼叫的一方回結束碼 2）。
fn words(raw: Option<&str>, blank: &str) -> Result<Option<Words>, ()> {
    match raw.map(Words::new) {
        None => Ok(None),
        Some(Some(w)) => Ok(Some(w)),
        Some(None) => {
            eprintln!("{blank}");
            Err(())
        }
    }
}

/// 照表宣告的型別轉：bool 收 true／false、int 收整數。名字表裡沒有、或轉不過去的，原樣當字串放進去，
/// 由開工作那一層回「給的資料不對」——判斷給得對不對只有那一處。
fn typed(table: &Table, given: &[(String, String)]) -> BTreeMap<String, Value> {
    given
        .iter()
        .map(|(name, raw)| (name.clone(), typed_one(Some(table), name, raw)))
        .collect()
}

/// 一筆資料照表宣告的型別轉（`job new --given`、`job give` 共用）。表讀不回來、名字沒宣告、轉不過去的
/// 原樣當字串，由照表那段回「不對」。
pub fn typed_one(table: Option<&Table>, name: &str, raw: &str) -> Value {
    let ty = table.and_then(|t| t.facts.get(name)).map(|f| f.ty);
    let value = match ty {
        Some(FactType::Bool) => raw.parse::<bool>().ok().map(Value::Bool),
        Some(FactType::Int) => raw.parse::<i64>().ok().map(Value::Int),
        Some(FactType::String) | None => None,
    };
    value.unwrap_or_else(|| Value::Str(raw.to_string()))
}
