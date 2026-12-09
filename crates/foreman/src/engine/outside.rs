//! 對外動作的介面，與測試用的假外界「流水帳」。
//!
//! 對外動作會改到控制程式以外的東西（開 PR、合併）。被砍掉重開時，外面可能已經做了、資料檔還沒記，
//! 所以做之前先查：鑰匙是「工作:格子:第幾次進這一格」，同一把鑰匙做過就不再做（`program.rs`）。

use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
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
/// 最後一行寫到一半（真的強制砍才碰得到）怎麼算，等真的砍掉重開的那條線定；現在讀到就回錯誤。
pub struct AppendLog {
    path: PathBuf,
}

impl AppendLog {
    /// 檔不必先在：第一次記才建。
    pub fn new(path: PathBuf) -> AppendLog {
        AppendLog { path }
    }

    /// 依寫入順序的每一把鑰匙（重複的照樣列）。檔不在是空的；有一行不是合法的就回錯誤，不當成沒做過。
    pub fn keys(&self) -> Result<Vec<String>, String> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("讀不了流水帳 {}：{e}", self.path.display())),
        };
        text.lines()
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

    /// 只用附加模式開；一行先組好（含換行）、一次寫進去，寫完等磁碟確認，少留下寫到一半的一行。
    fn record(&mut self, key: &str) -> Result<(), String> {
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let line = format!("{}\n", json!({ "key": key, "at": at }));
        let fail = |e: std::io::Error| format!("寫不進流水帳 {}：{e}", self.path.display());
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(fail)?;
        file.write_all(line.as_bytes()).map_err(fail)?;
        file.sync_data().map_err(fail)
    }
}
