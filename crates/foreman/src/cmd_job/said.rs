//! `foreman job said <編號> [--file <檔>]`：使用者對一件工作說過的話分成哪一種，與還沒分的有哪幾句。
//!
//! 編輯器裡的 AI 分，引的是不是他的原話、改不改得了由資料檔那層核（`store/sorted.rs`），這裡讀檔與挑字。
//! 檔的寫法照舊看板，一行一句；舊看板一行可以引兩段，這裡不收：存的一列只放一段，要引兩段就寫兩行。
//! 接手內容（`takeover.rs`）最前面印的是同一份清單（`list`）。

use super::{Ctx, clock, open_reader, report};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::store::codes::label;
use crate::store::read::Reader;
use crate::store::sorted::{Entry, Sentence, SortLine, short_quote};
use crate::store::{JobId, Read, StoreError};
use crate::taipei::day_clock;
use crate::typed;
use foreman_core::said::{DEEP, KNOWN, SETTLED, SORTS, TALKING, plain};
use std::path::Path;

/// 接手時最多印幾條：定了的、懂到哪的、還沒分的。
const SETTLED_MAX: usize = 10;
const LEVEL_MAX: usize = 12;
const LOOSE_MAX: usize = 10;

pub fn run(ctx: &Ctx, job: JobId, file: Option<&Path>) -> u8 {
    let Some(file) = file else {
        return show(ctx, job);
    };
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("讀不到 {}：{e}", file.display());
            return 2;
        }
    };
    let lines = match parse(text.trim_start_matches('\u{feff}')) {
        Ok(lines) => lines,
        Err(why) => {
            eprintln!("{why}");
            return 2;
        }
    };
    let door = Door::open_existing(&ctx.db, clock());
    let alone = matches!(door, Ok(Door::Own(_)));
    let done = door.and_then(|d| d.sort_said(job, lines));
    let name = name(ctx, job);
    match done {
        Ok(d) => {
            let left = match d.talking {
                0 => String::new(),
                n => format!("還在談 {n} 件，談定之前不能合併。"),
            };
            let (new, old) = (d.added, d.changed);
            say(&format!(
                "記好了：工作 {name} 新分 {new} 句，改了 {old} 條。{left}"
            ));
            if d.taken.agreed || d.taken.halted {
                say("先前答應的合併收回了，談定後要他自己再按一次〔合併〕。");
            }
            // 收得掉那支程式的是控制程式。
            if d.taken.halted && alone {
                say("控制程式沒開，正在合的可能停不下來：看一下 PR 合掉了沒。");
            }
            0
        }
        Err(e @ StoreError::NoReply { .. }) => {
            let look = ctx.cmd(&format!("said {name}"));
            eprintln!("{e}；先 {look} 看有沒有進去，再決定要不要重送");
            super::code(&e)
        }
        Err(e) => report(ctx, &e),
    }
}

/// 給人看的編號；讀不到就用數字。
fn name(ctx: &Ctx, job: JobId) -> String {
    let read = open_reader(&ctx.db).ok().flatten();
    let read = read.and_then(|r| r.job(job).ok().flatten());
    match read {
        Some(Read::Ok(r)) => label(job, r.row.code.as_deref()),
        Some(Read::Unreadable(u)) => label(job, u.code.as_deref()),
        None => job.to_string(),
    }
}

fn show(ctx: &Ctx, job: JobId) -> u8 {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => return super::no_db(job),
        Err(e) => return report(ctx, &e),
    };
    match reader.job(job) {
        Ok(Some(_)) => {}
        Ok(None) => return report(ctx, &StoreError::NoSuchJob(job)),
        Err(e) => return report(ctx, &e),
    }
    let made = reader.sorted(job).and_then(|entries| {
        let loose = loose_here(&reader, job, &name(ctx, job))?;
        Ok(list(&entries, &loose, true))
    });
    match made {
        Ok(lines) => {
            if lines.is_empty() {
                say("還沒有分過，也沒有還沒分的話。");
            }
            lines.iter().for_each(|l| say(l));
            0
        }
        Err(e) => report(ctx, &e),
    }
}

/// 還沒分的：〔對話〕裡的，加上這段編輯器對話裡從談到這件起他打的。
pub fn loose_here(reader: &Reader, job: JobId, name: &str) -> Result<Vec<Sentence>, StoreError> {
    let talk = typed::read(typed::my_talk().as_deref());
    let here = talk.about(&[name.to_string()]);
    reader.unsorted(job, &talk, here)
}

/// 一行一句：`- 「原話」→ 定了：白話一句`、`- 「原話」→ 定了 S2`（可以再接「：新的白話」）、`- 「原話」→ 隨口`。
pub fn parse(text: &str) -> Result<Vec<SortLine>, String> {
    let mut out = Vec::new();
    for (line, raw) in (1..)
        .zip(text.lines())
        .filter(|(_, l)| !l.trim().is_empty())
    {
        let row = read_line(line, raw.trim()).ok_or_else(|| {
            let kinds: Vec<&str> = SORTS.iter().map(|(_, name)| *name).collect();
            let start: String = raw.trim().chars().take(60).collect();
            format!(
                "第 {line} 行看不懂：{start}\n一行一句：- 「原話」→ <{}>，後面接「：白話一句」（新的一條）或「 S編號」（改分好的那條）",
                kinds.join("|")
            )
        })?;
        if let Some(why) = row.trouble() {
            return Err(format!("第 {line} 行：{why}"));
        }
        out.push(row);
    }
    if out.is_empty() {
        return Err("這份檔是空的，沒有東西可以分".to_string());
    }
    Ok(out)
}

fn read_line(line: usize, raw: &str) -> Option<SortLine> {
    let rest = raw.strip_prefix('-')?.trim_start().strip_prefix('「')?;
    // 原話裡可能也有「」→」：認第一個後面接得上種類的。
    let (quote, kind, rest) = rest.match_indices('」').find_map(|(at, close)| {
        let after = rest[at + close.len()..].trim_start().strip_prefix('→')?;
        let after = after.trim_start();
        let kind = SORTS.iter().find(|(_, name)| after.starts_with(name))?;
        Some((&rest[..at], kind.0, after[kind.1.len()..].trim_start()))
    })?;
    if quote.trim().is_empty() {
        return None;
    }
    let (on, rest) = match rest.strip_prefix('S') {
        None => (None, rest),
        Some(rest) => {
            let end = rest.find(|c: char| !c.is_ascii_digit());
            let (n, rest) = rest.split_at(end.unwrap_or(rest.len()));
            (Some(n.parse().ok()?), rest.trim_start())
        }
    };
    let gist = match rest {
        "" => None,
        _ => Some(rest.strip_prefix(['：', ':'])?.trim().to_string()),
    };
    Some(SortLine {
        line,
        quote: quote.to_string(),
        kind: kind.to_string(),
        on,
        gist,
    })
}

/// 分好的與還沒分的，印成幾行；都沒有是空的。`full`：全部列、不截短。每行縮排，抄了什麼都不會被當成接手內容自己的那幾行。
pub fn list(entries: &[Entry], loose: &[Sentence], full: bool) -> Vec<String> {
    let mut out = Vec::new();
    let of = |kind: &str| {
        entries
            .iter()
            .filter(|e| e.kind == kind)
            .collect::<Vec<_>>()
    };
    let quoted = |text: &str| {
        if full { plain(text) } else { short_quote(text) }
    };
    let over = |rows: usize, max: usize| if full { 0 } else { rows.saturating_sub(max) };
    let mut part = |title: &str, rows: Vec<&Entry>, skip: usize| {
        if !rows.is_empty() {
            out.push(title.to_string());
        }
        for e in &rows[skip..] {
            let (at, quote) = (day_clock(e.said_at), quoted(&e.quote));
            out.push(format!("  S{} {}（{at}「{quote}」）", e.n, plain(&e.gist)));
        }
        if skip > 0 {
            out.push(format!("  還有 {skip} 條比較早的"));
        }
    };
    part(
        "還在談（先跟他談定，不要自己照做；有這幾件就不能合併）",
        of(TALKING),
        0,
    );
    // 兩種合起來算最近幾條。
    let mut level: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.kind == DEEP || e.kind == KNOWN)
        .collect();
    let early: Vec<&Entry> = level.drain(..over(level.len(), LEVEL_MAX)).collect();
    for (kind, title) in [
        (DEEP, "要講透（講清楚，不要一句帶過）"),
        (KNOWN, "已經懂（一句帶過）"),
    ] {
        let skip = early.iter().filter(|e| e.kind == kind).count();
        part(title, of(kind), skip);
    }
    let settled = of(SETTLED);
    let skip = over(settled.len(), SETTLED_MAX);
    part("定了", settled, skip);
    if !loose.is_empty() {
        out.push(format!("還沒分的 {} 句：", loose.len()));
        let max = if full { usize::MAX } else { LOOSE_MAX };
        for s in loose.iter().take(max) {
            let at = match s.src.starts_with("chat:") {
                true => format!("〔對話〕{}", day_clock(s.at)),
                false => day_clock(s.at),
            };
            out.push(format!("  （{at}）{}", quoted(&s.text)));
        }
        if loose.len() > max {
            out.push(format!("  還有 {} 句", loose.len() - max));
        }
    }
    out
}
