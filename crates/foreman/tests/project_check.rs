//! 查專案跑不跑得起來：照 `tables/project-check.toml` 真的走（資料檔、巡查、派工單、`foreman program` 都是真的），
//! 檢查腳本是推在假遠端主分支上的小 shell 檔。會擋的每一種各查一次：說得出缺什麼、那件工作照樣做完、專案開不了工作。
//! 另外守：查過才開得了；不改程式的工作不管登記了沒、查得怎樣都開得了；`project list <名字>` 說得出缺什麼、什麼開得了；一份資料夾只查一次；查到一半改登記不算數；到時間整組收掉；排本機檢查的位置排到時限沒輪到就不跑、說原因；別處的設定變了專案狀態不動。
//!
//! 邊界：只在暫存資料夾裡造的 repo 跑。套件裝不起來是腳本自己印一行錯、不寫回報（不連網路）。
//! 保護不到：真的套件工具裝不起來時印什麼（合併後在練習專案試一次）；腳本悄悄少跑一塊、又沒列進跳過的。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod lock_common;
mod store_common;
mod workspace_common;

use flow_common::{Answer, Flow, flow, full};
use foreman::engine::program::message::{
    ProgramFinish, ProgramOrder, ProgramOutcome, RESULT_FILE, read_finish, write_order,
};
use foreman::engine::program::probe;
use foreman::guard::prints::{Spot, Watch};
use foreman::store::probe::{CheckState, Found, ProbeNow};
use foreman::store::{By, JobId, Project, ProjectPick, StoreError};
use foreman_core::decide::{Status, Why};
use foreman_core::table::FileError;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use workspace_common::{Site, assert_passed, sh_git, site};

const BIN: &str = env!("CARGO_BIN_EXE_foreman");
const TABLE: &str = include_str!("../../../tables/project-check.toml");
/// 會碰程式碼的一件：開資料夾就好。
const WORK: &str = "format = 1\nname = \"work\"\ntitle = \"改一段\"\n\n[[step]]\nid = \"open\"\nkind = \"program\"\naction = \"open-workspace\"\n";
/// 不改程式的一件：沒有開資料夾那格。
const TALK: &str = "format = 1\nname = \"talk\"\ntitle = \"討論\"\n\n[[step]]\nid = \"look\"\nkind = \"gate\"\ntitle = \"看一下\"\n";
const CHECKS: &str = "scripts/check.sh";
const NAME: &str = "foreman";

/// 都過：3 個測試、跳過 1 個；認得 `web`、`py` 兩種。
const GOOD: &str = r#"#!/bin/sh
for k in $FOREMAN_CHECKS; do case $k in web|py) ;; *) echo "不認得 $k"; exit 2;; esac; done
printf '%s' '{"format":1,"total":3,"red":[],"skipped":["db 連資料庫"]}' > "$FOREMAN_REPORT"
"#;

/// 不管跑哪種都寫這份回報、結束碼 `code`，寫之前先做 `cmd`。
fn says(cmd: &str, code: i32, report: &str) -> String {
    format!("#!/bin/sh\n{cmd}\nprintf '%s' '{report}' > \"$FOREMAN_REPORT\"\nexit {code}\n")
}

fn none(_: &str) -> Result<String, FileError> {
    Err(FileError::Missing)
}

/// 一個登記好的專案：repo 的主分支（遠端也是）有 `script` 當檢查腳本。
struct Rig {
    f: Flow,
    site: Site,
}

fn rig(name: &str, script: Option<&str>, picks: &[(&str, &str)]) -> Rig {
    let site = site(&format!("check-{name}"));
    if let Some(text) = script {
        site.on_main("script", &[(CHECKS, Some(text.as_bytes()))]);
    }
    let r = Rig {
        f: flow(&format!("check-{name}"), |o| Answer::passed(full(o))),
        site,
    };
    r.register(Some(CHECKS), picks);
    r
}

fn picks_of(picks: &[(&str, &str)]) -> Option<Vec<ProjectPick>> {
    (!picks.is_empty()).then(|| {
        (picks.iter())
            .map(|(path, run)| ProjectPick {
                paths: vec![(*path).to_string()],
                run: vec![(*run).to_string()],
            })
            .collect()
    })
}

impl Rig {
    fn project(&self) -> Project {
        Project {
            name: NAME.to_string(),
            ..self.site.project()
        }
    }

    fn register(&self, checks: Option<&str>, picks: &[(&str, &str)]) {
        let project = Project {
            checks: checks.map(str::to_string),
            pick: picks_of(picks),
            ..self.project()
        };
        self.f.h.set_project(project, By::Cli).unwrap();
    }

    fn open(&self) -> JobId {
        self.f.open(TABLE, &none, &[], Default::default())
    }

    /// 查一次走到底：過不過，那件工作都要做完、兩份資料夾都收掉。
    fn check(&mut self) -> CheckState {
        let job = self.open();
        assert_eq!(self.f.until_it_stops(job), Status::Done);
        let places = foreman::workspace::Places::beside_work(&self.f.root.join("work"));
        assert!(!places.control(job).exists() && !places.ai(job).exists());
        self.state()
    }

    fn state(&self) -> CheckState {
        (self.f.reader().project_check(NAME).unwrap().unwrap()).state
    }

    /// 開一件會碰程式碼的工作：收了沒、不收的原因。
    fn work(&self) -> Result<JobId, String> {
        self.try_open(WORK, NAME)
    }

    /// 照這張表替這個專案開一件（專案可以沒登記過）。
    fn try_open(&self, table: &str, project: &str) -> Result<JobId, String> {
        let (snapshot, _) = foreman_core::snapshot::freeze(table, &none).unwrap();
        let job = foreman::store::NewJob {
            snapshot,
            given: Default::default(),
            project: project.to_string(),
            ..store_common::new_job("改一段")
        };
        self.f.h.open_job(job).map_err(|e| match e {
            e @ StoreError::ProjectNotReady { .. } => e.to_string(),
            other => panic!("該是專案還沒好：{other}"),
        })
    }
}

fn failed(state: CheckState) -> Found {
    match state {
        CheckState::Failed { found, .. } => found,
        other => panic!("該記成沒過：{other:?}"),
    }
}

/// 還沒查、正在查都開不了；查過就開得了，跳過的名字與總數都記著。重查途中照舊開得了。
#[test]
fn work_opens_only_after_the_check_passes() {
    let mut r = rig("pass", Some(GOOD), &[("web/", "web"), ("todo/", "py")]);
    let why = r.work().unwrap_err();
    assert!(
        why.contains("尚未檢查能否執行") && why.contains("foreman project check foreman"),
        "{why}"
    );
    let job = r.open();
    let why = r.work().unwrap_err();
    assert!(
        why.contains(&format!("正在檢查能否執行（工作 {job}）")),
        "{why}"
    );
    assert_eq!(r.f.until_it_stops(job), Status::Done);
    let CheckState::Passed { found, .. } = r.state() else {
        panic!("該查過：{:?}", r.state());
    };
    assert_eq!(
        (found.total, found.skipped, found.took_min),
        (3, vec!["db 連資料庫".to_string()], Some(1))
    );
    assert!(found.unchecked.is_empty());
    r.work().unwrap();
    r.open();
    r.work().unwrap();
}

/// 會擋的每一種：說得出缺什麼，那件查專案照樣做完，工作開不了。
#[test]
fn every_reason_to_refuse_is_named_and_blocks_work() {
    let red = says(
        "",
        1,
        r#"{"format":1,"total":2,"red":["甲 匯出"],"skipped":[]}"#,
    );
    let zero = says("", 0, r#"{"format":1,"total":0,"red":[],"skipped":[]}"#);
    let skipped = says("", 0, r#"{"format":1,"total":1,"red":[],"skipped":["乙"]}"#);
    let ok = r#"{"format":1,"total":1,"red":[],"skipped":[]}"#;
    let tracked = says("echo x >> README.md", 0, ok);
    let config = says("git config core.hooksPath .husky", 0, ok);
    let part_zero = "#!/bin/sh\nn=2; [ -z \"$FOREMAN_CHECKS\" ] || n=0\nprintf '{\"format\":1,\"total\":%s,\"red\":[],\"skipped\":[]}' $n > \"$FOREMAN_REPORT\"\n";
    let part_red = "#!/bin/sh\nif [ -n \"$FOREMAN_CHECKS\" ]; then r='\"丙\"'; c=1; else r=; c=0; fi\nprintf '{\"format\":1,\"total\":2,\"red\":[%s],\"skipped\":[]}' \"$r\" > \"$FOREMAN_REPORT\"\nexit $c\n";
    let web = &[("web/", "web")][..];
    type Row<'a> = (
        &'a str,
        Option<&'a str>,
        &'a [(&'a str, &'a str)],
        &'a [&'a str],
    );
    let odd = says("", 3, r#"{"format":1,"total":2,"red":[],"skipped":[]}"#);
    let rows: [Row; 11] = [
        (
            "gone",
            None,
            &[],
            &["檢查腳本 scripts/check.sh 在主分支 main 上找不到"],
        ),
        (
            "install",
            Some("#!/bin/sh\necho 'ERR 找不到套件 no-such-package'\nexit 1\n"),
            web,
            &["多半是套件裝不起來", "ERR 找不到套件 no-such-package"],
        ),
        ("red", Some(&red), web, &["測試有 1 個紅的：甲 匯出"]),
        (
            "odd-code",
            Some(&odd),
            &[],
            &["回報跟結束碼對不上", "結束碼 3", "回報卻沒有紅的"],
        ),
        ("zero", Some(&zero), &[], &["一個測試都沒跑到"]),
        ("skip", Some(&skipped), &[], &["1 個全部跳過"]),
        (
            "kind",
            Some(GOOD),
            &[("app/", "app")],
            &["登記了 app 這一種，檢查腳本不認得", "不認得 app"],
        ),
        (
            "kind-zero",
            Some(part_zero),
            web,
            &["登記了 web 這一種，檢查腳本一個測試都沒跑"],
        ),
        (
            "kind-red",
            Some(part_red),
            web,
            &["只跑 web 這一種時有 1 個紅的：丙"],
        ),
        (
            "tracked",
            Some(&tracked),
            &[],
            &["會改到進了版控的檔", "README.md"],
        ),
        (
            "config",
            Some(&config),
            &[],
            &["會改 git 的設定", ".git/config"],
        ),
    ];
    for (name, script, picks, want) in rows {
        let mut r = rig(name, script, picks);
        let found = failed(r.check());
        assert_eq!(found.missing.len(), 1, "{name}：{found:?}");
        for w in want {
            assert!(found.missing[0].contains(w), "{name}：{found:?}");
        }
        // 全部跑一次還沒過，後面的種類就不查，要說沒查。
        let not_yet = name.starts_with("kind") || matches!(name, "install" | "red" | "gone");
        assert_eq!(!found.unchecked.is_empty(), not_yet, "{name}：{found:?}");
        assert!(
            r.work()
                .unwrap_err()
                .contains("未通過檢查，目前無法建立工作"),
            "{name}"
        );
    }
    // 沒登記檢查腳本；登記好、補好之後再查一次就開得了。
    let mut r = rig("none", Some(GOOD), &[]);
    r.register(None, &[]);
    let found = failed(r.check());
    assert!(found.missing[0].contains("沒登記檢查腳本"), "{found:?}");
    assert!(r.work().is_err());
    r.register(Some(CHECKS), &[]);
    assert!(matches!(r.check(), CheckState::Passed { .. }));
    r.work().unwrap();
    // 查過之後主分支壞了，重查就擋。
    r.site.on_main("broke", &[(CHECKS, Some(red.as_bytes()))]);
    failed(r.check());
    assert!(r.work().is_err());
}

/// 不改程式的工作：沒登記檢查腳本、查了沒過、完全沒登記，三種都開得了。會改程式的前兩種當場退回；
/// 沒登記的開得成，走到開資料夾那格才停下、講要登記（tests/watch_tick.rs 守那一格）。
#[test]
fn work_that_changes_no_code_opens_whatever_the_check_says() {
    let red = says("", 1, r#"{"format":1,"total":1,"red":["甲"],"skipped":[]}"#);
    let mut r = rig("talk", Some(&red), &[]);
    r.register(None, &[]);
    r.try_open(TALK, NAME).unwrap();
    let why = r.work().unwrap_err();
    assert!(
        why.contains(
            "專案 foreman 尚未登記檢查腳本，無法建立修改程式的工作（仍可建立討論、量測等工作）"
        ) && why.contains("foreman project list foreman"),
        "{why}"
    );
    r.register(Some(CHECKS), &[]);
    failed(r.check());
    r.try_open(TALK, NAME).unwrap();
    assert!(
        r.work()
            .unwrap_err()
            .contains("未通過檢查，目前無法建立工作")
    );
    r.try_open(TALK, "不分專案").unwrap();
    r.try_open(WORK, "不分專案").unwrap();
}

/// 登記的五欄有一欄變了就要重查；一字不變再登記一次，查過的留著。
#[test]
fn changing_the_registration_asks_for_a_new_check() {
    let r = rig("reset", None, &[]);
    let base = Project {
        checks: Some(CHECKS.to_string()),
        ..r.project()
    };
    let change: [fn(&mut Project); 5] = [
        |p| p.path = "/elsewhere".to_string(),
        |p| p.remote = None,
        |p| p.branch = "next".to_string(),
        |p| p.checks = None,
        |p| p.pick = picks_of(&[("web/", "web")]),
    ];
    for (i, f) in change.iter().enumerate() {
        r.f.h.set_project(base.clone(), By::Cli).unwrap();
        store_common::mark_checked(&r.f.db, NAME);
        r.f.h.set_project(base.clone(), By::Cli).unwrap();
        assert!(matches!(r.state(), CheckState::Passed { .. }), "一字不變");
        let mut other = base.clone();
        f(&mut other);
        r.f.h.set_project(other, By::Cli).unwrap();
        assert_eq!(r.state(), CheckState::Unknown, "第 {i} 欄");
    }
}

/// 只改 PR 標題的格式跟跑不跑得起來無關：查過的留著。
#[test]
fn changing_only_the_pr_title_rule_keeps_the_check() {
    let r = rig("pr-title", None, &[]);
    let base = Project {
        checks: Some(CHECKS.to_string()),
        ..r.project()
    };
    r.f.h.set_project(base.clone(), By::Cli).unwrap();
    store_common::mark_checked(&r.f.db, NAME);
    let pr_title = Some("conventional".to_string());
    let other = Project { pr_title, ..base };
    r.f.h.set_project(other.clone(), By::Cli).unwrap();
    assert_eq!(r.f.reader().project(NAME).unwrap(), Some(other));
    assert!(matches!(r.state(), CheckState::Passed { .. }));
}

/// 只改換檔時不用等的程式也一樣：查過的留著。
#[test]
fn changing_only_the_programs_not_waited_for_keeps_the_check() {
    let r = rig("keep-running", None, &[]);
    let base = Project {
        checks: Some(CHECKS.to_string()),
        ..r.project()
    };
    r.f.h.set_project(base.clone(), By::Cli).unwrap();
    store_common::mark_checked(&r.f.db, NAME);
    let keep_running = Some(vec!["bin/".to_string()]);
    let other = Project {
        keep_running,
        ..base
    };
    r.f.h.set_project(other.clone(), By::Cli).unwrap();
    assert_eq!(r.f.reader().project(NAME).unwrap(), Some(other));
    assert!(matches!(r.state(), CheckState::Passed { .. }));
}

/// 查到一半改了登記：那一次的結果不算在新的登記上。
#[test]
fn a_registration_changed_midway_does_not_get_the_old_result() {
    let slow = says(
        "touch \"$FOREMAN_REPORT.started\"; while [ ! -e \"$FOREMAN_REPORT.go\" ]; do sleep 0.05; done",
        0,
        r#"{"format":1,"total":1,"red":[],"skipped":[]}"#,
    );
    let mut r = rig("midway", Some(&slow), &[]);
    let job = r.open();
    let runs = r.f.root.join("runs");
    let (h, other) = (
        r.f.h.clone(),
        Project {
            checks: Some(CHECKS.to_string()),
            pick: picks_of(&[("web/", "web")]),
            ..r.project()
        },
    );
    // 記號放在第一次跑的回報檔旁邊（執行資料夾裡）。
    let watcher = std::thread::spawn(move || {
        let until = Instant::now() + Duration::from_secs(60);
        while Instant::now() < until {
            for d in std::fs::read_dir(&runs).unwrap().flatten() {
                if d.path().join("report-1.json.started").exists() {
                    h.set_project(other, By::Cli).unwrap();
                    std::fs::write(d.path().join("report-1.json.go"), "").unwrap();
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("腳本一直沒跑");
    });
    assert_eq!(r.f.until_it_stops(job), Status::Done);
    watcher.join().unwrap();
    assert_eq!(r.state(), CheckState::Unknown);
}

/// 登記的腳本沒有執行權限、又用自己的位置找 repo：放在它旁邊跑，整趟（全部、每一種、最後那一趟，中間資料夾清空兩次）
/// 都找得到，`git status` 也是乾淨的。
#[test]
fn a_script_without_the_exec_bit_finds_the_repo() {
    let text = r#"#!/bin/sh
cd "$(dirname "$0")/.." && test -f src/lib.rs || exit 2
[ -z "$(git status --porcelain)" ] || { git status; exit 3; }
printf '%s' '{"format":1,"total":1,"red":[],"skipped":[]}' > "$FOREMAN_REPORT"
"#;
    let mut r = rig("no-exec", Some(text), &[("web/", "web"), ("todo/", "py")]);
    let state = r.check();
    assert!(matches!(state, CheckState::Passed { .. }), "{state:?}");
}

/// 資料夾開好之後專案改登記到別的 repo：不查那份舊的，停下、專案狀態不動；再查一次查的是新的那份。
#[test]
fn a_folder_opened_from_the_old_place_is_not_checked() {
    let mut r = rig("moved", Some(GOOD), &[]);
    let red = says("", 1, r#"{"format":1,"total":1,"red":["甲"],"skipped":[]}"#);
    let new = site("check-moved-to");
    new.on_main("script", &[(CHECKS, Some(red.as_bytes()))]);
    let job = r.open();
    while !matches!(r.f.status(job), Status::Running { step: 1, .. }) {
        r.f.tick_after(1_000);
    }
    r.site = new;
    r.register(Some(CHECKS), &[]);
    let Status::WaitingYou {
        why: Why::Broken { reason, .. },
        ..
    } = r.f.until_it_stops(job)
    else {
        panic!("該停下");
    };
    assert!(reason.contains("專案改登記到別處"), "{reason}");
    assert_eq!(r.state(), CheckState::Unknown);
    let last = r.f.reader().project_check(NAME).unwrap().unwrap().last;
    assert_eq!(last.map(|l| (l.job, l.now)), Some((job, ProbeNow::Stopped)));
    let found = failed(r.check());
    assert!(found.missing[0].contains("甲"), "{found:?}");
}

/// 資料夾開好之後，控制程式那份被搬走：停下的原因寫得出是哪個資料夾，出路是重下 `foreman project check`
/// （這種工作不能自己另開一件）。
#[test]
fn a_missing_folder_says_to_check_again() {
    let (s, o) = opened("gone", GOOD);
    let control = s.control(1);
    std::fs::rename(&control, control.with_extension("away")).unwrap();
    let done = probe::probe(&o, LONG, &mut |_| Ok(())).unwrap();
    let ProgramOutcome::Broken { reason, .. } = done.outcome else {
        panic!("該停下");
    };
    assert!(reason.contains(&control.display().to_string()), "{reason}");
    assert!(reason.contains("foreman project check"), "{reason}");
    assert!(!reason.contains("另開一件"), "{reason}");
}

/// 直接叫動作的場地：資料夾開好了，還沒查。
fn opened(name: &str, script: &str) -> (Site, ProgramOrder) {
    let s = site(&format!("probe-{name}"));
    s.on_main("script", &[(CHECKS, Some(script.as_bytes()))]);
    assert_passed(s.act(1, 1, "open-workspace"));
    let order = order(&s, 2);
    (s, order)
}

fn order(s: &Site, run: u64) -> ProgramOrder {
    let mut o = s.order(1, run, "probe-project");
    o.workspace.as_mut().unwrap().project.checks = Some(CHECKS.to_string());
    let dir = foreman::worker::message::run_dir(&s.dir.join("runs"), 1, run);
    std::fs::create_dir_all(&dir).unwrap();
    o.dir = Some(dir);
    o
}

fn go(o: &ProgramOrder, limit: Duration) -> Found {
    let done = probe::probe(o, limit, &mut |_| Ok(())).unwrap();
    done.probe.expect("該交查到什麼").found
}

const LONG: Duration = Duration::from_secs(600);

/// 每次跑都改同一項 git 設定的專案：查第二次時設定已經是改過的樣子，看不出又改了。所以同一份資料夾不查第二次。
#[test]
fn one_folder_is_checked_only_once() {
    let ok = r#"{"format":1,"total":1,"red":[],"skipped":[]}"#;
    let (s, o) = opened("once", &says("git config core.hooksPath .husky", 0, ok));
    assert!(go(&o, LONG).missing[0].contains("會改 git 的設定"));
    let again = probe::probe(&order(&s, 3), LONG, &mut |_| Ok(())).unwrap();
    assert!(again.probe.is_none());
    let ProgramOutcome::Broken { reason, .. } = again.outcome else {
        panic!("該停下：{:?}", again.outcome);
    };
    assert!(reason.contains("foreman project check demo"), "{reason}");
}

/// 資料夾開好之後主分支又往前走：查的是最新的。
#[test]
fn the_newest_main_is_checked() {
    let (s, o) = opened("newest", GOOD);
    let red = says(
        "",
        1,
        r#"{"format":1,"total":1,"red":["新的"],"skipped":[]}"#,
    );
    s.on_main("later", &[(CHECKS, Some(red.as_bytes()))]);
    assert!(go(&o, LONG).missing[0].contains("新的"));
}

/// 這台一直有別的檢查握著本機檢查的位置，排到查專案的時限還沒輪到：說是排隊沒輪到、套件與測試寫沒查，腳本不跑。
/// 排不到的那次不算查過：放開之後同一份資料夾照樣查得起來。
#[test]
fn waiting_for_local_checks_past_the_limit_runs_nothing_and_says_why() {
    // 腳本一起來就在回報旁邊留記號：記號在就是跑過。
    let script = format!(
        "#!/bin/sh\ntouch \"$(dirname \"$FOREMAN_REPORT\")/ran\"\n{}",
        GOOD.strip_prefix("#!/bin/sh\n").unwrap()
    );
    let (s, mut o) = opened("queue-late", &script);
    let lock = s.dir.join("checks.lock");
    o.checks_lock = Some(lock.clone());
    let holder = lock_common::Holder::sleeping(&lock);
    let found = go(&o, Duration::from_secs(2));
    assert_eq!(found.missing.len(), 1, "{found:?}");
    assert!(
        (found.missing[0]).starts_with("排隊等本機檢查到了查專案的時限（1 分鐘），沒有跑"),
        "{found:?}"
    );
    assert_eq!(found.unchecked, ["套件與測試（排隊沒輪到）"]);
    assert!(!o.dir.unwrap().join("ran").exists(), "沒輪到卻跑了腳本");

    drop(holder);
    let mut again = order(&s, 3);
    again.checks_lock = Some(lock);
    let found = go(&again, LONG);
    assert!(found.missing.is_empty(), "{found:?}");
    assert!(again.dir.unwrap().join("ran").exists(), "放開之後沒跑腳本");
}

fn alive(pid: &str) -> bool {
    // 已經死了、還沒被收屍的（Z）算不在。
    std::fs::read_to_string(format!("/proc/{}/stat", pid.trim()))
        .is_ok_and(|s| !s.rsplit(')').next().unwrap().trim_start().starts_with('Z'))
}

/// 一直不結束：到時間連它開的程式一起收掉，記成沒過，後面的種類寫沒查。
#[test]
fn a_script_that_never_ends_is_put_down_with_its_children() {
    let script = "#!/bin/sh\n[ -z \"$FOREMAN_CHECKS\" ] || { sleep 300 & echo $! > \"$FOREMAN_REPORT.pid\"; sleep 300; }\nprintf '{\"format\":1,\"total\":1,\"red\":[],\"skipped\":[]}' > \"$FOREMAN_REPORT\"\n";
    let (_s, mut o) = opened("hang", script);
    let ws = o.workspace.as_mut().unwrap();
    ws.project.pick = picks_of(&[("web/", "web"), ("todo/", "py")]);
    let start = Instant::now();
    let found = go(&o, Duration::from_secs(2));
    assert!(start.elapsed() < Duration::from_secs(60), "沒有照期限收");
    assert_eq!(found.missing.len(), 1, "{found:?}");
    assert!(found.missing[0].starts_with("web 這一種跑了"), "{found:?}");
    assert_eq!(found.unchecked, ["py 這一種（前一種沒跑完）"]);
    let pid = std::fs::read_to_string(o.dir.unwrap().join("report-2.json.pid")).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while alive(&pid) {
        assert!(Instant::now() < until, "腳本開的程式還在：{pid}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// 每一次都在期限內，但「先跑改到的、再全部跑一次」加起來超過：也是沒過。
#[test]
fn picked_kinds_count_towards_the_time() {
    let ok = r#"{"format":1,"total":1,"red":[],"skipped":[]}"#;
    let (_s, mut o) = opened("sum", &says("sleep 3", 0, ok));
    let limit = Duration::from_secs(5);
    o.workspace.as_mut().unwrap().project.pick = picks_of(&[("web/", "web")]);
    let found = go(&o, limit);
    assert_eq!(found.missing.len(), 1, "{found:?}");
    assert!(found.missing[0].contains("合起來算"), "{found:?}");
}

/// 種類多到這一格的時限裝不下，自己停下說原因，不等巡查判逾時。
#[test]
fn too_many_slow_kinds_stop_and_say_why() {
    let ok = r#"{"format":1,"total":1,"red":[],"skipped":[]}"#;
    // 全部跑一次很快、每一種都慢：加起來不算超過，但一種一種查不完。
    let slow = says("[ -z \"$FOREMAN_CHECKS\" ] || sleep 1", 0, ok);
    let (_s, mut o) = opened("many", &slow);
    let names: Vec<String> = (0..16).map(|n| format!("k{n}")).collect();
    let picks: Vec<(&str, &str)> = names.iter().map(|n| ("web/", n.as_str())).collect();
    o.workspace.as_mut().unwrap().project.pick = picks_of(&picks);
    let found = go(&o, Duration::from_secs(3));
    assert_eq!(found.missing.len(), 1, "{found:?}");
    assert!(found.missing[0].contains("種類太多"), "{found:?}");
    assert!(
        found.unchecked.last().unwrap() == "k15 這一種（時間用完）",
        "{found:?}"
    );
}

/// 一種一種跑到總時限（時限的 3 倍，從排隊前算）用完時說哪一句：不算排隊、照平均剩下的都還開始得了才說是排隊吃掉的，
/// 種類真的太多（就算沒排隊也跑不完）照樣叫人併。拿掉估剩下幾種那段，「排隊很久、種類也真的太多」那列會紅。
/// 保護不到：`run_all` 有沒有把從排隊前算的時間接進總時限（這支不經過 `run_all`），那一行只靠程式碼審查。
#[test]
fn kinds_out_of_time_tells_queue_from_too_many_kinds() {
    const QUEUE: &str = "前面排隊等本機檢查等太久";
    const MANY: &str = "登記的種類太多";
    let m = |n: u64| Duration::from_secs(n * 60);
    let limit = m(30);
    // （從排隊前、從輪到後、平均一種、還剩幾種含這一種，要的開頭；None 是還沒用完）
    type Row = (u64, u64, Option<u64>, usize, Option<&'static str>);
    let rows: [Row; 8] = [
        (90, 75, Some(10), 3, None),
        (91, 80, Some(10), 2, Some(QUEUE)),
        (91, 80, Some(10), 3, Some(MANY)),
        (95, 80, Some(10), 14, Some(MANY)),
        (91, 90, Some(10), 1, Some(QUEUE)),
        (91, 91, Some(10), 1, Some(MANY)),
        (95, 90, None, 5, Some(QUEUE)),
        (95, 91, None, 5, Some(MANY)),
    ];
    for (queued, began, per, left, want) in rows {
        let clock = probe::KindsClock {
            since_queued: m(queued),
            since_began: m(began),
            per_kind: per.map(m),
            left,
        };
        let got = probe::kinds_out_of_time(limit, &clock);
        let ok = match (got, want) {
            (None, None) => true,
            (Some(g), Some(w)) => g.starts_with(w),
            _ => false,
        };
        assert!(ok, "{clock:?}：要 {want:?}，拿到 {got:?}");
    }
}

/// 裝套件很久、測試很快的專案：真的工作只裝一次，不能算成裝兩次就擋下。接在那一種後面再全跑會紅的，要看得出來。
#[test]
fn slow_installs_are_counted_once() {
    let ok = r#"{"format":1,"total":1,"red":[],"skipped":[]}"#;
    let install = "[ -d target/dep ] || { sleep 3; mkdir -p target/dep; }";
    let (_s, mut o) = opened("install-slow", &says(install, 0, ok));
    o.workspace.as_mut().unwrap().project.pick = picks_of(&[("web/", "web")]);
    let found = go(&o, Duration::from_secs(5));
    assert!(found.missing.is_empty(), "{found:?}");

    // `web` 留下的東西會讓接著的全部跑一次變紅。
    let leaves = "#!/bin/sh\nr=; c=0\n[ -d target/dep ] || { sleep 3; mkdir -p target/dep; }\nif [ -n \"$FOREMAN_CHECKS\" ]; then touch target/left; elif [ -e target/left ]; then r='\"乙\"'; c=1; fi\nprintf '{\"format\":1,\"total\":1,\"red\":[%s],\"skipped\":[]}' \"$r\" > \"$FOREMAN_REPORT\"\nexit $c\n";
    let (_s, mut o) = opened("leaves", leaves);
    o.workspace.as_mut().unwrap().project.pick = picks_of(&[("web/", "web")]);
    let found = go(&o, Duration::from_secs(5));
    assert_eq!(
        found.missing,
        ["先跑改到的那幾種、再接著全部跑一次有 1 個紅的：乙。先在主分支修好"]
    );

    // 兩種各裝各的：真的工作各裝一次就跑得完。
    let two = "#!/bin/sh\nneed() { [ -d target/$1 ] || { sleep 3; mkdir -p target/$1; }; }\nfor k in ${FOREMAN_CHECKS:-web py}; do need $k; done\nprintf '{\"format\":1,\"total\":1,\"red\":[],\"skipped\":[]}' > \"$FOREMAN_REPORT\"\n";
    let (_s, mut o) = opened("two-installs", two);
    o.workspace.as_mut().unwrap().project.pick = picks_of(&[("web/", "web"), ("todo/", "py")]);
    let found = go(&o, Duration::from_secs(8));
    assert!(found.missing.is_empty(), "{found:?}");
}

/// 接著全部跑的那一次什麼都沒跑到、全部跳過：真的工作會停下，查專案也要算沒過。
#[test]
fn the_full_run_after_the_kinds_is_judged_the_same_way() {
    for (name, second, want) in [
        (
            "after-zero",
            "0,\"red\":[],\"skipped\":[]",
            "一個測試都沒跑到（共 0 個），真的工作跑到這裡也會停下。看檢查腳本為什麼跑不到",
        ),
        (
            "after-skip",
            "1,\"red\":[],\"skipped\":[\"甲\"]",
            "1 個全部跳過，真的工作跑到這裡也會停下。看檢查腳本為什麼跑不到",
        ),
    ] {
        let script = format!(
            "#!/bin/sh\nr='1,\"red\":[],\"skipped\":[]'\n[ -z \"$FOREMAN_CHECKS\" ] && [ -e target/part ] && r='{second}'\n[ -z \"$FOREMAN_CHECKS\" ] || {{ mkdir -p target; touch target/part; }}\nprintf '{{\"format\":1,\"total\":%s}}' \"$r\" > \"$FOREMAN_REPORT\"\n"
        );
        let (_s, mut o) = opened(name, &script);
        o.workspace.as_mut().unwrap().project.pick = picks_of(&[("web/", "web")]);
        let found = go(&o, LONG);
        assert_eq!(found.missing.len(), 1, "{name}：{found:?}");
        assert!(found.missing[0].contains(want), "{name}：{found:?}");
    }
}

/// 背景程式收尾時還在建唯讀的資料夾，過一下自己停：等它停下再清得掉，不算沒過。
#[test]
fn folders_turned_read_only_while_waiting_are_cleaned() {
    let ok = r#"{"format":1,"total":1,"red":[],"skipped":[]}"#;
    let busy = "for n in 1 2 3 4; do timeout 2 sh -c \"while :; do mkdir -p target/w/a$n/b; chmod 555 target/w/a$n; done\" >/dev/null 2>&1 & done\nsleep 0.1";
    let (s, mut o) = opened("late-read-only", &says(busy, 0, ok));
    o.workspace.as_mut().unwrap().project.pick = picks_of(&[("web/", "web"), ("todo/", "py")]);
    let found = go(&o, LONG);
    // 最後那次跑留下的背景程式還會再建 2 秒，等它停了才刪得掉。
    let until = Instant::now() + LONG;
    while let Err(e) = foreman::workspace::remove_tree(&s.control(1)) {
        assert!(Instant::now() < until, "{e}");
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(found.missing.is_empty(), "{found:?}");
}

/// 登記六種、共用一份要裝一陣子的套件：真的工作只裝一次，不能說種類太多。
#[test]
fn six_kinds_sharing_one_install_are_not_too_many() {
    let ok = r#"{"format":1,"total":1,"red":[],"skipped":[]}"#;
    let install = "[ -d target/dep ] || { sleep 2; mkdir -p target/dep; }";
    let (_s, mut o) = opened("six", &says(install, 0, ok));
    let picks = [
        ("a/", "a"),
        ("b/", "b"),
        ("c/", "c"),
        ("d/", "d"),
        ("e/", "e"),
        ("f/", "f"),
    ];
    o.workspace.as_mut().unwrap().project.pick = picks_of(&picks);
    let found = go(&o, Duration::from_secs(5));
    assert!(found.missing.is_empty(), "{found:?}");
}

/// 測試留下唯讀的資料夾（Go 的套件快取就是）：清得掉，後面的種類照查。
#[test]
fn read_only_leftovers_are_cleaned() {
    let ok = r#"{"format":1,"total":1,"red":[],"skipped":[]}"#;
    let script = says(
        "mkdir -p target/mod/x && touch target/mod/x/a && chmod 555 target/mod/x target/mod",
        0,
        ok,
    );
    let (s, mut o) = opened("read-only", &script);
    o.workspace.as_mut().unwrap().project.pick = picks_of(&[("web/", "web"), ("todo/", "py")]);
    let found = go(&o, LONG);
    foreman::workspace::remove_tree(&s.control(1)).unwrap();
    assert!(found.missing.is_empty(), "{found:?}");
}

/// 時好時壞的測試：先跑的那次與接著全部跑的那次都要單獨重跑才過，真的工作會停下，查專案也要算沒過。
/// 合在一次跑才紅的，不說成哪一種不認得。
#[test]
fn flaky_twice_and_red_only_together_are_named() {
    let flaky = "#!/bin/sh\necho '測試自己印的'\nif [ -n \"$FOREMAN_ONLY\" ]; then r=; c=0; else r='\"甲\"'; c=1; fi\nprintf '{\"format\":1,\"total\":3,\"red\":[%s],\"skipped\":[]}' \"$r\" > \"$FOREMAN_REPORT\"\nexit $c\n";
    let together = "#!/bin/sh\nr=; c=0\ncase \"$FOREMAN_CHECKS\" in *' '*) r='\"乙\"'; c=1;; esac\nprintf '{\"format\":1,\"total\":3,\"red\":[%s],\"skipped\":[]}' \"$r\" > \"$FOREMAN_REPORT\"\nexit $c\n";
    let unknown = "#!/bin/sh\ncase \"$FOREMAN_CHECKS\" in *' '*) echo \"不認得 $FOREMAN_CHECKS\"; exit 2;; esac\nprintf '{\"format\":1,\"total\":1,\"red\":[],\"skipped\":[]}' > \"$FOREMAN_REPORT\"\n";
    for (name, script, want) in [
        (
            "flaky",
            flaky,
            "有測試時好時壞，真的工作跑到這裡也會停下，先在主分支把它修穩：甲 這件工作第二次時好時壞",
        ),
        ("together", together, "web、py 合在一次跑時有 1 個紅的（"),
        (
            "together-unknown",
            unknown,
            "web、py 合在一次跑時，檢查腳本不認得或跑不起來（",
        ),
    ] {
        let (_s, mut o) = opened(name, script);
        o.workspace.as_mut().unwrap().project.pick = picks_of(&[("web/", "web"), ("todo/", "py")]);
        let found = go(&o, LONG);
        assert_eq!(found.missing.len(), 1, "{name}：{found:?}");
        assert!(found.missing[0].contains(want), "{name}：{found:?}");
        if name == "flaky" {
            // 測試印的東西接在最後，後面不再接我們的話：不然看起來像是測試印的。
            assert!(found.missing[0].ends_with("測試自己印的"), "{found:?}");
        } else {
            assert!(found.missing[0].starts_with("web、py"), "{found:?}");
        }
    }
}

/// 每一種要自己裝得起來：只有全部跑一次時才裝套件的，真的工作先跑改到的那一種就會紅，查的時候要看得出來。
#[test]
fn a_kind_that_leans_on_the_full_run_is_caught() {
    let script = "#!/bin/sh\n[ -n \"$FOREMAN_CHECKS\" ] || mkdir -p target/dep\n[ -d target/dep ] || { echo 'ERR 套件還沒裝'; exit 1; }\nprintf '{\"format\":1,\"total\":1,\"red\":[],\"skipped\":[]}' > \"$FOREMAN_REPORT\"\n";
    // 假專案的 .gitignore 列了 target/：裝出來的東西多半不進版控，照樣要清掉。
    let (_s, mut o) = opened("lean", script);
    o.workspace.as_mut().unwrap().project.pick = picks_of(&[("web/", "web")]);
    let found = go(&o, LONG);
    assert_eq!(found.missing.len(), 1, "{found:?}");
    assert!(
        found.missing[0].contains("登記了 web 這一種")
            && found.missing[0].contains("ERR 套件還沒裝"),
        "{found:?}"
    );
}

/// 自己寫的步驟表裡放了查專案那格：不因此放過，那一格查了沒過照樣往下走。
#[test]
fn a_table_that_checks_the_project_itself_is_still_refused() {
    let r = rig("own-table", Some(GOOD), &[]);
    let table = TABLE.replace("name = \"project-check\"", "name = \"mine\"");
    assert_ne!(table, TABLE);
    let (snapshot, _) = foreman_core::snapshot::freeze(&table, &none).unwrap();
    let job = foreman::store::NewJob {
        snapshot,
        given: Default::default(),
        ..store_common::new_job("自己查")
    };
    let e = r.f.h.open_job(job).unwrap_err();
    assert!(matches!(e, StoreError::ProjectNotReady { .. }), "{e:?}");
}

/// 查的時候別處盯著的檔變了（可能是你改的）：停下、不交查到什麼，專案狀態就不會動。
#[test]
fn a_change_elsewhere_drops_the_result() {
    let (s, mut o) = opened("elsewhere", "");
    let other = s.dir.join("settings.json");
    std::fs::write(&other, "{}").unwrap();
    let ok = r#"{"format":1,"total":1,"red":[],"skipped":[]}"#;
    let script = says(&format!("echo x >> '{}'", other.display()), 0, ok);
    s.on_main("touch", &[(CHECKS, Some(script.as_bytes()))]);
    o.watch = Some(Watch {
        spots: vec![Spot {
            path: other,
            committed_ok: false,
            settings: false,
        }],
        ..Watch::default()
    });
    let dir = o.dir.clone().unwrap();
    write_order(&dir, &o).unwrap();
    let ran = Command::new(BIN)
        .arg("program")
        .arg(&dir)
        .env_remove("FOREMAN_JOB")
        .env_remove("FOREMAN_RUN")
        .status()
        .unwrap();
    assert!(ran.success() && dir.join(RESULT_FILE).exists());
    let f: ProgramFinish = read_finish(&dir).unwrap().unwrap();
    assert!(matches!(f.outcome, ProgramOutcome::Broken { .. }), "{f:?}");
    assert!(f.probe.is_none() && f.changed.is_some());
}

/// 起背景程式查一次，`front` 依序排在找程式的路徑最前面。
fn found_with_path(o: &ProgramOrder, front: &[&Path]) -> Found {
    let dir = o.dir.clone().unwrap();
    write_order(&dir, o).unwrap();
    let own = std::env::var_os("PATH").unwrap();
    let all = (front.iter().map(|d| d.to_path_buf())).chain(std::env::split_paths(&own));
    let ran = Command::new(BIN)
        .arg("program")
        .arg(&dir)
        .env("PATH", std::env::join_paths(all).unwrap())
        .env_remove("FOREMAN_JOB")
        .env_remove("FOREMAN_RUN")
        .status()
        .unwrap();
    assert!(ran.success());
    read_finish(&dir).unwrap().unwrap().probe.unwrap().found
}

/// 找程式的路徑指到使用者自己那份專案：查得過也不算。
#[test]
fn a_path_into_your_own_copy_is_refused() {
    let (s, o) = opened("path", GOOD);
    let venv = s.user.join(".venv/bin");
    let found = found_with_path(&o, &[&venv]);
    assert_eq!(found.missing.len(), 1, "{found:?}");
    assert!(
        found.missing[0].contains(venv.to_str().unwrap()),
        "{found:?}"
    );
}

/// 啟動時指定的防護資料夾剛好在專案裡：不因為它沒過。指定的是專案外的捷徑時，控制程式把同一個捷徑放進 PATH、
/// 也寫進派工單，照樣認得；PATH 裡寫的是真的位置也一樣。
#[test]
fn the_guard_folder_inside_the_project_is_let_through() {
    for (name, said_link, path_link) in [
        ("plain", false, false),
        ("link", true, true),
        ("link-said", true, false),
    ] {
        let (s, mut o) = opened(&format!("guard-{name}"), GOOD);
        let guard = s.user.join("guard/bin");
        std::fs::create_dir_all(&guard).unwrap();
        let link = s.dir.join("guard-link");
        std::os::unix::fs::symlink(&guard, &link).unwrap();
        let pick = |is_link: bool| if is_link { &link } else { &guard };
        o.path_prepend = Some(pick(said_link).clone());
        let found = found_with_path(&o, &[pick(path_link)]);
        assert_eq!(found.missing, Vec::<String>::new(), "{name}");
    }
}

/// 只放過防護本身：上層、底下、名字像的、`.venv/bin` 照樣沒過，而且只列這幾個。防護不排第一個，不能靠順序認。
#[test]
fn only_the_guard_folder_itself_is_let_through() {
    let (s, mut o) = opened("guard-near", GOOD);
    let at = |d: &str| {
        let d = s.user.join(d);
        std::fs::create_dir_all(&d).unwrap();
        d
    };
    let guard = at("guard/bin");
    let bad = [
        at(".venv/bin"),
        at("guard"),
        at("guard/bin/inner"),
        at("guard/bin2"),
    ];
    o.path_prepend = Some(guard.clone());
    let mut front: Vec<&Path> = bad.iter().map(PathBuf::as_path).collect();
    front.push(&guard);
    let found = found_with_path(&o, &front);
    assert_eq!(found.missing.len(), 1, "{found:?}");
    assert_eq!(listed(&found), BTreeSet::from(bad));
}

/// 派工單沒寫防護在哪（換版前派的）：照舊沒過、列出那個資料夾。
#[test]
fn an_order_without_the_guard_folder_lets_nothing_through() {
    let (s, o) = opened("guard-unsaid", GOOD);
    let guard = s.user.join("guard/bin");
    std::fs::create_dir_all(&guard).unwrap();
    let found = found_with_path(&o, &[&guard]);
    assert_eq!(found.missing.len(), 1, "{found:?}");
    assert_eq!(listed(&found), BTreeSet::from([guard]));
}

/// 「指到你自己那份專案裡」那句列出的資料夾。
fn listed(found: &Found) -> BTreeSet<PathBuf> {
    let (_, rest) = found.missing[0].split_once("專案裡：").unwrap();
    let (dirs, _) = rest.split_once('。').unwrap();
    dirs.split('、').map(PathBuf::from).collect()
}

/// 起好的控制程式；測試中途失敗也一定收掉。
struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Cli {
    db: PathBuf,
    home: PathBuf,
}

impl Cli {
    /// 編輯器裡的 AI 下的指令：回結束碼與印的字。
    fn run(&self, args: &[&str]) -> (i32, String) {
        let o = self
            .command(args)
            .env("FOREMAN_TEST_AS", "editor")
            .output()
            .unwrap();
        let text = String::from_utf8([o.stdout, o.stderr].concat()).unwrap();
        (o.status.code().unwrap(), text)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(BIN);
        c.args(args)
            .arg("--db")
            .arg(&self.db)
            .env("HOME", &self.home);
        c.env_remove("FOREMAN_JOB").env_remove("FOREMAN_RUN");
        c
    }

    fn until(&self, want: &str) -> String {
        let until = Instant::now() + Duration::from_secs(90);
        loop {
            let (_, text) = self.run(&["project", "list", "demo"]);
            if text.contains(want) {
                return text;
            }
            assert!(Instant::now() < until, "等不到「{want}」：{text}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// 指令從頭走一遍（真的 `foreman run`）：登記就自己開查；沒過說缺什麼、開工作被退回；編輯器裡的 AI 補好、重查，就開得了；
/// 一字不變再登記不重查。
#[test]
fn from_the_command_line_register_fail_fix_and_check_again() {
    let s = site("check-cli");
    let ok = r#"{"format":1,"total":1,"red":["甲"],"skipped":[]}"#;
    s.on_main("script", &[(CHECKS, Some(says("", 1, ok).as_bytes()))]);
    sh_git(&s.user, &["pull", "-q", "origin", "main"]);
    let cli = Cli {
        db: s.dir.join("f.db"),
        home: s.dir.clone(),
    };
    let tables = s.dir.join("tables");
    std::fs::create_dir_all(&tables).unwrap();
    let work = tables.join("work.toml");
    std::fs::write(&work, WORK).unwrap();
    let user = s.user.to_str().unwrap();
    let set = [
        "project", "set", "demo", "--path", user, "--branch", "main", "--checks", CHECKS,
    ];
    let (code, text) = cli.run(&set);
    assert_eq!(code, 0, "{text}");
    assert!(
        text.contains("開始查跑不跑得起來：工作 1（控制程式現在沒開，開了才會查）"),
        "{text}"
    );
    let new = [
        "job",
        "new",
        work.to_str().unwrap(),
        "--project",
        "demo",
        "--title",
        "改一段",
    ];
    let (code, text) = cli.run(&new);
    assert_eq!(code, 1, "{text}");
    assert!(
        text.starts_with("沒有照做：專案 demo 正在檢查能否執行"),
        "{text}"
    );

    let ledger = s.dir.join("ledger");
    let mut cmd = cli.command(&[
        "run",
        "--web-port",
        "0",
        "--every",
        "100",
        "--ledger",
        ledger.to_str().unwrap(),
        "--tables",
        tables.to_str().unwrap(),
    ]);
    let _daemon = Daemon(cmd.stdout(Stdio::null()).spawn().unwrap());
    let text = cli.until("還不能開工作，缺 1 樣");
    assert!(
        text.contains("　✗ 測試有 1 個紅的：甲。先在主分支修好"),
        "{text}"
    );
    let (code, text) = cli.run(&new);
    assert_eq!(code, 1, "{text}");
    assert!(
        text.starts_with("沒有照做：專案 demo 未通過檢查，目前無法建立工作。看查得怎樣、缺什麼："),
        "{text}"
    );

    s.on_main("fix", &[(CHECKS, Some(GOOD.as_bytes()))]);
    let (code, text) = cli.run(&["project", "check", "demo"]);
    assert_eq!(code, 0, "{text}");
    let text = cli.until("可以開工作（");
    assert!(
        text.contains("　共 3 個測試，過 2 個，跳過 1 個（在這裡跑不到，沒有驗過）：db 連資料庫"),
        "{text}"
    );
    let (code, text) = cli.run(&new);
    assert_eq!(code, 0, "{text}");
    let (_, text) = cli.run(&set);
    assert!(
        text.contains("跑檢查要用的登記沒變，查過的結果留著"),
        "{text}"
    );
    let (code, text) = cli.run(&["project", "check", "nope"]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("專案 nope 還沒登記"), "{text}");
    assert!(Path::new(user).join(CHECKS).exists());
}

/// `project list <名字>` 每種狀態各印什麼：沒檢查腳本的看得到缺它、不叫人去查（照做一定不過）；
/// 查了沒過的多一行「什麼照樣開得了」；還沒查、查過可以的沒有那一行。
#[test]
fn list_of_one_project_says_what_is_missing_and_what_still_opens() {
    let s = site("check-list");
    std::fs::create_dir_all(s.user.join("scripts")).unwrap();
    std::fs::write(s.user.join(CHECKS), GOOD).unwrap();
    let cli = Cli {
        db: s.dir.join("f.db"),
        home: s.dir.clone(),
    };
    let (user, db) = (s.user.to_str().unwrap(), cli.db.to_str().unwrap());
    let run = |args: &[&str]| {
        let (code, text) = cli.run(args);
        assert_eq!(code, 0, "{args:?}：{text}");
        text
    };
    let set = |more: &[&str]| {
        let base = [
            "project", "set", "demo", "--path", user, "--branch", "main", "--local",
        ];
        run(&[&base, more].concat());
    };
    let shown = || run(&["project", "list", "demo"]);
    let still = "　擋的只有改程式的工作；討論、量測這類照樣開得了";
    let missing = "demo　沒登記檢查腳本，還不能開改程式的工作；討論、量測這類照樣開得了\n";

    set(&[]);
    let again = format!(
        "補好後再登記：foreman project set demo --path {user} --branch main --local --db {db} --checks <腳本>\n"
    );
    assert_eq!(shown(), format!("{missing}{again}"));
    let all = run(&["project", "list"]);
    assert!(all.ends_with("；還不能開改程式的工作\n"), "{all}");
    // 明講要查的照開；查的時候看得到正在查。
    run(&["project", "check", "demo"]);
    let text = shown();
    assert!(
        text.starts_with(missing) && text.contains("正在查：工作 1"),
        "{text}"
    );
    // 正在查同一份時再登記一次：印那一件的編號，不說「先不查」。
    let text = run(&[
        "project", "set", "demo", "--path", user, "--branch", "main", "--local",
    ]);
    assert!(
        text.contains("正在查跑不跑得起來：工作 1") && !text.contains("先不查"),
        "{text}"
    );

    let sql = |sql: &str| {
        let conn = rusqlite::Connection::open(&cli.db).unwrap();
        conn.execute(sql, []).unwrap();
    };
    // 明講要查、查完沒過：查到的其他幾樣照列，一樣不叫人去查。
    sql(
        r#"UPDATE projects SET check_state = 'failed', check_at = 1, check_found = '{"missing":["PATH 指到專案裡"]}'"#,
    );
    let text = shown();
    assert!(
        text.starts_with(&format!("{missing}　✗ PATH 指到專案裡\n"))
            && !text.contains("project check"),
        "{text}"
    );

    set(&["--checks", CHECKS]);
    sql(
        r#"UPDATE jobs SET state = json_set(state, '$.status', json('{"kind":"done"}')), version = version + 1"#,
    );
    let text = shown();
    assert_eq!(
        text,
        format!(
            "demo　還沒查過跑不跑得起來，還不能開工作\n要查：foreman project check demo --db {db}\n"
        )
    );
    sql(
        r#"UPDATE projects SET check_state = 'failed', check_at = 1, check_found = '{"missing":["甲"]}'"#,
    );
    let text = shown();
    assert!(
        text.contains("查過，還不能開工作，缺 1 樣") && text.contains("補好後重查："),
        "{text}"
    );
    assert_eq!(text.lines().last(), Some(still), "{text}");
    store_common::mark_checked(&cli.db, "demo");
    let text = shown();
    assert!(
        text.starts_with("demo　可以開工作（") && !text.contains("照樣開得了"),
        "{text}"
    );
}

/// 印出來給人照抄的指令：名字有空白、只用本機的專案，照抄都跑得動、帶著同一份資料檔、登記不走樣。
#[test]
fn printed_commands_can_be_copied_as_they_are() {
    let s = site("check-copy");
    let red = says("", 1, r#"{"format":1,"total":1,"red":["甲"],"skipped":[]}"#);
    std::fs::create_dir_all(s.user.join("scripts")).unwrap();
    std::fs::write(s.user.join(CHECKS), red).unwrap();
    let cli = Cli {
        db: s.dir.join("f.db"),
        home: s.dir.clone(),
    };
    let user = s.user.to_str().unwrap();
    let (code, text) = cli.run(&[
        "project",
        "set",
        "my demo",
        "--path",
        user,
        "--branch",
        "main",
        "--local",
        "--checks",
        CHECKS,
        "--pick",
        "web/,a b/=web,py",
    ]);
    assert_eq!(code, 0, "{text}");
    let row = || {
        let conn = rusqlite::Connection::open(&cli.db).unwrap();
        let sql =
            "SELECT name, path, remote IS NULL, branch, checks, pick, check_state FROM projects";
        conn.query_row(sql, [], |r| {
            Ok((0..7)
                .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
                .collect::<Vec<_>>())
        })
        .unwrap()
    };
    // 照抄印的整行：換掉開頭的 foreman，經 shell 跑。
    let copy = |text: &str| {
        let at = text
            .rfind("foreman project ")
            .unwrap_or_else(|| panic!("沒印指令：{text}"));
        let line = text[at..].lines().next().unwrap();
        let line = line.split(['；', '（']).next().unwrap();
        let o = Command::new("sh")
            .args(["-c", &line.replacen("foreman", &format!("'{BIN}'"), 1)])
            .env("HOME", &cli.home)
            .env("FOREMAN_TEST_AS", "editor")
            .env_remove("FOREMAN_JOB")
            .env_remove("FOREMAN_RUN")
            .output()
            .unwrap();
        let said = String::from_utf8([o.stdout, o.stderr].concat()).unwrap();
        (o.status.code().unwrap(), format!("{line}\n{said}"))
    };
    // 控制程式沒開時再查一次：不只說在查，也說要開了才會查。
    let (code, text) = cli.run(&["project", "check", "my demo"]);
    assert_eq!(code, 0, "{text}");
    assert!(
        text.contains("已經在查了：工作 1（控制程式現在沒開，開了才會查）"),
        "{text}"
    );
    let (code, said) = copy(&text);
    assert!(code == 0 && said.contains("正在查：工作 1"), "{said}");

    // 記成查過沒過，不起控制程式。
    let conn = rusqlite::Connection::open(&cli.db).unwrap();
    conn.execute(
        "UPDATE projects SET check_state = 'failed', check_at = 1, check_found = '{\"missing\":[\"甲\"]}'",
        [],
    )
    .unwrap();
    drop(conn);
    let before = row();
    let (_, text) = cli.run(&["project", "list", "my demo"]);
    assert!(text.contains("要改登記的話，拿現在這份去改"), "{text}");
    let (code, said) = copy(&text);
    assert_eq!(code, 0, "{said}");
    assert_eq!(row(), before, "照抄之後登記變了：{said}");

    let work = s.dir.join("work.toml");
    std::fs::write(&work, WORK).unwrap();
    let new = [
        "job",
        "new",
        work.to_str().unwrap(),
        "--project",
        "my demo",
        "--title",
        "改一段",
    ];
    let (code, text) = cli.run(&new);
    assert_eq!(code, 1, "{text}");
    let (code, said) = copy(&text);
    assert!(code == 0 && said.contains("工作 1"), "{said}");
}

/// 排隊等過一陣子才輪到時，跑得完的照樣過：每一段的時限從輪到之後才算，排隊的時間不能把它吃掉、說成測試太慢。
/// 第一段時限改回從排隊前算，這支會紅。
#[test]
fn a_wait_in_the_local_checks_line_does_not_eat_the_test_time() {
    let script = says(
        "sleep 4",
        0,
        r#"{"format":1,"total":1,"red":[],"skipped":[]}"#,
    );
    let (s, mut o) = opened("queue-then-run", &script);
    let lock = s.dir.join("checks.lock");
    o.checks_lock = Some(lock.clone());
    let holder = lock_common::Holder::sleeping(&lock);
    let t = std::thread::spawn(move || {
        // 秒數證明沒發生：握著 3 秒再放；排隊那邊每 2 秒才試一次拿鎖（`checks_queue.rs` 的 `HOLD_RETRY`），實際排隊至少 2 秒，
        // 加上腳本 4 秒一定超過時限 6 秒，但腳本自己不會。
        std::thread::sleep(Duration::from_secs(3));
        drop(holder);
    });
    let found = go(&o, Duration::from_secs(6));
    t.join().unwrap();
    assert!(found.missing.is_empty(), "{found:?}");
}
