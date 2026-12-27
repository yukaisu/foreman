//! 叫統籌工作的 AI 起來看：題目要印什麼（`brief`）、排成文字（`push`）、交回的換成哪件事（`done`）。
//!
//! 印的與記成看過的是同一次讀取算出來的，一起存進派工單；收結果只認那一張，途中發生的留給下一次。

use super::message::{ChatLine, Finish, LeadBrief};
use crate::cmd_job::text::{self, Steps};
use crate::store::read::Reader;
use crate::store::{JobId, Millis, Read, Readable, StoreError};
use crate::taipei::month_day;
use foreman_core::decide::{Event, Note};
use foreman_core::said::HANDOFF;
use std::fmt::Write;

/// 使用者說過的話最多印幾個字。沒有量過；題目常寫「只印開頭」就調大。
pub const SAID_MAX: usize = 40_000;
/// 超過時，讀過的舊話每句只印幾個字。
const SAID_HEAD: usize = 200;
/// 備忘最多幾個字，超過只留前面。
pub const MEMO_MAX: usize = 1_000;
/// 底下超過幾件時，結束而且看過的只寫幾件。
const UNDER_MAX: usize = 60;
/// 印最近幾筆調整。
const CHANGES: usize = 20;

/// 題目要印的，與還沒送到的話（AI 讀到題目就算讀到）。全部同一次讀取。
pub fn brief(
    reader: &Reader,
    now: Millis,
    r: &Readable,
) -> Result<(LeadBrief, Vec<ChatLine>), StoreError> {
    reader.one_read(|_| {
        let row = &r.row;
        let f = reader.wake_facts(now, row)?;
        let before = &row.job.wake.seen;
        let mut under = Vec::new();
        let mut folded = 0usize;
        for id in &f.under {
            let known = f.seen.ended.contains(id) && before.ended.contains(id);
            if f.under.len() > UNDER_MAX && known {
                folded += 1;
            } else {
                under.push(one_line(reader, *id, f.seen.ended.contains(id))?);
            }
        }
        if folded > 0 {
            under.push(format!("另外 {folded} 件之前就結束、你看過了，不再列"));
        }
        let steps = Steps::new(r.table.as_ref());
        let mut changes: Vec<String> = (f.history.iter().rev())
            .filter(|h| {
                matches!(
                    h.note,
                    Note::ChildAdded { .. }
                        | Note::ChildDetached { .. }
                        | Note::ChildWaitsChanged { .. }
                )
            })
            .take(CHANGES)
            .map(|h| format!("{}：{}", month_day(h.at), text::note(&h.note, &steps)))
            .collect();
        changes.reverse();
        let (old, new): (Vec<_>, Vec<_>) = f.said.iter().partition(|c| c.id <= before.said);
        let fresh: Vec<String> = new.iter().map(|c| said_line(c)).collect();
        let room = SAID_MAX.saturating_sub(count(&fresh));
        let (said, cut, left_out) = shorten(old.iter().map(|c| said_line(c)).collect(), room);
        let lead = LeadBrief {
            title: row.title.clone(),
            purpose: row.purpose.clone(),
            about: row.about.clone(),
            why: text::wake_why(&f.why),
            under,
            changes,
            memo: f.memo,
            said,
            fresh,
            cut,
            left_out,
            ai_said: f.ai_said,
            seen: f.seen,
        };
        Ok((lead, f.unsent))
    })
}

fn count(all: &[String]) -> usize {
    all.iter().map(|s| s.chars().count()).sum()
}

fn said_line(c: &ChatLine) -> String {
    format!("{}：{}", month_day(c.at), c.text)
}

/// 舊話放不進 `room` 個字：從最舊的起每句只留開頭；還是放不下就從最舊的整句不印。回（印的, 只印開頭幾句, 沒印幾句）。
pub fn shorten(mut all: Vec<String>, room: usize) -> (Vec<String>, usize, usize) {
    let mut total = count(&all);
    // 每句是不是這裡截短的；不看結尾有沒有「……」，使用者自己也會打。
    let mut short = vec![false; all.len()];
    for (s, short) in all.iter_mut().zip(&mut short) {
        if total <= room {
            break;
        }
        let n = s.chars().count();
        // 截完多「……」兩個字：沒比較短就不截。
        if n > SAID_HEAD + 2 {
            *s = s.chars().take(SAID_HEAD).chain("……".chars()).collect();
            total = total - n + s.chars().count();
            *short = true;
        }
    }
    let mut out = 0;
    while total > room && out < all.len() {
        total -= all[out].chars().count();
        out += 1;
    }
    all.drain(..out);
    let cut = short[out..].iter().filter(|s| **s).count();
    (all, cut, out)
}

/// 底下的一件：編號、停在哪、標題；結束了的加它最後說自己做了什麼。
fn one_line(reader: &Reader, id: JobId, ended: bool) -> Result<String, StoreError> {
    let mut line = match reader.job(id)? {
        None => return Ok(format!("{id} 不見了")),
        Some(Read::Unreadable(u)) => format!("{id}「{}」讀不出來", u.title),
        Some(Read::Ok(r)) => {
            let at = text::where_at(&r, None, &Steps::new(r.table.as_ref()));
            format!("{id}「{}」：{at}", r.row.title)
        }
    };
    if ended {
        let lines = reader.lines_shown(&[id])?;
        let did = (lines.get(&id).into_iter().flatten())
            .filter(|l| l.name == "did")
            .max_by_key(|l| l.run)
            // 存的是 JSON 的一段字。
            .and_then(|l| serde_json::from_str::<String>(&l.value).ok());
        if let Some(did) = did {
            let _ = write!(line, "。它最後說：{did}");
        }
    }
    Ok(line.replace(['\r', '\n'], " "))
}

/// 接在提示詞後面的那幾段。
pub fn push(text: &mut String, lead: &LeadBrief) {
    let _ = write!(text, "\n\n## 這件統籌工作\n\n標題：{}\n", lead.title);
    for (name, body) in [("為什麼要做", &lead.purpose), ("說明", &lead.about)] {
        if let Some(body) = body {
            let _ = writeln!(text, "{name}：{body}");
        }
    }
    let _ = write!(text, "\n## 這次為什麼叫你\n\n{}\n", lead.why);
    let mut list = |title: &str, all: &[String]| {
        if !all.is_empty() {
            let _ = write!(text, "\n## {title}\n\n- {}\n", all.join("\n- "));
        }
    };
    list("底下的工作", &lead.under);
    list("最近的調整", &lead.changes);
    list("使用者剛說的", &lead.fresh);
    list("使用者之前說過的", &lead.said);
    list("AI 最近說的", &lead.ai_said);
    if lead.cut + lead.left_out > 0 {
        let _ = write!(
            text,
            "\n使用者之前說過的太長：{} 句只印開頭、{} 句沒印，都是最舊的；全文在這件工作的〔對話〕。\n",
            lead.cut, lead.left_out
        );
    }
    if let Some(memo) = &lead.memo {
        let _ = write!(text, "\n## 你上次留的備忘\n\n{memo}\n");
    }
}

/// 交回的「過」：判斷（`did`）與備忘都有才算看成。備忘寫「沒有」記成空的。
pub fn done(run: u64, finish: &Finish, lead: &LeadBrief) -> Event {
    let judged = (finish.files_said.as_ref()).map_or("", |f| f.did.trim());
    let memo = (finish.form.as_ref())
        .and_then(|f| f.texts.iter().find(|t| t.kind == HANDOFF))
        .map(|t| t.body.trim());
    let (Some(memo), false) = (memo, judged.is_empty()) else {
        let reason = "沒有交判斷或備忘".to_string();
        return Event::Broken { run, reason };
    };
    let memo = if matches!(memo, "沒有" | "沒有。") {
        ""
    } else {
        memo
    };
    Event::WakeDone {
        run,
        seen: lead.seen.clone(),
        judged: judged.to_string(),
        memo: memo.chars().take(MEMO_MAX).collect(),
        cut: memo.chars().count() > MEMO_MAX,
    }
}
