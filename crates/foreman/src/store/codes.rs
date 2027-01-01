//! 給人看的工作編號（`C1004`）：沿用舊看板那套字母與號碼，接著舊看板現在最大的號往下編。
//!
//! - 內部的數字（`jobs.id`）照舊當鍵；編號存在 `job_codes`，給了就不變，改種類也不變。唯一會換的：從舊看板搬來、
//!   又整批退回去的那件，同一條舊線再搬一次時，原號讓給新搬的那件。
//! - 只有常駐的 `foreman run` 發號（`Handle::number_jobs` 打開）。沒打開的（指令直接開檔、測試、開副本）完全不發，
//!   編號先空著，常駐程式開起來再補：它們不知道舊看板在哪，自己發會撞號。
//! - 跟舊看板的 `wf` 怎麼不撞號：兩邊拿同一把鎖（舊看板資料夾裡的 `.board.lock`），發完在舊看板建一個同名的
//!   **空資料夾**佔著。`wf` 發號是掃資料夾名取最大加一，所以會跳過；它只把有 `item.json` 的資料夾當成一條線，
//!   空的不會被看成線。**這些空資料夾不能刪**，刪了 `wf` 就可能發出同一號；誤刪了，重開控制程式會補建。
//! - 對舊看板只做三件事：列資料夾名、拿放鎖、建空資料夾。不讀寫裡面的檔、不刪任何東西、不建鎖檔。
//! - 一件一件做：開交易 → 寫列 → 建資料夾 → 提交。寫不進資料檔時還沒建資料夾，不會多；
//!   資料夾建好卻提交失敗才會多一個，記住那個號、下次先用它（只在這次開著期間記得）。
//! - 重試：鎖被占住、舊看板讀不到、資料庫忙的，之後任何一次寫入再試（讀不到的最快隔 `LOOK_AGAIN`）。
//!   其他的錯同一件不再試，重開控制程式再補：多半是磁碟滿或權限，每次寫入都試只會一直多資料夾。
//! - 補號出錯不影響原本那次寫入，只在標準錯誤印一行（同一個原因只印一次）。

use super::writer::DbLock;
use super::{Changed, JobId, StoreError};
use crate::cmd_board::UNDONE;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Transaction, params};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, TryLockError};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 舊看板的鎖檔。
pub(crate) const LOCK: &str = ".board.lock";
/// 舊看板讀不到時，隔這麼久才再掃一次：工人在跑時每幾秒就有一次寫入，每次都掃沒有用。
/// 調短恢復得快一點、壞掉時多掃幾次。
const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// 拆好的編號：字母與號碼。
pub type Code = (char, i64);

/// 編號的字母：C 改程式、T 討論、M 量測、P 規劃與寫文件（含管著好幾件的統籌工作）。先看工作類型，沒寫的看步驟表名。
/// 程式自己開的（查專案跑不跑得起來、步驟表改版、紅隊）放 M：性質是查一查、量一量，而且件數多，放 C 會很快吃掉號碼。
pub fn letter(work_type: Option<&str>, table: Option<&str>) -> char {
    match (work_type, table) {
        (Some("topic"), _) => 'T',
        (Some("measure"), _) => 'M',
        (Some("document"), _) => 'P',
        (Some(_), _) => 'C',
        (None, Some("project-check" | "upgrade" | "redteam")) => 'M',
        (None, Some("topic")) => 'T',
        (None, Some("lead" | "report")) => 'P',
        (None, _) => 'C',
    }
}

/// 認得的最大號碼。再大的只會是手打錯的，照著往下編會加到爆。
const MAX: i64 = 999_999_999;

/// 一個編號：字母與號碼。只收大小寫字母接正整數（`C1004`、`c1004`），開頭不能是 0、不能大過 `MAX`；其他回 `None`。
pub fn parse(text: &str) -> Option<Code> {
    let letter = text.chars().next()?.to_ascii_uppercase();
    let digits = text.get(1..)?;
    let plain = !digits.starts_with('0') && digits.bytes().all(|b| b.is_ascii_digit());
    if !"CTMP".contains(letter) || !plain {
        return None;
    }
    let num = digits.parse().ok().filter(|n| *n <= MAX)?;
    Some((letter, num))
}

/// 指令印的：有編號印編號，還沒編到印內部的數字。
pub fn label(id: JobId, code: Option<&str>) -> String {
    code.map_or_else(|| id.to_string(), str::to_string)
}

/// `foreman job <動詞> <數字>` 裡，數字是工作的那幾個動詞。`take-back`、`settle`、`split` 接的是件號，
/// `discuss`、`talk`、`blocks` 可能接塊號，不在這裡：換了會指到別的東西。
const JOB_VERBS: [&str; 18] = [
    "show",
    "start",
    "approve",
    "reject",
    "retry",
    "give",
    "drop",
    "switch",
    "switch-back",
    "criteria",
    "said",
    "attach",
    "detach",
    "wait",
    "hold-plan",
    "edit",
    "takeover",
    "conclusion-seen",
];

/// 數字後面接這幾個字（中間可以有空白）是在數東西或講時間（「工作 3 件」「等 5 分」），不是哪件工作。
const COUNTS: &str = "件個次分秒天";

/// 程式自己寫的句子裡「工作 82」與「foreman job show 82」這種寫內部數字的地方，換成給人看的編號（`C1038`）。
/// `code` 回那件的編號，還沒編到、查不到回 `None`，那一處照原樣留。
/// 只給程式組的句子用：使用者與 AI 寫的內文裡的「工作 82」可能是別的意思，不要拿來過這支。
pub fn with_codes(text: &str, mut code: impl FnMut(JobId) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, digits, after)) = next_id(rest) {
        out.push_str(before);
        let found = digits.parse().ok().and_then(&mut code);
        out.push_str(found.as_deref().unwrap_or(digits));
        rest = after;
    }
    out.push_str(rest);
    out
}

/// 下一個要換的數字：（它前面的字, 數字, 它後面的字）。沒有是 `None`。
fn next_id(text: &str) -> Option<(&str, &str, &str)> {
    let mut from = 0;
    loop {
        let (at, skip) = next_lead(&text[from..])?;
        let start = from + at + skip;
        let tail = &text[start..];
        let len = tail.bytes().take_while(u8::is_ascii_digit).count();
        let (digits, after) = tail.split_at(len);
        let counted = after
            .trim_start_matches(' ')
            .starts_with(|c| COUNTS.contains(c));
        let glued = after.starts_with(|c: char| c.is_ascii_alphanumeric());
        if len > 0 && !counted && !glued {
            return Some((&text[..start], digits, after));
        }
        from = start;
    }
}

/// 下一個「工作 」或「foreman job <動詞> 」：（從哪裡開始, 這幾個字多長）。
fn next_lead(text: &str) -> Option<(usize, usize)> {
    const WORK: &str = "工作 ";
    const JOB: &str = "foreman job ";
    let work = text.find(WORK).map(|at| (at, WORK.len()));
    let mut from = 0;
    let job = loop {
        let Some(at) = text[from..].find(JOB).map(|at| from + at) else {
            break None;
        };
        let verb_at = at + JOB.len();
        let verb = (JOB_VERBS.iter()).find(|v| text[verb_at..].starts_with(&format!("{v} ")));
        if let Some(v) = verb {
            break Some((at, JOB.len() + v.len() + 1));
        }
        from = verb_at;
    };
    match (work, job) {
        (Some(w), Some(j)) => Some(if w.0 <= j.0 { w } else { j }),
        (w, j) => w.or(j),
    }
}

/// 這個編號是哪件工作；沒有是 `None`。
pub(super) fn job_of(conn: &Connection, (letter, num): Code) -> Result<Option<JobId>, StoreError> {
    let sql = "SELECT job_id FROM job_codes WHERE letter = ?1 AND num = ?2";
    let found = conn.query_row(sql, params![letter.to_string(), num], |r| r.get(0));
    Ok(found.optional()?)
}

/// 這件的編號；還沒編到是 `None`。
pub(super) fn code_of(conn: &Connection, job: JobId) -> Result<Option<String>, StoreError> {
    let mut stmt = conn.prepare_cached("SELECT letter || num FROM job_codes WHERE job_id = ?1")?;
    Ok(stmt.query_row([job], |r| r.get(0)).optional()?)
}

/// 舊看板現在有哪些資料夾名。`all` 是 `board/` 的資料夾加 `archive/` 的全部，照 `wf` 自己的算法。
struct Names {
    all: BTreeSet<String>,
}

impl Names {
    /// 讀不到、或看起來不是舊看板（一個編號資料夾都沒有）回原因。`archive/` 不在算沒封存過，`wf` 也這樣算。
    fn read(board: &Path) -> Result<Names, String> {
        let why = |dir: &Path, e: std::io::Error| format!("讀不到 {}：{e}", dir.display());
        let list = |dir: &Path, only_dirs: bool| -> std::io::Result<Vec<String>> {
            let mut names = Vec::new();
            for entry in std::fs::read_dir(dir)? {
                let entry = entry?;
                if !only_dirs || entry.path().is_dir() {
                    names.push(entry.file_name().to_string_lossy().into_owned());
                }
            }
            Ok(names)
        };
        let mut all: BTreeSet<String> = list(board, true)
            .map_err(|e| why(board, e))?
            .into_iter()
            .collect();
        if !all.iter().any(|n| parse(n).is_some()) {
            return Err(format!(
                "{} 裡一個編號資料夾都沒有，不像舊看板",
                board.display()
            ));
        }
        let archive = board.join("archive");
        match list(&archive, false) {
            Ok(names) => all.extend(names),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(why(&archive, e)),
        }
        Ok(Names { all })
    }

    /// 這個字母現在最大的號。跟 `wf` 一樣看第一個點之前的字：`C991.bak` 也算 991。
    fn max(&self, letter: char) -> i64 {
        (self.all.iter())
            .filter_map(|n| n.strip_prefix(letter)?.split('.').next())
            .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
            .filter_map(|n| n.parse().ok())
            .filter(|n| *n <= MAX)
            .max()
            .unwrap_or(0)
    }
}

/// 一件為什麼沒編到。
enum Fail {
    /// 之後的寫入再試。
    Later(String),
    /// 這次開著期間不再試。
    Never(String),
}

impl From<rusqlite::Error> for Fail {
    fn from(e: rusqlite::Error) -> Fail {
        match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => {
                Fail::Later(format!("資料庫忙：{e}"))
            }
            _ => Fail::Never(format!("寫不進資料檔：{e}")),
        }
    }
}

/// 一件要編號的工作。
struct Job {
    id: JobId,
    letter: char,
    moved_from: Option<String>,
}

/// 發號的狀態，寫入的執行緒拿著。
pub(super) struct Numbering {
    /// 舊看板的資料夾；`None` 是沒給（測試、測試環境、開發版）：一個資料夾都不建，只看自己的表。
    board: Option<PathBuf>,
    /// 看過的最大工作編號；比它大的才是新開的。
    seen: JobId,
    /// 看過、還沒編到的。
    owed: BTreeSet<JobId>,
    /// 這次開著期間還沒檢查過「發過的號，資料夾還在不在」。
    restore: bool,
    /// 資料夾建好、卻沒寫進資料檔的號，下次先用。
    spare: BTreeMap<char, i64>,
    /// 舊看板讀不到時，這之前不再掃。
    not_until: Option<Instant>,
    /// 上次印的原因；一樣的不再印。
    said: Option<String>,
}

impl Numbering {
    pub(super) fn board(&self) -> Option<PathBuf> {
        self.board.clone()
    }

    pub(super) fn new(board: Option<PathBuf>) -> Numbering {
        Numbering {
            restore: board.is_some(),
            board,
            seen: 0,
            owed: BTreeSet::new(),
            spare: BTreeMap::new(),
            not_until: None,
            said: None,
        }
    }

    /// 替還沒有編號的工作編號，內部數字小的先。回編號變了的每一件，給畫面的通知用。
    pub(super) fn fill(&mut self, conn: &mut Connection) -> Vec<Changed> {
        let mut told = Vec::new();
        if let Err(fail) = self.round(conn, &mut told) {
            let (Fail::Later(why) | Fail::Never(why)) = fail;
            if self.said.as_ref() != Some(&why) {
                // 不用 `eprintln!`：標準錯誤被關掉時它會讓寫入的執行緒當掉。
                let _ = writeln!(std::io::stderr(), "工作編號先空著：{why}");
                self.said = Some(why);
            }
        }
        told
    }

    fn round(&mut self, conn: &mut Connection, told: &mut Vec<Changed>) -> Result<(), Fail> {
        self.look_for_new(conn)?;
        if self.owed.is_empty() && !self.restore {
            return Ok(());
        }
        if self.not_until.is_some_and(|at| Instant::now() < at) {
            return Ok(());
        }
        // 鎖拿到這一輪結束；`DbLock` 丟掉時明講放鎖。
        let held = match &self.board {
            None => None,
            Some(board) => match open_board(board) {
                Ok(held) => Some(held),
                Err(Closed::Busy) => {
                    return Err(Fail::Later("舊看板的鎖被占住，下次寫入再試".to_string()));
                }
                Err(Closed::Unreadable(why)) => {
                    self.not_until = Some(Instant::now() + LOOK_AGAIN);
                    return Err(Fail::Later(format!("{why}；讀得到之後自己補")));
                }
            },
        };
        self.not_until = None;
        let names = held.as_ref().map(|(_, names)| names);
        if let (true, Some(board), Some(names)) = (self.restore, &self.board, names) {
            restore(conn, board, names)?;
        }
        self.restore = false;
        for id in self.owed.clone() {
            match self.one(conn, id, names, told) {
                Ok(()) => {
                    self.owed.remove(&id);
                }
                Err(Fail::Never(why)) => {
                    self.owed.remove(&id);
                    return Err(Fail::Never(format!("{why}；重開控制程式再補")));
                }
                Err(later) => return Err(later),
            }
        }
        self.said = None;
        Ok(())
    }

    /// 上次看過之後新開的工作。沒有新的就只有這一句查詢。
    fn look_for_new(&mut self, conn: &Connection) -> Result<(), Fail> {
        let sql = "SELECT id, EXISTS (SELECT 1 FROM job_codes c WHERE c.job_id = jobs.id) FROM jobs \
                   WHERE id > ?1 ORDER BY id";
        let mut stmt = conn.prepare_cached(sql)?;
        let rows = stmt.query_map([self.seen], |r| Ok((r.get(0)?, r.get(1)?)))?;
        for row in rows {
            let (id, has): (JobId, bool) = row?;
            if !has {
                self.owed.insert(id);
            }
            self.seen = id;
        }
        Ok(())
    }

    /// 替一件編號。搬來的先試原號，用不了就發新號。
    fn one(
        &mut self,
        conn: &mut Connection,
        id: JobId,
        names: Option<&Names>,
        told: &mut Vec<Changed>,
    ) -> Result<(), Fail> {
        let job = job(conn, id)?;
        if let Some(code) = original(&job, names) {
            match holder(conn, code)? {
                None => {
                    let tx = conn.transaction()?;
                    put(&tx, id, code)?;
                    tx.commit()?;
                    told.push(changed(conn, id)?);
                    return Ok(());
                }
                // 整批退回去的那件讓出原號，自己換一個新號。
                Some((old, true)) => {
                    let old = self::job(conn, old)?;
                    self.fresh(conn, &old, Some((id, code)), names)?;
                    told.push(changed(conn, old.id)?);
                    told.push(changed(conn, id)?);
                    return Ok(());
                }
                Some((_, false)) => {}
            }
        }
        self.fresh(conn, &job, None, names)?;
        told.push(changed(conn, id)?);
        Ok(())
    }

    /// 給 `job` 一個新號，並在舊看板建同名的空資料夾。`then` 有值時同一筆交易把 `job` 原本的號給那一件。
    fn fresh(
        &mut self,
        conn: &mut Connection,
        job: &Job,
        then: Option<(JobId, Code)>,
        names: Option<&Names>,
    ) -> Result<(), Fail> {
        let letter = job.letter;
        let sql = "SELECT coalesce(max(num), 0) FROM job_codes WHERE letter = ?1";
        let mine: i64 = conn.query_row(sql, [letter.to_string()], |r| r.get(0))?;
        let next = mine.max(names.map_or(0, |n| n.max(letter))) + 1;
        let (mut num, mut made) = match self.spare.get(&letter) {
            Some(n) => (*n, true),
            None => (next, false),
        };
        loop {
            if num > MAX {
                let why = format!("{letter} 的號碼用完了：有打錯的 {letter}{MAX} 就拿掉");
                return Err(Fail::Never(why));
            }
            let tx = conn.transaction()?;
            match put(&tx, job.id, (letter, num)) {
                // 這個號已經有人用：換下一號，資料夾也要另外建。
                Err(e) if taken(&e) => {
                    drop(tx);
                    self.spare.remove(&letter);
                    // 留著的號比現在最大的小，加一可能踩到舊看板後來發的。
                    (num, made) = (next.max(num + 1), false);
                    continue;
                }
                other => other?,
            }
            if let Some((id, code)) = then {
                put(&tx, id, code)?;
            }
            if let (Some(board), false) = (&self.board, made) {
                let dir = board.join(format!("{letter}{num}"));
                match std::fs::create_dir(&dir) {
                    Ok(()) => made = true,
                    // 有同名的東西：不動它，換下一號。
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                        drop(tx);
                        num += 1;
                        continue;
                    }
                    Err(e) => {
                        let why = format!("建不了 {}：{e}", dir.display());
                        return Err(Fail::Never(why));
                    }
                }
            }
            return match tx.commit() {
                Ok(()) => {
                    self.spare.remove(&letter);
                    Ok(())
                }
                Err(e) => {
                    if made {
                        self.spare.insert(letter, num);
                    }
                    Err(e.into())
                }
            };
        }
    }
}

/// 舊看板用不了的兩種：鎖被占住（下次寫入就再試）、讀不到（隔一陣子再試）。
enum Closed {
    Busy,
    Unreadable(String),
}

/// 拿鎖、列名字。鎖檔不在就當讀不到，不自己建：建了也只是跟自己鎖，`wf` 用的不是這個資料夾。
fn open_board(board: &Path) -> Result<(DbLock, Names), Closed> {
    let path = board.join(LOCK);
    let file = File::open(&path)
        .map_err(|e| Closed::Unreadable(format!("舊看板的鎖檔讀不到 {}：{e}", path.display())))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(Closed::Busy),
        Err(TryLockError::Error(e)) => {
            return Err(Closed::Unreadable(format!(
                "拿不到舊看板的鎖 {}：{e}",
                path.display()
            )));
        }
    }
    let lock = DbLock(file);
    let names = Names::read(board).map_err(Closed::Unreadable)?;
    Ok((lock, names))
}

/// 發過的號，`board/` 與 `archive/` 都沒有同名的，就把空資料夾補回來（有人清掉、或搬走了）。
fn restore(conn: &Connection, board: &Path, names: &Names) -> Result<(), Fail> {
    let mut stmt = conn.prepare("SELECT letter || num FROM job_codes ORDER BY job_id")?;
    let codes = stmt.query_map([], |r| r.get::<_, String>(0))?;
    for code in codes {
        let code = code?;
        if names.all.contains(&code) {
            continue;
        }
        match std::fs::create_dir(board.join(&code)) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => {
                return Err(Fail::Later(format!("補建不了舊看板的 {code}：{e}")));
            }
            _ => {}
        }
    }
    Ok(())
}

/// 讀這件編號要看的：字母照工作類型，沒寫的照凍結那份步驟表的名字。凍結內容壞掉的當沒有名字。
fn job(conn: &Connection, id: JobId) -> Result<Job, Fail> {
    let sql = "SELECT j.work_type, j.moved_from, \
               CASE WHEN json_valid(CAST(s.body AS TEXT)) \
               THEN json_extract(CAST(s.body AS TEXT), '$.table.name') END \
               FROM jobs j LEFT JOIN snapshots s ON s.fingerprint = j.fingerprint WHERE j.id = ?1";
    let job = conn.query_row(sql, [id], |r| {
        let kind: Option<String> = r.get(0)?;
        // 名字不是字串的（只會是手改過的）當沒有。
        let table: Option<String> = r.get(2).ok();
        Ok(Job {
            id,
            letter: letter(kind.as_deref(), table.as_deref()),
            moved_from: r.get(1)?,
        })
    })?;
    Ok(job)
}

/// 從舊看板搬來的原號。舊看板真的有完全同名的資料夾才算：手打的 `--moved-from C99999` 照用的話，
/// 之後的號全從十萬往下編。沒給舊看板時沒得查，格式對就算。
fn original(job: &Job, names: Option<&Names>) -> Option<Code> {
    let from = job.moved_from.as_deref()?;
    let code = parse(from).filter(|_| from.starts_with(|c: char| c.is_ascii_uppercase()))?;
    names.is_none_or(|n| n.all.contains(from)).then_some(code)
}

/// 這個號現在是哪件拿著，那件是不是整批退回舊看板的。
fn holder(conn: &Connection, (letter, num): Code) -> Result<Option<(JobId, bool)>, Fail> {
    let sql = "SELECT j.id, j.place = 'dropped' AND j.dropped_reason IS ?3 FROM job_codes c \
               JOIN jobs j ON j.id = c.job_id WHERE c.letter = ?1 AND c.num = ?2";
    let found = conn.query_row(sql, params![letter.to_string(), num, UNDONE], |r| {
        Ok((r.get(0)?, r.get(1)?))
    });
    Ok(found.optional()?)
}

fn put(tx: &Transaction, id: JobId, (letter, num): Code) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO job_codes (job_id, letter, num) VALUES (?1, ?2, ?3) \
         ON CONFLICT (job_id) DO UPDATE SET letter = excluded.letter, num = excluded.num",
        params![id, letter.to_string(), num],
    )?;
    Ok(())
}

/// 同字母同號碼已經有一列（`UNIQUE` 擋下的那種）。
fn taken(e: &rusqlite::Error) -> bool {
    e.sqlite_error()
        .is_some_and(|e| e.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE)
}

/// 版本號沒變，照現在的發：畫面收到就重拿那一包。
fn changed(conn: &Connection, job: JobId) -> Result<Changed, Fail> {
    let sql = "SELECT version FROM jobs WHERE id = ?1";
    let version = conn.query_row(sql, [job], |r| r.get(0))?;
    Ok(Changed::Job { job, version })
}
