//! `foreman access accept`：把這台電腦現在的登入鑰匙與開機自動執行記成「你認得的」（名單見 `access.rs`）。
//!
//! 只收你本人在自己的終端機下的：AI 能自己記，這道提醒就沒用了。先整行列出來、等你打 yes，寫進去的就是印出來的那份，不重讀。
//! 不經指令通道、不動資料檔，控制程式沒開也能下。寫檔失敗不重試，印原因。
//!
//! 副作用：名單是盯著的檔（`guard/machine.rs`），AI 正在做的那一格會停下、要按〔重試〕，所以打 yes 之前先說。

use crate::access::{self, Known, Line, Spot, known_path, shown};
use crate::cmd_job;
use crate::cmd_stage;
use crate::cmd_table::say;
use crate::exit;
use crate::guard;
use crate::who::{self, Kind};
use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

/// `args` 是 `access` 後面的參數。回結束碼。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let db_flag = match parse(args) {
        Ok(db) => db,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return exit::BAD_INPUT;
        }
    };
    let env = |name| std::env::var_os(name);
    let usual = cmd_job::db_path(None, env("XDG_DATA_HOME"), env("HOME"));
    let Some(db) = db_flag.or_else(|| usual.clone()) else {
        eprintln!("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return exit::BAD_INPUT;
    };
    if let Err(why) = cmd_stage::refuse_real_db(&db) {
        eprintln!("{why}");
        return exit::BAD_INPUT;
    }
    if let Some(why) = not_a_person() {
        eprintln!("{why}沒有記。");
        return exit::BAD_INPUT;
    }
    // `--db` 打錯時不能說「記下了」：那份名單沒有人看。
    if !db.exists() {
        eprintln!("資料檔不在：{}。沒有記。", db.display());
        return exit::NOT_DONE;
    }
    match accept(&known_path(&db)) {
        Ok(Done::Nothing) => say("沒有新的，不用記。"),
        Ok(Done::Saved) if usual.as_ref() == Some(&db) => say("記下了，首頁那行一分鐘內消失。"),
        Ok(Done::Saved) => say("記下了。"),
        Err(why) => {
            eprintln!("{why}");
            return exit::NOT_DONE;
        }
    }
    exit::OK
}

enum Done {
    Nothing,
    Saved,
}

fn accept(file: &Path) -> Result<Done, String> {
    let mut now = Known::default();
    let mut found: Vec<(Spot, Vec<Line>)> = Vec::new();
    let mut unread = Vec::new();
    for (spot, lines) in access::read(&guard::home_dir().join(".ssh"), access::CRONTAB) {
        match lines {
            Ok(lines) => {
                now.put(spot, &lines);
                found.push((spot, lines));
            }
            Err(why) => unread.push(format!("讀不到 {}（{why}）", spot.name())),
        }
    }
    if !unread.is_empty() {
        return Err(format!(
            "{}。有一處看不到就不記，沒有記。",
            unread.join("、")
        ));
    }
    let old = access::load(file);
    if let Err(why) = &old {
        say(&format!(
            "原本那份紀錄讀不懂（{}），這次整份重記。",
            shown(why)
        ));
    }
    let fresh = !matches!(old, Ok(Some(_)));
    let old = old.ok().flatten().unwrap_or_default();

    let (mut new, mut gone) = (Vec::new(), Vec::new());
    for (spot, lines) in &found {
        let name = spot.name();
        for (n, line) in lines.iter().filter(|(_, l)| !old.of(*spot).contains(l)) {
            new.push(format!("  {name} 第 {n} 行：{}", shown(line)));
        }
        let left = old.of(*spot).difference(now.of(*spot));
        gone.extend(left.map(|line| format!("  {name}：{}", shown(line))));
    }
    if new.is_empty() && gone.is_empty() {
        if !fresh {
            return Ok(Done::Nothing);
        }
        say("這台電腦現在沒有登入鑰匙，也沒有開機自動執行；之後多了就會提醒。");
        return write(file, now);
    }
    for (title, lines) in [
        ("這次要記成你認得的：", &new),
        ("已經不在、會從紀錄拿掉的：", &gone),
    ] {
        if !lines.is_empty() {
            say(title);
            lines.iter().for_each(|l| say(l));
        }
    }
    say(&format!(
        "AI 正在做的工作，手上那一步會停下，首頁另外亮一行「盯著的檔被改了：{}」。\
         那是你剛認的這份：到那件工作按〔重試〕就好，不要刪檔。等沒有工作在跑時再來，大多避得開。",
        file.display()
    ));
    if new.is_empty() {
        print!("要照這樣記就打 yes：");
    } else {
        print!("全部都是你自己加的才打 yes：");
    }
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|e| format!("讀不到你打的字（{e}）。沒有記。"))?;
    if answer.trim_end_matches(['\n', '\r']) != "yes" {
        return Err("沒有記。".to_string());
    }
    write(file, now)
}

fn write(file: &Path, now: Known) -> Result<Done, String> {
    access::save(file, now)
        .map(|()| Done::Saved)
        .map_err(|why| format!("寫不進去，沒有記：{why}"))
}

/// 不是你本人在自己的終端機下的：回不收的那句話（`who::REFUSED` 開頭）。
fn not_a_person() -> Option<String> {
    if let Err(why) = who::allowed(Kind::Authority, &who::me()) {
        return Some(format!("{why}這件首頁沒有按鈕，只能在終端機下。"));
    }
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        return Some(format!(
            "{}認得哪些只能在你自己的終端機記（輸入或輸出不是終端機）。",
            who::REFUSED
        ));
    }
    None
}

fn parse(args: &[OsString]) -> Result<Option<PathBuf>, String> {
    let mut rest = args.iter();
    let (mut accept, mut db) = (false, None);
    while let Some(a) = rest.next() {
        match a.to_string_lossy().as_ref() {
            "accept" if !accept => accept = true,
            "--db" if db.is_none() => {
                db = Some(PathBuf::from(rest.next().ok_or("--db 後面要接資料檔")?));
            }
            other => return Err(format!("看不懂：{other}")),
        }
    }
    if accept {
        Ok(db)
    } else {
        Err("access 後面要接 accept".to_string())
    }
}
