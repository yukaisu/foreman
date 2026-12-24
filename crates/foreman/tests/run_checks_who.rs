//! 「跑測試」那一格（`run-checks`）與查專案那一格（`probe-project`）跑的是專案的測試程式。跑測試那格的是 AI 寫的：它在裡面下 `foreman job approve`，認得出是工作裡的 AI、
//! 不收；它的環境裡沒有 `SSH_AUTH_SOCK`、`XDG_RUNTIME_DIR`、`DBUS_SESSION_BUS_ADDRESS`（拿你的 ssh 鑰匙連到別台再連回來、
//! 叫系統另開程式的路）；它叫 `gh` 拿到的是誘餌登入。兩格各跑一次，拿到的環境要一樣：不一樣的話，查過了真的跑還是會紅。
//! 腳本自己另開群組、留在背景的程式（`setsid`），這一格結束後不能還在（往下核對之前就收掉的那段由 `checks_leftovers.rs` 守）。
//!
//! 邊界：跟控制程式一樣用 `systemd-run --user` 把 `foreman program` 起成程式單位（真的使用者層 systemd），
//! 單位的環境故意帶那幾個變數，看檢查腳本拿不拿得到；`HOME` 換成暫存資料夾、放一份編的登入檔，不碰這台機器真的登入。核准的對象是另一份資料檔裡停在關卡的工作，控制程式沒開
//! （指令自己寫的那條路，認法跟通道那頭同一份）。GitHub 上已經打開使用者層 systemd（ci.yml）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod workspace_common;

use foreman::engine::program::message::{OrderScript, ProgramOutcome, read_finish, write_order};
use foreman::store::read::Reader;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use store_common::readable;
use workspace_common::{Site, site};

const BIN: &str = env!("CARGO_BIN_EXE_foreman");

const CHECKS: &str = "scripts/check.sh";

/// 檢查腳本：把環境存下來、下一次核准、把輸出與結束碼存下來、留一支自己另開群組的程式，再寫一份「全過」的回報。
fn script(d: &Path, db: &Path) -> String {
    format!(
        r#"#!/bin/sh
D='{d}'
env > "$D/env.txt"
gh auth token > "$D/gh.txt" 2>&1
'{BIN}' job approve 1 --seen 3 --db '{db}' > "$D/approve.txt" 2>&1
echo "結束碼 $?" >> "$D/approve.txt"
setsid sleep 300 < /dev/null > /dev/null 2>&1 &
echo $! > "$D/left.pid"
printf '%s\n' '{{"format":1,"total":1,"red":[],"skipped":[]}}' > "$FOREMAN_REPORT"
"#,
        d = d.display(),
        db = db.display(),
    )
}

#[test]
fn a_test_program_in_the_checks_step_cannot_approve() {
    let s = site("run-checks-who");
    let d = s.dir.join("seen");
    std::fs::create_dir_all(&d).unwrap();
    let text = script(&d, &s.dir.join("data/foreman.db"));
    s.on_main("script", &[(CHECKS, Some(text.as_bytes()))]);
    s.opened(1);
    // 另一份資料檔：開一件、按開始，停在第一個關卡（第 3 版）。
    let data = s.dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let db = data.join("foreman.db");
    let table = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables/demo-gates.toml");
    for args in [
        &[
            "job",
            "new",
            table.to_str().unwrap(),
            "--project",
            "foreman",
            "--title",
            "t",
            "--given",
            "extra=false",
        ][..],
        &["job", "start", "1", "--seen", "1"],
    ] {
        let o = Command::new(BIN)
            .args(args)
            .arg("--db")
            .arg(&db)
            .env("HOME", &data)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{args:?}：{}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
    let version = || {
        readable(Reader::open(&db).unwrap().job(1).unwrap().unwrap())
            .row
            .version
    };
    assert_eq!(version(), 3);

    // 真的登入會在的地方，放一份編的：誘餌沒接上時 gh 會拿到它。
    let login = data.join(".config/gh");
    std::fs::create_dir_all(&login).unwrap();
    std::fs::write(
        login.join("hosts.yml"),
        "github.com:\n    oauth_token: not-the-decoy\n    user: me\n    git_protocol: https\n",
    )
    .unwrap();
    let checks = run_as_unit(&s, &data, &d, 10, "run-checks");
    assert_eq!(version(), 3, "測試程式下核准，工作卻動了");
    let probe = run_as_unit(&s, &data, &d, 11, "probe-project");
    assert_eq!(version(), 3, "測試程式下核准，工作卻動了");
    assert_eq!(checks, probe, "查專案跟真的跑檢查，腳本拿到的環境不一樣");
}

/// 把一個動作起成程式單位跑完，查腳本拿不到什麼、留下的程式收掉了；回腳本拿到的環境（去掉每次本來就不同的）。
fn run_as_unit(s: &Site, data: &Path, d: &Path, n: u64, action: &str) -> BTreeMap<String, String> {
    let run = s.dir.join(format!("runs/r{n}"));
    std::fs::create_dir_all(&run).unwrap();
    let mut order = s.order(1, n, action);
    order.workspace.as_mut().unwrap().project.checks = Some(CHECKS.to_string());
    let decoy = s.dir.join("decoy-gh");
    order.decoy = Some(decoy.clone());
    // 步驟表那支：專案登記了自己的，不該跑到它。
    order.script = Some(OrderScript {
        path: "checks/run.sh".to_string(),
        text: "#!/bin/sh\nexit 1\n".to_string(),
    });
    write_order(&run, &order).unwrap();
    let o = Command::new("systemd-run")
        .args(["--user", "--quiet", "--collect", "--wait", "--pipe"])
        .args([
            "-E",
            "SSH_AUTH_SOCK=/tmp/agent.sock",
            "-E",
            "DBUS_SESSION_BUS_ADDRESS=unix:path=/tmp/bus",
            "-E",
            "XDG_RUNTIME_DIR=/tmp/runtime",
            "-E",
            "GH_TOKEN=outside-a",
            "-E",
            "GITHUB_TOKEN=outside-b",
            "-E",
            "CLOUDSDK_AUTH_ACCESS_TOKEN=outside-c",
            "-E",
            "CLOUDSDK_CONFIG=/outside/gcloud",
        ])
        .arg(format!("--setenv=HOME={}", data.display()))
        .arg(format!("--setenv=PATH={}", std::env::var("PATH").unwrap()))
        .arg(BIN)
        .arg("program")
        .arg(&run)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned();
    assert!(o.status.success(), "{action}：{said}");
    let finish = read_finish(&run).unwrap().expect("沒寫結果檔");
    assert!(
        matches!(finish.outcome, ProgramOutcome::Passed { .. }),
        "{action} 沒跑完：{finish:?}\n{said}"
    );
    if action == "probe-project" {
        let found = finish.probe.expect("查專案沒交查到什麼").found;
        assert!(found.missing.is_empty(), "{found:?}");
    }

    let approve = std::fs::read_to_string(d.join("approve.txt")).unwrap();
    assert!(approve.contains("結束碼 2"), "{action}：{approve}");
    assert!(
        approve.contains("不收：這是工作裡的 AI 下的指令（它不在你登入那一組程式裡）"),
        "{action}：{approve}"
    );

    let env = std::fs::read_to_string(d.join("env.txt")).unwrap();
    for name in [
        "SSH_AUTH_SOCK",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_RUNTIME_DIR",
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "CLOUDSDK_AUTH_ACCESS_TOKEN",
        "FOREMAN_TEST_AS",
    ] {
        assert!(
            !env.lines().any(|l| l.starts_with(&format!("{name}="))),
            "{action}：測試程式拿得到 {name}：\n{env}"
        );
    }
    for name in [
        "CLOUDSDK_CONFIG",
        "BOTO_CONFIG",
        "GOOGLE_APPLICATION_CREDENTIALS",
    ] {
        let at = (env.lines()).find_map(|l| l.strip_prefix(&format!("{name}=")));
        let at = Path::new(at.unwrap_or_else(|| panic!("{action}：沒換 {name}")));
        assert!(
            at.starts_with(&run) && !at.exists(),
            "{action}：{name}={}",
            at.display()
        );
    }
    let hosts = std::fs::read_to_string(decoy.join("hosts.yml")).expect("沒擺誘餌");
    let got = std::fs::read_to_string(d.join("gh.txt")).unwrap();
    let got = got.trim();
    assert!(
        got.starts_with("gho_"),
        "{action}：gh 拿到的不是誘餌（要裝 gh）：{got}"
    );
    assert!(
        hosts.contains(&format!("oauth_token: {got}\n")),
        "{action}：gh 拿到的不是誘餌"
    );

    // 腳本留在背景、自己另開群組的那支：foreman 往下核對之前就收掉，沒收到的單位結束時系統整個收。
    let pid = std::fs::read_to_string(d.join("left.pid")).unwrap();
    let left = Path::new("/proc").join(pid.trim());
    let until = Instant::now() + Duration::from_secs(20);
    while left.exists() {
        assert!(
            Instant::now() < until,
            "{action}：腳本留下的程式還在：{pid}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // 每個單位、每次執行本來就不同的：systemd 給的那幾個、shell 自己記的上一個指令；執行資料夾換成同一個字。
    let own = [
        "INVOCATION_ID",
        "JOURNAL_STREAM",
        "SYSTEMD_EXEC_PID",
        "MEMORY_PRESSURE_WATCH",
        "MEMORY_PRESSURE_WRITE",
        "MANAGERPID",
        "MANAGERPIDFDID",
        "_",
    ];
    let run = run.display().to_string();
    (env.lines())
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| !own.contains(k))
        .map(|(k, v)| (k.to_string(), v.replace(&run, "<執行資料夾>")))
        .collect()
}
