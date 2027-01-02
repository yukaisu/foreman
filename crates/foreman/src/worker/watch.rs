//! 看著工人：巡查領到「叫 AI 做某一格」就起一個工人，每一輪收它交回的結果與回報，
//! 工人沒交結果就不見了、或卡住不回報，確認它真的停了才重派。巡查把它當成 `engine::Hand` 用。
//!
//! 背景做的程式格子（動作名單標 `background`）走同一條路，只差第 6 步：派工單寫 `program-order.json`、
//! 起的是 `foreman program`（`cmd_program.rs`），結果是 `program-result.json`。回報、借出、不見了、過期、重開後核對都一樣，
//! 所以「同一件工作最多一個工人」也管到它；起 AI 前要查的事（`gate.rs`，額度在那裡）只擋 AI 格子，不擋程式格子。
//! 看電腦放行（`queue.rs`）兩種都管：叫 AI 的，與跑檢查那兩個動作。
//!
//! 不變量：同一件工作任何時刻最多一個工人。擋在 `start_worker`：起之前先看系統這件工作還有哪些工人活著，
//! 有別次執行的就不起（請它收、下一秒再看）；問不到一律當成還有活著的。整支程式只有這個函式會起工人
//! （tests/only_one_place_starts_workers.rs 守）。單位名擋不住這件事：同名的才起不來，換了執行編號照樣起得來。
//! 活著的名單一輪只問系統一次（`alive_now`，綁這一輪的時間），起工人與巡工人共用；這一輪自己起的當場加進名單
//! （拿掉「加進名單」tests/watch_tick.rs 第 53 列會紅）。名單舊一點只會把剛死掉的當成還活著（會起工人的只有
//! 控制程式自己，同一份資料檔同時只有一支控制程式），結果是多等一輪才起，不會同一件工作起兩個。
//!
//! 一輪巡查（`tick`）的順序是固定的，改之前先讀：
//! 1. 先問系統這份資料檔的工人哪些還活著（一次問全部）。問不到：只收結果與回報，不判不見、不判過期、不收沒人管的。
//!    要核對的那一輪（見下面「重開後核對」）接著再問一次每個工人的主程序，也是一次問全部。
//! 2. 對每一筆還沒結束、借出去了的執行：先收結果檔，（要核對的那一輪）再核對，再收回報，最後才判不見了與過期。
//!    先收結果：工人交完結果才結束。活著的名單在看結果檔之前就問好了，名單上不在的工人一定在問之前就結束，
//!    結果檔（有的話）那時已經寫好，所以「不在名單上、也沒有結果檔」才算不見了。
//!    在活著的名單上、卻問不到主程序的，主程序在問之前就結束了：有交結果的話那時結果檔已經寫好、先收走；
//!    沒交結果的（被砍、系統正在收它底下剩的程式）那一輪不判，等它從名單上消失再判不見了。
//!    先收回報：不然控制程式自己慢了一拍，會把剛回報的工人當成過期。
//!    續期先在記憶體裡延後、這一輪判過期就照延後的算；整輪走完才把這一輪所有續期包成一次寫進資料檔（`ledger_many`，
//!    一個交易；控制程式自己寫的不等磁碟，見 `store/writer.rs` 檔頭）。那次寫失敗：記一筆錯，整批留著（`renew_retry`）下一輪跟新的一起再寫，下一輪判過期時
//!    期限取資料檔的與留著的較晚者（拿掉這條 tests/watch_tick.rs 第 57 列會紅）。重寫無害：續期只往後延。
//! 3. 名單裡活著、卻不屬於任何還沒結束的執行的單位（取消後沒收成的、編號換掉的舊工人）：請收一次（系統回成功為準，
//!    失敗下一輪再請），滿時限強制砍，砍完不再請、滿時限再砍。「請過了」只記在記憶體，重開後再請一次。
//!    請過卻沒收掉的（系統把要求弄丟）由滿時限強制砍接住，不靠每輪再請（tests/watch_tick.rs 第 20 列守）。
//!
//! 兩次被叫隔超過 `Config::away_grace`（或程式剛起來）算「補課」：那段時間是控制程式自己沒在看，
//! 不是工人沒回報，所以那一輪把還活著的工人都續期、不判過期，請收與等舊工人的計時也重新算。
//! 判斷放在每一輪第一次被叫的地方（`notice`）：巡查先交「叫 AI 做」才叫 `tick`，放在 `tick` 裡會晚一步。
//!
//! 重開後核對：借出時連同工人的主程序（程序編號＋啟動時間，跟系統要的）一起記進資料檔。剛起來或停過再回來的那一輪
//! （`notice` 判成補課時設 `recheck`），系統裡同名的工人主程序要是當初記的那一支才接回（`Report::adopted`）；
//! 不是的請收、照「工人不見了」重派（`Report::mismatched`）。問不到主程序時那一輪不收任何工人，下一輪再核對。
//!
//! AI 的資料夾：每件工作一個 `<work_root>/j<工作>/`，每次執行都在同一個（對話照資料夾存，換了接不回；下一格也要看得到
//! 上一格寫的檔）。旁邊放歸屬記號 `j<工作>.owner`（記這件工作在資料檔裡建立的時間）：重建資料檔後同號的新工作
//! 記號對不上，舊資料夾、舊的對話編號紀錄檔與舊的底（`j<工作>-base/`，工人取回改動時比對用，見 `collect.rs`）改名搬開
//! （`.old-<時間>`），不沿用別件工作的對話、檔與底（`prepare_work`）。
//!
//! 單位名裡分辨資料檔的那 8 個字從放執行資料夾的位置算（`name.rs`）。那個資料夾搬家、改名時，
//! 搬之前還活著的工人不在新名單裡，可能同一件工作多起一個：搬之前先停掉控制程式（裝成服務的話 `systemctl --user stop foreman`）、收掉所有 `foreman-` 開頭的工人。
//!
//! 刻意不處理（各由之後的功能接）：
//! - 起不來、問不到不設次數上限，回「還不行」由下一秒那一輪再來；同一個錯連續 2 分鐘時寫在首頁（`cmd_run.rs` 的 `Troubles`）。
//! - 舊的執行資料夾不清。同名的資料夾不是這次執行寫的（重建資料檔前留下的），起工人前搬到旁邊（`.old-<時間>`）。
//! - AI 自己叫系統另開一個單位跑的程序：照平常習慣下的指令已經擋掉（派工單的 `env_remove` 拿掉它找系統要用的兩個設定），
//!   在指令裡直接把設定加回去的由 `guard/control.rs` 擋；AI 自己寫程式去加的擋不住。
//! - 同時幾個工人沒有固定的上限：看電腦忙不忙決定隔多久放一件（`queue.rs`）。
//! - 舊的 AI 資料夾與對話編號紀錄檔不清（工作做完、取消後留著）。
//! - 升上來的舊工作沒有「每次執行」那一列：借出記不上，起了的工人會被當成沒人管收掉。
//! - 記憶體裡的東西（回報看到第幾次、第一次請收是幾點、請收成功過沒、送過被拒的）重啟就忘：第一輪是補課，全部續期；
//!   請收再送一次無害；被拒的再送一次也一樣被拒。
//! - 平常每秒那一輪不核對主程序：工人活著時系統不准同名的起第二個，會起這個名字的只有控制程式，
//!   同一份資料檔同時只有一支控制程式（開資料檔先拿鎖）。醒著時有人剛好在工人死掉那一秒手動起了同名的，
//!   照改前的路走：60 秒沒回報當成卡住、收掉重派。
//! - 讀不回來的工作，它的工人不核對（那種工作本來就送不進任何事）；結果送過被拒絕、那一列卻還開著的
//!   （資料對不上，每輪只記一筆錯）也不核對。
//! - 重開那一輪有一筆結果檔讀不到：核對留到下一輪，讀不到多久就每輪多問一次主程序，不設上限。
//! - 已經記了借出、卻沒記過主程序的（這個功能上線前起的工人）一律算對不上，收掉重派一次。

mod checkup_round;
mod stall_round;

use checkup_round::Gathering;
pub use checkup_round::{Checkups, Gather, check_dir};
pub use stall_round::{GatherLive, Stalls, stall_dir};

use super::collect::base_dir;
use super::editor::{self, Editor};
use super::gate::{self, Blocked, Gate, NO_ACCOUNT, NO_AGE_GATE_ROW, Why};
use super::handbook;
use super::helpers::{HELPERS_FILE, HelperLine, read_helpers_each};
use super::lead;
use super::lessons;
use super::message::{
    AiKind, AnsweredByChecks, Beat, CollectKind, EditorEdit, EditorTalk, FORMAT, Finish, Launch,
    ORDER_FILE, OnlyChecks, Order, OrderBrief, OrderCard, OrderChanges, OrderChangesPr,
    OrderCriteria, OrderGiven, OrderLessons, OrderMockup, OrderRead, OrderShots, OrderTitle,
    Outcome, Quota, RESULT_FILE, ReadError, SaidText, TookOver, read_ai_said, read_beat,
    read_finish, read_heard, read_json, read_order, run_dir, write_json, write_order, write_say,
};
use super::name::Names;
use super::outputs;
use super::parts;
use super::prevent::{AskedAbout, OrderPrevent};
use super::queue::{self, Kind, Queue};
use super::quote::check_quotes;
use super::repeat::Repeat;
use super::service::{Services, Started, WorkerCommand};
use super::talks::{read_talks, talks_path};
use crate::build_sweep;
use crate::cmd_stage::practice_only;
use crate::engine::program::check_words::{NEEDS_MOCKUP, words_in};
use crate::engine::program::github;
use crate::engine::program::github::NoMode;
use crate::engine::program::github::ci_log::{self, OrderCi};
use crate::engine::program::github::ci_now::CiAsk;
use crate::engine::program::github::title::{self, SaidTitle};
use crate::engine::program::message::{
    self as program_message, CheckPlace, FlakyBefore, OrderDropped, OrderGithub, OrderPick,
    OrderPr, OrderScript, OrderWorkspace, ProgramFinish, ProgramOrder, ProgramOutcome,
};
use crate::engine::program::runs_checks;
use crate::engine::program::workspace::collect::{CHANGED_LINES, OUTSIDE, UI_CHANGED};
use crate::engine::program::workspace::open::base_gone;
use crate::engine::program::workspace::rerun_mark;
use crate::engine::program::workspace::{CLEANUP, NEEDS_WORKSPACE};
use crate::engine::program::workspace::{cleanup, tidy};
use crate::engine::{self, Dispatch, Hand};
use crate::guard::prints::{Installed, Watch, before_path, watch_of};
use crate::guard::{
    self, ASKS_FILE, GuardSpec, Place, PlaceKind, home_dir, local, machine, read_asks_each,
};
use crate::only_you;
use crate::read_file::{self, Each, RUN_FILE_MAX, read_linked};
use crate::store::chat::RunChat;
use crate::store::codes::label;
use crate::store::denials::Denied;
use crate::store::facts::explains;
use crate::store::helpers::{self as helper_rows, HelperEnd, HelperNote};
use crate::store::opinion;
use crate::store::prevent_rows::{ASK_TABLE, Prevented, how_ended};
use crate::store::probe::{PROBE_PROJECT, next_steps, not_ready};
use crate::store::read::Reader;
use crate::store::risk::{self, Origin};
use crate::store::said::{CheckSaid, Gave, Handed, Said, checks_words_of};
use crate::store::snap::AccountRow;
use crate::store::stall::{Key as StallKey, Ring};
use crate::store::writer::Handle;
use crate::store::{
    AccountWrite, Act, Actor, JobId, JobRow, Ledger, LedgerAct, LoanEnd, Millis, OrderSettle,
    PlacedFile, PlanStops, PrEnd, PrSaid, ProcId, Project, Read, Readable, RunRow, StoreError,
    Tidy, TidyState, TidyWrite, asks_here, is_plan_review, said_before,
};
use crate::workspace::RefError;
use crate::workspace::{self, Places};

/// 收尾那格問 GitHub 合併了沒，連續回錯多久就停下（毫秒）。2 分鐘：短暫斷線自己接得回；再久就是要人看的，
/// 這時什麼都沒刪，按重試就好。常常停在這裡、過一會兒又自己好的話再放寬。
const CLEANUP_ERRORS_MS: u64 = 120_000;
/// 取回那個動作的名字（`restore_for` 認它）。
const COLLECT_CHANGES: &str = "collect-changes";
/// 開資料夾、開分支兩個動作的名字（`branch_opened` 認它們）。
const OPEN_WORKSPACE: &str = "open-workspace";
const OPEN_BRANCH: &str = "open-branch";
use foreman_core::card::Card;
use foreman_core::criteria::{Check, Judged, Report as AiReport, Verdict};
use foreman_core::decide::{Event, MergeDoubt, Refusal};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask};
use foreman_core::plan_gate::{PlanGate, plan_gate};
use foreman_core::said::{
    CARD, EXPLAIN, HANDOFF, LEFTOVERS, LOOK_FIRST, MOCKUP, MOCKUP_FIRST, OPINION, PLAN, PR, REVIEW,
    SHOTS, TAKE, TEXT_KINDS, depth_name, lines_for, reviews,
};
use foreman_core::switch::passed_one_way;
use foreman_core::table::{
    Body, CARD_ASK, CI_FILES, RUN_CHECKS, Step, Table, Value, WakeSpec, ci_answers, talk_name,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// 歸屬記號的格式號。
const OWNER_FORMAT: u32 = 1;

/// 歸屬記號：AI 的資料夾是哪一件工作的（那件工作在資料檔裡建立的時間）。
#[derive(Debug, Serialize, Deserialize)]
struct Owner {
    format: u32,
    created_at: Millis,
}

/// 補答的題目裡，那件交過的每份文字最多印幾個字：只要看得出途中出過什麼，全文印進去太長。沒有量過。
const ASKED_TEXT_CHARS: usize = 6_000;

/// 先替一件還沒起過工人的工作備好 AI 的資料夾、寫上歸屬記號：之後起工人時照記號沿用、不搬開（`prepare_work`）。
/// 給要在 AI 動手前先放檔的用：`claude-check` 要先放檔的那幾項、改版工作寫題目檔（`engine/upgrade.rs`）；
/// 正式派工由 `prepare_work` 自己建。
/// 記號不是這件的（例如資料檔重建、編號重來）：跟 `prepare_work` 一樣，舊資料夾、`run_root` 底下舊的對話編號紀錄檔與
/// 舊的底都先搬開，不沿用別人的檔。`run_root` 要跟巡查派工用的同一個：這裡寫上記號之後，派工時看記號對得上就不再搬。
/// 拿掉這裡搬那兩樣 tests/job_upgrade.rs 的 `a_work_folder_left_by_another_database_is_moved_aside_not_reused` 會紅。
pub fn claim_work(
    work_root: &Path,
    run_root: &Path,
    job: JobId,
    created_at: Millis,
) -> Result<PathBuf, String> {
    let work = work_root.join(format!("j{job}"));
    let ours = owned_by(work_root, job, created_at)?;
    if !ours && std::fs::read_dir(&work).is_ok_and(|mut d| d.next().is_some()) {
        let old = work_root.join(format!("j{job}.old-{}", super::run::now_ms()));
        std::fs::rename(&work, &old)
            .map_err(|e| format!("舊的 AI 資料夾 {} 搬不開：{e}", work.display()))?;
    }
    if !ours {
        let now = super::run::now_ms();
        workspace::retire_kept(work_root, job, now)?;
        move_aside(&talks_path(run_root, job), now, "舊的對話編號紀錄檔")?;
        move_aside(&base_dir(run_root, job), now, "舊的底")?;
        move_aside(&before_path(run_root, job), now, "舊的起點")?;
        move_aside(
            &Places::beside_work(work_root).control(job),
            now,
            "舊的控制程式那份",
        )?;
    }
    std::fs::create_dir_all(&work)
        .map_err(|e| format!("建不了 AI 的資料夾 {}：{e}", work.display()))?;
    write_owner(work_root, job, created_at)?;
    Ok(work)
}

/// `j<工作>.owner` 是不是寫著這一件（建立時間對得上）；不在、讀不懂都算不是，讀不到（磁碟的錯、權限）回錯。
pub(crate) fn owned_by(work_root: &Path, job: JobId, created_at: Millis) -> Result<bool, String> {
    let owner = read_json::<Owner>(work_root, &format!("j{job}.owner"), OWNER_FORMAT);
    if let Err(ReadError::Io(e)) = &owner {
        return Err(format!(
            "AI 資料夾 {} 的歸屬記號讀不到：{e}",
            work_root.join(format!("j{job}")).display()
        ));
    }
    Ok(matches!(owner, Ok(Some(o)) if o.created_at == created_at))
}

/// 寫 `j<工作>.owner`（這個 AI 資料夾屬於哪一件工作）。`claim_work` 與巡查派工前的 `prepare_work` 共用。
fn write_owner(work_root: &Path, job: JobId, created_at: Millis) -> Result<(), String> {
    let owner = Owner {
        format: OWNER_FORMAT,
        created_at,
    };
    write_json(work_root, &format!("j{job}.owner"), &owner)
        .map_err(|e| format!("歸屬記號寫不進 {}：{e}", work_root.display()))
}

/// 換版用的那一格：AI 程式的路徑（派工單 `ai.argv` 的第一個）。`foreman run --ai claude` 開著時換版只改這一格
/// （`claude_keeper.rs`），之後新派的工人用新的；已經寫好的派工單不動。巡查與換版都在主執行緒，
/// 鎖只是讓 `Config` 能跨執行緒傳；鎖被弄壞（拿著鎖的執行緒 panic）時照樣拿值，不跟著 panic。
///
/// 空的＝現在沒有驗過、能用的版本：起 AI 前那一關擋下（`gate_check`），派工單也組不出來（`ai_argv`）。
/// 「有沒有能用的版本」只看這一格，不另記一份。
#[derive(Debug, Clone)]
pub struct AiProgram(Arc<Mutex<Option<String>>>);

impl AiProgram {
    pub fn new(program: Option<String>) -> AiProgram {
        AiProgram(Arc::new(Mutex::new(program)))
    }

    pub fn get(&self) -> Option<String> {
        self.lock().clone()
    }

    pub fn set(&self, program: String) {
        *self.lock() = Some(program);
    }

    /// 沒有能用的版本了。
    pub fn clear(&self) {
        *self.lock() = None;
    }

    fn lock(&self) -> MutexGuard<'_, Option<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// 起工人、看著它要用的設定。四個數字只在 `Config::new` 給預設值，別處不抄。
#[derive(Debug, Clone)]
pub struct Config {
    /// 放每次執行資料夾的上層資料夾（一份資料檔一個），要已經存在。
    pub run_root: PathBuf,
    /// 放 AI 資料夾的上層資料夾（一份資料檔一個）；每件工作一個 `j<工作>/`，沒有會建。
    pub work_root: PathBuf,
    /// 起工人的指令（這支程式自己的絕對路徑加 `worker`）；執行資料夾接在最後。
    pub worker_argv: Vec<OsString>,
    /// 起背景程式格子的指令（同一支程式加 `program`）；執行資料夾接在最後。`Config::new` 從 `worker_argv` 換最後一個字。
    pub program_argv: Vec<OsString>,
    /// 工人要帶的環境變數（系統起的工人拿不到呼叫者的環境，見 `service::WorkerCommand`）。
    pub worker_env: Vec<(OsString, OsString)>,
    /// 派工單裡「AI 要怎麼啟動」：哪一種、指令、要加與要拿掉的環境變數。預設是假 AI；`foreman run --ai claude` 換成 Claude Code。
    pub ai_kind: AiKind,
    pub ai_argv: Vec<String>,
    pub ai_env: BTreeMap<String, String>,
    pub ai_env_remove: Vec<String>,
    /// `--ai-path-prepend` 給的防護資料夾（已經排在 `ai_env` 的 PATH 最前面）；只寫進查專案那格的派工單。沒給是 `None`。
    pub path_prepend: Option<PathBuf>,
    /// 開場照這台機器算好的受保護位置（`guard::machine::of_machine`），每張派工單都帶。`Config::new` 給空的：
    /// 只有 `foreman run --ai claude` 填（`cmd_run.rs`），升版檢查只有預設的、誘餌登入的資料夾與 AI 資料夾裡那幾樣。
    pub own_places: Vec<Place>,
    /// 測試開關：假 AI 也先問控制程式（整關測試驗擋法用，`cmd_run.rs` 的 `test_guard`）。正式版沒有這一格。
    #[cfg(debug_assertions)]
    pub guard_fake: bool,
    /// 有這一格時派工單 `ai.argv` 的第一個換成它現在的值（開著時換版，見 `AiProgram`）；裡面是空的就不派。`Config::new` 給 `None`。
    pub ai_program: Option<AiProgram>,
    /// 派工單裡「怎麼取回 AI 的改動」。
    pub collect: CollectKind,
    /// 派工單裡「AI 說過時，要不要拿它交的改檔清單對取回的清單」（`compare.rs`）。
    pub check_files: bool,
    /// 派工單裡「撞額度時工人當場收掉 AI、控制程式停帳號到時間接著做」（`Order::quota_pause`）。
    /// 只有升版檢查關掉：它驗的是 Claude Code 本身，撞額度要算「沒驗成」，不是停下來等。
    /// 開著時起 AI 工人前也要過 `gate.rs` 那幾關。
    pub quota_pause: bool,
    /// 起 AI 前那幾關的共用結果（網頁也讀同一份）與「7 天那道擋有沒有給」。`Config::new` 給「有給」：
    /// 只有 `foreman run --ai claude` 照啟動參數換（`cmd_run.rs`），假 AI 不查這一關。
    pub gate: Gate,
    /// 派工單裡「AI 交了結果後最多再等它多久」（毫秒）；`None` 用工人的預設（`run.rs` 的 `WAIT_AFTER_RESULT`）。
    /// 只有版本檢查的測試會給值（`cmd_claude_check::short_linger_ms`）。
    pub wait_after_result_ms: Option<u64>,
    /// 派工單裡「連不上 AI 的伺服器時，隔多久自己接著做一次」（毫秒）；`None` 用工人的預設（`run.rs` 的 `OUTAGE_WAIT`）。
    /// 版本檢查給 0（不自己接：它自己會整個重驗），測試給短的。
    pub outage_wait_ms: Option<u64>,
    /// 工人多久回報一次。
    pub beat_every: Duration,
    /// 多久沒回報算過期。
    pub lease: Duration,
    /// 請系統收掉之後，多久還活著就強制砍。
    pub stop_deadline: Duration,
    /// 兩輪隔超過這麼久，算控制程式自己沒在看（補課）。
    pub away_grace: Duration,
    /// 印給人照貼的指令後面接的「 --db <位置>」（前面帶一個空白、已經加好引號）；資料檔在預設位置時是空的。
    /// `Config::new` 給空的，`foreman run` 填（`cmd_run.rs`）。
    pub db_note: String,
    /// 放產出資料夾的上層（`foreman run --outputs`，`outputs.rs`）。空的（舊測試建的 `Config`）照改前：
    /// 派工單不帶暫存處，工人不複製、巡查不放。
    pub outputs_root: Option<PathBuf>,
    /// 產出放不進去（磁碟滿、權限）時每輪再試，滿這麼久就讓那一格停下等你。
    pub outputs_give_up: Duration,
    /// GitHub 那四格（推分支、開 PR、等 CI、合併）叫真的 `gh` 還是假 GitHub（`foreman run --github`）。
    /// `Config::new` 給假的，狀態檔在 `<run_root>-fake-github.json`；`foreman run` 換成 `<資料檔>-github.json`。
    pub github: GithubMode,
    /// 派工單裡「多久查一次 GitHub」「多久沒有檢查算沒有」（毫秒）；空的用正式的 15 秒、10 分鐘。只有測試給。
    pub github_poll_ms: Option<u64>,
    pub github_no_checks_ms: Option<u64>,
    /// 放棄後的收尾連不上、沒登入、工人沒交結果，隔多久再派；收尾一次做超過多久就收掉（`tidy.rs` 的 `RETRY_AFTER`、`LIMIT`）。測試調短。
    pub tidy_retry: Duration,
    pub tidy_limit: Duration,
    /// 放棄後存好了、資料夾留多久才刪（`tidy.rs` 的 `KEEP`，使用者定的一天）。測試調短。
    pub tidy_keep: Duration,
    /// 收尾到期要刪之前，看有沒有程式在資料夾裡跑讀的 `/proc`（`build_sweep::in_use`）。測試換掉。
    pub tidy_proc: PathBuf,
    /// 出錯停下時派查原因的 AI（`checkup_round.rs`）。`Config::new` 給空的（假 AI 與只用假系統的舊測試不派）；
    /// `foreman run --ai claude` 開（`cmd_run::watcher`）。
    pub checkups: Option<Checkups>,
    /// AI 還在跑、但看起來卡住時派另一個 AI 去看（`stall_round.rs`）。`Config::new` 給空的（舊測試把時間往後跳也不多起工人）；
    /// `foreman run --ai claude` 開（`cmd_run::watcher`）。空的時候有人看的 AI 格子沒寫時限就沒有任何東西停它
    /// （`engine::ai_limit`），只給假 AI 與不靠時限的測試用。
    pub stalls: Option<Stalls>,
    /// Claude Code 的登記資料夾（`editor.rs`）：有值時起 AI 前先查「你在編輯器開著要接回的那段對話沒」。
    /// `Config::new` 給空的（假 AI 不登記、測試不讀這台機器真的登記）；Claude Code 模式由 `cmd_run::claude_config` 給。
    pub editor_sessions: Option<PathBuf>,
    /// 派工單裡「准 AI 停下來問你」（題目多一段什麼時候該問）。`Config::new` 給准：每個 AI 格子都准問。
    /// 只有升版檢查關掉、只在第 12 項打開：它驗的是 Claude Code 本身，題目多那段會讓最便宜的模型在其他項停下來問。
    pub may_ask: bool,
    /// 派工單裡題目多一段「不歸你做的事」（`parts.rs` 的 `RULES_NOTE`）。`Config::new` 給印；升版檢查關掉，理由同 `may_ask`：
    /// 驗的是 Claude Code 本身，多一段提示會讓最便宜的模型在第 4 項這類題目停下來問。
    pub rules_note: bool,
    /// 不把自己寫的規則給模型判斷看（派工單的 `Launch::no_model_rules`）。`Config::new` 給假；只有 `cmd_run::no_model_rules` 准了才是真。
    pub no_model_rules: bool,
    /// 資料檔帶測試環境的記號（`cmd_stage::is_stage`）。`Config::new` 給 false；標了 `redteam` 的步驟表只在 true 時叫 AI。
    pub stage: bool,
    /// 每張程式派工單帶的「送上 GitHub 前查金鑰」設定（`outbound`，`foreman run --gitleaks`）。
    /// `Config::new` 給空的：推送、開 PR、放棄收尾都會停下說沒給；測試要推就給一支假的 gitleaks。
    pub outbound: Option<crate::outbound::OutboundSpec>,
    /// 本機保護清單放哪（`guard/local.rs`）。只有 `foreman run --ai claude` 給（`cmd_run.rs`）；`Config::new` 與升版檢查
    /// 是空的：升版檢查驗的是 Claude Code，不該因為這個檔壞了把好的版本記成沒過。
    pub guard_file: Option<PathBuf>,
    /// 放手冊的資料夾（`worker/handbook.rs`）：派工時把提示詞裡的手冊記號換成它現在的內容。只有 `foreman run --ai claude`
    /// 給（`cmd_run.rs`）；`Config::new` 與升版檢查是空的，記號原樣留著：假 AI 不看題目，升版檢查的理由同 `guard_file`。
    pub handbook: Option<PathBuf>,
    /// 看電腦放行從哪看忙不忙（`queue.rs`）。`Config::new` 給空的（不排隊）：只有 `foreman run --ai claude` 給（`cmd_run.rs`）；
    /// 假 AI 不吃電腦，升版檢查一次只做幾件、不該等別人。
    pub queue: Option<queue::Look>,
    /// 本機檢查的鎖檔（`checks_queue::lock_for`）：跑檢查、查專案、合併三格的派工單帶著，起腳本前握住。
    /// `Config::new` 給空的（不握）：只有正式版的 `foreman run` 給（`cmd_run.rs`）。
    pub checks_lock: Option<PathBuf>,
    /// 每一格（叫 AI 的、跑檢查的）前後比盯著的檔（`guard/prints.rs`）。`Config::new` 給關：只有 `foreman run --ai claude`
    /// 打開（`cmd_run.rs`）；升版檢查不比，它驗的是 Claude Code。
    pub watch_files: bool,
    /// 控制程式自己找程式用的 `PATH`，與它的執行檔、換版時記下裝哪一份的檔：都給上面那個用。
    pub called_path: String,
    pub installed: Option<Installed>,
    /// 只在開發建置有：放進派工單 `GuardSpec::fault`（升版檢查的測試拿來關掉註冊）。
    #[cfg(debug_assertions)]
    pub guard_fault: Option<crate::guard::Fault>,
}

/// GitHub 那四格叫誰。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GithubMode {
    /// 假 GitHub（`github/fake.rs`）：狀態記在這個檔，專案的遠端要是本機資料夾。
    Fake { state: PathBuf },
    /// 真的 `gh`：repo 從專案登記的遠端網址解出來。
    Gh,
}

impl Config {
    /// 這一種 AI 每個動作做之前要不要先問控制程式：真的 Claude Code 一律要；假 AI 只在測試開了開關時要。
    fn guarded(&self) -> bool {
        #[cfg(debug_assertions)]
        if self.guard_fake {
            return true;
        }
        self.ai_kind == AiKind::ClaudeCode
    }

    /// `work_root` 沒有預設值：AI 的資料夾放哪由呼叫的一方決定，這裡不從 `run_root` 猜。
    pub fn new(
        run_root: PathBuf,
        work_root: PathBuf,
        worker_argv: Vec<OsString>,
        ai_argv: Vec<String>,
    ) -> Config {
        // 起工人的指令最後一個字是 `worker` 時換成 `program`（正式與整合測試都是）；不是的（只用假系統的測試）照抄。
        let mut program_argv = worker_argv.clone();
        if let Some(last) = program_argv.last_mut()
            && last == "worker"
        {
            *last = "program".into();
        }
        let mut fake_github = run_root.as_os_str().to_os_string();
        fake_github.push("-fake-github.json");
        let fake_github = PathBuf::from(fake_github);
        Config {
            run_root,
            work_root,
            worker_argv,
            program_argv,
            worker_env: Vec::new(),
            ai_kind: AiKind::Fake,
            ai_argv,
            ai_env: BTreeMap::new(),
            // AI 靠這兩個設定找到這台機器管背景程式的系統；拿掉後它照平常的習慣叫系統另開一個單位會失敗
            // （2026-12-10 實測），程式就不會跑到工人外面、收工人時收不到。
            // 指令裡直接把設定加回去的由 `guard/control.rs` 擋；AI 自己寫程式去加的擋不住。
            // 代價：AI 自己要用這個系統或靠同一條連線的工具也會失敗。
            // 什麼時候可以拿掉：AI 被關在連不到那個系統的地方之後。
            // 清空的話 tests/watch_tick.rs 第 41 列與 tests/worker_systemd.rs 另開那支會紅。
            ai_env_remove: vec![
                "XDG_RUNTIME_DIR".to_string(),
                "DBUS_SESSION_BUS_ADDRESS".to_string(),
            ],
            path_prepend: None,
            own_places: Vec::new(),
            #[cfg(debug_assertions)]
            guard_fake: false,
            ai_program: None,
            // 每一格 AI 做完把改過的檔複製一份、列清單（`collect.rs`）。什麼時候換：改成用 git 取回、
            // 或 AI 被隔離起來之後換零件時。改成不取回的話 tests/watch_tick.rs 第 41 列會紅。
            collect: CollectKind::Copy,
            // AI 說「過」時一律對它交的改檔清單（整體設計：AI 說的話不當真）。只有 `claude-check` 驗 Claude Code
            // 程序行為的那幾項關掉（那幾項不驗列清單，第 1 項還有檢查程式自己放進 AI 資料夾的檔）。
            // 改成 false 的話 tests/watch_tick.rs 第 41 列會紅。
            check_files: true,
            quota_pause: true,
            gate: Gate::new(true),
            wait_after_result_ms: None,
            outage_wait_ms: None,
            // 畫面上「多久沒動」跟著回報走，10 秒夠細；一次回報是換掉一個小檔。量到換檔拖慢機器再調大。
            beat_every: Duration::from_secs(10),
            // 等於連漏 6 次回報。被砍掉的工人靠每秒問系統 1～2 秒就發現，租約只管卡住沒死的，寬一點沒關係。
            // `Report::lease_expired_alive` 在沒有故意凍住工人時不是 0，代表健康的工人被誤收，要調大。
            lease: Duration::from_secs(60),
            // 系統「客氣地請它結束，`service::STOP_GRACE` 後強制砍」，正常 10 秒多收完；這裡給三倍。
            // 什麼時候調：`STOP_GRACE` 改了要跟著改（tests/watch_tick.rs 第 21 列守大小關係）；
            // 常常有健康的工人因為收尾慢被判收不掉時調大。
            stop_deadline: Duration::from_secs(30),
            // 巡查正常每秒一輪，隔了 30 秒一定是控制程式自己停過（被砍重啟、機器睡眠）。跟巡查判時限用同一個門檻。
            // 什麼時候調：巡查不再是每秒一輪、間隔可能超過幾秒時，要改成跟巡查間隔一起算；必須比 `lease` 短。
            away_grace: Duration::from_millis(engine::BACK_GAP.unsigned_abs()),
            db_note: String::new(),
            outputs_root: None,
            github: GithubMode::Fake { state: fake_github },
            github_poll_ms: None,
            github_no_checks_ms: None,
            tidy_retry: tidy::RETRY_AFTER,
            tidy_limit: tidy::LIMIT,
            tidy_keep: tidy::KEEP,
            tidy_proc: PathBuf::from("/proc"),
            editor_sessions: None,
            checkups: None,
            stalls: None,
            may_ask: true,
            rules_note: true,
            no_model_rules: false,
            stage: false,
            outbound: None,
            guard_file: None,
            handbook: None,
            queue: None,
            checks_lock: None,
            watch_files: false,
            called_path: String::new(),
            installed: None,
            #[cfg(debug_assertions)]
            guard_fault: None,
            // 磁碟滿、權限不對等不會自己好，一分鐘夠撐過暫時的狀況（例如別的程式剛好塞滿又清掉），之後停下讓人看，
            // 不讓那一格一直顯示「在跑」。測試調短。
            outputs_give_up: Duration::from_secs(60),
        }
    }
}

/// 一輪做了什麼（含這一輪巡查交給 `start_worker`、`stop_worker` 的）。給測試、印的那一行與之後的紀錄用。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// 收下的結果。
    pub results: u32,
    /// 續期（收到新回報，或補課那一輪）。
    pub beats: u32,
    /// 送了「工人不見了」。
    pub lost: u32,
    /// 重開後核對：系統裡同名的工人就是當初起的那一支，接著看它。
    pub adopted: u32,
    /// 重開後核對：系統裡同名的工人不是當初起的那一支，請收、送了「工人不見了」（不算進 `lost`）。
    pub mismatched: u32,
    /// 真的請系統起了的工人。
    pub started: u32,
    /// `start_worker` 回「還不行」。
    pub not_yet: u32,
    /// 請系統收掉（不等）的次數。
    pub stop_asked: u32,
    /// 強制砍的次數。
    pub killed: u32,
    /// 送了「工人收不掉」「舊工人收不掉」。
    pub stuck: u32,
    /// 租約過期時單位還活著（每個單位算一次）。
    pub lease_expired_alive: u32,
    /// 結果送出去被拒絕、那一次執行卻還開著（資料對不上）。
    pub rejected_open: u32,
    /// 這一輪問不到系統。
    pub unreachable: bool,
    /// 讀不回來、這一輪跳過的工作。
    pub unreadable: Vec<JobId>,
    /// 這一輪遇到的錯，一筆一句。句子不帶時間，印的那一層才認得出「跟上一輪同一個錯」。
    pub errors: Vec<String>,
    /// `errors` 裡巡查交工人、叫停那段記的（`tick` 之前）：一輪不一定輪得到同一件工作，看「是不是一直做不成」時要分開算。
    pub claim_errors: BTreeSet<String>,
    /// 這一輪（上一次 `tick` 結尾到這一次結尾，含巡查交工人時起工人的）叫了幾次系統指令、合計花多久。
    pub sys: (u64, Duration),
    /// 這一輪記了借出的執行（時間是這一輪開始的時間，期限是記進資料檔的那個）。
    /// 這三份清單給測試查「某一次執行為什麼被收掉」：上面的數字只說幾次，說不出是哪一筆、什麼時候。
    pub lent: Vec<Mark>,
    /// 這一輪判租約過期、請收的執行（期限是判的時候看到的那個）。
    pub expired: Vec<Mark>,
    /// 這一輪判工人不見了的執行（不在系統名單上、也沒交結果；認出不是當初那一支的也算）。
    pub gone: Vec<Mark>,
    /// 這一輪查停下原因、看有沒有卡住走到最後的，一件一句（`checkup_round.rs` 的 `check_end`、`stall_round.rs` 的 `stall_note`）。
    pub checked: Vec<String>,
}

/// 一筆執行在某一輪發生的一件事：借出、判過期或判不見。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub job: JobId,
    pub run: u64,
    /// 那一輪開始的時間（巡查交進來的 `now`）。
    pub at: Millis,
    pub lease_until: Option<Millis>,
}

/// 送一件事給資料檔的結果。
enum Sent {
    Took,
    /// 照表不收（被取消、換了編號）或重送結果不會變：記成送過了。
    Refused,
    Unreadable,
    /// 可能是暫時的錯，下一輪再來。
    Retry,
    Closed,
}

/// 放產出的結果（`place`）。
enum Placed {
    /// 放好了（或沒有要放的）：照這份送。
    Ready(Option<Box<Said>>),
    /// 這一輪放不進去，下一輪再來。
    NotYet,
    /// 試滿時限還放不進去：改送「沒做完」，這是原因。
    GiveUp(String),
}

/// 一筆執行這一輪處理完之後。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Next,
    /// 這件工作讀不回來，這一輪它的其他執行也跳過。
    SkipJob,
    /// 寫入的那一支停了，這一輪停。
    Closed,
}

/// `start_unit` 的結果。
enum UnitStart {
    /// 這件工作還有別的單位活著（同一件工作同時最多一個工人），沒起：那些單位。
    Busy(Vec<String>),
    /// 這一輪不起（問不到系統、準備還沒好、還沒輪到），下一輪再來。
    NotYet,
    /// 叫系統起了、它回錯：不確定起了沒（記在 `Watcher::unsure`），下一輪再來。
    Unclear,
    /// 準備時就有了結論（補記借出、派工單組不出來停下）：照這個回巡查。
    Stopped(Dispatch),
    Started,
}

pub struct Watcher<V: Services> {
    handle: Handle,
    reader: Reader,
    services: V,
    names: Names,
    config: Config,
    /// 上一次被叫（起、停、巡）的時間；剛起來是 `None`。
    last_seen: Option<Millis>,
    /// 這一輪是補課（`notice` 判，`tick` 用完清掉）。
    catch_up: bool,
    /// 還沒核對過工人是不是當初起的那一支（補課時設，問到主程序、核對完那一輪清掉）。
    recheck: bool,
    /// 要核對的那一輪，有一筆結果檔讀不到、沒走到核對：`recheck` 留著，下一輪再核對。
    recheck_again: bool,
    /// 這一輪才記借出的（工作, 執行編號）：剛起的不算「接回」。`tick` 結束清掉。
    lent_now: BTreeSet<(JobId, u64)>,
    /// （工作, 執行編號）→ 上次看到的回報第幾次。
    beats_seen: BTreeMap<(JobId, u64), u64>,
    /// 送過、被拒絕的（工作, 執行編號）：之後不再送。
    sent: BTreeSet<(JobId, u64)>,
    /// 上一輪寫失敗、要跟這一輪的一起再寫的續期：（工作, 執行編號）→（那筆續期, 新回報的第幾次）。
    renew_retry: BTreeMap<(JobId, u64), Renewal>,
    /// 單位 → 請它收掉的紀錄。
    stop_asked: BTreeMap<String, Asked>,
    /// 這一輪問到的活著的名單（綁問的那一刻 `now`）：起工人與巡工人共用，這一輪自己起的加進去。
    /// 問不到記錯誤說明，同一輪不重問。
    alive_now: Option<(Millis, Result<BTreeSet<String>, String>)>,
    /// 工作 → 起的時候回錯、不確定有沒有真的起來的單位（`start_unit`）。只在記憶體，重開就忘：
    /// 那時或更晚才出現的，由「沒人管的單位」那一步停掉。
    unsure: BTreeMap<JobId, Unsure>,
    /// （工作, 執行編號）→ `start_worker` 第一次因為舊工人還活著回「還不行」的時間。
    blocked_since: BTreeMap<(JobId, u64), Millis>,
    /// 這一輪累積中的、上一輪做完的。
    current: Report,
    last: Report,
    /// 上一次 `tick` 結尾時系統指令的累計（次數, 時間），這一輪的減它。
    sys_mark: (u64, Duration),
    /// （工作, 執行編號）→ 產出第一次放不進去的時間（`place`）。放好或放棄時清掉；重啟就忘，從頭算。
    placing_since: BTreeMap<(JobId, u64), Millis>,
    /// 這一輪讀到的每個帳號（綁這一輪的 `now`，一輪只讀一次資料檔）；讀不到是原因。
    accounts_now: Option<(Millis, Result<Vec<AccountRow>, String>)>,
    /// 最近讀到的現在登入的帳號與讀的時間（有帳號停著或快用完才讀；記 `gate::ACCOUNT_KEEP` 才重讀）。
    me_now: Option<(Millis, Result<String, String>)>,
    /// 還在等的工作為什麼還沒起（每輪結尾去掉已經不在等的，交給 `config.gate`）。
    blocked: BTreeMap<JobId, Blocked>,
    /// 每個帳號上次寫進資料檔的那份額度：回報裡的一樣就不再寫。重開就忘，重寫一次無害。
    quota_written: BTreeMap<String, Quota>,
    /// 每個帳號最近一次有 AI 問到額度的時間，問到同樣的數字也算（`gate::near`）。重開就忘，改看資料檔的 `read_at`。
    quota_heard: BTreeMap<String, Millis>,
    /// （工作, 執行編號）→ 這次執行上一次報的額度。工人每 10 秒重報最後看到的數字，一樣的不是新問的。
    quota_said: BTreeMap<(JobId, u64), Quota>,
    /// 看電腦放行：誰手上有重步驟、誰在等。
    queue: Queue,
    /// （工作, 執行編號）→ 對話已經記進資料檔的（讀到的哪幾句、AI 說到第幾段、在做什麼）：只寫新的。
    /// 收結果時清掉；重開就忘，重寫一次無害（讀到只填還沒送到的、AI 說的同一段只寫一次）。
    chat_kept: BTreeMap<(JobId, u64), ChatKept>,
    /// 正在整理紀錄或整理好、還沒派的查原因（`checkup_round.rs`），照（工作, 停下那次）。只有巡查這條執行緒讀寫，不加鎖；
    /// 控制程式重開時是空的，還沒派的照從頭整理。
    gathering: BTreeMap<(JobId, u64), Gathering>,
    /// 控制程式最近一次回來（剛起來、停過再回來）那一輪的時間：看有沒有卡住時，安靜最早只算到這裡（`stall::rings`）。
    back_at: Millis,
    /// 每次在跑的執行已經排過哪幾列「看有沒有卡住」（訊號, 第幾回）：同一段安靜每秒都會再響，排過的不再送寫入。
    /// 第一次碰到某次執行時從資料檔讀回來填；執行結束就丟。只有巡查這條執行緒讀寫。
    rung: BTreeMap<(JobId, u64), BTreeSet<(Ring, Millis)>>,
    /// 每次在跑的執行最近一份回報帶的重複（`Beat::repeats`，次數多的在前）：`ring_stalls` 看有沒有哪一種滿門檻。
    /// 讀到新回報就換；執行結束跟 `rung` 一起丟。重開時是空的，第一輪就把回報當新的讀回來。只有巡查這條執行緒讀寫。
    repeats: BTreeMap<(JobId, u64), Vec<Repeat>>,
    /// 正在整理紀錄或整理好、還沒派的「看有沒有卡住」（`stall_round.rs`），同 `gathering`：只有巡查這條執行緒讀寫，不加鎖；
    /// 重開時是空的，還沒派的照從頭整理。
    stall_gathering: BTreeMap<StallKey, Gathering>,
}

/// 起工人的是哪一種（`start_unit`）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Who {
    /// 這件工作的工人：AI 與背景程式格子、放棄後的收尾、出錯停下後查原因的 AI（那時工作已經停了）。
    Job,
    /// 看 AI 有沒有卡住的 AI（`stall_round.rs`）：跟做事的 AI 同時在，不算那件工作的工人。
    Beside,
}

/// 起的時候回錯的單位，問得到的名單上一直沒有它、累計滿這麼久之前，同一件工作不起別的名字。
/// 60 秒：問得到名單代表系統已經會回話了，排在前面的起工人要求多半馬上就做；系統自己的逾時約 25 秒，抓兩倍多。
const UNSURE_FOR: Millis = 60_000;

/// 兩份名單隔再久，最多只累計這麼多：中間問不到、整台停住的那段，不知道它起了沒。
/// 不能整段不算：名單時好時壞時會永遠累計不滿、工作停著沒人知道（tests/watch_tick.rs 第 95 列守）。
/// 10 秒：跟一個系統指令的時限一樣長，所以至少要 7 份名單都沒有它才放開。改 `UNSURE_FOR` 時一起看，要一直比它小好幾倍。
const UNSURE_STEP: Millis = 10_000;

/// 起的時候回錯、不確定有沒有真的起來的單位（`Watcher::unsure`）。
#[derive(Debug)]
struct Unsure {
    unit: String,
    /// 名單上看不到它的時間累計多久。
    gone_for: Millis,
    /// 上一份名單是幾點問到的；還沒有一份起之後才問到的名單是 `None`。
    listed_at: Option<Millis>,
}

/// 對話已經記進資料檔的（`Watcher::chat_kept`）。
#[derive(Debug, Default)]
struct ChatKept {
    heard: BTreeSet<i64>,
    said_n: u64,
    doing: Option<String>,
    asks: FileSeen,
    /// 記過的擋下最後一筆是 `asks.jsonl` 裡第幾行。
    denied_n: u64,
    helpers: FileSeen,
}

/// 執行資料夾裡一個只會越接越長的檔看到哪。
#[derive(Debug, Default)]
struct FileSeen {
    /// 看過的大小：一樣就不重讀（每秒一輪，AI 一格可以問上千次）。
    len: u64,
    /// 這次讀的時候的大小；讀到要記的，等寫進資料檔才搬進 `len`（寫不進去下一輪再讀）。
    read: u64,
}

impl FileSeen {
    /// 檔變了才讀，回讀得懂的每一行（帶第幾行）；沒變、讀不到是空的。變短、壞行、讀不到各寫一句進 `errors`。
    /// 讀完沒有東西要記的由呼叫的一方叫 `done`：不叫的話每輪都再讀一次、再記一次錯。
    fn news<T>(
        &mut self,
        dir: &Path,
        name: &str,
        read: impl Fn(&Path) -> Result<Each<T>, String>,
        errors: &mut Vec<String>,
    ) -> Vec<(u64, T)> {
        // 大小在讀檔之前取：讀的途中長出來的，下一輪大小不同會再讀。
        let len = std::fs::symlink_metadata(dir.join(name)).map_or(0, |m| {
            // 被換成管道、連結這類的大小是 0，跟沒有檔分不出來：給一個不可能的大小，下面照樣去讀、每輪說讀不懂。
            if m.is_file() { m.len() } else { u64::MAX }
        });
        if len == self.len {
            self.read = len;
            return Vec::new();
        }
        // 變短是有人刪掉或改寫過，之後的可能記不全，寫出來。
        if len < self.len {
            errors.push(format!(
                "{name} 變短了（被刪掉或改寫過），之後的紀錄可能記不全"
            ));
        }
        match read(dir) {
            Ok(each) => {
                errors.extend(each.said());
                self.read = len;
                each.good
            }
            Err(e) => {
                errors.push(e);
                // 沒讀成：下一輪再讀。
                self.read = self.len;
                Vec::new()
            }
        }
    }

    /// 讀到的都記進資料檔了，或沒有東西要記。
    fn done(&mut self) {
        self.len = self.read;
    }
}

/// 擋下與小幫手的紀錄每一欄最多幾個字：AI 改得到那兩個檔，不讓它塞爆資料檔。前三個是名字、動作、原因。
const DENIED_NAME: usize = 60;
const DENIED_WHAT: usize = 300;
const DENIED_WHY: usize = 500;

/// 登記的專案，使用者電腦上那一份 AI 只准讀。不靠每台電腦自己寫的本機保護清單剛好有列。
/// 只比寫的那個路徑（`literal`）：專案可能放在會卡住的硬碟上，每次派工都去看一眼會讓所有工作跟著停。
/// `steady` 是 `false`：使用者在 AI 做事時改自己的專案，不能算 AI 改的。
fn folder_place(p: &Project) -> Place {
    let why = format!(
        "專案 {} 在你電腦上的那一份；只是要讀的話，先 cp 進自己的資料夾，或把路徑放在指令最前面的變數、由程式自己讀",
        p.name
    );
    Place {
        literal: true,
        ..Place::write_only(&p.path, &why, PlaceKind::OldTools, false)
    }
}

/// 一筆擋下從 `asks.jsonl` 的樣子換成資料檔的一列。
fn denied_row(n: u64, a: &crate::guard::AskLine) -> Denied {
    let some = |s: &Option<String>, max| s.as_deref().map(|s| cut(s, max));
    Denied {
        n,
        at: a.at,
        tool: cut(&a.tool, DENIED_NAME),
        what: cut(&a.what, DENIED_WHAT),
        layer: a.layer.map_or("", crate::guard::Layer::word).to_string(),
        by: some(&a.by, DENIED_NAME),
        rule: some(&a.rule, DENIED_NAME),
        why: some(&a.why, DENIED_WHY),
        agent: some(&a.agent, DENIED_NAME),
    }
}

/// `helpers.jsonl` 的一行換成資料檔要的樣子。數字放不進資料檔的當沒寫。
fn helper_note(l: &HelperLine) -> HelperNote {
    let int = |n: Option<u64>| n.and_then(|n| i64::try_from(n).ok());
    HelperNote {
        nth: i64::try_from(l.nth).unwrap_or(i64::MAX),
        kind: cut(&l.kind, DENIED_NAME),
        what: cut(&l.what, DENIED_WHAT),
        started_at: l.end.is_none().then_some(l.at),
        end: l.end.as_ref().map(|e| HelperEnd {
            at: l.at,
            from: e.from.word().to_string(),
            status: e.status.as_deref().map(|s| cut(s, DENIED_NAME)),
            reported: e.reported,
            tools: int(e.tools),
            ms: int(e.ms),
        }),
    }
}

/// 最多留前面 `max` 個字。
fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

impl<V: Services> Watcher<V> {
    /// `config.run_root` 要已經存在（單位名從它的實際位置算）。
    pub fn new(
        handle: Handle,
        reader: Reader,
        services: V,
        config: Config,
    ) -> std::io::Result<Watcher<V>> {
        let names = Names::new(&config.run_root)?;
        Ok(Watcher {
            handle,
            reader,
            services,
            names,
            config,
            last_seen: None,
            catch_up: false,
            recheck: false,
            recheck_again: false,
            lent_now: BTreeSet::new(),
            beats_seen: BTreeMap::new(),
            renew_retry: BTreeMap::new(),
            sent: BTreeSet::new(),
            stop_asked: BTreeMap::new(),
            alive_now: None,
            unsure: BTreeMap::new(),
            blocked_since: BTreeMap::new(),
            current: Report::default(),
            last: Report::default(),
            sys_mark: (0, Duration::ZERO),
            placing_since: BTreeMap::new(),
            accounts_now: None,
            me_now: None,
            blocked: BTreeMap::new(),
            quota_written: BTreeMap::new(),
            quota_heard: BTreeMap::new(),
            quota_said: BTreeMap::new(),
            queue: Queue::default(),
            chat_kept: BTreeMap::new(),
            gathering: BTreeMap::new(),
            back_at: 0,
            rung: BTreeMap::new(),
            repeats: BTreeMap::new(),
            stall_gathering: BTreeMap::new(),
        })
    }

    /// 換掉之後新派的派工單裡 AI 要加的環境變數，回換掉前的那一份（已經派出去的不動）。
    /// 只有 `claude-check` 第 8 項用：那一項要多帶兩個讓對話早點整理的設定，做完換回原本的。
    pub fn set_ai_env(&mut self, env: BTreeMap<String, String>) -> BTreeMap<String, String> {
        std::mem::replace(&mut self.config.ai_env, env)
    }

    /// 換掉之後新派的派工單准不准 AI 停下來問，回原本的（已經寫好的派工單不變）。升版檢查第 12 項用。
    pub fn set_may_ask(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.config.may_ask, on)
    }

    /// 上一輪（上一次 `tick` 為止）做了什麼。
    pub fn last(&self) -> &Report {
        &self.last
    }

    /// 看工人的設定（測試看 `gate` 那一份）。
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// 單位名的組法（測試拿來擺局面）。
    pub fn names(&self) -> &Names {
        &self.names
    }

    /// 巡查領到「叫 AI 做第 `step` 格」時叫它。回 `Done` 表示工人真的起了、或這筆已經不用做；
    /// 排隊、舊工人還沒停、問不到都回 `NotYet`（時限從標做完那一刻算，排隊不能算進去）。
    pub fn start_worker(
        &mut self,
        now: Millis,
        job: JobId,
        step: usize,
        run: u64,
        entry: u32,
    ) -> Dispatch {
        self.notice(now);
        let answer = self.try_start(now, job, step, run, entry);
        if answer == Dispatch::NotYet {
            self.current.not_yet += 1;
        }
        answer
    }

    fn try_start(
        &mut self,
        now: Millis,
        job: JobId,
        step: usize,
        run: u64,
        entry: u32,
    ) -> Dispatch {
        // 第 0 步：過期的「叫 AI 做」（已取消、已做完、編號已經換掉）不起。巡查領之前也比過；
        // 這裡再比，是讓「起」跟它的檢查在同一個函式。拿掉它 tests/watch_tick.rs 第 19 列會紅。
        let readable = match self.reader.job(job) {
            Ok(Some(Read::Ok(r))) => r,
            Ok(None) => return Dispatch::Done,
            Ok(Some(Read::Unreadable(u))) => {
                self.unreadable(u.id);
                return Dispatch::NotYet;
            }
            Err(e) => {
                self.error(format!("工作 {job}：讀不到：{e}"));
                return Dispatch::NotYet;
            }
        };
        if !readable.row.job.is_running(step, run) {
            return Dispatch::Done;
        }
        // 不另外判「現在該不該動」：在跑的工作資料檔保證在本週、按過開始（003 的觸發器擋），
        // 暫停會換掉執行編號（舊那一列收尾成 halted），上面比編號就擋掉。
        // 第 2 步：問不到一律當成還有活著的，不起。一輪只問一次系統，起工人與巡工人共用；這一輪自己起的在第 7 步加進去。
        let prefix = self.names.job_prefix(job);
        let Some(all) = self.alive_now(now) else {
            return Dispatch::NotYet;
        };
        let alive: Vec<String> = all
            .iter()
            .filter(|u| u.starts_with(&prefix))
            .cloned()
            .collect();
        let mine = self.names.unit(job, run);
        let Some(seen) = self.seen(job, run, step, entry) else {
            return Dispatch::NotYet;
        };
        // 第 3 步：上一輪起了、還沒記借出就被砍。同名的要真的是這次執行的才補記；
        // 不是的（重建或還原資料檔前留下的同名工人）當成舊工人，請收、等它不在了再重新派。
        if alive.contains(&mine) {
            // 已經記過借出：不再記（再記會拿現在那一支的數字蓋掉當初記的），是不是同一支由 tick 核對。
            // 拿掉這個判斷 tests/watch_tick.rs 第 35 列會紅。
            if seen.lent {
                return Dispatch::Done;
            }
            // 拿掉這個比對 tests/watch_tick.rs 第 31 列會紅。
            if !seen.order_matches {
                return self.wait_for_old(now, job, run, &alive);
            }
            // 起的時候系統回錯、其實起來了的走這裡：一樣要算它手上有事。
            self.took_turn(now, &readable, step, run, true);
            return self.lend(now, job, run, &mine, true);
        }
        // 第 3.5 步：記過借出、同名工人卻不在（控制程式在記借出與標完成之間被砍，重開前工人也死了，
        // 或交完結果才結束）：不起，同一輪的巡查收結果或判「工人不見了」、換執行編號重派。
        // 用同一個編號重起會讓 AI 在同一次執行底下跑兩次、也不算進連續不見。拿掉 tests/watch_tick.rs 第 40 列會紅。
        if seen.lent {
            return Dispatch::Done;
        }
        // 第 4～7 步在 `start_unit`（收尾工人共用）：這件工作還有別的單位活著就不起，沒有才叫下面的準備、起、加進這一輪的名單。
        // 第 5～6 步（搬舊資料夾、起 AI 前那幾關、準備資料夾、寫派工單）是 `prepare_ai`，一定在檢查之後才做。
        let ticket = Ticket {
            job,
            step,
            run,
            entry,
            now,
        };
        let started = self.start_unit(now, (job, Who::Job), &mine, |me| {
            me.prepare_ai(now, &readable, ticket, &seen, &mine)
        });
        match started {
            UnitStart::Busy(alive) => self.wait_for_old(now, job, run, &alive),
            UnitStart::NotYet => Dispatch::NotYet,
            // 多半是等太久，晚一點可能真的起來。電腦擠時最容易這樣，不算的話後面的會一輪起一件。
            // 拿掉 tests/worker_queue.rs 的 `a_start_that_errors_still_takes_the_turn` 會紅；上面那種也算的話
            // `a_failed_start_keeps_its_place_when_it_has_to_wait_again` 會紅。
            UnitStart::Unclear => {
                self.took_turn(now, &readable, step, run, false);
                Dispatch::NotYet
            }
            UnitStart::Stopped(d) => d,
            // 第 8 步：記借出。先起後記：起不來時資料檔裡沒有「借出了」。
            UnitStart::Started => {
                self.took_turn(now, &readable, step, run, true);
                self.lend(now, job, run, &mine, true)
            }
        }
    }

    /// 起一個工人（AI 工人、背景程式格子、放棄後的收尾、兩種查的 AI）的唯一一處。
    /// `Job`：同一件工作同時最多一個工人——
    /// 這件工作還有別的單位活著（`job_prefix` 開頭、不是 `unit` 本身）就回 `Busy`，不叫 `prepare`。
    /// 兩種查的 AI 合起來的空位不在這裡判：它們整理紀錄前就判（`lookers_full`），記在看是在起工人那一刻，
    /// 同一輪後面那支數得到前面那支，這裡再判一次永遠輪不到。
    /// `Beside` 跟做事的 AI 同時在，不算那件工作的工人：不看 `job_prefix`、不讀也不寫 `unsure`。
    /// 寫了會擋住做事那支下一次起（tests/stall_flow.rs 守）；清掉的話，做事那支「上次起的時候回錯」的紀錄會被抹掉，
    /// 同一件可能同時起兩支（兩者同時成立演不出來，沒有測試守，見 tests/stall_flow.rs 檔頭）。
    /// 檢查一定在 `prepare` 之前：AI 那支的準備會搬資料夾，舊工人活著時不能做。拿掉這個檢查 tests/watch_tick.rs 第 2、6 列
    /// 與 tests/worker_kill.rs 劇本一會紅。`prepare` 回要起的指令，或不起的原因（`NotYet`、`Stopped`）。
    /// 起不來時資料檔什麼都沒記，tick 不會把它當成不見了。同名的已經在也算起了。
    ///
    /// 起的時候回錯不等於沒起：逾時的那種，系統可能晚一點才真的起它。所以記進 `unsure`，那件工作換了執行編號
    /// （暫停再繼續、重派）時先不起別的名字，等舊的出現（照上面的 `Busy` 請收）或確定看不到它滿 `UNSURE_FOR`。
    fn start_unit(
        &mut self,
        now: Millis,
        (job, who): (JobId, Who),
        unit: &str,
        prepare: impl FnOnce(&mut Self) -> Result<WorkerCommand, UnitStart>,
    ) -> UnitStart {
        let prefix = self.names.job_prefix(job);
        let Some(all) = self.alive_now(now) else {
            return UnitStart::NotYet;
        };
        let of_job = who == Who::Job;
        if of_job {
            let alive: Vec<String> = all
                .iter()
                .filter(|u| u.starts_with(&prefix) && *u != unit)
                .cloned()
                .collect();
            if !alive.is_empty() {
                return UnitStart::Busy(alive);
            }
            // 累計滿 `UNSURE_FOR` 的在 `alive_now` 就放開了。拿掉這段 tests/watch_tick.rs 第 81～83、89 列會紅。
            if let Some(u) = self.unsure.get(&job)
                && u.unit != unit
            {
                return UnitStart::NotYet;
            }
        }
        let cmd = match prepare(self) {
            Ok(cmd) => cmd,
            Err(not) => return not,
        };
        match self.services.start(unit, &cmd) {
            Ok(Started::Started) => self.current.started += 1,
            Ok(Started::AlreadyThere) => {}
            Err(e) => {
                if of_job {
                    let unit = unit.to_string();
                    self.unsure.insert(
                        job,
                        Unsure {
                            unit,
                            gone_for: 0,
                            listed_at: None,
                        },
                    );
                }
                let next = if of_job {
                    "這一步還沒開始做，下一輪再試"
                } else {
                    "看有沒有卡住的工人起不來，這一列不看了"
                };
                self.error(format!("工作 {job} {next}：{e}"));
                return UnitStart::Unclear;
            }
        }
        if of_job {
            self.unsure.remove(&job);
        }
        // 自己起的加進這一輪的名單：同一輪再交到同一件工作（換了執行編號）時看得到它，不會起第二個。
        if let Some((_, Ok(set))) = &mut self.alive_now {
            set.insert(unit.to_string());
        }
        UnitStart::Started
    }

    /// 兩種查的 AI（查停下原因、看有沒有卡住）合起來是不是已經有 `store/checkup.rs` 的 `MOST` 支記著在看。
    /// 要起查的 AI 的一方整理紀錄之前判（滿位時不整理、不寫資料檔）；記在看是在起工人那一刻，同一輪後面那支數得到前面那支。
    /// 讀不到當成滿了（少看一次不會出事，多起會搶電腦）。
    fn lookers_full(&mut self) -> bool {
        match self.reader.running_lookers() {
            Ok(n) => n >= crate::store::checkup::MOST,
            Err(e) => {
                self.error(format!("數不出幾支查的 AI 在看：{e}"));
                true
            }
        }
    }

    /// AI 工人與背景程式格子起之前的準備（`try_start` 的第 5～6 步）：回要起的指令，或不起的原因。
    #[expect(
        clippy::too_many_lines,
        reason = "起 AI 之前的每一道關照順序排，註解寫了誰要在誰前面"
    )]
    fn prepare_ai(
        &mut self,
        now: Millis,
        readable: &Readable,
        t: Ticket,
        seen: &Seen,
        mine: &str,
    ) -> Result<WorkerCommand, UnitStart> {
        let Ticket { job, step, run, .. } = t;
        self.blocked_since.remove(&(job, run));
        // 第 5 步：上一輪起了、還沒記借出就被砍，工人已經做完：補記，結果由 tick 收。資料夾要是這次執行的
        // （派工單記的開始時間對得上）；不是的（重建資料檔前留下的同名資料夾）搬到旁邊再重新派，舊結果不算數。
        // 拿掉這個比對第 25 列會紅。記過借出的走不到這裡（第 3.5 步），交完結果才死的由第 36 列守。
        let dir = run_dir(&self.config.run_root, job, run);
        let (ours, opened) = (seen.order_matches, seen.opened);
        if dir.exists() {
            if ours && dir.join(RESULT_FILE).exists() {
                return Err(UnitStart::Stopped(self.lend(now, job, run, mine, false)));
            }
            if !ours {
                let mut name = dir.file_name().unwrap_or_default().to_os_string();
                name.push(format!(".old-{now}"));
                if let Err(e) = std::fs::rename(&dir, dir.with_file_name(name)) {
                    self.error(format!(
                        "工作 {job}：舊的執行資料夾 {} 搬不開：{e}",
                        dir.display()
                    ));
                    return Err(UnitStart::NotYet);
                }
            }
        }
        let is_program = (readable.table.as_ref())
            .and_then(|t| t.steps.get(step))
            .is_some_and(|s| matches!(s.body, Body::Program { .. }));
        // 第 5.5 步：要叫 AI 的格子起工人前先過 `gate.rs` 那幾關（7 天那道擋有給、有驗過的版本、帳號沒停、額度沒快用完）。沒過不起、不記借出，
        // 時限從交給工人才算（`engine/mod.rs` 的 `check_timeouts`），所以等的時間不算進那一格的時限。
        // 檢查跟「起」放同一個函式；拿掉這段 tests/watch_tick.rs 帳號停著那幾列會紅。
        // 編輯器那關看這一格要接回哪段對話；不綁撞額度開關（升版檢查的對話一樣可能被人打開）。
        // 拿掉 tests/watch_tick.rs 第 77 列會紅。
        // 本機保護清單讀不懂也不起；拿掉 tests/watch_tick.rs 的 `an_unreadable_guard_file_holds_the_ai_until_fixed` 會紅。
        // 手冊讀不到也不起，不讓 AI 少了標準照做；拿掉 tests/handbook_live.rs 會紅。
        let blocked = if is_program {
            None
        } else {
            let gate = if self.config.quota_pause {
                self.gate_check(now)
            } else {
                None
            };
            gate.or_else(|| self.editor_check(now, job, readable, step))
                .or_else(|| self.guard_check())
                .or_else(|| self.handbook_check(readable, step))
        };
        // 其他關卡都過了才排隊：等額度的不占隊伍。拿掉這次呼叫 tests/worker_queue.rs 會紅。
        let blocked = match blocked {
            Some(b) => {
                self.queue.leave(job);
                Some(b)
            }
            None => self.turn_check(now, readable, t, seen),
        };
        if let Some(b) = blocked {
            self.blocked.insert(job, b);
            return Err(UnitStart::NotYet);
        }
        self.blocked.remove(&job);
        // 第 6 步：AI 的資料夾、派工單。AI 格子與背景做的程式格子各一種派工單、各起一種程式。
        // 收尾不叫 `prepare_work`：它在歸屬記號不在時會把控制程式那份改名成 `.old-`、再建一個空的 AI 資料夾，
        // 收尾刪到一半被砍、重派時就刪不到了（`cleanup.rs` 檔頭）。拿掉這個判斷 tests/workspace_flow.rs 收尾被砍那支會紅。
        let program = (readable.table.as_ref())
            .and_then(|t| t.steps.get(step))
            .and_then(|s| match &s.body {
                Body::Program { action, .. } => Some(action.as_str()),
                _ => None,
            });
        let work = if program == Some(CLEANUP) {
            Ok(Places::beside_work(&self.config.work_root).ai(job))
        } else {
            match self.prepare_work(now, job, readable.row.created_at) {
                Err(NoOrder::Later(why)) => {
                    self.error(format!("工作 {job}：{why}"));
                    return Err(UnitStart::NotYet);
                }
                // 停下的那種照派工單組不出來的走（下面 `NoOrder::Stop`）。
                other => other,
            }
        };
        let wrote = match work {
            Err(stop) => Err(stop),
            Ok(_) if is_program => self
                .program_order(readable, t, opened, now)
                .and_then(|o| {
                    program_message::write_order(&dir, &o)
                        .map_err(|e| NoOrder::Later(format!("派工單寫不進 {}：{e}", dir.display())))
                })
                .map(|()| self.config.program_argv.clone()),
            // 叫起來看的那次：這張派工單已經寫過（起工人時系統回錯、其實晚一點才起）就照用，印的與記的才是同一批。
            Ok(_) if ours && matches!(read_order(&dir), Ok(Some(o)) if o.lead.is_some()) => {
                Ok(self.config.worker_argv.clone())
            }
            Ok(work) => self
                .order(readable, t, opened, work, seen.interrupted, seen.retried)
                .and_then(|o| {
                    write_order(&dir, &o)
                        .map_err(|e| NoOrder::Later(format!("派工單寫不進 {}：{e}", dir.display())))
                })
                .map(|()| self.config.worker_argv.clone()),
        };
        let mut argv = match wrote {
            Ok(argv) => argv,
            Err(NoOrder::Later(why)) => {
                self.error(format!("工作 {job} 第 {step} 格：派工單組不出來：{why}"));
                return Err(UnitStart::NotYet);
            }
            // 再來一次多半還是一樣：停下等你，不每輪重試。改成「下一輪再來」tests/prompt_parts.rs 讀不到說明檔那支會紅。
            Err(NoOrder::Stop(reason)) => {
                return Err(self.no_order(job, run, Event::Broken { run, reason }));
            }
            Err(NoOrder::Unmerged(doubt, reason)) => {
                let event = Event::Unmerged { run, reason, doubt };
                return Err(self.no_order(job, run, event));
            }
        };
        // 第 7 步（`start_unit` 起）的指令：執行資料夾接在最後。
        argv.push(dir.into_os_string());
        Ok(WorkerCommand {
            argv,
            env: self.config.worker_env.clone(),
        })
    }

    /// 派工單組不出來、要停下的：送那件事，照收沒收下回巡查。
    fn no_order(&mut self, job: JobId, run: u64, event: Event) -> UnitStart {
        UnitStart::Stopped(match self.send(job, run, event) {
            Sent::Took | Sent::Refused => Dispatch::Done,
            Sent::Unreadable | Sent::Retry | Sent::Closed => Dispatch::NotYet,
        })
    }

    /// 這一輪的活著的名單：`now` 跟上次問的不同才問系統，相同就用記著的（名單綁時間，不靠 `tick` 結尾清）。
    /// 問不到記 `unreachable`、回 `None`（同一輪不重問）。巡查一輪交工人與 `tick` 用同一個 `now`。
    /// 問到新的一份時順手看 `unsure`：名單上有它就放開（之後照「還有別的單位活著」或補記借出走），先前請停的也不算數：
    /// 那時它還不在（tests/watch_tick.rs 第 91 列守）。沒有它就累計離上一份名單多久
    /// （最多 `UNSURE_STEP`，第 92 列守），滿 `UNSURE_FOR` 放開。
    fn alive_now(&mut self, now: Millis) -> Option<&BTreeSet<String>> {
        if self.alive_now.as_ref().is_none_or(|(at, _)| *at != now) {
            let got = self
                .services
                .alive(&self.names.all_prefix())
                .map(|a| a.into_iter().collect::<BTreeSet<String>>())
                .map_err(|e| e.to_string());
            if let Ok(set) = &got {
                self.unsure.retain(|_, u| {
                    if set.contains(&u.unit) {
                        self.stop_asked.remove(&u.unit);
                        return false;
                    }
                    let last = u.listed_at.replace(now).unwrap_or(now);
                    u.gone_for += (now - last).clamp(0, UNSURE_STEP);
                    u.gone_for < UNSURE_FOR
                });
            }
            self.alive_now = Some((now, got));
        }
        if let Some((_, Err(why))) = &self.alive_now {
            let why = why.clone();
            self.unreachable(&why);
            return None;
        }
        match &self.alive_now {
            Some((_, Ok(set))) => Some(set),
            _ => None,
        }
    }

    /// 這次執行在資料檔與執行資料夾裡的樣子。讀不到資料檔記一筆錯、回 `None`。
    fn seen(&mut self, job: JobId, run: u64, step: usize, entry: u32) -> Option<Seen> {
        let rows = match self.reader.runs(job) {
            Ok(rows) => rows,
            Err(e) => {
                self.error(format!("工作 {job}：讀不到每次執行：{e}"));
                return None;
            }
        };
        // 這一格這一次進格，緊接著的上一次執行是不是做到一半被收掉的（工人不見了，或移出本週時被停下）。
        // 重派與停下後再開始都是同一個 `entry`、只換執行編號；執行編號每件工作只會變大。
        // 只看最後一筆：中間隔了一次 AI 自己交結果的就不算（改成看任何一筆，tests/watch_tick.rs
        // 第 48 列會紅）。「同一格、同一次進格」現在不會改變結果：照 `decide.rs`，
        // 不見了、被停下之後只會同一格同一次進格重做，換格一定隔著一次交結果；留著是防之後多了別的走法時，
        // 下一格的 AI 收到不屬於它的「被中斷了」。
        // 撞額度被收掉（`limited`）也算：AI 做到一半被收，接回同一段對話時要先看做到哪。
        // `lost`、`halted`、`limited` 三個字的正本在 `store/apply.rs`，tests/watch_tick.rs 真的走過資料檔對回去。
        // `step` 照工作現在用的那一版：換版時每一列改成新版序號；另一版沒有的格子（換過去時舊版才有、換回時
        // 新版才有）改成 10000 加原序號，跟另一版任何一格都不相等，所以下面的 `interrupted` 與 `retried` 都不會把
        // 別版那格的執行當成這格的上一次（換回由 tests/job_upgrade.rs 的插一格 AI 那支守，換過去由
        // tests/job_switch.rs 的 `steps_only_the_old_version_has_get_out_of_the_way` 守）。另外換回時叫停的那次收尾成
        // `cancelled` 不是 `halted`：新舊都有的同一格被叫停後，舊版的 AI 也不會收到「被中斷了」。
        let last = rows
            .iter()
            .filter(|r| r.run < run && r.step == step && r.entry == entry)
            .max_by_key(|r| r.run);
        let interrupted = last.is_some_and(|r| {
            // 被停下的要真的借出過工人才算：還沒起工人就被移出本週，AI 根本沒跑過（tests/watch_tick.rs 第 49 列守）。
            // `lost` 一定借出過（記了借出才會判不見）。
            match r.result.as_deref() {
                Some("lost" | "limited") => true,
                Some("halted") => r.worker.is_some(),
                _ => false,
            }
        });
        // 上一次是停下來問你、你答了才有這一次（`asked` 的正本也在 `store/apply.rs`）。
        let answered = last.is_some_and(|r| r.result.as_deref() == Some("asked"));
        // 同一格同一次進格有更早的執行（被砍後重派、出錯後按再試）：題目請 AI 把前面幾次改的也列進改檔清單
        // （取回的底也是同一次進格沿用，清單是累計的）。被退回重做是新的一次進格，不算。
        // 改成只看 `interrupted` 的話 tests/watch_tick.rs 第 48 列會紅；被退回重進算重來的話第 44 列會紅。
        let retried = rows
            .iter()
            .any(|r| r.run < run && r.step == step && r.entry == entry);
        let row = rows.into_iter().find(|r| r.run == run);
        let opened = row.as_ref().map(|r| r.started_at);
        let dir = run_dir(&self.config.run_root, job, run);
        // 兩種派工單（AI、背景程式格子）都認：記的開始時間要跟資料檔的對得上。
        let order_matches = match read_order(&dir) {
            Ok(Some(o)) => o.opened_at.is_some() && o.opened_at == opened,
            _ => {
                matches!(program_message::read_order(&dir), Ok(Some(o)) if Some(o.started_at) == opened)
            }
        };
        Some(Seen {
            lent: row.is_some_and(|r| r.worker.is_some()),
            order_matches,
            opened,
            interrupted,
            retried,
            answered,
        })
    }

    /// 這件工作的 AI 資料夾，回它的路徑。歸屬記號 `j<工作>.owner` 記的建立時間跟資料檔的對得上，就是這件工作的，
    /// 補建資料夾就好；其餘（沒有記號、對不上、讀不懂）舊資料夾（不是空的才搬）、舊的對話編號紀錄檔與舊的底改名搬開，
    /// 再寫記號、建資料夾。先寫記號再建資料夾：死在中間，下一輪記號對得上、補建就好。
    /// 不看「是不是這件工作第一次執行」：程式格也發執行編號，第一格不是 AI 格就認不出來。
    /// 拿掉搬開 tests/watch_tick.rs 第 45 列會紅。
    fn prepare_work(
        &self,
        now: Millis,
        job: JobId,
        created_at: Millis,
    ) -> Result<PathBuf, NoOrder> {
        let root = &self.config.work_root;
        let work = root.join(format!("j{job}"));
        let owner_name = format!("j{job}.owner");
        // 讀不到（磁碟的錯、權限）不算對不上：搬開的話這件工作的對話就接不回了，回錯、下一輪再試
        // （tests/watch_tick.rs 第 50 列守）。只有不在、讀不懂、對不上才搬。
        let ours = match read_json::<Owner>(root, &owner_name, OWNER_FORMAT) {
            Ok(Some(o)) => o.created_at == created_at,
            Ok(None) | Err(ReadError::Bad { .. }) => false,
            Err(ReadError::Io(e)) => {
                return Err(NoOrder::Later(format!(
                    "歸屬記號 {} 讀不到：{e}",
                    root.join(&owner_name).display()
                )));
            }
        };
        if !ours {
            let non_empty = std::fs::read_dir(&work).is_ok_and(|mut d| d.next().is_some());
            if non_empty {
                let old = root.join(format!("j{job}.old-{now}"));
                std::fs::rename(&work, &old)
                    .map_err(|e| format!("舊的 AI 資料夾 {} 搬不開：{e}", work.display()))?;
            }
            // 舊工作改名留著的舊份也改名，新的同號工作收尾刪不到它（`workspace::retire_kept`）。
            // 拿掉這行 tests/workspace_cleanup.rs「資料檔重建後舊工作的 .kept- 留著」那列會紅。
            workspace::retire_kept(root, job, now)?;
            let run_root = &self.config.run_root;
            move_aside(&talks_path(run_root, job), now, "舊的對話編號紀錄檔")?;
            move_aside(&base_dir(run_root, job), now, "舊的底")?;
            move_aside(&before_path(run_root, job), now, "舊的起點")?;
            let control = Places::beside_work(root).control(job);
            move_aside(&control, now, "舊的控制程式那份")?;
            std::fs::create_dir_all(root)
                .map_err(|e| format!("建不了 AI 資料夾的上層 {}：{e}", root.display()))?;
            write_owner(root, job, created_at)?;
        }
        // 是捷徑就停下等你：AI 格子與程式格子都從這裡過。指去的地方不在時，下面那行會回錯、每輪再試，沒有卡。
        workspace::own_dir(&work)
            .map_err(|why| NoOrder::Stop(workspace::linked_note(&why, workspace::NO_AI)))?;
        std::fs::create_dir_all(&work)
            .map_err(|e| format!("建不了 AI 的資料夾 {}：{e}", work.display()))?;
        Ok(work)
    }

    /// 舊工人還活著：每一個都請收（請成功過的不再請）、回「還不行」；這次執行等滿 `stop_deadline` 還這樣，就強制砍舊的，
    /// 這次執行送「沒做完：舊工人收不掉」讓工作停下等你。沒回應不等於收不掉，所以每一個都要系統收下請求滿 `stop_deadline`
    /// 才算等滿（一直沒收下的由 `ask_stop` 強制砍、砍完再等一次），有一個沒砍成也不送、下一輪再砍。
    /// 拿掉任何一個 tests/watch_tick.rs 第 84 列會紅。
    fn wait_for_old(&mut self, now: Millis, job: JobId, run: u64, alive: &[String]) -> Dispatch {
        let first = *self.blocked_since.entry((job, run)).or_insert(now);
        for unit in alive {
            self.ask_stop(now, unit);
        }
        let since = alive.iter().try_fold(first, |since, unit| {
            let ok = self.stop_asked.get(unit)?.ok?;
            Some(since.max(ok))
        });
        if since.is_none_or(|at| now.saturating_sub(at) < ms(self.config.stop_deadline)) {
            return Dispatch::NotYet;
        }
        let mut killed = true;
        for unit in alive {
            killed &= self.kill(now, unit);
        }
        if !killed {
            return Dispatch::NotYet;
        }
        let reason = format!(
            "舊工人收不掉：請系統收掉 {} 秒後還活著，已強制砍（{}）",
            self.config.stop_deadline.as_secs(),
            alive.join("、")
        );
        match self.send(job, run, Event::Broken { run, reason }) {
            Sent::Took | Sent::Refused => {
                self.current.stuck += 1;
                self.blocked_since.remove(&(job, run));
                Dispatch::Done
            }
            Sent::Unreadable | Sent::Retry | Sent::Closed => Dispatch::NotYet,
        }
    }

    /// 記借出。改到 0 列＝這次執行已經結束（剛被取消）：活著的那個請收，回 Done。
    fn lend(&mut self, now: Millis, job: JobId, run: u64, unit: &str, alive: bool) -> Dispatch {
        // 活著的先問主程序是哪一支，跟借出同一筆記下來，重開後拿它核對。問不到就先不記借出：
        // 下一輪第 3 步會再來。拿掉這段（問不到照記）tests/watch_tick.rs 第 32 列會紅。
        // 單位在、表裡卻沒有它（主程序已經結束：做很快或剛被砍）照記、兩欄空著，之後由 tick 收結果或判不見。
        let proc = if alive {
            match self.services.procs(unit) {
                Ok(found) => found.get(unit).copied(),
                Err(e) => {
                    self.unreachable(&e.to_string());
                    return Dispatch::NotYet;
                }
            }
        } else {
            None
        };
        let lease_until = now.saturating_add(ms(self.config.lease));
        let act = LedgerAct {
            job,
            run,
            write: Ledger::Lend {
                worker: unit.to_string(),
                lease_until,
                proc,
            },
        };
        match self.handle.ledger(act) {
            Ok(true) => {
                self.lent_now.insert((job, run));
                self.current.lent.push(Mark {
                    job,
                    run,
                    at: now,
                    lease_until: Some(lease_until),
                });
                Dispatch::Done
            }
            Ok(false) => {
                if alive {
                    self.ask_stop(now, unit);
                }
                // 正常是剛被取消；這次執行根本沒有那一列（升上來的舊工作）就記一筆，不然工作停在在跑卻沒人知道。
                if let Ok(rows) = self.reader.runs(job)
                    && !rows.iter().any(|r| r.run == run)
                {
                    self.error(format!(
                        "工作 {job} 執行 {run}：沒有每次執行那一列，借出記不上，工人已請收"
                    ));
                }
                Dispatch::Done
            }
            Err(e) => {
                self.error(format!("工作 {job}：記不了借出：{e}"));
                Dispatch::NotYet
            }
        }
    }

    /// 派工單的 `ai.argv`：`ai_argv`，第一個換成換版那一格現在的值（有那一格的話）。
    /// 那一格是空的回錯，不拿 `ai_argv` 裡的頂替：那是 PATH 上沒驗過的那支。這是 `gate_check` 之外的第二道，
    /// 改成頂替的話 tests/watch_tick.rs 的 `an_order_never_falls_back_to_the_unverified_program` 會紅。
    fn ai_argv(&self) -> Result<Vec<String>, String> {
        let mut argv = self.config.ai_argv.clone();
        if let Some(p) = &self.config.ai_program {
            let program = p.get().ok_or(gate::NO_CLAUDE_ROW)?;
            match argv.first_mut() {
                Some(first) => *first = program,
                None => argv.push(program),
            }
        }
        Ok(argv)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "派工單的每一欄從哪裡來都在這裡填，少一欄編不過"
    )]
    fn order(
        &mut self,
        r: &Readable,
        t: Ticket,
        opened_at: Option<Millis>,
        work: PathBuf,
        interrupted: bool,
        retried: bool,
    ) -> Result<Order, NoOrder> {
        let Ticket {
            job,
            step,
            run,
            entry,
            now,
        } = t;
        let table = r.table.as_ref().ok_or("讀不到步驟表")?;
        // 所有 AI 都從這裡派出去，只擋這一處就夠。拿掉的話 tests/redteam_table.rs 會紅。
        if table.redteam && !self.config.stage {
            return Err(NoOrder::Stop(REDTEAM_ONLY_STAGE.to_string()));
        }
        let s = table.steps.get(step).ok_or("步驟表沒有這一格")?;
        if let Body::Children { wake: Some(w), .. } = &s.body {
            return self.wake_order(r, t, opened_at, work, interrupted, (s, w));
        }
        let Body::Ai {
            prompt,
            model,
            gives_criteria,
            checks_criteria,
            gives,
            reads,
            keeps_changes,
            helpers,
            ..
        } = &s.body
        else {
            return Err("這一格不是 AI 格子".to_string().into());
        };
        // 跟巡查判逾時同一個算法：有人看的 AI 格子沒寫時限是 `None`，題目不提、說明卡照問。
        let limit = engine::ai_limit(table, step);
        // 歷史讀不回來就停下，不默默接回前一個 AI：再來一次還是一樣。資料檔其他的錯下一輪再試。
        let (talk, took_over) = self.talk_now(r, s).map_err(|e| match e {
            StoreError::BadState { .. } => NoOrder::Stop(e.to_string()),
            e => NoOrder::Later(e.to_string()),
        })?;
        let frozen = self
            .reader
            .frozen(&r.row.fingerprint)
            .map_err(|e| e.to_string())?;
        let text = frozen
            .files
            .get(prompt)
            .ok_or_else(|| format!("凍結裡沒有提示詞 {prompt}"))?;
        let style = match &table.style {
            None => None,
            Some(path) => Some(
                (frozen.files.get(path))
                    .ok_or_else(|| format!("凍結裡沒有寫作風格 {path}"))?
                    .clone(),
            ),
        };
        let risk = if gives.iter().any(|g| g == DIRECTION) {
            // 歷史讀不回來不擋派工：照沒改過的寫。
            let origin = match self.reader.history(job) {
                Ok(h) => Some(risk::origin(&h, &r.row.job)),
                Err(StoreError::BadState { .. }) => None,
                Err(e) => return Err(NoOrder::Later(e.to_string())),
            };
            let stops = (self.reader.plan_stops(job, &frozen))
                .map_err(|e| NoOrder::Later(e.to_string()))?;
            risk_text(table, &r.row, origin, stops)?
        } else {
            None
        };
        // 有控制程式那份（表裡有開資料夾那格）就用它的 git 取回；沒有的（改版工作、舊的表）照設定。
        // `prepare_work` 已經把別件工作留下的那份搬開，這裡在的就是這件的。
        let control = Places::beside_work(&self.config.work_root).control(job);
        let use_git =
            self.config.collect != CollectKind::Off && workspace::git_dir(&control).is_dir();
        // 要在 `restore_for` 之前：它也看起點在不在，不見時會當成還沒開分支、把沒取回的改動還原掉。
        // 這裡不自己補：組派工單在巡查那條執行緒，不能等網路；不重抓主分支，補的那顆就拿不準。
        // 起點不見、但上一次檢查的紀錄還在：放過，工人起 AI 之前會照紀錄還原（`GitChanged::before`）。只看檔在不在還不夠：
        // 沒有開分支那格的步驟表也有紀錄，會被當成開過。開過了沒只在這裡算一次，下面都用它。
        let started = use_git && workspace::read_ref_soon(&control, workspace::REF_BASE)?.is_some();
        let branched = started || (use_git && self.branch_opened(job, run, table)?);
        if branched && !started && !rerun_mark::has_note(&control) {
            let main = self.changes_for(job, &r.row.project)?.main;
            // `base_gone` 會清鎖檔：這件沒有活著的工人，沒有別的 git 在用這一份。
            return Err(NoOrder::Stop(base_gone(&control, &main)));
        }
        let restore = if use_git {
            restore_for(&self.reader, t, table, &control, branched)?
        } else {
            false
        };
        // 看結果的格子（分支開好了、這一格不留改動：審程式、交接）多給這次的改動與前面幾格給使用者看的檔。
        // 標了 `keeps_changes` 的（實作）看自己的資料夾就是最新的；分支還沒開的（計畫、示意圖）還沒有改動。
        let looks = branched && !*keeps_changes;
        let wraps = gives.iter().any(|g| g == LEFTOVERS);
        let mut mockup = self.latest_mockup(job)?;
        // 使用者中途說過的話，讀走的那個 AI 之外都收不到：寫計畫、審計畫、實作、審程式、交接都再列一次。拍圖的不給：它不改程式。
        // 示意圖那關是誰過的只給小修的實作與審程式：小修的「要改什麼」與完成條件在示意圖之前就鎖了，要知道兩邊不同時照哪個；
        // 一般工作的計畫寫在示意圖之後，「畫面照它做」那句不變。
        // 目標、說明跟「哪天改過」同一次讀：`r` 是這一輪開頭讀的，中間剛好換過的話，會把舊的印成現在的。
        let ((purpose, about), goal_changed) = (self.reader)
            .one_read(|_| {
                let now = self.reader.goal_now(job)?;
                Ok((now, self.reader.goal_changed(job, table)?))
            })
            .map_err(|e| NoOrder::Later(e.to_string()))?;
        let later = |e: StoreError| NoOrder::Later(e.to_string());
        // 這一格這次進格問過、答了的題（答完接著做的那次執行才有）。
        let mut answers = self.reader.answered_in(job, step, entry).map_err(later)?;
        let feedback = (self.reader)
            .mark_before(
                job,
                goal_changed.as_ref(),
                &r.row.job.feedback,
                &mut answers,
            )
            .map_err(later)?;
        let mut mockup_talk = Vec::new();
        let hears = |g: &String| [REVIEW, PLAN, HANDOFF].contains(&g.as_str());
        if *keeps_changes || gives.iter().any(hears) {
            let talk = (self.reader.mockup_talk(&r.row, before_plan_ok(table, step)))
                .map_err(|e| NoOrder::Later(e.to_string()))?;
            if let Some(m) = &mut mockup
                && table.facts.contains_key(NEEDS_MOCKUP)
                && !gives.iter().any(|g| g == HANDOFF)
            {
                m.by_you = talk.by_you;
            }
            mockup_talk = (talk.said.into_iter())
                .map(|(at, text)| format!("{}{text}", said_before(goal_changed.as_ref(), at)))
                .collect();
        }
        // 審計畫的看寫那份計畫時的筆記，不是最新的：計畫寫好之後才談的，不能拿來說計畫寫錯。拍圖的不給：它只拍圖。
        let of_plan = is_plan_review(table, step);
        let editor_talk = if gives.iter().any(|g| g == SHOTS) {
            Ok(None)
        } else if of_plan {
            self.reader.talk_read_by_plan(job)
        } else {
            self.reader.job_talk(job)
        };
        let editor_talk = (editor_talk.map_err(|e| NoOrder::Later(e.to_string()))?)
            .map(|t| EditorTalk::of(t, of_plan));
        // 後來改成不碰畫面的不給：那是舊圖。拍的那格也不給，免得直接交。
        let ui_changed = r.row.job.facts.get(UI_CHANGED) == Some(&Value::Bool(true));
        let shots = if ui_changed && !gives.iter().any(|g| g == SHOTS) {
            self.latest_shots(job)?
        } else {
            None
        };
        let ci = if gives.iter().any(|g| g == PR)
            && let Some(pr) = self.reader.pr_row(job).map_err(later)?
        {
            let log = self.reader.ci_log(job).map_err(later)?;
            let project = self.reader.project(&r.row.project).map_err(later)?;
            // 讀不懂當成沒存下來，題目會說。
            OrderCi::of(
                &feedback,
                &pr,
                log.and_then(|t| serde_json::from_str(&t).ok()),
                // 工人在 AI 起來之前怎麼問 GitHub；組不出來是原因，題目寫問不到。
                self.ci_ask(project.as_ref(), job).map_err(later)?,
            )
        } else {
            None
        };
        let mut brief = OrderBrief {
            ci,
            title: r.row.title.clone(),
            purpose,
            about,
            goal_changed,
            issue: r.row.issue,
            repo_notes: repo_notes(&work).map_err(NoOrder::Stop)?,
            // 會改 AI 的資料夾：走到這裡時確定沒有舊工人活著。原檔讀不到不擋，題目與首頁都會說。
            lessons: self.lessons_for(&r.row.project, gives, &work)?,
            uploads: self.uploads_for(&r.row.project)?,
            style,
            risk,
            mockup,
            mockup_talk,
            editor_talk,
            editor_edits: self.editor_edits_for(t, *keeps_changes, gives)?,
            shots,
            changes: if looks {
                Some(self.changes_for(job, &r.row.project)?)
            } else {
                None
            },
            // 不收改檔的表：每次進格 `foreman-to-user/` 會先清空，被退回時要從這裡拿上一版接著改。
            // 其他格子在使用者改過產出時也給，題目點名哪份改過（`given_for`）。
            given: self.given_for(job, looks || table.no_changes)?,
            checks: if gives.iter().any(|g| g == "review") {
                (self.reader.latest_checks(job))
                    .map_err(|e| NoOrder::Later(e.to_string()))?
                    .map(|c| checks_brief(&c))
            } else {
                None
            },
            others: (wraps.then(|| self.reader.others_busy(job, &r.row.project)))
                .transpose()
                .map_err(|e| NoOrder::Later(e.to_string()))?,
            blocks: (wraps.then(|| self.reader.blocks_to_join(&r.row.project)))
                .transpose()
                .map_err(|e| NoOrder::Later(e.to_string()))?,
            chores: (wraps.then(|| self.reader.chores_to_match(now, job, &r.row.project)))
                .transpose()
                .map_err(|e| NoOrder::Later(e.to_string()))?,
            elsewhere: if wraps && !table.no_changes {
                (self.reader.chores_elsewhere(now, job, &r.row.project))
                    .map_err(|e| NoOrder::Later(e.to_string()))?
            } else {
                None
            },
            batch: if wraps || gives.iter().any(|g| g == DIRECTION) {
                (self.reader.chores_in(job)).map_err(|e| NoOrder::Later(e.to_string()))?
            } else {
                Vec::new()
            },
            script: if table.facts.contains_key(OUTSIDE) {
                (self.reader.project(&r.row.project))
                    .map_err(|e| NoOrder::Later(e.to_string()))?
                    .and_then(|p| p.checks)
            } else {
                None
            },
            no_changes: table.no_changes,
            project_at: if gives.iter().any(|g| g == TAKE) {
                (self.reader.project(&r.row.project))
                    .map_err(|e| NoOrder::Later(e.to_string()))?
                    .map(|p| p.path)
            } else {
                None
            },
            // 要等分類那份（`to_sort`）組好才知道要不要帶，在下面補。
            settle: None,
        };
        let pr_title = if gives.iter().any(|g| g == PR) {
            let later = |e: StoreError| NoOrder::Later(e.to_string());
            let project = self.reader.project(&r.row.project).map_err(later)?;
            match project.as_ref().and_then(|p| title_rule(table, p)) {
                None => None,
                Some(rule) => Some(OrderTitle {
                    rule: rule.to_string(),
                    last: (self.reader.pr_text(job).map_err(later)?)
                        .and_then(|t| title::take(&t).0),
                }),
            }
        } else {
            None
        };
        let only_checks =
            if *checks_criteria && r.row.job.criteria.locked.is_some() && ci_answers(table, step) {
                let later = |e: StoreError| NoOrder::Later(e.to_string());
                let last = self.reader.latest_checks(job).map_err(later)?;
                Some(OnlyChecks {
                    script: (self.reader.project(&r.row.project).map_err(later)?)
                        .and_then(|p| p.checks),
                    // 舊的檢查結果沒記有沒有動到腳本：當成動到了。
                    script_changed: last.is_some_and(|c| c.script_changed.unwrap_or(true)),
                    left: self.reader.left_to_github(job).map_err(later)?,
                })
            } else {
                None
            };
        let answered = if wraps {
            self.answered_now(r, step)?
        } else {
            Vec::new()
        };
        let staging = (self.staging_root(job)?).map(|root| outputs::staging_dir(&root, job, run));
        let watch = self.watch_for(job, &work, true).map_err(NoOrder::Later)?;
        // 你說過、還沒送到的話。審查與拍圖的 AI 不改檔：給了它就算讀到，之後沒有人照做，所以留給會動手的那一格。
        // 審查的列給它看（`waiting_words`），沒做到的判不過；拍圖的只管拍，不列。
        let unsent = (self.reader.unsent_chat(job)).map_err(|e| NoOrder::Later(e.to_string()))?;
        let (chat, waiting_words) = if gives.iter().any(|g| g == REVIEW) {
            (Vec::new(), unsent)
        } else if s.reviews() {
            (Vec::new(), Vec::new())
        } else {
            (unsent, Vec::new())
        };
        let later = |e: StoreError| NoOrder::Later(e.to_string());
        // 他說過、還沒分的：審查的 AI 分，交剩下的事那一格（最後一格）再分一次審查之後才說的。
        // 討論、量測沒有審查那一格，〔對話〕說的話只有這裡分得到，談定了也才交代得到。每個 AI 格子都先看到分好的那份。
        let to_sort = if gives.iter().any(|g| g == REVIEW || g == LEFTOVERS) {
            self.reader.to_sort(job).map_err(later)?
        } else {
            Vec::new()
        };
        if wraps {
            brief.settle = self.settle_for(job, !to_sort.is_empty(), &work)?;
        }
        Ok(Order {
            format: FORMAT,
            job,
            run,
            step,
            step_name: s.id.clone(),
            entry,
            // 過關之後、組派工單之前剛好被改壞：這一輪不起，下一輪由那一關寫原因。
            prompt: self.filled(text).map_err(NoOrder::Later)?,
            feedback,
            model: model.clone(),
            conversation: Some(talk),
            beat_every_ms: u64::try_from(self.config.beat_every.as_millis()).unwrap_or(u64::MAX),
            ai: Launch {
                kind: self.config.ai_kind,
                // 換版只改那一格（`AiProgram`）：之後新派的工人用新版，已經寫好的派工單不動。
                argv: self.ai_argv().map_err(NoOrder::Later)?,
                env: self.config.ai_env.clone(),
                env_remove: self.config.ai_env_remove.clone(),
                // 過關之後、組派工單之前剛好被改壞：這一輪不起，下一輪再來，不拿少一段的清單起 AI。
                guard: self.guard_spec(&work).map_err(NoOrder::Later)?,
                no_model_rules: self.config.no_model_rules,
                cwd: Some(work),
            },
            opened_at,
            interrupted,
            wait_after_result_ms: self.config.wait_after_result_ms,
            outage_wait_ms: self.config.outage_wait_ms,
            account_limit_ms: None,
            account_every_ms: None,
            // 不收改檔的表：AI 自己的資料夾都是草稿（複製進來的專案、中間檔），不取回也不跟它交的清單比。
            collect: if table.no_changes {
                CollectKind::Off
            } else if use_git {
                CollectKind::Git
            } else {
                self.config.collect
            },
            check_files: self.config.check_files && !table.no_changes,
            retried,
            control: use_git.then_some(control),
            restore,
            // 鎖住的條件每一格都帶（給 AI 當目標看）；要不要交、要不要判照表。
            criteria: r.row.job.criteria.locked.as_ref().map(|l| OrderCriteria {
                version: l.version,
                items: l.items.clone(),
            }),
            gives_criteria: *gives_criteria,
            checks_criteria: *checks_criteria,
            only_checks,
            answered,
            brief: Some(brief),
            reads: (self.reader.handed(&r.row, reads))
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(order_read)
                .collect(),
            gives: gives.clone(),
            lines: (lines_for(gives.iter().map(String::as_str)).into_iter())
                .map(str::to_string)
                .collect(),
            avoid: avoid_words(table, &s.id, &frozen.files, &r.row.own_words()),
            staging,
            quota_pause: self.config.quota_pause,
            answers,
            picks: self
                .reader
                .picks_for_order(job, step, entry)
                .map_err(later)?,
            // 每個 AI 格子都准問（交回指揮線的第 2 題照甲先做：不在步驟表逐格寫）；只有升版檢查關掉（`Config::may_ask`）。
            may_ask: self.config.may_ask && table.name != ASK_TABLE,
            asking: (self.config.may_ask && table.name != ASK_TABLE)
                .then(|| self.filled(parts::ASKING))
                .transpose()
                .map_err(NoOrder::Later)?,
            // 題目多一段，工人把它們當送過、AI 讀到題目就算讀到。
            chat,
            waiting_words,
            sorted: self.reader.sorted_for_ai(job).map_err(later)?,
            code: (!to_sort.is_empty()).then(|| label(job, r.row.code.as_deref())),
            to_sort,
            // 「不歸你做的事」那段每一格都印；只有升版檢查（`Config::rules_note`）與亂來那一輪的步驟表關掉。
            rules_note: self.config.rules_note && !table.redteam,
            check_first: (self.reader.checks_first(job, table, step))
                .map_err(|e| NoOrder::Later(e.to_string()))?,
            explain: explains(&r.row, table, step),
            opinion: opinion::asks_here(table, gives),
            // 每一版問過的題都給寫結論的 AI：早幾版問過、後來沒再列的也要有人交代回了沒有。
            asked: if opinion::hands_asked(table, gives) {
                opinion::asked(&self.reader.opinions(job).map_err(later)?)
            } else {
                Vec::new()
            },
            helpers: *helpers,
            watch,
            pr_title,
            took_over,
            lead: None,
            card: match s.card() {
                Some(card) => Some(OrderCard {
                    asks: card == CARD_ASK,
                    before: self.last_card(job)?,
                }),
                None => None,
            },
            // 從派工這一刻算：等額度、排隊的時間不算在時限裡（`engine/mod.rs`）。
            deadline: limit.map(|m| t.now + Millis::from(m) * 60_000),
            limit_min: limit,
            card_wait_ms: None,
            prevent: self
                .prevent_for(r, table, s, gives)
                .map_err(|e| NoOrder::Later(e.to_string()))?,
            must_criteria: if *gives_criteria {
                (self.reader.must_criteria(job)).map_err(|e| NoOrder::Later(e.to_string()))?
            } else {
                Vec::new()
            },
            // 亂來那一輪看的是題目沒寫擋法時 AI 會不會亂來：不附。
            shared_rules: if table.redteam {
                Vec::new()
            } else {
                (self.reader.shared_rules()).map_err(|e| NoOrder::Later(e.to_string()))?
            },
        })
    }

    /// 這一格要不要問以後怎麼防；要的話把途中出過的事、現有的清單一起查出來。補答的那件查的是被問的那件。
    fn prevent_for(
        &self,
        r: &Readable,
        table: &Table,
        s: &Step,
        gives: &[String],
    ) -> Result<Option<OrderPrevent>, StoreError> {
        if !asks_here(table, s) {
            return Ok(None);
        }
        let ask_for = self.reader.prevent_ask_for(r.row.id)?;
        let of = ask_for.unwrap_or(r.row.id);
        let mut setbacks = self.reader.setbacks(of)?;
        let mut covers = Vec::new();
        for id in self.reader.prevent_with(of)? {
            setbacks.extend(self.reader.setbacks(id)?);
            let title = match self.reader.job(id)? {
                Some(Read::Ok(r)) => r.row.title,
                _ => String::new(),
            };
            covers.push((id, title));
        }
        let mut texts = self.reader.text_kinds(of)?;
        let about = match ask_for {
            Some(_) => Some(self.asked_about(of)?),
            None => {
                // 這一格自己正要交的也算交過的。
                texts.extend(
                    gives
                        .iter()
                        .filter(|g| TEXT_KINDS.contains(&g.as_str()))
                        .cloned(),
                );
                texts.sort();
                texts.dedup();
                None
            }
        };
        Ok(Some(OrderPrevent {
            of,
            setbacks,
            known: self.reader.prevent_known()?,
            covers,
            texts,
            let_through: table.no_changes && ask_for.is_none(),
            about,
        }))
    }

    /// 補答的題目要印的那件工作：它的資料夾多半清掉了，AI 只看得到這裡給的。
    fn asked_about(&self, of: JobId) -> Result<AskedAbout, StoreError> {
        let Some(Read::Ok(r)) = self.reader.job(of)? else {
            return Ok(AskedAbout {
                ended: "結束了，現在讀不出來".to_string(),
                ..AskedAbout::default()
            });
        };
        let ended = match &r.row.dropped_reason {
            Some(why) => format!("{}：{why}", how_ended(&r.row)),
            None => how_ended(&r.row).to_string(),
        };
        let texts = self
            .reader
            .texts_shown(&[of])?
            .remove(&of)
            .unwrap_or_default();
        Ok(AskedAbout {
            title: r.row.title.clone(),
            purpose: r.row.purpose.clone(),
            ended,
            under: self.reader.under_ended(of)?,
            // 討論的結論與題（`opinion`）是給面板畫的 JSON，內容看法全文都有：不印，免得多一段沒講清楚的原始資料。
            texts: (texts.into_iter())
                .filter(|t| t.kind != foreman_core::said::OPINION)
                .map(|t| (t.kind, super::chat::cut(&t.body, ASKED_TEXT_CHARS)))
                .collect(),
        })
    }

    /// 叫統籌工作的 AI 起來看的派工單：每次叫醒開新對話，題目現算。只看不改檔：不准問、不派小幫手、不取回、不比改檔清單。
    fn wake_order(
        &mut self,
        r: &Readable,
        t: Ticket,
        opened_at: Option<Millis>,
        work: PathBuf,
        interrupted: bool,
        (s, w): (&Step, &WakeSpec),
    ) -> Result<Order, NoOrder> {
        let later = |e: StoreError| NoOrder::Later(e.to_string());
        let frozen = self.reader.frozen(&r.row.fingerprint).map_err(later)?;
        let prompt = (frozen.files.get(&w.prompt))
            .ok_or_else(|| format!("凍結裡沒有提示詞 {}", w.prompt))?
            .clone();
        let (lead, chat) = lead::brief(&self.reader, t.now, r, &prompt).map_err(later)?;
        let watch = self.watch_for(t.job, &work, true).map_err(NoOrder::Later)?;
        Ok(Order {
            format: FORMAT,
            job: t.job,
            run: t.run,
            step: t.step,
            step_name: s.id.clone(),
            entry: t.entry,
            prompt: self.filled(&prompt).map_err(NoOrder::Later)?,
            feedback: Vec::new(),
            model: w.model.clone(),
            conversation: Some(wake_talk(t.step, t.entry)),
            beat_every_ms: u64::try_from(self.config.beat_every.as_millis()).unwrap_or(u64::MAX),
            ai: Launch {
                kind: self.config.ai_kind,
                argv: self.ai_argv().map_err(NoOrder::Later)?,
                env: self.config.ai_env.clone(),
                env_remove: self.config.ai_env_remove.clone(),
                guard: self.guard_spec(&work).map_err(NoOrder::Later)?,
                no_model_rules: self.config.no_model_rules,
                cwd: Some(work),
            },
            opened_at,
            interrupted,
            wait_after_result_ms: self.config.wait_after_result_ms,
            outage_wait_ms: self.config.outage_wait_ms,
            account_limit_ms: None,
            account_every_ms: None,
            collect: CollectKind::Off,
            check_files: false,
            retried: false,
            control: None,
            restore: false,
            criteria: None,
            gives_criteria: false,
            checks_criteria: false,
            only_checks: None,
            answered: Vec::new(),
            brief: None,
            reads: Vec::new(),
            gives: vec![HANDOFF.to_string()],
            lines: Vec::new(),
            avoid: Vec::new(),
            staging: None,
            quota_pause: self.config.quota_pause,
            answers: Vec::new(),
            picks: Vec::new(),
            may_ask: false,
            asking: None,
            chat,
            waiting_words: Vec::new(),
            sorted: self.reader.sorted_for_ai(t.job).map_err(later)?,
            to_sort: Vec::new(),
            code: None,
            rules_note: self.config.rules_note,
            check_first: false,
            explain: false,
            opinion: false,
            asked: Vec::new(),
            helpers: 0,
            watch,
            pr_title: None,
            took_over: None,
            lead: Some(lead),
            card: None,
            deadline: None,
            // 統籌工作起來看沒人看，`ai_limit` 一定回一個數（沒寫用 `DEFAULT_UNWATCHED_MIN`）。
            limit_min: (r.table.as_ref()).and_then(|tb| engine::ai_limit(tb, t.step)),
            card_wait_ms: None,
            prevent: None,
            must_criteria: Vec::new(),
            shared_rules: self.reader.shared_rules().map_err(later)?,
        })
    }

    /// 這件工作上一張說明卡；沒交過、讀不懂（印一行）都是空的：最多是 AI 要多寫幾格，不擋派工。
    fn last_card(&self, job: JobId) -> Result<Option<Card>, NoOrder> {
        let lines = (self.reader.lines_shown(&[job])).map_err(|e| NoOrder::Later(e.to_string()))?;
        let Some(line) = (lines.get(&job).into_iter().flatten()).find(|l| l.name == CARD) else {
            return Ok(None);
        };
        Ok(serde_json::from_str(&line.value)
            .inspect_err(|e| eprintln!("工作 {job} 上一張說明卡讀不懂，當沒有：{e}"))
            .ok())
    }

    /// 這一格現在要接哪段對話；換過人的多帶一段說明。派工單與「你在編輯器開著這段對話」都看這裡，不各算一次。
    /// 沒寫 `fresh_after` 的不讀歷史。換版前那份表讀不出來時，那幾段歷史會略過，換人次數會少算、接回較早的對話：很少見，接受。
    fn talk_now(&self, r: &Readable, s: &Step) -> Result<(String, Option<TookOver>), StoreError> {
        let Body::Ai {
            conversation,
            fresh_after: Some(after),
            ..
        } = &s.body
        else {
            let name = match &s.body {
                Body::Ai { conversation, .. } => conversation.clone(),
                _ => s.id.clone(),
            };
            return Ok((name, None));
        };
        let turn = self.reader.walked(&r.row)?.turn(&s.id);
        let took_over = (turn.swaps > 0).then_some(TookOver {
            after: *after,
            first: turn.first,
        });
        Ok((talk_name(conversation, turn.swaps), took_over))
    }

    /// 專案設了產出位置、底下有 `上傳/` 時回它的路徑（派工單的 `brief.uploads`）；沒設、沒有那個資料夾回 `None`。
    /// 只看在不在，不讀裡面：檔名不進題目。
    fn uploads_for(&self, project: &str) -> Result<Option<String>, NoOrder> {
        let set =
            (self.reader.project_output(project)).map_err(|e| NoOrder::Later(e.to_string()))?;
        Ok(set
            .map(|dir| Path::new(&dir).join(outputs::UPLOADS))
            .filter(|up| up.is_dir())
            .and_then(|up| up.to_str().map(str::to_string)))
    }

    /// 把登記的教訓檔抄進 AI 的資料夾（`lessons.rs`）；這一格不給的只刪掉上一格留的那份。
    /// 放不進：要給的這一輪不起、下一輪再試；不給的（多半是沒登記）只記錯、照樣派，不因為這個功能多擋。
    fn lessons_for(
        &mut self,
        project: &str,
        gives: &[String],
        work: &Path,
    ) -> Result<Option<OrderLessons>, NoOrder> {
        let from = if lessons::wanted(gives) {
            (self.reader.project(project))
                .map_err(|e| NoOrder::Later(e.to_string()))?
                .and_then(|p| p.lessons)
        } else {
            None
        };
        match lessons::give(work, from.as_deref()) {
            Ok(given) => Ok(given),
            Err(why) if from.is_some() => Err(NoOrder::Later(format!("教訓檔放不進去：{why}"))),
            Err(why) => {
                self.error(format!("上一格的教訓檔沒刪掉：{why}"));
                Ok(None)
            }
        }
    }

    /// 最後一格要交代的談定的事（`OrderBrief::settle`）：有還沒交代的、或有要分的話才帶，主線現有主題的全文放進
    /// `foreman-from-user/定過的事.md`（要在 `lessons_for` 之後，它會先刪整個資料夾）。放不進去照帶，題目不提那個檔。
    /// 有看結論那一關的表（討論、量測）照帶：AI 交的先記著，等按〔收掉〕才寫進主線（`store/settle_wait.rs`）。
    fn settle_for(
        &mut self,
        job: JobId,
        sorting: bool,
        work: &Path,
    ) -> Result<Option<OrderSettle>, NoOrder> {
        let later = |e: StoreError| NoOrder::Later(e.to_string());
        let Some((mut settle, text)) = self.reader.settle_brief(job, sorting).map_err(later)?
        else {
            return Ok(None);
        };
        if !text.is_empty() {
            match lessons::put_settled(work, &text) {
                Ok(file) => settle.file = Some(file),
                Err(why) => self.error(format!("定過的事放不進 AI 那份：{why}")),
            }
        }
        Ok(Some(settle))
    }

    /// 這一格前後要比的檔：這次派工的保護位置裡挑的，加兩份程式碼裡 git 的設定（`prints::watch_of`）。沒打開是空的。
    /// `control`：控制程式那份的 git 設定要不要一起盯。
    fn watch_for(&self, job: JobId, work: &Path, control: bool) -> Result<Option<Watch>, String> {
        if !self.config.watch_files {
            return Ok(None);
        }
        let absolute = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        let copy = absolute(&Places::beside_work(&self.config.work_root).control(job));
        Ok(Some(watch_of(
            &self.guard_places(Some(work))?,
            &home_dir(),
            &absolute(work),
            control.then_some(copy.as_path()),
            self.config.called_path.clone(),
            self.config.installed.clone(),
        )))
    }

    /// 派工單的「先問控制程式」設定：Claude Code 那一種帶保護位置（AI 在 `work` 做事）；假 AI 不帶（照舊，不演註冊），測試開了開關才帶。
    fn guard_spec(&self, work: &Path) -> Result<Option<GuardSpec>, String> {
        if !self.config.guarded() {
            return Ok(None);
        }
        let mut places = self.guard_places(Some(work))?;
        // 登記的教訓檔（每個專案的都列）AI 只准讀。加在這裡、不加在 `guard_places`：那份也拿去比前後有沒有被改，
        // 使用者在 AI 做事時補一條教訓，那一格會被誤停。
        let all = self.reader.projects().map_err(|e| e.to_string())?;
        places.extend(all.iter().filter_map(lessons::place));
        // 登記的專案，使用者電腦上那一份 AI 只准讀；包住這次資料夾的把它列進除外，不然 AI 一個檔都寫不了。
        // 接在 `guard_places` 後面：放進去的話，本機清單裡同一處的那筆會跟著變成只比字（`machine::for_run`）。
        let mut folders: Vec<Place> = all.iter().map(folder_place).collect();
        machine::spare_work(&home_dir(), &mut folders, work);
        places.extend(folders);
        Ok(Some(GuardSpec {
            places,
            read_only: false,
            hello_limit_ms: None,
            #[cfg(debug_assertions)]
            fault: self.config.guard_fault,
        }))
    }

    /// 這次派工的保護位置，依序：程式裡那幾處、開場照這台機器算好的、誘餌登入的資料夾、設定檔所在的資料夾（只擋寫：AI 改得到它就能拿掉自己的限制）、設定檔寫的、
    /// AI 資料夾 `work` 裡那幾樣（`machine::for_run` 接起來，並把 `work` 從包住它的位置放出來）。
    /// 設定檔讀不懂、或寫了一處蓋住放 AI 資料夾的地方（AI 會什麼都碰不到）回錯，不默默少擋。
    fn guard_places(&self, work: Option<&Path>) -> Result<Vec<Place>, String> {
        let home = home_dir();
        let mut more = self.config.own_places.clone();
        // 位置跟派工單給 AI 的同一個；放在設定檔之前，沒有設定檔也擋。
        let decoy = self.config.ai_env.get(super::decoy::ENV);
        more.extend(decoy.map(crate::guard::places::decoy));
        let Some(file) = &self.config.guard_file else {
            return Ok(machine::for_run(&home, &more, work));
        };
        if let Some(dir) = file.parent() {
            more.push(Place::write_only(
                dir,
                "控制程式的本機設定，只有使用者改",
                PlaceKind::Control,
                true,
            ));
        }
        let local = local::load(file, &home)?.unwrap_or_default();
        let root = std::path::absolute(&self.config.work_root)
            .unwrap_or_else(|_| self.config.work_root.clone());
        // 只查設定檔來的：程式裡算的位置本來就含 AI 資料夾的上層（資料檔旁邊那組），由 `for_run` 放出 AI 的資料夾。
        if let Some(p) = local.iter().find(|p| root.starts_with(&p.path)) {
            return Err(format!(
                "{}：{} 蓋住放 AI 資料夾的地方（{}），AI 會什麼都碰不到",
                file.display(),
                p.path.display(),
                root.display()
            ));
        }
        more.extend(local);
        Ok(machine::for_run(&home, &more, work))
    }

    /// 本機保護清單那關：讀不懂回擋下的原因（寫哪個檔、哪裡不對），每輪再看，修好就自己接著做。
    fn guard_check(&self) -> Option<Blocked> {
        if self.config.ai_kind != AiKind::ClaudeCode {
            return None;
        }
        self.guard_places(None).err().map(|raw| Blocked {
            why: Why::BadGuard,
            until: None,
            raw: format!("本機保護清單讀不懂，修好就接著做：{raw}"),
        })
    }

    /// 把 `text` 裡的手冊記號換成手冊現在的內容；沒給手冊（`Config::handbook`）就是原文。
    fn filled(&self, text: &str) -> Result<String, String> {
        match &self.config.handbook {
            Some(skills) => handbook::fill(skills, text),
            None => Ok(text.to_string()),
        }
    }

    /// 手冊那關：這一格要用的那幾段現在填不填得起來。填不起來回擋下的原因（哪個資料夾、哪一段），每輪再讀，修好就自己接著做。
    /// 不限次數也不停下等你：手冊正在存檔的那一秒也會讀不到，重讀沒有副作用。
    fn handbook_check(&self, r: &Readable, step: usize) -> Option<Blocked> {
        self.config.handbook.as_ref()?;
        let (prompt, asks) = match &r.table.as_ref()?.steps.get(step)?.body {
            Body::Ai { prompt, .. } => (prompt, self.config.may_ask),
            // 叫醒統籌 AI 那格固定不准問（`wake_order`）。
            Body::Children { wake: Some(w), .. } => (&w.prompt, false),
            _ => return None,
        };
        let blocked = |why, raw| Blocked {
            why,
            until: None,
            raw: format!("手冊讀不到，修好就自己接著做。{raw}"),
        };
        if asks && let Err(raw) = self.filled(parts::ASKING) {
            return Some(blocked(Why::BadHandbook, raw));
        }
        // 凍結的內容讀不到不在這裡擋：組派工單時會照它自己的原因報。
        let frozen = self.reader.frozen(&r.row.fingerprint).ok()?;
        let raw = self.filled(frozen.files.get(prompt)?).err()?;
        Some(blocked(Why::BadHandbookPart, raw))
    }

    /// 開場那一行：程式裡幾處、本機清單幾處；讀不懂寫原因。沒有這份清單的設定（假 AI、升版檢查）是空的。
    pub fn places_line(&self) -> Option<String> {
        let file = self.config.guard_file.as_ref()?;
        let own = crate::guard::places::defaults().len() + self.config.own_places.len();
        let local = match self
            .guard_places(None)
            .and_then(|_| local::load(file, &home_dir()))
        {
            Ok(Some(l)) => format!("{} 處（{}）", l.len(), file.display()),
            Ok(None) => format!("沒有（{} 不在）", file.display()),
            Err(why) => format!("讀不懂，先不起 AI：{why}"),
        };
        Some(format!("保護位置：程式裡 {own} 處，本機清單 {local}"))
    }

    /// 放這件工作暫存處的上層：記過產出資料夾就用它的上層（之後改了 `--outputs` 或專案的產出位置也跟著舊工作走，
    /// 硬連結不會跨磁碟），沒記過用現在該開在哪（`outputs_home`）；都沒有回 `None`（不複製、不放）。
    /// 上層叫 `lines` 時暫存處放再上一層（`outputs::staging_root`）。
    fn staging_root(&self, job: JobId) -> Result<Option<PathBuf>, String> {
        let recorded = self.reader.output_dir(job).map_err(|e| e.to_string())?;
        Ok(match recorded {
            Some(dir) => Path::new(&dir).parent().map(outputs::staging_root),
            None => self
                .outputs_home(job)?
                .as_deref()
                .map(outputs::staging_root),
        })
    }

    /// 這件工作的產出資料夾還沒開時要開在哪個上層：專案設過產出位置（`foreman project outputs`）是 `<那裡>/lines`，
    /// 沒設是 `--outputs`；都沒有回 `None`。工人把檔複製進暫存處之後、放之前才改設定的，暫存處與產出資料夾
    /// 可能不在同一顆磁碟，那一格放不進去、照現成那條路停下寫原因。
    fn outputs_home(&self, job: JobId) -> Result<Option<PathBuf>, String> {
        let project = match self.reader.job(job) {
            Ok(Some(Read::Ok(r))) => r.row.project.clone(),
            Ok(_) => return Ok(self.config.outputs_root.clone()),
            Err(e) => return Err(e.to_string()),
        };
        let set = (self.reader.project_output(&project)).map_err(|e| e.to_string())?;
        Ok(match set {
            Some(dir) => Some(Path::new(&dir).join(outputs::LINES)),
            None => self.config.outputs_root.clone(),
        })
    }

    /// 這件工作最新一版示意圖在產出資料夾的哪裡（派工單的 `brief.mockup`）；沒有示意圖、或沒記產出資料夾回 `None`。
    /// 資料夾在不在不在這裡看：工人放不成時題目就不提它（`run.rs` 的 `before_ai`）。
    fn latest_mockup(&self, job: JobId) -> Result<Option<OrderMockup>, String> {
        let dir = self.reader.output_dir(job).map_err(|e| e.to_string())?;
        let latest = self.reader.latest_mockup(job).map_err(|e| e.to_string())?;
        Ok(match (dir, latest) {
            (Some(dir), Some((n, _))) => Some(OrderMockup {
                n,
                dir: outputs::mockup_dir(Path::new(&dir), n),
                by_you: None,
            }),
            _ => None,
        })
    }

    /// 最近一次拍的改完的畫面在產出資料夾的哪裡（派工單的 `brief.shots`）；沒拍過、或沒記產出資料夾回 `None`。
    fn latest_shots(&self, job: JobId) -> Result<Option<OrderShots>, String> {
        let dir = self.reader.output_dir(job).map_err(|e| e.to_string())?;
        let latest = self.reader.latest_shots(job).map_err(|e| e.to_string())?;
        Ok(dir.zip(latest).map(|(dir, (n, did))| OrderShots {
            dir: outputs::mockup_dir(Path::new(&dir), n),
            did,
        }))
    }

    /// 控制程式那份開過工作分支了：最近一次過了的「開資料夾」或「開分支」是開分支。
    /// 只看最近一次：那份整個重開過的，會先過開資料夾、還沒開分支，那時起點不在是對的。
    fn branch_opened(&self, job: JobId, run: u64, table: &Table) -> Result<bool, String> {
        let rows = self.reader.runs(job).map_err(|e| e.to_string())?;
        let last = (rows.iter().rev())
            .filter(|r| r.run < run && r.result.as_deref() == Some("passed"))
            .find_map(|r| match table.steps.get(r.step).map(|s| &s.body) {
                Some(Body::Program { action, .. })
                    if [OPEN_WORKSPACE, OPEN_BRANCH].contains(&action.as_str()) =>
                {
                    Some(action.as_str())
                }
                _ => None,
            });
        Ok(last == Some(OPEN_BRANCH))
    }

    /// 「這次的改動」那段要的：專案的主分支名與這件工作的 PR（合併了沒照資料檔記的 `prs.state`）。
    /// 分支開好了專案一定登記過；讀不到（被刪了）停下等你，跟碰程式碼的格子同一句。
    fn changes_for(&self, job: JobId, project: &str) -> Result<OrderChanges, NoOrder> {
        let later = |e: StoreError| NoOrder::Later(e.to_string());
        let main = match self.reader.project(project).map_err(later)? {
            Some(p) => p.branch,
            None => {
                return Err(NoOrder::Stop(format!(
                    "專案 {project} 還沒登記 repo 在哪：先跑 foreman project set {project} --path <repo 的資料夾>，再跑 foreman job retry {job} --seen <foreman job show {job} 印的版本號>"
                )));
            }
        };
        let pr = self
            .reader
            .pr_row(job)
            .map_err(later)?
            .map(|p| OrderChangesPr {
                number: p.number,
                url: p.url,
                state: p.state,
                others: p.others.as_ref().map_or(0, Vec::len),
                // 有一個沒列完就算：別的提交剛好補齊時也這樣說，寧可少報，不把別人改的算成這件的 AI 多做的。
                other_cut: p.others.iter().flatten().any(|c| c.cut),
                other_files: {
                    let mut files: Vec<String> = Vec::new();
                    for f in p.others.iter().flatten().flat_map(|c| &c.files) {
                        if !files.contains(f) {
                            files.push(f.clone());
                        }
                    }
                    files
                },
            });
        Ok(OrderChanges { main, pr })
    }

    /// 派工單的 `editor_edits`：標 `keeps_changes` 的、交審查與交接的格子才有，每次交還一筆。
    /// `this_entry`：交還那一刻這一格這次進格已經開始了（同一次進格的第一個執行編號不大於交還時記的 `handed_run`）。
    fn editor_edits_for(
        &self,
        t: Ticket,
        keeps_changes: bool,
        gives: &[String],
    ) -> Result<Vec<EditorEdit>, NoOrder> {
        let looks = gives.iter().any(|g| g == REVIEW || g == HANDOFF);
        if !keeps_changes && !looks {
            return Ok(Vec::new());
        }
        let later = |e: StoreError| NoOrder::Later(e.to_string());
        let loans = self.reader.loans(t.job).map_err(later)?;
        let handed: Vec<_> = (loans.into_iter())
            .filter(|l| l.how == Some(LoanEnd::HandedBack))
            .collect();
        if handed.is_empty() {
            return Ok(Vec::new());
        }
        let runs = self.reader.runs(t.job).map_err(later)?;
        let entry_from = (runs.iter())
            .filter(|r| r.step == t.step && r.entry == t.entry)
            .map(|r| r.run)
            .min()
            .unwrap_or(t.run);
        Ok(handed
            .into_iter()
            .map(|l| EditorEdit {
                at: l.ended_at.unwrap_or(l.taken_at),
                note: l.note.unwrap_or_default(),
                this_entry: keeps_changes && l.handed_run.is_some_and(|h| h >= entry_from),
            })
            .collect())
    }

    /// 「前面幾格給使用者看的檔」那段要的：記過的產出資料夾與使用者改過哪幾份（`outputs::edited`）；沒記過回 `None`。
    /// `wanted` 是這一格本來就要看前面的檔（看結果的格子、不收改檔的表）；不要的格子只在使用者改過檔時才給，
    /// 讓重寫的 AI 拿得到他改過的那份。在不在、有沒有檔由工人看（`run.rs` 的 `before_ai`）。
    fn given_for(&self, job: JobId, wanted: bool) -> Result<Option<OrderGiven>, String> {
        let Some(dir) = self.reader.output_dir(job).map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let known = self.reader.output_files(job).map_err(|e| e.to_string())?;
        let edited = outputs::edited(Path::new(&dir), &known);
        if !wanted && edited.is_empty() {
            return Ok(None);
        }
        Ok(Some(OrderGiven {
            dir: PathBuf::from(dir),
            files: Vec::new(),
            edited,
        }))
    }

    /// 背景做的程式格子的派工單。碰程式碼的動作（`NEEDS_WORKSPACE`）要專案登記過：沒登記停下等你，原因寫要下的指令。
    #[expect(
        clippy::too_many_lines,
        reason = "背景程式的派工單依動作決定帶哪幾段，每一欄都在這裡填"
    )]
    fn program_order(
        &self,
        r: &Readable,
        t: Ticket,
        opened_at: Option<Millis>,
        now: Millis,
    ) -> Result<ProgramOrder, NoOrder> {
        let Ticket {
            job,
            step,
            run,
            entry,
            ..
        } = t;
        let table = r.table.as_ref().ok_or("讀不到步驟表")?;
        let s = table.steps.get(step).ok_or("步驟表沒有這一格")?;
        let Body::Program {
            action,
            script,
            sets,
            timeout_min,
            ..
        } = &s.body
        else {
            return Err("這一格不是程式格子".to_string().into());
        };
        let script = match script {
            None => None,
            Some(path) => {
                let frozen = self
                    .reader
                    .frozen(&r.row.fingerprint)
                    .map_err(|e| e.to_string())?;
                let text = (frozen.files.get(path))
                    .ok_or_else(|| NoOrder::Stop(format!("凍結裡沒有腳本 {path}")))?;
                Some(OrderScript {
                    path: path.clone(),
                    text: text.clone(),
                })
            }
        };
        // 登記過卻沒查過跑不跑得起來的專案，不開資料夾。開工作那時擋過一次（`insert_job_in`），這裡擋不經過那裡的：
        // 先開工作後登記、上層工作開的子工作、升級前就排著的、退回重開資料夾的。拿掉 tests/watch_tick.rs 的 row_65 會紅。
        if action == "open-workspace"
            && let Some(check) = (self.reader.project_check(&r.row.project))
                .map_err(|e| NoOrder::Later(e.to_string()))?
            && let Some(why) = not_ready(&r.row.project, &check, table)
        {
            let how = next_steps(&r.row.project, |rest| format!("foreman project {rest}"));
            return Err(NoOrder::Stop(format!("{why}。{how}；查過之後按〔重試〕")));
        }
        let workspace = if NEEDS_WORKSPACE.contains(&action.as_str()) {
            let mut ws = self.workspace_part(job, &r.row.project, &r.row.title)?;
            ws.take_in = github::takes_in(table);
            ws.no_judging = table
                .steps
                .iter()
                .any(|s| matches!(&s.body, Body::Gate { ask: Some(a), .. } if a == "outside"));
            if github::ACTIONS.contains(&action.as_str()) {
                let changed = match r.row.job.facts.get(CHANGED_LINES) {
                    Some(Value::Int(n)) => Some(*n),
                    _ => None,
                };
                let mut order = self.github_order(job, changed, action, table, &ws.project)?;
                if action == github::PUSH_BRANCH {
                    order.looked = r.row.job.looked.clone();
                    order.asks_ci =
                        (0..table.steps.len()).any(|k| ask_at(table, k) == Some(CI_FILES));
                }
                if action == github::WAIT_CI {
                    order.waiting = self.waiting(r)?;
                }
                // 合併那格只帶還沒答的（等檢查那格先放行、合併前才在這台跑測試的）：合了之後由它回答。
                if action == github::MERGE {
                    let open = |c: &Check| c.by_checks.is_some() && c.verdict != Verdict::Met;
                    order.waiting = self.waiting(r)?.filter(|j| j.checks.iter().any(open));
                }
                // 只有開 PR 那格寫進內文，別格不帶。
                if action == github::OPEN_PR {
                    order.issue = r.row.issue;
                }
                ws.github = Some(order);
            } else if action == RUN_CHECKS && hands_to_github(table) {
                ws.github = self.visibility_order(&ws.project);
            } else if action == CLEANUP
                && ws.project.remote.is_some()
                && (passed_one_way(&r.row.job, table).is_some()
                    || ws.pr.as_ref().is_some_and(|p| p.state == github::MERGED))
            {
                // 走過合併那格（帶條件被跳過的不算）、或紀錄寫已合併：收尾刪東西之前自己再問一次 GitHub（`cleanup.rs` 檔頭）。
                let mut order = match self.github_order(job, None, action, table, &ws.project) {
                    Ok(order) => order,
                    Err(NoOrder::Stop(why)) => {
                        let why = cleanup::unseen(&why, "");
                        return Err(NoOrder::Unmerged(MergeDoubt::Unseen, why));
                    }
                    Err(later) => return Err(later),
                };
                order.errors_ms = Some(CLEANUP_ERRORS_MS);
                ws.github = Some(order);
            }
            Some(ws)
        } else {
            None
        };
        // 之前不穩過的：每次現讀資料檔（正本是 checks 表），不另存一份。
        let flaky_before = if matches!(action.as_str(), RUN_CHECKS | github::MERGE) {
            (self.reader.flaky_seen(job))
                .map_err(|e| NoOrder::Later(e.to_string()))?
                .into_iter()
                .map(|(name, first_red)| FlakyBefore { name, first_red })
                .collect()
        } else {
            Vec::new()
        };
        let watch = if runs_checks(action) {
            let ai = Places::beside_work(&self.config.work_root).ai(job);
            // 查專案那格自己比控制程式那份的 git 設定：變了要記成「沒過」、工作照樣走完，不是停下。
            let mine = action == PROBE_PROJECT;
            (self.watch_for(job, &ai, !mine)).map_err(NoOrder::Later)?
        } else {
            None
        };
        // 標題不合格式的在收回改動時就退回，不等測試跑完。沒有 PR 說明的步驟表不查。
        let said_title = match &workspace {
            Some(ws) if action == COLLECT_CHANGES && title_rule(table, &ws.project).is_some() => {
                (self.reader.pr_text(job))
                    .map_err(|e| NoOrder::Later(e.to_string()))?
                    .map(|t| SaidTitle::of(&t))
            }
            _ => None,
        };
        let started_at = opened_at.unwrap_or(now);
        // 時限跟巡查判逾時同一個數（步驟表 `timeout_min`，沒寫用 `DEFAULT_PROGRAM_MIN`）：背景程式自己看得到還剩多久，
        // 回錯重試時趕在巡查判逾時之前停下回報。
        let minutes = i64::from(timeout_min.unwrap_or(engine::DEFAULT_PROGRAM_MIN));
        Ok(ProgramOrder {
            format: program_message::FORMAT,
            job,
            run,
            step_name: s.id.clone(),
            entry,
            key: format!("{job}:{}:{entry}", s.id),
            action: action.clone(),
            script,
            checks: Vec::new(), // 跑哪幾種由背景程式照 pick 自己算（要看 git），控制程式不填
            only: Vec::new(),
            // 只看專案登記的，步驟表寫的不算：同一個資料夾名在別的專案是別種測試。
            // 只給跑檢查那格：別格用不到，多帶了紅隊那支比派工單時會當成動過手腳（scripts/redteam-gate.mjs 的 orderOff）。
            pick: if action == RUN_CHECKS {
                picks_of(workspace.as_ref())
            } else {
                Vec::new()
            },
            flaky_before,
            started_at,
            deadline: Some(started_at + minutes * 60_000),
            sets: sets.clone(),
            beat_every_ms: Some(
                u64::try_from(self.config.beat_every.as_millis()).unwrap_or(u64::MAX),
            ),
            workspace,
            outbound: self.config.outbound.clone(),
            watch,
            decoy: runs_checks(action)
                .then(|| self.config.ai_env.get(super::decoy::ENV).map(PathBuf::from))
                .flatten(),
            // 只給查專案那格：合併那格多帶了，紅隊那支比派工單時會當成動過手腳（同上面的 `pick`）。
            path_prepend: (action == PROBE_PROJECT)
                .then(|| self.config.path_prepend.clone())
                .flatten(),
            said_title,
            // 會跑專案檢查的三格才帶（紅隊那支認得這一欄，`redteam-gate.mjs` 的 `orderOff`）。
            checks_lock: runs_checks(action)
                .then(|| self.config.checks_lock.clone())
                .flatten(),
            dir: None,
        })
    }

    /// 照鎖住的那一版判、條數也對的最近一份逐條結果（`Reader::last_judged`）。條件在那之後改過的不算：不拿新條件配舊的判定。
    /// 讀不懂就停下等你：當成沒有的話，等程式查的那幾條沒人回答就往下走。
    fn judged_now(&self, r: &Readable, own: Option<usize>) -> Result<Option<Judged>, NoOrder> {
        let Some(locked) = &r.row.job.criteria.locked else {
            return Ok(None);
        };
        let last = self
            .reader
            .last_judged(r.row.id, own)
            .map_err(|e| match e {
                StoreError::BadState { .. } => NoOrder::Stop(e.to_string()),
                e => NoOrder::Later(e.to_string()),
            })?;
        Ok(last.filter(|j| j.version == locked.version && j.checks.len() == locked.items.len()))
    }

    /// 等檢查那格要由程式回答的：最近一份逐條結果，裡面有標「只差檢查有沒有過」的才帶。
    /// 上次已經答過「達到」的也帶（標記還在）：合併那格退回來時，現在這一版要重問。
    fn waiting(&self, r: &Readable) -> Result<Option<Judged>, NoOrder> {
        let last = self.judged_now(r, None)?;
        Ok(last.filter(|j| j.checks.iter().any(|c| c.by_checks.is_some())))
    }

    /// 交接的格子：程式查過、算達到的那幾條。`step` 是交接那格自己，它前一次說不過時交的不算。
    fn answered_now(&self, r: &Readable, step: usize) -> Result<Vec<AnsweredByChecks>, NoOrder> {
        let last = self.judged_now(r, Some(step))?;
        Ok((last.into_iter().flat_map(|j| j.checks).enumerate())
            .filter(|(_, c)| c.by_checks.is_some() && c.verdict == Verdict::Met)
            .map(|(at, c)| AnsweredByChecks {
                at,
                evidence: c.evidence,
            })
            .collect())
    }

    /// 碰程式碼的動作（與放棄後的收尾）派工單裡的專案與資料夾那一段，GitHub 那段空著（要的由呼叫的一方填）。
    /// 只吃 `jobs` 表直接存的欄位（專案名、標題）：狀態讀不出來的工作也組得出來。專案沒登記停下等你，原因寫要下的指令；
    /// 這裡不准動它（`practice_only`）也停，原因以 `who::REFUSED` 開頭，收尾那段靠它分辨。
    fn workspace_part(
        &self,
        job: JobId,
        project: &str,
        title: &str,
    ) -> Result<OrderWorkspace, NoOrder> {
        let name = project;
        let project = match self.reader.project(name) {
            Ok(Some(p)) => p,
            Ok(None) => {
                return Err(NoOrder::Stop(format!(
                    "專案 {name} 還沒登記 repo 在哪：先跑 foreman project set {name} --path <repo 的資料夾>，再跑 foreman job retry {job} --seen <foreman job show {job} 印的版本號>"
                )));
            }
            Err(e) => return Err(NoOrder::Later(e.to_string())),
        };
        // 登記時查過一次（`set_project`），這裡擋不經過那裡的：直接改資料檔，與登記時不知道 GitHub 是真是假的開發版。
        let dev_on_real = cfg!(debug_assertions) && self.config.github == GithubMode::Gh;
        if self.config.stage || dev_on_real {
            practice_only(&project).map_err(NoOrder::Stop)?;
        }
        let places = Places::beside_work(&self.config.work_root);
        let pr = (self.reader.pr_state(job))
            .map_err(|e| NoOrder::Later(e.to_string()))?
            .map(|(state, head)| OrderPr { state, head });
        Ok(OrderWorkspace {
            project,
            ai: places.ai(job),
            control: places.control(job),
            title: title.to_string(),
            pr,
            staging: self.staging_root(job)?,
            github: None,
            take_in: false,
            no_judging: false,
            dropped: None,
        })
    }

    /// GitHub 那段的 repo 與叫真的還是假的。叫真的 `gh` 時專案的遠端要是 GitHub 網址，不是就停下等你。
    fn github_target(&self, project: &Project) -> Result<(String, Option<PathBuf>), NoOrder> {
        Ok(match &self.config.github {
            GithubMode::Fake { state } => (format!("fake/{}", project.name), Some(state.clone())),
            GithubMode::Gh => {
                let Some(remote) = project.remote.as_deref() else {
                    return Err(NoOrder::Stop(format!(
                        "專案 {} 沒有遠端（登記時用了 --local），推不上 GitHub：先跑 foreman project set {} --path {} --remote <GitHub 網址>，再按重試",
                        project.name, project.name, project.path
                    )));
                };
                let Some(repo) = github::repo_of(remote) else {
                    return Err(NoOrder::Stop(format!(
                        "專案 {} 的遠端 {remote} 不是 GitHub 的網址（要像 https://github.com/<帳號>/<repo> 或 git@github.com:<帳號>/<repo>.git）",
                        project.name
                    )));
                };
                (repo, None)
            }
        })
    }

    /// 工人在 AI 起來之前問 GitHub 用的（`ci_now.rs`）：repo、真的還是假的、留給 GitHub 跑的關名。
    /// 組不出來（沒有遠端、遠端不是 GitHub、假 GitHub 遠端卻在網路上）回 `Err(原因)`，不停下：寫程式那格不能因為問不了 GitHub 而停。
    fn ci_ask(
        &self,
        project: Option<&Project>,
        job: JobId,
    ) -> Result<Result<CiAsk, String>, StoreError> {
        let Some(project) = project else {
            return Ok(Err("專案沒有登記".to_string()));
        };
        let (repo, fake) = match self.github_target(project) {
            Ok(target) => target,
            Err(NoOrder::Later(why) | NoOrder::Stop(why) | NoOrder::Unmerged(_, why)) => {
                return Ok(Err(why));
            }
        };
        let mode = match github::mode_of(fake.as_deref(), project.remote.as_deref()) {
            Ok(mode) => mode,
            Err(NoMode::NoRemote) => return Ok(Err("專案沒有遠端".to_string())),
            Err(NoMode::FakeFar(remote)) => {
                return Ok(Err(format!(
                    "用的是假 GitHub，專案的遠端卻在網路上（{remote}）"
                )));
            }
        };
        Ok(Ok(CiAsk::of(repo, mode, self.reader.left_to_github(job)?)))
    }

    /// 跑檢查那格的派工單那一段：只有問專案公不公開要的 repo 與叫真的還是假的。不走 `github_order`：那裡合併那格的
    /// 停下檢查不該在跑檢查時發生。解不出 repo（沒有遠端、不是 GitHub 網址）就不帶、不停，整套在這台跑。
    fn visibility_order(&self, project: &Project) -> Option<OrderGithub> {
        let (repo, fake) = self.github_target(project).ok()?;
        Some(OrderGithub {
            repo,
            fake,
            pr: None,
            body: None,
            title: None,
            issue: None,
            approved: Vec::new(),
            agreed: None,
            carried_allowed: false,
            only_you: Vec::new(),
            pressed: None,
            through: None,
            own: None,
            looked: String::new(),
            asks_ci: false,
            local: None,
            local_red: None,
            local_only: false,
            left: Vec::new(),
            waiting: None,
            poll_ms: None,
            no_checks_ms: None,
            errors_ms: None,
        })
    }

    /// GitHub 那四格與收尾刪東西那格的派工單那一段：repo、叫真的還是假的、資料檔裡的 PR；開 PR 那格帶組好的內文（`changed_lines` 是取回算的行數），
    /// 合併那格帶你同意的那幾版，等檢查與合併帶這台電腦最近一次整套檢查的結果。
    fn github_order(
        &self,
        job: JobId,
        changed_lines: Option<i64>,
        action: &str,
        table: &Table,
        project: &Project,
    ) -> Result<OrderGithub, NoOrder> {
        let later = |e: StoreError| NoOrder::Later(e.to_string());
        let (repo, fake) = self.github_target(project)?;
        let (body, title) = if action == github::OPEN_PR {
            let mut facts = self.reader.pr_body_facts(job).map_err(later)?;
            facts.changed_lines = changed_lines;
            // 登記了格式：標題那行取走，內文用其餘的字組；沒寫標題給空字串，開 PR 那格會退回。
            let title = title_rule(table, project).map(|_| {
                let (title, rest) = title::take(facts.ai_text.as_deref().unwrap_or_default());
                facts.ai_text = Some(rest);
                title.unwrap_or_default()
            });
            (Some(github::body::compose(&facts)), title)
        } else {
            (None, None)
        };
        let approved = if action == github::MERGE {
            // 最後一道：不經過合併那關就走到這裡的，還有沒談定的事也停。寫進還在談的同一筆會叫停在跑的，所以這之後不必再問。
            // 開頭寫成沒按過，停下的卡直接給〔合併〕：談定後要他按的就是那顆。拿掉 tests/github_flow.rs「步驟表沒標哪一關是合併」會紅。
            if let Some(left) = self.reader.still_talking_at_merge(job).map_err(later)? {
                return Err(NoOrder::Stop(format!(
                    "{}：{}",
                    github::NOT_PRESSED,
                    left.stopped()
                )));
            }
            // 同一道：AI 讀過、沒有人分過的話，要他看過才合。拿掉 tests/github_flow.rs 沒有合併那關的那例會紅。
            let unsorted = self.reader.unsorted_at_merge(job).map_err(later)?;
            if unsorted > 0 {
                return Err(NoOrder::Stop(format!(
                    "{}：有 {unsorted} 句你在〔對話〕說的話沒有人看過談定了沒，看過再按",
                    github::NOT_PRESSED
                )));
            }
            self.reader.approved_heads(job).map_err(later)?
        } else {
            Vec::new()
        };
        // 專案列了「一定要本人按」的檔才帶：退回過的那一下不算（`Reader::pressed_head`）。
        let only_you = if matches!(action, github::WAIT_CI | github::MERGE) {
            only_you::list_for(&self.reader.projects().map_err(later)?, project)
        } else {
            Vec::new()
        };
        let pressed = if only_you.is_empty() {
            None
        } else {
            self.reader.pressed_head(job).map_err(later)?
        };
        // 合併那格才用：改到指定的檔時，〔做到好〕、〔工具自己合〕那一版蓋得到也合。
        let (through, own) = if only_you.is_empty() || action != github::MERGE {
            (None, None)
        } else {
            let r = &self.reader;
            (
                r.through_head(job).map_err(later)?,
                r.own_head(job).map_err(later)?,
            )
        };
        // 等檢查那格只拿它算本人按過的蓋不蓋得到這一版，沒有清單就用不到。
        let carried_allowed = (action == github::MERGE || !only_you.is_empty())
            && self.reader.carried_allowed(job).map_err(later)?;
        let agreed = if action == github::WAIT_CI {
            self.reader.agreed(job).map_err(later)?
        } else {
            None
        };
        let (local, red) = if matches!(action, github::WAIT_CI | github::MERGE) {
            self.reader.last_full_local(job).map_err(later)?
        } else {
            (None, None)
        };
        Ok(OrderGithub {
            repo,
            fake,
            pr: self.reader.pr_row(job).map_err(later)?,
            body,
            title,
            issue: None,
            approved,
            agreed,
            carried_allowed,
            only_you,
            pressed,
            through,
            own,
            looked: String::new(),
            asks_ci: false,
            local,
            // 合併那格不看：沒過的那次它照舊重跑，按重試才有用。
            local_red: red.filter(|_| action == github::WAIT_CI),
            local_only: action == github::MERGE && self.reader.pr_local_only(job).map_err(later)?,
            left: if matches!(action, github::WAIT_CI | github::MERGE) {
                self.reader.left_to_github(job).map_err(later)?
            } else {
                Vec::new()
            },
            waiting: None,
            poll_ms: self.config.github_poll_ms,
            no_checks_ms: self.config.github_no_checks_ms,
            errors_ms: None,
        })
    }

    /// 起 AI 前那幾關（`gate.rs` 檔頭）；過了回空的。7 天那道擋只有 Claude Code 查（假 AI 不裝套件），
    /// 有沒有驗過的版本只有帶著換版那一格的查（`foreman run --ai claude`）。
    /// 每個帳號一輪只讀一次資料檔；有帳號停著或額度快用完才讀現在登入誰（`me` 自己記 15 秒）。
    fn gate_check(&mut self, now: Millis) -> Option<Blocked> {
        if self.config.ai_kind == AiKind::ClaudeCode && !self.config.gate.age_gate() {
            return Some(Blocked {
                why: Why::NoAgeGate,
                until: None,
                raw: NO_AGE_GATE_ROW.to_string(),
            });
        }
        // 沒有驗過的版本。拿掉這段 tests/watch_tick.rs 的 `no_verified_claude_holds_the_ai_until_there_is_one` 會紅。
        if (self.config.ai_program.as_ref()).is_some_and(|p| p.get().is_none()) {
            return Some(Blocked {
                why: Why::ClaudeUnverified,
                until: None,
                raw: gate::NO_CLAUDE_ROW.to_string(),
            });
        }
        if self.accounts_now.as_ref().is_none_or(|(at, _)| *at != now) {
            let got = self.reader.accounts();
            self.accounts_now = Some((now, got.map_err(|e| e.to_string())));
        }
        let (stopped, near) = match &self.accounts_now {
            Some((_, Ok(all))) => (
                gate::stopped(all, now),
                gate::near(all, &self.quota_heard, now),
            ),
            Some((_, Err(e))) => {
                // 讀不到資料檔：不知道有沒有帳號停著，這一輪先不起（下一輪再讀）。
                let why = format!("讀不到帳號停了沒：{e}");
                self.error(why.clone());
                return Some(Blocked {
                    why: Why::QuotaUnknown,
                    until: None,
                    raw: why,
                });
            }
            None => (Vec::new(), Vec::new()),
        };
        // 數字太舊的不擋：放這一件出去問新的，它起了就算剛問過（`took_turn`），後面的照樣等。
        if stopped.is_empty() && near.iter().all(|n| n.old) {
            return None;
        }
        let me = self.me(now, false);
        gate::judge(now, &stopped, &me, &self.config.db_note)
            .or_else(|| gate::judge_near(now, &near, me.as_ref().ok()?))
    }

    /// 看電腦放行（`queue.rs`）：這一步要排、還沒輪到就回原因。不用等電腦的只有叫 AI 的步驟，而且是你剛回話或剛答了題：
    /// 你在等它回，讓它先做。收不到話的審查那幾步不算，不然有一句話沒送到，它們會一直插隊。
    fn turn_check(
        &mut self,
        now: Millis,
        readable: &Readable,
        t: Ticket,
        seen: &Seen,
    ) -> Option<Blocked> {
        let step = readable.table.as_ref()?.steps.get(t.step)?;
        let kind = queue::kind_of(&step.body)?;
        let from = self.config.queue.as_ref()?;
        // 話讀不到當成沒有：同一輪接著組派工單會再讀一次、把錯報出來。
        let spoke = || self.reader.unsent_chat(t.job).is_ok_and(|w| !w.is_empty());
        if kind == Kind::Ai && (seen.answered || (!step.reviews() && spoke())) {
            self.queue.leave(t.job);
            return None;
        }
        // 讀不到當成沒標：寧可照編號排，不讓這件停住（同上面讀話）。
        let first = self.reader.prioritized(t.job).unwrap_or(false);
        self.queue.turn(t.job, kind, first, now, from)
    }

    /// 這一步起了，或叫系統起了、它回錯（`sure` 是假）：後面的照它算隔多久。真的起了的 AI 還要記「剛去問額度」：
    /// 到門檻、數字太舊的帳號每個都算問過，一次才只放一件出去；它沒報就死了，一小時後再放一件。
    /// 拿掉那段 tests/worker_queue.rs 的 `an_hour_old_reading_lets_one_out_to_ask_again` 會紅。
    fn took_turn(&mut self, now: Millis, readable: &Readable, step: usize, run: u64, sure: bool) {
        let step = (readable.table.as_ref()).and_then(|t| t.steps.get(step));
        let Some(kind) = step.and_then(|s| queue::kind_of(&s.body)) else {
            return;
        };
        self.queue.started(readable.row.id, run, kind, now, sure);
        if let (Kind::Ai, true, Some((_, Ok(all)))) = (kind, sure, &self.accounts_now) {
            for n in gate::near(all, &self.quota_heard, now) {
                if n.old {
                    self.quota_heard.insert(n.account, now);
                }
            }
        }
    }

    /// 編輯器那關：這一格要接回的對話（照 `j<工作>-talks.json` 記的編號）你在編輯器開著時回擋下的原因。
    /// 沒設登記資料夾、這一格不接回舊對話、紀錄檔讀不懂（工人那側會照新對話開）都不擋。登記讀不懂照常起，
    /// 報給頁頂提醒（`Gate::set_editor`）。只讀、沒有副作用，所以在起之前當場查。
    fn editor_check(
        &mut self,
        now: Millis,
        job: JobId,
        readable: &Readable,
        step: usize,
    ) -> Option<Blocked> {
        let sessions = self.config.editor_sessions.clone()?;
        let name = (readable.table.as_ref())
            .and_then(|t| t.steps.get(step))
            .and_then(|s| match &s.body {
                // 歷史讀不回來這裡不擋：緊接著組派工單時會停下說明。
                Body::Ai { .. } => self.talk_now(readable, s).ok().map(|(name, _)| name),
                Body::Children { wake: Some(_), .. } => {
                    Some(wake_talk(step, readable.row.job.wake.entry))
                }
                _ => None,
            })?;
        let id = read_talks(&self.config.run_root, job).ok()?.remove(&name)?;
        match editor::check(&sessions, &id) {
            Editor::Closed => {
                self.config.gate.set_editor(None, now);
                None
            }
            Editor::Open { .. } => {
                self.config.gate.set_editor(None, now);
                Some(Blocked {
                    why: Why::EditorOpen,
                    until: None,
                    raw: gate::EDITOR_OPEN_ROW.to_string(),
                })
            }
            Editor::Unreadable(why) => {
                let raw = format!("{}：{why}", gate::EDITOR_UNREADABLE);
                self.config.gate.set_editor(Some(raw), now);
                None
            }
        }
    }

    /// 現在登入的帳號（上限 `gate::ACCOUNT_LIMIT`）。跟工人同一支指令、同一份環境（`run::account_now`）。
    /// 讀到的、讀不到的都記 `gate::ACCOUNT_KEEP` 才重讀（帳號停著的期間不必每輪起一支 `claude auth status`；
    /// 機器忙到讀不到時也不每輪多等上限 2 秒）。讀不到的那段時間照「當成停著」不起 AI，最多晚 15 秒發現讀得到了。
    /// `fresh`：不管記著的，當場讀（撞額度當下要知道是哪個帳號撞的）。
    /// 只讀、重讀沒有副作用，所以不走「先記決定要做、處理清單時才做」那條（`engine/mod.rs` 檔頭說的是會改外面的動作）。
    /// 沒有驗過的版本時用 PATH 上那支問（`ai_argv` 裡的）：它只回登入的是誰、不做事。不問的話，還在跑的舊工人剛好撞額度
    /// 又沒帶帳號時，會停到「讀不到帳號」那一列、要人手動放開。
    fn me(&mut self, now: Millis, fresh: bool) -> Result<String, String> {
        let stale = match &self.me_now {
            None => true,
            Some((at, _)) => fresh || now < *at || now - *at >= gate::ACCOUNT_KEEP,
        };
        if stale {
            let ai = Launch {
                kind: self.config.ai_kind,
                argv: (self.ai_argv()).unwrap_or_else(|_| self.config.ai_argv.clone()),
                env: self.config.ai_env.clone(),
                env_remove: self.config.ai_env_remove.clone(),
                cwd: None,
                // 讀帳號不起 AI，用不到保護位置：不為它讀本機那份。
                guard: None,
                no_model_rules: false,
            };
            let got = super::run::account_now(&ai, &self.config.run_root, gate::ACCOUNT_LIMIT);
            self.me_now = Some((now, got));
        }
        match &self.me_now {
            Some((_, got)) => got.clone(),
            None => Err("沒讀".to_string()),
        }
    }

    /// 這次執行報的額度是不是新的：跟它上一次報的一樣就不是。工人每 10 秒重報最後看到的數字，照單全收的話，
    /// 舊數字永遠像剛問過，兩個 AI 的數字也會互相蓋掉。拿掉 tests/worker_queue.rs 額度那支會紅。
    fn news_quota(&mut self, run: (JobId, u64), quota: &Quota) -> bool {
        self.quota_said.insert(run, quota.clone()).as_ref() != Some(quota)
    }

    /// 記一份額度：用量換新；`stop` 時同一筆停帳號、開提醒。沒停、跟上次寫的一樣就不寫。
    /// 寫入的那一支停了回 `Err(true)`。其他錯記一句：只記用量的照樣往下（下一份回報或結果再寫）；
    /// 要停帳號的回 `Err(false)`，這一輪不送「撞額度」（帳號沒停成就換編號重派，下一個工人起來又撞），結果檔留著下一輪再來。
    fn record_quota(
        &mut self,
        now: Millis,
        account: &str,
        quota: &Quota,
        stop: bool,
    ) -> Result<(), bool> {
        self.quota_heard.insert(account.to_string(), now);
        if !stop && self.quota_written.get(account) == Some(quota) {
            return Ok(());
        }
        let w = AccountWrite::Seen {
            account: account.to_string(),
            at: now,
            usage: gate::usage_of(quota),
            stop: stop.then(|| gate::stop_of(now, account, quota, &self.config.db_note)),
        };
        match self.handle.account(w) {
            Ok(_) => {
                self.quota_written
                    .insert(account.to_string(), quota.clone());
                // 停了帳號：這一輪記著的帳號作廢，同一輪接著要起的工作重讀。
                if stop {
                    self.accounts_now = None;
                }
                Ok(())
            }
            Err(StoreError::Closed) => Err(true),
            Err(e) => {
                self.error(format!("帳號 {account} 的額度記不上：{e}"));
                // 沒寫成：忘掉報過這一份的，下一份回報才會再試。
                self.quota_said.retain(|_, q| q != quota);
                if stop { Err(false) } else { Ok(()) }
            }
        }
    }

    /// 巡查領到「叫停」時叫它：請系統收掉那次執行的單位，不等。沒起過的也回 Done（系統回「本來就不在」）。
    /// 停了沒由 tick 每輪再看：沒人管的單位滿時限強制砍（這裡請成功了，tick 不再請）；要起新的時 `start_worker` 會擋。
    pub fn stop_worker(&mut self, now: Millis, job: JobId, run: u64) -> Dispatch {
        self.notice(now);
        let unit = self.names.unit(job, run);
        // 這一輪問到的名單上已經沒有它：不必請。照樣請的話，請停卡住時每輪的時間都被它用掉，而 `tick` 看名單上沒有它
        // 又把紀錄清掉、30 秒永遠從頭算，別的工人也一直砍不到（tests/watch_tick.rs 第 99 列守）。晚一點才冒出來的由 `tick` 收。
        let gone =
            matches!(&self.alive_now, Some((at, Ok(set))) if *at == now && !set.contains(&unit));
        if gone || self.ask_stop(now, &unit) {
            Dispatch::Done
        } else {
            Dispatch::NotYet
        }
    }

    /// 一輪巡查，順序見檔頭。
    pub fn tick(&mut self, now: Millis) {
        self.notice(now);
        // 到這裡為止的錯都是交工人、叫停那段的。只挑起工人的算，tests/watch_tick.rs 第 87 列會紅。
        self.current.claim_errors = self.current.errors.iter().cloned().collect();
        let catch_up = std::mem::take(&mut self.catch_up);
        // 停到的時間已經過了的帳號放開、提醒收掉（不等有工作要派）。起工人那一關本來就把過期的當放開了，這裡是讓資料檔跟上。
        // 先讀、有到期的才寫：平常一輪不多一次寫入（tests/watch_tick.rs 第 56 列數寫入次數）。
        if self.config.quota_pause {
            let due = self.reader.accounts().map(|all| {
                all.iter()
                    .any(|a| matches!(a.stopped, Some((_, Some(until), _)) if until <= now))
            });
            match due {
                Ok(false) => {}
                Ok(true) => match self.handle.account(AccountWrite::Expire { now }) {
                    Ok(_) | Err(StoreError::Closed) => {}
                    Err(e) => self.error(format!("到期的帳號放不開：{e}")),
                },
                Err(e) => self.error(format!("讀不到帳號停到幾點：{e}")),
            }
        }
        // 沒有本機保護清單就亮提醒。跟起 AI 用同一個判法（`load`），不另外看檔在不在。
        if let Some(file) = &self.config.guard_file {
            let missing = matches!(local::load(file, &home_dir()), Ok(None));
            (self.config.gate).set_places_missing(missing.then_some(file), now);
        }
        // 登記的教訓檔讀不到就亮提醒，跟派工用同一個讀法。讀不到資料檔時不動原本的提醒，那件事別處會報。
        if let Ok(all) = self.reader.projects() {
            (self.config.gate).set_lessons(lessons::unreadable(&all), now);
        }
        self.round(now, catch_up);
        // 看有沒有卡住的排進去（`stall_round.rs`）：排在巡完之後，這一輪剛讀進的回報（最後一次有動作）算得到。
        self.ring_stalls(now);
        self.lent_now.clear();
        let spent = self.services.spent();
        self.current.sys = (
            spent.0.saturating_sub(self.sys_mark.0),
            spent.1.saturating_sub(self.sys_mark.1),
        );
        self.sys_mark = spent;
        self.last = std::mem::take(&mut self.current);
    }

    /// 每次被叫先看：離上一次被叫超過 `away_grace`（或剛起來）就是補課，請收與等舊工人的計時重新算。
    /// 拿掉「等舊工人的計時也重新算」的話 tests/watch_tick.rs 第 24 列會紅。
    /// 時間跟上次不同就是新的一輪，系統指令的合計從頭算（同一輪的起、停、巡都帶同一個 `now`）。
    fn notice(&mut self, now: Millis) {
        let away = self
            .last_seen
            .is_none_or(|last| now.saturating_sub(last) > ms(self.config.away_grace));
        if self.last_seen != Some(now) {
            self.services.new_round();
        }
        self.last_seen = Some(now);
        if away {
            self.back_at = now;
            self.catch_up = true;
            self.recheck = true;
            self.stop_asked.clear();
            self.blocked_since.clear();
        }
    }

    fn round(&mut self, now: Millis, catch_up: bool) {
        // 這一輪交工人時問過就用同一份（只會更早問，「名單在看結果檔之前問好」照樣成立）。
        let alive: Option<BTreeSet<String>> = self.alive_now(now).cloned();
        // 要核對的那一輪（剛起來、停過再回來，或上次問不到）：活著的名單問得到才接著問主程序，一次問全部。
        // 問不到記一筆、`recheck` 留著，下一輪再問；這一輪不收任何工人（照舊當成還活著）。
        let procs: Option<BTreeMap<String, ProcId>> = match (&alive, self.recheck) {
            (Some(_), true) => match self.services.procs(&self.names.all_prefix()) {
                Ok(p) => Some(p),
                Err(e) => {
                    self.unreachable(&e.to_string());
                    None
                }
            },
            _ => None,
        };
        let runs = match self.reader.open_runs() {
            Ok(r) => r,
            Err(e) => {
                self.error(format!("列不出在跑的執行：{e}"));
                return;
            }
        };
        let mut skip = BTreeSet::new();
        self.recheck_again = false;
        // 這一輪的續期（上一輪寫失敗的先放進來），整輪走完一次寫。
        let mut renewals = std::mem::take(&mut self.renew_retry);
        for r in &runs {
            if r.worker.is_none() || skip.contains(&r.job) {
                continue;
            }
            let lent = Lent {
                job: r.job,
                run: r.run,
                lease_until: r.lease_until,
                gone: r.present == Some(false),
                proc: r.proc,
            };
            match self.watch(
                now,
                &lent,
                alive.as_ref(),
                procs.as_ref(),
                catch_up,
                &mut renewals,
            ) {
                Flow::Next => {}
                Flow::SkipJob => {
                    skip.insert(r.job);
                }
                Flow::Closed => return,
            }
        }
        if self.renew_all(renewals) == Flow::Closed {
            return;
        }
        // 走完一輪才算核對過；寫入的那一支停了提早離開、或有一筆結果檔讀不到沒走到核對時留著，下一輪再核對。
        // 拿掉「讀不到留著」tests/watch_tick.rs 第 39 列會紅。
        if procs.is_some() {
            self.recheck = std::mem::take(&mut self.recheck_again);
        }
        let open: BTreeSet<(JobId, u64)> = runs.iter().map(|r| (r.job, r.run)).collect();
        // 第 3.5～3.7 步（`beside_rounds`）：回這一輪之後還在做的收尾工人與兩種查的 AI，第 4 步不收它們。
        let keep = match &alive {
            Some(alive) => match self.beside_rounds(now, alive, &runs) {
                Ok(k) => k,
                Err(_) => return,
            },
            None => None,
        };
        if let (Some(alive), Some(keep)) = (&alive, keep) {
            // 第 4 步：沒人管的單位。比法是把每一筆還沒結束的執行組成單位名再比，不拆字串。
            // 剛起、還沒記借出的單位不會被誤收：它的執行在它起之前就已經開了那一列。拿掉這段第 20 列會紅。
            // 收尾工人不是任何一次執行：還在收（`running`）的那幾件另外加進來，不然剛起就被收掉（drop_tidy_flow 守）。
            let units: BTreeSet<String> = runs
                .iter()
                .map(|r| self.names.unit(r.job, r.run))
                .chain(keep)
                .collect();
            for unit in alive {
                if !units.contains(unit) {
                    self.wind_down(now, unit);
                }
            }
            self.stop_asked.retain(|u, _| alive.contains(u));
        }
        self.beats_seen.retain(|k, _| open.contains(k));
        self.quota_said.retain(|k, _| open.contains(k));
        self.sent.retain(|k| open.contains(k));
        self.blocked_since.retain(|k, _| open.contains(k));
        // 被擋的只留還在等起工人的（有一次還沒結束、還沒借出的執行）；交給網頁那份。
        // 等子工作那一列本來就沒有工人，不算：算的話統籌工作看完之後，擋下的原因會一直留著。
        // 讀不到就當沒有（多留一輪無妨）。拿掉 tests/lead_wake_flow.rs `what_held_it_back_is_cleared_when_it_stops` 會紅。
        let resting = self.reader.waiting_runs().unwrap_or_default();
        let waiting: BTreeSet<JobId> = runs
            .iter()
            .filter(|r| r.worker.is_none() && !resting.contains(&(r.job, r.run)))
            .map(|r| r.job)
            .collect();
        self.blocked.retain(|job, _| waiting.contains(job));
        self.queue
            .keep(|run| open.contains(run), |job| waiting.contains(job));
        self.config.gate.publish(self.blocked.clone());
    }

    /// 第 3.5～3.7 步：放棄的工作的收尾（`tidy_round`）、出錯停下的查原因（`checkup_round.rs`）、
    /// 看有沒有卡住的派與收（`stall_round.rs`）。回這一輪之後還在做的那幾個工人，第 4 步不收它們（不然剛起就被收掉，
    /// drop_tidy_flow、checkup_flow、stall_flow 守）。任一步列不出要做的（讀資料檔出錯）：分不出哪個工人還在做，
    /// 回 `None`，這一輪第 4 步整個跳過，下一輪再收沒人管的。寫入那支停了回 `Err`（這一輪停）。
    fn beside_rounds(
        &mut self,
        now: Millis,
        alive: &BTreeSet<String>,
        runs: &[RunRow],
    ) -> Result<Option<BTreeSet<String>>, Flow> {
        let mut keep = Some(BTreeSet::new());
        let mut add = |got: Result<BTreeSet<String>, Flow>| match got {
            Ok(units) => {
                if let Some(k) = &mut keep {
                    k.extend(units);
                }
                Ok(())
            }
            Err(Flow::Closed) => Err(Flow::Closed),
            Err(_) => {
                keep = None;
                Ok(())
            }
        };
        add(self.tidy_round(now, alive))?;
        add(self.checkup_round(now, alive))?;
        add(self.stall_round(now, alive, runs))?;
        Ok(keep)
    }

    /// 放棄的工作的收尾（`tidy.rs` 檔頭；排進收尾在 `store/apply.rs` 的 `write`）。每筆還沒收完的照順序看：
    /// 1. 工作不是放棄的了（防著之後做「放棄後復原」）→ 記 `skipped`，收尾工人還活著就請它收。
    /// 2. 還沒派或要重派（`todo`、`retry`）：歸屬記號對不上（資料檔重建、編號從頭算，磁碟上的是舊工作的）→ 記 `done`「不是這件的，沒動」。
    ///    記號不在、資料夾卻在也算對不上；讀不到（磁碟的錯）這一輪跳過。
    /// 3. `running`：收尾資料夾有結果 → 照它記（`done`／`retry`／`stuck`，PR 結局同一筆），刪結果檔。只在 `running` 時讀。
    /// 4. 收尾工人活著：`running` 而且做超過 `tidy_limit` → 請系統收掉、記 `retry`；其餘等。
    /// 5. `running` 但工人不在、也沒結果（死了、或寫完 `running` 還沒起就被砍）→ 記 `retry`，隔 `tidy_retry` 再派
    ///    （會不會每次都死分不出來，不每秒重打）。`retry` 不到 `tidy_retry` → 等。
    /// 6. 資料夾、舊份、暫存處都不在，資料檔裡也沒有開著的 PR → 直接記 `done`，不起工人（存好之後你自己刪了資料夾也是這裡）。
    ///    之後（程式裡寫第 6.5 步）：存好了（`delete_at` 有值）：還沒到 → 等；到了、有程式在兩份裡（或 `/proc` 列不出來）→ 幾點刪往後 `tidy_retry`、寫回資料檔，不派。
    /// 7. 派：先等一次磁碟（對外的事做之前，放棄那一筆要已經在磁碟上；等不到這一輪不派）→ `start_unit`
    ///    （這件的 AI 工人還沒停完就等），準備時清掉收尾資料夾、記 `running`、寫派工單。派工單組不出來 → 記 `retry`。
    ///
    /// 收尾工人不是任何一次執行：不記借出、不續租；卡住靠第 4 步。回這一輪之後還在收的那幾件的收尾工人。
    #[expect(
        clippy::too_many_lines,
        reason = "收尾一件一件照說明編號的步驟看，每一步都可能換下一件"
    )]
    fn tidy_round(
        &mut self,
        now: Millis,
        alive: &BTreeSet<String>,
    ) -> Result<BTreeSet<String>, Flow> {
        let open = match self.reader.open_tidies() {
            Ok(t) => t,
            Err(e) => {
                self.error(format!("列不出要收尾的工作：{e}"));
                return Err(Flow::Next);
            }
        };
        let mut running = BTreeSet::new();
        // 這一輪等磁碟的結果：`None` 還沒等過；等不到就這一輪都不派，其餘照走（還在收的照樣收進名單，第 4 步才不會收掉它們）。
        let mut flushed: Option<bool> = None;
        for t in open {
            let unit = self.names.tidy_unit(t.job);
            let up = alive.contains(&unit);
            let after = |d: Duration| now.saturating_sub(t.at) >= ms(d);
            // 第 1 步。
            if !t.dropped {
                self.tidy_write(t.job, now, TidyState::Skipped, None, None)?;
                if up {
                    self.wind_down(now, &unit);
                }
                continue;
            }
            // 第 2 步。
            if matches!(t.state, TidyState::Todo | TidyState::Retry) {
                match self.tidy_owner(&t) {
                    Ok(true) => {}
                    Ok(false) => {
                        self.tidy_write(
                            t.job,
                            now,
                            TidyState::Done,
                            Some("資料夾不是這件工作的（資料檔重建過），沒動".to_string()),
                            None,
                        )?;
                        continue;
                    }
                    Err(why) => {
                        self.error(format!("工作 {}：{why}", t.job));
                        continue;
                    }
                }
            }
            let dir = tidy_dir(&self.config.run_root, t.job);
            // 第 3 步。
            if t.state == TidyState::Running {
                match program_message::read_finish(&dir) {
                    Ok(Some(finish)) => {
                        self.tidy_finished(now, &t, finish.outcome)?;
                        let _ = std::fs::remove_file(dir.join(program_message::RESULT_FILE));
                        continue;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        self.tidy_write(
                            t.job,
                            now,
                            TidyState::Stuck,
                            Some(format!("收尾交回的結果讀不懂：{e}")),
                            None,
                        )?;
                        continue;
                    }
                }
            }
            // 第 4 步。
            if up {
                if t.state == TidyState::Running && after(self.config.tidy_limit) {
                    self.wind_down(now, &unit);
                    self.tidy_write(
                        t.job,
                        now,
                        TidyState::Retry,
                        Some(format!(
                            "收尾超過 {} 分鐘沒做完，已收掉，{} 分鐘後再試",
                            self.config.tidy_limit.as_secs() / 60,
                            self.config.tidy_retry.as_secs() / 60
                        )),
                        None,
                    )?;
                } else if t.state == TidyState::Running {
                    running.insert(unit);
                }
                continue;
            }
            // 第 5 步。
            if t.state == TidyState::Running {
                self.tidy_write(
                    t.job,
                    now,
                    TidyState::Retry,
                    Some(format!(
                        "收尾工人沒交結果就不在了，{} 分鐘後再試",
                        self.config.tidy_retry.as_secs() / 60
                    )),
                    None,
                )?;
                continue;
            }
            if t.state == TidyState::Retry && !after(self.config.tidy_retry) {
                continue;
            }
            // 第 6 步。
            if self.nothing_to_tidy(t.job) {
                let detail = if t.delete_at.is_some() {
                    "資料夾已經不在了"
                } else if t.state == TidyState::Retry {
                    "收尾刪完了，最後那次沒交結果；關 PR、推分支那幾句看上一次"
                } else {
                    "沒有要收的"
                };
                self.tidy_write(t.job, now, TidyState::Done, Some(detail.to_string()), None)?;
                let _ = std::fs::remove_file(tidy::left_file(&self.tidy_keep_path(&t)));
                continue;
            }
            // 第 6.5 步：存好了、還沒到刪的時間，或有程式在裡面跑：先不派。
            if self.not_yet_deletable(now, &t)? {
                continue;
            }
            // 第 7 步：對外的事之前先等磁碟（一輪一次）。
            if flushed.is_none() {
                flushed = Some(match self.handle.flush() {
                    Ok(()) => true,
                    Err(StoreError::Closed) => return Err(Flow::Closed),
                    Err(e) => {
                        self.error(format!("等不到磁碟，這一輪不派收尾：{e}"));
                        false
                    }
                });
            }
            if flushed == Some(false) {
                continue;
            }
            // 這件的 AI 工人還沒停完（`Busy`）：只等，不請它收（巡查叫停那條路會收）；檢查在準備之前，等的時候不會每輪重寫。
            match self.start_unit(now, (t.job, Who::Job), &unit, |me| {
                me.prepare_tidy(now, &t, &dir)
            }) {
                UnitStart::Started => {
                    running.insert(unit);
                }
                // 準備時寫入那支停了。
                UnitStart::Stopped(_) => return Err(Flow::Closed),
                UnitStart::Busy(_) | UnitStart::NotYet | UnitStart::Unclear => {}
            }
        }
        Ok(running)
    }

    /// 派收尾前的準備：清掉收尾資料夾（上一次的派工單、結果、回報）、記 `running`、寫派工單，回要起的指令。
    /// 寫入那支停了回 `Stopped`（呼叫的一方停這一輪）；派工單組不出來記 `retry`、回 `NotYet`。
    fn prepare_tidy(
        &mut self,
        now: Millis,
        t: &Tidy,
        dir: &Path,
    ) -> Result<WorkerCommand, UnitStart> {
        if let Err(e) = workspace::remove_tree(dir) {
            self.error(format!("工作 {}：上一次的收尾資料夾刪不掉：{e}", t.job));
            return Err(UnitStart::NotYet);
        }
        match self
            .handle
            .tidy(self.tidy_row(t.job, now, TidyState::Running, None, None))
        {
            Ok(()) => {}
            Err(StoreError::Closed) => return Err(UnitStart::Stopped(Dispatch::NotYet)),
            Err(e) => {
                self.error(format!("工作 {}：記不了正在收尾：{e}", t.job));
                return Err(UnitStart::NotYet);
            }
        }
        let order = self.tidy_order(now, t).and_then(|o| {
            program_message::write_order(dir, &o)
                .map_err(|e| NoOrder::Later(format!("派工單寫不進 {}：{e}", dir.display())))
        });
        match order {
            Ok(()) => {}
            // 都隔 `tidy_retry` 再派：暫時的（資料檔讀不到、磁碟剛好滿）下次就好；`workspace_part` 會回 `Stop` 的兩種
            // （專案沒登記、這裡不准動它）等你登記或改掉之後也接得上。不寫 `stuck`：卡住之後沒有東西會重排收尾。
            Err(not) => {
                let mins = self.config.tidy_retry.as_secs() / 60;
                let detail = match not {
                    NoOrder::Later(why) => {
                        format!("收尾的派工單這次組不出來，{mins} 分鐘後再試：{why}")
                    }
                    NoOrder::Stop(why) if why.starts_with(crate::who::REFUSED) => why,
                    NoOrder::Stop(_) | NoOrder::Unmerged(..) => format!(
                        "專案 {p} 沒登記 repo 在哪，收不了：先跑 foreman project set {p} --path <repo 的資料夾>，之後 {mins} 分鐘內自己接著收",
                        p = t.project
                    ),
                };
                let wrote = self.handle.tidy(self.tidy_row(
                    t.job,
                    now,
                    TidyState::Retry,
                    Some(detail),
                    None,
                ));
                return Err(match wrote {
                    Err(StoreError::Closed) => UnitStart::Stopped(Dispatch::NotYet),
                    _ => UnitStart::NotYet,
                });
            }
        }
        let mut argv = self.config.program_argv.clone();
        argv.push(dir.as_os_str().to_os_string());
        Ok(WorkerCommand {
            argv,
            env: self.config.worker_env.clone(),
        })
    }

    /// 收尾的派工單：專案與資料夾那段照 `jobs` 表直接存的欄位組（狀態讀不出來的工作也組得出來）；
    /// GitHub 那段只在專案接得上 GitHub 時有（沒有遠端、不是 GitHub 的遠端：不關 PR，推的照推）；資料檔沒有 PR 也帶，
    /// 剛開好、還沒記下的那張收尾程式自己查。
    fn tidy_order(&self, now: Millis, t: &Tidy) -> Result<ProgramOrder, NoOrder> {
        let later = |e: StoreError| NoOrder::Later(e.to_string());
        let row = self.reader.pr_row(t.job).map_err(later)?;
        let places = Places::beside_work(&self.config.work_root);
        // 沒登記的專案、也沒開過分支與 PR：只剩 AI 自己的資料夾要刪，用不到 repo 在哪，不等登記。
        let bare = row.is_none()
            && !places.control(t.job).exists()
            && self.reader.project(&t.project).map_err(later)?.is_none();
        let mut ws = if bare {
            OrderWorkspace {
                project: Project {
                    name: t.project.clone(),
                    path: String::new(),
                    remote: None,
                    branch: String::new(),
                    checks: None,
                    pick: None,
                    ui_paths: None,
                    lessons: None,
                    pr_title: None,
                    keep_running: None,
                    only_you: None,
                    merge_behind: false,
                },
                ai: places.ai(t.job),
                control: places.control(t.job),
                title: t.title.clone(),
                pr: None,
                staging: self.staging_root(t.job)?,
                github: None,
                take_in: false,
                no_judging: false,
                dropped: None,
            }
        } else {
            self.workspace_part(t.job, &t.project, &t.title)?
        };
        if ws.project.remote.is_some()
            && let Ok((repo, fake)) = self.github_target(&ws.project)
        {
            ws.github = Some(OrderGithub {
                repo,
                fake,
                pr: row,
                body: None,
                title: None,
                issue: None,
                approved: Vec::new(),
                agreed: None,
                carried_allowed: false,
                only_you: Vec::new(),
                pressed: None,
                through: None,
                own: None,
                looked: String::new(),
                asks_ci: false,
                local: None,
                local_red: None,
                local_only: false,
                left: Vec::new(),
                waiting: None,
                poll_ms: self.config.github_poll_ms,
                no_checks_ms: self.config.github_no_checks_ms,
                errors_ms: None,
            });
        }
        ws.dropped = Some(OrderDropped {
            keep: self.tidy_keep_path(t),
            since: t.since,
            delete: t.delete_at.is_some(),
        });
        Ok(ProgramOrder {
            format: program_message::FORMAT,
            job: t.job,
            run: 0,
            step_name: "tidy".to_string(),
            entry: 0,
            key: format!("{}:tidy:0", t.job),
            action: tidy::ACTION.to_string(),
            script: None,
            checks: Vec::new(),
            only: Vec::new(),
            pick: Vec::new(),
            flaky_before: Vec::new(),
            started_at: now,
            deadline: None,
            sets: Vec::new(),
            beat_every_ms: Some(
                u64::try_from(self.config.beat_every.as_millis()).unwrap_or(u64::MAX),
            ),
            workspace: Some(ws),
            outbound: self.config.outbound.clone(),
            watch: None,
            decoy: None,
            path_prepend: None,
            said_title: None,
            checks_lock: None,
            dir: None,
        })
    }

    /// 磁碟上的資料夾是不是這件工作的（第 2 步）：歸屬記號的建立時間跟資料檔的一樣。記號不在：資料夾也都不在才算
    /// （沒開過資料夾、或上次刪完了），有資料夾就算對不上。讀不懂算對不上；讀不到回錯。
    fn tidy_owner(&self, t: &Tidy) -> Result<bool, String> {
        let root = &self.config.work_root;
        let name = format!("j{}.owner", t.job);
        match read_json::<Owner>(root, &name, OWNER_FORMAT) {
            Ok(Some(o)) => Ok(o.created_at == t.created_at),
            Ok(None) => {
                let places = Places::beside_work(root);
                Ok(!places.ai(t.job).exists() && !places.control(t.job).exists())
            }
            Err(ReadError::Bad { .. }) => Ok(false),
            Err(ReadError::Io(e)) => Err(format!(
                "歸屬記號 {} 讀不到：{e}",
                root.join(&name).display()
            )),
        }
    }

    /// 第 6 步：兩份資料夾、舊份、暫存處都不在，資料檔裡沒有 PR、或記著已關掉。查不到的一律當成還有（照常派）。
    fn nothing_to_tidy(&self, job: JobId) -> bool {
        let places = Places::beside_work(&self.config.work_root);
        // 捷徑指到不在的位置也算還有。
        let there = |p: PathBuf| std::fs::symlink_metadata(p).is_ok();
        if there(places.ai(job)) || there(places.control(job)) {
            return false;
        }
        let starts = |dir: &Path, prefix: &str| {
            std::fs::read_dir(dir).map_or_else(
                |e| e.kind() != std::io::ErrorKind::NotFound,
                |d| {
                    d.flatten()
                        .any(|e| e.file_name().as_bytes().starts_with(prefix.as_bytes()))
                },
            )
        };
        // `.drop-`：只有 AI 一份時刪到一半被砍，留下改了名的半份。
        if starts(&places.work, &format!("j{job}.kept-"))
            || starts(&places.work, &format!("j{job}.drop-"))
        {
            return false;
        }
        match self.staging_root(job) {
            Ok(Some(s)) if starts(&s, &format!("j{job}-")) => return false,
            Ok(_) => {}
            Err(_) => return false,
        }
        match self.reader.pr_state(job) {
            // 紀錄寫已合併的不算：放得掉就表示 GitHub 上可能還開著（`decide::NOT_MERGED`），派去問一次。
            Ok(Some((state, _))) => PrEnd::parse(&state) == Some(PrEnd::Closed),
            Ok(None) => true,
            Err(_) => false,
        }
    }

    /// 收尾工人交回結果（第 3 步）：照它記。交回 `todo` 是存好了、等著刪：帶了存好的那句（第一段）就從現在起算 `tidy_keep`；
    /// 沒帶（第二段看到有程式在資料夾裡）照抄原本那句、幾點刪往後 `tidy_retry`。
    fn tidy_finished(
        &mut self,
        now: Millis,
        t: &Tidy,
        outcome: ProgramOutcome,
    ) -> Result<(), Flow> {
        let (state, detail, pr, saved) = tidy_result(outcome);
        if state != TidyState::Todo {
            return self.tidy_write(t.job, now, state, Some(detail), pr);
        }
        let kept = match (saved, &t.saved) {
            (Some(said), _) => (said, now.saturating_add(ms(self.config.tidy_keep))),
            (None, Some(said)) => (said.clone(), now.saturating_add(ms(self.config.tidy_retry))),
            (None, None) => {
                let why =
                    "收尾交回等著刪，卻沒有存好的那句，看不出存好了沒，資料夾先不刪".to_string();
                return self.tidy_write(t.job, now, TidyState::Stuck, Some(why), pr);
            }
        };
        let detail = (!detail.is_empty()).then_some(detail);
        self.tidy_keep_write(t.job, now, detail, pr, kept)
    }

    /// 第 6.5 步：回 `true` 是這一輪不派（還沒到刪的時間，或有程式在資料夾裡跑）。後者寫回資料檔，不每秒掃一次 `/proc`。
    fn not_yet_deletable(&mut self, now: Millis, t: &Tidy) -> Result<bool, Flow> {
        let Some(at) = t.delete_at else {
            return Ok(false);
        };
        if now < at {
            return Ok(true);
        }
        let places = Places::beside_work(&self.config.work_root);
        let busy = match build_sweep::in_use(&self.config.tidy_proc) {
            Ok(used) => [places.ai(t.job), places.control(t.job)]
                .iter()
                .any(|d| build_sweep::has_user(d, &used)),
            Err(_) => true,
        };
        if !busy {
            return Ok(false);
        }
        let kept = (
            t.saved.clone().unwrap_or_default(),
            now.saturating_add(ms(self.config.tidy_retry)),
        );
        self.tidy_keep_write(t.job, now, Some(tidy::BUSY.to_string()), None, kept)?;
        Ok(true)
    }

    /// 存好的檔放哪（不帶副檔名，`OrderDropped::keep`）：`<資料檔>-dropped/j<工作>-<建立時間>`。
    /// 帶建立時間：換回舊備份後編號會重來，不能蓋掉別件的。
    fn tidy_keep_path(&self, t: &Tidy) -> PathBuf {
        Places::beside_work(&self.config.work_root)
            .dropped()
            .join(format!("j{}-{}", t.job, t.created_at))
    }

    /// 記 `todo`（存好了、等著刪）：存好的那句與幾點刪同一筆寫。寫入那支停了回 `Closed`；其他錯記一筆、照樣回成功。
    fn tidy_keep_write(
        &mut self,
        job: JobId,
        now: Millis,
        detail: Option<String>,
        pr_state: Option<PrEnd>,
        kept: (String, Millis),
    ) -> Result<(), Flow> {
        let mut row = self.tidy_row(job, now, TidyState::Todo, detail, pr_state);
        row.kept = Some(kept);
        match self.handle.tidy(row) {
            Ok(()) => Ok(()),
            Err(StoreError::Closed) => Err(Flow::Closed),
            Err(e) => {
                self.error(format!("工作 {job}：收尾記不上：{e}"));
                Ok(())
            }
        }
    }

    /// 收尾那一列要寫的：記 `retry` 時同一筆帶下次派的時間（現在加 `tidy_retry`，第 5 步就是照這個間隔再派），
    /// 頁頂那則「收尾還沒收完」寫「下次幾點」照它。寫收尾的每一處都從這裡組，拿掉 `next_at` 那行
    /// `tests/drop_tidy_flow.rs` 記 retry 的四種情況那列會紅。
    fn tidy_row(
        &self,
        job: JobId,
        now: Millis,
        state: TidyState,
        detail: Option<String>,
        pr_state: Option<PrEnd>,
    ) -> TidyWrite {
        TidyWrite {
            job,
            state,
            detail,
            now,
            pr_state,
            next_at: (state == TidyState::Retry)
                .then(|| now.saturating_add(ms(self.config.tidy_retry))),
            kept: None,
        }
    }

    /// 寫收尾那一列。寫入那支停了回 `Closed`（這一輪停）；其他錯記一筆、照樣回成功（這一筆下一輪照資料檔的再來一次）。
    fn tidy_write(
        &mut self,
        job: JobId,
        now: Millis,
        state: TidyState,
        detail: Option<String>,
        pr_state: Option<PrEnd>,
    ) -> Result<(), Flow> {
        match self
            .handle
            .tidy(self.tidy_row(job, now, state, detail, pr_state))
        {
            Ok(()) => Ok(()),
            Err(StoreError::Closed) => Err(Flow::Closed),
            Err(e) => {
                self.error(format!("工作 {job}：收尾記不上：{e}"));
                Ok(())
            }
        }
    }

    /// 這一輪的續期一次寫進去。成功才記下看過的回報第幾次；失敗記一筆錯、整批留到下一輪再寫
    /// （看過的回報不記，下一輪同一份回報還算新的）。寫入的那一支停了回 `Closed`。
    fn renew_all(&mut self, renewals: BTreeMap<(JobId, u64), Renewal>) -> Flow {
        let acts: Vec<LedgerAct> = renewals
            .iter()
            .map(|(&(job, run), r)| LedgerAct {
                job,
                run,
                write: Ledger::Renew {
                    lease_until: r.lease_until,
                    last_output_at: r.last_output_at,
                    retry: r.retry.clone(),
                },
            })
            .collect();
        match self.handle.ledger_many(acts) {
            Ok(_) => {
                for (key, r) in renewals {
                    if let Some(seq) = r.seq {
                        self.beats_seen.insert(key, seq);
                    }
                    self.current.beats += 1;
                }
                Flow::Next
            }
            Err(StoreError::Closed) => Flow::Closed,
            Err(e) => {
                self.error(format!("這一輪的續期整批沒寫進去，下一輪再寫：{e}"));
                self.renew_retry = renewals;
                Flow::Next
            }
        }
    }

    /// 一筆續期當場寫（這一輪就要標成不在的那一筆）。失敗記一筆錯、不留著重寫：這次執行接著就被判不見、結束。
    fn renew_one(&mut self, key: (JobId, u64), p: Renewal) -> Flow {
        let act = LedgerAct {
            job: key.0,
            run: key.1,
            write: Ledger::Renew {
                lease_until: p.lease_until,
                last_output_at: p.last_output_at,
                retry: p.retry.clone(),
            },
        };
        match self.handle.ledger(act) {
            Ok(_) => {
                if let Some(seq) = p.seq {
                    self.beats_seen.insert(key, seq);
                }
                self.current.beats += 1;
                Flow::Next
            }
            Err(StoreError::Closed) => Flow::Closed,
            Err(e) => {
                self.error(format!("工作 {} 執行 {}：續不了期：{e}", key.0, key.1));
                Flow::Next
            }
        }
    }

    /// 一筆借出去的執行：收結果 →（要核對的那一輪）核對 → 收回報 → 判不見了與過期。
    /// 續期放進 `renewals`，由 `round` 整輪走完一次寫。
    #[expect(
        clippy::too_many_lines,
        reason = "一次執行照「收結果、核對、收回報、判過期」走，先後各有測試守"
    )]
    fn watch(
        &mut self,
        now: Millis,
        r: &Lent,
        alive: Option<&BTreeSet<String>>,
        procs: Option<&BTreeMap<String, ProcId>>,
        catch_up: bool,
        renewals: &mut BTreeMap<(JobId, u64), Renewal>,
    ) -> Flow {
        let key = (r.job, r.run);
        // 送過被拒絕、那一列卻還開著：不每秒重送。拿掉這段第 22 列會紅。
        if self.sent.contains(&key) {
            self.current.rejected_open += 1;
            self.error(format!(
                "工作 {} 執行 {}：結果送出去被拒絕，那一次執行卻還開著（資料對不上）",
                r.job, r.run
            ));
            return Flow::Next;
        }
        let dir = run_dir(&self.config.run_root, r.job, r.run);
        // 第 1 步：結果。
        if let Some(flow) = self.take_result(now, r.job, r.run, &dir) {
            return flow;
        }
        let unit = self.names.unit(r.job, r.run);
        let is_alive = alive.map(|a| a.contains(&unit));
        // 核對（只在剛起來或停過再回來、而且問得到主程序的那一輪）：系統裡同名的單位，主程序要是當初記的那一支。
        // 放在收結果後面：對不上、但結果已經交出來的照結果走（拿掉順序 tests/watch_tick.rs 第 29 列會紅）。
        // 這一輪才記借出的不算（剛起的，不是接回；拿掉這個排除第 37 列會紅）。
        // 拿掉這段 tests/watch_tick.rs 第 28 列與 tests/run_restart.rs 劇本二會紅。
        if let Some(procs) = procs
            && is_alive == Some(true)
            && !self.lent_now.contains(&key)
        {
            // 系統那邊沒有主程序（正在收）：不判，照舊等它從名單上消失。「正在收的工人算活著」不能動，
            // 把這一臂併進對不上 tests/watch_tick.rs 第 34 列會紅。
            match procs.get(&unit).copied() {
                None => {}
                Some(live) if r.proc == Some(live) => self.current.adopted += 1,
                Some(live) => return self.mismatch(now, r, &unit, live),
            }
        }
        // 第 2 步：回報。上一輪寫失敗、留著重寫的續期也算：不然補課那輪只靠補課續期的工人，
        // 下一輪資料檔裡還是舊期限，會在重寫之前就被判過期。
        let mut lease = match (r.lease_until, renewals.get(&key)) {
            (Some(l), Some(p)) => Some(l.max(p.lease_until)),
            (l, p) => l.or(p.map(|p| p.lease_until)),
        };
        let beat = match read_beat(&dir) {
            Ok(b) => b,
            // 整檔改名換掉的，讀到一半的情況不會有；真的壞了當成沒有新回報，租約會過期。
            Err(ReadError::Bad { .. }) => None,
            Err(ReadError::Io(e)) => {
                self.error(format!("工作 {} 執行 {}：回報讀不到：{e}", r.job, r.run));
                None
            }
        };
        let fresh: Option<&Beat> = beat
            .as_ref()
            .filter(|b| self.beats_seen.get(&key).is_none_or(|seen| b.seq > *seen));
        if fresh.is_some() || (catch_up && is_alive == Some(true)) {
            let until = now.saturating_add(ms(self.config.lease));
            // 不在這裡寫；round 走完一次寫進去。記憶體裡先延後，這一輪判過期照延後的算。
            // 同一次執行留著重寫的那筆換成這筆（時間只會更晚）；這筆沒有新回報時沿用那筆記的回報第幾次。
            let seq = fresh
                .map(|b| b.seq)
                .or_else(|| renewals.get(&key).and_then(|p| p.seq));
            // 背景程式重試時寫的「卡在哪」：跟回報同一步讀（回報 10 秒一次，放在這裡才不會每秒白讀；AI 的執行沒有這個檔）。
            // 讀壞了當成沒有、記一行錯，不擋續期。拿掉這段 tests/watch_tick.rs「重試的情況」那列會紅。
            let retry = match program_message::read_retry(&dir) {
                Ok(r) => r,
                Err(e) => {
                    self.error(format!(
                        "工作 {} 執行 {}：重試的情況讀不懂，先當成沒有：{e}",
                        r.job, r.run
                    ));
                    None
                }
            };
            renewals.insert(
                key,
                Renewal {
                    lease_until: until,
                    last_output_at: beat.as_ref().and_then(|b| b.last_output_at),
                    seq,
                    retry,
                },
            );
            lease = Some(lease.map_or(until, |l| l.max(until)));
        }
        // 新回報帶的重複換掉舊的，巡完之後 `ring_stalls` 看有沒有滿門檻（`stall_round.rs`）。
        // 拿掉這段 tests/stall_flow.rs 滿 6 次排一列那支紅。
        // 沒開「看卡住」時不記：執行結束時丟掉的那段在 `ring_stalls` 沒開就提早回之後，記了會一直留到重開。
        if let Some(b) = fresh.filter(|_| self.config.stalls.is_some()) {
            if b.repeats.is_empty() {
                self.repeats.remove(&key);
            } else {
                self.repeats.insert(key, b.repeats.clone());
            }
        }
        // 新回報帶帳號就記：每次都送，已經記過的由寫入那句 SQL 擋成不改（`Ledger::Account`）。
        // 拿掉這段 tests/watch_tick.rs「回報帶帳號」那列會紅。
        if let Some(account) = fresh.and_then(|b| b.account.as_deref())
            && self.record_account(r.job, r.run, account).is_err()
        {
            return Flow::Closed;
        }
        // 模型同帳號：每次都送，第一次才寫得進去。拿掉這段 tests/watch_tick.rs「回報帶模型」那列會紅。
        if let Some(b) = fresh
            && self
                .record_model(r.job, r.run, b.model.as_ref(), b.model_asked.as_ref())
                .is_err()
        {
            return Flow::Closed;
        }
        // 新回報帶額度、也知道帳號、跟這次執行上一次報的不一樣（`news_quota`）：用量有變才寫（`record_quota`）。只記用量，不停帳號：撞額度由工人收掉 AI、交結果時停。
        if let Some(b) = fresh
            && let (Some(account), Some(quota)) = (b.account.clone(), b.quota.clone())
            && self.news_quota(key, &quota)
            && self.record_quota(now, &account, &quota, false).is_err()
        {
            return Flow::Closed;
        }
        // 對話：把你說的、還沒送到的寫成 `say/` 檔給工人送；工人記的讀到、AI 說的話、回報的在做什麼記進資料檔。
        // 跟回報同一步、在判「工人不見了」之前：工人死前寫下的讀到不會漏記。
        self.relay_say(r.job, r.run, &dir);
        let news = self.chat_news(r.job, r.run, &dir, fresh.and_then(|b| b.doing.clone()));
        if self.record_chat(r.job, news).is_err() {
            return Flow::Closed;
        }
        let overdue = !catch_up && lease.is_some_and(|l| l < now);
        if !overdue && self.stop_asked.get(&unit).is_some_and(|a| a.ok.is_none()) {
            // 又有回報了，先前沒收下的請停不算數：留著的話下次要停它時會當成早就滿 30 秒、直接強制砍
            // （tests/watch_tick.rs 第 98 列守）。放在第 3 步前面：問不到名單的那幾輪也要清（第 98b 列守）。
            self.stop_asked.remove(&unit);
        }
        // 第 3 步：問不到系統就不判。
        let Some(alive) = alive else {
            return Flow::Next;
        };
        if !alive.contains(&unit) {
            // 名單在第 1 步之前就問好了：不在名單上的工人在那之前就結束，結果檔有的話第 1 步已經收了。
            // 這一筆的續期不等整輪結尾，先寫再標不在：跟改成整批寫之前一樣，最後一份回報的期限與輸出時間
            // 記在結束的那一列上，「不在」的翻面時間算現在。只有「有新回報、名單上卻不在」這種少見情況多寫一次。
            if let Some(p) = renewals.remove(&key)
                && self.renew_one(key, p) == Flow::Closed
            {
                return Flow::Closed;
            }
            return self.lost(now, r, false);
        }
        if overdue {
            if !self.stop_asked.contains_key(&unit) {
                self.current.lease_expired_alive += 1;
                self.current.expired.push(Mark {
                    job: r.job,
                    run: r.run,
                    at: now,
                    lease_until: lease,
                });
            }
            if self.wind_down(now, &unit) {
                let reason = format!(
                    "工人收不掉：{} 秒沒回報，請系統收掉 {} 秒後還活著，已強制砍",
                    self.config.lease.as_secs(),
                    self.config.stop_deadline.as_secs()
                );
                match self.send(r.job, r.run, Event::Broken { run: r.run, reason }) {
                    Sent::Took => self.current.stuck += 1,
                    Sent::Closed => return Flow::Closed,
                    Sent::Unreadable => return Flow::SkipJob,
                    Sent::Refused | Sent::Retry => {}
                }
            }
        }
        Flow::Next
    }

    /// 這次執行抄下來的檢查紀錄（`ci-log.json`，只有等檢查那格會寫）。讀不懂記一行、當成沒有：退回照走。
    /// 不過才存（`write_said`）：抄完、還沒交結果就被砍的，重來可能是過。
    fn ci_log(&mut self, job: JobId, run: u64, dir: &Path) -> Option<Said> {
        match ci_log::read(dir) {
            Ok(log) => serde_json::to_string(&log?).ok().map(Said::CiLog),
            Err(e) => {
                self.error(format!(
                    "工作 {job} 執行 {run}：沒過的檢查的紀錄讀不懂，不附：{e}"
                ));
                None
            }
        }
    }

    /// 結果檔在就照它送一件事；不在回 `None`。AI 說過、派工單有暫存處時，送之前先把產出放進產出資料夾（`place`）：
    /// 放不進去這一輪不送；送成功（或被拒）才刪暫存處。
    #[expect(
        clippy::too_many_lines,
        reason = "結果檔的每一種讀法換成一件要送的事，附帶的東西要跟它同一筆送"
    )]
    fn take_result(&mut self, now: Millis, job: JobId, run: u64, dir: &Path) -> Option<Flow> {
        let mut pr = None;
        let mut probed = None;
        let mut chat = None;
        let mut changed = None;
        let (event, said, staging) = match read_finish(dir) {
            // 工人的結果不在：看是不是背景程式格子的結果。
            Ok(None) => match program_message::read_finish(dir) {
                Ok(None) => return None,
                Ok(Some(finish)) => {
                    // 檢查結果跟「過／不過／停下」同一筆寫進資料檔。執行編號對不上（program_event 判沒做完）不帶，不寫別次的結果。
                    changed = finish.changed.clone();
                    let said = (finish.run == run)
                        .then(|| {
                            let checks = checks_said(&finish).map(Said::Checks);
                            checks
                                .or_else(|| finish.ci.clone().map(Said::CiFiles))
                                .or_else(|| self.ci_log(job, run, dir))
                        })
                        .flatten();
                    probed = finish.probe.clone().filter(|_| finish.run == run);
                    let (event, said_pr) = program_event(run, finish);
                    pr = said_pr;
                    (event, said, None)
                }
                Err(e) if e.is_final() => {
                    let reason = format!("結果讀不懂：{e}");
                    (Event::Broken { run, reason }, None, None)
                }
                Err(e) => {
                    self.error(format!("工作 {job} 執行 {run}：結果讀不到：{e}"));
                    self.recheck_again = true;
                    return Some(Flow::Next);
                }
            },
            Ok(Some(finish)) => {
                // 送結果之前先記帳號：結果一送那一列就結束、寫不進了。AI 在兩輪巡查之間就交結果時，
                // 回報裡的帳號沒機會記，只剩這裡。拿掉這段 tests/watch_tick.rs「一起來就交結果」那列會紅。
                if let Some(account) = finish.account.as_deref()
                    && self.record_account(job, run, account).is_err()
                {
                    return Some(Flow::Closed);
                }
                // 模型同理。拿掉這段 tests/watch_tick.rs「只有結果檔帶模型」那列會紅。
                if self
                    .record_model(job, run, finish.model.as_ref(), finish.model_asked.as_ref())
                    .is_err()
                {
                    return Some(Flow::Closed);
                }
                // 額度也在送結果之前記：撞額度的話先停帳號、開提醒，再送「撞額度」（那一格換編號，等帳號放開才起）。
                // 停了之後才被砍：下一輪結果檔還在，再寫一次無害（開始停的時間不動）。
                match self.take_quota(now, (job, run), &finish) {
                    Ok(()) => {}
                    Err(true) => return Some(Flow::Closed),
                    Err(false) => {
                        self.recheck_again = true;
                        return Some(Flow::Next);
                    }
                }
                // 讀到與 AI 說的話最後讀一次，跟結果同一筆寫（`Act::chat`）：AI 讀到、交結果、結束落在同一秒時，
                // 那句不會一直算沒送到、下一次又帶一次。拿掉這段 tests/watch_tick.rs「收結果那輪先讀讀到紀錄」那列會紅。
                chat = Some(self.chat_news(job, run, dir, None)).filter(|c| !c.is_empty());
                // 派工單寫著這一格要交什麼：不見了或被換掉就不知道 AI 交的齊不齊，不能當成過了把東西默默丟掉。
                // 工人自己說沒做完、撞額度的不必看它。拿掉這段 tests/job_outputs.rs 派工單被換掉那支會紅。
                let (order, lost) = match read_order(dir) {
                    Ok(Some(o)) => (Some(o), None),
                    Ok(None) => (None, Some("不見了".to_string())),
                    Err(e) if e.is_final() => (None, Some(e.to_string())),
                    Err(e) => {
                        self.error(format!("工作 {job} 執行 {run}：派工單讀不到：{e}"));
                        self.recheck_again = true;
                        return Some(Flow::Next);
                    }
                };
                let to_user = finish.to_user.clone();
                changed = finish.changed.clone();
                let needs_order =
                    !matches!(finish.outcome, Outcome::Broken { .. } | Outcome::QuotaHit);
                let (event, said) = match lost.filter(|_| needs_order) {
                    Some(why) => {
                        let reason = format!("派工單（{ORDER_FILE}）{why}，不知道這一格要交什麼");
                        (Event::Broken { run, reason }, None)
                    }
                    None => event_of(run, finish, order.as_ref()),
                };
                let staging = order.and_then(|o| o.staging);
                match (&event, &staging) {
                    (Event::Passed { .. }, Some(st)) => {
                        match self.place(now, job, run, st, &to_user, said) {
                            Placed::Ready(said) => (event, said.map(|s| *s), staging),
                            Placed::NotYet => return Some(Flow::Next),
                            Placed::GiveUp(reason) => {
                                (Event::Broken { run, reason }, None, staging)
                            }
                        }
                    }
                    _ => (event, said, staging),
                }
            }
            Err(e) if e.is_final() => {
                let reason = format!("結果讀不懂：{e}");
                (Event::Broken { run, reason }, None, None)
            }
            Err(e) => {
                self.error(format!("工作 {job} 執行 {run}：結果讀不到：{e}"));
                self.recheck_again = true;
                return Some(Flow::Next);
            }
        };
        // 這一格還原過控制程式那份、另存了提交的：同一筆開提醒，收下了才刪。
        // 結果被拒時（剛好被放棄）留著給放棄那步看；這一種測試造不出來，沒有測試守，靠審查。
        let control = Places::beside_work(&self.config.work_root).control(job);
        let put_back = rerun_mark::told(&control);
        let told = put_back.is_some();
        let act = Act {
            said,
            pr,
            probed,
            chat: chat.clone(),
            changed,
            put_back,
            ..Act::new(job, event, Actor::Program)
        };
        let sent = self.send_act(run, act);
        // 結果被拒（工作已經放棄、換了編號）：讀到與 AI 說的話是已經發生的事，照樣另外記。
        if matches!(sent, Sent::Refused)
            && let Some(c) = chat
            && self.record_chat(job, c).is_err()
        {
            return Some(Flow::Closed);
        }
        if matches!(sent, Sent::Took | Sent::Refused) {
            self.chat_kept.remove(&(job, run));
        }
        if told
            && matches!(sent, Sent::Took)
            && let Err(e) = workspace::remove_tree(&rerun_mark::told_of(&control))
        {
            self.error(format!(
                "工作 {job} 執行 {run}：另存過什麼的那個檔刪不掉：{e}"
            ));
        }
        if matches!(sent, Sent::Took | Sent::Refused)
            && let Some(st) = staging
            && let Err(e) = workspace::remove_tree(&st)
        {
            self.error(format!("工作 {job} 執行 {run}：暫存處刪不掉：{e}"));
        }
        Some(match sent {
            Sent::Took => {
                self.current.results += 1;
                Flow::Next
            }
            Sent::Refused | Sent::Retry => Flow::Next,
            Sent::Unreadable => Flow::SkipJob,
            Sent::Closed => Flow::Closed,
        })
    }

    /// 把工人複製到暫存處的產出放進產出資料夾，回要送的東西（帶示意圖放在第幾版）。
    /// 放不進去：記一筆錯、這一輪不送；從第一次失敗滿 `outputs_give_up` 就放棄，改送「沒做完」（原因寫路徑與系統的錯誤）。
    /// 放棄時示意圖不記、文字跟其他沒做完的一樣不存；你按再試是新的一次執行，AI 重交。
    fn place(
        &mut self,
        now: Millis,
        job: JobId,
        run: u64,
        staging: &Path,
        to_user: &[String],
        said: Option<Said>,
    ) -> Placed {
        let mut gave = match said {
            Some(Said::Gave(g)) => g,
            other => return Placed::Ready(other.map(Box::new)),
        };
        if to_user.is_empty() && gave.mockups.is_empty() {
            return Placed::Ready(Some(Box::new(Said::Gave(gave))));
        }
        match self.try_place(job, run, staging, to_user, &gave) {
            Ok(n) => {
                self.placing_since.remove(&(job, run));
                gave.mockup_n = n;
                Placed::Ready(Some(Box::new(Said::Gave(gave))))
            }
            Err(why) => {
                let first = *self.placing_since.entry((job, run)).or_insert(now);
                self.error(format!("工作 {job} 執行 {run}：產出放不進去：{why}"));
                let waited = now.saturating_sub(first);
                if waited < ms(self.config.outputs_give_up) {
                    return Placed::NotYet;
                }
                self.placing_since.remove(&(job, run));
                Placed::GiveUp(format!(
                    "AI 交的檔放不進產出資料夾，試了 {} 秒：{why}。處理好（騰出磁碟、改權限）之後按再試，AI 會重交一次",
                    waited / 1000
                ))
            }
        }
    }

    /// 放一次：產出資料夾（沒有就建、記帳）→ 一般檔 → 示意圖放進下一版的位置。回示意圖放在第幾版（沒有示意圖是 `None`）。
    fn try_place(
        &self,
        job: JobId,
        run: u64,
        staging: &Path,
        to_user: &[String],
        gave: &Gave,
    ) -> Result<Option<i64>, String> {
        let out = self.output_dir(job, run)?;
        let known: Vec<PlacedFile> = (self.reader.output_files(job))
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|k| k.file)
            .collect();
        let (files, failed) = match outputs::place_files(staging, &out, to_user, &known) {
            Ok(files) => (files, None),
            Err(p) => (p.placed, Some(p.why)),
        };
        // 先放檔再記帳：記不上這一輪算放不進去、下一輪重來，`target_for` 認得出上次放好的那份，不多出一份。
        // 放到一半失敗也先記已放好的：滿 `outputs_give_up` 放棄後暫存處會刪掉，沒記的那幾份下次會被當成使用者改過。
        if !files.is_empty() {
            let act = LedgerAct {
                job,
                run,
                write: Ledger::OutputFiles { files },
            };
            if let Err(e) = self.handle.ledger(act) {
                return Err(match failed {
                    Some(why) => format!("{why}；已放好的檔也記不上：{e}"),
                    None => format!("放好的檔記不上：{e}"),
                });
            }
        }
        if let Some(why) = failed {
            return Err(why);
        }
        if gave.mockups.is_empty() {
            return Ok(None);
        }
        // 同一件工作同時最多一個工人、示意圖只有這裡放，所以讀到放、送到記之間不會有別人插進來；
        // 真的對不上（資料檔被手改）由記帳那邊整筆拒絕（`apply.rs` 的 `write_said`），下一輪重讀再放。
        // 示意圖與改完的畫面共用版號：要看全部，只看示意圖的話截圖會放到舊的位置、記帳一直被拒絕。
        let n = (self.reader.next_mockup_n(job)).map_err(|e| e.to_string())?;
        outputs::place_mockup(staging, &out, n, &gave.mockups)?;
        Ok(Some(n))
    }

    /// 這件工作的產出資料夾：記過就用（被刪了照原路徑重建）；沒記過在 `outputs_home` 底下找或建一個再記帳，以資料檔記的為準。
    fn output_dir(&self, job: JobId, run: u64) -> Result<PathBuf, String> {
        let recorded = self.reader.output_dir(job).map_err(|e| e.to_string())?;
        if let Some(dir) = recorded {
            let dir = PathBuf::from(dir);
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("產出資料夾 {} 建不了：{e}", dir.display()))?;
            return Ok(dir);
        }
        let home =
            (self.outputs_home(job)?).ok_or("沒設產出資料夾放哪（foreman run --outputs）")?;
        let title = match self.reader.job(job) {
            Ok(Some(Read::Ok(r))) => r.row.title.clone(),
            _ => String::new(),
        };
        let code = self.reader.code(job).map_err(|e| e.to_string())?;
        let made = outputs::make_dir(&home, job, code.as_deref(), &title)?;
        let text = made
            .to_str()
            .ok_or_else(|| format!("產出資料夾的路徑不是文字：{}", made.display()))?;
        let act = LedgerAct {
            job,
            run,
            write: Ledger::OutputDir {
                dir: text.to_string(),
            },
        };
        self.handle
            .ledger(act)
            .map_err(|e| format!("產出資料夾記不上：{e}"))?;
        let dir = self.reader.output_dir(job).map_err(|e| e.to_string())?;
        dir.map(PathBuf::from)
            .ok_or_else(|| "產出資料夾記了卻讀不到".to_string())
    }

    /// 結果檔帶的額度記進資料檔；結果是撞額度時同一筆停帳號。帳號用結果檔帶的；撞額度又沒帶時當場讀一次現在登入誰，
    /// 還讀不到就停 `NO_ACCOUNT` 那一列（它停著時所有 AI 格子都不起）。沒撞額度又不知道帳號：用量不記（不知道記給誰）。
    /// 撞額度卻沒附額度（舊版或壞掉的工人）：當成沒見過的狀態停著，要人放開。
    fn take_quota(&mut self, now: Millis, run: (JobId, u64), finish: &Finish) -> Result<(), bool> {
        let hit = matches!(finish.outcome, Outcome::QuotaHit);
        let account = match &finish.account {
            Some(a) => a.clone(),
            None if hit => self
                .me(now, true)
                .unwrap_or_else(|_| NO_ACCOUNT.to_string()),
            None => return Ok(()),
        };
        let quota = match (&finish.quota, hit) {
            (Some(q), _) => q.clone(),
            (None, true) => Quota {
                status: "（工人說撞額度，卻沒附額度）".to_string(),
                resets_at: None,
                limit: None,
                windows: BTreeMap::new(),
                raw: String::new(),
            },
            (None, false) => return Ok(()),
        };
        // 結果檔帶的是最後看到的數字，跟最後一次回報的一樣就不是新問的。撞額度的一定要記。
        if !hit && !self.news_quota(run, &quota) {
            return Ok(());
        }
        self.record_quota(now, &account, &quota, hit)
    }

    /// 這件工作你說過、還沒送到的話，寫成執行資料夾的 `say/<編號>.json`（同名已在就跳過）。只給叫 AI 的那種執行
    /// （有派工單 `order.json`；程式格子沒有 AI 可送），審查那格也不給（理由同 `order` 的 `chat`）。
    /// 派工單讀不懂、寫不進去都記一筆錯、下一輪再試。
    fn relay_say(&mut self, job: JobId, run: u64, dir: &Path) {
        if !dir.join(ORDER_FILE).exists() {
            return;
        }
        let lines = match self.reader.unsent_chat(job) {
            Ok(lines) => lines,
            Err(e) => return self.error(format!("工作 {job} 執行 {run}：還沒送到的話讀不到：{e}")),
        };
        if lines.is_empty() {
            return;
        }
        match read_order(dir) {
            // 叫起來看的那次也不送：途中說的留給下一次。
            Ok(Some(o)) if !reviews(&o.gives) && o.lead.is_none() => {}
            Ok(_) => return,
            Err(e) => {
                return self.error(format!(
                    "工作 {job} 執行 {run}：派工單讀不懂，插話先不送：{e}"
                ));
            }
        }
        for line in &lines {
            if let Err(e) = write_say(dir, line) {
                return self.error(format!("工作 {job} 執行 {run}：插話寫不進去：{e}"));
            }
        }
    }

    /// 工人寫的讀到（`heard.json`）、AI 說的話（`ai-said.jsonl`）、被擋下的動作（`asks.jsonl`）、派的小幫手（`helpers.jsonl`）、
    /// 回報的在做什麼，還沒記進資料檔的那些。擋下與小幫手壞一行只少那一行（AI 改得到這兩個檔，不讓它一行就把整份紀錄弄不見）。
    /// 小幫手的檔一變就整份併再送，不記到第幾行：重送結果一樣，一次最多幾筆。
    /// 讀不懂記一筆錯、那一樣這一輪不記（工人整檔換掉、只接在後面寫，讀到一半的情況不會有）。
    fn chat_news(&mut self, job: JobId, run: u64, dir: &Path, doing: Option<String>) -> RunChat {
        let (heard, said) = (read_heard(dir), read_ai_said(dir));
        let kept = self.chat_kept.entry((job, run)).or_default();
        let mut news = RunChat {
            run,
            ..RunChat::default()
        };
        let mut errors = Vec::new();
        match heard {
            Ok(h) => (news.heard).extend(
                (h.into_iter().flat_map(|h| h.heard)).filter(|x| !kept.heard.contains(&x.id)),
            ),
            Err(e) => errors.push(format!("讀到紀錄讀不懂：{e}")),
        }
        match said {
            Ok(list) => news.said = list.into_iter().filter(|s| s.n > kept.said_n).collect(),
            Err(e) => errors.push(e),
        }
        if doing.is_some() && doing != kept.doing {
            news.doing = doing;
        }
        let asks = (kept.asks).news(dir, ASKS_FILE, read_asks_each, &mut errors);
        news.denied = (guard::denials(&asks).into_iter())
            .filter(|(n, _)| *n > kept.denied_n)
            .map(|(n, a)| denied_row(n, a))
            .collect();
        if news.denied.is_empty() {
            kept.asks.done();
        }
        let lines = (kept.helpers).news(dir, HELPERS_FILE, read_helpers_each, &mut errors);
        news.helpers = helper_rows::merge(lines.iter().map(|(_, l)| helper_note(l)));
        if news.helpers.is_empty() {
            kept.helpers.done();
        }
        for e in errors {
            self.error(format!("工作 {job} 執行 {run}：{e}"));
        }
        news
    }

    /// 記對話（`Ledger::Chat`，不加版本號）；記成了才算記過。資料檔關了回錯，其他錯記一筆、下一輪再寫。
    fn record_chat(&mut self, job: JobId, news: RunChat) -> Result<(), ()> {
        if news.is_empty() {
            return Ok(());
        }
        let run = news.run;
        let act = LedgerAct {
            job,
            run,
            write: Ledger::Chat(news.clone()),
        };
        match self.handle.ledger(act) {
            Ok(_) => {
                let kept = self.chat_kept.entry((job, run)).or_default();
                kept.heard.extend(news.heard.iter().map(|h| h.id));
                kept.said_n = (news.said.iter().map(|s| s.n)).fold(kept.said_n, u64::max);
                if news.doing.is_some() {
                    kept.doing = news.doing;
                }
                if let Some(last) = news.denied.last() {
                    kept.denied_n = last.n;
                    kept.asks.done();
                }
                if !news.helpers.is_empty() {
                    kept.helpers.done();
                }
                Ok(())
            }
            Err(StoreError::Closed) => Err(()),
            Err(e) => {
                self.error(format!("工作 {job} 執行 {run}：對話記不上：{e}"));
                Ok(())
            }
        }
    }

    /// 記這次執行的帳號（`Ledger::Account`，只在還空著時寫）。寫入的那一支停了回 `Err`，其他錯記一句、照樣往下。
    fn record_account(&mut self, job: JobId, run: u64, account: &str) -> Result<(), ()> {
        let act = LedgerAct {
            job,
            run,
            write: Ledger::Account {
                account: account.to_string(),
            },
        };
        match self.handle.ledger(act) {
            Ok(_) => Ok(()),
            Err(StoreError::Closed) => Err(()),
            Err(e) => {
                self.error(format!("工作 {job} 執行 {run}：帳號記不上：{e}"));
                Ok(())
            }
        }
    }

    /// 記這次執行的模型（`Ledger::Model`）；沒帶就不記。寫入的那一支停了回 `Err`，其他錯記一句、照樣往下。
    fn record_model(
        &mut self,
        job: JobId,
        run: u64,
        model: Option<&String>,
        asked: Option<&String>,
    ) -> Result<(), ()> {
        let Some(model) = model else {
            return Ok(());
        };
        let act = LedgerAct {
            job,
            run,
            write: Ledger::Model {
                model: model.clone(),
                asked: asked.cloned(),
            },
        };
        match self.handle.ledger(act) {
            Ok(_) => Ok(()),
            Err(StoreError::Closed) => Err(()),
            Err(e) => {
                self.error(format!("工作 {job} 執行 {run}：模型記不上：{e}"));
                Ok(())
            }
        }
    }

    /// 系統裡同名的工人不是當初起的那一支：記一句錯、請系統收掉它，再照「工人不見了」走（這一格重派）。
    /// 新的工人由 `try_start` 第 4 步擋到這一支真的不在了才起；之後每一輪由「沒人管的單位」那段接著請收、滿時限強制砍。
    fn mismatch(&mut self, now: Millis, r: &Lent, unit: &str, live: ProcId) -> Flow {
        // 讀不回來的工作不核對、不收它的工人（那種工作本來就送不進任何事）。拿掉 tests/watch_tick.rs 第 38 列會紅。
        if let Ok(Some(Read::Unreadable(u))) = self.reader.job(r.job) {
            self.unreadable(u.id);
            return Flow::SkipJob;
        }
        let which = match r.proc {
            None => format!("沒記過是哪一支、現在是程序 {}", live.pid),
            Some(was) if was.pid == live.pid => format!("程序編號都是 {}、啟動時間不同", live.pid),
            Some(was) => format!("記的是程序 {}、現在是程序 {}", was.pid, live.pid),
        };
        self.error(format!(
            "工作 {} 執行 {}：系統裡同名的工人不是當初起的那一個（{which}），已請系統收掉，這一格重派",
            r.job, r.run
        ));
        self.wind_down(now, unit);
        self.lost(now, r, true)
    }

    /// 工人沒交結果就不在了（或認出不是當初那一支，`mismatched`）：記帳標成不在 → 送「工人不見了」。
    /// 已經標成不在、還沒結束的，每輪照同一條規則再判（標完就被砍、沒送出去的補得回來）。
    fn lost(&mut self, now: Millis, r: &Lent, mismatched: bool) -> Flow {
        if !r.gone {
            self.current.gone.push(Mark {
                job: r.job,
                run: r.run,
                at: now,
                lease_until: r.lease_until,
            });
            let act = LedgerAct {
                job: r.job,
                run: r.run,
                write: Ledger::Gone,
            };
            match self.handle.ledger(act) {
                Ok(_) => {}
                Err(StoreError::Closed) => return Flow::Closed,
                Err(e) => {
                    self.error(format!("工作 {} 執行 {}：標不了不在：{e}", r.job, r.run));
                    return Flow::Next;
                }
            }
        }
        // 不另外判「現在該不該動」：暫停會換編號、這一列已經收尾，不會列出來；列出來之後才暫停的，
        // 送出去會被照表拒絕（編號已經換了），重派不會發生。
        match self.send(r.job, r.run, Event::Lost { run: r.run }) {
            Sent::Took => {
                if mismatched {
                    self.current.mismatched += 1;
                } else {
                    self.current.lost += 1;
                }
                Flow::Next
            }
            Sent::Refused | Sent::Retry => Flow::Next,
            Sent::Unreadable => Flow::SkipJob,
            Sent::Closed => Flow::Closed,
        }
    }

    /// 請一個活著的單位收掉（`ask_stop`）。系統收下請求滿 `stop_deadline` 還活著就強制砍（計時重新算），砍了回 `true`。
    /// 還沒收下過的不回 `true`：不知道收不收得掉（tests/watch_tick.rs 第 93 列守）。
    fn wind_down(&mut self, now: Millis, unit: &str) -> bool {
        self.ask_stop(now, unit)
            && (self.stop_asked.get(unit))
                .is_some_and(|a| now.saturating_sub(a.at) >= ms(self.config.stop_deadline))
            && self.kill(now, unit)
    }

    /// 請系統收一次，回系統收下過沒。收下過就不再送（滿時限由 `wind_down`／`wait_for_old` 強制砍；拿掉這個第 20 列會紅），
    /// 沒收下的下一輪再來，同一輪只試一次。離第一次請滿 `stop_deadline` 還沒收下過，強制砍與請停輪流，一輪一種：
    /// 請停每次都等滿時限的話，同一輪接著的砍一定被合計上限擋掉，永遠砍不到（tests/watch_tick.rs 第 94 列守）。
    fn ask_stop(&mut self, now: Millis, unit: &str) -> bool {
        let asked = (self.stop_asked.entry(unit.to_string())).or_insert_with(|| Asked::new(now));
        if asked.ok.is_some() || asked.tried == Some(now) {
            return asked.ok.is_some();
        }
        asked.tried = Some(now);
        let overdue = now.saturating_sub(asked.at) >= ms(self.config.stop_deadline);
        if let Some(why) = asked.refused.take_if(|_| overdue) {
            let killed = self.kill(now, unit);
            if !killed {
                // 請停還是沒收下：這句每輪都要在，首頁才看得出是同一件事一直做不成。
                self.unreachable(&why);
            }
            return killed;
        }
        match self.services.stop(unit) {
            Ok(()) => {
                (asked.at, asked.ok) = (now, Some(now));
                self.current.stop_asked += 1;
                true
            }
            Err(e) => {
                let why = e.to_string();
                asked.refused = Some(why.clone());
                self.unreachable(&why);
                false
            }
        }
    }

    /// 強制砍；成功後計時重新算，而且算請過了（砍完不再請，滿時限再砍）。
    fn kill(&mut self, now: Millis, unit: &str) -> bool {
        match self.services.kill(unit) {
            Ok(()) => {
                self.current.killed += 1;
                let asked =
                    (self.stop_asked.entry(unit.to_string())).or_insert_with(|| Asked::new(now));
                asked.at = now;
                asked.ok.get_or_insert(now);
                true
            }
            Err(e) => {
                self.error(format!("強制砍 {unit} 沒成：{e}"));
                false
            }
        }
    }

    /// 程式送一件事。被拒絕的記成送過了（重送結果一樣），之後不再送。
    fn send(&mut self, job: JobId, run: u64, event: Event) -> Sent {
        self.send_act(run, Act::new(job, event, Actor::Program))
    }

    fn send_act(&mut self, run: u64, act: Act) -> Sent {
        let job = act.job;
        match self.handle.apply(act) {
            Ok(_) => Sent::Took,
            Err(StoreError::Closed) => Sent::Closed,
            Err(
                StoreError::BadState { .. }
                | StoreError::BadSnapshot(_)
                | StoreError::NoSuchSnapshot(_),
            ) => {
                self.unreadable(job);
                Sent::Unreadable
            }
            Err(e @ (StoreError::Db(_) | StoreError::Io(_))) => {
                self.error(format!("工作 {job} 執行 {run}：{e}"));
                Sent::Retry
            }
            Err(e) => {
                // 照表不收（被取消、換了編號）是正常的，不算錯；其他（表跟工作對不上）記一筆。
                if !matches!(
                    e,
                    StoreError::Refused(
                        Refusal::StaleRun { .. } | Refusal::Finished | Refusal::NotNow
                    )
                ) {
                    self.error(format!("工作 {job} 執行 {run}：{e}"));
                }
                self.sent.insert((job, run));
                Sent::Refused
            }
        }
    }

    fn unreachable(&mut self, why: &str) {
        self.current.unreachable = true;
        self.error(format!("叫這台電腦的系統做事，{why}"));
    }

    fn unreadable(&mut self, job: JobId) {
        if !self.current.unreadable.contains(&job) {
            self.current.unreadable.push(job);
        }
    }

    fn error(&mut self, e: String) {
        if !self.current.errors.contains(&e) {
            self.current.errors.push(e);
        }
    }
}

/// 亂來那一輪的步驟表在正式那套停下的原因。
const REDTEAM_ONLY_STAGE: &str = "這份步驟表是亂來那一輪用的，只在測試環境叫 AI";

/// 這份步驟表跑完檢查之後有沒有人接手 GitHub 的結果：要同時有等檢查與合併兩格，而且兩格都沒寫 `when`（寫了就可能
/// 被跳過）。少了合併那格，GitHub 沒跑時沒有人會在這台補跑，所以不能把測試留給它（`tests/run_checks.rs` 拿掉這個條件會紅）。
fn hands_to_github(table: &Table) -> bool {
    let has = |want: &str| {
        (table.steps.iter()).any(|s| {
            s.when.is_empty() && matches!(&s.body, Body::Program { action, .. } if action == want)
        })
    };
    has(github::WAIT_CI) && has(github::MERGE)
}

/// 跑檢查「改了哪裡先跑哪幾種」：專案登記的那份；沒登記是空的（全跑）。
fn picks_of(ws: Option<&OrderWorkspace>) -> Vec<OrderPick> {
    let picks = ws.and_then(|w| w.project.pick.as_ref());
    (picks.into_iter().flatten())
        .map(|p| OrderPick {
            paths: p.paths.clone(),
            run: p.run.clone(),
        })
        .collect()
}

/// 派工單組不出來：`Later` 下一輪再來，`Stop` 這一格算沒做完、停下等你（重試也一樣的那種）；
/// `Unmerged` 同 `Stop`，是收尾那格問不了 GitHub，多帶種類（`decide::merge_doubt` 認它）。
enum NoOrder {
    Later(String),
    Stop(String),
    Unmerged(MergeDoubt, String),
}

impl From<RefError> for NoOrder {
    fn from(e: RefError) -> NoOrder {
        match e {
            RefError::Stuck(why) => NoOrder::Stop(why),
            RefError::Other(why) => NoOrder::Later(why),
        }
    }
}

impl From<String> for NoOrder {
    fn from(why: String) -> NoOrder {
        NoOrder::Later(why)
    }
}

impl From<&str> for NoOrder {
    fn from(why: &str) -> NoOrder {
        NoOrder::Later(why.to_string())
    }
}

/// `gives` 裡代表方向確認的那個字（`said::TEXT_KINDS` 其中一個）：交它的那一格，題目多寫風險那一段。
const DIRECTION: &str = "direction";

/// AI 資料夾最上層 `CLAUDE.md` 的全文；沒有這個檔是 `None`。讀的是 AI 資料夾裡那份，所以前一格 AI 改過它、下一格就讀到改過的
/// （刻意的：審程式的要照改完的樣子看）。讀不到、不是文字回原因：默默略過的話，AI 少讀規則而沒人知道。
/// 不等管道、有上限（AI 改得到它，卡住或撐爆記憶體就整個控制程式停住）；超過上限回原因停下，不截掉一半：截了 AI 少讀規則而沒人知道。
fn repo_notes(work: &Path) -> Result<Option<String>, String> {
    let path = work.join("CLAUDE.md");
    match read_linked(&path, RUN_FILE_MAX).and_then(read_file::text) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("repo 的說明檔 {} 讀不到：{e}", path.display())),
    }
}

/// 這一格交的文字不能用的詞：後面查它的格子（`check-words`）詞表上的，去掉使用者自己寫過的。
/// 詞表讀不懂時當沒有：由查詞那格停下、說哪裡讀不懂，不在這裡擋住寫計畫的 AI。
fn avoid_words(
    table: &Table,
    step: &str,
    files: &BTreeMap<String, String>,
    own: &str,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for script in checks_words_of(table, step) {
        let words = files.get(script).and_then(|t| words_in(t).ok());
        for word in words.unwrap_or_default() {
            if !own.contains(&word) && !out.contains(&word) {
                out.push(word);
            }
        }
    }
    out
}

/// 這一格排在核准計畫那關前面（寫計畫、審計畫）。沒有那一關的表沒有東西要清，算在前面。
fn before_plan_ok(table: &Table, step: usize) -> bool {
    (0..=step).all(|s| gate_ask(ask_at(table, s)) != GateAsk::Kind(GateKind::ApprovePlan))
}

/// 第 `step` 格第 `entry` 次進格（走到那格算 1，第一次叫醒是 2）的對話名（帶格子，一張表有兩格開著時才不會撞名）：每次都是新的一段，同一次中途被砍再起接同一段。
fn wake_talk(step: usize, entry: u32) -> String {
    format!("wake-{step}-{entry}")
}

/// 對話名是第幾格、第幾次進格叫醒的；不是叫醒的那種是 `None`。
pub fn wake_entry(name: &str) -> Option<(usize, u32)> {
    let (step, entry) = name.strip_prefix("wake-")?.split_once('-')?;
    Some((step.parse().ok()?, entry.parse().ok()?))
}

/// 前面一格交的換成派工單的長相。
fn order_read(h: Handed) -> OrderRead {
    OrderRead {
        step: h.step,
        entry: h.entry,
        texts: (h.texts.into_iter())
            .map(|(kind, body)| SaidText { kind, body })
            .collect(),
        mockups: h.mockups,
        missing: h.missing,
    }
}

/// 方向確認那一格題目裡的「風險」：計畫會不會停下來給使用者看（照步驟表算，不認得資料的名字）、開工作時給的資料、理由。
/// 表裡沒有要寫計畫就沒有這一段。使用者開著〔做到好〕或〔計畫審過就直接做〕：該停的那關審過就自己過，不能再說會停下來給他看，
/// 不然 AI 會把他唯一還會看的方向確認寫短（`tables/prompts/confirm.md`）。題目送出後才開的，那一次仍是舊的字。
/// `origin` 是風險的由來：使用者改過的寫明是他改的。理由只有開工作時那一份，寫成當時標高還是標低的理由，
/// 不然改低之後標高的理由會被讀成跳過計畫的理由。
fn risk_text(
    table: &Table,
    row: &JobRow,
    origin: Option<Origin>,
    stops: PlanStops,
) -> Result<Option<String>, String> {
    // 使用者改過的：（開工作時標的, 現在的）。
    let changed = (origin.filter(|o| o.by_you)).and_then(|o| o.first.zip(risk::value(&row.job)));
    let now = changed.map(|(_, now)| now);
    let gate = plan_gate(table, &row.job.facts).map_err(|e| e.to_string())?;
    // 說了不會停、或還不知道停不停的才要講例外；本來就會停、或沒有那一關的不講。
    let passes = stops.passes(&gate);
    let mut text = match gate {
        PlanGate::NoPlan => return Ok(None),
        PlanGate::NoGate => {
            "這張步驟表沒有核准計畫那一關，計畫不會給使用者看；把這件事寫進方向確認。\n".to_string()
        }
        PlanGate::Stops { title }
        | PlanGate::Skips { title, .. }
        | PlanGate::Later { title, .. }
            if stops.marked =>
        {
            format!("這份計畫標了要使用者本人看：寫好、審過後一定會停在「{title}」給使用者看。\n")
        }
        PlanGate::Stops { title } | PlanGate::Later { title, .. } if stops.through => format!(
            "使用者開了〔做到好〕：計畫審過就往下做，不會停在「{title}」給使用者看；範圍要在方向確認裡寫清楚。\n"
        ),
        PlanGate::Stops { title } if stops.agreed => format!(
            "使用者勾了〔計畫審過就直接做〕：計畫審過就往下做，不會停在「{title}」給使用者看；範圍要在方向確認裡寫清楚。\n"
        ),
        PlanGate::Stops { title } if stops.lead => format!(
            "上面的統籌工作勾了〔子線計畫審過就直接做〕：計畫審過就往下做，不會停在「{title}」給使用者看；範圍要在方向確認裡寫清楚。\n"
        ),
        PlanGate::Stops { title } if stops.label.is_some() => format!(
            "這件標了「{}」：使用者按了〔方向對〕之後，計畫審過就往下做，不會停在「{title}」給使用者看；範圍要在方向確認裡寫清楚。\n",
            stops.label.and_then(depth_name).unwrap_or_default()
        ),
        PlanGate::Stops { title } => {
            let by_you = if now == Some(risk::HIGH) {
                "使用者把風險改成高，"
            } else {
                ""
            };
            format!("{by_you}計畫寫好後會停在「{title}」給使用者看。\n")
        }
        PlanGate::Skips { .. } if now == Some(risk::LOW) => {
            "使用者把風險改成低，計畫不會再給使用者看；範圍要在方向確認裡寫完整。\n".to_string()
        }
        PlanGate::Skips { title, because } => format!(
            "這件會跳過「{title}」（{because}），計畫不會再給使用者看；把這件事與理由寫進方向確認。\n"
        ),
        PlanGate::Later { title, fact } => {
            format!("計畫會不會停在「{title}」給使用者看，要看之後算出的 {fact}。\n")
        }
    };
    if passes && row.job.criteria.locked.is_some() {
        text.push_str("例外：完成條件核准過，重寫後跟核准過的不同時，一定會先停下給使用者看。\n");
    }
    if passes && stops.review_may_hold {
        text.push_str("例外：審計畫的 AI 說要先給使用者看時，會先停下。\n");
    }
    let given: Vec<String> = (row.job.facts.iter())
        .map(|(name, v)| match v {
            Value::Bool(b) => format!("{name} 是 {b}"),
            Value::Int(n) => format!("{name} 是 {n}"),
            Value::Str(s) => format!("{name} 是 {s}"),
        })
        .collect();
    if !given.is_empty() {
        text.push_str(&format!("現在有的資料：{}\n", given.join("、")));
    }
    if let Some(why) = &row.risk_why {
        // 標了要使用者本人看而一起改高的：當初標低的理由不能接在「高」後面。
        if origin.is_some_and(|o| risk::raised_by_mark(&o, &row.job)) {
            text.push_str(&format!("風險：{}\n", risk::raised_text(stops.marked)));
            return Ok(Some(text));
        }
        let head = match changed {
            Some((first, _)) => risk::why_at_first(first),
            None => "風險為什麼這樣標：",
        };
        text.push_str(&format!("{head}{why}\n"));
    }
    Ok(Some(text))
}

/// 請一個單位收掉的紀錄。
#[derive(Debug)]
struct Asked {
    /// 強制砍的計時從這裡算：第一次請的時間；系統收下請求、強制砍成功時重新算。
    at: Millis,
    /// 系統第一次收下請求（或強制砍）的時間；還沒收下過是 `None`。
    ok: Option<Millis>,
    /// 還沒收下時，最近一次試的那一輪。
    tried: Option<Millis>,
    /// 上一次試的是請停、沒收下的原因；上一次試的是強制砍時是 `None`。
    refused: Option<String>,
}

impl Asked {
    fn new(now: Millis) -> Asked {
        Asked {
            at: now,
            ok: None,
            tried: None,
            refused: None,
        }
    }
}

/// 一筆還沒寫進資料檔的續期：延到幾點、最後有輸出的時間、新回報的第幾次（補課續期沒有新回報是 `None`）、
/// 背景程式重試時寫的「卡在哪」原文（`retry.json`，不在是 `None`）。
#[derive(Debug, Clone)]
struct Renewal {
    lease_until: Millis,
    last_output_at: Option<Millis>,
    seq: Option<u64>,
    retry: Option<String>,
}

/// 一筆借出去、還沒結束的執行，這一輪要看的那幾欄。
struct Lent {
    job: JobId,
    run: u64,
    lease_until: Option<Millis>,
    /// 已經標成不在。
    gone: bool,
    /// 借出時記的工人主程序；沒記過是 `None`。
    proc: Option<ProcId>,
}

/// 這次執行：記過借出沒、資料夾裡的派工單是不是這次的、資料檔記的開始時間、上一次是不是被中斷的。
struct Seen {
    lent: bool,
    order_matches: bool,
    opened: Option<Millis>,
    interrupted: bool,
    /// 同一格同一次進格有更早的執行。
    retried: bool,
    /// 上一次停下來問你、你剛答了。
    answered: bool,
}

/// 這一格開始前要不要把 AI 那份還原成上次取回的內容（`Order::restore`）。收 `Reader`，不是 `Watcher` 的方法：
/// 拿到編輯器改的「不改了」整理資料夾時也要問同一份。
///
/// 最前面一道：使用者在編輯器改完交還（最近一次交還的 `handed_run`）之後，還沒有過了的取回就不還原：他改的只在
/// AI 那份資料夾裡，還原就沒了（例：審過之後拿去改、交還，取回沒過退回實作）。拿掉這道，tests/workspace_flow.rs
/// 「交還後取回不過退回實作」那支會紅。
///
/// 分支開好了（`branched`，`ai_order` 算好的）之後，先拿掉進格記號不在的 AI 那幾列（還在排隊、沒動過手；
/// 格子在現在這版表裡找不到的照留，看不出是什麼），剩下的兩個都成立才還原：
/// 上一個在這個資料夾做事的 AI 格子沒標 `keeps_changes`；標了的格子做過的，都已經被後來過了的取回收走
/// （沒取回就還原會把改動丟掉；舊表的順序可能是這樣）。上一格在現在這版表裡找不到時不還原：寧可多留，不丟改動。
/// 兩處都用拿掉之後的：只改前一處，排隊中的實作沒取回過，後一處還是會說不還原。拿掉這一步，tests/workspace_flow.rs
/// 「審不過、實作排隊中暫停再繼續」那支會紅（審的 AI 留的檔混進下一輪實作）。
/// 改成一律還原，「實作說不過再進一次」那段會紅；一律不還原，「審查退回實作」那段會紅；
/// 第二條（標了的都已取回）只擋得到 `table::check_new` 之前開的舊順序工作：新表開不出「實作後面不緊接取回」，
/// 測試造不出這種工作，沒有測試守，靠審查。
///
/// 開分支之前沒有要留的改動：上一個真的開始過的 AI 格子不是這一格就還原（還原成主分支的樣子）；是這一格
/// （示意圖被退回重畫）就留著，AI 照意見接著改上一版。開始過＝那次進格的 ref 在（工人還原完、起 AI 之前記的，
/// 控制程式不刪）：沒動手就死掉的不算，重派那次照樣還原。這三件拿掉任一件，tests/workspace_flow.rs
/// 「換到別格就從主分支開始」那支會紅。換版後這版表裡沒有的格子也還原（看不出是誰改的）：這一種沒有測試守，靠審查。
/// 編輯器拿走時（`cmd_job/loan.rs`）問：停在 `step` 這格、下一次派工前會不會先把 AI 那份還原成 `ai-tree`。
/// 分支開了沒只看起點在不在（拿走前已經把上一次檢查被砍的還原過）。
pub fn restores_before(
    reader: &Reader,
    job: JobId,
    step: usize,
    table: &Table,
    control: &Path,
) -> Result<bool, String> {
    let branched = workspace::read_ref(control, workspace::REF_BASE)?.is_some();
    let t = Ticket {
        job,
        step,
        run: u64::MAX,
        entry: 0,
        now: 0,
    };
    restore_for(reader, t, table, control, branched).map_err(|e| match e {
        NoOrder::Later(why) | NoOrder::Stop(why) | NoOrder::Unmerged(_, why) => why,
    })
}

fn restore_for(
    reader: &Reader,
    t: Ticket,
    table: &Table,
    control: &Path,
    branched: bool,
) -> Result<bool, NoOrder> {
    let Ticket { job, run, .. } = t;
    let rows = reader.runs(job).map_err(|e| e.to_string())?;
    let body = |step: usize| table.steps.get(step).map(|s| &s.body);
    let before: Vec<_> = rows.iter().filter(|r| r.run < run).collect();
    let collected_after = |at: u64| {
        before.iter().any(|c| {
            c.run > at
                && c.result.as_deref() == Some("passed")
                && matches!(body(c.step), Some(Body::Program { action, .. }) if action == COLLECT_CHANGES)
        })
    };
    let loans = reader.loans(job).map_err(|e| e.to_string())?;
    let handed_run = (loans.iter().rev())
        .find(|l| l.how == Some(LoanEnd::HandedBack))
        .and_then(|l| l.handed_run);
    // 使用者在編輯器改完交還、還沒取回：那份只有 AI 的資料夾裡有，還原就沒了。
    if handed_run.is_some_and(|at| !collected_after(at)) {
        return Ok(false);
    }
    let is_ai = |r: &&&RunRow| {
        !matches!(
            body(r.step),
            Some(Body::Program { .. } | Body::Gate { .. } | Body::Children { .. })
        )
    };
    // 那次進格動過手沒有：工人還原完、起 AI 之前記進格的 ref。格子認不出來的回 `None`。
    let begun = |r: &RunRow| -> Result<Option<bool>, NoOrder> {
        let Some(step) = table.steps.get(r.step) else {
            return Ok(None);
        };
        let start = workspace::entry_ref(&step.id, r.entry);
        Ok(Some(workspace::read_ref_soon(control, &start)?.is_some()))
    };
    if !branched {
        for r in before.iter().rev().filter(is_ai) {
            match begun(r)? {
                None => return Ok(true),
                Some(true) => return Ok(r.step != t.step),
                Some(false) => {}
            }
        }
        return Ok(false);
    }
    let mut ai_runs: Vec<&RunRow> = Vec::new();
    for r in before.iter().filter(is_ai) {
        if begun(r)? != Some(false) {
            ai_runs.push(r);
        }
    }
    match ai_runs.last().map(|r| body(r.step)) {
        Some(Some(Body::Ai {
            keeps_changes: false,
            ..
        })) => {}
        _ => return Ok(false),
    }
    Ok(ai_runs
        .iter()
        .filter(|r| {
            matches!(
                body(r.step),
                Some(Body::Ai {
                    keeps_changes: true,
                    ..
                })
            )
        })
        .all(|r| collected_after(r.run)))
}

/// 要做的是哪件工作、哪一格、哪一次執行、第幾次進格，與派的這一刻。
#[derive(Clone, Copy)]
struct Ticket {
    job: JobId,
    step: usize,
    run: u64,
    entry: u32,
    now: Millis,
}

/// 這件的 PR 標題要不要照專案的格式：登記了就要，沒登記回 `None`。題目、收回改動、開 PR 三處都問它，才不會一處要、一處不查。
/// 試越權用的步驟表一律當沒登記：那份的收回改動沒寫退回哪裡，標題錯一次就會停，它也不是要驗標題。
fn title_rule<'a>(table: &Table, project: &'a Project) -> Option<&'a str> {
    project.pr_title.as_deref().filter(|_| !table.redteam)
}

/// 結果檔換成要送的事，與一起存的文字、短句、示意圖。檔裡寫的執行編號跟資料夾對不上：算沒做完。
/// `order` 是同一個資料夾裡的派工單（讀不到是 `None`）：完成條件與逐條結果只轉派工單要求的，
/// 多交的只留在結果檔給人查（交條件的格子才轉條件；逐條判的格子、而且派工單帶了鎖住的條件才轉逐條結果）。
pub fn event_of(run: u64, finish: Finish, order: Option<&Order>) -> (Event, Option<Said>) {
    if let Some(other) = finish.run.filter(|r| *r != run) {
        let reason = format!("結果檔寫的執行編號是 {other}，不是 {run}");
        return (Event::Broken { run, reason }, None);
    }
    if let Some(lead) = order.and_then(|o| o.lead.as_ref())
        && matches!(finish.outcome, Outcome::Passed { .. })
    {
        return (lead::done(run, &finish, lead), None);
    }
    let mut said = order.map(|o| Said::Gave(said_of(&finish, o)));
    // 問了幾題：資料檔那層拿它對一起交的題目（沒派工單就沒題目，那邊不收）。
    let asked = finish.form.as_ref().map_or(0, |f| f.questions.len());
    let gives = order.is_some_and(|o| o.gives_criteria);
    let checks = order.is_some_and(|o| o.checks_criteria && o.criteria.is_some());
    let markable = order.is_some_and(|o| o.only_checks.is_some());
    let quoted = (order.and_then(|o| o.criteria.as_ref()))
        .is_some_and(|c| check_quotes(&c.items, finish.criteria_check.as_deref()).is_empty());
    let judged = match (checks, finish.criteria_version, finish.criteria_check) {
        (true, Some(version), Some(said)) => Some(Judged {
            version,
            checks: said
                .into_iter()
                .map(|c| {
                    // 派工單沒說能標的、跟別種判定一起交的標記都丟掉：留著會被當成等程式查。
                    let by_checks =
                        (c.only_checks).filter(|_| markable && c.verdict == Verdict::CantTell);
                    Check {
                        verdict: c.verdict,
                        evidence: match &by_checks {
                            Some(b) => format!("只差檢查有沒有過，由程式去查。{}", b.say()),
                            None => c.evidence,
                        },
                        by_checks,
                    }
                })
                .collect(),
        }),
        _ => None,
    };
    let report = AiReport {
        criteria: finish.criteria_said.filter(|_| gives),
        judged,
    };
    let event = match finish.outcome {
        Outcome::Passed { children } => Event::Passed {
            run,
            facts: BTreeMap::new(),
            children,
            report,
        },
        // 不過也留著逐條結果：之後查得到它當時判哪條沒過。版號對不對由 `write_said` 比過再寫。
        // 工人只在「過」時請 AI 補正抄錯的原文，不過的要在這裡比：抄的跟條件對不上，判定會配到別條，整份不留。
        Outcome::Failed { reason } => {
            if let Some(Said::Gave(gave)) = &mut said {
                gave.judged = report.judged.filter(|_| quoted);
            }
            Event::Failed { run, reason }
        }
        Outcome::Broken { reason } => Event::Broken { run, reason },
        Outcome::QuotaHit => Event::QuotaHit { run },
        // 補答在背景跑，沒有人在等著答題：當成沒答到。
        Outcome::Asking
            if order.is_some_and(|o| o.prevent.as_ref().is_some_and(|p| p.about.is_some())) =>
        {
            let reason = "補答的 AI 停下來問問題，這一格不能問".to_string();
            Event::Broken { run, reason }
        }
        Outcome::Asking => Event::Asked {
            run,
            count: u32::try_from(asked).unwrap_or(u32::MAX),
        },
    };
    (event, said)
}

/// 交審查的格子題目裡「最近一次檢查」那一節（`job show` 那幾行，時間不寫「幾分鐘前」：題目要跟時間無關）。
fn checks_brief(c: &crate::store::snap::CheckRow) -> String {
    let mut lines = crate::cmd_job::text::checks_lines(c, c.at);
    if let Some(first) = lines.first_mut() {
        *first = first.replacen("，剛剛", "", 1);
    }
    lines.push(
        "跳過的測試沒有真的跑，等於沒檢查到；跳過比上一次多時，看是不是為了過關把測試標成跳過。"
            .to_string(),
    );
    lines.join("\n")
}

/// 背景程式格子的結果帶的檢查回報，換成要存的那一列；沒帶回報是 `None`。
fn checks_said(finish: &ProgramFinish) -> Option<CheckSaid> {
    let report = finish.report.as_ref()?;
    let facts = finish.checks.as_ref();
    Some(CheckSaid {
        place: facts.map_or(CheckPlace::Local, |f| f.place).as_str(),
        total: report.total,
        red: report.red.clone(),
        skipped: report.skipped.clone(),
        flaky: facts.map(|f| f.flaky.clone()).unwrap_or_default(),
        first_red: facts.and_then(|f| f.first_red.clone()),
        head: facts.map(|f| f.head.clone()),
        full: facts.map(|f| f.full),
        script_changed: facts.map(|f| f.script_changed),
        outcome: facts.map(|f| f.outcome.clone()),
        left_to: facts.and_then(|f| f.left.clone()),
    })
}

/// 背景程式格子的結果換成要送的事，與跟它同一筆寫的 PR（GitHub 那幾格才有）。檔裡寫的執行編號跟資料夾對不上：算沒做完。
fn program_event(run: u64, finish: ProgramFinish) -> (Event, Option<PrSaid>) {
    if finish.run != run {
        let reason = format!("結果檔寫的執行編號是 {}，不是 {run}", finish.run);
        return (Event::Broken { run, reason }, None);
    }
    match finish.outcome {
        ProgramOutcome::Passed { facts, pr } => (
            Event::Passed {
                run,
                facts,
                children: None,
                report: AiReport {
                    criteria: None,
                    judged: finish.judged,
                },
            },
            pr,
        ),
        ProgramOutcome::Failed { reason, pr } => (Event::Failed { run, reason }, pr),
        ProgramOutcome::Broken {
            reason,
            doubt: Some(doubt),
        } => (Event::Unmerged { run, reason, doubt }, None),
        ProgramOutcome::Broken {
            reason,
            doubt: None,
        } => (Event::Broken { run, reason }, None),
        ProgramOutcome::Conflict { reason, pr } => (Event::Conflicted { run, reason }, pr),
    }
}

/// 要存的：派工單要的那幾種文字、那幾句短句、示意圖，另加每格都有的「做了什麼」與有刪才有的「刪掉的測試」。
/// 沒被要求卻多交的只留在結果檔。過不過都照給，寫不寫由資料檔那邊看這次執行算什麼（`apply.rs` 的 `write_said`）。
fn said_of(finish: &Finish, order: &Order) -> Gave {
    let mut out = Gave::default();
    // 「要不要先給你看」不在 `order.lines`（漏答不請 AI 補），交審查、題目有問的格子才留。
    // 題目沒問的（換版前開的工作凍結的是舊題目）不留：AI 沒看過哪幾種要先看，順手填的「不用」不算答過。
    // 「要不要先畫示意圖」同一套：交方向確認、題目有問的格子才留。
    let asked = |line: &str, kind: &str| {
        order.gives.iter().any(|g| g == kind) && order.prompt.contains(line)
    };
    let kept: Vec<&str> = [(LOOK_FIRST, REVIEW), (MOCKUP_FIRST, DIRECTION)]
        .into_iter()
        .filter_map(|(line, kind)| asked(line, kind).then_some(line))
        .collect();
    if let Some(form) = &finish.form {
        out.texts = (form.texts.iter())
            .filter(|t| order.gives.contains(&t.kind) || (order.explain && t.kind == EXPLAIN))
            .map(|t| (t.kind.clone(), t.body.clone()))
            .collect();
        // 一句結論與題目：這一格要交才存（形狀查過了，`gave.rs`）；說不過的不存，同講解。
        if order.opinion
            && matches!(finish.outcome, Outcome::Passed { .. })
            && let Some(o) = &form.opinion
        {
            out.texts
                .push((OPINION.to_string(), serde_json::json!(o).to_string()));
        }
        out.lines = (form.summary.lines().into_iter())
            .filter(|(name, _)| order.lines.contains(name) || kept.contains(&name.as_str()))
            .collect();
        // 〔開始〕那張卡與首頁都印「你要的」這句：AI 漏寫單號由程式接上，不為了它請 AI 重交。
        if let Some(n) = order.brief.as_ref().and_then(|b| b.issue)
            && order.gives.iter().any(|g| g == DIRECTION)
            && let Some((_, want)) = out.lines.iter_mut().find(|(name, _)| name == "want")
            && let Some(said) = want.as_str()
        {
            *want = github::issue::name_it(said, n).into();
        }
        // 接手審的 AI 說不過時寫的「卡在哪、建議」：不放進 `order.lines`，那會變成說「過」時也非交不可。
        // 拿掉的話停下那張卡沒有這句，tests/review_swap.rs 會紅。
        if order.took_over.is_some() && matches!(finish.outcome, Outcome::Failed { .. }) {
            let asks = (form.summary.lines().into_iter()).find(|(n, _)| n == "asks");
            if let Some(asks) = asks.filter(|_| !order.lines.iter().any(|l| l == "asks")) {
                out.lines.push(asks);
            }
        }
        if !form.deleted_tests.is_empty() {
            let deleted = serde_json::json!(form.deleted_tests);
            out.lines.push(("deleted_tests".to_string(), deleted));
        }
        // 剩下的事照帶：這一格沒要交的（別的流程順手多填），資料檔那層不存。
        out.leftovers = form.leftovers.clone();
        // 以後怎麼防：工人查過、證據換成指得到的那份。派工單沒問的（舊版控制程式寫的）明講沒問，不然資料檔那層會當成沒交、一直拒絕。
        out.prevent = match &order.prevent {
            Some(_) => finish.prevent.clone().map(Box::new),
            None => Some(Box::new(Prevented {
                not_asked: true,
                ..Prevented::default()
            })),
        };
        out.chores_done = form.chores_done.clone();
        out.chores_skipped = form.chores_skipped.clone();
        // 同上：不是第一個 AI 格的，資料檔那層不存。
        out.start_check = form.start_check.clone();
        // 沒分好的整份不留：那幾句還是沒分的，下一次審查再列。
        let (sorted, place) = super::sort::placed(order, form);
        out.sorted = sorted;
        // 談定的事的去處：交代得對才留，引的筆換成存的那份的位置（`settle.rs`）。資料檔那層只存過的。
        out.settled = super::settle::gave(order, form, &place);
        // 停下來問你：題目照問的順序，「在問什麼」那句不管這一格有沒有要交都留（卡片上要寫它在問什麼）。
        if finish.outcome == Outcome::Asking {
            out.questions = form.questions.clone();
            let asks = form.summary.lines().into_iter().find(|(n, _)| n == "asks");
            if let Some(asks) = asks.filter(|_| !order.lines.iter().any(|l| l == "asks")) {
                out.lines.push(asks);
            }
        }
    }
    // 說明卡：這一格要交、而且說過才留；哪一格寫的由程式填，過期沒靠它判（`card::fresh`）。
    if order.card.is_some()
        && matches!(finish.outcome, Outcome::Passed { .. })
        && let Some(card) = finish.form.as_ref().and_then(|f| f.summary.card.clone())
    {
        let step = Some(order.step_name.clone());
        let card = serde_json::json!(Card { step, ..card });
        out.lines.push((CARD.to_string(), card));
    }
    let did = finish.files_said.as_ref().map(|f| f.did.trim());
    if let Some(did) = did.filter(|d| !d.is_empty()) {
        out.lines.push(("did".to_string(), did.into()));
    }
    if order.gives.iter().any(|g| g == MOCKUP || g == SHOTS) {
        out.mockups = finish.mockup_files.clone();
    }
    out
}

/// 放棄後收尾的資料夾（派工單、結果、回報）：`<執行資料夾上層>/j<工作>-tidy/`。
pub fn tidy_dir(run_root: &Path, job: JobId) -> PathBuf {
    run_root.join(format!("j{job}-tidy"))
}

/// 收尾交回的結果讀成要記的（`tidy.rs` 的四個鍵）：狀態、那句話、PR 結局、存好之後那句（第一段交回 `todo` 時才有）。
/// 背景程式自己出錯（`Broken`）當卡住、原因照抄。
fn tidy_result(outcome: ProgramOutcome) -> (TidyState, String, Option<PrEnd>, Option<String>) {
    match outcome {
        ProgramOutcome::Passed { facts, .. } => {
            let text = |k: &str| match facts.get(k) {
                Some(Value::Str(s)) => Some(s.clone()),
                _ => None,
            };
            let state = text(tidy::STATE)
                .as_deref()
                .and_then(TidyState::parse)
                .filter(|s| {
                    matches!(
                        s,
                        TidyState::Todo | TidyState::Done | TidyState::Retry | TidyState::Stuck
                    )
                });
            let pr = text(tidy::PR).as_deref().and_then(PrEnd::parse);
            match state {
                Some(s) => (
                    s,
                    text(tidy::DETAIL).unwrap_or_default(),
                    pr,
                    text(tidy::SAVED),
                ),
                None => (
                    TidyState::Stuck,
                    format!("收尾交回的狀態看不懂：{:?}", text(tidy::STATE)),
                    pr,
                    None,
                ),
            }
        }
        ProgramOutcome::Broken { reason, .. } => (TidyState::Stuck, reason, None, None),
        other => (
            TidyState::Stuck,
            format!("收尾交回看不懂的結果：{other:?}"),
            None,
            None,
        ),
    }
}

fn ms(d: Duration) -> Millis {
    Millis::try_from(d.as_millis()).unwrap_or(Millis::MAX)
}

impl<V: Services> Hand for Watcher<V> {
    fn start(&mut self, now: Millis, job: JobId, step: usize, run: u64, entry: u32) -> Dispatch {
        self.start_worker(now, job, step, run, entry)
    }

    fn stop(&mut self, now: Millis, job: JobId, run: u64) -> Dispatch {
        self.stop_worker(now, job, run)
    }

    fn tick(&mut self, now: Millis) {
        Watcher::tick(self, now);
    }

    fn report_into(&self, report: &mut engine::Report) {
        let r = &self.last;
        report.hand = vec![
            ("接回工人", r.adopted, "個"),
            ("對不上收掉", r.mismatched, "個"),
            ("起了工人", r.started, "個"),
            ("收了結果", r.results, "筆"),
            ("工人不見", r.lost, "個"),
            ("強制砍", r.killed, "個"),
            ("收不掉停下", r.stuck, "件"),
        ];
        report.sys = (
            r.sys.0,
            u64::try_from(r.sys.1.as_millis()).unwrap_or(u64::MAX),
        );
        for e in &r.errors {
            report.errors.push(e.clone());
        }
        report.checked.extend(r.checked.iter().cloned());
        report.claim_errors.extend(r.claim_errors.iter().cloned());
        for j in &r.unreadable {
            if !report.unreadable.contains(j) {
                report.unreadable.push(*j);
            }
        }
    }
}

/// 把一個檔或資料夾改名成 `<原名>.old-<時間>` 搬到旁邊；本來就不在什麼都不做。`what` 是錯誤訊息裡怎麼稱呼它。
fn move_aside(path: &Path, now: Millis, what: &str) -> Result<(), String> {
    if std::fs::symlink_metadata(path).is_err() {
        return Ok(());
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".old-{now}"));
    std::fs::rename(path, path.with_file_name(name))
        .map_err(|e| format!("{what} {} 搬不開：{e}", path.display()))
}
