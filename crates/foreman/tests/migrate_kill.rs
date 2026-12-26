//! 資料檔升級到一半，升級的那支程式被強制砍掉：資料檔停在原來的版本、工作一件不少、檔沒壞，之後照樣升得上去。
//!
//! 怎麼確定砍在中間：用「下一版」的 `endless` 模式（`next_version/steps.rs`），它的最後一號先塞約 8 MB、再跑一句跑不完的查詢。
//! 8 MB 比資料庫留在記憶體的多，還沒交的內容會先寫進旁邊的 `-wal`：等 `-wal` 超過 4 MB 才砍，這時交易一定開著、也一定寫了一部分。
//!
//! 起點兩種：第 1 版（好幾十號一起升）、現在最新的一版（只升下一版多的那兩號）。`migrate` 改成一號一筆交易的話，
//! 兩種都會停在中間某一號，會紅。
//!
//! 邊界：真的起編好的執行檔、真的 SIGKILL、真的 SQLite。測不到：真的停電（作業系統還沒寫進磁碟的部分不見）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::store::schema::{MIGRATIONS, latest, migrate, version};
use rusqlite::Connection;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use worker_common::{Running, temp_dir, wait_until_or};

/// 等 `-wal` 長到這麼大最多等多久。平常不到 1 秒，60 秒是留給機器忙的餘裕；常常等超過才放寬。
const LIMIT: Duration = Duration::from_secs(60);
/// `-wal` 超過這麼大才砍：樣本資料自己升級寫不到這麼多，超過就是最後一號塞的那 8 MB。
const MID_WAY: u64 = 4 * 1024 * 1024;

/// 第 `n` 版的資料檔，裝那一版的樣本資料。
fn sample(dir: &Path, n: usize) -> PathBuf {
    let db = dir.join("foreman.db");
    let mut conn = Connection::open(&db).unwrap();
    migrate(&mut conn, &MIGRATIONS[..n]).unwrap();
    let rows = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/db/v{n:03}.sql"));
    conn.execute_batch(&std::fs::read_to_string(rows).unwrap())
        .unwrap();
    db
}

/// 資料檔的（版本, 幾件工作, 資料庫自己的完整檢查）。
fn look(db: &Path) -> (i64, i64, String) {
    let conn = Connection::open(db).unwrap();
    let jobs = conn
        .query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
        .unwrap();
    let whole = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    (version(&conn).unwrap(), jobs, whole)
}

/// `job list`：開資料檔就會先升級。`mode` 是下一版的模式，沒給是正式版。
fn job_list(db: &Path, mode: Option<&str>) -> Command {
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_foreman"));
    let mut c = match mode {
        None => Command::new(bin),
        Some(mode) => {
            let next = bin.with_file_name("examples").join("foreman-next");
            assert!(
                next.exists(),
                "找不到 {}；先編：cargo build --locked -p foreman --example foreman-next",
                next.display()
            );
            let mut c = Command::new(next);
            c.env("FOREMAN_NEXT", mode);
            c
        }
    };
    c.args(["job", "list", "--db"])
        .arg(db)
        .env("HOME", db.parent().unwrap())
        .env_remove("XDG_DATA_HOME")
        .stdin(Stdio::null());
    c
}

fn lists(db: &Path, mode: Option<&str>) {
    let out = job_list(db, mode).output().unwrap();
    assert!(out.status.success(), "{mode:?}：{out:?}");
}

#[test]
fn a_kill_in_the_middle_of_an_upgrade_changes_nothing() {
    for from in [1, MIGRATIONS.len()] {
        let dir = temp_dir(&format!("migrate-kill-{from}"));
        let db = sample(&dir, from);
        let before = look(&db);
        assert_eq!(before.0, i64::try_from(from).unwrap());
        assert!(before.1 > 0, "第 {from} 版的樣本沒有工作");
        assert_eq!(before.2, "ok");

        let said = dir.join("said.txt");
        let file = std::fs::File::create(&said).unwrap();
        let mut c = job_list(&db, Some("endless"));
        c.stdout(file.try_clone().unwrap()).stderr(file);
        let mut upgrading = Running(c.spawn().unwrap());
        let wal = dir.join("foreman.db-wal");
        let size = || std::fs::metadata(&wal).map_or(0, |m| m.len());
        wait_until_or(
            LIMIT,
            "升級寫到一半",
            || size() > MID_WAY || upgrading.0.try_wait().unwrap().is_some(),
            || {
                let said = std::fs::read_to_string(&said).unwrap();
                format!("-wal 現在 {} 位元組；它印的：{said}", size())
            },
        );
        assert!(
            upgrading.0.try_wait().unwrap().is_none(),
            "第 {from} 版：還沒砍它就結束了：{}",
            std::fs::read_to_string(&said).unwrap()
        );
        assert_eq!(upgrading.kill().signal(), Some(9));

        assert_eq!(look(&db), before, "第 {from} 版：升到一半被砍，資料檔變了");
        // 正式版照樣開得起來（第 1 版的由它升到最新）。
        lists(&db, None);
        let now = latest(MIGRATIONS);
        assert_eq!(look(&db), (now, before.1, "ok".to_string()));
        // 下一次升級升得上去。
        lists(&db, Some("table"));
        assert_eq!(look(&db), (now + 1, before.1, "ok".to_string()));
    }
}
