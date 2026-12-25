//! 資料檔、旁邊的紀錄檔與鎖檔、放它們的資料夾：只給你這個帳號讀寫。
//!
//! 刻意這樣，改之前先讀：
//! - 只動 foreman 自己的東西：`files` 由寫入端認出是 foreman 的檔之後才叫；`own_dir` 只動資料夾根
//!   （`$XDG_DATA_HOME`，沒設就 `~/.local/share`）底下的，`/tmp`、repo 裡這種位置一律不動（那裡可能有別人的東西）。
//! - 改不了（檔案系統不支援、檔是別的帳號的）印一行、照常開：這是少給別人看，不是擋法，不為它讓控制程式起不來。
//! - 擋不住同一個帳號的程式（包括 AI）：它們跟你是同一個人。
//! - 之後 SQLite 自己新建的 `-wal`、`-shm` 照資料檔的權限，不用一直盯著改。

use crate::cmd_table::say;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::Path;

/// 資料檔與旁邊三個檔：別人有任何權限就改成只有本人讀寫。還沒有的跳過。
pub fn files(db: &Path) {
    tighten(db, 0o600);
    for suffix in ["-wal", "-shm", ".lock"] {
        tighten(&super::writer::beside(db, suffix), 0o600);
    }
}

/// 建放資料檔的資料夾（含上層）：新建的只給本人；已經在的不動。
pub fn make_dir(dir: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

/// 放資料檔的資料夾在 `data_home` 底下某一層（不是它本身）時，改成只給本人；其他位置不動。連結先走到真正的位置再比。
pub fn own_dir(db: &Path, data_home: &Path) {
    let (Ok(db), Ok(root)) = (db.canonicalize(), data_home.canonicalize()) else {
        return;
    };
    if let Some(dir) = db.parent()
        && dir != root
        && dir.starts_with(&root)
    {
        tighten(dir, 0o700);
    }
}

/// 資料檔旁邊的一個小檔（收訊網址）：別人有任何權限就改成只有本人讀寫。
/// 不是一般的檔（捷徑、資料夾）不動：順著捷徑會改到別的東西。
pub fn file(path: &Path) {
    if open_to_others(path).is_some() {
        tighten(path, 0o600);
    }
}

/// 是一般的檔、而且別人有任何權限：回它是哪一個檔（inode）。
pub fn open_to_others(path: &Path) -> Option<u64> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    (meta.is_file() && meta.permissions().mode() & 0o077 != 0).then(|| meta.ino())
}

/// 剛建的暫存檔改成只有本人讀寫；改不了就回錯，不照常用。
pub fn only_mine(path: &Path) -> io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

fn tighten(path: &Path, mode: u32) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.permissions().mode() & 0o077 == 0 {
        return;
    }
    if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)) {
        say(&format!(
            "{} 改不成只有你能讀寫：{e}；照常用",
            path.display()
        ));
    }
}
