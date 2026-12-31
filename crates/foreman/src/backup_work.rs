//! 備份時把每件工作「主分支上沒有的提交」與「AI 改了還沒存成提交的」留下來（`backup.rs` 叫，放進備份的 `unpushed/`）。
//! 一件兩個檔：`j<工作>.bundle` 是 git 的打包檔，`j<工作>.json`（`JobNote`）記切在哪、每個記號指到哪。
//!
//! 怎麼打包一件（`once`），照順序：
//! 1. 開一個替身 repo（`packing/j<工作>/`），用 `objects/info/alternates` 借控制程式那份的內容。之後要寫的（存 AI 現在的樣子、包提交）
//!    都寫在替身裡：工人可能同時在用控制程式那份，這裡對它與 AI 那份都只讀。
//! 2. 讀控制程式那份的全部記號（專案的測試正在跑時，連同跑之前的紀錄與它指到的）、AI 那份的樣子；存 AI 現在的內容與換新前改名留著的舊份（`j<工作>.kept-*`）。
//! 3. 記號放進替身。指到內容（tree）的先包成接在 HEAD 後面的提交：直接打包會把整個專案包進去，包過的只有差的那一段。
//! 4. 先算大小再打包（`--not <主分支那顆>`）。太大才算出來就不必先寫好幾 GB。
//! 5. **再讀一次第 2 步那些，不一樣就整件重來**：控制程式剛好在併主分支、換新 AI 那份。拿掉的話，會留下舊分支配上
//!    含主分支新內容的 AI 資料夾，放回後別人的改動看起來像 AI 改的。只比記號不夠：有的動作先換檔才寫記號，
//!    所以另外比換檔用的清單（`.git/foreman-ai-index`）、AI 那份資料夾的編號、舊份名單。
//!
//! 資料檔先抄、程式碼後打包：放回去時程式碼只會比資料檔新，跟「做完還沒記就被砍」一樣，每個動作本來就能重做。
//!
//! 哪些再試（一件最多 `TRIES` 次、隔 `PAUSE`）：備份時在變、讀不了（AI 正在改檔，讀到一半檔不見）。
//! 不再試：太大、git 太久沒回、硬碟寫不進去、AI 那份是捷徑——馬上再試也一樣，還會吃掉別件的時間。重做只多寫替身，沒有對外的事。
//! AI 那部分不成時只留已經存成提交的；整件不成只漏那一件。這支不回錯，漏了什麼寫在 `Packed` 裡。
//!
//! 怎麼放回去（要連得上 GitHub；`foreman backup put-back`，做的是 `backup_put_back.rs`，`tests/backup_work.rs` 的 `rebuild` 另照這個拼一次）：
//! 1. `git init` 一個空的 repo，從遠端抓主分支到 `refs/remotes/origin/<main>`。
//! 2. `git fetch <那件>.bundle 'refs/*:refs/unpacked/*'`。印 `lacks these prerequisite commits`＝遠端已經沒有當時主分支那一顆
//!    （歷史被整個換掉），那件放不回去。
//! 3. 照 `refs` 一個一個寫回原本的名字：`wrapped` 是 `false` 的寫 `id`；是 `true` 的，`id` 是內容，也直接寫 `id`（包它的那顆提交不用）。
//! 4. HEAD 照 `branch`（沒有就直接切在 `head` 那顆），檔換成 `head` 的內容；`user_name`、`user_email`、`exclude`、`rerun` 寫回原位；
//!    `checking` 寫成那份旁邊的 `j<工作>.checking`（`rerun_mark::note_of`）：備份時專案的測試正在跑，工作接著走時會照它還原。
//! 5. AI 那份：從第 4 步那份複製，再把 `ai`、`kept` 的 `tree` 內容倒進各自的資料夾。
//!
//! 對控制程式那份只讀，但 git 存到一樣的內容時，會把那邊同一個物件檔的修改時間更新成現在；內容不變，沒有人看那個時間。
//!
//! 刻意不處理：
//! - AI 跟使用者互相放檔的兩個資料夾（`foreman-to-user/`、`foreman-from-user/`）、AI 自己 `git stash` 起來的：取回也不收。
//! - 以前每次進格時的內容太大：不帶，只在指令那邊說。工作接著做時會再記新的。
//! - 檔被讀到「AI 寫到一半」的樣子：跟平常取回同一種情形，下一份備份就是新的。
//! - 換檔換到一半被砍的 AI 那份（旁邊的鎖放了超過 `STALE_LOCK`）：內容本來就是半份，工作接著做時會重做那一步，照留。
//! - 還原時另存過提交、還沒告訴使用者的那句（`j<工作>.checking-kept`）：不帶；另存的分支有帶。
//! - 測試把 `ai-tree` 移到舊內容、又把 `ai-head` 移到別顆提交：看起來跟「又取回過一輪」一樣，分不出來，照現在的記號。
//!   那時被忽略、又進了版控的檔可能漏掉。
//! - 用 SHA-256 格式的 repo：替身借不到它的內容，算沒留到。
//! - 分支推上去過、後來在 GitHub 被人刪掉：本機看不出來，太大時會說「已經在 GitHub 上」。多半是合併後刪的，內容在主分支上。
//! - 資料檔與程式碼最多差 `Limits::all_time`，中間可能走了好幾格。

use crate::cmd_run::work_dir;
use crate::engine::program::workspace::{rerun_mark, tidy::kept_copies};
use crate::read_file::read_regular;
use crate::store::JobId;
use crate::store::read::{JobBranch, branches_of};
use crate::workspace::git::{self, Git};
use crate::workspace::{
    MAX_FILE_BYTES, Places, REF_AI_HEAD, REF_AI_TREE, REF_PAUSED_WORK, SnapError, Stuck, git_dir,
    main_ref, own_dir, remove_tree, snapshot_up_to,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// `j<工作>.json` 的格式號。放回去的那一方不認得就要停下。
pub const FORMAT: u32 = 1;

/// 一件最多試幾次、中間隔多久。平常換一次檔、記幾個記號不到 1 秒，等 1 秒再試多半就過；3 次還不行就是它正忙，明天再留。
/// 什麼時候改：正式版常出現「備份時一直在變」就放寬。
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(1);

/// 換檔用的清單旁邊的鎖放了多久才當成上次被砍留下的。正常換完幾秒；git 換檔期間鎖的時間不變，只能看放了多久。
/// 什麼時候改：真的有專案換一次檔要好幾分鐘時放長。
const STALE_LOCK: Duration = Duration::from_secs(600);

/// 以前每次進格時 AI 那份的內容（`workspace::entry_ref`）。控制程式不刪它們，AI 後來刪掉的大檔還會在裡面。
const ENTRY: &str = "refs/foreman/entry/";

const MIB: u64 = 1024 * 1024;
/// 抄進 `j<工作>.json` 的小檔最多多大（`info/exclude`、重跑記號）；平常不到 1 KB。
const SMALL: u64 = MIB;
/// `backup.json` 裡沒留到的最多記幾筆，其餘只記幾件（它太大會讀不回來，見 `backup.rs` 的 `NOTE_LIMIT`）。
const MOST_LEFT: usize = 200;
/// 一筆最多列幾個檔名、一個檔名與 git 原文各最多幾個字。
pub(crate) const MOST_FILES: usize = 5;
pub(crate) const LONG: usize = 200;

/// 留多大、花多久。正式的一律 `default()`。
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub job_max: u64,
    pub all_max: u64,
    pub job_time: Duration,
    pub all_time: Duration,
}

impl Default for Limits {
    /// 平常一件幾 KB 到幾 MB：200 MB 多半是沒忽略的產物，不值得一天留一份。全部 1 GB、最多留 50 份，最壞 50 GB。
    /// 時間：全部 5 分鐘，低於 `backup::WAIT` 的 10 分鐘，剩的留給抄到慢硬碟。
    /// 什麼時候改：正常的工作常被說太大，或正式版的備份常花超過 3 分鐘。
    fn default() -> Limits {
        Limits {
            job_max: 200 * MIB,
            all_max: 1024 * MIB,
            job_time: Duration::from_secs(120),
            all_time: Duration::from_secs(300),
        }
    }
}

/// 為什麼沒留到。給人看的句子由它組（`LeftOut::say`），不用 git 的原文：同一個原因每天要一字不差。
/// 加新的一種：README〈沒留到時〉也要加。舊版程式讀到不認得的當成 `Other`，整份 `backup.json` 才讀得懂。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// 還沒存成提交的（或舊份）合起來太大。
    PendingTooBig,
    /// 自己不大，跟已經放進去的合起來才太大。`bytes` 是合起來多大。
    TogetherTooBig,
    /// 只算已經存成提交的也太大。
    BranchTooBig,
    /// 單一個檔超過 `MAX_FILE_BYTES`。
    FileTooBig,
    /// 整份滿了，或時間用完，沒輪到。
    NoTurn,
    GitStuck,
    Changing,
    Unreadable,
    /// 暫放的那顆硬碟（資料檔那顆）寫不進去。
    NoSpace,
    NoProject,
    #[serde(other)]
    Other,
}

/// 漏了多少。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Only {
    /// 只留到已經存成提交的。
    Commits,
    /// 只少換新前改名留著的舊份。
    NoOld,
    /// 只少以前每次進格時的內容（`refs/foreman/entry/*`）。
    NoEntries,
    /// 只少幾個檔。
    FewFiles,
    /// 整件都沒留到。
    #[serde(other)]
    Nothing,
}

/// 一件工作沒留到的一種原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub job: JobId,
    pub kind: Kind,
    pub only: Only,
    /// 太大的那些加起來多大。
    pub bytes: u64,
    /// 少掉的檔名，最多 `MOST_FILES` 個；全部幾個在 `files_all`。
    pub files: Vec<String>,
    pub files_all: usize,
    /// 原文的最後一行：只給查原因用，不進首頁（字會變）。
    pub detail: String,
}

/// 沒放進備份，但全部已經在 GitHub 的這條分支上。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnGithub {
    pub job: JobId,
    pub branch: String,
}

/// 一個記號。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefAt {
    pub name: String,
    pub id: String,
    /// 指到的是內容（tree），打包檔裡放的是包著它的提交。
    pub wrapped: bool,
}

/// 一份資料夾的內容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeAt {
    /// 資料夾的名字（`j12`、`j12.kept-…`）。
    pub name: String,
    pub tree: String,
}

/// `j<工作>.json`（怎麼用見檔頭〈怎麼放回去〉）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobNote {
    pub format: u32,
    pub job: JobId,
    /// 切在哪條分支（完整的名字）；沒切在分支上是 `None`。
    pub branch: Option<String>,
    pub head: String,
    /// 主分支叫什麼、備份時本機看到的是哪一顆（打包檔從它之後開始；`None` 是沒有這個記號，打包檔裡是全部）。
    pub main: String,
    pub main_at: Option<String>,
    pub refs: Vec<RefAt>,
    /// 當時遠端各分支在哪。只記著，內容不一定在打包檔裡。
    pub remotes: Vec<RefAt>,
    /// AI 那份現在的內容；沒留到是 `None`。
    pub ai: Option<TreeAt>,
    pub kept: Vec<TreeAt>,
    pub user_name: Option<String>,
    pub user_email: Option<String>,
    pub exclude: Option<String>,
    /// 舊版 foreman 重跑檢查途中留的記號（`rerun_mark::RERUN_FILE`）。
    pub rerun: Option<String>,
    /// 備份時專案的測試正在跑（或跑到一半被停掉）：跑之前的紀錄原文（`rerun_mark::note_of`）。
    pub checking: Option<String>,
    /// AI 那份與舊份裡帶不走的（太大的檔、另開的 repo、特殊檔）。
    pub not_taken: Vec<String>,
}

/// 打包完的。檔在 `dir` 裡，`backup.rs` 抄走之後刪掉整個 `dir`。
#[derive(Debug, Default)]
pub struct Packed {
    pub dir: PathBuf,
    /// 留到的（檔名 `file_names`），編號小的在前。
    pub jobs: Vec<JobId>,
    pub left_out: Vec<LeftOut>,
    /// 超過 `MOST_LEFT`、沒列在 `left_out` 的還有幾件。
    pub left_out_more: usize,
    pub on_github: Vec<OnGithub>,
    /// 連有哪些工作都列不出來時的原因：這次全部沒留到。
    pub unlisted: Option<String>,
}

/// 一件的打包檔與說明檔叫什麼。
pub fn file_names(job: JobId) -> [String; 2] {
    [format!("j{job}.bundle"), format!("j{job}.json")]
}

/// 打包好、還沒再讀一次比對之前叫一次。正式的什麼都不做；測試拿它演「備份途中控制程式動了」。
pub type Between<'a> = &'a mut dyn FnMut(JobId);

/// 把 `db` 每件還沒收尾的工作打包進 `into`（先清空）。`copy` 是資料檔的副本：哪件的主分支叫什麼從它讀。
pub fn pack(
    copy: &Path,
    db: &Path,
    into: &Path,
    limits: Limits,
    say: &mut dyn FnMut(&str),
) -> Packed {
    pack_with(copy, db, into, limits, say, &mut |_| {})
}

pub fn pack_with(
    copy: &Path,
    db: &Path,
    into: &Path,
    limits: Limits,
    say: &mut dyn FnMut(&str),
    between: Between,
) -> Packed {
    let until = Instant::now() + limits.all_time;
    let places = Places::beside_work(&work_dir(db));
    let mut packed = Packed {
        dir: into.to_path_buf(),
        ..Packed::default()
    };
    let jobs = match jobs_in(&places.repos) {
        Ok(jobs) => jobs,
        Err(e) => {
            let why = format!("{}：{e}", places.repos.display());
            say(&format!(
                "列不出有哪些工作的程式碼，還沒推的改動這次都沒留到（{why}）"
            ));
            packed.unlisted = Some(short(&why, LONG));
            return packed;
        }
    };
    if jobs.is_empty() {
        return packed;
    }
    let ready = remove_tree(into)
        .and_then(|()| std::fs::create_dir(into).map_err(|e| format!("{}：{e}", into.display())));
    let branches = branches_of(copy).map_err(|e| e.to_string());
    let (mut used, mut full) = (0, false);
    for id in jobs {
        let missed = |miss: Miss| Got::Missed(miss.left(id, Only::Nothing));
        let found = match (&ready, &branches) {
            (Err(why), _) => Err(Miss::new(Kind::NoSpace, why)),
            (_, Err(why)) => Err(Miss::new(Kind::Unreadable, why)),
            // 抄完資料檔才新開的：放回去時資料檔裡沒有這件。
            (_, Ok(all)) => match all.get(&id) {
                None => continue,
                Some(JobBranch { main: None, .. }) => Err(Miss::new(Kind::NoProject, "")),
                Some(JobBranch {
                    main: Some(main),
                    remote,
                }) => Ok((main, *remote)),
            },
        };
        let got = match found {
            Err(miss) => missed(miss),
            Ok(_) if Instant::now() >= until => missed(Miss::new(Kind::NoTurn, "")),
            Ok((main, remote)) => {
                let job = One {
                    id,
                    control: places.control(id),
                    ai: places.ai(id),
                    main,
                    remote,
                    stand: into.join(format!("j{id}")),
                    files: file_names(id).map(|name| into.join(name)),
                };
                let mut got = job.pack(limits, full, until, between);
                if let Got::Kept(bytes, _) = got
                    && used + bytes > limits.all_max
                {
                    job.discard();
                    full = true;
                    got = job.pack(limits, full, until, between);
                }
                let _ = remove_tree(&job.stand);
                got
            }
        };
        match got {
            Got::Kept(bytes, left) => {
                used += bytes;
                packed.jobs.push(id);
                packed.left_out.extend(left);
            }
            Got::OnGithub(branch) => packed.on_github.push(OnGithub { job: id, branch }),
            Got::Missed(left) => packed.left_out.push(left),
            Got::Gone => {}
        }
    }
    // 記下之後才剛好收尾的：東西已經推上去或本來就不要了。
    (packed.left_out).retain(|l| !gone(&places.control(l.job)));
    let over = packed
        .left_out
        .split_off(packed.left_out.len().min(MOST_LEFT));
    packed.left_out_more = jobs_of(&over).len();
    packed
}

/// 哪些件還有控制程式那份：名字完全是 `j<數字>` 的資料夾（或捷徑，打包時會說讀不了）。收尾會刪掉它，所以在＝還沒收尾。
fn jobs_in(repos: &Path) -> io::Result<BTreeSet<JobId>> {
    let entries = match std::fs::read_dir(repos) {
        // 真的沒有才算沒有工作：是捷徑、指到的硬碟沒掛上時也會說不在。
        Err(e) if e.kind() == io::ErrorKind::NotFound && !repos.is_symlink() => {
            return Ok(BTreeSet::new());
        }
        entries => entries?,
    };
    let mut jobs = BTreeSet::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(id) = name.strip_prefix('j').and_then(|n| n.parse().ok())
            && name == format!("j{id}")
            && !entry.file_type()?.is_file()
        {
            jobs.insert(id);
        }
    }
    Ok(jobs)
}

fn jobs_of(left: &[LeftOut]) -> BTreeSet<JobId> {
    left.iter().map(|l| l.job).collect()
}

/// 一件的結果。
enum Got {
    /// 打包檔多大、少了什麼。
    Kept(u64, Vec<LeftOut>),
    OnGithub(String),
    Missed(LeftOut),
    /// 剛好收尾了，不用留也不用說。
    Gone,
}

/// 沒做成的原因。
#[derive(Debug)]
struct Miss {
    kind: Kind,
    bytes: u64,
    detail: String,
}

impl Miss {
    fn new(kind: Kind, detail: &str) -> Miss {
        Miss {
            kind,
            bytes: 0,
            detail: detail.to_string(),
        }
    }

    fn too_big(kind: Kind, bytes: u64) -> Miss {
        Miss {
            bytes,
            ..Miss::new(kind, "")
        }
    }

    /// git 或讀寫檔的原文。硬碟滿的字只拿來分類給人看，不決定要不要對外做什麼。
    fn text(why: &str) -> Miss {
        let full = ["No space left", "Disk quota exceeded", "Read-only file"];
        let kind = if full.iter().any(|f| why.contains(f)) {
            Kind::NoSpace
        } else {
            Kind::Unreadable
        };
        Miss::new(kind, why)
    }

    /// 過了 `until` 才失敗的，不管原文寫什麼都是等太久。
    fn timed(self, until: Instant) -> Miss {
        if Instant::now() < until {
            return self;
        }
        Miss::new(Kind::GitStuck, &self.detail)
    }

    fn again(&self) -> bool {
        matches!(self.kind, Kind::Changing | Kind::Unreadable)
    }

    fn left(self, job: JobId, only: Only) -> LeftOut {
        let last = self.detail.trim().lines().last().unwrap_or_default();
        LeftOut {
            job,
            kind: self.kind,
            only,
            bytes: self.bytes,
            files: Vec::new(),
            files_all: 0,
            detail: short(last, LONG),
        }
    }
}

/// 一次沒做成：是 AI 那部分（可以改成只留提交），還是整件。
enum Stop {
    Ai(Miss),
    All(Miss),
    Gone,
}

fn all(why: String) -> Stop {
    Stop::All(Miss::text(&why))
}

/// 控制程式那份的記號與切在哪。
#[derive(PartialEq, Eq)]
struct Marks {
    /// （名字, 編號, 種類）。
    refs: Vec<(String, String, String)>,
    branch: Option<String>,
    head: String,
    rerun: Option<Vec<u8>>,
    /// 專案的測試跑之前的樣子；沒在跑是 `None`。
    checking: Option<rerun_mark::Noted>,
}

impl Marks {
    fn at(&self, name: &str) -> Option<&str> {
        let found = self.refs.iter().find(|(n, _, _)| n == name);
        found.map(|(_, id, _)| id.as_str())
    }

    /// 測試跑之前切在哪一版、各記號指到哪。
    fn was(&self) -> Option<&(String, BTreeMap<String, String>)> {
        self.checking.as_ref()?.was.as_ref()
    }
}

/// AI 那份有沒有在換：換檔用的清單的（編號, 大小, 時間）、資料夾的編號、舊份名單。
#[derive(PartialEq, Eq)]
struct Side {
    index: Option<(u64, u64, i64, i64)>,
    dir: Option<u64>,
    kept: Vec<PathBuf>,
    /// 旁邊有剛放的鎖：正在換。
    busy: bool,
}

struct One<'a> {
    id: JobId,
    control: PathBuf,
    ai: PathBuf,
    main: &'a str,
    remote: bool,
    /// 替身。
    stand: PathBuf,
    /// 打包檔、說明檔。
    files: [PathBuf; 2],
}

impl One<'_> {
    /// `full`：整份已經滿了，只看是不是都在 GitHub 上。
    fn pack(&self, limits: Limits, full: bool, all_until: Instant, between: Between) -> Got {
        let began = Instant::now();
        let until = all_until.min(began + limits.job_time);
        // AI 那部分（含重試）最多用四分之三，剩的留給「只留提交」：那半只讀記號與打包，平常幾秒，30 秒夠。
        // 什麼時候改：常看到 AI 那部分卡住、連提交也來不及留。
        let ai_until = began + until.saturating_duration_since(began) * 3 / 4;
        let max = if full { 0 } else { limits.job_max };
        // AI 那部分為什麼不留了；`None` 是還要留。
        let mut dropped: Option<Miss> = None;
        let mut tries = 0;
        let miss = loop {
            tries += 1;
            let got = git::until(until, || {
                self.once(max, dropped.is_none(), ai_until, between)
            });
            let late = Instant::now() >= until;
            let miss = match got {
                // 有的讀法等太久會回「沒有」（見 `git::until`），過了時間的一律不算做成。拿掉的話會悄悄漏掉分支或記號。
                Ok(_) if late => Miss::new(Kind::GitStuck, "時間到了"),
                Ok(Done::OnGithub(branch)) => return Got::OnGithub(branch),
                Ok(Done::Kept(bytes, mut left)) => {
                    left.extend(dropped.map(|miss| miss.left(self.id, Only::Commits)));
                    return Got::Kept(bytes, left);
                }
                Err(Stop::Gone) => return Got::Gone,
                Err(Stop::Ai(miss)) if !full && !late => {
                    let miss = miss.timed(ai_until);
                    if !miss.again() || tries >= TRIES {
                        dropped = Some(miss);
                    } else {
                        pause(until);
                    }
                    continue;
                }
                Err(Stop::Ai(miss) | Stop::All(miss)) => miss.timed(until),
            };
            if full || late || !miss.again() || tries >= TRIES {
                break miss;
            }
            pause(until);
        };
        self.discard();
        if gone(&self.control) {
            return Got::Gone;
        }
        let miss = if full || Instant::now() >= all_until {
            Miss::new(Kind::NoTurn, &miss.detail)
        } else {
            miss
        };
        Got::Missed(miss.left(self.id, Only::Nothing))
    }

    /// 刪掉這件的半份；`git bundle` 被砍時旁邊還會留一個鎖，可能好幾百 MB。
    fn discard(&self) {
        let mut lock = self.files[0].clone().into_os_string();
        lock.push(".lock");
        for path in [&self.stand, &self.files[0], &self.files[1], &lock.into()] {
            let _ = remove_tree(path);
        }
    }

    /// 做一次（步驟見檔頭）。`with_ai` 是 `false` 時只留記號與提交，也不管 AI 那份有沒有在換。
    #[expect(
        clippy::too_many_lines,
        reason = "做一次備份照檔頭的步驟走，每一步的先後決定斷在中間時留下什麼"
    )]
    fn once(
        &self,
        max: u64,
        with_ai: bool,
        ai_until: Instant,
        between: Between,
    ) -> Result<Done, Stop> {
        self.discard();
        if self.control.is_symlink() {
            return Err(all("控制程式那份變成捷徑了".to_string()));
        }
        let marks = self.marks()?;
        let side = self.side()?;
        if with_ai && side.busy {
            return Err(Stop::Ai(Miss::new(Kind::Changing, "正在換 AI 那份的檔")));
        }
        borrow_repo(&self.control, &self.stand).map_err(all)?;
        let head_tree = crate::workspace::tree_of(&self.stand, &marks.head).map_err(all)?;
        let mut saved = Saved::default();
        if with_ai {
            // 被忽略、但進了版控的檔要靠起點才認得出來。測試動得到現在的記號，所以先看紀錄；
            // 「上次取回到哪」換過就是紀錄過期了，看現在的；不見了、變成捷徑不算（同 `rerun_mark::stale`）。
            // 該看現在的、它卻不在，就退回紀錄：過期的也比沒有好。
            let was = self.noted(&marks, REF_AI_HEAD)?;
            let link = (Git::local(&self.control)
                .args(["symbolic-ref", "-q", REF_AI_HEAD])
                .output())
            .map_err(all)?
            .code
                == 0;
            let fresh =
                link || (marks.at(REF_AI_HEAD)).is_none_or(|now| was.as_deref() == Some(now));
            let noted = self.noted(&marks, REF_AI_TREE)?;
            let from = (noted.clone().filter(|_| fresh))
                .or_else(|| marks.at(REF_AI_TREE).map(str::to_string))
                .or(noted)
                .unwrap_or(head_tree.clone());
            saved = git::until(ai_until, || self.save(&marks, &side, &from, max, ai_until))?;
        }

        let mut note = JobNote {
            format: FORMAT,
            job: self.id,
            branch: marks.branch.clone(),
            head: marks.head.clone(),
            main: self.main.to_string(),
            main_at: self.main_at(&marks)?,
            refs: Vec::new(),
            remotes: Vec::new(),
            ai: saved.ai.clone(),
            kept: saved.kept.clone(),
            user_name: self.setting("user.name")?,
            user_email: self.setting("user.email")?,
            exclude: (read_regular(&git_dir(&self.control).join("info/exclude"), SMALL).ok())
                .map(|(bytes, _)| String::from_utf8_lossy(&bytes).into_owned()),
            rerun: (marks.rerun.as_ref()).map(|b| String::from_utf8_lossy(b).into_owned()),
            checking: (marks.checking.as_ref())
                .map(|n| String::from_utf8_lossy(&n.text).into_owned()),
            not_taken: saved.not_taken.clone(),
        };
        // 一定要留的（提交與平常的記號）、以前進格時的內容，分開放：後者可能夾著 AI 早就刪掉的大檔。
        let (mut put, mut entries) = (Vec::new(), Vec::new());
        for (name, id, kind) in &marks.refs {
            let wrapped = kind == "tree";
            let at = RefAt {
                name: name.clone(),
                id: id.clone(),
                wrapped,
            };
            if name.starts_with("refs/remotes/") {
                note.remotes.push(at);
                continue;
            }
            note.refs.push(at);
            let id = if wrapped {
                self.wrap(id, &marks.head)?
            } else {
                id.clone()
            };
            if name.starts_with(ENTRY) {
                entries.push((name.clone(), id));
            } else {
                put.push((name.clone(), id));
            }
        }
        // 測試把分支、記號移走或刪掉時，原本那些只剩紀錄指著：不帶的話，放回去之後還原不了，還沒推的提交也不見。
        if let Some((head, refs)) = marks.was() {
            let ids: BTreeSet<&String> = refs.values().chain([head]).collect();
            for (n, (id, kind)) in self.kinds(ids)?.into_iter().enumerate() {
                let id = if kind == "tree" {
                    self.wrap(&id, &marks.head)?
                } else {
                    id
                };
                put.push((format!("refs/backup/was/{n}"), id));
            }
        }
        // HEAD 一律另包一顆：沒切在分支上時也帶得到它；什麼改動都沒有時打包檔才不會是空的（git 會回錯）。
        put.push((
            "refs/backup/head".into(),
            self.wrap(&head_tree, &marks.head)?,
        ));
        let main_at = note.main_at.clone();
        let mut bytes = self.size(&put, main_at.as_deref())?;
        // 提交先放，再照重要的順序一樣一樣加，放不下的那樣不放、記下來。順序與各自記原因都不能省：
        // 一起算的話，大的是舊份或以前的記號時，會把 AI 現在的內容一起丟掉、還怪到它頭上。
        if bytes <= max {
            let wrapped = |n: usize, t: &TreeAt| {
                Ok((format!("refs/backup/{n}"), self.wrap(&t.tree, &marks.head)?))
            };
            let ai = (saved.ai.iter())
                .map(|t| wrapped(0, t))
                .collect::<Result<Vec<_>, Stop>>()?;
            let kept = (saved.kept.iter().enumerate())
                .map(|(n, t)| wrapped(n + 1, t))
                .collect::<Result<Vec<_>, Stop>>()?;
            for (more, only) in [
                (ai, Only::Commits),
                (kept, Only::NoOld),
                (entries, Only::NoEntries),
            ] {
                if more.is_empty() || (only == Only::NoOld && saved.ai_dropped()) {
                    continue;
                }
                let with = [&put[..], &more].concat();
                let total = self.size(&with, main_at.as_deref())?;
                if total <= max {
                    (put, bytes) = (with, total);
                    continue;
                }
                let own = total.saturating_sub(bytes);
                let miss = if own > max {
                    Miss::too_big(Kind::PendingTooBig, own)
                } else {
                    Miss::too_big(Kind::TogetherTooBig, total)
                };
                saved.drop_part(miss.left(self.id, only));
                match only {
                    Only::Commits => (note.ai, note.kept) = (None, Vec::new()),
                    Only::NoOld => note.kept.clear(),
                    _ => note.refs.retain(|r| !r.name.starts_with(ENTRY)),
                }
            }
        }

        let [bundle, note_file] = &self.files;
        if bytes <= max {
            let lines: String = (put.iter())
                .map(|(name, id)| ["create", name, id].join(" ") + "\n")
                .collect();
            (Git::local(&self.stand).args(["update-ref", "--stdin"]))
                .input(lines.into_bytes())
                .run()
                .map_err(all)?;
            let create = Git::local(&self.stand)
                .args(["bundle", "create", "-q"])
                .arg(bundle)
                .arg("--all");
            not_main(create, main_at.as_deref()).run().map_err(all)?;
            bytes = (bundle.metadata()).map_err(|e| all(e.to_string()))?.len();
        }

        between(self.id);
        if self.marks()? != marks {
            return Err(Stop::All(Miss::new(Kind::Changing, "記號變了")));
        }
        let now = self.side()?;
        if with_ai && (now.busy || now != side) {
            return Err(Stop::Ai(Miss::new(Kind::Changing, "AI 那份換過檔")));
        }
        if bytes > max {
            let clean = saved.ai.as_ref().is_some_and(|ai| ai.tree == head_tree)
                && saved.not_taken.is_empty()
                && side.kept.is_empty();
            let branch = (marks.branch.as_deref()).and_then(|b| b.strip_prefix("refs/heads/"));
            if let Some(branch) = branch
                && clean
                && self.remote
                && marks.at(&main_ref(branch)) == Some(&marks.head)
                // 測試正在跑時一律不算：紀錄沒記遠端的工作分支，它被測試動過的話看不出來。多提醒一次，好過漏掉還沒推的又不說。
                && marks.checking.is_none()
            {
                return Ok(Done::OnGithub(branch.to_string()));
            }
            return Err(Stop::All(Miss::too_big(Kind::BranchTooBig, bytes)));
        }
        let text = serde_json::to_string_pretty(&note).map_err(|e| all(e.to_string()))?;
        std::fs::write(note_file, format!("{text}\n"))
            .map_err(|e| all(format!("{}：{e}", note_file.display())))?;
        Ok(Done::Kept(bytes, saved.left))
    }

    fn marks(&self) -> Result<Marks, Stop> {
        let refs = Git::local(&self.control)
            .args([
                "for-each-ref",
                "--format=%(refname) %(objectname) %(objecttype)",
            ])
            .args(["refs/heads", "refs/foreman", "refs/remotes/origin"])
            .run()
            .map_err(all)?;
        let refs = String::from_utf8_lossy(&refs.stdout)
            .lines()
            .filter_map(|l| {
                let mut parts = l.split(' ').map(str::to_string);
                Some((parts.next()?, parts.next()?, parts.next()?))
            })
            // 打開暫停的卡時另存的：AI 沒存的改動這裡本來就另外收，算進來會讓「太大」連還沒推的提交一起漏掉。
            .filter(|(name, ..)| name != REF_PAUSED_WORK)
            .collect();
        // 結束碼 1 是沒切在分支上。
        let on = Git::local(&self.control)
            .args(["symbolic-ref", "-q", "HEAD"])
            .output()
            .map_err(all)?;
        if !matches!(on.code, 0 | 1) {
            return Err(all(on.stderr));
        }
        let rerun = match read_regular(&git_dir(&self.control).join(rerun_mark::RERUN_FILE), SMALL)
        {
            Ok((bytes, _)) => Some(bytes),
            // 不在、被換成別的：`undo_old` 也都當沒有。
            Err(_) => None,
        };
        let checking = rerun_mark::noted(&self.control, SMALL).map_err(all)?;
        let branch = (on.code == 0).then(|| on.line());
        let was = checking.as_ref().and_then(|n| n.was.as_ref());
        // 測試切到還沒有提交的新分支、或刪掉現在這條：指不到提交，用紀錄的那一版，當成沒切在分支上（放回後照紀錄切回去）。
        let (branch, head) = match (crate::workspace::head(&self.control), was) {
            (Ok(head), _) => (branch, head),
            (Err(_), Some((head, _))) => (None, head.clone()),
            (Err(why), None) => return Err(all(why)),
        };
        Ok(Marks {
            refs,
            checking,
            branch,
            head,
            rerun,
        })
    }

    fn side(&self) -> Result<Side, Stop> {
        let index = git_dir(&self.control).join("foreman-ai-index");
        let lock = index.with_extension("lock").symlink_metadata();
        let busy = lock.is_ok_and(|m| {
            let age = m.modified().map(|t| SystemTime::now().duration_since(t));
            // 時間在未來的（系統時間倒退過）當成剛放的。
            !matches!(age, Ok(Ok(age)) if age >= STALE_LOCK)
        });
        Ok(Side {
            index: (index.symlink_metadata().ok())
                .map(|m| (m.ino(), m.len(), m.mtime(), m.mtime_nsec())),
            dir: self.ai.symlink_metadata().ok().map(|m| m.ino()),
            kept: kept_copies(&self.ai, self.id).map_err(all)?,
            busy,
        })
    }

    /// 打包檔從主分支哪一顆之後開始。測試正在跑時照紀錄的：現在的可能被它移到還沒推的提交上，照那個打包會漏掉那些提交。
    fn main_at(&self, marks: &Marks) -> Result<Option<String>, Stop> {
        let name = main_ref(self.main);
        let noted = self.noted(marks, &name)?;
        Ok(noted.or_else(|| marks.at(&name).map(str::to_string)))
    }

    /// 測試跑之前這個記號指到哪；沒在跑、紀錄裡沒有、那個東西不在了都是 `None`。
    fn noted(&self, marks: &Marks, name: &str) -> Result<Option<String>, Stop> {
        let Some(id) = marks.was().and_then(|(_, refs)| refs.get(name)) else {
            return Ok(None);
        };
        let there = !self.kinds(BTreeSet::from([id]))?.is_empty();
        Ok(there.then(|| id.clone()))
    }

    /// 這幾個編號還在的，各是什麼（`commit`、`tree`）。
    fn kinds(&self, ids: BTreeSet<&String>) -> Result<Vec<(String, String)>, Stop> {
        let input: String = ids.iter().map(|id| format!("{id}\n")).collect();
        let out = Git::local(&self.control)
            .args(["cat-file", "--batch-check"])
            .input(input.into_bytes())
            .run()
            .map_err(all)?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        // 不在的只有兩段（`<編號> missing`）。
        let row = |l: &str| match l.split(' ').collect::<Vec<_>>()[..] {
            [id, kind, _] => Some((id.to_string(), kind.to_string())),
            _ => None,
        };
        Ok(text.lines().filter_map(row).collect())
    }

    /// 控制程式那份的一個設定；沒設是 `None`。
    fn setting(&self, key: &str) -> Result<Option<String>, Stop> {
        let out = Git::local(&self.control)
            .args(["config", "--get", key])
            .output()
            .map_err(all)?;
        match out.code {
            0 => Ok(Some(out.line())),
            1 => Ok(None),
            _ => Err(all(out.stderr)),
        }
    }

    /// 存 AI 現在的內容與舊份。AI 那份不成就回錯；舊份不成只記少了它們。
    fn save(
        &self,
        marks: &Marks,
        side: &Side,
        from: &str,
        max: u64,
        until: Instant,
    ) -> Result<Saved, Stop> {
        let mut saved = Saved::default();
        let mut big: Vec<(String, u64)> = Vec::new();
        if side.dir.is_some() {
            let snap = self.take(&self.ai, from, max, until).map_err(Stop::Ai)?;
            saved.add(&mut big, "", snap.stuck);
            saved.ai = Some(TreeAt {
                name: format!("j{}", self.id),
                tree: snap.tree,
            });
        } else if marks.at(REF_AI_HEAD).is_some() {
            let going = self.ai.with_file_name(format!("j{}.drop-cleanup", self.id));
            // 正在收尾：這件做完了。沒有的話可能正好在換新，再看一次。
            return Err(if going.symlink_metadata().is_ok() {
                Stop::Gone
            } else {
                Stop::Ai(Miss::new(Kind::Changing, "AI 那份不在"))
            });
        }
        let mut old: Option<Miss> = None;
        for kept in &side.kept {
            let name = kept.file_name().unwrap_or_default().to_string_lossy();
            match self.take(kept, from, max, until) {
                Ok(snap) => {
                    saved.add(&mut big, &format!("{name}/"), snap.stuck);
                    saved.kept.push(TreeAt {
                        name: name.into_owned(),
                        tree: snap.tree,
                    });
                }
                Err(miss) => old = old.or(Some(miss)),
            }
        }
        if !big.is_empty() {
            big.sort();
            let miss = Miss::too_big(Kind::FileTooBig, big.iter().map(|(_, n)| n).sum());
            saved.left.push(LeftOut {
                files: (big.iter().take(MOST_FILES))
                    .map(|(name, _)| short(name, LONG))
                    .collect(),
                files_all: big.len(),
                ..miss.left(self.id, Only::FewFiles)
            });
        }
        (saved.left).extend(old.map(|miss| miss.left(self.id, Only::NoOld)));
        Ok(saved)
    }

    fn take(
        &self,
        dir: &Path,
        from: &str,
        max: u64,
        until: Instant,
    ) -> Result<crate::workspace::Snap, Miss> {
        // 捷徑再試也一樣，不佔重試；`snapshot` 裡那道照樣在。
        if let Err(why) = own_dir(dir) {
            return Err(Miss::new(Kind::Unreadable, &why));
        }
        let got = snapshot_up_to(&self.stand, dir, from, max);
        if Instant::now() >= until {
            return Err(Miss::new(Kind::GitStuck, "讀 AI 那份時時間到了"));
        }
        got.map_err(|e| match e {
            SnapError::TooBig(bytes) => Miss::too_big(Kind::PendingTooBig, bytes),
            SnapError::Other(why) => Miss::text(&why),
        })
    }

    /// 這些提交（主分支有的不算）打包起來多大，不必真的打包。
    fn size(&self, put: &[(String, String)], main: Option<&str>) -> Result<u64, Stop> {
        let size = Git::local(&self.stand)
            .args(["rev-list", "--disk-usage", "--objects"])
            .args(put.iter().map(|(_, id)| id));
        let size = not_main(size, main).run().map_err(all)?.line();
        (size.parse()).map_err(|_| all(format!("大小看不懂：{size}")))
    }

    /// 把一份內容包成接在 `head` 後面的提交。
    fn wrap(&self, tree: &str, head: &str) -> Result<String, Stop> {
        let out = Git::local(&self.stand)
            .args(["commit-tree", tree, "-p", head, "-m", "foreman backup"])
            .run();
        Ok(out.map_err(all)?.line())
    }
}

/// 開一個借 `control` 內容的空 repo（`stand`，不能已經在）：之後寫的都在它裡面，`control` 一個檔都不動。
/// `paused_work.rs` 也用它。
pub(crate) fn borrow_repo(control: &Path, stand: &Path) -> Result<(), String> {
    let parent = stand.parent().ok_or("替身沒有上層資料夾")?;
    Git::local(parent)
        .args(["init", "-q", "--template="])
        .arg(stand)
        .run()?;
    let git = git_dir(stand);
    let write = |name: &str, bytes: &[u8]| {
        let path = git.join(name);
        let up = path.parent().unwrap_or(&git);
        std::fs::create_dir_all(up)
            .and_then(|()| std::fs::write(&path, bytes))
            .map_err(|e| format!("{}：{e}", path.display()))
    };
    let mut from = git_dir(control).join("objects").into_os_string();
    from.push("\n");
    write("objects/info/alternates", from.as_bytes())?;
    // 只給包內容的提交用。
    for key in ["user.name", "user.email"] {
        Git::local(stand).args(["config", key, "foreman"]).run()?;
    }
    // 使用者全域的忽略規則抄在這裡；讀不了就不知道哪些不該收，AI 那部分會說讀不了。
    match read_regular(&git_dir(control).join("info/exclude"), SMALL) {
        Ok((bytes, _)) => write("info/exclude", &bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => std::fs::create_dir_all(git.join("info/exclude"))
            .map_err(|e| format!("{}：{e}", git.display())),
    }
}

enum Done {
    Kept(u64, Vec<LeftOut>),
    OnGithub(String),
}

/// 存好的 AI 那部分。
#[derive(Default)]
struct Saved {
    ai: Option<TreeAt>,
    kept: Vec<TreeAt>,
    not_taken: Vec<String>,
    left: Vec<LeftOut>,
}

impl Saved {
    fn ai_dropped(&self) -> bool {
        self.left.iter().any(|l| l.only == Only::Commits)
    }

    /// 有一部分放不下。同一件不重複記：只留提交時，少幾個檔、少舊份都算在裡面了。
    fn drop_part(&mut self, left: LeftOut) {
        match left.only {
            Only::Commits => self.left.clear(),
            only if self.left.iter().any(|l| l.only == only) => return,
            _ => {}
        }
        self.left.push(left);
    }

    /// 記下帶不走的；太大的才算沒留到（另開的 repo、特殊檔天天都在，說了也沒事可做）。
    fn add(&mut self, big: &mut Vec<(String, u64)>, under: &str, stuck: Vec<Stuck>) {
        for s in stuck {
            // 說明檔不能無止盡長大。
            if self.not_taken.len() < 1000 {
                self.not_taken.push(format!("{under}{}", s.say()));
            }
            if let Stuck::TooBig { path, bytes } = s {
                big.push((format!("{under}{path}"), bytes));
            }
        }
    }
}

/// 指令最後加上「主分支那顆有的不要」。
fn not_main(cmd: git::Cmd, main: Option<&str>) -> git::Cmd {
    match main {
        Some(main) => cmd.args(["--not", main]),
        None => cmd,
    }
}

/// 真的不在了（剛好收尾）：放它的資料夾在、它自己不在。讀不到（權限、硬碟出錯、整個資料夾沒掛上）不算，不然漏了不會說。
fn gone(control: &Path) -> bool {
    let missing = |e: io::Error| e.kind() == io::ErrorKind::NotFound;
    control.parent().is_some_and(Path::is_dir) && control.symlink_metadata().is_err_and(missing)
}

fn pause(until: Instant) {
    std::thread::sleep(PAUSE.min(until.saturating_duration_since(Instant::now())));
}

/// 截到 `max` 個字；換行這類控制字元換成空白，印到終端機與首頁才不會亂。
fn short(text: &str, max: usize) -> String {
    let clean = |c: char| if c.is_control() { ' ' } else { c };
    let mut out: String = text.chars().take(max).map(clean).collect();
    if text.chars().nth(max).is_some() {
        out.pop();
        out.push('…');
    }
    out
}

/// 進位到 10 MB：寫得太細的話，AI 多寫一個檔就變成新的一則提醒。
fn about(bytes: u64) -> String {
    format!("約 {} MB", bytes.div_ceil(10 * MIB) * 10)
}

impl LeftOut {
    /// 為什麼。檔名最多列 `files` 個、一個 `name` 字。
    pub(crate) fn why(&self, files: usize, name: usize) -> String {
        let limits = Limits::default();
        let job_max = limits.job_max / MIB;
        match self.kind {
            Kind::PendingTooBig => {
                let what = match self.only {
                    Only::NoOld | Only::NoEntries => "它們",
                    _ => "AI 還沒交的改動",
                };
                format!("{what}合起來{}，超過 {job_max} MB", about(self.bytes))
            }
            Kind::TogetherTooBig => {
                let what = match self.only {
                    Only::NoOld | Only::NoEntries => "跟其他改動",
                    _ => "AI 還沒交的改動跟已經存成提交的",
                };
                format!("{what}合起來{}，超過 {job_max} MB", about(self.bytes))
            }
            Kind::BranchTooBig => {
                format!("工作分支上的改動{}，超過 {job_max} MB", about(self.bytes))
            }
            Kind::FileTooBig => {
                let shown = self.files.iter().take(files).map(|f| short(f, name));
                let shown = shown.collect::<Vec<_>>().join("、");
                let one = MAX_FILE_BYTES / MIB;
                if self.files_all == 1 {
                    format!("{shown} {}，超過 {one} MB", about(self.bytes))
                } else if self.files_all > files.min(self.files.len()) {
                    format!("{shown} 等 {} 個檔，每個超過 {one} MB", self.files_all)
                } else {
                    format!("{shown}，每個超過 {one} MB")
                }
            }
            Kind::NoTurn => format!(
                "整份備份滿 {} GB 或 {} 分鐘，沒輪到它",
                limits.all_max / MIB / 1024,
                limits.all_time.as_secs() / 60
            ),
            Kind::GitStuck => "那件的 git 太久沒回".to_string(),
            Kind::Changing => "備份時一直在變".to_string(),
            Kind::Unreadable => "資料夾讀不了".to_string(),
            Kind::NoSpace => "資料檔那顆硬碟寫不進去".to_string(),
            Kind::NoProject => "專案沒登記".to_string(),
            Kind::Other => "原因這一版的程式不認得".to_string(),
        }
    }

    /// 少了哪一樣。
    pub(crate) fn less(&self) -> String {
        match self.only {
            Only::Nothing => "沒留到".to_string(),
            Only::Commits => "只留到已經存成提交的".to_string(),
            Only::NoOld => "少留換新前留著的舊份".to_string(),
            Only::NoEntries => "少留以前每次進格時的內容（不是還沒推的改動，不用處理）".to_string(),
            Only::FewFiles => format!("少留 {} 個檔", self.files_all),
        }
    }

    /// `foreman backup` 印的一行。
    pub fn say(&self) -> String {
        let less = self.less();
        let detail = match self.detail.as_str() {
            "" => String::new(),
            detail => format!("（{detail}）"),
        };
        let why = self.why(MOST_FILES, LONG);
        format!("第 {} 件{less}：{why}{detail}", self.job)
    }

    /// 首頁那則裡的一段：不放原文。
    fn brief(&self) -> String {
        let less = match self.only {
            Only::Nothing | Only::FewFiles => "",
            Only::Commits => "只留到已經存成提交的：",
            Only::NoOld | Only::NoEntries => "少留換新前的舊份：",
        };
        format!("{less}{}", self.why(1, 60))
    }
}

impl OnGithub {
    pub fn say(&self) -> String {
        format!(
            "第 {} 件沒放進備份，但改動都已經在 GitHub 的分支 {} 上",
            self.job, self.branch
        )
    }
}

/// 首頁那則最多列幾件。
const ON_HOME: usize = 5;

/// 首頁的提醒；都留到了是 `None`。同樣的內容每天要一字不差（見 `backup_daily.rs` 檔頭），整則不超過 600 字。
/// `unlisted`：連有哪些工作都列不出來。以前進格時的內容沒留到不算：不是還沒推的改動，說了也沒事可做。
pub fn alert(left_out: &[LeftOut], more: usize, unlisted: bool) -> Option<String> {
    if unlisted {
        return Some("今天的備份做好了，但列不出有哪些工作的程式碼，還沒推的改動全部沒留到。硬碟壞掉的話這些會不見，怎麼辦看 README〈備份與還原〉的〈沒留到時〉。".to_string());
    }
    let mut each: BTreeMap<JobId, Vec<String>> = BTreeMap::new();
    for left in left_out.iter().filter(|l| l.only != Only::NoEntries) {
        let why = each.entry(left.job).or_default();
        // 同一件的第二種原因只會是舊份（其他幾種不會一起出現），短寫：整則才不會超過。
        why.push(if why.is_empty() {
            left.brief()
        } else {
            "舊份也沒留到".to_string()
        });
    }
    if each.is_empty() {
        return None;
    }
    let shown: Vec<String> = (each.iter().take(ON_HOME))
        .map(|(job, why)| format!("第 {job} 件（{}）", why.join("；")))
        .collect();
    let all = each.len() + more;
    let rest = if all > shown.len() {
        format!(" 等 {all} 件")
    } else {
        String::new()
    };
    Some(format!(
        "今天的備份做好了，但有還沒推的改動沒留到：{}{rest}。硬碟壞掉的話這些會不見，怎麼辦看 README〈備份與還原〉的〈沒留到時〉。",
        shown.join("、")
    ))
}
