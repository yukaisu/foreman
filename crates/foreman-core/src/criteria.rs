//! 完成條件：一件工作「怎樣算做完」的那幾句話。
//!
//! 步驟表標了 `gives_criteria` 的格子（例如寫計畫）交出來，標了 `locks_criteria` 的關卡在核准（或被條件跳過）時
//! 鎖成第 1 版。之後要換只有兩條路，都要人來：人附理由改，或計畫重寫後交了不同的一份、人在那一關再核准一次
//! （版本加一，舊版全文留在歷史）；標了 `checks_criteria` 的格子
//! （例如審查）要逐條回答達到、沒達到或看不出來。走法在 `decide`，這裡只放型別與「一條條件長怎樣才收」。
//!
//! 刻意這樣，改之前先讀：
//! - 條件存在工作本身（`Job.criteria`），不另開資料表：不用資料檔升級檔。代價是舊版程式讀不懂有條件的工作。
//! - 比對 AI 抄的原文只放過每條頭尾的空白（`BLANK`），中間差一個字、一個標點都算不同。
//!   全形、半形標點不當成一樣：要放寬先在真的 Claude Code 上看到它改標點，再改 `same` 這一處。

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// 算「空白」的字：一般空白、跳格、換行、全形空白。資料檔那層「不是空白的一段字」用的也是這一份。
pub const BLANK: &[char] = &[' ', '\t', '\n', '\u{b}', '\u{c}', '\r', '\u{3000}'];
/// 一次最多幾條。條件是給人與 AI 對照的清單，超過 20 條通常是把做法也寫進來了。
/// 什麼時候放開：常看到計畫那格交滿 20 條、而且每條都是該對照的結果（不是做法）時。
pub const MAX_ITEMS: usize = 20;
/// 每條最多幾個字（照字數算，不是位元組；頭尾空白不算）。一條條件是一句看得出達到沒有的話，
/// 500 字已經是一整段；再長多半是把說明塞進條件，逐條判時 AI 抄原文也容易抄錯。
/// 什麼時候放開：常看到正常的條件被這條擋下時。
pub const MAX_CHARS: usize = 500;

/// 一件工作的完成條件。舊資料沒有這一欄，讀時給空的、空的不寫出來。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Criteria {
    /// 鎖住的那一版；還沒鎖是 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<Locked>,
    /// 交條件的格子最近一次交的；鎖的時候拿這份鎖。鎖之後再交的，走回鎖條件的關卡、人核准了才換上；
    /// 跟鎖住的一樣就不留。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Locked {
    /// 從 1 算，人每改一次、或再核准換一份就加一。
    pub version: u32,
    pub items: Vec<String>,
}

impl Criteria {
    pub fn is_empty(&self) -> bool {
        self.locked.is_none() && self.draft.is_none()
    }
}

/// AI 那一格交結果時多帶的兩樣（工人只轉派工單要求的那幾樣進來）。程式格子一律是空的。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// 交條件的格子交的完成條件。
    pub criteria: Option<Vec<String>>,
    /// 檢查格逐條的結果。
    pub judged: Option<Judged>,
}

impl Report {
    pub fn is_empty(&self) -> bool {
        self.criteria.is_none() && self.judged.is_none()
    }
}

/// 逐條結果：照第幾版條件判的、每條一筆（順序同條件）。引用的原文對不對工人已經比過，這裡不帶。
/// 存在那次執行交回的東西裡，也放進等檢查那格的派工單與結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judged {
    pub version: u32,
    pub checks: Vec<Check>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub verdict: Verdict,
    pub evidence: String,
    /// 只差「檢查有沒有過」，由程式去查（`decide` 的 `judge`）。程式查到過、改成達到之後留著不清：
    /// 合併那格退回等檢查時照新的那一版再問一次，寫交接時也靠它認出哪幾條是程式查的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_checks: Option<ByChecks>,
}

/// 審的 AI 替「只差檢查有沒有過」那條交代的：其餘部分的證據、條件點名的指令是哪個檢查跑到的。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByChecks {
    pub rest: String,
    #[serde(default)]
    pub runs: Vec<NamedRun>,
}

impl ByChecks {
    /// 接在證據後面的那段：其餘部分、點名的指令是哪個檢查跑到的。等的時候與查到過之後都接這一段，使用者前後對得起來。
    pub fn say(&self) -> String {
        let mut text = format!("其餘部分：{}。", tidy(&self.rest));
        if !self.runs.is_empty() {
            let runs: Vec<String> = (self.runs.iter())
                .map(|r| {
                    let place = match r.place {
                        RunPlace::Github => "GitHub",
                        RunPlace::Local => "這台電腦",
                    };
                    let command = r.command.trim_matches(BLANK).trim_matches('`');
                    format!("`{command}`（{place}，{}）", tidy(&r.at))
                })
                .collect();
            text.push_str(&format!("由檢查跑到的指令：{}。", runs.join("、")));
        }
        text
    }
}

/// 去掉頭尾空白與結尾的句號：後面會自己接一個。
fn tidy(text: &str) -> &str {
    text.trim_matches(BLANK).trim_end_matches('。')
}

/// 條件點名的一個指令，與哪個檢查的哪個檔哪一行跑到它。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedRun {
    pub command: String,
    pub place: RunPlace,
    pub at: String,
}

/// 指令在哪裡跑：GitHub 的自動檢查，或這台電腦的整套檢查。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunPlace {
    Github,
    Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// 達到。
    Met,
    /// 沒達到。
    NotMet,
    /// 看不出來。
    CantTell,
}

impl Verdict {
    /// AI 交結果時寫的字（`met`、`not_met`、`cant_tell`）。
    pub fn parse(s: &str) -> Option<Verdict> {
        match s {
            "met" => Some(Verdict::Met),
            "not_met" => Some(Verdict::NotMet),
            "cant_tell" => Some(Verdict::CantTell),
            _ => None,
        }
    }
}

/// 一份條件收不收：至少一條、最多 `MAX_ITEMS` 條、每條不是只有空白、不含換行、最多 `MAX_CHARS` 字。
/// 不准換行：人改條件的檔是一行一條，含換行的條件寫不回去、印出來也分不出是幾條。
/// 不收時回給人看的原因。AI 交的、人改的都走這裡。
pub fn problem(items: &[String]) -> Option<String> {
    if items.is_empty() {
        return Some("完成條件為空，請至少輸入一項".to_string());
    }
    if items.len() > MAX_ITEMS {
        return Some(format!(
            "完成條件有 {} 項，最多 {MAX_ITEMS} 項",
            items.len()
        ));
    }
    for (k, item) in items.iter().enumerate() {
        let item = item.trim_matches(BLANK);
        if item.is_empty() {
            return Some(format!("第 {} 項完成條件為空白", k + 1));
        }
        if item.contains(['\n', '\r']) {
            return Some(format!("第 {} 項完成條件含有換行，每項須為單行", k + 1));
        }
        let n = item.chars().count();
        if n > MAX_CHARS {
            return Some(format!(
                "第 {} 項完成條件有 {n} 個字，最多 {MAX_CHARS} 個字",
                k + 1
            ));
        }
    }
    None
}

/// 一條條件裡像 git 提交編號的字：連在一起的 7～40 個小寫十六進位字，字母與數字都有。
/// 只有數字的（日期、行數）不算，所以全是數字的編號（7 個字的約 4%）會漏；顏色碼、uuid 的一段會誤抓。
/// 漏了有審計畫那格的提示詞再看一次，誤抓只多請 AI 交一次（`foreman` 的 `worker/run.rs`），兩邊都不會停下工作。
pub fn commit_ids(item: &str) -> Vec<&str> {
    item.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| (7..=40).contains(&w.len()))
        .filter(|w| w.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .filter(|w| {
            w.bytes().any(|b| b.is_ascii_digit()) && w.bytes().any(|b| b.is_ascii_lowercase())
        })
        .collect()
}

/// 兩份條件算不算同一份：每條的字一樣就算，不看順序、同一條寫兩次當一次。
/// 換順序也算變的話，AI 重寫計畫時隨手一排，人就要多看一次。
pub fn same_items(a: &[String], b: &[String]) -> bool {
    let set = |x: &[String]| x.iter().cloned().collect::<BTreeSet<String>>();
    set(a) == set(b)
}

/// AI 抄的跟原文算不算一樣：只放過頭尾的空白。
pub fn same(original: &str, quoted: &str) -> bool {
    original.trim_matches(BLANK) == quoted.trim_matches(BLANK)
}
