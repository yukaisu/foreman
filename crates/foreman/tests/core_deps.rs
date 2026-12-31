//! 守「foreman-core 只看輸入算答案，不碰資料庫與非同步的零件」：它的相依只准出自下面那份短名單。
//! 光靠零件清單擋不住——之後資料庫套件也會在清單上，在 core 的 Cargo.toml 加一行照樣編得過。
//!
//! 邊界：第一支讀的是磁碟上真的 `crates/foreman-core/Cargo.toml`，第二支的輸入是寫在這裡的假內容。
//! 查的是會編進 core 的兩種相依（一般的、建置腳本的），連 `[target.*]` 底下的；
//! 只有測試用的（`[dev-dependencies]`）不查，它不會進到程式裡。
//! 保護不到：core 的程式有沒有直接用標準函式庫讀檔、讀時鐘、起程序——那由
//! `crates/foreman-core/tests/no_outside_world.rs` 守。
#![allow(clippy::unwrap_used, clippy::expect_used)]

/// core 准用的套件。要加一個，先確認它不碰檔案、網路、時鐘、資料庫、程序，再補進來並寫用途。
const ALLOWED: [&str; 4] = [
    "serde",      // 替工作的狀態產生轉成 JSON 的程式；只在記憶體裡轉換
    "serde_json", // 凍結的內容寫成 JSON、讀回來；只在記憶體裡轉換
    "sha2",       // 算指紋（SHA-256）；只做計算
    "toml",       // 把步驟表的文字讀成樹
];

/// 這份 Cargo.toml 會編進程式的相依裡，不在短名單上的名字。回（查了幾個, 名單外的）。
fn outside_the_list(cargo_toml: &str) -> (usize, Vec<String>) {
    let manifest: toml::Table = cargo_toml.parse().unwrap();
    let mut scopes = vec![&manifest];
    if let Some(targets) = manifest.get("target").and_then(|v| v.as_table()) {
        scopes.extend(targets.values().filter_map(|v| v.as_table()));
    }
    let mut names: Vec<&String> = Vec::new();
    for scope in scopes {
        for kind in ["dependencies", "build-dependencies"] {
            names.extend(
                scope
                    .get(kind)
                    .and_then(|v| v.as_table())
                    .into_iter()
                    .flat_map(|t| t.keys()),
            );
        }
    }
    let extra = names.iter().filter(|n| !ALLOWED.contains(&n.as_str()));
    (names.len(), extra.map(ToString::to_string).collect())
}

#[test]
fn core_depends_only_on_the_short_list() {
    let path = format!("{}/../foreman-core/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
    let (seen, extra) = outside_the_list(&std::fs::read_to_string(path).unwrap());
    println!("core 的相依：查了 {seen} 個，名單外 {} 個", extra.len());
    assert!(seen > 0, "core 一個相依都沒查到，這支等於沒查到東西");
    assert!(
        extra.is_empty(),
        "foreman-core 用了短名單以外的套件：{extra:?}"
    );
}

#[test]
fn every_way_of_adding_a_dependency_is_seen() {
    // 每一列：core 的 Cargo.toml 內容、應該被點名的套件。
    let cases = [
        (
            "[dependencies]\ntoml = \"1\"\nrusqlite = \"1\"\n",
            vec!["rusqlite"],
        ),
        ("[build-dependencies]\nrusqlite = \"1\"\n", vec!["rusqlite"]),
        (
            "[target.'cfg(unix)'.dependencies]\nlibc = \"1\"\n",
            vec!["libc"],
        ),
        (
            "[target.x86_64-unknown-linux-gnu.build-dependencies]\nlibc = \"1\"\n",
            vec!["libc"],
        ),
        (
            "[dependencies]\ntoml = \"1\"\n[dev-dependencies]\nrusqlite = \"1\"\n",
            vec![],
        ),
    ];
    for (cargo, expected) in cases {
        assert_eq!(outside_the_list(cargo).1, expected, "{cargo}");
    }
}
