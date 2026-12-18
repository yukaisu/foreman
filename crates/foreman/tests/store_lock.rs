//! 鎖：同一個資料檔，第一支開著時第二支拿到「有人在寫」的錯誤、什麼都沒寫；第一支關掉後開得起來。
//!
//! 邊界：兩次都在這支測試程式裡開。鎖跟著「開檔的那一次」走，同一支程式開兩次跟兩支程式各開一次，
//! 作業系統的判法一樣。
//! 保護不到：程式被砍之後鎖有沒有放（作業系統保證，這裡沒有第二支執行檔可以砍）；
//! 「鎖在開資料庫連線之前拿」（排到後面，第二支只是多開一次連線、多跑一次空的升級才被擋，這裡看不出來）。
//! 關掉時放鎖那支讓子程序停在「複製完、換程式之前」，不靠運氣：同一支程式別條執行緒剛開新程式的那一瞬間，
//! 每次都造得出來。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::StoreError;
use foreman::store::writer::{Writer, lock_path};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::Duration;
use store_common::{clock, new_job, temp_dir};

#[test]
fn second_writer_is_refused_until_the_first_closes() {
    let dir = temp_dir("lock");
    let db = dir.join("foreman.db");
    let first = Writer::open(&db, clock()).unwrap();
    first.handle().open_job(new_job("第一件")).unwrap();
    let before = std::fs::read(&db).unwrap();

    let second = Writer::open(&db, clock());
    match &second {
        Err(e @ StoreError::Locked { lock_file }) => {
            assert_eq!(lock_file, &lock_path(&db));
            println!("{e}");
        }
        other => panic!("第二支應該拿到 Locked，拿到 {:?}", other.as_ref().err()),
    }
    assert_eq!(
        std::fs::read(&db).unwrap(),
        before,
        "被擋的那一支動了資料檔"
    );

    // 鎖要一直拿到寫入的執行緒結束：第一支還開著，再試一次也一樣被擋。
    assert!(matches!(
        Writer::open(&db, clock()),
        Err(StoreError::Locked { .. })
    ));
    drop(first);
    let again = Writer::open(&db, clock()).unwrap();
    again.handle().open_job(new_job("第二件")).unwrap();
}

#[test]
fn another_path_to_the_same_file_gets_the_same_lock() {
    let dir = temp_dir("lock-symlink");
    let db = dir.join("foreman.db");
    let first = Writer::open(&db, clock()).unwrap();
    let link = dir.join("link.db");
    std::os::unix::fs::symlink(&db, &link).unwrap();
    assert!(matches!(
        Writer::open(&link, clock()),
        Err(StoreError::Locked { .. })
    ));
    let relative = dir.join(".").join("foreman.db");
    assert!(matches!(
        Writer::open(&relative, clock()),
        Err(StoreError::Locked { .. })
    ));
    drop(first);
}

/// 開著資料檔時另一條執行緒剛好開新程式：複製出來的子程序手上也有鎖檔，換成別的程式之前一直拿著。
/// 這時關掉資料檔，馬上再開要開得起來（關掉時要明講放鎖；只關自己這邊，鎖會留到子程序換掉才放）。
/// 子程序在換程式前送一個位元組給這邊、再睡 2 秒，保證「關掉、再開」都落在它拿著副本的時候。
#[test]
fn closing_releases_the_lock_even_while_a_forked_child_holds_a_copy() {
    let dir = temp_dir("lock-forked-copy");
    let db = dir.join("foreman.db");
    let first = Writer::open(&db, clock()).unwrap();
    first.handle().open_job(new_job("第一件")).unwrap();

    let (mut said, say) = std::io::pipe().unwrap();
    let say_fd = say.as_raw_fd();
    // 寫入端交給起子程序的那條執行緒、起完就丟：子程序起不來（或那條執行緒 panic）時這邊讀到結尾就紅，不會一直等。
    let child = std::thread::spawn(move || {
        let mut cmd = Command::new("/bin/true");
        // SAFETY: 閉包在複製出來的子程序裡、換程式之前跑，只能做 async-signal-safe 的事。這裡只有兩個系統呼叫：
        // 往 pipe 寫一個位元組（write(2)，`ManuallyDrop` 讓它不關這個 fd、不配置記憶體）與睡 2 秒（nanosleep）。
        unsafe {
            cmd.pre_exec(move || {
                let mut pipe = std::mem::ManuallyDrop::new(std::fs::File::from_raw_fd(say_fd));
                let _ = pipe.write_all(b"x");
                std::thread::sleep(Duration::from_secs(2));
                Ok(())
            });
        }
        let status = cmd.status();
        drop(say);
        status.unwrap()
    });
    let mut byte = [0u8; 1];
    said.read_exact(&mut byte)
        .expect("子程序沒在換程式前送出那一個位元組（起不來？）");

    drop(first);
    let again = Writer::open(&db, clock());
    let ok = again.is_ok();
    drop(again);
    assert!(child.join().unwrap().success());
    assert!(
        ok,
        "子程序還拿著鎖檔的副本時，關掉資料檔後馬上再開被說「有人在寫」：關掉時沒有先放鎖"
    );
}
