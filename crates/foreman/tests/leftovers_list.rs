//! 小事清單：AI 做得了的剩事收進來、認同一件、湊成一批、逐件交代、放棄與放回。
//!
//! 邊界：資料檔、巡查、指令是真的；沒有工人，AI 交什麼由測試直接送。
//! 保護不到：真的 AI 認不認得出同一件（`claude_real.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod leftovers_common;
mod store_common;

use engine_common::Point;
use foreman::store::read::Reader;
use foreman::store::said::SaidLeftover;
use foreman::store::{
    Actor, By, ChoreDrop, ChoreRow, JobId, LeftoverDone, LeftoverWrite, Move, SettleAct, SettleHow,
    StoreError, SwitchAct, SwitchHow, TakeBackAct,
};
use foreman_core::decide::{Event, NOT_MERGED, Status};
use leftovers_common::*;
use std::process::Command;
use store_common::{NOW, drop_job, move_to, passed, send};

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

    /// 每一批每一件怎麼交代的：「2/1 failed」。
    fn results(&self) -> Vec<String> {
        self.sql(
            "SELECT job_id || '/' || chore_id || ' ' || coalesce(result, '-') FROM chore_batches ORDER BY 1",
        )
    }

    /// 按過〔開始〕、合併了，正在交接。
    fn begin(&self, job: JobId) {
        self.checked(job, 1, None);
        self.start(job);
        let Status::Running { run, .. } = self.status(job) else {
            panic!("{:?}", self.status(job));
        };
        send(&self.h, job, passed(run, None), Actor::Program).unwrap();
        assert!(matches!(self.status(job), Status::Running { step: 3, .. }));
    }

    fn run(&self, job: JobId) -> u64 {
        self.status(job).run().unwrap()
    }

    /// 停在收尾的那件退回交接重做、再交一次。`to` 是剛發布的第幾版。
    fn again(&self, job: JobId, to: i64, list: Vec<SaidLeftover>, done: &[i64], skipped: &[i64]) {
        self.publish(&merging().replace(
            "title = \"收尾\"\nask",
            &format!("title = \"收尾{to}\"\nask"),
        ));
        let act = SwitchAct {
            job,
            to,
            how: SwitchHow::MoveBack {
                to: "handoff".to_string(),
            },
            why: words("重寫交接"),
            seen: self.row(job).version,
            by: By::Cli,
        };
        self.h.switch_table(act).unwrap();
        self.accounts(job, self.run(job), list, done, skipped);
    }

    fn done(&self, item: i64) {
        let how = SettleHow::Done {
            how: words("好了")
        };
        let (said, by) = (None, By::Cli);
        let act = SettleAct {
            item,
            how,
            said,
            by,
        };
        self.h.settle(act).unwrap();
    }

    /// 工作 `job` 的第 `n` 件拿不回來，回不收的原因。
    fn no_take_back(&self, job: JobId, n: usize) -> String {
        let act = TakeBackAct {
            item: self.reader().leftovers(job).unwrap()[n].id,
            why: words("還是要"),
            by: By::Cli,
        };
        self.h.take_back(act).unwrap_err().to_string()
    }

    fn drop_it(&self, job: JobId) {
        let seen = self.row(job).version;
        drop_job(&self.h, job, "不做", Actor::Cli { seen }).unwrap();
    }

    fn states(&self) -> String {
        self.sql("SELECT state FROM chores ORDER BY id").join(" ")
    }
}

/// 小修的縮小版，按〔開始〕鎖住完成條件、交接之前有合併那格。
fn merging() -> String {
    let handoff = "[[step]]\nid = \"handoff\"";
    let merge = "[[step]]\nid = \"merge\"\nkind = \"program\"\naction = \"merge\"\n";
    small_with_criteria().replacen(handoff, &format!("{merge}{handoff}"), 1)
}

const THREE: [(&str, &str); 3] = [("甲", "ai"), ("乙", "ai"), ("丙", "ai")];

/// 工作 1 交了三件，湊成一批是工作 2，停在第一格。
fn batch(name: &str) -> T {
    let mut t = bare(name);
    t.publish(&merging());
    t.wrapped(&THREE);
    assert_eq!(t.ticks(4), [2]);
    t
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
    let day = foreman::taipei::day(NOW + 3 * DAY);
    let waits = format!("等湊滿三件，或放滿三天（{day}）");
    assert_eq!(t.list()[0].status, waits);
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
/// 開工後放棄：放回清單、不會馬上又開；第二次就不再做。各一次沒做成、一次放棄的還在清單上。
#[test]
fn dropped_after_it_starts_comes_back_once() {
    let mut t = batch("list-abandon");
    t.begin(2);
    t.drop_it(2);
    assert_eq!(t.states(), "open open open");
    assert!(t.ticks(10).is_empty(), "放回來的不會馬上又開");
    assert_eq!(t.tick_after(3 * DAY).opened, [3]);
    t.begin(3);
    t.accounts(
        3,
        t.run(3),
        vec![same("甲", "ai", 1), item("要選", "you")],
        &[],
        &[],
    );
    assert_eq!(
        t.states(),
        "open batch batch",
        "一次放棄、一次沒做成，還能再試"
    );
    // 停在收尾、還有一件要使用者處理：處理完才結束，沒交代的放回清單。
    assert!(t.ticks(2).is_empty());
    let last = t.reader().leftovers(3).unwrap()[1].id;
    t.done(last);
    assert_eq!(t.status(3), Status::Done);
    assert_eq!(t.states(), "open open open");
    assert_eq!(t.tick_after(3 * DAY).opened, [4]);
    t.begin(4);
    t.drop_it(4);
    assert_eq!(t.states(), "dropped dropped dropped");
    assert_eq!(t.sql("SELECT DISTINCT how FROM chores"), ["放棄了兩次"]);
    assert!(t.tick_after(4 * DAY).opened.is_empty());
}

/// 清單上另有三件新的時，開工後放棄一批：剛放回來的不會被拿去補滿下一批，放滿三天才再開。
#[test]
fn what_just_came_back_does_not_fill_the_next_batch() {
    let mut t = batch("list-refill");
    t.begin(2);
    t.wrapped(&[("丁", "ai"), ("戊", "ai"), ("己", "ai")]);
    assert!(t.ticks(4).is_empty(), "前一批還沒合併");
    t.drop_it(2);
    let day = foreman::taipei::day(t.now + 3 * DAY);
    let waits = format!("放回來的，放滿三天（{day}）再開");
    assert_eq!(t.list()[0].status, waits);
    assert_eq!(t.ticks(5), [4]);
    assert_eq!(t.states(), "open open open batch batch batch");
}

/// 一次交四件：還沒收完就不開，四件進同一批。
#[test]
fn it_waits_until_everything_is_collected() {
    let mut t = t("list-four");
    t.wrapped(&[THREE[0], THREE[1], THREE[2], ("丁", "ai")]);
    assert!(t.ticks(3).is_empty());
    assert_eq!(t.list()[0].status, "等工作 1 的小事都收進來");
    assert_eq!(t.ticks(1), [2]);
    assert_eq!(t.states(), "batch batch batch batch");
}

/// 併進別件：裡面的跟著那件走，不放回清單。
#[test]
fn merged_into_another_job_leaves_the_list() {
    let t = batch("list-into");
    t.begin(2);
    move_to(&t.h, 2, Move::MergeInto { into: 1 }, Actor::Program).unwrap();
    assert_eq!(t.states(), "dropped dropped dropped");
    assert_eq!(t.sql("SELECT DISTINCT how FROM chores"), ["併進工作 1"]);
}

/// 交接說做完了、GitHub 上其實沒合併而放棄：說做完的不算數，一起放回清單。
#[test]
fn not_merged_means_nothing_was_done() {
    let mut t = bare("list-unmerged");
    t.publish(&merging());
    t.wrapped(&[THREE[0], THREE[1], THREE[2], ("丁", "ai")]);
    assert_eq!(t.ticks(5), [2]);
    t.begin(2);
    t.accounts(2, t.run(2), vec![same("丁", "you", 4)], &[1, 2], &[3]);
    assert_eq!(t.states(), "done done open yours");
    // 收尾問過 GitHub 才知道沒合：直接把狀態寫成停在那裡。
    let tidy = "[[step]]\nid = \"cleanup\"\nkind = \"program\"\naction = \"cleanup\"\n";
    let wrap = "[[step]]\nid = \"wrap-up\"";
    t.publish(&merging().replacen(wrap, &format!("{tidy}{wrap}"), 1));
    let how = SwitchHow::MoveBack {
        to: "cleanup".to_string(),
    };
    let act = SwitchAct {
        job: 2,
        to: 2,
        how,
        why: words("再收一次"),
        seen: t.row(2).version,
        by: By::Cli,
    };
    t.h.switch_table(act).unwrap();
    let (run, reason) = (t.run(2), format!("{NOT_MERGED}：PR #1 還開著"));
    send(&t.h, 2, Event::Broken { run, reason }, Actor::Program).unwrap();
    t.drop_it(2);
    assert_eq!(
        t.states(),
        "open open open open",
        "交給使用者、還沒處理的也放回"
    );
    let want = [
        "2/1 abandoned",
        "2/2 abandoned",
        "2/3 skipped",
        "2/4 abandoned",
    ];
    assert_eq!(t.results(), want);
    // 已經在清單上了，劃掉的那件再拿回來會變兩件。
    assert!(t.no_take_back(2, 0).contains("在小事清單第 4 件"));
    // 下一批做完了，一樣拿不回來：會再做一次做完的事。
    assert_eq!(t.tick_after(3 * DAY).opened, [3]);
    t.begin(3);
    t.accounts(3, t.run(3), Vec::new(), &[1, 2, 3, 4], &[]);
    assert!(
        t.no_take_back(2, 0)
            .contains("第 4 件已經清掉了（工作 3 做完了）")
    );
}

/// 〔跳過〕交接：沒有人交代過，工作結束時全部放回清單，不算試過。
#[test]
fn a_skipped_handoff_puts_everything_back() {
    let t = batch("list-skip");
    t.begin(2);
    let (run, reason) = (t.run(2), "逾時".to_string());
    send(&t.h, 2, Event::Broken { run, reason }, Actor::Program).unwrap();
    let (run, seen) = (t.run(2), t.row(2).version);
    send(&t.h, 2, Event::SkipAfterMerge { run }, Actor::Web { seen }).unwrap();
    assert_eq!(t.states(), "batch batch batch", "還停在收尾");
    let left = t.reader().leftovers(2).unwrap()[0].id;
    t.done(left);
    assert_eq!(t.status(2), Status::Done);
    assert_eq!(t.states(), "open open open");
    assert_eq!(t.results(), ["2/1 skipped", "2/2 skipped", "2/3 skipped"]);
}

/// 重做交接：從頭算，沒做成的不會多算一次；改說做完的照新的。已經進了更新一批的不動。
#[test]
fn redoing_the_handoff_counts_once_and_spares_a_newer_batch() {
    let mut t = batch("list-redo");
    t.begin(2);
    let you = || item("要選", "you");
    let failed = || vec![same("甲", "ai", 1), you()];
    t.accounts(2, t.run(2), failed(), &[2], &[3]);
    for to in [2, 3] {
        t.again(2, to, failed(), &[2], &[3]);
        assert_eq!(t.states(), "open done open");
        assert_eq!(t.results(), ["2/1 failed", "2/2 done", "2/3 skipped"]);
    }
    t.again(2, 4, vec![you()], &[1, 2], &[3]);
    assert_eq!(t.states(), "done done open");
    t.again(2, 5, failed(), &[2], &[3]);

    // 停在收尾不擋下一批；工作 3 裝走了放回來的兩件，工作 2 再重做只動得到它自己那件。
    assert_eq!(t.tick_after(3 * DAY).opened, [3]);
    assert_eq!(t.states(), "batch done batch");
    t.again(2, 6, vec![same("乙", "drop", 2), you()], &[1, 3], &[]);
    assert_eq!(t.states(), "batch dropped batch");
    let all = ["2/1 failed", "2/2 dropped", "2/3 skipped", "3/1 -", "3/3 -"];
    assert_eq!(t.results(), all);
}

/// 逐件交代的其他幾種：不用做、要使用者決定、這次沒動手；同一號寫在好幾處，剩事優先、再來是沒動手的。
#[test]
fn each_answer_lands_where_it_should() {
    let mut t = batch("list-answers");
    t.begin(2);
    let theirs = SaidLeftover {
        other_project: Some("別的".to_string()),
        ..same("丙", "ai", 3)
    };
    let list = vec![same("甲", "drop", 1), same("乙", "you", 2), theirs];
    t.accounts(2, t.run(2), list, &[1, 2, 3], &[1, 2, 3]);
    assert_eq!(t.states(), "dropped yours yours");
    assert_eq!(t.results(), ["2/1 dropped", "2/2 yours", "2/3 yours"]);
    t.shows(2, &["要你決定：乙", "要改的檔在別的專案（別的），交給你看"]);
    assert!(t.ticks(3).is_empty() && t.list().is_empty());
    // 交給使用者的還沒了結，來源那邊不寫清掉了。
    t.shows(
        1,
        &["小事清單第 2 件已經交給你處理（工作 2 交給使用者了）：乙"],
    );
    let no = t.no_take_back(1, 1);
    assert!(no.contains("；在那件工作處理就好"), "{no}");

    let mut t = batch("list-both");
    t.begin(2);
    t.accounts(2, t.run(2), Vec::new(), &[1, 2, 3], &[3]);
    assert_eq!(t.states(), "done done open");
    assert!(t.ticks(10).is_empty());
    // 沒動手的不算試過：再兩次沒做成才交給使用者。
    for (job, want) in [(3, "done done open"), (4, "done done yours")] {
        assert_eq!(t.tick_after(3 * DAY).opened, [job]);
        t.begin(job);
        t.accounts(job, t.run(job), vec![same("丙", "ai", 3)], &[], &[]);
        assert_eq!(t.states(), want);
    }
}

/// 一批本身是第二層：沒做成的照樣放回清單，多跑幾輪不變；新冒出來的事才留給使用者。
#[test]
fn a_second_layer_batch_still_puts_back_what_it_could_not_do() {
    let mut t = batch("list-layer");
    t.begin(2);
    let list = THREE.map(|(what, kind)| item(what, kind)).to_vec();
    t.accounts(2, t.run(2), list, &[1, 2, 3], &[]);
    assert_eq!(t.ticks(4), [3]);
    t.begin(3);
    // 別件報的一件，這一批也看到：不是新的事，掛上去就好。
    t.wrapped_in("foreman", &[("早就在清單上的", "ai")]);
    t.ticks(2);
    let list = vec![
        same("甲", "ai", 4),
        item("又冒出來的", "ai"),
        same("也看到了", "ai", 7),
    ];
    t.accounts(3, t.run(3), list, &[5, 6], &[]);
    for _ in 0..3 {
        assert!(t.ticks(3).is_empty());
        assert_eq!(t.states(), "done done done open done done open");
        let said = t.shows(3, &["在小事清單第 7 件：也看到了", "AI 做得了：又冒出來的"]);
        assert_eq!(said.matches("第 2 層，交給你看").count(), 1, "{said}");
    }
}

/// 同專案還有工作正在交接、或收進來還沒收完，先不開：幾乎同時報的同一件事才會進同一批。別的專案不擋。
#[test]
fn it_waits_for_jobs_that_are_handing_over() {
    let mut t = t("list-wait");
    let late = t.busy_in("foreman");
    t.busy_in("別的");
    t.left(THREE.map(|(what, kind)| item(what, kind)).to_vec());
    assert!(t.ticks(6).is_empty());
    assert_eq!(t.list()[0].status, "等工作 1 交接完");
    t.give(late, 1, &[("甲的另一種說法", "ai")]);
    assert_eq!(t.ticks(1), [4]);
    assert_eq!(t.states(), "batch batch batch batch");
}

/// 填成自己的專案當沒填，照樣收進清單。
#[test]
fn naming_its_own_project_changes_nothing() {
    let mut t = t("list-own");
    let own = SaidLeftover {
        other_project: Some(" foreman ".to_string()),
        ..item("甲", "ai")
    };
    t.left(vec![own]);
    t.ticks(1);
    assert_eq!(t.states(), "open");
}

/// 砍在收進清單、開一批的前後：重開都剛好收一次、開一批。
#[test]
fn a_kill_never_lists_or_opens_twice() {
    for point in [Point::BeforeLeftover, Point::AfterLeftover] {
        // 前三次寫入各收一件，第四次開一批。
        for nth in 1..=4 {
            let mut t = t(&format!("list-kill-{point:?}-{nth}"));
            let from = t.wrapped(&THREE);
            t.engine = engine(&t.dir, &t.h, Some((point, nth)));
            let mut died = false;
            for _ in 0..nth {
                t.now += 1_000;
                t.clock.set(t.now);
                died = match t.engine.tick(t.now) {
                    Ok(report) => !report.errors.is_empty(),
                    Err(_) => true,
                };
            }
            assert!(died, "{point:?} {nth}：沒砍到");
            t.engine = engine(&t.dir, &t.h, None);
            t.ticks(8);
            assert_eq!(t.states(), "batch batch batch", "{point:?} {nth}");
            assert_eq!(t.results(), ["2/1 -", "2/2 -", "2/3 -"]);
            assert_eq!(t.status(from), Status::Done);
            assert!(t.reader().job(3).unwrap().is_none());
        }
    }
}

/// 小修的步驟表沒發布：一件都不動、清單寫出原因，十分鐘後再試。
#[test]
fn a_batch_that_cannot_open_says_why_and_recovers() {
    let mut t = bare("list-unpublished");
    t.wrapped(&THREE);
    assert!(t.ticks(6).is_empty());
    let why = "還沒開成一批：小修的步驟表（small-fix）還沒發布";
    assert_eq!(t.list()[0].status, why);
    assert_eq!(t.states(), "open open open");
    t.publish(SMALL);
    assert!(t.tick_after(9 * MINUTE).opened.is_empty());
    assert_eq!(t.tick_after(MINUTE).opened, [2]);
    // 寫入那一刻自己再查一次：前一批還沒合併就不開。
    let project = "foreman".to_string();
    let done = t.h.leftover(LeftoverWrite::Batch { project }).unwrap();
    assert_eq!(done, LeftoverDone::NotNow);
}

/// 收進清單的、放回清單的都不能〔拿回來〕：拿回來會變兩件。
#[test]
fn what_is_on_the_list_cannot_be_taken_back() {
    let t = batch("list-back");
    t.begin(2);
    t.accounts(2, t.run(2), vec![same("甲", "ai", 1)], &[2, 3], &[]);
    let back = |job: JobId| t.reader().leftovers(job).unwrap()[0].id;
    for item in [back(1), back(2)] {
        let act = TakeBackAct {
            item,
            why: words("還是要"),
            by: By::Cli,
        };
        let no = t.h.take_back(act).unwrap_err();
        assert!(
            matches!(&no, StoreError::BadLeftover { detail, .. } if detail.starts_with("在小事清單第 1 件")),
            "{no}"
        );
    }
    t.shows(2, &["沒做成：甲（放回小事清單第 1 件"]);
    // 清掉了的，說怎麼清掉的，不叫人等它開成一批。
    t.shows(1, &["小事清單第 2 件已經清掉了（工作 2 做完了）：乙"]);
    let no = t.no_take_back(1, 1);
    let want = "第 2 件已經清掉了（工作 2 做完了），不用拿回來";
    assert!(no.contains(want), "{no}");
    assert!(no.contains("；還要做就另開一件"), "{no}");
}

/// 說明逐件寫號、內容與哪幾件工作碰到；`foreman small list` 照專案印。
#[test]
fn the_story_and_the_command_name_every_item() {
    let list = |t: &T| {
        let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["small", "list", "--db"])
            .arg(&t.db)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let mut t = t("list-story");
    assert_eq!(list(&t), "小事清單是空的\n");
    t.wrapped_in("別的", &[("店名", "ai")]);
    t.wrapped(&[("甲", "ai"), ("乙", "ai")]);
    t.ticks(4);
    t.left(vec![same("甲", "ai", 2), item("丙", "ai")]);
    assert_eq!(t.ticks(3), [4]);
    let about = t.row(4).about.unwrap();
    let want = "\n- 清單 2：甲。為什麼要處理：會看錯。建議：照畫面改。碰到的：工作 2、工作 3\n- 清單 3：乙。";
    assert!(about.contains(want), "{about}");
    // 指令讀真的時鐘，測試的時間早就過了三天。
    let want = "foreman\n  2 甲　工作 2、工作 3　這一批，工作 4\n  3 乙　工作 2　這一批，工作 4\n  4 丙　工作 3　這一批，工作 4\n\
         別的\n  1 店名　工作 1　馬上開成一批\n"
    .to_string();
    assert_eq!(list(&t), want);
    let read = Reader::open(&t.db).unwrap();
    let told = read.chores_to_match(t.now, 1, "foreman").unwrap();
    assert_eq!(told[0], (2, "甲（會看錯）".to_string()));
    assert!(
        read.chores_to_match(t.now, 4, "foreman")
            .unwrap()
            .is_empty()
    );
    assert_eq!(read.chores_in(4).unwrap().len(), 3);
    assert!(read.chores_in(1).unwrap().is_empty());
}

/// 下 `foreman small …`：（結束碼, 印的）。`who` 是誰下的。
fn small(t: &T, args: &[&str], who: &str) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .arg("small")
        .args(args)
        .arg("--db")
        .arg(&t.db)
        .env("FOREMAN_TEST_AS", who)
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].concat();
    (out.status.code(), String::from_utf8(text).unwrap())
}

impl T {
    /// 測試自己拿著寫入權，指令寫不進去，所以直接叫寫入那層。
    fn take_off(&self, chore: i64, why: &str, editor: bool) -> Result<String, String> {
        let why = words(why);
        let act = ChoreDrop { chore, why, editor };
        (self.h.drop_chore(act).map(|d| d.what)).map_err(|e| e.to_string())
    }
}

/// 拿掉清單上的一件：留原因與誰拿的；在一批裡的、清掉了的、沒這個號的不收，什麼都沒改。
#[test]
fn one_can_be_taken_off_the_list() {
    let mut t = batch("list-off");
    t.wrapped(&[("丁", "ai"), ("戊", "ai")]);
    t.ticks(2);
    assert_eq!(t.take_off(4, "下週\n就刪了", true).unwrap(), "丁");
    assert_eq!(t.take_off(5, "不用做", false).unwrap(), "戊");
    assert_eq!(t.states(), "batch batch batch dropped dropped");
    t.shows(
        3,
        &[
            "小事清單第 4 件已經清掉了（編輯器裡的 AI 拿掉：下週 就刪了）：丁",
            "小事清單第 5 件已經清掉了（你用指令拿掉：不用做）：戊",
        ],
    );
    let no = |chore| t.take_off(chore, "不用做", false).unwrap_err();
    let want = "清單 1 在工作 2 那一批裡，在那件的〔開始〕說不要，或等它做完";
    assert_eq!(no(1), want);
    assert_eq!(
        no(4),
        "清單 4 已經清掉了（編輯器裡的 AI 拿掉：下週 就刪了）"
    );
    assert_eq!(no(99), "清單 99 不存在");
    assert_eq!(t.states(), "batch batch batch dropped dropped");
    assert!(t.tick_after(4 * DAY).opened.is_empty());
}

/// 指令：印什麼、誰下的收不收、打錯怎麼說。工作裡的 AI 下的什麼都沒寫。
#[test]
fn the_drop_command_says_what_it_took_and_refuses_a_job_ai() {
    let mut t = t("list-off-cli");
    t.wrapped(&[("甲", "ai"), ("乙", "ai")]);
    t.ticks(2);
    let db = t.dir.join("copy.db");
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    conn.execute("VACUUM INTO ?1", [db.to_str().unwrap()])
        .unwrap();
    t.db = db;
    let drop = ["drop", "1", "--why", "不用做"];
    let (code, said) = small(&t, &drop, "job");
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("工作裡的 AI"), "{said}");
    assert_eq!(t.states(), "open open");
    let (code, said) = small(&t, &drop, "editor");
    let want = "拿掉了：清單 1「甲」（工作 1 碰到的）\n";
    assert_eq!((code, said.as_str()), (Some(0), want));
    let how = t.sql("SELECT how FROM chores WHERE id = 1");
    assert_eq!(how, ["編輯器裡的 AI 拿掉：不用做"]);
    let (code, said) = small(&t, &drop, "person");
    let want = "沒有拿掉：清單 1 已經清掉了（編輯器裡的 AI 拿掉：不用做）\n";
    assert_eq!((code, said.as_str()), (Some(1), want));
    small(&t, &["drop", "--why", "也不用", "2"], "person");
    let how = t.sql("SELECT how FROM chores WHERE id = 2");
    assert_eq!(how, ["你用指令拿掉：也不用"]);
    for bad in [
        &["drop", "1"][..],
        &["drop", "1", "--why", " "],
        &["drop", "甲", "--why", "x"],
        &["drop", "--why", "x"],
        &["list", "--why", "x"],
    ] {
        assert_eq!(small(&t, bad, "person").0, Some(2), "{bad:?}");
    }
}

/// 拿掉之後又報同一件：掛回那一筆、清單不多一筆；題目列得出拿掉過與原因，放久了不再列。
#[test]
fn what_was_taken_off_is_not_done_when_reported_again() {
    let mut t = t("list-off-again");
    t.wrapped(&[("甲", "ai")]);
    t.ticks(1);
    t.take_off(1, "不用做。", false).unwrap();
    let from = t.left(vec![same("也是甲", "ai", 1)]);
    t.ticks(2);
    assert_eq!(t.states(), "dropped");
    assert_eq!(t.status(from), Status::Done);
    t.shows(
        from,
        &["小事清單第 1 件已經清掉了（你用指令拿掉：不用做。）"],
    );
    let told = |now| t.reader().chores_to_match(now, 9, "foreman").unwrap();
    let want = "甲（會看錯）。拿掉過：不用做。又碰到照樣寫這個號，不會再做";
    assert_eq!(told(t.now), [(1, want.to_string())]);
    assert!(told(t.now + 31 * DAY).is_empty());
}

/// 沒做成放回清單、又拿掉的：那一批重寫交接、其實沒合併而放棄，都不會放回清單。
#[test]
fn what_was_taken_off_stays_off_when_its_batch_is_redone() {
    let t = batch("list-off-redo");
    t.begin(2);
    let failed = || vec![same("甲", "ai", 1), item("要選", "you")];
    t.accounts(2, t.run(2), failed(), &[2], &[3]);
    assert_eq!(t.states(), "open done open");
    t.take_off(1, "不用做", false).unwrap();
    t.take_off(3, "不用做", false).unwrap();
    t.again(2, 2, failed(), &[2], &[3]);
    assert_eq!(t.states(), "dropped done dropped");
    let how = t.sql("SELECT DISTINCT how FROM chores WHERE id <> 2");
    assert_eq!(how, ["你用指令拿掉：不用做"]);
    let said = t.shows(2, &["劃掉了：甲（小事清單第 1 件已經拿掉了；程式收的）"]);
    // 只有拿掉之前交的那份舊清單說過放回。
    assert_eq!(said.matches("放回小事清單第 1 件").count(), 1, "{said}");
    // 改說要使用者決定，之後又說其實沒合併：拿掉的不會被放回來。
    t.again(2, 3, vec![same("甲", "you", 1)], &[2], &[3]);
    let tidy = "[[step]]\nid = \"cleanup\"\nkind = \"program\"\naction = \"cleanup\"\n";
    let wrap = "[[step]]\nid = \"wrap-up\"";
    t.publish(&merging().replacen(wrap, &format!("{tidy}{wrap}"), 1));
    let how = SwitchHow::MoveBack {
        to: "cleanup".to_string(),
    };
    let act = SwitchAct {
        job: 2,
        to: 4,
        how,
        why: words("再收一次"),
        seen: t.row(2).version,
        by: By::Cli,
    };
    t.h.switch_table(act).unwrap();
    let (run, reason) = (t.run(2), format!("{NOT_MERGED}：PR #1 還開著"));
    send(&t.h, 2, Event::Broken { run, reason }, Actor::Program).unwrap();
    t.drop_it(2);
    assert_eq!(t.states(), "dropped open dropped");
}
