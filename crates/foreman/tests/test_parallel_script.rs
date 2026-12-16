//! 守 `scripts/test-parallel.sh`（CI 用來讓好幾個測試檔同時跑的那支）：全過才回 0；有一個不過時
//! 回 1、印出它的完整輸出、其他照樣跑完；真的有同時跑但不超過腳本寫的上限；每個測試檔的工作資料夾
//! 與 `CARGO_MANIFEST_DIR` 跟 cargo test 一樣；測試檔數對不上、清單是空的、跑到一半被砍沒回報，
//! 都算失敗、不印假的「0 不過」；單獨跑清單上的等其他都結束才起。
//!
//! 邊界：把 repo 裡那支腳本複製到這支測試自己的暫存資料夾再跑（整套正在跑時，才不會寫到外面那次的
//! 結果檔與 target/test-logs/），帶 `--list` 給它一份清單，清單上的測試檔是小 sh 腳本。
//! 需要機器上有 bash、GNU xargs、awk（CI 的執行機與開發機都有）。
//! 保護不到：真的 cargo 清單抓得對不對（靠腳本自己對數、CI 日誌裡的兩個數字、整套真的跑一次）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// 一個假測試檔：顯示名與 target 名都用 `name`，`body` 是 sh 指令；
/// `body` 裡可以用 `$M`（記號資料夾）與 `$N`（自己的名字）。
struct Fake<'a> {
    name: &'a str,
    body: &'a str,
}

struct Ran {
    dir: PathBuf,
    code: Option<i32>,
    stdout: String,
    all: String,
}

impl Ran {
    fn marks(&self) -> PathBuf {
        self.dir.join("marks")
    }
    fn last_line(&self) -> &str {
        self.stdout.lines().last().unwrap_or("")
    }
    fn jobs(&self) -> usize {
        script_jobs(&self.dir)
    }
}

/// 複製過去的腳本裡 `jobs=` 那行的數字，不在測試裡另外抄一份。
fn script_jobs(dir: &Path) -> usize {
    let script = std::fs::read_to_string(dir.join("scripts/test-parallel.sh")).unwrap();
    let line = script.lines().find(|l| l.starts_with("jobs=")).unwrap();
    line["jobs=".len()..].trim().parse().unwrap()
}

fn scratch(test: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = std::fs::remove_dir_all(&dir);
    for sub in ["scripts", "bin", "marks", "crates/fake"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/test-parallel.sh");
    std::fs::copy(script, dir.join("scripts/test-parallel.sh")).unwrap();
    dir
}

fn run_script(dir: &Path, args: &[&str]) -> Ran {
    let out = Command::new("bash")
        .arg(dir.join("scripts/test-parallel.sh"))
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let all = format!("{stdout}{}", String::from_utf8(out.stderr).unwrap());
    Ran {
        dir: dir.to_path_buf(),
        code: out.status.code(),
        stdout,
        all,
    }
}

/// 照 `fakes` 寫出假測試檔與清單，帶 `--list`（再加 `extra`）跑腳本。
fn run_fakes(test: &str, fakes: &[Fake], extra: &[&str]) -> Ran {
    run_fakes_edited(test, fakes, extra, |script| script)
}

/// 同 `run_fakes`，但跑之前先用 `edit` 改複製過去的腳本。
fn run_fakes_edited(
    test: &str,
    fakes: &[Fake],
    extra: &[&str],
    edit: impl Fn(String) -> String,
) -> Ran {
    let dir = scratch(test);
    let copied = dir.join("scripts/test-parallel.sh");
    let script = std::fs::read_to_string(&copied).unwrap();
    std::fs::write(&copied, edit(script)).unwrap();
    let crate_dir = dir.join("crates/fake");
    let mut list = String::new();
    for f in fakes {
        let exe = dir.join("bin").join(f.name);
        let body = format!(
            "#!/bin/sh\nM='{}'\nN='{}'\n{}\n",
            dir.join("marks").display(),
            f.name,
            f.body
        );
        std::fs::write(&exe, body).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        list.push_str(&format!(
            "{}\t{}\tfake/{}\t{}\n",
            exe.display(),
            crate_dir.display(),
            f.name,
            f.name
        ));
    }
    let list_path = dir.join("list.tsv");
    std::fs::write(&list_path, list).unwrap();
    let mut args = vec!["--list", list_path.to_str().unwrap()];
    args.extend_from_slice(extra);
    run_script(&dir, &args)
}

fn fake<'a>(name: &'a str, body: &'a str) -> Fake<'a> {
    Fake { name, body }
}

/// 記號檔裡的奈秒時間。
fn read_ns(path: &Path) -> u128 {
    let text =
        std::fs::read_to_string(path).unwrap_or_else(|_| panic!("{} 沒寫出來", path.display()));
    text.trim().parse().unwrap()
}

#[test]
fn all_passing_exits_zero_with_summary_last() {
    let fakes = [
        fake("a", "exit 0"),
        fake("b", "exit 0"),
        fake("c", "exit 0"),
    ];
    let ran = run_fakes("tp-all-pass", &fakes, &[]);
    assert_eq!(ran.code, Some(0), "{}", ran.all);
    assert!(
        ran.last_line().starts_with("3 個測試檔：3 過、0 不過"),
        "最後一行要是總結：{}",
        ran.all
    );
}

#[test]
fn one_failing_exits_one_prints_its_output_and_the_rest_still_run() {
    let fakes = [
        fake("a", "touch \"$M/$N\""),
        fake("b", "echo 這是-b-印的記號字; exit 3"),
        fake("c", "touch \"$M/$N\""),
    ];
    let ran = run_fakes("tp-one-fail", &fakes, &[]);
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(
        ran.all.contains("這是-b-印的記號字"),
        "要印出不過那個的完整輸出：{}",
        ran.all
    );
    for name in ["a", "c"] {
        assert!(
            ran.marks().join(name).exists(),
            "{name} 沒跑到：{}",
            ran.all
        );
    }
    assert!(
        ran.last_line().starts_with("3 個測試檔：2 過、1 不過"),
        "{}",
        ran.all
    );
}

/// 8 個各睡 0.5 秒，從開始、結束時間算最多同時幾個：要真的有同時跑，也不超過腳本寫的上限。
#[test]
fn runs_several_at_once_but_never_more_than_the_limit() {
    let body = "date +%s%N > \"$M/$N.start\"; sleep 0.5; date +%s%N > \"$M/$N.end\"";
    let names = ["p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8"];
    let fakes: Vec<Fake> = names.iter().map(|n| fake(n, body)).collect();
    let ran = run_fakes("tp-limit", &fakes, &[]);
    assert_eq!(ran.code, Some(0), "{}", ran.all);
    let mut events: Vec<(u128, i32)> = Vec::new();
    for n in names {
        events.push((read_ns(&ran.marks().join(format!("{n}.start"))), 1));
        events.push((read_ns(&ran.marks().join(format!("{n}.end"))), -1));
    }
    // 同一刻有結束也有開始時先算結束，不把剛好接棒算成多一個。
    events.sort();
    let (mut now, mut most) = (0, 0);
    for (_, d) in events {
        now += d;
        most = most.max(now);
    }
    let limit = ran.jobs();
    assert!(
        most >= 2 && most <= limit as i32,
        "最多同時 {most} 個，應該在 2 到 {limit} 之間"
    );
}

#[test]
fn each_test_runs_in_its_crate_dir_with_cargo_manifest_dir() {
    let fakes = [fake(
        "w",
        "pwd -P > \"$M/pwd\"; printf '%s' \"$CARGO_MANIFEST_DIR\" > \"$M/manifest\"",
    )];
    let ran = run_fakes("tp-cwd", &fakes, &[]);
    assert_eq!(ran.code, Some(0), "{}", ran.all);
    let crate_dir = ran.dir.join("crates/fake");
    let pwd = std::fs::read_to_string(ran.marks().join("pwd")).unwrap();
    assert_eq!(Path::new(pwd.trim()), crate_dir.canonicalize().unwrap());
    let manifest = std::fs::read_to_string(ran.marks().join("manifest")).unwrap();
    assert_eq!(manifest, crate_dir.display().to_string());
}

#[test]
fn count_mismatch_fails_and_prints_both_numbers() {
    let fakes = [
        fake("a", "exit 0"),
        fake("b", "exit 0"),
        fake("c", "exit 0"),
    ];
    let ran = run_fakes("tp-count", &fakes, &["--expect", "4"]);
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(
        ran.all
            .lines()
            .any(|l| l.contains('3') && l.contains('4') && l.contains("對不上")),
        "要有一行同時寫出 3 與 4：{}",
        ran.all
    );
    assert!(!ran.all.contains("過、"), "對不上時不該跑測試：{}", ran.all);
}

#[test]
fn empty_list_fails_without_printing_zero_failed() {
    let ran = run_fakes("tp-empty", &[], &[]);
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(ran.all.contains("沒有測試執行檔"), "{}", ran.all);
    assert!(!ran.all.contains("0 不過"), "{}", ran.all);
}

#[test]
fn bad_arguments_exit_two() {
    let dir = scratch("tp-args");
    for args in [&["--bogus"][..], &["--list"][..], &["--expect", "3"][..]] {
        let ran = run_script(&dir, args);
        assert_eq!(ran.code, Some(2), "{args:?}：{}", ran.all);
    }
}

/// 排第一個的假測試檔把跑它的那支 bash 砍掉：它沒回報，算不過；後面的照樣起、跑完，最後一行仍是總結。
/// 排第一個才抓得到「拿掉外層那層 bash」這種改壞（排最後時其他早就起了）。
#[test]
fn killed_runner_counts_as_failed_and_the_rest_still_run() {
    let limit = script_jobs(&scratch("tp-killed-probe"));
    let others: Vec<String> = (0..=limit).map(|i| format!("k{i}")).collect();
    let mut fakes = vec![fake("killer", "kill -9 \"$TEST_PARALLEL_RUNNER_PID\"")];
    fakes.extend(others.iter().map(|n| fake(n, "sleep 0.3; touch \"$M/$N\"")));
    let ran = run_fakes("tp-killed", &fakes, &[]);
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(ran.all.contains("沒有回報結果"), "{}", ran.all);
    for n in &others {
        assert!(ran.marks().join(n).exists(), "{n} 沒跑到：{}", ran.all);
    }
    let total = fakes.len();
    assert!(
        ran.last_line()
            .starts_with(&format!("{total} 個測試檔：{} 過、1 不過", total - 1)),
        "{}",
        ran.all
    );
}

/// 名字在單獨跑清單上的，要等其他全部結束才起。
#[test]
fn alone_one_starts_after_all_others_end() {
    let ran = run_fakes_edited(
        "tp-alone",
        &[
            fake("solo", "date +%s%N > \"$M/alone.start\""),
            fake("a", "sleep 0.3; date +%s%N > \"$M/$N.end\""),
            fake("b", "sleep 0.3; date +%s%N > \"$M/$N.end\""),
            fake("c", "sleep 0.3; date +%s%N > \"$M/$N.end\""),
        ],
        &[],
        |script| set_list(script, "alone=", "(solo)"),
    );
    assert_eq!(ran.code, Some(0), "{}", ran.all);
    let started = read_ns(&ran.marks().join("alone.start"));
    for n in ["a", "b", "c"] {
        let ended = read_ns(&ran.marks().join(format!("{n}.end")));
        assert!(started > ended, "單獨跑的比 {n} 先起了");
    }
}

/// 把腳本裡 `key` 開頭那行清單換成 `value`。
fn set_list(script: String, key: &str, value: &str) -> String {
    let old = script.lines().find(|l| l.starts_with(key)).unwrap();
    script.replace(old, &format!("{key}{value}"))
}

/// 先起清單寫了重複名字：多跑的那次不能把別人的不過抵銷掉。
#[test]
fn duplicate_in_first_list_does_not_hide_a_failure() {
    let fakes = [fake("a", "exit 1"), fake("b", "exit 0")];
    let ran = run_fakes_edited("tp-dup", &fakes, &[], |s| set_list(s, "first=", "(b b)"));
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(
        ran.last_line().starts_with("2 個測試檔：1 過、1 不過"),
        "{}",
        ran.all
    );
}

/// 清單寫了重複名字、全部都過：結果筆數比測試檔多，照樣算失敗。
#[test]
fn duplicate_in_first_list_fails_even_when_all_pass() {
    let fakes = [fake("a", "exit 0"), fake("b", "exit 0")];
    let ran = run_fakes_edited("tp-dup-pass", &fakes, &[], |s| {
        set_list(s, "first=", "(b b)")
    });
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(ran.all.contains("對不上"), "{}", ran.all);
}

/// 兩個以上測試檔沒回報時，名字之間用「、」隔開，不印成亂碼。
#[test]
fn several_missing_are_listed_readably() {
    let fakes = [
        fake("k1", "kill -9 \"$TEST_PARALLEL_RUNNER_PID\""),
        fake("k2", "kill -9 \"$TEST_PARALLEL_RUNNER_PID\""),
    ];
    let ran = run_fakes("tp-missing2", &fakes, &[]);
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(
        ran.all.contains("fake/k1、fake/k2") || ran.all.contains("fake/k2、fake/k1"),
        "{}",
        ran.all
    );
}

/// 單獨跑的測試檔讀標準輸入時讀到空的，不會吃掉排在它後面的那個。
#[test]
fn alone_one_reading_stdin_does_not_swallow_the_next() {
    let fakes = [fake("reader", "cat"), fake("next", "exit 0")];
    let ran = run_fakes_edited("tp-stdin", &fakes, &[], |s| {
        set_list(s, "alone=", "(reader next)")
    });
    assert_eq!(ran.code, Some(0), "{}", ran.all);
}

/// 名字同時在先起清單與單獨跑清單裡：只跑一次，而且照單獨跑。
#[test]
fn name_in_both_lists_runs_once_and_alone() {
    let ran = run_fakes_edited(
        "tp-both",
        &[
            fake("both", "date +%s%N >> \"$M/both.start\""),
            fake("a", "sleep 0.3; date +%s%N > \"$M/$N.end\""),
        ],
        &[],
        |script| set_list(set_list(script, "first=", "(both)"), "alone=", "(both)"),
    );
    assert_eq!(ran.code, Some(0), "{}", ran.all);
    let starts = std::fs::read_to_string(ran.marks().join("both.start")).unwrap();
    assert_eq!(starts.lines().count(), 1, "跑了不只一次：{}", ran.all);
    assert!(
        ran.last_line().starts_with("2 個測試檔：2 過、0 不過"),
        "{}",
        ran.all
    );
    let started: u128 = starts.trim().parse().unwrap();
    assert!(
        started > read_ns(&ran.marks().join("a.end")),
        "沒有照單獨跑"
    );
}
