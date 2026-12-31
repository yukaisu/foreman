//! 守「foreman-core 只看輸入算答案」：它的原始碼用到標準函式庫時，只准出自下面那份短名單。
//! 讀檔、讀時鐘、起程序、連網路，或每次執行順序都不一樣的集合（`HashMap`、`HashSet`），一出現就紅。
//!
//! 邊界：第一支讀的是磁碟上真的 `crates/foreman-core/src/` 每個 `.rs`；第二支的輸入是寫在這裡的假內容。
//! 照字面找 `std::`，不遮字串與註解（刻意的）：註解裡寫到名單外的路徑也會紅，換個說法就好，
//! 這樣不用再抄一份「哪裡是字串、哪裡是註解」的程式。
//! 保護不到：不經過 `std::` 這幾個字就碰到外界的寫法（例如 `core::`、`alloc::` 開頭的路徑、
//! 外部套件自己去讀檔）；外部套件由 `crates/foreman/tests/core_deps.rs` 的短名單管。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use std::path::PathBuf;

/// core 准用的標準函式庫路徑開頭。要加一個，先確認它不碰檔案、網路、時鐘、程序、亂數，
/// 走訪順序也每次一樣，再補進來並寫用途。
const ALLOWED: [&str; 3] = [
    "collections::BTreeMap", // 照名字排好的對照表：走訪順序固定，同樣的輸入同樣的結果
    "collections::BTreeSet", // 照順序排好的集合，理由同上
    "fmt",                   // 把問題與狀態寫成文字
];

const FIX: &str = "改法二選一：把碰外界的部分搬到 crates/foreman，內容當參數傳進來；\
或確認那個模組不碰外界、走訪順序固定後，補進這支測試的 ALLOWED 並寫用途";

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// 一個檔裡名單外的用法，每筆是（行號, 那一行, 為什麼）。
fn outside_the_list(text: &str) -> (usize, Vec<(usize, String, String)>) {
    let mut seen = 0;
    let mut bad = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let mut flag = |why: String| bad.push((n + 1, line.trim().to_string(), why));
        // 單獨一個 `std` 後面接 `as` 或 `;`（`use std as s;`、`pub use std;`、`extern crate std as s;`、
        // `use ::std as s;`）：換了名字之後 `s::fs::…` 就掃不到了。
        for (at, _) in line.match_indices("std") {
            let before = line[..at].chars().next_back();
            let rest = &line[at + "std".len()..];
            if before.is_some_and(is_ident) || rest.starts_with(is_ident) || rest.starts_with("::")
            {
                continue;
            }
            let rest = rest.trim_start();
            if rest.starts_with(';')
                || rest
                    .strip_prefix("as")
                    .is_some_and(|r| r.is_empty() || r.starts_with(char::is_whitespace))
            {
                flag("把 std 整個引進來或換名字，之後的用法這支查不到".to_string());
            }
        }
        for (at, _) in line.match_indices("std::") {
            // 前一個字是名字的一部分（例如 `mystd::`）就不是標準函式庫。
            if line[..at].chars().next_back().is_some_and(is_ident) {
                continue;
            }
            seen += 1;
            let rest = &line[at + "std::".len()..];
            if rest.starts_with('{') || rest.starts_with("collections::{") {
                flag("一次引好幾個，這支判不了；一行引一個".to_string());
                continue;
            }
            let ok = ALLOWED.iter().any(|a| {
                rest.strip_prefix(a)
                    .is_some_and(|after| !after.starts_with(is_ident))
            });
            if !ok {
                let path: String = rest
                    .chars()
                    .take_while(|c| is_ident(*c) || *c == ':')
                    .collect();
                flag(format!("std::{path} 不在名單上"));
            }
        }
    }
    (seen, bad)
}

#[test]
fn core_source_uses_only_the_short_list_of_std() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files: Vec<PathBuf> = Vec::new();
    let mut todo = vec![dir];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                files.push(p);
            }
        }
    }
    files.sort();
    let (mut total, mut report) = (0, Vec::new());
    for f in &files {
        let (seen, bad) = outside_the_list(&std::fs::read_to_string(f).unwrap());
        total += seen;
        for (n, line, why) in bad {
            report.push(format!("{}:{n}：{why}\n    {line}", f.display()));
        }
    }
    println!("掃了 {} 個檔、{total} 處 std::", files.len());
    assert!(!files.is_empty(), "src/ 一個 .rs 都沒掃到，這支等於沒查");
    assert!(
        report.is_empty(),
        "foreman-core 用了名單外的標準函式庫：\n{}\n{FIX}",
        report.join("\n")
    );
}

#[test]
fn each_way_of_reaching_outside_is_named() {
    // 每一列：一行假原始碼、會不會被點名。
    let cases = [
        ("use std::fs;", true),
        ("let t = std::time::Instant::now();", true),
        ("std::process::Command::new(\"x\");", true),
        ("use std::net::TcpStream;", true),
        ("use std::collections::HashMap;", true),
        ("use std::collections::HashSet;", true),
        ("use std::{fmt, fs};", true),
        ("use std::collections::{BTreeMap, HashMap};", true),
        ("use std as s;", true),
        ("use std;", true),
        ("pub use std as s;", true),
        ("pub(crate) use std as s;", true),
        ("extern crate std as s;", true),
        ("use ::std as s;", true),
        ("use std as\ts;", true),
        ("use std as", true),
        ("use ::std::fs;", true),
        ("// 這裡不用 std::env", true),
        ("use std::collections::BTreeMapX;", true),
        ("use std::fmtx;", true),
        ("use std::collections::BTreeMap;", false),
        ("use std::collections::BTreeSet;", false),
        ("use std::fmt;", false),
        ("impl std::fmt::Display for X {}", false),
        ("let x = mystd::fs::read();", false),
        ("let stdout = 1; // std 的說明", false),
    ];
    for (line, named) in cases {
        let (_, bad) = outside_the_list(line);
        assert_eq!(!bad.is_empty(), named, "{line} → {bad:?}");
    }
}
