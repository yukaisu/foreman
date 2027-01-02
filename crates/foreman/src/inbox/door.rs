//! 指令那一側：拿得到寫入權就自己寫（跟以前一樣）；拿不到（控制程式開著）就把要求從通道交給控制程式寫。
//!
//! 對外幾個方法跟 `Handle` 同名同回傳，呼叫的一方挑字的程式不用分兩份。順序：
//! - 開的時候不試連（試連會讓控制程式多收一條空連線），每次送要求才連。
//! - 連不上（控制程式還沒開好通道、或只剩被砍掉時留下的舊連接口）：回當初拿不到寫入權的那個 `Locked`
//!   （結束碼 3），這時確定沒送出。
//! - 送出之後才斷、10 秒沒回、或回的一行讀不懂（舊版控制程式回的長相不同，它可能已經寫了）：
//!   回 `NoReply`（結束碼 4），不知道寫了沒。
//! - 回「不收」：`Inbox(原因)`（結束碼 2），確定沒寫。
//!
//! 每個寫入方法（含 `send_note`）先認是誰下的（`gate`，見 `who`）：工作裡的 AI 下的一律不收，核准這類只收你本人
//! （例外：改版工作停在「先看 AI 怎麼判」那關的核准、退回，編輯器裡的 AI 也收）。
//! 不收時兩條路都還沒走，回 `Inbox(不收：…)`。
//!
//! 刻意不處理：不重試、不重送（重送 `job new` 會開出第二件；帶版本號的由人重下，寫過了會被擋成舊的）。

use super::serve::sock_path;
use super::wire::{
    self, Ask, AskWaiting, LIMIT, LoanAsk, LoanReply, NewAsk, NoteAsk, PressAsk, Reply, Request,
    Waiting,
};
use crate::store::notes::NoteDone;
use crate::store::sorted::{SortDone, SortLine, SortWrite};
use crate::store::talks::TalkWrite;
use crate::store::writer::{Clock, Writer};
use crate::store::{
    AccountWrite, Act, Applied, BlockDone, BlockWrite, BriefAct, By, ChoreDrop, ChoreDropped,
    DropTrial, Dropped, DueAct, DueSet, EditAct, JobId, LookAct, MainlineDone, MainlineSet,
    MoveAct, NewJob, OutputsMove, OutputsMoved, PickAct, PreventAct, PreventDone, Project, Publish,
    Published, RearrangeAct, SeenWrite, SettleAct, Settled, SettledDone, SettledLine, SettledWrite,
    StoreError, SubprojectDone, SubprojectSet, SwitchAct, SwitchBack, TakeBackAct, TookBack,
    UndoAct, Words,
};
use crate::typed;
use crate::web::pair::PairCode;
use crate::who::{self, Kind};
use foreman_core::decide::{Event, Refusal};
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 送出、等回覆各自最多等多久（每次讀寫的上限，不是整個要求的總時限）。一筆寫入只要幾毫秒，20 件同時送也遠不到。
/// 什麼時候放開：控制程式那邊一筆寫入常常要好幾秒（看它印的「一輪最長」）。
const WAIT: Duration = Duration::from_secs(10);

/// 問等什麼最多等多久（每次讀寫）。只是讀的指令多一句說明，控制程式卡住時不讓它拖住；它回這個只讀記憶體，
/// 幾毫秒。機器忙到常常超過、指令因此寫回「正在做」時放寬。
const ASK_WAIT: Duration = Duration::from_secs(2);

/// 寫入要走哪條路。
pub enum Door {
    /// 自己拿到寫入權。丟掉時放掉。
    Own(Writer),
    /// 有別支程式拿著寫入權：送給通道；連不上時回 `locked`。
    Daemon { sock: PathBuf, locked: StoreError },
}

impl Door {
    /// 先試著拿寫入權；拿不到才改走通道。其他錯照回。
    /// 拿之前先認：工作裡的 AI 下的寫入一律不收（每一欄都不收它），連寫入權都不拿——拿了會建出新資料檔、
    /// 把舊結構的資料檔升級。拿掉這道 `tests/cli_job.rs`、`tests/cli_project.rs` 斷言資料檔不在那兩處紅。
    /// 擋不到：`job new`、`project set` 在這之前先建好放資料檔的資料夾，被擋時資料夾可能已經建了（空的）。
    pub fn open(db: &Path, clock: Clock) -> Result<Door, StoreError> {
        who::allowed(Kind::Open, &who::me()).map_err(StoreError::Inbox)?;
        match Writer::open(db, clock) {
            Ok(w) => Ok(Door::Own(w)),
            Err(locked @ StoreError::Locked { .. }) => Ok(Door::Daemon {
                sock: sock_path(db),
                locked,
            }),
            Err(e) => Err(e),
        }
    }

    /// 資料檔一定要已經在：路徑打錯不建出空檔。只有會開新資料檔的指令（`job new`、`project set`、`mainline set`、
    /// `table publish`）用 `open`；改既有工作、不先讀的指令（`job switch`、`job switch-back`、`upgrade pick`、
    /// `upgrade undo`）用這支。拿掉這個檢查 `tests/cli_job.rs` 打錯路徑那支會紅。
    pub fn open_existing(db: &Path, clock: Clock) -> Result<Door, StoreError> {
        if !db.exists() {
            return Err(StoreError::Missing(db.to_path_buf()));
        }
        Door::open(db, clock)
    }

    /// 寫之前先認是誰下的（`who`）：照 `Ask::kind` 歸欄，不收回 `Inbox(不收：…)`（結束碼 2），兩條路都還沒寫。
    /// 控制程式那頭收到時會再判一次（`serve`），那才是真的擋；這裡先判，訊息早、好讀，控制程式沒開時也擋得到。
    /// `only_you`：要看工作現況的那幾種（`Column::with`）是不是只收你本人；不知道（`None`）當是。
    /// 收的話回是不是編輯器裡的 AI 下的：自己寫的那條路要一起記。
    fn gate(&self, ask: &Ask, only_you: Option<bool>) -> Result<bool, StoreError> {
        let kind = ask.kind().with(only_you.unwrap_or(true));
        let me = who::me();
        who::allowed(kind, &me).map_err(StoreError::Inbox)?;
        Ok(me.is_editor())
    }

    pub fn open_job(&self, new: NewJob) -> Result<JobId, StoreError> {
        self.open_job_under(new, None)
    }

    /// 同上，`under` 有值時加在那件統籌工作底下。
    pub fn open_job_under(&self, new: NewJob, under: Option<JobId>) -> Result<JobId, StoreError> {
        let ask = Ask::OpenJob(Box::new(NewAsk::from_job(new.clone(), under)));
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().open_job_under(new, under),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    pub fn move_job(&self, act: MoveAct) -> Result<Applied, StoreError> {
        let seen = act.actor.seen();
        let job = act.job;
        let ask = Ask::Move {
            job,
            mv: act.mv.clone(),
            seen: seen.unwrap_or_default(),
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().move_job(act),
            Door::Daemon { .. } => {
                human(seen)?;
                self.ask(Some(job), ask)
            }
        }
    }

    /// 通道只收人會送的事件；其他（只有程式自己會送的）回 `Refused(NotNow)`，指令不會這樣叫，防呆。
    /// 改完成條件不知道鎖了沒、核准與退回不知道停在哪，都當只收你本人；知道的用 `apply_criteria`、`apply_at_gate`。
    pub fn apply(&self, act: Act) -> Result<Applied, StoreError> {
        self.apply_as(act, None)
    }

    /// 改完成條件：`locked` 是下指令前讀到那件工作的條件鎖了沒。讀完到寫入之間被鎖住的話，
    /// 版本號已經變了，寫入照現在的規則被擋成舊的。
    pub fn apply_criteria(&self, act: Act, locked: bool) -> Result<Applied, StoreError> {
        self.apply_as(act, Some(locked))
    }

    /// 核准、退回：`look` 是下指令前讀到那件是不是改版工作、停在「先看 AI 怎麼判」那關
    /// （`Reader::at_upgrade_look`）。讀完到寫入之間換了地方的話，版本號已經變了，寫入被擋成舊的。
    pub fn apply_at_gate(&self, act: Act, look: bool) -> Result<Applied, StoreError> {
        self.apply_as(act, Some(!look))
    }

    fn apply_as(&self, mut act: Act, only_you: Option<bool>) -> Result<Applied, StoreError> {
        let job = act.job;
        let seen = act.actor.seen();
        // 列滿、不寫 `_ =>`：多一種事件這裡編不過，逼人決定它要不要過通道。
        let ask = match act.event.clone() {
            Event::Approve { run } => Ask::Approve {
                job,
                run,
                seen: seen.unwrap_or_default(),
            },
            Event::Reject { run, note } => Ask::Reject {
                job,
                run,
                note,
                seen: seen.unwrap_or_default(),
            },
            Event::Retry { run } => Ask::Retry {
                job,
                run,
                seen: seen.unwrap_or_default(),
            },
            Event::SendBack { run, note } => Ask::SendBack {
                job,
                run,
                note,
                seen: seen.unwrap_or_default(),
            },
            Event::GiveFact { run, fact, value } => Ask::Give {
                job,
                run,
                fact,
                value,
                seen: seen.unwrap_or_default(),
            },
            Event::SetCriteria { items, why } => Ask::SetCriteria {
                job,
                items,
                why,
                seen: seen.unwrap_or_default(),
            },
            Event::Start
            | Event::Next
            | Event::Passed { .. }
            | Event::Failed { .. }
            | Event::Broken { .. }
            | Event::Unmerged { .. }
            | Event::Conflicted { .. }
            | Event::ChildrenDone { .. }
            | Event::Cancel
            | Event::Halt
            | Event::Lost { .. }
            | Event::QuotaHit { .. }
            | Event::Asked { .. }
            | Event::Answered { .. }
            | Event::Wake { .. }
            | Event::WakeDone { .. }
            // 跳過合併後的格子只收網頁按的，不走指令通道（`store/apply.rs`）。
            | Event::SkipAfterMerge { .. }
            // 照查到的答案動手只有巡查會送（`store/checkup.rs` 的 `act`），不走指令通道。
            | Event::Recover { .. }
            // 看到卡住只有巡查會送（`store/stall.rs` 的 `act`），不走指令通道。
            | Event::Stalled { .. }
            // 交還只由交還那筆交易自己送（`store/loan.rs`），不走指令通道。
            | Event::HandBack { .. }
            // 改選只由網頁〔確定改選〕那筆交易自己送（`store/apply.rs` 的 `repick`），不走指令通道。
            | Event::Redo { .. }
            // 程式自己退回只由判斷它的那筆交易自己送（`store/grant.rs` 的 `return_by_through`），不走指令通道。
            | Event::AutoReturn { .. }
            | Event::AfterCancelled { .. } => return Err(StoreError::Refused(Refusal::NotNow)),
        };
        act.editor = self.gate(&ask, only_you)?;
        match self {
            Door::Own(w) => w.handle().apply(act),
            Door::Daemon { .. } => {
                human(seen)?;
                self.ask(Some(job), ask)
            }
        }
    }

    pub fn edit_job(&self, mut act: EditAct) -> Result<Applied, StoreError> {
        let seen = act.actor.seen();
        let job = act.job;
        let ask = Ask::Edit {
            job,
            edit: act.edit.clone(),
            why: act.why.clone(),
            seen: seen.unwrap_or_default(),
        };
        act.editor = self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().edit_job(act),
            Door::Daemon { .. } => {
                human(seen)?;
                self.ask(Some(job), ask)
            }
        }
    }

    /// 發布步驟表。走通道時一律記成指令（`serve::to_store`），`by` 只在自己寫時用。
    pub fn publish_table(&self, p: Publish, by: By) -> Result<Published, StoreError> {
        let ask = Ask::PublishTable(p.clone());
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().publish_table(p, by),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 取消試用。走通道時一律記成指令。
    pub fn drop_trial(&self, d: DropTrial, by: By) -> Result<Dropped, StoreError> {
        let ask = Ask::DropTrial(d.clone());
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().drop_trial(d, by),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 換版。走通道時一律記成指令。
    pub fn switch_table(&self, act: SwitchAct) -> Result<Applied, StoreError> {
        let ask = Ask::SwitchTable {
            job: act.job,
            to: act.to,
            how: act.how.clone(),
            why: act.why.clone(),
            seen: act.seen,
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().switch_table(act),
            Door::Daemon { .. } => self.ask(Some(act.job), ask),
        }
    }

    /// 換回。走通道時一律記成指令。
    pub fn switch_back(&self, act: SwitchBack) -> Result<Applied, StoreError> {
        let ask = Ask::SwitchBack {
            job: act.job,
            why: act.why.clone(),
            seen: act.seen,
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().switch_back(act),
            Door::Daemon { .. } => self.ask(Some(act.job), ask),
        }
    }

    /// 改安排：從統籌工作底下拿出來、改要等誰。走通道時一律記成指令。
    pub fn rearrange(&self, mut act: RearrangeAct) -> Result<Applied, StoreError> {
        let ask = Ask::Rearrange {
            job: act.job,
            how: act.how.clone(),
            why: act.why.clone(),
            seen: act.seen,
        };
        act.editor = self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().rearrange(act),
            Door::Daemon { .. } => self.ask(Some(act.job), ask),
        }
    }

    /// 標上、拿掉「計畫要使用者本人看」。走通道時一律記成指令。
    pub fn look(&self, mut act: LookAct) -> Result<Applied, StoreError> {
        let seen = act.actor.seen();
        let job = act.job;
        let ask = Ask::HoldPlan {
            job,
            on: act.on,
            why: act.why.clone(),
            seen: seen.unwrap_or_default(),
        };
        act.editor = self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().look(act),
            Door::Daemon { .. } => {
                human(seen)?;
                self.ask(Some(job), ask)
            }
        }
    }

    /// 換掉目標、說明。走通道時一律記成指令。
    pub fn edit_brief(&self, mut act: BriefAct) -> Result<Applied, StoreError> {
        let seen = act.actor.seen();
        let job = act.job;
        let ask = Ask::EditBrief {
            job,
            purpose: act.purpose.clone(),
            about: act.about.clone(),
            clash: act.clash.clone(),
            why: act.why.clone(),
            seen: seen.unwrap_or_default(),
        };
        act.editor = self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().edit_brief(act),
            Door::Daemon { .. } => {
                human(seen)?;
                self.ask(Some(job), ask)
            }
        }
    }

    /// 改截止日（`store/due.rs`）。是不是編輯器裡的 AI 下的由這裡認，記進 `dues.who`。
    pub fn set_due(&self, mut act: DueAct) -> Result<DueSet, StoreError> {
        let ask = Ask::SetDue {
            job: act.job,
            due: act.due.clone(),
            why: act.why.clone(),
            seen: act.seen,
        };
        act.editor = self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().set_due(act),
            Door::Daemon { .. } => self.ask(Some(act.job), ask),
        }
    }

    /// 改版工作拿不準的那件選做法。走通道時一律記成指令。
    pub fn pick_upgrade(&self, mut act: PickAct) -> Result<Applied, StoreError> {
        let ask = Ask::PickUpgrade {
            upgrade: act.upgrade,
            job: act.job,
            choice: act.choice.clone(),
            seen: act.seen,
        };
        act.editor = self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().pick_upgrade(act),
            Door::Daemon { .. } => self.ask(Some(act.upgrade), ask),
        }
    }

    /// 改版工作換過的那件換回去。走通道時一律記成指令。
    pub fn undo_upgrade(&self, act: UndoAct) -> Result<Applied, StoreError> {
        let ask = Ask::UndoUpgrade {
            upgrade: act.upgrade,
            job: act.job,
            why: act.why.clone(),
            seen: act.seen,
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().undo_upgrade(act),
            Door::Daemon { .. } => self.ask(Some(act.job), ask),
        }
    }

    /// 登記專案（同名的整列換掉）。一定要本人按合併的檔，編輯器裡的 AI 只能加。
    pub fn set_project(&self, p: Project) -> Result<(), StoreError> {
        let ask = Ask::SetProject(p.clone());
        let editor = self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().set_project_as(p, By::Cli, !editor),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 登記一條主線：沒有就建，有就加。
    pub fn set_mainline(&self, act: MainlineSet) -> Result<MainlineDone, StoreError> {
        let ask = Ask::SetMainline(act.clone());
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().set_mainline(act),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 登記一個子專案：沒有就建，有就加。
    pub fn set_subproject(&self, act: SubprojectSet) -> Result<SubprojectDone, StoreError> {
        let ask = Ask::SetSubproject(act.clone());
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().set_subproject(act),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 專案自動開的小修改回要等你按〔開始〕；沒登記過的專案回 `false`。
    pub fn auto_start_off(&self, project: &str) -> Result<bool, StoreError> {
        let ask = Ask::AutoStartOff {
            project: project.to_string(),
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().auto_start_off(project),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 設、清一個專案的產出放哪（`dir` 是 `None` 清掉）；回原本設的。
    pub fn project_outputs(
        &self,
        project: &str,
        dir: Option<&str>,
    ) -> Result<Option<String>, StoreError> {
        let ask = Ask::ProjectOutputs {
            project: project.to_string(),
            dir: dir.map(str::to_string),
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().project_outputs(project, dir),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 改一件工作記的產出資料夾（`foreman outputs move|back`）；回改了沒。
    pub fn move_outputs(&self, m: OutputsMove) -> Result<OutputsMoved, StoreError> {
        let ask = Ask::OutputsMove(m.clone());
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().move_outputs(m),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 打開網頁按鈕、取一組配對碼。碼只放在控制程式的記憶體裡，所以控制程式沒開（自己拿到寫入權）時回 `None`。
    pub fn web_pair(&self) -> Result<Option<PairCode>, StoreError> {
        self.gate(&Ask::WebPair, None)?;
        match self {
            Door::Own(_) => Ok(None),
            Door::Daemon { .. } => self.ask(None, Ask::WebPair).map(Some),
        }
    }

    /// 同 `web_pair`，但只向帶測試環境記號的控制程式要（`Ask::WebPairStage`）：通道接到別的控制程式就被拒。
    pub fn web_pair_stage(&self) -> Result<Option<PairCode>, StoreError> {
        self.gate(&Ask::WebPairStage, None)?;
        match self {
            Door::Own(_) => Ok(None),
            Door::Daemon { .. } => self.ask(None, Ask::WebPairStage).map(Some),
        }
    }

    /// 關掉網頁按鈕、配過的全部作廢；回作廢幾個。
    pub fn web_off(&self) -> Result<usize, StoreError> {
        self.gate(&Ask::WebOff, None)?;
        match self {
            Door::Own(w) => w.handle().web_off(),
            Door::Daemon { .. } => self.ask(None, Ask::WebOff),
        }
    }

    /// 放開一個停著的帳號（撞額度停的）；回它原本有沒有停著。
    pub fn release_account(&self, account: &str) -> Result<bool, StoreError> {
        let ask = Ask::ReleaseAccount {
            account: account.to_string(),
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w
                .handle()
                .account(AccountWrite::Release {
                    account: account.to_string(),
                    by: By::Cli,
                })
                .map(|hit| !hit.is_empty()),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 登記一件剩下的事處理了。走通道時一律記成指令。
    pub fn settle(&self, act: SettleAct) -> Result<Settled, StoreError> {
        let ask = Ask::Settle {
            item: act.item,
            how: act.how.clone(),
            said: act.said.clone(),
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().settle(act),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 把處理過的一件拿回來。走通道時一律記成指令。
    pub fn take_back(&self, act: TakeBackAct) -> Result<TookBack, StoreError> {
        let ask = Ask::TakeBack {
            item: act.item,
            why: act.why.clone(),
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().take_back(act),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 從小事清單拿掉一件。誰拿的用認出來的，呼叫的一方不能自己說。
    pub fn small_drop(&self, chore: i64, why: Words) -> Result<ChoreDropped, StoreError> {
        let ask = Ask::SmallDrop {
            chore,
            why: why.clone(),
        };
        let editor = self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().drop_chore(ChoreDrop { chore, why, editor }),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 把一件剩下的事拿出來，或記下一塊談到哪。
    pub fn block(&self, w: BlockWrite) -> Result<BlockDone, StoreError> {
        let ask = Ask::Block(w.clone());
        self.gate(&ask, None)?;
        match self {
            Door::Own(own) => own.handle().block(w),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 對「避免再犯」做一件事。走通道時一律記成指令；是不是編輯器裡的 AI 由收的一方認。
    pub fn prevent(&self, act: PreventAct) -> Result<PreventDone, StoreError> {
        let ask = Ask::Prevent {
            what: act.what.clone(),
            said: act.said.clone(),
        };
        let editor = self.gate(&ask, None)?;
        match self {
            Door::Own(w) => w.handle().prevent(PreventAct { editor, ..act }),
            Door::Daemon { .. } => self.ask(None, ask),
        }
    }

    /// 對記下的事做一件事（劃掉、記成開成哪件）。走通道時一律記成指令（`By::Cli`）。
    pub fn note(&self, ask: NoteAsk) -> Result<NoteDone, StoreError> {
        let wire = Ask::Note(ask.clone());
        self.gate(&wire, None)?;
        match self {
            Door::Own(own) => own.handle().note(ask.write(By::Cli)),
            Door::Daemon { .. } => self.ask(None, wire),
        }
    }

    /// 存一件工作在編輯器裡談到哪，回第幾份。
    pub fn job_talk(&self, w: TalkWrite) -> Result<i64, StoreError> {
        let ask = Ask::JobTalk {
            job: w.job,
            note: w.note.clone(),
            seen: w.seen,
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(own) => own.handle().job_talk(w),
            Door::Daemon { .. } => self.ask(Some(w.job), ask),
        }
    }

    /// 記下第幾版結論給使用者看過了。
    pub fn conclusion_seen(&self, w: SeenWrite) -> Result<(), StoreError> {
        let ask = Ask::ConclusionSeen {
            job: w.job,
            n: w.n,
            said: w.said.clone(),
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(own) => own.handle().conclusion_seen(w),
            Door::Daemon { .. } => self.ask(Some(w.job), ask),
        }
    }

    /// 把使用者說過的話分類。他在編輯器打過什麼由寫的那一方自己讀：控制程式開著時不信這裡說的。
    pub fn sort_said(&self, job: JobId, lines: Vec<SortLine>) -> Result<SortDone, StoreError> {
        let ask = Ask::Sorted {
            job,
            lines: lines.clone(),
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(own) => {
                let talk = typed::read(typed::my_talk().as_deref());
                own.handle().sort_said(SortWrite { job, lines, talk })
            }
            Door::Daemon { .. } => self.ask(Some(job), ask),
        }
    }

    /// 交代談定的事去了哪裡。
    pub fn settle_to(
        &self,
        job: JobId,
        lines: Vec<SettledLine>,
    ) -> Result<SettledDone, StoreError> {
        let ask = Ask::SettledTo {
            job,
            lines: lines.clone(),
        };
        self.gate(&ask, None)?;
        match self {
            Door::Own(own) => own.handle().settle_to(SettledWrite { job, lines }),
            Door::Daemon { .. } => self.ask(Some(job), ask),
        }
    }

    /// 替使用者按（`inbox/spoken.rs`）。控制程式開著時交給它，在哪段對話、像不像背景由它從這支程式的環境認；
    /// 沒開時照自己的環境核對同一套，那時不知道舊看板在哪。回按完第幾版。
    pub fn press(&self, db: &Path, ask: PressAsk) -> Result<i64, StoreError> {
        let wire = Ask::Press(ask.clone());
        self.gate(&wire, None)?;
        match self {
            Door::Own(own) => {
                let talk = typed::my_talk();
                let config = crate::worker::editor::config_dir(None);
                let from = super::spoken::From {
                    talk: talk.as_deref(),
                    background: typed::env_background(&|name| std::env::var_os(name)),
                    board: None,
                    config: config.as_deref(),
                };
                let gate = crate::worker::gate::Gate::new(true);
                let now = crate::cmd_job::now();
                super::spoken::press(db, &own.handle(), &gate, &from, &ask, now)
            }
            Door::Daemon { .. } => self.ask(Some(ask.job), wire),
        }
    }

    /// 拿程式到編輯器改、交還、不改了（`inbox/loan.rs`）。控制程式開著時交給它，在哪段對話、像不像背景由它從這支程式的環境認；
    /// 沒開時照自己的環境判同一套。
    pub fn loan(&self, db: &Path, ask: LoanAsk) -> Result<LoanReply, StoreError> {
        let wire = Ask::Loan(ask.clone());
        self.gate(&wire, None)?;
        match self {
            Door::Own(own) => {
                let me = who::me();
                let talk = typed::my_talk();
                let config = crate::worker::editor::config_dir(None);
                let from = super::loan::From {
                    asker: &me,
                    talk: talk.as_deref(),
                    background: typed::env_background(&|name| std::env::var_os(name)),
                    config: config.as_deref(),
                };
                super::loan::loan(&own.handle(), db, &from, &ask)
            }
            Door::Daemon { .. } => self.ask(Some(ask.job()), wire),
        }
    }

    /// 送一個要求、等一行回覆。只在 `Daemon` 時叫。
    fn ask<T: DeserializeOwned>(&self, job: Option<JobId>, ask: Ask) -> Result<T, StoreError> {
        let Door::Daemon { sock, locked } = self else {
            return Err(StoreError::Closed);
        };
        let Some(line) = wire::line(&Request::new(ask)) else {
            return Err(StoreError::Inbox("要求轉不成一行字".to_string()));
        };
        if line.len() > LIMIT + 1 {
            return Err(StoreError::Inbox(
                "要求超過 16 MiB（步驟表連提示詞太大），控制程式開著時送不進去".to_string(),
            ));
        }
        let buf = match exchange(sock, &line, WAIT) {
            Ok(buf) => buf,
            Err(Exchange::NoConnect) => return Err(locked.clone()),
            Err(Exchange::NoReply) => return Err(StoreError::NoReply { job }),
        };
        let no_reply = StoreError::NoReply { job };
        match serde_json::from_slice::<Reply<T>>(&buf) {
            Ok(Reply::Ok(v)) => Ok(v),
            Ok(Reply::Err(e)) => Err(e),
            Ok(Reply::Refused(why)) => Err(StoreError::Inbox(why)),
            Err(_) => Err(no_reply),
        }
    }
}

/// 送一行、讀一行時沒拿到回覆的兩種。
enum Exchange {
    /// 連不上：確定沒送出。
    NoConnect,
    /// 送了之後斷了、逾時：不知道收到沒有。
    NoReply,
}

/// 連上通道、送一行、讀回一行（含換行）。`wait` 是每次讀寫最多等多久。
fn exchange(sock: &Path, line: &[u8], wait: Duration) -> Result<Vec<u8>, Exchange> {
    let Ok(mut stream) = UnixStream::connect(sock) else {
        return Err(Exchange::NoConnect);
    };
    let ready = stream
        .set_read_timeout(Some(wait))
        .and_then(|()| stream.set_write_timeout(Some(wait)))
        .and_then(|()| stream.write_all(line));
    if ready.is_err() {
        return Err(Exchange::NoReply);
    }
    let mut buf = Vec::new();
    let limit = u64::try_from(LIMIT).unwrap_or(u64::MAX) + 1;
    let read = BufReader::new((&stream).take(limit)).read_until(b'\n', &mut buf);
    if read.is_err() || buf.last() != Some(&b'\n') {
        return Err(Exchange::NoReply);
    }
    Ok(buf)
}

/// 試跑結果交給開著的控制程式之後怎樣了。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteSent {
    /// 寫進去了。
    Written,
    /// 控制程式沒開（連不上通道）：沒寫。
    NoDaemon,
    /// 送了、沒等到讀得懂的回覆，或控制程式回了不收、出錯（例如比這一版舊、還不認得試跑結果）：原因給人看。
    NotWritten(String),
}

/// 試跑結果交給開著的控制程式寫（`wire::UpgradeNote`；`Some(原文)` 開、`None` 收「換新版沒換成」那則提醒）。
/// **完全不開資料檔**：試跑用的是下一版程式，`Writer::open` 拿到鎖就會把原檔升級成新版格式，舊版就讀不了；
/// 所以只找通道，連得上才送，連不上（控制程式沒開）就不寫。拿掉這個限制 tests/cli_selfcheck.rs 原檔不變那支紅。
pub fn send_note(db: &Path, note: Option<String>) -> NoteSent {
    // 頁頂提醒是給人看的系統狀態：工作裡的 AI 下的不送（跟開工作同一欄，`Kind::Open`）。
    if let Err(why) = who::allowed(Kind::Open, &who::me()) {
        return NoteSent::NotWritten(why);
    }
    let Some(line) = wire::line(&wire::UpgradeNote { upgrade_note: note }) else {
        return NoteSent::NotWritten("試跑結果轉不成一行字".to_string());
    };
    let buf = match exchange(&sock_path(db), &line, WAIT) {
        Ok(buf) => buf,
        Err(Exchange::NoConnect) => return NoteSent::NoDaemon,
        Err(Exchange::NoReply) => {
            return NoteSent::NotWritten("送出後控制程式沒有回覆".to_string());
        }
    };
    match serde_json::from_slice::<Reply<()>>(&buf) {
        Ok(Reply::Ok(())) => NoteSent::Written,
        Ok(Reply::Err(e)) => NoteSent::NotWritten(e.to_string()),
        Ok(Reply::Refused(why)) => NoteSent::NotWritten(why),
        Err(_) => NoteSent::NotWritten("控制程式回了讀不懂的一行".to_string()),
    }
}

/// 問開著的控制程式這幾件在等什麼。不開資料檔、不認人（只讀）。控制程式沒開、問不到、回的讀不懂都是空的：
/// 呼叫的一方照原本印，不猜。
pub fn waiting(db: &Path, jobs: &[JobId]) -> BTreeMap<JobId, Waiting> {
    if jobs.is_empty() {
        return BTreeMap::new();
    }
    let ask = AskWaiting {
        waiting: jobs.to_vec(),
    };
    let buf = wire::line(&ask).and_then(|l| exchange(&sock_path(db), &l, ASK_WAIT).ok());
    match buf.and_then(|b| serde_json::from_slice(&b).ok()) {
        Some(Reply::Ok(found)) => found,
        _ => BTreeMap::new(),
    }
}

/// 人送的一定帶版本號；程式送的（沒有）不過通道。
fn human(seen: Option<i64>) -> Result<i64, StoreError> {
    seen.ok_or(StoreError::Refused(Refusal::NotNow))
}
