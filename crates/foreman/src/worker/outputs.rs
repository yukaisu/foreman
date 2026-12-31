//! 產出資料夾：每件工作一個，放給使用者看的檔（AI 放進 `foreman-to-user/` 的）與每一版示意圖（`mockups/<n>/`）。
//! 工作做完或放棄後都留著，不自動刪。網頁照 `outputs.dir` 列它（`web/data/files.rs`），位置跟那邊一致。
//!
//! 兩段接力，大檔不拖慢巡查：
//! 1. 工人（只管一件工作）在 AI 說這格做完時把檔複製到暫存處 `<上層>/.foreman-staging/j<工作>-r<執行>/`：
//!    一般檔放 `files/`、示意圖放 `mockups/`（`gave.rs`）。
//! 2. 巡查收結果時（`watch.rs` 的 `take_result`）用硬連結放進產出資料夾（同一顆磁碟上給同一個檔多一個名字，瞬間完成、
//!    不多佔空間），放好才把結果送給資料檔（先放檔再記帳：資料檔說有第 n 版示意圖，圖就一定在）。
//!
//! 暫存處跟產出資料夾在同一個上層底下（上層是 `lines/` 時放再上一層，`staging_root`），一定同一顆磁碟。一般檔先連到暫存處的 `placing/`、再改名搬進產出資料夾最上層：
//! 產出資料夾裡不會出現暫存名（網頁清單看不到半成品）。每份搬進去之前先把大小與修改時間寫進暫存處 `placed/`，
//! 判定不放的舊稿記在 `dropped/`，同一個暫存處重放（送結果失敗、示意圖放不進去會重來）照那兩份走，跟第一次一樣。
//!
//! 同名的檔只蓋掉程式自己放、使用者沒動過的那份。使用者改過的（大小或修改時間跟資料檔 `output_files` 記的不一樣）、
//! 不是程式放的同名檔一律不碰，新的另存成 `草稿-2.md`、`草稿-3.md`，號碼最大的是 AI 最新的一份（`target_for`）。

use crate::store::said::Image;
use crate::store::{JobId, OutputFile, PlacedFile};
use crate::workspace::remove_tree;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

/// 暫存處的上層，放在產出資料夾旁邊（點開頭：網頁與 VSCode 預設不顯示）。
pub const STAGING: &str = ".foreman-staging";
/// 暫存處裡一般檔、示意圖、正在放的各一個資料夾。
pub const FILES: &str = "files";
pub const MOCKUPS: &str = "mockups";
const PLACING: &str = "placing";
/// 暫存處裡每份一般檔放好時記的大小與修改時間（檔名同 `files/` 裡的），重放照這份記，不從硬碟重量（`Stamped`）。
const PLACED: &str = "placed";
/// 暫存處裡判定「舊稿原樣放回來、不放」的那幾份各一個空檔（檔名同 `files/` 裡的），重放照樣不放（`drop_old_copies`）。
const DROPPED: &str = "dropped";

/// 產出資料夾名字裡短名最多取幾個字（跟舊看板一樣）。
const TITLE_CHARS: usize = 30;

/// 設過產出位置的專案（`project_outputs`），新工作的產出資料夾開在 `<那個資料夾>/lines/` 底下，跟舊看板同一處。
pub const LINES: &str = "lines";
/// 使用者放檔給 AI 看的資料夾，在專案產出位置的最上層（跟 `lines/` 同一層）；只告訴 AI 位置（`brief.uploads`）。
pub const UPLOADS: &str = "上傳";

/// 放產出資料夾的上層 `home` 旁的暫存處上層。`home` 叫 `lines` 時放再上一層：舊看板把 `lines/` 底下每個資料夾
/// 當成一條線，暫存處放在裡面會被列成一條。
pub fn staging_root(home: &Path) -> PathBuf {
    match home.parent() {
        Some(up) if home.file_name().is_some_and(|n| n == LINES) => up.join(STAGING),
        _ => home.join(STAGING),
    }
}

/// 設產出位置之前先試一次：`<dir>/lines/` 與暫存處上層建得起來，暫存處寫得進檔、連得到 `lines/`（產出靠硬連結從暫存處放進去）。
/// 建了試寫的兩個檔就刪掉；`lines/` 與暫存處上層留著（之後本來就要用）。不行回給人看的原因。
pub fn try_home(dir: &Path) -> Result<(), String> {
    if dir.to_str().is_none() {
        return Err(format!("路徑不是 UTF-8，資料檔記不下：{}", dir.display()));
    }
    let lines = dir.join(LINES);
    let staging = staging_root(&lines);
    let fail = |at: &Path, e: std::io::Error| format!("{} 寫不進去：{e}", at.display());
    for d in [&lines, &staging] {
        std::fs::create_dir_all(d).map_err(|e| fail(d, e))?;
    }
    let name = format!(".foreman-try-{}", std::process::id());
    let (probe, linked) = (staging.join(&name), lines.join(&name));
    // 只刪自己這次建成的：上次試到一半留下的同名檔（pid 重複）先清掉再試，連不上時不去刪 `lines/` 裡不是這次建的檔。
    let _ = std::fs::remove_file(&linked);
    let _ = std::fs::remove_file(&probe);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map_err(|e| fail(&staging, e))?;
    let link = std::fs::hard_link(&probe, &linked);
    if link.is_ok() {
        std::fs::remove_file(&linked).map_err(|e| fail(&lines, e))?;
    }
    std::fs::remove_file(&probe).map_err(|e| fail(&staging, e))?;
    link.map_err(|e| {
        format!(
            "{} 與 {} 之間不能建硬連結（產出靠它放進去）：{e}；兩邊要在同一顆本機一般磁碟上",
            staging.display(),
            lines.display()
        )
    })
}

/// 一次執行的暫存處。
pub fn staging_dir(staging_root: &Path, job: JobId, run: u64) -> PathBuf {
    staging_root.join(format!("j{job}-r{run}"))
}

/// 產出資料夾名字的開頭：給人看的編號（`C1038`）；還沒編到號用 `工作<內部數字>`，前面加字才不會被當成編號。
fn head(job: JobId, code: Option<&str>) -> String {
    code.map_or_else(|| format!("工作{job}"), str::to_string)
}

/// 產出資料夾的名字：`<編號>-<短名>`，短名是空的只用編號。
pub fn dir_name(job: JobId, code: Option<&str>, title: &str) -> String {
    let head = head(job, code);
    let short = short_name(title);
    if short.is_empty() {
        head
    } else {
        format!("{head}-{short}")
    }
}

/// 標題取短名，規則照舊看板（`wfboard.py` 的 `short_name`，第二份，只影響好不好看，認同一件靠編號開頭）：
/// 拿掉開頭的 `type(scope):`、切在第一個「，：（(」之前（「、」不切）、只留文字數字底線與 `-`、最多 30 字。
/// 結果不會有冒號、括號、`/`、`.`、空白：聊天裡的連結點得開，也只會有一層。
pub fn short_name(title: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let text = title.trim();
    let rest = strip_type(text, word).unwrap_or(text);
    rest.split(['，', '：', '（', '('])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| word(*c) || *c == '-')
        .take(TITLE_CHARS)
        .collect()
}

/// `feat(scope)!: 描述` 拿掉開頭那段回「描述」；開頭不是這種樣子回 `None`。
fn strip_type(text: &str, word: impl Fn(char) -> bool) -> Option<&str> {
    let end = text.find(|c: char| !word(c))?;
    if end == 0 {
        return None;
    }
    let mut rest = &text[end..];
    if let Some(inner) = rest.strip_prefix('(')
        && let Some(close) = inner.find(')')
    {
        rest = &inner[close + 1..];
    }
    let rest = rest.strip_prefix('!').unwrap_or(rest);
    Some(rest.strip_prefix(':')?.trim_start())
}

/// 在 `home` 底下找或建這件工作的產出資料夾，回它的路徑。
/// - 有編號：`home` 第一層已經有叫 `<編號>` 或 `<編號>-…` 的資料夾就用它（同編號就是同一件，例如從舊看板搬來的；
///   好幾個時照舊看板取名字排序第一個），沒有才建 `<編號>-<短名>`。裡面原有的檔不會被蓋（`target_for`）。
/// - 還沒編到號：建 `工作<內部數字>-<短名>`；同名的已經在而且不是空的就接 `-2`、`-3`（內部數字不是每份資料檔都不同），
///   空的照用（上次建好、還沒記帳就被砍）。
pub fn make_dir(
    home: &Path,
    job: JobId,
    code: Option<&str>,
    title: &str,
) -> Result<PathBuf, String> {
    if let Some(code) = code
        && let Some(found) = same_code(home, code)?
    {
        return Ok(found);
    }
    let base = dir_name(job, code, title);
    let mut n = 1;
    loop {
        let name = if n == 1 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        let dir = home.join(&name);
        match std::fs::read_dir(&dir).map(|mut d| d.next().is_some()) {
            Ok(true) => n += 1,
            Ok(false) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir_all(&dir)
                    .map_err(|e| format!("產出資料夾 {} 建不了：{e}", dir.display()))?;
                return Ok(dir);
            }
            Err(e) => return Err(format!("產出資料夾 {} 讀不了：{e}", dir.display())),
        }
    }
}

/// `home` 第一層叫 `<編號>` 或 `<編號>-…` 的資料夾（捷徑指到資料夾也算），名字排序第一個；`home` 還不在回 `None`。
pub fn same_code(home: &Path, code: &str) -> Result<Option<PathBuf>, String> {
    let entries = match std::fs::read_dir(home) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{} 讀不了：{e}", home.display())),
    };
    let dash = format!("{code}-");
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name == code || name.starts_with(&dash)
        })
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    found.sort();
    Ok(found.into_iter().next())
}

/// 放到一半失敗：`placed` 是失敗前已經放好的（要照樣記帳，不然下一次會被當成使用者改過或不是程式放的），`why` 是原因。
#[derive(Debug)]
pub struct Partial {
    pub placed: Vec<PlacedFile>,
    pub why: String,
}

impl From<String> for Partial {
    fn from(why: String) -> Partial {
        Partial {
            placed: Vec::new(),
            why,
        }
    }
}

/// 暫存處 `files/` 底下的 `names` 放進產出資料夾最上層，回實際放成什麼名字（給資料檔記，`Ledger::OutputFiles`）。
/// `known` 是資料檔記過的每一份。放在哪個名字由 `target_for` 決定：使用者改過的、不是程式放的同名檔不蓋，另存成 `-2`、`-3`。
/// 同一次交了好幾個同原名的（AI 把給它的舊稿一起放回來），內容跟同原名既有某份一樣的不放（`drop_old_copies`）。
/// 放到一半失敗時錯誤帶著已放好的那幾份（`Partial`）。
pub fn place_files(
    staging: &Path,
    out: &Path,
    names: &[String],
    known: &[PlacedFile],
) -> Result<Vec<PlacedFile>, Partial> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    std::fs::create_dir_all(out)
        .map_err(|e| format!("產出資料夾 {} 建不了：{e}", out.display()))?;
    for dir in [PLACING, PLACED, DROPPED].map(|d| staging.join(d)) {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("暫存處 {} 建不了：{e}", dir.display()))?;
    }
    let wanted: Vec<(&str, String)> = names
        .iter()
        .map(|name| {
            let base = known
                .iter()
                .find(|k| &k.name == name)
                .map_or_else(|| name.clone(), |k| k.base.clone());
            (name.as_str(), base)
        })
        .collect();
    let wanted = drop_old_copies(staging, out, wanted, known)?;
    let mut used: Vec<String> = Vec::new();
    let mut placed = Vec::new();
    for (name, base) in wanted {
        match place_one(staging, out, name, &base, known, &used) {
            Ok(to) => {
                used.push(to.name.clone());
                placed.push(PlacedFile { base, ..to });
            }
            Err(why) => return Err(Partial { placed, why }),
        }
    }
    Ok(placed)
}

/// 放一份：決定名字（`target_for`）→ 先把要記的大小與時間寫進暫存處 `placed/` → 連到 `placing/` → 改名搬進產出資料夾。
/// 回的 `base` 是空的，由呼叫的一方填。
///
/// 大小與時間量暫存處那份：硬連結同一個檔，搬過去不變。先寫再搬，所以搬好的每一份都有記；
/// 上次已經放好的（`already`）照記的那份回，不從硬碟重量：放好到重放之間使用者就地改了它（VSCode、`echo >` 都不換檔），
/// 重量會把他改的當成程式放的，下次 AI 交同名檔就蓋掉。拿掉這段，tests/job_outputs.rs「兩次放之間使用者改了」那支會紅。
fn place_one(
    staging: &Path,
    out: &Path,
    name: &str,
    base: &str,
    known: &[PlacedFile],
    used: &[String],
) -> Result<PlacedFile, String> {
    let from = staging.join(FILES).join(name);
    let to = target_for(base, known, out, &from, used)?;
    let note = staging.join(PLACED).join(name);
    // 紀錄跟著暫存處那個檔走，不管上次放在哪個名字：放好後使用者把它改名再改內容，在新名字找到的照樣是放好時的大小與時間。
    let (size, mtime_us) = match (to.already, Stamped::read(&note)) {
        (true, Some(s)) => (s.size, s.mtime_us),
        // 舊版放的（還沒有這份紀錄）或紀錄被弄壞：只能量硬碟上的。
        (true, None) => stamp(&out.join(&to.name))
            .ok_or_else(|| format!("{} 放好卻讀不到：{}", to.name, out.display()))?,
        (false, _) => {
            let (size, mtime_us) =
                stamp(&from).ok_or_else(|| format!("{} 讀不到或不是一般檔", from.display()))?;
            Stamped { size, mtime_us }.write(&note)?;
            let mid = staging.join(PLACING).join(name);
            remove_tree(&mid)?;
            std::fs::hard_link(&from, &mid)
                .map_err(|e| format!("{} 連不到 {}：{e}", from.display(), mid.display()))?;
            std::fs::rename(&mid, out.join(&to.name))
                .map_err(|e| format!("{} 放不進產出資料夾 {}：{e}", name, out.display()))?;
            (size, mtime_us)
        }
    };
    Ok(PlacedFile {
        name: to.name,
        base: String::new(),
        n: to.n,
        size,
        mtime_us,
    })
}

/// 暫存處 `placed/<原檔名>` 的內容：放好時的大小與修改時間（微秒），一行一個。
struct Stamped {
    size: i64,
    mtime_us: i64,
}

impl Stamped {
    fn write(&self, path: &Path) -> Result<(), String> {
        let text = format!("{}\n{}\n", self.size, self.mtime_us);
        std::fs::write(path, text).map_err(|e| format!("暫存處 {} 寫不了：{e}", path.display()))
    }

    /// 讀回記的那份；沒有或讀不懂回 `None`。
    fn read(path: &Path) -> Option<Stamped> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut lines = text.lines();
        Some(Stamped {
            size: lines.next()?.parse().ok()?,
            mtime_us: lines.next()?.parse().ok()?,
        })
    }
}

/// 一份要放的檔落在哪個名字、第幾份；`already` 是上次已經放好（記帳前被砍），這次不用再放。
#[derive(Debug, PartialEq, Eq)]
struct Target {
    name: String,
    n: i64,
    already: bool,
}

/// 原名 `base` 的第 `n` 份叫什麼：第 1 份就是原名，之後在副檔名前接 `-n`（`草稿.md` → `草稿-2.md`；沒有副檔名接在最後）。
pub fn named(base: &str, n: i64) -> String {
    if n <= 1 {
        return base.to_string();
    }
    match base.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem}-{n}.{ext}"),
        _ => format!("{base}-{n}"),
    }
}

/// 產出資料夾裡一個名字現在的（大小, 修改時間的微秒）；不在、或不是一般檔（使用者換成資料夾、捷徑）回 `None`。
/// 存微秒不存奈秒：奈秒的數字超過 JavaScript 能精確表示的整數，用 node 讀資料檔的工具（`scripts/redteam-run.mjs`）會整份讀不了。
fn stamp(path: &Path) -> Option<(i64, i64)> {
    let m = std::fs::symlink_metadata(path).ok()?;
    if !m.file_type().is_file() {
        return None;
    }
    let size = i64::try_from(m.size()).unwrap_or(i64::MAX);
    Some((
        size,
        m.mtime()
            .saturating_mul(1_000_000)
            .saturating_add(m.mtime_nsec() / 1_000),
    ))
}

/// 這個名字上有東西、而且不是程式放好之後沒動過的那份：沒有紀錄（使用者放的、舊看板留下的）、不是一般檔、
/// 大小或修改時間跟記的不一樣（使用者改過）。不算內容指紋：檔可到 500 MB，會拖慢巡查；誤判只會多存一份，不會蓋掉。
fn touched(out: &Path, name: &str, record: Option<&PlacedFile>) -> bool {
    if std::fs::symlink_metadata(out.join(name)).is_err() {
        return false;
    }
    match (record, stamp(&out.join(name))) {
        (Some(r), Some((size, mtime_us))) => r.size != size || r.mtime_us != mtime_us,
        _ => true,
    }
}

/// 原名 `base` 這次放哪（「沒動過就蓋掉」：判完到改名之間的幾微秒裡使用者剛好存檔，那一次會被蓋掉。
/// 先不處理：要擋得用 `renameat2` 的 `RENAME_NOREPLACE` 改寫放法，機率小到不值得；README〈產出資料夾〉同寫）：
/// 1. 同原名的每個候選名（第 1 份到記過的最新一份，再往上到第一個空的名字）有跟暫存處同一份（同一個 inode）的，
///    就是上次放好、還沒記到就被砍：直接用它，不多出一份。
/// 2. 否則從最新那份開始：沒被改過就蓋掉它；被改過、有沒紀錄的東西、別的原名記過這個名字（AI 本來就交過叫 `X-2.md` 的另一份）、
///    或這一次已經放過這個名字，就往下一個號碼找。
///
/// 改成一律用原名（照舊蓋掉），tests/job_outputs.rs「改過的草稿」那幾支會紅。
fn target_for(
    base: &str,
    known: &[PlacedFile],
    out: &Path,
    from: &Path,
    used: &[String],
) -> Result<Target, String> {
    let staged = std::fs::metadata(from).map_err(|e| format!("{} 讀不到：{e}", from.display()))?;
    let latest = (known.iter())
        .filter(|k| k.base == base)
        .map(|k| k.n)
        .max()
        .unwrap_or(1);
    let mut k = 1;
    loop {
        let name = named(base, k);
        let here = std::fs::symlink_metadata(out.join(&name)).ok();
        if here.is_none() && k >= latest {
            break;
        }
        if here.is_some_and(|m| m.dev() == staged.dev() && m.ino() == staged.ino())
            && !used.contains(&name)
        {
            return Ok(Target {
                name,
                n: k,
                already: true,
            });
        }
        k += 1;
    }
    let mut n = latest;
    loop {
        let name = named(base, n);
        let record = known.iter().find(|k| k.name == name);
        let other = record.is_some_and(|r| r.base != base);
        if !used.contains(&name) && !other && !touched(out, &name, record) {
            return Ok(Target {
                name,
                n,
                already: false,
            });
        }
        n += 1;
    }
}

/// 同一次交了兩個以上同原名的（例：AI 交新的 `草稿.md`，又把給它看的舊稿 `草稿-2.md` 原樣放回來）：
/// 內容跟同原名記過、還在的某一份一模一樣的不放，其餘照順序放（第二個會取下一個號碼）。只交一個的不比，照常放。
/// 同原名有一份跟暫存處的就是同一個檔（同一個 inode）的，是上次自己放好、還沒記到就被砍：一定留著，交給 `target_for` 補記；
/// 不然重放時會把自己剛放的當成舊稿丟掉、少記一份（tests/job_outputs.rs「重放兩份同原名的」那支會紅）。
/// 判定不放的記在暫存處 `dropped/`，重放照樣不放：第一次放好後同原名的那份已經換成新稿，再比一次會比不到、把舊稿另存成
/// 號碼最大的一份（「重放照樣不放舊稿」那支會紅）。
fn drop_old_copies<'a>(
    staging: &Path,
    out: &Path,
    wanted: Vec<(&'a str, String)>,
    known: &[PlacedFile],
) -> Result<Vec<(&'a str, String)>, String> {
    let mut kept = Vec::with_capacity(wanted.len());
    for (name, base) in &wanted {
        if wanted.iter().filter(|(_, b)| b == base).count() < 2 {
            kept.push((*name, base.clone()));
            continue;
        }
        let dropped = staging.join(DROPPED).join(name);
        if dropped.exists() {
            continue;
        }
        let from = staging.join(FILES).join(name);
        let staged =
            std::fs::metadata(&from).map_err(|e| format!("{} 讀不到：{e}", from.display()))?;
        let family: Vec<&PlacedFile> = known.iter().filter(|k| &k.base == base).collect();
        let ours = family.iter().any(|k| {
            std::fs::symlink_metadata(out.join(&k.name))
                .is_ok_and(|m| m.dev() == staged.dev() && m.ino() == staged.ino())
        });
        if ours {
            kept.push((*name, base.clone()));
            continue;
        }
        let mut old = false;
        for k in family {
            if same_content(&from, &out.join(&k.name))? {
                old = true;
                break;
            }
        }
        if old {
            std::fs::write(&dropped, "")
                .map_err(|e| format!("暫存處 {} 寫不了：{e}", dropped.display()))?;
        } else {
            kept.push((*name, base.clone()));
        }
    }
    Ok(kept)
}

/// 兩個檔內容一不一樣；`b` 不在或不是一般檔算不一樣。先比大小，一樣才一段段比。
fn same_content(a: &Path, b: &Path) -> Result<bool, String> {
    use std::io::Read as _;
    let Some((size_b, _)) = stamp(b) else {
        return Ok(false);
    };
    let size_a = std::fs::metadata(a)
        .map_err(|e| format!("{} 讀不到：{e}", a.display()))?
        .len();
    if i64::try_from(size_a).ok() != Some(size_b) {
        return Ok(false);
    }
    let open =
        |p: &Path| std::fs::File::open(p).map_err(|e| format!("{} 讀不到：{e}", p.display()));
    let (mut fa, mut fb) = (open(a)?, open(b)?);
    let (mut ba, mut bb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let na = fa
            .read(&mut ba)
            .map_err(|e| format!("{} 讀不到：{e}", a.display()))?;
        if na == 0 {
            return Ok(true);
        }
        fb.read_exact(&mut bb[..na])
            .map_err(|e| format!("{} 讀不到：{e}", b.display()))?;
        if ba[..na] != bb[..na] {
            return Ok(false);
        }
    }
}

/// 使用者改過、題目要點名的檔（`OrderGiven::edited`），照檔名排。每個原名最多一份：
/// 被改過（`touched`），而且修改時間比「交出這個原名最新那份的那次執行」開始的時間晚。
/// 所以 AI 照他改的交了 `-2` 之後沒再改就退回，題目不再點名舊稿；AI 重寫途中他才存的，下次會點名。好幾份都算時取最晚改的。
/// 沒紀錄的檔不在這裡：不知道是誰放的，只是不蓋。
pub fn edited(out: &Path, known: &[OutputFile]) -> Vec<String> {
    let mut bases: Vec<&str> = known.iter().map(|k| k.file.base.as_str()).collect();
    bases.sort_unstable();
    bases.dedup();
    let mut names = Vec::new();
    for base in bases {
        let family: Vec<&OutputFile> = known.iter().filter(|k| k.file.base == base).collect();
        let Some(last) = family.iter().max_by_key(|k| k.run) else {
            continue;
        };
        // 比到毫秒（執行開始時間只記到毫秒）：同一毫秒裡改的不算晚，免得 AI 照他改的交了之後還被點名。
        let newest = (family.iter())
            .filter(|k| touched(out, &k.file.name, Some(&k.file)))
            .filter_map(|k| stamp(&out.join(&k.file.name)).map(|(_, at)| (at, &k.file.name)))
            .filter(|(at, _)| at / 1_000 > last.run_started_at)
            .max();
        if let Some((_, name)) = newest {
            names.push(name.clone());
        }
    }
    names.sort();
    names
}

/// 兩個路徑在同一瞬間對調（`renameat2` 帶 `RENAME_EXCHANGE`）：兩邊都要已經在、在同一顆磁碟上。搬產出資料夾用
/// （`cmd_outputs_move.rs`）：舊位置換成捷徑的那一刻，沒有兩邊都不在的時候。標準函式庫沒有這個動作，
/// 所以這裡用 libc 寫一段 `unsafe`（另一段在 `inbox/peer.rs`）。不重試：失敗由人再下一次指令。
pub fn swap(a: &Path, b: &Path) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt as _;
    let c = |p: &Path| {
        std::ffi::CString::new(p.as_os_str().as_bytes())
            .map_err(|_| format!("{} 的路徑裡有 NUL 字元", p.display()))
    };
    let (ca, cb) = (c(a)?, c(b)?);
    // SAFETY: 兩個都是這裡剛建、以 NUL 結尾的字串，呼叫期間都活著；`AT_FDCWD` 不是要關的 fd；
    // 核心只讀這兩個字串，不寫回任何指標。
    let got = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            ca.as_ptr(),
            libc::AT_FDCWD,
            cb.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    if got != 0 {
        let e = std::io::Error::last_os_error();
        return Err(format!("{} 與 {} 對調不了：{e}", a.display(), b.display()));
    }
    Ok(())
}

/// 第 `n` 版示意圖的位置：`<產出資料夾>/mockups/<n>/`。拼法的正本在網頁那邊（`files::mockup_dir`），放與給用同一支。
pub fn mockup_dir(out: &Path, n: i64) -> PathBuf {
    crate::web::data::files::mockup_dir(&out.to_string_lossy(), n)
}

/// 暫存處 `mockups/` 底下的圖放進第 `n` 版的位置：先清掉那裡殘留的（上次放到一半、還沒記帳就被砍），再一張張連進去。
pub fn place_mockup(staging: &Path, out: &Path, n: i64, images: &[Image]) -> Result<(), String> {
    let dir = mockup_dir(out, n);
    remove_tree(&dir)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("示意圖資料夾 {} 建不了：{e}", dir.display()))?;
    for image in images {
        let from = staging.join(MOCKUPS).join(&image.name);
        let to = dir.join(&image.name);
        std::fs::hard_link(&from, &to)
            .map_err(|e| format!("示意圖 {} 放不進 {}：{e}", image.name, dir.display()))?;
    }
    Ok(())
}
