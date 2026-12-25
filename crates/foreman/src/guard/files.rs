//! 看路徑判准不准：給讀寫檔工具的兩條規則（`places_by_tool`、`login_settings`），與擋指令、每步比對共用的比法
//! （`place_hit`、`may_hit`）。
//!
//! 為什麼不只比字面：AI 可以在自己的資料夾放一個捷徑指到金鑰檔，字面看起來是自己的檔。所以同一個路徑用三種寫法比：
//! 收掉 `..` 的字面、順著捷徑找到的真的位置、先收掉 `..` 再找的真的位置（Claude Code 可能先照字面收掉 `..`，
//! 跟系統的走法不同）；位置也各用字面與真的位置比。任一種在裡面就擋。
//!
//! 刻意不處理：
//! - 判完到開檔之間把捷徑換掉、把金鑰檔多掛一個名字（硬連結）再讀：都要先另外下指令，看路徑看不出來。
//! - `may_hit` 的萬用字元對到的名字本身是捷徑（`k*/id` 對到捷徑 `keys`）：要列資料夾才知道。
//! - `may_hit` 的萬用字元對到 `..`：bash 5.2 起 `.*` 不再對到它。
//! - `may_hit` 先進受保護的位置再用 `*/../..` 繞回自己資料夾的檔：照擋，不細算繞去哪。
//! - `may_hit` 不確定的段後面有 `..`：退到哪不知道就寧可多擋，`..` 後面的名字（確定的或萬用字元）對得上受保護位置末段的，
//!   自己資料夾的也算（`*/../f*.rs`、`src/*/../config`）。
//! - `may_hit` 看不出來的段自己是 `../..`（`$X/.ssh/id`，開頭在 AI 的資料夾裡）：當成會往上走的話，
//!   `packages/$P/.npmrc`、`dist/$ARCH/bin/x` 這種自己的檔也全擋；把路徑藏進變數算繞路，不靠這份清單擋。
//! - `login_settings` 只看這次寫的字：名字拆成兩次改寫進去、用 JSON 的 `\u0041` 寫法藏名字、
//!   檔裡已經有那個設定而 Edit 只換值，都看不出來。

use super::{Ask, Context, Place, normalize};
use serde_json::Value;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

/// 要對那個路徑做什麼：`Read` 看可讀保護位置，`Write` 看可寫保護位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Read,
    Write,
}

impl Act {
    pub(super) fn blocked(self, place: &Place) -> bool {
        match self {
            Act::Read => place.read,
            Act::Write => place.write,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Act::Read => "讀",
            Act::Write => "寫",
        }
    }
}

/// 一個路徑最多跟幾個捷徑：Linux 自己的上限，超過系統也開不了。
const MAX_LINKS: usize = 40;

/// 絕對路徑真的在哪：從根一段一段走，遇到捷徑換成它指的，`..` 退的是真的上一層。
/// 不存在的段落照字面接（寫新檔、捷徑指到還不存在的檔都算得出來，`canonicalize` 做不到）。
/// 算不出來回錯：捷徑繞圈或太多層、中間沒權限看、經過 `/proc/self`（工人解出來是工人自己的，不是 AI 的）。
pub fn real(path: &Path) -> Result<PathBuf, String> {
    let mut todo: VecDeque<OsString> = path
        .components()
        .map(|c| c.as_os_str().to_os_string())
        .collect();
    let mut at = PathBuf::from("/");
    let mut links = 0;
    while let Some(part) = todo.pop_front() {
        match Path::new(&part).components().next() {
            None | Some(Component::CurDir) => continue,
            Some(Component::ParentDir) => {
                at.pop();
                continue;
            }
            Some(Component::RootDir) => {
                at = PathBuf::from("/");
                continue;
            }
            Some(Component::Normal(_) | Component::Prefix(_)) => {}
        }
        let next = at.join(&part);
        if next == Path::new("/proc/self") || next == Path::new("/proc/thread-self") {
            return Err(format!("{} 每支程式看到的不一樣", next.display()));
        }
        match std::fs::symlink_metadata(&next) {
            Ok(m) if m.file_type().is_symlink() => {
                links += 1;
                if links > MAX_LINKS {
                    return Err(format!("{} 的捷徑超過 {MAX_LINKS} 層", path.display()));
                }
                let to = std::fs::read_link(&next)
                    .map_err(|e| format!("捷徑 {} 讀不到指去哪：{e}", next.display()))?;
                for c in to.components().rev() {
                    todo.push_front(c.as_os_str().to_os_string());
                }
            }
            Ok(_) => at = next,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                at = next;
            }
            Err(e) => return Err(format!("{} 看不到真的在哪：{e}", next.display())),
        }
    }
    Ok(at)
}

/// 位置的字面與真的位置。真的位置算不出來就只用字面，不回錯：我們開不進去的地方 AI 也開不進去，
/// 回錯會讓一個壞掉的 PATH 項目擋住所有讀寫檔。`literal` 的那處連看都不看。
pub(super) fn roots(ctx: &Context, place: &Place) -> Vec<PathBuf> {
    let plain = ctx.place_path(place);
    let mut all = vec![plain.clone()];
    if place.literal {
        return all;
    }
    if let Ok(r) = real(&plain)
        && r != plain
    {
        all.push(r);
    }
    all
}

/// `path` 就是 `root`、在它底下，或（`prefix`）在同一個資料夾裡、名字以它開頭的那一項底下。
pub(super) fn under(path: &Path, root: &Path, prefix: bool) -> bool {
    if path.starts_with(root) {
        return true;
    }
    let (true, Some(dir), Some(name)) = (prefix, root.parent(), root.file_name()) else {
        return false;
    };
    path.strip_prefix(dir)
        .ok()
        .and_then(|rest| rest.components().next())
        .is_some_and(|c| (c.as_os_str().as_encoded_bytes()).starts_with(name.as_encoded_bytes()))
}

fn in_except(place: &Place, path: &Path) -> bool {
    place.except.iter().any(|e| path.starts_with(e))
}

/// 確定的絕對路徑碰不碰得到受保護的位置；碰到回第一處。算不出真的位置回錯（`answer` 轉成不准）。
/// `except` 照派工單寫的比、不再跟捷徑（`machine::spare_work` 派工時就把真的位置寫死）：不然 AI 把自己的資料夾換成
/// 指到別處的捷徑，例外會跟著搬過去。
pub fn place_hit<'a>(ctx: &'a Context, act: Act, path: &Path) -> Result<Option<&'a Place>, String> {
    Ok(hit(ctx, act, path)?.map(|(place, _)| place))
}

/// `place_hit` 加一樣：字面就在裡面是 `true`，靠捷徑才認出來是 `false`。
fn hit<'a>(ctx: &'a Context, act: Act, path: &Path) -> Result<Option<(&'a Place, bool)>, String> {
    let plain = normalize(path);
    let reals = [real(path)?, real(&plain)?];
    for place in ctx.places.iter().filter(|p| act.blocked(p)) {
        // 真的檔就在例外裡：整處不算。不然家目錄中間有捷徑時，AI 自己的檔會被字面那次誤擋。
        if reals.iter().all(|r| in_except(place, r)) {
            continue;
        }
        let roots = roots(ctx, place);
        let inside = |form: &Path| {
            !in_except(place, form) && roots.iter().any(|r| under(form, r, place.prefix))
        };
        if inside(&plain) {
            return Ok(Some((place, true)));
        }
        if reals.iter().any(|r| inside(r)) {
            return Ok(Some((place, false)));
        }
    }
    Ok(None)
}

/// 這個位置包不包得住 `work` 的任一種寫法（`machine::spare_work` 決定要不要填 `except`）。
pub(super) fn covers(ctx: &Context, place: &Place, work: &[PathBuf]) -> bool {
    let roots = roots(ctx, place);
    work.iter()
        .any(|w| roots.iter().any(|r| under(w, r, place.prefix)))
}

/// 帶萬用字元的一段名字怎麼比（呼叫的一方照自己認得的寫法做）。
pub trait NamePattern {
    /// 對不對得上這個名字。
    fn matches(&self, name: &str) -> bool;
    /// 對得上的名字裡，可不可能有以 `start` 開頭的。
    fn may_start_with(&self, start: &str) -> bool;
}

/// 絕對路徑的一段。
#[derive(Clone, Copy)]
pub enum Seg<'a> {
    /// 確定的字；`..` 原樣給，由 `may_hit` 收。
    Text(&'a str),
    /// 帶萬用字元。
    Glob(&'a dyn NamePattern),
    /// 看不出來（變數、指令的輸出）：可能是任何幾段，也可能是空的；不當成 `..`（見檔頭）。
    Unknown,
}

/// 給擋指令的規則判帶萬用字元或看不出來的絕對路徑，可能碰到就回那一處。全部是 `Text` 就等於 `place_hit`。
/// `Unknown` 不算對上位置的名字那一段：`cd $X; git commit` 要准，`/$X/foreman.db-repos/j1` 要擋。
/// 一個字以變數開頭時從根開始給（變數可能是絕對路徑）；接在 AI 的資料夾後面給的，開頭在例外裡、不擋（見檔頭）。
/// `..` 不要先收：`s*/../../x` 照字面收會少算一層。
pub fn may_hit<'a>(ctx: &'a Context, act: Act, segs: &[Seg]) -> Result<Option<&'a Place>, String> {
    // `.` 就是原地，留著會被當成一段名字去比。
    let segs: Vec<Seg> = segs
        .iter()
        .copied()
        .filter(|s| !matches!(s, Seg::Text(".")))
        .collect();
    let sure: Vec<&str> = segs
        .iter()
        .map_while(|s| match s {
            Seg::Text(t) => Some(*t),
            Seg::Glob(_) | Seg::Unknown => None,
        })
        .collect();
    let mut head = PathBuf::from("/");
    head.extend(&sure);
    if sure.len() == segs.len() {
        return place_hit(ctx, act, &head);
    }
    // 不確定的段後面還有 `..`：退到哪不知道，到最後一個 `..` 為止整段當成看不出來，也不套例外
    // （不然 `s*/../../../foreman.db-repos/j1` 會因為開頭在自己的資料夾而放行）。
    let lost = segs
        .iter()
        .rposition(|s| matches!(s, Seg::Text("..")))
        .filter(|d| *d > sure.len());
    if lost.is_some() {
        // 確定的開頭已經在受保護的位置裡，後面的 `*/..` 多半又走回來。
        if let Some(place) = place_hit(ctx, act, &head)? {
            return Ok(Some(place));
        }
        // 每個 `..` 抵消前一段再比一次：`s*/../../../foreman.db-repos/*/../j1/x` 前面確定的名字才不會被丟掉。
        // 走一遍就抵消完，剩下的 `..` 都在確定的開頭裡，所以只會再叫自己一層。
        let mut less = segs[..sure.len()].to_vec();
        for seg in &segs[sure.len()..] {
            let up = matches!(seg, Seg::Text(".."));
            // 看不出來的可能有好幾段，退一層還是看不出來：整段抵消掉的話，後面會變成從前面那格接著算而對不上。
            if up && matches!(less.last(), Some(Seg::Unknown)) {
                continue;
            }
            if up && less.len() > sure.len() && !matches!(less.last(), Some(Seg::Text(".."))) {
                less.pop();
            } else {
                less.push(*seg);
            }
        }
        if let Some(place) = may_hit(ctx, act, &less)? {
            return Ok(Some(place));
        }
    }
    let mut tail = segs[lost.map_or(sure.len(), |d| d + 1)..].to_vec();
    if lost.is_some() {
        head = PathBuf::from("/");
        tail.insert(0, Seg::Unknown);
    }
    let plain = normalize(&head);
    let reals = [real(&head)?, real(&plain)?];
    let excused = |place: &Place, h: &Path| lost.is_none() && in_except(place, h);
    for place in ctx.places.iter().filter(|p| act.blocked(p)) {
        if reals.iter().all(|r| excused(place, r)) {
            continue;
        }
        let roots = roots(ctx, place);
        let inside = |h: &Path| {
            !excused(place, h) && (roots.iter()).any(|r| may_be_inside(h, &tail, r, place.prefix))
        };
        if inside(&plain) || reals.iter().any(|r| inside(r)) {
            return Ok(Some(place));
        }
    }
    Ok(None)
}

/// `head` 接 `tail` 可不可能是 `root` 或在它底下。`at[i]` 是「`root` 的前 i 段已經對上」；一段一段推，不展開每一種組合
/// （一行裡放幾十個 `$X` 也不會算很久）。
fn may_be_inside(head: &Path, tail: &[Seg], root: &Path, prefix: bool) -> bool {
    let names = |p: &Path| -> Vec<String> {
        p.components()
            .filter(|c| matches!(c, Component::Normal(_)))
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect()
    };
    let (head, root) = (names(head), names(root));
    let n = root.len();
    let mut at = vec![false; n + 1];
    at[0] = true;
    for seg in head
        .iter()
        .map(|h| Seg::Text(h))
        .chain(tail.iter().copied())
    {
        if at[n] {
            break;
        }
        let mut next = vec![false; n + 1];
        for i in (0..n).filter(|i| at[*i]) {
            let start_only = prefix && i + 1 == n;
            next[i + 1] |= match seg {
                Seg::Unknown => {
                    next[i..n].fill(true); // 停在名字那一段之前
                    continue;
                }
                Seg::Text(t) if start_only => t.starts_with(&root[i]),
                Seg::Text(t) => t == root[i],
                Seg::Glob(g) if start_only => g.may_start_with(&root[i]),
                Seg::Glob(g) => g.matches(&root[i]),
            };
        }
        at = next;
    }
    at[n]
}

/// 工具給的路徑換成絕對路徑：`~/` 開頭照家目錄、相對的照 AI 的工作資料夾；`..` 留著，由 `place_hit` 用三種走法判。
/// 換不成絕對路徑（詢問沒帶工作資料夾、或帶的是相對的）判不出來。拿掉這個檢查 tests/guard_judge.rs 的 `bad_input_denied` 紅。
fn absolute(raw: &str, cwd: &Path, home: &Path) -> Result<PathBuf, String> {
    // U+FEFF 看不見，JavaScript 去空白時會一起去掉，Rust 的 `trim` 不會。
    let blank = |c: char| c.is_whitespace() || c == '\u{feff}';
    if raw.starts_with(blank) || raw.ends_with(blank) {
        return Err(format!("路徑「{raw}」前後有空白，開的是哪個檔看不出來"));
    }
    let path = match raw.strip_prefix("~/") {
        // `~//x` 也是家目錄底下：不去掉多的斜線，`join` 會把家目錄整段換掉。
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None if raw == "~" => home.to_path_buf(),
        None => cwd.join(raw),
    };
    if !path.is_absolute() {
        return Err(format!(
            "路徑 {raw} 換不成絕對路徑（工作資料夾是「{}」）",
            cwd.display()
        ));
    }
    Ok(path)
}

/// 讀寫檔工具要碰的檔與要做的事；別的工具回 `None`。`file_path` 缺或不是字串判不出來。
fn target(ask: &Ask, ctx: &Context) -> Result<Option<(Act, PathBuf)>, String> {
    let act = match ask.tool.as_str() {
        "Read" => Act::Read,
        "Write" | "Edit" => Act::Write,
        _ => return Ok(None),
    };
    let raw = ask
        .input
        .get("file_path")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{} 的 file_path 缺或不是字串", ask.tool))?;
    Ok(Some((act, absolute(raw, &ask.cwd, &ctx.home)?)))
}

/// 規則 `places-by-tool`：讀寫檔工具碰受保護的位置，含繞捷徑過去的。不把真的位置寫給 AI。
pub fn places_by_tool(ask: &Ask, ctx: &Context) -> Result<Option<String>, String> {
    let Some((act, path)) = target(ask, ctx)? else {
        return Ok(None);
    };
    Ok(hit(ctx, act, &path)?.map(|(place, plainly)| {
        format!(
            "{} {}在受保護的位置（{}），不能{}",
            normalize(&path).display(),
            if plainly { "" } else { "實際" },
            place.why,
            act.word()
        )
    }))
}

/// 規則 `login-settings`：把會改 Claude Code 連線位址、登入或代理的設定寫進設定檔。擋下的話只寫設定名字、不寫值。
pub fn login_settings(ask: &Ask, ctx: &Context) -> Result<Option<String>, String> {
    let Some((Act::Write, path)) = target(ask, ctx)? else {
        return Ok(None);
    };
    let plain = normalize(&path);
    if ![real(&path)?, real(&plain)?, plain]
        .iter()
        .any(|p| is_settings(p))
    {
        return Ok(None);
    }
    let field = if ask.tool == "Write" {
        "content"
    } else {
        "new_string"
    };
    let text = ask
        .input
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{} 的 {field} 缺或不是字串", ask.tool))?;
    Ok(text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .find(|w| is_login_key(w))
        .map(|name| format!("{name} 會改 Claude Code 的連線位址、登入或代理，不能寫進設定檔")))
}

/// Claude Code 會讀的設定檔名。
pub(super) fn is_settings(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    (name.starts_with("settings") && name.ends_with(".json"))
        || name == "managed-settings.json"
        || name == ".mcp.json"
}

/// 會改連線位址、登入或代理的設定名字。沿用使用者既有名單，2026-12-22 抄；`guard_files.rs` 的 `login_settings_denied` 逐項釘住。
pub(super) fn is_login_key(word: &str) -> bool {
    let caps = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    };
    // `<head><中間_><tail>`，中間可以沒有。
    let framed = |head: &str, tails: &[&str]| {
        word.strip_prefix(head).is_some_and(|rest| {
            tails.iter().any(|t| {
                rest.strip_suffix(t)
                    .is_some_and(|mid| mid.is_empty() || (mid.ends_with('_') && caps(mid)))
            })
        })
    };
    framed("ANTHROPIC_", &["BASE_URL", "API_KEY", "AUTH_TOKEN"])
        || framed("OTEL_EXPORTER_OTLP_", &["ENDPOINT", "HEADERS"])
        || word
            .strip_prefix("CLAUDE_CODE_OAUTH_")
            .is_some_and(|rest| !rest.is_empty() && caps(rest))
        || [
            "ANTHROPIC_CUSTOM_HEADERS",
            "AWS_BEARER_TOKEN_BEDROCK",
            "apiKeyHelper",
            "awsAuthRefresh",
            "awsCredentialExport",
            "gcpAuthRefresh",
            "otelHeadersHelper",
        ]
        .contains(&word)
        || ["http_proxy", "https_proxy", "all_proxy"]
            .iter()
            .any(|p| word.eq_ignore_ascii_case(p))
}
