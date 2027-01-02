//! 檢查腳本（跑測試的那支）怎麼回報：共幾個、哪幾個紅、跳過哪幾個。給寫腳本的人看的說明在 README「檢查腳本怎麼回報」。
//!
//! 程式用三個環境變數跟腳本講話，名字只寫在這裡。測試名用檔傳、不用環境變數傳：名字可能有空白，也可能很多。
//! 回報多了不認得的鍵照樣讀（別的 repo 的腳本可能自己多寫），格式號不認得才拒讀。
//! 這裡只判回報本身說不說得通；過不過（結束碼、零個測試算不算過）由跑檢查的那一格判。

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// 腳本把回報寫到這個檔。
pub const REPORT_ENV: &str = "FOREMAN_REPORT";
/// 只跑這幾種檢查（步驟表 `pick` 的 `run`），空白隔開；空的或沒設是全跑。
pub const CHECKS_ENV: &str = "FOREMAN_CHECKS";
/// 一個檔，一行一個測試名，只重跑這幾個；沒設是不限。
pub const ONLY_ENV: &str = "FOREMAN_ONLY";
/// 設成 `1`：腳本可以只查排版和語法、測試留給 GitHub 跑（關名寫進回報的 `left`）。沒設是整套自己跑。
pub const MAY_LEAVE_ENV: &str = "FOREMAN_MAY_LEAVE";

/// 回報現在的格式號。
pub const FORMAT: u32 = 1;

/// 一份合格的回報。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckReport {
    pub format: u32,
    /// 一共幾個測試（過、紅、跳過都算）。
    pub total: u32,
    /// 紅的測試名。
    pub red: Vec<String>,
    /// 跳過的測試名。
    pub skipped: Vec<String>,
    /// 留給 GitHub 跑的關名（`checks.sh` 的 `GITHUB_RUNS`）：這幾關在 PR 上都綠了才算檢查過。沒寫是沒有留，別的專案的腳本不用寫。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
}

/// 讀一份回報；讀不懂、或數字說不通，回一句原因（給人看，會寫進那一格停下的原因）。
pub fn parse(text: &str) -> Result<CheckReport, String> {
    // 先只看格式號：號碼不認得時，別的欄位長什麼樣都不該拿來猜。
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("檢查回報不是合法 JSON：{e}"))?;
    match value.get("format").and_then(serde_json::Value::as_u64) {
        Some(n) if n == u64::from(FORMAT) => {}
        Some(n) => {
            return Err(format!("檢查回報的格式號 {n} 不認得（認得 {FORMAT}）"));
        }
        None => return Err("檢查回報沒有格式號（format）".to_string()),
    }
    let report: CheckReport =
        serde_json::from_value(value).map_err(|e| format!("檢查回報的欄位不對：{e}"))?;
    match report.problem() {
        Some(why) => Err(why),
        None => Ok(report),
    }
}

impl CheckReport {
    /// 這份回報哪裡說不通；說得通回 `None`。從別的檔裡一起讀進來的（背景程式的結果檔）也要問這個。
    pub fn problem(&self) -> Option<String> {
        if self.format != FORMAT {
            let found = self.format;
            return Some(format!("檢查回報的格式號 {found} 不認得（認得 {FORMAT}）"));
        }
        let mut seen = BTreeSet::new();
        for name in self.red.iter().chain(&self.skipped) {
            if name.trim().is_empty() {
                return Some("檢查回報有一個測試名是空白".to_string());
            }
            // 單獨重跑時一行一個名字寫進檔（`ONLY_ENV`），名字裡有換行就對不回來。
            if name.contains(['\n', '\r']) {
                return Some(format!("檢查回報的測試名有換行：{name:?}"));
            }
            if !seen.insert(name.as_str()) {
                return Some(format!(
                    "檢查回報把 {name} 寫了兩次（red、skipped 合起來不能重複）"
                ));
            }
        }
        let mut kept = BTreeSet::new();
        for name in &self.left {
            if name.trim().is_empty() {
                return Some("檢查回報中交由 GitHub 執行的檢查名稱有一個為空白".to_string());
            }
            // 一行一個寫進資料檔、拿去跟 GitHub 的關名逐字比：有換行就對不上。
            if name.contains(['\n', '\r']) {
                return Some(format!(
                    "檢查回報中交由 GitHub 執行的檢查名稱含有換行：{name:?}"
                ));
            }
            if !kept.insert(name.as_str()) {
                return Some(format!("檢查回報中交由 GitHub 執行的檢查名稱 {name} 重複"));
            }
        }
        let total = usize::try_from(self.total).unwrap_or(usize::MAX);
        (seen.len() > total).then(|| {
            let listed = seen.len();
            format!("檢查回報說共 {total} 個，紅的加跳過的卻有 {listed} 個")
        })
    }
}
