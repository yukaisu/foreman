//! 守 `scripts/test-parallel.sh`（CI 用來讓好幾個測試檔同時跑的那支）：全過才回 0；有一個不過時
//! 回 1、印出它的完整輸出、其他照樣跑完；真的有同時跑但不超過上限；每個測試檔的工作資料夾
//! 與 `CARGO_MANIFEST_DIR` 跟 cargo test 一樣；測試檔數對不上、清單是空的、跑到一半被砍沒回報，
//! 都算失敗、不印假的「0 不過」；單獨跑清單上的等其他都結束才起。
//! 併成一支的 `all` 照原檔名拆開跑：名字互相包含的不會混，少回報一支、中途被砍、跟 `tests/*.rs` 對不上都算紅。
//! 只砍腳本那個程序時，正在跑的跟著停、後面的不再起。
//! 照名單少跑或只跑（`--skip`、`--only`）：沒跑的說得出幾個，名單不對就停下；紅的檔名寫出來給大檢查重跑用。
//! 分幾台跑（`--elsewhere`、`--no-doc`）：別處會跑的不跑、另外數，不在名單上的照跑；每一份編的都是全部，用同一道指令。
//! 照名單拿掉幾支測試（`--leave`）、一個檔跑太久就停掉、跑完寫下跑了幾個檔。
//! 最慢的十個測試檔：由慢到快最多十行，印在不過的輸出與總結前面；有摘要頁時也寫進去；檔很多時照樣印完總結。
//! 一次一套：同一把鎖被別套拿著就等；外面已經拿著時不等自己；測試起的常駐程式不會把鎖帶走。
//! 號碼牌：開頭就替自己拿一張、往下傳；外層已經有牌就不再拿。
//!
//! 邊界：把 repo 裡那支腳本複製到這支測試自己的暫存資料夾再跑（整套正在跑時，才不會寫到外面那次的
//! 結果檔與 target/test-logs/），帶 `--list` 給它一份清單，清單上的測試檔是小 sh 腳本。
//! 排隊的測試用自己的鎖檔（`FOREMAN_TEST_LOCK`），不碰真的那把。
//! 需要機器上有 bash、GNU xargs、awk、flock、ps（CI 的執行機與開發機都有）。
//! 保護不到：真的 cargo 清單抓得對不對（靠腳本自己對數、CI 日誌裡的兩個數字、整套真的跑一次）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "exec_file/mod.rs"]
mod exec_file;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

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
}

/// 這裡的假測試同時跑幾個：用 `FOREMAN_TEST_JOBS` 指定，不隨機器幾顆核心變。
const JOBS: usize = 3;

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

/// 把號碼牌程式也複製進去，牌資料夾開在這支自己的暫存、只有 `slots` 張：回牌資料夾。不複製的話腳本看不到
/// `scripts/ticket.mjs`，拿牌那段整個不跑（其他測試都這樣，才不碰這台真的號碼牌）。
fn with_tickets(dir: &Path, slots: usize) -> PathBuf {
    let ticket = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ticket.mjs");
    std::fs::copy(ticket, dir.join("scripts/ticket.mjs")).unwrap();
    let tickets = dir.join("tickets");
    std::fs::create_dir_all(&tickets).unwrap();
    std::fs::write(tickets.join("slots"), format!("{slots}\n")).unwrap();
    tickets
}

/// 帶上號碼牌的環境：牌資料夾、紀錄檔都在這支的暫存；排滿 `max_wait` 秒照跑。
fn ticket_env(cmd: &mut Command, dir: &Path, tickets: &Path, max_wait: &str) {
    cmd.env("FOREMAN_TICKETS", tickets)
        .env("FOREMAN_TICKET_LOG", dir.join("tickets.log"))
        .env("FOREMAN_TICKET_MAX_WAIT", max_wait)
        .env_remove("GITHUB_ACTIONS");
}

/// `ticket.mjs` 的子指令（不是起控制程式的那個 run）。
const TICKET_RUN: &str = "run";

/// 起 `program` 的指令，先清掉外面那次整套測試可能帶著的設定。
fn clean(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.env_remove("FOREMAN_TEST_LOCK")
        .env_remove("FOREMAN_TEST_FILE_MAX")
        // 外面那次檢查拿著號碼牌時會帶這兩個：不拿掉的話，這裡的腳本會以為已經有牌、或被叫別排。
        .env_remove("FOREMAN_TICKET_HELD_BY")
        .env_remove("FOREMAN_TICKET_SKIP")
        // 在 GitHub 上跑這支測試時它有值：不拿掉的話，假測試的最慢名單會寫進真的摘要頁。
        .env_remove("GITHUB_STEP_SUMMARY")
        .env("FOREMAN_TEST_JOBS", JOBS.to_string());
    cmd
}

fn run_script(dir: &Path, args: &[&str]) -> Ran {
    let mut cmd = clean("bash");
    cmd.arg(dir.join("scripts/test-parallel.sh")).args(args);
    finish(dir, cmd)
}

fn finish(dir: &Path, mut cmd: Command) -> Ran {
    ran(dir, cmd.output().unwrap())
}

fn ran(dir: &Path, out: Output) -> Ran {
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
    let list_path = write_fakes(&dir, fakes);
    let mut args = vec!["--list", list_path.to_str().unwrap()];
    args.extend_from_slice(extra);
    run_script(&dir, &args)
}

/// 寫出假測試檔，回它們的清單檔。
fn write_fakes(dir: &Path, fakes: &[Fake]) -> PathBuf {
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
        exec_file::write(&exe, &body);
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
    list_path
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

/// 8 個各睡 0.5 秒，從開始、結束時間算最多同時幾個：要真的有同時跑，也不超過 `JOBS`。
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
    assert!(
        most >= 2 && most <= JOBS as i32,
        "最多同時 {most} 個，應該在 2 到 {JOBS} 之間"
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
    let others: Vec<String> = (0..=JOBS).map(|i| format!("k{i}")).collect();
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

/// `worker_systemd`、`run_kill` 在腳本真正的名單上是單獨跑的：跟別的擠在一起時會變慢，冤枉變紅。
/// 用腳本原本的名單（不換成假的），從名單拿掉哪一支就紅。
#[test]
fn slow_sensitive_ones_wait_for_all_others() {
    for name in ["worker_systemd", "run_kill"] {
        let ran = run_fakes(
            &format!("tp-alone-{name}"),
            &[
                fake(name, "[ -e \"$M/a.end\" ] && [ -e \"$M/b.end\" ]"),
                fake("a", "sleep 0.3; : > \"$M/$N.end\""),
                fake("b", "sleep 0.3; : > \"$M/$N.end\""),
            ],
            &[],
        );
        assert_eq!(ran.code, Some(0), "{name}：別的還沒跑完就起了：{}", ran.all);
    }
}

/// 單獨跑的那個連包著它的那層都被砍（記憶體不夠時）：照樣走到總結，說出是哪個檔沒回報。
#[test]
fn alone_one_whose_wrapper_is_killed_still_gets_a_summary() {
    let ran = run_fakes_edited(
        "tp-alone-killed",
        &[
            fake(
                "solo",
                "kill -9 $(ps -o ppid= -p \"$TEST_PARALLEL_RUNNER_PID\") \"$TEST_PARALLEL_RUNNER_PID\"",
            ),
            fake("a", "exit 0"),
        ],
        &[],
        |script| set_list(script, "alone=", "(solo)"),
    );
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(
        ran.all.contains("1 個測試檔沒有回報結果：fake/solo"),
        "{}",
        ran.all
    );
    assert!(
        ran.last_line().starts_with("2 個測試檔：1 過、1 不過"),
        "{}",
        ran.all
    );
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

/// 沒指定時看核心數：2 核 8 個、4 核 6 個、8 核 16 個。`nproc` 換成假的。
#[test]
fn how_many_at_once_follows_the_number_of_cores() {
    for (cores, want) in [(2, 8), (4, 6), (8, 16)] {
        let dir = scratch(&format!("tp-cores-{cores}"));
        let list = write_fakes(&dir, &[fake("a", "exit 0")]);
        exec_file::write(
            &dir.join("bin/nproc"),
            &format!("#!/bin/sh\necho {cores}\n"),
        );
        let path = std::env::var("PATH").unwrap();
        let mut cmd = clean("bash");
        cmd.env_remove("FOREMAN_TEST_JOBS")
            .env("PATH", format!("{}:{path}", dir.join("bin").display()))
            .arg(dir.join("scripts/test-parallel.sh"))
            .arg("--list")
            .arg(list);
        let ran = finish(&dir, cmd);
        assert_eq!(ran.code, Some(0), "{}", ran.all);
        assert!(
            ran.last_line()
                .ends_with(&format!("（最多同時 {want} 個）")),
            "{cores} 核：{}",
            ran.all
        );
    }
}

/// 0 會讓 xargs 一次全起，所以跟不是數字的一樣不收。
#[test]
fn a_bad_job_count_exits_two() {
    for bad in ["0", "-1", "many", "１６", "99999999999999999999"] {
        let dir = scratch("tp-bad-jobs");
        let list = write_fakes(&dir, &[fake("a", "touch \"$M/ran\"")]);
        let mut cmd = clean("bash");
        cmd.env("FOREMAN_TEST_JOBS", bad)
            .arg(dir.join("scripts/test-parallel.sh"))
            .arg("--list")
            .arg(list);
        let ran = finish(&dir, cmd);
        assert_eq!(ran.code, Some(2), "{bad}：{}", ran.all);
        assert!(!ran.marks().join("ran").exists(), "{bad}：不該跑測試");
    }
}

/// 併成一支的 `all` 的假替身：會印 `--list`；被點名跑時把收到的名字記在 `$M/<檔名>`，再照 `then` 回報。
/// `then` 裡 `$F` 是檔名、`$#` 是收到幾支。
fn fake_all(tests: &str, then: &str) -> String {
    format!(
        "if [ \"$1\" = --list ]; then for t in {tests}; do echo \"$t: test\"; done; exit 0; fi\n\
         [ \"$1\" = --exact ] || exit 9\nshift\nF=${{1%%::*}}\necho \"$*\" >> \"$M/$F\"\n{then}"
    )
}

const REPORT_ALL: &str =
    "echo \"test result: ok. $# passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\"";

/// 跑一支假的 `all`（與 `others`）；`files` 是 crate 的 `tests/` 底下有哪些檔。
fn run_all(test: &str, files: &[&str], all: &str, others: &[Fake]) -> Ran {
    let dir = scratch(test);
    std::fs::create_dir_all(dir.join("crates/fake/tests/all")).unwrap();
    for f in files {
        std::fs::write(dir.join(format!("crates/fake/tests/{f}.rs")), "").unwrap();
    }
    let mut fakes = vec![fake("all", all)];
    fakes.extend(others.iter().map(|f| fake(f.name, f.body)));
    let list = write_fakes(&dir, &fakes);
    run_script(&dir, &["--list", list.to_str().unwrap()])
}

/// 一個檔起一次，只帶自己的測試：`worker_kill` 不會把 `run_and_worker_kill` 的也帶走。
#[test]
fn all_is_split_by_file_and_similar_names_do_not_mix() {
    let all = fake_all(
        "worker_kill::a run_and_worker_kill::a worker_kill::deep::b",
        // 測試自己又起的那支也會印結果，只有最後一行算數。
        &format!("echo 'test result: ok. 7 passed; 0 failed; 5 ignored; 0 measured'; {REPORT_ALL}"),
    );
    let ran = run_all(
        "tp-split",
        &["worker_kill", "run_and_worker_kill", "own"],
        &all,
        &[fake("own", "exit 0")],
    );
    assert_eq!(ran.code, Some(0), "{}", ran.all);
    let got = |f: &str| std::fs::read_to_string(ran.marks().join(f)).unwrap();
    assert_eq!(got("worker_kill"), "worker_kill::a worker_kill::deep::b\n");
    assert_eq!(got("run_and_worker_kill"), "run_and_worker_kill::a\n");
    assert!(
        ran.last_line().starts_with("3 個測試檔：3 過、0 不過"),
        "{}",
        ran.all
    );
}

/// 結束碼是 0 但少回報一支：算紅，說得出是哪個檔、差幾支。
#[test]
fn a_file_that_reports_fewer_tests_fails() {
    let all = fake_all(
        "a::one a::two b::one",
        "[ \"$F\" = a ] && set -- one; echo \"test result: ok. $# passed; 0 failed; 0 ignored; 0 measured\"",
    );
    let ran = run_all("tp-short", &["a", "b"], &all, &[]);
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(
        ran.all
            .contains("支數不對：fake/a 有 2 支測試，只回報了 1 支"),
        "{}",
        ran.all
    );
    assert!(
        ran.last_line().starts_with("2 個測試檔：1 過、1 不過"),
        "{}",
        ran.all
    );
}

/// 跑到一半整支結束，不管是被砍還是自己用 0 結束，都沒有結果那行：算紅。
#[test]
fn a_file_that_dies_halfway_fails() {
    for (how, then) in [("killed", "kill -9 $$"), ("exit0", "exit 0")] {
        let all = fake_all(
            "a::one b::one",
            &format!("if [ \"$F\" = a ]; then {then}; fi; {REPORT_ALL}"),
        );
        let ran = run_all(&format!("tp-half-{how}"), &["a", "b"], &all, &[]);
        assert_eq!(ran.code, Some(1), "{how}：{}", ran.all);
        assert!(
            ran.all.contains("==== 不過：fake/a") && ran.all.contains("只回報了 0 支"),
            "{how}：{}",
            ran.all
        );
        assert!(
            ran.last_line().starts_with("2 個測試檔：1 過、1 不過"),
            "{how}：{}",
            ran.all
        );
    }
}

/// 放行檔的名字帶這次的程序編號：上一次失敗時留下的假測試（最多活約 2 分鐘）不會被這次的放行。
fn go() -> String {
    format!("go-{}", std::process::id())
}

/// 假測試等放行檔出現才往下走；約 2 分鐘等不到就直接結束，不寫後面的記號：這裡中途失敗時不留下程序。
fn until_go() -> String {
    let go = go();
    format!(
        "n=0; while [ ! -e \"$M/{go}\" ]; do [ $n -lt 1200 ] || exit 1; sleep 0.1; n=$((n + 1)); done"
    )
}

/// 只砍腳本那個程序（別人看到「前面還有一套在跑（程序 N）」很自然會這樣做）：正在跑的一起停、後面的不再起，
/// 更不能不帶名字起 `all`（那等於每個檔各跑一次整套）；鎖也要放開。
/// 假測試等放行檔才寫 `.end`，砍完才放行：電腦忙、砍得晚時，它不會在被砍之前自己做完。
#[test]
fn killing_only_the_script_stops_everything() {
    let files = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let tests: Vec<String> = files.iter().map(|f| format!("{f}::one")).collect();
    let until_go = until_go();
    let all = format!(
        "[ \"$1\" = --exact ] && echo \"$2.\" >> \"$M/started\"\n{}",
        fake_all(
            &tests.join(" "),
            &format!("{until_go}; touch \"$M/$F.end\"; {REPORT_ALL}")
        )
    );
    let dir = scratch("tp-kill-script");
    std::fs::create_dir_all(dir.join("crates/fake/tests")).unwrap();
    for f in files {
        std::fs::write(dir.join(format!("crates/fake/tests/{f}.rs")), "").unwrap();
    }
    let list = write_fakes(&dir, &[fake("all", &all)]);
    let lock = dir.join("lock");
    let mut script = clean("bash")
        .arg(dir.join("scripts/test-parallel.sh"))
        .arg("--list")
        .arg(list)
        .env("FOREMAN_TEST_LOCK", &lock)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = || std::fs::read_to_string(dir.join("marks/started")).unwrap_or_default();
    let until = Instant::now() + Duration::from_secs(30);
    while started().lines().count() < JOBS {
        assert!(Instant::now() < until, "30 秒還沒起滿 {JOBS} 個");
        std::thread::sleep(Duration::from_millis(20));
    }
    // 讀輸出的那頭先走（接的 `tail` 被收掉、終端機關了）：說不出話也要停得下來。
    drop((script.stdout.take(), script.stderr.take()));
    let kill = Command::new("kill").arg(script.id().to_string()).status();
    assert!(kill.unwrap().success());
    assert_eq!(script.wait().unwrap().code(), Some(143));
    // 拿得到鎖，就是 xargs 與包著測試的那層都停了；沒停的話，它們一直等放行檔、鎖放不開。測試本身停了沒，看下面的 .end。
    let free = Command::new("flock")
        .args(["-w", "10"])
        .arg(&lock)
        .arg("true")
        .status()
        .unwrap();
    assert!(free.success(), "10 秒了鎖還沒放");
    // 放行：沒跟著停的，這時會寫出 .end。
    std::fs::write(dir.join("marks").join(go()), "").unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let got = started();
    assert_eq!(got.lines().count(), JOBS, "砍掉之後又起了新的：{got}");
    for f in files {
        assert!(
            !dir.join(format!("marks/{f}.end")).exists(),
            "{f} 沒有跟著停"
        );
    }
}

/// `tests/` 底下的檔跟拆出來的對不上（多一個、少一個）：不跑，直接紅並說出檔名。
#[test]
fn files_that_do_not_match_the_split_are_named() {
    let all = fake_all("a::one b::one", REPORT_ALL);
    let missing = run_all("tp-unlisted", &["a", "b", "forgot"], &all, &[]);
    let extra = run_all("tp-no-file", &["a"], &all, &[]);
    for (ran, says) in [(missing, "跑不到：forgot"), (extra, "沒有這個檔")] {
        assert_eq!(ran.code, Some(1), "{}", ran.all);
        assert!(ran.all.contains(says), "{}", ran.all);
        assert!(!ran.marks().join("a").exists(), "對不上時不該跑測試");
    }
}

/// 標了要人跑的（ignored）照樣算在支數裡，最後印出總共幾支沒跑。
#[test]
fn ignored_tests_are_counted_and_printed() {
    let all = fake_all(
        "a::one a::two b::one",
        "echo \"test result: ok. $(($# - 1)) passed; 0 failed; 1 ignored; 0 measured\"",
    );
    let own = "echo 'test result: ok. 4 passed; 0 failed; 3 ignored; 0 measured'";
    let ran = run_all("tp-ignored", &["a", "b", "own"], &all, &[fake("own", own)]);
    assert_eq!(ran.code, Some(0), "{}", ran.all);
    assert!(
        ran.all.contains("標了 ignore、這次沒直接跑：5 支"),
        "{}",
        ran.all
    );
}

/// 照 `shell`（裡面用 `$LOCK`、`$SCRIPT`、`$LIST`）起一套會排隊的。
fn queued(dir: &Path, lock: &Path, list: &Path, shell: &str) -> Command {
    let mut cmd = clean("timeout"); // 等到自己時會卡死：3 分鐘砍掉，回 124。要比 `until_go` 的 2 分鐘長
    cmd.args(["180", "bash", "-c", shell])
        .env("FOREMAN_TEST_LOCK", lock)
        .env("LOCK", lock)
        .env("SCRIPT", dir.join("scripts/test-parallel.sh"))
        .env("LIST", list);
    cmd
}

const PLAIN: &str = "exec bash \"$SCRIPT\" --list \"$LIST\"";
/// 最後一個指令會直接換成腳本，拿鎖的就是腳本自己。
const FD_NINE: &str = "exec 9>\"$LOCK\"; flock 9; bash \"$SCRIPT\" --list \"$LIST\"";
const FLOCK_O: &str = "flock -o \"$LOCK\" bash \"$SCRIPT\" --list \"$LIST\"";

#[test]
fn a_second_run_waits_for_the_first() {
    let (one, two) = (scratch("tp-queue-1"), scratch("tp-queue-2"));
    let lock = one.join("lock");
    // 第一套等放行才結束，看到第二套說在等才放行：只睡一下的話，電腦忙時第二套還沒來拿鎖，第一套就跑完了。
    let until_go = until_go();
    let body = format!("date +%s%N > \"$M/$N.start\"; {until_go}; date +%s%N > \"$M/$N.end\"");
    let list = write_fakes(&one, &[fake("a", &body)]);
    let first: Child = queued(&one, &lock, &list, PLAIN)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = one.join("marks/a.start");
    let until = Instant::now() + Duration::from_secs(30);
    while !started.exists() {
        assert!(Instant::now() < until, "第一套 30 秒還沒開始");
        std::thread::sleep(Duration::from_millis(20));
    }
    let list = write_fakes(&two, &[fake("a", "date +%s%N > \"$M/$N.start\"")]);
    let said = two.join("said");
    let out = std::fs::File::create(&said).unwrap();
    let mut second = queued(&two, &lock, &list, PLAIN)
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .spawn()
        .unwrap();
    let read = || std::fs::read_to_string(&said).unwrap();
    let until = Instant::now() + Duration::from_secs(60);
    while !read().contains("前面還有一套在跑") {
        let done = second.try_wait().unwrap();
        assert!(done.is_none(), "第二套沒等就跑完了：{}", read());
        assert!(Instant::now() < until, "第二套 60 秒還沒說在等：{}", read());
        std::thread::sleep(Duration::from_millis(20));
    }
    std::fs::write(one.join("marks").join(go()), "").unwrap();
    let code = second.wait().unwrap().code();
    let second = Ran {
        dir: two,
        code,
        stdout: read(),
        all: read(),
    };
    let first = ran(&one, first.wait_with_output().unwrap());
    assert_eq!(first.code, Some(0), "{}", first.all);
    assert_eq!(second.code, Some(0), "{}", second.all);
    assert!(!first.all.contains("等它"), "{}", first.all);
    assert!(
        second.all.contains("前面還有一套在跑（程序 ") && second.all.contains("輪到這套"),
        "{}",
        second.all
    );
    assert!(
        read_ns(&second.marks().join("a.start")) > read_ns(&first.marks().join("a.end")),
        "第一套還沒跑完，第二套就開始了"
    );
}

/// 外面已經拿著同一把鎖時不再排：不會自己等自己。號碼牌那段也走（拿牌前「先等整套測試那把鎖空了」不能等到外面那把）：
/// 認不出的話會等滿 60 秒才拿牌，印「排號碼牌之前先等」。
#[test]
fn a_run_inside_the_lock_does_not_wait_for_itself() {
    for (how, shell) in [("flock-o", FLOCK_O), ("fd-9", FD_NINE)] {
        let dir = scratch(&format!("tp-inside-{how}"));
        let tickets = with_tickets(&dir, 1);
        let list = write_fakes(&dir, &[fake("a", "exit 0")]);
        let mut cmd = queued(&dir, &dir.join("lock"), &list, shell);
        ticket_env(&mut cmd, &dir, &tickets, "60");
        let ran = finish(&dir, cmd);
        assert_eq!(ran.code, Some(0), "{how}（124 是卡死）：{}", ran.all);
        assert!(!ran.all.contains("等它"), "{how}：{}", ran.all);
        assert!(!ran.all.contains("排號碼牌之前先等"), "{how}：{}", ran.all);
    }
}

/// 測試留下的常駐程式還活著時，腳本結束後鎖要放得開。直接跑那次鎖檔一開始不存在。
#[test]
fn a_daemon_left_by_a_test_does_not_keep_the_lock() {
    /// 失敗時也把假的常駐程式收掉。
    struct Kill(String);
    impl Drop for Kill {
        fn drop(&mut self) {
            let _ = Command::new("kill").arg(&self.0).status();
        }
    }
    for (how, shell) in [("plain", PLAIN), ("fd-9", FD_NINE)] {
        let dir = scratch(&format!("tp-daemon-{how}"));
        let lock = dir.join("lock");
        assert!(!lock.exists());
        let body = "setsid sleep 300 > /dev/null 2>&1 & echo $! > \"$M/pid\"";
        let list = write_fakes(&dir, &[fake("a", body)]);
        let ran = finish(&dir, queued(&dir, &lock, &list, shell));
        assert_eq!(ran.code, Some(0), "{how}：{}", ran.all);
        let pid = std::fs::read_to_string(ran.marks().join("pid")).unwrap();
        let daemon = Kill(pid.trim().to_string());
        // 剛結束的那幾個子程序收掉要一點時間，最多等 5 秒。
        let free = (0..50).any(|_| {
            let ok = Command::new("flock")
                .arg("-n")
                .arg(&lock)
                .arg("true")
                .status()
                .unwrap()
                .success();
            if !ok {
                std::thread::sleep(Duration::from_millis(100));
            }
            ok
        });
        let args = std::fs::read(format!("/proc/{}/cmdline", daemon.0)).unwrap();
        assert!(
            args.starts_with(b"sleep"),
            "{how}：假的常駐程式已經不在，驗不到"
        );
        assert!(free, "{how}：鎖被測試起的常駐程式帶走了");
    }
}

/// 跑到一半測試名單不見了：剩下的檔算沒過、不起。不帶名字起 `all` 會變成每個檔各跑一次整套。
#[test]
fn a_file_whose_name_list_is_gone_is_not_run() {
    let files = ["a", "b", "c", "d", "e", "f"];
    let tests: Vec<String> = files.iter().map(|f| format!("{f}::one")).collect();
    let all = format!(
        "[ \"$1\" = --list ] || echo \"$2.\" >> \"$M/started\"\n{}",
        fake_all(
            &tests.join(" "),
            &format!("rm -rf \"$(dirname \"$RESULTS\")/names\"; sleep 0.3; {REPORT_ALL}")
        )
    );
    let ran = run_all("tp-no-names", &files, &all, &[]);
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(ran.all.contains("測試名單不見了"), "{}", ran.all);
    let started = std::fs::read_to_string(ran.marks().join("started")).unwrap();
    assert!(
        started.lines().all(|l| l.ends_with("::one.")),
        "有檔不帶名字就起了：{started}"
    );
}

/// 檔都起了名單才不見：沒回報的那個照樣算沒過，不能因為沒東西可比就當成過。
#[test]
fn a_name_list_gone_after_the_start_still_counts_what_ran() {
    let all = fake_all(
        "a::one b::one",
        &format!(
            "until [ -e \"$M/a\" ] && [ -e \"$M/b\" ]; do sleep 0.02; done\n\
             if [ \"$F\" = a ]; then rm -rf \"$(dirname \"$RESULTS\")/names\"; exit 0; fi; {REPORT_ALL}"
        ),
    );
    let ran = run_all("tp-names-gone-late", &["a", "b"], &all, &[]);
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(
        ran.all
            .contains("支數不對：fake/a 有 1 支測試，只回報了 0 支"),
        "{}",
        ran.all
    );
}

/// 鎖檔寫相對路徑時，照叫的人所在的資料夾算，跟外面拿的是同一把。
#[test]
fn a_relative_lock_path_is_the_callers() {
    let dir = scratch("tp-relative-lock");
    let list = write_fakes(&dir, &[fake("a", "exit 0")]);
    let mut cmd = queued(&dir, Path::new("lock"), &list, FLOCK_O);
    cmd.current_dir(dir.join("bin"));
    let ran = finish(&dir, cmd);
    assert_eq!(ran.code, Some(0), "{}", ran.all);
    assert!(dir.join("bin/lock").exists());
    assert!(!dir.join("lock").exists(), "另外開了一把鎖，等於沒排隊");
}

/// 名單檔寫好、跑三個假測試檔（a 會紅）。回跑完的結果與寫出來的紅名單（沒有就是 `None`）。
fn run_named(test: &str, flag: &str, names: &str) -> (Ran, Option<String>) {
    let dir = scratch(test);
    let fakes = [
        fake("a", "touch \"$M/$N\"; exit 1"),
        fake("b", "touch \"$M/$N\""),
        fake("c", "touch \"$M/$N\""),
    ];
    let list = write_fakes(&dir, &fakes);
    let named = dir.join("named");
    std::fs::write(&named, names).unwrap();
    // 上一次留下的：這次的結果不能混到它。
    let red = dir.join("target/checks/red-tests.txt");
    std::fs::create_dir_all(red.parent().unwrap()).unwrap();
    std::fs::write(&red, "上一次的\n").unwrap();
    let ran = run_script(
        &dir,
        &[
            "--list",
            list.to_str().unwrap(),
            flag,
            named.to_str().unwrap(),
        ],
    );
    (ran, std::fs::read_to_string(red).ok())
}

fn started(ran: &Ran) -> Vec<&'static str> {
    let there = |n: &&str| ran.marks().join(n).exists();
    ["a", "b", "c"].into_iter().filter(there).collect()
}

/// `--skip` 的不跑，總結說得出留了幾個；空的名單等於全跑。
#[test]
fn skipped_files_do_not_run_and_are_counted() {
    let (ran, red) = run_named("tp-skip", "--skip", "fake/a\nfake/c\n");
    assert_eq!((ran.code, red), (Some(0), None), "{}", ran.all);
    assert_eq!(started(&ran), ["b"]);
    let last = ran.last_line();
    assert!(
        last.starts_with("1 個測試檔：1 過、0 不過；2 個留給大檢查；"),
        "{last}"
    );

    let (ran, red) = run_named("tp-skip-none", "--skip", "");
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert_eq!(red.as_deref(), Some("fake/a\n"));
    assert_eq!(started(&ran), ["a", "b", "c"]);
    assert!(!ran.last_line().contains("留給大檢查"), "{}", ran.all);
}

/// `--only` 只跑點名的。
#[test]
fn only_the_named_files_run() {
    let (ran, red) = run_named("tp-only", "--only", "fake/b\n");
    assert_eq!((ran.code, red), (Some(0), None), "{}", ran.all);
    assert_eq!(started(&ran), ["b"]);
    let (ran, red) = run_named("tp-only-red", "--only", "fake/a\n");
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert_eq!(red.as_deref(), Some("fake/a\n"));
}

/// 拿它自己寫的紅名單來重跑：名單先讀進來才刪。
#[test]
fn its_own_red_list_can_be_used_as_only() {
    let dir = scratch("tp-own-red");
    let list = write_fakes(&dir, &[fake("a", "exit 1"), fake("b", "touch \"$M/$N\"")]);
    let red = dir.join("target/checks/red-tests.txt");
    let list = list.to_str().unwrap();
    assert_eq!(run_script(&dir, &["--list", list]).code, Some(1));
    let again = ["--list", list, "--only", red.to_str().unwrap()];
    std::fs::remove_file(dir.join("marks/b")).unwrap();
    let ran = run_script(&dir, &again);
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(!ran.marks().join("b").exists(), "{}", ran.all);
    assert_eq!(std::fs::read_to_string(&red).unwrap(), "fake/a\n");
}

/// 名單沒東西可跑、名字不認得：停下，不能變成少跑還算過，也不能留著上一次的紅名單。
#[test]
fn a_name_list_that_cannot_be_right_exits_two() {
    for (i, (flag, names)) in [
        ("--only", ""),
        ("--only", "\n"),
        ("--only", "fake/b\nfake/typo\n"),
        ("--skip", "b\n"),
        ("--skip", "fake/a\nfake/b\nfake/c\n"),
    ]
    .into_iter()
    .enumerate()
    {
        let (ran, red) = run_named(&format!("tp-names-{i}"), flag, names);
        assert_eq!(ran.code, Some(2), "{flag} {names:?}：{}", ran.all);
        assert_eq!(red, None, "{flag} {names:?}");
        assert!(started(&ran).is_empty(), "{flag} {names:?}");
    }
    // 紅名單裡的 `*` 不是檔名：說得出要整套重跑，不是「不認得」。
    let (ran, red) = run_named("tp-names-star", "--only", "fake/b\n*\n");
    assert_eq!((ran.code, red), (Some(2), None), "{}", ran.all);
    assert!(ran.all.contains("要整套重跑"), "{}", ran.all);
    assert!(!ran.all.contains("不認得"), "{}", ran.all);
    assert!(started(&ran).is_empty(), "{}", ran.all);
}

/// 兩種名單同時給：不知道要聽哪一個，停下。
#[test]
fn skip_and_only_together_exit_two() {
    let dir = scratch("tp-both-names");
    std::fs::write(dir.join("n"), "fake/a\n").unwrap();
    let n = dir.join("n");
    let n = n.to_str().unwrap();
    let ran = run_script(&dir, &["--skip", n, "--only", n]);
    assert_eq!(ran.code, Some(2), "{}", ran.all);
}

/// 不帶 `--list` 的那條路：文件範例沒過，同時有一個檔也紅。名單要有 `*`，不然只重跑那個檔，範例的紅就不見了。
/// `cargo` 是假的，照真的那支的格式回一個測試檔。
#[test]
fn a_red_doc_example_is_marked_too() {
    let dir = scratch("tp-doc");
    let list = write_fakes(&dir, &[fake("a", "exit 1")]);
    let exe = std::fs::read_to_string(list).unwrap();
    let exe = exe.split('\t').next().unwrap().to_string();
    exec_file::write(
        &dir.join("bin/cargo"),
        &format!(
            r#"#!/bin/sh
case "$*" in
metadata*) echo '{{"packages":[{{"targets":[{{"test":true,"kind":["test"]}}]}}]}}' ;;
*--no-run*) echo '{{"reason":"compiler-artifact","profile":{{"test":true}},"executable":"{exe}","manifest_path":"{}/crates/fake/Cargo.toml","target":{{"kind":["test"],"name":"a"}}}}' ;;
*--doc*) echo 範例壞了; exit 101 ;;
esac
"#,
            dir.display()
        ),
    );
    let path = std::env::var("PATH").unwrap();
    let mut cmd = clean("bash");
    cmd.env("PATH", format!("{}:{path}", dir.join("bin").display()))
        .env("FOREMAN_TEST_LOCK", dir.join("lock"))
        .arg(dir.join("scripts/test-parallel.sh"));
    let ran = finish(&dir, cmd);
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert!(ran.all.contains("範例壞了"), "{}", ran.all);
    let red = std::fs::read_to_string(dir.join("target/checks/red-tests.txt")).unwrap();
    assert_eq!(red, "fake/a\n*\n");
}

/// 分幾台跑時每一份都用同一道指令編全部：少編的話，要直接執行 `foreman-next`、`guard_ask` 的測試在那一台會紅。
/// `cargo` 是假的，記下每次怎麼被叫的，照真的那支的格式回三個測試檔。
#[test]
fn every_part_builds_everything() {
    let dir = scratch("tp-parts");
    let body = "touch \"$M/$N\"";
    let list = write_fakes(&dir, &[fake("a", body), fake("b", body), fake("c", body)]);
    let crate_dir = dir.join("crates/fake");
    let artifact = |line: &str| {
        let (exe, name) = (
            line.split('\t').next().unwrap(),
            line.rsplit('\t').next().unwrap(),
        );
        format!(
            r#"{{"reason":"compiler-artifact","profile":{{"test":true}},"executable":"{exe}","manifest_path":"{}/Cargo.toml","target":{{"kind":["test"],"name":"{name}"}}}}"#,
            crate_dir.display()
        )
    };
    let list = std::fs::read_to_string(list).unwrap();
    let built: Vec<String> = list.lines().map(artifact).collect();
    std::fs::write(dir.join("built"), built.join("\n")).unwrap();
    exec_file::write(
        &dir.join("bin/cargo"),
        &format!(
            r#"#!/bin/sh
echo "$*" >> '{0}/calls'
case "$*" in
metadata*) t='{{"test":true,"kind":["test"]}}'; echo "{{\"packages\":[{{\"targets\":[$t,$t,$t]}}]}}" ;;
*--no-run*) cat '{0}/built' ;;
esac
"#,
            dir.display()
        ),
    );
    let path = std::env::var("PATH").unwrap();
    let go = |args: &[&str]| {
        let _ = std::fs::remove_file(dir.join("calls"));
        for name in ["a", "b", "c"] {
            let _ = std::fs::remove_file(dir.join("marks").join(name));
        }
        let mut cmd = clean("bash");
        cmd.env("PATH", format!("{}:{path}", dir.join("bin").display()))
            .env("FOREMAN_TEST_LOCK", dir.join("lock"))
            .arg(dir.join("scripts/test-parallel.sh"))
            .args(args);
        let ran = finish(&dir, cmd);
        assert_eq!(ran.code, Some(0), "{args:?}：{}", ran.all);
        let calls = std::fs::read_to_string(dir.join("calls")).unwrap();
        let calls: Vec<String> = calls.lines().map(str::to_string).collect();
        (ran, calls)
    };
    let name = |file: &str, text: &str| {
        std::fs::write(dir.join(file), text).unwrap();
        dir.join(file).to_str().unwrap().to_string()
    };
    let (skip, away) = (name("skip", "fake/a\n"), name("away", "fake/a\nfake/b\n"));
    let (whole, plain) = go(&[]);
    assert_eq!(started(&whole), ["a", "b", "c"]);
    assert_eq!(
        plain[0],
        "test --workspace --locked --no-run --message-format=json-render-diagnostics"
    );
    assert!(!plain.iter().any(|c| c.contains("--examples")), "{plain:?}");
    assert!(plain.iter().any(|c| c.ends_with("--doc")), "{plain:?}");
    // 第 1 份：範例測試照跑，三次叫 cargo 都一樣。兩份名單都寫的算留給大檢查；沒寫到的 c 照跑。
    let (first, calls) = go(&["--skip", &skip, "--elsewhere", &away]);
    assert_eq!(
        (started(&first), &calls),
        (vec!["c"], &plain),
        "{}",
        first.all
    );
    let says = "1 個測試檔：1 過、0 不過；文件裡的範例測試：過；1 個留給大檢查；1 個別處跑；跑了 ";
    assert!(first.last_line().starts_with(says), "{}", first.all);
    // 其他份：只少範例測試那一次。
    let (other, calls) = go(&["--elsewhere", &away, "--no-doc"]);
    assert_eq!(started(&other), ["c"], "{}", other.all);
    assert_eq!(calls[..], plain[..plain.len() - 1], "{}", other.all);
    let says = "1 個測試檔：1 過、0 不過；2 個別處跑；跑了 ";
    assert!(other.last_line().starts_with(says), "{}", other.all);

    // 這一次真的編出來的旁邊，那兩支都要在，而且是跑得起來的程式。
    let real = Path::new(env!("CARGO_BIN_EXE_foreman"))
        .parent()
        .unwrap()
        .join("examples");
    for name in ["foreman-next", "guard_ask"] {
        let help =
            "先編：cargo build --locked -p foreman --example foreman-next --example guard_ask";
        assert!(
            real.join(name).exists(),
            "找不到 {}；{help}",
            real.join(name).display()
        );
        let out = Command::new(real.join(name))
            .arg("--list")
            .stdin(Stdio::null())
            .output();
        // 編成測試程式的話，`--list` 會列出 0 支測試、結束碼 0。
        let text = String::from_utf8_lossy(&out.unwrap().stdout).into_owned();
        assert!(!text.contains(" tests, "), "{name} 編成測試程式了：{text}");
    }
}

/// 別處跑的那份名單跟 `--skip` 一樣嚴：名字不認得就停。不能跟只跑幾個的混用。
#[test]
fn a_wrong_elsewhere_list_stops_before_running() {
    let (ran, _) = run_named("tp-away-typo", "--elsewhere", "fake/typo\n");
    assert_eq!((ran.code, started(&ran).len()), (Some(2), 0), "{}", ran.all);
    let (ran, _) = run_named("tp-away-none", "--elsewhere", "");
    assert_eq!(started(&ran), ["a", "b", "c"], "{}", ran.all);
    assert!(!ran.last_line().contains("別處跑"), "{}", ran.all);
    let dir = scratch("tp-away-only");
    std::fs::write(dir.join("n"), "fake/a\n").unwrap();
    let n = dir.join("n");
    let n = n.to_str().unwrap();
    for more in [&["--elsewhere", n][..], &["--no-doc"]] {
        let ran = run_script(&dir, &[&["--only", n], more].concat());
        assert_eq!(ran.code, Some(2), "{}", ran.all);
    }
}

/// 起測試的那層自己出錯（`xargs` 換成跑完回 5 的）：每個檔都過也不能算過，而且說不出是哪個檔。
#[test]
fn a_failing_launcher_is_marked_too() {
    let dir = scratch("tp-xargs");
    let list = write_fakes(&dir, &[fake("a", "exit 0")]);
    exec_file::write(
        &dir.join("bin/xargs"),
        "#!/bin/bash\n/usr/bin/xargs \"$@\"\nexit 5\n",
    );
    let path = std::env::var("PATH").unwrap();
    let mut cmd = clean("bash");
    cmd.env("PATH", format!("{}:{path}", dir.join("bin").display()))
        .arg(dir.join("scripts/test-parallel.sh"))
        .arg("--list")
        .arg(list);
    let ran = finish(&dir, cmd);
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    let red = std::fs::read_to_string(dir.join("target/checks/red-tests.txt")).unwrap();
    assert_eq!(red, "*\n");
}

/// 除了紅的檔，還有說不出是哪個檔的紅時，名單多一行 `*`：只重跑名單上的會漏掉它。
#[test]
fn a_red_without_a_file_name_is_marked() {
    let fakes = [fake("a", "exit 1"), fake("b", "exit 0")];
    let ran = run_fakes_edited("tp-star", &fakes, &[], |s| set_list(s, "first=", "(b b)"));
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    let red = std::fs::read_to_string(ran.dir.join("target/checks/red-tests.txt")).unwrap();
    assert_eq!(red, "fake/a\n*\n");
    // 沒回報的那個說得出名字。
    let fakes = [fake("k", "kill -9 \"$TEST_PARALLEL_RUNNER_PID\"")];
    let ran = run_fakes("tp-red-missing", &fakes, &[]);
    let red = std::fs::read_to_string(ran.dir.join("target/checks/red-tests.txt")).unwrap();
    assert_eq!(red, "fake/k\n");
}

/// 兩個檔、`worker_kill` 有兩支的 `all`，帶 `leave` 這份名單（與 `extra`）跑。
fn run_leaving(test: &str, leave: &str, extra: &[(&str, &str)]) -> Ran {
    let dir = scratch(test);
    std::fs::create_dir_all(dir.join("crates/fake/tests/all")).unwrap();
    for f in ["worker_kill", "run_and_worker_kill", "own"] {
        std::fs::write(dir.join(format!("crates/fake/tests/{f}.rs")), "").unwrap();
    }
    let all = fake_all(
        "worker_kill::a worker_kill::ab run_and_worker_kill::a",
        REPORT_ALL,
    );
    let list = write_fakes(&dir, &[fake("all", &all), fake("own", "exit 0")]);
    std::fs::write(dir.join("leave"), leave).unwrap();
    std::fs::create_dir_all(dir.join("target/checks")).unwrap();
    std::fs::write(dir.join("target/checks/ran.txt"), "99\n").unwrap();
    let mut args = vec!["--list".to_string(), list.display().to_string()];
    args.extend([
        "--leave".to_string(),
        dir.join("leave").display().to_string(),
    ]);
    for (flag, names) in extra {
        std::fs::write(dir.join("names"), names).unwrap();
        args.extend([flag.to_string(), dir.join("names").display().to_string()]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    run_script(&dir, &args)
}

fn files_ran(ran: &Ran) -> Option<String> {
    std::fs::read_to_string(ran.dir.join("target/checks/ran.txt")).ok()
}

/// 名單上的那支不跑，名字像的照跑，支數照拿掉之後的核對；可以跟 `--only`、`--skip` 一起用。
#[test]
fn tests_on_the_leave_list_are_not_run() {
    let leave = "# 原因\n\nfake/worker_kill::a\n";
    for (test, extra, files) in [
        ("tp-leave", None, "3\n"),
        (
            "tp-leave-only",
            Some(("--only", "fake/worker_kill\n")),
            "1\n",
        ),
        ("tp-leave-skip", Some(("--skip", "fake/own\n")), "2\n"),
        // 這次沒要跑那個檔：不算不認得。
        ("tp-leave-other", Some(("--only", "fake/own\n")), "1\n"),
    ] {
        let ran = run_leaving(test, leave, extra.as_slice());
        assert_eq!(ran.code, Some(0), "{test}：{}", ran.all);
        assert_eq!(files_ran(&ran).as_deref(), Some(files), "{test}");
        let got = |f: &str| std::fs::read_to_string(ran.marks().join(f)).ok();
        if test == "tp-leave-other" {
            assert_eq!(got("worker_kill"), None);
            continue;
        }
        assert_eq!(
            got("worker_kill").as_deref(),
            Some("worker_kill::ab\n"),
            "{test}"
        );
        let other = (test != "tp-leave-only").then_some("run_and_worker_kill::a\n");
        assert_eq!(got("run_and_worker_kill").as_deref(), other, "{test}");
    }
    let ran = run_leaving("tp-leave-none", "# 只有原因\n", &[]);
    assert_eq!(ran.code, Some(0), "空的等於全跑：{}", ran.all);
}

/// 不認得的名字、整個檔都被拿掉：停下，不跑，不留著上一次的數字。
#[test]
fn a_wrong_leave_list_stops_before_running() {
    for (leave, says) in [
        (
            "fake/worker_kill::gone\n",
            "不認得的測試：fake/worker_kill::gone",
        ),
        ("worker_kill::a\n", "不認得的測試"),
        // 自己編成一支的檔列不出裡面有哪些測試。
        ("fake/own::a\n", "不認得的測試"),
        ("fake/run_and_worker_kill::a\n", "一支測試都不剩"),
    ] {
        let ran = run_leaving("tp-leave-wrong", leave, &[]);
        assert_eq!(ran.code, Some(2), "{leave}：{}", ran.all);
        assert!(ran.all.contains(says), "{leave}：{}", ran.all);
        assert_eq!(files_ran(&ran), None, "{leave}");
        assert_eq!(
            std::fs::read_dir(ran.marks()).unwrap().count(),
            0,
            "{leave}"
        );
    }
}

/// 有檔不過也寫下跑了幾個；停在參數時沒有這份檔。
#[test]
fn how_many_files_ran_is_written_even_when_one_fails() {
    let ran = run_fakes("tp-ran", &[fake("a", "exit 1"), fake("b", "exit 0")], &[]);
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    assert_eq!(files_ran(&ran).as_deref(), Some("2\n"));
    assert_eq!(run_script(&ran.dir, &["--bogus"]).code, Some(2));
    assert_eq!(files_ran(&ran), None, "留著上一次的數字");
}

/// 永遠不結束的那個到時限停掉、算不過，它開的子程式也停（不理 TERM 的也一樣）；別的照跑，鎖放得開。
#[test]
fn a_file_that_never_ends_is_stopped_and_fails() {
    let dir = scratch("tp-late");
    let forever = "echo $$ > \"$M/$N.top\"; sh -c 'trap \"\" TERM; echo $$ > \"$0\"; while :; do sleep 1; done' \"$M/$N.child\" & wait";
    // 被停掉時用 0 結束的也不能當成過。
    let polite = "trap 'exit 0' TERM; while :; do sleep 0.1; done";
    let list = write_fakes(
        &dir,
        &[
            fake("forever", forever),
            fake("polite", polite),
            fake("quick", "touch \"$M/$N\""),
        ],
    );
    let lock = dir.join("lock");
    let mut cmd = queued(&dir, &lock, &list, PLAIN);
    cmd.env("FOREMAN_TEST_FILE_MAX", "2");
    let start = Instant::now();
    let ran = finish(&dir, cmd);
    assert!(start.elapsed() < Duration::from_secs(60), "停太久");
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    for name in ["forever", "polite"] {
        let says = format!("超過 2 秒，停掉了：fake/{name}");
        assert!(ran.all.contains(&says), "{}", ran.all);
    }
    assert!(
        ran.last_line().starts_with("3 個測試檔：1 過、2 不過"),
        "{}",
        ran.all
    );
    assert!(ran.marks().join("quick").exists());
    for who in ["forever.top", "forever.child"] {
        let pid = std::fs::read_to_string(ran.marks().join(who)).unwrap();
        let alive = Path::new("/proc").join(pid.trim()).exists();
        assert!(!alive, "{who} 還活著");
    }
    let free = Command::new("flock")
        .arg("-n")
        .arg(&lock)
        .arg("true")
        .status();
    assert!(free.unwrap().success(), "鎖沒放開");
}

#[test]
fn a_bad_time_limit_exits_two() {
    for bad in ["0", "-1", "5m", "１０", ""] {
        let dir = scratch("tp-bad-limit");
        let list = write_fakes(&dir, &[fake("a", "touch \"$M/ran\"")]);
        let mut cmd = clean("bash");
        cmd.env("FOREMAN_TEST_FILE_MAX", bad)
            .arg(dir.join("scripts/test-parallel.sh"))
            .arg("--list")
            .arg(list);
        let ran = finish(&dir, cmd);
        // 空的等於沒設。
        let want = if bad.is_empty() { 0 } else { 2 };
        assert_eq!(ran.code, Some(want), "{bad}：{}", ran.all);
    }
}

/// 號碼牌（scripts/ticket.mjs）：開頭替腳本自己拿一張、帶 `FOREMAN_TICKET_HELD_BY` 往下傳；
/// 外層已經拿著（`ticket.mjs run -- …` 包起來）就不再拿，往下傳的照舊是外層的。牌資料夾是這支自己的暫存，張數 1：
/// 外層有牌卻又去排的話會排滿 5 秒才照跑，印「排滿」。
#[test]
fn takes_a_ticket_first_unless_the_outside_has_one() {
    let node = String::from_utf8(
        Command::new("bash")
            .args(["-c", "command -v node"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let node = node.trim();
    assert!(!node.is_empty(), "這台機器找不到 node，要先裝");
    let body = "echo \"$FOREMAN_TICKET_HELD_BY\" > \"$M/held\"; cat \"$FOREMAN_TICKETS/slot-0.who\" > \"$M/who\"";
    for outside in [false, true] {
        let dir = scratch(if outside {
            "tp-ticket-outside"
        } else {
            "tp-ticket"
        });
        let tickets = with_tickets(&dir, 1);
        let list = write_fakes(&dir, &[fake("a", body)]);
        let script = dir.join("scripts/test-parallel.sh");
        let mut cmd = clean(if outside { node } else { "bash" });
        if outside {
            cmd.arg(dir.join("scripts/ticket.mjs"))
                .args([TICKET_RUN, "--", "bash"]);
        }
        cmd.arg(&script)
            .arg("--list")
            .arg(&list)
            .env("FOREMAN_TEST_LOCK", dir.join("lock"));
        ticket_env(&mut cmd, &dir, &tickets, "5");
        let out = cmd.output().unwrap();
        let ran = ran(&dir, out);
        assert_eq!(ran.code, Some(0), "{}", ran.all);
        assert!(!ran.all.contains("排滿"), "外層有牌還去排：{}", ran.all);
        let held = std::fs::read_to_string(ran.marks().join("held")).unwrap();
        let who = std::fs::read_to_string(ran.marks().join("who")).unwrap();
        let owner = who.lines().find_map(|l| l.strip_prefix("owner=")).unwrap();
        // 外層有牌時牌是外層那支 node 的，腳本沒有另外拿（只有一張，拿了就是它的），往下傳的照舊是外層那張的主人
        // （改成腳本自己的話，裡面的 cargo 快查認不出、每個 rustc 都要多問一次）。
        let what = if outside {
            "what=bash "
        } else {
            "what=test-parallel.sh"
        };
        assert!(who.contains(what), "{who}");
        assert_eq!(owner, held.trim(), "往下傳的要是牌的主人：{who}");
    }
}

const SLOWEST: &str = "最慢的十個測試檔（只列、不擋）：";

/// 「最慢的十個」那段：回（那段在第幾行、每行的秒數與名字）。
fn slowest(out: &str) -> (usize, Vec<(f64, String)>) {
    let lines: Vec<&str> = out.lines().collect();
    let at = lines.iter().position(|l| *l == SLOWEST).expect(out);
    let rows = lines[at + 1..]
        .iter()
        .take_while(|l| l.starts_with("  "))
        .map(|l| {
            let (secs, name) = l.trim().split_once(" 秒  ").expect(l);
            (secs.trim().parse().expect(l), name.to_string())
        })
        .collect();
    (at, rows)
}

#[test]
fn the_ten_slowest_come_first_before_failures_and_the_summary() {
    // 秒數寫死（每個檔各不相同、跟跑的先後無關）：不靠哪個假測試真的比較慢，排錯、沒排都看得出來。
    let secs = |i: usize| (i * 7 % 12) as f64 + 0.5;
    let names: Vec<String> = (0..12).map(|i| format!("t{i:02}")).collect();
    let bodies: Vec<String> = (0..12)
        .map(|i| {
            let then = if i == 5 {
                "echo 這是不過的輸出; exit 1"
            } else {
                "exit 0"
            };
            format!("echo {} > \"$M/$N.secs\"; {then}", secs(i))
        })
        .collect();
    let fakes: Vec<Fake> = names.iter().zip(&bodies).map(|(n, b)| fake(n, b)).collect();
    let marks = Path::new(env!("CARGO_TARGET_TMPDIR")).join("tp-slowest/marks");
    let ran = run_fakes_edited("tp-slowest", &fakes, &[], |script| {
        let timed =
            "  secs=$(awk -v s=\"$s\" -v e=\"$(date +%s.%N)\" 'BEGIN { printf \"%.1f\", e - s }')";
        assert!(script.contains(timed), "算秒數那行改了，這支測試要跟著改");
        script.replace(
            timed,
            &format!(
                "  secs=$(cat '{}'/\"${{show#fake/}}\".secs)",
                marks.display()
            ),
        )
    });
    assert_eq!(ran.code, Some(1), "{}", ran.all);
    let (at, rows) = slowest(&ran.stdout);
    let mut want: Vec<(f64, String)> = (0..12)
        .map(|i| (secs(i), format!("fake/{}", names[i])))
        .collect();
    want.sort_by(|a, b| b.0.total_cmp(&a.0));
    want.truncate(10);
    assert_eq!(rows, want, "{}", ran.stdout);
    let lines: Vec<&str> = ran.stdout.lines().collect();
    let failed = lines
        .iter()
        .position(|l| *l == "==== 不過：fake/t05")
        .expect(&ran.stdout);
    let summary = lines
        .iter()
        .position(|l| l.starts_with("12 個測試檔："))
        .expect(&ran.stdout);
    assert!(at < failed && failed < summary, "{}", ran.stdout);
}

#[test]
fn fewer_than_ten_lists_them_all_and_goes_to_the_summary_page() {
    let dir = scratch("tp-slowest-few");
    let list = write_fakes(
        &dir,
        &[
            fake("a", "exit 0"),
            fake("b", "exit 0"),
            fake("c", "exit 0"),
        ],
    );
    let page = dir.join("summary.md");
    let mut cmd = clean("bash");
    cmd.arg(dir.join("scripts/test-parallel.sh"))
        .args(["--list", list.to_str().unwrap()])
        .env("GITHUB_STEP_SUMMARY", &page);
    let ran = finish(&dir, cmd);
    assert_eq!(ran.code, Some(0), "{}", ran.all);
    let (_, rows) = slowest(&ran.stdout);
    let mut got: Vec<&str> = rows.iter().map(|(_, n)| n.as_str()).collect();
    got.sort_unstable();
    assert_eq!(got, ["fake/a", "fake/b", "fake/c"]);
    let page = std::fs::read_to_string(&page).unwrap();
    assert!(page.starts_with("最慢的十個測試檔：\n```\n"), "{page}");
    assert_eq!(
        page.lines().filter(|l| l.contains(" 秒  fake/")).count(),
        3,
        "{page}"
    );
}

/// 檔很多時取前十不能讓整支停在中途（取前十的那道先結束、前面那道寫不出去）：照樣印完總結、寫下跑了幾個。
#[test]
fn many_test_files_still_reach_the_summary() {
    let names: Vec<String> = (0..400).map(|i| format!("m{i:03}")).collect();
    let fakes: Vec<Fake> = names.iter().map(|n| fake(n, "exit 0")).collect();
    let ran = run_fakes("tp-slowest-many", &fakes, &[]);
    assert_eq!(ran.code, Some(0), "{}", ran.all);
    assert_eq!(slowest(&ran.stdout).1.len(), 10);
    assert!(
        ran.last_line().starts_with("400 個測試檔：400 過、0 不過"),
        "{}",
        ran.all
    );
    let count = std::fs::read_to_string(ran.dir.join("target/checks/ran.txt")).unwrap();
    assert_eq!(count.trim(), "400");
}
