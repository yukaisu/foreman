//! 進度格（`progress`）：一般工作、討論類各一份格式 2 的假表，照表真的走一遍，逐格比 `track` 與 `at`。
//!
//! 邊界：工作是用 `decide` 走出來的（同 `tests/needs_you.rs`），期望的段名照 `PROGRESS_WORK`／
//! `PROGRESS_TOPIC` 查位置，不抄數字。沒標的格子：中間的往前找、開頭的往後找。
//! 保護不到：讀資料檔時做完的工作讀回表算進度格、讀壞不連累（`crates/foreman/tests/store_read_each.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::criteria::Report;
use foreman_core::decide::{Event, Job, Status, decide, new_job};
use foreman_core::progress::{Progress, Track, progress};
use foreman_core::table::{PROGRESS_TOPIC, PROGRESS_WORK, Table, parse};
use std::collections::BTreeMap;

/// 一般工作：開頭一格沒標（往後找到「計畫」）、寫程式後面接一格沒標的（往前算「實作」）。
const WORK: &str = r#"format = 2
name = "w"
title = "一般工作"

[[step]]
id = "warm"
kind = "ai"
prompt = "warm.md"

[[step]]
id = "plan"
kind = "ai"
prompt = "plan.md"
progress = "plan"

[[step]]
id = "approve"
kind = "gate"
title = "核准計畫"
ask = "approve_plan"
progress = "approve"

[[step]]
id = "code"
kind = "ai"
prompt = "code.md"
progress = "implement"

[[step]]
id = "test"
kind = "ai"
prompt = "test.md"

[[step]]
id = "review"
kind = "ai"
prompt = "review.md"
progress = "review"

[[step]]
id = "merge"
kind = "gate"
title = "合併"
ask = "merge"
progress = "merge"
"#;

const TOPIC: &str = r#"format = 2
name = "t"
title = "討論"

[[step]]
id = "dig"
kind = "ai"
prompt = "dig.md"
progress = "research"

[[step]]
id = "take"
kind = "gate"
title = "初步看法"
ask = "first_take"
progress = "first_take"

[[step]]
id = "end"
kind = "ai"
prompt = "end.md"
progress = "conclude"
"#;

fn table(text: &str) -> Table {
    parse(text).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}"))
}

fn send(t: &Table, job: &Job, e: Event) -> Job {
    let mut j = decide(t, job, &e)
        .unwrap_or_else(|r| panic!("{e:?} 被拒：{r:?}"))
        .job;
    while matches!(j.status, Status::Ready { .. }) {
        j = decide(t, &j, &Event::Next).unwrap().job;
    }
    j
}

fn run(j: &Job) -> u64 {
    j.status.run().unwrap()
}

/// 停在第幾格；還沒開始、做完、取消是 `None`。
fn here(j: &Job) -> Option<usize> {
    match &j.status {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::WaitingChildren { step, .. }
        | Status::Halted { step } => Some(*step),
        Status::Pending | Status::Done | Status::Cancelled => None,
    }
}

fn opened(t: &Table) -> Job {
    new_job(t, BTreeMap::new()).unwrap()
}

/// 往下推一格：在跑的交回通過、停在關卡的核准。
fn step(t: &Table, j: &Job) -> Job {
    match &j.status {
        Status::Running { .. } => send(
            t,
            j,
            Event::Passed {
                run: run(j),
                facts: BTreeMap::new(),
                children: None,
                report: Report::default(),
            },
        ),
        Status::WaitingYou { .. } => send(t, j, Event::Approve { run: run(j) }),
        other => panic!("推不動 {other:?}"),
    }
}

fn at(track: Track, word: &str) -> Option<Progress> {
    let at = track.stages().iter().position(|w| *w == word).unwrap();
    Some(Progress { track, at })
}

/// 從開始走到做完，每停一格比一次；`want` 是每一格（照表順序）期望算到的段名。
fn walk(t: &Table, track: Track, want: &[&str]) {
    let mut j = send(t, &opened(t), Event::Start);
    for (i, w) in want.iter().enumerate() {
        assert_eq!(here(&j), Some(i), "應該停在第 {i} 格：{:?}", j.status);
        assert_eq!(
            progress(t, &j),
            at(track, w),
            "第 {i} 格「{}」",
            t.steps[i].id
        );
        j = step(t, &j);
    }
    assert_eq!(j.status, Status::Done);
    let last = track.stages().len() - 1;
    assert_eq!(
        progress(t, &j),
        Some(Progress { track, at: last }),
        "做完要全滿"
    );
}

#[test]
fn work_track_follows_each_step() {
    let t = table(WORK);
    walk(
        &t,
        Track::Work,
        &[
            "plan",
            "plan",
            "approve",
            "implement",
            "implement",
            "review",
            "merge",
        ],
    );
    assert_eq!(Track::Work.code(), "work");
    assert_eq!(Track::Work.stages(), PROGRESS_WORK);
}

#[test]
fn topic_track_follows_each_step() {
    let t = table(TOPIC);
    walk(&t, Track::Topic, &["research", "first_take", "conclude"]);
    assert_eq!(Track::Topic.code(), "topic");
    assert_eq!(Track::Topic.stages(), PROGRESS_TOPIC);
}

#[test]
fn not_started_is_the_first_stage_and_cancelled_is_none() {
    let t = table(WORK);
    let j = opened(&t);
    assert_eq!(j.status, Status::Pending);
    assert_eq!(
        progress(&t, &j),
        at(Track::Work, "plan"),
        "還沒開始算第一格那段"
    );
    let c = send(&t, &j, Event::Cancel);
    assert_eq!(c.status, Status::Cancelled);
    assert_eq!(progress(&t, &c), None, "取消的不畫");
}

/// 做到一半被停掉：照停的那格算。
#[test]
fn halted_counts_where_it_stopped() {
    let t = table(WORK);
    let mut j = send(&t, &opened(&t), Event::Start);
    while here(&j) != Some(3) {
        j = step(&t, &j);
    }
    let h = send(&t, &j, Event::Halt);
    assert!(
        matches!(h.status, Status::Halted { step: 3 }),
        "{:?}",
        h.status
    );
    assert_eq!(progress(&t, &h), at(Track::Work, "implement"));
}

/// 格式 1 的表、或格式 2 整張都沒標，沒有進度格；停的格子超出表（手改的工作）也沒有。
#[test]
fn no_stage_marks_means_none() {
    let f1 = table(
        &WORK
            .replace("format = 2", "format = 1")
            .replace("progress = ", "# progress = ")
            .replace("ask = ", "# ask = "),
    );
    let j = send(&f1, &opened(&f1), Event::Start);
    assert_eq!(progress(&f1, &j), None, "格式 1");

    let bare = table(&WORK.replace("progress = ", "# progress = "));
    let j = send(&bare, &opened(&bare), Event::Start);
    assert_eq!(progress(&bare, &j), None, "格式 2 沒標");

    let t = table(WORK);
    let mut j = opened(&t);
    j.status = Status::Halted { step: 99 };
    assert_eq!(progress(&t, &j), None, "格子超出表");
}

/// 表只有一格。
#[test]
fn single_step_table() {
    let t = table(
        "format = 2\nname = \"one\"\ntitle = \"一格\"\n[[step]]\nid = \"a\"\nkind = \"ai\"\nprompt = \"a.md\"\nprogress = \"review\"\n",
    );
    let j = send(&t, &opened(&t), Event::Start);
    assert_eq!(progress(&t, &j), at(Track::Work, "review"));
    let d = step(&t, &j);
    assert_eq!(
        progress(&t, &d),
        Some(Progress {
            track: Track::Work,
            at: 4
        })
    );
}
