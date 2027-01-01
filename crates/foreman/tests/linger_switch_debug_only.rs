//! 測試用的縮短開關 `FOREMAN_TEST_LINGER_MS` 只在開發建置裡：正式安裝的（release）認它的話，新版 Claude Code
//! 第 6 項會沒等滿 60 秒就被記成驗過。`FOREMAN_TEST_PROC`（取配對碼時換一個假的 `/proc`）也一樣：正式的認它的話，
//! AI 設一個環境變數就能騙過「是不是從 Claude Code 底下起的」。`FOREMAN_TEST_SYS`（換一個假的 `/sys`）、
//! `FOREMAN_TEST_AS`（指定這次下指令的當成誰）同理：正式的認它們的話，AI 設一個環境變數就成了你本人。
//! `FOREMAN_TEST_INSTALL`（開發版也准裝成服務，測試要真的裝）只有開發版要擋，正式版不該有。
//! `FOREMAN_TEST_GUARD`（假 AI 也先問控制程式）只給整關測試用，正式版不該有。
//! `FOREMAN_TEST_REAL_DB`（多指一份當成正式的資料檔）只會多擋；正式版沒有這道檢查，不該有。
//! `FOREMAN_TEST_NO_ASK`（結束的工作不在背景補問以後怎麼防）只給數件數的測試用：正式版認它的話，這一題就擋不住了。
//! 每個名字各守三件事：名字在兩個 crate 的 `src/` 裡只出現一次；往上兩行依序是 `#[cfg(debug_assertions)]` 與函式開頭；
//! 根目錄 `Cargo.toml` 沒有替 release 打開 `debug-assertions`。
//! 邊界：只看字面、掃磁碟上真的 `src/`。保護不到：用巨集拼出名字、在別處另讀同一個環境變數再傳進來——審查時看。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

const NAME: &str = "FOREMAN_TEST_LINGER_MS";
const NAMES: [&str; 8] = [
    NAME,
    "FOREMAN_TEST_PROC",
    "FOREMAN_TEST_SYS",
    "FOREMAN_TEST_AS",
    "FOREMAN_TEST_INSTALL",
    "FOREMAN_TEST_GUARD",
    "FOREMAN_TEST_REAL_DB",
    "FOREMAN_TEST_NO_ASK",
];

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// 回違規的地方。`files` 是（路徑, 內容）。
fn problems(files: &[(String, String)], cargo_toml: &str) -> Vec<String> {
    problems_of(NAME, files, cargo_toml)
}

fn problems_of(name: &str, files: &[(String, String)], cargo_toml: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut hits = Vec::new();
    for (path, text) in files {
        let lines: Vec<&str> = text.lines().collect();
        for (n, line) in lines.iter().enumerate() {
            if line.contains(name) {
                hits.push(format!("{path}:{}", n + 1));
                // 只認一種排法：名字的上一行是函式開頭、再上一行是 cfg(debug_assertions)。不往上找「最近的函式」：
                // 那樣碰到沒認得的開頭（`pub(crate) fn`、`const`）會算到更上面有保護的那個函式，看成有保護。
                // 要以 `{` 結尾：一行寫完的函式、註解裡的 fn 都不算開頭。
                let open = if n >= 1 { lines[n - 1].trim() } else { "" };
                let guarded = n >= 2
                    && open.contains("fn ")
                    && open.ends_with('{')
                    && !open.starts_with("//")
                    && lines[n - 2].trim() == "#[cfg(debug_assertions)]";
                if !guarded {
                    found.push(format!(
                        "{path}:{} 讀 {name} 的地方，往上兩行不是 #[cfg(debug_assertions)] 加函式開頭",
                        n + 1
                    ));
                }
            }
        }
    }
    if hits.len() != 1 {
        found.push(format!(
            "{name} 在 src/ 裡應該剛好出現一次，找到 {} 次：{}",
            hits.len(),
            hits.join("、")
        ));
    }
    if cargo_toml.contains("debug-assertions") {
        found.push("Cargo.toml 設了 debug-assertions，正式建置可能也認測試用的開關".to_string());
    }
    found
}

#[test]
fn the_scanner_catches_each_mistake() {
    let ok = "#[cfg(debug_assertions)]\nfn short() -> Option<u64> {\n    std::env::var(\"FOREMAN_TEST_LINGER_MS\").ok()?.parse().ok()\n}\n";
    let file = |t: &str| vec![("a.rs".to_string(), t.to_string())];
    assert!(problems(&file(ok), "").is_empty());
    assert_eq!(
        problems(&file(&ok.replace("#[cfg(debug_assertions)]\n", "")), "").len(),
        1
    );
    assert_eq!(problems(&file(&format!("{ok}{ok}")), "").len(), 1);
    // 上面有別的受保護函式，讀開關的那個沒保護：各種開頭都要抓到。
    for open in [
        "pub(crate) fn read() -> Option<String> {",
        "async fn read() {",
        "const SWITCH: &str =",
        "#[cfg(debug_assertions)]\nfn short() {}",
        "#[cfg(debug_assertions)]\n// fn read() {",
    ] {
        let t = format!(
            "#[cfg(debug_assertions)]\nfn other() {{\n}}\n{open}\n    \"FOREMAN_TEST_LINGER_MS\"\n"
        );
        assert_eq!(problems(&file(&t), "").len(), 1, "{open}");
    }
    assert_eq!(problems(&file(""), "").len(), 1);
    assert_eq!(
        problems(&file(ok), "[profile.release]\ndebug-assertions = true\n").len(),
        1
    );
}

#[test]
fn the_switches_are_only_in_debug_builds() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths = Vec::new();
    for krate in ["crates/foreman/src", "crates/foreman-core/src"] {
        rs_files(&root.join(krate), &mut paths);
    }
    let files: Vec<(String, String)> = paths
        .iter()
        .map(|p| {
            let rel = p
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            (rel, std::fs::read_to_string(p).unwrap())
        })
        .collect();
    println!("掃了 {} 個檔", files.len());
    assert!(
        files.len() > 10,
        "只掃到 {} 個檔，路徑可能錯了",
        files.len()
    );
    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let found: Vec<String> = NAMES
        .iter()
        .flat_map(|name| problems_of(name, &files, &cargo))
        .collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
}
