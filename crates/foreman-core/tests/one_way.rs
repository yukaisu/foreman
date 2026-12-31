//! 合併過就回不去：`switch::passed_one_way` 在每種位置判得對，換版（`plan`）照它擋，查表擋住退回到合併前的表。
//! 換回（`job switch-back`、`upgrade undo`）的那道擋在資料檔那一側（`store/apply.rs` 的 `put_back`），由 tests/github_flow.rs 守。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::decide::{Job, Status, Why, new_job};
use foreman_core::snapshot::{Frozen, freeze};
use foreman_core::switch::{How, SwitchProblem, passed_one_way, plan};
use foreman_core::table::FileError;
use std::collections::BTreeMap;

fn frozen(body: &str) -> Frozen {
    let text = format!("format = 1\nname = \"t\"\ntitle = \"示範\"\n{body}");
    let read = |rel: &str| -> Result<String, FileError> { Ok(format!("{rel} 的內容")) };
    freeze(&text, &read)
        .unwrap_or_else(|p| panic!("表寫錯：{p:#?}"))
        .1
}

fn ai(id: &str) -> String {
    format!("[[step]]\nid = \"{id}\"\nkind = \"ai\"\nprompt = \"{id}.md\"\n")
}

fn prog(id: &str, action: &str) -> String {
    format!("[[step]]\nid = \"{id}\"\nkind = \"program\"\naction = \"{action}\"\n")
}

/// 實作 → 等 CI → 合併 → 交接。
fn table() -> String {
    format!(
        "{}{}{}{}",
        ai("impl"),
        prog("wait-ci", "wait-ci"),
        prog("merge", "merge"),
        ai("handoff")
    )
}

/// 進過第 0～`upto` 格（含）、狀態是 `status` 的工作。
fn job(f: &Frozen, upto: usize, status: Status) -> Job {
    let mut j = new_job(&f.table, BTreeMap::new()).unwrap();
    for k in 0..=upto {
        j.entries.insert(k, 1);
    }
    j.last_run = 9;
    j.status = status;
    j
}

fn waiting(step: usize) -> Status {
    Status::WaitingYou {
        step,
        run: 9,
        why: Why::Broken {
            reason: "x".to_string(),
            doubt: None,
        },
    }
}

#[test]
fn passed_one_way_in_six_positions() {
    let f = frozen(&table());
    let t = &f.table;
    // 合併前（在等 CI）、停在合併等你、合併不過退回等 CI 後：都還沒合。
    assert_eq!(
        passed_one_way(&job(&f, 1, Status::Ready { step: 1 }), t),
        None
    );
    assert_eq!(passed_one_way(&job(&f, 2, waiting(2)), t), None);
    assert_eq!(
        passed_one_way(&job(&f, 2, waiting(1)), t),
        None,
        "退回等 CI"
    );
    // 正在合、合併後、走完：走過了。
    assert_eq!(
        passed_one_way(&job(&f, 2, Status::Running { step: 2, run: 9 }), t),
        Some("merge")
    );
    assert_eq!(passed_one_way(&job(&f, 3, waiting(3)), t), Some("merge"));
    assert_eq!(passed_one_way(&job(&f, 3, Status::Done), t), Some("merge"));
    // 合併那格沒進過（被條件跳過）：不算。
    let mut skipped = job(&f, 3, waiting(3));
    skipped.entries.remove(&2);
    assert_eq!(passed_one_way(&skipped, t), None);
}

#[test]
fn switching_a_merged_job_must_stay_after_the_merge() {
    let old = frozen(&table());
    let merged = job(&old, 3, waiting(3));
    // 新版多一格在交接前：照新版接著走仍在合併後面，照收。
    let new = frozen(&format!(
        "{}{}{}{}{}",
        ai("impl"),
        prog("wait-ci", "wait-ci"),
        prog("merge", "merge"),
        ai("notes"),
        ai("handoff")
    ));
    assert!(plan(&merged, &old, &new, &How::MoveOn).is_ok());
    // 退回到合併前：不收。
    let back = How::MoveBack {
        to: "impl".to_string(),
        why: "重做".to_string(),
    };
    let problems = plan(&merged, &old, &new, &back).unwrap_err();
    assert!(
        problems.contains(&SwitchProblem::PastOneWay {
            step: "merge".to_string()
        }),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.to_string().contains("不能換回舊版、不能退回它前面"))
    );
    // 新版沒有合併那格：不收。
    let no_merge = frozen(&format!(
        "{}{}{}",
        ai("impl"),
        prog("wait-ci", "wait-ci"),
        ai("handoff")
    ));
    let problems = plan(&merged, &old, &no_merge, &How::MoveOn).unwrap_err();
    assert!(
        problems.contains(&SwitchProblem::PastOneWay {
            step: "merge".to_string()
        }),
        "{problems:?}"
    );
    // 還沒合的照舊能退回。
    let before = job(&old, 1, waiting(1));
    assert!(plan(&before, &old, &new, &back).is_ok());
}

#[test]
fn a_table_that_sends_work_back_past_the_merge_is_refused() {
    let bad = format!(
        "format = 1\nname = \"t\"\ntitle = \"示範\"\n{}{}{}{}on_fail = {{ back_to = \"wait-ci\", max = 1 }}\n",
        ai("impl"),
        prog("wait-ci", "wait-ci"),
        prog("merge", "merge"),
        ai("handoff")
    );
    let read = |rel: &str| -> Result<String, FileError> { Ok(format!("{rel} 的內容")) };
    let problems = freeze(&bad, &read).unwrap_err();
    assert!(
        problems
            .iter()
            .any(|p| p.detail.contains("會退回到 merge 之前")),
        "{problems:#?}"
    );
}
