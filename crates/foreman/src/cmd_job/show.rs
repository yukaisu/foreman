//! `foreman job show <編號>`：看一件工作放在哪、停在哪、每一步的經過。只讀，不搶鎖。

use super::text::{self, Steps};
use super::{Ctx, no_db, open_reader, report};
use crate::cmd_table::say;
use crate::store::read::Reader;
use crate::store::{Read, StoreError, Unreadable};
use foreman_core::place::Place;
use foreman_core::table::{FactSource, Value};

pub fn run(ctx: &Ctx, job: i64) -> u8 {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => return no_db(job),
        Err(e) => return report(ctx, &e),
    };
    let read = match reader.job(job) {
        Ok(Some(Read::Ok(read))) => *read,
        Ok(Some(Read::Unreadable(u))) => return unreadable(ctx, &reader, &u),
        Ok(None) => return report(ctx, &StoreError::NoSuchJob(job)),
        Err(e) => return report(ctx, &e),
    };
    let history = match reader.history(job) {
        Ok(h) => h,
        Err(e) => return report(ctx, &e),
    };
    let (row, table) = (&read.row, read.table.as_ref());
    let steps = Steps::new(table);
    let now = super::now();

    say(&format!(
        "工作 {job}「{}」：{}，{}（第 {} 版）",
        row.title,
        text::place(row.place),
        text::status(&row.job.status, &steps),
        row.version
    ));
    // 做完、取消的工作讀的那一層不讀回步驟表。
    let name = table.map_or("（工作已結束，不讀回）", |t| t.name.as_str());
    let mut head = vec![
        format!("專案 {}", row.project),
        format!("步驟表 {name}"),
        format!("開於 {}", text::ago(now, row.created_at)),
    ];
    head.extend(
        row.waiting_since
            .map(|at| format!("從{}開始等你", text::ago(now, at))),
    );
    say(&head.join(" · "));

    // 開工作時給的，與之後算出來、補上的分開印；表讀不回來時分不出來，全部算一起。
    let given_here = |name: &str| {
        table.is_none_or(|t| {
            t.facts
                .get(name)
                .is_none_or(|f| f.source == FactSource::Given)
        })
    };
    let facts = |given: bool| {
        let list: Vec<String> = row
            .job
            .facts
            .iter()
            .filter(|(k, _)| given_here(k) == given)
            .map(|(k, v)| format!("{k} = {}", value(v)))
            .collect();
        list.join("、")
    };
    let given = facts(true);
    say(&format!(
        "開工作時給的資料：{}",
        if given.is_empty() { "沒有" } else { &given }
    ));
    let later = facts(false);
    if !later.is_empty() {
        say(&format!("之後算出來或補上的資料：{later}"));
    }

    if history.is_empty() {
        say("歷史：還沒有");
    } else {
        say("歷史（誰按的：指令／網頁／程式）：");
        for h in &history {
            say(&format!(
                "{:>4}  {}  {}  {}",
                h.seq,
                text::ago(now, h.at),
                text::actor(&h.actor),
                text::note(&h.note, &steps)
            ));
        }
    }
    let finished = matches!(row.place, Place::Done | Place::Dropped);
    if !row.started && !finished {
        let start = ctx.cmd(&format!("start {job} --seen {}", row.version));
        say(&format!("還沒按開始。要它動：{start}"));
    }
    0
}

/// 讀不出來的工作：印存著的那幾欄與原因，歷史讀得到就照印（格子只印序號）。結束碼 1。
fn unreadable(ctx: &Ctx, reader: &Reader, u: &Unreadable) -> u8 {
    say(&format!(
        "工作 {}「{}」：讀不出來，去處存的是 {}（第 {} 版）",
        u.id, u.title, u.place, u.version
    ));
    say(&format!("原因：{}", u.error));
    say(&format!(
        "專案 {} · 開於 {}",
        u.project,
        text::ago(super::now(), u.created_at)
    ));
    match reader.history(u.id) {
        Ok(history) => {
            let steps = Steps::new(None);
            for h in &history {
                let note = text::note(&h.note, &steps);
                say(&format!("{:>4}  {}  {note}", h.seq, text::actor(&h.actor)));
            }
        }
        Err(e) => return report(ctx, &e),
    }
    1
}

fn value(v: &Value) -> String {
    match v {
        Value::Bool(b) => b.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Str(s) => format!("{s:?}"),
    }
}
