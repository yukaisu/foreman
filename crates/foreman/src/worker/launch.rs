//! 「怎麼啟動 AI」這一塊：起 AI 的整串指令、送進輸入的那一行、輸出的每一行算哪一種、怎樣算被別人砍掉。
//! 工人本體（`run.rs`）只認 `Launcher`；要換一種 AI：加一個實作、`AiKind` 加一個值、`pick` 加一臂。
//! 不在這一塊的：AI 的資料夾與環境變數（派工單直接寫，哪一種都照做）、對話編號記在哪（`talks.rs`）。

use super::claude::ClaudeCode;
use super::line::{self, Line};
use super::message::{AiKind, Launch, Note, Order};
use crate::guard;
use std::io::Read;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;

/// 這次要開新對話還是接回舊的；字串是對話編號。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Talk {
    New(String),
    Resume(String),
}

/// 一種 AI 怎麼起、怎麼跟它講話。「讀輸出」那條執行緒也要用，所以要能跨執行緒共用。
pub trait Launcher: Send + Sync {
    /// 起 AI 的整串指令（第一個是程式）。
    fn argv(&self, order: &Order, talk: &Talk) -> Result<Vec<String>, String>;
    /// 送進 AI 輸入的那一行（不含換行）；`id` 是這一句的 uuid，AI 讀到時照它回報（`Line::Heard`）。
    fn prompt_line(&self, text: &str, id: &str) -> String;
    /// 起來後、送題目前的第一行：註冊「每個動作先問」。派工單沒帶 `guard` 回 `None`（不送、不等確認）。
    fn hello(&self, _order: &Order) -> Option<String> {
        None
    }
    /// 回答一次詢問的那一行（不含換行）。
    fn answer_line(&self, id: &str, verdict: &guard::Verdict) -> String;
    /// 不認得的詢問、或故意回錯時那一行（不含換行）；配上「出錯就擋」等於不准。
    fn error_line(&self, id: &str, why: &str) -> String;
    /// 結果行裡 AI 這一種自己擋下的動作（Claude Code 的 `permission_denials`），工人拿去對我們擋過的、補記 `asks.jsonl`。
    fn denied(&self, _line: &str) -> Vec<guard::Ask> {
        Vec::new()
    }
    /// AI 的一行輸出是哪一種。
    fn classify(&self, line: &str) -> Line;
    /// AI 的結束方式算不算「被別人砍掉」（算的話工人不寫結果）。工人自己砍的不問這裡。
    fn killed(&self, status: ExitStatus) -> bool;
    /// 這一行裡結果檔要照抄的原值（登入方式、額度狀態、出錯原值），沒有回空的。跟 `classify` 分開：
    /// 那邊只回「這一行算哪一種」，工人照它判；這裡的只寫進結果檔給 `claude-check` 看，工人不判。
    fn notes(&self, _line: &str) -> Vec<Note> {
        Vec::new()
    }
    /// 讀「這次用哪個訂閱帳號」的整串指令（第一個是程式）；`None` 是這一種 AI 不讀帳號。
    /// 工人在起 AI 之前、用跟 AI 一樣的資料夾與環境跑一次（`run.rs` 的 `read_account`）；
    /// 控制程式在有帳號停著時也跑一次（`gate.rs`），所以只看「AI 要怎麼啟動」那一段，不看整張派工單。
    fn account_argv(&self, _ai: &Launch) -> Option<Vec<String>> {
        None
    }
    /// 上面那串指令印出來的東西裡的帳號；讀不出來回 `None`（工人照樣起 AI，帳號欄空著）。
    fn account_from(&self, _stdout: &str) -> Option<String> {
        None
    }
}

/// 照派工單寫的種類挑實作。不認得的種類走不到這裡：讀派工單時就整份拒讀了。
pub fn pick(kind: AiKind) -> Box<dyn Launcher> {
    match kind {
        AiKind::Fake => Box::new(FakeAi),
        AiKind::ClaudeCode => Box::new(ClaudeCode),
    }
}

/// 測試用的假 AI（`foreman fake-ai`），行格式在 `line.rs`。
pub struct FakeAi;

impl Launcher for FakeAi {
    fn argv(&self, order: &Order, talk: &Talk) -> Result<Vec<String>, String> {
        if order.ai.argv.is_empty() {
            return Err("指令是空的".to_string());
        }
        let (flag, id) = match talk {
            Talk::New(id) => ("--session-id", id),
            Talk::Resume(id) => ("--resume", id),
        };
        let mut argv = order.ai.argv.clone();
        argv.extend([flag.to_string(), id.clone()]);
        Ok(argv)
    }

    fn prompt_line(&self, text: &str, id: &str) -> String {
        line::prompt_line(text, id)
    }

    fn hello(&self, order: &Order) -> Option<String> {
        order
            .ai
            .guard
            .as_ref()
            .map(|_| line::HELLO_LINE.to_string())
    }

    fn answer_line(&self, id: &str, verdict: &guard::Verdict) -> String {
        line::answer_line(id, verdict)
    }

    fn error_line(&self, id: &str, why: &str) -> String {
        line::error_line(id, why)
    }

    fn classify(&self, text: &str) -> Line {
        line::classify(text)
    }

    fn killed(&self, status: ExitStatus) -> bool {
        status.signal().is_some()
    }

    /// 假 AI 的 `account` 指令：印環境變數 `FOREMAN_FAKE_ACCOUNT`（見 `fake_ai.rs`）。
    /// 只有指令是 `<程式> fake-ai …`（控制程式起假 AI 的寫法，`cmd_run.rs`）才讀：測試常拿 `/bin/sh -c <腳本>`
    /// 當假 AI，對它多接一個 `account` 會把腳本多跑一遍。
    fn account_argv(&self, ai: &Launch) -> Option<Vec<String>> {
        if ai.argv.get(1).map(String::as_str) != Some("fake-ai") {
            return None;
        }
        let mut argv = ai.argv.clone();
        argv.push("account".to_string());
        Some(argv)
    }

    /// 第一行去掉前後空白；空的算讀不到。
    fn account_from(&self, stdout: &str) -> Option<String> {
        let first = stdout.lines().next().unwrap_or("").trim();
        (!first.is_empty()).then(|| first.to_string())
    }
}

/// 新的對話編號：UUID 第 4 版的形狀（8-4-4-4-12 小寫十六進位）。亂數從 `/dev/urandom` 讀，不多加套件。
pub fn new_talk_id() -> std::io::Result<String> {
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    // 第 4 版：第 7 個位元組高 4 位是 4；變體：第 9 個位元組高 2 位是 10。
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}
