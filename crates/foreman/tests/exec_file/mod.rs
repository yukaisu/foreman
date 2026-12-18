//! 測試寫「等一下要執行的檔」一律經這裡：交給子程序寫或複製，這支測試程式自己從不開著它的寫入端。
//!
//! 為什麼：一支測試程式裡同時跑好幾個小測試（好幾條執行緒）。Linux 開新程式先把整支程式複製一份（開著的檔一起複製），
//! 再換成要跑的程式，換掉時複製來的檔才關。這邊寫腳本的那一刻別條執行緒剛好開新程式，複製品手上就有腳本的寫入端；
//! 這邊寫完、關檔、去執行，系統說還有人開著它在寫（Text file busy），腳本根本沒跑到。交給子程序寫，
//! 寫入端只在那支子程序裡，這邊沒有可以被複製的。
//!
//! `tests/exec_file_only.rs` 擋別處自己設可執行權限或複製檔。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// 寫一支能執行的檔（權限 755），內容是 `text`。
pub fn write(path: &Path, text: &str) {
    let mut child = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success(), "寫不了 {}", path.display());
}

/// 把 `from` 複製到 `to`（權限跟著原檔，能執行的照樣能執行）。
pub fn copy(from: &Path, to: &Path) {
    let ok = Command::new("cp")
        .arg("--")
        .arg(from)
        .arg(to)
        .status()
        .unwrap();
    assert!(
        ok.success(),
        "複製不了 {} 到 {}",
        from.display(),
        to.display()
    );
}
