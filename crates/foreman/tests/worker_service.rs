//! 叫系統起、收、強制砍、列出活著的工人：系統回失敗時怎麼判斷，與起服務時帶了哪些設定。
//!
//! 邊界：`Systemd::with_programs` 指到這裡寫在暫存資料夾的小 `sh` 腳本，假扮 systemctl／systemd-run：
//! 照這列設定回結束碼與列表文字，並把收到的參數記進檔。除了腳本，`Systemd` 本身都是真的。
//! 保護不到：真的系統照這些參數做事（tests/worker_systemd.rs）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::worker::service::{
    STOP_GRACE, ServiceError, Services, Started, Systemd, WorkerCommand,
};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

const UNIT: &str = "foreman-x-j7-r2.service";

/// 假扮系統的那一組腳本，與它們記下的參數。
struct Fake {
    dir: PathBuf,
}

/// 這列的系統怎麼回。
struct Acts {
    /// `list-units` 的結束碼與印的文字。
    list: (i32, &'static str),
    stop: i32,
    kill: i32,
    run: i32,
}

const OK: Acts = Acts {
    list: (0, ""),
    stop: 0,
    kill: 0,
    run: 0,
};

impl Fake {
    fn new(name: &str, acts: Acts) -> Fake {
        let dir =
            std::env::temp_dir().join(format!("foreman-service-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("systemctl.log");
        let (list_rc, listing) = acts.list;
        let systemctl = format!(
            "#!/bin/sh\necho \"$*\" >> '{log}'\ncase \"$2\" in\n  list-units) printf '%s' '{listing}'; exit {list_rc};;\n  stop) exit {stop};;\n  kill) exit {kill};;\nesac\nexit 99\n",
            log = log.display(),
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
        Fake { dir }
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

#[test]
fn alive_errors_instead_of_empty_when_system_cannot_be_asked() {
    // 指令叫不起來。
    let missing = Systemd::with_programs("/沒有這支/systemctl", "/沒有這支/systemd-run");
    assert!(missing.alive("foreman-x-").is_err());
    assert!(missing.stop(UNIT).is_err());
    assert!(missing.kill(UNIT).is_err());
    assert!(missing.start(UNIT, &worker()).is_err());
    // 列表回非 0：回錯誤，不是空名單。
    let fake = Fake::new(
        "list-1",
        Acts {
            list: (1, ""),
            ..OK
        },
    );
    assert!(fake.systemd().alive("foreman-x-").is_err());
    // 格式認不得也回錯誤。
    let fake = Fake::new(
        "list-bad",
        Acts {
            list: (0, "兩欄 而已\n"),
            ..OK
        },
    );
    let ServiceError(why) = fake.systemd().alive("foreman-x-").unwrap_err();
    assert!(why.contains("認不得"), "{why}");
}

#[test]
fn alive_asks_with_the_prefix_and_returns_sorted_names() {
    let listing = "foreman-x-j7-r3.service loaded active running a\n\
foreman-x-j7-r2.service loaded deactivating stop-sigterm stop b\n\
foreman-x-j7-r1.service loaded inactive dead c\n";
    let fake = Fake::new(
        "list-ok",
        Acts {
            list: (0, listing),
            ..OK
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
    let fake = Fake::new("stop-0", OK);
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

#[test]
fn stop_failure_judged_by_listing_again() {
    // 系統回 5（對不存在的單位 stop 時真的回 5），再列一次已經不在 → 成功。
    let fake = Fake::new("stop-5-gone", Acts { stop: 5, ..OK });
    fake.systemd().stop(UNIT).unwrap();
    assert_eq!(fake.systemctl_calls().len(), 2, "失敗後要再列一次");
    // 還在 → 錯誤。
    let listing = active(UNIT).leak();
    let fake = Fake::new(
        "stop-5-there",
        Acts {
            stop: 5,
            list: (0, listing),
            ..OK
        },
    );
    assert!(fake.systemd().stop(UNIT).is_err());
    // 再列一次問不到 → 錯誤。
    let fake = Fake::new(
        "stop-5-noask",
        Acts {
            stop: 5,
            list: (1, ""),
            ..OK
        },
    );
    assert!(fake.systemd().stop(UNIT).is_err());
}

#[test]
fn kill_failure_judged_by_listing_again() {
    // 系統回 1（對不存在的單位 kill 時真的回 1）。
    let fake = Fake::new("kill-1-gone", Acts { kill: 1, ..OK });
    fake.systemd().kill(UNIT).unwrap();
    let listing = active(UNIT).leak();
    let fake = Fake::new(
        "kill-1-there",
        Acts {
            kill: 1,
            list: (0, listing),
            ..OK
        },
    );
    assert!(fake.systemd().kill(UNIT).is_err());
    let fake = Fake::new(
        "kill-1-noask",
        Acts {
            kill: 1,
            list: (1, ""),
            ..OK
        },
    );
    assert!(fake.systemd().kill(UNIT).is_err());
}

#[test]
fn start_failure_judged_by_listing_again() {
    // 起不來、同名的還活著 → 同名的已經在。
    let listing = active(UNIT).leak();
    let fake = Fake::new(
        "run-1-there",
        Acts {
            run: 1,
            list: (0, listing),
            ..OK
        },
    );
    assert_eq!(
        fake.systemd().start(UNIT, &worker()).unwrap(),
        Started::AlreadyThere
    );
    // 名字只是開頭相同的（別的執行編號）不算。
    let other = active("foreman-x-j7-r2.service-別的").leak();
    let fake = Fake::new(
        "run-1-other",
        Acts {
            run: 1,
            list: (0, other),
            ..OK
        },
    );
    assert!(fake.systemd().start(UNIT, &worker()).is_err());
    // 起不來、同名的不在 → 錯誤，帶結束碼與系統的錯誤輸出。
    let fake = Fake::new("run-1-gone", Acts { run: 1, ..OK });
    let ServiceError(why) = fake.systemd().start(UNIT, &worker()).unwrap_err();
    assert!(why.contains("結束碼 1") && why.contains("起不來"), "{why}");
    // 再列一次問不到 → 錯誤。
    let fake = Fake::new(
        "run-1-noask",
        Acts {
            run: 1,
            list: (1, ""),
            ..OK
        },
    );
    assert!(fake.systemd().start(UNIT, &worker()).is_err());
}

#[test]
fn start_passes_settings_and_environment() {
    let fake = Fake::new("run-0", OK);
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
