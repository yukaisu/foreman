// 建置前先查零件清單：Cargo.toml 裡有不在 deps-allowlist.toml 上的套件就讓建置失敗。
// 檢查本身在 build_support/deps_check.rs，測試（tests/deps_allowlist.rs）引的是同一份。

include!("build_support/deps_check.rs");

fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=deps-allowlist.toml");
    println!("cargo:rerun-if-changed=build_support/deps_check.rs");
    let root = std::env::var("CARGO_MANIFEST_DIR").expect("cargo 會設 CARGO_MANIFEST_DIR");
    let read = |name: &str| {
        std::fs::read_to_string(format!("{root}/{name}"))
            .unwrap_or_else(|e| panic!("讀不到 {name}：{e}"))
    };
    if let Err(errs) = check(&read("Cargo.toml"), &read("deps-allowlist.toml")) {
        panic!("\n零件清單檢查沒過：\n{}\n", errs.join("\n"));
    }
}
