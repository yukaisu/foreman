//! PR 內文：控制程式量的放前面，AI 寫的放後面、標明是 AI 寫的。巡查組派工單時組好（`watch.rs`），開 PR 那一格只送出去。
//!
//! 程式量的那段：改了幾行（取回那格算的 `changed_lines`）、本機檢查最近一次（沒有寫「還沒有紀錄」）、
//! 跳過比這件工作上一次檢查多的、這件工作**每一次** AI 自己說刪掉的測試（照時間合併、同名只列一次，理由標明是 AI 寫的）。
//! 工作有對應的 GitHub 工作單時，那段最後多一行（`with_issue`，開 PR 那格送之前才查得到單的狀況）。
//! 分隔線之後是 AI 交的 PR 說明原文；AI 就算寫了一段長得像程式量那段的字，也在分隔線後、「AI 寫的說明」底下。
//!
//! AI 寫的字（說明與刪測試的理由、名字）裡，GitHub 會當成通知人（`@名字`）或關 issue（九種關鍵字接 `#數字`、
//! `GH-數字`、`owner/repo#數字`、issue 網址）的寫法，包成程式碼字：AI 說的不當真，不讓它替你通知人、關 issue。

use std::ops::Range;

/// GitHub 認的關 issue 關鍵字（不分大小寫）。一份，測試逐個用。
pub const CLOSING_WORDS: &[&str] = &[
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];

/// 程式量的那段與 AI 寫的說明之間的分隔：送出前的關口（`outbound`）照它分兩段，前段 AI 改不了、後段改得掉。
pub const SEPARATOR: &str = "\n---\n\nAI 寫的說明：\n\n";

/// 本機那次檢查留了關給 GitHub 時多寫的一行（網頁 `web/js/text.js` 的 `LEFT_LINE` 同一句）。
pub const LEFT_LINE: &str = "本機僅檢查格式與語法；測試於 GitHub 執行";

/// AI 沒交說明時分隔線後面寫的。
pub const NO_TEXT: &str = "AI 沒交 PR 說明";

/// 組內文要的東西（`store/read.rs` 讀資料檔填）。
pub use crate::store::read::{PrBodyFacts as BodyFacts, PrCheckRow as CheckRow};

pub fn compose(f: &BodyFacts) -> String {
    let mut out = String::from("以下由 foreman 量的：\n");
    match f.changed_lines {
        Some(n) => out.push_str(&format!("- 改了 {n} 行\n")),
        None => out.push_str("- 改了幾行：還沒有紀錄\n"),
    }
    match f.checks.last() {
        None => out.push_str("- 本機檢查：還沒有紀錄\n"),
        Some(c) => {
            let red = i64::try_from(c.red.len()).unwrap_or(i64::MAX);
            let skipped = i64::try_from(c.skipped.len()).unwrap_or(i64::MAX);
            out.push_str(&format!(
                "- 本機檢查：共 {} 個，過 {}、跳過 {skipped}、沒過 {red}\n",
                c.total,
                (c.total - red - skipped).max(0)
            ));
            if !c.left.is_empty() {
                out.push_str(&format!("- {LEFT_LINE}（{}）\n", c.left.join("、")));
            }
            // 共 0 個的是腳本沒交出結果，跳過 0 個不是真的：拿它比會誤報「比上一次多」（`store/snap.rs` 的 `checks_sql` 同一種比法）。
            if let Some(before) = f.checks.iter().rev().skip(1).find(|b| b.total > 0) {
                let more: Vec<String> = (c.skipped.iter())
                    .filter(|s| !before.skipped.contains(s))
                    .map(|s| quote(s))
                    .collect();
                if !more.is_empty() {
                    out.push_str(&format!(
                        "- 跳過比這件工作上一次檢查多：{}（上一次 {} 個）\n",
                        more.join("、"),
                        before.skipped.len()
                    ));
                }
            }
        }
    }
    let mut seen: Vec<&str> = Vec::new();
    let mut deleted = Vec::new();
    for (test, why) in &f.deleted {
        if !seen.contains(&test.as_str()) {
            seen.push(test);
            deleted.push(format!("{}：{}", quote(test), quote(why)));
        }
    }
    if !deleted.is_empty() {
        out.push_str(&format!(
            "- AI 自己說刪掉的測試（理由是 AI 寫的）：{}\n",
            deleted.join("；")
        ));
    }
    out.push_str(SEPARATOR);
    match f.ai_text.as_deref().map(str::trim) {
        Some(t) if !t.is_empty() => out.push_str(&quote(t)),
        _ => out.push_str(NO_TEXT),
    }
    out.push('\n');
    out
}

/// 把工作單那一行（`issue::line`）接在程式量的那段最後、分隔線前面。
pub fn with_issue(body: &str, line: &str) -> String {
    let at = body.find(SEPARATOR).unwrap_or(body.len());
    format!("{}{line}{}", &body[..at], &body[at..])
}

/// AI 寫的字裡，會通知人與關 issue 的寫法包成程式碼字（見檔頭）。已經在程式碼字裡的不動。
/// 程式碼字照 GitHub（CommonMark）的認法：一串 k 個反引號要等到後面另一串剛好 k 個才算開始，
/// 前面有反斜線的那個反引號是普通的字；找不到成對的就是普通的字，後面照樣要包。
/// 比 GitHub 嚴一點：只認同一行裡成對的。GitHub 的程式碼字可以跨行，但清單、標題、引用、空行又會把它切斷，
/// 認錯成程式碼字的代價是關 issue 的字沒包到、真的會關掉，認錯成普通的字只是多包一層、畫面難看一點，所以寧可多包。
/// 包的時候用比整段文字裡最長那串還多一個的反引號，才不會跟文字裡落單的反引號配成一對；
/// 緊貼著文字裡的反引號時中間空一格，免得連成一串。
pub fn quote(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let fence = "`".repeat(longest_ticks(&chars) + 1);
    let mut out = String::new();
    let mut i = 0;
    // 在程式碼字裡時是開頭那串的反引號數。
    let mut open: Option<usize> = None;
    while i < chars.len() {
        let c = chars[i];
        // 反斜線跳脫下一個字：反斜線接反引號，那個反引號是普通的字；兩個反斜線是一個普通的反斜線，後面的反引號照常算。
        if open.is_none() && c == '\\' && matches!(chars.get(i + 1), Some('`' | '\\')) {
            out.push(c);
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c == '`' {
            let k = ticks(&chars, i);
            match open {
                Some(n) if n == k => open = None,
                Some(_) => {}
                None if closes_later(&chars, i + k, k) => open = Some(k),
                None => {}
            }
            out.extend(&chars[i..i + k]);
            i += k;
            continue;
        }
        if c == '\n' || c == '\r' {
            // 只認同一行裡成對的（`closes_later` 已經不讓它跨行開，這裡保險）；舊式換行（單獨的 `\r`）也算換行。
            open = None;
        }
        if open.is_none()
            // 前一段剛包起來的，後面緊接的 `@名字` 本來不算，隔了反引號就算了（`@vue/core@latest`）。
            && (starts_word(&chars, i) || out.ends_with('`'))
            && let Some(n) = mention(&chars, i).or_else(|| closing(&chars, i).map(|(at, t)| at + t.len - i))
        {
            let piece: String = chars[i..i + n].iter().collect();
            // 緊貼著反斜線時，反引號會變成普通的字、包了等於沒包。
            if out.ends_with(['`', '\\']) {
                out.push(' ');
            }
            out.push_str(&fence);
            out.push_str(&piece);
            out.push_str(&fence);
            if chars.get(i + n) == Some(&'`') {
                out.push(' ');
            }
            i += n;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// 整串放進程式碼字：外面來的名字（關名、路徑）在裡面不會通知人、關 issue，也不會變成別的格式或多出一行。
pub(super) fn code(text: &str) -> String {
    let chars: Vec<char> = (text.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let fence = "`".repeat(longest_ticks(&chars) + 1);
    // 內容有反引號時兩邊空一格，才不會跟外面那圈連成一串。
    let gap = if fence.len() > 1 { " " } else { "" };
    let text: String = chars.into_iter().collect();
    format!("{fence}{gap}{text}{gap}{fence}")
}

/// 從 `i` 起連著幾個反引號。
fn ticks(chars: &[char], i: usize) -> usize {
    chars[i..].iter().take_while(|c| **c == '`').count()
}

/// 整段文字裡最長那串反引號有幾個。
fn longest_ticks(chars: &[char]) -> usize {
    let mut most = 0;
    let mut i = 0;
    while i < chars.len() {
        let k = ticks(chars, i);
        most = most.max(k);
        i += k.max(1);
    }
    most
}

/// `from` 之後、同一行裡有沒有剛好 `k` 個連著的反引號（多一個少一個都不算成對；碰到換行就停）。
fn closes_later(chars: &[char], from: usize, k: usize) -> bool {
    let mut j = from;
    while j < chars.len() {
        if chars[j] == '`' {
            let n = ticks(chars, j);
            if n == k {
                return true;
            }
            j += n;
        } else if chars[j] == '\n' || chars[j] == '\r' {
            return false;
        } else {
            j += 1;
        }
    }
    false
}

/// `i` 是一個字的開頭（前面不是英數字）。前面是 `_` 也算：斜體 `_Closes #12_` GitHub 照樣關單（查過公開的 PR）。
fn starts_word(chars: &[char], i: usize) -> bool {
    i == 0 || !chars[i - 1].is_ascii_alphanumeric()
}

/// `@名字`（GitHub 帳號：英數字與 `-`，也可帶 `/團隊`）有幾個字；不是回 `None`。
fn mention(chars: &[char], i: usize) -> Option<usize> {
    if chars[i] != '@' {
        return None;
    }
    let name = |from: usize| {
        chars[from..]
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || **c == '-' || **c == '_')
            .count()
    };
    let n = name(i + 1);
    if n == 0 {
        return None;
    }
    let mut end = i + 1 + n;
    if chars.get(end) == Some(&'/') {
        let m = name(end + 1);
        if m > 0 {
            end += 1 + m;
        }
    }
    Some(end - i)
}

/// 文字裡每一處會關 issue 的寫法：（整段，後面接的那個目標，目標從第幾個字開始），例如（`Fix #12`，`#12`，4）。
/// 給工作標題用：它會變成提交訊息，GitHub 看提交訊息時略不略過程式碼字沒有證實，所以反引號裡的也算。
pub(super) fn closings(text: &str) -> Vec<(String, String, usize)> {
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len())
        .filter(|i| starts_word(&chars, *i))
        // `hot_fix #12` 是一個名字；斜體的 `_` 前面不會緊貼英數字。
        .filter(|i| {
            let before = (chars[..*i].iter().rev()).find(|c| **c != '_');
            *i == 0 || chars[i - 1] != '_' || !before.is_some_and(char::is_ascii_alphanumeric)
        })
        .filter_map(|i| closing(&chars, i).map(|(at, t)| (i, at, t)))
        // 數字後面緊接英數字的是別的東西（`#1a73e8` 是顏色）：這裡會擋下人寫的標題，不能像 `quote` 那樣寧可多認。
        .filter(|(_, at, t)| {
            !(chars.get(at + t.number.end)).is_some_and(char::is_ascii_alphanumeric)
        })
        .map(|(i, at, t)| {
            let piece = |r: Range<usize>| chars[r].iter().collect();
            (
                piece(i..at + t.len),
                piece(at + t.number.start..at + t.number.end),
                at,
            )
        })
        .collect()
}

/// 關鍵字（可帶冒號）＋空白＋（`#數字`、`GH-數字`、`owner/repo#數字`、issue 網址）：
/// 回目標從第幾個字開始、目標；不是回 `None`。
fn closing(chars: &[char], i: usize) -> Option<(usize, Target)> {
    let word: String = chars[i..]
        .iter()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    if !CLOSING_WORDS.contains(&word.to_ascii_lowercase().as_str()) {
        return None;
    }
    let blanks = |from: usize| {
        (chars[from..].iter())
            .take_while(|c| c.is_whitespace() && !matches!(c, '\n' | '\r'))
            .count()
    };
    let mut j = i + word.chars().count();
    // 冒號前面可以有空白：`Closes : #12` GitHub 照樣關單（查過公開的 PR）。
    let before = j + blanks(j);
    let colon = chars.get(before) == Some(&':');
    if colon {
        j = before + 1;
    }
    let spaces = blanks(j);
    if spaces == 0 && !colon && !matches!(chars.get(j), Some('#' | '[')) {
        return None;
    }
    j += spaces;
    target(&chars[j..]).map(|t| (j, t))
}

/// 關鍵字後面接的目標，位置都從目標的開頭算。
struct Target {
    /// 整個目標有幾個字；是連結時到右括號為止。
    len: usize,
    /// 單號那一段（`#12`、`GH-12`、網址）。
    number: Range<usize>,
}

/// 關鍵字後面接的目標：單號，或用中括號包著的。連結看網址：`[文件](工作單網址)` GitHub 照樣關單，中括號裡寫什麼都一樣
/// （查過公開的 PR）；網址不是工作單的，看中括號裡是不是單號開頭。
fn target(rest: &[char]) -> Option<Target> {
    if rest.first() != Some(&'[') {
        return number(rest).map(|n| Target {
            len: n,
            number: 0..n,
        });
    }
    let line = (rest.iter().position(|c| matches!(c, '\n' | '\r'))).unwrap_or(rest.len());
    let line = &rest[..line];
    // 對應的右中括號：裡面可以再有成對的。
    let mut depth = 0_usize;
    let close = line.iter().position(|c| {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        depth == 0
    });
    let url = close
        .map(|c| c + 2)
        .filter(|u| line.get(u - 1) == Some(&'('));
    let end = url.and_then(|u| Some(u + line[u..].iter().position(|c| *c == ')')?));
    if let (Some(u), Some(end)) = (url, end)
        && let Some(n) = number(&line[u..end])
    {
        return Some(Target {
            len: end + 1,
            number: u..u + n,
        });
    }
    // 只跳過開頭連著的 `[`，一次數完：不遞迴，AI 寫幾千個也不會當掉。
    let from = line.iter().take_while(|c| **c == '[').count();
    let n = number(&line[from..])?;
    Some(Target {
        len: end.or(close).map_or(from + n, |e| e + 1),
        number: from..from + n,
    })
}

/// 開頭是單號時有幾個字：`#數字`、`GH-數字`（不分大小寫）、`owner/repo#數字`、`https://github.com/o/r/issues/數字`（或 `/pull/`）。
/// 只取到數字為止，後面接的標點（`.` `;` `!` `?` `:` 這類）不算進去，GitHub 也是這樣認的。不是回 `None`。
fn number(rest: &[char]) -> Option<usize> {
    let digits = |from: usize| {
        rest[from.min(rest.len())..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    if rest.first() == Some(&'#') {
        let d = digits(1);
        return (d > 0).then_some(1 + d);
    }
    if let [g, h, '-', ..] = rest
        && g.eq_ignore_ascii_case(&'g')
        && h.eq_ignore_ascii_case(&'h')
    {
        let d = digits(3);
        if d > 0 {
            return Some(3 + d);
        }
    }
    let starts = |url: &str| rest.iter().take(url.len()).copied().eq(url.chars());
    if starts("https://github.com/") || starts("http://github.com/") {
        let n = rest
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':'))
            .count();
        let mut k = n;
        while k > 0 && !rest[k - 1].is_ascii_digit() {
            k -= 1;
        }
        let t: String = rest[..k].iter().collect();
        let last = t.rsplit('/').next().unwrap_or("");
        let ok = !last.is_empty()
            && last.chars().all(|c| c.is_ascii_digit())
            && (t.contains("/issues/") || t.contains("/pull/"));
        return ok.then_some(k);
    }
    let r = rest
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
        .count();
    let repo: String = rest[..r].iter().collect();
    if rest.get(r) != Some(&'#') || !repo.contains('/') {
        return None;
    }
    let d = digits(r + 1);
    (d > 0).then_some(r + 1 + d)
}
