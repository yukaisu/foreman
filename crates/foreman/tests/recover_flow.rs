//! 查停下原因的 AI 查完之後，巡查照答案動手（`store/checkup.rs` 的 `act`）：判「碰巧」就由程式重跑停下那一格，
//! 同一格自動重跑過、你還沒按過就等你；其他答案與一律等你的幾種只記為什麼。
//!
//! 邊界：用 `checkup_flow.rs` 的 `Rig`（假的系統、時間、查的工人；真的資料檔、寫入、`Watcher`）。
//! 判斷表每一格的例子在 `foreman-core/tests/recover_rules.rs`，這裡只演資料檔那層查得對、送得到、記得下。
//! 保護不到：資料檔暫時寫不進去、下一輪再判那條路（要讓寫入那支中途出錯，這套假的做不到）。

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::checkup_flow::{AI1, MERGE1, Rig, quick, rig};
use foreman::store::checkup::{Action, Checkup, REFUSED};
use foreman::store::read::Reader;
use foreman::store::{Act, Actor, JobId, StoreError};
use foreman_core::decide::{Event, Note, Refusal, Status};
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
    let rows: [Case; 8] = [
        (
            "修得了",
            AI1,
            false,
            vec![],
            "判斷：修得了\n退回去",
            Action::Wait,
            Some(Hold::FixLater.code()),
        ),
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

/// 時好時壞停下、程式照答案重跑：之前不穩的不算第二次（跟你按重試一樣從頭數）。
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
}
