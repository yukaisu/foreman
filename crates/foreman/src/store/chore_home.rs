//! 一件「AI 做得了」、要改別的專案的檔的小事：能不能自動歸到那個專案的清單，不能的話為什麼。
//! 是 `apply.rs` 的子模組；存的當下（`leftovers.rs` 的 `save`）與收進清單那一刻（`open_one`）都問 `home`，中間登記可能變了。
//!
//! 刻意這樣，改之前先讀：
//! - 有的專案是公開的：`what`、`why`、`advice` 會寫進那邊的 PR，帶到原本專案的事（`Traces`）就不自動歸過去、交給使用者。
//!   換句話說的、原本專案裡的檔名認不出來，靠題目叫 AI 不要寫，與〔開始〕〔合併〕那兩眼。
//! - 給 AI 看的「不要寫的字」（`Traces::told`）跟這裡查的是同一份：兩邊各寫一份的話，照著題目寫也會被退。
//! - 不請 AI 重寫：重交會整份換掉（`worker/message.rs` 的 `fill_from`），同一次交的其他小事可能不見。
//! - 專案名要一模一樣，不猜大小寫：題目列得出能選的，猜錯會改到別的專案。

use super::leftovers::{SMALL_FIX, one_line};
use super::*;
use crate::store::codes::code_of;
use crate::store::probe;
use crate::store::said::SaidLeftover;

/// 要別的專案的檔、又不能自動歸過去的，寫給使用者看的那句。
pub(super) fn for_you(to: &str, why: &str) -> String {
    format!("要改的檔在別的專案（{to}），{why}，交給你看")
}

/// 工作 `from` 碰到的一件小事能不能歸到專案 `to`；不能就回原因。`text` 是空的就不查寫了什麼：
/// 那是清單上本來就有的一件，掛上去時用的是原本那筆的內容。
pub(super) fn home(
    tx: &Transaction,
    from: JobId,
    to: &str,
    text: Option<[&str; 3]>,
) -> Result<Result<(), String>, StoreError> {
    if let Some(why) = shut(tx, to)? {
        return Ok(Err(why));
    }
    let Some(text) = text else { return Ok(Ok(())) };
    let found = Traces::of(tx, from)?.leaked(&Spot::of(tx, to)?, &text.join("\n"));
    Ok(match found {
        Some(what) => Err(format!("內容寫到了原本專案的事（{what}）")),
        None => Ok(()),
    })
}

/// 這個專案現在為什麼不收小修；收就是空的。小修還沒發布的當收：開成一批時清單上會寫原因。
pub(in crate::store) fn shut(conn: &Connection, to: &str) -> Result<Option<String>, StoreError> {
    let Some(check) = probe::read(conn, to)? else {
        // 沒登記跟寫錯名字分不出來。
        return Ok(Some(format!("沒有登記叫 {to} 的專案")));
    };
    let Some(snapshot) = current_table(conn, SMALL_FIX)? else {
        return Ok(None);
    };
    let table = frozen(conn, &snapshot.fingerprint)?.table;
    Ok(probe::not_ready(to, &check, &table))
}

/// 沒寫 `other_project`，`same_as` 卻是某個別的專案清單上的號：回寫給使用者看的那句。
/// 全部專案共用一套號：當新的一筆會開在錯的專案，直接掛上去的話，打錯號等於默默吞掉。
pub(super) fn unnamed(
    tx: &Transaction,
    project: &str,
    x: &SaidLeftover,
) -> Result<Option<String>, StoreError> {
    let sql = "SELECT project FROM chores WHERE id = ?1 AND project <> ?2";
    let at: Option<String> = tx
        .query_row(sql, params![x.same_as, project], |r| r.get(0))
        .optional()?;
    let Some(at) = at else { return Ok(None) };
    let listed = chores::on_list(tx, &at, x.same_as)?.is_some();
    let n = x.same_as.unwrap_or_default();
    Ok(listed.then(|| format!("寫了 {at} 清單第 {n} 件的號，沒寫要改的是哪個專案，交給你看")))
}

/// 一個專案登記的名字、repo 名（遠端網址最後一段）與位置，都是小寫。沒登記的只有名字。
#[derive(Debug, Default)]
struct Spot {
    names: Vec<String>,
    path: Option<String>,
}

impl Spot {
    fn of(conn: &Connection, project: &str) -> Result<Spot, StoreError> {
        let sql = "SELECT path, remote FROM projects WHERE name = ?1";
        let found: Option<(String, Option<String>)> = conn
            .query_row(sql, [project], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let (path, remote) = found.unzip();
        let repo = remote.flatten().and_then(|url| {
            let last = url.trim_end_matches('/').rsplit(['/', ':']).next()?;
            Some(last.trim_end_matches(".git").to_lowercase())
        });
        let mut names = vec![project.to_lowercase()];
        names.extend(repo.filter(|r| !r.is_empty() && *r != names[0]));
        let path = path.map(|p| p.trim_end_matches('/').to_lowercase());
        Ok(Spot {
            names,
            path: path.filter(|p| !p.is_empty()),
        })
    }

    fn deep(&self) -> usize {
        self.path.as_ref().map_or(0, String::len)
    }

    /// `text` 是不是從這個專案的位置（或它底下）寫起，比到資料夾邊界：`/a/foo` 不涵蓋 `/a/foo-bar`。
    fn holds(&self, text: &str) -> bool {
        let Some(path) = &self.path else { return false };
        let short = |p: &str| {
            let (_, rest) = p.strip_prefix("/home/")?.split_once('/')?;
            Some(format!("~/{rest}"))
        };
        [Some(path.clone()), short(path)]
            .into_iter()
            .flatten()
            .any(|p| {
                (text.strip_prefix(p.as_str())).is_some_and(|rest| {
                    // `foo.bak` 也是另一個資料夾；句尾的點不算。
                    let rest = rest.strip_prefix('.').unwrap_or(rest);
                    !rest.starts_with(in_a_name)
                })
            })
    }
}

/// 名字中間的字：前後接著它們的，是別的名字。
fn in_a_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// 認得出是從哪個專案、哪件工作來的字：專案名、repo 名、登記的位置、工作的標題與編號。
#[derive(Debug)]
pub(in crate::store) struct Traces {
    at: Spot,
    title: String,
    code: Option<String>,
}

impl Traces {
    pub(in crate::store) fn of(conn: &Connection, job: JobId) -> Result<Traces, StoreError> {
        let sql = "SELECT project, title FROM jobs WHERE id = ?1";
        let (project, title): (String, String) =
            conn.query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(Traces {
            at: Spot::of(conn, &project)?,
            title: one_line(&title),
            code: code_of(conn, job)?,
        })
    }

    /// 列給 AI 看的，一行一樣。
    pub(in crate::store) fn told(&self) -> Vec<String> {
        let mut out = self.at.names.clone();
        out.extend(self.at.path.clone());
        out.extend(self.code.clone());
        out.push(self.title.clone());
        out
    }

    /// `text` 要送去專案 `to`，寫到了哪一樣；沒有是空的。英文不分大小寫。
    fn leaked(&self, to: &Spot, text: &str) -> Option<String> {
        let text = plain(text);
        if text.contains(&plain(&self.title)) {
            return Some(format!("標題「{}」", self.title));
        }
        // 兩個專案的 repo 名一樣時，那個字說的是要去的那個。
        let names = self.at.names.iter().filter(|n| !to.names.contains(n));
        let code = self.code.iter().map(|c| c.to_lowercase());
        for word in names.cloned().chain(code) {
            if has_word(&text, &plain(&word)) {
                return Some(word);
            }
        }
        if let Some(job) = job_named(&text) {
            return Some(job);
        }
        // 路徑：這台電腦的都不行，除非說的就是要去的那個專案自己的檔。
        let paths = text.char_indices().filter(|(at, c)| {
            matches!(c, '/' | '~') && !text[..*at].ends_with(|c| in_a_name(c) || c == '.')
        });
        for (at, _) in paths {
            let here = &text[at..];
            let end = here.find(|c: char| c.is_whitespace() || "，。、；：（）「」`".contains(c));
            let shown = &here[..end.unwrap_or(here.len())];
            // 用 `..` 繞出去的看不出是誰的，當成不是那邊的。
            let theirs = to.holds(here)
                && !shown
                    .split('/')
                    .any(|part| part.starts_with("..") && !part.starts_with("..."));
            // 一個專案放在另一個底下時，算比較裡面的那個的。
            let near = (self.at.path.as_deref()).and_then(|p| here.strip_prefix(p));
            // 原本專案旁邊的備份（`foo.bak`）也算說到它。
            let near = near.is_some_and(|rest| !rest.starts_with(in_a_name));
            let ours = (near || self.at.holds(here)) && !(theirs && to.deep() > self.at.deep());
            let local = here.starts_with("/home/") || here.starts_with("~/");
            if ours || (local && !theirs) {
                return Some(shown.to_string());
            }
        }
        None
    }
}

/// 比對用的樣子：一行、小寫、全形的英文與數字當半形。要比的兩邊都要過這一道。
fn plain(text: &str) -> String {
    let text: String = one_line(text).chars().map(half).collect();
    text.to_lowercase()
}

/// 全形的英文與數字換成半形，其他字照舊（`store/spoken.rs` 認編號也用）。
pub(in crate::store) fn half(c: char) -> char {
    let ascii = u32::from(c).checked_sub(0xFEE0).and_then(char::from_u32);
    ascii.filter(char::is_ascii_alphanumeric).unwrap_or(c)
}

fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        !text[..at].ends_with(in_a_name) && !text[at + word.len()..].starts_with(in_a_name)
    })
}

/// 接在數字後面，說的是多久。只列分得清楚的：「工作 17 小修」「工作 17 週報」說的是那件工作，拿不準就當編號、交給使用者。
const LONG: [&str; 9] = [
    "天",
    "小時",
    "分鐘",
    "個月",
    "個小時",
    "個禮拜",
    "個星期",
    "個工作天",
    "年",
];

/// 接在「天」「年」後面還是在說多久的字。「17 年度報表」「17 天氣元件」接的不是這些，照編號擋。
const GOES_ON: &str = "就了內後前可能才夠左以的做完沒搞多之還也改都不要";

/// 「工作：2 個檔各改一句」在數東西，不是編號。只列整個詞：「17 個人資料頁」「17 處理掉的」說的是那件工作。
const COUNTED: [&str; 7] = ["個檔", "個地方", "個步驟", "處改", "處要", "處都", "件小事"];

/// 「工作 C9001」「工作17」這種；`text` 已經是小寫。「工作 3 天」說的是多久，不算。
fn job_named(text: &str) -> Option<String> {
    text.match_indices("工作").find_map(|(at, word)| {
        let next = text[at + word.len()..].trim_start_matches("編號");
        let rest = next.trim_start_matches([' ', '#', '＃', '「', '【', '（', '(', '`', '：', ':']);
        let between = &next[..next.len() - rest.len()];
        let digits = rest.strip_prefix(|c: char| c.is_ascii_lowercase());
        let digits = digits.unwrap_or(rest);
        let n = digits.find(|c: char| !c.is_ascii_digit());
        let n = n.unwrap_or(digits.len());
        let len = rest.len() - digits.len() + n;
        let after = digits[n..].trim_start();
        let long = LONG.iter().any(|unit| {
            (after.strip_prefix(unit)).is_some_and(|more| {
                !matches!(*unit, "天" | "年")
                    || !more.starts_with(|c| in_a_name(c) || c.is_alphanumeric())
                    || more.starts_with(|c| GOES_ON.contains(c))
            })
        });
        // 「工作（1）改標題（2）改內文」「工作：1. 改標題 2. 改內文」是在列點：後面要真的有第 2 點。
        let opened = between.contains(['（', '(', '：', ':']);
        let listed = opened && &rest[..len] == "1" && second_point(&digits[n..]);
        let counted = opened && COUNTED.iter().any(|thing| after.starts_with(thing));
        // 有英文字母開頭的一定是編號。
        let not_a_job = len == n && (long || listed || counted);
        (n > 0 && !not_a_job).then(|| format!("工作 {}", rest[..len].to_uppercase()))
    })
}

/// `rest` 是「1」後面的字：用同一個符號寫了第 2 點。「12.5」「2.0」不是。
fn second_point(rest: &str) -> bool {
    let Some(mark) = rest.chars().next() else {
        return false;
    };
    let point = format!("2{mark}");
    let digit = |c: char| c.is_ascii_digit();
    !mark.is_alphanumeric()
        && mark != ' '
        && rest.match_indices(&point).any(|(at, _)| {
            !rest[..at].ends_with(digit) && !rest[at + point.len()..].starts_with(digit)
        })
}

/// 給寫交接的 AI 看的：能自動歸過去的每個別的專案與它清單上的（號, 內容），與不能寫進去的字。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Elsewhere {
    pub projects: Vec<(String, Vec<(i64, String)>)>,
    pub avoid: Vec<String>,
}

/// 沒有別的專案能收就是空的。
pub(in crate::store) fn elsewhere(
    conn: &Connection,
    now: Millis,
    job: JobId,
    project: &str,
) -> Result<Option<Elsewhere>, StoreError> {
    let mut stmt = conn.prepare("SELECT name FROM projects WHERE name <> ?1 ORDER BY name")?;
    let all = stmt
        .query_map([project], |r| r.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    let mut projects = Vec::new();
    for name in all {
        if shut(conn, &name)?.is_none() {
            let list = chores::told(conn, now, job, &name, false)?;
            projects.push((name, list));
        }
    }
    if projects.is_empty() {
        return Ok(None);
    }
    let avoid = Traces::of(conn, job)?.told();
    Ok(Some(Elsewhere { projects, avoid }))
}
