//! `foreman stage init`：建一份帶「測試環境」記號的新資料檔；`foreman stage check`：看一份資料檔帶不帶。
//!
//! 為什麼要有：配對碼在 Claude Code 裡一律不給（見 `cmd_web.rs` 檔頭），AI 就沒辦法自己在真瀏覽器按完網頁驗收新版。
//! 測試環境那份資料檔只放 AI 自己開的練習工作，在那裡按〔核准〕不等於你的同意，所以只有它取得到碼。
//!
//! 記號寫在 SQLite 檔頭的 `application_id`（第 68～71 位元組，大端序），不加資料表：加表要一個改版檔，
//! 你那份也會跟著升級；檔頭欄位不改結構，你那份的值永遠是 0。
//!
//! 兩道關，各有測試（`tests/web_pair.rs`），拿掉任一道會紅：
//! 1. 記號只在建檔那一刻寫：路徑上已經有東西（任何檔、壞掉的捷徑）就不建，沒有替現有資料檔加記號的指令。
//! 2. 預設位置（沒給 `--db` 時用的那份，也就是你那份）不認：建不了，就算那裡放了一份帶記號的檔，`is_stage` 也回假。
//!
//! 跟 `cmd_web.rs` 同一條界線：擋得住不小心，擋不住故意。自己用 sqlite3 改檔頭是故意的。

use crate::cmd_job;
use crate::cmd_table::say;
use crate::exit;
use crate::store::writer::Writer;
use std::ffi::OsString;
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// 測試環境的記號：字面是 FSTG。只在這裡定義一次。
pub const STAGE_ID: i32 = 0x4653_5447;

/// 測試環境的工作從這號起算。工作分支名是 `foreman/<月日>-<工作編號>`，兩套共用練習 repo：
/// 編號都從 1 起的話，同一天兩邊的工作 2 會開出同名分支；你那邊合併後 GitHub 把分支刪了，這邊查遠端看不到，
/// 就開出同名分支、接到你那邊已經合併的 PR（2026-12-21 真的撞過）。你那份要開到十萬件才會撞到這裡。
pub const FIRST_JOB: i64 = 100_001;

/// SQLite 檔頭的開頭 16 個位元組。
const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// `args` 是 `stage` 後面的參數。回結束碼。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let (init, db) = match parse(args) {
        Ok(all) => all,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return exit::BAD_INPUT;
        }
    };
    if init {
        match init_at(&db) {
            Ok(()) => {
                say(&format!("測試環境資料檔建好了：{}", show(&db)));
                say(&format!(
                    "在 Claude 裡也取得到配對碼；工作編號從 {FIRST_JOB} 起。不要拿它放正式的工作。"
                ));
                exit::OK
            }
            Err(why) => {
                eprintln!("不建：{why}");
                exit::BAD_INPUT
            }
        }
    } else if is_stage(&db) {
        say(&format!("是測試環境的資料檔：{}", show(&db)));
        exit::OK
    } else {
        say(&format!(
            "不是測試環境的資料檔（沒有記號、讀不到，或是預設位置那份）：{}",
            show(&db)
        ));
        exit::NOT_DONE
    }
}

/// 回（是不是 init, `--db` 給的資料檔）。兩個指令都一定要給 `--db`：不給就是預設位置，那裡一律不是測試環境。
fn parse(args: &[OsString]) -> Result<(bool, PathBuf), String> {
    let init = match args.first().map(|a| a.to_string_lossy()) {
        Some(a) if a == "init" => true,
        Some(a) if a == "check" => false,
        Some(a) => return Err(format!("stage 後面要接 init 或 check，給的是 {a}")),
        None => return Err("stage 後面要接 init 或 check".to_string()),
    };
    match &args[1..] {
        [flag, db] if flag == "--db" && !db.is_empty() => Ok((init, db.into())),
        [flag] | [flag, _] if flag == "--db" => Err("--db 後面要接一個值".to_string()),
        [] => Err("要給 --db <資料檔>：測試環境的資料檔不放在預設位置".to_string()),
        [other, ..] => Err(format!("不認得的參數：{}", other.to_string_lossy())),
    }
}

/// 建檔、寫記號、升到最新結構。失敗時已經建出來的空檔留著（路徑上有東西，下次照樣不建，要人自己看）。
fn init_at(db: &Path) -> Result<(), String> {
    if db.symlink_metadata().is_ok() {
        return Err(format!(
            "{} 已經有東西了；記號只寫在新建的檔，不替現有的檔加",
            show(db)
        ));
    }
    if is_default(db) {
        return Err(format!(
            "{} 是沒給 --db 時用的那份的位置，那裡一律不當測試環境",
            show(db)
        ));
    }
    // 先佔住路徑（已經有人放了就失敗），檢查與建檔之間沒有空檔讓別人塞一份進來。
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(db)
        .map_err(|e| format!("建不了 {}：{e}", show(db)))?;
    drop(
        Writer::create_marked(db, cmd_job::clock(), STAGE_ID, FIRST_JOB)
            .map_err(|e| format!("建不了資料檔：{e}"))?,
    );
    if !is_stage(db) {
        return Err(format!("建好了但讀不回記號：{}", show(db)));
    }
    Ok(())
}

/// 帶記號、而且不是預設位置那份。讀不到（不在、太短、不是 SQLite）當沒有。控制程式開著時一樣讀得到（檔頭在主檔）。
pub fn is_stage(db: &Path) -> bool {
    !is_default(db) && marked(db)
}

/// 檔頭寫著測試環境的記號。
fn marked(db: &Path) -> bool {
    let mut head = [0u8; 72];
    let read = std::fs::File::open(db).and_then(|mut f| f.read_exact(&mut head));
    read.is_ok()
        && head.starts_with(SQLITE_MAGIC)
        && i32::from_be_bytes([head[68], head[69], head[70], head[71]]) == STAGE_ID
}

/// `db` 是不是沒給 `--db` 時用的那份的位置。`XDG_DATA_HOME` 算出來的與 `~/.local/share` 那份都算：
/// 換掉 `XDG_DATA_HOME` 也認得出你那份。資料夾解開捷徑後比，檔名照字比。
fn is_default(db: &Path) -> bool {
    let data = std::env::var_os("XDG_DATA_HOME");
    let home = std::env::var_os("HOME");
    let Some(here) = resolved(db) else {
        return false;
    };
    [
        cmd_job::db_path(None, data, home.clone()),
        cmd_job::db_path(None, None, home),
    ]
    .into_iter()
    .flatten()
    .any(|d| resolved(&d).is_some_and(|d| d == here))
}

/// 解開捷徑之後的完整路徑：檔在就連檔本身一起解（指到預設位置那份的捷徑也認得出），
/// 不在就解父資料夾；父資料夾也不在回空的（不在的地方不會是預設位置那份）。
fn resolved(path: &Path) -> Option<PathBuf> {
    if let Ok(full) = std::fs::canonicalize(path) {
        return Some(full);
    }
    let name = path.file_name()?;
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    Some(std::fs::canonicalize(parent).ok()?.join(name))
}

/// 給人看的完整路徑（相對路徑補成從現在的資料夾起算）。
fn show(db: &Path) -> String {
    resolved(db)
        .unwrap_or_else(|| db.to_path_buf())
        .display()
        .to_string()
}
