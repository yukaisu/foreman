//! 讀 `web/format/README.md`（畫面與後端之間的資料格式）與 `web/fixtures/` 假資料的那幾支測試共用的小工具。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use serde_json::Value;
use std::path::{Path, PathBuf};

/// `web/fixtures/` 每份情境的檔名（不含 `.json`）。`many`、`from-store` 是程式造的，見 `web_fixtures_many.rs`、`web_fixtures_store.rs`。
pub const SCENARIOS: [&str; 14] = [
    "prevent",
    "normal",
    "planning",
    "planning-ready",
    "review",
    "trouble",
    "act-replies",
    "unpaired",
    "offline",
    "stalled",
    "partial",
    "wrap-up",
    "many",
    "from-store",
];

/// 對照表那一節的標題。
pub const MAPPING: &str = "## foreman 的情況對到哪";

pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn doc() -> String {
    std::fs::read_to_string(repo().join("web/format/README.md")).unwrap()
}

pub fn fixture(name: &str) -> Value {
    let path = repo().join(format!("web/fixtures/{name}.json"));
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("讀不到 {}：{e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}.json 不是合格的 JSON：{e}"))
}

/// 從標題那一行取到下一個同級或更高一級的標題前。
pub fn section(doc: &str, heading: &str) -> String {
    let level = heading.chars().take_while(|c| *c == '#').count();
    let mut lines = doc.lines().skip_while(|l| l.trim_end() != heading);
    assert!(lines.next().is_some(), "說明裡找不到「{heading}」這一節");
    let mut out = String::new();
    for line in lines {
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if hashes > 0 && hashes <= level && line.chars().nth(hashes) == Some(' ') {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// 一列表格切成格（去掉頭尾的 `|` 與每格前後空白）。
pub fn cells(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|c| c.trim().to_string())
        .collect()
}

/// 一張表：表頭與每一列（不含分隔列）。
pub struct Table {
    pub head: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// 表頭叫 `name` 的那一欄是第幾欄；沒有就 panic。
    pub fn col(&self, name: &str) -> usize {
        self.head
            .iter()
            .position(|h| h == name)
            .unwrap_or_else(|| panic!("表頭 {:?} 沒有「{name}」這一欄", self.head))
    }
}

/// 一節文字裡表頭整列等於 `header` 的那張表。找不到或找到兩張以上都 panic，印節的開頭與表頭：
/// 說明改了寫法時直接紅，不默默讀到別張表。
pub fn table(section_text: &str, header: &str) -> Table {
    let lines: Vec<&str> = section_text.lines().collect();
    let starts: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(i, l)| {
            l.trim() == header && (*i == 0 || !lines[i - 1].trim_start().starts_with('|'))
        })
        .map(|(i, _)| i)
        .collect();
    let first_line = section_text.lines().next().unwrap_or("");
    assert!(
        starts.len() == 1,
        "表頭「{header}」在這一節找到 {} 張表，要剛好一張（節的開頭：{first_line}）",
        starts.len()
    );
    let rows: Vec<Vec<String>> = lines[starts[0]..]
        .iter()
        .take_while(|l| l.trim_start().starts_with('|'))
        .skip(2)
        .map(|l| cells(l))
        .collect();
    assert!(!rows.is_empty(), "表頭「{header}」底下一列都沒有");
    Table {
        head: cells(header),
        rows,
    }
}

/// 一段字裡所有反引號包住的詞（依出現順序）。
pub fn ticked(text: &str) -> Vec<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

/// 一段字裡 `lead` 之後、到第一個「；」「。」或 `|` 之前的代號（反引號裡只有小寫英文與底線的詞）。
/// 找不到 `lead` 就 panic。
pub fn codes_after(text: &str, lead: &str) -> Vec<String> {
    let start = text
        .find(lead)
        .unwrap_or_else(|| panic!("這段字裡找不到「{lead}」：{text}"));
    let rest = &text[start + lead.len()..];
    let end = rest.find(['；', '。', '|']).unwrap_or(rest.len());
    ticked(&rest[..end])
        .into_iter()
        .filter(|w| {
            !w.is_empty()
                && w.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
        .collect()
}

/// 對照表的每一列，每列 8 格。
pub fn mapping_rows(doc: &str) -> Vec<Vec<String>> {
    let t = table(
        &section(doc, MAPPING),
        "| foreman 內部 | place | state | you.kind | other | 擋 AI | 現在拿得出嗎 | 情境 |",
    );
    for row in &t.rows {
        assert_eq!(row.len(), 8, "對照表這一列不是 8 格：{row:?}");
    }
    t.rows
}

/// 一格對不對得上：`*` 什麼都對；`—` 要是沒有或 null；其他要等於那個字。
pub fn cell_matches(cell: &str, value: Option<&Value>) -> bool {
    match cell {
        "*" => true,
        "—" => value.is_none_or(Value::is_null),
        _ => value.and_then(Value::as_str) == Some(cell),
    }
}

/// 「擋 AI」那格：是、否、null 對 `you.blocks_ai`；`*`、`—` 同 `cell_matches`。
pub fn blocks_matches(cell: &str, value: Option<&Value>) -> bool {
    match cell {
        "是" => value == Some(&Value::Bool(true)),
        "否" => value == Some(&Value::Bool(false)),
        "null" => value == Some(&Value::Null),
        "*" | "—" => cell_matches(cell, value),
        other => panic!("對照表「擋 AI」那格不認得：{other}"),
    }
}

/// 對照表這一列的結果五格（place、state、you.kind、other、擋 AI）跟這件工作對不對得上。
pub fn row_matches(row: &[String], job: &Value) -> bool {
    let you = job.get("you").filter(|y| y.is_object());
    let in_you = |key: &str| you.and_then(|y| y.get(key));
    cell_matches(&row[1], job.get("place"))
        && cell_matches(&row[2], job.get("state"))
        && cell_matches(&row[3], in_you("kind"))
        && cell_matches(&row[4], in_you("other"))
        && blocks_matches(&row[5], in_you("blocks_ai"))
}
