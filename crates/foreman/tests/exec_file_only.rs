//! 測試寫「等一下要執行的檔」一律經 `tests/exec_file/mod.rs`（交給子程序寫或複製）：這支測試程式自己開著寫入端時，
//! 別條執行緒剛好開新程式，新程式換掉之前會帶著那個檔，這邊緊接著去執行就「檔案忙碌」（Text file busy），偶爾才紅。
//!
//! 邊界：只看字面，掃 `crates/foreman/tests/` 底下所有 `.rs`（磁碟上真的檔），數每支檔含設權限、叫 `chmod`、
//! 複製檔的行（認哪幾種寫法見 `found`）。`exec_file/mod.rs` 不算；其他檔的處數要剛好等於 `ALLOWED`
//! 登記的（不是要執行的檔：資料夾權限、把檔改成不能執行、複製來用 bash 讀的腳本或資料檔），沒登記的檔出現就紅、
//! 處數不對也紅（多了是新的直接寫法，少了是清單過期）。
//! 保護不到：用 `OpenOptions` 帶權限開檔、`fs::write` 覆寫本來就能執行的檔、`tar` 解出來的檔；清單只核每支檔的總處數，
//! 把一行設資料夾權限換成設執行檔權限、處數不變也看不到。這幾種審查時看。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 不是寫要執行的檔、可以直接寫的：（檔、處數、理由）。多登記一列要同時改 `allowed_list_is_what_was_reviewed` 的總數。
const ALLOWED: &[(&str, usize, &str)] = &[
    (
        "backup_put_back.rs",
        4,
        "複製資料檔、歸屬記號與打包檔，都不執行",
    ),
    ("cli_board.rs", 1, "資料夾權限"),
    (
        "drop_tidy.rs",
        4,
        "資料夾權限：量不到的資料夾、放存好的檔寫不進去的資料夾，用完放回",
    ),
    (
        "cli_notify.rs",
        1,
        "放寬收訊網址檔的權限看會不會收緊，那個檔不執行",
    ),
    ("cli_project.rs", 1, "資料夾權限"),
    ("cli_run.rs", 3, "資料夾權限"),
    ("job_outputs.rs", 8, "資料夾權限、讀不了的資料檔"),
    (
        "job_search.rs",
        4,
        "資料夾權限：進不去的執行資料夾，看搜尋有沒有照實寫，看完放回",
    ),
    ("lessons.rs", 1, "資料夾權限"),
    ("service_unit.rs", 1, "資料夾權限"),
    ("workspace_cleanup.rs", 1, "資料夾權限"),
    ("workspace_git.rs", 3, "把檔改成不能執行、讀不到"),
    ("small_fix_flow.rs", 1, "讀不到的檔"),
    ("control_lines.rs", 1, "複製腳本，用 bash 讀"),
    ("test_parallel_script.rs", 2, "複製腳本，用 bash 或 node 讀"),
    ("power_loss.rs", 1, "複製資料檔"),
    ("web_press_http.rs", 1, "複製網頁檔"),
    ("guard_files.rs", 2, "資料夾權限"),
    ("store_private.rs", 1, "資料檔與資料夾權限"),
    ("backup.rs", 2, "資料夾權限"),
    ("backup_daily.rs", 1, "資料夾權限"),
    ("backup_work.rs", 1, "資料夾權限"),
    ("local_update.rs", 3, "資料夾權限"),
    ("guard_prints.rs", 1, "改權限看比不比得出來，那個檔不執行"),
    ("stage_script.rs", 1, "改權限看比不比得出來，那個檔不執行"),
    (
        "github_since_agreed.rs",
        1,
        "改權限看認不認得出來，那個檔不執行",
    ),
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// 每支檔（相對 `tests/` 的路徑）有幾行含要搜的寫法。
fn found() -> BTreeMap<String, usize> {
    // 拆兩段組，這支檔本身才不含要搜的字。
    let needles = [
        concat!("set_", "permissions("),
        concat!("set_", "mode("),
        concat!("Command::new(\"", "chmod\")"),
        concat!("fs::", "copy("),
    ];
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut files = Vec::new();
    rust_files(&tests, &mut files);
    let mut count = BTreeMap::new();
    for file in files {
        let rel = file
            .strip_prefix(&tests)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        if rel == "exec_file/mod.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        let n = text
            .lines()
            .filter(|l| needles.iter().any(|n| l.contains(n)))
            .count();
        if n > 0 {
            count.insert(rel, n);
        }
    }
    count
}

#[test]
fn only_exec_file_writes_files_to_run() {
    let found = found();
    let allowed: BTreeMap<String, usize> = ALLOWED
        .iter()
        .map(|(f, n, _)| ((*f).to_string(), *n))
        .collect();
    for (file, n) in &found {
        let want = allowed.get(file).copied().unwrap_or(0);
        assert!(
            *n <= want,
            "tests/{file} 有 {n} 行自己設權限或複製檔（登記 {want} 處）。要執行的檔改用 exec_file::write／exec_file::copy\
             （理由見 tests/exec_file/mod.rs）；真的不是要執行的檔，登記進 ALLOWED 並寫理由"
        );
    }
    for (file, want) in &allowed {
        let n = found.get(file).copied().unwrap_or(0);
        assert_eq!(
            n, *want,
            "tests/{file} 登記 {want} 處、掃到 {n} 處：清單過期（或掃的地方錯了），照實際改 ALLOWED"
        );
    }
}

/// 登記清單一共幾支檔、幾處：要多登記一列得改這兩個數字，審查時看得到。
#[test]
fn allowed_list_is_what_was_reviewed() {
    let total: usize = ALLOWED.iter().map(|(_, n, _)| n).sum();
    assert_eq!((ALLOWED.len(), total), (26, 51));
}
