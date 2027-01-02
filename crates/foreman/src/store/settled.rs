//! 談定的事去了哪裡（`055_mainline_settled.sql`）：寫回主線（`mainline_settled`），或只管這一件（`settled_to` 的 `why`）。
//! 是 `apply.rs` 的子模組；`write_settled` 只收寫入那條連線，自己開交易。
//!
//! 刻意這樣，改之前先讀：
//! - 只算使用者說過、分成「定了」的（`said_sorted`，`sorted.rs`）；AI 自己拿的主意不算。原話從那裡接，AI 寫不了。
//! - 兩張表只加不改。一條 S 去了哪裡看它最後一筆 `settled_to`；要算數，那筆的 `seq` 還得是那條現在的最後一列：
//!   他改成不要了、還在談、換了內容都會多一列，原本的交代就不算了，要重新交代。
//! - 一列 `mainline_settled` 不算數有兩種，要分開，混在一起不是主題整個不見，就是他不要的舊定案跑回來：
//!   - 他改口（`recanted`）：引它的任一筆，`seq` 跟同一條下一次交代的不同（沒有下一次的跟那條現在的最後一列比）。
//!     之後再怎麼重新交代，這一列都還是他改口。它寫入時換掉的（`over`）、再一路往前換掉的也不會回來
//!     （`covered`、`now`）；沒被它一路換掉過的不受影響，工作換主線後新主線上別件寫的也一樣。
//!   - 重寫過（`rewritten`）：沒有他改口，但引它的某一條後面還有下一次交代（`seq` 一樣，是 AI 自己重寫）。
//!     整列當成沒寫過，被它蓋掉的會回來。
//!
//!   一列引好幾條、只動一條，整列都算：那段文字講了好幾件事，其他條也要重新交代。
//! - 主線不存：讀的時候照寫它的那件往下找（`home`）的 `jobs.stream` 現查，換主線、之後才補上主線都自動對。
//!   主線空白的只跟同一件（`home` 一樣的）比。
//! - 核對與寫入同一個函式、同一筆交易（`write_settled`），有一行不合格就整份不存；先把整份寫進表再比，
//!   AI 重寫自己那一列時舊的那列已經是重寫過，不用寫「（換掉舊的）」。拿掉檢查 `tests/store_settled.rs` 會紅。
//! - 不加工作的版本號、不寫歷史，理由同 `sorted.rs`；做完、放棄的工作也收。
//!   只有一種會改狀態：交代完讓停在收尾的工作結束（`write_settled` 最後同一筆叫 `pass_if_settled`），那時照核准加版本號、寫歷史。
//! - 談定的事沒交代去處，工作不能結束（`holds`，擋在 `apply.rs` 的 `write`，只擋做完、不擋放棄與併進）。
//!   只擋有收尾那一關、或開著的格子（統籌）的步驟表：別的表最後一格是程式，沒有人會補交代，擋了就永遠結束不了。
//!   程式自己核准的路都先問 `leftovers::wrap_up`，它看到還差交代就不過，所以不會撞上 `write` 的擋、把整筆一起退掉；
//!   多一條自己核准的路要先問它（`tests/store_settled.rs` 掃原始碼那支會紅）。
//!   被擋時接下來會怎樣、怎麼補，各處都照 `then` 那一句印。
//! - 工作換到另一件（併進、重新開啟、改到別天做）時，`sorted.rs` 的 `follow` 叫 `carry` 把每一筆 `settled_to`
//!   照順序抄到新的那件、指向同一列 `mainline_settled`：主線不多一列，上面兩種不算數照舊逐筆判。
//!   主線本來空白的那件，補上主線或併進有主線的那件時不問「（換掉舊的）」：那一刻沒有 AI 可以問。
//!   同主題照他說的時間比，晚說的算數，原有的列在換掉過。
//!
//! - 從舊看板抄來的列（`board` 有值、沒有 `job_id`，抄的那一步在 `settled_pull.rs`）沒有人引它，上面兩種不算數的判法對它都是假的：
//!   範圍照登記的舊代號現查（`rows_in`），他說的時間用抄的時候記下的（`said_at`），舊看板表裡不見了（`gone_at`）算他改口（`recanted`）。
//!   其餘判法不分兩種，靠抄進來時記好的 `over`、`under` 認得（`covered`）。
//!
//! 這規則在規劃時拿最小原型隨機跑過幾千組操作，`tests/store_settled.rs` 的隨機那支照同樣的方式比。

use super::{frozen, load, mainline, parse_state};
use crate::store::codes::{code_of, label};
use crate::store::read::{Reader, child_busy};
use crate::store::sorted::{self, Entry, short_quote};
use crate::store::{AtClose, JobId, Millis, SettledPending, StoreError};
use crate::taipei::month_day;
use foreman_core::decide::{Status, Why};
use foreman_core::place;
use foreman_core::said::{SETTLED, plain, sort_name};
use foreman_core::table::{Body, Table, WRAP_UP};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 主題、內容、理由最多幾個字。內容照完成條件一條的上限；理由只要說得出為什麼只管這件。
/// 只管 AI 用指令寫的；把舊看板定過的事搬進來時不套這幾個上限（那邊最長一條三千多字），由搬的那一步自己定。
pub const TOPIC_MAX: usize = 40;
pub const BODY_MAX: usize = 500;
pub const WHY_MAX: usize = 200;
/// 照重新開啟、併進往下找最多幾步：鏈不會真的這麼長，只防資料檔被手改成繞圈。
const HOPS: usize = 20;

/// 要存的一行：哪幾條（`S2` 的 2）去哪裡。`line` 是檔裡第幾行。JSON 長相是指令通道格式的一部分（`inbox/wire.rs`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettledLine {
    pub line: usize,
    pub said: Vec<i64>,
    pub to: SettledGo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SettledGo {
    /// 寫回主線；`replace` 是寫了「（換掉舊的）」。
    Main {
        topic: String,
        body: String,
        replace: bool,
    },
    /// 只管這件。
    Here { why: String },
}

impl SettledLine {
    /// 這一行寫法哪裡不對；對的是 `None`。讀檔時先問一次，寫入時再問一次（通道可以不經指令送）。
    pub fn trouble(&self) -> Option<String> {
        if self.said.is_empty() {
            return Some("：要寫交代的是哪幾條（S 編號）".to_string());
        }
        match &self.to {
            SettledGo::Main { topic, body, .. } => (too_long(topic, "主題", TOPIC_MAX))
                .or_else(|| too_long(body, "內容", BODY_MAX))
                .or_else(|| {
                    let empty = topic_key(topic).is_empty();
                    empty.then(|| {
                        format!("：主題「{topic}」整個在括號裡，比不出是哪個主題，括號拿掉")
                    })
                }),
            SettledGo::Here { why } => too_long(why, "理由", WHY_MAX),
        }
    }
}

fn too_long(text: &str, name: &str, max: usize) -> Option<String> {
    let n = text.trim().chars().count();
    if plain(text).trim().is_empty() {
        Some(format!("：{name}是空的"))
    } else {
        (n > max).then(|| format!("：{name}最多 {max} 字，現在 {n} 字"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettledWrite {
    pub job: JobId,
    pub lines: Vec<SettledLine>,
}

/// 存好了：寫回主線幾條、只管這件幾條、算在哪條主線（空白是 `None`）、還有幾條沒交代，
/// 與這一份動到、存完變成沒有定案的主題。
/// `done` 是這一份讓停在收尾的工作結束了、結束後是第幾版；`at_wrap_up` 是存完還停在收尾（卡上的字要跟著換）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettledDone {
    pub main: usize,
    pub here: usize,
    pub line: Option<String>,
    pub left: usize,
    pub gone: Vec<Gone>,
    pub done: Option<i64>,
    pub at_wrap_up: bool,
}

/// 現在沒有定案、以前有過的主題：最近一次還站得住的那列（都被他改口了才用改口的那列）的全文與哪件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gone {
    pub topic: String,
    pub body: String,
    pub job: String,
}

/// 主線定過的一件。`said` 是引的那幾句（原話, 他說的時間），舊的在前；`job` 是在哪件談定的（從舊看板抄來的是 `None`，
/// 改記 `board` 舊看板的主線代號與 `source` 出處那格原文）；`on` 是比先後用的時間（`said_at`，沒有是 0）；
/// `olds` 是同主題換掉過的（沒重寫過的才列），新的在前，它們自己的 `olds` 是空的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainFact {
    pub id: i64,
    pub topic: String,
    pub body: String,
    pub said: Vec<(String, Millis)>,
    pub job: Option<JobId>,
    pub code: Option<String>,
    pub board: Option<String>,
    pub source: Option<String>,
    pub at: Millis,
    pub on: Millis,
    pub olds: Vec<MainFact>,
}

impl MainFact {
    /// 比先後用的時間（`fact` 照 `said_at` 算好放進 `on`）：抄來的沒有引到話，不能退回寫進來的時間，不然會被當成最新。
    pub fn said_at(&self) -> Millis {
        self.on
    }

    /// 在哪談定的：foreman 的寫那件（「C1090」）；抄來的寫「舊看板 T12」，從出處開頭「線 <代號>」抓，抓不到寫主線代號。
    pub fn by(&self) -> String {
        if let Some(job) = self.job {
            return label(job, self.code.as_deref());
        }
        let from = self.source.as_deref().and_then(line_code);
        format!("舊看板 {}", from.or(self.board.as_deref()).unwrap_or("?"))
    }

    /// 哪天：「12/29」；抄來的出處沒寫日期印「日期沒寫」。
    pub fn day(&self) -> String {
        match self.on {
            0 => "日期沒寫".to_string(),
            on => month_day(on),
        }
    }

    /// 一行看得懂的：「內容（12/29，C1090）」。
    pub fn shown(&self) -> String {
        format!("{}（{}，{}）", self.body, self.day(), self.by())
    }
}

/// 出處開頭「線 T12，…」的代號；不是這樣開頭的是 `None`。
fn line_code(source: &str) -> Option<&str> {
    let rest = source.trim_start().strip_prefix('線')?.trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// 一件工作談定的事各去了哪裡（`job settled`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettledView {
    /// 換到別件了：那件的編號，其餘都是空的（去處跟過去了，看那件）。
    pub moved: Option<String>,
    /// 「定了」、還沒有算數的去處的。
    pub left: Vec<Entry>,
    /// 寫回主線的：哪幾條、寫的那列（`olds` 是空的）、那列算在哪條主線（空白是 `None`）。
    /// 併進別件前在自己主線寫的，留在原本那條，跟 `line` 不同。
    pub main: Vec<(Vec<i64>, MainFact, Option<String>)>,
    /// 只管這件的：哪幾條、理由。
    pub here: Vec<(Vec<i64>, String)>,
    pub line: Option<String>,
    /// 這條主線（主線空白時是這件自己）現在有定案的主題。
    pub topics: Vec<String>,
    /// 最後一格的 AI 交的去處沒存進去的原因；補完了、沒有這種事是 `None`（`settle_wait::refused`）。
    pub refused: Option<String>,
    /// 停在看結論那一關：按〔收掉〕會寫與會跳過的條（`settle_wait::at_close`）；不在那一關是 `None`。
    pub at_close: Option<AtClose>,
    /// 收掉時 AI 那份有幾條沒寫進去、還沒交代（`settle_wait::missed_at_close`）。
    pub missed: Option<String>,
}

/// 最後一格（交剩下的事那格）的 AI 要交代的，派工單帶（`OrderBrief::settle`，`Reader::settle_brief` 組）。
/// 主題的全文不放這裡：放進 AI 資料夾的 `foreman-from-user/定過的事.md`，這裡只記行數與指紋。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderSettle {
    /// 算在哪條主線；空白是 `None`（只跟這件自己比）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// 還沒交代的每一條。
    #[serde(default)]
    pub left: Vec<SettleLeft>,
    /// 這條主線現在有定案的主題。
    #[serde(default)]
    pub topics: Vec<SettleTopic>,
    /// 以前有過、現在沒有定案的主題（比過的鍵）：寫「（換掉舊的）」算數，工人照 `judge_cover` 判要用。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub past: Vec<String>,
    /// `定過的事.md` 幾行、指紋；沒有主題、或放不進去是 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<SettleFile>,
}

/// 還沒交代的一條。`seq` 是組派工單時那條的最後一列：寫入時比，他之後改了內容就不照 AI 這份寫（`settle_wait.rs`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettleLeft {
    pub n: i64,
    pub gist: String,
    pub quote: String,
    pub at: Millis,
    pub seq: i64,
}

/// 主線現有的一個主題。`shown` 是一行看得懂的（內容、日期、哪件）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettleTopic {
    pub topic: String,
    pub key: String,
    pub at: Millis,
    pub shown: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettleFile {
    pub lines: usize,
    pub sha: String,
}

impl OrderSettle {
    /// 這個主題（比過的鍵）有沒有過：現在有定案，或以前有過。
    pub fn had(&self, key: &str) -> bool {
        self.topics.iter().any(|t| t.key == key) || self.past.iter().any(|p| p == key)
    }
}

/// 一條主線定過的事（`mainline settled`）。`listed` 是假的：查的字不在登記的清單裡，`name` 是原字，
/// 照原字查（舊工作的主線欄可能就寫那個字，寫入時也照原字歸）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainSettled {
    pub name: String,
    pub listed: bool,
    /// 現在算數的，新的在前；`olds` 是換掉過的。
    pub now: Vec<MainFact>,
    /// 現在沒有定案、以前有過的主題，每個主題一列（`gone` 挑的那列），新的在前。
    pub gone: Vec<MainFact>,
}

/// 交代過、後來不算數的一條（`job said` 存完點名）。`topic` 是原本寫回主線的主題，只管這件的是 `None`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lapsed {
    pub n: i64,
    pub topic: Option<String>,
    pub why: Lapse,
}

/// 為什麼不算數。印的字由指令那層挑。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lapse {
    /// 他改了這條。
    Changed,
    /// 這條沒動，一起交代的別條（這幾條）被他改了。
    WithChanged(Vec<i64>),
    /// 這條沒動，一起交代的別條（這幾條）被重新交代到別處。
    WithRedone(Vec<i64>),
    /// 上面都對不到（例如引同一列的是別件的話）：只說現在不算數。
    Gone,
}

/// 比主題用的鍵，跟舊看板 `wf` 的 `fact_key` 同規則：去掉 `**`、`~~`、反引號、結尾的括號註記，
/// 全形英數換半形，合併空白、不分大小寫。少了完整的 NFKC（只換全形英數與全形空白），不為它多加套件。
pub fn topic_key(topic: &str) -> String {
    let half: String = topic
        .chars()
        .map(|c| match c {
            '\u{3000}' => ' ',
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(u32::from(c) - 0xfee0).unwrap_or(c),
            c => c,
        })
        .collect();
    let mut s = half.replace("**", "").replace("~~", "").replace('`', "");
    // 結尾的括號註記一層一層拿掉：「每日數字（2026-10-27，T51）」算「每日數字」。
    loop {
        let t = s.trim_end();
        let Some(open) = t.strip_suffix(')').and_then(|b| b.rfind('(')) else {
            break;
        };
        if t[open + 1..t.len() - 1].contains(')') {
            break;
        }
        s = t[..open].to_string();
    }
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// 比主題的範圍：有主線的照主線，空白的只跟同一件（`home`）比。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Scope {
    Line(String),
    Home(JobId),
}

/// 一筆交代：哪件的第幾條，交代時那條的最後一列。
struct Cite {
    id: i64,
    job: JobId,
    n: i64,
    seq: i64,
}

fn cites(conn: &Connection, row: i64) -> Result<Vec<Cite>, StoreError> {
    let sql = "SELECT id, job_id, n, seq FROM settled_to WHERE settled = ?1 ORDER BY id";
    let mut stmt = conn.prepare(sql)?;
    let all = stmt.query_map([row], |r| {
        Ok(Cite {
            id: r.get(0)?,
            job: r.get(1)?,
            n: r.get(2)?,
            seq: r.get(3)?,
        })
    })?;
    Ok(all.collect::<Result<_, _>>()?)
}

/// 那一條現在的最後一列。
fn last_seq(conn: &Connection, job: JobId, n: i64) -> Result<Option<i64>, StoreError> {
    let sql = "SELECT max(seq) FROM said_sorted WHERE job_id = ?1 AND n = ?2";
    Ok(conn.query_row(sql, params![job, n], |r| r.get(0))?)
}

/// 同一條的下一次交代，那時的最後一列。
fn next_seq(conn: &Connection, c: &Cite) -> Result<Option<i64>, StoreError> {
    let sql =
        "SELECT seq FROM settled_to WHERE job_id = ?1 AND n = ?2 AND id > ?3 ORDER BY id LIMIT 1";
    Ok(conn
        .query_row(sql, params![c.job, c.n, c.id], |r| r.get(0))
        .optional()?)
}

/// 他改口了：引它的某一條在下一次交代之前（沒有下一次的，到現在）多了一列；
/// 從舊看板抄來的，舊看板表裡已經沒有它也算。
fn recanted(conn: &Connection, row: i64) -> Result<bool, StoreError> {
    let sql = "SELECT gone_at IS NOT NULL FROM mainline_settled WHERE id = ?1";
    if conn.query_row(sql, [row], |r| r.get::<_, bool>(0))? {
        return Ok(true);
    }
    for c in cites(conn, row)? {
        let after = match next_seq(conn, &c)? {
            Some(seq) => Some(seq),
            None => last_seq(conn, c.job, c.n)?,
        };
        if after != Some(c.seq) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// 引它的某一條後面還有下一次交代。
fn rewritten(conn: &Connection, row: i64) -> Result<bool, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM settled_to a JOIN settled_to b \
           ON b.job_id = a.job_id AND b.n = a.n AND b.id > a.id WHERE a.settled = ?1)";
    Ok(conn.query_row(sql, [row], |r| r.get(0))?)
}

/// AI 自己重寫掉的：整列當成沒寫過。
fn moved(conn: &Connection, row: i64) -> Result<bool, StoreError> {
    Ok(!recanted(conn, row)? && rewritten(conn, row)?)
}

fn stands(conn: &Connection, row: i64) -> Result<bool, StoreError> {
    Ok(!recanted(conn, row)? && !rewritten(conn, row)?)
}

/// 他說的時間：引的那幾句裡最晚的；沒有引到話的（從舊看板抄來的）用抄的時候記下的，再沒有是 0（排最舊）。
pub(super) fn said_at(conn: &Connection, row: i64) -> Result<Millis, StoreError> {
    let sql = "SELECT coalesce((SELECT max(s.said_at) FROM settled_to t \
         JOIN said_sorted s ON s.job_id = t.job_id AND s.seq = t.seq WHERE t.settled = ?1), \
         (SELECT said_at FROM mainline_settled WHERE id = ?1), 0)";
    Ok(conn.query_row(sql, [row], |r| r.get(0))?)
}

/// 一列算在哪件的主線：被重新開啟成另一件的換成新的那件；併進別件的，自己主線空白才換成併進的那件。
pub(in crate::store) fn home(conn: &Connection, job: JobId) -> Result<JobId, StoreError> {
    let mut at = job;
    for _ in 0..HOPS {
        let Some(w) = sorted::went(conn, at)? else {
            break;
        };
        let blank = w.stream.as_deref().is_none_or(|s| s.trim().is_empty());
        match (w.reopened, w.merged) {
            (Some(to), _) => at = to,
            (None, Some(to)) if blank => at = to,
            _ => break,
        }
    }
    Ok(at)
}

fn scope_line(scope: &Scope) -> Option<String> {
    match scope {
        Scope::Line(name) => Some(name.clone()),
        Scope::Home(_) => None,
    }
}

/// 這件算在哪條主線；空白是 `None`（交接全文寫「寫回這件」用）。
pub(in crate::store) fn line_of(
    conn: &Connection,
    job: JobId,
) -> Result<Option<String>, StoreError> {
    Ok(scope_line(&scope_of(conn, job)?))
}

fn scope_of(conn: &Connection, job: JobId) -> Result<Scope, StoreError> {
    let home = home(conn, job)?;
    let sql = "SELECT stream FROM jobs WHERE id = ?1";
    let stream: Option<Option<String>> = conn.query_row(sql, [home], |r| r.get(0)).optional()?;
    match stream.flatten().filter(|s| !s.trim().is_empty()) {
        Some(said) => Ok(Scope::Line(mainline::named(conn, &said)?)),
        None => Ok(Scope::Home(home)),
    }
}

/// 範圍裡的每一列（只看 `key` 的那幾列，`None` 是全部）：（編號, 鍵），照編號。
fn rows_in(
    conn: &Connection,
    scope: &Scope,
    key: Option<&str>,
) -> Result<Vec<(i64, String)>, StoreError> {
    let sql = "SELECT id, job_id, board, key FROM mainline_settled \
         WHERE ?1 IS NULL OR key = ?1 ORDER BY id";
    let mut stmt = conn.prepare(sql)?;
    let all = stmt.query_map([key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    type Row = (i64, Option<JobId>, Option<String>, String);
    let all: Vec<Row> = all.collect::<Result<_, _>>()?;
    let mut scopes: BTreeMap<JobId, Scope> = BTreeMap::new();
    let mut boards: BTreeMap<String, Scope> = BTreeMap::new();
    let mut out = Vec::new();
    for (id, job, board, key) in all {
        // 從舊看板抄來的沒有工作：照登記的舊代號現查算在哪條，之後改登記也自動對。
        let here = match (job, board) {
            (Some(job), _) => {
                let s = match scopes.get(&job) {
                    Some(s) => s.clone(),
                    None => scope_of(conn, job)?,
                };
                scopes.insert(job, s.clone());
                s
            }
            (None, Some(code)) => {
                let s = match boards.get(&code) {
                    Some(s) => s.clone(),
                    None => Scope::Line(mainline::named(conn, &code)?),
                };
                boards.insert(code, s.clone());
                s
            }
            // 表的檢查條件不允許；資料檔被手改過時跳過那列，不讓整個查詢失敗。
            (None, None) => continue,
        };
        if &here == scope {
            out.push((id, key));
        }
    }
    Ok(out)
}

/// 範圍裡這個主題沒重寫過的每一列，`skip` 的除外。
fn past(conn: &Connection, scope: &Scope, key: &str, skip: &[i64]) -> Result<Vec<i64>, StoreError> {
    let mut out = Vec::new();
    for (id, _) in rows_in(conn, scope, Some(key))? {
        if !skip.contains(&id) && !moved(conn, id)? {
            out.push(id);
        }
    }
    Ok(out)
}

/// 這個主題現在算數的那列；沒有是 `None`。照他說的時間由晚到早看，第一列站得住的就是它。
/// 被他改口的那列換掉過的（`covered`）先拿掉：他說不要了，不代表要回到舊的；
/// 但只拿掉它一路換掉過的，蓋不掉之後才寫的；工作換主線之後新主線上別件寫的，沒被它換掉過就不受影響。
pub(super) fn now(
    conn: &Connection,
    scope: &Scope,
    key: &str,
    skip: &[i64],
) -> Result<Option<i64>, StoreError> {
    let gone = covered(conn, key, skip)?;
    let mut rows = Vec::new();
    for id in past(conn, scope, key, skip)? {
        if !gone.contains(&id) {
            rows.push((said_at(conn, id)?, id));
        }
    }
    rows.sort_unstable_by(|a, b| b.cmp(a));
    for (_, id) in rows {
        if !recanted(conn, id)? {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// 範圍裡這個主題被他改口的 foreman 列，他說得最晚的那列；沒有是 `None`（`settled_pull.rs` 抄進來時記 `under` 用）。
pub(super) fn latest_recanted(
    conn: &Connection,
    scope: &Scope,
    key: &str,
    skip: &[i64],
) -> Result<Option<i64>, StoreError> {
    let mut best = None;
    for id in past(conn, scope, key, skip)? {
        let sql = "SELECT job_id IS NOT NULL FROM mainline_settled WHERE id = ?1";
        let ours: bool = conn.query_row(sql, [id], |r| r.get(0))?;
        if ours && recanted(conn, id)? {
            let at = said_at(conn, id)?;
            if best.is_none_or(|(b, _)| at > b) {
                best = Some((at, id));
            }
        }
    }
    Ok(best.map(|(_, id)| id))
}

/// 這個主題裡，被他改口的那幾列寫入當下換掉的列，再一路往前追它們換掉的。
/// 不分現在算在哪條主線：寫的那件之後換了主線，他不要的舊定案也不會在原本那條跑回來。
/// 他改口的是 foreman 寫的（不是舊看板拿掉的）時，路上另外帶兩種抄來的列、也接著往前追：
/// 抄進來時壓在路上哪一列底下的（`under`），與路上抄來的列算在同一條主線（舊看板代號照現在的登記換）、比它早的（抄來的互相不記 `over`）。
/// 舊看板拿掉的只帶 `over`：同一條主線裡早的那列照樣算數。
fn covered(conn: &Connection, key: &str, skip: &[i64]) -> Result<BTreeSet<i64>, StoreError> {
    let sql =
        "SELECT id, over, under, board, coalesce(said_at, 0) FROM mainline_settled WHERE key = ?1";
    let mut stmt = conn.prepare(sql)?;
    let all = stmt.query_map([key], |r| {
        Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
    })?;
    type Row = (Option<i64>, Option<i64>, Option<String>, Millis);
    let rows: BTreeMap<i64, Row> = all.collect::<Result<_, _>>()?;
    // 舊看板代號現在登記在哪條主線：好幾個代號登記到同一條時，彼此也算同一張表。
    let mut lines: BTreeMap<&str, String> = BTreeMap::new();
    for (_, _, code, _) in rows.values() {
        if let Some(code) = code.as_deref()
            && !lines.contains_key(code)
        {
            lines.insert(code, mainline::named(conn, code)?);
        }
    }
    let line = |code: &Option<String>| code.as_deref().and_then(|c| lines.get(c));
    let mut out = BTreeSet::new();
    for (&id, (_, _, board, _)) in &rows {
        if skip.contains(&id) || !recanted(conn, id)? {
            continue;
        }
        let his = board.is_none();
        let mut path = vec![id];
        let mut i = 0;
        while let Some(&x) = path.get(i) {
            i += 1;
            let Some((over, _, code, on)) = rows.get(&x) else {
                continue;
            };
            let mut next: Vec<i64> = over.iter().copied().collect();
            if his {
                for (&b, (_, under, b_code, b_on)) in &rows {
                    let older_same =
                        line(code).is_some() && line(b_code) == line(code) && b_on <= on;
                    if b != x && (*under == Some(x) || older_same) {
                        next.push(b);
                    }
                }
            }
            for n in next {
                if !path.contains(&n) {
                    out.insert(n);
                    path.push(n);
                }
            }
        }
    }
    Ok(out)
}

/// 一列的內容；`olds` 留空。
fn fact(conn: &Connection, row: i64) -> Result<MainFact, StoreError> {
    let sql = "SELECT job_id, topic, body, at, board, source FROM mainline_settled WHERE id = ?1";
    type Row = (
        Option<JobId>,
        String,
        String,
        Millis,
        Option<String>,
        Option<String>,
    );
    let (job, topic, body, at, board, source): Row = conn.query_row(sql, [row], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
        ))
    })?;
    // `follow` 抄過去的那幾筆引的是同一句，只列一次。
    let sql = "SELECT DISTINCT s.quote, s.said_at FROM settled_to t \
         JOIN said_sorted s ON s.job_id = t.job_id AND s.seq = t.seq WHERE t.settled = ?1 ORDER BY s.said_at, s.quote";
    let mut stmt = conn.prepare(sql)?;
    let said = stmt.query_map([row], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(MainFact {
        id: row,
        topic,
        body,
        said: said.collect::<Result<_, _>>()?,
        job,
        code: job.map(|j| code_of(conn, j)).transpose()?.flatten(),
        board,
        source,
        at,
        on: said_at(conn, row)?,
        olds: Vec::new(),
    })
}

/// 現在沒有定案、以前有過時，要提醒的那列：最近一次還站得住的，都被他改口了才用改口的。
fn gone(conn: &Connection, scope: &Scope, key: &str) -> Result<Option<MainFact>, StoreError> {
    if now(conn, scope, key, &[])?.is_some() {
        return Ok(None);
    }
    let mut rows = Vec::new();
    for id in past(conn, scope, key, &[])? {
        rows.push((stands(conn, id)?, said_at(conn, id)?, id));
    }
    rows.sort_unstable();
    rows.last().map(|(.., id)| fact(conn, *id)).transpose()
}

/// 一條現在算數的去處：（寫回主線的那列, 只管這件的理由, 交代的時間）。
type Place = (Option<i64>, Option<String>, Millis);

/// 沒有、或不算數了是 `None`。
fn standing(conn: &Connection, job: JobId, n: i64) -> Result<Option<Place>, StoreError> {
    let sql = "SELECT seq, settled, why, at FROM settled_to WHERE job_id = ?1 AND n = ?2 ORDER BY id DESC LIMIT 1";
    let last: Option<(i64, Option<i64>, Option<String>, Millis)> = conn
        .query_row(sql, params![job, n], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    let Some((seq, row, why, at)) = last else {
        return Ok(None);
    };
    if last_seq(conn, job, n)? != Some(seq) {
        return Ok(None);
    }
    if let Some(row) = row
        && !stands(conn, row)?
    {
        return Ok(None);
    }
    Ok(Some((row, why, at)))
}

/// 還沒交代的：分成「定了」、沒有算數的去處的，照編號。
pub(in crate::store) fn left(conn: &Connection, job: JobId) -> Result<Vec<Entry>, StoreError> {
    let mut out = Vec::new();
    for e in sorted::entries(conn, job)? {
        if e.kind == SETTLED && standing(conn, job, e.n)?.is_none() {
            out.push(e);
        }
    }
    Ok(out)
}

/// 範圍裡現在有定案的每一件，新的在前；`olds` 照填。
fn facts_in(conn: &Connection, scope: &Scope) -> Result<Vec<MainFact>, StoreError> {
    let keys: BTreeSet<String> = rows_in(conn, scope, None)?
        .into_iter()
        .map(|(_, k)| k)
        .collect();
    let mut out = Vec::new();
    for key in keys {
        let Some(top) = now(conn, scope, &key, &[])? else {
            continue;
        };
        let mut f = fact(conn, top)?;
        for id in past(conn, scope, &key, &[top])? {
            f.olds.push(fact(conn, id)?);
        }
        f.olds
            .sort_by_key(|o| std::cmp::Reverse((o.said_at(), o.id)));
        out.push(f);
    }
    out.sort_by_key(|f| std::cmp::Reverse((f.said_at(), f.id)));
    Ok(out)
}

/// 範圍裡現在沒有定案、以前有過的主題，每個主題一列，新的在前。挑哪列、現在算數的不列，都照 `gone`。
fn gone_in(conn: &Connection, scope: &Scope) -> Result<Vec<MainFact>, StoreError> {
    let keys: BTreeSet<String> = rows_in(conn, scope, None)?
        .into_iter()
        .map(|(_, k)| k)
        .collect();
    let mut out = Vec::new();
    for key in keys {
        out.extend(gone(conn, scope, &key)?);
    }
    out.sort_by_key(|f| std::cmp::Reverse((f.said_at(), f.id)));
    Ok(out)
}

/// 還沒交代的裡，交代過、後來不算數的那幾條；從沒交代過的不列。判法照 `standing` 的兩步：
/// 先看這條自己被改了沒（`last_seq`），再看一起交代的別條是被他改了還是重新交代（`next_seq`）。
fn lapsed(conn: &Connection, job: JobId) -> Result<Vec<Lapsed>, StoreError> {
    let sql =
        "SELECT seq, settled FROM settled_to WHERE job_id = ?1 AND n = ?2 ORDER BY id DESC LIMIT 1";
    let mut out = Vec::new();
    for e in left(conn, job)? {
        let last: Option<(i64, Option<i64>)> = conn
            .query_row(sql, params![job, e.n], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((seq, row)) = last else {
            continue;
        };
        let topic = match row {
            Some(row) => Some(fact(conn, row)?.topic),
            None => None,
        };
        let why = match row {
            _ if last_seq(conn, job, e.n)? != Some(seq) => Lapse::Changed,
            Some(row) => with_others(conn, job, e.n, row)?,
            // 只管這件、這條沒改就一定算數，不會在 `left` 裡；防萬一照「不算數」說。
            None => Lapse::Gone,
        };
        out.push(Lapsed { n: e.n, topic, why });
    }
    Ok(out)
}

/// 這條自己沒動、它寫回的那列卻不算數：看同一列在同一件裡的別條。他改了的先說，再說重新交代的。
fn with_others(conn: &Connection, job: JobId, n: i64, row: i64) -> Result<Lapse, StoreError> {
    let (mut changed, mut redone) = (BTreeSet::new(), BTreeSet::new());
    for c in cites(conn, row)? {
        if c.job != job || c.n == n {
            continue;
        }
        match next_seq(conn, &c)? {
            Some(seq) if seq == c.seq => redone.insert(c.n),
            Some(_) => changed.insert(c.n),
            None if last_seq(conn, c.job, c.n)? != Some(c.seq) => changed.insert(c.n),
            None => false,
        };
    }
    Ok(if !changed.is_empty() {
        Lapse::WithChanged(changed.into_iter().collect())
    } else if !redone.is_empty() {
        Lapse::WithRedone(redone.into_iter().collect())
    } else {
        Lapse::Gone
    })
}

/// 工作換到另一件時，把舊的那件交代過的每一筆照順序抄到新的那件（`sorted.rs` 的 `follow` 叫）。
/// `last` 是第幾條要加的位移、`seqs` 是舊的每一列抄成新的哪一列，都跟 `follow` 抄分好的那份同一套。
/// 指向主線同一列、理由與時間照抄：同一條看最後一筆、AI 重寫過、只管這件照（時間, 理由）分組，在新的那件判出來都一樣。
/// 對不到新列的不抄（交代時那列一定在，不該發生）：那條在新的那件列成還沒交代，寧可多擋、不錯列成交代過。
pub(in crate::store) fn carry(
    conn: &Connection,
    (old, new): (JobId, JobId),
    last: i64,
    seqs: &BTreeMap<i64, i64>,
) -> Result<(), StoreError> {
    let sql = "SELECT n, seq, settled, why, at FROM settled_to WHERE job_id = ?1 ORDER BY id";
    let mut stmt = conn.prepare(sql)?;
    let all = stmt.query_map([old], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })?;
    type Row = (i64, i64, Option<i64>, Option<String>, Millis);
    let all: Vec<Row> = all.collect::<Result<_, _>>()?;
    let sql =
        "INSERT INTO settled_to (job_id, n, seq, settled, why, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
    for (n, seq, row, why, at) in all {
        if let Some(to) = seqs.get(&seq) {
            conn.execute(sql, params![new, n + last, to, row, why, at])?;
        }
    }
    Ok(())
}

/// 一行不收：第幾行、為什麼；整份都不存（字見 `StoreError::SaidRefused`）。
fn refuse<T>(line: usize, why: String) -> Result<T, StoreError> {
    Err(StoreError::SaidRefused { line, why })
}

/// 核對並存下一份交代。檢查與寫入都在這一筆交易裡、由這支依序叫（檔頭）：
/// 先逐行核對、再整份寫進去、再拿新寫的跟其餘的比並記下換掉了哪列，有一處不收就整筆不 commit。
/// 編輯器那條路（`job settled`）：開交易、核對並寫入（`settle_in`）、推一次停在收尾的，commit。
pub(in crate::store) fn write_settled(
    conn: &mut Connection,
    now_ms: Millis,
    w: &SettledWrite,
) -> Result<SettledDone, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut done = settle_in(&tx, now_ms, w.job, &w.lines)?;
    // 最後一條交代完，停在收尾的就該結束；沒有別的事會再推它。拿掉 tests/store_settled.rs 會紅。
    // 最後一格那條路（`settle_wait.rs`）不在這裡推：它在 `apply_in` 裡，那裡收下結果後本來就會推。
    done.done = super::leftovers::pass_if_settled(&tx, now_ms, w.job)?.map(|a| a.version);
    done.at_wrap_up = still_wrapping(&tx, w.job)?;
    tx.commit()?;
    Ok(done)
}

/// 核對並寫入一份交代，交易由呼叫的開（編輯器那條路 `write_settled`、最後一格那條路 `settle_wait::apply`）。
/// 工作要在、沒換到別件；有一行不合格回 `SaidRefused`，呼叫的整份退掉。`done`、`at_wrap_up` 留給呼叫的填。
pub(in crate::store) fn settle_in(
    conn: &Connection,
    now_ms: Millis,
    job: JobId,
    lines: &[SettledLine],
) -> Result<SettledDone, StoreError> {
    if sorted::went(conn, job)?.is_none() {
        return Err(StoreError::NoSuchJob(job));
    }
    let first = lines.first().map_or(1, |l| l.line);
    if let Some(to) = sorted::moved_to(conn, job)? {
        let to = label(to, code_of(conn, to)?.as_deref());
        return refuse(
            first,
            format!("：這件已經換成 {to}，交代過的都跟過去了；還沒交代的在那件交代"),
        );
    }
    if lines.is_empty() {
        return refuse(1, "：這份是空的，沒有東西可以交代".to_string());
    }
    let scope = scope_of(conn, job)?;
    let touched = check_lines(conn, job, lines)?;
    let put = insert_lines(conn, job, now_ms, lines)?;
    cover_older(conn, &scope, &put.new)?;
    let lost = topics_left_empty(conn, &scope, &touched)?;
    Ok(SettledDone {
        main: put.main,
        here: put.here,
        line: scope_line(&scope),
        left: left(conn, job)?.len(),
        gone: lost,
        done: None,
        at_wrap_up: false,
    })
}

/// 這件現在停在收尾（`write_settled`、`write_sorted` 存完問，決定要不要叫畫面整頁重抓）。
pub(in crate::store) fn still_wrapping(conn: &Connection, job: JobId) -> Result<bool, StoreError> {
    let sql = format!(
        "SELECT {} FROM jobs WHERE id = ?1",
        crate::store::read::wrapping("jobs")
    );
    let at: Option<bool> = conn.query_row(&sql, [job], |r| r.get(0)).optional()?;
    Ok(at.unwrap_or(false))
}

/// 給人看的那一條：白話，沒有白話用引的那段。
fn gist_of(e: &Entry) -> String {
    match plain(&e.gist).trim() {
        "" => short_quote(&e.quote),
        g => g.to_string(),
    }
}

/// 還在談的那幾件（不管 PR 合了沒）。
fn talking(conn: &Connection, job: JobId) -> Result<Vec<Entry>, StoreError> {
    Ok(sorted::still_talking(conn, job)?.map_or_else(Vec::new, |t| t.list))
}

/// 停在收尾、剩下的事都處理完時還差的：沒交代的，與還在談的；都沒有回 `None`（`leftovers::wrap_up` 叫）。
/// `listed` 是假的（沒交過剩下的事清單）時不看還在談：那種本來就要使用者看過再核准，他按的當下自己知道。
pub(in crate::store) fn pending(
    conn: &Connection,
    job: JobId,
    listed: bool,
) -> Result<Option<SettledPending>, StoreError> {
    let left = left(conn, job)?;
    let talking = if listed {
        talking(conn, job)?
    } else {
        Vec::new()
    };
    let Some(first) = left.first().or(talking.first()) else {
        return Ok(None);
    };
    Ok(Some(SettledPending {
        left: left.len(),
        talking: talking.len(),
        first: gist_of(first),
    }))
}

/// 這種步驟表結束時擋不擋沒交代的：有收尾那一關，或有開著的格子（統籌）。
fn blocks(table: &Table) -> bool {
    let wraps = |s: &foreman_core::table::Step| matches!(&s.body, Body::Gate { ask: Some(a), .. } if a == WRAP_UP);
    table.leads() || table.steps.iter().any(wraps)
}

/// 這件要變成做完時問（`apply.rs` 的 `write`）：談定的事還有沒交代的、而且這種步驟表會擋，回要回的錯；不擋回 `None`。
/// 只看沒交代的、不看還在談：還在談時使用者本人在終端機核准照樣結束。讀的是寫入前的那一列（同一筆交易，還沒改）。
pub(in crate::store) fn holds(
    conn: &Connection,
    job: JobId,
) -> Result<Option<StoreError>, StoreError> {
    let left = left(conn, job)?;
    if left.is_empty() {
        return Ok(None);
    }
    let row = load(conn, job)?;
    if !blocks(&frozen(conn, &row.fingerprint)?.table) {
        return Ok(None);
    }
    let name = label(job, code_of(conn, job)?.as_deref());
    let each: Vec<String> = (left.iter())
        .map(|e| format!("S{} {}", e.n, gist_of(e)))
        .collect();
    let next = next(conn, job)?;
    Ok(Some(StoreError::SettledLeft(format!(
        "無法結束：尚有 {} 項已定案事項未交代（{}）。請在編輯器貼上「接手 {name}」補齊，補齊後{}",
        left.len(),
        each.join("；"),
        tail(&next, &name, true)
    ))))
}

/// 交剩下的事那一格（最後一格）在哪：還沒走到、正在做、停在那格。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LastAi {
    Ahead,
    Running,
    /// 停在那格：補過還錯（`WaitingYou`，原因是沒做完）、人叫停（`Halted`）都是。再跑那格（〔重試〕〔開始〕）AI 會再交代，
    /// 不想等就接手自己補，同 `worker/settle.rs` 的 `still_wrong`。
    Stopped,
}

/// 補完交代之後會怎樣（`then` 的十種，由上往下第一個符合的）。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Next {
    /// 已經做完或放棄。
    Ended,
    /// 這種步驟表結束時不擋。
    NoBlock,
    /// 還沒走到收尾或統籌那格。
    Early,
    /// 停在看結論那一關：結論那格交的去處按〔收掉〕才寫（`settle_wait::at_close`）。
    AtClose(AtClose),
    /// 還沒做完交剩下的事那一格（最後一格），那格的 AI 會自己交代（`settle_wait.rs`）。
    AtEnd(LastAi),
    /// 停在收尾、還有幾件剩下的事。
    Leftovers(i64),
    /// 停在收尾、交過清單、還有幾件還在談。
    Talking(usize),
    /// 統籌停在開著的那格：底下還有沒結束的嗎。
    Lead { busy: bool },
    /// 停在收尾、不在本週或沒按開始；`listed` 是交過清單。
    NotNow { listed: bool },
    /// 停在收尾、沒交過清單：要使用者本人核准，`version` 是現在第幾版。
    NoList { version: i64 },
    /// 停在收尾、什麼都不差：補完就自己結束。
    Itself,
}

fn next(conn: &Connection, job: JobId) -> Result<Next, StoreError> {
    let row = load(conn, job)?;
    let status = parse_state(&row)?.status;
    if matches!(status, Status::Done | Status::Cancelled) || row.place == place::Place::Dropped {
        return Ok(Next::Ended);
    }
    let table = frozen(conn, &row.fingerprint)?.table;
    if !blocks(&table) {
        return Ok(Next::NoBlock);
    }
    match status {
        Status::WaitingChildren {
            run, open: true, ..
        } => {
            let sql = format!(
                "SELECT EXISTS (SELECT 1 FROM jobs WHERE parent_job = ?1 AND parent_run = ?2 AND {})",
                child_busy("jobs")
            );
            let run = i64::try_from(run).unwrap_or(i64::MAX);
            let busy = conn.query_row(&sql, rusqlite::params![job, run], |r| r.get(0))?;
            return Ok(Next::Lead { busy });
        }
        Status::WaitingYou {
            why: Why::WrapUp, ..
        } => {}
        _ => {
            if let Some(close) = super::settle_wait::at_close(conn, job)? {
                return Ok(Next::AtClose(close));
            }
            let at_end = last_ai_ahead(&table, &status).map(Next::AtEnd);
            return Ok(at_end.unwrap_or(Next::Early));
        }
    }
    let open = super::leftovers::open_count(conn, job)?;
    if open > 0 {
        return Ok(Next::Leftovers(open));
    }
    let sql = "SELECT EXISTS (SELECT 1 FROM leftover_lists WHERE job_id = ?1)";
    let listed: bool = conn.query_row(sql, [job], |r| r.get(0))?;
    let talking = talking(conn, job)?.len();
    Ok(if listed && talking > 0 {
        Next::Talking(talking)
    } else if !place::may_go(row.place, row.started) {
        Next::NotNow { listed }
    } else if !listed {
        Next::NoList {
            version: row.version,
        }
    } else {
        Next::Itself
    })
}

/// 現在這格（含）往後有交剩下的事那一格：那格的 AI 會交代（`worker/watch.rs` 的 `settle_for` 一律帶）。
/// 回那格在哪（`LastAi`）；沒有是 `None`。停在看結論那一關的由 `next` 先判成 `AtClose`，走不到這裡。
fn last_ai_ahead(table: &Table, status: &Status) -> Option<LastAi> {
    let (from, here) = match status {
        Status::Pending => (0, LastAi::Ahead),
        Status::Ready { step } => (*step, LastAi::Ahead),
        Status::Running { step, .. } => (*step, LastAi::Running),
        Status::WaitingYou { step, .. } | Status::Halted { step } => (*step, LastAi::Stopped),
        _ => return None,
    };
    let at = (table.steps.iter().enumerate().skip(from)).find(|(_, s)| s.gives_leftovers())?;
    Some(if at.0 == from { here } else { LastAi::Ahead })
}

/// 接在「補完之後」（`after` 為真）或單獨成句的那半句。`Ended`、`NoBlock`、`Early` 由 `then` 自己寫。
fn tail(next: &Next, name: &str, after: bool) -> String {
    match next {
        Next::Ended => "此工作已結束，補交的內容仍會記錄".to_string(),
        Next::NoBlock => "此類工作結束時不檢查，補交的內容仍會記錄".to_string(),
        Next::Early | Next::AtClose(_) | Next::AtEnd(_) => "執行到最後一步才會結束".to_string(),
        Next::Leftovers(n) if after => format!("其餘 {n} 項遺留事項也處理完畢後才會結束"),
        Next::Leftovers(n) => format!("其餘 {n} 項遺留事項處理完畢後才會結束"),
        Next::Talking(n) => format!("尚有 {n} 項仍在討論，定案或確認不要後才會結束"),
        Next::Lead { busy: true } if after => "底下都結束後再按〔結束工作〕".to_string(),
        Next::Lead { busy: true } => "底下都結束後按〔結束工作〕就結束".to_string(),
        Next::Lead { busy: false } if after => "再按一次〔結束工作〕".to_string(),
        Next::Lead { busy: false } => "按〔結束工作〕就結束".to_string(),
        Next::NotNow { listed: true } => "移回本週並按開始即可結束".to_string(),
        Next::NotNow { listed: false } => {
            "移回本週並按開始，再由使用者在自己的終端機核准才會結束（未提交遺留事項清單；網頁的收尾階段沒有核准按鈕）"
                .to_string()
        }
        Next::NoList { version } => format!(
            "需由使用者在自己的終端機執行 foreman job approve {name} --seen {version} 才會結束\
             （未提交遺留事項清單；網頁的收尾階段沒有核准按鈕，編輯器中的 AI 也無法執行）"
        ),
        Next::Itself if after => "即自動結束".to_string(),
        Next::Itself => "會自動結束".to_string(),
    }
}

/// 談定的事補完之後會怎樣，整句：被擋時、`job settled` 存完、`job show`、接手、剩事的回話都印這一句。
/// 還有沒交代的，前面先寫「還有 N 件談定的事沒交代，補完之後」。
/// 最後一格的 AI 交的去處沒存進去、還沒補完時，前面先寫原因（`settle_wait::refused`），免得補的人不知道為什麼 AI 交了還在這裡；
/// 收掉時有幾行被跳過的，寫那幾條（`settle_wait::missed_at_close`），有原因那句時不重複。
pub(in crate::store) fn then(conn: &Connection, job: JobId) -> Result<String, StoreError> {
    let n = left(conn, job)?.len();
    let next = next(conn, job)?;
    let name = label(job, code_of(conn, job)?.as_deref());
    let why = match super::settle_wait::refused(conn, job)? {
        Some(w) => format!("最後一步的 AI 提交的去處未儲存：{w}。"),
        None => super::settle_wait::missed_at_close(conn, job)?
            .map_or(String::new(), |m| format!("{m}。")),
    };
    Ok(why
        + &match (&next, n) {
            (_, 0) | (Next::Ended, _) => tail(&next, &name, false),
            (Next::NoBlock, _) => {
                format!("尚有 {n} 項已定案事項未交代；{}", tail(&next, &name, false))
            }
            (Next::Early, _) => {
                format!("尚有 {n} 項已定案事項未交代，須在執行到最後一步前補齊，否則無法結束")
            }
            (Next::AtClose(c), _) => at_close_says(n, c, &name),
            (Next::AtEnd(LastAi::Ahead), _) => format!(
                "尚有 {n} 項已定案事項未交代：尚未執行到提交遺留事項的步驟，最後一步的 AI 會交代，未交代的再補"
            ),
            (Next::AtEnd(LastAi::Running), _) => format!(
                "尚有 {n} 項已定案事項未交代：提交遺留事項的步驟執行中，該步驟的 AI 會交代，未交代的再補"
            ),
            (Next::AtEnd(LastAi::Stopped), _) => format!(
                "尚有 {n} 項已定案事項未交代：提交遺留事項的步驟已停止，重新執行該步驟時 AI 會再交代；如不等待，請在編輯器貼上「接手 {name}」自行補齊"
            ),
            _ => format!(
                "尚有 {n} 項已定案事項未交代，補齊後{}",
                tail(&next, &name, true)
            ),
        })
}

/// 停在看結論那一關時 `then` 那句（`Next::AtClose`）。
fn at_close_says(n: usize, c: &AtClose, name: &str) -> String {
    let ns = |all: &[i64]| {
        all.iter()
            .map(|k| format!("S{k}"))
            .collect::<Vec<_>>()
            .join("、")
    };
    if c.write.is_empty() && c.skip.is_empty() {
        return format!(
            "尚有 {n} 項已定案事項未交代：結論未寫明去處，請按〔接受結論〕後在編輯器貼上「接手 {name}」補齊，或按〔退回重寫〕讓 AI 重新交代"
        );
    }
    let mut out = format!("尚有 {n} 項已定案事項未交代：");
    if !c.write.is_empty() {
        out.push_str(&format!(
            "結論最後一段已寫明其中 {} 項的去處，按〔接受結論〕即寫入；未寫明或無法寫入的再補",
            c.write.len()
        ));
    }
    if !c.skip.is_empty() {
        let sep = if c.write.is_empty() { "" } else { "。" };
        out.push_str(&format!(
            "{sep}結論中 {} 那一行已由編輯器先行修改，接受結論時不寫入，以編輯器那份為準，未交代的再補",
            ns(&c.skip)
        ));
    }
    out
}

/// 逐行核對：引的每條要是這件現在「定了」的、一份裡不重複、同主題寫成同一行。
/// 回這一份動到的主題（新寫的，與這次重寫掉的那幾列的），存完要看它們有沒有變成沒定案。
fn check_lines(
    conn: &Connection,
    job: JobId,
    lines: &[SettledLine],
) -> Result<BTreeSet<String>, StoreError> {
    let entries = sorted::entries(conn, job)?;
    let mut touched: BTreeSet<String> = BTreeSet::new();
    let (mut ns, mut keys) = (BTreeSet::new(), BTreeMap::new());
    for l in lines {
        let no = |why: String| refuse(l.line, why);
        if let Some(why) = l.trouble() {
            return no(why);
        }
        for n in &l.said {
            let Some(e) = entries.iter().find(|e| e.n == *n) else {
                return no(format!("：沒有 S{n} 這一條"));
            };
            if e.kind != SETTLED {
                let was = sort_name(&e.kind);
                return no(format!("：S{n} 現在是{was}，只有定了的要交代"));
            }
            if !ns.insert(*n) {
                return no(format!("：S{n} 在這份裡寫了兩次，一條只交代一次"));
            }
            let sql = "SELECT m.key FROM settled_to t JOIN mainline_settled m ON m.id = t.settled \
                 WHERE t.job_id = ?1 AND t.n = ?2 ORDER BY t.id DESC LIMIT 1";
            let was: Option<String> = conn
                .query_row(sql, params![job, n], |r| r.get(0))
                .optional()?;
            touched.extend(was);
        }
        if let SettledGo::Main { topic, .. } = &l.to {
            let key = topic_key(topic);
            if let Some(other) = keys.insert(key.clone(), l.line) {
                return no(format!("：跟第 {other} 行是同一個主題，寫成同一行"));
            }
            touched.insert(key);
        }
    }
    Ok(touched)
}

/// 整份寫進去之後：新寫回主線的每一列（列號與它那一行），寫回幾條、只管這件幾條。
struct Inserted<'a> {
    new: Vec<(i64, &'a SettledLine)>,
    main: usize,
    here: usize,
}

/// 把整份寫進去：寫回主線的一行一列，每條引到的話記它交代到哪。
fn insert_lines<'a>(
    conn: &Connection,
    job: JobId,
    now_ms: Millis,
    lines: &'a [SettledLine],
) -> Result<Inserted<'a>, StoreError> {
    let mut put = Inserted {
        new: Vec::new(),
        main: 0,
        here: 0,
    };
    for l in lines {
        let (row, why) = match &l.to {
            SettledGo::Main { topic, body, .. } => {
                let sql = "INSERT INTO mainline_settled (job_id, topic, key, body, at) VALUES (?1, ?2, ?3, ?4, ?5)";
                let (topic, body) = (topic.trim(), body.trim());
                conn.execute(sql, params![job, topic, topic_key(topic), body, now_ms])?;
                put.main += 1;
                (Some(conn.last_insert_rowid()), None)
            }
            SettledGo::Here { why } => {
                put.here += 1;
                (None, Some(why.trim()))
            }
        };
        for n in &l.said {
            let seq = last_seq(conn, job, *n)?;
            let sql = "INSERT INTO settled_to (job_id, n, seq, settled, why, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
            conn.execute(sql, params![job, n, seq, row, why, now_ms])?;
        }
        if let Some(row) = row {
            put.new.push((row, l));
        }
    }
    Ok(put)
}

/// 寫回主線的一行跟那個主題的現況比，哪裡不收（`judge_cover`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    /// 已經有定案，沒寫「（換掉舊的）」。
    NeedsReplace,
    /// 拿他比較早說的，換掉比較晚說的。
    Older,
    /// 寫了「（換掉舊的）」，那個主題卻從來沒有過。
    NoSuchTopic,
}

/// 同主題、換掉、早晚三種判斷，store 寫入時（`cover_older`）與工人查 AI 交的（`worker/settle.rs`）共用這一支，不各寫一份。
/// `said`：這一行引的話裡最晚說的；`old`：那個主題現在算數那列的說的時間；`had`：那個主題有過沒重寫掉的列（`old` 有就算有）。
pub fn judge_cover(replace: bool, said: Millis, old: Option<Millis>, had: bool) -> Option<Cover> {
    match old {
        Some(_) if !replace => Some(Cover::NeedsReplace),
        Some(o) if said < o => Some(Cover::Older),
        None if replace && !had => Some(Cover::NoSuchTopic),
        _ => None,
    }
}

/// 拿新寫的每一列跟這份以外的比：同主題已有定案要寫「（換掉舊的）」、不能拿較早說的換較晚說的、
/// 寫了換掉卻沒有那個主題多半是打錯。收的話把換掉的那列記進 `over`，他之後改口時只讓它失效（`covered`）。
fn cover_older(
    conn: &Connection,
    scope: &Scope,
    new: &[(i64, &SettledLine)],
) -> Result<(), StoreError> {
    let skip: Vec<i64> = new.iter().map(|(row, _)| *row).collect();
    let place = match scope {
        Scope::Line(name) => format!("主線「{name}」"),
        Scope::Home(_) => "這件".to_string(),
    };
    for (row, l) in new {
        let SettledGo::Main { topic, replace, .. } = &l.to else {
            continue;
        };
        let key = topic_key(topic);
        let old = now(conn, scope, &key, &skip)?;
        let old_at = old.map(|o| said_at(conn, o)).transpose()?;
        let had = old.is_some() || !*replace || !past(conn, scope, &key, &skip)?.is_empty();
        match (
            judge_cover(*replace, said_at(conn, *row)?, old_at, had),
            old,
        ) {
            (Some(Cover::NoSuchTopic), _) => {
                return refuse(
                    l.line,
                    format!(
                        "：{place}沒有「{topic}」這個主題，不用寫「（換掉舊的）」；多半是主題打錯"
                    ),
                );
            }
            (Some(Cover::NeedsReplace), Some(old)) => {
                let old = fact(conn, old)?;
                return refuse(
                    l.line,
                    format!(
                        "：{place}已經有「{}」：{}。要換掉就寫成「寫回主線「{}」（換掉舊的）：…」，還算數的部分自己抄進去；不是同一件事就換個主題",
                        old.topic,
                        old.shown(),
                        topic.trim()
                    ),
                );
            }
            (Some(Cover::Older), Some(old)) => {
                let old = fact(conn, old)?;
                let by = old.by();
                return refuse(
                    l.line,
                    format!(
                        "：{place}的「{}」是他後來在 {by} 改的：{}。這幾條改寫成只管這件，理由寫「{by} 後來改過了」",
                        old.topic,
                        old.shown()
                    ),
                );
            }
            _ => {}
        }
        if let Some(old) = old {
            let sql = "UPDATE mainline_settled SET over = ?1 WHERE id = ?2";
            conn.execute(sql, params![old, row])?;
        }
    }
    Ok(())
}

/// 這一份動到的主題裡，存完變成沒有定案的，帶出舊的全文。
fn topics_left_empty(
    conn: &Connection,
    scope: &Scope,
    touched: &BTreeSet<String>,
) -> Result<Vec<Gone>, StoreError> {
    let mut lost = Vec::new();
    for key in touched {
        if let Some(f) = gone(conn, scope, key)? {
            let job = f.by();
            lost.push(Gone {
                topic: f.topic,
                body: f.body,
                job,
            });
        }
    }
    Ok(lost)
}

impl Reader {
    /// 一條主線現在定過的事，新的在前（舊名字、舊代號也認）。〔定過的事〕與審計畫時逐條對都讀這支。
    pub fn settled_in(&self, mainline: &str) -> Result<Vec<MainFact>, StoreError> {
        let conn = self.conn();
        facts_in(conn, &Scope::Line(mainline::named(conn, mainline)?))
    }

    /// 用主線的名字（舊名字、舊代號也認）查它定過的事，與現在沒有定案、以前有過的主題（`mainline settled`）。
    /// 主題跟 `settled_of` 從工作找到同一條主線時列的一樣：都走 `Scope::Line(現在的名字)` 與 `facts_in`。
    pub fn mainline_settled(&self, said: &str) -> Result<MainSettled, StoreError> {
        let conn = self.conn();
        let (name, listed) = match mainline::listed(conn, said)? {
            Some(name) => (name, true),
            None => (said.to_string(), false),
        };
        let scope = Scope::Line(name.clone());
        Ok(MainSettled {
            now: facts_in(conn, &scope)?,
            gone: gone_in(conn, &scope)?,
            name,
            listed,
        })
    }

    /// 還沒交代的裡，交代過、後來不算數的那幾條與為什麼（`job said` 存完點名）。
    pub fn settled_lapsed(&self, job: JobId) -> Result<Vec<Lapsed>, StoreError> {
        lapsed(self.conn(), job)
    }

    /// 還沒交代的：分成「定了」、沒有算數的去處的。
    pub fn settled_left(&self, job: JobId) -> Result<Vec<Entry>, StoreError> {
        left(self.conn(), job)
    }

    /// 還在談的（不管 PR 合了沒；停在收尾時接手印的）。
    pub fn settled_talking(&self, job: JobId) -> Result<Vec<Entry>, StoreError> {
        talking(self.conn(), job)
    }

    /// 談定的事補完之後會怎樣，整句（`then`）。
    pub fn settled_then(&self, job: JobId) -> Result<String, StoreError> {
        then(self.conn(), job)
    }

    /// 最後一格的 AI 要交代的（派工單的 `settle`），與主線現有主題的全文（放進 `定過的事.md`，沒有主題是空字串）。
    /// 換到別件的回 `None`：交代過的都跟過去了。沒有還沒交代的、這一輪也不分類（`sorting` 為假）也回 `None`，
    /// 先判這個再撈主線那幾份：大多數格子走到這裡就停。
    pub fn settle_brief(
        &self,
        job: JobId,
        sorting: bool,
    ) -> Result<Option<(OrderSettle, String)>, StoreError> {
        let conn = self.conn();
        if sorted::moved_to(conn, job)?.is_some() {
            return Ok(None);
        }
        let mut left_now = Vec::new();
        for e in left(conn, job)? {
            left_now.push(SettleLeft {
                n: e.n,
                gist: gist_of(&e),
                seq: last_seq(conn, job, e.n)?.unwrap_or_default(),
                quote: e.quote,
                at: e.said_at,
            });
        }
        if left_now.is_empty() && !sorting {
            return Ok(None);
        }
        let scope = scope_of(conn, job)?;
        let facts = facts_in(conn, &scope)?;
        let topics: Vec<SettleTopic> = (facts.iter())
            .map(|f| SettleTopic {
                topic: f.topic.clone(),
                key: topic_key(&f.topic),
                at: f.said_at(),
                shown: f.shown(),
            })
            .collect();
        let keys: BTreeSet<String> = rows_in(conn, &scope, None)?
            .into_iter()
            .map(|(_, k)| k)
            .collect();
        let mut past_keys = Vec::new();
        for key in keys {
            if !topics.iter().any(|t| t.key == key) && !past(conn, &scope, &key, &[])?.is_empty() {
                past_keys.push(key);
            }
        }
        let text: String = (facts.iter())
            .map(|f| format!("## {}\n{}\n（{}）\n\n", f.topic, f.body, f.shown()))
            .collect();
        let brief = OrderSettle {
            line: scope_line(&scope),
            left: left_now,
            topics,
            past: past_keys,
            file: None,
        };
        Ok(Some((brief, text)))
    }

    /// 一件工作談定的事各去了哪裡。
    pub fn settled_of(&self, job: JobId) -> Result<SettledView, StoreError> {
        let conn = self.conn();
        let mut view = SettledView {
            moved: None,
            left: Vec::new(),
            main: Vec::new(),
            here: Vec::new(),
            line: None,
            topics: Vec::new(),
            refused: None,
            at_close: None,
            missed: None,
        };
        if let Some(to) = sorted::moved_to(conn, job)? {
            view.moved = Some(label(to, code_of(conn, to)?.as_deref()));
            return Ok(view);
        }
        let (mut main, mut here) = (BTreeMap::new(), BTreeMap::new());
        for e in sorted::entries(conn, job)? {
            if e.kind != SETTLED {
                continue;
            }
            match standing(conn, job, e.n)? {
                None => view.left.push(e),
                Some((Some(row), ..)) => main.entry(row).or_insert_with(Vec::new).push(e.n),
                Some((None, why, at)) => {
                    let why = why.unwrap_or_default();
                    here.entry((at, why)).or_insert_with(Vec::new).push(e.n)
                }
            }
        }
        for (row, ns) in main {
            let f = fact(conn, row)?;
            // 這件自己交代的那列一定是 foreman 寫的；資料檔被手改過時跳過，不讓整個查詢失敗。
            let Some(job) = f.job else { continue };
            let line = scope_line(&scope_of(conn, job)?);
            view.main.push((ns, f, line));
        }
        view.here = here.into_iter().map(|((_, why), ns)| (ns, why)).collect();
        let scope = scope_of(conn, job)?;
        view.line = scope_line(&scope);
        let facts = facts_in(conn, &scope)?;
        view.topics = facts.into_iter().map(|f| f.topic).collect();
        view.refused = super::settle_wait::refused(conn, job)?;
        view.at_close = super::settle_wait::at_close(conn, job)?;
        if view.refused.is_none() {
            view.missed = super::settle_wait::missed_at_close(conn, job)?;
        }
        Ok(view)
    }
}
