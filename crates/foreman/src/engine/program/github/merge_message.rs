//! 合併後主分支那個提交的內文。標題是 PR 標題（`merge.rs`），這裡管標題底下那段。
//!
//! 不帶的話 GitHub 照專案設定自己填，有的專案設成附上各個提交的訊息，填進去的就是「collect 第 1 次」：
//! 那是取回那格寫給程式認的，看歷史的人讀不懂。
//!
//! 由上到下三段，沒有的不寫：
//! 1. 改了什麼、為什麼：從 GitHub 上 PR 現在的內文挑（使用者合併前改過就照改過的）。只要分隔線之後 AI 寫的說明，
//!    怎麼驗的、沒做的那幾節不要（`dropped`），認不得的節照留；太長切掉。一個字都沒有就用工作標題，不送空的。
//! 2. `Closes #412`：只有程式在 PR 內文寫了要關的那張（`issue::closing_in`）。
//! 3. 共同作者：這張 PR 每個提交的作者（你自己除外）與提交訊息裡原有的。帶了內文，GitHub 就不會替我們補。
//!
//! 第 1、3 段是別人寫的字，會關單的寫法一律在單號前面插「工作單」（`issue::unclose`）：提交訊息裡的程式碼字
//! GitHub 略不略過沒有證實，不能只靠 `body::quote` 包起來。

use super::super::run_checks::made_here;
use super::{body, issue};
use crate::workspace::git::{Git, user_config};
use std::path::Path;

/// 不進提交訊息的節：跑了哪些測試、哪一條怎麼達到的，在 PR 上看。標題至少有這裡的一個字，而且拿掉這裡與 `FILLER` 的字
/// 什麼都不剩才算：「這件工作的完成條件」算，「完成條件可以在網頁上改」講的是改了什麼，要留。照順序拿，長的排前面。
/// 例外：「怎麼驗的」是題目請 AI 寫的那一節，後面接標點再寫結果（「怎麼驗的：1388 支全過」）也算。
const PROOF: [&str; 12] = [
    "跑了哪些測試",
    "完成條件",
    "怎麼確認",
    "怎麼驗證",
    "怎麼驗收",
    "怎麼測試",
    "怎麼驗",
    "怎麼測",
    "驗證",
    "驗收",
    "測試",
    "檢查",
];
/// 跟上面的字連著寫、本身沒講改了什麼的字。「防護」：專門試擋法的工作會寫「防護測試的結果」。
const FILLER: [&str; 27] = [
    "這件工作",
    "怎麼做到",
    "怎麼達到",
    "怎麼達成",
    "怎麼滿足",
    "改完",
    "說明",
    "如何",
    "這次",
    "每一條",
    "每條",
    "逐條",
    "對照",
    "本機",
    "防護",
    "方式",
    "結果",
    "的",
    "與",
    "和",
    "每",
    "各",
    "個",
    "一",
    "是",
    "過",
    "我",
];

/// 同上，英文的標題整個就是這幾個字才算。
const PROOF_ENGLISH: [&str; 4] = ["testing", "tests", "test plan", "verification"];

/// 說明最多留幾個字：`git log` 一頁多看得完；AI 寫了一大篇時不讓 GitHub 因為太長拒收。常常切到重點時再加大。
const MAX: usize = 3000;

const CO_AUTHOR: &str = "co-authored-by:";

/// 組內文。`pr_body` 是 GitHub 上 PR 現在的內文，`people` 是 `co_authors` 列的。
pub fn compose(pr_body: &str, job_title: &str, number: i64, people: &[String]) -> String {
    // 在 GitHub 網頁上改過的內文換行是 \r\n，不換掉會認不出分隔線。
    let pr_body = pr_body.replace("\r\n", "\n");
    // 說明被使用者刪光時，分隔線結尾的空行可能也不在。
    let (ours, said) = (pr_body.split_once(body::SEPARATOR.trim_end())).unwrap_or(("", &pr_body));
    let said = if said.trim() == body::NO_TEXT {
        ""
    } else {
        said
    };
    let mut text = pick(said, true);
    if text.is_empty() {
        text = pick(said, false);
    }
    if text.is_empty() {
        text = job_title.trim().to_string();
    }
    // 先切再包：切在程式碼字中間時，剩下的那半要重新包。
    let mut out = issue::unclose(&body::quote(&cut(&text, number)), None, None);
    if let Some(n) = issue::closing_in(ours) {
        out.push_str(&format!("\n\nCloses #{n}"));
    }
    if !people.is_empty() {
        out.push('\n');
    }
    for p in people {
        out.push_str(&format!(
            "\nCo-authored-by: {}",
            issue::unclose(p, None, None)
        ));
    }
    out.push('\n');
    out
}

/// 挑出要的那幾節（`drop` 是假的就全留），標題的 `#` 拿掉：git 的編輯器把 `#` 開頭的行當註解刪掉。
/// 整行只有一句關單的也拿掉：要關哪張由程式寫。
fn pick(text: &str, drop: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    // 在程式碼區塊裡時是開頭那條框線。
    let mut code: Option<(char, usize)> = None;
    // 正在略過的那一節是第幾層：更深的標題也算它裡面的。
    let mut skipping: Option<usize> = None;
    for line in text.lines() {
        let line = line.trim_end();
        let edge = fence(if code.is_none() {
            after_bullet(line)
        } else {
            line
        });
        let plain = code.is_none() && edge.is_none();
        match (code, edge) {
            (None, Some((mark, n, _))) => code = Some((mark, n)),
            (Some((mark, n)), Some((m, k, rest)))
                if m == mark && k >= n && rest.trim().is_empty() =>
            {
                code = None;
            }
            _ => {}
        }
        let head = plain.then(|| heading(line)).flatten();
        if let Some((level, name)) = head
            && skipping.is_none_or(|s| level <= s)
        {
            skipping = (drop && dropped(name)).then_some(level);
        }
        if skipping.is_some() || (plain && only_closes(line)) {
            continue;
        }
        let line = head.map_or(line, |(_, name)| name);
        if !(line.is_empty() && out.last().is_none_or(String::is_empty)) {
            out.push(line.to_string());
        }
    }
    out.join("\n").trim().to_string()
}

/// 標題行：第幾層、標題的字。整行粗體也當標題（AI 有時這樣寫），算最深的一層。
fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&level) {
        return line[level..].strip_prefix(' ').map(|t| (level, t.trim()));
    }
    let bold = line
        .trim_end_matches(['：', ':'])
        .strip_prefix("**")?
        .strip_suffix("**")?;
    (!bold.is_empty() && !bold.contains("**")).then_some((7, bold))
}

fn dropped(name: &str) -> bool {
    // 編號、表情符號、粗體不算標題的字；結尾的括號是補充（「測試結果（全過）」）。
    let bare = name.trim_start_matches(|c: char| c.is_ascii_digit() || !c.is_alphanumeric());
    let bare = match bare.split_once('、') {
        Some((n, rest)) if n.chars().all(|c| "一二三四五六七八九十".contains(c)) => rest,
        _ => bare,
    };
    let bare = bare.split(['（', '(']).next().unwrap_or(bare);
    let bare = bare.trim_end_matches(|c: char| !c.is_alphanumeric());
    // 「沒做，要的話說一聲」「沒做的事」；「沒做到好的工作不再卡住」講的是改了什麼。
    if let Some(rest) = bare.strip_prefix("沒做") {
        return rest == "到的" || !rest.starts_with(|c: char| c != '的' && c.is_alphanumeric());
    }
    let strip = |text: String, words: &[&str]| (words.iter()).fold(text, |t, w| t.replace(w, ""));
    // 中間的標點與空白不算字：「怎麼驗、怎麼測」「測試/驗證」。
    let words: String = bare.chars().filter(|c| c.is_alphanumeric()).collect();
    let left = strip(words.clone(), &PROOF);
    let verified = (bare.strip_prefix("怎麼驗的"))
        .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric));
    (left != words && strip(left, &FILLER).is_empty())
        || verified
        || PROOF_ENGLISH.contains(&bare.to_lowercase().as_str())
}

/// 拿掉行首的清單記號：程式碼區塊的框線可以跟它同一行。
fn after_bullet(line: &str) -> &str {
    let line = line.trim_start();
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let marks: &[char] = if rest.len() < line.len() {
        &['.', ')']
    } else {
        &['-', '*', '+']
    };
    (rest.strip_prefix(marks))
        .and_then(|r| r.strip_prefix(' '))
        .unwrap_or(line)
}

/// 程式碼區塊的框線：哪種字、幾個、後面接的字。`body::quote` 會在行首包出一長串反引號，同一行就關起來的不是框線。
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let line = line.trim_start();
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = line.trim_start_matches(mark);
    let n = line.len() - rest.len();
    (n >= 3 && !(mark == '`' && rest.contains('`'))).then_some((mark, n, rest))
}

/// 整行就是一句關單的（``` `Closes #12` ```、`- Fixes #12.`）。
fn only_closes(line: &str) -> bool {
    let bare = line.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '`' | '*' | '_' | '-' | '.' | '。')
    });
    matches!(&body::closings(bare)[..], [(said, _, _)] if said == bare)
}

fn cut(text: &str, number: i64) -> String {
    let Some((end, _)) = text.char_indices().nth(MAX) else {
        return text.to_string();
    };
    let kept = &text[..end];
    // 切在整行的地方；那樣會少掉一半以上（一段寫得很長）就照字數切。
    let line = kept.rfind('\n').filter(|at| *at > end / 2);
    let kept = line.map_or(kept, |at| &kept[..at]);
    format!("{}\n\n（後面還有，全文在 PR #{number}）", kept.trim_end())
}

/// foreman 存提交時在內文固定寫的那行：取回的「<格名> 第 N 次」（壓成一顆時照抄過去），與自動併主分支的。
fn foreman_wrote(line: &str) -> bool {
    let turn = (line.trim().strip_suffix(" 次")).and_then(|l| l.rsplit_once(" 第 "));
    turn.is_some_and(|(_, n)| n.parse::<u32>().is_ok())
        || line.starts_with("合併前 foreman 自動併進來")
}

/// `tip`（主分支）到 `at`（要合的那一版）每個提交的作者與訊息裡的共同作者，舊的在前、同一個 email 只列一次；
/// 你自己不列：foreman 替這件工作（標題 `title`）存的提交的作者（存的當下你的 repo 設的，做到一半換過幾次都算）、
/// 你的 repo（`repo`）現在設的 email，與 GitHub 帳號 `login`（開 PR 的就是你）的不公開信箱，在網頁上改檔用的是它。
/// 讀不出來回空的：少記名字，不擋合併。
pub fn co_authors(
    control: &Path,
    repo: &Path,
    title: &str,
    tip: &str,
    at: &str,
    login: &str,
) -> Vec<String> {
    let log = Git::local(control)
        .args(["log", "--reverse", "--format=%an <%ae>%n%B%x00"])
        .arg(format!("{tip}..{at}"))
        .run();
    let Ok(log) = log else {
        return Vec::new();
    };
    let email_of = |who: &str| {
        (who.rsplit_once('<'))
            .and_then(|(_, e)| e.strip_suffix('>'))
            .map(str::to_lowercase)
    };
    let commits: Vec<String> = (log.nul_split().iter())
        .map(|one| String::from_utf8_lossy(one).trim_start().to_string())
        .collect();
    // 工作標題有好幾行時，提交的標題只是第一行。
    let title = title.trim().lines().next().unwrap_or_default();
    // 不讀控制程式那份設定的：專案的測試改得到。
    let mut me: Vec<String> = (commits.iter())
        .filter_map(|one| {
            let mut lines = one.lines();
            let author = lines.next()?;
            // 只看標題的話，同事取一樣的標題就會被當成你、漏列。
            let own = made_here(lines.next()?.trim(), title) && lines.any(foreman_wrote);
            own.then(|| email_of(author))?
        })
        .collect();
    me.extend(user_config(repo, "user.email").map(|e| e.to_lowercase()));
    let hidden = format!("{}@users.noreply.github.com", login.to_lowercase());
    let is_me = |e: &str| {
        // 新的帳號前面多一段編號：`123+名字@…`。
        let tail = e.split_once('+').map_or(e, |(_, t)| t);
        me.iter().any(|m| m == e) || (!login.is_empty() && tail == hidden)
    };
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for one in &commits {
        let mut lines = one.lines();
        let author = lines.next().map(str::to_string);
        let named = lines.filter_map(|l| {
            let (key, who) = l.trim().split_at_checked(CO_AUTHOR.len())?;
            (key.eq_ignore_ascii_case(CO_AUTHOR)).then(|| who.trim().to_string())
        });
        for who in author.into_iter().chain(named) {
            if let Some(email) = email_of(&who).filter(|e| !is_me(e) && !seen.contains(e)) {
                seen.push(email);
                out.push(who);
            }
        }
    }
    out
}
