//! 叫系統起、收、強制砍、列出活著的工人與它們的主程序：系統回失敗時怎麼判斷，與起服務時帶了哪些設定。
//!
//! 邊界：`Systemd::with_programs` 指到這裡寫在暫存資料夾的小 `sh` 腳本，假扮 systemctl／systemd-run：
//! 照這列設定回結束碼與列表文字，並把收到的參數記進檔。除了腳本，`Systemd` 本身都是真的。
//! 各列排隊一列一列跑（`Fake` 握著同一把鎖）：一列剛寫好腳本、另一列同時起程序的話，
//! 起出來的程序會短暫握著寫腳本的那個檔，這列執行腳本就失敗（Text file busy）。
//! 錯誤的列都比對原因，不只看「有錯」，腳本沒跑起來不會被當成判斷對了。
//! 保護不到：真的系統照這些參數做事（tests/worker_systemd.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::store::ProcId;
use foreman::worker::service::{
    STOP_GRACE, ServiceError, Services, Started, Systemd, WorkerCommand, parse_procs,
};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

const UNIT: &str = "foreman-x-j7-r2.service";

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// 假扮系統的那一組腳本，與它們記下的參數。結束時刪掉自己的暫存資料夾。
struct Fake {
    dir: PathBuf,
    _turn: MutexGuard<'static, ()>,
}

/// 這列的系統怎麼回。
struct Acts {
    /// `list-units` 的結束碼與印的文字。
    list: (i32, String),
    /// `show` 的結束碼與印的文字。
    show: (i32, String),
    stop: i32,
    kill: i32,
    run: i32,
}

fn ok() -> Acts {
    Acts {
        list: (0, String::new()),
        show: (0, String::new()),
        stop: 0,
        kill: 0,
        run: 0,
    }
}

impl Fake {
    fn new(name: &str, acts: Acts) -> Fake {
        let turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        let dir =
            std::env::temp_dir().join(format!("foreman-service-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let listing = dir.join("listing.txt");
        let (list_rc, text) = acts.list;
        std::fs::write(&listing, text).unwrap();
        let shown = dir.join("show.txt");
        let (show_rc, text) = acts.show;
        std::fs::write(&shown, text).unwrap();
        let systemctl = format!(
            "#!/bin/sh\necho \"$*\" >> '{log}'\ncase \"$2\" in\n  list-units) cat '{listing}'; exit {list_rc};;\n  show) cat '{shown}'; exit {show_rc};;\n  stop) exit {stop};;\n  kill) exit {kill};;\nesac\nexit 99\n",
            log = dir.join("systemctl.log").display(),
            listing = listing.display(),
            shown = shown.display(),
            stop = acts.stop,
            kill = acts.kill,
        );
        let run = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{args}'\necho 起不來 >&2\nexit {rc}\n",
            args = dir.join("run.args").display(),
            rc = acts.run,
        );
        for (file, body) in [("systemctl", systemctl), ("systemd-run", run)] {
            let path = dir.join(file);
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Fake { dir, _turn: turn }
    }

    fn systemd(&self) -> Systemd {
        Systemd::with_programs(self.dir.join("systemctl"), self.dir.join("systemd-run"))
    }

    /// systemctl 被叫了幾次、各帶什麼（一行一次）。
    fn systemctl_calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("systemctl.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// systemd-run 收到的參數，一個一行。
    fn run_args(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("run.args"))
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn worker() -> WorkerCommand {
    WorkerCommand {
        argv: vec![
            "/abs/foreman".into(),
            "worker".into(),
            "/abs/runs/j7-r2".into(),
        ],
        env: vec![("FOO".into(), "有 空白".into())],
    }
}

fn active(unit: &str) -> String {
    format!("{unit} loaded active running /abs/foreman worker\n")
}

/// 錯誤的說明裡要有這段字。
fn assert_err<T: std::fmt::Debug>(got: Result<T, ServiceError>, want: &str) {
    match got {
        Err(ServiceError(why)) => assert!(why.contains(want), "要有「{want}」：{why}"),
        Ok(v) => panic!("應該回錯誤（{want}），卻回 {v:?}"),
    }
}

#[test]
fn alive_errors_instead_of_empty_when_system_cannot_be_asked() {
    // 指令叫不起來。叫的時候也會起程序，一樣排隊。
    {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        let missing = Systemd::with_programs("/沒有這支/systemctl", "/沒有這支/systemd-run");
        assert_err(missing.alive("foreman-x-"), "叫不起");
        assert_err(missing.stop(UNIT), "再問一次也問不到");
        assert_err(missing.kill(UNIT), "再問一次也問不到");
        assert_err(missing.start(UNIT, &worker()), "再問一次也問不到");
    }
    // 列表回非 0：回錯誤，不是空名單。
    let fake = Fake::new(
        "list-1",
        Acts {
            list: (1, String::new()),
            ..ok()
        },
    );
    assert_err(fake.systemd().alive("foreman-x-"), "列不出工人：結束碼 1");
    drop(fake);
    // 格式認不得也回錯誤。
    let fake = Fake::new(
        "list-bad",
        Acts {
            list: (0, "兩欄 而已\n".to_string()),
            ..ok()
        },
    );
    assert_err(fake.systemd().alive("foreman-x-"), "認不得");
}

#[test]
fn alive_asks_with_the_prefix_and_returns_sorted_names() {
    // 最後一行開頭不同：系統回了比要的更多也不收進來。
    let listing = "foreman-x-j7-r3.service loaded active running a\n\
foreman-x-j7-r2.service loaded deactivating stop-sigterm stop b\n\
foreman-x-j7-r1.service loaded inactive dead c\n\
foreman-x-j70-r1.service loaded active running d\n";
    let fake = Fake::new(
        "list-ok",
        Acts {
            list: (0, listing.to_string()),
            ..ok()
        },
    );
    assert_eq!(
        fake.systemd().alive("foreman-x-j7-r").unwrap(),
        ["foreman-x-j7-r2.service", "foreman-x-j7-r3.service"]
    );
    assert_eq!(
        fake.systemctl_calls(),
        ["--user list-units --type=service --all --no-legend --plain --no-pager foreman-x-j7-r*"]
    );
}

#[test]
fn stop_and_kill_ok_without_asking_again() {
    let fake = Fake::new("stop-0", ok());
    fake.systemd().stop(UNIT).unwrap();
    fake.systemd().kill(UNIT).unwrap();
    assert_eq!(
        fake.systemctl_calls(),
        [
            format!("--user stop --no-block {UNIT}"),
            format!("--user kill --signal=SIGKILL {UNIT}"),
        ]
    );
}

/// 收或強制砍失敗之後再列一次：不在 → 成功；還在 → 錯誤；問不到 → 錯誤。
fn failure_judged_by_listing_again(
    name: &str,
    acts: impl Fn() -> Acts,
    call: fn(&Systemd) -> Result<(), ServiceError>,
) {
    let fake = Fake::new(&format!("{name}-gone"), acts());
    call(&fake.systemd()).unwrap();
    assert_eq!(fake.systemctl_calls().len(), 2, "失敗後要再列一次");
    drop(fake);
    let fake = Fake::new(
        &format!("{name}-there"),
        Acts {
            list: (0, active(UNIT)),
            ..acts()
        },
    );
    assert_err(call(&fake.systemd()), "它還在");
    drop(fake);
    let fake = Fake::new(
        &format!("{name}-noask"),
        Acts {
            list: (1, String::new()),
            ..acts()
        },
    );
    assert_err(call(&fake.systemd()), "再問一次也問不到");
}

#[test]
fn stop_failure_judged_by_listing_again() {
    // 對不存在的單位 stop 時，真的系統回 5。
    failure_judged_by_listing_again("stop", || Acts { stop: 5, ..ok() }, |s| s.stop(UNIT));
}

#[test]
fn kill_failure_judged_by_listing_again() {
    // 對不存在的單位 kill 時，真的系統回 1。
    failure_judged_by_listing_again("kill", || Acts { kill: 1, ..ok() }, |s| s.kill(UNIT));
}

#[test]
fn start_failure_judged_by_listing_again() {
    // 起不來、同名的還活著 → 同名的已經在。
    let fake = Fake::new(
        "run-1-there",
        Acts {
            run: 1,
            list: (0, active(UNIT)),
            ..ok()
        },
    );
    assert_eq!(
        fake.systemd().start(UNIT, &worker()).unwrap(),
        Started::AlreadyThere
    );
    drop(fake);
    // 名字只是開頭相同的（別的執行編號）不算。
    let fake = Fake::new(
        "run-1-other",
        Acts {
            run: 1,
            list: (0, active("foreman-x-j7-r2.service-別的")),
            ..ok()
        },
    );
    assert_err(
        fake.systemd().start(UNIT, &worker()),
        "起 foreman-x-j7-r2.service 失敗",
    );
    drop(fake);
    // 起不來、同名的不在 → 錯誤，帶結束碼與系統的錯誤輸出。
    let fake = Fake::new("run-1-gone", Acts { run: 1, ..ok() });
    assert_err(fake.systemd().start(UNIT, &worker()), "結束碼 1：起不來");
    drop(fake);
    // 再列一次問不到 → 錯誤。
    let fake = Fake::new(
        "run-1-noask",
        Acts {
            run: 1,
            list: (1, String::new()),
            ..ok()
        },
    );
    assert_err(fake.systemd().start(UNIT, &worker()), "再問一次也問不到");
}

#[test]
fn start_passes_settings_and_environment() {
    let fake = Fake::new("run-0", ok());
    assert_eq!(
        fake.systemd().start(UNIT, &worker()).unwrap(),
        Started::Started
    );
    let timeout = format!("TimeoutStopSec={}", STOP_GRACE.as_secs());
    let want: Vec<String> = [
        "--user",
        &format!("--unit={UNIT}"),
        "--collect",
        "--quiet",
        "-p",
        &timeout,
        "-p",
        "KillMode=control-group",
        "-E",
        "FOO=有 空白",
        "--",
        "/abs/foreman",
        "worker",
        "/abs/runs/j7-r2",
    ]
    .map(str::to_string)
    .to_vec();
    assert_eq!(fake.run_args(), want);
    // 起成功不必再列。
    assert!(fake.systemctl_calls().is_empty());
}

fn proc(pid: u32, started: u64) -> ProcId {
    ProcId { pid, started }
}

#[test]
fn parse_procs_reads_each_block_by_key() {
    // 兩個單位、段內順序打亂（systemd 255 實測 Id 排最後）、一個 .socket、一個主程序已經結束（正在收）、
    // 一個開頭不對、一個啟動時間是 0。
    let text = "MainPID=4312\nExecMainStartTimestampMonotonic=9000001\nId=foreman-x-j7-r2.service\n\n\
Id=foreman-x-j8-r1.service\nExecMainStartTimestampMonotonic=9000002\nMainPID=4313\n\n\
Id=foreman-x-j9-r1.socket\n\n\
MainPID=0\nExecMainStartTimestampMonotonic=9000003\nId=foreman-x-j10-r1.service\n\n\
MainPID=4400\nExecMainStartTimestampMonotonic=9000004\nId=other-j1-r1.service\n\n\
MainPID=4401\nExecMainStartTimestampMonotonic=0\nId=foreman-x-j11-r1.service\n";
    let want: BTreeMap<String, ProcId> = [
        ("foreman-x-j7-r2.service".to_string(), proc(4312, 9_000_001)),
        ("foreman-x-j8-r1.service".to_string(), proc(4313, 9_000_002)),
    ]
    .into();
    assert_eq!(
        parse_procs(text, "foreman-x-").unwrap(),
        want,
        "主程序是 0（正在收）、啟動時間是 0、不是服務、開頭不對的都不列"
    );
    assert_eq!(parse_procs("", "foreman-x-").unwrap(), BTreeMap::new());
    assert_eq!(parse_procs("\n\n", "foreman-x-").unwrap(), BTreeMap::new());
    // 格式變了：整個回錯誤，不當成沒有。
    let bad_number = "Id=foreman-x-j7-r2.service\nMainPID=abc\nExecMainStartTimestampMonotonic=1\n";
    let err = parse_procs(bad_number, "foreman-x-").unwrap_err();
    assert!(err.contains("MainPID 讀不懂"), "{err}");
    let no_id = "MainPID=4312\nExecMainStartTimestampMonotonic=1\n";
    let err = parse_procs(no_id, "foreman-x-").unwrap_err();
    assert!(err.contains("沒有 Id"), "{err}");
    // 段與段之間沒有空行、換行是 \r\n：兩個單位黏成一段，不能默默只留後面那個。
    let glued = "Id=foreman-x-j1-r1.service\nMainPID=11\nExecMainStartTimestampMonotonic=111\n\
Id=foreman-x-j2-r1.service\nMainPID=22\nExecMainStartTimestampMonotonic=222\n";
    let err = parse_procs(glued, "foreman-x-").unwrap_err();
    assert!(err.contains("出現兩次"), "{err}");
    let crlf = glued.replace('\n', "\r\n");
    let err = parse_procs(&crlf, "foreman-x-").unwrap_err();
    assert!(err.contains("出現兩次"), "{err}");
    // 服務那段少了鍵：不能當成沒有主程序。
    for text in [
        "Id=foreman-x-j7-r2.service\nExecMainStartTimestampMonotonic=1\n",
        "Id=foreman-x-j7-r2.service\nMainPID=4312\n",
        "Id=foreman-x-j7-r2.service\n",
    ] {
        let err = parse_procs(text, "foreman-x-").unwrap_err();
        assert!(err.contains("少了"), "{text:?}：{err}");
    }
}

#[test]
fn procs_asks_with_the_pattern_and_errors_when_system_cannot_be_asked() {
    let fake = Fake::new(
        "show-ok",
        Acts {
            show: (
                0,
                format!("Id={UNIT}\nMainPID=4312\nExecMainStartTimestampMonotonic=77\n"),
            ),
            ..ok()
        },
    );
    let got = fake.systemd().procs("foreman-x-").unwrap();
    assert_eq!(got.get(UNIT), Some(&proc(4312, 77)));
    assert_eq!(
        fake.systemctl_calls(),
        ["--user show --no-pager -p Id -p MainPID -p ExecMainStartTimestampMonotonic foreman-x-*"]
    );
    drop(fake);
    // 回非 0：錯誤，不是空表（改成回空表的話這列會紅）。
    let fake = Fake::new(
        "show-1",
        Acts {
            show: (1, String::new()),
            ..ok()
        },
    );
    assert_err(
        fake.systemd().procs("foreman-x-"),
        "問不到工人的主程序：結束碼 1",
    );
    drop(fake);
    let fake = Fake::new(
        "show-bad",
        Acts {
            show: (0, "MainPID=1\n".to_string()),
            ..ok()
        },
    );
    assert_err(fake.systemd().procs("foreman-x-"), "認不得");
    drop(fake);
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let missing = Systemd::with_programs("/沒有這支/systemctl", "/沒有這支/systemd-run");
    assert_err(missing.procs("foreman-x-"), "叫不起");
}
