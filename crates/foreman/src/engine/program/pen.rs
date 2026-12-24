//! 把專案的檢查腳本關在一組裡跑，跑完整組收光，留下的程式才不能等核對完再改東西。用的是 Linux 的程式群組（cgroup）：
//! 一支程式開出來的都跟它同一組，另開程序群組（`setsid`）、清掉環境都離不開，寫一個檔就整組強制結束。
//!
//! 順序（呼叫的一方是 `run_checks::Runner`）：
//! 1. `open`：記下這個單位裡現在有哪些程式，再在單位底下開 `checks` 這一組。開不出就回錯，腳本不跑。
//! 2. `spawn`：自己搬進 `checks` → 起腳本 → 自己搬回來。腳本一出生就在裡面。不用 `sh` 包：包了以後「腳本起不來」
//!    的原因、檔案忙碌時再試都看不到。
//! 3. `shut`：`checks` 整組收掉、等它空，再列一次整個單位，比 `open` 時多出來的就是搬出去的 → `Stuck`，呼叫的一方停下。
//!    可以叫很多次，收完還能再 `spawn`。`checks` 不刪，單位結束時系統一起刪。
//!
//! 正式的 `foreman program` 由系統直接起、自己一個單位，才這樣關。認的是系統給的 `SYSTEMD_EXEC_PID` 等於自己的編號，
//! 不認單位名：foreman 自己當專案時，測試就跑在一個名字很像的單位裡。名字只拿來防記號不見：名字對得上、記號卻不對就停下。
//! 兩樣都不是（測試直接叫函式）用弱的收法：每次腳本那一個程序群組各收一次，不核對。
//!
//! 刻意不處理：腳本連回系統服務、在別的單位裡開的程式；存心在控制程式那份的 git 設定裡放一支過濾程式（filter），
//! 等收光之後核對用的 git 替它執行、再留程式在背景；一直分身、剛好躲過列清單那一刻的程式。
//! 腳本也可以趁 foreman 待在 `checks` 的那一兩毫秒凍住或砍掉整組：這一格會逾時或重派後停下，不會放過。
//!
//! 判斷要不要停的條件拿掉，`tests/checks_leftovers.rs` 會紅。沒有測試守的，例如：10 秒還沒空時的那句、比啟動時間
//! （編號要剛好重複使用）、列到一半剛好不見的略過、最上面那一層不見、讀某一支程式的資料失敗、
//! 看不到某一組底下還有哪些組（造得出來，但留下的空群組系統清不掉）。

use super::message::ProgramOrder;
use super::run_checks::{kill_group, spawn_retrying_busy};
use crate::who::Roots;
use crate::worker::name::Names;
use std::collections::BTreeSet;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// 整組強制結束後等它空多久。2026-12-25 量到占 3 GB 記憶體的程式要 178 毫秒；真的有專案的程式更大、收得更久時再放寬。
const DRAIN: Duration = Duration::from_secs(10);

/// 多久看一次空了沒：平常 2 毫秒就空，看一次只是讀一個小檔。
const LOOK: Duration = Duration::from_millis(5);

/// 停下的原因裡最多列幾支。
const NAMED: usize = 3;

/// 留下的程式收不掉（或收了沒有查不出來）：給人看的原因。這次的檢查結果不能信，呼叫的一方要停下。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stuck(pub String);

impl From<Stuck> for String {
    fn from(stuck: Stuck) -> String {
        stuck.0
    }
}

/// 一支程式：編號會重複使用，加上啟動時間才認得出是不是同一支。
struct Proc {
    pid: u32,
    started: u64,
    name: String,
}

pub(super) struct Pen {
    /// 自己一個單位時才有。
    unit: Option<Unit>,
    /// 弱的收法要收的程序群組。
    groups: Vec<u32>,
}

struct Unit {
    proc: PathBuf,
    /// 這個單位那一層。
    top: PathBuf,
    /// 關腳本的那一組。
    pen: PathBuf,
    /// 開之前就在的程式。
    before: BTreeSet<(u32, u64)>,
}

impl Pen {
    /// `dir` 是這次執行的資料夾。
    pub(super) fn open(order: &ProgramOrder, dir: &Path) -> Result<Pen, String> {
        let roots = Roots::real();
        let path = own_group(&roots.proc).map_err(|e| cannot(&e))?;
        if !is_own_unit() {
            let run_root = dir.parent().unwrap_or(dir);
            let unit = Names::new(run_root)
                .map_err(|e| cannot(&format!("算不出這次執行的單位名：{e}")))?
                .unit(order.job, order.run);
            if path.rsplit('/').next() == Some(unit.as_str()) {
                return Err(cannot(&format!(
                    "這支程式就在 {unit} 裡，系統卻沒給對得上的 SYSTEMD_EXEC_PID"
                )));
            }
            return Ok(Pen {
                unit: None,
                groups: Vec::new(),
            });
        }
        let top = group_dir(&roots, &path);
        let pen = top.join("checks");
        let before = list(&roots.proc, &top).map_err(|e| cannot(&e))?;
        match std::fs::create_dir(&pen) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => {
                return Err(cannot(&format!("{}：{e}", pen.display())));
            }
            _ => {}
        }
        let unit = Unit {
            proc: roots.proc,
            top,
            pen,
            before: before.into_iter().map(|p| (p.pid, p.started)).collect(),
        };
        // 先搬進搬出一次：搬不動的在腳本跑之前就停下。
        move_into(&unit.pen).map_err(|e| cannot(&e))?;
        move_into(&unit.top).map_err(|e| cannot(&e))?;
        Ok(Pen {
            unit: Some(unit),
            groups: Vec::new(),
        })
    }

    /// 在關住的那一組裡起腳本。外層的錯是關不住；裡層的錯是腳本自己起不來。
    pub(super) fn spawn(&mut self, cmd: &mut Command) -> Result<std::io::Result<Child>, String> {
        if let Some(unit) = &self.unit {
            move_into(&unit.pen).map_err(|e| lost(&e))?;
        }
        let child = spawn_retrying_busy(cmd);
        let back = match &self.unit {
            Some(unit) => move_into(&unit.top),
            None => Ok(()),
        };
        if back.is_err() {
            // 自己還在 `checks` 裡：不能整組收，會連自己一起收掉、沒有結果，被當成不見了重派。改收腳本那個程序群組。
            self.unit = None;
        }
        if self.unit.is_none() {
            self.groups.extend(child.iter().map(Child::id));
        }
        back.map(|()| child).map_err(|e| lost(&e))
    }

    /// 把腳本留下的全部收掉。回錯就是還有活著的，或查不出來。
    pub(super) fn shut(&mut self) -> Result<(), Stuck> {
        let Some(unit) = &self.unit else {
            for group in self.groups.drain(..) {
                kill_group(group);
            }
            return Ok(());
        };
        let bad = |e: String| Stuck(lost(&e));
        let kill = unit.pen.join("cgroup.kill");
        std::fs::write(&kill, "1").map_err(|e| bad(format!("寫不進 {}：{e}", kill.display())))?;
        let until = Instant::now() + DRAIN;
        while !is_empty(&unit.pen).map_err(bad)? {
            if Instant::now() >= until {
                let left = list(&unit.proc, &unit.pen).map_err(bad)?;
                return Err(Stuck(format!(
                    "檢查腳本留下的程式過了 {} 秒還沒結束：{}，這次結果不算。先看檢查腳本為什麼要開它，改掉再跑一次。",
                    DRAIN.as_secs(),
                    named(&left)
                )));
            }
            std::thread::sleep(LOOK);
        }
        let mut left = list(&unit.proc, &unit.top).map_err(bad)?;
        left.retain(|p| !unit.before.contains(&(p.pid, p.started)));
        if left.is_empty() {
            return Ok(());
        }
        Err(Stuck(format!(
            "檢查腳本留下的程式收不掉：{}。它搬到 foreman 收不到的地方，還可能改東西，這次結果不算。先看檢查腳本為什麼要這樣開程式，改掉再跑一次。",
            named(&left)
        )))
    }
}

fn cannot(why: &str) -> String {
    format!(
        "沒跑檢查：開不出關住檢查腳本的那一組（{why}），留下的程式會收不乾淨。把這個原因排除後再試一次。"
    )
}

/// 一開始關得住、後來不行（腳本可能已經跑過，不能叫人直接再試）。
fn lost(why: &str) -> String {
    format!(
        "關不住檢查腳本了（{why}），留下的程式會收不乾淨，這次結果不算。先看檢查腳本有沒有動到關住它的那一組，改掉再跑一次。"
    )
}

/// 把自己（整支程式）搬進 `group`。
fn move_into(group: &Path) -> Result<(), String> {
    let at = group.join("cgroup.procs");
    std::fs::write(&at, "0").map_err(|e| format!("{}：{e}", at.display()))
}

/// 這支程式是不是系統直接起的、自己一個單位（見檔頭）。
fn is_own_unit() -> bool {
    let me = std::process::id().to_string();
    std::env::var("SYSTEMD_EXEC_PID").ok().as_deref() == Some(me.as_str())
}

fn group_dir(roots: &Roots, path: &str) -> PathBuf {
    (roots.sys.join("fs/cgroup")).join(path.trim_start_matches('/'))
}

/// 自己這個單位在系統裡的資料夾；不是自己一個單位（測試直接叫函式）、或讀不到時是 `None`。
pub(crate) fn own_unit() -> Option<PathBuf> {
    let roots = Roots::real();
    let path = own_group(&roots.proc).ok()?;
    is_own_unit().then(|| group_dir(&roots, &path))
}

/// 自己在哪一組：`/` 開頭的路徑。
fn own_group(proc: &Path) -> Result<String, String> {
    let file = proc.join("self/cgroup");
    let text =
        std::fs::read_to_string(&file).map_err(|e| format!("讀不到 {}：{e}", file.display()))?;
    (text.lines())
        .find_map(|l| l.strip_prefix("0::/"))
        .map(|path| format!("/{path}"))
        .ok_or_else(|| format!("{} 格式不對", file.display()))
}

/// 這一組空了沒（含往下每一層）。
fn is_empty(group: &Path) -> Result<bool, String> {
    let file = group.join("cgroup.events");
    let text =
        std::fs::read_to_string(&file).map_err(|e| format!("讀不到 {}：{e}", file.display()))?;
    Ok(text.lines().any(|l| l == "populated 0"))
}

/// 讀到一半那一組或那支程式剛好不見了。
fn vanished(e: &Error) -> bool {
    e.kind() == ErrorKind::NotFound || matches!(e.raw_os_error(), Some(libc::ENODEV | libc::ESRCH))
}

/// 列 `top` 與往下每一層裡的程式。
fn list(proc: &Path, top: &Path) -> Result<Vec<Proc>, String> {
    let mut out = Vec::new();
    let mut groups = vec![top.to_path_buf()];
    while let Some(group) = groups.pop() {
        let bad = |e: Error| format!("列不出 {} 裡的程式：{e}", group.display());
        // 最上面那一層不見了不算剛好：當成錯，不能回「沒有程式」。
        let gone = |e: &Error| group.as_path() != top && vanished(e);
        let pids = match std::fs::read_to_string(group.join("cgroup.procs")) {
            Ok(text) => text,
            Err(e) if gone(&e) => continue,
            Err(e) => return Err(bad(e)),
        };
        for pid in pids.lines() {
            out.extend(read_proc(proc, pid)?);
        }
        let entries = match std::fs::read_dir(&group) {
            Ok(entries) => entries,
            Err(e) if gone(&e) => continue,
            Err(e) => return Err(bad(e)),
        };
        for entry in entries {
            match entry.and_then(|e| Ok((e.file_type()?.is_dir(), e.path()))) {
                Ok((true, path)) => groups.push(path),
                Ok((false, _)) => {}
                Err(e) if vanished(&e) => {}
                Err(e) => return Err(bad(e)),
            }
        }
    }
    Ok(out)
}

/// 讀一支程式的名字與啟動時間；剛好結束了回 `None`。
fn read_proc(proc: &Path, pid: &str) -> Result<Option<Proc>, String> {
    let file = proc.join(pid).join("stat");
    let stat = match std::fs::read(&file) {
        Ok(stat) => String::from_utf8_lossy(&stat).into_owned(),
        Err(e) if vanished(&e) => return Ok(None),
        Err(e) => return Err(format!("讀不到 {}：{e}", file.display())),
    };
    // `<編號> (<程式名>) <狀態> …`：程式名裡可能有空白與括號，從最後一個 `)` 切。啟動時間是整行第 22 欄，切完是第 20 個。
    let found = stat.rsplit_once(')').and_then(|(head, rest)| {
        Some(Proc {
            pid: pid.parse().ok()?,
            started: rest.split_whitespace().nth(19)?.parse().ok()?,
            name: head.split_once('(')?.1.to_string(),
        })
    });
    (found.map(Some)).ok_or_else(|| format!("{} 格式不對", file.display()))
}

/// 前幾支的名字與編號。
fn named(left: &[Proc]) -> String {
    let first: Vec<String> = (left.iter().take(NAMED))
        .map(|p| format!("{}（程式編號 {}）", p.name, p.pid))
        .collect();
    let more = if left.len() > NAMED {
        format!("等 {} 支", left.len())
    } else {
        String::new()
    };
    format!("{}{more}", first.join("、"))
}
