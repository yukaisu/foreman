//! 真的叫 `gh` 時的參數：`gh api` 的路徑帶專案名、不帶 `--repo`（它不收，會回 `unknown flag: --repo`），
//! 其他指令照舊在最後接 `--repo`。
//!
//! 邊界：這支測試程式自己的 `PATH` 前面多一支假 `gh`（把收到的參數一行一個記下來），所以單獨一個檔、只有一支測試，
//! 不跟別的測試共用行程的環境。保護不到：真的 GitHub 收不收這個路徑。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

mod workspace_common;

use foreman::github::gh::{Gh, Mode};
use workspace_common::{exec_file, scratch};

#[test]
fn gh_api_puts_the_repo_in_the_path_and_other_commands_keep_the_flag() {
    let dir = scratch::make("foreman-ws", "gh-api-args");
    let seen = dir.join("args.txt");
    exec_file::write(
        &dir.join("gh"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\necho '{{}}'\n",
            seen.display()
        ),
    );
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    // 這支測試程式只有這一支測試，沒有別的執行緒在讀環境。
    unsafe { std::env::set_var("PATH", &path) };
    let args = || -> Vec<String> {
        let text = std::fs::read_to_string(&seen).expect("沒叫到假的 gh");
        text.lines().map(str::to_string).collect()
    };

    let gh = Gh::new(Mode::Gh, "o/r");
    let out = gh
        .api("actions/runs/7/jobs?filter=all&per_page=100")
        .unwrap();
    assert_eq!((out.code, out.stdout.as_str()), (0, "{}\n"));
    assert_eq!(
        args(),
        [
            "api",
            "repos/o/r/actions/runs/7/jobs?filter=all&per_page=100"
        ]
    );

    gh.call(&["pr", "view", "1"], None).unwrap();
    assert_eq!(args(), ["pr", "view", "1", "--repo", "o/r"]);
}
