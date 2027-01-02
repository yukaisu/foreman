//! 通道上傳的一行字長什麼樣。要求一行 JSON、回覆一行 JSON，都以換行結尾。
//!
//! 要求：`{"format":<通道格式號>,"schema":<資料檔結構版本>,"ask":{…}}`。讀的一方分兩步：
//! 1. 只讀 `format`、`schema` 兩欄（不擋多的欄位、不要求 `ask` 在）：號碼跟自己不同就回「先重啟控制程式」。
//!    之後的版本可能改了 `ask` 的長相或在頂層加欄位，這一步要讀得過，舊的控制程式才說得出「版本不同」，
//!    不是「讀不懂」。
//! 2. 號碼相同才把整行嚴格讀一次（多的欄位、不認得的種類都拒絕）。
//!
//! 回覆：`{"ok":…}`、`{"err":<StoreError>}` 或 `{"refused":"<為什麼不收>"}`。**這層外殼（三個鍵、
//! `refused` 的值是一句字串）永遠不改**：新版指令要讀得懂舊控制程式回的「不收」。
//!
//! `Ask` 與回覆用到的任何型別（`StoreError`、`Applied`、`Move`、`Edit`、`Shelf`、`Opening`、`Words`、`Brief`、
//! `Job`、`Refusal`、`ThawError`、`Problem`、`ProblemCode`、`Snapshot`、`Value`、`Place`、`Publish`、`Project`、`ProjectPick`、
//! `Published`、`PublishOutcome`、`UpgradeOpening`、`NoUpgrade`、`DropTrial`、`Dropped`、`TableRefusal`、
//! `SwitchHow`、`PairCode`、`SettleHow`、`Settled`、`TookBack`、`BlockWrite`、`BlockDone`、`ChoreDropped`、`SortLine`、`SortDone`、`MainlineSet`、`MainlineDone`、`SubprojectSet`、`SubprojectDone`、`SettledLine`、`SettledDone`、`PreventWrite`、`PreventDone`、`NoteAsk`、`NoteDone`、`NoteRefusal`）JSON 長相一改，`FORMAT` 就要加一；忘了加時 `tests/inbox_wire.rs` 的逐字樣本會紅。
//!
//! `Ask` 只有人會做的事；「AI 交結果」「工人不見了」這類只有程式自己該送的事，格式裡根本沒有。
//! 也沒有「是誰」這一欄：收的一方一律記成指令（`serve::to_store`）。下指令的是誰不信要求裡寫的，
//! 由收的一方問作業系統「連進來的是哪支程式」再認（`serve`、`peer`、`who`）。
//!
//! 另有一種要求不照上面那套：試跑結果（`UpgradeNote`，`{"upgrade_note":"<原文>"}` 或 `{"upgrade_note":null}`）。
//! 它是換新版前用**新版**程式跑 `foreman selfcheck` 時，交給開著的**舊版**控制程式寫的：兩邊的格式號、資料檔結構版本
//! 多半不同，照上面第 1 步一律回「先重啟」，頁頂就永遠看不到「換新版沒換成」。所以它不帶號碼、長相跟回覆外殼一樣永遠不改，
//! 收的一方先試讀它、讀不成才走上面兩步。只能開、收 `upgrade` 那一種提醒，動不了工作。
//! 只讀的問等什麼（`AskWaiting`）也不帶號碼，理由寫在它上面。
//!
//! 刻意不處理：版本不同時不試著轉換舊長相（叫人重啟控制程式就好，兩邊是同一支程式）；不壓縮、不分段
//! （一行最多 16 MiB，本機送幾毫秒）。

use crate::store::SettledLine;
use crate::store::notes::NoteWrite;
use crate::store::schema;
use crate::store::sorted::SortLine;
use crate::store::{
    BlockWrite, Brief, By, DropTrial, Edit, JobId, MainlineSet, Millis, Move, NewJob, Opening,
    OutputsMove, PreventWrite, Project, Publish, Rearrange, SettleHow, StoreError, SubprojectSet,
    SwitchHow, Words,
};
use crate::who::Kind;
use foreman_core::snapshot::Snapshot;
use foreman_core::table::Value;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 通道格式號。上面列的型別 JSON 長相一改就加一。
/// 2：多了發布步驟表、取消試用兩種要求，`StoreError` 多 `NotPublished`、`Table` 兩種。
/// 3：多了換版、換回兩種要求，`StoreError` 多 `NoSuchVersion`、`SwitchRefused`、`SwitchMoved`、`NoSwitch`。
/// 4：多了改完成條件的要求，`Job` 多 `criteria`、`Refusal` 多 `BadCriteria`、`ProblemCode` 多 `CriteriaStepsInvalid`。
/// 5：`Published` 多 `upgrade`（發布後開了改版工作沒有，`UpgradeOpening`、`NoUpgrade`）。
/// 6：多了改版工作選做法、換回兩種要求，`StoreError` 多 `UpgradeRefused`。
/// 7：`ProblemCode` 多 `ReadsInvalid`、`PickInvalid`（步驟表格式 4）。
/// 8：開工作多 `brief`（目標、說明、風險的理由），`StoreError` 多 `NoRiskWhy`、`ProblemCode` 多 `CheckWordsInvalid`。
/// 9：多了取配對碼、關網頁按鈕兩種要求（回 `PairCode`、作廢幾個）。
/// 10：多了登記專案的要求（`Project`），`StoreError` 多 `OldTable`、`ProblemCode` 多 `CollectFlowInvalid`。
/// 11：多了放開帳號的要求（回原本有沒有停著）。
/// 12：多了送回去修的要求（停在程式格子沒做完時，帶一句話退回那格表裡寫的退回那格）。
/// 13：`StoreError` 多 `Missing`（資料檔不在，只在指令那一側出現，不會從通道回）。
/// 14：`Job` 多 `conflicts`（跟主分支衝突退回的次數）、`ProblemCode` 多 `ConflictNotPossible`（步驟表格式 5）。
/// 15：`StoreError` 多 `ReportRefused`（系統通知標看過不收）。
/// 16：多了測試環境取配對碼的要求（`WebPairStage`，控制程式自己的資料檔帶測試環境記號才給）。
/// 17：`StoreError` 多 `MergeOnWeb`（合併那關用指令核准不收）。
/// 18：`StoreError` 多 `LeftoversOpen`、`NoSuchLeftover`、`LeftoverSettled`、`BadLeftover`，`Job` 的停下原因多 `wrap_up`，
///     `ProblemCode` 多 `LeftoversInvalid`（步驟表格式 7）。
/// 19：登記專案多 `pick`（`ProjectPick`），`StoreError` 多 `ProjectNotReady`（專案還沒查過跑不跑得起來）。
/// 20：登記專案多 `ui_paths`，`StoreError` 多 `StartOnWeb`（小修的〔開始〕用指令核准不收）。
/// 21：多了登記剩下的事、拿回來兩種要求（回 `Settled`、`TookBack`）、專案改回要等你按〔開始〕（只有關；回有沒有這個專案）。
/// 22：多了把剩下的事拿出來、記下談到哪的要求（回 `BlockDone`），`StoreError` 多 `NoSuchBlock`。
/// 23：`StoreError` 多 `WordsWaiting`（會合進去的重試，還有你說過、沒有 AI 照做的話就不收）。
/// 24：登記專案多 `lessons`（以前踩過的坑記在哪份檔）。
/// 25：`Job` 多 `looked`（看過哪一份 `.github/` 改動），`StoreError` 多 `CiOnWeb`（推上去前看一眼用指令核准不收）。
/// 26：登記專案多 `pr_title`（PR 標題的格式），開工作多 `issue`（對應的 GitHub 工作單）。
/// 27：開工作多 `know`、`depth`（使用者現在懂多少、要懂到多深）。
/// 28：發布的回覆（`UpgradeOpening`）少 `done_before`（改版不再看是第幾次）。
/// 29：登記專案多 `keep_running`（換檔時不用等的程式）。
/// 30：開工作多 `under`（加在哪件統籌工作底下），`StoreError` 多 `BadUnder`。
/// 31：登記專案多 `only_you`（改到就一定要使用者本人按合併的檔）。
/// 32：多了從統籌工作底下拿出來的要求，`StoreError` 多 `RearrangeRefused`。
/// 33：改安排的要求多一種「改要等誰」（`Rearrange::Wait`、`RearrangeWhat::Wait`）。
/// 34：多了標計畫要使用者本人看的要求（`HoldPlan`），`StoreError` 多 `LookRefused`。
/// 35：改安排的要求多一種「收到統籌工作底下」（`Rearrange::Attach`、`RearrangeWhat::Attach`）。
/// 36：開工作的要求多一項工作類型（`Brief::work_type`）。
/// 37：`StoreError` 多 `WaitRefused`、`LaneRefused`（新面板開工作、升級成子專案不收），歷史與停下的原因多了放著等的幾種；
/// 開工作多從哪件開出來的（`Brief::came_from`），`Opening` 多 `this_week`；改工作多一種改類型（`Edit::Type`）。
/// 38：多了從小事清單拿掉一件的要求（回 `ChoreDropped`），`StoreError` 多 `ChoreRefused`。
/// 39：多了存一件工作在編輯器裡談到哪的要求（回第幾份），`StoreError` 多 `TalkStale`、`TalkTooLong`。
/// 40：多了換目標、說明的要求（`EditBrief`），`StoreError` 多 `BriefRefused`。
/// 41：多了記下哪一版結論給使用者看過的要求（`ConclusionSeen`），`StoreError` 多 `ConclusionOnWeb`、`ConclusionRefused`，
///     `ProblemCode` 多 `ConclusionInvalid`（步驟表格式 17）。
/// 42：多了把使用者說過的話分類的要求（回 `SortDone`），`StoreError` 多 `SaidRefused`、`StillTalking`。
/// 43：`StoreError` 多 `Unsorted`（會合進去的重試，還有 AI 讀過、沒有人分過的話就不收）。
/// 44：`ProblemCode` 多 `HandbookMark`（步驟表格式 18）。
/// 45：多了登記主線的要求（回 `MainlineDone`），`StoreError` 多 `NoMainline`、`MainlineRefused`。
/// 46：多了交代談定的事去了哪裡的要求（`SettledTo`，回 `SettledDone`）。
/// 47：改工作多 `why`（改主線的原因），`MainlineDone` 多 `filled`、`skipped`（登記時補上主線的工作）。
/// 48：`SortDone`、`SettledDone` 多 `done`、`at_wrap_up`（交代完、分類改完讓停在收尾的工作結束），`StoreError` 多 `SettledLeft`。
/// 49：`StoreError` 多 `Lent`（拿到編輯器改的這段時間不收）。
/// 50：多了設專案產出放哪的要求（`ProjectOutputs`，回原本設的）。
/// 51：多了登記子專案的要求（回 `SubprojectDone`），開工作的 `Brief` 多 `sub`（挑的子專案），`StoreError` 多 `NoSub`、`SubprojectRefused`。
/// 52：`StoreError` 多 `TidyNotSaved`（收尾記要刪卻沒帶存好的那句與幾點刪）。
/// 53：多了改一件工作記的產出資料夾的要求（`OutputsMove`，回 `OutputsMoved`）。
/// 54：多了替使用者按的要求（`Press`），`StoreError` 多 `SpokenRefused`。
/// 55：登記專案（`SetProject`）的 `Project` 多 `merge_behind`（落後主分支照合）。
/// 56：多了改截止日的要求（`SetDue`，回 `DueSet`），開工作的 `Brief` 多 `due`，`StoreError` 多 `DueRefused`。
/// 57：多了對「避免再犯」做事的要求（`PreventWrite`，回 `PreventDone`），`StoreError` 多 `NoSuchPrevent`、`PreventStale`、`PreventRefused`。
/// 58：多了拿程式到編輯器改、交還、不改了的要求（`Loan`，回 `LoanReply`）。
/// 59：多了對記下的事做事的要求（`Note`，回 `NoteDone`）。
pub const FORMAT: u32 = 59;

/// 一行要求或回覆最多幾個位元組（不含換行）。現在的步驟表連提示詞只有幾 KB。
/// 什麼時候放開：真的有表連提示詞接近這個大小（開工作時指令會印「要求超過 16 MiB」）。
pub const LIMIT: usize = 16 * 1024 * 1024;

/// 版本不同時回的原因；指令照印給人看。
pub const RESTART: &str = "控制程式的版本跟這支指令不一樣，先重啟控制程式";

/// 這支程式的資料檔結構版本：升級檔有幾號。
pub fn schema() -> u32 {
    u32::try_from(schema::steps().len()).unwrap_or(u32::MAX)
}

/// 一行要求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub format: u32,
    pub schema: u32,
    pub ask: Ask,
}

impl Request {
    /// 用這支程式的格式號與結構版本包一個要求。
    pub fn new(ask: Ask) -> Request {
        Request {
            format: FORMAT,
            schema: schema(),
            ask,
        }
    }
}

/// 第一步只讀的兩欄。不加 `deny_unknown_fields`。
#[derive(Deserialize)]
struct Head {
    format: u32,
    schema: u32,
}

/// 收到的一行讀成要求；讀不了回給人看的原因（照樣回 `refused`）。
pub fn read_request(line: &[u8]) -> Result<Request, String> {
    let head: Head = serde_json::from_slice(line).map_err(|e| format!("讀不懂這個要求：{e}"))?;
    if head.format != FORMAT || head.schema != schema() {
        return Err(RESTART.to_string());
    }
    serde_json::from_slice(line).map_err(|e| format!("讀不懂這個要求：{e}"))
}

/// 人會做的事。欄位就是 `Handle` 那幾個方法要的，少了「是誰」。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Ask {
    OpenJob(Box<NewAsk>),
    Move {
        job: JobId,
        mv: Move,
        seen: i64,
    },
    Approve {
        job: JobId,
        run: u64,
        seen: i64,
    },
    Reject {
        job: JobId,
        run: u64,
        note: String,
        seen: i64,
    },
    Retry {
        job: JobId,
        run: u64,
        seen: i64,
    },
    /// 送回去修（`job retry --send-back`）。
    SendBack {
        job: JobId,
        run: u64,
        note: String,
        seen: i64,
    },
    Give {
        job: JobId,
        run: u64,
        fact: String,
        value: Value,
        seen: i64,
    },
    Edit {
        job: JobId,
        edit: Edit,
        why: Option<Words>,
        seen: i64,
    },
    /// 發布步驟表、取消試用：不動工作，沒有版本號可比。
    PublishTable(Publish),
    DropTrial(DropTrial),
    /// 換到步驟表另一版、換回。
    SwitchTable {
        job: JobId,
        to: i64,
        how: SwitchHow,
        why: Words,
        seen: i64,
    },
    SwitchBack {
        job: JobId,
        why: Words,
        seen: i64,
    },
    /// 改安排：從統籌工作底下拿出來、改要等誰。
    Rearrange {
        job: JobId,
        how: Rearrange,
        why: Words,
        seen: i64,
    },
    /// 標上（`on`）、拿掉「計畫要使用者本人看」；標上要有 `why`。
    HoldPlan {
        job: JobId,
        on: bool,
        why: Option<Words>,
        seen: i64,
    },
    /// 換掉目標、說明；給了的才換。`clash` 是照舊目標寫好的哪裡對不上。
    EditBrief {
        job: JobId,
        purpose: Option<Words>,
        about: Option<Words>,
        clash: Option<Words>,
        why: Words,
        seen: i64,
    },
    /// 改截止日（`due` 是 `None` 是拿掉）。不加那件的版本號，`seen` 只確認他看到的是現在那件。
    SetDue {
        job: JobId,
        due: Option<String>,
        why: Words,
        seen: i64,
    },
    /// 改版工作拿不準的那件選做法；`seen` 是改版工作的修改次數。
    PickUpgrade {
        upgrade: JobId,
        job: JobId,
        choice: String,
        seen: i64,
    },
    /// 改版工作換過的那件換回去；`seen` 是那件舊工作的修改次數。
    UndoUpgrade {
        upgrade: JobId,
        job: JobId,
        why: Words,
        seen: i64,
    },
    /// 改完成條件（附理由）。
    SetCriteria {
        job: JobId,
        items: Vec<String>,
        why: String,
        seen: i64,
    },
    /// 登記專案：不動工作，沒有版本號可比。
    SetProject(Project),
    /// 打開網頁按鈕、取一組配對碼；關掉網頁按鈕。
    WebPair,
    /// 測試環境取配對碼：指令那一側沒查「是不是人」（資料檔帶測試環境記號）時送這種，
    /// 收的控制程式自己的資料檔也帶記號才給，不帶就不收（見 `serve::to_store`）。
    WebPairStage,
    WebOff,
    /// 放開一個停著的帳號（撞額度停的，不管停到幾點）：不動工作，沒有版本號可比。
    ReleaseAccount {
        account: String,
    },
    /// 登記一件剩下的事處理了、把處理過的拿回來：`item` 是那件的編號，不是工作編號，沒有版本號可比。
    Settle {
        item: i64,
        how: SettleHow,
        said: Option<Words>,
    },
    TakeBack {
        item: i64,
        why: Words,
    },
    Block(BlockWrite),
    /// 「避免再犯」：決定、併與拆、從檔案送進來、補不到的再補或不補。`said` 是使用者的原話，編輯器裡的 AI 代記決定時一定要有。
    Prevent {
        what: PreventWrite,
        said: Option<Words>,
    },
    /// 存一件工作在編輯器裡談到哪。`seen` 是看過第幾份，不是工作的版本號。
    JobTalk {
        job: JobId,
        note: Words,
        seen: i64,
    },
    /// 記下第 `n` 版結論在編輯器裡給使用者看過了、他說了什麼。不是核准，也不動工作，沒有版本號可比。
    ConclusionSeen {
        job: JobId,
        n: i64,
        said: String,
    },
    /// 把使用者說過的話分類。在哪段對話裡說的不寫在要求裡，由收的一方從連進來那支程式的環境認。
    Sorted {
        job: JobId,
        lines: Vec<SortLine>,
    },
    /// 交代談定的事去了哪裡：寫回主線，或只管這件。
    SettledTo {
        job: JobId,
        lines: Vec<SettledLine>,
    },
    /// 從小事清單拿掉一件：`chore` 是清單的號，沒有版本號可比。誰拿的由收的一方認，不寫在要求裡。
    SmallDrop {
        chore: i64,
        why: Words,
    },
    /// 專案自動開的小修改回要等你按〔開始〕。只有關、沒有開：打開等於先替之後每一件按〔開始〕，指令通道不收先同意類的。
    AutoStartOff {
        project: String,
    },
    /// 設、清一個專案的產出放哪（`dir` 是絕對路徑，`None` 是清掉）：不動工作，沒有版本號可比。
    ProjectOutputs {
        project: String,
        dir: Option<String>,
    },
    /// 改一件工作記的產出資料夾（搬家、搬回）：資料夾已經由下指令的一方對調好，這裡只記。
    /// 比的是記的路徑與有沒有在跑，不比版本號（不動工作本身）。
    OutputsMove(OutputsMove),
    /// 登記一條主線：不動工作，沒有版本號可比。
    SetMainline(MainlineSet),
    /// 登記一個子專案：不動工作，沒有版本號可比。
    SetSubproject(SubprojectSet),
    /// 使用者在編輯器親口說了，替他按一顆（`job press`）。在哪段對話裡、是不是他開著的分頁不寫在要求裡，
    /// 由收的一方從連進來那支程式的環境認；版本號也由收的一方讀，核准靠票對得上現在這一版。
    Press(PressAsk),
    /// 拿程式到編輯器改、交還、不改了（`job take-code`、`job hand-back`）。在哪段對話、是不是他開著的分頁
    /// 由收的一方從連進來那支程式的環境認（`inbox/loan.rs`），不寫在要求裡。
    Loan(LoanAsk),
    /// 記下的事：劃掉、記成開成哪件（`foreman note drop`／`open`）。少了「是誰」，收的一方一律記成指令。
    Note(NoteAsk),
}

/// 對記下的事做的事，對到 `store::notes::NoteWrite` 的 `Drop`、`Open`；少了「是誰」。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum NoteAsk {
    Drop { note: i64, why: String },
    Open { note: i64, job: JobId },
}

impl NoteAsk {
    /// 補上「是誰」交給寫入那層。指令那頭自己寫與控制程式收到都走這裡，對法只有一份。
    pub fn write(self, by: By) -> NoteWrite {
        match self {
            NoteAsk::Drop { note, why } => NoteWrite::Drop { note, why, by },
            NoteAsk::Open { note, job } => NoteWrite::Open { note, job, by },
        }
    }
}

/// 拿到編輯器改的四種要求，對到 `store::LoanWrite` 那四種；少了「哪個分頁」。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum LoanAsk {
    /// 拿去改；`switch`：已經在別的分頁手上時，他說好了要換到這個分頁。
    Take { job: JobId, switch: bool },
    /// 改完交還；`note` 是改了什麼、為什麼。
    HandBack { job: JobId, note: String },
    /// 不改了，開始還原。
    DropBegin { job: JobId },
    /// 還原好了，或交還時沒改到東西（`unchanged`）：關掉那列、照拿走前的走法接著走。
    DropEnd { job: JobId, unchanged: bool },
}

impl LoanAsk {
    pub fn job(&self) -> JobId {
        match self {
            LoanAsk::Take { job, .. }
            | LoanAsk::HandBack { job, .. }
            | LoanAsk::DropBegin { job }
            | LoanAsk::DropEnd { job, .. } => *job,
        }
    }

    /// 你本人在終端機也收的那兩種（不改了）：沒改到的交還不算。
    pub fn is_drop(&self) -> bool {
        matches!(
            self,
            LoanAsk::DropBegin { .. }
                | LoanAsk::DropEnd {
                    unchanged: false,
                    ..
                }
        )
    }
}

/// 拿到編輯器改的回覆：那一列寫完的樣子，或不收的原因（整句給人看，什麼都沒寫）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum LoanReply {
    Done {
        /// 這件第幾次拿。
        n: i64,
        taken_at: Millis,
        dropping_at: Option<Millis>,
        /// 這次才開的那一列（不是同一個分頁再拿一次、也不是換分頁）。
        fresh: bool,
    },
    Refused(String),
}

/// 替使用者按的那一下：哪件、哪一顆、他打的整則、AI 看過內容時拿到的票（核准才要）、AI 補充的退回原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PressAsk {
    pub job: JobId,
    pub action: String,
    pub said: String,
    pub ticket: Option<String>,
    pub note: Option<String>,
}

impl Ask {
    /// 要動哪件；剩下的事那兩種、開工作、發布步驟表、取消試用、網頁那兩種是 `None`。
    pub fn job(&self) -> Option<JobId> {
        match self {
            Ask::OpenJob(_)
            | Ask::PublishTable(_)
            | Ask::DropTrial(_)
            | Ask::WebPair
            | Ask::WebPairStage
            | Ask::WebOff
            | Ask::SetProject(_)
            | Ask::AutoStartOff { .. }
            | Ask::ProjectOutputs { .. }
            | Ask::OutputsMove(_)
            | Ask::SetMainline(_)
            | Ask::SetSubproject(_)
            | Ask::Settle { .. }
            | Ask::TakeBack { .. }
            | Ask::Block(_)
            | Ask::Prevent { .. }
            | Ask::Note(_)
            | Ask::SmallDrop { .. }
            | Ask::ReleaseAccount { .. } => None,
            Ask::Move { job, .. }
            | Ask::Approve { job, .. }
            | Ask::Reject { job, .. }
            | Ask::Retry { job, .. }
            | Ask::SendBack { job, .. }
            | Ask::Give { job, .. }
            | Ask::Edit { job, .. }
            | Ask::SwitchTable { job, .. }
            | Ask::SwitchBack { job, .. }
            | Ask::Rearrange { job, .. }
            | Ask::HoldPlan { job, .. }
            | Ask::EditBrief { job, .. }
            | Ask::SetDue { job, .. }
            | Ask::JobTalk { job, .. }
            | Ask::ConclusionSeen { job, .. }
            | Ask::Sorted { job, .. }
            | Ask::SettledTo { job, .. }
            | Ask::UndoUpgrade { job, .. }
            | Ask::Press(PressAsk { job, .. })
            | Ask::SetCriteria { job, .. } => Some(*job),
            Ask::PickUpgrade { upgrade, .. } => Some(*upgrade),
            Ask::Loan(l) => Some(l.job()),
        }
    }

    /// 控制程式印的那一行裡叫它什麼。
    pub fn name(&self) -> &'static str {
        match self {
            Ask::OpenJob(_) => "開工作",
            Ask::Move { mv, .. } => match mv {
                Move::Start => "開始",
                Move::To(_) => "改去處",
                Move::Drop { .. } => "放棄",
                Move::MergeInto { .. } => "併進別件",
            },
            Ask::Approve { .. } => "核准",
            Ask::Reject { .. } => "退回",
            Ask::Retry { .. } => "再試",
            Ask::SendBack { .. } => "送回去修",
            Ask::Give { .. } => "補資料",
            Ask::Edit { edit, .. } => match edit {
                Edit::Title(_) => "改標題",
                Edit::Stream(_) => "改主線",
                Edit::Type(_) => "改類型",
            },
            Ask::PublishTable(_) => "發布步驟表",
            Ask::DropTrial(_) => "取消試用",
            Ask::SwitchTable { .. } => "換版",
            Ask::SwitchBack { .. } => "換回",
            Ask::Rearrange { how, .. } => match how {
                Rearrange::Detach => "從統籌底下拿出來",
                Rearrange::Attach { .. } => "收到統籌底下",
                Rearrange::Wait { .. } => "改要等誰",
            },
            Ask::HoldPlan { on, .. } => match on {
                true => "標計畫要你看",
                false => "拿掉計畫要你看",
            },
            Ask::EditBrief { .. } => "改目標、說明",
            Ask::SetDue { .. } => "改截止日",
            Ask::PickUpgrade { .. } => "改版選做法",
            Ask::UndoUpgrade { .. } => "改版換回",
            Ask::SetCriteria { .. } => "改完成條件",
            Ask::SetProject(_) => "登記專案",
            Ask::WebPair => "取配對碼",
            Ask::WebPairStage => "取測試環境配對碼",
            Ask::WebOff => "關網頁按鈕",
            Ask::ReleaseAccount { .. } => "放開帳號",
            Ask::Settle { .. } => "登記剩下的事",
            Ask::TakeBack { .. } => "拿回剩下的事",
            Ask::Block(BlockWrite::Split { .. }) => "拿出剩下的事",
            Ask::Block(BlockWrite::Talk { .. }) => "記下談到哪",
            Ask::Prevent { what, .. } => match what {
                PreventWrite::Check { .. }
                | PreventWrite::Rule { .. }
                | PreventWrite::No { .. }
                | PreventWrite::Back { .. } => "決定避免再犯",
                PreventWrite::Merge { .. } | PreventWrite::Split { .. } => "整理避免再犯",
                PreventWrite::Add { .. } => "送進避免再犯",
                PreventWrite::Again { .. } | PreventWrite::Waive { .. } => "處理沒補答到的",
            },
            Ask::Note(NoteAsk::Drop { .. }) => "劃掉記下的事",
            Ask::Note(NoteAsk::Open { .. }) => "記下的事記成開成工作",
            Ask::JobTalk { .. } => "記下這件談到哪",
            Ask::ConclusionSeen { .. } => "記下結論給你看過了",
            Ask::Sorted { .. } => "分類使用者的話",
            Ask::SettledTo { .. } => "交代談定的事",
            Ask::SmallDrop { .. } => "拿掉小事清單的一件",
            Ask::AutoStartOff { .. } => "改回要等你按〔開始〕",
            Ask::ProjectOutputs { .. } => "設產出放哪",
            Ask::OutputsMove(_) => "改產出資料夾的位置",
            Ask::SetMainline(_) => "登記主線",
            Ask::SetSubproject(_) => "登記子專案",
            Ask::Press(_) => "替你按",
            Ask::Loan(LoanAsk::Take { .. }) => "拿程式到編輯器改",
            Ask::Loan(LoanAsk::HandBack { .. }) => "交還編輯器改的程式",
            Ask::Loan(LoanAsk::DropBegin { .. } | LoanAsk::DropEnd { .. }) => "編輯器不改了",
        }
    }

    /// 歸哪一欄（誰下的收不收，見 `who`）。指令那頭（`Door`）與控制程式那頭（`serve`）都照這裡，歸欄只有一份；
    /// 列滿、不寫 `_ =>`：多一種要求不寫歸哪欄就編不過。README「誰下的指令收不收」那張表是第二份，
    /// `tests/readme_who.rs` 拿它對這裡。
    pub fn kind(&self) -> Column {
        let is = Column::Is;
        match self {
            Ask::OpenJob(_)
            | Ask::Retry { .. }
            | Ask::SendBack { .. }
            | Ask::Give { .. }
            | Ask::Edit { .. }
            | Ask::EditBrief { .. }
            | Ask::SetDue { .. }
            | Ask::PublishTable(_)
            | Ask::DropTrial(_)
            | Ask::SetProject(_)
            | Ask::ReleaseAccount { .. }
            | Ask::Settle { .. }
            | Ask::TakeBack { .. }
            | Ask::Block(_)
            | Ask::Prevent { .. }
            | Ask::Note(_)
            | Ask::JobTalk { .. }
            | Ask::ConclusionSeen { .. }
            | Ask::Sorted { .. }
            | Ask::SettledTo { .. }
            | Ask::SmallDrop { .. }
            | Ask::Rearrange { .. }
            | Ask::AutoStartOff { .. }
            | Ask::ProjectOutputs { .. }
            | Ask::OutputsMove(_)
            | Ask::SetMainline(_)
            | Ask::SetSubproject(_)
            | Ask::WebOff => is(Kind::Open),
            // 標上只會多停一次，誰都能標；拿掉等於替使用者說「不用看」。
            Ask::HoldPlan { on: true, .. } => is(Kind::Open),
            Ask::HoldPlan { on: false, .. } => is(Kind::Authority),
            Ask::Move { mv, .. } => match mv {
                Move::Start | Move::To(_) => is(Kind::Open),
                // 指令下的放棄沒有復原（網頁那顆有 10 秒復原）；併進別件把這件收掉。
                Move::Drop { .. } | Move::MergeInto { .. } => is(Kind::Authority),
            },
            Ask::Approve { job, .. } | Ask::Reject { job, .. } => Column::Gate(*job),
            // 只有改版工作停在「先看 AI 怎麼判」才寫得進去（`pick_upgrade`），所以歸開工作那欄。
            Ask::PickUpgrade { .. } => is(Kind::Open),
            Ask::SwitchTable { .. }
            | Ask::SwitchBack { .. }
            | Ask::UndoUpgrade { .. }
            | Ask::WebPair => is(Kind::Authority),
            Ask::WebPairStage => is(Kind::StagePair),
            Ask::Press(_) => is(Kind::Spoken),
            Ask::Loan(l) => is(Kind::Loan { drop: l.is_drop() }),
            Ask::SetCriteria { job, .. } => Column::Criteria(*job),
        }
    }
}

/// `Ask::kind` 的答案：直接知道歸哪欄，或要看那件工作現在的樣子：改完成條件看條件鎖了沒（`Kind::Criteria`），
/// 核准、退回看是不是改版工作停在「先看 AI 怎麼判」那關（`Kind::Gate`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Is(Kind),
    Criteria(JobId),
    Gate(JobId),
}

impl Column {
    /// 補上看工作現況得到的：這次是不是只收你本人（條件鎖了，或停的不是改版那關）。直接知道歸哪欄的不看它。
    pub fn with(self, only_you: bool) -> Kind {
        match self {
            Column::Is(kind) => kind,
            Column::Criteria(_) => Kind::Criteria { locked: only_you },
            Column::Gate(_) => Kind::Gate { look: !only_you },
        }
    }
}

/// 開一件工作：`NewJob` 少了「是誰」。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewAsk {
    pub project: String,
    pub title: String,
    pub snapshot: Snapshot,
    pub given: BTreeMap<String, Value>,
    pub after: Vec<JobId>,
    pub not_before: Option<Millis>,
    pub moved_from: Option<Words>,
    pub opening: Opening,
    pub stream: Option<Words>,
    pub brief: Brief,
    /// 加在哪件統籌工作底下。不在 `NewJob` 裡，收的一方另外交給寫入那層。
    pub under: Option<JobId>,
}

impl NewAsk {
    /// 拿掉「是誰」：送的一方用。
    pub fn from_job(new: NewJob, under: Option<JobId>) -> NewAsk {
        let NewJob {
            project,
            title,
            snapshot,
            given,
            after,
            not_before,
            moved_from,
            opening,
            stream,
            by: _,
            brief,
        } = new;
        NewAsk {
            project,
            title,
            snapshot,
            given,
            after,
            not_before,
            moved_from,
            opening,
            stream,
            brief,
            under,
        }
    }

    /// 補上「是誰」：收的一方用，只在 `serve::to_store` 叫。`under` 不在回的裡面，要先拿。
    pub fn by(self, by: crate::store::By) -> NewJob {
        NewJob {
            project: self.project,
            title: self.title,
            snapshot: self.snapshot,
            given: self.given,
            after: self.after,
            not_before: self.not_before,
            moved_from: self.moved_from,
            opening: self.opening,
            stream: self.stream,
            by,
            brief: self.brief,
        }
    }
}

/// 試跑結果那一則提醒（見檔頭）：`Some(原文)` 開、`None` 收。**長相永遠不改**：新版程式送、舊版控制程式收。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpgradeNote {
    pub upgrade_note: Option<String>,
}

/// 收到的一行是不是試跑結果；不是（含讀不懂）回 `None`，照一般要求讀。
/// 一定要有 `upgrade_note` 這個鍵（值可以是 null）：`{}` 不算，不然一行空物件就會收掉提醒。
pub fn read_note(line: &[u8]) -> Option<UpgradeNote> {
    let v: serde_json::Value = serde_json::from_slice(line).ok()?;
    if !v.as_object()?.contains_key("upgrade_note") {
        return None;
    }
    serde_json::from_value(v).ok()
}

/// 問控制程式這幾件在等什麼（`job list`、`job show`）：那份只在它的記憶體裡（`worker::gate`）。
/// 只讀、不認人、不印紀錄。跟試跑結果一樣不帶號碼：舊的控制程式回「不收」、或回的讀不懂，問的一方都當成不知道、
/// 照原本印，不用靠格式號擋。回 `Reply<BTreeMap<JobId, Waiting>>`，沒被擋的不在裡面。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskWaiting {
    pub waiting: Vec<JobId>,
}

/// 一件在等什麼：網頁列上的標籤（`Why::label`）與它下面那一句（`Blocked::raw`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    pub label: String,
    pub raw: String,
}

/// 收到的一行是不是在問等什麼；不是回 `None`，照一般要求讀。
pub fn read_waiting(line: &[u8]) -> Option<AskWaiting> {
    serde_json::from_slice(line).ok()
}

/// 一行回覆。`T` 是開工作時的編號、發布時的 `Published`、取消試用時的 `Dropped`、
/// 取配對碼時的 `PairCode`、關網頁按鈕時作廢的個數、放開帳號時原本有沒有停著，
/// 或其他要求寫完後的 `Applied`。外殼永遠不改（見檔頭）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply<T> {
    Ok(T),
    Err(StoreError),
    Refused(String),
}

/// 轉成一行（含換行）。轉不了（理論上不會：裡面只有字串、數字、路徑）回 `None`。
pub fn line<T: Serialize>(v: &T) -> Option<Vec<u8>> {
    let mut out = serde_json::to_vec(v).ok()?;
    out.push(b'\n');
    Some(out)
}
