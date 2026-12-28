//! 一件工作吃爆自己的記憶體上限：只停吃最多的那支，foreman 照樣交出結果，原因第一句講記憶體；沒吃爆的不會多這句。
//! 腳本印很多字時，foreman 自己也不會先被停掉。
//!
//! 邊界：用真的使用者層系統服務起（`workspace_common/unit.rs`），帶正式那份上限，只把記憶體調小（多半是 64 MB，不一樣的寫在各支裡）。
//! 正式的數字合不合適不在這裡驗；正式那份有沒有真的套上在 `worker_systemd.rs`。
//! 保護不到：電腦另外的記憶體看守程式先出手停掉的，分不出來。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod workspace_common;

use foreman::engine::program::message::{ProgramFinish, ProgramOutcome, read_finish, write_order};
use std::path::PathBuf;
use workspace_common::site;
use workspace_common::unit::{self, CAPPED, EAT};

const CHECKS: &str = "scripts/check.sh";
const RUN: &str = "run-checks";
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
        &[(
            CHECKS,
            Some(format!("#!/bin/sh\n{CAPPED}\n{body}\n").as_bytes()),
        )],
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

/// 記憶體裡的資料夾，用完刪掉（測試的暫存區可能在硬碟上，那裡寫再多都不算記憶體）。
struct Shm(PathBuf);

impl Drop for Shm {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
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

/// 小程式吃滿：一直把檔寫進記憶體裡的資料夾，最大的那支是 foreman 自己，也要先停腳本那邊，結果照交。
#[test]
fn small_programs_filling_memory_do_not_take_foreman_down() {
    let shm = Shm(format!("/dev/shm/foreman-ws-{}-limits-shm", std::process::id()).into());
    std::fs::create_dir(&shm.0).unwrap();
    let to = shm.0.display();
    let body = format!(
        "for i in $(seq 20); do head -c 20000000 /dev/zero > '{to}'/$i || break; done\n{RED}"
    );
    let (finish, _) = run_in("small", RUN, &body, &["MemoryMax=128M"]);
    let why = reason("small", finish);
    let says = SAYS.replacen("67 MB", "134 MB", 1);
    assert!(why.starts_with(&says), "{why}");
}

/// 第一次跑就把腳本那一組用滿：單獨重跑時 foreman 要搬進去起腳本，不能換它被停掉。
/// 把那一組的上限改成 0 來演「滿了」，每次都一樣滿；腳本自己當場被停，回報已經寫好。
#[test]
fn a_full_first_run_does_not_take_foreman_down_in_the_second() {
    let full = RED.replacen("exit 1", "echo 0 > \"$max\"; exit 9", 1);
    let (why, dir) = failed("full", &full);
    assert!(why.starts_with(SAYS), "{why}");
    assert!(dir.join("report-2.json").exists(), "沒重跑到：{why}");
}

/// 腳本那一組分到整件的一半（整件很小時）；跑到一半系統重讀設定（換版、裝服務都會），分好的不會被收回去。
#[test]
fn the_share_kept_for_foreman_survives_a_reload() {
    let body = r#"XDG_RUNTIME_DIR=/run/user/$(id -u) systemctl --user daemon-reload || exit 9
for i in $(seq 20); do sleep 0.05; [ -e "$max" ] || break; done
echo "剩 $(cat "$max")""#;
    let (why, _) = failed("reload", &format!("{body}\n{RED}"));
    assert!(why.contains("剩 33554432"), "{why}");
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

/// 測試裡吃記憶體的一律用 `unit::EAT`（有自己的盡頭），不靠系統來停。少了的話，在限不了單位的地方
/// （foreman 跑自己的檢查時）會吃到整個檢查的上限，系統連別的測試、連 foreman 一起停，紅的看不出是誰害的。
/// 只擋得住這三種常見的來源：讀不完的兩個裝置檔、`yes` 接給別人。用別的寫法一直吃的（迴圈接字串、程式自己要記憶體）看不出來，靠審查。
#[test]
fn nothing_eats_memory_without_an_end() {
    // 拆開寫是為了不比到自己。
    let endless = [
        concat!("/dev/", "zero"),
        concat!("/dev/u", "random"),
        concat!("yes ", "|"),
    ];
    // 准的就這幾行：`EAT` 自己、寫 20 個 20 MB 小檔的那支、把讀不完的檔接成捷徑的那支（驗讀檔有上限）。
    let fine = [
        "of=/dev/null bs=300000000 count=1",
        "do head -c 20000000 /dev/ze",
        "symlink(\"/dev/ze",
    ];
    let tests = |name| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(name);
    let mut dirs = vec![tests("tests"), tests("../foreman-core/tests")];
    let (mut seen, mut bad) = (0, Vec::new());
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for line in text.lines() {
                if !endless.iter().any(|e| line.contains(e)) {
                    continue;
                }
                seen += 1;
                if !fine.iter().any(|f| line.contains(f)) {
                    bad.push(format!("{}：{}", path.display(), line.trim()));
                }
            }
        }
    }
    assert_eq!(
        seen - bad.len(),
        fine.len(),
        "准的那幾行對不上，這支可能驗不到東西"
    );
    assert!(bad.is_empty(), "改用 unit::EAT：\n{}", bad.join("\n"));
}
