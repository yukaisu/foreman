//! 讀一個 AI 可能動過手腳的檔：控制程式只有一條巡查，讀檔卡住就全部停住。
//!
//! 走這裡的有哪些：用 grep 找 `read_regular`、`read_unlinked` 與 `read_linked`，不在這裡抄一份（抄過，漏了四個檔）。
//! 之後巡查要多讀一個 AI 改得到的檔也走這裡，不要直接 `std::fs::read`；
//! 巡查自己叫 git、工人每一格第一次碰控制程式那份 `.git`，用 `workspace::read_ref_soon`（有時限）。

use crate::store::Millis;
use serde::de::DeserializeOwned;
use std::fs::{File, Metadata};
use std::io::{Error, ErrorKind, Read, Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

/// 執行資料夾裡一個檔最多讀多大。2026-12-23 量真的跑過的：最大的派工單 36 KB、結果 24 KB；留四百多倍，
/// 又小到讀完、解開不會拖慢一輪。正常的結果真的被它擋到時再放寬。
pub const RUN_FILE_MAX: u64 = 16 << 20;

/// 不是一般的檔（管道、資料夾、連結、連接口）：錯誤種類固定用這個，跟磁碟一時讀不到分得開。
const ODD: ErrorKind = ErrorKind::InvalidInput;

/// 讀一個一般的檔：不跟捷徑、不等管道（看完到開檔之間被換掉也不會卡住）。回內容與權限位元。
/// 超過 `max` 位元組回 `InvalidData`：AI 能把檔換成讀不完的（`/proc` 裡有大小寫 0、內容無底的檔），全讀會吃光記憶體。
pub fn read_regular(at: &Path, max: u64) -> std::io::Result<(Vec<u8>, u32)> {
    let (file, m) = open_regular(at)?;
    Ok((read_open(file, max)?, m.mode() & 0o7777))
}

/// 同 `read_regular`，另外要求這個檔沒有別的名字（硬連結數 1），有的回 `ODD`。
/// 開檔之後才看連結數：列檔時看過、列完才被換成硬連結的也擋得住。
pub fn read_unlinked(at: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    let (file, m) = open_regular(at)?;
    if m.nlink() > 1 {
        return Err(Error::new(ODD, "有別的名字連到同一個檔（硬連結不讀）"));
    }
    read_open(file, max)
}

/// 讀一個開好的檔，超過 `max` 位元組回 `InvalidData`。
fn read_open(mut file: File, max: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.by_ref().take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("超過 {} MB", max >> 20),
        ));
    }
    Ok(bytes)
}

/// 開一個一般的檔，規矩同 `read_regular`。
fn open_regular(at: &Path) -> std::io::Result<(File, Metadata)> {
    let odd = || Error::new(ODD, "不是一般的檔（被換成管道、資料夾或連結）");
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(at);
    let file = match opened {
        Ok(f) => f,
        // 捷徑開出來是 ELOOP、連接口是 ENXIO。
        Err(e) if matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENXIO)) => return Err(odd()),
        Err(e) => return Err(e),
    };
    let m = file.metadata()?;
    if !m.is_file() {
        return Err(odd());
    }
    Ok((file, m))
}

/// 一個檔的尾端。
pub struct Tail {
    pub bytes: Vec<u8>,
    /// 前面還有、沒讀進來的。
    pub cut: bool,
    /// 最後一次被寫的時間（毫秒）。
    pub modified: Millis,
}

/// 讀檔尾最多 `max` 位元組，捷徑先走到底。前面切掉的話從下一行的開頭算起：切在一行、一個中文字的中間都不會留半截。
/// 回位元組、不換成文字：要不要容忍不是 UTF-8 的字由叫的人決定。
pub fn tail(at: &Path, max: u64) -> std::io::Result<Tail> {
    let (mut file, before) = open_regular(&at.canonicalize()?)?;
    let cut = before.len() > max;
    if cut {
        file.seek(SeekFrom::Start(before.len() - max))?;
    }
    let mut bytes = Vec::new();
    file.by_ref().take(max).read_to_end(&mut bytes)?;
    if cut {
        let first = bytes.iter().position(|b| *b == b'\n');
        bytes.drain(..first.map_or(bytes.len(), |i| i + 1));
    }
    // 讀完才看時間：讀的途中又寫進來的，時間要跟著新，不會把剛開始寫的一輪當成很久沒動。
    let modified = file.metadata()?.mtime().saturating_mul(1000);
    Ok(Tail {
        bytes,
        cut,
        modified,
    })
}

/// 同 `read_regular`，但捷徑先走到底：給使用者可能刻意用捷徑擺的檔（`CLAUDE.md` 指到 `AGENTS.md`、設定檔指到自己的設定 repo）。
/// 走到底之後才被換成捷徑的照樣不跟。
pub fn read_linked(at: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    read_regular(&at.canonicalize()?, max).map(|(bytes, _)| bytes)
}

/// 一行一筆的檔讀出來的。
#[derive(Debug)]
pub struct Each<T> {
    /// 讀得懂的，帶它是檔裡第幾行（從 1 數）。
    pub good: Vec<(u64, T)>,
    /// 第一個讀不懂的行寫成的一句；沒有壞行是空的。
    pub first_bad: Option<String>,
    /// 讀不懂的共幾行。
    pub bad: u64,
}

impl<T> Each<T> {
    /// 壞行合成一句：只有一行壞是那句，好幾行壞再接還有幾行。AI 改得到這種檔，能塞十萬行壞的，不一行一句。
    pub fn said(&self) -> Option<String> {
        let first = self.first_bad.as_ref()?;
        Some(match self.bad {
            ..=1 => first.clone(),
            n => format!("{first}，另外還有 {} 行", n - 1),
        })
    }
}

/// 讀一行一筆 JSON 的檔（只接在後面寫的那種，規矩同 `read_regular`）：壞一行不連累其他行，整個檔讀不到才回錯。
/// 檔不在是空的；沒換行結尾的最後一行是還在寫的，不算。`check` 說不行的也算讀不懂。`name` 是錯誤裡寫的檔名。
pub fn each_line<T: DeserializeOwned>(
    at: &Path,
    name: &str,
    check: impl Fn(&T) -> Result<(), String>,
) -> Result<Each<T>, String> {
    let mut out = Each {
        good: Vec::new(),
        first_bad: None,
        bad: 0,
    };
    let bytes = match read_regular(at, RUN_FILE_MAX) {
        Ok((bytes, _)) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(format!("讀不到 {name}：{e}")),
    };
    let done = bytes.iter().rposition(|b| *b == b'\n').unwrap_or(0);
    for (n, line) in (1u64..).zip(bytes[..done].split(|b| *b == b'\n')) {
        if line.trim_ascii().is_empty() {
            continue;
        }
        let read = serde_json::from_slice(line).map_err(|e| e.to_string());
        match read.and_then(|t| check(&t).map(|()| t)) {
            Ok(t) => out.good.push((n, t)),
            Err(e) => {
                out.bad += 1;
                (out.first_bad).get_or_insert_with(|| format!("{name} 第 {n} 行讀不懂：{e}"));
            }
        }
    }
    Ok(out)
}

/// 位元組換成文字；不是 UTF-8 回 `InvalidData`。
pub fn text(bytes: Vec<u8>) -> std::io::Result<String> {
    String::from_utf8(bytes).map_err(|_| Error::new(ErrorKind::InvalidData, "不是 UTF-8 文字"))
}

/// 這個錯是 `read_regular` 說的「不是一般的檔」：等下去也不會好。
pub fn is_odd(e: &Error) -> bool {
    e.kind() == ODD
}

/// 開一個新的暫存檔；上次寫到一半留下的先刪。一定是自己新建的：AI 先在那個位置放管道或連結時，
/// 直接打開會卡住巡查（控制程式在 AI 跑著時寫插話），或寫到別的檔去。
pub fn new_tmp(tmp: &Path) -> std::io::Result<std::fs::File> {
    match std::fs::remove_file(tmp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::fs::File::create_new(tmp)
}
