//! 「怎麼取回 AI 的改動」這一塊：AI 做完一格之後，它新增、改過、刪掉了哪些檔，在執行資料夾留一張清單
//! （`changes.json`），第一版另把新增與改過的檔各複製一份（`changes/`，照原本的路徑放）。
//!
//! 兩種做法：工作有控制程式那份（表裡有開資料夾那格）時用 `GitChanged`，用那份的 git 比內容、不複製；
//! 沒有的（改版工作、舊的表）照舊用第一版 `CopyChanged`。
//! 工人本體（`run.rs`）只認 `Collector` 的兩個動作：起 AI 之前記下底、AI 結束後收回並寫清單。
//! 要換做法（用 git 取回、把 AI 隔離起來之後）：加一個實作、`CollectKind` 加一個值、`pick` 加一臂。
//!
//! 第一版 `CopyChanged`：跟「這一格這次進格、第一次開始做之前」的樣子比（底，`<root>/j<工作>-base/n<格子名>-e<進格>.json`），
//! 底記一次就沿用：工人被砍、重派的那一次，清單要包含被砍那次已經寫好的檔。所以同一次進格的每一份清單都是累計，看最後一份就好。
//! AI 的改動當不可信資料：只讀檔，不跟捷徑、不讀特殊檔、不在 AI 的資料夾裡跑任何東西。
//!
//! 刻意不處理的：
//! - 只改權限、內容沒變的檔不算改過；空資料夾不列。
//! - 收回的當下 AI 留下的背景程式還在寫檔的話，收到的是讀到那一刻的內容，各檔不保證是同一瞬間。
//! - 不照 `.gitignore` 略過編譯產物；資料夾有幾萬個檔、幾 GB 時，每一格前後各掃一次會慢。記底在起 AI 之前、
//!   那時工人還沒開始回報，資料夾大到掃超過控制程式的租約會被當成卡住。接真的 repo 時改用 git 取回（換掉這一塊）。
//! - 舊的清單、複製出來的檔與底不清（工作做完、取消後留著）。
//! - 掃到一半某一項不見了（背景程式剛刪掉）：當它不在。
//! - 看完種類到開檔之間，背景程式把一般檔換成捷徑或管道：照樣會讀到（換成管道的話會卡到那一格的時限）。
//!   第一版 AI 沒被隔離，故意的本來就擋不住；開檔後比對 inode 也不採用：這個空檔寫不出穩定會紅的測試，
//!   而背景程式用改名換檔（常見的存檔方式）會讓它誤判。
//! - 捷徑的目標不是 UTF-8 時，比對與清單都用換成「�」之後的字，兩個只差在讀不出來那幾個位元組的目標分不出來。
//! - 收回失敗時，執行資料夾裡上一個工人留下的 `changes.json`（同一個執行資料夾被重起才會有）不清，可能跟已經清掉重收一半的
//!   `changes/` 對不上；那時結果已經改成沒做完，看結果就知道這份清單不算數。不在開頭先清掉它：tests/worker_collect.rs
//!   第 6 列靠把清單的位置佔住讓收回失敗，先清會讓那一列失效；而且自從同一次執行不再被第二個工人重做，這條路本來走不到。
//!   什麼時候改：要讓人只看清單、不看結果也能信時，改成收回失敗就把舊清單改名搬開，第 6 列換別的做法逼失敗。
//! - 其他讀檔錯誤（沒權限、磁碟錯）整次回錯，不默默跳過：跳過的話清單少一筆卻看不出來。

use super::message::{Change, Order, read_json_up_to, write_json};
use super::{FROM_USER, TO_USER};
use crate::engine::program::workspace::rerun_mark;
use crate::store::JobId;
use crate::workspace::{self, REF_AI_TREE, REF_PLACING, Stuck, entry_ref, git::clear_locks};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

pub use super::message::CollectKind;

/// 清單與複製出來的檔在執行資料夾裡的名字，別處不另外拼。
pub const CHANGES_FILE: &str = "changes.json";
pub const CHANGES_DIR: &str = "changes";

/// 清單的格式號（自己一個：訊息改格式時清單不該跟著變）。
pub const CHANGES_FORMAT: u32 = 1;
/// 底的格式號（自己一個，理由同 `talks.rs`：訊息改格式時舊的底不該跟著全部讀不懂）。
pub const BASE_FORMAT: u32 = 1;

/// 超過這個大小（位元組）的檔只算指紋、不複製，清單標 `"not_copied":"too_big"`。
/// 50 MiB：GitHub 對超過 50 MiB 的檔會警告、超過 100 MiB 直接擋，之後要推上去的東西不會比它大；
/// 再大的多半是下載的資料、模型、編譯產物，每一格都複製一份會越堆越多。
/// 什麼時候放開：使用者改選「再大都複製」時改成 `u64::MAX`。
pub const MAX_COPY_BYTES: u64 = 50 * 1024 * 1024;

/// 名字是這些的資料夾（任何一層）不往下走、不複製，清單的 `skipped` 記一行。
/// `.git`：git 的內部紀錄，每提交一次多一批人看不懂的檔，收了清單會被淹沒；代價是 AI 改了 git 的設定、
/// 放了會自動執行的腳本，清單上看不到。什麼時候放開：使用者改選「照一般檔收」時拿掉。
pub const SKIP_DIRS: &[&str] = &[".git"];

/// 一塊一塊讀檔的大小：不整檔進記憶體。
const CHUNK: usize = 64 * 1024;

/// 取回改動的一種做法。只在工人的主執行緒用。
pub trait Collector {
    /// 起 AI 之前：記下這一格這次進格開始時 AI 資料夾的樣子；已經記過就沿用。回錯就不起 AI。
    fn before(&self, order: &Order, root: &Path) -> Result<(), String>;
    /// AI 結束之後、寫結果之前：把改動收進執行資料夾、寫清單，回清單內容（工人拿它對 AI 交的清單）。
    /// 回錯時工人把結果改成沒做完。
    fn after(&self, order: &Order, root: &Path, run_dir: &Path) -> Result<Collected, String>;
    /// AI 說改過的這些檔（從 AI 的資料夾算起的路徑）裡，被 `.gitignore` 略過、帶不走的。看不出來的做法回空的。
    fn ignored(&self, _order: &Order, _paths: &[String]) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
}

/// 收回之後交給工人的：筆數、清單每一筆、AI 的資料夾。對照（`compare.rs`）只看這一份，不重讀 `changes.json`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collected {
    pub counts: Counts,
    /// 清單每一筆，照路徑排序，跟 `changes.json` 同一份。
    pub rows: Vec<GotRow>,
    /// AI 的資料夾（轉成絕對路徑之後的）。
    pub ai_dir: PathBuf,
    /// AI 的資料夾照派工單原本的寫法（AI 寫絕對路徑時可能照這個寫）。
    pub ai_dir_given: PathBuf,
    /// AI 說改過、卻被 `.gitignore` 略過的檔（工人收回後查，`Collector::ignored`）；對照時寫帶不走。
    pub ignored: BTreeSet<String>,
}

/// 取回的清單的一筆。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GotRow {
    /// 從 AI 的資料夾算起的路徑，跟清單上的 `path` 一樣（不是 UTF-8 的位元組換成 �）。
    pub path: String,
    /// 路徑不是 UTF-8（清單上另給了 `path_hex`）：AI 寫不出一模一樣的路徑。
    pub not_utf8: bool,
    pub change: Change,
}

/// 照派工單寫的做法挑實作；不取回回 `None`。不認得的做法走不到這裡：讀派工單時就整份拒讀了。
pub fn pick(kind: CollectKind) -> Option<Box<dyn Collector>> {
    match kind {
        CollectKind::Off => None,
        CollectKind::Copy => Some(Box::new(CopyChanged)),
        CollectKind::Git => Some(Box::new(GitChanged)),
    }
}

/// 清單有幾筆，給工人摘要那一行用。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub added: u32,
    pub modified: u32,
    pub deleted: u32,
    /// 做完時資料夾裡看到幾項（一般檔、捷徑、特殊檔；被略過的資料夾底下不算）。
    pub scanned: u32,
}

/// 這件工作的底放在哪：`<root>/j<工作>-base`（`root` 是放執行資料夾的上層）。只在這裡拼，控制程式搬開時也用它。
pub fn base_dir(root: &Path, job: JobId) -> PathBuf {
    root.join(format!("j{job}-base"))
}

/// 底的檔名：格子名加第幾次進格（`n<格子名>-e<第幾次>.json`）。用名字不用序號：工作換到步驟表新版後
/// 格子位置會動，同一次進格要找到同一份底。字首 `n` 免得名字剛好是數字的格子讀到別格的舊底。
fn base_name(order: &Order) -> String {
    format!("n{}-e{}.json", order.step_name, order.entry)
}

/// 開始前的樣子最多讀多大：一個檔一筆，十萬個檔約 17 MB，這裡約放得下六百萬個。工人自己讀，讀久了不拖巡查。
/// AI 的資料夾真的有幾百萬個檔時再放寬。
const BASE_MAX: u64 = 1 << 30;

/// 第一版：比對這一格開始前後，新增與改過的檔複製一份、列清單。
pub struct CopyChanged;

impl Collector for CopyChanged {
    fn before(&self, order: &Order, root: &Path) -> Result<(), String> {
        let cwd = ai_dir(order, root)?;
        let dir = base_dir(root, order.job);
        let name = base_name(order);
        // 已經有底就沿用。讀不懂不重拍：重拍會把這一輪先前寫的檔當成本來就有，從清單漏掉。
        // 改成每次重拍 tests/worker_collect.rs 第 2 列會紅。
        match read_json_up_to::<Base>(&dir, &name, BASE_FORMAT, BASE_MAX) {
            Ok(Some(base)) => {
                return base
                    .files()
                    .map(|_| ())
                    .map_err(|e| unreadable(&dir, &name, &e));
            }
            Ok(None) => {}
            Err(e) => return Err(unreadable(&dir, &name, &e.to_string())),
        }
        let found = scan(&cwd)?;
        let mut files = Vec::with_capacity(found.items.len());
        for (path, kind) in found.items {
            let item = match kind {
                Found::File => match fingerprint(&cwd.join(os(&path)))? {
                    Some((size, sha256)) => Item::File { size, sha256 },
                    None => continue,
                },
                Found::Symlink(target) => Item::Symlink { target },
                Found::Other => Item::Other,
            };
            files.push(BaseRow::new(&path, item));
        }
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("建不了放底的資料夾 {}：{e}", dir.display()))?;
        let base = Base {
            format: BASE_FORMAT,
            files,
        };
        // 先寫暫存檔再改名：工人死在哪一刻都不會留半個底；底寫好之後才起 AI，所以底一定是 AI 動手之前的樣子。
        write_json(&dir, &name, &base)
            .map_err(|e| format!("底寫不進 {}：{e}", dir.join(&name).display()))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "拿起點跟現在的檔比出改了什麼，掃檔、算數、寫清單用的是同一份結果"
    )]
    fn after(&self, order: &Order, root: &Path, run_dir: &Path) -> Result<Collected, String> {
        let cwd = ai_dir(order, root)?;
        let dir = base_dir(root, order.job);
        let name = base_name(order);
        let mut base = match read_json_up_to::<Base>(&dir, &name, BASE_FORMAT, BASE_MAX) {
            Ok(Some(base)) => base.files().map_err(|e| unreadable(&dir, &name, &e))?,
            Ok(None) => return Err(format!("底不見了：{}", dir.join(&name).display())),
            Err(e) => return Err(unreadable(&dir, &name, &e.to_string())),
        };
        // 同一個執行資料夾的工人被重起時，上一個留下的複製先清掉，不然清單沒列的舊檔會混在裡面。
        let out = run_dir.join(CHANGES_DIR);
        remove_any(&out).map_err(|e| format!("清不掉舊的 {}：{e}", out.display()))?;

        let found = scan(&cwd)?;
        let mut counts = Counts {
            scanned: u32::try_from(found.items.len()).unwrap_or(u32::MAX),
            ..Counts::default()
        };
        let mut rows = Vec::new();
        for (path, kind) in found.items {
            let old = base.remove(&path);
            let row = match kind {
                Found::File => {
                    match file_change(&cwd.join(os(&path)), &out.join(os(&path)), old.as_ref())? {
                        FileChange::Same => continue,
                        // 看到之後、讀之前不見了：當它不在（底裡有的話下面那段算刪掉）。
                        FileChange::Gone => {
                            if let Some(old) = old {
                                base.insert(path, old);
                            }
                            continue;
                        }
                        FileChange::Changed {
                            size,
                            sha256,
                            copied,
                        } => Row {
                            kind: Some("file"),
                            size: Some(size),
                            sha256: Some(sha256),
                            copied: Some(copied),
                            not_copied: (!copied).then_some("too_big"),
                            ..Row::new(&path, change_of(old.as_ref()))
                        },
                    }
                }
                Found::Symlink(target) => {
                    if old
                        .as_ref()
                        .is_some_and(|o| matches!(o, Item::Symlink { target: t } if *t == target))
                    {
                        continue;
                    }
                    Row {
                        kind: Some("symlink"),
                        target: Some(target),
                        copied: Some(false),
                        not_copied: Some("symlink"),
                        ..Row::new(&path, change_of(old.as_ref()))
                    }
                }
                Found::Other => {
                    if matches!(old, Some(Item::Other)) {
                        continue;
                    }
                    Row {
                        kind: Some("other"),
                        copied: Some(false),
                        not_copied: Some("special"),
                        ..Row::new(&path, change_of(old.as_ref()))
                    }
                }
            };
            rows.push((path, row));
        }
        for path in base.into_keys() {
            let row = Row::new(&path, Change::Deleted);
            rows.push((path, row));
        }
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, row) in &rows {
            match row.change {
                Change::Added => counts.added += 1,
                Change::Modified => counts.modified += 1,
                Change::Deleted => counts.deleted += 1,
            }
        }
        let list = Changes {
            format: CHANGES_FORMAT,
            job: order.job,
            run: order.run,
            step: order.step,
            entry: order.entry,
            scanned: counts.scanned,
            files: rows.into_iter().map(|(_, r)| r).collect(),
            skipped: found.skipped.iter().map(|p| lossy(p)).collect(),
        };
        write_json(run_dir, CHANGES_FILE, &list)
            .map_err(|e| format!("寫不進 {CHANGES_FILE}：{e}"))?;
        Ok(Collected {
            counts,
            rows: list
                .files
                .iter()
                .map(|r| GotRow {
                    path: r.path.clone(),
                    not_utf8: r.path_hex.is_some(),
                    change: r.change,
                })
                .collect(),
            ai_dir: cwd,
            ai_dir_given: order.ai.cwd.clone().unwrap_or_default(),
            ignored: BTreeSet::new(),
        })
    }
}

/// 用控制程式那份的 git 取回（派工單 `collect` 是 `git`）：比「這一格這次進格開始時」與現在 AI 那份的內容，列清單，不複製
/// （內容已經存進控制程式那份的 git，取回那一格再存成提交）。
///
/// - `before`：這次進格的 ref（`refs/foreman/entry/<格子名>-<第幾次>`）在就沿用（被砍重派、出錯再試，清單一樣是累計的）；
///   不在：派工單 `restore` 是真的先把 AI 那份還原成上次取回的內容（`workspace::put_back`），再記下現在的內容。
/// - `after`：現在的內容跟開始時比，寫 `changes.json`；帶不走的檔（太大、特殊檔、另開的 repo）照樣列，標 `not_copied`，
///   取回那一格會算不過、逐個寫出來。
/// - 只從控制程式那一側讀 AI 的檔，不在 AI 的資料夾裡下 git 指令（它自己 `.git` 裡的設定不會被執行）。
pub struct GitChanged;

impl GitChanged {
    fn places(order: &Order) -> Result<(PathBuf, PathBuf), String> {
        let control = order
            .control
            .clone()
            .ok_or("派工單用 git 取回，卻沒寫控制程式那份（control）")?;
        let ai = order
            .ai
            .cwd
            .clone()
            .ok_or("派工單要取回改動，卻沒寫 AI 的資料夾（ai.cwd）")?;
        Ok((control, ai))
    }
}

impl Collector for GitChanged {
    fn before(&self, order: &Order, root: &Path) -> Result<(), String> {
        ai_dir(order, root)?;
        let (control, ai) = Self::places(order)?;
        clear_locks(&workspace::git_dir(&control))?;
        let name = entry_ref(&order.step_name, order.entry);
        // 工人裡第一個碰這份 `.git` 的指令給時限：設定被換成管道時馬上停下說原因，不等格子的時限（AI 格子多半是 120 分鐘）。
        let begun = workspace::read_ref_soon(&control, &name)?.is_some();
        // 上一次檢查被砍的先還原：下面照 `ai-tree` 還原 AI 那份，它可能被測試改過。進格的 ref 不受影響。
        if let Some(why) = rerun_mark::undo_or_say(&control)? {
            return Err(why);
        }
        if begun {
            return Ok(());
        }
        let synced = match workspace::read_ref(&control, REF_AI_TREE)? {
            Some(t) => t,
            None => workspace::tree_of(&control, &workspace::head(&control)?)?,
        };
        // 控制程式換檔換到一半被停：接著換完，那時 AI 那份沒有要留的東西。
        let placing = workspace::read_ref(&control, REF_PLACING)?.is_some();
        if order.restore || placing {
            workspace::put_back(&control, &ai, &synced)?;
        }
        if placing {
            workspace::delete_ref(&control, REF_PLACING)?;
        }
        let snap = workspace::snapshot(&control, &ai, &synced)?;
        workspace::set_ref(&control, &name, &snap.tree)
    }

    fn after(&self, order: &Order, root: &Path, run_dir: &Path) -> Result<Collected, String> {
        let cwd = ai_dir(order, root)?;
        let (control, ai) = Self::places(order)?;
        clear_locks(&workspace::git_dir(&control))?;
        let name = entry_ref(&order.step_name, order.entry);
        // 同 `before`：AI 做事時換掉的，在這裡停。
        let start = workspace::read_ref_soon(&control, &name)?
            .ok_or_else(|| format!("這次進格開始時的內容（{name}）不見了"))?;
        let snap = workspace::snapshot(&control, &ai, &start)?;
        let mut rows: Vec<(String, Row)> = Vec::new();
        for (path, change) in workspace::diff_trees(&control, &start, &snap.tree)? {
            let row = Row::new(&path, change);
            rows.push((row.path.clone(), row));
        }
        for stuck in &snap.stuck {
            let path = stuck.path().to_string();
            // 帶不走的不在新內容裡：開始時有它算改過，沒有算新增。
            let was = workspace::in_tree(&control, &start, path.as_bytes())?;
            let change = if was { Change::Modified } else { Change::Added };
            let reason = match stuck {
                Stuck::TooBig { .. } => "too_big",
                Stuck::Special { .. } => "special",
                Stuck::NestedRepo { .. } => "nested_repo",
            };
            rows.push((
                path.clone(),
                Row {
                    copied: Some(false),
                    not_copied: Some(reason),
                    ..Row::new(path.as_bytes(), change)
                },
            ));
        }
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let mut counts = Counts::default();
        for (_, row) in &rows {
            match row.change {
                Change::Added => counts.added += 1,
                Change::Modified => counts.modified += 1,
                Change::Deleted => counts.deleted += 1,
            }
        }
        let list = Changes {
            format: CHANGES_FORMAT,
            job: order.job,
            run: order.run,
            step: order.step,
            entry: order.entry,
            scanned: 0,
            files: rows.into_iter().map(|(_, r)| r).collect(),
            skipped: Vec::new(),
        };
        write_json(run_dir, CHANGES_FILE, &list)
            .map_err(|e| format!("寫不進 {CHANGES_FILE}：{e}"))?;
        Ok(Collected {
            counts,
            rows: (list.files.iter())
                .map(|r| GotRow {
                    path: r.path.clone(),
                    not_utf8: r.path_hex.is_some(),
                    change: r.change,
                })
                .collect(),
            ai_dir: cwd,
            ai_dir_given: order.ai.cwd.clone().unwrap_or_default(),
            ignored: BTreeSet::new(),
        })
    }

    fn ignored(&self, order: &Order, paths: &[String]) -> Result<Vec<String>, String> {
        let (control, ai) = Self::places(order)?;
        let bytes: Vec<Vec<u8>> = paths.iter().map(|p| p.as_bytes().to_vec()).collect();
        Ok(workspace::ignored_of(&control, &ai, &bytes)?
            .iter()
            .map(|p| workspace::lossy(p))
            .collect())
    }
}

/// AI 的資料夾（轉成絕對路徑）。沒寫、找不到、或跟放執行資料夾的上層互相包住（收進來的檔會落在要掃的資料夾裡、越收越多）都回錯。
fn ai_dir(order: &Order, root: &Path) -> Result<PathBuf, String> {
    let cwd = order
        .ai
        .cwd
        .as_deref()
        .ok_or("派工單要取回改動，卻沒寫 AI 的資料夾（ai.cwd）")?;
    let cwd = cwd
        .canonicalize()
        .map_err(|e| format!("AI 的資料夾 {} 找不到：{e}", cwd.display()))?;
    let root = root
        .canonicalize()
        .map_err(|e| format!("放執行資料夾的上層 {} 找不到：{e}", root.display()))?;
    // 反過來（AI 的資料夾在放執行資料夾的上層裡面，例如就是執行資料夾）也擋：清單與複製出來的檔會寫進被掃的資料夾，
    // 工人自己的結果檔、回報也會被當成 AI 的改動。
    if root.starts_with(&cwd) || cwd.starts_with(&root) {
        return Err(format!(
            "AI 的資料夾 {} 跟放執行資料夾的 {} 互相包住了，收回的檔會落進要掃的資料夾",
            cwd.display(),
            root.display()
        ));
    }
    Ok(cwd)
}

/// 底讀不懂時的那一句：帶完整路徑與怎麼解（按再試會一直停在同一處）。
fn unreadable(dir: &Path, name: &str, why: &str) -> String {
    format!(
        "開始前的樣子（底）{} 讀不懂：{why}。看過內容後刪掉這個檔再按再試；刪掉後這一輪先前寫的檔不會出現在清單",
        dir.join(name).display()
    )
}

// ---- 掃資料夾 ----

/// 掃到的一項（還沒讀內容）。
enum Found {
    File,
    /// 捷徑指到哪（不是 UTF-8 的部分換成 �）。
    Symlink(String),
    /// 管道、socket、裝置這類特殊檔。
    Other,
}

struct Scan {
    /// 相對路徑（原始位元組）→ 種類，照位元組排序。
    items: BTreeMap<Vec<u8>, Found>,
    /// 被略過的資料夾（相對路徑）。
    skipped: Vec<Vec<u8>>,
}

/// 從 `cwd` 往下走，每一項都不跟捷徑（`symlink_metadata`）。`read_dir` 給的名字不會有 `..`，
/// 所以相對路徑接到 `changes/` 底下不會跑出去。
fn scan(cwd: &Path) -> Result<Scan, String> {
    let mut out = Scan {
        items: BTreeMap::new(),
        skipped: Vec::new(),
    };
    let mut todo: Vec<Vec<u8>> = vec![Vec::new()];
    while let Some(rel) = todo.pop() {
        let here = cwd.join(os(&rel));
        let entries = match std::fs::read_dir(&here) {
            Ok(entries) => entries,
            // 掃到一半被刪掉：當它不在。最上層不見了照樣回錯（下面的 `ai_dir` 已經確認過它在）。
            Err(e) if e.kind() == ErrorKind::NotFound && !rel.is_empty() => continue,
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
            let full = entry.path();
            let meta = match std::fs::symlink_metadata(&full) {
                Ok(meta) => meta,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("看不到 {} 是什麼：{e}", full.display())),
            };
            let kind = meta.file_type();
            // 最上層給使用者與從使用者來的兩個資料夾不取回（不進提交，`outputs.rs`）。
            if rel.is_empty()
                && [TO_USER, FROM_USER]
                    .iter()
                    .any(|n| name.as_bytes() == n.as_bytes())
            {
                continue;
            }
            if kind.is_dir() {
                if SKIP_DIRS.iter().any(|s| name.as_bytes() == s.as_bytes()) {
                    out.skipped.push(path);
                } else {
                    todo.push(path);
                }
            } else if kind.is_symlink() {
                let target = match std::fs::read_link(&full) {
                    Ok(t) => t,
                    Err(e) if e.kind() == ErrorKind::NotFound => continue,
                    Err(e) => return Err(format!("讀不了捷徑 {}：{e}", full.display())),
                };
                out.items
                    .insert(path, Found::Symlink(lossy(target.as_os_str().as_bytes())));
            } else if kind.is_file() {
                out.items.insert(path, Found::File);
            } else {
                out.items.insert(path, Found::Other);
            }
        }
    }
    out.skipped.sort();
    Ok(out)
}

// ---- 讀檔、複製 ----

enum FileChange {
    /// 跟底一樣。
    Same,
    /// 看到之後、讀之前不見了。
    Gone,
    /// 新增或改過。`copied` 是假的代表太大、只算了指紋。
    Changed {
        size: u64,
        sha256: String,
        copied: bool,
    },
}

/// 一般檔跟底比；新增或改過的複製到 `dest`，大小與指紋是實際讀到（複製出去）的那一份。
fn file_change(src: &Path, dest: &Path, old: Option<&Item>) -> Result<FileChange, String> {
    let size = match std::fs::symlink_metadata(src) {
        Ok(meta) => meta.len(),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(FileChange::Gone),
        Err(e) => return Err(format!("看不到 {} 是什麼：{e}", src.display())),
    };
    let same_as = |sha: &str| matches!(old, Some(Item::File { sha256, .. }) if sha256 == sha);
    // 太大：只算指紋。
    if size > MAX_COPY_BYTES {
        let Some((size, sha256)) = fingerprint(src)? else {
            return Ok(FileChange::Gone);
        };
        if same_as(&sha256) {
            return Ok(FileChange::Same);
        }
        return Ok(FileChange::Changed {
            size,
            sha256,
            copied: false,
        });
    }
    // 底裡是同大小的一般檔：先算指紋，一樣就是沒動（不寫任何東西）。
    if matches!(old, Some(Item::File { size: s, .. }) if *s == size) {
        let Some((_, sha256)) = fingerprint(src)? else {
            return Ok(FileChange::Gone);
        };
        if same_as(&sha256) {
            return Ok(FileChange::Same);
        }
    }
    match read_hashing(src, Some(dest))? {
        Some((size, sha256)) => Ok(FileChange::Changed {
            size,
            sha256,
            copied: true,
        }),
        None => Ok(FileChange::Gone),
    }
}

/// 整檔讀一遍算大小與指紋；開檔時不見了回 `None`。
fn fingerprint(src: &Path) -> Result<Option<(u64, String)>, String> {
    read_hashing(src, None)
}

/// 讀一塊、餵一塊進 SHA-256；給了 `dest` 就同時寫一塊過去（邊複製邊算，清單上的指紋一定等於複製出來那一份的）。
/// 複製時上層資料夾沒有會建，權限照來源；寫完 `sync_all`：結果檔在就代表改動收好了，不能是只在記憶體裡的。
/// 開檔時不見了回 `None`。
fn read_hashing(src: &Path, dest: Option<&Path>) -> Result<Option<(u64, String)>, String> {
    let mut file = match std::fs::File::open(src) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("讀不了 {}：{e}", src.display())),
    };
    let unreadable = |e: std::io::Error| format!("讀不了 {}：{e}", src.display());
    let mut out = match dest {
        None => None,
        Some(dest) => {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("建不了 {}：{e}", parent.display()))?;
            }
            let file = std::fs::File::create(dest)
                .map_err(|e| format!("寫不進 {}：{e}", dest.display()))?;
            Some((file, dest))
        }
    };
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(unreadable)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        if let Some((out, dest)) = &mut out {
            out.write_all(&buf[..n])
                .map_err(|e| format!("寫不進 {}：{e}", dest.display()))?;
        }
        size += n as u64;
    }
    if let Some((out, dest)) = out {
        let wrote = |e: std::io::Error| format!("寫不進 {}：{e}", dest.display());
        out.set_permissions(file.metadata().map_err(unreadable)?.permissions())
            .map_err(wrote)?;
        out.sync_all().map_err(wrote)?;
    }
    Ok(Some((size, hex(&hasher.finalize()))))
}

/// 刪掉一個路徑（資料夾整個刪、檔或捷徑刪本身）；本來就不在不算錯。
fn remove_any(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn change_of(old: Option<&Item>) -> Change {
    if old.is_some() {
        Change::Modified
    } else {
        Change::Added
    }
}

// ---- 底與清單的長相 ----

/// 底裡記的一項（不含路徑）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Item {
    File { size: u64, sha256: String },
    Symlink { target: String },
    Other,
}

#[derive(Debug, Serialize, Deserialize)]
struct BaseRow {
    path: String,
    /// 只在檔名不是 UTF-8 時有：原始位元組的十六進位，讀回來以它為準。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path_hex: Option<String>,
    #[serde(flatten)]
    item: Item,
}

impl BaseRow {
    fn new(path: &[u8], item: Item) -> BaseRow {
        let (path, path_hex) = shown(path);
        BaseRow {
            path,
            path_hex,
            item,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Base {
    format: u32,
    files: Vec<BaseRow>,
}

impl Base {
    /// 換成「原始路徑 → 一項」。`path_hex` 讀不懂回錯。
    fn files(self) -> Result<BTreeMap<Vec<u8>, Item>, String> {
        self.files
            .into_iter()
            .map(|row| {
                let path = match &row.path_hex {
                    Some(h) => unhex(h).ok_or_else(|| format!("path_hex 讀不懂：{h}"))?,
                    None => row.path.into_bytes(),
                };
                Ok((path, row.item))
            })
            .collect()
    }
}

/// 清單的一筆。刪掉的只有路徑與 `change`。
#[derive(Debug, Serialize)]
struct Row {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    path_hex: Option<String>,
    change: Change,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    copied: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    not_copied: Option<&'static str>,
}

impl Row {
    fn new(path: &[u8], change: Change) -> Row {
        let (path, path_hex) = shown(path);
        Row {
            path,
            path_hex,
            change,
            kind: None,
            size: None,
            sha256: None,
            target: None,
            copied: None,
            not_copied: None,
        }
    }
}

/// 清單：執行資料夾的 `changes.json`。
#[derive(Debug, Serialize)]
struct Changes {
    format: u32,
    job: JobId,
    run: u64,
    step: usize,
    entry: u32,
    scanned: u32,
    files: Vec<Row>,
    skipped: Vec<String>,
}

// ---- 路徑與十六進位 ----

/// 顯示用的路徑（讀不出來的位元組換成 �），不是 UTF-8 時另給原始位元組的十六進位。
fn shown(path: &[u8]) -> (String, Option<String>) {
    match std::str::from_utf8(path) {
        Ok(s) => (s.to_string(), None),
        Err(_) => (lossy(path), Some(hex(path))),
    }
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn os(path: &[u8]) -> PathBuf {
    PathBuf::from(OsString::from_vec(path.to_vec()))
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        // 寫進 String 不會失敗。
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}
