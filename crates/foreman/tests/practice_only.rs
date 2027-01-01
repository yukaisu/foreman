//! 不是正式的那一套（測試環境、開發版）動不到真的專案與正式的資料檔。
//!
//! 邊界：「正式的資料檔」用 `FOREMAN_TEST_REAL_DB` 指到暫存檔代替（只會多擋、不會少擋），不碰這台真的那份；
//! 真的那份的位置怎麼算只比路徑、不開檔。組派工單那一刻的檢查在 `tests/watch_tick.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "exec_file/mod.rs"]
mod exec_file;
mod store_common;

use foreman::cmd_job::db_path;
use foreman::cmd_stage::{FIRST_JOB, STAGE_ID, passwd_home, real_dbs};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{By, Project, StoreError};
use std::path::Path;
use std::process::{Command, Output};
use store_common::{clock, scratch, temp_dir};

fn project(remote: Option<&str>) -> Project {
    Project {
        name: "p".to_string(),
        path: "/srv/p".to_string(),
        remote: remote.map(String::from),
        branch: "main".to_string(),
        checks: None,
        pick: None,
        ui_paths: None,
        lessons: None,
        pr_title: None,
        keep_running: None,
        only_you: None,
        merge_behind: false,
    }
}

const PRACTICE: [Option<&str>; 5] = [
    None,
    Some("/srv/hub.git"),
    Some("https://github.com/yukaisu/foreman-playground.git"),
    Some("git@github.com:YuKaiSu/Foreman-Playground"),
    Some("ssh://git@github.com/yukaisu/foreman-playground.git"),
];
const REAL: [&str; 4] = [
    "https://github.com/someone/shop.git",
    "https://github.com/yukaisu/foreman-playground-2",
    "https://example.com/yukaisu/foreman-playground.git",
    "看不懂的",
];

/// 拿掉 `set_project` 開頭那道會紅。
#[test]
fn a_stage_file_registers_only_practice_projects() {
    let db = temp_dir("practice-stage").join("foreman.db");
    let w = Writer::create_marked(&db, clock(), STAGE_ID, FIRST_JOB).unwrap();
    for remote in PRACTICE {
        let p = project(remote);
        w.handle().set_project(p.clone(), By::Cli).unwrap();
        assert_eq!(Reader::open(&db).unwrap().project("p").unwrap(), Some(p));
    }
    let before = Reader::open(&db).unwrap().project("p").unwrap();
    for remote in REAL {
        let got = w.handle().set_project(project(Some(remote)), By::Cli);
        let Err(StoreError::Inbox(why)) = got else {
            panic!("{remote}：{got:?}")
        };
        assert!(
            why.contains(remote) && why.contains("yukaisu/foreman-playground"),
            "{why}"
        );
        assert_eq!(Reader::open(&db).unwrap().project("p").unwrap(), before);
    }
}

#[test]
fn an_ordinary_file_registers_any_project() {
    let db = temp_dir("practice-plain").join("foreman.db");
    let w = Writer::open(&db, clock()).unwrap();
    for remote in REAL {
        w.handle()
            .set_project(project(Some(remote)), By::Cli)
            .unwrap();
    }
}

fn new_job(db: &Path, real: Option<&Path>) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
    let table = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/tables/demo-gates.toml"
    );
    c.args(["job", "new", table, "--project", "foreman", "--title", "t"])
        .args(["--given", "extra=false", "--db"])
        .arg(db)
        .env("HOME", db.parent().unwrap());
    if let Some(real) = real {
        c.env("FOREMAN_TEST_REAL_DB", real);
    }
    c.output().unwrap()
}

/// 開發版碰到正式那份：不開，旁邊一個檔都不多；捷徑、硬連結指過去也一樣。拿掉 `open_inner` 開頭那行會紅。
#[test]
fn a_dev_build_never_opens_the_real_file_for_writing() {
    let dir = temp_dir("practice-real");
    let (real, link, hard) = (
        dir.join("a/foreman.db"),
        dir.join("b/x.db"),
        dir.join("c/y.db"),
    );
    for p in [&real, &link, &hard] {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    }
    std::fs::write(&real, "").unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    std::fs::hard_link(&real, &hard).unwrap();
    for db in [&real, &link, &hard] {
        let o = new_job(db, Some(&real));
        let said = String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned();
        assert_eq!(o.status.code(), Some(2), "{said}");
        assert!(said.contains("這是開發版，不碰正式的資料檔"), "{said}");
        let beside = std::fs::read_dir(db.parent().unwrap()).unwrap().count();
        assert_eq!(beside, 1, "旁邊多了檔");
        assert_eq!(std::fs::metadata(&real).unwrap().len(), 0, "檔被寫了");
    }
    // 還沒建的也不建。
    let missing = dir.join("a/none.db");
    assert_eq!(new_job(&missing, Some(&missing)).status.code(), Some(2));
    assert!(!missing.exists());
    // 別的檔照收。
    let o = new_job(&dir.join("other.db"), Some(&real));
    assert_eq!(o.status.code(), Some(0), "{o:?}");
}

/// 正式那份在系統帳號資料寫的家目錄底下，不看環境變數。
#[test]
fn the_real_place_comes_from_the_account_not_the_environment() {
    use std::os::unix::fs::MetadataExt;
    let uid = std::fs::metadata("/proc/self").unwrap().uid();
    let home = passwd_home(&std::fs::read_to_string("/etc/passwd").unwrap(), uid);
    let real = db_path(None, None, home.map(Into::into)).unwrap();
    assert!(real_dbs().contains(&real), "{:?}", real_dbs());
}

/// 換掉 `HOME`、`XDG_DATA_HOME` 也一樣：把這支測試程式自己再叫起來，只跑上面那支。
#[test]
fn changing_the_environment_does_not_move_the_real_place() {
    let dir = temp_dir("practice-env");
    let o = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &scratch::test_name(
                module_path!(),
                "the_real_place_comes_from_the_account_not_the_environment",
            ),
        ])
        .env("HOME", &dir)
        .env("XDG_DATA_HOME", dir.join("data"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success() && said.contains("1 passed"), "{said}");
}

/// 不經過 `Writer` 就動得到正式那份的五個指令：一樣先停，`-claude` 資料夾不會出現。拿掉任一處的 `refuse_real_db` 會紅。
#[test]
fn a_dev_build_leaves_nothing_beside_the_real_file() {
    let dir = temp_dir("practice-beside");
    let (db, claude) = (dir.join("a/foreman.db"), dir.join("claude"));
    std::fs::create_dir_all(dir.join("a")).unwrap();
    std::fs::write(&db, "").unwrap();
    exec_file::write(&claude, "#!/bin/sh\necho '9.9.9 (Claude Code)'\n");
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    let tables = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tables");
    let check = ["claude-check", "--candidate", claude.to_str().unwrap()];
    for args in [
        &[
            "run",
            "--web-port",
            "0",
            "--ai",
            "claude",
            "--tables",
            tables,
        ][..],
        &check,
        &["selfcheck"],
        &["access", "accept"],
        &["backup", "--to", dir.to_str().unwrap()],
        &["backup", "put-back", "--from", dir.to_str().unwrap()],
    ] {
        let o = Command::new("timeout")
            .args(["60", env!("CARGO_BIN_EXE_foreman")])
            .args(args)
            .arg("--db")
            .arg(&db)
            .env("PATH", &path)
            .env("HOME", &dir)
            .env("FOREMAN_TEST_REAL_DB", &db)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(2), "{args:?}：{said}");
        assert!(said.contains("這是開發版"), "{args:?}：{said}");
        assert_eq!(
            std::fs::read_dir(dir.join("a")).unwrap().count(),
            1,
            "{args:?}"
        );
    }
}

/// 只看內容的指令：格式一樣時照常；較舊時看就得先升級，所以不收、檔不動。
#[test]
fn looking_works_only_when_no_upgrade_is_needed() {
    let db = temp_dir("practice-look").join("foreman.db");
    assert_eq!(new_job(&db, None).status.code(), Some(0));
    let look = || {
        let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
        c.args(["job", "list", "--db"])
            .arg(&db)
            .env("FOREMAN_TEST_REAL_DB", &db);
        c.output().unwrap().status.code()
    };
    assert_eq!(look(), Some(0));
    let conn = rusqlite::Connection::open(&db).unwrap();
    let now: i64 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    conn.pragma_update(None, "user_version", now - 1).unwrap();
    assert_eq!(look(), Some(2));
    let after: i64 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(after, now - 1, "檔被升級了");
}
