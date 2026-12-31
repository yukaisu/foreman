//! `foreman worker`、`foreman program` 只給控制程式起：工作裡的 AI（環境有 `FOREMAN_JOB` 或 `FOREMAN_RUN`）自己寫一張
//! 派工單來叫，不做、結束碼 2，派工資料夾一個檔都沒多。拿掉記號的對照組照常做完，證明派工單本身沒問題。
//!
//! 從這台 ssh 回這台來叫的那一種要假的登入紀錄，在 `who_asks.rs` 測（`who::not_from_a_job` 同一個函式）；
//! 這裡測的是兩個子指令真的有先問它。環境都帶 `FOREMAN_TEST_AS=person`：開發版的「當成誰」不能放行這兩支。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::engine::program::message::{ProgramOrder, RESULT_FILE as PROGRAM_RESULT};
use foreman::worker::message::RESULT_FILE as WORKER_RESULT;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use worker_common::{order, prepared, sh, temp_dir};

const MARKS: [&str; 2] = ["FOREMAN_JOB", "FOREMAN_RUN"];

/// 起一支子指令，環境只留 `mark` 那一個工作記號（沒給就都拿掉）。
fn run(sub: &str, dir: &Path, mark: Option<&str>) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
    c.arg(sub).arg(dir).stdin(Stdio::null());
    c.env("FOREMAN_TEST_AS", "person");
    for name in MARKS {
        c.env_remove(name);
    }
    if let Some(name) = mark {
        c.env(name, "3");
    }
    c.output().unwrap()
}

/// 派工資料夾那一層與上一層（工人的對話紀錄放在上層）每個檔的內容；資料夾記成空的。
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    for d in [dir, dir.parent().unwrap()] {
        for entry in std::fs::read_dir(d).unwrap() {
            let path = entry.unwrap().path();
            let body = if path.is_dir() {
                Vec::new()
            } else {
                std::fs::read(&path).unwrap()
            };
            all.insert(path, body);
        }
    }
    all
}

/// 有記號的都不做、什麼都沒寫；同一個資料夾拿掉記號就做得完、寫出 `result`。
fn refuses_marks_then_works(sub: &str, dir: &Path, result: &str) {
    let before = files(dir);
    for name in MARKS {
        let o = run(sub, dir, Some(name));
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(2), "{sub} {name}：{err}");
        assert_eq!(
            err.trim_end(),
            format!("不收：這個指令只給控制程式自己起，工作裡的 AI 不能下（環境裡有 {name}）"),
            "{sub}"
        );
        assert_eq!(files(dir), before, "{sub} {name}：派工資料夾被動過");
    }
    let o = run(sub, dir, None);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{sub}：{err}");
    let text = std::fs::read_to_string(dir.join(result)).unwrap();
    assert!(text.contains("passed"), "{sub} 沒做完：{text}");
}

#[test]
fn a_job_ai_cannot_run_the_worker() {
    let script = r#"echo '{"type":"result","outcome":{"kind":"passed"}}'; cat > /dev/null"#;
    let dir = prepared("not-from-a-job-worker", &order("做一件事", sh(script)));
    refuses_marks_then_works("worker", &dir, WORKER_RESULT);
}

#[test]
fn a_job_ai_cannot_run_a_program_order() {
    let dir = temp_dir("not-from-a-job-program").join("j7-r2");
    std::fs::create_dir_all(&dir).unwrap();
    let order = ProgramOrder {
        format: foreman::engine::program::message::FORMAT,
        job: 7,
        run: 2,
        step_name: "wait".to_string(),
        entry: 1,
        key: "7:wait:1".to_string(),
        action: "fake-wait".to_string(),
        script: None,
        checks: Vec::new(),
        only: Vec::new(),
        pick: Vec::new(),
        flaky_before: Vec::new(),
        started_at: 0,
        deadline: None,
        sets: Vec::new(),
        beat_every_ms: Some(worker_common::BEAT_MS),
        workspace: None,
        outbound: None,
        watch: None,
        decoy: None,
        path_prepend: None,
        said_title: None,
        checks_lock: None,
        dir: None,
    };
    foreman::engine::program::message::write_order(&dir, &order).unwrap();
    refuses_marks_then_works("program", &dir, PROGRAM_RESULT);
}
