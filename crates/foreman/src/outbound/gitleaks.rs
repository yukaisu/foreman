//! 整支程式起 gitleaks 的唯一一處（`tests/only_outbound_sends.rs` 數 `Command::new(` 守）。
//!
//! 怎麼叫（12-21 對 gitleaks 8.30.1 實測過這組參數）：
//! - 叫之前重算執行檔的 SHA-256，跟啟動時記下的（`OutboundSpec::sha256`）不一樣 → 出錯、不查也不推。
//! - 規則檔（`crates/foreman/gitleaks.toml`，編進程式）與一個空的忽略檔寫進新開的暫存資料夾，工作目錄設在那裡：
//!   帶 `--config` 時資料夾裡的 `.gitleaks.toml` 不會被讀；`--gitleaks-ignore-path <空檔>` 讓 repo 的 `.gitleaksignore` 不算；
//!   `--ignore-gitleaks-allow` 讓行尾的 `gitleaks:allow` 失效。拿掉 `GITLEAKS_` 開頭的環境變數（不讓外面改設定）。
//! - 結束碼 0 → 乾淨；42（`--exit-code 42`）→ 讀標準輸出的 JSON；其他、超過時限（砍掉）、JSON 讀不懂、行號對不回去 → 出錯。
//! - 命中取 `RuleID`、`StartLine`、`EndLine`。推送、開 PR 那邊帶 `--redact`，`Secret` 欄是遮掉的。只有合併前查別人推的提交
//!   （`Show::Secret`）不帶、讀 `Secret`：要拿它跟提交標題、檔名比，同一串值就不寫進原因。它包在 `Secret` 型別裡，
//!   只留在記憶體、印不出來、不寫檔。出錯原因只寫哪一種錯與結束碼，
//!   不附 gitleaks 的輸出原文（可能夾著那串值）。

use super::OutboundSpec;
use serde_json::Value;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// 編進程式的規則檔（見檔頭）。
pub const RULES: &str = include_str!("../../gitleaks.toml");

/// 找到時 gitleaks 回的結束碼（`--exit-code` 指定的）。
const FOUND: i32 = 42;

/// gitleaks 跑超過這麼久就砍掉、算出錯。2 分鐘：本機實測一次約 0.1 秒，很大的一次推送（幾萬行）也只要幾秒；
/// 卡住（機器忙到不行、gitleaks 壞掉）時不讓推送那格一直佔著。常常大推送被這個打斷時再放寬。
pub const LIMIT: Duration = Duration::from_secs(120);

/// 一筆命中：從第幾行到第幾行（從 1 起算）、規則名。值寫在變數名的下一行時（YAML、JSON 常見）`first` 是變數名那行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawHit {
    pub first: usize,
    pub last: usize,
    pub rule: String,
    /// `Show::Secret` 時查到的那串值（gitleaks 自己解開 base64 的，是解開後的）；沒給是 `None`。
    pub secret: Option<Secret>,
}

/// 查到的那串值。`Debug` 不印內容。
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub(super) Vec<u8>);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(不印)")
    }
}

/// 要不要拿查到的那串值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    Redacted,
    Secret,
}

/// 查完的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scan {
    Clean,
    Hits(Vec<RawHit>),
    /// 沒查完：原因（不附 gitleaks 的輸出原文）、是不是逾時（放棄收尾時逾時會再試，其他一律停）。
    Error {
        why: String,
        timeout: bool,
    },
}

/// 檔案內容的 SHA-256（十六進位）。讀不到回錯。
pub fn fingerprint(path: &Path) -> Result<String, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("讀不了 gitleaks（{}）：{e}", path.display()))?;
    Ok(foreman_core::snapshot::fingerprint(&bytes))
}

/// 查 `text`（`lines` 行，一行一筆）。見檔頭。
pub fn scan(spec: &OutboundSpec, text: &[u8], lines: usize, show: Show) -> Scan {
    let error = |why: String| Scan::Error {
        why,
        timeout: false,
    };
    match fingerprint(&spec.gitleaks) {
        Err(why) => return error(why),
        Ok(now) if now != spec.sha256 => {
            return error(format!(
                "gitleaks（{}）跟控制程式啟動時記下的不一樣（被換過或升級過）；確定是你自己換的就重起控制程式",
                spec.gitleaks.display()
            ));
        }
        Ok(_) => {}
    }
    let dir = match Scratch::new() {
        Ok(d) => d,
        Err(why) => return error(why),
    };
    let (config, ignore) = (dir.0.join("rules.toml"), dir.0.join("ignore"));
    if let Err(e) = std::fs::write(&config, RULES).and_then(|()| std::fs::write(&ignore, "")) {
        return error(format!("寫不了 gitleaks 的暫存設定：{e}"));
    }
    let mut cmd = Command::new(&spec.gitleaks);
    cmd.arg("stdin")
        .arg("--config")
        .arg(&config)
        .arg("--gitleaks-ignore-path")
        .arg(&ignore)
        .args([
            "--ignore-gitleaks-allow",
            "--no-banner",
            "--log-level",
            "error",
            "--report-format",
            "json",
            "--report-path",
            "-",
            "--exit-code",
            "42",
        ])
        .args((show == Show::Redacted).then_some("--redact"))
        .current_dir(&dir.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("GITLEAKS_") {
            cmd.env_remove(k);
        }
    }
    let limit = spec.timeout_ms.map_or(LIMIT, Duration::from_millis);
    let (code, out) = match run(cmd, text, limit) {
        Ok(Some(r)) => r,
        Ok(None) => {
            return Scan::Error {
                why: format!("gitleaks 跑超過 {} 秒，砍掉了", limit.as_secs()),
                timeout: true,
            };
        }
        Err(why) => return error(why),
    };
    match code {
        Some(0) => Scan::Clean,
        Some(FOUND) => match read_hits(&out, lines, show) {
            Ok(hits) => Scan::Hits(hits),
            Err(why) => error(why),
        },
        Some(c) => error(format!("gitleaks 回結束碼 {c}（不是 0 或 {FOUND}）")),
        None => error("gitleaks 被訊號結束，沒有結束碼".to_string()),
    }
}

/// 讀 gitleaks 的 JSON：每筆的規則名與行號。讀不懂、行號不在 1..=`lines` 回錯（不附原文）。
fn read_hits(out: &[u8], lines: usize, show: Show) -> Result<Vec<RawHit>, String> {
    let v: Value = serde_json::from_slice(out).map_err(|_| "gitleaks 的輸出讀不懂".to_string())?;
    let rows = v.as_array().ok_or("gitleaks 的輸出不是清單")?;
    let mut hits = Vec::new();
    for r in rows {
        let rule = r["RuleID"].as_str().ok_or("gitleaks 的輸出少了 RuleID")?;
        let line = r["StartLine"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("gitleaks 的輸出少了 StartLine")?;
        if line == 0 || line > lines {
            return Err(format!(
                "gitleaks 說第 {line} 行，送去的只有 {lines} 行，對不回去"
            ));
        }
        // 沒給或給得比起始行小就當成一行；超過送去的行數就算到最後一行。
        let last = r["EndLine"].as_u64().and_then(|n| usize::try_from(n).ok());
        hits.push(RawHit {
            first: line,
            last: last.unwrap_or(line).clamp(line, lines),
            rule: rule.to_string(),
            secret: (show == Show::Secret)
                .then(|| r["Secret"].as_str())
                .flatten()
                .filter(|s| !s.is_empty())
                .map(|s| Secret(s.as_bytes().to_vec())),
        });
    }
    if hits.is_empty() {
        return Err(format!("gitleaks 回結束碼 {FOUND} 卻沒列出任何一筆"));
    }
    Ok(hits)
}

/// 跑完的（結束碼（被訊號結束是空的）, 標準輸出）。
type Ran = (Option<i32>, Vec<u8>);

/// 起程式、送標準輸入、收標準輸出；超過 `limit` 砍掉回 `Ok(None)`。
fn run(mut cmd: Command, input: &[u8], limit: Duration) -> Result<Option<Ran>, String> {
    let mut child = cmd.spawn().map_err(|e| format!("起不了 gitleaks：{e}"))?;
    let mut stdin = child.stdin.take().ok_or("拿不到 gitleaks 的標準輸入")?;
    let mut stdout = child.stdout.take().ok_or("拿不到 gitleaks 的標準輸出")?;
    let input = input.to_vec();
    // 另開執行緒送與收：內容大時兩邊都會塞住，同一條執行緒先寫完再讀會卡死。送到一半它結束了（管線斷掉）不算錯，看結束碼。
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let began = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if began.elapsed() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                // 不等送與收那兩條執行緒：它自己另起的程式可能還握著管線，等下去會跟著卡住；兩條各自在管線關掉時結束。
                return Ok(None);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(format!("等 gitleaks 結束時出錯：{e}")),
        }
    };
    let _ = writer.join();
    let out = reader.join().unwrap_or_default();
    Ok(Some((status.code(), out)))
}

/// 一次查用的暫存資料夾，用完刪掉（刪不掉吞掉：裡面只有規則檔與空檔）。
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "foreman-gitleaks-{}-{}-{}",
            std::process::id(),
            crate::worker::run::now_ms(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir)
            .map_err(|e| format!("開不了 gitleaks 的暫存資料夾 {}：{e}", dir.display()))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 規則名翻成白話；不認得的照原名。
pub fn say_rule(rule: &str) -> String {
    let plain = match rule {
        r if r.starts_with("github-") => "GitHub 權杖",
        r if r.starts_with("gitlab-") => "GitLab 權杖",
        r if r.starts_with("aws-") => "AWS 金鑰",
        r if r.starts_with("gcp-") || r.starts_with("google-") => "Google 雲端金鑰",
        r if r.starts_with("slack-") => "Slack 權杖",
        r if r.starts_with("openai-") || r.starts_with("anthropic-") => "AI 服務的金鑰",
        r if r.starts_with("stripe-") => "Stripe 金鑰",
        "private-key" => "私鑰",
        "jwt" | "jwt-base64" => "登入權杖（JWT）",
        "generic-api-key" => "看起來像金鑰的一串字",
        "password-env-in-command"
        | "sshpass-password"
        | "mysql-password-flag"
        | "password-flag-in-command" => "寫在指令裡的明碼密碼",
        "password-in-url" => "寫在網址裡的帳號密碼",
        other => return other.to_string(),
    };
    plain.to_string()
}
