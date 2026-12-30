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
//! - 讀回時先看凍結的格式號、再比指紋：之後的新格式可能換指紋的算法，舊程式遇到它該說
//!   「不認得這一版」，不是「被動過」。
//! - 讀回時，裡面那份表用現在這一版程式的查表規則重查一次，不信「當初查過」：程式只認查表那一段
//!   做出來的表。代價：同一個格式號的規則改嚴之後，已凍結的舊表會讀不回來（回 `BadTable`）。
//!   步驟表出了新格式號時，舊號碼留在 `table::FORMATS` 裡，凍結的舊格式表照樣讀得回來；
//!   程式不認得的號碼（例如新版程式寫過資料後退回舊版）也回 `BadTable`。
//! - `files` 裡多了表沒用到的檔不擋，讀回時直接不帶：凍結不會寫出這種內容，指紋又對，
//!   只可能是別的程式寫的，沒用到的檔也不會被拿去用。
//! - JSON 裡同一個鍵寫兩次不擋（後寫的蓋掉先寫的）：凍結不會寫出這種內容，指紋又對，
//!   只可能是別的程式寫的；讀回的表照樣要過現在的查表。
//! - 指紋不是簽章：能同時改內容與指紋的人，改完照樣對得上。它防的是壞掉與不小心改到，不防有心人。
//! - 檔案內容原樣收：不動換行、不去掉結尾空白；空檔收成空字串；不設大小上限。

use crate::table::{self, FileError, Problem, ProblemCode, ReadFile, Table};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::{self, Write};
use toml::Value as Raw;

/// 凍結自己的格式號，管 `body` 那一行 JSON 的寫法；跟步驟表的 `format`（管表有哪些欄位）是兩回事。
/// 不認得的號碼一律拒絕，不試著當成最接近的版本讀。
pub const SNAPSHOT_FORMAT: i64 = 1;

/// 凍結出來的一份：`body` 是內容，`fingerprint` 是 `body` 的 SHA-256（64 個小寫十六進位字）。
/// 兩樣分開存：讀回時各當一個參數傳回來。
/// JSON 長相是指令通道格式的一部分（`foreman` 的 `inbox/wire.rs`），改了那邊的格式號要加一。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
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

/// 讀不回來的五種原因，照 `thaw` 判斷的先後排。JSON 長相是指令通道格式的一部分（同 `Snapshot`）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ThawError {
    /// 內容讀到一半就沒了：存到一半、後面被截掉；極少數是中間壞掉、剛好壞成讀不完的樣子。
    Truncated,
    /// 凍結的格式號不是這支程式讀得懂的。
    UnknownFormat { found: i64 },
    /// 對內容重算的指紋跟當初存的不一樣：存下來之後壞了或被動過。
    FingerprintMismatch { stored: String, actual: String },
    /// 指紋對、格式號也對，內容卻不是凍結會寫出來的樣子；只有不是這支程式寫的才會這樣。
    Malformed { detail: String },
    /// 裡面那份表過不了現在的查表（表的格式號是不認得的版本、或程式改版後規則變嚴）。
    BadTable(Vec<Problem>),
}

impl fmt::Display for ThawError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThawError::Truncated => write!(f, "凍結的內容不完整（被截斷或壞掉）"),
            ThawError::UnknownFormat { found } => write!(
                f,
                "凍結的格式號是 {found}，這支程式只讀得懂 {SNAPSHOT_FORMAT}"
            ),
            ThawError::FingerprintMismatch { stored, actual } => write!(
                f,
                "凍結的內容跟指紋對不上（存下來之後壞了或被動過）：存的是 {stored}，現在算出來是 {actual}"
            ),
            ThawError::Malformed { detail } => {
                write!(f, "凍結的內容不是這支程式寫的樣子：{detail}")
            }
            ThawError::BadTable(problems) => {
                write!(f, "凍結的那份表過不了現在的查表，{} 處：", problems.len())?;
                for problem in problems {
                    write!(f, "\n- {problem}")?;
                }
                Ok(())
            }
        }
    }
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
/// 新的表另外要過 `table::check_new` 與 `table::check_marks`（讀回已經開的工作的 `thaw` 不查它們）。
pub fn freeze(text: &str, read: ReadFile) -> Result<(Snapshot, Frozen), Vec<Problem>> {
    let root = table::read_root(text)?;
    let (table, files) = table::check(&root, read)?;
    let mut newer = table::check_new(&table);
    newer.extend(table::check_marks(&table, &files));
    if !newer.is_empty() {
        return Err(newer);
    }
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

/// 讀回一份凍結的內容。`stored` 是當初存的指紋，`body` 是當初存的位元組。
/// 吃位元組不吃文字：截斷切在一個中文字中間時，才不會先卡在「不是合法文字」。
/// 判斷照下面的順序，先中哪一種就回哪一種（順序的理由見檔頭）。
pub fn thaw(stored: &str, body: &[u8]) -> Result<Frozen, ThawError> {
    let malformed = |detail: &str| ThawError::Malformed {
        detail: detail.to_string(),
    };
    // 1. 讀到一半就沒了 → 截斷。拿掉它，截斷的內容會被當成「對不上」。
    let parsed = serde_json::from_slice::<Json>(body);
    if parsed.as_ref().is_err_and(serde_json::Error::is_eof) {
        return Err(ThawError::Truncated);
    }
    // 2. 凍結的格式號是整數、但不是這一版 → 不認得的格式，先於比指紋。
    let format = parsed
        .as_ref()
        .ok()
        .and_then(|j| j.get("snapshot"))
        .and_then(Json::as_i64);
    if let Some(found) = format.filter(|n| *n != SNAPSHOT_FORMAT) {
        return Err(ThawError::UnknownFormat { found });
    }
    // 3. 「內容被動過讀得出來」靠這一段；拿掉它 tests/snapshot.rs「對不上」那支會紅。
    let actual = fingerprint(body);
    if actual != stored {
        return Err(ThawError::FingerprintMismatch {
            stored: stored.to_string(),
            actual,
        });
    }
    // 4. 其餘不是凍結會寫出來的樣子 → 內容不對。
    let top = parsed.map_err(|e| malformed(&format!("不是 JSON：{e}")))?;
    let Json::Object(top) = top else {
        return Err(malformed("最外層不是一組「欄位: 值」"));
    };
    let three = ["files", "snapshot", "table"];
    if top.len() != three.len() || !top.keys().all(|k| three.contains(&k.as_str())) {
        return Err(malformed("最外層要剛好是 files、snapshot、table 三個欄位"));
    }
    // 第 2 步只擋「是整數但不是這一版」；不是整數（字串、小數、超出範圍的大數）在這裡擋。
    // 寫成「不等於這一版」而不只是「沒有值」：之後改了第 2 步，別的號碼也不會漏到後面。
    if format != Some(SNAPSHOT_FORMAT) {
        return Err(malformed(&format!(
            "snapshot 不是凍結會寫出來的格式號（要是整數 {SNAPSHOT_FORMAT}）"
        )));
    }
    let Some(Json::Object(raw_files)) = top.get("files") else {
        return Err(malformed("files 不是一組「路徑: 內容」"));
    };
    let mut files = BTreeMap::new();
    for (path, content) in raw_files {
        let content = content
            .as_str()
            .ok_or_else(|| malformed(&format!("files 裡 {path} 的內容不是文字")))?;
        files.insert(path.clone(), content.to_string());
    }
    let Some(raw_table) = top.get("table") else {
        return Err(malformed("少了 table"));
    };
    let Raw::Table(root) = from_json(raw_table).map_err(|d| malformed(&d))? else {
        return Err(malformed("table 不是一組「欄位: 值」"));
    };
    // 5. 用現在的查表重查一次；檔由 files 回答。
    let read = |rel: &str| files.get(rel).cloned().ok_or(FileError::Missing);
    let (table, used) = table::check(&root, &read).map_err(ThawError::BadTable)?;
    // 6. 都過。只帶表用到的檔。
    Ok(Frozen { table, files: used })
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

/// `to_json` 的反方向。凍結只會寫出字串、整數、布林、清單、表；遇到空值或不是整數的數字回錯誤。
fn from_json(v: &Json) -> Result<Raw, String> {
    Ok(match v {
        Json::String(s) => Raw::String(s.clone()),
        Json::Bool(b) => Raw::Boolean(*b),
        Json::Number(n) => Raw::Integer(
            n.as_i64()
                .ok_or_else(|| format!("table 裡的 {n} 不是整數"))?,
        ),
        Json::Array(items) => Raw::Array(items.iter().map(from_json).collect::<Result<_, _>>()?),
        Json::Object(map) => {
            let mut t = toml::Table::new();
            for (key, value) in map {
                t.insert(key.clone(), from_json(value)?);
            }
            Raw::Table(t)
        }
        Json::Null => return Err("table 裡有空值（null）".to_string()),
    })
}
