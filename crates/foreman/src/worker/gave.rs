//! AI 說「過」時，這一格要交的（派工單的 `gives`、`lines`）交齊了沒；示意圖量指紋與長寬。
//! 少交的由 `run.rs` 在同一段對話請它補一輪，補完還少就算不過。
//!
//! 示意圖在工人這裡量：圖檔在 AI 的資料夾，控制程式不讀那裡的大檔；結果檔記的就是這一刻的內容。
//! 只收 PNG：網頁與截圖工具都用它，長寬從檔頭固定位置就讀得到。

use super::message::{FormSaid, Order, Outcome};
use crate::store::said::Image;
use foreman_core::said::{MOCKUP, label};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::Path;

/// 查的結果。`short` 是空的就是交齊了。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Gave {
    pub short: Vec<String>,
    pub mockups: Vec<Image>,
}

impl Gave {
    /// 「計畫全文、怎麼做」。
    pub fn short_text(&self) -> String {
        self.short.join("、")
    }
}

/// 說「過」才查；`work` 是 AI 的資料夾。沒被要求的多交了不管。
pub fn check(order: &Order, outcome: &Outcome, form: &FormSaid, work: &Path) -> Gave {
    let mut out = Gave::default();
    if !matches!(outcome, Outcome::Passed { .. }) {
        return out;
    }
    for kind in order.gives.iter().filter(|k| *k != MOCKUP) {
        if !form.texts.iter().any(|t| t.kind == *kind) {
            out.short.push(format!("{}全文", label(kind)));
        }
    }
    let lines = form.summary.lines();
    for line in &order.lines {
        if !lines.contains_key(line) {
            out.short.push(label(line).to_string());
        }
    }
    if order.gives.iter().any(|k| k == MOCKUP) {
        if form.mockups.is_empty() {
            out.short.push(label(MOCKUP).to_string());
        }
        let mut names = BTreeSet::new();
        for said in &form.mockups {
            match image(work, said) {
                Err(why) => out.short.push(format!("示意圖 {said}（{why}）")),
                Ok(i) if !names.insert(i.name.clone()) => {
                    out.short.push(format!("示意圖 {said}（檔名跟另一張重複）"));
                }
                Ok(i) => out.mockups.push(i),
            }
        }
    }
    out
}

/// 一張示意圖。路徑照連結走到底才比在不在資料夾裡：連到外面的檔，資料夾收掉後就指不到了。
fn image(work: &Path, said: &str) -> Result<Image, String> {
    let root = work
        .canonicalize()
        .map_err(|e| format!("資料夾讀不到：{e}"))?;
    let path = root
        .join(said)
        .canonicalize()
        .map_err(|_| "沒有這個檔".to_string())?;
    if !path.starts_with(&root) {
        return Err("不在目前所在的資料夾裡".to_string());
    }
    if !path.is_file() {
        return Err("不是檔案".to_string());
    }
    let name = (Path::new(said).file_name())
        .and_then(|n| n.to_str())
        .ok_or("檔名不是文字")?
        .to_string();
    let bytes = std::fs::read(&path).map_err(|e| format!("讀不到：{e}"))?;
    let (w, h) = png_size(&bytes).ok_or("不是 PNG 圖檔")?;
    let sha = (Sha256::digest(&bytes).iter())
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(Image { name, sha, w, h })
}

/// PNG 檔頭的長寬：8 個固定的字、第一段一定是 `IHDR`，接著寬、高各 4 個位元組。
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let rest = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    if rest.get(4..8)? != b"IHDR" {
        return None;
    }
    let side = |at: usize| -> Option<u32> {
        let four: [u8; 4] = rest.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_be_bytes(four)).filter(|n| *n > 0)
    };
    Some((side(8)?, side(12)?))
}
