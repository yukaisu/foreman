//! 叫統籌工作的 AI 起來看：題目要印什麼（`brief`）、排成文字（`push`）、交回的換成哪件事（`done`）。
//!
//! 印的與記成看過的是同一次讀取算出來的，一起存進派工單；收結果只認那一張，途中發生的留給下一次。

use super::chat::cut;
use super::message::{ChatLine, EditorTalk, Finish, LeadBrief, MayAdd, Outcome};
use super::parts::{editor_talk_text, goal_changed_text};
use crate::cmd_job::show::wait_states;
use crate::cmd_job::text::{self, Steps};
use crate::store::read::Reader;
use crate::store::{ADD_TOTAL, CHANGE_KIND, GoalChanged, REASON_MAX, said_before, unstopped};
use crate::store::{JobId, Millis, Read, Readable, StoreError};
use crate::taipei::{date_clock, day_start, minute, month_day};
use foreman_core::decide::{Event, Note, Status, not_started};
use foreman_core::said::HANDOFF;
use std::fmt::Write;

/// 使用者說過的話最多印幾個字。沒有量過；題目常寫「只印開頭」就調大。
pub const SAID_MAX: usize = 40_000;
/// 超過時，讀過的舊話每句只印幾個字。
const SAID_HEAD: usize = 200;
/// 備忘最多幾個字，超過只留前面。
pub const MEMO_MAX: usize = 1_000;
/// 排下次再看，最早幾分鐘後：太近只是一直重看同樣的東西。沒有量過；歷史一天超過十幾次「排的時間到了」就調大。
/// 改這兩個數字，`tables/prompts/lead-wake.md`（測試會比）與 README 也要改。
pub const NEXT_MIN: i64 = 10;
/// 最晚幾天後：更久的多半是把年月寫錯。歷史常寫「超過 30 天後」、而且真的要等那麼久，就放寬。
pub const NEXT_DAYS: i64 = 30;
/// 備忘第一行這樣開頭、接冒號就是排下次。
const NEXT_HEAD: &str = "下次再看";
/// 底下超過幾件時，結束而且看過的只寫幾件。
const UNDER_MAX: usize = 60;
/// 印最近幾筆調整。
const CHANGES: usize = 20;

/// 題目檔教 AI 怎麼加工作時一定會寫到的欄位名：有它才收 AI 要加的。題目檔跟步驟表一起凍結，舊的沒有。
const TEACHES_ADD: &str = "`children`";

/// 題目要印的，與還沒送到的話（AI 讀到題目就算讀到）。全部同一次讀取。`prompt` 是凍結的題目檔全文。
pub fn brief(
    reader: &Reader,
    now: Millis,
    r: &Readable,
    prompt: &str,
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
                under.push(one_line(reader, now, *id, f.seen.ended.contains(id))?);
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
                        | Note::ChildAttached { .. }
                        | Note::ChildDetached { .. }
                        | Note::ChildWaitsChanged { .. }
                )
            })
            .take(CHANGES)
            .map(|h| format!("{}：{}", month_day(h.at), text::note(&h.note, &steps)))
            .collect();
        changes.reverse();
        let (old, new): (Vec<_>, Vec<_>) = f.said.iter().partition(|c| c.id <= before.said);
        let goal_changed = match &r.table {
            Some(table) => reader.goal_changed(row.id, table)?,
            None => None,
        };
        let line = |c: &&ChatLine| said_line(c, goal_changed.as_ref());
        let fresh: Vec<String> = new.iter().map(line).collect();
        let room = SAID_MAX.saturating_sub(count(&fresh));
        let (said, cut, left_out) = shorten(old.iter().map(line).collect(), room);
        let may_add = if prompt.contains(TEACHES_ADD) {
            let room = reader.may_add(row)?;
            let mut projects = room.projects;
            if !projects.is_empty() {
                projects.insert(0, row.project.clone());
            }
            Some(MayAdd {
                tables: (room.kinds.iter())
                    .map(|(name, word)| format!("`{name}`：{word}"))
                    .collect(),
                left: room.left,
                change: prompt.contains(CHANGE_KIND),
                projects,
                no_code: room.no_code,
                refused: row.job.wake.refused.clone(),
            })
        } else {
            None
        };
        let lead = LeadBrief {
            title: row.title.clone(),
            purpose: row.purpose.clone(),
            about: row.about.clone(),
            goal_changed,
            now,
            next_at: row.job.wake.next_at.filter(|at| *at > now),
            why: text::wake_why(&f.why),
            under,
            changes,
            memo: f.memo,
            said,
            fresh,
            cut,
            left_out,
            ai_said: f.ai_said,
            editor_talk: (reader.job_talk(row.id)?).map(|t| EditorTalk::of(t, false)),
            seen: f.seen,
            may_add,
        };
        Ok((lead, f.unsent))
    })
}

fn count(all: &[String]) -> usize {
    all.iter().map(|s| s.chars().count()).sum()
}

fn said_line(c: &ChatLine, changed: Option<&GoalChanged>) -> String {
    let mark = said_before(changed, c.at);
    format!("{}{mark}：{}", month_day(c.at), c.text)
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

/// 底下的一件：編號、停在哪、標題；還沒開始的加在等誰，取消了的加原因，結束了的加它最後說自己做了什麼。
fn one_line(reader: &Reader, now: Millis, id: JobId, ended: bool) -> Result<String, StoreError> {
    let mut line = match reader.job(id)? {
        None => return Ok(format!("{id} 不見了")),
        Some(Read::Unreadable(u)) => format!("{id}「{}」讀不出來", u.title),
        Some(Read::Ok(r)) => {
            let at = text::where_at(&r, None, &Steps::new(r.table.as_ref()), now);
            let mut line = format!("{id}「{}」：{at}", r.row.title);
            // 還沒開始的才改得了要等誰；不印的話 AI 不知道能拿掉哪一件。
            if not_started(&r.row.job).is_some() && !r.row.waits.is_empty() {
                let waits = wait_states(reader, &r.row.waits)?;
                let _ = write!(
                    line,
                    "。{}",
                    text::waits_line(&waits, r.row.not_before, now)
                );
            }
            // 沒印的話，AI 會把使用者取消的東西加回來。
            if r.row.job.status == Status::Cancelled {
                if let Some(into) = r.row.merged_into {
                    let _ = write!(line, "。併進工作 {into}");
                } else if let Some(why) = &r.row.dropped_reason {
                    let why = text::plain(why);
                    // 後面可能接「它最後說」，自己帶的句號先去掉；只打一個句號的當成沒寫。
                    let why = unstopped(&why);
                    if !why.is_empty() {
                        let _ = write!(line, "。原因：{}", cut(why, REASON_MAX));
                    }
                }
            }
            line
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
    if let Some(g) = &lead.goal_changed {
        let _ = writeln!(
            text,
            "（{}底下已經開的工作沒有跟著改。）",
            goal_changed_text(g)
        );
    }
    if lead.now > 0 {
        let _ = write!(text, "\n## 現在\n\n{}（台北時間）\n", date_clock(lead.now));
        if let Some(at) = lead.next_at {
            let _ = writeln!(
                text,
                "你上次排了 {} 再看。這次要留著就重寫一次，沒寫就取消。",
                date_clock(at)
            );
        }
    }
    let _ = write!(text, "\n## 這次為什麼叫你\n\n{}\n", lead.why);
    let list = |text: &mut String, title: &str, all: &[String]| {
        if !all.is_empty() {
            let _ = write!(text, "\n## {title}\n\n- {}\n", all.join("\n- "));
        }
    };
    list(text, "底下的工作", &lead.under);
    list(text, "最近的調整", &lead.changes);
    list(text, "使用者剛說的", &lead.fresh);
    list(text, "使用者之前說過的", &lead.said);
    if let Some(t) = &lead.editor_talk {
        let _ = write!(
            text,
            "\n## 編輯器裡談到的\n\n{}跟使用者說過的話不同時照他的話。談定的拿來判斷接著做什麼，還沒談定的不要替他決定。\n",
            editor_talk_text(t, lead.goal_changed.as_ref())
        );
    }
    list(text, "AI 最近說的", &lead.ai_said);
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
    let Some(add) = &lead.may_add else {
        return;
    };
    if let Some(why) = &add.refused {
        let _ = write!(text, "\n## 上次要做的調整沒有做\n\n{why}\n");
    }
    let _ = write!(text, "\n## 可以加的工作\n\n");
    let free = if add.change {
        "改先後不受這個限制。"
    } else {
        ""
    };
    let _ = if add.tables.is_empty() {
        writeln!(text, "現在一種都不能加：步驟表都還沒發布。{free}")
    } else if add.left == 0 {
        writeln!(
            text,
            "現在不能再加：使用者沒再說話時累計最多加 {ADD_TOTAL} 件，已經滿了；使用者在這件的〔對話〕說一句就重新算。{free}"
        )
    } else {
        let all = add.tables.join("\n- ");
        writeln!(text, "這次最多加 {} 件。\n- {all}", add.left)
    };
    let can = add.left > 0 && !add.tables.is_empty();
    if let ([own, others @ ..], true) = (&add.projects[..], can) {
        let others = others.join("、");
        let _ = writeln!(text, "\n`專案` 不寫就開在 {own}；也可以寫：{others}。");
    }
    if can && !add.no_code.is_empty() {
        let names = add.no_code.join("、");
        let _ = writeln!(
            text,
            "\n改程式的（小修也算）現在還不能開在：{names}。要等使用者登記好專案、查過跑得起來；缺的是改那裡的程式，就寫在判斷裡。這只擋改程式的種類。"
        );
    }
}

/// 讀備忘第一行的「下次再看：2026-12-28 09:00」。回（排的時間, 沒排成的原因, 其餘備忘）；`now` 是題目上印的現在。
/// `kept` 是題目上印的、上次排的時間：題目說重寫就留著，照原樣重寫的不受最早幾分鐘限制。
/// 寫了卻排不成的一定有原因，不會無聲消失；判斷與其餘備忘照收。
pub fn next_look(
    memo: &str,
    now: Millis,
    kept: Option<Millis>,
) -> (Option<Millis>, Option<String>, &str) {
    // AI 常把那行寫成清單、粗體或引用。
    fn bare(s: &str) -> &str {
        s.trim_matches(|c: char| c.is_whitespace() || "-*>#`_".contains(c))
    }
    let memo = memo.trim();
    let (first, rest) = memo.split_once('\n').unwrap_or((memo, ""));
    let wrote = (bare(first).strip_prefix(NEXT_HEAD))
        .and_then(|s| bare(s).strip_prefix(['：', ':']))
        .map(bare);
    let Some(wrote) = wrote else {
        // 前面多寫了「1.」「備忘：」的也算寫歪；一般句子剛好有這四個字會多寫一句原因，比無聲沒排好。
        let bad = format!("備忘裡有「{NEXT_HEAD}」，要寫在第一行最前面、後面接冒號才算");
        return (None, memo.contains(NEXT_HEAD).then_some(bad), memo);
    };
    // 題目只印到分：從那一分的開頭算，照著加 10 分鐘的才排得成。
    let from = now.div_euclid(60_000) * 60_000;
    // 題目的「現在」後面有這幾個字，AI 會照抄。
    let time = bare(wrote.strip_suffix("（台北時間）").unwrap_or(wrote));
    let bad = match minute(time) {
        None => {
            let sample = date_clock(day_start(now) + 33 * 3_600_000);
            format!("讀不懂，要寫成 {sample}")
        }
        Some(at) if kept == Some(at) => return (Some(at), None, rest.trim()),
        Some(at) if at < from + NEXT_MIN * 60_000 => format!("不到 {NEXT_MIN} 分鐘後"),
        Some(at) if at > from + NEXT_DAYS * 86_400_000 => format!("超過 {NEXT_DAYS} 天後"),
        Some(at) => return (Some(at), None, rest.trim()),
    };
    let wrote: String = wrote.chars().take(100).collect();
    (None, Some(format!("「{wrote}」{bad}")), rest.trim())
}

/// 交回的「過」：判斷（`did`）與備忘都有才算看成。備忘寫「沒有」記成空的，排下次的那行先讀走，不占字數。
pub fn done(run: u64, finish: &Finish, lead: &LeadBrief) -> Event {
    let judged = (finish.files_said.as_ref()).map_or("", |f| f.did.trim());
    let memo = (finish.form.as_ref())
        .and_then(|f| f.texts.iter().find(|t| t.kind == HANDOFF))
        .map(|t| t.body.trim());
    let (Some(memo), false) = (memo, judged.is_empty()) else {
        let reason = "沒有交判斷或備忘".to_string();
        return Event::Broken { run, reason };
    };
    let (next_at, next_bad, memo) = next_look(memo, lead.now, lead.next_at);
    let memo = if matches!(memo, "沒有" | "沒有。") {
        ""
    } else {
        memo
    };
    let add = match &finish.outcome {
        Outcome::Passed { children } => children.clone().unwrap_or_default(),
        _ => Vec::new(),
    };
    Event::WakeDone {
        run,
        seen: lead.seen.clone(),
        judged: judged.to_string(),
        memo: memo.chars().take(MEMO_MAX).collect(),
        cut: memo.chars().count() > MEMO_MAX,
        next_at,
        next_bad,
        add,
        may_add: lead.may_add.is_some(),
    }
}
