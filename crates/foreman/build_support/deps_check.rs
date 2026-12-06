// 零件清單檢查。build.rs 和 tests/deps_allowlist.rs 都用 include! 引這一份，
// 兩邊跑的是同一段程式，不會各寫各的。
//
// 每份 Cargo.toml 查 [dependencies]、[dev-dependencies]、[build-dependencies]、
// [target.*] 底下同名的三種表，以及根目錄的 [workspace.dependencies]。
// 有 package = "真名" 的比真名，不比別名。兩種寫法不算外部套件、跳過：
// `path = …`（自己 workspace 裡的 crate）、`workspace = true`（真名與版本在根目錄那筆，已經查過）。

// 要查的每一份 Cargo.toml，路徑從 repo 根目錄算。加新的 crate 時這裡要補一行；
// tests/deps_allowlist.rs 會拿根目錄 Cargo.toml 的 members 對這份清單，漏了就紅。
pub const MANIFESTS: [&str; 3] = [
    "Cargo.toml",
    "crates/foreman-core/Cargo.toml",
    "crates/foreman/Cargo.toml",
];

/// `manifests` 是每份 Cargo.toml 的（給人看的路徑, 內容）。回傳查了幾筆外部套件。
/// 三種情況算沒過：用了沒登記的、登記了沒寫 why、登記了但沒有任何一份 Cargo.toml 在用。
pub fn check(manifests: &[(&str, &str)], allowlist: &str) -> Result<usize, Vec<String>> {
    const KINDS: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];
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
            allowed.insert(name.to_string());
        }
    }

    let mut used = std::collections::BTreeSet::new();
    let mut seen = 0;
    for (path, text) in manifests {
        let manifest: toml::Table = text
            .parse()
            .map_err(|e| vec![format!("{path} 讀不懂：{e}")])?;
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
        let shared = manifest.get("workspace").and_then(|w| w.get("dependencies"));
        tables.extend(shared.and_then(|v| v.as_table()));

        for (alias, spec) in tables.into_iter().flatten() {
            let local = spec.get("path").is_some()
                || spec.get("workspace").and_then(|v| v.as_bool()) == Some(true);
            if local {
                continue;
            }
            let real = spec
                .get("package")
                .and_then(|v| v.as_str())
                .unwrap_or(alias);
            seen += 1;
            used.insert(real.to_string());
            if !allowed.contains(real) {
                errs.push(format!(
                    "{path} 用的套件「{real}」不在零件清單上。要用它，先在 deps-allowlist.toml 補這幾行：\n\
                     [[dep]]\nname = \"{real}\"\nwhy = \"寫理由\""
                ));
            }
        }
    }
    for name in allowed.difference(&used) {
        errs.push(format!(
            "零件清單上的「{name}」沒有任何一份 Cargo.toml 在用：把 deps-allowlist.toml 那一項刪掉"
        ));
    }
    if errs.is_empty() { Ok(seen) } else { Err(errs) }
}
