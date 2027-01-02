//! 控制程式那一側：在資料檔旁邊開通道（`<資料檔>.sock`），收指令送來的要求，排進寫入的執行緒，回一行結果。
//!
//! - 開：拿著寫入權才走到這裡，留著的舊連接口（含開到一半留下的 `.sock.new`）一定是死掉的控制程式的，
//!   兩個都先刪；綁在 `.sock.new`、權限設成只給本人（0600）、再改名成正式名：正式名出現時權限已經設好。
//!   暫存名剛綁好到設權限之間那一瞬間權限照 umask；指令只連正式名，不會連到它。
//! - 收：一條執行緒（`foreman-inbox`）不擋住地等連線、每 100 毫秒看一次要不要停；每個連線另起一條執行緒，
//!   讀一行要求總共最多等 5 秒、回一行最多等 5 秒。寫照舊排進寫入的執行緒，一件一件寫，跟巡查同一隊。
//! - 每處理完一個要求印一行（`指令：核准 工作 1 → 照做了（第 4 版）`）：拿到結束碼 4 的人回來查得到那次寫了沒。
//!   連上卻一個字都沒送就斷的連線不回、不印（指令那一側不會這樣做）。問等什麼（`wire::AskWaiting`）只讀，
//!   不認人也不印：每次 `job list` 都會問。
//! - 停：設停止旗標、等收件的執行緒與還在處理的連線都結束（每個連線最多等讀寫各 5 秒）、刪連接口：
//!   停下當下送進來、已經寫了的要求，那一行一定印得出來。`Inbox` 借著 `Writer`，一定比它先丟：
//!   反過來的話，鎖放掉後新起的控制程式開好的通道會被這裡刪掉。
//!
//! - 認是誰：通道只有本人這個帳號連得進去，但這個帳號跑的程式包括 AI。每個要求寫之前先問作業系統連進來的是哪支程式
//!   （`peer`），照 `who` 認是你本人、編輯器裡的 AI 還是工作裡的 AI，再照 `Ask::kind` 歸的欄判收不收：
//!   不收回 `refused`、印一行（`指令：核准 工作 3 → 不收：連進來的是工作裡的 AI（程式 41237，…）`），什麼都不寫。
//!   指令那頭（`Door`）也判一次，但 AI 可以不經指令自己連通道，真的擋在這裡。擋下的只印進系統紀錄、不記進工作歷史。
//!
//! 保護不到：編輯器裡的 AI 存心拿掉 `CLAUDECODE`、斷開上層程式假扮你本人；在你登入那一組裡替它下指令
//! （tmux、VSCode 指令列、先連到別台或容器再 ssh 回來）；直接改資料檔。
//! 工作裡的 AI 直接寫出來的這幾種指令，執行前就由 `guard/control.rs` 擋。見 `who` 檔頭。
//!
//! 刻意不處理：連線數不設上限（只有本人連得進來）；壞的要求回「不收」、印一行，控制程式照常跑。

use super::peer::{self, Peer};
use super::wire::{self, Ask, AskWaiting, Column, LIMIT, Reply, Waiting};
use crate::cmd_table::say;
use crate::store::notes::NoteDone;
use crate::store::sorted::{SortDone, SortWrite};
use crate::store::talks::TalkWrite;
use crate::store::writer::{Handle, Writer, beside};
use crate::store::{
    ALERT_UPGRADE, AccountWrite, Act, Actor, AlertWrite, Applied, BlockDone, BriefAct, By,
    ChoreDrop, ChoreDropped, Dropped, DueAct, DueSet, EditAct, JobId, LookAct, MainlineDone,
    MoveAct, OutputsMoved, PickAct, PreventAct, PreventDone, Published, RearrangeAct, SeenWrite,
    SettleAct, Settled, SettledDone, SettledWrite, StoreError, SubprojectDone, SwitchAct,
    SwitchBack, TakeBackAct, TookBack, UndoAct,
};
use crate::typed;
use crate::web::pair::{PairCode, Pairing};
use crate::who::{self, Asker, Kind};
use crate::worker::gate::Gate;
use foreman_core::decide::Event;
use std::collections::BTreeMap;
use std::fs::{self, Permissions};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::marker::PhantomData;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// 連接口路徑最長幾個位元組（系統的上限 108 含結尾的 0）。
pub const MAX_PATH: usize = 107;

/// 沒有連線時多久看一次要不要停：按 Ctrl-C 到停下多等這麼久，人感覺不到；再短只是多醒幾次。
const NAP: Duration = Duration::from_millis(100);

/// 每個連線讀完一整行要求的總時限，回覆那一行另外最多等這麼久。指令那一側送完一整行才等回覆，
/// 正常幾毫秒就送完；什麼時候放開：要求大到本機送一行要超過幾秒（現在的表只有幾 KB）。
/// 用總時限、不是每次讀的上限：不然一直慢慢送字的連線會讓控制程式停不下來（停的時候要等連線結束）。
const IO_WAIT: Duration = Duration::from_secs(5);

/// 通道的路徑：資料檔真正的位置後面加 `.sock`（跟鎖檔同一套找法）。
pub fn sock_path(db: &Path) -> PathBuf {
    beside(db, ".sock")
}

/// 通道（含綁好前的暫存名）的路徑放不放得進連接口：放得進回暫存名，放不進回給人看的一句話。
/// `foreman run` 開頭的檢查（也是 `service install` 裝之前的檢查）先跑這一段，太長的不起、不寫服務檔。
pub fn fits(db: &Path) -> Result<PathBuf, String> {
    let mut temp = sock_path(db).into_os_string();
    temp.push(".new");
    let temp = PathBuf::from(temp);
    let len = temp.as_os_str().len();
    if len > MAX_PATH {
        return Err(format!(
            "指令通道的路徑太長（{len} 個位元組，系統上限 {MAX_PATH}）：{}；把資料檔換到短一點的路徑",
            temp.display()
        ));
    }
    Ok(temp)
}

/// 開著的通道。丟掉時停下收件、刪連接口。
pub struct Inbox<'w> {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    _writer: PhantomData<&'w Writer>,
}

impl<'w> Inbox<'w> {
    /// 開通道。失敗回給人看的一句話（控制程式照它結束、結束碼 2）。
    /// `pairing` 是網頁後端也拿著的那一份：取配對碼、關網頁按鈕從這裡進來。
    /// `gate` 是巡查與網頁共用的那一份：指令問哪件在等什麼從這裡答。
    pub fn open(
        db: &Path,
        writer: &'w Writer,
        pairing: Arc<Pairing>,
        gate: Gate,
    ) -> Result<Inbox<'w>, String> {
        let path = sock_path(db);
        let temp = fits(db)?;
        for old in [&path, &temp] {
            match fs::remove_file(old) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(format!("刪不掉舊的指令通道 {}：{e}", old.display())),
            }
        }
        let listener = UnixListener::bind(&temp)
            .map_err(|e| format!("開不了指令通道 {}：{e}", temp.display()))?;
        let ready = fs::set_permissions(&temp, Permissions::from_mode(0o600))
            .and_then(|()| fs::rename(&temp, &path))
            .and_then(|()| listener.set_nonblocking(true));
        if let Err(e) = ready {
            let _ = fs::remove_file(&temp);
            let _ = fs::remove_file(&path);
            return Err(format!("開不了指令通道 {}：{e}", path.display()));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, handle) = (Arc::clone(&stop), writer.handle());
        // 這支控制程式的資料檔帶不帶測試環境記號：開著時檔頭不會變，開通道時看一次。
        let stage = crate::cmd_stage::is_stage(db);
        // 改完成條件要讀那件工作的條件鎖了沒（`kind_of`）：`Handle` 只能寫，另開唯讀的讀。
        let db = db.to_path_buf();
        let thread = std::thread::Builder::new()
            .name("foreman-inbox".to_string())
            .spawn(move || accept(listener, &handle, &pairing, &gate, stage, &db, &flag))
            .map_err(|e| {
                let _ = fs::remove_file(&path);
                format!("起不了收指令的執行緒：{e}")
            })?;
        Ok(Inbox {
            path,
            stop,
            thread: Some(thread),
            _writer: PhantomData,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Inbox<'_> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = fs::remove_file(&self.path);
    }
}

/// 收件的執行緒：等連線，每個連線交給一條新的執行緒；停的時候等還在處理的連線都結束才回。
fn accept(
    listener: UnixListener,
    handle: &Handle,
    pairing: &Arc<Pairing>,
    gate: &Gate,
    stage: bool,
    db: &Path,
    stop: &AtomicBool,
) {
    let mut busy: Vec<JoinHandle<()>> = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        busy.retain(|t| !t.is_finished());
        match listener.accept() {
            Ok((stream, _)) => {
                let (h, p, db) = (handle.clone(), Arc::clone(pairing), db.to_path_buf());
                let g = gate.clone();
                // 起不了執行緒時連線跟著關掉，指令那一側拿到結束碼 4（這時其實沒寫，但它分不出來）。
                if let Ok(t) = std::thread::Builder::new()
                    .name("foreman-inbox-conn".to_string())
                    .spawn(move || serve_one(stream, &h, &p, &g, stage, &db))
                {
                    busy.push(t);
                }
            }
            Err(_) => std::thread::sleep(NAP),
        }
    }
    // 先關掉收件口再等：等的這段時間新連上來的指令馬上連不上（確定沒送，結束碼 3），不會白等到 4。
    drop(listener);
    for t in busy {
        let _ = t.join();
    }
}

/// 一個連線：讀一行要求 → 寫 → 印一行 → 回一行。
#[expect(
    clippy::too_many_lines,
    reason = "一個連線從讀到回，每一種讀壞、逾時都在當場回掉"
)]
fn serve_one(
    stream: UnixStream,
    h: &Handle,
    pairing: &Pairing,
    gate: &Gate,
    stage: bool,
    db: &Path,
) {
    let ready = stream
        .set_nonblocking(false)
        .and_then(|()| stream.set_write_timeout(Some(IO_WAIT)));
    if ready.is_err() {
        return;
    }
    let mut buf = Vec::new();
    let limit = u64::try_from(LIMIT).unwrap_or(u64::MAX) + 1;
    let until = Instant::now() + IO_WAIT;
    let read = BufReader::new(Deadline(&stream, until).take(limit)).read_until(b'\n', &mut buf);
    if read.is_err() {
        say("指令：讀到一半逾時，沒照做");
        return;
    }
    if buf.is_empty() {
        return;
    }
    if buf.last() != Some(&b'\n') {
        if buf.len() > LIMIT {
            refuse(&stream, "一個要求", "要求超過 16 MiB".to_string());
        } else {
            say("指令：讀到一半就斷了，沒照做");
        }
        return;
    }
    buf.pop();
    if let Some(note) = wire::read_note(&buf) {
        return serve_note(&stream, h, note);
    }
    if let Some(ask) = wire::read_waiting(&buf) {
        return serve_waiting(&stream, gate, &ask);
    }
    let req = match wire::read_request(&buf) {
        Ok(req) => req,
        Err(why) => return refuse(&stream, "一個要求", why),
    };
    let (name, job) = (req.ask.name(), req.ask.job());
    let what = match job {
        Some(job) => format!("{name} 工作 {job}"),
        None => name.to_string(),
    };
    // 連進來的是誰：問系統，不信要求裡寫的。判不出來一律不收。
    let Some(peer) = admitted(&stream, &what, kind_of(&req.ask, db)) else {
        return;
    };
    // 替使用者按：要讀那段對話、走網頁按鈕那條路，不經 `to_store`。
    let answer = match req.ask {
        Ask::Press(ask) => press(db, h, gate, &peer, &ask).map(|v| Answer::Pressed(ask.job, v)),
        // 拿到編輯器改：要讀那段對話判是不是前台分頁，也不經 `to_store`。
        Ask::Loan(ask) => {
            let from = super::loan::From {
                asker: &peer.asker,
                talk: peer.talk.as_deref(),
                background: peer.background,
                config: peer.config.as_deref(),
            };
            super::loan::loan(h, db, &from, &ask).map(|r| Answer::Loan(ask.job(), r))
        }
        ask => to_store(ask, h, pairing, stage, &peer),
    };
    let (said, line) = match answer {
        Ok(Answer::Opened(id)) => (format!("開好了工作 {id}"), wire::line(&Reply::Ok(id))),
        Ok(Answer::Applied(a)) => (
            format!("照做了（第 {} 版）", a.version),
            wire::line(&Reply::Ok(*a)),
        ),
        Ok(Answer::Published(p)) => (
            format!("照做了（{} 表第 {} 版）", p.name, p.version),
            wire::line(&Reply::Ok(p)),
        ),
        Ok(Answer::Dropped(d)) => (
            format!("照做了（{} 取消試用表第 {} 版）", d.name, d.dropped),
            wire::line(&Reply::Ok(d)),
        ),
        Ok(Answer::Project(name)) => (format!("照做了（專案 {name}）"), wire::line(&Reply::Ok(()))),
        Ok(Answer::Mainline(name, done)) => {
            (format!("照做了（{name}）"), wire::line(&Reply::Ok(done)))
        }
        Ok(Answer::Subproject(name, done)) => {
            (format!("照做了（{name}）"), wire::line(&Reply::Ok(done)))
        }
        Ok(Answer::Found(hit)) => (
            if hit {
                "照做了"
            } else {
                "沒照做：沒有這個專案"
            }
            .to_string(),
            wire::line(&Reply::Ok(hit)),
        ),
        Ok(Answer::Outputs(project, was)) => (
            format!("照做了（專案 {project} 的產出位置）"),
            wire::line(&Reply::Ok(was)),
        ),
        Ok(Answer::Due(job, set)) => (
            format!("照做了（工作 {job} 的截止日）"),
            wire::line(&Reply::Ok(set)),
        ),
        Ok(Answer::Moved(job, moved)) => (
            format!("照做了（工作 {job} 的產出資料夾：{moved:?}）"),
            wire::line(&Reply::Ok(moved)),
        ),
        // 只印照做了，不印碼：系統紀錄 AI 讀得到。
        Ok(Answer::Code(c)) => ("照做了".to_string(), wire::line(&Reply::Ok(c))),
        Ok(Answer::WebOff(n)) => (
            format!("照做了（{n} 個配過的瀏覽器失效）"),
            wire::line(&Reply::Ok(n)),
        ),
        Ok(Answer::Settled(s)) => (
            format!("照做了（工作 {} 還有 {} 件）", s.job, s.left),
            wire::line(&Reply::Ok(*s)),
        ),
        Ok(Answer::TookBack(t)) => (
            format!("照做了（工作 {} 的）", t.job),
            wire::line(&Reply::Ok(t)),
        ),
        Ok(Answer::Block(b)) => (
            format!("照做了（第 {} 塊）", b.block),
            wire::line(&Reply::Ok(b)),
        ),
        Ok(Answer::Prevented(d)) => {
            let said = match (d.item, d.opened) {
                (Some(id), Some(job)) => format!("照做了（第 {id} 筆，開了工作 {job}）"),
                (Some(id), None) => format!("照做了（第 {id} 筆）"),
                (None, _) if d.added.is_empty() => "照做了".to_string(),
                (None, _) => format!("照做了（{} 筆）", d.added.len()),
            };
            (said, wire::line(&Reply::Ok(d)))
        }
        Ok(Answer::Noted(d)) => {
            let said = match d {
                NoteDone::Done(id) => format!("照做了（第 {id} 條）"),
                NoteDone::Refused(why) => format!("沒有照做（{why}）"),
            };
            (said, wire::line(&Reply::Ok(d)))
        }
        Ok(Answer::Talk(job, n)) => (
            format!("照做了（工作 {job} 第 {n} 份）"),
            wire::line(&Reply::Ok(n)),
        ),
        Ok(Answer::Conclusion(job, n)) => (
            format!("照做了（工作 {job} 第 {n} 版結論）"),
            wire::line(&Reply::Ok(())),
        ),
        Ok(Answer::Pressed(job, v)) => (
            format!("替你按了（工作 {job} 第 {v} 版）"),
            wire::line(&Reply::Ok(v)),
        ),
        Ok(Answer::Loan(job, r)) => (
            match &r {
                wire::LoanReply::Done { n, .. } => {
                    format!("照做了（工作 {job} 第 {n} 次拿到編輯器）")
                }
                wire::LoanReply::Refused(why) => format!("沒照做（工作 {job}）：{why}"),
            },
            wire::line(&Reply::Ok(r)),
        ),
        Ok(Answer::Sorted(job, d)) => (
            format!("照做了（工作 {job} 還在談 {} 件）", d.talking),
            wire::line(&Reply::Ok(d)),
        ),
        Ok(Answer::SettledTo(job, d)) => (
            format!("照做了（工作 {job} 還有 {} 件沒交代）", d.left),
            wire::line(&Reply::Ok(d)),
        ),
        Ok(Answer::ChoreDropped(c)) => (
            format!("照做了（清單 {}）", c.chore),
            wire::line(&Reply::Ok(c)),
        ),
        Ok(Answer::Released(account, was)) => (
            if was {
                format!("照做了（帳號 {account} 放開）")
            } else {
                format!("照做了（帳號 {account} 本來就沒停）")
            },
            wire::line(&Reply::Ok(was)),
        ),
        Err(e) => (format!("沒照做：{e}"), wire::line(&Reply::<()>::Err(e))),
    };
    say(&format!("指令：{what} → {said}"));
    if let Some(line) = line {
        let _ = (&stream).write_all(&line);
    }
}

/// 試跑結果（`wire::UpgradeNote`）：開或收 `upgrade` 那則頁頂提醒，印一行、回一行。原文空的不收。
fn serve_note(stream: &UnixStream, h: &Handle, note: wire::UpgradeNote) {
    // 頁頂提醒是給人看的系統狀態：工作裡的 AI 送的不收（跟開工作同一欄）。
    if admitted(stream, "試跑結果", Kind::Open).is_none() {
        return;
    }
    let (kind, subject) = (ALERT_UPGRADE.to_string(), String::new());
    let (what, w) = match note.upgrade_note {
        Some(raw) if raw.trim().is_empty() => {
            return refuse(stream, "一個要求", "試跑結果的原文是空的".to_string());
        }
        Some(raw) => ("開", AlertWrite::Set { kind, subject, raw }),
        None => ("收", AlertWrite::Clear { kind, subject }),
    };
    let (said, line) = match h.alert(w) {
        Ok(_) => ("照做了".to_string(), wire::line(&Reply::Ok(()))),
        Err(e) => (format!("沒照做：{e}"), wire::line(&Reply::<()>::Err(e))),
    };
    say(&format!(
        "指令：試跑結果（{what}「換新版沒換成」提醒） → {said}"
    ));
    if let Some(line) = line {
        let _ = (&*stream).write_all(&line);
    }
}

/// 問到的幾件裡被擋的各在等什麼（`wire::AskWaiting`）。
fn serve_waiting(stream: &UnixStream, gate: &Gate, ask: &AskWaiting) {
    let found: BTreeMap<JobId, Waiting> = (ask.waiting.iter())
        .filter_map(|&job| {
            let b = gate.blocked(job)?;
            let label = b.why.label().to_string();
            Some((job, Waiting { label, raw: b.raw }))
        })
        .collect();
    if let Some(line) = wire::line(&Reply::Ok(found)) {
        let _ = (&*stream).write_all(&line);
    }
}

/// 讀到 `.1` 那一刻為止：每次讀之前把等待上限設成剩下的時間，到了就回逾時。
struct Deadline<'a>(&'a UnixStream, Instant);

impl Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.1.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        self.0.set_read_timeout(Some(left))?;
        (&mut &*self.0).read(buf)
    }
}

/// 不收：印一行（`what` 是要求的名字，讀不懂時是「一個要求」）、回原因。
fn refuse(stream: &UnixStream, what: &str, why: String) {
    say(&format!("指令：{what} → 不收：{why}"));
    reply_refused(stream, why);
}

fn reply_refused(stream: &UnixStream, why: String) {
    if let Some(line) = wire::line(&Reply::<()>::Refused(why)) {
        let _ = (&*stream).write_all(&line);
    }
}

/// 認連進來的是誰、照 `kind` 判收不收。不收時印一行、回原因（跟指令那頭同一句），回 `None`；
/// 收的話回認出來的是誰、在哪段對話裡。
/// 拿掉這道 `tests/inbox_who.rs` 會紅。
fn admitted(stream: &UnixStream, what: &str, kind: Kind) -> Option<Peer> {
    let peer = match peer::asker(stream) {
        Ok(peer) => peer,
        Err(why) => {
            refuse(stream, what, why);
            return None;
        }
    };
    let Err(reply) = who::allowed(kind, &peer.asker) else {
        return Some(peer);
    };
    let (label, why) = match &peer.asker {
        Asker::Person => ("你本人", ""),
        Asker::EditorAi { why } => ("編輯器裡的 AI", why.as_str()),
        Asker::JobAi { why } => ("工作裡的 AI", why.as_str()),
    };
    say(&format!(
        "指令：{what} → 不收：連進來的是{label}（程式 {}，{why}）",
        peer.pid
    ));
    reply_refused(stream, reply);
    None
}

/// 這個要求歸哪欄；改完成條件要讀那件工作的條件鎖了沒，讀不到當鎖了（只收你本人）。
/// 要求帶的版本號跟讀到的不一樣也當鎖了：版本號是送的一方填的，先填好「核准之後」那一號、趕在核准前送，
/// 這裡讀到的還沒鎖、寫入時卻已經鎖了。一樣的話，讀完到寫入之間被鎖住，版本號就變了，寫入照現在的規則被擋成舊的。
/// 取捨：版本號剛好被別的事（不是鎖條件）推進時，編輯器裡的 AI 改草稿會收到「只收你本人」而不是「看到的已經舊了」；
/// 你本人不受影響，寫入本來也會被擋成舊的，重看一次再下就好。拿掉任一種「當鎖了」`tests/job_criteria.rs` 會紅。
/// 核准、退回同一個做法：是改版工作、停在「先看 AI 怎麼判」那關、版本號也一樣，編輯器裡的 AI 才收；
/// 讀不到、任一樣不符都只收你本人。
pub fn kind_of(ask: &Ask, db: &Path) -> Kind {
    let column = ask.kind();
    let job = match column {
        Column::Is(kind) => return kind,
        Column::Criteria(job) | Column::Gate(job) => job,
    };
    let seen = match ask {
        Ask::SetCriteria { seen, .. } | Ask::Approve { seen, .. } | Ask::Reject { seen, .. } => {
            Some(*seen)
        }
        _ => None,
    };
    // 編輯器裡的 AI 下的收不收；中間任何一步讀不到都是不收。
    let open = || -> Option<bool> {
        let reader = crate::cmd_job::open_reader(db).ok()??;
        let crate::store::Read::Ok(read) = reader.job(job).ok()?? else {
            return None;
        };
        if seen != Some(read.row.version) {
            return None;
        }
        match column {
            Column::Gate(_) => reader.at_upgrade_look(&read).ok(),
            _ => Some(read.row.job.criteria.locked.is_none()),
        }
    };
    column.with(!open().unwrap_or(false))
}

/// 寫完的結果：開工作回編號，發布、取消試用、網頁那兩種回各自的結果，其他回寫完後的樣子。
enum Answer {
    Opened(JobId),
    Applied(Box<Applied>),
    Published(Published),
    Dropped(Dropped),
    /// 登記好的專案名。
    Project(String),
    /// 登記好的主線名。
    Mainline(String, MainlineDone),
    /// 登記好的子專案：專案／名字。
    Subproject(String, SubprojectDone),
    /// 有沒有這個專案。
    Found(bool),
    /// 設產出位置：哪個專案、原本設的。
    Outputs(String, Option<String>),
    /// 改產出資料夾的位置：哪件、改了沒。
    Moved(JobId, OutputsMoved),
    /// 改截止日：哪件、原本是哪天與現在的版本號。
    Due(JobId, DueSet),
    Code(PairCode),
    WebOff(usize),
    Settled(Box<Settled>),
    TookBack(TookBack),
    Block(BlockDone),
    Prevented(PreventDone),
    Noted(NoteDone),
    /// 哪一件、第幾份。
    Talk(JobId, i64),
    /// 哪一件、第幾版結論。
    Conclusion(JobId, i64),
    /// 哪一件、分好之後怎樣。
    Sorted(JobId, SortDone),
    /// 哪一件、交代完之後怎樣。
    SettledTo(JobId, SettledDone),
    ChoreDropped(ChoreDropped),
    /// 放開的帳號、它原本有沒有停著。
    Released(String, bool),
    /// 替你按的那件、按完第幾版。
    Pressed(JobId, i64),
    /// 拿到編輯器改的那件、寫完的樣子或不收的原因。
    Loan(JobId, wire::LoanReply),
}

/// 替你按（`inbox/spoken.rs`）：在哪段對話、像不像背景、舊看板在哪都由這一側認，不信要求裡寫的。
fn press(
    db: &Path,
    h: &Handle,
    gate: &Gate,
    peer: &Peer,
    ask: &wire::PressAsk,
) -> Result<i64, StoreError> {
    let board = h.board()?;
    let from = super::spoken::From {
        talk: peer.talk.as_deref(),
        background: peer.background,
        board: board.as_deref(),
        config: peer.config.as_deref(),
    };
    super::spoken::press(db, h, gate, &from, ask, crate::cmd_job::now())
}

/// 通道的要求轉成寫入的唯一一處。身分一律寫成指令：通道的格式裡沒有「是誰」，由這裡填。
/// `stage`：這支控制程式的資料檔帶測試環境記號（`cmd_stage::is_stage`）。
/// `peer`：連進來的是誰（`admitted` 認的）、在哪段對話裡。是編輯器裡的 AI 時，改版那關的核准、退回、選做法要記，改要等誰不能跳過核准，計畫要使用者本人看的標記拿不掉，登記專案不能讓一定要本人按合併的檔變少，從小事清單拿掉要記是它拿的，
/// 代記「避免再犯」的決定要附使用者的原話。
#[expect(
    clippy::too_many_lines,
    reason = "通道的每一種要求對到一種寫入，只有這裡能填「是誰」，集中才看得全"
)]
fn to_store(
    ask: Ask,
    h: &Handle,
    pairing: &Pairing,
    stage: bool,
    peer: &Peer,
) -> Result<Answer, StoreError> {
    let editor = peer.asker.is_editor();
    let cli = |seen| Actor::Cli { seen };
    let act = |job, event, seen| Act {
        editor,
        ..Act::new(job, event, cli(seen))
    };
    let applied = match ask {
        Ask::OpenJob(new) => {
            let under = new.under;
            return (h.open_job_under(new.by(By::Cli), under)).map(Answer::Opened);
        }
        Ask::PublishTable(p) => return h.publish_table(p, By::Cli).map(Answer::Published),
        Ask::DropTrial(d) => return h.drop_trial(d, By::Cli).map(Answer::Dropped),
        Ask::SetProject(p) => {
            let name = p.name.clone();
            return h
                .set_project_as(p, By::Cli, !editor)
                .map(|()| Answer::Project(name));
        }
        Ask::SetMainline(act) => {
            let name = act.name.as_str().to_string();
            return h.set_mainline(act).map(|d| Answer::Mainline(name, d));
        }
        Ask::SetSubproject(act) => {
            let name = format!("{}／{}", act.project.as_str(), act.name.as_str());
            return h.set_subproject(act).map(|d| Answer::Subproject(name, d));
        }
        Ask::AutoStartOff { project } => return h.auto_start_off(&project).map(Answer::Found),
        Ask::ProjectOutputs { project, dir } => {
            let was = h.project_outputs(&project, dir.as_deref())?;
            return Ok(Answer::Outputs(project, was));
        }
        Ask::SetDue {
            job,
            due,
            why,
            seen,
        } => {
            let act = DueAct {
                job,
                due,
                why,
                seen,
                editor,
            };
            return h.set_due(act).map(|set| Answer::Due(job, set));
        }
        Ask::OutputsMove(m) => {
            let job = m.job;
            return h.move_outputs(m).map(|moved| Answer::Moved(job, moved));
        }
        Ask::Settle { item, how, said } => {
            let by = By::Cli;
            let act = SettleAct {
                item,
                how,
                said,
                by,
            };
            return h.settle(act).map(|s| Answer::Settled(Box::new(s)));
        }
        Ask::TakeBack { item, why } => {
            let by = By::Cli;
            return h
                .take_back(TakeBackAct { item, why, by })
                .map(Answer::TookBack);
        }
        Ask::Block(w) => return h.block(w).map(Answer::Block),
        Ask::Prevent { what, said } => {
            let act = PreventAct {
                what,
                said,
                by: By::Cli,
                editor,
            };
            return h.prevent(act).map(Answer::Prevented);
        }
        Ask::Note(n) => return h.note(n.write(By::Cli)).map(Answer::Noted),
        Ask::JobTalk { job, note, seen } => {
            let n = h.job_talk(TalkWrite { job, note, seen });
            return n.map(|n| Answer::Talk(job, n));
        }
        Ask::ConclusionSeen { job, n, said } => {
            let done = h.conclusion_seen(SeenWrite { job, n, said });
            return done.map(|()| Answer::Conclusion(job, n));
        }
        // 對話紀錄可能幾十 MB：在這條連線的執行緒讀完才排進寫入，不擋別的寫入。
        Ask::Sorted { job, lines } => {
            let talk = typed::read(peer.talk.as_deref());
            let done = h.sort_said(SortWrite { job, lines, talk });
            return done.map(|d| Answer::Sorted(job, d));
        }
        Ask::SettledTo { job, lines } => {
            let done = h.settle_to(SettledWrite { job, lines });
            return done.map(|d| Answer::SettledTo(job, d));
        }
        Ask::SmallDrop { chore, why } => {
            return (h.drop_chore(ChoreDrop { chore, why, editor })).map(Answer::ChoreDropped);
        }
        // 在 `serve_one` 就分出去了（`press`）。
        Ask::Press(_) => return Err(StoreError::Inbox("替你按沒有接到這裡".to_string())),
        Ask::Loan(_) => {
            return Err(StoreError::Inbox("拿到編輯器改沒有接到這裡".to_string()));
        }
        Ask::WebPair => return pairing.issue(h).map(Answer::Code),
        // 指令那一側因為資料檔帶記號而沒查「是不是人」：通道可能被接到別支控制程式（捷徑、換路徑），
        // 所以由給碼的這一端再看自己的資料檔，不帶記號就不給。拿掉這道 tests/web_pair.rs 會紅。
        Ask::WebPairStage if !stage => {
            return Err(StoreError::Inbox(
                "這支控制程式的資料檔不是測試環境的，不給測試環境的配對碼".to_string(),
            ));
        }
        Ask::WebPairStage => return pairing.issue(h).map(Answer::Code),
        Ask::WebOff => return pairing.off(h).map(Answer::WebOff),
        Ask::ReleaseAccount { account } => {
            let w = AccountWrite::Release {
                account: account.clone(),
                by: By::Cli,
            };
            return h
                .account(w)
                .map(|hit| Answer::Released(account, !hit.is_empty()));
        }
        Ask::Move { job, mv, seen } => h.move_job(MoveAct {
            job,
            mv,
            actor: cli(seen),
            grasp: None,
        }),
        Ask::Approve { job, run, seen } => h.apply(act(job, Event::Approve { run }, seen)),
        Ask::Reject {
            job,
            run,
            note,
            seen,
        } => h.apply(act(job, Event::Reject { run, note }, seen)),
        Ask::Retry { job, run, seen } => h.apply(act(job, Event::Retry { run }, seen)),
        Ask::SendBack {
            job,
            run,
            note,
            seen,
        } => h.apply(act(job, Event::SendBack { run, note }, seen)),
        Ask::Give {
            job,
            run,
            fact,
            value,
            seen,
        } => h.apply(act(job, Event::GiveFact { run, fact, value }, seen)),
        Ask::SetCriteria {
            job,
            items,
            why,
            seen,
        } => h.apply(act(job, Event::SetCriteria { items, why }, seen)),
        Ask::Edit {
            job,
            edit,
            why,
            seen,
        } => h.edit_job(EditAct {
            job,
            edit,
            actor: cli(seen),
            why,
            editor,
        }),
        Ask::SwitchTable {
            job,
            to,
            how,
            why,
            seen,
        } => h.switch_table(SwitchAct {
            job,
            to,
            how,
            why,
            seen,
            by: By::Cli,
        }),
        Ask::SwitchBack { job, why, seen } => h.switch_back(SwitchBack {
            job,
            why,
            seen,
            by: By::Cli,
        }),
        Ask::Rearrange {
            job,
            how,
            why,
            seen,
        } => h.rearrange(RearrangeAct {
            job,
            how,
            why,
            seen,
            by: By::Cli,
            editor,
        }),
        Ask::HoldPlan { job, on, why, seen } => h.look(LookAct {
            job,
            on,
            why,
            actor: Actor::Cli { seen },
            editor,
        }),
        Ask::EditBrief {
            job,
            purpose,
            about,
            clash,
            why,
            seen,
        } => h.edit_brief(BriefAct {
            job,
            purpose,
            about,
            clash,
            why,
            actor: Actor::Cli { seen },
            editor,
        }),
        Ask::PickUpgrade {
            upgrade,
            job,
            choice,
            seen,
        } => h.pick_upgrade(PickAct {
            upgrade,
            job,
            choice,
            seen,
            by: By::Cli,
            editor,
        }),
        Ask::UndoUpgrade {
            upgrade,
            job,
            why,
            seen,
        } => h.undo_upgrade(UndoAct {
            upgrade,
            job,
            why,
            seen,
            by: By::Cli,
        }),
    };
    applied.map(|a| Answer::Applied(Box::new(a)))
}
