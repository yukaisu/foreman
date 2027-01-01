//! `foreman outputs show|move|back`：把舊的產出資料夾搬到現在該放的地方、改成編號開頭的名字，舊位置留捷徑。
//! - `show`：只看。每件印編號、檔數、大小、從哪、到哪，列不搬的與原因，最後印照抄的那行（帶這張清單的碼）。
//! - `move --code <碼>`：看過的清單跟現在的一樣才搬；一件一件搬，停下來時再下同一句會接著做。
//! - `back <編號>`：搬過的那件搬回原處（同一招反過來）。
//!
//! 該放哪：專案設過產出位置（`foreman project outputs`）是 `<那裡>/lines/`，沒設留在原本那個上層；名字照新工作的取法
//! （`outputs::dir_name`）。已經在該放的地方、搬過的不列。不搬的各寫原因、其他件照搬：有還沒結束的執行
//! （暫存處跟著產出資料夾的上層走，跑到一半換位置會放不進去）、舊資料夾不在、新位置的上層不在、不同磁碟（對調不能跨磁碟）、
//! 新位置已經有東西或同編號的資料夾。
//!
//! 每件怎麼搬、停在一半怎麼接，見 `steps.rs`。不刪任何內容、不自動重試。
//! 收的人同 `board import`：你本人、編輯器裡的 AI；工作裡的 AI 下的 `move`、`back` 在碰任何檔之前就擋。
//!
//! 結束碼：0 照做了或沒有要做的；1 沒帶碼、碼對不上、停在一半（原因印出來）；2 參數錯、不收這個人下的、讀寫出錯；
//! 3 另一個搬產出資料夾的指令正在跑；其他照 `cmd_job::code`。

mod steps;

use crate::cmd_job::{self, Ctx, open_reader, report, shell_word};
use crate::cmd_table::say;
use crate::exit::{BAD_INPUT, BUSY, NOT_DONE, OK};
use crate::store::read::Reader;
use crate::store::{JobId, Read, StoreError, codes};
use crate::who::{self, Kind};
use crate::worker::outputs::{self, LINES};
use foreman_core::snapshot;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use steps::{Journal, Step};

/// 要做哪一種。
enum Sub {
    Show,
    Move { code: Option<String> },
    Back { job: String },
}

/// 一件要搬的：哪件、給人看的編號、從哪到哪、搬之前幾個檔多大；停在一半的另外記停在哪一步。
#[derive(Debug, Clone)]
struct Row {
    job: JobId,
    label: String,
    from: PathBuf,
    to: PathBuf,
    files: u64,
    bytes: u64,
    half: Option<Step>,
}

/// 現在的清單：要搬的、不搬的（編號、原因）、已經搬過的（編號）、搬回停在一半的（編號）。
#[derive(Default)]
struct Plan {
    rows: Vec<Row>,
    stays: Vec<(String, String)>,
    moved: Vec<String>,
    backing: Vec<String>,
}

impl Plan {
    /// 這張清單的碼：要搬的每件從哪到哪、幾個檔多大，看過之後任何一樣變了碼就對不上。
    fn code(&self) -> String {
        let keys: Vec<_> = (self.rows.iter())
            .map(|r| (r.job, &r.from, &r.to, r.files, r.bytes, r.half))
            .collect();
        snapshot::fingerprint(format!("{keys:?}").as_bytes())[..8].to_string()
    }
}

/// `args` 是 `outputs` 後面的參數（第一個是子指令）。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let (sub, db) = match parse(args) {
        Ok(p) => p,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return BAD_INPUT;
        }
    };
    // 會動檔的兩個在讀任何東西之前先認是誰下的：真的寫資料檔時 `Door` 會再判一次。
    if !matches!(sub, Sub::Show)
        && let Err(why) = who::allowed(Kind::Open, &who::me())
    {
        eprintln!("{why}");
        return BAD_INPUT;
    }
    let xdg = std::env::var_os("XDG_DATA_HOME");
    let Some(path) = cmd_job::db_path(db.as_deref(), xdg, std::env::var_os("HOME")) else {
        eprintln!("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return BAD_INPUT;
    };
    let ctx = Ctx {
        db: path,
        db_flag: db,
    };
    let _alone = match (!matches!(sub, Sub::Show)).then(|| alone(&ctx)).transpose() {
        Ok(lock) => lock,
        Err(code) => return code,
    };
    let journal = match Journal::read(&ctx.db) {
        Ok(j) => j,
        Err(why) => {
            eprintln!("出錯：{why}");
            return BAD_INPUT;
        }
    };
    if let Sub::Back { job } = &sub {
        return steps::back(&ctx, journal, job);
    }
    let plan = match open_reader(&ctx.db).and_then(|r| look(r.as_ref(), &journal)) {
        Ok(p) => p,
        Err(e) => return report(&ctx, &e),
    };
    match sub {
        Sub::Move { code } => moves(&ctx, journal, &plan, code.as_deref()),
        _ => {
            print_plan(&ctx, &plan);
            OK
        }
    }
}

fn parse(args: &[OsString]) -> Result<(Sub, Option<PathBuf>), String> {
    let mut it = args.iter().map(|a| a.to_string_lossy().into_owned());
    let sub = it.next().unwrap_or_default();
    if !["show", "move", "back"].contains(&sub.as_str()) {
        return Err("outputs 後面要接 show、move 或 back".to_string());
    }
    let (mut code, mut db, mut job) = (None, None, None);
    let mut seen = BTreeSet::new();
    while let Some(text) = it.next() {
        if !text.starts_with("--") {
            if sub != "back" || job.is_some() {
                return Err(format!("outputs {sub} 多了「{text}」"));
            }
            job = Some(text);
            continue;
        }
        let known = text == "--db" || (text == "--code" && sub == "move");
        if !known {
            return Err(format!("outputs {sub} 不收 {text}"));
        }
        if !seen.insert(text.clone()) {
            return Err(format!("{text} 給了兩次"));
        }
        let value = it
            .next()
            .filter(|v| !v.starts_with("--") && !v.trim().is_empty());
        let value = value.ok_or(format!("{text} 後面要接一個值"))?;
        if text == "--db" {
            db = Some(PathBuf::from(value));
        } else {
            code = Some(value.trim().to_string());
        }
    }
    let sub = match sub.as_str() {
        "show" => Sub::Show,
        "move" => Sub::Move { code },
        _ => Sub::Back {
            job: job.ok_or("outputs back 後面要接工作編號（例 C1038）")?,
        },
    };
    Ok((sub, db))
}

/// 拿「只有一支在搬」的鎖；拿著的那個檔關掉（程式結束、被砍也算）就放開。
fn alone(ctx: &Ctx) -> Result<File, u8> {
    let mut at = ctx.db.clone().into_os_string();
    at.push(".outputs-lock");
    let at = PathBuf::from(at);
    let mut open = File::options();
    let file = open.create(true).append(true).mode(0o600).open(&at);
    let file = file.map_err(|e| {
        eprintln!("出錯：鎖不了 {}：{e}", at.display());
        BAD_INPUT
    })?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            eprintln!("另一個搬產出資料夾的指令正在跑，這次什麼都沒動；等它結束再下一次");
            Err(BUSY)
        }
        Err(TryLockError::Error(e)) => {
            eprintln!("出錯：鎖不了 {}：{e}", at.display());
            Err(BAD_INPUT)
        }
    }
}

/// 讀資料檔與硬碟，算出現在的清單。資料檔還不在是空的。
fn look(reader: Option<&Reader>, journal: &Journal) -> Result<Plan, StoreError> {
    let mut plan = Plan::default();
    let Some(reader) = reader else {
        return Ok(plan);
    };
    let running: BTreeSet<JobId> = reader.open_runs()?.iter().map(|r| r.job).collect();
    for (job, dir, was) in reader.outputs_all()? {
        let code = reader.code(job)?;
        let label = codes::label(job, code.as_deref());
        if let Some(e) = journal.find(job) {
            if e.back {
                plan.backing.push(label);
                continue;
            }
            let half = match steps::stage(e, &dir) {
                Ok(half) => half,
                Err(why) => {
                    plan.stays.push((label, why));
                    continue;
                }
            };
            // 還沒對調的等跑完再動，跟新的一件一樣；對調好之後的接著做，改資料檔那一步會自己擋在跑的。
            if running.contains(&job) && matches!(half, Step::Noted | Step::Placed) {
                let why = format!("正在跑，跑完再看一次（上次停在{}）", half.text());
                plan.stays.push((label, why));
                continue;
            }
            plan.rows.push(Row {
                job,
                label,
                from: e.old.clone(),
                to: e.new.clone(),
                files: e.files,
                bytes: e.bytes,
                half: Some(half),
            });
            continue;
        }
        if was.is_some() {
            plan.moved.push(label);
            continue;
        }
        let (project, title) = match reader.job(job)? {
            Some(Read::Ok(r)) => (r.row.project.clone(), r.row.title.clone()),
            _ => {
                plan.stays.push((label, "工作讀不出來".to_string()));
                continue;
            }
        };
        let from = PathBuf::from(&dir);
        let home = match reader.project_output(&project)? {
            Some(set) => Path::new(&set).join(LINES),
            None => from.parent().map(Path::to_path_buf).unwrap_or_default(),
        };
        let to = home.join(outputs::dir_name(job, code.as_deref(), &title));
        // 已經在該放的地方：名字一樣，或是改過標題、同一層那個同編號的就是它自己。
        let same = code.as_deref().map(|c| outputs::same_code(&home, c));
        if to == from || matches!(same, Some(Ok(Some(ref p))) if *p == from) {
            continue;
        }
        let why = if running.contains(&job) {
            Err("正在跑，跑完再看一次".to_string())
        } else {
            movable(&from, &home, &to, code.as_deref())
        };
        match why.and_then(|()| steps::tally(&from)) {
            Ok((files, bytes)) => plan.rows.push(Row {
                job,
                label,
                from,
                to,
                files,
                bytes,
                half: None,
            }),
            Err(why) => plan.stays.push((label, why)),
        }
    }
    Ok(plan)
}

/// 搬得了回 `Ok`；不行回給人看的原因。
fn movable(from: &Path, home: &Path, to: &Path, code: Option<&str>) -> Result<(), String> {
    let old = match std::fs::symlink_metadata(from) {
        Ok(m) if m.is_dir() => m,
        Ok(_) => return Err(format!("舊位置 {} 不是資料夾", from.display())),
        Err(_) => return Err(format!("舊資料夾 {} 不在", from.display())),
    };
    let Ok(up) = std::fs::metadata(home) else {
        return Err(format!("新位置的上層 {} 不在", home.display()));
    };
    if std::fs::symlink_metadata(to).is_ok() {
        return Err(format!("新位置 {} 已經有東西", to.display()));
    }
    if let Some(code) = code
        && let Some(same) = outputs::same_code(home, code)?
    {
        return Err(format!("新位置已經有同編號的 {}", same.display()));
    }
    if old.dev() != up.dev() {
        return Err(format!("跟 {} 不在同一顆磁碟", home.display()));
    }
    Ok(())
}

/// 照看過的那張清單搬。
fn moves(ctx: &Ctx, mut journal: Journal, plan: &Plan, given: Option<&str>) -> u8 {
    let code = plan.code();
    if given != Some(code.as_str()) {
        print_plan(ctx, plan);
        if plan.rows.is_empty() {
            return OK;
        }
        say(match given {
            Some(_) => {
                "沒有搬：這串碼跟現在的清單對不上（看過之後又變了，或是抄錯），上面是現在的清單。"
            }
            None => "沒有搬：先看過上面這張清單，再帶它的碼下一次。",
        });
        return NOT_DONE;
    }
    if plan.rows.is_empty() {
        say("沒有要搬的");
        return OK;
    }
    let mut done = 0;
    for row in &plan.rows {
        let (files, bytes) = match steps::forward(ctx, &mut journal, row) {
            Ok(n) => n,
            Err(stop) => {
                let code = stop.print(ctx, &row.label, false);
                say(&format!(
                    "這次搬好 {done} 件。處理好再下一次會接著搬：{}",
                    again(ctx, "show")
                ));
                return code;
            }
        };
        say(&format!(
            "搬好 {}：{} → {}（{}，核對過）",
            row.label,
            row.from.display(),
            row.to.display(),
            amount(files, bytes)
        ));
        done += 1;
    }
    say(&format!(
        "搬好了 {done} 件，舊位置都留著捷徑。要搬回哪一件：{}",
        again(ctx, "back <編號>")
    ));
    OK
}

/// 印清單與照它搬的那一行。
fn print_plan(ctx: &Ctx, plan: &Plan) {
    if plan.rows.is_empty() {
        say("沒有要搬的");
    } else {
        say(&format!("會搬 {} 件：", plan.rows.len()));
        for r in &plan.rows {
            let half = r.half.map(|s| format!("（上次停在{}，接著做）", s.text()));
            say(&format!(
                "  {}  {}{}",
                r.label,
                amount(r.files, r.bytes),
                half.unwrap_or_default()
            ));
            say(&format!("    從 {}", r.from.display()));
            say(&format!("    到 {}", r.to.display()));
        }
    }
    if !plan.stays.is_empty() {
        say(&format!("不搬 {} 件：", plan.stays.len()));
        for (label, why) in &plan.stays {
            say(&format!("  {label}  {why}"));
        }
    }
    for label in &plan.backing {
        say(&format!(
            "{label} 搬回停在一半：{}",
            again(ctx, &format!("back {label}"))
        ));
    }
    if !plan.moved.is_empty() {
        say(&format!(
            "之前搬過 {} 件：{}。要搬回：{}",
            plan.moved.len(),
            plan.moved.join("、"),
            again(ctx, "back <編號>")
        ));
    }
    if !plan.rows.is_empty() {
        say("看過沒問題，照這張清單搬：");
        let code = plan.code();
        say(&format!("  {}", again(ctx, &format!("move --code {code}"))));
    }
}

/// 給人照抄的一整行 `foreman outputs …`，有給 `--db` 就帶上。
fn again(ctx: &Ctx, rest: &str) -> String {
    match &ctx.db_flag {
        Some(p) => format!(
            "foreman outputs {rest} --db {}",
            shell_word(&p.to_string_lossy())
        ),
        None => format!("foreman outputs {rest}"),
    }
}

/// 「75 個檔、1.2 MB」。
fn amount(files: u64, bytes: u64) -> String {
    let size = match bytes {
        b if b < 1024 => format!("{b} B"),
        b if b < 1024 * 1024 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
    };
    format!("{files} 個檔、{size}")
}
