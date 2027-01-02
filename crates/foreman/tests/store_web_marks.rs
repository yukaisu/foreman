//! 使用者自己的記帳：晚點提醒、拿回來、看過、全部看過、網頁按鈕次數。都不動工作的版本號。
//!
//! 邊界：真的資料檔與寫入的執行緒，直接送寫入那一層（`Handle::mark`）、組整包（`web::data::home`）看結果；
//! 網頁那一層（按鈕處理表、送出）在 `web_press_table.rs`。
//! 1. 晚點提醒、拿回來、看過、全部看過都不讓版本號加一。
//! 2. 選時間的：時間到之前整包 `snooze` 有值、`state` 是 `snoozed`；時間到後是 null、`changed_at` 不變（不算新的）。
//! 3. 有新動靜再說：這件之後變了（版本號加一）就不算數；擋住 AI 的（停在沒標種類的關卡）從寫入層直接送也不收
//!    （拿掉 `store/apply.rs` 的 `may_snooze` 裡那個判斷會紅）；沒停著等你的不收；時間不晚於現在的不收。
//! 4. 全部看過收掉換模型那種頁頂提醒，別種不動。
//! 5. 計數與 5% 提醒：20 次 2 次出、20 次 1 次（剛好 5%）不出、19 次不出、第 8 天前的不算進去。
//! 6. 剛開好、還沒決定要不要做與本週還沒開始的：整包的 `place_since` 等於 `created_at`、`moved_from` 是 null。
//!    新面板靠這兩件事分「開好沒人動過」（算新的）與動過、搬來的（照舊收在等待中），後端改了這裡會紅。
//! 7. 標優先：標、取消、重複標都不讓版本號加一，重新開資料檔還在；沒標去取消回做不了；做完、放棄的從寫入層直接送也不收
//!    （拿掉 `store/apply.rs` 的 `may_prioritize` 會紅）；放棄後重新開啟接回的那件，標記清掉（拿掉 `store/reopen.rs` 那句會紅）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    ALERT_ACCOUNT, ALERT_MODEL, ALERT_PUT_BACK, Actor, AlertWrite, Edit, EditAct, JobId, MarkAct,
    Millis, ReopenAct, Reopening, StoreError, Words,
};
use foreman::web::data;
use foreman::web::press;
use foreman_core::decide::Refusal;
use serde_json::{Value, json};
use std::path::PathBuf;
use store_common::{
    NOW, clock, drop_job, passed, send, snapshot_of, started_walk_job, temp_dir, walk_job,
};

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

/// 〔全部看過〕收掉換模型、還原時另存了提交這兩種提醒，別種（帳號停了，要等事情好了才收）留著。
#[test]
fn seen_all_clears_only_alerts_that_are_done_once_seen() {
    let t = open("marks-alerts");
    for (kind, raw) in [
        (ALERT_MODEL, "換了模型"),
        (ALERT_PUT_BACK, "另存成分支"),
        (ALERT_ACCOUNT, "帳號停了"),
    ] {
        let (kind, raw) = (kind.to_string(), raw.to_string());
        let subject = "x".to_string();
        t.h.alert(AlertWrite::Set { kind, subject, raw }).unwrap();
    }
    let health = |t: &T| -> Vec<String> {
        let raws = home(t, NOW)["health"].as_array().unwrap().clone();
        raws.iter()
            .map(|h| h["raw"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(health(&t), ["換了模型", "另存成分支", "帳號停了"]);
    t.h.mark(MarkAct::SeenAll { now: NOW }).unwrap();
    assert_eq!(health(&t), ["帳號停了"]);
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
        "收著的有〔取回〕〔變更時間〕"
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
    t.h.edit_job(EditAct::new(
        id,
        Edit::Title(Words::new("首頁的圖先不載入").unwrap()),
        Actor::Cli { seen: v },
    ))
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
        .find(|r| r.contains("因畫面過期而失敗"))
        .map(str::to_string)
}

/// 那一行提醒的 `since`。
fn rate_since(t: &T, now: Millis) -> Option<Value> {
    home(t, now)["health"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| {
            h["raw"]
                .as_str()
                .is_some_and(|r| r.contains("因畫面過期而失敗"))
        })
        .map(|h| h["since"].clone())
}

#[test]
fn stale_rate_over_five_percent_shows_one_line() {
    let today = foreman::taipei::date(NOW);
    let t = open("marks-rate-20-2");
    count(&t, &today, 20, 2);
    assert_eq!(
        rate_line(&t, NOW).as_deref(),
        Some(
            "最近 7 天的 20 次網頁操作中，2 次（10%）因畫面過期而失敗，超過 5%，需檢查版本比對方式"
        )
    );
    // 同一天重抓 `since` 不變：不然畫面每次重抓都當成有變、整頁重畫。
    let since = rate_since(&t, NOW).unwrap();
    assert_eq!(rate_since(&t, NOW + 60_000), Some(since.clone()));
    assert_eq!(
        since,
        json!(foreman::taipei::day_start(NOW - 6 * DAY)),
        "從 7 天前那天零點算起"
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

/// 照網頁送出的樣子組一筆。
fn body(button: &str, action: &str, job: Option<JobId>, version: Option<i64>) -> Value {
    json!({"format": 4, "button": button, "action": action, "job": job, "version": version, "check": null, "input": null})
}

#[test]
fn seen_buttons_go_through_the_press_path() {
    let t = open("marks-press");
    let id = at_merge(&t);
    let v = job(&home(&t, NOW), id)["version"].as_i64().unwrap();
    // 〔全部看過〕：頁面層，沒有工作。
    let (r, _) = press::once(&t.db, &t.h, &body("B08", "seen_all", None, None), NOW);
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(home(&t, NOW)["last_seen_all_at"], NOW);
    // 〔看過這件〕帶舊的版本號照樣收（面板開著時這件換了一版），版本號不動。
    let (r, _) = press::once(
        &t.db,
        &t.h,
        &body("B78", "job_seen", Some(id), Some(v - 1)),
        NOW,
    );
    assert_eq!(r["ok"], true, "帶舊版本號也要收：{r}");
    assert_eq!(r["job"]["seen_at"], NOW, "{r}");
    assert_eq!(r["job"]["version"], v, "看過不讓版本號加一");
    // 放棄了的也收。
    let gone = at_gate(&t);
    drop_job(&t.h, gone, "不做了", Actor::Program).unwrap();
    let (r, _) = press::once(
        &t.db,
        &t.h,
        &body("B78", "job_seen", Some(gone), Some(1)),
        NOW,
    );
    assert_eq!(r["ok"], true, "放棄了的也記得看過：{r}");
    // 動作名對不上的不收。
    let (r, _) = press::once(
        &t.db,
        &t.h,
        &body("B78", "seen_all", Some(id), Some(v)),
        NOW,
    );
    assert_eq!(r["ok"], false, "{r}");
}

/// 資料檔裡記的（總次數, 畫面過期次數）。
fn counted(t: &T) -> (i64, i64) {
    rusqlite::Connection::open(&t.db)
        .unwrap()
        .query_row(
            "SELECT coalesce(sum(total), 0), coalesce(sum(stale), 0) FROM press_days",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

#[test]
fn every_press_is_counted_but_seen_is_not() {
    let t = open("marks-count");
    let sent = body("B14", "plan_approve", Some(1), Some(3));
    press::count(&t.h, &sent, &json!({"ok": false, "error": "stale"}), NOW);
    press::count(&t.h, &sent, &json!({"ok": true}), NOW);
    press::count(&t.h, &sent, &json!({"ok": false, "error": "not_now"}), NOW);
    assert_eq!(counted(&t), (3, 1), "只有回畫面過期的算過期");
    press::count(
        &t.h,
        &body("B78", "job_seen", Some(1), Some(3)),
        &json!({"ok": false, "error": "stale"}),
        NOW,
    );
    assert_eq!(counted(&t), (3, 1), "打開面板自動送的看過不算人按的");
}

/// 新面板把「`place_since` 不晚於 `created_at`、`moved_from` 是 null」當成開好沒人動過；兩種還沒開始的開法都要這樣給。
#[test]
fn fresh_jobs_have_place_since_equal_to_created_at() {
    let t = open("marks-fresh");
    for (opening, place) in [
        (foreman::store::Opening::Undecided, "undecided"),
        (foreman::store::Opening::ThisWeek, "this_week"),
    ] {
        let id =
            t.h.open_job(foreman::store::NewJob {
                opening,
                ..walk_job("開好還沒動", false)
            })
            .unwrap();
        let j = job(&home(&t, NOW), id);
        assert_eq!(j["place"], place, "{opening:?}");
        assert!(j["created_at"].is_i64(), "{opening:?} 該有開工作的時間");
        assert_eq!(
            j["place_since"], j["created_at"],
            "{opening:?}：剛開好的 place_since 要等於 created_at"
        );
        assert!(j["moved_from"].is_null(), "{opening:?}：不是搬來的");
    }
}

fn prioritized(t: &T, id: JobId) -> bool {
    Reader::open(&t.db).unwrap().prioritized(id).unwrap()
}

/// 標優先的寫入：存進資料檔、不動版本號、整包卡片帶 `priority`。
#[test]
fn priority_is_kept_in_the_file_and_never_bumps_the_version() {
    let t = open("marks-priority");
    let id = at_merge(&t);
    let v = job(&home(&t, NOW), id)["version"].as_i64().unwrap();
    let mark = |on| {
        t.h.mark(MarkAct::Priority {
            job: id,
            on,
            now: NOW,
        })
    };
    assert!(not_now(mark(false)), "沒標去取消回做不了");
    assert_eq!(mark(true).unwrap(), Some(v));
    assert_eq!(mark(true).unwrap(), Some(v), "重複標不出錯");
    assert!(prioritized(&t, id));
    let one = job(&home(&t, NOW), id);
    assert_eq!(
        (one["version"].as_i64(), &one["card"]["priority"]),
        (Some(v), &json!(true))
    );
    assert_eq!(mark(false).unwrap(), Some(v));
    assert!(!prioritized(&t, id));
    assert_eq!(job(&home(&t, NOW), id)["card"]["priority"], false);
    mark(true).unwrap();
    let T { db, _w, h } = t;
    drop((_w, h));
    let reader = Reader::open(&db).unwrap();
    assert!(
        reader.prioritized(id).unwrap(),
        "關掉寫入、重新開資料檔後還在"
    );
}

/// 做完的不收：寫入層直接送也擋（拿掉 `may_prioritize` 看狀態那半會紅）。
#[test]
fn priority_refuses_done_jobs() {
    let t = open("marks-priority-done");
    let one = "format = 4\nname = \"one\"\ntitle = \"一格\"\n\n[[step]]\nid = \"code\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n";
    let new = foreman::store::NewJob {
        snapshot: snapshot_of(one, "做一件事"),
        given: Default::default(),
        ..started_walk_job("做完的", false)
    };
    let id = t.h.open_job(new).unwrap();
    send(&t.h, id, passed(1, None), Actor::Program).unwrap();
    let done = matches!(
        foreman::store::read::Reader::open(&t.db).unwrap().job(id).unwrap().unwrap(),
        foreman::store::Read::Ok(ref r) if r.row.job.status == foreman_core::decide::Status::Done
    );
    assert!(done, "測試要的是一件做完的工作");
    let got = t.h.mark(MarkAct::Priority {
        job: id,
        on: true,
        now: NOW,
    });
    assert!(
        matches!(got, Err(StoreError::Refused(Refusal::Finished))),
        "{got:?}"
    );
}

/// 放棄的不收；放棄前標了、重新開啟接回的那件不帶回來。
#[test]
fn priority_refuses_finished_jobs_and_is_cleared_on_reopen() {
    let t = open("marks-priority-drop");
    let id = t.h.open_job(walk_job("還沒決定的", false)).unwrap();
    let mark = |on| {
        t.h.mark(MarkAct::Priority {
            job: id,
            on,
            now: NOW,
        })
    };
    mark(true).unwrap();
    drop_job(&t.h, id, "先不做", Actor::Program).unwrap();
    assert!(
        matches!(mark(true), Err(StoreError::Refused(Refusal::Finished))),
        "放棄的不收"
    );
    assert_eq!(
        job(&home(&t, NOW), id)["card"]["priority"],
        false,
        "放棄的不畫優先"
    );
    let seen = job(&home(&t, NOW), id)["version"].as_i64().unwrap();
    let back =
        t.h.reopen(ReopenAct {
            job: id,
            actor: Actor::Web { seen },
        })
        .unwrap();
    assert!(
        matches!(back, Reopening::Done(ref r) if r.job == id),
        "{back:?}"
    );
    assert!(!prioritized(&t, id), "接回來的那件還標著優先");
}
