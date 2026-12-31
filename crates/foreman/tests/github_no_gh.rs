//! 這台機器找不到 `gh` 時，GitHub 那幾格馬上停下說要裝，只叫一次、不重試到時限（每次重打都一樣，等也沒用）。
//!
//! 邊界：這支測試程式自己的 `PATH` 換成只放 `git` 的資料夾（真的找不到 `gh`），所以單獨一個檔、只有一支測試，
//! 不跟別的測試共用行程的環境。動作是正式的開 PR 那格，叫真的 `gh` 那條路（派工單沒寫假 GitHub）。
//! 保護不到：`gh` 在但壞掉起不來（不是「沒這個檔」，照一般回錯重試）。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

mod workspace_common;

use std::time::Instant;
use workspace_common::{act_with, broken, site};

#[test]
fn a_machine_without_gh_stops_at_once() {
    let s = site("gh-missing");
    s.coded(1, "pub fn a() { 1; }\n");
    // 只放 git 的 PATH：動作照樣能叫 git，叫 gh 時系統說沒這個檔。
    let bin = s.dir.join("only-git");
    std::fs::create_dir_all(&bin).unwrap();
    let git = String::from_utf8(
        std::process::Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    std::os::unix::fs::symlink(git.trim(), bin.join("git")).unwrap();
    // 這支測試程式只有這一支測試，沒有別的執行緒在讀環境。
    unsafe { std::env::set_var("PATH", &bin) };

    let mut order = s.gh_order(1, 5, "open-pr", None, &[]);
    let gh = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
    gh.fake = None;
    gh.repo = "o/r".to_string();
    // 派工單的時限還有 2 分鐘、每 10 毫秒查一次：照一般回錯會重試上千次才停。
    let marks = std::cell::Cell::new(0);
    let began = Instant::now();
    let o = act_with(&order, &mut |m| {
        if m == "github:again" {
            marks.set(marks.get() + 1);
        }
        Ok(())
    })
    .unwrap();
    let why = broken(o);
    assert!(why.contains("這台機器找不到 gh 指令"), "{why}");
    assert_eq!(marks.get(), 0, "不該重試");
    assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
}
