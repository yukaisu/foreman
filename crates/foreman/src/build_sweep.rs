//! 工作停著等你滿 2 小時，或放棄滿 2 小時、收尾已經存好，清掉它的編譯結果（Rust 的 `target/debug` 這類）：
//! 一件的兩份程式碼各編一次，留著常有好幾 GB。你回覆之後那件第一次要從頭編譯。程式、檢查紀錄、截圖都不動；
//! 放棄的程式碼資料夾照樣由收尾留滿一天才刪，這裡只拿掉編譯結果。
//!
//! 每 `LOOK` 看一次，四道都過才清（都在 `sweep` 這一支裡，沒有別的地方會搬）：
//! 1. 兩種之一：停著等你、從 `IDLE` 之前就在等（`Reader::stopped_before`；移到暫停、在等別件或日期的不算）；
//!    或放棄、從 `IDLE` 之前就放棄，而且收尾第一段已經存好（`Reader::dropped_saved_before`）。
//!    放棄的刻意不清：收尾卡住（`stuck`）、再試中（`retry`）、還沒存好（沒有幾點刪）的：收尾出狀況或程式還沒存走，留著給人看、給下一輪收尾。
//! 2. 資料夾是這件的（`j<工作>.owner` 對得上），而且認得出是編譯結果：`target` 底下直接有 `.cargo-lock` 的資料夾（編譯工具自己放的）。捷徑一律不跟。
//! 3. 被 `.gitignore` 略過、裡面沒有檔進版控（`workspace::safe_to_drop`）。
//! 4. 沒有程式的工作位置或執行檔在那件的任一份裡（讀 `/proc`）；有就兩份都不清。
//!
//! 清法是先搬到同一層的 `.build-trash/`（同一顆硬碟，一瞬間），再由另一條執行緒慢慢刪，同時最多一條。搬走跟起工人在同一條執行緒，
//! 你剛好這時回覆也沒關係：工人起來時看到的是還沒編過，刪的是搬走的那份。資料夾不叫 `j<工作>.drop-…`：收尾會去刪那種名字，兩邊會搶。
//!
//! 重試：讀不了資料檔、git 回錯、有程式在用、搬不走、刪不掉都是 `LOOK` 後再看，不設次數上限。重做只是再看一次、再刪同一份，沒有副作用。
//! 一直是同一個原因只印一次；不開頁頂提醒，後果只是硬碟晚一點空出來。停下控制程式時不等刪完，剩的重開後第一次看就接著刪。
//!
//! 刻意不處理：
//! - 別的帳號的程式在用（讀不到它的 `/proc`）；程式位置在別處、只是開著裡面的檔。
//! - 看完到搬走之間那幾毫秒你剛好手動開始編譯：那次編譯會失敗，再跑一次就好。
//! - 編譯工具換了記號檔名：變成都不清，不會刪錯（`tests/build_sweep.rs` 有一支會紅）。

use crate::store::read::Reader;
use crate::store::{JobId, Millis};
use crate::worker::watch::owned_by;
use crate::workspace::{self, Places, git};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::marker::PhantomData;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// 停著等你多久才清（使用者 2026-12-30 定的）。什麼時候改：你常在剛清掉之後才回覆、嫌重編太久時加長，由使用者決定。
pub const IDLE: Millis = 2 * 60 * 60 * 1000;
/// 多久看一次。多等 5 分鐘沒差，每秒看只是多讀硬碟；什麼時候改：硬碟真的常常差這幾分鐘時。
pub const LOOK: Duration = Duration::from_secs(300);
/// 看一輪叫的 git 全部加起來最多多久。平常一個幾毫秒；AI 碰得到自己那份，不能讓巡查一直等（首頁滿 120 秒會寫「卡住了」）。
/// 什麼時候改：正常的 repo 常印「時間到了沒回」時放寬。
const GIT: Duration = Duration::from_secs(10);
/// 從 `target` 往下找幾層。這個 repo 自己最深的是 `guard-compare/<版本>/debug` 三層，多留一層。什麼時候改：有專案的編譯結果放得更深時加。
const DEEP: usize = 4;
/// 編譯工具在編譯結果的資料夾裡放的鎖檔，靠它認。
const MARK: &str = ".cargo-lock";
/// 搬走的先放這裡（兩份的上層各一個）。
pub const TRASH: &str = ".build-trash";

/// 一份程式碼裡可以清的。
struct Copy {
    /// 哪一份。
    dir: PathBuf,
    /// 它的上層，`.build-trash` 放這裡。
    top: PathBuf,
    /// 可以清的資料夾，相對於 `dir`。
    builds: Vec<PathBuf>,
}

/// 巡查用的那一塊。
pub struct BuildSweep {
    db: PathBuf,
    places: Places,
    proc: PathBuf,
    next: Option<Instant>,
    /// 正在刪的那條執行緒，做完交回刪不掉的。
    going: Option<Receiver<Vec<String>>>,
    /// 上一輪看的時候、刪的時候各印過什麼，一樣就不再印。
    said: [Vec<String>; 2],
    /// 不准搬到別條執行緒：要跟起工人同一條，四道檢查與搬走之間才不會有工人冒出來。
    _here: PhantomData<*const ()>,
}

impl BuildSweep {
    pub fn new(db: &Path, places: Places) -> BuildSweep {
        BuildSweep::with(db, places, Path::new("/proc"))
    }

    /// 測試換掉 `/proc` 用。
    pub fn with(db: &Path, places: Places, proc: &Path) -> BuildSweep {
        BuildSweep {
            db: db.to_path_buf(),
            places,
            proc: proc.to_path_buf(),
            next: None,
            going: None,
            said: Default::default(),
            _here: PhantomData,
        }
    }

    /// 控制程式每一圈叫這支，回要印的行。
    pub fn patrol(&mut self, now: Millis, at: Instant) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(going) = &self.going {
            let bad = match going.try_recv() {
                Err(TryRecvError::Empty) => return lines,
                Ok(bad) => bad,
                Err(TryRecvError::Disconnected) => {
                    vec!["刪搬走的編譯結果做到一半程式自己出錯，等一下再刪".to_string()]
                }
            };
            self.going = None;
            lines.extend(news(&mut self.said[1], bad));
        }
        if self.next.is_some_and(|t| at < t) {
            return lines;
        }
        self.next = Some(at + LOOK);
        let (done, mut bad) = self.sweep(now);
        lines.extend(done);
        bad.extend(self.start_removing().err());
        lines.extend(news(&mut self.said[0], bad));
        lines
    }

    /// 是不是還在刪（測試等它做完用）。
    pub fn busy(&self) -> bool {
        self.going.is_some()
    }

    /// 四道都查過才搬（見檔頭）；沒有別的地方會搬。回清掉了哪些、哪些沒清與原因。
    fn sweep(&self, now: Millis) -> (Vec<String>, Vec<String>) {
        let (mut done, mut bad) = (Vec::new(), Vec::new());
        // 停著等你滿 2 小時的，加上放棄、已存好滿 2 小時的（程式碼照樣留滿一天）。
        let jobs = Reader::open(&self.db).and_then(|r| {
            let mut jobs = tagged(r.stopped_before(now - IDLE)?, Why::Waiting);
            jobs.extend(tagged(r.dropped_saved_before(now - IDLE)?, Why::Dropped));
            Ok(jobs)
        });
        let jobs = match jobs {
            Ok(jobs) => jobs,
            Err(e) => {
                bad.push(format!(
                    "讀不了哪些工作停著等你或放棄了，先不清編譯結果：{e}"
                ));
                return (done, bad);
            }
        };
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        git::until(Instant::now() + GIT, || {
            for (job, name, created_at, why) in jobs {
                // 理論上不會兩份都有；有也只清一次、照先看到的那種寫。
                if !seen.insert(job) {
                    continue;
                }
                match self.copies(job, created_at) {
                    Ok(copies) if copies.iter().all(|c| c.builds.is_empty()) => {}
                    Ok(copies) => found.push((job, name, copies, why)),
                    Err(e) => bad.push(format!("{name} 的編譯結果先不清：{e}")),
                }
            }
        });
        if found.is_empty() {
            return (done, bad);
        }
        let used = match in_use(&self.proc) {
            Ok(used) => used,
            Err(e) => {
                bad.push(format!("看不出有沒有程式在用，先不清編譯結果：{e}"));
                return (done, bad);
            }
        };
        let mut n = 0;
        for (job, name, copies, why) in found {
            if copies.iter().any(|c| has_user(&c.dir, &used)) {
                continue;
            }
            let mut cleared = 0;
            for copy in &copies {
                let mut moved = false;
                for build in &copy.builds {
                    n += 1;
                    let to = format!("j{job}-{now}-{n}");
                    match put_away(&copy.dir.join(build), &copy.top, &to) {
                        Ok(()) => moved = true,
                        Err(e) => bad.push(format!("{name} 的編譯結果搬不走：{e}")),
                    }
                }
                cleared += usize::from(moved);
            }
            if cleared > 0 {
                let hours = IDLE / 3_600_000;
                let what = match why {
                    Why::Waiting => "停著等你",
                    Why::Dropped => "放棄",
                };
                done.push(format!(
                    "{name} {what}滿 {hours} 小時，清掉編譯結果 {cleared} 份"
                ));
            }
        }
        (done, bad)
    }

    /// 一件工作的兩份，各有哪些可以清。歸屬記號對不上的是舊工作留下的（換回較早的備份之後編號會重來），不碰。
    fn copies(&self, job: JobId, created_at: Millis) -> Result<Vec<Copy>, String> {
        if !owned_by(&self.places.work, job, created_at)? {
            return Ok(Vec::new());
        }
        let control = self.places.control(job);
        let two = [
            (self.places.ai(job), &self.places.work),
            (control.clone(), &self.places.repos),
        ];
        (two.into_iter())
            .map(|(dir, top)| {
                let found = builds(&dir)?;
                let builds = if found.is_empty() {
                    found
                } else {
                    let names: Vec<Vec<u8>> = (found.into_iter())
                        .map(|p| p.into_os_string().into_vec())
                        .collect();
                    (workspace::safe_to_drop(&control, &dir, &names)?.into_iter())
                        .map(|p| PathBuf::from(std::ffi::OsString::from_vec(p)))
                        .collect()
                };
                Ok(Copy {
                    dir,
                    top: top.clone(),
                    builds,
                })
            })
            .collect()
    }

    /// `.build-trash` 裡有東西就起一條執行緒刪（這次搬走的，與上次沒刪完的）。
    fn start_removing(&mut self) -> Result<(), String> {
        let mut todo = Vec::new();
        for top in [&self.places.work, &self.places.repos] {
            todo.extend(trash_in(&top.join(TRASH))?);
        }
        if todo.is_empty() {
            return Ok(());
        }
        let (send, back) = mpsc::channel();
        std::thread::Builder::new()
            .name("build-sweep".to_string())
            // 收的那頭先走了（控制程式停下）也沒關係：整支程式跟著結束。
            .spawn(move || {
                let bad = todo.iter().filter_map(|p| workspace::remove_tree(p).err());
                drop(send.send(bad.map(|e| format!("搬走的編譯結果 {e}")).collect()));
            })
            .map_err(|e| format!("刪搬走的編譯結果那條執行緒起不了：{e}"))?;
        self.going = Some(back);
        Ok(())
    }
}

/// 為什麼清這件：紀錄那行照這個寫。
#[derive(Clone, Copy)]
enum Why {
    /// 停著等你滿 `IDLE`。
    Waiting,
    /// 放棄滿 `IDLE`、收尾已經存好。
    Dropped,
}

/// 每件帶上為什麼要清。
fn tagged(jobs: Vec<(JobId, String, Millis)>, why: Why) -> Vec<(JobId, String, Millis, Why)> {
    (jobs.into_iter())
        .map(|(job, name, created_at)| (job, name, created_at, why))
        .collect()
}

/// 這一輪的 `now` 裡上一輪沒說過的；記住這一輪的。
fn news(last: &mut Vec<String>, now: Vec<String>) -> Vec<String> {
    let new = now.iter().filter(|l| !last.contains(l)).cloned().collect();
    *last = now;
    new
}

/// 是不是真的資料夾（捷徑不算）；不在回 `false`。
fn real_dir(path: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(path) {
        Ok(m) => Ok(m.is_dir()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("看不到 {} 是什麼：{e}", path.display())),
    }
}

/// `copy/target` 底下哪幾個資料夾是編譯結果，路徑相對於 `copy`。找到就不往裡走，不跟捷徑。
fn builds(copy: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    if !real_dir(copy)? || !real_dir(&copy.join("target"))? {
        return Ok(found);
    }
    let mut todo = vec![(PathBuf::from("target"), 0)];
    while let Some((dir, depth)) = todo.pop() {
        let full = copy.join(&dir);
        let bad = |e| format!("讀不了 {}：{e}", full.display());
        let entries = match std::fs::read_dir(&full) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(bad(e)),
        };
        let mut below = Vec::new();
        let mut marked = false;
        for entry in entries {
            let entry = entry.map_err(bad)?;
            let kind = entry.file_type().map_err(bad)?;
            if kind.is_dir() {
                below.push((dir.join(entry.file_name()), depth + 1));
            } else if kind.is_file() && entry.file_name() == MARK {
                marked = true;
            }
        }
        // `target` 自己不算：旁邊的檢查紀錄、截圖也在它裡面。
        if marked && depth > 0 {
            found.push(dir);
        } else if depth < DEEP {
            todo.extend(below);
        }
    }
    found.sort();
    Ok(found)
}

/// 每一支程式的工作位置與執行檔（系統給的已經是走到底的路徑）。單一支讀不到（別的帳號、剛結束）跳過，整個列不出來回錯。
/// 放棄的收尾到期要刪之前也用它（`worker/watch.rs` 的 `not_yet_deletable`）。
pub(crate) fn in_use(proc: &Path) -> Result<Vec<PathBuf>, String> {
    let bad = |e| format!("{} 列不出來：{e}", proc.display());
    let mut used = Vec::new();
    for entry in std::fs::read_dir(proc).map_err(bad)? {
        let entry = entry.map_err(bad)?;
        if entry.file_name().as_bytes().iter().all(u8::is_ascii_digit) {
            let links = ["cwd", "exe"].map(|l| std::fs::read_link(entry.path().join(l)));
            used.extend(links.into_iter().flatten());
        }
    }
    Ok(used)
}

/// 有沒有程式在這一份裡。`-work` 整個可以是捷徑，所以先走到底再比；走不到底的當成有。
pub(crate) fn has_user(copy: &Path, used: &[PathBuf]) -> bool {
    match copy.canonicalize() {
        Ok(copy) => used.iter().any(|p| p.starts_with(&copy)),
        Err(e) => e.kind() != ErrorKind::NotFound,
    }
}

/// 把一個資料夾搬進 `top` 底下的 `.build-trash`。原因裡不寫新的名字：它帶時間，每次都不同就會一直印。
fn put_away(build: &Path, top: &Path, name: &str) -> Result<(), String> {
    let trash = top.join(TRASH);
    match std::fs::create_dir(&trash) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => {
            return Err(format!("建不了 {}：{e}", trash.display()));
        }
        _ => {}
    }
    if !real_dir(&trash)? {
        return Err(format!("{} 不是資料夾", trash.display()));
    }
    std::fs::rename(build, trash.join(name)).map_err(|e| format!("{}：{e}", build.display()))
}

/// 一個 `.build-trash` 裡還沒刪的。它是捷徑時不進去：裡面是別人的東西。
fn trash_in(trash: &Path) -> Result<Vec<PathBuf>, String> {
    if !real_dir(trash)? {
        return Ok(Vec::new());
    }
    let bad = |e| format!("讀不了 {}：{e}", trash.display());
    (std::fs::read_dir(trash).map_err(bad)?)
        .map(|entry| Ok(entry.map_err(bad)?.path()))
        .collect()
}
