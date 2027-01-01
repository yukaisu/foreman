//! `foreman job …`：用指令開一件工作、叫它開始、在關卡上核准或退回、停下時再試或補資料、放棄它、列出全部、
//! 看它停在哪與每一步的經過、看或改它的完成條件。
//!
//! 結束碼各是什麼見 README「用指令操作工作」那節的表（只寫在那裡）；哪種錯算哪一碼在 `code`。
//!
//! 讀的指令用只能讀的方式開資料檔，不搶鎖；寫的指令才開寫入的那一支（`store::writer`）。
//! 寫的指令拿不到寫入權（控制程式開著）時，改從資料檔旁邊的通道交給控制程式寫（`inbox::door`），
//! 印的字與結束碼由同一段程式決定。
//! 刻意不處理：拿不到鎖、通道又連不上時不重試（結束碼 3 讓人或腳本自己決定何時再來）；送出後沒等到回覆
//! 不重送（結束碼 4，重送 `job new` 會開出第二件）；寫入失敗不重試（同 `writer.rs`）。

pub mod act;
pub mod args;
pub mod criteria;
pub mod discuss;
pub mod due;
pub mod edit;
pub mod leftover;
pub mod list;
pub mod loan;
pub mod new;
pub mod press;
pub mod restream;
pub mod resub;
pub mod said;
pub mod search;
pub mod settled;
pub mod show;
pub mod takeover;
pub mod talk;
pub mod text;

use crate::cmd_table::say;
use crate::inbox::door;
use crate::inbox::wire::Waiting;
use crate::store::codes::{self, label};
use crate::store::read::{Reader, ai_of};
use crate::store::writer::{Clock, Writer};
use crate::store::{JobId, Millis, Readable, Rearrange, RunRow, StoreError};
use crate::worker::gate;
use args::Cmd;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// 這次指令用哪個資料檔、使用者有沒有自己用 `--db` 指定（有就照抄進印給他的指令裡）。
pub struct Ctx {
    pub db: PathBuf,
    pub db_flag: Option<PathBuf>,
}

impl Ctx {
    /// 印給人照抄的一整行指令，有給 `--db` 就帶上。工作寫內部數字的換成編號（`with_codes`），兩種打進指令都收。
    pub fn cmd(&self, rest: &str) -> String {
        let line = self.with_codes(&format!("foreman job {rest}"));
        match &self.db_flag {
            Some(p) => format!("{line} --db {}", shell_word(&p.to_string_lossy())),
            None => line,
        }
    }

    /// 這件給人看的編號；還沒編到、資料檔讀不到時是內部的數字。
    pub fn name(&self, job: JobId) -> String {
        let code = self.reader().and_then(|r| r.code(job).ok().flatten());
        label(job, code.as_deref())
    }

    /// 程式組的句子裡「工作 82」「foreman job show 82」換成編號（`codes::with_codes`）。
    /// 有要換的才開資料檔，一句只開一次；資料檔不在、開不了就照原樣。
    pub fn with_codes(&self, text: &str) -> String {
        let mut reader: Option<Option<Reader>> = None;
        codes::with_codes(text, |id| {
            let r = reader.get_or_insert_with(|| self.reader()).as_ref()?;
            r.code(id).ok().flatten()
        })
    }

    /// 只能讀的連線；檔不在、開不了是 `None`。不像 `open_reader` 會替舊的資料檔升級：這裡只拿來挑字。
    fn reader(&self) -> Option<Reader> {
        self.db
            .exists()
            .then(|| Reader::open(&self.db).ok())
            .flatten()
    }

    /// 同 `cmd`，換成 `foreman project …`。
    pub fn project_cmd(&self, rest: &str) -> String {
        match &self.db_flag {
            Some(p) => format!(
                "foreman project {rest} --db {}",
                shell_word(&p.to_string_lossy())
            ),
            None => format!("foreman project {rest}"),
        }
    }

    /// 同 `cmd`，換成 `foreman mainline …`。
    pub fn mainline_cmd(&self, rest: &str) -> String {
        match &self.db_flag {
            Some(p) => format!(
                "foreman mainline {rest} --db {}",
                shell_word(&p.to_string_lossy())
            ),
            None => format!("foreman mainline {rest}"),
        }
    }

    /// 同 `cmd`，換成 `foreman account …`。
    pub fn account_cmd(&self, rest: &str) -> String {
        match &self.db_flag {
            Some(p) => format!(
                "foreman account {rest} --db {}",
                shell_word(&p.to_string_lossy())
            ),
            None => format!("foreman account {rest}"),
        }
    }

    /// 同 `cmd`，換成 `foreman upgrade …`。
    pub fn upgrade_cmd(&self, rest: &str) -> String {
        match &self.db_flag {
            Some(p) => format!(
                "foreman upgrade {rest} --db {}",
                shell_word(&p.to_string_lossy())
            ),
            None => format!("foreman upgrade {rest}"),
        }
    }
}

/// `args` 是 `job` 後面的參數。
#[expect(
    clippy::too_many_lines,
    reason = "讀好參數之後，每個子指令一行接到做它的那一支"
)]
pub fn run(args: &[OsString], usage: &str) -> u8 {
    let args = match with_ids(args) {
        Ok(args) => args,
        Err(code) => return code,
    };
    let cmd = match args::parse(&args) {
        Ok(cmd) => cmd,
        Err(msg) => {
            eprintln!("{msg}\n{usage}");
            return 2;
        }
    };
    let flag = match &cmd {
        Cmd::New { db, .. }
        | Cmd::Start { db, .. }
        | Cmd::Drop { db, .. }
        | Cmd::Show { db, .. }
        | Cmd::Takeover { db, .. }
        | Cmd::List { db }
        | Cmd::Approve { db, .. }
        | Cmd::Reject { db, .. }
        | Cmd::Retry { db, .. }
        | Cmd::Give { db, .. }
        | Cmd::Switch { db, .. }
        | Cmd::SwitchBack { db, .. }
        | Cmd::Attach { db, .. }
        | Cmd::Detach { db, .. }
        | Cmd::Wait { db, .. }
        | Cmd::HoldPlan { db, .. }
        | Cmd::Edit { db, .. }
        | Cmd::ConclusionSeen { db, .. }
        | Cmd::Settle { db, .. }
        | Cmd::TakeBack { db, .. }
        | Cmd::Block { db, .. }
        | Cmd::JobTalk { db, .. }
        | Cmd::Said { db, .. }
        | Cmd::Press { db, .. }
        | Cmd::TakeCode { db, .. }
        | Cmd::HandBack { db, .. }
        | Cmd::DropCode { db, .. }
        | Cmd::Settled { db, .. }
        | Cmd::Blocks { db, .. }
        | Cmd::Search { db, .. }
        | Cmd::Discuss { db, .. }
        | Cmd::Criteria { db, .. } => db.clone(),
    };
    let home = std::env::var_os("HOME");
    let Some(db) = db_path(flag.as_deref(), std::env::var_os("XDG_DATA_HOME"), home) else {
        eprintln!("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return 2;
    };
    let ctx = Ctx { db, db_flag: flag };
    match cmd {
        Cmd::New { cmd, .. } => new::run(&ctx, *cmd),
        Cmd::Start { job, seen, .. } => act::start(&ctx, job, seen),
        Cmd::Drop {
            job, seen, reason, ..
        } => act::drop(&ctx, job, seen, &reason),
        Cmd::Show { job, .. } => show::run(&ctx, job),
        Cmd::Takeover { job, .. } => takeover::run(&ctx, job),
        Cmd::List { .. } => list::run(&ctx),
        Cmd::Approve { job, seen, .. } => act::approve(&ctx, job, seen),
        Cmd::Reject {
            job, seen, note, ..
        } => act::reject(&ctx, job, seen, &note),
        Cmd::Retry {
            job,
            seen,
            send_back: None,
            ..
        } => act::retry(&ctx, job, seen),
        Cmd::Retry {
            job,
            seen,
            send_back: Some(note),
            ..
        } => act::send_back(&ctx, job, seen, &note),
        Cmd::Give {
            job,
            seen,
            fact,
            raw,
            ..
        } => act::give(&ctx, job, seen, &fact, &raw),
        Cmd::Switch {
            job,
            seen,
            to,
            back_to,
            why,
            ..
        } => act::switch(&ctx, job, seen, to, back_to, why),
        Cmd::SwitchBack { job, seen, why, .. } => act::switch_back(&ctx, job, seen, why),
        Cmd::Attach {
            job,
            under,
            seen,
            why,
            ..
        } => act::attach(&ctx, job, under, seen, why),
        Cmd::Detach { job, seen, why, .. } => act::detach(&ctx, job, seen, why),
        Cmd::Wait {
            job,
            seen,
            after,
            not_after,
            why,
            ..
        } => act::wait(&ctx, job, seen, Rearrange::Wait { after, not_after }, why),
        Cmd::Edit { job, cmd, .. } => edit::run(&ctx, job, &cmd),
        Cmd::HoldPlan { job, seen, why, .. } => act::hold_plan(&ctx, job, seen, why),
        Cmd::ConclusionSeen { job, n, said, .. } => act::conclusion_seen(&ctx, job, n, said),
        Cmd::Settle {
            item, how, said, ..
        } => leftover::settle(&ctx, item, how, said),
        Cmd::TakeBack { item, why, .. } => leftover::take_back(&ctx, item, why),
        Cmd::Block { write, .. } => leftover::block(&ctx, write),
        Cmd::JobTalk {
            job, file, seen, ..
        } => talk::save(&ctx, job, &file, seen),
        Cmd::Said { job, file, .. } => said::run(&ctx, job, file.as_deref()),
        Cmd::Press {
            job,
            action,
            said,
            ticket,
            note,
            ..
        } => press::run(&ctx, job, action.as_deref(), said, ticket, note),
        Cmd::Settled { job, file, .. } => settled::run(&ctx, job, file.as_deref()),
        Cmd::TakeCode { job, switch, .. } => loan::take(&ctx, job, switch),
        Cmd::HandBack { job, note_file, .. } => loan::hand_back(&ctx, job, &note_file),
        Cmd::DropCode { job, list, .. } => loan::drop(&ctx, job, list),
        Cmd::Blocks { one, .. } => leftover::blocks(&ctx, one),
        Cmd::Search { ask, .. } => search::run(&ctx, &ask),
        Cmd::Discuss { about, .. } => discuss::run(&ctx, about),
        Cmd::Criteria { job, set: None, .. } => criteria::show(&ctx, job),
        Cmd::Criteria {
            job,
            set: Some(set),
            ..
        } => criteria::set(&ctx, job, &set),
    }
}

/// 參數裡的編號（`C1004`）換成內部的數字，後面全部只認數字。沒有編號就原樣回、不開資料檔。
/// 找不到那件、資料檔讀不了的印原因、回結束碼。
fn with_ids(args: &[OsString]) -> Result<Vec<OsString>, u8> {
    let (spots, flag) = args::code_spots(args);
    let mut out = args.to_vec();
    if spots.is_empty() {
        return Ok(out);
    }
    // 別的字也打錯時先講那個：編號換成隨便幾個不同的數字，參數不對就交給 `run` 照原本的說法講。
    let mut plain = args.to_vec();
    for (n, (at, _)) in (1..).zip(&spots) {
        plain[*at] = n.to_string().into();
    }
    if args::parse(&plain).is_err() {
        return Ok(plain);
    }
    let home = std::env::var_os("HOME");
    // 找不到資料檔該放哪：不換，往下由 `run` 照原本的說法講。
    let Some(db) = db_path(flag.as_deref(), std::env::var_os("XDG_DATA_HOME"), home) else {
        return Ok(plain);
    };
    let ctx = Ctx { db, db_flag: flag };
    let reader = open_reader(&ctx.db).map_err(|e| report(&ctx, &e))?;
    for (at, code) in spots {
        let found = (reader.as_ref()).map_or(Ok(None), |r| r.job_of_code(code));
        match found.map_err(|e| report(&ctx, &e))? {
            Some(id) => out[at] = id.to_string().into(),
            None => {
                let why = if reader.is_none() {
                    "（資料檔還沒建）"
                } else {
                    ""
                };
                say(&format!("沒有照做：工作 {}{} 不存在{why}", code.0, code.1));
                return Err(1);
            }
        }
    }
    Ok(out)
}

/// 資料檔放哪：`--db` → `$XDG_DATA_HOME/foreman/foreman.db` → `$HOME/.local/share/foreman/foreman.db`。
/// `XDG_DATA_HOME` 是空的或不是絕對路徑時當沒設（照 XDG 的規定）。
pub fn db_path(
    flag: Option<&Path>,
    xdg_data_home: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    if let Some(p) = flag {
        return Some(p.to_path_buf());
    }
    let xdg = xdg_data_home.map(PathBuf::from).filter(|p| p.is_absolute());
    let home = home
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".local/share"));
    xdg.or(home).map(|base| base.join("foreman/foreman.db"))
}

/// 開只能讀的連線。檔還不在回 `Ok(None)`（讀的指令不建檔）。
/// 檔的結構是舊的時，開一次寫入的那一支替它升級、馬上放掉，再開一次。拿不到鎖時不回 `Locked`：
/// 拿著的多半是舊版控制程式，等多久都不會升級，所以再讀一次，還是舊的就回 `NotCurrent`（叫人用新版重啟它）。
pub fn open_reader(db: &Path) -> Result<Option<Reader>, StoreError> {
    if !db.exists() {
        return Ok(None);
    }
    match Reader::open(db) {
        Err(StoreError::NotCurrent { .. }) => {
            match Writer::open(db, clock()) {
                // 有人拿著寫入權：可能剛好升完（新版控制程式剛起），往下再讀一次；還是舊的就由下一行回 NotCurrent。
                Err(StoreError::Locked { .. }) => {}
                other => drop(other?),
            }
            Reader::open(db).map(Some)
        }
        other => other.map(Some),
    }
}

/// 這幾件裡寫著「正在做」、其實在等的：控制程式最近一輪擋下的原因。原因只在它的記憶體裡，從指令通道問；
/// 問不到（沒開、還沒結束的執行讀不到）就是空的，照原本印。
pub fn waiting(db: &Path, reader: &Reader, reads: &[&Readable]) -> BTreeMap<JobId, Waiting> {
    let Ok(open) = reader.open_runs() else {
        return BTreeMap::new();
    };
    // 照工作、執行編號排好的：同一件後面的蓋掉前面的，跟網頁一樣取最後那次。
    let open: BTreeMap<JobId, RunRow> = open.into_iter().map(|r| (r.job, r)).collect();
    let now = now();
    let jobs: Vec<JobId> = (reads.iter())
        .filter(|r| {
            let run = open.get(&r.row.id);
            gate::holds(&r.row.job.status, ai_of(r, run, now).running, run)
        })
        .map(|r| r.row.id)
        .collect();
    door::waiting(db, &jobs)
}

/// 現在幾點（UTC 毫秒）。系統時間比 1970 早就當 0：只影響印的「幾分鐘前」。
pub fn now() -> Millis {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| Millis::try_from(d.as_millis()).unwrap_or(Millis::MAX))
        .unwrap_or(0)
}

pub fn clock() -> Clock {
    Box::new(now)
}

/// 資料檔出錯時的結束碼。寫滿、不寫 `_ =>`：之後多一種錯，這裡編譯不過，逼人決定它算哪一類。
pub fn code(e: &StoreError) -> u8 {
    match e {
        StoreError::Refused(_)
        | StoreError::Stale { .. }
        | StoreError::NoSuchJob(_)
        | StoreError::BadGiven(_)
        | StoreError::EmptyProject
        | StoreError::BadSnapshot(_)
        | StoreError::OldTable(_)
        | StoreError::NoSuchSnapshot(_)
        | StoreError::BadState { .. }
        | StoreError::BadMergeTarget { .. }
        | StoreError::NotPublished { .. }
        | StoreError::Table { .. }
        | StoreError::NoSuchVersion { .. }
        | StoreError::SwitchRefused { .. }
        | StoreError::SwitchMoved { .. }
        | StoreError::NoSwitch { .. }
        | StoreError::UpgradeRefused { .. }
        | StoreError::ReportRefused { .. }
        | StoreError::NoRiskWhy { .. }
        | StoreError::BadUnder { .. }
        | StoreError::RearrangeRefused { .. }
        | StoreError::LookRefused { .. }
        | StoreError::BriefRefused { .. }
        | StoreError::DueRefused { .. }
        | StoreError::LaneRefused(_)
        | StoreError::WaitRefused { .. }
        | StoreError::Lent { .. }
        | StoreError::MergeOnWeb { .. }
        | StoreError::StartOnWeb { .. }
        | StoreError::SpokenRefused { .. }
        | StoreError::CiOnWeb { .. }
        | StoreError::ConclusionOnWeb { .. }
        | StoreError::ConclusionRefused { .. }
        | StoreError::WordsWaiting { .. }
        | StoreError::Unsorted { .. }
        | StoreError::StillTalking(_)
        | StoreError::SettledLeft(_)
        | StoreError::LeftoversOpen { .. }
        | StoreError::NoSuchLeftover(_)
        | StoreError::NoSuchBlock(_)
        | StoreError::LeftoverSettled(_)
        | StoreError::BadLeftover { .. }
        | StoreError::TalkStale { .. }
        | StoreError::TalkTooLong { .. }
        | StoreError::SaidRefused { .. }
        | StoreError::ChoreRefused { .. }
        | StoreError::NoMainline { .. }
        | StoreError::MainlineRefused(_)
        | StoreError::NoSuchPrevent(_)
        | StoreError::PreventStale(_)
        | StoreError::PreventRefused(_)
        | StoreError::NoSub { .. }
        | StoreError::SubprojectRefused(_)
        | StoreError::ProjectNotReady { .. } => 1,
        StoreError::TooNew { .. }
        | StoreError::NotCurrent { .. }
        | StoreError::Db(_)
        | StoreError::Io(_)
        | StoreError::Closed
        | StoreError::Inbox(_)
        // 路徑打錯：跟參數打錯同一類。
        | StoreError::Missing(_)
        // 只有巡查標做完時會遇到（那一筆被繞過程式刪掉），指令碰不到；真的碰到算資料檔出錯。
        | StoreError::NoSuchEffect(_)
        // 只有巡查記收尾時會遇到，指令碰不到。
        | StoreError::TidyNotSaved(_) => 2,
        // 服務檔不重起的結束碼從 `exit.rs` 組，這個 3 要跟它同一份。
        StoreError::Locked { .. } => crate::exit::BUSY,
        // 送給控制程式了、沒等到回覆：不知道寫了沒有，跟「確定沒寫」分開。
        StoreError::NoReply { .. } => 4,
    }
}

/// 印一句話說明這個錯、回結束碼。沒照做（1）印在標準輸出，出錯、有人在寫、不知道寫了沒（2、3、4）印在錯誤輸出。
pub fn report(ctx: &Ctx, e: &StoreError) -> u8 {
    let code = code(e);
    let line = match e {
        StoreError::Stale { job, current, seen } => format!(
            "沒有照做：工作 {} 現在是第 {current} 版，你帶的是第 {seen} 版，你看到的已經是舊的；先 {} 再決定",
            ctx.name(*job),
            ctx.cmd(&format!("show {job}"))
        ),
        StoreError::ChoreRefused { .. } => format!("沒有拿掉：{e}"),
        StoreError::NoSuchJob(job) => format!("沒有照做：工作 {} 不存在", ctx.name(*job)),
        StoreError::Locked { lock_file } => format!(
            "有人在寫這個資料檔，這次沒寫；等它結束再試（鎖檔 {}）",
            lock_file.display()
        ),
        // 帶版本號的再送一次是安全的（寫過了會被擋成舊的）；開工作再送會開出第二件，所以叫人先找。
        StoreError::NoReply { job: Some(job) } => {
            format!("{e}；先 {} 看一次再決定", ctx.cmd(&format!("show {job}")))
        }
        StoreError::NoReply { job: None } => format!(
            "{e}；先 {} 找同標題、剛剛開的那件，沒有再開",
            ctx.cmd("list")
        ),
        StoreError::NotCurrent { .. } => format!("出錯：{e}；控制程式開著的話，先用新版重啟它"),
        // 給了 `--db` 的，要下的兩行也要帶：不帶會查到另一份資料檔。
        StoreError::ProjectNotReady { project, why } => format!(
            "沒有照做：{why}。{}",
            crate::store::probe::next_steps(project, |rest| ctx.project_cmd(rest))
        ),
        // 程式自己開的（查專案、改版）沒地方寫主線，只能先對好；`job new` 自己印另一種（`new.rs`）。
        // 「不分專案」不能對到主線（`mainline set` 不收），只講原因。
        StoreError::NoMainline {
            project,
            given: None,
            ..
        } if project != crate::store::NO_PROJECT => format!(
            "沒有照做：{e}。{}，再下一次",
            crate::store::mainline_fix(project, |rest| ctx.mainline_cmd(rest))
        ),
        // `job new` 自己印、搬舊看板印表時就列在「不搬」：只有同一次搬家算完表、還沒寫進去之前，別的對話剛好改了主線名單
        // 才走到這裡（之後才改的，碼會對不上、整批不搬）。時間差太窄，刻意不寫測試。
        StoreError::NoMainline {
            given: Some(said), ..
        } => format!(
            "沒有照做：{e}。先 {} 登記它，或 {} 併進現有的一條，再下一次",
            ctx.mainline_cmd(&format!("set {}", shell_word(said))),
            ctx.mainline_cmd(&format!(
                "set <主線> --old {}",
                shell_word(&format!("<舊看板代號>={said}"))
            ))
        ),
        // 認出不是該收的人下的（`who`）：那句話本身就講清楚了，照原樣印，不套「控制程式不收」
        // （指令那頭自己擋的時候根本沒連控制程式）。
        StoreError::Inbox(why) if why.starts_with(crate::who::REFUSED) => why.clone(),
        other if code == 1 => format!("沒有照做：{}", shown(ctx, other)),
        other => format!("出錯：{}", shown(ctx, other)),
    };
    if code == 1 {
        say(&line);
    } else {
        eprintln!("{line}");
    }
    code
}

/// 錯誤那句照印；整句都是程式組的那幾種，裡面的內部數字換成編號（`Ctx::with_codes`）。
/// 沒列的照印數字：夾著別人寫的字（AI 引的原話、使用者打的主線名、談到哪的摘要、各種「不收」的理由），
/// 整句換會連那些字一起改掉。新加的錯誤種類預設不換，確定整句都是程式寫的才加進來。
/// 只列逐句查過的；`RearrangeRefused`、`WaitRefused` 這類帶 `why` 的還沒查過裡面會不會夾別人的字，先照印數字。
pub fn shown(ctx: &Ctx, e: &StoreError) -> String {
    let program_only = matches!(
        e,
        StoreError::NoSuchJob(_)
            | StoreError::Stale { .. }
            | StoreError::NoSwitch { .. }
            | StoreError::SwitchMoved { .. }
            | StoreError::LeftoversOpen { .. }
            | StoreError::TalkStale { .. }
            | StoreError::TalkTooLong { .. }
            | StoreError::Lent { .. }
            | StoreError::MergeOnWeb { .. }
            | StoreError::StartOnWeb { .. }
            | StoreError::CiOnWeb { .. }
            | StoreError::ConclusionOnWeb { .. }
            | StoreError::WordsWaiting { .. }
            | StoreError::Unsorted { .. }
    );
    if program_only {
        ctx.with_codes(&e.to_string())
    } else {
        e.to_string()
    }
}

/// 資料檔還沒建時讀的指令印的話。
pub fn no_db(job: JobId) -> u8 {
    say(&format!("沒有照做：工作 {job} 不存在（資料檔還沒建）"));
    1
}

/// 值照抄進指令時，有空白或特殊字（含空字串）就用單引號包起來。
pub fn shell_word(s: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+=:,".contains(c);
    if !s.is_empty() && s.chars().all(plain) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}
