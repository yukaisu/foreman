//! repo 裡的改版用步驟表 `tables/upgrade.toml` 跟它的兩份第二份對得上：
//! 1. 表本身查得過（`foreman table check`），每格程式動作都有程式。
//! 2. 給人讀的 `tables/upgrade.md`：「## <格子名>：…」那幾節照順序剛好是表的每一格，表加了格子、說明沒寫，這裡紅。
//! 3. 判斷代號：程式的四個字（`VERDICTS`）跟網頁格式改版報告面板 `verdict` 那一列寫的一樣。
//!
//! 保護不到：說明每節寫得對不對（靠審查）；提示詞叫真的 Claude Code 判得好不好（第二條線的真 Claude 測試）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman::store::VERDICTS;
use foreman_core::actions::ACTIONS;
use foreman_core::snapshot::freeze;
use foreman_core::table::{Body, FileError};
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn steps() -> Vec<(String, Body)> {
    let dir = repo().join("tables");
    let text = std::fs::read_to_string(dir.join("upgrade.toml")).unwrap();
    let read = |p: &str| std::fs::read_to_string(dir.join(p)).map_err(|_| FileError::Missing);
    let (_, frozen) = freeze(&text, &read).unwrap_or_else(|p| panic!("改版用的表不合格：{p:#?}"));
    assert_eq!(frozen.table.name, "upgrade");
    frozen
        .table
        .steps
        .into_iter()
        .map(|s| (s.id, s.body))
        .collect()
}

#[test]
fn the_upgrade_table_checks_out_and_every_program_step_has_a_program() {
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .args(["table", "check"])
        .arg(repo().join("tables/upgrade.toml"))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!text.contains("還沒有程式"), "{text}");
    for (id, body) in steps() {
        if let Body::Program { action, .. } = body {
            assert!(
                ACTIONS.iter().any(|a| a.name == action),
                "{id} 的 {action} 不在名單"
            );
        }
    }
}

#[test]
fn the_upgrade_guide_has_one_section_per_step_in_order() {
    let guide = std::fs::read_to_string(repo().join("tables/upgrade.md")).unwrap();
    let sections: Vec<String> = guide
        .lines()
        .filter_map(|l| l.strip_prefix("## "))
        .filter_map(|l| l.split_once('：').map(|(id, _)| id.to_string()))
        .filter(|id| id.chars().all(|c| c.is_ascii_lowercase() || c == '-'))
        .collect();
    let ids: Vec<String> = steps().into_iter().map(|(id, _)| id).collect();
    assert_eq!(sections, ids, "upgrade.md 的格子節要照表的順序剛好每格一節");
}

#[test]
fn verdict_words_match_the_web_format() {
    let readme = std::fs::read_to_string(repo().join("web/format/README.md")).unwrap();
    let row = readme
        .lines()
        .find(|l| l.starts_with("| `verdict` |"))
        .expect("網頁格式沒有 verdict 那一列");
    let mut words: Vec<&str> = row.split('`').skip(3).step_by(2).collect();
    words.sort_unstable();
    let mut mine = VERDICTS.to_vec();
    mine.sort_unstable();
    assert_eq!(words, mine, "{row}");
}
