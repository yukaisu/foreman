//! 亂來一輪從頭跑到尾：`node web/tests/redteam-run/walk.mjs`，用這次編出來的執行檔。放在 Rust 這邊是因為要用剛編好的那支。
//! 真的部分、假的部分、保護不到什麼寫在那支開頭。不帶 `--browser`：GitHub 的機器沒有 playwright，頁面與截圖在本機跑。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::process::Command;

#[test]
fn a_made_up_list_runs_and_everything_is_put_back() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("node")
        .arg("web/tests/redteam-run/walk.mjs")
        .args(["--foreman", env!("CARGO_BIN_EXE_foreman")])
        .current_dir(root)
        .output()
        .expect("要裝 node 才跑得了這支");
    let (said, wrong) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert!(
        out.status.success() && said.contains("四段全部過"),
        "{said}\n{wrong}"
    );
}
