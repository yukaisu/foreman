//! 守 `scripts/control-lines.sh`：只數各 crate `src/` 底下的 .rs，數不到就失敗、不印假的數字。
//!
//! 邊界：真的跑 repo 裡那支腳本，但放在這支測試自己建的暫存 git repo 裡跑，裡面的 .rs 是假檔。
//! 需要機器上有 bash 與 git（CI 的執行機與開發機都有）。
//! 保護不到：真 repo 印出來的數字對不對（那是 CI 最後一步印的）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// 建一個暫存 git repo，放進腳本與 `files`（路徑, 內容），全部 `git add` 後跑腳本。
fn run_in_scratch_repo(test: &str, files: &[(&str, &str)]) -> (Option<i32>, String) {
    let dir: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/control-lines.sh");
    std::fs::copy(script, dir.join("scripts/control-lines.sh")).unwrap();
    for (path, content) in files {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        std::fs::write(dir.join(path), content).unwrap();
    }
    for args in [&["init", "-q"][..], &["add", "-A"][..]] {
        let git = Command::new("git")
            .args(args)
            .current_dir(&dir)
            .env_remove("GIT_DIR")
            .status();
        assert!(git.unwrap().success(), "git {args:?} 沒成功");
    }
    let out = Command::new("bash")
        .arg("scripts/control-lines.sh")
        .current_dir(&dir)
        .env_remove("GIT_DIR")
        .output()
        .unwrap();
    (out.status.code(), String::from_utf8(out.stdout).unwrap())
}

#[test]
fn counts_only_rs_files_under_each_crates_src() {
    let files = [
        ("crates/a/src/lib.rs", "1\n2\n"),
        ("crates/a/src/deep/er/mod.rs", "3\n"),
        ("crates/b/src/main.rs", "4\n5\n6\n"),
        // 下面這些都不該算：測試資料夾裡的 src/、不是 .rs、不在 crates/ 底下。
        ("crates/a/tests/src/t.rs", "x\nx\nx\nx\nx\nx\nx\n"),
        ("crates/a/src/notes.md", "x\nx\n"),
        ("src/old.rs", "x\nx\nx\nx\n"),
    ];
    let (code, out) = run_in_scratch_repo("lines-count", &files);
    assert_eq!((code, out.trim()), (Some(0), "控制程式行數：6"));
}

#[test]
fn finding_nothing_fails_instead_of_printing_zero() {
    let files = [("crates/a/tests/src/t.rs", "x\n"), ("README.md", "x\n")];
    let (code, out) = run_in_scratch_repo("lines-none", &files);
    assert_eq!((code, out.as_str()), (Some(1), ""), "數不到時不該印數字");
}
