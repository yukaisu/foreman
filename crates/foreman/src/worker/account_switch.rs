//! AI 做到一半，這台電腦的登入換成別的帳號時記下來：換成哪個、幾點讀到的。
//! 記在執行資料夾的 `account-switches.jsonl`，一次換一行、只接在後面；沒換過就沒有這個檔。`foreman job show` 讀它。
//!
//! 記的是「登入換成誰」，不是問 AI：AI 不說自己用哪個帳號，但登入一換，開著的 AI 也跟著換。
//! 時間是讀到的那一刻。記不到的有兩種：兩次讀之間換過去又換回來；快做完才換，而工人在交出結果後、補讀完之前
//! （平常不到 0.1 秒）就被巡查請走（結果一收下就派下一格，會先收掉同一件工作的舊工人）。
//! 開始時的帳號照舊在回報、結果檔與資料檔的 `account`，這裡不動；額度記給誰、停哪個帳號也不看這裡。
//!
//! 刻意不做的：讀不到不算換，只在第一次印一行原因，下一次照常再讀。

use super::launch::Launcher;
use super::message::Order;
use super::run::{ask_account, now_ms};
use crate::read_file::{RUN_FILE_MAX, read_regular};
use crate::store::Millis;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

/// 換帳號的紀錄檔。
pub const SWITCHES_FILE: &str = "account-switches.jsonl";

/// 多久讀一次現在登入的帳號。一次執行多半 15～140 秒，再長會整段漏掉；讀一次約 0.05 秒。
/// 跟巡查記多久才重讀（`gate.rs` 的 `ACCOUNT_KEEP`）一樣長。
/// 發現常有短的執行靠最後補讀才記到、時間不夠準時調短；AI 同時跑很多、讀帳號占到電腦時調長。
/// 測試用派工單的 `account_every_ms` 調。
const EVERY: Duration = Duration::from_secs(15);

/// 結果交出去之後，最後那次讀最多等多久。平常幾十毫秒；讀的指令卡住時不為它拖住工人結束。
/// 1 秒是平常的十幾倍；讀的指令改版後變慢、常常漏掉最後一次時再調長。
const LAST_WAIT: Duration = Duration::from_secs(1);

/// 帳號最多幾個字。email 規定最長 254；AI 改得到這個檔，更長的不印到畫面上。
const ACCOUNT_CHARS: usize = 254;

/// 時間最晚到西元 9999 年底：檔裡被寫成天大的數字時，換算成幾點會算爆。
const LATEST: Millis = 253_402_300_799_999;

/// 換過一次：讀到的時間與換成的帳號。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSwitch {
    pub at: Millis,
    pub account: String,
}

/// 在工人做事期間一直看登入有沒有換的那條執行緒。丟掉就停；要停之前再讀一次用 `last`。
pub struct AccountWatch {
    stop: Sender<()>,
    done: Receiver<()>,
}

impl AccountWatch {
    /// `account` 是起 AI 前讀到的。這一種 AI 不讀帳號回 `None`、不開執行緒。
    pub fn start(
        dir: &Path,
        order: &Order,
        launcher: &Arc<dyn Launcher>,
        account: Option<&str>,
    ) -> Option<AccountWatch> {
        launcher.account_argv(&order.ai)?;
        let every = order.account_every_ms.map_or(EVERY, Duration::from_millis);
        let (stop, stopped) = mpsc::channel();
        let (tell, done) = mpsc::channel();
        let (dir, order, launcher) = (dir.to_path_buf(), order.clone(), Arc::clone(launcher));
        let mut known = Known {
            account: account.map(str::to_string),
            // 起 AI 前就讀不到的，那時已經印過。
            read_told: account.is_none(),
            write_told: false,
        };
        thread::spawn(move || {
            loop {
                let last = match stopped.recv_timeout(every) {
                    Err(RecvTimeoutError::Timeout) => false,
                    Ok(()) => true,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                if let Some(got) = ask_account(&dir, &order, launcher.as_ref()) {
                    known.look(&dir, got);
                }
                if last {
                    let _ = tell.send(());
                    return;
                }
            }
        });
        Some(AccountWatch { stop, done })
    }

    /// 讀最後一次就停：很短的執行、快做完才換的，不靠這次會漏。最多等 `LAST_WAIT`。
    /// 要在結果檔寫好之後叫，才不拖住交結果。
    pub fn last(self) {
        if self.stop.send(()).is_ok() {
            let _ = self.done.recv_timeout(LAST_WAIT);
        }
    }
}

/// 上一個知道的帳號，與兩種錯印過了沒（各只印一次，不然讀不到時每 15 秒一行）。
struct Known {
    account: Option<String>,
    read_told: bool,
    write_told: bool,
}

impl Known {
    /// 看一次讀到的：跟上一個知道的不同才記。一直沒讀到過的，第一次讀到只當比較的起點。
    fn look(&mut self, dir: &Path, got: Result<String, String>) {
        let account = match got {
            Ok(account) => account,
            Err(why) => {
                if !std::mem::replace(&mut self.read_told, true) {
                    let _ = writeln!(
                        std::io::stderr(),
                        "工人：中途讀不到帳號，這時有沒有換不知道：{why}"
                    );
                }
                return;
            }
        };
        if self.account.as_ref().is_some_and(|old| *old != account)
            && let Err(e) = append(dir, &account)
        {
            // 上一個知道的不動：下一次讀到還是不同，再寫一次。
            if !std::mem::replace(&mut self.write_told, true) {
                let _ = writeln!(std::io::stderr(), "工人：換帳號記不進 {SWITCHES_FILE}：{e}");
            }
            return;
        }
        self.account = Some(account);
    }
}

/// 一次寫一整行。
fn append(dir: &Path, account: &str) -> std::io::Result<()> {
    let switch = AccountSwitch {
        at: now_ms(),
        account: account.to_string(),
    };
    let mut line = serde_json::to_vec(&switch).map_err(std::io::Error::other)?;
    line.push(b'\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(SWITCHES_FILE))?
        .write_all(&line)
}

/// 這次執行換過哪些帳號，舊的在前。檔不在、讀不了（AI 改得到這個資料夾，可能換成別的東西）回空的；
/// 讀不懂的行、還沒寫完的最後一行略過：只給人看，壞一行不該連累整個 `job show`。
pub fn read(dir: &Path) -> Vec<AccountSwitch> {
    let bytes = read_regular(&dir.join(SWITCHES_FILE), RUN_FILE_MAX).map_or(Vec::new(), |r| r.0);
    let end = bytes.iter().rposition(|b| *b == b'\n').unwrap_or(0);
    // 照位元組切行：有一行不是文字時，只略過那一行。
    (bytes[..end].split(|b| *b == b'\n'))
        .filter_map(|l| serde_json::from_slice::<AccountSwitch>(l).ok())
        .filter(|s| (0..=LATEST).contains(&s.at))
        // 沒有半個字母或數字的（空白、看不見的字元）印出來是空的。
        .filter(|s| s.account.chars().any(char::is_alphanumeric))
        .filter(|s| s.account.chars().count() <= ACCOUNT_CHARS)
        .collect()
}
