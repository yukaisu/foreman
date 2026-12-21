//! `foreman web pair`：打開新首頁的按鈕、拿一組配對碼；`foreman web off`：關掉按鈕、配過的瀏覽器一起失效。
//!
//! 取碼只給人在自己的終端機用，AI 拿到碼就能自己打開網頁替你按核准，所以先查四樣，中一樣就不收、也不連控制程式：
//! 1. 環境有 `CLAUDECODE`（Claude Code 裡）；2. 有 `FOREMAN_JOB` 或 `FOREMAN_RUN`（控制程式起的 AI）；
//! 3. 輸出不是終端機（AI 下指令、導到檔案都是這樣）；4. 往上找是誰起了這個指令，中間有 Claude Code 的程式
//!    （把環境變數拿掉也躲不掉這一道）。
//!
//! 例外只有測試環境的資料檔（`foreman stage init` 建的那種，見 `cmd_stage.rs`）：那裡只放 AI 自己的練習工作，
//! 四樣都不查、照給碼，讓 AI 在真瀏覽器自己驗收新版。這時送的是「測試環境取碼」，收的控制程式自己的資料檔也帶記號
//! 才給：通道被接到你那支控制程式（捷徑、中途換路徑）也拿不到你那份網頁的碼。
//!
//! 擋得住不小心，擋不住故意：AI 可以叫系統另外起一支、或自己連指令通道，歸「退不回的動作要你點頭」那一關。
//! 關掉按鈕誰都能下：只會讓能做的事變少。
//!
//! 控制程式沒開時：取碼沒用（碼只放在控制程式的記憶體裡），不收；關按鈕就直接改資料檔。

use crate::cmd_job::criteria::AI_ENV;
use crate::cmd_job::{self, Ctx};
use crate::cmd_stage;
use crate::cmd_table::say;
use crate::exit;
use crate::inbox::door::Door;
use crate::store::StoreError;
use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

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
    // 先知道是哪一份資料檔才判要不要擋：只有測試環境那份（`cmd_stage.rs`）在 Claude 裡也給碼。
    let stage = pair && cmd_stage::is_stage(&db);
    if pair {
        if stage {
            say("這是測試環境的資料檔：在 Claude 裡也給碼。");
        } else if let Some(why) = not_a_person() {
            eprintln!("不收：配對碼只能在你自己的終端機取（{why}）。沒有產生碼，也沒有打開按鈕。");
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

/// 看起來不是人在自己的終端機下的：回為什麼。
fn not_a_person() -> Option<String> {
    let has = |name: &&str| std::env::var_os(name).is_some();
    if has(&"CLAUDECODE") {
        return Some("這裡是 Claude Code 的環境".to_string());
    }
    if let Some(name) = AI_ENV.iter().find(|n| has(n)) {
        return Some(format!("環境裡有 {name}，這是控制程式起的 AI 的環境"));
    }
    if !std::io::stdout().is_terminal() {
        return Some("輸出不是終端機".to_string());
    }
    under_claude(&proc_root(), std::process::id())
        .then(|| "這個指令是從 Claude Code 底下起的".to_string())
}

/// 測試用：換一個假的 `/proc`，因為測試自己常常就是在 Claude Code 裡跑。正式建置沒有這個開關
/// （`tests/linger_switch_debug_only.rs` 守）。
#[cfg(debug_assertions)]
fn proc_root() -> PathBuf {
    std::env::var_os("FOREMAN_TEST_PROC").map_or_else(|| PathBuf::from("/proc"), PathBuf::from)
}

#[cfg(not(debug_assertions))]
fn proc_root() -> PathBuf {
    PathBuf::from("/proc")
}

/// 從 `pid` 往上一層一層找父行程，有一層是 Claude Code 就回真。認法：執行檔的路徑有一段叫 `claude`
/// （裝在 `~/.local/share/claude/versions/<版本>`，執行檔本身叫版本號），或行程名叫 `claude`。
/// 讀不到某一層（別人的行程、剛好結束）就停在那裡、當沒有：這道只防不小心，不因為讀不到就擋人。
pub fn under_claude(proc: &Path, mut pid: u32) -> bool {
    // 父行程的編號不保證比較小，怕剛好繞圈：最多看這麼多層，正常不到二十層。
    for _ in 0..256 {
        let dir = proc.join(pid.to_string());
        let exe = std::fs::read_link(dir.join("exe")).unwrap_or_default();
        if exe.iter().any(|part| part == "claude") {
            return true;
        }
        let Ok(stat) = std::fs::read_to_string(dir.join("stat")) else {
            return false;
        };
        // `<pid> (<行程名>) <狀態> <父行程> …`：行程名裡可能有空白與括號，從最後一個 `)` 切。
        let Some((head, rest)) = stat.rsplit_once(')') else {
            return false;
        };
        if head
            .split_once('(')
            .is_some_and(|(_, name)| name == "claude")
        {
            return true;
        }
        match rest.split_whitespace().nth(1).and_then(|p| p.parse().ok()) {
            Some(up) if up > 0 => pid = up,
            _ => return false,
        }
    }
    false
}
