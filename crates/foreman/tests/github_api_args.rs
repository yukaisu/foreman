//! 真的叫 `gh` 時的參數：`gh api` 的路徑帶專案名、不帶 `--repo`（它不收，會回 `unknown flag: --repo`），
//! 其他指令照舊在最後接 `--repo`。
//!
//! 邊界：這支測試程式自己的 `PATH` 前面多一支假 `gh`（把收到的參數一行一個記下來），所以單獨一個檔、只有一支測試，
//! 不跟別的測試共用行程的環境。保護不到：真的 GitHub 收不收這個路徑。
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

mod workspace_common;

use foreman::engine::program::github::seen::{Seen, Why, seen_by_others};
use foreman::github::gh::{Gh, Mode, SeenAsk};
use std::time::{Duration, Instant};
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

    // 問專案公不公開：結尾沒有斜線（`repos/o/r/` 真的 GitHub 回 404）。
    let out = gh.visibility().unwrap();
    assert_eq!((out.code, out.stdout.as_str()), (0, "{}\n"));
    assert_eq!(args(), ["api", "repos/o/r"]);

    gh.call(&["pr", "view", "1"], None).unwrap();
    assert_eq!(args(), ["pr", "view", "1", "--repo", "o/r"]);

    // 問誰看得到（放棄的收尾用）：三條路徑、不帶 `--repo`、每頁筆數照寫。
    for (ask, path) in [
        (SeenAsk::Repo, "repos/o/r"),
        (SeenAsk::Collaborators, "repos/o/r/collaborators?per_page=2"),
        (SeenAsk::Invitations, "repos/o/r/invitations?per_page=1"),
    ] {
        gh.who_sees(ask).unwrap();
        assert_eq!(args(), ["api", path]);
    }
    // 假的 gh 照路徑回真實長相的輸出（私人、兩個協作者）：判成別人看得到，不往下問邀請。
    let put_seen = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\ncase \"$2\" in\n\
         */collaborators*) echo '[{{\"login\":\"a\",\"type\":\"User\"}},{{\"login\":\"b\",\"type\":\"User\"}}]' ;;\n\
         */invitations*) echo '[]' ;;\n\
         *) echo '{{\"name\":\"r\",\"private\":true,\"visibility\":\"private\"}}' ;;\nesac\n",
        seen.display()
    );
    std::fs::remove_file(&seen).unwrap();
    exec_file::write(&dir.join("gh"), &put_seen);
    assert_eq!(seen_by_others(&gh), Seen::Others(Why::Seen));
    assert_eq!(
        args(),
        [
            "api",
            "repos/o/r",
            "api",
            "repos/o/r/collaborators?per_page=2"
        ]
    );
    exec_file::write(
        &dir.join("gh"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\necho '{{}}'\n",
            seen.display()
        ),
    );

    // 檢查的紀錄：沒帶那個旗標時，真的 `gh`（2.106）整份拒絕。
    let put = |body: &str| exec_file::write(&dir.join("gh"), &format!("#!/bin/sh\n{body}"));
    let log = |limit: u64, max: usize| gh.job_log(9, Duration::from_millis(limit), max);
    put(&format!(
        "printf '%s\\n' \"$@\" > '{}'\n\
         case \" $* \" in *' --allow-escape-sequences '*) printf '\\033[31m紅\\n' ;;\n\
         *) echo 'the response contains terminal escape sequences; pass --allow-escape-sequences to output it anyway' >&2; exit 1 ;; esac\n",
        seen.display()
    ));
    let out = log(60_000, 1_000).unwrap();
    assert_eq!((out.code, out.stdout.as_str()), (0, "\u{1b}[31m紅\n"));
    assert_eq!(
        args(),
        [
            "api",
            "--allow-escape-sequences",
            "repos/o/r/actions/jobs/9/logs"
        ]
    );

    // 印太多的：收到上限多一個位元組就停（總共印約 3 MB，上限壞掉時不會吃光記憶體）。
    put("exec seq 400000\n");
    assert_eq!(log(60_000, 1_000).unwrap().stdout.len(), 1_001);
    // 一直不回的：到時限就回錯；沒照時限收的話會等它自己結束、回「做完」。
    put("exec sleep 20\n");
    let why = log(300, 1_000).unwrap_err();
    assert!(why.contains("等不到 gh"), "{why}");

    // 只讀、有時限的那一個（工人在 AI 起來之前問用，`Gh::peek_until`）：參數照舊，到時限收掉、回錯，不等它自己結束。
    let peek =
        |ms: u64| Gh::new(Mode::Gh, "o/r").peek_until(Instant::now() + Duration::from_millis(ms));
    put(&format!(
        "printf '%s\\n' \"$@\" > '{}'\necho '{{}}'\n",
        seen.display()
    ));
    let out = peek(60_000).call(&["pr", "view", "1"], None).unwrap();
    assert_eq!((out.code, out.stdout.as_str()), (0, "{}\n"));
    assert_eq!(args(), ["pr", "view", "1", "--repo", "o/r"]);
    peek(60_000).api("commits/abc/check-runs").unwrap();
    assert_eq!(args(), ["api", "repos/o/r/commits/abc/check-runs"]);
    put("exec sleep 20\n");
    // 沒照時限收的話，sleep 自己結束後 gh 回「做完」，這裡拿不到錯。
    let why = peek(300).call(&["pr", "view", "1"], None).unwrap_err();
    assert!(why.contains("等不到 gh"), "{why}");
    // 會寫東西的、時間已經用完的：不起 gh。
    let why = peek(60_000).call(&["pr", "merge", "1"], None).unwrap_err();
    assert!(why.contains("只准 pr view 與 api"), "{why}");
    let why = peek(0).call(&["pr", "view", "1"], None).unwrap_err();
    assert!(why.contains("時間用完"), "{why}");
    // 印太多的：超過 2 MB 在這一層就回錯，不把整份輸出交給叫的一方。
    put("exec seq 2000000\n");
    let why = peek(60_000).call(&["pr", "view", "1"], None).unwrap_err();
    assert!(why.contains("輸出太大"), "{why}");
}
