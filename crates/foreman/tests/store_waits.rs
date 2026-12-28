//! 放著等（`store/waits.rs`）：在等什麼記得住、條件到了怎麼回來、什麼時候不收。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒，時間用假的時鐘推；巡查挑哪一件在 `engine_waits.rs`，額度的規則在 `store_pace.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{AI1, FakeClock, started};
use foreman::store::read::Reader;
use foreman::store::writer::Writer;
use foreman::store::{
    Actor, Applied, By, JobId, Millis, Move, Opening, Rearrange, RearrangeAct, Shelf, StoreError,
    WaitDone, WaitOn, WaitWrite, Words,
};
use foreman_core::decide::{Event, Note, Status, Was, Why};
use foreman_core::place::Place;
use std::path::PathBuf;
use store_common::{drop_job, dump, move_to, passed, readable, send, temp_dir};

const T0: Millis = 1_798_434_000_000;
const DAY: Millis = 86_400_000;

/// AI 做完停在一道關卡，核准後再叫一次 AI。
const GATED: &str = r#"title = "有關卡"
name = "gated-demo"
format = 12

[[step]]
id = "one"
kind = "ai"
prompt = "p/a.md"

[[step]]
id = "look"
kind = "gate"
title = "看一眼"
ask = "approve_plan"

[[step]]
id = "two"
kind = "ai"
prompt = "p/a.md"
"#;

struct T {
    db: PathBuf,
    clock: FakeClock,
    w: Writer,
}

impl T {
    fn new(name: &str) -> T {
        let db = temp_dir(name).join("foreman.db");
        let clock = FakeClock::new(T0);
        let w = Writer::open(&db, clock.clock()).unwrap();
        T { db, clock, w }
    }

    fn open(&self, table: &str) -> JobId {
        self.w.handle().open_job(started(table, "示範")).unwrap()
    }

    /// 還沒按開始的。
    fn pending(&self) -> JobId {
        let mut new = started(AI1, "還沒開始");
        new.opening = Opening::Undecided;
        self.w.handle().open_job(new).unwrap()
    }

    /// 停在關卡的。
    fn at_gate(&self) -> JobId {
        let job = self.open(GATED);
        let run = self.status(job).run().unwrap();
        send(&self.w.handle(), job, passed(run, None), Actor::Program).unwrap();
        assert!(matches!(
            self.status(job),
            Status::WaitingYou { step: 1, .. }
        ));
        job
    }

    fn row(&self, job: JobId) -> foreman::store::JobRow {
        let read = Reader::open(&self.db).unwrap().job(job).unwrap().unwrap();
        readable(read).row
    }

    fn status(&self, job: JobId) -> Status {
        self.row(job).job.status
    }

    fn set(&self, job: JobId, on: WaitOn) -> Result<WaitDone, StoreError> {
        let seen = self.row(job).version;
        self.w.handle().wait(WaitWrite::Set { job, seen, on })
    }

    fn clear(&self, job: JobId) -> Applied {
        let seen = self.row(job).version;
        applied(
            self.w
                .handle()
                .wait(WaitWrite::Clear { job, seen })
                .unwrap(),
        )
    }

    fn arrive(&self, job: JobId) -> Result<WaitDone, StoreError> {
        self.w.handle().wait(WaitWrite::Arrive { job })
    }

    fn waiting(&self, job: JobId) -> bool {
        let r = Reader::open(&self.db).unwrap();
        r.wait_of(job).unwrap().is_some()
    }

    fn approve(&self, job: JobId) -> Status {
        let row = self.row(job);
        let run = row.job.status.run().unwrap();
        let actor = Actor::Web { seen: row.version };
        let a = send(&self.w.handle(), job, Event::Approve { run }, actor);
        a.unwrap().job.status
    }

    /// 不收、什麼都沒寫，原因裡有 `want`。
    fn refused(&self, job: JobId, on: WaitOn, want: &str) {
        let before = dump(&self.db);
        match self.set(job, on) {
            Err(StoreError::WaitRefused { why, .. }) => assert!(why.contains(want), "{why}"),
            other => panic!("該不收：{other:?}"),
        }
        assert_eq!(dump(&self.db), before);
    }
}

fn applied(d: WaitDone) -> Applied {
    match d {
        WaitDone::Applied(a) => *a,
        WaitDone::Held { .. } => panic!("被額度或開關擋住"),
    }
}

/// 四種各設一次、按〔不再等待〕都接著做；還沒開始的從頭、做到一半的重做那一格。
#[test]
fn all_four_kinds_are_kept_and_clearing_goes_on() {
    let t = T::new("waits_four");
    let other = t.pending();
    for on in [
        WaitOn::Outside("  設備到貨 ".into()),
        WaitOn::Notice("驗收過了".into()),
        WaitOn::Date(T0 + DAY),
        WaitOn::Job(other),
    ] {
        for job in [t.pending(), t.open(AI1)] {
            t.set(job, on.clone()).unwrap();
            let row = t.row(job);
            assert_eq!((row.place, row.started), (Place::Paused, false), "{on:?}");
            let kept = Reader::open(&t.db).unwrap().wait_of(job).unwrap().unwrap();
            let want = match &on {
                WaitOn::Outside(_) => WaitOn::Outside("設備到貨".into()),
                on => on.clone(),
            };
            assert_eq!(kept.on, want);
            let a = t.clear(job);
            assert!(matches!(a.job.status, Status::Running { step: 0, .. }));
            assert_eq!((a.place, a.started), (Place::ThisWeek, true));
            assert!(!t.waiting(job));
        }
    }
}

/// 停在關卡的：等待期間與回來之後狀態逐字不變，沒有替他核准。
#[test]
fn a_job_at_a_gate_comes_back_to_the_same_gate() {
    let t = T::new("waits_gate");
    let job = t.at_gate();
    let was = t.status(job);
    t.set(job, WaitOn::Date(T0 + DAY)).unwrap();
    assert_eq!(t.status(job), was);
    assert!(
        matches!(t.arrive(job), Err(StoreError::Refused(_))),
        "還沒到"
    );
    t.clock.set(T0 + DAY);
    let a = applied(t.arrive(job).unwrap());
    assert_eq!(
        (a.job.status, a.place, a.started),
        (was, Place::ThisWeek, true)
    );
    assert!(!t.waiting(job));
    assert!(matches!(t.approve(job), Status::Running { step: 2, .. }));
}

/// 離開暫停就沒有那一列：每一條改去處的路都不必自己記得刪。
#[test]
fn leaving_paused_drops_the_wait() {
    let t = T::new("waits_leave");
    let h = t.w.handle();
    let leave: [&dyn Fn(JobId); 3] = [
        &|job| {
            let actor = Actor::Web {
                seen: t.row(job).version,
            };
            move_to(&h, job, Move::To(Shelf::ThisWeek), actor).unwrap();
        },
        &|job| {
            let actor = Actor::Web {
                seen: t.row(job).version,
            };
            move_to(&h, job, Move::To(Shelf::Later), actor).unwrap();
        },
        &|job| {
            let actor = Actor::Web {
                seen: t.row(job).version,
            };
            drop_job(&h, job, "不做了", actor).unwrap();
        },
    ];
    for go in leave {
        let job = t.open(AI1);
        t.set(job, WaitOn::Notice("好了".into())).unwrap();
        assert!(t.waiting(job));
        go(job);
        assert!(!t.waiting(job));
    }
}

/// 等的那件被放棄：停下等人，核准後還沒開始的從頭、做到一半的從停下那格接，前面的格不重做。
#[test]
fn when_the_other_job_is_dropped_it_stops_for_you() {
    let t = T::new("waits_dropped");
    let h = t.w.handle();
    let halfway = t.at_gate();
    t.approve(halfway);
    let fresh = t.pending();
    let gate = t.at_gate();
    let at_gate = t.status(gate);
    let other = t.pending();
    for job in [halfway, fresh, gate] {
        t.set(job, WaitOn::Job(other)).unwrap();
        assert!(matches!(t.arrive(job), Err(StoreError::Refused(_))));
    }
    let actor = Actor::Web {
        seen: t.row(other).version,
    };
    drop_job(&h, other, "不做了", actor).unwrap();
    for (job, step, was) in [(halfway, 2, Some(Was::Halted)), (fresh, 0, None)] {
        let a = applied(t.arrive(job).unwrap());
        let Status::WaitingYou { step: at, why, .. } = a.job.status else {
            panic!("該停下");
        };
        assert_eq!((at, why), (step, Why::AfterCancelled { count: 1, was }));
        assert_eq!(a.place, Place::ThisWeek);
        assert!(matches!(t.approve(job), Status::Running { step: s, .. } if s == step));
    }
    let a = applied(t.arrive(gate).unwrap());
    assert_eq!(a.job.status, at_gate);
}

/// 互相等、日期過了、字不合規矩的不收。
#[test]
fn what_cannot_be_waited_for_says_why() {
    let t = T::new("waits_refused");
    let (a, b, c) = (t.pending(), t.open(AI1), t.pending());
    t.refused(a, WaitOn::Date(T0), "已經到了");
    t.refused(a, WaitOn::Job(a), "不能等自己");
    t.refused(a, WaitOn::Job(999), "沒有工作 999");
    t.refused(a, WaitOn::Outside("  ".into()), "要寫在等什麼");
    t.refused(a, WaitOn::Notice("一\n二".into()), "一行");
    t.refused(a, WaitOn::Notice("字".repeat(61)), "最多 60 個字");
    t.set(b, WaitOn::Job(a)).unwrap();
    t.refused(b, WaitOn::Notice("好了".into()), "已經在等了");
    t.refused(a, WaitOn::Job(b), "會互相等");
    // 混著開工作時寫好的先後：c 排在 b 後面，b 等 a，a 就不能等 c。
    let act = RearrangeAct {
        job: c,
        how: Rearrange::Wait {
            after: vec![b],
            not_after: vec![],
        },
        why: Words::new("先後").unwrap(),
        seen: t.row(c).version,
        by: By::Cli,
        editor: false,
    };
    t.w.handle().rearrange(act).unwrap();
    t.refused(a, WaitOn::Job(c), "會互相等");
    let done = t.open(AI1);
    let run = t.status(done).run().unwrap();
    send(&t.w.handle(), done, passed(run, None), Actor::Program).unwrap();
    t.refused(a, WaitOn::Job(done), "已經做完了");
}

/// 等的那件被放棄之後，編輯器裡的 AI 不能改成等一件做完的來繞過使用者；使用者親手拿掉最後一件要等的，同一筆就開始。
#[test]
fn only_you_may_start_it_after_that() {
    let t = T::new("waits_editor");
    let h = t.w.handle();
    let (job, other, done) = (t.pending(), t.pending(), t.open(AI1));
    let run = t.status(done).run().unwrap();
    send(&h, done, passed(run, None), Actor::Program).unwrap();
    t.set(job, WaitOn::Job(other)).unwrap();
    let actor = Actor::Web {
        seen: t.row(other).version,
    };
    drop_job(&h, other, "不做了", actor).unwrap();
    t.arrive(job).unwrap();
    let wait = |editor, after: Vec<JobId>, not_after: Vec<JobId>| {
        h.rearrange(RearrangeAct {
            job,
            how: Rearrange::Wait { after, not_after },
            why: Words::new("改等").unwrap(),
            seen: t.row(job).version,
            by: By::Cli,
            editor,
        })
    };
    assert!(
        wait(true, vec![done], vec![]).is_err(),
        "AI 改成什麼都不用等"
    );
    let next = t.pending();
    wait(true, vec![next], vec![]).unwrap();
    assert!(
        wait(true, vec![done], vec![next]).is_err(),
        "分兩次下也一樣"
    );
    // 使用者親手拿掉最後一件。
    let a = wait(false, vec![], vec![next]).unwrap();
    assert!(matches!(a.job.status, Status::Running { step: 0, .. }));
    let notes = Reader::open(&t.db).unwrap().history(job).unwrap();
    let gone = |n: &Note| matches!(n, Note::WaitOver { why, job: Some(j) } if why == "cancelled" && *j == other);
    assert!(notes.iter().any(|h| gone(&h.note)));
}
