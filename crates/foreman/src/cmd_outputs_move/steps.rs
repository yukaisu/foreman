//! 每件怎麼搬、停在一半怎麼接。
//!
//! 搬過去（`forward`）四步：
//! a. 先把這件的檔數、大小、舊路徑、新路徑記進資料檔旁的 `<資料檔>.outputs-move.json`（`Journal`），
//!    再在新位置放一個指向自己的捷徑（占位：對調要兩邊都在）。
//! b. 對調（`outputs::swap`）：舊位置變成指向新位置的捷徑，新位置是真的資料夾。
//! c. 資料檔改記新路徑、舊路徑記進 `outputs.was`（經 `Door`）；這件剛好有還沒結束的執行就不改，停在這一步。
//! d. 重數檔數與大小，跟 a 記的比；一樣才從記錄檔拿掉這件，不一樣停下印差別。
//!
//! 搬回（`back`）反過來，但**先改資料檔再對調**：記下 → 資料檔改回舊位置、清掉 `was`（舊位置這時是指到新位置的捷徑，
//! 正在跑的照樣放得進去）→ 對調（舊位置變回真的資料夾，新位置剩下指向自己的捷徑）→ 刪掉那個捷徑、重數。
//! 反過來先對調的話，停在兩步之間時資料檔記的新位置是指向自己的捷徑，放檔會失敗。
//!
//! 兩個方向對調前後的樣子一樣：對調前資料在出發處、目的地是捷徑；對調後資料在目的地、出發處是捷徑；捷徑一律指向新位置。
//! 所以停在哪一步只看資料檔記哪裡、兩邊哪個是資料夾（`stage`）：中斷後再下一次照記錄檔接著做，不會當成新的一件重判
//! （不然停在 a 的那件會因為「新位置已經有東西」被列成不搬）。停在 b 之後舊路徑是捷徑，從舊路徑照樣讀得到、放得進去。
//!
//! 接著做停在一半的那件時，先重數一次、以現在為準（數字變了會印出來）：停下的這段時間資料夾一直用得到，
//! 剛好在跑的那次執行、或你自己，都可能放進或改了檔；不重數的話每次都會停在「檔數不一樣」。
//! 對調是檔案系統的一個動作，不會搬掉檔；核對防的是同一次指令裡看不到的意外。
//!
//! 記錄檔與對調都等寫進磁碟才往下走：斷電後記錄檔一定比資料夾的樣子新，不會出現資料檔改了、對調卻沒留下的情況。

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

    /// 先寫到旁邊再改名蓋過去：寫到一半被砍，原本那份還在。沒有剩下的就刪掉檔。寫進磁碟（連同所在的資料夾）才回，
    /// 之後才動資料夾：斷電後記錄檔不會比資料夾的樣子舊。
    fn write(&self) -> Result<(), String> {
        use std::io::Write as _;
        let fail = |e: std::io::Error| format!("記錄檔 {} 寫不了：{e}", self.path.display());
        if self.moves.is_empty() {
            match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(fail(e)),
                _ => {}
            }
            return sync_parent(&self.path).map_err(fail);
        }
        let text = serde_json::to_vec_pretty(self).map_err(|e| format!("記錄檔組不出來：{e}"))?;
        let mut mid = self.path.as_os_str().to_owned();
        mid.push(".writing");
        let mut file = std::fs::File::create(&mid).map_err(fail)?;
        (file.write_all(&text).and_then(|()| file.sync_all())).map_err(fail)?;
        std::fs::rename(&mid, &self.path).map_err(fail)?;
        sync_parent(&self.path).map_err(fail)
    }
}

/// 等 `path` 所在的資料夾寫進磁碟（改名、刪檔、對調記在資料夾上）。
fn sync_parent(path: &Path) -> std::io::Result<()> {
    let up = path.parent().filter(|p| !p.as_os_str().is_empty());
    std::fs::File::open(up.unwrap_or(Path::new(".")))?.sync_all()
}

/// 停在哪一步（做完那一步、還沒做下一步）。搬過去照 Noted → Placed → Swapped → Recorded 走；
/// 搬回沒有 Noted，順序是 Placed（一開始就是這樣）→ Recorded（資料檔改回了、還沒對調）→ Swapped（對調好、還沒核對）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// 記下了、新位置的占位還沒放。
    Noted,
    /// 占位放好，還沒對調；資料檔沒改。
    Placed,
    /// 對調好。搬過去時資料檔還沒改；搬回時資料檔已經改回，還沒刪捷徑、還沒核對。
    Swapped,
    /// 資料檔改好。搬過去時已經對調、還沒核對；搬回時還沒對調。
    Recorded,
}

impl Step {
    /// 搬過去停在這一步時給人看的說法（搬回停在一半只說「搬回停在一半」）。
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
    if recorded != src && recorded != dst {
        return Err(format!(
            "停在一半，但資料檔記的是 {}，不是 {} 也不是 {}：沒有動，先看過再處理",
            recorded.display(),
            src.display(),
            dst.display()
        ));
    }
    let real = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    let to_new = |p: &Path| std::fs::read_link(p).is_ok_and(|t| t == e.new);
    let gone = |p: &Path| std::fs::symlink_metadata(p).is_err();
    let before = real(src) && to_new(dst);
    let after = real(dst) && to_new(src);
    let step = if e.back {
        // 搬回先改資料檔再對調：資料檔還記出發處時一定還沒對調；捷徑刪掉之後出發處是空的。
        match (recorded == dst, before, after || (real(dst) && gone(src))) {
            (false, true, _) => Some(Step::Placed),
            (true, true, _) => Some(Step::Recorded),
            (true, false, true) => Some(Step::Swapped),
            _ => None,
        }
    } else if recorded == dst {
        Some(Step::Recorded)
    } else if after {
        Some(Step::Swapped)
    } else if before {
        Some(Step::Placed)
    } else if real(src) && gone(dst) {
        Some(Step::Noted)
    } else {
        None
    };
    step.ok_or_else(|| {
        format!(
            "停在一半，但看不出停在哪：{} 與 {} 都不是該有的樣子；沒有動，先看過再處理",
            src.display(),
            dst.display()
        )
    })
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
    /// 要改資料檔時，這件剛好開始跑了：資料檔沒改。
    Running,
    /// 要改資料檔時，資料檔記的已經不是出發處（`None` 是沒記）。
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
    /// 印一句停在哪、為什麼，回結束碼。`back`：這次是搬回。
    pub fn print(&self, ctx: &Ctx, label: &str, back: bool) -> u8 {
        let rerun = if back {
            again(ctx, &format!("back {label}"))
        } else {
            again(ctx, "show")
        };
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
            Stop::Running if back => {
                say(&format!(
                    "{label} 還沒搬回：這件剛好開始跑了，資料夾與資料檔都沒動；跑完再下一次：{rerun}"
                ));
                NOT_DONE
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
                    "{label} 的資料檔記的已經變成 {now}，沒有改；先看過再處理"
                ));
                NOT_DONE
            }
            Stop::Differs(before, after) => {
                let then = if back { "搬回之前" } else { "搬之前" };
                let mut line = format!(
                    "{label} 的檔數或大小跟{then}不一樣：{then} {}，現在 {}。記錄留著；看過沒問題再下一次會以現在為準接著做完：{rerun}",
                    amount(before.0, before.1),
                    amount(after.0, after.1),
                );
                if !back {
                    line.push_str(&format!(
                        "；要搬回：{}",
                        again(ctx, &format!("back {label}"))
                    ));
                }
                say(&line);
                NOT_DONE
            }
        }
    }
}

/// 搬過去一件：新的先記下，停在一半的從停的那一步接著做。做完回核對過的檔數與大小。
pub fn forward(ctx: &Ctx, journal: &mut Journal, row: &Row) -> Result<(u64, u64), Stop> {
    let entry = Entry {
        job: row.job,
        back: false,
        old: row.from.clone(),
        new: row.to.clone(),
        files: row.files,
        bytes: row.bytes,
    };
    let step = match row.half {
        Some(step) => step,
        None => {
            journal.put(entry.clone())?;
            Step::Noted
        }
    };
    finish(
        ctx,
        journal,
        entry,
        step,
        row.half.map(|_| row.label.as_str()),
    )
}

/// 從 `step` 做到完，回核對過的檔數與大小。`resumed`：接著做上次停在一半的（給人看的編號），先以現在的檔數為準。
fn finish(
    ctx: &Ctx,
    journal: &mut Journal,
    mut e: Entry,
    step: Step,
    resumed: Option<&str>,
) -> Result<(u64, u64), Stop> {
    // 還要寫資料檔的，動資料夾之前先把寫入的路開好：開不了就什麼都不動，不留下一件對調好、資料檔改不了的。
    let writes = if e.back {
        step == Step::Placed
    } else {
        step != Step::Recorded
    };
    let door = (writes.then(|| Door::open_existing(&ctx.db, cmd_job::clock())))
        .transpose()
        .map_err(Stop::Store)?;
    if let Some(label) = resumed {
        // 舊路徑在每一步都通到真的資料夾（是資料夾、或是指到新位置的捷徑）。
        let now = tally(&e.old)?;
        if now != (e.files, e.bytes) {
            say(&format!(
                "{label} 上次停下之後資料夾裡的檔變了：那時 {}，現在 {}；以現在為準接著做",
                amount(e.files, e.bytes),
                amount(now.0, now.1)
            ));
            (e.files, e.bytes) = now;
            journal.put(e.clone())?;
        }
    }
    if e.back {
        back_steps(door.as_ref(), &e, step)?;
    } else {
        forward_steps(door.as_ref(), &e, step)?;
    }
    let (_, dst) = e.ends();
    let now = tally(dst)?;
    if now != (e.files, e.bytes) {
        return Err(Stop::Differs((e.files, e.bytes), now));
    }
    journal.remove(e.job)?;
    Ok(now)
}

/// 搬過去：占位 → 對調 → 改資料檔。
fn forward_steps(door: Option<&Door>, e: &Entry, mut step: Step) -> Result<(), Stop> {
    let (src, dst) = e.ends();
    if step == Step::Noted {
        std::os::unix::fs::symlink(&e.new, &e.new)
            .map_err(|err| format!("新位置 {} 放不了占位：{err}", e.new.display()))?;
        step = Step::Placed;
    }
    if step == Step::Placed {
        swap(src, dst)?;
        step = Step::Swapped;
    }
    if step == Step::Swapped {
        record(door, e, src, dst)?;
    }
    Ok(())
}

/// 搬回：改資料檔 → 對調 → 刪掉新位置剩下的捷徑。
fn back_steps(door: Option<&Door>, e: &Entry, mut step: Step) -> Result<(), Stop> {
    let (src, dst) = e.ends();
    if step == Step::Placed {
        record(door, e, src, dst)?;
        step = Step::Recorded;
    }
    if step == Step::Recorded {
        swap(src, dst)?;
    }
    // 新位置剩下指向自己的捷徑：只刪這種，別的不碰。
    if std::fs::read_link(src).is_ok_and(|t| t == e.new) {
        std::fs::remove_file(src)
            .map_err(|err| format!("新位置的捷徑 {} 刪不了：{err}", src.display()))?;
        sync_parent(src).map_err(|err| format!("{} 寫不進磁碟：{err}", src.display()))?;
    }
    Ok(())
}

/// 對調，等兩邊的資料夾寫進磁碟才回：之後才改資料檔，斷電後不會資料檔改了、對調卻沒留下。
fn swap(src: &Path, dst: &Path) -> Result<(), String> {
    outputs::swap(src, dst)?;
    for p in [src, dst] {
        sync_parent(p).map_err(|err| format!("{} 寫不進磁碟：{err}", p.display()))?;
    }
    Ok(())
}

/// 資料檔改記目的地：搬過去時 `was` 記出發處，搬回時清掉。`door` 是動資料夾之前就開好的寫入的路。
fn record(door: Option<&Door>, e: &Entry, src: &Path, dst: &Path) -> Result<(), Stop> {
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
    let door = door.ok_or_else(|| "寫資料檔的路沒開（程式的錯）".to_string())?;
    match door.move_outputs(m).map_err(Stop::Store)? {
        OutputsMoved::Done => Ok(()),
        OutputsMoved::Running => Err(Stop::Running),
        OutputsMoved::Changed { now } => Err(Stop::Changed(now)),
    }
}

/// `foreman outputs back <編號>`：搬過的那件搬回原處。上次搬回停在一半的接著做；搬過去停在核對（檔數不對）的也收，
/// 換成搬回；搬過去停在還沒對調的（還沒動任何資料夾），拿掉占位與記錄，等於沒搬。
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
    } = found;
    match start(&journal, job, &dir, was.as_deref()) {
        Ok(Begin::Resume(e, step)) => {
            match finish(ctx, &mut journal, e.clone(), step, Some(&label)) {
                Ok(n) => done(&label, &e, n),
                Err(stop) => stop.print(ctx, &label, true),
            }
        }
        Ok(Begin::Fresh) => started(ctx, &mut journal, job, &label, &dir, was.as_deref()),
        Ok(Begin::Cancel(e)) => cancel(&mut journal, &e, &label),
        Err(why) => {
            say(&format!("沒有搬回 {label}：{why}"));
            NOT_DONE
        }
    }
}

/// `back` 從哪裡開始。
enum Begin {
    /// 記錄檔裡有這件搬回停在一半：從那一步接著做。
    Resume(Entry, Step),
    /// 從頭搬回（記錄檔裡有搬過去停在核對的，記下搬回時換掉）。
    Fresh,
    /// 搬過去停在還沒對調：拿掉占位與記錄就好。
    Cancel(Entry),
}

/// 記錄檔裡有這件時從哪一步接著做；沒有、可以從頭搬回是 `Fresh`；不行回原因。這裡不動記錄檔：
/// 被擋下時，搬過去停在核對的那筆照樣留著。正在跑的不在這裡擋：搬回第一步就是改資料檔，由那筆交易判
/// （`store/writer.rs` 的 `move_outputs`），擋下時資料夾還沒動。
fn start(journal: &Journal, job: JobId, dir: &str, was: Option<&str>) -> Result<Begin, String> {
    if let Some(e) = journal.find(job).cloned() {
        let step = stage(&e, dir)?;
        if e.back {
            return Ok(Begin::Resume(e, step));
        }
        match step {
            Step::Noted | Step::Placed => return Ok(Begin::Cancel(e)),
            Step::Swapped => {
                return Err(format!(
                    "它正在搬過去、停在{}：先下 foreman outputs move 搬完",
                    step.text()
                ));
            }
            Step::Recorded => {}
        }
    }
    if was.is_none() {
        return Err("沒搬過，沒有可以搬回的".to_string());
    }
    Ok(Begin::Fresh)
}

/// 搬過去停在還沒對調：新位置只有指向自己的占位（或還沒放），刪掉它、拿掉記錄。舊資料夾一直沒動。
fn cancel(journal: &mut Journal, e: &Entry, label: &str) -> u8 {
    let undone = (|| -> Result<(), String> {
        if std::fs::read_link(&e.new).is_ok_and(|t| t == e.new) {
            std::fs::remove_file(&e.new)
                .map_err(|err| format!("新位置的占位 {} 刪不了：{err}", e.new.display()))?;
        }
        journal.remove(e.job)
    })();
    match undone {
        Ok(()) => {
            say(&format!(
                "{label} 還沒搬過去，拿掉了新位置的占位與記錄；{} 沒動",
                e.old.display()
            ));
            OK
        }
        Err(why) => {
            eprintln!("出錯：{label}：{why}");
            BAD_INPUT
        }
    }
}

/// 從頭搬回：舊位置要是指向現在位置的捷徑、現在位置是資料夾，才記下、接著改資料檔、對調。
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
    // 記錄檔裡原本那筆（搬過去停在核對的）：第一步就被擋下時放回去。
    let before = journal.find(job).cloned();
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
        Err(why) => return Stop::Io(why).print(ctx, label, true),
    };
    match finish(ctx, journal, e.clone(), Step::Placed, None) {
        Ok(n) => done(label, &e, n),
        Err(stop) => {
            // 第一步改資料檔就被擋（正在跑、記的變了）：什麼都沒動，記錄檔也回到原本的樣子，不留一件「搬回停在一半」。
            if matches!(stop, Stop::Running | Stop::Changed(_)) {
                let undo = match before {
                    Some(old) => journal.put(old),
                    None => journal.remove(job),
                };
                if let Err(why) = undo {
                    eprintln!("出錯：{label}：{why}");
                }
            }
            stop.print(ctx, label, true)
        }
    }
}

fn done(label: &str, e: &Entry, (files, bytes): (u64, u64)) -> u8 {
    say(&format!(
        "搬回 {label}：{} → {}（{}，核對過）",
        e.new.display(),
        e.old.display(),
        amount(files, bytes)
    ));
    OK
}

/// 要搬回的那件：編號、給人看的編號、資料檔記的位置與 `was`。
struct Found {
    job: JobId,
    label: String,
    dir: String,
    was: Option<String>,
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
    let label = codes::label(job, reader.code(job)?.as_deref());
    Ok(Some(Found {
        job,
        label,
        dir,
        was,
    }))
}
