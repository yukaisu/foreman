//! `foreman note …`：記下的事（新面板〔還沒開成工作的事〕）給編輯器裡的 AI 用的指令。
//! 帶你一次看完一組（`discuss`）、劃掉（`drop`）、記成開成哪件工作（`open`）。記一句、拿回來在網頁做，這裡不做。
//!
//! 收不收只由資料檔那層判斷（`store/notes.rs`），誰下的收不收由 `inbox::door::Door` 判（工作裡的 AI 下的不收）；
//! 這裡只讀參數、挑字。劃掉、記開成哪件不用附使用者的原話：記下的事只是還沒決定的想法，劃錯了三天內在網頁拿得回來。
//!
//! 結束碼照 `cmd_job::code`：0 照做了、1 不收、2 參數或資料檔不對。

mod print;

use crate::cmd_job::{self, Ctx, open_reader, report, shell_word};
use crate::cmd_table::say;
use crate::exit;
use crate::inbox::door::Door;
use crate::inbox::wire::NoteAsk;
use crate::store::notes::{NoteDone, NoteRefusal};
use crate::store::{JobId, StoreError, codes};
use std::ffi::OsString;
use std::path::PathBuf;

/// `discuss` 印哪一組。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Which {
    All,
    Project(String),
    NoProject,
}

enum Cmd {
    Discuss(Which),
    Drop {
        note: i64,
        why: String,
    },
    /// `job` 是照打的字（`C1234` 或內部數字），讀資料檔時才換成編號。
    Open {
        note: i64,
        job: String,
    },
}

/// `args` 是 `note` 後面的參數。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let (cmd, flag) = match parse(args) {
        Ok(p) => p,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return exit::BAD_INPUT;
        }
    };
    let Some(db) = cmd_job::db_path(
        flag.as_deref(),
        std::env::var_os("XDG_DATA_HOME"),
        std::env::var_os("HOME"),
    ) else {
        eprintln!("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return exit::BAD_INPUT;
    };
    let ctx = Ctx { db, db_flag: flag };
    let (note, how, ask) = match cmd {
        Cmd::Discuss(which) => {
            return match print::discuss(&ctx, &which) {
                Ok(()) => exit::OK,
                Err(e) => report(&ctx, &e),
            };
        }
        Cmd::Drop { note, why } => {
            let how = "劃掉了（網頁三天內拿得回來）".to_string();
            (note, how, NoteAsk::Drop { note, why })
        }
        Cmd::Open { note, job } => match job_id(&ctx, &job) {
            Ok(Some(job)) => {
                let how = format!("記成開成 {}", ctx.name(job));
                (note, how, NoteAsk::Open { note, job })
            }
            Ok(None) => return refused(note, NoteRefusal::NoSuchJob),
            Err(e) => return report(&ctx, &e),
        },
    };
    // 先讀那一條的字：劃掉之後它就不在清單上了。
    let line = open_reader(&ctx.db)
        .ok()
        .flatten()
        .and_then(|r| r.note(note).ok().flatten())
        .map_or(String::new(), |n| format!("「{}」", print::short(&n)));
    let done = Door::open_existing(&ctx.db, cmd_job::clock()).and_then(|door| door.note(ask));
    match done {
        Ok(NoteDone::Done(_)) => {
            say(&format!("記好了：第 {note} 條{line}：{how}"));
            exit::OK
        }
        Ok(NoteDone::Refused(why)) => refused(note, why),
        Err(e) => report(&ctx, &e),
    }
}

fn refused(note: i64, why: NoteRefusal) -> u8 {
    say(&format!("沒有照做：第 {note} 條：{why}；什麼都沒改"));
    exit::NOT_DONE
}

/// 工作編號：`C1234` 或內部的數字。找不到那件是 `None`（由 `said` 照「沒有這件工作」印）。
fn job_id(ctx: &Ctx, text: &str) -> Result<Option<JobId>, StoreError> {
    if let Ok(id) = text.parse::<JobId>() {
        return Ok(Some(id));
    }
    let Some(code) = codes::parse(text) else {
        return Ok(None);
    };
    match open_reader(&ctx.db)? {
        Some(reader) => reader.job_of_code(code),
        None => Ok(None),
    }
}

/// 照貼就能跑的一整行開頭（到 `note`），有給 `--db` 就帶上。
fn command(ctx: &Ctx) -> String {
    let db = ctx.db_flag.as_ref().map_or(String::new(), |p| {
        format!(" --db {}", shell_word(&p.to_string_lossy()))
    });
    format!("{} note{db}", shell_word(&cmd_job::discuss::exe()))
}

/// 給了的旗標與它的值（`--no-project` 不帶值，是空字串），照給的順序。
type Flags = Vec<(String, OsString)>;

fn read_flags(args: &[OsString]) -> Result<(Flags, Vec<String>), String> {
    const FLAGS: [&str; 5] = ["--db", "--project", "--no-project", "--why", "--job"];
    let mut it = args.iter();
    let mut given: Flags = Vec::new();
    let mut rest: Vec<String> = Vec::new();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        if !text.starts_with("--") {
            rest.push(text);
            continue;
        }
        if !FLAGS.contains(&text.as_str()) {
            return Err(format!("note 不認得 {text}"));
        }
        if given.iter().any(|(k, _)| *k == text) {
            return Err(format!("{text} 給了兩次"));
        }
        let value = match text.as_str() {
            "--no-project" => OsString::new(),
            _ => it.next().cloned().ok_or(format!("{text} 後面要接一個值"))?,
        };
        given.push((text, value));
    }
    Ok((given, rest))
}

/// 每個子指令收哪些旗標（`--db` 都收）；沒有這個子指令就退回。
fn flags_of(sub: &str) -> Result<&'static [&'static str], String> {
    Ok(match sub {
        "discuss" => &["--project", "--no-project"],
        "drop" => &["--why"],
        "open" => &["--job"],
        _ => return Err(format!("note 沒有「{sub}」這個子指令")),
    })
}

/// 讀參數。每個旗標只准一次。
fn parse(args: &[OsString]) -> Result<(Cmd, Option<PathBuf>), String> {
    let (given, mut rest) = read_flags(args)?;
    let sub = if rest.is_empty() {
        String::new()
    } else {
        rest.remove(0)
    };
    let allowed = flags_of(&sub)?;
    if let Some((k, _)) = given
        .iter()
        .find(|(k, _)| k != "--db" && !allowed.contains(&k.as_str()))
    {
        return Err(format!("note {sub} 不收 {k}"));
    }
    let text = |k: &str| {
        given
            .iter()
            .find(|(g, _)| g == k)
            .map(|(_, v)| v.to_string_lossy().into_owned())
    };
    let note = || match rest.as_slice() {
        [one] => one
            .parse::<i64>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or(format!("「{one}」不是記下的事的號碼")),
        _ => Err(format!(
            "note {sub} 後面要接一個號碼（discuss 印的「第 N 條」）"
        )),
    };
    let cmd = match sub.as_str() {
        "discuss" => {
            if !rest.is_empty() {
                return Err("note discuss 後面不接東西".to_string());
            }
            Cmd::Discuss(match (text("--project"), text("--no-project")) {
                (Some(_), Some(_)) => {
                    return Err("--project 與 --no-project 只能給一個".to_string());
                }
                (Some(p), None) if p.trim().is_empty() => {
                    return Err("--project 是空白的；不分專案那組用 --no-project".to_string());
                }
                (Some(p), None) => Which::Project(p.trim().to_string()),
                (None, Some(_)) => Which::NoProject,
                (None, None) => Which::All,
            })
        }
        "drop" => {
            let why = text("--why")
                .map(|w| w.trim().to_string())
                .unwrap_or_default();
            if why.is_empty() {
                return Err("note drop 要用 --why 寫為什麼劃掉".to_string());
            }
            Cmd::Drop { note: note()?, why }
        }
        _ => Cmd::Open {
            note: note()?,
            job: text("--job").ok_or("note open 要用 --job 給開成哪件工作")?,
        },
    };
    Ok((cmd, text("--db").map(PathBuf::from)))
}
