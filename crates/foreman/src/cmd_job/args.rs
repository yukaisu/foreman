//! 讀 `foreman job …` 的參數。不用現成的參數套件：它的錯誤訊息是英文、改不成中文。
//!
//! 規矩：旗標放在哪個位置都可以；除了 `--now`，每個旗標後面接一個值（`--seen 3`）；`--now` 不接值，
//! 寫成 `--now=…` 算打錯；`--given` 可以給好幾次，其他旗標給兩次算打錯。打錯回一句中文，由呼叫的一方印用法、結束碼 2。

use crate::store::{JobId, Words};
use std::ffi::OsString;
use std::path::PathBuf;

/// 讀好的一個指令。`db` 是使用者用 `--db` 指定的資料檔，沒給是 `None`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    New {
        cmd: NewCmd,
        db: Option<PathBuf>,
    },
    Start {
        job: JobId,
        seen: i64,
        db: Option<PathBuf>,
    },
    Drop {
        job: JobId,
        seen: i64,
        /// 還沒擋空白（交給 `Words`）。
        reason: String,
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

/// `job new` 讀好的參數。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewCmd {
    pub table: PathBuf,
    pub project: String,
    pub title: String,
    /// `--given 名字=值`，照給的順序；值還沒照表轉型別。
    pub given: Vec<(String, String)>,
    /// `--stream <主線>`；還沒擋空白（交給開工作那一層的 `Words`）。
    pub stream: Option<String>,
    /// `--moved-from <舊線代號>`；還沒擋空白（同 `stream`）。
    pub moved_from: Option<String>,
    /// 有給 `--now`：開好直接放本週並開始。
    pub now: bool,
}

/// 讀到的旗標與位置參數，還沒分是哪個指令。
#[derive(Default)]
struct Raw {
    positional: Vec<OsString>,
    db: Option<OsString>,
    project: Option<String>,
    title: Option<String>,
    seen: Option<String>,
    stream: Option<String>,
    reason: Option<String>,
    note: Option<String>,
    moved_from: Option<String>,
    /// `--now` 給了沒（不接值）。
    now: Option<()>,
    given: Vec<String>,
    /// 給了哪些旗標，照順序；拿來查這個指令收不收。
    flags: Vec<String>,
}

/// 不接值的旗標。
const SWITCHES: [&str; 1] = ["--now"];

/// 後面接一個值的旗標。
const FLAGS: [&str; 9] = [
    "--db",
    "--project",
    "--title",
    "--seen",
    "--given",
    "--stream",
    "--reason",
    "--note",
    "--moved-from",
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
        "new" => &[
            "--db",
            "--project",
            "--title",
            "--given",
            "--stream",
            "--moved-from",
            "--now",
        ],
        "start" | "approve" => &["--db", "--seen"],
        "reject" => &["--db", "--seen", "--note"],
        "drop" => &["--db", "--seen", "--reason"],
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
                cmd: NewCmd {
                    table: PathBuf::from(table),
                    project: raw.project.ok_or("job new 要給 --project <專案>")?,
                    title: raw.title.ok_or("job new 要給 --title <標題>")?,
                    given,
                    stream: raw.stream,
                    moved_from: raw.moved_from,
                    now: raw.now.is_some(),
                },
                db: raw.db.map(PathBuf::from),
            })
        }
        "start" => {
            let [job] = take(raw.positional, "job start 後面要接工作編號")?;
            Ok(Cmd::Start {
                job: job_id(&job)?,
                seen: seen(raw.seen, "job start")?,
                db: raw.db.map(PathBuf::from),
            })
        }
        "drop" => {
            let [job] = take(raw.positional, "job drop 後面要接工作編號")?;
            Ok(Cmd::Drop {
                job: job_id(&job)?,
                seen: seen(raw.seen, "job drop")?,
                reason: raw.reason.ok_or("job drop 要給 --reason <為什麼不做了>")?,
                db: raw.db.map(PathBuf::from),
            })
        }
        "approve" => {
            let [job] = take(raw.positional, "job approve 後面要接工作編號")?;
            Ok(Cmd::Approve {
                job: job_id(&job)?,
                seen: seen(raw.seen, "job approve")?,
                db: raw.db.map(PathBuf::from),
            })
        }
        "reject" => {
            let [job] = take(raw.positional, "job reject 後面要接工作編號")?;
            Ok(Cmd::Reject {
                job: job_id(&job)?,
                seen: seen(raw.seen, "job reject")?,
                note: raw
                    .note
                    .as_deref()
                    .and_then(Words::new)
                    .ok_or("job reject 要給 --note <退回原因>，不能是空白")?,
                db: raw.db.map(PathBuf::from),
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
        // 不接值的旗標先認：它不在 FLAGS 裡，放後面會被說成不認得。
        if SWITCHES.contains(&flag.as_str()) {
            raw.flags.push(flag.clone());
            once(&mut raw.now, ()).ok_or_else(|| format!("{flag} 給了兩次"))?;
            continue;
        }
        // 先認旗標名、再吃值：不然 `--help` 會被說成「後面要接一個值」，指錯方向。
        if !FLAGS.contains(&flag.as_str()) {
            return Err(match flag.split_once('=') {
                Some((name, _)) if SWITCHES.contains(&name) => {
                    format!("{name} 不接值，只寫 {name}")
                }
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
        // 值剛好是另一個旗標名（`--moved-from --now`）多半是漏給值：照收的話，後面那個旗標會被悄悄吞掉。
        if let Some(name) = value
            .to_str()
            .filter(|v| FLAGS.contains(v) || SWITCHES.contains(v))
        {
            return Err(format!("{flag} 後面要接一個值，收到的 {name} 是旗標"));
        }
        let lossy = || value.to_string_lossy().into_owned();
        let twice = || format!("{flag} 給了兩次");
        match flag.as_str() {
            // 資料檔路徑不一定是 UTF-8，原樣留著。
            "--db" => once(&mut raw.db, value.clone()).ok_or_else(twice)?,
            "--project" => once(&mut raw.project, lossy()).ok_or_else(twice)?,
            "--title" => once(&mut raw.title, lossy()).ok_or_else(twice)?,
            "--seen" => once(&mut raw.seen, lossy()).ok_or_else(twice)?,
            "--stream" => once(&mut raw.stream, lossy()).ok_or_else(twice)?,
            "--reason" => once(&mut raw.reason, lossy()).ok_or_else(twice)?,
            "--note" => once(&mut raw.note, lossy()).ok_or_else(twice)?,
            "--moved-from" => once(&mut raw.moved_from, lossy()).ok_or_else(twice)?,
            "--given" => raw.given.push(lossy()),
            _ => return Err(format!("不認得 {flag}")),
        }
    }
    Ok(raw)
}

/// `--seen`：要有、要是正整數。`sub` 是哪個指令，寫進錯誤訊息。
fn seen(raw: Option<String>, sub: &str) -> Result<i64, String> {
    let seen = raw.ok_or(format!(
        "{sub} 要給 --seen <你看到的版本號>（job show 印的「第幾版」）"
    ))?;
    seen.parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or(format!("--seen 要是正整數，收到「{seen}」"))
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

fn job_id(raw: &OsString) -> Result<JobId, String> {
    let text = raw.to_string_lossy();
    text.parse::<JobId>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or(format!("工作編號要是正整數，收到「{text}」"))
}
