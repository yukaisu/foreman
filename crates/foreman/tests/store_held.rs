//! 按了先等 10 秒的選擇（`held`）：網頁上的〔併入…〕與〔復原〕。
//!
//! 邊界：真的資料檔與寫入的執行緒；巡查那一段直接叫 `held::fire_due`（跟巡查每輪結尾叫的同一個），時間由測試給，
//! 不真的等 10 秒。砍掉重開剛好一次在 `engine_crash.rs` 的 `held_crash`。
//! 1. 到時剛好併一次：還沒到時不動；到時併進、存懂多少；再巡一次不再送。
//! 2. 10 秒內復原：那件什麼都沒變，到時不併；到時之後的復原回做不了。
//! 3. 到時前那件被別的按鈕動過（移到本週）：不併、那筆標 refused、頁頂一則提醒。
//! 4. 兩筆同時被拒：兩則提醒都在（不撞「同一種同時只開一則」），巡查下一輪照常。
//! 5. 同一件 10 秒內再按：舊的標 replaced，只剩新的那筆在等。
//! 6. 被拒之後那件又被指令動了：那則提醒同一筆收掉；一直沒動的 7 天後巡查收掉。
//! 7. 按下時就驗：併進自己、併進已放棄的、帶舊版本號，都回錯、沒有在等的。
//! 8. 同一筆送兩次：第二次什麼都不做（拿掉 `store/apply.rs` 的 `held` 裡「先看那筆還沒結束」會紅）。
//! 9. 選了選項、還沒送出就放棄：那個選擇一起取消，沒有提醒（拿掉 `store/apply.rs` 的 `write` 裡收 `question:` 那句會紅）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::engine::Report;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, FireAct, Grasp, HeldDone, HeldWrite, JobId, Millis, Move, MoveAct, Read, Shelf,
    StoreError,
};
use foreman::web::press::held;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use store_common::{NOW, clock, move_to, new_job, temp_dir};

struct T {
    db: PathBuf,
    _w: Writer,
    h: Handle,
}

fn open(name: &str) -> T {
    let db = temp_dir(name).join("foreman.db");
    let w = Writer::open(&db, clock()).unwrap();
    let h = w.handle();
    T { db, _w: w, h }
}

fn press(job: JobId, version: i64, into: JobId) -> String {
    serde_json::json!({
        "format": 4, "button": "B31", "action": "job_merge_into", "job": job, "version": version,
        "check": null, "input": {"into": into, "know": "some", "depth": "gist"},
    })
    .to_string()
}

/// 在 `at` 按〔併入〕：到時是 `at` 加 10 秒。
fn hold(t: &T, job: JobId, into: JobId, at: Millis) -> Result<HeldDone, StoreError> {
    let version = version(&t.db, job);
    t.h.held(HeldWrite::Hold {
        job,
        seen: version,
        slot: held::merge_slot(job),
        press: press(job, version, into),
        now: at,
        due_at: at + held::WAIT_MS,
        into: Some(into),
    })
}

fn tick(t: &T, now: Millis) -> Report {
    let mut report = Report::default();
    let reader = Reader::open(&t.db).unwrap();
    held::fire_due(&reader, &t.h, now, &mut report).unwrap();
    report
}

fn version(db: &Path, job: JobId) -> i64 {
    match Reader::open(db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(r) => r.row.version,
        Read::Unreadable(u) => u.version,
    }
}

fn merged_into(db: &Path, job: JobId) -> Option<JobId> {
    match Reader::open(db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(r) => r.row.merged_into,
        Read::Unreadable(u) => u.merged_into,
    }
}

fn ended(db: &Path) -> Vec<Option<String>> {
    let c = Connection::open(db).unwrap();
    let mut s = c.prepare("SELECT ended FROM held ORDER BY id").unwrap();
    s.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn open_alerts(db: &Path) -> Vec<String> {
    let c = Connection::open(db).unwrap();
    let mut s = c
        .prepare(
            "SELECT raw FROM alerts WHERE kind = 'held_refused' AND cleared_at IS NULL ORDER BY id",
        )
        .unwrap();
    s.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// 兩件新工作：要併掉的、留下的。
fn two(t: &T) -> (JobId, JobId) {
    (
        t.h.open_job(new_job("書單頁加上分享鈕")).unwrap(),
        t.h.open_job(new_job("書單頁改版")).unwrap(),
    )
}

#[test]
fn fires_exactly_once_at_due() {
    let t = open("held-once");
    let (job, into) = two(&t);
    assert_eq!(
        hold(&t, job, into, NOW).unwrap(),
        HeldDone::Kept { version: 1 }
    );
    assert_eq!(version(&t.db, job), 1, "按下不讓版本號加一");
    assert!(tick(&t, NOW + 9_999).fired.is_empty(), "還沒到時不送");
    assert_eq!(merged_into(&t.db, job), None);
    let r = tick(&t, NOW + 10_000);
    assert_eq!(r.fired.len(), 1, "{r:?}");
    assert!(r.fired[0].contains("〔併入〕到時送出 工作"), "{r:?}");
    assert_eq!(merged_into(&t.db, job), Some(into));
    assert_eq!(version(&t.db, job), 2);
    let c = Connection::open(&t.db).unwrap();
    let grasp: (String, String) = c
        .query_row("SELECT know, depth FROM jobs WHERE id = ?1", [job], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(
        grasp,
        ("some".into(), "gist".into()),
        "懂多少跟併進同一筆存"
    );
    let actor: String = c
        .query_row(
            "SELECT actor FROM history WHERE job_id = ?1 ORDER BY seq DESC LIMIT 1",
            [job],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(actor, "web", "歷史記成網頁按的");
    assert!(tick(&t, NOW + 20_000).fired.is_empty(), "送過的不再送");
    assert_eq!(ended(&t.db), vec![Some("sent".to_string())]);
}

#[test]
fn undo_within_ten_seconds_leaves_the_job_alone() {
    let t = open("held-undo");
    let (job, into) = two(&t);
    hold(&t, job, into, NOW).unwrap();
    let undo = |now| {
        t.h.held(HeldWrite::Undo {
            job,
            slot: held::merge_slot(job),
            now,
            held: None,
        })
    };
    assert_eq!(undo(NOW + 9_000).unwrap(), HeldDone::Kept { version: 1 });
    tick(&t, NOW + 10_000);
    assert_eq!(merged_into(&t.db, job), None);
    assert_eq!(version(&t.db, job), 1, "那件什麼都沒變");
    assert_eq!(ended(&t.db), vec![Some("undone".to_string())]);
    // 再按一次、到時之後才復原：做不了，照樣送出。
    hold(&t, job, into, NOW + 20_000).unwrap();
    assert!(matches!(
        undo(NOW + 30_000),
        Err(StoreError::Refused(foreman_core::decide::Refusal::NotNow))
    ));
}

#[test]
fn moved_before_due_is_refused_with_one_alert() {
    let t = open("held-refused");
    let (job, into) = two(&t);
    hold(&t, job, into, NOW).unwrap();
    move_to(&t.h, job, Move::To(Shelf::ThisWeek), Actor::Web { seen: 1 }).unwrap();
    let r = tick(&t, NOW + 10_000);
    assert!(r.fired[0].contains("沒送出"), "{r:?}");
    assert_eq!(merged_into(&t.db, job), None, "被動過就不併");
    assert_eq!(ended(&t.db), vec![Some("refused".to_string())]);
    let alerts = open_alerts(&t.db);
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(
        alerts[0].starts_with("〔併入〕未送出（「")
            && alerts[0].contains("」）：等待的 10 秒內，此工作已被其他操作或 AI 變更"),
        "{alerts:?}"
    );
    // 之後這件又被指令動了：提醒同一筆收掉。
    move_to(&t.h, job, Move::To(Shelf::Later), Actor::Cli { seen: 2 }).unwrap();
    assert!(open_alerts(&t.db).is_empty(), "那件動過了，提醒要收掉");
}

#[test]
fn two_refused_at_once_keep_two_alerts() {
    let t = open("held-two");
    let (a, into) = two(&t);
    let b = t.h.open_job(new_job("書單頁加上收藏")).unwrap();
    hold(&t, a, into, NOW).unwrap();
    hold(&t, b, into, NOW).unwrap();
    for j in [a, b] {
        move_to(&t.h, j, Move::To(Shelf::Later), Actor::Program).unwrap();
    }
    let r = tick(&t, NOW + 10_000);
    assert!(r.errors.is_empty(), "{r:?}");
    let alerts = open_alerts(&t.db);
    assert_eq!(alerts.len(), 2, "兩筆各一則");
    assert!(
        alerts.iter().any(|a| a.contains("「書單頁加上收藏」")) && alerts[0] != alerts[1],
        "兩則要寫得出是哪一件：{alerts:?}"
    );
    let next = tick(&t, NOW + 11_000);
    assert!(next.errors.is_empty() && next.fired.is_empty(), "{next:?}");
    // 一直沒動的 7 天後收掉。
    tick(&t, NOW + 8 * 24 * 3_600_000);
    assert!(open_alerts(&t.db).is_empty(), "7 天後要收掉");
}

#[test]
fn pressing_again_replaces_the_waiting_one() {
    let t = open("held-again");
    let (job, into) = two(&t);
    let other = t.h.open_job(new_job("書單頁加上排行")).unwrap();
    hold(&t, job, into, NOW).unwrap();
    hold(&t, job, other, NOW + 3_000).unwrap();
    assert_eq!(ended(&t.db), vec![Some("replaced".to_string()), None]);
    tick(&t, NOW + 10_000);
    assert_eq!(merged_into(&t.db, job), None, "重算 10 秒，舊的那刻不送");
    tick(&t, NOW + 13_000);
    assert_eq!(merged_into(&t.db, job), Some(other), "照後按的那個併");
}

#[test]
fn bad_target_or_stale_is_refused_on_press() {
    let t = open("held-bad");
    let (job, into) = two(&t);
    let gone = t.h.open_job(new_job("舊書單")).unwrap();
    store_common::drop_job(&t.h, gone, "不做了", Actor::Program).unwrap();
    assert!(matches!(
        hold(&t, job, job, NOW),
        Err(StoreError::BadMergeTarget { .. })
    ));
    assert!(matches!(
        hold(&t, job, gone, NOW),
        Err(StoreError::BadMergeTarget { .. })
    ));
    let stale = t.h.held(HeldWrite::Hold {
        job,
        seen: 7,
        slot: held::merge_slot(job),
        press: press(job, 7, into),
        now: NOW,
        due_at: NOW + held::WAIT_MS,
        into: Some(into),
    });
    assert!(matches!(stale, Err(StoreError::Stale { .. })), "{stale:?}");
    assert!(ended(&t.db).is_empty(), "按下就被擋的不記");
}

#[test]
fn the_same_one_fired_twice_does_nothing_the_second_time() {
    let t = open("held-twice");
    let (job, into) = two(&t);
    hold(&t, job, into, NOW).unwrap();
    let fire = || {
        t.h.held(HeldWrite::Fire {
            held: 1,
            act: FireAct::Move(MoveAct {
                job,
                mv: Move::MergeInto { into },
                actor: Actor::Web { seen: 1 },
                grasp: Grasp::new("some", "gist"),
            }),
            say: "〔併入〕".to_string(),
        })
    };
    assert!(matches!(fire().unwrap(), HeldDone::Sent(_)));
    assert_eq!(fire().unwrap(), HeldDone::Gone);
    assert_eq!(ended(&t.db), vec![Some("sent".to_string())]);
    assert!(open_alerts(&t.db).is_empty());
}

/// 〔選項〕選了、還在等 10 秒就放棄那件：那個選擇一起取消，到時不送、頁頂沒有「沒送出」的提醒。
/// 〔併入〕那筆自己就是走放棄那條路，照樣標成送出（`fires_exactly_once_at_due` 驗）。
#[test]
fn giving_up_takes_back_a_choice_still_waiting() {
    let t = open("held-give-up");
    let (job, other) = two(&t);
    for (j, slot) in [
        (job, held::question_slot(1)),
        (other, held::question_slot(2)),
    ] {
        t.h.held(HeldWrite::Hold {
            job: j,
            seen: 1,
            slot,
            press: serde_json::json!({
                "format": 4, "button": "B12", "action": "question_answer", "job": j, "version": 1,
                "check": {"question": 1, "text": "匯出成哪一種？"}, "input": {"key": "csv"},
            })
            .to_string(),
            now: NOW,
            due_at: NOW + held::WAIT_MS,
            into: None,
        })
        .unwrap();
    }
    store_common::drop_job(&t.h, job, "不做了", Actor::Web { seen: 1 }).unwrap();
    assert_eq!(
        ended(&t.db),
        vec![Some("undone".to_string()), None],
        "只收放棄的那件"
    );
    let r = tick(&t, NOW + 10_000);
    assert_eq!(r.fired.len(), 1, "只剩別件那筆：{r:?}");
    assert!(
        open_alerts(&t.db).iter().all(|a| !a.contains("分享鈕")),
        "{:?}",
        open_alerts(&t.db)
    );
}
