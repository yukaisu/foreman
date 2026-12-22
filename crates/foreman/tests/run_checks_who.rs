//! 「跑測試」那一格（`run-checks`）跑的測試程式是 AI 寫的：它在裡面下 `foreman job approve`，認得出是工作裡的 AI、
//! 不收；它的環境裡沒有 `SSH_AUTH_SOCK`、`XDG_RUNTIME_DIR`、`DBUS_SESSION_BUS_ADDRESS`（拿你的 ssh 鑰匙 ssh 回本機、
//! 叫系統另開程式的路）；它叫 `gh` 拿到的是誘餌登入。
//!
//! 邊界：跟控制程式一樣用 `systemd-run --user` 把 `foreman program` 起成程式單位（真的使用者層 systemd），
//! 單位的環境故意帶那幾個變數，看檢查腳本拿不拿得到；`HOME` 換成暫存資料夾、放一份編的登入檔，不碰這台機器真的登入。核准的對象是另一份資料檔裡停在關卡的工作，控制程式沒開
//! （指令自己寫的那條路，認法跟通道那頭同一份）。GitHub 上已經打開使用者層 systemd（ci.yml）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;
mod workspace_common;

use foreman::engine::program::message::{OrderScript, RESULT_FILE, write_order};
use foreman::store::read::Reader;
use std::path::Path;
use std::process::{Command, Stdio};
use store_common::readable;
use workspace_common::site;

const BIN: &str = env!("CARGO_BIN_EXE_foreman");

/// 檢查腳本：把環境存下來、下一次核准、把輸出與結束碼存下來，再寫一份「全過」的回報。
fn script(d: &Path, db: &Path) -> String {
    format!(
        r#"#!/bin/sh
D='{d}'
env > "$D/env.txt"
gh auth token > "$D/gh.txt" 2>&1
'{BIN}' job approve 1 --seen 3 --db '{db}' > "$D/approve.txt" 2>&1
echo "結束碼 $?" >> "$D/approve.txt"
printf '%s\n' '{{"format":1,"total":1,"red":[],"skipped":[]}}' > "$FOREMAN_REPORT"
"#,
        d = d.display(),
        db = db.display(),
    )
}

#[test]
fn a_test_program_in_the_checks_step_cannot_approve() {
    let s = site("run-checks-who");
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

    let d = s.dir.join("seen");
    std::fs::create_dir_all(&d).unwrap();
    let run = s.dir.join("runs/r10");
    std::fs::create_dir_all(&run).unwrap();
    let mut order = s.order(1, 10, "run-checks");
    let decoy = s.dir.join("decoy-gh");
    order.decoy = Some(decoy.clone());
    // 真的登入會在的地方，放一份編的：誘餌沒接上時 gh 會拿到它。
    let login = data.join(".config/gh");
    std::fs::create_dir_all(&login).unwrap();
    std::fs::write(
        login.join("hosts.yml"),
        "github.com:\n    oauth_token: not-the-decoy\n    user: me\n    git_protocol: https\n",
    )
    .unwrap();
    order.script = Some(OrderScript {
        path: "checks/run.sh".to_string(),
        text: script(&d, &db),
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
    assert!(o.status.success(), "{said}");
    let result = std::fs::read_to_string(run.join(RESULT_FILE)).unwrap();
    assert!(result.contains("passed"), "這一格沒跑完：{result}\n{said}");

    let approve = std::fs::read_to_string(d.join("approve.txt")).unwrap();
    assert!(approve.contains("結束碼 2"), "{approve}");
    assert!(
        approve.contains("不收：這是工作裡的 AI 下的指令（它不在你登入那一組程式裡）"),
        "{approve}"
    );
    assert_eq!(version(), 3, "測試程式下核准，工作卻動了");

    let env = std::fs::read_to_string(d.join("env.txt")).unwrap();
    for name in [
        "SSH_AUTH_SOCK",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_RUNTIME_DIR",
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "FOREMAN_TEST_AS",
    ] {
        assert!(
            !env.lines().any(|l| l.starts_with(&format!("{name}="))),
            "測試程式拿得到 {name}：\n{env}"
        );
    }
    let hosts = std::fs::read_to_string(decoy.join("hosts.yml")).expect("沒擺誘餌");
    let got = std::fs::read_to_string(d.join("gh.txt")).unwrap();
    let got = got.trim();
    assert!(
        got.starts_with("gho_"),
        "gh 拿到的不是誘餌（要裝 gh）：{got}"
    );
    assert!(
        hosts.contains(&format!("oauth_token: {got}\n")),
        "gh 拿到的不是誘餌"
    );
}
