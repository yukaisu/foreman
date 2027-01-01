//! 登記一件剩下的事處理了、把處理過的拿回來：`foreman job settle`、`foreman job take-back` 真的跑，資料檔是真的。
//!
//! 邊界：AI 交結果由測試直接送；控制程式沒開（指令自己寫）。經過通道的長相在 `inbox_wire.rs`，誰下的收不收在 `readme_who.rs`。
//! 保護不到：人登記的內容對不對。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::read::Reader;
use foreman::store::said::{Gave, Said, SaidLeftover};
use foreman::store::writer::{Handle, Writer};
use foreman::store::{
    Act, Actor, By, JobId, Move, NewJob, Opening, Project, Publish, Shelf, Words,
};
use foreman_core::decide::{Event, Status};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use store_common::{
    drop_job, dump, move_to, open_writer, passed, readable, send, snapshot_of, temp_dir,
};

/// 交接交剩下的事 → 收尾。
const WRAP: &str = r#"format = 7
name = "wrap"
title = "收尾"
[[step]]
id = "handoff"
kind = "ai"
prompt = "p/a.md"
gives = ["leftovers"]
[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
"#;

/// 小修的縮小版：寫要改什麼 → 等你按〔開始〕→ 實作。
const SMALL: &str = r#"format = 8
name = "small-fix"
title = "小修"
[[step]]
id = "brief"
kind = "ai"
prompt = "p/a.md"
gives = ["direction"]
gives_criteria = true
[[step]]
id = "start-ok"
kind = "gate"
title = "開始"
ask = "confirm_start"
reject_to = "brief"
locks_criteria = true
[[step]]
id = "implement"
kind = "ai"
prompt = "p/a.md"
"#;

struct T {
    db: PathBuf,
}

impl T {
    fn new(name: &str) -> T {
        let dir = temp_dir(&format!("settle-{name}"));
        // 另開小修要知道 repo 在哪：來源工作的專案先登記好。
        let w = open_writer(&dir);
        let project = Project {
            name: "foreman".to_string(),
            path: "/work/foreman".to_string(),
            remote: None,
            branch: "main".to_string(),
            checks: None,
            ui_paths: None,
            lessons: None,
            pick: None,
            pr_title: None,
            keep_running: None,
            only_you: None,
            merge_behind: false,
        };
        w.handle().set_project(project, By::Cli).unwrap();
        drop(w);
        T {
            db: dir.join("foreman.db"),
        }
    }

    /// 拿著寫入權做一段，做完放掉：指令才寫得進去。
    fn with<X>(&self, f: impl FnOnce(&Handle) -> X) -> X {
        let w = Writer::open(&self.db, store_common::ticking_clock()).unwrap();
        f(&w.handle())
    }

    fn open(&self, h: &Handle, table: &str, title: &str) -> JobId {
        h.open_job(NewJob {
            snapshot: snapshot_of(table, "做一件事"),
            given: BTreeMap::new(),
            opening: Opening::StartNow,
            stream: Words::new("首頁"),
            ..store_common::new_job(title)
        })
        .unwrap()
    }

    /// 開一件、交 `list`（內容, 種類），停在收尾（都劃掉的直接結束）。
    fn wrapped(&self, list: &[(&str, &str)]) -> JobId {
        self.with(|h| {
            let job = self.open(h, WRAP, "改存檔失敗的提示");
            give(h, job, 1, list);
            job
        })
    }

    fn publish(&self) {
        let snapshot = snapshot_of(SMALL, "做一件事");
        let (trial, why) = (false, Words::new("第一版").unwrap());
        let p = Publish {
            snapshot,
            trial,
            why,
        };
        self.with(|h| h.publish_table(p, By::Cli).unwrap());
    }

    fn status(&self, job: JobId) -> Status {
        let r = Reader::open(&self.db).unwrap().job(job).unwrap().unwrap();
        readable(r).row.job.status
    }

    /// 放棄一件，用它現在的版本號。
    fn give_up(&self, job: JobId) {
        let r = Reader::open(&self.db).unwrap().job(job).unwrap().unwrap();
        let seen = readable(r).row.version;
        self.with(|h| drop_job(h, job, "不做", Actor::Cli { seen }).unwrap());
    }

    /// 下一行指令（用空白隔開）：結束碼、印的字。
    fn run(&self, line: &str) -> (i32, String) {
        self.run_as(line, "person")
    }

    fn run_as(&self, line: &str, who: &str) -> (i32, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .arg("job")
            .args(line.split(' '))
            .arg("--db")
            .arg(&self.db)
            .env("FOREMAN_TEST_AS", who)
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        (
            out.status.code().unwrap(),
            String::from_utf8(said).unwrap().trim_end().to_string(),
        )
    }

    fn ok(&self, line: &str, want: &str) {
        assert_eq!(self.run(line), (0, want.to_string()), "{line}");
    }

    /// 不收：印的字有 `want`，資料檔一個字都沒變。
    fn no(&self, line: &str, code: i32, want: &str) {
        let before = dump(&self.db);
        let (got, said) = self.run(line);
        assert!(got == code && said.contains(want), "{line}：{got} {said}");
        assert_eq!(dump(&self.db), before, "{line}：不收卻寫了東西");
    }

    fn shows(&self, job: JobId, want: &[&str]) -> String {
        let (_, said) = self.run(&format!("show {job}"));
        for w in want {
            assert!(said.contains(w), "少了「{w}」：\n{said}");
        }
        said
    }
}

/// 第 `run` 次執行交 `list`，說過了。
fn give(h: &Handle, job: JobId, run: u64, list: &[(&str, &str)]) {
    let leftovers = list.iter().map(|(what, kind)| SaidLeftover {
        what: what.to_string(),
        why: "會看錯".to_string(),
        kind: kind.to_string(),
        kind_why: "早就改過了".to_string(),
        advice: "照畫面改".to_string(),
        drop_as: (*kind == "drop").then(|| "stale".to_string()),
        by_job: None,
        wait_job: None,
        look_on: None,
        block: None,
        block_why: None,
        join_block: None,
        same_as: None,
        other_project: None,
    });
    let gave = Gave {
        leftovers: Some(leftovers.collect()),
        prevent: Some(Box::new(store_common::no_lesson())),
        ..Gave::default()
    };
    h.apply(Act {
        said: Some(Said::Gave(gave)),
        ..Act::new(job, passed(run, None), Actor::Program)
    })
    .unwrap();
}

/// 做完、不用做、變成別件工作各一次：最後一件登記完工作立刻結束；登記兩次第二次不收；看得到誰登記的、原因、原話。
#[test]
fn each_way_of_settling_and_the_last_one_ends_the_job() {
    let t = T::new("each");
    let job = t.wrapped(&[("示意圖", "you"), ("提示", "ai"), ("文案", "later")]);
    let other = t.with(|h| t.open(h, WRAP, "改文案"));
    t.ok(
        "settle 1 --done 換好了 --said 換吧",
        "記好了：1「示意圖」做完了。工作 1 還有 2 件沒處理",
    );
    t.no("settle 1 --drop 不換", 1, "遺留事項已處理");
    t.ok(
        "settle 2 --drop 沒人看",
        "記好了：2「提示」不用做。工作 1 還有 1 件沒處理",
    );
    t.shows(
        job,
        &[
            "1 做完了：示意圖（換好了；指令登記的）\n     你說：換吧\n  2 劃掉了",
            "2 劃掉了：提示（沒人看；指令登記的）",
            "處理好一件：foreman job settle <件號> --done",
            "登記錯了、劃錯了：foreman job take-back <件號>",
        ],
    );
    t.no("settle 3 --job 1", 1, "就是它自己的來源");
    t.no("settle 3 --job 99", 1, "工作 99 不存在");
    t.ok(
        &format!("settle 3 --job {other}"),
        "記好了：3「文案」變成工作 2「改文案」。工作 1 沒有剩下的事了，走完了",
    );
    assert_eq!(t.status(job), Status::Done);
    let said = t.shows(job, &["3 變成工作：文案（工作 2「改文案」）"]);
    assert!(!said.contains("處理好一件："), "沒有要登記的了：{said}");
    t.no("settle 9 --done 好了", 1, "沒有第 9 件剩下的事");
}

/// 打錯的不收、什麼都沒寫；不在本週的最後一件登記完，說放回本週按開始才結束。
#[test]
fn bad_arguments_and_a_job_out_of_this_week() {
    let t = T::new("args");
    let job = t.wrapped(&[("示意圖", "you")]);
    for (line, want) in [
        ("settle 1", "其中一個"),
        ("settle 1 --done a --drop b", "其中一個"),
        ("settle 1 --done a --job 2", "其中一個"),
        ("settle --done a", "後面要接剩下的事的件號"),
        ("settle x --done a", "件號要是正整數"),
        ("settle 1 --done ", "不能是空白"),
        ("settle 1 --done a --said ", "不能是空白"),
        ("settle 1 --done a --seen 3", "不收 --seen"),
        ("take-back 1", "要給 --why"),
    ] {
        t.no(line, 2, want);
    }
    t.with(|h| move_to(h, job, Move::To(Shelf::Later), Actor::Program).unwrap());
    t.ok(
        "settle 1 --done 好了",
        "記好了：1「示意圖」做完了。工作 1 沒有剩下的事了，放回本週、按開始之後就結束",
    );
}

/// 變成的那件工作放棄了：可以再登記一次，上一件留下的原因不會印在新的那件上；沒放棄時不收。
#[test]
fn a_job_that_was_given_up_can_be_settled_again() {
    let t = T::new("again");
    let job = t.wrapped(&[("提示", "ai"), ("示意圖", "you")]);
    let first = t.with(|h| t.open(h, WRAP, "改提示"));
    t.run(&format!("settle 1 --job {first}"));
    t.no("settle 1 --drop 不用改", 1, "遺留事項已處理");
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    conn.execute(
        "UPDATE leftovers SET go = 0, note = '要你選' WHERE id = 1",
        [],
    )
    .unwrap();
    t.give_up(first);
    t.ok(
        "settle 1 --drop 不用改",
        "記好了：1「提示」不用做。工作 1 還有 1 件沒處理",
    );
    let sql = "SELECT count(*) FROM leftovers WHERE go IS NULL AND note IS NULL AND id = 1";
    let clean: i64 = conn.query_row(sql, [], |r| r.get(0)).unwrap();
    assert_eq!(clean, 1, "上一件的原因要清掉");
    assert!(!matches!(t.status(job), Status::Done));
}

/// 還在收尾時拿回來：放回清單、標成留給使用者，那件要再登記才結束；換掉的舊份、沒處理過的、變成的工作還在的不收。
#[test]
fn take_back_puts_it_on_the_list_again() {
    let t = T::new("back");
    let job = t.wrapped(&[("錯字", "drop"), ("提示", "ai"), ("示意圖", "you")]);
    t.no("take-back 2 --why 劃錯了", 1, "尚未處理，仍在清單中");
    t.ok(
        "take-back 1 --why 還沒改",
        "拿回來了：1「錯字」，工作 1 現在還有 3 件沒處理",
    );
    t.shows(job, &["1 要你決定：錯字\n", "     拿回來了：還沒改"]);
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let marks = |id: i64| -> (String, i64) {
        let sql = "SELECT state, yours FROM leftovers WHERE id = ?1";
        conn.query_row(sql, [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    };
    assert_eq!(marks(1), ("open".to_string(), 1), "不然又會被自動開走");

    let other = t.with(|h| t.open(h, WRAP, "改提示"));
    t.run(&format!("settle 2 --job {other}"));
    t.no(
        "take-back 2 --why 沒包含",
        1,
        "已成為工作 2，該工作並未放棄",
    );
    t.give_up(other);
    t.ok(
        "take-back 2 --why 沒包含",
        "拿回來了：2「提示」，工作 1 現在還有 3 件沒處理",
    );
    assert_eq!(marks(2), ("open".to_string(), 1));

    for id in [1, 2, 3] {
        assert!(!matches!(t.status(job), Status::Done), "還有第 {id} 件");
        t.run(&format!("settle {id} --done 好了"));
    }
    assert_eq!(t.status(job), Status::Done);
}

/// 重做交接換了一份清單：舊的那份不收。
#[test]
fn an_item_from_a_replaced_list_stays_put() {
    let t = T::new("replaced");
    let job = t.with(|h| {
        let job = t.open(h, WRAP, "改提示");
        let failed = Event::Failed {
            run: 1,
            reason: "寫不完".to_string(),
        };
        let list = vec![SaidLeftover {
            what: "舊的".to_string(),
            why: "會看錯".to_string(),
            kind: "you".to_string(),
            kind_why: "要選".to_string(),
            advice: "選一個".to_string(),
            drop_as: None,
            by_job: None,
            wait_job: None,
            look_on: None,
            block: None,
            block_why: None,
            join_block: None,
            same_as: None,
            other_project: None,
        }];
        let gave = Gave {
            leftovers: Some(list),
            prevent: Some(Box::new(store_common::no_lesson())),
            ..Gave::default()
        };
        let stopped = h
            .apply(Act {
                said: Some(Said::Gave(gave)),
                ..Act::new(job, failed, Actor::Program)
            })
            .unwrap();
        let run = stopped.job.last_run;
        let retry = Event::Retry { run };
        let seen = h.apply(Act::new(job, retry, Actor::Program)).unwrap();
        give(h, job, seen.job.last_run, &[("新的", "you")]);
        job
    });
    t.no("take-back 1 --why 還要", 1, "已替換的舊清單");
    t.shows(job, &["2 要你決定：新的"]);
}

/// 原本那件已經結束：另開一件小修、停在〔開始〕，原本那件一個字都沒變；小修的步驟表沒發布就不收。
#[test]
fn taking_back_from_an_ended_job_opens_a_small_fix() {
    let t = T::new("ended");
    let job = t.wrapped(&[("提示\n的錯字", "drop")]);
    assert_eq!(t.status(job), Status::Done);
    t.no("take-back 1 --why 還沒改", 1, "還沒發布");
    t.publish();
    let row = || {
        let conn = rusqlite::Connection::open(&t.db).unwrap();
        let sql = "SELECT version || state || place FROM jobs WHERE id = 1";
        conn.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap()
    };
    let before = row();
    t.ok(
        "take-back 1 --why 還沒改",
        "拿回來了：1「提示 的錯字」，工作 1 已經結束、不重新打開，另開了工作 2，寫好要改什麼會停在〔開始〕等你",
    );
    assert_eq!(row(), before);
    t.shows(job, &["1 變成工作：提示 的錯字（工作 2「提示 的錯字」）"]);
    t.shows(
        2,
        &[
            "工作 2「提示 的錯字」：本週",
            "主線 首頁",
            "工作 1「改存檔失敗的提示」做完後剩下的。為什麼要處理：會看錯。建議：照畫面改。本來處理過，又拿回來：還沒改",
        ],
    );
    let mut brief = passed(1, None);
    if let Event::Passed { report, .. } = &mut brief {
        report.criteria = Some(vec!["提示改對".to_string()]);
    }
    t.with(|h| send(h, 2, brief, Actor::Program).unwrap());
    assert!(matches!(t.status(2), Status::WaitingYou { step: 1, .. }));
}

/// 編輯器裡的 AI 下的收，foreman 派去做工作的 AI 下的不收。
#[test]
fn who_may_settle() {
    let t = T::new("who");
    t.wrapped(&[("錯字", "drop"), ("示意圖", "you")]);
    let before = dump(&t.db);
    for line in ["settle 2 --done 好了", "take-back 1 --why 還沒改"] {
        let (code, said) = t.run_as(line, "job");
        assert!(code == 2 && said.contains("工作裡的 AI"), "{line}：{said}");
    }
    assert_eq!(dump(&t.db), before);
    for line in ["take-back 1 --why 還沒改", "settle 2 --done 好了"] {
        assert_eq!(t.run_as(line, "editor").0, 0, "{line}");
    }
}

/// 最後一件剩事處理完、但談定的事還沒交代：不結束，回話接著說補完會怎樣與交代的整行指令。
#[test]
fn the_last_one_settled_with_facts_left_says_what_is_next() {
    let t = T::new("facts-left");
    let job = t.wrapped(&[("示意圖", "you")]);
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let sql = "INSERT INTO said_sorted (job_id, seq, n, kind, gist, quote, src, said_at, at) \
         VALUES (?1, 1, 1, 'settled', '庫存只顯示有或沒有', '庫存只要顯示有或沒有就好', 'chat:1#1', 1, 1)";
    conn.execute(sql, [job]).unwrap();
    drop(conn);
    let (code, said) = t.run("settle 1 --done 好了");
    assert_eq!(code, 0, "{said}");
    for want in [
        "工作 1 沒有剩下的事了，但還不會結束：還有 1 件談定的事沒交代，補完之後就自己結束。",
        "settled 1 --file <檔>",
    ] {
        assert!(said.contains(want), "少了「{want}」：{said}");
    }
    assert!(
        matches!(t.status(job), Status::WaitingYou { .. }),
        "還停在收尾"
    );
}
