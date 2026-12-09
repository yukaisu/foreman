//! 讀 `foreman job …` 的參數。不用現成的參數套件：它的錯誤訊息是英文、改不成中文。
//!
//! 規矩：旗標放在哪個位置都可以；每個旗標後面接一個值（`--seen 3`）；`--given` 可以給好幾次，
//! 其他旗標給兩次算打錯。打錯回一句中文，由呼叫的一方印用法、結束碼 2。

use crate::store::{JobId, Words};
use std::ffi::OsString;
use std::path::PathBuf;

/// 讀好的一個指令。`db` 是使用者用 `--db` 指定的資料檔，沒給是 `None`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    New {
        table: PathBuf,
        project: String,
        title: String,
        /// `--given 名字=值`，照給的順序；值還沒照表轉型別。
        given: Vec<(String, String)>,
        db: Option<PathBuf>,
    },
    Start {
        job: JobId,
        seen: i64,
        db: Option<PathBuf>,
    },
    Show {
        job: JobId,
        db: Option<PathBuf>,
    },
    List {
        db: Option<PathBuf>,
    },
    Approve {
        job: JobId,
        seen: i64,
        db: Option<PathBuf>,
    },
    Reject {
        job: JobId,
        seen: i64,
        /// 退回原因，前後空白拿掉後至少一個字。
        note: Words,
        db: Option<PathBuf>,
    },
}

/// 讀到的旗標與位置參數，還沒分是哪個指令。
#[derive(Default)]
struct Raw {
    positional: Vec<OsString>,
    db: Option<OsString>,
    project: Option<String>,
    title: Option<String>,
    seen: Option<String>,
    note: Option<String>,
    given: Vec<String>,
    /// 給了哪些旗標，照順序；拿來查這個指令收不收。
    flags: Vec<String>,
}

const FLAGS: [&str; 6] = [
    "--db",
    "--project",
    "--title",
    "--seen",
    "--given",
    "--note",
];

/// `args` 是 `job` 後面的參數（不含 `job` 本身）。
pub fn parse(args: &[OsString]) -> Result<Cmd, String> {
    let mut raw = read_flags(args)?;
    if raw.positional.is_empty() {
        return Err("job 後面要接一個指令，見下面的用法".to_string());
    }
    let sub = raw.positional.remove(0).to_string_lossy().into_owned();
    // 多給的旗標當打錯：默默丟掉的話，帶錯旗標的人以為生效了。
    let takes: &[&str] = match sub.as_str() {
        "new" => &["--db", "--project", "--title", "--given"],
        "start" | "approve" => &["--db", "--seen"],
        "reject" => &["--db", "--seen", "--note"],
        "show" | "list" => &["--db"],
        other => return Err(format!("job 底下沒有「{other}」這個指令")),
    };
    if let Some(extra) = raw.flags.iter().find(|f| !takes.contains(&f.as_str())) {
        return Err(format!("job {sub} 不收 {extra}"));
    }
    match sub.as_str() {
        "new" => {
            let [table] = take(raw.positional, "job new 後面要接一份步驟表的路徑")?;
            let mut seen_names: Vec<&str> = Vec::new();
            let mut given = Vec::new();
            for item in &raw.given {
                let Some((name, value)) = item.split_once('=') else {
                    return Err(format!("--given 要寫成 名字=值，收到「{item}」"));
                };
                if seen_names.contains(&name) {
                    return Err(format!("--given {name} 給了兩次"));
                }
                seen_names.push(name);
                given.push((name.to_string(), value.to_string()));
            }
            Ok(Cmd::New {
                table: PathBuf::from(table),
                project: raw.project.ok_or("job new 要給 --project <專案>")?,
                title: raw.title.ok_or("job new 要給 --title <標題>")?,
                given,
                db: raw.db.map(PathBuf::from),
            })
        }
        "start" | "approve" | "reject" => {
            let [job] = take(raw.positional, &format!("job {sub} 後面要接工作編號"))?;
            let job = job_id(&job)?;
            let seen = seen(raw.seen, &sub)?;
            let db = raw.db.map(PathBuf::from);
            Ok(match sub.as_str() {
                "start" => Cmd::Start { job, seen, db },
                "approve" => Cmd::Approve { job, seen, db },
                _ => Cmd::Reject {
                    job,
                    seen,
                    note: raw
                        .note
                        .as_deref()
                        .and_then(Words::new)
                        .ok_or("job reject 要給 --note <退回原因>，不能是空白")?,
                    db,
                },
            })
        }
        "list" => {
            if let Some(extra) = raw.positional.first() {
                let extra = extra.to_string_lossy();
                return Err(format!("job list 不收參數，收到「{extra}」"));
            }
            Ok(Cmd::List {
                db: raw.db.map(PathBuf::from),
            })
        }
        "show" => {
            let [job] = take(raw.positional, "job show 後面要接工作編號")?;
            Ok(Cmd::Show {
                job: job_id(&job)?,
                db: raw.db.map(PathBuf::from),
            })
        }
        other => Err(format!("job 底下沒有「{other}」這個指令")),
    }
}

fn read_flags(args: &[OsString]) -> Result<Raw, String> {
    let mut raw = Raw::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy();
        if !text.starts_with("--") {
            raw.positional.push(arg.clone());
            continue;
        }
        let flag = text.into_owned();
        // 先認旗標名、再吃值：不然 `--help` 會被說成「後面要接一個值」，指錯方向。
        if !FLAGS.contains(&flag.as_str()) {
            return Err(match flag.split_once('=') {
                Some((name, value)) if FLAGS.contains(&name) => {
                    let value = super::shell_word(value);
                    format!("{flag}：旗標跟值之間用空白隔開，寫成 {name} {value}")
                }
                _ => format!("不認得 {flag}"),
            });
        }
        raw.flags.push(flag.clone());
        let value = it
            .next()
            .ok_or(format!("{flag} 後面要接一個值"))?
            .to_os_string();
        let lossy = || value.to_string_lossy().into_owned();
        let twice = || format!("{flag} 給了兩次");
        match flag.as_str() {
            // 資料檔路徑不一定是 UTF-8，原樣留著。
            "--db" => once(&mut raw.db, value.clone()).ok_or_else(twice)?,
            "--project" => once(&mut raw.project, lossy()).ok_or_else(twice)?,
            "--title" => once(&mut raw.title, lossy()).ok_or_else(twice)?,
            "--seen" => once(&mut raw.seen, lossy()).ok_or_else(twice)?,
            "--note" => once(&mut raw.note, lossy()).ok_or_else(twice)?,
            "--given" => raw.given.push(lossy()),
            _ => return Err(format!("不認得 {flag}")),
        }
    }
    Ok(raw)
}

/// 放進還空著的格子；已經有值回 `None`。
fn once<T>(slot: &mut Option<T>, value: T) -> Option<()> {
    if slot.is_some() {
        return None;
    }
    *slot = Some(value);
    Some(())
}

/// 位置參數剛好要一個。
fn take(positional: Vec<OsString>, missing: &str) -> Result<[OsString; 1], String> {
    let n = positional.len();
    <[OsString; 1]>::try_from(positional).map_err(|_| match n {
        0 => missing.to_string(),
        _ => format!("多給了參數：只要一個，收到 {n} 個"),
    })
}

/// `--seen` 要給、要是正整數。
fn seen(raw: Option<String>, sub: &str) -> Result<i64, String> {
    let seen = raw.ok_or(format!(
        "job {sub} 要給 --seen <你看到的版本號>（job show 印的「第幾版」）"
    ))?;
    seen.parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or(format!("--seen 要是正整數，收到「{seen}」"))
}

fn job_id(raw: &OsString) -> Result<JobId, String> {
    let text = raw.to_string_lossy();
    text.parse::<JobId>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or(format!("工作編號要是正整數，收到「{text}」"))
}
