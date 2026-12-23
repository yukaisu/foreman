//! 做一份資料檔的備份，放到另一顆硬碟（`foreman backup` 叫它，換新版之前由 `scripts/stage.sh promote` 下）。
//!
//! 照順序：看放備份的地方在不在 → 拿備份自己的鎖 → 複製到資料檔旁邊的 `<資料檔>.backup/`（唯讀、不掛資料檔的鎖，
//! 控制程式開著也能做）→ 查副本 → 搬到 `<放備份的資料夾>/.tmp-<碼>-<名字>/`、等磁碟、重讀比對 → 改成正式名
//! → 刪超過份數的。**有正式名字的就是好的**：做到一半（出錯、被砍、停電）只會留下 `.tmp-` 開頭的，下一次清掉。
//!
//! 刻意這樣，改之前先讀：
//! - 放備份的資料夾只建最後一層，上一層不在就回錯：那是硬碟沒接上，一路建下去會寫進沒掛載的空資料夾、
//!   其實跟資料檔在同一顆硬碟。
//! - 先複製到本機、再搬到另一顆：`VACUUM INTO` 期間會一直佔著原檔的讀取快照，直接寫到卡住的硬碟，
//!   寫入日誌搬不回主檔、一直變大。
//! - 原檔只經 `store/read.rs` 讀，不自己開（理由見那裡的 `mark`）；暫放那份不是正在用的資料檔，才用一般方式複製。
//!
//! 哪種錯再跑一次會不一樣（`Failed`）：參數或原檔錯 `BadInput`，重跑一樣；其他 `NotMade`，等一下再跑可能就好。
//! 這裡一律不重試，由下指令的人決定；重做只多寫一份暫存，不會重複做任何對外的事。
//!
//! 刻意不備份的：工作資料夾（大的有好幾 GB，只記有哪些）、對話內容（在 Claude 自己的資料夾）、登入資料。

use crate::cmd_run::{runs_dir, work_dir};
use crate::store::Millis;
use crate::store::read::{self, CopyError};
use crate::store::writer::{self, DbLock};
use crate::taipei;
use crate::workspace::Places;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// `backup.json` 的格式號。
pub const FORMAT: u32 = 1;

/// 下指令做的留最新幾份。20 份約 360 MB（一份約 18 MB，多半是程式），夠退回好幾次換版之前；
/// 放備份的硬碟吃緊、或一個月換版超過 20 次時改。
pub const KEEP_MANUAL: usize = 20;

/// 對話編號檔與歸屬記號一個最多多大。平常不到 1 KB；超過的不是控制程式寫的，跳過。
const NOTE_LIMIT: u64 = 1024 * 1024;

/// 暫放那份的三個檔名：清掉上次留下的只碰這三個。
const COPY_FILES: [&str; 3] = ["copy.db", "copy.db-wal", "copy.db-shm"];

const TMP: &str = ".tmp-";

/// 這份備份是怎麼來的，寫在資料夾名字最後一段。每天自動做的那種還沒有：加進來時 `keep` 也要決定留幾份。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Manual,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Manual => "manual",
        }
    }

    fn keep(self) -> usize {
        match self {
            Kind::Manual => KEEP_MANUAL,
        }
    }
}

pub struct Order<'a> {
    pub db: &'a Path,
    /// 放備份的資料夾。
    pub to: &'a Path,
    pub kind: Kind,
    pub now: Millis,
    /// 一起放進 `program/` 的檔（當時的執行檔與服務檔）。
    pub program: &'a [PathBuf],
}

/// `backup.json`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub format: u32,
    pub kind: String,
    pub at: Millis,
    /// 哪一份資料檔（真正的完整路徑）：只刪同一份資料檔的舊備份就是看它。
    pub db: String,
    /// 資料檔的結構是第幾版。
    pub schema: i64,
    pub jobs: i64,
    /// `foreman.db` 的 SHA-256。
    pub sha256: String,
    /// 當時有哪些工作資料夾（只記名字）：AI 那份與控制程式那份。
    pub work: Vec<String>,
    pub repos: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub dir: PathBuf,
    pub note: Note,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failed {
    /// 參數或原檔錯：重跑一樣。
    BadInput(String),
    /// 沒做成：等一下再跑可能就好。
    NotMade(String),
}

/// 寫每個檔之前、改成正式名之前叫一次，回錯就當那一步寫不進去。正式的什麼都不做；測試拿它演「寫到這裡沒空間了」。
pub type Before<'a> = &'a mut dyn FnMut(&Path) -> io::Result<()>;

/// 做一份。跳過了什麼、舊的刪不掉這種不影響結果的事，一句一句交給 `say`。
pub fn make(order: &Order, say: &mut dyn FnMut(&str)) -> Result<Made, Failed> {
    make_with(order, say, &mut |_| Ok(()))
}

pub fn make_with(order: &Order, say: &mut dyn FnMut(&str), before: Before) -> Result<Made, Failed> {
    let to = order.to;
    if !to.is_absolute() {
        return Err(Failed::BadInput(format!(
            "放備份的資料夾要給完整路徑：{}",
            to.display()
        )));
    }
    for file in order.program {
        if !file.is_file() || file.file_name().is_none() {
            return Err(Failed::BadInput(format!(
                "--keep 給的不是一個檔：{}",
                file.display()
            )));
        }
    }
    read::check_source(order.db).map_err(|e| {
        Failed::BadInput(format!(
            "{e}。路徑沒打錯的話，資料檔可能壞了或被刪了，看 README〈備份與還原〉"
        ))
    })?;
    let db = order
        .db
        .canonicalize()
        .map_err(|e| Failed::BadInput(format!("找不到 {}：{e}", order.db.display())))?;
    ready(to)?;

    // 鎖拿著到做完；鎖檔不刪（刪了別人可能正拿著，理由同 `Writer::open`）。
    let aside = writer::beside(&db, ".backup");
    let _lock = take_lock(&aside)?;
    clear_copy(&aside)?;
    let copy = aside.join("copy.db");
    let (schema, jobs) = copy_and_check(&db, &copy)?;

    let name = format!("{}-{}", taipei::stamp(order.now), order.kind.name());
    let dir = to.join(&name);
    if dir.symlink_metadata().is_ok() {
        return Err(Failed::NotMade(format!("{} 已經在了", dir.display())));
    }
    let mine = format!("{TMP}{}-", code(&db));
    clear_tmp(to, &mine).map_err(|e| broke("上次做到一半的清不掉", to, &e))?;
    let tmp = to.join(format!("{mine}{name}"));
    let note = Note {
        format: FORMAT,
        kind: order.kind.name().to_string(),
        at: order.now,
        db: db.to_string_lossy().into_owned(),
        schema,
        jobs,
        sha256: String::new(),
        work: dirs_in(&work_dir(&db)),
        repos: dirs_in(&Places::beside_work(&work_dir(&db)).repos),
    };
    let note = fill(&tmp, &copy, &db, note, order.program, say, before)?;
    before(&dir)
        .and_then(|()| std::fs::rename(&tmp, &dir))
        .and_then(|()| sync_dir(to))
        .map_err(|e| broke("改不成正式的名字", &dir, &e))?;

    // 到這裡這份已經好了：後面收拾的事沒做成只說一聲。
    if let Err(Failed::NotMade(why) | Failed::BadInput(why)) = clear_copy(&aside) {
        say(&why);
    }
    prune(to, &db, order.kind, say);
    Ok(Made { dir, note })
}

fn broke(what: &str, at: &Path, e: &io::Error) -> Failed {
    Failed::NotMade(format!("{what}（{}）：{e}", at.display()))
}

/// 放備份的資料夾：上一層要已經在（不在＝硬碟沒接上），它自己不在才建，只建這一層。
fn ready(to: &Path) -> Result<(), Failed> {
    let above = to.parent().filter(|p| p.is_dir()).ok_or_else(|| {
        Failed::NotMade(format!(
            "放備份的 {} 的上一層不在：那顆硬碟可能沒接上",
            to.display()
        ))
    })?;
    if to.is_dir() {
        return Ok(());
    }
    make_dir(to)
        .and_then(|()| sync_dir(above))
        .map_err(|e| broke("建不了放備份的資料夾", to, &e))
}

/// 建一層只有你進得去的資料夾。硬碟的格式設不了權限時回錯：備份裡有全部工作的內容，不放在別人讀得到的地方。
fn make_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(dir)?;
    if std::fs::metadata(dir)?.permissions().mode() & 0o077 != 0 {
        return Err(io::Error::other("這顆硬碟設不了「只有你讀得到」"));
    }
    Ok(())
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

fn take_lock(aside: &Path) -> Result<DbLock, Failed> {
    std::fs::create_dir_all(aside)
        .and_then(|()| std::fs::set_permissions(aside, std::fs::Permissions::from_mode(0o700)))
        .map_err(|e| broke("建不了暫放的資料夾", aside, &e))?;
    let path = aside.join("backup.lock");
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| broke("開不了鎖檔", &path, &e))?;
    match lock.try_lock() {
        Ok(()) => Ok(DbLock(lock)),
        Err(std::fs::TryLockError::WouldBlock) => Err(Failed::NotMade(format!(
            "另一個備份正在跑（拿著 {}）",
            path.display()
        ))),
        Err(std::fs::TryLockError::Error(e)) => Err(broke("拿不到鎖", &path, &e)),
    }
}

fn clear_copy(aside: &Path) -> Result<(), Failed> {
    for name in COPY_FILES {
        let path = aside.join(name);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                return Err(broke("暫放的副本刪不掉", &path, &e));
            }
            _ => {}
        }
    }
    Ok(())
}

/// 把資料檔複製成 `copy`，查過才回（結構版本, 件數）。件數要在複製前後各數一次的中間：
/// 工作從不刪列，控制程式剛好在中間開了幾件也對得上，少了就是沒複製齊。
fn copy_and_check(db: &Path, copy: &Path) -> Result<(i64, i64), Failed> {
    let count = || {
        read::count_jobs(db).map_err(|e| Failed::NotMade(format!("數不了資料檔有幾件工作：{e}")))
    };
    let first = count()?;
    let (schema, jobs) = match read::copy_to(db, copy) {
        Ok(v) => v,
        Err(CopyError::Source(e)) => return Err(Failed::BadInput(e.to_string())),
        Err(CopyError::Damaged(e)) => return Err(Failed::NotMade(damaged(&e.to_string()))),
        Err(CopyError::Copy(e)) => {
            return Err(Failed::NotMade(format!(
                "副本寫不出來（{}）：{e}",
                copy.display()
            )));
        }
    };
    let last = count()?;
    if jobs < first || jobs > last {
        return Err(Failed::NotMade(format!(
            "副本的工作件數對不上：副本 {jobs} 件，資料檔複製前 {first} 件、複製後 {last} 件"
        )));
    }
    match read::integrity(copy) {
        Ok(None) => Ok((schema, jobs)),
        Ok(Some(why)) => Err(Failed::NotMade(damaged(&why))),
        Err(e) => Err(Failed::NotMade(damaged(&e.to_string()))),
    }
}

fn damaged(why: &str) -> String {
    format!("副本檢查沒過：{why}。資料檔本身可能壞了，看 README〈備份與還原〉")
}

/// 資料檔完整路徑的 SHA-256 前 8 碼：兩份資料檔備份到同一個資料夾時，認得出哪個暫存是自己的。
fn code(db: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    hex(&Sha256::digest(db.as_os_str().as_bytes()))
        .chars()
        .take(8)
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 刪掉 `to` 底下自己（同一份資料檔）做到一半留下的。
fn clear_tmp(to: &Path, mine: &str) -> io::Result<()> {
    for entry in std::fs::read_dir(to)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(mine) {
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

/// 一個資料夾底下第一層的資料夾名字，照字排；資料夾不在是空的。只給人看，讀不到的跳過。
fn dirs_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// 在 `tmp` 寫好整份、等過磁碟、重讀比對；回填好 SHA-256 的 `backup.json` 內容。
fn fill(
    tmp: &Path,
    copy: &Path,
    db: &Path,
    mut note: Note,
    program: &[PathBuf],
    say: &mut dyn FnMut(&str),
    before: Before,
) -> Result<Note, Failed> {
    let mut write = |from: &mut dyn Read, path: &Path, mode: u32| -> Result<String, Failed> {
        before(path)
            .and_then(|()| write_file(from, path, mode))
            .map_err(|e| broke("寫不進放備份的資料夾", path, &e))
    };
    let dir = |path: &Path| make_dir(path).map_err(|e| broke("建不了資料夾", path, &e));
    let open = |path: &Path| File::open(path).map_err(|e| broke("讀不到", path, &e));
    let synced = |path: &Path| sync_dir(path).map_err(|e| broke("等不到磁碟寫完", path, &e));

    dir(tmp)?;
    let target = tmp.join("foreman.db");
    note.sha256 = write(&mut open(copy)?, &target, 0o600)?;
    let talks = tmp.join("talks");
    dir(&talks)?;
    for (from, suffix) in [(runs_dir(db), "-talks.json"), (work_dir(db), ".owner")] {
        for (name, bytes) in small_files(&from, suffix, say) {
            write(&mut bytes.as_slice(), &talks.join(name), 0o600)?;
        }
    }
    synced(&talks)?;
    if !program.is_empty() {
        let kept = tmp.join("program");
        dir(&kept)?;
        for file in program {
            let from = open(file)?;
            let run = (from.metadata()).is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
            let name = file.file_name().unwrap_or_default();
            write(
                &mut &from,
                &kept.join(name),
                if run { 0o700 } else { 0o600 },
            )?;
        }
        synced(&kept)?;
    }
    let text = serde_json::to_string_pretty(&note)
        .map_err(|e| Failed::NotMade(format!("backup.json 組不出來：{e}")))?;
    write(
        &mut format!("{text}\n").as_bytes(),
        &tmp.join("backup.json"),
        0o600,
    )?;
    synced(tmp)?;

    let back = pump(&mut open(&target)?, &mut io::sink());
    if back.map_err(|e| broke("讀不回", &target, &e))? != note.sha256 {
        return Err(Failed::NotMade(format!(
            "寫進去的跟讀回來的不一樣：{}",
            target.display()
        )));
    }
    Ok(note)
}

/// 寫一個新檔、等磁碟寫完，回內容的 SHA-256。
fn write_file(from: &mut dyn Read, path: &Path, mode: u32) -> io::Result<String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)?;
    let sha = pump(from, &mut file)?;
    file.sync_all()?;
    Ok(sha)
}

/// 從 `from` 抄到 `into`，回內容的 SHA-256。
fn pump(from: &mut dyn Read, into: &mut dyn Write) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(hex(&hash.finalize())),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let part = buf.get(..n).unwrap_or_default();
        hash.update(part);
        into.write_all(part)?;
    }
}

/// `dir` 最上層的 `j<數字><suffix>`，照名字排。工人隨時會改它們，但一律先寫暫存再改名，讀到的都是完整的一份。
/// 捷徑、管道、太大的跳過並說一聲：那不是控制程式寫的，跟著捷徑會把別處的檔抄進備份。
fn small_files(dir: &Path, suffix: &str, say: &mut dyn FnMut(&str)) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let number = (name.strip_prefix('j')).and_then(|n| n.strip_suffix(suffix));
        if !number.is_some_and(|n| digits(n, 1..=20)) {
            continue;
        }
        match small_file(&entry.path()) {
            Ok(bytes) => found.push((name, bytes)),
            // 列出來之後才被收走的：那件工作剛收尾，不用備份。
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => say(&format!("跳過 {}：{e}", entry.path().display())),
        }
    }
    found.sort();
    found
}

fn small_file(path: &Path) -> io::Result<Vec<u8>> {
    // 捷徑不跟；管道開下去會一直等，所以不等。開了之後再看是不是一般檔，中間被換掉也騙不過。
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("不是一般的檔"));
    }
    let mut bytes = Vec::new();
    file.take(NOTE_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > NOTE_LIMIT {
        return Err(io::Error::other("超過 1 MB"));
    }
    Ok(bytes)
}

fn digits(s: &str, len: std::ops::RangeInclusive<usize>) -> bool {
    len.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

/// 刪超過份數的：只看名字完全是 `<8 位數>-<6 位數>-<種類>`、真的資料夾、`backup.json` 讀得懂而且是同一份資料檔的。
/// 先改回 `.tmp-` 的名字再刪：刪到一半被砍時，留下的不會看起來像好的一份。
fn prune(to: &Path, db: &Path, kind: Kind, say: &mut dyn FnMut(&str)) {
    let entries = match std::fs::read_dir(to) {
        Ok(entries) => entries,
        Err(e) => return say(&format!("舊的備份列不出來，這次不刪：{e}")),
    };
    let mut ours: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| named(name, kind) && belongs(&to.join(name), db))
        .collect();
    ours.sort();
    let extra = ours.len().saturating_sub(kind.keep());
    for name in ours.iter().take(extra) {
        let old = to.join(name);
        let gone = to.join(format!("{TMP}{}-{name}", code(db)));
        if let Err(e) = std::fs::rename(&old, &gone).and_then(|()| std::fs::remove_dir_all(&gone)) {
            say(&format!("舊的備份 {} 刪不掉：{e}", old.display()));
        }
    }
}

fn named(name: &str, kind: Kind) -> bool {
    let mut parts = name.splitn(3, '-');
    parts.next().is_some_and(|d| digits(d, 8..=8))
        && parts.next().is_some_and(|t| digits(t, 6..=6))
        && parts.next() == Some(kind.name())
}

fn belongs(dir: &Path, db: &Path) -> bool {
    let Ok(bytes) = small_file(&dir.join("backup.json")) else {
        return false;
    };
    serde_json::from_slice::<Note>(&bytes)
        .is_ok_and(|n| n.format == FORMAT && n.db == db.to_string_lossy())
}
