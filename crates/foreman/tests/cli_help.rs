//! 查用法：`--help`、`help` 只印該看的那一段、結束碼 0、不會真的做事；打錯時先寫錯在哪、只接那一段、結束碼 2。
//!
//! 邊界：真的起編好的執行檔，`HOME` 與資料檔都不指到使用者真的那份。該有哪些指令從 `USAGE` 算，不另抄一份。
//! 保護不到：總覽每一句寫得對不對（只驗每個指令都有一句）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::cli::USAGE;
use std::path::Path;
use std::process::Command;
use store_common::temp_dir;

/// 結束碼、標準輸出、錯誤輸出。
fn foreman(home: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
    cmd.args(args).env("HOME", home).env("XDG_DATA_HOME", home);
    cmd.env("FOREMAN_TEST_AS", "person");
    let o = cmd.output().unwrap();
    let text = |raw| String::from_utf8(raw).unwrap();
    (o.status.code(), text(o.stdout), text(o.stderr))
}

/// 查用法成功：結束碼 0、錯誤輸出是空的；回印出來的字。
fn help(args: &[&str]) -> String {
    let (code, out, err) = foreman(Path::new("/nonexistent"), args);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{args:?}：{out}");
    out
}

/// 每個「  foreman 」開頭的行，後面第 `n` 個字；連著重複的只留一個。
fn names(text: &str, n: usize) -> Vec<&str> {
    let lines = text.lines().filter_map(|l| l.strip_prefix("  foreman "));
    let mut all: Vec<&str> = lines.filter_map(|l| l.split_whitespace().nth(n)).collect();
    all.dedup();
    all
}

#[test]
fn the_overview_has_one_line_for_each_command() {
    let out = help(&["--help"]);
    assert_eq!(out, help(&["help"]));
    let mut want = names(USAGE, 0);
    let mut got = names(&out, 0);
    // 一個指令剛好一行，名字後面都有一句。
    let rows = out.lines().filter(|l| l.starts_with("  foreman "));
    let said = rows.filter(|l| l.split_whitespace().count() > 2).count();
    assert_eq!(said, got.len(), "{out}");
    want.sort_unstable();
    got.sort_unstable();
    want.dedup();
    assert_eq!(got, want);
}

#[test]
fn a_group_lists_names_and_a_command_prints_its_own_part() {
    let list = help(&["job", "--help"]);
    let jobs: String = (USAGE.lines().filter(|l| l.starts_with("  foreman job ")))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(names(&list, 1), names(&jobs, 1));
    assert_eq!(names(&list, 0), ["job"], "只列 job 底下的");
    assert_eq!(names(&list, 2).len(), names(&list, 1).len(), "{list}");
    assert!(
        list.contains("  foreman job new              開一件工作\n"),
        "{list}"
    );
    let new = help(&["job", "new", "--help"]);
    assert!(new.contains("[--moved-from <舊線代號>]") && new.contains("也不會關單"));
    assert!(!new.contains("foreman job start"), "{new}");
    // 兩段寫法的都印；資料檔預設放哪每次都接在最後。
    let hold = help(&["job", "hold-plan", "--help"]);
    assert_eq!(hold.matches("foreman job hold-plan").count(), 2, "{hold}");
    for text in [&list, &new, &hold] {
        assert!(text.ends_with("foreman/foreman.db\n"), "{text}");
    }
    // 沒有再分的、單獨打就能用的，直接印完整的。
    assert!(help(&["stats", "--help"]).contains("預設最近 4 週"));
    assert!(help(&["backup", "--help"]).contains("foreman backup put-back --from"));
}

#[test]
fn a_mistake_is_followed_by_that_commands_usage_only() {
    let home = temp_dir("cli-help-wrong");
    // 打的字、第一行、後面要有的、不能有的。
    let new = "foreman job new <步驟表";
    let no_job = "job 底下沒有「lsit」這個指令";
    let no_check = "table 底下沒有「chekc」這個指令";
    for (typed, first, has, not) in [
        (
            "job new t.toml --project p",
            "job new 要給 --title <標題>",
            new,
            "foreman job start",
        ),
        ("job lsit", no_job, "foreman job list ", "foreman run"),
        (
            "job lsit --help",
            no_job,
            "foreman job list ",
            "foreman run",
        ),
        (
            "table chekc",
            no_check,
            "foreman table check ",
            "foreman job",
        ),
        (
            "small drop 1",
            "small drop 要給 --why <為什麼不用做>",
            "foreman small drop <清單的號>",
            "foreman small list",
        ),
        ("jbo --help", "沒有「jbo」這個指令", "foreman job ", new),
        ("-h", "沒有「-h」這個指令", "foreman job ", new),
        ("help job", "help 後面不接別的", "foreman job ", new),
        ("", "foreman 後面要接一個指令", "foreman job ", new),
    ] {
        let (code, out, err) = foreman(&home, &typed.split_whitespace().collect::<Vec<_>>());
        assert_eq!((code, out.as_str()), (Some(2), ""), "{typed}：{err}");
        let head = format!("{first}\n用法：\n");
        assert!(err.starts_with(&head), "{typed}：{err}");
        assert!(err.contains(has) && !err.contains(not), "{typed}：{err}");
    }
}

/// 參數都給齊、拿掉 `--help` 就會做的指令：帶了只印用法，資料檔沒被建出來。
#[test]
fn help_never_runs_the_command() {
    let home = temp_dir("cli-help-no-run");
    let table = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tables/demo-gates.toml");
    let db = home.join("new.db");
    let (table, db_arg) = (table.to_str().unwrap(), db.to_str().unwrap());
    let new = [
        "job",
        "new",
        table,
        "--project",
        "p",
        "--title",
        "t",
        "--given",
        "extra=false",
        "--db",
        db_arg,
    ];
    let stage = ["stage", "init", "--db", db_arg];
    for (args, name) in [
        (&new[..], "foreman job new"),
        (&stage[..], "foreman stage init"),
    ] {
        // 放最後、放中間、接在要值的旗標後面都算。
        for at in [args.len(), 2, args.len() - 1] {
            let mut asked = args.to_vec();
            asked.insert(at, "--help");
            let (code, out, err) = foreman(&home, &asked);
            assert_eq!((code, err.as_str()), (Some(0), ""), "{asked:?}：{out}");
            assert_eq!(out.matches("  foreman ").count(), 1, "{asked:?}：{out}");
            assert!(out.contains(name) && !db.exists(), "{asked:?}：{out}");
        }
        let (code, out, err) = foreman(&home, args);
        assert!(
            code == Some(0) && db.exists(),
            "少了 --help 要真的做：{out}{err}"
        );
        std::fs::remove_file(&db).unwrap();
    }
}
