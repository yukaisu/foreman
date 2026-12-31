//! 看板上一張卡的規則：這件是哪一種工作、放哪一欄、AI 寫的說明合不合格、現在還給不給看。
//!
//! 類型、欄、說明每一格的名字與字數只有這一份；步驟表、網頁說明各抄一份，由測試對回這裡（類型與欄：`table_real`、`web_format`；
//! 八格的名字：`web_fixtures_shape` 拿程式組出來的 `card` 對說明，字數沒有寫在別處）。
//! AI 交件時一起交（交件表格 `summary.card`），不合格由工人請它改（`foreman` 的 `worker/polish.rs`）。
//! 說明寫壞也不該讓工作失敗：它是給人看的摘要，不值得為它重做一格，改不好就 `keep_good`。

use crate::decide::{Job, Status, Why};
use crate::progress::{Track, progress};
use crate::said::plain;
use crate::table::{Body, CARD_ASK, Table};
use serde::{Deserialize, Serialize};

/// 工作類型（`jobs.work_type`、步驟表的 `work_type`、`job new --type`）與給人看的名字。
pub const WORK_TYPES: &[(&str, &str)] = &[
    ("feature", "功能開發"),
    ("fix", "修正錯誤"),
    ("topic", "討論與選型"),
    ("measure", "量測與實驗"),
    ("document", "文件與視覺產出"),
];
/// 修正錯誤：唯一沒有「定目標」那一欄的類型。
const FIX: &str = "fix";

/// 看板的四欄：定目標、找答案、做出來、看結果。
pub const COLUMNS: &[&str] = &[GOAL, ANSWER, MAKE, RESULT];
const GOAL: &str = "goal";
const ANSWER: &str = "answer";
const MAKE: &str = "make";
const RESULT: &str = "result";

/// 類型的中文名；不認得的照原字。
pub fn type_name(code: &str) -> &str {
    let known = WORK_TYPES.iter().find(|(c, _)| *c == code);
    known.map_or(code, |(_, name)| name)
}

/// 標題開頭寫的種類對到哪一種工作類型；其他的（`chore`、`ci`…）看不出來。
const BY_TITLE: &[(&str, &str)] = &[("docs", "document"), ("feat", "feature"), ("fix", FIX)];

/// 新開的一件是哪一種工作：指定的優先，再看標題開頭（`docs(範圍)!：…`），都沒有用步驟表寫的。
/// 標題只在步驟表是改程式的那兩種時才看：不然標題寫 `feat` 的討論會變成功能開發，編號跟著從 T 變 C。
pub fn type_for<'a>(
    said: Option<&'a str>,
    title: &str,
    of_table: Option<&'a str>,
) -> Option<&'a str> {
    said.or_else(|| {
        of_table
            .filter(|t| ["feature", FIX].contains(t))
            .and_then(|_| by_title(title))
            .or(of_table)
    })
}

fn by_title(title: &str) -> Option<&'static str> {
    let (kind, _) = head(title)?;
    BY_TITLE
        .iter()
        .find_map(|(word, code)| (*word == kind).then_some(*code))
}

/// 標題括號裡的字（`perf(video-analyze)：…` 的 `video-analyze`），任何英文字開頭的種類都收；
/// 沒括號、或開頭不是 `種類(範圍)!：` 的樣子是 `None`。子專案照這個分（`store/subproject.rs`）。
/// 括號裡有逗號寫好幾個的整串照回，不拆。
pub fn scope(title: &str) -> Option<&str> {
    let scope = head(title)?.1?.trim();
    (!scope.is_empty()).then_some(scope)
}

/// 標題開頭拆成種類與括號裡的字：括號、`!`、冒號半形全形都收。`by_title`、`scope` 共用這一支，拆法只有一份。
fn head(title: &str) -> Option<(&str, Option<&str>)> {
    let title = title.trim_start();
    let end = title
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(title.len());
    if end == 0 {
        return None;
    }
    let (kind, rest) = title.split_at(end);
    // 開頭是哪種括號就配哪種：範圍裡面可能有另一種。
    let opened = [('(', ')'), ('（', '）')]
        .into_iter()
        .find_map(|(open, shut)| Some((rest.strip_prefix(open)?, shut)));
    let (scope, rest) = match opened {
        Some((inner, shut)) => {
            let (scope, rest) = inner.split_once(shut)?;
            (Some(scope), rest)
        }
        None => (None, rest),
    };
    let rest = rest.strip_prefix(['!', '！']).unwrap_or(rest);
    rest.starts_with([':', '：']).then_some((kind, scope))
}

/// 說明的每一格：欄位名、中文名、最多幾個字（一個中文字算一個）。
pub const FIELDS: &[(&str, &str, usize)] = &[
    ("name", "名稱", 16),
    ("change", "完成後的改變", 30),
    ("origin", "起因", 80),
    ("progress", "目前進度", 80),
    ("stuck", "卡在哪裡", 80),
    ("todo", "你要做的", 24),
    ("after", "完成之後", 60),
    ("note", "備註", 60),
];
/// 沒變就不用重寫的：程式拿上一張的補。其他每次都要新寫，免得舊的進度一直留著。
pub const CARRIED: &[&str] = &["name", "change", "origin"];
/// 只有做完會停下等使用者的格子才寫。
pub const ASKING: &[&str] = &["stuck", "todo"];
/// 往下走一步就過期的：只在 `fresh` 時給看。
const PASSING: &[&str] = &["progress", "stuck", "todo", "after"];

/// 一張說明卡（`lines` 裡名字是 `said::CARD` 的那句）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Card {
    pub name: Option<String>,
    pub change: Option<String>,
    pub origin: Option<String>,
    pub progress: Option<String>,
    pub stuck: Option<String>,
    pub todo: Option<String>,
    pub after: Option<String>,
    pub note: Option<String>,
    /// 哪一格寫的（格子的 id），程式填。
    pub step: Option<String>,
    /// 請 AI 改過還是不合格，缺的留空，程式填。
    pub incomplete: bool,
}

impl Card {
    /// 照 `FIELDS` 的順序，每一格現在寫的。
    fn slots(&mut self) -> [&mut Option<String>; 8] {
        [
            &mut self.name,
            &mut self.change,
            &mut self.origin,
            &mut self.progress,
            &mut self.stuck,
            &mut self.todo,
            &mut self.after,
            &mut self.note,
        ]
    }

    fn values(&self) -> [&Option<String>; 8] {
        [
            &self.name,
            &self.change,
            &self.origin,
            &self.progress,
            &self.stuck,
            &self.todo,
            &self.after,
            &self.note,
        ]
    }

    /// 每一格的欄位名與現在寫的字。
    pub fn each(&self) -> impl Iterator<Item = (&'static str, Option<&str>)> {
        (FIELDS.iter().map(|(key, ..)| *key)).zip(self.values().map(|v| v.as_deref()))
    }

    fn clear(&mut self, keys: &[&str]) {
        for ((key, ..), slot) in FIELDS.iter().zip(self.slots()) {
            if keys.contains(key) {
                *slot = None;
            }
        }
    }

    /// `keys` 裡還空著的，拿 `from` 的補。
    fn fill(&mut self, keys: &[&str], from: &Card) {
        for (((key, ..), slot), old) in FIELDS.iter().zip(self.slots()).zip(from.values()) {
            if keys.contains(key) && slot.is_none() {
                slot.clone_from(old);
            }
        }
    }

    /// AI 剛交的那份整理成要查的樣子：頭尾空白去掉、空的當沒寫、不停下的格子多寫的兩格拿掉、沒變的拿上一張補。
    pub fn tidy(mut self, asks: bool, before: Option<&Card>) -> Card {
        for slot in self.slots() {
            let text = slot.take().map(|s| s.trim().to_string());
            *slot = text.filter(|s| !s.is_empty());
        }
        if !asks {
            self.clear(ASKING);
        }
        if let Some(before) = before {
            self.fill(CARRIED, before);
        }
        self
    }

    /// 改過的那份蓋上去：這次有寫的用新的，沒寫（只有空白也算）的留原本的。`asks` 同 `check`。
    pub fn patched(&self, newer: Card, asks: bool) -> Card {
        let mut out = newer.tidy(asks, None);
        let all: Vec<&str> = FIELDS.iter().map(|(key, ..)| *key).collect();
        out.fill(&all, self);
        out
    }

    /// 還是不合格：有問題的那幾格清空，名稱、改變、起因在上一張合格的就用上一張的。`asks`、`avoid` 同 `check`。
    pub fn keep_good(mut self, before: Option<&Card>, asks: bool, avoid: &[String]) -> Card {
        let bad = |card: &Card| -> Vec<&str> {
            (check(card, asks, avoid).iter().map(|(key, _)| *key)).collect()
        };
        self.clear(&bad(&self));
        if let Some(before) = before {
            let mut good = before.clone();
            good.clear(&bad(before));
            self.fill(CARRIED, &good);
        }
        self.incomplete = true;
        self
    }
}

/// 整理過（`Card::tidy`）的一張哪裡不合格：（哪一格, 給 AI 看的原因）；合格是空的。
/// `asks`：這一格做完會停下等使用者。`avoid`：不能用的詞。
pub fn check(card: &Card, asks: bool, avoid: &[String]) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    for ((key, label, max), value) in FIELDS.iter().zip(card.values()) {
        let mut add = |why: String| out.push((*key, format!("說明卡的{label}：{why}")));
        let Some(text) = value else {
            if *key != "note" && (asks || !ASKING.contains(key)) {
                add("沒寫".to_string());
            }
            continue;
        };
        let n = text.chars().count();
        if n > *max {
            add(format!("{n} 字，上限 {max}"));
        }
        if plain(text) != text.trim() {
            add("不能換行，也不能有看不見的字".to_string());
        }
        let used: Vec<&str> = (avoid.iter().map(String::as_str))
            .filter(|w| text.contains(w))
            .collect();
        if !used.is_empty() {
            let used = used.join("」「");
            add(format!("用了沒人看得懂的詞「{used}」，換成平常的講法"));
        }
        if *key == "name" {
            let parts: Vec<&str> = text.split('｜').collect();
            if parts.len() != 2 || parts.iter().any(|p| p.trim().is_empty()) {
                add("要寫成「前半｜事項」，中間剛好一個「｜」、兩邊都有字".to_string());
            }
        }
    }
    out
}

/// 工作現在停在第幾格；還沒開始算第 0 格，結束了是 `None`。
fn at(job: &Job) -> Option<usize> {
    // 不寫 `_`：狀態多一種時這裡編不過，逼著想清楚。
    match &job.status {
        Status::Pending => Some(0),
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => Some(*step),
        Status::Done | Status::Cancelled => None,
    }
}

/// 這件放哪一欄、是不是估的；做完、放棄的是 `None`。
/// 步驟表的格子有寫就用它，沒寫（舊工作）照進度段估；`not_begun` 是還沒開始做的。
/// 修正錯誤沒有「定目標」，那幾步放「找答案」。
pub fn column(
    table: &Table,
    job: &Job,
    work_type: Option<&str>,
    not_begun: bool,
) -> Option<(&'static str, bool)> {
    let step = table.steps.get(at(job)?)?;
    let written = step.column.as_deref();
    let known = written.and_then(|c| COLUMNS.iter().find(|k| **k == c));
    let (column, guessed) = match known {
        Some(c) => (*c, false),
        None => (guess(table, job, not_begun), true),
    };
    let column = match column {
        GOAL if work_type == Some(FIX) => ANSWER,
        c => c,
    };
    Some((column, guessed))
}

/// 照進度段估一欄。新首頁那邊沒拿到資料時也照這張對照估，兩邊的測試各寫死同一張。
fn guess(table: &Table, job: &Job, not_begun: bool) -> &'static str {
    match progress(table, job) {
        Some(p) if p.track == Track::Topic => ANSWER,
        Some(p) => match p.track.stages().get(p.at).copied() {
            Some("plan") => GOAL,
            Some("approve") => ANSWER,
            Some("implement") => MAKE,
            _ => RESULT,
        },
        // 統籌的卡要使用者處理時才出現，多半是問要不要結束。
        None if table.leads() => RESULT,
        None if not_begun => GOAL,
        None => MAKE,
    }
}

/// 卡上「目前進度」到「完成之後」還是不是現在的事。`approved_since`：寫卡那次執行開始之後有沒有關卡被核准過。
///
/// 要走過寫卡那一格才算（停在那格自己是退回重做）。寫給使用者看的（`CARD_ASK`）再加兩個：
/// - 不超過它後面的第一個關卡：關卡會被條件跳過（風險低的不停在核准計畫），少了這條，AI 在寫程式時卡上還寫「你核准後 AI 開始寫」。
/// - 之後沒有關卡被核准過：合併沒過會退回等檢查，位置又落在審程式與合併之間，少了這條，按過之後舊字會再跑出來。
pub fn fresh(table: &Table, job: &Job, card: &Card, approved_since: bool) -> bool {
    let wrote = |id: &str| table.steps.iter().position(|s| s.id == id);
    let (Some(now), Some(wrote)) = (at(job), card.step.as_deref().and_then(wrote)) else {
        return false;
    };
    if now <= wrote {
        return false;
    }
    if table.steps[wrote].card() != Some(CARD_ASK) {
        return true;
    }
    let gate = (table.steps.iter().enumerate().skip(wrote + 1))
        .find(|(_, s)| matches!(s.body, Body::Gate { .. }));
    !approved_since && gate.is_none_or(|(g, _)| now <= g)
}

/// 給人看的那張：過期的四格清空；「卡在哪裡」「你要做的」要現在真的停在關卡等使用者才給。
pub fn shown(table: Option<&Table>, job: &Job, mut card: Card, approved_since: bool) -> Card {
    if !table.is_some_and(|t| fresh(t, job, &card, approved_since)) {
        card.clear(PASSING);
    }
    let at_gate = matches!(&job.status, Status::WaitingYou { step, why: Why::Gate, .. }
        if table.and_then(|t| t.steps.get(*step)).is_some_and(|s| matches!(s.body, Body::Gate { .. })));
    if !at_gate {
        card.clear(ASKING);
    }
    card
}
