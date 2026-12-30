//! 派工那一刻從手冊讀「怎樣算做好」：把提示詞裡的記號（`foreman_core::handbook`）換成手冊現在的那一段。
//!
//! 手冊是 Claude Code 設定資料夾的 `skills/`，跟編輯器裡的 AI 讀同一份：一存檔，下一次派工就照新的，
//! 還沒提交的改動也算。那次讀到什麼，留在派工單（`order.json`）的 `prompt`、`asking`。
//! 讀不到不起 AI、每輪再讀（`watch.rs` 的 `handbook_check`）：不讓 AI 少了標準照做，也不拿舊的頂替。
//! 每次現讀、不留快取：五個資料夾加起來幾十 KB，留快取反而要多判斷什麼時候過期。

use crate::read_file::{read_linked, text};
use foreman_core::handbook::{self, NoSection, SectionId};
use std::io::ErrorKind;
use std::path::Path;

/// 手冊一個檔最多讀多大。2026-12-31 最大的一份 14 KB；1 MB 是誤把別的大檔放進來時不拖住巡查。
const FILE_MAX: u64 = 1 << 20;

/// 把 `text` 裡每個手冊記號換成手冊現在的那段；沒有記號就是原文。`skills` 是放手冊的資料夾。
/// 錯誤是給人看的一句：哪個資料夾、哪一段、怎麼了。
pub fn fill(skills: &Path, text: &str) -> Result<String, String> {
    handbook::fill(text, |id| {
        let dir = skills.join(id.folder());
        let (files, unread) = markdown_in(&dir);
        handbook::section(&files, id).map_err(|e| said(&dir, id, &e, &unread))
    })
}

/// 資料夾最上層與 `references/` 底下的 `.md`：（檔名, 內容），與讀不到的各一句。
fn markdown_in(dir: &Path) -> (Vec<(String, String)>, Vec<String>) {
    let (mut files, mut unread) = (Vec::new(), Vec::new());
    for sub in ["", "references/"] {
        let at = dir.join(sub);
        let entries = match std::fs::read_dir(&at) {
            Ok(entries) => entries,
            // `references/` 本來就可以沒有。
            Err(e) if !sub.is_empty() && e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                unread.push(format!("{} 讀不到：{e}", at.display()));
                continue;
            }
        };
        let mut names = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => names.push(entry.file_name().to_string_lossy().into_owned()),
                Err(e) => unread.push(format!("{} 讀到一半讀不下去：{e}", at.display())),
            }
        }
        names.retain(|n| n.ends_with(".md"));
        names.sort();
        for name in names {
            match read_linked(&at.join(&name), FILE_MAX).and_then(text) {
                Ok(body) => files.push((format!("{sub}{name}"), body)),
                Err(e) => unread.push(format!("{sub}{name} 讀不到：{e}")),
            }
        }
    }
    (files, unread)
}

fn said(dir: &Path, id: &SectionId, e: &NoSection, unread: &[String]) -> String {
    let dir = dir.display();
    let mut why = match e {
        NoSection::Missing => {
            format!("在 {dir} 找不到「{id}」那段（要有「標準開始 {id}」與「標準結束 {id}」兩行）")
        }
        NoSection::Twice(names) => format!(
            "{dir} 裡「{id}」那段出現 {} 次（{}），只能有一段",
            names.len(),
            names.join("、")
        ),
        NoSection::Unclosed(name) => {
            format!("{dir}/{name} 的「{id}」那段有「標準開始」，後面沒有「標準結束 {id}」")
        }
        NoSection::Empty(name) => format!("{dir}/{name} 的「{id}」那段是空的"),
    };
    // 那一段可能就在讀不到的檔裡。
    if *e == NoSection::Missing && !unread.is_empty() {
        why.push_str(&format!("；{}", unread.join("；")));
    }
    why
}
