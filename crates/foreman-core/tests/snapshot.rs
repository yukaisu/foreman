//! 凍結：一份表連同它用到的檔收成一份帶指紋的內容，指紋只跟「寫了什麼」有關。
//!
//! 邊界：輸入是寫在這裡的小表與假的讀檔函式；另有一支讀 repo 裡真的兩份範例表。
//! 驗錯誤用型別（比列舉），不比訊息的字。
//! 保護不到：`foreman table check` 印出來的那一行（`crates/foreman/tests/cli_table.rs`）；
//! 真的讀檔、連結指到外面（`read_under`，同樣在 `cli_table.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman_core::snapshot::{Frozen, Snapshot, freeze};
use foreman_core::table::{Body, FileError, ProblemCode, parse_with_files};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// 一份小表：每一層的欄位都故意不照字母順序寫，四種值（字串、整數、清單、行內表）都有，
/// 字串裡有 tab 與引號。
const SMALL: &str = r#"title = "小表"
name = "small"
format = 1

[facts.n]
type = "int"
set_by = "p"

[[step]]
kind = "ai"
id = "a"
prompt = "p/a.md"

[[step]]
sets = ["n"]
script = "c.sh"
kind = "program"
id = "p"
action = "fake-facts"

[[step]]
when = [{ value = 3, op = "gt", fact = "n" }]
title = "核准\t\"好\""
kind = "gate"
id = "g"
"#;

const PROMPT: &str = "請做這件事。\n第二行 \\ \"引號\"\n";
const SCRIPT: &str = "#!/bin/sh\nexit 0\n";

/// 小表凍結後的指紋。這個值不能改：紅了代表收成 JSON 的方式變了，要修的是程式，不是這個數。
/// 它不是抄這支程式的輸出，是另外用 Python 照同一個定義算的，重算的方法：
/// ```text
/// import tomllib, json, hashlib
/// files = {"p/a.md": PROMPT, "c.sh": SCRIPT}          # 上面兩個常數的內容
/// body = json.dumps({"files": files, "snapshot": 1, "table": tomllib.loads(SMALL)},
///                   sort_keys=True, separators=(",", ":"), ensure_ascii=False)
/// print(hashlib.sha256(body.encode()).hexdigest())
/// ```
const SMALL_FINGERPRINT: &str = "c5df640f775eaccb7e631eb5f608d28d6d3f59375bf9c75a0c1d324f24d5d094";

fn files(prompt: &str, script: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("p/a.md".to_string(), prompt.to_string()),
        ("c.sh".to_string(), script.to_string()),
    ])
}

/// 照 `files` 回答的讀檔函式；不在裡面的算找不到。
fn freeze_with(text: &str, files: &BTreeMap<String, String>) -> (Snapshot, Frozen) {
    let read = |rel: &str| files.get(rel).cloned().ok_or(FileError::Missing);
    freeze(text, &read).unwrap_or_else(|problems| panic!("{problems:#?}\n{text}"))
}

/// 把 `text` 裡的 `from` 換成 `to`；`from` 不在裡面就失敗，免得改寫沒生效、測試白綠。
fn swap(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "表裡找不到要換的 {from:?}");
    text.replacen(from, to, 1)
}

#[test]
fn small_table_has_the_fingerprint_computed_outside_this_program() {
    let (snapshot, frozen) = freeze_with(SMALL, &files(PROMPT, SCRIPT));
    assert_eq!(snapshot.fingerprint, SMALL_FINGERPRINT, "{}", snapshot.body);
    assert_eq!(frozen.files, files(PROMPT, SCRIPT));
}

#[test]
fn fingerprint_changes_with_anything_that_is_written() {
    let original = freeze_with(SMALL, &files(PROMPT, SCRIPT)).0.fingerprint;
    const STEP_A: &str = "[[step]]\nkind = \"ai\"\nid = \"a\"\nprompt = \"p/a.md\"\n\n";
    let step_d = "\n[[step]]\nid = \"d\"\nkind = \"gate\"\ntitle = \"再看\"\n";
    // 每一列：改了什麼、改過的表、改過的檔。
    let cases = [
        (
            "提示詞改一個字",
            SMALL.to_string(),
            files("請做那件事。\n", SCRIPT),
        ),
        (
            "腳本改一個字",
            SMALL.to_string(),
            files(PROMPT, "#!/bin/sh\nexit 1\n"),
        ),
        (
            "某格的 title 改一個字",
            swap(SMALL, "核准", "核可"),
            files(PROMPT, SCRIPT),
        ),
        (
            "條件裡的數字改掉",
            swap(SMALL, "value = 3", "value = 4"),
            files(PROMPT, SCRIPT),
        ),
        ("多一格", format!("{SMALL}{step_d}"), files(PROMPT, SCRIPT)),
        (
            "兩格對調",
            swap(
                &swap(SMALL, STEP_A, ""),
                "[[step]]\nwhen",
                &format!("{STEP_A}[[step]]\nwhen"),
            ),
            files(PROMPT, SCRIPT),
        ),
        (
            "多寫一個選填欄位（值就是預設）",
            swap(SMALL, "id = \"a\"\n", "id = \"a\"\nconversation = \"a\"\n"),
            files(PROMPT, SCRIPT),
        ),
    ];
    let mut seen = vec![original];
    for (what, text, files) in cases {
        let changed = freeze_with(&text, &files).0.fingerprint;
        assert!(
            !seen.contains(&changed),
            "{what}：指紋跟原本或前面某一列一樣"
        );
        seen.push(changed);
    }
}

#[test]
fn fingerprint_ignores_how_the_table_is_laid_out() {
    let original = freeze_with(SMALL, &files(PROMPT, SCRIPT)).0.fingerprint;
    let sorted_head = swap(
        SMALL,
        "title = \"小表\"\nname = \"small\"\nformat = 1\n",
        "format = 1\nname = \"small\"\ntitle = \"小表\"\n",
    );
    let inline_facts = swap(
        &swap(SMALL, "[facts.n]\ntype = \"int\"\nset_by = \"p\"\n", ""),
        "format = 1\n",
        "format = 1\nfacts = { n = { set_by = \"p\", type = \"int\" } }\n",
    );
    // 每一列：怎麼改寫、改寫過的表。
    let cases = [
        (
            "加註解與空行",
            swap(
                SMALL,
                "format = 1\n",
                "\n# 註解\nformat = 1   # 行尾註解\n\n\n",
            ),
        ),
        ("欄位順序打亂", sorted_head),
        ("[facts.n] 改寫成行內", inline_facts),
        (
            "雙引號改單引號",
            swap(&swap(SMALL, "\"small\"", "'small'"), "\"小表\"", "'小表'"),
        ),
        ("3 寫成 +3", swap(SMALL, "value = 3", "value = +3")),
        ("3 寫成 0x3", swap(SMALL, "value = 3", "value = 0x3")),
    ];
    for (what, text) in cases {
        let (snapshot, _) = freeze_with(&text, &files(PROMPT, SCRIPT));
        assert_eq!(snapshot.fingerprint, original, "{what}\n{text}");
    }
}

#[test]
fn only_what_is_written_goes_in_no_defaults_are_filled() {
    // a 格沒寫 conversation（程式讀進來會補成 "a"），凍結的內容裡不該出現。
    let (snapshot, frozen) = freeze_with(SMALL, &files(PROMPT, SCRIPT));
    assert!(!snapshot.body.contains("conversation"), "{}", snapshot.body);
    assert!(!snapshot.body.contains('\n'), "要是一行：{}", snapshot.body);
    assert_eq!(snapshot.fingerprint.len(), 64);
    // 讀進來的表照樣有補上的預設值，只是凍結的內容不收。
    assert_eq!(
        frozen.table,
        parse_with_files(SMALL, &|_| Ok(String::new())).unwrap()
    );
}

#[test]
fn freeze_fails_with_the_same_problems_the_table_check_gives() {
    let broken = swap(SMALL, "kind = \"gate\"", "kind = \"human\"");
    let read = |rel: &str| {
        files(PROMPT, SCRIPT)
            .get(rel)
            .cloned()
            .ok_or(FileError::Missing)
    };
    let problems = freeze(&broken, &read).unwrap_err();
    assert_eq!(problems, parse_with_files(&broken, &read).unwrap_err());
    assert_eq!(problems[0].code, ProblemCode::UnknownKind);
    // 每一列：讀提示詞時回的錯、預期的問題代號。
    let cases = [
        (FileError::Missing, ProblemCode::MissingFile),
        (FileError::Outside, ProblemCode::FileOutside),
        (FileError::NotText, ProblemCode::FileNotText),
        (
            FileError::Unreadable("沒有權限".to_string()),
            ProblemCode::FileUnreadable,
        ),
    ];
    for (error, code) in cases {
        let read = |rel: &str| match rel {
            "p/a.md" => Err(error.clone()),
            _ => Ok(SCRIPT.to_string()),
        };
        let problems = freeze(SMALL, &read).unwrap_err();
        let codes: Vec<ProblemCode> = problems.iter().map(|p| p.code).collect();
        assert_eq!(codes, [code], "{error:?}");
    }
}

#[test]
fn both_examples_freeze_and_count_each_file_once() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables");
    let read = |rel: &str| std::fs::read_to_string(dir.join(rel)).map_err(|_| FileError::Missing);
    for name in ["code-change.toml", "umbrella.toml"] {
        let text = std::fs::read_to_string(dir.join(name)).unwrap();
        let (snapshot, frozen) = freeze(&text, &read).unwrap();
        assert_eq!(
            frozen.table,
            parse_with_files(&text, &read).unwrap(),
            "{name}"
        );
        for (path, content) in &frozen.files {
            assert_eq!(*content, std::fs::read_to_string(dir.join(path)).unwrap());
        }
        // 收進來的檔剛好是表裡寫到的那些路徑，同一個檔被兩格用到只收一次。
        let written: BTreeSet<&String> = frozen
            .table
            .steps
            .iter()
            .filter_map(|step| match &step.body {
                Body::Ai { prompt, .. } => Some(prompt),
                Body::Program { script, .. } => script.as_ref(),
                _ => None,
            })
            .collect();
        assert_eq!(written, frozen.files.keys().collect(), "{name}");
        assert_eq!(
            snapshot,
            freeze(&text, &read).unwrap().0,
            "{name}：兩次凍結不一樣"
        );
    }
}
