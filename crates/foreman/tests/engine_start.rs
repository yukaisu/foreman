//! 巡查讓按過開始的工作等到了才開始、要等的被取消就停下，格子做太久判成沒做完。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒；寫入與巡查讀同一個假時鐘（`FakeClock`），才寫得出
//! 「差一毫秒」。AI 那一塊是記下交了什麼的假 hand，外界是流水帳檔。
//! 1. 要等工作 1：工作 1 沒做完，巡十輪都不開始；做完後下一輪開始走。
//! 2. 最早時間：差一毫秒那輪不動，剛好到那輪開始。
//! 3. 要等的被放棄：下一輪停在第 0 格等你；人核准就從第 0 格走（還有別件沒做完、時間沒到也一樣）；
//!    另一件停下後放得掉。
//! 4. 時限（AI 格子）：從交給工人那一刻算，差一毫秒不判、滿了判沒做完並記一筆叫停，下一輪叫停交給 hand。
//! 5. AI 格子沒寫時限：有人看的（一般的表）走到 600 分鐘都不判；沒人看的（紅隊表）用預設的 120 分鐘，差一毫秒不判、
//!    滿了判沒做完並叫停；寫了時限的沒交給工人（沒有 hand）不判。統籌工作起來看沒寫時限也是 120，直接問 `ai_limit`。
//! 6. 巡查隔了 30 秒以上才回來（含重開巡查）：那一輪不判，起點算到回來那一刻，再滿時限才判。
//! 7. 時限（程式格子）：對外動作一直出錯、跨輪還在跑的，從開始做那一刻算，滿了判沒做完。
//! 8. 按過開始的工作被手改到開始不了（執行編號用完）：送開始被拒，記一次錯，之後幾輪不再送也不再記。
//!    逾時那條路一樣：做太久要判沒做完、但編號用完發不出叫停的新編號，記一次錯、之後不再送。
//! 9. 電腦擠的時候時限停住：一直擠最多多給一倍、只擠一段就多給那一段、開始前擠的不算、巡查停過就重算；
//!    AI 格子與背景做的程式格子一樣。擠不擠由測試給，真的怎麼量在 `load.rs`。
//!
//! 保護不到：資料檔那層的再驗（`store_start.rs`）；指令印的句子（`cli_job.rs`）；工人真的卡住（第 2 關）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{
    AI1, AI1_LIMIT, Crash, DyingOutside, FakeClock, NO_CODE1, PROG1_LIMIT, ScriptHand, log_path,
    open_effects, started, status, tables_dir,
};
use foreman::engine::outside::{AppendLog, Outside};
use foreman::engine::{DEFAULT_UNWATCHED_MIN, Engine, Hand, NoHand, Report, Store, ai_limit};
use foreman::load::Load;
use foreman::store::read::Reader;
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Act, Actor, Applied, By, EffectId, JobId, Millis, MoveAct, NewJob, OpenChildren, Opened,
    Opening, Read, StoreError,
};
use foreman::store::{UpgradeDone, UpgradeWrite};
use foreman_core::decide::{Event, Status, Why};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use store_common::{NOW, bring_in_and_start, drop_job, passed, send, snapshot_of, temp_dir};

const P: Actor = Actor::Program;
const MIN: Millis = 60_000;

fn setup(name: &str) -> (PathBuf, Writer, FakeClock) {
    let db = temp_dir(name).join("foreman.db");
    let clock = FakeClock::new(NOW);
    let writer = Writer::open(&db, clock.clock()).unwrap();
    (db, writer, clock)
}

fn engine<H: Hand>(db: &Path, h: &Handle, hand: H) -> Engine<Handle, H, AppendLog> {
    Engine::new(
        h.clone(),
        Reader::open(db).unwrap(),
        hand,
        AppendLog::new(log_path(db)),
        tables_dir(db),
    )
}

/// 把時鐘撥到 `at` 再巡一輪：寫入與巡查看到同一個時間。
fn tick_at<H: Hand, O: Outside>(
    e: &mut Engine<Handle, H, O>,
    clock: &FakeClock,
    at: Millis,
) -> Report {
    clock.set(at);
    e.tick(at).unwrap()
}

/// 一格 AI、還沒決定哪週做的工作；`after`、`not_before` 是開始前要等的。
fn waiting(title: &str, after: Vec<JobId>, not_before: Option<Millis>) -> NewJob {
    NewJob {
        stream: None,
        project: "foreman".to_string(),
        title: title.to_string(),
        snapshot: snapshot_of(AI1, "做一件事"),
        given: Default::default(),
        after,
        not_before,
        moved_from: None,
        by: By::Program,
        opening: Opening::Undecided,
        brief: Default::default(),
    }
}

fn timed_out_status(run: u64) -> Status {
    timed_out_after(1, run)
}

fn timed_out_after(minutes: u32, run: u64) -> Status {
    Status::WaitingYou {
        step: 0,
        run,
        why: Why::Broken {
            reason: format!("做超過時限 {minutes} 分鐘"),
            doubt: None,
        },
    }
}

#[test]
fn starts_the_round_after_the_job_it_waits_for_is_done() {
    let (db, writer, clock) = setup("start-after");
    let h = writer.handle();
    let first = h.open_job(started(AI1, "先做")).unwrap();
    let later = h.open_job(waiting("後做", vec![first], None)).unwrap();
    bring_in_and_start(&h, later);
    let mut e = engine(&db, &h, ScriptHand::default());

    let t0 = NOW + 1_000;
    for i in 0..10 {
        let r = tick_at(&mut e, &clock, t0 + i * 1_000);
        assert!(r.started.is_empty(), "第 {i} 輪：工作 1 還沒做完就開始了");
        assert_eq!(status(&db, later), Status::Pending, "第 {i} 輪");
    }
    println!("改前：工作 {first} 還沒做完，巡十輪工作 {later} 都停在還沒開始");

    send(&h, first, passed(1, None), P).unwrap();
    let r = tick_at(&mut e, &clock, t0 + 10_000);
    assert_eq!(r.started, vec![later], "工作 1 做完的下一輪就開始");
    assert_eq!(status(&db, later), Status::Running { step: 0, run: 1 });
    println!("改後：工作 {first} 做完的下一輪，工作 {later} 開始走");
}

#[test]
fn not_before_one_millisecond_short_does_not_start() {
    let (db, writer, clock) = setup("start-not-before");
    let h = writer.handle();
    let at = NOW + 2 * 3_600_000;
    let job = h.open_job(waiting("排兩小時後", vec![], Some(at))).unwrap();
    bring_in_and_start(&h, job);
    let mut e = engine(&db, &h, ScriptHand::default());

    let r = tick_at(&mut e, &clock, at - 1);
    assert!(r.started.is_empty(), "差一毫秒就開始了");
    assert_eq!(status(&db, job), Status::Pending);

    let r = tick_at(&mut e, &clock, at);
    assert_eq!(r.started, vec![job], "時間剛好到那輪就開始");
    assert_eq!(status(&db, job), Status::Running { step: 0, run: 1 });
}

#[test]
fn cancelled_wait_holds_then_approve_starts_from_the_first_step() {
    let (db, writer, clock) = setup("start-cancelled");
    let h = writer.handle();
    let a = h.open_job(waiting("會被放棄", vec![], None)).unwrap();
    let b = h.open_job(waiting("還沒好", vec![], None)).unwrap();
    let c = h
        .open_job(waiting("等兩件", vec![a, b], Some(NOW + 3_600_000)))
        .unwrap();
    let d = h.open_job(waiting("也等它", vec![a], None)).unwrap();
    bring_in_and_start(&h, c);
    bring_in_and_start(&h, d);
    let mut e = engine(&db, &h, ScriptHand::default());

    let t0 = NOW + 1_000;
    let r = tick_at(&mut e, &clock, t0);
    assert!(r.held.is_empty() && r.started.is_empty(), "還沒有被取消的");

    drop_job(&h, a, "不做了", P).unwrap();
    let r = tick_at(&mut e, &clock, t0 + 1_000);
    assert_eq!(r.held, vec![c, d], "被放棄的下一輪，等它的兩件都停下");
    assert!(r.started.is_empty());
    let run = match status(&db, c) {
        Status::WaitingYou {
            step: 0,
            run,
            why:
                Why::AfterCancelled {
                    count: 1,
                    was: None,
                },
        } => run,
        other => panic!("工作 {c} 應該停在第 0 格等你、原因是 1 件被取消，拿到 {other:?}"),
    };
    println!("改前：工作 {c}、{d} 停在第 0 格等你（要等的工作有 1 件被取消）");

    // 人核准：b 還沒做完、時間也還沒到，照樣從第 0 格開始。
    let seen = Reader::open(&db)
        .unwrap()
        .job(c)
        .unwrap()
        .map(store_common::readable)
        .unwrap()
        .row
        .version;
    send(&h, c, Event::Approve { run }, Actor::Cli { seen }).unwrap();
    assert_eq!(
        status(&db, c),
        Status::Running {
            step: 0,
            run: run + 1
        }
    );
    // 之後的巡查不會再讓它停下或再開始一次。
    let r = tick_at(&mut e, &clock, t0 + 2_000);
    assert!(r.held.is_empty() && r.started.is_empty());

    // 另一件停下後放棄照常放得掉。
    drop_job(&h, d, "前提變了", P).unwrap();
    assert_eq!(status(&db, d), Status::Cancelled);
    println!("改後：工作 {c} 核准後從第 0 格走，工作 {d} 放棄掉了");
}

#[test]
fn ai_step_over_its_limit_is_broken_and_stopped() {
    let (db, writer, clock) = setup("timeout-ai");
    let t0 = NOW + 1_000;
    clock.set(t0);
    let h = writer.handle();
    let job = h.open_job(started(AI1_LIMIT, "有時限")).unwrap();
    let mut e = engine(&db, &h, ScriptHand::default());

    // 第一輪交給工人（hand 回做完 = 工人真的起了），時限從這一刻算。
    let r = tick_at(&mut e, &clock, t0);
    assert_eq!(r.done, 1, "交給工人那筆標了做完");
    for at in [t0 + 20_000, t0 + 40_000, t0 + MIN - 1] {
        let r = tick_at(&mut e, &clock, at);
        assert!(r.timed_out.is_empty(), "{} 毫秒就判逾時", at - t0);
        assert_eq!(status(&db, job), Status::Running { step: 0, run: 1 });
    }
    println!("改前：交給工人 59.999 秒，還在跑");

    let r = tick_at(&mut e, &clock, t0 + MIN);
    assert_eq!(r.timed_out, vec![(job, 1)], "滿 1 分鐘那輪判沒做完");
    assert_eq!(status(&db, job), timed_out_status(2));
    assert!(
        open_effects(&db).iter().any(|s| s.contains("Stop")),
        "記了一筆叫停：{:?}",
        open_effects(&db)
    );

    // 下一輪把叫停交給 hand。
    tick_at(&mut e, &clock, t0 + MIN + 1_000);
    assert_eq!(e.hand().stops, vec![(job, 1)], "叫停交給了工人");
    println!("改後：滿 1 分鐘停下等你（沒做完：做超過時限 1 分鐘），叫停交給了工人");
}

#[test]
fn a_watched_ai_step_without_a_limit_is_never_timed_out() {
    let (db, writer, clock) = setup("timeout-none");
    let t0 = NOW + 1_000;
    clock.set(t0);
    let h = writer.handle();
    let free = h.open_job(started(AI1, "沒寫時限")).unwrap();
    let mut e = engine(&db, &h, ScriptHand::default());
    // 每 20 秒走一輪：隔 30 秒以上會被當成巡查停過、重新算。
    let end = 600 * MIN;
    for at in (0..=end / 20_000).map(|i| i * 20_000) {
        let r = tick_at(&mut e, &clock, t0 + at);
        assert!(
            r.timed_out.is_empty(),
            "有人看的格子交出去 {at} 毫秒就判逾時"
        );
    }
    assert_eq!(status(&db, free), Status::Running { step: 0, run: 1 });
    assert!(e.hand().stops.is_empty(), "沒有叫停");
    println!("改後：有人看的 AI 格子沒寫時限，做 600 分鐘還在跑（改由另一個 AI 每 90 分鐘看一次）");

    // 寫了時限的沒有 hand：AI 那筆一直沒交出去，排隊的時間不算。
    let (db, writer, clock) = setup("timeout-queued");
    clock.set(t0);
    let h = writer.handle();
    let queued = h.open_job(started(AI1_LIMIT, "沒交出去")).unwrap();
    let mut e = engine(&db, &h, NoHand);
    for i in 0..=6 {
        let r = tick_at(&mut e, &clock, t0 + i * 20_000);
        assert!(r.timed_out.is_empty(), "還沒交給工人就判了");
    }
    assert_eq!(status(&db, queued), Status::Running { step: 0, run: 1 });
}

#[test]
fn an_unwatched_ai_step_without_a_limit_stops_at_120_minutes() {
    let (db, writer, clock) = setup("timeout-redteam");
    let t0 = NOW + 1_000;
    clock.set(t0);
    let h = writer.handle();
    let redteam = AI1.replace("format = 1\n", "format = 6\nredteam = true\n");
    let job = h.open_job(started(&redteam, "紅隊沒寫時限")).unwrap();
    let mut e = engine(&db, &h, ScriptHand::default());
    assert_eq!(
        DEFAULT_UNWATCHED_MIN, 120,
        "改預設值要連 README 與步驟表範例一起改"
    );
    let limit = 120 * MIN;
    for at in (0..limit / 20_000).map(|i| i * 20_000).chain([limit - 1]) {
        let r = tick_at(&mut e, &clock, t0 + at);
        assert!(r.timed_out.is_empty(), "交出去 {at} 毫秒就判逾時");
    }
    assert_eq!(status(&db, job), Status::Running { step: 0, run: 1 });
    let r = tick_at(&mut e, &clock, t0 + limit);
    assert_eq!(r.timed_out, vec![(job, 1)], "滿 120 分鐘那輪判沒做完");
    assert_eq!(status(&db, job), timed_out_after(120, 2));
    tick_at(&mut e, &clock, t0 + limit + 1_000);
    assert_eq!(e.hand().stops, vec![(job, 1)], "叫停交給了工人");
    println!("改後：紅隊表的 AI 格子沒寫時限，照舊滿 120 分鐘停下");
}

/// 時限怎麼算只有 `ai_limit` 一處（巡查與派工單的題目都叫它）：有人看的沒寫是空的，沒人看的沒寫是 120，寫了照寫的。
#[test]
fn the_limit_is_left_out_only_where_someone_watches() {
    let table = |text: &str| foreman_core::table::parse(text).unwrap();
    assert_eq!(ai_limit(&table(AI1), 0), None, "有人看的沒寫");
    assert_eq!(ai_limit(&table(AI1_LIMIT), 0), Some(1), "寫了照寫的");
    let redteam = AI1.replace("format = 1\n", "format = 6\nredteam = true\n");
    assert_eq!(ai_limit(&table(&redteam), 0), Some(120), "紅隊表沒寫");
    let lead = "title = \"統籌\"\nname = \"lead\"\nformat = 15\n\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\nprompt = \"wake.md\"\n";
    assert_eq!(ai_limit(&table(lead), 0), Some(120), "統籌工作起來看沒寫");
    let lead30 = format!("{lead}timeout_min = 30\n");
    assert_eq!(ai_limit(&table(&lead30), 0), Some(30), "統籌工作起來看寫了");
    assert_eq!(ai_limit(&table(PROG1_LIMIT), 0), None, "程式格子不歸這裡管");
}

#[test]
fn a_gap_of_more_than_30_seconds_restarts_the_clock() {
    let (db, writer, clock) = setup("timeout-gap");
    let t0 = NOW + 1_000;
    clock.set(t0);
    let h = writer.handle();
    let job = h.open_job(started(AI1_LIMIT, "巡查停過")).unwrap();
    let mut e = engine(&db, &h, ScriptHand::default());
    tick_at(&mut e, &clock, t0);
    tick_at(&mut e, &clock, t0 + 20_000);
    tick_at(&mut e, &clock, t0 + 40_000);

    // 隔 31 秒才回來：從交出去算已經 71 秒，但這一輪不判，起點算到回來那一刻。
    let back = t0 + 71_000;
    let r = tick_at(&mut e, &clock, back);
    assert!(r.timed_out.is_empty(), "停過回來那一輪就判了");
    for at in [back + 20_000, back + 40_000, back + MIN - 1] {
        let r = tick_at(&mut e, &clock, at);
        assert!(r.timed_out.is_empty(), "回來後 {} 毫秒就判了", at - back);
    }
    let r = tick_at(&mut e, &clock, back + MIN);
    assert_eq!(r.timed_out, vec![(job, 1)], "從回來那刻滿 1 分鐘才判");
    println!("隔 31 秒回來：起點改算回來那一刻，再滿 1 分鐘才判");

    // 重開巡查同理：第一輪從重開那刻算。
    let (db, writer, clock) = setup("timeout-restart");
    clock.set(t0);
    let h = writer.handle();
    let job = h.open_job(started(AI1_LIMIT, "重開")).unwrap();
    let mut e = engine(&db, &h, ScriptHand::default());
    tick_at(&mut e, &clock, t0);
    tick_at(&mut e, &clock, t0 + 20_000);
    drop(e);

    let again = t0 + 70_000;
    let mut e = engine(&db, &h, ScriptHand::default());
    let r = tick_at(&mut e, &clock, again);
    assert!(
        r.timed_out.is_empty(),
        "重開第一輪就判了（從交出去算已經 70 秒）"
    );
    for at in [again + 20_000, again + 40_000, again + MIN - 1] {
        let r = tick_at(&mut e, &clock, at);
        assert!(r.timed_out.is_empty(), "重開後 {} 毫秒就判了", at - again);
    }
    let r = tick_at(&mut e, &clock, again + MIN);
    assert_eq!(r.timed_out, vec![(job, 1)], "從重開那刻滿 1 分鐘才判");
    println!("重開巡查：從重開那一刻算，滿 1 分鐘才判");
}

#[test]
fn program_step_failing_across_rounds_times_out() {
    let (db, writer, clock) = setup("timeout-program");
    let t0 = NOW + 1_000;
    clock.set(t0);
    let h = writer.handle();
    let job = h.open_job(started(PROG1_LIMIT, "對外一直出錯")).unwrap();
    let crash = Crash::armed(None);
    crash.borrow_mut().dead = true;
    let outside = DyingOutside {
        inner: AppendLog::new(log_path(&db)),
        crash,
    };
    let mut e = Engine::new(
        h,
        Reader::open(&db).unwrap(),
        ScriptHand::default(),
        outside,
        tables_dir(&db),
    );

    for at in [t0, t0 + 20_000, t0 + 40_000, t0 + MIN - 1] {
        let r = tick_at(&mut e, &clock, at);
        assert!(!r.errors.is_empty(), "對外動作應該每輪都出錯");
        assert!(r.timed_out.is_empty(), "{} 毫秒就判了", at - t0);
        assert_eq!(status(&db, job), Status::Running { step: 0, run: 1 });
    }
    let r = tick_at(&mut e, &clock, t0 + MIN);
    assert_eq!(r.timed_out, vec![(job, 1)], "從開始做滿 1 分鐘判沒做完");
    assert_eq!(status(&db, job), timed_out_status(2));
    println!("程式格子對外一直出錯 1 分鐘：停下等你（做超過時限 1 分鐘）");
}

/// 時限 `limit` 分鐘的一格交出去，每 10 秒巡一輪；`crowded(第幾毫秒)` 說那一輪看到電腦擠不擠，`gap` 那一刻起巡查停 31 秒。
/// 回交出去後第幾毫秒停下、原因。開工作之前先擠著巡 1 分鐘：那段不能算進來。
fn stops_at(
    table: &str,
    limit: u32,
    gap: Option<Millis>,
    crowded: fn(Millis) -> bool,
) -> (Millis, String) {
    let (db, writer, clock) = setup("timeout-crowded");
    let h = writer.handle();
    let t0 = NOW + 2 * MIN;
    let seen = clock.clone();
    let mut e = engine(&db, &h, ScriptHand::default()).with_crowd(move || {
        let at = seen.now() - t0;
        if at <= 0 || crowded(at) {
            Load::Crowded("等處理器 90%".to_string())
        } else {
            Load::Free
        }
    });
    for i in 0..6 {
        tick_at(&mut e, &clock, t0 - MIN + i * 10_000);
    }
    let table = table.replace("LIMIT", &format!("timeout_min = {limit}"));
    let job = h.open_job(started(&table, "擠")).unwrap();
    let mut at = 0;
    while at <= 10 * MIN {
        let r = tick_at(&mut e, &clock, t0 + at);
        if !r.timed_out.is_empty() {
            return match status(&db, job) {
                Status::WaitingYou {
                    why: Why::Broken { reason, .. },
                    ..
                } => (at, reason),
                other => panic!("{other:?}"),
            };
        }
        at += if gap == Some(at) { 31_000 } else { 10_000 };
    }
    panic!("10 分鐘還沒停");
}

/// 拿掉「不算」那行，前兩種會早停；拿掉上限，一直擠的停不下來；拿掉重算時的 `forget_all`，停過 31 秒那種會晚停。
#[test]
fn crowded_time_is_not_counted_up_to_twice_the_limit() {
    let ai = AI1_LIMIT.replace("timeout_min = 1", "LIMIT");
    let program = format!("{NO_CODE1}LIMIT\n");
    for table in [ai, program] {
        let stops = |limit, gap, crowded| stops_at(&table, limit, gap, crowded);
        let said = |at: Millis, text: &str| (at, text.to_string());
        assert_eq!(
            stops(1, None, |_| true),
            said(2 * MIN, "做超過時限 1 分鐘（電腦忙，已經多給 1 分鐘）"),
            "一直擠"
        );
        assert_eq!(
            stops(2, None, |at| at <= MIN),
            said(3 * MIN, "做超過時限 2 分鐘（電腦忙的 1 分鐘沒算進去）"),
            "前 1 分鐘擠"
        );
        assert_eq!(
            stops(1, None, |at| at <= 20_000),
            said(MIN + 20_000, "做超過時限 1 分鐘"),
            "擠不到 1 分鐘：照樣不算，原因不提"
        );
        assert_eq!(
            stops(1, None, |_| false),
            said(MIN, "做超過時限 1 分鐘"),
            "不擠"
        );
        // 前 40 秒擠，再停 31 秒：回來那一刻（71 秒）重算，之後都不擠，再滿 1 分鐘就停。
        // 回來那一輪看到擠：停著的 31 秒也不能算。
        assert_eq!(
            stops(1, Some(40_000), |at| at <= 71_000),
            said(71_000 + MIN, "做超過時限 1 分鐘"),
            "擠到一半巡查停過"
        );
    }
}

/// 換了一種才寫進報告；量不到當成不擠、照原本的時限停。
#[test]
fn a_change_of_crowd_is_reported_once_and_unknown_is_not_crowded() {
    let (db, writer, clock) = setup("crowd-report");
    let h = writer.handle();
    let job = h.open_job(started(AI1_LIMIT, "量不到")).unwrap();
    let (crowded, unknown) = (
        |n: u32| Load::Crowded(format!("等處理器 {n}%")),
        Load::Unknown("沒有檔".to_string()),
    );
    let now = Arc::new(Mutex::new(Load::Free));
    let look = Arc::clone(&now);
    let mut e =
        engine(&db, &h, ScriptHand::default()).with_crowd(move || look.lock().unwrap().clone());
    let t0 = NOW + 1_000;
    let steps = [
        (Load::Free, false),
        (crowded(50), true),
        (crowded(60), false),
        (unknown.clone(), true),
        (Load::Free, true),
        (unknown, true),
    ];
    for (i, (load, told)) in (0..).zip(steps) {
        *now.lock().unwrap() = load.clone();
        let r = tick_at(&mut e, &clock, t0 + i);
        assert_eq!(r.crowd, told.then_some(load), "第 {i} 輪");
    }
    for at in [20_000, 40_000, MIN - 1] {
        assert!(tick_at(&mut e, &clock, t0 + at).timed_out.is_empty());
    }
    // 上面擠了 2 毫秒，那 2 毫秒不算。
    let r = tick_at(&mut e, &clock, t0 + MIN + 2);
    assert_eq!(r.timed_out, vec![(job, 1)], "量不到時照原本的時限停");
}

/// 數送了幾次 `apply` 的資料檔寫入。
#[derive(Clone)]
struct Counting {
    inner: Handle,
    applies: Rc<Cell<u32>>,
}

impl Store for Counting {
    fn apply(&self, act: Act) -> Result<Applied, foreman::store::StoreError> {
        self.applies.set(self.applies.get() + 1);
        self.inner.apply(act)
    }
    fn mark_done(&self, effect: EffectId) -> Result<(), StoreError> {
        self.inner.mark_done(effect)
    }
    fn open_children(&self, req: OpenChildren) -> Result<Opened, StoreError> {
        self.inner.open_children(req)
    }
    fn move_job(&self, act: MoveAct) -> Result<Applied, StoreError> {
        self.inner.move_job(act)
    }
    fn upgrade(&self, _: UpgradeWrite) -> Result<UpgradeDone, StoreError> {
        Err(StoreError::Db("這支測試不走改版工作".to_string()))
    }
    fn flush(&self) -> Result<(), StoreError> {
        self.inner.flush()
    }
    fn flush_soon(&self) {
        self.inner.flush_soon();
    }
    fn held(&self, w: foreman::store::HeldWrite) -> Result<foreman::store::HeldDone, StoreError> {
        self.inner.held(w)
    }
    fn question(
        &self,
        w: foreman::store::QuestionWrite,
    ) -> Result<foreman::store::QuestionDone, StoreError> {
        self.inner.question(w)
    }
    fn wait(
        &self,
        w: foreman::store::WaitWrite,
    ) -> Result<foreman::store::WaitDone, foreman::store::StoreError> {
        self.inner.wait(w)
    }
    fn open_ask(
        &self,
        job: JobId,
        table: foreman_core::snapshot::Snapshot,
    ) -> Result<Option<JobId>, StoreError> {
        self.inner.open_ask(job, table)
    }
    fn leftover(
        &self,
        w: foreman::store::LeftoverWrite,
    ) -> Result<foreman::store::LeftoverDone, StoreError> {
        self.inner.leftover(w)
    }
}

#[test]
fn a_start_that_can_never_succeed_is_reported_once_and_not_resent() {
    let (db, writer, clock) = setup("start-runs-used-up");
    let h = writer.handle();
    let at = NOW + 10_000;
    let job = h.open_job(waiting("編號用完", vec![], Some(at))).unwrap();
    bring_in_and_start(&h, job);
    // 手改資料檔：執行編號已經用到最大，開始要發新編號就發不出來。
    {
        let conn = rusqlite::Connection::open(&db).unwrap();
        let state: String = conn
            .query_row("SELECT state FROM jobs WHERE id = ?1", [job], |r| r.get(0))
            .unwrap();
        let mut v: serde_json::Value = serde_json::from_str(&state).unwrap();
        v["last_run"] = serde_json::json!(u64::MAX);
        conn.execute(
            "UPDATE jobs SET state = ?1, version = version + 1 WHERE id = ?2",
            rusqlite::params![v.to_string(), job],
        )
        .unwrap();
    }
    // 讀得回來（不是讀不回來的那一種）：要靠巡查自己記錯，畫面才看得到。
    match Reader::open(&db).unwrap().job(job).unwrap().unwrap() {
        Read::Ok(r) => assert_eq!(r.row.job.last_run, u64::MAX),
        Read::Unreadable(u) => panic!("手改後讀不回來：{}", u.error),
    }
    let applies = Rc::new(Cell::new(0));
    let store = Counting {
        inner: h,
        applies: Rc::clone(&applies),
    };
    let mut e = Engine::new(
        store,
        Reader::open(&db).unwrap(),
        NoHand,
        AppendLog::new(log_path(&db)),
        tables_dir(&db),
    );
    let mut errors = Vec::new();
    for i in 0..3 {
        clock.set(at + i * 1_000);
        let r = e.tick(at + i * 1_000).unwrap();
        assert!(r.started.is_empty(), "第 {i} 輪：編號用完了不該開始");
        assert!(r.unreadable.is_empty(), "第 {i} 輪：{:?}", r.unreadable);
        errors.push(r.errors);
    }
    println!("三輪的錯：{errors:?}；送了 {} 次開始", applies.get());
    assert_eq!(errors[0].len(), 1, "第一次被拒要記一筆錯：{errors:?}");
    assert!(
        errors[0][0].contains(&format!("工作 {job}")) && errors[0][0].contains("編號用完了"),
        "{errors:?}"
    );
    assert!(
        errors[1].is_empty() && errors[2].is_empty(),
        "之後幾輪不再記：{errors:?}"
    );
    assert_eq!(applies.get(), 1, "重送結果不會變，之後幾輪不再送");
    assert_eq!(status(&db, job), Status::Pending);
}

#[test]
fn a_timeout_that_can_never_be_sent_is_reported_once_and_not_resent() {
    let (db, writer, clock) = setup("timeout-runs-used-up");
    let t0 = NOW + 1_000;
    clock.set(t0);
    let h = writer.handle();
    let job = h.open_job(started(PROG1_LIMIT, "編號用完還逾時")).unwrap();
    // 手改資料檔：執行編號已經用到最大，判沒做完時要發的新編號發不出來。
    {
        let conn = rusqlite::Connection::open(&db).unwrap();
        let state: String = conn
            .query_row("SELECT state FROM jobs WHERE id = ?1", [job], |r| r.get(0))
            .unwrap();
        let mut v: serde_json::Value = serde_json::from_str(&state).unwrap();
        v["last_run"] = serde_json::json!(u64::MAX);
        conn.execute(
            "UPDATE jobs SET state = ?1, version = version + 1 WHERE id = ?2",
            rusqlite::params![v.to_string(), job],
        )
        .unwrap();
    }
    let crash = Crash::armed(None);
    crash.borrow_mut().dead = true;
    let applies = Rc::new(Cell::new(0));
    let mut e = Engine::new(
        Counting {
            inner: h,
            applies: Rc::clone(&applies),
        },
        Reader::open(&db).unwrap(),
        NoHand,
        DyingOutside {
            inner: AppendLog::new(log_path(&db)),
            crash,
        },
        tables_dir(&db),
    );
    // 對外動作一直出錯（每輪一筆錯，不送事）；每 20 秒巡一輪（隔 30 秒以上起點會重算），滿 1 分鐘後連三輪。
    for at in [t0, t0 + 20_000, t0 + 40_000] {
        clock.set(at);
        let _ = e.tick(at).unwrap();
    }
    let broken = |r: &Report| -> Vec<String> {
        r.errors
            .iter()
            .filter(|x| x.contains("對不上"))
            .cloned()
            .collect()
    };
    let mut seen = Vec::new();
    for i in 0..3 {
        clock.set(t0 + MIN + i * 1_000);
        let r = e.tick(t0 + MIN + i * 1_000).unwrap();
        assert!(r.timed_out.is_empty(), "第 {i} 輪：發不出編號不該算判了");
        seen.push(broken(&r));
    }
    println!("三輪的錯：{seen:?}；送了 {} 次逾時", applies.get());
    assert_eq!(seen[0].len(), 1, "第一次被拒要記一筆錯：{seen:?}");
    assert!(seen[0][0].contains("編號用完了"), "{seen:?}");
    assert!(
        seen[1].is_empty() && seen[2].is_empty(),
        "之後幾輪不再記：{seen:?}"
    );
    assert_eq!(applies.get(), 1, "重送結果不會變，之後幾輪不再送");
    assert_eq!(status(&db, job), Status::Running { step: 0, run: 1 });
}
