//! 守「foreman-core 只看輸入算答案，不碰資料庫與非同步的零件」：它的相依只准出自下面那份短名單。
//! 光靠零件清單擋不住——之後資料庫套件也會在清單上，在 core 的 Cargo.toml 加一行照樣編得過。
//!
//! 邊界：讀的是磁碟上真的 `crates/foreman-core/Cargo.toml`，只看 `[dependencies]` 的名字。
//! 保護不到：core 的程式有沒有直接用標準函式庫讀檔、讀時鐘、起程序。
#![allow(clippy::unwrap_used, clippy::expect_used)]

/// core 准用的套件。要加一個，先確認它不碰檔案、網路、時鐘、資料庫、程序，再補進來並寫用途。
const ALLOWED: [&str; 1] = [
    "toml", // 把步驟表的文字讀成樹
];

#[test]
fn core_depends_only_on_the_short_list() {
    let path = format!("{}/../foreman-core/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
    let manifest: toml::Table = std::fs::read_to_string(path).unwrap().parse().unwrap();
    let deps = manifest["dependencies"].as_table().unwrap();
    assert!(
        !deps.is_empty(),
        "core 的 [dependencies] 是空的，這支等於沒查到東西"
    );
    let extra: Vec<&String> = deps
        .keys()
        .filter(|name| !ALLOWED.contains(&name.as_str()))
        .collect();
    println!(
        "core 的相依：查了 {} 個，名單外 {} 個",
        deps.len(),
        extra.len()
    );
    assert!(
        extra.is_empty(),
        "foreman-core 用了短名單以外的套件：{extra:?}"
    );
}
