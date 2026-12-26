// 建置前先查零件清單：任何一份 Cargo.toml 裡有不在 deps-allowlist.toml 上的套件就讓建置失敗。
// 檢查本身在 build_support/deps_check.rs，測試（tests/deps_allowlist.rs）引的是同一份。
//
// 另把 web/ 底下的網頁檔編進執行檔：產一份 `web_files.rs`（網址路徑、型別、內容）放 OUT_DIR，src/web/files.rs 引它。
// 正本就是 web/ 本身，每次建置現讀，不另存清單；不送的只有 SKIP_DIRS 三個資料夾與 security-headers.json。
// tables/ 底下的步驟表、提示詞與腳本同樣編進去（`table_files.rs`，src/shipped.rs 引它），一個都不跳過。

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
    web_files(std::path::Path::new(&root));
    table_files(std::path::Path::new(&root));
}

/// 不編進執行檔的資料夾：假資料、測試、格式說明都不是使用者打開的網頁。
const SKIP_DIRS: [&str; 3] = ["fixtures", "tests", "format"];

/// 副檔名 → 回給瀏覽器的型別。不在表裡的檔讓建置失敗：用錯的型別送，瀏覽器會直接不載（安全標頭不准它猜）。
fn mime(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        _ => return None,
    })
}

fn web_files(root: &std::path::Path) {
    let web = root
        .join("web")
        .canonicalize()
        .unwrap_or_else(|e| panic!("找不到 web/：{e}"));
    let mut files = Vec::new();
    walk(&web, &web, &SKIP_DIRS, &mut files);
    files.retain(|rel| rel != "security-headers.json");
    files.sort();
    let rows: String = files
        .iter()
        .map(|rel| {
            let ext = rel.rsplit_once('.').map_or("", |(_, e)| e);
            let kind = mime(ext).unwrap_or_else(|| {
                panic!("web/{rel} 的副檔名不在型別表裡：在 crates/foreman/build.rs 的 mime 加一列")
            });
            let full = web.join(rel);
            format!("    ({rel:?}, {kind:?}, include_bytes!({full:?})),\n")
        })
        .collect();
    let headers = web.join("security-headers.json");
    println!("cargo:rerun-if-changed={}", headers.display());
    let text = format!(
        "pub static FILES: &[(&str, &str, &[u8])] = &[\n{rows}];\npub static HEADERS: &str = include_str!({headers:?});\n"
    );
    let out = std::env::var("OUT_DIR").unwrap_or_else(|e| panic!("cargo 應該會設 OUT_DIR：{e}"));
    std::fs::write(format!("{out}/web_files.rs"), text)
        .unwrap_or_else(|e| panic!("寫不了 web_files.rs：{e}"));
}

/// `tables/` 底下每個檔的相對路徑與內容。步驟表裡寫的路徑就是相對這個資料夾，所以照路徑查得到。
fn table_files(root: &std::path::Path) {
    let tables = root
        .join("tables")
        .canonicalize()
        .unwrap_or_else(|e| panic!("找不到 tables/：{e}"));
    let mut files = Vec::new();
    walk(&tables, &tables, &[], &mut files);
    files.sort();
    let rows: String = files
        .iter()
        .map(|rel| format!("    ({rel:?}, include_str!({:?})),\n", tables.join(rel)))
        .collect();
    let out = std::env::var("OUT_DIR").unwrap_or_else(|e| panic!("cargo 應該會設 OUT_DIR：{e}"));
    let text = format!("pub static FILES: &[(&str, &str)] = &[\n{rows}];\n");
    std::fs::write(format!("{out}/table_files.rs"), text)
        .unwrap_or_else(|e| panic!("寫不了 table_files.rs：{e}"));
}

/// 收 `dir` 底下的檔（相對 `base` 的路徑），`skip` 裡的資料夾不進去；資料夾與每個檔都登記「變了就重跑」，多一個、少一個也會重編。
fn walk(base: &std::path::Path, dir: &std::path::Path, skip: &[&str], out: &mut Vec<String>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let entries =
        std::fs::read_dir(dir).unwrap_or_else(|e| panic!("讀不到 {}：{e}", dir.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("讀不到 {}：{e}", dir.display()))
            .path();
        let rel = path
            .strip_prefix(base)
            .ok()
            .and_then(|p| p.to_str())
            .unwrap_or_else(|| panic!("檔名不是 UTF-8：{}", path.display()))
            .to_string();
        if path.is_dir() {
            if !skip.contains(&rel.as_str()) {
                walk(base, &path, skip, out);
            }
        } else {
            println!("cargo:rerun-if-changed={}", path.display());
            out.push(rel);
        }
    }
}
