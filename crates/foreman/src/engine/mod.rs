//! 巡查：把資料檔裡還沒做完的要做的事一筆筆領出來，交給該做的人。
//!
//! - 叫 AI 做某一格、叫停：交給 `Hand`（做工人的那一塊）；它回「做完了」才標做完，「還不行」留著下一輪再交。
//! - 叫程式做某一格：動作名單標了 `background`（碰 git、跑檢查這類會跑幾秒以上的）也交給 `Hand`，跟 AI 格子同一條路：
//!   另起一支程式做（`foreman program`），巡查不等它，「同一件工作最多一個工人」的檢查一起管到。
//!   其餘巡查自己當場做（`program/`，一個動作一個檔），先查外面做過沒才做，再把結果送給資料檔。
//! - 開子工作：照清單取表——表名發布過就用登記的現行版，沒發布過才讀啟動時給的放表資料夾裡的
//!   `<表名>.toml` 並凍結（不登記）——整批交給資料檔一次開好，連這一筆標做完同一筆寫入。有一件開不成就一件都不開，送「沒做完」讓大工作停下等你，原因寫第幾件。
//! - 叫停：先放棄那一次執行開的、還沒結束的子工作（孫工作靠子工作自己那筆叫停，下一輪處理），都放完才交給 `Hand`。
//! - 推大工作往下走：要做的事那一圈之後，在等子工作、而且那一批全結束的，送「子工作都結束了」。
//! - 推完、`hand.tick` 之後再做兩件：按過開始、在等開始的工作，照 `foreman_core::start::gate` 送開始或
//!   「要等的被取消」（`push_starts`）；做超過時限的格子送沒做完（`check_timeouts`）。
//!   放在 `hand.tick` 後面：同一輪工人剛交回的結果先收，不會先被判逾時。
//! - 停在收尾的工作，「AI 做得了」的剩事收進小事清單、「時候沒到」的開成小修，一輪一件（`open_leftovers`；規則在 `store/leftovers.rs`）；
//!   清單湊滿一批就開成一件小修，一輪最多一批（`open_batch`；規則在 `store/chores.rs`）。
//!   「時候沒到」的開出來先等著，到了由上面那個 `push_starts` 送開始。
//! - 結束了還沒回答「以後怎麼防」的工作，一輪最多替一件開補答、同時最多一件在跑（`ask_owed`；規則在 `store/prevent.rs`）。
//!   預設關，由 `foreman run` 打開（`with_asking`）：直接用巡查的測試不會多出工作。
//!
//! 刻意這樣，改之前先讀：
//! - 領之前比執行編號：表裡的列是「當時算出來該做的」，工作之後被取消、換了執行編號，舊的那列還在。
//!   對不上就不做、直接標做完；叫停例外，照做。這樣在任何兩個步驟中間被砍掉重開，都接得上。
//! - 每一筆各自處理、出錯只跳過那一筆：一件工作壞了不會讓其他工作停住；讀不回來的工作不送任何事
//!   （送了也會被拒，每秒失敗一次），交給「要不要你出手」顯示成讀不出來。
//!   有下一條的時間上限也成立：靠輪流起頭，一直做不成的那幾筆最多佔一輪的上限一次，下一輪輪到後面的。
//! - 一輪處理要做的事（起工人、叫停、程式格子、開子工作）最多花 `CLAIM_BUDGET`，從這一輪開頭算；
//!   超過就停在下一筆之前（正在做的那一筆做完才停，每輪至少做一筆），剩下的留在資料檔、下一輪接著做。
//!   下一輪從上次最後做的那一筆後面開始，輪完一圈再從頭（`resume_after`）。留下來的跟被砍掉重開一樣會接著做：
//!   程式格子先查外面做過沒才做，交給工人的靠 `start_worker` 第 0 步比編號。
//!   沒有上限時一輪慢了下一輪就堆更多，系統服務一忙就越堆越慢（一輪曾經要 20 秒）。
//!   拿掉上限 tests/engine_claim.rs 第 9、10 列會紅，拿掉輪流起頭第 11 列會紅。
//! - 領「叫 AI／程式做某一格」不另外判 `place::may_go`：能領到的都對得上現在的執行編號，在跑的工作
//!   資料檔保證在本週、按過開始（觸發器擋）；移出本週會換掉執行編號，比編號那一步就擋掉。
//!   開子工作、推大工作往下走要判：等子工作的大工作移出本週，狀態與執行編號都不變，比編號擋不到。
//!   資料檔那邊也擋（`store/apply.rs` 的 `walk`、`store/writer.rs` 的 `open_children`），這裡判只是省一次被拒。
//!   開始的候選由資料檔查詢只挑本週、按過開始的；寫入那邊用自己的時鐘再驗一次，被拒不算錯、下一輪再看。
//!   例外：被拒的原因是表跟工作對不上（手改到執行編號用完這類），重送結果不會變，記一次錯、之後不再送
//!   （開始記在 `no_start`、逾時記在 `no_timeout`，比照推往下走的 `no_push`），重開程式後再試一次。
//! - 時限的起點：AI 格子與背景做的程式格子從交出去那筆標做完的時間算（還在排隊不算），巡查裡當場做的程式格子從開始做那一刻算，都在資料檔。
//!   表沒寫 `timeout_min` 時：有人看的 AI 格子（`Table::watched`）不設時限，改由另一個 AI 每做滿 `LONG_MIN` 分鐘看一次
//!   有沒有卡住（`worker/stall.rs`）；沒人看的 AI 格子（紅隊表的 AI 格子、統籌工作起來看）用 `DEFAULT_UNWATCHED_MIN`；
//!   背景做的程式格子用 `DEFAULT_PROGRAM_MIN`。AI 那邊怎麼算寫在 `ai_limit`，派工單的題目也叫它。
//!   巡查隔了 30 秒以上才回來（剛起來、機器睡眠）的那一輪起，起點最早算到回來那一刻（`back_at`）：
//!   寧可晚判，不把停著的時間算成做太久；代價是卡住的 AI 在重開後多給一次時限。
//!   電腦擠的時候不算，最多多給一倍（`load.rs`）：每種格子都一樣，紀錄與停下的原因都寫得出來。
//!   巡查裡當場做的程式格子，能被判逾時的只有對外動作一直出錯、每輪重試的；動作本身卡死會卡住整輪，判不到，
//!   所以會跑久的動作一律標 `background`。
//! - 這一輪自己寫進去的新要做的事，下一輪才領（清單在開頭列一次）。
//! - 列完清單後等一次磁碟（`Store::flush`），才開始處理清單。資料檔寫完一筆不等磁碟（`store/writer.rs` 檔頭），
//!   停電時最後沒等過的那段會掉；對外的事（開 PR、合併）做兩次會出事，所以做之前「決定要做它」那筆紀錄
//!   一定要已經在磁碟上。為什麼一輪等一次就夠：清單上每一筆都是列清單之前寫進去的，等磁碟排在那些寫入後面，
//!   等完全都進了磁碟；對外的事與起工人都只在處理清單時做；列清單之後才寫進來的（這一輪自己寫的、指令通道
//!   同時送進來的）不在清單上，下一輪才做。所以停電後頂多掉最後不到一輪的紀錄（例如「做完了」），重開後照
//!   磁碟上那份重算，對外的事做之前照舊先查流水帳，做過的不再做。等磁碟算在 `CLAIM_BUDGET` 裡。
//!   每支控制程式開起來第一輪一定真的等（寫入那支開檔時算寫過）：上一支可能被砍、留下還沒進磁碟的紀錄。
//!   拿掉這次等磁碟或搬到列清單之前，`tests/power_loss.rs` 會紅。之後加對外動作要守同一條：只能在處理清單時做，
//!   不能同一輪寫進去、同一輪就做。每輪結尾另送一個不等回覆的 `flush_soon`，讓下一輪開頭那次多半不用等。
//! - 重試不設上限：資料檔的 Db／Io 錯、外面出錯留著下一輪再來，重試只是再讀一次檔，不會做出東西；
//!   一直失敗會一直出現在 `Report.errors`。只有寫入的執行緒停了（`Closed`，或列完清單後等磁碟出錯）
//!   時整輪停下、回 `Err`。

pub mod outside;
pub mod program;
pub(crate) mod upgrade;

use crate::cmd_table::read_under;
use crate::load::{Load, Slack};
use crate::store::read::{Reader, WaitingParent};
use crate::store::writer::Handle;
use crate::store::{
    Act, Actor, Applied, EffectId, EffectRow, HeldDone, HeldWrite, JobId, LeftoverDone,
    LeftoverWrite, Millis, Move, MoveAct, NewChild, OpenChildren, Opened, QuestionDone,
    QuestionWrite, Read, StoreError, UpgradeDone, UpgradeWrite, WaitDone, WaitWrite, Words,
};
use foreman_core::actions;
use foreman_core::decide::{self, ChildSpec, Effect, Event, Refusal, Status, Why};
use foreman_core::place::{self, Place};
use foreman_core::snapshot::{self, Snapshot};
use foreman_core::start::{Gate, gate};
use foreman_core::table::{self, Body, CHECK_WORDS, FileError};
use outside::Outside;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// 這一輪距離上一輪超過這麼久，算巡查自己停過（剛起來、機器睡眠）：時限的起點最早算到這一輪。
/// 巡查正常每秒一輪；跟工人那一塊判「控制程式停很久才回來」用同一個門檻。
/// 什麼時候要重估：巡查不再是每秒一輪（例如改成忙時才巡、間隔可能超過幾秒），或格子的時限有短到
/// 幾分鐘以下的——那時 30 秒的空檔已經不算「停過」，要改成跟巡查間隔一起算。
pub const BACK_GAP: Millis = 30_000;

/// 一輪處理要做的事最多花多久，剩下的留到下一輪（見檔頭）。
/// 為什麼是 0.3 秒：巡查預設每秒一輪（`cmd_run::DEFAULT_EVERY`），一輪要在 1 秒內做完。上限以外那幾段
/// （推大工作、`hand.tick` 收工人結果、`push_starts`、`check_timeouts`）在系統服務變慢的量測裡每輪合計最多約 0.45 秒；
/// 處理要做的事那段最壞是上限加超過時正在做的那一件（變慢時起一個工人約 0.08 秒）；0.3＋0.08＋0.45 ≈ 0.83 秒。
/// 列完清單後等磁碟那一次也算在 0.3 秒裡；等磁碟本身就超過上限時，那一輪仍做一筆。
/// 什麼時候調：上限以外那幾段變慢、或巡查間隔改了；超過 1 秒的輪會印「慢：」那行，看它的分段再調。
pub const CLAIM_BUDGET: Duration = Duration::from_millis(300);

/// 背景做的程式格子，步驟表沒寫 `timeout_min` 時最多做幾分鐘。30 分鐘：現有動作（開資料夾、開分支、取回）都在一分鐘內；
/// 等 GitHub 檢查那種會等很久的由表自己寫。什麼時候調：有動作正常就要超過它、又不該每張表都寫時。
pub const DEFAULT_PROGRAM_MIN: u32 = 30;

/// 沒人看的 AI 格子（紅隊表的 AI 格子、統籌工作起來看），步驟表沒寫 `timeout_min` 時最多做幾分鐘（電腦擠時最多多一倍）。
/// 有人看的 AI 格子沒寫就不設時限，改由另一個 AI 每做滿 `LONG_MIN` 分鐘看一次有沒有卡住（`ai_limit`、`worker/stall.rs`）。
/// 120 分鐘：2026-12-24 量這台機器上 AI 審查 886 次，扣掉中間停住的空檔最久約 39 分鐘，抓三倍；
/// 砍到正常在做的比晚一點停更糟。會更久的格子由表自己寫。
/// 什麼時候調：紅隊練習或統籌工作常常正常做到被停時。拿掉它 tests/engine_start.rs 紅隊、統籌工作那兩支會紅。
pub const DEFAULT_UNWATCHED_MIN: u32 = 120;

/// 第 `step` 格是 AI 格子或統籌工作起來看時，最多做幾分鐘；`None` 是不設時限（有人看的 AI 格子沒寫）或不是這兩種格子。
/// 巡查判逾時（`check_timeouts`）與派工單的題目（`worker/watch.rs`）都叫這裡，題目寫的時限跟巡查判的是同一個數。
/// 哪些格子有人看只問 `Table::watched`，所以不會有一格既沒人看、又沒時限。
pub fn ai_limit(table: &table::Table, step: usize) -> Option<u32> {
    let body = &table.steps.get(step)?.body;
    match body {
        Body::Ai {
            timeout_min: Some(m),
            ..
        } => Some(*m),
        // 拿掉 `watched` 這個判斷，tests/engine_start.rs 紅隊那支會紅；一律回 `None`，600 分鐘那支以外都會紅。
        Body::Ai {
            timeout_min: None, ..
        } => (!table.watched(step)).then_some(DEFAULT_UNWATCHED_MIN),
        Body::Children { wake: Some(w), .. } => {
            Some(w.timeout_min.unwrap_or(DEFAULT_UNWATCHED_MIN))
        }
        Body::Children { wake: None, .. } | Body::Program { .. } | Body::Gate { .. } => None,
    }
}

/// 一件剩下的事開不成工作（小修流程沒發布、專案還沒查過能不能跑），隔多久再試。
/// 不設次數上限：補好之前每次只是讀一次檔，原因印在 `job show`。10 分鐘：人補好之後，隔一下就會自己開。
/// 什麼時候調：補好之後常常嫌等太久就縮短；開不成的一次積很多件、拖慢巡查（印「慢：」那行）就加長。
const LEFTOVER_AGAIN: Millis = 10 * 60_000;

/// 補答工作開不成，隔多久再試；理由與什麼時候調同 `LEFTOVER_AGAIN`。
const ASK_AGAIN: Millis = 10 * 60_000;

/// 資料檔的寫入（正式是 `store::writer::Handle`；測試包一層，讓它在某一刻「死掉」）。
pub trait Store {
    fn apply(&self, act: Act) -> Result<Applied, StoreError>;
    fn mark_done(&self, effect: EffectId) -> Result<(), StoreError>;
    fn open_children(&self, req: OpenChildren) -> Result<Opened, StoreError>;
    fn move_job(&self, act: MoveAct) -> Result<Applied, StoreError>;
    /// 改版工作的一格程式動作（`engine/upgrade.rs`）。不給預設：測試包的那幾層都要想清楚怎麼轉。
    fn upgrade(&self, w: UpgradeWrite) -> Result<UpgradeDone, StoreError>;
    /// 等到這一刻之前寫的都真的進磁碟（見檔頭「列完清單後等一次磁碟」）。出錯時寫入那支已經停了。
    /// 不給預設：包一層的測試要想清楚轉不轉、死了回什麼。
    fn flush(&self) -> Result<(), StoreError>;
    /// 同 `flush`，不等回覆。不給預設，理由同上。
    fn flush_soon(&self);
    /// 等 10 秒的選擇到時送出、收舊提醒（`web/press/held.rs`）。不給預設，理由同上。
    fn held(&self, w: HeldWrite) -> Result<HeldDone, StoreError>;
    /// AI 問的題到期（`expire_questions`）。不給預設，理由同上。
    fn question(&self, w: QuestionWrite) -> Result<QuestionDone, StoreError>;
    /// 把一件剩下的事開成工作（`open_leftovers`）。不給預設，理由同上。
    fn leftover(&self, w: LeftoverWrite) -> Result<LeftoverDone, StoreError>;
    /// 替一件欠答的開補答工作（`ask_owed`）。不給預設，理由同上。
    fn open_ask(&self, job: JobId, table: Snapshot) -> Result<Option<JobId>, StoreError>;
    /// 放著等的條件到了（`push_starts`）。不給預設，理由同上。
    fn wait(&self, w: WaitWrite) -> Result<WaitDone, StoreError>;
    /// 到現在為止等寫入回覆的次數與累計時間（給印「慢的那一輪時間花在哪」用）。沒有在記的回 0。
    fn spent(&self) -> (u64, Duration) {
        (0, Duration::ZERO)
    }
}

impl Store for Handle {
    fn apply(&self, act: Act) -> Result<Applied, StoreError> {
        Handle::apply(self, act)
    }
    fn mark_done(&self, effect: EffectId) -> Result<(), StoreError> {
        Handle::mark_done(self, effect)
    }
    fn open_children(&self, req: OpenChildren) -> Result<Opened, StoreError> {
        Handle::open_children(self, req)
    }
    fn move_job(&self, act: MoveAct) -> Result<Applied, StoreError> {
        Handle::move_job(self, act)
    }
    fn upgrade(&self, w: UpgradeWrite) -> Result<UpgradeDone, StoreError> {
        Handle::upgrade(self, w)
    }
    fn flush(&self) -> Result<(), StoreError> {
        Handle::flush(self)
    }
    fn flush_soon(&self) {
        Handle::flush_soon(self);
    }
    fn held(&self, w: HeldWrite) -> Result<HeldDone, StoreError> {
        Handle::held(self, w)
    }
    fn question(&self, w: QuestionWrite) -> Result<QuestionDone, StoreError> {
        Handle::question(self, w)
    }
    fn leftover(&self, w: LeftoverWrite) -> Result<LeftoverDone, StoreError> {
        Handle::leftover(self, w)
    }
    fn open_ask(&self, job: JobId, table: Snapshot) -> Result<Option<JobId>, StoreError> {
        Handle::open_ask(self, job, table)
    }
    fn wait(&self, w: WaitWrite) -> Result<WaitDone, StoreError> {
        Handle::wait(self, w)
    }
    fn spent(&self) -> (u64, Duration) {
        Handle::spent(self)
    }
}

/// AI 格子、背景做的程式格子與叫停交給誰。
pub trait Hand {
    /// 交給另一支程式做第 `step` 格（AI 格子起工人、背景做的程式格子起 `foreman program`）。同一個執行編號可能交好幾次
    /// （回 `NotYet` 之後；回 `Done` 後還沒標做完就被砍），交第二次不能起第二個。
    fn start(&mut self, now: Millis, job: JobId, step: usize, run: u64, entry: u32) -> Dispatch;
    /// 叫停帶這個編號的。會收到從沒交給它起過的編號（程式格子沒做完、取消時一律發叫停）：沒起過就回 `Done`。
    fn stop(&mut self, now: Millis, job: JobId, run: u64) -> Dispatch;
    /// 每一輪最後叫一次（收結果、看工人活不活，是它自己的事）。它自己的報告由 `Engine::hand` 拿。
    fn tick(&mut self, now: Millis);
    /// `tick` 之後叫：把自己這一輪要印的數字、錯、讀不回來的工作併進巡查的報告。沒有要併的不用寫。
    fn report_into(&self, _report: &mut Report) {}
}

/// 交出去的結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dispatch {
    /// 交出去了（或叫停了）：這筆標做完。
    Done,
    /// 還不行：留著，下一輪再交。
    NotYet,
}

/// 沒有做工人的那一塊時用：AI 格子那筆一直留著，叫停一律算停了（沒有工人就沒東西要停）。
pub struct NoHand;

impl Hand for NoHand {
    fn start(&mut self, _: Millis, _: JobId, _: usize, _: u64, _: u32) -> Dispatch {
        Dispatch::NotYet
    }
    fn stop(&mut self, _: Millis, _: JobId, _: u64) -> Dispatch {
        Dispatch::Done
    }
    fn tick(&mut self, _: Millis) {}
}

/// 一輪巡查做了什麼。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// 做了、標做完的筆數。
    pub done: u32,
    /// 不該再做（工作結束了、換了執行編號）、直接標做完的筆數。
    pub stale: u32,
    /// 交出去回「還不行」、或大工作不在本週先不開的子工作，留著的筆數。
    pub not_yet: u32,
    /// 放著不理的筆數（重送結果不會變的錯；重開程式後會再試一次）。
    pub parked: u32,
    /// 這一輪處理要做的事花滿上限、留到下一輪的筆數（不含放著不理的）。
    pub deferred: u32,
    /// 讀不回來、這一輪跳過的工作。
    pub unreadable: Vec<JobId>,
    /// 這一輪遇到的錯，一筆一句。
    pub errors: Vec<String>,
    /// `errors` 裡處理要做的事那段遇到的（含做工人的那一塊交工人、叫停時記的）：有留到下一輪的（`deferred`）時，
    /// 這一輪沒再出現可能只是沒輪到，不代表好了。
    pub claim_errors: BTreeSet<String>,
    /// 子工作都結束、推往下走的大工作件數。
    pub pushed: u32,
    /// 從剩下的事自動開出來的工作。
    pub opened: Vec<JobId>,
    /// 送了開始、真的開始走的工作。
    pub started: Vec<JobId>,
    /// 要等的被取消、停下等你的工作。
    pub held: Vec<JobId>,
    /// 做超過時限、判成沒做完的（工作, 執行編號）。
    pub timed_out: Vec<(JobId, u64)>,
    /// 做工人的那一塊這一輪的數字：（做了什麼, 幾, 單位），由 `Hand::report_into` 填。
    pub hand: Vec<(&'static str, u32, &'static str)>,
    /// 這一輪叫系統指令的（次數, 毫秒），由 `Hand::report_into` 填；沒有工人的那一塊是 0。
    pub sys: (u64, u64),
    /// 這一輪花在哪（毫秒）：從開頭到處理完要做的事、做工人的那一塊收結果與看工人。其餘是整輪減這兩個。
    pub claims_ms: u64,
    pub hand_ms: u64,
    /// 這一輪等寫資料檔回覆的（次數, 毫秒）。所有寫入的複本合計，指令通道同時寫的也算進去。
    pub writes: (u64, u64),
    /// 等 10 秒的選擇到時送出了的，一筆一句（「網頁：〔併進〕到時送出 工作 12 → 成功（第 8 版）」）。
    pub fired: Vec<String>,
    /// 查停下原因、看有沒有卡住走到最後的，一筆一句；由 `Hand::report_into` 填。
    pub checked: Vec<String>,
    /// 電腦擠不擠跟上一輪不同種時才有值（只有百分比、原因變了不算）。
    pub crowd: Option<Load>,
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// `push_starts` 要送的一件。
#[derive(Clone, Copy)]
enum Turn {
    Start,
    Stop(u32),
    /// `quiet`：先前就記過條件到了，額度沒放開就不用再送。
    Arrive {
        quiet: bool,
    },
}

/// 一筆處理完的去向。
enum Outcome {
    Done,
    Stale,
    NotYet,
    /// 重送結果不會變：記在記憶體裡，之後每輪跳過，不標做完（留給人看）。
    Park(String),
    /// 讀不回來的工作：這一輪跳過，下一輪照樣跳過。
    Unreadable(JobId),
    /// 可能是暫時的錯：留著下一輪再來。
    Retry(String),
}

pub struct Engine<S: Store, H: Hand, O: Outside> {
    store: S,
    reader: Reader,
    hand: H,
    outside: O,
    /// 放步驟表的資料夾：子工作清單寫表名 `x`，就讀這裡的 `x.toml`。
    tables: PathBuf,
    parked: BTreeSet<EffectId>,
    /// 推往下走時遇到重送結果不會變的錯的（工作, 執行編號）：同一次執行不再推，重開程式後再試一次。
    no_push: BTreeSet<(JobId, u64)>,
    /// 送開始被拒、表跟工作對不上（例如手改到執行編號用完）的工作：記一次錯，之後不再送，重開程式後再試一次。
    no_start: BTreeSet<JobId>,
    /// 送逾時被拒、表跟工作對不上的（工作, 執行編號）：同上，同一次執行不再送。
    no_timeout: BTreeSet<(JobId, u64)>,
    /// 開不成工作的剩事，幾點之後再試。只記在記憶體裡：重開程式馬上再試一次。
    leftover_wait: BTreeMap<i64, Millis>,
    /// 補問以後怎麼防用的步驟表，凍結好的；`None` 是不開補答。
    asking: Option<Snapshot>,
    /// 開不成補答的工作，幾點之後再試。只記在記憶體裡。
    ask_wait: BTreeMap<JobId, Millis>,
    /// 小事湊成的一批開不成的專案，到什麼時候再試。
    batch_wait: BTreeMap<String, Millis>,
    /// AI 做事的資料夾（`<資料檔名>-work/`）與工人的執行資料夾（跟巡查派工同一個）：改版工作的題目檔、答案檔
    /// 放前者；後者只用來搬開別的資料檔留下的對話紀錄與底（`claim_work`）。沒設時改版那幾格停下等你。
    work: Option<(PathBuf, PathBuf)>,
    /// 上一輪的時間；剛起來是 `None`。
    last_tick: Option<Millis>,
    /// 最近一次「隔很久才回來」的那一輪的時間：時限的起點最早算到這裡。
    back_at: Millis,
    /// 一輪處理要做的事最多花多久（預設 `CLAIM_BUDGET`，測試可以改）。
    claim_budget: Duration,
    /// 上一輪因為上限停下時，最後做的那一筆：這一輪從它後面開始。整輪做完是 `None`。
    resume_after: Option<EffectId>,
    /// 怎麼看電腦擠不擠。沒設時永遠不擠。
    look: Box<dyn Fn() -> Load + Send>,
    /// 上一輪看到的。
    load: Load,
    /// 每次執行期間電腦擠了多久。
    slack: Slack,
}

impl<S: Store, H: Hand, O: Outside> Engine<S, H, O> {
    pub fn new(store: S, reader: Reader, hand: H, outside: O, tables: PathBuf) -> Self {
        Engine {
            store,
            reader,
            hand,
            outside,
            tables,
            parked: BTreeSet::new(),
            no_push: BTreeSet::new(),
            no_start: BTreeSet::new(),
            no_timeout: BTreeSet::new(),
            leftover_wait: BTreeMap::new(),
            asking: None,
            ask_wait: BTreeMap::new(),
            batch_wait: BTreeMap::new(),
            work: None,
            last_tick: None,
            back_at: Millis::MIN,
            claim_budget: CLAIM_BUDGET,
            resume_after: None,
            look: Box::new(|| Load::Free),
            load: Load::Free,
            slack: Slack::default(),
        }
    }

    /// 設怎麼看電腦擠不擠，每輪看一次。
    pub fn with_crowd(mut self, look: impl Fn() -> Load + Send + 'static) -> Self {
        self.look = Box::new(look);
        self
    }

    /// 打開背景補答。只有 `foreman run` 叫。
    pub fn with_asking(mut self, table: Snapshot) -> Self {
        self.asking = Some(table);
        self
    }

    /// 設 AI 做事的資料夾（改版工作的題目檔、答案檔放這裡）與工人的執行資料夾（要跟巡查派工用的同一個）。
    pub fn with_work(mut self, work: PathBuf, runs: PathBuf) -> Self {
        self.work = Some((work, runs));
        self
    }

    /// 換掉一輪處理要做的事的時間上限（測試用）。
    pub fn with_claim_budget(mut self, budget: Duration) -> Self {
        self.claim_budget = budget;
        self
    }

    /// 兩輪之間換掉時間上限（測試用）。
    pub fn set_claim_budget(&mut self, budget: Duration) {
        self.claim_budget = budget;
    }

    /// 拿 hand 本身（看它自己的報告）。
    pub fn hand(&self) -> &H {
        &self.hand
    }

    /// 改 hand 本身的設定（`claude-check` 第 8 項換 AI 的環境變數）。
    pub fn hand_mut(&mut self) -> &mut H {
        &mut self.hand
    }

    /// 一輪巡查。時間由叫它的一方傳（測試傳固定的）。只有寫入的執行緒停了（`Closed`，或列完清單後
    /// 等磁碟出錯）回 `Err`。
    #[expect(
        clippy::too_many_lines,
        reason = "巡查一輪的每一步照順序排在這裡，先後是刻意的，拆開就看不出來"
    )]
    pub fn tick(&mut self, now: Millis) -> Result<Report, StoreError> {
        let began = Instant::now();
        let wrote = self.store.spent();
        let mut report = Report::default();
        if self
            .last_tick
            .is_none_or(|last| now.saturating_sub(last) > BACK_GAP)
        {
            self.back_at = now;
            self.slack.forget_all();
        }
        self.last_tick = Some(now);
        let load = (self.look)();
        self.slack.see(now, matches!(load, Load::Crowded(_)));
        if std::mem::discriminant(&load) != std::mem::discriminant(&self.load) {
            report.crowd = Some(load.clone());
        }
        self.load = load;
        let mut rows = match self.reader.open_effects() {
            Ok(rows) => rows,
            Err(e) => {
                report.errors.push(format!("列不出要做的事：{e}"));
                Vec::new()
            }
        };
        // 清單上的都在列清單之前寫進去：先確認它們真的在磁碟上，再去做對外的事（檔頭「列完清單後等一次磁碟」）。
        // 拿掉這行或搬到列清單之前，tests/power_loss.rs 會紅。
        self.store.flush()?;
        // 輪流起頭：上一輪停在哪一筆，這一輪從它後面開始，輪完一圈再從頭（列出來時已照編號排）。
        if let Some(after) = self.resume_after {
            let head = rows.partition_point(|r| r.id <= after);
            rows.rotate_left(head);
        }
        let mut last_done: Option<EffectId> = None;
        let mut cut = false;
        for (i, row) in rows.iter().enumerate() {
            if self.parked.contains(&row.id) {
                report.parked += 1;
                continue;
            }
            // 這一輪處理要做的事已經花滿上限：剩下的留在資料檔，下一輪從這裡接著做，一輪才有上限。
            // 每輪至少做一筆：列清單本身就很慢時也不會一筆都做不到。
            if last_done.is_some() && began.elapsed() >= self.claim_budget {
                let rest = &rows[i..];
                let parked_rest = rest.iter().filter(|r| self.parked.contains(&r.id)).count();
                // 放著不理的照樣數進 `parked`（跟沒被切斷的輪一樣），其餘才算留到下一輪。
                report.parked += u32::try_from(parked_rest).unwrap_or(u32::MAX);
                report.deferred = u32::try_from(rest.len() - parked_rest).unwrap_or(u32::MAX);
                self.resume_after = last_done;
                cut = true;
                break;
            }
            last_done = Some(row.id);
            let outcome = match self.claim(now, row) {
                Ok(o) => o,
                Err(StoreError::Closed) => return Err(StoreError::Closed),
                Err(e) => Outcome::Retry(e.to_string()),
            };
            let say = |why: &str| format!("第 {} 筆（工作 {}）：{why}", row.id, row.job);
            match outcome {
                Outcome::Done | Outcome::Stale => {
                    match self.store.mark_done(row.id) {
                        Ok(()) if matches!(outcome, Outcome::Done) => report.done += 1,
                        Ok(()) => report.stale += 1,
                        Err(StoreError::Closed) => return Err(StoreError::Closed),
                        // 列出之後那一列不見了（只有繞過程式刪資料才會）：不再理它。
                        Err(e @ StoreError::NoSuchEffect(_)) => {
                            self.parked.insert(row.id);
                            report.errors.push(say(&e.to_string()));
                        }
                        // 下一輪會再做一次這一筆再標：程式格子靠先查不重做，交給 hand 的靠它的約定。
                        Err(e) => report.errors.push(say(&format!("標不了做完：{e}"))),
                    }
                }
                Outcome::NotYet => report.not_yet += 1,
                Outcome::Park(why) => {
                    self.parked.insert(row.id);
                    report.parked += 1;
                    report.errors.push(say(&why));
                }
                Outcome::Unreadable(job) => {
                    if !report.unreadable.contains(&job) {
                        report.unreadable.push(job);
                    }
                }
                Outcome::Retry(why) => report.errors.push(say(&why)),
            }
        }
        if !cut {
            self.resume_after = None;
        }
        report.claim_errors = report.errors.iter().cloned().collect();
        report.claims_ms = millis(began.elapsed());
        match self.reader.waiting_parents() {
            Ok(parents) => {
                for p in parents {
                    self.push(&p, &mut report)?;
                }
            }
            Err(e) => report.errors.push(format!("列不出等子工作的工作：{e}")),
        }
        let handing = Instant::now();
        self.hand.tick(now);
        report.hand_ms = millis(handing.elapsed());
        self.hand.report_into(&mut report);
        // 停在收尾的：AI 做得了的剩事收進小事清單、時候沒到的開成工作，一輪最多一件；清單湊滿就開一批。
        self.open_leftovers(now, &mut report)?;
        self.ask_owed(now, &mut report)?;
        self.open_batch(now, &mut report)?;
        // 統籌工作有還沒看過的事就叫一次 AI。放在收結果後面：剛看完的先記成看過，才不會重叫。
        self.wake_leads(now, &mut report)?;
        // 工人剛交回的先收，再判開始與逾時。
        self.push_starts(now, &mut report)?;
        self.check_timeouts(now, &mut report)?;
        // 網頁上按了先等 10 秒的選擇：到時的送出（計時在這裡，關掉網頁照樣送）。
        crate::web::press::held::fire_due(&self.reader, &self.store, now, &mut report)?;
        // AI 問的題到期：退得掉的照預設答；排在 10 秒那些後面，剛選的先送出、不被預設蓋掉。
        self.expire_questions(now, &mut report)?;
        let wrote_now = self.store.spent();
        report.writes = (
            wrote_now.0.saturating_sub(wrote.0),
            millis(wrote_now.1.saturating_sub(wrote.1)),
        );
        // 不等回覆：讓這一輪寫的在兩輪中間的空檔進磁碟，下一輪開頭那次多半不用等。
        self.store.flush_soon();
        Ok(report)
    }

    /// AI 問的題過期了的逐題送 `QuestionWrite::Due`（寫入那邊再驗一次）：退得掉的照預設答，
    /// 退不掉的、期限前按了晚點提醒的把卡拿回來。為什麼不會答兩次：寫入條件含「還沒答」，答與送「答完」在同一筆交易；
    /// 砍在交易前，下一輪重列；砍在交易後，題已答、不會再列出來（`tests/engine_crash.rs` 守）。
    /// 只有寫入那支停了（`Closed`）回 `Err`，其他錯一題一句記進報告，下一輪再來。
    fn expire_questions(&mut self, now: Millis, report: &mut Report) -> Result<(), StoreError> {
        let due = match self.reader.questions_due(now) {
            Ok(rows) => rows,
            Err(e) => {
                report.errors.push(format!("列不出到期的題：{e}"));
                return Ok(());
            }
        };
        for (job, question) in due {
            match self
                .store
                .question(QuestionWrite::Due { job, question, now })
            {
                Ok(QuestionDone::Answered(a)) => report.fired.push(format!(
                    "題目到期：工作 {job} 第 {question} 題照預設答了（第 {} 版）",
                    a.version
                )),
                Ok(QuestionDone::Kept { .. }) => report.fired.push(format!(
                    "題目到期：工作 {job} 第 {question} 題退不掉，拿回晚點提醒的卡"
                )),
                Ok(QuestionDone::Nothing) => {}
                Err(StoreError::Closed) => return Err(StoreError::Closed),
                Err(e) => report.errors.push(format!(
                    "工作 {job} 第 {question} 題到期寫不進去，下一輪再試：{e}"
                )),
            }
        }
        Ok(())
    }

    /// 按過開始、在等開始的每件問 `gate`：可以就送開始，要等的被取消就送停下，其餘跳過；放著等的（`waits`）條件到了送 `Arrive`。
    /// 兩種一起照條件到的時間、再照編號排：一份讀數只放一件時，等最久的先開始。
    /// 額度或開關不准時，已經記過「到了」的不送，省掉每秒一次被拒的寫入；准不准真正算數的是寫入那邊的重驗。
    /// 寫入那邊再驗一次；被拒不算錯（條件剛好變了），下一輪再看；表跟工作對不上的記一次錯、之後不再送。
    fn push_starts(&mut self, now: Millis, report: &mut Report) -> Result<(), StoreError> {
        let candidates = match self.reader.start_candidates() {
            Ok(c) => c,
            Err(e) => {
                report.errors.push(format!("列不出等開始的工作：{e}"));
                return Ok(());
            }
        };
        let met = match self.reader.waits_met(now) {
            Ok(m) => m,
            Err(e) => {
                report.errors.push(format!("列不出條件到了的工作：{e}"));
                Vec::new()
            }
        };
        let mut free = self.free_to_start(now, report);
        let mut turns: Vec<(Millis, JobId, Turn)> = Vec::new();
        for c in candidates {
            match gate(&c.waits, c.not_before, now) {
                Gate::Go if free => match self.reader.start_due_at(c.job) {
                    Ok(at) => turns.push((at, c.job, Turn::Start)),
                    Err(e) => report.errors.push(format!("工作 {}：{e}", c.job)),
                },
                Gate::Cancelled { count } => turns.push((0, c.job, Turn::Stop(count))),
                Gate::Go | Gate::Wait => {}
            }
        }
        turns.extend(met.iter().map(|m| {
            let quiet = m.noted && !m.gone;
            (m.at, m.job, Turn::Arrive { quiet })
        }));
        turns.sort_by_key(|(at, job, _)| (*at, *job));
        for (_, job, turn) in turns {
            let needs_free = matches!(turn, Turn::Start | Turn::Arrive { quiet: true });
            if self.no_start.contains(&job) || (needs_free && !free) {
                continue;
            }
            let sent = match turn {
                Turn::Arrive { .. } => match self.store.wait(WaitWrite::Arrive { job }) {
                    Ok(WaitDone::Applied(a)) => Ok(Some(*a)),
                    Ok(WaitDone::Held { .. }) => Ok(None),
                    Err(e) => Err(e),
                },
                Turn::Start => {
                    let act = Act::new(job, Event::Start, Actor::Program);
                    self.store.apply(act).map(Some)
                }
                Turn::Stop(count) => {
                    let event = Event::AfterCancelled { count };
                    let act = Act::new(job, event, Actor::Program);
                    self.store.apply(act).map(Some)
                }
            };
            match sent {
                Ok(None) => {}
                Ok(Some(a)) => {
                    match a.job.status {
                        Status::WaitingYou {
                            why: Why::AfterCancelled { .. },
                            ..
                        } => report.held.push(job),
                        _ if matches!(turn, Turn::Start) => report.started.push(job),
                        Status::Running { .. } if a.place == Place::ThisWeek => {
                            report.started.push(job);
                        }
                        _ => report
                            .fired
                            .push(format!("工作 {job} 在等的條件到了，回到本週")),
                    }
                    free = self.free_to_start(now, report);
                }
                Err(e) => {
                    if self.note_refusal(job, e, report)? {
                        self.no_start.insert(job);
                    }
                }
            }
        }
        Ok(())
    }

    /// 現在能不能由程式自己開始一件（`store/pace.rs`）；讀不出來當不能，記一次錯。
    fn free_to_start(&self, now: Millis, report: &mut Report) -> bool {
        match self.reader.may_start(now) {
            Ok(r) => r.is_ok(),
            Err(e) => {
                report.errors.push(format!("查不出現在能不能自己開始：{e}"));
                false
            }
        }
    }

    /// 停在開著的子工作格、底下有還沒給 AI 看過的事的，叫 AI 起來看（`store/wake.rs`；寫入那邊同一筆交易再算一次）。
    /// 步驟表沒寫叫醒用的提示詞（格式 15 以前開的）不叫。讀不回來的跳過，出錯只記那一件。
    fn wake_leads(&mut self, now: Millis, report: &mut Report) -> Result<(), StoreError> {
        let leads = match self.reader.open_leads() {
            Ok(ids) => ids,
            Err(e) => {
                report.errors.push(format!("列不出統籌工作：{e}"));
                return Ok(());
            }
        };
        for id in leads {
            let due = match self.reader.job(id) {
                Ok(Some(Read::Ok(r))) => {
                    let step = |s: usize| r.table.as_ref().and_then(|t| t.steps.get(s));
                    let asks = matches!(r.row.job.status, Status::WaitingChildren { step: s, .. }
                        if matches!(step(s).map(|s| &s.body), Some(Body::Children { wake: Some(_), .. })));
                    if !asks {
                        continue;
                    }
                    self.reader.wake_due(now, id, &r.row.job)
                }
                Ok(Some(Read::Unreadable(u))) => {
                    if !report.unreadable.contains(&u.id) {
                        report.unreadable.push(u.id);
                    }
                    continue;
                }
                Ok(None) => continue,
                Err(e) => Err(e),
            };
            let why = match due {
                Ok(why) if why.is_empty() => continue,
                Ok(why) => why,
                Err(e) => {
                    report.errors.push(format!("工作 {id}：{e}"));
                    continue;
                }
            };
            let act = Act::new(id, Event::Wake { why }, Actor::Program);
            if let Err(e) = self.store.apply(act) {
                self.note_refusal(id, e, report)?;
            }
        }
        Ok(())
    }

    /// 挑一件程式現在可以接手的剩事，收進小事清單或開成小修。一輪最多送一次寫入：一次剩很多件時不拖長這一輪，下一輪接著開。
    /// 開不成的那件隔 `LEFTOVER_AGAIN` 再試，先輪後面的。
    fn open_leftovers(&mut self, now: Millis, report: &mut Report) -> Result<(), StoreError> {
        let items = match self.reader.leftovers_to_open() {
            Ok(items) => items,
            Err(e) => {
                let why = format!("列不出要自動開成工作的剩事：{e}");
                report.errors.push(why);
                return Ok(());
            }
        };
        self.leftover_wait.retain(|_, until| now < *until);
        let next = items
            .into_iter()
            .find(|i| !self.leftover_wait.contains_key(i));
        let Some(item) = next else {
            return Ok(());
        };
        match self.store.leftover(LeftoverWrite::Open { item }) {
            Ok(LeftoverDone::Opened { job, .. }) => report.opened.push(job),
            Ok(LeftoverDone::Held { .. }) => {
                self.leftover_wait.insert(item, now + LEFTOVER_AGAIN);
            }
            // 其他的不會從這個要求回。
            Ok(_) => {}
            Err(StoreError::Closed) => return Err(StoreError::Closed),
            Err(e) => {
                self.leftover_wait.insert(item, now + LEFTOVER_AGAIN);
                let why = format!("剩下的事 {item} 開不成工作：{e}");
                report.errors.push(why);
            }
        }
        Ok(())
    }

    /// 挑一件結束了還沒回答以後怎麼防的，開一件補答工作。開不成的隔 `ASK_AGAIN` 再試，先輪後面的。
    fn ask_owed(&mut self, now: Millis, report: &mut Report) -> Result<(), StoreError> {
        let Some(table) = &self.asking else {
            return Ok(());
        };
        let owed = match self.reader.prevent_to_ask() {
            Ok(owed) => owed,
            Err(e) => {
                report
                    .errors
                    .push(format!("列不出要補問以後怎麼防的工作：{e}"));
                return Ok(());
            }
        };
        self.ask_wait.retain(|_, until| now < *until);
        let Some(job) = owed.into_iter().find(|j| !self.ask_wait.contains_key(j)) else {
            return Ok(());
        };
        match self.store.open_ask(job, table.clone()) {
            Ok(Some(ask)) => report.opened.push(ask),
            Ok(None) => {}
            Err(StoreError::Closed) => return Err(StoreError::Closed),
            Err(e) => {
                self.ask_wait.insert(job, now + ASK_AGAIN);
                report.errors.push(format!("工作 {job} 開不成補答：{e}"));
            }
        }
        Ok(())
    }

    /// 小事清單湊滿一批的，挑一個專案開成一件小修。開不成的專案隔 `LEFTOVER_AGAIN` 再試，先輪別的。
    fn open_batch(&mut self, now: Millis, report: &mut Report) -> Result<(), StoreError> {
        let ready = match self.reader.chores_ready(now) {
            Ok(ready) => ready,
            Err(e) => {
                report
                    .errors
                    .push(format!("看不出小事清單要不要開一批：{e}"));
                return Ok(());
            }
        };
        self.batch_wait.retain(|_, until| now < *until);
        let next = (ready.into_iter()).find(|p| !self.batch_wait.contains_key(p));
        let Some(project) = next else {
            return Ok(());
        };
        let again = now + LEFTOVER_AGAIN;
        let write = LeftoverWrite::Batch {
            project: project.clone(),
        };
        match self.store.leftover(write) {
            Ok(LeftoverDone::Batched { job }) => report.opened.push(job),
            Ok(LeftoverDone::Stuck) => {
                self.batch_wait.insert(project, again);
            }
            Ok(_) => {}
            Err(StoreError::Closed) => return Err(StoreError::Closed),
            Err(e) => {
                let why = format!("專案 {project} 的小事湊不成一批：{e}");
                report.errors.push(why);
                self.batch_wait.insert(project, again);
            }
        }
        Ok(())
    }

    /// 還沒結束的每次執行：在跑、從起點算已經滿了時限（沒寫的用預設值），就送沒做完。
    fn check_timeouts(&mut self, now: Millis, report: &mut Report) -> Result<(), StoreError> {
        let runs = match self.reader.open_runs() {
            Ok(r) => r,
            Err(e) => {
                report.errors.push(format!("列不出在跑的執行：{e}"));
                return Ok(());
            }
        };
        let open: BTreeSet<_> = runs.iter().map(|r| (r.job, r.run)).collect();
        self.slack.keep(|run| open.contains(&run));
        if runs.is_empty() {
            return Ok(());
        }
        let handed = match self.reader.handed_times() {
            Ok(h) => h,
            Err(e) => {
                report.errors.push(format!("查不到交給工人的時間：{e}"));
                return Ok(());
            }
        };
        for r in runs {
            if self.no_timeout.contains(&(r.job, r.run)) {
                continue;
            }
            let readable = match self.reader.job(r.job) {
                Ok(Some(Read::Ok(x))) => x,
                // 讀不回來、不見了的跳過（領要做的事那段已經記了）。
                Ok(_) => continue,
                Err(e) => {
                    report.errors.push(format!("工作 {}：{e}", r.job));
                    continue;
                }
            };
            if !readable.row.job.is_running(r.step, r.run) {
                continue;
            }
            let body = readable.table.as_ref().and_then(|t| t.steps.get(r.step));
            let (limit, since) = match body.map(|s| &s.body) {
                // 有人看的 AI 格子沒寫時限就不判：改由另一個 AI 每做滿 `LONG_MIN` 分鐘看一次（`worker/stall.rs`）。
                Some(Body::Ai { .. } | Body::Children { wake: Some(_), .. }) => {
                    let Some(limit) = (readable.table.as_ref()).and_then(|t| ai_limit(t, r.step))
                    else {
                        continue;
                    };
                    match handed.get(&(r.job, r.run)) {
                        Some(at) => (limit, *at),
                        // 還沒交給工人：排隊的時間不算。
                        None => continue,
                    }
                }
                Some(Body::Program {
                    action,
                    timeout_min,
                    ..
                }) if actions::in_background(action) => match handed.get(&(r.job, r.run)) {
                    Some(at) => (timeout_min.unwrap_or(DEFAULT_PROGRAM_MIN), *at),
                    // 還沒交出去：排隊的時間不算。
                    None => continue,
                },
                Some(Body::Program {
                    timeout_min: Some(m),
                    ..
                }) => (*m, r.started_at),
                _ => continue,
            };
            let since = since.max(self.back_at);
            let given = i64::from(limit).saturating_mul(60_000);
            // 電腦擠的時候不算，最多多給一倍。拿掉它 tests/engine_start.rs「一直擠」那支會紅。
            let slack = self.slack.of((r.job, r.run), given);
            if now.saturating_sub(since) < given.saturating_add(slack) {
                continue;
            }
            let act = Act::new(
                r.job,
                Event::Broken {
                    run: r.run,
                    reason: too_long(limit, slack),
                },
                Actor::Program,
            );
            match self.store.apply(act) {
                Ok(_) => report.timed_out.push((r.job, r.run)),
                Err(e) => {
                    if self.note_refusal(r.job, e, report)? {
                        self.no_timeout.insert((r.job, r.run));
                    }
                }
            }
        }
        Ok(())
    }

    /// 巡查自己送的開始、停下、逾時被拒：照表不收（條件剛好變了、剛好交回了）不算錯；
    /// 表跟工作對不上（重送結果不會變）記成錯、回 `true`；讀不回來的記一筆；`Closed` 整輪停；
    /// 其他記成錯，下一輪再看。
    fn note_refusal(
        &mut self,
        job: JobId,
        e: StoreError,
        report: &mut Report,
    ) -> Result<bool, StoreError> {
        match e {
            StoreError::Closed => return Err(StoreError::Closed),
            StoreError::Refused(Refusal::TableBroken { detail }) => {
                report
                    .errors
                    .push(format!("工作 {job}：步驟表跟工作對不上：{detail}"));
                return Ok(true);
            }
            StoreError::Refused(_) => {}
            StoreError::BadState { .. }
            | StoreError::BadSnapshot(_)
            | StoreError::NoSuchSnapshot(_) => {
                if !report.unreadable.contains(&job) {
                    report.unreadable.push(job);
                }
            }
            other => report.errors.push(format!("工作 {job}：{other}")),
        }
        Ok(false)
    }

    /// 大工作那一批子工作都結束了、能往下走，就送「子工作都結束了」。只有 `Closed` 回 `Err`。
    fn push(&mut self, p: &WaitingParent, report: &mut Report) -> Result<(), StoreError> {
        if p.total == 0 || p.open > 0 || !place::may_go(p.place, p.started) {
            return Ok(());
        }
        if self.no_push.contains(&(p.job, p.run)) {
            return Ok(());
        }
        let act = Act::new(
            p.job,
            Event::ChildrenDone {
                run: p.run,
                cancelled: p.cancelled,
            },
            Actor::Program,
        );
        let say = |why: &str| format!("推工作 {} 往下走：{why}", p.job);
        match self.store.apply(act) {
            Ok(_) => report.pushed += 1,
            // 列出之後被取消、換了編號、移出本週：下一輪再看。
            Err(StoreError::Refused(
                Refusal::StaleRun { .. } | Refusal::Finished | Refusal::NotNow,
            )) => {}
            Err(
                StoreError::BadState { .. }
                | StoreError::BadSnapshot(_)
                | StoreError::NoSuchSnapshot(_),
            ) => {
                if !report.unreadable.contains(&p.job) {
                    report.unreadable.push(p.job);
                }
            }
            Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => {
                report.errors.push(say(&e.to_string()))
            }
            Err(StoreError::Closed) => return Err(StoreError::Closed),
            // 重送結果不會變（例如表跟工作對不上）：同一次執行不再推。
            Err(e) => {
                self.no_push.insert((p.job, p.run));
                report.errors.push(say(&e.to_string()));
            }
        }
        Ok(())
    }

    /// 處理一筆，回它的去向。外層的 `Err` 只有讀資料檔本身出錯（下一輪再來）與 `Closed`。
    #[expect(
        clippy::too_many_lines,
        reason = "領一筆要做的事：先核對還該不該做，再依格子的種類交給誰，每個出口都回去向"
    )]
    fn claim(&mut self, now: Millis, row: &EffectRow) -> Result<Outcome, StoreError> {
        let effect = match &row.effect {
            Ok(e) => e,
            // 檔被繞過程式改壞：不標做完，留著給人看。
            Err(why) => return Ok(Outcome::Retry(format!("讀不懂：{why}"))),
        };
        // 現在該是什麼狀態，這筆才還要做。
        let (step, run, entry, expect) = match *effect {
            // 叫停不管工作現在怎樣都照做，不讀工作（讀不回來的工作也照交）。
            // 先放棄那一次執行開的、還沒結束的子工作，都放完才交給 hand。
            Effect::Stop { run, .. } => {
                if let Some(o) = self.drop_children(row.job, run)? {
                    return Ok(o);
                }
                return Ok(match self.hand.stop(now, row.job, run) {
                    Dispatch::Done => Outcome::Done,
                    Dispatch::NotYet => Outcome::NotYet,
                });
            }
            Effect::Run { step, run, entry } => (step, run, entry, None),
            Effect::OpenChildren {
                step, run, entry, ..
            } => (
                step,
                run,
                entry,
                Some(Status::WaitingChildren {
                    step,
                    run,
                    open: false,
                }),
            ),
        };
        let readable = match self.reader.job(row.job)? {
            None => return Ok(Outcome::Park(format!("沒有工作 {}", row.job))),
            Some(Read::Unreadable(u)) => return Ok(Outcome::Unreadable(u.id)),
            Some(Read::Ok(r)) => r,
        };
        // 領之前比執行編號（要在用到表之前：做完、取消的工作讀回來沒有表）。
        let still = match &expect {
            Some(status) => readable.row.job.status == *status,
            None => readable.row.job.is_running(step, run),
        };
        if !still {
            return Ok(Outcome::Stale);
        }
        if let Effect::OpenChildren { children, .. } = effect {
            // 大工作移出本週不換編號，比編號擋不到，要問去處。
            if !place::may_go(readable.row.place, readable.row.started) {
                return Ok(Outcome::NotYet);
            }
            return self.open_children(row, run, children);
        }
        let found = readable.table.as_ref().and_then(|t| t.steps.get(step));
        let id = found.map_or(String::new(), |s| s.id.clone());
        let (action, script) = match found.map(|s| &s.body) {
            Some(Body::Ai { .. } | Body::Children { wake: Some(_), .. }) => {
                return Ok(match self.hand.start(now, row.job, step, run, entry) {
                    Dispatch::Done => Outcome::Done,
                    Dispatch::NotYet => Outcome::NotYet,
                });
            }
            // 要跑很久的動作交給另一支程式，跟 AI 格子同一條路：巡查不等它。
            Some(Body::Program { action, .. }) if actions::in_background(action) => {
                return Ok(match self.hand.start(now, row.job, step, run, entry) {
                    Dispatch::Done => Outcome::Done,
                    Dispatch::NotYet => Outcome::NotYet,
                });
            }
            Some(Body::Program { action, script, .. }) => (action.clone(), script.clone()),
            _ => return Ok(Outcome::Park(format!("第 {step} 格不是 AI 或程式格子"))),
        };
        // 腳本的內容在凍結裡（開工作那一刻讀的），不重讀檔。
        let files = match &script {
            None => None,
            Some(_) => match self.reader.frozen(&readable.row.fingerprint) {
                Ok(f) => Some(f.files),
                Err(StoreError::Db(e)) => return Ok(Outcome::Retry(e)),
                Err(_) => return Ok(Outcome::Unreadable(row.job)),
            },
        };
        let script = match (&script, &files) {
            (Some(path), Some(files)) => match files.get(path) {
                Some(text) => Some(program::Script { path, text }),
                None => return Ok(Outcome::Park(format!("凍結裡沒有腳本 {path}"))),
            },
            _ => None,
        };
        if action.starts_with("upgrade-") {
            // 改版的四格要讀寫資料檔與 AI 的資料夾，直接回巡查的去向。
            return upgrade::run(self, &action, &readable, run, entry, now);
        }
        // 查詞的格子多讀它要查的；別的動作用不到。
        let reads = match found.map(|s| &s.body) {
            Some(Body::Program { reads, .. }) if action == CHECK_WORDS => reads.as_slice(),
            _ => &[],
        };
        let gave = match self.reader.to_check(&readable.row, reads) {
            Ok(gave) => gave,
            Err(StoreError::BadState { .. }) => return Ok(Outcome::Unreadable(row.job)),
            Err(e) => return Ok(Outcome::Retry(e.to_string())),
        };
        let own = readable.row.own_words();
        let sets = match found.map(|s| &s.body) {
            Some(Body::Program { sets, .. }) => sets.as_slice(),
            _ => &[],
        };
        let turn = program::Turn {
            job: row.job,
            id: &id,
            run,
            entry,
            script,
            sets,
            gave: &gave,
            own: &own,
        };
        let done = match program::run(&mut self.outside, &action, &turn) {
            Ok(d) => d,
            Err(why) => return Ok(Outcome::Retry(format!("對外動作出錯：{why}"))),
        };
        let act = Act {
            said: done.said,
            ..Act::new(row.job, done.event, Actor::Program)
        };
        outcome_of(row.job, self.store.apply(act).map(|_| ()))
    }

    /// 程式送一件事給資料檔，照結果分去向。
    fn send(&self, job: JobId, event: Event) -> Result<Outcome, StoreError> {
        let act = Act::new(job, event, Actor::Program);
        outcome_of(job, self.store.apply(act).map(|_| ()))
    }
}

/// 做太久的原因。`slack` 是電腦擠、沒算進去的毫秒：不到 1 分鐘不提。
fn too_long(limit: u32, slack: Millis) -> String {
    let minutes = slack / 60_000;
    let more = if minutes == 0 {
        String::new()
    } else if minutes >= i64::from(limit) {
        format!("（電腦忙，已經多給 {minutes} 分鐘）")
    } else {
        format!("（電腦忙的 {minutes} 分鐘沒算進去）")
    };
    format!("做超過時限 {limit} 分鐘{more}")
}

/// 程式送給資料檔的寫入結果分去向（`send` 與改版那幾格共用）。
fn outcome_of(job: JobId, result: Result<(), StoreError>) -> Result<Outcome, StoreError> {
    Ok(match result {
        Ok(()) => Outcome::Done,
        // 列出之後工作被取消、換了編號：這筆本來就不該做了。
        Err(StoreError::Refused(
            Refusal::StaleRun { .. } | Refusal::Finished | Refusal::NotNow,
        )) => Outcome::Stale,
        Err(
            StoreError::BadState { .. }
            | StoreError::BadSnapshot(_)
            | StoreError::NoSuchSnapshot(_),
        ) => Outcome::Unreadable(job),
        Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => Outcome::Retry(e.to_string()),
        Err(StoreError::Closed) => return Err(StoreError::Closed),
        // 重送結果不會變（表跟工作對不上、沒有這件），或照理不會出現的（程式送的事不比版本號）。
        Err(e) => Outcome::Park(e.to_string()),
    })
}

impl<S: Store, H: Hand, O: Outside> Engine<S, H, O> {
    /// 開一批子工作。每件：表名只收小寫英文、數字、`-` → 表名發布過就用登記的現行版，不讀資料夾
    /// （檔案改了沒發布，子工作照舊用現行版；子工作不跟著父工作用試用版）→ 沒發布過才讀放表資料夾裡的
    /// `<表名>.toml`（指到資料夾外面的連結拒絕）並凍結（提示詞、腳本也從同一個資料夾讀）→ 表裡的 `name`
    /// 要等於表名。任何一件不過就一件都不開，送「沒做完」讓大工作停下等你。全過才整批交給資料檔。
    /// 讀登記出錯（資料檔本身）、寫入時撞 `NotPublished`（讀到之後剛好有人發布）都下一輪重來。
    fn open_children(
        &mut self,
        row: &EffectRow,
        run: u64,
        children: &[ChildSpec],
    ) -> Result<Outcome, StoreError> {
        let mut batch = Vec::with_capacity(children.len());
        for (i, spec) in children.iter().enumerate() {
            // 有現行版就用它，不讀資料夾：檔案改了沒發布，子工作照舊用現行版。
            // 表名不合格的先不問（load_child 會擋）；凍結內容讀不回來算這件開不成。
            let published = if table::is_name(&spec.table) && !spec.table.is_empty() {
                match self.reader.published(&spec.table, false) {
                    Ok(p) => p.map(|(snap, frozen, _)| (snap, frozen)),
                    Err(e @ StoreError::BadSnapshot(_)) => {
                        let reason =
                            format!("子工作開不成：第 {} 件的表 {}：{e}", i + 1, spec.table);
                        return self.send(row.job, Event::Broken { run, reason });
                    }
                    Err(e) => return Ok(Outcome::Retry(e.to_string())),
                }
            } else {
                None
            };
            match self.load_child(spec, published) {
                Ok(child) => batch.push(child),
                Err(why) => {
                    let reason = format!("子工作開不成：第 {} 件{why}", i + 1);
                    return self.send(row.job, Event::Broken { run, reason });
                }
            }
        }
        let req = OpenChildren {
            effect: row.id,
            parent: row.job,
            run,
            children: batch,
        };
        Ok(match self.store.open_children(req) {
            // 已在開的那筆寫入裡標過做完，外層再標一次無害。
            Ok(Opened::Opened(_) | Opened::Already) => Outcome::Done,
            Ok(Opened::NotNow) => Outcome::NotYet,
            // 子工作那一邊不對（給的資料、表連走時對不上、認不出主線、會跳過核准計畫）：重送結果不會變，大工作停下等你。
            Err(
                e @ (StoreError::BadGiven(_)
                | StoreError::BadSnapshot(_)
                | StoreError::NoMainline { .. }
                | StoreError::NoRiskWhy { .. }),
            ) => {
                let reason = format!("子工作開不成：{e}");
                return self.send(row.job, Event::Broken { run, reason });
            }
            Err(StoreError::Refused(Refusal::TableBroken { detail })) => {
                let reason = format!("子工作開不成：子工作的表走不下去：{detail}");
                return self.send(row.job, Event::Broken { run, reason });
            }
            // 列出之後大工作被取消、換了編號。
            Err(StoreError::Refused(_)) => Outcome::Stale,
            Err(StoreError::BadState { .. }) => Outcome::Unreadable(row.job),
            // 讀到登記之後、寫進去之前剛好有人發布新版：重打一次結果會不一樣，下一輪重讀就對了。
            Err(e @ (StoreError::Db(_) | StoreError::Io(_) | StoreError::NotPublished { .. })) => {
                Outcome::Retry(e.to_string())
            }
            Err(StoreError::Closed) => return Err(StoreError::Closed),
            Err(e) => Outcome::Park(e.to_string()),
        })
    }

    /// 照清單的一件取表、驗給的資料。`published` 是登記的現行版（有就用它）；沒有才讀資料夾的檔、凍結。
    /// 不過回接在「第 i 件」後面的一句。
    fn load_child(
        &self,
        spec: &ChildSpec,
        published: Option<(snapshot::Snapshot, snapshot::Frozen)>,
    ) -> Result<NewChild, String> {
        let name = &spec.table;
        let title = Words::new(&spec.title).ok_or_else(|| "的標題是空白".to_string())?;
        // 清單可能是 AI 寫的：表名只收小寫英文、數字、`-`，不讓它指到資料夾外面。
        if name.is_empty() || !table::is_name(name) {
            return Err(format!("的表名 {name:?} 只能用小寫英文、數字、-"));
        }
        let (snapshot, frozen) = match published {
            Some(pair) => pair,
            None => self.freeze_from_folder(name)?,
        };
        if frozen.table.name != *name {
            return Err(format!(
                "的表 {name} 裡寫的 name 是 {}，跟表名對不上",
                frozen.table.name
            ));
        }
        // 資料檔開的時候還會再驗一次；這裡先驗，原因才寫得出是哪份表。
        if let Err(Refusal::BadGiven { detail }) =
            decide::new_job(&frozen.table, spec.facts.clone())
        {
            return Err(format!("給表 {name} 的資料不對：{detail}"));
        }
        Ok(NewChild {
            title,
            snapshot,
            given: spec.facts.clone(),
        })
    }

    /// 讀放表資料夾裡的 `<表名>.toml`、凍結（表名沒發布過時才走這裡）。
    fn freeze_from_folder(
        &self,
        name: &str,
    ) -> Result<(snapshot::Snapshot, snapshot::Frozen), String> {
        let file = format!("{name}.toml");
        let read = |rel: &str| read_under(&self.tables, rel);
        let text = read(&file).map_err(|e| match e {
            FileError::Missing => format!("的表 {name} 找不到"),
            FileError::Outside => format!("的表 {name} 是指到放表資料夾外面的連結"),
            FileError::NotText => format!("的表 {name} 不是 UTF-8 文字"),
            FileError::Unreadable(why) => format!("的表 {name} 讀不了：{why}"),
        })?;
        snapshot::freeze(&text, &read).map_err(|problems| {
            let all: Vec<String> = problems.iter().map(ToString::to_string).collect();
            format!("的表 {name} 有錯：{}", all.join("；"))
        })
    }

    /// 叫停前先放棄工作 `job` 第 `run` 次執行開的、還沒結束的子工作。每件都試一次，全部試完才看結果：
    /// 有狀態讀不回來、放不掉的回 `Park`；有其他錯回 `Retry`（下一輪整筆重來，放過的不會再放）；
    /// 只剩「還有剩下的事沒處理」放不掉的也回 `Park`（之後要人自己放棄那件，README 有寫）；都放完回 `None`。
    fn drop_children(&mut self, job: JobId, run: u64) -> Result<Option<Outcome>, StoreError> {
        let kids = self.reader.children(job, run)?;
        if kids.is_empty() {
            return Ok(None);
        }
        let Some(reason) = Words::new(&format!("跟著父工作 {job} 放棄")) else {
            return Ok(Some(Outcome::Park("放棄原因組不出來".to_string())));
        };
        let (mut stuck, mut errors, mut left) = (Vec::new(), Vec::new(), Vec::new());
        for kid in kids {
            let act = MoveAct {
                job: kid,
                mv: Move::Drop {
                    reason: reason.clone(),
                },
                actor: Actor::Program,
                grasp: None,
            };
            match self.store.move_job(act) {
                // 列出之後自己結束了：算已經結束。
                Ok(_) | Err(StoreError::Refused(Refusal::Finished)) => {}
                Err(StoreError::Closed) => return Err(StoreError::Closed),
                Err(StoreError::BadState { .. }) => stuck.push(kid),
                Err(StoreError::LeftoversOpen { .. }) => left.push(kid),
                Err(e) => errors.push(format!("子工作 {kid}：{e}")),
            }
        }
        Ok(if !stuck.is_empty() {
            Some(Outcome::Park(format!(
                "子工作 {stuck:?} 狀態讀不回來，放不掉"
            )))
        } else if !errors.is_empty() {
            Some(Outcome::Retry(format!(
                "子工作沒放完：{}",
                errors.join("；")
            )))
        } else if !left.is_empty() {
            Some(Outcome::Park(format!(
                "子工作 {left:?} 還有剩下的事沒處理，放不掉"
            )))
        } else {
            None
        })
    }
}
