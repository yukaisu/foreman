//! 對外動作的介面，與測試用的假外界「流水帳」。
//!
//! 對外動作會改到控制程式以外的東西（開 PR、合併）。被砍掉重開時，外面可能已經做了、資料檔還沒記，
//! 所以做之前先查：鑰匙是「工作:格子名:第幾次進這一格」，同一把鑰匙做過就不再做（`program/mod.rs`）。

use serde_json::{Value, json};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 對外動作：先查、再做。錯誤是給人看的一句話；巡查當成暫時的錯，下一輪再來。
pub trait Outside {
    /// 這把鑰匙做過沒。
    fn done(&self, key: &str) -> Result<bool, String>;
    /// 做一次，記下這把鑰匙。
    fn record(&mut self, key: &str) -> Result<(), String>;
    /// 這個外界沒接上時，走到用它的那一格要停下說的原因（例如 `foreman run` 沒給 `--ledger`）。
    fn missing(&self) -> Option<String> {
        None
    }
}

/// 假外界：一個只能往後加的檔，每做一次對外動作加一行 `{"at":毫秒,"key":"..."}`。
/// 做兩次就有兩行，重複才看得出來（寫一個帶鑰匙的檔，寫兩次也只有一個檔，驗不出重複）。
/// 最後一行沒有換行結尾、而且看得出是我們寫到一半的一行（`is_half_line`）＝寫到一半就斷了
/// （強制砍、斷電、磁碟滿）：算那次沒寫，`keys` 不算它，`record` 寫之前先切掉。一行是連換行一次寫進去的，
/// 所以沒換行結尾一定是沒寫完。看不出是我們寫的（例如 `--ledger` 打錯指到別人的檔）就回錯、不動它。
/// 中間的行解不開照舊回錯：那不是被砍造成的，是檔被改壞，停下給人看（`tests/ledger_tail.rs` 守）。
/// `foreman run` 沒給 `--ledger` 時是 `AppendLog::none()`：沒有檔，用到它的格子（`fake-external`）停下說要給。
pub struct AppendLog {
    path: PathBuf,
    given: bool,
}

/// 沒給 `--ledger` 時，走到假的對外動作那一格停下說的話。
pub const NO_LEDGER: &str = "沒給 --ledger：假的對外動作（fake-external）要記在流水帳裡，用 --ledger <檔> 重開控制程式再按重試";

impl AppendLog {
    /// 檔不必先在：第一次記才建。
    pub fn new(path: PathBuf) -> AppendLog {
        AppendLog { path, given: true }
    }

    /// 沒給流水帳（見上）。
    pub fn none() -> AppendLog {
        AppendLog {
            path: PathBuf::new(),
            given: false,
        }
    }

    /// 依寫入順序的每一把鑰匙（重複的照樣列）。檔不在是空的；寫到一半的最後一段不算；
    /// 其餘有一行不是合法的（含看不出是我們寫的、沒換行結尾的最後一段）就回錯誤，不當成沒做過。
    pub fn keys(&self) -> Result<Vec<String>, String> {
        if !self.given {
            return Ok(Vec::new());
        }
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("讀不了流水帳 {}：{e}", self.path.display())),
        };
        // 最後一段沒換行結尾＝寫到一半就斷了：不算（`record` 寫之前會切掉它）。
        let (whole, tail) = text.split_at(text.rfind('\n').map_or(0, |i| i + 1));
        if !is_half_line(tail.as_bytes(), !whole.is_empty()) {
            return Err(not_ours(&self.path));
        }
        whole
            .lines()
            .enumerate()
            .map(|(n, line)| {
                let v: Value = serde_json::from_str(line)
                    .map_err(|e| format!("流水帳第 {} 行讀不懂：{e}", n + 1))?;
                v.get("key")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| format!("流水帳第 {} 行沒有 key", n + 1))
            })
            .collect()
    }
}

impl Outside for AppendLog {
    /// 每次從頭讀一遍（測試量級幾百行）。
    fn done(&self, key: &str) -> Result<bool, String> {
        Ok(self.keys()?.iter().any(|k| k == key))
    }

    /// 用讀寫＋附加模式開（要讀檔尾才知道有沒有半行）；上次寫到一半的那段先切掉，
    /// 一行先組好（含換行）、一次寫進去，寫完等磁碟確認。切跟寫之間被砍：檔是完整的幾行，下次照常。
    fn record(&mut self, key: &str) -> Result<(), String> {
        if !self.given {
            return Err(NO_LEDGER.to_string());
        }
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let line = format!("{}\n", json!({ "key": key, "at": at }));
        let fail = |e: std::io::Error| format!("寫不進流水帳 {}：{e}", self.path.display());
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(&self.path)
            .map_err(fail)?;
        cut_half_line(&mut file, &self.path)?;
        file.write_all(line.as_bytes()).map_err(fail)?;
        file.sync_data().map_err(fail)
    }

    fn missing(&self) -> Option<String> {
        (!self.given).then(|| NO_LEDGER.to_string())
    }
}

/// 我們寫的一行：`{"at":<毫秒>,"key":"<工作:格子名:第幾次>"}`。`json!` 的鍵照字母排，`at` 在 `key` 前面
/// （`serde_json` 沒開 `preserve_order`；開了這裡會對不上，`ledger_tail` 的 `every_cut_of_a_real_line…` 會紅）。
const LINE_HEAD: &[u8] = br#"{"at":"#;
const KEY_HEAD: &[u8] = br#","key":""#;
const LINE_END: &[u8] = br#""}"#;

/// 沒換行結尾的最後一段是不是我們寫到一半的一行：尾端的 0 先去掉（斷電後檔尾常留下一段 0），剩下空的，
/// 或整段照上面那一行的寫法走、在某一處斷掉（至少寫到 `at` 的第一個數字）。其他的不當成半行，
/// 免得把別人的檔當流水帳截掉；斷在前 6 個字以內的真的半行因此會回錯、停下給人看（一行是一次寫進去的，
/// 斷在那麼前面幾乎不會發生，寧可停下也不清別人的檔）。鑰匙只有小寫英文、數字、`-` 與冒號（`program/mod.rs` 組的；格子名只准小寫英文、數字、`-`）。
/// `after_line`：前面已經有完整的一行。整個檔只有一段 0 時不當半行（可能是別人預先配好空間的檔）。
fn is_half_line(tail: &[u8], after_line: bool) -> bool {
    if tail.is_empty() {
        return true;
    }
    // 斷電時可能寫了一截、後面再接一段 0：去掉尾端的 0 再比對。
    let end = tail.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
    let tail = &tail[..end];
    if tail.is_empty() {
        return after_line;
    }
    let Some(rest) = tail.strip_prefix(LINE_HEAD) else {
        return false;
    };
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 {
        return false;
    }
    let rest = &rest[digits..];
    if rest.len() <= KEY_HEAD.len() {
        return KEY_HEAD.starts_with(rest);
    }
    let Some(rest) = rest.strip_prefix(KEY_HEAD) else {
        return false;
    };
    let (key, whole) = key_prefix(rest);
    let rest = &rest[key..];
    rest.is_empty() || (whole && LINE_END.starts_with(rest))
}

/// 開頭照鑰匙「工作:格子名:第幾次」的樣子能讀幾個字，與讀到的是不是一把完整的鑰匙。
/// 工作與第幾次是數字，格子名是小寫英文、數字、`-`，各至少一個字。
fn key_prefix(bytes: &[u8]) -> (usize, bool) {
    let (mut part, mut len, mut used) = (0, 0, 0);
    for b in bytes {
        let fits = match part {
            1 => b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-',
            _ => b.is_ascii_digit(),
        };
        if fits {
            len += 1;
        } else if *b == b':' && part < 2 && len > 0 {
            (part, len) = (part + 1, 0);
        } else {
            break;
        }
        used += 1;
    }
    (used, part == 2 && len > 0)
}

fn not_ours(path: &Path) -> String {
    format!(
        "流水帳 {} 最後一行沒換行結尾、也看不出是寫到一半的一行，不當成流水帳動它：--ledger 指錯檔就改指對的檔；確定是流水帳被砍斷的最後一行，手動刪掉那一行再跑",
        path.display()
    )
}

/// 寫到一半的最後一段截掉：截到最後一個 `\n` 之後（沒有 `\n` 就截成空的；整個檔只有 0 不算半行，不截）。附加模式下截短後，
/// 之後的寫入照樣寫到新的檔尾。看不出是我們寫的就回錯、不截。整個檔讀一遍（`done` 也是每次讀整個檔）。
fn cut_half_line(file: &mut File, path: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("寫不進流水帳 {}：{e}", path.display());
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(0)).map_err(fail)?;
    file.read_to_end(&mut bytes).map_err(fail)?;
    let keep = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let tail = &bytes[keep..];
    if tail.is_empty() {
        return Ok(());
    }
    if !is_half_line(tail, keep > 0) {
        return Err(not_ours(path));
    }
    file.set_len(keep as u64).map_err(fail)
}
