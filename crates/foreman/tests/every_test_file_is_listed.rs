//! 守「每個測試檔都編得到」：`tests/` 底下的每個 `.rs`，在 `tests/all/main.rs` 或 `crates/foreman/Cargo.toml` 的 `[[test]]`
//! 恰好登記一次；`tests/<資料夾>/main.rs` 那種放法只准 `all`。沒登記的檔不會編、不會跑，也不會有任何別的東西變紅，所以在這裡擋。
//!
//! 邊界：只比名字，不管檔裡有沒有測試；跑的時候拆出來的組數另由 `scripts/test-parallel.sh` 對一次
//! （這支自己忘了登記時，由它抓到）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::path::Path;

/// `main.rs` 裡登記的檔名。`#[path]` 那行寫的檔要跟下一行的 `mod` 同名：寫錯會編到別的檔，也算錯。
fn listed_in_main(main: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut lines = main.lines();
    while let Some(line) = lines.next() {
        let Some(file) = line
            .strip_prefix("#[path = \"../")
            .and_then(|l| l.strip_suffix(".rs\"]"))
        else {
            if line.starts_with("mod ") {
                return Err(format!("all/main.rs 的「{line}」前面少了 #[path] 那行"));
            }
            continue;
        };
        let next = lines.next().unwrap_or("");
        if next != format!("mod {file};") {
            return Err(format!(
                "all/main.rs 的 {file}.rs 下一行該是「mod {file};」，現在是「{next}」"
            ));
        }
        out.push(file.to_string());
    }
    Ok(out)
}

/// `Cargo.toml` 裡自己一支的檔名（`all` 不算）。
fn listed_in_cargo(manifest: &str) -> Vec<String> {
    let manifest: toml::Table = manifest.parse().unwrap();
    assert_eq!(
        manifest["package"].get("autotests"),
        Some(&toml::Value::Boolean(false)),
        "Cargo.toml 的 autotests 要是 false，不然每個檔又各編一支"
    );
    manifest["test"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["path"].as_str().unwrap())
        .filter(|p| *p != "tests/all/main.rs")
        .map(|p| {
            p.strip_prefix("tests/")
                .and_then(|p| p.strip_suffix(".rs"))
                .unwrap_or_else(|| panic!("[[test]] 的 path 寫法不認得：{p}"))
                .to_string()
        })
        .collect()
}

/// 對不上的地方，一條一句、都寫出檔名；空的就是對得上。
fn mismatches(files: &BTreeSet<String>, main: &[String], cargo: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for f in files {
        let times = main.iter().chain(cargo).filter(|n| *n == f).count();
        if times == 0 {
            out.push(format!(
                "{f}.rs 沒登記，不會編也不會跑：在 tests/all/main.rs 照字母順序加「#[path = \"../{f}.rs\"]」「mod {f};」兩行"
            ));
        } else if times > 1 {
            out.push(format!(
                "{f}.rs 登記了 {times} 次：all/main.rs 與 Cargo.toml 只留一處"
            ));
        }
    }
    let gone: BTreeSet<&String> = main
        .iter()
        .chain(cargo)
        .filter(|n| !files.contains(*n))
        .collect();
    out.extend(
        gone.iter()
            .map(|n| format!("登記了 {n}.rs，但 tests/ 底下沒有這個檔")),
    );
    out
}

/// `dir` 底下一層有 `main.rs` 的資料夾名。
fn dirs_with_main(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.path().join("main.rs").is_file())
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    out.sort();
    out
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn every_test_file_is_listed_exactly_once() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files: BTreeSet<String> = std::fs::read_dir(root.join("tests"))
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".rs").map(str::to_string)
        })
        .collect();
    assert!(files.contains("every_test_file_is_listed"), "{files:?}");
    let own_dirs = dirs_with_main(&root.join("tests"));
    assert_eq!(
        own_dirs,
        ["all"],
        "tests/<資料夾>/main.rs 這種放法現在不會自動編：改成 tests/<名字>.rs 再登記"
    );
    let main =
        listed_in_main(&std::fs::read_to_string(root.join("tests/all/main.rs")).unwrap()).unwrap();
    let cargo = listed_in_cargo(&std::fs::read_to_string(root.join("Cargo.toml")).unwrap());
    let bad = mismatches(&files, &main, &cargo);
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

#[test]
fn one_missing_one_extra_and_one_twice_are_each_named() {
    let files: BTreeSet<String> = names(&["a", "b", "own"]).into_iter().collect();
    assert_eq!(
        mismatches(&files, &names(&["a", "b"]), &names(&["own"])),
        Vec::<String>::new()
    );
    let missing = mismatches(&files, &names(&["a"]), &names(&["own"]));
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert!(missing[0].starts_with("b.rs 沒登記"), "{missing:?}");
    let extra = mismatches(&files, &names(&["a", "b", "c"]), &names(&["own"]));
    assert_eq!(extra.len(), 1, "{extra:?}");
    assert!(extra[0].contains("c.rs"), "{extra:?}");
    let twice = mismatches(&files, &names(&["a", "b", "own"]), &names(&["own"]));
    assert_eq!(twice.len(), 1, "{twice:?}");
    assert!(twice[0].starts_with("own.rs 登記了 2 次"), "{twice:?}");
}

/// 登記的兩行寫得不成對時講得出是哪個檔，不會默默少算一個。
#[test]
fn a_mod_line_that_does_not_match_its_path_is_named() {
    let ok = "#[path = \"../a.rs\"]\nmod a;\n#[path = \"../b.rs\"]\nmod b;\n";
    assert_eq!(listed_in_main(ok), Ok(names(&["a", "b"])));
    let wrong = listed_in_main("#[path = \"../a.rs\"]\nmod b;\n").unwrap_err();
    assert!(wrong.contains("a.rs"), "{wrong}");
    let bare = listed_in_main("mod a;\n").unwrap_err();
    assert!(bare.contains("mod a;"), "{bare}");
}
