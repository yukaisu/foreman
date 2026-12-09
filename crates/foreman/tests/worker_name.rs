//! 工人在系統裡的名字怎麼組，與系統列表文字怎麼讀成「還活著的名字」。
//!
//! 邊界：只呼叫 `Names` 與 `parse_alive`，不碰系統服務；列表文字是在 systemd 255 上實際列出來的樣本。
//! 保護不到：組出來的名字跟真的系統列出來的一字不差（tests/worker_systemd.rs 第一列）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::worker::name::Names;
use foreman::worker::service::parse_alive;
use std::path::Path;

#[test]
fn names_for_the_root_folder() {
    // printf '/' | sha256sum 開頭是 8a5edab2。這裡寫死、不再算一次，算法改了才看得出來。
    let names = Names::new(Path::new("/")).unwrap();
    assert_eq!(names.unit(7, 2), "foreman-8a5edab2-j7-r2.service");
    assert_eq!(names.job_prefix(7), "foreman-8a5edab2-j7-r");
    assert_eq!(names.all_prefix(), "foreman-8a5edab2-");
    // 每個名字都落在整份的開頭底下、落在自己工作的開頭底下。
    assert!(names.unit(7, 2).starts_with(&names.job_prefix(7)));
    assert!(names.job_prefix(7).starts_with(&names.all_prefix()));
}

#[test]
fn job_1_prefix_does_not_match_job_12() {
    let names = Names::new(Path::new("/")).unwrap();
    assert!(!names.unit(12, 3).starts_with(&names.job_prefix(1)));
    assert!(names.unit(1, 3).starts_with(&names.job_prefix(1)));
}

#[test]
fn same_folder_written_differently_gets_the_same_name() {
    let base = std::env::temp_dir().join(format!("foreman-name-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let real = base.join("runs");
    std::fs::create_dir_all(&real).unwrap();
    let link = base.join("捷徑");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let direct = Names::new(&real).unwrap();
    assert_eq!(Names::new(&link).unwrap(), direct, "經過捷徑");
    assert_eq!(
        Names::new(&base.join(".").join("runs")).unwrap(),
        direct,
        "多一層 ./"
    );
    // 不同資料夾名字不同。
    assert_ne!(Names::new(&base).unwrap(), direct);
    // 資料夾不存在組不出名字（要先建好）。
    assert!(Names::new(&base.join("沒有這個")).is_err());
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn listing_states_alive_or_not() {
    // 在 systemd 255 上用 `list-units --type=service --all --no-legend --plain` 實際列出來的各種行。
    // 正在收的那行中間多一欄（stop-sigterm／final-sigterm 之後還有 stop）：只看第 1、3 欄，不靠總欄數。
    let listing = "\
foreman-x-j1-r1.service loaded active running /usr/bin/sleep 30
foreman-x-j1-r2.service loaded activating start /usr/bin/sleep 30
foreman-x-j1-r3.service loaded deactivating stop-sigterm stop /bin/sh -c \"trap '' TERM; sleep 30\"
foreman-x-j1-r4.service loaded deactivating final-sigterm stop /bin/sh -c sleep
foreman-x-j1-r5.service loaded reloading reload /usr/bin/sleep 30
foreman-x-j1-r6.service loaded inactive dead /usr/bin/sleep 30
foreman-x-j1-r7.service loaded failed       failed            /bin/false
foreman-x-j1-r8.service loaded 新的狀態 something /usr/bin/sleep 30
";
    assert_eq!(
        parse_alive(listing).unwrap(),
        [
            "foreman-x-j1-r1.service",
            "foreman-x-j1-r2.service",
            "foreman-x-j1-r3.service",
            "foreman-x-j1-r4.service",
            "foreman-x-j1-r5.service",
            // 不認得的狀態算活著：跟「問不到當成可能還活著」同一個方向。
            "foreman-x-j1-r8.service",
        ]
    );
}

#[test]
fn listing_with_leading_dots_empty_and_broken() {
    // 沒帶 --plain（終端機模式）時，失敗的行首印圓點，其他行首是兩個空白。
    let dotted = "  foreman-x-j1-r1.service loaded active running sleep\n\
● foreman-x-j1-r2.service loaded failed failed /bin/false\n\
* foreman-x-j1-r3.service loaded deactivating stop-sigterm stop sh\n";
    assert_eq!(
        parse_alive(dotted).unwrap(),
        ["foreman-x-j1-r1.service", "foreman-x-j1-r3.service"]
    );
    assert_eq!(parse_alive("").unwrap(), Vec::<String>::new());
    assert_eq!(parse_alive("\n  \n").unwrap(), Vec::<String>::new());
    let err = parse_alive("foreman-x-j1-r1.service loaded active running sleep\n某種 新格式\n")
        .unwrap_err();
    assert!(err.contains("第 2 行"), "{err}");
}
