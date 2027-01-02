//! 「時候沒到」的剩事：開成等著的小修、等到了才開始、AI 說還沒到就換下一個日子；
//! 以及「有人在做」而劃掉的，那件放棄之後找得回來。
//!
//! 邊界：資料檔、巡查、`job show` 是真的；沒有工人，AI 交的結果由測試直接送（起手在 `leftovers_common`）。
//! 真的派工單、題目、收結果走一次的在檔尾（`flow`）。請 AI 補一次在 `said_texts.rs`，舊資料檔升上來在 `store_migrations.rs`。
//! 保護不到：真的 AI 寫不寫得出日子、看不看得出還沒到（`claude_real.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod flow_common;
mod leftovers_common;
mod store_common;

use engine_common::{Crash, DyingStore, Point};
use flow_common::{Answer, Flow, flow, full};
use foreman::engine::Store;
use foreman::store::said::{Gave, Said, SaidLeftover, StartCheck};
use foreman::store::{
    Act, Actor, Brief, By, JobId, Move, NewJob, Opening, Publish, Rearrange, RearrangeAct,
    ReopenAct, Reopening, SettleAct, SettleHow, Shelf, WaitOn, WaitWrite, Words,
};
use foreman::taipei::{date, morning};
use foreman_core::decide::{Event, Note, Status, Why};
use foreman_core::place::Place;
use leftovers_common::*;
use store_common::{NOW, drop_job, dump, mark_checked, move_to, passed, snapshot_of};

const DAY: i64 = 24 * 60 * MINUTE;

/// 一題的兩個選項。
const ASKED: &str = r#"[{"key":"old","text":"舊店名","outcome":"不動","recommended":true},{"key":"new","text":"新店名","outcome":"都改","recommended":false}]"#;

/// 今天起第 `n` 天的日子。
fn on(n: i64) -> String {
    date(NOW + n * DAY)
}

/// 那天早上九點。
fn nine(n: i64) -> i64 {
    morning(&on(n)).unwrap()
}

/// 時候沒到的一件：等哪件工作、哪天再看。
fn later(what: &str, wait_job: Option<JobId>, look_on: Option<&str>) -> SaidLeftover {
    SaidLeftover {
        kind_why: "後台還沒上線".to_string(),
        wait_job,
        look_on: look_on.map(str::to_string),
        ..item(what, "later")
    }
}

/// 因為工作 `by` 在做而劃掉的一件。
fn taken(what: &str, by: JobId) -> SaidLeftover {
    SaidLeftover {
        drop_as: Some("taken".to_string()),
        by_job: Some(by),
        ..item(what, "drop")
    }
}

impl T {
    fn busy(&self) -> JobId {
        self.busy_in("foreman")
    }

    /// 開好一件今天就去看的（寫了昨天的日子），已經在第一格跑；回它的編號。
    fn due(&mut self) -> JobId {
        self.left(vec![later("改店名", None, Some(&on(-1)))]);
        let opened = self.ticks(2);
        assert_eq!(opened.len(), 1);
        assert!(matches!(self.status(opened[0]), Status::Running { .. }));
        opened[0]
    }

    /// 第一格的結果：寫好要改什麼，與看過說能不能做、還沒到的話下次哪天再看。
    fn look(&self, job: JobId, go: bool, look_on: Option<&str>) -> Act {
        let Status::Running { run, .. } = self.status(job) else {
            panic!("沒在跑：{:?}", self.status(job));
        };
        let gave = Gave {
            texts: vec![("direction".to_string(), "改店名".to_string())],
            start_check: Some(StartCheck {
                go,
                why: "後台還是舊的店名頁".to_string(),
                look_on: look_on.map(str::to_string),
            }),
            ..Gave::default()
        };
        let said = Some(Said::Gave(gave));
        Act {
            said,
            ..Act::new(job, passed(run, None), Actor::Program)
        }
    }

    fn looked(&self, job: JobId, go: bool, look_on: Option<&str>) {
        self.h.apply(self.look(job, go, look_on)).unwrap();
    }

    fn until(&mut self, at: i64) -> Vec<JobId> {
        let ms = at - self.now;
        self.tick_after(ms).started
    }

    fn drop(&self, job: JobId) {
        let seen = self.row(job).version;
        drop_job(&self.h, job, "不做", Actor::Cli { seen }).unwrap();
    }

    fn redirect(&self, job: JobId) {
        let Status::WaitingYou { run, .. } = self.status(job) else {
            panic!("沒在等你：{:?}", self.status(job));
        };
        let (seen, note) = (self.row(job).version, "就做".to_string());
        store_common::send(
            &self.h,
            job,
            Event::Reject { run, note },
            Actor::Web { seen },
        )
        .unwrap();
    }

    fn runs_first_step(&self, job: JobId) -> bool {
        matches!(self.status(job), Status::Running { step: 0, .. })
    }

    /// 被要等的那件取消而停下。
    fn stuck_after(&self, job: JobId) -> bool {
        let why = Why::AfterCancelled {
            count: 1,
            was: None,
        };
        matches!(self.status(job), Status::WaitingYou { why: w, .. } if w == why)
    }

    /// 直接改資料檔（不管外鍵）。
    fn loose(&self, sql: &str) {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        conn.execute_batch(&format!("PRAGMA foreign_keys = OFF; {sql}"))
            .unwrap();
    }
}

/// 寫了日子的：原本那件自己走完，新的等到那天早上九點；等著的不占三件的名額，小事清單照樣開得出一批。
#[test]
fn a_dated_one_waits_until_that_morning_without_a_slot() {
    let mut t = t("later-day");
    let dated = |what: &str| later(what, None, Some(&on(3)));
    let from = t.left(vec![dated("改店名"), dated("改地址"), dated("改電話")]);
    assert_eq!(t.ticks(5), [2, 3, 4]);
    assert_eq!(t.status(from), Status::Done);
    assert_eq!(
        (t.status(2), t.row(2).not_before),
        (Status::Pending, Some(nine(3)))
    );
    t.shows(2, &["時候沒到，在等：後台還沒上線", "最早"]);

    t.wrapped(&[("甲", "ai"), ("乙", "ai"), ("丙", "ai")]);
    assert_eq!(t.ticks(5), [6], "等著的不占名額");
    t.left(vec![later("另一件", None, Some(&on(9)))]);
    assert_eq!(t.ticks(2), [8]);

    assert!(t.until(nine(3) - 1).is_empty(), "還差一毫秒");
    let mut started = t.until(nine(3));
    started.sort_unstable();
    assert_eq!(started, [2, 3, 4]);
}

/// 等別件工作的：那件的程式合併完（只剩收尾也算）才開始；早就合併完的馬上開始；那件放棄了就停下等你。
/// 兩樣都寫的只等那件，那件做完就開始。
#[test]
fn one_waiting_for_a_job_starts_when_it_is_merged() {
    let mut t = t("later-job");
    let (busy, gone) = (t.busy(), t.busy());
    t.left(vec![
        later("等它", Some(busy), None),
        later("兩樣都寫", Some(busy), Some(&on(60))),
        later("等會放棄的", Some(gone), None),
    ]);
    assert_eq!(t.ticks(4), [4, 5, 6]);
    assert_eq!(t.row(5).not_before, None);
    t.give(busy, 1, &[("要你選", "you")]);
    t.drop(gone);
    let mut started = t.tick_after(1_000).started;
    started.sort_unstable();
    assert_eq!(started, [4, 5]);
    t.ticks(1);
    assert!(t.stuck_after(6), "{:?}", t.status(6));

    t.left(vec![later("它做完了", Some(busy), None)]);
    assert_eq!(t.ticks(2), [8]);
    assert!(t.runs_first_step(8));
}

/// 沒有東西可等的不開、留給你，寫出為什麼；查不到工作但有日子的照日子開，太遠的最晚一年後。
/// 自動接到頂的也留給你。
#[test]
fn one_with_nothing_to_wait_for_is_left_to_you() {
    let mut t = t("later-blind");
    let other = t.busy_in("別的專案");
    let gone = t.busy();
    t.drop(gone);
    let ended = t.wrapped_in("別的專案", &[]);
    let cases = [
        (None, "沒寫在等什麼，交給你看".to_string()),
        (Some(99), "沒有工作 99，交給你看".to_string()),
        (Some(other), format!("工作 {other} 是別的專案的，交給你看")),
        (Some(gone), format!("工作 {gone} 已經結束了，交給你看")),
        // 別的專案已經做完的也不算等到了；等自己的不收。
        (Some(ended), format!("工作 {ended} 是別的專案的，交給你看")),
        (
            Some(ended + 6),
            format!("寫的工作 {} 就是這件自己，交給你看", ended + 6),
        ),
    ];
    for (wait, why) in cases {
        let from = t.left(vec![later("改店名", wait, None)]);
        assert!(t.ticks(2).is_empty(), "{why}");
        t.shows(from, &["時候沒到：改店名", &why, "還有 1 件"]);
    }
    let far = "9999-01-01";
    t.left(vec![
        later("有日子", Some(99), Some(&on(5))),
        later("很遠", None, Some(far)),
    ]);
    let opened = t.ticks(3);
    let at = |t: &T, n: usize| t.row(opened[n]).not_before.unwrap();
    assert_eq!(at(&t, 0), nine(5));
    assert!(at(&t, 1) > t.now + 364 * DAY && at(&t, 1) <= t.now + 365 * DAY);

    // 只有「時候沒到」的會等：「AI 做得了」的順手填了也不管，照樣收進小事清單。
    let ai = SaidLeftover {
        wait_job: Some(other),
        look_on: Some(on(5)),
        ..item("現在就能做", "ai")
    };
    let same = t.busy();
    let dated = SaidLeftover {
        wait_job: Some(same),
        ..ai.clone()
    };
    t.left(vec![ai, dated]);
    assert!(t.ticks(3).is_empty());
    assert_eq!(t.reader().chores(t.now).unwrap().len(), 2);

    // 第二層做完又剩下的不再自動接。
    let over = t.soon(&["一"]) - 1;
    let one = t.ticks(2)[0];
    t.hand_over(one, vec![due("二", over)], &[], &[]);
    let two = t.ticks(2)[0];
    t.hand_over(two, vec![later("三", None, Some(&on(5)))], &[], &[]);
    t.shows(two, &["已經是自動接著做的第 2 層，交給你看"]);
    assert!(t.ticks(3).is_empty());
}

/// 原本那件移出本週的先不開，寫明要怎樣才會開。
#[test]
fn a_shelved_source_says_why_nothing_opens() {
    let mut t = t("later-shelf");
    let from = t.left(vec![later("改店名", None, Some(&on(3)))]);
    move_to(&t.h, from, Move::To(Shelf::Later), Actor::Program).unwrap();
    assert!(t.ticks(2).is_empty());
    t.shows(from, &["工作 1 放回本週、按開始之後才會開"]);
}

/// 到了那天還沒到：另開一件排在新日子，舊的併進去；看過幾次、看到什麼印得出來。寫今天或過去的日子也最早明天。
/// 到了就照常往下走。
#[test]
fn not_yet_puts_it_off_to_the_next_day() {
    let mut t = t("later-again");
    let job = t.due();
    t.looked(job, false, Some(&on(10)));
    let old = t.row(job);
    assert_eq!((old.place, old.merged_into), (Place::Dropped, Some(3)));
    assert_eq!(old.job.status, Status::Cancelled);
    assert_eq!(
        (t.status(3), t.row(3).not_before),
        (Status::Pending, Some(nine(10)))
    );
    let seen = format!(
        "看過 1 次還沒到，{}看到：後台還是舊的店名頁",
        foreman::taipei::day(NOW)
    );
    t.shows(1, &["變成工作：改店名（工作 3「改店名」）", &seen]);
    t.shows(3, &[&format!("時候沒到，在等：後台還沒上線。{seen}")]);
    assert_eq!(t.status(1), Status::Done);
    assert!(t.ticks(3).is_empty());

    for (n, (day, written)) in [(10, 1), (11, 11)].into_iter().enumerate() {
        let job = 3 + JobId::try_from(n).unwrap();
        assert_eq!(t.until(nine(day)), [job]);
        t.looked(job, false, Some(&on(written)));
        assert_eq!(t.row(job + 1).not_before, Some(nine(day + 1)));
        t.shows(1, &[&format!("看過 {} 次還沒到", n + 2)]);
    }

    assert_eq!(t.until(nine(12)), [5]);
    // 說可以又填了日子：照可以的走。
    t.looked(5, true, Some(&on(20)));
    assert!(t.at_start(5), "{:?}", t.status(5));
    let said = t.shows(1, &["工作 5「改店名」"]);
    assert!(!said.contains("舊的店名頁"), "到了就不印上次看到的：{said}");
}

/// 同一份結果再送一次、控制程式在換日子前後被砍掉重開：都只有一件在等。
#[test]
fn a_kill_around_putting_off_leaves_exactly_one() {
    for written in [false, true] {
        let mut t = t(&format!("later-kill-{written}"));
        let job = t.due();
        let act = t.look(job, false, Some(&on(9)));
        if written {
            let crash = Crash::armed(Some((Point::AfterApply, 1)));
            let inner = t.h.clone();
            assert!(DyingStore { inner, crash }.apply(act.clone()).is_err());
        }
        t.engine = engine(&t.dir, &t.h, None);
        t.ticks(2);
        assert_eq!(t.h.apply(act.clone()).is_ok(), !written);
        let before = dump(&t.db);
        assert!(t.h.apply(act).is_err(), "再送一次不收");
        assert_eq!(dump(&t.db), before);
        assert!(t.ticks(2).is_empty());
        assert_eq!(t.status(3), Status::Pending);
        assert!(t.reader().job(4).unwrap().is_none());
    }
}

/// 指著舊那件的都改指新的：在等它的工作、還沒開成工作的剩事在等它的、因為它在做而劃掉的、你登記成它的。
#[test]
fn whatever_points_at_the_old_one_follows() {
    let mut t = t("later-follow");
    let job = t.due();
    let waiting = NewJob {
        snapshot: snapshot_of(WRAP, "做一件事"),
        given: Default::default(),
        opening: Opening::StartNow,
        after: vec![job],
        ..store_common::new_job("等它的")
    };
    let waiting = t.h.open_job(waiting).unwrap();
    // 做到一半放著等它的。
    let mut halfway = store_common::new_job("放著等它的");
    (halfway.snapshot, halfway.opening) = (snapshot_of(WRAP, "做一件事"), Opening::StartNow);
    halfway.given.clear();
    let halfway = t.h.open_job(halfway).unwrap();
    let set = WaitWrite::Set {
        job: halfway,
        seen: t.row(halfway).version,
        on: WaitOn::Job(job),
    };
    t.h.wait(set).unwrap();
    let shelved = t.left(vec![later("等它", Some(job), None)]);
    move_to(&t.h, shelved, Move::To(Shelf::Later), Actor::Program).unwrap();
    let wraps = t.left(vec![
        taken("重複的", job),
        item("要你", "you"),
        item("你登記的", "you"),
    ]);
    let mine = t.reader().leftovers(wraps).unwrap()[2].id;
    let settle = SettleAct {
        item: mine,
        how: SettleHow::Job { id: job },
        said: None,
        by: By::Cli,
    };
    t.h.settle(settle).unwrap();

    t.looked(job, false, Some(&on(9)));
    let new = t.row(job).merged_into.unwrap();
    let to = format!("工作 {new}「改店名」");
    t.shows(
        wraps,
        &[
            &format!("劃掉了：重複的（有人在做：{to}）"),
            &format!("變成工作：你登記的（{to}）"),
        ],
    );
    store_common::bring_in_and_start(&t.h, shelved);
    let opened = t.ticks(3);
    assert_eq!(opened.len(), 1);
    for id in [waiting, opened[0]] {
        assert_eq!(t.status(id), Status::Pending, "{id} 該照常等新的那件");
    }
    let wait = t.reader().wait_of(halfway).unwrap().unwrap();
    assert_eq!(wait.on, WaitOn::Job(new));
}

/// 收到統籌工作底下的：接手的那件也在它底下，統籌照樣結束不了；是編輯器裡的 AI 收的，接手的也照樣記著。
/// 拿掉 `look_again` 叫 `follow` 那行會紅。
#[test]
fn one_put_under_a_lead_stays_there_when_put_off() {
    const LEAD: &str = "title = \"統籌\"\nname = \"lead-demo\"\nformat = 12\n\n[[step]]\nid = \"run\"\nkind = \"children\"\nopen = true\n";
    for editor in [false, true] {
        let mut t = t(&format!("later-lead-{editor}"));
        let job = t.due();
        let lead = NewJob {
            snapshot: snapshot_of(LEAD, ""),
            given: Default::default(),
            opening: Opening::StartNow,
            ..store_common::new_job("首頁改版")
        };
        let lead = t.h.open_job(lead).unwrap();
        let act = RearrangeAct {
            job,
            how: Rearrange::Attach { under: lead },
            why: Words::new("同一件事").unwrap(),
            seen: t.row(job).version,
            by: By::Cli,
            editor,
        };
        t.h.rearrange(act).unwrap();
        t.looked(job, false, Some(&on(10)));

        let new = t.row(job).merged_into.unwrap();
        assert_eq!(t.row(new).parent, Some((lead, 0)));
        let last = |id| t.reader().history(id).unwrap().pop().unwrap().note;
        let why = format!("接手工作 {job}，換個日子再看");
        let own = Note::Attached {
            to: lead,
            title: "首頁改版".to_string(),
            why: why.clone(),
        };
        assert_eq!(last(new), own);
        let theirs = Note::ChildAttached {
            job: new,
            title: "改店名".to_string(),
            why,
            by_editor: editor,
        };
        assert_eq!(last(lead), theirs);
        let Status::WaitingChildren { run, .. } = t.status(lead) else {
            panic!("{:?}", t.status(lead));
        };
        let seen = t.row(lead).version;
        let end = store_common::send(&t.h, lead, Event::Approve { run }, Actor::Web { seen });
        assert!(end.is_err(), "接手的還沒做，統籌不能結束");
    }
}

/// 你按過〔修改方向〕的、不是「時候沒到」的：AI 填了日子也不換，停在〔開始〕。
#[test]
fn only_an_unseen_later_one_is_put_off() {
    let mut t = t("later-redirect");
    let job = t.due();
    t.looked(job, false, None);
    assert!(t.at_start(job));
    t.redirect(job);
    t.looked(job, false, Some(&on(9)));
    assert!(t.at_start(job), "{:?}", t.status(job));
    // 之後按〔開始〕照常開工。
    t.start(job);
    let Status::Running { step: 2, run, .. } = t.status(job) else {
        panic!("{:?}", t.status(job));
    };
    t.give(job, run, &[]);

    // 小事湊成的一批也不換日子。
    t.wrapped(&[("甲", "ai"), ("乙", "ai"), ("丙", "ai")]);
    let batch = t.ticks(4)[0];
    t.looked(batch, false, Some(&on(9)));
    assert!(t.at_start(batch), "{:?}", t.status(batch));
}

/// AI 自己換行寫了跟程式一樣的開頭：整句還是算它說的。
#[test]
fn what_the_ai_wrote_is_never_taken_for_the_program() {
    let mut t = t("later-own-words");
    let job = t.due();
    let mut act = t.look(job, false, None);
    let Some(Said::Gave(gave)) = &mut act.said else {
        panic!("{:?}", act.said);
    };
    gave.start_check.as_mut().unwrap().why = "還是舊的\n沒有另外排一件：在忙".to_string();
    t.h.apply(act).unwrap();
    t.shows(
        job,
        &["AI 看過，說不該自己做：還是舊的 沒有另外排一件：在忙\n"],
    );
}

/// 新的那件開不成：不換日子、停在〔開始〕；之後流程恢復，按〔開始〕照常開工、按〔修改方向〕照常重寫。
#[test]
fn a_failed_put_off_leaves_the_job_to_you() {
    for approve in [true, false] {
        let mut t = t(&format!("later-unpublished-{approve}"));
        let job = t.due();
        t.loose("UPDATE tables SET name = 'gone' WHERE name = 'small-fix'");
        t.looked(job, false, Some(&on(9)));
        assert!(t.at_start(job), "{:?}", t.status(job));
        t.shows(job, &["AI 看過，說不該自己做：後台還是舊的店名頁"]);
        t.loose("UPDATE tables SET name = 'small-fix' WHERE name = 'gone'");
        if approve {
            t.start(job);
        } else {
            t.redirect(job);
        }
        let step = if approve { 2 } else { 0 };
        let status = t.status(job);
        assert!(
            matches!(status, Status::Running { step: s, .. } if s == step),
            "{approve}：{status:?}"
        );
    }
}

/// 因為工作 1 在做而劃掉的，工作 1 放棄或併進別件：還在收尾的來源放回清單、留給你；
/// 已經結束的、換掉的舊清單、還沒走到收尾的都不動。放棄的那件列得出還劃著的。
#[test]
fn a_dropped_job_gives_back_what_it_was_doing() {
    for merge in [false, true] {
        let mut t = t(&format!("given-back-{merge}"));
        let (busy, into) = (t.busy(), t.busy());
        let keep = || item("要你", "you");
        let wraps = t.left(vec![taken("重複的", busy), keep()]);
        // 過期的順手填了是哪件；你自己劃掉的「有人在做」。
        let stale = SaidLeftover {
            by_job: Some(busy),
            ..item("過期的", "drop")
        };
        let yours = t.left(vec![stale, taken("你劃的", 99), keep()]);
        let mine = t.reader().leftovers(yours).unwrap()[1].id;
        t.loose(&format!(
            "UPDATE leftovers SET by_job = {busy} WHERE id = {mine}"
        ));
        let settle = SettleAct {
            item: mine,
            how: SettleHow::Dropped {
                why: words("不用")
            },
            said: None,
            by: By::Cli,
        };
        t.h.settle(settle).unwrap();
        let over = t.left(vec![taken("結束的", busy)]);
        assert_eq!(t.status(over), Status::Done);
        // 重做過交接：舊的那份也劃掉過同一件。`stopped` 停在交接沒過。
        let failed = |job: JobId, list: Vec<SaidLeftover>| {
            let gave = Gave {
                leftovers: Some(list),
                prevent: Some(Box::new(store_common::no_lesson())),
                ..Gave::default()
            };
            let reason = "寫不完".to_string();
            let act = Act::new(job, Event::Failed { run: 1, reason }, Actor::Program);
            let said = Some(Said::Gave(gave));
            t.h.apply(Act { said, ..act }).unwrap().job.last_run
        };
        let (again, stopped) = (t.busy(), t.busy());
        let run = failed(again, vec![taken("舊份的", busy)]);
        failed(stopped, vec![taken("沒走到的", busy)]);
        let retry = Act::new(again, Event::Retry { run }, Actor::Program);
        let run = t.h.apply(retry).unwrap().job.last_run;
        t.give(again, run, &[("新份的", "you")]);

        assert!(!show(&t.db, busy).contains("因為這件在做"), "還在做的不印");
        let why = if merge {
            let seen = t.row(busy).version;
            move_to(&t.h, busy, Move::MergeInto { into }, Actor::Web { seen }).unwrap();
            format!("本來工作 {busy} 在做，它併進工作 {into} 了")
        } else {
            t.drop(busy);
            format!("本來工作 {busy} 在做，它放棄了")
        };
        t.shows(wraps, &["1 要你決定：重複的", &why, "還有 2 件"]);
        assert!(t.ticks(3).is_empty(), "不會被自動開走");
        let conn = rusqlite::Connection::open(&t.db).unwrap();
        let sql = "SELECT yours FROM leftovers WHERE id = 1";
        let kept: bool = conn.query_row(sql, [], |r| r.get(0)).unwrap();
        assert!(kept, "要記成留給你的");
        for (job, what) in [
            (yours, "過期的"),
            (yours, "你劃的"),
            (over, "結束的"),
            (again, "舊份的"),
            (stopped, "沒走到的"),
        ] {
            t.shows(job, &[&format!("劃掉了：{what}")]);
        }
        assert_eq!(t.status(over), Status::Done);
        let said = t.shows(
            busy,
            &[&format!(
                "因為這件在做而劃掉的：6「結束的」（工作 {over} 剩下的）；要拿回來："
            )],
        );
        assert!(
            !said.contains("重複的") && !said.contains("舊份的"),
            "{said}"
        );
    }
}

/// 日子讀成那天早上九點（台北）；沒有那一天、寫法不對的都不收。
#[test]
fn a_day_is_that_morning_or_nothing() {
    // 2026-12-24 01:00 UTC 是台北早上九點。
    assert_eq!(morning("2026-12-24"), Some(1_798_074_000_000));
    assert!(morning("2028-02-29").is_some());
    for bad in [
        "2027-02-29",
        "2027-02-30",
        "2027-13-01",
        "2027-00-10",
        "2027-1-5",
        "2027/01/05",
        "明天",
        "",
        "2027-01-05T09:00",
        "+2027-01-05",
        "99999999999-01-01",
    ] {
        assert_eq!(morning(bad), None, "{bad}");
    }
}

/// 沒有那一天的日子就算直接送進來（工人那層先擋掉了），也不會馬上開始、一直重看；AI 寫的句號不會印成兩個。
#[test]
fn a_bad_day_never_starts_at_once() {
    let mut t = t("later-bad-day");
    let job = t.due();
    t.looked(job, false, Some("2027-02-30"));
    assert_eq!(t.row(3).not_before, Some(nine(1)));
    let from = t.left(vec![later("改店名", None, Some("2027-02-30"))]);
    assert!(t.ticks(2).is_empty());
    t.shows(from, &["沒寫在等什麼，交給你看"]);

    let dotted = SaidLeftover {
        why: "會看錯。".to_string(),
        advice: "照改。".to_string(),
        kind_why: "後台還沒上線。".to_string(),
        ..later("有句號", None, Some(&on(-1)))
    };
    t.left(vec![dotted]);
    let job = t.ticks(2)[0];
    t.looked(job, false, Some(&on(9)));
    let said = show(&t.db, t.row(job).merged_into.unwrap());
    assert!(!said.contains("。。"), "{said}");
}

/// 你對等著的那件說的話、自己選過的答案，讀過沒讀過都帶到接手的那件，當成還沒送到（下一次叫 AI 會寫進題目）；
/// 照說的先後排，到期照預設的題、沿用你之前選的題不帶（沿用後又改選的帶）。再往後排一次也都還在、不重複。
#[test]
fn what_you_said_goes_along() {
    let mut t = t("later-chat");
    let job = t.due();
    t.loose(&format!(
        "INSERT INTO chat (job_id, who, text, at, run, delivered_at) VALUES
         ({job}, 'you', '英文的也改', 1, 1, 2), ({job}, 'you', '還沒讀到的', 3, NULL, NULL), (1, 'you', '對別件說的', 4, NULL, NULL);
         INSERT INTO chat (job_id, who, text, at, run, seq) VALUES ({job}, 'ai', '好', 2, 1, 1);
         INSERT INTO questions (job_id, run, question, default_answer, undoable, asked_at, options, answer, answered_as, answered_at) VALUES
         ({job}, 1, '店名用哪一個？', 'old', 1, 1, '{ASKED}', 'new', 'chosen', 2),
         ({job}, 1, '沒回的那題', 'old', 1, 1, '{ASKED}', 'old', 'default', 2);
         INSERT INTO questions (job_id, run, question, default_answer, undoable, asked_at, options, answer, answered_as, answered_at, kept_from, was)
         SELECT {job}, 1, '沿用的那題', 'old', 1, 1, '{ASKED}', 'new', 'chosen', 2, min(id), NULL FROM questions WHERE job_id = {job};
         INSERT INTO questions (job_id, run, question, default_answer, undoable, asked_at, options, answer, answered_as, answered_at, kept_from, was)
         SELECT {job}, 1, '沿用後改選的', 'old', 1, 1, '{ASKED}', 'new', 'chosen', 5, min(id), 'old' FROM questions WHERE job_id = {job};"
    ));
    // 沿用你之前選的不算你又說了一次，不帶；沿用之後你又改選的照帶（拿掉 `answers_of` 排除沿用那句會紅）。
    let want = [
        ("英文的也改", 1, None),
        ("回答過「店名用哪一個？」：選「新店名」", 2, None),
        ("還沒讀到的", 3, None),
        ("回答過「沿用後改選的」：選「新店名」", 5, None),
    ];
    let carried = |t: &T, job| {
        let rows = t.reader().chat_of(job).unwrap();
        let rows: Vec<_> = (rows.iter())
            .map(|c| (c.text.as_str(), c.at, c.delivered_at))
            .collect();
        assert_eq!(rows, want, "工作 {job}");
    };
    t.looked(job, false, Some(&on(9)));
    carried(&t, 3);
    assert_eq!(t.until(nine(9)), [3]);
    t.looked(3, false, Some(&on(20)));
    carried(&t, 4);
}

/// 真的派工單、題目、收結果：換日子那一刻下一格的 AI 沒被叫起來，舊的那件排進收尾（刪它的資料夾）。
#[test]
fn the_real_path_puts_it_off_without_starting_the_next_step() {
    let (past, next) = (on(-1), on(7));
    let mut f: Flow = flow("later-real", move |o| {
        let mut form = full(o);
        if o.check_first {
            form["start_check"] =
                serde_json::json!({"go": false, "why": "後台還沒看到", "look_on": next});
        }
        if o.job == 1 && o.step_name == "handoff" {
            form["leftovers"] = serde_json::json!([{"what": "改店名", "why": "寫錯", "kind": "later",
                "kind_why": "後台還沒上線", "advice": "上線後改", "look_on": past}]);
        }
        Answer::passed(form)
    });
    // 寫要改什麼之後多一格（正式那份是查用詞）：換日子那一刻工作正要跑它。
    let gate = "[[step]]\nid = \"start-ok\"";
    let mid = "[[step]]\nid = \"mid\"\nkind = \"ai\"\nprompt = \"p/a.md\"\n";
    let publish = Publish {
        snapshot: snapshot_of(
            &SMALL.replacen(gate, &format!("{mid}{gate}"), 1),
            "做一件事",
        ),
        trial: false,
        why: words("改版"),
    };
    f.h.publish_table(publish, By::Cli).unwrap();
    f.h.set_project(project(), By::Cli).unwrap();
    mark_checked(&f.db, "foreman");
    f.open(WRAP, &|_| Ok("做一件事".to_string()), &[], Brief::default());
    f.until_it_stops(1);
    for _ in 0..12 {
        f.tick_after(1_000);
    }
    let asked = f.asked("brief", 1);
    for want in ["時候沒到，在等：後台還沒上線", "先查它在等的事發生了沒"]
    {
        assert!(asked.contains(want), "題目少了「{want}」：{asked}");
    }
    assert_eq!((f.times("brief"), f.times("mid")), (1, 0));
    assert_eq!(
        (f.status(2), f.row(2).merged_into),
        (Status::Cancelled, Some(3))
    );
    assert_eq!(f.status(3), Status::Pending);
    let tidies = f.sql("SELECT job_id FROM tidies WHERE job_id = 2");
    assert_eq!(tidies, ["2"], "資料夾有排進收尾");
    // 等的時候你說了一句；到了那天（寫入那邊的時鐘不走，直接把日子改成過去的），題目裡看得到是哪天說的。
    let db = rusqlite::Connection::open(&f.db).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    db.execute_batch(&format!(
        "INSERT INTO chat (job_id, who, text, at) VALUES (3, 'you', '英文的也改', {});
         UPDATE jobs SET not_before = 1, version = version + 1 WHERE id = 3",
        NOW - DAY
    ))
    .unwrap();
    for _ in 0..3 {
        f.tick_after(1_000);
    }
    let asked = f.sys.asked.borrow();
    let briefs: Vec<_> = asked.iter().filter(|(s, ..)| s == "brief").collect();
    assert_eq!(briefs.len(), 2);
    let text = &briefs[1].2;
    assert!(text.contains("\n- （12/8 說的）英文的也改\n"), "{text}");
}

/// 等的那件「時候沒到」被程式往後排成另一件：在等它的放棄再接回，等的是新的那件，不會說它放棄了。
#[test]
fn a_wait_on_one_put_off_comes_back_on_the_new_one() {
    let mut t = t("later-wait-back");
    let job = t.due();
    let new = NewJob {
        project: "foreman".to_string(),
        snapshot: snapshot_of(WRAP, "做一件事"),
        given: Default::default(),
        opening: Opening::ThisWeek,
        ..store_common::new_job("上線後改首頁")
    };
    let waiting = t.h.open_job(new).unwrap();
    let seen = t.row(waiting).version;
    let set = WaitWrite::Set {
        job: waiting,
        on: WaitOn::Job(job),
        seen,
    };
    t.h.wait(set).unwrap();
    t.looked(job, false, Some(&on(9)));
    let new = t.row(job).merged_into.unwrap();
    let on_now = |t: &T| t.reader().wait_of(waiting).unwrap().map(|w| w.on);
    assert_eq!(on_now(&t), Some(WaitOn::Job(new)));
    t.drop(waiting);
    let actor = Actor::Web {
        seen: t.row(waiting).version,
    };
    let act = ReopenAct {
        job: waiting,
        actor,
    };
    let got = t.h.reopen(act).unwrap();
    assert!(
        matches!(&got, Reopening::Done(d) if d.job == waiting),
        "{got:?}"
    );
    assert_eq!(on_now(&t), Some(WaitOn::Job(new)));
}
