//! 專案的測試改過控制程式那份的 git 設定之後，foreman 每一格連外都還是對著登記的地方；整理不了就停下，什麼都不推、不刪。
//!
//! 邊界：九格各自直接叫（跑檢查那格起真的 `foreman program`：設定在它外層整理），git、兩個裸 repo（登記的與「別處」）是真的，
//! GitHub 是假的。「別處」一開始跟登記的一樣，只有主分支多一個自己的提交，工作分支停在主分支：讀錯邊、寫錯邊都看得出來。
//! 保護不到：真的網路網址、使用者自己電腦上的 git 設定（不動，照樣有效）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{
    OrderDropped, OrderPr, OrderScript, ProgramOrder, ProgramOutcome, read_finish, write_order,
};
use foreman::engine::program::workspace::{rerun_mark, tidy};
use foreman::github::fake;
use foreman::workspace::own_config::{point_origin, touched};
use foreman::workspace::{REF_AI_HEAD, REF_COLLECTED};
use foreman_core::table::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use workspace_common::no_machine::Desk;
use workspace_common::{Site, act_with, assert_passed, broken, now_ms, pr_of, sh_git, site};

const BRANCH: &str = "foreman/1217-1";

/// 測試把設定改成怎樣。
#[derive(Clone, Copy, PartialEq, Debug)]
enum Bend {
    /// 登記的網址直接改掉。
    Url,
    /// 只換推送的網址。
    PushUrl,
    /// 整個網址換掉。
    InsteadOf,
    /// 從別的設定檔引進來。
    Include,
    /// 換掉連線用的程式。
    Program,
    /// 抓主分支時順便把 foreman 的記號移過去。
    Fetch,
    /// 叫 git 去別的資料夾讀設定與記號。
    CommonDir,
    /// 設定檔換成捷徑，指到使用者自己的檔。
    Link,
}
use Bend::*;

const ALL: [Bend; 8] = [
    Url, PushUrl, InsteadOf, Include, Program, Fetch, CommonDir, Link,
];

struct Rig {
    s: Site,
    elsewhere: PathBuf,
    /// 捷徑指到的檔。
    yours: PathBuf,
}

const YOURS: &str = "[alias]\n\tst = status\n";

fn refs(repo: &Path) -> String {
    sh_git(repo, &["for-each-ref", "--format=%(refname) %(objectname)"])
}

/// 設定檔裡的每一項；`branch.` 不比，開分支那格自己會多記。
fn settings(control: &Path) -> Vec<String> {
    let text = sh_git(control, &["config", "--file", ".git/config", "--list"]);
    let mut lines: Vec<String> = (text.lines())
        .filter(|l| !l.starts_with("branch."))
        .map(str::to_string)
        .collect();
    lines.sort();
    lines
}

impl Rig {
    fn new(s: Site) -> Rig {
        let elsewhere = s.dir.join("elsewhere.git");
        let copied = Command::new("cp")
            .arg("-r")
            .args([&s.remote, &elsewhere])
            .status();
        assert!(copied.unwrap().success());
        let tree = sh_git(&elsewhere, &["rev-parse", "main^{tree}"]);
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
        let other = sh_git(
            &elsewhere,
            &[
                &who[..],
                &["commit-tree", "-p", "main", "-m", "別處的", tree.trim()],
            ]
            .concat(),
        );
        for name in ["refs/heads/main", &format!("refs/heads/{BRANCH}")] {
            if name.ends_with("main") || s.remote_branch(BRANCH).is_some() {
                sh_git(&elsewhere, &["update-ref", name, other.trim()]);
            }
        }
        let yours = s.dir.join("yours");
        std::fs::write(&yours, YOURS).unwrap();
        Rig {
            s,
            elsewhere,
            yours,
        }
    }

    fn control(&self) -> PathBuf {
        self.s.control(1)
    }

    fn bend(&self, how: Bend) {
        let control = self.control();
        let (here, there) = (
            self.s.remote.to_str().unwrap(),
            self.elsewhere.to_str().unwrap(),
        );
        let set = |key: &str, value: &str| {
            sh_git(&control, &["config", key, value]);
        };
        let instead = format!("url.{there}.insteadOf");
        match how {
            Url => set("remote.origin.url", there),
            PushUrl => set("remote.origin.pushurl", there),
            InsteadOf => set(&instead, here),
            Include => {
                let more = self.s.dir.join("more");
                sh_git(
                    &control,
                    &["config", "--file", more.to_str().unwrap(), &instead, here],
                );
                set("include.path", more.to_str().unwrap());
            }
            Program => {
                let ran = self.ran_program();
                for (key, real) in [
                    ("remote.origin.uploadpack", "git-upload-pack"),
                    ("remote.origin.receivepack", "git-receive-pack"),
                ] {
                    set(key, &format!("touch '{}'; {real}", ran.display()));
                }
            }
            Fetch => {
                for mark in [REF_AI_HEAD, REF_COLLECTED] {
                    sh_git(
                        &control,
                        &[
                            "config",
                            "--add",
                            "remote.origin.fetch",
                            &format!("+refs/heads/main:{mark}"),
                        ],
                    );
                }
            }
            CommonDir => {
                let common = self.s.dir.join("common");
                let copied = Command::new("cp")
                    .arg("-r")
                    .args([&control.join(".git"), &common])
                    .status();
                assert!(copied.unwrap().success());
                sh_git(
                    &control,
                    &[
                        "config",
                        "--file",
                        common.join("config").to_str().unwrap(),
                        "remote.origin.url",
                        there,
                    ],
                );
                std::fs::write(control.join(".git/commondir"), common.to_str().unwrap()).unwrap();
            }
            Link => {
                let at = control.join(".git/config");
                std::fs::remove_file(&at).unwrap();
                std::os::unix::fs::symlink(&self.yours, &at).unwrap();
            }
        }
    }

    fn ran_program(&self) -> PathBuf {
        self.s.dir.join("ran-the-other-program")
    }
}

/// 每一種改法各造一次場地：`build` 做到那格之前，`act` 叫那一格（整理不了時該停下的也用它），`fine` 看平常走過之後的樣子。
fn every_bend(
    name: &str,
    build: impl Fn(&Site) + Sync,
    act: impl Fn(&Site) -> ProgramOutcome + Sync,
    fine: impl Fn(&Site, &str) + Sync,
) {
    let one = |how: Bend, s: Site| {
        build(&s);
        let r = Rig::new(s);
        let plain = settings(&r.control());
        let there = refs(&r.elsewhere);
        let here = refs(&r.s.remote);
        r.bend(how);
        let case = format!("{name}、{how:?}");
        let o = act(&r.s);
        assert_eq!(refs(&r.elsewhere), there, "{case}：別處被動了");
        assert!(!r.ran_program().exists(), "{case}：執行了別的程式");
        if how == Link {
            assert_eq!(std::fs::read_to_string(&r.yours).unwrap(), YOURS, "{case}");
            assert_eq!(refs(&r.s.remote), here, "{case}：沒整理好就推了");
            assert!(r.control().exists() && r.s.ai(1).exists(), "{case}");
            let why = match o {
                ProgramOutcome::Passed { facts, .. } => {
                    assert_eq!(facts[tidy::STATE], Value::Str("stuck".to_string()));
                    match &facts[tidy::DETAIL] {
                        Value::Str(s) => s.clone(),
                        other => panic!("{other:?}"),
                    }
                }
                o => broken(o),
            };
            assert!(why.contains("整理不了"), "{case}：{why}");
            return;
        }
        if r.control().exists() {
            assert_eq!(settings(&r.control()), plain, "{case}");
            assert!(!r.control().join(".git/commondir").exists(), "{case}");
            // 主分支抓的是登記的那邊；分支上有自己的提交時，記號沒有跟著主分支跑。
            let main = r.s.remote_branch("main").unwrap();
            let own = sh_git(&r.control(), &["rev-parse", "HEAD"]).trim() != main;
            let stray = sh_git(&r.elsewhere, &["rev-parse", "main"]);
            for line in refs(&r.control()).lines() {
                assert!(!line.ends_with(stray.trim()), "{case}：{line}");
                let mark = [REF_AI_HEAD, REF_COLLECTED]
                    .iter()
                    .any(|m| line.starts_with(m));
                assert!(!own || !mark || !line.ends_with(&main), "{case}：{line}");
            }
        }
        match &o {
            ProgramOutcome::Passed { facts, .. } if facts.contains_key(tidy::STATE) => {
                assert_eq!(
                    facts[tidy::STATE],
                    Value::Str("done".to_string()),
                    "{case}：{o:?}"
                );
            }
            _ => assert_passed(o),
        }
        fine(&r.s, &case);
    };
    // 場地要在測試本身的執行緒建，其他的分頭做。
    let sites: Vec<Site> = (ALL.iter())
        .map(|how| site(&format!("origin-{name}-{how:?}")))
        .collect();
    std::thread::scope(|t| {
        for (how, s) in ALL.into_iter().zip(sites) {
            let one = &one;
            t.spawn(move || one(how, s));
        }
    });
}

/// 主分支往前走一個：抓錯邊看得出來。
fn main_moves(s: &Site) {
    s.on_main("news", &[("news.txt", Some(b"x\n"))]);
}

fn main_was_fetched(s: &Site, case: &str) {
    let got = sh_git(&s.control(1), &["rev-parse", "refs/remotes/origin/main"]);
    assert_eq!(got.trim(), s.remote_branch("main").unwrap(), "{case}");
}

#[test]
fn opening_the_folder_again_reads_the_registered_place() {
    let build = |s: &Site| {
        assert_passed(s.act(1, 1, "open-workspace"));
        main_moves(s);
    };
    every_bend(
        "open",
        build,
        |s| s.act(1, 2, "open-workspace"),
        main_was_fetched,
    );
}

#[test]
fn opening_the_branch_reads_the_registered_place() {
    let build = |s: &Site| {
        assert_passed(s.act(1, 1, "open-workspace"));
        main_moves(s);
    };
    every_bend(
        "branch",
        build,
        |s| s.act(1, 2, "open-branch"),
        main_was_fetched,
    );
}

#[test]
fn collecting_reads_the_registered_place() {
    let build = |s: &Site| {
        s.coded(1, "pub fn a() { 1; }\n");
        std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 2; }\n").unwrap();
        main_moves(s);
    };
    every_bend(
        "collect",
        build,
        |s| s.act(1, 4, "collect-changes"),
        main_was_fetched,
    );
}

#[test]
fn pushing_goes_to_the_registered_place() {
    let build = |s: &Site| {
        s.coded(1, "pub fn a() { 1; }\n");
    };
    let act = |s: &Site| s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[]));
    every_bend("push", build, act, |s, case| {
        let head = sh_git(&s.control(1), &["rev-parse", "HEAD"]);
        assert_eq!(
            s.remote_branch(BRANCH).as_deref(),
            Some(head.trim()),
            "{case}"
        );
    });
}

/// 做到 PR 開好，檢查一律綠。
fn with_pr(s: &Site) {
    s.coded(1, "pub fn a() { 1; }\n");
    assert_passed(s.gh_act(&s.gh_order(1, 4, "push-branch", None, &[])));
    pr_of(&s.gh_act(&s.gh_order(1, 5, "open-pr", None, &[])));
    s.hub_set(|st| st.faults.ci_default = fake::Ci::Green);
}

/// 那張開著的 PR 的派工單。
fn on_pr(s: &Site, gate: &str) -> ProgramOrder {
    let pr = pr_of(&s.gh_act(&s.gh_order(1, 6, "open-pr", None, &[])));
    let pr = foreman::engine::program::message::PrSaid {
        updated_at: Some(now_ms()),
        ..pr
    };
    let copy = Site {
        dir: s.dir.clone(),
        user: s.user.clone(),
        remote: s.remote.clone(),
        places: foreman::workspace::Places::beside_work(&s.dir.join("db-work")),
    };
    let mut desk = Desk {
        site: copy,
        pr,
        run: 6,
        local: None,
        local_red: None,
        checks: None,
    };
    desk.order(gate, false)
}

#[test]
fn waiting_for_checks_reads_the_registered_place() {
    let act = |s: &Site| s.gh_act(&on_pr(s, "wait-ci"));
    every_bend("wait", with_pr, act, |s, case| {
        let head = sh_git(&s.control(1), &["rev-parse", "HEAD"]);
        assert_eq!(
            s.remote_branch(BRANCH).as_deref(),
            Some(head.trim()),
            "{case}"
        );
    });
}

#[test]
fn merging_catches_up_and_pushes_to_the_registered_place() {
    let build = |s: &Site| {
        with_pr(s);
        main_moves(s);
    };
    let act = |s: &Site| s.gh_act(&on_pr(s, "merge"));
    every_bend("merge", build, act, |s, case| {
        let calls = s.hub_state().calls;
        let merged = calls.iter().filter(|c| c.starts_with("merged")).count();
        assert_eq!(merged, 1, "{case}");
        assert!(s.remote_branch("main").is_some(), "{case}");
    });
}

#[test]
fn cleaning_up_deletes_the_branch_at_the_registered_place() {
    let build = |s: &Site| {
        let head = s.coded(1, "pub fn a() { 1; }\n");
        s.push(1);
        s.hub_pr(1, BRANCH, Some(&head));
    };
    let act = |s: &Site| {
        let mut o = on_pr(s, "cleanup");
        let ws = o.workspace.as_mut().unwrap();
        let pr = ws.github.as_ref().unwrap().pr.clone().unwrap();
        ws.pr = Some(OrderPr {
            state: "merged".to_string(),
            head: pr.head,
        });
        s.gh_act(&o)
    };
    every_bend("clean", build, act, |s, case| {
        assert_eq!(s.remote_branch(BRANCH), None, "{case}");
        assert!(!s.control(1).exists(), "{case}");
    });
}

/// 放棄收尾不在動作清單上，直接叫。兩段都跑：第一段關 PR、存好（交回 `todo`），
/// 再用同一張、只把 `delete` 打開跑第二段（一天後巡查派的那張）；第一段沒存好的直接回它。
fn drop_it(o: &ProgramOrder) -> ProgramOutcome {
    let mut o = o.clone();
    let ws = o.workspace.as_mut().unwrap();
    let keep = ws.control.parent().unwrap().join("dropped/j1-1");
    ws.dropped = Some(OrderDropped {
        keep,
        since: 1,
        delete: false,
    });
    let first = tidy::run(&o, &mut |_| Ok(())).unwrap();
    let ProgramOutcome::Passed { facts, .. } = &first else {
        return first;
    };
    if facts.get(tidy::STATE) != Some(&Value::Str("todo".to_string())) {
        return first;
    }
    (o.workspace.as_mut().unwrap().dropped.as_mut().unwrap()).delete = true;
    tidy::run(&o, &mut |_| Ok(())).unwrap()
}

#[test]
fn dropping_pushes_to_the_registered_place() {
    let build = |s: &Site| {
        with_pr(s);
        std::fs::write(s.ai(1).join("late.txt"), "還沒取回\n").unwrap();
    };
    let act = |s: &Site| drop_it(&on_pr(s, tidy::ACTION));
    every_bend("drop", build, act, |s, case| {
        let late = sh_git(&s.remote, &["show", &format!("{BRANCH}:late.txt")]);
        assert_eq!(late, "還沒取回\n", "{case}");
        assert_eq!(s.hub_state().prs[0].state, "CLOSED", "{case}");
        assert!(!s.control(1).exists(), "{case}");
    });
}

/// 設定整理不了時放棄：資料檔記得的 PR 照樣先關掉。
#[test]
fn dropping_with_a_broken_setting_still_closes_the_pr() {
    // 讀得到、但整理不了的：被切走的分支也不換回，那份一個 git 指令都不下。
    let s = site("origin-drop-as-is");
    with_pr(&s);
    let o = on_pr(&s, tidy::ACTION);
    let control = s.control(1);
    sh_git(&control, &["checkout", "-q", "--detach"]);
    let at = control.join(".git/config");
    let kept = s.dir.join("kept-config");
    std::fs::rename(&at, &kept).unwrap();
    std::os::unix::fs::symlink(&kept, &at).unwrap();
    let head = control.join(".git/HEAD");
    let was = std::fs::read_to_string(&head).unwrap();
    drop_it(&o);
    assert_eq!(std::fs::read_to_string(&head).unwrap(), was);
    assert_eq!(s.hub_state().prs[0].state, "CLOSED");

    // 換成管道的：讀下去會一直等。
    let s = site("origin-drop-close");
    with_pr(&s);
    let o = on_pr(&s, tidy::ACTION);
    let at = s.control(1).join(".git/config");
    std::fs::remove_file(&at).unwrap();
    let made = Command::new("mkfifo").arg(&at).status().unwrap();
    assert!(made.success());
    let ProgramOutcome::Passed { facts, .. } = drop_it(&o) else {
        panic!("收尾一律交「過」");
    };
    let Value::Str(why) = &facts[tidy::DETAIL] else {
        panic!("{facts:?}");
    };
    assert_eq!(facts[tidy::STATE], Value::Str("stuck".to_string()));
    assert!(
        why.contains("已關掉 PR #1") && why.contains("整理不了") && why.contains("rm -rf"),
        "{why}"
    );
    assert_eq!(s.hub_state().prs[0].state, "CLOSED");
}

/// 跑檢查：照正式的走法起 `foreman program`，設定在它外層整理。
#[test]
fn checks_read_the_registered_place() {
    let build = |s: &Site| {
        s.coded(1, "pub fn a() { 1; }\n");
        main_moves(s);
    };
    let act = |s: &Site| {
        let dir = foreman::worker::message::run_dir(&s.dir.join("runs"), 1, 9);
        std::fs::create_dir_all(&dir).unwrap();
        let mut o = s.order(1, 9, "run-checks");
        o.script = Some(OrderScript {
            path: "checks/run.sh".to_string(),
            text: "#!/bin/sh\nprintf '{\"format\":1,\"total\":3,\"red\":[],\"skipped\":[]}' > \"$FOREMAN_REPORT\"\n".to_string(),
        });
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
        read_finish(&dir).unwrap().unwrap().outcome
    };
    every_bend("checks", build, act, main_was_fetched);
}

/// 剛開好、沒被動過的那份：整理一次，設定檔一個字都沒變（名單漏了 git 自己寫的項目會紅）。
#[test]
fn a_fresh_copy_loses_nothing() {
    let s = site("origin-fresh");
    assert_passed(s.act(1, 1, "open-workspace"));
    // 另一種 repo：編號用 sha256、沒有遠端（origin 就是使用者的 repo）。
    let own = s.dir.join("own");
    std::fs::create_dir_all(&own).unwrap();
    sh_git(&own, &["init", "-q", "--object-format=sha256"]);
    sh_git(&own, &["config", "user.name", "使用者"]);
    sh_git(&own, &["config", "user.email", "me@example.com"]);
    sh_git(&own, &["commit", "-q", "--allow-empty", "-m", "第一顆"]);
    let mut o = s.order(2, 1, "open-workspace");
    let p = &mut o.workspace.as_mut().unwrap().project;
    (p.path, p.remote) = (own.to_str().unwrap().to_string(), None);
    assert_passed(act_with(&o, &mut |_| Ok(())).unwrap());
    for (job, url) in [(1, &s.remote), (2, &own)] {
        let control = s.control(job);
        let file = control.join(".git/config");
        let before = std::fs::read_to_string(&file).unwrap();
        point_origin(&control, Some(url.to_str().unwrap())).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        assert_eq!(before.contains("sha256"), job == 2, "{before}");
        // 整份重寫過的也走得下去，而且只重寫一次。
        sh_git(&control, &["config", "x.y", "z"]);
        point_origin(&control, None).unwrap();
        let after = std::fs::read_to_string(&file).unwrap();
        point_origin(&control, Some(url.to_str().unwrap())).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), after);
        sh_git(&control, &["status"]);
        assert!(settings(&control).contains(&"user.name=使用者".to_string()));
    }
}

/// 留著的項目被改了值、檔多出來、上一次寫到一半留下的，都整理回剛開好的樣子；整個檔被清掉的猜不出來，停下。
#[test]
fn changed_values_and_leftovers_are_put_right() {
    let s = site("origin-values");
    s.coded(1, "pub fn a() { 1; }\n");
    let control = s.control(1);
    let git = control.join(".git");
    let was = settings(&control);
    for (key, value) in [
        ("core.bare", "true"),
        ("core.filemode", "false"),
        ("core.repositoryformatversion", "99"),
    ] {
        sh_git(
            &s.dir,
            &[
                "config",
                "--file",
                git.join("config").to_str().unwrap(),
                key,
                value,
            ],
        );
        assert_eq!(
            touched(&control).unwrap(),
            Some(git.join("config")),
            "{key}"
        );
        point_origin(&control, None).unwrap();
        assert_eq!(settings(&control), was, "{key}");
        assert_eq!(touched(&control).unwrap(), None, "{key}");
    }
    // 推的時候會執行別的程式、帶上別的帳密的，一項都不留；登記的網址之外多一個，推的時候兩邊都會推。
    for (key, value) in [
        ("credential.helper", "!touch x"),
        ("core.sshCommand", "touch x"),
        ("http.proxy", "http://x"),
        ("http.https://github.com/.extraheader", "x"),
        ("protocol.ext.allow", "always"),
        ("filter.x.smudge", "touch x"),
        ("remote.origin.url", "/elsewhere"),
    ] {
        sh_git(&control, &["config", "--add", key, value]);
        point_origin(&control, Some(s.remote.to_str().unwrap())).unwrap();
        assert_eq!(settings(&control), was, "{key}");
    }
    std::fs::write(git.join("config.worktree"), "[core]\n\tbare = true\n").unwrap();
    assert_eq!(
        touched(&control).unwrap(),
        Some(git.join("config.worktree"))
    );
    point_origin(&control, None).unwrap();
    assert!(!git.join("config.worktree").exists());

    std::fs::write(git.join("config.foreman-new"), "[a]\n\tb = c\n").unwrap();
    sh_git(&control, &["config", "x.y", "z"]);
    point_origin(&control, None).unwrap();
    assert_eq!(settings(&control), was);

    // 整個檔被清掉：猜不出原本的樣子，停下，寫得出是哪個檔。
    std::fs::write(git.join("config"), "").unwrap();
    for why in [
        point_origin(&control, None).unwrap_err(),
        touched(&control).unwrap_err(),
    ] {
        let at = git.join("config").display().to_string();
        assert!(why.contains(&at) && why.contains("不見了"), "{why}");
    }
}

/// 測試在控制程式那份裡改掉、或拿掉姓名信箱：foreman 存的每一種提交，作者都還是使用者的 repo 設的那個。
#[test]
fn commits_are_signed_by_the_owner_of_the_repo() {
    let mine = "使用者 me@example.com 使用者 me@example.com";
    let who = |repo: &Path, at: &str| {
        sh_git(repo, &["log", "-1", "--format=%an %ae %cn %ce", at])
            .trim()
            .to_string()
    };
    // 你的 repo 讀不到信箱、整個搬走：用開資料夾時存過的。
    let s = site("origin-sign-away");
    s.coded(1, "pub fn a() { 1; }\n");
    sh_git(&s.user, &["config", "user.name", "換了"]);
    sh_git(&s.user, &["config", "user.email", ""]);
    s.coded(1, "pub fn a() { 2; }\n");
    assert_eq!(who(&s.control(1), "HEAD"), mine, "信箱是空的");
    std::fs::rename(&s.user, s.dir.join("moved")).unwrap();
    std::fs::write(s.ai(1).join("src/lib.rs"), "pub fn a() { 3; }\n").unwrap();
    assert_passed(s.act(1, 5, "collect-changes"));
    assert_eq!(who(&s.control(1), "HEAD"), mine, "搬走了");

    // 改成別的、整項拿掉。
    let meddle = |control: &Path, gone: bool| {
        for key in ["user.name", "user.email"] {
            let how = if gone {
                ["config", "--unset", key]
            } else {
                ["config", key, "Test"]
            };
            sh_git(control, &how);
        }
    };
    for gone in [false, true] {
        let s = site(&format!("origin-sign-{gone}"));
        s.coded(1, "pub fn a() { 1; }\n");
        let control = s.control(1);
        meddle(&control, gone);
        // 取回。
        s.coded(1, "pub fn a() { 2; }\n");
        assert_eq!(who(&control, "HEAD"), mine, "取回");
        // 推之前壓成一顆，跟主分支往前走、合併時併進來。
        with_pr(&s);
        let squashed = sh_git(&control, &["log", "-1", "--format=%b", "HEAD"]);
        assert!(squashed.contains("壓成一顆"), "{squashed}");
        assert_eq!(who(&control, "HEAD"), mine, "壓成一顆");
        main_moves(&s);
        assert_passed(s.gh_act(&on_pr(&s, "merge")));
        assert_eq!(who(&control, "refs/foreman/carried"), mine, "併主分支");

        // 放棄時存 AI 那份還沒取回的。
        let s = site(&format!("origin-sign-drop-{gone}"));
        with_pr(&s);
        meddle(&s.control(1), gone);
        std::fs::write(s.ai(1).join("late.txt"), "還沒取回\n").unwrap();
        drop_it(&on_pr(&s, tidy::ACTION));
        sh_git(&s.remote, &["show", &format!("{BRANCH}:late.txt")]);
        assert_eq!(who(&s.remote, BRANCH), mine, "放棄");
    }
}

/// 控制程式那份整個不見、旁邊還留著跑檢查前的紀錄：新開的不照舊的還原，接著走得下去。
#[test]
fn a_new_copy_does_not_follow_the_old_note() {
    let s = site("origin-old-note");
    s.coded(1, "pub fn a() { 1; }\n");
    let control = s.control(1);
    rerun_mark::write(&control, Some("main")).unwrap();
    std::fs::remove_dir_all(&control).unwrap();
    assert_passed(s.act(1, 7, "open-workspace"));
    assert!(!rerun_mark::has_note(&control));
    assert_passed(s.act(1, 8, "open-branch"));
}

/// 檢查被砍之後照紀錄還原：設定叫 git 改看別的資料夾時，先整理好才還原，不然會還原到別處、弄丟使用者的檔。
#[test]
fn a_killed_check_is_put_back_here_not_where_the_settings_point() {
    for how in ["commondir", "worktree"] {
        let s = site(&format!("origin-undo-{how}"));
        let head = s.coded(1, "pub fn a() { 1; }\n");
        let control = s.control(1);
        let base = sh_git(&control, &["rev-parse", "refs/foreman/base"]);
        sh_git(&control, &["update-ref", REF_COLLECTED, "HEAD"]);
        rerun_mark::write(&control, Some("main")).unwrap();
        let yours = s.dir.join("yours");
        std::fs::create_dir_all(&yours).unwrap();
        std::fs::write(yours.join("README.md"), "你的檔\n").unwrap();
        std::fs::write(yours.join("new.txt"), "你的檔\n").unwrap();
        if how == "commondir" {
            let common = s.dir.join("common");
            let copied = Command::new("cp")
                .arg("-r")
                .args([&control.join(".git"), &common])
                .status();
            assert!(copied.unwrap().success());
            sh_git(&control, &["update-ref", REF_COLLECTED, base.trim()]);
            std::fs::write(control.join(".git/commondir"), common.to_str().unwrap()).unwrap();
        } else {
            sh_git(&control, &["update-ref", "HEAD", base.trim()]);
            sh_git(
                &control,
                &["config", "core.worktree", yours.to_str().unwrap()],
            );
        }
        // 剛跑完那一步先不還原、紀錄留著；下一次開頭才還原。
        let why = rerun_mark::put_back(&control).unwrap_err();
        assert!(why.contains("設定被改了"), "{how}：{why}");
        let file = if how == "commondir" {
            "/commondir）"
        } else {
            "/config）"
        };
        assert!(why.contains(file), "{how}：{why}");
        assert!(rerun_mark::has_note(&control), "{how}");
        assert_eq!(rerun_mark::undo(&control).unwrap(), None, "{how}");
        for name in ["HEAD", REF_AI_HEAD, REF_COLLECTED] {
            let at = sh_git(&control, &["rev-parse", name]);
            assert_eq!(at.trim(), head, "{how}：{name}");
        }
        assert_eq!(workspace_common::files(&yours).len(), 2, "{how}");
        let yours = std::fs::read_to_string(yours.join("README.md")).unwrap();
        assert_eq!(yours, "你的檔\n", "{how}");
    }
}

/// 那份或它的 `.git` 換成捷徑：順著整理會改到別人的 repo，所以停下、那邊一個字都沒變。
#[test]
fn a_linked_folder_is_not_followed() {
    for inner in ["", ".git"] {
        let s = site(&format!("origin-linked{inner}"));
        assert_passed(s.act(1, 1, "open-workspace"));
        let at = if inner.is_empty() {
            s.control(1)
        } else {
            s.control(1).join(inner)
        };
        std::fs::rename(&at, s.dir.join("aside")).unwrap();
        std::os::unix::fs::symlink(s.user.join(inner), &at).unwrap();
        let before = std::fs::read_to_string(s.user.join(".git/config")).unwrap();
        let why = broken(s.act(1, 2, "open-workspace"));
        assert!(
            why.contains("整理不了") && why.contains("不是資料夾"),
            "{why}"
        );
        let after = std::fs::read_to_string(s.user.join(".git/config")).unwrap();
        assert_eq!(after, before);
    }
}
