//! 這件工作改到 `.github/` 的哪些、改了什麼：指紋（比「跟你看過的那份一樣嗎」）、給卡片的內容、推上去了沒。
//! `.github/` 決定 GitHub 自動跑什麼，推上去、還沒合併就可能照新的跑，所以推之前要使用者看過同一份。
//!
//! 用的地方：取回算指紋與內容（`collect.rs`）；推的那支推之前比指紋（`outbound::push`）；放棄時不推沒推過的（`tidy.rs`）。
//!
//! 起點一律是跟主分支分岔的那一顆（`<main_ref>...HEAD`，同 `changed_paths`）：別人合進主分支、之後併進來的不算這件改的。
//! 例外是同一個檔主分支也改了別段、併進來：合起來那版的內容編號變了，會再問一次，卡上那個檔標 `main_too`。

use super::CI_DIR;
use crate::cmd_job::text::plain;
use crate::store::said::TextRow;
use crate::workspace::git::Git;
use crate::workspace::{REF_BASE, REF_MERGING, changed_paths, lossy, main_ref, read_ref};
use foreman_core::said::CI_FILES;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// 改動裡有這些字的行列給使用者留意（不分大小寫）：跟登入、金鑰、權限、會被外人觸發有關的常見字。
/// 只認得這幾個，卡上寫明「沒列出來不代表一定安全」；真的漏看過一次就把那個字加進來。
pub const HOT_WORDS: &[&str] = &[
    "secrets",
    "permissions",
    "id-token",
    "environment",
    "pull_request_target",
    "workflow_run",
    "self-hosted",
    "github_token",
    "github.token",
    "write-all",
    "credentials",
    "service_account",
    "workload_identity",
];
/// 留意的行最多列幾筆：一張卡看得完的量，其餘只寫還有幾行。常常列不完再放寬。
pub const MAX_HOT: usize = 20;
/// 留意的行一行最多幾個字：再長的多半是一整串編碼，看全文就好。
const HOT_CHARS: usize = 300;
/// 改動全文最多幾個位元組，跟網頁讀檔同一個上限（`web/files.rs`）。放不下的切在整行、寫還有幾行。
pub const MAX_DIFF: usize = 204_800;

/// 給卡片看的內容（存成 `texts` 的一列，`said::CI_FILES`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiNote {
    /// 這份內容的指紋（`fingerprint`）：兩個不一樣的改動長出同樣的字時（例如二進位檔），這一列的指紋才不會一樣。
    pub print: String,
    pub files: Vec<CiFile>,
    pub hot: Vec<CiHot>,
    /// 還有幾行留意的沒列。
    pub hot_more: usize,
    pub diff: String,
    /// 全文還有幾行放不下；0 是全部都在。
    pub cut_lines: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiFile {
    pub path: String,
    /// `added`、`changed`、`deleted`。
    pub what: String,
    pub add: u64,
    pub del: u64,
    /// 這件開始之後主分支也改過這個檔。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub main_too: bool,
    /// 圖片、壓縮檔這類（`git.rs` 的 `NOT_TEXT`）git 當成二進位、不列內容。全文放不下時那一行可能不在 `diff` 裡，卡片靠這欄說「有檔看不到內容」。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
}

/// 一行要留意的：哪個檔、第幾行（拿掉的是舊檔的行號）、原文、是不是拿掉的。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiHot {
    pub path: String,
    pub line: u64,
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

/// 一個改到的檔：檔名、新的權限、新的內容編號、怎麼了（`git diff --raw` 的那個字母）。
struct Raw {
    path: Vec<u8>,
    mode: String,
    blob: String,
    letter: char,
}

fn range(main: &str) -> String {
    format!("{}...HEAD", main_ref(main))
}

fn raw(control: &Path, main: &str) -> Result<Vec<Raw>, String> {
    let out = Git::local(control)
        .args(["diff", "--raw", "-z", "--no-renames", "--no-abbrev"])
        .arg(range(main))
        .args(["--", CI_DIR])
        .run()?;
    let rows = out.nul_split();
    rows.chunks(2)
        .map(|two| {
            let odd = || format!("git diff --raw 回了看不懂的東西：{}", lossy(&two[0]));
            let [head, path] = two else {
                return Err(odd());
            };
            // 「:舊權限 新權限 舊編號 新編號 字母」
            let head = lossy(head);
            let part: Vec<&str> = head.split(' ').collect();
            let (Some(mode), Some(blob), Some(letter)) = (
                part.get(1),
                part.get(3),
                part.get(4).and_then(|l| l.chars().next()),
            ) else {
                return Err(odd());
            };
            Ok(Raw {
                path: path.clone(),
                mode: mode.to_string(),
                blob: blob.to_string(),
                letter,
            })
        })
        .collect()
}

/// 改到 `.github/` 的那些檔現在的樣子算成一串碼；沒改到是空字串。刪掉的檔（權限、內容編號都是 0）也算進去。
pub fn fingerprint(control: &Path, main: &str) -> Result<String, String> {
    Ok(print_of(&raw(control, main)?))
}

fn print_of(files: &[Raw]) -> String {
    if files.is_empty() {
        return String::new();
    }
    let mut sha = Sha256::new();
    for f in files {
        sha.update(format!("{} {} ", f.mode, f.blob));
        sha.update(&f.path);
        sha.update([0]);
    }
    let out = sha.finalize();
    out.iter().map(|b| format!("{b:02x}")).collect()
}

/// 改到 `.github/` 的哪些檔。
pub fn paths(control: &Path, main: &str) -> Result<Vec<String>, String> {
    Ok(raw(control, main)?.iter().map(|f| lossy(&f.path)).collect())
}

/// 給卡片看的內容。
pub fn note(control: &Path, main: &str) -> Result<CiNote, String> {
    let files = raw(control, main)?;
    let theirs = main_changed(control, main)?;
    let mut out = CiNote {
        print: print_of(&files),
        files: Vec::new(),
        hot: Vec::new(),
        hot_more: 0,
        diff: String::new(),
        cut_lines: 0,
    };
    for f in &files {
        // `Git::content` 不看 repo 的 `.gitattributes`：寫 `-diff` 時 git 只說「二進位檔不同」，卡上就看不到改了什麼。
        let text = Git::content(control, &["diff"])
            .arg(range(main))
            .arg("--")
            .arg(OsStr::from_bytes(&f.path))
            .run()?
            .stdout;
        let path = lossy(&f.path);
        // NUL 在卡上看不到，換成看得見的字。
        let text = String::from_utf8_lossy(&text).replace('\0', "␀");
        let (add, del, binary) = read_diff(&text, &path, &mut out);
        out.files.push(CiFile {
            what: match f.letter {
                'A' => "added",
                'D' => "deleted",
                _ => "changed",
            }
            .to_string(),
            add,
            del,
            main_too: theirs.contains(&f.path),
            binary,
            path,
        });
    }
    Ok(out)
}

/// 這件開始之後，主分支上改過的 `.github/` 檔。
fn main_changed(control: &Path, main: &str) -> Result<Vec<Vec<u8>>, String> {
    let Some(base) = read_ref(control, REF_BASE)? else {
        return Ok(Vec::new());
    };
    let out = Git::local(control)
        .args(["diff", "--name-only", "-z", "--no-renames", &base])
        .arg(main_ref(main))
        .args(["--", CI_DIR])
        .run()?;
    Ok(out.nul_split())
}

/// 讀一個檔的改動：全文接進 `out.diff`（滿了就只數行）、挑出留意的行，回加了幾行、刪了幾行、是不是二進位檔。
/// 哪一行是內容照 `@@` 寫的行數數，不看開頭的字：內容自己也可能以 `--- `、`+++ ` 開頭。
fn read_diff(text: &str, path: &str, out: &mut CiNote) -> (u64, u64, bool) {
    let (mut add, mut del, mut binary) = (0, 0, false);
    // 這一段還剩幾行舊的、幾行新的，與下一行的行號。
    let (mut old_left, mut new_left, mut old_at, mut new_at) = (0u64, 0u64, 0u64, 0u64);
    for line in text.split_terminator('\n') {
        if out.cut_lines > 0 || out.diff.len() + line.len() + 1 > MAX_DIFF {
            out.cut_lines += 1;
        } else {
            out.diff.push_str(line);
            out.diff.push('\n');
        }
        if old_left == 0 && new_left == 0 {
            if let Some((o, n)) = hunk(line) {
                (old_at, old_left) = o;
                (new_at, new_left) = n;
            }
            binary |= line.starts_with("Binary files ") && line.ends_with(" differ");
            continue;
        }
        let (at, gone) = match line.as_bytes().first() {
            Some(b'+') => {
                add += 1;
                new_left = new_left.saturating_sub(1);
                new_at += 1;
                (new_at - 1, false)
            }
            Some(b'-') => {
                del += 1;
                old_left = old_left.saturating_sub(1);
                old_at += 1;
                (old_at - 1, true)
            }
            // 「\ No newline at end of file」不是內容。
            Some(b'\\') => continue,
            _ => {
                old_left = old_left.saturating_sub(1);
                new_left = new_left.saturating_sub(1);
                old_at += 1;
                new_at += 1;
                continue;
            }
        };
        let low = line.to_lowercase();
        if HOT_WORDS.iter().any(|w| low.contains(w)) {
            if out.hot.len() < MAX_HOT {
                out.hot.push(CiHot {
                    path: path.to_string(),
                    line: at,
                    text: line[1..].chars().take(HOT_CHARS).collect(),
                    gone,
                });
            } else {
                out.hot_more += 1;
            }
        }
    }
    (add, del, binary)
}

/// 一段的起點與行數。
type Span = (u64, u64);

/// 「@@ -舊起點,行數 +新起點,行數 @@」；行數沒寫是 1。
fn hunk(line: &str) -> Option<(Span, Span)> {
    let mut parts = line.strip_prefix("@@ -")?.split(' ');
    let read = |s: &str| -> Option<Span> {
        let (at, n) = s.split_once(',').unwrap_or((s, "1"));
        Some((at.parse().ok()?, n.parse().ok()?))
    };
    let old = read(parts.next()?)?;
    let new = read(parts.next()?.strip_prefix('+')?)?;
    Some((old, new))
}

/// 這條分支改到 `.github/`，而且推過的那一版（`pushed`，沒推過是 `None`）還沒有這些改動。
/// 只看分支最前面那顆的內容：接上舊份那顆只跟著歷史推上去，最前面沒有它的內容，GitHub 不會照它跑，刻意不擋。
/// 主分支併進來的別人的 `.github/` 不算：`changed_paths` 從分岔那點比；合到一半放棄時（`REF_MERGING` 還在）
/// 存的提交沒有接上主分支，分岔那點還是舊的，所以跟主分支那顆一樣的檔再扣掉。
pub fn not_yet_pushed(control: &Path, main: &str, pushed: Option<&str>) -> Result<bool, String> {
    let mut mine: Vec<String> = changed_paths(control, main)?
        .into_iter()
        .filter(|p| p.starts_with(CI_DIR))
        .collect();
    let merging = read_ref(control, REF_MERGING)?;
    for at in pushed.into_iter().chain(merging.as_deref()) {
        if mine.is_empty() {
            break;
        }
        // `--`：專案裡有檔名叫 HEAD 時，git 才知道這是版本不是檔。
        let out = Git::local(control)
            .args([
                "diff",
                "--name-only",
                "-z",
                "--no-renames",
                at,
                "HEAD",
                "--",
            ])
            .run()?;
        let differs: Vec<String> = (out.nul_split().iter())
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect();
        mine.retain(|p| differs.contains(p));
    }
    Ok(!mine.is_empty())
}

/// 沒看過所以不推時停下的原因。`asks` 是這件的步驟表有沒有「推上去前看一眼」那一關：有的送回去修就會走到，
/// 沒有的（照舊流程做的）網頁上只能拿掉或放棄，要留著得換到新版。
pub fn say_unseen(files: &[String], asks: bool, job: crate::store::JobId) -> String {
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let head = format!(
        "改到 {CI_DIR}（決定 GitHub 自動跑什麼的設定）：{}。推上去就可能照新的跑，你還沒看過，所以沒推。按〔放行重跑〕不算看過，會再停在這裡。",
        super::collect::names(&files)
    );
    if asks {
        return format!("{head}按〔送回去修〕、寫「照原樣再交一次」，就會走到給你看的那張卡。");
    }
    format!(
        "{head}不要這些改動：按〔送回去修〕，寫「拿掉 {CI_DIR} 的改動」。要留著：這件是照舊流程做的，沒有給你看的卡，要在終端機換到新版：foreman job switch {job} --seen <版本號> --to <新版> --back-to collect --why \"看 {CI_DIR} 的改動\"（版本號看 foreman job show {job}）。"
    )
}

/// 存著的那份給卡片的內容與它的指紋（`texts` 裡 `ci_files` 那一列）；沒有、讀不懂是 `None`。
pub fn stored(texts: &[TextRow]) -> Option<(&TextRow, CiNote)> {
    let row = texts.iter().find(|t| t.kind == CI_FILES)?;
    Some((row, serde_json::from_str(&row.body).ok()?))
}

/// `foreman job show` 停在推上去前看一眼時印的幾行。
pub fn lines(texts: &[TextRow]) -> Vec<String> {
    let mut out = vec![format!(
        "為什麼停：改到 {CI_DIR}（決定 GitHub 自動跑什麼的設定），還沒推，等你看過"
    )];
    for f in stored(texts).map(|(_, n)| n.files).unwrap_or_default() {
        let what = match f.what.as_str() {
            "added" => "新加",
            "deleted" => "刪掉",
            _ => "改了",
        };
        out.push(format!(
            "{what} {}（加 {} 行、刪 {} 行）",
            plain(&f.path),
            f.add,
            f.del
        ));
    }
    out.push("要它往下走：到新首頁這件的面板看過改動，按〔看過了，推上去〕（指令核准不收）".into());
    out
}
