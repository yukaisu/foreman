//! `foreman subproject set／list` 整支跑起來：登記、改過來、不收的各印什麼、結束碼是幾、資料檔有沒有變；
//! 背景工作裡的 AI 下 `set` 被擋、下 `list` 照收。
//!
//! 邊界：真的起編好的執行檔，`HOME`、`XDG_DATA_HOME` 指到這支測試自己的暫存資料夾，資料檔一律用 `--db` 指過去；
//! 要先有的工作由測試自己開寫入那一支開。專案、子專案的名字都是編的。
//! 保護不到：分法本身與件數怎麼算（`subproject.rs`）；`job new` 與 `job show` 印的子專案（`cli_job.rs`）；
//! 擋背景 AI 的指令比對規則本身（`guard_control.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::NewJob;
use foreman::store::writer::Writer;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use store_common::{clock, dump, new_job, temp_dir};

struct Out {
    code: Option<i32>,
    out: String,
    err: String,
}

/// 一支測試的場地：暫存資料夾當 HOME 與 XDG_DATA_HOME，資料檔一律用 `--db` 指到 `db`。
struct Site {
    dir: PathBuf,
    db: PathBuf,
}

fn site(test: &str) -> Site {
    let dir = temp_dir(&format!("cli-subproject-{test}"));
    let db = dir.join("data/foreman.db");
    Site { dir, db }
}

impl Site {
    /// 起執行檔；`who` 給了就照它設開發版的「當成誰」開關（`person`、`editor`、`job`）。
    fn run_by(&self, who: Option<&str>, args: &[&str]) -> Out {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_foreman"));
        cmd.args(args)
            .arg("--db")
            .arg(&self.db)
            .env("HOME", &self.dir)
            .env("XDG_DATA_HOME", &self.dir);
        if let Some(who) = who {
            cmd.env("FOREMAN_TEST_AS", who);
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let o = cmd.spawn().unwrap().wait_with_output().unwrap();
        Out {
            code: o.status.code(),
            out: String::from_utf8(o.stdout).unwrap(),
            err: String::from_utf8(o.stderr).unwrap(),
        }
    }

    /// 跑一道、結束碼要是 `code`，回標準輸出。
    fn run(&self, args: &[&str], code: i32) -> String {
        let o = self.run_by(None, args);
        assert_eq!(o.code, Some(code), "{args:?}：{}{}", o.out, o.err);
        o.out
    }

    fn set(&self, args: &[&str]) -> String {
        self.run(&[&["subproject", "set"], args].concat(), 0)
    }

    /// 在這些專案各開一件工作，專案就不算「沒聽過」。
    fn open_in(&self, projects: &[&str]) {
        std::fs::create_dir_all(self.db.parent().unwrap()).unwrap();
        let w = Writer::open(&self.db, clock()).unwrap();
        for p in projects {
            let new = NewJob {
                project: (*p).to_string(),
                ..new_job("先開的")
            };
            w.handle().open_job(new).unwrap();
        }
    }
}

/// 建、加、字改過來、「其他都算這個」改過來、整個專案從別的專案改過來，各印一句；`list` 照專案分段、子專案縮兩格、附件數。
#[test]
fn set_builds_adds_and_says_what_moved() {
    let p = site("set");
    let db = p.db.display().to_string();
    assert_eq!(
        p.run(&["subproject", "list"], 0),
        format!(
            "還沒登記過子專案。登記：foreman subproject set <專案> <名字> --scope <標題括號裡的字> --db {db}\n"
        )
    );
    p.open_in(&["shop", "tools", "lab"]);

    assert_eq!(
        p.set(&["shop", "admin", "--scope", "admin"]),
        "登記好了，新的子專案：shop／admin\n"
    );
    // 同一個寫兩次只算一次。
    assert_eq!(
        p.set(&["shop", "admin", "--scope", "admin-*", "--scope", "admin-*"]),
        "登記好了：shop／admin\n"
    );
    assert_eq!(
        p.set(&["shop", "back", "--scope", "admin"]),
        "登記好了，新的子專案：shop／back\n標題括號「admin」從「admin」改過來\n"
    );
    assert_eq!(
        p.set(&["shop", "main", "--rest"]),
        "登記好了，新的子專案：shop／main\n"
    );
    assert_eq!(
        p.set(&["shop", "back", "--rest-ask"]),
        "登記好了：shop／back\n「其他都算這個」從「main」改過來\n"
    );
    assert_eq!(
        p.set(&["shop", "admin", "--project", "tools"]),
        "登記好了：shop／admin\n"
    );
    assert_eq!(
        p.set(&["lab", "x", "--project", "tools"]),
        "登記好了，新的子專案：lab／x\n整個 tools 從「shop／admin」改過來\n"
    );
    // 同一份再給一次是沒變：不印改過來。
    assert_eq!(
        p.set(&["lab", "x", "--project", "tools"]),
        "登記好了：lab／x\n"
    );

    // 第 1 件 shop 沒括號，算「其他都算這個」的 back；第 2 件 tools 整個算 lab 的 x；第 3 件 lab 沒登記規則對不到。
    assert_eq!(
        p.run(&["subproject", "list"], 0),
        "lab\n  x　整個專案：tools　1 件\n\
         shop\n  admin　標題括號：admin-*　0 件\n\
         \x20 back　標題括號：admin；其他都算這個（用指令開要自己選）　1 件\n\
         \x20 main　還沒有規則，只有挑的才算　0 件\n"
    );
}

/// 不收的都結束碼 1、印原因，資料檔沒變；沒聽過的專案照收、提醒檢查有沒有打錯。
#[test]
fn set_refuses_what_cannot_be_registered() {
    let p = site("refuse");
    p.open_in(&["shop", "tools", "lab"]);
    p.set(&["shop", "admin", "--scope", "admin", "--project", "tools"]);
    p.set(&["lab", "x", "--scope", "x"]);
    let before = dump(&p.db);
    for (args, want) in [
        (
            &["shop", "admin", "--scope", "ad*min"][..],
            "沒有照做：「ad*min」的 * 只能放在結尾、寫一個",
        ),
        (
            &["shop", "admin", "--scope", "*"],
            "沒有照做：只寫 * 等於什麼字都算，標題都沒對到的改用 --rest",
        ),
        (
            &["shop", "admin", "--project", "shop"],
            "沒有照做：--project 不能寫「shop」自己",
        ),
        // 成串：tools 已經整個算 shop 的，不能自己再分。
        (
            &["tools", "y", "--scope", "y"],
            "沒有照做：「tools」整個算「shop」的子專案，不能自己再分",
        ),
        // 成串：lab 自己有子專案，不能整個算 shop 的。
        (
            &["shop", "admin", "--project", "lab"],
            "沒有照做：「lab」自己登記了子專案，不能整個算「shop」的",
        ),
        // 成圈：shop 涵蓋 tools，tools 不能反過來涵蓋 shop。
        (
            &["tools", "y", "--project", "shop"],
            "沒有照做：「tools」整個算「shop」的子專案，不能自己再分",
        ),
        (
            &["不分專案", "admin", "--scope", "admin"],
            "沒有照做：「不分專案」不是專案，沒有子專案",
        ),
        (
            &["shop", "admin", "--project", "不分專案"],
            "沒有照做：「不分專案」不是專案，不能整個算進來",
        ),
    ] {
        let o = p.run_by(None, &[&["subproject", "set"], args].concat());
        assert_eq!(o.code, Some(1), "{args:?}：{}{}", o.out, o.err);
        assert_eq!(o.out, format!("{want}\n"), "{args:?}");
        assert_eq!(dump(&p.db), before, "{args:?} 不收卻寫了東西");
    }
    // 參數寫錯：結束碼 2，什麼都沒寫。
    for args in [
        &["shop"][..],
        &["shop", "admin", "--scope"],
        &["shop", "admin", "--rest", "--rest-ask"],
        &["shop", "  "],
    ] {
        let o = p.run_by(None, &[&["subproject", "set"], args].concat());
        assert_eq!(o.code, Some(2), "{args:?}：{}{}", o.out, o.err);
    }
    assert_eq!(dump(&p.db), before, "參數寫錯卻寫了東西");

    assert_eq!(
        p.set(&["newshop", "web", "--scope", "web", "--project", "far"]),
        "登記好了，新的子專案：newshop／web\n還沒有這個專案：newshop、far。照樣登記了，檢查有沒有打錯\n"
    );
}

/// 背景工作裡的 AI 下 `set` 被擋、什麼都沒寫；下 `list` 照收。編輯器裡的 AI 能登記。
#[test]
fn a_job_cannot_register_but_can_list() {
    let p = site("who");
    p.open_in(&["shop"]);
    let o = p.run_by(
        Some("editor"),
        &["subproject", "set", "shop", "admin", "--scope", "admin"],
    );
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    let before = dump(&p.db);
    let o = p.run_by(
        Some("job"),
        &["subproject", "set", "shop", "back", "--scope", "back"],
    );
    assert_ne!(o.code, Some(0), "工作裡的 AI 登記得了：{}", o.out);
    assert_eq!(dump(&p.db), before, "不收卻寫了");
    let o = p.run_by(Some("job"), &["subproject", "list"]);
    assert_eq!(o.code, Some(0), "{}{}", o.out, o.err);
    assert_eq!(o.out, "shop\n  admin　標題括號：admin　0 件\n");
}
