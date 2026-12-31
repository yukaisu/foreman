//! 開完資料夾之後，家目錄的全域略過檔（`$XDG_CONFIG_HOME/git/ignore`）才加了一條：取回不受影響，那個檔照樣帶走。
//! 開資料夾時已經把當時的略過檔抄進控制程式那份的 `.git/info/exclude`，之後本機的 git 指令不再讀家目錄
//! （`workspace/git.rs` 的 `LOCAL_CONFIG` 設 `core.excludesFile`、`core.attributesFile` 為 `/dev/null`）；拿掉那兩行這支會紅。
//!
//! 邊界：自己一個測試檔、一個測試：要改整支行程的環境變數 `XDG_CONFIG_HOME`，不能跟別的測試同一個行程。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

mod workspace_common;

use workspace_common::{assert_passed, site};

#[test]
fn a_global_ignore_added_after_opening_does_not_change_what_is_collected() {
    let s = site("home");
    s.opened(1);
    let config = s.dir.join("xdg");
    std::fs::create_dir_all(config.join("git")).unwrap();
    std::fs::write(config.join("git/ignore"), "late.txt\n").unwrap();
    // SAFETY: 這個測試檔只有這一個測試，設的時候行程裡沒有別的執行緒在讀環境變數。
    unsafe { std::env::set_var("XDG_CONFIG_HOME", &config) };
    let ai = s.ai(1);
    std::fs::write(ai.join("late.txt"), "後來才被家目錄略過\n").unwrap();
    std::fs::write(ai.join("keep.txt"), "照樣帶走\n").unwrap();
    assert_passed(s.act(1, 3, "collect-changes"));
    let got = s.branch_files(1);
    assert!(got.contains_key("keep.txt"), "{got:?}");
    assert!(
        got.contains_key("late.txt"),
        "家目錄後來加的略過檔不該影響取回：{got:?}"
    );
}
