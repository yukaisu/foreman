//! 放著等（`store/waits.rs`）：在等什麼記得住、條件到了怎麼回來、什麼時候不收。
//!
//! 邊界：真的在暫存資料夾開資料檔、起寫入的執行緒，時間用假的時鐘推；巡查挑哪一件在 `engine_waits.rs`，額度的規則在 `store_pace.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod store_common;

use engine_common::{AI1, FakeClock, started};
use foreman::store::read::Reader;
use foreman::store::said::{Gave, Goes, Said, SaidLeftover, SaidOption, SaidQuestion};
use foreman::store::writer::Writer;
use foreman::store::{
    Act, Actor, Answer, AnswerHow, Applied, By, FireAct, HeldDone, HeldWrite, JobId, Millis, Move,
    Opening, PaceHeld, PaceWrite, QuestionDone, QuestionWrite, Rearrange, RearrangeAct, Shelf,
    StoreError, WaitDone, WaitOn, WaitWrite, Words,
};
use foreman_core::decide::{Event, Note, Status, Was, Why};
use foreman_core::place::Place;
use std::path::PathBuf;
use store_common::{drop_job, dump, move_to, passed, readable, send, temp_dir, to_children};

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

/// 照 `questions` 的格式問一題，24 小時後到期照預設。
fn ask(text: &str) -> SaidQuestion {
    let option = |key: &str| SaidOption {
        key: key.to_string(),
        text: key.to_string(),
        outcome: "照做".to_string(),
        recommended: key == "a",
        goes: None,
    };
    SaidQuestion {
        text: text.to_string(),
        context: None,
        options: vec![option("a"), option("b")],
        default: "a".to_string(),
        due_hours: 24,
        undoable: true,
    }
}

impl T {
    /// AI 問了一題、停著等人答的。
    fn asked(&self) -> JobId {
        self.asking(vec![ask("用哪一種？")])
    }

    fn asking(&self, questions: Vec<SaidQuestion>) -> JobId {
        let job = self.open(AI1);
        let run = self.status(job).run().unwrap();
        let count = u32::try_from(questions.len()).unwrap();
        let said = Said::Gave(Gave {
            questions,
            ..Gave::default()
        });
        let act = Act {
            said: Some(said),
            ..Act::new(job, Event::Asked { run, count }, Actor::Program)
        };
        self.w.handle().apply(act).unwrap();
        job
    }

    /// 第 1 題的（答案, 期限）。
    fn question(&self, job: JobId) -> (Option<String>, Option<Millis>) {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql = "SELECT answer, due_at FROM questions WHERE job_id = ?1";
        conn.query_row(sql, [job], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    }

    fn overdue(&self, now: Millis) -> usize {
        let r = Reader::open(&self.db).unwrap();
        r.questions_due(now).unwrap().len()
    }
}

/// 停著等答題的：題目、狀態、執行都不動，等待期間到期不照預設；回來期限往後推等了多久，照樣答得了，AI 沒有先開工。
#[test]
fn a_question_waits_with_its_clock_stopped() {
    let t = T::new("waits_question");
    let h = t.w.handle();
    let job = t.asked();
    let (was, asked) = (t.row(job), t.question(job));
    t.clock.set(T0 + DAY / 2);
    t.set(job, WaitOn::Date(T0 + 3 * DAY)).unwrap();
    let now = t.row(job);
    assert_eq!(
        (now.job.status.clone(), now.place, now.started),
        (was.job.status.clone(), Place::ThisWeek, true)
    );
    // 期限過了也不算，直接送到期也不收。
    t.clock.set(T0 + 2 * DAY);
    assert_eq!(t.overdue(T0 + 2 * DAY), 0);
    let due = QuestionWrite::Due {
        job,
        question: 1,
        now: T0 + 2 * DAY,
    };
    assert_eq!(h.question(due.clone()).unwrap(), QuestionDone::Nothing);
    assert_eq!(t.question(job), asked);

    t.clock.set(T0 + 3 * DAY);
    let a = applied(t.arrive(job).unwrap());
    assert_eq!(a.job.status, was.job.status, "AI 不該先開工");
    assert!(!t.waiting(job));
    assert_eq!(t.question(job), (None, asked.1.map(|at| at + 5 * DAY / 2)));
    assert_eq!(t.overdue(T0 + 3 * DAY), 0);
    let answer = Answer {
        job,
        question: 1,
        key: "b".to_string(),
        how: AnswerHow::Chosen(By::Web),
        text: None,
    };
    h.question(QuestionWrite::Answer(answer)).unwrap();
    assert!(
        matches!(t.status(job), Status::Running { run, .. } if Some(run) != was.job.status.run())
    );
}

/// 還在等的時候就答了題：接著做，不再等。
#[test]
fn answering_while_it_waits_ends_the_wait() {
    let t = T::new("waits_answered");
    let job = t.asked();
    t.set(job, WaitOn::Notice("好了".into())).unwrap();
    let answer = Answer {
        job,
        question: 1,
        key: "a".to_string(),
        how: AnswerHow::Chosen(By::Web),
        text: None,
    };
    t.w.handle()
        .question(QuestionWrite::Answer(answer))
        .unwrap();
    assert!(!t.waiting(job));
}

/// 剛選了答案、10 秒內會送出：不收等待，不然答案照送、等待就沒了。
#[test]
fn a_choice_about_to_be_sent_blocks_the_wait() {
    let t = T::new("waits_held");
    let job = t.asked();
    let press = serde_json::json!({ "button": "B12" }).to_string();
    let hold = HeldWrite::Hold {
        job,
        slot: "question:1".to_string(),
        press,
        seen: t.row(job).version,
        now: T0,
        due_at: T0 + 10_000,
        into: None,
    };
    t.w.handle().held(hold).unwrap();
    t.refused(job, WaitOn::Notice("好了".into()), "10 秒內會送出");
}

/// 條件到了、額度不准：只記到了的時間（那一天，不是現在），再送一次什麼都沒寫；使用者按〔不再等待〕照樣開始。
#[test]
fn held_back_by_the_pace_only_notes_when_it_was_met() {
    let t = T::new("waits_pace");
    let h = t.w.handle();
    h.pace(PaceWrite::Missed {
        why: "壞了".into()
    })
    .unwrap();
    let job = t.open(AI1);
    t.set(job, WaitOn::Date(T0 + DAY)).unwrap();
    let was = t.row(job);
    t.clock.set(T0 + DAY + 5_000);
    assert_eq!(t.arrive(job).unwrap(), WaitDone::Held { noted: true });
    let r = Reader::open(&t.db).unwrap();
    assert_eq!(r.wait_of(job).unwrap().unwrap().met_at, Some(T0 + DAY));
    assert_eq!(r.may_start(T0 + DAY).unwrap(), Err(PaceHeld::PaceUnknown));
    assert_eq!(t.row(job), was);
    let before = dump(&t.db);
    assert_eq!(t.arrive(job).unwrap(), WaitDone::Held { noted: false });
    assert_eq!(dump(&t.db), before);
    let a = t.clear(job);
    assert!(matches!(a.job.status, Status::Running { step: 0, .. }));
}

/// 按過開始、在等日期的（沒有 `waits` 那一列）：到了卻被額度擋著時，〔不再等待〕按得動；還沒到的不收。
#[test]
fn clearing_starts_one_that_waited_since_it_was_opened() {
    let t = T::new("waits_opened");
    let h = t.w.handle();
    let mut new = started(AI1, "那天再做");
    new.not_before = Some(T0 + DAY);
    let job = h.open_job(new).unwrap();
    let seen = t.row(job).version;
    let early = h.wait(WaitWrite::Clear { job, seen });
    assert!(matches!(early, Err(StoreError::Refused(_))));
    t.clock.set(T0 + DAY);
    h.pace(PaceWrite::Missed {
        why: "壞了".into()
    })
    .unwrap();
    let by_program = send(&h, job, Event::Start, Actor::Program);
    assert!(matches!(by_program, Err(StoreError::Refused(_))));
    let a = t.clear(job);
    assert!(matches!(a.job.status, Status::Running { step: 0, .. }));
}

/// 停在收尾的、放在以後的也能等；回來一律在本週，收尾還是收尾。
#[test]
fn wrap_up_and_later_can_wait_too() {
    let t = T::new("waits_wrap");
    let h = t.w.handle();
    let table = GATED
        .replace("format = 12", "format = 7")
        .replace("kind = \"ai\"\nprompt = \"p/a.md\"\n\n[[step]]\nid = \"look\"", "kind = \"ai\"\nprompt = \"p/a.md\"\ngives = [\"leftovers\"]\n\n[[step]]\nid = \"look\"")
        .replace("approve_plan", "wrap_up");
    let table = table.split("\n[[step]]\nid = \"two\"").next().unwrap();
    let job = t.open(table);
    let run = t.status(job).run().unwrap();
    let left = SaidLeftover {
        what: "還要換圖".into(),
        why: "舊的".into(),
        kind: "you".into(),
        kind_why: "要選".into(),
        advice: "換".into(),
        drop_as: None,
        by_job: None,
        wait_job: None,
        look_on: None,
        block: None,
        block_why: None,
        join_block: None,
    };
    let act = Act {
        said: Some(Said::Gave(Gave {
            leftovers: Some(vec![left]),
            prevent: Some(store_common::no_lesson()),
            ..Gave::default()
        })),
        ..Act::new(job, passed(run, None), Actor::Program)
    };
    h.apply(act).unwrap();
    let was = t.status(job);
    assert!(matches!(
        &was,
        Status::WaitingYou {
            why: Why::WrapUp,
            ..
        }
    ));
    t.set(job, WaitOn::Notice("好了".into())).unwrap();
    assert_eq!(t.clear(job).job.status, was);

    let later = t.pending();
    let actor = Actor::Web {
        seen: t.row(later).version,
    };
    move_to(&h, later, Move::To(Shelf::Later), actor).unwrap();
    t.set(later, WaitOn::Date(T0 + DAY)).unwrap();
    assert_eq!(t.row(later).place, Place::Paused);
    t.clock.set(T0 + DAY);
    let a = applied(t.arrive(later).unwrap());
    assert_eq!((a.place, a.started), (Place::ThisWeek, true));
}

/// 正在等子工作的：不收「等另一件」，其他三種照收，回來還在等同一批子工作。
#[test]
fn a_job_with_children_cannot_wait_for_another() {
    let t = T::new("waits_kids");
    let (job, _, _) = to_children(&t.w.handle(), &t.db, "大工作");
    let other = t.pending();
    t.refused(job, WaitOn::Job(other), "正在管底下的工作");
    let was = t.status(job);
    t.set(job, WaitOn::Date(T0 + DAY)).unwrap();
    t.clock.set(T0 + DAY);
    assert_eq!(applied(t.arrive(job).unwrap()).job.status, was);
}

/// 選項 `a` 帶去向 `goes`、`b` 交回 AI；到期照 `b`。
fn ask_to(text: &str, goes: Goes) -> SaidQuestion {
    let mut q = ask(text);
    q.options[0].goes = Some(goes);
    q.default = "b".to_string();
    q
}

fn notice() -> Goes {
    let what = "驗收過了".to_string();
    Goes::Notice { what }
}

impl T {
    /// `job` 還沒答的題，照問的順序。
    fn open_questions(&self, job: JobId) -> Vec<i64> {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql = "SELECT id FROM questions WHERE job_id = ?1 AND answer IS NULL ORDER BY id";
        let mut stmt = conn.prepare(sql).unwrap();
        let ids = stmt.query_map([job], |r| r.get(0)).unwrap();
        ids.map(Result::unwrap).collect()
    }

    /// 第一題還沒答的選 `key`。
    fn pick(&self, job: JobId, key: &str) -> Answer {
        Answer {
            job,
            question: self.open_questions(job)[0],
            key: key.to_string(),
            how: AnswerHow::Chosen(By::Web),
            text: None,
        }
    }

    fn choose(&self, job: JobId, key: &str) -> Result<QuestionDone, StoreError> {
        let a = self.pick(job, key);
        self.w.handle().question(QuestionWrite::Answer(a))
    }
}

/// 選了帶去向的選項：答案先存好、放著等；不等了 AI 接著做，拿得到那個答案。
#[test]
fn a_chosen_wait_is_kept_and_the_ai_still_gets_the_answer() {
    let t = T::new("waits_goes");
    let other = t.pending();
    let r = Reader::open(&t.db).unwrap();
    // 2027-01-31 台北 00:00。
    let day = 1_801_324_800_000;
    for (goes, on) in [
        (notice(), WaitOn::Notice("驗收過了".into())),
        (
            Goes::Outside {
                what: "設備".into(),
            },
            WaitOn::Outside("設備".into()),
        ),
        (
            Goes::Date {
                date: "2027-01-31".into(),
            },
            WaitOn::Date(day),
        ),
        (Goes::Job { job: other }, WaitOn::Job(other)),
    ] {
        let job = t.asking(vec![ask_to("先做嗎？", goes)]);
        t.choose(job, "a").unwrap();
        let row = t.row(job);
        assert_eq!((row.place, row.started), (Place::Paused, false), "{on:?}");
        assert!(matches!(row.job.status, Status::Halted { step: 0 }));
        let kept = r.wait_of(job).unwrap().unwrap();
        assert_eq!((kept.on, kept.picked.as_deref()), (on, Some("a")));
        let a = t.clear(job);
        assert!(matches!(a.job.status, Status::Running { step: 0, .. }));
        let entry = a.job.entries[&0];
        let told = r.answered_in(job, 0, entry).unwrap();
        assert_eq!((told.len(), told[0].picked.as_str()), (1, "a"));
    }
}

/// 好幾題：全答完才照做；不做先於暫停、暫停先於等待，都是等待就照先問的那題。
#[test]
fn with_many_questions_the_strongest_choice_wins_once_all_are_answered() {
    let t = T::new("waits_goes_many");
    let outside = || Goes::Outside {
        what: "設備".into(),
    };
    let r = Reader::open(&t.db).unwrap();
    let all = |goes: Vec<Goes>| {
        let job = t.asking(goes.into_iter().map(|g| ask_to("做嗎？", g)).collect());
        let was = t.status(job);
        while t.open_questions(job).len() > 1 {
            t.choose(job, "a").unwrap();
            assert_eq!((t.status(job), t.waiting(job)), (was.clone(), false));
        }
        t.choose(job, "a").unwrap();
        job
    };
    let ended = all(vec![notice(), Goes::Pause, Goes::End]);
    let row = t.row(ended);
    assert_eq!(
        (row.place, row.dropped_reason.as_deref(), t.waiting(ended)),
        (Place::Dropped, Some("a"), false)
    );
    let paused = all(vec![notice(), Goes::Pause]);
    assert_eq!(
        (t.row(paused).place, t.waiting(paused)),
        (Place::Paused, false)
    );
    let first = all(vec![outside(), notice()]);
    let kept = r.wait_of(first).unwrap().unwrap();
    assert_eq!(kept.on, WaitOn::Outside("設備".into()));
    // 選了沒帶去向的：照舊交回 AI。
    let job = t.asking(vec![ask_to("做嗎？", Goes::End)]);
    let was = t.status(job).run();
    t.choose(job, "b").unwrap();
    assert!(matches!(t.status(job), Status::Running { run, .. } if Some(run) != was));
}

/// 選之前條件就到了：不用等，交回 AI。
#[test]
fn a_wait_already_over_goes_straight_back_to_the_ai() {
    let t = T::new("waits_goes_over");
    let done = t.open(AI1);
    let run = t.status(done).run().unwrap();
    send(&t.w.handle(), done, passed(run, None), Actor::Program).unwrap();
    let date = "2026-01-01".to_string();
    for goes in [Goes::Date { date }, Goes::Job { job: done }] {
        let job = t.asking(vec![ask_to("先做嗎？", goes)]);
        let was = t.status(job).run();
        t.choose(job, "a").unwrap();
        assert!(matches!(t.status(job), Status::Running { run, .. } if Some(run) != was));
        assert!(!t.waiting(job));
    }
}

/// 照做不成（要等的那件放棄了、沒有那件）：答案也不存，題目留著，提醒寫真的原因。
#[test]
fn when_it_cannot_be_done_the_question_stays_and_says_why() {
    let t = T::new("waits_goes_refused");
    let h = t.w.handle();
    let gone = t.pending();
    let actor = Actor::Web {
        seen: t.row(gone).version,
    };
    drop_job(&h, gone, "不做了", actor).unwrap();
    for (n, (target, want)) in [(gone, "已經放棄了"), (999, "沒有工作 999")]
        .into_iter()
        .enumerate()
    {
        let job = t.asking(vec![ask_to("先做嗎？", Goes::Job { job: target })]);
        let before = dump(&t.db);
        match t.choose(job, "a") {
            Err(StoreError::WaitRefused { why, .. }) => assert!(why.contains(want), "{why}"),
            other => panic!("該不收：{other:?}"),
        }
        assert_eq!(dump(&t.db), before);
        let id = i64::try_from(n).unwrap() + 1;
        match t.fire(job, id) {
            HeldDone::Refused { why, .. } => assert!(why.contains(want), "{why}"),
            other => panic!("該送不出去：{other:?}"),
        }
        assert_eq!(t.open_questions(job).len(), 1);
    }
}

impl T {
    /// 選第一題的 `a`，等 10 秒送出；`id` 是這個資料檔的第幾筆。
    fn fire(&self, job: JobId, id: i64) -> HeldDone {
        let a = self.pick(job, "a");
        let hold = HeldWrite::Hold {
            job,
            slot: format!("question:{}", a.question),
            press: serde_json::json!({ "button": "B12" }).to_string(),
            seen: self.row(job).version,
            now: T0,
            due_at: T0 + 10_000,
            into: None,
        };
        let h = self.w.handle();
        h.held(hold).unwrap();
        h.held(HeldWrite::Fire {
            held: id,
            act: FireAct::Answer(a),
            say: "選項".to_string(),
        })
        .unwrap()
    }
}

/// 最後一題是到期由程式照預設答的：放棄仍記成選「不做」的那個人做的。
#[test]
fn ending_it_is_recorded_as_the_one_who_chose_it() {
    let t = T::new("waits_goes_actor");
    let job = t.asking(vec![ask_to("做嗎？", Goes::End), ask("用哪一種？")]);
    t.choose(job, "a").unwrap();
    let now = T0 + 2 * DAY;
    t.clock.set(now);
    let question = t.open_questions(job)[0];
    let due = QuestionWrite::Due { job, question, now };
    t.w.handle().question(due).unwrap();
    let r = Reader::open(&t.db).unwrap();
    let all = r.history(job).unwrap();
    let dropped = |n: &Note| matches!(n, Note::Dropped { .. });
    let one = all.iter().find(|h| dropped(&h.note)).unwrap();
    assert_eq!(one.actor, "web");
}

/// 選「不做」等 10 秒送出：那一筆記成送出，不是被復原。
#[test]
fn choosing_to_end_it_counts_as_sent() {
    let t = T::new("waits_goes_end");
    let job = t.asking(vec![ask_to("做嗎？", Goes::End)]);
    assert!(matches!(t.fire(job, 1), HeldDone::Sent(_)));
    assert_eq!(t.row(job).place, Place::Dropped);
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql = "SELECT ended FROM held WHERE id = 1";
    let how: String = conn.query_row(sql, [], |r| r.get(0)).unwrap();
    assert_eq!(how, "sent");
}

/// 預設的選項帶去向（交題時會退，這裡是手改的）：到期不照做，留著等人。
#[test]
fn a_default_that_moves_the_job_never_runs_by_itself() {
    let t = T::new("waits_goes_default");
    let mut q = ask_to("做嗎？", Goes::End);
    q.default = "a".to_string();
    let job = t.asking(vec![q]);
    let now = T0 + 2 * DAY;
    t.clock.set(now);
    let question = t.open_questions(job)[0];
    let due = QuestionWrite::Due { job, question, now };
    assert_eq!(t.w.handle().question(due).unwrap(), QuestionDone::Nothing);
    assert_eq!(t.open_questions(job).len(), 1);
}

/// 兩題：第一題選的去向做不成，當場不收、題目留著；收下之後才變成做不成的，答完最後一題交回 AI，不會永遠答不了。
#[test]
fn an_earlier_choice_that_cannot_be_done_never_blocks_the_last_one() {
    let t = T::new("waits_goes_two");
    let two = |on: JobId| {
        t.asking(vec![
            ask_to("先做嗎？", Goes::Job { job: on }),
            ask("哪一種？"),
        ])
    };
    let job = two(999);
    let err = t.choose(job, "a").unwrap_err();
    assert!(matches!(err, StoreError::WaitRefused { .. }), "{err:?}");
    assert_eq!(t.open_questions(job).len(), 2);

    let other = t.pending();
    let job = two(other);
    let was = t.status(job).run();
    t.choose(job, "a").unwrap();
    drop_job(&t.w.handle(), other, "不做了", Actor::Program).unwrap();
    t.choose(job, "a").unwrap();
    assert!(matches!(t.status(job), Status::Running { run, .. } if Some(run) != was));
    assert!(!t.waiting(job));
}

/// 在網頁答題都先等 10 秒才送：一次問兩題、兩題都選了等待，照樣一題一題送得出去，照先問的那題等。
/// 正在送的那筆還沒標成結束，把它當成「另一個還沒送的答案」就會擋到自己。
#[test]
fn chosen_waits_on_two_questions_are_both_sent_from_the_web() {
    let t = T::new("waits_goes_two_web");
    let what = "設備".to_string();
    let second = ask_to("用哪一種？", Goes::Outside { what });
    let job = t.asking(vec![ask_to("先做嗎？", notice()), second]);
    for id in [1, 2] {
        let got = t.fire(job, id);
        assert!(matches!(got, HeldDone::Sent(_)), "第 {id} 題：{got:?}");
    }
    assert!(t.open_questions(job).is_empty());
    let kept = Reader::open(&t.db).unwrap().wait_of(job).unwrap().unwrap();
    assert_eq!(kept.on, WaitOn::Notice("驗收過了".into()));
}

/// 答題前先設了等待：答第一題、選了等待的選項，照樣收下。
#[test]
fn a_wait_set_before_answering_does_not_block_the_first_of_two() {
    let t = T::new("waits_goes_two_set");
    let job = t.asking(vec![ask_to("先做嗎？", notice()), ask("用哪一種？")]);
    t.set(job, WaitOn::Outside("設備".into())).unwrap();
    t.choose(job, "a").unwrap();
    assert_eq!(t.open_questions(job).len(), 1);
    t.choose(job, "a").unwrap();
    assert!(t.open_questions(job).is_empty());
}
