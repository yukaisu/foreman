//! 守「不在零件清單上的套件建不起來」這條規則的檢查本身。
//!
//! 邊界：被測的 `check` 與 `MANIFESTS` 是用 include! 引進來的，跟 build.rs 跑的是同一份；
//! 前兩支讀的是 repo 真的 Cargo.toml 與 deps-allowlist.toml，其餘的輸入是寫在這裡的假內容。
//! 保護不到：build.rs 有沒有真的呼叫 `check` 並讓建置失敗——那要實際加一個套件跑
//! `cargo build` 才看得出來（做法寫在引進這條規則的 PR 裡）；build.rs 印的
//! `rerun-if-changed` 對不對（少了的話，改了 Cargo.toml 要到下次別的原因重建才會查）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

include!("../build_support/deps_check.rs");

const ALLOW: &str = r#"
[[dep]]
name = "serde"
why = "讀設定"
"#;

fn root() -> String {
    format!("{}/../..", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn real_manifests_pass_and_check_something() {
    let read = |name: &str| std::fs::read_to_string(format!("{}/{name}", root())).unwrap();
    let texts = MANIFESTS.map(read);
    let manifests: Vec<(&str, &str)> = MANIFESTS
        .into_iter()
        .zip(texts.iter().map(String::as_str))
        .collect();
    let seen = check(&manifests, &read("deps-allowlist.toml")).expect("真的 Cargo.toml 應該全過");
    println!("零件清單：查了 {seen} 筆外部套件，都在清單上");
    assert!(seen > 0, "一筆都沒查到，檢查等於沒跑");
}

#[test]
fn every_workspace_member_is_checked() {
    let text = std::fs::read_to_string(format!("{}/Cargo.toml", root())).unwrap();
    let manifest: toml::Table = text.parse().unwrap();
    let members = manifest["workspace"]["members"].as_array().unwrap();
    let mut expected = vec!["Cargo.toml".to_string()];
    expected.extend(
        members
            .iter()
            .map(|m| format!("{}/Cargo.toml", m.as_str().unwrap())),
    );
    assert_eq!(members.len(), 2, "members 數量變了，這支的期望要跟著看");
    assert_eq!(MANIFESTS.to_vec(), expected);
}

#[test]
fn unlisted_packages_are_reported_with_the_line_to_add() {
    // 每一列：Cargo.toml 內容、應該被點名的真名。每列都另有一筆 serde，免得清單那筆變成「沒人用」。
    let cases = [
        ("[dependencies]\nleft-pad = \"1\"\n", "left-pad"),
        ("[dev-dependencies]\nleft-pad = \"1\"\n", "left-pad"),
        ("[build-dependencies]\nleft-pad = \"1\"\n", "left-pad"),
        // 改名寫法：比的是 package 寫的真名，不是等號左邊的別名。
        (
            "[dependencies]\nfoo = { package = \"left-pad\", version = \"1\" }\n",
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
        // 根目錄共用的那張表也要查。
        ("[workspace.dependencies]\nleft-pad = \"1\"\n", "left-pad"),
    ];
    for (cargo, real) in cases {
        let other = ("b/Cargo.toml", "[dependencies]\nserde = \"1\"\n");
        let errs = check(&[("a/Cargo.toml", cargo), other], ALLOW).expect_err(cargo);
        assert_eq!(errs.len(), 1, "{cargo}：{errs:?}");
        assert!(
            errs[0].contains(&format!("name = \"{real}\"")),
            "{}",
            errs[0]
        );
        assert!(errs[0].contains("a/Cargo.toml"), "{}", errs[0]);
    }
}

#[test]
fn listed_packages_pass_whichever_way_they_are_written() {
    // 每一列：Cargo.toml 內容、應該算進幾筆外部套件。
    let cases = [
        (
            "[dependencies]\nmy_serde = { package = \"serde\", version = \"1\" }\n",
            1,
        ),
        // 自己 workspace 裡的 crate（下面 CORE 那份有被查）、引根目錄那筆的寫法：
        // 都不算外部套件，不用登記。
        (
            "[dependencies]\nserde = \"1\"\nforeman-core = { path = \"../foreman-core\" }\n",
            1,
        ),
        (
            "[workspace.dependencies]\nserde = \"1\"\n[dependencies]\nserde.workspace = true\nunlisted = { workspace = true }\n",
            1,
        ),
    ];
    const CORE: (&str, &str) = ("core/Cargo.toml", "[package]\nname = \"foreman-core\"\n");
    for (cargo, seen) in cases {
        let got = check(&[("Cargo.toml", cargo), CORE], ALLOW);
        assert_eq!(got, Ok(seen), "{cargo}");
    }
}

#[test]
fn path_dependency_on_a_crate_nobody_checks_is_rejected() {
    // vendor/x 的 Cargo.toml 不在要查的清單裡：它用了清單外的套件也沒人會發現，所以引它就算沒過。
    // 兩種寫法：直接引、改名引（比的是 package 寫的真名）。
    let cases = [
        "[dependencies]\nserde = \"1\"\nx = { path = \"../../vendor/x\" }\n",
        "[dependencies]\nserde = \"1\"\nforeman-core = { package = \"x\", path = \"../../vendor/x\" }\n",
    ];
    const CORE: (&str, &str) = ("core/Cargo.toml", "[package]\nname = \"foreman-core\"\n");
    for cargo in cases {
        let errs = check(&[("a/Cargo.toml", cargo), CORE], ALLOW).expect_err(cargo);
        assert_eq!(errs.len(), 1, "{cargo}：{errs:?}");
        assert!(
            errs[0].contains("「x」") && errs[0].contains("MANIFESTS"),
            "{}",
            errs[0]
        );
    }
}

#[test]
fn allowlist_entry_without_reason_is_rejected() {
    let allow = "[[dep]]\nname = \"serde\"\nwhy = \" \"\n";
    let errs = check(&[("Cargo.toml", "[dependencies]\n")], allow).expect_err("沒寫理由");
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].contains("why"), "{}", errs[0]);
}

#[test]
fn allowlist_entry_nobody_uses_is_rejected() {
    let cargo = "[dependencies]\n";
    let errs = check(&[("Cargo.toml", cargo)], ALLOW).expect_err("登記了沒人用");
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].contains("「serde」"), "{}", errs[0]);
}
