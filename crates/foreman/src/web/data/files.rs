//! 產出資料夾與示意圖：哪些檔能給、每個檔是哪一種。只列資料夾裡直接的檔，不讀內容
//! （表格數列數除外），讀檔與送圖由送出去的那一層做。

use crate::store::Millis;
use serde_json::{Value, json};
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// 表格超過這個大小就不數列數：數要整個檔讀一遍，點開面板時會等。5 MiB 的檔讀一遍約十毫秒。
/// 常看到該有列數的表格沒寫列數時才調大。
const COUNT_ROWS_UP_TO: u64 = 5 * 1024 * 1024;

/// 產出檔的種類（格式說明 `outputs.files` 的 `kind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Text,
    Table,
    Image,
    Other,
}

impl FileKind {
    pub fn code(self) -> &'static str {
        match self {
            FileKind::Text => "text",
            FileKind::Table => "table",
            FileKind::Image => "image",
            FileKind::Other => "other",
        }
    }

    /// 只看副檔名，大小寫都認。svg 算其他：它能帶程式，當圖給要另外擋。
    fn of(name: &str) -> FileKind {
        let ext = Path::new(name)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase());
        match ext.as_deref() {
            Some("md" | "txt" | "log") => FileKind::Text,
            Some("csv" | "tsv") => FileKind::Table,
            Some("png" | "jpg" | "jpeg" | "gif" | "webp") => FileKind::Image,
            _ => FileKind::Other,
        }
    }
}

/// 第 `n` 版示意圖的圖檔放在產出資料夾底下哪裡；交件那一格搬圖進來時也用這支。
pub fn mockup_dir(output_dir: &str, n: i64) -> PathBuf {
    Path::new(output_dir).join("mockups").join(n.to_string())
}

/// 只是一個檔名：不空、不帶資料夾、不是 `..` 這類。
pub fn plain(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', '\0']) && !name.contains("..") && name != "."
}

/// 資料夾裡直接叫這個名字的一般檔；資料夾、符號連結（會指到別處）都不算。清單與讀檔都問這一支，
/// 列得出來的才給得出去。
pub fn listed(dir: &str, name: &str) -> Option<(PathBuf, FileKind)> {
    let (path, _) = regular(dir, name)?;
    Some((path, FileKind::of(name)))
}

fn regular(dir: &str, name: &str) -> Option<(PathBuf, Metadata)> {
    if !plain(name) {
        return None;
    }
    let path = Path::new(dir).join(name);
    // symlink_metadata 不跟著連結走，連結本身不是一般檔。
    let meta = std::fs::symlink_metadata(&path).ok()?;
    meta.is_file().then_some((path, meta))
}

/// 面板的 `outputs`。資料夾還不在（還沒產出任何檔）或讀不了時清單是空的，路徑照給。
pub fn outputs(dir: &str, now: Millis) -> Value {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    let files: Vec<Value> = names
        .iter()
        .filter_map(|name| {
            let (path, meta) = regular(dir, name)?;
            let kind = FileKind::of(name);
            let rows = (kind == FileKind::Table && meta.len() <= COUNT_ROWS_UP_TO)
                .then(|| count_rows(&path))
                .flatten();
            Some(json!({
                "name": name,
                "kind": kind.code(),
                "size": meta.len(),
                "rows": rows,
                "modified_at": modified(&meta).unwrap_or(now),
            }))
        })
        .collect();
    json!({"dir": dir, "files": files})
}

fn modified(meta: &Metadata) -> Option<Millis> {
    let since = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Millis::try_from(since.as_millis()).ok()
}

/// 表格有幾列資料：不算空行，也不算第一列（表頭）。引號只有在格子開頭才算包住整格（裡面換行不算新的一列）；
/// 格子中間的引號是字，例如尺寸寫 `27"`。
fn count_rows(path: &Path) -> Option<usize> {
    let bytes = std::fs::read(path).ok()?;
    let comma = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("csv"));
    let sep = if comma { b',' } else { b'\t' };
    let (mut lines, mut blank) = (0usize, true);
    // `closed`：上一個字是包住的格子收尾的引號；緊接著再一個引號是格子裡的引號字，格子還沒完。
    let (mut start, mut quoted, mut closed) = (true, false, false);
    for b in bytes {
        if b == b'\n' && !quoted {
            lines += usize::from(!blank);
            (blank, start, closed) = (true, true, false);
            continue;
        }
        blank &= b.is_ascii_whitespace();
        if b == b'"' {
            (quoted, closed) = (!quoted && (start || closed), quoted);
        } else {
            closed = false;
        }
        start = b == sep && !quoted;
    }
    lines += usize::from(!blank);
    Some(lines.saturating_sub(1))
}

/// 網址裡的一段值：只留英文數字與 `-_.~`，其他每個位元組寫成 `%XX`（`&`、`#`、中文都編）。
pub fn url_value(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
