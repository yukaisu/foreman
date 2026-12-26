//! 把備份裡還沒推的改動放回每件工作的兩份資料夾（`foreman backup put-back`）。備份那頭怎麼留見 `backup_work.rs`。
//!
//! 先用同一份備份做完 README〈換回備份〉、還沒開過控制程式才做；對不上就什麼都不寫（`fits`）。整段拿著資料檔的鎖，控制程式開不起來。
//! 資料檔只讀：備份的那份抄到旁邊的暫放資料夾、升到這一版的結構再比（改版檔會把 `version` 加一，不升的話每件都對不上）。
//!
//! 一件怎麼做（`one`）：全部做在暫名 `j<工作>.new-putback`，做好才換名。**控制程式那份最後換**：它在＝這件放好了。
//! 先換它的話，砍在中間會漏掉 AI 的改動，重跑又被當成已經在。被砍後重跑會把已經換上的 AI 那份改名留著，多一份一樣的，不丟東西。
//!
//! 結果分兩種：「放不回來，要收掉」＝再跑也一樣；「這次沒放成」＝修好再跑可能就好。拿不準的一律算後者：叫人收掉就救不回來了。
//! 只有抓主分支會自己再試（`Git::remote`，共三次、約 25 秒）；同一個遠端連不上過，後面的件不再等。沒有對外的寫入，整個指令可以重跑。
//!
//! 刻意不處理：
//! - 舊份（`.kept-`）放回後沒有自己的 `.git`：收尾改用工作分支的起點當上一顆，內容不會丟。
//! - AI 在自己那份 `.git` 裡的提交紀錄與 `git stash`：備份就沒留。
//! - 剛放好就停電：檔可能只寫一半，卻會被當成已經在。刪掉那件的兩份資料夾再跑一次，備份還在。
//! - 放回後 GitHub 上那條分支比備份新：控制程式照原本的規矩收進來或停下說明，不蓋。
//! - 同一格裡 AI 還在改時做的兩份備份分不出來：放回的是同一格較早的內容，接著做不會錯。
//! - 還原後漏收、GitHub 上已經合併的：照備份那時的樣子放回。README 叫人先收。

use crate::backup::{self, Kept, Note, pump};
use crate::backup_work::{self, JobNote, LONG, LeftOut, MOST_FILES, Only, file_names};
use crate::cmd_job::{clock, shell_word};
use crate::cmd_run::work_dir;
use crate::engine::program::github::push::remote_head;
use crate::engine::program::workspace::{open::fetch_main, rerun_mark};
use crate::store::read::{self, CopyError, PutBackJob, PutBackProject, Reader, jobs_for_put_back};
use crate::store::writer::{self, Writer, take_lock};
use crate::store::{JobId, StoreError, aside};
use crate::worker::run::now_ms;
use crate::worker::watch::owned_by;
use crate::workspace::git::Git;
use crate::workspace::{
    Places, REF_AI_HEAD, REF_AI_TREE, ensure_excluded, git_dir, main_ref, own_dir, pour,
    remove_prefixed, remove_tree, renew_ai,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// 做到一半的暫名接在 `j<工作>` 後面；`.new-` 開頭的收尾本來就會清。
const TMP: &str = ".new-putback";

/// 打包檔的記號先放這裡，做完刪掉。
const UNPACKED: &str = "refs/unpacked/";

pub struct Order<'a> {
    /// 哪一份備份（裡面有 `backup.json` 的那個資料夾）。
    pub from: &'a Path,
    pub db: &'a Path,
}

/// 各幾件。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Done {
    pub back: u32,
    /// 本來就在、收掉了、沒有這件、備份時就已經結束又放不回來。
    pub no_need: u32,
    pub never: u32,
    pub not_now: u32,
    /// 備份時列不出有哪些工作：這份沒有東西可放。
    pub unlisted: bool,
}

impl Done {
    pub fn all(&self) -> bool {
        !self.unlisted && self.never == 0 && self.not_now == 0
    }
}

/// 整個沒做。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// 給錯備份、資料檔對不上：什麼都沒寫。
    BadInput(String),
    /// 控制程式開著：什麼都沒寫。
    Busy(String),
    /// 讀寫檔出錯。
    NotMade(String),
}

/// 每個換名步驟前後叫一次，回錯就在那裡停下、不收拾。正式的什麼都不做；測試拿它演被砍。
pub type Mark<'a> = &'a mut dyn FnMut(JobId, &str) -> Result<(), String>;

pub fn put_back(order: &Order, say: &mut dyn FnMut(&str)) -> Result<Done, Refused> {
    put_back_with(order, say, &mut |_, _| Ok(()))
}

pub fn put_back_with(
    order: &Order,
    say: &mut dyn FnMut(&str),
    mark: Mark,
) -> Result<Done, Refused> {
    // git 在別的資料夾裡跑，相對路徑會指到別處。
    let whole = |path: &Path| {
        std::path::absolute(path).map_err(|e| Refused::BadInput(format!("{}：{e}", path.display())))
    };
    let (from, db) = (whole(order.from)?, whole(order.db)?);
    let order = &Order {
        from: &from,
        db: &db,
    };
    let note = backup::read_note(order.from).map_err(Refused::BadInput)?;
    if let Some(why) = &note.unlisted {
        say(&format!(
            "備份時列不出有哪些工作的程式碼，這份沒有東西可放（{why}）。換前一份備份，從 README〈換回備份〉重做"
        ));
        return Ok(Done {
            unlisted: true,
            ..Done::default()
        });
    }
    // 先看在不在：不在時拿鎖會留下鎖檔。
    if !order.db.is_file() {
        return Err(Refused::BadInput(format!(
            "資料檔不在：{}。先照 README〈換回備份〉做完",
            order.db.display()
        )));
    }
    let _lock = take_lock(order.db).map_err(|e| match e {
        StoreError::Locked { .. } => {
            Refused::Busy("控制程式還開著，先做 README〈先停下來〉".to_string())
        }
        e => Refused::NotMade(e.to_string()),
    })?;
    let (old, now) = both(order)?;
    fits(&old, &now).map_err(Refused::BadInput)?;

    let mut run = Run {
        from: order.from,
        places: Places::beside_work(&work_dir(order.db)),
        note: &note,
        old: &old,
        now: &now,
        unreachable: BTreeMap::new(),
        say,
        mark,
    };
    let mut done = Done::default();
    for id in jobs_of(&note) {
        match run.job(id) {
            Ok(End::Back(what)) => {
                done.back += 1;
                (run.say)(&format!("第 {id} 件放回去了{what}"));
            }
            Ok(End::NoNeed(why)) => {
                done.no_need += 1;
                (run.say)(&format!("第 {id} 件{why}"));
            }
            // 備份時就已經結束的沒得再收，也沒有要接著做的：只說沒放回什麼。
            Err(Fail::Never(why, first)) if now.get(&id).is_some_and(finished) => {
                done.no_need += 1;
                let first = first.map_or(String::new(), |f| {
                    format!("。還要它的話，開控制程式之前先{f}")
                });
                (run.say)(&format!(
                    "第 {id} 件備份時就已經結束了，不用收；沒放回：{why}{first}"
                ));
            }
            Err(Fail::Never(why, first)) => {
                done.never += 1;
                let first = first.map_or(String::new(), |f| format!("。收掉之前，先{f}"));
                (run.say)(&format!("第 {id} 件放不回來，要收掉：{why}{first}"));
            }
            Err(Fail::NotNow(why)) => {
                done.not_now += 1;
                (run.say)(&format!("第 {id} 件這次沒放成，修好再跑一次：{why}"));
            }
            Err(Fail::Killed(why)) => return Err(Refused::NotMade(why)),
        }
    }
    (run.say)(&format!(
        "放回還沒推的改動：放回 {} 件、不用放 {} 件、放不回來 {} 件、這次沒放成 {} 件",
        done.back, done.no_need, done.never, done.not_now
    ));
    Ok(done)
}

type Jobs = BTreeMap<JobId, PutBackJob>;

/// 備份那時的與現在的每一件工作。
fn both(order: &Order) -> Result<(Jobs, Jobs), Refused> {
    match Reader::open(order.db) {
        Ok(_) => {}
        Err(e @ StoreError::NotCurrent { .. }) => {
            return Err(Refused::BadInput(format!(
                "{e}。先跑一次 foreman job list --db {}，再跑這個",
                shell_word(&order.db.to_string_lossy())
            )));
        }
        Err(e) => return Err(Refused::BadInput(e.to_string())),
    }
    let dir = writer::beside(order.db, ".putback");
    let _lock = aside::lock(&dir, "putback.lock", "放回").map_err(Refused::NotMade)?;
    aside::clear(&dir).map_err(Refused::NotMade)?;
    let copy = dir.join(aside::COPY);
    let read = || {
        read::copy_to(&order.from.join("foreman.db"), &copy).map_err(|e| match e {
            CopyError::Source(e) | CopyError::Damaged(e) => {
                Refused::BadInput(format!("備份裡的資料檔讀不了：{e}"))
            }
            CopyError::Copy(e) => Refused::NotMade(format!("副本寫不出來：{e}")),
        })?;
        // 開一次寫入的那支就會升到這一版。
        match Writer::open(&copy, clock()) {
            Ok(w) => drop(w),
            Err(e @ StoreError::TooNew { .. }) => return Err(Refused::BadInput(e.to_string())),
            Err(e) => return Err(Refused::NotMade(format!("備份的資料檔升級不了：{e}"))),
        }
        let jobs = |db: &Path| jobs_for_put_back(db).map_err(|e| Refused::NotMade(e.to_string()));
        Ok((jobs(&copy)?, jobs(order.db)?))
    };
    let got = read();
    let cleared = aside::clear(&dir).map_err(Refused::NotMade);
    let got = got?;
    cleared.map(|()| got)
}

/// 現在的資料檔是不是剛從這份備份換回來的。唯一准的不同是使用者後來收掉了幾件。
/// 還沒結束的每一件都要看，不只這次要放的：有的在備份時還沒開程式碼資料夾，只看要放的會漏。
/// `version` 每走一格加一，收掉一件只加它自己的，所以沒有例外。
fn fits(old: &Jobs, now: &Jobs) -> Result<(), String> {
    let again = "從 README〈換回備份〉用同一份備份重做，再跑這個";
    let list = |ids: Vec<JobId>| {
        let shown: Vec<String> = ids
            .iter()
            .take(10)
            .map(|id| format!("第 {id} 件"))
            .collect();
        let more = if ids.len() > 10 { "…" } else { "" };
        format!("{}{more}", shown.join("、"))
    };
    let other: Vec<JobId> = (old.iter())
        .filter(|(id, o)| now.get(id).is_none_or(|n| n.created_at != o.created_at))
        .map(|(id, _)| *id)
        .collect();
    if !other.is_empty() {
        return Err(format!(
            "資料檔不是從這份備份換回來的（{}對不上），什麼都沒放。{again}",
            list(other)
        ));
    }
    let open = || now.iter().filter(|(_, n)| !finished(n));
    let new: Vec<JobId> = open()
        .filter(|(id, n)| !old.contains_key(id) && !n.probe)
        .map(|(id, _)| *id)
        .collect();
    if !new.is_empty() {
        return Err(format!(
            "{}不在這份備份裡，什麼都沒放。兩種可能：給了比較舊的備份，要換成〈換回備份〉用的那一份；或換回之後你自己又開了新工作，先收掉它再跑",
            list(new)
        ));
    }
    let moved: Vec<JobId> = open()
        .filter(|(id, n)| old.get(id).is_some_and(|o| o.version != n.version))
        .map(|(id, _)| *id)
        .collect();
    if !moved.is_empty() {
        return Err(format!(
            "{}的進度跟這份備份不一樣，什麼都沒放。給錯了備份，或換回之後控制程式開過了。{again}",
            list(moved)
        ));
    }
    Ok(())
}

fn finished(job: &PutBackJob) -> bool {
    job.done || job.cancelled
}

/// 備份提到的每一件，編號小的先。
fn jobs_of(note: &Note) -> BTreeSet<JobId> {
    let repo = |name: &String| {
        let id: JobId = name.strip_prefix('j')?.parse().ok()?;
        (*name == format!("j{id}")).then_some(id)
    };
    (note.repos.iter().filter_map(repo))
        .chain(note.unpushed.iter().map(|k| k.job))
        .chain(note.left_out.iter().map(|l| l.job))
        .chain(note.on_github.iter().map(|o| o.job))
        .collect()
}

enum End {
    /// 後面接的字（哪條分支、少了什麼）。
    Back(String),
    NoNeed(String),
}

enum Fail {
    /// 為什麼、還能先試什麼（接在「先」後面）。要不要收由印的那裡講：已經結束的沒得收。
    Never(String, Option<&'static str>),
    NotNow(String),
    /// `mark` 叫停。
    Killed(String),
}

/// 讀寫檔、git 的錯都當成修好再跑可能就好。
impl From<String> for Fail {
    fn from(why: String) -> Fail {
        Fail::NotNow(why)
    }
}

struct Run<'a> {
    from: &'a Path,
    places: Places,
    note: &'a Note,
    old: &'a Jobs,
    now: &'a Jobs,
    /// 連不上的遠端 → 原因。
    unreachable: BTreeMap<String, String>,
    say: &'a mut dyn FnMut(&str),
    mark: Mark<'a>,
}

impl Run<'_> {
    fn job(&mut self, id: JobId) -> Result<End, Fail> {
        // 動第一件之前對過了：備份裡有的，現在一定也有。
        let (Some(_), Some(now)) = (self.old.get(&id), self.now.get(&id)) else {
            return Ok(End::NoNeed(
                "備份途中才新開，這份備份沒有它，不用放".to_string(),
            ));
        };
        if let Some(why) = self.closed_since(id) {
            return Ok(End::NoNeed(why));
        }
        let control = self.places.control(id);
        match control.symlink_metadata() {
            Ok(_) => return Ok(End::NoNeed("的資料夾還在，沒動".to_string())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(Fail::NotNow(format!("{}：{e}", control.display()))),
        }
        let Some(kept) = self.note.unpushed.iter().find(|k| k.job == id) else {
            return Err(Fail::Never(self.why_not_kept(id), None));
        };
        if !owned_by(&self.places.work, id, now.created_at)? {
            return Err(Fail::NotNow(format!(
                "歸屬記號 {} 不在或不是這件的，先做 README〈放回對話編號〉",
                self.places.work.join(format!("j{id}.owner")).display()
            )));
        }
        let about = self.about(kept)?;
        let project = now
            .project
            .as_ref()
            .ok_or_else(|| Fail::NotNow("專案沒登記，用 foreman project set 登記".to_string()))?;
        own_dir(&self.places.ai(id))?;

        self.clean(id)?;
        let made = self.one(id, &about, project);
        if !matches!(made, Err(Fail::Killed(_))) {
            let cleaned = self.clean(id);
            // 已經放好的，暫名清不掉不算沒放成：控制程式收尾時會再清。
            if let (Ok(()), Err(why)) = (&made, cleaned) {
                (self.say)(&format!("第 {id} 件的暫存{why}"));
            }
        }
        made?;
        let branch = (about.branch.as_deref()).map(|b| b.strip_prefix("refs/heads/").unwrap_or(b));
        let mut what = branch.map_or("（沒切在分支上）".to_string(), |b| {
            format!("（分支 {b}）")
        });
        let less: Vec<String> = self
            .left(id)
            .filter(|l| l.only != Only::NoEntries)
            .map(|l| format!("{}：{}", l.less(), l.why(MOST_FILES, LONG)))
            .collect();
        if !less.is_empty() {
            what += &format!("，但{}", less.join("；"));
        }
        Ok(End::Back(what))
    }

    /// 還原之後才收掉或做完的（連同它上面的大工作）。備份時就收掉、還沒收完的照放，不然它沒推的會不見。
    /// 子工作要等控制程式開起來才跟著大工作收，所以往上找：放了會把舊的半成品推上去。
    /// 找到備份時就結束的那層為止：它底下的本來就排著收尾，跟更上面的後來怎樣無關。
    fn closed_since(&self, id: JobId) -> Option<String> {
        let mut at = id;
        loop {
            let (old, now) = (self.old.get(&at)?, self.now.get(&at)?);
            if finished(old) {
                return None;
            }
            if finished(now) {
                return Some(match (at == id, now.done) {
                    (true, true) => "已經做完了，不用放".to_string(),
                    (true, false) => "你在還原後收掉了，不用放".to_string(),
                    (false, true) => format!("的大工作（第 {at} 件）已經做完了，不用放"),
                    (false, false) => {
                        format!("的大工作（第 {at} 件）你在還原後收掉了，不用放")
                    }
                });
            }
            // 大工作的編號一定比較小（資料檔守著），走得完。
            at = now.parent?;
        }
    }

    fn left(&self, id: JobId) -> impl Iterator<Item = &LeftOut> {
        self.note.left_out.iter().filter(move |l| l.job == id)
    }

    fn why_not_kept(&self, id: JobId) -> String {
        if let Some(left) = self.left(id).next() {
            return format!("{}，備份時就沒留", left.why(MOST_FILES, LONG));
        }
        match self.note.on_github.iter().find(|o| o.job == id) {
            Some(on) => format!("備份時沒另外留，改動都在 GitHub 的分支 {} 上", on.branch),
            None => "這份備份沒留到它".to_string(),
        }
    }

    /// 查過兩個檔沒壞，讀說明檔。
    fn about(&self, kept: &Kept) -> Result<JobNote, Fail> {
        let dir = self.from.join("unpushed");
        let [bundle, about] = file_names(kept.job).map(|name| dir.join(name));
        for (file, want) in [(&bundle, &kept.bundle_sha256), (&about, &kept.note_sha256)] {
            // 不一樣再讀一次：硬碟偶爾讀錯。
            if sha(file)?.as_ref() != Some(want) && sha(file)?.as_ref() != Some(want) {
                return Err(self.broken(file));
            }
        }
        let text = std::fs::read(&about).map_err(|e| format!("{}：{e}", about.display()))?;
        let raw: serde_json::Value =
            serde_json::from_slice(&text).map_err(|_| self.broken(&about))?;
        if raw["format"] != backup_work::FORMAT {
            return Err(Fail::NotNow(
                "它的備份格式這一版的 foreman 不認得，換新版的 foreman".to_string(),
            ));
        }
        let note: JobNote = serde_json::from_value(raw).map_err(|_| self.broken(&about))?;
        if note.job != kept.job {
            return Err(self.broken(&about));
        }
        Ok(note)
    }

    /// 備份的檔壞了或不見。連 `backup.json` 都讀不到的是硬碟被拔掉，不是這件壞了。
    fn broken(&self, file: &Path) -> Fail {
        if let Err(why) = backup::read_note(self.from) {
            return Fail::NotNow(format!("備份讀不到了，那顆硬碟可能沒接上（{why}）"));
        }
        Fail::Never(
            format!("備份裡的 {} 壞了或不見", file.display()),
            Some("試前一份備份：從 README〈換回備份〉重做"),
        )
    }

    /// 清掉這件做到一半的（上次被砍的、這次失敗的）。
    fn clean(&self, id: JobId) -> Result<(), String> {
        for dir in [&self.places.work, &self.places.repos] {
            remove_prefixed(dir, &dir.join(format!("j{id}{TMP}")))?;
        }
        Ok(())
    }

    fn mark(&mut self, id: JobId, at: &str) -> Result<(), Fail> {
        (self.mark)(id, at).map_err(Fail::Killed)
    }

    fn one(&mut self, id: JobId, about: &JobNote, project: &PutBackProject) -> Result<(), Fail> {
        for dir in [&self.places.work, &self.places.repos] {
            std::fs::create_dir_all(dir).map_err(|e| format!("建不了 {}：{e}", dir.display()))?;
        }
        let name = format!("j{id}{TMP}");
        let control = self.places.repos.join(&name);
        let ai = self.places.work.join(&name);
        let git = |args: &[&str]| Git::local(&control).args(args).run();

        // 1. 空的 repo、主分支。
        Git::local(&self.places.repos)
            .args(["init", "-q", "--template="])
            .arg(&control)
            .run()?;
        let origin = project.remote.as_deref().unwrap_or(&project.path);
        git(&["remote", "add", "--", "origin", origin])?;
        for (key, value) in [
            ("user.name", &about.user_name),
            ("user.email", &about.user_email),
        ] {
            if let Some(value) = value {
                git(&["config", key, value])?;
            }
        }
        if let Some(text) = &about.exclude {
            let info = git_dir(&control).join("info");
            std::fs::create_dir_all(&info)
                .and_then(|()| std::fs::write(info.join("exclude"), text))
                .map_err(|e| format!("寫不進 {}：{e}", info.display()))?;
        }
        ensure_excluded(&git_dir(&control))?;
        self.main(id, &control, project)?;

        // 2. 打包檔接在主分支那顆後面：那顆不在就接不上。
        let then = self.old.get(&id).and_then(|o| o.project.as_ref());
        if let Some(at) = &about.main_at {
            let there = Git::local(&control).args(["cat-file", "-e", at]).output()?;
            match there.code {
                0 => {}
                // 這三種修得好，不能叫人收掉。
                1 if about.main != project.branch => {
                    return Err(Fail::NotNow(format!(
                        "登記的主分支 {} 上沒有備份那時的那一版（那時的主分支是 {}），看是不是登記錯了，用 foreman project set 改",
                        project.branch, about.main
                    )));
                }
                1 if project.remote.is_none() => {
                    return Err(Fail::NotNow(format!(
                        "你電腦上的 repo（{}）的主分支 {} 沒有備份那時的那一版，先把它更新到那之後",
                        project.path, project.branch
                    )));
                }
                1 if then.is_some_and(|p| p.remote != project.remote) => {
                    return Err(Fail::NotNow(format!(
                        "登記的遠端跟備份那時不同，{} 的主分支 {} 上沒有那時的那一版，看是不是登記錯了、或它還沒更新",
                        project.remote.as_ref().unwrap_or(&project.path),
                        project.branch
                    )));
                }
                1 => {
                    return Err(Fail::Never(
                        format!(
                            "主分支 {} 上已經沒有備份那時的那一版，多半是歷史被整個換掉",
                            project.branch
                        ),
                        None,
                    ));
                }
                _ => return Err(Fail::NotNow(there.stderr)),
            }
        }
        let [bundle, _] = file_names(id).map(|name| self.from.join("unpushed").join(name));
        Git::local(&control)
            .args(["fetch", "-q", "--no-tags", "--no-write-fetch-head"])
            .arg(&bundle)
            .arg(format!("refs/*:{UNPACKED}*"))
            .run()?;

        // 3. 分支、切在哪、檔。
        let refs = |ours: bool| {
            (about.refs.iter())
                .filter(move |r| r.name.starts_with("refs/foreman/") == ours)
                .map(|r| ref_line("update", &r.name, &r.id))
                .collect::<String>()
        };
        let mut lines = refs(false);
        // 主分支登記改了名字的：抓的是新的那條，不把舊名字放回去。
        if let Some(at) = about
            .main_at
            .as_ref()
            .filter(|_| about.main == project.branch)
        {
            lines += &ref_line("update", &main_ref(&about.main), at);
        }
        update_refs(&control, lines)?;
        match &about.branch {
            Some(branch) => git(&["symbolic-ref", "HEAD", branch])?,
            None => git(&["update-ref", "--no-deref", "HEAD", &about.head])?,
        };
        git(&["reset", "-q", "--hard", &about.head])?;

        // 4. AI 那份。沒留到的照上次同步的內容：之後取回才不會多出假的改動。
        renew_ai(&control, &ai, "putback", false, &mut |_| Ok(()))?;
        let synced = about.refs.iter().find(|r| r.name == REF_AI_TREE);
        let tree = (about.ai.as_ref().map(|t| &t.tree)).or(synced.map(|r| &r.id));
        if let Some(tree) = tree {
            pour(&control, &ai, Some(&about.head), tree)?;
        }

        // 5. 舊份：（暫名, 正式名）。
        let mut olds: Vec<(PathBuf, PathBuf)> = Vec::new();
        for old in &about.kept {
            // 名字會拿來當路徑，只認自己取的那種。
            let number = old.name.strip_prefix(&format!("j{id}.kept-"));
            let Some(number) =
                number.filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            else {
                (self.say)(&format!(
                    "第 {id} 件有一份舊份的名字不對，沒放：{:?}",
                    old.name
                ));
                continue;
            };
            let to = self.places.work.join(&old.name);
            if to.symlink_metadata().is_ok() {
                continue;
            }
            let tmp = self.places.work.join(format!("{name}-kept-{number}"));
            std::fs::create_dir(&tmp).map_err(|e| format!("建不了 {}：{e}", tmp.display()))?;
            pour(&control, &tmp, None, &old.tree)?;
            olds.push((tmp, to));
        }

        // 6. foreman 自己的記號：一定在第 4 步之後，換新 AI 那份會改掉其中兩個。
        let mut lines = refs(true);
        for own in [REF_AI_HEAD, REF_AI_TREE] {
            if !about.refs.iter().any(|r| r.name == own) {
                lines += &ref_line("delete", own, "");
            }
        }
        let unpacked = git(&["for-each-ref", "--format=delete %(refname)", UNPACKED])?;
        lines += &String::from_utf8_lossy(&unpacked.stdout);
        update_refs(&control, lines)?;
        if let Some(text) = &about.rerun {
            let at = git_dir(&control).join(rerun_mark::RERUN_FILE);
            std::fs::write(&at, text).map_err(|e| format!("寫不進 {}：{e}", at.display()))?;
        }
        let note_tmp = rerun_mark::note_of(&control);
        if let Some(text) = &about.checking {
            std::fs::write(&note_tmp, text)
                .map_err(|e| format!("寫不進 {}：{e}", note_tmp.display()))?;
        }

        // 7. 換名（順序見檔頭）。
        self.mark(id, "ready")?;
        for (tmp, to) in &olds {
            rename(tmp, to)?;
            self.mark(id, "kept")?;
        }
        self.move_old_ai(id)?;
        self.mark(id, "ai-aside")?;
        rename(&ai, &self.places.ai(id))?;
        self.mark(id, "ai")?;
        let place = self.places.control(id);
        let note = rerun_mark::note_of(&place);
        if about.checking.is_some() {
            rename(&note_tmp, &note)?;
        } else {
            remove_tree(&note)?;
        }
        self.mark(id, "checking")?;
        rename(&control, &place)?;
        self.mark(id, "control")
    }

    /// 控制程式那份不見、AI 那份還在：可能比備份新，改名留著。空的（派工前先建好的）刪掉。
    fn move_old_ai(&mut self, id: JobId) -> Result<(), Fail> {
        let ai = self.places.ai(id);
        let mut inside = match std::fs::read_dir(&ai) {
            Ok(inside) => inside,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(Fail::NotNow(format!("讀不了 {}：{e}", ai.display()))),
        };
        if inside.next().is_none() {
            return Ok(std::fs::remove_dir(&ai).map_err(|e| format!("{}：{e}", ai.display()))?);
        }
        let mut at = now_ms();
        let to = loop {
            let to = self.places.work.join(format!("j{id}.kept-{at}"));
            if to.symlink_metadata().is_err() {
                break to;
            }
            at += 1;
        };
        rename(&ai, &to)?;
        (self.say)(&format!(
            "第 {id} 件原本的 AI 資料夾改名留在 {}",
            to.display()
        ));
        Ok(())
    }

    /// 抓主分支。先問遠端有沒有這條，連不上與改名才分得開。
    fn main(&mut self, id: JobId, control: &Path, project: &PutBackProject) -> Result<(), Fail> {
        let (branch, path) = (&project.branch, &project.path);
        let origin = project.remote.as_ref().unwrap_or(path);
        if project.remote.is_none() && !Path::new(path).exists() {
            return Err(Fail::Never(
                format!("這個專案沒設遠端，你電腦上的 repo（{path}）也不在"),
                Some("把 repo 從別處找回原位再跑"),
            ));
        }
        if let Some(why) = self.unreachable.get(origin) {
            return Err(Fail::NotNow(format!("{why}（前面那件試過，這件沒再等）")));
        }
        (self.say)(&format!("第 {id} 件：抓主分支…"));
        let failed = match remote_head(control, branch) {
            Ok(Some(_)) => match fetch_main(control, branch) {
                Ok(()) => return Ok(()),
                // 連得上卻抓不下來（硬碟滿、斷在一半）：別件照試。
                Err(e) => {
                    return Err(Fail::NotNow(format!("主分支抓不下來：{}", String::from(e))));
                }
            },
            Ok(None) => {
                return Err(Fail::NotNow(format!(
                    "{origin} 上沒有登記的主分支 {branch}（改名或刪掉了），用 foreman project set 改登記"
                )));
            }
            Err(why) => why,
        };
        let last = failed.trim().lines().next().unwrap_or_default();
        let why = format!("連不上 {origin}，或沒登入（{last}）");
        self.unreachable.insert(origin.clone(), why.clone());
        Err(Fail::NotNow(why))
    }
}

/// `git update-ref --stdin` 的一行。拆開寫：整句寫成 `update …` 會被 `tests/store_single_writer.rs` 當成改資料檔的 SQL。
fn ref_line(verb: &str, name: &str, id: &str) -> String {
    [verb, name, id].join(" ").trim_end().to_string() + "\n"
}

fn update_refs(control: &Path, lines: String) -> Result<(), String> {
    (Git::local(control).args(["update-ref", "--stdin"]))
        .input(lines.into_bytes())
        .run()
        .map(|_| ())
}

fn rename(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::rename(from, to).map_err(|e| format!("{} 換不上去：{e}", to.display()))
}

/// 內容的 SHA-256；檔不在是 `None`。
fn sha(file: &Path) -> Result<Option<String>, String> {
    let opened = match File::open(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        opened => opened,
    };
    (opened.and_then(|mut f| pump(&mut f, &mut io::sink())))
        .map(Some)
        .map_err(|e| format!("讀不了 {}：{e}", file.display()))
}
