//! 不碰工作目錄算兩個提交合起來的樣子（`git merge-tree --write-tree -z --name-only`），把衝突分成「文字的」與「別種的」。
//! 合併那格（`engine/program/github/merge.rs`）用它決定併主分支能不能自己做、要不要交給 AI，等檢查那格（`wait_conflict.rs`）用它確認是不是真的衝突；取回（`collect.rs`）用它重算哪些檔衝突過。
//!
//! 輸出長相（這台 git 2.43 實測，樣本在 `tests/fixtures/merge_tree/`）：結束碼 0 是沒衝突、1 是有衝突。
//! 標準輸出用 NUL 分段：〈合起來的內容 tree〉〈衝突的路徑…〉〈空的一段〉，之後一筆一筆訊息：
//! 〈這筆有幾個路徑 N〉〈N 個路徑〉〈種類〉〈說明〉。改名那類一筆帶好幾個路徑；`Auto-merging` 這類是說明，不是衝突。
//!
//! 怎麼分：只看種類以 `CONFLICT (` 開頭的筆。一個路徑收到的衝突種類全是 `CONFLICT (contents)` → 文字衝突（檔裡留了
//! `<<<<<<<` 記號，AI 讀得懂）；收到任何別種（二進位檔兩邊都改會同時出 `binary` 與 `contents`、一邊刪一邊改、
//! 兩邊改成不同名字、沒見過的）→ 別種：沒有記號，交給 AI 也只會默默選一邊。衝突清單上有、訊息裡卻沒說是哪種的也算別種。
//! 讀不懂的輸出、檔名不是 UTF-8 的檔（取回照名字找不到它、查不到記號）一律當別種（寧可多停下，不默默選邊）。

use super::git::Git;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// 只有這個種類算文字衝突。
pub const TEXT_KIND: &str = "CONFLICT (contents)";

/// 檔名不是 UTF-8 的衝突檔記成這個種類（git 沒有這種，這裡自己加的）。
pub const NOT_UTF8: &str = "檔名不是 UTF-8";

/// 衝突記號平常的長相，給說明文字用。要找檔裡有沒有，用 `markers`：專案改得了長度。
pub const MARKERS: [&str; 2] = ["<<<<<<< ", ">>>>>>> "];

/// 專案沒設 `conflict-marker-size` 時的長度。
const MARKER_SIZE: usize = 7;

/// 記號設得比這還長時，只認前面這麼多個字：長度是專案寫的，照樣做出來會吃光記憶體，控制程式打開暫停的卡就跟著當掉。
const LONGEST: usize = 1000;

/// 一次最多給 `git grep` 幾個檔名：全放進一個指令會太長、叫不起來。
const FILES_AT_ONCE: usize = 1000;

/// 合起來的結果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Merged {
    /// 合起來的內容（有衝突時檔裡帶著記號）。
    pub tree: String,
    /// 文字衝突的路徑，照字母排。
    pub text: Vec<String>,
    /// 別種衝突：路徑 → 收到的衝突種類（照出現順序）。
    pub other: BTreeMap<String, Vec<String>>,
}

impl Merged {
    pub fn clean(&self) -> bool {
        self.text.is_empty() && self.other.is_empty()
    }
}

/// 在控制程式那份算 `ours` 與 `theirs` 合起來的樣子（兩個提交都要在裡面）。專案的合併規則（`.gitattributes`）照 `ours` 那一版，
/// 不看資料夾現在停在哪一版：不然同樣兩版前後算出來不一樣，取回就認不出 AI 那份是不是這樣來的。
pub fn merge_tree(control: &Path, ours: &str, theirs: &str) -> Result<Merged, String> {
    run(
        Git::local(control).arg(format!("--attr-source={ours}")),
        ours,
        theirs,
    )
}

/// 同上，不看專案的合併規則（`since_agreed.rs` 在空的暫存 repo 裡認你同意過的那一版用）。
pub fn merge_tree_plain(repo: &Path, ours: &str, theirs: &str) -> Result<Merged, String> {
    run(Git::local(repo), ours, theirs)
}

fn run(git: super::git::Cmd, ours: &str, theirs: &str) -> Result<Merged, String> {
    let out = git
        .args([
            "merge-tree",
            "--write-tree",
            "-z",
            "--name-only",
            ours,
            theirs,
        ])
        .output()?;
    match out.code {
        0 | 1 => parse(&out.stdout, out.code == 0),
        code => Err(format!(
            "git merge-tree 失敗（結束碼 {code}）：{}",
            out.stderr.trim()
        )),
    }
}

/// 讀 `merge-tree -z --name-only` 的輸出（見檔頭）。`clean` 是結束碼為 0。
pub fn parse(out: &[u8], clean: bool) -> Result<Merged, String> {
    let parts: Vec<String> = out
        .split(|b| *b == 0)
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect();
    let tree = parts
        .first()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| format!("git merge-tree 的輸出讀不懂：{}", head_of(out)))?;
    if clean {
        return Ok(Merged {
            tree,
            ..Merged::default()
        });
    }
    let mut i = 1;
    let mut listed = Vec::new();
    while let Some(p) = parts.get(i) {
        i += 1;
        if p.is_empty() {
            break;
        }
        listed.push(p.clone());
    }
    let mut kinds: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut unreadable = false;
    while let Some(n) = parts.get(i) {
        if n.is_empty() {
            break;
        }
        let Ok(n) = n.parse::<usize>() else {
            unreadable = true;
            break;
        };
        let (Some(paths), Some(kind)) = (parts.get(i + 1..i + 1 + n), parts.get(i + 1 + n)) else {
            unreadable = true;
            break;
        };
        if kind.starts_with("CONFLICT (") {
            for p in paths {
                kinds.entry(p.clone()).or_default().push(kind.clone());
            }
        }
        // 〈路徑數〉〈路徑…〉〈種類〉〈說明〉
        i += n + 3;
    }
    for p in &listed {
        kinds.entry(p.clone()).or_default();
    }
    let mut merged = Merged {
        tree,
        ..Merged::default()
    };
    for (path, mut k) in kinds {
        // 檔名不是 UTF-8（讀成字串時換成了 U+FFFD）：取回照這個名字找不到檔、查不到記號，當別種停下。
        if path.contains('\u{FFFD}') {
            k.push(NOT_UTF8.to_string());
        }
        if !unreadable && !k.is_empty() && k.iter().all(|k| k == TEXT_KIND) {
            merged.text.push(path);
        } else {
            let mut k = k;
            if k.is_empty() {
                k.push("（沒說是哪種）".to_string());
            }
            merged.other.insert(path, k);
        }
    }
    if merged.clean() {
        // 結束碼說有衝突，卻分不出任何一個檔：當別種停下。
        merged
            .other
            .insert("（讀不出是哪個檔）".to_string(), vec![head_of(out)]);
    }
    Ok(merged)
}

/// 別種衝突說給人聽的一句（`assets/logo.png 兩邊都改了、不是文字`）。
pub fn say_other(path: &str, kinds: &[String]) -> String {
    let said: Vec<&str> = kinds
        .iter()
        .filter(|k| k.as_str() != TEXT_KIND)
        .map(|k| match k.as_str() {
            "CONFLICT (binary)" => "兩邊都改了、不是文字",
            "CONFLICT (modify/delete)" => "一邊刪掉、一邊改了",
            "CONFLICT (rename/rename)" => "兩邊改成不同名字",
            "CONFLICT (rename/delete)" => "一邊改名、一邊刪掉",
            "CONFLICT (file/directory)" => "一邊是檔、一邊是資料夾",
            "CONFLICT (add/add)" => "兩邊各自新增同名的檔",
            NOT_UTF8 => "檔名不是 UTF-8、AI 那份對不到",
            other => other,
        })
        .collect();
    let said = if said.is_empty() {
        kinds.join("、")
    } else {
        said.join("、")
    };
    format!("{path} {said}")
}

fn head_of(out: &[u8]) -> String {
    let text = String::from_utf8_lossy(out).replace('\0', "|");
    text.chars().take(200).collect()
}

/// 衝突記號在每個檔裡可能的開頭，跟 `files` 同順序。一行以它開頭就是還沒解完；不看 `=======`：Markdown 標題底線也長這樣。
/// 長度照 `at` 那一版的 `.gitattributes`，要給算合併時的 `ours`；讀不到、小於 1 都算沒設。
/// 值寫得不對（`12x`、大到裝不下）時，git 2.43 只讀開頭的數字，2.50 起當成沒設：兩種長度都找，不猜是哪一版 git 寫的，漏掉就會把沒解完的存進去。
pub fn markers(control: &Path, at: &str, files: &[String]) -> Result<Vec<Vec<String>>, String> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let out = Git::local(control)
        .args(["check-attr", "-z", "--stdin"])
        .arg(format!("--source={at}"))
        .arg("conflict-marker-size")
        .input((files.iter().flat_map(|f| [f.as_bytes(), b"\0"].concat())).collect())
        .run()?;
    // 一個檔三段：路徑、屬性名、值。值可以是空的，所以不用 `nul_split`。
    let parts: Vec<&[u8]> = out.stdout.split(|b| *b == 0).collect();
    let sizes: Vec<Vec<String>> = (parts.as_chunks::<3>().0.iter())
        .map(|[_, _, value]| {
            let value = String::from_utf8_lossy(value);
            let digits = value.strip_prefix('+').unwrap_or(&value);
            let end = digits.find(|c: char| !c.is_ascii_digit());
            // 舊版 git 收成 32 位元的整數，超過的繞回來。
            let old = digits[..end.unwrap_or(digits.len())].parse::<i64>();
            let new = digits.parse::<i32>();
            let mut sizes = [old.map_or(0, |n| n as i32), new.unwrap_or(0)]
                .map(|n| usize::try_from(n).ok().filter(|n| *n > 0))
                .map(|n| n.unwrap_or(MARKER_SIZE))
                .to_vec();
            sizes.dedup();
            (sizes.into_iter())
                .flat_map(|n| match n {
                    n if n > LONGEST => ["<", ">"].map(|c| c.repeat(LONGEST)),
                    n => ["<", ">"].map(|c| c.repeat(n) + " "),
                })
                .collect()
        })
        .collect();
    if sizes.len() != files.len() {
        return Err("git check-attr 回的檔數對不上，不知道衝突記號多長".to_string());
    }
    Ok(sizes)
}

/// `files` 裡，`rev` 那一版（在 `repo` 裡）還有衝突記號的，照字母排。`at` 同 `markers`。
pub fn still_marked(
    control: &Path,
    at: &str,
    repo: &Path,
    rev: &str,
    files: &[String],
) -> Result<Vec<String>, String> {
    let mut groups: BTreeMap<Vec<String>, Vec<&String>> = BTreeMap::new();
    for (file, marks) in files.iter().zip(markers(control, at, files)?) {
        groups.entry(marks).or_default().push(file);
    }
    let start = format!("{rev}:");
    let mut found = Vec::new();
    let batches =
        (groups.iter()).flat_map(|(m, all)| all.chunks(FILES_AT_ONCE).map(move |f| (m, f)));
    for (marks, files) in batches {
        let out = Git::local(repo)
            .args(["grep", "-l", "-z"])
            .args(marks.iter().flat_map(|m| ["-e".into(), format!("^{m}")]))
            .args([rev, "--"])
            .args(files)
            .output()?;
        // 結束碼 1 是一個都沒找到。
        if !matches!(out.code, 0 | 1) {
            return Err(format!("找不了衝突記號：{}", out.stderr.trim()));
        }
        found.extend(out.nul_split().iter().map(|row| {
            let row = String::from_utf8_lossy(row);
            row.strip_prefix(&start).unwrap_or(&row).to_string()
        }));
    }
    found.sort();
    // 檔換成資料夾、兩個名字剛好分在兩批時，底下的檔會列兩次。
    found.dedup();
    Ok(found)
}

/// `now` 那份內容裡，跟 `ours`、跟 `theirs` 都不一樣的檔。分不出交給 AI 的是不是兩邊合起來的內容時，只在這些檔裡找衝突記號：
/// 跟主分支一樣的檔不看，主分支的檔本來就可能寫著那種記號，改很多檔時名單也會長到指令放不下。
pub fn unlike_both(
    repo: &Path,
    ours: &str,
    theirs: &str,
    now: &str,
) -> Result<Vec<String>, String> {
    let differ = |from: &str| -> Result<Vec<String>, String> {
        let out = Git::local(repo)
            .args(["diff-tree", "-r", "-z", "--name-only", from, now])
            .run()?;
        let name = |f: &Vec<u8>| String::from_utf8_lossy(f).into_owned();
        Ok(out.nul_split().iter().map(name).collect())
    };
    let theirs: BTreeSet<String> = differ(theirs)?.into_iter().collect();
    let mut files = differ(ours)?;
    files.retain(|f| theirs.contains(f));
    Ok(files)
}
