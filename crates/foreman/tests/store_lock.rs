//! 鎖：同一個資料檔，第一支開著時第二支拿到「有人在寫」的錯誤、什麼都沒寫；第一支關掉後開得起來。
//!
//! 邊界：兩次都在這支測試程式裡開。鎖跟著「開檔的那一次」走，同一支程式開兩次跟兩支程式各開一次，
//! 作業系統的判法一樣。
//! 保護不到：程式被砍之後鎖有沒有放（作業系統保證，這裡沒有第二支執行檔可以砍）；
//! 「鎖在開資料庫連線之前拿」（排到後面，第二支只是多開一次連線、多跑一次空的升級才被擋，這裡看不出來）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::StoreError;
use foreman::store::writer::{Writer, lock_path};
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
