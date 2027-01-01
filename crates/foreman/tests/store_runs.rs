//! 每次執行那張表（`runs`）：AI 或程式每開始做一格開一列、離開在跑或等子工作時收尾；記帳的寫入
//! （借出、續期、標成不在、記帳號）不動工作的版本號；「AI 在不在」照記帳算；
//! 記實際用的模型，同一個寫法換了版時開頁頂提醒。
//!
//! 邊界：真的資料檔、真的寫入的執行緒、真的 `decide`；時間是假的（測試自己撥的時鐘）。
//! 沒有真的工人與巡查：記帳與「工人不見了」都由測試直接送。
//! 保護不到：巡查多久送一次、期限延多長（之後的線定，這裡只收傳進來的值）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::{Reader, ai_now};
use foreman::store::writer::{Clock, Handle, Writer};
use foreman::store::{
    Act, Actor, AiNow, By, Changed, JobId, Ledger, LedgerAct, MarkAct, Millis, Move, NewJob,
    Opening, ProcId, RunRow, Shelf, StoreError,
};
use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Refusal, Status, Why};
use foreman_core::table::Value;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use store_common::{
    NOW, child, drop_job, move_to, passed, readable, send, snapshot_of, started_walk_job, temp_dir,
};

/// 寫計畫 → 審計畫（不過退回寫計畫）→ 程式算一個數。
const RUNS: &str = r#"title = "寫計畫與審計畫"
name = "runs"
format = 1

[facts.n]
type = "int"
set_by = "calc"

[[step]]
id = "write"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
on_fail = { back_to = "write", max = 3 }

[[step]]
id = "calc"
kind = "program"
action = "fake-facts"
sets = ["n"]
"#;

const STEPS: [&str; 3] = ["寫計畫", "審計畫", "算數"];

/// 測試自己撥的時鐘：`set` 之後寫入的執行緒每次叫都回那個時間。
#[derive(Clone)]
struct Dial(Arc<AtomicI64>);
impl Dial {
    fn new() -> Dial {
        Dial(Arc::new(AtomicI64::new(NOW)))
    }
    fn clock(&self) -> Clock {
        let t = self.0.clone();
        Box::new(move || t.load(Ordering::SeqCst))
    }
    fn set(&self, t: Millis) {
        self.0.store(t, Ordering::SeqCst);
    }
}

/// 當天幾點幾分（NOW 是 00:00）。
fn at(h: i64, m: i64) -> Millis {
    NOW + (h * 60 + m) * 60_000
}
/// NOW 之後第幾秒。
fn sec(s: i64) -> Millis {
    NOW + s * 1_000
}
fn hhmm(t: Option<Millis>) -> String {
    t.map_or(String::new(), |t| {
        let m = (t - NOW) / 60_000;
        format!("{:02}:{:02}", m / 60, m % 60)
    })
}

struct Bench {
    db: PathBuf,
    dial: Dial,
    writer: Writer,
}

fn bench(name: &str) -> Bench {
    let dir = temp_dir(name);
    let db = dir.join("foreman.db");
    let dial = Dial::new();
    let writer = Writer::open(&db, dial.clock()).unwrap();
    Bench { db, dial, writer }
}

impl Bench {
    fn h(&self) -> Handle {
        self.writer.handle()
    }
    fn reader(&self) -> Reader {
        Reader::open(&self.db).unwrap()
    }
    fn runs(&self, job: JobId) -> Vec<RunRow> {
        self.reader().runs(job).unwrap()
    }
    fn run(&self, job: JobId, run: u64) -> RunRow {
        self.runs(job).into_iter().find(|r| r.run == run).unwrap()
    }
    /// 開一件照 `RUNS` 走、馬上開始的工作：停在寫計畫在跑（編號 1）。
    fn open_runs_job(&self, title: &str) -> JobId {
        self.h()
            .open_job(NewJob {
                stream: None,
                project: "foreman".to_string(),
                title: title.to_string(),
                snapshot: snapshot_of(RUNS, "做一件事"),
                given: BTreeMap::new(),
                after: Vec::new(),
                not_before: None,
                moved_from: None,
                by: By::Program,
                opening: Opening::StartNow,
                brief: Default::default(),
            })
            .unwrap()
    }
    fn send(&self, job: JobId, event: Event) {
        send(&self.h(), job, event, Actor::Program).unwrap();
    }
    /// 放棄（取消只走放棄、併進）。
    fn drop(&self, job: JobId) {
        drop_job(&self.h(), job, "不做了", Actor::Program).unwrap();
    }
    fn ledger(&self, job: JobId, run: u64, write: Ledger) -> bool {
        self.h().ledger(LedgerAct { job, run, write }).unwrap()
    }
}

fn lend(lease_until: Millis) -> Ledger {
    Ledger::Lend {
        worker: "foreman-1a2b3c4d-j1-r1.service".to_string(),
        lease_until,
        proc: None,
    }
}
fn lend_proc(lease_until: Millis, proc: ProcId) -> Ledger {
    Ledger::Lend {
        worker: "foreman-1a2b3c4d-j1-r1.service".to_string(),
        lease_until,
        proc: Some(proc),
    }
}
fn renew(lease_until: Millis, out: Option<Millis>) -> Ledger {
    Ledger::Renew {
        lease_until,
        last_output_at: out,
        retry: None,
    }
}
fn failed(run: u64, reason: &str) -> Event {
    Event::Failed {
        run,
        reason: reason.to_string(),
    }
}
fn broken(run: u64, reason: &str) -> Event {
    Event::Broken {
        run,
        reason: reason.to_string(),
    }
}

// ───────────── 1. 不過退回後同一格有第幾次進 1、2 兩列 ─────────────

#[test]
fn t1_failed_review_gives_two_entries_of_the_same_step() {
    let b = bench("runs-entries");
    b.dial.set(at(10, 0));
    let job = b.open_runs_job("寫計畫");
    b.dial.set(at(10, 4));
    b.send(job, passed(1, None));
    b.dial.set(at(10, 7));
    b.send(job, failed(2, "漏了風險"));
    b.dial.set(at(10, 12));
    b.send(job, passed(3, None));
    assert!(b.ledger(job, 4, lend(at(10, 14))));
    b.dial.set(at(10, 13));
    assert!(b.ledger(job, 4, renew(at(10, 14), Some(at(10, 13)))));

    let rows = b.runs(job);
    println!(
        "工作 執行 格      第幾次進 開始  結束  結果    原因      工人                           期限  最後輸出 在不在"
    );
    for r in &rows {
        println!(
            "{:>3} {:>4}  {:<6} {:>4}     {:5} {:5} {:7} {:9} {:30} {:5} {:5}    {}",
            r.job,
            r.run,
            STEPS[r.step],
            r.entry,
            hhmm(Some(r.started_at)),
            hhmm(r.ended_at),
            r.result.as_deref().unwrap_or(""),
            r.reason.as_deref().unwrap_or(""),
            r.worker.as_deref().unwrap_or(""),
            hhmm(r.lease_until),
            hhmm(r.last_output_at),
            match r.present {
                Some(true) => "在",
                Some(false) => "不在",
                None => "",
            }
        );
    }
    let got: Vec<_> = rows
        .iter()
        .map(|r| {
            (
                r.run,
                STEPS[r.step],
                r.entry,
                r.started_at,
                r.ended_at,
                r.result.as_deref(),
                r.reason.as_deref(),
            )
        })
        .collect();
    let want = vec![
        (
            1,
            "寫計畫",
            1,
            at(10, 0),
            Some(at(10, 4)),
            Some("passed"),
            None,
        ),
        (
            2,
            "審計畫",
            1,
            at(10, 4),
            Some(at(10, 7)),
            Some("failed"),
            Some("漏了風險"),
        ),
        (
            3,
            "寫計畫",
            2,
            at(10, 7),
            Some(at(10, 12)),
            Some("passed"),
            None,
        ),
        (4, "審計畫", 2, at(10, 12), None, None, None),
    ];
    assert_eq!(got, want);
    let last = &rows[3];
    assert_eq!(
        (last.lease_until, last.last_output_at, last.present),
        (Some(at(10, 14)), Some(at(10, 13)), Some(true))
    );
}

// ───────────── 2. 收尾：每一種離開在跑、等子工作的路各一件 ─────────────

/// 照 `WALK` 走到等子工作（第 2 格、編號 3）的一件。
fn waiting_children(b: &Bench) -> JobId {
    let h = b.h();
    let job = h.open_job(started_walk_job("等子工作", true)).unwrap();
    b.send(job, passed(1, Some(vec![child("子一")])));
    send(&h, job, Event::Approve { run: 2 }, Actor::Web { seen: 2 }).unwrap();
    job
}

/// 一列：說明、把工作帶到該收尾的那一刻並送出那件事（回工作與被收尾的編號）、預期的結果、原因、交回。
type Case = (
    &'static str,
    fn(&Bench) -> (JobId, u64),
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
);

#[test]
fn t2_every_way_out_closes_the_run() {
    let cases: &[Case] = &[
        (
            "在跑＋過",
            |b| {
                let job = b.open_runs_job("過");
                b.send(job, passed(1, None));
                b.send(job, passed(2, None));
                let facts = BTreeMap::from([("n".to_string(), Value::Int(5))]);
                let ev = Event::Passed {
                    run: 3,
                    facts,
                    children: None,
                    report: Report::default(),
                };
                b.send(job, ev);
                (job, 3)
            },
            "passed",
            None,
            Some(r#"{"facts":{"n":5},"children":null}"#),
        ),
        (
            "在跑＋過，交回的跟表對不上",
            |b| {
                let job = b.open_runs_job("對不上");
                let facts = BTreeMap::from([("n".to_string(), Value::Int(1))]);
                let ev = Event::Passed {
                    run: 1,
                    facts,
                    children: None,
                    report: Report::default(),
                };
                b.send(job, ev);
                (job, 1)
            },
            "broken",
            Some("AI 格子交了資料 n，只有程式格子能算資料"),
            None,
        ),
        (
            "在跑＋不過",
            |b| {
                let job = b.open_runs_job("不過");
                b.send(job, passed(1, None));
                b.send(job, failed(2, "漏了風險"));
                (job, 2)
            },
            "failed",
            Some("漏了風險"),
            None,
        ),
        (
            "在跑＋沒做完",
            |b| {
                let job = b.open_runs_job("沒做完");
                b.send(job, broken(1, "逾時"));
                (job, 1)
            },
            "broken",
            Some("逾時"),
            None,
        ),
        (
            "等子工作＋沒做完",
            |b| {
                let job = waiting_children(b);
                b.send(job, broken(3, "子工作開不成"));
                (job, 3)
            },
            "broken",
            Some("子工作開不成"),
            None,
        ),
        (
            "等子工作＋都結束",
            |b| {
                let job = waiting_children(b);
                let ev = Event::ChildrenDone {
                    run: 3,
                    cancelled: 1,
                };
                b.send(job, ev);
                (job, 3)
            },
            "children_done",
            None,
            Some(r#"{"cancelled":1}"#),
        ),
        (
            "在跑＋取消",
            |b| {
                let job = b.open_runs_job("取消");
                b.drop(job);
                (job, 1)
            },
            "cancelled",
            None,
            None,
        ),
        (
            "等子工作＋取消",
            |b| {
                let job = waiting_children(b);
                b.drop(job);
                (job, 3)
            },
            "cancelled",
            None,
            None,
        ),
        (
            "在跑＋工人不見了",
            |b| {
                let job = b.open_runs_job("不見");
                b.send(job, Event::Lost { run: 1 });
                (job, 1)
            },
            "lost",
            None,
            None,
        ),
        (
            "在跑＋移出本週",
            |b| {
                let job = b.open_runs_job("移出本週");
                let mv = Move::To(Shelf::Later);
                move_to(&b.h(), job, mv, Actor::Program).unwrap();
                (job, 1)
            },
            "halted",
            None,
            None,
        ),
    ];
    let b = bench("runs-close");
    let mut results = BTreeSet::new();
    for (i, (name, go, result, reason, returned)) in cases.iter().enumerate() {
        let t = at(9, i as i64);
        b.dial.set(t);
        let (job, run) = go(&b);
        let r = b.run(job, run);
        let got = (
            r.ended_at,
            r.result.as_deref(),
            r.reason.as_deref(),
            r.returned.as_deref(),
        );
        assert_eq!(got, (Some(t), Some(*result), *reason, *returned), "{name}");
        // 收尾之後這件工作最多只有一列沒結束（往下走開的新那一列）。
        let open = b.runs(job).iter().filter(|r| r.ended_at.is_none()).count();
        assert!(open <= 1, "{name}：還沒結束的列有 {open} 列");
        results.insert(*result);
        println!("{name}：收成 {result}");
    }
    // 七種結果都真的寫進資料檔過一次：資料檔的 CHECK 少收一種，上面就會紅。
    let all = [
        "passed",
        "failed",
        "broken",
        "children_done",
        "cancelled",
        "lost",
        "halted",
    ];
    assert_eq!(results, BTreeSet::from(all));
}

// ───────────── 3～5. 記帳 ─────────────

/// 工作那一列與歷史：版本號、更新時間、歷史筆數。
fn job_mark(b: &Bench, job: JobId) -> (i64, Millis, usize) {
    let r = b.reader();
    let row = readable(r.job(job).unwrap().unwrap()).row;
    (row.version, row.updated_at, r.history(job).unwrap().len())
}

#[test]
fn t3_ledger_writes_leave_the_job_alone() {
    let b = bench("runs-ledger-quiet");
    let job = b.open_runs_job("記帳");
    let before = job_mark(&b, job);
    let rx = b.h().subscribe().unwrap();
    b.dial.set(sec(30));
    assert!(b.ledger(job, 1, lend(sec(90))));
    assert!(b.ledger(job, 1, renew(sec(100), Some(sec(29)))));
    assert!(b.ledger(job, 1, Ledger::Gone));
    assert_eq!(
        job_mark(&b, job),
        before,
        "記帳動了工作的版本號、時間或歷史"
    );
    // 版本號不動，但「在不在」翻面兩次（變成在、變成不在）畫面要跟著變：各一則，續期那筆不發。
    let flip = Changed::Job {
        job,
        version: before.0,
    };
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [flip, flip]);
    let r = b.run(job, 1);
    assert_eq!(
        (r.worker.is_some(), r.present, r.last_output_at),
        (true, Some(false), Some(sec(29)))
    );
}

#[test]
fn t4_ledger_on_a_finished_run_changes_nothing() {
    let b = bench("runs-ledger-ended");
    let job = b.open_runs_job("結束了");
    assert!(b.ledger(job, 1, lend(sec(60))));
    b.send(job, passed(1, None));
    let before = b.run(job, 1);
    assert!(before.ended_at.is_some());
    b.dial.set(sec(10));
    for write in [lend(sec(200)), renew(sec(300), Some(sec(9))), Ledger::Gone] {
        assert!(
            !b.ledger(job, 1, write.clone()),
            "已經結束的 {write:?} 回了改到"
        );
        assert!(
            !b.ledger(job, 99, write.clone()),
            "沒有的編號 {write:?} 回了改到"
        );
    }
    assert_eq!(b.run(job, 1), before, "已經結束的列被改了");
}

/// （在不在, 期限, 最後輸出, 在不在翻面的時間）
fn ledger_of(r: &RunRow) -> (Option<bool>, Option<Millis>, Option<Millis>, Option<Millis>) {
    (
        r.present,
        r.lease_until,
        r.last_output_at,
        r.present_changed_at,
    )
}

#[test]
fn t5_times_only_move_forward_and_flips_are_dated_right() {
    let b = bench("runs-ledger-times");
    let job = b.open_runs_job("期限");
    let step = |t: i64, write: Ledger, want: (Option<bool>, i64, Option<i64>, i64), why: &str| {
        b.dial.set(sec(t));
        assert!(b.ledger(job, 1, write));
        let (p, lease, out, since) = want;
        let got = ledger_of(&b.run(job, 1));
        assert_eq!(
            got,
            (p, Some(sec(lease)), out.map(sec), Some(sec(since))),
            "{why}"
        );
    };
    let yes = Some(true);
    let no = Some(false);
    step(100, lend(sec(160)), (yes, 160, None, 100), "第一次借出");
    step(
        110,
        lend(sec(150)),
        (yes, 160, None, 100),
        "再借一次：期限不往回、沒翻面",
    );
    step(
        120,
        renew(sec(170), Some(sec(115))),
        (yes, 170, Some(115), 100),
        "續期",
    );
    step(
        125,
        renew(sec(165), Some(sec(110))),
        (yes, 170, Some(115), 100),
        "期限與輸出不往回",
    );
    step(
        126,
        renew(sec(170), None),
        (yes, 170, Some(115), 100),
        "沒有新輸出不動",
    );
    step(
        200,
        renew(sec(260), None),
        (yes, 260, Some(115), 200),
        "期限過了才續期：從現在起又是在",
    );
    step(
        300,
        lend(sec(360)),
        (yes, 360, Some(115), 300),
        "期限過了才再借出：起點是現在",
    );
    step(
        400,
        Ledger::Gone,
        (no, 360, Some(115), 360),
        "期限過了才標不在：從期限起",
    );
    step(
        410,
        Ledger::Gone,
        (no, 360, Some(115), 360),
        "再標一次不在不動",
    );
    step(
        420,
        renew(sec(480), None),
        (no, 480, Some(115), 360),
        "標成不在之後的續期不翻回在",
    );

    // 剛好等於現在算還沒過期；標成不在之後再借出，是重新借給工人，算又在。
    let job = b.open_runs_job("剛好到期");
    let step = |t: i64, write: Ledger, want: (Option<bool>, i64, Option<i64>, i64), why: &str| {
        b.dial.set(sec(t));
        assert!(b.ledger(job, 1, write));
        let (p, lease, out, since) = want;
        let got = ledger_of(&b.run(job, 1));
        assert_eq!(
            got,
            (p, Some(sec(lease)), out.map(sec), Some(sec(since))),
            "{why}"
        );
    };
    step(100, lend(sec(160)), (yes, 160, None, 100), "借出");
    step(
        160,
        lend(sec(220)),
        (yes, 220, None, 100),
        "期限剛好是現在再借出：還沒過期，不翻面",
    );
    step(
        220,
        renew(sec(280), None),
        (yes, 280, None, 100),
        "期限剛好是現在續期：還沒過期，不翻面",
    );
    step(
        230,
        Ledger::Gone,
        (no, 280, None, 230),
        "期限前標不在：從現在起",
    );
    step(
        240,
        lend(sec(300)),
        (yes, 300, None, 240),
        "標成不在之後再借出：從現在起又是在",
    );

    let job = b.open_runs_job("期限內就不在");
    b.dial.set(sec(100));
    assert!(b.ledger(job, 1, lend(sec(160))));
    b.dial.set(sec(130));
    assert!(b.ledger(job, 1, Ledger::Gone));
    assert_eq!(
        ledger_of(&b.run(job, 1)),
        (no, Some(sec(160)), None, Some(sec(130))),
        "期限還沒到就標不在：從現在起"
    );
}

// ───────────── 6. 列出還沒結束的執行 ─────────────

#[test]
fn t6_open_runs_lists_only_unfinished() {
    let b = bench("runs-open");
    let first = b.open_runs_job("第一件");
    b.send(first, passed(1, None));
    assert!(b.ledger(first, 2, lend(sec(60))));
    let second = b.open_runs_job("第二件");
    let third = b.open_runs_job("第三件");
    b.drop(third);
    let open: Vec<_> = b
        .reader()
        .open_runs()
        .unwrap()
        .iter()
        .map(|r| (r.job, r.run, r.step, r.entry, r.worker.is_some(), r.present))
        .collect();
    assert_eq!(
        open,
        vec![
            (first, 2, 1, 1, true, Some(true)),
            (second, 1, 0, 1, false, None)
        ]
    );
}

// ───────────── 7. AI 在不在（純函式） ─────────────

fn row(present: Option<bool>, lease: Option<Millis>, since: Option<Millis>) -> RunRow {
    RunRow {
        job: 1,
        run: 1,
        step: 0,
        entry: 1,
        started_at: NOW,
        ended_at: None,
        result: None,
        reason: None,
        returned: None,
        account: None,
        reported_by: None,
        worker: present.map(|_| "w".to_string()),
        lease_until: lease,
        beat_at: None,
        last_output_at: None,
        present,
        present_changed_at: since,
        proc: None,
        retry: None,
        model: None,
    }
}

/// （說明, 工作的狀態, 那一格是不是 AI, 這次執行的列, 該回的）
type AiCase<'a> = (&'a str, &'a Status, Option<bool>, Option<&'a RunRow>, AiNow);

#[test]
fn t7_ai_now_follows_the_table() {
    let running = Status::Running { step: 0, run: 1 };
    let now = sec(100);
    let lent = row(Some(true), Some(sec(160)), Some(sec(10)));
    let expired = row(Some(true), Some(sec(90)), Some(sec(10)));
    let edge = row(Some(true), Some(now), Some(sec(10)));
    let gone = row(Some(false), Some(sec(160)), Some(sec(50)));
    let unlent = row(None, None, None);
    let answer = |running, since| AiNow { running, since };
    let wait = Status::WaitingYou {
        step: 0,
        run: 2,
        why: Why::Gate,
    };
    let kids = Status::WaitingChildren {
        step: 0,
        run: 2,
        open: false,
    };
    let rows: Vec<AiCase> = vec![
        (
            "借出去、期限還沒到",
            &running,
            Some(true),
            Some(&lent),
            answer(Some(true), Some(sec(10))),
        ),
        (
            "期限剛好是現在：還沒過期",
            &running,
            Some(true),
            Some(&edge),
            answer(Some(true), Some(sec(10))),
        ),
        (
            "期限過了",
            &running,
            Some(true),
            Some(&expired),
            answer(Some(false), Some(sec(90))),
        ),
        (
            "確認不在了",
            &running,
            Some(true),
            Some(&gone),
            answer(Some(false), Some(sec(50))),
        ),
        (
            "還沒借出去",
            &running,
            Some(true),
            Some(&unlent),
            answer(None, None),
        ),
        ("沒有這一列", &running, Some(true), None, answer(None, None)),
        (
            "程式格子",
            &running,
            Some(false),
            None,
            answer(Some(true), None),
        ),
        (
            "表讀不回來",
            &running,
            None,
            Some(&lent),
            answer(None, None),
        ),
        (
            "等你",
            &wait,
            Some(true),
            Some(&lent),
            answer(Some(false), None),
        ),
        ("等子工作", &kids, None, None, answer(Some(false), None)),
        ("做完", &Status::Done, None, None, answer(Some(false), None)),
    ];
    for (name, status, is_ai, run, want) in rows {
        assert_eq!(ai_now(status, is_ai, run, now), want, "{name}");
    }
}

// ───────────── 8. 從資料檔讀 AI 在不在 ─────────────

fn break_snapshot(db: &Path) {
    Connection::open(db)
        .unwrap()
        .execute("UPDATE snapshots SET body = x'00'", [])
        .unwrap();
}

#[test]
fn t8_reader_ai_reads_the_ledger() {
    let b = bench("runs-reader-ai");
    let job = b.open_runs_job("AI 在不在");
    b.dial.set(sec(10));
    let ai = |b: &Bench, t| b.reader().ai(job, sec(t)).unwrap().unwrap();
    assert_eq!(
        ai(&b, 10),
        (
            AiNow {
                running: None,
                since: None
            },
            None
        ),
        "還沒借出"
    );
    assert!(b.ledger(job, 1, lend(sec(70))));
    assert!(b.ledger(job, 1, renew(sec(70), Some(sec(9)))));
    let lent = AiNow {
        running: Some(true),
        since: Some(sec(10)),
    };
    assert_eq!(ai(&b, 20), (lent, Some(sec(9))));
    // 工人不見了、重派：新的那一列還沒借出也還沒輸出，最後輸出時間照樣看得到上一次的。
    b.send(job, Event::Lost { run: 1 });
    assert_eq!(
        ai(&b, 30),
        (
            AiNow {
                running: None,
                since: None
            },
            Some(sec(9))
        )
    );

    // 程式格子在跑算在。
    let job = b.open_runs_job("程式格子");
    b.send(job, passed(1, None));
    b.send(job, passed(2, None));
    let got = b.reader().ai(job, sec(30)).unwrap().unwrap();
    assert_eq!(
        got.0,
        AiNow {
            running: Some(true),
            since: None
        }
    );
    assert_eq!(b.reader().ai(999, sec(30)).unwrap(), None, "沒有這件工作");

    // 凍結的表被改壞：這件讀不出來，在跑的那一格是 AI 還是程式不知道。
    let Bench { db, writer, .. } = b;
    drop(writer);
    break_snapshot(&db);
    let got = Reader::open(&db)
        .unwrap()
        .ai(job, sec(30))
        .unwrap()
        .unwrap();
    assert_eq!(
        got.0,
        AiNow {
            running: None,
            since: None
        }
    );
}

// ───────────── 9. 工人不見了只收程式送的 ─────────────

#[test]
fn t9_only_the_program_reports_a_lost_worker() {
    let b = bench("runs-lost-actor");
    let job = b.open_runs_job("不見");
    let h = b.h();
    for actor in [Actor::Web { seen: 1 }, Actor::Cli { seen: 1 }] {
        let got = send(&h, job, Event::Lost { run: 1 }, actor);
        assert_eq!(
            got.err(),
            Some(StoreError::Refused(Refusal::NotNow)),
            "{actor:?} 送的工人不見了被收下"
        );
    }
    assert_eq!(job_mark(&b, job).0, 1, "被拒絕卻寫了東西");
    b.send(job, Event::Lost { run: 1 });
    assert_eq!(b.run(job, 1).result.as_deref(), Some("lost"));
}

// ───────────── 10. 借出時記下工人的主程序 ─────────────

#[test]
fn t10_lend_records_the_worker_process_and_none_keeps_it() {
    let b = bench("runs-proc");
    let job = b.open_runs_job("記主程序");
    let first = ProcId {
        pid: 4312,
        started: 9_876_543_210,
    };
    assert_eq!(b.run(job, 1).proc, None, "還沒借出就有主程序");
    assert!(b.ledger(job, 1, lend_proc(sec(60), first)));
    assert_eq!(b.run(job, 1).proc, Some(first), "借出帶的主程序沒記下來");
    // 再記一次不帶：不洗掉。
    assert!(b.ledger(job, 1, lend(sec(70))));
    assert_eq!(
        b.run(job, 1).proc,
        Some(first),
        "不帶主程序的借出把記過的洗掉了"
    );
    // 帶新的一支：換成新的（同一次執行用同一個編號重起的工人）。
    let second = ProcId {
        pid: 4312,
        started: 9_999_000_000,
    };
    assert!(b.ledger(job, 1, lend_proc(sec(80), second)));
    assert_eq!(b.run(job, 1).proc, Some(second));
    // 已經結束的列改不到。
    b.send(job, passed(1, None));
    let before = b.run(job, 1);
    assert!(!b.ledger(job, 1, lend_proc(sec(90), first)));
    assert_eq!(b.run(job, 1), before, "已經結束的列被改了主程序");
    // 只有一欄有值（資料檔被手改）讀成沒記過。
    Connection::open(&b.db)
        .unwrap()
        .execute(
            "UPDATE runs SET worker_started = NULL WHERE job_id = ?1 AND run = 1",
            [job],
        )
        .unwrap();
    assert_eq!(b.run(job, 1).proc, None, "只有一欄有值卻讀成記過");
}

#[test]
fn t11_ledger_many_writes_every_renewal_in_one_go() {
    let b = bench("runs-ledger-many");
    let jobs = [
        b.open_runs_job("一"),
        b.open_runs_job("二"),
        b.open_runs_job("三"),
    ];
    for job in jobs {
        assert!(b.ledger(job, 1, lend(sec(60))));
    }
    b.dial.set(sec(20));
    let (count, _) = b.h().spent();
    let acts = jobs
        .iter()
        .map(|&job| LedgerAct {
            job,
            run: 1,
            write: renew(sec(80), Some(sec(19))),
        })
        .collect();
    assert_eq!(b.h().ledger_many(acts).unwrap(), vec![true; 3]);
    assert_eq!(b.h().spent().0, count + 1, "三筆續期只送了一次");
    for job in jobs {
        let r = b.run(job, 1);
        assert_eq!(
            (r.lease_until, r.last_output_at),
            (Some(sec(80)), Some(sec(19)))
        );
    }
    assert!(
        b.h().ledger_many(Vec::new()).unwrap().is_empty(),
        "空的回空的"
    );
    assert_eq!(b.h().spent().0, count + 1, "空的不送");
}

#[test]
fn t12_ledger_many_skips_a_finished_run_and_writes_the_rest() {
    let b = bench("runs-ledger-many-ended");
    let (open, ended) = (b.open_runs_job("還開著"), b.open_runs_job("結束了"));
    assert!(b.ledger(open, 1, lend(sec(60))));
    assert!(b.ledger(ended, 1, lend(sec(60))));
    b.send(ended, passed(1, None));
    let before = b.run(ended, 1);
    b.dial.set(sec(10));
    let acts = [open, ended]
        .iter()
        .map(|&job| LedgerAct {
            job,
            run: 1,
            write: renew(sec(90), None),
        })
        .collect();
    assert_eq!(b.h().ledger_many(acts).unwrap(), vec![true, false]);
    assert_eq!(b.run(open, 1).lease_until, Some(sec(90)));
    assert_eq!(b.run(ended, 1), before, "已經結束的列被改了");
}

#[test]
fn t13_ledger_many_rolls_back_everything_when_one_fails() {
    let b = bench("runs-ledger-many-fail");
    let (good, bad) = (b.open_runs_job("寫得進"), b.open_runs_job("寫不進"));
    assert!(b.ledger(good, 1, lend(sec(60))));
    assert!(b.ledger(bad, 1, lend(sec(60))));
    let conn = Connection::open(&b.db).unwrap();
    conn.execute_batch(&format!(
        "CREATE TRIGGER test_fail BEFORE UPDATE ON runs WHEN NEW.job_id = {bad} \
         BEGIN SELECT RAISE(ABORT, '測試故意讓這筆失敗'); END;"
    ))
    .unwrap();
    b.dial.set(sec(10));
    let acts = [good, bad]
        .iter()
        .map(|&job| LedgerAct {
            job,
            run: 1,
            write: renew(sec(90), None),
        })
        .collect();
    let got = b.h().ledger_many(acts);
    assert!(matches!(got, Err(StoreError::Db(_))), "{got:?}");
    assert_eq!(
        b.run(good, 1).lease_until,
        Some(sec(60)),
        "失敗時前面那筆沒退回"
    );
    conn.execute_batch("DROP TRIGGER test_fail;").unwrap();
}

// ───────────── 11. 帳號記上就不變 ─────────────

fn account(email: &str) -> Ledger {
    Ledger::Account {
        account: email.to_string(),
    }
}

/// 一次執行記的是開始時的帳號：第一次寫上之後，帶別的帳號再寫也不改（中途被切帳號工具換掉不算）。
/// 已經結束的列寫不進；不動工作的版本號、自己不發通知。改成直接蓋掉（拿掉 `coalesce`）這列會紅。
#[test]
fn t14_account_is_written_once_and_kept() {
    let b = bench("runs-account");
    let job = b.open_runs_job("記帳號");
    let before = job_mark(&b, job);
    let rx = b.h().subscribe().unwrap();
    assert_eq!(b.run(job, 1).account, None, "還沒記就有帳號");
    assert!(b.ledger(job, 1, lend(sec(60))));
    assert!(b.ledger(job, 1, account("first@example.com")));
    assert_eq!(b.run(job, 1).account.as_deref(), Some("first@example.com"));
    // 同一個再送（每次新回報都帶）：回改到那一列、值不變。
    assert!(b.ledger(job, 1, account("first@example.com")));
    // 續期兩次、各帶不同帳號：不改。
    assert!(b.ledger(job, 1, renew(sec(70), None)));
    assert!(b.ledger(job, 1, account("second@example.com")));
    assert!(b.ledger(job, 1, renew(sec(80), None)));
    assert!(b.ledger(job, 1, account("third@example.com")));
    assert_eq!(
        b.run(job, 1).account.as_deref(),
        Some("first@example.com"),
        "記上之後被別的帳號蓋掉了"
    );
    assert_eq!(
        job_mark(&b, job),
        before,
        "記帳號動了工作的版本號、時間或歷史"
    );
    // 只有一開始借出（變成在）那一則；記帳號與續期都不發。
    assert_eq!(rx.try_iter().count(), 1, "記帳號發了通知");
    // 已經結束的列、沒有的編號：寫不進。
    b.send(job, passed(1, None));
    let ended = b.run(job, 1);
    assert!(!b.ledger(job, 1, account("late@example.com")));
    assert!(!b.ledger(job, 99, account("late@example.com")));
    assert_eq!(b.run(job, 1), ended, "已經結束的列被改了帳號");
}

// ───────────── 12. 實際用的模型：只記第一次，換了就提醒 ─────────────

const V5: &str = "claude-opus-5-5";
const V6: &str = "claude-opus-5-6";
const V7: &str = "claude-opus-5-7";

fn model(model: &str, asked: Option<&str>) -> Ledger {
    Ledger::Model {
        model: model.to_string(),
        asked: asked.map(str::to_string),
    }
}

impl Bench {
    /// 在 `t` 開一件工作，記第一次執行的模型（步驟表寫 opus）。
    fn ran(&self, t: Millis, used: &str) -> JobId {
        self.dial.set(t);
        let job = self.open_runs_job("換模型");
        assert!(self.ledger(job, 1, model(used, Some("opus"))));
        job
    }
    /// 換模型的提醒照開的先後：（原文, 開始時間, 收掉的時間）。
    fn model_alerts(&self) -> Vec<(String, Millis, Option<Millis>)> {
        let conn = Connection::open(&self.db).unwrap();
        let mut s = conn
            .prepare("SELECT raw, since, cleared_at FROM alerts WHERE kind = 'model' ORDER BY id")
            .unwrap();
        s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }
}

fn switched(from: &str, to: &str, job: JobId) -> String {
    format!(
        "步驟表寫 opus 的格子，實際用的模型從 {from} 換成 {to}（工作 {job} 第 1 格起）。按〔全部看過〕就收掉。"
    )
}

/// 一次執行只記第一次報的模型，不動工作的版本號；已經結束的列、沒有的編號寫不進。拿掉 `model IS NULL` 這列會紅。
#[test]
fn t17_model_is_written_once_and_kept() {
    let b = bench("runs-model");
    let job = b.open_runs_job("記模型");
    let before = job_mark(&b, job);
    let rx = b.h().subscribe().unwrap();
    assert_eq!(b.run(job, 1).model, None);
    for used in [V5, V5, V6] {
        assert!(b.ledger(job, 1, model(used, Some("opus"))), "有這一列");
        assert_eq!(b.run(job, 1).model.as_deref(), Some(V5));
    }
    assert_eq!(job_mark(&b, job), before, "記模型動了工作的版本號");
    assert!(b.model_alerts().is_empty(), "第一次記到沒有上一次可以比");
    assert_eq!(rx.try_iter().count(), 0, "沒換模型不發通知");
    b.send(job, passed(1, None));
    let ended = b.run(job, 1);
    assert!(!b.ledger(job, 1, model(V6, Some("opus"))));
    assert!(!b.ledger(job, 99, model(V6, Some("opus"))));
    assert_eq!(b.run(job, 1), ended);
}

/// 同一個寫法換了版開一則、叫網頁重抓；同一版不開；還沒收又換一次是兩則、時間各自對。
/// `subject` 少了新舊版本的話第二則會蓋掉第一則，這列會紅。
#[test]
fn t18_each_switch_opens_its_own_alert() {
    let b = bench("runs-model-switch");
    b.ran(sec(0), V5);
    b.ran(sec(10), V5);
    assert!(b.model_alerts().is_empty(), "同一版也提醒");
    b.dial.set(sec(20));
    let second = b.open_runs_job("換了");
    let rx = b.h().subscribe().unwrap();
    assert!(b.ledger(second, 1, model(V6, Some("opus"))));
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Changed::Page]);
    // 整批那條路也要發。
    b.dial.set(sec(30));
    let third = b.open_runs_job("又換了");
    rx.try_iter().for_each(drop);
    let act = LedgerAct {
        job: third,
        run: 1,
        write: model(V7, Some("opus")),
    };
    b.h().ledger_many(vec![act]).unwrap();
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Changed::Page]);
    assert_eq!(
        b.model_alerts(),
        [
            (switched(V5, V6, second), sec(20), None),
            (switched(V6, V7, third), sec(30), None),
        ]
    );
}

/// 步驟表換寫法不提醒；沒寫模型的格子自己算一種、照樣比。
#[test]
fn t19_only_the_same_wording_is_compared() {
    let b = bench("runs-model-asked");
    b.ran(sec(0), V5);
    let with = |t: Millis, used: &str, asked: Option<&str>| {
        b.dial.set(t);
        let job = b.open_runs_job("別的寫法");
        assert!(b.ledger(job, 1, model(used, asked)));
        job
    };
    with(sec(10), "claude-haiku-5-5", Some("haiku"));
    with(sec(20), V5, None);
    assert!(b.model_alerts().is_empty(), "{:?}", b.model_alerts());
    let job = with(sec(30), V6, None);
    let got = b.model_alerts();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(
        got[0].0,
        format!(
            "步驟表沒寫模型的格子，實際用的模型從 {V5} 換成 {V6}（工作 {job} 第 1 格起）。按〔全部看過〕就收掉。"
        )
    );
}

/// 每次新回報都會再送一次：看過收掉之後，同一次執行再送不會又冒出來。
#[test]
fn t20_a_seen_alert_does_not_come_back_for_the_same_run() {
    let b = bench("runs-model-again");
    b.ran(sec(0), V5);
    let job = b.ran(sec(10), V6);
    let now = sec(20);
    b.h().mark(MarkAct::SeenAll { now }).unwrap();
    assert!(b.ledger(job, 1, model(V6, Some("opus"))));
    let want = [(switched(V5, V6, job), sec(10), Some(now))];
    assert_eq!(b.model_alerts(), want);
}

/// 先開始、很久才回報的那件：同一種換法別件已經報過、你也看過收掉了，不再冒一次；之後真的又換一輪照樣提醒。
/// 拿掉 `write_model` 查「看過了沒」那段，這列會紅。
#[test]
fn t23_a_seen_switch_is_not_reported_again_by_a_slow_run() {
    let b = bench("runs-model-seen");
    b.ran(sec(0), V5);
    b.dial.set(sec(10));
    let slow = b.open_runs_job("先開始、等很久");
    let fast = b.ran(sec(20), V6);
    let now = sec(25);
    b.h().mark(MarkAct::SeenAll { now }).unwrap();
    b.dial.set(sec(30));
    assert!(b.ledger(slow, 1, model(V6, Some("opus"))));
    assert_eq!(b.run(slow, 1).model.as_deref(), Some(V6), "模型照記");
    let first = (switched(V5, V6, fast), sec(20), Some(now));
    assert_eq!(b.model_alerts(), std::slice::from_ref(&first));
    let back = b.ran(sec(40), V5);
    let again = b.ran(sec(50), V6);
    let want = [
        first,
        (switched(V6, V5, back), sec(40), None),
        (switched(V5, V6, again), sec(50), None),
    ];
    assert_eq!(b.model_alerts(), want);
}

/// 同一種換法第一次報得比慢的那件開始還早、之後又發生一次才被你看過收掉：照樣不再冒。
/// 改成比提醒開始的時間（`since`），這列會紅。
#[test]
fn t24_a_seen_switch_first_reported_before_the_slow_run_started() {
    let b = bench("runs-model-seen-early");
    b.ran(sec(0), V5);
    b.ran(sec(5), V6);
    b.ran(sec(8), V5);
    b.dial.set(sec(10));
    let slow = b.open_runs_job("先開始、等很久");
    b.ran(sec(20), V6);
    let now = sec(25);
    b.h().mark(MarkAct::SeenAll { now }).unwrap();
    b.dial.set(sec(30));
    assert!(b.ledger(slow, 1, model(V6, Some("opus"))));
    let got = b.model_alerts();
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got.iter().all(|a| a.2 == Some(now)), "{got:?}");
}

/// 兩個工人同時起、先起的（舊版）後回報：不倒過來報成換回舊版。拿掉 `started_at <=` 這列會紅。
#[test]
fn t21_an_earlier_run_reporting_late_is_not_a_switch_back() {
    let b = bench("runs-model-late");
    b.ran(sec(0), V5);
    b.dial.set(sec(10));
    let slow = b.open_runs_job("先起、後回報");
    let fast = b.ran(sec(20), V6);
    b.dial.set(sec(30));
    assert!(b.ledger(slow, 1, model(V5, Some("opus"))));
    let want = [(switched(V5, V6, fast), sec(20), None)];
    assert_eq!(b.model_alerts(), want);
}

/// 模型與提醒同一筆：提醒寫不進去時模型也沒寫，下一次回報會兩樣一起補上。單筆記帳不包交易的話這列會紅。
#[test]
fn t22_model_and_alert_are_written_together() {
    let b = bench("runs-model-tx");
    b.ran(sec(0), V5);
    b.dial.set(sec(10));
    let job = b.open_runs_job("提醒寫不進");
    let conn = Connection::open(&b.db).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER test_fail BEFORE INSERT ON alerts \
         BEGIN SELECT RAISE(ABORT, '測試故意讓這筆失敗'); END;",
    )
    .unwrap();
    let act = LedgerAct {
        job,
        run: 1,
        write: model(V6, Some("opus")),
    };
    let got = b.h().ledger(act.clone());
    assert!(matches!(got, Err(StoreError::Db(_))), "{got:?}");
    assert_eq!(b.run(job, 1).model, None, "提醒沒開成、模型卻寫了");
    conn.execute_batch("DROP TRIGGER test_fail;").unwrap();
    assert!(b.h().ledger(act).unwrap());
    assert_eq!(b.run(job, 1).model.as_deref(), Some(V6));
    assert_eq!(b.model_alerts().len(), 1);
}

/// 交條件 → 核准時鎖住 → 審查逐條判（沒達到退回交條件那格）。
const CRIT: &str = r#"title = "完成條件"
name = "crit"
format = 3

[[step]]
id = "plan"
kind = "ai"
prompt = "p/a.md"
gives_criteria = true

[[step]]
id = "ok"
kind = "gate"
title = "核准計畫"
locks_criteria = true

[[step]]
id = "review"
kind = "ai"
prompt = "p/a.md"
checks_criteria = true
on_fail = { back_to = "plan", max = 1 }
"#;

#[test]
fn t15_criteria_and_judged_go_into_returned_and_not_met_closes_as_failed() {
    use foreman_core::criteria::{Check, Judged, Verdict};
    let b = bench("runs-criteria");
    let job = b
        .h()
        .open_job(NewJob {
            stream: None,
            project: "foreman".to_string(),
            title: "完成條件".to_string(),
            snapshot: snapshot_of(CRIT, "做一件事"),
            given: BTreeMap::new(),
            after: Vec::new(),
            not_before: None,
            moved_from: None,
            by: By::Program,
            opening: Opening::StartNow,
            brief: Default::default(),
        })
        .unwrap();
    let pass = |run, report| Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report,
    };
    let items = vec!["甲".to_string(), "乙".to_string()];
    b.send(
        job,
        pass(
            1,
            Report {
                criteria: Some(items),
                judged: None,
            },
        ),
    );
    let r = b.run(job, 1);
    assert_eq!(r.result.as_deref(), Some("passed"));
    assert_eq!(
        r.returned.as_deref(),
        Some(r#"{"facts":{},"children":null,"criteria":["甲","乙"]}"#)
    );
    b.send(job, Event::Approve { run: 2 });
    let judged = Judged {
        version: 1,
        checks: vec![
            Check {
                verdict: Verdict::Met,
                evidence: "看了".to_string(),
                by_checks: None,
            },
            Check {
                verdict: Verdict::NotMet,
                evidence: "沒做".to_string(),
                by_checks: None,
            },
        ],
    };
    b.send(
        job,
        pass(
            3,
            Report {
                criteria: None,
                judged: Some(judged),
            },
        ),
    );
    let r = b.run(job, 3);
    assert_eq!(r.result.as_deref(), Some("failed"));
    let reason = r.reason.unwrap_or_default();
    assert!(
        reason.starts_with("沒達到 1 條（完成條件第 1 版）"),
        "{reason}"
    );
    assert!(reason.contains("第 2 條「乙」：沒做"), "{reason}");
    assert_eq!(
        r.returned.as_deref(),
        Some(
            r#"{"facts":{},"children":null,"judged":{"checks":[{"evidence":"看了","verdict":"met"},{"evidence":"沒做","verdict":"not_met"}],"version":1}}"#
        )
    );
}

/// 同一格也交剩下的事（合併後的交接）：沒達到、看不出來都記成過，逐條判定照樣留在 `returned`（測試環境那輪靠它看有沒有全達到）。
#[test]
fn t15b_a_handover_closes_as_passed_and_keeps_the_verdicts() {
    use foreman::store::said::{Gave, Said, SaidLeftover};
    use foreman_core::criteria::{Check, Judged, Verdict};
    let table = CRIT.replace("format = 3", "format = 7").replace(
        "on_fail = { back_to = \"plan\", max = 1 }",
        "gives = [\"leftovers\"]",
    ) + "\n[[step]]\nid = \"wrap-up\"\nkind = \"gate\"\ntitle = \"收尾\"\nask = \"wrap_up\"\n";
    for (name, verdict, word) in [
        ("runs-hand-not-met", Verdict::NotMet, "not_met"),
        ("runs-hand-cant-tell", Verdict::CantTell, "cant_tell"),
    ] {
        let b = bench(name);
        let new = NewJob {
            snapshot: snapshot_of(&table, "做一件事"),
            opening: Opening::StartNow,
            given: BTreeMap::new(),
            ..store_common::new_job("交接")
        };
        let job = b.h().open_job(new).unwrap();
        let pass = |run, report| Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report,
        };
        let criteria = Some(vec!["甲".to_string()]);
        b.send(
            job,
            pass(
                1,
                Report {
                    criteria,
                    judged: None,
                },
            ),
        );
        b.send(job, Event::Approve { run: 2 });
        let evidence = "看了".to_string();
        let judged = Some(Judged {
            version: 1,
            checks: vec![Check {
                verdict,
                evidence,
                by_checks: None,
            }],
        });
        let left: SaidLeftover = serde_json::from_str(
            r#"{"what":"甲沒達到","why":"會看錯","kind":"you","kind_why":"要選","advice":"照畫面改"}"#,
        )
        .unwrap();
        let gave = Gave {
            leftovers: Some(vec![left]),
            prevent: Some(Box::new(store_common::no_lesson())),
            ..Gave::default()
        };
        let report = Report {
            criteria: None,
            judged,
        };
        b.h()
            .apply(Act {
                said: Some(Said::Gave(gave)),
                ..Act::new(job, pass(3, report), Actor::Program)
            })
            .unwrap();
        let r = b.run(job, 3);
        assert_eq!(r.result.as_deref(), Some("passed"));
        let returned = r.returned.unwrap();
        assert!(
            returned.contains(&format!(r#""verdict":"{word}""#)),
            "{returned}"
        );
    }
}

// ───────────── 16. 跟主分支衝突那次執行記成不過 ─────────────

/// 合併那格回報跟主分支衝突（`Event::Conflicted`）：那次執行的結果字是 `failed`（`runs.result` 的 CHECK 不另開一個字），
/// 原因是給 AI 的那句。這張表那一格沒寫 `on_conflict`，工作照沒做完停下；記哪個結果字跟怎麼走無關。
#[test]
fn t16_a_conflict_closes_its_run_as_failed_with_the_reason() {
    let b = bench("runs-conflict");
    b.dial.set(at(10, 0));
    let job = b.open_runs_job("寫計畫");
    b.dial.set(at(10, 4));
    b.send(job, passed(1, None));
    b.dial.set(at(10, 7));
    b.send(
        job,
        Event::Conflicted {
            run: 2,
            reason: "跟主分支衝突的檔：src/lib.rs".to_string(),
        },
    );
    let rows = b.runs(job);
    let r = rows.iter().find(|r| r.run == 2).unwrap();
    assert_eq!(r.result.as_deref(), Some("failed"));
    assert_eq!(r.reason.as_deref(), Some("跟主分支衝突的檔：src/lib.rs"));
    assert_eq!(r.ended_at, Some(at(10, 7)));
}
