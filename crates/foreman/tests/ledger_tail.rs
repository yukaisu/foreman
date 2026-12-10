//! 流水帳最後一行寫到一半：那半行不算數，那件事當成還沒做；下次寫之前先切掉，寫完檔裡都是整行。
//!
//! 邊界：真的在暫存資料夾寫檔。「寫到一半」用造好的檔代替真的砍——真的 `kill -9` 幾乎砍不到
//! 一次 `write_all` 的中間（`run_kill` 不查這件）。
//! 1. 最後一段沒有換行結尾：`keys` 不算它、`done` 回沒做過。拿掉「不算」那段，這支紅（讀到就回錯）。
//! 2. 再記一把鑰匙：半行先切掉，新的一行不黏在半行後面。拿掉切掉那段，這支紅（黏成一行壞掉的）。
//! 3. 半行很長（超過 4096 byte）、整個檔只有半行：一樣切乾淨；檔尾是一段 0（斷電常見）也算半行。
//! 4. 中間有一行壞掉：照舊回錯，不當成沒做過。
//! 5. 經過巡查：程式格子的鑰匙停在半行，巡查照樣做一次，寫完那把鑰匙剛好一整行。
//! 6. 看不出是我們寫的、沒換行結尾的檔（`--ledger` 打錯指到別人的檔）：回錯、一個 byte 都不動。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{PROG2, key_counts, log_path, settle, started, tables_dir};
use foreman::engine::outside::{AppendLog, Outside};
use foreman::engine::{Engine, NoHand};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use std::path::PathBuf;
use store_common::{temp_dir, ticking_clock};

const WHOLE: &str = "{\"at\":1,\"key\":\"1:0:1\"}\n";
const HALF: &str = "{\"at\":2,\"key\":\"1:1:";

fn ledger(name: &str, text: &str) -> PathBuf {
    let path = temp_dir(name).join("outside.log");
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn half_last_line_does_not_count() {
    let path = ledger("half-not-counted", &format!("{WHOLE}{HALF}"));
    let log = AppendLog::new(path);
    assert_eq!(log.keys().unwrap(), vec!["1:0:1".to_string()]);
    assert!(log.done("1:0:1").unwrap());
    assert!(
        !log.done("1:1:1").unwrap(),
        "寫到一半的那把鑰匙要當成沒做過"
    );
}

#[test]
fn record_cuts_the_half_line_first() {
    let path = ledger("record-cuts", &format!("{WHOLE}{HALF}"));
    let mut log = AppendLog::new(path.clone());
    log.record("1:1:1").unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with(WHOLE), "前面的整行不能動：{text:?}");
    assert!(text.ends_with('\n'), "寫完要是整行：{text:?}");
    assert_eq!(text.lines().count(), 2, "半行要切掉、不能黏著：{text:?}");
    assert_eq!(
        log.keys().unwrap(),
        vec!["1:0:1".to_string(), "1:1:1".to_string()]
    );
}

#[test]
fn long_half_line_alone_is_cut_to_empty() {
    let half = format!("{{\"at\":3,\"key\":\"{}", "x".repeat(5000));
    let path = ledger("long-half", &half);
    let mut log = AppendLog::new(path.clone());
    assert!(log.keys().unwrap().is_empty());
    log.record("2:0:1").unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text.lines().count(),
        1,
        "整個檔只有半行時要切成空的再寫：{text:?}"
    );
    assert_eq!(log.keys().unwrap(), vec!["2:0:1".to_string()]);

    // 半行前面有整行、半行跨過一塊：切到最後一個換行之後。
    let path = ledger("long-half-after-whole", &format!("{WHOLE}{half}"));
    let mut log = AppendLog::new(path.clone());
    log.record("2:0:1").unwrap();
    assert_eq!(
        log.keys().unwrap(),
        vec!["1:0:1".to_string(), "2:0:1".to_string()]
    );
}

#[test]
fn a_tail_of_zero_bytes_counts_as_half() {
    let path = ledger("zero-tail", &format!("{WHOLE}\0\0\0\0"));
    let mut log = AppendLog::new(path.clone());
    assert_eq!(log.keys().unwrap(), vec!["1:0:1".to_string()]);
    log.record("1:1:1").unwrap();
    assert_eq!(
        log.keys().unwrap(),
        vec!["1:0:1".to_string(), "1:1:1".to_string()]
    );
    assert!(!std::fs::read_to_string(&path).unwrap().contains('\0'));
}

#[test]
fn someone_elses_file_without_newline_is_left_alone() {
    for text in ["{\"name\":\"cfg\"}", "port = 8080", "{\"at\" "] {
        let path = ledger("not-ours", text);
        let mut log = AppendLog::new(path.clone());
        let err = log.keys().unwrap_err();
        assert!(err.contains("看不出是寫到一半的一行"), "{text:?}：{err}");
        assert!(log.done("1:0:1").is_err(), "{text:?}：不能當成沒做過");
        assert!(log.record("1:0:1").is_err(), "{text:?}：不能寫進去");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            text,
            "別人的檔一個 byte 都不能動"
        );
    }
}

#[test]
fn broken_middle_line_is_still_an_error() {
    let path = ledger("broken-middle", &format!("{HALF}\n{WHOLE}"));
    let log = AppendLog::new(path);
    let err = log.keys().unwrap_err();
    assert!(err.contains("第 1 行"), "要指出哪一行壞了：{err}");
    assert!(log.done("1:0:1").is_err(), "中間壞掉不能當成沒做過");
}

#[test]
fn engine_redoes_a_half_written_action_once() {
    let dir = temp_dir("engine-half");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let job = writer.handle().open_job(started(PROG2, "半行")).unwrap();
    // 第 0 格那次對外動作寫到一半就斷了。
    let key = format!("{job}:0:1");
    std::fs::write(log_path(&db), format!("{{\"at\":1,\"key\":\"{key}")).unwrap();
    let mut engine = Engine::new(
        writer.handle(),
        Reader::open(&db).unwrap(),
        NoHand,
        AppendLog::new(log_path(&db)),
        tables_dir(&db),
    );
    settle(&mut engine, &db, &[job], 0);
    let counts = key_counts(&db);
    assert_eq!(
        counts.get(&key),
        Some(&1),
        "寫到一半的要再做一次、只留一行：{counts:?}"
    );
    assert_eq!(counts.len(), 2, "兩格各一把鑰匙：{counts:?}");
    let text = std::fs::read_to_string(log_path(&db)).unwrap();
    assert!(text.ends_with('\n'), "寫完後檔裡沒有半行：{text:?}");
}
