//! 看一次你電腦上那份專案，能往前更新就更新（`once`）；不能就回為什麼，一個檔都不動。
//! 什麼時候看、看完怎麼提醒在 `local_repo/mod.rs`。
//!
//! 只做一種更新：你在主分支上、沒有沒提交的改動、主分支上也沒有 GitHub 沒有的提交時，往前接到 GitHub 最新的那一版
//! （`git merge --ff-only`）。不切分支、不暫存、不還原、不刪鎖檔，專案的 hook 也不跑（`workspace/git.rs` 的 `Git::follow`）。
//!
//! 順序有原因，改之前先看：
//! 1. 位置與遠端跟登記的一樣，才去抓；抓到的那一版記成編號，後面不再用名字（名字隨時會被別的抓取換掉）。
//! 2. 你的主分支已經有那一版就好了，不管你現在停在哪條分支。
//! 3. 先認出「我們上次換到一半」（小檔，見下面），再看別的：半套看起來跟你改了檔一模一樣，叫你提交就錯了。
//! 4. 先看有沒有別的 git 在做事，再看分支、提交、改動：別人做到一半時後面三樣都不準。
//! 5. 要先查分支與改動才 `merge`：`--ff-only` 在別的分支上照樣會把那條往前推，不相干的檔已經 `git add` 時也照樣更新。
//! 6. 掃 `/proc` 要一點時間，掃完把第 4、5 點整組再查一次才動手。
//! 7. 好了沒看 HEAD，不看結束碼：`branch.main.mergeoptions` 設了 `--squash` 時結束碼 0、分支卻沒動。
//!
//! 小檔（`<資料檔名>-local-repo.json`，專案名對到從哪一版到哪一版）：`merge` 之前寫、確定沒動到檔或做完了才刪。
//! 只用來分清楚「我們做到一半」與「你改的」；不見了最多是原因寫成別種，讀不懂當成沒有。
//! 檔案已經全是新版、只差分支沒往前的，下一次自己補完：一個檔都不會變。
//!
//! 刻意不處理：
//! - git 正在換檔案的那一下（多半不到一秒），你剛好存了一個它還沒換到、新版也有改的檔：會被新版蓋掉，跟你自己 `git pull` 一樣。
//! - 最後一次查完到 git 上鎖之間的幾毫秒，你剛好切到一條沒有自己提交的舊分支：那條會被往前推到主分支。
//!   git 沒有「只在某條分支上才做」的參數。
//! - 放專案的硬碟整個沒回應：這條執行緒會卡住，其他專案也跟著不更新，巡查與工作照走。

use crate::cmd_job::text::plain;
use crate::store::Project;
use crate::workspace::git::{Git, Out, STUCK};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

/// 抓新版最多等多久。60 秒：平常幾秒；沒抓完下次再抓，不會壞。什麼時候改：專案大到平常就要抓一分鐘。
const FETCH: Duration = Duration::from_secs(60);

/// 換檔案最多等多久。10 分鐘：砍掉會留下半套，寧可等。什麼時候改：真的有專案換一次要這麼久。
const MERGE: Duration = Duration::from_secs(600);

/// 其他每個 git 指令最多等多久。60 秒：都只是讀，平常不到一秒，等這麼久就是硬碟有問題。
const READ: Duration = Duration::from_secs(60);

/// 首頁最多列幾個會被蓋掉的檔：再多一行放不下，其他的在你那份跑一次 `git pull` 看得到。
const NAMES: usize = 3;

/// 做到一半的合併、挑提交、還原、二分找、rebase，git 會在自己的資料夾留下這些。
const DOING: &[&str] = &[
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "BISECT_LOG",
    "rebase-merge",
    "rebase-apply",
    "sequencer",
];

/// 為什麼這次沒更新。給人看的字每種固定（首頁收起一行認的是原文），只有 `Covers` 多列檔名；其他細節只印在紀錄裡。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    Moved,
    Fetch,
    GitBusy,
    GitFailed,
    OffBranch,
    Ahead,
    Dirty,
    Half,
    Covers(Vec<String>),
    Running,
}

impl Why {
    /// 多半一下就過去的：第一次不提醒。
    pub fn passing(&self) -> bool {
        matches!(self, Why::Fetch | Why::GitBusy | Why::Running)
    }

    /// 首頁那一行。
    pub fn words(&self, p: &Project) -> String {
        let main = &p.branch;
        let why = match self {
            Why::Moved => "那個位置跟登記的不一樣（資料夾不在、不是 git，或遠端網址換過）。跑 foreman project set 重新登記。".to_string(),
            Why::Fetch => "從 GitHub 抓不到新版，每 10 分鐘自己再試。".to_string(),
            Why::GitBusy => "有別的 git 指令在跑，或合併、rebase 做到一半。做完之後，10 分鐘內會自己更新。".to_string(),
            Why::GitFailed => "更新時 git 出錯，每 10 分鐘自己再試。原話在控制程式的紀錄裡，請編輯器裡的 AI 查。".to_string(),
            Why::OffBranch => format!("現在不在 {main} 分支上。切回 {main} 之後，10 分鐘內會自己更新。"),
            Why::Ahead => format!("{main} 上有 GitHub 還沒有的提交。推上去或移到別的分支之後，10 分鐘內會自己更新。"),
            Why::Dirty => "裡面有改了還沒提交的檔（在那裡跑 git status 看得到）。提交或還原之後，10 分鐘內會自己更新。".to_string(),
            Why::Half => "上次更新做到一半被中斷，換過的檔不是你改的，先不要提交。請編輯器裡的 AI 照 README〈合併後更新你電腦上那份〉收好。".to_string(),
            Why::Covers(names) => {
                let more = if names.len() > NAMES { format!(" 等 {} 個", names.len()) } else { String::new() };
                // 檔名可以有換行，首頁一則一行。
                let shown = plain(&names[..names.len().min(NAMES)].join("、"));
                format!("更新會蓋掉你沒進 git 的檔：{shown}{more}。移走或改名之後，10 分鐘內會自己更新。")
            }
            Why::Running => "有 python 或 uv 正在跑裡面的程式。跑完之後，10 分鐘內會自己更新。".to_string(),
        };
        format!(
            "{} 合併好了，但你電腦上的 {} 沒跟著更新：{why}",
            p.name, p.path
        )
    }
}

/// 沒更新的原因與只印在紀錄裡的細節。
pub type Miss = (Why, String);

/// 停下控制程式的那一邊與正在換檔案的這一邊對一下：關上之後不會再開始換；正在換就等它做完。
#[derive(Default)]
pub struct Door(AtomicU8);

const IDLE: u8 = 0;
const MERGING: u8 = 1;
const SHUT: u8 = 2;

impl Door {
    fn swap(&self, from: u8, to: u8) -> bool {
        (self.0)
            .compare_exchange(from, to, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    /// 要開始換檔案了；已經關上回 `false`。
    pub fn enter(&self) -> bool {
        self.swap(IDLE, MERGING)
    }

    pub fn leave(&self) {
        self.swap(MERGING, IDLE);
    }

    /// 關上。回 `false` 是正在換，關不了、要等。
    pub fn shut(&self) -> bool {
        self.swap(IDLE, SHUT)
    }
}

/// 小檔裡的一筆：我們正要把這個專案從哪一版換到哪一版。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    from: String,
    to: String,
}

/// 小檔。
struct Note<'a> {
    file: &'a Path,
    project: &'a str,
}

impl Note<'_> {
    fn all(&self) -> Result<BTreeMap<String, Step>, String> {
        let text = match std::fs::read(self.file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(e.to_string()),
        };
        serde_json::from_slice(&text).map_err(|e| e.to_string())
    }

    /// 記下這個專案那筆，`None` 是拿掉。整檔換掉，寫到一半被砍還是舊的那份。
    fn put(&self, step: Option<Step>) -> Result<(), String> {
        let mut all = self.all().unwrap_or_default();
        let before = all.clone();
        match step {
            Some(s) => all.insert(self.project.to_string(), s),
            None => all.remove(self.project),
        };
        if all == before {
            return Ok(());
        }
        let fail = |e: std::io::Error| format!("{} 寫不進去：{e}", self.file.display());
        let text = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
        let tmp = self.file.with_extension("tmp");
        let mut out = std::fs::File::create(&tmp).map_err(fail)?;
        out.write_all(&text)
            .and_then(|()| out.sync_all())
            .and_then(|()| std::fs::rename(&tmp, self.file))
            .map_err(fail)
    }
}

/// 你那份 repo；`root`、`git_dir`、`common` 都是真的完整路徑。
struct Repo<'a> {
    p: &'a Project,
    root: PathBuf,
    git_dir: PathBuf,
    common: PathBuf,
}

fn git_in(dir: &Path, args: &[&str], limit: Duration) -> Result<Out, Miss> {
    Git::follow(dir)
        .args(args)
        .within(limit)
        .output()
        .map_err(|e| (Why::GitFailed, e))
}

/// 跑完、結束碼 0 才要輸出；其他回 `GitFailed`。
fn read(dir: &Path, args: &[&str]) -> Result<Out, Miss> {
    let out = git_in(dir, args, READ)?;
    if out.code == 0 {
        return Ok(out);
    }
    Err((Why::GitFailed, said(args[0], &out)))
}

/// git 的原話排成一行，太長就截掉。網址裡的密碼 git 自己會拿掉，但問密碼那句會印帳號，token 可能就放在那裡：遮掉。
/// 只遮網址裡的：檔名也可以有 `@`（`logo@2x.png`），遮了就不知道是哪個檔。
fn said(what: &str, out: &Out) -> String {
    let lines: Vec<&str> = out.stderr.lines().map(str::trim).collect();
    let text: String = no_login(&lines.join("；")).chars().take(500).collect();
    format!("git {what} 結束碼 {}：{text}", out.code)
}

/// `://` 到同一個網址裡最後一個 `@` 之間換成 `〔帳號〕`。
fn no_login(text: &str) -> String {
    let mut parts = text.split("://");
    let mut out = parts.next().unwrap_or("").to_string();
    for part in parts {
        let host = part.find(['/', '\'', '"', ' ', '；']).unwrap_or(part.len());
        let at = part[..host].rfind('@');
        out += "://";
        out += &at.map_or(part.to_string(), |i| format!("〔帳號〕{}", &part[i..]));
    }
    out
}

fn names(files: &[PathBuf]) -> String {
    let all: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
    all.join("、")
}

fn real(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

impl<'a> Repo<'a> {
    fn open(p: &'a Project) -> Result<Repo<'a>, Miss> {
        let path = Path::new(&p.path);
        let moved = |why: String| (Why::Moved, why);
        if !path.is_dir() {
            return Err(moved(format!("{} 不在", p.path)));
        }
        let root = real(path);
        let top = git_in(&root, &["rev-parse", "--show-toplevel"], READ)?;
        if top.code == STUCK {
            return Err((Why::GitFailed, said("rev-parse", &top)));
        }
        if top.code != 0 || real(Path::new(&top.line())) != root {
            return Err(moved(format!(
                "不是 repo 最上層（{}）",
                said("rev-parse", &top)
            )));
        }
        let url = git_in(&root, &["config", "--get", "remote.origin.url"], READ)?;
        if url.code == STUCK {
            return Err((Why::GitFailed, said("config", &url)));
        }
        if Some(url.line()) != p.remote {
            // 不印網址：裡面可能帶著 token。
            let why = "origin 的網址跟登記的不一樣（git remote get-url origin 看得到）";
            return Err(moved(why.to_string()));
        }
        let ask = [
            "rev-parse",
            "--path-format=absolute",
            "--git-dir",
            "--git-common-dir",
        ];
        let dirs = read(&root, &ask)?.line();
        let (git_dir, common) = dirs.split_once('\n').unwrap_or((&dirs, &dirs));
        Ok(Repo {
            p,
            git_dir: PathBuf::from(git_dir),
            common: PathBuf::from(common),
            root,
        })
    }

    /// 抓 GitHub 上的主分支，回抓到的那一版。不碰 `FETCH_HEAD`：你自己的 `git pull` 可能正在用。
    fn fetch(&self) -> Result<String, Miss> {
        let main = &self.p.branch;
        let to = format!("refs/remotes/origin/{main}");
        let spec = format!("+refs/heads/{main}:{to}");
        let args = [
            "fetch",
            "-q",
            "--no-tags",
            "--no-recurse-submodules",
            "--no-prune",
            "--no-write-fetch-head",
            "origin",
            &spec,
        ];
        let out = git_in(&self.root, &args, FETCH)?;
        if out.code != 0 {
            return Err((Why::Fetch, said("fetch", &out)));
        }
        let tip = format!("{to}^{{commit}}");
        Ok(read(&self.root, &["rev-parse", "--verify", "-q", &tip])?.line())
    }

    fn head(&self) -> Result<String, Miss> {
        Ok(read(
            &self.root,
            &["rev-parse", "--verify", "-q", "HEAD^{commit}"],
        )?
        .line())
    }

    /// `old` 是不是 `new` 的前面某一版；沒有 `old` 這條分支（128）也算不是。
    fn within(&self, old: &str, new: &str) -> Result<bool, Miss> {
        let args = ["merge-base", "--is-ancestor", old, new];
        let out = git_in(&self.root, &args, READ)?;
        if out.code == STUCK {
            return Err((Why::GitFailed, said("merge-base", &out)));
        }
        Ok(out.code == 0)
    }

    fn on_main(&self) -> Result<bool, Miss> {
        let out = git_in(&self.root, &["symbolic-ref", "-q", "--short", "HEAD"], READ)?;
        if out.code == STUCK {
            return Err((Why::GitFailed, said("symbolic-ref", &out)));
        }
        let (now, main) = (out.line(), &self.p.branch);
        // 有同名的標籤時，git 印的短名前面會多 `heads/`。
        Ok(&now == main || now == format!("heads/{main}"))
    }

    /// 留著的鎖檔，全部列：停在推分支那一刻會有兩個，少寫一個就收不了。
    fn locked(&self) -> Vec<PathBuf> {
        let main = format!("refs/heads/{}.lock", self.p.branch);
        let all = [
            self.git_dir.join("index.lock"),
            self.git_dir.join("HEAD.lock"),
            self.common.join(main),
            self.common.join("packed-refs.lock"),
        ];
        let there = |f: &PathBuf| f.symlink_metadata().is_ok();
        all.into_iter().filter(there).collect()
    }

    /// 別的 git 正在做事、或有事做到一半。
    fn free(&self) -> Result<(), Miss> {
        let doing = DOING.iter().map(|n| self.git_dir.join(n));
        let mut found = self.locked();
        found.extend(doing.filter(|f| f.symlink_metadata().is_ok()));
        if found.is_empty() {
            return Ok(());
        }
        Err((Why::GitBusy, format!("{} 在", names(&found))))
    }

    /// 上次那一步其實沒動到檔：沒有鎖檔、沒有改過的檔，新版才有的檔也一個都不在。
    /// 最後一項不能省：`changed` 不看沒進 git 的檔，而換到一半先寫進去的新檔正是這種。
    /// 在的一定是我們寫的：動手前查過一個都不在（`ready`）。
    fn untouched(&self, step: &Step) -> Result<bool, Miss> {
        Ok(self.locked().is_empty()
            && self.changed()?.is_empty()
            && self.added(&step.from, &step.to)?.is_empty())
    }

    /// `to` 比 `from` 多出來的檔裡，資料夾現在已經有的那幾個。那裡是資料夾的不算：可能是舊版的，新版才換成檔；
    /// 裡面有你的檔時 git 會擋（`blame`）。哪一版查不到（遠端改寫過歷史、舊的被 git 清掉）就當成沒有。
    fn added(&self, from: &str, to: &str) -> Result<Vec<String>, Miss> {
        let args = [
            "diff",
            "--name-only",
            "--no-renames",
            "--diff-filter=A",
            "-z",
            from,
            to,
            // 專案裡有檔名叫 HEAD 時，git 才知道這是版本不是檔。
            "--",
        ];
        let out = git_in(&self.root, &args, READ)?;
        if out.code == STUCK {
            return Err((Why::GitFailed, said("diff", &out)));
        }
        let there = |f: &Vec<u8>| {
            let file = Path::new(std::ffi::OsStr::from_bytes(f));
            // 上層是捷徑的話，看到的是捷徑指到的別處，不是這個檔。
            let linked = |dir: &Path| self.root.join(dir).is_symlink();
            let here = self.root.join(file).symlink_metadata();
            !file.ancestors().skip(1).any(linked) && here.is_ok_and(|m| !m.is_dir())
        };
        let names = if out.code == 0 {
            out.nul_split()
        } else {
            Vec::new()
        };
        let found = names.iter().filter(|f| there(f));
        Ok(found
            .map(|f| String::from_utf8_lossy(f).into_owned())
            .collect())
    }

    /// 改了還沒提交的檔（沒進 git 的不算）。
    fn changed(&self) -> Result<String, Miss> {
        let args = [
            "status",
            "--porcelain",
            "--untracked-files=no",
            "--ignore-submodules=all",
        ];
        Ok(read(&self.root, &args)?.line())
    }

    /// 檔案是不是跟那一版一字不差：清單等於那一版，檔案又等於清單（`status` 每行第二個字是空的）。
    /// 不直接比檔案跟那一版（`git diff <版>`）：它會順手改寫你的清單檔，叫它不改，只換過時間的檔就會被當成不一樣。
    fn same_as(&self, commit: &str) -> Result<bool, Miss> {
        let args = ["diff", "--cached", "--quiet", "--no-ext-diff", commit];
        let out = git_in(&self.root, &args, READ)?;
        if out.code == STUCK {
            return Err((Why::GitFailed, said("diff", &out)));
        }
        let changed = self.changed()?;
        let clean = |l: &str| l.as_bytes().get(1) == Some(&b' ');
        Ok(out.code == 0 && changed.lines().all(clean))
    }

    /// 有沒有 python 或 uv 正在跑這份裡的程式：換了檔它會前半用舊版、後半用新版。工作目錄在這份裡、又帶著這份裡的一個檔才算；
    /// 這份底下別的工作樹不算。單一支讀不到（別的帳號、剛結束）跳過，整個列不出來才當成有。
    fn unused(&self, proc: &Path) -> Result<(), Miss> {
        let list = read(&self.root, &["worktree", "list", "--porcelain", "-z"])?;
        let trees: Vec<PathBuf> = (list.nul_split().iter())
            .filter_map(|l| l.strip_prefix(b"worktree "))
            .map(|l| real(Path::new(std::ffi::OsStr::from_bytes(l))))
            // 登記的這份自己、與包住它的那棵（它就是別人底下的工作樹時）不能扣掉。
            .filter(|t| !self.root.starts_with(t))
            .collect();
        let inside =
            |f: &Path| f.starts_with(&self.root) && !trees.iter().any(|t| f.starts_with(t));
        let runs = |dir: &Path| -> Option<String> {
            let name = std::fs::read_to_string(dir.join("comm")).ok()?;
            let name = name.trim_end();
            if !name.starts_with("python") && name != "uv" {
                return None;
            }
            let cwd = dir.join("cwd").canonicalize().ok()?;
            let args = std::fs::read(dir.join("cmdline")).ok()?;
            let ours = |a: &[u8]| {
                let file = cwd.join(std::ffi::OsStr::from_bytes(a)).canonicalize();
                !a.is_empty()
                    && !a.starts_with(b"-")
                    && file.is_ok_and(|f| f.is_file() && inside(&f))
            };
            let hit = inside(&cwd) && args.split(|b| *b == 0).skip(1).any(ours);
            hit.then(|| format!("{name}（{}）", dir.display()))
        };
        let all = std::fs::read_dir(proc)
            .map_err(|e| (Why::Running, format!("{} 列不出來：{e}", proc.display())))?;
        for entry in all.flatten() {
            let name = entry.file_name();
            if !name.as_bytes().iter().all(u8::is_ascii_digit) {
                continue;
            }
            if let Some(who) = runs(&entry.path()) {
                return Err((Why::Running, who));
            }
        }
        Ok(())
    }

    /// 真的往前換到 `to`。寫了小檔才動手；確定沒動到檔或換好了才拿掉。
    fn merge(&self, from: String, to: &str, note: &Note) -> Result<(), Miss> {
        let step = Step {
            from,
            to: to.to_string(),
        };
        note.put(Some(step.clone()))
            .map_err(|e| (Why::GitFailed, e))?;
        let args = [
            "merge",
            "--ff-only",
            "-q",
            "--no-squash",
            "--no-autostash",
            "--no-overwrite-ignore",
            to,
        ];
        let out = git_in(&self.root, &args, MERGE)?;
        // 掃 `/proc` 的時候你自己拉到更新的版本時，HEAD 會在 `to` 後面：一樣算好了。
        if self.within(to, "HEAD")? {
            return note.put(None).map_err(|e| (Why::GitFailed, e));
        }
        let (why, clean) = blame(&out);
        // git 沒明講的看現場。沒動到檔還留著小檔的話，之後你改的會被說成我們換的。
        if clean || self.untouched(&step).unwrap_or(false) {
            note.put(None).map_err(|e| (Why::GitFailed, e))?;
        }
        Err((why, said("merge", &out)))
    }

    /// 現在能不能往前換：動手前與掃完 `/proc` 之後各看一次。`finish` 是上次換到一半、檔案已經全新的那一版。
    fn ready(&self, tip: &str, finish: Option<&str>) -> Result<(), Miss> {
        self.free()?;
        if !self.on_main()? {
            return Err((Why::OffBranch, String::new()));
        }
        if let Some(to) = finish {
            let half = (Why::Half, format!("檔案跟 {to} 不一樣了"));
            return if self.same_as(to)? { Ok(()) } else { Err(half) };
        }
        if !self.within("HEAD", tip)? && !self.within(tip, "HEAD")? {
            return Err((Why::Ahead, String::new()));
        }
        let changed = self.changed()?;
        if !changed.is_empty() {
            let some: Vec<&str> = changed.lines().take(NAMES).map(str::trim).collect();
            return Err((Why::Dirty, some.join("；")));
        }
        // git 自己也會擋，但先查清楚，換到一半失敗時才分得出哪些是我們寫進去的。
        let mine = self.added("HEAD", tip)?;
        if !mine.is_empty() {
            return Err((Why::Covers(mine), String::new()));
        }
        Ok(())
    }
}

/// `merge` 沒做成是為什麼，與 git 有沒有明講還沒動到檔。先信 git 自己說的，認不出來才當成別的。
fn blame(out: &Out) -> (Why, bool) {
    let text = &out.stderr;
    // 同名的檔動手前查過了，這裡只剩一邊是檔、一邊是資料夾的。
    let covers: Vec<String> = [
        "untracked working tree files would be overwritten",
        "would lose untracked files",
    ]
    .iter()
    .filter_map(|head| text.split_once(head))
    .flat_map(|(_, rest)| rest.lines().skip(1).map_while(|l| l.strip_prefix('\t')))
    .map(str::to_string)
    .collect();
    // 鎖被別人拿著、或你剛好也動了同一條分支；沒權限的不是這種，等不到它好。
    let held = text.contains("File exists") || text.contains("but expected");
    if out.code == STUCK {
        (Why::Half, false)
    } else if !covers.is_empty() {
        (Why::Covers(covers), true)
    } else if text.contains("local changes") {
        (Why::Dirty, true)
    } else if text.contains("index.lock': File exists") {
        (Why::GitBusy, true)
    } else if text.contains("cannot lock ref") && held {
        (Why::GitBusy, false)
    } else {
        (Why::GitFailed, false)
    }
}

/// 看一次、能更新就更新。回你的主分支現在有的那一版；`false` 是本來就有了。順序與為什麼見檔頭。
/// `proc` 是 `/proc`（測試換成假的），`note` 是那個小檔，`say` 印一行不影響結果的事。
pub fn once(
    p: &Project,
    proc: &Path,
    note: &Path,
    door: &Door,
    say: &mut dyn FnMut(String),
) -> Result<(String, bool), Miss> {
    let repo = Repo::open(p)?;
    let note = Note {
        file: note,
        project: &p.name,
    };
    let drop_note = |note: &Note| note.put(None).map_err(|e| (Why::GitFailed, e));
    let tip = repo.fetch()?;
    if repo.within(&tip, &format!("refs/heads/{}", p.branch))? {
        drop_note(&note)?;
        return Ok((tip, false));
    }
    let head = repo.head()?;
    let half = note.all().unwrap_or_else(|e| {
        say(format!("{} 讀不懂，當成沒有：{e}", note.file.display()));
        BTreeMap::new()
    });
    let mut finish = None;
    if let Some(step) = half.get(&p.name) {
        let locked = repo.locked();
        if step.from != head || repo.untouched(step)? {
            drop_note(&note)?;
        } else if locked.is_empty() && repo.on_main()? && repo.same_as(&step.to)? {
            finish = Some(step.to.clone());
        } else {
            let lock = if locked.is_empty() {
                String::new()
            } else {
                format!("，{} 在", names(&locked))
            };
            let detail = format!("從 {} 換到 {} 的途中{lock}", step.from, step.to);
            return Err((Why::Half, detail));
        }
    }
    repo.ready(&tip, finish.as_deref())?;
    repo.unused(proc)?;
    repo.ready(&tip, finish.as_deref())?;
    let head = repo.head()?;
    let to = finish.unwrap_or_else(|| tip.clone());
    if !door.enter() {
        return Err((Why::GitBusy, "控制程式正在停下，這次不動".to_string()));
    }
    let done = repo.merge(head, &to, &note);
    door.leave();
    done?;
    if to != tip {
        // 補完上次那一版之後，GitHub 又往前了：接著跟到最新的。小檔已經拿掉，最多再走一次。
        return once(p, proc, note.file, door, say).map(|(at, _)| (at, true));
    }
    Ok((tip, true))
}
