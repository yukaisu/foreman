//! 提示詞裡的手冊記號：認得哪一行是記號、從手冊的檔裡找出那一段、把記號換成那一段。
//!
//! 「怎樣算做好」的標準只寫在手冊（Claude Code 設定資料夾 `skills/` 底下），提示詞只留一行記號
//! `<!-- 手冊 <代號> -->`。代號是 `<手冊資料夾>/<段名>`；手冊那側用「標準開始 <代號>」「標準結束 <代號>」兩行圈起來。
//! 只看輸入算答案：手冊的檔由 `foreman` 的 `worker/handbook.rs` 在派工那一刻讀好傳進來。
//!
//! 刻意這樣：
//! - 只換一次：換進來的內容裡就算有長得像記號的行也不再換，手冊寫什麼 AI 就看到什麼。
//! - 看得出想寫記號、但寫錯的（少了代號、大寫、夾在別的字中間）回錯，不當成一般註解：
//!   放過的話 AI 會少一段標準，沒有人看得出來。

use std::fmt;

/// 一段手冊的代號，兩半都只有小寫英文、數字與 `-`（`folder` 會拿去組路徑，所以不准別的字）。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SectionId {
    folder: String,
    name: String,
}

impl SectionId {
    fn parse(text: &str) -> Option<SectionId> {
        let (folder, name) = text.split_once('/')?;
        let ok = |s: &str| !s.is_empty() && crate::table::is_name(s);
        (ok(folder) && ok(name)).then(|| SectionId {
            folder: folder.to_string(),
            name: name.to_string(),
        })
    }

    /// 在手冊的哪個資料夾。
    pub fn folder(&self) -> &str {
        &self.folder
    }
}

impl fmt::Display for SectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.folder, self.name)
    }
}

/// 寫壞的記號：第幾行（從 1 算）、那一行的字。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadMark {
    pub line: usize,
    pub text: String,
}

impl fmt::Display for BadMark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "第 {} 行的手冊記號寫錯了：「{}」。要自己一行，寫成 <!-- 手冊 review/code -->，\
             斜線兩邊只能用小寫英文、數字與 -",
            self.line, self.text
        )
    }
}

/// 這一行是不是記號：不是回 `None`，想寫但寫錯回 `Err`。
fn mark_in(line: &str) -> Option<Result<SectionId, ()>> {
    // 寫在一行中間的、`<!--` 後面沒空格的也算想寫記號。
    line.split("<!--")
        .skip(1)
        .find(|rest| rest.trim_start().starts_with("手冊"))?;
    let id = (line.trim().strip_prefix("<!-- 手冊 "))
        .and_then(|rest| rest.strip_suffix(" -->"))
        .and_then(SectionId::parse);
    Some(id.ok_or(()))
}

/// 每一行，配上它是哪一段的記號（不是記號的是 `None`）。
fn lines(text: &str) -> impl Iterator<Item = Result<(usize, &str, Option<SectionId>), BadMark>> {
    (1..).zip(text.lines()).map(|(n, line)| {
        let id = mark_in(line).transpose().map_err(|()| BadMark {
            line: n,
            text: line.trim().to_string(),
        })?;
        Ok((n, line, id))
    })
}

/// 列出 `text` 裡的記號：（第幾行, 哪一段）。
pub fn marks(text: &str) -> Result<Vec<(usize, SectionId)>, BadMark> {
    lines(text)
        .filter_map(|l| match l {
            Ok((n, _, id)) => id.map(|id| Ok((n, id))),
            Err(e) => Some(Err(e)),
        })
        .collect()
}

/// 把每個記號那一行換成 `get(代號)`，其他行不動。沒有記號就是原文。
pub fn fill(
    text: &str,
    mut get: impl FnMut(&SectionId) -> Result<String, String>,
) -> Result<String, String> {
    if marks(text).map_err(|e| e.to_string())?.is_empty() {
        return Ok(text.to_string());
    }
    let mut out = String::with_capacity(text.len());
    for l in lines(text) {
        let (_, line, id) = l.map_err(|e| e.to_string())?;
        match id {
            Some(id) => out.push_str(&get(&id)?),
            None => out.push_str(line),
        }
        out.push('\n');
    }
    if !text.ends_with('\n') {
        out.pop();
    }
    Ok(out)
}

/// 手冊裡拿不到那一段的四種原因；帶字的是檔名。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoSection {
    /// 沒有「標準開始」那一行。
    Missing,
    /// 「標準開始」出現兩次以上：不知道該用哪一段。
    Twice(Vec<String>),
    /// 有開頭，沒有「標準結束」（或還沒結束就開始了另一段）。
    Unclosed(String),
    /// 兩行中間沒有字。
    Empty(String),
}

/// `line` 是「標準開始」或「標準結束」（`word`）那一行時，回它寫的代號。
fn fence<'a>(line: &'a str, word: &str) -> Option<&'a str> {
    let rest = line.trim().strip_prefix("<!--")?.trim_start();
    let rest = rest.strip_prefix(word)?.trim_start();
    // 開始那行的代號後面接「｜給人看的名字」。`-->` 前面少一個空格也認：看起來沒寫錯，不認的話找不到錯在哪。
    let rest = rest.split("-->").next()?;
    rest.split(|c: char| c.is_whitespace() || c == '｜').next()
}

/// 在 `files`（檔名, 內容）裡找 `id` 那一段：兩行中間的字，去掉行尾空白與頭尾空行。
pub fn section(files: &[(String, String)], id: &SectionId) -> Result<String, NoSection> {
    let id = id.to_string();
    let starts: Vec<(&String, &String, usize)> = (files.iter())
        .flat_map(|(name, text)| text.lines().enumerate().map(move |l| (name, text, l)))
        .filter(|(_, _, (_, line))| fence(line, "標準開始") == Some(&id))
        .map(|(name, text, (at, _))| (name, text, at))
        .collect();
    let (name, text, at) = match starts[..] {
        [] => return Err(NoSection::Missing),
        [one] => one,
        _ => {
            let names = starts.iter().map(|(name, ..)| (*name).clone()).collect();
            return Err(NoSection::Twice(names));
        }
    };
    let mut body: Vec<&str> = Vec::new();
    for line in text.lines().skip(at + 1) {
        if fence(line, "標準結束") == Some(&id) {
            let filled = |l: &&str| !l.is_empty();
            let from = body.iter().position(filled);
            let to = body.iter().rposition(filled);
            return match (from, to) {
                (Some(from), Some(to)) => Ok(body[from..=to].join("\n")),
                _ => Err(NoSection::Empty(name.clone())),
            };
        }
        if fence(line, "標準開始").is_some() {
            break;
        }
        body.push(line.trim_end());
    }
    Err(NoSection::Unclosed(name.clone()))
}
