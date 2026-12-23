//! 看資料檔帶不帶測試環境的記號（`cmd_stage::is_stage`），不能弄壞正開著它的控制程式。
//!
//! 守的：Linux 上同一支程式關掉一個檔的任何把手，就放掉它對那個檔的鎖。看記號時自己開檔再關，控制程式的鎖就沒了，
//! 之後別的程式開關一次資料檔會把 `-wal` 收走，控制程式讀檔全回 disk I/O error。把 `marked` 換回自己開檔會紅。
//! 另守：看一份沒人開著的資料檔，旁邊不多出檔；路徑有空白、`?`、`#`、`%` 也認得。
//! 邊界：別的程式是真的另一支行程（系統的 python3）；控制程式用同一支程式裡的寫入者加讀取者代替。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::cmd_stage::{FIRST_JOB, STAGE_ID, is_stage};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use std::path::Path;
use std::process::Command;
use store_common::{clock, new_job, temp_dir};

/// 另一支程式：開一下資料檔、讀一句、關掉。用 python：這支程式內附的 SQLite 關檔時不收 `-wal`，重現不了；
/// 你或 AI 平常拿來看資料檔的是系統的 python、sqlite3，會收。
const OPEN_AND_CLOSE: &str = "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); \
     print(c.execute('select count(*) from jobs').fetchone()[0]); c.close()";

fn jobs_seen_by_other(db: &Path) -> String {
    let out = Command::new("python3")
        .args(["-c", OPEN_AND_CLOSE])
        .arg(db)
        .output()
        .expect("要有 python3");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn names(dir: &Path) -> Vec<String> {
    let mut all: Vec<String> = (std::fs::read_dir(dir).unwrap())
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

#[test]
fn looking_at_the_mark_keeps_the_running_daemon_readable() {
    let dir = temp_dir("stage-mark-lock");
    let db = dir.join("foreman.db");
    let writer = Writer::create_marked(&db, clock(), STAGE_ID, FIRST_JOB).unwrap();
    let reader = Reader::open(&db).unwrap();
    let id = writer.handle().open_job(new_job("一件")).unwrap();
    assert!(is_stage(&db));
    assert_eq!(jobs_seen_by_other(&db), "1");
    assert!(
        dir.join("foreman.db-wal").exists(),
        "寫入日誌被別的程式收走了"
    );
    // 日誌被收走的話，之後寫的只進已經刪掉的檔，別的程式看不到。
    let again = writer.handle().open_job(new_job("再一件")).unwrap();
    assert_eq!(jobs_seen_by_other(&db), "2");
    for job in [id, again] {
        assert!(reader.job(job).unwrap().is_some(), "讀不到工作 {job}");
    }
}

#[test]
fn looking_leaves_no_new_files_and_reads_odd_paths() {
    let dir = temp_dir("stage-mark-path").join("a b?c#d%41 中");
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("foreman.db");
    drop(Writer::create_marked(&db, clock(), STAGE_ID, FIRST_JOB).unwrap());
    let before = names(&dir);
    assert!(is_stage(&db));
    assert!(!is_stage(&dir.join("missing.db")));
    assert_eq!(names(&dir), before);
}

/// 控制程式把寫入日誌搬回主檔的途中，檔頭寫的頁數會比檔案實際的多：照樣認得出記號。
#[test]
fn a_file_still_growing_is_recognised() {
    let dir = temp_dir("stage-mark-growing");
    let db = dir.join("foreman.db");
    drop(Writer::create_marked(&db, clock(), STAGE_ID, FIRST_JOB).unwrap());
    let len = std::fs::metadata(&db).unwrap().len();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&db)
        .unwrap()
        .set_len(len - 4096)
        .unwrap();
    assert!(is_stage(&db));
}
