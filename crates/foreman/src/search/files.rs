//! 搜尋要讀的檔：每一步的紀錄（執行資料夾的 `changes.json`、`asks.jsonl`）、產出資料夾第一層、舊看板每條線第一層的 `.md`。
//!
//! 只讀。先列出要讀哪些檔（`Listed`），再由四條執行緒讀（`read_all`）；讀不到的、超過大小的都記下來，由呼叫的一方印數目，
//! 不默默漏掉。不進子資料夾：產出的子資料夾多半是複製來的原始紀錄，舊看板的是截圖與草稿資料夾。

use super::Doc;
use crate::read_file;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// 照原文讀的檔最多讀多大，超過的不搜、列出數目。2027-01-01 量過舊看板最大的 `.md` 不到 1 MB；
/// 留五倍，又擋得住誤放進來的大資料檔。真的筆記被它擋到時再放寬。
pub const PLAIN_MAX: u64 = 5 << 20;
/// 產出資料夾裡搜哪幾種檔。
pub const OUTPUT_EXTS: [&str; 3] = ["md", "txt", "csv"];
/// 幾條執行緒一起讀。2027-01-01 實測約 400 個執行紀錄檔：4 條 1.7 秒，再多條沒有更快（卡在磁碟），
/// 又不會吃滿一台正在跑工作的機器。換成讀得更快的磁碟、量到多條明顯更快時再調。
const THREADS: usize = 4;

/// 檔要怎麼轉成字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// 照原文。
    Plain,
    /// 執行資料夾的改檔清單：一個檔一行「改法 路徑」。
    Changes,
    /// 執行資料夾的動作紀錄：一個動作一行。
    Asks,
}

impl Form {
    /// 最多讀多大：執行資料夾的檔跟控制程式收的上限一樣（`RUN_FILE_MAX`），控制程式收得下的搜尋也搜得到。
    pub fn max(self) -> u64 {
        match self {
            Form::Plain => PLAIN_MAX,
            Form::Changes | Form::Asks => read_file::RUN_FILE_MAX,
        }
    }

    /// 執行資料夾的檔是控制程式自己寫的，本來就不會有第二個名字；有硬連結就不讀，當成讀不到
    /// （工作裡的 AI 准下搜尋，擺一個連到別處的名字就能借它讀到不准讀的檔）。
    /// 照原文讀的（產出、舊看板）准硬連結：放好產出時會留硬連結。檔是捷徑時哪一種都不跟，
    /// 舊位置留的捷徑是資料夾，由列資料夾那一步跟（`subdirs`、`first_level`）。
    fn own_record(self) -> bool {
        self != Form::Plain
    }
}

/// 一個要讀的檔。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    pub path: PathBuf,
    pub owner: String,
    pub kind: String,
    pub form: Form,
}

/// 列出來的檔，與列的時候就知道不搜的。
#[derive(Debug, Default)]
pub struct Listed {
    pub want: Vec<Want>,
    /// 讀不到的：路徑 → 原因。
    pub unread: BTreeMap<PathBuf, String>,
    /// 超過大小上限沒搜的：（路徑, 上限）。
    pub too_big: Vec<(PathBuf, u64)>,
    /// 列過的檔（認得出來的完整路徑），同一個檔從兩個來源列到只算一次。
    seen: std::collections::HashSet<PathBuf>,
}

impl Listed {
    /// 加一個檔：同一個檔列過就跳過，超過大小記進 `too_big`。
    pub fn add(&mut self, path: PathBuf, owner: &str, kind: String, form: Form) {
        // 只把上層資料夾換成真正的位置（舊位置的資料夾捷徑與新位置算同一個檔）；檔本身是捷徑時照自己的名字列，
        // 不能先佔掉它指到那個檔的名額。
        let real = match (path.parent().map(Path::canonicalize), path.file_name()) {
            (Some(Ok(dir)), Some(name)) => dir.join(name),
            _ => path.clone(),
        };
        if !self.seen.insert(real) {
            return;
        }
        match path.symlink_metadata() {
            Ok(m) if !m.is_file() => {
                self.unread
                    .insert(path, "不是一般的檔（捷徑不跟）".to_string());
            }
            Ok(m) if form.own_record() && std::os::unix::fs::MetadataExt::nlink(&m) > 1 => {
                self.unread
                    .insert(path, "有別的名字連到同一個檔（硬連結不讀）".to_string());
            }
            Ok(m) if m.len() > form.max() => self.too_big.push((path, form.max())),
            Ok(_) => self.want.push(Want {
                path,
                owner: owner.to_string(),
                kind,
                form,
            }),
            Err(e) => {
                self.unread.insert(path, e.to_string());
            }
        }
    }

    /// 資料夾讀不到時記一筆。不在的不算：還沒開過工作、沒搬過東西都是正常的。
    fn entries(&mut self, dir: &Path) -> Vec<std::fs::DirEntry> {
        match std::fs::read_dir(dir) {
            Ok(it) => {
                let mut out = Vec::new();
                for e in it {
                    match e {
                        Ok(e) => out.push(e),
                        Err(e) => {
                            self.unread.insert(dir.to_path_buf(), e.to_string());
                        }
                    }
                }
                out
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                self.unread.insert(dir.to_path_buf(), e.to_string());
                Vec::new()
            }
        }
    }

    /// 執行資料夾 `<runs>/j<工作>-r<執行>/` 的兩個紀錄檔。`owner` 回那件的名字；回 `None` 的不搜（`--project` 篩掉的）。
    pub fn runs(&mut self, runs: &Path, owner: impl Fn(i64) -> Option<String>) {
        for e in self.entries(runs) {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some((job, run)) = run_dir_name(&name) else {
                continue;
            };
            let Some(who) = owner(job) else {
                continue;
            };
            let dir = e.path();
            // 名字像執行資料夾、卻不是資料夾（捷徑、一般的檔）：控制程式不會這樣建，記下來不跟。
            match e.file_type() {
                Ok(t) if t.is_dir() => {}
                Ok(_) => {
                    self.unread
                        .insert(dir, "不是資料夾（捷徑或一般的檔，不跟）".to_string());
                    continue;
                }
                Err(err) => {
                    self.unread.insert(dir, err.to_string());
                    continue;
                }
            }
            for (file, kind, form) in [
                (
                    crate::worker::collect::CHANGES_FILE,
                    "改了哪些檔",
                    Form::Changes,
                ),
                (crate::guard::ASKS_FILE, "下了什麼指令", Form::Asks),
            ] {
                let at = dir.join(file);
                // 只有確定不在的才跳過（那一步沒改檔、沒下指令）；資料夾進不去這類讀不到的要記下來。
                match at.symlink_metadata() {
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => {
                        self.unread.insert(at, err.to_string());
                    }
                    Ok(_) => self.add(at, &who, format!("{kind}（第 {run} 次執行）"), form),
                }
            }
        }
    }

    /// 一個資料夾第一層的 `.md`、`.txt`、`.csv`（`exts`）。只略過資料夾；檔是捷徑、讀不到的由 `add` 記下來。
    pub fn first_level(&mut self, dir: &Path, owner: &str, label: &str, exts: &[&str]) {
        let mut files: Vec<PathBuf> = (self.entries(dir).into_iter())
            .filter(|e| !e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| exts.iter().any(|e| x == *e)))
            .collect();
        files.sort();
        for p in files {
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            self.add(p, owner, format!("{label} {name}"), Form::Plain);
        }
    }

    /// 一個上層底下每個資料夾（`lines/` 這種）：回（資料夾, 名字）。
    /// 指到資料夾的捷徑也算（舊位置留的捷徑）；斷掉的捷徑不算，其他讀不到的記下來。
    pub fn subdirs(&mut self, dir: &Path) -> Vec<(PathBuf, String)> {
        let mut out = Vec::new();
        for e in self.entries(dir) {
            let path = e.path();
            match path.metadata() {
                Ok(m) if m.is_dir() => {
                    out.push((path, e.file_name().to_string_lossy().into_owned()));
                }
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    self.unread.insert(path, err.to_string());
                }
            }
        }
        out.sort();
        out
    }
}

/// `j12-r3` → (12, 3)；不是這種名字的（`j10-prints.json`）回 `None`。
pub fn run_dir_name(name: &str) -> Option<(i64, u64)> {
    let (job, run) = name.strip_prefix('j')?.split_once("-r")?;
    Some((job.parse().ok()?, run.parse().ok()?))
}

/// 讀全部的檔。`keep`：讀完的字留不留（沒有一個詞的不留，省記憶體）。
/// 回讀好的（照列的順序）與讀不到的。
pub fn read_all(
    want: &[Want],
    keep: &(dyn Fn(&Doc) -> bool + Sync),
) -> (Vec<Doc>, Vec<(PathBuf, String)>) {
    let next = AtomicUsize::new(0);
    let got: Mutex<Vec<(usize, Doc)>> = Mutex::new(Vec::new());
    let bad: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..THREADS {
            s.spawn(|| {
                let (mut mine, mut broke) = (Vec::new(), Vec::new());
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(w) = want.get(i) else { break };
                    match read(w) {
                        Ok(doc) if keep(&doc) => mine.push((i, doc)),
                        Ok(_) => {}
                        Err(why) => broke.push((w.path.clone(), why)),
                    }
                }
                got.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .extend(mine);
                bad.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .extend(broke);
            });
        }
    });
    let mut got = got
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    got.sort_by_key(|(i, _)| *i);
    let mut bad = bad
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    bad.sort();
    (got.into_iter().map(|(_, d)| d).collect(), bad)
}

/// 讀一個檔、轉成字。
pub fn read(w: &Want) -> Result<Doc, String> {
    let max = w.form.max();
    let bytes = if w.form.own_record() {
        read_file::read_unlinked(&w.path, max)
    } else {
        read_file::read_regular(&w.path, max).map(|(b, _)| b)
    }
    .map_err(|e| e.to_string())?;
    let raw = String::from_utf8_lossy(&bytes);
    let text = match w.form {
        Form::Plain => raw.into_owned(),
        Form::Changes => changes(&raw)?,
        Form::Asks => asks(&raw),
    };
    Ok(Doc {
        owner: w.owner.clone(),
        kind: w.kind.clone(),
        place: w.path.to_string_lossy().into_owned(),
        text,
    })
}

/// 改檔清單：`files` 每個一行「改法 路徑」，`skipped` 每個一行「沒收 …」。
fn changes(raw: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("讀不懂：{e}"))?;
    let mut out = Vec::new();
    for f in v
        .get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let text = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        out.push(format!("{} {}", text("change"), text("path")));
    }
    for s in v
        .get("skipped")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        out.push(format!(
            "沒收 {}",
            crate::store::search::flatten(&s.to_string()).replace('\n', " ")
        ));
    }
    Ok(out.join("\n"))
}

/// 動作紀錄：一行一個動作「第幾個 工具 做了什麼」，被擋的接原因；讀不懂的行照原樣。
fn asks(raw: &str) -> String {
    let mut out = Vec::new();
    for line in raw.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            out.push(line.to_string());
            continue;
        };
        let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let n = v.get("n").and_then(Value::as_u64).unwrap_or(0);
        let mut s = format!("{n}. {} {}", text("tool"), text("what").replace('\n', " "));
        if text("verdict") != "pass" && !text("verdict").is_empty() {
            s.push_str(&format!("（{}：{}）", text("verdict"), text("why")));
        }
        out.push(s);
    }
    out.join("\n")
}

/// 舊看板一條線的標題、狀態與 repo（`item.json`）；讀不到回原因。
pub fn board_item(dir: &Path) -> Result<(String, String, Option<String>), String> {
    let at = dir.join("item.json");
    let (bytes, _) =
        read_file::read_regular(&at, PLAIN_MAX).map_err(|e| format!("item.json 讀不到：{e}"))?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| format!("item.json 讀不懂：{e}"))?;
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Ok((
        text("title").unwrap_or_default(),
        text("state").unwrap_or_default(),
        text("repo"),
    ))
}

/// 產出資料夾名字開頭的編號：`T423-盤點…` → `T423`，`79-plan…` → `79`；看不出來回 `None`。
pub fn leading_code(name: &str) -> Option<&str> {
    let head = name.split('-').next()?;
    let digits = head.strip_prefix(['C', 'T', 'M', 'P']).unwrap_or(head);
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some(head)
}
