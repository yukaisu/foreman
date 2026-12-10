//! `foreman service` 不碰系統的那一半，加上兩列真的交給系統讀服務檔。
//!
//! 1. 服務檔內容（`unit_text`）：四個完整路徑、不重起的結束碼剛好是 `exit.rs` 的 2 和 3、上限、標記行與指紋。
//! 2. 路徑跳脫：空白、`%`、`$`、`\`、`"`、中文照 systemd 的規則寫；換行、不是 UTF-8 的拒絕。
//! 3. 參數、名字、裝之前的檢查（真的起編好的執行檔；`HOME`、`XDG_CONFIG_HOME`、`XDG_RUNTIME_DIR` 都指到暫存資料夾，
//!    每列都有至少一個錯，不會真的裝），幾種錯同時出現時的結束碼。
//! 4. 系統指令失敗後再問一次（`systemctl` 換成假扮的小腳本）。
//! 5. 碰系統的兩列：`systemd-analyze --user verify` 驗產出的檔；真的用 `--runtime` 那處起一個單位，
//!    `ExecStart` 換成把收到的參數寫進檔的小腳本，比對跟原本的路徑一字不差。要能用 `systemctl --user`，不略過。
//!
//! 保護不到：真的裝、被砍後系統起回來、拿掉（`service_install.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod worker_common;

use foreman::cmd_service::{
    Cmd, Owned, Systemctl, Unit, check_name, owned, parse, quote, quote_exe, unit_text,
};
use foreman::exit;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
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
        "RestartPreventExitStatus=2 3",
        "Restart=always",
        "RestartSec=1",
        "StartLimitIntervalSec=60",
        "StartLimitBurst=5",
        "Type=exec",
        "KillMode=mixed",
        "WantedBy=default.target",
    ] {
        assert!(lines.contains(&want), "少了 {want}：\n{text}");
    }
    assert_eq!(
        format!(
            "RestartPreventExitStatus={} {}",
            exit::BAD_INPUT,
            exit::BUSY
        ),
        "RestartPreventExitStatus=2 3"
    );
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
            ledger: "l".into(),
            tables: "t".into(),
            db: None,
            name: "foreman".to_string(),
            runtime: false,
        })
    );
    assert_eq!(
        parse(&os(&["remove", "--runtime", "--name", "x"])),
        Ok(Cmd::Remove {
            name: "x".to_string(),
            runtime: true,
        })
    );
    for (args, want) in [
        (vec![], vec!["service 後面要接 install 或 remove"]),
        (vec!["status"], vec!["給的是 status"]),
        (vec!["install"], vec!["要給 --ledger", "要給 --tables"]),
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
            vec![
                "--ledger 後面要接一個值",
                "--runtime 給了兩次",
                "要給 --ledger",
            ],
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
            && out.contains("systemctl --user disable --now fmsvc-none"),
        "{out}"
    );
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "[Service]\n");
}

/// 假扮 `systemctl` 的小腳本：`show` 印 `shown`，其他一律失敗。
fn fake_systemctl(dir: &Path, name: &str, shown: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nif [ \"$2\" = show ]; then printf '%s\\n' {shown}; exit 0; fi\necho 壞了 >&2\nexit 1\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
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
    assert!(enabled.start("x.service", false).is_err());
    // 叫不起來也走再問那段（再問一樣叫不起來，回錯、不回成功）。
    let nowhere = Systemctl::with_program(dir.join("no-such-systemctl"));
    let e = nowhere.enable("x.service", false).unwrap_err();
    assert!(e.contains("再問一次也問不到"), "{e}");
}

#[test]
fn systemd_analyze_accepts_the_unit() {
    let dir = temp_dir("service-unit-verify");
    let text = unit_text(&unit_at(&dir, Path::new(env!("CARGO_BIN_EXE_foreman"))));
    let file = dir.join("fmsvc-verify.service");
    std::fs::write(&file, &text).unwrap();
    let out = Command::new("systemd-analyze")
        .args(["--user", "verify"])
        .arg(&file)
        .output()
        .expect("要有 systemd-analyze");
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
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{}'\nexec sleep 60\n",
            got.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let u = unit_at(&dir, &script);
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
        || std::fs::read_to_string(&got).is_ok_and(|t| t.lines().count() == 7),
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
        ]
    );
    drop(placed);
}
