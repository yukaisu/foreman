//! `foreman backup`：把資料檔備份一份到另一顆硬碟。怎麼做、哪些錯再跑一次會不一樣，見 `backup.rs`。
//!
//! `foreman backup put-back`：把備份裡還沒推的改動放回工作的資料夾（`backup_put_back.rs`）。結束碼：0 全部放回、本來就在或不用放
//! （備份時就已經結束的，放不回來也算不用放），1 有還沒結束的放不回來或這次沒放成的，2 給錯備份、資料檔對不上（什麼都沒寫），3 控制程式開著。
//!
//! 做備份的結束碼從 `exit.rs` 拿：0 做好、2 參數或原檔錯（也含工作裡的 AI 下的：什麼都不寫）、75 沒做成。
//! 真正的工作在另一條執行緒：放備份的硬碟卡住時，滿 `backup::WAIT` 就回 75，不讓換新版一直等。
//! 刻意不處理：硬碟卡到連強制砍都砍不掉時，這支自己也結束不了（作業系統的行為，README〈備份與還原〉寫怎麼辦）。

use crate::backup::{self, Failed, Kind, Made, Order};
use crate::backup_put_back::{self, Refused};
use crate::backup_work::Limits;
use crate::cmd_job;
use crate::cmd_table::say;
use crate::exit;
use crate::guard::local::config_home;
use crate::who;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

/// 最多做多久（`backup::WAIT`）；測試用 `FOREMAN_TEST_BACKUP_WAIT_MS` 縮短。
fn wait() -> Duration {
    std::env::var("FOREMAN_TEST_BACKUP_WAIT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(backup::WAIT, Duration::from_millis)
}

#[derive(Default)]
struct Flags {
    db: Option<PathBuf>,
    to: Option<PathBuf>,
    keep: Vec<PathBuf>,
}

pub fn main(args: &[OsString], usage: &str) -> u8 {
    if args.first().is_some_and(|a| a == "put-back") {
        return put_back(&args[1..], usage);
    }
    let (flags, to) = match parse(args) {
        Ok(v) => v,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return exit::BAD_INPUT;
        }
    };
    let db = match allowed_db(flags.db.as_deref()) {
        Ok(db) => db,
        Err(code) => return code,
    };
    let now = cmd_job::clock()();
    let config = config_home(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    );
    let (send, done) = mpsc::channel();
    std::thread::spawn(move || {
        let order = Order {
            db: &db,
            to: &to,
            kind: Kind::Manual,
            now,
            program: &flags.keep,
            limits: Limits::default(),
            config: config.as_deref(),
        };
        // 收的那頭等不到、先走了也沒關係：整支程式跟著結束。
        let _ = send.send(backup::make(&order, &mut |line| say(line)));
    });
    let wait = wait();
    match done.recv_timeout(wait) {
        Ok(Ok(Made { dir, note })) => {
            // 還沒推的改動有沒留到的：備份照樣算做好（結束碼 0），一件一行說清楚。
            for left in &note.left_out {
                say(&left.say());
            }
            if note.left_out_more > 0 {
                say(&format!("還有 {} 件也沒留到", note.left_out_more));
            }
            for on in &note.on_github {
                say(&on.say());
            }
            say(&format!(
                "備份好了：{}（第 {} 版、{} 件工作）",
                dir.display(),
                note.schema,
                note.jobs
            ));
            exit::OK
        }
        Ok(Err(Failed::BadInput(why))) => {
            eprintln!("{why}");
            exit::BAD_INPUT
        }
        Ok(Err(Failed::Source(why))) => {
            eprintln!("{why}。路徑沒打錯的話，資料檔可能壞了或被刪了，看 README〈備份與還原〉");
            exit::BAD_INPUT
        }
        Ok(Err(Failed::Damaged(why))) => not_made(&format!(
            "{why}。資料檔本身可能壞了，看 README〈備份與還原〉"
        )),
        Ok(Err(Failed::NotMade(why))) => not_made(&why),
        Err(mpsc::RecvTimeoutError::Timeout) => not_made(&format!(
            "滿 {} 秒還沒好，放備份的硬碟可能卡住了",
            wait.as_secs()
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => not_made("做到一半程式自己出錯（原因在上面）"),
    }
}

/// 認人、找資料檔、開發版不碰正式那份；不行就印原因、回結束碼。
/// 工作裡的 AI 不准：舊的備份會被它擠掉，放回會動到別件工作的資料夾。
fn allowed_db(flag: Option<&Path>) -> Result<PathBuf, u8> {
    let refused = |why: &str| {
        eprintln!("{why}");
        exit::BAD_INPUT
    };
    who::allowed(who::Kind::Open, &who::me()).map_err(|why| refused(&why))?;
    let (xdg, home) = (std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"));
    let db = cmd_job::db_path(flag, xdg, home)
        .ok_or_else(|| refused("找不到資料檔在哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME"))?;
    crate::cmd_stage::refuse_real_db(&db).map_err(|why| refused(&why))?;
    Ok(db)
}

/// `foreman backup put-back`（`backup_put_back.rs`）。不設時限：人在前面看，每件開始抓主分支就印一行。
fn put_back(args: &[OsString], usage: &str) -> u8 {
    let (from, db) = match parse_put_back(args) {
        Ok(v) => v,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return exit::BAD_INPUT;
        }
    };
    let db = match allowed_db(db.as_deref()) {
        Ok(db) => db,
        Err(code) => return code,
    };
    let order = backup_put_back::Order {
        from: &from,
        db: &db,
    };
    match backup_put_back::put_back(&order, &mut |line| say(line)) {
        Ok(done) if done.all() => exit::OK,
        Ok(_) => exit::NOT_DONE,
        Err(Refused::BadInput(why)) => {
            eprintln!("{why}");
            exit::BAD_INPUT
        }
        Err(Refused::Busy(why)) => {
            eprintln!("{why}");
            exit::BUSY
        }
        Err(Refused::NotMade(why)) => {
            eprintln!("沒做完：{why}。修好再跑一次，已經放好的不會重做");
            exit::NOT_DONE
        }
    }
}

/// 收 `--from <備份>`（一定要給）、`--db <資料檔>`。
fn parse_put_back(args: &[OsString]) -> Result<(PathBuf, Option<PathBuf>), String> {
    let (mut from, mut db) = (None, None);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let flag = flag.to_string_lossy();
        let slot = match flag.as_ref() {
            "--from" => &mut from,
            "--db" => &mut db,
            other => return Err(format!("不認得的參數：{other}")),
        };
        let value = (it.next())
            .filter(|v| !v.is_empty() && !v.to_string_lossy().starts_with("--"))
            .ok_or_else(|| format!("{flag} 後面要接一個值"))?;
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(format!("{flag} 給了兩次"));
        }
    }
    Ok((from.ok_or("要給 --from <哪一份備份>")?, db))
}

fn not_made(why: &str) -> u8 {
    eprintln!("備份沒做成：{why}。資料檔沒動。");
    exit::TRY_AGAIN
}

/// 收 `--to <資料夾>`（一定要給）、`--db <資料檔>`、`--keep <檔>`（可以好幾個，檔名不能一樣）。
fn parse(args: &[OsString]) -> Result<(Flags, PathBuf), String> {
    let mut flags = Flags::default();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let flag = flag.to_string_lossy();
        let slot = match flag.as_ref() {
            "--db" => Some(&mut flags.db),
            "--to" => Some(&mut flags.to),
            "--keep" => None,
            other => return Err(format!("不認得的參數：{other}")),
        };
        let value = (it.next())
            .filter(|v| !v.is_empty() && !v.to_string_lossy().starts_with("--"))
            .map(PathBuf::from)
            .ok_or_else(|| format!("{flag} 後面要接一個值"))?;
        match slot {
            Some(Some(_)) => return Err(format!("{flag} 給了兩次")),
            Some(slot) => *slot = Some(value),
            None if (flags.keep.iter()).any(|k| k.file_name() == value.file_name()) => {
                return Err(format!("--keep 給了兩個同名的檔：{}", value.display()));
            }
            None => flags.keep.push(value),
        }
    }
    let to = (flags.to.take()).ok_or("要給 --to <放備份的資料夾>")?;
    Ok((flags, to))
}
