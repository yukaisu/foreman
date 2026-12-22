//! `foreman web pair`：打開新首頁的按鈕、拿一組配對碼；`foreman web off`：關掉按鈕、配過的瀏覽器一起失效。
//!
//! 取碼只給你本人在自己的終端機用，AI 拿到碼就能自己打開網頁替你按核准，所以先查兩樣，中一樣就不收、也不連控制程式：
//! 1. 是不是你本人下的（`who`：工作裡的 AI、編輯器裡的 AI 都不收；它在不在你登入那一組、環境、上層有沒有 Claude Code）；
//! 2. 輸出是不是終端機（AI 下指令、導到檔案都不是）。
//!
//! 控制程式收到要求時會再認一次連進來的是誰（`inbox::serve`），AI 繞過指令、直接連指令通道要碼也不給。
//!
//! 例外只有測試環境的資料檔（`foreman stage init` 建的那種，見 `cmd_stage.rs`）：那裡只放 AI 自己的練習工作，
//! 你本人與編輯器裡的 AI 照給碼（工作裡的 AI 不給），讓驗收的 AI 在真瀏覽器自己驗新版。這時送的是「測試環境取碼」，
//! 收的控制程式自己的資料檔也帶記號才給：通道被接到你那支控制程式（捷徑、中途換路徑）也拿不到你那份網頁的碼。
//!
//! AI 直接改資料檔塞一把配對鑰匙：讀寫檔工具與直接寫出來的指令由 `guard/` 擋；它自己寫程式去改的擋不住
//! （README〈AI 擋得住與擋不住的〉）。
//! 關掉按鈕你本人與編輯器裡的 AI 都能下：只會讓能做的事變少；工作裡的 AI 下的不收。
//!
//! 控制程式沒開時：取碼沒用（碼只放在控制程式的記憶體裡），不收；關按鈕就直接改資料檔。

use crate::cmd_job::{self, Ctx};
use crate::cmd_stage;
use crate::cmd_table::say;
use crate::exit;
use crate::inbox::door::Door;
use crate::store::StoreError;
use crate::who::{self, Kind};
use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::PathBuf;

/// `args` 是 `web` 後面的參數。回結束碼。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let (pair, db_flag) = match parse(args) {
        Ok(all) => all,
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
    // 先知道是哪一份資料檔才判要不要擋：只有測試環境那份（`cmd_stage.rs`）編輯器裡的 AI 也給碼。
    let stage = pair && cmd_stage::is_stage(&db);
    if pair {
        if stage {
            if let Err(why) = who::allowed(Kind::StagePair, &who::me()) {
                eprintln!("{why}沒有產生碼，也沒有打開按鈕。");
                return exit::BAD_INPUT;
            }
            say("這是測試環境的資料檔：編輯器裡的 AI 也給碼。");
        } else if let Some(why) = not_a_person() {
            eprintln!("{why}沒有產生碼，也沒有打開按鈕。");
            return exit::BAD_INPUT;
        }
    }
    // 先看在不在：直接去開會建出一個空的資料檔。
    if !db.exists() {
        eprintln!(
            "資料檔還不在：{}；先用 foreman job new 開一件工作",
            db.display()
        );
        return exit::NOT_DONE;
    }
    let ctx = Ctx { db, db_flag };
    let door = match Door::open(&ctx.db, cmd_job::clock()) {
        Ok(door) => door,
        Err(e) => return cmd_job::report(&ctx, &e).max(exit::BAD_INPUT),
    };
    if pair {
        let got = if stage {
            door.web_pair_stage()
        } else {
            door.web_pair()
        };
        match got {
            Ok(Some(got)) => {
                say(&format!("網頁按鈕打開了。配對碼：{}", got.code));
                say(&format!(
                    "到 {} 頁頂輸入。只給你自己的瀏覽器用，不要貼給 Claude；",
                    got.url
                ));
                say("用過一次就作廢，要配第二個瀏覽器再下一次這個指令。");
                exit::OK
            }
            Ok(None) => {
                eprintln!("控制程式沒在跑，先起它（foreman run 或常駐服務）再下這個指令");
                exit::NOT_DONE
            }
            Err(e) => failed(&ctx, &e),
        }
    } else {
        match door.web_off() {
            Ok(gone) => {
                let who = match gone {
                    0 => "沒有配過的瀏覽器".to_string(),
                    n => format!("配過的 {n} 個瀏覽器一起失效"),
                };
                say(&format!(
                    "網頁按鈕關掉了，{who}。要再用就下 foreman web pair。"
                ));
                exit::OK
            }
            Err(e) => failed(&ctx, &e),
        }
    }
}

/// 沒等到回覆時，這兩個指令重下一次都沒有壞處，所以不照 `job` 的講法叫人先去找那件工作。
fn failed(ctx: &Ctx, e: &StoreError) -> u8 {
    if matches!(e, StoreError::NoReply { .. }) {
        eprintln!("沒等到控制程式回覆，不知道做了沒；再下一次這個指令就好");
        return cmd_job::code(e);
    }
    cmd_job::report(ctx, e)
}

/// 回（是不是取碼, `--db` 給的資料檔）。
fn parse(args: &[OsString]) -> Result<(bool, Option<PathBuf>), String> {
    let pair = match args.first().map(|a| a.to_string_lossy()) {
        Some(a) if a == "pair" => true,
        Some(a) if a == "off" => false,
        Some(a) => return Err(format!("web 後面要接 pair 或 off，給的是 {a}")),
        None => return Err("web 後面要接 pair 或 off".to_string()),
    };
    match &args[1..] {
        [] => Ok((pair, None)),
        [flag, db] if flag == "--db" => Ok((pair, Some(db.into()))),
        [flag] if flag == "--db" => Err("--db 後面要接一個值".to_string()),
        [other, ..] => Err(format!("不認得的參數：{}", other.to_string_lossy())),
    }
}

/// 不是你本人在自己的終端機下的：回不收的那句話（`who::REFUSED` 開頭）。
fn not_a_person() -> Option<String> {
    if let Err(why) = who::allowed(Kind::Authority, &who::me()) {
        return Some(why);
    }
    if !std::io::stdout().is_terminal() {
        return Some(format!(
            "{}配對碼只能在你自己的終端機取（輸出不是終端機）。",
            who::REFUSED
        ));
    }
    None
}
