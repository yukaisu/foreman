//! `foreman notify down`：foreman 停了、系統也不會再起它時，送一則到 Google Chat。
//!
//! 不是給人下的：由 systemd 叫（服務檔的 `OnFailure=<名字>.down.service`，`cmd_service.rs` 寫）。foreman 自己停了就送不出去，
//! 所以要另一支。當掉一次、一秒後就起來的不會叫到這裡（`RestartMode=direct`），由起來的那支自己送「停過」。
//!
//! 送之前先確認真的停著：重起時舊的那支逾時被砍也會叫起這裡，那時新的已經在跑。
//! - 問系統（`ActiveState`）：不是 `failed`、`inactive` 就不送。問不到等一下再問；最後一次還問不到就照送：
//!   這則沒有第二個人會說，寧可多送。
//! - 指令通道連得上：有人在終端機開著另一支（服務因此以結束碼 3 停下），不送。
//! - 上次說過的時間比 foreman 上次活著還晚：這次停下已經說過，不送。
//!
//! 重試：送不到、問不到時隔 20、60 秒各再試一次，還是不行回 `TRY_AGAIN`。被拒收、網址用不了不試。
//! 印的字（進系統紀錄）不帶收訊網址。

use crate::cmd_service::{Systemctl, check_name};
use crate::notify::chat::{self, Load, Sent};
use crate::notify::{read_saved, speed, state_path};
use crate::store::{Millis, writer};
use crate::{cmd_job, exit, inbox, read_file};
use std::ffi::OsString;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 第一次送之前先等多久（秒）：`restart` 的新那支還沒起來時，狀態會短暫是停的。實測 3 秒就問得到新的狀態；機器忙時誤報再加。
const FIRST: u64 = 5;
/// 沒成之後各等幾秒再試。連第一次共三次：短的斷線等得到，又不拖著系統的單位；加起來要在 `<名字>.down.service` 的時限內（`cmd_service.rs` 的 `DOWN_LIMIT_SEC`）。
const AGAIN: [u64; 2] = [20, 60];

const TEXT: &str = "foreman 停了，不會自己起來，工作都停在原地。請編輯器裡的 AI 看它為什麼停。";

struct Opts {
    db: PathBuf,
    name: String,
}

fn parse(args: &[OsString]) -> Result<Opts, String> {
    let (mut db, mut name) = (None, None);
    let Some((first, rest)) = args.split_first() else {
        return Err("notify 後面要接 down".to_string());
    };
    if first != "down" {
        return Err(format!(
            "notify 後面要接 down，給的是 {}",
            first.to_string_lossy()
        ));
    }
    for pair in rest.chunks(2) {
        let slot = match pair[0].to_str() {
            Some("--db") => &mut db,
            Some("--name") => &mut name,
            _ => return Err(format!("不認得的參數：{}", pair[0].to_string_lossy())),
        };
        let value = pair.get(1).ok_or("最後一個參數後面要接一個值")?;
        if slot.replace(value.clone()).is_some() {
            return Err(format!("{} 給了兩次", pair[0].to_string_lossy()));
        }
    }
    let (Some(db), Some(name)) = (db, name) else {
        return Err("notify down 要給 --db <資料檔> 與 --name <服務名字>".to_string());
    };
    let name = name.to_string_lossy().into_owned();
    check_name(&name)?;
    Ok(Opts {
        db: db.into(),
        name,
    })
}

/// `args` 是 `notify` 後面的參數。回結束碼。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    match parse(args) {
        Ok(o) => down(&o.db, &o.name, &Systemctl::default()),
        Err(why) => {
            eprintln!("{why}\n{usage}");
            exit::BAD_INPUT
        }
    }
}

/// 上次說「不會自己起來」是幾點：`<資料檔名>-notify-down`，跟 foreman 自己的狀態檔分開，兩支才不會互相蓋掉。
fn mark_path(db: &Path) -> PathBuf {
    writer::beside(db, "-notify-down")
}

/// 這次停下說過了沒。讀不到任何一邊都當沒說過。
fn said(db: &Path) -> bool {
    let told = read_file::read_regular(&mark_path(db), 64)
        .and_then(|(bytes, _)| read_file::text(bytes))
        .ok()
        .and_then(|t| t.trim().parse::<Millis>().ok());
    let alive = read_saved(&state_path(db)).and_then(|s| s.alive());
    matches!((told, alive), (Some(told), Some(alive)) if told >= alive)
}

pub fn down(db: &Path, name: &str, sys: &Systemctl) -> u8 {
    let to = match chat::load(&chat::webhook_path(db)) {
        Load::Off => return exit::OK,
        Load::Bad(why) => {
            eprintln!("沒送「foreman 停了」：收訊網址用不了，{why}");
            return exit::BAD_INPUT;
        }
        Load::On(to) => to,
    };
    let sleep = |sec: u64| {
        std::thread::sleep(Duration::from_millis(
            sec * 1_000 / speed().unsigned_abs().max(1),
        ));
    };
    let unit = format!("{name}.service");
    sleep(FIRST);
    // 每次沒成之後要等幾秒；最後一次後面沒有了。
    for wait in AGAIN.into_iter().map(Some).chain([None]) {
        let why = match (sys.active_state(&unit), wait) {
            (Ok(state), _) if !matches!(state.as_str(), "failed" | "inactive") => return exit::OK,
            (Err(why), Some(_)) => why,
            // 真的停著，或最後一次還是問不到。
            _ => {
                if UnixStream::connect(inbox::serve::sock_path(db)).is_ok() || said(db) {
                    return exit::OK;
                }
                match chat::send(&to, TEXT) {
                    Sent::Ok => {
                        // 記不下來只會之後多說一次。
                        let _ = std::fs::write(mark_path(db), cmd_job::now().to_string());
                        return exit::OK;
                    }
                    Sent::Refused(why) => {
                        eprintln!("沒送成「foreman 停了」：{why}");
                        return exit::BAD_INPUT;
                    }
                    Sent::Failed(why) => why,
                }
            }
        };
        eprintln!("還沒送成「foreman 停了」：{why}");
        if let Some(sec) = wait {
            sleep(sec);
        }
    }
    exit::TRY_AGAIN
}
