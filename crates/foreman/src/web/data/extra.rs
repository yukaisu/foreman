//! 一件工作附帶的、存成 JSON 的那些欄位轉成有型別的值。型別不對的只空那一格，並記一則提醒。
//! 整包與面板都從這裡拿，所以面板才看得到的那幾格壞了，頁頂一樣有提醒。

use crate::engine::program::message::RetryNote;
use crate::store::checkup::AtStop;
use crate::store::said::{Goes, LineRow};
use crate::store::snap::{QuestionRow, Side};
use crate::store::{JobId, Millis};
use foreman_core::card::Card;
use foreman_core::criteria::Verdict;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;

/// 讀壞的一格，放進整包的 `health`。
pub struct Bad {
    pub raw: String,
    pub since: Millis,
}

/// 一張示意圖。
#[derive(Debug, Deserialize)]
pub struct Image {
    pub name: String,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Deserialize)]
pub struct Choice {
    pub key: String,
    pub text: String,
    pub outcome: Option<String>,
    pub recommended: bool,
    pub goes: Option<Goes>,
}

/// 逐條判的結果：照第幾版條件、每條一筆。
#[derive(Debug, Deserialize)]
pub struct Judged {
    pub version: u32,
    pub checks: Vec<Check>,
    /// 是 AI 自己說不過的那次交的（`apply.rs` 的 `write_failed_judged`）。
    #[serde(default)]
    pub said_failed: bool,
}

#[derive(Debug, Deserialize)]
pub struct Check {
    pub verdict: Verdict,
    pub evidence: String,
}

#[derive(Debug)]
pub struct Tests {
    pub red: Vec<String>,
    pub skipped: Vec<String>,
    pub flaky: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Extra {
    /// 一句話的那幾句，鍵是 `lines.name`。
    said: BTreeMap<String, String>,
    pub how: Option<Vec<String>>,
    pub card: Option<Card>,
    pub mockup: Option<(i64, Vec<Image>)>,
    /// 最近一次拍的改完的畫面。
    pub shots: Option<(i64, Vec<Image>)>,
    /// 還沒答的題各有哪些選項，鍵是題目編號；讀壞的那題是空的。
    pub choices: BTreeMap<i64, Vec<Choice>>,
    pub judged: Option<Judged>,
    pub tests: Option<Tests>,
    /// 還沒結束那次執行的「卡在哪」（`runs.retry`）；沒在重試、或讀壞了是 `None`。
    pub retry: Option<RetryNote>,
    /// 停在審查不過時，接手審的 AI 換過幾個（`Snap::swaps_at_stop`）；組整包時另外填，`new` 一律給 0。
    pub swaps: u32,
    /// 另一個 AI 查這次停下的原因（`Snap::checkup_at_stop`）；組整包時另外填，`new` 一律給 `None`。
    pub checkup: Option<AtStop>,
}

/// 畫面要的每一句，與提醒裡怎麼叫它：頁頂是給人看的，不寫資料檔裡的英文名。
/// 不在這裡的：刪掉的測試另外讀（`Snap::deleted_tests`）；「檢查」那句是 AI 寫的，合併卡改放程式量的數字；
/// 「要不要先給你看」帶在停在合併的原因裡。其他要跟 `said::LINE_NAMES` 一樣（`tests/web_data.rs` 比）。
pub const LABELS: &[(&str, &str)] = &[
    ("asks", "在問什麼"),
    ("want", "你要的"),
    ("intended", "原本想做"),
    ("how", "怎麼做"),
    ("not_doing", "不做"),
    ("review_note", "審查"),
    ("outcome", "做完看到"),
    ("changes", "改了什麼"),
    ("delivered", "做出了"),
    ("did", "做了什麼"),
    ("card", "說明卡"),
];

impl Extra {
    pub fn new(id: JobId, side: &Side, bad: &mut Vec<Bad>) -> Extra {
        let mut x = Extra::default();
        let mut note = |what: &str, raw: &str, why: &str, since| {
            let raw = format!(
                "工作 {id} 的「{what}」讀不出來，先空著：{why}，存的是 {}",
                cut(raw)
            );
            bad.push(Bad { raw, since });
        };
        for LineRow {
            name, value, at, ..
        } in &side.lines
        {
            // 不在清單上的（例如刪掉的測試）這裡不給畫面，也就不查。
            let Some((_, label)) = LABELS.iter().find(|(n, _)| n == name) else {
                continue;
            };
            let read = if name == "how" {
                json(value).map(|how| x.how = how)
            } else if name == "card" {
                json(value).map(|card| x.card = card)
            } else {
                json(value).map(|s: Option<String>| {
                    x.said.extend(s.map(|s| (name.clone(), s)));
                })
            };
            if let Err(why) = read {
                note(label, value, &why, *at);
            }
        }
        for (row, what, to) in [
            (&side.mockup, "示意圖", &mut x.mockup),
            (&side.shots, "改完的畫面", &mut x.shots),
        ] {
            let Some(m) = row else { continue };
            match images(&m.images) {
                Ok(list) => *to = Some((m.n, list)),
                Err(why) => note(what, &m.images, &why, m.at),
            }
        }
        for q in &side.questions {
            let choices = choices(q).unwrap_or_else(|why| {
                let raw = q.options.as_deref().unwrap_or("空的");
                note("題目的選項", raw, &why, q.asked_at);
                Vec::new()
            });
            x.choices.insert(q.id, choices);
        }
        if let Some((raw, at, _)) = &side.judged {
            match json(raw) {
                Ok(j) => x.judged = Some(j),
                Err(why) => note("完成條件逐條結果", raw, &why, *at),
            }
        }
        if let Some(c) = &side.check {
            let lists = [&c.red, &c.skipped, &c.flaky].map(|raw| json(raw).map_err(|e| (raw, e)));
            match lists {
                [Ok(red), Ok(skipped), Ok(flaky)] => {
                    x.tests = Some(Tests {
                        red,
                        skipped,
                        flaky,
                    });
                }
                [a, b, c_] => {
                    if let Some((raw, why)) =
                        [a.err(), b.err(), c_.err()].into_iter().flatten().next()
                    {
                        note("檢查結果", raw, &why, c.at);
                    }
                }
            }
        }
        if let Some(raw) = &side.retry {
            match RetryNote::parse(raw) {
                Ok(n) => x.retry = Some(n),
                Err(why) => {
                    let at = side.open_run.as_ref().map_or(0, |o| o.started_at);
                    note("卡在哪", raw, &why, at);
                }
            }
        }
        x
    }

    /// 一句話的那幾句；沒交過、或讀壞了是 `None`。
    pub fn said(&self, name: &str) -> Option<&str> {
        self.said.get(name).map(String::as_str)
    }
}

/// 錯誤不附 serde 那句英文：這句會寫在頁頂給人看，存的原文就看得出哪裡不對。
fn json<T: DeserializeOwned>(raw: &str) -> Result<T, String> {
    serde_json::from_str(raw).map_err(|_| "內容的格式不對".to_string())
}

/// 一版示意圖的每張圖；至少一張，檔名只能是檔名（不能帶資料夾）。
pub fn images(raw: &str) -> Result<Vec<Image>, String> {
    let list: Vec<Image> = json(raw)?;
    if list.is_empty() {
        return Err("一張圖都沒有".to_string());
    }
    match list.iter().find(|i| !super::files::plain(&i.name)) {
        Some(i) => Err(format!("「{}」不是檔名", i.name)),
        None => Ok(list),
    }
}

/// 一題的選項；預設那個要在選項裡（畫面照它寫「到期照哪個做」）。
fn choices(q: &QuestionRow) -> Result<Vec<Choice>, String> {
    let list: Vec<Choice> = json(q.options.as_deref().ok_or("沒有存選項")?)?;
    if list.iter().any(|c| c.key == q.default_answer) {
        Ok(list)
    } else {
        Err(format!("預設「{}」不在選項裡", q.default_answer))
    }
}

/// 提醒裡的原文最多 80 字：頁頂一則一行，再長就蓋掉別的。
fn cut(raw: &str) -> String {
    match raw.char_indices().nth(80) {
        Some((i, _)) => format!("{}…", &raw[..i]),
        None => raw.to_string(),
    }
}
