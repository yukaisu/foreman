//! 拿 AI 交的改檔清單（「做了什麼、改了哪些檔」，`message::FilesSaid`）對工人自己取回的清單（`collect::Collected`）。
//! 整體設計定的「AI 說的話一律不當真」：AI 說「過」時，說改了哪些檔要跟資料夾實際的改動對得上，對不上工人不放行
//! （怎麼處理在 `run.rs`：先補正一輪，再錯停下等人）。這裡只有純函式，不讀檔、不寫檔。
//!
//! 怎麼算對不上（tests/worker_compare.rs 每條一列）：
//! 1. 路徑先整理：去掉 `./`、連續的 `/`；絕對路徑在 AI 的資料夾底下的換成相對；有 `..`、在資料夾外、
//!    任一層是取回不往下走的資料夾（`collect::SKIP_DIRS`）的、最上層是 `foreman-to-user/`、`foreman-from-user/` 的（不進提交），
//!    工人看不到實際有沒有改，記「對不了」、不算對不上。
//!    取回的清單上路徑不是 UTF-8 的那幾筆，AI 寫不出一樣的路徑：沒被說到時也記「對不了」。
//!    `bulk_dirs` 一樣整理，整理完是整個資料夾的算一處對不上。
//! 2. 同一個路徑列兩次：種類一樣當一筆；不一樣算一處對不上。
//! 3. 說了、清單沒有：說新增或改過的「實際內容沒變」；說刪掉的「實際沒有這個改動」；被 `.gitignore` 略過的
//!    （`Collected::ignored`，用 git 取回時才有）寫帶不走、請它改 `.gitignore` 或別列。
//! 4. 兩邊都有、種類不同：算一處對不上（使用者選了三種一起對）。
//! 5. 清單有、沒說：在某個 `bulk_dirs` 底下（照路徑段比，`build/` 不蓋 `build2/`）記進 `bulk_covered`，
//!    否則算一處對不上（使用者選了兩個方向都算、可以整批交代）。
//! 6. `bulk_dirs` 底下沒有改動：只記，不算對不上（AI 預先寫上不該被罰）。
//! 7. 對不上照路徑排序，最多列 `MAX_GAPS` 條，多的寫「還有 N 處」。
//!
//! 刻意不做的：不看檔的內容（內容對不對靠步驟表裡的檢查格子）；AI 改到資料夾外面又沒說的，取回看不到、這裡也抓不到。

use super::collect::{Collected, GotRow, SKIP_DIRS};
use super::message::{Change, FilesCheck, FilesSaid, Outcome, Verdict};
use super::{FROM_USER, TO_USER};
use std::collections::BTreeMap;
use std::path::Path;

/// 對不上最多列幾條。結果檔與補正題目都會整段放進去，列太多 AI 與人都讀不完；20 條已經夠看出是哪一種錯。
/// 什麼時候調大：常看到「還有 N 處」、而補正那一輪因為看不到後面那幾條才沒改對時。
pub const MAX_GAPS: usize = 20;

/// 工人收回之後叫這個：要不要對、對的結果。只在 AI 說「過」、有交清單、派工單要對時才對。
pub fn judge(
    outcome: &Outcome,
    said: Option<&FilesSaid>,
    check_files: bool,
    got: &Collected,
) -> FilesCheck {
    if !check_files {
        return FilesCheck::not_checked("派工單沒要對改檔清單");
    }
    if !matches!(outcome, Outcome::Passed { .. }) {
        return FilesCheck::not_checked("AI 沒說過，不對改檔清單");
    }
    match said {
        None => FilesCheck::not_checked("AI 沒交改檔清單"),
        Some(said) => compare(said, got),
    }
}

/// 對照本身。
#[expect(
    clippy::too_many_lines,
    reason = "說明裡編號的每一條規則照順序套，後面的規則要看前面剩下哪些"
)]
pub fn compare(said: &FilesSaid, got: &Collected) -> FilesCheck {
    let roots = [got.ai_dir.as_path(), got.ai_dir_given.as_path()];
    // (排序用的路徑, 那一條的字)
    let mut gaps: Vec<(String, String)> = Vec::new();
    let mut unverifiable = Vec::new();

    // 規則 1、2：整理 AI 說的每一筆，同一路徑合起來。
    let mut told: BTreeMap<String, Change> = BTreeMap::new();
    for file in &said.files {
        let path = match tidy(&file.path, &roots) {
            Tidy::Inside(p) if !p.is_empty() => p,
            Tidy::Inside(_) => {
                gaps.push((
                    String::new(),
                    format!("「{}」不是一個檔，是整個資料夾", file.path),
                ));
                continue;
            }
            Tidy::Unverifiable => {
                unverifiable.push(file.path.clone());
                continue;
            }
        };
        match told.get(&path) {
            None => {
                told.insert(path, file.change);
            }
            Some(before) if *before == file.change => {}
            Some(before) => {
                let text = format!(
                    "同一個檔 {path} 列了兩種（{}、{}）",
                    before.word(),
                    file.change.word()
                );
                gaps.push((path, text));
            }
        }
    }

    // 規則 1：整批交代的資料夾。
    let mut bulk: Vec<(String, Vec<String>)> = Vec::new();
    for dir in &said.bulk_dirs {
        match tidy(dir, &roots) {
            Tidy::Inside(p) if p.is_empty() => gaps.push((
                String::new(),
                format!("不能把整個資料夾當成整批產生的（bulk_dirs 寫了「{dir}」）"),
            )),
            Tidy::Inside(p) => bulk.push((p, Vec::new())),
            Tidy::Unverifiable => unverifiable.push(dir.clone()),
        }
    }

    let actual: BTreeMap<&str, &GotRow> = got.rows.iter().map(|r| (r.path.as_str(), r)).collect();

    // 規則 3、4：AI 說了的。
    for (path, change) in &told {
        match actual.get(path.as_str()) {
            None => {
                let text = match change {
                    _ if got.ignored.contains(path) => format!(
                        "{path} 被 .gitignore 略過、帶不走：要帶走就改 .gitignore，不用帶走就別列"
                    ),
                    Change::Deleted => format!("說刪掉 {path}，實際沒有這個改動"),
                    _ => format!("說{} {path}，實際內容沒變", change.word()),
                };
                gaps.push((path.clone(), text));
            }
            Some(row) if row.change != *change => gaps.push((
                path.clone(),
                format!("{path} 說是{}，實際是{}", change.word(), row.change.word()),
            )),
            Some(_) => {}
        }
    }

    // 規則 5：清單有、沒說的。
    let mut bulk_covered = Vec::new();
    for row in &got.rows {
        if told.contains_key(&row.path) {
            continue;
        }
        if row.not_utf8 {
            unverifiable.push(row.path.clone());
            continue;
        }
        if let Some((_, hits)) = bulk.iter_mut().find(|(dir, _)| under(&row.path, dir)) {
            hits.push(row.path.clone());
            bulk_covered.push(row.path.clone());
            continue;
        }
        gaps.push((
            row.path.clone(),
            format!("{}了 {}，沒列出來", row.change.word(), row.path),
        ));
    }

    // 規則 6。
    let bulk_unused = bulk
        .iter()
        .filter(|(_, hits)| hits.is_empty())
        .map(|(dir, _)| format!("{dir}/"))
        .collect();

    // 規則 7。
    gaps.sort();
    let gap_count = u32::try_from(gaps.len()).unwrap_or(u32::MAX);
    let mut listed: Vec<String> = gaps.into_iter().map(|(_, text)| text).collect();
    if listed.len() > MAX_GAPS {
        let more = listed.len() - MAX_GAPS;
        listed.truncate(MAX_GAPS);
        listed.push(format!("還有 {more} 處"));
    }
    let (verdict, why) = if gap_count == 0 {
        (Verdict::Matched, "改檔清單對上了".to_string())
    } else {
        (Verdict::Gaps, format!("改檔清單對不上 {gap_count} 處"))
    };
    FilesCheck {
        verdict,
        why,
        gap_count,
        gaps: listed,
        unverifiable,
        bulk_covered,
        bulk_unused,
        rounds: 1,
        first_gaps: Vec::new(),
    }
}

/// 整理過的路徑。
enum Tidy {
    /// 從 AI 的資料夾算起、用 `/` 接起來的路徑；空字串是整個資料夾。
    Inside(String),
    /// 工人看不到實際有沒有改。
    Unverifiable,
}

/// 規則 1 的路徑整理，給取回那一塊先查哪些是被略過的（跟這裡用同一套整理，查到的才對得回來）。
/// 整理不了、或是整個資料夾回 `None`。
pub fn tidy_inside(text: &str, roots: &[&Path]) -> Option<String> {
    match tidy(text, roots) {
        Tidy::Inside(p) if !p.is_empty() => Some(p),
        _ => None,
    }
}

/// 規則 1 的路徑整理。絕對路徑在 `roots` 任一個底下的換成相對。
fn tidy(text: &str, roots: &[&Path]) -> Tidy {
    let mut segs: Vec<&str> = text
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    if text.starts_with('/') {
        let Some(n) = roots.iter().find_map(|root| strip_root(&segs, root)) else {
            return Tidy::Unverifiable;
        };
        segs.drain(..n);
    }
    if segs.iter().any(|s| *s == ".." || SKIP_DIRS.contains(s)) {
        return Tidy::Unverifiable;
    }
    // 最上層的 `foreman-to-user/`、`foreman-from-user/` 不取回（不進提交），列了也對不了。
    if segs
        .first()
        .is_some_and(|s| [TO_USER, FROM_USER].contains(s))
    {
        return Tidy::Unverifiable;
    }
    Tidy::Inside(segs.join("/"))
}

/// `segs` 的開頭是 `root` 的每一段時回段數。`root` 是空的或不是絕對路徑時不算。
fn strip_root(segs: &[&str], root: &Path) -> Option<usize> {
    let text = root.to_str()?;
    if !text.starts_with('/') {
        return None;
    }
    let root: Vec<&str> = text
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    (segs.len() >= root.len() && segs[..root.len()] == root[..]).then_some(root.len())
}

/// `path` 在資料夾 `dir` 底下（照路徑段比）。
fn under(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir)
        .is_some_and(|rest| rest.starts_with('/'))
}
