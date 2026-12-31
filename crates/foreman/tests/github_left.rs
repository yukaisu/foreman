//! 這台電腦只查了排版和語法、測試留給 GitHub 時（派工單的 `left`），等檢查與合併兩格逐台核對那幾關真的綠了：
//! 被跳過、沒出現、一直排隊都不算過。等檢查那格先放行、記成靠這台判的（不留言、不在這台跑）；合併那格在這台電腦整套跑過、
//! 過了才合，沒過退回。只差檢查結果的條件在哪一格、怎麼回答也在這裡測。
//! 名單是空的（沒留東西給 GitHub）照舊。
//! 這台那次只跑了專案登記 `pick` 挑出來的那幾類（`LocalPass::picked`）時同一套：等檢查那格先放行、合併那格整套補跑，
//! GitHub 全綠時條件照樣答成達到（`picked_` 開頭那幾支）。
//!
//! 邊界：直接叫兩格的函式，git、檢查腳本、假 GitHub 都是真的在跑；派工單的 `left` 與「這台電腦最近一次檢查」由這裡給
//! （從資料檔讀出來那段在 `store_left.rs`）。關名照 GitHub 上實際的寫法（`rust (1)`；整關跳過時只列一列 `rust`）。
//! 保護不到：真的 GitHub 清單裡排隊中的關長什麼樣（照 `wait_ci::word` 認得的狀態字寫）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::BackgroundDone;
use foreman::engine::program::github::{merge, wait_ci};
use foreman::engine::program::message::{LocalRed, ProgramOrder, ProgramOutcome};
use foreman_core::criteria::{ByChecks, Check, Judged, Verdict};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use workspace_common::no_machine::{Desk, GATES, Scene, ready};
use workspace_common::{act_with, broken, failed, now_ms, pr_of};

const SCRIPT: &str = "scripts/checks.sh";
/// 登記的檢查腳本：每跑一次在 `runs/ran` 多一行；有 `runs/red` 就回一個紅的；有 `runs/left` 就說還留了 `test` 給 GitHub。
const CHECKS: &str = r#"#!/bin/sh
D=$(cd "$(dirname "$FOREMAN_REPORT")/.." && pwd)
echo x >> "$D/ran"
echo "may=${FOREMAN_MAY_LEAVE:-}" >> "$D/may"
red=; [ -e "$D/red" ] && red='"a::b"'
left=; [ -e "$D/left" ] && left=',"left":["test"]'
printf '{"format":1,"total":3,"red":[%s],"skipped":[]%s}' "$red" "$left" > "$FOREMAN_REPORT"
[ -z "$red" ]
"#;
/// 留給 GitHub 的關。
const LEFT: [&str; 3] = ["test", "rust (1)", "rust (2)"];
/// 等不完的時間：要「還沒等滿」時用。
const LONG: u64 = 600_000;
/// 很快就滿的時間：要「等滿了」時用。等檢查那格另把 PR 記下的時刻往前推一小時。
const SHORT: u64 = 30;

struct Rig {
    d: Desk,
    /// 「多久沒出現算沒跑」（毫秒）。
    no_checks: u64,
    /// 派工單的 `local_only`：等檢查那格是靠這台電腦判過的。
    waited: bool,
    /// 派工單的 `left`。
    left: Vec<String>,
}

/// 開好 PR；這台電腦最近一次檢查跑的內容跟 PR 一樣，但只查了排版和語法（留了 `LEFT` 給 GitHub）。
fn rig(name: &str) -> Rig {
    let main: &[(&str, Option<&[u8]>)] = &[(SCRIPT, Some(CHECKS.as_bytes()))];
    let (mut d, _) = ready(&format!("left-{name}"), main, |_| {});
    let local = d.local.as_mut().unwrap();
    local.flaky = 0;
    local.left = names(&LEFT);
    std::fs::create_dir_all(d.site.dir.join("runs")).unwrap();
    Rig {
        d,
        no_checks: LONG,
        waited: false,
        left: names(&LEFT),
    }
}

/// 同 `rig`，但這台那次跑了全部測試裡挑出來的那幾類、過了（沒留東西給 GitHub）。
fn picked_rig(name: &str) -> Rig {
    let mut r = rig(name);
    let local = r.d.local.as_mut().unwrap();
    local.left = Vec::new();
    local.picked = true;
    r.left = Vec::new();
    r
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|n| (*n).to_string()).collect()
}

/// 清單上的一列：跑完的寫結論，還沒跑完的寫狀態。
fn row(name: &str, word: &str) -> Value {
    let done = matches!(word, "SUCCESS" | "SKIPPED" | "NEUTRAL");
    json!({"__typename": "CheckRun", "name": name, "workflowName": "CI",
           "status": if done { "COMPLETED" } else { word },
           "conclusion": if done { word } else { "" }})
}

fn rows(list: &[(&str, &str)]) -> Vec<Value> {
    list.iter().map(|(n, w)| row(n, w)).collect()
}

impl Rig {
    fn show(&self, rows: Vec<Value>) {
        self.d.show(&Scene {
            rows,
            api: BTreeMap::new(),
        });
    }

    /// 這一版從一小時前就在等（等檢查那格從 PR 記下的時刻算），而且很快就滿。
    fn long_ago(&mut self) {
        self.d.pr.updated_at = Some(now_ms() - 3_600_000);
        self.no_checks = SHORT;
    }

    fn act_as(&mut self, gate: &str, short: bool) -> ProgramOutcome {
        self.act_for(gate, short, None)
    }

    /// `work` 是時限前一分鐘之外還給幾毫秒做事（沒給照 `short`）。
    fn act_for(&mut self, gate: &str, short: bool, work: Option<i64>) -> ProgramOutcome {
        let order = self.order_for(gate, short, work);
        act_with(&order, &mut |_| Ok(())).unwrap()
    }

    fn order_for(&mut self, gate: &str, short: bool, work: Option<i64>) -> ProgramOrder {
        let mut order = self.d.order(gate, short);
        if let Some(ms) = work {
            order.deadline = Some(now_ms() + 60_000 + ms);
        }
        let github = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
        github.no_checks_ms = Some(self.no_checks);
        github.local_only = self.waited && gate == "merge";
        github.left = self.left.clone();
        order
    }

    /// 合併那格帶著還沒答的條件（`waiting`）走完，交回整份結果（看得到 `judged`）。
    fn merge_with(&mut self, waiting: Judged) -> BackgroundDone {
        self.merge_marked(waiting, &mut |_| Ok(()))
    }

    /// 同上，每個記號先交給 `mark`（在某一步之後改假 GitHub 用）。
    fn merge_marked(
        &mut self,
        waiting: Judged,
        mark: &mut dyn FnMut(&str) -> Result<(), String>,
    ) -> BackgroundDone {
        let mut order = self.order_for("merge", false, None);
        let github = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
        github.waiting = Some(waiting);
        merge::run(&order, mark).unwrap()
    }

    /// 等檢查那格帶著還沒答的條件（`waiting`）走完，交回整份結果。
    fn wait_with(&mut self, waiting: Judged) -> BackgroundDone {
        let mut order = self.order_for("wait-ci", false, None);
        let github = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
        github.waiting = Some(waiting);
        wait_ci::run(&order, &mut |_| Ok(())).unwrap()
    }

    fn act(&mut self, gate: &str) -> ProgramOutcome {
        self.act_as(gate, false)
    }

    fn ran(&self) -> usize {
        let text = std::fs::read_to_string(self.d.site.dir.join("runs/ran"));
        text.unwrap_or_default().lines().count()
    }

    fn red(&self) {
        std::fs::write(self.d.site.dir.join("runs/red"), "").unwrap();
    }

    fn comments(&self) -> Vec<String> {
        self.d.site.hub_state().prs[0].comments.clone()
    }

    /// 這一格照 `want` 走完：`Waits` 用短時限叫。
    fn goes(&mut self, gate: &str, want: &Want, case: &str) {
        let at = format!("{gate}、{case}");
        let head = self.d.head();
        match want {
            Want::Pass => {
                let pr = pr_of(&self.act(gate));
                let state = if gate == "merge" {
                    "merged"
                } else {
                    "mergeable"
                };
                assert_eq!((pr.state.as_str(), pr.local_only), (state, false), "{at}");
                assert_eq!(self.ran(), 0, "{at}：GitHub 全過不用在這台跑");
                assert_eq!(self.comments(), [""; 0], "{at}");
            }
            Want::Waits => {
                let why = broken(self.act_as(gate, true));
                assert!(why.contains("還沒有結果"), "{at}：{why}");
                assert_eq!((self.d.merges(), self.ran()), (0, 0), "{at}");
            }
            // 測試還沒人跑：先放行、記成靠這台判的（合併卡換一句），不留言、不在這台跑；合併那格補跑。
            Want::NotRun(_) if gate == "wait-ci" => {
                let pr = pr_of(&self.act(gate));
                assert_eq!(
                    (pr.state.as_str(), &pr.head, pr.local_only),
                    ("mergeable", &head, true),
                    "{at}"
                );
                assert_eq!((self.d.merges(), self.ran()), (0, 0), "{at}");
                assert_eq!(self.comments(), [""; 0], "{at}：補跑過才留言");
            }
            Want::NotRun(list) => {
                let pr = pr_of(&self.act(gate));
                assert_eq!((pr.state.as_str(), &pr.head), ("merged", &head), "{at}");
                assert_eq!(
                    (self.d.merges(), self.ran()),
                    (1, 1),
                    "{at}：在這台跑過一次才合"
                );
                let comments = self.comments();
                let quoted: Vec<String> = list.split('、').map(|n| format!("`{n}`")).collect();
                let start = format!("GitHub 沒有跑這一版留給它的測試（{}）", quoted.join("、"));
                assert_eq!(comments.len(), 1, "{at}：{comments:?}");
                assert!(comments[0].starts_with(&start), "{at}：{}", comments[0]);
            }
        }
    }
}

/// 清單上的幾列：（關名、狀態字）。
type Rows<'a> = &'a [(&'a str, &'a str)];
/// （名字、清單、等滿了沒、結果）
type Case<'a> = (&'a str, Rows<'a>, bool, Want);

enum Want {
    /// GitHub 全過，照綠的走，不在這台跑。
    Pass,
    /// 還沒有結果，等到時限。
    Waits,
    /// 這幾台沒跑：等檢查那格先放行（`Stand::Later`），合併那格在這台跑過、過了才合。
    NotRun(&'static str),
}

/// `left.rs` 檔頭那張表每一列，兩格各走一遍。拿掉 `settle` 裡核對那行，跳過、沒出現、排隊、一個都沒有那幾列紅。
#[test]
fn every_row_of_the_table_in_both_gates() {
    use Want::*;
    let all: &[(&str, &str)] = &[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SUCCESS"),
    ];
    let one_skipped: &[(&str, &str)] = &[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SKIPPED"),
    ];
    let whole_skipped: &[(&str, &str)] = &[("test", "SUCCESS"), ("rust", "SKIPPED")];
    let missing: &[(&str, &str)] = &[("test", "SUCCESS"), ("rust (1)", "SUCCESS")];
    let queued: &[(&str, &str)] = &[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "QUEUED"),
    ];
    let running: &[(&str, &str)] = &[
        ("test", "SUCCESS"),
        ("rust (1)", "QUEUED"),
        ("rust (2)", "IN_PROGRESS"),
    ];
    let others_queued: &[(&str, &str)] = &[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SUCCESS"),
        ("別家的檢查", "QUEUED"),
    ];
    let cases: &[Case] = &[
        ("all-green", all, true, Pass),
        // 跳過的不用等：沒滿也馬上算沒跑。
        ("one-skipped", one_skipped, false, NotRun("rust (2)")),
        (
            "whole-skipped",
            whole_skipped,
            false,
            NotRun("rust (1)、rust (2)"),
        ),
        ("missing-early", missing, false, Waits),
        ("missing-due", missing, true, NotRun("rust (2)")),
        ("queued-early", queued, false, Waits),
        ("queued-due", queued, true, NotRun("rust (2)")),
        // GitHub 開始跑了：等它，不在這台跑。
        ("running", running, true, Waits),
        ("nothing-due", &[], true, NotRun("test、rust (1)、rust (2)")),
        ("others-queued", others_queued, true, Waits),
    ];
    for (case, list, due, want) in cases {
        for gate in GATES {
            let mut r = rig(&format!("{case}-{gate}"));
            if *due {
                r.long_ago();
            }
            r.show(rows(list));
            r.goes(gate, want, case);
        }
    }
}

/// 名單是空的（舊的派工單、沒留東西給 GitHub）：跳過的照舊不影響，全綠以外的那一台被跳過也照樣過。
#[test]
fn without_a_list_nothing_changes() {
    let list: &[(&str, &str)] = &[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SKIPPED"),
    ];
    for gate in GATES {
        let mut r = rig(&format!("no-list-{gate}"));
        r.left.clear();
        r.d.local.as_mut().unwrap().left.clear();
        r.show(rows(list));
        r.goes(gate, &Want::Pass, "名單是空的");
    }
}

/// 這台電腦對同樣的內容整套跑過、過了（沒留東西給 GitHub）：GitHub 有一台沒跑，照舊拿這台的結果代替、留一則言。
/// 拿掉 `usable` 裡「只查了排版和語法」那段，上面那支的等檢查那格會改走這條、跟著紅。
#[test]
fn a_full_local_pass_still_stands_in() {
    let list: &[(&str, &str)] = &[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SKIPPED"),
    ];
    let mut r = rig("full-local");
    r.d.local.as_mut().unwrap().left.clear();
    r.show(rows(list));
    let head = r.d.head();
    let pr = pr_of(&r.act("wait-ci"));
    assert_eq!(
        (pr.state.as_str(), &pr.head, pr.local_only),
        ("mergeable", &head, true)
    );
    let comments = r.comments();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert!(
        comments[0].starts_with("GitHub 沒有跑這一版留給它的測試（`rust (2)`），foreman 改看跑 foreman 那台電腦上的結果：過了。"),
        "{}",
        comments[0]
    );
    assert_eq!(r.ran(), 0);
}

/// 等檢查那格已經靠這台電腦判過同一版：合併那格不再等滿，馬上在這台跑。
#[test]
fn the_merge_gate_does_not_wait_again_for_the_same_version() {
    let list: &[(&str, &str)] = &[("test", "SUCCESS"), ("rust (1)", "SUCCESS")];
    let mut r = rig("waited");
    r.waited = true;
    r.show(rows(list));
    // 還要等的話會等到時限才停（約一分鐘）、回「還沒有結果」。
    r.goes("merge", &Want::NotRun("rust (2)"), "等檢查那格判過");
}

/// 合併那格在這台跑沒過：不合，退回；等檢查那格看到同樣內容剛沒過，不再等滿，直接退回給 AI。
#[test]
fn a_red_run_here_goes_back_to_the_ai() {
    let list: &[(&str, &str)] = &[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SKIPPED"),
    ];
    let mut r = rig("red");
    r.red();
    r.show(rows(list));
    let why = failed(r.act("merge"));
    assert!(
        why.starts_with("PR #1 沒有合併：GitHub 沒有跑留給它的測試，"),
        "{why}"
    );
    assert!(why.contains("檢查沒過：1 個紅"), "{why}");
    // 紅了單獨再跑一次，所以是兩次。
    assert_eq!((r.d.merges(), r.ran()), (0, 2));
    let head = r.d.head();
    r.d.local = None;
    r.d.local_red = Some(LocalRed {
        head,
        names: vec!["a::b".to_string()],
        re_registered: false,
    });
    // 一台沒出現、還沒等滿：剛沒過的不等。
    r.show(rows(&[("test", "SUCCESS"), ("rust (1)", "SUCCESS")]));
    let why = failed(r.act("wait-ci"));
    assert!(why.contains("a::b"), "{why}");
    assert_eq!((r.d.merges(), r.ran()), (0, 2), "等檢查那格不在這台跑");
}

/// 剛併主分支推出的新版：它的檢查要重新排隊，合併那格照等，不因為等檢查那格判過舊的那一版就馬上在這台跑。
#[test]
fn a_new_version_after_catching_up_with_main_waits() {
    let mut r = rig("caught-up");
    r.waited = true;
    r.show(rows(&[("test", "SUCCESS"), ("rust (1)", "SUCCESS")]));
    r.d.site.on_main("news", &[("news.txt", Some(b"x\n"))]);
    let before = r.d.head();
    // 時限只防卡死。推上去之後，至少再看過一次 PR、對新的一版判完決定要等（第二次走到「等一輪」），才收掉這一格；
    // 不靠秒數。照舊不等的話，那一輪就會在這台跑、合進去。
    const DECIDED: &str = "新的一版判完、決定要等";
    let order = r.order_for("merge", false, Some(120_000));
    let (mut pushed_at, mut viewed, mut again) = (false, false, 0);
    let got = act_with(&order, &mut |m| {
        match m {
            "merge:pushed" => pushed_at = true,
            "merge:viewed" if pushed_at => viewed = true,
            "github:again" if viewed => {
                again += 1;
                if again >= 2 {
                    return Err(DECIDED.to_string());
                }
            }
            _ => {}
        }
        Ok(())
    });
    assert_eq!(
        got.err().as_deref(),
        Some(DECIDED),
        "沒有在新的一版判完時停下"
    );
    let pushed = r.d.site.remote_branch("foreman/1217-1").unwrap();
    assert_ne!(pushed, before, "沒有併主分支、推出新的一版，沒驗到");
    assert_eq!((r.d.merges(), r.ran()), (0, 0));
}

/// 不是 GitHub Actions 跑的、剛好跟被跳過的那台同名：舊式狀態回報、別家 App 建的檢查（沒有工作流程名稱）、
/// 沒寫是哪一種的列，都不能頂替，那台照樣算沒跑。
#[test]
fn a_check_with_the_same_name_from_elsewhere_does_not_stand_for_a_skipped_job() {
    let others = [
        (
            "status",
            json!({"__typename": "StatusContext", "context": "rust (2)", "state": "SUCCESS"}),
        ),
        (
            "other-app",
            json!({"__typename": "CheckRun", "name": "rust (2)", "workflowName": "",
                   "status": "COMPLETED", "conclusion": "SUCCESS"}),
        ),
        (
            "no-typename",
            json!({"name": "rust (2)", "status": "COMPLETED", "conclusion": "SUCCESS"}),
        ),
    ];
    for (case, other) in others {
        for gate in GATES {
            let mut list = rows(&[
                ("test", "SUCCESS"),
                ("rust (1)", "SUCCESS"),
                ("rust (2)", "SKIPPED"),
            ]);
            list.push(other.clone());
            let mut r = rig(&format!("same-name-{case}-{gate}"));
            r.show(list);
            r.goes(gate, &Want::NotRun("rust (2)"), case);
        }
    }
}

/// 兩條：第 1 條達到，第 2 條只差檢查結果。`second` 是第 2 條現在的判定（等檢查那格先放行、收回的是看不出來）。
fn waiting(second: Verdict) -> Judged {
    Judged {
        version: 1,
        checks: vec![
            Check {
                verdict: Verdict::Met,
                evidence: "看了 a.rs:3".to_string(),
                by_checks: None,
            },
            Check {
                verdict: second,
                evidence: "只差檢查有沒有過；GitHub 沒有跑這一版，合併前會在這台跑完。".to_string(),
                by_checks: Some(ByChecks {
                    rest: "fmt 與 clippy 都跑過".to_string(),
                    runs: Vec::new(),
                }),
            },
        ],
    }
}

/// 合了，回第 2 條的證據；第 1 條一字不動。
fn answered(done: &BackgroundDone, was: &Judged) -> String {
    assert_eq!(pr_of(&done.outcome).state, "merged", "{done:?}");
    let judged = done.judged.clone().expect("合了之後沒回答");
    assert_eq!(judged.checks[0], was.checks[0], "沒標的不動");
    assert_eq!(judged.checks[1].verdict, Verdict::Met);
    judged.checks[1].evidence.clone()
}

/// 等檢查那格先放行、條件沒回答也走得到合併：在這台補跑過了才合，合了之後回答，證據寫 GitHub 沒跑、在這台跑完。
#[test]
fn unanswered_criteria_get_an_answer_after_the_run_here() {
    let mut r = rig("answer-here");
    r.waited = true;
    r.long_ago();
    r.show(rows(&[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SKIPPED"),
    ]));
    let was = waiting(Verdict::CantTell);
    let done = r.merge_with(was.clone());
    let said = answered(&done, &was);
    assert!(
        said.contains("GitHub 沒有跑，合併前在這台電腦跑完"),
        "{said}"
    );
    assert_eq!((r.d.merges(), r.ran()), (1, 1));
    // 合併那格的補跑一律整套：就是因為 GitHub 沒跑才補，給了開關就沒人測了。
    let may = std::fs::read_to_string(r.d.site.dir.join("runs/may")).unwrap();
    assert_eq!(may, "may=\n");
}

/// 放行之後 GitHub 才全綠：合併那格照 GitHub 的結果合，條件照樣有答案，證據寫測試在 GitHub 全過。
#[test]
fn unanswered_criteria_get_an_answer_when_github_turns_green() {
    let mut r = rig("answer-github");
    r.waited = true;
    r.show(rows(&[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SUCCESS"),
    ]));
    let was = waiting(Verdict::CantTell);
    let done = r.merge_with(was.clone());
    let said = answered(&done, &was);
    assert!(said.contains("測試在 GitHub 全過"), "{said}");
    assert_eq!(r.ran(), 0, "GitHub 全過不用在這台跑");
}

/// 放行之後使用者自己先在 GitHub 合了：合併那格看不出當時靠哪一邊，不回答，條件不能變成達到。
/// 等檢查那格已經答過的（都是達到）合併那格也不重答。
#[test]
fn merged_by_hand_or_already_answered_is_not_answered_again() {
    let mut r = rig("answer-by-hand");
    r.waited = true;
    let head = r.d.head();
    r.d.site.hub_set(|st| {
        st.prs[0].state = "MERGED".to_string();
        st.prs[0].merged_head = Some(head);
    });
    let done = r.merge_with(waiting(Verdict::CantTell));
    assert_eq!(pr_of(&done.outcome).state, "merged", "{done:?}");
    assert_eq!(done.judged, None, "使用者自己合的被寫成達到");
    assert_eq!(r.ran(), 0);

    let mut r = rig("answer-done");
    r.show(rows(&[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SUCCESS"),
    ]));
    let done = r.merge_with(waiting(Verdict::Met));
    assert_eq!(pr_of(&done.outcome).state, "merged", "{done:?}");
    assert_eq!(done.judged, None, "答過的又交一次");
}

/// 合併那格在這台補跑，腳本整套跑卻還說留了測試給 GitHub：這台沒跑完測試，不合、只跑一次就停下，不會一直重跑。
/// 拿掉 `merge.rs` 那道，沒跑測試的這一版會被合進去。
#[test]
fn a_rerun_that_still_leaves_tests_to_github_stops() {
    let mut r = rig("rerun-left");
    r.waited = true;
    r.show(rows(&[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SKIPPED"),
    ]));
    std::fs::write(r.d.site.dir.join("runs/left"), "").unwrap();
    let why = broken(r.act("merge"));
    assert!(why.contains("檢查腳本沒有把測試跑完"), "{why}");
    assert!(why.contains("先看腳本"), "{why}");
    assert_eq!(
        (r.d.merges(), r.ran()),
        (0, 1),
        "沒跑完測試的不能合，也不重跑"
    );
    assert_eq!(r.comments(), [""; 0], "沒補跑成功不留言");
}

/// GitHub 留給它的每一台都綠、這台同樣內容只查了排版和語法：等檢查那格把只差檢查結果的條件答成達到，
/// 證據寫測試在 GitHub 跑。拿掉 `only_checks.rs` 那支，這種工作會停在等檢查那格。
#[test]
fn github_all_green_answers_the_criteria_when_only_syntax_ran_here() {
    let mut r = rig("answer-wait-github");
    r.show(rows(&[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SUCCESS"),
    ]));
    let was = waiting(Verdict::CantTell);
    let done = r.wait_with(was.clone());
    let pr = pr_of(&done.outcome);
    assert_eq!(
        (pr.state.as_str(), pr.local_only),
        ("mergeable", false),
        "{done:?}"
    );
    let judged = done.judged.expect("GitHub 全綠卻沒回答");
    assert_eq!(judged.checks[0], was.checks[0], "沒標的不動");
    assert_eq!(judged.checks[1].verdict, Verdict::Met);
    let said = &judged.checks[1].evidence;
    assert!(
        said.contains("測試在 GitHub 跑；這台電腦只查了排版和語法"),
        "{said}"
    );
    assert_eq!(r.ran(), 0);
}

/// 等檢查那格先放行（GitHub 有一台跳過）：舊那一版答成達到的條件收回成看不出來，證據寫合併前會在這台跑完，
/// 不留著舊那一版的「全過」。拿掉 `wait_ci.rs` 的收回，合併那格只帶還沒答的，就不會再回答。
#[test]
fn letting_it_through_takes_back_the_old_answer() {
    let mut r = rig("take-back");
    r.show(rows(&[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SKIPPED"),
    ]));
    let mut was = waiting(Verdict::Met);
    was.checks[1].evidence = "檢查全過。上一版在 GitHub 全過。".to_string();
    let done = r.wait_with(was.clone());
    let pr = pr_of(&done.outcome);
    assert_eq!(
        (pr.state.as_str(), pr.local_only),
        ("mergeable", true),
        "{done:?}"
    );
    let judged = done.judged.expect("先放行時沒收回舊那一版的答案");
    assert_eq!(judged.checks[0], was.checks[0], "沒標的不動");
    assert_eq!(judged.checks[1].verdict, Verdict::CantTell);
    let said = &judged.checks[1].evidence;
    assert!(
        said.starts_with("只差檢查有沒有過；GitHub 沒有跑這一版，合併前會在這台跑完"),
        "{said}"
    );
    assert_eq!(r.ran(), 0, "等檢查那格不在這台跑");
}

/// GitHub 付款失敗沒開機器、這台同樣內容只查了排版和語法：等檢查那格照樣先放行（合併那格才補跑），不直接過、也不停下。
/// 拿掉 `local_pass.rs` 認付款那種缺口的那段，這裡會停下。
#[test]
fn payment_trouble_with_only_syntax_here_lets_it_through_for_now() {
    let mut r = rig("payment");
    let head = r.d.head();
    r.d.show(&Scene::whole(&head));
    let pr = pr_of(&r.act("wait-ci"));
    assert_eq!(
        (pr.state.as_str(), &pr.head, pr.local_only),
        ("mergeable", &head, true)
    );
    assert_eq!((r.d.merges(), r.ran()), (0, 0));
    assert_eq!(r.comments(), [""; 0], "補跑過才留言");
}

/// 下了合併之後再查一次剛好斷線、下一輪才看到已經合了：仍算這次執行自己合的，條件照樣有答案。
/// 每一輪開頭把記下的那一版清掉，這裡就不會回答。
#[test]
fn merged_then_cut_off_is_still_answered() {
    let mut r = rig("answer-cut-off");
    r.waited = true;
    r.show(rows(&[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SUCCESS"),
    ]));
    let hub = r.d.site.hub();
    let mut cut = false;
    let was = waiting(Verdict::CantTell);
    let done = r.merge_marked(was.clone(), &mut |m| {
        if m == "merge:merged" && !cut {
            cut = true;
            foreman::github::fake::with_state(&hub, |st| st.faults.fail_next = 1).unwrap();
        }
        Ok(())
    });
    assert!(cut, "沒有走到下合併那一步");
    let said = answered(&done, &was);
    assert!(said.contains("測試在 GitHub 全過"), "{said}");
    assert_eq!(r.d.merges(), 1);
}

/// GitHub 付款失敗沒開機器、這台同樣內容只跑了挑出來的那幾類：等檢查那格先放行（不在這台跑、不留言），
/// 合併那格在這台整套跑一次、過了才合。拿掉 `local_pass.rs` 的 `local.picked` 那段，等檢查那格會拿只挑一部分的那次
/// 直接當整套過、留言；拿掉 `partial` 裡的 `OnlyPicked`，等檢查那格會停下。
#[test]
fn picked_pass_here_with_payment_trouble_waits_for_the_full_run_at_merge() {
    let mut r = picked_rig("picked-payment");
    let head = r.d.head();
    r.d.show(&Scene::whole(&head));
    let pr = pr_of(&r.act("wait-ci"));
    assert_eq!(
        (pr.state.as_str(), &pr.head, pr.local_only),
        ("mergeable", &head, true)
    );
    assert_eq!((r.d.merges(), r.ran()), (0, 0), "等檢查那格不在這台跑");
    assert_eq!(r.comments(), [""; 0], "整套跑過才留言");

    r.waited = true;
    let pr = pr_of(&r.act("merge"));
    assert_eq!(pr.state.as_str(), "merged");
    assert_eq!((r.d.merges(), r.ran()), (1, 1), "合併前在這台整套跑一次");
    let said = r.comments();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("過了"), "{said:?}");
}

/// GitHub 全綠、這台同樣內容只跑了挑出來的那幾類：等檢查那格把只差檢查結果的條件答成達到，證據寫測試在 GitHub 跑、
/// 這台只跑了改到的那幾類。拿掉 `only_checks.rs` 認 `OnlyPicked` 那段，這種工作會停在等檢查那格。
#[test]
fn picked_pass_here_and_github_all_green_answers_the_criteria() {
    let mut r = picked_rig("picked-answer");
    r.show(rows(&[
        ("test", "SUCCESS"),
        ("rust (1)", "SUCCESS"),
        ("rust (2)", "SUCCESS"),
    ]));
    let was = waiting(Verdict::CantTell);
    let done = r.wait_with(was);
    let pr = pr_of(&done.outcome);
    assert_eq!(
        (pr.state.as_str(), pr.local_only),
        ("mergeable", false),
        "{done:?}"
    );
    let judged = done.judged.expect("GitHub 全綠卻沒回答");
    assert_eq!(judged.checks[1].verdict, Verdict::Met);
    let said = &judged.checks[1].evidence;
    assert!(
        said.contains("測試在 GitHub 跑；這台電腦只跑了改到的那幾類"),
        "{said}"
    );
    assert_eq!(r.ran(), 0);
}
