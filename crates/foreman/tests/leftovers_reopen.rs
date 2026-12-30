//! 小事湊成的一批放棄後又重新開啟（`store/chores.rs` 的 `again`、`taken_up`）：還沒人做的接回來、別批做掉的不再做，同一件不會兩邊都有。
//!
//! 換過目標、說明的（`job edit`）：一批的不收；剩下的事變來的，重新開啟照樣認得出是哪一件。
//!
//! 邊界：資料檔、寫入的執行緒、巡查是真的；沒有工人，AI 交什麼由測試直接送。一般工作的重新開啟在 `store_reopen.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod leftovers_common;
mod store_common;

use foreman::store::said::SaidLeftover;
use foreman::store::{
    Actor, BriefAct, By, ChoreDrop, Edit, EditAct, JobId, Move, ReopenAct, Reopening, SettleAct,
    SettleHow, StoreError, TakeBackAct,
};
use foreman::taipei::date;
use foreman_core::decide::Status;
use leftovers_common::*;
use store_common::{NOW, drop_job, dump, move_to};

const DAY: i64 = 86_400_000;

impl T {
    fn reopen(&self, job: JobId) -> Result<Reopening, StoreError> {
        let seen = self.row(job).version;
        let actor = Actor::Web { seen };
        self.h.reopen(ReopenAct { job, actor })
    }

    /// 重新開啟，回現在做它的那件。
    fn opened(&self, job: JobId) -> JobId {
        match self.reopen(job).unwrap() {
            Reopening::Done(d) => d.job,
            Reopening::Refused(why) => panic!("{why}"),
        }
    }

    /// 不收、什麼都沒寫；回原因。
    fn refused(&self, job: JobId) -> String {
        let before = dump(&self.db);
        let Reopening::Refused(why) = self.reopen(job).unwrap() else {
            panic!("收了");
        };
        assert_eq!(dump(&self.db), before);
        why
    }

    /// 重新開啟的那件按下去做，走到交接。
    fn go(&mut self, job: JobId) {
        move_to(&self.h, job, Move::Start, Actor::Program).unwrap();
        self.ticks(1);
        self.begin(job);
    }

    /// 換掉目標和說明。
    fn rewrite(&self, job: JobId, to: &str) -> Result<(), StoreError> {
        let seen = self.row(job).version;
        let act = BriefAct {
            job,
            purpose: Some(words(to)),
            about: Some(words(to)),
            clash: Some(words("都對得上：只是寫清楚")),
            why: words("他說的"),
            actor: Actor::Cli { seen },
            editor: true,
        };
        self.h.edit_brief(act).map(|_| ())
    }

    /// 一件剩下的事自動開成的小修，停在〔開始〕那關、放棄過會另開；清單上另有一件要你選的。回（來源, 小修, 那件剩事）。
    fn fix(&mut self) -> (JobId, JobId, i64) {
        let later = SaidLeftover {
            look_on: Some(date(NOW + 5 * DAY)),
            ..item("改店名", "later")
        };
        let from = self.left(vec![later, item("要你選", "you")]);
        let job = self.ticks(2)[0];
        self.tick_after(6 * DAY);
        self.written(job);
        let all = self.reader().leftovers(from).unwrap();
        (
            from,
            job,
            all.iter().find(|l| l.what == "改店名").unwrap().id,
        )
    }

    /// 那件剩事變成哪件。
    fn became(&self, item: i64) -> Option<JobId> {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let sql = "SELECT became_job FROM leftovers WHERE id = ?1";
        conn.query_row(sql, [item], |r| r.get(0)).unwrap()
    }

    fn give_to(&self, item: i64, id: JobId) {
        let act = SettleAct {
            item,
            how: SettleHow::Job { id },
            said: None,
            by: By::Cli,
        };
        self.h.settle(act).unwrap();
    }

    fn take_back(&self, item: i64) {
        let act = TakeBackAct {
            item,
            why: words("還是要做"),
            by: By::Web,
        };
        self.h.take_back(act).unwrap();
    }

    /// 說明寫了哪幾號。
    fn told(&self, job: JobId) -> Vec<i64> {
        let about = self.row(job).about.unwrap();
        (1..=9)
            .filter(|n| about.contains(&format!("\n- 清單 {n}：")))
            .collect()
    }

    /// 在一批裡的每一件，最新的那一批都還沒結束：不會卡在沒人做的一批裡。
    fn nobody_is_stuck(&self) {
        let sql = "SELECT 'x' FROM chores c WHERE c.state = 'batch' AND NOT EXISTS (SELECT 1 FROM jobs j \
             WHERE j.id = (SELECT max(b.job_id) FROM chore_batches b WHERE b.chore_id = c.id) \
             AND j.status NOT IN ('done', 'cancelled'))";
        assert!(self.column(sql).is_empty(), "{:?}", self.results());
    }
}

/// 開工後放棄、其中一件被別批做完：重新開啟只剩兩件，從清單接回來；之後不會再開一批裝同一件。
#[test]
fn only_what_nobody_did_comes_back() {
    let mut t = batch("again-some");
    t.begin(2);
    t.drop_it(2);
    assert_eq!(t.tick_after(3 * DAY).opened, [3]);
    t.begin(3);
    t.accounts(3, t.run(3), Vec::new(), &[2], &[1, 3]);
    assert_eq!(t.states(), "open done open");
    assert_eq!(t.opened(2), 4);
    let row = t.row(4);
    assert_eq!(row.title, "一次清掉 2 件小事");
    assert_eq!(row.purpose.as_deref(), Some("一次清掉 2 件小事"));
    assert_eq!(t.told(4), [1, 3]);
    assert_eq!(t.states(), "batch done batch");
    let want = [
        "2/1 abandoned",
        "2/2 abandoned",
        "2/3 abandoned",
        "3/1 skipped",
        "3/2 done",
        "3/3 skipped",
        "4/1 -",
        "4/3 -",
    ];
    assert_eq!(t.results(), want, "舊的那兩批一列都沒改");
    assert_eq!(t.opened(2), 4, "連按兩下還是那件");
    assert!(t.ticks(10).is_empty() && t.tick_after(4 * DAY).opened.is_empty());

    // 接回來的照一般的一批走：做完就清掉。
    t.go(4);
    t.accounts(4, t.run(4), Vec::new(), &[1, 3], &[]);
    assert_eq!(t.states(), "done done done");
    assert_eq!(t.status(4), Status::Done);
}

/// 一件都沒得接就不開，逐件說在哪裡。
#[test]
fn nothing_left_says_where_each_one_went() {
    let mut t = batch("again-none");
    t.begin(2);
    t.drop_it(2);
    let act = ChoreDrop {
        chore: 3,
        why: words("不用做"),
        editor: false,
    };
    t.h.drop_chore(act).unwrap();
    assert_eq!(t.tick_after(3 * DAY).opened, [3]);
    assert_eq!(
        t.refused(2),
        "裡面的都不用這件做了：清單 1 在工作 3 那一批裡、清單 2 在工作 3 那一批裡、清單 3 已經清掉了（你用指令拿掉：不用做）"
    );
    t.begin(3);
    t.accounts(3, t.run(3), vec![same("乙", "you", 2)], &[1], &[]);
    let why = t.refused(2);
    let want = "清單 1 已經清掉了（工作 3 做完了）、清單 2 已經交給你處理（工作 3 交給使用者了）";
    assert!(why.contains(want), "{why}");
}

/// 同一批另開過好幾次、各自放棄：從哪一件重新開啟，每件小事都只在一個地方，沒有一件卡在放棄的那批。
#[test]
fn whichever_one_is_reopened_each_item_is_in_one_place() {
    let made = |name: &str| {
        let mut t = batch(name);
        t.begin(2);
        t.drop_it(2);
        assert_eq!(t.opened(2), 3);
        // 還沒開始就放棄的，接回自己。
        t.drop_it(3);
        assert_eq!(t.states(), "dropped dropped dropped");
        assert_eq!(t.opened(3), 3);
        assert_eq!(t.states(), "batch batch batch");
        assert_eq!(t.results()[3..], ["3/1 -", "3/2 -", "3/3 -"]);
        assert_eq!(t.told(3), [1, 2, 3]);
        t.drop_it(3);
        assert_eq!(t.opened(2), 4);
        t.go(4);
        t.drop_it(4);
        assert_eq!(
            t.column("SELECT DISTINCT how FROM chores"),
            ["放棄了兩次"],
            "放棄兩次的不再自動做，使用者自己重新開啟照樣接得回來"
        );
        t
    };
    for (i, from) in [2, 4].into_iter().enumerate() {
        let mut t = made(&format!("again-many-{i}"));
        assert_eq!(t.opened(from), 5);
        assert_eq!(t.states(), "batch batch batch");
        t.nobody_is_stuck();
        assert!(t.tick_after(4 * DAY).opened.is_empty());
        // 再放棄一次也開得回來。
        t.drop_it(5);
        assert_eq!(t.opened(5), 5);
        t.nobody_is_stuck();
    }
    let t = made("again-many-2");
    let at = "在工作 4 那一批，從那件重新開啟";
    let want = format!("清單 1 {at}、清單 2 {at}、清單 3 {at}");
    assert_eq!(t.refused(3), format!("裡面的都不用這件做了：{want}"));
    t.nobody_is_stuck();
}

/// 做完的一批重新開啟是整批重來：說明照抄，還在清單上的接過去；另開的那件放棄了再開，說明也不會縮水。
#[test]
fn a_finished_batch_is_done_again_as_a_whole() {
    for (i, left) in [&[3][..], &[]].into_iter().enumerate() {
        let mut t = batch(&format!("again-whole-{i}"));
        t.begin(2);
        let done: Vec<i64> = (1..=3).filter(|n| !left.contains(n)).collect();
        t.accounts(2, t.run(2), Vec::new(), &done, left);
        assert_eq!(t.status(2), Status::Done);
        let whole = |t: &T, job| {
            assert_eq!(t.row(job).title, "一次清掉 3 件小事");
            assert_eq!(t.told(job), [1, 2, 3]);
            assert_eq!(t.list().len(), left.len());
            t.nobody_is_stuck();
        };
        assert_eq!(t.opened(2), 3);
        whole(&t, 3);
        let mine = "SELECT '' || chore_id FROM chore_batches WHERE job_id = 3";
        assert_eq!(t.column(mine).len(), left.len());
        // 沒開始過就放棄的接回自己，開始過的另開一件。
        t.drop_it(3);
        assert_eq!(t.opened(3), 3);
        whole(&t, 3);
        t.go(3);
        t.drop_it(3);
        assert_eq!(t.opened(3), 4);
        whole(&t, 4);
    }
}

/// 使用者改過的標題留著，只換程式取的那句。
#[test]
fn a_title_you_wrote_is_kept() {
    let t = batch("again-title");
    let act = EditAct {
        job: 2,
        edit: Edit::Title(words("先清首頁那幾件")),
        actor: Actor::Program,
    };
    t.h.edit_job(act).unwrap();
    t.begin(2);
    t.drop_it(2);
    let act = ChoreDrop {
        chore: 2,
        why: words("不用做"),
        editor: true,
    };
    t.h.drop_chore(act).unwrap();
    let copy = t.opened(2);
    assert_eq!(t.row(copy).title, "先清首頁那幾件");
    let row = t.row(copy);
    assert_eq!(row.purpose.as_deref(), Some("一次清掉 2 件小事"));
    assert_eq!(t.told(copy), [1, 3]);
}

/// 接回清單那一步寫不進去：新的那件也沒開，什麼都沒變。
#[test]
fn it_is_all_or_nothing() {
    let t = batch("again-atomic");
    t.begin(2);
    t.drop_it(2);
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql =
        "CREATE TRIGGER stop BEFORE INSERT ON chore_batches BEGIN SELECT RAISE(ABORT, 'x'); END";
    conn.execute_batch(sql).unwrap();
    let before = dump(&t.db);
    t.reopen(2).unwrap_err();
    assert_eq!(dump(&t.db), before);
    conn.execute_batch("DROP TRIGGER stop").unwrap();
    assert_eq!(t.opened(2), 3);
}

/// 拿掉的理由、AI 說不用做的理由，剛好跟放棄時寫的字一樣：不會被當成放棄的接回來。
#[test]
fn a_reason_that_looks_like_giving_up_is_not_taken_back() {
    let t = batch("again-words");
    t.begin(2);
    let mut drop = same("乙", "drop", 2);
    drop.kind_why = "放棄了兩次".to_string();
    t.accounts(2, t.run(2), vec![drop, item("要選", "you")], &[], &[1, 3]);
    let act = ChoreDrop {
        chore: 1,
        why: words("那件工作 2 還沒開始就放棄了"),
        editor: false,
    };
    t.h.drop_chore(act).unwrap();
    t.unmerged(2);
    t.drop_it(2);
    let copy = t.opened(2);
    assert_eq!(t.told(copy), [3]);
    assert_eq!(t.states(), "dropped dropped batch");
}

/// 放棄的時候還沒有編號、之後才補上：照樣接得回來。
#[test]
fn a_code_given_after_giving_up_does_not_matter() {
    let t = batch("again-code");
    t.drop_it(2);
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql = "INSERT INTO job_codes (job_id, letter, num) VALUES (2, 'C', 9031)";
    conn.execute(sql, []).unwrap();
    let copy = t.opened(2);
    assert_eq!(t.told(copy), [1, 2, 3]);
}

/// 一批的目標和說明是程式照清單寫的，重新開啟時會重寫：連同從它重新開啟來的，都不收、什麼都沒寫。
#[test]
fn a_batch_keeps_the_list_it_was_written_from() {
    let mut t = batch("again-brief");
    t.begin(2);
    t.drop_it(2);
    let again = t.opened(2);
    for job in [2, again] {
        let before = dump(&t.db);
        let got = t.rewrite(job, "只做一件");
        assert!(
            matches!(&got, Err(StoreError::BriefRefused { why, .. }) if why.contains("一批")),
            "{job}：{got:?}"
        );
        assert_eq!(dump(&t.db), before);
    }
    t.ticks(1);
}

/// 剩下的事變來的，換過目標、說明再放棄、重新開啟：新的內容留著，那件剩事改指到新的那件，不會變成兩件。
#[test]
fn a_rewritten_fix_is_still_the_leftover_it_came_from() {
    let mut t = self::t("rewrite-copy");
    let (from, job, item) = t.fix();
    t.rewrite(job, "店名改成新的").unwrap();
    t.rewrite(job, "店名和電話都改").unwrap();
    let list = t.reader().leftovers(from).unwrap().len();
    // 指令放棄的，那件剩事拿回清單上：只剩說明認得出它是哪件變來的。
    t.drop_it(job);
    t.take_back(item);
    let copy = t.opened(job);
    assert_ne!(copy, job);
    assert_eq!(t.became(item), Some(copy));
    assert_eq!(t.reader().leftovers(from).unwrap().len(), list);
    let row = t.row(copy);
    assert_eq!(row.purpose.as_deref(), Some("店名和電話都改"));
    assert_eq!(row.about.as_deref(), Some("店名和電話都改"));

    // 另開的那件照抄的是換過的字，自己沒再換、又換一次都一樣：再放棄、再開，靠最原本那件認得出來。
    let mut last = copy;
    for again in [None, Some("只改電話")] {
        move_to(&t.h, last, Move::Start, Actor::Program).unwrap();
        if let Some(to) = again {
            t.rewrite(last, to).unwrap();
        }
        t.drop_it(last);
        t.take_back(item);
        last = t.opened(last);
        assert_eq!(t.became(item), Some(last), "{again:?}");
    }
}

/// 換過之後，兩種不該再開、不該搶的也照舊：它那件剩事已經交給別件在做的不收；做完再開又放棄的那件開得回來，
/// 那件事還算原本做完的那件。
#[test]
fn a_rewritten_fix_does_not_take_what_someone_else_did() {
    let mut t = self::t("rewrite-elsewhere");
    let (from, job, item) = t.fix();
    let rest = t.reader().leftovers(from).unwrap();
    t.give_to(rest.iter().find(|l| l.id != item).unwrap().id, job);
    t.rewrite(job, "店名改成新的").unwrap();
    drop_job(&t.h, job, "先不做", Actor::Program).unwrap();
    let other = t.busy_in("foreman");
    t.give_to(item, other);
    let why = t.refused(job);
    assert!(why.contains(&format!("已經交給工作 {other} 了")), "{why}");

    let mut t = self::t("rewrite-done");
    let (_, job, item) = t.fix();
    t.rewrite(job, "店名改成新的").unwrap();
    t.start(job);
    t.give(job, t.run(job), &[]);
    assert_eq!(t.status(job), Status::Done);
    let copy = t.opened(job);
    move_to(&t.h, copy, Move::Start, Actor::Program).unwrap();
    t.drop_it(copy);
    assert_ne!(t.opened(copy), copy);
    assert_eq!(t.became(item), Some(job));
}
