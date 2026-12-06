//! 守「不在零件清單上的套件建不起來」這條規則的檢查本身。
//!
//! 邊界：被測的 `check` 是用 include! 引進來的，跟 build.rs 跑的是同一份；第一支讀的是
//! repo 真的 Cargo.toml 與 deps-allowlist.toml，其餘的輸入是寫在這裡的假內容。
//! 保護不到：build.rs 有沒有真的呼叫 `check` 並讓建置失敗——那要實際加一個套件跑
//! `cargo build` 才看得出來（做法寫在引進這條規則的 PR 裡）。

include!("../build_support/deps_check.rs");

const ALLOW: &str = r#"
[[dep]]
name = "serde"
why = "讀設定"
"#;

#[test]
fn real_manifest_passes_and_checks_something() {
    let root = env!("CARGO_MANIFEST_DIR");
    let cargo = std::fs::read_to_string(format!("{root}/Cargo.toml")).unwrap();
    let allow = std::fs::read_to_string(format!("{root}/deps-allowlist.toml")).unwrap();
    let seen = check(&cargo, &allow).expect("真的 Cargo.toml 應該全在清單上");
    println!("零件清單：查了 {seen} 個套件，都在清單上");
    assert!(seen > 0, "一個套件都沒查到，檢查等於沒跑");
}

#[test]
fn unlisted_packages_are_reported_with_the_line_to_add() {
    // 每一列：Cargo.toml 內容、應該被點名的真名。
    let cases = [
        (
            "[dependencies]\nserde = \"1\"\nleft-pad = \"1\"\n",
            "left-pad",
        ),
        ("[dev-dependencies]\nleft-pad = \"1\"\n", "left-pad"),
        ("[build-dependencies]\nleft-pad = \"1\"\n", "left-pad"),
        // 改名寫法：比的是 package 寫的真名，不是等號左邊的別名。
        (
            "[dependencies]\nserde = { package = \"left-pad\", version = \"1\" }\n",
            "left-pad",
        ),
        // 只在某平台用的寫法也要查。
        (
            "[target.'cfg(unix)'.dependencies]\nleft-pad = \"1\"\n",
            "left-pad",
        ),
        (
            "[target.x86_64-pc-windows-msvc.build-dependencies]\nleft-pad = \"1\"\n",
            "left-pad",
        ),
    ];
    for (cargo, real) in cases {
        let errs = check(cargo, ALLOW).expect_err(cargo);
        assert_eq!(errs.len(), 1, "{cargo}");
        assert!(
            errs[0].contains(&format!("name = \"{real}\"")),
            "{}",
            errs[0]
        );
    }
}

#[test]
fn alias_of_a_listed_package_passes() {
    let cargo = "[dependencies]\nmy_serde = { package = \"serde\", version = \"1\" }\n";
    assert_eq!(check(cargo, ALLOW), Ok(1));
}

#[test]
fn allowlist_entry_without_reason_is_rejected() {
    let allow = "[[dep]]\nname = \"serde\"\nwhy = \" \"\n";
    assert!(check("[dependencies]\nserde = \"1\"\n", allow).is_err());
}
