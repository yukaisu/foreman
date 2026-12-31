//! 範例表都合格（連只查新表的規則 `check_new` 也過，拿來開新工作不會被擋），而且合起來用到格式的每一個欄位——範例檔就是格式說明，漏寫一個欄位等於文件少一段。
//!
//! 邊界：讀的是 repo 裡真的 `examples/tables/*.toml` 與 `next/`、`next-mockup/` 底下的 `*.toml`（同名表的下一版），提示詞與腳本檔的內容也是從磁碟讀；
//! 「格式有哪些欄位」直接讀 `table` 模組的 `*_KEYS` 常數，這裡不另抄一份。
//! 保護不到：範例的註解寫得對不對（只能靠讀）。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use foreman_core::table::{self, parse_with_files};
use std::collections::BTreeSet;
use std::path::PathBuf;
use toml::Value;

const EXAMPLES: [&str; 10] = [
    "code-change.toml",
    "criteria-demo.toml",
    "demo-gates.toml",
    "demo-program.toml",
    "format4-demo.toml",
    "leftovers-demo.toml",
    "next-mockup/demo-gates.toml",
    "next/demo-gates.toml",
    "open-children.toml",
    "umbrella.toml",
];

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(dir().join(name)).unwrap()
}

#[test]
fn examples_are_valid_and_their_files_exist() {
    for name in EXAMPLES {
        let from_disk = |rel: &str| {
            std::fs::read_to_string(dir().join(rel)).map_err(|_| table::FileError::Missing)
        };
        let table = parse_with_files(&read(name), &from_disk)
            .unwrap_or_else(|problems| panic!("{name} 不合格：{problems:#?}"));
        // 範例表拿來開新工作也要過（只查新表的規則：改的檔要留的格子緊接取回、取回前有開分支）。
        let newer = table::check_new(&table);
        assert!(newer.is_empty(), "{name} 開不了新工作：{newer:#?}");
        // next/、next-mockup/ 底下放的是同名表的下一版，所以比檔名本體，不比資料夾。
        let stem = std::path::Path::new(name).file_stem().unwrap();
        assert_eq!(table.name, stem.to_str().unwrap(), "表的 name 跟檔名對不上");
    }
}

#[test]
fn examples_folder_has_no_table_this_test_skips() {
    let mut found: Vec<String> = Vec::new();
    for sub in ["", "next/", "next-mockup/"] {
        found.extend(
            std::fs::read_dir(dir().join(sub))
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .filter(|n| n.ends_with(".toml"))
                .map(|n| format!("{sub}{n}")),
        );
    }
    found.sort();
    assert_eq!(found, EXAMPLES, "examples/tables/ 的表跟這支測試查的對不上");
}

/// 格式 7 加的是兩個值、不是欄位，欄位那支測試看不到，另外查有範例用到。
#[test]
fn examples_use_the_two_values_of_format_seven() {
    let text = read("leftovers-demo.toml");
    assert!(text.contains("format = 7"), "{text}");
    for value in ["\"leftovers\"", "ask = \"wrap_up\""] {
        assert!(text.contains(value), "範例沒用到 {value}");
    }
}

#[test]
fn examples_use_every_field_of_the_format() {
    // 收集兩份範例裡出現過的欄位，記成「哪一類.欄位名」。
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut note = |group: &str, t: &toml::Table| {
        seen.extend(t.keys().map(|k| format!("{group}.{k}")));
    };
    for name in EXAMPLES {
        let root: toml::Table = read(name).parse().unwrap();
        note("table", &root);
        for fact in root
            .get("facts")
            .and_then(Value::as_table)
            .into_iter()
            .flat_map(|t| t.values())
        {
            note("fact", fact.as_table().unwrap());
        }
        for step in root["step"].as_array().unwrap() {
            let step = step.as_table().unwrap();
            note("step", step);
            note(step["kind"].as_str().unwrap(), step);
            for cond in step
                .get("when")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                note("cond", cond.as_table().unwrap());
            }
            for pick in step
                .get("pick")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                note("pick", pick.as_table().unwrap());
            }
            if let Some(on_fail) = step.get("on_fail") {
                note("on_fail", on_fail.as_table().unwrap());
            }
        }
    }

    let mut expected: Vec<String> = Vec::new();
    let mut want = |group: &str, keys: &[&str]| {
        expected.extend(keys.iter().map(|k| format!("{group}.{k}")));
    };
    want("table", table::TABLE_KEYS);
    want("table", table::FORMAT4_TABLE_KEYS);
    want("fact", table::FACT_KEYS);
    want("cond", table::COND_KEYS);
    want("on_fail", table::ON_FAIL_KEYS);
    want("step", table::COMMON_STEP_KEYS);
    for (kind, keys) in table::KINDS {
        want(kind, keys);
    }
    want("step", table::FORMAT2_STEP_KEYS);
    want("gate", table::FORMAT2_GATE_KEYS);
    want("ai", table::FORMAT3_AI_KEYS);
    want("gate", table::FORMAT3_GATE_KEYS);
    want("ai", table::FORMAT4_AI_KEYS);
    want("program", table::FORMAT4_PROGRAM_KEYS);
    want("step", table::FORMAT4_STEP_KEYS);
    want("pick", table::PICK_KEYS);
    want("children", table::FORMAT12_CHILDREN_KEYS);
    assert!(
        expected.len() > 20,
        "格式只有 {} 個欄位，不對勁",
        expected.len()
    );
    let missing: Vec<&String> = expected.iter().filter(|k| !seen.contains(*k)).collect();
    println!(
        "格式共 {} 個「哪一類.欄位」，範例沒用到 {} 個",
        expected.len(),
        missing.len()
    );
    assert!(
        missing.is_empty(),
        "範例沒用到這些欄位，補進 examples/tables/：{missing:?}"
    );
}
