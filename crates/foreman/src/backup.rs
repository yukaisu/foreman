//! 做一份資料檔的備份，放到另一顆硬碟。兩種：換新版之前由人下的（`foreman backup`，`scripts/stage.sh promote` 叫它）、
//! 控制程式每天自己做的（`backup_daily.rs`）。
//!
//! 照順序：看放備份的地方在不在 → 拿備份自己的鎖 → 複製到資料檔旁邊的暫放資料夾（`Kind::aside`，唯讀、不掛資料檔的鎖，
//! 控制程式開著也能做）→ 查副本 → 在 `<放備份的資料夾>/.tmp-<碼>-<名字>/` 試寫一個小檔 → 把還沒推的改動打包到暫放資料夾
//! （`backup_work.rs`）→ 全部搬過去、等磁碟、重讀比對 → 改成正式名 → 刪超過份數的。**有正式名字的就是好的**：做到一半（出錯、被砍、停電）只會留下 `.tmp-` 開頭的，下一次清掉。
//!
//! 刻意這樣，改之前先讀：
//! - 放備份的資料夾只建最後一層，上一層不在就回錯：那是硬碟沒接上，一路建下去會寫進沒掛載的空資料夾、
//!   其實跟資料檔在同一顆硬碟。
//! - 每一種各自一把鎖、各自的暫放：共用的話，每天那份卡在壞掉的硬碟時，換新版改放別的資料夾也會被擋。
//! - 先複製到本機、再搬到另一顆：`VACUUM INTO` 期間會一直佔著原檔的讀取快照，直接寫到卡住的硬碟，
//!   寫入日誌搬不回主檔、一直變大。
//! - 原檔只經 `store/read.rs` 讀，不自己開（理由見那裡的 `mark`）；暫放那份不是正在用的資料檔，才用一般方式複製。
//!
//! 哪種錯再跑一次會不一樣（`Failed`）：參數錯 `BadInput`、原檔不在或開不了 `Source`、原檔壞了 `Damaged`，重跑多半一樣；
//! 其他 `NotMade`，等一下再跑可能就好。這裡一律不重試，由叫它的人決定（每天那份 30 分鐘後再試）；重做只多寫一份暫存，不會重複做任何對外的事。
//!
//! `settings/`：你在這台電腦寫的設定（保護清單、大檢查的兩支腳本、服務檔），照設定資料夾底下原本的位置放，整份抄、不看內容。
//! 抄不到的只說一聲，備份照樣算做成：資料檔重要得多。是捷徑的檔跳過，免得把別處的檔抄進來；資料夾本身是捷徑的跟過去抄。
//!
//! 還沒推的改動留不到的不讓整份失敗：是哪件、為什麼寫進 `backup.json` 的 `left_out`，由叫它的人說。
//!
//! 刻意不備份的：工作資料夾裡被 git 忽略、又沒收進版控的檔與編譯結果（大的有好幾 GB）、對話內容（在 Claude 自己的資料夾）、登入資料。

use crate::backup_work::{self, LeftOut, Limits, OnGithub, Packed, file_names};
use crate::cmd_run::{runs_dir, work_dir};
use crate::read_file::read_regular;
use crate::store::aside;
use crate::store::read::{self, CopyError};
use crate::store::writer;
use crate::store::{JobId, Millis};
use crate::taipei;
use crate::workspace::{Places, remove_tree};
use foreman_core::snapshot::fingerprint;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// `backup.json` 的格式號。
pub const FORMAT: u32 = 1;

/// 下指令做的留最新幾份。20 份約 360 MB（一份約 18 MB，多半是程式；還沒推的改動平常只有幾 MB），夠退回好幾次換版之前；
/// 放備份的硬碟吃緊、或一個月換版超過 20 次時改。
pub const KEEP_MANUAL: usize = 20;

/// 每天自動做的留最新幾份：一個月。一份是資料檔（現在不到 1 MB）加還沒推的改動（平常幾 MB，最多 1 GB）；想退回一個月以前、或一份大到幾百 MB 時改。
pub const KEEP_DAILY: usize = 30;

/// 做多久還沒好就當成硬碟卡住了：下指令的那支不再等，每天那份亮提醒。平常幾秒（一份約 18 MB）；硬碟很忙時幾十秒。
/// 其中打包還沒推的改動最多 5 分鐘（`backup_work::Limits`）。
/// 什麼時候改：備份大到好的硬碟也要寫好幾分鐘時。
pub const WAIT: Duration = Duration::from_secs(600);

/// 對話編號檔、歸屬記號、設定檔一個最多多大。前兩種平常不到 1 KB、設定檔最大約 6 KB；超過的多半是放錯的東西，跳過。
const NOTE_LIMIT: u64 = 1024 * 1024;

/// `backup.json` 最多寫多大。`NOTE_LIMIT` 的一半：超過那個就讀不回來，刪舊的那段會不認得它。
const NOTE_FITS: usize = 512 * 1024;

/// 打包還沒推的改動用的資料夾，在暫放資料夾底下。
const PACKING: &str = "packing";

/// 打包之前先試寫多大：放備份的硬碟滿了時，每 30 分鐘重試不用每次都先打包好幾分鐘。
const TRY_BYTES: usize = 1024 * 1024;

const TMP: &str = ".tmp-";

/// 這份備份是怎麼來的，寫在資料夾名字最後一段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 有人下指令才做的。
    Manual,
    /// 控制程式每天自己做的。
    Daily,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Manual => "manual",
            Kind::Daily => "daily",
        }
    }

    fn keep(self) -> usize {
        match self {
            Kind::Manual => KEEP_MANUAL,
            Kind::Daily => KEEP_DAILY,
        }
    }

    /// 暫放與鎖在資料檔旁邊哪個資料夾。名字以資料檔開頭，AI 本來就改不到。
    fn aside(self) -> &'static str {
        match self {
            Kind::Manual => ".backup",
            Kind::Daily => ".backup-daily",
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
    /// 還沒推的改動最多留多大、花多久（正式的一律 `Limits::default()`，測試給小的）。
    pub limits: Limits,
    /// 設定資料夾（平常是 `~/.config`），從裡面抄 `settings/`；`None` 不抄。這裡不自己看環境：
    /// 直接叫這支的測試會抄到開發機真的設定。
    pub config: Option<&'a Path>,
}

/// 一件工作還沒推的改動：`unpushed/` 裡那兩個檔（`backup_work.rs`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub job: JobId,
    pub bundle_sha256: String,
    pub note_sha256: String,
    /// 打包檔多大。
    pub bytes: u64,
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
    // 下面這幾欄後來才加：舊的備份沒有，讀成空的；舊版程式讀到會略過。所以 `FORMAT` 不用動。
    /// 還沒推的改動留到了哪幾件。
    #[serde(default)]
    pub unpushed: Vec<Kept>,
    /// 哪幾件沒留到、為什麼。
    #[serde(default)]
    pub left_out: Vec<LeftOut>,
    /// 沒列在 `left_out` 的還有幾件。
    #[serde(default)]
    pub left_out_more: usize,
    /// 沒留，但全部已經在 GitHub 上的。
    #[serde(default)]
    pub on_github: Vec<OnGithub>,
    /// 連有哪些工作都列不出來時的原因：還沒推的改動全部沒留到。
    #[serde(default)]
    pub unlisted: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub dir: PathBuf,
    pub note: Note,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failed {
    /// 參數錯：重跑一樣。
    BadInput(String),
    /// 資料檔不在、開不了。
    Source(String),
    /// 資料檔讀得到，但內容壞了（SQLite 說的，或副本檢查沒過）。
    Damaged(String),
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
    read::check_source(order.db).map_err(|e| Failed::Source(e.to_string()))?;
    let db = order
        .db
        .canonicalize()
        .map_err(|e| Failed::Source(format!("找不到 {}：{e}", order.db.display())))?;
    ready(to)?;

    // 鎖拿著到做完。
    let dir_aside = writer::beside(&db, order.kind.aside());
    let _lock = aside::lock(&dir_aside, "backup.lock", "備份").map_err(Failed::NotMade)?;
    aside::clear(&dir_aside).map_err(Failed::NotMade)?;
    let copy = dir_aside.join(aside::COPY);
    let (schema, jobs) = copy_and_check(&db, &copy)?;

    let name = format!("{}-{}", taipei::stamp(order.now), order.kind.name());
    let dir = to.join(&name);
    if dir.symlink_metadata().is_ok() {
        return Err(Failed::NotMade(format!("{} 已經在了", dir.display())));
    }
    let mine = format!("{TMP}{}-", code(&db));
    clear_tmp(to, &mine, order.kind).map_err(|e| broke("上次做到一半的清不掉", to, &e))?;
    let tmp = to.join(format!("{mine}{name}"));
    try_place(&tmp)?;
    // 資料檔先、程式碼後（理由見 backup_work.rs 檔頭）。留不到的只記下來，不讓整份失敗。
    let packing = dir_aside.join(PACKING);
    let packed = backup_work::pack(&copy, &db, &packing, order.limits, say);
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
        unpushed: Vec::new(),
        left_out: packed.left_out.clone(),
        left_out_more: packed.left_out_more,
        on_github: packed.on_github.clone(),
        unlisted: packed.unlisted.clone(),
    };
    let local = Local {
        copy: &copy,
        packed: &packed,
    };
    let filled = fill(&tmp, &local, &db, note, order, say, before);
    // 沒搬成也清：最多 1 GB，不留在資料檔那顆硬碟。
    if let Err(why) = remove_tree(&packing) {
        say(&format!("暫放的還沒推的改動{why}"));
    }
    let note = filled?;
    before(&dir)
        .and_then(|()| std::fs::rename(&tmp, &dir))
        .and_then(|()| sync_dir(to))
        .map_err(|e| broke("改不成正式的名字", &dir, &e))?;

    // 到這裡這份已經好了：後面收拾的事沒做成只說一聲。
    if let Err(why) = aside::clear(&dir_aside) {
        say(&format!("暫放的副本{why}"));
    }
    prune(to, &db, order.kind, &name, say);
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

/// 把資料檔複製成 `copy`，查過才回（結構版本, 件數）。件數要在複製前後各數一次的中間：
/// 工作從不刪列，控制程式剛好在中間開了幾件也對得上，少了就是沒複製齊。
fn copy_and_check(db: &Path, copy: &Path) -> Result<(i64, i64), Failed> {
    let sorted = |e: CopyError, what: &str| match e {
        CopyError::Source(e) => Failed::Source(e.to_string()),
        CopyError::Damaged(e) => Failed::Damaged(e.to_string()),
        CopyError::Copy(e) => Failed::NotMade(format!("{what}：{e}")),
    };
    let count = || read::count_jobs(db).map_err(|e| sorted(e, "數不了有幾件工作"));
    let first = count()?;
    let (schema, jobs) = read::copy_to(db, copy)
        .map_err(|e| sorted(e, &format!("副本寫不出來（{}）", copy.display())))?;
    let last = count()?;
    if jobs < first || jobs > last {
        return Err(Failed::NotMade(format!(
            "副本的工作件數對不上：副本 {jobs} 件，資料檔複製前 {first} 件、複製後 {last} 件"
        )));
    }
    match read::integrity(copy) {
        Ok(None) => Ok((schema, jobs)),
        Ok(Some(why)) => Err(Failed::Damaged(format!("副本檢查沒過：{why}"))),
        Err(e) => Err(sorted(e, &format!("副本檢查不了（{}）", copy.display()))),
    }
}

/// 資料檔完整路徑的 SHA-256 前 8 碼：兩份資料檔備份到同一個資料夾時，認得出哪個暫存是自己的。
fn code(db: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    fingerprint(db.as_os_str().as_bytes())
        .chars()
        .take(8)
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 刪掉 `to` 底下自己（同一份資料檔、同一種）做到一半留下的。另一種的不碰：它可能正在做。
fn clear_tmp(to: &Path, mine: &str, kind: Kind) -> io::Result<()> {
    let end = format!("-{}", kind.name());
    for entry in std::fs::read_dir(to)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(mine) && name.ends_with(&end) {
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

/// 建這一次的暫存資料夾，試寫一個小檔再刪掉。
fn try_place(tmp: &Path) -> Result<(), Failed> {
    make_dir(tmp).map_err(|e| broke("建不了資料夾", tmp, &e))?;
    let small = tmp.join("try");
    write_file(&mut vec![0; TRY_BYTES].as_slice(), &small, 0o600)
        .and_then(|_| std::fs::remove_file(&small))
        .map_err(|e| broke("寫不進放備份的資料夾", &small, &e))
}

/// 暫放在本機、要搬過去的。
struct Local<'a> {
    copy: &'a Path,
    packed: &'a Packed,
}

/// 在 `tmp`（已經建好、空的）寫好整份、等過磁碟、重讀比對；回填好 SHA-256 的 `backup.json` 內容。
fn fill(
    tmp: &Path,
    local: &Local,
    db: &Path,
    mut note: Note,
    order: &Order,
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

    // 寫過去之後要重讀比對的：（哪個檔, 寫的時候的指紋）。
    let mut check = Vec::new();
    let target = tmp.join("foreman.db");
    note.sha256 = write(&mut open(local.copy)?, &target, 0o600)?;
    check.push((target, note.sha256.clone()));
    let talks = tmp.join("talks");
    dir(&talks)?;
    for (from, suffix) in [(runs_dir(db), "-talks.json"), (work_dir(db), ".owner")] {
        let numbered = |name: &str| {
            let number = (name.strip_prefix('j')).and_then(|n| n.strip_suffix(suffix));
            number.is_some_and(|n| digits(n, 1..=20))
        };
        for (name, bytes, _) in small_files(&from, &numbered, say) {
            write(&mut bytes.as_slice(), &talks.join(name), 0o600)?;
        }
    }
    synced(&talks)?;
    // 只有你讀得到；原本能執行的照樣能執行。
    let private = |mode: u32| if mode & 0o111 != 0 { 0o700 } else { 0o600 };
    let mut made: Vec<PathBuf> = Vec::new();
    for (name, bytes, mode) in order.config.map_or_else(Vec::new, |c| settings(c, say)) {
        let target = tmp.join("settings").join(name);
        let above: Vec<&Path> = (target.ancestors().skip(1))
            .take_while(|up| *up != tmp)
            .collect();
        for up in above.into_iter().rev() {
            if !made.iter().any(|m| m == up) {
                dir(up)?;
                made.push(up.to_path_buf());
            }
        }
        write(&mut bytes.as_slice(), &target, private(mode))?;
    }
    for path in made.iter().rev() {
        synced(path)?;
    }
    if !order.program.is_empty() {
        let kept = tmp.join("program");
        dir(&kept)?;
        for file in order.program {
            let from = open(file)?;
            let mode = from.metadata().map_or(0, |m| m.permissions().mode());
            let name = file.file_name().unwrap_or_default();
            write(&mut &from, &kept.join(name), private(mode))?;
        }
        synced(&kept)?;
    }
    if !local.packed.jobs.is_empty() {
        let unpushed = tmp.join("unpushed");
        dir(&unpushed)?;
        for job in &local.packed.jobs {
            let mut one = |name: &str| {
                let from = open(&local.packed.dir.join(name))?;
                let bytes = from.metadata().map_or(0, |m| m.len());
                let target = unpushed.join(name);
                let sha = write(&mut &from, &target, 0o600)?;
                check.push((target, sha.clone()));
                Ok((sha, bytes))
            };
            let [bundle, about] = file_names(*job);
            let ((bundle_sha256, bytes), (note_sha256, _)) = (one(&bundle)?, one(&about)?);
            note.unpushed.push(Kept {
                job: *job,
                bundle_sha256,
                note_sha256,
                bytes,
            });
        }
        synced(&unpushed)?;
    }
    let text = note_text(&mut note)?;
    write(
        &mut format!("{text}\n").as_bytes(),
        &tmp.join("backup.json"),
        0o600,
    )?;
    synced(tmp)?;

    for (target, sha) in check {
        let back = pump(&mut open(&target)?, &mut io::sink());
        if back.map_err(|e| broke("讀不回", &target, &e))? != sha {
            return Err(Failed::NotMade(format!(
                "寫進去的跟讀回來的不一樣：{}",
                target.display()
            )));
        }
    }
    Ok(note)
}

/// `backup.json` 的內容。太大時先拿掉沒留到的原文、再拿掉檔名：讀不回來的話，刪舊備份時會不認得這一份。
pub fn note_text(note: &mut Note) -> Result<String, Failed> {
    let text = |note: &Note| {
        serde_json::to_string_pretty(note)
            .map_err(|e| Failed::NotMade(format!("backup.json 組不出來：{e}")))
    };
    let mut out = text(note)?;
    for cut in [(|l| l.detail.clear()) as fn(&mut LeftOut), |l| {
        l.files.clear()
    }] {
        if out.len() > NOTE_FITS {
            note.left_out.iter_mut().for_each(cut);
            out = text(note)?;
        }
    }
    Ok(out)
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
pub(crate) fn pump(from: &mut dyn Read, into: &mut dyn Write) -> io::Result<String> {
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

/// 設定資料夾裡要抄的：（相對於它的路徑, 內容, 權限）。`foreman/` 最上層的每一個；`systemd/user/` 裡 `foreman` 這個服務
/// 與大檢查的（`foreman.`、`foreman-` 開頭），連同 `foreman.service.d/` 這種補充設定。測試環境的叫 `stage-foreman`，不收。
fn settings(config: &Path, say: &mut dyn FnMut(&str)) -> Vec<(PathBuf, Vec<u8>, u32)> {
    const UNITS: &str = "systemd/user";
    let ours = |name: &str| name.starts_with("foreman.") || name.starts_with("foreman-");
    let mut more: Vec<String> = (std::fs::read_dir(config.join(UNITS)).into_iter())
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| ours(name) && name.ends_with(".d"))
        .collect();
    more.sort();
    let mut found = Vec::new();
    let mut take = |sub: &str, wanted: &dyn Fn(&str) -> bool| {
        for (name, bytes, mode) in small_files(&config.join(sub), wanted, say) {
            found.push((Path::new(sub).join(name), bytes, mode));
        }
    };
    take("foreman", &|_| true);
    take(UNITS, &|name| ours(name) && !name.ends_with(".d"));
    for dir in more {
        take(&format!("{UNITS}/{dir}"), &|_| true);
    }
    found
}

/// `dir` 最上層名字合 `wanted` 的檔（名字, 內容, 權限），照名字排；`dir` 不在是空的，列不出來說一聲。
/// 工人隨時會改對話編號那些，但一律先寫暫存再改名，讀到的都是完整的一份。
/// 捷徑、管道、資料夾、太大的跳過並說一聲：跟著捷徑會把別處的檔抄進備份。
fn small_files(
    dir: &Path,
    wanted: &dyn Fn(&str) -> bool,
    say: &mut dyn FnMut(&str),
) -> Vec<(OsString, Vec<u8>, u32)> {
    let mut found = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                say(&format!("跳過 {}：列不出來：{e}", dir.display()));
            }
            return found;
        }
    };
    for entry in entries.flatten() {
        // 名字照原樣留著：不是 UTF-8 的換成文字後可能撞名，整份備份就做不成。
        let name = entry.file_name();
        if !wanted(&name.to_string_lossy()) {
            continue;
        }
        match read_regular(&entry.path(), NOTE_LIMIT) {
            Ok((bytes, mode)) => found.push((name, bytes, mode)),
            // 列出來之後才被收走的：那件工作剛收尾，不用備份。
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => say(&format!("跳過 {}：{e}", entry.path().display())),
        }
    }
    found.sort();
    found
}

fn digits(s: &str, len: std::ops::RangeInclusive<usize>) -> bool {
    len.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

/// 刪超過份數的：只看名字完全是 `<8 位數>-<6 位數>-<種類>`、真的資料夾、`backup.json` 讀得懂而且是同一份資料檔的。
/// 剛做好的那份 `fresh` 一定留著：系統時間倒退過的話它排在最舊，照名字刪會把它刪掉、卻說備份好了。
/// 先改回 `.tmp-` 的名字再刪：刪到一半被砍時，留下的不會看起來像好的一份。
fn prune(to: &Path, db: &Path, kind: Kind, fresh: &str, say: &mut dyn FnMut(&str)) {
    let entries = match std::fs::read_dir(to) {
        Ok(entries) => entries,
        Err(e) => return say(&format!("舊的備份列不出來，這次不刪：{e}")),
    };
    let mut ours: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| name != fresh && named(name, kind) && belongs(&to.join(name), db))
        .collect();
    ours.sort();
    let extra = (ours.len() + 1).saturating_sub(kind.keep());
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
    note_of(dir, db).is_some()
}

/// 這份備份的 `backup.json`；讀不懂、或是別份資料檔的回 `None`。
fn note_of(dir: &Path, db: &Path) -> Option<Note> {
    let note = read_note(dir).ok()?;
    (note.db == db.to_string_lossy()).then_some(note)
}

/// 這份備份的 `backup.json`，不管是哪份資料檔的；不是備份、格式不認得回原因。
pub(crate) fn read_note(dir: &Path) -> Result<Note, String> {
    let (bytes, _) = read_regular(&dir.join("backup.json"), NOTE_LIMIT)
        .map_err(|e| format!("{} 不是一份備份（backup.json 讀不到：{e}）", dir.display()))?;
    // 先只看格式號：新格式的欄位這一版多半讀不懂。
    let raw: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|e| format!("{} 的 backup.json 讀不懂：{e}", dir.display()))?;
    if raw["format"] != FORMAT {
        return Err(format!(
            "{} 的備份格式這一版的 foreman 不認得，換成做這份備份時那一版以後的再跑",
            dir.display()
        ));
    }
    serde_json::from_value(raw).map_err(|e| format!("{} 的 backup.json 讀不懂：{e}", dir.display()))
}

/// `to` 裡同一份資料檔（`db` 是真正的完整路徑）最新的一份是幾點做的；`kind` 給了就只看那一種。
/// 列不到（硬碟不在、還沒做過）是 `None`。
pub fn newest(to: &Path, db: &Path, kind: Option<Kind>) -> Option<Millis> {
    newest_note(to, db, kind).map(|note| note.at)
}

/// 同 `newest`，回那一份的 `backup.json`。
pub fn newest_note(to: &Path, db: &Path, kind: Option<Kind>) -> Option<Note> {
    let mut names: Vec<String> = std::fs::read_dir(to)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| match kind {
            Some(kind) => named(name, kind),
            None => named(name, Kind::Manual) || named(name, Kind::Daily),
        })
        .collect();
    names.sort();
    (names.iter().rev()).find_map(|name| note_of(&to.join(name), db))
}

/// 出錯的原因裡，把這一次的資料夾名字拿掉：名字裡有時間，不拿掉的話同一個原因每次寫出來都不一樣。
pub fn without_name(why: &str, db: &Path, kind: Kind, now: Millis) -> String {
    let name = format!("{}-{}", taipei::stamp(now), kind.name());
    why.replace(&format!("/{TMP}{}-{name}", code(db)), "")
        .replace(&format!("/{name}"), "")
}
