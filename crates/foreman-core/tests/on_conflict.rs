//! 跟主分支衝突時退回哪一格（步驟表格式 5 的 `on_conflict`）：查表收不收、`decide` 怎麼走、次數怎麼算。
//!
//! 邊界：表是寫在這裡的小表，用 `table::parse` 讀（不查提示詞檔在不在）；事件全由測試手送，沒有真的合併。
//! 只寫在別的格子、格式 4 寫了這類「只錯一處」的表在 `table_problems.rs`；這裡驗合格的表讀出什麼、走起來怎樣。
//! 保護不到：等檢查、合併那兩格什麼時候回報衝突（`foreman/tests/github_wait_conflict.rs`、`github_catch_up.rs`）、結果字記成什麼（`store_runs.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::criteria::Report;
use foreman_core::decide::{Effect, Event, Job, Note, Refusal, Status, Why, decide, new_job};
use foreman_core::table::{BackTo, Body, ProblemCode, Table, parse};
use std::collections::BTreeMap;

/// 實作 → 等 CI → 等你按合併 → 合併 → 收尾。合併那格 `on_fail` 退等 CI，`on_conflict` 退實作（`conflict` 是那一行原文）。
fn table_with(conflict: &str) -> Table {
    let text = format!(
        "format = 5\nname = \"t\"\ntitle = \"示範\"\n\
         [[step]]\nid = \"implement\"\nkind = \"ai\"\nprompt = \"i.md\"\n\
         [[step]]\nid = \"wait-ci\"\nkind = \"program\"\naction = \"wait-ci\"\n\
         on_fail = {{ back_to = \"implement\", max = 3 }}\n\
         [[step]]\nid = \"approve-merge\"\nkind = \"gate\"\ntitle = \"合併\"\nreject_to = \"implement\"\n\
         [[step]]\nid = \"merge\"\nkind = \"program\"\naction = \"merge\"\n\
         on_fail = {{ back_to = \"wait-ci\", max = 3 }}\n{conflict}\
         [[step]]\nid = \"cleanup\"\nkind = \"program\"\naction = \"cleanup\"\n"
    );
    parse(&text).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}\n{text}"))
}

fn table() -> Table {
    table_with("on_conflict = { back_to = \"implement\", max = 2 }\n")
}

const MERGE: usize = 3;
const IMPLEMENT: usize = 0;
const WAIT_CI: usize = 1;

fn passed(run: u64) -> Event {
    Event::Passed {
        run,
        facts: BTreeMap::new(),
        children: None,
        report: Report::default(),
    }
}

fn run_of(job: &Job) -> u64 {
    job.status.run().expect("這個狀態要有編號")
}

fn step_of(job: &Job) -> usize {
    match job.status {
        Status::Running { step, .. } | Status::WaitingYou { step, .. } => step,
        ref other => panic!("沒停在格子上：{other:?}"),
    }
}

/// 送一件事；能往下走就連走到要等外面。回新的工作與這一路記的歷史。
fn send(t: &Table, job: &Job, event: Event) -> (Job, Vec<Note>, Vec<Effect>) {
    let d = decide(t, job, &event)
        .unwrap_or_else(|r| panic!("{event:?} 被拒絕：{r:?}，狀態 {:?}", job.status));
    let (mut j, mut notes, mut effects) = (d.job, d.notes, d.effects);
    while matches!(j.status, Status::Ready { .. }) {
        let d = decide(t, &j, &Event::Next).unwrap();
        j = d.job;
        notes.extend(d.notes);
        effects.extend(d.effects);
    }
    (j, notes, effects)
}

/// 從現在的位置一路往下推（在跑的送過、等你的核准），直到正在做第 `at` 格。
fn drive_to(t: &Table, mut job: Job, at: usize) -> Job {
    for _ in 0..50 {
        if matches!(job.status, Status::Running { step, .. } if step == at) {
            return job;
        }
        let run = run_of(&job);
        job = match job.status {
            Status::Running { .. } => send(t, &job, passed(run)).0,
            Status::WaitingYou { .. } => send(t, &job, Event::Approve { run }).0,
            ref other => panic!("推不下去：{other:?}"),
        };
    }
    panic!("走不到第 {at} 格");
}

fn started(t: &Table) -> Job {
    send(t, &new_job(t, BTreeMap::new()).unwrap(), Event::Start).0
}

fn conflicted(job: &Job, reason: &str) -> Event {
    Event::Conflicted {
        run: run_of(job),
        reason: reason.to_string(),
    }
}

#[test]
fn the_table_reads_on_conflict_like_on_fail() {
    let t = table();
    let Body::Program {
        on_conflict,
        on_fail,
        ..
    } = &t.steps[MERGE].body
    else {
        panic!("合併那格不是程式格子");
    };
    let want = |to: &str, max| {
        Some(BackTo {
            back_to: to.to_string(),
            max,
        })
    };
    assert_eq!(on_conflict, &want("implement", 2));
    assert_eq!(on_fail, &want("wait-ci", 3), "兩個欄位各讀各的");
}

#[test]
fn a_step_after_merge_cannot_send_conflicts_back_past_it() {
    // 合併後面那格（假設也是會衝突的動作）退回合併前面：跟 on_fail 一樣報退回到做了就回不去的格子前面。
    let text = "format = 5\nname = \"t\"\ntitle = \"示範\"\n\
        [[step]]\nid = \"implement\"\nkind = \"ai\"\nprompt = \"i.md\"\n\
        [[step]]\nid = \"merge\"\nkind = \"program\"\naction = \"merge\"\n\
        [[step]]\nid = \"merge-again\"\nkind = \"program\"\naction = \"merge\"\n\
        on_conflict = { back_to = \"implement\", max = 1 }\n";
    let problems = parse(text).unwrap_err();
    let codes: Vec<_> = problems
        .iter()
        .map(|p| (p.code, p.field.as_str()))
        .collect();
    assert_eq!(
        codes,
        [(ProblemCode::BackPastOneWay, "on_conflict.back_to")],
        "{problems:#?}"
    );
}

#[test]
fn a_conflict_goes_back_to_implement_and_counts_apart_from_failures() {
    let t = table();
    let job = drive_to(&t, started(&t), MERGE);
    let (job, notes, _) = send(&t, &job, conflicted(&job, "衝突的檔：a.rs"));
    assert_eq!(step_of(&job), IMPLEMENT, "{:?}", job.status);
    assert_eq!(job.conflicts, BTreeMap::from([(MERGE, 1)]));
    assert!(
        job.backs.is_empty(),
        "衝突不吃不過的退回次數：{:?}",
        job.backs
    );
    assert!(
        notes.iter().any(|n| matches!(n, Note::WentBack { step: MERGE, to: IMPLEMENT, nth: 1, max: 2, reason } if reason.contains("a.rs"))),
        "{notes:?}"
    );
    assert!(
        job.feedback
            .iter()
            .any(|f| f.from == MERGE && f.reason.contains("a.rs") && !f.by_you),
        "原因給實作那格看：{:?}",
        job.feedback
    );

    // 合併那格不過（你按完又多了改動）照 on_fail 退等 CI，記在 backs，衝突次數不動。
    let job = drive_to(&t, job, MERGE);
    let (job, _, _) = send(
        &t,
        &job,
        Event::Failed {
            run: run_of(&job),
            reason: "多了一版".to_string(),
        },
    );
    assert_eq!(step_of(&job), WAIT_CI);
    assert_eq!(job.backs, BTreeMap::from([(MERGE, 1)]));
    assert_eq!(job.conflicts, BTreeMap::from([(MERGE, 1)]));
}

#[test]
fn the_third_conflict_stops_like_broken_and_retry_reruns_merge_with_a_fresh_count() {
    let t = table();
    let mut job = drive_to(&t, started(&t), MERGE);
    for nth in 1..=2 {
        job = send(&t, &job, conflicted(&job, "衝突的檔：a.rs")).0;
        assert_eq!(step_of(&job), IMPLEMENT);
        assert_eq!(job.conflicts, BTreeMap::from([(MERGE, nth)]));
        job = drive_to(&t, job, MERGE);
    }
    let run = run_of(&job);
    let (job, _, effects) = send(&t, &job, conflicted(&job, "衝突的檔：a.rs"));
    let Status::WaitingYou {
        step: MERGE,
        why: Why::Broken { reason, .. },
        ..
    } = &job.status
    else {
        panic!("第 3 次衝突要照沒做完停在合併那格：{:?}", job.status);
    };
    assert!(
        reason.contains("退回給 AI 2 次") && reason.contains("a.rs"),
        "{reason}"
    );
    assert!(
        effects.contains(&Effect::Stop { step: MERGE, run }),
        "{effects:?}"
    );

    // 按重試：重跑合併那格（不是被 on_fail 送去等 CI），這一格的衝突次數歸零。
    let (job, notes, _) = send(&t, &job, Event::Retry { run: run_of(&job) });
    assert_eq!(step_of(&job), MERGE, "{:?}", job.status);
    assert!(matches!(job.status, Status::Running { .. }));
    assert!(job.conflicts.is_empty(), "{:?}", job.conflicts);
    assert!(notes.iter().any(|n| matches!(
        n,
        Note::Retried {
            step: MERGE,
            to: MERGE
        }
    )));
    // 還衝突就再交給 AI。
    let (job, _, _) = send(&t, &job, conflicted(&job, "衝突的檔：a.rs"));
    assert_eq!(step_of(&job), IMPLEMENT);
    assert_eq!(job.conflicts, BTreeMap::from([(MERGE, 1)]));
}

#[test]
fn without_on_conflict_a_conflict_stops_and_retry_reruns_merge() {
    for t in [table_with(""), {
        // 格式 4 的表（沒有 on_conflict 這一欄）照樣收衝突、停下。
        let text = "format = 4\nname = \"t\"\ntitle = \"示範\"\n\
            [[step]]\nid = \"implement\"\nkind = \"ai\"\nprompt = \"i.md\"\n\
            [[step]]\nid = \"wait-ci\"\nkind = \"program\"\naction = \"wait-ci\"\n\
            [[step]]\nid = \"approve-merge\"\nkind = \"gate\"\ntitle = \"合併\"\n\
            [[step]]\nid = \"merge\"\nkind = \"program\"\naction = \"merge\"\n\
            on_fail = { back_to = \"wait-ci\", max = 3 }\n";
        parse(text).unwrap()
    }] {
        let job = drive_to(&t, started(&t), MERGE);
        let (job, _, _) = send(&t, &job, conflicted(&job, "衝突的檔：a.rs"));
        let Status::WaitingYou {
            step: MERGE,
            why: Why::Broken { reason, .. },
            ..
        } = &job.status
        else {
            panic!("沒寫 on_conflict 要停在合併那格：{:?}", job.status);
        };
        assert!(reason.contains("步驟表沒寫衝突時退回哪裡"), "{reason}");
        assert!(job.conflicts.is_empty() && job.backs.is_empty());
        let (job, _, _) = send(&t, &job, Event::Retry { run: run_of(&job) });
        assert!(
            matches!(job.status, Status::Running { step: MERGE, .. }),
            "按重試重跑合併那格，不是去等 CI：{:?}",
            job.status
        );
    }
}

#[test]
fn a_conflict_is_only_taken_from_the_running_step_with_its_run() {
    let t = table();
    let job = drive_to(&t, started(&t), MERGE);
    let stale = Event::Conflicted {
        run: run_of(&job) + 1,
        reason: "x".to_string(),
    };
    assert!(matches!(
        decide(&t, &job, &stale),
        Err(Refusal::StaleRun { .. })
    ));
    // 停在關卡等你時送衝突：現在不收。
    let gate = drive_to(&t, started(&t), WAIT_CI);
    let (gate, _, _) = send(&t, &gate, passed(run_of(&gate)));
    assert!(matches!(
        gate.status,
        Status::WaitingYou { why: Why::Gate, .. }
    ));
    assert_eq!(
        decide(&t, &gate, &conflicted(&gate, "x")).unwrap_err(),
        Refusal::NotNow
    );
}

#[test]
fn rejecting_at_a_gate_before_merge_keeps_the_merge_conflict_count() {
    // 你在關卡退回只清「退回到的那格到關卡之間」的次數；合併在關卡後面，不在範圍裡（跟 backs 一樣）。
    let t = table();
    let job = drive_to(&t, started(&t), MERGE);
    let (job, _, _) = send(&t, &job, conflicted(&job, "x"));
    let job = drive_to(&t, job, WAIT_CI);
    let (job, _, _) = send(&t, &job, passed(run_of(&job)));
    let (job, _, _) = send(
        &t,
        &job,
        Event::Reject {
            run: run_of(&job),
            note: "再改".to_string(),
        },
    );
    assert_eq!(step_of(&job), IMPLEMENT);
    assert_eq!(job.conflicts, BTreeMap::from([(MERGE, 1)]));
}

#[test]
fn retrying_a_failed_merge_also_clears_its_conflict_count() {
    // 衝突退回一次之後，合併那格不過到 on_fail 用完、停在「不過」：你按重試照 on_fail 退回，這一格的衝突次數一起歸零。
    let t = table();
    let job = drive_to(&t, started(&t), MERGE);
    let (mut job, _, _) = send(&t, &job, conflicted(&job, "x"));
    assert_eq!(job.conflicts, BTreeMap::from([(MERGE, 1)]));
    for _ in 0..4 {
        job = drive_to(&t, job, MERGE);
        job = send(
            &t,
            &job,
            Event::Failed {
                run: run_of(&job),
                reason: "多了一版".to_string(),
            },
        )
        .0;
    }
    assert!(
        matches!(
            job.status,
            Status::WaitingYou {
                step: MERGE,
                why: Why::Failed { .. },
                ..
            }
        ),
        "{:?}",
        job.status
    );
    assert_eq!(job.conflicts, BTreeMap::from([(MERGE, 1)]));
    let (job, _, _) = send(&t, &job, Event::Retry { run: run_of(&job) });
    assert_eq!(step_of(&job), WAIT_CI);
    assert!(job.conflicts.is_empty(), "{:?}", job.conflicts);
    assert!(job.backs.is_empty());
}
