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
//!
//! 別處只能叫 `scan_lines`（`scan` 不對外）：gitleaks 8.30.1 從標準輸入讀時一塊一塊讀（第一塊約 64 KiB），
//! 讀滿再往後最多找 25,000 個位元組的空行（只有空白、tab、`\r` 的行）當切點，找不到就硬切；好幾行的私鑰被切成兩半就整把漏。
//! 所以長的一份由 `scan_lines` 自己切成幾遍、每遍的切點錯開（`batches`），再把命中對回原本第幾行。

use super::OutboundSpec;
use crate::run_limited::{self, Ran};
use crate::scratch::Scratch;
use serde_json::Value;
use std::ops::RangeInclusive;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// 編進程式的規則檔（見檔頭）。
pub const RULES: &str = include_str!("../../gitleaks.toml");

/// 找到時 gitleaks 回的結束碼（`--exit-code` 指定的）。
const FOUND: i32 = 42;

/// gitleaks 跑超過這麼久就砍掉、算出錯。2 分鐘：本機實測一次約 0.1 秒，很大的一次推送（幾萬行）也只要幾秒；
/// 卡住（機器忙到不行、gitleaks 壞掉）時不讓推送那格一直佔著。常常大推送被這個打斷時再放寬。
/// 這是一遍的時限：推送的長改動查三遍（`scan_lines`），最壞三倍才判定逾時。
pub const LIMIT: Duration = Duration::from_secs(120);

/// 每隔最多幾個位元組切一批（見 `batches`）。gitleaks 讀進一塊之後，會再往後最多讀 25,000 個位元組找空行，
/// 找到就在那裡切；一批大於這個數字，切點就不歸我們管。第二遍的一批可能比第一遍的大，所以留四分之一。
/// 總共不到這麼多時 gitleaks 一口氣讀完、不會切，只查一遍。
/// 換 gitleaks 版本時先跑 `tests/outbound_real_gitleaks.rs`：私鑰漏出來就是它切的方式變了，再照新的改。
pub const BATCH: usize = 20_000;
/// 兩遍的切點至少隔幾個位元組：比一把 4,096 位元的私鑰（約 3,300）大。再大的話，最後一批併進前一批會超過 25,000。
/// 超過這麼大的一把（8,192 位元的 RSA、PGP 私鑰區塊）兩遍可能都切到，擋不住（README「推上 GitHub 前查什麼」）。
const APART: usize = 5_000;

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

/// 原本的空行怎麼送。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blanks {
    /// 拿掉：中間夾一行空的私鑰（PGP、加過密的）才不會被 gitleaks 從那行切開；變數名與值中間隔幾行空的也接得起來。
    Drop,
    /// 拿掉查兩遍之外，再一遍照送：「`token =` 後面沒值、隔幾行空的才是另一組名字和值」拿掉空行就認不出。
    /// 拿掉空行那兩遍只收私鑰與中間沒有被拿掉空行的命中，不把原本隔著空行的兩行當成一把（見 `scan_lines`）。
    Both,
}

/// `scan_lines` 的一筆命中：原本第幾行到第幾行（從 0 起算）、規則名、那串值（`Show::Secret` 才有）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineHit {
    pub at: RangeInclusive<usize>,
    pub rule: String,
    pub secret: Option<Secret>,
}

/// `scan_lines` 查完的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lines {
    Clean,
    /// 照開頭那行排、同一筆只列一次。
    Hits(Vec<LineHit>),
    /// 沒查完（任一遍出錯、逾時，或命中對不回原本的行）：原因、是不是逾時。
    Error {
        why: String,
        timeout: bool,
    },
}

/// 送去 gitleaks 的一遍：整份字、送去的每一行是原本第幾行（固定第一行與切批插的空行是 `None`）、
/// 原本的空行有沒有拿掉。
struct Pass {
    text: Vec<u8>,
    from: Vec<Option<usize>>,
    dropped: bool,
}

impl Pass {
    /// 命中對回原本第幾行到第幾行。開頭落在固定第一行或插的空行回 `None`（對不回去）；
    /// 結尾取範圍內最後一個有來處的行（中間拿掉的空行一起算進去）。
    fn back(&self, hit: &RawHit) -> Option<RangeInclusive<usize>> {
        let first = (*self.from.get(hit.first.checked_sub(1)?)?)?;
        let sent = self.from.get(hit.first - 1..hit.last)?;
        let last = sent.iter().flatten().last().copied().unwrap_or(first);
        Some(first..=last)
    }
}

/// 算不算空行：解得成 UTF-8、`trim` 之後是空的。解不開的算有字。
fn blank(line: &[u8]) -> bool {
    std::str::from_utf8(line).is_ok_and(|s| s.trim().is_empty())
}

/// 兩遍各從哪幾行開始切新的一批。gitleaks 一批一批查，跨在兩批中間的金鑰會漏掉；它在空行切，
/// 所以 `passes` 在這幾行前面放一行空的，切點就都是這裡定的（拿掉原本空行的那兩遍）。
/// 第二遍切在第一遍每一批的正中間；太短的那批（結尾、後面緊接很長的一行）切了會離第一遍的切點太近，就不切。
/// 這樣 `APART` 以內的一把頂多被其中一遍切到；旁邊有超過 2,500 個位元組的一行時不保證，
/// 單獨一行超過 `BATCH` 時 gitleaks 可能在那一行中間切，也不保證。
fn batches(lines: &[&[u8]]) -> [Vec<usize>; 2] {
    let size = |i: usize| lines[i].len() + 1;
    let (mut first, mut sum) = (vec![0], 0);
    for i in 0..lines.len() {
        if sum > 0 && sum + size(i) > BATCH {
            first.push(i);
            sum = 0;
        }
        sum += size(i);
    }
    let ends = first.iter().skip(1).copied().chain([lines.len()]);
    let middle = |(from, to): (&usize, usize)| {
        let all = (*from..to).map(size).sum::<usize>();
        let mut before = 0;
        let cut = (*from..to).find(|i| {
            before += size(*i);
            before - size(*i) / 2 >= all / 2
        })?;
        (before - size(cut) >= APART).then_some(cut)
    };
    let second = first.iter().zip(ends).filter_map(middle).collect();
    [first, second]
}

/// 組一遍：第一行是 `head`（內容以 `MZ` 這類開頭時 gitleaks 當成執行檔、整份跳過），`starts` 的每一行前面插一行空的
/// （第 0 行不插），`drop` 時原本的空行不送。最後一定有換行：沒有的話，剛好在結尾的好幾行私鑰 gitleaks（8.30.1）只報第一行。
fn pass(head: &str, lines: &[&[u8]], starts: &[usize], drop: bool) -> Pass {
    let mut text = head.as_bytes().to_vec();
    text.push(b'\n');
    let mut from = vec![None];
    let mut starts = starts.iter().peekable();
    for (i, line) in lines.iter().enumerate() {
        if starts.next_if(|s| **s == i).is_some() && i > 0 {
            text.push(b'\n');
            from.push(None);
        }
        if drop && blank(line) {
            continue;
        }
        text.extend_from_slice(line);
        text.push(b'\n');
        from.push(Some(i));
    }
    Pass {
        text,
        from,
        dropped: drop,
    }
}

/// 要送哪幾遍（見 `Blanks`、`batches`）。總共不到 `BATCH` 只送一遍、不插空行：`Drop` 拿掉空行，`Both` 照送。
fn passes(head: &str, lines: &[&[u8]], blanks: Blanks) -> Vec<Pass> {
    let keep = blanks == Blanks::Both;
    if lines.iter().map(|l| l.len() + 1).sum::<usize>() <= BATCH {
        return vec![pass(head, lines, &[], !keep)];
    }
    let [first, second] = batches(lines);
    let mut all = vec![
        pass(head, lines, &first, true),
        pass(head, lines, &second, true),
    ];
    if keep {
        all.push(pass(head, lines, &first, false));
    }
    all
}

/// 查 `lines`（每筆一行，不含換行）裡有沒有金鑰：照 `blanks` 切成幾遍送（見 `passes`），每遍前叫 `limit` 取那遍的時限。
/// `Both` 時拿掉空行那兩遍的命中，私鑰全收；其他只收原本那幾行中間沒有空行的：原本隔著空行的兩行被接起來，
/// 會把「`secret_key =` 後面沒值、隔幾行空的才是一串雜湊」這種當成金鑰；跨兩行的「`api_key =` 換行接值」照收，
/// 它可能剛好被照送那遍的切點分開。送去 gitleaks 的字都要經過這裡。
pub fn scan_lines(
    spec: &OutboundSpec,
    head: &str,
    lines: &[&[u8]],
    blanks: Blanks,
    show: Show,
    mut limit: impl FnMut() -> Duration,
) -> Lines {
    let mut spec = spec.clone();
    let mut found: Vec<LineHit> = Vec::new();
    for p in passes(head, lines, blanks) {
        spec.timeout_ms = Some(u64::try_from(limit().as_millis()).unwrap_or(u64::MAX));
        let hits = match scan(&spec, &p.text, p.from.len(), show) {
            Scan::Clean => continue,
            Scan::Hits(hits) => hits,
            Scan::Error { why, timeout } => return Lines::Error { why, timeout },
        };
        for hit in hits {
            let Some(at) = p.back(&hit) else {
                return Lines::Error {
                    why: format!(
                        "gitleaks 說送去的第 {} 行（固定開頭那行或切批插的空行）像金鑰，對不回去",
                        hit.first
                    ),
                    timeout: false,
                };
            };
            let joined = p.dropped && at.clone().any(|i| blank(lines[i]));
            if blanks == Blanks::Both && joined && hit.rule != "private-key" {
                continue;
            }
            let hit = LineHit {
                at,
                rule: hit.rule,
                secret: hit.secret,
            };
            if !found.contains(&hit) {
                found.push(hit);
            }
        }
    }
    if found.is_empty() {
        return Lines::Clean;
    }
    found.sort_by_key(|h| (*h.at.start(), *h.at.end()));
    Lines::Hits(found)
}

/// 檔案內容的 SHA-256（十六進位）。讀不到回錯。
pub fn fingerprint(path: &Path) -> Result<String, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("讀不了 gitleaks（{}）：{e}", path.display()))?;
    Ok(foreman_core::snapshot::fingerprint(&bytes))
}

/// 查 `text`（`lines` 行，一行一筆）。見檔頭；只給 `scan_lines` 叫。
fn scan(spec: &OutboundSpec, text: &[u8], lines: usize, show: Show) -> Scan {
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
    let dir = match Scratch::new("gitleaks") {
        Ok(d) => d,
        Err(why) => return error(why),
    };
    let (config, ignore) = (dir.path().join("rules.toml"), dir.path().join("ignore"));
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
        .current_dir(dir.path())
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
type Finished = (Option<i32>, Vec<u8>);

/// 起程式、送標準輸入、收標準輸出；超過 `limit` 砍掉回 `Ok(None)`。它結束了、另起的程式卻還握著輸出的也算超過。
fn run(cmd: Command, input: &[u8], limit: Duration) -> Result<Option<Finished>, String> {
    match run_limited::run(cmd, Some(input.to_vec()), Some(limit)) {
        Ok(Ran::Done(out)) => Ok(Some((out.status.code(), out.stdout))),
        Ok(Ran::TooLong { .. }) => Ok(None),
        Err(e) => Err(format!("起不了 gitleaks：{e}")),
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
