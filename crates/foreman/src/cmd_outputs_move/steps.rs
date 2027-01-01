//! 每件怎麼搬、停在一半怎麼接。
//!
//! 搬過去（`forward`）四步：
//! a. 先把這件的檔數、大小、舊路徑、新路徑記進資料檔旁的 `<資料檔>.outputs-move.json`（`Journal`），
//!    再在新位置放一個指向自己的捷徑（占位：對調要兩邊都在）。
//! b. 對調（`outputs::swap`）：舊位置變成指向新位置的捷徑，新位置是真的資料夾。
//! c. 資料檔改記新路徑、舊路徑記進 `outputs.was`（經 `Door`）；這件剛好有還沒結束的執行就不改，停在這一步。
//! d. 重數檔數與大小，跟 a 記的比；一樣才從記錄檔拿掉這件，不一樣停下印差別。
//!
//! 搬回（`back`）反過來：記下 → 對調（舊位置變回真的資料夾，新位置剩下指向自己的捷徑）→ 資料檔改回、清掉 `was` →
//! 刪掉新位置那個捷徑、重數。
//!
//! 兩個方向對調前後的樣子一樣：對調前資料在出發處、目的地是捷徑；對調後資料在目的地、出發處是捷徑；捷徑一律指向新位置。
//! 所以停在哪一步只看資料檔記哪裡、兩邊哪個是資料夾（`stage`）：中斷後再下一次照記錄檔接著做，不會當成新的一件重判
//! （不然停在 a 的那件會因為「新位置已經有東西」被列成不搬）。停在 b 之後舊路徑是捷徑，從舊路徑照樣讀得到、放得進去。

use super::{Row, again, amount};
use crate::cmd_job::{self, Ctx, open_reader, report};
use crate::cmd_table::say;
use crate::exit::{BAD_INPUT, NOT_DONE, OK};
use crate::inbox::door::Door;
use crate::store::{JobId, OutputsMove, OutputsMoved, StoreError, codes};
use crate::worker::outputs;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 記錄檔裡的一件：搬過去還是搬回、舊位置與新位置、記下時的檔數與大小。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub job: JobId,
    pub back: bool,
    pub old: PathBuf,
    pub new: PathBuf,
    pub files: u64,
    pub bytes: u64,
}

impl Entry {
    /// （出發處, 目的地）：搬過去是舊到新，搬回是新到舊。
    fn ends(&self) -> (&Path, &Path) {
        if self.back {
            (&self.new, &self.old)
        } else {
            (&self.old, &self.new)
        }
    }
}

/// 資料檔旁的 `<資料檔>.outputs-move.json`：還沒做完的每一件。做完一件拿掉一件，全做完檔就刪掉。
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Journal {
    #[serde(skip)]
    path: PathBuf,
    moves: Vec<Entry>,
}

impl Journal {
    /// 讀記錄檔；不在是空的。讀不懂不猜：停下，什麼都不動。
    pub fn read(db: &Path) -> Result<Journal, String> {
        let mut path = db.as_os_str().to_owned();
        path.push(".outputs-move.json");
        let path = PathBuf::from(path);
        let mut out = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Journal>(&bytes).map_err(|e| {
                format!(
                    "搬產出資料夾的記錄檔 {} 讀不懂：{e}；什麼都沒動，先看過它",
                    path.display()
                )
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Journal::default(),
            Err(e) => return Err(format!("{} 讀不了：{e}", path.display())),
        };
        out.path = path;
        Ok(out)
    }

    pub fn find(&self, job: JobId) -> Option<&Entry> {
        self.moves.iter().find(|e| e.job == job)
    }

    /// 記下一件（同一件原本記的換掉），寫回磁碟才回。
    fn put(&mut self, entry: Entry) -> Result<(), String> {
        self.moves.retain(|e| e.job != entry.job);
        self.moves.push(entry);
        self.write()
    }

    fn remove(&mut self, job: JobId) -> Result<(), String> {
        self.moves.retain(|e| e.job != job);
        self.write()
    }

    /// 先寫到旁邊再改名蓋過去：寫到一半被砍，原本那份還在。沒有剩下的就刪掉檔。
    fn write(&self) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("記錄檔 {} 寫不了：{e}", self.path.display());
        if self.moves.is_empty() {
            return match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(fail(e)),
                _ => Ok(()),
            };
        }
        let text = serde_json::to_vec_pretty(self).map_err(|e| format!("記錄檔組不出來：{e}"))?;
        let mut mid = self.path.as_os_str().to_owned();
        mid.push(".writing");
        std::fs::write(&mid, text).map_err(fail)?;
        std::fs::rename(&mid, &self.path).map_err(fail)
    }
}

/// 停在哪一步（做完那一步、還沒做下一步）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// 記下了、新位置的占位還沒放。
    Noted,
    /// 占位放好（搬回時：一開始就是這樣），還沒對調。
    Placed,
    /// 對調好，資料檔還沒改。
    Swapped,
    /// 資料檔改好，還沒核對檔數。
    Recorded,
}

impl Step {
    pub fn text(self) -> &'static str {
        match self {
            Step::Noted => "記下要搬、還沒放占位",
            Step::Placed => "還沒對調",
            Step::Swapped => "對調好、資料檔還沒改",
            Step::Recorded => "資料檔改好、還沒核對檔數",
        }
    }
}

/// 記錄檔裡這件停在哪一步：照資料檔記的位置（`recorded`）與兩邊哪個是資料夾、哪個是指向新位置的捷徑判。
/// 都對不上回原因，什麼都不動。
pub fn stage(e: &Entry, recorded: &str) -> Result<Step, String> {
    let (src, dst) = e.ends();
    let recorded = Path::new(recorded);
    if recorded == dst {
        return Ok(Step::Recorded);
    }
    if recorded != src {
        return Err(format!(
            "停在一半，但資料檔記的是 {}，不是 {} 也不是 {}：沒有動，先看過再處理",
            recorded.display(),
            src.display(),
            dst.display()
        ));
    }
    let real = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    let to_new = |p: &Path| std::fs::read_link(p).is_ok_and(|t| t == e.new);
    if real(dst) && to_new(src) {
        Ok(Step::Swapped)
    } else if real(src) && to_new(dst) {
        Ok(Step::Placed)
    } else if !e.back && real(src) && std::fs::symlink_metadata(dst).is_err() {
        Ok(Step::Noted)
    } else {
        Err(format!(
            "停在一半，但看不出停在哪：{} 與 {} 都不是該有的樣子；沒有動，先看過再處理",
            src.display(),
            dst.display()
        ))
    }
}

/// 資料夾底下全部（不跟著捷徑走）：幾個不是資料夾的、一般檔合起來多大。
pub fn tally(dir: &Path) -> Result<(u64, u64), String> {
    let (mut files, mut bytes) = (0, 0);
    let mut todo = vec![dir.to_path_buf()];
    while let Some(at) = todo.pop() {
        let entries =
            std::fs::read_dir(&at).map_err(|e| format!("{} 讀不了：{e}", at.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("{} 讀不了：{e}", at.display()))?;
            let path = entry.path();
            let m = std::fs::symlink_metadata(&path)
                .map_err(|e| format!("{} 讀不了：{e}", path.display()))?;
            if m.is_dir() {
                todo.push(path);
                continue;
            }
            files += 1;
            if m.is_file() {
                bytes += m.len();
            }
        }
    }
    Ok((files, bytes))
}

/// 停在一半的原因。
pub enum Stop {
    /// 讀寫硬碟、記錄檔出錯。
    Io(String),
    /// 寫資料檔出錯。
    Store(StoreError),
    /// 對調好之後，這件剛好開始跑了：資料檔沒改。
    Running,
    /// 對調好之後，資料檔記的已經不是出發處（`None` 是沒記）。
    Changed(Option<String>),
    /// 核對時檔數或大小跟記下時不一樣：（記下時, 現在）。
    Differs((u64, u64), (u64, u64)),
}

impl From<String> for Stop {
    fn from(why: String) -> Stop {
        Stop::Io(why)
    }
}

impl Stop {
    /// 印一句停在哪、為什麼，回結束碼。
    pub fn print(&self, ctx: &Ctx, label: &str) -> u8 {
        match self {
            Stop::Io(why) => {
                eprintln!("出錯：{label} 停在一半：{why}。處理好再下一次會照記錄接著做");
                BAD_INPUT
            }
            Stop::Store(e) => {
                let code = report(ctx, e);
                say(&format!("{label} 停在一半，再下一次會照記錄接著做"));
                code
            }
            Stop::Running => {
                say(&format!(
                    "{label} 停在對調好、資料檔還沒改：這件剛好開始跑了。舊路徑是捷徑，照樣讀得到、放得進去；跑完再下一次"
                ));
                NOT_DONE
            }
            Stop::Changed(now) => {
                let now = now.as_deref().unwrap_or("沒記");
                say(&format!(
                    "{label} 對調好了，但資料檔記的已經變成 {now}，沒有改；先看過再處理"
                ));
                NOT_DONE
            }
            Stop::Differs(before, after) => {
                say(&format!(
                    "{label} 的檔數或大小跟搬之前不一樣：搬之前 {}，現在 {}。記錄留著；要搬回：{}",
                    amount(before.0, before.1),
                    amount(after.0, after.1),
                    again(ctx, &format!("back {label}"))
                ));
                NOT_DONE
            }
        }
    }
}

/// 搬過去一件：新的先記下，停在一半的從停的那一步接著做。
pub fn forward(ctx: &Ctx, journal: &mut Journal, row: &Row) -> Result<(), Stop> {
    let step = match row.half {
        Some(step) => step,
        None => {
            journal.put(Entry {
                job: row.job,
                back: false,
                old: row.from.clone(),
                new: row.to.clone(),
                files: row.files,
                bytes: row.bytes,
            })?;
            Step::Noted
        }
    };
    let entry = (journal.find(row.job).cloned()).ok_or_else(|| "記錄檔裡找不到這件".to_string())?;
    finish(ctx, journal, &entry, step)
}

/// 從 `step` 做到完。
fn finish(ctx: &Ctx, journal: &mut Journal, e: &Entry, mut step: Step) -> Result<(), Stop> {
    let (src, dst) = e.ends();
    if step == Step::Noted {
        std::os::unix::fs::symlink(&e.new, &e.new)
            .map_err(|err| format!("新位置 {} 放不了占位：{err}", e.new.display()))?;
        step = Step::Placed;
    }
    if step == Step::Placed {
        outputs::swap(src, dst)?;
        step = Step::Swapped;
    }
    if step == Step::Swapped {
        record(ctx, e, src, dst)?;
    }
    // 搬回時新位置剩下指向自己的捷徑：只刪這種，別的不碰。
    if e.back && std::fs::read_link(src).is_ok_and(|t| t == e.new) {
        std::fs::remove_file(src)
            .map_err(|err| format!("新位置的捷徑 {} 刪不了：{err}", src.display()))?;
    }
    let now = tally(dst)?;
    if now != (e.files, e.bytes) {
        return Err(Stop::Differs((e.files, e.bytes), now));
    }
    Ok(journal.remove(e.job)?)
}

/// 資料檔改記目的地：搬過去時 `was` 記出發處，搬回時清掉。
fn record(ctx: &Ctx, e: &Entry, src: &Path, dst: &Path) -> Result<(), Stop> {
    let text = |p: &Path| {
        (p.to_str().map(str::to_string))
            .ok_or_else(|| format!("路徑不是 UTF-8，資料檔記不下：{}", p.display()))
    };
    let (from, to) = (text(src)?, text(dst)?);
    let m = OutputsMove {
        job: e.job,
        was: (!e.back).then(|| from.clone()),
        from,
        to,
    };
    let door = Door::open_existing(&ctx.db, cmd_job::clock()).map_err(Stop::Store)?;
    match door.move_outputs(m).map_err(Stop::Store)? {
        OutputsMoved::Done => Ok(()),
        OutputsMoved::Running => Err(Stop::Running),
        OutputsMoved::Changed { now } => Err(Stop::Changed(now)),
    }
}

/// `foreman outputs back <編號>`：搬過的那件搬回原處。上次搬回停在一半的接著做；搬過去停在核對（檔數不對）的也收，
/// 換成搬回。
pub fn back(ctx: &Ctx, mut journal: Journal, given: &str) -> u8 {
    let found = match find(ctx, given) {
        Ok(Some(f)) => f,
        Ok(None) => {
            say(&format!(
                "沒有照做：找不到 {given} 這件，或它還沒有產出資料夾"
            ));
            return NOT_DONE;
        }
        Err(e) => return report(ctx, &e),
    };
    let Found {
        job,
        label,
        dir,
        was,
        running,
    } = found;
    let step = match start(&mut journal, job, &dir, was.as_deref(), running) {
        Ok(Some(step)) => step,
        Ok(None) => return started(ctx, &mut journal, job, &label, &dir, was.as_deref()),
        Err(why) => {
            say(&format!("沒有搬回 {label}：{why}"));
            return NOT_DONE;
        }
    };
    let Some(e) = journal.find(job).cloned() else {
        return NOT_DONE;
    };
    match finish(ctx, &mut journal, &e, step) {
        Ok(()) => done(&label, &e),
        Err(stop) => stop.print(ctx, &label),
    }
}

/// 記錄檔裡有這件時停在哪一步（`Some`）；沒有、可以從頭搬回是 `None`；不行回原因。
fn start(
    journal: &mut Journal,
    job: JobId,
    dir: &str,
    was: Option<&str>,
    running: bool,
) -> Result<Option<Step>, String> {
    if let Some(e) = journal.find(job).cloned() {
        let step = stage(&e, dir)?;
        if e.back {
            return Ok(Some(step));
        }
        if step != Step::Recorded {
            return Err(format!(
                "它正在搬過去、停在{}：先下 foreman outputs move 搬完",
                step.text()
            ));
        }
        journal.remove(job)?;
    }
    if was.is_none() {
        return Err("沒搬過，沒有可以搬回的".to_string());
    }
    if running {
        return Err("正在跑，跑完再下一次".to_string());
    }
    Ok(None)
}

/// 從頭搬回：舊位置要是指向現在位置的捷徑、現在位置是資料夾，才記下、對調。
fn started(
    ctx: &Ctx,
    journal: &mut Journal,
    job: JobId,
    label: &str,
    dir: &str,
    was: Option<&str>,
) -> u8 {
    let (dir, was) = (PathBuf::from(dir), PathBuf::from(was.unwrap_or_default()));
    let real = std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir());
    if !real || !std::fs::read_link(&was).is_ok_and(|t| t == dir) {
        say(&format!(
            "沒有搬回 {label}：{} 不是指向 {} 的捷徑，或 {} 不是資料夾；沒有動，先看過再處理",
            was.display(),
            dir.display(),
            dir.display()
        ));
        return NOT_DONE;
    }
    let e = match tally(&dir).and_then(|(files, bytes)| {
        let e = Entry {
            job,
            back: true,
            old: was,
            new: dir,
            files,
            bytes,
        };
        journal.put(e.clone()).map(|()| e)
    }) {
        Ok(e) => e,
        Err(why) => return Stop::Io(why).print(ctx, label),
    };
    match finish(ctx, journal, &e, Step::Placed) {
        Ok(()) => done(label, &e),
        Err(stop) => stop.print(ctx, label),
    }
}

fn done(label: &str, e: &Entry) -> u8 {
    say(&format!(
        "搬回 {label}：{} → {}（{}，跟搬回之前一樣）",
        e.new.display(),
        e.old.display(),
        amount(e.files, e.bytes)
    ));
    OK
}

/// 要搬回的那件：編號、給人看的編號、資料檔記的位置與 `was`、有沒有還沒結束的執行。
struct Found {
    job: JobId,
    label: String,
    dir: String,
    was: Option<String>,
    running: bool,
}

/// 認 `given`（`C1038` 或內部數字），讀它的產出資料夾；找不到這件或它沒有產出資料夾回 `None`。
fn find(ctx: &Ctx, given: &str) -> Result<Option<Found>, StoreError> {
    let Some(reader) = open_reader(&ctx.db)? else {
        return Ok(None);
    };
    let job = match codes::parse(given) {
        Some(code) => reader.job_of_code(code)?,
        None => given.parse().ok(),
    };
    let Some(job) = job else {
        return Ok(None);
    };
    let row = reader.outputs_all()?.into_iter().find(|(j, ..)| *j == job);
    let Some((_, dir, was)) = row else {
        return Ok(None);
    };
    let running = reader.open_runs()?.iter().any(|r| r.job == job);
    let label = codes::label(job, reader.code(job)?.as_deref());
    Ok(Some(Found {
        job,
        label,
        dir,
        was,
        running,
    }))
}
