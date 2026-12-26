//! PR 現在那一版（`at`）比使用者同意的那一版（`H`）多了什麼：只多了主分支的內容與「解衝突的那幾處」才回 `Some`，
//! 合併那關就能照先前的同意過（`store/grant.rs` 的 `conflict_agreed`）。等檢查那格判綠時叫（`wait_ci.rs`）。
//!
//! 不採信 AI 說改了哪裡：程式自己把 `H` 跟主分支重算一次怎麼合，衝突以外的每一個字都要跟算出來的一樣。
//! 任何一步不成立、讀不到、認不出來都回 `None`＝照舊停下等人按。順序：
//! 1. 專案登記過哪些檔算畫面（沒登記就不知道衝突的是不是畫面）；別人推的提交都在 `H` 的歷史裡（同意時就看得到）。
//! 2. 開一個全新的暫存 repo，把 PR 那一版從控制程式那份抓進來、主分支從專案登記的網址抓進來（`gather`）。
//! 3. `H` 是 `at` 的祖先；`M`（`at` 含到主分支的哪個提交）剛好一個。
//! 4. `merge_tree_plain(H, M)` 只有文字衝突、至少一個（`H` 早就有 `M` 時不會有衝突，也在這裡停）；衝突的檔沒有一個是畫面檔。
//! 5. 算出來的內容跟 `at` 比，變動的每一筆都是衝突的那幾個檔、只改內容、權限沒變。不開改名偵測。
//! 6. 每個衝突的檔逐行比（`only_in_hunks`）。
//!
//! 在暫存 repo 裡算，是因為專案的測試改得到控制程式那份的整個 `.git`：挪主分支的記號、換掉 `origin` 的網址、設自訂的合併工具、
//! 改「上一個是誰」的記號、把一個提交內容的檔換成別的（檔名不動，git 讀的時候不核對），都能讓算出來的樣子剛好跟夾帶的內容一樣。
//! 所以主分支不經過控制程式那份，提交內容用抓的、不用借的：git 收下時會重算每一份的編號，被換過的抓不進來。
//! 一次拿 `H` 跟最新的 `M` 比，不逐個提交往回走：連續衝突兩次、審完又在衝突處內修過、推之前壓成一個提交，都是同一種比法。
//!
//! 保護不到：衝突那幾處裡面寫得對不對。那靠自動檢查與審程式的 AI；這裡只限制新寫的字數。
//! 拿掉任何一步 `tests/github_since_agreed.rs` 會紅。

use super::super::workspace::collect::on_screen;
use super::super::workspace::open::NoMain;
use super::{Step, is_ancestor};
use crate::scratch::Scratch;
use crate::store::{OtherCommit, Project, Resolved};
use crate::workspace::git::Git;
use crate::workspace::main_ref;
use crate::workspace::merge_tree::merge_tree_plain;
use foreman_core::decide::ResolvedIn;
use std::collections::HashMap;
use std::path::Path;

/// 見檔頭。`Err` 只有抓不到主分支：照這一格原本連不上的方式等一輪再試。
pub(super) fn only_conflicts(
    control: &Path,
    project: &Project,
    agreed: &str,
    at: &str,
    others: &[OtherCommit],
) -> Result<Option<Resolved>, Step> {
    let Some(ui) = &project.ui_paths else {
        return Ok(None);
    };
    let Ok(clean) = Scratch::new("since-agreed") else {
        return Ok(None);
    };
    if !gather(clean.path(), control, project, at)? {
        return Ok(None);
    }
    // git 出錯也當成認不出來：停下等人按，跟沒有這一支時一樣。
    let main = main_ref(&project.branch);
    Ok(compare(clean.path(), &main, ui, agreed, at, others).unwrap_or(None))
}

/// 在空的 `repo` 開一個 repo，抓進 PR 那一版（連同它的歷史）與主分支現在那一版。PR 那一版抓不進來回 `false`；
/// `Err` 只有抓不到主分支。先抓 PR 那一版：主分支多半已經在裡面，連外只補差的那幾個提交。
fn gather(repo: &Path, control: &Path, project: &Project, at: &str) -> Result<bool, NoMain> {
    let got = Git::local(repo)
        .args(["init", "-q", "--bare", "--template=", "."])
        .run()
        .and_then(|_| {
            let from = std::path::absolute(control).map_err(|e| e.to_string())?;
            Git::local(repo)
                .args(["fetch", "-q", "--no-tags"])
                .arg(from)
                .arg(format!("{at}:refs/foreman/at"))
                .run()
        });
    if got.is_err() {
        return Ok(false);
    }
    // 照登記的網址，不照控制程式那份的 `origin`。沒遠端的是你本機的 repo（同 `workspace/mod.rs` 的 `origin_url`）。
    let url = project.remote.as_deref().unwrap_or(&project.path);
    let branch = &project.branch;
    Git::remote(repo)
        .args(["fetch", "-q", "--no-tags", url])
        .arg(format!("+refs/heads/{branch}:{}", main_ref(branch)))
        .run()
        .map_err(NoMain::Fetch)?;
    Ok(true)
}

fn compare(
    repo: &Path,
    main: &str,
    ui: &[String],
    agreed: &str,
    at: &str,
    others: &[OtherCommit],
) -> Result<Option<Resolved>, String> {
    if !is_ancestor(repo, agreed, at)? {
        return Ok(None);
    }
    for c in others {
        if !is_ancestor(repo, &c.sha, agreed)? {
            return Ok(None);
        }
    }
    let Some(from_main) = fork(repo, at, main)? else {
        return Ok(None);
    };
    let merged = merge_tree_plain(repo, agreed, &from_main)?;
    if !merged.other.is_empty() || merged.text.is_empty() || !on_screen(&merged.text, ui).is_empty()
    {
        return Ok(None);
    }
    if !only_these_files(repo, &merged.tree, at, &merged.text)? {
        return Ok(None);
    }
    // 分岔點不是剛好一個：算不出哪幾行是兩邊各自新加的。
    let Some(base) = fork(repo, agreed, &from_main)? else {
        return Ok(None);
    };
    let mut places = Vec::new();
    for path in &merged.text {
        let read = |rev: &str| blob(repo, rev, path);
        let sides = Sides {
            ours: &read(agreed)?,
            theirs: &read(&from_main)?,
            base: &read(&base)?,
        };
        let Some((n, lines)) = only_in_hunks(
            &read(&merged.tree)?,
            &read(at)?,
            &sides,
            (agreed, &from_main),
        ) else {
            return Ok(None);
        };
        places.push(ResolvedIn {
            path: path.clone(),
            n,
            lines,
        });
    }
    Ok(Some(Resolved {
        from: agreed.to_string(),
        at: at.to_string(),
        main: from_main,
        places,
    }))
}

/// 兩邊從哪裡分岔；不是剛好一個回 `None`。
fn fork(repo: &Path, a: &str, b: &str) -> Result<Option<String>, String> {
    let out = Git::local(repo)
        .args(["merge-base", "--all", a, b])
        .output()?;
    let text = out.line();
    let mut lines = text.lines();
    Ok(match (out.code, lines.next(), lines.next()) {
        (0, Some(one), None) => Some(one.to_string()),
        _ => None,
    })
}

/// 內容 `tree` 變成 `at` 只動到 `files` 裡的檔，每個都只改內容（沒有多檔、少檔、改權限）。
fn only_these_files(repo: &Path, tree: &str, at: &str, files: &[String]) -> Result<bool, String> {
    let out = Git::content(repo, &["diff-tree", "-r", "-z", "--raw"])
        .args([tree, at])
        .run()?;
    // 一筆兩段：`:舊權限 新權限 舊內容 新內容 種類`、路徑。
    Ok(out.nul_split().chunks(2).all(|row| {
        let [what, path] = row else {
            return false;
        };
        let what = String::from_utf8_lossy(what);
        let what: Vec<&str> = what.trim_start_matches(':').split(' ').collect();
        matches!(what.as_slice(), [old, new, _, _, "M"] if old == new)
            && files.iter().any(|f| f.as_bytes() == path.as_slice())
    }))
}

fn blob(repo: &Path, rev: &str, path: &str) -> Result<Vec<u8>, String> {
    let out = Git::local(repo)
        .args(["cat-file", "blob"])
        .arg(format!("{rev}:{path}"))
        .run()?;
    Ok(out.stdout)
}

/// 一個檔在兩邊與分岔點的內容。
struct Sides<'a> {
    ours: &'a [u8],
    theirs: &'a [u8],
    base: &'a [u8],
}

/// 一行去掉結尾的換行：認記號、數份數用，只差換行寫法的算同一行。固定段比的是原本的每一個位元組，不用它。
fn key(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

fn lines(text: &[u8]) -> Vec<&[u8]> {
    text.split_inclusive(|b| *b == b'\n').collect()
}

/// 不算空白有幾個字。
fn weight(line: &[u8]) -> usize {
    String::from_utf8_lossy(line)
        .chars()
        .filter(|c| !c.is_whitespace())
        .count()
}

/// `at` 比帶記號的 `merged` 只差在記號圍起來的那幾處：回（幾處, 那幾處解完共幾行），不是就回 `None`。
/// `(ours, theirs)` 是記號後面寫的兩個完整提交編號，不會跟檔裡本來的字混。
///
/// - 記號以外的（固定段）照順序整行出現：第一段貼齊開頭、最後一段貼齊結尾、中間的從左邊找第一個符合的。
/// - 固定段以外的行：同一行在整個檔的份數，不超過兩邊的份數加起來減分岔點的份數，是照抄的、不算新寫
///   （兩邊各加一個函式時，結尾的括號本來就要兩份）；其餘的字數（不算空白）不超過記號裡兩邊加起來。
fn only_in_hunks(
    merged: &[u8],
    at: &[u8],
    sides: &Sides,
    (ours, theirs): (&str, &str),
) -> Option<(u32, u32)> {
    let open = format!("<<<<<<< {ours}").into_bytes();
    let close = format!(">>>>>>> {theirs}").into_bytes();
    let mut fixed: Vec<Vec<&[u8]>> = vec![Vec::new()];
    let (mut inside, mut most) = (false, 0);
    for line in lines(merged) {
        match (inside, key(line)) {
            (false, l) if l == open => inside = true,
            (false, _) => fixed.last_mut()?.push(line),
            (true, l) if l == close => {
                inside = false;
                fixed.push(Vec::new());
            }
            // 三段式的記號（連分岔點的內容也列）：認不出來。
            (true, l) if l.starts_with(b"||||||| ") => return None,
            (true, b"=======") => {}
            (true, l) => most += weight(l),
        }
    }
    if inside || fixed.len() < 2 {
        return None;
    }
    let at = lines(at);
    // 記號還留著：沒解完。
    if at.iter().any(|l| key(l) == open || key(l) == close) {
        return None;
    }
    let (first, last) = (fixed.first()?, fixed.last()?);
    let end = at.len().checked_sub(last.len())?;
    let mut from = first.len();
    if from > end || at[..from] != first[..] || at[end..] != last[..] {
        return None;
    }
    let mut written = Vec::new();
    for part in &fixed[1..fixed.len() - 1] {
        let found =
            (from..=end.checked_sub(part.len())?).find(|i| at[*i..*i + part.len()] == part[..])?;
        written.extend_from_slice(&at[from..found]);
        from = found + part.len();
    }
    written.extend_from_slice(&at[from..end]);

    // 每一行還能照抄幾份。固定段先用掉它們的份數。
    let mut left: HashMap<&[u8], i64> = HashMap::new();
    for (text, by) in [
        (lines(sides.ours), 1),
        (lines(sides.theirs), 1),
        (lines(sides.base), -1),
        (fixed.concat(), -1),
    ] {
        for l in text {
            *left.entry(key(l)).or_default() += by;
        }
    }
    let mut new = 0;
    for line in &written {
        match left.get_mut(key(line)) {
            Some(n) if *n > 0 => *n -= 1,
            _ => new += weight(line),
        }
    }
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    (new <= most).then(|| (count(fixed.len() - 1), count(written.len())))
}
