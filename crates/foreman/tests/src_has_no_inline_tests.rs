//! 守三條跟 `src/` 有關的規矩，兩個 crate 都掃：
//! 1. `src/` 裡不寫測試：控制程式行數（scripts/control-lines.sh）算的是各 crate 的 `src/`，
//!    測試混進去數字就不準。測試一律放各 crate 的 `tests/`。
//! 2. `src/` 裡不准放開 unwrap／expect 的禁令（那行 allow 只有測試檔能寫）。
//! 3. `src/` 裡超過 100 行的函式要逐個放行：掛在那個函式上的 `#[expect(clippy::too_many_lines, reason = "…")]`，
//!    原因不能空。不准整個檔、整個 `impl` 一起放，也不准用 `allow`（它在函式改短之後不會提醒人拿掉）。
//!
//! 邊界：只看字面（前兩條一行一行看，認的寫法列在 `offence_recognises_what_it_guards`；第三條從那個字往前找屬性的開頭，
//! 排版工具把它拆成好幾行也認得，寫法列在 `long_function_excuse_recognises_what_it_guards`），
//! 讀的是磁碟上真的 `crates/*/src/`。
//! 保護不到：`src/` 裡真的寫了 unwrap、函式真的太長會不會紅——那由 clippy 那一步擋（根目錄 Cargo.toml 的 lints）；
//! 原因寫得對不對題，由審程式的人看。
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

const LONG: &str = "too_many_lines";

/// `at` 是 `text` 裡一個 `too_many_lines` 的位置：這個放行哪裡不合規矩；沒問題就回 `None`。
fn bad_excuse(text: &str, at: usize) -> Option<&'static str> {
    let Some(start) = text[..at].rfind('#') else {
        return Some("不是寫在屬性裡");
    };
    if text[start..].starts_with("#![") {
        return Some("不准整個檔放行");
    }
    if !text[start..].starts_with("#[expect(") {
        return Some("要用 #[expect(…)]");
    }
    // 屬性裡接在後面的只有逗號、空白與 `reason = "…"`；認不出來就當成沒寫原因。
    let after = text[at + LONG.len()..].trim_start_matches([',', ' ', '\n']);
    let Some(reason) = after.strip_prefix("reason = \"") else {
        return Some("沒寫原因");
    };
    let mut escaped = false;
    let end = reason.find(|c| {
        let closes = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        closes
    });
    let Some((said, rest)) = end.map(|e| reason.split_at(e)) else {
        return Some("原因沒寫完");
    };
    if said.trim().is_empty() {
        return Some("原因是空的");
    }
    // 掛在什麼上面：到下一個 `{` 為止要有 `fn`。掛在 `impl`、`mod` 上等於裡面的函式全部放行。
    let head = rest.split('{').next().unwrap_or_default();
    let on_fn = (head.lines())
        .filter(|l| !l.trim_start().starts_with("//"))
        .any(|l| l.split([' ', '(']).any(|w| w == "fn"));
    (!on_fn).then_some("要掛在那一個函式上")
}

#[test]
fn long_function_excuse_recognises_what_it_guards() {
    // 手寫的假內容：每列是一段程式、該不該被抓。
    let cases = [
        (
            "#[expect(clippy::too_many_lines, reason = \"一格一段\")]\nfn a() {",
            false,
        ),
        // 排版工具把長的拆成好幾行；後面再接別的屬性、公開的函式也一樣。
        (
            "#[expect(\n    clippy::too_many_lines,\n    reason = \"一格一段\"\n)]\n#[must_use]\npub fn a() {",
            false,
        ),
        (
            "    #[expect(clippy::too_many_lines, reason = \"寫 \\\"x\\\" 的\")]\n    pub(crate) fn a(\n",
            false,
        ),
        ("#[expect(clippy::too_many_lines)]\nfn a() {", true),
        (
            "#[expect(clippy::too_many_lines, reason = \"\")]\nfn a() {",
            true,
        ),
        (
            "#[expect(\n    clippy::too_many_lines,\n    reason = \"  \"\n)]\nfn a() {",
            true,
        ),
        (
            "#[allow(clippy::too_many_lines, reason = \"一格一段\")]\nfn a() {",
            true,
        ),
        (
            "#![expect(clippy::too_many_lines, reason = \"一格一段\")]\nfn a() {",
            true,
        ),
        ("#![allow(clippy::too_many_lines)]\nfn a() {", true),
        // 掛在一整塊上面：裡面有幾個函式都一起放掉了。
        (
            "#[expect(clippy::too_many_lines, reason = \"一格一段\")]\nimpl A {\n    fn a() {",
            true,
        ),
        (
            "#[expect(clippy::too_many_lines, reason = \"一格一段\")]\nmod a {\n    fn a() {",
            true,
        ),
    ];
    for (text, bad) in cases {
        let at = text.find(LONG).unwrap();
        assert_eq!(bad_excuse(text, at).is_some(), bad, "{text}");
    }
}

/// 現在放行的長函式剛好幾個。新寫的不能自己掛個例外就過：要多放行一個，就得改這個數字。
/// 比「剛好」不比「最多」：改短一個、拿掉例外後不改小，就會空出一格讓下一個混過去。
const LONG_EXCUSED: usize = 75;

#[test]
fn long_functions_in_src_are_excused_one_by_one_with_a_reason() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let (mut seen, mut hits) = (0, Vec::new());
    for name in ["foreman", "foreman-core"] {
        let mut files = Vec::new();
        rust_files(&crates.join(name).join("src"), &mut files);
        for file in &files {
            let text = std::fs::read_to_string(file).unwrap();
            for (at, _) in text.match_indices(LONG) {
                seen += 1;
                if let Some(why) = bad_excuse(&text, at) {
                    let line = text[..at].lines().count();
                    hits.push(format!("{}:{line}: {why}", file.display()));
                }
            }
        }
    }
    println!("看了 {seen} 個放行");
    assert_eq!(
        seen, LONG_EXCUSED,
        "src/ 裡放行的長函式不是 {LONG_EXCUSED} 個。變多：先拆函式，真的不該拆才調高，並在 PR 寫為什麼；變少：把數字改小"
    );
    assert!(
        hits.is_empty(),
        "src/ 裡放行長函式的寫法不對：\n{}",
        hits.join("\n")
    );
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
