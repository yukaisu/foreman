//! 使用者說過的話分成哪一種（`said_sorted` 表，`052_said_sorted.sql`）：編輯器裡的 AI 分，這裡核對引的真的是他說的。
//!
//! 刻意這樣，改之前先讀：
//! - 只加不改：分一次、改一次各是一列，同一條的現況看它最後一列（`entries`）。
//! - 核對與寫入在同一個函式、同一筆交易（`write_sorted`），有一行不合格就整份不存。
//! - 引的話從三處找：〔對話〕、網頁退回時寫的與答題選的、編輯器這段對話裡他打的（`typed.rs`）。用指令下的退回不算：可能是 AI 代下。
//! - 改一條分好的，一定要引他後來說的話，比他說的時間、不比記下的時間：AI 記得晚，不該叫他重講。
//!   是不是在講那件事程式看不出來，引了哪句留在 `quote`。
//! - 五個字以內的短句只准開「還在談」：只會多擋，不會讓合併變鬆。
//! - 不加工作的版本號、不寫歷史，理由同 `talks.rs`。同一份再送一次會停在「分過了」，不會多一份。叫停合併那一筆例外，照常加。
//!
//! 還有「還在談」的就不能合併。會合進去的路都問 `still_talking`，少一處就漏一條（`tests/store_still_talking.rs` 一條一例）：
//! - 按〔合併〕、重試（網頁與指令）：`apply.rs` 的 `talks_left`。
//! - 〔做到好〕、解完衝突照先前的同意：`grant.rs` 的 `through_stop`；〔檢查過了就自己合〕：同檔的 `merge_agreed`。
//! - 不經過合併那關的（表裡沒有那關、重開後重派、排隊中的）：`worker/watch.rs` 組合併那格的派工單時。
//! - 正在合的：寫進還在談的同一筆叫停（`grant::withdraw`）。
//!
//! 談定之後不會自己合：程式可能還沒照談定的改（`just_settled`），要他再按一次。

use super::apply::grant;
use super::apply::leftovers::{ANSWERED, PICKED};
use super::codes::{code_of, label};
use super::read::Reader;
use super::said::REPLIED;
use super::talks::read_by_plan;
use super::{By, JobId, Millis, StoreError};
use crate::engine::program::github::MERGED;
use crate::taipei::day_clock;
use crate::typed::{Message, Talk};
use foreman_core::decide::Note;
use foreman_core::said::{CASUAL, DEEP, DROPPED, KNOWN, SORTS, TALKING, plain, sort_name};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// 白話一句最多幾個字：接手時一條印一行，太長一眼看不完。同舊看板。
pub const GIST_MAX: usize = 60;
/// 引的那段至少幾個字（那句本來就比較短的，要整句）。同舊看板：再短就常常好幾句裡都有，認不出是哪一句。
/// 引的話改由程式指到哪一句（不靠比字）時可以拿掉。
const QUOTE_MIN: usize = 8;
/// 扣掉空白與標點，這麼多字以內算短句（「好」「可以」）。同舊看板：單看這幾個字看不出他答應了什麼，
/// 所以不准拿來開「定了」。引短句時一併記下他在回哪一句之後，可以放開。
const SHORT_MAX: usize = 5;
/// 短句裡有這些字的，照樣列進「還沒分的」：多半是還沒談定。
const UNSURE: &[&str] = &[
    "再想",
    "想想",
    "想一下",
    "想一想",
    "再看",
    "再說",
    "再討論",
    "先不",
    "等等",
    "還沒",
    "不確定",
    "不知道",
    "看情況",
];

/// 要存的一行。`line` 是檔裡第幾行；`on` 是改哪一條（`S2` 的 2），沒有是開新的。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SortLine {
    pub line: usize,
    pub quote: String,
    /// `said::SORTS` 的代號。
    pub kind: String,
    pub on: Option<i64>,
    pub gist: Option<String>,
}

impl SortLine {
    /// 這一行寫法哪裡不對；對的是 `None`。讀檔時先問一次，寫入時再問一次（通道可以不經指令送）。
    pub fn trouble(&self) -> Option<String> {
        let gist = self.gist.as_deref();
        if !SORTS.iter().any(|(code, _)| *code == self.kind) {
            Some(format!("沒有「{}」這一種", self.kind))
        } else if self.kind == CASUAL && (self.on.is_some() || gist.is_some()) {
            Some("隨口不用寫白話或編號".to_string())
        } else if self.kind != CASUAL && self.on.is_none() && gist.is_none() {
            let name = sort_name(&self.kind);
            Some(format!(
                "{name}要接「：白話一句」（新的一條）或「 S編號」（改分好的那條）"
            ))
        } else if gist.is_some_and(|g| plain(g).is_empty()) {
            Some("白話一句是空的".to_string())
        } else {
            let long = gist.map(|g| g.chars().count()).filter(|n| *n > GIST_MAX);
            long.map(|n| format!("白話一句最多 {GIST_MAX} 字，現在 {n} 字"))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortWrite {
    pub job: JobId,
    pub lines: Vec<SortLine>,
    /// 他在編輯器這段對話裡打的。
    pub talk: Talk,
}

/// 存好了：新分幾句、改了幾條、現在還在談幾件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortDone {
    pub added: usize,
    pub changed: usize,
    pub talking: usize,
    pub taken: Taken,
}

/// 先前答應的合併收回了什麼（`grant::withdraw`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    /// 他按過〔合併〕、勾過〔檢查過了就自己合〕，或〔做到好〕自己過了合併那關。
    pub agreed: bool,
    /// 正在合，叫停了。
    pub halted: bool,
}

/// 分好的一條，照它最後一列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub n: i64,
    pub kind: String,
    pub gist: String,
    pub quote: String,
    pub said_at: Millis,
    /// 最後一次記下的時間。
    pub at: Millis,
    /// 現在或以前是「還在談」。
    pub talked: bool,
}

/// 他說過的一句。`src` 認得出是哪一則的第幾句。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sentence {
    pub src: String,
    pub at: Millis,
    pub text: String,
}

pub(super) fn write_sorted(
    conn: &mut Connection,
    now: Millis,
    w: &SortWrite,
) -> Result<SortDone, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let sql = "SELECT 1 FROM jobs WHERE id = ?1";
    let found: Option<i64> = tx.query_row(sql, [w.job], |r| r.get(0)).optional()?;
    if found.is_none() {
        return Err(StoreError::NoSuchJob(w.job));
    }
    let mut pool = pool(&tx, w.job)?;
    pool.extend(split_talk(&w.talk, &w.talk.typed));
    pool.sort_by_key(|s| s.at);
    // 這一份送來之前分過的：同一份裡兩行引同一句可以（一句講兩件事）。
    let before = used(&tx, w.job)?;
    let mut entries = entries(&tx, w.job)?;
    // 從談到這件起他打的；〔對話〕說的都算談這件。
    let name = label(w.job, code_of(&tx, w.job)?.as_deref());
    let about = w.talk.about(&[name]).first().map(|m| m.at);
    let (mut added, mut changed, mut touched) = (0, 0, false);
    for (i, l) in w.lines.iter().enumerate() {
        let refuse = |why: String| StoreError::SaidRefused { line: l.line, why };
        if let Some(why) = l.trouble() {
            return Err(refuse(format!("：{why}")));
        }
        let quote = trim_end(&l.quote);
        let hits = matching(quote, &pool).map_err(refuse)?;
        if hits.is_empty() {
            let none = (w.talk.none.as_ref()).map_or(String::new(), |why| {
                format!("（{why}，只對得到他在〔對話〕說的）")
            });
            let two = match quote.contains("」「") {
                true => "；一行只引一段，要引兩段就寫兩行",
                false => "",
            };
            return Err(refuse(format!(
                "「{quote}」不是使用者說過的話{none}：要照抄他某一句裡連續的一段，至少 {QUOTE_MIN} 個字，那句比較短就抄整句{two}"
            )));
        }
        let gist = l.gist.as_deref().map(plain);
        let (n, gist, src, said_at) = if let Some(on) = l.on {
            let old = (entries.iter().find(|e| e.n == on))
                .ok_or_else(|| refuse(format!("：沒有 S{on} 這一條")))?;
            // 一樣的話說過好幾次，用最後那次。
            let said = hits[hits.len() - 1];
            may_change(old, &l.kind, gist.is_some(), said).map_err(refuse)?;
            changed += 1;
            let gist = gist.unwrap_or_else(|| old.gist.clone());
            (Some(on), gist, said.src.as_str(), said.at)
        } else {
            if short(quote) && l.kind != TALKING {
                return Err(refuse(format!(
                    "「{quote}」這句太短，引長一點的那句；短句只能拿來改分好的（寫 S 編號），或記成還在談"
                )));
            }
            let same = |l: &SortLine| l.on.is_none() && trim_end(&l.quote) == quote;
            let (lines, left) = (count(&w.lines, same), count(&w.lines[i..], same));
            let fresh = |s: &&Sentence| !before.contains(&(s.src.clone(), quote.to_string()));
            let fresh: Vec<&Sentence> = hits.iter().copied().filter(fresh).collect();
            let (src, said_at) = which_time(&hits, &fresh, about, lines, left)
                .ok_or_else(|| refuse(format!("「{quote}」分過了；要改那一條就寫它的 S 編號")))?;
            added += 1;
            let next = entries.iter().map(|e| e.n).max().unwrap_or(0) + 1;
            (
                (l.kind != CASUAL).then_some(next),
                gist.unwrap_or_default(),
                src,
                said_at,
            )
        };
        tx.execute(
            "INSERT INTO said_sorted (job_id, seq, n, kind, gist, quote, src, said_at, at) \
             VALUES (?1, (SELECT coalesce(max(seq), 0) + 1 FROM said_sorted WHERE job_id = ?1), \
                     ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![w.job, n, l.kind, gist, quote, src, said_at, now],
        )?;
        if let Some(n) = n {
            let old = entries.iter().position(|e| e.n == n);
            let old = old.map(|at| entries.remove(at));
            let talked = l.kind == TALKING || old.is_some_and(|e| e.talked);
            touched |= talked;
            entries.push(Entry {
                n,
                talked,
                kind: l.kind.clone(),
                gist,
                quote: quote.to_string(),
                said_at,
                at: now,
            });
        }
    }
    let talking = entries.iter().filter(|e| e.kind == TALKING).count();
    // 看那一條現在「或曾經」是還在談：談定之後他按了〔合併〕，接著內容又改，那一下答應的是改之前的。
    let taken = if touched {
        let why = match still_talking(&tx, w.job)? {
            Some(left) => left.stopped(),
            None => "談定的內容剛改過，程式可能還沒照著改".to_string(),
        };
        grant::withdraw(&tx, now, w.job, &why)?
    } else {
        Taken::default()
    };
    tx.commit()?;
    Ok(SortDone {
        added,
        changed,
        talking,
        taken,
    })
}

fn count(lines: &[SortLine], same: impl Fn(&SortLine) -> bool) -> usize {
    lines.iter().filter(|l| same(l)).count()
}

/// 開新的一條時，引的這句算哪一次、算他幾點說的；分過了是 `None`。`hits` 是字一樣的每一次，`fresh` 是其中還沒分過的，
/// 都是舊的在前；`lines` 是這一份裡引它來開新的有幾行，`left` 是從這一行數起還有幾行。
///
/// 一樣的話說過好幾次（對兩件事各說一次「我再想想」）看不出是哪一次，時間算最晚那次：
/// 記早了，他說「再想想」之前的話就關得掉這一條。同一份裡有好幾行引它、談這件時也真的說過那麼多次，才照順序各配一次。
fn which_time<'a>(
    hits: &[&'a Sentence],
    fresh: &[&'a Sentence],
    about: Option<Millis>,
    lines: usize,
    left: usize,
) -> Option<(&'a str, Millis)> {
    let here = |s: &&&Sentence| s.src.starts_with("chat:") || about.is_some_and(|at| s.at >= at);
    let own: Vec<&&Sentence> = fresh.iter().filter(here).collect();
    if lines > 1 && own.len() >= lines {
        let one = own[own.len() - left];
        return Some((&one.src, one.at));
    }
    Some((&fresh.last()?.src, hits.last()?.at))
}

/// 分好的這一條准不准改成 `kind`。`new` 是有給新的白話。
fn may_change(old: &Entry, kind: &str, new: bool, said: &Sentence) -> Result<(), String> {
    let (n, was, to) = (old.n, sort_name(&old.kind), sort_name(kind));
    let level = |k: &str| k == KNOWN || k == DEEP;
    if old.kind == DROPPED {
        return Err(format!("：S{n} 已經是不要了，另開一條新的"));
    }
    if (level(&old.kind) || level(kind)) && kind != DROPPED {
        return Err(format!(
            "：S{n} 是{was}，不能改成{to}；把它改成不要了，再另開一條新的"
        ));
    }
    if old.kind == kind && !new {
        return Err(format!(
            "：S{n} 本來就是{was}；要換內容就接「：新的白話一句」"
        ));
    }
    if said.at <= old.said_at {
        return Err(format!(
            "引的那句不比 S{n} 引的那句晚：要引他後來說的另一句，不能拿原本那句或更早的來改"
        ));
    }
    Ok(())
}

/// 引的這段是哪一句，舊的在前；好幾句的話字都一樣。先找一字不差的，沒有才找包住它的。
/// 照抄「還沒分的」印出來的那句也要對得到：印的時候拿掉了起手句（`after_start`）、看不見的字元換成空白（`plain`）。
fn matching<'a>(quote: &str, pool: &'a [Sentence]) -> Result<Vec<&'a Sentence>, String> {
    let seen = plain(quote);
    if seen.is_empty() {
        return Ok(Vec::new());
    }
    let whole = |s: &&Sentence| s.text == quote || plain(after_start(&s.text)) == seen;
    let exact: Vec<&Sentence> = pool.iter().filter(whole).collect();
    if !exact.is_empty() {
        return Ok(exact);
    }
    let hits: Vec<&Sentence> = (pool.iter())
        .filter(|s| seen.chars().count() >= QUOTE_MIN && plain(&s.text).contains(&seen))
        .collect();
    let texts: BTreeSet<&str> = hits.iter().map(|s| s.text.as_str()).collect();
    if texts.len() > 1 {
        let some: Vec<String> = texts.iter().take(3).map(|t| format!("「{t}」")).collect();
        return Err(format!(
            "「{quote}」對到內容不同的好幾句，引長一點讓它只對到一句：{}",
            some.join("／")
        ));
    }
    Ok(hits)
}

/// 資料檔裡他說過的每一句：〔對話〕、網頁退回時寫的、答題選的。程式替他組的句子不算。
fn pool(conn: &Connection, job: JobId) -> Result<Vec<Sentence>, StoreError> {
    let mut out = Vec::new();
    for c in super::chat::of_job(conn, job)? {
        if c.who == "you" && !by_program(&c.text) {
            out.extend(split_into(&format!("chat:{}", c.id), c.at, &c.text));
        }
    }
    let sql = "SELECT seq, at, note FROM history WHERE job_id = ?1 AND actor = ?2 \
         AND kind IN ('rejected', 'question_answered') ORDER BY seq";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![job, By::Web.as_str()], |r| {
        Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get::<_, String>(2)?))
    })?;
    for row in rows {
        let (seq, at, note) = row?;
        let said = match serde_json::from_str(&note) {
            Ok(Note::Rejected { note, .. }) if note != REPLIED => note,
            Ok(Note::QuestionAnswered { picked, how, .. }) if how == "chosen" => picked,
            _ => continue,
        };
        out.extend(split_into(&format!("history:{seq}"), at, &said));
    }
    Ok(out)
}

/// 換日子時程式把他選過的答案組成的那句。
fn by_program(text: &str) -> bool {
    text.starts_with(ANSWERED) && text.contains(PICKED)
}

fn split_talk(talk: &Talk, typed: &[Message]) -> Vec<Sentence> {
    let of = |m: &Message| split_into(&format!("talk:{}#{}", talk.talk, m.id), m.at, &m.text);
    typed.iter().flat_map(of).collect()
}

fn split_into(src: &str, at: Millis, text: &str) -> Vec<Sentence> {
    let named = |(n, text): (usize, String)| Sentence {
        src: format!("{src}#{n}"),
        at,
        text,
    };
    split(text).into_iter().enumerate().map(named).collect()
}

const ENDS: &[char] = &['\n', '。', '！', '？', '!', '?'];

fn trim_end(quote: &str) -> &str {
    quote.trim().trim_end_matches(ENDS).trim_end()
}

/// 編輯器包進訊息裡、不是他打的（貼上的內容、開著的檔、指令的輸出）。
const NOT_HIS: &[&str] = &[
    "pasted_content",
    "ide_opened_file",
    "ide_selection",
    "system-reminder",
    "command-message",
    "command-name",
    "bash-input",
    "bash-stdout",
    "bash-stderr",
    "local-command-stdout",
];

/// 一則切成一句一句：拿掉不是他打的與 `>` 開頭的引用行，照換行與「。！？!?」切。規矩同舊看板。
pub fn split(text: &str) -> Vec<String> {
    let mut text = text.to_string();
    for name in NOT_HIS {
        let (open, close) = (format!("<{name}"), format!("</{name}"));
        let mut from = 0;
        while let Some(start) = text[from..].find(&open).map(|at| at + from) {
            let inside = start + open.len();
            let ends = |rest: &str| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_');
            let end = (text[inside..].find(&close)).map(|at| inside + at + close.len());
            let end = end.and_then(|at| Some(at + text[at..].find('>')? + 1));
            match end.filter(|_| ends(&text[inside..])) {
                Some(end) => text.replace_range(start..end, "\n"),
                None => from = inside,
            }
        }
    }
    let text = text.replace("<command-args>", "\n");
    let text = text.replace("</command-args>", "\n");
    let own = |l: &&str| !l.trim_start().starts_with(['>', '＞']);
    let lines = text.lines().filter(own).flat_map(|l| l.split(ENDS));
    (lines.map(str::trim).filter(|s| !s.is_empty()))
        .map(str::to_string)
        .collect()
}

fn short(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphanumeric()).count() <= SHORT_MAX
}

/// 拿掉「接手 C1024」這種起手句，後面接著交代的留著。
fn after_start(text: &str) -> &str {
    let verbs = ["接手", "規劃", "開始做", "討論"];
    let Some(rest) = verbs.iter().find_map(|v| text.strip_prefix(v)) else {
        return text;
    };
    let rest = rest.trim_start();
    let code = rest.trim_start_matches(|c: char| c.is_ascii_uppercase());
    let tail = code.trim_start_matches(|c: char| c.is_ascii_digit());
    if code.len() == rest.len() || tail.len() == code.len() {
        return text;
    }
    tail.trim_start_matches([' ', '\t', '，', ',', '、', '：', ':'])
}

/// 斜線指令（`/handoff`）；`/home/…` 這種路徑開頭的不是。
fn slash(text: &str) -> bool {
    let word = text.split_whitespace().next().unwrap_or_default();
    let name = |c: char| c.is_alphanumeric() || "_:-".contains(c);
    (word.strip_prefix('/')).is_some_and(|w| !w.is_empty() && w.chars().all(name))
}

/// 引過的（哪一句, 引的那段）。
fn used(conn: &Connection, job: JobId) -> Result<BTreeSet<(String, String)>, StoreError> {
    let mut stmt = conn.prepare("SELECT src, quote FROM said_sorted WHERE job_id = ?1")?;
    let rows = stmt.query_map([job], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 分好的每一條現在的樣子，照編號。
pub(super) fn entries(conn: &Connection, job: JobId) -> Result<Vec<Entry>, StoreError> {
    let sql = "SELECT s.n, s.kind, s.gist, s.quote, s.said_at, s.at, \
           EXISTS (SELECT 1 FROM said_sorted t WHERE t.job_id = s.job_id AND t.n = s.n AND t.kind = ?2) \
         FROM said_sorted s WHERE s.job_id = ?1 AND s.n IS NOT NULL \
         AND s.seq = (SELECT max(seq) FROM said_sorted m WHERE m.job_id = s.job_id AND m.n = s.n) \
         ORDER BY s.n";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![job, TALKING], |r| {
        Ok(Entry {
            n: r.get(0)?,
            kind: r.get(1)?,
            gist: r.get(2)?,
            quote: r.get(3)?,
            said_at: r.get(4)?,
            at: r.get(5)?,
            talked: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 還沒談定的那幾件，至少一件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StillTalking {
    pub list: Vec<Entry>,
    /// 給人看的工作編號。
    name: String,
}

impl StillTalking {
    /// 為什麼停下，存進那次的紀錄。談定之後卡上與指令照樣印這句，所以寫的是「那時」。
    pub fn stopped(&self) -> String {
        let gists: Vec<&str> = self.list.iter().map(|e| e.gist.as_str()).collect();
        format!(
            "那時還有 {} 件沒談定（{}），所以停下；談定後再按",
            gists.len(),
            gists.join("；")
        )
    }

    /// 按了不收時回的：為什麼不合、怎麼解，整句給人看。
    pub fn why(&self) -> String {
        let each = |e: &Entry| {
            let (at, quote) = (day_clock(e.said_at), short_quote(&e.quote));
            format!("{}（{at}「{quote}」）", e.gist)
        };
        let all: Vec<String> = self.list.iter().map(each).collect();
        format!(
            "還有 {} 件沒談定，先不合：{}。在編輯器打「接手 {}」談定它，再回來按",
            all.len(),
            all.join("；"),
            self.name
        )
    }
}

/// 引的那段給人看時最多這麼多字，太長就截短。
const SHOWN_MAX: usize = 40;

pub fn short_quote(text: &str) -> String {
    let short: String = text.chars().take(SHOWN_MAX).collect();
    plain(&if short.len() < text.len() {
        format!("{short}…")
    } else {
        short
    })
}

/// 還有沒談定的就回是哪幾件：會合進去的每一條路都問這一支（檔頭）。
pub(super) fn still_talking(
    conn: &Connection,
    job: JobId,
) -> Result<Option<StillTalking>, StoreError> {
    let mut list = entries(conn, job)?;
    list.retain(|e| e.kind == TALKING);
    if list.is_empty() {
        return Ok(None);
    }
    let name = label(job, code_of(conn, job)?.as_deref());
    Ok(Some(StillTalking { list, name }))
}

/// 剛談定、程式可能還沒照著改的那幾件：曾經是還在談、現在不是，而且談定（最後一次改它）之後，
/// 他沒按過〔合併〕、沒勾過〔檢查過了就自己合〕，寫現在這份計畫的 AI 也沒讀到之後存的筆記。
/// 改程式那格不算：它的題目只叫它照計畫做，再改幾輪都不會補上談定的內容。同一毫秒當成沒看過，寧可多停。
pub(super) fn just_settled(conn: &Connection, job: JobId) -> Result<Vec<Entry>, StoreError> {
    let mut list = entries(conn, job)?;
    list.retain(|e| e.talked && e.kind != TALKING);
    if list.is_empty() {
        return Ok(list);
    }
    let sql = "SELECT max(at) FROM (SELECT approved_at AS at FROM prs WHERE job_id = ?1 \
         UNION ALL SELECT at FROM grants WHERE job_id = ?1 AND what = 'merge' AND given = 1)";
    let agreed: Option<Millis> = conn.query_row(sql, [job], |r| r.get(0))?;
    let read = read_by_plan(conn, job)?.map(|t| t.at);
    list.retain(|e| agreed.max(read).is_none_or(|at| at <= e.at));
    Ok(list)
}

impl Reader {
    /// 組合併那格的派工單之前問：還有沒談定的回是哪幾件。PR 已經合掉的不擋，剩下的只是收尾。
    pub fn still_talking_at_merge(&self, job: JobId) -> Result<Option<StillTalking>, StoreError> {
        let merged = self.pr_row(job)?.is_some_and(|p| p.state == MERGED);
        if merged {
            Ok(None)
        } else {
            still_talking(self.conn(), job)
        }
    }

    /// 分好的每一條現在的樣子，照編號。
    pub fn sorted(&self, job: JobId) -> Result<Vec<Entry>, StoreError> {
        entries(self.conn(), job)
    }

    /// 他說過、還沒分的，舊的在前：〔對話〕裡 AI 讀過、他沒按「不用了」的，加上 `here`（編輯器這段對話裡談到這件的那幾則）。
    /// 退回原因與答題不列：按下去就算數，已經印在〈使用者說過的話〉。`chat:` 開頭的 `src` 是〔對話〕說的。
    pub fn unsorted(
        &self,
        job: JobId,
        talk: &Talk,
        here: &[Message],
    ) -> Result<Vec<Sentence>, StoreError> {
        let mut said = split_talk(talk, here);
        for c in self.chat_of(job)? {
            let read = c.delivered_at.is_some() && c.settled_at.is_none();
            if c.who == "you" && read && !by_program(&c.text) {
                said.extend(split_into(&format!("chat:{}", c.id), c.at, &c.text));
            }
        }
        said.sort_by_key(|s| s.at);
        let used = used(self.conn(), job)?;
        let used: BTreeSet<&str> = used.iter().map(|(src, _)| src.as_str()).collect();
        said.retain_mut(|s| {
            s.text = after_start(&s.text).to_string();
            let unsure = UNSURE.iter().any(|w| s.text.contains(w));
            !used.contains(s.src.as_str()) && !slash(&s.text) && (!short(&s.text) || unsure)
        });
        Ok(said)
    }
}
