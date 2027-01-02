//! 每件工作的兩份程式碼：AI 那份（AI 在裡面改）與控制程式那份（存提交、跑測試、推上 GitHub 都從這裡）。
//!
//! 位置都從資料檔算，路徑只在 `Places` 拼（`.build-trash` 例外，在 `build_sweep.rs`）：
//! ```text
//! <資料檔名>-work/j12/      AI 那份（位置不變：對話照資料夾存，換了接不回）
//! <資料檔名>-repos/j12.checking  跑專案的測試之前記的分支與記號，還原完就刪
//! <資料檔名>-repos/j12/     控制程式那份；歸屬看 AI 那份旁邊的 j12.owner（`watch.rs` 的 `prepare_work`），不另外放一個
//! 上面兩個上層各有一個 .build-trash/  停著等你太久、搬過來等著刪的編譯結果（`build_sweep.rs`），刪完是空的
//! ```
//! 控制程式那份裡記的位置（git 的 ref，不進資料檔）：
//! - `refs/foreman/base`：工作分支從主分支哪一顆開始；有它＝分支開好了。
//! - `refs/remotes/origin/<主分支>`（`main_ref`）：主分支上次抓到哪。這兩個是比對的起點，算行數、查金鑰、挑檢查腳本之前一律先重抓
//!   主分支、校正起點（`open.rs` 的 `fetch_main_and_settle`）。
//! - `refs/foreman/branch-done`：開分支那格第一次做完（AI 那份也換新了）；之後再走回開分支，AI 那份有沒取回的改動就留舊的。
//! - `refs/foreman/ai-head`、`refs/foreman/ai-tree`：AI 那份上次跟哪一顆提交、哪一份內容同步。
//! - `refs/foreman/carried`：合併那格自己把主分支併進來做出的那個提交（沒衝突、AI 沒動手）；做過、還沒推被砍，重來認得出來。
//! - `refs/foreman/merging`：等檢查或合併那格遇到文字衝突時，主分支那個提交；取回（`collect.rs`）先確認
//!   `ai-tree` 真的是這兩版合起來的內容，才把它當第二個上一個提交，存好才刪。跟 `ai-head`、`ai-tree` 一起換的都用 `swap_refs` 一次寫。
//! - `refs/foreman/placing`：正在把 AI 那份換成帶衝突記號的內容、或換回來；換完就刪。它在的時候 AI 那份沒有要留的東西，
//!   內容也可能只換了一半：暫停的卡不帶那一份（`paused_work.rs`），下一個 AI 開始前先換完（`worker/collect.rs`）。
//! - `refs/foreman/handing`：等檢查那格把衝突交給 AI 之前，這份原本在哪個提交；交到一半被砍，重來照它退回（`wait_conflict.rs`）。
//! - `refs/foreman/handing-taken`：記 `handing` 時 `taken` 原本是哪一個，退回時一起還原；只有 `handing` 在的時候才看，平常留著沒關係。
//! - `refs/foreman/collected`：取回那格最後一次過的時候在哪個提交，在它歷史裡的別人的提交都算審過（`github/others.rs`）。
//!   推分支那格把沒推的壓成一顆時跟著換（`push.rs`）；壓到一半被砍、接著送回去修時，取回開始前補完那一步也會換。
//!   只有會收別人提交的表（`github::takes_in`）記；不會收的表在等檢查那格刪掉它。
//! - `refs/foreman/taken`：最後一次帶進來的別人的提交是哪一個（直接收的記 PR 那一版），含解衝突、併主分支帶進來的，不分表都記；
//!   推分支那格靠它認出「收進來又被拿掉」。
//! - `refs/foreman/paused-work`：暫停時要給使用者抓的那一顆（AI 改到一半的也在裡面）；只有 `paused_work.rs` 寫，工作接著走不看它。
//! - `refs/foreman/lent/<n>`、`refs/foreman/dropped/<n>`：編輯器第 n 次拿走時整理好的內容、不改了時另存的內容（`cmd_job/loan.rs`）。
//!   工作接著走不看它們；收尾與備份照樣帶著（都接在控制程式那份的歷史後面，備份不會多包整個專案）。
//! - `refs/foreman/entry/<格子名>-<第幾次進格>`：那次進格開始時 AI 那份的內容（工人取回時比對用，`worker/collect.rs` 的 `GitChanged`）。
//!
//! 專案的測試碰得到這一份：跑之前把分支與上面全部的記號記在旁邊的 `j12.checking`（檔），跑完或下次接著做時照它還原
//! （`engine/program/workspace/rerun_mark.rs`）。多一個記號不用另外登記；`handing` 跑檢查時不該在，跑之前先收掉。
//!
//! AI 那份是不可信的：只從控制程式那一側用 `--git-dir`、`--work-tree` 讀它（`Cmd::over`），不在它裡面下 git 指令，
//! 它自己 `.git` 裡的設定不會被執行。所有 git 指令走 `git.rs`。
//!
//! AI 用讀寫檔工具、或直接下指令都改不到控制程式那份（位置列在 `guard/machine.rs`；用 git 改的由 `guard/github.rs` 的 `git-control-copy` 擋）。
//! 刻意不處理：AI 跟使用者同一個帳號，先寫成程式再去執行還是改得到。

pub mod git;
pub mod merge_tree;
pub mod own_config;

use crate::engine::program::workspace::rerun_mark;
use crate::store::JobId;
use git::Git;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 登記的檢查腳本跟主分支不一樣時，主分支那版放在它旁邊跑，檔名用這個開頭（`run_checks.rs` 的 `Placed`）。
pub const MAIN_SCRIPT: &str = ".foreman-main-";

pub const REF_BASE: &str = "refs/foreman/base";
pub const REF_AI_HEAD: &str = "refs/foreman/ai-head";
pub const REF_AI_TREE: &str = "refs/foreman/ai-tree";
/// 開分支那格做完過（第一次開分支、AI 那份換新都做完才記）。沒有它而 `base` 在＝第一次開分支做到一半被砍。
pub const REF_BRANCH_DONE: &str = "refs/foreman/branch-done";
/// 合併那格自己併主分支做出的提交（見檔頭）。
pub const REF_CARRIED: &str = "refs/foreman/carried";
/// 跟主分支文字衝突、交給 AI 解時，主分支那個提交（見檔頭）。
pub const REF_MERGING: &str = "refs/foreman/merging";
/// 正在換 AI 那份的檔（見檔頭）。
pub const REF_PLACING: &str = "refs/foreman/placing";

/// 等檢查那格把衝突交給 AI 之前，控制程式那份原本在哪個提交（見檔頭）。
pub const REF_HANDING: &str = "refs/foreman/handing";
/// 同一時間 `REF_TAKEN` 原本是哪一個（見檔頭）。
pub const REF_HANDING_TAKEN: &str = "refs/foreman/handing-taken";
/// 取回那格最後一次過的時候，控制程式那份在哪個提交；只有會收別人提交的表才記（見檔頭）。
pub const REF_COLLECTED: &str = "refs/foreman/collected";
/// 最後一次帶進來的別人的提交是哪一個（直接收的記 PR 那一版），不分表都記；推之前看它還在不在 PR（見檔頭）。
pub const REF_TAKEN: &str = "refs/foreman/taken";
/// 編輯器第 n 次拿走時整理好的 AI 那份（`refs/foreman/lent/<n>`，`cmd_job/loan.rs`）：提交接在控制程式那份的 HEAD 後面，
/// 說明裡記 stash 紀錄幾行、帶不走的檔。交還比它判有沒有改到，不改了還原成它。
pub const REF_LENT: &str = "refs/foreman/lent";
/// 不改了時另存的內容（`refs/foreman/dropped/<n>`）：第一份接在 `lent/<n>` 後面，再存接在上一份後面。
pub const REF_DROPPED: &str = "refs/foreman/dropped";
/// 拿到編輯器改的指令與放棄的收尾共用的檔案鎖，放在控制程式那份的 `.git` 裡。
/// 副檔名不能是 `.lock`：`git.rs` 的 `clear_locks` 會刪掉 `.git` 底下所有 `.lock`，整理到一半就把自己的鎖刪了。
pub const LOAN_LOCK: &str = "foreman-loan.flock";
/// 暫停時要給使用者抓的那一顆（見檔頭）。
pub const REF_PAUSED_WORK: &str = "refs/foreman/paused-work";

/// 超過這個大小（位元組）的檔不帶走，取回那格算不過。50 MiB：GitHub 從這個大小開始警告、100 MiB 直接擋；
/// 再大的多半是下載的資料、模型、編譯產物。跟第一版取回（`collect.rs` 的 `MAX_COPY_BYTES`）同一個數字。
pub const MAX_FILE_BYTES: u64 = 50 * MIB;

const MIB: u64 = 1024 * 1024;

/// 二進位檔（圖片、壓縮檔，`git.rs` 的 `NOT_TEXT`）git 算 0 行，一個算這麼多行：只換一張圖也會送審（使用者 12-17 選甲）。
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

    /// 放棄的工作存好的檔放哪（`<資料檔名>-dropped/`，同 `repos` 的算法）：資料夾刪了之後還留著，不自動清。
    pub fn dropped(&self) -> PathBuf {
        let name = self
            .work
            .file_name()
            .map(|n| n.as_bytes().to_vec())
            .unwrap_or_default();
        let mut stem = name.strip_suffix(b"-work").unwrap_or(&name).to_vec();
        stem.extend_from_slice(b"-dropped");
        self.work.with_file_name(OsString::from_vec(stem))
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
    let out = rev_parse(control, name).output()?;
    Ok((out.code == 0).then(|| out.line()))
}

fn rev_parse(control: &Path, name: &str) -> git::Cmd {
    Git::local(control)
        .args(["rev-parse", "--verify", "-q"])
        .arg(format!("{name}^{{object}}"))
}

/// `read_ref_soon` 最多等多久。平常幾毫秒；機器很忙時起一支程式可能慢到一兩秒，留五倍以上，免得誤停好的工作。
/// 常看到「超過 10 秒沒回」而那份 `.git` 沒問題時再放寬。
const SOON: Duration = Duration::from_secs(10);

/// `read_ref_soon` 的兩種錯。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefError {
    /// 等太久砍掉了，或 git 說讀不了：多半是 `.git` 裡的檔被換掉，再試也一樣。
    Stuck(String),
    Other(String),
}

/// 同 `read_ref`，但有時限，給巡查那條執行緒用：AI 改得到控制程式那份的 `.git`，把設定換成管道的話 git 會一直等，
/// 整個控制程式跟著停。工人每一格第一個碰 `.git` 的指令也用它（`worker/collect.rs` 的 `GitChanged`）：AI 格子多半沒有時限、
/// 要等另一個 AI 每做滿 90 分鐘來看一次才停。其他地方用 `read_ref`。
pub fn read_ref_soon(control: &Path, name: &str) -> Result<Option<String>, RefError> {
    let out = rev_parse(control, name)
        .within(SOON)
        .output()
        .map_err(RefError::Other)?;
    if out.code == git::STUCK {
        return Err(RefError::Stuck(format!(
            "{}（看 {}/.git 裡有沒有檔被換掉）",
            out.stderr,
            control.display()
        )));
    }
    match out.code {
        0 => Ok(Some(out.line())),
        // `-q` 時沒有這個 ref 是 1、什麼都不印；其他（多半 128：設定讀不懂）是 git 自己做不下去。
        1 => Ok(None),
        _ => Err(RefError::Stuck(format!(
            "讀不了 {}/.git：{}",
            control.display(),
            out.stderr.trim()
        ))),
    }
}

impl From<RefError> for String {
    fn from(e: RefError) -> String {
        match e {
            RefError::Stuck(why) | RefError::Other(why) => why,
        }
    }
}

pub fn set_ref(control: &Path, name: &str, value: &str) -> Result<(), String> {
    Git::local(control)
        .args(["update-ref", name, value])
        .run()
        .map(|_| ())
}

/// 幾個 ref 一次換完、刪完（沒有的，刪了也算過）：分開寫的話，被停在中間時幾個記號對不上。
/// `sets` 的值可以接「空格＋舊值」，舊值不對就整批不換。
pub fn swap_refs(control: &Path, sets: &[(&str, &str)], drops: &[&str]) -> Result<(), String> {
    let sets = sets
        .iter()
        .map(|(name, value)| ref_line("update", name, value));
    let drops = drops.iter().map(|name| ref_line("delete", name, ""));
    update_refs(control, sets.chain(drops).collect())
}

/// `git update-ref --stdin` 的一行。拆開寫：整句寫成 `update …` 會被 `tests/store_single_writer.rs` 當成改資料檔的 SQL。
pub(crate) fn ref_line(verb: &str, name: &str, id: &str) -> String {
    [verb, name, id].join(" ").trim_end().to_string() + "\n"
}

pub(crate) fn update_refs(control: &Path, lines: String) -> Result<(), String> {
    (Git::local(control).args(["update-ref", "--stdin"]))
        .input(lines.into_bytes())
        .run()
        .map(|_| ())
}

/// 主分支上次抓到哪一顆的那個 ref。一律用這個完整的名字：寫成 `origin/<主分支>` 時，git 先認同名的標籤與分支
/// （`git.rs` 的 `output` 會擋）。
pub fn main_ref(main: &str) -> String {
    format!("refs/remotes/origin/{main}")
}

/// 把一個 ref 寫成 `value`。它被換成指到別的 ref 時，換回自己記著值，不順著寫到那邊去。
pub fn pin(control: &Path, name: &str, value: &str) -> Result<(), String> {
    Git::local(control)
        .args(["update-ref", "--no-deref", name, value])
        .run()
        .map(|_| ())
}

/// 清掉 `name` 底下多出來的一層（`<name>/…`）：git 不准一個 ref 同時是資料夾，不清的話 `name` 寫不進去。
/// 不順著捷徑清：會刪到別的 ref、甚至這份以外的檔。位置本身是捷徑就只拿掉捷徑；更上層是捷徑就回錯停下，那裡還放著別的記號。
/// 先刪資料夾再問 git：git 會走進底下的捷徑，列出來的可能是別的分支。
pub fn clear_under(control: &Path, name: &str) -> Result<(), String> {
    let git = git_dir(control);
    let link = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_symlink());
    for place in [git.join(name), git.join("logs").join(name)] {
        let mut above = place.ancestors().skip(1).take_while(|p| *p != git);
        if let Some(at) = above.find(|p| link(p)) {
            return Err(format!("{} 被換成捷徑，不往裡面清", at.display()));
        }
        let gone = if link(&place) {
            std::fs::remove_file(&place)
        } else if place.is_dir() {
            std::fs::remove_dir_all(&place)
        } else {
            Ok(())
        };
        gone.map_err(|e| format!("清不掉 {}：{e}", place.display()))?;
    }
    // 剩下的只有打包過的（`packed-refs`）。
    let under = Git::local(control)
        .args(["for-each-ref", "--format=%(refname)"])
        .arg(format!("{name}/"))
        .run()?;
    for r in String::from_utf8_lossy(&under.stdout).lines() {
        Git::local(control)
            .args(["update-ref", "--no-deref", "-d", r])
            .run()?;
    }
    Ok(())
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

/// 一個提交的上一個提交們，照順序（合併提交有兩個）。
pub fn parents(control: &Path, commit: &str) -> Result<Vec<String>, String> {
    let line = Git::local(control)
        .args(["rev-list", "--parents", "-n", "1"])
        .arg(format!("{commit}^{{commit}}"))
        .run()?
        .line();
    Ok(line
        .split_whitespace()
        .skip(1)
        .map(str::to_string)
        .collect())
}

/// 刪一個 ref；本來就沒有也算好。
pub fn delete_ref(control: &Path, name: &str) -> Result<(), String> {
    Git::local(control)
        .args(["update-ref", "-d", name])
        .run()
        .map(|_| ())
}

/// 同 `delete_ref`，給專案的測試碰得到的記號用：被換成指到別的 ref 時只刪記號自己，底下多出來的一層也清掉。
pub fn drop_ref(control: &Path, name: &str) -> Result<(), String> {
    clear_under(control, name)?;
    Git::local(control)
        .args(["update-ref", "--no-deref", "-d", name])
        .run()
        .map(|_| ())
}

/// 工作分支從跟主分支分岔那點起改了哪些路徑（相對於 repo；跟 `changed_lines` 同一個起點，刪掉、改名的兩邊都算）。
pub fn changed_paths(control: &Path, main: &str) -> Result<Vec<String>, String> {
    changed_paths_at(control, main, "HEAD")
}

/// 同 `changed_paths`，比的是 `tip` 那一版（別人推的、還沒收進來時用）。
pub fn changed_paths_at(control: &Path, main: &str, tip: &str) -> Result<Vec<String>, String> {
    let out = Git::local(control)
        .args(["diff", "--name-only", "-z", "--no-renames"])
        .arg(format!("{}...{tip}", main_ref(main)))
        .run()?;
    Ok(out.nul_split().iter().map(|p| lossy(p)).collect())
}

/// 同 `changed_paths_at`，連「子模組只換指到哪一版」也列（`Git::local` 固定不看子模組，那裡列不出來）。
/// 只給「改到一定要本人按的檔」用（合併前那道、等檢查判綠時，`merge.rs` 的 `only_you_in`）：挑檢查、取回改動那些照舊不看子模組。
pub fn changed_paths_all(control: &Path, main: &str, tip: &str) -> Result<Vec<String>, String> {
    let out = Git::local(control)
        .args([
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--ignore-submodules=none",
        ])
        .arg(format!("{}...{tip}", main_ref(main)))
        .run()?;
    Ok(out.nul_split().iter().map(|p| lossy(p)).collect())
}

/// `tip` 從跟主分支分岔那點起改了 `path` 底下哪些檔（刪掉、改名的兩邊都算）。主分支自己改了、併進來的不算。
pub fn changed_under(
    control: &Path,
    main: &str,
    tip: &str,
    path: &str,
) -> Result<Vec<String>, String> {
    let out = Git::local(control)
        .args(["diff", "--name-only", "-z", "--no-renames"])
        .arg(format!("{}...{tip}", main_ref(main)))
        .args(["--", path])
        .run()?;
    Ok(out.nul_split().iter().map(|p| lossy(p)).collect())
}

/// 「這次的改動」全文（審程式、交接那兩格給 AI 看）：一行從哪一顆比到哪一顆、改了哪些檔各幾行（`--stat`）、空一行、每一行的差異。
/// 起點跟 `changed_paths` 一樣是跟 `origin/<main>` 分岔那顆：合併後就算有人重抓主分支，分岔點不變，比出來也不變；
/// 合併那格自己併進主分支後也只列這件改的檔。新加的、刪掉的、二進位的檔都列在 `--stat`。
/// 不吃使用者的 diff 設定（顏色、外部 diff、文字轉換），也不看 repo 的 `.gitattributes`；夾了 NUL 的文字檔照樣列，NUL 印成 ␀
/// （`Git::content`）。
pub fn changes_text(control: &Path, main: &str) -> Result<String, String> {
    let range = format!("{}...HEAD", main_ref(main));
    let short = |rev: &str| -> Result<String, String> {
        Git::local(control)
            .args(["rev-parse", "--short", "--verify"])
            .arg(format!("{rev}^{{commit}}"))
            .run()
            .map(|o| o.line())
    };
    let fork = Git::local(control)
        .arg("merge-base")
        .arg(main_ref(main))
        .arg("HEAD")
        .run()?
        .line();
    let diff = |extra: &[&str]| -> Result<String, String> {
        let out = Git::content(control, &["diff"])
            .args(extra)
            .arg(&range)
            .run()?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let stat = diff(&["--stat=200"])?;
    let mut text = format!(
        "從跟主分支（{main}）分岔的那一顆 {} 比到送出的那一版 {}\n\n",
        short(&fork)?,
        short("HEAD")?
    );
    if stat.trim().is_empty() {
        text.push_str("沒有改動。\n");
        return Ok(text);
    }
    let all = diff(&[])?;
    // 夾了 NUL 的文字檔也列得出內容（`Git::content`）：AI 的讀檔工具不顯示 NUL，換成看得見的字。
    if all.contains('\0') {
        text.push_str("有檔夾了看不見的 NUL 字元，下面印成 ␀。\n\n");
    }
    text.push_str(&stat);
    text.push('\n');
    text.push_str(&all.replace('\0', "␀"));
    Ok(text)
}

/// 某一版裡某個檔的內容；那一版沒有這個檔回 `None`。
pub fn file_at(control: &Path, rev: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
    let spec = format!("{rev}:{path}");
    let kind = Git::local(control)
        .args(["cat-file", "-t", "--end-of-options"])
        .arg(&spec)
        .output()?;
    if kind.code != 0 || kind.line() != "blob" {
        return Ok(None);
    }
    let out = Git::local(control)
        .args(["cat-file", "blob", "--end-of-options"])
        .arg(&spec)
        .run()?;
    Ok(Some(out.stdout))
}

/// 某一版裡某個檔能不能執行；那一版沒有這個檔、或它不是一般的檔（捷徑、子模組）回 `None`。
pub fn exec_at(dir: &Path, rev: &str, path: &str) -> Result<Option<bool>, String> {
    let out = Git::local(dir)
        .args(["ls-tree", "-z", rev, "--", path])
        .run()?;
    Ok(match out.stdout.get(..6) {
        Some(b"100755") => Some(true),
        Some(b"100644") => Some(false),
        _ => None,
    })
}

/// `dir` 所在的 git 資料夾最上層；不在 git 裡回 `None`。
pub fn top_of(dir: &Path) -> Result<Option<PathBuf>, String> {
    let out = Git::local(dir)
        .args(["rev-parse", "--show-toplevel"])
        .output()?;
    Ok((out.code == 0).then(|| PathBuf::from(out.line())))
}

/// 已追蹤的檔裡跟 HEAD 不一樣的（沒追蹤的不看）；一樣回空的。
pub fn tracked_changes(control: &Path) -> Result<Vec<String>, String> {
    let out = Git::local(control)
        .args(["status", "--porcelain", "-z", "--untracked-files=no"])
        .run()?;
    Ok(out
        .nul_split()
        .iter()
        .map(|row| lossy(row.get(3..).unwrap_or_default()))
        .collect())
}

/// 已追蹤的檔還原成 HEAD（沒追蹤的、被忽略的留著，編譯結果不重來）。
pub fn reset_tracked(control: &Path) -> Result<(), String> {
    Git::local(control)
        .args(["reset", "-q", "--hard"])
        .run()
        .map(|_| ())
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

/// AI 那份（或它的舊份）本身是不是捷徑：是就回錯，寫它指到哪。不在、是真的資料夾都算沒事。
/// 只看最後一層：整個放資料夾的地方搬到別顆硬碟、原處留捷徑是正常用法。
pub fn own_dir(ai: &Path) -> Result<(), String> {
    if !std::fs::symlink_metadata(ai).is_ok_and(|m| m.is_symlink()) {
        return Ok(());
    }
    let to = std::fs::read_link(ai)
        .map(|p| format!("（指到 {}）", p.display()))
        .unwrap_or_default();
    Err(format!("AI 的資料夾 {} 變成捷徑了{to}", ai.display()))
}

/// 派工前、起 AI 前就停下的（`linked_note` 的 `skipped`）。
pub const NO_AI: &str = "沒有清、沒有叫 AI";

/// `own_dir` 回錯、工作停下時給人看的整句：哪些事沒做（`skipped`）、之後怎麼做。
pub fn linked_note(why: &str, skipped: &str) -> String {
    format!(
        "{why}，{skipped}。\n把這個捷徑刪掉、把原本的資料夾搬回來，再按重試。找不到原本的就不要按重試：\
         只刪捷徑，再按放棄（程式已經合併的沒有放棄，按跳過那顆）。"
    )
}

/// 把 AI 那份現在的內容存進控制程式那份的 git（只存內容，不提交），回那份內容的編號與帶不走的檔。
/// 每次先 `read-tree` 回 `from`（上次同步的內容）：沿用上次的清單的話，後來才寫進 `.gitignore` 的檔還會被帶走。
/// 列出沒被忽略的新檔與改過、刪掉的檔；超過 50 MiB 的、裡面另有 git repo 的先排除並記下；自己走一遍資料夾找特殊檔
/// （跳過 `.git` 與被忽略的資料夾）；其餘的路徑分成「版控裡已有的」與「新檔」兩份清單交給 `add_listed`，不用排除的寫法。
pub fn snapshot(control: &Path, ai: &Path, from: &str) -> Result<Snap, String> {
    snapshot_up_to(control, ai, from, u64::MAX).map_err(String::from)
}

/// `snapshot_up_to` 的兩種錯。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapError {
    /// 要存的檔合起來太大，共幾個位元組。
    TooBig(u64),
    Other(String),
}

impl From<String> for SnapError {
    fn from(why: String) -> SnapError {
        SnapError::Other(why)
    }
}

impl From<SnapError> for String {
    fn from(e: SnapError) -> String {
        match e {
            SnapError::TooBig(bytes) => {
                format!("要存的檔合起來 {} MB，太大了", bytes.div_ceil(MIB))
            }
            SnapError::Other(why) => why,
        }
    }
}

/// 同 `snapshot`，要存的檔（超過 50 MiB 的單檔本來就不存、不算）合起來超過 `max` 位元組時，一個都還沒存就回錯（備份用）。
pub fn snapshot_up_to(control: &Path, ai: &Path, from: &str, max: u64) -> Result<Snap, SnapError> {
    // 存、還原、放棄收尾都從這裡開始：資料夾本身是捷徑的話，git 看的、清的都是別處。
    own_dir(ai).map_err(|why| linked_note(&why, "沒有清、沒有動裡面的檔"))?;
    ensure_excluded(&git_dir(control))?;
    over(control, ai).args(["read-tree", from]).run()?;
    // 結束碼 1 是「有檔要更新」，正常。
    let refreshed = over(control, ai)
        .args(["update-index", "-q", "--refresh"])
        .output()?;
    if refreshed.code > 1 {
        return Err(format!("git update-index 失敗：{}", refreshed.stderr.trim()).into());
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
    let mut known: BTreeSet<Vec<u8>> = BTreeSet::new();
    let mut fresh: BTreeSet<Vec<u8>> = BTreeSet::new();
    let mut nested: BTreeSet<Vec<u8>> = BTreeSet::new();
    let mut total: u64 = 0;
    // git 往裡面列得出新檔的資料夾，就不是另開的 repo（只是裡面有空的、壞掉的 `.git`）。
    let seen_inside = |dir: &[u8]| {
        let inside = |p: &Vec<u8>| {
            p.strip_prefix(dir)
                .is_some_and(|r| r.len() > 1 && r[0] == b'/')
        };
        new.iter().any(inside)
    };
    let listed =
        (changed.into_iter().map(|p| (p, true))).chain(new.iter().map(|p| (p.clone(), false)));
    for (path, tracked) in listed {
        // `info/exclude` 排在專案的 `.gitignore` 後面：專案寫了「.md 都要收」就會把這兩個資料夾收走，所以這裡再擋一次。
        if is_handover(&path) {
            continue;
        }
        if let Some(dir) = path.strip_suffix(b"/") {
            nested.insert(dir.to_vec());
            stuck.push(Stuck::NestedRepo { path: lossy(dir) });
            continue;
        }
        // 上層某一段現在不是資料夾（AI 把 `src/` 換成同名的檔或捷徑）：只送那一段，git 會把底下舊的記成刪除。
        // 直接送 `src/lib.rs` 的話，換成檔時看不到它、換成捷徑時 git 拒收，兩種都會一直卡在同一個錯。
        let path = not_a_dir_above(ai, &path)?.unwrap_or(path);
        let again = known.contains(&path);
        let add = if tracked { &mut known } else { &mut fresh };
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
            // 版控裡的檔被換成另開的 repo：送出去的話，git 會無聲收成一個沒有內容的指標。
            Ok(m)
                if m.is_dir()
                    && std::fs::symlink_metadata(full.join(".git")).is_ok()
                    && !seen_inside(&path) =>
            {
                nested.insert(path.clone());
                stuck.push(Stuck::NestedRepo { path: lossy(&path) });
                continue;
            }
            // 同一條路徑可能兩份清單都有（`src/` 換成同名的檔）：大小只算一次。
            Ok(m) if m.is_file() && !again => total = total.saturating_add(m.len()),
            Ok(_) => {}
            // 刪掉的：照樣送出去，記成刪除。
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("看不到 {} 是什麼：{e}", full.display()).into()),
        }
        add.insert(path);
    }
    // 整圈加完才判：加到一半就停的話，寫出來的大小會跟著檔案順序變。
    if total > max {
        return Err(SnapError::TooBig(total));
    }
    for path in specials(control, ai, &nested)? {
        stuck.push(Stuck::Special { path: lossy(&path) });
    }
    let list = |set: BTreeSet<Vec<u8>>| set.into_iter().collect::<Vec<_>>();
    add_listed(control, ai, &list(known), &list(fresh))?;
    let tree = over(control, ai).arg("write-tree").run()?.line();
    stuck.sort_by(|a, b| a.path().cmp(b.path()));
    Ok(Snap { tree, stuck })
}

/// 把列好的檔放進暫存清單：`known` 是版控裡已有的，`fresh` 是新檔。有一批失敗就回錯，下次從頭重列。
/// 分兩批是因為檔可能放在 `.gitignore` 忽略的資料夾裡、卻進了版控：跟新檔一起送 `add -A` 時，git 收好了仍回結束碼 1。
/// 不用 `-f`，也不把結束碼 1 當沒事：列好到送出之間檔可能變成資料夾，`-f` 會把裡面被忽略的檔（金鑰）一起收走；
/// 真的沒收到時 git 也回 1。`-u` 只更新已有的，`-A` 不帶 `-f` 會自己照 `.gitignore` 濾。
/// 新檔要先送：整個資料夾被換成另開的 repo 時，git 靠清單上還有它底下的舊檔，才肯收裡面的新檔；
/// 先送 `-u` 把舊檔記成刪除的話，接著的 `-A` 什麼都不收、仍回結束碼 0，新檔就無聲不見。
/// 擋不到：列好之後才變成另開的 repo，會收成空指標（不會帶出被忽略的檔）。
pub fn add_listed(
    control: &Path,
    ai: &Path,
    known: &[Vec<u8>],
    fresh: &[Vec<u8>],
) -> Result<(), String> {
    for (how, paths) in [("-A", fresh), ("-u", known)] {
        if !paths.is_empty() {
            over(control, ai).args(["add", how]).paths(paths).run()?;
        }
    }
    Ok(())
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
            // 理由同 `snapshot`：這兩個資料夾不收，裡面有特殊檔也不算帶不走。
            if is_handover(&path) {
                continue;
            }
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

/// `copy`（兩份之一）裡這幾個資料夾，哪些可以整個刪：被 `.gitignore` 略過、而且裡面沒有檔進版控（`check-ignore` 兩樣一起看）。
/// 不用 `ignored_of`：它看的 `foreman-ai-index` 剛開好資料夾時還不在，擋不住已經進版控的檔，所以看控制程式那份自己的清單；
/// 它也把等太久被砍的當成「都沒略過」，這裡結束碼只認 0、1（一個都沒略過），其他都回錯。
pub fn safe_to_drop(
    control: &Path,
    copy: &Path,
    paths: &[Vec<u8>],
) -> Result<Vec<Vec<u8>>, String> {
    let index = git_dir(control).join("index");
    // 清單檔不在時 git 當成一個檔都沒進版控，會全部說可以刪。
    if !index.is_file() {
        return Err(format!("{} 不在", index.display()));
    }
    let mut input = Vec::new();
    for p in paths {
        input.extend_from_slice(p);
        input.push(0);
    }
    let out = Git::local(control)
        .over(&git_dir(control), copy, &index)
        .args(["check-ignore", "-z", "--stdin"])
        .names()
        .input(input)
        .output()?;
    match out.code {
        0 | 1 => Ok(out.nul_split()),
        code => Err(format!(
            "git check-ignore 失敗（結束碼 {code}）：{}",
            out.stderr.trim()
        )),
    }
}

/// 拿這件的檔案鎖（`LOAN_LOCK`），幾乎不等：拿到回 `Some`（丟掉就放開），別人拿著回 `None`。
/// 控制程式那份的 `.git` 不在回錯：還沒開資料夾，沒有東西要鎖。鎖檔不在就建。
///
/// 拿不到時隔 `LOAN_LOCK_PAUSE` 再試，共 `LOAN_LOCK_TRIES` 次：同一支程式裡別的執行緒正在起子程式時，子程式在換成新程式之前
/// 帶著這個鎖檔的一份複本，放開之後鎖還會被握住一下（收尾測試一起跑時一檔紅六支就是這樣）。真的有另一道在跑時它會握好幾秒以上，
/// 多等這一秒分得出兩者。
pub fn loan_lock(control: &Path) -> Result<Option<std::fs::File>, String> {
    for _ in 1..LOAN_LOCK_TRIES {
        if let Some(f) = loan_lock_once(control)? {
            return Ok(Some(f));
        }
        std::thread::sleep(LOAN_LOCK_PAUSE);
    }
    loan_lock_once(control)
}

/// 拿不到鎖時最多試幾次、隔多久（見 `loan_lock`）：合起來一秒，遠長於起子程式那一瞬間，也短到指令不會看起來卡住。
/// 什麼時候改：起子程式的那一瞬間在很忙的機器上還是超過一秒、測試又紅時拉長。
const LOAN_LOCK_TRIES: u32 = 20;
const LOAN_LOCK_PAUSE: std::time::Duration = std::time::Duration::from_millis(50);

fn loan_lock_once(control: &Path) -> Result<Option<std::fs::File>, String> {
    let dir = git_dir(control);
    if !dir.is_dir() {
        return Err(format!("控制程式那份 {} 還沒有 .git", control.display()));
    }
    let path = dir.join(LOAN_LOCK);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("開不了鎖檔 {}：{e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(format!("拿不到鎖 {}：{e}", path.display())),
    }
}

/// AI 那份上次同步的內容（`ai-tree`；沒記過用 HEAD 的）。
pub fn synced_tree(control: &Path) -> Result<String, String> {
    match read_ref(control, REF_AI_TREE)? {
        Some(t) => Ok(t),
        None => tree_of(control, &head(control)?),
    }
}

/// 控制程式換檔換到一半被停（`REF_PLACING` 在）就換完；`restore` 時不管有沒有都照 `synced_tree` 還原。回同步的那份內容。
/// 工人起 AI 前（`worker/collect.rs`）與編輯器拿走時（`cmd_job/loan.rs`）共用。
pub fn finish_placing(control: &Path, ai: &Path, restore: bool) -> Result<String, String> {
    let synced = synced_tree(control)?;
    let placing = read_ref(control, REF_PLACING)?.is_some();
    if restore || placing {
        put_back(control, ai, &synced)?;
    }
    if placing {
        delete_ref(control, REF_PLACING)?;
    }
    Ok(synced)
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
/// 記 ref 在「舊的搬開」與「新的換上去」之間：那時 AI 那份不在，停在哪一刻，記號與內容都不會對不上。`merging`、`placing` 說的是
/// 舊的那份，同一次刪掉；留著的話，取回會把沒有主分支改動的內容存成併過主分支。
/// 已知的浪費：被砍在新的換上去之後，重來時還是 `keep_old` 的話，會把剛換上的那份也改名留著，多占一份磁碟（不丟東西）。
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
    // 先前被砍留下的半份與要丟的舊份：都是自己的，刪掉。要留的舊份叫 `.kept-`，不在這裡刪（收尾才刪）。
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
    // 留著的舊份叫 `.kept-`，不叫 `.old-`：`.old-` 是資料檔重建時把別件工作的資料夾搬開用的，收尾分得出哪些是這件的。
    let old = if keep_old {
        with(&format!(".kept-{}", crate::worker::run::now_ms()))
    } else {
        with(&format!(".drop-{tag}"))
    };
    if std::fs::symlink_metadata(ai).is_ok() {
        std::fs::rename(ai, &old)
            .map_err(|e| format!("舊的 AI 那份 {} 搬不開：{e}", ai.display()))?;
    }
    mark("renew:moved")?;
    let head = head(control)?;
    let tree = tree_of(control, &head)?;
    swap_refs(
        control,
        &[(REF_AI_HEAD, &head), (REF_AI_TREE, &tree)],
        &[REF_MERGING, REF_PLACING],
    )?;
    mark("renew:refs")?;
    std::fs::rename(&fresh, ai).map_err(|e| format!("新的 AI 那份換不上去：{e}"))?;
    mark("renew:placed")?;
    // AI 自己下 `git status` 也看不到給使用者與從使用者來的兩個資料夾。
    ensure_excluded(&ai.join(".git"))?;
    if !keep_old && std::fs::symlink_metadata(&old).is_ok() {
        std::fs::remove_dir_all(&old)
            .map_err(|e| format!("舊的 AI 那份 {} 刪不掉：{e}", old.display()))?;
    }
    Ok(())
}

/// 把 `tree` 的內容倒進 `dir`。`from`：`dir` 現在剛好是哪份內容；`None` 是空的資料夾。
/// 不先存現在的樣子，所以只給剛做好、沒有人動過的資料夾用（`backup_put_back.rs`）；AI 正在用的走 `put_back`。
pub(crate) fn pour(
    control: &Path,
    dir: &Path,
    from: Option<&str>,
    tree: &str,
) -> Result<(), String> {
    over(control, dir)
        .args(["read-tree", from.unwrap_or("--empty")])
        .run()?;
    over(control, dir)
        .args(["read-tree", "-u", "--reset", tree])
        .run()
        .map(|_| ())
}

/// 在原地把 AI 那份的檔變成 `tree` 的內容（含合到一半、帶衝突記號的），清掉多的檔與特殊檔，留被忽略的（編譯結果）。
/// 只動跟現在不一樣的檔：沒變的檔時間不動，不會整個重編。
/// 做不成（AI 留下唯讀的資料夾）就把底下的資料夾補上寫入權限再做一次；拿掉的話 tests/workspace_flow.rs
/// 「換到別格就從主分支開始」那支會停在寫計畫，按重試也一樣。
pub fn put_back(control: &Path, ai: &Path, tree: &str) -> Result<(), String> {
    put_back_once(control, ai, tree).or_else(|_| {
        dirs_writable(ai);
        put_back_once(control, ai, tree)
    })
}

fn put_back_once(control: &Path, ai: &Path, tree: &str) -> Result<(), String> {
    let now = snapshot(control, ai, tree)?;
    // 太大的檔沒進暫存清單（清單上還是 `tree` 的內容），下面的合併不會動它：先刪掉（擋在資料夾位置上的檔也是），
    // 合併完再把跟清單不一樣的檔照清單寫回。檔名不是 UTF-8 的刪不到（`path` 是換過字的），交給最後那一步寫回。
    // 檔被換成另開的 repo 時也要寫回：清單上還是原本的檔，合併不會動它，下面的清理只刪掉那個 repo。
    let mut write_back = false;
    for s in &now.stuck {
        write_back |= matches!(s, Stuck::NestedRepo { .. });
        if let Stuck::TooBig { path, .. } = s {
            write_back = true;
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
    // 沒被忽略、清單上沒有的（太大的、另開的 repo）清掉；被忽略的留著。兩個交接資料夾另外寫，理由同 `snapshot`。
    over(control, ai)
        .args(["clean", "-ffdq"])
        .args(handover_dirs().iter().flat_map(|d| ["-e", d.as_str()]))
        .run()?;
    if write_back {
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

/// AI 跟控制程式互相放檔的兩個資料夾，寫成 git 忽略規則的樣子（只指最上層的）。
fn handover_dirs() -> [String; 2] {
    [crate::worker::TO_USER, crate::worker::FROM_USER].map(|d| format!("/{d}/"))
}

/// `path` 是不是那兩個資料夾或在它們底下（只看最上層；本身被換成捷徑或檔的也算）。
fn is_handover(path: &[u8]) -> bool {
    let top = path.split(|b| *b == b'/').next().unwrap_or(path);
    [crate::worker::TO_USER, crate::worker::FROM_USER]
        .iter()
        .any(|d| d.as_bytes() == top)
}

/// `.git/info/exclude` 裡要有的三行：AI 放給使用者的檔、控制程式放給 AI 看的檔、檢查時放的主分支那版腳本，都不進提交、不算改動。
fn excluded_lines() -> [String; 3] {
    let [to, from] = handover_dirs();
    [to, from, format!("{MAIN_SCRIPT}*")]
}

/// 把 `excluded_lines` 補進一份 `.git` 的 `info/exclude`（已經有就不寫）。`.git` 不在（AI 把它刪了）不算錯。
/// 寫在 `snapshot` 開頭：取回、還原、判斷有沒有沒取回的都經過它，這條之前開的工作也補得上。
pub fn ensure_excluded(git: &Path) -> Result<(), String> {
    if !git.is_dir() {
        return Ok(());
    }
    let info = git.join("info");
    let file = info.join("exclude");
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("讀不了 {}：{e}", file.display())),
    };
    let have: BTreeSet<&str> = text.lines().map(str::trim).collect();
    let missing: Vec<String> = excluded_lines()
        .into_iter()
        .filter(|l| !have.contains(l.as_str()))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let mut out = text.clone();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    for l in missing {
        out.push_str(&l);
        out.push('\n');
    }
    std::fs::create_dir_all(&info).map_err(|e| format!("建不了 {}：{e}", info.display()))?;
    std::fs::write(&file, out).map_err(|e| format!("寫不進 {}：{e}", file.display()))
}

/// 資料檔重建時（巡查判定 AI 那份不是這件工作的），這個編號舊工作改名留著的舊份（`j<工作>.kept-*`）改名成
/// `j<工作>.old-<時間>-kept-<原本的時間>`：不再以 `.kept-` 開頭，新的同號工作收尾時刪不到它（裡面可能有舊工作沒取回的）。
pub fn retire_kept(work_root: &Path, job: JobId, now: crate::store::Millis) -> Result<(), String> {
    let start = format!("j{job}.kept-");
    let entries = match std::fs::read_dir(work_root) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("讀不了 {}：{e}", work_root.display())),
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(rest) = name.as_bytes().strip_prefix(start.as_bytes()) else {
            continue;
        };
        let mut to = format!("j{job}.old-{now}-kept-").into_bytes();
        to.extend_from_slice(rest);
        let to = work_root.join(OsString::from_vec(to));
        std::fs::rename(entry.path(), &to)
            .map_err(|e| format!("舊工作留著的 {} 搬不開：{e}", entry.path().display()))?;
    }
    Ok(())
}

/// 刪掉一件工作的兩份資料夾與它們旁邊這件工作自己的東西（收尾 `cleanup` 的第 4～6 步；放棄的工作也叫它）：
/// 1. AI 那份先改名成 `.drop-cleanup` 再刪（刪到一半被砍，下一次照名字開頭收掉）；
/// 2. AI 那份旁邊的 `j<工作>.new-*`、`.kept-*`、`.drop-*`，控制程式那份（同樣先改名）與它旁邊的 `.new-*`、`.drop-*`、`.checking*`，
///    最後才刪歸屬記號 `j<工作>.owner`；
/// 3. `staging`（放暫存處的上層，`.foreman-staging/`）底下 `j<工作>-*`；沒給就不刪。
///
/// 不碰 `j<工作>.old-*`：那是資料檔重建時把舊資料檔同號工作搬開的，不是這件的，裡面可能有沒推的提交。
/// 每一步之後叫 `mark`（`cleanup:ai`、`cleanup:control`）。
pub fn remove_copies(
    places: &Places,
    job: JobId,
    staging: Option<&Path>,
    mark: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    let (ai, control) = (places.ai(job), places.control(job));
    let beside = |dir: &Path, suffix: &str| {
        let mut n = dir.file_name().unwrap_or_default().to_os_string();
        n.push(suffix);
        dir.with_file_name(n)
    };
    drop_dir(&ai, &beside(&ai, ".drop-cleanup"))?;
    mark("cleanup:ai")?;
    for suffix in [".new-", ".kept-", ".drop-"] {
        remove_prefixed(&places.work, &beside(&ai, suffix))?;
    }
    drop_dir(&control, &beside(&control, ".drop-cleanup"))?;
    for suffix in [".new-", ".drop-", rerun_mark::NOTE_SUFFIX] {
        remove_prefixed(&places.repos, &beside(&control, suffix))?;
    }
    let owner = places.work.join(format!("j{job}.owner"));
    match std::fs::remove_file(&owner) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("歸屬記號 {} 刪不掉：{e}", owner.display())),
    }
    mark("cleanup:control")?;
    if let Some(staging) = staging {
        remove_prefixed(staging, &staging.join(format!("j{job}-")))?;
    }
    Ok(())
}

/// 先改名成 `to` 再刪；本來就不在只刪 `to`（上次改名後被砍）。
fn drop_dir(dir: &Path, to: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(dir).is_ok() {
        if std::fs::symlink_metadata(to).is_ok() {
            remove_tree(to)?;
        }
        std::fs::rename(dir, to).map_err(|e| format!("{} 改名不了：{e}", dir.display()))?;
    }
    if std::fs::symlink_metadata(to).is_ok() {
        remove_tree(to)?;
    }
    Ok(())
}

/// 整個刪掉。刪不掉時（唯讀的資料夾，例如 Go 的套件快取）把底下的資料夾都補上寫入權限再刪一次，還不行回錯、寫路徑。
pub fn remove_tree(path: &Path) -> Result<(), String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("看不到 {} 是什麼：{e}", path.display())),
    };
    if !meta.is_dir() {
        return std::fs::remove_file(path).map_err(|e| format!("{} 刪不掉：{e}", path.display()));
    }
    if std::fs::remove_dir_all(path).is_ok() {
        return Ok(());
    }
    dirs_writable(path);
    std::fs::remove_dir_all(path).map_err(|e| format!("{} 刪不掉：{e}", path.display()))
}

/// 把 `path` 與底下的資料夾都補上寫入權限（不跟著連結走）；補不了的略過，由接著刪的那一方回錯。
pub fn dirs_writable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut todo = vec![path.to_path_buf()];
    while let Some(dir) = todo.pop() {
        if let Ok(m) = std::fs::symlink_metadata(&dir)
            && m.is_dir()
        {
            let mut p = m.permissions();
            p.set_mode(p.mode() | 0o700);
            let _ = std::fs::set_permissions(&dir, p);
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    todo.push(entry.path());
                }
            }
        }
    }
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
            remove_tree(&entry.path()).map_err(|e| format!("先前留下的：{e}"))?;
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
