//! 查停下原因的 AI 查完之後，巡查照答案動手（`store/checkup.rs` 的 `act`）：判「碰巧」就由程式重跑停下那一格，
//! 判「改得了」就帶著查到的原因退回去給 AI 改；同一格自動處理過、你還沒處理過就等你；其他答案與一律等你的幾種只記為什麼。
//!
//! 邊界：用 `checkup_flow.rs` 的 `Rig`（假的系統、時間、查的工人；真的資料檔、寫入、`Watcher`）。
//! 判斷表每一格的例子在 `foreman-core/tests/recover_rules.rs`，這裡只演資料檔那層查得對、送得到、記得下。
//! 保護不到：資料檔暫時寫不進去、下一輪再判那條路（要讓寫入那支中途出錯，這套假的做不到）。

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::checkup_flow::{AI1, MERGE1, Rig, quick, rig};
use foreman::store::checkup::{Action, Checkup, REFUSED};
use foreman::store::facts::ReturnedBy;
use foreman::store::read::Reader;
use foreman::store::{Act, Actor, JobId, StoreError};
use foreman_core::decide::{Event, Note, RecoverHow, Refusal, Status};
use foreman_core::recover::Hold;
use store_common::send;

mod store_common;

const AGAIN: &str = "判斷：碰巧\n重跑";

impl Rig {
    /// 讓在跑的第 `run` 次沒做完停下；`changed` 是那一格跑的時候不該動的檔變了。回停下那次的編號。
    fn broke(&self, job: JobId, run: u64, changed: bool) -> u64 {
        let reason = "逾時".to_string();
        let mut act = Act::new(job, Event::Broken { run, reason }, Actor::Program);
        act.changed = changed.then(|| "盯著的檔變了".to_string());
        self.h.apply(act).unwrap();
        self.stop_run(job)
    }

    /// 派查的 AI、交判斷、巡一輪；回判完的那一列。
    fn judged(&mut self, job: JobId, run: u64, take: &str) -> Checkup {
        self.until_running(job, run);
        self.found(job, run, take);
        self.tick();
        self.row(job, run).unwrap()
    }

    fn running(&self, job: JobId) -> u64 {
        match self.status(job).0 {
            Status::Running { run, .. } => run,
            other => panic!("應該在跑，拿到 {other:?}"),
        }
    }
}

/// 一列：名字, 表, 不該動的檔變了, 停下後多做的 SQL, 查到的, 做了什麼, 原因。
type Case<'a> = (
    &'a str,
    &'a str,
    bool,
    Vec<&'a str>,
    &'a str,
    Action,
    Option<&'a str>,
);

fn did(c: &Checkup) -> (Option<Action>, Option<&str>) {
    (c.action, c.action_why.as_deref())
}

/// 碰巧 → 程式重跑、歷史記成程式做的；同一格再停 → 等你；你按重試之後再停 → 又能自動重跑一次。
/// 指令送的 `Recover` 不收。
#[test]
fn again_reruns_once_until_you_press() {
    let mut r = rig("recover-once", quick);
    let job = r.open_with(AI1);
    let run = r.broke(job, 1, false);
    assert_eq!(did(&r.judged(job, run, AGAIN)), (Some(Action::Again), None));
    let rerun = r.running(job);
    let history = Reader::open(&r.db).unwrap().history(job).unwrap();
    let by = history
        .iter()
        .find(|h| matches!(h.note, Note::Recovered { .. }))
        .map(|h| h.actor.as_str());
    assert_eq!(by, Some("program"), "歷史要記成程式做的");

    let second = r.broke(job, rerun, false);
    // 停著時從指令送 `Recover`：只收程式送的，不收。
    let seen = r.status(job).1;
    let how = foreman_core::decide::Recover::Again;
    let by_hand = Event::Recover { run: second, how };
    let got = send(&r.h, job, by_hand, Actor::Cli { seen });
    assert!(
        matches!(got, Err(StoreError::Refused(Refusal::NotNow))),
        "{got:?}"
    );
    // 程式自己送的重試不算你按過：再停照樣等你。
    send(&r.h, job, Event::Retry { run: second }, Actor::Program).unwrap();
    let second = r.broke(job, r.running(job), false);
    let code = Hold::DoneOnce.code();
    assert_eq!(
        did(&r.judged(job, second, AGAIN)),
        (Some(Action::Wait), Some(code))
    );
    assert_eq!(r.stop_run(job), second, "自動重跑過一次，等你");

    let seen = r.status(job).1;
    send(&r.h, job, Event::Retry { run: second }, Actor::Cli { seen }).unwrap();
    let third = r.broke(job, r.running(job), false);
    assert_eq!(
        did(&r.judged(job, third, AGAIN)),
        (Some(Action::Again), None),
        "你按過重試，又能自動重跑一次"
    );
}

/// 一列一種情況：怎麼停、停下後資料檔多了什麼、查到什麼 → 做了什麼、為什麼。拿掉 `seen` 裡任一條查法、
/// 不該動的檔變了不填 `hold`、合併那格的兩道擋不看 `Recover`，對應那一列紅。
#[test]
fn each_case_waits_for_its_reason() {
    let pr = |head: &str| {
        format!(
            "INSERT INTO prs (job_id, number, url, head, state, approved_head, approved_at, updated_at) \
             VALUES (1, 1, 'https://github.com/o/p/pull/1', 'abc', 'checking', {head}, {}, 0)",
            if head == "NULL" { "NULL" } else { "0" }
        )
    };
    let talking = "INSERT INTO said_sorted (job_id, seq, n, kind, gist, quote, src, said_at, at) \
                   VALUES (1, 1, 1, 'talking', '字要多大', '字要多大', 'chat:1#1', 0, 0)";
    let no_tests = "INSERT INTO checks (job_id, run, place, total, red, skipped, flaky, at, outcome, full) \
                    VALUES (1, 1, 'local', 0, '[]', '[]', '[]', 0, 'stopped', 1)";
    let pressed = pr("'abc'");
    let rows: [Case; 7] = [
        (
            "要你決定",
            AI1,
            false,
            vec![],
            "判斷：等使用者\n看一下",
            Action::Wait,
            Some(Hold::Asked.code()),
        ),
        (
            "不該動的檔變了",
            AI1,
            true,
            vec![],
            AGAIN,
            Action::Wait,
            Some(Hold::ToolsChanged.code()),
        ),
        (
            "一個測試都沒跑到",
            AI1,
            false,
            vec![no_tests],
            AGAIN,
            Action::Wait,
            Some(Hold::NoTests.code()),
        ),
        (
            "不在本週",
            AI1,
            false,
            vec!["UPDATE jobs SET place = 'later', started = 0, version = version + 1"],
            AGAIN,
            Action::Wait,
            Some(Hold::NotThisWeek.code()),
        ),
        (
            "合併那格沒按過",
            MERGE1,
            false,
            vec![],
            AGAIN,
            Action::Wait,
            Some(Hold::MergeNotPressed.code()),
        ),
        (
            "合併那格按過這一版",
            MERGE1,
            false,
            vec![&pressed],
            AGAIN,
            Action::Again,
            None,
        ),
        (
            "合併那格還有沒談完的話",
            MERGE1,
            false,
            vec![&pressed, talking],
            AGAIN,
            Action::Wait,
            Some(REFUSED),
        ),
    ];
    for (i, (name, table, changed, sqls, take, action, why)) in rows.into_iter().enumerate() {
        let mut r = rig(&format!("recover-case-{i}"), quick);
        let job = r.open_with(table);
        assert_eq!(job, 1);
        let run = r.broke(job, 1, changed);
        if table == MERGE1 && !sqls.contains(&pressed.as_str()) {
            r.sql(&pr("NULL"));
        }
        for sql in sqls {
            r.sql(sql);
        }
        assert_eq!(
            did(&r.judged(job, run, take)),
            (Some(action), why),
            "{name}"
        );
        let moved = !matches!(r.status(job).0, Status::WaitingYou { run: s, .. } if s == run);
        assert_eq!(moved, action == Action::Again, "{name}：只有重跑才動工作");
    }
}

/// 時好時壞停下、程式照答案重跑：之前不穩的不算第二次（跟你按重試一樣從頭數）；照答案退回去修照舊算。
#[test]
fn flaky_counts_again_from_the_rerun() {
    let mut r = rig("recover-flaky", quick);
    let job = r.open_with(AI1);
    r.sql(
        "INSERT INTO checks (job_id, run, place, total, red, skipped, flaky, at, outcome, full) \
         VALUES (1, 1, 'local', 3, '[]', '[]', '[\"worker_systemd\"]', 0, 'stopped', 1)",
    );
    let run = r.broke(job, 1, false);
    let flaky = |r: &Rig| Reader::open(&r.db).unwrap().flaky_seen(job).unwrap().len();
    assert_eq!(flaky(&r), 1);
    assert_eq!(did(&r.judged(job, run, AGAIN)).0, Some(Action::Again));
    assert_eq!(flaky(&r), 0, "程式重跑之後從頭數");

    // 時好時壞查到程式真的有問題：退回寫程式那格，不穩的照舊算（跟〔送回去修〕一樣不從頭數）。
    let mut r = rig("recover-flaky-fix", quick);
    let job = r.open_with(FIX2);
    r.pass(job);
    let run = r.running(job);
    r.sql(&format!(
        "INSERT INTO checks (job_id, run, place, total, red, skipped, flaky, at, outcome, full) \
         VALUES (1, {run}, 'local', 3, '[]', '[]', '[\"worker_systemd\"]', 0, 'stopped', 1)"
    ));
    let run = r.broke(job, run, false);
    assert_eq!(flaky(&r), 1);
    assert_eq!(did(&r.judged(job, run, FIX)).0, Some(Action::Fix));
    assert_eq!(r.step(job), 0, "退回寫程式那格");
    assert_eq!(flaky(&r), 1, "程式退回去修不從頭數");
}

/// 寫程式（會改程式的 AI 格子）→ 跑檢查（不過退回寫程式）。
const FIX2: &str = r#"title = "寫程式再檢查"
name = "fix2"
format = 4

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]

[[step]]
id = "checks"
kind = "program"
action = "fake-facts"
on_fail = { back_to = "code", max = 2 }
"#;

/// 寫程式 → 等檢查（不過退回寫程式）→ 合併關卡（退回寫程式）→ 合併（不過退回等檢查）：正式表合併那段的樣子。
const MERGE4: &str = r#"title = "寫程式到合併"
name = "merge4"
format = 4

[[step]]
id = "code"
kind = "ai"
prompt = "p/a.md"
gives = ["pr"]

[[step]]
id = "ci"
kind = "program"
action = "fake-facts"
on_fail = { back_to = "code", max = 2 }

[[step]]
id = "approve-merge"
kind = "gate"
title = "合併"
ask = "merge"
reject_to = "code"

[[step]]
id = "m"
kind = "program"
action = "merge"
on_fail = { back_to = "ci", max = 3 }
"#;

const FIX: &str = "判斷：修得了\n讓寫程式的 AI 補上空清單的情況";

impl Rig {
    /// 在跑的那一格交「過」；回下一次在跑的編號（停在關卡時回 `None`）。
    fn pass(&self, job: JobId) -> Option<u64> {
        let run = self.running(job);
        send(
            &self.h,
            job,
            store_common::passed(run, None),
            Actor::Program,
        )
        .unwrap();
        match self.status(job).0 {
            Status::Running { run, .. } => Some(run),
            _ => None,
        }
    }

    /// 在跑的那一格沒做完停下（不過會先照表自動退回，沒做完一定停）；回停下那次的編號。
    fn failed(&self, job: JobId, reason: &str) -> u64 {
        let run = self.running(job);
        let reason = reason.to_string();
        send(&self.h, job, Event::Broken { run, reason }, Actor::Program).unwrap();
        self.stop_run(job)
    }

    fn step(&self, job: JobId) -> usize {
        match self.status(job).0 {
            Status::Running { step, .. } | Status::WaitingYou { step, .. } => step,
            other => panic!("應該在跑或停著，拿到 {other:?}"),
        }
    }

    fn feedback(&self, job: JobId) -> Vec<foreman_core::decide::Feedback> {
        match Reader::open(&self.db).unwrap().job(job).unwrap().unwrap() {
            foreman::store::Read::Ok(r) => r.row.job.feedback,
            foreman::store::Read::Unreadable(u) => panic!("{}", u.error),
        }
    }

    fn last_recovered(&self, job: JobId) -> (Note, String) {
        let history = Reader::open(&self.db).unwrap().history(job).unwrap();
        let h = history
            .iter()
            .rev()
            .find(|h| matches!(h.note, Note::Recovered { .. }))
            .expect("沒有程式動手的紀錄");
        (h.note.clone(), h.actor.clone())
    }

    /// 你本人在網頁按的事（〔合併〕只收網頁按的）。
    fn press(&self, job: JobId, event: Event) {
        let seen = self.status(job).1;
        send(&self.h, job, event, Actor::Web { seen }).unwrap();
    }
}

/// 改得了 → 程式帶著原因退回寫程式那格：那段話先接原本的停下原因、再接查到的與建議，記成不是你給的；歷史記成程式做的；
/// 合併卡的退回統計多一次、算在停下那格名下。同一格再停、你沒處理過（只在別格按過重試也算沒處理過）→ 等你；
/// 你在這一格按過重試之後再停 → 又能自動退回一次。
#[test]
fn fixable_sends_back_with_what_was_found() {
    let mut r = rig("recover-fix", quick);
    let job = r.open_with(FIX2);
    r.pass(job);
    let run = r.failed(job, "同一個測試第二次不穩：worker_systemd::list_empty");
    assert_eq!(did(&r.judged(job, run, FIX)), (Some(Action::Fix), None));
    assert_eq!(r.step(job), 0, "退回寫程式那格、接著跑");
    let f = r.feedback(job);
    let f = f.iter().find(|f| f.from == 1).expect("退回的那段話要留著");
    assert_eq!(
        f.reason,
        "同一個測試第二次不穩：worker_systemd::list_empty\n  查原因的 AI 看了這次停下。查到：原因。\
         它的建議（原本寫給使用者看的）：讓寫程式的 AI 補上空清單的情況"
    );
    assert!(!f.by_you, "不算你說的");
    let (note, actor) = r.last_recovered(job);
    assert_eq!(
        note,
        Note::Recovered {
            step: 1,
            to: 0,
            how: RecoverHow::Fix
        }
    );
    assert_eq!(actor, "program");
    let reader = Reader::open(&r.db).unwrap();
    let row = match reader.job(job).unwrap().unwrap() {
        foreman::store::Read::Ok(x) => x.row,
        foreman::store::Read::Unreadable(u) => panic!("{}", u.error),
    };
    let walked = reader.walked(&row).unwrap();
    let read = |_: &str| Ok("做一件事".to_string());
    let table = foreman_core::snapshot::freeze(FIX2, &read).unwrap().1.table;
    assert_eq!(
        reader.merge_facts(&row, &table, &walked).unwrap().returned,
        vec![(ReturnedBy::Step("checks".to_string()), 1)],
        "退回統計算在停下那格名下"
    );

    // 同一格再停：自動處理過一次、你只在別格按過重試 → 等你（重試只算停在同一格時按的）。
    let other = r.broke(job, r.running(job), false);
    assert_eq!(r.step(job), 0);
    r.press(job, Event::Retry { run: other });
    r.pass(job);
    let second = r.failed(job, "又紅了");
    let code = Hold::DoneOnce.code();
    assert_eq!(
        did(&r.judged(job, second, FIX)),
        (Some(Action::Wait), Some(code))
    );
    // 你按重試（沒做完：同一格重跑）之後再停 → 又能自動退回一次。
    r.press(job, Event::Retry { run: second });
    let third = r.failed(job, "第三次紅");
    assert_eq!(did(&r.judged(job, third, FIX)), (Some(Action::Fix), None));
}

/// 退回跟〔送回去修〕一樣收回「檢查過了就自己合」；開著〔做到好〕時不收。
#[test]
fn fixable_takes_back_the_merge_tick_unless_through() {
    for through in [false, true] {
        let mut r = rig(&format!("recover-fix-grant-{through}"), quick);
        let job = r.open_with(FIX2);
        r.sql("INSERT INTO grants (job_id, what, given, head, actor, at) VALUES (1, 'merge', 1, 'abc', 'web', 0)");
        if through {
            r.sql("INSERT INTO grants (job_id, what, given, head, actor, at) VALUES (1, 'through', 1, NULL, 'web', 0)");
        }
        r.pass(job);
        let run = r.failed(job, "紅了");
        assert_eq!(did(&r.judged(job, run, FIX)).0, Some(Action::Fix));
        let given: i64 = rusqlite::Connection::open(&r.db)
            .unwrap()
            .query_row(
                "SELECT given FROM grants WHERE job_id = 1 AND what = 'merge'",
                [],
                |x| x.get(0),
            )
            .unwrap();
        assert_eq!(given == 1, through, "做到好開著={through}");
    }
}

/// 合併那格沒做完、改得了：借合併關卡的退回處到寫程式那格；你說過、還沒人照做的話不擋（寫程式的 AI 讀得到）。
/// 退回之後你按〔合併〕、又停 → 等你（放行不算處理過）；你按〔送回去修〕之後再停 → 又能自動退回一次，
/// 有話沒人照做時那一下記在合併關卡、不在停下那格，也一樣算。
/// PR 已經合進去了 → 等你、不送。
#[test]
fn fixable_at_merge_goes_back_to_code() {
    let talking = "INSERT INTO said_sorted (job_id, seq, n, kind, gist, quote, src, said_at, at) \
                   VALUES (1, 1, 1, 'talking', '字要多大', '字要多大', 'chat:1#1', 0, 0)";
    let pr = |state: &str| {
        format!(
            "INSERT INTO prs (job_id, number, url, head, state, approved_head, approved_at, updated_at) \
             VALUES (1, 1, 'https://github.com/o/p/pull/1', 'abc', '{state}', NULL, NULL, 0) \
             ON CONFLICT(job_id) DO UPDATE SET state = excluded.state"
        )
    };
    // 走到合併那格沒做完；合併關卡照網頁〔合併〕那樣帶看到的 PR 那一版。
    let from = |r: &Rig, job: JobId, passes: usize| -> u64 {
        for _ in 0..passes {
            r.pass(job);
        }
        let gate = r.stop_run(job);
        let seen = r.status(job).1;
        let mut act = Act::new(job, Event::Approve { run: gate }, Actor::Web { seen });
        act.check = Some(foreman::store::Check::Pr {
            number: 1,
            head: Some("abc".to_string()),
            approve: true,
        });
        r.h.apply(act).unwrap();
        r.broke(job, r.running(job), false)
    };
    let to_merge = |r: &Rig, job: JobId| from(r, job, 2);

    let mut r = rig("recover-fix-merge", quick);
    let job = r.open_with(MERGE4);
    r.sql(&pr("checking"));
    let run = to_merge(&r, job);
    assert_eq!(r.step(job), 3, "停在合併那格");
    r.sql(talking);
    assert_eq!(did(&r.judged(job, run, FIX)), (Some(Action::Fix), None));
    assert_eq!(r.step(job), 0, "到寫程式那格，不是等檢查");
    assert!(matches!(
        r.last_recovered(job).0,
        Note::Recovered { step: 3, to: 0, .. }
    ));
    r.sql("DELETE FROM said_sorted");

    let again = to_merge(&r, job);
    let code = Hold::DoneOnce.code();
    assert_eq!(
        did(&r.judged(job, again, FIX)),
        (Some(Action::Wait), Some(code)),
        "中間只按過〔合併〕：等你"
    );
    let send_back = |run: u64| Event::SendBack {
        run,
        note: "再看一次".to_string(),
    };
    let rejected_at = |r: &Rig| -> i64 {
        rusqlite::Connection::open(&r.db)
            .unwrap()
            .query_row(
                "SELECT json_extract(note, '$.step') FROM history \
                 WHERE job_id = 1 AND kind = 'rejected' ORDER BY seq DESC LIMIT 1",
                [],
                |x| x.get(0),
            )
            .unwrap()
    };
    // 你說過的話還沒人照做時按〔送回去修〕：記成在合併關卡（第 2 格）退回、不是停下那格，照樣算你處理過。
    r.sql("INSERT INTO chat (job_id, who, text, at) VALUES (1, 'you', '字再大一點', 0)");
    r.press(job, send_back(again));
    assert_eq!(rejected_at(&r), 2, "記在合併關卡");
    assert_eq!(r.step(job), 0, "直接到寫程式那格");
    r.sql("UPDATE chat SET settled_at = 1");
    let third = to_merge(&r, job);
    assert_eq!(
        did(&r.judged(job, third, FIX)),
        (Some(Action::Fix), None),
        "在合併關卡退回過：又能自動退回一次"
    );

    // 沒有話沒人照做：照表退到等檢查那格，記在停下那格。
    let fourth = to_merge(&r, job);
    assert_eq!(
        did(&r.judged(job, fourth, FIX)),
        (Some(Action::Wait), Some(code))
    );
    r.press(job, send_back(fourth));
    assert_eq!(rejected_at(&r), 3);
    let fifth = from(&r, job, 1);
    assert_eq!(
        did(&r.judged(job, fifth, FIX)),
        (Some(Action::Fix), None),
        "你送回去修過：又能自動退回一次"
    );

    // PR 已經合進去了。
    let mut r = rig("recover-fix-merged", quick);
    let job = r.open_with(MERGE4);
    r.sql(&pr("checking"));
    let run = to_merge(&r, job);
    r.sql(&pr("merged"));
    let code = Hold::AlreadyMerged.code();
    assert_eq!(
        did(&r.judged(job, run, FIX)),
        (Some(Action::Wait), Some(code))
    );
    assert_eq!(r.stop_run(job), run, "不動");
}

/// 改得了但不在本週、或拿到編輯器改的期間：等你、什麼都不送。
#[test]
fn fixable_waits_when_not_this_week_or_lent() {
    let mut r = rig("recover-fix-later", quick);
    let job = r.open_with(FIX2);
    r.pass(job);
    let run = r.failed(job, "紅了");
    r.sql("UPDATE jobs SET place = 'later', started = 0, version = version + 1");
    let code = Hold::NotThisWeek.code();
    assert_eq!(
        did(&r.judged(job, run, FIX)),
        (Some(Action::Wait), Some(code))
    );
    assert_eq!(r.stop_run(job), run);

    // 拿走的紀錄還開著（正常會同時移到暫停；這裡留在本週，只看 `not_lent` 那道）。
    let mut r = rig("recover-fix-lent", quick);
    let job = r.open_with(FIX2);
    r.pass(job);
    let run = r.failed(job, "紅了");
    r.sql("INSERT INTO code_loans (job_id, n, talk, taken_at, was_going) VALUES (1, 1, 'chat:1', 0, 1)");
    assert_eq!(
        did(&r.judged(job, run, AGAIN)),
        (Some(Action::Wait), Some(REFUSED)),
        "重跑也擋"
    );
    assert_eq!(r.stop_run(job), run);
}

/// 停在合併那格時，程式自動退回跟你按〔送回去修〕（有話沒人照做、直接到寫程式那格）退到同一格：
/// 正式的兩張寫程式表各試一次。以後有人在合併關卡與合併那格中間多加一道關卡、兩邊找的範圍不同，就紅。
#[test]
fn fix_to_matches_fix_from_merge_on_the_real_tables() {
    use foreman::engine::program::github::fix_from_merge;
    use foreman_core::decide::Why;
    use foreman_core::recover::fix_to;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    for file in ["code-change.toml", "small-fix.toml"] {
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        let read = |p: &str| {
            std::fs::read_to_string(dir.join(p))
                .map_err(|_| foreman_core::table::FileError::Missing)
        };
        let table = foreman_core::snapshot::freeze(&text, &read)
            .unwrap()
            .1
            .table;
        let step = table.steps.iter().position(|s| s.id == "merge").unwrap();
        let why = Why::Broken {
            reason: "x".into(),
            doubt: None,
        };
        let status = Status::WaitingYou {
            step,
            run: 9,
            why: why.clone(),
        };
        let (_, gate_to) = fix_from_merge(&status, &table, Some("checking")).unwrap();
        assert_eq!(fix_to(&table, step, &why), Ok(gate_to), "{file}");
        assert_eq!(table.steps[gate_to].id, "implement", "{file}");
    }
}

/// 在編輯器改完交還也算你處理過：交還後同一格再碰巧停下，會再自動重跑一次（不多等你一次）。
#[test]
fn handed_back_counts_as_you_handled_it() {
    let mut r = rig("recover-handed-back", quick);
    let job = r.open_with(AI1);
    let run = r.broke(job, 1, false);
    assert_eq!(did(&r.judged(job, run, AGAIN)).0, Some(Action::Again));
    let second = r.broke(job, r.running(job), false);
    // 交還那一筆（資料檔那層記的，`loan.rs` 的 `hand_back`）：這裡直接寫，只演 `done_once` 的名單。
    r.sql(
        "INSERT INTO history (job_id, seq, at, version, actor, note) \
         SELECT 1, max(seq) + 1, 0, max(version), 'web', '{\"kind\":\"handed_back\",\"step\":0,\"note\":\"改好了\"}' \
         FROM history WHERE job_id = 1",
    );
    assert_eq!(
        did(&r.judged(job, second, AGAIN)),
        (Some(Action::Again), None),
        "交還過：又能自動重跑一次"
    );
}
