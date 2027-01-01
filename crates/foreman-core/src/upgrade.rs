//! 改版工作：步驟表發布新版之後，AI 逐件判斷舊工作怎麼換。這裡只算：哪些換法做得到、給 AI 的題目檔、
//! AI 交的答案檔每件過不過、第二次還不過的改成拿不準。讀檔、寫資料檔、真的換在 `foreman`。
//!
//! 刻意這樣，改之前先讀：
//! - 檢查一律照「列出那一刻」的狀態（`Listed::state`）跑 `switch::plan`：AI 判斷期間工作自己往前走不算 AI 判錯，
//!   留給換的那一步發現「判斷後動過」不換。
//! - 判斷的代號四個（`Verdict`），字就是資料檔 `upgrade_items.verdict` 與網頁改版報告面板的寫法。
//! - 答案檔格式只在這裡（`Answer`、`ANSWER_FORMAT`），題目檔最後照印，提示詞不抄第二份。
//! - 答案檔整份讀不懂、沒交、多了沒列出的工作：每件都算這一次不過（整份退回重寫）。
//! - 拿不準的做法只留做得到的；一個都做不到才算這件不過。過了之後沒有「照舊做完」就由程式補一個
//!   （`with_keep_old`）：你核准前才改得回「不換」。補在檢查之後，AI 沒列做得到的做法照舊算不過。
//! - 第二次還不過、程式改成拿不準的，做法由程式照 `ways` 列（`ways_as_choices`）再補照舊；
//!   「最多 3 個」只管 AI 交的，不管程式補的。

use crate::decide::{Job, Status, Why};
use crate::snapshot::Frozen;
use crate::switch::{self, Diff, How, Mark};
use crate::table::{Body, Step};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// AI 對一件舊工作的判斷。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// 照舊做完。
    KeepOld,
    /// 換到新版接著走。
    MoveOn,
    /// 換到新版、退回 `back_to` 那格重做。
    MoveBack,
    /// 拿不準：列幾個做法給你選，照舊版走。
    Unsure,
}

impl Verdict {
    pub const ALL: [Verdict; 4] = [
        Verdict::KeepOld,
        Verdict::MoveOn,
        Verdict::MoveBack,
        Verdict::Unsure,
    ];

    /// 資料檔、網頁格式、答案檔裡的寫法；四個字只寫在這裡。
    pub const fn as_str(self) -> &'static str {
        match self {
            Verdict::KeepOld => "keep_old",
            Verdict::MoveOn => "move_on",
            Verdict::MoveBack => "move_back",
            Verdict::Unsure => "unsure",
        }
    }

    pub fn parse(s: &str) -> Option<Verdict> {
        Verdict::ALL.into_iter().find(|v| v.as_str() == s)
    }

    /// 給人看的說法。
    pub fn words(self) -> &'static str {
        match self {
            Verdict::KeepOld => "照舊做完",
            Verdict::MoveOn => "換到新版接著走",
            Verdict::MoveBack => "換到新版、退回重做",
            Verdict::Unsure => "拿不準",
        }
    }
}

/// AI 交的答案檔。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    /// 這次改了什麼，一句話。
    #[serde(default)]
    pub summary: String,
    pub items: Vec<AnswerItem>,
}

/// 答案檔裡的一件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerItem {
    pub job: i64,
    pub verdict: Verdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_to: Option<String>,
    #[serde(default)]
    pub reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
}

/// 拿不準時列的一個做法。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub key: String,
    pub verdict: Verdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_to: Option<String>,
    pub text: String,
}

/// 題目檔最後印的答案檔格式。
pub const ANSWER_FORMAT: &str = r#"答案檔 upgrade/answer.json 是一份 JSON：

{
  "summary": "這次改了什麼，一句話",
  "items": [
    {"job": 1, "verdict": "move_on", "reason": "為什麼"},
    {"job": 2, "verdict": "move_back", "back_to": "新版的格子名", "reason": "為什麼"},
    {"job": 3, "verdict": "keep_old", "reason": "為什麼"},
    {"job": 4, "verdict": "unsure", "reason": "為什麼拿不準", "choices": [
      {"key": "a", "verdict": "move_back", "back_to": "新版的格子名", "text": "這樣做的意思"},
      {"key": "b", "verdict": "keep_old", "text": "這樣做的意思"}
    ]}
  ]
}

- 每件列出的工作剛好一筆；verdict 只能是 keep_old、move_on、move_back、unsure。
- move_back 一定要寫 back_to；move_on、move_back 只能用那件「做得到的換法」裡列的。
- unsure 的 choices 寫 2 到 3 個，key 不重複、text 不空，verdict 不能是 unsure。
- back_to 只寫在 move_back（含做法裡的），choices 只寫在 unsure。
- 多寫別的欄位、寫了沒列出的工作，整份退回重寫。
- 退回原因用給人看的說法：照舊做完＝keep_old、換到新版接著走＝move_on、換到新版、退回重做＝move_back、拿不準＝unsure；退回哪一格＝back_to，可選的做法＝choices，代號＝key，說明＝text。"#;

/// 一件要判的舊工作：編號、列出那一刻的狀態、它用的舊版與要換去的新版。
#[derive(Debug, Clone, Copy)]
pub struct Listed<'a> {
    pub job: i64,
    pub state: &'a Job,
    pub old: &'a Frozen,
    pub new: &'a Frozen,
}

/// 做得到的換法（照舊做完一定做得到，不列）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    MoveOn,
    MoveBack(String),
}

/// 這件工作照列出那一刻的狀態，換到新版做得到哪些換法：照新版接著走，與退回新版每一格。
pub fn ways(job: &Job, old: &Frozen, new: &Frozen) -> Vec<Way> {
    let mut out = Vec::new();
    if switch::plan(job, old, new, &How::MoveOn).is_ok() {
        out.push(Way::MoveOn);
    }
    for step in &new.table.steps {
        let how = How::MoveBack {
            to: step.id.clone(),
            why: "檢查".to_string(),
        };
        if switch::plan(job, old, new, &how).is_ok() {
            out.push(Way::MoveBack(step.id.clone()));
        }
    }
    out
}

/// 一件檢查過的判斷。拿不準的 `choices` 只留做得到的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub verdict: Verdict,
    pub back_to: Option<String>,
    pub reason: String,
    pub choices: Vec<Choice>,
}

/// 整份答案檢查完：AI 寫的一句話，與每件（照列出的順序）過了的判斷或不過的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub summary: Option<String>,
    pub items: Vec<(i64, Result<Judged, String>)>,
}

/// 檢查答案檔。`answer` 是答案檔的原文；沒交是 `None`。
pub fn check(listed: &[Listed], answer: Option<&str>) -> Checked {
    let all = |why: String| Checked {
        summary: None,
        items: listed.iter().map(|l| (l.job, Err(why.clone()))).collect(),
    };
    let Some(text) = answer else {
        return all("沒交答案檔 upgrade/answer.json（每次都要寫一份新的）".to_string());
    };
    let answer: Answer = match serde_json::from_str(text) {
        Ok(a) => a,
        Err(e) => return all(format!("{UNREADABLE}：{e}")),
    };
    let extra: Vec<String> = answer
        .items
        .iter()
        .filter(|i| !listed.iter().any(|l| l.job == i.job))
        .map(|i| i.job.to_string())
        .collect();
    if !extra.is_empty() {
        return all(format!(
            "答案檔寫了沒列出的工作 {}，整份重寫",
            extra.join("、")
        ));
    }
    let items = listed
        .iter()
        .map(|l| {
            let mine: Vec<&AnswerItem> = answer.items.iter().filter(|i| i.job == l.job).collect();
            let judged = match mine.as_slice() {
                [] => Err("漏判：沒有這件的判斷".to_string()),
                [one] => judge_one(l, one),
                many => Err(format!("同一件判了 {} 次，只能一筆", many.len())),
            };
            (l.job, judged)
        })
        .collect();
    let summary = Some(answer.summary.trim().to_string()).filter(|s| !s.is_empty());
    Checked { summary, items }
}

/// 一件的判斷做不做得到。
fn judge_one(l: &Listed, item: &AnswerItem) -> Result<Judged, String> {
    if item.reason.trim().is_empty() {
        return Err("沒寫理由".to_string());
    }
    if item.verdict != Verdict::MoveBack && item.back_to.is_some() {
        return Err("只有「換到新版、退回重做」要寫退回哪一格".to_string());
    }
    if item.verdict != Verdict::Unsure && !item.choices.is_empty() {
        return Err("只有「拿不準」要列可選的做法".to_string());
    }
    let back_to = match item.verdict {
        Verdict::MoveBack => match &item.back_to {
            Some(t) if !t.trim().is_empty() => Some(t.clone()),
            _ => return Err("「換到新版、退回重做」沒寫退回新版哪一格".to_string()),
        },
        _ => None,
    };
    let mut choices = Vec::new();
    match item.verdict {
        Verdict::KeepOld => {}
        Verdict::MoveOn | Verdict::MoveBack => {
            way_ok(l, item.verdict, back_to.as_deref(), &item.reason)?;
        }
        Verdict::Unsure => {
            choices_ok(&item.choices)?;
            let mut why_not = Vec::new();
            for c in &item.choices {
                match way_ok(l, c.verdict, c.back_to.as_deref(), &c.text) {
                    Ok(()) => choices.push(c.clone()),
                    Err(e) => why_not.push(format!("做法 {}：{e}", c.key)),
                }
            }
            if choices.is_empty() {
                let detail = if why_not.is_empty() {
                    "沒列做法".to_string()
                } else {
                    why_not.join("；")
                };
                return Err(format!("拿不準的做法沒有一個做得到（{detail}）"));
            }
            choices = with_keep_old(choices);
        }
    }
    Ok(Judged {
        verdict: item.verdict,
        back_to,
        reason: item.reason.trim().to_string(),
        choices,
    })
}

/// 程式補的「照舊做完」那個做法的說明。
pub const KEEP_OLD_TEXT: &str = "照舊版做完（不換）";

/// 做法裡沒有「照舊做完」就在最後補一個：代號用 `old`，被用掉就 `old2`、`old3`…。
pub fn with_keep_old(mut choices: Vec<Choice>) -> Vec<Choice> {
    if choices.iter().any(|c| c.verdict == Verdict::KeepOld) {
        return choices;
    }
    let key = (1..)
        .map(|n| match n {
            1 => "old".to_string(),
            n => format!("old{n}"),
        })
        .find(|k| !choices.iter().any(|c| c.key == *k))
        .unwrap_or_default();
    choices.push(Choice {
        key,
        verdict: Verdict::KeepOld,
        back_to: None,
        text: KEEP_OLD_TEXT.to_string(),
    });
    choices
}

/// 程式改成拿不準的那件：照列出那一刻做得到的換法列成做法，代號 `1`、`2`…（不含照舊，外面再補）。
/// `listed` 裡沒有這件回空的。
pub fn ways_as_choices(listed: &[Listed], job: i64) -> Vec<Choice> {
    let Some(l) = listed.iter().find(|l| l.job == job) else {
        return Vec::new();
    };
    ways(l.state, l.old, l.new)
        .into_iter()
        .zip(1..)
        .map(|(w, n): (Way, u32)| match w {
            Way::MoveOn => Choice {
                key: n.to_string(),
                verdict: Verdict::MoveOn,
                back_to: None,
                text: Verdict::MoveOn.words().to_string(),
            },
            Way::MoveBack(to) => Choice {
                key: n.to_string(),
                verdict: Verdict::MoveBack,
                text: format!("換到新版、退回 {to} 重做"),
                back_to: Some(to),
            },
        })
        .collect()
}

/// 從存著的做法（資料檔 `choices` 那欄的 JSON 原文）找代號是 `key` 的那個；沒有、讀不懂回 `None`。
pub fn choice(choices: Option<&str>, key: &str) -> Option<Choice> {
    let all: Vec<Choice> = serde_json::from_str(choices?).ok()?;
    all.into_iter().find(|c| c.key == key)
}

/// 拿不準的做法清單本身：最多 3 個、每個的代號與說明不空、代號不重複（給你選時靠代號分）。
fn choices_ok(choices: &[Choice]) -> Result<(), String> {
    if choices.len() > 3 {
        return Err(format!("拿不準的做法最多 3 個，寫了 {} 個", choices.len()));
    }
    for (i, c) in choices.iter().enumerate() {
        if c.key.trim().is_empty() || c.text.trim().is_empty() {
            return Err("拿不準的做法要寫代號與說明".to_string());
        }
        if choices[..i].iter().any(|d| d.key == c.key) {
            return Err(format!("拿不準的做法代號 {} 重複", c.key));
        }
    }
    Ok(())
}

/// 一個換法照列出那一刻的狀態做不做得到。
fn way_ok(l: &Listed, verdict: Verdict, back_to: Option<&str>, why: &str) -> Result<(), String> {
    let how = match (verdict, back_to) {
        (Verdict::KeepOld, None) => return Ok(()),
        (Verdict::Unsure, _) => return Err("做法不能又是「拿不準」".to_string()),
        (Verdict::KeepOld | Verdict::MoveOn, Some(_)) => {
            return Err("只有「換到新版、退回重做」要寫退回哪一格".to_string());
        }
        (Verdict::MoveOn, _) => How::MoveOn,
        (Verdict::MoveBack, Some(to)) => How::MoveBack {
            to: to.to_string(),
            why: why.to_string(),
        },
        (Verdict::MoveBack, None) => {
            return Err("「換到新版、退回重做」沒寫退回新版哪一格".to_string());
        }
    };
    switch::plan(l.state, l.old, l.new, &how)
        .map(|_| ())
        .map_err(|p| {
            let all: Vec<String> = p.iter().map(ToString::to_string).collect();
            format!("「{}」做不到：{}", verdict.words(), all.join("；"))
        })
}

/// 這一次檢查的結論。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    /// 全部過了（第二次還不過的已改成拿不準）：每件最後的判斷，與第二次不過的原因（沒有是 `None`）。
    Pass {
        items: Vec<(i64, Judged, Option<String>)>,
        summary: Option<String>,
    },
    /// 有件第一次不過：整批退回給 AI，`reason` 逐件寫給它。
    Fail { reason: String },
}

/// 整份讀不懂：後面接 JSON 程式庫的英文原話，第一次不過退回時給 AI 看；第二次不過時報告只寫這句，原話只留在 problem。
const UNREADABLE: &str = "答案檔讀不懂";
/// 照「這件在這次之前已經不過幾次」（只數最後一次在 look 退回之後的）收尾：
/// 有件是第一次不過就整批不過；第二次以上還不過的改成拿不準、照舊版，不讓整件改版卡住，
/// 做法照 `listed` 裡那件做得到的換法列、最後補照舊。
pub fn settle(checked: Checked, failed_before: &BTreeMap<i64, u32>, listed: &[Listed]) -> Settled {
    let mut first = Vec::new();
    let mut items = Vec::new();
    for (job, judged) in checked.items {
        match judged {
            Ok(j) => items.push((job, j, None)),
            Err(why) if failed_before.get(&job).copied().unwrap_or(0) == 0 => {
                first.push(format!("工作 {job}：{why}"));
            }
            Err(why) => {
                // 舊寫法還在：這裡比對原因文字，新程式不要模仿，要分情況就用 enum 分種類（見 CLAUDE.md〈寫 Rust 時〉）。
                let shown = if why.starts_with(UNREADABLE) {
                    UNREADABLE
                } else {
                    &why
                };
                let unsure = Judged {
                    verdict: Verdict::Unsure,
                    back_to: None,
                    reason: format!("判了兩次都做不到，改成拿不準：{shown}"),
                    choices: with_keep_old(ways_as_choices(listed, job)),
                };
                items.push((job, unsure, Some(why)));
            }
        }
    }
    if !first.is_empty() {
        return Settled::Fail {
            reason: format!(
                "下面幾件的判斷做不到，請改了重交一份答案檔：{}",
                first.join("；")
            ),
        };
    }
    Settled::Pass {
        items,
        summary: checked.summary,
    }
}

/// 題目檔裡一組舊版：版號、凍結內容、從這版到新版之間每次發布寫的原因（版號, 原因）。
#[derive(Debug, Clone, Copy)]
pub struct Group<'a> {
    pub version: i64,
    pub old: &'a Frozen,
    pub whys: &'a [(i64, String)],
}

/// 題目檔裡的一件：編號、標題、用哪一組舊版（版號）、列出那一刻的狀態，
/// 與補判時上一輪的說明（上一輪判了什麼、為什麼沒換；一般改版是 `None`）。
#[derive(Debug, Clone, Copy)]
pub struct Question<'a> {
    pub job: i64,
    pub title: &'a str,
    pub version: i64,
    pub state: &'a Job,
    pub earlier: Option<&'a str>,
}

/// 組給 AI 的題目檔（Markdown）。
pub fn input(
    table: &str,
    to: i64,
    new: &Frozen,
    groups: &[Group],
    questions: &[Question],
) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "# 改版：{table} 表換到第 {to} 版\n\n每件舊工作要判一次。先看為什麼改、兩版差在哪，再看每件停在哪、做得到哪些換法。\n"
    );
    for g in groups {
        let diff = switch::diff(g.old, new);
        let _ = writeln!(s, "## 第 {} 版 → 第 {to} 版\n", g.version);
        let _ = writeln!(s, "### 為什麼改（每次發布寫的原因）\n");
        for (v, why) in g.whys {
            let _ = writeln!(s, "- 第 {v} 版：{why}");
        }
        let _ = writeln!(s, "\n### 逐格差異（照新版順序；拿掉的另列）\n");
        write_diff(&mut s, &diff, g.old, new);
        let _ = writeln!(s, "\n### 用第 {} 版的工作\n", g.version);
        for q in questions.iter().filter(|q| q.version == g.version) {
            write_question(&mut s, q, g.old, new, &diff);
        }
    }
    let _ = writeln!(s, "## 答案檔格式\n\n{ANSWER_FORMAT}");
    s
}

fn write_diff(s: &mut String, diff: &Diff, old: &Frozen, new: &Frozen) {
    for (name, mark) in &diff.new {
        let step = new.table.steps.iter().find(|st| st.id == *name);
        match mark {
            Mark::Same => {
                let _ = writeln!(s, "- {name}：沒改");
            }
            Mark::Added => {
                let _ = writeln!(s, "- {name}：新加\n");
                if let Some(st) = step {
                    write_step(s, "新版", st, new);
                }
            }
            Mark::Changed | Mark::Removed => {
                let _ = writeln!(s, "- {name}：改了\n");
                if let Some(st) = old.table.steps.iter().find(|st| st.id == *name) {
                    write_step(s, "舊版", st, old);
                }
                if let Some(st) = step {
                    write_step(s, "新版", st, new);
                }
            }
        }
    }
    for (name, mark) in &diff.old {
        if *mark == Mark::Removed {
            let _ = writeln!(s, "- {name}：拿掉了\n");
            if let Some(st) = old.table.steps.iter().find(|st| st.id == *name) {
                write_step(s, "舊版", st, old);
            }
        }
    }
}

/// 一格的全文：欄位，與它指到的提示詞或腳本內容。
fn write_step(s: &mut String, label: &str, step: &Step, f: &Frozen) {
    let _ = writeln!(s, "  {label}：\n\n```\n{step:#?}\n```\n");
    let file = match &step.body {
        Body::Ai { prompt, .. } => Some(prompt),
        Body::Program { script, .. } => script.as_ref(),
        Body::Children { wake, .. } => wake.as_ref().map(|w| &w.prompt),
        Body::Gate { .. } => None,
    };
    if let Some(path) = file
        && let Some(text) = f.files.get(path)
    {
        let _ = writeln!(s, "  {label} {path} 全文：\n\n```\n{text}\n```\n");
    }
}

fn write_question(s: &mut String, q: &Question, old: &Frozen, new: &Frozen, diff: &Diff) {
    let name = |i: &usize| {
        old.table
            .steps
            .get(*i)
            .map_or_else(|| format!("第 {i} 格"), |st| st.id.clone())
    };
    let _ = writeln!(s, "#### 工作 {}「{}」\n", q.job, q.title);
    let _ = writeln!(s, "- 現在：{}", status_words(&q.state.status, &name));
    let walked: Vec<String> = q
        .state
        .entries
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(i, n)| format!("{}（{n} 次）", name(i)))
        .collect();
    let _ = writeln!(
        s,
        "- 走過的格子：{}",
        if walked.is_empty() {
            "還沒有".to_string()
        } else {
            walked.join("、")
        }
    );
    let p = switch::position(q.state, &old.table, &new.table, diff);
    let list = |v: &[String]| {
        if v.is_empty() {
            "無".to_string()
        } else {
            v.join("、")
        }
    };
    let _ = writeln!(
        s,
        "- 相對新版：停的那格{}；走過而改了的：{}；新版排在它前面、它沒走過的：{}；會再走一次的：{}；它後面改了或新加的：{}",
        if p.at_changed { "改了" } else { "沒改" },
        list(&p.changed_before),
        list(&p.skipped),
        list(&p.repeated),
        list(&p.after)
    );
    let mut ways_text = vec!["keep_old".to_string()];
    ways_text.extend(ways(q.state, old, new).into_iter().map(|w| match w {
        Way::MoveOn => "move_on".to_string(),
        Way::MoveBack(to) => format!("move_back 到 {to}"),
    }));
    if let Some(earlier) = q.earlier {
        let _ = writeln!(s, "- 上一輪：{earlier}（只當參考，照它現在停的位置重判）");
    }
    let _ = writeln!(s, "- 做得到的換法：{}\n", ways_text.join("、"));
}

fn status_words(status: &Status, name: &dyn Fn(&usize) -> String) -> String {
    match status {
        Status::Pending => "還沒開始".to_string(),
        Status::Ready { step } => format!("要走 {}", name(step)),
        Status::Running { step, .. } => format!("{} 正在做", name(step)),
        Status::WaitingYou { step, why, .. } => {
            let why = match why {
                Why::Gate => "關卡".to_string(),
                Why::WrapUp => "收尾，等剩下的事處理完".to_string(),
                Why::Failed { reason } => format!("不過：{reason}"),
                Why::Broken { reason, .. } => format!("未完成：{reason}"),
                Why::MissingFact { fact } => format!("缺資料 {fact}"),
                Why::ChildCancelled { count } => format!("子工作有 {count} 件被取消"),
                Why::AfterCancelled { count, .. } => format!("要等的有 {count} 件被取消"),
            };
            format!("停在 {} 等人：{why}", name(step))
        }
        Status::WaitingChildren {
            step, open: true, ..
        } => format!("在 {} 管著底下的工作，離開這格之前不能換版", name(step)),
        Status::WaitingChildren { step, .. } => format!("在 {} 等子工作", name(step)),
        Status::Halted { step } => format!("在 {} 被停下（移出本週）", name(step)),
        Status::Done => "做完了".to_string(),
        Status::Cancelled => "取消了".to_string(),
    }
}

/// 改版工作換完之後一件最後怎樣（給系統通知分組用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// 換到新版了。
    Applied,
    /// AI 判照舊做完。
    Kept,
    /// 你在核准前按〔判定有誤，退回〕留在舊版。
    KeptByYou,
    /// AI 拿不準、沒選做法，照舊版走。
    Unsure,
    /// 判完之後動過（往前走、被手動換過、換不過去），這次沒換。
    Moved,
    /// 列出時 AI 正在做，沒判；`again` 是等它停下再判一輪。
    Running { again: bool },
}

/// 系統通知裡的一件。名字都已經是給人看的（`Step::shown_name`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeItem {
    pub job: i64,
    pub title: String,
    pub ended: Ended,
    /// 舊版停在哪一格。
    pub old_cell: Option<String>,
    /// 換到新版後在哪一格（只有換過去的有）。
    pub new_cell: Option<String>,
    /// AI 的理由，或沒換的原因；拿不準而選過做法的是 `picked_words`。
    pub reason: Option<String>,
    /// 做法是編輯器裡的 AI 代選的。
    pub picked_by_editor: bool,
}

/// 讀不出來、這次跳過的一件：編號、標題、錯誤原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeSkip {
    pub job: i64,
    pub title: String,
    pub raw: String,
}

/// 組通知要的全部：表名（代號與 `Table::short_title`）、換到第幾版、AI 寫的一句改了什麼、改版工作編號、每件、跳過的。
#[derive(Debug, Clone, Copy)]
pub struct NoticeOf<'a> {
    pub table: &'a str,
    pub short: &'a str,
    pub to: i64,
    pub summary: Option<&'a str>,
    pub upgrade: i64,
    pub items: &'a [NoticeItem],
    pub skipped: &'a [NoticeSkip],
    pub looked: Looked,
}

/// 這次改版在「先看 AI 怎麼判」那關有沒有停下過、誰看的：通知照它挑哪一句。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Looked {
    /// 沒停下，判完直接換。
    No,
    /// 停下過、只有使用者自己看過：退回後 AI 重判全判得出來，沒再停就換（自己核准的不寫通知）。
    You,
    /// 停下過、編輯器裡的 AI 代按過（代核，或代退回後重判全判得出來）。
    Editor,
}

/// 拿不準的那件選了哪個做法：換版原因與通知共用這一句。
pub fn picked_words(text: &str, by_editor: bool) -> String {
    let who = if by_editor {
        "編輯器裡的 AI 替你"
    } else {
        "你"
    };
    format!("AI 拿不準，{who}選了「{text}」")
}

/// 一則系統通知：標題、一句重點、全文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub gist: String,
    pub body: String,
}

/// 改版工作換完、使用者自己沒看過時寫的那則通知（新首頁「看回報」）：沒停下就換的、編輯器裡的 AI 代看代核的，或使用者退回後 AI 重判、沒再停就換的。
///
/// 標題寫幾件換過去、幾件照舊版、幾件讀不出來；全文逐件寫換到哪、為什麼，最後一行教怎麼換回：
/// 指令寫 `foreman upgrade show <改版工作編號>`，不寫死每件的換回指令（每件一往前走修改次數就變，寫死的很快不能用）。
#[expect(
    clippy::too_many_lines,
    reason = "一則通知從標題寫到最後一行，段落的順序就是使用者讀到的順序"
)]
pub fn notice(n: &NoticeOf) -> Notice {
    let applied = n.items.iter().filter(|i| i.ended == Ended::Applied).count();
    let others = n.items.len() - applied;
    let mut parts = Vec::new();
    if applied > 0 {
        parts.push(format!("{applied} 件換過去"));
    }
    if others > 0 {
        parts.push(format!("{others} 件照舊版"));
    }
    if !n.skipped.is_empty() {
        parts.push(format!("{} 件讀不出來、跳過", n.skipped.len()));
    }
    let head = if applied > 0 {
        "換好了"
    } else {
        "看過了，沒有換的"
    };
    let title = format!(
        "步驟表「{}」第 {} 版{head}：{}",
        n.short,
        n.to,
        parts.join("、")
    );
    let said = n
        .summary
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("{}。", s.trim_end_matches('。')));
    let tail = match (n.looked, applied > 0) {
        (Looked::Editor, true) => {
            "編輯器裡的 AI 替你看過才換；換錯了，還沒做完也還沒合併的可以換回。"
        }
        (Looked::Editor, false) => "編輯器裡的 AI 替你看過，這次沒有換過去的；詳情看全文。",
        (Looked::You, true) => "你退回後 AI 重判、直接換了；換錯了，還沒做完也還沒合併的可以換回。",
        (Looked::You, false) => "你退回後 AI 重判，這次沒有換過去的；詳情看全文。",
        (Looked::No, true) => {
            "這次 AI 判完直接換、沒停下等你；換錯了，還沒做完也還沒合併的可以換回。"
        }
        (Looked::No, false) => "這次沒停下等你，也沒有換過去的；詳情看全文。",
    };
    let gist = format!("{}{tail}", said.as_deref().unwrap_or(""));

    let mut s = String::new();
    let _ = writeln!(s, "步驟表「{}」（{}）換到第 {} 版", n.short, n.table, n.to);
    if let Some(said) = &said {
        let _ = writeln!(s, "改了什麼：{said}（AI 寫）");
    }
    let how = match n.looked {
        Looked::Editor => "這次停下過，由編輯器裡的 AI 替你看過才換，換完寫這則通知。",
        Looked::You => "這次停下過，你退回後 AI 重判、都判得出來就直接換，換完寫這則通知。",
        Looked::No => "這次沒有 AI 拿不準的，判完直接換，換完寫這則通知。",
    };
    let _ = writeln!(s, "{how}");
    let reason = |i: &NoticeItem| {
        i.reason
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map_or(String::new(), |r| format!("{}。", r.trim_end_matches('。')))
    };
    let cell = |c: &Option<String>| c.as_deref().unwrap_or("（不在任何一格）").to_string();
    // 照這個順序分組；每組一個標題。
    let groups = [
        "換到新版的",
        "照舊版做完的",
        "你在核准前留在舊版的",
        "AI 拿不準、照舊版走的",
        "判完之後動過、這次沒換的",
        "列出時 AI 正在做、沒判的",
    ];
    let group_of = |e: &Ended| match e {
        Ended::Applied => 0,
        Ended::Kept => 1,
        Ended::KeptByYou => 2,
        Ended::Unsure => 3,
        Ended::Moved => 4,
        Ended::Running { .. } => 5,
    };
    for (g, name) in groups.iter().enumerate() {
        let these: Vec<&NoticeItem> = n.items.iter().filter(|i| group_of(&i.ended) == g).collect();
        if these.is_empty() {
            continue;
        }
        let _ = writeln!(s, "\n{name} {} 件", these.len());
        for i in these {
            let line = match i.ended {
                Ended::Applied => format!(
                    "舊版「{}」→ 新版「{}」。{}",
                    cell(&i.old_cell),
                    cell(&i.new_cell),
                    reason(i)
                ),
                Ended::Running { again: true } => format!(
                    "停在「{}」。等它停下再判一輪。{}",
                    cell(&i.old_cell),
                    reason(i)
                ),
                _ => format!("停在「{}」。{}", cell(&i.old_cell), reason(i)),
            };
            let _ = writeln!(s, "- #{} {}：{}", i.job, i.title, line.trim_end());
        }
    }
    if !n.skipped.is_empty() {
        let _ = writeln!(s, "\n這次沒換、讀不出來的 {} 件", n.skipped.len());
        for k in n.skipped {
            let _ = writeln!(
                s,
                "- #{} {}：存的狀態讀不回來（原文：{}）。照舊不動，修好後下次改版再判。",
                k.job, k.title, k.raw
            );
        }
    }
    if applied > 0 {
        let _ = writeln!(
            s,
            "\n換錯了要換回舊版：在終端機打 foreman upgrade show {u}（{u} 是這次改版工作的編號），\
             換過去、還沒做完也還沒合併的每件後面都印著換回那一行指令，照抄就好。",
            u = n.upgrade
        );
    }
    let kept_for_you = |i: &NoticeItem| i.ended == Ended::Kept && i.picked_by_editor;
    if n.items.iter().any(kept_for_you) {
        let _ = writeln!(
            s,
            "\n不同意留在舊版、那件也還沒做完的：一樣打 foreman upgrade show {}，照抄那件後面的指令換過去。",
            n.upgrade
        );
    }
    Notice {
        title,
        gist,
        body: s.trim_end().to_string(),
    }
}
