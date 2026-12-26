//! `examples/guard_ask`（比兩版擋法用的判定程式，`scripts/guard-compare.mjs` 叫它）問的是真的規則：該擋的擋、
//! 該准的准，順序跟清單一樣，印出來的指令與原因都遮過長金鑰；讀不懂的行整支停下，不能少印幾筆當成功。
//! 先編：cargo build --locked -p foreman --example guard_ask
//! 保護不到：真的把兩版各編一次再比（`scripts/guard-compare.mjs`，改它時實際跑一次）；舊版介面編不編得過；
//! 家目錄是假的，照真的那台電腦算出來的位置（程式的資料夾、原始碼）沒有逐一驗。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod scratch;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn bin() -> PathBuf {
    let bin = Path::new(env!("CARGO_BIN_EXE_foreman"))
        .parent()
        .unwrap()
        .join("examples/guard_ask");
    assert!(
        bin.exists(),
        "找不到 {}；先編：cargo build --locked -p foreman --example guard_ask",
        bin.display()
    );
    bin
}

/// `toml` 有給就寫成本機保護清單；清單放 `XDG_CONFIG_HOME`，不是預設的 `~/.config`。
fn ask_with(name: &str, lines: &str, toml: Option<&str>) -> Output {
    let home = scratch::make("foreman-worker", &format!("guard-ask-{name}"));
    let config = home.join("elsewhere");
    if let Some(toml) = toml {
        std::fs::create_dir_all(config.join("foreman")).unwrap();
        std::fs::write(config.join("foreman/guard.toml"), toml).unwrap();
    }
    std::fs::create_dir_all(home.join("tables")).unwrap();
    let mut child = Command::new(bin())
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("GUARD_TABLES", home.join("tables"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(lines.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn ask(name: &str, lines: &str) -> Output {
    ask_with(name, lines, None)
}

fn line(cmd: &str) -> String {
    serde_json::json!({ "cmd": cmd, "cwd": "/AIDIR" }).to_string() + "\n"
}

#[test]
fn answers_each_line_in_order_with_long_keys_masked() {
    // 大小寫與數字都有、24 字以上：遮字認得出的長相。
    let key = "Ab1".repeat(10);
    let cmds = [
        "cat ~/.ssh/id_ed25519".to_string(),
        "ls".to_string(),
        "cat /AIDIR/a".to_string(),
        format!("echo {key}"),
        format!("cat ~/.ssh/{key}"),
    ];
    let lines: String = cmds.iter().map(|c| line(c)).collect();
    // 中間夾一個空行：跳過，不算一筆。
    let out = ask("order", &lines.replacen('\n', "\n\n", 1));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.contains(&key), "長金鑰沒遮：{text}");
    let got: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let rules: Vec<&str> = got.iter().map(|v| v["rule"].as_str().unwrap()).collect();
    let denied = "places-by-command";
    assert_eq!(rules, [denied, "", "", "", denied], "{text}");
    assert_eq!(got[0]["cmd"], cmds[0]);
    assert_eq!(got[2]["cmd"], cmds[2], "印清單原本的寫法，不是換過的路徑");
    assert!(
        got[0]["why"].as_str().unwrap().contains("SSH 金鑰"),
        "{text}"
    );
    assert_eq!(got[1]["why"], "");
}

#[test]
fn the_local_list_under_xdg_config_home_counts_and_cannot_be_edited() {
    let toml = "format = 1\n[[place]]\npath = \"~/vault\"\nread = true\nwrite = true\nwhy = \"自己的東西\"\n";
    let cmds = [
        "cat ~/vault/a",
        "echo x >> ~/elsewhere/foreman/guard.toml",
        "echo x >> ~/elsewhere/other/a",
        "cat ~/elsewhere/gh/hosts.yml",
        "echo x >> ~/data/foreman/a",
    ];
    let lines: String = cmds.iter().map(|c| line(c)).collect();
    let out = ask_with("local", &lines, Some(toml));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    let got: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let denied: Vec<bool> = got.iter().map(|v| v["rule"] != "").collect();
    assert_eq!(denied, [true, true, false, true, true], "{text}");
    // 擋清單那一句的要是「本機設定」這一處，不是剛好被別的位置包住。
    assert!(
        got[1]["why"].as_str().unwrap().contains("本機設定"),
        "{text}"
    );
}

#[test]
fn a_bad_line_stops_the_whole_run_and_says_which() {
    let out = ask("bad", &format!("{}{{\"cmd\":\"ls\"}}\n", line("ls")));
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("清單第 2 條：少了 cwd"), "{err}");
}

#[test]
fn the_data_file_follows_xdg_data_home() {
    let out = ask("data", &line("echo x >> ~/data/foreman/foreman.db"));
    assert!(out.status.success());
    // 外層的資料夾本來就擋；原因寫「資料檔」才是資料檔那一處真的跟著走。
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("控制程式的資料檔"), "{text}");
}

#[test]
fn without_a_tables_folder_it_stops_instead_of_guessing() {
    let home = scratch::make("foreman-worker", "guard-ask-no-tables");
    let out = Command::new(bin())
        .env("HOME", &home)
        .env_remove("GUARD_TABLES")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("GUARD_TABLES"));
}
