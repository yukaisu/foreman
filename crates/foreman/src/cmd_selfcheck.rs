//! `foreman selfcheck`：換新版之前，用這一版程式拿資料檔的副本試一遍改版與讀回，過了才換。
//!
//! 照順序：拿試跑自己的鎖 → 複製（唯讀、不掛資料檔的鎖，控制程式開著也能跑）→ 對副本開一次寫入的那一支
//! （跟真的換上去時對原檔做的一樣：認檔、比版本、升級）→ 唯讀讀回每件工作、凍結的表、還沒做的事、執行紀錄、
//! 還沒結束的工作的歷史 → 判定。每做完一步印一行。原本的資料檔從頭到尾只被唯讀開過；原檔不在、不是 foreman 的檔、
//! 空檔時連試跑的資料夾都不建。
//!
//! 結束碼從 `exit.rs` 拿：0 過了、1 沒過（重跑一樣，要改程式或先處理那幾件）、2 參數或資料檔錯、
//! 75 沒試成（副本寫不出來、另一個試跑正在跑；等一下再跑）。不重試：四種都直接回，由下指令的人決定。
//!
//! 已結束（做完、取消）的工作凍結的表讀不回來只印一行、不擋：它們不會再照表走。
//! 刻意不處理：試跑過了之後、真的換上去之前，資料檔又多了新工作——新工作是舊版照同一套檢查凍結的，
//! 新版讀不回的機會跟試跑時那幾件一樣，但沒驗到；副本那一刻之後原檔的變化都不在試跑裡。

use crate::cmd_job;
use crate::cmd_table::say;
use crate::exit;
use crate::inbox::door::{NoteSent, send_note};
use crate::store::read::{self, CopyError, Reader};
use crate::store::writer::{self, Writer};
use crate::store::{JobId, Read, StoreError, schema};
use crate::who;
use foreman_core::decide::Status;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// 副本旁邊會出現的三個檔；清掉上次留下的、過了刪掉的都只碰這三個名字。
const COPY_FILES: [&str; 3] = ["copy.db", "copy.db-wal", "copy.db-shm"];

/// 過了的時候讀到的數字。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// 複製時副本的結構版本。
    pub from: i64,
    /// 這一版程式懂到第幾版（改版後的版本）。
    pub to: i64,
    pub jobs: usize,
    /// 還沒結束（不是做完、取消）的件數。
    pub open: usize,
    /// 凍結的步驟表幾份（去重後）。
    pub tables: usize,
    /// 其中只有已結束的工作在用、這一版讀不回的幾份。
    pub done_unreadable: usize,
    pub effects: usize,
    /// 過了之後副本刪不掉時的原因（判定不變，告訴人副本還在）。
    pub left_copy: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Passed(Summary),
    /// 這一版不能換；`why` 一項一行，副本留在 `kept`。
    NotPassed {
        why: Vec<String>,
        kept: PathBuf,
    },
    /// 沒試成，等一下再跑。
    NotTried(String),
    /// 資料檔不在、不是 foreman 的檔、空檔。
    BadInput(String),
}

pub fn main(args: &[OsString], usage: &str) -> u8 {
    let flag = match parse(args) {
        Ok(f) => f,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return exit::BAD_INPUT;
        }
    };
    let home = std::env::var_os("HOME");
    let Some(db) = cmd_job::db_path(flag.as_deref(), std::env::var_os("XDG_DATA_HOME"), home)
    else {
        eprintln!("找不到資料檔在哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return exit::BAD_INPUT;
    };
    match check(&db, &mut |line| say(line)) {
        Verdict::Passed(s) => {
            let copy = match &s.left_copy {
                None => "副本已刪掉。".to_string(),
                Some(why) => format!("副本沒刪掉：{why}"),
            };
            // 交給控制程式那行印在判定之前：判定一直是最後一行。
            tell_daemon(&db, None);
            say(&format!(
                "過了：可以換成這一版（讀了 {} 件工作、{} 份步驟表）。{copy}",
                s.jobs, s.tables
            ));
            exit::OK
        }
        Verdict::NotPassed { why, kept } => {
            for w in &why {
                say(&format!("  {w}"));
            }
            tell_daemon(&db, Some(note_text(&why)));
            say(&format!(
                "沒過：不要換成這一版。原本的資料檔沒動；副本留在 {} 給你查。",
                kept.display()
            ));
            exit::NOT_PASSED
        }
        Verdict::NotTried(why) => {
            say(&format!("沒試成：{why}。原本的資料檔沒動，等一下再跑。"));
            exit::TRY_AGAIN
        }
        Verdict::BadInput(why) => {
            eprintln!("{why}");
            exit::BAD_INPUT
        }
    }
}

/// 頁頂「換新版沒換成」那行的原文：第一項原因，多的只寫還有幾項。
pub fn note_text(why: &[String]) -> String {
    let first = why.first().map_or("原因沒寫", String::as_str);
    match why.len() {
        0 | 1 => format!("試跑沒過：{first}；舊版照跑"),
        n => format!(
            "試跑沒過：{first}（還有 {} 項，看試跑印的）；舊版照跑",
            n - 1
        ),
    }
}

/// 試跑結果交給開著的控制程式，新首頁頁頂才看得到（`Some` 開「換新版沒換成」、`None` 收）；判定與結束碼不變。
/// 不開原檔（見 `inbox::door::send_note`）。工人起的 AI 下這個指令不送：頁頂提醒是給人看的系統狀態。
fn tell_daemon(db: &Path, note: Option<String>) {
    let open = note.is_some();
    match send_note(db, note) {
        NoteSent::Written if open => say("已交給開著的控制程式：新首頁頁頂會寫「換新版沒換成」"),
        NoteSent::Written => say("已交給開著的控制程式：新首頁頁頂「換新版沒換成」那行收掉了"),
        NoteSent::NoDaemon => say("控制程式沒開，網頁不會顯示這次結果"),
        // 認出是工作裡的 AI 下的（`send_note` 先判）：沒連控制程式，不說「交了沒成」。
        NoteSent::NotWritten(why) if why.starts_with(who::REFUSED) => {
            say(&format!("{why}網頁不會顯示這次結果"));
        }
        NoteSent::NotWritten(why) => say(&format!(
            "交給開著的控制程式沒成（{why}），網頁不會顯示這次結果"
        )),
    }
}

/// 只收 `--db <資料檔>`。
fn parse(args: &[OsString]) -> Result<Option<PathBuf>, String> {
    let mut db = None;
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match flag.to_string_lossy().as_ref() {
            "--db" => match it.next() {
                Some(v) if !v.to_string_lossy().starts_with("--") && db.is_none() => {
                    db = Some(PathBuf::from(v));
                }
                Some(v) if !v.to_string_lossy().starts_with("--") => {
                    return Err("--db 給了兩次".to_string());
                }
                _ => return Err("--db 後面要接一個值".to_string()),
            },
            other => return Err(format!("不認得的參數：{other}")),
        }
    }
    Ok(db)
}

/// 試跑。每做完一步把那一行交給 `say`（一千件時讀回要一陣子，先印的讓人看得出有在跑）；
/// 判定與原因放在回傳值，由呼叫的決定怎麼印。
pub fn check(db: &Path, say: &mut dyn FnMut(&str)) -> Verdict {
    let latest = schema::latest(schema::steps());
    if let Err(e) = read::check_source(db) {
        // 原檔有問題就不建試跑的資料夾，旁邊不留東西。
        return Verdict::BadInput(e.to_string());
    }
    say(&format!(
        "試跑：用這一版（懂到第 {latest} 版）試資料檔的副本，原本的資料檔不動"
    ));
    let dir = writer::beside(db, ".selfcheck");
    // 鎖拿著到這個函式結束；鎖檔不刪（刪了別人可能正拿著，理由同 `Writer::open`）。
    let _lock = match take_lock(&dir) {
        Ok(lock) => lock,
        Err(why) => return Verdict::NotTried(why),
    };
    for name in COPY_FILES {
        if let Err(why) = remove(&dir.join(name)) {
            return Verdict::NotTried(format!("上次留下的副本{why}"));
        }
    }
    let copy = dir.join("copy.db");

    // 1. 複製
    let (from, count) = match read::copy_to(db, &copy) {
        Ok(v) => v,
        Err(CopyError::Source(e)) => return Verdict::BadInput(e.to_string()),
        Err(CopyError::Copy(e) | CopyError::Damaged(e)) => {
            return Verdict::NotTried(format!("副本寫不出來（{}）：{e}", copy.display()));
        }
    };
    say(&format!(
        "  複製：{}（第 {from} 版、{count} 件工作）→ {}",
        db.display(),
        copy.display()
    ));
    let not_passed = |why: Vec<String>| Verdict::NotPassed {
        why,
        kept: copy.clone(),
    };

    // 2. 改版：跟真的換上去時對原檔做的一樣。開好就丟掉（寫入的執行緒結束、鎖放掉）。
    match Writer::open(&copy, cmd_job::clock()) {
        Ok(w) => drop(w),
        // 讀寫檔案出錯（磁碟滿、權限）、副本的鎖被拿著：跟這一版好不好無關，等一下再跑。
        Err(e @ (StoreError::Io(_) | StoreError::Locked { .. })) => {
            return Verdict::NotTried(format!("改版時副本寫不進去：{e}"));
        }
        Err(e) => {
            return not_passed(vec![format!(
                "改版：第 {from} 版 → 第 {latest} 版失敗：{e}"
            )]);
        }
    }
    say(&if from == latest {
        format!("  改版：已經是第 {latest} 版，不用改")
    } else if from + 1 == latest {
        format!("  改版：第 {from} 版 → 第 {latest} 版，跑了第 {latest} 號改版檔")
    } else {
        format!(
            "  改版：第 {from} 版 → 第 {latest} 版，跑了第 {} 到第 {latest} 號改版檔",
            from + 1
        )
    });

    // 3. 讀回
    match read_back(&copy, count) {
        Ok((summary_line, mut summary)) => {
            summary.from = from;
            summary.to = latest;
            say(&summary_line);
            if summary.done_unreadable > 0 {
                say(&format!(
                    "  另有 {} 份已結束工作的步驟表這一版讀不回，不擋（它們不會再照表走）",
                    summary.done_unreadable
                ));
            }
            summary.left_copy = COPY_FILES
                .iter()
                .find_map(|name| remove(&dir.join(name)).err());
            Verdict::Passed(summary)
        }
        Err(why) => not_passed(why),
    }
}

/// 建試跑的資料夾（0700：副本裡有全部工作的內容）並拿 `selfcheck.lock`。
fn take_lock(dir: &Path) -> Result<File, String> {
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)))
        .map_err(|e| format!("建不了試跑的資料夾 {}：{e}", dir.display()))?;
    let path = dir.join("selfcheck.lock");
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("開不了 {}：{e}", path.display()))?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(std::fs::TryLockError::WouldBlock) => {
            Err(format!("另一個試跑正在跑（拿著 {}）", path.display()))
        }
        Err(std::fs::TryLockError::Error(e)) => Err(format!("拿不到 {}：{e}", path.display())),
    }
}

/// 刪一個檔；本來就不在不算錯。
fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("刪不掉 {}：{e}", path.display())),
    }
}

fn finished(status: &Status) -> bool {
    matches!(status, Status::Done | Status::Cancelled)
}

/// 唯讀讀回副本。全部讀完才回，沒過的原因一項一行；過了回那一行經過與數字（`from`、`to` 由呼叫的填）。
///
/// 讀的是換上去之後巡查與指令一定會讀的幾樣：每件工作（連凍結的表）、還沒做的事、還沒結束的執行、
/// 還沒結束的工作的歷史。巡查另外還有幾種查法（`start_candidates`、`handed_times`、`waiting_parents`），
/// 讀的是同幾張表的欄位，這裡沒一一叫；之後加了新的表或讀法，要想一下這裡要不要跟著讀。
/// 件數只比 `jobs`：改版悄悄刪掉還沒做的事、執行紀錄、歷史的列，試跑看不出來（要比就得逐表數，等真的有改版會動這幾張表時再加）。
fn read_back(copy: &Path, count: i64) -> Result<(String, Summary), Vec<String>> {
    let fatal = |what: &str, e: StoreError| vec![format!("讀回：{what}：{e}")];
    let reader = Reader::open(copy).map_err(|e| fatal("開不了改版後的副本", e))?;
    let jobs = reader.jobs().map_err(|e| fatal("工作讀不完", e))?;
    let mut why = Vec::new();

    let got = i64::try_from(jobs.len()).unwrap_or(i64::MAX);
    if got != count {
        why.push(if got < count {
            format!(
                "改版後工作少了 {} 件（複製時 {count} 件，改版後讀到 {got} 件）",
                count - got
            )
        } else {
            format!("改版後工作件數對不上（複製時 {count} 件，改版後讀到 {got} 件）")
        });
    }

    // 每份凍結的表被哪幾件用、那幾件是不是都結束了。
    let mut users: BTreeMap<String, Vec<(JobId, bool)>> = BTreeMap::new();
    let mut open_jobs = Vec::new();
    for read in &jobs {
        match read {
            Read::Ok(r) => {
                let done = finished(&r.row.job.status);
                if !done {
                    open_jobs.push(r.row.id);
                }
                users
                    .entry(r.row.fingerprint.clone())
                    .or_default()
                    .push((r.row.id, done));
            }
            // 狀態讀不出來的不知道結束了沒有，一律算還沒結束：擋。
            Read::Unreadable(u) => {
                why.push(format!("工作 #{} 這一版讀不回來：{}", u.id, u.error));
                users
                    .entry(u.fingerprint.clone())
                    .or_default()
                    .push((u.id, false));
            }
        }
    }
    let mut done_unreadable = 0;
    for (fingerprint, used_by) in &users {
        if reader.frozen(fingerprint).is_err() && used_by.iter().all(|(_, done)| *done) {
            // 還沒結束的在用的話，`jobs()` 已經把那件標成讀不回、上面記過了。
            done_unreadable += 1;
        }
    }

    let effects = reader
        .open_effects()
        .map_err(|e| fatal("還沒做的事讀不完", e))?;
    let bad_effects: BTreeSet<String> = effects
        .iter()
        .filter_map(|e| {
            e.effect
                .as_ref()
                .err()
                .map(|err| format!("還沒做的事第 {} 筆（工作 #{}）讀不懂：{err}", e.id, e.job))
        })
        .collect();
    why.extend(bad_effects);
    if let Err(e) = reader.open_runs() {
        why.push(format!("執行紀錄讀不完：{e}"));
    }
    for id in &open_jobs {
        if let Err(e) = reader.history(*id) {
            why.push(format!("工作 #{id} 的歷史讀不完：{e}"));
        }
    }
    if !why.is_empty() {
        return Err(why);
    }
    let summary = Summary {
        from: 0,
        to: 0,
        jobs: jobs.len(),
        open: open_jobs.len(),
        tables: users.len(),
        done_unreadable,
        effects: effects.len(),
        left_copy: None,
    };
    let line = format!(
        "  讀回：{} 件工作都讀得回來（還沒結束的 {} 件）；凍結的步驟表 {} 份、還沒做的事 {} 筆、執行紀錄都讀得回來",
        summary.jobs, summary.open, summary.tables, summary.effects
    );
    Ok((line, summary))
}
