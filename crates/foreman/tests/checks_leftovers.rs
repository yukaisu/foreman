//! 跑專案測試的兩格（跑檢查、查專案）：腳本留在背景的程式，在核對程式碼與盯著的檔之前就全部收掉；收不掉、一開始就關不住都停下。
//!
//! 只查「之後那支不在了」守不住：這一格結束時系統本來就會收整個單位。所以讓留下的程式自己作證：`PATH` 最前面放一支
//! 包住 `git` 的小腳本，腳本跑完後 foreman 第一次叫 git（核對、或下一段開始前清資料夾）時留一個記號、睡 1 秒；
//! 留下的程式看到記號就寫下「我還在」。先收光的話它們早就不在，機器再忙也不會誤紅；沒先收，那 1 秒內會寫出來
//! （機器極忙、1 秒都輪不到它們時可能漏抓）。
//!
//! 邊界：除了 `every_way_out_puts_them_down`，都用真的使用者層系統服務起（`workspace_common/unit.rs`）；那一支直接叫函式，
//! 沒有系統幫忙收，沒收的會一直在。保護不到：腳本連回系統服務、在別的單位裡開的程式；收了 10 秒還不結束的（造不出來）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{
    ProgramFinish, ProgramOrder, ProgramOutcome, read_finish, write_order,
};
use foreman::engine::program::{probe, run_checks};
use foreman::store::ProjectPick;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use workspace_common::unit::{self, ESCAPE_UP};
use workspace_common::{Site, broken, site, write_exec};

const CHECKS: &str = "scripts/check.sh";
const RUN: &str = "run-checks";
const PROBE: &str = "probe-project";

/// 過的回報。
const GOOD: &str =
    r#"printf '%s' '{"format":1,"total":1,"red":[],"skipped":[]}' > "$FOREMAN_REPORT""#;

/// 一件開好資料夾的工作；專案登記的檢查腳本是 `body`，裡面 `$D` 是放記號的資料夾。每跑一次在 `$D/ran` 多一行。
struct Rig {
    site: Site,
    d: PathBuf,
}

fn rig(name: &str, body: &str) -> Rig {
    let site = site(&format!("left-{name}"));
    let d = site.dir.join("seen");
    std::fs::create_dir_all(&d).unwrap();
    let text = format!(
        "#!/bin/sh\nD='{}'\necho x >> \"$D/ran\"\n{body}\n",
        d.display()
    );
    site.on_main("script", &[(CHECKS, Some(text.as_bytes()))]);
    site.opened(1);
    Rig { site, d }
}

impl Rig {
    fn order(&self, action: &str) -> ProgramOrder {
        let mut order = self.site.order(1, 10, action);
        order.workspace.as_mut().unwrap().project.checks = Some(CHECKS.to_string());
        order.decoy = Some(self.d.join("decoy-gh"));
        let dir = self.site.dir.join("runs/r10");
        std::fs::create_dir_all(&dir).unwrap();
        order.dir = Some(dir);
        order
    }

    /// 用系統服務真的起一次；`before` 見 `unit::run`。
    fn unit(&self, order: &ProgramOrder, before: &str) -> ProgramFinish {
        let dir = order.dir.as_deref().unwrap();
        let said = self.start(order, before);
        read_finish(dir)
            .unwrap()
            .unwrap_or_else(|| panic!("沒寫結果檔：{said}"))
    }

    fn start(&self, order: &ProgramOrder, before: &str) -> String {
        let dir = order.dir.as_deref().unwrap();
        write_order(dir, order).unwrap();
        let path = format!(
            "{}/bin:{}",
            self.d.display(),
            std::env::var("PATH").unwrap()
        );
        let home = self.d.display().to_string();
        let o = unit::run(dir, before, &[("HOME", &home), ("PATH", &path)]);
        String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned()
    }

    fn has(&self, name: &str) -> bool {
        self.d.join(name).exists()
    }

    /// 腳本記下的程式編號。
    fn left(&self) -> String {
        let pid = std::fs::read_to_string(self.d.join("left.pid")).unwrap();
        pid.trim().to_string()
    }

    /// 腳本留下的那支不在了；時間到還在就先收掉它再紅。
    fn gone(&self, what: &str) {
        let pid = self.left();
        let until = Instant::now() + Duration::from_secs(10);
        while Path::new("/proc").join(&pid).exists() {
            if Instant::now() >= until {
                let _ = Command::new("kill").args(["-KILL", &pid]).status();
                panic!("{what}：腳本留下的程式還在（{pid}）");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn assert_passed(finish: &ProgramFinish, what: &str) {
    assert!(
        matches!(finish.outcome, ProgramOutcome::Passed { .. }),
        "{what}：{finish:?}"
    );
    if let Some(said) = &finish.probe {
        assert!(said.found.missing.is_empty(), "{what}：{said:?}");
    }
}

/// 停下的原因；檢查結果、查到什麼都不能帶。
fn stopped(finish: ProgramFinish, what: &str) -> String {
    assert!(
        finish.report.is_none() && finish.checks.is_none() && finish.probe.is_none(),
        "{what}：停下還帶著結果：{finish:?}"
    );
    broken(finish.outcome)
}

/// 三種留法（同一組、另開一組、清掉環境再另開一組）：兩格的下一步都看不到它們還活著。
/// 查專案登記兩種，每一段開始前清資料夾也算下一步。
#[test]
fn nothing_left_sees_the_next_step() {
    // 等三支都起來了才算跑完：沒起來的話「沒寫下我還在」什麼都沒證明。
    let body = format!(
        r#"rm -f "$D/ended" "$D/after" "$D"/up-*
/bin/sh "$D/stay.sh" "$D" plain < /dev/null > /dev/null 2>&1 &
setsid /bin/sh "$D/stay.sh" "$D" setsid < /dev/null > /dev/null 2>&1 &
env -i setsid /bin/sh "$D/stay.sh" "$D" bare < /dev/null > /dev/null 2>&1 &
until [ -e "$D/up-plain" ] && [ -e "$D/up-setsid" ] && [ -e "$D/up-bare" ]; do sleep 0.02; done
{GOOD}
: > "$D/ended""#
    );
    let real = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let real = String::from_utf8(real.stdout).unwrap();
    for action in [RUN, PROBE] {
        let r = rig(&format!("next-{action}"), &body);
        std::fs::write(
            r.d.join("stay.sh"),
            ": > \"$1/up-$2\"\nuntil [ -e \"$1/after\" ]; do sleep 0.02; done\n: > \"$1/alive-$2\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(r.d.join("bin")).unwrap();
        let d = r.d.display();
        write_exec(
            &r.d.join("bin/git"),
            &format!(
                "#!/bin/sh\nif mv '{d}/ended' '{d}/after' 2> /dev/null; then echo x >> '{d}/next'; sleep 1; fi\nexec '{}' \"$@\"\n",
                real.trim()
            ),
        );
        let mut order = r.order(action);
        if action == PROBE {
            let pick = |path: &str, run: &str| ProjectPick {
                paths: vec![path.to_string()],
                run: vec![run.to_string()],
            };
            order.workspace.as_mut().unwrap().project.pick =
                Some(vec![pick("web/", "web"), pick("todo/", "py")]);
        }
        let finish = r.unit(&order, "");
        assert_passed(&finish, action);
        for kind in ["plain", "setsid", "bare"] {
            assert!(r.has(&format!("up-{kind}")), "{action}：{kind} 沒起來");
            assert!(
                !r.has(&format!("alive-{kind}")),
                "{action}：foreman 往下走時，腳本留下的程式（{kind}）還活著"
            );
        }
        // 往下走了幾次：跑檢查一次（核對）；查專案四次（兩種各清一次、走一趟前清一次、最後核對）。
        let next = std::fs::read_to_string(r.d.join("next")).unwrap();
        let want = if action == PROBE { 4 } else { 1 };
        assert_eq!(next.lines().count(), want, "{action}：沒走到該走的地方");
    }
}

/// 搬到單位那一層、搬到旁邊另開的一組：收不掉就停下，說得出是哪一支，結果不帶。
#[test]
fn what_cannot_be_put_down_stops() {
    let beside = ESCAPE_UP.replacen("${to%/checks}", "${to%/checks}/other; mkdir -p \"$to\"", 1);
    assert_ne!(beside, ESCAPE_UP);
    // 名字裡有空白與括號的：說得出完整的名字。
    let odd = ESCAPE_UP
        .replacen(
            "exec sleep 300",
            r#"printf "a) ( b" > /proc/$$/comm && read x < "$D/fifo""#,
            1,
        )
        .replacen("= sleep ]", "= 'a) ( b' ]", 1);
    let odd = format!("export D; rm -f \"$D/fifo\"; mkfifo \"$D/fifo\"\n{odd}");
    for (name, escape, action) in [
        ("odd", odd.as_str(), RUN),
        ("up", ESCAPE_UP, RUN),
        ("up", ESCAPE_UP, PROBE),
        ("beside", &beside, RUN),
    ] {
        let what = format!("{name}-{action}");
        let r = rig(
            &what,
            &format!("{escape}\necho $left > \"$D/left.pid\"\n{GOOD}"),
        );
        let why = stopped(r.unit(&r.order(action), ""), &what);
        let who = format!(
            "收不掉：{}（程式編號 {}）。",
            if name == "odd" { "a) ( b" } else { "sleep" },
            r.left()
        );
        assert!(why.contains(&who), "{what}：{why}");
        r.gone(&what);
    }
}

/// 不該誤停：腳本自己在裡面再分一層；跑之前單位裡就有的程式。
#[test]
fn what_was_not_left_behind_is_fine() {
    let inner = ESCAPE_UP.replacen("${to%/checks}", "$to/inner; mkdir -p \"$to\"", 1);
    assert_ne!(inner, ESCAPE_UP);
    let r = rig("inner", &format!("{inner}\n{GOOD}"));
    assert_passed(&r.unit(&r.order(RUN), ""), "裡面再分一層");

    let r = rig("before", GOOD);
    let before = "sleep 300 < /dev/null > /dev/null 2>&1 &";
    assert_passed(&r.unit(&r.order(RUN), before), "跑之前就在的");
}

/// 關不住就不跑：開不出那一組、讀不到自己在哪一組、系統給的記號不見了、搬不進去。
#[test]
fn without_a_pen_nothing_runs() {
    // `$P` 換成假的程式資訊資料夾：只有自己編號那一份（認「誰叫的」要讀），沒有 `self`。
    let fake = "P=\"$(dirname \"$0\")/proc\"; mkdir -p \"$P/$$\"; cp /proc/$$/cgroup \"$P/$$/cgroup\"; export FOREMAN_TEST_PROC=\"$P\"";
    let full = "echo 0 > \"$U/cgroup.max.descendants\"";
    let shut = "mkdir \"$U/checks\"; chmod 444 \"$U/checks/cgroup.procs\"";
    for (name, before, says, action) in [
        ("full", full, "/checks：", RUN),
        ("full", full, "/checks：", PROBE),
        ("proc", fake, "/self/cgroup：", RUN),
        ("mark", "unset SYSTEMD_EXEC_PID", "SYSTEMD_EXEC_PID", RUN),
        ("move", shut, "/checks/cgroup.procs：", RUN),
        ("move", shut, "/checks/cgroup.procs：", PROBE),
    ] {
        let what = format!("{name}-{action}");
        let r = rig(&what, GOOD);
        let why = stopped(r.unit(&r.order(action), before), &what);
        assert!(
            why.starts_with("沒跑檢查：") && why.contains(says),
            "{what}：{why}"
        );
        assert!(!r.has("ran"), "{what}：關不住還是跑了腳本");
        // 查專案：沒跑過就還能直接再試。
        assert!(
            !r.site.control(1).join(".git/foreman-probed").exists(),
            "{what}：腳本沒跑卻記成查過"
        );
    }
}

/// 腳本跑過之後才查不清楚或關不住：旁邊那一組列不出裡面有誰、單獨重跑時搬不進去。都停下，不說成「沒跑檢查」。
#[test]
fn losing_the_pen_midway_stops() {
    let here = "to=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)";
    // 裡面沒放程式：權限拿掉以後系統也收不掉，放了會一直留著。
    let hidden = format!(
        "{here}; other=${{to%/checks}}/other; mkdir \"$other\" && chmod 000 \"$other/cgroup.procs\" || exit 9\n{GOOD}"
    );
    let shut = format!(
        r#"{here}
if [ "$(wc -l < "$D/ran")" = 1 ]; then
  chmod 444 "$to/cgroup.procs"
  printf '%s' '{{"format":1,"total":1,"red":["a"],"skipped":[]}}' > "$FOREMAN_REPORT"
  exit 1
fi
{GOOD}"#
    );
    let kill = format!("{here}; chmod 444 \"$to/cgroup.kill\" || exit 9\n{GOOD}");
    let events = format!("{here}; chmod 000 \"$to/cgroup.events\" || exit 9\n{GOOD}");
    // 只看得到那一組自己、看不到它底下還有哪些組。
    let deep = format!(
        "{here}; other=${{to%/checks}}/other; mkdir -p \"$other/deep\" && chmod 111 \"$other\" || exit 9\necho \"$other\" > \"$D/other\"\n{GOOD}"
    );
    for (name, body, says) in [
        ("kill", &kill, "/checks/cgroup.kill："),
        ("events", &events, "/checks/cgroup.events："),
        ("deep", &deep, "/other 裡的程式："),
        ("hidden", &hidden, "/other 裡的程式："),
        ("shut", &shut, "/checks/cgroup.procs："),
    ] {
        let r = rig(name, body);
        let why = stopped(r.unit(&r.order(RUN), ""), name);
        assert!(
            why.starts_with("關不住檢查腳本了（") && why.contains(says),
            "{name}：{why}"
        );
        // 看不到底下的那一組系統清不掉，空的資料夾會一直留在這台機器上：自己清（只刪得掉空的）。
        if let Ok(at) = std::fs::read_to_string(r.d.join("other")) {
            let at = Path::new(at.trim());
            let open = Command::new("chmod").arg("755").arg(at).status();
            assert!(open.unwrap().success());
            for dir in [&at.join("deep"), at, at.parent().unwrap()] {
                std::fs::remove_dir(dir).unwrap();
            }
        }
    }
}

/// 起腳本之後搬不回來：foreman 自己還在關腳本的那一組裡，不能整組收（會連自己一起收掉、沒有結果），要停下並寫得出原因。
/// 腳本第一次跑留一支程式開著腳本檔不放，第二次起腳本時 foreman 就在那一組裡一直等檔案放開；那支趁單位那一層空了，
/// 打開記憶體管制（有管制的那一層不准放程式），成了才放開。
#[test]
fn a_foreman_that_cannot_move_back_still_answers() {
    let body = r#"[ "$(wc -l < "$D/ran")" = 1 ] || exit 0
to=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup); to=${to%/checks}
sh -c 'exec 3>> "$1"; : > "$3/held"; until echo +memory > "$2/cgroup.subtree_control"; do sleep 0.01; done' sh "$0" "$to" "$D" < /dev/null > /dev/null 2>&1 &
until [ -e "$D/held" ]; do sleep 0.02; done
printf '%s' '{"format":1,"total":1,"red":["a"],"skipped":[]}' > "$FOREMAN_REPORT"
exit 1"#;
    let r = rig("back", body);
    let why = stopped(r.unit(&r.order(RUN), ""), "搬不回來");
    assert!(
        why.starts_with("關不住檢查腳本了（") && why.contains(".service/cgroup.procs："),
        "{why}"
    );
}

/// 每一種結束的樣子都先收：過、沒寫回報、跑到一半出錯。直接叫函式，留下的那支沒有系統幫忙收。
#[test]
fn every_way_out_puts_them_down() {
    const LEAVE: &str = "sleep 300 < /dev/null > /dev/null 2>&1 &\necho $! > \"$D/left.pid\"";
    // 第一次紅，又把假登入的資料夾換成一個檔：單獨重跑之前擺不好，那一步回錯。
    let trip = r#"rm -rf "$D/decoy-gh"; : > "$D/decoy-gh"
printf '%s' '{"format":1,"total":1,"red":["a"],"skipped":[]}' > "$FOREMAN_REPORT"
exit 1"#;
    for (name, then, action) in [
        ("pass", GOOD, RUN),
        ("silent", "", RUN),
        ("trip", trip, RUN),
        ("trip", trip, PROBE),
    ] {
        let what = format!("{name}-{action}");
        let r = rig(&what, &format!("{LEAVE}\n{then}"));
        let order = r.order(action);
        let done = match action {
            RUN => run_checks::run(&order, &mut |_| Ok(())),
            _ => probe::run(&order, &mut |_| Ok(())),
        };
        r.gone(&what);
        match (name, done) {
            ("trip", Err(why)) => assert!(why.starts_with("誘餌登入"), "{what}：{why}"),
            ("pass", Ok(d)) => {
                assert!(matches!(d.outcome, ProgramOutcome::Passed { .. }), "{d:?}");
            }
            ("silent", Ok(d)) => {
                assert!(matches!(d.outcome, ProgramOutcome::Failed { .. }), "{d:?}");
            }
            (_, done) => panic!("{what}：{done:?}"),
        }
    }
}

/// foreman 自己被強制砍掉、來不及收：腳本搬在底下另一組裡，系統照樣整個單位收掉。
#[test]
fn a_killed_program_leaves_nothing() {
    let r = rig(
        "killed",
        "setsid sleep 300 < /dev/null > /dev/null 2>&1 &\necho $! > \"$D/left.pid\"\nkill -KILL $PPID\nsleep 300",
    );
    let order = r.order(RUN);
    let said = r.start(&order, "");
    let dir = order.dir.as_deref().unwrap();
    assert!(read_finish(dir).unwrap().is_none(), "沒被砍到：{said}");
    r.gone("被砍");
}
