//! `check-words`：查前面的格子交的文字與短句有沒有用了沒人看得懂的詞（黑話），有就算不過，原因點名每一句。
//! 不碰外面，重做無妨，不查流水帳。
//!
//! 詞表是步驟表 `script` 指的檔，跟著表凍結：「# 選詞開始 黑話詞」與「# 選詞結束 黑話詞」之間一行一個詞。
//! 逐字比對，寫成「白話（詞）」也算用了（題目有寫明）。不查的：
//! - ``` 區塊與反引號包住的：那是程式或指令原文。
//! - 有一行剛好是「# 實作細節」時，它下面的：那一半寫給動手的人看。
//! - 這件工作的標題、目標、說明、鎖住的完成條件裡出現過的詞：使用者自己用的、核准過的詞他看得懂。
//!
//! 查過了順便算要不要先畫示意圖（`needs_mockup`，表的 `sets` 有列才交）：這一格是寫「要改什麼」與〔開始〕中間唯一的程式格子，
//! AI 不能直接設資料。只有剛好答「不用」是不畫；漏答、答別的都畫：多停一次是小事，沒給你看就改了版面才麻煩。
//!
//! 詞表讀不懂算「沒做完」、停下等你，不當成外面出錯（那樣會每一輪重試，重讀還是同一份凍結的檔）。

use super::{Done, Turn};
use crate::engine::outside::Outside;
use crate::store::said::Said;
use foreman_core::decide::Event;
use foreman_core::said::{LOOK_FIRST_NO, MOCKUP_FIRST, label};
use foreman_core::table::Value;

/// 交回的資料名（步驟表 `sets` 要列）：要不要先畫示意圖。
pub const NEEDS_MOCKUP: &str = "needs_mockup";

const BEGIN: &str = "# 選詞開始 黑話詞";
const END: &str = "# 選詞結束 黑話詞";
/// 從這一行起寫給動手的人看，不查。寫計畫、審計畫兩份題目也靠這行分上下半，測試拿它比。
pub const DETAIL: &str = "# 實作細節";
/// 原因裡一句最多幾個字、最多列幾句：原因會原樣放進退回的題目、也給人看，一份滿是黑話的長計畫不能把它撐到幾千字。
/// AI 照前幾句改完，下一輪還有的會再列出來，所以截掉的不會漏掉。看到 AI 因為句子被截短而改錯地方時再放寬。
const SENTENCE_CHARS: usize = 60;
const MAX_SENTENCES: usize = 20;

pub fn run(_outside: &mut dyn Outside, turn: &Turn) -> Result<Done, String> {
    let run = turn.run;
    let words = match turn.script {
        Some(s) => words_in(s.text).map_err(|why| format!("詞表 {} {why}", s.path)),
        None => Err("這一格沒有寫詞表".to_string()),
    };
    let words = match words {
        Ok(words) => words,
        Err(reason) => return Ok(Event::Broken { run, reason }.into()),
    };
    let mut hits = Vec::new();
    // 每次執行各自過不過、有命中的是哪幾種文字（原因只寫這幾種）。
    let mut runs = Vec::new();
    let mut dirty: Vec<&str> = Vec::new();
    for gave in turn.gave {
        let before = hits.len();
        for (_, body) in &gave.texts {
            let body = plain(body);
            hits.extend(find(&body, &words, turn.own).map(|(s, w)| said(None, &s, &w)));
        }
        for (name, value) in &gave.lines {
            for text in strings(value) {
                let text = plain(text);
                let found = find(&text, &words, turn.own);
                hits.extend(found.map(|(s, w)| said(Some(label(name)), &s, &w)));
            }
        }
        let clean = hits.len() == before;
        if !clean {
            // 短句跟著它那份文字交，命中短句也算那份要重寫。
            for (kind, _) in &gave.texts {
                if !dirty.contains(&label(kind)) {
                    dirty.push(label(kind));
                }
            }
        }
        runs.push((gave.run, clean));
    }
    let event = if hits.is_empty() {
        turn.passed_setting(NEEDS_MOCKUP, Value::Bool(needs_mockup(turn)))
    } else {
        let reason = reason(&dirty, &hits);
        Event::Failed { run, reason }
    };
    Ok(Done {
        event,
        said: Some(Said::Words { runs }),
    })
}

/// 交的短句裡沒有剛好答「不用」就是要畫。
fn needs_mockup(turn: &Turn) -> bool {
    let mut said = (turn.gave.iter().flat_map(|g| &g.lines)).filter(|(n, _)| n == MOCKUP_FIRST);
    !said.any(|(_, v)| v.as_str().is_some_and(|s| s.trim() == LOOK_FIRST_NO))
}

/// 詞表檔裡的詞。題目列「不能用的詞」也讀這一份（`worker/watch.rs`）。詞可以帶引號、逗號、開頭的 `- `。
pub fn words_in(text: &str) -> Result<Vec<String>, String> {
    let mut lines = text.lines().map(str::trim);
    if !lines.any(|l| l == BEGIN) {
        return Err(format!("少了「{BEGIN}」那一行"));
    }
    let mut words = Vec::new();
    for line in lines {
        if line == END {
            return if words.is_empty() {
                Err("裡面一個詞都沒有".to_string())
            } else {
                Ok(words)
            };
        }
        let word = line.strip_prefix("- ").unwrap_or(line);
        let word = word.trim_matches(|c: char| c.is_whitespace() || "\"',".contains(c));
        if !word.is_empty() && !word.starts_with('#') {
            words.push(word.to_string());
        }
    }
    Err(format!("少了「{END}」那一行"))
}

/// 拿掉程式碼與「# 實作細節」以下的。沒有收尾的 ``` 當一般的字：不然漏寫收尾，後面整份都不查。
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text.lines();
    while let Some(line) = rest.next() {
        if line.trim_end() == DETAIL {
            break;
        }
        let fence = |l: &str| l.trim_start().starts_with("```");
        // 「```x```」寫在同一行的不是區塊，交給下面拿掉反引號那段。
        if fence(line) && line.matches("```").count() == 1 {
            let mut after = rest.clone();
            if after.any(fence) {
                rest = after;
                continue;
            }
        }
        let parts: Vec<&str> = line.split('`').collect();
        for (i, part) in parts.iter().enumerate() {
            // 單數段在一對反引號裡；落單的最後一個反引號後面照查。
            if i % 2 == 0 || i + 1 == parts.len() {
                out.push_str(part);
            } else {
                out.push(' ');
            }
        }
        out.push('\n');
    }
    out
}

/// 用了詞表上的詞的每一句：（句子, 用了哪幾個）。
fn find<'a>(
    text: &'a str,
    words: &'a [String],
    own: &'a str,
) -> impl Iterator<Item = (String, Vec<&'a str>)> + 'a {
    text.split(['。', '！', '？', '!', '?', '\n'])
        .filter_map(move |sentence| {
            let used: Vec<&str> = (words.iter().map(String::as_str))
                .filter(|w| sentence.contains(w) && !own.contains(w))
                .collect();
            let sentence = sentence.trim_start_matches(|c: char| " \t#>*-".contains(c));
            (!used.is_empty()).then(|| (sentence.trim().to_string(), used))
        })
}

/// 一句短句裡的字：字串、字串陣列；刪掉的測試只查理由，測試名是程式裡的名字。
fn strings(value: &serde_json::Value) -> Vec<&str> {
    match value {
        serde_json::Value::String(s) => vec![s],
        serde_json::Value::Array(list) => list.iter().flat_map(strings).collect(),
        serde_json::Value::Object(o) => o.get("why").map(strings).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// 「「重跑也冪等」用了「冪等」」；短句前面多寫是哪一句。
fn said(line: Option<&str>, sentence: &str, used: &[&str]) -> String {
    let mut short: String = sentence.chars().take(SENTENCE_CHARS).collect();
    if sentence.chars().count() > SENTENCE_CHARS {
        short.push('…');
    }
    let which = line.map_or(String::new(), |l| format!("{l}那句"));
    let used: String = used.iter().map(|w| format!("「{w}」")).collect();
    format!("{which}「{short}」用了{used}")
}

/// `kinds`：有命中的那幾次執行交的文字種類；只交短句、沒交全文時是空的。
fn reason(kinds: &[&str], hits: &[String]) -> String {
    let what = if kinds.is_empty() {
        "交的短句".to_string()
    } else {
        kinds.join("、")
    };
    let mut text = format!(
        "{what}有 {} 句用了沒人看得懂的詞，換成平常的講法再交：",
        hits.len()
    );
    for hit in hits.iter().take(MAX_SENTENCES) {
        text.push_str(&format!("\n- {hit}"));
    }
    if hits.len() > MAX_SENTENCES {
        let more = hits.len() - MAX_SENTENCES;
        text.push_str(&format!("\n- 另外還有 {more} 句"));
    }
    text
}
