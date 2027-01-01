//! 使用者說過的話分成哪一種（`said_sorted` 表，`052_said_sorted.sql`）。兩種人分，這裡核對引的真的是他說的：
//! - 編輯器裡的 AI（`write_sorted`）：引一段他的原話，程式找是哪一句。
//! - 審計畫、審程式的 AI（`from_review`）：他在〔對話〕說的，派工單一句一個編號（`to_sort`），照編號分，不會指錯句。
//!
//! 刻意這樣，改之前先讀：
//! - 只加不改：分一次、改一次各是一列，同一條的現況看它最後一列（`entries`）。
//! - 核對與寫入在同一個函式、同一筆交易（`write_sorted`），有一行不合格就整份不存。
//! - 引的話從三處找：〔對話〕、網頁退回時寫的與答題選的、編輯器這段對話裡他打的（`typed.rs`）。用指令下的退回不算：可能是 AI 代下。
//! - 改一條分好的，一定要引他後來說的話，比他說的時間、不比記下的時間：AI 記得晚，不該叫他重講。
//!   是不是在講那件事程式看不出來，引了哪句留在 `quote`。
//! - 五個字以內的短句只准開「還在談」：只會多擋，不會讓合併變鬆。審查的照編號指，另外准填「隨口」。
//! - 審查交的那份存的時候對不上（編輯器裡的 AI 先分了同一句）：那一筆略過、不報錯，以先存的為準。
//! - 不加工作的版本號、不寫歷史，理由同 `talks.rs`。同一份再送一次會停在「分過了」，不會多一份。叫停合併那一筆例外，照常加；
//!   改完讓停在收尾的工作結束（最後一條沒交代的、或還在談的改成不要了／已經懂／要講透，`pass_if_settled`）也例外，照核准加。
//!
//! 還有「還在談」的就不能合併。會合進去的路都問 `still_talking`，少一處就漏一條（`tests/store_still_talking.rs` 一條一例）：
//! - 按〔合併〕、重試（網頁與指令）：`apply.rs` 的 `talks_left`。
//! - 〔做到好〕、解完衝突照先前的同意：`grant.rs` 的 `through_stop`；〔檢查通過後自動合併〕：同檔的 `merge_agreed`。
//! - 不經過合併那關的（表裡沒有那關、重開後重派、排隊中的）：`worker/watch.rs` 組合併那格的派工單時。
//! - 正在合的：寫進還在談的同一筆叫停（`grant::withdraw`）。
//!
//! 「AI 讀過、沒有人分過」的也不能沒講一聲就合（`unsorted_read`）：上面同樣那幾處都問，正在合的除外（那時沒有 AI 會讀走話）。
//! 差別是他在卡上看過那幾句、按了就能合（`apply.rs` 的 `words_left`），不必去編輯器；`tests/store_unsorted.rs` 一條一例。
//!
//! 工作換到另一件時整份跟著過去（`follow`）：併進、換日子都經過 `apply.rs` 的 `write`，重新開啟在 `reopen.rs`；換走之後不再收進舊的那件（`moved_to`）。`tests/store_follow.rs` 一條一例。
//!
//! 談定之後不會自己合：程式可能還沒照談定的改（`just_settled`），要他再按一次。

use super::apply::grant;
use super::apply::leftovers::{ANSWERED, PICKED};
use super::chat::{ChatLine, ChatRow};
use super::codes::{code_of, label};
use super::read::Reader;
use super::said::REPLIED;
use super::talks::read_by_plan;
use super::{By, JobId, Millis, StoreError};
use crate::engine::program::github::MERGED;
use crate::taipei::day_clock;
use crate::typed::{Message, Talk};
use foreman_core::decide::Note;
use foreman_core::said::{CASUAL, DEEP, DROPPED, KNOWN, SETTLED, SORTS, TALKING, plain, sort_name};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 白話一句最多幾個字：接手時一條印一行，太長一眼看不完。同舊看板。
pub const GIST_MAX: usize = 60;
/// 引的那段至少幾個字（那句本來就比較短的，要整句）。同舊看板：再短就常常好幾句裡都有，認不出是哪一句。
/// 引的話改由程式指到哪一句（不靠比字）時可以拿掉。
const QUOTE_MIN: usize = 8;
/// 扣掉空白與標點，這麼多字以內算短句（「好」「可以」）。同舊看板：單看這幾個字看不出他答應了什麼，
/// 所以不准拿來開「定了」。引短句時一併記下他在回哪一句之後，可以放開。
pub const SHORT_MAX: usize = 5;
/// 短句裡有這些字的，照樣列進「還沒分的」：多半是還沒談定。
pub(super) const UNSURE: &[&str] = &[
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
        if !SORTS.iter().any(|(code, ..)| *code == self.kind) {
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
/// `done` 是這一份讓停在收尾的工作結束了、結束後是第幾版；`at_wrap_up` 是存完還停在收尾（卡上的字要跟著換）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortDone {
    pub added: usize,
    pub changed: usize,
    pub talking: usize,
    pub taken: Taken,
    pub done: Option<i64>,
    pub at_wrap_up: bool,
}

/// 先前答應的合併收回了什麼（`grant::withdraw`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    /// 他按過〔合併〕、勾過〔檢查通過後自動合併〕，或〔做到好〕自己過了合併那關。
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

/// 分好的一條，派工單帶給 AI 看的（`shown` 挑的那幾條）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortedItem {
    pub n: i64,
    pub kind: String,
    pub gist: String,
    pub quote: String,
    pub said_at: Millis,
}

/// 派工單請審查的 AI 分的一句。`no` 從 1 編，照他說的先後：編號小的一定不比較晚。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToSort {
    pub no: usize,
    pub src: String,
    pub text: String,
    pub at: Millis,
    /// 不分不算漏，能拿來改別條：答的題、退回時寫的原因、太短的話。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
}

/// 審查的 AI 分的一筆，句子已經從編號換回來（`worker/sort.rs`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reviewed {
    /// 照編號，至少一句。
    pub words: Vec<Sentence>,
    pub kind: String,
    pub gist: Option<String>,
    /// 改分好的哪一條（`S2` 的 2）。
    pub change: Option<i64>,
    /// 改這一份裡前面哪一筆（從 0 算）。
    pub from: Option<usize>,
}

/// 要改的那一條現在的樣子。
#[derive(Debug, Clone, Copy)]
pub struct Old<'a> {
    pub n: i64,
    pub kind: &'a str,
    pub said_at: Millis,
}

#[expect(clippy::too_many_lines, reason = "一次分類要在同一個交易裡查完再寫完")]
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
    if let Some(to) = moved_to(&tx, w.job)? {
        let to = label(to, code_of(&tx, to)?.as_deref());
        let line = w.lines.first().map_or(1, |l| l.line);
        let why = format!(
            "不收：這件已經換成 {to}，分在這裡擋不到那邊合併。先接手那件、讀過再分到那件：那件已經分好的不用重分；照那件的編號分、回說不是他說過的話的，請他在那件再說一次"
        );
        return Err(StoreError::SaidRefused { line, why });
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
            let was = Old {
                n: old.n,
                kind: &old.kind,
                said_at: old.said_at,
            };
            may_change(was, &l.kind, gist.is_some(), said.at).map_err(refuse)?;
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
        add_row(
            &tx,
            (now, w.job),
            n,
            (&l.kind, &gist),
            (quote, src, said_at),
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
    let taken = if touched {
        take_back(&tx, now, w.job)?
    } else {
        Taken::default()
    };
    // 最後一條沒交代的、或還在談的改成不要了（已經懂、要講透），停在收尾的就該結束；沒有別的事會再推它。
    // 改成定了會多一條要交代，不會結束。拿掉 tests/store_settled.rs 會紅。
    let done = super::apply::leftovers::pass_if_settled(&tx, now, w.job)?.map(|a| a.version);
    let at_wrap_up = super::apply::settled::still_wrapping(&tx, w.job)?;
    tx.commit()?;
    Ok(SortDone {
        added,
        changed,
        talking,
        taken,
        done,
        at_wrap_up,
    })
}

/// 寫一列：第幾條（隨口的沒有）、（哪一種, 白話）、（引的那段, 哪一句, 他說的時間）；回它的 `seq`。
fn add_row(
    tx: &Transaction,
    (now, job): (Millis, JobId),
    n: Option<i64>,
    (kind, gist): (&str, &str),
    (quote, src, said_at): (&str, &str, Millis),
) -> Result<i64, StoreError> {
    let seq = tx.query_row(
        "INSERT INTO said_sorted (job_id, seq, n, kind, gist, quote, src, said_at, at) \
         VALUES (?1, (SELECT coalesce(max(seq), 0) + 1 FROM said_sorted WHERE job_id = ?1), \
                 ?2, ?3, ?4, ?5, ?6, ?7, ?8) RETURNING seq",
        params![job, n, kind, gist, quote, src, said_at, now],
        |r| r.get(0),
    )?;
    Ok(seq)
}

/// 寫進的那一條現在「或曾經」是還在談時，收回先前答應的合併：談定之後他按了〔合併〕，接著內容又改，那一下答應的是改之前的。
fn take_back(tx: &Transaction, now: Millis, job: JobId) -> Result<Taken, StoreError> {
    let why = match still_talking(tx, job)? {
        Some(left) => left.stopped(),
        None => "定案內容剛修改，程式可能尚未依此修改".to_string(),
    };
    grant::withdraw(tx, now, job, &why)
}

/// 存審查的 AI 分的那份，跟收下結果同一筆交易。對不上的那一筆略過、不報錯（檔頭）；指到它的（`from`）、
/// 跟它引到同一句的也一起略過：只存一半的話，那句會被當成分過了。略過的句子還是沒分的。
/// 回每一筆（`list` 的位置）存成第幾條（S 幾）：隨口的、略過的沒有。最後一格的 AI 交代去處時引的是筆，要靠它換成 S 編號（`settle_wait.rs`）。
pub(super) fn from_review(
    tx: &Transaction,
    now: Millis,
    job: JobId,
    list: &[Reviewed],
) -> Result<BTreeMap<usize, i64>, StoreError> {
    if list.is_empty() {
        return Ok(BTreeMap::new());
    }
    let pool: BTreeMap<String, String> = (pool(tx, job)?.into_iter())
        .map(|s| (s.src, after_start(&s.text).to_string()))
        .collect();
    let used = used_src(tx, job)?;
    let before = entries(tx, job)?;
    let known = |s: &Sentence| pool.get(&s.src) == Some(&s.text) && !used.contains(&s.src);
    let mut skip: Vec<bool> = (list.iter())
        .map(|r| r.words.is_empty() || !r.words.iter().all(known))
        .collect();
    loop {
        // 照順序走一遍，改同一條的後一筆拿前一筆改完的種類比；時間都跟存之前比。
        let mut kinds: BTreeMap<i64, &str> =
            before.iter().map(|e| (e.n, e.kind.as_str())).collect();
        let mut next = skip.clone();
        for (i, r) in list.iter().enumerate().filter(|(i, _)| !skip[*i]) {
            let shares = |other: &Reviewed| {
                (r.words.iter()).any(|w| other.words.iter().any(|o| o.src == w.src))
            };
            let beside = list.iter().zip(&skip).any(|(o, gone)| *gone && shares(o));
            let target = r.change.or(r.from.and_then(|f| list.get(f)?.change));
            let changes = target.is_none_or(|n| {
                let old = before.iter().find(|e| e.n == n);
                let (Some(old), Some(kind)) = (old, kinds.get(&n)) else {
                    return false;
                };
                let was = Old {
                    n,
                    kind,
                    said_at: old.said_at,
                };
                (r.words.iter()).all(|w| may_change(was, &r.kind, r.gist.is_some(), w.at).is_ok())
            });
            if beside || !changes || r.from.is_some_and(|f| skip.get(f) != Some(&false)) {
                next[i] = true;
            } else if let Some(n) = target {
                kinds.insert(n, &r.kind);
            }
        }
        if next == skip {
            break;
        }
        skip = next;
    }
    // 每一筆存成第幾條：後面的筆會指回來。
    let mut kept: BTreeMap<usize, i64> = BTreeMap::new();
    // 每一條現在的白話：同一條改好幾次、後一筆沒寫新的時，沿用前一筆改完的，不是存之前那句。
    let mut gists: BTreeMap<i64, String> = before.iter().map(|e| (e.n, e.gist.clone())).collect();
    let mut last = before.iter().map(|e| e.n).max().unwrap_or(0);
    let mut touched = false;
    for (i, r) in list.iter().enumerate().filter(|(i, _)| !skip[*i]) {
        let old = r.change.or(r.from.and_then(|f| kept.get(&f).copied()));
        let gist = r.gist.as_deref().map(plain);
        let gist = gist.or(old.and_then(|n| gists.get(&n).cloned()));
        let gist = gist.unwrap_or_default();
        let n = (r.kind != CASUAL).then(|| {
            old.unwrap_or_else(|| {
                last += 1;
                last
            })
        });
        for w in &r.words {
            let said = (w.text.as_str(), w.src.as_str(), w.at);
            add_row(tx, (now, job), n, (&r.kind, &gist), said)?;
        }
        if let Some(n) = n {
            let talked = before.iter().any(|e| e.n == n && e.talked);
            touched |= r.kind == TALKING || talked || r.from.is_some();
            kept.insert(i, n);
            gists.insert(n, gist);
        }
    }
    if touched {
        take_back(tx, now, job)?;
    }
    Ok(kept)
}

/// 工作換到另一件（併進別件、日子沒到換一天、重新開啟另開的）：分好的整份帶過去，接在新的那件後面。不帶的話，
/// 「還在談」到了那邊擋不到合併。每一列都抄，不只抄現況：少了看不出曾經是還在談。
/// 記下的時間寫抄的這一刻：新的那件早先按過的〔合併〕，不能算成談定之後才按的（`just_settled`）。
/// 交代過的去處也一起抄（`settled.rs` 的 `carry`），編號跟這裡同一個位移。
pub(super) fn follow(
    tx: &Transaction,
    now: Millis,
    old: JobId,
    new: JobId,
) -> Result<(), StoreError> {
    let sql = "SELECT seq, n, kind, gist, quote, src, said_at FROM said_sorted WHERE job_id = ?1 ORDER BY seq";
    type Row = (i64, Option<i64>, String, String, String, String, Millis);
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt.query_map([old], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get(6)?,
        ))
    })?;
    let rows: Vec<Row> = rows.collect::<Result<_, _>>()?;
    if rows.is_empty() {
        return Ok(());
    }
    let last = entries(tx, new)?.iter().map(|e| e.n).max().unwrap_or(0);
    let (from, to) = (super::chat::of_job(tx, old)?, super::chat::of_job(tx, new)?);
    // 〔對話〕也帶過去了的（換日子）改指新的那一則，才不會又被當成沒分過。
    let moved = |src: &str| {
        let (id, nth) = src.strip_prefix("chat:")?.split_once('#')?;
        let said = from.iter().find(|c| c.id.to_string() == id)?;
        let same = |c: &&ChatRow| c.who == "you" && c.at == said.at && c.text == said.text;
        Some(format!("chat:{}#{nth}", to.iter().find(same)?.id))
    };
    // 舊的那件每一列抄成新的那件的哪一列。
    let mut seqs = BTreeMap::new();
    for (seq, n, kind, gist, quote, src, said_at) in &rows {
        // 編輯器那段對話的編號到哪件都認得；其他的編號只在舊的那件算數，前面註明，不會指到新的那件的別一筆。
        let src = match src.starts_with("talk:") {
            true => src.clone(),
            false => moved(src).unwrap_or_else(|| format!("was:{old}:{src}")),
        };
        let n = n.map(|n| n + last);
        let at = add_row(tx, (now, new), n, (kind, gist), (quote, &src, *said_at))?;
        seqs.insert(*seq, at);
    }
    // 交代過的去處跟著過去，不然新的那件全部變成還沒交代。拿掉 tests/store_follow.rs 會紅。
    super::apply::settled::carry(tx, (old, new), last, &seqs)?;
    if rows.iter().any(|(_, _, kind, ..)| kind == TALKING) {
        take_back(tx, now, new)?;
    }
    Ok(())
}

/// 這件換成了哪一件：併進的那件（日子沒到換一天也是），或重新開啟另開的那件。沒換走是 `None`。換走之後才照舊編號分的，
/// `follow` 已經抄過、不會再抄：收下的話，還在談只留在舊的這件，新的那件照樣合得進去。
pub(super) fn moved_to(conn: &Connection, job: JobId) -> Result<Option<JobId>, StoreError> {
    Ok(went(conn, job)?.and_then(|w| w.merged.or(w.reopened)))
}

/// 這件換到哪裡，分開是哪一種：談定的事算哪條主線時，併進的要看自己的主線空不空（`settled.rs` 的 `home`）。
pub(super) struct Went {
    pub stream: Option<String>,
    pub merged: Option<JobId>,
    pub reopened: Option<JobId>,
}

/// 沒有這件是 `None`。
pub(super) fn went(conn: &Connection, job: JobId) -> Result<Option<Went>, StoreError> {
    let sql = "SELECT stream, merged_into, (SELECT max(j.id) FROM jobs j WHERE j.came_from = ?1 \
           AND EXISTS (SELECT 1 FROM history h WHERE h.job_id = j.id AND h.kind = 'reopened' \
             AND json_extract(h.note, '$.from') = ?1)) FROM jobs WHERE id = ?1";
    let row = conn.query_row(sql, [job], |r| {
        Ok(Went {
            stream: r.get(0)?,
            merged: r.get(1)?,
            reopened: r.get(2)?,
        })
    });
    Ok(row.optional()?)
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

/// 分好的這一條准不准改成 `kind`。`new` 是有給新的白話，`at` 是引的那句他幾點說的。
pub fn may_change(old: Old, kind: &str, new: bool, at: Millis) -> Result<(), String> {
    let (n, was, to) = (old.n, sort_name(old.kind), sort_name(kind));
    let level = |k: &str| k == KNOWN || k == DEEP;
    if old.kind == DROPPED {
        return Err(format!("：S{n} 已經是不要了，另開一條新的"));
    }
    if (level(old.kind) || level(kind)) && kind != DROPPED {
        return Err(format!(
            "：S{n} 是{was}，不能改成{to}；把它改成不要了，再另開一條新的"
        ));
    }
    if old.kind == kind && !new {
        return Err(format!(
            "：S{n} 本來就是{was}；要換內容就接「：新的白話一句」"
        ));
    }
    if at <= old.said_at {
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
    out.extend(pressed(conn, job)?);
    Ok(out)
}

/// 網頁退回時寫的、答題選的。
fn pressed(conn: &Connection, job: JobId) -> Result<Vec<Sentence>, StoreError> {
    let mut out = Vec::new();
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

/// 拿掉不是他打的，沒有切句。
pub(super) fn his(text: &str) -> String {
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
    text.replace("</command-args>", "\n")
}

/// 一則切成一句一句：拿掉不是他打的與 `>` 開頭的引用行，照換行與「。！？!?」切。規矩同舊看板。
pub fn split(text: &str) -> Vec<String> {
    let text = his(text);
    let own = |l: &&str| !l.trim_start().starts_with(['>', '＞']);
    let lines = text.lines().filter(own).flat_map(|l| l.split(ENDS));
    (lines.map(str::trim).filter(|s| !s.is_empty()))
        .map(str::to_string)
        .collect()
}

/// 只有這麼幾個字，單看不出他答應了什麼（`SHORT_MAX`）。
pub fn short(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphanumeric()).count() <= SHORT_MAX
}

/// 起手句開頭的動詞（「接手 C1038」）；`store/spoken.rs` 認退回沒說話時也用這份。
pub(super) const START_VERBS: [&str; 4] = ["接手", "規劃", "開始做", "討論"];

/// 拿掉「接手 C1024」這種起手句，後面接著交代的留著。
pub(super) fn after_start(text: &str) -> &str {
    let Some(rest) = START_VERBS.iter().find_map(|v| text.strip_prefix(v)) else {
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

/// 接手與派工單最前面印的同一種的幾條，照編號。
pub struct Shown<'a> {
    pub kind: &'static str,
    pub rows: Vec<&'a Entry>,
    /// 還有幾條比較早的沒列。
    pub skip: usize,
}

/// 接手時最多印幾條：定了的、懂到哪的（要講透與已經懂合起來算）。
const SETTLED_MAX: usize = 10;
const LEVEL_MAX: usize = 12;

/// 分好的挑哪幾條印、照什麼順序：還在談排第一、全部都印；不要了的不印。`full` 是不挑、全部印。
pub fn shown(entries: &[Entry], full: bool) -> Vec<Shown<'_>> {
    let over = |rows: usize, max: usize| if full { 0 } else { rows.saturating_sub(max) };
    let count = |kinds: &[&str]| {
        let same = entries.iter().filter(|e| kinds.contains(&e.kind.as_str()));
        same.count()
    };
    let level = [DEEP, KNOWN];
    let early = over(count(&level), LEVEL_MAX);
    let early: Vec<i64> = (entries.iter().filter(|e| level.contains(&e.kind.as_str())))
        .take(early)
        .map(|e| e.n)
        .collect();
    let mut out = Vec::new();
    for kind in [TALKING, DEEP, KNOWN, SETTLED] {
        let mut rows: Vec<&Entry> = entries.iter().filter(|e| e.kind == kind).collect();
        let skip = match kind {
            TALKING => 0,
            SETTLED => over(rows.len(), SETTLED_MAX),
            _ => rows.iter().filter(|e| early.contains(&e.n)).count(),
        };
        if !rows.is_empty() {
            rows.drain(..skip);
            out.push(Shown { kind, rows, skip });
        }
    }
    out
}

/// 他在〔對話〕說的一句，還沒有人引過。
struct Loose {
    said: Sentence,
    /// 要有人分的；太短又看不出還沒談定的不用。
    listed: bool,
}

/// 〔對話〕裡 `want` 挑的那幾則還沒引過的每一句。程式組的句子、斜線指令不算，起手句拿掉。
fn loose(
    conn: &Connection,
    job: JobId,
    want: impl Fn(&ChatRow) -> bool,
) -> Result<Vec<Loose>, StoreError> {
    let used = used_src(conn, job)?;
    let mut out = Vec::new();
    for c in super::chat::of_job(conn, job)?.iter().filter(|c| want(c)) {
        out.extend(sentences(c));
    }
    Ok(left(out, &used))
}

/// 〔對話〕的一則切成一句一句；不是他說的、按過「不用了」的、程式組的是空的。
fn sentences(c: &ChatRow) -> Vec<Sentence> {
    if c.who != "you" || c.settled_at.is_some() || by_program(&c.text) {
        return Vec::new();
    }
    split_into(&format!("chat:{}", c.id), c.at, &c.text)
}

/// 合併之前要他看過的一則。`read`：AI 讀過、沒有人分過；假的是還沒有 AI 讀到。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToLook {
    pub line: ChatLine,
    pub read: bool,
}

/// AI 讀過、卻沒有人分過的，一則算一句、列整則（一則裡有兩小句沒分也只算一次）。升級前說的不算。
/// 沒讀過的不在這裡：那種由 `chat::unsent` 擋，讀到了才輪到分。
pub(super) fn unsorted_read(conn: &Connection, job: JobId) -> Result<Vec<ChatLine>, StoreError> {
    let used = used_src(conn, job)?;
    let mut all = super::chat::of_job(conn, job)?;
    all.retain(|c| {
        let ours = c.must_sort && c.delivered_at.is_some();
        ours && left(sentences(c), &used).iter().any(|l| l.listed)
    });
    let line = |c: ChatRow| ChatLine {
        id: c.id,
        text: c.text,
        at: c.at,
    };
    Ok(all.into_iter().map(line).collect())
}

/// 沒讀到的與沒分的合在一起，照編號：按鈕帶的是最後一句的編號，收掉的是那句與更早的，順序亂了會收不完。
pub(super) fn to_look(unread: Vec<ChatLine>, unsorted: Vec<ChatLine>) -> Vec<ToLook> {
    let mark = |read| move |line| ToLook { line, read };
    let unread = unread.into_iter().map(mark(false));
    let mut all: Vec<ToLook> = unread.chain(unsorted.into_iter().map(mark(true))).collect();
    all.sort_by_key(|w| w.line.id);
    all
}

pub(super) fn to_look_at(conn: &Connection, job: JobId) -> Result<Vec<ToLook>, StoreError> {
    Ok(to_look(
        super::chat::unsent(conn, job)?,
        unsorted_read(conn, job)?,
    ))
}

fn left(said: Vec<Sentence>, used: &BTreeSet<String>) -> Vec<Loose> {
    let own = |mut s: Sentence| {
        s.text = after_start(&s.text).to_string();
        let gone = used.contains(&s.src) || slash(&s.text) || s.text.is_empty();
        let unsure = UNSURE.iter().any(|w| s.text.contains(w));
        let listed = !short(&s.text) || unsure;
        (!gone).then_some(Loose { said: s, listed })
    };
    said.into_iter().filter_map(own).collect()
}

fn used_src(conn: &Connection, job: JobId) -> Result<BTreeSet<String>, StoreError> {
    Ok(used(conn, job)?.into_iter().map(|(src, _)| src).collect())
}

/// 畫面替他填好的退回原因（`web/js/views.js` 的 `AS_SAID`，`format-sync.test.mjs` 比兩邊一樣）：
/// 不是他的決定，不能拿來把還在談的改成定了。
pub const AS_SAID: &str = "請依對話中的留言修改";

/// 改用正式用語之前畫面填的那句：已經存下來的舊紀錄照樣認得，不當成他的決定。
const AS_SAID_BEFORE: &str = "照我在對話說的改";

/// 請審查的 AI 分哪幾句：他在〔對話〕說過、還沒分的全部（讀過、沒讀過都列），加上比其中最早那句或最早的「還在談」更晚的
/// 〔可以不分〕的那幾種（`ToSort::optional`）。沒有要分的、也沒有還在談的是空的。
fn to_sort(conn: &Connection, job: JobId) -> Result<Vec<ToSort>, StoreError> {
    let mut all = loose(conn, job, |c| c.must_sort)?;
    let open = entries(conn, job)?;
    let open = (open.iter().filter(|e| e.kind == TALKING)).map(|e| e.said_at);
    let open = open.min();
    let mut pressed = left(pressed(conn, job)?, &used_src(conn, job)?);
    pressed.retain(|l| l.said.text != AS_SAID && l.said.text != AS_SAID_BEFORE);
    pressed.iter_mut().for_each(|l| l.listed = false);
    all.append(&mut pressed);
    all.sort_by_key(|l| l.said.at);
    // 同一則的每一句時間都一樣，比排在第幾個：「…我再想想。就排後面吧」的後半句也要列。
    let first = all.iter().position(|l| l.listed);
    let later = |i: usize, l: &Loose| {
        l.listed || first.is_some_and(|f| i > f) || open.is_some_and(|at| l.said.at > at)
    };
    let all = (all.into_iter().enumerate()).filter_map(|(i, l)| later(i, &l).then_some(l));
    let numbered = |(no, l): (usize, Loose)| ToSort {
        no,
        src: l.said.src,
        text: l.said.text,
        at: l.said.at,
        optional: !l.listed,
    };
    Ok((1..).zip(all).map(numbered).collect())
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
            "當時尚有 {} 項未定案（{}），因此停止；定案後請再按一次",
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
            "尚有 {} 項未定案，暫不合併：{}。請在〔對話〕說明你的決定後退回修改；或在編輯器輸入「接手 {}」完成定案後再按",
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
/// 他沒按過〔合併〕、沒勾過〔檢查通過後自動合併〕，寫現在這份計畫的 AI 也沒讀到之後存的筆記。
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

    /// 組合併那格的派工單之前問：AI 讀過、沒有人分過的有幾句。PR 已經合掉的不擋。
    pub fn unsorted_at_merge(&self, job: JobId) -> Result<usize, StoreError> {
        let merged = self.pr_row(job)?.is_some_and(|p| p.state == MERGED);
        if merged {
            Ok(0)
        } else {
            Ok(unsorted_read(self.conn(), job)?.len())
        }
    }

    /// 合併之前要他看過的那幾句：還沒有 AI 讀到的，與讀過、沒有人分過的，照編號。
    pub fn to_look_at(&self, job: JobId) -> Result<Vec<ToLook>, StoreError> {
        to_look_at(self.conn(), job)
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
        let conn = self.conn();
        let mut said = left(split_talk(talk, here), &used_src(conn, job)?);
        said.extend(loose(conn, job, |c| c.delivered_at.is_some())?);
        said.sort_by_key(|l| l.said.at);
        let listed = said.into_iter().filter(|l| l.listed);
        Ok(listed.map(|l| l.said).collect())
    }

    /// 派工單最前面印的那幾條。
    pub fn sorted_for_ai(&self, job: JobId) -> Result<Vec<SortedItem>, StoreError> {
        let entries = entries(self.conn(), job)?;
        let rows = shown(&entries, false).into_iter().flat_map(|p| p.rows);
        let item = |e: &Entry| SortedItem {
            n: e.n,
            kind: e.kind.clone(),
            gist: e.gist.clone(),
            quote: e.quote.clone(),
            said_at: e.said_at,
        };
        Ok(rows.map(item).collect())
    }

    /// 派工單請審查的 AI 分的那幾句。
    pub fn to_sort(&self, job: JobId) -> Result<Vec<ToSort>, StoreError> {
        to_sort(self.conn(), job)
    }
}
