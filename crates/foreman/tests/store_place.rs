//! 去處與〔開始〕：只有放在本週、而且這次進本週後按過開始的工作才會往下走；移出本週等於停下，
//! 拉回本週再按開始從被打斷的那一格重做；不合理的組合資料檔自己擋。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；工人與你都由測試扮演（直接送事、直接移動）。
//! 1. 還沒決定的工作，送什麼都不動；移到本週、按開始才跑。外面送開始、下一格、停下一律拒絕
//!    （另一支拿照表本來會收的狀態打：存著的該走下一格送下一格、在跑的送停下）。
//! 2. 在跑的移到以後：叫停、舊回報被拒絕；拉回、按開始：同一格重做、進格次數不變。
//! 3. 停在關卡的移出再拉回、按開始：還在關卡、從何時開始等你沒變、核准照收。
//! 4. 不能往下走時：核准後停在該走下一格不跑；重試不收、什麼都沒寫；按開始後才跑。
//! 5. 不該出現的組合，直接新增、修改資料檔都被擋；六個去處代號資料檔都收。
//! 6. 〔開始〕在每種狀態做什麼（對畫面格式那張四列表）、做完與取消的不收、帶舊版本號回畫面過期。
//! 7. 明說要做的工作開出來就在跑。
//! 8. 被取消（放棄、關卡退回取消）的去處一律是放棄；關卡退回取消的沒有放棄原因。
//! 9. 等子工作的大工作移出本週：送「子工作都結束了」被拒、開一批子工作回「現在不行」，什麼都沒寫、版本號沒動；
//!    拉回本週按開始後兩件都收。拿掉 `walk` 的「不能往下走不收子工作都結束了」，開子工作是最後一格時會在本週外做完。
//!
//! 保護不到：工人真的被叫停（之後的工人那條線領「叫停」）；巡查依先後或排定時間開始（之後的巡查那條線）。
//! 放棄留原因、併進別件在 `tests/store_drop.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Actor, Applied, Changed, JobId, Move, NewJob, OpenChildren, Opened, Shelf, StoreError,
};
use foreman_core::decide::{Effect, Event, Job, Note, Refusal, Status, Why};
use foreman_core::place::Place;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use store_common::{
    bring_in_and_start, child, drop_job, move_to, new_child, passed, readable, send, snapshot_of,
    started_walk_job, temp_dir, tick, ticking_clock, to_children, walk_job,
};

const P: Actor = Actor::Program;

fn setup(name: &str) -> (PathBuf, Writer) {
    let dir = temp_dir(name);
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    (db, writer)
}

fn to(h: &Handle, job: JobId, shelf: Shelf) -> Applied {
    move_to(h, job, Move::To(shelf), P).unwrap()
}

fn start(h: &Handle, job: JobId) -> Applied {
    move_to(h, job, Move::Start, P).unwrap()
}

fn not_now(r: Result<Applied, StoreError>) {
    match r {
        Err(StoreError::Refused(Refusal::NotNow)) => {}
        other => panic!("應該回「現在不收」，拿到 {other:?}"),
    }
}

/// 工作那一列的（狀態查詢欄, 去處, 按過開始, 從何時開始等你, 版本號）。
fn row(conn: &Connection, job: JobId) -> (String, String, bool, Option<i64>, i64) {
    conn.query_row(
        "SELECT status, place, started, waiting_since, version FROM jobs WHERE id = ?1",
        [job],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get::<_, i64>(2)? == 1,
                r.get(3)?,
                r.get(4)?,
            ))
        },
    )
    .unwrap()
}

fn effects_of(conn: &Connection, job: JobId) -> Vec<Effect> {
    conn.prepare("SELECT effect FROM effects WHERE job_id = ?1 ORDER BY id")
        .unwrap()
        .query_map([job], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|t| serde_json::from_str(&t.unwrap()).unwrap())
        .collect()
}

fn notes_of(db: &Path, job: JobId) -> Vec<Note> {
    Reader::open(db)
        .unwrap()
        .history(job)
        .unwrap()
        .into_iter()
        .map(|h| h.note)
        .collect()
}

/// 整個資料檔每張表每一列，轉成文字（比「什麼都沒寫」用）。
fn dump(db: &Path) -> String {
    let conn = Connection::open(db).unwrap();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut out = String::new();
    for table in tables {
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let n = stmt.column_count();
        let rows = stmt
            .query_map([], |r| {
                (0..n)
                    .map(|i| r.get::<_, rusqlite::types::Value>(i))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap();
        for values in rows {
            out.push_str(&format!("{table}: {:?}\n", values.unwrap()));
        }
    }
    out
}

fn drain(rx: &Receiver<Changed>) {
    while rx.try_recv().is_ok() {}
}

#[test]
fn t1_undecided_job_moves_only_after_start() {
    let (db, writer) = setup("place-undecided");
    let h = writer.handle();
    let rx = h.subscribe().unwrap();
    let conn = Connection::open(&db).unwrap();
    let job = h.open_job(walk_job("還沒決定", true)).unwrap();
    assert_eq!(
        row(&conn, job),
        ("pending".into(), "undecided".into(), false, None, 1)
    );
    // 送每一種事（取消以外）都不動：開始、下一格、停下是外面送不進來的；其他照表本來就不收。
    let events = [
        Event::Start,
        Event::Next,
        Event::Halt,
        passed(1, None),
        Event::Failed {
            run: 1,
            reason: "x".into(),
        },
        Event::Broken {
            run: 1,
            reason: "x".into(),
        },
        Event::ChildrenDone {
            run: 1,
            cancelled: 0,
        },
        Event::Approve { run: 1 },
        Event::Reject {
            run: 1,
            note: "x".into(),
        },
        Event::Retry { run: 1 },
    ];
    drain(&rx);
    let before = dump(&db);
    for ev in events {
        let r = send(&h, job, ev.clone(), P);
        assert!(
            matches!(r, Err(StoreError::Refused(Refusal::NotNow))),
            "{ev:?}：{r:?}"
        );
    }
    not_now(move_to(&h, job, Move::Start, P));
    not_now(move_to(&h, job, Move::To(Shelf::Undecided), P));
    assert_eq!(dump(&db), before, "被拒絕卻寫了東西");
    assert!(rx.try_recv().is_err(), "被拒絕卻發了通知");

    // 移到本週：還是等開始、沒按過開始；外面送開始照樣不收。
    let moved = to(&h, job, Shelf::ThisWeek);
    assert_eq!(
        (moved.version, moved.place, moved.started),
        (2, Place::ThisWeek, false)
    );
    assert_eq!(rx.try_recv().ok(), Some(Changed::Job { job, version: 2 }));
    assert_eq!(moved.job.status, Status::Pending);
    let (place_since, updated_at): (i64, i64) = conn
        .query_row(
            "SELECT place_since, updated_at FROM jobs WHERE id = ?1",
            [job],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        place_since, updated_at,
        "去處的時間是移到本週那次寫入的時間"
    );
    assert_ne!(place_since, tick(0), "去處的時間還是開工作時的");
    not_now(send(&h, job, Event::Start, P));
    // 按開始才跑。
    let started = start(&h, job);
    assert_eq!(started.job.status, Status::Running { step: 0, run: 1 });
    assert!(started.started);
    assert_eq!(
        row(&conn, job),
        ("running".into(), "this_week".into(), true, None, 3)
    );
    assert_eq!(
        notes_of(&db, job),
        vec![
            Note::Opened,
            Note::Moved {
                to: Place::ThisWeek
            },
            Note::StartPressed,
            Note::Started,
            Note::Entered {
                step: 0,
                run: 1,
                entry: 1
            },
        ]
    );
    let after: i64 = conn
        .query_row("SELECT place_since FROM jobs WHERE id = ?1", [job], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(after, place_since, "按開始不動去處的時間");
    // 按過了再按：不收。
    not_now(move_to(&h, job, Move::Start, P));
}

#[test]
fn t1_outside_next_and_halt_are_refused_even_where_the_table_would_take_them() {
    let (db, writer) = setup("place-outside");
    let h = writer.handle();
    // 以後、存著該走下一格：照表會收下一格，外面送的要擋。
    let ready = h
        .open_job(started_walk_job("以後的該走下一格", true))
        .unwrap();
    send(&h, ready, passed(1, Some(Vec::new())), P).unwrap();
    to(&h, ready, Shelf::Later);
    send(&h, ready, Event::Approve { run: 2 }, Actor::Web { seen: 3 }).unwrap();
    // 在跑：照表會收停下，外面送的要擋（停下只由移出本週送）。
    let running = h.open_job(started_walk_job("在跑", true)).unwrap();
    // 停在關卡、已經按過開始：再按開始照表會收（只記按過開始），要擋。
    let gate = h.open_job(started_walk_job("關卡", true)).unwrap();
    send(&h, gate, passed(1, Some(Vec::new())), P).unwrap();
    let before = dump(&db);
    not_now(send(&h, ready, Event::Next, P));
    not_now(send(&h, running, Event::Halt, P));
    not_now(move_to(&h, gate, Move::Start, P));
    assert_eq!(dump(&db), before, "被拒絕卻寫了東西");
}

#[test]
fn t2_running_job_moved_out_is_halted_and_reruns_same_entry() {
    let (db, writer) = setup("place-halt");
    let h = writer.handle();
    let conn = Connection::open(&db).unwrap();
    let job = h.open_job(started_walk_job("在跑", true)).unwrap();
    let moved = to(&h, job, Shelf::Later);
    assert_eq!(moved.job.status, Status::Halted { step: 0 });
    assert_eq!((moved.place, moved.started), (Place::Later, false));
    assert_eq!(
        effects_of(&conn, job).last(),
        Some(&Effect::Stop { step: 0, run: 1 }),
        "要做的事多一筆叫停"
    );
    let notes = notes_of(&db, job);
    assert_eq!(
        notes[notes.len() - 2..],
        [
            Note::Moved { to: Place::Later },
            Note::Halted { step: 0, run: 1 }
        ]
    );
    // 之後才到的舊回報「這格過了」：被拒絕、什麼都沒寫。
    let before = dump(&db);
    not_now(send(&h, job, passed(1, Some(Vec::new())), P));
    assert_eq!(dump(&db), before);

    // 拉回本週：還是被停掉；按開始從同一格重做，進格次數不變、換新編號。
    assert_eq!(
        to(&h, job, Shelf::ThisWeek).job.status,
        Status::Halted { step: 0 }
    );
    let again = start(&h, job);
    assert_eq!(again.job.status, Status::Running { step: 0, run: 2 });
    assert_eq!(again.job.entries.get(&0), Some(&1), "進格次數跟上次一樣");
    assert_eq!(
        effects_of(&conn, job).last(),
        Some(&Effect::Run {
            step: 0,
            run: 2,
            entry: 1
        })
    );
    // 停下前那個編號的回報，重做之後照樣進不來。
    let late = send(&h, job, passed(1, Some(Vec::new())), P);
    assert!(
        matches!(
            late,
            Err(StoreError::Refused(Refusal::StaleRun {
                current: 2,
                got: 1
            }))
        ),
        "{late:?}"
    );
    send(&h, job, passed(2, Some(Vec::new())), P).unwrap();
}

#[test]
fn t3_gate_survives_moving_out_and_back() {
    let (db, writer) = setup("place-gate");
    let h = writer.handle();
    let conn = Connection::open(&db).unwrap();
    let job = h.open_job(started_walk_job("關卡", true)).unwrap();
    send(&h, job, passed(1, Some(Vec::new())), P).unwrap();
    let (status, _, _, since, _) = row(&conn, job);
    assert_eq!((status.as_str(), since), ("waiting_you", Some(tick(1))));
    let gate = Status::WaitingYou {
        step: 1,
        run: 2,
        why: Why::Gate,
    };
    assert_eq!(to(&h, job, Shelf::Later).job.status, gate);
    assert_eq!(to(&h, job, Shelf::ThisWeek).job.status, gate);
    let pressed = start(&h, job);
    assert_eq!(pressed.job.status, gate, "還停在同一個關卡");
    assert_eq!(
        row(&conn, job),
        (
            "waiting_you".into(),
            "this_week".into(),
            true,
            Some(tick(1)),
            5
        ),
        "從何時開始等你沒變"
    );
    let approved = send(&h, job, Event::Approve { run: 2 }, Actor::Web { seen: 5 }).unwrap();
    assert_eq!(approved.job.status, Status::Running { step: 3, run: 3 });
}

#[test]
fn t4_cannot_go_means_no_walking_and_no_retry() {
    let (db, writer) = setup("place-blocked");
    let h = writer.handle();
    let conn = Connection::open(&db).unwrap();
    let ready = Status::Ready { step: 2 };

    // (a) 以後的工作在關卡被核准：存成該走下一格，不跑。
    let a = h.open_job(started_walk_job("以後被核准", true)).unwrap();
    send(&h, a, passed(1, Some(Vec::new())), P).unwrap();
    to(&h, a, Shelf::Later);
    let runs = effects_of(&conn, a).len();
    let got = send(&h, a, Event::Approve { run: 2 }, Actor::Web { seen: 3 }).unwrap();
    assert_eq!(got.job.status, ready);
    assert_eq!(effects_of(&conn, a).len(), runs, "不能往下走卻發了要做的事");

    // (b) 拉回本週、還沒做開始就核准：一樣存成該走下一格。
    let b = h
        .open_job(started_walk_job("本週沒按開始被核准", true))
        .unwrap();
    send(&h, b, passed(1, Some(Vec::new())), P).unwrap();
    to(&h, b, Shelf::Later);
    to(&h, b, Shelf::ThisWeek);
    let got = send(&h, b, Event::Approve { run: 2 }, Actor::Web { seen: 4 }).unwrap();
    assert_eq!(got.job.status, ready);
    assert_eq!(row(&conn, b).0, "ready");
    // 做開始才跑：該走下一格直接連走（子工作清單是空的跳過，截圖那格開始跑）。
    assert_eq!(start(&h, b).job.status, Status::Running { step: 3, run: 3 });

    // (c) 本週沒做開始、停在沒做完時按重試：現在不收，資料檔一個字都沒變。
    let c = h.open_job(started_walk_job("沒做完", true)).unwrap();
    send(
        &h,
        c,
        Event::Broken {
            run: 1,
            reason: "逾時".into(),
        },
        P,
    )
    .unwrap();
    to(&h, c, Shelf::Later);
    to(&h, c, Shelf::ThisWeek);
    let before = dump(&db);
    let retry = send(&h, c, Event::Retry { run: 2 }, Actor::Web { seen: 4 });
    assert!(
        matches!(retry, Err(StoreError::Refused(Refusal::NotNow))),
        "{retry:?}"
    );
    assert_eq!(dump(&db), before, "不收卻寫了東西");
    // 做開始（停在等你只記按過開始），再按重試才跑。
    let pressed = start(&h, c);
    assert!(matches!(pressed.job.status, Status::WaitingYou { .. }));
    let retried = send(&h, c, Event::Retry { run: 2 }, Actor::Web { seen: 5 }).unwrap();
    assert_eq!(retried.job.status, Status::Running { step: 0, run: 3 });
}

/// 一件工作存在資料檔裡的樣子，狀態換成 `status`。
fn state(status: Status) -> String {
    serde_json::to_string(&Job {
        status,
        facts: BTreeMap::new(),
        lists: BTreeMap::new(),
        entries: BTreeMap::new(),
        backs: BTreeMap::new(),
        feedback: Vec::new(),
        last_run: 1,
        lost: BTreeMap::new(),
        stalled: BTreeMap::new(),
        criteria: Default::default(),
        conflicts: BTreeMap::new(),
        looked: String::new(),
        wake: Default::default(),
        plan_held: false,
    })
    .unwrap()
}

#[test]
fn t5_the_file_refuses_mismatched_place_started_and_status() {
    let (db, writer) = setup("place-rules");
    writer.handle().open_job(walk_job("底", true)).unwrap();
    drop(writer);
    let conn = Connection::open(&db).unwrap();
    let running = || state(Status::Running { step: 0, run: 1 });
    let pending = || state(Status::Pending);
    // （不該出現的組合, 狀態, 去處, 按過開始）
    let bad: Vec<(&str, String, &str, bool)> = vec![
        ("放棄卻沒取消", pending(), "dropped", false),
        (
            "取消卻不是放棄",
            state(Status::Cancelled),
            "this_week",
            false,
        ),
        ("做完的去處、狀態還沒做完", pending(), "done", false),
        ("按過開始卻不在本週", pending(), "later", true),
        ("AI 在跑卻不在本週", running(), "later", false),
        ("AI 在跑卻沒按過開始", running(), "this_week", false),
        (
            "被停掉卻標了按過開始",
            state(Status::Halted { step: 0 }),
            "this_week",
            true,
        ),
        (
            "能往下走卻存著該走下一格",
            state(Status::Ready { step: 0 }),
            "this_week",
            true,
        ),
        (
            "讀不出來卻標放棄",
            r#"{"x":1}"#.to_string(),
            "dropped",
            false,
        ),
    ];
    let good: Vec<(&str, String, &str, bool)> = vec![
        ("還沒決定的等開始", pending(), "undecided", false),
        ("本週在跑", running(), "this_week", true),
        ("取消的是放棄", state(Status::Cancelled), "dropped", false),
        ("收工後的做完", state(Status::Done), "done", false),
        (
            "以後的被停掉",
            state(Status::Halted { step: 0 }),
            "later",
            false,
        ),
        (
            "以後的該走下一格",
            state(Status::Ready { step: 0 }),
            "later",
            false,
        ),
        (
            "讀不出來的在本週",
            r#"{"x":1}"#.to_string(),
            "this_week",
            false,
        ),
    ];
    let update = |s: &str, place: &str, started: bool| {
        conn.execute(
            "UPDATE jobs SET state = ?1, place = ?2, started = ?3, version = version + 1 WHERE id = 1",
            rusqlite::params![s, place, started],
        )
    };
    let insert = |s: &str, place: &str, started: bool| {
        conn.execute(
            "INSERT INTO jobs (version, project, title, fingerprint, state, place, place_since, \
             started, created_at, updated_at) \
             SELECT 1, project, '新增', fingerprint, ?1, ?2, 0, ?3, 0, 0 FROM jobs WHERE id = 1",
            rusqlite::params![s, place, started],
        )
    };
    for (name, s, place, started) in &bad {
        for (how, r) in [
            ("修改", update(s, place, *started)),
            ("新增", insert(s, place, *started)),
        ] {
            let err = r.expect_err(&format!("{name}：直接{how}沒被擋"));
            let code = err.sqlite_error().map(|e| e.extended_code);
            assert_eq!(
                code,
                Some(rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER),
                "{name}（{how}）：{err}"
            );
        }
        println!("{name} → 修改、新增都被擋");
    }
    for (name, s, place, started) in &good {
        update(s, place, *started).unwrap_or_else(|e| panic!("{name}：合法的修改被擋 {e}"));
        insert(s, place, *started).unwrap_or_else(|e| panic!("{name}：合法的新增被擋 {e}"));
    }
}

#[test]
fn t5_every_place_code_is_accepted_by_the_file() {
    let (db, writer) = setup("place-codes");
    writer.handle().open_job(walk_job("底", true)).unwrap();
    drop(writer);
    let conn = Connection::open(&db).unwrap();
    for p in Place::ALL {
        let status = match p {
            Place::Dropped => Status::Cancelled,
            Place::Done => Status::Done,
            _ => Status::Pending,
        };
        conn.execute(
            "UPDATE jobs SET state = ?1, place = ?2, version = version + 1 WHERE id = 1",
            rusqlite::params![state(status), p.as_str()],
        )
        .unwrap_or_else(|e| panic!("資料檔不收去處 {}：{e}", p.as_str()));
        let back = readable(Reader::open(&db).unwrap().job(1).unwrap().unwrap())
            .row
            .place;
        assert_eq!(back, p, "{} 讀回來不一樣", p.as_str());
    }
    let err = conn
        .execute(
            "UPDATE jobs SET state = ?1, place = 'someday', version = version + 1 WHERE id = 1",
            [state(Status::Pending)],
        )
        .unwrap_err();
    assert_eq!(
        err.sqlite_error().map(|e| e.extended_code),
        Some(rusqlite::ffi::SQLITE_CONSTRAINT_CHECK),
        "{err}"
    );
}

#[test]
fn t6_start_does_what_the_format_table_says() {
    let (db, writer) = setup("place-start");
    let h = writer.handle();

    // 從沒開始過 → 在做（t1）；停在等你 → 只記按過開始（t3、t4c）；被停掉 → 從那格重做（t2）；
    // 該走下一格 → 在做（t4b）。這裡補等子工作，跟做完、取消、不在本週、帶舊版本號。
    let kids = h.open_job(started_walk_job("等子工作", true)).unwrap();
    send(&h, kids, passed(1, Some(vec![child("子一")])), P).unwrap();
    send(&h, kids, Event::Approve { run: 2 }, Actor::Web { seen: 2 }).unwrap();
    to(&h, kids, Shelf::Paused);
    to(&h, kids, Shelf::ThisWeek);
    let pressed = start(&h, kids);
    assert_eq!(
        pressed.job.status,
        Status::WaitingChildren {
            step: 2,
            run: 3,
            open: false
        }
    );
    assert!(pressed.started);
    assert_eq!(notes_of(&db, kids).last(), Some(&Note::StartPressed));

    // 不在本週：不收。
    let later = h.open_job(walk_job("以後", true)).unwrap();
    to(&h, later, Shelf::Later);
    not_now(move_to(&h, later, Move::Start, P));

    // 帶舊版本號：畫面過期。版本號對得上才收。
    to(&h, later, Shelf::ThisWeek); // 第 3 版
    let stale = move_to(&h, later, Move::Start, Actor::Web { seen: 2 });
    assert!(
        matches!(
            stale,
            Err(StoreError::Stale {
                current: 3,
                seen: 2,
                ..
            })
        ),
        "{stale:?}"
    );
    move_to(&h, later, Move::Start, Actor::Web { seen: 3 }).unwrap();

    // 做完、取消的：開始與改去處都回「已經結束」。
    let done = h.open_job(started_walk_job("做完", false)).unwrap();
    send(&h, done, passed(1, Some(Vec::new())), P).unwrap();
    send(&h, done, Event::Approve { run: 2 }, Actor::Web { seen: 2 }).unwrap();
    send(&h, done, passed(3, None), P).unwrap();
    let cancelled = h.open_job(walk_job("取消", true)).unwrap();
    drop_job(&h, cancelled, "不做了", P).unwrap();
    for job in [done, cancelled] {
        for mv in [Move::Start, Move::To(Shelf::Later)] {
            let r = move_to(&h, job, mv.clone(), P);
            assert!(
                matches!(r, Err(StoreError::Refused(Refusal::Finished))),
                "{job} {mv:?}：{r:?}"
            );
        }
    }
}

#[test]
fn t7_a_job_opened_to_start_now_is_already_running() {
    let (db, writer) = setup("place-start-now");
    let h = writer.handle();
    let conn = Connection::open(&db).unwrap();
    let job = h.open_job(started_walk_job("明說要做", true)).unwrap();
    assert_eq!(
        row(&conn, job),
        ("running".into(), "this_week".into(), true, None, 1)
    );
    assert_eq!(
        effects_of(&conn, job),
        vec![Effect::Run {
            step: 0,
            run: 1,
            entry: 1
        }]
    );
    let history = Reader::open(&db).unwrap().history(job).unwrap();
    let got: Vec<(i64, &str, Note)> = history
        .iter()
        .map(|h| (h.version, h.actor.as_str(), h.note.clone()))
        .collect();
    assert_eq!(
        got,
        vec![
            (1, "program", Note::Opened),
            (1, "program", Note::Started),
            (
                1,
                "program",
                Note::Entered {
                    step: 0,
                    run: 1,
                    entry: 1
                }
            ),
        ]
    );
    let read = readable(Reader::open(&db).unwrap().job(job).unwrap().unwrap()).row;
    assert_eq!(
        (read.place, read.place_since, read.started),
        (Place::ThisWeek, tick(0), true)
    );
}

/// 第一格就是關卡。
const GATE_FIRST: &str = r#"title = "先核准"
name = "gate-first"
format = 1

[[step]]
id = "g"
kind = "gate"
title = "核准"

[[step]]
id = "a"
kind = "ai"
prompt = "p/a.md"
"#;

#[test]
fn t7_start_now_on_a_gate_first_table_records_when_waiting_began() {
    let (db, writer) = setup("place-start-now-gate");
    let h = writer.handle();
    let job = h
        .open_job(NewJob {
            snapshot: snapshot_of(GATE_FIRST, "做一件事"),
            given: BTreeMap::new(),
            ..started_walk_job("先核准", true)
        })
        .unwrap();
    let read = readable(Reader::open(&db).unwrap().job(job).unwrap().unwrap()).row;
    assert!(matches!(read.job.status, Status::WaitingYou { .. }));
    assert_eq!(
        read.waiting_since,
        Some(read.created_at),
        "開出來就停在等你：從何時開始等你是開工作的時間"
    );
}

/// 一格 AI、一個沒寫退回哪裡的關卡（退回就是取消）。
const GATE_CANCELS: &str = r#"title = "退回就取消"
name = "gate-cancels"
format = 1

[[step]]
id = "a"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "g"
kind = "gate"
title = "核准"
"#;

#[test]
fn t8_cancelled_jobs_are_dropped() {
    let (db, writer) = setup("place-dropped");
    let h = writer.handle();
    let conn = Connection::open(&db).unwrap();
    let direct = h.open_job(started_walk_job("放棄", true)).unwrap();
    let got = drop_job(&h, direct, "不做了", Actor::Cli { seen: 1 }).unwrap();
    assert_eq!((got.place, got.started), (Place::Dropped, false));

    let job = h
        .open_job(NewJob {
            snapshot: snapshot_of(GATE_CANCELS, "做一件事"),
            given: BTreeMap::new(),
            ..started_walk_job("退回取消", true)
        })
        .unwrap();
    send(&h, job, passed(1, None), P).unwrap();
    let got = send(
        &h,
        job,
        Event::Reject {
            run: 2,
            note: "不做了".into(),
        },
        Actor::Web { seen: 2 },
    )
    .unwrap();
    assert_eq!(got.job.status, Status::Cancelled);
    for id in [direct, job] {
        let (status, place, started, _, _) = row(&conn, id);
        assert_eq!(
            (status.as_str(), place.as_str(), started),
            ("cancelled", "dropped", false)
        );
    }
    let read = readable(Reader::open(&db).unwrap().job(job).unwrap().unwrap()).row;
    assert_eq!(read.place_since, tick(4), "去處的時間是取消那次寫入的時間");
    assert_eq!(
        (read.dropped_reason, read.merged_into),
        (None, None),
        "關卡退回取消的沒有放棄原因（退回時打的那句在歷史裡）"
    );
    // 被停掉的工作移回本週再開始，用的是 store_common 的小工具，這裡順便確認它走得通。
    let halted = h.open_job(started_walk_job("小工具", true)).unwrap();
    to(&h, halted, Shelf::Later);
    assert!(bring_in_and_start(&h, halted).started);
}

#[test]
fn t9_a_parent_out_of_this_week_neither_opens_nor_moves_on() {
    let (db, writer) = setup("place-children-out");
    let h = writer.handle();
    let (job, run, effect) = to_children(&h, &db, "大工作");
    to(&h, job, Shelf::Later);
    let before = dump(&db);
    let done = Event::ChildrenDone { run, cancelled: 0 };
    not_now(send(&h, job, done, P));
    let open = |h: &Handle| {
        h.open_children(OpenChildren {
            effect,
            parent: job,
            run,
            children: vec![new_child("子一")],
        })
    };
    assert_eq!(open(&h).unwrap(), Opened::NotNow);
    assert_eq!(dump(&db), before, "不在本週卻寫了東西");
    let conn = Connection::open(&db).unwrap();
    assert_eq!(row(&conn, job).0, "waiting_children", "狀態還是等子工作");

    // 拉回本週按開始：開得出來；子工作都結束了才收（這裡直接放棄那一件）。
    bring_in_and_start(&h, job);
    let Opened::Opened(kids) = open(&h).unwrap() else {
        panic!("拉回本週按開始後應該開得出來");
    };
    drop_job(&h, kids[0], "測試", P).unwrap();
    let got = send(&h, job, Event::ChildrenDone { run, cancelled: 1 }, P).unwrap();
    assert!(
        matches!(got.job.status, Status::WaitingYou { .. }),
        "有一件取消就停下等你：{:?}",
        got.job.status
    );
}
