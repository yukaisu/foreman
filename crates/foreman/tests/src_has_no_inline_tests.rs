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

/// 把一行裡「字串裡的字」與「`not(…)` 括號裡的字」換成空白，其餘照抄。
/// 字串裡的是說明文字；`not(…)` 裡的是「不是這種情況才編」。
/// `not(…)` 裡再包 `not(…)` 時，到最外層那個括號關起來為止整段拿掉（雙重否定不認）。
/// 字串認兩種：一般的 `"…"`（看跳脫）與 `r"…"`、`r#"…"#` 這種（不看跳脫，結尾要配上開頭那幾個 `#`）。
/// 刻意不處理的：字元 `'"'` 會被當成字串開頭；名字以 not 結尾的括號（`cannot(…)`）會被當成 `not(…)`。
/// 前一種排版工具不會讓它後面同一行再接別的屬性，後一種編不過，都到不了 `src/`。
fn outside_strings_and_not(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let (mut in_str, mut escaped) = (false, false);
    // 現在這個字串是 `r#"…"#` 這種時，記開頭有幾個 `#`；一般字串是 `None`。
    let mut raw = None;
    // `not_at`：最外層那個 `not(` 是在第幾層括號開的；`None` 是不在 `not(…)` 裡。
    let (mut depth, mut not_at) = (0usize, None);
    for (i, &c) in chars.iter().enumerate() {
        let hidden_before = in_str || not_at.is_some();
        if let (true, Some(n)) = (in_str, raw) {
            let closes = |tail: &[char]| tail.iter().all(|h| *h == '#');
            in_str = c != '"' || !chars.get(i + 1..i + 1 + n).is_some_and(closes);
        } else if in_str {
            in_str = c != '"' || escaped;
            escaped = c == '\\' && !escaped;
        } else if c == '"' {
            in_str = true;
            let before = out.trim_end_matches('#');
            raw = before.ends_with('r').then_some(out.len() - before.len());
        } else if c == '(' {
            if not_at.is_none() && out.trim_end().ends_with("not") {
                not_at = Some(depth);
            }
            depth += 1;
        } else if c == ')' {
            depth = depth.saturating_sub(1);
            if not_at == Some(depth) {
                not_at = None;
            }
        }
        let hidden = hidden_before || in_str || not_at.is_some();
        out.push(if hidden { ' ' } else { c });
    }
    out
}

/// 這一行在 `src/` 裡不該出現的理由；沒問題就回 `None`。
fn offence(line: &str) -> Option<&'static str> {
    // 測試：一行屬性（#[…] 或 #![…]）裡有 test 這個字——`#[test]`、`#[tokio::test]`、
    // `#[cfg(test)]`、`#[cfg(all(unix, test))]` 都算；字串裡的與 `not(…)` 裡的不算。
    let attr = line.trim_start().starts_with("#[") || line.trim_start().starts_with("#![");
    let counted = outside_strings_and_not(line);
    let mut words = counted.split(|c: char| !(c.is_alphanumeric() || c == '_'));
    if attr && words.any(|w| w == "test") {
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
        // 字串裡的 test 只是說明文字；not(…) 括號裡的是「不是測試時才編」。兩種都不算。
        ("#[doc = \"runs the test suite\"]", false),
        (
            "#[expect(dead_code, reason = \"only the \\\"test\\\" harness calls it\")]",
            false,
        ),
        // 套件自己取名叫 test 的 feature 也在字串裡，一樣不算（刻意的：認它就得認所有字串）。
        ("#[cfg(feature = \"test\")]", false),
        // r"…"、r#"…"# 這種字串裡的引號與反斜線都只是字，結尾要配上開頭那幾個 #。
        ("#[doc = r#\"the \"test\" suite\"#]", false),
        ("#[doc = r##\"say \"#test\"# here\"##]", false),
        ("#[cfg(all(feature = r#\"x\"#, test))]", true),
        ("#[cfg(not(any(test, miri)))]", false),
        ("#[cfg_attr(not(test), allow(dead_code))]", false),
        ("#[cfg(all(not(test), unix))]", false),
        // not(…) 裡面又有 not(…)：到最外層那個括號關起來為止都不算。
        ("#[cfg(not(any(not(unix), test)))]", false),
        // not(…) 外面另有 test 的照算。
        ("#[cfg(any(test, not(test)))]", true),
        ("#[cfg(any(not(unix), test))]", true),
        ("#[cfg(all(feature = \"x\", test))]", true),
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
