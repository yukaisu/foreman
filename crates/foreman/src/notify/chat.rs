//! 把一則字送到 Google Chat 的聊天室：讀收訊網址（incoming webhook）那個檔、叫 `curl` 送、看結果。
//!
//! 收訊網址等於密碼：拿到的人都能往那個聊天室發訊息。所以：
//! - 只放在資料檔旁邊、只有本人能讀寫的檔（`webhook_path`），不放啟動參數：列出執行中的程式就看得到參數。
//! - 給 `curl` 也走標準輸入的設定檔，不寫在參數裡。`-q`：不讀使用者的 `.curlrc`（裡面可能開了把整個請求印出來）。
//! - 印得出來的東西都不帶它：`Webhook` 沒有 `Display`、`Debug` 只印「Webhook(…)」，`curl` 的錯誤輸出整個丟掉。
//!   tests/cli_notify.rs 放記號字驗。
//!
//! 重試由叫的一方管（`mod.rs`、`cmd_notify.rs`），這裡只分兩種：`Failed` 之後可能會好（連不上、逾時、408、429、5xx），
//! `Refused` 再送也一樣（其他 HTTP 碼、沒有 `curl`）。不跟著轉址，3xx 算被拒收。
//! 逾時但其實送到了，會再送一次：使用者選過寧可多發。

use crate::read_file::{is_odd, read_regular, text};
use crate::run_limited::{self, Ran};
use crate::store::{private, writer};
use foreman_core::snapshot::fingerprint;
use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Google Chat 給的收訊網址都是這個開頭。
const GOOGLE: &str = "https://chat.googleapis.com/v1/spaces/";
/// 只到這台電腦自己：測試的假收件端用。
const LOCAL: &str = "http://127.0.0.1:";
/// 收訊網址的檔最多讀多大。真的約 200 個字。
const FILE_MAX: u64 = 4 << 10;
/// `curl` 自己的時限（秒）。平常一秒內；連不上時不要拖太久。常看到「等太久沒有回應」、網路其實通時再加。
const CURL_SEC: &str = "15";
/// 整支 `curl` 最多等多久：比它自己的時限多一點，它卡住時才由這裡砍。`CURL_SEC` 改了要跟著改。
const LIMIT: Duration = Duration::from_secs(20);

/// 收訊網址那個檔：資料檔旁邊的 `<資料檔名>-chat-webhook`。
pub fn webhook_path(db: &Path) -> PathBuf {
    writer::beside(db, "-chat-webhook")
}

/// 收訊網址。故意沒有 `Display`、沒有拿出原文的公開函式（見檔頭）。
#[derive(Clone, PartialEq, Eq)]
pub struct Webhook(String);

impl std::fmt::Debug for Webhook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Webhook(…)")
    }
}

impl Webhook {
    /// 認不認得開頭、是不是只有一行；不合回為什麼，那句不帶內容。
    /// 空白與控制字元不收：夾一個換行就能往 `curl` 的設定檔多塞一行。
    pub fn parse(text: &str) -> Result<Webhook, &'static str> {
        let text = text.trim();
        if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("只能有一行網址，中間不能有空白");
        }
        // 本機那種後面一定是埠號：`127.0.0.1:1@別台` 會連到別台。
        let local = (text.strip_prefix(LOCAL))
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(port, _)| {
                port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
            });
        if !local && !text.starts_with(GOOGLE) {
            return Err(
                "不是 Google Chat 給的收訊網址（要是 https://chat.googleapis.com/v1/spaces/ 開頭）",
            );
        }
        Ok(Webhook(text.to_string()))
    }

    /// 認「換了一個網址」用的短碼，推不回網址。
    pub fn space(&self) -> String {
        fingerprint(self.0.as_bytes()).chars().take(12).collect()
    }
}

/// 收訊網址那個檔讀起來怎樣。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Load {
    /// 檔不在或是空的：不送、不提醒。
    Off,
    /// 有東西但用不了；那句不帶檔的內容。
    Bad(&'static str),
    On(Webhook),
}

pub fn load(path: &Path) -> Load {
    let bytes = match read_regular(path, FILE_MAX) {
        Ok((bytes, _)) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Load::Off,
        Err(e) if is_odd(&e) => return Load::Bad("不是一般的檔（是捷徑或資料夾）"),
        Err(e) if e.kind() == ErrorKind::InvalidData => return Load::Bad("太大，不像一行網址"),
        Err(_) => return Load::Bad("讀不到"),
    };
    match text(bytes) {
        Ok(t) if t.trim().is_empty() => Load::Off,
        Ok(t) => Webhook::parse(&t).map_or_else(Load::Bad, Load::On),
        Err(_) => Load::Bad("不是文字"),
    }
}

/// 沒有收訊網址的檔就建一個空的（只有本人能讀寫），使用者打開貼上就好；已經有的收緊權限、不動內容。
pub fn prepare(path: &Path) -> Result<(), String> {
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path);
    match made {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            private::file(path);
            Ok(())
        }
        Err(e) => Err(format!("建不了放收訊網址的檔 {}：{e}", path.display())),
    }
}

/// 送一則的結果。原因那句同一種情況一字不差（頁頂提醒靠它認是不是同一則），都不帶網址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sent {
    Ok,
    /// 再送也一樣。
    Refused(String),
    /// 等一下可能就好。
    Failed(String),
}

/// 送一則。最多等 `LIMIT`。
pub fn send(to: &Webhook, text: &str) -> Sent {
    let body = serde_json::json!({ "text": text }).to_string();
    let config = format!("url = {}\ndata-raw = {}\n", quoted(&to.0), quoted(&body));
    let mut cmd = Command::new("curl");
    cmd.args(["-q", "--config", "-", "--silent", "--globoff"])
        .args(["--max-time", CURL_SEC, "--proto", "=https,http"])
        .args(["-H", "Content-Type: application/json; charset=UTF-8"])
        .args(["-o", "/dev/null", "-w", "%{http_code}"])
        .stderr(Stdio::null());
    let out = match run_limited::run(cmd, Some(config.into_bytes()), Some(LIMIT)) {
        Ok(Ran::Done(out)) => out,
        Ok(Ran::TooLong { .. }) => return Sent::Failed("等太久沒有回應".to_string()),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Sent::Refused("這台電腦找不到 curl，裝好之後重開 foreman".to_string());
        }
        Err(_) => return Sent::Failed("curl 叫不起來".to_string()),
    };
    match (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).trim(),
    ) {
        (Some(0), code) => judge(code.parse().unwrap_or(0)),
        (Some(28), _) => Sent::Failed("等太久沒有回應".to_string()),
        _ => Sent::Failed("連不上".to_string()),
    }
}

/// 照 HTTP 碼分。
fn judge(code: u16) -> Sent {
    match code {
        200..=299 => Sent::Ok,
        408 | 429 | 500..=599 => Sent::Failed(format!("Google Chat 回 {code}")),
        0 => Sent::Failed("連不上".to_string()),
        _ => Sent::Refused(format!(
            "Google Chat 不收（回 {code}），多半是網址貼錯或被刪了"
        )),
    }
}

/// `curl` 設定檔裡的一個值：雙引號包起來，反斜線與雙引號跳脫。
/// 換行不會出現：網址不收控制字元，JSON 裡的換行已經寫成 `\n` 兩個字。
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}
