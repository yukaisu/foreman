//! 小事清單：AI 做得了的剩事收進來、認同一件、湊成一批、逐件交代、放棄與放回。
//!
//! 邊界：資料檔、巡查、指令是真的；沒有工人，AI 交什麼由測試直接送。
//! 保護不到：真的 AI 認不認得出同一件（`claude_real.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod leftovers_common;
mod store_common;

use foreman::store::said::{Gave, Said, SaidLeftover};
use foreman::store::{Act, Actor, ChoreRow, JobId};
use foreman_core::decide::Status;
use leftovers_common::*;
use store_common::{drop_job, passed};

const DAY: i64 = 86_400_000;

fn same(what: &str, kind: &str, chore: i64) -> SaidLeftover {
    SaidLeftover {
        same_as: Some(chore),
        ..item(what, kind)
    }
}

impl T {
    fn list(&self) -> Vec<ChoreRow> {
        self.reader().chores(self.now).unwrap()
    }

    fn sql(&self, sql: &str) -> Vec<String> {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let mut stmt = conn.prepare(sql).unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    fn states(&self) -> String {
        self.sql("SELECT state FROM chores ORDER BY id").join(" ")
    }

    /// 開出來的一批按〔開始〕、走到交接，交 `list` 與做完、沒動手的號。
    fn hand_over(&self, job: JobId, list: Vec<SaidLeftover>, done: &[i64], skipped: &[i64]) {
        self.written(job);
        self.start(job);
        let Status::Running { run, .. } = self.status(job) else {
            panic!("{:?}", self.status(job));
        };
        let gave = Gave {
            leftovers: Some(list),
            chores_done: done.to_vec(),
            chores_skipped: skipped.to_vec(),
            ..Gave::default()
        };
        let said = Some(Said::Gave(gave));
        let act = Act::new(job, passed(run, None), Actor::Program);
        self.h.apply(Act { said, ..act }).unwrap();
    }
}

/// 兩件不開、來源照樣結束；第三件進來才開一批，停在〔開始〕、專案設了不用等也停。
#[test]
fn three_make_one_batch_that_waits_for_you() {
    let mut t = t("list-three");
    let from = t.wrapped(&[("甲", "ai"), ("乙", "ai")]);
    auto_on(&t.db);
    assert!(t.ticks(5).is_empty());
    assert_eq!(t.status(from), Status::Done);
    t.shows(from, &["在小事清單第 1 件：甲", "在小事清單第 2 件：乙"]);
    assert!(t.list()[0].status.starts_with("等湊滿三件，或放滿三天（"));
    let other = SaidLeftover {
        other_project: Some("別的".to_string()),
        ..item("別處的檔", "ai")
    };
    let from = t.left(vec![item("丙", "ai"), other]);
    assert_eq!(t.ticks(3), [3], "給使用者的那件不擋");
    t.shows(from, &["要改的檔在別的專案（別的），交給你看"]);
    assert_eq!(t.row(3).title, "一次清掉 3 件小事");
    assert_eq!(t.states(), "batch batch batch");
    t.written(3);
    assert!(t.at_start(3));
}

/// 標了同一件只留一筆、列得出兩個來源；標錯的當新的一筆。
#[test]
fn the_same_thing_is_kept_once() {
    let mut t = t("list-same");
    t.wrapped(&[("甲", "ai")]);
    t.ticks(1);
    t.left(vec![same("也是甲", "ai", 1), same("乙", "ai", 99)]);
    t.ticks(3);
    let all: Vec<_> = (t.list().into_iter()).map(|c| (c.what, c.from)).collect();
    let want = [("甲", "工作 1、工作 2"), ("乙", "工作 2")];
    assert_eq!(all, want.map(|(a, b)| (a.to_string(), b.to_string())));
}

/// 只有一件也在放滿三天時開；一批最多五件，同專案一次一批。
#[test]
fn three_days_or_five_at_most() {
    let mut t = t("list-days");
    t.wrapped(&[("甲", "ai")]);
    t.ticks(1);
    assert!(t.tick_after(3 * DAY - 60_000).opened.is_empty());
    assert_eq!(t.tick_after(60_000).opened, [2]);
    let seven = ["1", "2", "3", "4", "5", "6", "7"].map(|w| (w, "ai"));
    t.wrapped(&seven);
    assert!(t.ticks(9).is_empty(), "前一批還沒合併");
    assert_eq!(t.list()[1].status, "等前一批合併：工作 2");
    t.hand_over(2, Vec::new(), &[1], &[]);
    assert_eq!(t.ticks(2), [4]);
    assert_eq!(t.states(), "done batch batch batch batch batch open open");
}

/// 沒做成的放回清單，連兩次才交給使用者；交接沒交代的放回；做完的清掉。
#[test]
fn what_was_not_done_comes_back_once() {
    let mut t = t("list-failed");
    t.wrapped(&[("甲", "ai"), ("乙", "ai"), ("丙", "ai")]);
    assert_eq!(t.ticks(4), [2]);
    t.hand_over(2, vec![same("甲", "ai", 1), item("新的", "ai")], &[2], &[]);
    assert_eq!(
        t.states(),
        "open done batch",
        "新的那件收進清單前，這一批還沒結束"
    );
    assert!(t.ticks(10).is_empty(), "放回來的不會馬上又開");
    assert_eq!(
        t.states(),
        "open done open open",
        "沒交代的放回來，新冒出來的照樣進清單"
    );
    assert_eq!(t.tick_after(3 * DAY).opened, [3]);
    t.hand_over(3, vec![same("甲", "ai", 1)], &[3, 4], &[]);
    assert_eq!(t.states(), "yours done done done");
    t.shows(3, &["試了兩次沒做成，交給你看"]);
    assert!(t.ticks(5).is_empty());
}

/// 按〔開始〕前放棄：裡面的都不做。
#[test]
fn dropped_before_it_starts_is_not_done() {
    let mut t = t("list-drop");
    t.wrapped(&[("甲", "ai"), ("乙", "ai"), ("丙", "ai")]);
    assert_eq!(t.ticks(4), [2]);
    let seen = t.row(2).version;
    drop_job(&t.h, 2, "不做", Actor::Cli { seen }).unwrap();
    assert_eq!(t.states(), "dropped dropped dropped");
    assert!(t.tick_after(4 * DAY).opened.is_empty());
}
