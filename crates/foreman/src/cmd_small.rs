//! `foreman small list`：小事清單上還沒清掉的，與每件在哪一批、或在等什麼。只讀，不改任何東西。
//! `foreman small drop <清單的號> --why <為什麼不用做>`：從清單拿掉一件。在一批裡的不收。
//! 清單的規則在 `store/chores.rs`；這裡只讀參數、印字。

use crate::cmd_job::text::{plain, with_fix};
use crate::cmd_job::{self, Ctx, open_reader};
use crate::cmd_table::say;
use crate::exit;
use crate::inbox::door::Door;
use crate::store::{StoreError, Words};
use std::ffi::OsString;
use std::path::PathBuf;

/// 要做哪一種。
enum Cmd {
    List,
    Drop { chore: i64, why: Words },
}

/// `args` 是 `small` 後面的參數。回結束碼。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let (cmd, db_flag) = match parse(args) {
        Ok(got) => got,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return exit::BAD_INPUT;
        }
    };
    let (data, home) = (std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"));
    let Some(db) = cmd_job::db_path(db_flag.as_deref(), data, home) else {
        eprintln!("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return exit::BAD_INPUT;
    };
    let ctx = Ctx { db, db_flag };
    match cmd {
        Cmd::List => list(&ctx),
        Cmd::Drop { chore, why } => drop_one(&ctx, chore, why),
    }
}

fn parse(args: &[OsString]) -> Result<(Cmd, Option<PathBuf>), String> {
    let (mut db, mut why, mut rest) = (None, None, Vec::new());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let name = arg.to_string_lossy();
        let mut value = || args.next().ok_or(format!("{name} 後面要接內容"));
        match name.as_ref() {
            "--db" if db.is_none() => db = Some(PathBuf::from(value()?)),
            "--why" if why.is_none() => why = Some(value()?.to_string_lossy().into_owned()),
            flag if flag.starts_with('-') => return Err(format!("small 不收 {flag}，或寫了兩次")),
            word => rest.push(word.to_string()),
        }
    }
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let cmd = match (rest.as_slice(), why) {
        (["list"], None) => Cmd::List,
        (["drop", chore], why) => Cmd::Drop {
            chore: (chore.parse().ok())
                .filter(|n| *n > 0)
                .ok_or(format!("清單的號要是正整數，寫的是「{chore}」"))?,
            why: (why.as_deref().and_then(Words::new))
                .ok_or("small drop 要給 --why <為什麼不用做>")?,
        },
        _ => return Err("small 只收 list 與 drop <清單的號> --why <為什麼不用做>".to_string()),
    };
    Ok((cmd, db))
}

fn drop_one(ctx: &Ctx, chore: i64, why: Words) -> u8 {
    let done =
        Door::open_existing(&ctx.db, cmd_job::clock()).and_then(|door| door.small_drop(chore, why));
    match done {
        Ok(d) => {
            say(&format!(
                "拿掉了：清單 {}「{}」（{} 碰到的）",
                d.chore,
                plain(&d.what),
                d.from
            ));
            exit::OK
        }
        // 不知道寫了沒：叫人看清單，不是找剛開的工作。再下一次也安全（拿掉過的不收）。
        Err(e @ StoreError::NoReply { .. }) => {
            eprintln!("{e}；先 foreman small list 看一次再決定");
            cmd_job::code(&e)
        }
        Err(e) => cmd_job::report(ctx, &e),
    }
}

fn list(ctx: &Ctx) -> u8 {
    let read =
        open_reader(&ctx.db).and_then(|r| r.map_or(Ok(Vec::new()), |r| r.chores(cmd_job::now())));
    let all = match read {
        Ok(all) => all,
        Err(e) => return cmd_job::report(ctx, &e),
    };
    if all.is_empty() {
        say("小事清單是空的");
    }
    let mut project = "";
    for c in &all {
        if c.project != project {
            project = &c.project;
            say(&plain(project));
        }
        let (what, status) = (plain(&c.what), with_fix(ctx, &c.project, &c.status));
        say(&format!("  {} {what}　{}　{status}", c.id, c.from));
    }
    exit::OK
}
