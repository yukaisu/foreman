//! 只差「檢查有沒有過」的完成條件，等檢查那格先放行、沒回答（GitHub 沒跑測試，合併前才在這台跑）時，由合併那格合了之後回答：
//! 合併那格交回的逐條結果收下、記得到歷史，工作照常走過合併；沒交的照過；等的時候條件被改了不記、照過。
//! 拿掉 `decide.rs` 的 `answers_checks` 認合併那格，PR 已經合了、工作卻停在合併，這裡會紅。
//!
//! 邊界：表是寫在這裡的格式 3 假表（用 `table::parse` 讀）；「發生的事」全由測試手送，合併那格交的逐條結果直接放進
//! `Event::Passed.report`。合併那格什麼時候交、證據怎麼寫在 `crates/foreman/tests/github_left.rs`；等檢查那格回答的在 `criteria_rules.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman_core::criteria::{ByChecks, Check, Judged, Report, Verdict};
use foreman_core::decide::{Event, Job, Note, Status, Why, decide, new_job};
use foreman_core::table::{Table, parse};
use std::collections::BTreeMap;

const PLAN: &str =
    "[[step]]\nid = \"plan\"\nkind = \"ai\"\nprompt = \"plan.md\"\ngives_criteria = true\n";
const LOCK: &str = "[[step]]\nid = \"ok\"\nkind = \"gate\"\ntitle = \"核准計畫\"\nreject_to = \"plan\"\nlocks_criteria = true\n";
const CODE: &str = "[[step]]\nid = \"code\"\nkind = \"ai\"\nprompt = \"code.md\"\n";
const REVIEW: &str = "[[step]]\nid = \"review\"\nkind = \"ai\"\nprompt = \"review.md\"\nchecks_criteria = true\non_fail = { back_to = \"code\", max = 2 }\n";
const CI: &str = "[[step]]\nid = \"ci\"\nkind = \"program\"\naction = \"wait-ci\"\non_fail = { back_to = \"code\", max = 2 }\n";
const MERGE: &str = "[[step]]\nid = \"merge\"\nkind = \"program\"\naction = \"merge\"\non_fail = { back_to = \"ci\", max = 2 }\n";
const AFTER: &str = "[[step]]\nid = \"after\"\nkind = \"gate\"\ntitle = \"合併後看一下\"\n";

struct W {
    t: Table,
    job: Job,
    notes: Vec<Note>,
}

impl W {
    /// 走到合併那格在跑：審查那格標了第 2 條只差檢查結果，等檢查那格照過、沒回答（先放行）。
    fn at_merge(push_instead: bool) -> W {
        let merge = if push_instead {
            MERGE.replace("action = \"merge\"", "action = \"push-branch\"")
        } else {
            MERGE.to_string()
        };
        let text = format!(
            "format = 3\nname = \"t\"\ntitle = \"示範\"\n{PLAN}{LOCK}{CODE}{REVIEW}{CI}{merge}{AFTER}"
        );
        let t = parse(&text).unwrap_or_else(|p| panic!("測試裡的表寫錯：{p:#?}"));
        let job = new_job(&t, BTreeMap::new()).unwrap();
        let mut w = W {
            t,
            job,
            notes: Vec::new(),
        };
        w.ok(Event::Start);
        w.go("plan");
        w.pass(Report {
            criteria: Some(vec!["甲做到了".to_string(), "乙也做到了".to_string()]),
            judged: None,
        });
        w.go("ok");
        let run = w.run();
        w.ok(Event::Approve { run });
        w.go("code");
        w.pass(Report::default());
        w.go("review");
        w.pass(marked(Verdict::CantTell));
        w.go("ci");
        w.pass(Report::default());
        w.go("merge");
        w
    }
    fn ok(&mut self, ev: Event) {
        let d = decide(&self.t, &self.job, &ev).unwrap_or_else(|r| panic!("{ev:?} 被拒絕：{r:?}"));
        self.job = d.job;
        self.notes = d.notes;
    }
    fn run(&self) -> u64 {
        self.job.status.run().expect("沒有編號")
    }
    fn at(&self) -> &str {
        let s = match &self.job.status {
            Status::Ready { step }
            | Status::Running { step, .. }
            | Status::WaitingYou { step, .. } => *step,
            other => panic!("{other:?} 不在任何一格"),
        };
        &self.t.steps[s].id
    }
    fn go(&mut self, id: &str) {
        for _ in 0..20 {
            if let Status::Ready { .. } = self.job.status {
                self.ok(Event::Next);
            }
            if !matches!(self.job.status, Status::Ready { .. }) {
                assert_eq!(self.at(), id, "停在別格：{:?}", self.job.status);
                return;
            }
        }
        panic!("走不到 {id}");
    }
    fn pass(&mut self, report: Report) {
        let run = self.run();
        self.ok(Event::Passed {
            run,
            facts: BTreeMap::new(),
            children: None,
            report,
        });
    }
    /// 最近一次收下時記的 `Judged`：（達到, 看不出來, 由程式查的）。
    fn judged(&self) -> Option<(u32, u32, u32)> {
        self.notes.iter().find_map(|n| match n {
            Note::Judged {
                met,
                cant_tell,
                by_checks,
                ..
            } => Some((*met, *cant_tell, *by_checks)),
            _ => None,
        })
    }
}

/// 照條件第 1 版的逐條結果：第 1 條達到，第 2 條標了只差檢查結果、判成 `second`。
fn marked(second: Verdict) -> Report {
    let checks = vec![
        Check {
            verdict: Verdict::Met,
            evidence: "看了 a.rs:3".to_string(),
            by_checks: None,
        },
        Check {
            verdict: second,
            evidence: "合併前在這台跑完".to_string(),
            by_checks: Some(ByChecks {
                rest: "看了 b.rs:5".to_string(),
                runs: Vec::new(),
            }),
        },
    ];
    Report {
        criteria: None,
        judged: Some(Judged { version: 1, checks }),
    }
}

#[test]
fn the_merge_step_hands_in_the_answer() {
    let mut w = W::at_merge(false);
    w.pass(marked(Verdict::Met));
    assert_eq!(w.judged(), Some((2, 0, 0)), "合了之後的回答沒記下");
    w.go("after");
}

#[test]
fn a_merge_with_nothing_to_answer_still_passes() {
    let mut w = W::at_merge(false);
    w.pass(Report::default());
    assert_eq!(w.judged(), None);
    w.go("after");
}

#[test]
fn criteria_changed_while_merging_are_not_matched_with_the_old_answer() {
    let mut w = W::at_merge(false);
    w.ok(Event::SetCriteria {
        items: vec!["換過的".to_string(), "乙".to_string()],
        why: "改了".to_string(),
    });
    w.pass(marked(Verdict::Met));
    assert_eq!(w.judged(), None, "拿新條件配舊的判定");
    w.go("after");
}

/// 其他程式格子照舊不收逐條結果。
#[test]
fn other_program_steps_still_refuse_an_answer() {
    let mut w = W::at_merge(true);
    w.pass(marked(Verdict::Met));
    let Status::WaitingYou {
        why: Why::Broken { reason, .. },
        ..
    } = &w.job.status
    else {
        panic!("該停下：{:?}", w.job.status);
    };
    assert!(reason.contains("不是逐條判的格子"), "{reason}");
}
