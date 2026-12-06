// 建置前先查零件清單：任何一份 Cargo.toml 裡有不在 deps-allowlist.toml 上的套件就讓建置失敗。
// 檢查本身在 build_support/deps_check.rs，測試（tests/deps_allowlist.rs）引的是同一份。

include!("build_support/deps_check.rs");

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR")
        .unwrap_or_else(|e| panic!("cargo 應該會設 CARGO_MANIFEST_DIR：{e}"));
    let root = format!("{dir}/../..");
    let read = |name: &str| {
        println!("cargo:rerun-if-changed={root}/{name}");
        std::fs::read_to_string(format!("{root}/{name}"))
            .unwrap_or_else(|e| panic!("讀不到 {name}：{e}"))
    };
    println!("cargo:rerun-if-changed=build_support/deps_check.rs");
    let texts = MANIFESTS.map(read);
    let manifests: Vec<(&str, &str)> = MANIFESTS
        .into_iter()
        .zip(texts.iter().map(String::as_str))
        .collect();
    if let Err(errs) = check(&manifests, &read("deps-allowlist.toml")) {
        panic!("\n零件清單檢查沒過：\n{}\n", errs.join("\n"));
    }
}
