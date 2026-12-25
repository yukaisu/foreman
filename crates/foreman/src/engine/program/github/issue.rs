//! 工作對應的 GitHub 工作單（issue）：單號怎麼寫、文字裡有沒有提到、開 PR 前查它現在怎樣、PR 內文那一行怎麼寫。
//!
//! 單號只從 `job new --issue` 進來，存進資料檔的 `jobs.issue`，由程式把「Closes #412」寫進 PR 內文，GitHub 合併時照著關。
//! 不放行 AI 寫的關單字樣（`body::quote` 照樣包起來），也不從文字裡猜：猜錯會關掉別人的單、通知別人。
//! 文字裡提到單號卻沒講要不要關，開工作時就先不開（`cmd_job/new.rs`）。
//! 標題寫了會關別張單的字時，`job new` 不開；程式自己開的工作由 `store/writer.rs` 的 `write_job` 改寫（`unclose`）。
//!
//! 單的狀況不好不擋工作：查到已經關了、沒有這個號碼、其實是一張 PR，內文那行照實寫、不寫關單的字；GitHub 剛好查不到
//! （斷線）照樣寫關單那行，單真的在就會關，不在 GitHub 自己略過。所以查單失敗刻意不重試。

use super::{OPEN_PR, body, gh_json, is_local, repo_of};
use crate::github::gh::Gh;
use crate::store::Project;
use foreman_core::table::{Body, Table};

const SITES: [&str; 2] = ["https://github.com/", "http://github.com/"];

/// `gh issue view` 沒有這個號碼時錯誤訊息裡的字（12-25 對真的 gh 抄下來的）。
pub const NOT_FOUND: &str = "Could not resolve to an issue or pull request";

/// PR 內文裡要關單的那一行，後面接號碼。
const CLOSING: &str = "- 合併後會關掉工作單：Closes #";

/// `--issue` 給的：號碼，給網址時另帶是哪個專案（`owner/name`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Given {
    pub number: i64,
    pub repo: Option<String>,
}

/// 讀 `--issue` 的值：`412`、`#412`、`https://github.com/<專案>/issues/412`（後面帶留言的錨點也收）。
pub fn parse(text: &str) -> Result<Given, String> {
    let bad = || {
        format!(
            "--issue 要接工作單的號碼（412、#412，或 https://github.com/<帳號>/<repo>/issues/412），收到「{text}」"
        )
    };
    let t = text.trim();
    if let Some((repo, rest)) = url_repo(t) {
        if rest.starts_with("/pull/") {
            return Err(format!("--issue 要接工作單，收到的是 PR 的網址「{text}」"));
        }
        let (number, after) = rest
            .strip_prefix("/issues/")
            .and_then(leading)
            .ok_or_else(bad)?;
        if !(after.is_empty() || after.starts_with(['#', '?', '/'])) {
            return Err(bad());
        }
        return Ok(Given {
            number,
            repo: Some(repo.to_string()),
        });
    }
    match leading(t.strip_prefix('#').unwrap_or(t)) {
        Some((number, "")) => Ok(Given { number, repo: None }),
        _ => Err(bad()),
    }
}

/// 開頭是 GitHub 網址時，拆成 `owner/name` 與後面那段。
fn url_repo(t: &str) -> Option<(&str, &str)> {
    let rest = SITES.iter().find_map(|s| t.strip_prefix(s))?;
    let owner = rest.find('/')?;
    let name = rest[owner + 1..].find('/')?;
    Some(rest.split_at(owner + 1 + name))
}

/// 開頭的正整數與後面剩的；不是數字、是 0、大到裝不下回 `None`。
fn leading(t: &str) -> Option<(i64, &str)> {
    let end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    let n = t[..end].parse::<i64>().ok().filter(|n| *n > 0)?;
    Some((n, &t[end..]))
}

/// 文字裡提到這個專案的哪幾張單，照出現的順序、不重複：`#412`（前後不緊貼英數字：`o/r#7` 是別的專案、`#1a73e8` 是顏色）、
/// `GH-412`（GitHub 也當單號，不分大小寫），或這個專案自己的工作單網址。`repo` 是空的（沒登記、不在 GitHub 上）只看前兩種。
/// 別的專案的網址不算：照著加 `--issue` 會關到自己專案的同號單。
pub fn mentioned(text: &str, repo: Option<&str>) -> Vec<i64> {
    let mut out = Vec::new();
    let mut before = ' ';
    for (i, c) in text.char_indices() {
        let found = if before.is_ascii_alphanumeric() || before == '_' {
            None
        } else if let Some(rest) = after_mark(&text[i..]) {
            leading(rest)
                .filter(|(_, after)| !after.starts_with(|c: char| c.is_ascii_alphanumeric()))
        } else {
            url_repo(&text[i..])
                .filter(|(r, _)| repo.is_some_and(|mine| mine.eq_ignore_ascii_case(r)))
                .and_then(|(_, rest)| leading(rest.strip_prefix("/issues/")?))
        };
        if let Some((n, _)) = found
            && !out.contains(&n)
        {
            out.push(n);
        }
        before = c;
    }
    out
}

/// 開頭是 `#` 或 `GH-` 時，後面那段。
fn after_mark(t: &str) -> Option<&str> {
    t.strip_prefix('#').or_else(|| {
        let (mark, rest) = t.split_at_checked(3)?;
        mark.eq_ignore_ascii_case("gh-").then_some(rest)
    })
}

/// 工作標題裡會讓 GitHub 關掉別張單的寫法（`Fix #12`）與那張單的號碼（別的專案的是 `None`）；`mine`（`--issue` 那張）不算。
/// 標題會進主分支的提交訊息，GitHub 照著關，加 `--no-issue` 擋不住，所以開工作時就要改標題：
/// `job new` 查到就不開；程式自己開的沒有人可以改，存進去前用 `unclose` 改寫。
pub fn title_closes(
    title: &str,
    mine: Option<i64>,
    repo: Option<&str>,
) -> Option<(String, Option<i64>)> {
    let first = others(title, mine, repo).into_iter().next();
    first.map(|(said, n, _)| (said, n))
}

/// 插在單號前面的字：GitHub 只認關鍵字直接接單號的，中間隔一個字就不關
/// （2026-12-25 查公開的 PR：隔一個字的 92 處，自動認成要關的 0 處）。
const NOT_CLOSING: &str = "工作單 ";

/// 程式自己開的工作用：標題會關掉別張單的每一處，單號前面插「工作單」，其他字不動。沒有人在旁邊可以改標題，所以不擋。
pub fn unclose(title: &str, mine: Option<i64>, repo: Option<&str>) -> String {
    let mut chars: Vec<char> = title.chars().collect();
    // 從後往前插：前面先插的話，後面的位置會跑掉。
    for (_, _, at) in others(title, mine, repo).into_iter().rev() {
        chars.splice(at..at, NOT_CLOSING.chars());
    }
    chars.into_iter().collect()
}

/// 標題裡會關掉別張單的每一處，照出現的順序：（整段, 那張單的號碼, 目標從第幾個字開始）。
fn others(title: &str, mine: Option<i64>, repo: Option<&str>) -> Vec<(String, Option<i64>, usize)> {
    (body::closings(title).into_iter())
        .map(|(said, target, at)| {
            // `owner/repo#12` 寫的是自己這個專案時，等於 `#12`。
            let own = target.split_once('#').filter(|(r, _)| {
                !r.is_empty() && repo.is_some_and(|mine| mine.eq_ignore_ascii_case(r))
            });
            let target = own.map_or(target.clone(), |(_, n)| format!("#{n}"));
            (said, mentioned(&target, repo).first().copied(), at)
        })
        .filter(|(_, n, _)| n.is_none() || *n != mine)
        .collect()
}

/// 開這件工作會不會有 PR：步驟表有開 PR 那格，而且專案不是登記成只用本機。還沒登記的專案當成會。
pub fn opens_pr(table: &Table, project: Option<&Project>) -> bool {
    let step = (table.steps.iter())
        .any(|s| matches!(&s.body, Body::Program { action, .. } if action == OPEN_PR));
    step && project.is_none_or(|p| p.remote.is_some())
}

/// 專案在 GitHub 上是哪一個（`owner/name`）；沒登記、只用本機、不是 GitHub 網址是 `None`。
pub fn repo_on_github(project: Option<&Project>) -> Option<String> {
    let remote = project?.remote.as_deref()?;
    (!is_local(remote)).then(|| repo_of(remote)).flatten()
}

/// 給使用者看的「你要的」那句：沒寫到這張單就由程式在句尾接上，他按〔開始〕之前一定看得到會關哪張。
pub fn name_it(want: &str, n: i64) -> String {
    if mentioned(want, None).contains(&n) {
        want.to_string()
    } else {
        format!("{}（合併後關 #{n}）", want.trim_end())
    }
}

/// 查那張單現在怎樣，回 PR 內文那一行。開 PR 那格每一輪送之前叫一次；沒登入交給後面那個呼叫去停，這裡不判。
pub fn line(gh: &Gh, n: i64) -> String {
    let number = n.to_string();
    let out = gh.call(&["issue", "view", &number, "--json", "state,url"], None);
    if let Ok(o) = &out
        && o.code != 0
        && o.stderr.contains(NOT_FOUND)
    {
        return format!("- 找不到工作單 #{n}，合併後沒有單可以關\n");
    }
    // 號碼是 PR 時 gh 照樣成功，只有網址看得出來。
    if let Ok(v) = gh_json(out) {
        // 看 repo 後面那段，不看整個網址：repo 自己可能就叫 pull。
        let is_pr = |u: &str| url_repo(u).is_some_and(|(_, rest)| rest.starts_with("/pull/"));
        if v["url"].as_str().is_some_and(is_pr) {
            return format!("- 寫的工作單 #{n} 是一張 PR，合併後不會動它\n");
        }
        if v["state"] == "CLOSED" {
            return format!("- 對應的工作單 #{n} 已經關了\n");
        }
    }
    format!("{CLOSING}{n}\n")
}

/// PR 內文程式量的那段寫了要關哪張單：`line` 寫的那一行，沒有（沒單號、已經關了、使用者在 GitHub 上拿掉）是 `None`。
/// AI 寫得進那段的字（刪測試的理由）都被 `body::quote` 包過，長不成這一行。
pub fn closing_in(ours: &str) -> Option<i64> {
    let (n, after) = ours
        .lines()
        .find_map(|l| leading(l.strip_prefix(CLOSING)?))?;
    after.trim().is_empty().then_some(n)
}
