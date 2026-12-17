//! 好幾個地方要用同一組字的代號清單：AI 的交件表格、步驟表、資料檔、網頁格式各有一份長相，字都從這裡來。
//!
//! 資料檔對會再長的這幾種不寫 `CHECK`（多一種就要整張表重建），所以寫資料檔的程式寫之前要先問這裡；
//! 交件表格、步驟表、資料檔、網頁格式裡寫的字由各自的測試對回這一份（`worker_claude`、`table_problems`、
//! `store_stage_four`、`web_format`），多一個、少一個都會紅。
//! 還沒有測試對的：`ALERT_KINDS`、`SPANS` 除了樣本資料用到的那幾個（`store_stage_four` 對），整份清單要等網頁格式
//! 第 4 版寫了這兩組字才對得回來。
//! 保護不到：之後寫資料檔的程式忘了先問這裡，要靠那條線的程式審查。

/// AI 交的整份文字有哪幾種（`texts.kind`）：方向確認、計畫、審查、PR 說明、交接。
pub const TEXT_KINDS: &[&str] = &["direction", "plan", "review", "pr", "handoff"];

/// 示意圖不是文字（交的是圖檔），步驟表 `gives` 寫這個字。
pub const MOCKUP: &str = "mockup";

/// 給人看的短句有哪幾句（`lines.name`）。`did` 是交件表格的「做了什麼」，`deleted_tests` 是刪掉的測試，
/// 其餘是交件表格 `summary` 裡的欄位。
pub const LINE_NAMES: &[&str] = &[
    "asks",
    "want",
    "intended",
    "how",
    "not_doing",
    "review_note",
    "outcome",
    "changes",
    "checks",
    "delivered",
    "did",
    "deleted_tests",
];

/// 系統提醒從哪來（`alerts.kind`）：Claude Code 升版檢查沒過、換新版沒換成、帳號停了、
/// 等 10 秒的那個選擇最後送不出去（`alerts.subject` 填 `held.slot`；同一題下次送成功、或題目答掉時收掉）。
pub const ALERT_KINDS: &[&str] = &["claude_check", "upgrade", "account", "held_refused"];

/// 額度算哪一段（`account_usage.span`）：5 小時、7 天。
pub const SPANS: &[&str] = &["five_hour", "seven_day"];

/// 使用者現在懂多少（`jobs.know`）：不太懂、懂一些、懂。
pub const KNOW: &[&str] = &["none", "some", "full"];

/// 使用者要懂到多深（`jobs.depth`）：不用管、抓重點、要能自己改、懂透。
pub const DEPTH: &[&str] = &["skip", "gist", "edit", "deep"];
