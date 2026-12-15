//! `foreman job show <編號>`：看一件工作放在哪、停在哪、每一步的經過。只讀，不搶鎖。

use super::text::{self, Steps};
use super::{Ctx, no_db, open_reader, report};
use crate::cmd_table::say;
use crate::store::read::Reader;
use crate::store::{HistoryRow, JobId, Millis, Read, StoreError, Unreadable};
use foreman_core::decide::{Note, Status};
use foreman_core::place::Place;
use foreman_core::start::Waited;
use foreman_core::table::{FactSource, Table};
use std::collections::BTreeMap;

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
    let row = &read.row;
    // 做完、取消的工作讀的那一層判等你不讀回步驟表（做完的只為進度格讀，讀壞不連累，也不放進 `table`）；
    // 這裡要印格子名，自己補讀一次（只讀）。
    // 讀不回來（凍結的內容壞了、不見了）照印其他欄、格子只印序號並寫原因；資料檔本身出錯照常回報。
    let (finished_table, table_error) = match &read.table {
        Some(_) => (None, None),
        None => match reader.frozen(&row.fingerprint) {
            Ok(f) => (Some(f.table), None),
            Err(e @ (StoreError::BadSnapshot(_) | StoreError::NoSuchSnapshot(_))) => {
                (None, Some(e))
            }
            Err(e) => return report(ctx, &e),
        },
    };
    let table = read.table.as_ref().or(finished_table.as_ref());
    let steps = Steps::new(table);
    let now = super::now();

    // 按過開始、還在等開始的，是在等要等的（下面那行印在等什麼）。
    let status = text::row_status(&row.job.status, row.place, row.started, &steps);
    say(&format!(
        "工作 {job}「{}」：{}，{status}（第 {} 版）",
        row.title,
        text::place_with_reason(row.place, row.dropped_reason.as_deref()),
        row.version
    ));
    if let Some(into) = row.merged_into {
        match merged_line(&reader, into) {
            Ok(line) => say(&line),
            Err(e) => return report(ctx, &e),
        }
    }
    if let Some(e) = &table_error {
        // 外層那句也是「讀不回來」，只印裡面那層原因。
        let why = match e {
            StoreError::BadSnapshot(inner) => inner.to_string(),
            other => other.to_string(),
        };
        say(&format!("（步驟表讀不回來，格子只印序號：{why}）"));
    }
    let name = table.map_or("讀不回來", |t| t.name.as_str());
    let version = match table_version(&reader, name, &row.fingerprint) {
        Ok(v) => v,
        Err(e) => return report(ctx, &e),
    };
    let mut head = vec![
        format!("專案 {}", row.project),
        text::stream(row.stream.as_deref()),
        format!("步驟表 {name}{version}"),
        format!("開於 {}", text::ago(now, row.created_at)),
    ];
    head.extend(
        row.waiting_since
            .map(|at| format!("從 {} 開始等你", text::ago(now, at))),
    );
    say(&head.join(" · "));
    if let Some(from) = &row.moved_from {
        say(&text::moved_from(from));
    }
    if !row.waits.is_empty() || row.not_before.is_some() {
        let waits = match wait_states(&reader, &row.waits) {
            Ok(w) => w,
            Err(e) => return report(ctx, &e),
        };
        say(&text::waits_line(&waits, row.not_before, now));
    }

    // 開工作時給的，與之後算出來、補上的分開印；做完的工作補讀表也失敗時分不出來，全部算一起。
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
            .map(|(k, v)| format!("{k} = {}", text::value(v)))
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
    if let Some(line) = text::criteria_line(&row.job.criteria) {
        say(&format!(
            "{line}；全文見 {}",
            ctx.cmd(&format!("criteria {job}"))
        ));
    }

    let tables = match switched_tables(&reader, &history) {
        Ok(t) => t,
        Err(e) => return report(ctx, &e),
    };
    print_history(&history, table, &tables, now);
    let finished = matches!(row.place, Place::Done | Place::Dropped);
    if !row.started && !finished {
        let start = ctx.cmd(&format!("start {job} --seen {}", row.version));
        say(&format!("還沒按開始。要它動：{start}"));
    }
    0
}

/// 要等的每件現在怎樣（照給的順序）。那件讀不出來算還沒做完；不見了（只有繞過程式刪資料才會）也算還沒做完。
pub fn wait_states(reader: &Reader, ids: &[JobId]) -> Result<Vec<(JobId, Waited)>, StoreError> {
    ids.iter()
        .map(|id| {
            let w = match reader.job(*id)? {
                Some(Read::Ok(r)) => match r.row.job.status {
                    Status::Done => Waited::Done,
                    Status::Cancelled => Waited::Cancelled,
                    _ => Waited::NotYet,
                },
                Some(Read::Unreadable(_)) | None => Waited::NotYet,
            };
            Ok((*id, w))
        })
        .collect()
}

/// 讀不出來的工作：印存著的那幾欄與原因，歷史讀得到就照一般的格式印（格子只印序號）。結束碼 1。
fn unreadable(ctx: &Ctx, reader: &Reader, u: &Unreadable) -> u8 {
    let place = text::stored_place(&u.place, u.dropped_reason.as_deref());
    say(&format!(
        "工作 {}「{}」：{place}，讀不出來（第 {} 版）",
        u.id, u.title, u.version
    ));
    if let Some(into) = u.merged_into {
        match merged_line(reader, into) {
            Ok(line) => say(&line),
            Err(e) => return report(ctx, &e),
        }
    }
    say(&format!("原因：{}", u.error));
    let now = super::now();
    say(&format!(
        "專案 {} · {} · 開於 {}",
        u.project,
        text::stream(u.stream.as_deref()),
        text::ago(now, u.created_at)
    ));
    if let Some(from) = &u.moved_from {
        say(&text::moved_from(from));
    }
    match reader.history(u.id) {
        Ok(history) => print_history(&history, None, &Switched::new(), now),
        Err(e) => return report(ctx, &e),
    }
    1
}

/// 被併進的那件：印那件現在的標題（讀不出來的那件也有標題）。
/// 「那件不在了」照理走不到（`merged_into` 有外鍵），只有繞過程式關掉外鍵刪掉那件才會碰到，不另寫測試。
fn merged_line(reader: &Reader, into: JobId) -> Result<String, StoreError> {
    Ok(match reader.job(into)? {
        Some(Read::Ok(r)) => format!("併進 → 工作 {into}「{}」", r.row.title),
        Some(Read::Unreadable(u)) => format!("併進 → 工作 {into}「{}」", u.title),
        None => format!("併進 → 工作 {into}（那件不在了）"),
    })
}

/// 換過版的工作，歷史裡每一份表：指紋 → （讀回的表，「demo-gates 表第 2 版」）。沒換過是空的。
/// 讀不回來的那份不放表（格子只印序號），照樣有名字。
type Switched = BTreeMap<String, (Option<Table>, String)>;

fn switched_tables(reader: &Reader, history: &[HistoryRow]) -> Result<Switched, StoreError> {
    let mut out = Switched::new();
    for h in history {
        let Note::TableSwitched { from, to, .. } = &h.note else {
            continue;
        };
        for fp in [from, to] {
            if out.contains_key(fp) {
                continue;
            }
            let table = reader.frozen(fp).ok().map(|f| f.table);
            let label = match reader.version_of(fp)? {
                Some((name, v)) => format!("{name} 表第 {v} 版"),
                None => "沒登記的版本".to_string(),
            };
            out.insert(fp.clone(), (table, label));
        }
    }
    Ok(out)
}

/// 歷史從第一筆換版的 `from` 那份表開始印（沒換過就是工作現在那份），遇到換版換成 `to` 那份。
fn print_history(history: &[HistoryRow], current: Option<&Table>, tables: &Switched, now: Millis) {
    if history.is_empty() {
        say("歷史：還沒有");
        return;
    }
    let labels = tables
        .iter()
        .map(|(fp, (_, label))| (fp.clone(), label.clone()))
        .collect();
    let first = history.iter().find_map(|h| match &h.note {
        Note::TableSwitched { from, .. } => Some(tables.get(from).and_then(|(t, _)| t.as_ref())),
        _ => None,
    });
    let mut steps = Steps::with_labels(first.unwrap_or(current), labels);
    say("歷史（誰按的：指令／網頁／程式）：");
    for h in history {
        if let Note::TableSwitched { to, .. } = &h.note {
            steps.switch_to(tables.get(to).and_then(|(t, _)| t.as_ref()));
        }
        say(&format!(
            "{:>4}  {}  {}  {}",
            h.seq,
            text::ago(now, h.at),
            text::actor(&h.actor),
            text::note(&h.note, &steps)
        ));
    }
}

/// 「步驟表 X」後面接的版本：表名發布過才印——現行版、試用版、舊版（附現行是第幾版）、沒登記的版本
/// （發布之前就開的、或用沒發布的內容開的）。表名沒發布過印空字串，跟以前一樣。
fn table_version(reader: &Reader, name: &str, fingerprint: &str) -> Result<String, StoreError> {
    let Some((current, trial)) = reader.table_state(name)? else {
        return Ok(String::new());
    };
    let version = reader
        .version_of(fingerprint)?
        .filter(|(n, _)| n == name)
        .map(|(_, v)| v);
    Ok(match version {
        Some(v) if v == current => format!(" 表第 {v} 版（現行版）"),
        Some(v) if Some(v) == trial => format!(" 表第 {v} 版（試用版）"),
        Some(v) => format!(" 表第 {v} 版（現行是第 {current} 版）"),
        None => format!("（沒登記的版本；現行是第 {current} 版）"),
    })
}
