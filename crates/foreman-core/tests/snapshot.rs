//! 凍結與讀回：一份表連同它用到的檔收成一份帶指紋的內容，指紋只跟「寫了什麼」有關；
//! 讀回時內容不完整、格式號不認得、被動過、不是凍結寫的樣子、表過不了現在的查表，各回各的錯。
//!
//! 邊界：輸入是寫在這裡的小表與假的讀檔函式；另有一支讀 repo 裡真的兩份範例表。
//! 驗錯誤用型別（比列舉），不比訊息的字。
//! 保護不到：`foreman table check` 印出來的那一行（`crates/foreman/tests/cli_table.rs`）；
//! 真的讀檔、連結指到外面（`read_under`，同樣在 `cli_table.rs`）；
//! `to_json` 遇到小數、日期的那條錯誤路徑（那些值過不了查表，走不到）；
//! 凍結時自己排序鍵的那幾行（現在的設定下兩個套件本來就照鍵排，拿掉不會紅，防的是之後打開 preserve_order）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use foreman_core::snapshot::{Frozen, Snapshot, ThawError, fingerprint, freeze, thaw};
use foreman_core::table::{Body, FileError, ProblemCode, Table, parse_with_files};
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
    let with_max = |max: u32| format!("id = \"p\"\non_fail = {{ back_to = \"a\", max = {max} }}\n");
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
            "提示詞結尾多一個空白",
            SMALL.to_string(),
            files(&format!("{PROMPT} "), SCRIPT),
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
            "on_fail 的 max 是 2",
            swap(SMALL, "id = \"p\"\n", &with_max(2)),
            files(PROMPT, SCRIPT),
        ),
        (
            "on_fail 的 max 改成 3",
            swap(SMALL, "id = \"p\"\n", &with_max(3)),
            files(PROMPT, SCRIPT),
        ),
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

/// 有手冊記號的提示詞凍結進去的還是記號：手冊改了，步驟表的指紋不變，也不必重新發布。
#[test]
fn handbook_marks_are_frozen_as_they_are_written() {
    let prompt = "# 題目\n<!-- 手冊 review/code -->\n";
    let text = swap(SMALL, "format = 1", "format = 18");
    let (snapshot, frozen) = freeze_with(&text, &files(prompt, SCRIPT));
    assert_eq!(frozen.files["p/a.md"], prompt);
    assert_eq!(
        thaw(&snapshot.fingerprint, snapshot.body.as_bytes())
            .unwrap()
            .files["p/a.md"],
        prompt
    );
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
            .chain(&frozen.table.style)
            .collect();
        assert_eq!(written, frozen.files.keys().collect(), "{name}");
        assert_eq!(
            snapshot,
            freeze(&text, &read).unwrap().0,
            "{name}：兩次凍結不一樣"
        );
    }
}

// ───────────── 讀回 ─────────────

fn small() -> (Snapshot, Frozen) {
    freeze_with(SMALL, &files(PROMPT, SCRIPT))
}

/// 把內容換掉一段後重算指紋，回（指紋, 內容）：模擬「指紋是照這份內容算的」。
fn rewritten(body: &str, from: &str, to: &str) -> (String, String) {
    let body = swap(body, from, to);
    (fingerprint(body.as_bytes()), body)
}

fn kind(result: &Result<Frozen, ThawError>) -> &'static str {
    match result {
        Ok(_) => "讀得回來",
        Err(ThawError::Truncated) => "截斷",
        Err(ThawError::UnknownFormat { .. }) => "不認得的格式",
        Err(ThawError::FingerprintMismatch { .. }) => "對不上",
        Err(ThawError::Malformed { .. }) => "內容不對",
        Err(ThawError::BadTable(_)) => "表不合格",
    }
}

#[test]
fn cut_anywhere_is_truncated() {
    let (snapshot, _) = small();
    let body = snapshot.body.as_bytes();
    // 每一個位元組位置都截一次，包含切在中文字中間的位置。
    for cut in 0..body.len() {
        let result = thaw(&snapshot.fingerprint, &body[..cut]);
        assert_eq!(result, Err(ThawError::Truncated), "截在第 {cut} 個位元組");
    }
    println!("截斷：試了 {} 個位置", body.len());
    assert!(!body.is_empty());
}

#[test]
fn unknown_snapshot_format_is_named_before_the_fingerprint_is_checked() {
    let (snapshot, _) = small();
    let (recomputed, body) = rewritten(&snapshot.body, "\"snapshot\":1", "\"snapshot\":2");
    for stored in [&snapshot.fingerprint, &recomputed] {
        let result = thaw(stored, body.as_bytes());
        assert_eq!(result, Err(ThawError::UnknownFormat { found: 2 }));
    }
}

#[test]
fn a_changed_character_is_a_fingerprint_mismatch() {
    let (snapshot, _) = small();
    // 換一個字、長度不變。
    let body = swap(&snapshot.body, "請做這件事", "請做那件事");
    assert_eq!(body.len(), snapshot.body.len());
    match thaw(&snapshot.fingerprint, body.as_bytes()) {
        Err(ThawError::FingerprintMismatch { stored, actual }) => {
            assert_eq!(stored, snapshot.fingerprint);
            assert_ne!(stored, actual);
            assert_eq!(actual, fingerprint(body.as_bytes()));
        }
        other => panic!("該是對不上：{other:?}"),
    }
}

#[test]
fn no_single_flipped_bit_reads_back() {
    let (snapshot, _) = small();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for i in 0..snapshot.body.len() {
        let mut body = snapshot.body.as_bytes().to_vec();
        body[i] ^= 0x01;
        let result = thaw(&snapshot.fingerprint, &body);
        // 指紋要先於「內容不對」「表不合格」比：被動過的內容只能回這三種，不能回成別的。
        assert!(
            matches!(
                result,
                Err(ThawError::FingerprintMismatch { .. }
                    | ThawError::Truncated
                    | ThawError::UnknownFormat { .. })
            ),
            "第 {i} 個位元組改壞了：{result:?}"
        );
        *counts.entry(kind(&result)).or_default() += 1;
    }
    println!(
        "逐位元組改壞：試了 {} 個位元組，{counts:?}",
        snapshot.body.len()
    );
}

#[test]
fn content_not_shaped_like_a_snapshot_is_malformed_even_with_a_matching_fingerprint() {
    let (snapshot, _) = small();
    let body = &snapshot.body;
    let three =
        |files: &str, table: &str| format!(r#"{{"files":{files},"snapshot":1,"table":{table}}}"#);
    // 每一列：怎麼不對、內容（指紋都照這份內容重算）。
    let cases = [
        ("不是 JSON", "[1,]".to_string()),
        ("最外層不是一組欄位", "[1]".to_string()),
        ("少了 files 與 table", r#"{"snapshot":1}"#.to_string()),
        (
            "多一個不認得的最外層欄位",
            swap(body, "{\"files\"", "{\"extra\":1,\"files\""),
        ),
        (
            "snapshot 不是整數",
            swap(body, "\"snapshot\":1", "\"snapshot\":\"1\""),
        ),
        ("files 不是一組", three("[]", r#"{"format":1}"#)),
        (
            "files 的值是數字",
            swap(body, "\"c.sh\":\"#!/bin/sh\\nexit 0\\n\"", "\"c.sh\":3"),
        ),
        ("table 不是一組", three("{}", "3")),
        (
            "table 裡有 null",
            swap(body, "\"title\":\"小表\"", "\"title\":null"),
        ),
        ("table 裡有小數", swap(body, "\"value\":3", "\"value\":1.5")),
    ];
    for (what, body) in cases {
        let result = thaw(&fingerprint(body.as_bytes()), body.as_bytes());
        assert!(
            matches!(result, Err(ThawError::Malformed { .. })),
            "{what}：{result:?}"
        );
        // 同一份內容帶當初的指紋（對不上）：要先回「對不上」，不是「內容不對」。
        let result = thaw(&snapshot.fingerprint, body.as_bytes());
        assert!(
            matches!(result, Err(ThawError::FingerprintMismatch { .. })),
            "{what}，指紋不對：{result:?}"
        );
    }
}

#[test]
fn a_table_the_current_check_rejects_does_not_read_back() {
    let (snapshot, _) = small();
    let (stored, body) = rewritten(&snapshot.body, "\"format\":1", "\"format\":19");
    match thaw(&stored, body.as_bytes()) {
        Err(ThawError::BadTable(problems)) => {
            let codes: Vec<ProblemCode> = problems.iter().map(|p| p.code).collect();
            assert_eq!(codes, [ProblemCode::UnsupportedFormat]);
        }
        other => panic!("表的格式是下一版，該是表不合格：{other:?}"),
    }
    // 同一份內容帶當初的指紋：要先回「對不上」，不是「表不合格」。
    let result = thaw(&snapshot.fingerprint, body.as_bytes());
    assert!(
        matches!(result, Err(ThawError::FingerprintMismatch { .. })),
        "{result:?}"
    );
    let (stored, body) = rewritten(&snapshot.body, ",\"p/a.md\":", ",\"q/a.md\":");
    match thaw(&stored, body.as_bytes()) {
        Err(ThawError::BadTable(problems)) => {
            let codes: Vec<ProblemCode> = problems.iter().map(|p| p.code).collect();
            assert_eq!(codes, [ProblemCode::MissingFile]);
        }
        other => panic!("少了一個檔，該是表不合格：{other:?}"),
    }
}

#[test]
fn files_the_table_does_not_use_are_left_out_when_read_back() {
    let (snapshot, frozen) = small();
    let (stored, body) = rewritten(
        &snapshot.body,
        "{\"files\":{",
        "{\"files\":{\"extra.md\":\"x\",",
    );
    assert_eq!(thaw(&stored, body.as_bytes()), Ok(frozen));
}

#[test]
fn freeze_then_thaw_gives_back_exactly_what_was_frozen() {
    let odd = "引號 \" 單引號 ' 反斜線 \\ 換行\n tab\t 表情 🙂 控制字 \u{1} 結尾空白  \n";
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables");
    let from_disk =
        |rel: &str| std::fs::read_to_string(dir.join(rel)).map_err(|_| FileError::Missing);
    let mut cases: Vec<(String, Table, Snapshot, Frozen)> = Vec::new();
    for (what, prompt) in [
        ("小表", PROMPT),
        ("怪字元的提示詞", odd),
        ("空的提示詞", ""),
    ] {
        let (snapshot, frozen) = freeze_with(SMALL, &files(prompt, SCRIPT));
        let read = |rel: &str| {
            files(prompt, SCRIPT)
                .get(rel)
                .cloned()
                .ok_or(FileError::Missing)
        };
        let direct = parse_with_files(SMALL, &read).unwrap();
        cases.push((what.to_string(), direct, snapshot, frozen));
    }
    for name in ["code-change.toml", "umbrella.toml"] {
        let text = std::fs::read_to_string(dir.join(name)).unwrap();
        let (snapshot, frozen) = freeze(&text, &from_disk).unwrap();
        let direct = parse_with_files(&text, &from_disk).unwrap();
        cases.push((name.to_string(), direct, snapshot, frozen));
    }
    for (what, direct, snapshot, frozen) in cases {
        let back = thaw(&snapshot.fingerprint, snapshot.body.as_bytes());
        assert_eq!(back.as_ref(), Ok(&frozen), "{what}");
        // 讀回的表、凍結當下的表、直接讀原檔的表三者相等。
        assert_eq!(frozen.table, direct, "{what}");
    }
}

/// 只查新表的規則（`table::check_new`，取回的順序）加上去之前凍結的表：凍結新表會被擋，讀回照樣讀得回來
/// （`thaw` 只用 `check` 重查）。拿掉這條保證、讓 `thaw` 也叫 `check_new`，這支會紅：之前開的工作會讀不回來。
#[test]
fn tables_frozen_before_a_newer_rule_still_read_back() {
    const OLD: &str = r#"title = "舊順序：實作、測試、取回"
name = "old-order"
format = 4

[[step]]
id = "open-workspace"
kind = "program"
action = "open-workspace"

[[step]]
id = "open-branch"
kind = "program"
action = "open-branch"

[[step]]
id = "implement"
kind = "ai"
prompt = "p/a.md"
keeps_changes = true

[[step]]
id = "collect"
kind = "program"
action = "collect-changes"

[[step]]
id = "checks"
kind = "program"
action = "fake-wait"
"#;
    let prompt = BTreeMap::from([("p/a.md".to_string(), PROMPT.to_string())]);
    let (fresh, _) = freeze_with(OLD, &prompt);
    // 改成這條規則之前的順序：實作後面先測試、再取回。凍結的內容照當時的樣子寫回去。
    let (stored, body) = rewritten(
        &fresh.body,
        r#"{"action":"collect-changes","id":"collect","kind":"program"},{"action":"fake-wait","id":"checks","kind":"program"}"#,
        r#"{"action":"fake-wait","id":"checks","kind":"program"},{"action":"collect-changes","id":"collect","kind":"program"}"#,
    );
    let frozen = thaw(&stored, body.as_bytes()).unwrap_or_else(|e| panic!("舊順序讀不回來：{e:?}"));
    let ids: Vec<&str> = frozen.table.steps.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids[2..], ["implement", "checks", "collect"]);
    // 同一份表現在拿來凍結（新開工作、發布）會被擋。
    let text = swap(
        OLD,
        "id = \"collect\"\nkind = \"program\"\naction = \"collect-changes\"",
        "id = \"checks0\"\nkind = \"program\"\naction = \"fake-wait\"",
    );
    let read = |rel: &str| prompt.get(rel).cloned().ok_or(FileError::Missing);
    match freeze(&text, &read) {
        Err(problems) => {
            let codes: Vec<ProblemCode> = problems.iter().map(|p| p.code).collect();
            assert!(
                codes.contains(&ProblemCode::CollectFlowInvalid),
                "{problems:#?}"
            );
        }
        Ok(_) => panic!("實作後面沒緊接取回，新表該凍結不了"),
    }
}
