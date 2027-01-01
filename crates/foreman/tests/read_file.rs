//! 讀 AI 可能動過手腳的檔（`foreman::read_file`）與巡查那條執行緒另外幾個會讀到的地方：換成管道、連結、
//! 太大的檔都要馬上回錯。
//!
//! 邊界：檔都是真的（暫存資料夾裡用 `mkfifo`、連結建）。執行資料夾那六個檔整輪走一遍在 tests/watch_tick.rs。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::read_file::{is_odd, read_linked, read_regular, read_unlinked};
use foreman::worker::editor::{Editor, check, entry_of};
use std::io::ErrorKind;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;
use store_common::temp_dir;

/// 在另一條執行緒跑 `f`，5 秒沒回來就紅（卡住的那條留著，測試結束就跟著沒了）。
fn soon<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    rx.recv_timeout(Duration::from_secs(5)).expect("卡住了")
}

/// 這條執行緒到現在總共讀了幾個位元組（含讀這份紀錄自己）。
fn bytes_read() -> u64 {
    let io = std::fs::read_to_string("/proc/thread-self/io").unwrap();
    let n = io.lines().find_map(|l| l.strip_prefix("rchar: "));
    n.unwrap().parse().unwrap()
}

fn pipe(at: &Path) {
    let made = std::process::Command::new("mkfifo").arg(at).status();
    assert!(made.unwrap().success());
}

#[test]
fn only_a_plain_file_within_the_limit_is_read() {
    let dir = temp_dir("read-file");
    let at = |n: &str| dir.join(n);
    std::fs::write(at("ok"), "12345").unwrap();
    std::os::unix::fs::symlink(at("ok"), at("link")).unwrap();
    std::fs::create_dir(at("folder")).unwrap();
    pipe(&at("pipe"));
    std::os::unix::fs::symlink(at("pipe"), at("to-pipe")).unwrap();
    assert_eq!(read_regular(&at("ok"), 5).unwrap().0, b"12345");
    assert_eq!(
        read_regular(&at("ok"), 4).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    assert_eq!(
        read_regular(&at("none"), 5).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    // 只讀到上限就停，不是整份讀進來再量：看這條執行緒真的讀了多少。不開到 1 TB 靠「讀不完」來判：
    // foreman 跑自己的檢查時單一個檔最多 10 GB（`worker/service.rs` 的 `LIMITS`），開更大的整支測試會被系統停掉。
    let huge = at("huge");
    std::fs::File::create(&huge)
        .unwrap()
        .set_len(3 << 30)
        .unwrap();
    let (got, bytes) = soon(move || {
        let before = bytes_read();
        let got = read_regular(&huge, 5);
        (got, bytes_read() - before)
    });
    assert_eq!(got.unwrap_err().kind(), ErrorKind::InvalidData);
    assert!(bytes < 1 << 20, "讀了 {bytes} 位元組");
    for odd in ["link", "folder", "pipe"] {
        let file = at(odd);
        assert!(
            is_odd(&soon(move || read_regular(&file, 5)).unwrap_err()),
            "{odd}"
        );
    }
    assert_eq!(read_linked(&at("link"), 5).unwrap(), b"12345");
    let file = at("to-pipe");
    assert!(is_odd(&soon(move || read_linked(&file, 5)).unwrap_err()));
}

/// `read_unlinked` 開檔之後才看連結數：有別的名字連到同一個檔就不讀，回「不是一般的檔」那種錯；只有一個名字的照讀。
#[test]
fn a_file_with_another_name_is_not_read_by_read_unlinked() {
    let dir = temp_dir("read-unlinked");
    let one = dir.join("one");
    std::fs::write(&one, "12345").unwrap();
    assert_eq!(read_unlinked(&one, 5).unwrap(), b"12345");
    std::fs::hard_link(&one, dir.join("two")).unwrap();
    assert!(is_odd(&read_unlinked(&one, 5).unwrap_err()));
    assert_eq!(read_regular(&one, 5).unwrap().0, b"12345");
}

/// 登記資料夾裡混進管道：查對話開沒開不能卡住，照「有登記讀不懂」說出來。
#[test]
fn a_pipe_among_the_editor_records_is_reported_not_waited_for() {
    let dir = temp_dir("read-file-editor");
    pipe(&dir.join("1.json"));
    let d = dir.clone();
    assert!(matches!(
        soon(move || check(&d, "s")),
        Editor::Unreadable(_)
    ));
    assert_eq!(soon(move || entry_of(&dir, "s")), None);
}

/// 版本紀錄、它的鎖與暫存檔被換成管道：讀回錯、拿鎖回錯、寫照樣寫得進去，都不卡住（控制程式開著時自己會去讀寫）。
#[test]
fn pipes_in_the_version_folder_do_not_hang() {
    use foreman::claude_versions::{
        LockError, Paths, Record, read_record, take_lock, write_record,
    };
    let paths = Paths::for_db(&temp_dir("read-file-versions").join("f.db"));
    std::fs::create_dir_all(&paths.root).unwrap();
    pipe(&paths.record());
    let p = paths.clone();
    assert!(
        soon(move || read_record(&p))
            .unwrap_err()
            .contains("不是一般的檔")
    );
    let held = take_lock(&paths).unwrap();
    pipe(&paths.root.join(".versions.json.tmp"));
    let p = paths.clone();
    soon(move || write_record(&held, &p, &Record::empty())).unwrap();
    assert!(read_record(&paths).unwrap().1.is_none());
    std::fs::remove_file(paths.lock()).unwrap();
    pipe(&paths.lock());
    assert!(matches!(
        soon(move || take_lock(&paths).map(drop)),
        Err(LockError::Io(_))
    ));
}

/// 控制程式那份 `.git` 的設定被換成管道：讀 ref 到時限就砍掉回錯；沒被換掉的照讀。
#[test]
fn a_pipe_in_the_git_folder_stops_at_the_limit() {
    use foreman::workspace::{RefError, git::Git, read_ref_soon};
    let repo = temp_dir("read-file-git");
    Git::local(&repo).args(["init", "-q"]).run().unwrap();
    assert_eq!(read_ref_soon(&repo, "refs/none"), Ok(None));
    let config = repo.join(".git/config");
    std::fs::remove_file(&config).unwrap();
    pipe(&config);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(read_ref_soon(&repo, "refs/none")));
    let got = rx.recv_timeout(Duration::from_secs(30)).expect("卡住了");
    assert!(matches!(got, Err(RefError::Stuck(_))), "{got:?}");
}

/// 本機保護清單被換成管道：馬上回錯（派工與頁頂檢查都會讀它）；使用者自己用連結擺的照讀。它指的 Claude Code 設定檔同樣。
#[test]
fn a_pipe_as_the_local_guard_list_is_an_error_and_a_link_is_followed() {
    use foreman::guard::local::load;
    let dir = temp_dir("read-file-guard");
    let home = Path::new("/home/u");
    let load_soon = |name: &str| {
        let file = dir.join(name);
        soon(move || load(&file, home))
    };
    pipe(&dir.join("pipe.toml"));
    let why = load_soon("pipe.toml").unwrap_err();
    assert!(why.contains("不是一般的檔"), "{why}");
    std::fs::write(
        dir.join("real.toml"),
        "format = 1\n[[place]]\npath = \"/srv/keys\"\nread = true\nwrite = false\nwhy = \"本機的\"\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(dir.join("real.toml"), dir.join("link.toml")).unwrap();
    let places = load_soon("link.toml").unwrap().unwrap();
    assert_eq!(places.len(), 1);
    assert_eq!(places[0].path, Path::new("/srv/keys"));
    // 清單指的設定檔。
    let settings = dir.join("settings.json");
    pipe(&settings);
    std::fs::write(
        dir.join("points.toml"),
        format!("format = 1\ndeny_lists = [{settings:?}]\n"),
    )
    .unwrap();
    let why = load_soon("points.toml").unwrap_err();
    assert!(why.contains("不是一般的檔"), "{why}");
}
