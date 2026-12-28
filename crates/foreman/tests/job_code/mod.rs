//! 控制程式開著時指令印的是給人看的編號（`工作 C1`），沒開時印內部的數字（`工作 1`）。
//! 測試要拿數字去查資料檔、或比「開著關著印的一樣」時，用這裡換回內部的數字。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use foreman::store::codes;
use foreman::store::read::Reader;
use std::path::Path;

/// `job new` 印的那句（「開好了：工作 C1「…」」）開的是哪一件。
pub fn opened(said: &str, db: &Path) -> i64 {
    let (_, rest) = (said.split_once("工作 ")).unwrap_or_else(|| panic!("沒印出編號：{said}"));
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric());
    let label = &rest[..end.unwrap_or(rest.len())];
    match codes::parse(label) {
        Some(code) => (Reader::open(db).unwrap().job_of_code(code).unwrap())
            .unwrap_or_else(|| panic!("資料檔沒有 {label}：{said}")),
        None => (label.parse()).unwrap_or_else(|_| panic!("沒印出編號：{said}")),
    }
}

/// 印出來的字裡，每個編號換回內部的數字；只換資料檔真的有的，其他字母接數字的不動。
pub fn with_ids(text: &str, db: &Path) -> String {
    let reader = Reader::open(db).unwrap();
    let (mut out, mut rest) = (String::new(), text);
    while !rest.is_empty() {
        let word = |c: char| c.is_ascii_alphanumeric();
        // 一次拿一段：整段英文數字，或整段其他字。
        let kind = rest.starts_with(word);
        let end = rest.find(|c| word(c) != kind).unwrap_or(rest.len());
        let (part, after) = rest.split_at(end);
        let id = codes::parse(part).and_then(|c| reader.job_of_code(c).unwrap());
        out.push_str(&id.map_or_else(|| part.to_string(), |id| id.to_string()));
        rest = after;
    }
    out
}
