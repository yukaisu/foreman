//! 一件事發生時的寫入：照凍結的表算、連走到要等外面、比對版本號、狀態歷史要做的事一次寫進去。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；工人與你都由測試扮演（直接送事）。
//! 第一支走一件直線的工作從開到做完，逐次寫入比版本號、時間、通知、歷史與要做的事；
//! 第二支一張表跑一個迴圈，每一種被拒絕的事都要什麼都沒寫、沒發通知，跑完寫入的執行緒還活著；
//! 第三支直接對資料檔下「不加版本號就改工作那一列」的指令，資料檔自己要擋。
//! 保護不到：多支程式同時寫（鎖檔擋在更前面，見 `store_lock.rs`）；把人按的事標成程式送進來
//! （那樣不比版本號，靠呼叫的那一邊）；要做的事有沒有人領（之後的線）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, Changed, JobId, NewJob, Opening, StoreError};
use foreman_core::decide::{Effect, Event, Note, Refusal, Skip, Status, Why};
use foreman_core::table::Value;
use rusqlite::Connection;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::Instant;
use store_common::{
    WALK, needs_fact_job, passed, readable, send, snapshot_of, started_walk_job, temp_dir, tick,
    ticking_clock,
};

const P: Actor = Actor::Program;

/// 這次寫入剛好發了一則通知，而且是這件工作的這個版本號。
fn one_notice(rx: &Receiver<Changed>, job: JobId, version: i64) {
    assert_eq!(rx.try_recv().ok(), Some(Changed { job, version }));
    assert!(rx.try_recv().is_err(), "一次寫入發了不只一則通知");
}

/// 工作那一列的（版本號, 更新時間, 從何時開始等你, 狀態查詢欄）。
fn row(conn: &Connection, job: JobId) -> (i64, i64, Option<i64>, String) {
    conn.query_row(
        "SELECT version, updated_at, waiting_since, status FROM jobs WHERE id = ?1",
        [job],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .unwrap()
}

fn ready_rows(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT count(*) FROM jobs WHERE status = 'ready'",
        [],
        |r| r.get(0),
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

#[test]
fn a_straight_job_runs_to_done_with_every_step_in_history() {
    let dir = temp_dir("apply-straight");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    let rx = h.subscribe().unwrap();
    let conn = Connection::open(&db).unwrap();

    // 時鐘第 0 次；明說要做，開出來就在跑（外面不能送開始）。
    let job = h.open_job(started_walk_job("直線", false)).unwrap();
    one_notice(&rx, job, 1);
    assert_eq!(row(&conn, job), (1, tick(0), None, "running".to_string()));

    // （送什麼、誰送、寫完的狀態、寫完的從何時開始等你）；第 k 次寫入的時間是 tick(k)。
    let steps: Vec<(Event, Actor, &str, Option<i64>)> = vec![
        (passed(1, Some(Vec::new())), P, "waiting_you", Some(tick(1))),
        (
            Event::Approve { run: 2 },
            Actor::Web { seen: 2 },
            "running",
            None,
        ),
        (passed(3, None), P, "done", None),
    ];
    let started = Instant::now();
    for (k, (event, actor, status, waiting)) in steps.into_iter().enumerate() {
        let k = i64::try_from(k).unwrap() + 1;
        let applied = send(&h, job, event, actor).unwrap();
        assert_eq!(applied.version, k + 1, "一次寫入版本號要剛好加一");
        one_notice(&rx, job, k + 1);
        let want = (k + 1, tick(k), waiting, status.to_string());
        assert_eq!(row(&conn, job), want, "第 {k} 次寫入後工作那一列不對");
        assert_eq!(
            ready_rows(&conn),
            0,
            "能往下走的工作，存下來的狀態不該是「該走下一格」"
        );
    }
    let took = started.elapsed();

    let history = Reader::open(&db).unwrap().history(job).unwrap();
    let want: Vec<(i64, &str, Note)> = vec![
        (1, "program", Note::Started),
        (
            1,
            "program",
            Note::Entered {
                step: 0,
                run: 1,
                entry: 1,
            },
        ),
        (2, "program", Note::Passed { step: 0, run: 1 }),
        (
            2,
            "program",
            Note::Stopped {
                step: 1,
                run: 2,
                why: Why::Gate,
            },
        ),
        (3, "web", Note::Approved { step: 1 }),
        (
            3,
            "web",
            Note::Skipped {
                step: 2,
                why: Skip::NoChildren,
            },
        ),
        (
            3,
            "web",
            Note::Skipped {
                step: 3,
                why: Skip::CondFalse {
                    fact: "ui".to_string(),
                },
            },
        ),
        (
            3,
            "web",
            Note::Entered {
                step: 4,
                run: 3,
                entry: 1,
            },
        ),
        (4, "program", Note::Passed { step: 4, run: 3 }),
        (4, "program", Note::Finished),
    ];
    let got: Vec<(i64, &str, Note)> = history
        .iter()
        .map(|h| (h.version, h.actor.as_str(), h.note.clone()))
        .collect();
    assert_eq!(got, want);
    for (i, h) in history.iter().enumerate() {
        assert_eq!(h.seq, i64::try_from(i).unwrap() + 1, "第幾筆要從 1 起連續");
        assert_eq!(h.at, tick(h.version - 1), "歷史的時間要是那次寫入的時間");
    }
    assert_eq!(
        effects_of(&conn, job),
        vec![
            Effect::Run {
                step: 0,
                run: 1,
                entry: 1
            },
            Effect::Run {
                step: 4,
                run: 3,
                entry: 1
            },
        ],
        "每叫一次 AI 要做的事各一筆"
    );

    // 另一件由指令取消：歷史記 cli，在跑的那個要叫停。
    let other = h.open_job(started_walk_job("指令取消", true)).unwrap();
    let applied = send(&h, other, Event::Cancel, Actor::Cli { seen: 1 }).unwrap();
    assert_eq!(
        (applied.version, applied.job.status),
        (2, Status::Cancelled)
    );
    let last = Reader::open(&db).unwrap().history(other).unwrap();
    let last = last.last().unwrap();
    assert_eq!((last.actor.as_str(), &last.note), ("cli", &Note::Cancelled));
    assert_eq!(
        effects_of(&conn, other).last(),
        Some(&Effect::Stop { step: 0, run: 1 })
    );

    println!("工作 {job}：版本號 1 → 4，狀態 done");
    println!("第幾筆 版本 誰      種類     內容");
    for h in &history {
        // 內容印資料檔裡存的那串（欄位照宣告的順序）；種類另外取出來。
        let text = serde_json::to_string(&h.note).unwrap();
        let note = serde_json::to_value(&h.note).unwrap();
        println!(
            "{:>4}  {:>4}  {:<7} {:<8} {text}",
            h.seq,
            h.version,
            h.actor,
            note["kind"].as_str().unwrap()
        );
    }
    println!("{} 次寫入共 {:.1} 毫秒", 3, took.as_secs_f64() * 1000.0);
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

/// 被拒絕的一種：名字、把工作擺到那個狀態（可以送事、可以用自己的連線改檔）並回要送的那件事、該拿到哪一種錯。
struct Case {
    name: &'static str,
    setup: fn(&Handle, &Path) -> (JobId, Event, Actor),
    want: fn(&StoreError) -> bool,
}

/// 開一件明說要做的 `WALK` 工作：停在第 0 格在跑，執行編號 1，版本號 1。
fn running(h: &Handle) -> JobId {
    h.open_job(started_walk_job("在跑", true)).unwrap()
}

/// 再回報「過」（空清單）：停在第 1 格關卡，執行編號 2，版本號 2。
fn at_gate(h: &Handle) -> JobId {
    let job = running(h);
    send(h, job, passed(1, Some(Vec::new())), P).unwrap();
    job
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "人帶舊版本號、照表會收（停在關卡時取消）",
            setup: |h, _| (at_gate(h), Event::Cancel, Actor::Web { seen: 1 }),
            want: |e| {
                matches!(
                    e,
                    StoreError::Stale {
                        current: 2,
                        seen: 1,
                        ..
                    }
                )
            },
        },
        Case {
            name: "人帶舊版本號、照表不收（核准一個已經過了的關卡）",
            setup: |h, _| {
                let job = at_gate(h);
                send(h, job, Event::Approve { run: 2 }, Actor::Web { seen: 2 }).unwrap();
                (job, Event::Approve { run: 2 }, Actor::Web { seen: 2 })
            },
            want: |e| {
                matches!(
                    e,
                    StoreError::Stale {
                        current: 3,
                        seen: 2,
                        ..
                    }
                )
            },
        },
        Case {
            name: "先回報後取消（取消帶的是回報前的版本號）",
            setup: |h, _| {
                let job = running(h);
                send(h, job, passed(1, Some(Vec::new())), P).unwrap();
                (job, Event::Cancel, Actor::Web { seen: 1 })
            },
            want: |e| {
                matches!(
                    e,
                    StoreError::Stale {
                        current: 2,
                        seen: 1,
                        ..
                    }
                )
            },
        },
        Case {
            name: "先取消後回報",
            setup: |h, _| {
                let job = running(h);
                send(h, job, Event::Cancel, Actor::Cli { seen: 1 }).unwrap();
                (job, passed(1, Some(Vec::new())), P)
            },
            want: |e| matches!(e, StoreError::Refused(Refusal::Finished)),
        },
        Case {
            name: "關卡沒掛著時核准",
            setup: |h, _| {
                (
                    running(h),
                    Event::Approve { run: 1 },
                    Actor::Web { seen: 1 },
                )
            },
            want: |e| matches!(e, StoreError::Refused(Refusal::NotNow)),
        },
        Case {
            name: "執行編號過期的回報",
            setup: |h, _| (at_gate(h), passed(1, Some(Vec::new())), P),
            want: |e| {
                matches!(
                    e,
                    StoreError::Refused(Refusal::StaleRun { current: 2, got: 1 })
                )
            },
        },
        Case {
            name: "補的資料不是缺的那個",
            setup: |h, _| {
                let new = NewJob {
                    opening: Opening::StartNow,
                    ..needs_fact_job("缺資料")
                };
                let job = h.open_job(new).unwrap();
                let give = Event::GiveFact {
                    run: 1,
                    fact: "flag".to_string(),
                    value: Value::Bool(true),
                };
                (job, give, Actor::Web { seen: 1 })
            },
            want: |e| matches!(e, StoreError::Refused(Refusal::WrongFact { .. })),
        },
        Case {
            name: "工作不存在",
            setup: |_, _| (999, Event::Cancel, Actor::Web { seen: 1 }),
            want: |e| matches!(e, StoreError::NoSuchJob(999)),
        },
        Case {
            // 取消也送不進去：取消一樣要先讀回步驟表。之後做出不讀表的取消時，這列跟著改。
            name: "凍結的步驟表被弄壞",
            setup: |h, db| {
                let new = NewJob {
                    snapshot: snapshot_of(WALK, "只給這件用的提示詞"),
                    ..started_walk_job("表會壞", true)
                };
                let job = h.open_job(new).unwrap();
                let conn = Connection::open(db).unwrap();
                let changed = conn
                    .execute(
                        "UPDATE snapshots SET body = x'00' WHERE fingerprint = \
                         (SELECT fingerprint FROM jobs WHERE id = ?1)",
                        [job],
                    )
                    .unwrap();
                assert_eq!(changed, 1);
                (job, Event::Cancel, Actor::Web { seen: 1 })
            },
            want: |e| matches!(e, StoreError::BadSnapshot(_)),
        },
        Case {
            name: "存的狀態被弄壞",
            setup: |h, db| {
                let job = running(h);
                let conn = Connection::open(db).unwrap();
                conn.execute(
                    "UPDATE jobs SET state = '{\"x\":1}', version = version + 1 WHERE id = ?1",
                    [job],
                )
                .unwrap();
                (job, Event::Cancel, P)
            },
            want: |e| matches!(e, StoreError::BadState { .. }),
        },
    ]
}

#[test]
fn refused_events_write_nothing_and_notify_nobody() {
    let dir = temp_dir("apply-refused");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    let rx = h.subscribe().unwrap();
    let healthy = running(&h);
    let mut jobs = std::collections::BTreeMap::new();
    for case in cases() {
        let (job, event, actor) = (case.setup)(&h, &db);
        jobs.insert(case.name, job);
        while rx.try_recv().is_ok() {}
        let before = dump(&db);
        let err = send(&h, job, event, actor).unwrap_err();
        assert!((case.want)(&err), "{}：拿到的是 {err:?}", case.name);
        assert_eq!(dump(&db), before, "{}：被拒絕卻寫了東西", case.name);
        assert!(rx.try_recv().is_err(), "{}：被拒絕卻發了通知", case.name);
        println!("{}：{err}", case.name);
    }
    // 先回報後取消：先到的回報留著，工作停在關卡。
    let reader = Reader::open(&db).unwrap();
    let kept = readable(
        reader
            .job(jobs["先回報後取消（取消帶的是回報前的版本號）"])
            .unwrap()
            .unwrap(),
    )
    .row;
    assert!(
        matches!(
            kept.job.status,
            Status::WaitingYou {
                step: 1,
                why: Why::Gate,
                ..
            }
        ),
        "{:?}",
        kept.job.status
    );
    // 先取消後回報：工作是取消。
    let kept = readable(reader.job(jobs["先取消後回報"]).unwrap().unwrap()).row;
    assert_eq!(kept.job.status, Status::Cancelled);
    // 寫入的執行緒沒倒：送一件正常的事給別件工作照常成功。
    let ok = send(&h, healthy, Event::Cancel, Actor::Web { seen: 1 }).unwrap();
    assert_eq!(ok.version, 2);
}

#[test]
fn the_file_refuses_a_job_write_that_skips_the_version() {
    let dir = temp_dir("apply-trigger");
    let db = dir.join("foreman.db");
    {
        let writer = Writer::open(&db, ticking_clock()).unwrap();
        writer
            .handle()
            .open_job(started_walk_job("一件", true))
            .unwrap();
    }
    let conn = Connection::open(&db).unwrap();
    for sql in [
        "UPDATE jobs SET title = '改名' WHERE id = 1",
        "UPDATE jobs SET title = '改名', version = version + 2 WHERE id = 1",
    ] {
        let err = conn.execute(sql, []).unwrap_err();
        let code = err.sqlite_error().map(|e| e.extended_code);
        assert_eq!(
            code,
            Some(rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER),
            "{sql}：{err}"
        );
        println!("{sql} → 被擋：{err}");
    }
    let changed = conn
        .execute(
            "UPDATE jobs SET title = '改名', version = version + 1 WHERE id = 1",
            [],
        )
        .unwrap();
    assert_eq!(changed, 1, "加一的對照組要成功");
}

#[test]
fn a_broken_file_is_not_reported_as_a_stale_screen() {
    // 版本號對不上、而且讀資料檔本身出錯：照實回資料庫的錯，不說成畫面過期（重新整理也沒用）。
    let dir = temp_dir("apply-db-error");
    let db = dir.join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    let h = writer.handle();
    let job = running(&h);
    let conn = Connection::open(&db).unwrap();
    // 先關外鍵（jobs 指著 snapshots），才刪得掉。
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    conn.execute("DROP TABLE snapshots", []).unwrap();
    for seen in [0, 1] {
        let err = send(&h, job, Event::Cancel, Actor::Web { seen }).unwrap_err();
        assert!(
            matches!(err, StoreError::Db(_)),
            "帶第 {seen} 版：拿到的是 {err:?}"
        );
    }
}
