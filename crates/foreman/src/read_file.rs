//! 讀一個 AI 可能動過手腳的檔：控制程式只有一條巡查，讀檔卡住就全部停住。
//!
//! 走這裡的：執行資料夾的檔（`worker/message.rs` 的 `read_text`、`guard` 的 `read_asks_each`）、repo 的說明檔（`watch.rs` 的
//! `repo_notes`）、改版答案（`engine/upgrade.rs`）、編輯器登記（`worker/editor.rs`）、本機保護清單（`guard/local.rs`）、
//! Claude Code 版本紀錄（`claude_versions.rs`）、盯著的檔（`guard/prints.rs`）、備份要抄的小檔（`backup.rs`）、登記的教訓檔（`worker/lessons.rs`）、舊看板（`cmd_board/read.rs`）、每日整理（`digest.rs`）。之後巡查要多讀一個 AI 改得到的檔也走這裡，
//! 不要直接 `std::fs::read`；巡查自己叫 git、工人每一格第一次碰控制程式那份 `.git`，用 `workspace::read_ref_soon`（有時限）。

use std::io::{Error, ErrorKind, Read};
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
    let odd = || Error::new(ODD, "不是一般的檔（被換成管道、資料夾或連結）");
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(at);
    let mut file = match opened {
        Ok(f) => f,
        // 捷徑開出來是 ELOOP、連接口是 ENXIO。
        Err(e) if matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENXIO)) => return Err(odd()),
        Err(e) => return Err(e),
    };
    let m = file.metadata()?;
    if !m.is_file() {
        return Err(odd());
    }
    let mut bytes = Vec::new();
    file.by_ref().take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("超過 {} MB", max >> 20),
        ));
    }
    Ok((bytes, m.mode() & 0o7777))
}

/// 同 `read_regular`，但捷徑先走到底：給使用者可能刻意用捷徑擺的檔（`CLAUDE.md` 指到 `AGENTS.md`、設定檔指到自己的設定 repo）。
/// 走到底之後才被換成捷徑的照樣不跟。
pub fn read_linked(at: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    read_regular(&at.canonicalize()?, max).map(|(bytes, _)| bytes)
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
