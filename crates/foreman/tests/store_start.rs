//! 開始的條件在資料檔那層：程式（巡查）送的開始、「要等的被取消」只在條件到了時收，判斷跟寫入同一筆；
//! 人按〔開始〕、開工作就開始碰到還要等的，只記按過開始。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；巡查由測試扮演（直接送事）。時間用寫入與測試共用的假時鐘。
//! 1. 程式直接送開始：要等的沒做完、時間差一毫秒、不在本週、沒按過開始都被拒，什麼都沒寫；
//!    條件到了才收、開始走。拿掉 `store/apply.rs` 寫入前的驗證，這支會紅。
//! 2. 人送的開始、「要等的被取消」一律被拒（就算條件到了）。
//! 3. 按〔開始〕時還要等：只記按過開始，狀態不動；按第二次不收。
//! 4. 開工作就開始：要等的沒好只記按過開始、放本週；都好了照舊開出來就在跑。
//! 5. 要等的被取消：程式送「被取消 n 件」，件數對才收、停在第 0 格等你；件數不對、沒被取消的不收。
//!    停下後人核准就從第 0 格開始；放棄照常放得掉。
//! 6. 要等的那件整列不見了（外鍵擋著，只有繞過程式改資料檔才會）：算還沒做完，巡查的候選照列、
//!    程式送開始被拒，跟 `job show` 印的一致。
//!
//! 保護不到：巡查自己挑候選、每輪送（`engine_start.rs`）；指令印的句子（`cli_job.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{AI1, FakeClock};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, By, Move, NewJob, Opening, Shelf, StoreError};
use foreman_core::decide::{Event, Note, Refusal, Status, Why};
use foreman_core::place::Place;
use foreman_core::start::Waited;
use std::path::{Path, PathBuf};
use store_common::{
    NOW, bring_in_and_start, drop_job, dump, move_to, passed, readable, send, snapshot_of, temp_dir,
};

const P: Actor = Actor::Program;

fn setup(name: &str) -> (PathBuf, Writer, FakeClock) {
    let db = temp_dir(name).join("foreman.db");
    let clock = FakeClock::new(NOW);
    let writer = Writer::open(&db, clock.clock()).unwrap();
    (db, writer, clock)
}

/// 一格 AI 的工作；`after`、`not_before` 是開始前要等的。
fn job(title: &str, after: Vec<i64>, not_before: Option<i64>, opening: Opening) -> NewJob {
    NewJob {
        stream: None,
        project: "foreman".to_string(),
        title: title.to_string(),
        snapshot: snapshot_of(AI1, "做一件事"),
        given: Default::default(),
        after,
        not_before,
        moved_from: None,
        opening,
        by: By::Program,
        brief: Default::default(),
    }
}

/// 一件開出來就在跑的工作，交回「過」讓它做完。
fn done_job(h: &Handle, title: &str) -> i64 {
    let id = h
        .open_job(job(title, vec![], None, Opening::StartNow))
        .unwrap();
    send(h, id, passed(1, None), P).unwrap();
    id
}

fn status(db: &Path, id: i64) -> Status {
    readable(Reader::open(db).unwrap().job(id).unwrap().unwrap())
        .row
        .job
        .status
}

fn notes(db: &Path, id: i64) -> Vec<Note> {
    Reader::open(db)
        .unwrap()
        .history(id)
        .unwrap()
        .into_iter()
        .map(|h| h.note)
        .collect()
}

fn not_now(r: Result<foreman::store::Applied, StoreError>, why: &str) {
    match r {
        Err(StoreError::Refused(Refusal::NotNow)) => {}
        other => panic!("{why}：應該回「現在不收」，拿到 {other:?}"),
    }
}

#[test]
fn t1_program_start_only_when_the_gate_opens() {
    let (db, writer, clock) = setup("start-program");
    let h = writer.handle();
    let first = h
        .open_job(job("先做", vec![], None, Opening::StartNow))
        .unwrap();
    let at = NOW + 3_600_000;
    let later = h
        .open_job(job("後做", vec![first], Some(at), Opening::Undecided))
        .unwrap();

    // 不在本週、沒按過開始：條件不到，不收。
    let before = dump(&db);
    not_now(send(&h, later, Event::Start, P), "不在本週");
    assert_eq!(dump(&db), before, "被拒時什麼都沒寫");

    bring_in_and_start(&h, later);
    assert_eq!(
        status(&db, later),
        Status::Pending,
        "要等的還沒好，按開始只記按過"
    );

    // 要等的還沒做完：不收，什麼都沒寫。
    let before = dump(&db);
    not_now(send(&h, later, Event::Start, P), "要等的還沒做完");
    assert_eq!(dump(&db), before, "被拒時什麼都沒寫");

    // 要等的做完了，時間差一毫秒：不收。
    send(&h, first, passed(1, None), P).unwrap();
    assert_eq!(status(&db, first), Status::Done);
    clock.set(at - 1);
    let before = dump(&db);
    not_now(send(&h, later, Event::Start, P), "時間差一毫秒");
    assert_eq!(dump(&db), before, "被拒時什麼都沒寫");

    // 時間到了：收下、開始走（一格 AI，停在在跑）。
    clock.set(at);
    send(&h, later, Event::Start, P).unwrap();
    assert_eq!(status(&db, later), Status::Running { step: 0, run: 1 });
    // 已經開始了，再送不收。
    not_now(send(&h, later, Event::Start, P), "已經開始了");
    println!("工作 {later}：要等的做完、時間到才收下開始，之前三次送開始都被拒、資料檔沒動");
}

#[test]
fn t2_people_cannot_send_start_or_after_cancelled() {
    let (db, writer, _clock) = setup("start-people");
    let h = writer.handle();
    // 條件到了的：沒要等任何東西，在本週、按過開始之前。
    let free = h
        .open_job(job("沒要等", vec![], None, Opening::Undecided))
        .unwrap();
    let free_seen = move_to(&h, free, Move::To(Shelf::ThisWeek), P)
        .unwrap()
        .version;
    // 要等的被取消、按過開始的。
    let other = h
        .open_job(job("被等的", vec![], None, Opening::Undecided))
        .unwrap();
    let waiting = h
        .open_job(job("在等", vec![other], None, Opening::Undecided))
        .unwrap();
    bring_in_and_start(&h, waiting);
    drop_job(&h, other, "不做了", P).unwrap();
    let seen = readable(Reader::open(&db).unwrap().job(waiting).unwrap().unwrap())
        .row
        .version;
    let before = dump(&db);
    for actor in [Actor::Cli { seen }, Actor::Web { seen }] {
        not_now(send(&h, waiting, Event::Start, actor), "人送開始");
        not_now(
            send(&h, waiting, Event::AfterCancelled { count: 1 }, actor),
            "人送要等的被取消",
        );
    }
    for actor in [
        Actor::Cli { seen: free_seen },
        Actor::Web { seen: free_seen },
    ] {
        not_now(send(&h, free, Event::Start, actor), "人送開始（沒要等的）");
    }
    assert_eq!(dump(&db), before, "被拒時什麼都沒寫");
}

#[test]
fn t3_start_button_only_records_the_press_while_waiting() {
    let (db, writer, _clock) = setup("start-press");
    let h = writer.handle();
    let first = h
        .open_job(job("先做", vec![], None, Opening::Undecided))
        .unwrap();
    let later = h
        .open_job(job("後做", vec![first], None, Opening::Undecided))
        .unwrap();
    move_to(&h, later, Move::To(Shelf::ThisWeek), P).unwrap();
    let applied = move_to(&h, later, Move::Start, Actor::Cli { seen: 2 }).unwrap();
    assert_eq!(applied.job.status, Status::Pending, "狀態不動");
    assert_eq!((applied.place, applied.started), (Place::ThisWeek, true));
    assert_eq!(applied.version, 3, "只記按過開始也加一版");
    assert_eq!(notes(&db, later).last(), Some(&Note::StartPressed));
    assert!(!notes(&db, later).contains(&Note::Started), "還沒真的開始");
    not_now(
        move_to(&h, later, Move::Start, Actor::Cli { seen: 3 }),
        "按第二次",
    );
}

#[test]
fn t4_start_now_waits_like_the_button() {
    let (db, writer, _clock) = setup("start-now");
    let h = writer.handle();
    let first = h
        .open_job(job("先做", vec![], None, Opening::Undecided))
        .unwrap();
    let waiting = h
        .open_job(job("要等", vec![first], None, Opening::StartNow))
        .unwrap();
    let r = readable(Reader::open(&db).unwrap().job(waiting).unwrap().unwrap()).row;
    assert_eq!(r.job.status, Status::Pending, "要等的沒好，不開始");
    assert_eq!((r.place, r.started), (Place::ThisWeek, true));
    assert_eq!(notes(&db, waiting), vec![Note::Opened, Note::StartPressed]);

    let later = h
        .open_job(job("時間沒到", vec![], Some(NOW + 1), Opening::StartNow))
        .unwrap();
    assert_eq!(status(&db, later), Status::Pending, "時間差一毫秒，不開始");

    let done = done_job(&h, "做完的");
    let go = h
        .open_job(job("都好了", vec![done], Some(NOW), Opening::StartNow))
        .unwrap();
    assert_eq!(
        status(&db, go),
        Status::Running { step: 0, run: 1 },
        "要等的做完、時間剛好到，開出來就在跑"
    );

    // 要等的編號不存在：什麼都沒開。
    let before = dump(&db);
    let r = h.open_job(job("等不存在的", vec![99], None, Opening::StartNow));
    assert_eq!(r, Err(StoreError::NoSuchJob(99)));
    assert_eq!(dump(&db), before, "開不成時什麼都沒寫");
}

#[test]
fn t5_after_cancelled_stops_and_approve_starts_now() {
    let (db, writer, _clock) = setup("start-cancelled");
    let h = writer.handle();
    let a = h
        .open_job(job("會被放棄", vec![], None, Opening::Undecided))
        .unwrap();
    let b = h
        .open_job(job("還沒好", vec![], None, Opening::Undecided))
        .unwrap();
    let c = h
        .open_job(job(
            "等兩件",
            vec![a, b],
            Some(NOW + 3_600_000),
            Opening::Undecided,
        ))
        .unwrap();
    bring_in_and_start(&h, c);

    // 還沒有被取消的：不收。
    not_now(
        send(&h, c, Event::AfterCancelled { count: 1 }, P),
        "沒被取消",
    );
    drop_job(&h, a, "不做了", P).unwrap();
    // 件數不對：不收，什麼都沒寫。
    let before = dump(&db);
    not_now(
        send(&h, c, Event::AfterCancelled { count: 2 }, P),
        "件數不對",
    );
    // 被取消時開始也不收（要先停下等你）。
    not_now(send(&h, c, Event::Start, P), "有被取消的");
    assert_eq!(dump(&db), before, "被拒時什麼都沒寫");

    let applied = send(&h, c, Event::AfterCancelled { count: 1 }, P).unwrap();
    let run = applied.job.status.run().unwrap();
    assert_eq!(
        applied.job.status,
        Status::WaitingYou {
            step: 0,
            run,
            why: Why::AfterCancelled {
                count: 1,
                was: None
            }
        }
    );
    // 核准：就算 b 還沒做完、時間還沒到，也從第 0 格開始走。
    let seen = applied.version;
    let approved = send(&h, c, Event::Approve { run }, Actor::Cli { seen }).unwrap();
    assert_eq!(
        approved.job.status,
        Status::Running {
            step: 0,
            run: run + 1
        }
    );

    // 另一件停下後放棄照常放得掉。
    let d = h
        .open_job(job("也等它", vec![a], None, Opening::Undecided))
        .unwrap();
    bring_in_and_start(&h, d);
    let stopped = send(&h, d, Event::AfterCancelled { count: 1 }, P).unwrap();
    let dropped = drop_job(
        &h,
        d,
        "前提變了",
        Actor::Cli {
            seen: stopped.version,
        },
    )
    .unwrap();
    assert_eq!(dropped.job.status, Status::Cancelled);
}

#[test]
fn t6_a_missing_wait_counts_as_not_done() {
    let (db, writer, _clock) = setup("start-missing-wait");
    let h = writer.handle();
    let a = h
        .open_job(job("會被刪掉", vec![], None, Opening::Undecided))
        .unwrap();
    let b = h
        .open_job(job("等它", vec![a], None, Opening::Undecided))
        .unwrap();
    bring_in_and_start(&h, b);

    // 繞過程式：關掉外鍵、整列刪掉要等的那件。
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    conn.execute("DELETE FROM jobs WHERE id = ?1", [a]).unwrap();
    drop(conn);

    let candidates = Reader::open(&db).unwrap().start_candidates().unwrap();
    let mine: Vec<_> = candidates.iter().filter(|c| c.job == b).collect();
    assert_eq!(mine.len(), 1, "按過開始、在等的那件照列");
    assert_eq!(mine[0].waits, vec![Waited::NotYet], "不見的那件算還沒做完");

    let before = dump(&db);
    not_now(send(&h, b, Event::Start, P), "要等的不見了");
    assert_eq!(dump(&db), before, "被拒時什麼都沒寫");
    assert_eq!(status(&db, b), Status::Pending);
}
