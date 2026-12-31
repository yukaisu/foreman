//! `foreman board show|import|undo`：把舊看板上還開著、沒人在做的工作一次搬成 foreman 的工作。
//! - `show <看板資料夾>`：印對照表（搬的變成什麼、不搬的為什麼）與那張表的碼。什麼都不寫。
//! - `import <看板資料夾> --code <碼>`：看過的那張表跟現在的一樣才搬（`import.rs`）。
//! - `undo [--code <碼>]`：搬進來、還沒動過的整批放棄（`undo.rs`）；沒帶碼只印會退哪幾件。
//!
//! 看板只讀（`read.rs`）；怎麼搬全在 `plan.rs`，不碰磁碟與資料檔。不改資料檔的結構：搬來的靠 `moved_from`
//! 與說明的開頭認（`crate::store::is_ours`）。
//!
//! 結束碼：0 照做了或沒有要做的；1 沒帶碼、碼對不上，或資料檔不收；2 參數、看板資料夾錯，或不收這個人下的；
//! 3 另一個搬看板的指令正在跑；其他照 `cmd_job::code`。

mod import;
pub mod plan;
pub mod read;
mod undo;

use crate::cmd_job::{self, Ctx, open_reader, report, shell_word};
use crate::cmd_table::say;
use crate::exit::{BAD_INPUT, BUSY, NOT_DONE, OK};
use crate::store::read::Reader;
use crate::store::{JobId, NO_PROJECT, Read, Shelf, StoreError, mainline_fix};
use crate::taipei;
use crate::who::{self, Kind};
use foreman_core::decide::Status;
use foreman_core::place::Place;
use plan::{Dep, Known, Moved, MovedNow, Plan, Put, Row, Stay, Want};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

/// 整批退掉寫的放棄原因：看到它就當成沒搬過，可以再搬一次。
pub const UNDONE: &str = "整批退回舊看板";

/// 對照表上「暫停」後面的原因最多印幾個字；全文在說明裡。
const WHY_CHARS: usize = 20;

/// 指令讀好的參數。
struct Args {
    dir: Option<PathBuf>,
    no_repo: Option<String>,
    keep: BTreeSet<String>,
    code: Option<String>,
    db: Option<PathBuf>,
}

/// `args` 是 `board` 後面的參數（第一個是子指令）。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let (sub, args) = match parse(args) {
        Ok(p) => p,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return BAD_INPUT;
        }
    };
    // 寫入的兩個在讀任何東西之前先認是誰下的：真的寫時 `Door` 會再判一次。
    let kind = match (sub.as_str(), &args.code) {
        ("undo", Some(_)) => Some(Kind::Authority),
        ("import" | "undo", _) => Some(Kind::Open),
        _ => None,
    };
    if let Some(Err(why)) = kind.map(|k| who::allowed(k, &who::me())) {
        eprintln!("{why}");
        return BAD_INPUT;
    }
    let xdg = std::env::var_os("XDG_DATA_HOME");
    let Some(db) = cmd_job::db_path(args.db.as_deref(), xdg, std::env::var_os("HOME")) else {
        eprintln!("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return BAD_INPUT;
    };
    let ctx = Ctx {
        db,
        db_flag: args.db.clone(),
    };
    // 從讀現況到寫完只准一支在跑：控制程式開著時寫入一件件送過去，兩支同時搬會每條各開一件。
    // 拿掉的話 tests/cli_board.rs 兩支同時搬那條會紅。
    let _alone = match (args.code.is_some()).then(|| alone(&ctx)).transpose() {
        Ok(lock) => lock,
        Err(code) => return code,
    };
    if sub == "undo" {
        return undo::run(&ctx, args.code.as_deref());
    }
    let (plan, known) = match look(&ctx, &args) {
        Ok(p) => p,
        Err(code) => return code,
    };
    if sub == "import" {
        return import::run(&ctx, &args, &plan, &known);
    }
    print_plan(&ctx, &args, &plan);
    print_moved(&ctx)
}

/// 拿「只有一支在搬」的鎖；拿著的那個檔關掉（程式結束、被砍也算）就放開。
fn alone(ctx: &Ctx) -> Result<File, u8> {
    let mut at = ctx.db.clone().into_os_string();
    at.push(".board-lock");
    let at = PathBuf::from(at);
    let bad = |e: &dyn std::fmt::Display| {
        eprintln!("出錯：鎖不了 {}：{e}", at.display());
        BAD_INPUT
    };
    let mut open = File::options();
    let file = (open.create(true).append(true).mode(0o600).open(&at)).map_err(|e| bad(&e))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            eprintln!("另一個搬舊看板的指令正在跑，這次什麼都沒寫；等它結束再下一次");
            Err(BUSY)
        }
        Err(TryLockError::Error(e)) => Err(bad(&e)),
    }
}

fn parse(args: &[OsString]) -> Result<(String, Args), String> {
    let mut it = args.iter();
    let sub = it.next().map(|a| a.to_string_lossy().into_owned());
    let sub = sub.filter(|s| ["show", "import", "undo"].contains(&s.as_str()));
    let sub = sub.ok_or("board 後面要接 show、import 或 undo")?;
    let mut out = Args {
        dir: None,
        no_repo: None,
        keep: BTreeSet::new(),
        code: None,
        db: None,
    };
    let mut seen = BTreeSet::new();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        if !text.starts_with("--") {
            if sub == "undo" || out.dir.is_some() {
                return Err(format!("board {sub} 多了「{text}」"));
            }
            out.dir = Some(PathBuf::from(arg));
            continue;
        }
        let known = match text.as_str() {
            "--db" => true,
            "--code" => sub != "show",
            "--no-repo" | "--keep" => sub != "undo",
            _ => false,
        };
        if !known {
            return Err(format!("board {sub} 不收 {text}"));
        }
        if !seen.insert(text.clone()) {
            return Err(format!("{text} 給了兩次"));
        }
        let value = (it.next()).filter(|v| {
            let v = v.to_string_lossy();
            !v.starts_with("--") && !v.trim().is_empty()
        });
        let value = value.ok_or(format!("{text} 後面要接一個值"))?;
        let word = value.to_string_lossy().trim().to_string();
        match text.as_str() {
            "--db" => out.db = Some(PathBuf::from(value)),
            "--code" => out.code = Some(word),
            "--no-repo" => out.no_repo = Some(word),
            _ => {
                let ids = word.split([',', '、']).map(str::trim);
                out.keep = ids.filter(|s| !s.is_empty()).map(str::to_string).collect();
                if out.keep.is_empty() {
                    return Err(format!("{text} 後面要接一個值"));
                }
            }
        }
    }
    if sub != "undo" && out.dir.is_none() {
        return Err(format!("board {sub} 後面要接看板資料夾"));
    }
    Ok((sub, out))
}

/// 讀看板與資料檔，算出現在的對照表。
fn look(ctx: &Ctx, args: &Args) -> Result<(Plan, Known), u8> {
    let bad = |why: String| {
        eprintln!("{why}");
        BAD_INPUT
    };
    let board = read::board(args.dir.as_deref().unwrap_or(".".as_ref())).map_err(bad)?;
    let known =
        (open_reader(&ctx.db).and_then(|r| known(r.as_ref()))).map_err(|e| report(ctx, &e))?;
    let want = Want {
        no_repo: args.no_repo.clone(),
        keep: args.keep.clone(),
        now: cmd_job::now(),
    };
    let plan = plan::decide(&board, &known, &want).map_err(bad)?;
    Ok((plan, known))
}

/// 資料檔那邊要知道的；檔還不在就是全空的。
fn known(reader: Option<&Reader>) -> Result<Known, StoreError> {
    let mut out = Known::default();
    let Some(reader) = reader else {
        return Ok(out);
    };
    for (kind, trivial) in plan::KINDS {
        let Some((name, ..)) = plan::table_for(kind, trivial) else {
            continue;
        };
        if let Some((snap, frozen, _)) = reader.published(name, false)? {
            out.tables.insert(name.to_string(), (snap, frozen));
        }
    }
    for p in reader.projects()? {
        if let Some(check) = reader.project_check(&p.name)? {
            out.projects.insert(p.name.clone(), (p, check));
        }
    }
    let (lines, _) = reader.mainlines()?;
    out.any_line = !lines.is_empty();
    for row in lines {
        let name = row.line.name;
        for (code, label) in row.line.olds {
            out.olds.insert(code, name.clone());
            out.names.insert(label, name.clone());
        }
        for project in row.projects {
            out.lines.insert(project, name.clone());
        }
        out.names.insert(name.clone(), name);
    }
    for read in reader.jobs()? {
        let Some((old, moved)) = moved(&read) else {
            continue;
        };
        // 同一條有好幾件時：這支程式搬的優先，再來是最新的。
        let kept = out.moved.get(&old).is_some_and(|m| m.ours && !moved.ours);
        if !kept {
            out.moved.insert(old, moved);
        }
    }
    Ok(out)
}

/// 這件是從哪條舊線搬來的、現在怎樣；不是搬來的、整批退掉的回 `None`。
fn moved(read: &Read) -> Option<(String, Moved)> {
    let (job, old, about, reason, now) = match read {
        Read::Ok(r) => {
            let row = &r.row;
            let ours = crate::store::is_ours(row.moved_from.as_deref(), row.about.as_deref());
            let now = match (row.place, &row.job.status) {
                (Place::Dropped, _) | (_, Status::Cancelled) => MovedNow::Dropped,
                (_, Status::Done) => MovedNow::Done,
                // 搬好的不會有一件停在「還沒決定」，所以這樣就是只做了一半。
                (Place::Undecided, _) if ours && row.version == 1 => MovedNow::Half,
                _ => MovedNow::Open,
            };
            (
                row.id,
                &row.moved_from,
                &row.about,
                &row.dropped_reason,
                now,
            )
        }
        Read::Unreadable(u) => {
            let now = match Place::parse(&u.place) {
                Some(Place::Dropped) => MovedNow::Dropped,
                _ => MovedNow::Open,
            };
            (u.id, &u.moved_from, &u.about, &u.dropped_reason, now)
        }
    };
    let ours = crate::store::is_ours(old.as_deref(), about.as_deref());
    if ours && reason.as_deref() == Some(UNDONE) {
        return None;
    }
    Some((old.clone()?, Moved { job, ours, now }))
}

/// 「舊代號 → 工作 編號」：停掉舊看板的腳本逐行讀它，格式不能改（`tests/cli_board.rs` 逐字比）。只有這裡印這一行。
fn moved_line(old: &str, job: JobId) -> String {
    format!("{old} → 工作 {job}")
}

/// 歷次搬進來、沒被整批退掉的全部，照工作編號排。現讀現算，不是這次寫了哪幾件。
fn moved_lines(ctx: &Ctx) -> Result<Vec<String>, StoreError> {
    let Some(reader) = open_reader(&ctx.db)? else {
        return Ok(Vec::new());
    };
    let all = reader.jobs()?;
    let ours = all.iter().filter_map(moved).filter(|(_, m)| m.ours);
    Ok(ours.map(|(old, m)| moved_line(&old, m.job)).collect())
}

fn print_moved(ctx: &Ctx) -> u8 {
    match moved_lines(ctx) {
        Ok(lines) if lines.is_empty() => OK,
        Ok(lines) => {
            say(&format!("之前搬過 {} 件：", lines.len()));
            lines.iter().for_each(|l| say(l));
            OK
        }
        Err(e) => report(ctx, &e),
    }
}

/// 印給人照抄的一整行 `foreman board …`，給過的參數都帶上。
fn again(ctx: &Ctx, args: &Args, sub: &str, code: Option<&str>) -> String {
    let mut out = format!("foreman board {sub}");
    let mut flag = |name: &str, value: &str| {
        out.push_str(&format!(" {name}{}", shell_word(value)));
    };
    if let Some(dir) = &args.dir {
        flag("", &dir.to_string_lossy());
    }
    if let Some(p) = &args.no_repo {
        flag("--no-repo ", p);
    }
    if !args.keep.is_empty() {
        let ids: Vec<&str> = args.keep.iter().map(String::as_str).collect();
        flag("--keep ", &ids.join(","));
    }
    if let Some(code) = code {
        flag("--code ", code);
    }
    if let Some(db) = &ctx.db_flag {
        flag("--db ", &db.to_string_lossy());
    }
    out
}

/// 印對照表與照這張表搬的那一行。
fn print_plan(ctx: &Ctx, args: &Args, plan: &Plan) {
    let now = cmd_job::now();
    let todo: Vec<&Row> = plan.rows.iter().filter(|r| r.todo()).collect();
    if todo.is_empty() {
        say("沒有要搬的");
    } else {
        say(&format!("會搬 {} 件：", todo.len()));
        let cells = todo.iter().map(|r| {
            let place = place_text(r, now);
            let stream = r.stream.as_deref().unwrap_or("沒有主線");
            [&r.id, r.word, &r.project, stream, &place, &r.title].map(str::to_string)
        });
        columns(cells.collect()).iter().for_each(|l| say(l));
    }
    if !plan.stays.is_empty() {
        say(&format!("不搬 {} 件：", plan.stays.len()));
        let cells = (plan.stays.iter())
            .map(|(id, title, stay)| [id.clone(), stay_text(ctx, stay), title.clone()]);
        columns(cells.collect()).iter().for_each(|l| say(l));
    }
    if !todo.is_empty() {
        say("看過沒問題，照這張表搬：");
        say(&format!(
            "  {}",
            again(ctx, args, "import", Some(&plan.code))
        ));
    }
}

/// 太長的欄（要照抄的指令）不撐開整張表：那一格自己凸出去。
const WIDEST: usize = 50;

/// 每一欄補到一樣寬，欄與欄隔兩格；最後一欄不補。
fn columns<const N: usize>(rows: Vec<[String; N]>) -> Vec<String> {
    // 終端機裡中文與全形標點佔兩格。
    let width = |s: &str| (s.chars().map(|c| if c.is_ascii() { 1 } else { 2 })).sum::<usize>();
    let widest = |n: usize| {
        let all = rows.iter().map(|r| width(&r[n]));
        all.filter(|w| *w <= WIDEST).max().unwrap_or(0)
    };
    let widths: Vec<usize> = (0..N).map(widest).collect();
    let line = |r: &[String; N]| {
        let mut out = String::new();
        for (cell, want) in r.iter().zip(&widths) {
            let fill = want.saturating_sub(width(cell));
            out.push_str(&format!("  {cell}{}", " ".repeat(fill)));
        }
        out.trim_end().to_string()
    };
    rows.iter().map(line).collect()
}

/// 對照表的「放哪」那一欄：放哪、什麼時候開始、在等誰。
fn place_text(r: &Row, now: crate::store::Millis) -> String {
    let mut out = vec![match r.put {
        Put::At(at) => format!("{} 自己開始", taipei::day_clock(at)),
        Put::Shelf(Shelf::ThisWeek) if r.dated => "本週，等到的日子到了，等你開始".to_string(),
        Put::Shelf(Shelf::ThisWeek) => "本週，還沒開始".to_string(),
        Put::Shelf(Shelf::Paused) if r.dated => format!(
            "暫停：看不懂要等到哪天（{}）",
            r.date.as_deref().unwrap_or_default()
        ),
        Put::Shelf(Shelf::Paused) => match &r.paused_for {
            Some(why) => format!("暫停：{}", short(why)),
            None => "暫停".to_string(),
        },
        Put::Shelf(Shelf::Later) => "以後".to_string(),
        Put::Shelf(Shelf::Undecided) => "還沒決定".to_string(),
    }];
    if let Some(date) = r.date.as_deref().filter(|_| !r.dated) {
        let day = match cmd_job::args::not_before(date) {
            Ok(cmd_job::args::NotBefore::At(at)) => taipei::clock(now, at),
            _ => date.to_string(),
        };
        out.push(format!("原本等到 {day}，但還在等你做事，不會自己開始"));
    }
    if !r.after.is_empty() {
        let ids = r.after.iter().map(|d| match d {
            Dep::Row(old) => old.clone(),
            Dep::Job(job) => format!("工作 {job}"),
        });
        let ids = ids.collect::<Vec<_>>().join("、");
        // 舊代號是英文開頭，前面空一格；「工作 7」不用。
        let gap = if ids.starts_with("工作") { "" } else { " " };
        out.push(format!("等{gap}{ids} 做完"));
    }
    if !r.still.is_empty() {
        out.push(format!("還在等 {}（留在舊看板）", r.still.join("、")));
    }
    if !r.given_up.is_empty() {
        out.push(format!("原本等的 {} 放棄了", r.given_up.join("、")));
    }
    out.join("；")
}

/// 一行印得下的長度：只取第一行，太長的切掉。
fn short(why: &str) -> String {
    let first = why.lines().next().unwrap_or_default();
    let cut: String = first.chars().take(WHY_CHARS).collect();
    if cut.len() < why.len() {
        format!("{cut}…")
    } else {
        cut
    }
}

/// 對照表的「為什麼不搬」。
fn stay_text(ctx: &Ctx, stay: &Stay) -> String {
    match stay {
        Stay::Kept => "你點名留下".to_string(),
        Stay::Mainline(Some(label)) => format!("主線，變成標籤「{label}」"),
        Stay::Mainline(None) => "主線，標題空白，底下的沒有標籤".to_string(),
        // 只講它自己：底下各件照自己的專案也可能掛別條，看表上那件的主線欄。
        Stay::MainlineIs(Some(name)) => format!("主線，登記成「{name}」"),
        Stay::MainlineIs(None) => "主線，還沒登記".to_string(),
        // 標題空白：`--old P1=` 會被擋（名字不能空白），補法裡的名字留給他取；舊代號那層照代號找、不看名字。
        // 「不分專案」登記不了（`mainline set` 不收），不另教登記專案。
        Stay::NoMainline {
            top: Some((code, name)),
            project,
        } if name.trim().is_empty() => {
            let old = shell_word(&format!("{code}=<替它取的名字>"));
            let or = (project != NO_PROJECT).then(|| {
                let fix = mainline_fix(project, |rest| ctx.mainline_cmd(rest));
                format!("；或{}", fix.trim_start_matches('先'))
            });
            format!(
                "舊看板主線 {code} 的標題空白：先 {} 併進現有的一條{}，再跑一次",
                ctx.mainline_cmd(&format!("set <主線> --old {old}")),
                or.unwrap_or_default()
            )
        }
        Stay::NoMainline {
            top: Some((code, name)),
            ..
        } => format!(
            "舊看板主線 {code}「{name}」還沒登記：先 {} 併進現有的一條，再跑一次",
            ctx.mainline_cmd(&format!(
                "set <主線> --old {}",
                shell_word(&format!("{code}={name}"))
            ))
        ),
        Stay::NoMainline { top: None, project } if project == NO_PROJECT => {
            format!("{NO_PROJECT}又沒掛主線：先在舊看板替它掛一條主線，再跑一次")
        }
        Stay::NoMainline { top: None, project } => format!(
            "專案 {project} 還沒對到主線：{}，再跑一次",
            mainline_fix(project, |rest| ctx.mainline_cmd(rest))
        ),
        Stay::Held => "有人正在做，放掉之後再跑一次就會搬".to_string(),
        Stay::HalfDone { pr } => {
            let pr = pr.map(|n| format!("、PR {n}")).unwrap_or_default();
            format!("做到一半（有分支{pr}），留在舊流程做完")
        }
        Stay::Control => "一條管好幾條的指揮線，留在舊流程".to_string(),
        Stay::Under(boss) => format!("歸指揮線 {boss} 管，跟它一起留"),
        Stay::Odd(why) => why.clone(),
        Stay::NoTable(name) => format!("{name} 這張步驟表還沒發布過"),
        Stay::BadTable(name, why) => format!("照 {name} 這張步驟表開不了：{why}"),
        Stay::NoProject(name) => format!(
            "專案 {name} 還沒登記：{}",
            ctx.project_cmd(&format!("set {} --path <repo>", shell_word(name)))
        ),
        Stay::NotReady { project, why } => format!(
            "{why}：{}",
            ctx.project_cmd(&format!("list {}", shell_word(project)))
        ),
        Stay::Circle(with) if with.is_empty() => "在等自己做完".to_string(),
        Stay::Circle(with) => format!("跟 {} 互相等，排不出先後", with.join("、")),
        Stay::ByHand(job) => format!("你自己開過了：工作 {job}"),
    }
}

/// 沒照做：印一句為什麼，回結束碼 1。
fn not_done(why: &str) -> u8 {
    say(why);
    NOT_DONE
}
