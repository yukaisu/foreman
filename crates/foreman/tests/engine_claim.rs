//! 巡一輪：把還沒做完的要做的事一筆筆領出來，交給該做的人。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；AI 那一塊由測試的假 hand 扮演，外界是流水帳檔。
//! 1. 只有程式格子的工作巡幾輪走到做完，每筆標做完，流水帳每把鑰匙一行。
//! 2. 放棄（取消）之後舊的叫程式那筆不做、直接標做完；叫停照樣交出去。
//! 3. hand 回「還不行」就留著下一輪再交，回「做完了」才標做完；沒有 hand 時 AI 那筆一直留著。
//! 4. 讀不回來的工作（狀態壞了、凍結的表不見了）每一輪都跳過、不改它，其他工作照走。
//! 5. 還沒有程式的動作讓工作停下等你，原因寫動作名：名單上現在沒有只有名字的動作，表走不到，直接叫 `program::run` 守。
//! 6. 鑰匙：(a) 被退回後再進同一格，流水帳多一行新鑰匙；(b) 外面做了、資料檔還沒記，
//!    接著沒做完再試（換了執行編號、同一次進來），流水帳不多一行。鑰匙少了第幾次 → (a) 紅；
//!    改用執行編號 → (b) 紅。
//! 7. 重送結果不會變的錯「放著」：只記一次錯，之後每輪跳過、不標做完。
//! 8. 開子工作那筆：大工作不在本週時留著不領；大工作放棄之後比過執行編號就標做完。
//! 9. 一輪處理要做的事有時間上限：交工人每次要 0.2 秒、上限 0.3 秒，每輪交 1～2 件（機器忙時第一件就可能超過）、其餘留到下一輪，照編號接著交；上限很大時一輪交完。
//! 10. 叫停也一樣受上限管：每輪叫停 1～2 件，其餘留到下一輪接著叫停。
//! 11. 輪流起頭：前 3 件一直起不來時，第 4 件照樣在幾輪內交出去，前 3 件被交的次數平均。
//!
//! 保護不到：在每種交界砍掉重開（`engine_crash.rs`）；開子工作那筆真的去開子工作（`engine_children.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{
    AI1, NO_CODE1, PROG_GATE, PROG2, ScriptHand, at, key_counts, log_keys, log_path, open_effects,
    say, settle, started, status, tables_dir,
};
use foreman::engine::outside::{AppendLog, Outside};
use foreman::engine::{Dispatch, Engine, NoHand};
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{Actor, JobId, Move, Shelf};
use foreman_core::decide::{Event, Status};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::time::Duration;
use store_common::{
    child, drop_job, move_to, passed, send, started_walk_job, temp_dir, ticking_clock,
};

const P: Actor = Actor::Program;

fn setup(name: &str) -> (PathBuf, Writer) {
    let db = temp_dir(name).join("foreman.db");
    let writer = Writer::open(&db, ticking_clock()).unwrap();
    (db, writer)
}

fn engine(db: &Path, h: &Handle, hand: ScriptHand) -> Engine<Handle, ScriptHand, AppendLog> {
    // 一輪處理要做的事不設上限：這支測的是領要做的事的各種規則（第 9～11 列自己另設上限）、不是一輪上限；上限與輪流起頭由 engine_claim 第 9～11 列專門測。
    // 設了上限的話機器忙時一輪做不完、留到下一輪，「巡固定幾輪就要全部到位」的列會偶爾紅（2026-12-15 switch_forty 實測）。
    Engine::new(
        h.clone(),
        Reader::open(db).unwrap(),
        hand,
        AppendLog::new(log_path(db)),
        tables_dir(db),
    )
    .with_claim_budget(Duration::MAX)
}

fn version(db: &Path, job: JobId) -> i64 {
    Connection::open(db)
        .unwrap()
        .query_row("SELECT version FROM jobs WHERE id = ?1", [job], |r| {
            r.get(0)
        })
        .unwrap()
}

#[test]
fn program_only_job_walks_to_done() {
    let (db, writer) = setup("claim-program");
    let h = writer.handle();
    let job = h.open_job(started(PROG2, "只有程式")).unwrap();
    println!("改前：工作 1 {:?}", status(&db, job));
    println!("要做的事：{:?}", open_effects(&db));

    let mut e = engine(&db, &h, ScriptHand::default());
    let rounds = settle(&mut e, &db, &[job], 0);

    assert_eq!(status(&db, job), Status::Done);
    assert_eq!(rounds, 2, "巡一輪做一格");
    assert!(open_effects(&db).is_empty(), "每筆都標了做完");
    assert_eq!(log_keys(&db), vec!["1:a:1", "1:b:1"], "每把鑰匙一行");
    println!("改後：工作 1 {:?}，巡了 {rounds} 輪", status(&db, job));
    println!("流水帳：{:?}", log_keys(&db));
}

#[test]
fn cancelled_job_skips_old_run_but_passes_stop() {
    let (db, writer) = setup("claim-cancel");
    let h = writer.handle();
    let job = h.open_job(started(PROG2, "取消")).unwrap();
    drop_job(&h, job, "不做了", P).unwrap();

    let mut e = engine(&db, &h, ScriptHand::default());
    let report = e.tick(at(0)).unwrap();
    say(0, &report);

    assert_eq!(report.stale, 1, "舊的叫程式那筆不做");
    assert_eq!(report.done, 1, "叫停交出去了");
    assert!(log_keys(&db).is_empty(), "外面沒被碰");
    assert_eq!(e.hand().stops, vec![(job, 1)]);
    assert!(open_effects(&db).is_empty());
}

#[test]
fn hand_not_yet_keeps_the_effect_until_done() {
    let (db, writer) = setup("claim-not-yet");
    let h = writer.handle();
    let job = h.open_job(started(AI1, "AI")).unwrap();
    let hand = ScriptHand {
        answers: [Dispatch::NotYet].into(),
        ..ScriptHand::default()
    };
    let mut e = engine(&db, &h, hand);

    let first = e.tick(at(0)).unwrap();
    assert_eq!((first.done, first.not_yet), (0, 1));
    assert_eq!(open_effects(&db).len(), 1, "還不行就留著");
    let second = e.tick(at(1)).unwrap();
    assert_eq!((second.done, second.not_yet), (1, 0));
    assert!(open_effects(&db).is_empty(), "做完了才標");
    assert_eq!(e.hand().starts, vec![(job, 0, 1, 1), (job, 0, 1, 1)]);
    assert_eq!(e.hand().ticks, 2, "每一輪最後叫一次 hand.tick");
}

#[test]
fn without_hand_the_ai_effect_stays() {
    let (db, writer) = setup("claim-no-hand");
    let h = writer.handle();
    h.open_job(started(AI1, "AI")).unwrap();
    let mut e = Engine::new(
        h.clone(),
        Reader::open(&db).unwrap(),
        NoHand,
        AppendLog::new(log_path(&db)),
        tables_dir(&db),
    );
    for round in 0..3 {
        assert_eq!(e.tick(at(round)).unwrap().not_yet, 1);
    }
    assert_eq!(open_effects(&db).len(), 1);
}

#[test]
fn unreadable_jobs_are_skipped_and_left_alone() {
    let (db, writer) = setup("claim-unreadable");
    let h = writer.handle();
    let broken_state = h.open_job(started(PROG2, "狀態壞了")).unwrap();
    // 凍結的表照指紋只存一列，同一份會連累別件，所以這件用另一份表。
    let lost_table = h.open_job(started(NO_CODE1, "表不見了")).unwrap();
    let fine = h.open_job(started(PROG2, "好好的")).unwrap();
    let conn = Connection::open(&db).unwrap();
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    conn.pragma_update(None, "ignore_check_constraints", "ON")
        .unwrap();
    conn.execute(
        r#"UPDATE jobs SET state = '{"x":1}', version = version + 1 WHERE id = ?1"#,
        [broken_state],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM snapshots WHERE fingerprint = (SELECT fingerprint FROM jobs WHERE id = ?1)",
        [lost_table],
    )
    .unwrap();
    let before = (version(&db, broken_state), version(&db, lost_table));

    let mut e = engine(&db, &h, ScriptHand::default());
    for round in 0..3 {
        let report = e.tick(at(round)).unwrap();
        say(round, &report);
        assert_eq!(report.unreadable, vec![broken_state, lost_table]);
    }

    assert_eq!(status(&db, fine), Status::Done, "其他工作照走");
    assert_eq!(
        (version(&db, broken_state), version(&db, lost_table)),
        before,
        "讀不回來的沒被改"
    );
    assert_eq!(log_keys(&db), vec!["3:a:1", "3:b:1"]);
}

/// 第 5 條：沒有程式的動作回「沒做完」、原因寫動作名，流水帳不多一行。
#[test]
fn action_without_code_is_broken_with_its_name() {
    let dir = store_common::temp_dir("claim-no-code");
    let mut log = AppendLog::new(dir.join("ledger.log"));
    let turn = foreman::engine::program::Turn {
        job: 1,
        id: "m",
        run: 3,
        entry: 1,
        script: None,
        sets: &[],
        gave: &[],
        own: "",
    };
    let done = foreman::engine::program::run(&mut log, "no-such-action", &turn).unwrap();
    match done.event {
        Event::Broken { run, reason } => {
            assert_eq!(run, 3);
            assert!(reason.contains("no-such-action"), "原因寫動作名：{reason}");
        }
        other => panic!("該是沒做完，拿到 {other:?}"),
    }
    assert!(!dir.join("ledger.log").exists(), "沒做任何對外的事");
}

/// (a) 被退回後再進同一格是第 2 次進來，換新鑰匙、該再做一次。鑰匙少了第幾次，這裡只會有一行。
#[test]
fn going_back_into_a_step_is_a_new_key() {
    let (db, writer) = setup("claim-key-back");
    let h = writer.handle();
    let job = h.open_job(started(PROG_GATE, "退回")).unwrap();
    let mut e = engine(&db, &h, ScriptHand::default());
    settle(&mut e, &db, &[job], 0);
    let run = match status(&db, job) {
        Status::WaitingYou { run, .. } => run,
        other => panic!("應該停在關卡，拿到 {other:?}"),
    };
    send(
        &h,
        job,
        Event::Reject {
            run,
            note: "再做一次".to_string(),
        },
        P,
    )
    .unwrap();
    settle(&mut e, &db, &[job], 10);

    assert_eq!(log_keys(&db), vec!["1:p:1", "1:p:2"]);
}

/// (b) 外面做了、資料檔還沒記，接著沒做完、按再試：執行編號換了、還是同一次進來，同一把鑰匙查得到。
/// 鑰匙改用執行編號，這裡會多一行。
#[test]
fn retry_after_outside_done_keeps_the_key() {
    let (db, writer) = setup("claim-key-retry");
    let h = writer.handle();
    let job = h.open_job(started(PROG2, "再試")).unwrap();
    // 外面已經做了第 0 格（被砍在寫流水帳之後、送結果之前）。
    AppendLog::new(log_path(&db)).record("1:a:1").unwrap();
    send(
        &h,
        job,
        Event::Broken {
            run: 1,
            reason: "做到一半".to_string(),
        },
        P,
    )
    .unwrap();
    let run = match status(&db, job) {
        Status::WaitingYou { run, .. } => run,
        other => panic!("應該停下等你，拿到 {other:?}"),
    };
    send(&h, job, Event::Retry { run }, P).unwrap();
    assert!(
        matches!(status(&db, job), Status::Running { step: 0, run: r } if r != 1),
        "再試換了執行編號"
    );

    let mut e = engine(&db, &h, ScriptHand::default());
    let first = e.tick(at(0)).unwrap();
    say(0, &first);
    assert_eq!(first.stale, 1, "舊編號那筆不做");
    settle(&mut e, &db, &[job], 1);

    assert_eq!(status(&db, job), Status::Done);
    let counts = key_counts(&db);
    assert_eq!(
        counts.get("1:a:1"),
        Some(&1),
        "同一次進來不再做：{counts:?}"
    );
    assert_eq!(log_keys(&db), vec!["1:a:1", "1:b:1"]);
}

/// 重送結果不會變的錯「放著」：只記一次錯，之後每輪跳過、不標做完（留給人看）。
/// 拿掉放著那一步，第二輪會再送一次、再記一次錯。
#[test]
fn unchangeable_errors_are_parked_once() {
    let (db, writer) = setup("claim-park");
    let h = writer.handle();
    // 指到沒有的工作（只有繞過程式刪資料才會）。
    let conn = Connection::open(&db).unwrap();
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    conn.execute(
        r#"INSERT INTO effects (job_id, effect, created_at) VALUES (99, '{"kind":"run","step":0,"run":1,"entry":1}', 0)"#,
        [],
    )
    .unwrap();
    let mut e = engine(&db, &h, ScriptHand::default());

    let first = e.tick(at(0)).unwrap();
    say(0, &first);
    assert_eq!((first.parked, first.errors.len()), (1, 1));
    for round in 1..3 {
        let r = e.tick(at(round)).unwrap();
        assert_eq!((r.parked, r.errors.len()), (1, 0), "第 {round} 輪不再送");
    }
    assert_eq!(open_effects(&db).len(), 1, "放著的不標做完");
}

/// 開子工作那筆這一關不領，但工作已經放棄的，照樣比過執行編號就標做完，不會永遠留著。
#[test]
fn open_children_of_a_dropped_job_is_cleared() {
    let (db, writer) = setup("claim-children-dropped");
    let h = writer.handle();
    let job = h.open_job(started_walk_job("大工作", true)).unwrap();
    send(&h, job, passed(1, Some(vec![child("子")])), P).unwrap();
    let run = match status(&db, job) {
        Status::WaitingYou { run, .. } => run,
        other => panic!("應該停在關卡，拿到 {other:?}"),
    };
    send(&h, job, Event::Approve { run }, P).unwrap();
    assert!(
        matches!(status(&db, job), Status::WaitingChildren { .. }),
        "走到開子工作那格"
    );
    move_to(&h, job, Move::To(Shelf::Later), P).unwrap();
    let mut e = engine(&db, &h, ScriptHand::default());
    assert_eq!(e.tick(at(0)).unwrap().not_yet, 1, "大工作不在本週時留著");

    drop_job(&h, job, "不做了", P).unwrap();
    let r = e.tick(at(1)).unwrap();
    say(1, &r);
    assert_eq!(r.not_yet, 0);
    assert!(open_effects(&db).is_empty(), "放棄後開子工作那筆標做完");
}

/// 開 `n` 件只有一格 AI 的工作。
fn open_ai(h: &Handle, n: usize) -> Vec<JobId> {
    (0..n)
        .map(|i| h.open_job(started(AI1, &format!("AI {i}"))).unwrap())
        .collect()
}

/// 交過工人的工作（照交的先後，不重複算同一件的第二次）。
fn started_jobs(hand: &ScriptHand) -> Vec<JobId> {
    hand.starts.iter().map(|s| s.0).collect()
}

/// 巡到 `jobs` 每件都交過（`seen` 從 hand 拿交過的那幾件）為止，每輪查：至少做一筆、不是一輪做完
/// （`delay` 0.2 秒、上限 0.3 秒時一輪最多 2 筆）、`deferred` 是還沒做的筆數、照編號接著做不跳過也不重複。
/// 不斷言每輪剛好幾筆：機器忙時第一筆可能就超過上限，那輪只做一筆。回巡了幾輪。
fn claim_in_slices(
    e: &mut Engine<Handle, ScriptHand, AppendLog>,
    jobs: &[JobId],
    from: i64,
    seen: impl Fn(&ScriptHand) -> Vec<JobId>,
) -> i64 {
    let mut round = from;
    while seen(e.hand()).len() < jobs.len() {
        assert!(
            round - from < 10,
            "巡了 10 輪還沒做完：{:?}",
            seen(e.hand())
        );
        let before = seen(e.hand()).len();
        let report = e.tick(at(round)).unwrap();
        let now = seen(e.hand()).len();
        let did = now - before;
        assert!((1..=2).contains(&did), "第 {round} 輪做了 {did} 筆");
        assert_eq!(report.done as usize, did);
        assert_eq!(
            report.deferred as usize,
            jobs.len() - now,
            "第 {round} 輪留到下一輪的筆數"
        );
        assert_eq!(seen(e.hand()), jobs[..now].to_vec(), "沒照編號接著做");
        round += 1;
    }
    round - from
}

#[test]
fn row_09_claiming_stops_at_the_time_budget_and_resumes_next_round() {
    let (db, writer) = setup("claim-budget-start");
    let h = writer.handle();
    let jobs = open_ai(&h, 5);
    let hand = ScriptHand::default();
    hand.delay.set(Duration::from_millis(200));
    let mut e = engine(&db, &h, hand).with_claim_budget(Duration::from_millis(300));
    let rounds = claim_in_slices(&mut e, &jobs, 0, started_jobs);
    assert!(
        rounds >= 3,
        "5 件每件 0.2 秒、上限 0.3 秒，至少要 3 輪，只巡了 {rounds} 輪"
    );
    assert!(open_effects(&db).is_empty());

    // 上限很大時一輪交完。
    let (db, writer) = setup("claim-budget-start-big");
    let h = writer.handle();
    let jobs = open_ai(&h, 5);
    let hand = ScriptHand::default();
    hand.delay.set(Duration::from_millis(200));
    let mut e = engine(&db, &h, hand).with_claim_budget(Duration::from_secs(60));
    let only = e.tick(at(0)).unwrap();
    assert_eq!((only.done, only.deferred), (5, 0));
    assert_eq!(started_jobs(e.hand()), jobs);
}

#[test]
fn row_10_stops_are_also_cut_at_the_time_budget() {
    let (db, writer) = setup("claim-budget-stop");
    let h = writer.handle();
    let jobs = open_ai(&h, 5);
    let hand = ScriptHand::default();
    let delay = hand.delay.clone();
    let mut e = engine(&db, &h, hand).with_claim_budget(Duration::from_secs(60));
    assert_eq!(e.tick(at(0)).unwrap().done, 5, "先把 5 件都交出去");
    for job in &jobs {
        drop_job(&h, *job, "不做了", P).unwrap();
    }
    delay.set(Duration::from_millis(200));
    e.set_claim_budget(Duration::from_millis(300));
    let stopped = |hand: &ScriptHand| hand.stops.iter().map(|s| s.0).collect::<Vec<JobId>>();
    let rounds = claim_in_slices(&mut e, &jobs, 1, stopped);
    assert!(rounds >= 3, "叫停也要分輪做，只巡了 {rounds} 輪");
    assert!(open_effects(&db).is_empty());
}

#[test]
fn row_11_items_that_never_go_through_do_not_block_the_rest() {
    let (db, writer) = setup("claim-budget-rotate");
    let h = writer.handle();
    let jobs = open_ai(&h, 4);
    let hand = ScriptHand {
        never: jobs[..3].iter().copied().collect(),
        ..ScriptHand::default()
    };
    hand.delay.set(Duration::from_millis(200));
    let mut e = engine(&db, &h, hand).with_claim_budget(Duration::from_millis(300));

    // 每輪至少交 1 件，輪流的話第 4 件最晚第 4 輪輪到；不輪流的話一直卡在前 3 件。
    let mut round = 0;
    while !started_jobs(e.hand()).contains(&jobs[3]) {
        assert!(round < 4, "第 4 件 4 輪內沒輪到：{:?}", e.hand().starts);
        e.tick(at(round)).unwrap();
        round += 1;
    }
    for r in 0..5 {
        e.tick(at(round + r)).unwrap();
    }
    let counts: Vec<usize> = jobs[..3]
        .iter()
        .map(|j| started_jobs(e.hand()).iter().filter(|s| *s == j).count())
        .collect();
    let (lo, hi) = (counts.iter().min().unwrap(), counts.iter().max().unwrap());
    assert!(
        hi - lo <= 1,
        "一直起不來的那幾件被交的次數不平均：{counts:?}"
    );
}
