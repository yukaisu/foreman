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
    // 系統通知的〔標示已讀〕沒有哪一件。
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

/// 系統通知〔標示已讀〕成功不清別顆的記錄：5 秒內別顆的網路重送照樣拿回上次的結果。
/// 改回「沒有所屬工作就清全部」，這支會紅。
#[test]
fn notice_seen_does_not_clear_other_buttons() {
    let d = Dedupe::new();
    let first = done(&d, key("B21", 1, 3), T, Some(4));
    let report = done(&d, pick(41, 5, "a"), T + 100, Some(7));
    done(&d, notice_seen(5), T + 200, None);
    match d.enter(key("B21", 1, 3), T + 300) {
        Enter::Again(r) => assert_eq!(r, first, "回上次的結果"),
        _ => panic!("〔標示已讀〕不該清掉別件的記錄"),
    }
    match d.enter(pick(41, 5, "a"), T + 300) {
        Enter::Again(r) => assert_eq!(r, report),
        _ => panic!("〔標示已讀〕不該清掉改版報告的記錄"),
    }
    assert!(
        matches!(d.enter(notice_seen(5), T + 300), Enter::Again(_)),
        "自己那筆照記"
    );
}

/// 〔取回〕連按兩下只做一次；件號 7 不是工作 7：成功不清工作 7 的記錄。
#[test]
fn taking_back_twice_is_one_and_never_mixes_with_a_job() {
    let d = Dedupe::new();
    let back = || {
        Key::of(
            &json!({"format": 4, "button": "B81", "action": "leftover_take_back", "job": null, "version": null, "check": {"leftover": 7}, "input": null}),
        )
    };
    done(&d, key("B11", 7, 3), T, Some(3));
    done(&d, back(), T + 200, None);
    assert!(matches!(d.enter(back(), T + 300), Enter::Again(_)));
    assert!(matches!(
        d.enter(key("B11", 7, 3), T + 400),
        Enter::Again(_)
    ));
}

/// 〔全部看過〕成功清掉每一件的記錄，自己那筆也不記：5 秒內又開一則提醒再按，要真的再收一次。
/// 拿掉清全部、或改回記自己那筆，這支會紅。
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
    assert!(goes(&d, seen_all(), T + 400), "自己那筆不記");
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

/// 〔復原〕寫進去了、還沒交回結果時再選同一個：不能回舊的成功，要等它有結果。成功就照常做，沒成功才回舊的。
/// 拿掉 `enter` 看「會清掉這筆的那顆還在做」那段，這支會紅。
#[test]
fn a_repeat_while_another_button_is_running_waits_for_it() {
    for undo_works in [true, false] {
        let d = Dedupe::new();
        let first = done(&d, key("B12", 1, 3), T, Some(3));
        let Enter::Go(undo) = d.enter(key("B74", 1, 3), T + 100) else {
            panic!()
        };
        assert!(
            matches!(d.enter(key("B12", 1, 3), T + 200), Enter::After(_)),
            "復原還沒有結果，先等"
        );
        d.finish(
            undo,
            &json!({"ok": undo_works}),
            undo_works.then_some(Some(3)),
            T + 300,
        );
        match d.enter(key("B12", 1, 3), T + 301) {
            Enter::Go(_) => assert!(undo_works, "復原沒成功，原本那次還在，不再做一次"),
            Enter::Again(r) => {
                assert!(!undo_works, "復原成功了，這是真的再選一次");
                assert_eq!(r, first);
            }
            _ => panic!("沒有還在做的了，不該再等"),
        }
    }
}

/// 選的那次還沒交回結果，〔復原〕先做完了：選的那次不記，再選同一個要照常做。
/// 拿掉 `finish` 標「被超過」那段，這支會紅。
#[test]
fn a_success_overtaken_by_another_button_is_not_kept() {
    let d = Dedupe::new();
    let Enter::Go(choose) = d.enter(key("B12", 1, 3), T) else {
        panic!()
    };
    done(&d, key("B74", 1, 3), T + 100, Some(3));
    assert!(
        matches!(d.enter(key("B12", 1, 3), T + 150), Enter::After(_)),
        "這是復原之後的另一次，不能拿復原之前那次的結果"
    );
    d.finish(choose, &json!({"ok": true}), Some(Some(3)), T + 200);
    assert!(goes(&d, key("B12", 1, 3), T + 201));
}

/// 選的那次與〔復原〕都還沒交回結果（兩個分頁、或網路重送）：先等〔復原〕，不直接拿第一次的結果。
#[test]
fn a_repeat_waits_when_both_the_first_and_the_undo_are_running() {
    let d = Dedupe::new();
    let Enter::Go(first) = d.enter(key("B12", 1, 3), T) else {
        panic!()
    };
    let Enter::Go(undo) = d.enter(key("B74", 1, 3), T + 100) else {
        panic!()
    };
    assert!(matches!(
        d.enter(key("B12", 1, 3), T + 200),
        Enter::After(_)
    ));
    // 〔復原〕沒成功：第一次的還算數，等它的結果。
    d.finish(undo, &json!({"ok": false}), None, T + 300);
    assert!(matches!(d.enter(key("B12", 1, 3), T + 301), Enter::Wait(_)));
    d.finish(first, &json!({"ok": true}), Some(Some(3)), T + 400);
}

/// 別件的按鈕還在做，不用等。
#[test]
fn another_job_running_does_not_hold_the_repeat() {
    let d = Dedupe::new();
    done(&d, key("B12", 1, 3), T, Some(3));
    let Enter::Go(_other) = d.enter(key("B74", 2, 3), T + 100) else {
        panic!()
    };
    assert!(matches!(
        d.enter(key("B12", 1, 3), T + 200),
        Enter::Again(_)
    ));
}

/// 打開面板自動送的〔看過這件〕只記時間：還在做、做完、或搶先做完，都不影響別顆防連按。
/// 拿掉 `clears` 裡排除它的那行，這支會紅。
#[test]
fn seeing_the_job_does_not_disturb_other_buttons() {
    let seen = || {
        Key::of(
            &json!({"format": 4, "button": "B78", "action": "job_seen", "job": 1, "version": 3, "check": null, "input": null}),
        )
    };
    let d = Dedupe::new();
    done(&d, key("B14", 1, 3), T, Some(4));
    let Enter::Go(t) = d.enter(seen(), T + 10) else {
        panic!()
    };
    assert!(matches!(d.enter(key("B14", 1, 3), T + 20), Enter::Again(_)));
    d.finish(t, &json!({"ok": true}), Some(Some(4)), T + 30);
    assert!(matches!(d.enter(key("B14", 1, 3), T + 40), Enter::Again(_)));

    let d = Dedupe::new();
    let Enter::Go(approve) = d.enter(key("B14", 1, 3), T) else {
        panic!()
    };
    done(&d, seen(), T + 10, Some(3));
    d.finish(approve, &json!({"ok": true}), Some(Some(4)), T + 20);
    assert!(matches!(d.enter(key("B14", 1, 3), T + 30), Enter::Again(_)));
}

/// 頁頂〔記下〕這種 `job` 是 null 的：同一句 5 秒內再送回上次的結果，換一句照常處理。
#[test]
fn the_same_note_within_five_seconds_gets_the_same_reply() {
    let d = Dedupe::new();
    let note = |text: &str| {
        Key::of(
            &json!({"format": 4, "button": "B01", "action": "note_add", "job": null, "version": null, "check": null, "input": {"text": text}}),
        )
    };
    let reply = done(&d, note("條碼門檻要重調"), T, None);
    match d.enter(note("條碼門檻要重調"), T + 4_900) {
        Enter::Again(r) => assert_eq!(r, reply),
        _ => panic!("4.9 秒內同一句要回上次的結果"),
    }
    assert!(
        goes(&d, note("條碼門檻要再調"), T + 4_900),
        "換一句照常處理"
    );
    assert!(
        goes(&d, note("條碼門檻要重調"), T + 5_100),
        "5.1 秒後照常處理"
    );
}
