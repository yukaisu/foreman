//! 配對：使用者在自己的終端機取一組 8 位數的碼，在網頁輸入，換一把鑰匙存在那個瀏覽器；之後會改東西的按鈕要帶鑰匙才收。
//! 擋的是 AI 自己打開網頁替使用者按：它拿不到碼（取碼那邊怎麼擋見 `cmd_web.rs`）。
//!
//! - 碼只在記憶體，不寫資料檔、不印：AI 讀得到那兩處。用過、再取一次碼、關掉按鈕、控制程式重開，舊的就作廢；不會過期。
//! - 同一組碼猜錯 `MAX_FAILS` 次就不再收，再取一次碼才解開；已經配好的不受影響。
//! - 鑰匙只存指紋（SHA-256）在資料檔，重開照用；關掉按鈕時全部作廢。
//! - 取碼、配對、關按鈕三件事共用一把鎖、一次一件：配對做到一半時關按鈕，要嘛先配好再一起作廢，要嘛碼已經沒了。
//!
//! AI 不經指令、直接連指令通道要碼：控制程式認得出連進來的是誰，不給（`inbox::serve`）。
//! 保護不到：AI 用的是同一個帳號，自己寫程式改資料檔塞一把鑰匙擋不住；直接寫出來的指令由 `guard/` 擋。

use crate::store::read::Reader;
use crate::store::writer::Handle;
use crate::store::{Millis, StoreError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt::Write;
use std::io::Read;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// 同一組碼猜錯幾次就不再收（跟舊的看板網頁一樣）。一億組裡猜 5 次，猜中的機會是兩千萬分之一；
/// 放大到一般人打錯字也夠用。
pub const MAX_FAILS: u8 = 5;

/// 取碼回給終端機的：碼，與網頁的網址。刻意不給 `Debug`：少一條不小心把碼印出來的路。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairCode {
    pub code: String,
    pub url: String,
}

/// 配對的結果。
pub enum Redeem {
    /// 配好了，帶鑰匙（只有這一次拿得到原文）。
    Paired(String),
    ButtonsOff,
    Locked,
    CodeUsed,
    /// 碼不對，這是第幾次。
    BadCode(u8),
}

#[derive(Default)]
struct Code {
    code: Option<String>,
    used: bool,
    fails: u8,
}

pub struct Pairing {
    /// 網頁起來了：網址；沒起來：為什麼。埠綁到了、後端卻起不來時由 `went_down` 改掉。
    up: Mutex<Result<String, String>>,
    now: Mutex<Code>,
}

impl Pairing {
    pub fn new(up: Result<String, String>) -> Pairing {
        Pairing {
            up: Mutex::new(up),
            now: Mutex::default(),
        }
    }

    /// 埠綁到了、網頁後端卻沒起來：之後取碼照實說，不叫人去一個沒人回的網址。
    pub fn went_down(&self, why: String) {
        *self.up.lock().unwrap_or_else(PoisonError::into_inner) = Err(why);
    }

    /// 拿著鎖的執行緒當掉過也照用：裡面只有三個值，最壞是那組碼要再取一次。
    fn lock(&self) -> MutexGuard<'_, Code> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 打開按鈕、產一組新碼（舊的作廢、猜錯次數歸零）。網頁沒起來不給：配了也用不到。
    pub fn issue(&self, h: &Handle) -> Result<PairCode, StoreError> {
        let url = self
            .up
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .map_err(|why| StoreError::Inbox(format!("網頁沒起來：{why}，配了也用不到")))?;
        let mut now = self.lock();
        let code = format!("{:08}", u64::from_le_bytes(random()?) % 100_000_000);
        h.web_open()?;
        *now = Code {
            code: Some(code.clone()),
            used: false,
            fails: 0,
        };
        Ok(PairCode { code, url })
    }

    /// 關掉按鈕、配過的全部作廢、手上的碼也作廢。回作廢幾個。
    pub fn off(&self, h: &Handle) -> Result<usize, StoreError> {
        let mut now = self.lock();
        let gone = h.web_off()?;
        *now = Code::default();
        Ok(gone)
    }

    /// 拿碼換鑰匙。鑰匙的指紋寫進資料檔之後才算用掉這組碼：寫失敗時同一組還能再試。
    pub fn redeem(&self, h: &Handle, reader: &Reader, given: &str) -> Result<Redeem, StoreError> {
        let mut now = self.lock();
        if !reader.web_state()?.buttons_open {
            return Ok(Redeem::ButtonsOff);
        }
        if now.fails >= MAX_FAILS {
            return Ok(Redeem::Locked);
        }
        let right = match &now.code {
            Some(code) if !now.used => same(code.as_bytes(), given.trim().as_bytes()),
            // 用過了，或控制程式重開後還沒取過：都是「再取一次碼」。
            _ => return Ok(Redeem::CodeUsed),
        };
        if !right {
            now.fails += 1;
            return Ok(Redeem::BadCode(now.fails));
        }
        let key = hex(&random::<32>()?);
        if !h.add_key(print_of(&key))? {
            return Ok(Redeem::ButtonsOff);
        }
        now.used = true;
        Ok(Redeem::Paired(key))
    }
}

/// 帶來的鑰匙現在有沒有效。長相不對（不是 64 個十六進位字）的直接算沒有，不去算、不去查。
pub fn valid(reader: &Reader, key: Option<&str>) -> Result<bool, StoreError> {
    match key {
        Some(k) if k.len() == 64 && k.bytes().all(|b| b.is_ascii_hexdigit()) => {
            reader.key_valid(&print_of(k))
        }
        _ => Ok(false),
    }
}

/// 控制程式這次起來的編號：時間加 4 個亂數字。只讓網頁知道要重拿，不當憑證。
pub fn boot_id(now: Millis) -> Result<String, StoreError> {
    Ok(format!("b-{now}-{}", hex(&random::<2>()?)))
}

fn print_of(key: &str) -> String {
    hex(&Sha256::digest(key.as_bytes()))
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// 每個字都比完才回，不在第一個不同的字就停：花的時間看不出對了幾個字。
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

fn random<const N: usize>() -> Result<[u8; N], StoreError> {
    let mut out = [0; N];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut out))
        .map_err(|e| StoreError::Io(format!("拿不到亂數：{e}")))?;
    Ok(out)
}
