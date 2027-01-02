//! 專案在 GitHub 上沒有自動檢查（沒有 `.github/workflows/`、主分支也沒有別家的檢查結果）：這台電腦整套跑過同樣內容、過了，
//! 等檢查與合併兩格照樣往下走，PR 上每一版留一則言。有自動檢查的、看不清楚的、這台電腦的結果不能用的，停下、不合、不留言。
//!
//! 邊界：直接叫兩格的函式，git、檢查腳本、假 GitHub 都是真的在跑；派工單帶的「這台電腦最近一次整套」與「等檢查那格等過了」
//! 由這裡給（從資料檔讀出來那段在 `github_flow.rs`）。
//! 保護不到：真的 GitHub 對沒有檢查的提交回什麼（2026-12-27 唯讀查過一個真的專案：兩個 `total_count` 都是 0）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{LocalRed, PrSaid, ProgramOutcome};
use foreman::github::fake::Ci as FakeCi;
use serde_json::{Value, json};
use std::path::Path;
use workspace_common::no_machine::{Desk, GATES, Scene, ready};
use workspace_common::{act_with, broken, failed, now_ms, pr_of, sh_git};

const BRANCH: &str = "foreman/1217-1";
const SCRIPT: &str = "scripts/checks.sh";
/// 登記的檢查腳本：每跑一次在 `runs/ran` 多一行；有 `runs/red` 就回一個紅的。
const CHECKS: &str = r#"#!/bin/sh
D=$(cd "$(dirname "$FOREMAN_REPORT")/.." && pwd)
echo x >> "$D/ran"
red=; [ -e "$D/red" ] && red='"a::b"'
printf '{"format":1,"total":3,"red":[%s],"skipped":[]}' "$red" > "$FOREMAN_REPORT"
[ -z "$red" ]
"#;
const NO_CI: &str = "PR #1 一個檢查都沒有：這個專案在 GitHub 上沒有自動檢查。\n";
const WAY: &str = "GitHub 不會替它跑檢查，重試也一樣：看過改動、確定要合，就自己在 GitHub 上合併，再回這裡按〔重試〕（有的格子叫〔放行重跑〕）。";
/// 等不完的時間：要「還沒等滿」時用。
const LONG: u64 = 600_000;

struct Rig {
    d: Desk,
    /// 內容只差一個字的那個提交。
    first: String,
    /// 「多久沒有檢查算沒有」（毫秒）。
    no_checks: u64,
    /// 派工單的 `local_only`：等檢查那格等過了沒。
    waited: bool,
}

/// 開好 PR、GitHub 上哪一版都沒有檢查。`more` 是主分支另外有的檔，`edit` 是這件另外改的。
fn rig_with(name: &str, more: &[(&str, Option<&[u8]>)], edit: fn(&Path)) -> Rig {
    let mut main: Vec<(&str, Option<&[u8]>)> = vec![(SCRIPT, Some(CHECKS.as_bytes()))];
    main.extend(more);
    let (mut d, first) = ready(&format!("nc-{name}"), &main, edit);
    d.local.as_mut().unwrap().flaky = 0;
    d.site.hub_set(|st| st.faults.ci_default = FakeCi::None);
    std::fs::create_dir_all(d.site.dir.join("runs")).unwrap();
    Rig {
        d,
        first,
        no_checks: 30,
        waited: false,
    }
}

fn rig(name: &str) -> Rig {
    rig_with(name, &[], |_| {})
}

impl Rig {
    fn act_marked(
        &mut self,
        gate: &str,
        short: bool,
        mark: &mut dyn FnMut(&Desk, &str) -> Result<(), String>,
    ) -> Result<ProgramOutcome, String> {
        let mut order = self.d.order(gate, short);
        let github = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
        github.no_checks_ms = Some(self.no_checks);
        github.local_only = self.waited;
        act_with(&order, &mut |m| mark(&self.d, m))
    }

    fn act(&mut self, gate: &str) -> ProgramOutcome {
        self.act_marked(gate, false, &mut |_, _| Ok(())).unwrap()
    }

    /// 等到時限都沒有結果，沒有合併、沒有留言。
    fn waits(&mut self, gate: &str, case: &str) {
        let o = self.act_marked(gate, true, &mut |_, _| Ok(())).unwrap();
        let why = broken(o);
        assert!(why.contains("還沒有結果"), "{gate}、{case}：{why}");
        self.nothing_sent(gate, case);
    }

    fn nothing_sent(&self, gate: &str, case: &str) {
        assert_eq!(self.d.merges(), 0, "{gate}、{case}：合了");
        assert_eq!(self.comments(), [""; 0], "{gate}、{case}：留了言");
    }

    fn comments(&self) -> Vec<String> {
        self.d.site.hub_state().prs[0].comments.clone()
    }

    fn asked(&self) -> Vec<String> {
        self.d.site.hub_state().asked
    }

    fn ran(&self) -> usize {
        let text = std::fs::read_to_string(self.d.site.dir.join("runs/ran"));
        text.unwrap_or_default().lines().count()
    }

    fn red(&self, on: bool) {
        let flag = self.d.site.dir.join("runs/red");
        if on {
            std::fs::write(flag, "").unwrap();
        } else {
            let _ = std::fs::remove_file(flag);
        }
    }

    fn main_tip(&self) -> String {
        self.d.site.remote_branch("main").unwrap()
    }

    /// 問主分支那個提交的檢查時，GitHub 照順序回什麼（`null` 是斷線一次）。
    fn github_says(&self, what: &str, answers: &[Value]) {
        let path = format!("commits/{}/{what}", self.main_tip());
        self.d.site.hub_set(|st| {
            st.faults.api.insert(path, answers.to_vec());
        });
    }

    fn main_moves(&self) {
        self.d.site.on_main("news", &[("news.txt", Some(b"x\n"))]);
    }

    /// 同樣內容（或 `head` 那版）剛才在這台電腦檢查沒過；過的那次就不帶。
    fn just_red(&mut self, head: &str) {
        self.d.local = None;
        self.d.local_red = Some(LocalRed {
            head: head.to_string(),
            names: vec!["a::b".to_string()],
            re_registered: false,
        });
    }
}

const RUNS: &str = "check-runs?per_page=1";

#[test]
fn both_gates_go_on_with_one_comment_and_one_merge() {
    let mut r = rig("ok");
    let head = r.d.head();
    for (gate, state) in [("wait-ci", "mergeable"), ("merge", "merged")] {
        let pr = pr_of(&r.act(gate));
        assert_eq!(
            (pr.state.as_str(), &pr.head, pr.local_only),
            (state, &head, gate == "wait-ci")
        );
    }
    assert_eq!((r.d.merges(), r.ran()), (1, 0), "手上有結果就不重跑");
    let want = format!(
        "這個專案在 GitHub 上沒有自動檢查，foreman 改看跑 foreman 那台電腦上的結果：過了。\n\n\
         - 這一版：{head}\n\
         - 跑了什麼：專案登記的檢查腳本 `scripts/checks.sh`，主分支上那一版\n\
         - 結果：共 312 個，過 309 個，跳過 3 個；2026-12-24 21:10（台北時間）跑完\n\n\
         <!-- foreman 本機檢查 {head} -->\n"
    );
    assert_eq!(r.comments(), [want], "兩格走完只有一則");
}

/// 專案有自動檢查、或看不清楚：每一種都停下，說得出為什麼。拿掉 `no_ci.rs` 任一項判斷，這裡有一列紅。
#[test]
fn a_project_that_has_checks_or_might_have_them_stops() {
    let ci: &[u8] = b"on: push\n";
    let on_main: &[(&str, Option<&[u8]>)] = &[(".github/workflows/ci.yml", Some(ci))];
    let adds = |ai: &Path| {
        std::fs::create_dir_all(ai.join(".github/workflows")).unwrap();
        std::fs::write(ai.join(".github/workflows/ci.yml"), "on: push\n").unwrap();
    };
    let drops = |ai: &Path| std::fs::remove_dir_all(ai.join(".github")).unwrap();
    let nothing: fn(&Rig) = |_| {};
    type Row<'a> = (
        &'a str,
        &'a [(&'a str, Option<&'a [u8]>)],
        fn(&Path),
        fn(&Rig),
        &'a str,
    );
    let there =
        "這個專案有 .github/workflows/，應該要有檢查。到 PR 頁看檢查為什麼沒跑，跑起來再按重試";
    let checked = "主分支最新那一版在 GitHub 上有檢查結果";
    let odd = "看不懂 GitHub 回的檢查清單";
    let rows: &[Row] = &[
        ("main-has", on_main, |_| {}, nothing, there),
        ("pr-adds", &[], adds, nothing, there),
        ("pr-drops", on_main, drops, nothing, there),
        (
            "runs",
            &[],
            |_| {},
            |r| r.github_says(RUNS, &[json!({"total_count": 1})]),
            checked,
        ),
        (
            "status",
            &[],
            |_| {},
            |r| r.github_says("status", &[json!({"total_count": 1})]),
            checked,
        ),
        (
            "runs-odd",
            &[],
            |_| {},
            |r| r.github_says(RUNS, &[json!({"check_runs": []})]),
            odd,
        ),
        (
            "status-odd",
            &[],
            |_| {},
            |r| r.github_says("status", &[json!({"total_count": "0"})]),
            odd,
        ),
        (
            "unreadable",
            &[(".github/CODEOWNERS", Some(b"* @a\n"))],
            |_| {},
            |r| {
                // 提交與最上層都在，只有 `.github/` 那一層的清單不見：抓主分支照樣做得成。
                let control = r.d.site.control(1);
                let tree = sh_git(&control, &["rev-parse", &format!("{}:.github", r.d.head())]);
                let (a, b) = tree.trim().split_at(2);
                std::fs::remove_file(control.join(".git/objects").join(a).join(b)).unwrap();
            },
            "讀不到 .github/workflows/",
        ),
    ];
    for (name, main, edit, break_it, part) in rows {
        let mut r = rig_with(name, main, *edit);
        break_it(&r);
        for gate in GATES {
            let why = broken(r.act(gate));
            assert!(
                why.starts_with("PR #1 ") && why.contains("一個檢查都沒有，不算過："),
                "{gate}、{name}：{why}"
            );
            assert!(why.contains(part), "{gate}、{name}：{why}");
            r.nothing_sent(gate, name);
        }
    }
}

/// 控制程式那份不在（收尾後手動重跑）：看不到這一版有什麼檔，停下。
#[test]
fn without_the_control_copy_it_stops() {
    let mut r = rig("no-control");
    std::fs::remove_dir_all(r.d.site.control(1)).unwrap();
    let why = broken(r.act("wait-ci"));
    assert!(why.contains("PR 這一版不在這台電腦上"), "{why}");
    r.nothing_sent("wait-ci", "控制程式那份不在");
}

/// 問 GitHub 有沒有檢查時斷線：斷一次會重問、接著往下；一直斷就停下，不當成沒有檢查。
#[test]
fn losing_github_while_asking_is_never_taken_as_no_checks() {
    let none = json!({"total_count": 0});
    for what in [RUNS, "status"] {
        for gate in GATES {
            let mut r = rig(&format!("cut-{}-{gate}", &what[..5]));
            r.github_says(what, &[Value::Null]);
            let why = broken(r.act(gate));
            assert!(why.contains("GitHub 一直回錯"), "{gate}、{what}：{why}");
            r.nothing_sent(gate, what);
            r.github_says(what, &[Value::Null, none.clone()]);
            pr_of(&r.act(gate));
            assert_eq!(r.comments().len(), 1, "{gate}、{what}");
        }
    }
}

/// 真的沒有自動檢查，這台電腦的結果卻不能用：停下、寫是哪一項與怎麼往下走。只差沒有能用的結果時，合併那格真的重跑。
#[test]
fn a_local_result_that_does_not_count_is_not_used() {
    enum Want {
        /// 停下：第二行、第三行。
        Stops(&'static str, String),
        /// 等檢查那格停下、合併那格重跑。
        NoResult(&'static str),
    }
    use Want::*;
    type Row = (&'static str, Want, fn(&mut Rig));
    let rows: &[Row] = &[
        (
            "沒登記",
            Stops(
                "這台電腦的檢查結果不能代替：專案沒有登記檢查腳本。\n",
                "用 foreman project set 的 --checks 登記檢查腳本，再按〔".to_string(),
            ),
            |r| r.d.checks = None,
        ),
        (
            "GitHub 的規則擋著",
            Stops(
                "但 GitHub 不讓這張 PR 合（狀態 BLOCKED）。\n",
                "到 PR 頁看是哪一條規則；要有人審過的，請人在 PR 上按 Approve，再按〔重試〕（有的格子叫〔放行重跑〕）。你有略過這道規則的權限的話，也可以自己在 GitHub 上合併，再按〔重試〕（有的格子叫〔放行重跑〕）。"
                    .to_string(),
            ),
            |r| {
                r.d.site
                    .hub_set(|st| st.faults.merge_state = vec!["BLOCKED".to_string()])
            },
        ),
        (
            "草稿",
            Stops("（狀態 DRAFT）。\n", "處理好再按〔重試〕".to_string()),
            |r| {
                r.d.site
                    .hub_set(|st| st.faults.merge_state = vec!["DRAFT".to_string()])
            },
        ),
        (
            "沒有整套過的",
            NoResult("最近一次專案登記的檢查沒有過"),
            |r| {
                r.d.local = None;
            },
        ),
        ("內容差一個字", NoResult("不一樣"), |r| {
            r.d.local.as_mut().unwrap().head = r.first.clone();
        }),
        ("重新登記過", NoResult("專案重新登記過"), |r| {
            r.d.local.as_mut().unwrap().re_registered = true;
        }),
    ];
    let mut r = rig("missing");
    r.red(true);
    let good = (r.d.local.clone(), r.d.checks.clone());
    for gate in GATES {
        for (case, want, change) in rows {
            (r.d.local, r.d.checks) = good.clone();
            r.d.site.hub_set(|st| st.faults.merge_state.clear());
            change(&mut r);
            let before = r.ran();
            let o = r.act(gate);
            let (why, runs) = match want {
                NoResult(_) if gate == "merge" => {
                    let why = failed(o);
                    let start = "PR #1 沒有合併：這個專案在 GitHub 上沒有自動檢查，現在這一版（";
                    assert!(why.starts_with(start), "{case}：{why}");
                    assert!(why.contains("檢查沒過：1 個紅"), "{case}：{why}");
                    // 紅了單獨再跑一次，所以是兩次。
                    (why, 2)
                }
                NoResult(part) => {
                    let why = broken(o);
                    assert!(
                        why.starts_with(NO_CI) && why.contains(part),
                        "{case}：{why}"
                    );
                    assert!(
                        why.contains("要 AI 改的：按〔送回修正〕，寫上哪裡沒過"),
                        "{why}"
                    );
                    (why, 0)
                }
                Stops(second, third) => {
                    let why = broken(o);
                    assert!(why.starts_with(NO_CI), "{gate}、{case}：{why}");
                    assert!(
                        why.contains(&format!("{second}{third}")),
                        "{gate}、{case}：{why}"
                    );
                    (why, 0)
                }
            };
            assert!(
                !why.contains("開機器") && !why.contains("Billing"),
                "{case}：{why}"
            );
            assert_eq!(r.ran() - before, runs, "{gate}、{case}：跑了幾次");
            r.nothing_sent(gate, case);
        }
    }
}

/// 改到檢查腳本、改到 `.github/` 別的檔：照舊停下，由使用者在 GitHub 上合。
#[test]
fn touching_the_script_or_dot_github_stops() {
    let script = |ai: &Path| {
        let path = ai.join(SCRIPT);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{text}# 改過\n")).unwrap();
    };
    let github = |ai: &Path| {
        std::fs::create_dir_all(ai.join(".github")).unwrap();
        std::fs::write(ai.join(".github/CODEOWNERS"), "* @a\n").unwrap();
    };
    type Row = (&'static str, fn(&Path), &'static str);
    let rows: [Row; 2] = [
        (
            "script",
            script,
            "這次改到登記的檢查腳本（scripts/checks.sh），跑的是主分支上舊的那份",
        ),
        (
            "github",
            github,
            "這次改到 GitHub 的檢查設定（.github/CODEOWNERS），腳本驗不到它",
        ),
    ];
    for (name, edit, part) in rows {
        let mut r = rig_with(name, &[], edit);
        for gate in GATES {
            let want = format!("{NO_CI}這台電腦的檢查結果不能代替：{part}。\n{WAY}");
            assert_eq!(broken(r.act(gate)), want);
            r.nothing_sent(gate, name);
        }
    }
}

/// 沒登記腳本：等檢查那格不重跑，叫人送回去修；合併那格會重跑，登記好按重試就走得下去。
#[test]
fn registering_the_script_leads_somewhere() {
    let mut r = rig("register");
    r.d.local = None;
    let checks = r.d.checks.take();
    let why = broken(r.act("wait-ci"));
    let back = "登記檢查腳本，再按〔送回修正〕，會從寫程式那步重走、重跑檢查。";
    assert!(why.ends_with(back), "{why}");
    let why = broken(r.act("merge"));
    let again = "登記檢查腳本，再按〔重試〕（有的格子叫〔放行重跑〕）。";
    assert!(why.ends_with(again), "{why}");
    r.d.checks = checks;
    assert_eq!(pr_of(&r.act("merge")).state, "merged");
    assert_eq!(r.ran(), 1);
}

/// PR 開好之後主分支才加了自動檢查：等檢查那格先抓主分支才看得到，停下。抓不到主分支也停下，不當成沒有。
#[test]
fn checks_added_to_main_after_the_pr_was_opened_are_seen() {
    let mut r = rig("late-ci");
    let ci: &[u8] = b"on: push\n";
    r.d.site
        .on_main("ci", &[(".github/workflows/ci.yml", Some(ci))]);
    let why = broken(r.act("wait-ci"));
    assert!(why.contains("這個專案有 .github/workflows/"), "{why}");
    r.nothing_sent("wait-ci", "主分支後來才加");

    // 主分支在遠端上不見了：抓不到，PR 照樣查得到。
    let mut r = rig("no-fetch");
    sh_git(&r.d.site.remote, &["update-ref", "-d", "refs/heads/main"]);
    let why = broken(r.act("wait-ci"));
    assert!(why.contains("GitHub 上找不到登記的主分支"), "{why}");
    r.nothing_sent("wait-ci", "抓不到主分支");
}

/// 同一張 PR 前一版在 GitHub 上有檢查：剛併進主分支的新版還沒出現檢查，不當成專案沒有檢查，等滿了停下。
/// 前一版是付款失敗、靠這台電腦判過的（派工單說等過了）也照等。
#[test]
fn an_earlier_version_with_checks_means_the_project_has_them() {
    for unpaid in [false, true] {
        let case = format!("before-{unpaid}");
        let mut r = rig(&case);
        let head = r.d.head();
        let rows = json!(Scene::whole(&head).rows);
        r.d.site.hub_set(|st| {
            if unpaid {
                st.faults.rows.insert(head, rows);
            } else {
                st.faults.ci.insert(head, FakeCi::Green);
            }
        });
        r.main_moves();
        if unpaid {
            (r.no_checks, r.waited) = (LONG, true);
            r.waits("merge", &case);
            r.no_checks = 30;
        }
        let why = broken(r.act("merge"));
        assert!(
            why.contains("這張 PR 前一版在 GitHub 上有檢查結果"),
            "{why}"
        );
        assert_eq!(r.ran(), 0);
        r.nothing_sent("merge", &case);
    }
}

/// 看完清單、重問 GitHub 之前檢查才冒出來，而且是紅的：重判、退回，不照「一個都沒有」往下。
#[test]
fn a_check_that_shows_up_late_is_judged() {
    for gate in GATES {
        let mut r = rig(&format!("late-{gate}"));
        // 先留過言：之後不會因為要留言多等一輪而剛好看到。
        pr_of(&r.act("wait-ci"));
        (r.no_checks, r.waited) = (0, true);
        let head = r.d.head();
        let o = r.act_marked(gate, false, &mut |d, m| {
            if m == format!("{gate}:viewed") {
                d.site.hub_set(|st| {
                    st.faults.ci.insert(head.clone(), FakeCi::Red);
                });
            }
            Ok(())
        });
        let why = failed(o.unwrap());
        assert!(why.ends_with("檢查沒過：test"), "{gate}：{why}");
        assert_eq!(r.d.merges(), 0, "{gate}");
    }
}

/// 合併那格剛併進主分支、GitHub 又要人重新審：這一版還沒人檢查過，不跑、不提自己合，說得出要做什麼。
#[test]
fn a_blocked_version_nobody_checked_says_what_to_do() {
    let mut r = rig("blocked-new");
    r.d.local = None;
    r.d.site
        .hub_set(|st| st.faults.merge_state = vec!["BLOCKED".to_string()]);
    let want = format!(
        "{NO_CI}這一版還沒在這台電腦檢查過，但 GitHub 不讓這張 PR 合（狀態 BLOCKED）。\n\
         到 PR 頁看是什麼擋著；要有人審過的，請人在 PR 上按 Approve，處理好再按〔重試〕（有的格子叫〔放行重跑〕）。"
    );
    assert_eq!(broken(r.act("merge")), want);
    assert_eq!(r.ran(), 0);
    r.nothing_sent("merge", "還沒人檢查過");
}

/// 還沒等滿：不問 GitHub 專案有沒有檢查、不留言。合併那格只有等檢查那格等過了才不再等；有自動檢查的照等。
#[test]
fn the_wait_happens_once() {
    let mut r = rig("wait");
    r.no_checks = LONG;
    for gate in GATES {
        r.waits(gate, "沒等過");
    }
    assert_eq!(r.asked(), [""; 0], "還沒等滿就問了");
    r.waited = true;
    r.github_says(RUNS, &[json!({"total_count": 1})]);
    r.waits("merge", "主分支有別家的檢查結果");
    r.github_says(RUNS, &[json!({"total_count": 0})]);
    assert_eq!(pr_of(&r.act("merge")).state, "merged");
    assert_eq!((r.d.merges(), r.comments().len()), (1, 1));

    let ci: &[u8] = b"on: push\n";
    let mut r = rig_with("wait-ci", &[(".github/workflows/ci.yml", Some(ci))], |_| {});
    (r.no_checks, r.waited) = (LONG, true);
    r.waits("merge", "有 workflows");
}

/// 合併前主分支又有人改：併進來、在這台電腦重跑一次、合一次，不再等。新版另留一則。
#[test]
fn a_moved_main_is_checked_here_without_waiting_again() {
    let mut r = rig("moved");
    assert_eq!(pr_of(&r.act("wait-ci")).state, "mergeable");
    r.main_moves();
    (r.no_checks, r.waited) = (LONG, true);
    let pr = pr_of(&r.act("merge"));
    assert_eq!((pr.state.as_str(), pr.carried), ("merged", true));
    assert_eq!((r.ran(), r.d.merges()), (1, 1));
    let said = r.comments();
    assert_eq!(said.len(), 2, "一版一則：{said:?}");
    assert!(
        said[1].contains(&format!("- 這一版：{}\n", pr.head)),
        "{said:?}"
    );
    assert!(
        said[1].contains("共 3 個，過 3 個，跳過 0 個；"),
        "{said:?}"
    );
}

/// 重跑沒過：退回等檢查，那格認得同樣的內容剛沒過，沒等滿也馬上退給 AI。內容不同、專案有自動檢查的照等。
#[test]
fn a_red_rerun_goes_back_to_the_ai_at_once() {
    let mut r = rig("back");
    r.red(true);
    r.main_moves();
    (r.no_checks, r.waited) = (LONG, true);
    let o = r.act("merge");
    let made = pr_of(&o);
    let why = failed(o);
    assert!(
        why.starts_with(
            "PR #1 沒有合併：這個專案在 GitHub 上沒有自動檢查，把主分支併進來的那一版（"
        ),
        "{why}"
    );
    assert!(!why.contains("開機器"), "{why}");
    assert_eq!((made.state.as_str(), made.local_only), ("checking", false));

    // 資料檔收下那一筆：版本換成新的、時間重寫成現在。
    r.waited = false;
    r.d.pr = PrSaid {
        updated_at: Some(now_ms()),
        ..made.clone()
    };
    r.just_red(&made.head);
    let o = r.act("wait-ci");
    assert!(!pr_of(&o).local_only);
    assert_eq!(
        failed(o),
        format!(
            "PR #1 版本 {} 的檢查沒過：這個專案在 GitHub 上沒有自動檢查，同樣的內容剛才在這台電腦檢查，沒過的是 a::b。輸出在合併那一步退回的原因裡",
            &made.head[..7]
        )
    );
    let first = r.first.clone();
    r.just_red(&first);
    r.waits("wait-ci", "內容不同");
    r.just_red(&made.head);
    r.github_says(RUNS, &[json!({"total_count": 1})]);
    r.waits("wait-ci", "主分支有檢查結果");
    // 腳本改成沒登記：還沒等滿不停下。
    r.github_says(RUNS, &[json!({"total_count": 0})]);
    r.d.checks = None;
    r.waits("wait-ci", "沒登記");
}

/// 別人推的那一版不在這台電腦跑：寫自己在 GitHub 上合，不叫人去付款。
#[test]
fn a_version_someone_else_pushed_is_not_run_here() {
    let mut r = rig("theirs");
    let other = r.d.site.push_other(BRANCH, "other.txt");
    r.d.pr.head = other;
    let why = broken(r.act("merge"));
    assert!(
        why.ends_with("這台電腦不跑它。看過就自己在 GitHub 上合併，再按〔放行重跑〕。"),
        "{why}"
    );
    assert_eq!(r.ran(), 0);
    r.nothing_sent("merge", "別人推的");
}

/// 照順序走完兩格（合併那格主分支先往前走，要重跑）；`killed` 那格在第 `k` 個小步驟被砍、重來。回那格走了幾步。
fn walk(r: &mut Rig, killed: &str, k: usize) -> usize {
    let mut n = 0;
    for gate in GATES {
        if gate == "merge" {
            r.main_moves();
            (r.no_checks, r.waited) = (LONG, true);
        }
        if gate == killed {
            let out = r.act_marked(gate, false, &mut |_, _| {
                n += 1;
                if n == k {
                    Err("被砍了".to_string())
                } else {
                    Ok(())
                }
            });
            if out.is_ok() {
                continue;
            }
        }
        pr_of(&r.act(gate));
    }
    let said = (r.comments().len(), r.d.merges());
    assert_eq!(said, (2, 1), "{killed} 第 {k} 步");
    n
}

/// 兩格每個小步驟各砍一次重來：每一版一則留言、合併一次。
#[test]
fn a_kill_at_every_step_leaves_one_comment_per_version_and_one_merge() {
    /// 同時走幾份：每份多半在等檢查腳本收尾，一份一份走要將近兩分鐘。
    const AT_ONCE: usize = 8;
    for (i, killed) in GATES.iter().enumerate() {
        // 先不砍走一次，數出有幾步。
        let steps = walk(&mut rig(&format!("kill-{i}-0")), killed, 0);
        assert!(steps > 3, "{killed} 只有 {steps} 步，沒砍到留言前後");
        let all: Vec<usize> = (1..=steps).collect();
        for some in all.chunks(AT_ONCE) {
            // 場地在測試自己的執行緒先建好（`scratch` 的規矩）。
            let mut rigs: Vec<Rig> = (some.iter())
                .map(|k| rig(&format!("kill-{i}-{k}")))
                .collect();
            std::thread::scope(|s| {
                for (k, r) in some.iter().zip(&mut rigs) {
                    s.spawn(|| walk(r, killed, *k));
                }
            });
        }
    }
}
