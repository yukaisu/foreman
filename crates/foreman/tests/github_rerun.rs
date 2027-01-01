//! 按了〔合併〕、主分支又往前走、GitHub 又沒開機器：合併那格把主分支併進來之後，在這台電腦整套檢查一次，過了自己合，
//! 沒過就交回「不過」（照步驟表退到 AI），結果不能信就停下，兩種都一次都不合。
//!
//! 邊界：直接叫合併那格的函式（`merge::run`），git、檢查腳本、假 GitHub 都是真的在跑；`the_real_program_…` 與收不光那段
//! 起真的 `foreman program`。新的一版沒開機器，要等它推上去才設得了：直接叫的在 `merge:pushed` 那一步設，起真的程式的由另一條
//! 執行緒盯著假遠端設。保護不到：巡查怎麼組派工單、怎麼存結果（`github_flow.rs`、`watch_tick.rs`）；各種留法的背景程式（`checks_leftovers.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod lock_common;
mod workspace_common;

use foreman::engine::program::github::merge;
use foreman::engine::program::message::{
    FORMAT, FlakyBefore, ProgramFinish, ProgramOrder, ProgramOutcome, RETRY_FILE, read_finish,
    write_finish, write_order,
};
use foreman::engine::program::workspace::rerun_mark::{self, RERUN_FILE, note_of};
use foreman::engine::program::{BackgroundDone, Watched};
use foreman::github::fake;
use foreman::guard::prints::{Spot, Watch};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use workspace_common::no_machine::{Desk, Scene};
use workspace_common::unit::{self, CAPPED, EAT, ESCAPE_UP};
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
            local_red: None,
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
            ci: said.ci,
            changed: said.watched.changed,
            compared: said.watched.compared,
            judged: None,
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

/// 重跑檢查跑到一半被強制停掉：紀錄已經記了，測試做完 `body`，沒有人還原。
/// 不讓 `mark` 回錯來假裝：那樣 `go` 會先還原，再把錯丟出來。真的砍掉程序的在 `run_checks.rs`。
fn killed(r: &mut Rig, body: &str) {
    let order = r.order();
    let stopped = r.act_with(&order, &mut |_, m| match m {
        "checks:reset" => Err("被砍了".to_string()),
        _ => Ok(()),
    });
    assert!(stopped.is_err());
    rerun_mark::write(&r.control(), Some("main")).unwrap();
    let did = Command::new("bash")
        .args(["-c", body])
        .current_dir(r.control())
        .status()
        .unwrap();
    assert!(did.success(), "{body}");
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
            // 重跑不記名單（`None`），不是「什麼都沒留」（`Some([])`）：名單照跑檢查那格那次的算。
            assert_eq!(checks.left, None, "合併那格的重跑記下了名單");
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
            assert!(!why.contains("不要改檢查腳本"), "{name}：{why}");
            let odd = name != "config" && row.part != "時間上限還沒跑完";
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

/// 派工單帶了本機檢查的鎖檔、別人一直握著：排到這一格的截止時間前 1 分鐘還沒輪到就停下，說是排隊沒排到、腳本沒起，
/// 不合、不留言；別人放開後再按〔放行重跑〕走得下去。拿掉 `full_or_err` 排隊那段的截止時間，這裡會一直等。
#[test]
fn a_rerun_that_never_gets_the_local_checks_turn_stops_without_running() {
    let mut r = moved("queue-late");
    let lock = r.d.site.dir.join("checks.lock");
    let holder = lock_common::Holder::sleeping(&lock);
    let mut order = r.order();
    order.checks_lock = Some(lock);
    // 跟 `every_stop_never_merges` 的 late 一樣：截止前 1 分鐘收手，留 8 秒給前面的 git 與排隊。
    order.deadline = Some(now_ms() + 60_000 + 8_000);
    let done = r.act_with(&order, &mut |_, _| Ok(())).unwrap();
    let why = broken(done.outcome);
    assert!(
        why.contains("排隊等本機檢查到了合併那格的時限，檢查沒有跑"),
        "{why}"
    );
    assert_eq!(r.ran(), 0, "沒排到還起了腳本");
    assert_eq!((r.d.merges(), r.comments().len()), (0, 0));
    assert!(done.checks.is_none() && done.report.is_none());
    drop(holder);
    r.goes_on("queue-late");
}

/// 沒過、腳本沒交出結果：交回「不過」，不停、不合、不留言，帶著檢查的那一版與結果。沒過之後主分支又動了，
/// 先併新的再檢查一次、只多一次；併進主分支的那一版才寫「也可能是主分支自己壞的」。
#[test]
fn a_red_rerun_goes_to_the_ai() {
    const SILENT: &str = "echo 編譯不過; exit 1";
    const NO_REPORT: &str = "檢查腳本沒寫出看得懂的回報";
    const NOT_PASSED: &str = "檢查沒過：1 個紅（單獨重跑還是紅）：a::b。";
    // 名字、每次跑腳本做什麼、主分支在跑的時候動幾次、最後跑了幾次、原因；原因是空的＝過了、合了。
    let rows: [(&str, &[&str], u32, usize, &str); 7] = [
        ("red", &[RED], 0, 2, NOT_PASSED),
        ("silent", &[SILENT], 0, 1, NO_REPORT),
        ("own", &[RED], 0, 2, NOT_PASSED),
        ("then-good", &[RED, RED, GOOD], 1, 3, ""),
        ("busy", &[RED], 9, 4, NOT_PASSED),
        ("busy-silent", &[RED, RED, SILENT], 9, 3, NO_REPORT),
        ("no-main", &[RED], 0, 2, NOT_PASSED),
    ];
    each(
        &rows,
        |(name, ..)| match *name {
            // 主分支沒動，只是手上沒有過的結果：檢查的是這件自己的那一版。
            "own" => {
                let r = pressed("red-own", |_| {});
                no_machine_for(&r.d.site, &r.d.head());
                r
            }
            _ => moved(&format!("red-{name}")),
        },
        |(name, steps, moves, ran, part), r| {
            r.plan(steps);
            let order = r.order();
            let mut left = *moves;
            let done = r.act_with(&order, &mut |r, m| {
                if m == "checks:first" && left > 0 {
                    left -= 1;
                    r.main_moves(&format!("again-{left}"));
                }
                if m == "checks:verified" && *name == "no-main" {
                    // 抓不到主分支：不管它，照樣交出去。
                    std::fs::rename(&r.d.site.remote, r.d.site.dir.join("gone")).unwrap();
                }
                Ok(())
            });
            let done = done.unwrap();
            assert_eq!(r.ran(), *ran, "{name}：跑了幾次");
            if part.is_empty() {
                assert_eq!(pr_of(&done.outcome).state, "merged", "{name}");
                assert_eq!(r.d.merges(), 1, "{name}");
                return;
            }
            if *name == "no-main" {
                std::fs::rename(r.d.site.dir.join("gone"), &r.d.site.remote).unwrap();
            }
            let head = r.d.site.remote_branch(BRANCH).unwrap();
            let ProgramOutcome::Failed { pr: Some(pr), .. } = &done.outcome else {
                panic!("{name}：{:?}", done.outcome);
            };
            assert_eq!(
                (&pr.head, pr.state.as_str(), pr.carried),
                (&head, "checking", *name != "own"),
                "{name}"
            );
            let why = failed(done.outcome);
            assert!(why.contains(part), "{name}：{why}");
            assert!(
                why.contains("不要改檢查腳本與 .github/：改了這次不會生效"),
                "{name}：{why}"
            );
            assert_eq!(
                why.contains("也可能是主分支自己壞的"),
                *name != "own",
                "{name}：{why}"
            );
            assert!(!why.contains("〔"), "{name}：叫 AI 按按鈕：{why}");
            let (report, checks) = (done.report.unwrap(), done.checks.unwrap());
            let total = if *part == NO_REPORT { 0 } else { 3 };
            let red: &[&str] = if total == 0 { &[] } else { &["a::b"] };
            assert_eq!(
                (report.total, &report.red[..]),
                (
                    total,
                    &red.iter().map(|s| (*s).to_string()).collect::<Vec<_>>()[..]
                ),
                "{name}"
            );
            assert_eq!(
                (checks.head, checks.outcome.as_str(), checks.full),
                (head, "failed", true),
                "{name}"
            );
            assert_eq!((r.d.merges(), r.comments().len()), (0, 0), "{name}");
        },
    );
}

/// 專案登記了落後主分支照合：不併主分支，補跑的是你同意的那一版本身；沒過之後主分支又動也不多跑一次
/// （下一輪不併主分支，再跑還是同一份內容），直接交回「不過」。主分支沒動、補跑過了照樣合你同意的那一版。
/// 拿掉 `Rerun::red` 的「專案沒打開」條件，跑的次數會多兩次。
#[test]
fn merge_behind_reruns_this_version_once_and_hands_a_red_back() {
    each(
        &[false, true],
        |red| {
            let r = moved(&format!("behind-{red}"));
            no_machine_for(&r.d.site, &r.d.head());
            r
        },
        |red, r| {
            if *red {
                r.plan(&[RED]);
            }
            let mut order = r.order();
            order.workspace.as_mut().unwrap().project.merge_behind = true;
            let main = r.off_main();
            let mut left = *red;
            let done = r.act_with(&order, &mut |r, m| {
                if m == "checks:first" && std::mem::take(&mut left) {
                    r.main_moves("again");
                }
                Ok(())
            });
            let done = done.unwrap();
            let head = r.d.head();
            assert_eq!(r.d.site.remote_branch(BRANCH).unwrap(), head, "沒推");
            if !*red {
                let pr = pr_of(&done.outcome);
                assert_eq!(
                    (pr.state.as_str(), pr.carried, &pr.head),
                    ("merged", false, &head)
                );
                assert_eq!((r.ran(), r.d.merges()), (1, 1));
                assert_eq!(done.checks.unwrap().head, head, "跑的是你同意的那一版");
                return;
            }
            assert_eq!(r.ran(), 2, "只有那一次整套與單獨重跑紅的，沒有再跑一次");
            let ProgramOutcome::Failed { pr: Some(pr), .. } = &done.outcome else {
                panic!("{:?}", done.outcome);
            };
            assert_eq!(
                (&pr.head, pr.state.as_str(), pr.carried),
                (&head, "checking", false)
            );
            assert_ne!(r.off_main(), main, "主分支真的動過");
            assert_eq!(r.d.merges(), 0);
        },
    );
}

/// 沒過之後主分支又動、併的時候衝突：交回衝突，不帶前一版的檢查結果。
#[test]
fn a_conflict_after_a_red_rerun_carries_no_result() {
    let mut r = moved("red-conflict");
    r.plan(&[RED]);
    let order = r.order();
    let mut left = true;
    let done = r.act_with(&order, &mut |r, m| {
        if m == "checks:first" && std::mem::take(&mut left) {
            let text: &[u8] = b"pub fn a() { 9; }\n";
            r.d.site.on_main("clash", &[("src/lib.rs", Some(text))]);
        }
        Ok(())
    });
    let done = done.unwrap();
    assert!(
        matches!(done.outcome, ProgramOutcome::Conflict { .. }),
        "{done:?}"
    );
    assert!(done.report.is_none() && done.checks.is_none(), "{done:?}");
    assert_eq!((r.ran(), r.d.merges()), (2, 0));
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
            r.plan(&[GOOD]);
            killed(r, body);
            if *again {
                r.main_moves("again");
            }
            r.goes_on(body);
            let c = r.control();
            assert!(!note_of(&c).exists());
            assert_eq!(branches(r), format!("{BRANCH}\nmain\n"));
            // 測試多存的那個沒有合進去，也沒有丟掉：在主分支上存的還在那裡，在工作分支上存的另存成 `kept-`。
            let tips = [
                "for-each-ref",
                "--format=%(refname) %(contents:subject)",
                "refs/heads",
            ];
            let tips = sh_git(&c, &tips);
            let own = if *body == &stay {
                "refs/heads/kept-"
            } else {
                "refs/heads/main "
            };
            let there = tips
                .lines()
                .any(|l| l.starts_with(own) && l.ends_with(" x"));
            assert!(there, "{body}：{tips}");
        },
    );
    // 沒被砍、正常停下之後，有人在控制程式那份存了提交：不默默換掉，停下。
    let mut r = moved("by-hand");
    r.plan(&[RED, RED, GOOD]);
    failed(r.act().outcome);
    sh_git(&r.control(), &["commit", "-q", "--allow-empty", "-m", "x"]);
    assert!(broken(r.act().outcome).contains("跟控制程式那份不一樣"));
    // 沒有紀錄、只有舊格式的，而且是舊的（AI 又交過新的）：不照它換，也不會推錯：認分支擋下。主分支有沒有再動走的是兩道不同的檢查。
    each(
        &[true, false],
        |again| moved(&format!("switch-kill-{again}")),
        |again, r| {
            r.plan(&[GOOD]);
            let at = sh_git(&r.control(), &["rev-parse", "HEAD"]);
            killed(r, &commit);
            std::fs::remove_file(note_of(&r.control())).unwrap();
            let old = r.control().join(".git").join(RERUN_FILE);
            std::fs::write(&old, format!("{BRANCH}\n{at}別的\n")).unwrap();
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

/// 檢查途中被砍、測試把控制程式那份切走了，之後從別格接著走：開頭先照紀錄還原。紀錄讀不懂、還原不了的停下、紀錄留著。
/// 紀錄不見的，還切在別條就停下：AI 的改動不會存進別條、也不會把自己的提交記成別人推的。
#[test]
fn a_killed_rerun_is_put_back_from_any_step() {
    const AWAY: &str = "git checkout -q -B main origin/main";
    /// 被砍之後對記號做什麼。
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Note {
        Kept,
        /// 更新 foreman 之前留下的舊格式。
        Old,
        Gone,
        /// 整份換成這個。
        Says(&'static str),
        /// 把第一個換成第二個；`{at}` 是那時的提交。
        Swap(&'static str, &'static str),
        Folder,
        /// 換成管道：照讀會一直等。
        Pipe,
    }
    use Note::*;
    let odd = [
        Gone,
        Folder,
        Pipe,
        Says("亂字"),
        Swap("foreman/1217-1", "foreman/a b"),
        Swap("\"format\":1", "\"format\":2"),
        Swap("{at}", "0000000000000000000000000000000000000001"),
        Swap("{at}", "--all"),
    ];
    let mut rows: Vec<(&str, Note)> = [
        "open-workspace",
        "open-branch",
        "collect-changes",
        "push-branch",
        "wait-ci",
    ]
    .into_iter()
    .map(|step| (step, Kept))
    .collect();
    rows.extend([("wait-ci", Old), ("push-branch", Gone)]);
    for note in odd {
        rows.extend([
            ("wait-ci", note),
            ("collect-changes", note),
            ("merge", note),
        ]);
    }
    let git = |r: &Rig, args: &[&str]| sh_git(&r.control(), args).trim().to_string();
    let killed_in_check = |r: &mut Rig| {
        killed(r, AWAY);
        assert_eq!(git(r, &["branch", "--show-current"]), "main");
    };
    for some in rows.chunks(8) {
        each(
            some,
            // 還沒併主分支就重跑：AI 那份那顆的上一顆剛好就是主分支，認分支那道拿掉，取回會接著推進主分支。
            |(step, note)| {
                let i = odd.iter().position(|o| o == note).unwrap_or(9) + usize::from(*note == Old);
                let r = pressed(&format!("back-{step}-{i}"), |_| {});
                no_machine_for(&r.d.site, &r.d.head());
                r
            },
            |(step, note), r| {
                let case = format!("{step}、{note:?}");
                r.plan(&[GOOD]);
                let at = git(r, &["rev-parse", "HEAD"]);
                killed_in_check(r);
                let main = git(r, &["rev-parse", "main"]);
                let path = note_of(&r.control());
                let text = std::fs::read_to_string(&path).unwrap();
                match note {
                    Kept => {}
                    Old => {
                        std::fs::remove_file(&path).unwrap();
                        let old = r.control().join(".git").join(RERUN_FILE);
                        std::fs::write(old, format!("{BRANCH}\n{at}\n{at}\n")).unwrap();
                    }
                    Gone => std::fs::remove_file(&path).unwrap(),
                    Folder => {
                        std::fs::remove_file(&path).unwrap();
                        std::fs::create_dir_all(path.join("裡面")).unwrap();
                    }
                    Pipe => {
                        std::fs::remove_file(&path).unwrap();
                        let made = Command::new("mkfifo").arg(&path).status().unwrap();
                        assert!(made.success());
                    }
                    Says(new) => std::fs::write(&path, new).unwrap(),
                    Swap(from, to) => {
                        let new = text.replace(&from.replace("{at}", &at), to);
                        assert_ne!(new, text, "{case}");
                        std::fs::write(&path, new).unwrap();
                    }
                }
                let lib = r.d.site.ai(1).join("src/lib.rs");
                if *step == "collect-changes" {
                    std::fs::write(&lib, "pub fn a() { 新的; }\n").unwrap();
                }
                let o = match *step {
                    "merge" => r.act().outcome,
                    "push-branch" => r.d.act("push-branch"),
                    "wait-ci" => {
                        r.d.site.hub_set(|st| {
                            st.faults.rows.clear();
                            st.faults.ci_default = fake::Ci::Green;
                        });
                        r.d.act("wait-ci")
                    }
                    _ => r.d.site.act(1, 90, step),
                };
                let left = std::fs::symlink_metadata(&path).is_ok();
                assert_eq!(left, !matches!(note, Kept | Old | Gone), "{case}：紀錄");
                assert_eq!(
                    git(r, &["rev-parse", "main"]),
                    main,
                    "{case}：本機主分支動了"
                );
                assert_eq!(r.off_main(), main, "{case}：遠端主分支動了");
                assert_eq!(r.d.merges(), 0, "{case}");
                if !matches!(note, Kept | Old) {
                    let why = broken(o);
                    let want = match note {
                        Gone if *step == "push-branch" => "沒有切在工作分支上",
                        Gone => "沒有切在工作分支上（現在切在 main）",
                        Swap("{at}", to) if to.len() == 40 => "不在了",
                        _ => "讀不懂",
                    };
                    assert!(why.contains(want), "{case}：{why}");
                    return;
                }
                assert_eq!(git(r, &["branch", "--show-current"]), BRANCH, "{case}");
                match *step {
                    "wait-ci" => {
                        let pr = pr_of(&o);
                        assert_eq!(pr.others, Some(Vec::new()), "{case}");
                        assert!(pr.latest, "{case}");
                    }
                    "collect-changes" => {
                        assert_passed(o);
                        assert_eq!(git(r, &["rev-parse", "HEAD^"]), at, "{case}");
                    }
                    _ => {
                        assert_passed(o);
                        let text = std::fs::read_to_string(&lib).unwrap();
                        assert_eq!(text, "pub fn a() { 1; }\n", "{case}：AI 那份變舊了");
                    }
                }
            },
        );
    }

    // 被砍之後別人往 PR 推了一版、你同意了它、主分支又動：換回來、併進去、重新檢查才合。
    let mut r = moved("back-other");
    killed(&mut r, &format!("echo x >> README.md; {GIT} commit -qam x"));
    let theirs = r.d.site.push_other(BRANCH, "other.txt");
    r.main_moves("again");
    r.plan(&[GOOD]);
    let mut order = r.order();
    let github = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
    github.approved = vec![theirs];
    let done = r.act_with(&order, &mut |_, _| Ok(())).unwrap();
    assert_eq!(pr_of(&done.outcome).state, "merged");
    assert_eq!((r.ran(), r.d.merges()), (1, 1));

    // 測試自己寫了一個舊格式的紀錄、又切走：這次就換得回來，寫的那個不留到下次。
    let mut r = moved("back-self");
    r.plan(&[&format!(
        "printf 'foreman/1217-1\\nHEAD~1\\n' > .git/{RERUN_FILE}; {AWAY}; rep 3"
    )]);
    assert!(broken(r.act().outcome).contains("這次結果不算"));
    assert!(!r.control().join(".git").join(RERUN_FILE).exists());
    r.goes_on("測試自己寫了舊格式的紀錄");
}

/// 合併那格重跑檢查時別人推了一個，測試又留下「等檢查做到一半」的記號：跑完停下、被砍之後直接到等檢查、
/// 被砍又連紀錄都不見（再按重試、直接到等檢查各一次），四種之後等檢查那格都照樣把那個提交收進來重審，不會從清單上消失。
#[test]
fn others_commit_pushed_during_a_rerun_is_still_taken_in() {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum End {
        Stopped,
        Killed,
        KilledNoNote,
        KilledNoNoteToWait,
    }
    use End::*;
    let taking = |r: &mut Rig, gate: &str| {
        let mut o = r.d.order(gate, false);
        o.workspace.as_mut().unwrap().take_in = true;
        o
    };
    each(
        &[Stopped, Killed, KilledNoNote, KilledNoNoteToWait],
        |end| moved(&format!("others-{end:?}")),
        |end, r| {
            r.plan(&[&format!(
                "git fetch -q origin {BRANCH}; git update-ref refs/foreman/handing FETCH_HEAD; rep 0"
            )]);
            let order = taking(r, "merge");
            let done = r.act_with(&order, &mut |r, m| match m {
                "checks:reset" => {
                    r.d.site.push_other(BRANCH, "other.txt");
                    Ok(())
                }
                "checks:first" if *end != Stopped => Err("被砍了".to_string()),
                _ => Ok(()),
            });
            assert_eq!(done.is_err(), *end != Stopped, "{end:?}：{done:?}");
            if *end != Stopped {
                // 用回錯當被砍，跑完那段還原還是會做；真的被砍來不及，照那時的樣子放回去。
                let c = r.control();
                rerun_mark::write(&c, Some("main")).unwrap();
                sh_git(&c, &["update-ref", "refs/foreman/handing", "FETCH_HEAD"]);
            }
            if matches!(end, KilledNoNote | KilledNoNoteToWait) {
                std::fs::remove_file(note_of(&r.control())).unwrap();
            }
            if *end == KilledNoNote {
                let order = taking(r, "merge");
                failed(r.act_with(&order, &mut |_, _| Ok(())).unwrap().outcome);
            }
            let order = taking(r, "wait-ci");
            let ProgramOutcome::Failed { reason, pr } = r.d.site.gh_act(&order) else {
                panic!("{end:?}：該收進來重審");
            };
            assert!(reason.contains("改到：other.txt。"), "{end:?}：{reason}");
            let others = pr.unwrap().others.unwrap();
            assert!(others.len() == 1 && !others[0].seen, "{end:?}：{others:?}");
            assert_eq!(r.d.merges(), 0, "{end:?}");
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
                // 停下之前就還原好：紀錄留著的話，有人在那份存的提交下一次會被換掉。
                assert!(!note_of(&r.control()).exists());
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
            r.plan(&[&format!("{CAPPED}\n{EAT}; {then}")]);
            let mut order = r.order();
            order.watch = Some(r.watch());
            let home = r.runs().display().to_string();
            let path = std::env::var("PATH").unwrap();
            let f = real(r, &order, |dir| {
                let env = [("HOME", home.as_str()), ("PATH", path.as_str())];
                let o = unit::run_with(dir, "", &env, &["MemoryMax=256M"]);
                assert!(o.status.success(), "{o:?}");
            });
            // 沒過的交給 AI，另外兩種停下。
            let why = match *name {
                "eat" => failed(f.outcome),
                _ => broken(f.outcome),
            };
            assert!(why.contains(says), "{name}：{why}");
            if *name == "eat" {
                assert!(why.starts_with("跑的時候用掉超過 268 MB 記憶體"), "{why}");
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

/// 重跑檢查途中被砍、比對的起點被動過，之後 GitHub 自己綠了、這裡不再重跑：合得進去，起點也回到主分支的歷史裡
/// （不然合完要交接時會停下）。
#[test]
fn a_killed_rerun_leaves_a_usable_mark_even_when_github_turns_green() {
    let base = "refs/foreman/base";
    let below = format!("{base}/x");
    let ways: [(&str, &[&[&str]]); 3] = [
        ("moved", &[&["update-ref", base, "HEAD"]]),
        ("deleted", &[&["update-ref", "-d", base]]),
        (
            "below",
            &[&["update-ref", "-d", base], &["update-ref", &below, "HEAD"]],
        ),
    ];
    for (name, change) in ways {
        let mut r = moved(&format!("mark-{name}"));
        let c = r.control();
        let order = r.order();
        let killed = r.act_with(&order, &mut |_, m| match m {
            "checks:first" => Err("被砍了".to_string()),
            _ => Ok(()),
        });
        assert!(killed.is_err());
        // 這裡的「被砍」跑得到放回去那段，真的被砍跑不到：砍完再動一次。
        for args in change {
            sh_git(&c, args);
        }
        r.d.site.hub_set(|st| {
            st.faults.rows.clear();
            st.faults.ci_default = fake::Ci::Green;
        });
        let done = r.act();
        assert_eq!(pr_of(&done.outcome).state, "merged", "{name}");
        assert_eq!((r.ran(), r.d.merges()), (1, 1), "{name}：這裡不該再跑");
        // 回錯就是起點不在主分支的歷史裡。
        sh_git(
            &c,
            &[
                "merge-base",
                "--is-ancestor",
                base,
                "refs/remotes/origin/main",
            ],
        );
    }
}

/// 主分支的歷史整個換掉、跟工作分支沒有共同的起點：全在本機算、再試一樣，馬上停下，不當成 GitHub 回錯一直重試。
#[test]
fn a_main_with_no_shared_history_stops_at_once() {
    let mut r = pressed("mark-unrelated", |_| {});
    let remote = r.d.site.remote.clone();
    let tree = sh_git(&remote, &["rev-parse", "main^{tree}"]);
    let new = sh_git(&remote, &["commit-tree", tree.trim(), "-m", "重來"]);
    r.d.site.reset_remote("main", new.trim());
    let mut rounds = 0;
    let order = r.order();
    let done = r.act_with(&order, &mut |_, m| {
        rounds += usize::from(m == "merge:viewed");
        Ok(())
    });
    let why = broken(done.unwrap().outcome);
    assert!(why.starts_with("工作分支的起點對不回來"), "{why}");
    assert!(why.contains("沒有共同的起點"), "{why}");
    assert!(!order.dir.unwrap().join(RETRY_FILE).exists());
    assert_eq!((rounds, r.d.merges()), (0, 0));
}

/// 主分支的記號整理不了（上層被換成捷徑）：再試一樣，馬上停下，不當成 GitHub 回錯一直重試。
#[test]
fn a_main_mark_that_cannot_be_tidied_stops_the_merge_at_once() {
    let mut r = pressed("mark-link", |_| {});
    r.d.site.link_mains(1);
    let order = r.order();
    let why = broken(r.act_with(&order, &mut |_, _| Ok(())).unwrap().outcome);
    assert!(why.starts_with("主分支的記號整理不了"), "{why}");
    assert_eq!(r.d.merges(), 0);
}
