//! 資料檔、旁邊的紀錄檔與鎖檔、放它們的資料夾只給本人讀寫；不是 foreman 的東西、共用的位置不動。
//!
//! - 拿掉 `Writer::open_inner` 裡叫 `private::files` 那句，前兩支會紅；拿掉 `own_dir` 的位置判斷，「放在別處」那支會紅。
//! - 「別支程式的檔」：順序換成先收緊再認檔會紅。
//!
//! 邊界：真的檔案權限、真的編好的執行檔與控制程式；保護不到：不支援權限的檔案系統（只印一行，照常開）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::inbox::serve::sock_path;
use foreman::store::private::{make_dir, own_dir};
use foreman::store::writer::Writer;
use rusqlite::Connection;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use store_common::{NO_CRONTAB, clock, new_job, path_with_crontab, temp_dir};

fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

fn set(p: &Path, m: u32) {
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
}

/// 資料檔與旁邊三個檔。
fn all_four(db: &Path) -> [PathBuf; 4] {
    ["", "-wal", "-shm", ".lock"].map(|s| PathBuf::from(format!("{}{s}", db.display())))
}

fn only_mine(db: &Path, when: &str) {
    for f in all_four(db) {
        assert_eq!(mode(&f), 0o600, "{when}：{}", f.display());
    }
}

#[test]
fn a_new_data_file_and_its_neighbours_are_only_yours() {
    let db = temp_dir("private-new").join("f.db");
    let w = Writer::open(&db, clock()).unwrap();
    w.handle().open_job(new_job("試")).unwrap();
    only_mine(&db, "新建的");
}

/// 舊的檔別人讀得到：開來寫一次就收緊，內容照舊；開著時才建的那兩個檔也一樣。
#[test]
fn an_old_readable_data_file_is_tightened_when_opened() {
    let db = temp_dir("private-old").join("f.db");
    let w = Writer::open(&db, clock()).unwrap();
    let job = w.handle().open_job(new_job("試")).unwrap();
    drop(w);
    for f in all_four(&db).iter().filter(|f| f.exists()) {
        set(f, 0o664);
    }
    let w = Writer::open(&db, clock()).unwrap();
    only_mine(&db, "舊的");
    assert_eq!(w.handle().open_job(new_job("再一件")).unwrap(), job + 1);
    only_mine(&db, "寫過之後");
}

/// 路徑打錯指到別支程式的資料檔：不開，也不動它的權限。
#[test]
fn another_programs_file_is_left_alone() {
    let db = temp_dir("private-foreign").join("other.db");
    Connection::open(&db)
        .unwrap()
        .execute_batch("CREATE TABLE notes (x)")
        .unwrap();
    set(&db, 0o644);
    assert!(Writer::open(&db, clock()).is_err());
    assert_eq!(mode(&db), 0o644);
}

#[test]
fn only_a_folder_under_the_data_home_is_tightened() {
    let dir = temp_dir("private-dir");
    let home = dir.join("share");
    let inside = home.join("foreman");
    let shared = dir.join("shared");
    let twin = dir.join("share-other");
    for d in [&inside, &shared, &twin] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("f.db"), "").unwrap();
    }
    std::fs::write(home.join("f.db"), "").unwrap();
    // 從資料夾根底下的連結指到共用位置：照真正的位置算。
    std::os::unix::fs::symlink(&shared, home.join("link")).unwrap();
    for d in [&home, &inside, &shared, &twin] {
        set(d, 0o775);
    }
    for db in [
        shared.join("f.db"),
        twin.join("f.db"),
        home.join("f.db"),
        home.join("link/f.db"),
    ] {
        own_dir(&db, &home);
    }
    for d in [&home, &shared, &twin] {
        assert_eq!(mode(d), 0o775, "{} 不該動", d.display());
    }
    assert_eq!(mode(&inside), 0o775, "還沒輪到它");
    own_dir(&inside.join("f.db"), &home);
    assert_eq!(mode(&inside), 0o700);
}

#[test]
fn new_folders_are_only_yours_and_existing_ones_stay() {
    let dir = temp_dir("private-make");
    set(&dir, 0o755);
    make_dir(&dir.join("a/b")).unwrap();
    assert_eq!(
        (mode(&dir), mode(&dir.join("a")), mode(&dir.join("a/b"))),
        (0o755, 0o700, 0o700)
    );
    make_dir(&dir.join("a/b")).unwrap();
}

/// 真的指令與控制程式：預設位置（`XDG_DATA_HOME`）底下的資料夾新建就只給本人、舊的在控制程式啟動時收緊；
/// `--db` 指到別處時不動那個資料夾，檔照樣收緊。
#[test]
fn the_control_program_tightens_its_own_folder_and_no_other() {
    let dir = temp_dir("private-run");
    let table = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/tables/demo-gates.toml")
        .to_str()
        .unwrap()
        .to_string();
    let path = path_with_crontab(&dir, NO_CRONTAB);
    let foreman = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
        cmd.args(args)
            .env("PATH", &path)
            .env("HOME", &dir)
            .env("XDG_DATA_HOME", dir.join("share"))
            .stdout(Stdio::null());
        cmd
    };
    let elsewhere = dir.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    set(&elsewhere, 0o775);
    let away = elsewhere.join("f.db");
    let usual = dir.join("share/foreman/foreman.db");
    let ledger = dir.join("ledger").to_str().unwrap().to_string();
    let tables = dir.join("t");
    std::fs::create_dir(&tables).unwrap();
    for (db, flag) in [(&usual, None), (&away, Some(away.to_str().unwrap()))] {
        let at = |args: &[&str]| {
            let mut all = args.to_vec();
            all.extend(flag.iter().flat_map(|f| ["--db", f]));
            foreman(&all)
        };
        let new = [
            "job",
            "new",
            &table,
            "--project",
            "demo",
            "--title",
            "試",
            "--given",
            "extra=false",
        ];
        assert!(at(&new).status().unwrap().success());
        let folder = db.parent().unwrap();
        let want = if flag.is_none() {
            assert_eq!(mode(folder), 0o700, "新建的資料夾");
            set(folder, 0o775);
            0o700
        } else {
            0o775
        };
        set(db, 0o644);
        let run = [
            "run",
            "--web-port",
            "0",
            "--ledger",
            &ledger,
            "--tables",
            tables.to_str().unwrap(),
        ];
        let mut child = at(&run).spawn().unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        let mut up = false;
        while !up && Instant::now() < until {
            up = UnixStream::connect(sock_path(db)).is_ok();
            std::thread::sleep(Duration::from_millis(20));
        }
        let got = (mode(folder), all_four(db).map(|f| mode(&f)));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(up, "控制程式 10 秒沒起來");
        assert_eq!(got, (want, [0o600; 4]), "{}", db.display());
    }
}

/// `--db` 指到別支程式的資料檔（剛好也在資料夾根底下）：控制程式不開，也不動人家的資料夾。
#[test]
fn the_control_program_leaves_another_programs_folder_alone() {
    let dir = temp_dir("private-run-foreign");
    let folder = dir.join("share/otherapp");
    std::fs::create_dir_all(&folder).unwrap();
    let db = folder.join("other.db");
    Connection::open(&db)
        .unwrap()
        .execute_batch("CREATE TABLE notes (x)")
        .unwrap();
    set(&folder, 0o755);
    set(&db, 0o644);
    let o = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["run", "--web-port", "0", "--ledger"])
        .arg(dir.join("ledger"))
        .arg("--tables")
        .arg(&dir)
        .arg("--db")
        .arg(&db)
        .env("HOME", &dir)
        .env("XDG_DATA_HOME", dir.join("share"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2), "{o:?}");
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("不是 foreman 的資料檔"),
        "{o:?}"
    );
    assert_eq!((mode(&folder), mode(&db)), (0o755, 0o644));
}

/// 收緊一個小檔（收訊網址）：是捷徑就不動，不然會改到它指的那個。
#[test]
fn a_shortcut_is_not_followed_when_tightening_one_file() {
    let dir = store_common::temp_dir("private-shortcut");
    let (file, folder) = (dir.join("file"), dir.join("folder"));
    std::fs::write(&file, "x").unwrap();
    std::fs::create_dir(&folder).unwrap();
    set(&file, 0o644);
    set(&folder, 0o755);
    for to in [&file, &folder] {
        let link = dir.join("link");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(to, &link).unwrap();
        foreman::store::private::file(&link);
    }
    assert_eq!((mode(&file), mode(&folder)), (0o644, 0o755));
    foreman::store::private::file(&file);
    assert_eq!(mode(&file), 0o600);
}
