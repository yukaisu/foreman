//! 避免再犯：交的一件長什麼樣、合不合格，與讀回來的樣子。寫入與規則在 `prevent.rs`。
//!
//! 刻意這樣，改之前先讀：
//! - 合不合格只有這一份（`SeenNew::trouble`、`rule_line`）：工作裡的 AI 交的（`worker/prevent.rs`）、從檔案送進來的
//!   （`foreman prevent add`）、你在畫面上改的那一句都問它。
//! - 程式看不出一句話有沒有道理，字數只擋得到「無」「注意一下」這種。那幾個數字是估的，沒有量過：上線後看
//!   「避免再犯」，大多是套話就調嚴；交接那格常常因為它停住就放寬。
//! - 次數照「哪件工作、哪個舊看板編號」數，不照列數：併起來的兩筆剛好是同一件工作交的，也只算一次。

use super::read::Reader;
use super::said::REPLIED;
use super::{BLANK, HistoryRow, JobId, JobRow, Millis, Read, StoreError};
use foreman_core::decide::{Note, Status, Why};
use foreman_core::table::{Body, PROGRESS_TOPIC, Table};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// 標題最多幾個字：清單上一行看得完。
pub const TITLE_MAX: usize = 40;
/// 「這次發生了什麼」「以後哪裡會再犯」「建議」各至少幾個字。
pub const PART_MIN: usize = 10;
/// 規則那一句最多幾個字：每次派 AI 都要帶著。離一條完成條件的上限（`foreman_core::criteria::MAX_CHARS`）還遠。
pub const RULE_MAX: usize = 200;
/// 一件工作最多交幾筆：再多使用者看不完。
pub const ITEMS_MAX: usize = 3;
/// 「為什麼沒有」至少幾個字，與去掉空話（`FILLER`）之後至少還剩幾個。
pub const NONE_MIN: usize = 15;
const NONE_LEFT: usize = 6;
/// 途中出過、不值得防的那一項，理由至少幾個字。
pub const OVER_MIN: usize = 8;
/// 已決定的給 AI 挑是不是同一種時，最多列最近發生的幾筆。
const DECIDED_SHOWN: usize = 100;
/// 最久的一筆等滿幾天就在首頁提醒。
pub const REMIND_DAYS: i64 = 7;
const DAY: Millis = 86_400_000;

/// 說了等於沒說的字：算「還剩多少內容」時去掉。長的排前面，短的才不會先吃掉一半。
const FILLER: &[&str] = &[
    "沒有值得",
    "一切順利",
    "都很順利",
    "很順利",
    "沒有問題",
    "不適用",
    "沒什麼",
    "沒有",
    "順利",
    "正常",
    "無",
    "none",
    "n/a",
];

pub const MAKES: [&str; 2] = ["check", "rule"];
pub const SCOPES: [&str; 2] = ["project", "all"];

/// 建議做成哪一種，給人看的字。
pub fn make_word(make: &str) -> &'static str {
    if make == "check" {
        "做成檢查"
    } else {
        "寫成規則"
    }
}

/// 看得懂的字有幾個：標點與空白不算。
pub fn count(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

/// 「為什麼沒有」是不是空話。
pub fn empty_talk(why: &str) -> bool {
    let mut left = why.to_lowercase();
    for f in FILLER {
        left = left.replace(f, "");
    }
    count(why) < NONE_MIN || count(&left) < NONE_LEFT
}

/// 規則那一句：去掉頭尾空白後要是一行、不空、不太長。不合就回哪一樣不對。
/// 畫面打字時就照同一套查（`web/js/prevent-data.js` 的 `ruleTrouble`，`web/tests/prevent.test.mjs` 對兩邊的字）。
pub fn rule_line(text: &str) -> Result<String, String> {
    let text = text.trim_matches(BLANK);
    let n = text.chars().count();
    if n == 0 {
        return Err("規則是空的，要寫一句".to_string());
    }
    if text.contains([
        '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
    ]) {
        return Err("規則有換行，只收一行".to_string());
    }
    if n > RULE_MAX {
        return Err(format!("規則有 {n} 個字，最多 {RULE_MAX} 字"));
    }
    Ok(text.to_string())
}

/// 一份證據指到哪。`say` 是它是什麼，給人看。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Evidence {
    /// 那件途中出過的事。
    Setback {
        job: JobId,
        say: String,
    },
    /// 那件交過的一份文字（`text` 是種類）。
    Text {
        job: JobId,
        text: String,
        say: String,
    },
    Link {
        url: String,
        say: String,
    },
    /// 另存在那件工作產出資料夾裡的檔。
    File {
        job: JobId,
        name: String,
        say: String,
    },
    /// 從檔案送進來的：一句寫明出處的話。
    Words {
        say: String,
    },
}

/// 證據收的連結都要這樣開頭：別的網站使用者不一定打得開，也認不出是誰的。
pub const LINK: &str = "https://github.com/";

/// 要存的一次發生。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeenNew {
    pub title: String,
    pub happened: String,
    pub again: String,
    pub proposal: String,
    pub make: String,
    pub scope: String,
    pub evidence: Vec<Evidence>,
    /// 跟現有的哪一筆是同一種事。
    #[serde(default)]
    pub same_as: Option<i64>,
    /// 空的是跨專案。工作裡的 AI 交的不看這格，用那件工作的。
    #[serde(default)]
    pub project: Option<String>,
    /// 舊看板編號（`C987`）。
    #[serde(default)]
    pub from: Option<String>,
    /// 什麼時候發生的；沒寫是現在。
    #[serde(default)]
    pub at: Option<Millis>,
}

impl SeenNew {
    /// 缺什麼，一樣一句；空的是合格。證據有沒有、指到的在不在由呼叫的一方查。
    pub fn trouble(&self) -> Vec<String> {
        let mut out = Vec::new();
        let n = self.title.chars().count();
        if count(&self.title) == 0 {
            out.push("title 是空的，要寫是哪一種事".to_string());
        } else if n > TITLE_MAX {
            out.push(format!("title 有 {n} 個字，最多 {TITLE_MAX} 字"));
        }
        for (name, what, text) in [
            ("happened", "這次真的發生了什麼", &self.happened),
            ("again", "以後哪裡會再犯", &self.again),
            ("proposal", "建議怎麼防", &self.proposal),
        ] {
            if count(text) < PART_MIN {
                out.push(format!("{name}（{what}）不到 {PART_MIN} 個字"));
            }
        }
        if !MAKES.contains(&self.make.as_str()) {
            out.push("make 要寫 check（做成檢查）或 rule（寫成規則）".to_string());
        } else if self.make == "rule"
            && count(&self.proposal) >= PART_MIN
            && let Err(why) = rule_line(&self.proposal)
        {
            out.push(format!("proposal 就是規則那一句：{why}"));
        }
        if !SCOPES.contains(&self.scope.as_str()) {
            out.push("scope 要寫 project（只有這個專案）或 all（每個專案都用得到）".to_string());
        }
        out
    }
}

/// 一件工作的答案，已經查過、證據也換成指得到的樣子。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prevented {
    #[serde(default)]
    pub items: Vec<SeenNew>,
    #[serde(default)]
    pub none_why: Option<String>,
    /// 途中出過、不值得防的：（那一項, 理由）。
    #[serde(default)]
    pub passed_over: Vec<(String, String)>,
    /// 題目列到的、併進來的那幾件：一起答掉。
    #[serde(default)]
    pub covers: Vec<JobId>,
    /// 派工單沒問（舊版控制程式寫的，換版時正好在跑）：不存，等那件結束再補問。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_asked: bool,
    /// 討論、量測、寫文件的表補一輪還沒答好，照收結論（`worker/prevent.rs` 的 `let_through`）：不存，等那件結束再補問。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gave_up: bool,
}

/// 結束了不問的步驟表：改版、查專案、補答自己，與亂來那一輪用的（表頭 `redteam = true`）。其他一律要答。
/// `tests/prevent_owed.rs` 的 `every_shipped_table_is_asked_or_listed` 逐份看 `tables/`。
pub const NOT_ASKED: [&str; 3] = [super::UPGRADE_TABLE, super::probe::PROBE_TABLE, ASK_TABLE];

/// 在背景補問用的步驟表（`tables/prevent-ask.toml`，編在執行檔裡、不發布）。
pub const ASK_TABLE: &str = "prevent-ask";

pub fn asked(table: &Table) -> bool {
    !table.redteam && !NOT_ASKED.contains(&table.name.as_str())
}

/// 途中出過的一件事；`job` 是哪件的（併進來的那幾件也列）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setback {
    pub job: JobId,
    pub text: String,
}

/// 一次發生，讀回來的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenRow {
    pub id: i64,
    /// 哪件工作：編號、給人看的編號。
    pub job: Option<(JobId, Option<String>)>,
    pub from: Option<String>,
    pub project: Option<String>,
    pub at: Millis,
    pub title: String,
    pub happened: String,
    pub again: String,
    pub proposal: String,
    pub evidence: Vec<Evidence>,
}

/// 一種事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemRow {
    pub id: i64,
    pub rev: i64,
    pub title: String,
    pub make: String,
    pub scope: String,
    pub again: String,
    pub proposal: String,
    pub state: String,
    pub waiting_since: Option<Millis>,
    pub note: Option<String>,
    pub decided_at: Option<Millis>,
    pub by_editor: bool,
    pub said: Option<String>,
    pub text: Option<String>,
    pub rule_at: Option<String>,
    pub project: Option<String>,
    /// 開成的那件：編號、給人看的編號。
    pub became: Option<(JobId, Option<String>)>,
    pub proof: Option<String>,
    /// 新的在前，至少一筆。
    pub seen: Vec<SeenRow>,
}

impl ItemRow {
    pub fn times(&self) -> usize {
        let of = |s: &SeenRow| match (&s.job, &s.from) {
            (Some((id, _)), _) => format!("j{id}"),
            (None, Some(code)) => format!("c{code}"),
            (None, None) => format!("s{}", s.id),
        };
        self.seen.iter().map(of).collect::<BTreeSet<_>>().len()
    }

    /// 在哪幾個專案發生過，照字母；跨專案的不算。
    pub fn projects(&self) -> Vec<&str> {
        let all: BTreeSet<&str> = (self.seen.iter())
            .filter_map(|s| s.project.as_deref())
            .collect();
        all.into_iter().collect()
    }

    pub fn last(&self) -> Millis {
        self.seen.iter().map(|s| s.at).max().unwrap_or(0)
    }
}

/// 結束了還沒答到、背景也補不到的一件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwedRow {
    pub job: JobId,
    pub code: Option<String>,
    pub title: String,
    pub project: String,
    pub state: String,
    pub with_job: Option<JobId>,
    pub ask_job: Option<JobId>,
    pub why: Option<String>,
    /// 那件怎麼結束的（放棄的才有原因）。
    pub dropped: bool,
}

/// 一件工作答了什麼。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerRow {
    pub how: String,
    pub none_why: Option<String>,
    pub passed_over: Vec<(String, String)>,
    pub with_job: Option<JobId>,
}

fn bad_json(e: serde_json::Error) -> StoreError {
    StoreError::Db(format!("避免再犯存的內容讀不懂：{e}"))
}

const CODE: &str = "(SELECT letter || num FROM job_codes c WHERE c.job_id = ";

/// 每一筆，次數多的在前，同次數的最近發生的在前；併掉的不在。
pub(super) fn items(conn: &Connection) -> Result<Vec<ItemRow>, StoreError> {
    let sql = format!(
        "SELECT id, item_id, job_id, {CODE}job_id), from_code, project, at, title, happened, again, proposal, evidence \
         FROM prevent_seen ORDER BY at DESC, id DESC"
    );
    let mut seen: BTreeMap<i64, Vec<SeenRow>> = BTreeMap::new();
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |r| {
        let job: Option<JobId> = r.get(2)?;
        let row = SeenRow {
            id: r.get(0)?,
            job: job
                .map(|id| Ok::<_, rusqlite::Error>((id, r.get(3)?)))
                .transpose()?,
            from: r.get(4)?,
            project: r.get(5)?,
            at: r.get(6)?,
            title: r.get(7)?,
            happened: r.get(8)?,
            again: r.get(9)?,
            proposal: r.get(10)?,
            evidence: Vec::new(),
        };
        Ok((r.get::<_, i64>(1)?, row, r.get::<_, String>(11)?))
    })?;
    for one in rows {
        let (item, mut row, evidence) = one?;
        row.evidence = serde_json::from_str(&evidence).map_err(bad_json)?;
        seen.entry(item).or_default().push(row);
    }
    let sql = format!(
        "SELECT id, rev, title, make, scope, again, proposal, state, waiting_since, note, decided_at, by_editor, \
         said, text, rule_at, project, became_job, {CODE}became_job), proof \
         FROM prevent_items WHERE merged_into IS NULL"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |r| {
        let became: Option<JobId> = r.get(16)?;
        Ok(ItemRow {
            id: r.get(0)?,
            rev: r.get(1)?,
            title: r.get(2)?,
            make: r.get(3)?,
            scope: r.get(4)?,
            again: r.get(5)?,
            proposal: r.get(6)?,
            state: r.get(7)?,
            waiting_since: r.get(8)?,
            note: r.get(9)?,
            decided_at: r.get(10)?,
            by_editor: r.get(11)?,
            said: r.get(12)?,
            text: r.get(13)?,
            rule_at: r.get(14)?,
            project: r.get(15)?,
            became: became
                .map(|id| Ok::<_, rusqlite::Error>((id, r.get(17)?)))
                .transpose()?,
            proof: r.get(18)?,
            seen: Vec::new(),
        })
    })?;
    let mut out: Vec<ItemRow> = rows.collect::<Result<_, _>>()?;
    for i in &mut out {
        i.seen = seen.remove(&i.id).unwrap_or_default();
    }
    out.sort_by_key(|i| std::cmp::Reverse((i.times(), i.last(), i.id)));
    Ok(out)
}

/// 每個專案都用得到、現在還算數的規則，先寫的在前。寫好之後又發生、還沒重新決定的照舊附著。
pub(super) fn shared_rules(conn: &Connection) -> Result<Vec<String>, StoreError> {
    let sql = "SELECT text FROM prevent_items WHERE rule_at = 'all' AND text IS NOT NULL \
         AND state IN ('rule', 'open') AND merged_into IS NULL ORDER BY decided_at, id";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 等你決定的有幾筆、最久的從什麼時候開始等。
pub(super) fn waiting(conn: &Connection) -> Result<(i64, Option<Millis>), StoreError> {
    let sql = "SELECT count(*), min(waiting_since) FROM prevent_items WHERE state = 'open' AND merged_into IS NULL";
    Ok(conn.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))?)
}

/// 首頁那句的件數與天數；最久的還沒等滿 `REMIND_DAYS` 天、或沒有等你決定的是 `None`。
pub fn overdue((n, oldest): (i64, Option<Millis>), now: Millis) -> Option<(i64, i64)> {
    let days = (now - oldest?) / DAY;
    (n > 0 && days >= REMIND_DAYS).then_some((n, days))
}

pub(super) fn owed(conn: &Connection, only: &str) -> Result<Vec<OwedRow>, StoreError> {
    let sql = format!(
        "SELECT o.job_id, {CODE}o.job_id), j.title, j.project, o.state, o.with_job, o.ask_job, o.why, j.status = 'cancelled' \
         FROM prevent_owed o JOIN jobs j ON j.id = o.job_id WHERE {only} ORDER BY o.at, o.job_id"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |r| {
        Ok(OwedRow {
            job: r.get(0)?,
            code: r.get(1)?,
            title: r.get(2)?,
            project: r.get(3)?,
            state: r.get(4)?,
            with_job: r.get(5)?,
            ask_job: r.get(6)?,
            why: r.get(7)?,
            dropped: r.get::<_, Option<bool>>(8)?.unwrap_or(false),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 排除掉的那幾項是 JSON，另外交回去解。
fn answer(r: &Row) -> rusqlite::Result<(AnswerRow, Option<String>)> {
    let row = AnswerRow {
        how: r.get(0)?,
        none_why: r.get(1)?,
        passed_over: Vec::new(),
        with_job: r.get(3)?,
    };
    Ok((row, r.get(2)?))
}

/// 一格的一種挫折：幾次、最後一次為什麼。
struct Tally {
    head: String,
    tail: String,
    times: usize,
    why: String,
}

/// 只佔一行、不太長：這些字會印在題目與畫面上。
fn short(text: &str) -> String {
    const MAX: usize = 200;
    let line = super::apply::leftovers::one_line(text);
    if line.chars().count() <= MAX {
        return line;
    }
    line.chars().take(MAX).chain("……".chars()).collect()
}

/// 這份表的討論是「回一句」接著談（表標了討論的進度段）：畫面上也照這個分〔回一句〕與〔退回重做〕。
fn talks(table: &Table) -> bool {
    let mut all = table.steps.iter().filter_map(|s| s.progress.as_deref());
    all.any(|p| PROGRESS_TOPIC.contains(&p))
}

impl Reader {
    pub fn prevent_items(&self) -> Result<Vec<ItemRow>, StoreError> {
        items(self.conn())
    }

    pub fn shared_rules(&self) -> Result<Vec<String>, StoreError> {
        shared_rules(self.conn())
    }

    pub fn prevent_waiting(&self) -> Result<(i64, Option<Millis>), StoreError> {
        waiting(self.conn())
    }

    /// 背景補不到、等你決定的。
    pub fn prevent_failed(&self) -> Result<Vec<OwedRow>, StoreError> {
        owed(self.conn(), "o.state = 'failed'")
    }

    /// 還沒答到的，不管走到哪。
    pub fn prevent_owed(&self) -> Result<Vec<OwedRow>, StoreError> {
        owed(self.conn(), "1")
    }

    /// 下一件要開補答的；已經有一件補答在跑就先不開。
    pub fn prevent_to_ask(&self) -> Result<Vec<JobId>, StoreError> {
        let sql = "SELECT job_id FROM prevent_owed WHERE state = 'todo' \
             AND NOT EXISTS (SELECT 1 FROM prevent_owed WHERE state = 'running') ORDER BY at, job_id";
        let mut stmt = self.conn().prepare(sql)?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn prevent_answer(&self, job: JobId) -> Result<Option<AnswerRow>, StoreError> {
        let sql =
            "SELECT how, none_why, passed_over, with_job FROM prevent_answers WHERE job_id = ?1";
        let found = self.conn().query_row(sql, [job], answer).optional()?;
        let Some((mut row, over)) = found else {
            return Ok(None);
        };
        if let Some(text) = over {
            row.passed_over = serde_json::from_str(&text).map_err(bad_json)?;
        }
        Ok(Some(row))
    }

    /// 補答工作 `ask` 是替哪件問的；不是補答的是 `None`。
    pub fn prevent_ask_for(&self, ask: JobId) -> Result<Option<JobId>, StoreError> {
        let sql = "SELECT job_id FROM prevent_owed WHERE ask_job = ?1";
        Ok(self.conn().query_row(sql, [ask], |r| r.get(0)).optional()?)
    }

    /// 併進 `job`、等它一起答的那幾件。
    pub fn prevent_with(&self, job: JobId) -> Result<Vec<JobId>, StoreError> {
        let sql = "SELECT job_id FROM prevent_owed WHERE state = 'with' AND with_job = ?1 ORDER BY job_id";
        let mut stmt = self.conn().prepare(sql)?;
        let rows = stmt.query_map([job], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 從「避免再犯」開成工作 `job` 的：完成條件一定要有的那幾條。
    pub fn must_criteria(&self, job: JobId) -> Result<Vec<String>, StoreError> {
        let sql =
            "SELECT must FROM prevent_items WHERE became_job = ?1 AND state = 'job' ORDER BY id";
        let mut stmt = self.conn().prepare(sql)?;
        let rows = stmt.query_map([job], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 給 AI 挑是不是同一種的清單，一筆一行：（編號, 那一行）。等你決定的全給，已決定的給最近發生的 `DECIDED_SHOWN` 筆。
    pub fn prevent_known(&self) -> Result<Vec<(i64, String)>, StoreError> {
        let all = self.prevent_items()?;
        let (open, mut decided): (Vec<_>, Vec<_>) =
            all.into_iter().partition(|i| i.state == "open");
        decided.sort_by_key(|i| std::cmp::Reverse(i.last()));
        decided.truncate(DECIDED_SHOWN);
        let line = |i: ItemRow| {
            let state = match i.state.as_str() {
                "open" => "",
                "no" => "，使用者說不要",
                "job" => "，在做了",
                _ => "，做過了",
            };
            let text = format!(
                "{}（{} 次{state}）：{}",
                short(&i.title),
                i.times(),
                short(&i.again)
            );
            (i.id, text)
        };
        Ok(open.into_iter().chain(decided).map(line).collect())
    }

    /// 這件交過的文字有哪幾種，照種類排。
    pub fn text_kinds(&self, job: JobId) -> Result<Vec<String>, StoreError> {
        let sql = "SELECT DISTINCT kind FROM texts WHERE job_id = ?1 ORDER BY kind";
        let mut stmt = self.conn().prepare(sql)?;
        let rows = stmt.query_map([job], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 這件途中真的出過的事：被退回、停下過（不過、沒做完）、使用者退回。同一格同一種合成一條，寫幾次與最後一次的原因。
    /// 撞額度、工人不見、排隊不算；討論的「回一句」是接著談，不算，量測與寫文件的〔退回重做〕算。
    /// 統籌工作另外列底下放棄了的那幾件。狀態讀不出來的工作回空的：題目照樣問，少這幾條。
    pub fn setbacks(&self, job: JobId) -> Result<Vec<Setback>, StoreError> {
        let Some(Read::Ok(r)) = self.job(job)? else {
            return Ok(Vec::new());
        };
        let mut all: Vec<((usize, usize), Tally)> = Vec::new();
        let words = self.your_words(job)?;
        let walked = self.each_note(&r.row, |t, h| {
            if let Some((key, tally)) = setback(t, h, &words) {
                match all.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, old)) => {
                        old.times += 1;
                        old.why = tally.why;
                    }
                    None => all.push((key, tally)),
                }
            }
        });
        match walked {
            Ok(()) | Err(StoreError::BadState { .. }) => {}
            Err(e) => return Err(e),
        }
        let mut out: Vec<Setback> = (all.into_iter())
            .map(|(_, t)| Setback {
                job,
                text: format!("{} {} 次{}：{}", t.head, t.times, t.tail, t.why),
            })
            .collect();
        if r.table.as_ref().is_some_and(Table::leads) {
            out.extend(self.dropped_under(&r.row)?);
        }
        Ok(out)
    }

    /// 統籌工作底下放棄了的，一件一條。
    fn dropped_under(&self, row: &JobRow) -> Result<Vec<Setback>, StoreError> {
        let sql = "SELECT id, title, coalesce(dropped_reason, '沒寫原因') FROM jobs \
             WHERE parent_job = ?1 AND place = 'dropped' ORDER BY id";
        let mut stmt = self.conn().prepare(sql)?;
        let rows = stmt.query_map([row.id], |r| {
            let (id, title, why): (JobId, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
            Ok(Setback {
                job: id,
                text: format!(
                    "底下的工作 {id}「{}」放棄了：{}",
                    short(&title),
                    short(&why)
                ),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 底下每件怎麼結束的，一件一句；沒有底下的是空的。
    pub fn under_ended(&self, job: JobId) -> Result<Vec<String>, StoreError> {
        let sql =
            "SELECT id, title, status, dropped_reason FROM jobs WHERE parent_job = ?1 ORDER BY id";
        let mut stmt = self.conn().prepare(sql)?;
        let rows = stmt.query_map([job], |r| {
            let (id, title): (JobId, String) = (r.get(0)?, r.get(1)?);
            let (status, why): (Option<String>, Option<String>) = (r.get(2)?, r.get(3)?);
            let how = match (status.as_deref(), why) {
                (Some("done"), _) => "做完了".to_string(),
                (Some("cancelled"), why) => {
                    format!(
                        "放棄了：{}",
                        why.map_or("沒寫原因".to_string(), |w| short(&w))
                    )
                }
                _ => "還沒結束".to_string(),
            };
            Ok(format!("工作 {id}「{}」{how}", short(&title)))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 你在〔對話〕說的每一句，照時間。
    fn your_words(&self, job: JobId) -> Result<BTreeMap<Millis, String>, StoreError> {
        let sql = "SELECT at, text FROM chat WHERE job_id = ?1 AND who = 'you' ORDER BY id";
        let mut stmt = self.conn().prepare(sql)?;
        let rows = stmt.query_map(params![job], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// 歷史的一筆是不是途中出過的事：（哪一格與哪一種, 內容）。
fn setback(
    t: &Table,
    h: &HistoryRow,
    words: &BTreeMap<Millis, String>,
) -> Option<((usize, usize), Tally)> {
    let name = |step: usize| (t.steps.get(step)).map_or("某一格", |s| s.shown_name());
    let (step, sort, head, tail, why) = match &h.note {
        Note::WentBack { step, reason, .. } => (
            *step,
            0,
            format!("「{}」退回", name(*step)),
            "，最後一次",
            reason.as_str(),
        ),
        Note::Stopped {
            step,
            why: Why::Failed { reason } | Why::Broken { reason, .. },
            ..
        } => (
            *step,
            1,
            format!("停在「{}」", name(*step)),
            "，最後一次",
            reason.as_str(),
        ),
        Note::Rejected { note, .. } if note == REPLIED && talks(t) => return None,
        Note::Rejected { step, note, .. } => {
            // 〔退回重做〕打的那句另外存在〔對話〕，跟這一筆同一刻。
            let said = words.get(&h.at).filter(|_| note == REPLIED);
            let said = said.map_or(note.as_str(), String::as_str);
            let gate = match t.steps.get(*step).map(|s| &s.body) {
                Some(Body::Gate { title, .. }) => title.as_str(),
                _ => name(*step),
            };
            (
                *step,
                2,
                format!("使用者在「{gate}」退回"),
                "，最後一次說",
                said,
            )
        }
        _ => return None,
    };
    let tally = Tally {
        head,
        tail: tail.to_string(),
        times: 1,
        why: short(why),
    };
    Some(((step, sort), tally))
}

/// 一件工作怎麼結束的，一句；還沒結束是空的。
pub fn how_ended(row: &JobRow) -> &'static str {
    match row.job.status {
        Status::Done => "做完了",
        Status::Cancelled if row.merged_into.is_some() => "併進別件了",
        Status::Cancelled => "放棄了",
        _ => "",
    }
}
