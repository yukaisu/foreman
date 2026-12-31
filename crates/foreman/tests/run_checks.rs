//! 跑檢查那一格（`run-checks`）：在控制程式那份跑假的檢查腳本，演判定表的七種情況，各走到該走的地方；
//! 挑一部分過了就交出去、挑的那部分沒測到東西才接著跑全套、改到沒列的路徑全跑、重跑的回報怎麼算數、測試途中改 HEAD 或已追蹤的檔不算過、
//! 專案登記的腳本讀主分支那版、被砍在每個小步驟之間換執行編號重來結果一樣、腳本留給 GitHub 的關名記進結果。
//! 給不給腳本「可以只查語法」的開關：專案公開、步驟表有等檢查與合併兩格才給；私人、問不到、看不懂、單獨重跑都不給，
//! 外面剛好設了也漏不進去，原因寫進執行資料夾。合併那格的補跑不給在 `github_left.rs`。
//! 腳本還有別支程序開著寫入端（Text file busy）時短暫再試、放了就跑；一直不放、或起不來的是別種錯，照常退回。
//! 另一組照一份步驟表真的走（資料檔、巡查、派工單、`foreman program` 都是真的，AI 是假的）：
//! 第二次不穩停下後 `job show` 與網頁資料看得到不穩清單；送回去修退回實作、AI 收到那句話；
//! 放行後不穩從頭數；斷線那種停下的重試不算放行。
//!
//! 邊界：只在暫存資料夾裡造的 repo 跑（不碰現有 repo、不動系統設定）；檢查腳本是這裡寫的 sh，照一份「第幾次跑做什麼」的表演。
//! 保護不到：真的 `cargo test`、`node --test` 怎麼寫回報（各專案自己的腳本）；測試程式改寫回報檔這種作弊（這一關不擋）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;
mod workspace_common;

use flow_common::{Answer, Flow, flow, full};
use foreman::checks_queue::{self, Free, HELD_ENV, LOCK_ENV};
use foreman::engine::program::BackgroundDone;
use foreman::engine::program::message::{
    FlakyBefore, OrderGithub, OrderPick, OrderScript, ProgramOrder, ProgramOutcome, read_finish,
    write_order,
};
use foreman::engine::program::run_checks::{self, BUSY_LIMIT, SCRIPT_CHANGED};
use foreman::engine::program::workspace::rerun_mark::{self, note_of};
use foreman::github::fake;
use foreman::store::{Actor, By, JobId, Project};
use foreman_core::check_report::MAY_LEAVE_ENV;
use foreman_core::decide::{Event, Status, Why};
use foreman_core::table::{FileError, Value};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use store_common::send;
use workspace_common::{Site, assert_passed, lines_of, sh_git, site, write_exec};

/// 假的檢查腳本：每跑一次把次數記在 `<d>/n`，照 `<d>/plan` 第 n 行做（沒有第 n 行就照最後一行）。
/// 一行是「結束碼|回報 JSON（NONE＝不寫回報）|跑之前多做的一句 sh（可空）」。順便把拿到的
/// `FOREMAN_CHECKS` 存成 `<d>/checks-<n>`、`FOREMAN_ONLY` 那個檔抄成 `<d>/only-<n>`、`FOREMAN_MAY_LEAVE` 存成 `<d>/may-<n>`。
fn script(d: &Path) -> String {
    format!(
        r#"#!/bin/sh
D='{}'
n=$(cat "$D/n" 2>/dev/null || echo 0); n=$((n+1)); echo "$n" > "$D/n"
printf '%s' "${{FOREMAN_CHECKS:-}}" > "$D/checks-$n"
printf '%s' "${{FOREMAN_MAY_LEAVE:-}}" > "$D/may-$n"
if [ -n "${{FOREMAN_ONLY:-}}" ]; then cp "$FOREMAN_ONLY" "$D/only-$n"; fi
line=$(sed -n "${{n}}p" "$D/plan")
[ -n "$line" ] || line=$(tail -n 1 "$D/plan")
code=$(printf '%s' "$line" | cut -d'|' -f1)
rep=$(printf '%s' "$line" | cut -d'|' -f2)
cmd=$(printf '%s' "$line" | cut -d'|' -f3)
echo "第 $n 次跑"
[ -z "$cmd" ] || eval "$cmd"
[ "$rep" = NONE ] || printf '%s\n' "$rep" > "$FOREMAN_REPORT"
exit "$code"
"#,
        d.display()
    )
}

/// 一份回報。
fn rep(total: u32, red: &[&str], skipped: &[&str]) -> String {
    serde_json::json!({"format": 1, "total": total, "red": red, "skipped": skipped}).to_string()
}

fn line(code: i32, report: &str) -> String {
    format!("{code}|{report}|")
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

/// 直接叫動作的場地：一件開好資料夾與分支的工作（編號 1），腳本的表演記在 `d`。
struct Rig {
    site: Site,
    d: PathBuf,
}

const JOB: JobId = 1;

fn rig(name: &str) -> Rig {
    let site = site(name);
    site.opened(JOB);
    let d = site.dir.join("plan");
    std::fs::create_dir_all(&d).unwrap();
    Rig { site, d }
}

impl Rig {
    /// 換一份表演（次數歸零）。
    fn plan(&self, lines: &[String]) {
        std::fs::write(self.d.join("plan"), lines.join("\n") + "\n").unwrap();
        let _ = std::fs::remove_file(self.d.join("n"));
    }

    fn order(&self, run: u64) -> ProgramOrder {
        let mut o = self.site.order(JOB, run, "run-checks");
        o.script = Some(OrderScript {
            path: "checks/run.sh".to_string(),
            text: script(&self.d),
        });
        let dir = self.site.dir.join(format!("runs/r{run}"));
        std::fs::create_dir_all(&dir).unwrap();
        o.dir = Some(dir);
        o
    }

    fn go(&self, order: &ProgramOrder) -> BackgroundDone {
        run_checks::run(order, &mut |_| Ok(())).unwrap()
    }

    fn file(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.d.join(name)).ok()
    }

    /// AI 那份改一個檔，取回成工作分支上的一個提交。
    fn change(&self, run: u64, path: &str, text: &str) {
        let at = self.site.ai(JOB).join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
        assert_passed(self.site.act(JOB, run, "collect-changes"));
    }

    fn head(&self) -> String {
        sh_git(&self.site.control(JOB), &["rev-parse", "HEAD"])
            .trim()
            .to_string()
    }
}

fn failed(d: &BackgroundDone) -> &str {
    match &d.outcome {
        ProgramOutcome::Failed { reason, .. } => reason,
        o => panic!("該退回給 AI：{o:?}"),
    }
}

fn stopped(d: &BackgroundDone) -> &str {
    match &d.outcome {
        ProgramOutcome::Broken { reason, .. } => reason,
        o => panic!("該停下等你：{o:?}"),
    }
}

#[test]
fn seven_cases_each_go_where_they_should() {
    let r = rig("seven");
    // 第一次紅、單獨重跑就過：過，記不穩；重跑只帶紅的那個名字。
    r.plan(&[line(1, &rep(3, &["a"], &[])), line(0, &rep(1, &[], &[]))]);
    let done = r.go(&r.order(10));
    assert!(
        matches!(done.outcome, ProgramOutcome::Passed { .. }),
        "{done:?}"
    );
    let facts = done.checks.clone().unwrap();
    assert_eq!(facts.flaky, names(&["a"]));
    assert_eq!((facts.outcome.as_str(), facts.full), ("passed", true));
    assert_eq!(facts.head, r.head(), "記下測的是控制程式那份現在這顆");
    assert_eq!(done.report.unwrap().total, 3);
    assert_eq!(r.file("only-2").as_deref(), Some("a\n"));
    assert!(facts.first_red.unwrap().contains("第 1 次跑"));

    // 兩次都紅：退回，原因列還紅的；重跑過的那個記不穩。
    r.plan(&[
        line(1, &rep(5, &["a", "b"], &[])),
        line(1, &rep(2, &["b"], &[])),
    ]);
    let done = r.go(&r.order(11));
    let why = failed(&done);
    assert!(
        why.starts_with("檢查沒過：1 個紅（單獨重跑還是紅）：b"),
        "{why}"
    );
    assert_eq!(done.report.clone().unwrap().red, names(&["b"]));
    assert_eq!(done.checks.clone().unwrap().flaky, names(&["a"]));

    // 同一個測試這件工作第二次不穩：停下，引上一次第一次紅的輸出。
    r.plan(&[line(1, &rep(3, &["a"], &[])), line(0, &rep(1, &[], &[]))]);
    let mut o = r.order(12);
    o.flaky_before = vec![FlakyBefore {
        name: "a".to_string(),
        first_red: "上次 a 逾時".to_string(),
    }];
    let done = r.go(&o);
    let why = stopped(&done);
    assert!(why.starts_with("a 這件工作第二次時好時壞"), "{why}");
    assert!(why.contains("上次 a 逾時"), "{why}");
    assert_eq!(done.checks.unwrap().outcome, "stopped");

    // 零個測試、全部跳過：停下（待決定第 2 題）。本來就是全套那輪，不再多跑一輪。
    r.plan(&[line(0, &rep(0, &[], &[]))]);
    assert_eq!(stopped(&r.go(&r.order(13))), "一個測試都沒跑到（共 0 個）");
    assert_eq!(
        r.file("n").as_deref(),
        Some("1\n"),
        "全套那輪沒測到東西又跑了一輪"
    );
    r.plan(&[line(0, &rep(2, &[], &["x", "y"]))]);
    assert_eq!(stopped(&r.go(&r.order(14))), "2 個全部跳過");
    assert_eq!(
        r.file("n").as_deref(),
        Some("1\n"),
        "全套那輪全部跳過又跑了一輪"
    );

    // 整支起不來（沒寫回報）：退回給 AI（待決定第 1 題），附最後幾行輸出，不交回報。
    r.plan(&["2|NONE|echo 編譯失敗".to_string()]);
    let done = r.go(&r.order(15));
    let why = failed(&done);
    assert!(
        why.contains("沒寫出看得懂的回報（結束碼 2）") && why.contains("編譯失敗"),
        "{why}"
    );
    assert!(done.report.is_none() && done.checks.is_none());
}

/// 測試程式改了盯著的檔（控制程式那份的 git 設定）：真的 `foreman program` 跑完停下、不帶檢查回報；沒改照原本；
/// 跑完之後才改的，下一次不停；被砍、沒寫結果的，下一次跑測試之前就停。
#[test]
fn checks_that_touch_watched_files_stop() {
    use foreman::engine::program::message::{ProgramFinish, RESULT_FILE, read_finish, write_order};
    use foreman::guard::prints::{Spot, Watch};
    let r = rig("watched");
    let control = r.site.control(JOB);
    let runs = r.site.dir.join("runs");
    let config = control.join(".git/config");
    let other = r.site.dir.join("other-tool");
    let go = |run: u64| -> ProgramFinish {
        let mut o = r.order(run);
        let spot = |path: &Path| Spot {
            path: path.to_path_buf(),
            committed_ok: false,
            settings: false,
        };
        o.watch = Some(Watch {
            spots: vec![spot(&config), spot(&other)],
            ..Watch::default()
        });
        let dir = foreman::worker::message::run_dir(&runs, JOB, run);
        write_order(&dir, &o).unwrap();
        let ran = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .arg("program")
            // 測試由工作裡的 AI 跑時環境有工作記號，留著它會拒絕。
            .env_remove("FOREMAN_JOB")
            .env_remove("FOREMAN_RUN")
            .arg(&dir)
            .status()
            .unwrap();
        assert!(ran.success());
        read_finish(&dir).unwrap().unwrap()
    };
    let touch = format!("git -C '{}' config a.b c", control.display());
    r.plan(&[line(0, &rep(3, &[], &[]))]);
    let f = go(20);
    assert!(matches!(f.outcome, ProgramOutcome::Passed { .. }), "{f:?}");
    assert!(f.compared && f.changed.is_none() && f.report.is_some());
    sh_git(&control, &["config", "x.y", "z"]);
    let f = go(21);
    assert!(matches!(f.outcome, ProgramOutcome::Passed { .. }), "{f:?}");

    r.plan(&[format!("{}{touch}", line(0, &rep(3, &[], &[])))]);
    let f = go(22);
    let ProgramOutcome::Broken { reason, .. } = &f.outcome else {
        panic!("該停下：{f:?}");
    };
    assert!(reason.contains(".git/config（內容變了）"), "{reason}");
    assert!(reason.contains("檢查結果先不算"), "{reason}");
    assert!(f.changed.is_some() && f.report.is_none() && f.checks.is_none());

    // 第 22 次的結果不見（學寫結果前被砍）：第 23 次不跑測試就停。
    std::fs::remove_file(runs.join(format!("j{JOB}-r22")).join(RESULT_FILE)).unwrap();
    let before = r.file("n");
    let f = go(23);
    assert!(matches!(f.outcome, ProgramOutcome::Broken { .. }), "{f:?}");
    assert_eq!(r.file("n"), before, "測試被跑了");

    // git 設定每次跑之前都先整理好，再試不等於接受：那句話要說對；檢查每次都改的話每次都停。
    let stops = |run: u64| match go(run).outcome {
        ProgramOutcome::Broken { reason, .. } => reason,
        other => panic!("該停下：{other:?}"),
    };
    let again = "會再檢查一次。控制程式那份的 git 設定每次檢查之前都會先整理好";
    let accept = "就是接受現在的樣子，之後不再報";
    for run in [24, 25] {
        let why = stops(run);
        assert!(why.contains(again) && !why.contains(accept), "{why}");
    }
    // 別的檔也變了：那個照舊按了就是接受，兩件都要講。
    let both = format!("{touch}; echo x > '{}'", other.display());
    r.plan(&[format!("{}{both}", line(0, &rep(3, &[], &[])))]);
    let why = stops(26);
    assert!(why.contains(again) && why.contains(accept), "{why}");
    let only = format!("echo y > '{}'", other.display());
    r.plan(&[format!("{}{only}", line(0, &rep(3, &[], &[])))]);
    let why = stops(27);
    assert!(!why.contains(again) && why.contains(accept), "{why}");
    // 裝 hooks 的那一項與姓名信箱留著（foreman 自己的 git 不跑 hooks、存提交不用這份的姓名）：第一次停，再試就過。
    for (run, set) in [
        (28, "core.hooksPath .husky"),
        (30, "user.name Test"),
        (32, "--unset user.email"),
    ] {
        // 拿掉的那一項第二次已經不在，git 會回錯：不影響檢查的結果。
        let set = format!("git -C '{}' config {set}; :", control.display());
        r.plan(&[format!("{}{set}", line(0, &rep(3, &[], &[])))]);
        stops(run);
        let f = go(run + 1);
        assert!(matches!(f.outcome, ProgramOutcome::Passed { .. }), "{f:?}");
    }
}

#[test]
fn pick_runs_only_the_picked_unless_it_tests_nothing_and_unlisted_paths_run_everything() {
    let r = rig("pick");
    let pick = |o: &mut ProgramOrder| {
        o.pick = vec![OrderPick {
            paths: vec!["web/".to_string()],
            run: vec!["web".to_string()],
        }];
    };
    r.change(3, "web/a.js", "改畫面\n");
    // 挑一部分那輪過了：交出去，不跑全套；存的是挑一部分那次（不算整套跑過）。
    r.plan(&[line(0, &rep(9, &[], &["s"])), line(0, &rep(214, &[], &[]))]);
    let mut o = r.order(9);
    pick(&mut o);
    let done = r.go(&o);
    assert!(
        matches!(done.outcome, ProgramOutcome::Passed { .. }),
        "{done:?}"
    );
    assert_eq!(r.file("checks-1").as_deref(), Some("web"));
    assert_eq!(r.file("n").as_deref(), Some("1\n"), "只跑一輪");
    assert_eq!(done.report.unwrap().total, 9);
    assert!(!done.checks.unwrap().full);

    // 挑一部分那輪共 0 個（那一類剛好沒測試）不停，接著跑全套；存的總數是全套那次。
    r.plan(&[line(0, &rep(0, &[], &[])), line(0, &rep(214, &[], &["s"]))]);
    let mut o = r.order(10);
    pick(&mut o);
    let done = r.go(&o);
    assert!(
        matches!(done.outcome, ProgramOutcome::Passed { .. }),
        "{done:?}"
    );
    assert_eq!(r.file("checks-1").as_deref(), Some("web"));
    assert_eq!(r.file("checks-2").as_deref(), Some(""), "第二輪是全套");
    assert_eq!(done.report.unwrap().total, 214);
    assert!(done.checks.unwrap().full);

    // 挑一部分那輪全部跳過：跟共 0 個一樣等於沒測，接著跑全套。
    r.plan(&[
        line(0, &rep(2, &[], &["a", "b"])),
        line(0, &rep(30, &[], &[])),
    ]);
    let mut o = r.order(13);
    pick(&mut o);
    let done = r.go(&o);
    assert!(
        matches!(done.outcome, ProgramOutcome::Passed { .. }),
        "{done:?}"
    );
    assert_eq!(r.file("n").as_deref(), Some("2\n"), "挑的那輪加全套共兩次");
    assert_eq!(r.file("checks-2").as_deref(), Some(""), "第二輪是全套");
    assert_eq!(done.report.unwrap().total, 30);
    assert!(done.checks.unwrap().full);

    // 挑一部分那輪就紅：不跑全套，直接退回。
    r.plan(&[line(1, &rep(2, &["w"], &[]))]);
    let mut o = r.order(11);
    pick(&mut o);
    let done = r.go(&o);
    failed(&done);
    assert!(!done.checks.unwrap().full);
    assert_eq!(
        r.file("n").as_deref(),
        Some("2\n"),
        "第一次紅、重跑還紅，共跑兩次"
    );

    // 改到沒列的路徑：一開始就全跑，只跑一輪。
    r.change(4, "src/lib.rs", "pub fn b() {}\n");
    r.plan(&[line(0, &rep(5, &[], &[]))]);
    let mut o = r.order(12);
    pick(&mut o);
    r.go(&o);
    assert_eq!(r.file("checks-1").as_deref(), Some(""));
    assert_eq!(r.file("n").as_deref(), Some("1\n"));
}

/// 腳本回報留給 GitHub 的關名：跑檢查那格記進結果（`CheckFacts.left`），回報也照抄；沒寫的記成什麼都沒留（`Some([])`），
/// 不是 `None`（那是合併那格的重跑與舊資料，`github_rerun.rs`）。第一次紅、單獨重跑才過的，名單照第一次那份。
/// 記錯成空的，等檢查與合併兩格就不核對（`github/left.rs`）。
#[test]
fn the_names_left_to_github_are_kept() {
    let r = rig("left");
    let with = |total: u32, red: &[&str], left: &[&str]| {
        serde_json::json!({"format": 1, "total": total, "red": red, "skipped": [], "left": left})
            .to_string()
    };
    r.plan(&[line(0, &with(3, &[], &["test", "rust (1)"]))]);
    let done = r.go(&r.order(10));
    assert!(
        matches!(done.outcome, ProgramOutcome::Passed { .. }),
        "{done:?}"
    );
    assert_eq!(
        done.checks.unwrap().left,
        Some(names(&["test", "rust (1)"]))
    );
    assert_eq!(done.report.unwrap().left, names(&["test", "rust (1)"]));

    r.plan(&[line(0, &rep(3, &[], &[]))]);
    assert_eq!(r.go(&r.order(11)).checks.unwrap().left, Some(Vec::new()));

    r.plan(&[
        line(1, &with(3, &["a"], &["test"])),
        line(0, &rep(1, &[], &[])),
    ]);
    let done = r.go(&r.order(12));
    assert!(
        matches!(done.outcome, ProgramOutcome::Passed { .. }),
        "{done:?}"
    );
    assert_eq!(done.checks.unwrap().left, Some(names(&["test"])));
}

/// 假 GitHub 對「專案是不是公開」照 `answer` 回（`None` 是沒寫、回 404）。
fn says_about_the_repo(state: &Path, repo: &str, answer: Option<serde_json::Value>) {
    fake::with_state(state, |s| {
        s.faults.api.clear();
        if let Some(a) = answer {
            s.faults.api.insert(format!("repos/{repo}"), vec![a]);
        }
    })
    .unwrap();
}

/// 派工單帶著 `github` 時問一次專案公不公開：公開才給開關，其他一律不給、寫得出原因。點名重跑那次不給：
/// 那次不照改動挑，給了會只查語法、被點名的紅測試沒跑卻回報沒有紅的。
#[test]
fn the_switch_is_given_only_for_a_public_repo() {
    let r = rig("may-leave");
    let state = r.site.dir.join("gh.json");
    let order = |run: u64| {
        let mut o = r.order(run);
        let github: OrderGithub =
            serde_json::from_value(serde_json::json!({"repo": "o/r", "fake": state})).unwrap();
        o.workspace.as_mut().unwrap().github = Some(github);
        o
    };
    let why = |o: &ProgramOrder| {
        std::fs::read_to_string(o.dir.as_ref().unwrap().join("may-leave.txt")).unwrap()
    };
    let cases = [
        (
            Some(serde_json::json!({"private": false})),
            "1",
            "給了：專案公開",
        ),
        (
            Some(serde_json::json!({"private": true})),
            "",
            "沒給：專案是私人的",
        ),
        (
            Some(serde_json::Value::Null),
            "",
            "沒給：問不到（結束碼 1：error connecting",
        ),
        (
            None,
            "",
            "沒給：問不到（結束碼 1：gh: Not Found (HTTP 404)）",
        ),
        (Some(serde_json::json!("<html>")), "", "沒給：回應看不懂"),
        (Some(serde_json::json!({})), "", "沒給：回應看不懂"),
    ];
    for (run, (answer, may, said)) in (10..).zip(cases) {
        says_about_the_repo(&state, "o/r", answer);
        r.plan(&[line(0, &rep(1, &[], &[]))]);
        let o = order(run);
        r.go(&o);
        assert_eq!(r.file("may-1").as_deref(), Some(may), "{said}");
        assert!(why(&o).starts_with(said), "{said}：{}", why(&o));
    }

    says_about_the_repo(&state, "o/r", Some(serde_json::json!({"private": false})));
    r.plan(&[line(1, &rep(3, &["a"], &[])), line(0, &rep(1, &[], &[]))]);
    r.go(&order(20));
    assert_eq!(r.file("may-1").as_deref(), Some("1"));
    assert_eq!(r.file("may-2").as_deref(), Some(""), "點名重跑不給");
}

/// 控制程式外面剛好設了開關：不給的那次腳本收不到。拿掉 `env_remove` 會紅。
#[test]
fn a_switch_set_outside_never_reaches_the_script() {
    let r = rig("may-outside");
    r.plan(&[line(0, &rep(1, &[], &[]))]);
    let order = r.order(10);
    let dir = order.dir.clone().unwrap();
    write_order(&dir, &order).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .arg("program")
        .arg(&dir)
        .env(MAY_LEAVE_ENV, "1")
        .output()
        .unwrap();
    let done = read_finish(&dir).unwrap();
    assert!(
        matches!(
            done.as_ref().map(|d| &d.outcome),
            Some(ProgramOutcome::Passed { .. })
        ),
        "{done:?} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(r.file("may-1").as_deref(), Some(""));
}

/// 腳本跑之前多做的一句：記下這時別人拿不拿得到鎖（`flock -n` 的結束碼）、拿到的兩個排隊變數（沒有寫 none）。
const QUEUE_SEEN: &str = "flock -n \"${FOREMAN_CHECKS_LOCK:-/nonexistent/x}\" true; echo $? > \"$D/flock-$n\"; \
printf '%s' \"${FOREMAN_CHECKS_HELD_BY-none}\" > \"$D/held-$n\"; printf '%s' \"${FOREMAN_CHECKS_LOCK-none}\" > \"$D/lock-$n\"";

/// 派工單帶了本機檢查的鎖檔：起腳本前握住，腳本跑的時候別人拿不到；告訴腳本誰握著、哪一把（它就不再排、不等自己）；
/// 跑完放開、狀態檔收掉。拿掉 `take_turn` 或 Runner 給變數那段就紅。
#[test]
fn the_script_runs_while_the_place_is_held() {
    let r = rig("queue-held");
    let lock = r.site.dir.join("checks.lock");
    r.plan(&[format!("0|{}|{QUEUE_SEEN}", rep(1, &[], &[]))]);
    let mut order = r.order(10);
    order.checks_lock = Some(lock.clone());
    let done = r.go(&order);
    assert!(
        matches!(done.outcome, ProgramOutcome::Passed { .. }),
        "{done:?}"
    );
    assert_eq!(
        r.file("flock-1").as_deref(),
        Some("1\n"),
        "腳本跑的時候位置沒握著"
    );
    assert_eq!(r.file("held-1"), Some(std::process::id().to_string()));
    assert_eq!(r.file("lock-1").as_deref(), lock.to_str());
    assert_eq!(checks_queue::try_free(&lock), Free::Free, "跑完沒放");
    assert!(
        !checks_queue::state_path(&lock).exists(),
        "跑完還留著狀態檔"
    );
}

/// 派工單沒帶鎖檔（開發版、換版前派的）：不握，外面剛好設了那兩個變數也漏不進腳本（不然腳本會以為有人握著、不排）。
#[test]
fn without_a_lock_in_the_order_the_script_gets_no_queue_vars() {
    let r = rig("queue-none");
    r.plan(&[format!("0|{}|{QUEUE_SEEN}", rep(1, &[], &[]))]);
    let order = r.order(10);
    assert_eq!(order.checks_lock, None);
    let dir = order.dir.clone().unwrap();
    write_order(&dir, &order).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .arg("program")
        .arg(&dir)
        .env(HELD_ENV, "1")
        .env(LOCK_ENV, r.site.dir.join("outside.lock"))
        .output()
        .unwrap();
    let done = read_finish(&dir).unwrap();
    assert!(
        matches!(
            done.as_ref().map(|d| &d.outcome),
            Some(ProgramOutcome::Passed { .. })
        ),
        "{done:?} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(r.file("held-1").as_deref(), Some("none"));
    assert_eq!(r.file("lock-1").as_deref(), Some("none"));
}

/// 上一層已經握著同一把（`flock -o 鎖 foreman program …`，只留上一層拿著）：不等自己，腳本照跑，告訴它握著的是上一層那支。
/// 往上找那段壞了的話會一直等上一層放，這裡等到 120 秒就收掉、紅。
#[test]
fn a_parent_holding_the_place_is_not_waited_for() {
    let r = rig("queue-parent");
    let lock = r.site.dir.join("checks.lock");
    r.plan(&[format!("0|{}|{QUEUE_SEEN}", rep(1, &[], &[]))]);
    let mut order = r.order(10);
    order.checks_lock = Some(lock.clone());
    let dir = order.dir.clone().unwrap();
    write_order(&dir, &order).unwrap();
    let mut child = Command::new("flock")
        .arg("-o")
        .arg(&lock)
        .arg(env!("CARGO_BIN_EXE_foreman"))
        .arg("program")
        .arg(&dir)
        .env_remove(HELD_ENV)
        .env_remove(LOCK_ENV)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let parent = child.id();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        // 秒數只防卡死：正常幾秒內跑完；等自己的話永遠不會結束。
        if started.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            panic!("上一層握著時 foreman program 一直在等：{:?}", r.file("n"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let done = read_finish(&dir).unwrap();
    assert!(
        matches!(
            done.as_ref().map(|d| &d.outcome),
            Some(ProgramOutcome::Passed { .. })
        ),
        "{done:?}"
    );
    assert_eq!(
        r.file("held-1"),
        Some(parent.to_string()),
        "握著的該是上一層那支"
    );
    assert_eq!(r.file("flock-1").as_deref(), Some("1\n"));
}

#[test]
fn a_rerun_counts_only_the_names_it_was_asked_about() {
    let r = rig("rerun");
    // b 在重跑的跳過裡＝沒重跑到，照樣當還紅；名單外多跑到的 x 不看；a 沒出現＝過了，記不穩。
    r.plan(&[
        line(1, &rep(3, &["a", "b"], &[])),
        line(1, &rep(3, &["x"], &["b"])),
    ]);
    let done = r.go(&r.order(10));
    assert!(failed(&done).contains("：b"), "{done:?}");
    assert_eq!(done.checks.unwrap().flaky, names(&["a"]));
    // 重跑的回報說一個都沒跑：全部當還紅，不變成不穩。
    r.plan(&[line(1, &rep(3, &["a"], &[])), line(0, &rep(0, &[], &[]))]);
    let done = r.go(&r.order(11));
    failed(&done);
    assert!(done.checks.unwrap().flaky.is_empty());
}

#[test]
fn moving_head_or_touching_tracked_files_during_the_tests_is_not_a_pass() {
    let r = rig("moved");
    let commit = "git -c user.name=t -c user.email=t@e commit -q --allow-empty -m 偷換";
    r.plan(&[format!("0|{}|{commit}", rep(1, &[], &[]))]);
    let why = failed(&r.go(&r.order(10))).to_string();
    assert!(why.contains("換了一顆提交"), "{why}");
    // 已追蹤的檔被改：分支已經自己換回來了，這一次照樣被抓到、上一次留下的不算進來。
    r.plan(&[format!("0|{}|echo 改了 >> README.md", rep(1, &[], &[]))]);
    let why = failed(&r.go(&r.order(11))).to_string();
    assert!(
        why.contains("改了已追蹤的檔") && why.contains("README.md"),
        "{why}"
    );
    r.plan(&[line(0, &rep(1, &[], &[]))]);
    let done = r.go(&r.order(12));
    assert!(
        matches!(done.outcome, ProgramOutcome::Passed { .. }),
        "上次留下的改動先還原：{done:?}"
    );
}

#[test]
fn a_registered_script_is_read_from_main_not_from_the_branch() {
    let r = rig("registered");
    let with_checks = |o: &mut ProgramOrder| {
        o.workspace.as_mut().unwrap().project.checks = Some("checks.sh".to_string());
    };
    // 主分支沒有登記的那支：停下。
    let mut o = r.order(10);
    with_checks(&mut o);
    assert!(stopped(&r.go(&o)).contains("登記的檢查腳本 checks.sh 在主分支"));
    // 主分支那支一律回紅；AI 在工作分支把它改成一律過：照樣跑主分支那版、退回，並說改了腳本。
    let user = &r.site.user;
    let red = format!(
        "#!/bin/sh\nprintf '%s\\n' '{}' > \"$FOREMAN_REPORT\"\nexit 1\n",
        rep(2, &["t"], &[])
    );
    write_exec(&user.join("checks.sh"), &red);
    sh_git(user, &["add", "checks.sh"]);
    sh_git(user, &["commit", "-q", "-m", "加檢查腳本"]);
    sh_git(user, &["push", "-q", "origin", "main"]);
    let green = format!(
        "#!/bin/sh\nprintf '%s\\n' '{}' > \"$FOREMAN_REPORT\"\n",
        rep(1, &[], &[])
    );
    r.change(3, "checks.sh", &green);
    let mut o = r.order(11);
    with_checks(&mut o);
    let done = r.go(&o);
    let why = failed(&done);
    assert!(
        why.contains("：t") && why.ends_with(SCRIPT_CHANGED),
        "{why}"
    );
    assert!(done.checks.unwrap().script_changed);
    // 登記成 `./checks.sh`（登記時收這種寫法）：一樣讀主分支那支、一樣看得出改了腳本。
    let mut o = r.order(12);
    o.workspace.as_mut().unwrap().project.checks = Some("./checks.sh".to_string());
    let done = r.go(&o);
    assert!(failed(&done).ends_with(SCRIPT_CHANGED));
    assert!(done.checks.unwrap().script_changed);
}

/// 比對的兩個起點現在在哪（`main`、工作分支開始的那一顆），與是不是自己記著值（沒被換成指到別的 ref）。
fn marks(control: &Path) -> Vec<(String, bool)> {
    [MAIN, BASE]
        .iter()
        .map(|name| {
            let say = |args: &[&str]| {
                let o = Command::new("git").args(args).current_dir(control).output();
                let o = o.unwrap();
                (o.status.success(), String::from_utf8(o.stdout).unwrap())
            };
            let at = say(&["rev-parse", "-q", "--verify", name]).1;
            (at.trim().to_string(), !say(&["symbolic-ref", "-q", name]).0)
        })
        .collect()
}

const MAIN: &str = "refs/remotes/origin/main";
const BASE: &str = "refs/foreman/base";

/// 測試動過比對的起點：跑完兩個都換回原本的值，那一格第一次就照測試的結果走，不會停在 git 的錯。紅的那次也一樣。
#[test]
fn tests_that_move_the_marks_leave_them_where_they_were() {
    let del = |name: &str| format!("git update-ref --no-deref -d {name}");
    let below = |name: &str| format!("{}; git update-ref {name}/x HEAD", del(name));
    let ways = [
        (
            "moved",
            format!("git update-ref {MAIN} HEAD; git update-ref {BASE} HEAD"),
        ),
        ("deleted", format!("{}; {}", del(MAIN), del(BASE))),
        (
            "to-another-ref",
            format!(
                "W=$(git symbolic-ref HEAD); git symbolic-ref {MAIN} $W; git symbolic-ref {BASE} $W"
            ),
        ),
        ("main-below", below(MAIN)),
        ("base-below", below(BASE)),
        ("main-lock", format!("touch .git/{MAIN}.lock")),
        ("base-lock", format!("touch .git/{BASE}.lock")),
        // 剛跑完、同一支 foreman：只可能是測試動的，照樣還原，不停下來問。
        (
            "ai-head",
            format!("git update-ref refs/foreman/ai-head {MAIN}"),
        ),
    ];
    for (name, change) in ways {
        let r = rig(&format!("marks-{name}"));
        r.site.on_main("more", &[("m.txt", Some(b"m\n"))]);
        r.change(10, "a.txt", "x\n");
        let c = r.site.control(JOB);
        sh_git(
            &c,
            &[
                "fetch",
                "-q",
                "origin",
                "+refs/heads/main:refs/remotes/origin/main",
            ],
        );
        let (was, head) = (marks(&c), r.head());
        assert_ne!(was[0], was[1], "主分支要比起點新，兩個才分得出來");
        r.plan(&[format!("{}{change}", line(0, &rep(3, &[], &[])))]);
        let done = run_checks::run(&r.order(20), &mut |_| Ok(()));
        assert!(
            matches!(&done, Ok(d) if matches!(d.outcome, ProgramOutcome::Passed { .. })),
            "{name}：{done:?}"
        );
        assert_eq!(marks(&c), was, "{name}");
        r.plan(&[format!("{}{change}", line(1, &rep(3, &["a"], &[])))]);
        let done = run_checks::run(&r.order(21), &mut |_| Ok(()));
        let done = done.unwrap_or_else(|e| panic!("{name}：{e}"));
        assert!(failed(&done).contains("：a"), "{name}：{done:?}");
        assert_eq!(marks(&c), was, "{name} 紅的那次");
        assert_eq!(r.head(), head, "{name}：工作分支被動到");
    }
}

/// 上一次的測試把那份切到主分支、又刪了起點：不照主分支重記，那樣這件的提交會變成看不到。
#[test]
fn a_copy_left_on_main_does_not_get_a_new_starting_point() {
    let r = rig("mark-on-main");
    r.site.on_main("more", &[("m.txt", Some(b"m\n"))]);
    r.change(10, "a.txt", "x\n");
    let c = r.site.control(JOB);
    sh_git(&c, &["fetch", "-q", "origin"]);
    sh_git(&c, &["checkout", "-q", "-B", "main", MAIN]);
    sh_git(&c, &["update-ref", "-d", BASE]);
    r.plan(&[line(0, &rep(3, &[], &[]))]);
    let _ = run_checks::run(&r.order(20), &mut |_| Ok(()));
    assert_eq!(marks(&c)[1].0, "", "起點照主分支重記了");
}

/// 跑的是主分支上那版檢查腳本，說得出這次改過它：多了同名的標籤、上一次留下動過的主分支記號，都一樣。
#[test]
fn a_moved_main_mark_does_not_swap_the_check_script() {
    let counts = |n: u32| {
        let report = rep(n, &[], &[]);
        format!("#!/bin/sh\nprintf '%s\\n' '{report}' > \"$FOREMAN_REPORT\"\n")
    };
    let r = rig("mark-script");
    let path = "scripts/c.sh";
    r.site.on_main("s", &[(path, Some(counts(1).as_bytes()))]);
    r.change(10, path, &counts(99));
    let c = r.site.control(JOB);
    let ways: [(&str, &[&str]); 3] = [
        ("none", &["status"]),
        ("tag", &["update-ref", "refs/tags/origin/main", "HEAD"]),
        ("moved", &["update-ref", MAIN, "HEAD"]),
    ];
    for (i, (name, change)) in ways.into_iter().enumerate() {
        sh_git(&c, change);
        let mut o = r.order(20 + i as u64);
        o.workspace.as_mut().unwrap().project.checks = Some(path.to_string());
        let done = r.go(&o);
        assert_eq!(done.report.unwrap().total, 1, "{name}：跑到工作分支那版");
        assert!(done.checks.unwrap().script_changed, "{name}");
    }
}

/// 測試動過「別人的提交審過沒、有沒有被拿掉」那兩個記號：跑完也換回原本的值，沒審過的不會變成審過。
#[test]
fn tests_that_move_the_marks_of_other_peoples_commits_leave_them_too() {
    let names = ["refs/foreman/collected", "refs/foreman/taken"];
    let r = rig("marks-others");
    r.change(10, "a.txt", "x\n");
    let c = r.site.control(JOB);
    let at = |name: &str| sh_git(&c, &["for-each-ref", "--format=%(objectname)", name]);
    let was = sh_git(&c, &["rev-parse", MAIN]);
    for (run, how) in [(20, "update-ref NAME HEAD"), (21, "update-ref -d NAME")] {
        for name in names {
            sh_git(&c, &["update-ref", name, MAIN]);
        }
        let change = names.map(|n| format!("git {}", how.replace("NAME", n)));
        let change = change.join("; ");
        r.plan(&[format!("{}{change}", line(0, &rep(3, &[], &[])))]);
        run_checks::run(&r.order(run), &mut |_| Ok(())).unwrap();
        assert_eq!(names.map(at), [was.clone(), was.clone()], "{how}");
    }
}

/// 跑之前沒有的記號，測試做出來也留不下：不然推分支會誤停、等檢查會退錯地方。上一次被砍留下的 `handing` 也收掉。
/// 做成指到別的 ref 的，收掉時不動到那個 ref。
#[test]
fn marks_that_were_not_there_before_are_not_left_by_the_tests() {
    let names = ["collected", "taken", "handing", "merging", "squash-from"]
        .map(|n| format!("refs/foreman/{n}"));
    let r = rig("marks-made");
    r.change(10, "a.txt", "x\n");
    let c = r.site.control(JOB);
    sh_git(&c, &["branch", "keep"]);
    let left = || {
        let list = sh_git(&c, &["for-each-ref", "--format=%(refname)"]);
        let ours = |l: &&str| names.iter().any(|n| l.starts_with(n.as_str()));
        list.lines()
            .filter(ours)
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let none: Vec<String> = Vec::new();
    for (i, how) in [
        "update-ref NAME HEAD",
        "update-ref NAME/x HEAD",
        "symbolic-ref NAME refs/heads/keep",
    ]
    .into_iter()
    .enumerate()
    {
        let change = names
            .clone()
            .map(|n| format!("git {}", how.replace("NAME", &n)));
        r.plan(&[format!(
            "{}{}",
            line(0, &rep(3, &[], &[])),
            change.join("; ")
        )]);
        let done = r.go(&r.order(20 + i as u64));
        assert!(
            matches!(done.outcome, ProgramOutcome::Passed { .. }),
            "{how}"
        );
        assert_eq!(left(), none, "{how}");
        sh_git(&c, &["rev-parse", "--verify", "refs/heads/keep"]);
    }
    sh_git(&c, &["update-ref", &names[2], "HEAD"]);
    r.plan(&[line(0, &rep(3, &[], &[]))]);
    r.go(&r.order(30));
    assert_eq!(left(), none, "上一次留下的");
}

/// 給 git 的規則檔放在 `TMPDIR` 指的地方（整支程式共用，所以另外起一支）：開不了就停下，不會當成沒有規則、少算行數；
/// 寫成相對路徑也算得對；用完不留東西。
#[test]
fn the_rules_for_git_work_wherever_tmpdir_points() {
    use foreman::engine::program::message::{read_finish, write_order};
    let r = rig("tmpdir");
    let from = r.site.dir.join("cwd");
    let full = from.join("full");
    for d in ["rel", "full"] {
        std::fs::create_dir_all(from.join(d)).unwrap();
    }
    // 夾了 NUL 的程式檔：沒有規則的話 git 當它是二進位，算成 100 行。
    let body: String = (0..160).map(|i| format!("// \0 {i}\n")).collect();
    std::fs::write(r.site.ai(JOB).join("n.rs"), body).unwrap();
    let ways = [
        ("/no/such/dir", None),
        ("rel", Some(160)),
        (full.to_str().unwrap(), Some(160)),
    ];
    for (i, (tmp, want)) in ways.into_iter().enumerate() {
        let run = 40 + i as u64;
        let dir = foreman::worker::message::run_dir(&r.site.dir.join("runs"), JOB, run);
        let mut o = r.site.order(JOB, run, "collect-changes");
        o.dir = Some(dir.clone());
        write_order(&dir, &o).unwrap();
        let ran = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .arg("program")
            .env_remove("FOREMAN_JOB")
            .env_remove("FOREMAN_RUN")
            .env("TMPDIR", tmp)
            .current_dir(&from)
            .arg(&dir)
            .status()
            .unwrap();
        assert!(ran.success(), "{tmp}");
        let got = read_finish(&dir).unwrap().unwrap().outcome;
        match (&got, want) {
            (ProgramOutcome::Broken { reason, .. }, None) => {
                assert!(reason.contains("暫存資料夾"), "{reason}");
            }
            (_, want) => assert_eq!(Some(lines_of(&got)), want, "{tmp}"),
        }
    }
    for d in ["rel", "full"] {
        let left: Vec<_> = std::fs::read_dir(from.join(d))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(left.is_empty(), "{d} 留下 {left:?}");
    }
}

/// 分支、全部記號、切在哪、已追蹤的檔跟那一版差在哪。
fn whole(c: &Path) -> String {
    let refs = sh_git(
        c,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname) %(symref)",
        ],
    );
    let at = std::fs::read_to_string(c.join(".git/HEAD")).unwrap();
    let files = sh_git(c, &["status", "--porcelain", "--untracked-files=no"]);
    format!("{refs}{at}{files}")
}

/// `whole` 裡另存的分支拿掉：回剩下的，與另存的那幾行。
fn without_kept(all: &str) -> (String, Vec<String>) {
    let (kept, rest): (Vec<&str>, Vec<&str>) =
        (all.lines()).partition(|l| l.starts_with("refs/heads/kept-"));
    (
        rest.join("\n"),
        kept.iter().map(ToString::to_string).collect(),
    )
}

/// 檢查被砍之後，使用者在控制程式那份存的提交：照樣還原、接著跑，那個提交另存成分支，也寫下存在哪、怎麼抓回去。
/// 沒有要換掉的提交就不多存、不多說。還原到一半做不下去的，紀錄留著，下一次還原得完，不講兩次；另存好、還沒寫下來就被砍的，下一次補講。
#[test]
fn a_commit_made_after_a_kill_is_kept_and_said() {
    let r = rig("kept-own");
    r.change(10, "a.txt", "x\n");
    let c = r.site.control(JOB);
    let all = whole(&c);
    r.plan(&[line(0, &rep(3, &[], &[]))]);
    rerun_mark::write(&c, Some("main")).unwrap();
    sh_git(&c, &["checkout", "-q", "main"]);
    let done = r.go(&r.order(20));
    assert!(matches!(done.outcome, ProgramOutcome::Passed { .. }));
    assert_eq!((whole(&c), rerun_mark::told(&c)), (all.clone(), None));

    let hows = ["on-branch", "detached", "stopped-halfway", "not-said-yet"];
    for (i, how) in hows.iter().enumerate() {
        rerun_mark::write(&c, Some("main")).unwrap();
        if *how == "detached" {
            sh_git(&c, &["checkout", "-q", "--detach"]);
        }
        let file = format!("mine-{i}.txt");
        std::fs::write(c.join(&file), "我自己修的\n").unwrap();
        sh_git(&c, &["add", &file]);
        sh_git(&c, &["commit", "-q", "-m", "我自己修的"]);
        let mine = r.head().trim().to_string();
        if *how == "stopped-halfway" {
            // 分支寫回去了、換檔時 git 做不下去：下一次已經看不出換掉過什麼。
            std::fs::write(c.join(".git/index"), "亂字").unwrap();
            assert!(rerun_mark::undo(&c).is_err(), "{how}");
            assert_ne!(r.head().trim(), mine, "{how}");
            std::fs::remove_file(c.join(".git/index")).unwrap();
            assert!(rerun_mark::has_note(&c), "{how}：紀錄先刪了");
        }
        if *how == "not-said-yet" {
            sh_git(&c, &["branch", &format!("kept-{}", &mine[..7])]);
        }
        let done = r.go(&r.order(21 + i as u64));
        assert!(
            matches!(done.outcome, ProgramOutcome::Passed { .. }),
            "{how}：{done:?}"
        );
        let (rest, kept) = without_kept(&whole(&c));
        assert_eq!(rest, without_kept(&all).0, "{how}");
        assert_eq!(kept.len(), i + 1, "{how}：{kept:?}");
        let name = format!("kept-{}", &mine[..7]);
        assert_eq!(sh_git(&c, &["rev-parse", &name]).trim(), mine, "{how}");
        let said = rerun_mark::told(&c).unwrap();
        assert!(said.contains(&name), "{how}：{said}");
        let paste = said.lines().last().unwrap().split_once("：git ").unwrap().1;
        let paste = format!("cd '{}' && git {paste}", r.site.user.display());
        let did = Command::new("bash").args(["-c", &paste]).status().unwrap();
        assert!(did.success(), "{how}：{paste}");
        assert_eq!(sh_git(&r.site.user, &["rev-parse", &name]).trim(), mine);
    }
    let said = rerun_mark::told(&c).unwrap();
    assert_eq!(said.lines().count(), hows.len(), "{said}");
    // 寫下來了、還沒開始還原就被砍：從頭來，同一個不再寫一次。
    let last = said.lines().last().unwrap().split_once(" kept-").unwrap().1;
    let last = format!("kept-{}", &last[..7]);
    rerun_mark::write(&c, Some("main")).unwrap();
    sh_git(&c, &["reset", "-q", "--hard", &last]);
    assert_eq!(rerun_mark::undo(&c).unwrap(), None);
    assert_eq!(rerun_mark::told(&c).unwrap(), said);

    // 工作分支上存了一個、切走之後又存了一個：兩個都留。短的名字被占走的用整個編號。
    rerun_mark::write(&c, Some("main")).unwrap();
    let commit = |m: &str| {
        sh_git(&c, &["commit", "-q", "--allow-empty", "-m", m]);
        r.head().trim().to_string()
    };
    let on_branch = commit("分支上的");
    sh_git(&c, &["checkout", "-q", "--detach", "HEAD~1"]);
    let away = commit("切走之後的");
    let taken = format!("kept-{}", &away[..7]);
    sh_git(&c, &["branch", &taken, "main"]);
    assert_eq!(rerun_mark::undo(&c).unwrap(), None);
    let at = |name: &str| sh_git(&c, &["rev-parse", name]).trim().to_string();
    assert_eq!(at(&format!("kept-{}", &on_branch[..7])), on_branch);
    assert_eq!(at(&format!("kept-{away}")), away);
    assert_eq!(at(&taken), at("main"));
}

/// 還原後指不到那個提交的都不算還有人指著，照樣另存、照樣講：只剩 stash、跟著工作分支走的捷徑、會被寫回的主分支記號、
/// 占住工作分支名字而會被刪掉的。之後還在的分支與標籤指得到的不多存。舊格式的紀錄也一樣。
#[test]
fn a_commit_is_kept_unless_something_that_stays_holds_it() {
    let r = rig("kept-holds");
    r.change(10, "a.txt", "x\n");
    let c = r.site.control(JOB);
    let (work, old) = (
        sh_git(&c, &["symbolic-ref", "HEAD"]).trim().to_string(),
        r.head().trim().to_string(),
    );
    for (name, keeps) in [
        ("stash", true),
        ("link", true),
        ("main", true),
        ("under", true),
        ("above", true),
        ("old-format", true),
        ("branch", false),
        ("tag", false),
    ] {
        rerun_mark::write(&c, Some("main")).unwrap();
        sh_git(&c, &["commit", "-q", "--allow-empty", "-m", name]);
        let mine = r.head().trim().to_string();
        let set = |to: &str| sh_git(&c, &["update-ref", to, &mine]);
        match name {
            "stash" => {
                std::fs::write(c.join("a.txt"), "沒存完\n").unwrap();
                sh_git(&c, &["stash", "-q"])
            }
            "link" => sh_git(&c, &["symbolic-ref", "refs/heads/alias", &work]),
            "main" => set(MAIN),
            "under" | "above" => {
                sh_git(&c, &["checkout", "-q", "--detach"]);
                sh_git(&c, &["update-ref", "-d", &work]);
                match name {
                    "under" => set(&format!("{work}/x")),
                    _ => set("refs/heads/foreman"),
                }
            }
            "old-format" => {
                std::fs::remove_file(note_of(&c)).unwrap();
                let short = work.trim_start_matches("refs/heads/");
                let ai = sh_git(&c, &["rev-parse", "refs/foreman/ai-head"]);
                let text = format!("{short}\n{old}\n{ai}");
                std::fs::write(c.join(".git").join(rerun_mark::RERUN_FILE), text).unwrap();
                String::new()
            }
            _ => sh_git(&c, &[name, "mine-stays"]),
        };
        assert_eq!(rerun_mark::undo(&c).unwrap(), None, "{name}");
        assert_eq!(r.head().trim(), old, "{name}");
        let kept = format!("kept-{}", &mine[..7]);
        let told = rerun_mark::told(&c).unwrap_or_default();
        assert_eq!(told.contains(&kept), keeps, "{name}：{told}");
        let list = sh_git(&c, &["branch", "--list", "--format=%(objectname)", &kept]);
        assert_eq!(list.trim() == mine, keeps, "{name}");
        // 下一種要重新看有沒有人指著。
        if name == "link" {
            sh_git(&c, &["symbolic-ref", "-d", "refs/heads/alias"]);
        }
        if name == "branch" {
            sh_git(&c, &["branch", "-D", "mine-stays"]);
        }
    }
}

/// 測試多存一個提交、腳本又沒寫回報：結果只說沒寫回報，那個提交照樣要提醒。
#[test]
fn a_commit_made_by_checks_that_gave_no_report_is_said_too() {
    let r = rig("kept-no-report");
    r.change(10, "a.txt", "x\n");
    r.plan(&[
        "3|NONE|git -c user.name=t -c user.email=t@e commit -q --allow-empty -m t".to_string(),
    ]);
    let done = r.go(&r.order(20));
    assert!(failed(&done).contains("沒寫回報"), "{done:?}");
    let told = rerun_mark::told(&r.site.control(JOB)).unwrap();
    assert!(told.contains("kept-"), "{told}");
}

/// 檢查被砍、換回不認得紀錄的舊版又做完一輪，再換上新版：不照舊紀錄把新的那輪換掉，停下、什麼都沒動、沒跑測試。
/// 兩行指令各貼一次都走得下去：照新的走測的是新的；回到檢查之前，新的那輪另存成分支。
#[test]
fn a_note_older_than_the_last_round_stops_and_lets_you_choose() {
    for back in [false, true] {
        let r = rig(&format!("stale-{back}"));
        r.change(10, "a.txt", "x\n");
        let c = r.site.control(JOB);
        let old = r.head();
        rerun_mark::write(&c, Some("main")).unwrap();
        let aside = r.site.dir.join("aside");
        std::fs::rename(note_of(&c), &aside).unwrap();
        r.change(11, "a.txt", "y\n");
        std::fs::rename(&aside, note_of(&c)).unwrap();
        let (new, all) = (r.head(), whole(&c));
        r.plan(&[line(0, &rep(3, &[], &[]))]);
        for run in [20, 21] {
            let done = r.go(&r.order(run));
            let why = stopped(&done);
            assert!(why.contains("分不出是之後又做完一輪"), "{why}");
            assert_eq!((whole(&c), r.file("n")), (all.clone(), None));
            assert!(note_of(&c).exists() && rerun_mark::told(&c).is_none());
        }
        let done = r.go(&r.order(22));
        let paste = stopped(&done)
            .lines()
            .find(|l| l.starts_with(if back { "git -C " } else { "rm -f " }))
            .unwrap();
        let did = Command::new("bash").args(["-c", paste]).status().unwrap();
        assert!(did.success(), "{paste}");
        let done = r.go(&r.order(23));
        assert!(
            matches!(done.outcome, ProgramOutcome::Passed { .. }),
            "{done:?}"
        );
        let want = if back { &old } else { &new };
        assert_eq!(done.checks.unwrap().head, want.trim());
        assert_eq!(&r.head(), want);
        assert_eq!(rerun_mark::told(&c).is_some(), back);
        if back {
            let name = format!("kept-{}", &new.trim()[..7]);
            assert_eq!(sh_git(&c, &["rev-parse", &name]).trim(), new.trim());
        }
    }
}

/// 測試動了起點、分支或別的記號，那一格又被強制停掉，來不及放回去：再跑一次就回到原本的樣子。
#[test]
fn a_mark_moved_before_a_kill_is_put_right_by_the_next_run() {
    use foreman::engine::program::message::write_order;
    let del = format!("git update-ref -d {BASE}");
    let below = format!("{del}; git update-ref {BASE}/x HEAD");
    // 別人推的那顆：不在這件的歷史裡。
    let theirs = format!(
        "git config user.name t; git config user.email t@e; X=$(git commit-tree {MAIN}^{{tree}} -p {MAIN} -m 別人的)"
    );
    let work = "W=$(git symbolic-ref HEAD)";
    let each = "for r in $(git for-each-ref --format='%(refname)' refs/foreman/)";
    for (name, change) in [
        ("moved", format!("git update-ref {BASE} HEAD")),
        ("deleted", del.clone()),
        ("below", below.clone()),
        ("below-packed", format!("{below}; git pack-refs --all")),
        (
            "below-to-nothing",
            format!("{del}; git symbolic-ref {BASE}/x refs/nope/x"),
        ),
        ("newer-main", format!("git update-ref {BASE} {MAIN}")),
        ("older-main", format!("git update-ref {BASE} {BASE}~1")),
        ("branch", format!("{theirs}; git reset -q --hard $X")),
        (
            "branch-and-other-marks",
            format!(
                "{theirs}; git reset -q --hard $X; {each}; do case $r in */ai-head) ;; *) git update-ref $r $X;; esac; done"
            ),
        ),
        (
            "extra-packed",
            "for n in taken merging squash-from; do git update-ref refs/foreman/$n HEAD; done; git pack-refs --all"
                .to_string(),
        ),
        // foreman 不會把它做成指到別的 ref：照樣還原，不當成又做完一輪。
        (
            "ai-head-link",
            format!("git symbolic-ref refs/foreman/ai-head {MAIN}"),
        ),
        ("away", "git checkout -q -B main HEAD~1".to_string()),
        ("branch-gone", format!("{work}; git update-ref -d $W")),
        (
            "all-gone",
            format!(
                "{work}; {each}; do git update-ref -d $r; done; git checkout -q --detach {MAIN}; git update-ref -d $W"
            ),
        ),
        (
            "nonsense",
            format!("{work}; {each} $W; do echo 亂字 > .git/$r; done"),
        ),
        (
            "branch-below",
            format!(
                "{work}; git checkout -q --detach; git update-ref -d $W; git update-ref $W/x HEAD"
            ),
        ),
        (
            "branch-above",
            format!(
                "{work}; git checkout -q --detach; git update-ref -d $W; git update-ref refs/heads/foreman HEAD; git pack-refs --all"
            ),
        ),
        (
            "branch-link",
            format!("{work}; git symbolic-ref $W refs/heads/main"),
        ),
        // 指到的那個現在剛好同一版：不換回來的話，之後存的提交會寫進那個記號。
        (
            "branch-link-same",
            format!("{work}; git symbolic-ref $W refs/foreman/ai-head"),
        ),
        (
            "folder-link",
            "mv .git/refs/foreman .git/elsewhere; ln -s ../elsewhere .git/refs/foreman".to_string(),
        ),
        // 值沒變，只是檔換成捷徑。
        (
            "file-links",
            format!(
                "{work}; n=0; {each} $W; do n=$((n+1)); mv .git/$r \"$D/ref$n\"; ln -s \"$D/ref$n\" .git/$r; done"
            ),
        ),
        (
            "away-with-a-new-file",
            "git checkout -q -B main HEAD~1; echo x > left.txt".to_string(),
        ),
        (
            "extra",
            "git update-ref refs/foreman/handing HEAD; echo 亂字 > .git/refs/foreman/merging"
                .to_string(),
        ),
    ] {
        let site = site(&format!("mark-kill-{name}"));
        site.on_main("early", &[("early.txt", Some(b"e\n"))]);
        site.opened(JOB);
        let d = site.dir.join("plan");
        std::fs::create_dir_all(&d).unwrap();
        let r = Rig { site, d };
        r.site.on_main("later", &[("later.txt", Some(b"l\n"))]);
        r.change(10, "a.txt", "x\n");
        let c = r.site.control(JOB);
        let was = marks(&c);
        assert_ne!(was[0], was[1], "主分支要比起點新");
        let all = whole(&c);
        r.plan(&[format!("0|NONE|{change}; echo $$ > \"$D/pid\"; sleep 60")]);
        let dir = foreman::worker::message::run_dir(&r.site.dir.join("runs"), JOB, 20);
        let mut o = r.order(20);
        o.dir = Some(dir.clone());
        write_order(&dir, &o).unwrap();
        let mut running = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .arg("program")
            .env_remove("FOREMAN_JOB")
            .env_remove("FOREMAN_RUN")
            .arg(&dir)
            .spawn()
            .unwrap();
        let began = Instant::now();
        let pid = loop {
            match r.file("pid") {
                Some(p) if p.ends_with('\n') => break p.trim().to_string(),
                _ => assert!(began.elapsed() < Duration::from_secs(30), "{name}：沒跑到"),
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        running.kill().unwrap();
        running.wait().unwrap();
        // 腳本自己一個程序群組，foreman 被強制停掉時它還在。
        let kill = ["-9", "--", &format!("-{pid}")];
        assert!(Command::new("kill").args(kill).status().unwrap().success());
        let touched = Command::new("git")
            .args([
                "for-each-ref",
                "--format=%(refname) %(objectname) %(symref)",
            ])
            .current_dir(&c)
            .output()
            .unwrap();
        let link = [".git/refs/foreman", ".git/refs/foreman/base"]
            .iter()
            .any(|p| std::fs::read_link(c.join(p)).is_ok());
        let at = std::fs::read_to_string(c.join(".git/HEAD")).unwrap();
        let touched = String::from_utf8(touched.stdout).unwrap() + &at;
        assert!(link || touched != all, "{name}：這支要真的動到");
        r.plan(&[line(0, &rep(3, &[], &[]))]);
        let done = r.go(&r.order(21));
        assert!(
            matches!(done.outcome, ProgramOutcome::Passed { .. }),
            "{name}：{done:?}"
        );
        assert_eq!(marks(&c), was, "{name}");
        // 別人那顆沒有人指著：另存一條，其餘一樣。
        let (rest, kept) = without_kept(&whole(&c));
        assert_eq!(rest, without_kept(&all).0, "{name}");
        assert_eq!(kept.len(), usize::from(change.contains("$X")), "{name}");
        assert_eq!(rerun_mark::told(&c).is_some(), !kept.is_empty(), "{name}");
        assert!(!note_of(&c).exists(), "{name}");
        assert!(!c.join("left.txt").exists(), "{name}");
    }
}

/// 照紀錄還原時只動該動的：分支沒被動過，改掉的檔一樣換回來；AI 格子自己記的 `entry/` 不記、不還原、也不刪；
/// 紀錄裡有不是 foreman 的名字就當成讀不懂，不照它改使用者的分支。剛跑完就還原不了的，停下那句也寫怎麼往下走。
#[test]
fn putting_back_touches_only_what_it_should() {
    let r = rig("only-own");
    r.change(10, "a.txt", "x\n");
    let c = r.site.control(JOB);
    let at = |name: &str| sh_git(&c, &["rev-parse", name]);
    let (old, new) = ("refs/foreman/entry/a-1", "refs/foreman/entry/b-1");
    sh_git(&c, &["update-ref", old, MAIN]);
    rerun_mark::write(&c, Some("main")).unwrap();
    std::fs::write(c.join("a.txt"), "測試改的\n").unwrap();
    sh_git(&c, &["update-ref", old, "HEAD"]);
    sh_git(&c, &["update-ref", new, "HEAD"]);
    assert_eq!(rerun_mark::undo(&c).unwrap(), None);
    assert_eq!((at(old), at(new)), (at("HEAD"), at("HEAD")));
    assert_eq!(sh_git(&c, &["status", "--porcelain"]), "");

    let main = at("refs/heads/main");
    rerun_mark::write(&c, Some("main")).unwrap();
    let text = std::fs::read_to_string(note_of(&c)).unwrap();
    let text = text.replace("refs/foreman/ai-head", "refs/heads/main");
    std::fs::write(note_of(&c), text).unwrap();
    let why = rerun_mark::undo(&c).unwrap().unwrap();
    assert!(why.contains("讀不懂"), "{why}");
    assert_eq!(at("refs/heads/main"), main);
    let why = rerun_mark::put_back(&c).unwrap_err();
    assert!(why.contains("按〔放棄〕另開一件"), "{why}");
}

/// 紀錄在、卻還原不了：停下、紀錄留著，不跑測試。沒有紀錄、分支跟上次取回的對不上的也停下；
/// 認得出是這件自己的才附指令，照貼就走得下去、原本那一版還在。
#[test]
fn what_cannot_be_put_back_stops_before_the_tests_run() {
    for name in ["gone", "unreadable"] {
        let r = rig(&format!("cannot-{name}"));
        r.change(10, "a.txt", "x\n");
        let c = r.site.control(JOB);
        rerun_mark::write(&c, Some("main")).unwrap();
        if name == "gone" {
            // 連同記號一起移走，再把沒人指到的清掉。
            let marks = sh_git(
                &c,
                &["for-each-ref", "--format=%(refname)", "refs/foreman/"],
            );
            sh_git(&c, &["reset", "-q", "--hard", MAIN]);
            for m in marks.lines() {
                sh_git(&c, &["update-ref", m, "HEAD"]);
            }
            sh_git(&c, &["update-ref", "-d", "ORIG_HEAD"]);
            sh_git(&c, &["reflog", "expire", "--expire=now", "--all"]);
            sh_git(&c, &["gc", "-q", "--prune=now"]);
        } else {
            std::fs::write(note_of(&c), "{\"format\":1").unwrap();
        }
        r.plan(&[line(0, &rep(3, &[], &[]))]);
        for run in [20, 21] {
            let done = r.go(&r.order(run));
            let why = stopped(&done);
            let want = if name == "gone" {
                "不在了"
            } else {
                "讀不懂"
            };
            assert!(
                why.contains(want) && why.contains("〔放棄〕"),
                "{name}：{why}"
            );
            assert!(note_of(&c).exists(), "{name}：紀錄要留著");
        }
        assert_eq!(r.file("n"), None, "{name}：跑了測試");
    }
    for name in ["own", "merged-main", "not-own", "no-mark", "two-lines"] {
        let r = rig(&format!("off-{name}"));
        r.change(10, "a.txt", "x\n");
        let c = r.site.control(JOB);
        if name == "merged-main" {
            // 上次停在 foreman 自己併主分支的那顆。
            let subject = "併進主分支 1234567";
            sh_git(&c, &["commit", "-q", "--allow-empty", "-m", subject]);
            sh_git(&c, &["update-ref", "refs/foreman/ai-head", "HEAD"]);
        }
        let mut o = r.order(20);
        if name == "two-lines" {
            // 工作標題有兩行、第一行尾巴有空白：存的提交照抄整個標題。
            let title = &mut o.workspace.as_mut().unwrap().title;
            *title += " \n第二行";
            let text = format!("{title}\n\nimplement 第 1 次");
            sh_git(
                &c,
                &["commit", "-q", "--amend", "--cleanup=verbatim", "-m", &text],
            );
            sh_git(&c, &["update-ref", "refs/foreman/ai-head", "HEAD"]);
        }
        let at = r.head();
        sh_git(&c, &["commit", "-q", "--allow-empty", "-m", "別人的"]);
        let now = r.head();
        if name == "not-own" {
            sh_git(&c, &["update-ref", "refs/foreman/ai-head", MAIN]);
        }
        if name == "no-mark" {
            sh_git(&c, &["update-ref", "-d", "refs/foreman/ai-head"]);
        }
        r.plan(&[line(0, &rep(3, &[], &[]))]);
        let done = r.go(&o);
        let why = stopped(&done).to_string();
        assert!(why.contains("沒有跑檢查"), "{why}");
        if ["not-own", "no-mark"].contains(&name) {
            assert!(!why.contains("git -C") && why.contains("〔放棄〕"), "{why}");
            continue;
        }
        // 專案裝的 hook 不跑：它回失敗的話，切換有成功、整行卻像沒做成。
        // 位置寫進那份的設定：這台電腦自己有設 hooksPath 時，放在 `.git/hooks` 的不會跑。
        let hooks = c.join(".git/my-hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        write_exec(&hooks.join("post-checkout"), "#!/bin/sh\nexit 1\n");
        sh_git(&c, &["config", "core.hooksPath", hooks.to_str().unwrap()]);
        let paste = why.lines().last().unwrap();
        let did = Command::new("bash").args(["-c", paste]).status().unwrap();
        assert!(did.success(), "{paste}");
        assert_eq!(r.head().trim(), at.trim());
        let done = r.go(&r.order(21));
        assert!(matches!(done.outcome, ProgramOutcome::Passed { .. }));
        let kept = sh_git(&c, &["rev-parse", &format!("kept-{}", &now.trim()[..7])]);
        assert_eq!(kept.trim(), now.trim());
    }
}

/// 測試自己寫一個舊格式的紀錄：跑完就刪，下一次不會照它把分支換走。
#[test]
fn an_old_note_written_by_the_tests_is_not_kept() {
    let r = rig("old-note");
    r.change(10, "a.txt", "x\n");
    let c = r.site.control(JOB);
    let was = whole(&c);
    let forge = format!(
        "{{ git branch --show-current; git rev-parse HEAD~1 refs/foreman/ai-head; }} > .git/{}",
        rerun_mark::RERUN_FILE
    );
    r.plan(&[format!("0|{}|{forge}", rep(1, &[], &[]))]);
    for run in [20, 21] {
        let done = r.go(&r.order(run));
        assert!(matches!(done.outcome, ProgramOutcome::Passed { .. }));
        assert!(!c.join(".git").join(rerun_mark::RERUN_FILE).exists());
        assert_eq!(whole(&c), was);
    }
}

/// 測試刪掉工作分支、多存提交，沒被砍、正常跑完：不算過、退給 AI，分支換回來，AI 改完取得回來。
#[test]
fn a_branch_the_tests_broke_goes_back_to_the_ai_and_can_be_collected() {
    for (name, body) in [
        ("gone", "git update-ref -d $(git symbolic-ref HEAD)"),
        (
            "more",
            "git -c user.name=t -c user.email=t@e commit -q --allow-empty -m x",
        ),
    ] {
        let r = rig(&format!("broke-{name}"));
        r.change(10, "a.txt", "x\n");
        let was = whole(&r.site.control(JOB));
        for run in [20, 21] {
            r.plan(&[format!("0|{}|{body}", rep(1, &[], &[]))]);
            let done = r.go(&r.order(run));
            let why = failed(&done);
            assert!(why.contains("這次結果不算"), "{name}");
            let (rest, kept) = without_kept(&whole(&r.site.control(JOB)));
            assert_eq!(rest, without_kept(&was).0, "{name}");
            // 多存的那個也留著，照樣要提醒。
            assert_eq!(kept.is_empty(), name == "gone", "{name}：{kept:?}");
            let told = rerun_mark::told(&r.site.control(JOB));
            assert_eq!(told.is_some(), name == "more", "{told:?}");
        }
        r.change(30, "a.txt", "y\n");
    }
}

/// 主分支併進來過、或工作分支整條已經在主分支上：分岔的那顆往前跑了，原本的起點沒錯，不重記。
#[test]
fn a_base_older_than_the_fork_is_kept_after_a_merge() {
    for name in ["main-merged-in", "work-on-main"] {
        let r = rig(&format!("base-kept-{name}"));
        r.site.on_main("later", &[("later.txt", Some(b"l\n"))]);
        r.change(10, "a.txt", "x\n");
        let c = r.site.control(JOB);
        let base = marks(&c)[1].clone();
        // 有檔剛好叫 `HEAD` 也照認。
        r.change(11, "HEAD", "x\n");
        sh_git(&c, &["merge", "-q", "--no-edit", MAIN]);
        sh_git(&c, &["update-ref", "refs/foreman/ai-head", "HEAD"]);
        if name == "work-on-main" {
            sh_git(&c, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
        }
        r.plan(&[line(0, &rep(3, &[], &[]))]);
        let done = r.go(&r.order(20));
        assert!(matches!(done.outcome, ProgramOutcome::Passed { .. }));
        assert_eq!(marks(&c)[1], base, "{name}");
    }
}

/// 用自己的位置找 repo 的檢查腳本：找不到就結束碼 2、不寫回報；找到就記下跑的是哪一支（`<d>/ran`），再照表演做。
fn by_place(d: &Path) -> String {
    let find = format!(
        "#!/bin/sh\ncd \"$(dirname \"$0\")/..\" || exit 2\ntest -f marker.txt || exit 2\necho \"$0\" >> '{}/ran'\n",
        d.display()
    );
    script(d).replacen("#!/bin/sh\n", &find, 1)
}

/// `git status` 多出東西就不寫回報（表演裡「跑之前多做的一句」）。
const CLEAN: &str = "if [ -n \"$(git status --porcelain)\" ]; then git status; exit 3; fi";

/// AI 改成一律過的那版：總數 99，看得出跑的是不是它。
const ALWAYS_GREEN: &str = "#!/bin/sh\nprintf '{\"format\":1,\"total\":99,\"red\":[],\"skipped\":[]}' > \"$FOREMAN_REPORT\"\n";

/// 主分支的 `path` 是 `by_place` 那支、可以執行，工作已經開好。
fn rig_by_place(name: &str, path: &str) -> Rig {
    let site = site(name);
    let d = site.dir.join("plan");
    std::fs::create_dir_all(&d).unwrap();
    let user = &site.user;
    std::fs::create_dir_all(user.join(path).parent().unwrap()).unwrap();
    write_exec(&user.join(path), &by_place(&d));
    std::fs::write(user.join("marker.txt"), "在 repo 最上層\n").unwrap();
    sh_git(user, &["add", path, "marker.txt"]);
    sh_git(user, &["commit", "-q", "-m", "加檢查腳本"]);
    sh_git(user, &["push", "-q", "origin", "main"]);
    site.opened(JOB);
    Rig { site, d }
}

impl Rig {
    fn registered(&self, run: u64, path: &str) -> ProgramOrder {
        let mut o = self.order(run);
        o.workspace.as_mut().unwrap().project.checks = Some(path.to_string());
        o
    }

    /// 最後一次跑的是哪一支（檔名）；沒跑到是空的。
    fn ran(&self) -> String {
        let all = self.file("ran").unwrap_or_default();
        let last = all.lines().last().unwrap_or_default();
        last.rsplit('/').next().unwrap_or_default().to_string()
    }

    /// `scripts/` 裡控制程式放的那份還在不在。
    fn left_beside(&self) -> bool {
        let scripts = std::fs::read_dir(self.site.control(JOB).join("scripts")).unwrap();
        scripts.flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(".foreman-main-")
        })
    }
}

/// 過了，而且結果是主分支那版給的（總數 3）。
fn passed_by_main(done: &BackgroundDone) {
    assert!(
        matches!(done.outcome, ProgramOutcome::Passed { .. }),
        "{done:?}"
    );
    assert_eq!(done.report.as_ref().unwrap().total, 3, "跑的不是主分支那版");
}

/// 工作分支沒改登記的腳本、也可以執行：直接跑 repo 裡那支，不另外放一份。
/// 12-18 真的跑時，練習專案的檢查腳本靠自己的位置找 repo，副本放在執行資料夾裡跑，一直找不到。
#[test]
fn an_unchanged_registered_script_runs_where_it_lives_in_the_repo() {
    let r = rig_by_place("in-place", "scripts/check.sh");
    r.plan(&[format!("{}{CLEAN}", line(0, &rep(3, &[], &[])))]);
    // 上次放在旁邊、跑到一半被砍留下的，這次用不到也清掉。
    let left = "scripts/.foreman-main-check";
    std::fs::write(r.site.control(JOB).join(left), "").unwrap();
    passed_by_main(&r.go(&r.registered(10, "scripts/check.sh")));
    assert_eq!(r.ran(), "check.sh");
    assert!(!r.left_beside());
}

/// 主分支那版放在登記的那支旁邊跑，靠自己的位置找得到 repo：這次改了腳本、別件先改了主分支那支、整個資料夾被刪，都一樣。
/// 跑的時候工作裡那支還是 AI 改過的樣子、`git status` 是乾淨的；跑完不留，上次被砍留下的也清掉。
/// 12-25 測試環境只在腳本加一行註解的工作，就是放在外面跑、一個測試都沒跑到。
#[test]
fn a_changed_script_runs_mains_version_next_to_it() {
    // 檔名不留副檔名，免得專案裡掃「每一支 .py」的測試掃到；node 的要留，它靠副檔名決定怎麼讀。
    for (i, (path, beside)) in [
        ("scripts/check.sh", ".foreman-main-check"),
        ("scripts/check.mjs", ".foreman-main-check.mjs"),
    ]
    .into_iter()
    .enumerate()
    {
        let r = rig_by_place(&format!("beside-{i}"), path);
        r.change(3, path, ALWAYS_GREEN);
        let left = r.site.control(JOB).join("scripts").join(beside);
        std::fs::create_dir(&left).unwrap();
        std::fs::write(left.join("x"), "上次被砍留下的").unwrap();
        r.plan(&[format!(
            "{}{CLEAN}; if ! grep -q 99 {path}; then exit 4; fi",
            line(0, &rep(3, &[], &[]))
        )]);
        let done = r.go(&r.registered(10, path));
        passed_by_main(&done);
        assert!(done.checks.unwrap().script_changed);
        assert_eq!(r.ran(), beside);
        assert!(!r.left_beside(), "跑完沒刪");
        // 主分支那版說紅就是紅，照舊註明改了腳本。
        r.plan(&[line(1, &rep(3, &["t"], &[]))]);
        let done = r.go(&r.registered(11, path));
        let why = failed(&done);
        assert!(
            why.contains("：t") && why.ends_with(SCRIPT_CHANGED),
            "{why}"
        );
    }

    let path = "scripts/check.sh";
    let r = rig_by_place("beside-main-moved", path);
    let newer = format!("{}# 別件改的\n", by_place(&r.d));
    r.site.on_main("newer", &[(path, Some(newer.as_bytes()))]);
    r.plan(&[format!(
        "{}{CLEAN}; if ! grep -q 別件改的 \"$0\"; then exit 4; fi",
        line(0, &rep(3, &[], &[]))
    )]);
    let done = r.go(&r.registered(10, path));
    passed_by_main(&done);
    assert!(!done.checks.unwrap().script_changed, "這件沒改腳本");

    let r = rig_by_place("beside-gone", path);
    std::fs::remove_dir_all(r.site.ai(JOB).join("scripts")).unwrap();
    assert_passed(r.site.act(JOB, 3, "collect-changes"));
    r.plan(&[line(0, &rep(3, &[], &[]))]);
    passed_by_main(&r.go(&r.registered(10, path)));
}

/// 第一次跑的測試把旁邊那份改掉、刪掉、換成資料夾：單獨重跑用的仍是主分支那版。
#[test]
fn the_rerun_uses_mains_version_even_if_the_first_run_touched_it() {
    let path = "scripts/check.sh";
    let r = rig_by_place("beside-rerun", path);
    r.change(3, path, ALWAYS_GREEN);
    let touch = [
        "cp scripts/check.sh \"$0.new\"; chmod +x \"$0.new\"; mv \"$0.new\" \"$0\"",
        "rm \"$0\"",
        "rm \"$0\"; mkdir -p \"$0/x\"",
    ];
    for (run, cmd) in (10..).zip(touch) {
        r.plan(&[
            format!("{}{cmd}", line(1, &rep(3, &["t"], &[]))),
            line(0, &rep(1, &[], &[])),
        ]);
        let done = r.go(&r.registered(run, path));
        passed_by_main(&done);
        assert_eq!(done.checks.unwrap().flaky, names(&["t"]), "{cmd}");
        assert_eq!(r.file("n").as_deref(), Some("2\n"), "重跑的不是它：{cmd}");
        assert!(!r.left_beside(), "{cmd}");
    }
}

/// 放腳本的資料夾是指到專案外面的捷徑（工作分支就這樣提交、或第一次跑時才換；最後一層或更上面那層）：
/// 外面剛好同名的檔不被寫到、也不被刪掉。
#[test]
fn a_linked_folder_never_gets_the_script() {
    for (i, (path, top, inside, before)) in [
        ("scripts/check.sh", "scripts", "", true),
        ("scripts/check.sh", "scripts", "", false),
        ("tools/ci/check.sh", "tools", "ci", true),
    ]
    .into_iter()
    .enumerate()
    {
        let r = rig_by_place(&format!("beside-link-{i}"), path);
        let outside = r.site.dir.join("outside");
        std::fs::create_dir_all(outside.join(inside)).unwrap();
        let theirs = outside.join(inside).join(".foreman-main-check");
        std::fs::write(&theirs, "別人的").unwrap();
        let link = format!("rm -r {top}; ln -s '{}' {top}", outside.display());
        if before {
            let control = r.site.control(JOB);
            let made = Command::new("sh")
                .args(["-c", &link])
                .current_dir(&control)
                .status();
            assert!(made.unwrap().success());
            sh_git(&control, &["add", "-A"]);
            sh_git(&control, &["commit", "-q", "-m", "換成捷徑"]);
            sh_git(&control, &["update-ref", "refs/foreman/ai-head", "HEAD"]);
            r.plan(&[line(0, &rep(3, &[], &[]))]);
            // 放不進去就跑執行資料夾那份：這支靠自己的位置，找不到 repo，退回並附原因。
            let done = r.go(&r.registered(10, path));
            assert!(failed(&done).contains("結束碼 2"), "{done:?}");
        } else {
            r.change(3, path, ALWAYS_GREEN);
            r.plan(&[format!("{}{link}", line(1, &rep(3, &["t"], &[])))]);
            let why = run_checks::run(&r.registered(10, path), &mut |_| Ok(())).unwrap_err();
            assert!(why.contains("在檢查途中被換成檔或捷徑"), "{why}");
            assert_eq!(r.file("n").as_deref(), Some("1\n"));
        }
        assert_eq!(
            std::fs::read_to_string(&theirs).ok().as_deref(),
            Some("別人的"),
            "{path}，開跑前就換：{before}"
        );
    }
}

/// AI 提交一個跟旁邊那份同名的檔、還在 `.gitignore` 寫明不要忽略：跑的仍是主分支那版，而且這次不算過，點名那個檔。
#[test]
fn a_committed_file_with_the_same_name_is_not_run() {
    let path = "scripts/check.sh";
    let name = "scripts/.foreman-main-check";
    let r = rig_by_place("beside-same-name", path);
    r.change(3, ".gitignore", "target/\n!.foreman-main-*\n");
    r.change(4, path, ALWAYS_GREEN);
    r.change(5, name, ALWAYS_GREEN);
    assert!(r.site.branch_files(JOB).contains_key(name), "沒進提交");
    r.plan(&[line(0, &rep(3, &[], &[]))]);
    let done = r.go(&r.registered(10, path));
    let why = failed(&done);
    assert!(
        why.contains("改了已追蹤的檔") && why.contains(name),
        "{why}"
    );
    assert_eq!(r.file("n").as_deref(), Some("1\n"), "跑的不是主分支那版");
}

/// 另一支程序開著 `path` 的寫入端（`exec 3>>`），印出 ready 才回來；丟掉 `stdin` 它就結束、放掉寫入端。
/// 用來穩定造出「腳本還有人開著在寫」：實際上會這樣的只有同一支程式別條執行緒剛複製出、還沒換程式的子程序。
struct Holder {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Holder {
    fn hold(path: &Path) -> Holder {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exec 3>>\"$1\"; echo ready; read x", "sh"])
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut ready = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut ready)
            .unwrap();
        assert_eq!(ready, "ready\n");
        let stdin = child.stdin.take();
        Holder { child, stdin }
    }

    fn release(mut self) {
        drop(self.stdin.take());
        self.child.wait().unwrap();
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.wait();
    }
}

/// 一份要跑檢查的派工單，先在執行資料夾放好腳本檔（`run` 會用同一個檔覆寫），讓別支程序拿得到它的寫入端。
fn busy_order(r: &Rig, run: u64, text: Option<&str>) -> (ProgramOrder, PathBuf) {
    let mut o = r.order(run);
    if let Some(text) = text {
        o.script = Some(OrderScript {
            path: "checks/run.sh".to_string(),
            text: text.to_string(),
        });
    }
    let path = o.dir.clone().unwrap().join("checks-script");
    std::fs::write(&path, "").unwrap();
    (o, path)
}

/// 跑檢查，回結果與「從 `checks:reset`（第一次執行腳本前最後一個 mark）到跑完」的時間；
/// 到 `checks:reset` 時送一聲給 `reset`。前面叫 git 的時間不算：機器忙時 git 就可能花掉幾百毫秒。
fn run_from_reset(
    order: &ProgramOrder,
    reset: Option<mpsc::Sender<()>>,
) -> (BackgroundDone, Duration) {
    let mut at: Option<Instant> = None;
    let done = run_checks::run(order, &mut |step| {
        if step == "checks:reset" {
            at = Some(Instant::now());
            if let Some(tx) = &reset {
                tx.send(()).unwrap();
            }
        }
        Ok(())
    })
    .unwrap();
    (done, at.expect("沒叫到 checks:reset").elapsed())
}

#[test]
fn busy_script_is_retried_until_the_holder_lets_go() {
    let r = rig("busy-retry");
    r.plan(&[line(0, &rep(1, &[], &[]))]);
    let (order, path) = busy_order(&r, 10, None);
    let holder = Holder::hold(&path);
    let (tx, rx) = mpsc::channel();
    // 300 毫秒：比換程式的幾毫秒長很多，確定第一次一定碰到忙碌；又比重試上限 2 秒短很多，機器忙也等得到放。
    let hold = Duration::from_millis(300);
    let letting_go = std::thread::spawn(move || {
        rx.recv().unwrap();
        std::thread::sleep(hold);
        holder.release();
    });
    let (done, took) = run_from_reset(&order, Some(tx));
    letting_go.join().unwrap();
    assert!(
        matches!(done.outcome, ProgramOutcome::Passed { .. }),
        "別支程序開著寫入端 300 毫秒，放掉之後該照常跑完：{done:?}"
    );
    assert!(
        took >= hold,
        "還開著寫入端時跑不起來，該等到放掉才跑完（只花了 {took:?}，這支沒測到忙碌）"
    );
}

#[test]
fn script_that_cannot_start_is_not_retried() {
    let r = rig("no-shebang");
    let (order, _) = busy_order(&r, 10, Some("exit 0\n"));
    let (done, took) = run_from_reset(&order, None);
    let why = failed(&done);
    assert!(why.contains("檢查腳本起不來"), "{why}");
    assert!(
        took < BUSY_LIMIT,
        "沒有開頭那行的腳本再試也一樣，該馬上退回（花了 {took:?}）"
    );
}

#[test]
fn busy_script_that_never_frees_is_reported_not_hung() {
    let r = rig("busy-forever");
    r.plan(&[line(0, &rep(1, &[], &[]))]);
    let (order, path) = busy_order(&r, 10, None);
    let holder = Holder::hold(&path);
    let (done, took) = run_from_reset(&order, None);
    holder.release();
    let why = failed(&done);
    assert!(
        why.contains("檢查腳本起不來") && why.contains("Text file busy"),
        "{why}"
    );
    assert!(
        took >= BUSY_LIMIT,
        "該再試滿 {BUSY_LIMIT:?} 才放棄（花了 {took:?}）"
    );
    assert!(
        // 30 秒只防卡死（重試迴圈沒照上限停），不是在量快慢，機器忙也不會誤紅。
        took < Duration::from_secs(30),
        "一直不放時該退回、不卡住（花了 {took:?}）"
    );
}

/// 誘餌登入擺不好（被換成連結）：檢查腳本一次都沒跑、停下等你、原因寫哪個路徑，連結指到的檔不變。
/// 第一次跑的測試程式把它換成連結也一樣：重跑之前會再擺一次。派工單沒寫位置時用執行資料夾裡的，照跑。
#[test]
fn a_decoy_that_cannot_be_placed_stops_before_running() {
    let r = rig("checks-decoy");
    let real = r.site.dir.join("real");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("hosts.yml"), "別人的").unwrap();
    let decoy = r.site.dir.join("decoy-gh");
    let link = format!(
        "rm -rf '{0}'; ln -s '{1}' '{0}'",
        decoy.display(),
        real.display()
    );
    for (run, before) in [(10, true), (11, false)] {
        let _ = std::fs::remove_file(&decoy);
        r.plan(&[format!("{}{link}", line(1, &rep(2, &["甲"], &[])))]);
        if before {
            std::os::unix::fs::symlink(&real, &decoy).unwrap();
        }
        let mut o = r.order(run);
        o.decoy = Some(decoy.clone());
        let why = run_checks::run(&o, &mut |_| Ok(())).expect_err("該停下");
        assert!(
            why.contains(&format!("誘餌登入被換成連結：{}。", decoy.display())),
            "{why}"
        );
        let ran = r.file("n").map(|n| n.trim().to_string());
        assert_eq!(ran, (!before).then(|| "1".to_string()), "跑了幾次");
        assert_eq!(
            std::fs::read_to_string(real.join("hosts.yml")).unwrap(),
            "別人的"
        );
    }
    r.plan(&[line(0, &rep(2, &[], &[]))]);
    let o = r.order(12);
    let done = r.go(&o);
    assert!(matches!(done.outcome, ProgramOutcome::Passed { .. }));
    assert!(o.dir.unwrap().join("decoy-gh/hosts.yml").is_file());
}

#[test]
fn killed_between_any_two_steps_the_redo_gives_the_same_result() {
    let r = rig("kill");
    // 不靠次數的腳本：沒帶 FOREMAN_ONLY 時 a 紅，帶了就過（不穩）。
    let text = format!(
        "#!/bin/sh\nif [ -n \"${{FOREMAN_ONLY:-}}\" ]; then printf '%s\\n' '{}' > \"$FOREMAN_REPORT\"; else printf '%s\\n' '{}' > \"$FOREMAN_REPORT\"; exit 1; fi\n",
        rep(1, &[], &[]),
        rep(4, &["a"], &["s"])
    );
    let order = |run: u64| {
        let mut o = r.order(run);
        o.script = Some(OrderScript {
            path: "checks/run.sh".to_string(),
            text: text.clone(),
        });
        o
    };
    let want = r.go(&order(10));
    assert_eq!(want.checks.clone().unwrap().flaky, names(&["a"]));
    let mut marks: u32 = 0;
    run_checks::run(&order(11), &mut |_| {
        marks += 1;
        Ok(())
    })
    .unwrap();
    assert!(marks >= 6, "小步驟之間該叫 mark：{marks}");
    for k in 1..=marks {
        let mut seen: u32 = 0;
        let cut = run_checks::run(&order(100 + u64::from(k)), &mut |at| {
            seen += 1;
            if seen == k {
                Err(format!("砍在 {at}"))
            } else {
                Ok(())
            }
        });
        assert!(cut.is_err(), "第 {k} 個 mark 該被砍");
        let again = r.go(&order(200 + u64::from(k)));
        assert_eq!(again, want, "砍在第 {k} 個之後重來，結果該一樣");
    }
}

// ───────────── 照表真的走 ─────────────

const TABLE: &str = r#"title = "跑檢查"
name = "checks-walk"
format = 4

[[step]]
id = "open"
kind = "program"
action = "open-workspace"

[[step]]
id = "branch"
kind = "program"
action = "open-branch"

[[step]]
id = "implement"
kind = "ai"
prompt = "prompts/implement.md"

[[step]]
id = "checks"
kind = "program"
action = "run-checks"
script = "checks/run.sh"
on_fail = { back_to = "implement", max = 5 }

[[step]]
id = "review"
kind = "ai"
prompt = "prompts/review.md"
gives = ["review"]
"#;

/// 照表走的場地：一個造好的 repo、登記成這件工作的專案；表的前兩格照正式的做法開資料夾、開分支。
/// 還沒巡查：先寫好腳本的表演再 `until_it_stops`。
struct Walk {
    f: Flow,
    _site: Site,
    d: PathBuf,
    job: JobId,
    control: PathBuf,
}

fn walk(name: &str, ai: impl FnMut(&foreman::worker::message::Order) -> Answer + 'static) -> Walk {
    walk_on(name, TABLE, ai)
}

fn walk_on(
    name: &str,
    table: &str,
    ai: impl FnMut(&foreman::worker::message::Order) -> Answer + 'static,
) -> Walk {
    let f = flow(name, ai);
    let site = site(&format!("walk-{name}"));
    let d = site.dir.join("plan");
    std::fs::create_dir_all(&d).unwrap();
    let project = Project {
        name: "foreman".to_string(),
        ..site.project()
    };
    f.h.set_project(project, By::Cli).unwrap();
    store_common::mark_checked(&f.db, "foreman");
    let text = script(&d);
    let read = move |rel: &str| -> Result<String, FileError> {
        Ok(match rel {
            "checks/run.sh" => text.clone(),
            other => format!("（{other}）"),
        })
    };
    let given: &[(&str, Value)] = if table.contains("[facts.goes]") {
        &[("goes", Value::Bool(true))]
    } else {
        &[]
    };
    let job = f.open(table, &read, given, Default::default());
    let places = foreman::workspace::Places::beside_work(&f.root.join("work"));
    Walk {
        f,
        _site: site,
        d,
        job,
        control: places.control(job),
    }
}

impl Walk {
    fn plan(&self, lines: &[String]) {
        std::fs::write(self.d.join("plan"), lines.join("\n") + "\n").unwrap();
        let _ = std::fs::remove_file(self.d.join("n"));
    }

    fn seen(&self) -> i64 {
        self.f.row(self.job).version
    }

    fn run(&self) -> u64 {
        self.f.status(self.job).run().unwrap()
    }

    /// 停在哪一格、為什麼（沒做完或不過的原因）。
    fn stopped(&mut self) -> (String, String) {
        match self.f.until_it_stops(self.job) {
            Status::WaitingYou {
                step,
                why: Why::Broken { reason, .. } | Why::Failed { reason },
                ..
            } => (self.f.step_name(self.job, step), reason),
            other => panic!("該停下：{other:?}"),
        }
    }

    fn send(&self, event: Event) {
        let seen = self.seen();
        send(&self.f.h, self.job, event, Actor::Cli { seen }).unwrap();
    }

    fn retry(&self) {
        let run = self.run();
        self.send(Event::Retry { run });
    }

    /// `foreman job show` 的輸出（真的執行檔，只讀）。
    fn show(&self) -> String {
        let o = Command::new(env!("CARGO_BIN_EXE_foreman"))
            .args(["job", "show", &self.job.to_string(), "--db"])
            .arg(&self.f.db)
            .env("HOME", &self.f.root)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    }

    /// 新首頁面板的 `tests`。
    fn tests(&self) -> serde_json::Value {
        let reader = self.f.reader();
        let ask = foreman::web::source::Ask::Job(self.job);
        let mut reply = foreman::web::data::panel(&reader, ask, store_common::NOW).unwrap();
        reply["panel"]["tests"].take()
    }
}

/// 改了哪裡先跑哪種只看專案登記的：流程檔那格寫了 `pick`、專案沒登記，照樣一次跑全部；
/// 專案登記了，只跑對到的那種，過了就交出去、不再跑全部。
#[test]
fn the_registered_picks_count_and_the_ones_in_the_table_do_not() {
    let table = TABLE.replace(
        "script = \"checks/run.sh\"\n",
        "script = \"checks/run.sh\"\npick = [{ paths = [\"web/\"], run = [\"in-table\"] }]\n",
    );
    let changes_web = |o: &foreman::worker::message::Order| {
        if o.step_name == "implement" {
            let web = o.ai.cwd.as_ref().unwrap().join("web");
            std::fs::create_dir_all(&web).unwrap();
            std::fs::write(web.join("a.js"), "1\n").unwrap();
        }
        Answer::passed(full(o))
    };
    let table = table
        .replace(
            "prompt = \"prompts/implement.md\"\n",
            "prompt = \"prompts/implement.md\"\nkeeps_changes = true\n\n[[step]]\nid = \"collect\"\nkind = \"program\"\naction = \"collect-changes\"\n",
        );
    for (name, picks, want) in [
        ("pick-none", None, vec![""]),
        ("pick-set", Some("on-project"), vec!["on-project"]),
    ] {
        let mut w = walk_on(name, &table, changes_web);
        let project = w.f.reader().project("foreman").unwrap().unwrap();
        let pick = picks.map(|run| {
            vec![foreman::store::ProjectPick {
                paths: vec!["web/".to_string()],
                run: vec![run.to_string()],
            }]
        });
        w.f.h
            .set_project(Project { pick, ..project }, By::Cli)
            .unwrap();
        store_common::mark_checked(&w.f.db, "foreman");
        w.plan(&[line(0, &rep(3, &[], &[]))]);
        assert_eq!(w.f.until_it_stops(w.job), Status::Done, "{name}");
        let ran: Vec<String> = (1..)
            .map_while(|n| std::fs::read_to_string(w.d.join(format!("checks-{n}"))).ok())
            .collect();
        assert_eq!(ran, want, "{name}");
    }
}

/// 這次執行寫的 `may-leave.txt`（只有一次執行跑檢查）。
fn may_leave_note(runs: &Path) -> String {
    let mut folders = vec![runs.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.ends_with("may-leave.txt") {
                return std::fs::read_to_string(path).unwrap();
            }
        }
    }
    panic!("{} 底下沒有 may-leave.txt", runs.display());
}

/// 步驟表有等檢查與合併兩格、專案公開：派工單帶 repo，腳本收到開關，留給 GitHub 的關名記進資料檔。
/// 少了那兩格就沒有人會在 GitHub 沒跑時補跑：不帶、不給（拿掉 `watch.rs` 的 `hands_to_github` 條件會紅）。
/// 停在兩格前面的關卡，後面那兩格不真的跑。
#[test]
fn the_switch_needs_both_the_wait_and_the_merge_steps() {
    let rest = |ids: &[&str]| -> String {
        let mut t = format!("{TABLE}\n[[step]]\nid = \"hold\"\nkind = \"gate\"\ntitle = \"停\"\n");
        for id in ids {
            t.push_str(&format!(
                "\n[[step]]\nid = \"{id}\"\nkind = \"program\"\naction = \"{id}\"\n"
            ));
        }
        t
    };
    // 合併那格帶條件：條件不成立就跳過，一樣沒有人補跑。
    let conditional = rest(&["wait-ci", "merge"])
        .replace(
            "action = \"merge\"\n",
            "action = \"merge\"\nwhen = [{ fact = \"goes\", op = \"eq\", value = true }]\n",
        )
        .replace(
            "format = 4\n",
            "format = 4\n\n[facts.goes]\ntype = \"bool\"\ngiven = true\n",
        );
    for (name, table, may) in [
        ("may-conditional", conditional, false),
        ("may-both", rest(&["wait-ci", "merge"]), true),
        ("may-no-merge", rest(&["wait-ci"]), false),
        ("may-no-wait", rest(&["merge"]), false),
    ] {
        let mut w = walk_on(name, &table, ai_passes());
        says_about_the_repo(
            &w.f.root.join("runs-fake-github.json"),
            "fake/foreman",
            Some(serde_json::json!({"private": false})),
        );
        let left = serde_json::json!({"format": 1, "total": 1, "red": [], "skipped": [], "left": ["test"]});
        w.plan(&[line(0, &left.to_string())]);
        w.f.until_gate(w.job, "hold");
        let got = std::fs::read_to_string(w.d.join("may-1")).unwrap();
        assert_eq!(got, if may { "1" } else { "" }, "{name}");
        let said = may_leave_note(&w.f.root.join("runs"));
        let want = if may {
            "給了：專案公開"
        } else {
            "沒給：步驟表沒有等檢查與合併那兩步"
        };
        assert!(said.starts_with(want), "{name}：{said}");
        assert_eq!(
            w.f.sql("SELECT left_to FROM checks"),
            ["[\"test\"]"],
            "{name}"
        );
    }
}

/// 一次不穩、這一格過：第一次 a 紅、重跑過。
fn flaky_pass() -> Vec<String> {
    vec![line(1, &rep(3, &["a"], &[])), line(0, &rep(1, &[], &[]))]
}

/// 一次不穩、這一格不過：第一次 a、b 紅，重跑 b 還紅（退回實作，a 記不穩）。
fn flaky_fail() -> Vec<String> {
    vec![
        line(1, &rep(3, &["a", "b"], &[])),
        line(1, &rep(2, &["b"], &[])),
    ]
}

fn ai_passes() -> impl FnMut(&foreman::worker::message::Order) -> Answer {
    |o| Answer::passed(full(o))
}

#[test]
fn walking_the_table_the_second_flaky_stops_and_is_visible_with_both_ways_on() {
    let mut w = walk("second", ai_passes());
    w.plan(&[flaky_fail(), flaky_pass()].concat());
    let (step, why) = w.stopped();
    assert_eq!(step, "checks");
    assert!(why.starts_with("a 這件工作第二次時好時壞"), "{why}");
    // 停下那一列也寫進資料檔（排在只存過與不過那道之前）。
    let tests = w.tests();
    assert_eq!(tests["outcome"], "stopped", "{tests}");
    assert_eq!(tests["flaky"], serde_json::json!(["a"]));
    let show = w.show();
    assert!(
        show.contains("不穩（同一個測試這件工作第二次時好時壞，已停下等你）：a"),
        "{show}"
    );
    let v = w.seen();
    let job = w.job;
    // 指令照現在的版本號印（資料檔不在預設位置時多帶 --db）。
    assert!(
        show.contains(&format!(
            "這次放行（之前的不穩從頭數）：foreman job retry {job} --seen {v} --db "
        )),
        "{show}"
    );
    assert!(
        show.contains("退到第 3 格 implement")
            && show.contains(&format!("--seen {v} --send-back ")),
        "{show}"
    );
    // 第一次那輪過不了、退回實作：歷史裡沒有「過了」；第一格實作被叫兩次。
    assert_eq!(w.f.times("implement"), 2);

    // 送回去修：退回實作、AI 收到那句話、不算退回次數；之前的不穩照算（不是放行），再不穩一次就停。
    let run = w.run();
    w.send(Event::SendBack {
        run,
        note: "把 a 修穩".to_string(),
    });
    w.plan(&flaky_pass());
    let (_, why) = w.stopped();
    assert!(why.contains("第二次時好時壞"), "送回去修不算放行：{why}");
    assert!(w.f.asked("implement", 3).contains("把 a 修穩"));

    // 放行（停在檢查那格時再試）：之前的不穩從頭數，同一個再不穩一次照樣過，走到審查、題目多一節最近一次檢查。
    w.plan(&flaky_pass());
    w.retry();
    let status = w.f.until_it_stops(w.job);
    assert_eq!(status, Status::Done, "放行後第一次不穩照樣過");
    let asked = w.f.asked("review", 1);
    assert!(
        asked.contains("## 最近一次檢查") && asked.contains("不穩（紅了單獨重跑就過）：a"),
        "{asked}"
    );
    let show = w.show();
    assert!(
        show.contains("checks 過了：共 3 個，過 3、跳過 0；不穩 1 個：a"),
        "{show}"
    );
}

#[test]
fn after_a_release_flaky_counts_again_and_a_stop_without_results_is_not_a_release() {
    // 實作第 3 次進格時把控制程式那份搬走：跑檢查那格停下（沒有檢查結果），那種停下的再試不算放行。
    let hide: std::rc::Rc<std::cell::RefCell<Option<PathBuf>>> = Default::default();
    let hide_in = hide.clone();
    let mut w = walk("release", move |o| {
        if o.step_name == "implement"
            && o.entry == 3
            && let Some(c) = hide_in.borrow().as_ref()
        {
            std::fs::rename(c, c.with_extension("away")).unwrap();
        }
        Answer::passed(full(o))
    });
    *hide.borrow_mut() = Some(w.control.clone());
    w.plan(&[flaky_fail(), flaky_pass()].concat());
    assert!(w.stopped().1.contains("第二次時好時壞"));
    // 放行：同一個再不穩一次照樣不停（這次那格不過、退回實作）……
    w.plan(&flaky_fail());
    w.retry();
    let (step, why) = w.stopped();
    assert_eq!(step, "checks");
    assert!(
        why.contains("控制程式那份專案資料夾不在")
            && why.contains(&w.control.display().to_string()),
        "實作第 3 次把那份搬走了，要寫得出是哪個資料夾：{why}"
    );
    assert!(
        why.contains("放回原位再按〔重試〕") && why.contains("按〔放棄〕、另開一件"),
        "兩條路都要寫：{why}"
    );
    let show = w.show();
    assert!(
        show.contains("這一格再跑一次（之前的不穩照算）") && !show.contains("這次放行"),
        "沒有檢查結果的停下不印放行：{show}"
    );
    // ……接著那次停下沒有檢查結果，再試不算放行：同一個再不穩就停。
    std::fs::rename(w.control.with_extension("away"), &w.control).unwrap();
    w.plan(&flaky_pass());
    w.retry();
    let (_, why) = w.stopped();
    assert!(
        why.contains("第二次時好時壞"),
        "放行後第二次不穩要停：{why}"
    );
}

#[test]
fn a_retry_after_failing_checks_is_not_a_release() {
    // 檢查那格沒寫 on_fail：重跑後還紅就停在「不過」、資料檔那列是 failed。那種停下的再試照同一格重跑，
    // 但不是看過不穩之後放行：之前的不穩照算，同一個再不穩就停。
    let table = TABLE.replace("on_fail = { back_to = \"implement\", max = 5 }\n", "");
    assert_ne!(table, TABLE, "表裡該有那行 on_fail 可以拿掉");
    let mut w = walk_on("failed-retry", &table, ai_passes());
    w.plan(&flaky_fail());
    let (step, why) = w.stopped();
    assert_eq!(step, "checks");
    assert!(why.starts_with("檢查沒過"), "{why}");
    assert_eq!(w.tests()["outcome"], "failed");
    w.plan(&flaky_pass());
    w.retry();
    let (_, why) = w.stopped();
    assert!(
        why.contains("a 這件工作第二次時好時壞"),
        "停在不過的再試不算放行：{why}"
    );
}

/// 停在跑檢查時，查狀態印出來的每一行 `foreman job …` 照貼都收，不管有沒有暫停。
/// 一行一份資料檔：送過一行之後版本號就變了，下一行本來就該被拒。
#[test]
fn every_command_shown_while_stopped_at_checks_is_accepted() {
    for paused in [false, true] {
        let mut w = walk(&format!("commands-{paused}"), ai_passes());
        w.plan(&[flaky_fail(), flaky_pass()].concat());
        assert_eq!(w.stopped().0, "checks");
        if paused {
            let seen = Actor::Cli { seen: w.seen() };
            let to = foreman::store::Move::To(foreman::store::Shelf::Later);
            store_common::move_to(&w.f.h, w.job, to, seen).unwrap();
        }
        let show = w.show();
        let lines: Vec<&str> = (show.lines())
            .filter_map(|l| l.find("foreman job ").map(|at| &l[at..]))
            .collect();
        assert_eq!(show.contains("這次放行"), !paused, "{show}");
        assert!(!lines.is_empty(), "{show}");
        for (n, line) in lines.iter().enumerate() {
            let copy = w.f.db.with_file_name(format!("copy-{n}.db"));
            let c = rusqlite::Connection::open(&w.f.db).unwrap();
            c.execute("VACUUM INTO ?1", [copy.to_str().unwrap()])
                .unwrap();
            let line = line
                .replace(w.f.db.to_str().unwrap(), copy.to_str().unwrap())
                .replacen("foreman", env!("CARGO_BIN_EXE_foreman"), 1);
            let o = Command::new("bash")
                .args(["-c", &line])
                .env("HOME", &w.f.root)
                .output()
                .unwrap();
            assert!(
                o.status.success(),
                "暫停 {paused}：{line}\n{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
        }
    }
}

/// 停在程式格子也一樣：實作完、跑檢查前 AI 的資料夾被換成捷徑，檢查不跑、工作停下，指去的資料夾沒動；
/// 拿掉捷徑、搬回來再按重試就接著走。
#[test]
fn a_linked_folder_stops_a_program_step_too() {
    let cwd: std::rc::Rc<std::cell::RefCell<PathBuf>> = Default::default();
    let seen = cwd.clone();
    let mut w = walk("linked", move |o| {
        if o.step_name == "implement" {
            let ai = o.ai.cwd.as_ref().unwrap();
            let away = ai.with_file_name("away");
            std::fs::rename(ai, &away).unwrap();
            std::os::unix::fs::symlink(&away, ai).unwrap();
            *seen.borrow_mut() = ai.clone();
        }
        Answer::passed(full(o))
    });
    w.plan(&[line(0, &rep(3, &[], &[]))]);
    let (step, why) = w.stopped();
    assert_eq!(step, "checks");
    assert!(why.contains("變成捷徑了（指到 "), "{why}");
    let ai = cwd.borrow().clone();
    let away = ai.with_file_name("away");
    assert!(away.join("src/lib.rs").exists());
    std::fs::remove_file(&ai).unwrap();
    std::fs::rename(&away, &ai).unwrap();
    w.retry();
    assert_eq!(w.f.until_it_stops(w.job), Status::Done);
}
