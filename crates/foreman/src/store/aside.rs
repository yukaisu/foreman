//! 資料檔旁邊暫放副本的資料夾（試跑的 `<資料檔>.selfcheck/`、備份的 `<資料檔>.backup/`、`<資料檔>.backup-daily/`）：
//! 只有你進得去（副本裡有全部工作的內容）、一次只給一支程式用、清掉上次留下的副本。

use super::writer::DbLock;
use std::fs::{OpenOptions, Permissions};
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// 副本的檔名。清的時候只碰它與 SQLite 在旁邊建的兩個。
pub(crate) const COPY: &str = "copy.db";
const COPY_FILES: [&str; 3] = [COPY, "copy.db-wal", "copy.db-shm"];

/// 建資料夾並拿裡面的鎖 `name`；`what` 是拿它做什麼（「試跑」「備份」），寫進回的那句話。
/// 鎖檔不刪（刪了別人可能正拿著，理由同 `Writer::open`）。
pub(crate) fn lock(dir: &Path, name: &str, what: &str) -> Result<DbLock, String> {
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::set_permissions(dir, Permissions::from_mode(0o700)))
        .map_err(|e| format!("建不了{what}的資料夾 {}：{e}", dir.display()))?;
    let path = dir.join(name);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("開不了 {}：{e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(DbLock(file)),
        Err(std::fs::TryLockError::WouldBlock) => {
            Err(format!("另一個{what}正在跑（拿著 {}）", path.display()))
        }
        Err(std::fs::TryLockError::Error(e)) => Err(format!("拿不到 {}：{e}", path.display())),
    }
}

/// 刪掉副本；本來就不在不算錯。
pub(crate) fn clear(dir: &Path) -> Result<(), String> {
    for name in COPY_FILES {
        let path = dir.join(name);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(format!("刪不掉 {}：{e}", path.display()));
            }
            _ => {}
        }
    }
    Ok(())
}
