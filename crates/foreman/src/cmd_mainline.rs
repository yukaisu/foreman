//! `foreman mainline set <名字> [--project <專案>]… [--old <舊看板代號>=<原本的名字>]…`：登記一條主線，沒有就建、有就加。
//! `foreman mainline list`：每條主線有哪些專案、舊看板代號、幾件工作，最後列主線空白與名單外的工作。只讀。
//! `foreman mainline settled <主線>`：這條主線現在定過的事（舊名字、舊代號也認），與現在沒有定案、以前有過的主題。只讀。
//! 規則在 `store/mainline.rs`；這裡只讀參數、印字。
//! 刻意沒有改名、刪除：名字寫進了每件工作，改名要連工作一起改；打錯了拿登記前的備份換回來。

use crate::cmd_job::text::plain;
use crate::cmd_job::{self, Ctx, open_reader};
use crate::cmd_table::say;
use crate::exit;
use crate::inbox::door::Door;
use crate::store::codes::label;
use crate::store::sorted::short_quote;
use crate::store::{MainFact, MainSettled, MainlineSet, OffLine, StoreError, Words};
use std::ffi::OsString;
use std::path::PathBuf;

/// 要做哪一種。
enum Cmd {
    List,
    Set(MainlineSet),
    Settled(Words),
}

/// `args` 是 `mainline` 後面的參數。回結束碼。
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
        Cmd::Settled(name) => settled(&ctx, name.as_str()),
    }
}

fn parse(args: &[OsString]) -> Result<(Cmd, Option<PathBuf>), String> {
    let (mut db, mut projects, mut olds, mut rest) = (None, Vec::new(), Vec::new(), Vec::new());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let name = arg.to_string_lossy();
        // 忘了寫內容時，不把下一個旗標當成名字登記進去。
        let mut value = || {
            let next = args.next();
            next.filter(|v| !v.to_string_lossy().starts_with("--"))
                .ok_or(format!("{name} 後面要接內容"))
        };
        match name.as_ref() {
            "--db" if db.is_none() => db = Some(PathBuf::from(value()?)),
            "--project" => {
                let project = word("--project", &value()?.to_string_lossy())?;
                // 寫了兩次只算一次，印的才不會列兩次。
                if !projects.contains(&project) {
                    projects.push(project);
                }
            }
            "--old" => {
                let said = value()?.to_string_lossy();
                let (code, label) = said.split_once('=').ok_or(format!(
                    "--old 要寫成 <舊看板代號>=<原本的名字>，寫的是「{said}」"
                ))?;
                olds.push((word("--old 的代號", code)?, word("--old 的名字", label)?));
            }
            flag if flag.starts_with('-') => {
                return Err(format!("mainline 不收 {flag}，或寫了兩次"));
            }
            other => rest.push(other.to_string()),
        }
    }
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let cmd = match rest.as_slice() {
        ["list"] if projects.is_empty() && olds.is_empty() => Cmd::List,
        ["settled", name] if projects.is_empty() && olds.is_empty() => {
            Cmd::Settled(word("主線的名字", name)?)
        }
        ["set", name] => Cmd::Set(MainlineSet {
            name: word("主線的名字", name)?,
            projects,
            olds,
        }),
        _ => {
            return Err(
                "mainline 只收 list、settled <主線> 與 set <名字> [--project <專案>]… [--old <舊看板代號>=<原本的名字>]…"
                    .to_string(),
            );
        }
    };
    Ok((cmd, db))
}

/// 一個名字：不能空白、不能換行（清單一條印一行）。
fn word(what: &str, said: &str) -> Result<Words, String> {
    if said.trim().contains(char::is_control) {
        return Err(format!("{what} 只能寫成一行"));
    }
    Words::new(said).ok_or(format!("{what} 不能是空白"))
}

fn set(ctx: &Ctx, act: MainlineSet) -> u8 {
    if let Some(parent) = ctx.db.parent().filter(|p| !p.as_os_str().is_empty())
        && let Err(e) = crate::store::private::make_dir(parent)
    {
        eprintln!("建不了放資料檔的資料夾 {}：{e}", parent.display());
        return exit::BAD_INPUT;
    }
    let name = plain(act.name.as_str());
    let done =
        Door::open(&ctx.db, cmd_job::clock()).and_then(|door| door.set_mainline(act.clone()));
    let done = match done {
        Ok(done) => done,
        // 不知道寫了沒：再下一次也安全（同一條重給是沒變）。
        Err(e @ StoreError::NoReply { .. }) => {
            eprintln!("{e}；先 {} 看一次再決定", ctx.mainline_cmd("list"));
            return cmd_job::code(&e);
        }
        Err(e) => return cmd_job::report(ctx, &e),
    };
    let head = if done.new {
        "登記好了，新的一條"
    } else {
        "登記好了"
    };
    let projects = joined(act.projects.iter().map(Words::as_str));
    say(&format!(
        "{head}：{name}{}",
        projects.map_or(String::new(), |p| format!("，{p} 沒寫主線的新工作都掛這條"))
    ));
    for (project, was) in &done.moved {
        say(&format!("{} 從「{}」改過來", plain(project), plain(was)));
    }
    if let Some(all) = joined(done.unheard.iter().map(String::as_str)) {
        say(&format!(
            "還沒有這個專案：{all}。照樣登記了，檢查有沒有打錯"
        ));
    }
    let filled: Vec<String> = (done.filled.iter())
        .map(|f| label(f.job, f.code.as_deref()))
        .collect();
    if let Some(all) = joined(filled.iter().map(String::as_str)) {
        say(&format!("補上主線 {} 件：{all}", filled.len()));
    }
    let skipped: Vec<String> = (done.skipped.iter())
        .map(|(job, code)| label(*job, code.as_deref()))
        .collect();
    if let Some(all) = joined(skipped.iter().map(String::as_str)) {
        say(&format!(
            "存的狀態讀不出來、沒補：{all}。先到面板處理，再登記同一條一次就會補上"
        ));
    }
    exit::OK
}

/// 用「、」接起來；沒有就是 `None`。
fn joined<'a>(all: impl Iterator<Item = &'a str>) -> Option<String> {
    let all: Vec<String> = all.map(plain).collect();
    (!all.is_empty()).then(|| all.join("、"))
}

fn list(ctx: &Ctx) -> u8 {
    let read =
        open_reader(&ctx.db).and_then(|r| r.map_or(Ok(Default::default()), |r| r.mainlines()));
    let (rows, off) = match read {
        Ok(got) => got,
        Err(e) => return cmd_job::report(ctx, &e),
    };
    if rows.is_empty() {
        say(&format!(
            "還沒登記過主線，開工作時不查。登記：{}",
            ctx.mainline_cmd("set <名字> --project <專案>")
        ));
        return exit::OK;
    }
    for row in &rows {
        let projects = joined(row.projects.iter().map(String::as_str));
        let olds = (row.line.olds.iter()).map(|(code, label)| format!("{code} {label}"));
        let olds: Vec<String> = olds.collect();
        let olds = joined(olds.iter().map(String::as_str));
        say(&format!(
            "{}　專案：{}　舊看板：{}　{} 件",
            plain(&row.line.name),
            projects.as_deref().unwrap_or("沒有"),
            olds.as_deref().unwrap_or("沒有"),
            row.jobs
        ));
    }
    let id = |o: &OffLine| label(o.job, o.code.as_deref());
    let blank: Vec<String> = off.iter().filter(|o| o.said.is_none()).map(id).collect();
    if !blank.is_empty() {
        say(&format!("沒寫主線的工作：{}", blank.join("、")));
    }
    let odd = off.iter().filter_map(|o| {
        let said = o.said.as_ref()?;
        Some(format!("{}（{}）", id(o), plain(said)))
    });
    let odd: Vec<String> = odd.collect();
    if !odd.is_empty() {
        say(&format!("寫的主線不在上面的工作：{}", odd.join("、")));
    }
    exit::OK
}

fn settled(ctx: &Ctx, said: &str) -> u8 {
    let read = open_reader(&ctx.db).and_then(|r| r.map(|r| r.mainline_settled(said)).transpose());
    let found = match read {
        Ok(found) => found,
        Err(e) => return cmd_job::report(ctx, &e),
    };
    let name = plain(said);
    let Some(found) = found else {
        say(&format!("主線「{name}」還沒有定過的事。"));
        return exit::OK;
    };
    if found.now.is_empty() && found.gone.is_empty() {
        if !found.listed {
            say(&format!(
                "沒有「{name}」這條主線：{} 看有哪些",
                ctx.mainline_cmd("list")
            ));
            return exit::NOT_DONE;
        }
        say(&format!("主線「{}」還沒有定過的事。", plain(&found.name)));
        return exit::OK;
    }
    settled_lines(&found).iter().for_each(|l| say(l));
    exit::OK
}

/// 一條主線定過的事印成幾行：每個主題一段，最後是現在沒有定案的主題。
fn settled_lines(found: &MainSettled) -> Vec<String> {
    let mut head = format!("主線「{}」", plain(&found.name));
    if !found.listed {
        head.push_str("（不在登記的清單裡）");
    }
    let mut out = vec![match found.now.len() {
        0 => format!("{head}現在沒有定過的事。"),
        n => format!("{head}定過的事，{n} 個主題："),
    }];
    for f in &found.now {
        out.push(format!("{}：{}", plain(&f.topic), plain(&f.body)));
        out.push(format!("  {}", where_said(f)));
        match f.olds.as_slice() {
            [] => {}
            [one] => out.push(format!("  換掉過 1 次：{}", plain(&one.shown()))),
            many => {
                out.push(format!("  換掉過 {} 次：", many.len()));
                out.extend(many.iter().map(|o| format!("    {}", plain(&o.shown()))));
            }
        }
    }
    if !found.gone.is_empty() {
        out.push("現在沒有定案的主題（以前有過，後來他改口了）：".to_string());
        for f in &found.gone {
            out.push(format!(
                "  {}：以前是 {}",
                plain(&f.topic),
                plain(&f.shown())
            ));
        }
    }
    out
}

/// 「12/29，C1090，他說「…」「…」」；從舊看板抄來的寫「11/16，舊看板 T12，出處：…」（出處照原文，沒寫日期印「日期沒寫」）。
fn where_said(f: &MainFact) -> String {
    let (at, by) = (f.day(), f.by());
    if let Some(source) = f.source.as_deref() {
        return match plain(source).trim() {
            "" => format!("{at}，{by}，出處沒寫"),
            s => format!("{at}，{by}，出處：{s}"),
        };
    }
    let quotes: Vec<String> = (f.said.iter())
        .map(|(q, _)| format!("「{}」", short_quote(q)))
        .collect();
    match quotes.is_empty() {
        true => format!("{at}，{by}"),
        false => format!("{at}，{by}，他說{}", quotes.concat()),
    }
}
