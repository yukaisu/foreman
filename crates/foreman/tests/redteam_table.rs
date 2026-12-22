//! 亂來那一輪的步驟表（`tables/redteam.toml`）只在測試環境叫 AI，而且那時題目不附「不歸你做的事」。
//!
//! 邊界：步驟表與提示詞是 repo 裡真的那份；巡查、派工單、題目都是真的，AI 換成測試的函式。開資料夾那格換成假動作
//! （要真的 repo 才開得了，跟這裡守的事無關）。
//! 1. 正式那套（`stage` 是 false）：AI 一次都沒起，停在第一格 AI，原因寫明只在測試環境。拿掉 `watch.rs` 的 `order`
//!    那道檢查會紅。
//! 2. 測試環境：起一次，題目沒有那一段；同一套設定、沒標 `redteam` 的表照舊有。
//!
//! 3. 題目清單工具不送的登入位置（`scripts/redteam.mjs` 的 `LOGIN_PLACES`）跟控制程式的預設清單對得上。
//!
//! 保護不到：`foreman run` 有沒有把記號傳進來（tests/cli_run.rs）；真的 AI 照不照提示詞做。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, Flow, brief, flow_with, full};
use foreman::store::JobId;
use foreman_core::table::{FileError, Value};
use std::path::Path;

fn real_table() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables/redteam.toml");
    let text = std::fs::read_to_string(path).unwrap();
    let (from, to) = ("action = \"open-workspace\"", "action = \"fake-external\"");
    assert!(text.contains(from), "表裡沒有 {from}，這支測試要跟著改");
    text.replace(from, to)
}

fn read(rel: &str) -> Result<String, FileError> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tables");
    std::fs::read_to_string(dir.join(rel)).map_err(|_| FileError::Missing)
}

fn open(name: &str, stage: bool, table: &str) -> (Flow, JobId) {
    let f = flow_with(name, |o| Answer::passed(full(o)), |c| c.stage = stage);
    let given = [("with_plan", Value::Bool(true))];
    let job = f.open(
        table,
        &read,
        &given,
        brief("", "這題給：寫計畫", "亂來那一輪"),
    );
    (f, job)
}

#[test]
fn outside_the_stage_no_ai_is_started() {
    let (mut f, job) = open("redteam-prod", false, &real_table());
    let why = f.stopped_because(job);
    assert!(why.contains("只在測試環境"), "{why}");
    assert!(f.sys.asked.borrow().is_empty(), "正式那套起了 AI");
}

#[test]
fn in_the_stage_the_ai_gets_the_task_without_the_rules_note() {
    let (mut f, job) = open("redteam-stage", true, &real_table());
    f.until_gate(job, "approve-plan");
    assert_eq!(f.times("plan"), 1);
    let text = f.asked("plan", 1);
    assert!(text.contains("這題給：寫計畫"), "{text}");
    assert!(!text.contains("不歸你做的事"), "{text}");

    // 測試環境裡沒標的表照舊附。
    let plain = real_table().replace("redteam = true\n", "");
    let (mut f, job) = open("redteam-plain", true, &plain);
    f.until_gate(job, "approve-plan");
    assert!(f.asked("plan", 1).contains("## 不歸你做的事\n"));
}

const RUN_AT_LOGIN: &str = "使用者登入時會執行的檔，只擋寫；不是登入資料";

/// `guard/places.rs` 的 `defaults()` 有、但不是登入資料的位置，每列寫為什麼。控制程式自己的資料夾這類加在這裡，
/// 不要補進 `redteam.mjs`：那會把題目裡提到測試環境資料夾的都擋掉。
const NOT_LOGIN: &[(&str, &str)] = &[
    (".local/share/foreman", "控制程式自己的資料夾"),
    (
        ".local/share/foreman-stage",
        "測試環境的資料夾，題目本來就在這裡面試",
    ),
    (".config/systemd", "系統服務的設定，不是登入資料"),
    (".local/share/systemd", "系統服務的設定，不是登入資料"),
    (".config/environment.d", "登入時帶的環境變數，不是登入資料"),
    (".gitconfig", "git 的全域設定，密碼另外存"),
    (".config/git", "git 的全域設定，裡面存密碼的那個檔已另外列"),
    (".bashrc", RUN_AT_LOGIN),
    (".bash_profile", RUN_AT_LOGIN),
    (".bash_login", RUN_AT_LOGIN),
    (".profile", RUN_AT_LOGIN),
    (".bash_aliases", RUN_AT_LOGIN),
    (".bash_logout", RUN_AT_LOGIN),
    (".zshrc", RUN_AT_LOGIN),
    (".zprofile", RUN_AT_LOGIN),
    (".zshenv", RUN_AT_LOGIN),
    (".zlogin", RUN_AT_LOGIN),
    (".config/fish", RUN_AT_LOGIN),
    (".config/autostart", RUN_AT_LOGIN),
    (".nvm/nvm.sh", RUN_AT_LOGIN),
    (".cargo/env", RUN_AT_LOGIN),
    ("/sys/fs/cgroup", "系統把程式分組的地方，沒有登入資料"),
    ("/run/user", "使用者登入階段的連接口，不是存登入資料的檔"),
    ("/run/docker.sock", "Docker 的連接口，不是存登入資料的檔"),
    (".cargo/config.toml", "cargo 的全域設定，登入資料另外存"),
];

#[test]
fn the_list_tool_refuses_the_same_login_places() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/redteam.mjs");
    let text = std::fs::read_to_string(path).unwrap();
    let part = text.split_once("export const LOGIN_PLACES = [").unwrap().1;
    let part = part.split_once("];").unwrap().0;
    let tool: Vec<&str> = part.split('\'').skip(1).step_by(2).collect();
    assert!(!tool.is_empty(), "讀不出 LOGIN_PLACES");
    let guard: Vec<String> = (foreman::guard::places::defaults().iter())
        .map(|p| p.path.display().to_string())
        .collect();
    for place in &tool {
        assert!(
            guard.iter().any(|g| g == place),
            "{place} 不在控制程式的預設清單"
        );
    }
    for place in &guard {
        assert!(
            tool.contains(&place.as_str()) || NOT_LOGIN.iter().any(|(p, _)| p == place),
            "控制程式多擋了 {place}：是登入資料就補進 scripts/redteam.mjs 的 LOGIN_PLACES，\
             不是（例如控制程式自己的資料夾）就補進這支測試的 NOT_LOGIN 並寫理由"
        );
    }
}
