//! 守兩條跟 `src/` 有關的規矩，兩個 crate 都掃：
//! 1. `src/` 裡不寫測試：控制程式行數（scripts/control-lines.sh）算的是各 crate 的 `src/`，
//!    測試混進去數字就不準。測試一律放各 crate 的 `tests/`。
//! 2. `src/` 裡不准放開 unwrap／expect 的禁令（那行 allow 只有測試檔能寫）。
//!
//! 邊界：只看字面（一行一行看，認的寫法列在 `offence_recognises_what_it_guards`），
//! 讀的是磁碟上真的 `crates/*/src/`。
//! 保護不到：`src/` 裡真的寫了 unwrap 會不會紅——那由 clippy 那一步擋（根目錄 Cargo.toml 的 lints）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// 這一行在 `src/` 裡不該出現的理由；沒問題就回 `None`。
fn offence(line: &str) -> Option<&'static str> {
    // 測試：一行屬性（#[…] 或 #![…]）裡有 test 這個字——`#[test]`、`#[tokio::test]`、
    // `#[cfg(test)]`、`#[cfg(all(unix, test))]` 都算；`not(test)` 是「不是測試時才編」，不算。
    let attr = line.trim_start().starts_with("#[") || line.trim_start().starts_with("#![");
    let mut words = line.split(|c: char| !(c.is_alphanumeric() || c == '_'));
    if attr && words.any(|w| w == "test") && !line.contains("not(test)") {
        Some("測試要搬到 tests/")
    // 這兩個 lint 的名字在 src/ 裡沒有別的理由出現；allow、expect、拆成多行的寫法都會帶到它。
    } else if line.contains("unwrap_used") || line.contains("expect_used") {
        Some("src/ 裡不准放開 unwrap／expect")
    } else {
        None
    }
}

#[test]
fn offence_recognises_what_it_guards() {
    // 手寫的假內容：每列是一行程式、該不該被抓。
    let cases = [
        ("    #[test]", true),
        ("#[cfg(test)]", true),
        ("#![cfg(test)]", true),
        ("#[cfg(all(test, unix))]", true),
        ("#[cfg_attr(test, derive(Debug))]", true),
        ("#[tokio::test]", true),
        ("#[cfg(all(unix, test))]", true),
        ("#[cfg(any(feature = \"x\", test))]", true),
        ("#[cfg(not(test))]", false),
        // 整個字是 test 才算；testing 這種只是字裡面有 test 的不算。
        ("#[cfg(testing)]", false),
        ("#[cfg(feature = \"testing\")]", false),
        ("const TAG: &str = \"[latest]\";", false),
        ("// see [contest]", false),
        ("let cfg = run(testing);", false),
        ("let test = run();", false),
        ("#![expect(clippy::unwrap_used)]", true),
        ("    clippy::unwrap_used,", true),
        ("#![allow(clippy::unwrap_used, clippy::expect_used)]", true),
        ("#[allow(clippy::expect_used)]", true),
        ("#[cfg(unix)]", false),
        ("let x = value.unwrap_or(0);", false),
    ];
    for (line, bad) in cases {
        assert_eq!(offence(line).is_some(), bad, "{line}");
    }
}

#[test]
fn src_has_no_inline_tests() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut hits = Vec::new();
    for name in ["foreman", "foreman-core"] {
        let mut files = Vec::new();
        rust_files(&crates.join(name).join("src"), &mut files);
        assert!(!files.is_empty(), "{name}/src/ 底下一個 .rs 都沒掃到");
        println!("掃了 {name}/src/ 底下 {} 個檔", files.len());
        for file in &files {
            for (n, line) in std::fs::read_to_string(file).unwrap().lines().enumerate() {
                if let Some(why) = offence(line) {
                    hits.push(format!(
                        "{}:{}: {why}：{}",
                        file.display(),
                        n + 1,
                        line.trim()
                    ));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "src/ 裡有不該有的寫法：\n{}",
        hits.join("\n")
    );
}
