//! 按了〔合併〕、主分支又往前走、GitHub 又沒開機器：合併那格把主分支併進來之後，在這台電腦整套檢查一次，過了自己合，
//! 沒過或結果不能信就停下、一次都不合。
//!
//! 邊界：直接叫合併那格的函式（`merge::run`），git、檢查腳本、假 GitHub 都是真的在跑；`the_real_program_…` 與收不光那段
//! 起真的 `foreman program`。新的一版沒開機器，要等它推上去才設得了：直接叫的在 `merge:pushed` 那一步設，起真的程式的由另一條
//! 執行緒盯著假遠端設。保護不到：巡查怎麼組派工單、怎麼存結果（`github_flow.rs`、`watch_tick.rs`）；各種留法的背景程式（`checks_leftovers.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::github::merge;
use foreman::engine::program::message::{
    FORMAT, FlakyBefore, ProgramFinish, ProgramOrder, ProgramOutcome, RETRY_FILE, read_finish,
    write_finish, write_order,
};
use foreman::engine::program::workspace::rerun_mark::RERUN_FILE;
use foreman::engine::program::{BackgroundDone, Watched};
use foreman::github::fake;
use foreman::guard::prints::{Spot, Watch};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use workspace_common::no_machine::{Desk, Scene};
use workspace_common::unit::{self, CAPPED, ESCAPE_UP};
use workspace_common::{Site, assert_passed, broken, failed, now_ms, pr_of, sh_git, site};

const BRANCH: &str = "foreman/1217-1";
const SCRIPT: &str = "scripts/checks.sh";

/// 登記的檢查腳本：第幾次跑記進 `runs/n`、拿到的登入位置記進 `runs/gh`，有 `runs/do-<n>` 照它做，沒有照 `runs/do`。
/// `rep <共幾個> <紅的>` 寫回報。
const CHECKS: &str = r#"#!/bin/sh
D=$(cd "$(dirname "$FOREMAN_REPORT")/.." && pwd)
n=$(($(cat "$D/n" 2> /dev/null || echo 0) + 1))
echo $n > "$D/n"
echo "$GH_CONFIG_DIR" >> "$D/gh"
rep() { printf '{"format":1,"total":%s,"red":[%s],"skipped":[]}' "$1" "$2" > "$FOREMAN_REPORT"; }
if [ -e "$D/do-$n" ]; then . "$D/do-$n"; else . "$D/do"; fi
"#;
const GOOD: &str = "rep 3";
const RED: &str = "echo 哪裡錯了; rep 3 '\"a::b\"'; exit 1";
/// 測試裡存提交用的 git。
const GIT: &str = "git -c user.name=t -c user.email=t@example.com";

struct Rig {
    d: Desk,
}

/// 做到你按〔合併〕：PR 開好，登記的腳本在主分支上。`edit` 是這件工作另外改的。還沒動主分支。
fn pressed(name: &str, edit: fn(&Path)) -> Rig {
    let site = site(&format!("rerun-{name}"));
    let old: &[u8] = b"on: push\n";
    site.on_main(
        "script",
        &[
            (SCRIPT, Some(CHECKS.as_bytes())),
            (".github/workflows/ci.yml", Some(old)),
        ],
    );
    site.opened(1);
    std::fs::write(site.ai(1).join("src/lib.rs"), "pub fn a() { 1; }\n").unwrap();
    edit(&site.ai(1));
    assert_passed(site.act(1, 3, "collect-changes"));
    assert_passed(site.gh_act(&site.gh_order(1, 4, "push-branch", None, &[])));
    let pr = pr_of(&site.gh_act(&site.gh_order(1, 5, "open-pr", None, &[])));
    std::fs::create_dir_all(site.dir.join("runs")).unwrap();
    let rig = Rig {
        d: Desk {
            site,
            pr,
            run: 5,
            local: None,
            checks: Some(SCRIPT.to_string()),
        },
    };
    rig.plan(&[GOOD]);
    rig
}

/// 同上，而且主分支已經往前走。
fn moved(name: &str) -> Rig {
    let r = pressed(name, |_| {});
    r.main_moves("news");
    r
}

impl Rig {
    fn runs(&self) -> PathBuf {
        self.d.site.dir.join("runs")
    }

    fn control(&self) -> PathBuf {
        self.d.site.control(1)
    }

    /// 接下來每一次跑腳本做什麼：最後一段一直用，前面的各用一次（從現在起算）。
    fn plan(&self, steps: &[&str]) {
        let (last, first) = steps.split_last().unwrap();
        let from = self.ran();
        for (i, text) in first.iter().enumerate() {
            std::fs::write(self.runs().join(format!("do-{}", from + i + 1)), text).unwrap();
        }
        std::fs::write(self.runs().join("do"), last).unwrap();
    }

    /// 腳本跑過幾次。
    fn ran(&self) -> usize {
        let text = std::fs::read_to_string(self.runs().join("n"));
        text.map_or(0, |t| t.trim().parse().unwrap())
    }

    fn main_moves(&self, tag: &str) -> String {
        let file = format!("{tag}.txt");
        self.d.site.on_main(tag, &[(&file, Some(b"x\n"))])
    }

    fn order(&mut self) -> ProgramOrder {
        self.d.order("merge", false)
    }

    /// 盯著控制程式那份的 git 設定與 AI 那份的 `.claude/`。
    fn watch(&self) -> Watch {
        let spot = |path: PathBuf| Spot {
            path,
            committed_ok: false,
            settings: false,
        };
        Watch {
            spots: vec![
                spot(self.control().join(".git/config")),
                spot(self.d.site.ai(1).join(".claude")),
            ],
            ..Watch::default()
        }
    }

    /// 叫合併那格，結果照正式的寫進執行資料夾。`mark` 回錯就是被砍，不寫結果。
    fn act_with(
        &self,
        order: &ProgramOrder,
        mark: &mut dyn FnMut(&Rig, &str) -> Result<(), String>,
    ) -> Result<BackgroundDone, String> {
        let done = merge::run(order, &mut |m| {
            if m == "merge:pushed" {
                no_machine_for(&self.d.site, &self.d.site.remote_branch(BRANCH).unwrap());
            }
            mark(self, m)
        })?;
        let said = done.clone();
        let finish = ProgramFinish {
            format: FORMAT,
            run: order.run,
            outcome: said.outcome,
            report: said.report,
            checks: said.checks,
            probe: None,
            changed: said.watched.changed,
            compared: said.watched.compared,
        };
        write_finish(order.dir.as_ref().unwrap(), &finish).unwrap();
        Ok(done)
    }

    fn act(&mut self) -> BackgroundDone {
        let order = self.order();
        self.act_with(&order, &mut |_, _| Ok(())).unwrap()
    }

    /// 按〔放行重跑〕：真的又跑了一次、合進去。
    fn goes_on(&mut self, case: &str) {
        self.plan(&[GOOD]);
        let before = self.ran();
        let done = self.act();
        assert_eq!(pr_of(&done.outcome).state, "merged", "{case}");
        assert_eq!((self.d.merges(), self.ran()), (1, before + 1), "{case}");
    }

    fn comments(&self) -> Vec<String> {
        self.d.site.hub_state().prs[0].comments.clone()
    }

    fn off_main(&self) -> String {
        self.d.site.remote_branch("main").unwrap()
    }
}

fn no_machine_for(site: &Site, head: &str) {
    let scene = Scene::whole(head);
    site.hub_set(|st| {
        st.faults.rows.insert(head.to_string(), json!(scene.rows));
        st.faults.api = scene.api;
    });
}

/// 每一列一個場地，一起跑。場地在測試自己的執行緒先建好（`scratch` 的規矩）。
fn each<T: Sync>(rows: &[T], build: impl Fn(&T) -> Rig, f: impl Fn(&T, &mut Rig) + Sync) {
    let mut rigs: Vec<Rig> = rows.iter().map(build).collect();
    std::thread::scope(|s| {
        for (row, rig) in rows.iter().zip(&mut rigs) {
            s.spawn(|| f(row, rig));
        }
    });
}

#[test]
fn a_moved_main_is_checked_here_and_merged() {
    each(
        &[false, true],
        |again| moved(&format!("ok-{again}")),
        |again, r| {
            let order = r.order();
            let mut left = *again;
            // 上一輪斷線留下的「重試中」，開跑前要拿掉：跑很久，畫面會一直掛著舊的那句。
            let retry = order.dir.as_ref().unwrap().join(RETRY_FILE);
            let done = r.act_with(&order, &mut |r, m| {
                match m {
                    "ci:looked" => std::fs::write(&retry, "{}").unwrap(),
                    "checks:first" => assert!(!retry.exists(), "還掛著重試中"),
                    _ => {}
                }
                if m == "checks:first" && std::mem::take(&mut left) {
                    r.main_moves("again");
                }
                Ok(())
            });
            let done = done.unwrap();
            let pr = pr_of(&done.outcome);
            assert_eq!((pr.state.as_str(), pr.carried), ("merged", true));
            let times = if *again { 2 } else { 1 };
            assert_eq!((r.ran(), r.d.merges()), (times, 1), "主分支動一次檢查一次");
            let said = r.comments();
            assert_eq!(said.len(), 1, "{said:?}");
            assert!(
                said[0].contains(&format!("- 這一版：{}\n", pr.head)),
                "{said:?}"
            );
            assert!(
                said[0].contains("共 3 個，過 3 個，跳過 0 個；"),
                "{said:?}"
            );
            // 交回的是最後一次的結果；測試只拿得到誘餌登入。
            let checks = done.checks.unwrap();
            assert_eq!((checks.head, checks.full), (pr.head, true));
            assert_eq!(done.report.unwrap().total, 3);
            let decoy = order.dir.unwrap().join(foreman::worker::decoy::DIR);
            let gh = std::fs::read_to_string(r.runs().join("gh")).unwrap();
            assert!(gh.lines().all(|l| Path::new(l) == decoy), "{gh}");
        },
    );
}

/// 每一種停下：不合、不留言、說得出是哪一種；結果不算的不帶檢查結果；再按一次真的重跑、走得下去。
#[test]
fn every_stop_never_merges() {
    struct Row {
        name: &'static str,
        steps: Vec<String>,
        /// 之前不穩過 `a::b`。
        flaky: bool,
        /// 第一次跑腳本時主分支又動。
        again: bool,
        /// 只給跑腳本幾秒。
        short: bool,
        part: &'static str,
        /// 帶檢查結果。
        result: bool,
    }
    let row = |name, steps: &[&str], part, result| Row {
        name,
        steps: steps.iter().map(|s| (*s).to_string()).collect(),
        flaky: false,
        again: false,
        short: name.starts_with("late"),
        part,
        result,
    };
    let commit = format!("echo x >> README.md; {GIT} commit -qam x");
    let slow = "sleep 60";
    let again = "這件工作第二次時好時壞";
    let rows = [
        row(
            "red",
            &[RED],
            "檢查沒過：1 個紅（單獨重跑還是紅）：a::b。",
            true,
        ),
        row(
            "silent",
            &["echo 編譯不過; exit 1"],
            "檢查腳本沒寫出看得懂的回報",
            false,
        ),
        Row {
            flaky: true,
            ..row("flaky-before", &[RED, GOOD], again, true)
        },
        Row {
            again: true,
            ..row("flaky-twice", &[RED, GOOD, RED, GOOD], again, true)
        },
        row("empty", &["rep 0"], "一個測試都沒跑到", true),
        row("late", &[slow], "時間上限還沒跑完", false),
        row(
            "config",
            &["git config a.b c; rep 3"],
            ".git/config（內容變了）",
            false,
        ),
        row(
            "commit",
            &[&format!("{commit}; rep 3")],
            "換了一顆提交",
            false,
        ),
        row(
            "file",
            &["echo x >> README.md; rep 3"],
            "改了已追蹤的檔，這次結果不算：README.md",
            false,
        ),
        row(
            "late-commit",
            &[&format!("{commit}; {slow}")],
            "時間上限還沒跑完",
            false,
        ),
        // 前一次過的結果不能帶回去：帶了，再按一次會不檢查就合。
        Row {
            again: true,
            ..row("late-second", &[GOOD, slow], "時間上限還沒跑完", false)
        },
    ];
    each(
        &rows,
        |row| moved(row.name),
        |row, r| {
            let name = row.name;
            r.plan(&row.steps.iter().map(String::as_str).collect::<Vec<_>>());
            let mut order = r.order();
            order.watch = Some(r.watch());
            if row.flaky {
                order.flaky_before = vec![FlakyBefore {
                    name: "a::b".to_string(),
                    first_red: "上次紅的樣子".to_string(),
                }];
            }
            if row.short {
                // 要留夠時間走到跑腳本那一步：機器忙時前面的 git 也要一兩秒。
                order.deadline = Some(now_ms() + 60_000 + 8_000);
            }
            let mut left = row.again;
            let done = r.act_with(&order, &mut |r, m| {
                if m == "checks:first" && std::mem::take(&mut left) {
                    r.main_moves("again");
                }
                Ok(())
            });
            let done = done.unwrap();
            let why = broken(done.outcome);
            assert!(
                why.starts_with("PR #1 沒有合併：GitHub 沒有開機器檢查，把主分支併進來的那一版（"),
                "{name}：{why}"
            );
            assert!(why.contains(row.part), "{name}：{why}");
            let fix = matches!(name, "red" | "silent");
            assert_eq!(
                why.contains("按〔送回去修〕，寫上哪個測試沒過"),
                fix,
                "{name}：{why}"
            );
            let odd = !fix && name != "config" && row.part != "時間上限還沒跑完";
            assert_eq!(why.contains("要按兩次"), odd, "{name}：{why}");
            assert_eq!((r.d.merges(), r.comments().len()), (0, 0), "{name}");
            assert_eq!(done.report.is_some(), row.result, "{name}");
            assert_eq!(done.checks.is_some(), row.result, "{name}");
            let watched = Watched {
                changed: done.watched.changed.clone(),
                compared: true,
            };
            assert_eq!(done.watched, watched, "{name}：沒寫比過了");
            assert_eq!(done.watched.changed.is_some(), name == "config", "{name}");
            r.goes_on(name);
        },
    );
}

/// 測試把控制程式那份切到別條：停下、換回來；之後主分支又動也推不進遠端的主分支。
#[test]
fn a_script_that_switches_branch_never_reaches_main() {
    let main = "git checkout -q -B main origin/main";
    let commit = format!("{main}; echo x >> README.md; {GIT} commit -qam x");
    let rows = [
        ("main", main),
        ("commit", commit.as_str()),
        ("new", "git checkout -q -b mine"),
        ("detach", "git checkout -q --detach"),
    ];
    let branches = |r: &Rig| {
        sh_git(
            &r.d.site.remote,
            &["for-each-ref", "--format=%(refname:short)"],
        )
    };
    let subjects = |r: &Rig| sh_git(&r.d.site.remote, &["log", "--format=%s", "main"]);
    each(
        &rows,
        |(name, _)| moved(&format!("switch-{name}")),
        |(name, body), r| {
            r.plan(&[&format!("{body}; rep 3")]);
            let done = r.act();
            let why = broken(done.outcome);
            assert!(why.contains("這次結果不算"), "{name}：{why}");
            assert!(done.report.is_none() && done.checks.is_none(), "{name}");
            let last = r.main_moves("again");
            assert_eq!(r.off_main(), last);
            r.goes_on(name);
            let said = subjects(r);
            assert_eq!(
                said.lines().count(),
                5,
                "{name}：主分支多了別的提交：{said}"
            );
            assert_eq!(branches(r), format!("{BRANCH}\nmain\n"), "{name}");
        },
    );
    // 換回之前被砍：下一次照記號換回去，重新檢查、合進去。主分支又動過的也一樣。
    let stay = format!("echo x >> README.md; {GIT} commit -qam x");
    each(
        &[
            (&stay, false),
            (&stay, true),
            (&commit, false),
            (&commit, true),
        ],
        |(body, again)| moved(&format!("killed-{}-{again}", body.len())),
        |(body, again), r| {
            r.plan(&[&format!("{body}; rep 3")]);
            let order = r.order();
            let killed = r.act_with(&order, &mut |_, m| match m {
                "checks:first" => Err("被砍了".to_string()),
                _ => Ok(()),
            });
            assert!(killed.is_err());
            if *again {
                r.main_moves("again");
            }
            r.goes_on(body);
            assert!(!r.control().join(".git").join(RERUN_FILE).exists());
            assert_eq!(branches(r), format!("{BRANCH}\nmain\n"));
        },
    );
    // 沒被砍、正常停下之後，有人在控制程式那份存了提交：不默默換掉，停下。
    let mut r = moved("by-hand");
    r.plan(&[RED, RED, GOOD]);
    broken(r.act().outcome);
    sh_git(&r.control(), &["commit", "-q", "--allow-empty", "-m", "x"]);
    assert!(broken(r.act().outcome).contains("跟控制程式那份不一樣"));
    // 記號是舊的（AI 又交過新的）不照它換，也不會推錯：認分支擋下。主分支有沒有再動走的是兩道不同的檢查。
    each(
        &[true, false],
        |again| moved(&format!("switch-kill-{again}")),
        |again, r| {
            r.plan(&[&format!("{commit}; rep 3")]);
            let order = r.order();
            let killed = r.act_with(&order, &mut |_, m| match m {
                "checks:first" => Err("被砍了".to_string()),
                _ => Ok(()),
            });
            assert!(killed.is_err());
            let note = r.control().join(".git").join(RERUN_FILE);
            let text = std::fs::read_to_string(&note).unwrap();
            let mut lines: Vec<&str> = text.lines().collect();
            lines[2] = "別的";
            std::fs::write(&note, lines.join("\n")).unwrap();
            if *again {
                r.main_moves("again");
            }
            let (last, ran) = (r.off_main(), r.ran());
            let why = broken(r.act().outcome);
            assert!(why.contains("沒有切在工作分支上（現在切在 main）"), "{why}");
            assert_eq!((r.off_main(), r.ran()), (last, ran), "推進主分支或又跑了");
            assert_eq!(branches(r), format!("{BRANCH}\nmain\n"));
            // 照訊息切回去就走得下去。
            sh_git(&r.control(), &["checkout", "-q", "-f", BRANCH]);
            r.goes_on("切回去");
        },
    );
}

/// 不該在這台電腦檢查的：腳本一次都沒跑、不合、不叫人自己去合一份沒檢查過的。
#[test]
fn what_must_not_run_here_never_runs() {
    let script = |ai: &Path| {
        let path = ai.join(SCRIPT);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{text}# 改過\n")).unwrap();
    };
    let github = |ai: &Path| std::fs::write(ai.join(".github/workflows/ci.yml"), "x\n").unwrap();
    type Edit = fn(&Path);
    let rows: [(&str, Edit, &str); 5] = [
        (
            "script",
            script,
            "這次改到登記的檢查腳本（scripts/checks.sh）",
        ),
        (
            "github",
            github,
            "這次改到 GitHub 的檢查設定（.github/workflows/ci.yml）",
        ),
        (
            "blocked",
            |_| {},
            "這一版還沒在這台電腦檢查過，但 GitHub 不讓這張 PR 合（狀態 BLOCKED",
        ),
        (
            "blocked-green",
            |_| {},
            "這一版還沒在這台電腦檢查過，但 GitHub 不讓這張 PR 合（狀態 BLOCKED",
        ),
        ("theirs", |_| {}, "這一版是別人推的"),
    ];
    each(
        &rows,
        |(name, edit, _)| pressed(name, *edit),
        |(name, _, part), r| {
            let mut order;
            if *name == "theirs" {
                let head = r.d.site.push_other(BRANCH, "other.txt");
                no_machine_for(&r.d.site, &head);
                order = r.order();
                let github = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
                github.approved = vec![head];
            } else {
                r.main_moves("news");
                order = r.order();
            }
            if name.starts_with("blocked") {
                r.d.site
                    .hub_set(|st| st.faults.merge_state = vec!["BLOCKED".to_string()]);
            }
            let done = r.act_with(&order, &mut |r, m| {
                if m == "merge:pushed" && *name == "blocked-green" {
                    let head = r.d.site.remote_branch(BRANCH).unwrap();
                    let scene = Scene::last_only(&head);
                    r.d.site.hub_set(|st| {
                        st.faults.rows.insert(head, json!(scene.rows));
                        st.faults.api = scene.api;
                    });
                }
                Ok(())
            });
            let why = broken(done.unwrap().outcome);
            assert!(why.contains(part), "{name}：{why}");
            assert!(!why.contains("自己在 GitHub 上合併"), "{name}：{why}");
            assert_eq!(
                (r.ran(), r.d.merges(), r.comments().len()),
                (0, 0, 0),
                "{name}"
            );
        },
    );
}

/// 檢查到一半，GitHub 自己有結果了：照 GitHub 的，不看這台電腦的。
#[test]
fn github_answering_midway_wins() {
    each(
        &[fake::Ci::Red, fake::Ci::Green],
        |ci| moved(&format!("midway-{ci:?}")),
        |ci, r| {
            let order = r.order();
            let done = r.act_with(&order, &mut |r, m| {
                if m == "checks:first" {
                    let head = r.d.site.remote_branch(BRANCH).unwrap();
                    r.d.site.hub_set(|st| {
                        st.faults.rows.remove(&head);
                        st.faults.ci.insert(head, *ci);
                    });
                }
                Ok(())
            });
            let o = done.unwrap().outcome;
            if *ci == fake::Ci::Red {
                assert!(failed(o).contains("檢查沒過"));
                assert_eq!(r.d.merges(), 0);
            } else {
                assert_eq!(pr_of(&o).state, "merged");
            }
            assert!(r.comments().is_empty(), "GitHub 有結果就不寫這台電腦的");
        },
    );
}

/// 起真的 `foreman program` 跑完一次。新的一版推上去之前假 GitHub 說在跑，推上去之後才說沒開機器。
fn real(r: &Rig, order: &ProgramOrder, start: impl FnOnce(&Path)) -> ProgramFinish {
    let dir = order.dir.as_deref().unwrap();
    write_order(dir, order).unwrap();
    let old = r.d.site.remote_branch(BRANCH).unwrap();
    r.d.site
        .hub_set(|st| st.faults.ci_default = fake::Ci::Running);
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                let now = r.d.site.remote_branch(BRANCH).unwrap();
                if now != old {
                    return no_machine_for(&r.d.site, &now);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        start(dir);
        done.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    read_finish(dir).unwrap().expect("沒寫結果檔")
}

fn plainly(dir: &Path) {
    let ran = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .arg("program")
        .arg(dir)
        // 測試由工作裡的 AI 跑時環境有工作記號，留著它會拒絕。
        .env_remove("FOREMAN_JOB")
        .env_remove("FOREMAN_RUN")
        .status();
    assert!(ran.unwrap().success());
}

/// 真的程式只在重跑測試那一段比盯著的檔：平常的合併、主分支帶進來的改動都不算有變；測試改了 git 設定才停，再按一次會重新檢查。
#[test]
fn the_real_program_watches_only_the_rerun() {
    each(
        &["plain", "claude", "config"],
        |name| pressed(&format!("real-{name}"), |_| {}),
        |name, r| {
            let mut order = r.order();
            order.watch = Some(r.watch());
            if *name == "plain" {
                r.d.site.hub_set(|st| {
                    st.faults.ci.insert(r.d.pr.head.clone(), fake::Ci::Green);
                });
                let f = real(r, &order, plainly);
                assert_eq!(pr_of(&f.outcome).state, "merged");
                assert_eq!((f.changed, r.ran()), (None, 0));
                return;
            }
            r.d.site
                .on_main("claude", &[(".claude/settings.json", Some(b"{}\n"))]);
            if *name == "config" {
                r.plan(&["git config a.b c; rep 3", GOOD]);
                let f = real(r, &order, plainly);
                assert!(f.changed.is_some() && f.compared, "{f:?}");
                assert!(f.report.is_none() && f.checks.is_none(), "{f:?}");
                let why = broken(f.outcome);
                assert!(why.contains(".git/config（內容變了）"), "{why}");
                assert_eq!(r.d.merges(), 0);
                order = r.order();
                order.watch = Some(r.watch());
            }
            let before = r.ran();
            let f = real(r, &order, plainly);
            assert_eq!(pr_of(&f.outcome).state, "merged", "{name}");
            assert_eq!((f.changed, r.ran()), (None, before + 1), "{name}");
            assert!(r.d.site.ai(1).join(".claude/settings.json").exists());
        },
    );
}

/// 留言、合併的那一刻，腳本留下的程式已經不在：它自己盯著假 GitHub，看到就寫「我還在」。收不光的停下。
#[test]
fn nothing_the_script_left_sees_the_merge() {
    let mut r = moved("left");
    let hub = r.d.site.hub().display().to_string();
    r.plan(&[&format!(
        r#"(: > "$D/up"; until grep -qE '(commented|merged) 1' '{hub}'; do sleep 0.02; done; : > "$D/alive") < /dev/null > /dev/null 2>&1 &
echo $! > "$D/left"
until [ -e "$D/up" ]; do sleep 0.02; done
rep 3"#
    )]);
    assert_eq!(pr_of(&r.act().outcome).state, "merged");
    std::thread::sleep(Duration::from_millis(200));
    let pid = std::fs::read_to_string(r.runs().join("left")).unwrap();
    let alive = r.runs().join("alive").exists();
    let _ = Command::new("kill")
        .args(["-KILL", pid.trim()])
        .stderr(std::process::Stdio::null())
        .status();
    assert!(!alive, "合併的時候腳本留下的程式還在");

    let mut r = moved("stuck");
    r.plan(&[&format!("git checkout -q -b mine\n{ESCAPE_UP}\nrep 3")]);
    let mut order = r.order();
    order.watch = Some(r.watch());
    let home = r.runs().display().to_string();
    let path = std::env::var("PATH").unwrap();
    let f = real(&r, &order, |dir| {
        let o = unit::run(dir, "", &[("HOME", &home), ("PATH", &path)]);
        assert!(o.status.success(), "{o:?}");
    });
    assert!(f.report.is_none() && f.checks.is_none(), "{f:?}");
    let why = broken(f.outcome);
    assert!(why.contains("檢查腳本留下的程式收不掉"), "{why}");
    assert!(why.contains("才按〔送回去修〕"), "{why}");
    // 收不光也要照樣比盯著的檔、換回工作分支，不能當場丟出去。
    assert!(f.compared, "沒寫比過了");
    assert_eq!(
        sh_git(&r.control(), &["branch", "--show-current"]),
        format!("{BRANCH}\n")
    );
    assert_eq!((r.ran(), r.d.merges(), r.comments().len()), (1, 0, 0));
}

/// 重跑時吃爆記憶體：原因第一句是記憶體，後面照樣說得出怎麼往下走。又改了盯著的檔的、
/// 檢查過了之後才因為 PR 被關停下的，原因是那一個，不提記憶體。
#[test]
fn eating_all_the_memory_in_the_rerun_is_said_first() {
    each(
        &["eat", "eat-config", "eat-closed"],
        |name| moved(name),
        |name, r| {
            let hub = r.d.site.hub().display().to_string();
            let (then, says) = match *name {
                "eat" => (RED.to_string(), "檢查沒過"),
                "eat-config" => (
                    "git config a.b c; rep 3".to_string(),
                    ".git/config（內容變了）",
                ),
                _ => (
                    format!(r#"rep 3; sed -i 's/"state": "OPEN"/"state": "CLOSED"/' '{hub}'"#),
                    "在 GitHub 上被關掉了",
                ),
            };
            r.plan(&[&format!("{CAPPED}\ntail /dev/zero; {then}")]);
            let mut order = r.order();
            order.watch = Some(r.watch());
            let home = r.runs().display().to_string();
            let path = std::env::var("PATH").unwrap();
            let f = real(r, &order, |dir| {
                let env = [("HOME", home.as_str()), ("PATH", path.as_str())];
                let o = unit::run_with(dir, "", &env, &["MemoryMax=256M"]);
                assert!(o.status.success(), "{o:?}");
            });
            let why = broken(f.outcome);
            assert!(why.contains(says), "{name}：{why}");
            if *name == "eat" {
                assert!(why.starts_with("跑的時候用掉超過 268 MB 記憶體"), "{why}");
                assert!(why.contains("按〔放行重跑〕"), "{why}");
            } else {
                assert!(!why.contains("記憶體"), "{name}：{why}");
            }
            assert_eq!(r.ran(), if *name == "eat" { 2 } else { 1 }, "{name}");
            assert_eq!(r.d.merges(), 0);
        },
    );
}

/// 每個小步驟各砍一次、換執行編號重來：合併一次、留言一則。
#[test]
fn a_kill_at_every_step_merges_once() {
    let mut steps = Vec::new();
    let mut r = moved("kill-list");
    let order = r.order();
    let done = r.act_with(&order, &mut |_, m| {
        steps.push(m.to_string());
        Ok(())
    });
    assert_eq!(pr_of(&done.unwrap().outcome).state, "merged");
    for want in [
        "merge:pushed",
        "checks:first",
        "merge:rerun",
        "ci:commented",
        "merge:merged",
    ] {
        assert!(steps.iter().any(|s| s == want), "沒走到 {want}：{steps:?}");
    }
    let all: Vec<usize> = (1..=steps.len()).collect();
    for some in all.chunks(8) {
        each(
            some,
            |k| moved(&format!("kill-{k}")),
            |k, r| {
                let (order, mut n) = (r.order(), 0);
                let killed = r.act_with(&order, &mut |_, _| {
                    n += 1;
                    if n == *k {
                        Err("被砍了".to_string())
                    } else {
                        Ok(())
                    }
                });
                assert!(killed.is_err(), "第 {k} 步沒砍到");
                let what = format!("第 {k} 步（{}）", steps[k - 1]);
                assert_eq!(pr_of(&r.act().outcome).state, "merged", "{what}");
                assert_eq!((r.d.merges(), r.comments().len()), (1, 1), "{what}");
            },
        );
    }

    // 檢查途中被砍、盯著的檔又被改過：重來先停下、不跑；再按一次不重報。
    let mut r = moved("kill-touched");
    r.plan(&["git config a.b c; rep 3", GOOD]);
    let mut order = r.order();
    order.watch = Some(r.watch());
    let began = Instant::now();
    let killed = r.act_with(&order, &mut |_, m| match m {
        "checks:first" => Err("被砍了".to_string()),
        _ => Ok(()),
    });
    assert!(killed.is_err() && began.elapsed() < Duration::from_secs(60));
    let mut order = r.order();
    order.watch = Some(r.watch());
    let done = r.act_with(&order, &mut |_, _| Ok(())).unwrap();
    assert!(done.watched.changed.is_some() && done.watched.compared);
    let why = broken(done.outcome);
    assert!(why.contains(".git/config（內容變了）"), "{why}");
    assert_eq!((r.ran(), r.d.merges()), (1, 0));
    let mut order = r.order();
    order.watch = Some(r.watch());
    let done = r.act_with(&order, &mut |_, _| Ok(())).unwrap();
    assert!(
        matches!(done.outcome, ProgramOutcome::Passed { .. }),
        "{done:?}"
    );
    assert_eq!((r.ran(), r.d.merges()), (2, 1));
}
