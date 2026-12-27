//! `foreman stage init`：建一份帶「測試環境」記號的新資料檔；`foreman stage check`：看一份資料檔帶不帶。
//!
//! 為什麼要有：配對碼只給你本人（見 `cmd_web.rs` 檔頭），AI 就沒辦法自己在真瀏覽器按完網頁驗收新版。
//! 測試環境那份資料檔只放 AI 自己開的練習工作，在那裡按〔核准〕不等於你的同意，所以只有它的碼
//! 編輯器裡的 AI 也取得到（工作裡的 AI 照樣不給，見 `who`）。「只放練習的」由程式查，不是約定：`practice_only`
//! 在登記專案（`set_project`）與組派工單（`watch.rs` 的 `workspace_part`）各查一次。
//!
//! 記號寫在 SQLite 檔頭的 `application_id`（第 68～71 位元組，大端序），不加資料表：加表要一個改版檔，
//! 你那份也會跟著升級；檔頭欄位不改結構，你那份的值永遠是 0。
//!
//! 兩道關，各有測試（`tests/web_pair.rs`），拿掉任一道會紅：
//! 1. 記號只在建檔那一刻寫：路徑上已經有東西（任何檔、壞掉的捷徑）就不建，沒有替現有資料檔加記號的指令。
//! 2. 預設位置（沒給 `--db` 時用的那份，也就是你那份）不認：建不了，就算那裡放了一份帶記號的檔，`is_stage` 也回假。
//!
//! 跟 `cmd_web.rs` 同一條界線：直接下指令改檔頭（`sqlite3`、`dd`）由 `guard/` 擋，
//! AI 自己寫程式去改的擋不住。

use crate::cmd_job;
use crate::cmd_table::say;
use crate::engine::program::github::{is_local, repo_of};
use crate::exit;
use crate::store::Project;
use crate::store::read;
use crate::store::writer::Writer;
use crate::who::REFUSED;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// 測試環境的記號：字面是 FSTG。只在這裡定義一次。
pub const STAGE_ID: i32 = 0x4653_5447;

/// 測試環境的工作從這號起算。工作分支名是 `foreman/<月日>-<工作編號>`，兩套共用練習 repo：
/// 編號都從 1 起的話，同一天兩邊的工作 2 會開出同名分支；你那邊合併後 GitHub 把分支刪了，這邊查遠端看不到，
/// 就開出同名分支、接到你那邊已經合併的 PR（2026-12-21 真的撞過）。你那份要開到十萬件才會撞到這裡。
pub const FIRST_JOB: i64 = 100_001;

/// 測試環境與接真的 GitHub 的開發版准動的 repo。那兩種 AI 自己就按得了合併：加一個進來，等於准 AI 不經使用者合併它。
/// `scripts/stage.sh` 的 `PLAYGROUND` 要在裡面（`tests/stage_script.rs` 比著）。
pub const PRACTICE_REPOS: [&str; 1] = ["yukaisu/foreman-playground"];

/// 這個專案是不是練習用的：沒有遠端、遠端是本機資料夾（推不上 GitHub）、或在名單上。看不懂的網址不准。
pub fn practice_only(p: &Project) -> Result<(), String> {
    let Some(remote) = p.remote.as_deref().filter(|r| !is_local(r)) else {
        return Ok(());
    };
    if listed(remote) {
        return Ok(());
    }
    Err(format!(
        "{REFUSED}這裡 AI 自己就按得了合併（測試環境，或接真的 GitHub 的開發版），所以只准動練習專案（{}），專案 {} 的遠端是 {remote}。真的專案登記在正式版，合併由使用者按。",
        PRACTICE_REPOS.join("、"),
        p.name
    ))
}

/// 遠端在練習專案名單上。統計拿它分「練習的」：沒有遠端的專案可能是真的，不能用 `practice_only`。
pub fn listed(remote: &str) -> bool {
    repo_of(remote).is_some_and(|repo| PRACTICE_REPOS.iter().any(|r| r.eq_ignore_ascii_case(&repo)))
}

/// 開發版不碰正式那份，明寫 `--db` 也一樣：它把下指令的人都當成你本人（`who::test_as`），開了就能替你核准，
/// 也會把那份升級到正式版打不開。`Writer` 開檔前叫；不經過 `Writer` 就動得到它的五個指令自己另外叫：
/// `run`、`claude-check`（寫旁邊的 `-claude`）、`selfcheck`（結果交給開著的控制程式去寫）、`backup`（會擠掉舊的備份）、
/// `access accept`（寫旁邊那份認得的名單）。正式建置一律准。
pub fn refuse_real_db(db: &Path) -> Result<(), String> {
    #[cfg(debug_assertions)]
    if is_one_of(db, &real_dbs()) {
        return Err(format!(
            "{REFUSED}這是開發版，不碰正式的資料檔（{}）。要試就用 --db 指到別的檔；只看內容的指令（job list、job show）在資料檔格式跟這一版一樣時照常能用，不一樣就用正式版看。",
            db.display()
        ));
    }
    let _ = db;
    Ok(())
}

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
                    "編輯器裡的 AI 也取得到配對碼；工作編號從 {FIRST_JOB} 起。不要拿它放正式的工作。"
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
    if default_places().is_empty() {
        return Err(
            "算不出沒給 --db 時用的那份在哪（沒有 HOME，系統帳號資料也讀不到），寧可不建"
                .to_string(),
        );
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
    read::mark(db) == Some(STAGE_ID)
}

/// `db` 是不是沒給 `--db` 時用的那份的位置。三個算法都算：`XDG_DATA_HOME` 算出來的、環境變數 `HOME` 的
/// `~/.local/share` 那份、系統帳號資料（`/etc/passwd`）裡這個使用者家目錄的那份——換掉或拿掉環境變數也認得出你那份。
/// 資料夾解開捷徑後比路徑；兩邊的檔都在時另比是不是同一個檔（硬連結也認得出）。
fn is_default(db: &Path) -> bool {
    is_one_of(db, &default_places())
}

fn is_one_of(db: &Path, places: &[PathBuf]) -> bool {
    let here = resolved(db);
    let same_file = |a: &Path, b: &Path| {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
            _ => false,
        }
    };
    places.iter().any(|d| {
        here.as_ref()
            .is_some_and(|h| resolved(d).is_some_and(|d| &d == h))
            || same_file(db, d)
    })
}

/// 沒給 `--db` 時可能用的那份的位置（見 `is_default`）。一個都算不出時是空的。
fn default_places() -> Vec<PathBuf> {
    places_from(
        std::env::var_os("XDG_DATA_HOME"),
        std::env::var_os("HOME"),
        account_home(),
    )
}

/// 系統帳號資料裡這個使用者的家目錄。
fn account_home() -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let uid = std::fs::metadata("/proc/self").ok()?.uid();
    passwd_home(&std::fs::read_to_string("/etc/passwd").ok()?, uid)
}

/// 正式那份的位置，不看環境變數：測試把 `HOME`、`XDG_DATA_HOME` 換成暫存資料夾，看了會擋到它們自己的檔。
/// 帳號資料讀不到（`/etc/passwd` 沒有這個使用者）時是空的、不擋，是刻意的：擋的話，那種機器上每支開資料檔的測試都會失敗。
#[cfg(debug_assertions)]
pub fn real_dbs() -> Vec<PathBuf> {
    let account = cmd_job::db_path(None, None, account_home().map(OsString::from));
    account.into_iter().chain(test_real_db()).collect()
}

/// 只會多擋一份，給測試用，才不必拿真的那份來試。
#[cfg(debug_assertions)]
fn test_real_db() -> Option<PathBuf> {
    std::env::var_os("FOREMAN_TEST_REAL_DB").map(PathBuf::from)
}

/// `default_places` 只看輸入的那一半（`tests/web_pair.rs` 直接驗）：`XDG_DATA_HOME` 算的、環境變數 `HOME` 的、
/// 系統帳號資料裡家目錄的，算得出來的都列。
pub fn places_from(
    data: Option<OsString>,
    home: Option<OsString>,
    account_home: Option<String>,
) -> Vec<PathBuf> {
    [
        cmd_job::db_path(None, data, home.clone()),
        cmd_job::db_path(None, None, home),
        cmd_job::db_path(None, None, account_home.map(OsString::from)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// 系統帳號資料（`/etc/passwd` 的內容）裡使用者 `uid` 的家目錄：不吃環境變數。不是 `/` 開頭的不算。
pub fn passwd_home(passwd: &str, uid: u32) -> Option<String> {
    let uid = uid.to_string();
    passwd
        .lines()
        .map(|l| l.split(':').collect::<Vec<_>>())
        .find(|f| f.len() >= 6 && f[2] == uid)
        .map(|f| f[5].to_string())
        .filter(|h| h.starts_with('/'))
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
