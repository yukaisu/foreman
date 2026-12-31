//! 控制程式自己叫 `gh`（開 PR 這些）用的是使用者真的登入：給 AI 的誘餌設定只寫進派工單，不會漏到控制程式自己的環境。
//!
//! 邊界：這支測試程式自己的 `PATH` 前面多一支假 `gh`（把環境變數的名字記下來就回錯），所以單獨一個檔、只有一支測試，
//! 不跟別的測試共用行程的環境。動作是正式的開 PR 那格，叫 `gh` 那條路（派工單沒寫假 GitHub）。
//! 保護不到：真的 `gh` 用那份登入打不打得通 GitHub。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

mod workspace_common;

use foreman::cmd_run::claude_config;
use foreman::worker::decoy;
use foreman::worker::watch::Config;
use workspace_common::{act_with, site};

/// 把 `claude_config` 改成（或多做）設這支程式自己的環境變數，這支會紅。
#[test]
fn the_decoy_never_reaches_our_own_gh() {
    // foreman 跑自己的檢查時，給檢查腳本的就是誘餌登入，這支程式一出生就帶著。先拿掉，下面看到的才是 `claude_config` 漏的。
    // 這支測試程式只有這一支測試，沒有別的執行緒在讀環境。
    unsafe { std::env::remove_var(decoy::ENV) };
    let s = site("gh-own-login");
    s.coded(1, "pub fn a() { 1; }\n");
    let bin = s.dir.join("fake-gh");
    std::fs::create_dir_all(&bin).unwrap();
    let seen = s.dir.join("gh-env.txt");
    workspace_common::exec_file::write(
        &bin.join("gh"),
        &format!(
            "#!/bin/sh\nenv | sed 's/=.*//' >> '{}'\necho 假的 gh >&2\nexit 1\n",
            seen.display()
        ),
    );
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    // 這支測試程式只有這一支測試，沒有別的執行緒在讀環境。
    unsafe { std::env::set_var("PATH", &path) };

    let mut config = Config::new(s.dir.join("r"), s.dir.join("w"), Vec::new(), Vec::new());
    claude_config(&mut config, "claude", &path, None, &s.dir.join(decoy::DIR));
    assert!(config.ai_env.contains_key(decoy::ENV), "前提：AI 有帶誘餌");

    let mut order = s.gh_order(1, 5, "open-pr", None, &[]);
    let gh = order.workspace.as_mut().unwrap().github.as_mut().unwrap();
    gh.fake = None;
    gh.repo = "o/r".to_string();
    // 假的 gh 一直回錯，那格會重試；記到第一次重試就停。
    let _ = act_with(&order, &mut |m| match m {
        "github:again" => Err("看到了，停".to_string()),
        _ => Ok(()),
    });
    let names = std::fs::read_to_string(&seen).expect("沒叫到假的 gh");
    assert!(names.lines().any(|n| n == "PATH"), "沒記到環境：{names}");
    assert!(!names.lines().any(|n| n == decoy::ENV), "{names}");
}
