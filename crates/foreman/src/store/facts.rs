//! 合併卡「控制程式量到的」那一塊、面板要放哪一份審查，與換過人審時要多寫的兩句（`with_ways`、`with_swaps`）。算在這裡，網頁後端只轉成 JSON。
//!
//! 量到的那一塊（`merge_facts`）只讀工作資料、`runs`、`history`、`questions`、`prs`、`projects`，不讀 `lines`、`texts`：那兩張表是 AI 寫的句子，
//! 使用者就是要分得出哪幾行不是 AI 說的（`tests/merge_facts.rs` 清空那兩張表再組一次，要一字不變）。
//! 唯一的例外是題目原文與選項的字（`defaulted`）：題是 AI 問的，但「你沒回、照預設做了」是控制程式做的。

use super::apply::grant::{changes_code, code_reviewed, reviews_code, waits_for_your_press};
use super::read::Reader;
use super::said::{SaidOption, TextRow, Visit, visit_note};
use super::{JobRow, OnlyYou, Readable, StoreError};
use crate::only_you;
use foreman_core::decide::{Note, RecoverHow, Status, Why};
use foreman_core::said::{DEEP, EXPLAIN};
use foreman_core::table::{Body, Table, Value};
use rusqlite::OptionalExtension;
use serde::Serialize;
use std::collections::BTreeMap;

/// 歷史走一遍記下的：走過的每個格子、退回寫程式那格各幾次。`Reader::merge_facts` 與 `Reader::review_shown` 共用一份。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Walked {
    visits: BTreeMap<String, Visit>,
    returned: Vec<(ReturnedBy, u32)>,
    /// 步驟表寫了 `fresh_after` 的格子，照名字；沒換過人的不一定在。
    turns: BTreeMap<String, Turn>,
}

/// 審查那一格輪到第幾個 AI。從歷史算、不另存：〔重試〕會清掉退回次數，只看次數會換回原本那個 AI。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Turn {
    /// 換過幾次人；0 是原本那個。
    pub swaps: u32,
    /// 現在這個是換來的、還沒審完過一次。
    pub first: bool,
    /// 這一輪計數（第幾次退回，從 1 數起）已經換過了。
    swapped: bool,
}

impl Turn {
    /// 換來的 AI 真的審過幾個：剛換、還沒審完一次的不算。畫面寫「換過幾次」都看這個。
    pub fn reviewed(self) -> u32 {
        self.swaps.saturating_sub(u32::from(self.first))
    }

    /// 記一次退回。`nth` 是第幾次，`after` 是當時那份表寫的第幾次就換。
    /// 用「到了」不用「剛好等於」：做到一半換到數字比較小的表也要真的換。
    fn went_back(&mut self, nth: u32, after: Option<u32>) {
        if nth <= 1 {
            self.swapped = false;
        }
        self.first = false;
        if after.is_some_and(|a| nth >= a) && !self.swapped {
            *self = Turn {
                swaps: self.swaps.saturating_add(1),
                first: true,
                swapped: true,
            };
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeFacts {
    /// 改了幾行；收回改動那格還沒算過是空的。
    pub changed_lines: Option<i64>,
    /// 步驟表裡沒有會改程式的格子是空的。
    pub review: Option<Reviewed>,
    /// 退回寫程式那格幾次，照第一次出現的先後。
    pub returned: Vec<(ReturnedBy, u32)>,
    /// 程式照預設答的題（你沒回到期、或交題目當下答掉的）：（題目, 選的那個選項的字）；同一句題目只看最新那列。
    pub defaulted: Vec<(String, String)>,
    pub only_you: OnlyYouShown,
}

/// 專案指定要使用者本人按〔合併〕的檔。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OnlyYouShown {
    /// 這個專案現在有沒有登記清單：勾〔檢查過了就自己合〕的說明照它寫。
    pub listed: bool,
    /// PR 現在那一版改到的，最多 `only_you::SHOWN` 個；沒改到、還沒算過是空的。
    pub files: Vec<String>,
    /// 全部改到幾個。
    pub total: usize,
    /// 改到了，但本人按過、那一下對這一版還算數：停下不是因為它。只有真的時候才帶。
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pressed: bool,
}

/// 審程式審到哪了。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reviewed {
    /// 交回過或不過幾次。
    pub times: u32,
    /// 最後那次過了沒；一次都沒有是空的。
    pub last: Option<bool>,
    /// 最後一次改完之後還沒有審過（最後一次改晚於最後一次交回，過不過都算）；一次都沒審過是假的，看 `times`。
    pub stale: bool,
    /// 等檢查那格確認過：PR 上的就是控制程式最後做出來的那一版。沒確認過、被倒回舊版是假的；合掉之後也是假的，不代表合錯版。
    /// 合併那格自己把主分支併進來不會改它，所以畫面只能說「AI 沒有再改」，不能說程式沒有變。
    pub latest: bool,
}

/// 誰退回寫程式那格的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReturnedBy {
    /// 你在關卡退回、或按〔送回去修〕。
    You,
    /// 停下之後你按〔重試〕或在〔對話〕送一句，從寫程式那格重來（歷史裡是同一種）。
    Retry,
    /// 程式照表退的：哪一格（步驟表裡給人看的名字）。
    Step(String),
    /// 開著〔做到好〕停在合併，程式自己退回（`Note::AutoReturned`）：不算你退的。
    Program,
}

/// 面板要放的那份審查。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReviewShown<'a> {
    /// 審的是程式（`true`）還是計畫。
    pub of_code: bool,
    /// 哪一格交的（現在那份步驟表的第幾格，從 0 算）。
    pub step: usize,
    pub text: &'a TextRow,
}

/// 第 `step` 格派工時要不要請 AI 多交一份講解：標了「懂透」，而且這一格是審程式。
pub fn explains(row: &JobRow, table: &Table, step: usize) -> bool {
    row.depth.as_deref() == Some(DEEP) && reviews_code(table).contains(&step)
}

/// 合併卡「講解」那一列：外層空的是不提（沒標懂透、還沒審過程式、最近一次審查沒過），裡層空的是這次沒有寫成。
/// 只給跟卡上那份審查（`review`）同一次交的：改了程式再審過卻漏交時，不拿上一份頂。
pub fn explain_shown<'a>(
    row: &JobRow,
    review: Option<ReviewShown>,
    facts: Option<&MergeFacts>,
    texts: &'a [TextRow],
) -> Option<Option<&'a str>> {
    let review = review.filter(|v| v.of_code && row.depth.as_deref() == Some(DEEP))?;
    let passed = facts.and_then(|f| f.review)?.last == Some(true);
    let same = |t: &&TextRow| t.kind == EXPLAIN && t.run == review.text.run;
    passed.then(|| texts.iter().find(same).map(|t| t.body.as_str()))
}

/// 換人審也用完次數時，原因後面多寫換過人與接下來能怎麼做。只在組給網頁的資料時接，不存進工作狀態：
/// 存進去的話，〔重試〕後會被當成退回原因帶給寫程式的 AI。接在後面：AI 沒寫「卡在哪」時，首頁列上拿第一行當原因。
/// `used_up` 是退回次數用完了沒（網頁那側的 `why_stopped`）。
pub fn with_ways(raw: &str, r: &Readable, used_up: bool, swaps: u32) -> String {
    let Status::WaitingYou { step, .. } = &r.row.job.status else {
        return raw.to_string();
    };
    let step = r.table.as_ref().and_then(|t| t.steps.get(*step));
    let Some(Body::Ai {
        on_fail: Some(b),
        fresh_after: Some(_),
        ..
    }) = step.map(|s| &s.body)
    else {
        return raw.to_string();
    };
    if !used_up {
        return raw.to_string();
    }
    // 照真的換過沒有寫，不看退回次數：停在舊的步驟表、改版時換過來的，次數到了也沒換過人。
    let swapped = if swaps > 0 {
        "中途換過沒參與的 AI 重新審，還是沒過。\n"
    } else {
        ""
    };
    format!(
        "{raw}\n\n{swapped}按〔重試〕會先修再審，最多再審 {} 次；不做了就放棄這件；想改方向，在〔對話〕說一句。",
        b.max.saturating_add(1)
    )
}

/// 審查那一句前面多一句換過幾次人；沒換過的原樣放，AI 沒寫那句時只放換人這句。
pub fn with_swaps(note: Option<&str>, swapped: Option<(u32, u32)>) -> Option<String> {
    let told =
        swapped.map(|(after, n)| format!("（每累計退回 {after} 次就換一個 AI 審，換過 {n} 次。）"));
    match (told, note) {
        (Some(told), note) => Some(told + note.unwrap_or("")),
        (None, note) => note.map(str::to_string),
    }
}

impl Reader {
    /// 歷史只走這一次，照當時那份步驟表認格子（換過版也對）。
    pub fn walked(&self, row: &JobRow) -> Result<Walked, StoreError> {
        let mut out = Walked::default();
        self.each_note(row, |table, h| {
            visit_note(&mut out.visits, table, h);
            out.note_turn(table, &h.note);
            let (by, to) = match &h.note {
                Note::WentBack { step, to, .. } => {
                    let name = table.steps.get(*step).map_or("", |s| s.shown_name());
                    (ReturnedBy::Step(name.to_string()), *to)
                }
                Note::Rejected { to: Some(to), .. } => (ReturnedBy::You, *to),
                Note::AutoReturned { to, .. } => (ReturnedBy::Program, *to),
                // 重做原格的不算退回：那格自己沒做完。
                Note::Retried { step, to } if to != step => (ReturnedBy::Retry, *to),
                // 程式照查原因的 AI 退回：算在停下那格名下，跟照表退回同一種，網頁不用多認一種。
                Note::Recovered {
                    step,
                    to,
                    how: RecoverHow::Fix,
                } if to != step => {
                    let name = table.steps.get(*step).map_or("", |s| s.shown_name());
                    (ReturnedBy::Step(name.to_string()), *to)
                }
                _ => return,
            };
            if !changes_code(table).contains(&to) {
                return;
            }
            match out.returned.iter_mut().find(|(b, _)| *b == by) {
                Some((_, n)) => *n += 1,
                None => out.returned.push((by, 1)),
            }
        })?;
        Ok(out)
    }

    pub fn merge_facts(
        &self,
        row: &JobRow,
        table: &Table,
        walked: &Walked,
    ) -> Result<MergeFacts, StoreError> {
        let review = if changes_code(table).is_empty() {
            None
        } else {
            let r = code_reviewed(&self.conn, row.id, table)?;
            Some(Reviewed {
                times: r.times,
                last: r.last,
                stale: r.stale,
                latest: self.pr_latest(row)?,
            })
        };
        Ok(MergeFacts {
            changed_lines: match row.job.facts.get("changed_lines") {
                Some(Value::Int(n)) => Some(*n),
                _ => None,
            },
            review,
            returned: walked.returned.clone(),
            defaulted: self.defaulted(row)?,
            only_you: self.only_you_shown(row)?,
        })
    }

    /// 存的內容讀不懂時當成沒有檔名：停不停由 `waits_for_your_press` 決定，那裡讀不懂照樣停。
    fn only_you_shown(&self, row: &JobRow) -> Result<OnlyYouShown, StoreError> {
        let all = self.projects()?;
        let project = all.iter().find(|p| p.name == row.project);
        let sql = "SELECT only_you FROM prs WHERE job_id = ?1";
        let text: Option<String> = (self.conn.query_row(sql, [row.id], |r| r.get(0)))
            .optional()?
            .flatten();
        let kept = text.and_then(|t| serde_json::from_str::<OnlyYou>(&t).ok());
        let (files, total) = kept.map_or_else(Default::default, |y| (y.files, y.total));
        Ok(OnlyYouShown {
            listed: project.is_some_and(|p| !only_you::list_for(&all, p).is_empty()),
            files,
            total,
            pressed: total > 0 && !waits_for_your_press(&self.conn, row.id)?,
        })
    }

    fn pr_latest(&self, row: &JobRow) -> Result<bool, StoreError> {
        let sql = "SELECT EXISTS (SELECT 1 FROM prs WHERE job_id = ?1 AND latest = 1)";
        Ok(self.conn.query_row(sql, [row.id], |r| r.get(0))?)
    }

    fn defaulted(&self, row: &JobRow) -> Result<Vec<(String, String)>, StoreError> {
        // 同一句題目只看最新那列（`picks::NEWER_ANSWERED`）：AI 重問、都照建議答的只列一次；最新那列是你選的或沿用你的，整題不列。
        let mut stmt = self.conn.prepare(&format!(
            "SELECT question, answer, coalesce(options, '[]') FROM questions q \
             WHERE job_id = ?1 AND answered_as = 'default' AND NOT {} ORDER BY id",
            super::picks::NEWER_ANSWERED
        ))?;
        let rows = stmt
            .query_map([row.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<Vec<(String, String, String)>, _>>()?;
        Ok(rows
            .into_iter()
            .map(|(q, key, options)| {
                // 選項讀不懂時用存的代號：少一題比字難懂更糟。
                let options: Vec<SaidOption> = serde_json::from_str(&options).unwrap_or_default();
                let picked = options.into_iter().find(|o| o.key == key).map(|o| o.text);
                (q, picked.unwrap_or(key))
            })
            .collect())
    }
}

impl Walked {
    /// 審查那一格換過幾次人、現在這個審過了沒。
    pub fn turn(&self, step: &str) -> Turn {
        self.turns.get(step).copied().unwrap_or_default()
    }

    fn note_turn(&mut self, table: &Table, note: &Note) {
        let at = |step: usize| table.steps.get(step);
        match note {
            Note::WentBack { step, nth, .. } => {
                // 只記會審查的 AI 格子：程式格子撞到文字衝突也寫這一筆，次數是另外數的。
                if let Some(s) = at(*step).filter(|s| s.reviews()) {
                    let turn = self.turns.entry(s.id.clone()).or_default();
                    turn.went_back(*nth, s.fresh_after());
                }
            }
            Note::Passed { step, .. }
            | Note::Stopped {
                step,
                why: Why::Failed { .. },
                ..
            } => {
                if let Some(t) = at(*step).and_then(|s| self.turns.get_mut(&s.id)) {
                    t.first = false;
                }
            }
            _ => {}
        }
    }

    /// 進過 `step` 那格幾次。
    pub fn times_in(&self, step: &str) -> usize {
        self.visits.get(step).map_or(0, |v| v.runs.len())
    }

    /// 能給人看的審查（`texts`）是審程式還是審計畫的那份；該放審程式的卻沒有時不給，不拿審計畫那份頂。
    ///
    /// 看它是哪一格交的：第一個會改程式的格子之後的是審程式。審程式那格最後一次走到時跳過了、
    /// 走過審程式卻只剩審計畫那份、交的那格在現在的表裡找不到（換版改名），都不給：寧可少一個分頁也不標錯。
    pub fn review_shown<'a>(&self, table: &Table, texts: &'a [TextRow]) -> Option<ReviewShown<'a>> {
        let text = texts.iter().find(|t| t.kind == "review")?;
        let run = u64::try_from(text.run).ok()?;
        let (id, owner) =
            (self.visits.iter()).find(|(_, v)| v.runs.iter().any(|(r, _)| *r == run))?;
        let at = table.steps.iter().position(|s| s.id == *id)?;
        let first = changes_code(table).first().copied().unwrap_or(usize::MAX);
        let of_code = at > first;
        let been_to_code_review = || {
            reviews_code(table)
                .into_iter()
                .any(|s| self.visits.contains_key(&table.steps[s].id))
        };
        if owner.skipped.is_some() || (!of_code && been_to_code_review()) {
            return None;
        }
        Some(ReviewShown {
            of_code,
            text,
            step: at,
        })
    }
}
