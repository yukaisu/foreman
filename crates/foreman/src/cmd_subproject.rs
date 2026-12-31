//! `foreman subproject set <專案> <名字> [--scope <字>]… [--project <另一個專案>]… [--rest | --rest-ask]`：登記一個子專案，沒有就建、有就加。
//! `foreman subproject list`：每個專案有哪些子專案、各自怎麼分、幾件工作。只讀。
//! 規則在 `store/subproject.rs`；這裡只讀參數、印字。
//! 刻意沒有改名、刪除：登記錯了的字、整個專案、「其他都算這個」用 `set` 改給對的子專案；
//! 整個打錯拿登記前的備份換回來。

use crate::cmd_job::text::plain;
use crate::cmd_job::{self, Ctx, open_reader, shell_word};
use crate::cmd_table::say;
use crate::exit;
use crate::inbox::door::Door;
use crate::store::{StoreError, SubMoved, SubRest, SubprojectRow, SubprojectSet, Words};
use std::ffi::OsString;
use std::path::PathBuf;

/// 要做哪一種。
enum Cmd {
    List,
    Set(SubprojectSet),
}

/// `args` 是 `subproject` 後面的參數。回結束碼。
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
        Cmd::Set(act) => set(&ctx, act),
    }
}

/// 收集到的參數。
#[derive(Default)]
struct Got {
    db: Option<PathBuf>,
    scopes: Vec<Words>,
    projects: Vec<Words>,
    rest: Option<SubRest>,
    words: Vec<String>,
}

fn parse(args: &[OsString]) -> Result<(Cmd, Option<PathBuf>), String> {
    let mut got = Got::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let name = arg.to_string_lossy();
        // 忘了寫內容時，不把下一個旗標當成字登記進去。
        let mut value = || {
            let next = args.next();
            next.filter(|v| !v.to_string_lossy().starts_with("--"))
                .ok_or(format!("{name} 後面要接內容"))
        };
        match name.as_ref() {
            "--db" if got.db.is_none() => got.db = Some(PathBuf::from(value()?)),
            "--scope" => push_once(
                &mut got.scopes,
                word("--scope", &value()?.to_string_lossy())?,
            ),
            "--project" => push_once(
                &mut got.projects,
                word("--project", &value()?.to_string_lossy())?,
            ),
            "--rest" if got.rest.is_none() => got.rest = Some(SubRest::Plain),
            "--rest-ask" if got.rest.is_none() => got.rest = Some(SubRest::Ask),
            flag if flag.starts_with('-') => {
                return Err(format!(
                    "subproject 不收 {flag}，或寫了兩次（--rest 與 --rest-ask 只能寫一個）"
                ));
            }
            other => got.words.push(other.to_string()),
        }
    }
    let Got {
        db,
        scopes,
        projects,
        rest,
        words,
    } = got;
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let cmd = match words.as_slice() {
        ["list"] if scopes.is_empty() && projects.is_empty() && rest.is_none() => Cmd::List,
        ["set", project, name] => Cmd::Set(SubprojectSet {
            project: word("專案", project)?,
            name: word("子專案的名字", name)?,
            scopes,
            projects,
            rest,
        }),
        _ => {
            return Err("subproject 只收 list 與 set <專案> <名字> [--scope <字>]… [--project <另一個專案>]… [--rest | --rest-ask]".to_string());
        }
    };
    Ok((cmd, db))
}

/// 寫了兩次只算一次，印的才不會列兩次。
fn push_once(all: &mut Vec<Words>, one: Words) {
    if !all.contains(&one) {
        all.push(one);
    }
}

/// 一個名字或字：不能空白、不能換行（清單一條印一行）。
fn word(what: &str, said: &str) -> Result<Words, String> {
    if said.trim().contains(char::is_control) {
        return Err(format!("{what} 只能寫成一行"));
    }
    Words::new(said).ok_or(format!("{what} 不能是空白"))
}

/// 一行 `foreman subproject …` 指令；給了 `--db` 的跟著帶。
fn cmd(ctx: &Ctx, rest: &str) -> String {
    match &ctx.db_flag {
        Some(p) => format!(
            "foreman subproject {rest} --db {}",
            shell_word(&p.to_string_lossy())
        ),
        None => format!("foreman subproject {rest}"),
    }
}

fn set(ctx: &Ctx, act: SubprojectSet) -> u8 {
    if let Some(parent) = ctx.db.parent().filter(|p| !p.as_os_str().is_empty())
        && let Err(e) = crate::store::private::make_dir(parent)
    {
        eprintln!("建不了放資料檔的資料夾 {}：{e}", parent.display());
        return exit::BAD_INPUT;
    }
    let (project, name) = (plain(act.project.as_str()), plain(act.name.as_str()));
    let done =
        Door::open(&ctx.db, cmd_job::clock()).and_then(|door| door.set_subproject(act.clone()));
    let done = match done {
        Ok(done) => done,
        // 不知道寫了沒：再下一次也安全（同樣的再給一次是沒變）。
        Err(e @ StoreError::NoReply { .. }) => {
            eprintln!("{e}；先 {} 看一次再決定", cmd(ctx, "list"));
            return cmd_job::code(&e);
        }
        Err(e) => return cmd_job::report(ctx, &e),
    };
    let head = if done.new {
        "登記好了，新的子專案"
    } else {
        "登記好了"
    };
    say(&format!("{head}：{project}／{name}"));
    for m in &done.moved {
        say(&match m {
            SubMoved::Scope { word, was } => {
                format!("標題括號「{}」從「{}」改過來", plain(word), plain(was))
            }
            SubMoved::Rest { was } => format!("「其他都算這個」從「{}」改過來", plain(was)),
            SubMoved::Project { project, home, was } => format!(
                "整個 {} 從「{}／{}」改過來",
                plain(project),
                plain(home),
                plain(was)
            ),
        });
    }
    if !done.unheard.is_empty() {
        let all: Vec<String> = done.unheard.iter().map(|p| plain(p)).collect();
        say(&format!(
            "還沒有這個專案：{}。照樣登記了，檢查有沒有打錯",
            all.join("、")
        ));
    }
    exit::OK
}

/// 一個子專案怎麼分，給人看的一句。
fn rules(row: &SubprojectRow) -> String {
    let mut parts = Vec::new();
    let joined = |all: &[String]| -> String {
        let all: Vec<String> = all.iter().map(|w| plain(w)).collect();
        all.join("、")
    };
    if !row.scopes.is_empty() {
        parts.push(format!("標題括號：{}", joined(&row.scopes)));
    }
    if !row.projects.is_empty() {
        parts.push(format!("整個專案：{}", joined(&row.projects)));
    }
    match row.rest {
        Some(SubRest::Plain) => parts.push("其他都算這個".to_string()),
        Some(SubRest::Ask) => parts.push("其他都算這個（用指令開要自己選）".to_string()),
        None => {}
    }
    if parts.is_empty() {
        return "還沒有規則，只有挑的才算".to_string();
    }
    parts.join("；")
}

fn list(ctx: &Ctx) -> u8 {
    let read = open_reader(&ctx.db).and_then(|r| r.map_or(Ok(Vec::new()), |r| r.subprojects()));
    let rows = match read {
        Ok(rows) => rows,
        Err(e) => return cmd_job::report(ctx, &e),
    };
    if rows.is_empty() {
        say(&format!(
            "還沒登記過子專案。登記：{}",
            cmd(ctx, "set <專案> <名字> --scope <標題括號裡的字>")
        ));
        return exit::OK;
    }
    let mut last: Option<&str> = None;
    for row in &rows {
        if last != Some(row.project.as_str()) {
            say(&plain(&row.project));
            last = Some(&row.project);
        }
        say(&format!(
            "  {}　{}　{} 件",
            plain(&row.name),
            rules(row),
            row.jobs
        ));
    }
    exit::OK
}
