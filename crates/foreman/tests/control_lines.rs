//! 守 `scripts/control-lines.sh`：只數各 crate `src/` 底下的 .rs，數不到就失敗、不印假的數字；
//! 網頁後端的兩個位置另外數、不算進控制程式；網頁後端超過上限結束碼 1；`--detail` 各塊加起來等於控制程式的總數。
//!
//! 邊界：真的跑 repo 裡那支腳本，但放在這支測試自己建的暫存 git repo 裡跑，裡面的 .rs 是假檔。
//! 需要機器上有 bash 與 git（CI 的執行機與開發機都有）。
//! 保護不到：真 repo 印出來的數字對不對（那是 CI 最後一步印的）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// 建一個暫存 git repo，放進腳本與 `files`（路徑, 內容），全部 `git add` 後帶 `args` 跑腳本。
fn run_in_scratch_repo(test: &str, files: &[(&str, &str)], args: &[&str]) -> (Option<i32>, String) {
    let dir: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/control-lines.sh");
    std::fs::copy(script, dir.join("scripts/control-lines.sh")).unwrap();
    for (path, content) in files {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        std::fs::write(dir.join(path), content).unwrap();
    }
    // 從 git 的 hook 裡跑測試時，環境會帶著外面那個 repo 的位置；清掉，這裡的 git 只認暫存 repo。
    let here = |program: &str| {
        let mut cmd = Command::new(program);
        cmd.current_dir(&dir);
        for var in ["GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE"] {
            cmd.env_remove(var);
        }
        cmd
    };
    for args in [&["init", "-q"][..], &["add", "-A"][..]] {
        let git = here("git").args(args).status();
        assert!(git.unwrap().success(), "git {args:?} 沒成功");
    }
    let out = here("bash")
        .arg("scripts/control-lines.sh")
        .args(args)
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
    let (code, out) = run_in_scratch_repo("lines-count", &files, &[]);
    assert_eq!(
        (code, out.trim()),
        (
            Some(0),
            "控制程式行數：6\n網頁後端行數：0（還沒有網頁後端）"
        )
    );
}

#[test]
fn finding_nothing_fails_instead_of_printing_zero() {
    let files = [("crates/a/tests/src/t.rs", "x\n"), ("README.md", "x\n")];
    let (code, out) = run_in_scratch_repo("lines-none", &files, &[]);
    assert_eq!((code, out.as_str()), (Some(1), ""), "數不到時不該印數字");
}

/// 兩個位置的網頁後端都另外數：`crates/foreman-web/src/` 底下全部、`crates/foreman/src/web/` 底下全部
/// 加 `crates/foreman/src/web.rs`；名字只是像的（`webby.rs`、別的 crate 的 `web/`）照算控制程式。
#[test]
fn web_backend_is_counted_apart_in_both_places() {
    let files = [
        ("crates/foreman/src/main.rs", "1\n2\n"),
        ("crates/foreman/src/webby.rs", "3\n"),
        ("crates/other/src/web/x.rs", "4\n"),
        ("crates/foreman-web/src/lib.rs", "w\nw\nw\n"),
        ("crates/foreman/src/web/mod.rs", "w\n"),
        ("crates/foreman/src/web.rs", "w\n"),
    ];
    let (code, out) = run_in_scratch_repo("lines-web", &files, &[]);
    assert_eq!(
        (code, out.trim()),
        (Some(0), "控制程式行數：4\n網頁後端行數：5（上限 6000）")
    );
}

/// 只有網頁後端、沒有控制程式：照樣算數不到、失敗。
#[test]
fn only_web_backend_still_fails() {
    let files = [("crates/foreman-web/src/lib.rs", "w\n")];
    let (code, out) = run_in_scratch_repo("lines-only-web", &files, &[]);
    assert_eq!(
        (code, out.as_str()),
        (Some(1), ""),
        "數不到控制程式時不該印數字"
    );
}

/// `--detail`：每個 crate 的 `src/` 第一層每個檔或資料夾一塊，由大到小，網頁後端不列；
/// 「各塊合計」等於第一行（測試找那一行的開頭，不靠它是第幾行）。
#[test]
fn detail_blocks_add_up_to_the_total() {
    let files = [
        ("crates/a/src/lib.rs", "1\n"),
        ("crates/a/src/deep/er/mod.rs", "2\n3\n"),
        ("crates/a/src/deep/x.rs", "4\n"),
        ("crates/b/src/main.rs", "5\n6\n7\n8\n"),
        ("crates/foreman/src/web/mod.rs", "w\nw\n"),
    ];
    let (code, out) = run_in_scratch_repo("lines-detail", &files, &["--detail"]);
    assert_eq!(code, Some(0), "{out}");
    let blocks: Vec<&str> = out.lines().filter(|l| l.starts_with("  ")).collect();
    assert_eq!(
        blocks,
        [
            "  crates/b/src/main.rs：4",
            "  crates/a/src/deep/：3",
            "  crates/a/src/lib.rs：1",
        ]
    );
    let number = |head: &str| -> u32 {
        let line = out.lines().find(|l| l.starts_with(head)).unwrap();
        line[head.len()..].parse().unwrap()
    };
    assert_eq!(number("各塊合計："), number("控制程式行數："));
    assert_eq!(number("控制程式行數："), 8);
}

/// 不認得的參數、多帶參數：結束碼 2、不印數字。
#[test]
fn unknown_argument_is_refused() {
    let files = [("crates/a/src/lib.rs", "1\n")];
    let (code, out) = run_in_scratch_repo("lines-bad-arg", &files, &["--nope"]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    let (code, out) = run_in_scratch_repo("lines-extra-arg", &files, &["--detail", "--nope"]);
    assert_eq!(
        (code, out.as_str()),
        (Some(2), ""),
        "多出來的參數不能被靜默忽略"
    );
}

/// 網頁後端超過腳本裡的上限：照樣印數字，錯誤輸出寫要做什麼，結束碼 1（CI 那步紅）。剛好等於上限不算超過。
#[test]
fn web_backend_over_the_limit_exits_1() {
    let script = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/control-lines.sh"),
    )
    .unwrap();
    let limit: usize = script
        .lines()
        .find_map(|l| l.strip_prefix("WEB_LIMIT="))
        .expect("腳本裡要有 WEB_LIMIT=")
        .parse()
        .unwrap();
    let at = "x\n".repeat(limit);
    let over = "x\n".repeat(limit + 1);
    let control = ("crates/a/src/lib.rs", "1\n");
    let (code, out) = run_in_scratch_repo(
        "lines-web-at",
        &[control, ("crates/foreman/src/web.rs", &at)],
        &[],
    );
    assert_eq!(code, Some(0), "{out}");
    let (code, out) = run_in_scratch_repo(
        "lines-web-over",
        &[control, ("crates/foreman/src/web.rs", &over)],
        &[],
    );
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains(&format!("網頁後端行數：{}（上限 {limit}）", limit + 1)),
        "{out}"
    );
}
