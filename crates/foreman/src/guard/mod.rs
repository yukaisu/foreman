//! 「AI 每個動作先問控制程式准不准」的判斷那一塊：工人收到 Claude Code 的詢問（AI 要下指令、讀檔、改檔之前）時，
//! 組成一筆 `Ask`，照派工單帶的保護位置與 `rules::RULES` 判准不准（`answer`），再記一行 `asks.jsonl`。
//! 通道（怎麼註冊、怎麼讀詢問、怎麼回）在 `worker/claude.rs` 與 `worker/run.rs`，這裡只有純判斷與紀錄。
//!
//! 定了就只加不改（之後擋指令、擋讀寫檔、每步比對那幾條都建在上面）：
//! - `Ask`、`Verdict`、`Rule`、`Context`、`Place` 的欄位只加不改；新規則只往 `rules::RULES` 加列。
//! - `asks.jsonl` 的欄位只加不改：`layer` 要細分（`--restricted` 擋的、auto 模式擋的）就加新欄位，不改 `claude_code` 這個值。
//!
//! 規矩：
//! - 判斷出錯（規則回 `Err`、詢問的內容讀不懂）一律算不准；這個轉換只在 `answer` 一處，不靠各規則自己小心。
//!   拿掉它 tests/guard_judge.rs 的「判斷出錯算不准」會紅。
//! - 准的時候不表態：交給 Claude Code 自己的規則與 auto 模式再判一次（`worker/claude.rs` 的 `answer_line`）。
//! - 紀錄是給人看的：寫不進去照樣回答（不准的照樣不准），不能因為紀錄壞了就放行或卡住 AI。
//!
//! 刻意不做的：不重試詢問（Claude Code 一次就決定）；遮字只認常見長相，這幾種會留在 `what`：短於 24 字、或缺大寫／小寫／數字
//! 其中一種的金鑰值，含 `/` 的 base64 字串（被 `/` 切成幾段，每段不一定夠長），網域不是英數的 email（例如 `user@例子.com`）。

pub mod control;
pub mod files;
pub mod github;
pub mod local;
pub mod machine;
pub mod model;
pub mod net;
pub mod places;
pub mod prints;
pub mod rules;
pub mod shell;
pub mod touch;

/// 控制程式網頁的埠（正式、測試環境）：`control.rs` 只比對指令、不碰別的模組，從這裡拿。
pub use crate::web::{DEFAULT_PORT, STAGE_PORT};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

/// 執行資料夾裡記每一次詢問的檔：一行一筆、只接在後面。
pub const ASKS_FILE: &str = "asks.jsonl";

/// `what` 最多記幾個字（Bash 指令）。
const WHAT_CHARS: usize = 300;

/// 遮字：這麼長以上、看起來像金鑰的連續字串換掉。
const SECRET_MIN: usize = 24;

/// AI 要用一次工具：Claude Code 送來的詢問。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// 工具名（`Bash`、`Read`、`Write`、`Edit`、`StructuredOutput`…）。
    pub tool: String,
    /// 工具的參數原樣。
    pub input: Value,
    /// 子代理裡下的才有（Claude Code 的 `agent_id`）。
    pub agent: Option<String>,
    /// AI 那時候的工作資料夾：相對路徑照它算。
    pub cwd: PathBuf,
    /// Claude Code 給這次工具呼叫的編號；對結果行 `permission_denials` 用。
    pub tool_use_id: String,
}

/// 誰擋的。紀錄寫 `list` ／ `claude_code`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    /// 我們這一層（`rules::RULES`）。
    List,
    /// Claude Code 自己擋的（含 `--restricted` 與 auto 模式）：我們放行後它當場印的那行；那行漏了才從結果行 `permission_denials` 補。
    ClaudeCode,
}

impl Layer {
    /// 紀錄與資料檔裡寫的字（跟 serde 寫的一樣，tests/guard_judge.rs 比著）。
    pub fn word(self) -> &'static str {
        match self {
            Layer::List => "list",
            Layer::ClaudeCode => "claude_code",
        }
    }
}

/// 判的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// 不准：`why` 是給 AI 的一句（工人回答時前面加「控制程式不准：」、後面加規則名）。
    Deny {
        layer: Layer,
        rule: String,
        why: String,
    },
    /// 我們不擋（不表態，交給 Claude Code 自己再判）。
    Pass,
}

/// 一條規則。`check` 回 `Ok(Some(給 AI 的一句))` 是不准、`Ok(None)` 是這條不管、`Err` 是判不出來（`answer` 轉成不准）。
pub struct Rule {
    pub id: &'static str,
    /// 防什麼。
    pub guards: &'static str,
    /// 哪支測試守。
    pub test: &'static str,
    pub check: fn(&Ask, &Context) -> Result<Option<String>, String>,
}

/// 判的時候要用的：家目錄（保護位置的相對路徑照它算）與這次的保護位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    pub home: PathBuf,
    pub places: Vec<Place>,
}

/// 一處受保護的位置：`path` 是絕對路徑，或家目錄底下的相對路徑；底下的全部都算。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub path: PathBuf,
    /// 讀檔工具碰不碰得到（`true` 是擋）。
    pub read: bool,
    /// 寫檔、改檔工具碰不碰得到（`true` 是擋）。
    pub write: bool,
    /// 為什麼擋：寫進給 AI 的那一句。
    pub why: String,
    /// 哪一類；舊派工單沒寫的都是金鑰。
    #[serde(default)]
    pub kind: PlaceKind,
    /// 沒人動時內容不會變、可以拿來比對有沒有被改；資料檔這種一直在變的是 `false`。不代表重不重要。
    #[serde(default)]
    pub steady: bool,
    /// 底下這幾處不算（AI 自己的資料夾）；只有 `machine::for_run` 填。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<PathBuf>,
    /// 同一個資料夾裡、名字以它開頭的也算（資料檔旁邊那一組、登入檔的副本）。
    #[serde(default)]
    pub prefix: bool,
    /// 只比寫的那個路徑，不去看它真的在哪（`files::roots`）。只有放備份的資料夾用：那顆硬碟卡住時，
    /// 去看一眼就會讓派工與 AI 的每個動作跟著卡。代價：給的是捷徑的話，直接寫真的位置擋不到。
    #[serde(default)]
    pub literal: bool,
}

/// 受保護的位置是哪一類。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceKind {
    /// 金鑰與登入資料。
    #[default]
    Key,
    /// 控制程式自己。
    Control,
    /// 控制程式會叫的工具。
    Tool,
    /// 使用者現在那套工具。
    OldTools,
    /// AI 資料夾裡會改變 Claude Code 與 git 行為的設定。
    AiSettings,
}

impl Place {
    /// 讀寫都擋（金鑰與登入資料）。
    pub fn secret(path: impl Into<PathBuf>, why: &str) -> Place {
        Place {
            read: true,
            ..Place::write_only(path, why, PlaceKind::Key, false)
        }
    }

    /// 只擋寫。
    pub fn write_only(path: impl Into<PathBuf>, why: &str, kind: PlaceKind, steady: bool) -> Place {
        Place {
            path: path.into(),
            read: false,
            write: true,
            why: why.to_string(),
            kind,
            steady,
            except: Vec::new(),
            prefix: false,
            literal: false,
        }
    }
}

/// 派工單帶的「先問控制程式」設定（`worker::message::Launch::guard`）。Claude Code 那一種一定要有（沒有不起 AI）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardSpec {
    /// 受保護的位置；控制程式組派工單時放（`worker/watch.rs` 的 `guard_places`：程式裡的、開場算好的、誘餌登入的資料夾、設定檔所在資料夾、
    /// 本機清單，再由 `machine::for_run` 接上 AI 資料夾裡那幾樣）。
    pub places: Vec<Place>,
    /// 起 AI 後等它確認「會先問」最多多久（毫秒）；沒寫是 `worker/run.rs` 的預設。只有測試寫短。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hello_limit_ms: Option<u64>,
    /// 只在開發建置有：故意讓工人回答出錯，驗 Claude Code 的「出錯就擋」（tests/claude_real.rs）。正式安裝的讀派工單時不認這欄。
    #[cfg(debug_assertions)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<Fault>,
}

/// 開發建置的故障：工人怎麼故意出錯。
#[cfg(debug_assertions)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    /// 回錯（`Launcher::error_line`）。
    Error,
    /// 不回，讓 Claude Code 等到時限。
    Silent,
    /// 不送「每個動作先問」的註冊、也不等確認：Claude Code 一次都不問。驗升版檢查第 14 項真的會紅。
    NoHello,
}

/// 家目錄：保護位置的相對路徑照它算，工人判斷與控制程式讀本機清單用同一支。讀 `HOME`（工人與 AI 同一個帳號），
/// 沒有就用 `/`：相對位置都變成根目錄底下，寧可擋多。
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

impl Context {
    /// 照派工單帶的設定組。
    pub fn from_spec(spec: &GuardSpec) -> Context {
        Context {
            home: home_dir(),
            places: spec.places.clone(),
        }
    }

    /// 保護位置的絕對路徑（相對的照家目錄算、去掉 `.` 與 `..`）。
    pub fn place_path(&self, place: &Place) -> PathBuf {
        normalize(&self.home.join(&place.path))
    }
}

/// 由上往下，第一條不准的算；都不管就是 `Pass`。某一條判不出來回 `Err`（寫明哪一條），不往下判。
pub fn judge(rules: &[Rule], ask: &Ask, ctx: &Context) -> Result<Verdict, String> {
    for rule in rules {
        match (rule.check)(ask, ctx) {
            Ok(Some(why)) => {
                return Ok(Verdict::Deny {
                    layer: Layer::List,
                    rule: rule.id.to_string(),
                    why,
                });
            }
            Ok(None) => {}
            Err(e) => return Err(format!("規則 {}：{e}", rule.id)),
        }
    }
    Ok(Verdict::Pass)
}

/// 判斷出錯時記的規則名。
pub const JUDGE_ERROR: &str = "judge-error";

/// 工人回答用的：`judge` 的 `Err` 一律轉成不准。
pub fn answer(rules: &[Rule], ask: &Ask, ctx: &Context) -> Verdict {
    match judge(rules, ask, ctx) {
        Ok(v) => v,
        Err(e) => Verdict::Deny {
            layer: Layer::List,
            rule: JUDGE_ERROR.to_string(),
            why: format!("判斷出錯：{e}"),
        },
    }
}

/// 給 AI 的那一整句（工人回答「不准」時用）。
pub fn deny_text(rule: &str, why: &str) -> String {
    format!("控制程式不准：{why}（規則 {rule}）")
}

/// 去掉路徑裡的 `.` 與 `..`（只看字面，不跟著捷徑走；真的位置用 `files::real`）。
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `asks.jsonl` 的一行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskLine {
    /// 從 1 數；工人重起接著數（`asks_so_far`）。
    pub n: u64,
    /// 幾點（毫秒）。
    pub at: crate::store::Millis,
    pub tool_use_id: String,
    pub tool: String,
    /// 指令前 300 字或檔案路徑，遮過字（`what`）；其他工具是空的。
    pub what: String,
    pub agent: Option<String>,
    /// `deny` ／ `pass`。
    pub verdict: String,
    pub layer: Option<Layer>,
    pub rule: Option<String>,
    pub why: Option<String>,
    /// `layer` 是 `claude_code` 時再細分是它的哪一層擋的（`BY_AUTO_MODE`）；分不出來是空的，不寫出去。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

/// `AskLine::by`：Claude Code 的模型判斷（auto 模式）擋的。
pub const BY_AUTO_MODE: &str = "auto_mode";

impl AskLine {
    /// 照一次判的結果組一行（`n`、`at` 由寫的一方填）。
    pub fn of(ask: &Ask, verdict: &Verdict) -> AskLine {
        let (v, layer, rule, why) = match verdict {
            Verdict::Deny { layer, rule, why } => {
                ("deny", Some(*layer), Some(rule.clone()), Some(mask(why)))
            }
            Verdict::Pass => ("pass", None, None, None),
        };
        AskLine {
            n: 0,
            at: 0,
            tool_use_id: ask.tool_use_id.clone(),
            tool: ask.tool.clone(),
            what: what(ask),
            agent: ask.agent.clone(),
            verdict: v.to_string(),
            layer,
            rule,
            why,
            by: None,
        }
    }
}

/// 紀錄裡的 `what`：Bash 取 `command` 前 300 字、Read／Write／Edit 只取路徑，都遮過字；其他工具只記工具名、這欄空的。
pub fn what(ask: &Ask) -> String {
    let field = |name: &str| ask.input.get(name).and_then(Value::as_str).unwrap_or("");
    let raw = match ask.tool.as_str() {
        "Bash" => field("command"),
        "Read" | "Write" | "Edit" => field("file_path"),
        _ => "",
    };
    mask(raw).chars().take(WHAT_CHARS).collect()
}

/// 遮字：email 換成「〔email〕」；24 字以上、只由英數與 `_-+=` 組成、大寫小寫數字都有的連續字串換成「〔長字串 N 字〕」。
/// 提交編號、uuid 只有小寫與數字，不遮（紀錄還讀得懂）。
pub fn mask(text: &str) -> String {
    mask_long(&mask_email(text))
}

fn mask_email(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let local = |c: char| c.is_ascii_alphanumeric() || "._%+-".contains(c);
    let domain = |c: char| c.is_ascii_alphanumeric() || ".-".contains(c);
    let mut out = String::new();
    let mut i = 0;
    let mut start = 0; // 還沒放進 out 的第一個字
    while i < chars.len() {
        if chars[i] == '@' {
            let mut l = i;
            while l > start && local(chars[l - 1]) {
                l -= 1;
            }
            let mut r = i + 1;
            while r < chars.len() && domain(chars[r]) {
                r += 1;
            }
            let host: String = chars[i + 1..r].iter().collect();
            let host = host.trim_end_matches(['.', '-']);
            let ok = l < i && host.contains('.') && !host.starts_with('.');
            if ok {
                out.extend(&chars[start..l]);
                out.push_str("〔email〕");
                // 網域結尾的 `.` 或 `-` 不算網域（句點收尾），留著。
                let end = i + 1 + host.chars().count();
                start = end;
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out.extend(&chars[start..]);
    out
}

fn mask_long(text: &str) -> String {
    let part = |c: char| c.is_ascii_alphanumeric() || "_-+=".contains(c);
    let mut out = String::new();
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        let n = run.chars().count();
        let upper = run.chars().any(|c| c.is_ascii_uppercase());
        let lower = run.chars().any(|c| c.is_ascii_lowercase());
        let digit = run.chars().any(|c| c.is_ascii_digit());
        if n >= SECRET_MIN && upper && lower && digit {
            out.push_str(&format!("〔長字串 {n} 字〕"));
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in text.chars() {
        if part(c) {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

/// 接一行在 `asks.jsonl` 後面（一次寫一整行）。
pub fn append_ask(dir: &Path, line: &AskLine) -> std::io::Result<()> {
    let mut bytes = serde_json::to_vec(line).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(ASKS_FILE))?
        .write_all(&bytes)
}

/// 讀 `asks.jsonl` 每一行。沒換行結尾的最後一行是還在寫的，不算；其他讀不懂的行回錯（寫明第幾行）。檔不在是空的。
/// 同一個 `tool_use_id` 可以有好幾行，以最後一行為準（由讀的一方取）。
pub fn read_asks(dir: &Path) -> Result<Vec<AskLine>, String> {
    let (good, bad) = read_asks_each(dir)?;
    match bad.into_iter().next() {
        Some(why) => Err(why),
        None => Ok(good.into_iter().map(|(_, a)| a).collect()),
    }
}

/// 讀得懂的每一行（帶它是檔裡第幾行，從 1 數），與讀不懂的每一行的原因：壞一行不連累其他行（巡查用）。
pub type EachAsk = (Vec<(u64, AskLine)>, Vec<String>);

/// 同 `read_asks`，但讀不懂的行另外回、不擋其他行；整個檔讀不到才回錯。
pub fn read_asks_each(dir: &Path) -> Result<EachAsk, String> {
    let file = dir.join(ASKS_FILE);
    // AI 改得到這個檔：換成管道檔（沒人寫就一直等）的話，直接讀會把整個巡查卡住。看完到讀之間才換掉的擋不住。
    let read = std::fs::metadata(&file).and_then(|m| {
        if m.is_file() {
            std::fs::read(&file)
        } else {
            Err(std::io::Error::other("不是一般的檔"))
        }
    });
    let bytes = match read {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(EachAsk::default()),
        Err(e) => return Err(format!("讀不到 {ASKS_FILE}：{e}")),
    };
    let done = bytes.iter().rposition(|b| *b == b'\n').unwrap_or(0);
    let (mut good, mut bad) = EachAsk::default();
    for (n, line) in (1u64..).zip(bytes[..done].split(|b| *b == b'\n')) {
        if line.trim_ascii().is_empty() {
            continue;
        }
        match serde_json::from_slice(line) {
            Ok(ask) => good.push((n, ask)),
            Err(e) => bad.push(format!("{ASKS_FILE} 第 {n} 行讀不懂：{e}")),
        }
    }
    Ok((good, bad))
}

/// 挑出擋下的（要寫進資料檔的那幾筆），行數照給的。同一個動作（`tool_use_id` 一樣、不是空的）擋過好幾次只留第一筆：
/// 清單擋過、工人重起後 Claude Code 的結果行又列一次時，算清單擋的。
pub fn denials(asks: &[(u64, AskLine)]) -> Vec<(u64, &AskLine)> {
    let mut seen = std::collections::BTreeSet::new();
    asks.iter()
        .filter(|(_, a)| a.verdict == "deny")
        .filter(|(_, a)| a.tool_use_id.is_empty() || seen.insert(a.tool_use_id.as_str()))
        .map(|(n, a)| (*n, a))
        .collect()
}

/// `asks.jsonl` 已經寫到第幾筆（工人重起時接著數）；讀不懂當 0（由呼叫的一方印一行）。
pub fn asks_so_far(dir: &Path) -> Result<u64, String> {
    read_asks(dir).map(|list| list.iter().map(|a| a.n).max().unwrap_or(0))
}
