//! 守「`src/` 裡不寫測試」：控制程式行數（scripts/control-lines.sh）算的是整個 `src/`，
//! 測試混進去數字就不準。測試一律放 `tests/`。
//!
//! 邊界：只看字面（`#[test]`，或同一行有 `#[cfg(` 與 `test`），讀的是磁碟上真的 `src/`。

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

#[test]
fn src_has_no_inline_tests() {
    let mut files = Vec::new();
    rust_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(!files.is_empty(), "src/ 底下一個 .rs 都沒掃到");
    let mut hits = Vec::new();
    for file in &files {
        for (n, line) in std::fs::read_to_string(file).unwrap().lines().enumerate() {
            if line.contains("#[test]") || (line.contains("#[cfg(") && line.contains("test")) {
                hits.push(format!("{}:{}: {}", file.display(), n + 1, line.trim()));
            }
        }
    }
    println!("掃了 src/ 底下 {} 個檔", files.len());
    assert!(
        hits.is_empty(),
        "src/ 裡有測試，搬到 tests/：\n{}",
        hits.join("\n")
    );
}
