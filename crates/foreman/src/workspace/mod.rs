//! 每件工作的兩份程式碼：AI 那份（AI 在裡面改）與控制程式那份（存提交、跑測試、推上 GitHub 都從這裡）。
//!
//! 位置都從資料檔算，路徑只在 `Places` 拼：
//! ```text
//! <資料檔名>-work/j12/      AI 那份（位置不變：對話照資料夾存，換了接不回）
//! <資料檔名>-repos/j12/     控制程式那份；歸屬看 AI 那份旁邊的 j12.owner（`watch.rs` 的 `prepare_work`），不另外放一個
//! ```
//! 控制程式那份裡記的位置（git 的 ref，不進資料檔）：
//! - `refs/foreman/base`：工作分支從主分支哪一顆開始；有它＝分支開好了。
//! - `refs/foreman/branch-done`：開分支那格第一次做完（AI 那份也換新了）；之後再走回開分支，AI 那份有沒取回的改動就留舊的。
//! - `refs/foreman/ai-head`、`refs/foreman/ai-tree`：AI 那份上次跟哪一顆提交、哪一份內容同步。
//! - `refs/foreman/entry/<格子名>-<第幾次進格>`：那次進格開始時 AI 那份的內容（工人取回時比對用，`worker/collect.rs` 的 `GitChanged`）。
//!
//! AI 那份是不可信的：只從控制程式那一側用 `--git-dir`、`--work-tree` 讀它（`Cmd::over`），不在它裡面下 git 指令，
//! 它自己 `.git` 裡的設定不會被執行。所有 git 指令走 `git.rs`。
//!
//! 刻意不處理：AI 跟使用者同一個帳號，故意的話改得到控制程式那份；這裡擋的是不小心的。

pub mod git;

use crate::store::JobId;
use git::Git;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};

pub const REF_BASE: &str = "refs/foreman/base";
pub const REF_AI_HEAD: &str = "refs/foreman/ai-head";
pub const REF_AI_TREE: &str = "refs/foreman/ai-tree";
/// 開分支那格做完過（第一次開分支、AI 那份換新都做完才記）。沒有它而 `base` 在＝第一次開分支做到一半被砍。
pub const REF_BRANCH_DONE: &str = "refs/foreman/branch-done";

/// 超過這個大小（位元組）的檔不帶走，取回那格算不過。50 MiB：GitHub 從這個大小開始警告、100 MiB 直接擋；
/// 再大的多半是下載的資料、模型、編譯產物。跟第一版取回（`collect.rs` 的 `MAX_COPY_BYTES`）同一個數字。
pub const MAX_FILE_BYTES: u64 = 50 * MIB;

const MIB: u64 = 1024 * 1024;

/// 二進位檔（圖片、壓縮檔）git 算 0 行，一個算這麼多行：只換一張圖也會送審（使用者 12-17 選甲）。
pub const BINARY_LINES: u64 = 100;

/// 兩份資料夾放哪。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// 放 AI 那份的上層（`<資料檔名>-work/`）。
    pub work: PathBuf,
    /// 放控制程式那份的上層（`<資料檔名>-repos/`）。
    pub repos: PathBuf,
}

impl Places {
    /// 從放 AI 那份的上層算：名字結尾的 `-work` 換成 `-repos`（沒有那個結尾就接在後面）。
    pub fn beside_work(work: &Path) -> Places {
        let name = work
            .file_name()
            .map(|n| n.as_bytes().to_vec())
            .unwrap_or_default();
        let stem = name.strip_suffix(b"-work").unwrap_or(&name).to_vec();
        let mut repos = stem;
        repos.extend_from_slice(b"-repos");
        Places {
            work: work.to_path_buf(),
            repos: work.with_file_name(OsString::from_vec(repos)),
        }
    }

    pub fn ai(&self, job: JobId) -> PathBuf {
        self.work.join(format!("j{job}"))
    }

    pub fn control(&self, job: JobId) -> PathBuf {
        self.repos.join(format!("j{job}"))
    }
}

/// 一次進格的 ref 名。
pub fn entry_ref(step: &str, entry: u32) -> String {
    format!("refs/foreman/entry/{step}-{entry}")
}

/// 控制程式那份的 `.git`。
pub fn git_dir(control: &Path) -> PathBuf {
    control.join(".git")
}

/// 看 AI 那份用的暫存清單檔（不動控制程式那份自己的）。
fn ai_index(control: &Path) -> PathBuf {
    git_dir(control).join("foreman-ai-index")
}

/// 從控制程式那一側看 AI 那份的 git 指令。
fn over(control: &Path, ai: &Path) -> git::Cmd {
    Git::local(control).over(&git_dir(control), ai, &ai_index(control))
}

/// 讀一個 ref 指到哪一顆；沒有回 `None`。
pub fn read_ref(control: &Path, name: &str) -> Result<Option<String>, String> {
    let out = Git::local(control)
        .args(["rev-parse", "--verify", "-q"])
        .arg(format!("{name}^{{object}}"))
        .output()?;
    Ok((out.code == 0).then(|| out.line()))
}

pub fn set_ref(control: &Path, name: &str, value: &str) -> Result<(), String> {
    Git::local(control)
        .args(["update-ref", name, value])
        .run()
        .map(|_| ())
}

/// 控制程式那份現在切在哪一顆。
pub fn head(control: &Path) -> Result<String, String> {
    Git::local(control)
        .args(["rev-parse", "--verify", "HEAD^{commit}"])
        .run()
        .map(|o| o.line())
}

/// 一顆提交的內容（tree）。
pub fn tree_of(control: &Path, commit: &str) -> Result<String, String> {
    Git::local(control)
        .args(["rev-parse", "--verify"])
        .arg(format!("{commit}^{{tree}}"))
        .run()
        .map(|o| o.line())
}

/// 一顆提交的上一顆；沒有回 `None`。
pub fn parent_of(control: &Path, commit: &str) -> Result<Option<String>, String> {
    let out = Git::local(control)
        .args(["rev-parse", "--verify", "-q"])
        .arg(format!("{commit}^1^{{commit}}"))
        .output()?;
    Ok((out.code == 0).then(|| out.line()))
}

/// 控制程式那份現在切在哪條分支；沒切在分支上回 `None`。
pub fn branch(control: &Path) -> Result<Option<String>, String> {
    let out = Git::local(control)
        .args(["symbolic-ref", "-q", "--short", "HEAD"])
        .output()?;
    Ok((out.code == 0).then(|| out.line()))
}

/// 取回時帶不走的檔。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stuck {
    /// 超過 `MAX_FILE_BYTES`。
    TooBig { path: String, bytes: u64 },
    /// 管道、socket、裝置這類特殊檔（git 會一聲不吭略過）。
    Special { path: String },
    /// 資料夾裡另開的 git repo（`git add` 會把它當子模組，整個失敗或只存一個指標）。
    NestedRepo { path: String },
}

impl Stuck {
    pub fn path(&self) -> &str {
        match self {
            Stuck::TooBig { path, .. } | Stuck::Special { path } | Stuck::NestedRepo { path } => {
                path
            }
        }
    }

    /// 給人看的一句。
    pub fn say(&self) -> String {
        match self {
            // 照 1024 換算：限制寫成「50 MB」，人看到的數字才對得上。
            // 無條件進位：只多 1 位元組也寫「51 MB」，不會出現「50 MB，超過 50 MB」。
            Stuck::TooBig { path, bytes } => format!(
                "{path}（{} MB，超過 {} MB）",
                bytes.div_ceil(MIB),
                MAX_FILE_BYTES / MIB
            ),
            Stuck::Special { path } => format!("{path}（管道、裝置這類特殊檔）"),
            Stuck::NestedRepo { path } => format!("{path}（裡面另開了一個 git repo）"),
        }
    }
}

/// AI 那份現在的內容：存成 git 的一份 tree，與帶不走的檔。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snap {
    pub tree: String,
    pub stuck: Vec<Stuck>,
}

/// 把 AI 那份現在的內容存進控制程式那份的 git（只存內容，不提交），回那份內容的編號與帶不走的檔。
/// 每次先 `read-tree` 回 `from`（上次同步的內容）：沿用上次的清單的話，後來才寫進 `.gitignore` 的檔還會被帶走。
/// 列出沒被忽略的新檔與改過、刪掉的檔；超過 50 MiB 的、裡面另有 git repo 的先排除並記下；自己走一遍資料夾找特殊檔
/// （跳過 `.git` 與被忽略的資料夾）；其餘的路徑列成清單送 `add -A`，不用排除的寫法。
pub fn snapshot(control: &Path, ai: &Path, from: &str) -> Result<Snap, String> {
    over(control, ai).args(["read-tree", from]).run()?;
    // 結束碼 1 是「有檔要更新」，正常。
    let refreshed = over(control, ai)
        .args(["update-index", "-q", "--refresh"])
        .output()?;
    if refreshed.code > 1 {
        return Err(format!(
            "git update-index 失敗：{}",
            refreshed.stderr.trim()
        ));
    }
    let changed = over(control, ai)
        .args(["diff-files", "-z", "--name-only"])
        .run()?
        .nul_split();
    let new = over(control, ai)
        .args(["ls-files", "-z", "-o", "--exclude-standard"])
        .run()?
        .nul_split();
    let mut stuck = Vec::new();
    let mut add: BTreeSet<Vec<u8>> = BTreeSet::new();
    let mut nested: BTreeSet<Vec<u8>> = BTreeSet::new();
    for path in changed.into_iter().chain(new) {
        if let Some(dir) = path.strip_suffix(b"/") {
            nested.insert(dir.to_vec());
            stuck.push(Stuck::NestedRepo { path: lossy(dir) });
            continue;
        }
        // 上層某一段現在不是資料夾（AI 把 `src/` 換成同名的檔或捷徑）：只送那一段，`add -A` 會把底下舊的記成刪除。
        // 直接送 `src/lib.rs` 的話，換成檔時看不到它、換成捷徑時 git 拒收，兩種都會一直卡在同一個錯。
        let path = not_a_dir_above(ai, &path)?.unwrap_or(path);
        if add.contains(&path) || stuck.iter().any(|s| s.path().as_bytes() == path.as_slice()) {
            continue;
        }
        let full = ai.join(os(&path));
        match std::fs::symlink_metadata(&full) {
            Ok(m) if m.is_file() && m.len() > MAX_FILE_BYTES => {
                stuck.push(Stuck::TooBig {
                    path: lossy(&path),
                    bytes: m.len(),
                });
                continue;
            }
            Ok(_) => {}
            // 刪掉的：照樣送 add -A，記成刪除。
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("看不到 {} 是什麼：{e}", full.display())),
        }
        add.insert(path);
    }
    for path in specials(control, ai, &nested)? {
        stuck.push(Stuck::Special { path: lossy(&path) });
    }
    if !add.is_empty() {
        let add: Vec<Vec<u8>> = add.into_iter().collect();
        over(control, ai).args(["add", "-A"]).paths(&add).run()?;
    }
    let tree = over(control, ai).arg("write-tree").run()?.line();
    stuck.sort_by(|a, b| a.path().cmp(b.path()));
    Ok(Snap { tree, stuck })
}

/// `path` 的上層（不含它自己）從最上面往下，第一段現在存在、卻不是資料夾的（檔、捷徑）；都是資料夾或不在回 `None`。
fn not_a_dir_above(ai: &Path, path: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let mut at = 0;
    while let Some(i) = path[at..].iter().position(|b| *b == b'/') {
        let up = &path[..at + i];
        let full = ai.join(os(up));
        match std::fs::symlink_metadata(&full) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Ok(Some(up.to_vec())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("看不到 {} 是什麼：{e}", full.display())),
        }
        at += i + 1;
    }
    Ok(None)
}

/// AI 那份裡沒被忽略的特殊檔（管道、socket、裝置）。跳過最上層的 `.git`、被忽略的資料夾、裡面另開的 repo。
fn specials(control: &Path, ai: &Path, nested: &BTreeSet<Vec<u8>>) -> Result<Vec<Vec<u8>>, String> {
    let ignored_dirs: BTreeSet<Vec<u8>> = over(control, ai)
        .args([
            "ls-files",
            "-z",
            "-o",
            "-i",
            "--exclude-standard",
            "--directory",
        ])
        .run()?
        .nul_split()
        .into_iter()
        .filter_map(|p| p.strip_suffix(b"/").map(<[u8]>::to_vec))
        .collect();
    let mut found = Vec::new();
    let mut todo: Vec<Vec<u8>> = vec![Vec::new()];
    while let Some(rel) = todo.pop() {
        let here = ai.join(os(&rel));
        let entries = match std::fs::read_dir(&here) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !rel.is_empty() => continue,
            Err(e) => return Err(format!("讀不了資料夾 {}：{e}", here.display())),
        };
        for entry in entries {
            let entry = entry.map_err(|e| format!("讀不了資料夾 {}：{e}", here.display()))?;
            let name = entry.file_name();
            let mut path = rel.clone();
            if !path.is_empty() {
                path.push(b'/');
            }
            path.extend_from_slice(name.as_bytes());
            let kind = match entry.file_type() {
                Ok(k) => k,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("看不到 {} 是什麼：{e}", entry.path().display())),
            };
            if kind.is_dir() {
                let skip = (rel.is_empty() && name.as_bytes() == b".git")
                    || ignored_dirs.contains(&path)
                    || nested.contains(&path);
                if !skip {
                    todo.push(path);
                }
            } else if kind.is_fifo()
                || kind.is_socket()
                || kind.is_block_device()
                || kind.is_char_device()
            {
                found.push(path);
            }
        }
    }
    if found.is_empty() {
        return Ok(found);
    }
    // 被 .gitignore 略過的特殊檔不算。
    let ignored: BTreeSet<Vec<u8>> = ignored_of(control, ai, &found)?.into_iter().collect();
    found.retain(|p| !ignored.contains(p));
    found.sort();
    Ok(found)
}

/// 這些路徑裡被 `.gitignore`（含使用者全域的那份，開資料夾時抄進 `.git/info/exclude`）略過的。
/// 已經在 git 裡的檔不算被略過（照暫存清單看，跟 `git add` 一樣）。
pub fn ignored_of(control: &Path, ai: &Path, paths: &[Vec<u8>]) -> Result<Vec<Vec<u8>>, String> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let mut input = Vec::new();
    for p in paths {
        input.extend_from_slice(p);
        input.push(0);
    }
    // 結束碼 1 是「一個都沒被略過」。
    let out = over(control, ai)
        .args(["check-ignore", "-z", "--stdin"])
        .names()
        .input(input)
        .output()?;
    if out.code > 1 {
        return Err(format!("git check-ignore 失敗：{}", out.stderr.trim()));
    }
    Ok(out.nul_split())
}

/// 兩份內容差在哪：每個改過的路徑與新增、改過、刪掉（只改權限的算改過）。
pub fn diff_trees(
    control: &Path,
    from: &str,
    to: &str,
) -> Result<Vec<(Vec<u8>, crate::worker::message::Change)>, String> {
    use crate::worker::message::Change;
    let out = Git::local(control)
        .args([
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--name-status",
            from,
            to,
        ])
        .run()?;
    let parts = out.nul_split();
    let mut rows = Vec::new();
    let mut it = parts.into_iter();
    while let (Some(status), Some(path)) = (it.next(), it.next()) {
        let change = match status.first() {
            Some(b'A') => Change::Added,
            Some(b'D') => Change::Deleted,
            _ => Change::Modified,
        };
        rows.push((path, change));
    }
    Ok(rows)
}

/// `tree` 裡有沒有這個路徑。
pub fn in_tree(control: &Path, tree: &str, path: &[u8]) -> Result<bool, String> {
    let out = Git::local(control)
        .args(["ls-tree", "-z", "--name-only", tree, "--"])
        .arg(os(path))
        .run()?;
    Ok(!out.stdout.is_empty())
}

/// AI 那份有沒有還沒取回的改動：照上次同步的內容（`ai-tree`，沒有就控制程式那份現在的提交）比，內容不一樣、
/// 或有帶不走的檔都算有。被 `.gitignore` 略過的（編譯結果）不算。AI 那份不在算沒有。
pub fn ai_has_unsaved(control: &Path, ai: &Path) -> Result<bool, String> {
    if std::fs::symlink_metadata(ai).is_err() {
        return Ok(false);
    }
    let synced = match read_ref(control, REF_AI_TREE)? {
        Some(t) => t,
        None => tree_of(control, &head(control)?)?,
    };
    let snap = snapshot(control, ai, &synced)?;
    Ok(snap.tree != synced || !snap.stuck.is_empty())
}

/// 把 AI 那份整個換新：從控制程式那份現在切的那條複製一份（不共用任何檔、不帶遠端），舊的搬開、新的換上去，
/// 記 `ai-head`、`ai-tree`。`keep_old`：舊的改名留著（裡面可能有還沒取回的），不刪。
/// 已知的浪費：`keep_old` 時被砍在新的換上去之後、記 ref 之前，重來會把剛換上的那份也改名留著，多占一份磁碟（不丟東西）。
/// 位置不變：對話照資料夾存，換了接不回。`tag` 分開同一件工作不同次的暫存名（用執行編號）。
/// 每個小步驟之間叫一次 `mark`（正式是空的；測試讓它在第 k 個回錯，模擬被砍）。
pub fn renew_ai(
    control: &Path,
    ai: &Path,
    tag: &str,
    keep_old: bool,
    mark: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    let parent = ai.parent().ok_or("AI 那份沒有上層資料夾")?;
    let name = ai.file_name().ok_or("AI 那份沒有名字")?.to_os_string();
    let with = |suffix: &str| {
        let mut n = name.clone();
        n.push(suffix);
        parent.join(n)
    };
    // 平常巡查起程式前已經建好（`watch.rs` 的 `prepare_work`）；自己再建一次，不靠別人先做。
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("建不了放 AI 那份的 {}：{e}", parent.display()))?;
    // 先前被砍留下的半份與要丟的舊份：都是自己的，刪掉。要留的舊份叫 `.old-`，不在這裡刪。
    remove_prefixed(parent, &with(".new-"))?;
    remove_prefixed(parent, &with(".drop-"))?;
    let fresh = with(&format!(".new-{tag}"));
    Git::local(parent)
        .args([
            "clone",
            "-q",
            "--template=",
            "--no-hardlinks",
            "--single-branch",
        ])
        .arg(control)
        .arg(&fresh)
        .run()?;
    mark("renew:clone")?;
    Git::local(&fresh)
        .args(["remote", "remove", "origin"])
        .run()?;
    mark("renew:remote")?;
    // 要丟的舊份先改名成 `.drop-`：刪之前被砍，下一次換新開頭會刪掉，不會一直留著佔磁碟。
    let old = if keep_old {
        with(&format!(".old-{}", crate::worker::run::now_ms()))
    } else {
        with(&format!(".drop-{tag}"))
    };
    if std::fs::symlink_metadata(ai).is_ok() {
        std::fs::rename(ai, &old)
            .map_err(|e| format!("舊的 AI 那份 {} 搬不開：{e}", ai.display()))?;
    }
    mark("renew:moved")?;
    std::fs::rename(&fresh, ai).map_err(|e| format!("新的 AI 那份換不上去：{e}"))?;
    mark("renew:placed")?;
    let head = head(control)?;
    let tree = tree_of(control, &head)?;
    set_ref(control, REF_AI_HEAD, &head)?;
    set_ref(control, REF_AI_TREE, &tree)?;
    mark("renew:refs")?;
    if !keep_old && std::fs::symlink_metadata(&old).is_ok() {
        std::fs::remove_dir_all(&old)
            .map_err(|e| format!("舊的 AI 那份 {} 刪不掉：{e}", old.display()))?;
    }
    Ok(())
}

/// 在原地把 AI 那份的檔變成 `tree` 的內容（含合到一半、帶衝突記號的），清掉多的檔與特殊檔，留被忽略的（編譯結果）。
/// 只動跟現在不一樣的檔：沒變的檔時間不動，不會整個重編。
pub fn put_back(control: &Path, ai: &Path, tree: &str) -> Result<(), String> {
    let now = snapshot(control, ai, tree)?;
    // 太大的檔沒進暫存清單（清單上還是 `tree` 的內容），下面的合併不會動它：先刪掉（擋在資料夾位置上的檔也是），
    // 合併完再把跟清單不一樣的檔照清單寫回。檔名不是 UTF-8 的刪不到（`path` 是換過字的），交給最後那一步寫回。
    let mut too_big = false;
    for s in &now.stuck {
        if let Stuck::TooBig { path, .. } = s {
            too_big = true;
            let full = ai.join(path);
            if let Err(e) = std::fs::remove_file(&full)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(format!("太大的檔 {} 刪不掉：{e}", full.display()));
            }
        }
    }
    // 現在的內容存在暫存清單裡、跟資料夾一致；兩份內容的合併只改差的那些檔。
    over(control, ai)
        .args(["read-tree", "-m", "-u"])
        .arg(&now.tree)
        .arg(tree)
        .run()
        .or_else(|_| {
            over(control, ai)
                .args(["read-tree", "-u", "--reset", tree])
                .run()
        })?;
    // 沒被忽略、清單上沒有的（太大的、另開的 repo）清掉；被忽略的留著。
    over(control, ai).args(["clean", "-ffdq"]).run()?;
    if too_big {
        // 合併之後清單就是 `tree`；資料夾裡跟清單不一樣的只剩上面那些（被刪掉的、刪不到的），照清單寫回。
        let refreshed = over(control, ai)
            .args(["update-index", "-q", "--refresh"])
            .output()?;
        if refreshed.code > 1 {
            return Err(format!(
                "git update-index 失敗：{}",
                refreshed.stderr.trim()
            ));
        }
        let differ = over(control, ai)
            .args(["diff-files", "-z", "--name-only"])
            .run()?
            .nul_split();
        if !differ.is_empty() {
            over(control, ai)
                .args(["checkout-index", "-f", "-q", "-z", "--stdin"])
                .input(differ.join(&b'\0'))
                .run()?;
        }
    }
    for s in now.stuck {
        if let Stuck::Special { path } = s {
            let full = ai.join(&path);
            if let Err(e) = std::fs::remove_file(&full)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(format!("特殊檔 {} 刪不掉：{e}", full.display()));
            }
        }
    }
    Ok(())
}

/// 刪掉 `prefix` 開頭的同層資料夾（先前被砍留下的半份）。
pub fn remove_prefixed(parent: &Path, prefix: &Path) -> Result<(), String> {
    let Some(start) = prefix.file_name().map(|n| n.as_bytes().to_vec()) else {
        return Ok(());
    };
    let entries = match std::fs::read_dir(parent) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("讀不了 {}：{e}", parent.display())),
    };
    for entry in entries.flatten() {
        if entry.file_name().as_bytes().starts_with(&start) {
            let path = entry.path();
            std::fs::remove_dir_all(&path)
                .map_err(|e| format!("先前留下的 {} 刪不掉：{e}", path.display()))?;
        }
    }
    Ok(())
}

pub fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn os(path: &[u8]) -> PathBuf {
    PathBuf::from(OsString::from_vec(path.to_vec()))
}
