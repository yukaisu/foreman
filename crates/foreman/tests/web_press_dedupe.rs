//! 防連按：同一份送出內容，上一筆還在做就等它的結果；成功後 5 秒內再送回同一個結果；失敗的不記；
//! 同一件有別的寫入就作廢。時間全由測試傳，不睡。
//!
//! 邊界：只測 `press/dedupe.rs` 這一層；接到 HTTP、兩筆並行只寫一次見 `web_press_http.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::web::press::dedupe::{Dedupe, Enter, KEEP_MS, Key, wait};
use serde_json::{Value, json};

const T: i64 = 1_796_774_400_000;

fn sent(button: &str, job: i64, version: i64) -> Value {
    json!({"format": 4, "button": button, "action": "job_retry", "job": job, "version": version, "check": null, "input": null})
}

fn key(button: &str, job: i64, version: i64) -> Key {
    Key::of(&sent(button, job, version))
}

/// 做一次、成功、記下寫完後的版本號；回那筆的回應。
fn done(d: &Dedupe, k: Key, at: i64, version: Option<i64>) -> Value {
    let Enter::Go(t) = d.enter(k, at) else {
        panic!("第一次要照常做");
    };
    let reply = json!({"ok": true, "n": at});
    d.finish(t, &reply, Some(version), at);
    reply
}

fn goes(d: &Dedupe, k: Key, at: i64) -> bool {
    matches!(d.enter(k, at), Enter::Go(_))
}

#[test]
fn same_body_while_running_waits_for_the_same_reply() {
    let d = Dedupe::new();
    let Enter::Go(t) = d.enter(key("B21", 1, 3), T) else {
        panic!()
    };
    let Enter::Wait(rx) = d.enter(key("B21", 1, 3), T + 10) else {
        panic!("還在做的那筆，第二下要等它")
    };
    let reply = json!({"ok": true, "job": {"version": 4}});
    d.finish(t, &reply, Some(Some(4)), T + 20);
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    assert_eq!(rt.block_on(wait(rx)), Some(reply));
}

#[test]
fn a_dropped_ticket_does_not_block_the_next_press() {
    let d = Dedupe::new();
    let Enter::Go(t) = d.enter(key("B21", 1, 3), T) else {
        panic!()
    };
    let Enter::Wait(rx) = d.enter(key("B21", 1, 3), T) else {
        panic!()
    };
    drop(t); // 做到一半當掉
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    assert_eq!(rt.block_on(wait(rx)), None);
    assert!(goes(&d, key("B21", 1, 3), T + 1), "當掉的那筆不擋下一次");
}

/// 拿掉「記 5 秒」或改成別的長度，這支會紅。
#[test]
fn success_is_kept_for_five_seconds() {
    let d = Dedupe::new();
    let reply = done(&d, key("B21", 1, 3), T, Some(4));
    assert_eq!(KEEP_MS, 5_000);
    match d.enter(key("B21", 1, 3), T + 4_900) {
        Enter::Again(r) => assert_eq!(r, reply, "回上次的結果"),
        _ => panic!("4.9 秒內再送要回上次的結果"),
    }
    assert!(goes(&d, key("B21", 1, 3), T + 5_100), "5.1 秒後照常處理");
}

#[test]
fn failures_are_not_kept() {
    let d = Dedupe::new();
    let Enter::Go(t) = d.enter(key("B21", 1, 3), T) else {
        panic!()
    };
    d.finish(t, &json!({"ok": false, "error": "stale"}), None, T);
    assert!(goes(&d, key("B21", 1, 3), T + 1), "失敗後馬上再送照常處理");
}

#[test]
fn another_button_on_the_same_job_clears_it() {
    let d = Dedupe::new();
    done(&d, key("B21", 1, 3), T, Some(4));
    done(&d, key("B21", 2, 3), T, Some(4));
    // 〔重新開始〕這種版本號不變的成功也算。
    done(&d, key("B34", 1, 3), T + 100, Some(3));
    assert!(
        goes(&d, key("B21", 1, 3), T + 200),
        "同一件別的按鈕成功了，要重新判斷"
    );
    assert!(
        matches!(d.enter(key("B21", 2, 3), T + 200), Enter::Again(_)),
        "別件的不受影響"
    );
}

#[test]
fn newer_version_clears_but_bookkeeping_does_not() {
    let d = Dedupe::new();
    done(&d, key("B21", 1, 3), T, Some(4));
    // 自己那次寫入發的通知（版本號等於記下的）、AI 在不在翻面（版本號不變）都不清。
    d.changed(1, 4);
    assert!(matches!(d.enter(key("B21", 1, 3), T + 1), Enter::Again(_)));
    d.changed(2, 9);
    assert!(matches!(d.enter(key("B21", 1, 3), T + 2), Enter::Again(_)));
    d.changed(1, 5);
    assert!(
        goes(&d, key("B21", 1, 3), T + 3),
        "這件變成更新的版本，要重新判斷"
    );
}

#[test]
fn key_ignores_field_order_and_other_fields() {
    let a = json!({"button": "B18", "action": "mockup_comment", "job": 5, "version": 2, "check": {"mockup": "1:aa"}, "input": {"text": "字大一點"}});
    let b: Value = serde_json::from_str(r#"{"input": {"text": "字大一點"}, "check": {"mockup": "1:aa"}, "version": 2, "job": 5, "action": "mockup_comment", "button": "B18", "format": 4}"#).unwrap();
    assert_eq!(Key::of(&a), Key::of(&b));
    let mut c = a.clone();
    c["input"]["text"] = json!("字小一點");
    assert_ne!(Key::of(&a), Key::of(&c), "填的字不同算不同次");
}

/// 寫完到交回結果中間，這件又被寫了一版：那次成功不記，5 秒內再送要重新判斷（不然拿到舊的成功）。
#[test]
fn a_write_that_was_overtaken_before_finishing_is_not_kept() {
    let d = Dedupe::new();
    let Enter::Go(t) = d.enter(key("B21", 1, 3), T) else {
        panic!()
    };
    d.changed(1, 4); // 自己那次寫入
    d.changed(1, 5); // 交回之前 AI 又推了一版
    d.finish(t, &json!({"ok": true}), Some(Some(4)), T + 10);
    assert!(goes(&d, key("B21", 1, 3), T + 20), "被超過的成功不記");
}

/// 改版報告上選做法：`job` 是 null，改版報告編號在 `check.revision`。
fn pick(revision: i64, job: i64, choice: &str) -> Key {
    Key::of(&json!({
        "format": 4, "button": "B67", "action": "upgrade_pick", "job": null, "version": null,
        "check": {"revision": revision, "version": 7}, "input": {"job": job, "choice": choice},
    }))
}

/// 拿掉 `Key::of` 取 `check.revision` 那段，第三下會回第一下的結果，這支會紅。
#[test]
fn picking_a_b_a_on_one_revision_report_writes_the_third() {
    let d = Dedupe::new();
    assert_eq!(pick(41, 5, "a").job, Some(41), "改版報告編號當成哪一件");
    done(&d, pick(41, 5, "a"), T, Some(7));
    done(&d, pick(41, 5, "b"), T + 1_000, Some(7));
    assert!(
        goes(&d, pick(41, 5, "a"), T + 2_000),
        "同一份報告按過乙，再選甲要照常寫入"
    );
}

#[test]
fn different_revision_reports_do_not_clear_each_other() {
    let d = Dedupe::new();
    let first = done(&d, pick(41, 5, "a"), T, Some(7));
    done(&d, pick(42, 6, "b"), T + 1_000, Some(3));
    match d.enter(pick(41, 5, "a"), T + 2_000) {
        Enter::Again(r) => assert_eq!(r, first),
        _ => panic!("別份報告的按鈕不清這份的記錄"),
    }
    // 系統通知的〔看完了〕沒有哪一件。
    let seen =
        json!({"button": "B27", "action": "notice_seen", "job": null, "check": {"report": 5}});
    assert_eq!(Key::of(&seen).job, None);
}

fn notice_seen(report: i64) -> Key {
    Key::of(
        &json!({"format": 4, "button": "B27", "action": "notice_seen", "job": null, "version": null, "check": {"report": report}, "input": null}),
    )
}

fn seen_all() -> Key {
    Key::of(
        &json!({"format": 4, "button": "B08", "action": "seen_all", "job": null, "version": null, "check": null, "input": null}),
    )
}

/// 系統通知〔看完了〕成功不清別顆的記錄：5 秒內別顆的網路重送照樣拿回上次的結果。
/// 改回「沒有所屬工作就清全部」，這支會紅。
#[test]
fn notice_seen_does_not_clear_other_buttons() {
    let d = Dedupe::new();
    let first = done(&d, key("B21", 1, 3), T, Some(4));
    let report = done(&d, pick(41, 5, "a"), T + 100, Some(7));
    done(&d, notice_seen(5), T + 200, None);
    match d.enter(key("B21", 1, 3), T + 300) {
        Enter::Again(r) => assert_eq!(r, first, "回上次的結果"),
        _ => panic!("〔看完了〕不該清掉別件的記錄"),
    }
    match d.enter(pick(41, 5, "a"), T + 300) {
        Enter::Again(r) => assert_eq!(r, report),
        _ => panic!("〔看完了〕不該清掉改版報告的記錄"),
    }
    assert!(
        matches!(d.enter(notice_seen(5), T + 300), Enter::Again(_)),
        "自己那筆照記"
    );
}

/// 〔全部看過〕成功清掉每一件的記錄（自己那筆照記）。拿掉清全部，這支會紅。
#[test]
fn seen_all_clears_every_record() {
    let d = Dedupe::new();
    done(&d, key("B21", 1, 3), T, Some(4));
    done(&d, pick(41, 5, "a"), T + 100, Some(7));
    done(&d, notice_seen(5), T + 200, None);
    assert!(seen_all().seen_all && !notice_seen(5).seen_all);
    done(&d, seen_all(), T + 300, None);
    assert!(goes(&d, key("B21", 1, 3), T + 400), "工作的記錄清掉");
    assert!(goes(&d, pick(41, 5, "a"), T + 400), "改版報告的記錄清掉");
    assert!(goes(&d, notice_seen(5), T + 400), "系統通知的記錄清掉");
    assert!(
        matches!(d.enter(seen_all(), T + 400), Enter::Again(_)),
        "自己那筆照記"
    );
}

/// 〔全部看過〕送來的內容帶了工作編號（網頁正常送 null，這是不正常的送法）：照樣清掉每一件的記錄。
#[test]
fn seen_all_with_a_job_still_clears_every_record() {
    let d = Dedupe::new();
    done(&d, key("B21", 1, 3), T, Some(4));
    let odd = Key::of(
        &json!({"format": 4, "button": "B08", "action": "seen_all", "job": 2, "version": null, "check": null, "input": null}),
    );
    assert!(odd.seen_all);
    done(&d, odd, T + 100, None);
    assert!(goes(&d, key("B21", 1, 3), T + 200), "別件的記錄也清掉");
}
