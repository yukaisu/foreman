//! 產出資料夾：每件工作一個，放給使用者看的檔（AI 放進 `foreman-to-user/` 的）與每一版示意圖（`mockups/<n>/`）。
//! 工作做完或放棄後都留著，不自動刪。網頁照 `outputs.dir` 列它（`web/data/files.rs`），位置跟那邊一致。
//!
//! 兩段接力，大檔不拖慢巡查：
//! 1. 工人（只管一件工作）在 AI 說這格做完時把檔複製到暫存處 `<上層>/.foreman-staging/j<工作>-r<執行>/`：
//!    一般檔放 `files/`、示意圖放 `mockups/`（`gave.rs`）。
//! 2. 巡查收結果時（`watch.rs` 的 `take_result`）用硬連結放進產出資料夾（同一顆磁碟上給同一個檔多一個名字，瞬間完成、
//!    不多佔空間），放好才把結果送給資料檔（先放檔再記帳：資料檔說有第 n 版示意圖，圖就一定在）。
//!
//! 暫存處跟產出資料夾在同一個上層底下，一定同一顆磁碟。一般檔先連到暫存處的 `placing/`、再改名搬進產出資料夾最上層：
//! 改名會蓋掉同名的舊檔，產出資料夾裡不會出現暫存名（網頁清單看不到半成品）。

use crate::store::JobId;
use crate::store::said::Image;
use crate::workspace::remove_tree;
use std::path::{Path, PathBuf};

/// 暫存處的上層，放在產出資料夾旁邊（點開頭：網頁與 VSCode 預設不顯示）。
pub const STAGING: &str = ".foreman-staging";
/// 暫存處裡一般檔、示意圖、正在放的各一個資料夾。
pub const FILES: &str = "files";
pub const MOCKUPS: &str = "mockups";
const PLACING: &str = "placing";

/// 產出資料夾名字裡標題最多取幾個字。
const TITLE_CHARS: usize = 30;

/// 放產出資料夾的上層 `root` 旁的暫存處上層。
pub fn staging_root(root: &Path) -> PathBuf {
    root.join(STAGING)
}

/// 一次執行的暫存處。
pub fn staging_dir(staging_root: &Path, job: JobId, run: u64) -> PathBuf {
    staging_root.join(format!("j{job}-r{run}"))
}

/// 產出資料夾的名字：`<工作編號>-<標題前 30 個字>`，拿掉 `/`、`\`、控制字元、開頭的點，空白換成 `-`。
pub fn dir_name(job: JobId, title: &str) -> String {
    let mut short: String = title
        .trim()
        .chars()
        .filter(|c| !matches!(c, '/' | '\\') && !c.is_control())
        .map(|c| if c.is_whitespace() { '-' } else { c })
        .take(TITLE_CHARS)
        .collect();
    while short.starts_with('.') {
        short.remove(0);
    }
    if short.is_empty() {
        job.to_string()
    } else {
        format!("{job}-{short}")
    }
}

/// 在 `root` 底下建這件工作的產出資料夾，回它的路徑。同名的已經在而且不是空的就接 `-2`、`-3`；
/// 空的照用（上次建好、還沒記帳就被砍）。
pub fn make_dir(root: &Path, job: JobId, title: &str) -> Result<PathBuf, String> {
    let base = dir_name(job, title);
    let mut n = 1;
    loop {
        let name = if n == 1 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        let dir = root.join(&name);
        match std::fs::read_dir(&dir).map(|mut d| d.next().is_some()) {
            Ok(true) => n += 1,
            Ok(false) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir_all(&dir)
                    .map_err(|e| format!("產出資料夾 {} 建不了：{e}", dir.display()))?;
                return Ok(dir);
            }
            Err(e) => return Err(format!("產出資料夾 {} 讀不了：{e}", dir.display())),
        }
    }
}

/// 暫存處 `files/` 底下的 `names` 放進產出資料夾最上層，同名的蓋掉。
pub fn place_files(staging: &Path, out: &Path, names: &[String]) -> Result<(), String> {
    if names.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(out)
        .map_err(|e| format!("產出資料夾 {} 建不了：{e}", out.display()))?;
    let placing = staging.join(PLACING);
    std::fs::create_dir_all(&placing)
        .map_err(|e| format!("暫存處 {} 建不了：{e}", placing.display()))?;
    for name in names {
        let from = staging.join(FILES).join(name);
        let mid = placing.join(name);
        remove_tree(&mid)?;
        std::fs::hard_link(&from, &mid)
            .map_err(|e| format!("{} 連不到 {}：{e}", from.display(), mid.display()))?;
        let to = out.join(name);
        std::fs::rename(&mid, &to)
            .map_err(|e| format!("{} 放不進產出資料夾 {}：{e}", name, out.display()))?;
    }
    Ok(())
}

/// 第 `n` 版示意圖的位置：`<產出資料夾>/mockups/<n>/`。拼法的正本在網頁那邊（`files::mockup_dir`），放與給用同一支。
pub fn mockup_dir(out: &Path, n: i64) -> PathBuf {
    crate::web::data::files::mockup_dir(&out.to_string_lossy(), n)
}

/// 暫存處 `mockups/` 底下的圖放進第 `n` 版的位置：先清掉那裡殘留的（上次放到一半、還沒記帳就被砍），再一張張連進去。
pub fn place_mockup(staging: &Path, out: &Path, n: i64, images: &[Image]) -> Result<(), String> {
    let dir = mockup_dir(out, n);
    remove_tree(&dir)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("示意圖資料夾 {} 建不了：{e}", dir.display()))?;
    for image in images {
        let from = staging.join(MOCKUPS).join(&image.name);
        let to = dir.join(&image.name);
        std::fs::hard_link(&from, &to)
            .map_err(|e| format!("示意圖 {} 放不進 {}：{e}", image.name, dir.display()))?;
    }
    Ok(())
}
