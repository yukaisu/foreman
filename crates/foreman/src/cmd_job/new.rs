//! `foreman job new <步驟表> --project … --title … [--stream 主線] [--moved-from 舊線代號] [--now] [--given 名字=值]…`：
//! 開一件工作。
//!
//! 開出來停著：還沒決定哪週做、還沒開始，要 `job start` 才動；帶 `--now` 直接放本週並開始，
//! 開工作與開始是同一次寫入，開始那步出錯就整件不開。

use super::args::NewCmd;
use super::{Ctx, open_reader, report, text};
use crate::cmd_table::{print_problems, read_under, say};
use crate::store::writer::Writer;
use crate::store::{By, NewJob, Opening, Words};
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
    } = cmd;
    let table_path = table.as_path();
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
        after: Vec::new(),
        not_before: None,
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
                &ctx.cmd(&format!("show {id}")),
            ));
            0
        }
        Ok(id) => {
            say(&format!(
                "開好了：工作 {id}「{title}」，還沒決定哪週做、還沒開始（第 1 版）。要它動：{}",
                ctx.cmd(&format!("start {id} --seen 1"))
            ));
            0
        }
        Err(e) => report(ctx, &e),
    }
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
