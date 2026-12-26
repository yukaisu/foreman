//! 工作暫停後，做到一半的程式在哪、你怎麼抓回去接著做。點開「暫停」裡一件工作的面板時才算（`web/source.rs` 的 `Live::panel` 叫）。
//!
//! AI 多半是改到一半被停的，那時工作分支上還沒有那些改動。所以把 AI 那份現在的樣子另存成一個提交，放進控制程式那份的
//! `refs/foreman/paused-work`，給你抓的一律是這個記號。只新增物件與這個記號：HEAD、工作分支、清單檔、AI 那份都不動，
//! 拉回本週照舊接著做（`tests/paused_work.rs` 比前後全部記號）。
//!
//! 怎麼算（`look`），照順序：
//! 1. 還沒開好分支 → `None`（卡上什麼都不多）。AI 剛被請下來 → `Stopping`。
//! 2. 專案的測試跑到一半被停：分支、記號一律照跑之前的紀錄，不看現在的。這裡不還原，那是工作接著走時的事（`rerun_mark.rs`）。
//! 3. 在借內容的暫存 repo 裡存 AI 那份的內容，跟上次同步的比，決定要不要多一個提交（`half_done`）。
//! 4. 內容與上一個提交都沒變就沿用上次那個，不重做：重做的編號不同，你把同一行再跑一次會被 git 拒絕。
//! 5. 數有幾個提交還沒推上 GitHub：只看本機記的，不連網。
//!
//! 刻意這樣，改之前先讀：
//! - 記號不用 `fetch <暫存>:<記號>` 寫，分成「只抓物件」與 `pin` 兩步：第二次暫停的半成品不是接在上一次那個後面，記號要能直接換掉
//!   （`pin` 不管前後關係，等於 `+`）；而且專案的測試能把這個記號換成指到工作分支，`fetch` 會順著寫過去，`pin` 不會。
//!   給你貼的那行不加 `+`：蓋掉會弄丟你在編輯器裡已經改的。
//! - 等太久、讀不了、分不出來都回 `Unknown`（寫資料夾在哪與原因），不猜，也不讓卡打不開。
//! - 換新前改名留著的舊份（`j<工作>.kept-*`）不帶。

use crate::backup_work::borrow_repo;
use crate::cmd_job::text::plain;
use crate::engine::program::github::is_ancestor;
use crate::engine::program::workspace::{branch::named_for, rerun_mark, tidy::fetch_cmd};
use crate::store::snap::Snap;
use crate::store::{JobId, Millis, Project, Readable, StoreError};
use crate::workspace::git::{self, Git};
use crate::workspace::merge_tree::{MARKERS, merge_tree};
use crate::workspace::{
    Places, REF_AI_HEAD, REF_AI_TREE, REF_BASE, REF_BRANCH_DONE, REF_MERGING, REF_PAUSED_WORK,
    branch, clear_under, git_dir, head, main_ref, own_config, own_dir, parent_of, parents, pin,
    read_ref, remove_tree, snapshot, tree_of,
};
use foreman_core::decide::Status;
use foreman_core::place::Place;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

/// 打開一張卡最多等多久（含等別的分頁算完）。什麼時候改：大專案常寫「太久沒讀完」時，改成面板先畫好、這一欄另外抓。
const LIMIT: Duration = Duration::from_secs(10);

/// 按〔暫停〕後多久之內當成 AI 還在停：工人被請下來最多 30 秒，多留 10 秒。
const SETTLING: Millis = 40_000;

/// 跑測試之前的紀錄最多讀多大；平常幾 KB。
const NOTE_MAX: u64 = 1024 * 1024;

/// 一個行程同時只算一件：兩個分頁一起打開同一張卡，會搶同一個記號與暫存 repo。
static ONE: Mutex<()> = Mutex::new(());

/// 算出來的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PausedWork {
    Ready(Box<Ready>),
    /// AI 正在停下。
    Stopping,
    /// 看不出來：原因、程式在哪個資料夾。
    Unknown {
        why: String,
        at: PathBuf,
    },
}

/// 抓得回去。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    pub branch: String,
    /// 控制程式那份。
    pub at: PathBuf,
    /// 在你的 repo 裡照貼的那一行。
    pub fetch: String,
    /// 專案有沒有 GitHub（有沒有遠端）。
    pub on_github: bool,
    /// 幾個提交還沒推上 GitHub；沒有遠端、看不出來是 `None`。
    pub unpushed: Option<u64>,
    /// 最後一個提交是暫停時 AI 改到一半的。
    pub unsaved: bool,
    /// 跟主分支的衝突還沒解完的檔。
    pub unsolved: Vec<String>,
    /// 沒帶到的檔（太大、裡面另有 repo、特殊檔）。
    pub left_out: Vec<String>,
    /// AI 那份還有改動沒收進來，在這個資料夾：控制程式那份先往前走了，接上去會把別人的改動倒退。
    pub not_in: Option<PathBuf>,
}

/// 這件要算什麼：跟面板同一次讀資料檔時帶出來，兩次之間按了〔回本週〕才不會各寫各的。
#[derive(Debug, Clone)]
pub struct Asked {
    job: JobId,
    project: Option<Project>,
    /// 做到一半被停下的，什麼時候移到「暫停」。
    halted_at: Option<Millis>,
}

impl Asked {
    /// 不在「暫停」是 `None`。
    pub fn of(s: &Snap, r: &Readable) -> Result<Option<Asked>, StoreError> {
        if r.row.place != Place::Paused {
            return Ok(None);
        }
        let halted = matches!(r.row.job.status, Status::Halted { .. });
        Ok(Some(Asked {
            job: r.row.id,
            project: (s.projects()?.into_iter()).find(|p| p.name == r.row.project),
            halted_at: halted.then_some(r.row.place_since),
        }))
    }
}

/// 面板的 `paused_work`（格式說明「面板的欄位」）。
pub fn shown(places: &Places, asked: &Asked, now: Millis) -> Value {
    let settling = asked.halted_at.is_some_and(|at| now - at < SETTLING);
    let got = match &asked.project {
        Some(p) => read(places, asked.job, p, settling),
        // 沒開過資料夾的（討論、量測）本來就沒有程式。
        None if places.control(asked.job).symlink_metadata().is_err() => None,
        None => Some(PausedWork::Unknown {
            why: "這個專案現在沒有登記".to_string(),
            at: places.control(asked.job),
        }),
    };
    let mut all = json!({
        "state": "ready", "branch": null, "at": null, "fetch": null, "on_github": false, "unpushed": null,
        "unsaved": false, "unsolved": [], "left_out": [], "not_in": null, "why": null,
    });
    match got {
        None => return Value::Null,
        Some(PausedWork::Stopping) => all["state"] = json!("stopping"),
        Some(PausedWork::Unknown { why, at }) => {
            all["state"] = json!("unknown");
            all["why"] = json!(plain(&why));
            all["at"] = json!(at.to_string_lossy());
        }
        Some(PausedWork::Ready(r)) => {
            all["branch"] = json!(r.branch);
            all["at"] = json!(r.at.to_string_lossy());
            all["fetch"] = json!(r.fetch);
            all["on_github"] = json!(r.on_github);
            all["unpushed"] = json!(r.unpushed);
            all["unsaved"] = json!(r.unsaved);
            all["unsolved"] = json!(r.unsolved);
            all["left_out"] = json!(r.left_out);
            all["not_in"] = json!(r.not_in.map(|p| p.to_string_lossy().into_owned()));
        }
    }
    all
}

/// 這件做到一半的程式。`None` 是還沒開好分支（或不改程式的工作）。
pub fn read(places: &Places, job: JobId, project: &Project, settling: bool) -> Option<PausedWork> {
    let control = places.control(job);
    let until = Instant::now() + LIMIT;
    let unknown = |why: String| {
        Some(PausedWork::Unknown {
            why,
            at: control.clone(),
        })
    };
    match control.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => return unknown(e.to_string()),
        Ok(m) if m.is_symlink() => return unknown("這個資料夾變成捷徑了".to_string()),
        Ok(_) => {}
    }
    let Some(_one) = only_one(until) else {
        return unknown("前一張卡還沒讀完，等一下再打開".to_string());
    };
    let one = One {
        job,
        control: &control,
        ai: places.ai(job),
        stand: Stand(control.with_file_name(format!("j{job}.new-paused-{}", std::process::id()))),
        project,
    };
    let got = git::until(until, || one.look(settling));
    // 有的讀法等太久會回「沒有」（見 `git::until`），走資料夾那段也不受它管：過了時間一律不算做成。
    if Instant::now() >= until {
        return unknown(format!("超過 {} 秒還沒讀完", LIMIT.as_secs()));
    }
    got.unwrap_or_else(unknown)
}

fn only_one(until: Instant) -> Option<MutexGuard<'static, ()>> {
    loop {
        match ONE.try_lock() {
            Ok(got) => return Some(got),
            // 上一個算到一半當掉：鎖裡面沒有東西，照用。
            Err(TryLockError::Poisoned(got)) => return Some(got.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() >= until => return None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// 暫存 repo，用完就刪。被砍留下的，收尾會收控制程式那份旁邊 `.new-` 開頭的（`workspace::remove_copies`）。
struct Stand(PathBuf);

impl Drop for Stand {
    fn drop(&mut self) {
        let _ = remove_tree(&self.0);
    }
}

struct One<'a> {
    job: JobId,
    control: &'a Path,
    ai: PathBuf,
    stand: Stand,
    project: &'a Project,
}

/// 分支與記號：平常看現在的，專案的測試跑到一半被停時看跑之前的紀錄。
struct Marks<'a> {
    control: &'a Path,
    noted: Option<BTreeMap<String, String>>,
    branch: Option<String>,
    head: String,
}

impl Marks<'_> {
    fn at(&self, name: &str) -> Result<Option<String>, String> {
        match &self.noted {
            Some(refs) => Ok(refs.get(name).cloned()),
            None => read_ref(self.control, name),
        }
    }
}

/// AI 改到一半的那部分。
struct Half {
    /// 要另存的提交：內容、上一個提交們。`None` 是沒有半成品，給 HEAD 就好。
    save: Option<(String, Vec<String>)>,
    /// 跟主分支的衝突交給 AI 了、還沒收回：當初衝突的檔。
    conflicts: Vec<String>,
    /// 衝突的檔全都跟 HEAD 一樣：分不出是解成這樣、還是檔還沒換過去，一律說還沒解完。
    as_head: bool,
    left_out: Vec<String>,
    not_in: bool,
}

/// 判斷衝突交到了沒要看的：這件的提交與內容、上次同步給 AI 的內容、AI 那份現在的內容、是不是取回到一半。
struct Synced<'a> {
    head: &'a str,
    head_tree: &'a str,
    tree: &'a str,
    now: &'a str,
    cut_short: bool,
}

/// 交給 AI 的衝突。
struct Handed {
    /// 主分支那個提交；沒交到、檔還沒換完的是 `None`，不能說併過。
    main: Option<String>,
    /// 當初衝突的檔。
    files: Vec<String>,
    as_head: bool,
}

impl One<'_> {
    fn look(&self, settling: bool) -> Result<Option<PausedWork>, String> {
        if !git_dir(self.control).is_dir() {
            return Err("裡面沒有 .git".to_string());
        }
        // 專案的測試改得到這份的設定，照被改過的抓，會抓到別處。
        if let Some(file) = own_config::touched(self.control)? {
            return Err(format!("git 設定被改過（{}）", file.display()));
        }
        let marks = self.marks()?;
        let (base, done) = (marks.at(REF_BASE)?, marks.at(REF_BRANCH_DONE)?);
        // 沒有 `branch-done`＝第一次開分支還沒做完，AI 還沒在分支上動過手。
        if done.is_none() {
            return Ok(None);
        }
        if settling {
            return Ok(Some(PausedWork::Stopping));
        }
        if base.is_none() {
            return Err("分支從哪裡開始的記號不見了".to_string());
        }
        // 名字要整個對得上：專案的測試切得到任何 git 收的名字，會進照貼的指令。
        let Some(b) = (marks.branch.clone()).filter(|b| named_for(b, self.job)) else {
            return Err("認不出工作分支是哪一條".to_string());
        };
        own_dir(&self.ai)?;
        if !self.ai.is_dir() {
            return Err(format!("AI 的資料夾 {} 不在", self.ai.display()));
        }
        let stand = &self.stand.0;
        remove_tree(stand)?;
        borrow_repo(self.control, stand)?;
        let half = self.half_done(&marks)?;
        let tip = match &half.save {
            None => marks.head.clone(),
            Some((tree, on)) => match self.same_as_before(tree, on)? {
                Some(before) => before,
                None => self.save(tree, on)?,
            },
        };
        if read_ref(self.control, REF_PAUSED_WORK)?.as_ref() != Some(&tip) {
            clear_under(self.control, REF_PAUSED_WORK)?;
        }
        // 值一樣也寫：記號可能被換成指到別的分支，之後那條往前走，抓到的就不是這個。
        pin(self.control, REF_PAUSED_WORK, &tip)?;
        let unsolved = if half.as_head {
            half.conflicts.iter().map(|f| plain(f)).collect()
        } else {
            self.unsolved(&half.conflicts, &tip)?
        };
        Ok(Some(PausedWork::Ready(Box::new(Ready {
            fetch: fetch_cmd(&self.project.path, self.control, REF_PAUSED_WORK, &b),
            on_github: self.project.remote.is_some(),
            unpushed: self.unpushed(&marks, &b, &tip)?,
            unsaved: half.save.is_some(),
            unsolved,
            left_out: half.left_out,
            not_in: half.not_in.then(|| self.ai.clone()),
            branch: b,
            at: self.control.to_path_buf(),
        }))))
    }

    fn marks(&self) -> Result<Marks<'_>, String> {
        let control = self.control;
        let Some(note) = rerun_mark::noted(control, NOTE_MAX)? else {
            return Ok(Marks {
                control,
                noted: None,
                branch: branch(control)?,
                head: head(control)?,
            });
        };
        let Some((head, refs)) = note.was else {
            return Err("檢查跑到一半被停過，開始前留的紀錄讀不懂".to_string());
        };
        // 「上次取回到哪」換過：分不出是測試動的還是後來又做了一輪，不猜（同 `rerun_mark.rs` 的 `stale`）。
        let now = read_ref(control, REF_AI_HEAD)?;
        if now.is_some() && now.as_ref() != refs.get(REF_AI_HEAD) {
            return Err("檢查跑到一半被停過，分不出哪一版是這件的".to_string());
        }
        Ok(Marks {
            control,
            noted: Some(refs),
            branch: note.branch,
            head,
        })
    }

    /// AI 那份跟 HEAD 差在哪、要不要另存。
    fn half_done(&self, marks: &Marks) -> Result<Half, String> {
        let stand = &self.stand.0;
        let head = &marks.head;
        let head_tree = tree_of(stand, head)?;
        let from = marks.at(REF_AI_TREE)?.unwrap_or_else(|| head_tree.clone());
        let snap = snapshot(stand, &self.ai, &from)?;
        let ai_head = marks.at(REF_AI_HEAD)?.filter(|h| h != head);
        // 取回存好提交、分支還沒推進就被停：AI 那份跟上次同步的一樣，分支上卻還沒有。
        let cut_short = match &ai_head {
            Some(h) => parent_of(stand, h)?.as_ref() == Some(head),
            None => false,
        };
        let merging = match marks.at(REF_MERGING)? {
            Some(m) if !is_ancestor(stand, &m, head)? => {
                let was = Synced {
                    head,
                    head_tree: &head_tree,
                    tree: &from,
                    now: &snap.tree,
                    cut_short,
                };
                Some(self.handed(m, &was)?)
            }
            _ => None,
        };
        let mut half = Half {
            save: None,
            conflicts: Vec::new(),
            as_head: false,
            left_out: snap.stuck.iter().map(|s| plain(&s.say())).collect(),
            not_in: false,
        };
        // 控制程式那份先往前走了、AI 那份沒跟上。內容相同的（只是壓成一個、換了編號）不算。
        if let Some(h) = ai_head.filter(|_| !cut_short)
            && tree_of(stand, &h)? != head_tree
        {
            // 分支被退回去的（`ai-head` 接在 HEAD 後面）：AI 沒再改，少掉的那幾輪也只剩它那份有。
            half.not_in =
                snap.tree != head_tree && (snap.tree != from || is_ancestor(stand, head, &h)?);
            return Ok(half);
        }
        let changed = snap.tree != head_tree && (snap.tree != from || cut_short);
        // 衝突交給 AI 之後，就算它還沒動手、或解成跟 HEAD 一樣，也要另存：只給 HEAD 會漏掉主分支併過這件事與衝突記號。
        if changed || merging.as_ref().is_some_and(|h| h.main.is_some()) {
            let mut on = vec![head.clone()];
            if let Some(handed) = merging {
                on.extend(handed.main);
                half.conflicts = handed.files;
                half.as_head = handed.as_head;
            }
            half.save = Some((snap.tree, on));
        }
        Ok(half)
    }

    /// 衝突真的交給 AI 了嗎。記號先記、檔後換，中間被停或之後 AI 那份換新過，AI 那份就沒有主分支的改動；那時還說
    /// 「併過主分支」，你之後再併，git 會說早就併過，主分支的改動就不見了。
    fn handed(&self, m: String, was: &Synced) -> Result<Handed, String> {
        // 在控制程式那份算，跟交給 AI 的那幾格同一個地方：git 會讀資料夾裡的 `.gitattributes`，暫存 repo 裡沒有。只多出物件。
        let merged = merge_tree(self.control, was.head, &m)?;
        let mut handed = Handed {
            main: Some(m),
            files: merged.text,
            as_head: false,
        };
        // 取回到一半的，AI 已經交回來、`ai-tree` 是解完的樣子。
        if was.cut_short {
            return Ok(handed);
        }
        if was.tree != merged.tree {
            handed.main = None;
            return Ok(handed);
        }
        let done = self.differ(was.head_tree, was.now)?;
        // 換到一半的檔，不是 HEAD 的內容就是合起來的內容。有一個兩邊都不像，就是 AI 動過手、檔早就換完了；
        // 這時跟 HEAD 一樣的檔是它改回來的，要算併過，不然你再併時 git 會把它放回來的檔刪掉。
        let not_merged = self.differ(&merged.tree, was.now)?;
        if done.iter().any(|f| not_merged.contains(f)) {
            return Ok(handed);
        }
        // 合起來該變、AI 那份卻還跟 HEAD 一樣的檔。
        let mut same = self.differ(was.head_tree, &merged.tree)?;
        same.retain(|f| !done.contains(f));
        let conflict = |f: &Vec<u8>| handed.files.iter().any(|t| t.as_bytes() == f);
        let conflicts = same.iter().filter(|f| conflict(f)).count();
        // 不衝突的檔沒換過來、或衝突的檔只換了一部分：檔還沒換完，不算併過。
        if conflicts < same.len() || (conflicts > 0 && conflicts < handed.files.len()) {
            handed.main = None;
        } else {
            handed.as_head = conflicts > 0;
        }
        Ok(handed)
    }

    /// 兩份內容不一樣的檔。
    fn differ(&self, a: &str, b: &str) -> Result<Vec<Vec<u8>>, String> {
        let out = Git::local(&self.stand.0)
            .args(["diff-tree", "-r", "-z", "--name-only", a, b])
            .run()?;
        Ok(out.nul_split().iter().map(|f| f.to_vec()).collect())
    }

    /// 上次放的那個，內容與上一個提交都一樣就沿用。
    fn same_as_before(&self, tree: &str, on: &[String]) -> Result<Option<String>, String> {
        let stand = &self.stand.0;
        let name = format!("{REF_PAUSED_WORK}^{{commit}}");
        let Some(before) = read_ref(self.control, &name)? else {
            return Ok(None);
        };
        let same = tree_of(stand, &before)? == tree && parents(stand, &before)? == on;
        Ok(same.then_some(before))
    }

    /// 存成提交，抓進控制程式那份（還沒有記號指著，叫的一方接著 `pin`）。
    fn save(&self, tree: &str, on: &[String]) -> Result<String, String> {
        const TIP: &str = "refs/heads/paused";
        let stand = &self.stand.0;
        let commit = Git::local(stand)
            .args(["commit-tree", tree])
            .args(on.iter().flat_map(|p| ["-p", p]))
            .args(["-m", "暫停時 AI 改到一半的"])
            .signed_as(Path::new(&self.project.path))
            .run()?
            .line();
        pin(stand, TIP, &commit)?;
        Git::local(self.control)
            .args(["fetch", "-q", "--no-tags", "--no-write-fetch-head"])
            .arg("--no-recurse-submodules")
            .arg(stand)
            .arg(TIP)
            .run()?;
        Ok(commit)
    }

    /// 當初衝突的檔裡，`tip` 那一版還有衝突記號的。不讀 AI 的資料夾：那邊的檔被換成管道時會一直等。
    fn unsolved(&self, files: &[String], tip: &str) -> Result<Vec<String>, String> {
        let stand = &self.stand.0;
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let marks = MARKERS.iter().flat_map(|m| ["-e".into(), format!("^{m}")]);
        let out = Git::local(stand)
            .args(["grep", "-l", "-z"])
            .args(marks)
            .args([tip, "--"])
            .args(files)
            .output()?;
        // 結束碼 1 是一個都沒找到。
        if !matches!(out.code, 0 | 1) {
            return Err(format!("找不了衝突記號：{}", out.stderr.trim()));
        }
        let start = format!("{tip}:");
        Ok((out.nul_split().iter())
            .map(|row| String::from_utf8_lossy(row).into_owned())
            .map(|row| plain(row.strip_prefix(&start).unwrap_or(&row)))
            .collect())
    }

    /// `tip` 有幾個提交，本機看到的主分支與遠端同名分支上都沒有。
    fn unpushed(&self, marks: &Marks, b: &str, tip: &str) -> Result<Option<u64>, String> {
        // 測試跑到一半被停時，遠端分支的記號可能被它動過，紀錄裡又沒有：不能說都推上去了。
        if self.project.remote.is_none() || marks.noted.is_some() {
            return Ok(None);
        }
        let Some(main) = marks.at(&main_ref(&self.project.branch))? else {
            return Ok(None);
        };
        let pushed = marks.at(&main_ref(b))?;
        let count = Git::local(&self.stand.0)
            .args(["rev-list", "--count", tip, "--not", &main])
            .args(pushed)
            .run()?
            .line();
        (count.parse().map(Some)).map_err(|_| format!("提交數看不懂：{count}"))
    }
}
