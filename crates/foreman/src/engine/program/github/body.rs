//! PR 內文：控制程式量的放前面，AI 寫的放後面、標明是 AI 寫的。巡查組派工單時組好（`watch.rs`），開 PR 那一格只送出去。
//!
//! 程式量的那段：改了幾行（取回那格算的 `changed_lines`）、本機檢查最近一次（沒有寫「還沒有紀錄」）、
//! 跳過比這件工作上一次檢查多的、這件工作**每一次** AI 自己說刪掉的測試（照時間合併、同名只列一次，理由標明是 AI 寫的）。
//! 分隔線之後是 AI 交的 PR 說明原文；AI 就算寫了一段長得像程式量那段的字，也在分隔線後、「AI 寫的說明」底下。
//!
//! AI 寫的字（說明與刪測試的理由、名字）裡，GitHub 會當成通知人（`@名字`）或關 issue（九種關鍵字接 `#數字`、
//! `owner/repo#數字`、issue 網址）的寫法，包成程式碼字：AI 說的不當真，不讓它替你通知人、關 issue。

/// GitHub 認的關 issue 關鍵字（不分大小寫）。一份，測試逐個用。
pub const CLOSING_WORDS: &[&str] = &[
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];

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
            if let Some(before) = f.checks.iter().rev().nth(1) {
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
    out.push_str("\n---\n\nAI 寫的說明：\n\n");
    match f.ai_text.as_deref().map(str::trim) {
        Some(t) if !t.is_empty() => out.push_str(&quote(t)),
        _ => out.push_str("AI 沒交 PR 說明"),
    }
    out.push('\n');
    out
}

/// AI 寫的字裡，會通知人與關 issue 的寫法包成程式碼字（見檔頭）。已經在程式碼字裡的不動。
pub fn quote(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut in_code = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            in_code = !in_code;
            out.push(c);
            i += 1;
            continue;
        }
        if !in_code
            && starts_word(&chars, i)
            && let Some(n) = mention(&chars, i).or_else(|| closing(&chars, i))
        {
            let piece: String = chars[i..i + n].iter().collect();
            out.push('`');
            out.push_str(&piece);
            out.push('`');
            i += n;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// `i` 是一個字的開頭（前面不是英數字、`_`、`` ` ``）。
fn starts_word(chars: &[char], i: usize) -> bool {
    i == 0 || !(chars[i - 1].is_ascii_alphanumeric() || matches!(chars[i - 1], '_' | '`'))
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

/// 關鍵字（可帶冒號）＋空白＋（`#數字`、`owner/repo#數字`、issue 網址）有幾個字；不是回 `None`。
fn closing(chars: &[char], i: usize) -> Option<usize> {
    let word: String = chars[i..]
        .iter()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    if !CLOSING_WORDS.contains(&word.to_ascii_lowercase().as_str()) {
        return None;
    }
    let mut j = i + word.chars().count();
    if chars.get(j) == Some(&':') {
        j += 1;
    }
    let spaces = chars[j..]
        .iter()
        .take_while(|c| **c == ' ' || **c == '\t')
        .count();
    if spaces == 0 && chars.get(j) != Some(&'#') {
        return None;
    }
    j += spaces;
    let target = chars[j..]
        .iter()
        .take_while(|c| !c.is_whitespace() && !matches!(c, ',' | '，' | '、' | '。' | ')' | '）'))
        .count();
    let t: String = chars[j..j + target].iter().collect();
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let is_ref = match t.split_once('#') {
        Some(("", n)) => digits(n),
        Some((repo, n)) => digits(n) && repo.contains('/'),
        None => {
            t.starts_with("https://github.com/")
                && t.rsplit('/').next().is_some_and(digits)
                && (t.contains("/issues/") || t.contains("/pull/"))
        }
    };
    is_ref.then_some(j + target - i)
}
