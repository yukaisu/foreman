//! PR 標題照專案的格式：規則只有這一份，給 AI 的題目（`worker/parts.rs`）、收回改動（`workspace/collect.rs`）、開 PR（`open_pr.rs`）共用。
//!
//! 標題由做事的 AI 寫在 PR 說明第一行（`標題：…`），程式取走那一行（`take`）再查（`trouble`）。程式不替工作標題加前綴：
//! 判不出這次是修東西還是加功能，硬加會加錯。
//!
//! 為什麼收回改動與開 PR 各查一次：收回改動時還沒跑測試，AI 只要重寫說明；開 PR 那次是送出去前的最後一道，
//! 擋不經過收回改動那格的（步驟表不一樣、格式在那之後才登記）。拿掉任一處，`tests/pr_title.rs` 各有一支會紅。
//!
//! 標題合併後是主分支的提交標題，GitHub 會照著關 issue、通知人，所以標題裡不准有單號、網址、`@名字`（單號由程式寫進內文）。

use super::{body, issue};
use crate::cmd_job::text::plain;
use serde::{Deserialize, Serialize};

/// 現在唯一的一種格式：`type(範圍): 描述`（業界叫 Conventional Commits）。登記時寫的字，也是資料檔存的字。
pub const CONVENTIONAL: &str = "conventional";

/// 准的 type。
pub const TYPES: [&str; 11] = [
    "feat", "fix", "docs", "style", "refactor", "perf", "test", "build", "ci", "chore", "revert",
];

/// 標題最多幾個字。100：GitHub 的提交列表超過會折起來；人自己寫的偶爾到這麼長，再短會擋到正常的句子。
/// 專案自己的格式檢查更嚴、合法的標題常被那邊擋時，再改成登記時給。
pub const MAX: usize = 100;

/// AI 寫標題那一行的開頭：全形、半形冒號都認。
const LABELS: [&str; 2] = ["標題：", "標題:"];

/// 認不認得這個格式名（登記時查）。
pub fn known(rule: &str) -> bool {
    rule == CONVENTIONAL
}

/// 格式名給人看的寫法。
pub fn say_rule(rule: &str) -> &str {
    if known(rule) {
        "type(範圍): 描述"
    } else {
        rule
    }
}

/// 派工單帶的 AI 最新一份 PR 說明的樣子（收回改動那格用）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidTitle {
    /// 第一行寫的標題；沒寫是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// 拿掉標題那行之後什麼都沒有。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub empty_body: bool,
}

impl SaidTitle {
    pub fn of(text: &str) -> SaidTitle {
        let (title, body) = take(text);
        SaidTitle {
            title,
            empty_body: body.trim().is_empty(),
        }
    }
}

/// 把 PR 說明拆成標題與內文：第一個非空白行是 `標題：` 開頭就取出來，其餘是內文；不是就整份都是內文。
pub fn take(text: &str) -> (Option<String>, String) {
    let whole = || (None, text.to_string());
    let Some(first) = text.lines().find(|l| !l.trim().is_empty()) else {
        return whole();
    };
    let line = first.trim();
    let Some(title) = LABELS.iter().find_map(|l| line.strip_prefix(l)) else {
        return whole();
    };
    let after = text.split_once(first).map_or("", |(_, rest)| rest);
    (
        Some(title.trim().to_string()),
        after.trim_start_matches(['\r', '\n']).to_string(),
    )
}

/// 標題哪裡不合格式（一句白話）；合格回 `None`。
pub fn trouble(title: &str) -> Option<String> {
    let bad = |why: &str| Some(format!("標題「{title}」不合格式：{why}"));
    if title.trim().is_empty() {
        return Some("沒有寫 PR 標題".to_string());
    }
    if plain(title) != title.trim() {
        return bad("裡面有換行或看不見的字元");
    }
    let count = title.chars().count();
    if count > MAX {
        return bad(&format!("有 {count} 個字，最多 {MAX} 個"));
    }
    let Some((head, text)) = title.split_once(':') else {
        return bad("要寫成「type(範圍): 描述」，冒號用半形的");
    };
    let head = head.strip_suffix('!').unwrap_or(head);
    let (kind, scope) = match head.split_once('(') {
        None => (head, None),
        Some((kind, rest)) => match rest.strip_suffix(')') {
            Some(scope) => (kind, Some(scope)),
            None => return bad("範圍的括號沒有成對，或括號後面不是接冒號"),
        },
    };
    if !TYPES.contains(&kind) {
        return bad(&format!("開頭要是這幾個之一：{}", TYPES.join("、")));
    }
    if let Some(scope) = scope
        && (scope.is_empty()
            || !(scope.chars()).all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
    {
        return bad("括號裡的範圍只能用小寫英文、數字與 -；沒有範圍就連括號一起拿掉");
    }
    let Some(text) = text.strip_prefix(' ') else {
        return bad("冒號後面要空一格再寫描述");
    };
    if text.is_empty()
        || text.starts_with(char::is_whitespace)
        || text.ends_with(char::is_whitespace)
    {
        return bad("冒號後面空一格就要接描述，前後不要多空白");
    }
    let chars: Vec<char> = title.chars().collect();
    if chars
        .windows(2)
        .any(|w| w[0] == '#' && w[1].is_ascii_digit())
        || !issue::mentioned(title, None).is_empty()
    {
        return bad("不要寫單號（#數字、GH-數字）");
    }
    if title.contains("://") {
        return bad("不要寫網址");
    }
    // 後半句跟內文用同一份規則。現在它認得的上面都先擋了，所以沒有單獨守它的測試；留著是為了那邊之後多認一種時這裡跟著擋。
    if title.contains('@') || body::quote(title) != title {
        return bad("不要寫 @ 或會關掉工作單的字");
    }
    None
}

/// AI 交的那份能不能往下走：沒標題、標題不合、只有標題沒有說明，各回一句退回的原因。
pub fn refuse(said: &SaidTitle) -> Option<String> {
    let why = match &said.title {
        None => "PR 說明第一行沒有寫標題".to_string(),
        Some(t) => match trouble(t) {
            Some(why) => why,
            None if said.empty_body => "PR 說明只有標題那一行，沒有說明全文".to_string(),
            None => return None,
        },
    };
    Some(say(&why))
}

/// 格式那一句：題目與退回的原因共用。
fn format_line() -> String {
    format!(
        "標題的格式是「type(範圍): 描述」，例如「fix(login): 密碼打錯時看得到原因」。type 用 {} 其中一個；\
         範圍用小寫英文、數字與 -，可以連括號省略；冒號是半形、後面空一格；全長最多 {MAX} 個字；不寫單號、網址、@",
        TYPES.join("、")
    )
}

/// 退回 AI 的原因：哪裡不對、怎麼重交。
/// `files` 要叫它交空的：照抄上一輪的清單會跟實際改的對不上，多一輪補正。
pub fn say(why: &str) -> String {
    format!(
        "{why}。{}。程式碼不用動，把 PR 說明全文重交一次，第一行寫「標題：」接標題；這次沒改檔的話 files 交空的",
        format_line()
    )
}

/// 題目裡「PR 說明」那行後面多的那幾行。`last` 是這件工作上一份說明的標題，合格的才印：
/// 工作被退回重做時不提，AI 會把標題寫成這一輪改了什麼。
pub fn ask(last: Option<&str>) -> String {
    let mut out = format!(
        "  PR 說明的第一行寫「標題：」接這張 PR 的標題，下一行起才是說明全文。程式會拿走那一行當 PR 標題，合併後也是主分支上那個提交的標題。\n\
         \u{20}\u{20}{}。\n\
         \u{20}\u{20}描述只寫改完有什麼不一樣，用中文寫的話 25 個字內。標題講整件工作，不是這一輪改了什麼。\
         「這個 repo 的 CLAUDE.md」對標題另有規定（例如用哪種語言）就照它，但格式不能變。\n",
        format_line()
    );
    if let Some(last) = last.filter(|t| trouble(t).is_none()) {
        out.push_str(&format!(
            "  上一版標題：{last}。退回的原因沒提到標題就照抄。\n"
        ));
    }
    out
}
