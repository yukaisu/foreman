//! 凍結：開一件工作時，把步驟表和它用到的提示詞、檢查腳本的內容收成一份，算出指紋；之後讀回來驗。
//!
//! 只看輸入算答案：檔案內容由呼叫的人讀好傳進來（`ReadFile`）。
//! 凍結出來的 `body` 是一行 JSON，最外層剛好三個欄位：
//! `files`（表裡寫的路徑 → 檔案內容）、`snapshot`（凍結自己的格式號）、`table`（表裡寫了的欄位原樣）。
//!
//! 刻意這樣，改之前先讀：
//! - 收進去的是表裡真的寫了的欄位原樣，不補預設值：程式哪天多一個帶預設值的欄位，舊表的指紋不會變。
//!   代價是意思一樣、寫法不同（多寫一個值本來就是預設的欄位）的兩份表，指紋不同。
//! - 指紋是 `body` 那串位元組的 SHA-256。讀回時拿存下來的位元組直接算，不讀進來重排一次再算，
//!   所以之後換 JSON 套件的版本，舊工作的指紋不會全部對不上。
//! - 指紋不是簽章：能同時改內容與指紋的人，改完照樣對得上。它防的是壞掉與不小心改到，不防有心人。
//! - 檔案內容原樣收：不動換行、不去掉結尾空白；空檔收成空字串；不設大小上限。

use crate::table::{self, Problem, ProblemCode, ReadFile, Table};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write;
use toml::Value as Raw;

/// 凍結自己的格式號，管 `body` 那一行 JSON 的寫法；跟步驟表的 `format`（管表有哪些欄位）是兩回事。
/// 不認得的號碼一律拒絕，不試著當成最接近的版本讀。
pub const SNAPSHOT_FORMAT: i64 = 1;

/// 凍結出來的一份：`body` 是內容，`fingerprint` 是 `body` 的 SHA-256（64 個小寫十六進位字）。
/// 兩樣分開存：讀回時各當一個參數傳回來。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub fingerprint: String,
    pub body: String,
}

/// 凍結當下、或讀回之後拿到的東西：查過的表，與表裡每個提示詞、腳本的內容（鍵是表裡寫的路徑原文）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frozen {
    pub table: Table,
    pub files: BTreeMap<String, String>,
}

/// 一串位元組的 SHA-256，寫成 64 個小寫十六進位字。
pub fn fingerprint(body: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(body) {
        // 寫進 String 不會失敗。
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// 凍結一份表。`read` 給表裡寫的路徑回檔案內容。
/// 失敗只有一種樣子：查表的那些問題（表不合格、檔拿不到），跟 `table::parse_with_files` 回的一樣。
pub fn freeze(text: &str, read: ReadFile) -> Result<(Snapshot, Frozen), Vec<Problem>> {
    let root = table::read_root(text)?;
    let (table, files) = table::check(&root, read)?;
    let mut top = toml::Table::new();
    let as_text =
        |(path, content): (&String, &String)| (path.clone(), Raw::String(content.clone()));
    top.insert(
        "files".to_string(),
        Raw::Table(files.iter().map(as_text).collect()),
    );
    top.insert("snapshot".to_string(), Raw::Integer(SNAPSHOT_FORMAT));
    top.insert("table".to_string(), Raw::Table(root));
    // 照理走不到：表合格之後裡面只有 to_json 收得下的值。真的走到了回一筆問題，不 panic。
    let cannot = |detail: String| {
        vec![Problem {
            code: ProblemCode::BadValue,
            step: None,
            field: String::new(),
            detail: format!("凍結不了：{detail}"),
        }]
    };
    let json = to_json(&Raw::Table(top)).map_err(cannot)?;
    let body = serde_json::to_string(&json).map_err(|e| cannot(e.to_string()))?;
    let snapshot = Snapshot {
        fingerprint: fingerprint(body.as_bytes()),
        body,
    };
    Ok((snapshot, Frozen { table, files }))
}

/// 表合格之後裡面只會有字串、整數、布林、清單、表五種；遇到別的（小數、日期）回錯誤，不 panic。
/// 那些值過不了查表，所以這條錯誤的路照理走不到，沒有測試。
fn to_json(v: &Raw) -> Result<Json, String> {
    Ok(match v {
        Raw::String(s) => Json::String(s.clone()),
        Raw::Integer(n) => Json::Number((*n).into()),
        Raw::Boolean(b) => Json::Bool(*b),
        Raw::Array(items) => Json::Array(items.iter().map(to_json).collect::<Result<_, _>>()?),
        Raw::Table(t) => {
            // 每一層的鍵自己先排序再放進去，不靠兩個套件的預設順序：別的套件打開 serde_json 或
            // toml 的 preserve_order 功能時，預設順序會變成「照寫的順序」，指紋就跟著變。
            // 現在的設定下兩個套件本來就照鍵排，拿掉這兩行測試不會紅；它防的是之後。
            let mut sorted: Vec<(&String, &Raw)> = t.iter().collect();
            sorted.sort_by_key(|(key, _)| *key);
            let mut map = serde_json::Map::new();
            for (key, value) in sorted {
                map.insert(key.clone(), to_json(value)?);
            }
            Json::Object(map)
        }
        other => return Err(format!("表裡有不該出現的值 {other}")),
    })
}
