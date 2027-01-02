//! 寫資料檔的唯一一條路：鎖、寫入的執行緒、開工作；一件事發生時的寫入交給 `apply.rs`，用這裡開好的連線。
//! 整個 repo 只有這裡開「可寫」的連線。
//!
//! - 鎖：資料檔路徑後面加 `.lock` 的小檔，用作業系統的檔案鎖，同時只有一支程式掛得上；
//!   程式結束或被砍，鎖自動放掉。鎖在開資料庫之前拿，跟著寫入的執行緒一直拿到它結束。
//! - 寫入由一條執行緒一次做一件，別人把要求排隊送給它。它不讀檔：開工作要的凍結內容由送要求的人先備好。
//! - 寫成功之後才發「資料變了」的通知，失敗不發。標一筆要做的事做完（`mark_done`）是記帳，
//!   只改 `effects`、不動工作那一列，所以版本號不加、也不發通知。訂閱和寫入走同一條佇列，先訂閱就一定收得到之後那一則。
//!   新首頁靠這些通知更新，所以改到它那一包內容的寫入都要發：寫入照例經 `Out::answer` 回，它要你填要通知什麼；
//!   但分支裡直接 `reply.send` 回（像 `Flush`）照樣編得過，也不會等磁碟，新加一種寫入時審查要看它走哪條。
//! - 不重試：寫入失敗（磁碟滿、檔壞掉）重做一次結果不會不一樣，直接把錯誤回給送要求的人。
//!   被拒絕的事（`Refused`、`Stale`）也不重試：重送一樣會被拒絕，由送的人重新讀過再決定。
//!   照設計不會碰到「資料庫忙」（寫入只有這一條連線，別人只讀，WAL 下讀不擋寫）；
//!   rusqlite 預設遇到忙自己等最多 5 秒，這個預設留著，真的逾時就當一般錯誤回出去。
//! - `after` 指到已經做完的工作等於不用等；指到已經取消的照樣開得成，按過開始後由巡查停下等你
//!   （規則在 `foreman_core::start`）。刻意不擋：有人繞過程式、直接拿別的工具改資料檔。
//! - 寫入的執行緒刻意不印任何摘要行：它沒有自己的輸出，常駐那條線加。
//! - 記帳（`Handle::ledger`）只改每次執行那一列，不加版本號；只有「在不在」翻面的那幾筆發通知。它跟交結果、重派走同一條
//!   寫入的執行緒，一件一件做，所以一列收尾之後才到的記帳改不到它（條件帶 `ended_at IS NULL`）。
//!   好幾筆記帳可以包成一次寫入（`Handle::ledger_many`）：同一個交易；任一筆出錯整批退回。
//! - 每個 `Handle` 的複本共用一組計數（`Handle::spent`）：送出要求到收到回覆的次數與累計時間，給印「慢的那一輪
//!   時間花在哪」用。指令通道那條執行緒用的也是複本，它同時寫的也算進去（只會讓數字偏大，不影響任何判斷）。
//! - 等磁碟（叫作業系統把寫入日誌真的寫進磁碟、寫完才回來；停電後還在的只有等過的）：寫完一筆不等，
//!   由 `Disk` 決定什麼時候等。人按的（網頁、指令）寫成功後先等磁碟才回「照做了」；控制程式自己寫的不等，
//!   由巡查每一輪列完要做的事之後叫一次 `Handle::flush`（為什麼這樣就夠見 `engine/mod.rs` 檔頭「列完清單後等一次」）。
//!   開檔時算「寫過還沒等」：上一支可能被砍，留下還沒進磁碟的寫入，所以每支開起來第一次等磁碟一定真的等。
//!   等磁碟出錯不重試、寫入的執行緒直接停下（之後的要求都回 `Closed`）：出錯之後作業系統可能已經把那段標成
//!   不必再寫，再等一次會回成功、資料卻沒進磁碟；停下讓巡查以「暫時失敗」結束，錯誤被看見。
//! - 搬寫入日誌（WAL 檔裡的新頁抄回主檔）：交給旁邊的 `Mover`，滿 1,000 頁才搬，寫入的這條不自己搬
//!   （搬的時候要等磁碟，在這條做會讓那一輪卡住）。`Mover` 另開一條可寫連線，但只搬頁、不寫資料。

use super::Actor;
use super::checkup::{self, Acted, CheckupWrite};
use super::codes::Numbering;
use super::notes::{self, NoteDone, NoteWrite};
use super::schema;
use super::sorted::{self, SortDone, SortWrite};
use super::spoken::SpokenWrite;
use super::stall::{self, Acted as StallActed, Key as StallKey, StallWrite};
use super::talks::{self, TalkWrite};
use super::{
    ALERT_ACCOUNT, ALERT_MODEL, ALERT_PUT_BACK, ALERT_STALL_FINE, AccountWrite, Act, AlertWrite,
    Applied, BlockDone, BlockWrite, BoardTable, Brief, BriefAct, By, Changed, ChoreDrop,
    ChoreDropped, DigestOpened, DropTrial, Dropped, DueAct, DueSet, EditAct, EffectId, GrantAct,
    HeldDone, HeldWrite, JobId, KeepAct, LaneNew, LaneOpened, LaneWrap, LaneWrapped, Ledger,
    LedgerAct, LeftoverDone, LeftoverWrite, LoanDone, LoanWrite, LookAct, MainlineDone,
    MainlineSet, MarkAct, Marked, Millis, MoveAct, NewChild, NewJob, NoUpgrade, OpenChildren,
    OpenDigest, Opened, Opening, PaceWrite, PickAct, PreventAct, PreventDone, Project, Publish,
    PublishOutcome, Published, PullDone, QuestionDone, QuestionWrite, RearrangeAct, ReopenAct,
    Reopening, RepickLaterAct, SeenWrite, SettleAct, Settled, SettledDone, SettledWrite,
    StoreError, SubprojectDone, SubprojectSet, SwitchAct, SwitchBack, TableRefusal, TakeBackAct,
    TidyState, TidyWrite, TookBack, UPGRADE_TABLE, UndoAct, UpgradeDone, UpgradeOpening,
    UpgradeWrite, WaitDone, WaitWrite, Words, apply, probe,
};
use crate::engine::program::github::issue;
use crate::only_you;
use foreman_core::card::{WORK_TYPES, type_for};
use foreman_core::decide::{self, Effect, Event, Job, Note, Refusal, Status};
use foreman_core::place::{self, Place};
use foreman_core::plan_gate::{PlanGate, plan_gate};
use foreman_core::snapshot::{self, Snapshot};
use foreman_core::start::{self, Gate, Waited};
use foreman_core::table::{self, Table, Value};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// 現在幾點；測試傳固定的時間。
pub type Clock = Box<dyn Fn() -> Millis + Send>;

/// 讓寫入日誌真的進磁碟那一步，收的是開檔時就開好、一直拿著的 `-wal` 檔把手。正式的見 `sync_wal`；
/// 測試換成自己的（數次數、造錯、把資料檔複製一份當成停電後磁碟上剩下的）。
pub type SyncWal = Box<dyn FnMut(&File) -> std::io::Result<()> + Send>;
/// 搬寫入日誌那條「搬一次」那一步，回 `(日誌裡的頁數, 搬了幾頁)`。正式的是 `PRAGMA wal_checkpoint(PASSIVE)`。
pub type Checkpoint = Box<dyn FnMut(&Connection) -> rusqlite::Result<(i64, i64)> + Send>;
/// 搬寫入日誌那條出了不能再試的錯，寫在這裡給寫入的執行緒看（看到就停下）。
pub type MoverError = Arc<Mutex<Option<String>>>;

/// 寫入日誌沒搬回主檔的頁數到這麼多，搬日誌那條才搬一次。照 SQLite 自己的預設門檻（約 4 MB）：搬得太勤
/// 每次都要等磁碟，太少日誌變大、讀的人要多翻。什麼時候調：千件壓力測試結束印的「還沒搬回主檔」常常接近
/// 這個數、或搬一次花的時間大到拖慢讀取時。
pub const MOVE_AT_PAGES: i64 = 1_000;
/// 寫入那條連線自己搬的門檻，只當保險：搬日誌那條壞了才會碰到（約 80 MB）。設成搬日誌那條的 20 倍，
/// 平常一定先被那條搬掉；調 `MOVE_AT_PAGES` 時跟著維持遠大於它。
const SELF_MOVE_AT_PAGES: i64 = 20_000;
/// 搬日誌那條多久看一次頁數。巡查每秒一輪、一輪寫不到 1,000 頁，一秒看一次不會讓日誌積過門檻太多；
/// 看一次只是讀頁數、不等磁碟。叫停不受這個間隔影響（`recv_timeout` 一收到就走）。
const MOVER_EVERY: Duration = Duration::from_secs(1);

/// 等磁碟與搬日誌那兩步；正式的用 `DiskHooks::real()`，測試換掉來數次數、造錯。
pub struct DiskHooks {
    pub sync: SyncWal,
    pub checkpoint: Checkpoint,
}

impl DiskHooks {
    pub fn real() -> DiskHooks {
        DiskHooks {
            sync: Box::new(sync_wal),
            checkpoint: Box::new(|conn| wal_checkpoint(conn, "PASSIVE")),
        }
    }
}

enum Request {
    /// 第二欄：開在哪件統籌工作底下。
    OpenJob(
        Box<NewJob>,
        Option<JobId>,
        SyncSender<Result<JobId, StoreError>>,
    ),
    OpenChildren(Box<OpenChildren>, SyncSender<Result<Opened, StoreError>>),
    Apply(Box<Act>, SyncSender<Result<Applied, StoreError>>),
    Move(Box<MoveAct>, SyncSender<Result<Applied, StoreError>>),
    Edit(Box<EditAct>, SyncSender<Result<Applied, StoreError>>),
    /// 標上、拿掉「計畫要使用者本人看」（規則在 `look.rs`）。
    Look(Box<LookAct>, SyncSender<Result<Applied, StoreError>>),
    Brief(Box<BriefAct>, SyncSender<Result<Applied, StoreError>>),
    Due(Box<DueAct>, SyncSender<Result<DueSet, StoreError>>),
    /// 勾或取消勾授權（規則與照授權過關在 `grant.rs`）。
    Grant(Box<GrantAct>, SyncSender<Result<Applied, StoreError>>),
    /// 收掉一件剩下的事（規則在 `leftovers.rs`）。
    Settle(Box<SettleAct>, SyncSender<Result<Settled, StoreError>>),
    /// 每日整理的一則開成工作（規則在 `digest.rs`）。
    OpenDigest(
        Box<OpenDigest>,
        SyncSender<Result<Option<DigestOpened>, StoreError>>,
    ),
    /// 新面板開一件工作、把一件升級成子專案（規則在 `lane.rs`）。
    /// 新面板開一件；第二格是從哪一條記下的事開的（〔開成工作〕），一般開的是 `None`。
    LaneNew(
        Box<LaneNew>,
        Option<i64>,
        SyncSender<Result<LaneOpened, StoreError>>,
    ),
    LaneWrap(Box<LaneWrap>, SyncSender<Result<LaneWrapped, StoreError>>),
    /// 把處理過的一件拿回來（規則在 `leftovers.rs`）。
    TakeBack(Box<TakeBackAct>, SyncSender<Result<TookBack, StoreError>>),
    /// 從小事清單拿掉一件（規則在 `chores.rs`）。
    DropChore(ChoreDrop, SyncSender<Result<ChoreDropped, StoreError>>),
    Block(BlockWrite, SyncSender<Result<BlockDone, StoreError>>),
    JobTalk(TalkWrite, SyncSender<Result<i64, StoreError>>),
    /// 記下哪一版結論給使用者看過了（規則在 `conclusion.rs`）。
    ConclusionSeen(SeenWrite, SyncSender<Result<i64, StoreError>>),
    Spoken(SpokenWrite, SyncSender<Result<i64, StoreError>>),
    SortSaid(Box<SortWrite>, SyncSender<Result<SortDone, StoreError>>),
    /// 交代談定的事去了哪裡（規則在 `settled.rs`）。
    SettledTo(
        Box<SettledWrite>,
        SyncSender<Result<SettledDone, StoreError>>,
    ),
    /// 把舊看板的定案表抄進主線定過的事（規則在 `settled_pull.rs`）。只有人會做。
    PullSettled(Vec<BoardTable>, SyncSender<Result<PullDone, StoreError>>),
    /// 巡查把一件剩下的事開成工作（規則在 `leftovers.rs`）。
    Leftover(
        Box<LeftoverWrite>,
        SyncSender<Result<LeftoverDone, StoreError>>,
    ),
    /// 避免再犯：人決定、併與拆、從檔案送進來；巡查替一件欠答的開補答（規則在 `prevent.rs`）。
    Prevent(Box<PreventAct>, SyncSender<Result<PreventDone, StoreError>>),
    OpenAsk(
        Box<(JobId, Snapshot)>,
        SyncSender<Result<Option<JobId>, StoreError>>,
    ),
    /// 換到步驟表另一版、換回（規則在 `apply.rs` 的 `switch_table`、`switch_back`）。
    Switch(Box<SwitchAct>, SyncSender<Result<Applied, StoreError>>),
    SwitchBack(Box<SwitchBack>, SyncSender<Result<Applied, StoreError>>),
    /// 收到統籌工作底下（規則在 `attach.rs`）、從底下拿出來、改要等誰（`rearrange.rs`）。
    Rearrange(Box<RearrangeAct>, SyncSender<Result<Applied, StoreError>>),
    /// 放著等、不再等、條件到了（規則在 `waits.rs`）。
    Wait(Box<WaitWrite>, SyncSender<Result<WaitDone, StoreError>>),
    /// 自己開始的兩個開關、7 天用量的讀數（規則在 `pace.rs`）；回有沒有變。
    Pace(Box<PaceWrite>, SyncSender<Result<bool, StoreError>>),
    /// 面板的〔工具自己合〕開或關（`grant.rs` 的 `own_switch`）：只有網頁送，回改到的工作（編號, 新的版本號）。
    OwnSwitch(bool, SyncSender<Result<Vec<(JobId, i64)>, StoreError>>),
    /// 已結束的重新開啟（規則在 `reopen.rs`）。
    Reopen(ReopenAct, SyncSender<Result<Reopening, StoreError>>),
    /// 合併後改選另開一件（規則在 `repick_later.rs`）。
    RepickLater(RepickLaterAct, SyncSender<Result<Reopening, StoreError>>),
    /// 改版工作拿不準的那件選做法（規則在 `apply.rs` 的 `pick_upgrade`）。
    PickUpgrade(Box<PickAct>, SyncSender<Result<Applied, StoreError>>),
    /// 改版工作核准前把一件留在舊版（規則在 `apply.rs` 的 `keep_upgrade`）。
    KeepUpgrade(Box<KeepAct>, SyncSender<Result<Applied, StoreError>>),
    /// 記下的事：記一句、劃掉、拿回來（規則在 `notes.rs`）。
    Note(Box<NoteWrite>, SyncSender<Result<NoteDone, StoreError>>),
    /// 系統通知標看過（規則在 `apply.rs` 的 `notice_seen`）。
    NoticeSeen(i64, SyncSender<Result<(), StoreError>>),
    /// 〔收尾〕裡一件做完的結果標看過（規則在 `apply.rs` 的 `result_seen`）。
    ResultSeen(JobId, By, SyncSender<Result<(), StoreError>>),
    /// 改版工作換過的那件換回去（規則在 `apply.rs` 的 `undo_upgrade`）。
    UndoUpgrade(Box<UndoAct>, SyncSender<Result<Applied, StoreError>>),
    /// 改版工作三格程式動作的寫入（規則在 `apply.rs` 的 `upgrade`）。
    Upgrade(
        Box<UpgradeWrite>,
        SyncSender<Result<UpgradeDone, StoreError>>,
    ),
    /// 標一筆要做的事做完了。記帳類：只改 effects，不動 jobs、不發通知。
    MarkDone(EffectId, SyncSender<Result<(), StoreError>>),
    /// 打開發號，參數是舊看板的資料夾（規則在 `codes.rs`）。只有常駐的 `foreman run` 送。
    NumberJobs(Option<PathBuf>, SyncSender<Result<(), StoreError>>),
    /// 發號用的舊看板資料夾（`number_jobs` 給的）；沒打開發號是 `None`。
    Board(SyncSender<Result<Option<PathBuf>, StoreError>>),
    Subscribe(Sender<Changed>),
    /// 等到這個要求之前寫的都真的進磁碟（巡查每輪列完要做的事之後送）。
    Flush(SyncSender<Result<(), StoreError>>),
    /// 同上，送的人不等回覆：巡查每輪結束時送，讓等待落在兩輪中間的空檔。出錯照樣讓寫入的執行緒停下。
    FlushSoon,
    /// 記帳：只改每次執行那一列；「在不在」翻面才發通知。
    Ledger(Box<LedgerAct>, SyncSender<Result<bool, StoreError>>),
    /// 好幾筆記帳包成一個交易。
    LedgerMany(Vec<LedgerAct>, SyncSender<Result<Vec<bool>, StoreError>>),
    /// 發布步驟表（現行版可能開一件改版工作，開了才發那件的通知）、取消試用（不動工作、不發通知）。
    Publish(
        Box<(Publish, By)>,
        SyncSender<Result<Published, StoreError>>,
    ),
    DropTrial(
        Box<(DropTrial, By)>,
        SyncSender<Result<Dropped, StoreError>>,
    ),
    /// 登記專案（同名的整列換掉）。不動工作、不發通知。
    SetProject(Box<(Project, By, bool)>, SyncSender<Result<(), StoreError>>),
    /// 登記主線（規則在 `mainline.rs`）。同一筆補上舊工作的主線，補了的發通知。只有人會做。
    SetMainline(
        Box<MainlineSet>,
        SyncSender<Result<MainlineDone, StoreError>>,
    ),
    /// 登記子專案（規則在 `subproject.rs`）。不動工作：分法現算，所以不發通知。只有人會做。
    SetSubproject(
        Box<SubprojectSet>,
        SyncSender<Result<SubprojectDone, StoreError>>,
    ),
    /// 專案自動開的小修改回要等你按〔開始〕；回有沒有這個專案。只有人會做。
    AutoStartOff(String, SyncSender<Result<bool, StoreError>>),
    /// 設、清某個專案的產出放哪（`None` 是清掉）；回原本設的。只有人會做。
    ProjectOutputs(
        Box<(String, Option<String>)>,
        SyncSender<Result<Option<String>, StoreError>>,
    ),
    /// 改一件工作記的產出資料夾（搬家、搬回）。只有人會做。
    OutputsMove(
        Box<super::OutputsMove>,
        SyncSender<Result<super::OutputsMoved, StoreError>>,
    ),
    /// 打開網頁按鈕；關掉並讓配過的全部作廢（回作廢幾個）；存一把新鑰匙的指紋（按鈕關著就不存、回 `false`）。
    WebOpen(SyncSender<Result<(), StoreError>>),
    WebOff(SyncSender<Result<usize, StoreError>>),
    AddKey(String, SyncSender<Result<bool, StoreError>>),
    /// 帳號用量、停用、放開（`AccountWrite`）；回這一筆動到哪幾個帳號（放開了誰、記了誰），沒動到是空的。
    Account(
        Box<AccountWrite>,
        SyncSender<Result<Vec<String>, StoreError>>,
    ),
    /// 頁頂提醒開、收（`AlertWrite`）；回有沒有變（新開、換了原文、收掉）。
    Alert(Box<AlertWrite>, SyncSender<Result<bool, StoreError>>),
    /// 使用者自己的記帳（`MarkAct`）：不動版本號。
    Mark(Box<MarkAct>, SyncSender<Result<Marked, StoreError>>),
    /// 等 10 秒的選擇（`HeldWrite`，規則在 `apply.rs` 的 `held`）。
    Held(Box<HeldWrite>, SyncSender<Result<HeldDone, StoreError>>),
    /// AI 問的題：答、再討論、到期（`QuestionWrite`，規則在 `apply.rs` 的 `question`）。
    Question(
        Box<QuestionWrite>,
        SyncSender<Result<QuestionDone, StoreError>>,
    ),
    /// 放棄的工作收尾做到哪（`TidyWrite`）。不動工作、不加版本號。
    /// 回改了 PR 狀態時那件工作的版本號（發通知用），沒改是 `None`。
    Tidy(
        Box<TidyWrite>,
        SyncSender<Result<(Option<i64>, bool), StoreError>>,
    ),
    /// 查停下原因那一列查到哪（`CheckupWrite`）。不動工作、不加版本號。回有沒有改到。
    Checkup(Box<CheckupWrite>, SyncSender<Result<bool, StoreError>>),
    /// 看 AI 有沒有卡住那一列（`StallWrite`）。不動工作、不加版本號。回有沒有真的多一列或換狀態。
    Stall(Box<StallWrite>, SyncSender<Result<bool, StoreError>>),
    /// 查完的那一列照答案動手（`checkup::act`）：（工作, 停下那次的編號）。回判了什麼；別人判過了是 `None`。
    CheckupAct(JobId, u64, SyncSender<Result<Option<Acted>, StoreError>>),
    /// 看完卡住沒的那一列照答案動手（`stall::act`）：（那一列, 做事那支的工人這一輪在不在）。
    StallAct(StallKey, bool, SyncSender<Result<StallActed, StoreError>>),
    Loan(Box<LoanWrite>, SyncSender<Result<LoanDone, StoreError>>),
    Shutdown,
}

/// 擁有寫入的執行緒。丟掉時叫它結束並等它結束（鎖跟著放掉）。
pub struct Writer {
    tx: Sender<Request>,
    thread: Option<JoinHandle<()>>,
    spent: Arc<Spent>,
    stopped: StopReason,
}

/// 給別的執行緒送要求用。
#[derive(Clone)]
pub struct Handle {
    tx: Sender<Request>,
    spent: Arc<Spent>,
    stopped: StopReason,
    /// 替使用者按的那一份複本才有：核對過他那句話記下的那一列（`for_spoken`）。
    spoken: Option<i64>,
}

/// 寫入那支因為等磁碟或搬日誌出錯而停下時，停下的原因（所有 `Handle` 共用）。之後的要求只會拿到 `Closed`，
/// 原因在這裡查（`Handle::stopped_because`），也會印一行到標準錯誤（裝成服務時進系統紀錄）。
type StopReason = Arc<Mutex<Option<String>>>;

/// 等寫入回覆的次數與累計奈秒，所有 `Handle` 複本共用。只加不減，讀的一方自己相減。
#[derive(Debug, Default)]
struct Spent {
    count: AtomicU64,
    nanos: AtomicU64,
}

/// 鎖檔的路徑：資料檔真正的位置後面加 `.lock`。同一個檔換一條路徑開（符號連結、相對路徑）
/// 也要對到同一個鎖檔，所以先找出檔真正在哪；檔還不在時找它所在資料夾真正在哪。
/// 刻意不處理：資料檔本身是指向還不存在的檔的連結時，連結與目標各對到一把鎖（要先特地放這種連結才會碰到）。
pub fn lock_path(db: &Path) -> PathBuf {
    beside(db, ".lock")
}

/// 資料檔真正的位置後面加 `suffix`（找真正位置的規則見 `lock_path`）。指令通道的連接口也用這個。
pub fn beside(db: &Path, suffix: &str) -> PathBuf {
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
    name.push(suffix);
    PathBuf::from(name)
}

/// 拿資料檔的鎖，不開資料檔。`Writer` 開檔與放回還沒推的改動（`backup_put_back.rs`，不寫資料檔，只要控制程式開不起來）共用。
pub(crate) fn take_lock(db: &Path) -> Result<DbLock, StoreError> {
    let lock_file = lock_path(db);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_file)
        .map_err(|e| StoreError::Io(format!("開不了鎖檔 {}：{e}", lock_file.display())))?;
    match file.try_lock() {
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
    let mut lock = DbLock(file);
    // 只給人看是誰拿著，程式不讀它；寫不進去不影響鎖。
    let _ = lock
        .0
        .set_len(0)
        .and_then(|()| writeln!(lock.0, "{}", std::process::id()));
    Ok(lock)
}

impl Writer {
    /// 照順序：拿鎖 → 開連線 → 不是 foreman 的檔就停 → 看結構版本（比程式新就回 TooNew；到這裡還沒寫過檔）→ 設 WAL 與 synchronous
    /// → 升級（migrate 自己關、開外鍵）→ 起執行緒。任何一步失敗都不起執行緒。
    /// 鎖檔在認檔之前就建（鎖要在開資料庫之前拿），所以被拒絕時旁邊會留一個空的 `.lock`：
    /// 它是這支程式自己的鎖檔、不是那個檔的一部分，刻意不刪（刪了別人可能正拿著它）。
    pub fn open(path: &Path, clock: Clock) -> Result<Writer, StoreError> {
        Writer::open_with(path, clock, DiskHooks::real())
    }

    /// 同 `open`，等磁碟與搬日誌那兩步換成 `hooks` 的（測試用）。`-wal` 檔的把手或搬日誌那條的連線開不了
    /// 就回錯、不起執行緒：不默默少一條。
    pub fn open_with(path: &Path, clock: Clock, hooks: DiskHooks) -> Result<Writer, StoreError> {
        Writer::open_inner(path, clock, hooks, None)
    }

    /// 同 `open`，另外在開 WAL 之前把 `mark` 寫進檔頭的 `application_id`（測試環境的記號，見 `cmd_stage.rs`），
    /// 升級完把工作編號的起點設成 `first_job`（下一件開出來就是這號）。
    /// 只收還沒寫過任何東西的空檔：已經有資料表或版本號的檔回錯、不動它。記號要在開 WAL 之前寫，
    /// 之後才寫會先落在 `-wal`，主檔那 4 個位元組讀到 0，直到搬進主檔。
    pub fn create_marked(
        path: &Path,
        clock: Clock,
        mark: i32,
        first_job: i64,
    ) -> Result<Writer, StoreError> {
        Writer::open_inner(path, clock, DiskHooks::real(), Some((mark, first_job)))
    }

    fn open_inner(
        path: &Path,
        clock: Clock,
        hooks: DiskHooks,
        mark: Option<(i32, i64)>,
    ) -> Result<Writer, StoreError> {
        crate::cmd_stage::refuse_real_db(path).map_err(StoreError::Inbox)?;
        // 從這裡起任何一步失敗返回，丟掉 `lock` 都先放鎖再關檔。
        let lock = take_lock(path)?;

        let mut conn = Connection::open(path)?;
        // 先認是不是 foreman 的檔，再看結構版本：別支程式的檔結構版本很大時，該說「不是 foreman 的」，
        // 不是叫人去升級。這一步拿掉 `tests/store_open.rs` 的「別支程式的檔」那支會紅。
        if schema::foreign(&conn)? {
            return Err(schema::foreign_error(path));
        }
        schema::refuse_newer(&conn, schema::steps())?;
        if let Some((mark, _)) = mark {
            let used: i64 = conn.query_row(
                "SELECT (SELECT count(*) FROM sqlite_master) + (SELECT user_version FROM pragma_user_version())",
                [],
                |r| r.get(0),
            )?;
            if used != 0 {
                return Err(StoreError::Db(format!(
                    "{} 不是新建的空檔，不寫記號",
                    path.display()
                )));
            }
            conn.pragma_update(None, "application_id", mark)?;
        }
        // WAL：寫的時候別人照樣讀得到。不支援的檔案系統上 SQLite 會悄悄留在別的模式，所以讀回來確認。
        conn.pragma_update(None, "journal_mode", "WAL")?;
        let mode: String = conn.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::Db(format!(
                "資料檔開不了 WAL 模式（現在是 {mode}），寫的時候別人會讀不到，不開"
            )));
        }
        // 認出是 foreman 的檔、`-wal` 也有了才收緊；別支程式的檔走不到這裡（tests/store_private.rs 守）。
        super::private::files(path);
        // NORMAL：commit 不等磁碟，由 `Disk` 決定什麼時候等（人按的回覆前、巡查每輪列完清單後）。
        // 改回 FULL 不會錯，只會慢；改成 OFF 連搬寫入日誌都不等，停電可能把檔弄壞。
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // 搬日誌交給 `Mover`；這條連線自己的門檻只當保險。
        conn.pragma_update(None, "wal_autocheckpoint", SELF_MOVE_AT_PAGES)?;
        schema::migrate(&mut conn, schema::steps())?;
        if let Some((_, first_job)) = mark {
            conn.execute(
                "INSERT INTO sqlite_sequence (name, seq) VALUES ('jobs', ?1)",
                [first_job - 1],
            )?;
        }

        // WAL 模式下連線開著時 `-wal` 檔一直在（搬完從頭重寫、不刪），所以把手開一次一直拿著。
        let wal_path = beside(path, "-wal");
        let wal = File::open(&wal_path)
            .map_err(|e| StoreError::Io(format!("開不了寫入日誌 {}：{e}", wal_path.display())))?;
        let failed: MoverError = Arc::default();
        let mover = Mover::start(path, hooks.checkpoint, Arc::clone(&failed))?;
        let stopped: StopReason = Arc::default();
        let disk = Disk {
            wal,
            sync: hooks.sync,
            dirty: true,
            broken: None,
            mover: failed,
            stopped: Arc::clone(&stopped),
        };

        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("foreman-store-writer".to_string())
            .spawn(move || serve(conn, lock, clock, rx, disk, mover))
            .map_err(|e| StoreError::Io(format!("起不了寫入的執行緒：{e}")))?;
        Ok(Writer {
            tx,
            thread: Some(thread),
            spent: Arc::default(),
            stopped,
        })
    }

    pub fn handle(&self) -> Handle {
        Handle {
            tx: self.tx.clone(),
            spent: Arc::clone(&self.spent),
            stopped: Arc::clone(&self.stopped),
            spoken: None,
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
    /// 替使用者按這一下用的複本：用它送的按鈕記成 `Actor::Spoken`。用完就丟，別的寫入照舊用原本那支。
    pub fn for_spoken(&self, id: i64) -> Handle {
        Handle {
            spoken: Some(id),
            ..self.clone()
        }
    }

    /// 按鈕送出時記成誰：替使用者按的那份複本是 `Spoken`，其他是網頁。
    pub fn actor(&self, seen: i64) -> Actor {
        match self.spoken {
            Some(id) => Actor::Spoken { seen, id },
            None => Actor::Web { seen },
        }
    }

    /// 記下核對過的那一下，回那一列的編號；按下去那筆寫入才用掉它（`spoken::take`）。不發通知：工作沒有變。
    pub fn spoken(&self, w: SpokenWrite) -> Result<i64, StoreError> {
        self.ask(|reply| Request::Spoken(w, reply))
    }

    /// 開一件工作。`Opening::Undecided` 停在「等開始」、去處還沒決定；`Opening::StartNow` 去處本週、
    /// 算按過開始，同一筆寫入裡就開始走。回新工作的編號。
    pub fn open_job(&self, new: NewJob) -> Result<JobId, StoreError> {
        self.open_job_under(new, None)
    }

    /// 同 `open_job`；`under` 有值時開在那件統籌工作底下，那件同一筆多一筆歷史、版本加一。
    /// 那件不能加、或新的這件會等到那件（兩邊互相等）回 `BadUnder`，什麼都沒寫。兩件都發通知。
    pub fn open_job_under(&self, new: NewJob, under: Option<JobId>) -> Result<JobId, StoreError> {
        self.ask(|reply| Request::OpenJob(Box::new(new), under, reply))
    }

    /// 開一批子工作（大工作走到開子工作那一格時，巡查送）。見 `open_children` 的說明；
    /// 開好了每件發一則「資料變了」（版本 1），大工作沒變、不發。
    pub fn open_children(&self, req: OpenChildren) -> Result<Opened, StoreError> {
        self.ask(|reply| Request::OpenChildren(Box::new(req), reply))
    }

    /// 這件工作發生了一件事：照凍結的表算、連走到要等外面、一次寫進去。人按的帶他看到的版本號，
    /// 對不上回 `Stale`；照表不收回 `Refused`。被拒絕時什麼都沒寫、不發通知。
    pub fn apply(&self, act: Act) -> Result<Applied, StoreError> {
        self.ask(|reply| Request::Apply(Box::new(act), reply))
    }

    /// 改去處或按〔開始〕。人按的帶他看到的版本號，對不上回 `Stale`；現在不能這樣動回 `Refused`。
    /// 被拒絕時什麼都沒寫、不發通知。
    pub fn move_job(&self, act: MoveAct) -> Result<Applied, StoreError> {
        self.ask(|reply| Request::Move(Box::new(act), reply))
    }

    /// 改標題、主線或類型。人按的帶他看到的版本號，對不上回 `Stale`；改成跟現在一樣回 `Refused(NotNow)`；
    /// 狀態讀不回來回 `BadState`。被拒絕時什麼都沒寫、不發通知。
    pub fn edit_job(&self, act: EditAct) -> Result<Applied, StoreError> {
        self.ask(|reply| Request::Edit(Box::new(act), reply))
    }

    /// 標上、拿掉「這件的計畫要使用者本人看」。人按的帶他看到的版本號，對不上回 `Stale`；不收的，指令回 `LookRefused`、
    /// 網頁與程式回 `Refused(NotNow)`。被拒絕時什麼都沒寫、不發通知。
    pub fn look(&self, act: LookAct) -> Result<Applied, StoreError> {
        self.ask(|reply| Request::Look(Box::new(act), reply))
    }

    /// 換掉目標、說明。帶他看到的版本號，對不上回 `Stale`；不收回 `BriefRefused`。被拒絕時什麼都沒寫、不發通知。
    pub fn edit_brief(&self, act: BriefAct) -> Result<Applied, StoreError> {
        self.ask(|reply| Request::Brief(Box::new(act), reply))
    }

    /// 改截止日（`store/due.rs`）。帶他看到的版本號，對不上回 `Stale`；結束了回 `Refused(Finished)`；日期不收回 `DueRefused`。
    /// 不加版本號；成功發那件的通知（版本號照舊），網頁照樣重拿整包。被拒絕時什麼都沒寫、不發通知。
    pub fn set_due(&self, act: DueAct) -> Result<DueSet, StoreError> {
        self.ask(|reply| Request::Due(Box::new(act), reply))
    }

    /// 勾或取消勾一格授權；停在那格授權管的關卡、照勾過得了的，同一筆過關。不收回 `Refused`，比對值對不上回 `Stale`；
    /// 被拒絕時什麼都沒寫、不發通知。
    pub fn grant(&self, act: GrantAct) -> Result<Applied, StoreError> {
        self.ask(|reply| Request::Grant(Box::new(act), reply))
    }

    /// 收掉一件剩下的事；最後一件收掉時，停在收尾的那件工作跟著結束。收過的回 `LeftoverSettled`。
    /// 成功一定發那件工作的通知（剩幾件變了；工作沒結束時版本號不變）。
    pub fn settle(&self, act: SettleAct) -> Result<Settled, StoreError> {
        self.ask(|reply| Request::Settle(Box::new(act), reply))
    }

    /// 每日整理的一則開成一件放在「以後」的討論；開過的回那件、不再開。「討論」的步驟表還沒發布回 `None`。
    /// 新開的發那件的通知。
    pub fn open_digest(&self, act: OpenDigest) -> Result<Option<DigestOpened>, StoreError> {
        self.ask(|reply| Request::OpenDigest(Box::new(act), reply))
    }

    /// 新面板開一件工作；剛開過一樣的回那件、不再開。不收回 `LaneRefused`。新開的發那件與它上面那件的通知。
    pub fn open_lane_job(&self, act: LaneNew) -> Result<LaneOpened, StoreError> {
        self.open_lane_job_from(act, None)
    }

    /// 同上，從記下的事的 `note` 那條開：開好同一筆把那條記成開成這件；那條已經不在清單上回 `LaneRefused`、不開。
    /// 有 `note` 的另發整頁的通知（清單少一條）。
    pub fn open_lane_job_from(
        &self,
        act: LaneNew,
        note: Option<i64>,
    ) -> Result<LaneOpened, StoreError> {
        self.ask(|reply| Request::LaneNew(Box::new(act), note, reply))
    }

    /// 把一件升級成子專案。修改次數對不上回 `Stale`，不收回 `LaneRefused`，都什麼都沒寫。成功發兩件的通知。
    pub fn wrap_lane(&self, act: LaneWrap) -> Result<LaneWrapped, StoreError> {
        self.ask(|reply| Request::LaneWrap(Box::new(act), reply))
    }

    /// 從小事清單拿掉一件；拿不掉回 `ChoreRefused`。成功發整頁的通知：碰到它的工作，剩事那一行會變。
    pub fn drop_chore(&self, act: ChoreDrop) -> Result<ChoreDropped, StoreError> {
        self.ask(|reply| Request::DropChore(act, reply))
    }

    /// 把處理過的一件剩下的事拿回來；原本那件已經結束時另開一件小修。成功發兩件的通知（另開的那件有才發）。
    pub fn take_back(&self, act: TakeBackAct) -> Result<TookBack, StoreError> {
        self.ask(|reply| Request::TakeBack(Box::new(act), reply))
    }

    /// 把一件剩下的事拿出來自成一塊，或記下一塊談到哪。
    pub fn block(&self, w: BlockWrite) -> Result<BlockDone, StoreError> {
        self.ask(|reply| Request::Block(w, reply))
    }

    /// 存一件工作在編輯器裡談到哪，回第幾份。不發通知：工作沒有變，畫面也不列它。
    pub fn job_talk(&self, w: TalkWrite) -> Result<i64, StoreError> {
        self.ask(|reply| Request::JobTalk(w, reply))
    }

    /// 記下第幾版結論給使用者看過了；不收回 `ConclusionRefused`。成功發那件的通知（版本號沒變）：網頁這時才多出〔收掉〕。
    pub fn conclusion_seen(&self, w: SeenWrite) -> Result<(), StoreError> {
        self.ask(|reply| Request::ConclusionSeen(w, reply))
            .map(|_| ())
    }

    /// 把使用者說過的話分類；有一行不收就整份不存。不發通知的理由同 `job_talk`。
    pub fn sort_said(&self, w: SortWrite) -> Result<SortDone, StoreError> {
        self.ask(|reply| Request::SortSaid(Box::new(w), reply))
    }

    /// 交代談定的事去了哪裡；有一行不收就整份不存。不發通知：網頁還沒有地方列它。
    pub fn settle_to(&self, w: SettledWrite) -> Result<SettledDone, StoreError> {
        self.ask(|reply| Request::SettledTo(Box::new(w), reply))
    }

    /// 把舊看板的定案表抄進來；重跑幾次都一樣。有一處不收就整份不存。不發通知：網頁還沒有地方列它。
    pub fn pull_settled(&self, boards: Vec<BoardTable>) -> Result<PullDone, StoreError> {
        self.ask(|reply| Request::PullSettled(boards, reply))
    }

    /// 巡查接手一件剩事（收進小事清單或開成小修），或把清單湊成一批。動到哪幾件就發哪幾件的通知。
    pub fn leftover(&self, w: LeftoverWrite) -> Result<LeftoverDone, StoreError> {
        self.ask(|reply| Request::Leftover(Box::new(w), reply))
    }

    /// 對「避免再犯」做一件事。不收回 `PreventRefused`、`PreventStale`、`NoSuchPrevent`，都什麼都沒寫。
    /// 成功發整頁的通知，另開了工作的多發那件的。
    pub fn prevent(&self, act: PreventAct) -> Result<PreventDone, StoreError> {
        self.ask(|reply| Request::Prevent(Box::new(act), reply))
    }

    /// 巡查替一件結束了還沒答到的開補答工作；已經有一件在跑、那件不欠了回 `None`。
    pub fn open_ask(&self, job: JobId, table: Snapshot) -> Result<Option<JobId>, StoreError> {
        self.ask(|reply| Request::OpenAsk(Box::new((job, table)), reply))
    }

    /// 把工作換到同一張表的另一版。修改次數對不上回 `Stale`；沒這一版回 `NoSuchVersion`；
    /// 換法做不到回 `SwitchRefused`。被拒絕時什麼都沒寫、不發通知。
    pub fn switch_table(&self, act: SwitchAct) -> Result<Applied, StoreError> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.tx
            .send(Request::Switch(Box::new(act), reply))
            .map_err(|_| StoreError::Closed)?;
        answer.recv().map_err(|_| StoreError::Closed)?
    }

    /// 換回最後那次換版；換過去之後動過回 `SwitchMoved`，沒有可換回的回 `NoSwitch`。
    pub fn switch_back(&self, act: SwitchBack) -> Result<Applied, StoreError> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.tx
            .send(Request::SwitchBack(Box::new(act), reply))
            .map_err(|_| StoreError::Closed)?;
        answer.recv().map_err(|_| StoreError::Closed)?
    }

    /// 收到統籌工作底下、從底下拿出來，或改還沒開始的要等誰。修改次數對不上回 `Stale`，不收回 `RearrangeRefused`
    /// （要多等的那件不存在回 `NoSuchJob`），都什麼都沒寫、不發通知。
    /// 在統籌工作底下的，統籌工作同一筆多一筆歷史、版本加一；兩件都發通知。
    pub fn rearrange(&self, act: RearrangeAct) -> Result<Applied, StoreError> {
        self.ask(|reply| Request::Rearrange(Box::new(act), reply))
    }

    /// 重新開啟已結束的一件：從沒開始過就放棄的接回原本那件，其他的另開一件。回接下來要顯示的那件。
    /// 版本號對不上回 `Stale`、還沒結束回 `Refused(NotNow)`、開不回來回 `Reopening::Refused`，都什麼都沒寫、不發通知。
    pub fn reopen(&self, act: ReopenAct) -> Result<Reopening, StoreError> {
        self.ask(|reply| Request::Reopen(act, reply))
    }

    /// 合併後（或收尾、做完後）改選一題：另開一件照新選的重做，馬上開始；原本那件不動。回新那件（另開過、選一樣的回那件）。
    /// 畫面看到的答案對不上回 `Stale`、題不對或還沒合併回 `Refused(NotNow)`、不能另開回 `Reopening::Refused`，都什麼都沒寫、不發通知。
    pub fn repick_later(&self, act: RepickLaterAct) -> Result<Reopening, StoreError> {
        self.ask(|reply| Request::RepickLater(act, reply))
    }

    /// 改版工作停在「先看 AI 怎麼判」時，替一件拿不準的舊工作選做法；核准時才照它換。改版工作的修改次數
    /// 對不上回 `Stale`；不能選回 `UpgradeRefused`。選了不加修改次數；成功發改版工作那件的通知。
    pub fn pick_upgrade(&self, act: PickAct) -> Result<Applied, StoreError> {
        self.ask(|reply| Request::PickUpgrade(Box::new(act), reply))
    }

    /// 改版工作停在「先看 AI 怎麼判」時，把一件 AI 判要換的舊工作留在舊版；核准時不換它。改版工作的修改次數
    /// 對不上回 `Stale`；不能留回 `UpgradeRefused`。留了不加修改次數；成功發改版工作那件的通知。
    pub fn keep_upgrade(&self, act: KeepAct) -> Result<Applied, StoreError> {
        self.ask(|reply| Request::KeepUpgrade(Box::new(act), reply))
    }

    /// 記下的事記一句、劃掉、拿回來。不收回 `NoteDone::Refused`、什麼都沒寫；成功發整頁的通知（`Changed::Page`）。
    pub fn note(&self, w: NoteWrite) -> Result<NoteDone, StoreError> {
        self.ask(|reply| Request::Note(Box::new(w), reply))
    }

    /// 系統通知標看過。沒有這則、有所屬工作、已經看過回 `ReportRefused`。成功發整頁的通知（`Changed::Page`）。
    pub fn notice_seen(&self, report: i64) -> Result<(), StoreError> {
        self.ask(|reply| Request::NoticeSeen(report, reply))
    }

    /// 新面板〔收尾〕裡一件做完的結果按了〔看完了〕：之後不再列。看過的再送一次照樣回 Ok（時間留第一次的）；
    /// 沒有這件回 `NoSuchJob`，不在結果範圍（還沒交接、換版前就做完、結論還沒收掉）回 `Refused(NotNow)`。
    /// 成功發整頁的通知（`Changed::Page`）：工作本身沒變，版本號不加。
    pub fn result_seen(&self, job: JobId, by: By) -> Result<(), StoreError> {
        self.ask(|reply| Request::ResultSeen(job, by, reply))
    }

    /// 把改版工作換過的那件換回去，AI 在跑就叫停。那件的修改次數對不上回 `Stale`；不能換回回 `UpgradeRefused`。
    /// 成功發那件的通知。
    pub fn undo_upgrade(&self, act: UndoAct) -> Result<Applied, StoreError> {
        self.ask(|reply| Request::UndoUpgrade(Box::new(act), reply))
    }

    /// 改版工作的一格程式動作做完：記那一格要記的、送結果給改版工作，同一筆寫入（見 `apply.rs` 的 `upgrade`）。
    /// 成功發改版工作與每件被換的工作的通知。
    pub fn upgrade(&self, w: UpgradeWrite) -> Result<UpgradeDone, StoreError> {
        self.ask(|reply| Request::Upgrade(Box::new(w), reply))
    }

    /// 標一筆要做的事做完了。只改 `effects`：工作的版本號不加、不發通知；已經標過的再標一次照樣回 Ok、
    /// 時間留第一次的。沒有這筆回 `NoSuchEffect`。
    pub fn mark_done(&self, effect: EffectId) -> Result<(), StoreError> {
        self.ask(|reply| Request::MarkDone(effect, reply))
    }

    /// 記帳：借出、續期、標成不在、記帳號。回 `true` 是改到那一列；`false` 是這次執行已經結束或沒有這一列
    /// （呼叫的一方靠它判斷「已經結束，不要起工人」，所以不當成錯）。不加版本號；「在不在」翻面、重試那欄變了才發通知。
    pub fn ledger(&self, act: LedgerAct) -> Result<bool, StoreError> {
        self.ask(|reply| Request::Ledger(Box::new(act), reply))
    }

    /// 好幾筆記帳包成一次寫入（一個交易），每筆照 `ledger` 的規則寫，回每筆有沒有改到。
    /// 任一筆出錯整批退回、回那個錯。空的不送、回空的。
    pub fn ledger_many(&self, acts: Vec<LedgerAct>) -> Result<Vec<bool>, StoreError> {
        if acts.is_empty() {
            return Ok(Vec::new());
        }
        self.ask(|reply| Request::LedgerMany(acts, reply))
    }

    /// 打開網頁按鈕（已經開著不動）。「上次全部看過」那欄原樣留著。
    pub fn web_open(&self) -> Result<(), StoreError> {
        self.ask(Request::WebOpen)
    }

    /// 關掉網頁按鈕，配過的瀏覽器全部作廢；回作廢了幾個。
    pub fn web_off(&self) -> Result<usize, StoreError> {
        self.ask(Request::WebOff)
    }

    /// 存一把鑰匙的指紋（`sha` 是 64 個十六進位字）。按鈕關著時不存、回 `false`：關掉之後不能再多出一把有效的鑰匙。
    pub fn add_key(&self, sha: String) -> Result<bool, StoreError> {
        self.ask(|reply| Request::AddKey(sha, reply))
    }

    /// 帳號用量、停用、放開（規則見 `AccountWrite`）；回動到哪幾個帳號。
    pub fn account(&self, w: AccountWrite) -> Result<Vec<String>, StoreError> {
        self.ask(|reply| Request::Account(Box::new(w), reply))
    }

    /// 頁頂提醒開、收（規則見 `AlertWrite`）；回有沒有變。
    pub fn alert(&self, w: AlertWrite) -> Result<bool, StoreError> {
        self.ask(|reply| Request::Alert(Box::new(w), reply))
    }

    /// 使用者自己的記帳（晚點提醒、看過、按鈕次數）：不動版本號，回那件現在的版本號。
    pub fn mark(&self, act: MarkAct) -> Result<Marked, StoreError> {
        self.ask(|reply| Request::Mark(Box::new(act), reply))
    }

    /// 放棄的工作收尾做到哪（巡查的工人層寫）。
    pub fn tidy(&self, w: TidyWrite) -> Result<(), StoreError> {
        self.ask(|reply| Request::Tidy(Box::new(w), reply))
            .map(|_| ())
    }

    /// 查停下原因那一列查到哪（巡查的工人層寫）。只改還沒查完的，回有沒有改到。
    pub fn checkup(&self, w: CheckupWrite) -> Result<bool, StoreError> {
        self.ask(|reply| Request::Checkup(Box::new(w), reply))
    }

    /// 看 AI 有沒有卡住那一列：排進去或改看到哪（巡查的工人層寫）。回有沒有真的多一列或換狀態。
    pub fn stall(&self, w: StallWrite) -> Result<bool, StoreError> {
        self.ask(|reply| Request::Stall(Box::new(w), reply))
    }

    /// 查完的那一列照答案動手（巡查的工人層叫）：判、要重跑就送、記做了什麼，同一筆。
    pub fn checkup_act(&self, job: JobId, run: u64) -> Result<Option<Acted>, StoreError> {
        self.ask(|reply| Request::CheckupAct(job, run, reply))
    }

    /// 看完卡住沒的那一列照答案動手（巡查的工人層叫）：判、要重做或停下就送、記做了什麼，同一筆。
    pub fn stall_act(&self, key: StallKey, doer_alive: bool) -> Result<StallActed, StoreError> {
        self.ask(|reply| Request::StallAct(key, doer_alive, reply))
    }

    /// 拿到編輯器改、交還、開始還原、不改了（`store/loan.rs`）。不收回 `LoanDone::Refused`（帶 `LoanRefusal`），什麼都沒寫。
    pub fn loan(&self, w: LoanWrite) -> Result<LoanDone, StoreError> {
        self.ask(|reply| Request::Loan(Box::new(w), reply))
    }

    /// 等 10 秒的選擇：按下、復原、到時送出、清提醒。
    pub fn held(&self, w: HeldWrite) -> Result<HeldDone, StoreError> {
        self.ask(|reply| Request::Held(Box::new(w), reply))
    }

    /// AI 問的題：答一題、〔再討論〕、到期照預設或拿回晚點提醒的卡。
    pub fn question(&self, w: QuestionWrite) -> Result<QuestionDone, StoreError> {
        self.ask(|reply| Request::Question(Box::new(w), reply))
    }

    /// 放著等什麼、不再等、條件到了。不收回 `WaitRefused`（帶原因）、`Refused`、`Stale`，都沒寫。
    pub fn wait(&self, w: WaitWrite) -> Result<WaitDone, StoreError> {
        self.ask(|reply| Request::Wait(Box::new(w), reply))
    }

    /// 自己開始的兩個開關、7 天用量的讀數；回有沒有變。
    pub fn pace(&self, w: PaceWrite) -> Result<bool, StoreError> {
        self.ask(|reply| Request::Pace(Box::new(w), reply))
    }

    /// 面板的〔工具自己合〕開或關：打開時停在合併那關的逐件重判、關掉時收回還沒合的（`grant.rs` 的 `own_switch`）。只給網頁按鈕叫。
    pub fn own_switch(&self, on: bool) -> Result<Vec<(JobId, i64)>, StoreError> {
        self.ask(|reply| Request::OwnSwitch(on, reply))
    }

    /// 到現在為止（所有複本合計）等寫入回覆的次數與累計時間。
    pub fn spent(&self) -> (u64, Duration) {
        (
            self.spent.count.load(Ordering::Relaxed),
            Duration::from_nanos(self.spent.nanos.load(Ordering::Relaxed)),
        )
    }

    /// 送一個要求、等回覆，順便記次數與時間。寫入的執行緒已經結束回 `Closed`。
    fn ask<T>(
        &self,
        make: impl FnOnce(SyncSender<Result<T, StoreError>>) -> Request,
    ) -> Result<T, StoreError> {
        let began = Instant::now();
        let (reply, answer) = mpsc::sync_channel(1);
        let result = self
            .tx
            .send(make(reply))
            .map_err(|_| StoreError::Closed)
            .and_then(|()| answer.recv().map_err(|_| StoreError::Closed))
            .and_then(|r| r);
        let took = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.spent.count.fetch_add(1, Ordering::Relaxed);
        self.spent.nanos.fetch_add(took, Ordering::Relaxed);
        result
    }

    /// 發布一份步驟表（規則見 `publish_table`）。不動既有的工作；成為現行版時可能開一件改版工作
    /// （規則見 `open_upgrade`），開了發那件的通知。
    pub fn publish_table(&self, p: Publish, by: By) -> Result<Published, StoreError> {
        self.ask(|reply| Request::Publish(Box::new((p, by)), reply))
    }

    /// 取消一張表的試用版；沒有試用版回 `Table { why: NoTrial }`。不動任何工作，不發通知。
    pub fn drop_trial(&self, d: DropTrial, by: By) -> Result<Dropped, StoreError> {
        self.ask(|reply| Request::DropTrial(Box::new((d, by)), reply))
    }

    /// 登記專案：同名的整列換掉。不動任何工作，不發通知。
    /// 當成不是使用者本人下的：一定要本人按合併的檔只能加、不能少。
    pub fn set_project(&self, p: Project, by: By) -> Result<(), StoreError> {
        self.set_project_as(p, by, false)
    }

    /// 同上；`person` 是使用者本人在自己的終端機下的，那份清單才改得短。
    pub fn set_project_as(&self, p: Project, by: By, person: bool) -> Result<(), StoreError> {
        self.ask(|reply| Request::SetProject(Box::new((p, by, person)), reply))
    }

    /// 登記一條主線：沒有就建，有就加上專案與舊名字；同一筆補上主線空白、寫舊名字的工作。
    pub fn set_mainline(&self, act: MainlineSet) -> Result<MainlineDone, StoreError> {
        self.ask(|reply| Request::SetMainline(Box::new(act), reply))
    }

    /// 登記一個子專案：沒有就建，有就加上字、整個專案、「其他都算這個」。
    pub fn set_subproject(&self, act: SubprojectSet) -> Result<SubprojectDone, StoreError> {
        self.ask(|reply| Request::SetSubproject(Box::new(act), reply))
    }

    /// 專案自動開的小修改回要等你按〔開始〕；沒登記過的專案回 `false`、什麼都不寫。
    /// 刻意沒有打開的那一支：打開是先同意，指令不能做（`tests/merge_on_web.rs`）；測試直接寫資料檔。
    pub fn auto_start_off(&self, project: &str) -> Result<bool, StoreError> {
        self.ask(|reply| Request::AutoStartOff(project.to_string(), reply))
    }

    /// 這個專案之後新工作的產出放在 `dir`（絕對路徑，不含 `lines/`）；`None` 清掉、改回 `--outputs` 那個上層。
    /// 回原本設的。資料夾寫不寫得進去由下指令的一方先試（`cmd_outputs.rs`），這裡只記。
    pub fn project_outputs(
        &self,
        project: &str,
        dir: Option<&str>,
    ) -> Result<Option<String>, StoreError> {
        let what = (project.to_string(), dir.map(str::to_string));
        self.ask(|reply| Request::ProjectOutputs(Box::new(what), reply))
    }

    /// 這件工作記的產出資料夾還是 `m.from`、而且沒有還沒結束的執行，才改成 `m.to`、`was` 記 `m.was`；回改了沒。
    /// 資料夾本身由下指令的一方先對調好（`cmd_outputs_move/`），這裡只記。
    pub fn move_outputs(&self, m: super::OutputsMove) -> Result<super::OutputsMoved, StoreError> {
        self.ask(|reply| Request::OutputsMove(Box::new(m), reply))
    }

    /// 等到這一刻之前寫的都真的進磁碟；上次等過之後沒寫過就不等。出錯回 `Io`，寫入的執行緒跟著停下。
    pub fn flush(&self) -> Result<(), StoreError> {
        self.ask(Request::Flush)
    }

    /// 同 `flush`，不等回覆：寫入的執行緒有空就等一次磁碟。出錯時寫入那支照樣停下，原因見 `stopped_because`。
    pub fn flush_soon(&self) {
        let _ = self.tx.send(Request::FlushSoon);
    }

    /// 寫入那支因為等磁碟或搬日誌出錯而停下的原因；還在跑、或是正常關掉的回 `None`。
    pub fn stopped_because(&self) -> Option<String> {
        self.stopped.lock().ok().and_then(|g| g.clone())
    }

    /// 從現在起替工作編號（`C1004`）：先補還沒有的，之後每次寫成功接著補。`board` 是舊看板的資料夾，
    /// 沒給就只看自己發過的、不碰任何資料夾。編不到不算錯，編號先空著（見 `codes.rs`）。
    pub fn number_jobs(&self, board: Option<PathBuf>) -> Result<(), StoreError> {
        self.ask(|reply| Request::NumberJobs(board, reply))
    }

    /// 發號用的舊看板資料夾；沒打開發號是 `None`。替使用者按時拿它查別件結束了沒（`inbox/spoken.rs`）。
    pub fn board(&self) -> Result<Option<PathBuf>, StoreError> {
        self.ask(Request::Board)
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

/// 拿著的資料檔鎖（`aside.rs` 那兩種鎖也用它）：丟掉時先明講放鎖再關檔。只關自己這邊的話，同一支程式別條執行緒剛複製出、還沒換成別的程式的
/// 子程序手上也有這個檔，鎖會留到它換掉才放，緊接著來開的會被說「有人在寫」。放鎖是對同一次開檔整個放
/// （同 `claude_versions::Held`）。放鎖失敗不理：接著關檔，最晚等那個子程序換掉就放。
/// 拿掉 `unlock` 那行，`tests/store_lock.rs` 的 `closing_releases_the_lock_even_while_a_forked_child_holds_a_copy` 會紅。
pub(crate) struct DbLock(pub(crate) File);

impl Drop for DbLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// 寫入的執行緒。`lock` 拿在這裡，連線關掉之後才放。人按的寫成功後等磁碟才回覆（`Out::answer`）；
/// 等磁碟出錯或搬日誌那條報錯就跳出迴圈，之後的要求都回 `Closed`。
#[expect(
    clippy::too_many_lines,
    reason = "寫入的執行緒收到的每一種要求各接到做它的那一支，鎖與連線要拿到最後"
)]
fn serve(
    mut conn: Connection,
    lock: DbLock,
    clock: Clock,
    rx: Receiver<Request>,
    mut disk: Disk,
    mover: Mover,
) {
    let mut subscribers: Vec<Sender<Changed>> = Vec::new();
    let mut codes: Option<Numbering> = None;
    while let Ok(request) = rx.recv() {
        let person = request.by_person();
        disk.dirty |= request.writes();
        let mut out = Out {
            disk: &mut disk,
            subscribers: &mut subscribers,
            codes: &mut codes,
            person,
        };
        let job_of = |job| move |a: &Applied| vec![job_changed(job, a.version)];
        match request {
            Request::OpenJob(new, under, reply) => {
                let (result, lead) = match insert_job(&mut conn, clock(), &new, under) {
                    Ok((job, lead)) => (Ok(job), lead),
                    Err(e) => (Err(e), None),
                };
                out.answer(&mut conn, reply, result, |job| {
                    let lead = under
                        .zip(lead)
                        .map(|(id, version)| job_changed(id, version));
                    std::iter::once(job_changed(*job, 1)).chain(lead).collect()
                });
            }
            Request::OpenChildren(req, reply) => {
                let result = open_children(&mut conn, clock(), &req);
                out.answer(&mut conn, reply, result, |opened| match opened {
                    Opened::Opened(ids) => ids.iter().map(|id| job_changed(*id, 1)).collect(),
                    _ => Vec::new(),
                });
            }
            Request::Apply(act, reply) => {
                let (result, kin) =
                    with_kin(&mut conn, act.job, |c| apply::apply(c, clock(), &act));
                out.answer(&mut conn, reply, result, told_kin(act.job, kin));
            }
            Request::Move(act, reply) => {
                let (result, kin) =
                    with_kin(&mut conn, act.job, |c| apply::move_job(c, clock(), &act));
                out.answer(&mut conn, reply, result, told_kin(act.job, kin));
            }
            Request::Edit(act, reply) => {
                let result = apply::edit_job(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, job_of(act.job));
            }
            Request::Brief(act, reply) => {
                let result = apply::brief::write_brief(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, job_of(act.job));
            }
            Request::Due(act, reply) => {
                let result = apply::due::set_due(&mut conn, clock(), &act);
                let job = act.job;
                out.answer(&mut conn, reply, result, |d| {
                    vec![job_changed(job, d.version)]
                });
            }
            Request::Look(act, reply) => {
                let (result, kin) = with_kin(&mut conn, act.job, |c| {
                    apply::look::write_look(c, clock(), &act)
                });
                out.answer(&mut conn, reply, result, told_kin(act.job, kin));
            }
            Request::Grant(act, reply) => {
                let (result, kin) = with_kin(&mut conn, act.job, |c| {
                    apply::grant::write_grant(c, clock(), &act)
                });
                out.answer(&mut conn, reply, result, told_kin(act.job, kin));
            }
            Request::Settle(act, reply) => {
                let result = apply::leftovers::settle(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, |s| {
                    vec![job_changed(s.job, s.version)]
                });
            }
            Request::OpenDigest(act, reply) => {
                let result = apply::digest::open(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, |d| {
                    // 加進同一天那件的也換了標題、說明、版本號，也要發：沒發的話別的分頁還是舊版，按了先回畫面過期。
                    (d.iter().filter(|d| d.new || d.joined))
                        .map(|d| job_changed(d.job, d.version))
                        .collect()
                });
            }
            Request::LaneNew(act, note, reply) => {
                let result = apply::lane::open_new(&mut conn, clock(), &act, note);
                out.answer(&mut conn, reply, result, |o| {
                    let own = o.new.then(|| job_changed(o.job, o.version));
                    let lead = o.lead.map(|(id, version)| job_changed(id, version));
                    let page = note.map(|_| Changed::Page);
                    own.into_iter().chain(lead).chain(page).collect()
                });
            }
            Request::LaneWrap(act, reply) => {
                let result = apply::lane::wrap(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, |l| {
                    vec![
                        job_changed(l.lane, 1),
                        job_changed(l.lane, l.lane_version),
                        job_changed(act.job, l.version),
                    ]
                });
            }
            Request::DropChore(act, reply) => {
                let result = apply::chores::remove(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, |_| vec![Changed::Page]);
            }
            Request::TakeBack(act, reply) => {
                let result = apply::leftovers::take_back(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, |t| {
                    let opened = t.opened.map(|id| job_changed(id, 1));
                    std::iter::once(job_changed(t.job, t.version))
                        .chain(opened)
                        .collect()
                });
            }
            Request::Block(w, reply) => {
                let result = apply::leftovers::block(&mut conn, clock(), &w);
                out.answer(&mut conn, reply, result, |b| {
                    vec![job_changed(b.job, b.version)]
                });
            }
            Request::JobTalk(w, reply) => {
                let result = talks::write_talk(&mut conn, clock(), &w);
                out.answer(&mut conn, reply, result, |_| Vec::new());
            }
            Request::ConclusionSeen(w, reply) => {
                let result = apply::conclusion::write_seen(&mut conn, clock(), &w);
                out.answer(&mut conn, reply, result, |v| vec![job_changed(w.job, *v)]);
            }
            Request::Spoken(w, reply) => {
                let result = super::spoken::write_spoken(&conn, clock(), &w);
                out.answer(&mut conn, reply, result, |_| Vec::new());
            }
            // 結束了發那件的通知；沒結束但停在收尾的叫畫面整頁重抓（卡上還差幾件、從沒交代變成還在談都要換）；其他不發。
            Request::SortSaid(w, reply) => {
                let result = sorted::write_sorted(&mut conn, clock(), &w);
                out.answer(&mut conn, reply, result, |d| {
                    settle_told(w.job, d.done, d.at_wrap_up)
                });
            }
            Request::SettledTo(w, reply) => {
                let result = apply::settled::write_settled(&mut conn, clock(), &w);
                out.answer(&mut conn, reply, result, |d| {
                    settle_told(w.job, d.done, d.at_wrap_up)
                });
            }
            Request::PullSettled(boards, reply) => {
                let result = apply::settled_pull::pull_settled(&mut conn, clock(), &boards);
                out.answer(&mut conn, reply, result, |_| Vec::new());
            }
            Request::Leftover(w, reply) => {
                let result = apply::leftovers::write(&mut conn, clock(), &w);
                out.answer(&mut conn, reply, result, |d| match d {
                    LeftoverDone::Opened { from, version, job } => {
                        vec![job_changed(*from, *version), job_changed(*job, 1)]
                    }
                    LeftoverDone::Held { from, version }
                    | LeftoverDone::Listed { from, version } => {
                        vec![job_changed(*from, *version)]
                    }
                    LeftoverDone::Batched { job } => vec![job_changed(*job, 1)],
                    LeftoverDone::Stuck | LeftoverDone::NotNow => Vec::new(),
                });
            }
            Request::Prevent(act, reply) => {
                let result = apply::prevent::write(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, |d| {
                    let opened = d.opened.map(|id| job_changed(id, 1));
                    std::iter::once(Changed::Page).chain(opened).collect()
                });
            }
            Request::OpenAsk(ask, reply) => {
                let (job, table) = *ask;
                let result = apply::prevent::open_ask(&mut conn, clock(), job, table);
                // 認不出主線記成補不到（`None`）也改了「沒補答到」那框：一律叫網頁重抓。
                out.answer(&mut conn, reply, result, |d| {
                    let opened = d.iter().map(|id| job_changed(*id, 1));
                    std::iter::once(Changed::Page).chain(opened).collect()
                });
            }
            Request::Switch(act, reply) => {
                let result = apply::switch_table(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, job_of(act.job));
            }
            Request::SwitchBack(act, reply) => {
                let result = apply::switch_back(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, job_of(act.job));
            }
            Request::Rearrange(act, reply) => {
                let done = apply::rearrange::rearrange(&mut conn, clock(), &act);
                let (result, lead) = match done {
                    Ok((applied, lead)) => (Ok(applied), lead),
                    Err(e) => (Err(e), None),
                };
                out.answer(&mut conn, reply, result, |a| {
                    let lead = lead.map(|(id, version)| job_changed(id, version));
                    let own = job_changed(act.job, a.version);
                    std::iter::once(own).chain(lead).collect()
                });
            }
            Request::Wait(w, reply) => {
                let (WaitWrite::Set { job, .. }
                | WaitWrite::Clear { job, .. }
                | WaitWrite::Arrive { job }) = *w;
                let (result, kin) =
                    with_kin(&mut conn, job, |c| apply::waits::write(c, clock(), &w));
                out.answer(&mut conn, reply, result, |done| match done {
                    WaitDone::Applied(a) => told_kin(job, kin)(a),
                    // 只記下條件到了：版本號沒變，叫網頁重拿。
                    WaitDone::Held { noted } => Vec::from_iter(noted.then_some(Changed::Page)),
                });
            }
            Request::Pace(w, reply) => {
                let result = apply::pace::write(&mut conn, clock(), &w);
                out.answer(&mut conn, reply, result, |changed| {
                    Vec::from_iter(changed.then_some(Changed::Page))
                });
            }
            Request::OwnSwitch(on, reply) => {
                let result = apply::grant::own_switch(&mut conn, clock(), on);
                out.answer(&mut conn, reply, result, |list| {
                    let mut all: Vec<_> = (list.iter())
                        .map(|(job, v)| job_changed(*job, *v))
                        .collect();
                    all.push(Changed::Page); // 沒改到工作也要重畫：開關的字變了
                    all
                });
            }
            Request::Reopen(act, reply) => {
                let result = apply::reopen::reopen(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, reopen_told);
            }
            Request::RepickLater(act, reply) => {
                let result = apply::repick_later::open_for_pick(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, reopen_told);
            }
            Request::PickUpgrade(act, reply) => {
                let result = apply::pick_upgrade(&mut conn, &act);
                out.answer(&mut conn, reply, result, job_of(act.upgrade));
            }
            Request::KeepUpgrade(act, reply) => {
                let result = apply::keep_upgrade(&mut conn, &act);
                out.answer(&mut conn, reply, result, job_of(act.upgrade));
            }
            // 記下的事不屬於哪件工作：發整頁的，畫面重抓整包；不收的沒寫，不發。
            Request::Note(w, reply) => {
                let result = notes::write(&mut conn, clock(), &w);
                out.answer(&mut conn, reply, result, |done| {
                    Vec::from_iter(matches!(done, NoteDone::Done(_)).then_some(Changed::Page))
                });
            }
            // 回報不屬於哪件工作：發整頁的，畫面重抓整包。
            Request::NoticeSeen(report, reply) => {
                let result = apply::notice_seen(&conn, clock(), report);
                out.answer(&mut conn, reply, result, |()| vec![Changed::Page]);
            }
            Request::ResultSeen(job, by, reply) => {
                let result = apply::result_seen(&conn, clock(), job, by);
                out.answer(&mut conn, reply, result, |()| vec![Changed::Page]);
            }
            Request::UndoUpgrade(act, reply) => {
                let result = apply::undo_upgrade(&mut conn, clock(), &act);
                out.answer(&mut conn, reply, result, job_of(act.job));
            }
            Request::Upgrade(w, reply) => {
                let result = apply::upgrade(&mut conn, clock(), &w);
                out.answer(&mut conn, reply, result, |done| {
                    let mut told = vec![job_changed(w.job(), done.applied.version)];
                    told.extend(&done.switched);
                    told
                });
            }
            // 只標要做的事做完了，畫面看不到，不發。
            Request::MarkDone(id, reply) => {
                let result = apply::mark_done(&conn, clock(), id);
                out.answer(&mut conn, reply, result, |()| Vec::new());
            }
            // 記帳：「在不在」翻面的那幾筆發那件（畫面上「AI 在做」那格會變），開了頁頂提醒的發整頁；續期每幾秒一次，不發。
            Request::Ledger(act, reply) => {
                // 單筆也包交易：記模型時模型與提醒要一起寫進去（`write_model`）。
                let result = ledger_many(&mut conn, clock(), std::slice::from_ref(&*act));
                let told = result
                    .as_ref()
                    .map_or_else(|_| Vec::new(), |all| told_of(all));
                let hit = result.map(|all| all.iter().any(|b| b.hit));
                out.answer(&mut conn, reply, hit, |_| told);
            }
            Request::LedgerMany(acts, reply) => {
                let result = ledger_many(&mut conn, clock(), &acts);
                let told = result
                    .as_ref()
                    .map_or_else(|_| Vec::new(), |all| told_of(all));
                let hits = result.map(|all| all.iter().map(|b| b.hit).collect());
                out.answer(&mut conn, reply, hits, |_| told);
            }
            // 發布本身不動工作；開了改版工作才發那件的通知。
            Request::Publish(p, reply) => {
                let (p, by) = *p;
                let result = publish_table(&mut conn, clock(), &p, by);
                out.answer(&mut conn, reply, result, |p| match p.upgrade {
                    UpgradeOpening::Opened { job, .. } => vec![job_changed(job, 1)],
                    _ => Vec::new(),
                });
            }
            Request::DropTrial(d, reply) => {
                let (d, by) = *d;
                let result = drop_trial(&mut conn, clock(), &d, by);
                out.answer(&mut conn, reply, result, |_| Vec::new());
            }
            Request::WebOpen(reply) => {
                let result = web_open(&conn, clock());
                out.answer(&mut conn, reply, result, |()| vec![Changed::Page]);
            }
            Request::WebOff(reply) => {
                let result = web_off(&mut conn, clock());
                out.answer(&mut conn, reply, result, |_| vec![Changed::Page]);
            }
            Request::AddKey(sha, reply) => {
                let result = add_key(&conn, clock(), &sha);
                out.answer(&mut conn, reply, result, |added| {
                    Vec::from_iter(added.then_some(Changed::Page))
                });
            }
            // 網頁左欄的額度與頁頂提醒會變：有動到帳號才發。
            Request::Account(w, reply) => {
                let result = account_write(&mut conn, clock(), &w);
                out.answer(&mut conn, reply, result, |hit| {
                    Vec::from_iter((!hit.is_empty()).then_some(Changed::Page))
                });
            }
            // 頁頂提醒會變：有變才發，同一則每輪重寫一次不吵網頁。
            Request::Alert(w, reply) => {
                let result = alert_write(&mut conn, clock(), &w);
                out.answer(&mut conn, reply, result, |changed| {
                    Vec::from_iter(changed.then_some(Changed::Page))
                });
            }
            Request::Mark(act, reply) => {
                let result = mark(&mut conn, &act);
                out.answer(&mut conn, reply, result, |v| marked(&act, *v));
            }
            Request::Held(w, reply) => {
                let result = apply::held(&mut conn, clock(), &w);
                out.answer(&mut conn, reply, result, |done| held_told(&w, done));
            }
            Request::Question(w, reply) => {
                let result = apply::question(&mut conn, clock(), &w);
                let job = match &*w {
                    QuestionWrite::Answer(a) => a.job,
                    QuestionWrite::Rediscuss { job, .. }
                    | QuestionWrite::Due { job, .. }
                    | QuestionWrite::Repick { job, .. } => *job,
                };
                out.answer(&mut conn, reply, result, |done| match done {
                    QuestionDone::Answered(a) => vec![job_changed(job, a.version)],
                    QuestionDone::Kept { version } => vec![job_changed(job, *version)],
                    QuestionDone::Nothing => Vec::new(),
                });
            }
            // 改了 PR 狀態的那筆照記帳發一則（版本號沒變），網頁的 PR 那行跟著換；連不上在重試的那串
            // （狀態或次數變了）發整頁的：頁頂那則「收尾還沒收完」是每次組整包現算的。
            Request::Tidy(w, reply) => {
                let result = tidy_write(&mut conn, &w);
                out.answer(&mut conn, reply, result, |(v, page)| {
                    let mut told = Vec::from_iter(v.map(|version| Changed::Job {
                        job: w.job,
                        version,
                    }));
                    told.extend(page.then_some(Changed::Page));
                    told
                });
            }
            // 改到就發整頁的（不碰版本號，所以不會把按過「有新動靜再說」的叫回來）：卡片那一列與頁頂提醒都是每次組整包現算的。
            // 拿掉 tests/checkup_flow.rs 數通知那支紅。
            Request::Loan(w, reply) => {
                let job = w.job();
                let (result, kin) =
                    with_kin(&mut conn, job, |c| apply::loan::write(c, clock(), &w));
                out.answer(&mut conn, reply, result, |done| match done {
                    LoanDone::Done {
                        applied: Some(a), ..
                    } => told_kin(job, kin)(a),
                    // 只改了拿走那一列：叫網頁重拿。
                    LoanDone::Done { applied: None, .. } => vec![Changed::Page],
                    LoanDone::Refused(_) => Vec::new(),
                });
            }
            Request::Checkup(w, reply) => {
                let result = checkup::write(&mut conn, &w);
                out.answer(&mut conn, reply, result, |changed| {
                    Vec::from_iter(changed.then_some(Changed::Page))
                });
            }
            // 同上：只在真的多一列或換狀態時發。同一段安靜每秒都會再響，拿掉 tests/stall_flow.rs `a_quiet_stretch_is_written_once` 紅。
            Request::Stall(w, reply) => {
                let result = stall::write(&mut conn, &w);
                out.answer(&mut conn, reply, result, |changed| {
                    Vec::from_iter(changed.then_some(Changed::Page))
                });
            }
            // 判了就發整頁的（那一列多記了做了什麼）；重跑了另發那件與跟著變的。
            Request::CheckupAct(job, run, reply) => {
                let (result, kin) =
                    with_kin(&mut conn, job, |c| checkup::act(c, clock(), job, run));
                out.answer(&mut conn, reply, result, |acted| {
                    let Some(a) = acted else {
                        return Vec::new();
                    };
                    let mut told = vec![Changed::Page];
                    if let Some(applied) = &a.applied {
                        told.push(job_changed(job, applied.version));
                        told.extend(kin);
                    }
                    told
                });
            }
            // 判了就發整頁的（那一列多記了做了什麼）；送了事件另發那件與跟著變的。
            Request::StallAct(key, alive, reply) => {
                let (result, kin) =
                    with_kin(&mut conn, key.job, |c| stall::act(c, clock(), &key, alive));
                out.answer(&mut conn, reply, result, |acted| {
                    let StallActed::Did { applied, .. } = acted else {
                        return Vec::new();
                    };
                    let mut told = vec![Changed::Page];
                    if let Some(a) = applied {
                        told.push(job_changed(key.job, a.version));
                        told.extend(kin);
                    }
                    told
                });
            }
            Request::SetProject(p, reply) => {
                let (p, _, person) = *p;
                // 不動工作、不發通知：首頁的內容裡沒有專案登記。
                let result = set_project(&mut conn, clock(), &p, person);
                out.answer(&mut conn, reply, result, |()| Vec::new());
            }
            Request::SetMainline(act, reply) => {
                let result = apply::mainline::set(&mut conn, clock(), &act);
                // 補上主線的那幾件版本號變了，開著的畫面要知道。
                let told = |d: &MainlineDone| {
                    d.filled
                        .iter()
                        .map(|f| job_changed(f.job, f.version))
                        .collect()
                };
                out.answer(&mut conn, reply, result, told);
            }
            Request::SetSubproject(act, reply) => {
                // 不動工作：沒挑過的工作照標題現算，畫面重讀就是新的分法。
                let result = apply::subproject::set(&mut conn, &act);
                out.answer(&mut conn, reply, result, |_| Vec::new());
            }
            Request::AutoStartOff(project, reply) => {
                let sql = "UPDATE projects SET auto_start = 0 WHERE name = ?1";
                let hit = conn.execute(sql, [project]);
                let result = hit.map(|n| n == 1).map_err(StoreError::from);
                out.answer(&mut conn, reply, result, |_| Vec::new());
            }
            // 不動工作、不發通知：首頁的內容裡沒有產出位置。
            Request::ProjectOutputs(what, reply) => {
                let (project, dir) = *what;
                let result = set_outputs(&mut conn, clock(), &project, dir.as_deref());
                out.answer(&mut conn, reply, result, |_| Vec::new());
            }
            // 不動工作、不發通知：網頁列檔案時才讀 `outputs.dir`，舊位置是捷徑，開著的畫面照樣點得開。
            Request::OutputsMove(m, reply) => {
                let result = move_outputs(&mut conn, clock(), &m);
                out.answer(&mut conn, reply, result, |_| Vec::new());
            }
            // 真的補號在 `answer` 裡，跟之後每次寫入走同一段。
            Request::NumberJobs(board, reply) => {
                *out.codes = Some(Numbering::new(board));
                out.answer(&mut conn, reply, Ok(()), |()| Vec::new());
            }
            Request::Board(reply) => {
                let _ = reply.send(Ok(out.codes.as_ref().and_then(Numbering::board)));
            }
            Request::Subscribe(tx) => subscribers.push(tx),
            Request::Flush(reply) => {
                let _ = reply.send(disk.flush());
            }
            Request::FlushSoon => {
                let _ = disk.flush();
            }
            Request::Shutdown => break,
        }
        if disk.stopped(&mover) {
            break;
        }
    }
    // 關掉前等一次：程式自己寫的還沒等過。壞了就不等（見 `Disk::flush`）。
    let _ = disk.flush();
    mover.stop();
    // 先關連線（最後一條連線關掉時 SQLite 還會寫檔）再放鎖；參數照宣告的反順序丟，不能靠它。
    drop(conn);
    drop(lock);
}

/// 什麼時候等磁碟。寫入的執行緒自己拿著，不跟別人共用。
struct Disk {
    /// 開檔時就開好的 `-wal` 檔把手，一直拿著：Linux 上寫回磁碟失敗只回報一次，先看到的把手拿走就沒了；
    /// 新開的把手看不到開之前發生的錯，一直拿著的看得到開了之後的每一個。
    wal: File,
    sync: SyncWal,
    /// 上次等過磁碟之後又寫過。開檔時是 `true`：上一支可能被砍，留下還沒進磁碟的寫入（拿掉
    /// `tests/store_flush.rs` 的 `opening_waits_once`、`tests/power_loss.rs` 的 `killed_then_power_loss` 會紅）。
    dirty: bool,
    /// 等磁碟出過錯，或搬日誌那條報過錯（內容是原因）：寫入的執行緒要停下，之後不再等
    /// （再等會回成功、資料卻可能沒進磁碟）。
    broken: Option<String>,
    /// 搬日誌那條的錯（見 `MoverError`）。
    mover: MoverError,
    /// 停下的原因交給 `Handle` 查（見 `StopReason`）。
    stopped: StopReason,
}

impl Disk {
    /// 寫過才等。先看搬日誌那條有沒有報錯，有就當成等磁碟出錯。
    fn flush(&mut self) -> Result<(), StoreError> {
        if let Some(why) = &self.broken {
            return Err(StoreError::Io(format!("寫入已經停下：{why}")));
        }
        if let Some(why) = self.mover_failed() {
            return Err(StoreError::Io(
                self.break_with(format!("搬寫入日誌出錯：{why}")),
            ));
        }
        if !self.dirty {
            return Ok(());
        }
        if let Err(e) = (self.sync)(&self.wal) {
            return Err(StoreError::Io(
                self.break_with(format!("等不到磁碟確認：{e}")),
            ));
        }
        self.dirty = false;
        Ok(())
    }

    /// 記下停下的原因：留給 `Handle::stopped_because`，並印一行到標準錯誤。不管是哪一次碰到的
    /// （人按的、巡查叫的、每輪結尾不等回覆的那次、搬日誌那條報的），原因都看得到。回原因本身。
    fn break_with(&mut self, why: String) -> String {
        if let Ok(mut slot) = self.stopped.lock() {
            *slot = Some(why.clone());
        }
        self.broken = Some(why.clone());
        // 不用 `eprintln!`：標準錯誤被關掉時它會讓這條執行緒當掉。印不出來就算了，原因已經存好。
        let _ = writeln!(std::io::stderr(), "資料檔寫入停下：{why}");
        why
    }

    /// 寫入的執行緒該不該停下：等磁碟出過錯、搬日誌那條報了錯，或搬日誌那條意外結束（例如當掉）。
    /// 最後一種不停的話，日誌會一路長到 `SELF_MOVE_AT_PAGES` 才由寫入那條自己搬、卡住那一輪。
    fn stopped(&mut self, mover: &Mover) -> bool {
        // 先看結束了沒、再讀錯誤：那條是先寫錯誤才結束，所以看到結束時錯誤（有的話）一定已經寫好，
        // 不會把真正的錯誤誤記成「意外結束」。
        if self.broken.is_none() && (mover.finished() || self.mover_failed().is_some()) {
            let why = match self.mover_failed() {
                Some(why) => format!("搬寫入日誌出錯：{why}"),
                None => "搬寫入日誌那條執行緒意外結束".to_string(),
            };
            self.break_with(why);
        }
        self.broken.is_some()
    }

    fn mover_failed(&self) -> Option<String> {
        self.mover.lock().map_or_else(
            |_| Some("搬寫入日誌那條執行緒當掉了".to_string()),
            |g| g.clone(),
        )
    }
}

/// 回覆一個要求。每一種寫入都經過這裡回，所以「要通知畫面什麼」每一種都得填。
struct Out<'a> {
    disk: &'a mut Disk,
    subscribers: &'a mut Vec<Sender<Changed>>,
    /// 打開發號之後才有。
    codes: &'a mut Option<Numbering>,
    person: bool,
}

impl Out<'_> {
    /// 寫成功先發 `told` 列的通知（失敗不發），再回覆。`told` 是必填的：經這裡回的寫入不寫要通知什麼就編不過；
    /// 畫面看不到的寫入明寫空的。直接 `reply.send` 回的分支不受這道管，見檔頭。
    ///
    /// 人按的、寫成功的，等真的進磁碟才回；等不到就把回覆換成那個錯
    /// （寫進去了但不保證在磁碟上，對人說沒成功；他重按會被版本號擋或照表拒絕）。
    /// 已知後果：開工作沒有版本號可擋，那一件可能已經在資料檔裡，人重下一次會多開一件
    /// （跟 `inbox/door.rs` 檔頭「重送 job new 會開出第二件」同一類）。磁碟出錯時整支程式跟著停，很少碰到。
    ///
    /// 寫成功之後、發通知之前，替還沒有編號的工作編號（`codes.rs`；編不到不影響這次的回覆）：
    /// 每一種會開出工作的寫入都經過這裡，不必各自記得。編到的那幾件也發通知。
    fn answer<T>(
        &mut self,
        conn: &mut Connection,
        reply: SyncSender<Result<T, StoreError>>,
        mut result: Result<T, StoreError>,
        told: impl FnOnce(&T) -> Vec<Changed>,
    ) {
        if let Ok(v) = &result {
            let coded = (self.codes.as_mut()).map_or_else(Vec::new, |c| c.fill(conn));
            self.disk.dirty |= !coded.is_empty();
            for changed in told(v).into_iter().chain(coded) {
                self.subscribers.retain(|s| s.send(changed).is_ok());
            }
        }
        if self.person
            && result.is_ok()
            && let Err(e) = self.disk.flush()
        {
            result = Err(e);
        }
        let _ = reply.send(result);
    }
}

fn job_changed(job: JobId, version: i64) -> Changed {
    Changed::Job { job, version }
}

/// 重新開啟、改選另開寫完要發的通知：寫到的每一件；不收的沒寫，不發。
fn reopen_told(r: &Reopening) -> Vec<Changed> {
    match r {
        Reopening::Done(d) => d.wrote.iter().map(|(id, v)| job_changed(*id, *v)).collect(),
        Reopening::Refused(_) => Vec::new(),
    }
}

/// 分類、交代存完要發的通知：讓停在收尾的結束了（`done` 是結束後的版本）發那件；還停在收尾發整頁；其他不發。
fn settle_told(job: JobId, done: Option<i64>, at_wrap_up: bool) -> Vec<Changed> {
    match done {
        Some(v) => vec![job_changed(job, v)],
        None if at_wrap_up => vec![Changed::Page],
        None => Vec::new(),
    }
}

/// 寫 `job`，並看它的統籌工作與它底下的有沒有跟著變：照統籌工作的勾過了計畫，兩邊同一筆一起變（`store/grant.rs`）。
/// 做法同 `ledger`：前後各讀一次版本號比，寫入只有這一條連線，中間沒有別人。回寫的結果與跟著變的那幾件的通知。
/// 寫之前讀不到就不寫；寫成功之後讀不到，改叫畫面整頁重抓。
fn with_kin<T>(
    conn: &mut Connection,
    job: JobId,
    write: impl FnOnce(&mut Connection) -> Result<T, StoreError>,
) -> (Result<T, StoreError>, Vec<Changed>) {
    let before = match kin(conn, job) {
        Ok(k) => k,
        Err(e) => return (Err(e), Vec::new()),
    };
    let result = write(conn);
    if result.is_err() {
        return (result, Vec::new());
    }
    let told = match kin(conn, job) {
        Ok(after) => (after.into_iter())
            // 新出現的也要通知：統籌工作的 AI 看完，同一筆可能在底下加了工作。
            .filter(|(id, version)| before.get(id).is_none_or(|b| b != version))
            .map(|(id, version)| job_changed(id, version))
            .collect(),
        Err(_) => vec![Changed::Page],
    };
    (result, told)
}

/// 這件上面那件與底下各件的版本號。
fn kin(conn: &Connection, job: JobId) -> Result<BTreeMap<JobId, i64>, StoreError> {
    let sql = "SELECT p.id, p.version FROM jobs c JOIN jobs p ON p.id = c.parent_job WHERE c.id = ?1 \
         UNION ALL SELECT id, version FROM jobs WHERE parent_job = ?1 AND parent_run IS NOT NULL";
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map([job], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// 這件與跟著變的那幾件都通知。
fn told_kin(job: JobId, kin: Vec<Changed>) -> impl FnOnce(&Applied) -> Vec<Changed> {
    move |a| {
        std::iter::once(job_changed(job, a.version))
            .chain(kin)
            .collect()
    }
}

/// 正式的等磁碟：對一直拿著的 `-wal` 把手 `fdatasync`。Linux 上它管的是整個檔，跟 SQLite 自己等的效果一樣。
fn sync_wal(wal: &File) -> std::io::Result<()> {
    wal.sync_data()
}

/// `PRAGMA wal_checkpoint(mode)`，回 `(日誌裡的頁數, 已經搬回主檔的頁數)`。
fn wal_checkpoint(conn: &Connection, mode: &str) -> rusqlite::Result<(i64, i64)> {
    conn.query_row(&format!("PRAGMA wal_checkpoint({mode})"), [], |r| {
        Ok((r.get(1)?, r.get(2)?))
    })
}

/// 搬寫入日誌那條執行緒：每秒看一次沒搬的頁數，滿 `MOVE_AT_PAGES` 才搬一次。只搬已經寫好的頁、不改資料，
/// 所以跟寫入那條同時開著可寫連線不會互相蓋掉（`tests/store_single_writer.rs` 准 `writer.rs` 兩處就是這兩條）。
/// 資料庫忙下一秒再試（重搬結果一樣）；其他錯（多半是 I/O，磁碟滿也算）寫進 `MoverError` 後結束，
/// 寫入那條看到就停下，控制程式結束、由系統服務重起。磁碟滿時重起後很快又停：刻意不在這裡忍著，
/// 讓重起次數變多、人去清磁碟。
/// 給 `Writer` 與測試用。
pub struct Mover {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Mover {
    /// 開一條連線、起執行緒。連線開不了回錯。
    pub fn start(
        db: &Path,
        mut checkpoint: Checkpoint,
        failed: MoverError,
    ) -> Result<Mover, StoreError> {
        let conn = Connection::open(db)?;
        // 搬日誌時照樣等磁碟：設 OFF 的話搬到一半停電，主檔可能壞掉。
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let (stop, wait) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("foreman-store-mover".to_string())
            .spawn(move || {
                // 叫停或對方丟掉（`Disconnected`）都立刻結束，不等滿一秒。
                while let Err(RecvTimeoutError::Timeout) = wait.recv_timeout(MOVER_EVERY) {
                    let step = wal_checkpoint(&conn, "NOOP").and_then(|(all, moved)| {
                        if all - moved >= MOVE_AT_PAGES {
                            checkpoint(&conn).map(|_| ())
                        } else {
                            Ok(())
                        }
                    });
                    match step {
                        Ok(()) => {}
                        Err(e) if busy(&e) => {}
                        Err(e) => {
                            if let Ok(mut slot) = failed.lock() {
                                *slot = Some(e.to_string());
                            }
                            break;
                        }
                    }
                }
                drop(conn);
            })
            .map_err(|e| StoreError::Io(format!("起不了搬寫入日誌的執行緒：{e}")))?;
        Ok(Mover {
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    /// 叫它停、等它結束。
    pub fn stop(mut self) {
        self.halt();
    }

    /// 執行緒已經結束（還沒叫停就結束，是出錯或當掉）。
    pub fn finished(&self) -> bool {
        self.thread
            .as_ref()
            .is_none_or(std::thread::JoinHandle::is_finished)
    }

    fn halt(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Mover {
    fn drop(&mut self) {
        self.halt();
    }
}

/// 資料庫忙（別的連線正拿著鎖）：下一秒再試就好。
fn busy(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

impl Request {
    /// 人按的（網頁、指令）：寫成功後要等磁碟才回覆。每一種要求逐一寫出來、不寫 `_`：
    /// 新加一種要求時這裡編譯不過，逼加的人決定要不要等（`tests/store_flush.rs` 掃原始碼守沒人用 `_`、`matches!`）。
    #[deny(clippy::wildcard_enum_match_arm)]
    fn by_person(&self) -> bool {
        let by = match self {
            Request::OpenJob(new, _, _) => new.by,
            Request::Apply(a, _) => a.actor.by(),
            Request::Move(a, _) => a.actor.by(),
            Request::Edit(a, _) => a.actor.by(),
            Request::Look(a, _) => a.actor.by(),
            Request::Brief(a, _) => a.actor.by(),
            Request::Due(..) => By::Cli,
            Request::Grant(a, _) => a.actor.by(),
            Request::Settle(a, _) => a.by,
            Request::ResultSeen(_, by, _) => *by,
            Request::Note(w, _) => w.by(),
            Request::TakeBack(a, _) => a.by,
            Request::Prevent(a, _) => a.by,
            Request::Switch(a, _) => a.by,
            Request::SwitchBack(a, _) => a.by,
            Request::Rearrange(a, _) => a.by,
            Request::Wait(w, _) => match **w {
                WaitWrite::Set { .. } | WaitWrite::Clear { .. } => By::Web,
                WaitWrite::Arrive { .. } => By::Program,
            },
            Request::Pace(w, _) => match **w {
                PaceWrite::StartWhenMet(_) | PaceWrite::IgnorePace(_) => By::Web,
                PaceWrite::Read { .. } | PaceWrite::Missed { .. } => By::Program,
            },
            Request::OwnSwitch(..) => By::Web,
            Request::Reopen(a, _) => a.actor.by(),
            Request::RepickLater(..) => By::Web,
            Request::PickUpgrade(a, _) => a.by,
            Request::KeepUpgrade(a, _) => a.by,
            Request::UndoUpgrade(a, _) => a.by,
            Request::Publish(p, _) => p.1,
            Request::DropTrial(d, _) => d.1,
            Request::SetProject(p, _) => p.1,
            Request::Account(w, _) => match **w {
                AccountWrite::Release { by, .. } => by,
                AccountWrite::Seen { .. } | AccountWrite::Expire { .. } => By::Program,
            },
            // 只有人會做：終端機的指令、網頁的配對列、網頁的〔看完了〕。
            Request::Block(..)
            | Request::JobTalk(..)
            | Request::ConclusionSeen(..)
            | Request::Spoken(..)
            | Request::SortSaid(..)
            | Request::SettledTo(..)
            | Request::PullSettled(..)
            | Request::DropChore(..)
            | Request::WebOpen(..)
            | Request::WebOff(..)
            | Request::AddKey(..)
            | Request::SetMainline(..)
            | Request::SetSubproject(..)
            | Request::AutoStartOff(..)
            | Request::ProjectOutputs(..)
            | Request::OutputsMove(..)
            // 只有使用者開著的編輯器分頁或本人在終端機會下。
            | Request::Loan(..) => By::Cli,
            Request::NoticeSeen(..)
            | Request::OpenDigest(..)
            | Request::LaneNew(..)
            | Request::LaneWrap(..) => By::Web,
            // 看過、計數不等磁碟：掉了只是「新的」亮底多亮一次、少算一次，不值得每打開一次面板都等。
            Request::Mark(m, _) => match **m {
                MarkAct::Seen { .. } | MarkAct::CountPress { .. } => By::Program,
                MarkAct::Snooze { .. }
                | MarkAct::Unsnooze { .. }
                | MarkAct::Priority { .. }
                | MarkAct::SeenAll { .. }
                | MarkAct::Say { .. } => By::Web,
            },
            Request::Held(w, _) => match **w {
                HeldWrite::Hold { .. } | HeldWrite::Undo { .. } => By::Web,
                HeldWrite::Fire { .. } | HeldWrite::Sweep { .. } => By::Program,
            },
            Request::Question(w, _) => match &**w {
                QuestionWrite::Answer(a) => a.how.by(),
                QuestionWrite::Rediscuss { .. } | QuestionWrite::Repick { .. } => By::Web,
                QuestionWrite::Due { .. } => By::Program,
            },
            Request::OpenChildren(..)
            | Request::Upgrade(..)
            | Request::Leftover(..)
            | Request::OpenAsk(..)
            | Request::MarkDone(..)
            | Request::Alert(..)
            | Request::Tidy(..)
            | Request::Checkup(..)
            | Request::Stall(..)
            | Request::CheckupAct(..)
            | Request::StallAct(..)
            | Request::Ledger(..)
            | Request::LedgerMany(..)
            | Request::NumberJobs(..)
            | Request::Board(..)
            | Request::Subscribe(..)
            | Request::Flush(..)
            | Request::FlushSoon
            | Request::Shutdown => By::Program,
        };
        by != By::Program
    }

    /// 會不會寫資料檔（寫了就要算進下一次等磁碟）。同 `by_person`，逐一寫出來。
    #[deny(clippy::wildcard_enum_match_arm)]
    fn writes(&self) -> bool {
        match self {
            Request::OpenJob(..)
            | Request::OpenChildren(..)
            | Request::Apply(..)
            | Request::Move(..)
            | Request::Edit(..)
            | Request::Look(..)
            | Request::Brief(..)
            | Request::Due(..)
            | Request::Grant(..)
            | Request::Settle(..)
            | Request::OpenDigest(..)
            | Request::LaneNew(..)
            | Request::LaneWrap(..)
            | Request::TakeBack(..)
            | Request::DropChore(..)
            | Request::Block(..)
            | Request::JobTalk(..)
            | Request::ConclusionSeen(..)
            | Request::Spoken(..)
            | Request::SortSaid(..)
            | Request::SettledTo(..)
            | Request::PullSettled(..)
            | Request::Leftover(..)
            | Request::Prevent(..)
            | Request::OpenAsk(..)
            | Request::Switch(..)
            | Request::SwitchBack(..)
            | Request::Rearrange(..)
            | Request::Wait(..)
            | Request::Pace(..)
            | Request::OwnSwitch(..)
            | Request::Reopen(..)
            | Request::RepickLater(..)
            | Request::PickUpgrade(..)
            | Request::KeepUpgrade(..)
            | Request::Note(..)
            | Request::NoticeSeen(..)
            | Request::ResultSeen(..)
            | Request::UndoUpgrade(..)
            | Request::Upgrade(..)
            | Request::MarkDone(..)
            | Request::Ledger(..)
            | Request::LedgerMany(..)
            | Request::Publish(..)
            | Request::DropTrial(..)
            | Request::SetProject(..)
            | Request::SetMainline(..)
            | Request::SetSubproject(..)
            | Request::AutoStartOff(..)
            | Request::ProjectOutputs(..)
            | Request::OutputsMove(..)
            | Request::Loan(..)
            | Request::WebOpen(..)
            | Request::WebOff(..)
            | Request::AddKey(..)
            | Request::Account(..)
            | Request::Alert(..)
            | Request::Mark(..)
            | Request::Held(..)
            | Request::Question(..)
            | Request::NumberJobs(..)
            | Request::Tidy(..)
            | Request::Checkup(..)
            | Request::Stall(..)
            | Request::CheckupAct(..)
            | Request::StallAct(..) => true,
            Request::Subscribe(..)
            | Request::Board(..)
            | Request::Flush(..)
            | Request::FlushSoon
            | Request::Shutdown => false,
        }
    }
}

/// 帳號那幾張表的寫入，一個交易（規則見 `AccountWrite`）。回動到的帳號：`Seen` 是那一個，放開的是放開的那幾個。
fn account_write(
    conn: &mut Connection,
    now: Millis,
    w: &AccountWrite,
) -> Result<Vec<String>, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let hit = match w {
        AccountWrite::Seen {
            account,
            at,
            usage,
            stop,
        } => {
            tx.execute(
                "INSERT INTO accounts (account) VALUES (?1) ON CONFLICT (account) DO NOTHING",
                [account],
            )?;
            if !usage.is_empty() {
                tx.execute("DELETE FROM account_usage WHERE account = ?1", [account])?;
                for u in usage {
                    tx.execute(
                        "INSERT INTO account_usage (account, span, used, resets_at) VALUES (?1, ?2, ?3, ?4)",
                        params![account, u.span, u.used, u.resets_at],
                    )?;
                }
                tx.execute(
                    "UPDATE accounts SET read_at = ?2 WHERE account = ?1",
                    params![account, at],
                )?;
            }
            if let Some(s) = stop {
                // 已經停著時，停到幾點只延長不縮短：兩件工作先後撞額度，後處理的那份重算時間可能比較早（先撞 7 天那段、
                // 後到的只寫 5 小時那段），蓋短了時間一到放開、再撞一次。要人放開的（空的）一直是空的，新的是空的也變空的。
                // SET 裡的欄位讀的是改之前的值；原文跟開始停的時間一起寫（資料表規定兩個一起有或一起沒有）。
                // tests/watch_tick.rs 第 69 列守。
                tx.execute(
                    "UPDATE accounts SET stopped_at = coalesce(stopped_at, ?2), \
                     stopped_until = CASE WHEN stopped_at IS NULL THEN ?3 \
                     WHEN stopped_until IS NULL OR ?3 IS NULL THEN NULL \
                     ELSE max(stopped_until, ?3) END, \
                     stopped_raw = coalesce(stopped_raw, ?4) \
                     WHERE account = ?1",
                    params![account, at, s.until, s.raw],
                )?;
                let kept: Option<Millis> = tx.query_row(
                    "SELECT stopped_until FROM accounts WHERE account = ?1",
                    [account],
                    |r| r.get(0),
                )?;
                // 原文與提醒跟著停到幾點走：這一份沒蓋掉原本的（原本的比較晚或要人放開），兩樣都留原本的。
                if kept == s.until {
                    tx.execute(
                        "UPDATE accounts SET stopped_raw = ?2 WHERE account = ?1",
                        params![account, s.raw],
                    )?;
                    set_alert(&tx, ALERT_ACCOUNT, account, &s.alert, *at)?;
                }
            }
            vec![account.clone()]
        }
        AccountWrite::Expire { now: at } => {
            let due: Vec<String> = tx
                .prepare(
                    "SELECT account FROM accounts WHERE stopped_until IS NOT NULL AND stopped_until <= ?1 ORDER BY account",
                )?
                .query_map([at], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            for account in &due {
                release_one(&tx, now, account)?;
            }
            due
        }
        AccountWrite::Release { account, .. } => {
            if release_one(&tx, now, account)? {
                // 人說照常叫：額度數字的時間一起清掉，不然剛寫的 100% 會讓「快用完先等」那關（`worker/gate.rs` 的 `near`）
                // 馬上又擋住。下一次問到額度會補回來。拿掉 tests/watch_tick.rs 第 69 列會紅。
                tx.execute(
                    "UPDATE accounts SET read_at = NULL WHERE account = ?1",
                    [account],
                )?;
                vec![account.clone()]
            } else {
                Vec::new()
            }
        }
    };
    tx.commit()?;
    Ok(hit)
}

/// 放開一個帳號、收掉它開著的提醒。回它原本有沒有停著。
fn release_one(tx: &Transaction, now: Millis, account: &str) -> Result<bool, StoreError> {
    let changed = tx.execute(
        "UPDATE accounts SET stopped_at = NULL, stopped_until = NULL, stopped_raw = NULL          WHERE account = ?1 AND stopped_at IS NOT NULL",
        [account],
    )?;
    clear_alert(tx, ALERT_ACCOUNT, account, now)?;
    Ok(changed == 1)
}

/// 收尾那一列（規則見 `TidyWrite`），一個交易：PR 狀態跟它一起寫。
/// 次數那三欄：記 `retry` 時次數加一、第一次的時間沒有才記、下次的時間照帶來的；`running` 不動
/// （重派途中頁頂那則照樣留著）；`todo`（存好了、等著刪）、`done`、`stuck`、`skipped` 歸零。拿掉歸零那段 `tests/drop_tidy_flow.rs` 會紅。
/// 回（改了 PR 狀態時那件工作現在的版本號, 頁頂那則要不要重拿：重試那串前後有一邊有次數、而且狀態或次數變了）。
fn tidy_write(conn: &mut Connection, w: &TidyWrite) -> Result<(Option<i64>, bool), StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let seen = |tx: &Transaction| -> Result<Option<(String, i64)>, StoreError> {
        Ok(tx
            .query_row(
                "SELECT state, tries FROM tidies WHERE job_id = ?1",
                [w.job],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    };
    let before = seen(&tx)?;
    // 重試那串裡重派（`running`、沒帶句子）時留著上一次收尾程式那句：頁頂那則重派途中照樣寫原因
    // （`job show` 印「正在收」不看這欄）。
    tx.execute(
        "INSERT INTO tidies (job_id, state, detail, at) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(job_id) DO UPDATE SET state = ?2, at = ?4, \
         detail = CASE WHEN ?2 = 'running' AND ?3 IS NULL AND tries > 0 THEN detail ELSE ?3 END",
        params![w.job, w.state.as_str(), w.detail, w.now],
    )?;
    match w.state {
        TidyState::Retry => {
            tx.execute(
                "UPDATE tidies SET tries = tries + 1, failing_since = coalesce(failing_since, ?2), \
                 next_at = ?3 WHERE job_id = ?1",
                params![w.job, w.now, w.next_at],
            )?;
        }
        TidyState::Done | TidyState::Stuck | TidyState::Skipped => {
            tx.execute(
                "UPDATE tidies SET tries = 0, failing_since = NULL, next_at = NULL WHERE job_id = ?1",
                [w.job],
            )?;
        }
        // 存好了、等著刪：那句與幾點刪同一筆寫，重試那串歸零（在等刪不是出錯，頁頂那則不留著）。
        TidyState::Todo => {
            let (saved, delete_at) = w.kept.as_ref().ok_or(StoreError::TidyNotSaved(w.job))?;
            tx.execute(
                "UPDATE tidies SET saved = ?2, delete_at = ?3, tries = 0, failing_since = NULL, next_at = NULL \
                 WHERE job_id = ?1",
                params![w.job, saved, delete_at],
            )?;
        }
        TidyState::Running => {}
    }
    let after = seen(&tx)?;
    let page = before != after
        && [&before, &after]
            .iter()
            .any(|s| s.as_ref().is_some_and(|(_, tries)| *tries > 0));
    let mut told = None;
    if let Some(end) = w.pr_state {
        let changed = tx.execute(
            "UPDATE prs SET state = ?2, updated_at = ?3 WHERE job_id = ?1 AND state <> ?2",
            params![w.job, end.as_str(), w.now],
        )?;
        if changed > 0 {
            told = tx
                .query_row("SELECT version FROM jobs WHERE id = ?1", [w.job], |r| {
                    r.get(0)
                })
                .optional()?;
        }
    }
    tx.commit()?;
    Ok((told, page))
}

/// 頁頂提醒那一筆寫入，一個交易（規則見 `AlertWrite`）。回有沒有變。
fn alert_write(conn: &mut Connection, now: Millis, w: &AlertWrite) -> Result<bool, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = match w {
        AlertWrite::Set { kind, subject, raw } => set_alert(&tx, kind, subject, raw, now)?,
        AlertWrite::Clear { kind, subject } => clear_alert(&tx, kind, subject, now)?,
    };
    tx.commit()?;
    Ok(changed)
}

/// 開一則提醒：同種類加 `subject` 開著的那則只換原文（開始的時間不動），沒有就新開。回有沒有變。
/// 原文空的不收（頁頂不會畫空的那則，等於沒開，卻擋住之後同一種的新開）。拿掉這個檢查 tests/store_stage_four.rs 那支紅。
/// 呼叫的一方要在交易裡：先查再寫，而且提醒要跟引起它的那筆一起寫進去。
pub(super) fn set_alert(
    tx: &Connection,
    kind: &str,
    subject: &str,
    raw: &str,
    at: Millis,
) -> Result<bool, StoreError> {
    if raw.trim().is_empty() {
        return Err(StoreError::Db(format!("{kind} 提醒的原文是空的，不寫")));
    }
    let same: Option<String> = tx
        .query_row(
            "SELECT raw FROM alerts WHERE kind = ?1 AND subject = ?2 AND cleared_at IS NULL",
            params![kind, subject],
            |r| r.get(0),
        )
        .optional()?;
    match same {
        Some(old) if old == raw => Ok(false),
        Some(_) => {
            tx.execute(
                "UPDATE alerts SET raw = ?3 WHERE kind = ?1 AND subject = ?2 AND cleared_at IS NULL",
                params![kind, subject, raw],
            )?;
            Ok(true)
        }
        None => {
            tx.execute(
                "INSERT INTO alerts (kind, subject, raw, since) VALUES (?1, ?2, ?3, ?4)",
                params![kind, subject, raw, at],
            )?;
            Ok(true)
        }
    }
}

/// 收掉同種類加 `subject` 開著的那則。回有沒有收到。
fn clear_alert(
    tx: &Transaction,
    kind: &str,
    subject: &str,
    now: Millis,
) -> Result<bool, StoreError> {
    let changed = tx.execute(
        "UPDATE alerts SET cleared_at = ?3 WHERE kind = ?1 AND subject = ?2 AND cleared_at IS NULL",
        params![kind, subject, now],
    )?;
    Ok(changed > 0)
}

/// 使用者自己的記帳，一筆交易。不碰 `jobs`、不加版本號。回那件現在的版本號（頁面層的是 `None`）。
fn mark(conn: &mut Connection, act: &MarkAct) -> Result<Marked, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version = |job: JobId| -> Result<Option<i64>, StoreError> {
        let v: Option<i64> = tx
            .query_row("SELECT version FROM jobs WHERE id = ?1", [job], |r| {
                r.get(0)
            })
            .optional()?;
        v.map(Some).ok_or(StoreError::NoSuchJob(job))
    };
    let out = match act {
        MarkAct::Snooze { job, until, now } => {
            if until.is_some_and(|u| u <= *now) {
                return Err(StoreError::Refused(Refusal::NotNow));
            }
            apply::may_snooze(&tx, *job, until.is_none())?;
            tx.execute(
                "INSERT INTO snoozes (job_id, until, on_news, pressed_at) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT (job_id) DO UPDATE SET until = ?2, on_news = ?3, pressed_at = ?4",
                params![job, until, until.is_none(), now],
            )?;
            version(*job)?
        }
        MarkAct::Unsnooze { job } => {
            if tx.execute("DELETE FROM snoozes WHERE job_id = ?1", [job])? != 1 {
                return Err(StoreError::Refused(Refusal::NotNow));
            }
            version(*job)?
        }
        MarkAct::Priority { job, on, now } => {
            apply::may_prioritize(&tx, *job)?;
            if *on {
                tx.execute(
                    "INSERT INTO priority (job_id, at) VALUES (?1, ?2) ON CONFLICT (job_id) DO NOTHING",
                    params![job, now],
                )?;
            } else if tx.execute("DELETE FROM priority WHERE job_id = ?1", [job])? != 1 {
                return Err(StoreError::Refused(Refusal::NotNow));
            }
            version(*job)?
        }
        MarkAct::Seen { job, now } => {
            let v = version(*job)?;
            tx.execute(
                "INSERT INTO seen (job_id, at) VALUES (?1, ?2) ON CONFLICT (job_id) DO UPDATE SET at = ?2",
                params![job, now],
            )?;
            v
        }
        MarkAct::SeenAll { now } => {
            tx.execute(
                "INSERT INTO web_state (id, buttons_open, buttons_at, seen_all_at) VALUES (1, 0, ?1, ?1) \
                 ON CONFLICT (id) DO UPDATE SET seen_all_at = ?1",
                [now],
            )?;
            // 換模型、還原時另存了提交、看卡住的訊號報錯滿 3 次這三種提醒看過就收，別種不動（帳號停了、升版沒過要等事情好了才收）。
            // 報錯那種收掉的時間就是「談過」的記號，之後從 0 重新數（`stall.rs` 的 `since`）。
            // 刻意不處理：提醒剛開、畫面還沒更新的那一瞬間按下，會沒看到就收掉；`job show` 照樣查得到。
            tx.execute(
                "UPDATE alerts SET cleared_at = ?4 WHERE kind IN (?1, ?2, ?3) AND cleared_at IS NULL",
                params![ALERT_MODEL, ALERT_PUT_BACK, ALERT_STALL_FINE, now],
            )?;
            None
        }
        MarkAct::Say { job, text, now } => {
            let v = version(*job)?;
            super::apply::write_you(&tx, *job, text, *now)?;
            v
        }
        MarkAct::CountPress { day, stale } => {
            tx.execute(
                "INSERT INTO press_days (day, total, stale) VALUES (?1, 1, ?2) \
                 ON CONFLICT (day) DO UPDATE SET total = total + 1, stale = stale + ?2",
                params![day, i64::from(*stale)],
            )?;
            None
        }
    };
    tx.commit()?;
    Ok(out)
}

/// 記帳寫完要通知什麼：晚點提醒、優先變了發那件（別的分頁重抓、收起或拿回來）；全部看過發整頁；
/// 看過一件、計數不發（只影響「新的」亮底，別的分頁下次重抓就對，免得每打開一次面板所有分頁都重抓）。
fn marked(act: &MarkAct, version: Marked) -> Vec<Changed> {
    match (act, version) {
        (
            MarkAct::Snooze { job, .. }
            | MarkAct::Unsnooze { job }
            | MarkAct::Priority { job, .. }
            | MarkAct::Say { job, .. },
            Some(v),
        ) => {
            vec![job_changed(*job, v)]
        }
        (MarkAct::SeenAll { .. }, _) => vec![Changed::Page],
        _ => Vec::new(),
    }
}

/// 等 10 秒的選擇寫完要通知什麼：那件的 `held` 變了發那件（版本號照現在的）；開或收提醒發整頁。
fn held_told(w: &HeldWrite, done: &HeldDone) -> Vec<Changed> {
    let job = match w {
        HeldWrite::Hold { job, .. } | HeldWrite::Undo { job, .. } => Some(*job),
        HeldWrite::Fire { act, .. } => Some(act.job()),
        HeldWrite::Sweep { .. } => None,
    };
    match (done, job) {
        (HeldDone::Kept { version }, Some(job)) => vec![job_changed(job, *version)],
        (HeldDone::Sent(a), Some(job)) => vec![job_changed(job, a.version)],
        (HeldDone::Refused { version, .. }, Some(job)) => {
            let mut told = vec![Changed::Page];
            told.extend(version.map(|v| job_changed(job, v)));
            told
        }
        (HeldDone::Swept(n), _) if *n > 0 => vec![Changed::Page],
        _ => Vec::new(),
    }
}

/// 打開網頁按鈕。已經開著不動（連打開的時間也不改）。
fn web_open(conn: &Connection, now: Millis) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO web_state (id, buttons_open, buttons_at) VALUES (1, 1, ?1) \
         ON CONFLICT (id) DO UPDATE SET buttons_open = 1, buttons_at = ?1 WHERE buttons_open = 0",
        [now],
    )?;
    Ok(())
}

/// 關掉網頁按鈕、讓還有效的鑰匙全部作廢，同一筆寫入。回作廢了幾把。
fn web_off(conn: &mut Connection, now: Millis) -> Result<usize, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT INTO web_state (id, buttons_open, buttons_at) VALUES (1, 0, ?1) \
         ON CONFLICT (id) DO UPDATE SET buttons_open = 0, buttons_at = ?1 WHERE buttons_open = 1",
        [now],
    )?;
    let gone = tx.execute(
        "UPDATE pair_keys SET revoked_at = ?1 WHERE revoked_at IS NULL",
        [now],
    )?;
    tx.commit()?;
    Ok(gone)
}

/// 存一把鑰匙的指紋。「按鈕要開著」寫在同一句裡，不靠呼叫的一方先讀：關掉之後不能再多一把有效的鑰匙。
fn add_key(conn: &Connection, now: Millis, sha: &str) -> Result<bool, StoreError> {
    let added = conn.execute(
        "INSERT INTO pair_keys (sha, at) SELECT ?1, ?2 \
         WHERE EXISTS (SELECT 1 FROM web_state WHERE id = 1 AND buttons_open = 1)",
        params![sha, now],
    )?;
    Ok(added == 1)
}

/// 一筆記帳寫完：改到那一列沒有、「在不在」翻面或重試那欄變了的話要通知什麼。
struct Booked {
    hit: bool,
    flipped: Option<Changed>,
    /// 頁頂提醒開了或換了原文。
    page: bool,
}

/// 這幾筆記帳寫成功之後要發的通知。
fn told_of(all: &[Booked]) -> Vec<Changed> {
    let page = all.iter().any(|b| b.page).then_some(Changed::Page);
    all.iter().filter_map(|b| b.flipped).chain(page).collect()
}

/// 寫一筆記帳，並看「在不在」有沒有翻面、重試那欄有沒有變：前後各讀一次比。寫入只有這一條連線，中間沒有別人。
fn ledger(conn: &Connection, now: Millis, act: &LedgerAct) -> Result<Booked, StoreError> {
    let run = apply::sql_int(act.run)?;
    // 兩欄一起比：同一毫秒裡借出又標成不在時，時間那欄看起來沒變。
    // 「在不在」與重試那欄一起比：重試的情況變了也要叫網頁重拿（版本號不變）。
    type Seen = (Option<i64>, Option<Millis>, Option<String>);
    let flip = || -> Result<Option<(Seen, i64)>, StoreError> {
        Ok(conn
            .query_row(
                "SELECT r.present, r.present_changed_at, r.retry, j.version FROM runs r JOIN jobs j ON j.id = r.job_id \
                 WHERE r.job_id = ?1 AND r.run = ?2",
                params![act.job, run],
                |r| Ok(((r.get(0)?, r.get(1)?, r.get(2)?), r.get(3)?)),
            )
            .optional()?)
    };
    let before = flip()?;
    let (hit, page) = book(conn, now, act)?;
    let after = flip()?;
    let flipped = match (before, after) {
        (Some((old, _)), Some((new, version))) if old != new => Some(job_changed(act.job, version)),
        _ => None,
    };
    Ok(Booked { hit, flipped, page })
}

/// 寫一筆記帳，不碰 `jobs`。借出、續期、不在、帳號、模型只改對得上而且還沒結束的那一列；
/// 記模型時同一個寫法換了版，另外開一則頁頂提醒（`write_model`）。
/// `lease_until`、`last_output_at` 只往後。`present_changed_at` 記「在不在」照讀的那邊
/// （`read::ai_now`：標成不在、或期限過了算不在）最後一次翻面的時間，所以這三種各自判斷有沒有翻面：
/// - 借出：原本標成在、期限也還沒過就不動，其他（空的、不在、期限已經過了）改成現在。
///   借出一律標成在：標成不在之後又借出，是重新借給一個工人，算又在了（續期不算，見下一條）。
/// - 續期：原本標成在、期限卻已經過了（那段時間算不在）改成現在；其他不動，標成不在之後才到的續期不翻回在。
/// - 不在：原本就是不在不動；期限早就過了改成期限（那時就已經算不在）；否則改成現在。
///
/// 回（改到那一列沒有, 頁頂提醒有沒有變）。
fn book(conn: &Connection, now: Millis, act: &LedgerAct) -> Result<(bool, bool), StoreError> {
    let (job, run) = (act.job, apply::sql_int(act.run)?);
    let changed = match &act.write {
        Ledger::Lend {
            worker,
            lease_until,
            proc,
        } => {
            let (pid, started) = match proc {
                Some(p) => (Some(p.pid), Some(apply::sql_int(p.started)?)),
                None => (None, None),
            };
            conn.execute(
                "UPDATE runs SET worker = ?1, \
                 lease_until = max(coalesce(lease_until, ?2), ?2), \
                 present_changed_at = CASE WHEN present IS 1 AND lease_until >= ?3 \
                   THEN present_changed_at ELSE ?3 END, \
                 present = 1, beat_at = ?3, \
                 worker_pid = coalesce(?6, worker_pid), \
                 worker_started = coalesce(?7, worker_started) \
                 WHERE job_id = ?4 AND run = ?5 AND ended_at IS NULL",
                params![worker, lease_until, now, job, run, pid, started],
            )?
        }
        // `retry` 直接蓋：背景程式那邊檔不在（接回了、停下了）就清成空的。
        Ledger::Renew {
            lease_until,
            last_output_at,
            retry,
        } => conn.execute(
            "UPDATE runs SET \
             present_changed_at = CASE WHEN present IS 1 AND lease_until < ?3 \
               THEN ?3 ELSE present_changed_at END, \
             lease_until = max(coalesce(lease_until, ?1), ?1), \
             last_output_at = CASE WHEN ?2 IS NULL THEN last_output_at \
               ELSE max(coalesce(last_output_at, ?2), ?2) END, \
             beat_at = ?3, retry = ?6 \
             WHERE job_id = ?4 AND run = ?5 AND ended_at IS NULL",
            params![lease_until, last_output_at, now, job, run, retry],
        )?,
        Ledger::Gone => conn.execute(
            "UPDATE runs SET \
             present_changed_at = CASE WHEN present IS 0 THEN present_changed_at \
               WHEN lease_until < ?1 THEN lease_until ELSE ?1 END, \
             present = 0 \
             WHERE job_id = ?2 AND run = ?3 AND ended_at IS NULL",
            params![now, job, run],
        )?,
        // 已經有值就不改、只改還沒結束的那一列；回傳「有沒有這一列」，不是「有沒有改到值」
        // （重複送同一個帳號是正常的：每次新回報都帶）。
        // 這一筆不看每次執行那一列（`run` 不用）：一件工作一個產出資料夾。拿掉 `ON CONFLICT DO NOTHING`、改成蓋掉，
        // tests/job_outputs.rs「記過就不變」那列會紅。
        Ledger::OutputDir { dir } => {
            conn.execute(
                "INSERT INTO outputs (job_id, dir, at) VALUES (?1, ?2, ?3) ON CONFLICT (job_id) DO NOTHING",
                params![job, dir, now],
            )?;
            1
        }
        // 同一個檔名整列換成這次的：AI 重交、程式判定可以蓋掉的那份，大小與時間要換成新的，不然下次會被當成使用者改過。
        // 一件工作一個產出資料夾，不看那次執行還在不在。
        Ledger::OutputFiles { files } => {
            for f in files {
                conn.execute(
                    "INSERT INTO output_files (job_id, name, base, n, size, mtime_us, run, at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                     ON CONFLICT (job_id, name) DO UPDATE SET base = ?3, n = ?4, size = ?5, \
                     mtime_us = ?6, run = ?7, at = ?8",
                    params![job, f.name, f.base, f.n, f.size, f.mtime_us, run, now],
                )?;
            }
            1
        }
        Ledger::Chat(c) => {
            super::apply::write_run(conn, job, c)?;
            1
        }
        Ledger::Account { account } => conn.execute(
            "UPDATE runs SET account = coalesce(account, ?1) \
             WHERE job_id = ?2 AND run = ?3 AND ended_at IS NULL",
            params![account, job, run],
        )?,
        Ledger::Model { model, asked } => {
            return write_model(conn, now, (job, run), model, asked.as_deref());
        }
    };
    Ok((changed == 1, false))
}

/// 記這次執行的模型；真的寫了才跟同一個寫法上一次用的比，不同就開一則提醒
/// （這次開始之後你才看過收掉的同一種換法不再開）。
/// 每次新回報都會送：已經有值時不改、不比、不開，收掉的提醒才不會又冒出來。
/// 回（有沒有這一列，跟帳號那筆同一個意思；提醒有沒有變）。
///
/// 「上一次」只看不比這次晚開始的：兩個工人同時起、先起的後回報時，不會倒過來報成換回舊版。
fn write_model(
    conn: &Connection,
    now: Millis,
    (job, run): (JobId, i64),
    model: &str,
    asked: Option<&str>,
) -> Result<(bool, bool), StoreError> {
    let wrote: Option<(i64, Millis)> = conn
        .query_row(
            "UPDATE runs SET model = ?1, model_asked = ?2 \
             WHERE job_id = ?3 AND run = ?4 AND ended_at IS NULL AND model IS NULL \
             RETURNING step, started_at",
            params![model, asked, job, run],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((step, started_at)) = wrote else {
        let there: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM runs WHERE job_id = ?1 AND run = ?2 AND ended_at IS NULL)",
            params![job, run],
            |r| r.get(0),
        )?;
        return Ok((there, false));
    };
    let last: Option<String> = conn
        .query_row(
            "SELECT model FROM runs WHERE model IS NOT NULL AND model_asked IS ?1 \
             AND started_at <= ?2 AND NOT (job_id = ?3 AND run = ?4) \
             ORDER BY started_at DESC, job_id DESC, run DESC LIMIT 1",
            params![asked, started_at, job, run],
            |r| r.get(0),
        )
        .optional()?;
    let Some(last) = last.filter(|l| l != model) else {
        return Ok((true, false));
    };
    let cells = match asked {
        Some(a) => format!("步驟表寫 {a} 的格子"),
        None => "步驟表沒寫模型的格子".to_string(),
    };
    let raw = format!(
        "{cells}，實際用的模型從 {last} 換成 {model}（工作 {job} 第 {} 格起）。按〔全部看過〕就收掉。",
        step.saturating_add(1)
    );
    let subject = format!("{}|{last}|{model}", asked.unwrap_or_default());
    // 這次開始之後，你才看過收掉同一種換法：不再開一次（這件可能等你關掉編輯器的對話等了很久才回報）。
    // 比收掉的時間、不比開始的時間：同一種又發生時開著的那則只換原文，開始的時間停在第一次。
    let seen: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM alerts WHERE kind = ?1 AND subject = ?2 \
         AND cleared_at >= ?3)",
        params![ALERT_MODEL, subject, started_at],
        |r| r.get(0),
    )?;
    if seen {
        return Ok((true, false));
    }
    Ok((true, set_alert(conn, ALERT_MODEL, &subject, &raw, now)?))
}

/// 好幾筆記帳在同一個交易裡逐筆照 `ledger` 寫，一次 commit；任一筆出錯整批退回。
fn ledger_many(
    conn: &mut Connection,
    now: Millis,
    acts: &[LedgerAct],
) -> Result<Vec<Booked>, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut changed = Vec::with_capacity(acts.len());
    for act in acts {
        changed.push(ledger(&tx, now, act)?);
    }
    tx.commit()?;
    Ok(changed)
}

/// 開一件工作：檢查和寫入都在這裡。任何一項不過就什麼都沒寫。
fn insert_job(
    conn: &mut Connection,
    now: Millis,
    new: &NewJob,
    under: Option<JobId>,
) -> Result<(JobId, Option<i64>), StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let opened = insert_job_under(&tx, now, new, under, None)?;
    tx.commit()?;
    Ok(opened)
}

/// 開一件工作，寫進外面開好的交易（不提交）：`insert_job`、發布時開改版工作與 apply 開補判（`apply.rs`）共用。
/// 任何一項不過就回錯；這時還沒寫任何東西的只有「算」那幾步，寫到一半出錯由外面丟掉整筆交易或退回存檔點。
pub(super) fn insert_job_in(
    tx: &Transaction,
    now: Millis,
    new: &NewJob,
) -> Result<JobId, StoreError> {
    insert_job_under(tx, now, new, None, None).map(|(id, _)| id)
}

/// 同 `insert_job_in`；`under` 有值時開在那件統籌工作底下，同一筆在它那邊記一筆、版本加一。
/// `added_for` 是統籌工作的 AI 為什麼加，記進那一筆；使用者用指令加的是空的。
/// 回新工作的編號、統籌工作的新版本號。
pub(super) fn insert_job_under(
    tx: &Transaction,
    now: Millis,
    new: &NewJob,
    under: Option<JobId>,
    added_for: Option<&str>,
) -> Result<(JobId, Option<i64>), StoreError> {
    if new.project.trim().is_empty() {
        return Err(StoreError::EmptyProject);
    }
    let after: BTreeSet<JobId> = new.after.iter().copied().collect();
    // 要等的各自怎樣；先確認都存在。這時 job_waits 還沒寫，直接照編號查。
    let kind_sql = format!(
        "SELECT {} FROM jobs WHERE id = ?1",
        super::read::waited_kind("jobs")
    );
    let mut waits = Vec::new();
    for id in &after {
        let kind: Option<Option<String>> =
            tx.query_row(&kind_sql, [id], |r| r.get(0)).optional()?;
        let kind = kind.ok_or(StoreError::NoSuchJob(*id))?;
        waits.push(Waited::from_kind(kind.as_deref()));
    }
    let parent = under.map(|p| place_under(tx, p, &after)).transpose()?;
    let hold = start::gate(&waits, new.not_before, now) != Gate::Go;
    let why = new.brief.risk_why.as_ref();
    let prepared = prepare_job(now, &new.snapshot, &new.given, why, new.opening, hold)?;
    // 登記過卻沒查過跑不跑得起來的專案，不開會碰程式碼的工作。拿掉 tests/project_check.rs 會紅。
    if let Some(check) = probe::read(tx, &new.project)?
        && let Some(why) = probe::not_ready(&new.project, &check, &prepared.table)
    {
        return Err(StoreError::ProjectNotReady {
            project: new.project.clone(),
            why,
        });
    }
    let given = new.stream.as_ref().map(Words::as_str);
    let stream = match under {
        Some(lead) => apply::mainline::pick(tx, given, lead, &new.project)?,
        None => given.map(str::to_string),
    };
    let fields = JobFields {
        project: &new.project,
        title: &new.title,
        snapshot: &new.snapshot,
        not_before: new.not_before,
        moved_from: new.moved_from.as_ref().map(Words::as_str),
        stream: stream.as_deref(),
        parent,
        listed: false,
        by: new.by,
        brief: &new.brief,
    };
    let id = write_job(tx, now, &fields, &prepared)?;
    for waits_for in &after {
        tx.execute(
            "INSERT INTO job_waits (job_id, waits_for) VALUES (?1, ?2)",
            [id, *waits_for],
        )?;
    }
    let Some(lead) = under else {
        return Ok((id, None));
    };
    // 標題讀存進去的那個（上面可能改寫過）。
    let sql = "SELECT title FROM jobs WHERE id = ?1";
    let title = tx.query_row(sql, [id], |r| r.get(0))?;
    let why = added_for.map(str::to_string);
    let note = Note::ChildAdded {
        job: id,
        title,
        why,
    };
    let version = apply::more_under(tx, now, lead, note, new.by)?;
    Ok((id, Some(version)))
}

/// 新工作加在統籌工作 `under` 底下的哪個位置。不能加的回 `BadUnder`：
/// - 只收停在開著的子工作格的；不看它在不在本週（移出本週照樣加得了，只有核准結束要在本週）。
/// - 不能互相等：`after` 的哪一件會等到 `under`，`under` 又要等新的這件結束才核准得了，兩邊永遠不動。
///   怎麼往外找在 `rearrange.rs` 的 `way_to`，跟改要等誰同一份。
///
/// 拿掉任一個檢查，`tests/engine_lead.rs` 的 `only_an_open_step_takes_more`、`one_that_would_wait_for_its_own_lead_is_refused` 會紅。
fn place_under(
    tx: &Transaction,
    under: JobId,
    after: &BTreeSet<JobId>,
) -> Result<Parent, StoreError> {
    let bad = |why: String| StoreError::BadUnder { under, why };
    let seat = lead_seat(tx, under)?.map_err(bad)?;
    for id in after {
        if apply::rearrange::way_to(tx, *id, under)?.is_some() {
            let how = if *id == under {
                "新的這件要等它做完".to_string()
            } else {
                format!("新的這件要等工作 {id}，工作 {id} 又等著它結束")
            };
            return Err(bad(format!(
                "{how}，它卻要等底下的都結束，兩邊互相等、永遠不會開始"
            )));
        }
    }
    Ok(seat)
}

/// 統籌工作 `under` 底下的下一個位置：新開的、收進來的（`attach.rs`）共用。
/// 不能加時回原因那半句，句子裡的「它」是統籌那件。
pub(super) fn lead_seat(
    tx: &Transaction,
    under: JobId,
) -> Result<Result<Parent, String>, StoreError> {
    let bad = |why: &str| Ok(Err(why.to_string()));
    let state: Option<String> = tx
        .query_row("SELECT state FROM jobs WHERE id = ?1", [under], |r| {
            r.get(0)
        })
        .optional()?;
    let Some(state) = state else {
        return bad("沒有這件工作");
    };
    let job: Job = serde_json::from_str(&state).map_err(|e| StoreError::BadState {
        job: under,
        detail: e.to_string(),
    })?;
    let (step, run) = match job.status {
        Status::WaitingChildren {
            step,
            run,
            open: true,
        } => (step, run),
        Status::WaitingChildren { open: false, .. } => {
            return bad("它底下的工作是照清單一次開好的，不能再加");
        }
        Status::Pending => {
            return bad("它還沒開始；只有統籌工作（用 lead 這種步驟表開的）開始之後才加得了");
        }
        Status::Done | Status::Cancelled => return bad("它已經結束了"),
        _ => {
            return bad("它現在沒停在能加工作的那一格（步驟表裡寫 open = true 的）");
        }
    };
    let index: i64 = tx.query_row(
        "SELECT coalesce(max(parent_index) + 1, 0) FROM jobs WHERE parent_job = ?1 AND parent_run = ?2",
        params![under, apply::sql_int(run)?],
        |r| r.get(0),
    )?;
    Ok(Ok(Parent {
        job: under,
        step,
        run,
        index: usize::try_from(index).map_err(|e| StoreError::Db(e.to_string()))?,
    }))
}

/// 算好、還沒寫的一件新工作：狀態、去處、歷史、要做的事。
struct Prepared {
    /// 凍結內容讀回的表：開工作要拿表名對登記的版本（`check_published`），拿格子看要不要先查專案（`probe::not_ready`）。
    table: Table,
    state: String,
    waiting_since: Option<Millis>,
    place: Place,
    started: bool,
    notes: Vec<Note>,
    effects: Vec<Effect>,
}

/// 開工作要算的：驗凍結、驗給的資料、明說要做的連走。只算不寫，開工作與開子工作共用。
/// `hold`：開始前還要等（要等的沒做完、時間沒到、有被取消的），明說要做的也只記按過開始。
/// `risk_why`：沒有它就不准開會跳過核准計畫的工作（使用者看不到計畫，至少要知道為什麼）。會寫進 `jobs` 的都先經過這裡，
/// 拿掉這段 `tests/cli_job.rs` 與 `tests/engine_children.rs` 各有一支會紅。開了之後才算得出來的條件這裡不擋。
fn prepare_job(
    now: Millis,
    snap: &Snapshot,
    given: &BTreeMap<String, Value>,
    risk_why: Option<&Words>,
    opening: Opening,
    hold: bool,
) -> Result<Prepared, StoreError> {
    // 不信送要求的人凍結得對：內容跟指紋要對得上、表要過得了現在的查表。
    let frozen =
        snapshot::thaw(&snap.fingerprint, snap.body.as_bytes()).map_err(StoreError::BadSnapshot)?;
    // 新開的工作另外要過只查新表的規則；讀回已經開的工作不查（`table::check_new` 檔頭）。
    // 拿掉這段，tests/store_open.rs「過不了只查新表的規則」那列會紅。
    let newer = table::check_new(&frozen.table);
    if !newer.is_empty() {
        return Err(StoreError::OldTable(newer));
    }
    let job = decide::new_job(&frozen.table, given.clone()).map_err(|r| match r {
        Refusal::BadGiven { detail } => StoreError::BadGiven(detail),
        // new_job 現在只回 BadGiven；其他的是表跟工作對不上，不當成「給的資料不對」。
        other => StoreError::Db(format!("開工作時表跟工作對不上：{other:?}")),
    })?;
    if risk_why.is_none()
        && let PlanGate::Skips { title, because } =
            plan_gate(&frozen.table, &job.facts).map_err(StoreError::Refused)?
    {
        return Err(StoreError::NoRiskWhy {
            gate: title,
            because,
            child: None,
        });
    }
    // 明說要做的：要等的都好了，同一筆寫入裡送開始並連走（跟按〔開始〕同一段），歷史與要做的事一起寫；
    // 還要等（或要等的有被取消）只記按過開始，由巡查等到了再送開始或停下。
    let (job, notes, effects, place, started) = match opening {
        Opening::Undecided => (job, Vec::new(), Vec::new(), Place::Undecided, false),
        Opening::ThisWeek => (job, Vec::new(), Vec::new(), Place::ThisWeek, false),
        Opening::StartNow if hold => (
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
    Ok(Prepared {
        table: frozen.table,
        state,
        waiting_since,
        place,
        started,
        notes,
        effects,
    })
}

/// 寫進 `jobs` 那一列、不是算出來的欄位。
struct JobFields<'a> {
    project: &'a str,
    title: &'a str,
    snapshot: &'a Snapshot,
    not_before: Option<Millis>,
    moved_from: Option<&'a str>,
    stream: Option<&'a str>,
    parent: Option<Parent>,
    /// 照大工作的清單一次開的：只准用現行版的步驟表。用指令加在統籌工作底下的照一般開工作，試用版也收。
    listed: bool,
    /// 誰開的：開工作那次寫入的歷史記成他。
    by: By,
    brief: &'a Brief,
}

/// 子工作記的父工作：哪件、第幾格、哪一次執行、清單第幾件。
pub(super) struct Parent {
    pub(super) job: JobId,
    pub(super) step: usize,
    pub(super) run: u64,
    pub(super) index: usize,
}

/// 把一件新工作寫進交易：凍結內容、工作那一列、歷史、要做的事、每次執行。回新工作的編號。
/// 寫進 `jobs` 只有這一處（開工作、開子工作都經過這裡），所以「開工作用的那份要等於登記的版本」放在這裡。
fn write_job(
    tx: &Transaction,
    now: Millis,
    f: &JobFields,
    p: &Prepared,
) -> Result<JobId, StoreError> {
    check_published(tx, &p.table.name, &f.snapshot.fingerprint, f.listed)?;
    // 開工作一定有主線：寫進 jobs 只有這一處，哪條路都繞不過。拿掉 tests/mainline_ways.rs 會紅。
    let stream = apply::mainline::settle(tx, f.project, f.stream)?;
    // 挑的子專案要在名單上、指揮線不能有，同樣只有這一處。拿掉 tests/subproject.rs 會紅。
    let sub = apply::subproject::checked(tx, f.project, f.brief.sub.as_deref(), p.table.leads())?;
    // 標題會進主分支的提交訊息，GitHub 照著關單。`job new` 打的先擋過了；程式自己開的（剩下的事、子工作、舊看板）在這裡改寫。
    // 拿掉這段，tests/leftovers_auto.rs、engine_children.rs、cli_board.rs、pr_issue.rs 各有一支會紅。
    let project = super::read::project_in(tx, f.project)?;
    let title = if issue::opens_pr(&p.table, project.as_ref()) {
        let repo = issue::repo_on_github(project.as_ref());
        issue::unclose(f.title, f.brief.issue, repo.as_deref())
    } else {
        f.title.to_string()
    };
    tx.execute(
        "INSERT OR IGNORE INTO snapshots (fingerprint, body, created_at) VALUES (?1, ?2, ?3)",
        params![f.snapshot.fingerprint, f.snapshot.body.as_bytes(), now],
    )?;
    // 沒給就看標題、再用表寫的。放在這裡，子工作、剩下的事自動開的、統籌加的才都會有；都沒寫是空的，面板不標類型。
    let (said, of_table) = (f.brief.work_type.as_deref(), p.table.work_type.as_deref());
    let work_type = type_for(said, f.title, of_table);
    if let Some(t) = work_type.filter(|t| !WORK_TYPES.iter().any(|(code, _)| code == t)) {
        return Err(StoreError::BadGiven(format!("工作類型「{t}」不認得")));
    }
    let (parent_job, parent_step, parent_run, parent_index) = match &f.parent {
        None => (None, None, None, None),
        Some(x) => (
            Some(x.job),
            Some(apply::sql_int(x.step)?),
            Some(apply::sql_int(x.run)?),
            Some(apply::sql_int(x.index)?),
        ),
    };
    tx.execute(
        "INSERT INTO jobs (version, project, title, fingerprint, state, not_before, moved_from, \
         waiting_since, place, place_since, started, created_at, updated_at, stream, \
         parent_job, parent_step, parent_run, parent_index, purpose, about, risk_why, issue, know, depth, work_type, came_from, sub) \
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?9, ?9, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
        params![
            f.project,
            title,
            f.snapshot.fingerprint,
            p.state,
            f.not_before,
            f.moved_from,
            p.waiting_since,
            p.place.as_str(),
            now,
            p.started,
            stream,
            parent_job,
            parent_step,
            parent_run,
            parent_index,
            f.brief.purpose.as_ref().map(Words::as_str),
            f.brief.about.as_ref().map(Words::as_str),
            f.brief.risk_why.as_ref().map(Words::as_str),
            f.brief.issue,
            f.brief.know,
            f.brief.depth,
            work_type,
            f.brief.came_from,
            sub
        ],
    )?;
    let id = tx.last_insert_rowid();
    // 歷史第一筆一定是「開了」，記成開的人；有沒有馬上開始都一樣。
    let notes: Vec<Note> = std::iter::once(Note::Opened)
        .chain(p.notes.iter().cloned())
        .collect();
    // 新工作沒有舊的執行要收尾。
    let trail = apply::Trail {
        notes: &notes,
        effects: &p.effects,
        close: &[],
    };
    apply::record(tx, id, 1, now, f.by, &trail)?;
    // 截止日另存一張表、同一筆寫：日期不對整件不開。開工作的通道分不出是本人還是編輯器裡的 AI，一律記本人；
    // 原因空著，`job show` 認這個寫「開工作時填的」。
    if let Some(day) = f.brief.due.as_deref() {
        apply::due::put_due(tx, now, id, Some(day), None, apply::look::YOU).map_err(
            |e| match e {
                StoreError::DueRefused { why, .. } => StoreError::BadGiven(why),
                other => other,
            },
        )?;
    }
    Ok(id)
}

/// 開一批子工作，連「開子工作」那筆標做完，同一筆寫入：被砍在任何一刻，子工作要嘛一件都沒有、要嘛全部都在。
/// 照順序：
/// 1. 大工作要停在等這一次執行的子工作；不是回 `Refused`（換了編號 `StaleRun`、結束了 `Finished`）。
///    不能往下走（不在本週或沒按過開始）回 `NotNow`，什麼都不寫：移出本週不換編號，比編號擋不到。
/// 2. 這一批已經開過（同一件、同一次執行已有子工作）：只標那筆做完、回 `Already`。
///    拿掉這一步，第二次開會撞唯一索引回 `Db`（`tests/engine_children.rs` 的「同一筆開兩次」紅）。
/// 3. 每件照開工作同一套算（驗凍結、驗給的資料、開始並連走），去處本週、算按過開始，專案、主線取大工作的（主線不認得就看專案），
///    子專案帶大工作挑過的（名字不在名單上、那件是統籌就不帶）。
///    第 i 件給的資料不對回 `BadGiven("第 i 件：…")`，會跳過核准計畫回 `NoRiskWhy`，整筆丟掉。
fn open_children(
    conn: &mut Connection,
    now: Millis,
    req: &OpenChildren,
) -> Result<Opened, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let parent: Option<(String, Option<String>, String, String, i64)> = tx
        .query_row(
            "SELECT project, stream, state, place, started FROM jobs WHERE id = ?1",
            [req.parent],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let (project, stream, state, place, started) =
        parent.ok_or(StoreError::NoSuchJob(req.parent))?;
    let job: Job = serde_json::from_str(&state).map_err(|e| StoreError::BadState {
        job: req.parent,
        detail: e.to_string(),
    })?;
    let step = match job.status {
        Status::WaitingChildren {
            step,
            run,
            open: false,
        } if run == req.run => step,
        Status::Done | Status::Cancelled => return Err(StoreError::Refused(Refusal::Finished)),
        ref other => {
            return Err(StoreError::Refused(match other.run() {
                Some(current) => Refusal::StaleRun {
                    current,
                    got: req.run,
                },
                None => Refusal::NotNow,
            }));
        }
    };
    if !place::may_go(apply::parse_place(&place)?, started == 1) {
        return Ok(Opened::NotNow);
    }
    let opened: i64 = tx.query_row(
        "SELECT count(*) FROM jobs WHERE parent_job = ?1 AND parent_run = ?2",
        params![req.parent, apply::sql_int(req.run)?],
        |r| r.get(0),
    )?;
    if opened > 0 {
        apply::mark_done(&tx, now, req.effect)?;
        tx.commit()?;
        return Ok(Opened::Already);
    }
    let stream = apply::mainline::inherited(&tx, stream.as_deref())?;
    let mut ids = Vec::with_capacity(req.children.len());
    for (index, child) in req.children.iter().enumerate() {
        let parent = Parent {
            job: req.parent,
            step,
            run: req.run,
            index,
        };
        let stream = stream.as_ref().map(Words::as_str);
        ids.push(open_child(&tx, now, child, parent, &project, stream)?);
    }
    apply::mark_done(&tx, now, req.effect)?;
    tx.commit()?;
    Ok(Opened::Opened(ids))
}

/// 照清單開第 `parent.index` 件子工作：跟開工作同一套算，專案、主線取大工作的，子專案帶大工作挑過的（統籌的那件不帶）。
/// 給的資料不對、會跳過核准計畫的錯補上是第幾件。
fn open_child(
    tx: &Transaction,
    now: Millis,
    child: &NewChild,
    parent: Parent,
    project: &str,
    stream: Option<&str>,
) -> Result<JobId, StoreError> {
    let index = parent.index;
    let nth = |e: StoreError| match e {
        StoreError::BadGiven(d) => StoreError::BadGiven(format!("第 {} 件：{d}", index + 1)),
        StoreError::NoRiskWhy { gate, because, .. } => StoreError::NoRiskWhy {
            gate,
            because,
            child: Some(index + 1),
        },
        other => other,
    };
    let opening = Opening::StartNow;
    let prepared =
        prepare_job(now, &child.snapshot, &child.given, None, opening, false).map_err(nth)?;
    let leads = prepared.table.leads();
    let brief = Brief {
        sub: apply::subproject::inherited(tx, parent.job, project, leads)?,
        ..Brief::default()
    };
    let fields = JobFields {
        project,
        title: child.title.as_str(),
        snapshot: &child.snapshot,
        not_before: None,
        moved_from: None,
        stream,
        parent: Some(parent),
        listed: true,
        // 子工作是巡查開的。
        by: By::Program,
        brief: &brief,
    };
    write_job(tx, now, &fields, &prepared)
}

/// 表名發布過時，開工作用的這份要等於現行版或試用版（照清單開的子工作只准現行版）；不是就回 `NotPublished`，整筆不寫。
/// 表名沒發布過照開、不登記（從沒發布過的表照以前的用法：現讀現凍結）。
/// 拿掉這一步，`tests/table_versions.rs` 的「沒發布的內容不開」會紅。
fn check_published(
    tx: &Transaction,
    name: &str,
    fingerprint: &str,
    child: bool,
) -> Result<(), StoreError> {
    let Some((current, trial)) = table_state(tx, name)? else {
        return Ok(());
    };
    let version = version_of(tx, name, fingerprint)?;
    let ok = version == Some(current) || (!child && version.is_some() && version == trial);
    if ok {
        return Ok(());
    }
    Err(StoreError::NotPublished {
        name: name.to_string(),
        this: version,
        current,
        trial,
    })
}

/// 一個表名現在的（現行版, 試用版）；沒發布過是 `None`。
fn table_state(tx: &Transaction, name: &str) -> Result<Option<(i64, Option<i64>)>, StoreError> {
    Ok(tx
        .query_row(
            "SELECT current, trial FROM tables WHERE name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// 這份內容在這個表名底下是第幾版；沒登記過是 `None`。
fn version_of(tx: &Transaction, name: &str, fingerprint: &str) -> Result<Option<i64>, StoreError> {
    Ok(tx
        .query_row(
            "SELECT version FROM table_versions WHERE name = ?1 AND fingerprint = ?2",
            [name, fingerprint],
            |r| r.get(0),
        )
        .optional()?)
}

/// 記一筆發布紀錄（不刪）。
fn record_publish(
    tx: &Transaction,
    now: Millis,
    (name, version): (&str, i64),
    role: &str,
    why: &Words,
    by: By,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO table_publishes (name, version, role, why, actor, at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![name, version, role, why.as_str(), by.as_str(), now],
    )?;
    Ok(())
}

/// 發布一份步驟表，同一筆寫入：驗凍結 → 存凍結內容（有就不重存）→ 取或發這份內容的號碼 → 照下表改現行、試用並記一筆。
///
/// | 情況 | 結果 |
/// |---|---|
/// | 名字沒登記過 | 不帶 `trial`：成為現行版；帶：不收（`NoCurrent`） |
/// | 跟現行版同一份 | 不帶：`SameAsCurrent`、不記；帶：不收（`TrialIsCurrent`） |
/// | 跟試用版同一份、不帶 | 轉正：現行換成它、試用清空 |
/// | 跟試用版同一份、帶 | `SameAsTrial`、不記 |
/// | 其他、不帶 | 現行換成它；試用版還在就留著 |
/// | 其他、帶 | 試用換成它（舊的試用版紀錄留著） |
///
/// 號碼只在真的要記的時候發：不收、沒記的不佔號。
#[expect(
    clippy::too_many_lines,
    reason = "說明那張表的每一種情況一段，合在一起才對得上那張表"
)]
fn publish_table(
    conn: &mut Connection,
    now: Millis,
    p: &Publish,
    by: By,
) -> Result<Published, StoreError> {
    let snap = &p.snapshot;
    let frozen =
        snapshot::thaw(&snap.fingerprint, snap.body.as_bytes()).map_err(StoreError::BadSnapshot)?;
    let name = frozen.table.name;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing = version_of(&tx, &name, &snap.fingerprint)?;
    let state = table_state(&tx, &name)?;
    let refuse = |why| StoreError::Table {
        name: name.clone(),
        why,
    };
    // 取這份內容的號碼，沒有就發下一號（同時存凍結內容）。
    let ensure = |tx: &Transaction| -> Result<i64, StoreError> {
        if let Some(v) = existing {
            return Ok(v);
        }
        tx.execute(
            "INSERT OR IGNORE INTO snapshots (fingerprint, body, created_at) VALUES (?1, ?2, ?3)",
            params![snap.fingerprint, snap.body.as_bytes(), now],
        )?;
        let next: i64 = tx.query_row(
            "SELECT coalesce(max(version), 0) + 1 FROM table_versions WHERE name = ?1",
            [&name],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO table_versions (name, version, fingerprint, at) VALUES (?1, ?2, ?3, ?4)",
            params![name, next, snap.fingerprint, now],
        )?;
        Ok(next)
    };
    let [role_current, role_trial, _] = super::PUBLISH_ROLES;
    let (version, outcome) = match state {
        None if p.trial => return Err(refuse(TableRefusal::NoCurrent)),
        None => {
            let v = ensure(&tx)?;
            tx.execute(
                "INSERT INTO tables (name, current, trial) VALUES (?1, ?2, NULL)",
                params![name, v],
            )?;
            record_publish(&tx, now, (&name, v), role_current, &p.why, by)?;
            (v, PublishOutcome::Current { replaced: None })
        }
        Some((current, _)) if existing == Some(current) => {
            if p.trial {
                return Err(refuse(TableRefusal::TrialIsCurrent));
            }
            (current, PublishOutcome::SameAsCurrent)
        }
        Some((current, Some(trial))) if existing == Some(trial) => {
            if p.trial {
                (trial, PublishOutcome::SameAsTrial { current })
            } else {
                tx.execute(
                    "UPDATE tables SET current = ?2, trial = NULL WHERE name = ?1",
                    params![name, trial],
                )?;
                record_publish(&tx, now, (&name, trial), role_current, &p.why, by)?;
                (trial, PublishOutcome::Promoted { replaced: current })
            }
        }
        Some((current, trial)) if p.trial => {
            let v = ensure(&tx)?;
            tx.execute(
                "UPDATE tables SET trial = ?2 WHERE name = ?1",
                params![name, v],
            )?;
            record_publish(&tx, now, (&name, v), role_trial, &p.why, by)?;
            (
                v,
                PublishOutcome::Trial {
                    current,
                    replaced: trial,
                },
            )
        }
        Some((current, _)) => {
            let v = ensure(&tx)?;
            tx.execute(
                "UPDATE tables SET current = ?2 WHERE name = ?1",
                params![name, v],
            )?;
            record_publish(&tx, now, (&name, v), role_current, &p.why, by)?;
            (
                v,
                PublishOutcome::Current {
                    replaced: Some(current),
                },
            )
        }
    };
    let upgrade = match outcome {
        PublishOutcome::Current { .. } | PublishOutcome::Promoted { .. } => {
            open_upgrade(&tx, now, &name, version, by)?
        }
        _ => UpgradeOpening::Skipped {
            why: NoUpgrade::NotCurrent,
        },
    };
    tx.commit()?;
    Ok(Published {
        name,
        version,
        outcome,
        upgrade,
    })
}

/// 發布現行版（含試用版轉正）之後，在同一筆寫入裡開一件改版工作，照下面順序判斷開不開：
/// 1. 發布的就是改版用的表（`UPGRADE_TABLE`）：不開（它自己的舊工作照舊版走完）。
/// 2. 沒有「同表名、版號登記過、不是現行版也不是試用版、還沒結束」的工作：不開。沒登記版號的舊工作
///    （發布之前開的）不給 AI 判，要換用 `job switch`。
/// 3. 改版用的表沒發布過：不開，說原因（README 寫怎麼發布它）。
/// 4. 開：專案 foreman、本週並開始；同一張表前一件改版還沒結束就等它（`after`），輪到時目標版已經不是
///    現行版的由 list 那格直接結束。改版用的表開不成工作（開工作的資料對不上）不開、說原因，發布照樣算數。
///    foreman 專案認不出主線時整次發布不算：照發的話，同一份再發一次會被當成沒變，改版工作就永遠不會開。
fn open_upgrade(
    tx: &Transaction,
    now: Millis,
    name: &str,
    to: i64,
    by: By,
) -> Result<UpgradeOpening, StoreError> {
    let skip = |why| Ok(UpgradeOpening::Skipped { why });
    if name == UPGRADE_TABLE {
        return skip(NoUpgrade::IsUpgrade);
    }
    let Some((current, trial)) = table_state(tx, name)? else {
        return skip(NoUpgrade::NotCurrent);
    };
    let mut stmt = tx.prepare(&format!(
        "SELECT v.version, count(*) FROM jobs j \
         JOIN table_versions v ON v.fingerprint = j.fingerprint AND v.name = ?1 \
         WHERE {} AND v.version <> ?2 AND (?3 IS NULL OR v.version <> ?3) \
         GROUP BY v.version ORDER BY v.version",
        super::read::child_open("j.status")
    ))?;
    let groups = stmt
        .query_map(params![name, current, trial], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let old: i64 = groups.iter().map(|(_, n)| n).sum();
    if old == 0 {
        return skip(NoUpgrade::NoOld);
    }
    let table: Option<(String, Vec<u8>)> = tx
        .query_row(
            "SELECT v.fingerprint, s.body FROM tables t \
             JOIN table_versions v ON v.name = t.name AND v.version = t.current \
             JOIN snapshots s ON s.fingerprint = v.fingerprint WHERE t.name = ?1",
            [UPGRADE_TABLE],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((fingerprint, body)) = table else {
        return skip(NoUpgrade::NoUpgradeTable { old });
    };
    let body = String::from_utf8(body).map_err(|e| StoreError::Db(e.to_string()))?;
    let mut after = Vec::new();
    let mut stmt = tx.prepare(&format!(
        "SELECT u.job_id FROM upgrades u JOIN jobs j ON j.id = u.job_id \
         WHERE u.table_name = ?1 AND {} ORDER BY u.job_id",
        super::read::child_open("j.status")
    ))?;
    for id in stmt.query_map([name], |r| r.get::<_, JobId>(0))? {
        after.push(id?);
    }
    let olds: Vec<String> = groups.iter().map(|(v, _)| v.to_string()).collect();
    let new = NewJob {
        project: "foreman".to_string(),
        title: format!("改版：{name} 第 {} 版 → 第 {to} 版", olds.join("、")),
        snapshot: Snapshot { fingerprint, body },
        given: BTreeMap::from([
            ("table".to_string(), Value::Str(name.to_string())),
            ("to".to_string(), Value::Int(to)),
        ]),
        after,
        not_before: None,
        moved_from: None,
        opening: Opening::StartNow,
        stream: None,
        by,
        brief: Brief::default(),
    };
    let job = match insert_job_in(tx, now, &new) {
        Ok(job) => job,
        // 給的資料對不上是在寫之前就驗出來的（`prepare_job`），交易裡還沒寫任何東西。
        Err(StoreError::BadGiven(detail)) => {
            return skip(NoUpgrade::BadUpgradeTable { old, detail });
        }
        // 其他錯（例如存的改版用的表凍結內容壞了）整筆退、這次發布也不算：刻意大聲失敗，
        // 重發一次改版用的表（它自己發布不開改版工作）就恢復。
        Err(e) => return Err(e),
    };
    tx.execute(
        "INSERT INTO upgrades (job_id, table_name, to_version, at) VALUES (?1, ?2, ?3, ?4)",
        params![job, name, to, now],
    )?;
    Ok(UpgradeOpening::Opened { job, old })
}

/// 取消試用：清掉試用並記一筆。沒有試用版（含表名沒發布過）回 `NoTrial`。
fn drop_trial(
    conn: &mut Connection,
    now: Millis,
    d: &DropTrial,
    by: By,
) -> Result<Dropped, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some((current, Some(trial))) = table_state(&tx, &d.name)? else {
        return Err(StoreError::Table {
            name: d.name.clone(),
            why: TableRefusal::NoTrial,
        });
    };
    tx.execute("UPDATE tables SET trial = NULL WHERE name = ?1", [&d.name])?;
    let [_, _, role_drop] = super::PUBLISH_ROLES;
    record_publish(&tx, now, (&d.name, trial), role_drop, &d.why, by)?;
    tx.commit()?;
    Ok(Dropped {
        name: d.name.clone(),
        dropped: trial,
        current,
    })
}

/// 設、清一個專案的產出放哪：同一筆交易先讀原本的再寫，回原本設的。`dir` 是 `None` 刪掉那一列。
fn set_outputs(
    conn: &mut Connection,
    now: Millis,
    project: &str,
    dir: Option<&str>,
) -> Result<Option<String>, StoreError> {
    let tx = conn.transaction()?;
    let sql = "SELECT dir FROM project_outputs WHERE project = ?1";
    let was: Option<String> = tx.query_row(sql, [project], |r| r.get(0)).optional()?;
    match dir {
        Some(dir) => tx.execute(
            "INSERT INTO project_outputs (project, dir, at) VALUES (?1, ?2, ?3) \
             ON CONFLICT (project) DO UPDATE SET dir = ?2, at = ?3",
            params![project, dir, now],
        )?,
        None => tx.execute("DELETE FROM project_outputs WHERE project = ?1", [project])?,
    };
    tx.commit()?;
    Ok(was)
}

/// 改一件工作記的產出資料夾：同一筆交易裡先看記的還是 `m.from`、沒有還沒結束的執行，才改。
/// 執行開始與放檔的結果都是這條寫入的執行緒排隊寫的，所以判完到改完之間不會冒出一次新的執行；
/// 巡查放檔在結果送進來（那次執行結束）之前，所以放到一半也算還沒結束。拿掉執行那道，
/// tests/outputs_move.rs「正在跑的不搬」那支會紅。
fn move_outputs(
    conn: &mut Connection,
    now: Millis,
    m: &super::OutputsMove,
) -> Result<super::OutputsMoved, StoreError> {
    use super::OutputsMoved;
    let tx = conn.transaction()?;
    let sql = "SELECT dir FROM outputs WHERE job_id = ?1";
    let dir: Option<String> = tx.query_row(sql, [m.job], |r| r.get(0)).optional()?;
    if dir.as_deref() != Some(m.from.as_str()) {
        return Ok(OutputsMoved::Changed { now: dir });
    }
    let sql = "SELECT count(*) FROM runs WHERE job_id = ?1 AND ended_at IS NULL";
    let running: i64 = tx.query_row(sql, [m.job], |r| r.get(0))?;
    if running > 0 {
        return Ok(OutputsMoved::Running);
    }
    tx.execute(
        "UPDATE outputs SET dir = ?2, was = ?3, at = ?4 WHERE job_id = ?1",
        params![m.job, m.to, m.was, now],
    )?;
    tx.commit()?;
    Ok(OutputsMoved::Done)
}

/// 登記專案：同名的整列換掉，記下登記的時間。登記的內容有一欄變了就清掉查過的結果（那是查舊的那份得到的）；
/// 都沒變就留著，重複登記不用重查；只改了哪些算畫面、教訓檔、PR 標題的格式、換檔時不用等的程式、一定要本人按合併的檔也留著（跟跑不跑得起來無關）。比跟寫在同一句裡（`SET` 右邊讀到的是改之前的值）。
/// 拿掉 tests/project_check.rs「改了登記就要重查」會紅。
/// 一定要本人按合併的檔會變少（`only_you::lost`）、又不是本人下的（`person`）就不收、什麼都不寫。查跟寫在同一筆交易：
/// 分開的話，中間別人剛加的那幾項會被默默蓋掉。拿掉 tests/cli_project.rs 與 tests/inbox_who.rs 會紅。
/// 落後主分支照合（`merge_behind`）同一套：原本關、這次要開，又不是本人 → 不收。換了 repo 又不是本人就寫成關，
/// 不然 AI 把專案指到別的 repo，開關會跟著帶過去；本人換位置同時打開照收。拿掉 tests/cli_project.rs 會紅。
fn set_project(
    conn: &mut Connection,
    now: Millis,
    p: &Project,
    person: bool,
) -> Result<(), StoreError> {
    let mark: i32 = conn.pragma_query_value(None, "application_id", |r| r.get(0))?;
    if mark == crate::cmd_stage::STAGE_ID {
        crate::cmd_stage::practice_only(p).map_err(StoreError::Inbox)?;
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let all = super::read::projects_in(&tx)?;
    // 打開落後主分支照合是放寬合併的把關（不併主分支就合）：原本關、或還沒登記，這次要打開，只收本人。
    let was_behind = all.iter().any(|o| o.name == p.name && o.merge_behind);
    if !person && p.merge_behind && !was_behind {
        return Err(StoreError::Inbox(format!(
            "{}打開之後主分支往前走也不重等檢查，只收使用者本人在自己的終端機下（--merge-behind）。",
            crate::who::REFUSED
        )));
    }
    let lost = only_you::lost(&all, p);
    if !person && !lost.is_empty() {
        return Err(StoreError::Inbox(format!(
            "{}這樣登記之後，改到 {} 就不會等使用者按〔合併〕了。清單改短、換到別的 repo（只用本機的專案換資料夾、接上遠端也算）只收使用者本人：請他在自己的終端機下這個指令。",
            crate::who::REFUSED,
            lost.join("、")
        )));
    }
    // 不用等人按〔開始〕的設定只跟著同一個 repo：小修從遠端抓、往遠端推，只比位置的話，換掉遠端就能讓它在別的 repo 開工。
    // 算自己的工具（〔工具自己合〕管得到）同理，而且刻意沒有指令加回去：真的搬了要另開一件。
    const SAME_REPO: &str = "path IS excluded.path AND remote IS excluded.remote";
    const SAME: &str = "path IS excluded.path AND remote IS excluded.remote AND branch IS excluded.branch \
         AND checks IS excluded.checks AND pick IS excluded.pick";
    tx.execute(
        &format!(
            "INSERT INTO projects (name, path, remote, branch, checks, pick, ui_paths, lessons, pr_title, keep_running, only_you, merge_behind, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) \
             ON CONFLICT(name) DO UPDATE SET \
               check_state = CASE WHEN {SAME} THEN check_state END, \
               check_found = CASE WHEN {SAME} THEN check_found END, \
               check_at = CASE WHEN {SAME} THEN check_at END, \
               auto_start = CASE WHEN {SAME_REPO} THEN auto_start ELSE 0 END, \
               own_tool = CASE WHEN {SAME_REPO} THEN own_tool ELSE 0 END, \
               merge_behind = CASE WHEN {SAME_REPO} OR ?14 THEN excluded.merge_behind ELSE 0 END, \
               path = excluded.path, remote = excluded.remote, branch = excluded.branch, \
               checks = excluded.checks, pick = excluded.pick, ui_paths = excluded.ui_paths, \
               lessons = excluded.lessons, pr_title = excluded.pr_title, \
               keep_running = excluded.keep_running, only_you = excluded.only_you, updated_at = excluded.updated_at"
        ),
        rusqlite::params![
            p.name,
            p.path,
            p.remote,
            p.branch,
            p.checks,
            pick_text(p)?,
            list_text(&p.ui_paths)?,
            p.lessons,
            p.pr_title,
            list_text(&p.keep_running)?,
            list_text(&p.only_you)?,
            p.merge_behind,
            now,
            person
        ],
    )?;
    tx.commit()?;
    Ok(())
}

/// 一串路徑存進資料檔的寫法；沒登記是空的。
fn list_text(list: &Option<Vec<String>>) -> Result<Option<String>, StoreError> {
    (list.as_ref())
        .map(|v| serde_json::to_string(v).map_err(apply::json_error))
        .transpose()
}

/// 「先跑哪幾種」存進資料檔的寫法；沒登記是空的。比登記有沒有變也用它。
pub(super) fn pick_text(p: &Project) -> Result<Option<String>, StoreError> {
    (p.pick.as_ref())
        .map(|v| serde_json::to_string(v).map_err(apply::json_error))
        .transpose()
}
