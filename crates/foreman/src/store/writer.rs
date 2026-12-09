//! 寫資料檔的唯一一條路：鎖、寫入的執行緒、開工作；一件事發生時的寫入交給 `apply.rs`，用這裡開好的連線。
//! 整個 repo 只有這裡開「可寫」的連線。
//!
//! - 鎖：資料檔路徑後面加 `.lock` 的小檔，用作業系統的檔案鎖，同時只有一支程式掛得上；
//!   程式結束或被砍，鎖自動放掉。鎖在開資料庫之前拿，跟著寫入的執行緒一直拿到它結束。
//! - 寫入由一條執行緒一次做一件，別人把要求排隊送給它。它不讀檔：開工作要的凍結內容由送要求的人先備好。
//! - 寫成功之後才發「資料變了」的通知，失敗不發。標一筆要做的事做完（`mark_done`）是記帳，
//!   只改 `effects`、不動工作那一列，所以版本號不加、也不發通知。訂閱和寫入走同一條佇列，先訂閱就一定收得到之後那一則。
//! - 不重試：寫入失敗（磁碟滿、檔壞掉）重做一次結果不會不一樣，直接把錯誤回給送要求的人。
//!   被拒絕的事（`Refused`、`Stale`）也不重試：重送一樣會被拒絕，由送的人重新讀過再決定。
//!   照設計不會碰到「資料庫忙」（寫入只有這一條連線，別人只讀，WAL 下讀不擋寫）；
//!   rusqlite 預設遇到忙自己等最多 5 秒，這個預設留著，真的逾時就當一般錯誤回出去。
//! - `after` 指到已經做完的工作等於不用等；指到已經取消的照樣開得成，按過開始後由巡查停下等你
//!   （規則在 `foreman_core::start`）。刻意不擋：有人繞過程式、直接拿別的工具改資料檔。
//! - 寫入的執行緒刻意不印任何摘要行：它沒有自己的輸出，常駐那條線加。
//! - 記帳（`Handle::ledger`）只改每次執行那一列，成功也不發通知、不加版本號。它跟交結果、重派走同一條
//!   寫入的執行緒，一件一件做，所以一列收尾之後才到的記帳改不到它（條件帶 `ended_at IS NULL`）。

use super::schema::{self, MIGRATIONS};
use super::{
    Act, Actor, Applied, Changed, EditAct, EffectId, JobId, Ledger, LedgerAct, Millis, MoveAct,
    NewJob, Opening, StoreError, Words, apply,
};
use foreman_core::decide::{self, Event, Note, Refusal, Status};
use foreman_core::place::Place;
use foreman_core::snapshot;
use foreman_core::start::{self, Gate, Waited};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::JoinHandle;

/// 現在幾點；測試傳固定的時間。
pub type Clock = Box<dyn Fn() -> Millis + Send>;

enum Request {
    OpenJob(Box<NewJob>, SyncSender<Result<JobId, StoreError>>),
    Apply(Box<Act>, SyncSender<Result<Applied, StoreError>>),
    Move(Box<MoveAct>, SyncSender<Result<Applied, StoreError>>),
    Edit(Box<EditAct>, SyncSender<Result<Applied, StoreError>>),
    /// 標一筆要做的事做完了。記帳類：只改 effects，不動 jobs、不發通知。
    MarkDone(EffectId, SyncSender<Result<(), StoreError>>),
    Subscribe(Sender<Changed>),
    /// 記帳：只改每次執行那一列，成功也不發通知。
    Ledger(Box<LedgerAct>, SyncSender<Result<bool, StoreError>>),
    Shutdown,
}

/// 擁有寫入的執行緒。丟掉時叫它結束並等它結束（鎖跟著放掉）。
pub struct Writer {
    tx: Sender<Request>,
    thread: Option<JoinHandle<()>>,
}

/// 給別的執行緒送要求用。
#[derive(Clone)]
pub struct Handle {
    tx: Sender<Request>,
}

/// 鎖檔的路徑：資料檔真正的位置後面加 `.lock`。同一個檔換一條路徑開（符號連結、相對路徑）
/// 也要對到同一個鎖檔，所以先找出檔真正在哪；檔還不在時找它所在資料夾真正在哪。
/// 刻意不處理：資料檔本身是指向還不存在的檔的連結時，連結與目標各對到一把鎖（要先特地放這種連結才會碰到）。
pub fn lock_path(db: &Path) -> PathBuf {
    let real = db
        .canonicalize()
        .ok()
        .or_else(|| {
            let dir = db.parent().filter(|p| !p.as_os_str().is_empty());
            Some(
                dir.unwrap_or(Path::new("."))
                    .canonicalize()
                    .ok()?
                    .join(db.file_name()?),
            )
        })
        .unwrap_or_else(|| db.to_path_buf());
    let mut name = real.into_os_string();
    name.push(".lock");
    PathBuf::from(name)
}

impl Writer {
    /// 照順序：拿鎖 → 開連線 → 不是 foreman 的檔就停 → 看結構版本（比程式新就回 TooNew；到這裡還沒寫過檔）→ 設 WAL 與 synchronous
    /// → 升級（migrate 自己關、開外鍵）→ 起執行緒。任何一步失敗都不起執行緒。
    /// 鎖檔在認檔之前就建（鎖要在開資料庫之前拿），所以被拒絕時旁邊會留一個空的 `.lock`：
    /// 它是這支程式自己的鎖檔、不是那個檔的一部分，刻意不刪（刪了別人可能正拿著它）。
    pub fn open(path: &Path, clock: Clock) -> Result<Writer, StoreError> {
        let lock_file = lock_path(path);
        let mut lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_file)
            .map_err(|e| StoreError::Io(format!("開不了鎖檔 {}：{e}", lock_file.display())))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(StoreError::Locked { lock_file });
            }
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(StoreError::Io(format!(
                    "拿不到鎖 {}：{e}",
                    lock_file.display()
                )));
            }
        }
        // 只給人看是誰拿著，程式不讀它；寫不進去不影響鎖。
        let _ = lock
            .set_len(0)
            .and_then(|()| writeln!(lock, "{}", std::process::id()));

        let mut conn = Connection::open(path)?;
        // 先認是不是 foreman 的檔，再看結構版本：別支程式的檔結構版本很大時，該說「不是 foreman 的」，
        // 不是叫人去升級。這一步拿掉 `tests/store_open.rs` 的「別支程式的檔」那支會紅。
        if schema::foreign(&conn)? {
            return Err(schema::foreign_error(path));
        }
        schema::refuse_newer(&conn, MIGRATIONS)?;
        // WAL：寫的時候別人照樣讀得到。不支援的檔案系統上 SQLite 會悄悄留在別的模式，所以讀回來確認。
        conn.pragma_update(None, "journal_mode", "WAL")?;
        let mode: String = conn.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::Db(format!(
                "資料檔開不了 WAL 模式（現在是 {mode}），寫的時候別人會讀不到，不開"
            )));
        }
        // FULL：每筆寫完等磁碟確認。這支程式一秒寫不到幾筆，選最保守的；量到寫入變成瓶頸再放開。
        conn.pragma_update(None, "synchronous", "FULL")?;
        schema::migrate(&mut conn, MIGRATIONS)?;

        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("foreman-store-writer".to_string())
            .spawn(move || serve(conn, lock, clock, rx))
            .map_err(|e| StoreError::Io(format!("起不了寫入的執行緒：{e}")))?;
        Ok(Writer {
            tx,
            thread: Some(thread),
        })
    }

    pub fn handle(&self) -> Handle {
        Handle {
            tx: self.tx.clone(),
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.tx.send(Request::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Handle {
    /// 開一件工作。`Opening::Undecided` 停在「等開始」、去處還沒決定；`Opening::StartNow` 去處本週、
    /// 算按過開始，同一筆寫入裡就開始走。回新工作的編號。
    pub fn open_job(&self, new: NewJob) -> Result<JobId, StoreError> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.tx
            .send(Request::OpenJob(Box::new(new), reply))
            .map_err(|_| StoreError::Closed)?;
        answer.recv().map_err(|_| StoreError::Closed)?
    }

    /// 這件工作發生了一件事：照凍結的表算、連走到要等外面、一次寫進去。人按的帶他看到的版本號，
    /// 對不上回 `Stale`；照表不收回 `Refused`。被拒絕時什麼都沒寫、不發通知。
    pub fn apply(&self, act: Act) -> Result<Applied, StoreError> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.tx
            .send(Request::Apply(Box::new(act), reply))
            .map_err(|_| StoreError::Closed)?;
        answer.recv().map_err(|_| StoreError::Closed)?
    }

    /// 改去處或按〔開始〕。人按的帶他看到的版本號，對不上回 `Stale`；現在不能這樣動回 `Refused`。
    /// 被拒絕時什麼都沒寫、不發通知。
    pub fn move_job(&self, act: MoveAct) -> Result<Applied, StoreError> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.tx
            .send(Request::Move(Box::new(act), reply))
            .map_err(|_| StoreError::Closed)?;
        answer.recv().map_err(|_| StoreError::Closed)?
    }

    /// 改標題或主線。人按的帶他看到的版本號，對不上回 `Stale`；改成跟現在一樣回 `Refused(NotNow)`；
    /// 狀態讀不回來回 `BadState`。被拒絕時什麼都沒寫、不發通知。
    pub fn edit_job(&self, act: EditAct) -> Result<Applied, StoreError> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.tx
            .send(Request::Edit(Box::new(act), reply))
            .map_err(|_| StoreError::Closed)?;
        answer.recv().map_err(|_| StoreError::Closed)?
    }

    /// 標一筆要做的事做完了。只改 `effects`：工作的版本號不加、不發通知；已經標過的再標一次照樣回 Ok、
    /// 時間留第一次的。沒有這筆回 `NoSuchEffect`。
    pub fn mark_done(&self, effect: EffectId) -> Result<(), StoreError> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.tx
            .send(Request::MarkDone(effect, reply))
            .map_err(|_| StoreError::Closed)?;
        answer.recv().map_err(|_| StoreError::Closed)?
    }

    /// 記帳：借出、續期、標成不在。回 `true` 是改到那一列；`false` 是這次執行已經結束或沒有這一列
    /// （呼叫的一方靠它判斷「已經結束，不要起工人」，所以不當成錯）。不加版本號、不發通知。
    pub fn ledger(&self, act: LedgerAct) -> Result<bool, StoreError> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.tx
            .send(Request::Ledger(Box::new(act), reply))
            .map_err(|_| StoreError::Closed)?;
        answer.recv().map_err(|_| StoreError::Closed)?
    }

    /// 之後每次寫成功都收到一則通知。
    pub fn subscribe(&self) -> Result<Receiver<Changed>, StoreError> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(Request::Subscribe(tx))
            .map_err(|_| StoreError::Closed)?;
        Ok(rx)
    }
}

/// 寫入的執行緒。`lock` 拿在這裡，連線關掉之後才放。
fn serve(mut conn: Connection, lock: File, clock: Clock, rx: Receiver<Request>) {
    let mut subscribers: Vec<Sender<Changed>> = Vec::new();
    while let Ok(request) = rx.recv() {
        match request {
            Request::OpenJob(new, reply) => {
                let result = insert_job(&mut conn, clock(), &new);
                if let Ok(job) = result {
                    let changed = Changed { job, version: 1 };
                    subscribers.retain(|s| s.send(changed).is_ok());
                }
                let _ = reply.send(result);
            }
            Request::Apply(act, reply) => {
                let result = apply::apply(&mut conn, clock(), &act);
                notify(&mut subscribers, act.job, &result);
                let _ = reply.send(result);
            }
            Request::Move(act, reply) => {
                let result = apply::move_job(&mut conn, clock(), &act);
                notify(&mut subscribers, act.job, &result);
                let _ = reply.send(result);
            }
            Request::Edit(act, reply) => {
                let result = apply::edit_job(&mut conn, clock(), &act);
                notify(&mut subscribers, act.job, &result);
                let _ = reply.send(result);
            }
            // 記帳，不叫 notify：工作沒變。
            Request::MarkDone(id, reply) => {
                let _ = reply.send(apply::mark_done(&mut conn, clock(), id));
            }
            Request::Ledger(act, reply) => {
                let _ = reply.send(ledger(&conn, clock(), &act));
            }
            Request::Subscribe(tx) => subscribers.push(tx),
            Request::Shutdown => break,
        }
    }
    // 先關連線（最後一條連線關掉時 SQLite 還會寫檔）再放鎖；參數照宣告的反順序丟，不能靠它。
    drop(conn);
    drop(lock);
}

/// 寫成功才發通知，失敗不發。
fn notify(
    subscribers: &mut Vec<Sender<Changed>>,
    job: JobId,
    result: &Result<Applied, StoreError>,
) {
    if let Ok(applied) = result {
        let changed = Changed {
            job,
            version: applied.version,
        };
        subscribers.retain(|s| s.send(changed).is_ok());
    }
}

/// 記帳的三種寫入。都只改對得上而且還沒結束的那一列，不碰 `jobs`。
/// `lease_until`、`last_output_at` 只往後。`present_changed_at` 記「在不在」照讀的那邊
/// （`read::ai_now`：標成不在、或期限過了算不在）最後一次翻面的時間，所以三種各自判斷有沒有翻面：
/// - 借出：原本標成在、期限也還沒過就不動，其他（空的、不在、期限已經過了）改成現在。
///   借出一律標成在：標成不在之後又借出，是重新借給一個工人，算又在了（續期不算，見下一條）。
/// - 續期：原本標成在、期限卻已經過了（那段時間算不在）改成現在；其他不動，標成不在之後才到的續期不翻回在。
/// - 不在：原本就是不在不動；期限早就過了改成期限（那時就已經算不在）；否則改成現在。
fn ledger(conn: &Connection, now: Millis, act: &LedgerAct) -> Result<bool, StoreError> {
    let (job, run) = (act.job, apply::sql_int(act.run)?);
    let changed = match &act.write {
        Ledger::Lend {
            worker,
            lease_until,
        } => conn.execute(
            "UPDATE runs SET worker = ?1, \
             lease_until = max(coalesce(lease_until, ?2), ?2), \
             present_changed_at = CASE WHEN present IS 1 AND lease_until >= ?3 \
               THEN present_changed_at ELSE ?3 END, \
             present = 1, beat_at = ?3 \
             WHERE job_id = ?4 AND run = ?5 AND ended_at IS NULL",
            params![worker, lease_until, now, job, run],
        )?,
        Ledger::Renew {
            lease_until,
            last_output_at,
        } => conn.execute(
            "UPDATE runs SET \
             present_changed_at = CASE WHEN present IS 1 AND lease_until < ?3 \
               THEN ?3 ELSE present_changed_at END, \
             lease_until = max(coalesce(lease_until, ?1), ?1), \
             last_output_at = CASE WHEN ?2 IS NULL THEN last_output_at \
               ELSE max(coalesce(last_output_at, ?2), ?2) END, \
             beat_at = ?3 \
             WHERE job_id = ?4 AND run = ?5 AND ended_at IS NULL",
            params![lease_until, last_output_at, now, job, run],
        )?,
        Ledger::Gone => conn.execute(
            "UPDATE runs SET \
             present_changed_at = CASE WHEN present IS 0 THEN present_changed_at \
               WHEN lease_until < ?1 THEN lease_until ELSE ?1 END, \
             present = 0 \
             WHERE job_id = ?2 AND run = ?3 AND ended_at IS NULL",
            params![now, job, run],
        )?,
    };
    Ok(changed == 1)
}

/// 開一件工作：檢查和寫入都在這裡。任何一項不過就什麼都沒寫。
fn insert_job(conn: &mut Connection, now: Millis, new: &NewJob) -> Result<JobId, StoreError> {
    if new.project.trim().is_empty() {
        return Err(StoreError::EmptyProject);
    }
    // 不信送要求的人凍結得對：內容跟指紋要對得上、表要過得了現在的查表。
    let frozen = snapshot::thaw(&new.snapshot.fingerprint, new.snapshot.body.as_bytes())
        .map_err(StoreError::BadSnapshot)?;
    let job = decide::new_job(&frozen.table, new.given.clone()).map_err(|r| match r {
        Refusal::BadGiven { detail } => StoreError::BadGiven(detail),
        // new_job 現在只回 BadGiven；其他的是表跟工作對不上，不當成「給的資料不對」。
        other => StoreError::Db(format!("開工作時表跟工作對不上：{other:?}")),
    })?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let after: BTreeSet<JobId> = new.after.iter().copied().collect();
    // 要等的各自怎樣；先確認都存在。這時 job_waits 還沒寫，直接照編號查。
    let mut waits = Vec::new();
    for id in &after {
        let kind: Option<Option<String>> = tx
            .query_row("SELECT status FROM jobs WHERE id = ?1", [id], |r| r.get(0))
            .optional()?;
        let kind = kind.ok_or(StoreError::NoSuchJob(*id))?;
        waits.push(Waited::from_kind(kind.as_deref()));
    }
    // 明說要做的：要等的都好了，同一筆寫入裡送開始並連走（跟按〔開始〕同一段），歷史與要做的事一起寫；
    // 還要等（或要等的有被取消）只記按過開始，由巡查等到了再送開始或停下。
    let (job, notes, effects, place, started) = match new.opening {
        Opening::Undecided => (job, Vec::new(), Vec::new(), Place::Undecided, false),
        Opening::StartNow if start::gate(&waits, new.not_before, now) != Gate::Go => (
            job,
            vec![Note::StartPressed],
            Vec::new(),
            Place::ThisWeek,
            true,
        ),
        Opening::StartNow => {
            let d =
                decide::decide(&frozen.table, &job, &Event::Start).map_err(StoreError::Refused)?;
            let d = apply::walk_on(&frozen.table, d, true)?;
            (d.job, d.notes, d.effects, Place::ThisWeek, true)
        }
    };
    let waiting_since = matches!(job.status, Status::WaitingYou { .. }).then_some(now);
    let state = serde_json::to_string(&job).map_err(apply::json_error)?;

    tx.execute(
        "INSERT OR IGNORE INTO snapshots (fingerprint, body, created_at) VALUES (?1, ?2, ?3)",
        params![new.snapshot.fingerprint, new.snapshot.body.as_bytes(), now],
    )?;
    tx.execute(
        "INSERT INTO jobs (version, project, title, fingerprint, state, not_before, moved_from, \
         waiting_since, place, place_since, started, created_at, updated_at, stream) \
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?9, ?9, ?11)",
        params![
            new.project,
            new.title,
            new.snapshot.fingerprint,
            state,
            new.not_before,
            new.moved_from,
            waiting_since,
            place.as_str(),
            now,
            started,
            new.stream.as_ref().map(Words::as_str)
        ],
    )?;
    let id = tx.last_insert_rowid();
    // 開工作的人是誰要等指令那條線接上來，先記成程式。
    // 新工作沒有舊的執行要收尾。
    let trail = apply::Trail {
        notes: &notes,
        effects: &effects,
        close: None,
    };
    apply::record(&tx, id, 1, now, Actor::Program, &trail)?;
    for waits_for in &after {
        tx.execute(
            "INSERT INTO job_waits (job_id, waits_for) VALUES (?1, ?2)",
            [id, *waits_for],
        )?;
    }
    tx.commit()?;
    Ok(id)
}
