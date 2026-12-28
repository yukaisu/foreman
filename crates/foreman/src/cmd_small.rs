//! `foreman small list`：小事清單上還沒清掉的，與每件在哪一批、或在等什麼。只讀，不改任何東西。
//! 清單的規則在 `store/chores.rs`；這裡只讀參數、印字。

use crate::cmd_job::text::plain;
use crate::cmd_job::{self, Ctx, open_reader};
use crate::cmd_table::say;
use crate::exit;
use std::ffi::OsString;
use std::path::PathBuf;

/// `args` 是 `small` 後面的參數。回結束碼。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let words: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
    let words: Vec<&str> = words.iter().map(AsRef::as_ref).collect();
    let db_flag = match words.as_slice() {
        ["list"] => None,
        ["list", "--db", _] => Some(PathBuf::from(&args[2])),
        _ => {
            eprintln!("small 只收 list 與 --db <資料檔>\n{usage}");
            return exit::BAD_INPUT;
        }
    };
    let (data, home) = (std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"));
    let Some(db) = cmd_job::db_path(db_flag.as_deref(), data, home) else {
        eprintln!("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return exit::BAD_INPUT;
    };
    let ctx = Ctx { db, db_flag };
    let read =
        open_reader(&ctx.db).and_then(|r| r.map_or(Ok(Vec::new()), |r| r.chores(cmd_job::now())));
    let all = match read {
        Ok(all) => all,
        Err(e) => return cmd_job::report(&ctx, &e),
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
        let (what, status) = (plain(&c.what), plain(&c.status));
        say(&format!("  {} {what}　{}　{status}", c.id, c.from));
    }
    exit::OK
}
