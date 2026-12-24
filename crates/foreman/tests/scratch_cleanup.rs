//! 測試暫存資料夾的收尾（`scratch`）：過了就刪、沒過留著並印路徑；建在 TMPDIR 指的地方，沒設時建在記憶體的 `/dev/shm`；
//! 每支測試程式第一次建資料夾時清掉「建它的程式已不在、一小時沒動」的殘留，掃 TMPDIR、`/tmp`、`/dev/shm` 三處。
//! 叫過 `keep` 的資料夾過了也留著（別支測試還要經過它裡面的路徑），只有它不受影響、同一支的其他資料夾照刪。
//!
//! 「過與沒過」要等測試執行緒結束才看得到，所以用 `current_exe()` 起自己跑兩支 `#[ignore]` 小幫手
//! （一支過、一支 panic），子程式的 TMPDIR 指到這支測試自己的資料夾，跑完看裡面剩什麼。
//! 小幫手沒帶 `SCRATCH_PROBE` 就直接結束，有人跑 `--ignored` 也不會紅。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "scratch/mod.rs"]
mod scratch;

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

const PROBE: &str = "SCRATCH_PROBE";

/// 小幫手把一行字加到 `SCRATCH_PROBE` 指的檔；沒帶就回 false（不是被主測試叫起來的）。
fn report(line: &str) -> bool {
    let Some(path) = std::env::var_os(PROBE) else {
        return false;
    };
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    f.write_all(format!("{line}\n").as_bytes()).unwrap();
    true
}

#[test]
#[ignore = "只給 scratch_cleanup 自己起子程式用"]
fn helper_pass() {
    if std::env::var_os(PROBE).is_none() {
        return;
    }
    let dir = scratch::make("foreman-store", "helper-pass");
    report(&format!("pass {}", dir.display()));
}

#[test]
#[ignore = "只給 scratch_cleanup 自己起子程式用"]
fn helper_fail() {
    if std::env::var_os(PROBE).is_none() {
        return;
    }
    let dir = scratch::make("foreman-store", "helper-fail");
    report(&format!("fail {}", dir.display()));
    panic!("小幫手故意失敗");
}

#[test]
#[ignore = "只給 scratch_cleanup 自己起子程式用"]
fn helper_keep() {
    if std::env::var_os(PROBE).is_none() {
        return;
    }
    let kept = scratch::make("foreman-store", "helper-kept");
    let other = scratch::make("foreman-store", "helper-other");
    scratch::keep(&kept);
    report(&format!("kept {}", kept.display()));
    report(&format!("other {}", other.display()));
}

#[test]
#[ignore = "只給 scratch_cleanup 自己起子程式用"]
fn helper_roots() {
    if std::env::var_os(PROBE).is_none() {
        return;
    }
    for root in scratch::roots() {
        report(&root.display().to_string());
    }
}

/// 一個已經結束的程序編號：起一支 `true` 等它結束。
fn dead_pid() -> u32 {
    let mut child = Command::new("true").spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    assert!(!scratch::alive(pid), "{pid} 剛結束卻還在");
    pid
}

/// 在 `root` 底下建一個資料夾，修改時間設成 `age` 以前。
fn aged(root: &Path, name: &str, age: Duration) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    File::open(&dir)
        .unwrap()
        .set_modified(SystemTime::now() - age)
        .unwrap();
    dir
}

const TWO_HOURS: Duration = Duration::from_secs(2 * 60 * 60);

/// 起自己跑 `tests` 那幾支小幫手，TMPDIR 指到 `tmpdir`（`None` 是拿掉這個設定）；回（小幫手記下的行, 整段輸出）。
fn run_self(
    tmpdir: Option<&Path>,
    probe: &Path,
    tests: &[&str],
    threads: usize,
) -> (Vec<String>, String) {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--ignored", "--exact"])
        .args(tests.iter().map(|t| scratch::test_name(module_path!(), t)))
        .arg(format!("--test-threads={threads}"))
        .env(PROBE, probe);
    match tmpdir {
        Some(t) => cmd.env("TMPDIR", t),
        None => cmd.env_remove("TMPDIR"),
    };
    let out = cmd.output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let lines = std::fs::read_to_string(probe)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    (lines, text)
}

fn pass_removed_fail_kept(threads: usize) {
    let t = scratch::make("foreman-store", &format!("helpers-{threads}"));
    let left = aged(&t, &format!("foreman-store-{}-old", dead_pid()), TWO_HOURS);
    let probe = t.join("probe.txt");
    let (lines, text) = run_self(Some(&t), &probe, &["helper_pass", "helper_fail"], threads);
    let find = |tag: &str| -> PathBuf {
        let line = lines
            .iter()
            .find_map(|l| l.strip_prefix(&format!("{tag} ")))
            .unwrap_or_else(|| panic!("小幫手 {tag} 沒回報；輸出：\n{text}"));
        PathBuf::from(line)
    };
    let pass = find("pass");
    let fail = find("fail");
    assert_eq!(pass.parent(), Some(t.as_path()), "過的建在 TMPDIR 底下");
    assert_eq!(fail.parent(), Some(t.as_path()), "沒過的建在 TMPDIR 底下");
    assert!(!pass.exists(), "過了的資料夾要刪掉：{}", pass.display());
    assert!(fail.exists(), "沒過的資料夾要留著：{}", fail.display());
    assert!(
        text.contains(&format!("留著給查：{}", fail.display())),
        "失敗訊息裡要印留下的路徑；輸出：\n{text}"
    );
    assert!(
        !text.contains(&format!("留著給查：{}", pass.display())),
        "過的那支不該印；輸出：\n{text}"
    );
    assert!(!left.exists(), "第一次建資料夾時要清掉 TMPDIR 裡的舊殘留");
}

#[test]
fn keep_survives_a_pass_and_only_that_one() {
    let t = scratch::make("foreman-store", "keep");
    let probe = t.join("probe.txt");
    let (lines, text) = run_self(Some(&t), &probe, &["helper_keep"], 1);
    let find = |tag: &str| -> PathBuf {
        let line = lines
            .iter()
            .find_map(|l| l.strip_prefix(&format!("{tag} ")))
            .unwrap_or_else(|| panic!("小幫手 {tag} 沒回報；輸出：\n{text}"));
        PathBuf::from(line)
    };
    assert!(find("kept").exists(), "叫過 keep 的過了也要留著");
    assert!(!find("other").exists(), "同一支沒叫 keep 的照刪");
}

#[test]
fn pass_removed_fail_kept_one_thread() {
    pass_removed_fail_kept(1);
}

#[test]
fn pass_removed_fail_kept_two_threads() {
    pass_removed_fail_kept(2);
}

#[test]
fn sweep_removes_only_dead_and_old() {
    let root = scratch::make("foreman-store", "sweep");
    let dead = dead_pid();
    let me = std::process::id();
    let gone = aged(&root, &format!("foreman-store-{dead}-old"), TWO_HOURS);
    let gone_kill = aged(&root, &format!("foreman-run-kill-{dead}"), TWO_HOURS);
    let fresh = aged(&root, &format!("foreman-store-{dead}-new"), Duration::ZERO);
    let mine = aged(&root, &format!("foreman-store-{me}-old"), TWO_HOURS);
    let other = aged(&root, "foreman-demo.db-runs", TWO_HOURS);
    let no_pid = aged(&root, "foreman-store-abc-x", TWO_HOURS);
    scratch::sweep(&root, SystemTime::now());
    assert!(!gone.exists(), "程式已不在、兩小時沒動的要刪");
    assert!(
        !gone_kill.exists(),
        "舊寫法 foreman-run-kill-<編號> 的殘留也要刪"
    );
    assert!(fresh.exists(), "剛動過的要留（一小時內）");
    assert!(mine.exists(), "程式還在的要留");
    assert!(other.exists(), "名字不是測試資料夾的要留");
    assert!(no_pid.exists(), "開頭後面不是程序編號的要留");
}

#[test]
fn roots_cover_tmpdir_tmp_and_shm_once_each() {
    let t = scratch::make("foreman-store", "roots");
    let shm = Path::new("/dev/shm").is_dir();

    let probe = t.join("same.txt");
    let (lines, text) = run_self(Some(Path::new("/tmp/")), &probe, &["helper_roots"], 1);
    let mut want = vec!["/tmp".to_string()];
    if shm {
        want.push("/dev/shm".to_string());
    }
    assert_eq!(lines, want, "TMPDIR=/tmp/ 跟 /tmp 算同一處；輸出：\n{text}");

    let probe = t.join("own.txt");
    let (lines, text) = run_self(Some(&t), &probe, &["helper_roots"], 1);
    let mut want = vec![t.display().to_string(), "/tmp".to_string()];
    if shm {
        want.push("/dev/shm".to_string());
    }
    assert_eq!(lines, want, "TMPDIR 指到別處時三處都掃；輸出：\n{text}");
}

/// 沒設 TMPDIR（或設成空字串）時建在記憶體的 `/dev/shm`：放在磁碟上時，好幾支測試一起等磁碟確認，
/// 機器忙時整套會被拖到紅（見 `scratch` 檔頭）。
#[test]
fn without_tmpdir_folders_go_to_memory() {
    let t = scratch::make("foreman-store", "no-tmpdir");
    let shm = Path::new("/dev/shm");
    assert!(
        shm.is_dir(),
        "這台機器沒有 /dev/shm：沒設 TMPDIR 時測試的暫存資料夾會放回磁碟，好幾支一起跑時容易誤紅"
    );
    for (how, tmpdir) in [("沒設", None), ("設成空字串", Some(Path::new("")))] {
        let probe = t.join(format!("{how}.txt"));
        let (lines, text) = run_self(tmpdir, &probe, &["helper_pass"], 1);
        let pass = lines
            .iter()
            .find_map(|l| l.strip_prefix("pass "))
            .unwrap_or_else(|| panic!("TMPDIR {how}時小幫手沒回報；輸出：\n{text}"));
        assert_eq!(
            Path::new(pass).parent(),
            Some(shm),
            "TMPDIR {how}時要建在 /dev/shm；輸出：\n{text}"
        );
    }
}

#[test]
#[should_panic(expected = "不在 scratch::MAKE_PREFIXES 裡")]
fn make_rejects_unknown_prefix() {
    scratch::make("foreman-other", "x");
}

#[test]
#[should_panic(expected = "不在 scratch::MAKE_PREFIXES 裡")]
fn make_rejects_cleanup_only_prefix() {
    scratch::make("foreman-run-kill", "x");
}

#[test]
fn owner_in_reads_the_test_program_from_exec_start() {
    let shown = "{ path=/opt/x/foreman ; argv[]=/opt/x/foreman run --ledger /tmp/foreman-worker-4143349-k/outside.log ; ignore_errors=no ; start_time=[n/a] ; stop_time=[n/a] ; pid=0 ; code=(null) ; status=0/0 }";
    assert_eq!(scratch::owner_in(shown), Some(4143349));
    assert_eq!(
        scratch::owner_in("{ path=/opt/x/foreman ; argv[]=/opt/x/foreman run }"),
        None
    );
    assert_eq!(scratch::owner_in("/foreman-worker-abc-1/x"), None);
}

#[test]
fn owner_pid_reads_only_known_prefixes() {
    assert_eq!(scratch::owner_pid("foreman-ws-12-a-b"), Some(12));
    assert_eq!(scratch::owner_pid("foreman-name-34"), Some(34));
    assert_eq!(scratch::owner_pid("foreman-name-34x"), None);
    assert_eq!(scratch::owner_pid("foreman-other-56-a"), None);
}

#[test]
fn make_refuses_threads_that_are_not_the_test_itself() {
    let unnamed = std::thread::spawn(|| scratch::make("foreman-store", "unnamed")).join();
    let named_main = std::thread::Builder::new()
        .name("main".to_string())
        .spawn(|| scratch::make("foreman-store", "main"))
        .unwrap()
        .join();
    for (what, got) in [("沒有名字", unnamed), ("名字是 main", named_main)] {
        let err = got.expect_err(what);
        let text = err.downcast_ref::<String>().cloned().unwrap_or_default();
        assert!(
            text.contains("要在測試本身的執行緒建暫存資料夾"),
            "{what}：{text}"
        );
    }
}

#[test]
fn sweep_leaves_files_with_test_names() {
    let root = scratch::make("foreman-store", "sweep-file");
    let file = root.join(format!("foreman-store-{}-file", dead_pid()));
    std::fs::write(&file, "不是資料夾").unwrap();
    File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(SystemTime::now() - TWO_HOURS)
        .unwrap();
    scratch::sweep(&root, SystemTime::now());
    assert!(file.exists(), "名字符合但不是資料夾的要留");
}
