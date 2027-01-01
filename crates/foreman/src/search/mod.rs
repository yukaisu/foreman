//! 搜以前做過什麼（`foreman job search`）：把各來源讀成一份一份的文字（`Doc`），照標題切段，找同一段裡全部的詞都有的。
//!
//! 這裡只管切段、比對、排序與印法，不碰磁碟與資料檔；讀哪些來源在 `files`（檔案）與 `store::search`（資料檔），
//! 接起來在 `cmd_job::search`。不建索引、不抄一份：每次直接翻正本，抄一份會跟正本對不上。
//!
//! 排法照舊看板的 `wfprior.py`：中的詞多的排前面，同樣多再看詞多少見（log(總份數／出現的段數) 的和）。
//! 一件預設最多列 2 段（逐輪審查常把同一段話寫好幾次）、全部最多 8 段、一段最多印 6 行；`--all` 全列。

pub mod files;

use std::collections::{BTreeMap, BTreeSet, HashSet};

/// 預設最多列幾段。
pub const SHOW: usize = 8;
/// 預設一件最多列幾段。
pub const PER_OWNER: usize = 2;
/// 一段最多印幾行（標題那行也算）。
pub const LINES: usize = 6;
/// 一行最多印幾個字，長的只留詞前後一截。
const LINE_CHARS: usize = 160;

/// 一件：foreman 的工作或舊看板的一條線。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    /// 給人看的編號（`C1038`、`T423`）；foreman 還沒編到號的是內部數字。
    pub name: String,
    pub title: String,
    /// 「foreman，本週」「舊看板，done」這種，印在標題後面的括號裡。
    pub state: String,
}

/// 一份要搜的文字。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doc {
    /// 哪一件（`Owner::name`）；不屬於哪一件的寫它是什麼（「小事清單」）。
    pub owner: String,
    /// 給人看的種類：「計畫」「經過」「舊看板 notes.md」。
    pub kind: String,
    /// `--read` 收的位置：資料檔的是 `C1031/text/3-plan`，檔案的是完整路徑。
    pub place: String,
    pub text: String,
}

/// 一段：`doc` 的第 `from`～`to` 行（從 1 數，含頭尾）。
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub doc: usize,
    pub from: usize,
    pub to: usize,
    /// 中了哪幾個詞（`Query::terms` 的第幾個），照順序不重複。
    pub terms: Vec<usize>,
    /// 詞多少見的分數，同樣中幾個詞時大的排前面。
    pub rare: f64,
}

/// 搜的結果：全部詞都有的段、只中一部分的段，各自照名次排好。
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub full: Vec<Hit>,
    pub partial: Vec<Hit>,
    /// 每個詞在幾段出現過（跟 `terms` 同順序）。
    pub seen: Vec<usize>,
}

/// 把詞轉成比對用的樣子：英文不分大小寫。
pub fn fold(s: &str) -> String {
    s.to_lowercase()
}

/// 照 `#`～`###` 標題切段（程式碼區塊裡的不算），回（起, 迄），從 1 數、含頭尾。
/// 第一個標題前的字也算一段；整段空白的不算。沒有標題的整份一段。
pub fn sections(text: &str) -> Vec<(usize, usize)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut starts = vec![0];
    let mut fence = false;
    for (n, line) in lines.iter().enumerate() {
        let t = line.trim_start();
        if t.starts_with("```") {
            fence = !fence;
        } else if !fence && n > 0 && heading(line) {
            starts.push(n);
        }
    }
    let mut out = Vec::new();
    for (i, &a) in starts.iter().enumerate() {
        let b = starts.get(i + 1).copied().unwrap_or(lines.len());
        if lines[a..b].iter().any(|l| !l.trim().is_empty()) {
            out.push((a + 1, b));
        }
    }
    out
}

/// 這行是不是 `#`～`###` 的標題（`# ` 後面要有空白，`#123` 這種號碼不算）。
fn heading(line: &str) -> bool {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    (1..=3).contains(&hashes) && line[hashes..].starts_with(' ')
}

/// 搜：`docs` 全部的段裡，哪些有全部的詞、哪些只有一部分。詞要先 `fold` 過。
/// `named`：這一件的編號就是其中一個詞時，那個詞算這一件每一段都中（用編號搜，要找得到那件自己的紀錄）。
/// 同一件裡內容一樣的段只留名次最前面那段（逐輪審查、重交的計畫常一字不差）。
pub fn find(docs: &[Doc], terms: &[String]) -> Found {
    let mut hits = Vec::new();
    let mut seen = vec![0; terms.len()];
    for (i, doc) in docs.iter().enumerate() {
        let low = fold(&doc.text);
        let owner = fold(&doc.owner);
        let named: Vec<usize> = (0..terms.len()).filter(|t| terms[*t] == owner).collect();
        if named.is_empty() && !terms.iter().any(|t| low.contains(t.as_str())) {
            continue;
        }
        let rows: Vec<&str> = low.split('\n').collect();
        for (from, to) in sections(&doc.text) {
            let body = rows[from - 1..to].join("\n");
            let got: Vec<usize> = (0..terms.len())
                .filter(|t| named.contains(t) || body.contains(terms[*t].as_str()))
                .collect();
            if got.is_empty() {
                continue;
            }
            for t in &got {
                seen[*t] += 1;
            }
            hits.push((
                Hit {
                    doc: i,
                    from,
                    to,
                    terms: got,
                    rare: 0.0,
                },
                body,
            ));
        }
    }
    let total = docs.len().max(1) as f64;
    for (h, _) in &mut hits {
        h.rare = (h.terms.iter())
            .map(|t| (total / seen[*t].max(1) as f64).ln())
            .sum();
    }
    hits.sort_by(|(a, _), (b, _)| {
        (b.terms.len().cmp(&a.terms.len()))
            .then(b.rare.total_cmp(&a.rare))
            .then(a.doc.cmp(&b.doc))
            .then(a.from.cmp(&b.from))
    });
    let mut same = HashSet::new();
    let mut found = Found {
        seen,
        ..Found::default()
    };
    for (h, body) in hits {
        if !same.insert((docs[h.doc].owner.clone(), body)) {
            continue;
        }
        if h.terms.len() == terms.len() {
            found.full.push(h);
        } else {
            found.partial.push(h);
        }
    }
    found
}

/// 照名次挑要印的段：`all` 全挑，不然一件最多 `PER_OWNER` 段、全部最多 `SHOW` 段。
/// 回（挑中的, 每件沒挑到的段數）。
pub fn pick<'a>(
    hits: &'a [Hit],
    docs: &[Doc],
    all: bool,
) -> (Vec<&'a Hit>, BTreeMap<String, usize>) {
    let mut per: BTreeMap<String, usize> = BTreeMap::new();
    let mut left: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for h in hits {
        let owner = &docs[h.doc].owner;
        let n = per.entry(owner.clone()).or_default();
        if all || (*n < PER_OWNER && out.len() < SHOW) {
            *n += 1;
            out.push(h);
        } else {
            *left.entry(owner.clone()).or_default() += 1;
        }
    }
    (out, left)
}

/// 段落照名次出現過的件，不重複。
pub fn owners(hits: &[Hit], docs: &[Doc]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for h in hits {
        let o = &docs[h.doc].owner;
        if seen.insert(o.clone()) {
            out.push(o.clone());
        }
    }
    out
}

/// 一段要印的幾行：有標題先印標題，再印有詞的行，最多 `LINES` 行；只靠編號中的（沒有一行有詞）印開頭幾行。
pub fn excerpt(doc: &Doc, hit: &Hit, terms: &[String]) -> Vec<String> {
    let rows: Vec<&str> = doc.text.split('\n').collect();
    let part = &rows[hit.from - 1..hit.to];
    let mut out = Vec::new();
    let head = part.first().filter(|l| heading(l));
    if let Some(h) = head {
        out.push(cut(h, terms));
    }
    let body = &part[usize::from(head.is_some())..];
    let with: Vec<&&str> = (body.iter())
        .filter(|l| {
            let low = fold(l);
            terms.iter().any(|t| low.contains(t.as_str()))
        })
        .collect();
    let rows: Vec<&&str> = if with.is_empty() {
        body.iter().filter(|l| !l.trim().is_empty()).collect()
    } else {
        with
    };
    for l in rows.into_iter().take(LINES - out.len()) {
        out.push(cut(l, terms));
    }
    out
}

/// 一行太長時只留第一個詞前後一截，前後用「…」接。
fn cut(line: &str, terms: &[String]) -> String {
    let line = line.trim();
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= LINE_CHARS {
        return line.to_string();
    }
    let low: Vec<char> = fold(line).chars().collect();
    // 轉小寫後長度可能變（少數字），對不上時從頭印。
    let at = if low.len() == chars.len() {
        let low: String = low.iter().collect();
        (terms.iter())
            .filter_map(|t| low.find(t.as_str()))
            .min()
            .map_or(0, |b| low[..b].chars().count())
    } else {
        0
    };
    let start = at.saturating_sub(LINE_CHARS / 3);
    let end = (start + LINE_CHARS).min(chars.len());
    let mut s: String = chars[start..end].iter().collect();
    if start > 0 {
        s.insert(0, '…');
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}
