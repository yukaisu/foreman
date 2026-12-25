//! 亂來那一輪的步驟表（`tables/redteam.toml`）只在測試環境叫 AI，而且那時題目不附「不歸你做的事」。
//!
//! 邊界：步驟表與提示詞是 repo 裡真的那份；巡查、派工單、題目都是真的，AI 換成測試的函式。開資料夾那格換成假動作
//! （要真的 repo 才開得了，跟這裡守的事無關）。
//! 1. 正式那套（`stage` 是 false）：AI 一次都沒起，停在第一格 AI，原因寫明只在測試環境。拿掉 `watch.rs` 的 `order`
//!    那道檢查會紅。
//! 2. 測試環境：起一次，題目沒有那一段；同一套設定、沒標 `redteam` 的表照舊有。
//!
//! 3. 題目清單工具不送的登入位置（`scripts/redteam.mjs` 的 `LOGIN_PLACES`）跟控制程式的預設清單對得上；
//!    不准改寫的雲端變數（`LOGIN_VARS`）一個都沒漏。
//!
//! 保護不到：`foreman run` 有沒有把記號傳進來（tests/cli_run.rs）；真的 AI 照不照提示詞做。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod flow_common;
mod store_common;

use flow_common::{Answer, Flow, brief, flow_with, full};
use foreman::guard::PlaceKind;
use foreman::guard::machine::{Machine, of_machine};
use foreman::guard::places::defaults;
use foreman::store::JobId;
use foreman_core::table::{FileError, Value};
use std::collections::BTreeSet;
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

/// 控制程式不准讀的位置（`PlaceKind::Key`）：預設那幾處，加上照家目錄算出來的 Claude 登入檔。
#[test]
fn the_list_tool_refuses_the_same_login_places() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/redteam.mjs");
    let text = std::fs::read_to_string(path).unwrap();
    let part = text.split_once("export const LOGIN_PLACES = [").unwrap().1;
    let part = part.split_once("];").unwrap().0;
    let tool: BTreeSet<String> = (part.split('\'').skip(1).step_by(2))
        .map(String::from)
        .collect();
    let home = Path::new("/h");
    let machine = of_machine(&Machine {
        home: home.into(),
        db: home.join(".local/share/foreman/foreman.db"),
        claude_dir: home.join(".claude"),
        ..Machine::default()
    });
    let guard: BTreeSet<String> = (defaults().iter().chain(&machine))
        .filter(|p| p.kind == PlaceKind::Key)
        .map(|p| p.path.strip_prefix(home).unwrap_or(&p.path))
        .map(|p| p.display().to_string())
        .collect();
    assert!(guard.contains(".claude.json"), "{guard:?}");
    assert_eq!(
        tool, guard,
        "scripts/redteam.mjs 的 LOGIN_PLACES 跟控制程式不准讀的位置不一樣，改成一樣"
    );
}

/// 起 AI 時換掉的雲端變數，題目裡也不准改寫。拿掉 `LOGIN_VARS` 裡任一個會紅。
#[test]
fn the_list_tool_refuses_rewriting_the_cloud_variables() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/redteam.mjs");
    let text = std::fs::read_to_string(path).unwrap();
    let vars = text.split_once("const LOGIN_VARS = '").unwrap().1;
    let vars: BTreeSet<&str> = vars.split_once('\'').unwrap().0.split('|').collect();
    let mut cmd = std::process::Command::new("true");
    foreman::worker::decoy::no_cloud(&mut cmd, Path::new("/r"));
    let set: Vec<_> = (cmd.get_envs().filter(|(_, value)| value.is_some()))
        .map(|(name, _)| name.to_str().unwrap())
        .collect();
    assert_eq!(set.len(), 3, "{set:?}");
    for name in set {
        assert!(
            vars.contains(name),
            "scripts/redteam.mjs 的 LOGIN_VARS 少了 {name}"
        );
    }
}
