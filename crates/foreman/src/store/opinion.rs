//! 討論的 AI 交看法時一起交的一句結論與要使用者決定的題（資料檔 `texts` 一列，kind `opinion`，body 是這裡的 JSON）。
//!
//! 要不要交由程式決定（派工單的 `opinion`，`worker/watch.rs` 算），交回來的當下由 `problems` 查形狀，
//! 不合格請 AI 補一輪，補完還不合格這一格算沒做完：題目是這一步主要交的東西，空著放行等於「沒回不算同意」沒人守。
//! 這些題沒有預設、沒有期限，選項也不先點好：是討論時交給使用者的看法，不是 AI 做事做到一半問的題（`said.rs` 的 `SaidQuestion`）。
//! 使用者回答走面板的〔回一句〕（選的答案組成一句話送給 AI），程式不另記哪幾題答過了；
//! 所以寫結論那一格拿到的是這次討論每一版問過的題（`asked`），回了沒有交給寫結論的 AI 照對話判斷。

use super::read::Reader;
use super::said::TextRow;
use super::{JobId, StoreError};
use foreman_core::said::{
    HANDOFF, OPINION, OPINION_LINE_MAX, OPINION_OPTIONS_MAX, OPINION_OPTIONS_MIN,
    OPINION_QUESTIONS_MAX, TAKE, plain,
};
use foreman_core::table::Table;
use serde::{Deserialize, Serialize};

/// 討論那種工作的代號（`foreman_core::card::WORK_TYPES`）。
const TOPIC: &str = "topic";

/// 一版看法的結論與題目。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opinion {
    pub conclusion: String,
    #[serde(default)]
    pub questions: Vec<OpinionQuestion>,
}

/// 要使用者決定的一題。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpinionQuestion {
    pub text: String,
    #[serde(default)]
    pub options: Vec<OpinionOption>,
}

/// 一題的一個選項：`outcome` 是選了會怎樣，`recommended` 是 AI 建議的那個（剛好一個）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpinionOption {
    pub key: String,
    pub text: String,
    pub outcome: String,
    #[serde(default)]
    pub recommended: bool,
}

/// 哪裡不合格，每種一句、寫給 AI 照著改（接在「少了」後面，照 `worker/gave.rs` 的 `short` 寫法）。合格是空的。
/// 沒有題（空陣列）合格：這次沒有要使用者決定的就不硬湊。
pub fn problems(opinion: Option<&Opinion>) -> Vec<String> {
    let Some(o) = opinion else {
        return vec![
            "一句結論與要他決定的題（放進 opinion：conclusion 一句、questions 沒有就給空陣列）"
                .to_string(),
        ];
    };
    let mut out = Vec::new();
    let line = o.conclusion.trim();
    if line.is_empty() {
        out.push("opinion 的 conclusion（是空的，要寫一句結論）".to_string());
    } else if plain(line) != line {
        out.push("opinion 的 conclusion 只能一行（不能換行，也不能有看不見的字）".to_string());
    } else if line.chars().count() > OPINION_LINE_MAX {
        out.push(format!(
            "opinion 的 conclusion 要在 {OPINION_LINE_MAX} 字內（現在 {} 字）",
            line.chars().count()
        ));
    }
    if o.questions.len() > OPINION_QUESTIONS_MAX {
        out.push(format!(
            "opinion 的 questions 最多 {OPINION_QUESTIONS_MAX} 題（現在 {} 題；不急的下一版再問）",
            o.questions.len()
        ));
    }
    for (i, q) in o.questions.iter().enumerate() {
        if let Some(why) = q.trouble() {
            out.push(format!("opinion 的 questions 第 {} 題{why}", i + 1));
        }
    }
    // 寫結論那一格照題目原文去重複（`asked`），同一版兩題同字會合成一題，其中一題的答案就沒人交代。
    let texts: Vec<&str> = o.questions.iter().map(|q| q.text.trim()).collect();
    if let Some(n) = (1..texts.len()).find(|&n| texts[..n].contains(&texts[n])) {
        out.push(format!(
            "opinion 的 questions 第 {} 題跟前面某題一字不差（每題要問不同的事）",
            n + 1
        ));
    }
    out
}

impl OpinionQuestion {
    /// 這一題哪裡不合格（接在「第幾題」後面）；合格回 `None`。
    fn trouble(&self) -> Option<String> {
        let blank = |s: &str| s.trim().is_empty();
        let (low, high) = (OPINION_OPTIONS_MIN, OPINION_OPTIONS_MAX);
        let keys: Vec<&str> = self.options.iter().map(|o| o.key.trim()).collect();
        let once = |k: &&str| !k.is_empty() && keys.iter().filter(|other| *other == k).count() == 1;
        let picked = self.options.iter().filter(|o| o.recommended).count();
        // 送出的那句是「一題一行：題目 → 選的」，題目或選項換行就對不上是哪一題。
        let one_line = |s: &str| plain(s.trim()) == s.trim();
        if blank(&self.text) {
            Some("的 text 是空的".to_string())
        } else if !one_line(&self.text) || !self.options.iter().all(|o| one_line(&o.text)) {
            Some("的 text 或選項的 text 只能一行（不能換行，也不能有看不見的字）".to_string())
        } else if !(low..=high).contains(&self.options.len()) {
            Some(format!(
                "的選項要 {low}～{high} 個（現在 {} 個）",
                self.options.len()
            ))
        } else if !keys.iter().all(once) {
            Some("選項的 key 有空的或重複的".to_string())
        } else if self
            .options
            .iter()
            .any(|o| blank(&o.text) || blank(&o.outcome))
        {
            Some("有選項的 text 或 outcome 是空的（outcome 寫選了會怎樣）".to_string())
        } else if picked != 1 {
            Some(format!(
                "的 recommended 要剛好一個是 true（現在 {picked} 個）"
            ))
        } else {
            None
        }
    }
}

/// 讀一列 `opinion` 的 body；形狀不對（不是這一版程式寫的）當沒有。
pub fn parse(body: &str) -> Option<Opinion> {
    serde_json::from_str(body).ok()
}

/// 面板、編輯器接手印的那一版：跟最新一份看法全文（`take`）同一次執行交的。
/// 不是同一次的不給：不然新一版全文旁邊會配上舊一版的題（那次 AI 沒交題，例如換版前開的討論）。
pub fn latest(texts: &[TextRow]) -> Option<Opinion> {
    let take = texts
        .iter()
        .filter(|t| t.kind == TAKE)
        .max_by_key(|t| t.run)?;
    let same = |t: &&TextRow| t.kind == OPINION && t.run == take.run;
    parse(&texts.iter().find(same)?.body)
}

/// 同一題問了好幾版（AI 照規矩把沒回的照列）只留一份：照題目原文比，照第一次問的先後排，選項照最後一次問的。
pub fn asked(bodies: &[String]) -> Vec<OpinionQuestion> {
    let mut out: Vec<OpinionQuestion> = Vec::new();
    for q in bodies
        .iter()
        .filter_map(|b| parse(b))
        .flat_map(|o| o.questions)
    {
        match out.iter_mut().find(|had| had.text.trim() == q.text.trim()) {
            Some(had) => *had = q,
            None => out.push(q),
        }
    }
    out
}

impl Reader {
    /// 這件每一次交的 `opinion` 原文，舊的在前。
    pub fn opinions(&self, job: JobId) -> Result<Vec<String>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT body FROM texts WHERE job_id = ?1 AND kind = ?2 ORDER BY run")?;
        let rows = stmt.query_map(rusqlite::params![job, OPINION], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// 步驟表是討論（`work_type` 是 `topic`）。量測、寫文件的說明不改格式（`report.toml` 沒寫 `work_type`）。
fn is_topic(table: &Table) -> bool {
    table.work_type.as_deref() == Some(TOPIC)
}

/// 這一格派工時要不要請 AI 另交一句結論與題目：討論、而且這一格交看法。
pub fn asks_here(table: &Table, gives: &[String]) -> bool {
    is_topic(table) && gives.iter().any(|g| g == TAKE)
}

/// 這一格派工時要不要帶這次討論問過的題：討論、而且這一格寫結論（交 `handoff`）。
pub fn hands_asked(table: &Table, gives: &[String]) -> bool {
    is_topic(table) && gives.iter().any(|g| g == HANDOFF)
}
