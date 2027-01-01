//! 拿程式到編輯器改（`job take-code`）、改完交還（`job hand-back`）、不改了（`job drop-code`）。
//! 記在誰手上、拿走期間不派 AI、交還後從哪一步接是 `store/loan.rs` 的；誰下的收不收是 `inbox/loan.rs` 的。這裡管兩份資料夾：
//! 拿過來時把 AI 那份整理好、記成 `refs/foreman/lent/<n>`；交還時跟它比有沒有改到；不改了另存一份再還原成它。
//!
//! 刻意這樣，改之前先讀：
//! - 一件一次只跑一道：整段握著控制程式那份 `.git` 裡的 `LOAN_LOCK`（不等，拿不到結束碼 3）。放棄的收尾也拿同一個
//!   （`tidy.rs` 的 `run`）。鎖不叫 `.lock`：整理時 `clear_locks` 會刪掉那種檔。拿到鎖之後才重查那列，檢查跟它保護的動作放在
//!   同一支函式（`take_code`、`hand_back_code`、`drop_code`），測試叫的就是這三支。
//! - 被砍之後再下同一行接得上，不另記進度：靠「那列還開著沒」「`lent` 在不在」「`dropping_at` 有沒有值」
//!   「內容跟 `lent`、`dropped` 最新那份一不一樣」。
//! - `lent`、`dropped` 的提交接在控制程式那份的 HEAD（或上一份）後面：不拿 AI 那份的 HEAD（foreman 的 AI 自己提交過的那顆
//!   控制程式那份沒有），也不做沒有上一顆的提交（每天的備份會把整個專案多包一份）。
//! - AI 那份不可信：不在裡面下 git。stash 用過幾次直接讀 `.git/logs/refs/stash` 數行數，上面幾層不是真的資料夾就算讀不到。
//! - 沒改到就交還是這裡比的（內容跟 `lent` 一樣、帶不走的檔清單也一樣），控制程式不再比一次；比錯的後果：
//!   改過的檔留在 AI 那份、沒進分支，下一格照樣取回、檢查、審程式。

use super::{Ctx, report};
use crate::cmd_run::{runs_dir, work_dir};
use crate::cmd_table::say;
use crate::engine::program::Mark;
use crate::engine::program::github::wait_conflict::undo_handing;
use crate::engine::program::workspace::rerun_mark;
use crate::inbox::door::Door;
use crate::inbox::wire::{LoanAsk, LoanReply};
use crate::read_file;
use crate::store::read::Reader;
use crate::store::{JobId, Loan, Read, StoreError};
use crate::taipei;
use crate::typed;
use crate::who::{self, Asker};
use crate::worker::message::Change;
use crate::workspace::git::Git;
use crate::workspace::{
    self, Places, REF_DROPPED, REF_HANDING, REF_LENT, Snap, entry_ref, git_dir, head, put_back,
    read_ref, set_ref, snapshot, tree_of,
};
use foreman_core::decide::Status;
use foreman_core::table::Body;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 等 foreman 的 AI 停好最多等多久。為什麼是 60 秒：叫停之後工人收掉 AI 通常幾秒；
/// 真的超過多半是工人自己卡住，等更久也一樣，請他過一分鐘再下同一行。
pub const WAIT_STOP: Duration = Duration::from_secs(60);

/// 交還時改了什麼的說明檔最多讀多大；跟 `job talk` 的說明檔同一個量級。
/// 什麼時候放開：交還說明常被這個上限擋下時（要寫的是給下一個 AI 看的摘要，不是整份改動）。
const NOTE_MAX: u64 = 64 * 1024;

/// stash 紀錄檔最多讀多大：一行一次，1 MiB 夠記上萬次。超過算讀不到，不比。
/// 什麼時候放開：真的有資料夾 stash 過上萬次、交還因此不查 stash 時。
const STASH_MAX: u64 = 1024 * 1024;

/// 另一道在跑時的那句（結束碼 3）。
const BUSY: &str =
    "這件的程式另一道指令還在處理（也可能是放棄後的收尾），這次什麼都沒動；等它跑完再下同一行";

/// 指令做不下去的原因，照結束碼分：不收 1、這個人不能下（控制程式那邊回的）照 `report`、有人在寫或還沒停好 3。
#[derive(Debug)]
pub enum Fail {
    /// 不收，什麼都沒動（或照那句說的動了多少）。
    No(String),
    /// 換分頁換過去了，但正在還原、不能接著改：照印這句（不加「沒有照做」），結束碼同不收。
    Moved(String),
    /// 另一道在跑、AI 還沒停好：過一陣子再下同一行。
    Later(String),
    Store(StoreError),
}

impl From<StoreError> for Fail {
    fn from(e: StoreError) -> Fail {
        Fail::Store(e)
    }
}

impl From<String> for Fail {
    fn from(why: String) -> Fail {
        Fail::Store(StoreError::Inbox(why))
    }
}

/// 這件的兩份資料夾與使用者的 repo（存提交時的作者照它設的）。
struct Site {
    control: PathBuf,
    ai: PathBuf,
    repo: PathBuf,
}

/// 拿過來之後給人看的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taken {
    pub n: i64,
    pub ai: PathBuf,
    pub branch: Option<String>,
    /// 停在哪一格（格子名）。
    pub step: Option<String>,
    /// 正在解跟主分支的衝突時，帶衝突記號的檔。
    pub merging: Option<Vec<String>>,
    pub fresh: bool,
}

/// 交還、不改了之後給人看的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Returned {
    /// 改到了，交還。
    HandedBack,
    /// 沒改到，等於放手。
    Unchanged,
    /// 不改了；另存了的話是找回那份的記號。
    Dropped { saved: Option<String> },
}

/// 下指令的這一邊：誰、在哪段對話，與把要求送出去的路。指令從自己的環境讀、經 `Door` 送（`Caller::env`）；
/// 測試直接給，送的路接到 `inbox::loan::loan`，不用改整個測試程式的環境變數。
pub struct Caller<'a> {
    pub asker: Asker,
    pub talk: Option<String>,
    pub send: Box<dyn Fn(LoanAsk) -> Result<LoanReply, StoreError> + 'a>,
}

impl Caller<'_> {
    fn env(ctx: &Ctx) -> Caller<'_> {
        Caller {
            asker: who::me(),
            talk: typed::my_talk(),
            send: Box::new(|ask| Door::open_existing(&ctx.db, super::clock())?.loan(&ctx.db, ask)),
        }
    }
}

pub fn take(ctx: &Ctx, job: JobId, switch: bool) -> u8 {
    let alive = |job| worker_alive(&ctx.db, job);
    let me = Caller::env(ctx);
    let done = take_code(ctx, &me, job, switch, &alive, WAIT_STOP, &mut |_| Ok(()));
    match done {
        Ok(t) => {
            print_taken(ctx, job, &t);
            0
        }
        Err(f) => fail(ctx, f),
    }
}

pub fn hand_back(ctx: &Ctx, job: JobId, note_file: &Path) -> u8 {
    let note = match read_file::read_linked(note_file, NOTE_MAX) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(e) => {
            eprintln!("讀不到 {}：{e}", note_file.display());
            return 2;
        }
    };
    match hand_back_code(ctx, &Caller::env(ctx), job, &note) {
        Ok(r) => {
            print_returned(ctx, job, &r);
            0
        }
        Err(f) => fail(ctx, f),
    }
}

pub fn drop(ctx: &Ctx, job: JobId, list: bool) -> u8 {
    let me = Caller::env(ctx);
    let done = if list {
        list_code(ctx, &me, job).map(|lines| {
            for l in lines {
                say(&l);
            }
        })
    } else {
        drop_code(ctx, &me, job, &mut |_| Ok(())).map(|r| print_returned(ctx, job, &r))
    };
    match done {
        Ok(()) => 0,
        Err(f) => fail(ctx, f),
    }
}

fn fail(ctx: &Ctx, f: Fail) -> u8 {
    match f {
        Fail::No(why) => {
            say(&format!("沒有照做：{why}"));
            1
        }
        Fail::Moved(why) => {
            say(&why);
            1
        }
        Fail::Later(why) => {
            eprintln!("{why}");
            crate::exit::BUSY
        }
        Fail::Store(e) => report(ctx, &e),
    }
}

fn site(ctx: &Ctx, reader: &Reader, job: JobId) -> Result<Site, Fail> {
    let places = Places::beside_work(&work_dir(&ctx.db));
    let Some(Read::Ok(r)) = reader.job(job)? else {
        return Err(Fail::No(format!("讀不出工作 {}", ctx.name(job))));
    };
    let repo = reader
        .project(&r.row.project)?
        .map(|p| PathBuf::from(p.path))
        .ok_or_else(|| Fail::No(format!("專案 {} 沒登記", r.row.project)))?;
    Ok(Site {
        control: places.control(job),
        ai: places.ai(job),
        repo,
    })
}

fn lock(site: &Site) -> Result<std::fs::File, Fail> {
    workspace::loan_lock(&site.control)?.ok_or_else(|| Fail::Later(BUSY.to_string()))
}

/// 送出去；回第幾次拿、是不是新開的、是不是正在還原。
fn send(me: &Caller, ask: LoanAsk) -> Result<(i64, bool, bool), Fail> {
    match (me.send)(ask)? {
        LoanReply::Done {
            n,
            fresh,
            dropping_at,
            ..
        } => Ok((n, fresh, dropping_at.is_some())),
        LoanReply::Refused(why) => Err(Fail::No(why)),
    }
}

/// 拿到鎖之後重查：那列還開著、是下指令的這個分頁（你本人下的只收不改了，不看分頁）。
fn still_mine(me: &Caller, reader: &Reader, job: JobId, n: Option<i64>) -> Result<Loan, Fail> {
    let open = reader
        .loans(job)?
        .into_iter()
        .find(|l| l.ended_at.is_none());
    let Some(open) = open else {
        return Err(Fail::No("這件的程式已經交還或不改了".to_string()));
    };
    if n.is_some_and(|n| n != open.n) {
        return Err(Fail::No(
            "這件的程式換了一次拿法，再下一次同一行".to_string(),
        ));
    }
    let person = matches!(me.asker, Asker::Person);
    if !person && me.talk.as_deref() != Some(open.talk.as_str()) {
        return Err(Fail::No(format!(
            "這件的程式 {} 在另一個分頁拿的：要在這裡接著改，先問使用者，他說好再下 take-code 帶 --move",
            taipei::day_clock(open.taken_at)
        )));
    }
    Ok(open)
}

/// `job show`、`job talk` 存完多印的那行：程式還在編輯器手上、還沒交還；沒有就是 `None`。
pub fn lent_line(reader: &Reader, job: JobId) -> Result<Option<String>, StoreError> {
    Ok(reader
        .loans(job)?
        .into_iter()
        .find(|l| l.ended_at.is_none())
        .map(|l| {
            format!(
                "程式還在編輯器手上（{} 拿的），還沒交還",
                taipei::day_clock(l.taken_at)
            )
        }))
}

fn lent_ref(n: i64) -> String {
    format!("{REF_LENT}/{n}")
}

fn dropped_ref(n: i64) -> String {
    format!("{REF_DROPPED}/{n}")
}

/// 拿過來：送通道 → 拿鎖 → 重查 → `lent` 在就跳過整理 → 等 AI 停好 → 整理 → 記 `lent`。
/// `alive` 問這件還有沒有工人（問不到回錯，當成還在）；`mark` 在每一步之間叫（測試拿它模擬做到一半被砍）。
pub fn take_code(
    ctx: &Ctx,
    me: &Caller,
    job: JobId,
    switch: bool,
    alive: &dyn Fn(JobId) -> Result<bool, String>,
    wait: Duration,
    mark: Mark,
) -> Result<Taken, Fail> {
    let (n, fresh, dropping) = send(me, LoanAsk::Take { job, switch })?;
    if dropping {
        let why = "這件正在還原成拿過來時的樣子（不改了做到一半），只能再下 drop-code 把還原做完";
        // 帶 `--move` 時寫入那邊已經把那列換到這個分頁了：照實說換過來了，不說「沒有照做」。
        return Err(if switch {
            Fail::Moved(format!("換到這個分頁了；不過{why}"))
        } else {
            Fail::No(why.to_string())
        });
    }
    mark("loan:taken")?;
    let reader = Reader::open(&ctx.db)?;
    let site = site(ctx, &reader, job)?;
    let _lock = lock(&site)?;
    still_mine(me, &reader, job, Some(n))?;
    let (step, step_name) = at_step(&reader, job)?;
    if read_ref(&site.control, &lent_ref(n))?.is_none() {
        wait_stopped(&reader, job, alive, wait)?;
        // 等的這段時間裡可能被放棄或換了分頁：再查一次，不然會整理一件已經結束的工作、還說拿到了。
        still_mine(me, &reader, job, Some(n))?;
        tidy(&reader, job, step, &site, mark)?;
        mark("loan:tidied")?;
        note_lent(&site, n)?;
    }
    let merging = match read_ref(&site.control, workspace::REF_MERGING)? {
        Some(_) => Some(conflict_files(&site)?),
        None => None,
    };
    Ok(Taken {
        n,
        ai: site.ai.clone(),
        branch: workspace::branch(&site.control)?,
        step: step_name,
        merging,
        fresh,
    })
}

/// 停在第幾格與格子名；讀不出來是 `None`（照樣整理，只是不記進格的記號）。
fn at_step(reader: &Reader, job: JobId) -> Result<(Option<usize>, Option<String>), Fail> {
    let Some(Read::Ok(r)) = reader.job(job)? else {
        return Ok((None, None));
    };
    let step = match r.row.job.status {
        Status::Ready { step }
        | Status::Running { step, .. }
        | Status::WaitingYou { step, .. }
        | Status::Halted { step } => Some(step),
        _ => None,
    };
    let name = step
        .and_then(|s| r.table.as_ref()?.steps.get(s))
        .map(|s| s.id.clone());
    Ok((step, name))
}

/// 等 foreman 的 AI 停好：這件叫 AI 做、叫停兩種要做的事都做完，而且列不出這件的工人。每 2 秒看一次。
fn wait_stopped(
    reader: &Reader,
    job: JobId,
    alive: &dyn Fn(JobId) -> Result<bool, String>,
    wait: Duration,
) -> Result<(), Fail> {
    let until = Instant::now() + wait;
    loop {
        let open = reader.open_effects()?.iter().any(|e| {
            e.job == job
                && matches!(
                    e.effect,
                    Ok(foreman_core::decide::Effect::Run { .. }
                        | foreman_core::decide::Effect::Stop { .. })
                )
        });
        if !open && alive(job) == Ok(false) {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(Fail::Later(format!(
                "foreman 那邊的 AI 還在收尾，等了 {} 秒還沒停；過一分鐘再下同一行（已經拿到了，不會重拿）",
                wait.as_secs()
            )));
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// 正式的「這件還有沒有工人」：問使用者層 systemd 開頭是這件的單位。還沒有放執行資料夾的地方就是從沒起過工人。
fn worker_alive(db: &Path, job: JobId) -> Result<bool, String> {
    use crate::worker::service::Services;
    let runs = runs_dir(db);
    if !runs.is_dir() {
        return Ok(false);
    }
    let names = crate::worker::name::Names::new(&runs).map_err(|e| e.to_string())?;
    let sys = crate::worker::service::Systemd::default();
    let units = sys
        .alive(&names.job_prefix(job))
        .map_err(|e| e.to_string())?;
    Ok(!units.is_empty())
}

/// 整理 AI 那份，順序見計畫〈設計〉拿過來第 5 步：上次檢查被砍的還原 → 交衝突交到一半的退回（它自己會把換到一半的換完）、
/// 沒有就把換到一半的換完 → 下一個 AI 開始前本來就會還原的先還原 → 停在 AI 那格、這次進格的記號不在，記成現在的內容。
fn tidy(
    reader: &Reader,
    job: JobId,
    step: Option<usize>,
    site: &Site,
    mark: Mark,
) -> Result<(), Fail> {
    let control = &site.control;
    if let Some(why) = rerun_mark::undo_or_say(control)? {
        return Err(Fail::No(why));
    }
    mark("loan:undo")?;
    if read_ref(control, REF_HANDING)?.is_some() {
        let pr_head = reader.pr_state(job)?.map(|(_, h)| h).unwrap_or_default();
        undo_handing(control, &site.ai, &pr_head, mark)?;
    }
    let Some(Read::Ok(r)) = reader.job(job)? else {
        return Err(Fail::No("這件讀不出來".to_string()));
    };
    let table = r.table.as_ref();
    let restore = match (step, table) {
        (Some(s), Some(t)) => crate::worker::watch::restores_before(reader, job, s, t, control)?,
        _ => false,
    };
    let synced = workspace::finish_placing(control, &site.ai, restore)?;
    mark("loan:placed")?;
    let (Some(s), Some(t)) = (step, table) else {
        return Ok(());
    };
    let Some(st) = t
        .steps
        .get(s)
        .filter(|st| matches!(st.body, Body::Ai { .. }))
    else {
        return Ok(());
    };
    let entry = r.row.job.entries.get(&s).copied().unwrap_or(1);
    let name = entry_ref(&st.id, entry);
    if read_ref(control, &name)?.is_none() {
        let snap = snapshot(control, &site.ai, &synced)?;
        set_ref(control, &name, &snap.tree)?;
    }
    Ok(())
}

/// 把整理好的內容記成 `lent/<n>`：一顆接在控制程式那份 HEAD 後面的提交，說明裡記 stash 幾行與帶不走的檔。
fn note_lent(site: &Site, n: i64) -> Result<(), Fail> {
    let snap = snapshot(
        &site.control,
        &site.ai,
        &workspace::synced_tree(&site.control)?,
    )?;
    let stash = stash_lines(&site.ai).map_or_else(|| "讀不到".to_string(), |k| k.to_string());
    let mut msg = format!("編輯器第 {n} 次拿走時的內容\n\n{STASH_KEY}{stash}\n");
    for s in stuck_set(&snap) {
        msg.push_str(&format!("{STUCK_KEY}{s}\n"));
    }
    let c = commit(site, &snap.tree, &head(&site.control)?, &msg)?;
    set_ref(&site.control, &lent_ref(n), &c)?;
    Ok(())
}

const STASH_KEY: &str = "stash 紀錄行數：";
const STUCK_KEY: &str = "帶不走：";

fn commit(site: &Site, tree: &str, parent: &str, msg: &str) -> Result<String, String> {
    Ok(Git::local(&site.control)
        .args(["commit-tree", tree, "-p", parent, "-F", "-"])
        .signed_as(&site.repo)
        .input(msg.as_bytes().to_vec())
        .run()?
        .line())
}

fn stuck_set(snap: &Snap) -> BTreeSet<String> {
    snap.stuck.iter().map(workspace::Stuck::say).collect()
}

/// `lent/<n>` 記的：提交、內容、stash 行數（讀不到是 `None`）、帶不走的檔。
struct Lent {
    commit: String,
    tree: String,
    stash: Option<u64>,
    stuck: BTreeSet<String>,
}

fn read_lent(control: &Path, n: i64) -> Result<Option<Lent>, String> {
    let Some(commit) = read_ref(control, &lent_ref(n))? else {
        return Ok(None);
    };
    let msg = Git::local(control)
        .args(["log", "-1", "--format=%B", &commit])
        .run()?
        .line();
    let stash = msg
        .lines()
        .find_map(|l| l.strip_prefix(STASH_KEY))
        .and_then(|v| v.trim().parse().ok());
    let stuck = msg
        .lines()
        .filter_map(|l| l.strip_prefix(STUCK_KEY))
        .map(str::to_string)
        .collect();
    Ok(Some(Lent {
        tree: tree_of(control, &commit)?,
        commit,
        stash,
        stuck,
    }))
}

/// AI 那份用過幾次 stash：直接讀 `.git/logs/refs/stash` 數行數，不在 AI 那份下 git。
/// 檔或上面幾層不在算 0（從沒用過 stash）；哪一層是捷徑、不是一般的檔、太大算讀不到（`None`）。
pub fn stash_lines(ai: &Path) -> Option<u64> {
    let mut dir = ai.to_path_buf();
    for part in [".git", "logs", "refs"] {
        dir.push(part);
        match std::fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return None,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(0),
            Err(_) => return None,
        }
    }
    match read_file::read_regular(&dir.join("stash"), STASH_MAX) {
        Ok((bytes, _)) => u64::try_from(bytes.iter().filter(|b| **b == b'\n').count()).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(0),
        Err(_) => None,
    }
}

/// 有衝突記號的檔：AI 那份上次同步的內容（解衝突時換成帶記號的那份）裡，有一行以 `<<<<<<< ` 開頭的。只讀控制程式那份的 git。
fn conflict_files(site: &Site) -> Result<Vec<String>, String> {
    let at = workspace::synced_tree(&site.control)?;
    let out = Git::local(&site.control)
        .args(["grep", "-l", "-e", "^<<<<<<< ", &at, "--"])
        .output()?;
    if out.code > 1 {
        return Err(format!("找不出有衝突記號的檔：{}", out.stderr.trim()));
    }
    let out = out.line();
    // `git grep` 在一份內容上找時每行前面帶「內容編號:」。
    Ok(out
        .lines()
        .map(|l| l.split_once(':').map_or(l, |(_, p)| p).to_string())
        .collect())
}

/// 交還：拿鎖 → 重查 → `lent` 在就先查 stash → 跟 `lent` 一樣（或 `lent` 還不在）就放手，不一樣就交還。
pub fn hand_back_code(ctx: &Ctx, me: &Caller, job: JobId, note: &str) -> Result<Returned, Fail> {
    if note.trim().is_empty() {
        return Err(Fail::No(
            "交還要寫改了什麼、為什麼（--note-file 那份檔是空的）".to_string(),
        ));
    }
    let reader = Reader::open(&ctx.db)?;
    let site = site(ctx, &reader, job)?;
    let _lock = lock(&site)?;
    let open = still_mine(me, &reader, job, None)?;
    let unchanged = match read_lent(&site.control, open.n)? {
        None => true,
        Some(lent) => {
            if let (Some(was), Some(now)) = (lent.stash, stash_lines(&site.ai))
                && now > was
            {
                return Err(Fail::No(
                    "改的東西收進 git stash 了：先 `git stash pop` 放回來再交還；不要了就下 drop-code（不改了）".to_string(),
                ));
            }
            let snap = snapshot(&site.control, &site.ai, &lent.tree)?;
            snap.tree == lent.tree && stuck_set(&snap) == lent.stuck
        }
    };
    if unchanged {
        send(
            me,
            LoanAsk::DropEnd {
                job,
                unchanged: true,
            },
        )?;
        return Ok(Returned::Unchanged);
    }
    send(
        me,
        LoanAsk::HandBack {
            job,
            note: note.to_string(),
        },
    )?;
    Ok(Returned::HandedBack)
}

/// 不改了：拿鎖 → 重查 → 開始還原 → 內容跟 `lent`、跟 `dropped` 最新那份都不一樣才另存 → 還原成 `lent` → 關掉那列。
pub fn drop_code(ctx: &Ctx, me: &Caller, job: JobId, mark: Mark) -> Result<Returned, Fail> {
    let reader = Reader::open(&ctx.db)?;
    let site = site(ctx, &reader, job)?;
    let _lock = lock(&site)?;
    let open = still_mine(me, &reader, job, None)?;
    send(me, LoanAsk::DropBegin { job })?;
    mark("loan:drop-begun")?;
    let Some(lent) = read_lent(&site.control, open.n)? else {
        send(
            me,
            LoanAsk::DropEnd {
                job,
                unchanged: false,
            },
        )?;
        return Ok(Returned::Dropped { saved: None });
    };
    let snap = snapshot(&site.control, &site.ai, &lent.tree)?;
    let name = dropped_ref(open.n);
    let last = read_ref(&site.control, &name)?;
    let last_tree = last
        .as_deref()
        .map(|c| tree_of(&site.control, c))
        .transpose()?;
    if snap.tree != lent.tree && last_tree.as_deref() != Some(snap.tree.as_str()) {
        let parent = last.as_deref().unwrap_or(&lent.commit);
        let msg = format!("編輯器第 {} 次拿走後不改了，丟掉前另存的內容\n", open.n);
        let c = commit(&site, &snap.tree, parent, &msg)?;
        set_ref(&site.control, &name, &c)?;
    }
    mark("loan:saved")?;
    put_back(&site.control, &site.ai, &lent.tree)?;
    mark("loan:restored")?;
    send(
        me,
        LoanAsk::DropEnd {
            job,
            unchanged: false,
        },
    )?;
    let saved = read_ref(&site.control, &name)?.map(|_| name);
    Ok(Returned::Dropped { saved })
}

/// 不改了會丟掉哪些檔：跟 `lent` 比。不送通道、不動記號與資料夾（只會在控制程式那份的 git 多存檔案內容）。
pub fn list_code(ctx: &Ctx, me: &Caller, job: JobId) -> Result<Vec<String>, Fail> {
    let reader = Reader::open(&ctx.db)?;
    let site = site(ctx, &reader, job)?;
    let _lock = lock(&site)?;
    let open = still_mine(me, &reader, job, None)?;
    let Some(lent) = read_lent(&site.control, open.n)? else {
        return Ok(vec!["還沒整理好，沒有會丟的".to_string()]);
    };
    let snap = snapshot(&site.control, &site.ai, &lent.tree)?;
    let mut lines = Vec::new();
    for (path, change) in workspace::diff_trees(&site.control, &lent.tree, &snap.tree)? {
        let how = match change {
            Change::Added => "新增",
            Change::Modified => "改過",
            Change::Deleted => "刪掉",
        };
        lines.push(format!("{how}　{}", String::from_utf8_lossy(&path)));
    }
    if lines.is_empty() {
        lines.push("跟拿過來時一樣，沒有會丟的".to_string());
    }
    let stuck = stuck_set(&snap);
    if !stuck.is_empty() {
        lines.push("存不下來，還原時會刪掉、找不回：".to_string());
        for s in stuck {
            let was = if lent.stuck.contains(&s) {
                "（拿過來時就在，foreman 的 AI 留的）"
            } else {
                ""
            };
            lines.push(format!("　{s}{was}"));
        }
    }
    Ok(lines)
}

fn print_taken(ctx: &Ctx, job: JobId, t: &Taken) {
    let name = ctx.name(job);
    let head = if t.fresh {
        "拿過來了"
    } else {
        "還在你手上"
    };
    say(&format!(
        "{head}：{name} 的程式在 {}（第 {} 次拿）。",
        t.ai.display(),
        t.n
    ));
    if let Some(b) = &t.branch {
        say(&format!("分支：{b}"));
    }
    if let Some(s) = &t.step {
        say(&format!("停在：{s}"));
    }
    if let Some(files) = &t.merging {
        say("這件正在解跟主分支的衝突，這幾個檔有衝突記號：");
        for f in files {
            say(&format!("　{f}"));
        }
    }
    say(&format!(
        "規矩：直接改那個資料夾、不用提交；不換分支、不 git stash、不推；跑專案自己的測試；foreman 的 AI 改到一半的也要收乾淨；\
         交還之後要再改就再拿一次；/handoff 照存，程式留在原地。\n\
         他說「交還」：把改了什麼、為什麼寫進一個檔，跑 {}\n\
         他說不改了：先跑 {} 把會丟掉的檔念給他，他確定才跑 {}",
        ctx.cmd(&format!("hand-back {job} --note-file <檔>")),
        ctx.cmd(&format!("drop-code {job} --list")),
        ctx.cmd(&format!("drop-code {job}")),
    ));
}

fn print_returned(ctx: &Ctx, job: JobId, r: &Returned) {
    let name = ctx.name(job);
    match r {
        Returned::HandedBack => say(&format!(
            "交還了：{name} 先把你改的存進它的分支，接著跑檢查、審程式，再照原本的規則走到合併。"
        )),
        Returned::Unchanged => say(&format!(
            "沒改到東西，等於放手：{name} 照拿過來之前的地方接著走。"
        )),
        Returned::Dropped { saved: None } => say(&format!(
            "不改了：{name} 回到拿過來之前的地方接著做，沒有要另存的。"
        )),
        Returned::Dropped { saved: Some(r) } => {
            let control = Places::beside_work(&work_dir(&ctx.db)).control(job);
            say(&format!(
                "不改了：{name} 回到拿過來之前的地方接著做。丟掉的另外留了一份，要找回時放進一個空資料夾：\n\
                 git --git-dir={} archive {r} | tar -x -C <空資料夾>",
                git_dir(&control).display()
            ));
        }
    }
}
