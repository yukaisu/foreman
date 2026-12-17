//! 使用者自己的記帳：晚點提醒、拿回來、看過、全部看過、網頁按鈕次數。都不動工作的版本號。
//!
//! 邊界：真的資料檔與寫入的執行緒，直接送寫入那一層（`Handle::mark`）、組整包（`web::data::home`）看結果；
//! 網頁那一層（按鈕處理表、送出）在 `web_press_table.rs`。
//! 1. 晚點提醒、拿回來、看過、全部看過都不讓版本號加一。
//! 2. 選時間的：時間到之前整包 `snooze` 有值、`state` 是 `snoozed`；時間到後是 null、`changed_at` 不變（不算新的）。
//! 3. 有新動靜再說：這件之後變了（版本號加一）就不算數；擋住 AI 的（停在沒標種類的關卡）從寫入層直接送也不收
//!    （拿掉 `store/apply.rs` 的 `may_snooze` 裡那個判斷會紅）；沒停著等你的不收；時間不晚於現在的不收。
//! 4. 計數與 5% 提醒：20 次 2 次出、20 次 1 次（剛好 5%）不出、19 次不出、第 8 天前的不算進去。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, Edit, EditAct, JobId, MarkAct, Millis, StoreError, Words};
use foreman::web::data;
use foreman_core::decide::Refusal;
use serde_json::Value;
use std::path::PathBuf;
use store_common::{NOW, clock, passed, send, snapshot_of, started_walk_job, temp_dir, walk_job};

/// 停在合併那一關：AI 已經做完，不擋 AI（`blocks_ai` 是 false），可以選「有新動靜再說」。
const MERGE: &str = r#"format = 4
name = "merge-only"
title = "合併"

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
"#;

const DAY: Millis = 86_400_000;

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

fn home(t: &T, now: Millis) -> Value {
    data::home(&Reader::open(&t.db).unwrap(), now).unwrap()
}

fn job(home: &Value, id: JobId) -> Value {
    home["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == id)
        .unwrap()
        .clone()
}

/// 停在合併那一關的一件（不擋 AI）。
fn at_merge(t: &T) -> JobId {
    let new = foreman::store::NewJob {
        snapshot: snapshot_of(MERGE, "做一件事"),
        given: Default::default(),
        ..started_walk_job("首頁的圖延後載入", false)
    };
    let id = t.h.open_job(new).unwrap();
    send(&t.h, id, passed(1, None), Actor::Program).unwrap();
    id
}

/// 停在沒標種類的關卡的一件（擋 AI）。
fn at_gate(t: &T) -> JobId {
    let id =
        t.h.open_job(started_walk_job("價格改成整數", false))
            .unwrap();
    send(&t.h, id, passed(1, None), Actor::Program).unwrap();
    id
}

fn not_now(r: Result<Option<i64>, StoreError>) -> bool {
    matches!(r, Err(StoreError::Refused(Refusal::NotNow)))
}

#[test]
fn marks_never_bump_the_version() {
    let t = open("marks-version");
    let id = at_merge(&t);
    let before = job(&home(&t, NOW), id);
    let v = before["version"].as_i64().unwrap();
    let marks = [
        MarkAct::Snooze {
            job: id,
            until: Some(NOW + DAY),
            now: NOW,
        },
        MarkAct::Unsnooze { job: id },
        MarkAct::Seen { job: id, now: NOW },
        MarkAct::SeenAll { now: NOW },
        MarkAct::CountPress {
            day: "2026-12-18".into(),
            stale: false,
        },
    ];
    for m in marks {
        let got = t.h.mark(m.clone()).unwrap();
        if let Some(got) = got {
            assert_eq!(got, v, "{m:?} 回的是現在的版本號");
        }
    }
    let after = job(&home(&t, NOW), id);
    assert_eq!(after["version"], v, "記帳不讓版本號加一");
    assert_eq!(
        after["changed_at"], before["changed_at"],
        "記帳不算這件有變"
    );
    assert_eq!(after["seen_at"], NOW);
    assert_eq!(home(&t, NOW)["last_seen_all_at"], NOW);
}

#[test]
fn snooze_until_comes_back_and_is_not_new() {
    let t = open("marks-until");
    let id = at_merge(&t);
    let changed = job(&home(&t, NOW), id)["changed_at"].clone();
    t.h.mark(MarkAct::Snooze {
        job: id,
        until: Some(NOW + 3_600_000),
        now: NOW,
    })
    .unwrap();
    let held = job(&home(&t, NOW + 1), id);
    assert_eq!(held["state"], "snoozed");
    assert_eq!(held["snooze"]["until"], NOW + 3_600_000);
    assert_eq!(
        held["buttons"]["B11"]["can"], true,
        "收著的有〔拿回來〕〔改時間〕"
    );
    let back = job(&home(&t, NOW + 3_600_000), id);
    assert_eq!(back["snooze"], Value::Null, "時間到了不再收著");
    assert_eq!(back["state"], "needs_you", "回到等你區");
    assert_eq!(
        back["changed_at"], changed,
        "時間到不算這件有變，不會變成新的"
    );
    // 拿回來：刪掉；沒收著的再拿回來做不了。
    t.h.mark(MarkAct::Unsnooze { job: id }).unwrap();
    assert!(not_now(t.h.mark(MarkAct::Unsnooze { job: id })));
}

#[test]
fn on_news_comes_back_when_the_job_changes() {
    // 寫入那支的時鐘由測試撥：按下之後才改標題，改的時間要晚於按下那刻。
    let at = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(NOW));
    let tick = at.clone();
    let db = temp_dir("marks-news").join("foreman.db");
    let w = Writer::open(
        &db,
        Box::new(move || tick.load(std::sync::atomic::Ordering::SeqCst)),
    )
    .unwrap();
    let t = T {
        db,
        h: w.handle(),
        _w: w,
    };
    let id = at_merge(&t);
    t.h.mark(MarkAct::Snooze {
        job: id,
        until: None,
        now: NOW + 1_000,
    })
    .unwrap();
    let z = job(&home(&t, NOW + DAY), id);
    assert_eq!(z["snooze"]["on_news"], true, "沒動靜就一直收著");
    let v = z["version"].as_i64().unwrap();
    at.store(NOW + 2_000, std::sync::atomic::Ordering::SeqCst);
    t.h.edit_job(EditAct {
        job: id,
        edit: Edit::Title(Words::new("首頁的圖先不載入").unwrap()),
        actor: Actor::Cli { seen: v },
    })
    .unwrap();
    let back = job(&home(&t, NOW + DAY), id);
    assert_eq!(back["snooze"], Value::Null, "這件變了就回來");
    assert_eq!(back["state"], "needs_you");
}

#[test]
fn snooze_rules_live_in_the_write() {
    let t = open("marks-rules");
    let gate = at_gate(&t);
    let snooze = |job, until| {
        t.h.mark(MarkAct::Snooze {
            job,
            until,
            now: NOW,
        })
    };
    assert!(not_now(snooze(gate, None)), "AI 停著等你的不收有新動靜再說");
    assert!(snooze(gate, Some(NOW + DAY)).is_ok(), "選時間的收");
    assert!(not_now(snooze(gate, Some(NOW))), "時間不晚於現在的不收");
    let idle = t.h.open_job(walk_job("還沒決定的", false)).unwrap();
    assert!(not_now(snooze(idle, Some(NOW + DAY))), "沒停著等你的不收");
    assert!(matches!(
        snooze(999, Some(NOW + DAY)),
        Err(StoreError::NoSuchJob(999))
    ));
}

fn count(t: &T, day: &str, total: usize, stale: usize) {
    for i in 0..total {
        t.h.mark(MarkAct::CountPress {
            day: day.into(),
            stale: i < stale,
        })
        .unwrap();
    }
}

fn rate_line(t: &T, now: Millis) -> Option<String> {
    home(t, now)["health"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|h| h["raw"].as_str())
        .find(|r| r.contains("回畫面過期"))
        .map(str::to_string)
}

#[test]
fn stale_rate_over_five_percent_shows_one_line() {
    let today = foreman::taipei::date(NOW);
    let t = open("marks-rate-20-2");
    count(&t, &today, 20, 2);
    assert_eq!(
        rate_line(&t, NOW).as_deref(),
        Some("最近 7 天網頁按鈕按了 20 次，2 次（10%）回畫面過期，超過 5%，要回頭看版本號的比法")
    );
    let t = open("marks-rate-20-1");
    count(&t, &today, 20, 1);
    assert_eq!(rate_line(&t, NOW), None, "剛好 5% 不算超過");
    let t = open("marks-rate-19");
    count(&t, &today, 19, 5);
    assert_eq!(rate_line(&t, NOW), None, "不到 20 次不算");
    let t = open("marks-rate-old");
    count(&t, &foreman::taipei::date(NOW - 7 * DAY), 20, 10);
    count(&t, &foreman::taipei::date(NOW - 6 * DAY), 10, 0);
    count(&t, &today, 10, 1);
    assert_eq!(
        rate_line(&t, NOW),
        None,
        "第 8 天前的不算進去：最近 7 天 20 次 1 次"
    );
}
