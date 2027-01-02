//! `foreman job settled <編號> [--file <檔>]`：使用者談定的事（分成「定了」的）各去了哪裡，與還沒交代的有哪幾條。
//!
//! 編輯器裡的 AI 交代：好幾件工作都要守的寫回主線，只跟這件有關的寫只管這件。核對與寫入在資料檔那層（`store/settled.rs`），
//! 這裡讀檔與挑字。一行一條：`S1、S2 → 寫回主線「主題」：內容`（主題後可接「（換掉舊的）」）、`S3 → 只管這件：理由`。

use super::{Ctx, act, clock, open_reader, report, shell_word};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::store::read::Reader;
use crate::store::sorted::short_quote;
use crate::store::{
    JobId, Lapse, Lapsed, SettledDone, SettledGo, SettledLine, SettledView, StoreError, WrapUp,
};
use crate::taipei::day_clock;
use foreman_core::said::plain;
use std::path::Path;

/// 檔的兩種寫法，看不懂時印。
const HOW: &str = "一行一條：S1、S2 → 寫回主線「主題」：內容（要換掉同主題舊的，主題後面加「（換掉舊的）」）／S3 → 只管這件：理由";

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
    let done = door.and_then(|d| d.settle_to(job, lines));
    let name = super::said::name(ctx, job);
    match done {
        Ok(d) => {
            told(ctx, job, &name, &d);
            0
        }
        Err(e @ StoreError::NoReply { .. }) => {
            let look = ctx.cmd(&format!("settled {name}"));
            eprintln!("{e}；先 {look} 看有沒有進去，再決定要不要重送");
            super::code(&e)
        }
        Err(e) => report(ctx, &e),
    }
}

/// 談定的事還差交代（或停在收尾還在談）時印的那句：補完之後會怎樣（`store/settled.rs` 的 `then`），
/// 還有沒交代的再接交代的整行指令。都不差是 `None`。`job show`、剩事的回話、存完都印這句。
pub fn after(
    ctx: &Ctx,
    reader: &Reader,
    job: JobId,
    wrap: Option<&WrapUp>,
) -> Result<Option<String>, StoreError> {
    let left = reader.settled_left(job)?.len();
    let talking = matches!(wrap, Some(WrapUp::Settled(p)) if p.talking > 0);
    if left == 0 && !talking {
        return Ok(None);
    }
    let then = plain(&reader.settled_then(job)?);
    // 停在看結論那一關、結論那段蓋住全部還沒交代的：按〔收掉〕就寫進去，不叫人先補（先補的話 AI 那一行整行跳過）。
    let closes_all = match reader.settle_at_close(job)? {
        Some(c) => (reader.settled_left(job)?.iter()).all(|e| c.write.contains(&e.n)),
        None => false,
    };
    Ok(Some(match left {
        _ if closes_all => format!("{then}。"),
        0 => format!("{then}。"),
        _ => {
            let name = super::said::name(ctx, job);
            let cmd = ctx.cmd(&format!("settled {name} --file <檔>"));
            format!("{then}。交代：{cmd}")
        }
    }))
}

/// 存好之後印的。
fn told(ctx: &Ctx, job: JobId, name: &str, d: &SettledDone) {
    let line = match &d.line {
        Some(line) => format!("寫回 {line} {} 條", d.main),
        None if d.main > 0 => format!(
            "寫回主線 {} 條（這件還沒有主線，先記在這件上，補上主線之後列進那條）",
            d.main
        ),
        None => "寫回主線 0 條".to_string(),
    };
    let left = match d.left {
        0 => "都交代了。".to_string(),
        n => format!(
            "還有 {n} 條沒交代：{} 看是哪幾條。",
            ctx.cmd(&format!("settled {name}"))
        ),
    };
    say(&format!("記好了：{line}，只管這件 {} 條。{left}", d.here));
    // 交代完讓停在收尾的結束了，或還沒結束、還差什麼。
    if let Some(v) = d.done {
        say(&format!(
            "工作 {name} 談定的都交代了，跟著結束（第 {v} 版）。"
        ));
    } else if d.left > 0 || d.at_wrap_up {
        let wrap = (open_reader(&ctx.db).ok().flatten()).and_then(|r| {
            let row = act::read_row(ctx, job).ok()?;
            match after(ctx, &r, job, row.wrap_up.as_ref()).ok()? {
                Some(next) => Some(next),
                // 都交代了卻沒跟著結束（沒交過剩事清單、不在本週）：照樣說還要誰做什麼才會結束。
                None => Some(format!("{}。", plain(&r.settled_then(job).ok()?))),
            }
        });
        if let Some(next) = wrap {
            say(&next);
        }
    }
    for g in &d.gone {
        say(&format!(
            "「{}」現在沒有定案：以前是 {}（{}）；還算數就在那件重新交代",
            g.topic, g.body, g.job
        ));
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
    let name = super::said::name(ctx, job);
    match reader.settled_of(job) {
        Ok(view) => {
            list(
                &view,
                &name,
                |rest| ctx.cmd(rest),
                |rest| ctx.mainline_cmd(rest),
            )
            .iter()
            .for_each(|l| say(l));
            0
        }
        Err(e) => report(ctx, &e),
    }
}

/// 談定的事各去了哪裡，印成幾行。`cmd` 把後半句接成一整行 `job` 指令，`main_cmd` 接成 `mainline` 指令。
pub fn list(
    view: &SettledView,
    name: &str,
    cmd: impl Fn(&str) -> String,
    main_cmd: impl Fn(&str) -> String,
) -> Vec<String> {
    if let Some(to) = &view.moved {
        let look = cmd(&format!("settled {to}"));
        return vec![format!("這件已經換成 {to}，去處看那件：{look}")];
    }
    let mut out = Vec::new();
    if view.left.is_empty() && view.main.is_empty() && view.here.is_empty() {
        out.push("沒有分成定了的話，不用交代。".to_string());
    }
    let ns = |ns: &[i64]| {
        let all: Vec<String> = ns.iter().map(|n| format!("S{n}")).collect();
        all.join("、")
    };
    if let Some(why) = &view.refused {
        out.push(format!("最後一步的 AI 提交的去處未儲存：{}", plain(why)));
    }
    if let Some(missed) = &view.missed {
        out.push(plain(missed));
    }
    // 停在看結論那一關：結論那段交了去處的條，按〔收掉〕就寫進去，不用先補（`settle_wait::at_close`）。
    let close = view.at_close.as_ref();
    let writes = |n: i64| close.is_some_and(|c| c.write.contains(&n));
    if !view.left.is_empty() {
        out.push(format!("談定的 {} 件還沒交代：", view.left.len()));
        for e in &view.left {
            let (at, quote) = (day_clock(e.said_at), short_quote(&e.quote));
            let mark = if writes(e.n) {
                "：結論那段有寫，按〔接受結論〕就寫進去"
            } else if close.is_some_and(|c| c.skip.contains(&e.n)) {
                "：結論那段那一行收掉時不寫（編輯器先動過）"
            } else {
                ""
            };
            out.push(format!(
                "  S{} {}（{at}「{quote}」）{mark}",
                e.n,
                plain(&e.gist)
            ));
        }
    }
    if !view.main.is_empty() {
        out.push("寫回主線的：".to_string());
        for (said, f, line) in &view.main {
            // 併進別件前在自己主線寫的，留在那條：標出來，免得 AI 以為寫在這件的主線上、又重新交代一次。
            let at = line.as_ref().filter(|l| view.line.as_ref() != Some(*l));
            let head = at.map_or(String::new(), |l| format!(" 主線「{l}」的"));
            let (topic, body) = (&f.topic, plain(&f.body));
            out.push(format!("  {} →{head}「{topic}」：{body}", ns(said)));
            if at.is_some() {
                out.push("    （併進前在那條寫的；他沒說要搬就不要重新交代）".to_string());
            }
        }
    }
    if !view.here.is_empty() {
        out.push("只管這件的：".to_string());
        for (said, why) in &view.here {
            out.push(format!("  {}：{}", ns(said), plain(why)));
        }
    }
    let line = match &view.line {
        Some(line) => format!("主線「{line}」"),
        None => "這件（還沒有主線）".to_string(),
    };
    match (view.topics.is_empty(), &view.line) {
        (true, _) => out.push(format!("{line}現在沒有定過的主題。")),
        (false, Some(name)) => out.push(format!(
            "{line}現在有的主題：{}；全文：{}",
            view.topics.join("、"),
            main_cmd(&format!("settled {}", shell_word(name)))
        )),
        (false, None) => out.push(format!("{line}現在有的主題：{}", view.topics.join("、"))),
    }
    let owed = (view.left.iter()).filter(|e| !writes(e.n)).count();
    if owed > 0 {
        let only = if close.is_none_or(|c| c.write.is_empty()) {
            ""
        } else {
            "（標「按〔接受結論〕就寫進去」的不用）"
        };
        out.push(format!(
            "交代{only}：{}，{HOW}",
            cmd(&format!("settled {name} --file <檔>"))
        ));
    }
    out
}

/// `job show` 那一行：件數與全文去哪看。沒有分成「定了」的不要叫（`show.rs` 先判）。
pub fn brief(view: &SettledView, name: &str, cmd: impl Fn(&str) -> String) -> String {
    if let Some(to) = &view.moved {
        let look = cmd(&format!("settled {to}"));
        return format!("談定的事：這件已經換成 {to}，去處看那件：{look}");
    }
    let main: usize = view.main.iter().map(|(ns, ..)| ns.len()).sum();
    let here: usize = view.here.iter().map(|(ns, _)| ns.len()).sum();
    format!(
        "談定的事：還沒交代 {} 件、寫回主線 {main} 件、只管這件 {here} 件；全文見 {}",
        view.left.len(),
        cmd(&format!("settled {name}"))
    )
}

/// `job said` 存完印的：還沒交代的有幾條、去哪看，與原本交代過、後來不算數的每一條為什麼。沒有還沒交代的回空的。
pub fn left_lines(left: &[i64], lapsed: &[Lapsed], look: &str) -> Vec<String> {
    if left.is_empty() {
        return Vec::new();
    }
    let ns = |ns: &[i64]| {
        let all: Vec<String> = ns.iter().map(|n| format!("S{n}")).collect();
        all.join("、")
    };
    let mut out = vec![format!(
        "談定的 {} 件還沒交代（{}）：{look} 看內容與怎麼交代",
        left.len(),
        ns(left)
    )];
    for l in lapsed {
        let n = l.n;
        let was = match &l.topic {
            Some(topic) => format!("寫回主線「{}」", plain(topic)),
            None => "寫只管這件".to_string(),
        };
        let with = match &l.topic {
            Some(topic) => format!("「{}」", plain(topic)),
            None => "只管這件".to_string(),
        };
        out.push(match &l.why {
            Lapse::Changed => {
                format!("S{n} 原本{was}，他後來改過了，那條現在不算數，要重新交代")
            }
            Lapse::WithChanged(others) => {
                // 被改的那條改成不要了、還在談的，已經不用交代：只叫還在名單上的一起重新交代。
                let mut again: Vec<i64> = others
                    .iter()
                    .copied()
                    .filter(|o| left.contains(o))
                    .collect();
                let tail = if again.len() == others.len() {
                    "，要一起重新交代".to_string()
                } else if again.is_empty() {
                    format!("、現在不用交代，S{n} 要重新交代")
                } else {
                    again.push(n);
                    again.sort_unstable();
                    format!("，{} 要一起重新交代", ns(&again))
                };
                format!(
                    "S{n} 跟 {} 是一起交代的{with}，{} 他改過了{tail}",
                    ns(others),
                    ns(others)
                )
            }
            Lapse::WithRedone(others) => format!(
                "S{n} 跟 {} 是一起交代的{with}，{} 已經重新交代到別處，S{n} 也要重新交代",
                ns(others),
                ns(others)
            ),
            Lapse::Gone => format!("S{n} 原本{was}，那條現在不算數了，要重新交代"),
        });
    }
    out
}

/// 讀一份交代的檔：空行略過，其餘每行都要看得懂。
pub fn parse(text: &str) -> Result<Vec<SettledLine>, String> {
    let mut out = Vec::new();
    for (line, raw) in (1..)
        .zip(text.lines())
        .filter(|(_, l)| !l.trim().is_empty())
    {
        let row = read_line(line, raw.trim()).ok_or_else(|| {
            let start: String = raw.trim().chars().take(60).collect();
            format!("第 {line} 行看不懂：{start}\n{HOW}")
        })?;
        if let Some(why) = row.trouble() {
            return Err(format!("第 {line} 行{why}"));
        }
        out.push(row);
    }
    if out.is_empty() {
        return Err(format!("這份檔是空的，沒有東西可以交代。{HOW}"));
    }
    Ok(out)
}

fn read_line(line: usize, raw: &str) -> Option<SettledLine> {
    let raw = raw.strip_prefix('-').unwrap_or(raw).trim_start();
    let (head, rest) = raw.split_once('→')?;
    let said = head
        .split(['、', ',', '，', ' '])
        .filter(|w| !w.trim().is_empty())
        .map(|w| w.trim().strip_prefix('S')?.parse().ok())
        .collect::<Option<Vec<i64>>>()?;
    let rest = rest.trim_start();
    let to = if let Some(rest) = rest.strip_prefix("寫回主線") {
        let (topic, rest) = rest.trim_start().strip_prefix('「')?.split_once('」')?;
        let rest = rest.trim_start();
        let (replace, rest) = match ["（換掉舊的）", "(換掉舊的)"]
            .iter()
            .find_map(|mark| rest.strip_prefix(mark))
        {
            Some(rest) => (true, rest.trim_start()),
            None => (false, rest),
        };
        let body = rest.strip_prefix(['：', ':'])?.trim();
        SettledGo::Main {
            topic: topic.trim().to_string(),
            body: body.to_string(),
            replace,
        }
    } else {
        let why = rest.strip_prefix("只管這件")?.trim_start();
        SettledGo::Here {
            why: why.strip_prefix(['：', ':'])?.trim().to_string(),
        }
    };
    Some(SettledLine { line, said, to })
}
