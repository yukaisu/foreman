//! 讀 7 天用量（`pace_watch.rs`）：`cswap list --json` 印的怎麼讀成一份讀數，讀不到時說得出原因。
//!
//! 邊界：樣本是真的 `cswap` 0.26 印的，帳號換成假的、沒用到的欄位拿掉幾個；叫的是這支測試自己寫的假程式。
//! 保護不到：`cswap` 之後改格式（會變成讀不到、不自己開始，不會猜數字）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod exec_file;
mod store_common;

use foreman::pace_watch::{Reading, read, reading, to_write};
use foreman::store::PaceWrite;
use serde_json::{Value, json};
use std::time::Duration;
use store_common::temp_dir;

/// 2026-12-28T04:55:02Z。
const READ_AT: i64 = 1_798_433_702_000;

fn sample() -> Value {
    json!({
        "schemaVersion": 1,
        "activeAccountNumber": 2,
        "accounts": [
            {
                "number": 1, "email": "other@example.com", "active": false, "usageStatus": "relogin_required",
                "usage": null, "disabled": true
            },
            {
                "number": 2, "email": "me@example.com", "active": true, "usageStatus": "ok",
                "usage": {
                    "fiveHour": {"pct": 14.0, "resetsAt": "2026-12-28T06:50:00+00:00"},
                    "sevenDay": {
                        "pct": 88.0, "resetsAt": "2026-12-30T22:00:00.917725+00:00", "expectedPct": 61.3,
                        "aheadOfPace": true, "willLastToReset": false
                    },
                    "scoped": []
                },
                "usageFetchedAt": "2026-12-28T04:55:02Z", "usageAgeSeconds": 242.3
            }
        ]
    })
}

fn me(change: impl FnOnce(&mut Value)) -> Result<Reading, String> {
    let mut all = sample();
    change(&mut all["accounts"][1]);
    reading(all.to_string().as_bytes())
}

/// 時間在未來的那份：存的跟印的都是讀不到，不會一邊說讀得到、一邊不自己開始。
#[test]
fn one_from_the_future_is_said_to_be_unreadable() {
    let (write, why) = to_write(READ_AT, me(|_| {}));
    assert!(matches!(write, PaceWrite::Read { .. }));
    assert_eq!(why, None);
    let (write, why) = to_write(READ_AT - 3_600_000, me(|_| {}));
    let why = why.unwrap();
    assert!(why.contains("比現在還晚"), "{why}");
    assert_eq!(write, PaceWrite::Missed { why });
}

/// 取登入中的那個帳號、時間用抓到用量的那一刻；台北、紐約寫法是同一刻。
#[test]
fn takes_the_account_that_is_logged_in() {
    let want = Reading {
        account: "me@example.com".to_string(),
        used: 88.0,
        expected: Some(61.3),
        read_at: READ_AT,
    };
    assert_eq!(me(|_| {}).unwrap(), want);
    for at in ["2026-12-28T12:55:02+08:00", "2026-12-27T23:55:02.5-05:00"] {
        assert_eq!(me(|a| a["usageFetchedAt"] = json!(at)).unwrap(), want);
    }
}

/// 沒有「該用幾 %」：重算不到 24 小時的照讀、那一格空的；滿 24 小時、或重算時間讀不懂的當讀不到。
#[test]
fn just_reset_is_not_the_same_as_unreadable() {
    let without = |resets: Value| {
        me(|a| {
            let week = a["usage"]["sevenDay"].as_object_mut().unwrap();
            week.remove("expectedPct");
            week.insert("resetsAt".to_string(), resets);
        })
    };
    // 下次重算在 6 天又 1 秒後：這一輪過了 23 小時 59 分 59 秒。
    let r = without(json!("2027-01-03T04:55:03Z")).unwrap();
    assert_eq!((r.used, r.expected), (88.0, None));
    // 舊的重算時間（還沒換成下一次的）照 7 天一輪往後推。
    assert!(without(json!("2026-12-27T04:55:03Z")).is_ok());
    for bad in [
        json!("2027-01-03T04:55:02Z"),
        json!("soon"),
        json!("2027-13-03T04:55:02Z"),
        Value::Null,
    ] {
        let why = without(bad.clone()).unwrap_err();
        assert!(why.contains("到現在該用幾 %"), "{bad}：{why}");
    }
}

/// 讀不到的每一種都說得出是哪一種。
#[test]
fn says_which_part_cannot_be_read() {
    let cases = [
        (me(|a| a["active"] = json!(false)), "沒有登入中的帳號"),
        (
            me(|a| a["usageStatus"] = json!("token_expired")),
            "token_expired",
        ),
        (me(|a| a["usage"] = Value::Null), "沒給 7 天用量"),
        (
            me(|a| a["usage"]["sevenDay"]["pct"] = Value::Null),
            "用了幾 %",
        ),
        (me(|a| a["usageFetchedAt"] = json!("昨天")), "什麼時候讀的"),
        (reading(b"oops"), "看不懂"),
        (reading(br#"{"schemaVersion": 2}"#), "第 2 版"),
    ];
    for (got, want) in cases {
        let why = got.unwrap_err();
        assert!(why.contains(want), "{want}：{why}");
    }
}

/// 真的叫一支程式：讀得到；沒回來、沒跑成、不在，都是原因，不會卡住。
#[test]
fn running_it_never_hangs() {
    let dir = temp_dir("pace-run");
    let limit = Duration::from_secs(10);
    std::fs::write(dir.join("out.json"), sample().to_string()).unwrap();
    let ok = dir.join("ok");
    let script = format!(
        "#!/bin/sh\n[ \"$*\" = 'list --json' ] && cat {}/out.json\n",
        dir.display()
    );
    exec_file::write(&ok, &script);
    assert_eq!(read(&ok, limit).unwrap().used, 88.0);

    let slow = dir.join("slow");
    exec_file::write(&slow, "#!/bin/sh\nexec sleep 30\n");
    let why = read(&slow, Duration::from_millis(200)).unwrap_err();
    assert!(why.contains("沒回來"), "{why}");
    let broken = dir.join("broken");
    exec_file::write(&broken, "#!/bin/sh\necho 登入檔壞了 >&2\nexit 3\n");
    let why = read(&broken, limit).unwrap_err();
    assert!(why.contains("登入檔壞了"), "{why}");
    assert!(
        read(&dir.join("none"), limit)
            .unwrap_err()
            .contains("起不來")
    );
}
