//! `foreman service` 不碰系統的那一半，加上兩列真的交給系統讀服務檔。
//!
//! 1. 服務檔內容（`unit_text`）：四個完整路徑、不重起的結束碼剛好是 `exit.rs` 的 2 和 3、上限、標記行與指紋。
//! 2. 路徑跳脫：空白、`%`、`$`、`\`、`"`、中文照 systemd 的規則寫；換行、不是 UTF-8 的拒絕。
//! 3. 參數、名字、裝之前的檢查（真的起編好的執行檔；`HOME`、`XDG_CONFIG_HOME`、`XDG_RUNTIME_DIR` 都指到暫存資料夾，
//!    每列都有至少一個錯，不會真的裝），幾種錯同時出現時的結束碼。
//! 4. 系統指令失敗後再問一次、install／remove 每一步失敗回幾號、起了之後看 3 秒的判斷（`systemctl` 換成假扮的小腳本，
//!    裝到暫存資料夾，不碰系統）。
//! 5. 碰系統的兩列：`systemd-analyze --user verify` 驗產出的檔；真的用 `--runtime` 那處起一個單位，
//!    `ExecStart` 換成把收到的參數寫進檔的小腳本，比對跟原本的路徑一字不差。要能用 `systemctl --user`，不略過。
//!    `systemd-analyze` 一律經 `analyze_verify` 叫，給它自己的 `XDG_RUNTIME_DIR`（為什麼見該函式）。
//!
//! 保護不到：真的裝、被砍後系統起回來、拿掉（`service_install.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_fake;
mod worker_common;

use foreman::cmd_run::{Ai, DEFAULT_EVERY, Github, Opts};
use foreman::cmd_service::{
    Cmd, Owned, Places, Systemctl, Unit, UnitAi, check_name, install, owned, parse, path_text,
    quote, quote_env, quote_exe, remove, start_and_watch, unit_text, watch,
};
use foreman::exit;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;
use worker_common::{temp_dir, wait_until};

/// 參數的路徑裡放進每一種要跳脫的字。
const ODD: &str = r#"a b%c$d\e"f 中文"#;

/// 執行檔的路徑：systemd 對它只收空白、`%`、`$`、中文這幾種（`\`、`"`、`'` 跳脫了也不收）。
const ODD_EXE: &str = "a b%c$d 中文";

fn unit_at(dir: &Path, exe: &Path) -> Unit {
    let odd = dir.join(ODD);
    Unit::new(
        exe,
        &odd.join("outside.log"),
        &odd.join("tables"),
        &odd.join("foreman.db"),
    )
    .unwrap()
}

/// 沒給 --ledger 的服務檔不帶它；叫真的 gh 的帶 --github gh，假的（預設）不帶。
#[test]
fn unit_text_leaves_out_a_missing_ledger_and_writes_github_gh() {
    let u = Unit {
        ledger: String::new(),
        github: Some("gh".to_string()),
        ..Unit::new(
            Path::new("/opt/bin/foreman"),
            Path::new("/srv/f/outside.log"),
            Path::new("/srv/f/tables"),
            Path::new("/srv/f/foreman.db"),
        )
        .unwrap()
    };
    let text = unit_text(&u);
    assert!(
        text.lines().any(|l| l
            == r#"ExecStart="/opt/bin/foreman" run --tables "/srv/f/tables" --db "/srv/f/foreman.db" --github gh"#),
        "{text}"
    );
}

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

#[test]
fn unit_text_has_full_paths_restart_rules_and_the_mark() {
    let u = Unit::new(
        Path::new("/opt/bin/foreman"),
        Path::new("/srv/f/outside.log"),
        Path::new("/srv/f/tables"),
        Path::new("/srv/f/foreman.db"),
    )
    .unwrap();
    let text = unit_text(&u);
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].starts_with("# 由 foreman service install 寫的（指紋 ")
            && lines[0].ends_with("）；手改過的話重裝與移除都不會動它"),
        "{text}"
    );
    for want in [
        r#"ExecStart="/opt/bin/foreman" run --ledger "/srv/f/outside.log" --tables "/srv/f/tables" --db "/srv/f/foreman.db""#,
        // 寫死比對：exit.rs 的數字被改，這列紅。
        "RestartPreventExitStatus=2 3 78",
        "Restart=always",
        "RestartSec=1",
        "StartLimitIntervalSec=60",
        "StartLimitBurst=5",
        "OnFailure=foreman.down.service",
        // 少了這行，每當掉一次就會說一次「不會自己起來」。
        "RestartMode=direct",
        "Type=exec",
        "KillMode=mixed",
        "WantedBy=default.target",
    ] {
        assert!(lines.contains(&want), "少了 {want}：\n{text}");
    }
    assert_eq!(
        format!(
            "RestartPreventExitStatus={} {} {}",
            exit::BAD_INPUT,
            exit::BUSY,
            exit::CLAUDE_UNTESTED
        ),
        "RestartPreventExitStatus=2 3 78"
    );
    assert!(!text.contains("--ai"), "假 AI 不帶 --ai：{text}");
    assert!(!text.contains("Environment="), "假 AI 不寫 PATH：{text}");
    assert!(
        !text.contains(&format!(" {}", exit::TRY_AGAIN)),
        "75 要重起"
    );
    // 同樣的參數寫出一樣的檔（重裝時才比得出有沒有被改過）。
    assert_eq!(unit_text(&u), text);
}

#[test]
fn the_mark_tells_ours_edited_and_foreign_apart() {
    let u = unit_at(Path::new("/srv"), Path::new("/opt/bin/foreman"));
    let text = unit_text(&u);
    assert_eq!(owned(&text), Owned::Ours);
    // 改一個字（1 秒改 2 秒）。
    let edited = text.replace("RestartSec=1", "RestartSec=2");
    assert_ne!(edited, text);
    assert_eq!(owned(&edited), Owned::Edited);
    // 只多一個空行也算改過。
    assert_eq!(owned(&format!("{text}\n")), Owned::Edited);
    // 沒有標記行。
    let (_, body) = text.split_once('\n').unwrap();
    assert_eq!(owned(body), Owned::Foreign);
    assert_eq!(owned(""), Owned::Foreign);
    assert_eq!(owned("[Service]\nExecStart=/bin/true\n"), Owned::Foreign);
}

#[test]
fn quote_escapes_what_systemd_would_read_otherwise() {
    assert_eq!(quote("/a b/c"), r#""/a b/c""#);
    assert_eq!(quote("100%"), r#""100%%""#);
    assert_eq!(quote("$HOME"), r#""$$HOME""#);
    assert_eq!(quote(r"a\b"), r#""a\\b""#);
    assert_eq!(quote(r#"say "hi""#), r#""say \"hi\"""#);
    assert_eq!(quote("中文"), r#""中文""#);
    assert_eq!(quote(ODD), r#""a b%%c$$d\\e\"f 中文""#);
    // 執行檔不展開 `$`，只有 `%` 要寫兩次。
    assert_eq!(quote_exe(ODD_EXE), r#""a b%%c$d 中文""#);
}

#[test]
fn paths_with_newlines_or_not_utf8_are_refused_together() {
    let fine = Path::new("/srv/x");
    let newline = Path::new("/srv/a\nb");
    let not_utf8 = PathBuf::from(OsString::from_vec(b"/srv/\xff".to_vec()));
    let errors = Unit::new(fine, newline, fine, &not_utf8).unwrap_err();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].contains("流水帳的路徑有換行"), "{errors:?}");
    assert!(errors[1].contains("資料檔的路徑不是 UTF-8"), "{errors:?}");
    assert!(Unit::new(fine, fine, Path::new("/srv/a\tb"), fine).is_err());
    // 執行檔的路徑有引號或反斜線：systemd 不收，裝之前擋。參數的路徑有這些沒關係。
    for bad in [
        r#"/srv/a"b/foreman"#,
        r"/srv/a\b/foreman",
        "/srv/a'b/foreman",
    ] {
        let errors = Unit::new(Path::new(bad), fine, fine, fine).unwrap_err();
        assert!(errors[0].contains("systemd 不收的字"), "{bad}：{errors:?}");
    }
    assert!(Unit::new(fine, Path::new(r#"/srv/a"b\c'd"#), fine, fine).is_ok());
}

#[test]
fn parse_reads_flags_and_reports_every_mistake() {
    assert_eq!(
        parse(&os(&["install", "--ledger", "l", "--tables", "t"])),
        Ok(Cmd::Install {
            ledger: Some("l".into()),
            github: Github::Fake,
            tables: "t".into(),
            db: None,
            name: "foreman".to_string(),
            runtime: false,
            web_port: None,
            outputs: None,
            ai: Ai::Fake,
            prepend: None,
            gitleaks: None,
            backups: None,
            digest: None,
            cswap: None,
            board: None,
        })
    );
    assert_eq!(
        parse(&os(&[
            "install",
            "--tables",
            "t",
            "--ai",
            "claude",
            "--ai-path-prepend",
            "/g"
        ])),
        Ok(Cmd::Install {
            ledger: None,
            github: Github::Fake,
            tables: "t".into(),
            db: None,
            name: "foreman".to_string(),
            runtime: false,
            web_port: None,
            outputs: None,
            ai: Ai::Claude,
            prepend: Some("/g".into()),
            gitleaks: None,
            backups: None,
            digest: None,
            cswap: None,
            board: None,
        })
    );
    assert_eq!(
        parse(&os(&["install", "--tables", "t", "--ai", "real"])),
        Err(vec!["--ai 只收 fake 或 claude，給的是 real".to_string()])
    );
    assert_eq!(
        parse(&os(&["remove", "--runtime", "--name", "x"])),
        Ok(Cmd::Remove {
            name: "x".to_string(),
            runtime: true,
        })
    );
    assert_eq!(
        parse(&os(&["add-backups", "--backups", "/disk/b"])),
        Ok(Cmd::AddBackups {
            name: "foreman".to_string(),
            runtime: false,
            backups: "/disk/b".into(),
        })
    );
    assert_eq!(
        parse(&os(&["add-digest", "--digest", "/d/days"])),
        Ok(Cmd::AddDigest {
            name: "foreman".to_string(),
            runtime: false,
            digest: "/d/days".into(),
        })
    );
    assert_eq!(
        parse(&os(&[
            "add-cswap",
            "--name",
            "stage",
            "--cswap",
            "/t/cswap"
        ])),
        Ok(Cmd::AddCswap {
            name: "stage".to_string(),
            runtime: false,
            cswap: "/t/cswap".into(),
        })
    );
    assert_eq!(
        parse(&os(&["add-down-notice", "--name", "stage", "--runtime"])),
        Ok(Cmd::AddDownNotice {
            name: "stage".to_string(),
            runtime: true,
        })
    );
    assert_eq!(
        parse(&os(&["add-board", "--board", "/t/board"])),
        Ok(Cmd::AddBoard {
            name: "foreman".to_string(),
            runtime: false,
            board: "/t/board".into(),
        })
    );
    match parse(&os(&["install", "--tables", "t", "--board", "/b/board"])) {
        Ok(Cmd::Install { board, .. }) => assert_eq!(board, Some("/b/board".into())),
        other => panic!("{other:?}"),
    }
    match parse(&os(&["install", "--tables", "t", "--cswap", "/b/cswap"])) {
        Ok(Cmd::Install { cswap, .. }) => assert_eq!(cswap, Some("/b/cswap".into())),
        other => panic!("{other:?}"),
    }
    match parse(&os(&["install", "--tables", "t", "--digest", "/d/days"])) {
        Ok(Cmd::Install { digest, .. }) => assert_eq!(digest, Some("/d/days".into())),
        other => panic!("{other:?}"),
    }
    match parse(&os(&["install", "--tables", "t", "--backups", "/disk/b"])) {
        Ok(Cmd::Install { backups, .. }) => assert_eq!(backups, Some("/disk/b".into())),
        other => panic!("{other:?}"),
    }
    for (port, want) in [("0", Ok(Some(0))), ("65536", Err(())), ("x", Err(()))] {
        let got = parse(&os(&[
            "install",
            "--ledger",
            "l",
            "--tables",
            "t",
            "--web-port",
            port,
        ]));
        match (got, want) {
            (Ok(Cmd::Install { web_port, .. }), Ok(p)) => assert_eq!(web_port, p),
            (Err(all), Err(())) => assert!(all[0].contains("--web-port 要是 0～65535"), "{all:?}"),
            (got, _) => panic!("{port}：{got:?}"),
        }
    }
    for (args, want) in [
        (
            vec![],
            vec![
                "service 後面要接 install、remove、add-gitleaks、add-backups、add-digest、add-cswap、add-board 或 add-down-notice",
            ],
        ),
        (vec!["status"], vec!["給的是 status"]),
        (vec!["add-backups"], vec!["add-backups 要給 --backups"]),
        (vec!["add-digest"], vec!["add-digest 要給 --digest"]),
        (vec!["add-cswap"], vec!["add-cswap 要給 --cswap"]),
        (vec!["add-board"], vec!["add-board 要給 --board"]),
        (
            vec!["remove", "--backups", "/disk/b"],
            vec!["不認得的參數：--backups", "不認得的參數：/disk/b"],
        ),
        // --ledger 可以不給（走到假的對外動作那一格才停下說要給）。
        (vec!["install"], vec!["要給 --tables"]),
        (
            vec!["install", "--tables", "t", "--github", "real"],
            vec!["--github 只收 fake 或 gh"],
        ),
        (
            vec!["install", "--ledger", "l", "--tables", "t", "--every", "5"],
            // 跟 `run` 一樣：不認得的旗標後面那個值也當成不認得的參數。
            vec!["不認得的參數：--every", "不認得的參數：5"],
        ),
        (
            vec!["install", "--ledger", "l", "--ledger", "m", "--tables", "t"],
            vec!["--ledger 給了兩次"],
        ),
        (
            vec![
                "install",
                "--ledger",
                "--tables",
                "t",
                "--runtime",
                "--runtime",
            ],
            vec!["--ledger 後面要接一個值", "--runtime 給了兩次"],
        ),
        (
            vec!["remove", "--ledger", "l"],
            vec!["不認得的參數：--ledger", "不認得的參數：l"],
        ),
        (vec!["remove", "--name"], vec!["--name 後面要接一個值"]),
    ] {
        let errors = parse(&os(&args)).unwrap_err();
        assert_eq!(errors.len(), want.len(), "{args:?}：{errors:?}");
        for (e, w) in errors.iter().zip(&want) {
            assert!(e.contains(w), "{args:?}：{errors:?}");
        }
    }
}

#[test]
fn names_are_plain_and_never_look_like_a_worker() {
    for fine in ["foreman", "foreman_2", "fmsvc-test-1", "Foreman"] {
        assert_eq!(check_name(fine), Ok(()), "{fine}");
    }
    for (bad, want) in [
        ("", "不能是空的"),
        ("foreman-", "不能以 foreman- 開頭"),
        ("foreman-x", "不能以 foreman- 開頭"),
        ("foreman.service", "不用帶 .service，給 foreman 就好"),
        ("a/b", "只准英數字"),
        ("a b", "只准英數字"),
        ("-x", "不能以 - 開頭"),
    ] {
        let why = check_name(bad).unwrap_err();
        assert!(why.contains(want), "{bad:?}：{why}");
    }
}

/// 起編好的執行檔跑 `service …`；家、設定資料夾、`--runtime` 那處都在 `home` 底下。回結束碼、標準輸出、錯誤輸出。
fn service(
    home: &Path,
    runtime_dir: Option<&Path>,
    args: &[&str],
) -> (Option<i32>, String, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
    c.arg("service")
        .args(args)
        .env("FOREMAN_TEST_INSTALL", "1")
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env_remove("XDG_DATA_HOME");
    match runtime_dir {
        Some(r) => c.env("XDG_RUNTIME_DIR", r),
        None => c.env_remove("XDG_RUNTIME_DIR"),
    };
    let out = c.output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn code(c: u8) -> Option<i32> {
    Some(i32::from(c))
}

/// 一個有資料檔、步驟表資料夾的暫存家。
fn home(name: &str) -> (PathBuf, PathBuf) {
    let dir = temp_dir(&format!("service-unit-{name}"));
    std::fs::create_dir_all(dir.join("tables")).unwrap();
    std::fs::create_dir_all(dir.join("run")).unwrap();
    let db = dir.join("foreman.db");
    std::fs::write(&db, b"").unwrap();
    (dir, db)
}

fn install_args(dir: &Path, db: &Path, extra: &[&str]) -> Vec<String> {
    let mut a = vec![
        "install".to_string(),
        "--ledger".to_string(),
        dir.join("outside.log").to_string_lossy().into_owned(),
        "--tables".to_string(),
        dir.join("tables").to_string_lossy().into_owned(),
        "--db".to_string(),
        db.to_string_lossy().into_owned(),
    ];
    a.extend(extra.iter().map(|s| s.to_string()));
    a
}

fn strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

#[test]
fn checks_before_install_refuse_without_writing_anything() {
    let (dir, db) = home("checks");
    let run = dir.join("run");
    let config_file = dir.join("config/systemd/user/fmsvc-check.service");
    let runtime_file = run.join("systemd/user/fmsvc-check.service");
    // 參數那一層錯：印用法、回 2。
    let (c, _, err) = service(&dir, Some(&run), &["install"]);
    assert_eq!(c, code(exit::BAD_INPUT), "{err}");
    assert!(err.contains("用法："), "{err}");
    // 檔案那一層：資料檔不在、步驟表不是資料夾、流水帳的資料夾不在，一起印、回 2。
    let missing = dir.join("nope.db");
    let (c, _, err) = service(
        &dir,
        Some(&run),
        &[
            "install",
            "--ledger",
            dir.join("no-dir/outside.log").to_str().unwrap(),
            "--tables",
            dir.join("not-a-dir").to_str().unwrap(),
            "--db",
            missing.to_str().unwrap(),
            "--name",
            "fmsvc-check",
        ],
    );
    assert_eq!(c, code(exit::BAD_INPUT), "{err}");
    for want in [
        "資料檔還不在",
        "--tables 給的不是資料夾",
        "--ledger 放的資料夾不在",
    ] {
        assert!(err.contains(want), "{want}：{err}");
    }
    // 兩個要絕對路徑的參數給了相對的：各說一次。
    let relative = ["--backups", "a/b", "--gitleaks", "c/d"];
    let (c, _, err) = service(&dir, Some(&run), &strs(&install_args(&dir, &db, &relative)));
    assert_eq!(c, code(exit::BAD_INPUT), "{err}");
    for given in ["給的是 a/b", "給的是 c/d"] {
        assert_eq!(err.matches(given).count(), 1, "{given}：{err}");
    }
    // 名字以 foreman- 開頭：回 2。
    let (c, _, err) = service(
        &dir,
        Some(&run),
        &strs(&install_args(&dir, &db, &["--name", "foreman-x"])),
    );
    assert_eq!(c, code(exit::BAD_INPUT), "{err}");
    assert!(err.contains("不能以 foreman- 開頭"), "{err}");
    // --runtime 但沒有 XDG_RUNTIME_DIR：回 2。
    let (c, _, err) = service(
        &dir,
        None,
        &strs(&install_args(
            &dir,
            &db,
            &["--name", "fmsvc-x", "--runtime"],
        )),
    );
    assert_eq!(c, code(exit::BAD_INPUT), "{err}");
    assert!(err.contains("--runtime 要有 XDG_RUNTIME_DIR"), "{err}");
    // 另一處（設定資料夾）已有同名：只有這個錯時回 1。
    std::fs::create_dir_all(config_file.parent().unwrap()).unwrap();
    std::fs::write(&config_file, "[Service]\n").unwrap();
    let (c, _, err) = service(
        &dir,
        Some(&run),
        &strs(&install_args(
            &dir,
            &db,
            &["--name", "fmsvc-check", "--runtime"],
        )),
    );
    assert_eq!(c, code(exit::NOT_DONE), "{err}");
    assert!(err.contains("另一處已經有同名的服務檔"), "{err}");
    assert!(err.contains(&config_file.display().to_string()), "{err}");
    // 同時還有回 2 的錯：回 2，兩個都印。
    let both = install_args(&dir, &missing, &["--name", "fmsvc-check", "--runtime"]);
    let (c, _, err) = service(&dir, Some(&run), &strs(&both));
    assert_eq!(c, code(exit::BAD_INPUT), "{err}");
    assert!(
        err.contains("資料檔還不在") && err.contains("另一處已經有同名的服務檔"),
        "{err}"
    );
    assert!(!runtime_file.exists(), "檢查沒過也寫了服務檔");
    assert_eq!(
        std::fs::read_to_string(&config_file).unwrap(),
        "[Service]\n"
    );
}

#[test]
fn remove_refuses_without_the_file_and_points_at_the_other_place() {
    let (dir, _) = home("remove-missing");
    let run = dir.join("run");
    let (c, out, _) = service(&dir, Some(&run), &["remove", "--name", "fmsvc-none"]);
    assert_eq!(c, code(exit::NOT_DONE), "{out}");
    assert!(out.contains("沒有這個服務檔"), "{out}");
    let other = run.join("systemd/user/fmsvc-none.service");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(&other, "[Service]\n").unwrap();
    let (c, out, _) = service(&dir, Some(&run), &["remove", "--name", "fmsvc-none"]);
    assert_eq!(c, code(exit::NOT_DONE), "{out}");
    assert!(
        out.contains("另一處有") && out.contains("加上 --runtime"),
        "{out}"
    );
    // 不是這裡寫的：不停不刪，印要自己下的指令。
    let (c, out, _) = service(
        &dir,
        Some(&run),
        &["remove", "--name", "fmsvc-none", "--runtime"],
    );
    assert_eq!(c, code(exit::NOT_DONE), "{out}");
    assert!(
        out.contains("不是 foreman service install 寫的")
            && out.contains("systemctl --user disable --runtime --now fmsvc-none"),
        "{out}"
    );
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "[Service]\n");
}

/// 假扮 `systemctl` 的小腳本：`show` 印 `shown`（空白隔開的 `鍵=值`）；動詞符合 `fails`（`case` 的樣式，
/// 例如 `enable|restart`，`*` 是全部）的回 1，其他回 0。
fn fake(dir: &Path, name: &str, fails: &str, shown: &str) -> Systemctl {
    let path = dir.join(name);
    worker_common::exec_file::write(
        &path,
        &format!(
            "#!/bin/sh\ncase \"$2\" in\n  show) printf '%s\\n' {shown}; exit 0;;\n  {fails}) echo 壞了 >&2; exit 1;;\nesac\nexit 0\n"
        ),
    );
    Systemctl::with_program(path)
}

fn fake_systemctl(dir: &Path, name: &str, shown: &str) -> PathBuf {
    fake(dir, name, "*", shown);
    dir.join(name)
}

#[test]
fn a_failed_step_counts_as_done_only_when_asking_again_says_so() {
    let dir = temp_dir("service-unit-recheck");
    let enabled = Systemctl::with_program(fake_systemctl(
        &dir,
        "enabled",
        "UnitFileState=enabled-runtime ActiveState=inactive",
    ));
    let disabled = Systemctl::with_program(fake_systemctl(
        &dir,
        "disabled",
        "UnitFileState=disabled ActiveState=active",
    ));
    let failed = Systemctl::with_program(fake_systemctl(
        &dir,
        "failed",
        "UnitFileState=disabled ActiveState=failed",
    ));
    // enable 失敗，但再問是 enabled：算達成。
    assert_eq!(enabled.enable("x.service", true), Ok(()));
    let e = disabled.enable("x.service", true).unwrap_err();
    assert!(
        e.contains("systemctl --user enable --runtime x.service 失敗：結束碼 1：壞了")
            && e.contains("再問一次，現在是 UnitFileState=disabled"),
        "{e}"
    );
    // disable --now：沒開機自己起、也停了（或停在失敗）才算。
    assert_eq!(failed.disable_now("x.service", false), Ok(()));
    assert!(disabled.disable_now("x.service", false).is_err());
    assert!(enabled.disable_now("x.service", false).is_err());
    // reset-failed：不是 failed 就算。
    assert_eq!(enabled.reset_failed("x.service"), Ok(()));
    assert!(failed.reset_failed("x.service").is_err());
    // daemon-reload、start 不再問：失敗就回錯。
    assert!(enabled.daemon_reload().is_err());
    assert!(enabled.restart("x.service").is_err());
    // 叫不起來也走再問那段（再問一樣叫不起來，回錯、不回成功）。
    let nowhere = Systemctl::with_program(dir.join("no-such-systemctl"));
    let e = nowhere.enable("x.service", false).unwrap_err();
    assert!(e.contains("再問一次也問不到"), "{e}");
}

/// 叫 `systemd-analyze --user verify` 驗一份服務檔，給它自己一個暫存的 `XDG_RUNTIME_DIR`。
///
/// 為什麼：它驗的時候會起一個測試用的使用者層管理程式，在 `$XDG_RUNTIME_DIR/systemd/private` 開自己的專線，
/// 把正在跑的使用者層 systemd 那個蓋掉（systemd 255 實測，每叫一次換一次）。它開著的那一下，別的程式的
/// `systemctl --user` 連到它、被掛斷，回「Transport endpoint is not connected」；它結束後那個位置只剩打不通的檔，
/// `systemctl --user` 改走使用者的 D-Bus。同時跑的測試（與本機上真的在跑的控制程式）就偶爾紅在「連不上」。
/// 給它暫存資料夾，它的專線就開在那裡。要驗的服務檔是直接給路徑的，不從這個資料夾找，驗的內容不變。
///
/// 叫完看暫存資料夾裡有沒有 `systemd/`（它開專線前會先建）：沒有就表示它沒用到這個資料夾，可能又去蓋系統那個，
/// 這列失敗。拿掉下面的 `env`，單獨跑就紅。不直接比對系統的專線有沒有被換：本機別的分支跑舊版測試時也會換它，會冤枉這裡。
/// 什麼時候拿掉這個斷言：systemd 哪天改成驗的時候不開專線（不建 `systemd/`），這條會紅，那時已經不會蓋系統的，拿掉即可。
/// 專線路徑超過 107 字元（Unix socket 的上限）時它不建 `systemd/`，所以先擋路徑太長，訊息照實說。
fn analyze_verify(dir: &Path, file: &Path) -> Output {
    let own = dir.join("analyze-runtime");
    // 先清掉：底下的 `systemd/` 一定是這一次建的。
    let _ = std::fs::remove_dir_all(&own);
    std::fs::create_dir_all(&own).unwrap();
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o700)).unwrap();
    let socket = own.join("systemd/private");
    assert!(
        socket.as_os_str().len() <= 107,
        "暫存資料夾的路徑太長（{}，{} 字元，Unix socket 最多 107）：把 TMPDIR 改短再跑",
        socket.display(),
        socket.as_os_str().len()
    );
    let out = Command::new("systemd-analyze")
        .env("XDG_RUNTIME_DIR", &own)
        .args(["--user", "verify"])
        .arg(file)
        .output()
        .expect("要有 systemd-analyze");
    assert!(
        own.join("systemd").is_dir(),
        "systemd-analyze 沒在給它的暫存資料夾開專線（{} 底下沒有 systemd/），它可能又去蓋系統那支",
        own.display()
    );
    out
}

#[test]
fn systemd_analyze_accepts_the_unit() {
    let dir = temp_dir("service-unit-verify");
    let text = unit_text(&unit_at(&dir, Path::new(env!("CARGO_BIN_EXE_foreman"))));
    let file = dir.join("fmsvc-verify.service");
    std::fs::write(&file, &text).unwrap();
    let out = analyze_verify(&dir, &file);
    assert!(
        out.status.success(),
        "systemd-analyze verify 不收：{}\n{text}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// 把服務檔放進 `--runtime` 那處、真的起，收尾時（失敗也一樣）停掉、刪檔、reload。
struct Placed {
    unit: String,
    file: PathBuf,
}

impl Drop for Placed {
    fn drop(&mut self) {
        let ctl = |args: &[&str]| {
            let _ = Command::new("systemctl").arg("--user").args(args).output();
        };
        ctl(&["stop", &self.unit]);
        let _ = std::fs::remove_file(&self.file);
        ctl(&["daemon-reload"]);
        ctl(&["reset-failed", &self.unit]);
    }
}

#[test]
fn systemd_hands_the_program_every_path_unchanged() {
    let dir = temp_dir("service-unit-args");
    let odd = dir.join(ODD);
    std::fs::create_dir_all(&odd).unwrap();
    // 執行檔本身也放在怪名字的資料夾裡：它也要跳脫（規則跟參數不一樣）。
    let exe_dir = dir.join(ODD_EXE);
    std::fs::create_dir_all(&exe_dir).unwrap();
    let got = dir.join("got");
    let script = exe_dir.join("echo-args");
    worker_common::exec_file::write(
        &script,
        &format!(
            "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{}'\nexec sleep 60\n",
            got.display()
        ),
    );
    // 順便看 `--web-port` 有給時真的排在最後、兩個字分開送到。
    let u = Unit {
        web_port: Some(0),
        ..unit_at(&dir, &script)
    };
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").expect("要有 XDG_RUNTIME_DIR");
    let units = Path::new(&runtime).join("systemd/user");
    std::fs::create_dir_all(&units).unwrap();
    let unit = format!("fmsvc-test-args-{}.service", std::process::id());
    let placed = Placed {
        file: units.join(&unit),
        unit: unit.clone(),
    };
    std::fs::write(&placed.file, unit_text(&u)).unwrap();
    let ctl = |args: &[&str]| {
        let out = Command::new("systemctl")
            .arg("--user")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "systemctl --user {args:?}：{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    ctl(&["daemon-reload"]);
    ctl(&["start", &unit]);
    wait_until(
        Duration::from_secs(10),
        "小腳本寫出收到的參數",
        || std::fs::read_to_string(&got).is_ok_and(|t| t.lines().count() == 9),
    );
    let lines: Vec<String> = std::fs::read_to_string(&got)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(
        lines,
        [
            "run".to_string(),
            "--ledger".to_string(),
            u.ledger.clone(),
            "--tables".to_string(),
            u.tables.clone(),
            "--db".to_string(),
            u.db.clone(),
            "--web-port".to_string(),
            "0".to_string(),
        ]
    );
    drop(placed);
}

/// 裝到暫存資料夾的現場：資料檔、步驟表資料夾、兩處放服務檔的位置都在 `dir` 底下。
struct Scratch {
    dir: PathBuf,
    places: Places,
    opts: Opts,
}

impl Scratch {
    fn new(name: &str) -> Scratch {
        let (dir, db) = home(&format!("fake-{name}"));
        let places = Places {
            runtime: Some(dir.join("run/systemd/user")),
            config: Some(dir.join("config/systemd/user")),
            home: Some(dir.join("home")),
            path: None,
        };
        let opts = Opts {
            model_rules_off: false,
            ledger: Some(dir.join("outside.log")),
            github: Github::Fake,
            tables: dir.join("tables"),
            db: Some(db),
            every: DEFAULT_EVERY,
            ai: Ai::Fake,
            prepend: None,
            claude_every: foreman::claude_keeper::EVERY_MS,
            web_port: None,
            outputs: None,
            github_poll_ms: None,
            gitleaks: None,
            backups: None,
            digest: None,
            cswap: None,
            board: None,
        };
        Scratch { dir, places, opts }
    }

    fn file(&self) -> PathBuf {
        self.dir.join("run/systemd/user/fmsvc-fake.service")
    }

    fn install(&self, sys: &Systemctl) -> u8 {
        install(&self.opts, "fmsvc-fake", true, &self.places, sys)
    }

    fn remove(&self, sys: &Systemctl) -> u8 {
        remove("fmsvc-fake", true, &self.places, sys)
    }
}

#[test]
fn each_install_step_that_fails_returns_its_code_and_keeps_the_file() {
    for (label, fails, shown, want) in [
        // reload 失敗不再問。
        (
            "reload",
            "daemon-reload",
            "ActiveState=inactive",
            exit::SYSTEM_FAILED,
        ),
        // enable 失敗、再問還沒 enabled。
        (
            "enable",
            "enable",
            "UnitFileState=disabled ActiveState=inactive",
            exit::SYSTEM_FAILED,
        ),
        // 次數歸零失敗、再問還是 failed。
        (
            "reset",
            "reset-failed",
            "UnitFileState=enabled-runtime ActiveState=failed",
            exit::SYSTEM_FAILED,
        ),
        // 起不來：沒起來、回 1。
        (
            "restart",
            "restart",
            "UnitFileState=enabled-runtime ActiveState=failed",
            exit::NOT_DONE,
        ),
        // 只有 start 會失敗：一律用 restart 起（服務檔被刪過、單位還在跑時 start 不換參數），照裝好回 0。
        (
            "restart-not-start",
            "start",
            "UnitFileState=enabled-runtime ActiveState=active SubState=running ExecMainCode=0 ExecMainStatus=0 NRestarts=0",
            exit::OK,
        ),
        // 起了但馬上當掉、等著被系統重起：沒起來、回 1。
        (
            "crash",
            "__none__",
            "UnitFileState=enabled-runtime ActiveState=activating SubState=auto-restart NRestarts=1 ExecMainCode=1 ExecMainStatus=75",
            exit::NOT_DONE,
        ),
    ] {
        let s = Scratch::new(&format!("install-{label}"));
        let sys = fake(&s.dir, "systemctl", fails, shown);
        assert_eq!(s.install(&sys), want, "{label}");
        assert_eq!(
            owned(&std::fs::read_to_string(s.file()).unwrap()),
            Owned::Ours,
            "{label}：服務檔要寫好、留著"
        );
    }
}

#[test]
fn each_remove_step_that_fails_returns_its_code() {
    for (label, fails, shown, want, file_left) in [
        // 停不掉、再問還開機會起又還在跑：回 2，檔不刪。
        (
            "disable",
            "disable",
            "UnitFileState=enabled-runtime ActiveState=active",
            exit::SYSTEM_FAILED,
            true,
        ),
        // 刪了檔、reload 失敗：回 2。
        (
            "reload",
            "daemon-reload",
            "LoadState=not-found ActiveState=inactive",
            exit::SYSTEM_FAILED,
            false,
        ),
        // 系統還認得它：回 2。
        (
            "loaded",
            "__none__",
            "LoadState=loaded ActiveState=active",
            exit::SYSTEM_FAILED,
            false,
        ),
        // 停在失敗、清不掉：回 2。
        (
            "failed",
            "reset-failed",
            "LoadState=not-found ActiveState=failed",
            exit::SYSTEM_FAILED,
            false,
        ),
        // 都照做：回 0。
        (
            "ok",
            "__none__",
            "LoadState=not-found ActiveState=inactive",
            exit::OK,
            false,
        ),
    ] {
        let s = Scratch::new(&format!("remove-{label}"));
        let u = Unit::new(
            Path::new("/opt/bin/foreman"),
            Path::new("/srv/l"),
            Path::new("/srv/t"),
            Path::new("/srv/d"),
        )
        .unwrap();
        std::fs::create_dir_all(s.file().parent().unwrap()).unwrap();
        std::fs::write(s.file(), unit_text(&u)).unwrap();
        let sys = fake(&s.dir, "systemctl", fails, shown);
        assert_eq!(s.remove(&sys), want, "{label}");
        assert_eq!(s.file().exists(), file_left, "{label}");
    }
}

#[test]
fn watching_three_seconds_tells_why_it_did_not_come_up() {
    let dir = temp_dir("service-unit-watch");
    for (label, shown, want) in [
        (
            "exit",
            "ActiveState=failed SubState=failed Result=exit-code ExecMainCode=1 ExecMainStatus=3 NRestarts=0",
            "控制程式起來後馬上結束了，結束碼 3（另一支程式正在寫同一個資料檔）",
        ),
        (
            "signal",
            "ActiveState=activating SubState=auto-restart Result=signal ExecMainCode=2 ExecMainStatus=9 NRestarts=1",
            "控制程式起來後馬上被訊號 9 砍掉了，已經被系統重起過",
        ),
        // 以 0 結束、被重起過、現在又在跑：不能說起好了。
        (
            "zero",
            "ActiveState=active SubState=running Result=success ExecMainCode=1 ExecMainStatus=0 NRestarts=1",
            "系統回報 success（active／running），已經被系統重起過",
        ),
    ] {
        let sys = fake(&dir, label, "*", shown);
        assert_eq!(watch(&sys, "x.service"), Err(want.to_string()), "{label}");
    }
    // 3 秒都在跑、沒被重起：起好了。
    let up = fake(
        &dir,
        "up",
        "*",
        "ActiveState=active SubState=running Result=success ExecMainCode=0 ExecMainStatus=0 NRestarts=0",
    );
    assert_eq!(watch(&up, "x.service"), Ok(()));
}

#[test]
fn install_refuses_a_database_whose_command_channel_path_is_too_long() {
    let s = Scratch::new("long-db");
    // 指令通道是資料檔旁邊的連接口，路徑超過系統上限的話 `run` 起來就以 2 結束；裝之前就要擋。
    let deep = s.dir.join("d".repeat(120));
    std::fs::create_dir_all(&deep).unwrap();
    let db = deep.join("foreman.db");
    std::fs::write(&db, b"").unwrap();
    let opts = Opts {
        db: Some(db),
        ..s.opts.clone()
    };
    // 系統指令一律失敗：真的走到裝那一步會回別的碼。
    let sys = fake(&s.dir, "systemctl", "*", "ActiveState=inactive");
    assert_eq!(
        install(&opts, "fmsvc-fake", true, &s.places, &sys),
        exit::BAD_INPUT
    );
    assert!(!s.file().exists(), "路徑太長也寫了服務檔");
}

/// 假扮 `systemctl`：`restart` 一律回失敗（像系統先看到程式結束、回「起不了」），同時留一個記號檔；
/// `show` 照記號檔在不在印起之前或起之後的 `InvocationID`，其餘照 `shown`。
/// `before` 是 `None` 時，起之前的 `show` 本身就失敗（問不到）。
fn fake_restart_fails(dir: &Path, name: &str, before: Option<&str>, after: &str) -> Systemctl {
    let path = dir.join(name);
    let shown = "ActiveState=failed SubState=failed Result=exit-code ExecMainCode=1 ExecMainStatus=3 NRestarts=0";
    let before_show = match before {
        Some(id) => format!("printf '%s\\n' {shown} 'InvocationID={id}'; exit 0"),
        None => "echo 問不到 >&2; exit 1".to_string(),
    };
    worker_common::exec_file::write(
        &path,
        &format!(
            "#!/bin/sh\nm=\"$0.restarted\"\ncase \"$2\" in\n  show) if [ -e \"$m\" ]; then printf '%s\\n' {shown} 'InvocationID={after}'; exit 0; else {before_show}; fi;;\n  restart) : > \"$m\"; echo 壞了 >&2; exit 1;;\nesac\nexit 0\n"
        ),
    );
    Systemctl::with_program(path)
}

#[test]
fn restart_refused_but_started_this_time_tells_the_exit_code() {
    let dir = temp_dir("service-unit-restart-refused");
    let busy = "控制程式起來後馬上結束了，結束碼 3（另一支程式正在寫同一個資料檔）";
    let refused = "叫系統起它失敗：systemctl --user restart x.service 失敗：結束碼 1：壞了";
    for (label, before, after, want) in [
        // 系統回起不了，但這次真的起過（編號換了）：看它怎麼結束的。拿掉「起不了也看」這列紅。
        ("changed", Some("aaa"), "bbb", busy),
        // 第一次裝、或失敗狀態剛被 reset-failed 清掉：起之前是空字串，也算這次起過。
        // 把空字串當成問不到，這列紅。
        ("first", Some(""), "bbb", busy),
        // 編號沒換：這次根本沒起，結束碼是上一次留下的，照舊說系統那句。拿掉「這次真的起過」這列紅。
        ("same", Some("aaa"), "aaa", refused),
        // 起之後還是空的：沒起過。
        ("empty-after", Some(""), "", refused),
        // 起之前問不到：分不出是不是這次，照舊說系統那句。
        ("unknown", None, "bbb", refused),
    ] {
        let sys = fake_restart_fails(&dir, label, before, after);
        assert_eq!(
            start_and_watch(&sys, "x.service"),
            Err(want.to_string()),
            "{label}"
        );
    }
}

#[test]
fn exit_code_203_says_the_program_could_not_run() {
    let dir = temp_dir("service-unit-exit-203");
    let sys = fake(
        &dir,
        "exec",
        "*",
        "ActiveState=failed SubState=failed Result=exit-code ExecMainCode=1 ExecMainStatus=203 NRestarts=0",
    );
    assert_eq!(
        watch(&sys, "x.service"),
        Err("控制程式起來後馬上結束了，結束碼 203（執行檔不在或不能執行）".to_string())
    );
}

/// 產出放哪寫進服務檔：給了 `--outputs` 照給的（轉成完整路徑），沒給放家目錄底下的 `workspace/foreman-outputs`。
#[test]
fn the_outputs_folder_goes_into_the_unit_and_defaults_under_home() {
    let u = Unit {
        outputs: Some("/srv/產出 夾".to_string()),
        ..Unit::new(
            Path::new("/opt/bin/foreman"),
            Path::new("/srv/f/outside.log"),
            Path::new("/srv/f/tables"),
            Path::new("/srv/f/foreman.db"),
        )
        .unwrap()
    };
    let text = unit_text(&u);
    assert!(
        text.lines().any(|l| l.starts_with("ExecStart=")
            && l.ends_with(r#" --db "/srv/f/foreman.db" --outputs "/srv/產出 夾""#)),
        "{text}"
    );
    let running = "UnitFileState=enabled-runtime ActiveState=active SubState=running ExecMainCode=0 ExecMainStatus=0 NRestarts=0";
    // 沒給：家目錄底下。
    let s = Scratch::new("outputs-default");
    let sys = fake(&s.dir, "systemctl", "__none__", running);
    assert_eq!(s.install(&sys), exit::OK);
    let want = s.dir.join("home/workspace/foreman-outputs");
    let text = std::fs::read_to_string(s.file()).unwrap();
    assert!(
        text.contains(&format!(r#" --outputs "{}""#, want.display())),
        "{text}"
    );
    // 給了：照給的。
    let mut s = Scratch::new("outputs-given");
    let given = s.dir.join("別處");
    s.opts.outputs = Some(given.clone());
    let sys = fake(&s.dir, "systemctl", "__none__", running);
    assert_eq!(s.install(&sys), exit::OK);
    let text = std::fs::read_to_string(s.file()).unwrap();
    assert!(
        text.contains(&format!(r#" --outputs "{}""#, given.display())),
        "{text}"
    );
    assert!(!text.contains("foreman-outputs"), "{text}");
}

/// PATH 裡放進每一種 `Environment=` 要跳脫的字（`%`、`"`、`\`），加上照原樣的 `$` 與空白、中文。
const ODD_PATH: &str = r#"/opt/a b:/srv/c%d$e"f\g 中文:/usr/bin:/bin"#;

fn unit_with_ai(path: &str) -> Unit {
    Unit {
        ai: Some(UnitAi {
            prepend: "/srv/擋 g".to_string(),
            path: path.to_string(),
        }),
        ..Unit::new(
            Path::new("/opt/bin/foreman"),
            Path::new(""),
            Path::new("/srv/f/tables"),
            Path::new("/srv/f/foreman.db"),
        )
        .unwrap()
    }
}

/// 叫真的 Claude Code：`ExecStart` 多 `--ai claude --ai-path-prepend`，另一行 `Environment="PATH=…"`；
/// 跳脫照 `quote_env`（`$` 照原樣，`quote` 會寫成 `$$`）；不重起清單照樣 2 3 78；systemd 收得下。
#[test]
fn unit_text_with_real_ai_writes_the_flags_and_the_path() {
    let text = unit_text(&unit_with_ai(ODD_PATH));
    let lines: Vec<&str> = text.lines().collect();
    for want in [
        r#"ExecStart="/opt/bin/foreman" run --tables "/srv/f/tables" --db "/srv/f/foreman.db" --ai claude --ai-path-prepend "/srv/擋 g""#,
        r#"Environment="PATH=/opt/a b:/srv/c%%d$e\"f\\g 中文:/usr/bin:/bin""#,
        "RestartPreventExitStatus=2 3 78",
    ] {
        assert!(lines.contains(&want), "少了 {want}：\n{text}");
    }
    assert_eq!(quote_env("X=a$b%c\"d\\e"), r#""X=a$b%%c\"d\\e""#);
    assert_eq!(quote("a$b"), r#""a$$b""#, "參數那支照舊把 $ 寫成 $$");
    let dir = temp_dir("service-unit-verify-ai");
    let file = dir.join("fmsvc-verify-ai.service");
    let exe_text = unit_text(&Unit {
        exe: env!("CARGO_BIN_EXE_foreman").to_string(),
        ..unit_with_ai(ODD_PATH)
    });
    std::fs::write(&file, &exe_text).unwrap();
    let out = analyze_verify(&dir, &file);
    assert!(
        out.status.success(),
        "systemd-analyze verify 不收：{}\n{exe_text}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// 抄進服務檔的 PATH：只留絕對路徑、去掉重複（留第一次）、空項跳過；有換行、控制字元、不是 UTF-8、一個絕對路徑都沒有的整個擋。
#[test]
fn path_text_keeps_absolute_unique_dirs_and_refuses_what_cannot_be_written() {
    use std::ffi::OsStr;
    assert_eq!(
        path_text(Some(OsStr::new("/a::rel:/b:/a:./x:/c d:"))),
        Ok(("/a:/b:/c d".to_string(), 3))
    );
    for (bad, want) in [
        (OsString::from("/a\n/b"), "換行或控制字元"),
        (OsString::from("rel:./x"), "沒有任何絕對路徑"),
        (OsString::from(""), "沒有任何絕對路徑"),
        (OsString::from_vec(b"/a:/\xff".to_vec()), "不是 UTF-8"),
    ] {
        let got = path_text(Some(&bad));
        assert!(
            got.as_ref().is_err_and(|e| e.contains(want)),
            "{bad:?}：{got:?}"
        );
    }
    assert!(path_text(None).is_err(), "沒有 PATH");
}

/// 真的 systemd 起服務：`Environment=` 寫的 PATH 原封不動交到程式手上（每一種要跳脫的字都在）。
#[test]
fn systemd_hands_the_program_the_path_unchanged() {
    let dir = temp_dir("service-unit-path");
    let got = dir.join("got");
    let script = dir.join("echo-path");
    worker_common::exec_file::write(
        &script,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$PATH\" > '{}'\nexec /bin/sleep 60\n",
            got.display()
        ),
    );
    let u = Unit {
        exe: script.to_string_lossy().into_owned(),
        ..unit_with_ai(ODD_PATH)
    };
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").expect("要有 XDG_RUNTIME_DIR");
    let units = Path::new(&runtime).join("systemd/user");
    std::fs::create_dir_all(&units).unwrap();
    let unit = format!("fmsvc-test-path-{}.service", std::process::id());
    let placed = Placed {
        file: units.join(&unit),
        unit: unit.clone(),
    };
    std::fs::write(&placed.file, unit_text(&u)).unwrap();
    for args in [&["daemon-reload"][..], &["start", &unit]] {
        let out = Command::new("systemctl")
            .arg("--user")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "systemctl --user {args:?}：{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    wait_until(Duration::from_secs(10), "小腳本寫出 PATH", || {
        std::fs::read_to_string(&got).is_ok_and(|t| t.ends_with('\n'))
    });
    assert_eq!(
        std::fs::read_to_string(&got).unwrap(),
        format!("{ODD_PATH}\n")
    );
    drop(placed);
}

/// `service install --ai claude` 的三種擋下（沒給 7 天那道擋、PATH 找不到 claude、這個資料檔沒有驗過的版本）各自說原因、
/// 回 2、不寫服務檔；都齊了才寫，服務檔帶 `--ai claude`、`--ai-path-prepend`、裝的當下的 PATH。
#[test]
fn install_with_real_ai_needs_the_gate_a_claude_and_a_verified_version() {
    use claude_fake::{fake_claude_version, seed_passed};
    use foreman::claude_versions::Paths;
    let running = "UnitFileState=enabled-runtime ActiveState=active SubState=running ExecMainCode=0 ExecMainStatus=0 NRestarts=0";
    let mut s = Scratch::new("real-ai");
    let sys = fake(&s.dir, "systemctl", "__none__", running);
    s.opts.ai = Ai::Claude;
    // 什麼都沒給：擋與 claude 一起說。
    assert_eq!(s.install(&sys), exit::BAD_INPUT);
    assert!(!s.file().exists());
    // 擋與 PATH 給了、claude 在 PATH 上，但還沒驗過。
    let gate = s.dir.join("gate");
    std::fs::create_dir_all(&gate).unwrap();
    s.opts.prepend = Some(gate.clone());
    let bin = s.dir.join("bin");
    let claude = fake_claude_version(&bin, "good", "2.1.352");
    s.places.path = Some(OsString::from(format!(
        "{}:relative:/usr/bin:{}:/bin",
        bin.display(),
        bin.display()
    )));
    assert_eq!(s.install(&sys), exit::BAD_INPUT);
    assert!(!s.file().exists(), "沒有驗過的版本也寫了服務檔");
    // 驗過了：寫服務檔。
    let db = s.opts.db.clone().unwrap();
    seed_passed(&Paths::for_db(&db), &claude, "2.1.352", 1);
    assert_eq!(s.install(&sys), exit::OK);
    let text = std::fs::read_to_string(s.file()).unwrap();
    assert!(
        text.lines().any(|l| l.starts_with("ExecStart=")
            && l.ends_with(&format!(
                r#" --ai claude --ai-path-prepend "{}""#,
                gate.display()
            ))),
        "{text}"
    );
    let want_path = format!("Environment=\"PATH={}:/usr/bin:/bin\"", bin.display());
    assert!(
        text.lines().any(|l| l == want_path),
        "要有 {want_path}：\n{text}"
    );
}

/// 同上，用編好的執行檔跑，看三種擋下各印什麼（印在錯誤輸出、一起印）。
#[test]
fn install_with_real_ai_says_each_refusal() {
    let (dir, db) = home("real-ai-cli");
    let run = dir.join("run");
    let (c, _, err) = service_env(
        &dir,
        Some(&run),
        "/nowhere",
        &strs(&install_args(
            &dir,
            &db,
            &["--name", "fmsvc-ai", "--runtime", "--ai", "claude"],
        )),
    );
    assert_eq!(c, code(exit::BAD_INPUT), "{err}");
    for want in [
        "--ai claude 要給 --ai-path-prepend <資料夾>",
        "找不到 claude",
    ] {
        assert!(err.contains(want), "少了「{want}」：{err}");
    }
    let bin = dir.join("bin");
    claude_fake::fake_claude_version(&bin, "good", "2.1.352");
    let gate = dir.join("gate");
    std::fs::create_dir_all(&gate).unwrap();
    let (c, _, err) = service_env(
        &dir,
        Some(&run),
        &format!("{}:/usr/bin:/bin", bin.display()),
        &strs(&install_args(
            &dir,
            &db,
            &[
                "--name",
                "fmsvc-ai",
                "--runtime",
                "--ai",
                "claude",
                "--ai-path-prepend",
                gate.to_str().unwrap(),
            ],
        )),
    );
    assert_eq!(c, code(exit::BAD_INPUT), "{err}");
    let want = format!(
        "還沒有驗過的 Claude Code：先跑 {} claude-check --candidate {} --db {} --ai-path-prepend {}（約 3 分鐘），過了再裝",
        env!("CARGO_BIN_EXE_foreman"),
        bin.join("claude").display(),
        db.display(),
        gate.display()
    );
    assert!(err.contains(&want), "要有「{want}」：{err}");
    assert!(!run.join("systemd/user/fmsvc-ai.service").exists());
}

/// 同 `service`，另給 PATH。
fn service_env(
    home: &Path,
    runtime_dir: Option<&Path>,
    path: &str,
    args: &[&str],
) -> (Option<i32>, String, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_foreman"));
    c.arg("service")
        .args(args)
        .env("FOREMAN_TEST_INSTALL", "1")
        .env("HOME", home)
        .env("PATH", path)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env_remove("XDG_DATA_HOME");
    match runtime_dir {
        Some(r) => c.env("XDG_RUNTIME_DIR", r),
        None => c.env_remove("XDG_RUNTIME_DIR"),
    };
    let out = c.output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// 開發版不裝成服務（裝起來之後任何程式都能說自己是你本人）：參數都對、測試開關沒設，結束碼 1、
/// 沒有服務檔、系統指令一次都沒叫。`systemctl` 換成假的，被叫到就留記號：檢查拿掉時也不會真的裝。
#[test]
fn a_dev_build_does_not_install_a_service() {
    let (dir, db) = home("dev-build");
    let (bin, called) = (dir.join("bin"), dir.join("called"));
    std::fs::create_dir_all(&bin).unwrap();
    worker_common::ready_script(
        &bin.join("systemctl"),
        &format!("echo \"$@\" >> '{}'\n", called.display()),
    );
    let args = install_args(&dir, &db, &["--runtime", "--name", "fmsvc-dev"]);
    let out = Command::new(env!("CARGO_BIN_EXE_foreman"))
        .arg("service")
        .args(&args)
        .env("HOME", &dir)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_RUNTIME_DIR", dir.join("run"))
        .env_remove("XDG_DATA_HOME")
        .env_remove("FOREMAN_TEST_INSTALL")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), code(exit::NOT_DONE), "{err}");
    assert!(err.contains("沒有照做：這是開發版"), "{err}");
    assert!(!called.exists(), "叫了系統指令");
    for file in ["run/systemd/user", "config/systemd/user"] {
        assert!(!dir.join(file).join("fmsvc-dev.service").exists(), "{file}");
    }
}

/// 直接起 `systemd-analyze` 的只准有 `analyze_verify` 那一處（它給暫存的 `XDG_RUNTIME_DIR`，見該函式）。
/// 掃 `crates/` 底下所有 `.rs`（各 crate 的 `src/`、`tests/` 與其他資料夾），去掉空白與換行再比字面（照 `only_one_place_runs_git.rs`）。
/// 要搜的字用 `concat!` 拆開寫，這支自己不會被數到。保護不到：程式名存在變數裡、經過 shell 的，
/// 以及字串後面沒緊接右括號的寫法（`"systemd-analyze".to_string()`、`OsStr::new("systemd-analyze")`、`r"systemd-analyze"`）——審查時看。
///
/// `web/tests/`、`scripts/` 的 `.mjs`、`.sh` 也掃：那裡只准 `batch-local.test.mjs` 一處（它一樣給自己的位置）。
/// 程式名後面緊接引號或右括號，或空白之後接英數字與半形符號的（`--user`、`$x`、`"$@"`、換行用的 `\`），都算直接起它；後面接中文的是說明，不算。
#[test]
fn systemd_analyze_runs_in_one_place() {
    fn files_of(kinds: &[&str], dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files_of(kinds, &path, out);
            } else if path
                .extension()
                .is_some_and(|e| kinds.iter().any(|k| e == *k))
            {
                out.push(path);
            }
        }
    }
    fn starts_it(after: &str) -> bool {
        let next = after.trim_start_matches([' ', '\t']);
        after.starts_with(['\'', '"', '`', ')'])
            || (next.len() < after.len() && next.starts_with(|c: char| c.is_ascii_graphic()))
    }
    // 兩種寫法都認：只寫程式名，或寫完整路徑（`…/systemd-analyze"`）。
    let needles = [
        concat!("Command::new(\"systemd-", "analyze\")"),
        concat!("/systemd-", "analyze\")"),
    ];
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    files_of(&["rs"], &repo.join("crates"), &mut files);
    let mut found = Vec::new();
    for file in &files {
        let text: String = std::fs::read_to_string(file)
            .unwrap()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let n: usize = needles.iter().map(|n| text.matches(n).count()).sum();
        if n > 0 {
            found.push((file.strip_prefix(&repo).unwrap().display().to_string(), n));
        }
    }
    let mut others = Vec::new();
    for dir in ["web/tests", "scripts"] {
        files_of(&["mjs", "sh"], &repo.join(dir), &mut others);
    }
    for file in &others {
        let text = std::fs::read_to_string(file).unwrap();
        let name = concat!("systemd-", "analyze");
        let n = text.split(name).skip(1).filter(|a| starts_it(a)).count();
        if n > 0 {
            found.push((file.strip_prefix(&repo).unwrap().display().to_string(), n));
        }
    }
    println!(
        "掃了 {} 個檔，直接起 systemd-analyze 的：{found:?}",
        files.len() + others.len()
    );
    assert_eq!(
        found,
        [
            ("crates/foreman/tests/service_unit.rs".to_string(), 1),
            ("web/tests/batch-local.test.mjs".to_string(), 1),
        ],
        "直接起 systemd-analyze 的地方多了：Rust 的改呼叫 service_unit.rs 的 analyze_verify，\
         網頁測試與腳本的照 batch-local.test.mjs 給它自己的 XDG_RUNTIME_DIR，不然會蓋掉系統的專線"
    );
}
