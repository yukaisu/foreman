//! 一件工作吃爆自己的記憶體上限：只停吃最多的那支，foreman 照樣交出結果，原因第一句講記憶體；沒吃爆的不會多這句。
//! 腳本印很多字時，foreman 自己也不會先被停掉。
//!
//! 邊界：用真的使用者層系統服務起（`workspace_common/unit.rs`），帶正式那份上限，只把記憶體調小成 64 MB。
//! 正式的數字合不合適不在這裡驗；六項有沒有真的套上在 `worker_systemd.rs`。
//! 保護不到：電腦另外的記憶體看守程式先出手停掉的，分不出來。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{ProgramFinish, ProgramOutcome, read_finish, write_order};
use std::path::PathBuf;
use workspace_common::{site, unit};

const CHECKS: &str = "scripts/check.sh";
const RUN: &str = "run-checks";
/// 一直吃記憶體、沒有停下來的時候。
const EAT: &str = "tail /dev/zero";
const RED: &str = r#"printf '%s' '{"format":1,"total":1,"red":["a"],"skipped":[]}' > "$FOREMAN_REPORT"
exit 1"#;
const GOOD: &str =
    r#"printf '%s' '{"format":1,"total":1,"red":[],"skipped":[]}' > "$FOREMAN_REPORT""#;
const SAYS: &str = "跑的時候用掉超過 67 MB 記憶體，吃最多的那支程式被系統停掉了。";

/// 檢查腳本是 `body`，在 64 MB 的單位裡跑一次 `action`；回結果與執行資料夾。
fn run(name: &str, action: &str, body: &str) -> (ProgramFinish, PathBuf) {
    run_in(name, action, body, &["MemoryMax=64M"])
}

/// 同 `run`，正式那份上限後面接 `limits`。
fn run_in(name: &str, action: &str, body: &str, limits: &[&str]) -> (ProgramFinish, PathBuf) {
    let site = site(&format!("limits-{name}"));
    site.on_main(
        "script",
        &[(CHECKS, Some(format!("#!/bin/sh\n{body}\n").as_bytes()))],
    );
    site.opened(1);
    let mut order = site.order(1, 10, action);
    order.workspace.as_mut().unwrap().project.checks = Some(CHECKS.to_string());
    order.decoy = Some(site.dir.join("decoy-gh"));
    let dir = site.dir.join("runs/r10");
    std::fs::create_dir_all(&dir).unwrap();
    write_order(&dir, &order).unwrap();
    let path = std::env::var("PATH").unwrap();
    let home = site.dir.display().to_string();
    let env = [("HOME", home.as_str()), ("PATH", path.as_str())];
    let out = unit::run_with(&dir, "", &env, limits);
    let finish = read_finish(&dir)
        .unwrap()
        .unwrap_or_else(|| panic!("{name}：沒交結果：{out:?}"));
    (finish, dir)
}

fn failed(name: &str, body: &str) -> (String, PathBuf) {
    let (finish, dir) = run(name, RUN, body);
    (reason(name, finish), dir)
}

fn reason(name: &str, finish: ProgramFinish) -> String {
    match finish.outcome {
        ProgramOutcome::Failed { reason, .. } => reason,
        other => panic!("{name}：{other:?}"),
    }
}

/// 測試自己的上層分組，用完收掉。
struct Slice(String);

impl Slice {
    fn systemctl(&self, args: &[&str]) -> bool {
        let done = std::process::Command::new("systemctl")
            .arg("--user")
            .args(args)
            .status();
        done.unwrap().success()
    }
}

impl Drop for Slice {
    fn drop(&mut self) {
        self.systemctl(&["stop", &self.0]);
        self.systemctl(&["revert", &self.0]);
    }
}

/// 吃爆的那支被停、腳本接著往下走，原因第一句是記憶體。查專案沒過也交「過」：同一句在缺什麼的第一項。
#[test]
fn eating_all_the_memory_is_the_first_thing_said() {
    let (why, _) = failed("eat", &format!("{EAT}\n{RED}"));
    assert!(why.starts_with(SAYS), "{why}");
    assert!(why.contains("檢查沒過"), "原本的原因不見了：{why}");

    let (finish, _) = run("eat-probe", "probe-project", &format!("{EAT}\n{RED}"));
    let missing = finish.probe.expect("沒帶查到什麼").found.missing;
    assert!(missing[0].starts_with(SAYS), "{missing:?}");
    assert!(missing.len() > 1, "原本缺的不見了：{missing:?}");
}

/// 不是碰到自己的上限、是外面那一層滿了才被停的：不說用掉了自己的上限。
#[test]
fn memory_running_out_outside_is_not_its_own_limit() {
    let slice = Slice(format!("foremantest{}.slice", std::process::id()));
    assert!(slice.systemctl(&["set-property", "--runtime", &slice.0, "MemoryMax=64M"]));
    let body = format!("{EAT}\necho \"結束碼 $?\"\n{RED}");
    let inside = format!("Slice={}", slice.0);
    let (finish, _) = run_in("outside", RUN, &body, &[&inside]);
    let why = reason("outside", finish);
    assert!(
        why.contains("結束碼 137"),
        "沒被停到，這支驗不到東西：{why}"
    );
    assert!(!why.contains("記憶體"), "{why}");
}

/// 沒吃爆的不多說：自己紅、有一支被別人強制停掉。吃爆過但過了的也不說。
#[test]
fn nothing_else_is_blamed_on_memory() {
    for (name, body) in [
        ("red", RED.to_string()),
        ("killed", format!("sleep 60 & kill -9 $!; wait $!\n{RED}")),
    ] {
        let (why, _) = failed(name, &body);
        assert!(!why.contains("記憶體"), "{name}：{why}");
    }
    let (finish, _) = run("eat-good", RUN, &format!("{EAT}\n{GOOD}"));
    assert!(
        matches!(finish.outcome, ProgramOutcome::Passed { .. }),
        "{finish:?}"
    );
}

/// 輸出檔 200 MB、上限 64 MB：foreman 只讀檔尾，交得出結果、看得到最後 20 行，檔案只留檔尾。整份讀的話它自己先被停掉、沒有結果。
/// 前面那段是空洞（`truncate`）：讀起來一樣是 200 MB，但測試資料夾在記憶體裡時不會先算到這個單位頭上。
#[test]
fn a_huge_output_is_read_from_its_end() {
    let out = "/proc/self/fd/1";
    let (why, dir) = failed(
        "print",
        &format!("truncate -s 200M {out}\n(echo; seq -f '第 %g 行' 1 20) >> {out}\n{RED}"),
    );
    for n in [1, 20] {
        assert!(why.contains(&format!("第 {n} 行")), "{why}");
    }
    assert!(!why.contains("記憶體"), "{why}");
    let kept = std::fs::read(dir.join("output-1.txt")).unwrap();
    assert!(kept.len() < 2_000_000, "還留著 {} 位元組", kept.len());
    let kept = String::from_utf8_lossy(&kept);
    assert!(kept.starts_with("（前面 209 MB 沒有留）\n"), "{kept:.60}");
    assert!(kept.ends_with("第 20 行\n"));
}
