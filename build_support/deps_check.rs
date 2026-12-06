// 零件清單檢查。build.rs 和 tests/deps_allowlist.rs 都用 include! 引這一份，
// 兩邊跑的是同一段程式，不會各寫各的。
//
// 查 Cargo.toml 的 [dependencies]、[dev-dependencies]、[build-dependencies]，
// 以及 [target.*] 底下同名的三種表。有 package = "真名" 的比真名，不比別名。

/// 回傳查了幾個套件；有不在清單上的，每個回一段說明（含要補進清單的那幾行）。
pub fn check(cargo_toml: &str, allowlist: &str) -> Result<usize, Vec<String>> {
    const KINDS: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];
    let manifest: toml::Table = cargo_toml
        .parse()
        .map_err(|e| vec![format!("Cargo.toml 讀不懂：{e}")])?;
    let allow: toml::Table = allowlist
        .parse()
        .map_err(|e| vec![format!("deps-allowlist.toml 讀不懂：{e}")])?;

    let mut errs = Vec::new();
    let mut allowed = std::collections::BTreeSet::new();
    let entries = allow.get("dep").and_then(|v| v.as_array());
    for entry in entries.into_iter().flatten() {
        let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let why = entry.get("why").and_then(|v| v.as_str()).unwrap_or("");
        if name.is_empty() || why.trim().is_empty() {
            errs.push(format!(
                "deps-allowlist.toml 有一項沒寫 name 或 why（name = \"{name}\"）：兩個都要寫"
            ));
        } else {
            allowed.insert(name);
        }
    }

    let mut tables: Vec<&toml::Table> = Vec::new();
    let mut scopes = vec![&manifest];
    if let Some(targets) = manifest.get("target").and_then(|v| v.as_table()) {
        scopes.extend(targets.values().filter_map(|v| v.as_table()));
    }
    for scope in scopes {
        for kind in KINDS {
            tables.extend(scope.get(kind).and_then(|v| v.as_table()));
        }
    }

    let mut seen = 0;
    for (alias, spec) in tables.into_iter().flatten() {
        let real = spec
            .get("package")
            .and_then(|v| v.as_str())
            .unwrap_or(alias);
        seen += 1;
        if !allowed.contains(real) {
            errs.push(format!(
                "套件「{real}」不在零件清單上。要用它，先在 deps-allowlist.toml 補這幾行：\n\
                 [[dep]]\nname = \"{real}\"\nwhy = \"寫理由\""
            ));
        }
    }
    if errs.is_empty() { Ok(seen) } else { Err(errs) }
}
