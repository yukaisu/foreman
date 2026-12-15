//! AI 逐條判完成條件時抄的原文，跟派工單帶的那份逐字比。只看輸入算答案，不讀檔。
//!
//! 頭尾空白不算（`foreman_core::criteria::same`），中間差一個字、一個標點（含全形換半形）都算不同。
//! 有差時工人接回同一段對話請 AI 重交一次（跟改檔清單對不上那種補正合在同一輪，見 `run.rs`），
//! 還差就算這一格沒做完。拿掉比對 `tests/worker_criteria.rs` 抄錯那列會紅。

use super::message::SaidCheck;
use foreman_core::criteria::same;

/// 每處差在哪，一處一句；對得上回空的。`said` 是 `None` 是整份沒交。
pub fn check_quotes(items: &[String], said: Option<&[SaidCheck]>) -> Vec<String> {
    let Some(said) = said else {
        return vec![format!(
            "沒交逐條結果 criteria_check（完成條件有 {} 條）",
            items.len()
        )];
    };
    let mut gaps = Vec::new();
    for k in 0..items.len().max(said.len()) {
        match (items.get(k), said.get(k)) {
            (Some(_), None) => gaps.push(format!("少了第 {} 條", k + 1)),
            (None, Some(c)) => gaps.push(format!("多了第 {} 條「{}」", k + 1, c.quote)),
            (Some(item), Some(c)) if !same(item, &c.quote) => gaps.push(format!(
                "第 {} 條跟原文不同：原文「{item}」，你抄的是「{}」",
                k + 1,
                c.quote
            )),
            _ => {}
        }
    }
    gaps
}
