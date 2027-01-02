//! 放棄的收尾「記下存好那一刻的樣子、滿一天再比」（`tidy.rs` 檔頭第 1、3 步與第二段）。
//! 每一份資料夾（AI 那份、控制程式那份、每一份 `.kept-` 舊份）各一格，加上存好的檔（`bundle_file`，別人看得到的專案才有）裡是哪一顆。
//! 比的時候整份相等才算沒動過，不逐項判。
//!
//! 一格記：
//! - 在不在。
//! - 內容：`snapshot` 出來的內容編號與量的時候拿哪一版當起點（`from`）；起點一起存、第二段照它量
//!   （「被 `.gitignore` 略過卻進了版控」的檔，起點不同會算出不同編號）。沒有控制程式那份時改成整個資料夾往裡走一遍。
//! - 帶不走的檔：太大的、特殊檔記名字、大小、修改時間；裡面另開的 git repo 往裡走一遍。
//! - git 的樣子：`.git/HEAD`、`refs/heads/*`、`refs/notes/*`、`refs/stash`（散的與 `packed-refs` 合起來）、`.git/logs/HEAD` 的長度與雜湊、
//!   `.git/worktrees/` 底下每一個的 `HEAD`。只讀 `.git` 裡的檔，不在 AI 那份下 git 指令。標籤、`refs/foreman/*`、`refs/remotes/*` 不比：
//!   平常的 `git fetch` 就會動它們，在這份做新提交一定會動到前面幾樣。
//!
//! 被 `.gitignore` 略過的檔不比（編譯結果、套件）：跟現在一樣不存，一天後跟著刪。

use crate::workspace::git::Git;
use crate::workspace::{Snap, Stuck, git_dir, snapshot};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// 記下的樣子的格式版本：改了欄位就加一，讀到不同的當成讀不懂（第二段會停下、不刪）。
const FORMAT: u32 = 1;
/// 存的時候 `move_head` 寫進操作紀錄的那句（`tidy.rs`）：控制程式那份的操作紀錄多出來的只有這種才算存的時候寫的。
pub const TIDY_LOG: &str = "foreman tidy";
/// AI 那份、控制程式那份在記下的樣子裡的名字（舊份用資料夾名）。
pub const AI: &str = "ai";
pub const CONTROL: &str = "control";

/// `<keep>.left.json` 的內容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftFile {
    pub format: u32,
    /// 這次放棄的時間（`OrderDropped::since`）：對不上是同一件又放棄一次。
    pub since: i64,
    /// 開始存之前量的。
    pub first: Shape,
    /// 存完核對過的；空的＝還沒存好。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<Shape>,
}

/// 整份樣子：每一份資料夾一格，加上存好的檔裡是哪一顆（這次放棄沒存成檔就空的；`left::measure` 一律填空的，由 `tidy.rs` 補）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shape {
    pub copies: Vec<Copy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
}

/// 一份資料夾。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copy {
    pub name: String,
    pub here: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<Content>,
    /// 沒有控制程式那份、`snapshot` 用不了時，整個資料夾走一遍的結果。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walk: Option<Walk>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub odd: Vec<Odd>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitLook>,
}

/// `snapshot` 的內容編號與起點。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    pub tree: String,
    pub from: String,
}

/// 往裡走一遍：檔數、總大小、最晚的修改時間（奈秒），加上每個檔的（路徑, 大小, 修改時間, 狀態改變時間）排好後的雜湊。
/// 只看檔與捷徑本身，不看資料夾的時間，不跟捷徑走。前三樣認不出改檔名、刪一個再放一個同大小的，所以另記清單的雜湊；
/// 狀態改變時間（`ctime`）寫內容、改名都會動，而且設不回去：`cp -p`、`touch -r` 把修改時間設回原樣也認得出來。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Walk {
    pub files: u64,
    pub bytes: u64,
    pub newest: i128,
    pub list: String,
}

/// 帶不走的檔。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Odd {
    /// 太大的、特殊檔：名字、大小、修改時間（奈秒）。
    File {
        path: String,
        bytes: u64,
        mtime: i128,
    },
    /// 裡面另開的 git repo。
    Nested { path: String, walk: Walk },
}

/// 只讀 `.git` 裡的檔得出的 git 樣子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitLook {
    /// `.git/HEAD` 的內容（去掉頭尾空白）。
    pub head: String,
    /// `refs/heads/*`、`refs/notes/*` 與 `refs/stash` 各指到哪（散的與 `packed-refs` 合起來）。
    pub refs: BTreeMap<String, String>,
    /// `.git/logs/HEAD` 的長度與雜湊。
    pub log_len: u64,
    pub log_hash: String,
    /// `.git/worktrees/` 底下每一個的名字與它的 `HEAD`。
    pub worktrees: BTreeMap<String, String>,
}

/// 存好的程式放哪：`<keep>.left.json`。
pub fn left_file(keep: &Path) -> PathBuf {
    with_suffix(keep, ".left.json")
}

pub(crate) fn with_suffix(keep: &Path, suffix: &str) -> PathBuf {
    let mut p = keep.as_os_str().to_os_string();
    p.push(suffix);
    PathBuf::from(p)
}

/// 讀記下的樣子：不在回 `None`，讀不懂回錯。
pub fn load(keep: &Path) -> Result<Option<LeftFile>, String> {
    let file = left_file(keep);
    let text = match std::fs::read(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{} 讀不到：{e}", file.display())),
    };
    let got: LeftFile =
        serde_json::from_slice(&text).map_err(|e| format!("{} 讀不懂：{e}", file.display()))?;
    if got.format != FORMAT {
        return Err(format!(
            "{} 是第 {} 版的格式，這支程式只讀第 {FORMAT} 版",
            file.display(),
            got.format
        ));
    }
    Ok(Some(got))
}

/// 寫記下的樣子：先寫暫存名再改名，放的資料夾只有自己讀得到（0700）。
pub fn save(keep: &Path, since: i64, first: Shape, left: Option<Shape>) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let file = left_file(keep);
    let dir = file.parent().ok_or("存好的檔沒有上層資料夾")?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("{} 建不了：{e}", dir.display()))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("{} 改不了權限：{e}", dir.display()))?;
    let body = LeftFile {
        format: FORMAT,
        since,
        first,
        left,
    };
    let text = serde_json::to_vec_pretty(&body).map_err(|e| e.to_string())?;
    let part = with_suffix(keep, ".left.json.part");
    std::fs::write(&part, text).map_err(|e| format!("{} 寫不進去：{e}", part.display()))?;
    std::fs::rename(&part, &file).map_err(|e| format!("{} 改名不了：{e}", file.display()))
}

/// 量的時候每一份拿哪一版當起點（`from`）：第二段照記下的；第一次量由呼叫的一方算（`tidy.rs`）。
pub struct Froms<'a> {
    pub ai: Option<String>,
    pub control: Option<String>,
    /// 舊份的起點照資料夾路徑算。
    pub kept: &'a dyn Fn(&Path) -> Result<String, String>,
    /// 第二段：照記下的每一格的 `from`（名字對得上就用它）。
    pub before: Option<&'a Shape>,
}

/// 量一次整份樣子（見檔頭）。`control` 不在（或不是 git 的資料夾）時，每一份都改成往裡走一遍。
pub fn measure(
    ai: &Path,
    control: &Path,
    kept: &[PathBuf],
    froms: &Froms,
) -> Result<Shape, String> {
    let has_control = git_dir(control).is_dir();
    let before = |name: &str| {
        froms
            .before
            .and_then(|b| b.copies.iter().find(|c| c.name == name))
            .and_then(|c| c.content.as_ref())
            .map(|c| c.from.clone())
    };
    let mut copies = Vec::new();
    let ai_from = before(AI).or_else(|| froms.ai.clone());
    copies.push(one(AI, ai, has_control.then_some(control), ai_from)?);
    let control_from = before(CONTROL).or_else(|| froms.control.clone());
    copies.push(one(
        CONTROL,
        control,
        has_control.then_some(control),
        control_from,
    )?);
    for k in kept {
        let name = k
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let from = match before(&name) {
            Some(f) => Some(f),
            None if has_control => Some((froms.kept)(k)?),
            None => None,
        };
        copies.push(one(&name, k, has_control.then_some(control), from)?);
    }
    Ok(Shape {
        copies,
        bundle: None,
    })
}

/// 量一份。`control` 有值時內容用 `snapshot`（起點 `from` 一定要有），沒有時往裡走一遍。
fn one(
    name: &str,
    dir: &Path,
    control: Option<&Path>,
    from: Option<String>,
) -> Result<Copy, String> {
    if std::fs::symlink_metadata(dir).is_err() {
        return Ok(Copy {
            name: name.to_string(),
            here: false,
            content: None,
            walk: None,
            odd: Vec::new(),
            git: None,
        });
    }
    let (content, walk, odd) = match control {
        Some(control) => {
            let from = from.ok_or_else(|| format!("{} 算不出拿哪一版當起點", dir.display()))?;
            let Snap { tree, stuck } = snapshot(control, dir, &from)?;
            let odd = stuck
                .iter()
                .map(|s| odd_of(dir, s))
                .collect::<Result<Vec<_>, _>>()?;
            (Some(Content { tree, from }), None, odd)
        }
        None => (None, Some(walk(dir)?), Vec::new()),
    };
    Ok(Copy {
        name: name.to_string(),
        here: true,
        content,
        walk,
        odd,
        git: git_look(dir)?,
    })
}

fn odd_of(dir: &Path, s: &Stuck) -> Result<Odd, String> {
    let full = dir.join(s.path());
    Ok(match s {
        Stuck::NestedRepo { path } => Odd::Nested {
            path: path.clone(),
            walk: walk(&full)?,
        },
        Stuck::TooBig { path, .. } | Stuck::Special { path } => {
            let m = std::fs::symlink_metadata(&full)
                .map_err(|e| format!("看不到 {} 是什麼：{e}", full.display()))?;
            Odd::File {
                path: path.clone(),
                bytes: m.len(),
                mtime: mtime(&m),
            }
        }
    })
}

fn mtime(m: &std::fs::Metadata) -> i128 {
    i128::from(m.mtime()) * 1_000_000_000 + i128::from(m.mtime_nsec())
}

/// 往裡走一遍（見 `Walk`）。略過另開的 repo 自己的 `.git/index`：只下 `git status` 就會變。打不開的資料夾回錯。
pub fn walk(dir: &Path) -> Result<Walk, String> {
    let mut w = Walk::default();
    let mut list: Vec<(Vec<u8>, u64, i128, i128)> = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let entries = std::fs::read_dir(&d).map_err(|e| format!("打不開 {}：{e}", d.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("讀不了 {}：{e}", d.display()))?;
            let path = entry.path();
            let m = std::fs::symlink_metadata(&path)
                .map_err(|e| format!("看不到 {} 是什麼：{e}", path.display()))?;
            if m.is_dir() {
                todo.push(path);
                continue;
            }
            if entry.file_name() == "index" && d.file_name().is_some_and(|n| n == ".git") {
                continue;
            }
            w.files += 1;
            w.bytes = w.bytes.saturating_add(m.len());
            w.newest = w.newest.max(mtime(&m));
            let rel = path.strip_prefix(dir).unwrap_or(&path);
            let changed = i128::from(m.ctime()) * 1_000_000_000 + i128::from(m.ctime_nsec());
            list.push((
                rel.as_os_str().as_bytes().to_vec(),
                m.len(),
                mtime(&m),
                changed,
            ));
        }
    }
    list.sort();
    let mut all = Vec::new();
    for (rel, bytes, at, changed) in &list {
        all.extend_from_slice(rel);
        all.push(0);
        all.extend_from_slice(&bytes.to_le_bytes());
        all.extend_from_slice(&at.to_le_bytes());
        all.extend_from_slice(&changed.to_le_bytes());
    }
    w.list = hash(&all);
    Ok(w)
}

/// 只讀 `.git` 裡的檔得出 git 的樣子；沒有 `.git` 資料夾回 `None`。
pub fn git_look(dir: &Path) -> Result<Option<GitLook>, String> {
    let git = dir.join(".git");
    if !std::fs::symlink_metadata(&git).is_ok_and(|m| m.is_dir()) {
        return Ok(None);
    }
    let read = |p: &Path| -> Result<Option<Vec<u8>>, String> {
        match std::fs::read(p) {
            Ok(t) => Ok(Some(t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("讀不到 {}：{e}", p.display())),
        }
    };
    let text = |b: Option<Vec<u8>>| {
        String::from_utf8_lossy(&b.unwrap_or_default())
            .trim()
            .to_string()
    };
    let head = text(read(&git.join("HEAD"))?);
    let mut refs = BTreeMap::new();
    if let Some(packed) = read(&git.join("packed-refs"))? {
        for line in String::from_utf8_lossy(&packed).lines() {
            if let Some((sha, name)) = line.split_once(' ')
                && kept_ref(name)
            {
                refs.insert(name.to_string(), sha.to_string());
            }
        }
    }
    loose_refs(&git, "refs/heads", &mut refs)?;
    loose_refs(&git, "refs/notes", &mut refs)?;
    if let Some(stash) = read(&git.join("refs/stash"))? {
        refs.insert("refs/stash".to_string(), text(Some(stash)));
    }
    let log = read(&git.join("logs/HEAD"))?.unwrap_or_default();
    let mut worktrees = BTreeMap::new();
    let wt = git.join("worktrees");
    if wt.is_dir() {
        let entries =
            std::fs::read_dir(&wt).map_err(|e| format!("打不開 {}：{e}", wt.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("讀不了 {}：{e}", wt.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            worktrees.insert(name, text(read(&entry.path().join("HEAD"))?));
        }
    }
    Ok(Some(GitLook {
        head,
        refs,
        log_len: log.len() as u64,
        log_hash: hash(&log),
        worktrees,
    }))
}

fn kept_ref(name: &str) -> bool {
    name.starts_with("refs/heads/") || name.starts_with("refs/notes/") || name == "refs/stash"
}

/// `refs/heads`、`refs/notes` 底下散的記號（不跟捷徑走）。
fn loose_refs(git: &Path, under: &str, refs: &mut BTreeMap<String, String>) -> Result<(), String> {
    let mut todo = vec![under.to_string()];
    while let Some(rel) = todo.pop() {
        let full = git.join(&rel);
        let entries = match std::fs::read_dir(&full) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("打不開 {}：{e}", full.display())),
        };
        for entry in entries {
            let entry = entry.map_err(|e| format!("讀不了 {}：{e}", full.display()))?;
            let name = format!("{rel}/{}", entry.file_name().to_string_lossy());
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() {
                todo.push(name);
            } else {
                let t = std::fs::read(entry.path()).map_err(|e| format!("讀不到 {name}：{e}"))?;
                refs.insert(name, String::from_utf8_lossy(&t).trim().to_string());
            }
        }
    }
    Ok(())
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 控制程式那份的操作紀錄：比 `first` 記的多出來的每一行都是存的時候 `move_head` 寫的，回 `true`。
/// 前面那段跟 `first` 不一樣（有人改過紀錄）、多出別的行都回 `false`。
pub fn only_tidy_lines(control: &Path, first: &GitLook) -> Result<bool, String> {
    let log = std::fs::read(control.join(".git/logs/HEAD"))
        .map_err(|e| format!("讀不到控制程式那份的操作紀錄：{e}"))?;
    let len = usize::try_from(first.log_len).unwrap_or(usize::MAX);
    let Some((head, rest)) = (len <= log.len()).then(|| log.split_at(len)) else {
        return Ok(false);
    };
    if hash(head) != first.log_hash {
        return Ok(false);
    }
    Ok(String::from_utf8_lossy(rest)
        .lines()
        .all(|l| l.split_once('\t').is_some_and(|(_, msg)| msg == TIDY_LOG)))
}

impl Shape {
    pub fn copy(&self, name: &str) -> Option<&Copy> {
        self.copies.iter().find(|c| c.name == name)
    }

    pub fn copy_mut(&mut self, name: &str) -> Option<&mut Copy> {
        self.copies.iter_mut().find(|c| c.name == name)
    }

    /// 這一份記的是「在」。
    pub fn here(&self, name: &str) -> bool {
        self.copy(name).is_some_and(|c| c.here)
    }
}

/// 兩份樣子哪裡不一樣，給人看的幾句（`was` 是記下的，`now` 是剛量的）。相等回空的。
/// 檔用 `git diff-tree --name-only` 比兩個內容編號，最多列 5 個；往裡走一遍量的列不出是哪個檔，寫檔數變化。
pub fn differ(control: &Path, was: &Shape, now: &Shape) -> Vec<String> {
    let mut out = Vec::new();
    let mut names: Vec<&str> = was.copies.iter().map(|c| c.name.as_str()).collect();
    for c in &now.copies {
        if !names.contains(&c.name.as_str()) {
            names.push(&c.name);
        }
    }
    for name in names {
        let label = label(name);
        match (was.copy(name), now.copy(name)) {
            (Some(a), Some(b)) if a == b => {}
            (Some(a), Some(b)) if a.here && !b.here => out.push(format!("{label}不見了")),
            (Some(a), Some(b)) if !a.here && b.here => {
                out.push(format!("多了{}", label.trim_end()))
            }
            (Some(a), Some(b)) => out.push(format!("{label}{}", one_differ(control, a, b))),
            (None, Some(b)) if b.here => out.push(format!("多了{}", label.trim_end())),
            (Some(a), None) if a.here => out.push(format!("{label}不見了")),
            _ => {}
        }
    }
    if was.bundle != now.bundle {
        out.push("存好的檔不見了、壞了，或裡面不是存好的那一顆".to_string());
    }
    out
}

fn label(name: &str) -> String {
    match name {
        AI => "AI 那份".to_string(),
        CONTROL => "foreman 那份".to_string(),
        // 後面接中文時隔開名字；「多了…」後面直接接逗號，那兩處去掉尾巴的空格。
        other => format!("舊份 {other} "),
    }
}

/// 同一份兩次量的哪裡不一樣。
fn one_differ(control: &Path, a: &Copy, b: &Copy) -> String {
    let mut said = Vec::new();
    match (&a.content, &b.content) {
        (Some(x), Some(y)) if x.tree != y.tree => {
            said.push(files_differ(control, &x.tree, &y.tree))
        }
        _ => {}
    }
    if let (Some(x), Some(y)) = (&a.walk, &b.walk)
        && x != y
    {
        said.push(if x.files == y.files {
            "有檔改過或改了名".to_string()
        } else {
            format!("檔數從 {} 變成 {}", x.files, y.files)
        });
    }
    if a.odd != b.odd {
        said.push("帶不走的檔（太大的、另開的 repo）有變動".to_string());
    }
    match (&a.git, &b.git) {
        (Some(x), Some(y)) if x != y => said.push(git_differ(x, y)),
        (None, Some(_)) => said.push("多了 .git".to_string()),
        (Some(_), None) => said.push("少了 .git".to_string()),
        _ => {}
    }
    if said.is_empty() {
        said.push("有變動".to_string());
    }
    said.join("、")
}

fn files_differ(control: &Path, a: &str, b: &str) -> String {
    let out = Git::local(control)
        .args(["diff-tree", "-r", "--name-only", "--no-renames", a, b, "--"])
        .run();
    let Ok(out) = out else {
        return "有檔改過".to_string();
    };
    let files: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect();
    if files.is_empty() {
        return "有檔改過".to_string();
    }
    let shown = files.iter().take(5).cloned().collect::<Vec<_>>().join("、");
    if files.len() > 5 {
        format!("改了 {shown}，另外 {} 個", files.len() - 5)
    } else {
        format!("改了 {shown}")
    }
}

fn git_differ(a: &GitLook, b: &GitLook) -> String {
    let mut said = Vec::new();
    if a.head != b.head {
        said.push("切到別的分支或版本".to_string());
    }
    for (name, sha) in &b.refs {
        let short = name.strip_prefix("refs/heads/").unwrap_or(name);
        match a.refs.get(name) {
            None if name == "refs/stash" => said.push("多了 git stash".to_string()),
            None if name.starts_with("refs/notes/") => {
                said.push("多了筆記（git notes）".to_string())
            }
            None => said.push(format!("多了分支 {short}")),
            Some(old) if old != sha && name.starts_with("refs/notes/") => {
                said.push("筆記（git notes）動過".to_string());
            }
            Some(old) if old != sha => said.push(format!("分支 {short} 動過")),
            Some(_) => {}
        }
    }
    for name in a.refs.keys() {
        if !b.refs.contains_key(name) {
            if name.starts_with("refs/notes/") {
                said.push("少了筆記（git notes）".to_string());
                continue;
            }
            let short = name.strip_prefix("refs/heads/").unwrap_or(name);
            said.push(format!("少了 {short}"));
        }
    }
    if a.worktrees != b.worktrees {
        said.push("另開的工作資料夾（git worktree）有變動".to_string());
    }
    if said.is_empty() {
        said.push("有新的 git 動作".to_string());
    }
    said.join("、")
}

/// 一個存好的檔（`git bundle`）裡那一條分支指到哪一顆（`git bundle list-heads` 唯一那一行）；檔不在、讀不出、不止一行都回 `None`。
/// 在 `control` 裡下指令（不在 AI 那份）。
pub fn bundle_head(control: &Path, bundle: &Path) -> Option<String> {
    if !bundle.is_file() {
        return None;
    }
    let out = Git::local(control)
        .args(["bundle", "list-heads"])
        .arg(bundle)
        .output()
        .ok()?;
    if out.code != 0 {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let (sha, name) = lines.next()?.split_once(' ')?;
    let sane = sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit());
    (lines.next().is_none() && sane && name.starts_with("refs/heads/")).then(|| sha.to_string())
}

/// 存好的檔記進 `Shape.bundle` 的樣子：「裡面那一顆 整個檔的 SHA-256」。只記那一顆不夠：檔壞在檔頭後面照樣讀得出那一顆
/// （`git bundle verify` 也只看檔頭），整個檔的雜湊才認得出來。讀不到回 `None`。
pub fn bundle_seal(control: &Path, bundle: &Path) -> Option<String> {
    let head = bundle_head(control, bundle)?;
    // 邊讀邊算：AI 提交過大檔時打包檔可能有幾百 MB，不整份放進記憶體。
    let mut file = std::fs::File::open(bundle).ok()?;
    let sha = crate::backup::pump(&mut file, &mut std::io::sink()).ok()?;
    Some(format!("{head} {sha}"))
}

/// 這次放棄存好的檔（`<keep>-<放棄的時間>.bundle`）：同一件再放棄一次是另一個檔，不會蓋掉上一次的。
pub fn bundle_file(keep: &Path, since: i64) -> PathBuf {
    with_suffix(keep, &format!("-{since}.bundle"))
}

/// 這一份資料夾在不在（捷徑也算在）。
pub fn present(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}
