//! 對外動作的介面，與測試用的假外界「流水帳」。
//!
//! 對外動作會改到控制程式以外的東西（開 PR、合併）。被砍掉重開時，外面可能已經做了、資料檔還沒記，
//! 所以做之前先查：鑰匙是「工作:格子:第幾次進這一格」，同一把鑰匙做過就不再做（`program.rs`）。

use serde_json::{Value, json};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// 對外動作：先查、再做。錯誤是給人看的一句話；巡查當成暫時的錯，下一輪再來。
pub trait Outside {
    /// 這把鑰匙做過沒。
    fn done(&self, key: &str) -> Result<bool, String>;
    /// 做一次，記下這把鑰匙。
    fn record(&mut self, key: &str) -> Result<(), String>;
}

/// 假外界：一個只能往後加的檔，每做一次對外動作加一行 `{"key": "...", "at": 毫秒}`。
/// 做兩次就有兩行，重複才看得出來（寫一個帶鑰匙的檔，寫兩次也只有一個檔，驗不出重複）。
/// 最後一行沒有換行結尾＝寫到一半就斷了（強制砍、斷電、磁碟滿）：算那次沒寫，`keys` 不算它，
/// `record` 寫之前先切掉。一行是連換行一次寫進去的，所以沒換行結尾一定是沒寫完。
/// 中間的行解不開照舊回錯：那不是被砍造成的，是檔被改壞，停下給人看（`tests/ledger_tail.rs` 守）。
pub struct AppendLog {
    path: PathBuf,
}

impl AppendLog {
    /// 檔不必先在：第一次記才建。
    pub fn new(path: PathBuf) -> AppendLog {
        AppendLog { path }
    }

    /// 依寫入順序的每一把鑰匙（重複的照樣列）。檔不在是空的；沒換行結尾的最後一段不算；
    /// 其餘有一行不是合法的就回錯誤，不當成沒做過。
    pub fn keys(&self) -> Result<Vec<String>, String> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("讀不了流水帳 {}：{e}", self.path.display())),
        };
        // 最後一段沒換行結尾＝寫到一半就斷了：不算（`record` 寫之前會切掉它）。
        let whole = match text.rfind('\n') {
            Some(i) => &text[..=i],
            None => "",
        };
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
        cut_half_line(&mut file).map_err(fail)?;
        file.write_all(line.as_bytes()).map_err(fail)?;
        file.sync_data().map_err(fail)
    }
}

/// 檔尾不是 `\n` 就截到最後一個 `\n` 之後（沒有 `\n` 就截成空的）。附加模式下截短後，之後的寫入照樣寫到新的檔尾。
/// 從檔尾往前一塊一塊讀，不讀整個檔。
fn cut_half_line(file: &mut File) -> std::io::Result<()> {
    let len = file.metadata()?.len();
    let mut end = len;
    let mut buf = [0u8; 4096];
    while end > 0 {
        let start = end.saturating_sub(buf.len() as u64);
        let chunk = &mut buf[..usize::try_from(end - start).unwrap_or(0)];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(chunk)?;
        if end == len && chunk.last() == Some(&b'\n') {
            return Ok(());
        }
        if let Some(i) = chunk.iter().rposition(|b| *b == b'\n') {
            return file.set_len(start + i as u64 + 1);
        }
        end = start;
    }
    if len > 0 {
        file.set_len(0)?;
    }
    Ok(())
}
