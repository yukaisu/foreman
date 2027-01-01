//! 數「同一個動作得到同樣的結果」出現幾次：工人讀 AI 輸出時餵工具呼叫（`call`）與工具結果（`back`），
//! 回報時取次數最多的幾種（`top`）寫進回報檔；控制程式看到某一種滿 `stall::REPEAT_MIN` 次就派人看有沒有卡住。
//! 純的資料結構，不碰檔案，測試直接餵假的呼叫與結果（`tests/repeat.rs`）。
//!
//! 怎麼算同一種（量法跟 2026-12-31 回推 2026-12-19～12-29 共 214 次 AI 執行時一樣，那次最多 4 次）：
//! - 動作＝工具名＋參數，參數拿掉最上層的 `description`（同一個指令換句說明還是同一個動作）。
//! - 結果＝工具回來的內容原樣。
//! - 兩樣轉成字串後，一串數字一律換成一個 `#`：時間、耗時、行號、編號每次都會變，不換的話同一個卡住的動作每次都算不同。
//!   代價是只差數字的不同參數、從「5 failed」變「3 failed」也算同一種，多數的後果只是多派一次人看。
//! - 數的是這次執行裡總共幾次，不要求連續：卡住常見的樣子是中間夾著別的動作。
//! - 叫了沒回來、回來對不上是哪次叫的，不算，不猜。

use crate::guard;
use crate::store::Millis;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// 回報檔最多帶幾種。只帶最多的那一種的話，A 滿 6 次排過之後一直比 B 多，B 也滿 6 次永遠不會被看到；
/// 同一次執行最多看 3 次，5 種夠用。同時有 6 種以上都滿門檻時，排在後面的那幾種不排。
pub const REPORT_KINDS: usize = 5;

/// 動作、回來的開頭各截幾個字（先遮再截，截斷的金鑰才不會漏遮）。
pub const SHOWN_CHARS: usize = 200;

/// 回來的開頭取前幾行。
const SHOWN_LINES: usize = 3;

/// 回報檔裡的一種重複。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repeat {
    /// 出現幾次。
    pub times: u32,
    /// 第一次回來的時刻：同一種一直不變，控制程式拿它當「第幾回」，同一種只排一次。
    pub first_at: Millis,
    /// 最近一次回來的時刻。
    pub last_at: Millis,
    /// 給人看的動作（第一次那筆原樣、遮過、截過、一行）。
    pub action: String,
    /// 回來的開頭（第一次那筆，同上）。
    pub result: String,
}

/// 叫了還沒回來的一次。
struct Called {
    /// 比對用（數字換過、不含說明）。
    key: String,
    /// 給人看的動作。
    action: String,
}

struct Kind {
    times: u32,
    first_at: Millis,
    last_at: Millis,
    action: String,
    result: String,
}

/// 一次執行的工具呼叫與結果。工人程式重開就是換一次新的執行，所以只放記憶體、從零開始。
#[derive(Default)]
pub struct Repeats {
    pending: HashMap<String, Called>,
    kinds: HashMap<u64, Kind>,
}

impl Repeats {
    /// 記一筆「叫了還沒回來」。
    pub fn call(&mut self, id: &str, tool: &str, input: &Value) {
        let mut input = input.clone();
        if let Some(map) = input.as_object_mut() {
            map.remove("description");
        }
        let args = input.to_string();
        let key = format!("{tool} {}", hush_digits(&args));
        let shown = match input.get("command").and_then(Value::as_str) {
            Some(command) => format!("{tool} {command}"),
            None => format!("{tool} {args}"),
        };
        let action = shorten(&one_line(&shown));
        self.pending.insert(id.to_string(), Called { key, action });
    }

    /// 那次叫的回來了：對不到是哪次叫的就丟掉；對到就數一次。
    pub fn back(&mut self, id: &str, content: &Value, at: Millis) {
        let Some(called) = self.pending.remove(id) else {
            return;
        };
        let text = content_text(content);
        let key = format!("{}=>{}", called.key, hush_digits(&content.to_string()));
        let mut h = DefaultHasher::new();
        key.hash(&mut h);
        let kind = self.kinds.entry(h.finish()).or_insert_with(|| Kind {
            times: 0,
            first_at: at,
            last_at: at,
            action: called.action,
            result: shorten(&head_lines(&text)),
        });
        kind.times = kind.times.saturating_add(1);
        kind.last_at = at;
    }

    /// 出現 2 次以上的種類，次數多的在前、一樣多取第一次早的，最多 `n` 種；都只有 1 次回空的（回報檔平常不多一欄）。
    pub fn top(&self, n: usize) -> Vec<Repeat> {
        let mut many: Vec<&Kind> = self.kinds.values().filter(|k| k.times >= 2).collect();
        many.sort_by(|a, b| {
            (b.times.cmp(&a.times))
                .then(a.first_at.cmp(&b.first_at))
                .then(a.action.cmp(&b.action))
        });
        many.into_iter()
            .take(n)
            .map(|k| Repeat {
                times: k.times,
                first_at: k.first_at,
                last_at: k.last_at,
                action: k.action.clone(),
                result: k.result.clone(),
            })
            .collect()
    }
}

/// 一串數字換成一個 `#`。
fn hush_digits(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_digits = false;
    for c in text.chars() {
        if c.is_ascii_digit() {
            if !in_digits {
                out.push('#');
            }
            in_digits = true;
        } else {
            out.push(c);
            in_digits = false;
        }
    }
    out
}

/// 工具回來的內容給人看的文字：字串照用；陣列把 `text` 段接起來，圖片寫「（圖片）」；其他照 JSON。
fn content_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => (parts.iter())
            .map(|p| match p.get("type").and_then(Value::as_str) {
                Some("image") => "（圖片）".to_string(),
                _ => p
                    .get("text")
                    .and_then(Value::as_str)
                    .map_or_else(|| p.to_string(), str::to_string),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// 會讓一行斷開的字：`\n` 以外，Unicode 的換行也算，接成一行時才不會留下來。
fn breaks_line(c: char) -> bool {
    matches!(c, '\n' | '\u{0085}' | '\u{2028}' | '\u{2029}')
}

/// 一行照終端機顯示的樣子：單獨的 `\r`（cargo、npm 的進度列）把游標拉回行首，只剩最後一段看得到；
/// 行尾的 `\r`（`\r\n` 換行）不算。不這樣做的話進度列的每一格會占掉前幾行，後面的錯誤就看不到了。
fn shown(line: &str) -> &str {
    let line = line.trim_end_matches('\r');
    line.rsplit('\r').next().unwrap_or(line)
}

/// 前幾行（空行不算）接成一行。
fn head_lines(text: &str) -> String {
    (text.split(breaks_line))
        .map(|l| shown(l).trim())
        .filter(|l| !l.is_empty())
        .take(SHOWN_LINES)
        .collect::<Vec<_>>()
        .join(" / ")
}

/// 動作接成一行：指令裡的 `\r` 每一段都是要執行的字，不照終端機的樣子丟掉，當成斷行接起來。
fn one_line(text: &str) -> String {
    (text.split(|c| breaks_line(c) || c == '\r'))
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" / ")
}

/// 先遮再截：截斷處剛好切在金鑰中間時，剩下那段比遮字認得的最短長度短，先截的話會漏遮。
fn shorten(text: &str) -> String {
    guard::mask(text).chars().take(SHOWN_CHARS).collect()
}
