//! `foreman prevent …`：避免再犯那一區的指令。看（`list`、`show`、`discuss`）、送進來（`add --file`）、
//! 決定（`decide`、`back`、`waive`）、整理（`merge`、`split`、`again`）。
//!
//! 收不收只由資料檔那層判斷（`store/prevent.rs`），誰下的收不收由 `inbox::door::Door` 判（`who.rs`）；這裡只讀參數、挑字。
//! 編輯器裡的 AI 代使用者記決定要用 `--said` 附他的原話，畫面會標「AI 代你記的」。
//!
//! 結束碼照 `cmd_job::code`：0 照做了、1 不收、2 參數或資料檔不對。

mod print;

use crate::cmd_job::{self, Ctx, open_reader, report, shell_word};
use crate::cmd_table::say;
use crate::exit;
use crate::inbox::door::Door;
use crate::store::codes;
use crate::store::prevent_rows::{Evidence, LINK, SeenNew};
use crate::store::{
    AddedHow, By, JobId, PreventAct, PreventDone, PreventWrite, RuleAt, StoreError, Words,
};
use crate::taipei::morning;
use serde::Deserialize;
use std::ffi::OsString;
use std::path::PathBuf;

enum Cmd {
    List {
        decided: bool,
    },
    Show {
        item: i64,
    },
    Discuss,
    Add {
        file: PathBuf,
    },
    Write {
        what: PreventWrite,
        said: Option<Words>,
    },
    /// `again`、`waive`：參數是工作編號，收 `C1004` 這種。
    Owed {
        job: String,
        waive: bool,
        said: Option<Words>,
    },
}

/// `args` 是 `prevent` 後面的參數。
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
    let done = match cmd {
        Cmd::List { decided } => print::list(&ctx, decided),
        Cmd::Show { item } => print::show(&ctx, item),
        Cmd::Discuss => print::discuss(&ctx),
        Cmd::Add { file } => return add(&ctx, &file),
        Cmd::Write { what, said } => write(&ctx, what, said),
        Cmd::Owed { job, waive, said } => job_id(&ctx, &job).and_then(|job| {
            let what = match waive {
                true => PreventWrite::Waive { job },
                false => PreventWrite::Again { job },
            };
            write(&ctx, what, said)
        }),
    };
    match done {
        Ok(()) => exit::OK,
        Err(e) => {
            let code = report(&ctx, &e);
            // 做成檢查、只有一個專案的規則開工作時認不出主線：也可以這次直接指定（`discuss.md` 叫 AI 等這句）。
            if matches!(e, StoreError::NoMainline { .. }) {
                say("認不出主線：問使用者這件掛哪條主線，加 --mainline <主線> 再下一次");
            }
            code
        }
    }
}

fn send(ctx: &Ctx, what: PreventWrite, said: Option<Words>) -> Result<PreventDone, StoreError> {
    let act = PreventAct {
        what,
        said,
        by: By::Cli,
        // 由收的一方認：自己寫的看這支是誰起的，走通道的由控制程式認（`Door::prevent`）。
        editor: false,
    };
    Door::open_existing(&ctx.db, cmd_job::clock())?.prevent(act)
}

fn write(ctx: &Ctx, what: PreventWrite, said: Option<Words>) -> Result<(), StoreError> {
    let done = send(ctx, what.clone(), said)?;
    let name = match done.item {
        Some(id) => format!("第 {id} 筆「{}」", done.title),
        None => format!("「{}」", done.title),
    };
    let how = match (&what, done.opened) {
        (_, Some(job)) => format!("開了工作 {}，做完才算數", ctx.name(job)),
        (PreventWrite::Rule { .. }, None) => "寫好了，之後派的每一個 AI 都會收到".to_string(),
        (PreventWrite::No { .. }, None) => "不要，理由記下了".to_string(),
        (PreventWrite::Back { .. }, None) => "拿回來了，等使用者重新決定".to_string(),
        (PreventWrite::Merge { .. }, None) => "併進來了".to_string(),
        (PreventWrite::Split { .. }, None) => "拆成自己的一筆了".to_string(),
        (PreventWrite::Again { .. }, None) => "再補答一次，控制程式開著時會自己開始".to_string(),
        (PreventWrite::Waive { .. }, None) => "不用補了".to_string(),
        (PreventWrite::Check { .. } | PreventWrite::Add { .. }, None) => "記好了".to_string(),
    };
    say(&format!("記好了：{name}：{how}"));
    Ok(())
}

/// 工作編號：`C1004` 或內部的數字。
fn job_id(ctx: &Ctx, text: &str) -> Result<JobId, StoreError> {
    if let Ok(id) = text.parse() {
        return Ok(id);
    }
    let bad = || StoreError::PreventRefused(format!("工作 {text} 不存在"));
    let code = codes::parse(text).ok_or_else(bad)?;
    let reader = open_reader(&ctx.db)?.ok_or_else(bad)?;
    reader.job_of_code(code)?.ok_or_else(bad)
}

/// 檔裡的一筆。每一格都可以沒寫，缺哪一格由 `SeenNew::trouble` 說是第幾筆缺什麼，不整份當成讀不懂。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FromFile {
    #[serde(default)]
    title: String,
    #[serde(default)]
    happened: String,
    /// `https://github.com/` 開頭的連結，或一句寫明出處的話。
    #[serde(default)]
    evidence: Vec<String>,
    #[serde(default)]
    again: String,
    #[serde(default)]
    make: String,
    #[serde(default)]
    proposal: String,
    #[serde(default)]
    scope: String,
    /// `null` 是跨專案；整格沒寫算少一樣。
    #[serde(default, deserialize_with = "written")]
    project: Option<Option<String>>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    same_as: Option<i64>,
}

/// 分得出「寫了 null」與「沒寫」。
fn written<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

fn add(ctx: &Ctx, file: &std::path::Path) -> u8 {
    let seen = match read_file(file) {
        Ok(s) => s,
        Err(why) => {
            say(&format!("沒有照做：{why}；什麼都沒改"));
            return exit::NOT_DONE;
        }
    };
    let done = match send(ctx, PreventWrite::Add { seen }, None) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    for a in &done.added {
        let how = match a.how {
            AddedHow::New => "收下了，等使用者決定",
            AddedHow::Joined => "收下了，併進同一種的那一筆",
            AddedHow::Had => "已經有了，次數不變",
        };
        say(&format!("第 {} 筆「{}」：{how}", a.item, a.title));
    }
    exit::OK
}

fn read_file(file: &std::path::Path) -> Result<Vec<SeenNew>, String> {
    let text =
        std::fs::read_to_string(file).map_err(|e| format!("{} 讀不到：{e}", file.display()))?;
    let all: Vec<FromFile> = serde_json::from_str(&text)
        .map_err(|e| format!("{} 讀不懂，要是一個 JSON 陣列：{e}", file.display()))?;
    let mut bad = Vec::new();
    let mut out = Vec::new();
    for (n, f) in (1..).zip(all) {
        let at = format!("第 {n} 筆「{}」", f.title);
        if f.project.is_none() {
            bad.push(format!("{at} 缺 project（跨專案的寫 null）"));
        }
        // 缺的字在資料檔那層一起查；這裡只查讀檔才看得出來的兩樣。
        let from = f.from.as_deref().map(|c| codes::parse(c).ok_or(c));
        if let Some(Err(c)) = from {
            bad.push(format!("{at} 的 from「{c}」不是舊看板的編號（C987 這種）"));
        }
        let day = f.at.as_deref().map(|d| morning(d).ok_or(d));
        if let Some(Err(d)) = day {
            bad.push(format!("{at} 的 at「{d}」不是日期（2026-12-28 這種）"));
        }
        let evidence = |e: String| match e.starts_with(LINK) {
            true => Evidence::Link {
                url: e.clone(),
                say: e,
            },
            false => Evidence::Words { say: e },
        };
        let one = SeenNew {
            title: f.title.trim().to_string(),
            happened: f.happened.trim().to_string(),
            again: f.again.trim().to_string(),
            proposal: f.proposal.trim().to_string(),
            make: f.make,
            scope: f.scope,
            evidence: f.evidence.into_iter().map(evidence).collect(),
            same_as: f.same_as,
            project: f.project.flatten().filter(|p| !p.trim().is_empty()),
            from: from.and_then(Result::ok).map(|(l, n)| format!("{l}{n}")),
            at: day.and_then(Result::ok),
        };
        let missing = one.trouble();
        if !missing.is_empty() {
            bad.push(format!("{at} 缺：{}", missing.join("；")));
        }
        out.push(one);
    }
    if bad.is_empty() {
        Ok(out)
    } else {
        Err(format!("整份不收，照這幾筆改好再送：{}", bad.join("。")))
    }
}

/// 給了的旗標與它的值（`--check` 這種不帶值的是空字串），照給的順序。
type Flags = Vec<(String, OsString)>;

/// 把旗標與其他字分開：旗標（連它的值）照給的順序、其他字照原樣。認不得、給兩次、少了值都退回。
fn read_flags(args: &[OsString]) -> Result<(Flags, Vec<String>), String> {
    const FLAGS: [&str; 11] = [
        "--db",
        "--file",
        "--project",
        "--mainline",
        "--rule",
        "--at",
        "--no",
        "--said",
        "--into",
        "--check",
        "--decided",
    ];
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
            return Err(format!("prevent 不認得 {text}"));
        }
        if given.iter().any(|(k, _)| *k == text) {
            return Err(format!("{text} 給了兩次"));
        }
        let value = match text.as_str() {
            "--check" | "--decided" => OsString::new(),
            _ => it.next().cloned().ok_or(format!("{text} 後面要接一個值"))?,
        };
        given.push((text, value));
    }
    Ok((given, rest))
}

/// 每個子指令收哪些旗標（`--db` 都收）；沒有這個子指令就退回。
fn flags_of(sub: &str) -> Result<&'static [&'static str], String> {
    Ok(match sub {
        "list" => &["--decided"],
        "add" => &["--file"],
        "decide" => &[
            "--check",
            "--project",
            "--mainline",
            "--rule",
            "--at",
            "--no",
            "--said",
        ],
        "back" | "waive" => &["--said"],
        "merge" => &["--into", "--said"],
        "show" | "discuss" | "split" | "again" => &[],
        _ => return Err(format!("prevent 沒有「{sub}」這個子指令")),
    })
}

/// 讀參數。每個旗標只准一次。
fn parse(args: &[OsString]) -> Result<(Cmd, Option<PathBuf>), String> {
    let (given, mut rest) = read_flags(args)?;
    // 子指令是第一個不是旗標的：印給 AI 照貼的那幾句把 `--db` 放在它前面。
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
        return Err(format!("prevent {sub} 不收 {k}"));
    }
    let raw = |k: &str| given.iter().find(|(g, _)| g == k).map(|(_, v)| v.clone());
    let text = |k: &str| raw(k).map(|v| v.to_string_lossy().into_owned());
    let one = |what: &str| match rest.as_slice() {
        [one] => Ok(one.clone()),
        _ => Err(format!("prevent {sub} 後面要接一個{what}")),
    };
    let number = |t: String| {
        t.parse::<i64>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or(format!("「{t}」不是編號"))
    };
    let said = match text("--said") {
        None => None,
        Some(s) => Some(Words::new(&s).ok_or("--said 是空白的，要寫使用者的原話")?),
    };
    let write = |what| Cmd::Write {
        what,
        said: said.clone(),
    };
    let none = |cmd| match rest.is_empty() {
        true => Ok(cmd),
        false => Err(format!("prevent {sub} 後面不接東西")),
    };
    let cmd = match sub.as_str() {
        "list" => none(Cmd::List {
            decided: raw("--decided").is_some(),
        })?,
        "discuss" => none(Cmd::Discuss)?,
        "add" => none(Cmd::Add {
            file: raw("--file")
                .map(PathBuf::from)
                .ok_or("prevent add 要用 --file 給檔案")?,
        })?,
        "show" => Cmd::Show {
            item: number(one("筆號")?)?,
        },
        "decide" => {
            let item = number(one("筆號")?)?;
            write(decision(item, &text)?)
        }
        "back" => write(PreventWrite::Back {
            item: number(one("筆號")?)?,
            rev: None,
        }),
        "merge" => write(PreventWrite::Merge {
            from: number(one("筆號")?)?,
            into: number(text("--into").ok_or("prevent merge 要用 --into 給併進哪一筆")?)?,
        }),
        "split" => write(PreventWrite::Split {
            seen: number(one("那一次的編號")?)?,
        }),
        _ => Cmd::Owed {
            job: one("工作編號")?,
            waive: sub == "waive",
            said: said.clone(),
        },
    };
    Ok((cmd, raw("--db").map(PathBuf::from)))
}

/// `decide` 三種挑一種。
fn decision(item: i64, text: &dyn Fn(&str) -> Option<String>) -> Result<PreventWrite, String> {
    let rev = None;
    match (text("--check"), text("--rule"), text("--no")) {
        (Some(_), None, None) if text("--at").is_none() => Ok(PreventWrite::Check {
            item,
            rev,
            project: text("--project"),
            mainline: text("--mainline"),
        }),
        (None, Some(rule), None) => {
            let at = match (text("--at").as_deref(), text("--project")) {
                // 每個專案都用得到的不開工作，沒有主線可掛。
                (Some("all"), None) if text("--mainline").is_none() => RuleAt::All,
                (Some("project"), project) => RuleAt::Project(project),
                _ => return Err("--rule 要一起給 --at project（可加 --project 哪個專案、--mainline 掛哪條主線）或 --at all（每個專案都用得到，不收 --project、--mainline）".to_string()),
            };
            Ok(PreventWrite::Rule {
                item,
                rev,
                text: rule,
                at,
                mainline: text("--mainline"),
            })
        }
        (None, None, Some(why))
            if text("--at").is_none()
                && text("--project").is_none()
                && text("--mainline").is_none() =>
        {
            Ok(PreventWrite::No { item, rev, why })
        }
        _ => Err("prevent decide 要給 --check、--rule <那一句>、--no <理由> 其中一個".to_string()),
    }
}

/// 照貼就能跑的一整行開頭（到 `prevent`），有給 `--db` 就帶上。
fn command(ctx: &Ctx) -> String {
    let db = ctx.db_flag.as_ref().map_or(String::new(), |p| {
        format!(" --db {}", shell_word(&p.to_string_lossy()))
    });
    format!("{} prevent{db}", shell_word(&cmd_job::discuss::exe()))
}
