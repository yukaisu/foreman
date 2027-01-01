//! 工人本體：`foreman worker <執行資料夾>`。照派工單起 AI、把題目交給它、看著它、定時報平安，
//! AI 結束後把結果寫回同一個資料夾。怎麼起 AI、怎麼跟它講話交給 `launch::Launcher`（派工單的 `ai.kind` 挑），
//! 這裡不認得任何一種 AI 的長相。
//!
//! 對話：派工單有對話名字時，對話編號紀錄檔（`talks.rs`）記過這個名字就叫 AI 接回那段對話，沒記過就開新的；
//! AI 印出「對話開了」才記（被砍在中間的話，下一次開另一段新的）。AI 在派工單的 `ai.cwd` 做事，
//! 同一件工作每次執行都是同一個資料夾；沒寫才用執行資料夾。
//!
//! 取回改動：派工單寫了 `collect` 時，起 AI 之前記下 AI 資料夾的底、AI 結束後把改過的檔收進執行資料夾並列清單
//! （怎麼做交給 `collect::Collector`）。收尾的順序是收回 → 停回報 → 寫結果（`wrap_up`）。
//!
//! 對改檔清單：派工單寫了 `check_files`、AI 說「過」又交了「做了什麼、改了哪些檔」時，收回之後拿它對取回的清單
//! （`compare.rs`）。對不上：AI 報過對話編號就接回同一段對話補正一輪（同一份回報、同一個 `Collector`，題目是差在哪），
//! 補正後對上算過；還是對不上、或沒法補正，結果改成沒做完、原因逐條寫差在哪。不走步驟表的「不過」：那會退回表裡指定的格子，
//! 常常不是列錯的這一格。補正最多一輪。
//!
//! 結果表讀不懂（哪一格不合格、沒附表）：也接回同一段對話請 AI 把整張表重交，跟補正共用那一輪；讀得懂的部分留著，
//! 重交時漏掉的拿它補。還是讀不懂、或沒有對話編號，算沒做完、原因逐條寫哪一格。
//!
//! 交的完成條件寫了提交編號（`pinned_ids`）：也用那一輪請 AI 改寫。只為這件事多問、那一輪又沒交好（`worse`），
//! 就換回第一輪那份，拿它的清單再對一次實際改動；改完還有編號照收。
//!
//! 逐條判完成條件的證據是空的、或說跑過某個指令而這一次的紀錄裡沒有（`proof.rs`）：也用那一輪請 AI 補。補過還是一樣、
//! 或沒有對話編號，「達到」改成看不出來，照逐條結果的走法停下等人，不算沒做完。
//!
//! 連不上 AI 的伺服器（斷線、伺服器出錯，`AiError::outage`）：等 `OUTAGE_WAIT`（回報照常），接回同一段對話請 AI 接著做，
//! 一次執行只一次、不算在上面那一輪補正裡。不收回改動也不重記底：底是起第一個 AI 前記的，最後收一次就含前後兩次改的。
//! 再斷、或還沒報對話編號就斷，算沒做完、原因寫連不上。額度、沒登入、接不回對話與沒見過的錯不等，照舊停下。
//!
//! 這一格要交的文字、短句、示意圖（派工單的 `gives`、`lines`，`gave.rs`）少了：併進同一輪補正；補完還少算不過，
//! 照步驟表的 `on_fail` 走。
//!
//! AI 交了結果卻不結束（多半是在等它自己開的背景程式）：最多再等 `WAIT_AFTER_RESULT`，工人把 AI 那一支強制砍掉、
//! 照它交的結果寫；它開的背景程式隨工人結束被系統整組收掉。
//!
//! 審查的 AI 要把使用者說過的話逐句分類（派工單的 `to_sort`，`sort.rs`）：漏了也用那一輪請它補；補過還漏算沒做完，
//! 停在這一格等人，不算不過。
//!
//! 說明卡（派工單帶 `card`，`polish.rs`）：算過、結果都定了之後才查，不合格就接回同一段對話請 AI 改，最多兩次、不算在補正那一輪裡。
//! 那幾分鐘（`Seen::quiet`）AI 只准交結果，問的、說的都不記；你說的話也不送給它，留給下一次叫 AI。改不好照樣算過。
//!
//! 你說的話（插話，`chat.rs`）：控制程式把一句寫成執行資料夾的 `say/<編號>.json`，工人的「送話」執行緒照編號順序
//! 寫進 AI 的輸入、每句帶固定 uuid；AI 讀到時回報同一個 uuid，工人記進 `heard.json`。送了還沒讀到的話會讓交的結果不算
//! （AI 讀到那句會再做一輪、再交一次），輸入關了之後才到的話不送、留給下一次叫 AI。AI 說的話一段一行接在 `ai-said.jsonl`，
//! 最後一段的第一行當「在做什麼」放進回報。
//!
//! 做到一半換帳號（`account_switch.rs`）：AI 做事期間另一條執行緒定時讀登入的帳號，換了就記一行；結果寫好後讀最後一次才結束。
//!
//! 先問控制程式（派工單帶 `guard` 時，`crate::guard`）：起 AI 後先送註冊那一行（`Launcher::hello`），等 AI 確認
//! 「每個動作會先問」才送題目；沒確認、不支援、`hello_limit_ms` 內沒回：砍掉 AI、算沒做完停下。之後 AI 每次要用工具，
//! 「讀輸出」那條執行緒照派工單帶的保護位置與 `guard::rules::RULES` 判、寫回答（插話或題目正在寫時等它寫完，最多
//! `ANSWER_WAIT`）、記一行 `asks.jsonl`；我們放行、AI 那邊又擋下的當場補一行（`layer` 是 `claude_code`，模型判斷擋的 `by` 是
//! `auto_mode`），當場那行漏了的照結果行補。來問時模型判斷沒開著：不准、收掉 AI、算沒做完停下。
//!
//! 盯著的檔（派工單帶 `watch` 時，`crate::guard::prints`）：起 AI 前記一次起點、AI 結束後收回改動之前再看一次，
//! 有變就算沒做完、改動不收。上一次被砍沒比到的，這一次起 AI 之前補比。
//!
//! 刻意不做的：
//! - 不處理任何訊號：系統收工人時對整組送訊號，工人與 AI 一起結束；檔都是改名寫入，死在哪一刻都不會留下半個結果。
//! - AI 沒交結果時工人不自己計時：AI 卡住不交結果，由控制程式照那一格的時限把工人收掉，
//!   等伺服器好的那一下也算在那個時限裡。有人看的 AI 格子沒寫時限，改由另一個 AI 每做滿 90 分鐘看一次有沒有卡住，
//!   卡住就停掉重做（`engine/mod.rs` 的 `ai_limit`、`worker/stall.rs`）。
//! - 對話編號記不進紀錄檔（磁碟滿、沒權限）：錯誤輸出印一行、照樣做完。紀錄檔跟結果檔在同一個上層資料夾，
//!   那裡壞了結果多半也寫不進去、控制程式會重派；真的只有紀錄檔寫不進去時，代價是下一次開新對話、AI 不記得前面
//!   （結果檔的 `conversation_id` 還查得到用的是哪一段）。
//! - 起 AI 失敗、寫結果失敗不重試：都交給控制程式重派。
//! - 不清舊的執行資料夾、不存 AI 每一行輸出的全文（之後清資料夾與看輸出全文的功能各自處理）。
//! - 不擋同一個資料夾同時有兩個工人：交給系統起時，同一次執行只會有一個同名的單位在跑（`service.rs` 的 `Services::start` 同名回 `AlreadyThere`），
//!   所以檔不加鎖、暫存檔名固定。
//! - 取回改動（派工單有 `collect` 才做，`collect.rs`）時，AI 留下的背景程式可能還在寫檔（它們要等工人結束才被
//!   系統收掉），收到的是讀到那一刻的內容；收回沒有時限，由控制程式照那一格的時限管。
//! - AI 的一行輸出不設長度上限：假 AI 與 Claude Code 每行都有換行，2026-12-10 錄到 Claude Code 最長的一行約 5,100 字。
//!   一行是整份讀進記憶體，AI 讀很大的檔時那一行會跟著大；真的出問題（工人記憶體長到被系統砍）時再設，
//!   現在設了反而要決定截斷後怎麼判讀。

use super::account_switch::AccountWatch;
use super::chat::{self, Chat, Talker};
use super::collect::{self, Collector, Counts};
use super::compare;
use super::decoy;
use super::gave::{self, Gave};
use super::helpers::Helpers;
use super::launch::{Launcher, Talk, new_talk_id, pick};
use super::line::Line;
use super::message::{
    AiError, AiKind, Beat, CriteriaSaid, FORMAT, FilesCheck, FilesSaid, Finish, FormSaid, Launch,
    Note, ORDER_FILE, OnlyChecks, Order, OrderGiven, Outcome, Quota, RESULT_FILE, STDERR_FILE,
    STEPS_FILE, Verdict, head, prompt_uuid, read_beat, read_order, step_line, write_beat,
    write_finish,
};
use super::parts;
use super::polish;
use super::prevent;
use super::proof;
use super::quote;
use super::repeat::{REPORT_KINDS, Repeats};
use super::settle;
use super::sort;
use super::talks::{read_talks, remember};
use super::{EXIT_KILLED, EXIT_OK, EXIT_WRITE_FAILED};
use crate::engine::program::github::ci_now;
use crate::guard;
use crate::guard::prints::{Keeper, Who, joined};
use crate::run_limited::{self, Ran};
use crate::store::prevent_rows::Prevented;
use crate::store::said::Image;
use crate::store::{JobId, Millis};
use foreman_core::criteria::{commit_ids, problem, same};
use foreman_core::said::{REVIEW, SHOTS};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// AI 結束後，等「讀輸出」讀到結尾最多多久。AI 開的孫程序可能還握著輸出管道，不能一直等它。
/// 每一行在讀到當下就記下來，所以沒等到結尾也不會漏掉已經讀到的結果行；
/// 會漏的只有兩種：孫程序握著管道、結果行又沒換行結尾（假 AI 與 Claude Code 都會換行）；
/// AI 結束超過 2 秒後才印出來的結果行（AI 已經結束了，那行只可能是孫程序印的，不算 AI 交的）。
/// 拿掉這個上限、一直等讀到結尾的話，tests/worker_run.rs 第 13 列會紅。
const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// 回報晚了、寫不進去時，在 `worker-steps.log` 最多記幾行（見 `beat_loop`）。
const ODD_BEATS_LOGGED: u32 = 20;

/// 回報間隔的下限：派工單寫 0 時不會整支忙著寫檔。
const MIN_BEAT: Duration = Duration::from_millis(10);

/// AI 交了結果後最多再等它多久。Claude Code 交完結果會等它開的背景程式（2026-12-10 實測），官方的上限設定
/// 對還在跑的背景指令沒用；不設上限，AI 留一個不會結束的程式（例如開著的伺服器），這一格就卡到時限。
/// 60 秒：跑幾秒的收尾（測試、排版）等得到，開著不關的等不到。
/// 之後要改成「AI 開的背景工作都結束才算做完」時改這裡。測試用派工單的 `wait_after_result_ms` 調短。
const WAIT_AFTER_RESULT: Duration = Duration::from_secs(60);

/// 連不上 AI 的伺服器時隔幾分鐘自己接著做。Claude Code 回報斷線前自己已經試了約 3 分鐘（2026-12-24 用 2.1.358 量），
/// 再隔 1 分鐘接一次，合起來撐得過約 7 分鐘。什麼時候調長：結果檔的 `again` 寫接過、工作卻還是停在連不上，常常連著出現。
const OUTAGE_MIN: u64 = 1;
const OUTAGE_WAIT: Duration = Duration::from_secs(OUTAGE_MIN * 60);

/// 斷線後接回同一段對話時送的字。原本的題目在那段對話裡，不再送一次。
const OUTAGE_PROMPT: &str = "剛才跟伺服器的連線斷了，你做到一半停住。這是同一件工作、同一個資料夾，你改過的檔都還在。\n\
先看哪些已經做完（git status、剛才改的檔），做過的不要再做一次，只補還沒做完的，最後照題目交結果。files 要列這一格從開始到現在改過的所有檔。\n";

/// 工人讀一次帳號（起 AI 前、做事期間）最多等多久。實測 0.05 秒；10 秒還沒好多半是卡住了，不為它拖住 AI 起來。測試用派工單的 `account_limit_ms` 調短。
/// 巡查判帳號停了沒那次另有一份（`gate.rs` 的 `ACCOUNT_LIMIT`，2 秒）：那次在巡查每輪裡同步等，要短。
const WORKER_ACCOUNT_LIMIT: Duration = Duration::from_secs(10);

/// 多久問一次 AI 結束沒：每個工人結束時最多多等這麼久，跟回報間隔的下限同一級，再短只是多醒幾次。
/// 用輪詢是因為標準函式庫沒有「等到某個時間為止」的等法。
const WAIT_POLL: Duration = Duration::from_millis(20);

/// 起 AI 後等它確認「會先問」最多多久；派工單的 `guard.hello_limit_ms` 蓋過（只有測試寫短）。
/// Claude Code 起來約 1～2 秒（2026-12-21 實測），60 秒還沒回多半是卡住了。什麼時候放寬：機器忙時真的常超過（看
/// 結果檔「沒確認…等了 60.0 秒沒回」出現的次數；秒數比較小的是那一格自己的時限先到，不算）。
const HELLO_LIMIT: Duration = Duration::from_secs(60);

/// 回答詢問時，題目或插話正在寫進 AI 輸入，最多等它寫完多久。比 Claude Code 的 30 秒時限短：等不到就不回，
/// 讓 Claude Code 自己逾時擋（「出錯就擋」），不會變成放行。什麼時候改：Claude Code 的時限（`claude::HELLO` 的
/// `timeout`）改了就跟著改，保持比它短。
const ANSWER_WAIT: Duration = Duration::from_secs(10);

/// 等輸入寫完、等確認時多久看一次。用輪詢不用 Condvar：要用的話放回輸入的每一方（送題目、送話、回答）都得記得通知，
/// 少通知一處就變成等滿 10 秒；輪詢不靠別人通知，而且只在題目或插話正在寫時才會等，5 毫秒的延遲對 30 秒時限不算什麼。
/// 什麼時候換成 Condvar：放回輸入收成一個函式、通知只寫一處時。
const SLOT_POLL: Duration = Duration::from_millis(5);

/// 「讀輸出」記下的事，回報與最後的判斷都讀這一份。
#[derive(Default)]
pub(super) struct Seen {
    last_output_at: Option<Millis>,
    /// 第一筆算數的結果行（`Line::Result` 或 `Line::BadResult`）；之後的結果行當一般輸出。
    /// 算數＝交的時候送進去的話全都讀到了（`chat::counts`）。
    result: Option<Line>,
    /// 最後一筆不算數的結果行（交的時候還有送了沒讀到的話，或派出去的小幫手還沒回來）。AI 沒再交就自己結束時拿它判。
    uncounted: Option<Line>,
    /// `uncounted` 那一筆不算數，是因為小幫手還沒回來。
    helper_late: bool,
    /// 現在在做什麼（回報帶它）與 AI 說的話寫到第幾段，`chat::note_said` 寫。
    pub(super) doing: Doing,
    /// 讀到第一筆結果行的時間：從這裡算交了結果之後等了多久。
    result_at: Option<Instant>,
    /// AI 第一次報的對話編號；之後再報的當一般輸出。
    session: Option<String>,
    /// 結果檔照抄的原值（`Launcher::notes`）。
    said: Said,
    /// 派工單 `quota_pause` 開著：撞額度（`said.hit` 有值）就當場收掉 AI（`wait_ai`）。
    pause: bool,
    /// 這一輪 AI 對註冊那一行的回覆（第一次的）；每一輪起 AI 前清掉（`Running::confirm`）。
    hello: Option<Result<(), String>>,
    /// AI 來問時模型判斷沒開著（第一次的原因）：當場收掉 AI（`wait_ai`）、這次算沒做完。換輪不清。
    model_off: Option<String>,
    /// 請 AI 改說明卡的時候：除了交結果一律不准，問的不記進 `asks.jsonl`、說的不記進 `ai-said.jsonl`。
    /// 開了就不關：後面沒有別的 AI，關了晚到的輸出反而會記進去。
    quiet: bool,
    /// 同一個動作得到同樣結果出現幾次（主 AI 的，小幫手的不數）；回報帶次數最多的幾種。
    repeats: Repeats,
}

/// 結果檔照抄、工人自己不判的原值（給 `claude-check` 看，見 `message::Finish`）。
#[derive(Debug, Clone, Default)]
struct Said {
    /// 開場那行的登入方式（第一次的）。
    api_key_source: Option<String>,
    /// 開場那行的模型（第一次的；補正那一輪是同一次執行，不清）。回報與結果檔都帶。
    model: Option<String>,
    /// 拿來判的那筆結果行是 Claude Code 自己回報出錯時的原值。
    ai_error: Option<AiError>,
    /// 最後一次不是 `allowed` 的額度狀態；結果行出錯時併進 `ai_error`。
    rate_limit: Option<String>,
    /// 讀到第一筆結果行的時間（跟回報同一種時鐘）。
    result_line_at: Option<Millis>,
    /// 起 AI 前讀到的帳號（`read_account`），跟回報裡的同一個。
    account: Option<String>,
    /// Claude Code 自己整理對話的次數。
    compactions: u32,
    /// 最近一次報的額度：回報帶它、結果檔沒撞額度時帶它。
    quota: Option<Quota>,
    /// 第一次看出撞額度的那一份（額度事件最上層被拒、結果行 429、助手訊息寫用量上限，三種都算）。
    hit: Option<Quota>,
    /// AI 交的改檔清單與對照結果：「讀輸出」不碰，收回對照完由 `main` 填。
    files_said: Option<FilesSaid>,
    files_check: Option<FilesCheck>,
    /// AI 交的完成條件與逐條結果、照第幾版判、補正前抄錯的地方：同上，由 `main` 填。
    criteria: CriteriaSaid,
    /// AI 交的文字與題目那五樣，兩輪合起來的：同上，由 `main` 填。
    form: FormSaid,
    /// 示意圖的指紋與長寬：同上。
    mockups: Vec<Image>,
    /// 複製進暫存處的 `foreman-to-user/` 檔名：同上。
    to_user: Vec<String>,
    /// 以後怎麼防的答案：同上。
    prevent: Option<Prevented>,
    criteria_version: Option<u32>,
    quote_first_gaps: Vec<String>,
    /// 這次執行自己處理過、沒停下的事（`Finish::again`）；換輪不清。
    again: Vec<String>,
    /// 最後還是讀不懂、改動有收回來（`Finish::unreadable`）：由 `main` 填。
    unreadable: bool,
}

impl Said {
    /// 記一筆。出錯原值只記拿來判的那筆結果行的（`first_result`，由呼叫的一方判）：前一筆不算數的會被換掉。
    fn note(&mut self, note: Note, first_result: bool) {
        match note {
            Note::ApiKeySource(s) => {
                self.api_key_source.get_or_insert(s);
            }
            Note::Model(m) => {
                self.model.get_or_insert(m);
            }
            Note::RateLimited(s) => self.rate_limit = Some(s),
            Note::AiError(e) if first_result => self.ai_error = Some(e),
            Note::AiError(_) => {}
            Note::Compacted => self.compactions = self.compactions.saturating_add(1),
            Note::Quota(q) => {
                if q.refused() && self.hit.is_none() {
                    self.hit = Some(q.clone());
                }
                self.quota = Some(q);
            }
            // 不是額度事件說的：狀態寫被拒，各段用量沿用上一份額度事件（沒有就空著），重算時間照那一行寫的。
            Note::QuotaRefused { raw, resets_at } => {
                if self.hit.is_none() {
                    let windows = (self.quota.as_ref())
                        .map(|q| q.windows.clone())
                        .unwrap_or_default();
                    self.hit = Some(Quota {
                        status: "rejected".to_string(),
                        resets_at,
                        limit: None,
                        windows,
                        raw,
                    });
                }
            }
        }
    }

    /// 寫進結果檔的那份：額度狀態只在出錯時帶上。
    fn finish(mut self) -> Said {
        if let Some(e) = &mut self.ai_error {
            e.rate_limit = self.rate_limit.clone();
        }
        self
    }
}

/// 「在做什麼」與 AI 說的話寫到第幾段。
#[derive(Default)]
pub(super) struct Doing {
    pub(super) now: Option<String>,
    /// AI 說過話了沒：說過之後「在做什麼」只照它的話，不再拿工具呼叫的說明蓋掉。
    pub(super) spoke: bool,
    /// `ai-said.jsonl` 最後一段的 `n`（工人重起時接著數）。
    pub(super) n: u64,
    /// 現在寫的是「等小幫手」。
    helper: bool,
}

impl Doing {
    /// 有小幫手還沒回來時寫「等小幫手：<做什麼>」，不管 AI 說過話沒；都回來了，AI 下一句話或下一個工具的說明就蓋掉它。
    fn helpers(&mut self, waiting: Option<&str>) {
        match waiting {
            Some(what) => {
                self.now = Some(chat::cut(
                    &format!("等小幫手：{}", chat::first_line(what)),
                    chat::DOING_CHARS,
                ));
                self.helper = true;
            }
            None if self.helper => {
                self.helper = false;
                self.spoke = false;
            }
            None => {}
        }
    }
}

impl Seen {
    /// 補正那一輪開始前：上一輪的結果行與它帶的原值清掉（不然等 AI 結束時會當成已經交了結果、照上一輪的時間砍它）；
    /// 對話編號、最後有輸出的時間、登入方式、模型留著（同一段對話、同一個工人）。
    fn next_round(&mut self) {
        self.result = None;
        self.uncounted = None;
        self.helper_late = false;
        self.result_at = None;
        self.said.ai_error = None;
        self.said.rate_limit = None;
        self.said.result_line_at = None;
    }
}

/// 「先問控制程式」那一塊的狀態：判斷要用的、紀錄寫到哪、這次執行問了幾次擋了幾次。
struct Guarding {
    dir: PathBuf,
    ctx: guard::Context,
    /// 只准讀檔與交結果（`GuardSpec::read_only`）。
    read_only: bool,
    #[cfg(debug_assertions)]
    fault: Option<guard::Fault>,
    /// 要不要留指令全文（`AskState::ran`）：逐條判完成條件的格子才留，別的格子用不到。
    keeps: bool,
    /// 工人起來時已經有紀錄（重起過，或舊紀錄讀不懂）：前面跑過的指令不在這裡，不能拿來說「沒跑過」。
    resumed: bool,
    state: Mutex<AskState>,
}

struct AskState {
    /// 這次執行派的小幫手。
    helpers: Helpers,
    /// `asks.jsonl` 最後一行的 `n`（工人重起接著數）。
    n: u64,
    /// 我們擋過、已經記過的 `tool_use_id`：結果行 `permission_denials` 裡這幾筆不再記一次。
    logged: BTreeSet<String>,
    asked: u64,
    blocked: u64,
    /// 模型判斷擋的（`by` 是 `BY_AUTO_MODE`）。
    model: u64,
    /// 我們放行的，照 `tool_use_id` 記：AI 那邊擋下時拿出來寫第二行，才留得住指令與是哪個子代理。
    passed: BTreeMap<String, guard::AskLine>,
    /// 放行的 `Bash` 指令全文，照 `tool_use_id` 記；AI 那邊擋下的拿掉。不用 `asks.jsonl` 的：那裡只留前 300 字。
    /// 小幫手下的也算：一樣先問過、真的跑了。
    ran: BTreeMap<String, String>,
    /// 有放行的指令記不下來（沒帶編號，或讀不到指令）：`ran` 不完整。
    ran_partial: bool,
}

impl Guarding {
    /// `helpers` 是派工單准派幾個小幫手。
    fn new(dir: &Path, spec: &guard::GuardSpec, keeps: bool, helpers: u32) -> Guarding {
        let before = guard::asks_so_far(dir);
        let resumed = before != Ok(0);
        let n = before.unwrap_or_else(|e| {
            let _ = writeln!(
                std::io::stderr(),
                "工人：{e}，{} 從第 1 筆重數",
                guard::ASKS_FILE
            );
            0
        });
        Guarding {
            dir: dir.to_path_buf(),
            ctx: guard::Context::from_spec(spec),
            read_only: spec.read_only,
            #[cfg(debug_assertions)]
            fault: spec.fault,
            keeps,
            resumed,
            state: Mutex::new(AskState {
                helpers: Helpers::new(dir, helpers),
                n,
                logged: BTreeSet::new(),
                asked: 0,
                blocked: 0,
                model: 0,
                passed: BTreeMap::new(),
                ran: BTreeMap::new(),
                ran_partial: false,
            }),
        }
    }

    /// 記一行（`n`、`at` 在這裡填）；寫不進去印一行、照樣往下（紀錄壞了不能放行或卡住 AI）。
    fn log(&self, mut line: guard::AskLine) {
        let mut st = lock(&self.state);
        st.n += 1;
        line.n = st.n;
        line.at = now_ms();
        if line.verdict == "deny" {
            st.logged.insert(line.tool_use_id.clone());
            st.ran.remove(&line.tool_use_id);
        }
        if line.layer != Some(guard::Layer::ClaudeCode) {
            st.asked += 1;
            if line.verdict == "deny" {
                st.blocked += 1;
            } else {
                st.passed.insert(line.tool_use_id.clone(), line.clone());
            }
        }
        if line.by.as_deref() == Some(guard::BY_AUTO_MODE) {
            st.model += 1;
        }
        drop(st);
        if let Err(e) = guard::append_ask(&self.dir, &line) {
            let _ = writeln!(
                std::io::stderr(),
                "工人：{} 寫不進去：{e}",
                guard::ASKS_FILE
            );
        }
    }

    /// AI 印的一行跟小幫手有關就記下；回還沒回來的裡面最早那個在做什麼（都回來了是 `None`）。
    fn helpers_after(&self, line: &Line) -> Option<String> {
        let mut st = lock(&self.state);
        st.helpers.note(line, now_ms());
        st.helpers.waiting_for().map(str::to_string)
    }

    /// 放行了一次工具：是 `Bash` 就留下指令全文。
    fn keep(&self, ask: &guard::Ask) {
        if !self.keeps || ask.tool != "Bash" {
            return;
        }
        let command = ask.input.get("command").and_then(|c| c.as_str());
        let mut st = lock(&self.state);
        match command {
            Some(c) if !ask.tool_use_id.is_empty() => {
                st.ran.insert(ask.tool_use_id.clone(), c.to_string());
            }
            _ => st.ran_partial = true,
        }
    }

    /// 這一次執行真的跑過的指令全文；紀錄不完整回 `None`。
    fn ran(&self) -> Option<Vec<String>> {
        let st = lock(&self.state);
        let whole = self.keeps && !self.resumed && !st.ran_partial;
        whole.then(|| st.ran.values().cloned().collect())
    }

    /// 摘要行那一段。
    fn counts(&self) -> String {
        let st = lock(&self.state);
        let helpers = match st.helpers.used() {
            0 => String::new(),
            n => format!("、派了小幫手 {n} 個"),
        };
        format!(
            "問了 {} 次、擋了 {} 次、模型擋了 {} 次{helpers}",
            st.asked, st.blocked, st.model
        )
    }
}

/// 「讀輸出」記對話編號要用的：記在哪、哪件工作、哪個對話名字（派工單沒寫就不記）、這次給 AI 的編號。
struct TalkLog {
    /// 執行資料夾（`ai-said.jsonl` 寫在這裡）。
    dir: PathBuf,
    root: PathBuf,
    job: JobId,
    name: Option<String>,
    given: String,
}

/// AI 的輸入由誰關。送題目的執行緒寫題目時輸入握在自己手上（不在這裡）；寫完才放進來。送話執行緒寫一句時也一樣先拿出來、寫完放回。
/// 「讀輸出」看到算數的結果行時：輸入在這裡就拿出來丟掉（關），不在就設 `close_requested`，
/// 寫的那一方寫完看到它就直接丟掉。都在鎖裡判斷，不會漏關、也不會在寫到一半時關。
#[derive(Default)]
pub(super) struct StdinSlot {
    pub(super) stdin: Option<ChildStdin>,
    pub(super) close_requested: bool,
    /// 輸入關了（看到算數的結果行、或 AI 結束）：之後到的話不送，留給下一次叫 AI。
    /// 只看 `stdin` 分不出「題目還在寫」和「關了」，所以另記。
    pub(super) closed: bool,
    /// 送了、AI 還沒回報讀到的話（`chat` 編號）。不空時交的結果不算（`chat::counts`）；送話執行緒在同一把鎖裡記，
    /// 「判了算數之後才寫進一句」與「讀到回報比記名單早到」兩種都不會發生。題目那行不進來。
    pub(super) pending: std::collections::BTreeSet<i64>,
}

pub fn main(dir: &Path) -> u8 {
    let mut switches = None;
    let code = work(dir, &mut switches);
    // `work` 有好幾條離開的路，放在外層每一條都會補讀到，而且結果檔已經寫好。
    // 拿掉 tests/worker_run.rs「快做完才換帳號」那支會紅。
    if let Some(watch) = switches {
        watch.last();
    }
    code
}

/// 工人做的事，回結束碼。看帳號的執行緒起了就放進 `switches`，由 `main` 收。
#[expect(
    clippy::too_many_lines,
    reason = "工人從起 AI 到寫結果的整個過程，補正那一圈要記住上一輪的每一樣東西"
)]
fn work(dir: &Path, switches: &mut Option<AccountWatch>) -> u8 {
    // 只給控制程式起：工作裡的 AI 下的不做，要在寫任何檔之前（`step` 會寫）。
    if let Err(why) =
        crate::who::not_from_a_job(std::process::id(), &crate::who::Roots::real(), &|name| {
            std::env::var_os(name)
        })
    {
        eprintln!("{why}");
        return crate::exit::BAD_INPUT;
    }
    let started = Instant::now();
    step(dir, "起來");
    // 同一個資料夾不做第二次：結果已經在就不叫 AI。拿掉它 tests/worker_run.rs 第 9 列會紅。
    if dir.join(RESULT_FILE).exists() {
        summary(None, "結果本來就在、沒叫 AI", None, started);
        return EXIT_OK;
    }
    let order = match read_order(dir) {
        Ok(Some(order)) => {
            step(dir, "讀完派工單");
            order
        }
        Ok(None) => {
            let why = format!("派工單讀不懂：沒有 {ORDER_FILE}");
            return deliver(
                dir,
                None,
                &Keeper::idle(),
                Outcome::Broken { reason: why },
                "AI 沒起",
                None,
                started,
                Said::default(),
            );
        }
        Err(e) => {
            let why = format!("派工單讀不懂：{e}");
            return deliver(
                dir,
                None,
                &Keeper::idle(),
                Outcome::Broken { reason: why },
                "AI 沒起",
                None,
                started,
                Said::default(),
            );
        }
    };
    let launcher: Arc<dyn Launcher> = Arc::from(pick(order.ai.kind));
    let guarding = order
        .ai
        .guard
        .as_ref()
        .map(|spec| Arc::new(Guarding::new(dir, spec, judges(&order), order.helpers)));
    // 紀錄檔放在執行資料夾的上層，跟這件工作別次執行共用。先轉成絕對路徑：手動在執行資料夾裡跑
    // `foreman worker .` 時，`.` 的上層算出來是空的，紀錄檔會寫進執行資料夾裡（tests/worker_launch.rs 第 15 列守）。
    let abs = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let root = abs.parent().unwrap_or(&abs).to_path_buf();
    let talk = match talk_for(&root, &order) {
        Ok(talk) => talk,
        Err(why) => {
            return deliver(
                dir,
                Some(&order),
                &Keeper::idle(),
                Outcome::Broken { reason: why },
                "AI 沒起",
                None,
                started,
                Said::default(),
            );
        }
    };
    // 上一次被砍、沒比到的先補比：要在下面還原 AI 那份之前，還原會把 `.claude/` 裡多的檔清掉。
    // 放到還原之後 tests/worker_prints.rs「砍掉後補比」那支會紅。
    let keeper = Keeper::new(&root, order.job, order.run, Who::Ai, order.watch.as_ref());
    if let Err(stop) = keeper.leftover() {
        step(dir, "補比上一次的起點：盯著的檔有變");
        return deliver(
            dir,
            Some(&order),
            &keeper,
            Outcome::Broken {
                reason: stop.reason,
            },
            "AI 沒起",
            None,
            started,
            Said::default(),
        );
    }
    // 派工單寫了要取回改動才有（`collect.rs`）。底要在 AI 動手之前記好；記不下來就不起 AI（起了也分不出哪些是它改的）。
    // 拿掉這段 tests/worker_collect.rs 第 7 列會紅。
    let collector = collect::pick(order.collect);
    if let Some(c) = &collector
        && let Err(why) = c.before(&order, &root)
    {
        let why = format!("開始前的樣子記不下來：{why}");
        return deliver(
            dir,
            Some(&order),
            &keeper,
            Outcome::Broken { reason: why },
            "AI 沒起",
            None,
            started,
            Said::default(),
        );
    }
    if collector.is_some() {
        step(dir, "記完底");
    }
    // AI 那份最上層的兩個資料夾：清掉上一格留在 `foreman-to-user/` 的、放最新一版示意圖（放不成題目就不提它）。
    // 派工之後 AI 那份才被換成捷徑的在這裡停下。
    let mut order = order;
    if let Err(reason) = before_ai(dir, &root, &mut order) {
        return deliver(
            dir,
            Some(&order),
            &keeper,
            Outcome::Broken { reason },
            "AI 沒起",
            None,
            started,
            Said::default(),
        );
    }
    // 要給 AI 看的檔都放好了才記起點，工人自己放的不會被當成 AI 改的。記不下來就不起 AI。
    if let Err(stop) = keeper.take() {
        return deliver(
            dir,
            Some(&order),
            &keeper,
            Outcome::Broken {
                reason: stop.reason,
            },
            "AI 沒起",
            None,
            started,
            Said::default(),
        );
    }
    // 起 AI 之前讀這次用哪個帳號；讀不到照樣起（帳號欄空著），原因印在錯誤輸出。
    let account = read_account(dir, &order, launcher.as_ref());
    // 沒過的檢查退回來的：AI 起來之前問一次 GitHub 最新一版（最多 10 秒），問不到照樣起，題目照問到的寫（`ci_now.rs`）。
    // 放在起 AI 之前：起了才問，AI 會空等題目。
    if let Some(asked) = ci_now::fill(&mut order) {
        step(dir, &asked);
    }
    let said = Said {
        account: account.clone(),
        ..Said::default()
    };
    let seen = Arc::new(Mutex::new(Seen {
        said: said.clone(),
        pause: order.quota_pause,
        ..Seen::default()
    }));
    let alive = Arc::new(AtomicBool::new(true));
    // 送過、讀到了哪幾句；派工單帶的那幾句一開始就算送過（不然 AI 讀到題目之前巡查又寫成 `say/` 檔，會被當插話再送一次）。
    let chat = Arc::new(Mutex::new(Chat::new(dir, &order)));
    lock(&seen).doing.n = chat::said_so_far(dir);
    let ends = Ends {
        seen: &seen,
        chat: &chat,
        guard: guarding.as_ref(),
    };
    let mut running = match start_ai(dir, &order, &launcher, &talk, &root, &ends) {
        Ok(running) => {
            step(dir, "AI 起好");
            lock(&chat).first_round(&running.slot);
            running
        }
        Err(why) => {
            let why = format!("AI 起不來：{why}");
            return deliver(
                dir,
                Some(&order),
                &keeper,
                Outcome::Broken { reason: why },
                "AI 沒起",
                None,
                started,
                said,
            );
        }
    };
    let (stop_tx, stop_rx) = mpsc::channel();
    let beats = {
        let (dir, seen, alive) = (dir.to_path_buf(), Arc::clone(&seen), Arc::clone(&alive));
        let (account, asked) = (account.clone(), order.model.clone());
        let every = Duration::from_millis(order.beat_every_ms).max(MIN_BEAT);
        // 次數接著資料夾裡舊的回報往下數：同一次執行的工人被重起時，次數不會倒退，
        // 控制程式那一側靠「次數變大」判斷有新回報。從 1 開始數的話 tests/worker_run.rs 第 9c 列會紅。
        let first = match read_beat(&dir) {
            Ok(Some(old)) => old.seq,
            Ok(None) => 0,
            // 讀不懂就從 1 重數；這時次數會倒退，印一行讓紀錄查得到。tests/worker_run.rs 第 9d 列守這一行。
            Err(e) => {
                let _ = writeln!(
                    std::io::stderr(),
                    "工人：舊的回報讀不懂，次數從 1 重數：{e}"
                );
                0
            }
        };
        Beats {
            stop: stop_tx,
            thread: thread::spawn(move || {
                let beat = BeatFrom {
                    alive: &alive,
                    seen: &seen,
                    account: account.as_deref(),
                    asked: asked.as_deref(),
                };
                beat_loop(&dir, every, first, &beat, &stop_rx)
            }),
        }
    };
    if let Err(why) = running.send(
        launcher.as_ref(),
        &order,
        &seen,
        &prompt_text(&order),
        &prompt_uuid(order.run, 0),
        None,
    ) {
        beats.stop();
        return unconfirmed(dir, &order, &keeper, &seen, &why, started);
    }
    // 送話執行緒：工人結束時跟著結束（不用收：送出去的話讀到才算，沒讀到的下一次叫 AI 再帶）。
    let _talker = Talker::start(dir, &launcher, &chat);
    // 做到一半登入換成別的帳號時記一行（`account_switch.rs`）。
    *switches = AccountWatch::start(dir, &order, &launcher, account.as_deref());
    let limit = order
        .wait_after_result_ms
        .map_or(WAIT_AFTER_RESULT, Duration::from_millis);

    // 第一輪對不上時的對照；有值代表現在是補正那一輪。補正最多一輪：第二輪還錯多半是 AI 真的沒做，再試浪費額度。
    // 什麼時候放寬成兩輪以上：結果檔的 `files_check.first_gaps` 顯示第二輪常常只差一兩處、第三輪多半改得過來時。
    let mut first: Option<FilesCheck> = None;
    // 補正過了沒（改檔清單對不上、抄的完成條件跟原文不同，兩種合在同一輪）；補正前抄錯的地方。
    let mut round2 = false;
    let mut first_quote: Vec<String> = Vec::new();
    let mut first_form = FormSaid::default();
    // 要交改完的畫面的格子：第一輪收下的那幾張（補正那輪照檔名合起來）。
    let gives_shots = order.gives.iter().any(|g| g == SHOTS);
    let mut first_shots: Vec<String> = Vec::new();
    let mut retaken: Vec<String> = Vec::new();
    let mut first_crit = CriteriaSaid::default();
    // 第一輪使用者的話沒分好：補正那一輪就是（也）為它補的。
    let mut sort_short = false;
    // 第一輪只有「完成條件寫了提交編號」這一個毛病時，整份留著：多問那一輪沒交好就用它。
    let mut fine: Option<Round> = None;
    // 連不上伺服器時等多久；這次執行等過了沒。
    let outage_wait = (order.outage_wait_ms).map_or(OUTAGE_WAIT, Duration::from_millis);
    let mut waited = false;
    // 這次執行已經起過幾次 AI：題目的編號接著數，不會跟前面那幾次重複。
    let mut nth = 0;
    // 接回同一段對話 `id`、送 `text`：同一份回報、同一個 `Collector`，只換一個 AI。
    // `until` 有值是請它改說明卡：到那個時間還沒確認「會先問」就不等，也不把你說的話換到這一輪（送了它也不會照做，卻算讀過）。
    let mut resume =
        |id: &str, text: &str, until: Option<Instant>| -> Result<Running, NotResumed> {
            lock(&seen).next_round();
            if let Some(g) = ends.guard {
                lock(&g.state).helpers.next_round(now_ms());
            }
            alive.store(true, Ordering::SeqCst);
            keeper.started();
            let talk = Talk::Resume(id.to_string());
            let mut running =
                start_ai(dir, &order, &launcher, &talk, &root, &ends).map_err(NotResumed::Start)?;
            // 送話換到這一輪的輸入；上一輪送了沒讀到的當成沒送過，這一輪重送。
            if until.is_none() {
                lock(&chat).next_round(&running.slot);
            }
            nth += 1;
            let uuid = prompt_uuid(order.run, nth);
            (running.send(launcher.as_ref(), &order, &seen, text, &uuid, until))
                .map_err(NotResumed::Unconfirmed)?;
            Ok(running)
        };
    loop {
        let (status, gave_up) = running.wait(&seen, &alive, limit, None);
        // 回報還不停：收回改動、對照完才停（補正那一輪也照常回報）。提早離開的兩條路各自在離開前停。
        let session = lock(&seen).session.clone();
        let status = match status {
            Ok(status) => status,
            Err(e) => {
                beats.stop();
                let why = format!("等不到 AI 結束：{e}");
                return deliver(
                    dir,
                    Some(&order),
                    &keeper,
                    Outcome::Broken { reason: why },
                    "AI 結束碼不明",
                    session.as_deref(),
                    started,
                    lock(&seen).said.clone(),
                );
            }
        };
        // 撞額度（派工單要工人收掉時）：不管 AI 怎麼結束、交了什麼，結果一律寫撞額度，控制程式停帳號、到時間換編號接著做。
        // 不收回改動、不對清單：跟被砍一樣算沒做完，下一次是同一次進格，取回的底沿用、清單累計（`watch.rs` 的 `retried`）。
        // 排在「被別人砍」前面：撞額度時是工人自己砍的。拿掉這段 tests/quota.rs 被拒那幾支會紅（等不到帳號停下）。
        let hit = lock(&seen).said.hit.clone().filter(|_| order.quota_pause);
        // 被別人砍的不比、不寫結果：下一次起來時 `Keeper::leftover` 補比。
        let by_other = !gave_up && hit.is_none() && launcher.killed(status);
        // 其他提早離開的路由 `deliver` 補比；這裡先比，是因為收回改動會在控制程式那份跑 git，設定被改過就不該先跑。
        if !by_other && let Err(stop) = keeper.check() {
            beats.stop();
            step(dir, "盯著的檔有變");
            let mut ai = format!("盯著的檔有變、改動沒收（AI 結束碼 {}）", code_text(status));
            let mut reason = stop.reason;
            if hit.is_some() {
                ai.push_str("、這次也撞額度");
                reason.push_str("\n這次也撞到額度，再做一次時會照平常等額度。");
            }
            if let Some(off) = &lock(&seen).model_off {
                reason.push('\n');
                reason.push_str(off);
            }
            return deliver(
                dir,
                Some(&order),
                &keeper,
                Outcome::Broken { reason },
                &ai,
                session.as_deref(),
                started,
                lock(&seen).said.clone(),
            );
        }
        if hit.is_some() {
            beats.stop();
            step(dir, "撞額度、收掉 AI");
            return deliver(
                dir,
                Some(&order),
                &keeper,
                Outcome::QuotaHit,
                &format!("撞額度、工人把 AI 收了（AI 結束碼 {}）", code_text(status)),
                session.as_deref(),
                started,
                lock(&seen).said.clone(),
            );
        }
        // 模型判斷沒開著：工人自己收掉的，算沒做完停下等人（馬上重派多半還是沒開著），不收回改動，理由同撞額度。
        // 排在撞額度後面：同時發生時照撞額度走，時間到會自己接著做。拿掉這段 tests/worker_guard.rs 的 `model_off_stops` 紅。
        let off = lock(&seen).model_off.clone();
        if let Some(reason) = off {
            beats.stop();
            step(dir, "模型判斷沒開著、收掉 AI");
            return deliver(
                dir,
                Some(&order),
                &keeper,
                Outcome::Broken { reason },
                &format!(
                    "模型判斷沒開著、工人把 AI 收了（AI 結束碼 {}）",
                    code_text(status)
                ),
                session.as_deref(),
                started,
                lock(&seen).said.clone(),
            );
        }
        // AI 是被別人砍掉的（多半是系統在收整個工人）：不交結果，讓控制程式當成「不見了」重派。補正那一輪被砍也一樣：
        // 重派時 `interrupted` 是真、底沿用，補正的上下文還在同一段對話裡。
        // 先看這個、再看有沒有結果：交了「過」之後才被砍的也不寫，寧可重做一次，
        // 不收一個不確定 AI 有沒有做完收尾的結果。拿掉它 tests/worker_run.rs 第 12 列會紅；
        // 跟下面對調順序第 12b 列會紅。
        // 工人自己砍的（交了結果、等滿了）不問 `killed`：那是「AI 賴著不走」，照它已經交的結果寫。
        // 拿掉 `!gave_up` tests/worker_launch.rs 第 10 列會紅。
        if by_other {
            beats.stop();
            step(dir, "沒寫結果（AI 被別人砍掉）");
            summary(
                Some(&order),
                &format!("沒寫結果：{}", killed_text(status)),
                session.as_deref(),
                started,
            );
            return EXIT_KILLED;
        }
        let ai = if gave_up {
            format!(
                "AI 交了結果 {:.1} 秒還沒結束、工人把它砍了",
                limit.as_secs_f64()
            )
        } else {
            format!("AI 結束碼 {}", code_text(status))
        };
        // 過不過只看 AI 交的那一筆，不看結束碼（Claude Code 做完了也可能是 1）。第 5 列守。
        // 沒有算數的、只有不算數的（交的時候還有你說的話沒讀到，之後沒再交就結束）：照它最後交的那一筆判，原因註明。
        let (taken, late) = {
            let mut seen = lock(&seen);
            match seen.result.take() {
                Some(line) => (Some(line), false),
                // 小幫手還沒回來就交的那份沒有它的結果，內容不看。也有話沒讀到時照這條：原因更根本。
                None if seen.helper_late => {
                    let reason = HELPER_LATE.to_string();
                    let line = Line::Result(
                        Outcome::Broken { reason },
                        None,
                        CriteriaSaid::default(),
                        Box::default(),
                    );
                    (Some(line), false)
                }
                None => {
                    let late = seen.uncounted.take();
                    let some = late.is_some();
                    (late, some)
                }
            }
        };
        let ai = if late {
            format!("{ai}、{}", chat::UNHEARD)
        } else {
            ai
        };
        // 連不上伺服器。原值只跟著 `taken` 那一筆（`read_output` 換一筆就清）：出錯之後 AI 又重新交了的，照它交的算。
        let outage = (lock(&seen).said.ai_error.as_ref()).and_then(AiError::outage);
        // 隔一下接著做：檔與對話都是同一份，AI 看得到做過什麼。拿掉 `!waited` 會一直接下去，tests/worker_outage.rs
        // 「連兩次」那列會紅。
        if let Some(what) = &outage
            && !waited
            && !outage_wait.is_zero()
            && let Some(id) = &session
        {
            waited = true;
            step(dir, "連不上伺服器、等一下接著做");
            {
                let mut seen = lock(&seen);
                let what = format!("連不上 Claude 的伺服器（{what}），隔 {OUTAGE_MIN} 分鐘接著做");
                seen.said.again.push(what);
                seen.doing.now = Some(format!(
                    "連不上 Claude 的伺服器，{OUTAGE_MIN} 分鐘後自己接著做"
                ));
            }
            // 上一支 AI 已經沒了，它的小幫手也是：睡之前就記，結束的時間才不會多算這段等待（`resume` 裡再叫一次不會多記）。
            if let Some(g) = ends.guard {
                lock(&g.state).helpers.next_round(now_ms());
            }
            thread::sleep(outage_wait);
            // 起 AI 之前就換掉：起好之後才換會蓋掉 AI 剛說的話。
            {
                let mut seen = lock(&seen);
                seen.doing.now = Some("接著做".to_string());
                seen.doing.spoke = false;
            }
            running = match resume(id, OUTAGE_PROMPT, None) {
                Ok(running) => running,
                Err(NotResumed::Start(why)) => {
                    beats.stop();
                    // 補正那一輪才斷的：第一輪交的還留著給人查。
                    let mut said = lock(&seen).said.clone();
                    said.form = first_form;
                    said.criteria = first_crit;
                    let why = format!("斷線後接回時 AI 起不來：{why}");
                    return deliver(
                        dir,
                        Some(&order),
                        &keeper,
                        Outcome::Broken { reason: why },
                        &ai,
                        session.as_deref(),
                        started,
                        said,
                    );
                }
                Err(NotResumed::Unconfirmed(why)) => {
                    beats.stop();
                    return unconfirmed(dir, &order, &keeper, &seen, &why, started);
                }
            };
            continue;
        }
        // 這一輪交的讀不懂時，哪一格、為什麼。
        let mut problems = Vec::new();
        let (outcome, mut files_said, mut crit, mut form) = match taken {
            Some(Line::Result(outcome, said, crit, form)) => (outcome, said, crit, *form),
            Some(Line::BadResult(bad)) => {
                problems = bad.problems;
                let reason = unreadable(&problems, round2, session.is_some());
                (Outcome::Broken { reason }, bad.files, bad.crit, bad.form)
            }
            _ => (
                Outcome::Broken {
                    reason: format!("AI 沒交結果就結束（結束碼 {}）", code_text(status)),
                },
                None,
                CriteriaSaid::default(),
                FormSaid::default(),
            ),
        };
        let outcome = match (outcome, &outage) {
            (Outcome::Broken { reason }, Some(what)) if !outage_wait.is_zero() => Outcome::Broken {
                reason: outage_reason(what, waited, &reason),
            },
            (other, _) => other,
        };
        let outcome = if late {
            chat::note_unheard(outcome)
        } else {
            outcome
        };
        // 補正那一輪沒再交的文字與題目，沿用第一輪的。拿掉它 tests/worker_compare.rs 「第一輪交的沿用」那列會紅。
        // 題目例外：第一輪說要問、重交時改說過或不過，那幾題就不用問了。
        if !matches!(outcome, Outcome::Asking) {
            first_form.questions.clear();
        }
        let sent_now = form.mockups.clone();
        let batch = order.brief.as_ref().map_or(&[][..], |b| &b.batch);
        sort::keep_last(&mut form, &mut first_form, &order, sort_short);
        form.fill_from(std::mem::take(&mut first_form), batch);
        // 改完的畫面兩輪照檔名合：先交桌機、補的時候只交手機也算交齊。上一輪沒收的不帶；同名用新的。
        // 拿掉這段 tests/said_texts.rs 的 `ui_shots_from_both_rounds_count` 會紅。
        if gives_shots && round2 {
            let name = |p: &String| Path::new(p).file_name().map(std::ffi::OsStr::to_owned);
            let old =
                (first_shots.drain(..)).filter(|p| !sent_now.iter().any(|n| name(n) == name(p)));
            form.mockups = old.collect();
            form.mockups.extend(sent_now);
        }
        // 逐條結果也沿用：題目說交過的不用再交，少交剩下的事而補正時多半只補那樣。
        crit.criteria = crit.criteria.or(first_crit.criteria.take());
        crit.check = crit.check.or(first_crit.check.take());
        let mut unread = !problems.is_empty();
        let was = outcome.clone();
        // AI 沒交結果就自己結束、交了讀不懂的、交了結果賴著不走被工人砍：都照樣收（AI 跑過，可能改了檔）。
        let (outcome, ai, check) = wrap_up(
            dir,
            &order,
            &root,
            collector.as_deref(),
            outcome,
            files_said.as_ref(),
            ai,
        );
        // 收不回改動（`wrap_up` 只有這時會換掉結果）：重交了也收不回來，不請它重交。
        let collected = outcome == was;
        if !collected {
            problems.clear();
        }
        // 只為了提交編號才多問的那一輪沒交好：用第一輪那份，不能因為多問一句把本來過的弄停。
        // 收不回改動、AI 改口說不過或要問你的，照它說的走；那一輪讀到你新說的話也不換回：換了那句就沒人照做。拿掉這段 tests/worker_criteria.rs 的
        // `a_failed_rewrite_falls_back_to_the_first_answer` 會紅。
        let (outcome, check) = match fine.take() {
            Some(f)
                if outcome == was
                    && lock(&chat).heard_count() == f.heard
                    && worse(&f, &outcome, &crit, &check) =>
            {
                problems.clear();
                unread = false;
                let what = "改寫完成條件那一輪沒交好，用改寫之前那份".to_string();
                lock(&seen).said.again.push(what);
                (files_said, crit, form) = (f.files_said, f.crit, f.form);
                // 那一輪可能又動了檔：拿第一輪的清單再對一次現在的改動，不沿用第一輪對的結果。
                let (said, ai) = (files_said.as_ref(), String::new());
                let collector = collector.as_deref();
                let (o, _, c) = wrap_up(dir, &order, &root, collector, f.outcome, said, ai);
                (o, c)
            }
            _ => (outcome, check),
        };
        // 逐條判的格子說過時，抄的完成條件要跟派工單帶的原文一樣（`quote.rs`）。
        let quote = quote_gaps(&order, &outcome, &crit);
        // 交接：程式查過、算達到的那幾條換成程式那份證據。每一輪都重換（補正時 AI 可能改判）；要在查證據與
        // `gave::check` 之前，不然會先為了它們請 AI 補。拿掉 tests/worker_criteria.rs 的 `the_handover_keeps_what_the_program_answered` 會紅。
        let carried = proof::carry(&order, &mut crit);
        if !carried.is_empty() {
            let which: Vec<String> = carried.iter().map(|k| (k + 1).to_string()).collect();
            let what = format!("完成條件第 {} 條用程式查到的檢查結果", which.join("、"));
            let again = &mut lock(&seen).said.again;
            if !again.contains(&what) {
                again.push(what);
            }
        }
        // 證據是空的、說跑過卻沒跑過、標記站不住（`proof.rs`）。不能再請 AI 補時當場改成看不出來。
        let proof = proof_gaps(&order, &outcome, &crit, &carried, guarding.as_deref());
        if round2 || session.is_none() {
            let changed = proof::settle(&order, &mut crit, &mut form, &proof);
            lock(&seen).said.again.extend(changed);
        }
        // 交的完成條件把提交編號寫死了：別件先合進主分支就判不出來。只請 AI 改一次，改完還有照收（編號可能本來就是要講的）。
        let pinned = pinned_ids(&order, &outcome, &crit);
        // 從「避免再犯」開成的工作，完成條件一定要有的那幾條少了哪幾條。補過還沒有就停下（下面換掉結果）。
        let missing = missing_must(&order, &outcome, &crit);
        // 使用者說過的話還有哪幾句沒分好。
        let unsorted = match outcome {
            Outcome::Passed { .. } => sort::gaps(&order, &form),
            // 結果表讀不懂的那次也查：只叫它整張重交的話，它不知道還漏了哪幾句，而補正只有這一輪。
            _ if !problems.is_empty() => sort::gaps(&order, &form),
            _ => Vec::new(),
        };
        // 談定的事交代得對不對（`settle.rs`）：只有說過的才查，分類有錯時它只先判不靠分類的。
        let unsettled = match outcome {
            Outcome::Passed { .. } => settle::gaps(&order, &form),
            _ => Vec::new(),
        };
        // 這一格要交的文字、短句、示意圖少了哪幾樣（`gave.rs`）。
        let work = order.ai.cwd.as_deref().unwrap_or(dir);
        let mut gave = gave::check(&order, &outcome, &form, &crit, work, &retaken);
        // 討論、量測、寫文件補過還沒答好以後怎麼防：照收結論，結束後在背景補答（`prevent::let_through`）。
        if prevent::let_through(&order, &mut gave, round2 || session.is_none()) {
            step(dir, prevent::LET_THROUGH);
        }
        for note in &gave.notes {
            step(dir, note);
        }
        // 寫不進暫存處（磁碟滿、權限）：不請 AI 補，直接算沒做完（下面換掉結果）。
        // 第一輪讀不懂、對不上（改檔清單或抄的原文）或少交、AI 報過對話編號：接回同一段對話補正一輪。拿掉這段 tests/worker_compare.rs、tests/worker_criteria.rs 補正那幾列會紅。
        if !round2
            && gave.broken.is_none()
            && (check.verdict == Verdict::Gaps
                || !quote.is_empty()
                || !proof.is_empty()
                || !gave.short.is_empty()
                || !missing.is_empty()
                || !pinned.is_empty()
                || !unsorted.is_empty()
                || !unsettled.is_empty()
                || !problems.is_empty())
            && let Some(id) = &session
        {
            if !problems.is_empty() {
                let what = format!("結果讀不懂，請 AI 重交：{}", problems.join("；"));
                lock(&seen).said.again.push(what);
            }
            if !pinned.is_empty() {
                let what = format!("完成條件寫了提交編號，請 AI 改寫：{}", pinned.join("；"));
                lock(&seen).said.again.push(what);
            }
            if !proof.is_empty() {
                let what = format!("請 AI 補證據：{}", proof::say(&proof).join("；"));
                lock(&seen).said.again.push(what);
            }
            if !unsorted.is_empty() {
                let what: Vec<&str> = unsorted.iter().map(|g| g.say.as_str()).collect();
                let what = format!("使用者說過的話沒分好，請 AI 補：{}", what.join("；"));
                lock(&seen).said.again.push(what);
            }
            if !unsettled.is_empty() {
                let what = format!("談定的事交代得不對，請 AI 改：{}", unsettled.join("；"));
                lock(&seen).said.again.push(what);
            }
            let heard = lock(&chat).heard_count();
            let mut text = fix_prompt(
                &check,
                &quote,
                &proof,
                &gave,
                (&pinned, &missing),
                &problems,
            );
            text.push_str(&sort_prompt(&unsorted, &order));
            text.push_str(&settle::prompt(&unsettled));
            running = match resume(id, &text, None) {
                Ok(running) => running,
                Err(NotResumed::Start(why)) => {
                    beats.stop();
                    let why = format!("補正時 AI 起不來：{why}");
                    let mut said = lock(&seen).said.clone();
                    said.files_said = files_said;
                    said.files_check = Some(check);
                    said.criteria = crit;
                    said.form = form;
                    return deliver(
                        dir,
                        Some(&order),
                        &keeper,
                        Outcome::Broken { reason: why },
                        &ai,
                        session.as_deref(),
                        started,
                        said,
                    );
                }
                Err(NotResumed::Unconfirmed(why)) => {
                    beats.stop();
                    return unconfirmed(dir, &order, &keeper, &seen, &why, started);
                }
            };
            round2 = true;
            sort_short = !unsorted.is_empty();
            retaken.clone_from(&gave.same_as_drawn);
            if check.verdict != Verdict::Gaps
                && quote.is_empty()
                // 防禦，沒有測試守：交條件的格子現在不逐條判，兩種毛病不會一起出現。
                && proof.is_empty()
                && gave.short.is_empty()
                && missing.is_empty()
                && unsorted.is_empty()
                && unsettled.is_empty()
                && problems.is_empty()
                && problem(crit.criteria.as_deref().unwrap_or_default()).is_none()
            {
                fine = Some(Round {
                    outcome,
                    files_said,
                    check: check.clone(),
                    crit: crit.clone(),
                    form: form.clone(),
                    heard,
                });
            }
            // 第一輪有對清單（對上或對不上）就記著：補正那一輪的清單照同一套規矩判（`settle`），
            // 只為抄錯補正、補正那輪清單反而對不上或沒交，一樣算沒做完。沒對清單的格子兩輪都不對。
            if check.verdict != Verdict::NotChecked {
                first = Some(check);
            }
            first_quote = quote;
            first_form = form;
            first_shots = gave.shots;
            first_crit = crit;
            continue;
        }
        // 最後還是讀不懂：清單與逐條結果不寫進結果檔。寫了的話 `claude-check` 第 10、11 項會當成 AI 有交好、只是列錯抄錯。
        if unread {
            files_said = None;
            crit = CriteriaSaid::default();
        }
        let (outcome, check) = settle(outcome, check, first, round2);
        // 抄的原文還是不同（補正過、或接不回對話沒法補正）：算沒做完，原因逐條寫。
        let outcome = match outcome {
            Outcome::Passed { .. } if !quote.is_empty() => {
                let how = if round2 {
                    "補正後還是"
                } else {
                    "AI 沒報對話編號、沒法補正，"
                };
                let reason = format!(
                    "{how}抄的完成條件跟原文不同（{} 處）：{}",
                    quote.len(),
                    quote.join("；")
                );
                Outcome::Broken { reason }
            }
            other => other,
        };
        // 使用者說過的話還有沒分的：算沒做完、停在這一格。算不過會退回實作，把沒錯的程式重做一輪。
        let outcome = match outcome {
            Outcome::Passed { .. } if !unsorted.is_empty() => Outcome::Broken {
                reason: sort::still_short(&unsorted, &order, round2),
            },
            // 談定的事交代得不對：同上，停在這一格。
            Outcome::Passed { .. } if !unsettled.is_empty() => Outcome::Broken {
                reason: settle::still_wrong(&unsettled, &order, round2),
            },
            other => other,
        };
        // 給使用者看的檔與示意圖寫不進暫存處：停下等人（磁碟滿、權限不對，再叫 AI 也一樣）。
        let outcome = match (outcome, &gave.broken) {
            (Outcome::Passed { .. }, Some(why)) => Outcome::Broken {
                reason: format!("AI 交的檔放不進暫存處：{why}"),
            },
            (other, _) => other,
        };
        // 還是少交：算不過（照步驟表的 `on_fail` 走；沒寫就停下等你），原因寫少了哪幾樣。排在前面兩種後面：
        // 那兩種是「交的東西對不起來」，要人看，不該再叫 AI 重寫一次。
        let outcome = match outcome {
            // 少的是改完的畫面：停在這一格等你，〔重試〕只重拍。算不過會退回實作，把沒壞的程式重做一輪。
            Outcome::Passed { .. } if gives_shots && !gave.short.is_empty() => Outcome::Broken {
                reason: no_shots_say(&gave, files_said.as_ref()),
            },
            Outcome::Passed { .. } if !gave.short.is_empty() => Outcome::Failed {
                reason: format!(
                    "{}少了：{}",
                    if round2 {
                        "請 AI 補過一次還是"
                    } else {
                        "AI 沒報對話編號、沒法請它補，"
                    },
                    gave.short_text()
                ),
            },
            other => other,
        };
        // 一定要有的完成條件還是少：停下等人，不讓它帶著少一條的往下走，做完才發現證明不了擋得住。
        let outcome = match outcome {
            Outcome::Passed { .. } if !missing.is_empty() => Outcome::Broken {
                reason: format!(
                    "{}完成條件少了一定要有的這條：{}",
                    if round2 {
                        "請 AI 補過一次，"
                    } else {
                        "AI 沒報對話編號、沒法請它補，"
                    },
                    missing.join("；")
                ),
            },
            other => other,
        };
        // 沒取回的格子摘要跟改前一樣，不多一句（tests/worker_collect.rs 第 11 列守）。
        let ai = match collector {
            Some(_) => format!("{ai}、{}", check.why),
            None => ai,
        };
        let ai = match &guarding {
            Some(g) => format!("{ai}、{}", g.counts()),
            None => ai,
        };
        let mut said = lock(&seen).said.clone();
        said.files_said = files_said;
        said.files_check = Some(check);
        said.unreadable = unread && collected;
        said.criteria = crit;
        said.form = form;
        if gave.short.is_empty() && gave.broken.is_none() {
            said.mockups = gave.mockups;
            said.to_user = gave.to_user;
            said.prevent = gave.prevent;
        }
        said.criteria_version = order
            .criteria
            .as_ref()
            .filter(|_| order.checks_criteria)
            .map(|c| c.version);
        said.quote_first_gaps = first_quote;
        // 說明卡不合格就請 AI 改（`polish.rs`）：成果已經存在 `said`，這裡只會換掉說明卡、多記一句、更新額度數字。
        if let (Outcome::Passed { .. }, id) = (&outcome, session.as_deref()) {
            let mut asked = false;
            let note = polish::card(&order, id.is_some(), &mut said.form.summary.card, |text| {
                asked = true;
                step(dir, "請 AI 改說明卡");
                lock(&seen).quiet = true;
                let wait = (order.card_wait_ms).map_or(polish::WAIT, Duration::from_millis);
                let until = Instant::now() + wait;
                let again = resume(id.unwrap_or_default(), text, Some(until));
                let reply = card_reply(again, &seen, &alive, limit, until, launcher.as_ref());
                alive.store(false, Ordering::SeqCst);
                reply
            });
            said.again.extend(note);
            // 舊的數字蓋回去，下一格會白起一個 AI 再撞一次額度。
            if asked {
                let now = lock(&seen).said.clone();
                said.quota = now.hit.or(now.quota);
            }
        }
        // 收回 → 停回報 → 寫結果，順序不能換（理由見 `wrap_up`）。
        beats.stop();
        return deliver(
            dir,
            Some(&order),
            &keeper,
            outcome,
            &ai,
            session.as_deref(),
            started,
            said,
        );
    }
}

/// 等請它改說明卡的那個 AI 結束，看它交了什麼、還能不能再問。
fn card_reply(
    again: Result<Running, NotResumed>,
    seen: &Mutex<Seen>,
    alive: &AtomicBool,
    limit: Duration,
    until: Instant,
    launcher: &dyn Launcher,
) -> polish::Reply {
    let stopped = |why: String| polish::Reply {
        card: None,
        stop: Some(why),
    };
    let running = match again {
        Ok(running) => running,
        Err(NotResumed::Start(why)) => return stopped(format!("AI 起不來：{why}")),
        Err(NotResumed::Unconfirmed(why)) => {
            return stopped(format!("AI 沒確認會先問控制程式：{why}"));
        }
    };
    let (status, gave_up) = running.wait(seen, alive, limit, Some(until));
    let mut seen = lock(seen);
    let (card, failed) = match seen.result.take().or(seen.uncounted.take()) {
        Some(Line::Result(outcome, _, _, form)) => {
            let failed = matches!(outcome, Outcome::Failed { .. });
            (form.summary.card, failed)
        }
        Some(Line::BadResult(bad)) => (bad.form.summary.card, false),
        _ => (None, false),
    };
    let killed = !gave_up && status.is_ok_and(|s| launcher.killed(s));
    let stop = if seen.said.hit.is_some() {
        Some("撞額度")
    } else if seen.model_off.is_some() {
        Some("模型判斷沒開著")
    } else if gave_up && Instant::now() >= until {
        Some("超過時間")
    } else if killed {
        Some("AI 被砍掉")
    } else if failed {
        Some("AI 改口說不過")
    } else if card.is_none() {
        Some("AI 沒交說明卡")
    } else {
        None
    };
    polish::Reply {
        card,
        stop: stop.map(str::to_string),
    }
}

/// 起好的一個 AI：送題目、等它結束。第一輪與補正那一輪都用這一套。
struct Running {
    child: Child,
    pub(super) slot: Arc<Mutex<StdinSlot>>,
    drained: Receiver<()>,
}

/// 接回同一段對話時為什麼沒接成。
enum NotResumed {
    /// AI 起不來。
    Start(String),
    /// 起來了、沒確認「會先問」（見 `Running::confirm`）。
    Unconfirmed(String),
}

/// 「讀輸出」那條執行緒要帶走的共用狀態。
struct Ends<'a> {
    seen: &'a Arc<Mutex<Seen>>,
    chat: &'a Arc<Mutex<Chat>>,
    guard: Option<&'a Arc<Guarding>>,
}

/// AI 沒確認「會先問」：寫沒做完（停下等人，不退回），原因寫清楚。
fn unconfirmed(
    dir: &Path,
    order: &Order,
    keeper: &Keeper,
    seen: &Mutex<Seen>,
    why: &str,
    started: Instant,
) -> u8 {
    step(dir, "AI 沒確認會先問控制程式、收掉 AI");
    let (session, said) = {
        let seen = lock(seen);
        (seen.session.clone(), seen.said.clone())
    };
    deliver(
        dir,
        Some(order),
        keeper,
        Outcome::Broken {
            reason: format!("Claude Code 沒確認會先問控制程式（{why}）"),
        },
        "AI 沒拿到題目",
        session.as_deref(),
        started,
        said,
    )
}

/// 起 AI、開「讀輸出」那條執行緒（題目還沒送：第一輪要先開回報再送）。
fn start_ai(
    dir: &Path,
    order: &Order,
    launcher: &Arc<dyn Launcher>,
    talk: &Talk,
    root: &Path,
    ends: &Ends,
) -> Result<Running, String> {
    let (seen, chat) = (ends.seen, ends.chat);
    let mut child = spawn_ai(dir, order, launcher.as_ref(), talk)?;
    let slot = Arc::new(Mutex::new(StdinSlot::default()));
    // 先開讀輸出再送題目：題目很長時，AI 一邊讀題目一邊印東西也不會互等。
    let (drained_tx, drained_rx) = mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        let (seen, slot, launcher) = (Arc::clone(seen), Arc::clone(&slot), Arc::clone(launcher));
        let chat = Arc::clone(chat);
        let guarding = ends.guard.map(Arc::clone);
        let log = TalkLog {
            dir: dir.to_path_buf(),
            root: root.to_path_buf(),
            job: order.job,
            name: order.conversation.clone(),
            given: match talk {
                Talk::New(id) | Talk::Resume(id) => id.clone(),
            },
        };
        thread::spawn(move || {
            let to = Shared {
                seen: &seen,
                slot: &slot,
                chat: &chat,
                guard: guarding.as_deref(),
            };
            read_output(stdout, launcher.as_ref(), &log, &to, &drained_tx)
        });
    }
    Ok(Running {
        child,
        slot,
        drained: drained_rx,
    })
}

impl Running {
    /// 派工單帶 `guard` 時：送註冊那一行、等 AI 確認「每個動作會先問」。沒確認（不支援、回錯、時限內沒回、AI 先結束）：
    /// 砍掉 AI、等它結束，回原因（呼叫的一方寫沒做完）。不帶 `guard` 什麼都不做。
    /// 拿掉這一步 tests/worker_guard.rs 的「沒確認不送題目」那幾列紅。
    fn confirm(
        &mut self,
        launcher: &dyn Launcher,
        order: &Order,
        seen: &Mutex<Seen>,
        until: Option<Instant>,
    ) -> Result<(), String> {
        let Some(hello) = launcher.hello(order) else {
            return Ok(());
        };
        lock(seen).hello = None;
        let limit = (order.ai.guard.as_ref())
            .and_then(|g| g.hello_limit_ms)
            .map_or(HELLO_LIMIT, Duration::from_millis);
        let wrote = match self.child.stdin.as_mut() {
            Some(stdin) => stdin
                .write_all(format!("{hello}\n").as_bytes())
                .and_then(|()| stdin.flush())
                .map_err(|e| format!("註冊那一行寫不進去：{e}")),
            None => Err("AI 的輸入已經不在".to_string()),
        };
        let got = wrote.and_then(|()| {
            let from = Instant::now();
            let deadline = until.map_or(from + limit, |u| u.min(from + limit));
            loop {
                if let Some(r) = lock(seen).hello.clone() {
                    return r;
                }
                if !matches!(self.child.try_wait(), Ok(None)) {
                    return Err("AI 沒回就結束了".to_string());
                }
                if Instant::now() >= deadline {
                    // 那一格的時限可能比 `limit` 先到，所以寫實際等的。
                    return Err(format!("等了 {:.1} 秒沒回", from.elapsed().as_secs_f64()));
                }
                thread::sleep(SLOT_POLL);
            }
        });
        if got.is_err() {
            let _ = self.child.kill();
            let _ = self.child.wait();
            lock(&self.slot).closed = true;
        }
        got
    }

    /// 題目在另一條執行緒寫：AI 不讀題目就交結果時，寫超過管道容量的題目會卡住，卡在這裡就到不了等待上限
    /// （tests/worker_launch.rs 第 16 列守）。AI 結束後寫入會出錯、那條執行緒自己結束。
    /// 先確認「每個動作會先問」（`confirm`，派工單沒帶 `guard` 時什麼都不做）才送：確認與送題目放在同一個函式，
    /// 兩輪（第一輪、補正那一輪）都不會漏。沒確認回原因、題目不送。拿掉確認 tests/worker_guard.rs 補正那一輪那列紅。
    fn send(
        &mut self,
        launcher: &dyn Launcher,
        order: &Order,
        seen: &Mutex<Seen>,
        text: &str,
        id: &str,
        until: Option<Instant>,
    ) -> Result<(), String> {
        self.confirm(launcher, order, seen, until)?;
        if let Some(stdin) = self.child.stdin.take() {
            let (line, slot) = (launcher.prompt_line(text, id), Arc::clone(&self.slot));
            thread::spawn(move || send_prompt(stdin, &line, &slot));
        }
        Ok(())
    }

    /// 等 AI 結束（`wait_ai`），把回報的「AI 在不在」設成不在，收掉輸入，等「讀輸出」讀完（最多 `DRAIN_GRACE`）。
    fn wait(
        mut self,
        seen: &Mutex<Seen>,
        alive: &AtomicBool,
        limit: Duration,
        until: Option<Instant>,
    ) -> (std::io::Result<ExitStatus>, bool) {
        let waited = wait_ai(&mut self.child, seen, limit, until);
        alive.store(false, Ordering::SeqCst);
        // AI 沒交結果就自己結束時，輸入還在這裡，跟著收掉；記成關了，送話執行緒之後到的話就不送（留給下一次叫 AI）。
        {
            let mut slot = lock(&self.slot);
            slot.closed = true;
            drop(slot.stdin.take());
        }
        // 被訊號砍掉的也照樣等：交了結果之後才被砍的，要讀到那筆結果行才分得出「先看被砍」這條規則有沒有守住（第 12b 列）。
        let _ = self.drained.recv_timeout(DRAIN_GRACE);
        waited
    }
}

/// 「回報」那條執行緒與叫它停的線。
struct Beats {
    stop: Sender<()>,
    thread: JoinHandle<()>,
}

impl Beats {
    /// 叫回報停、等它真的停：之後不會再寫回報。
    fn stop(self) {
        let _ = self.stop.send(());
        let _ = self.thread.join();
    }
}

/// AI 跑過之後的收回與對照：先收回改動（這段期間照常回報，不然收很久時控制程式會當工人卡住），再拿 AI 交的清單對。
/// 停回報、寫結果由呼叫的一方做（`main`），順序是收回 → 停回報 → 寫結果。收不回來：結果改成沒做完，AI 交的是過或不過都一樣。
/// 所以派工單寫了要取回的格子，「有結果檔、而且不是沒做完」就代表改動已經收好。
/// 先寫結果再收，tests/worker_collect.rs 第 6 列會紅；先停回報再收，第 12 列會紅。
/// 回：結果、摘要裡 AI 那一段、對照。
fn wrap_up(
    dir: &Path,
    order: &Order,
    root: &Path,
    collector: Option<&dyn Collector>,
    outcome: Outcome,
    said: Option<&FilesSaid>,
    ai: String,
) -> (Outcome, String, FilesCheck) {
    match collector.map(|c| c.after(order, root, dir)) {
        None => (
            outcome,
            ai,
            FilesCheck::not_checked("這一格沒有取回改動，沒對改檔清單"),
        ),
        Some(Ok(mut got)) => {
            // AI 列了被 .gitignore 略過的檔：先查出來，對照時寫帶不走（只有用 git 取回時查得到）。
            if let (Some(c), Some(said)) = (collector, said) {
                let roots = [got.ai_dir.as_path(), got.ai_dir_given.as_path()];
                let paths: Vec<String> = (said.files.iter())
                    .filter_map(|f| compare::tidy_inside(&f.path, &roots))
                    .collect();
                match c.ignored(order, &paths) {
                    Ok(found) => got.ignored = found.into_iter().collect(),
                    Err(why) => eprintln!("查不到哪些檔被 .gitignore 略過：{why}"),
                }
            }
            let check = compare::judge(&outcome, said, order.check_files, &got);
            (outcome, format!("{ai}、{}", counts_text(got.counts)), check)
        }
        // 收不回來時摘要也寫一句：從系統的紀錄查「為什麼這格沒做完」時看得出是收回失敗（原因全文在結果檔）。
        Some(Err(why)) => (
            not_collected(outcome, &why),
            format!("{ai}、改動收不回來"),
            FilesCheck::not_checked("改動收不回來，沒對改檔清單"),
        ),
    }
}

/// 最後一輪的結果與對照，換成要寫進結果檔的。`first` 是補正過時第一輪的對照。
/// 對不上一律算沒做完、停下等人（不走步驟表的「不過」：那會退回表裡指定的格子，常常不是列錯的這一格）。
fn settle(
    outcome: Outcome,
    mut check: FilesCheck,
    first: Option<FilesCheck>,
    round2: bool,
) -> (Outcome, FilesCheck) {
    let Some(first) = first else {
        if check.verdict == Verdict::Gaps {
            // 沒補正過：AI 沒報對話編號（接不回對話）。補正過：第一輪沒交清單、為別的原因補正，這一輪交的才對不上。
            let extra = if round2 {
                ""
            } else {
                "，AI 沒報對話編號、沒法補正"
            };
            let reason = gaps_reason(&check, extra);
            return (Outcome::Broken { reason }, check);
        }
        return (outcome, check);
    };
    check.rounds = 2;
    check.first_gaps = first.gaps;
    if !matches!(outcome, Outcome::Passed { .. }) {
        // 補正那一輪說不過、沒做完：照它說的走（不過照步驟表走），對照記成沒對。
        return (outcome, check);
    }
    match check.verdict {
        // 第一輪就對上（只為抄錯補正）時照這一輪的說法，不說成「補正後才對上」。
        Verdict::Matched if first.verdict == Verdict::Matched => (outcome, check),
        Verdict::Matched => {
            check.why = "補正後改檔清單對上了".to_string();
            (outcome, check)
        }
        Verdict::Gaps => {
            let reason = gaps_reason(&check, "");
            (Outcome::Broken { reason }, check)
        }
        Verdict::NotChecked => {
            check.why = "補正那一輪 AI 說過了，但沒交改檔清單".to_string();
            let reason = check.why.clone();
            (Outcome::Broken { reason }, check)
        }
    }
}

/// 對不上時結果的原因：一句話接逐條。
fn gaps_reason(check: &FilesCheck, extra: &str) -> String {
    let mut text = format!(
        "AI 說這格過了，但它交的改檔清單跟實際改動對不上（{} 處）{extra}：",
        check.gap_count
    );
    for gap in &check.gaps {
        text.push_str(&format!("\n- {gap}"));
    }
    text
}

/// 連不上伺服器而停下時的原因；`raw` 是 Claude Code 回報的原值，附在後面查問題用。
/// 沒等過（`waited` 是假的）就停下的，是 AI 還沒報對話編號，沒有對話可以接回。
fn outage_reason(what: &str, waited: bool, raw: &str) -> String {
    let how = if waited {
        format!(
            "：隔 {OUTAGE_MIN} 分鐘接著做過一次，還是不行。伺服器好了之後按重試，會接著同一段對話做。"
        )
    } else {
        "，AI 還沒開始就斷了。伺服器好了之後按重試。".to_string()
    };
    format!("連不上 Claude 的伺服器（{what}）{how}\n{raw}")
}

/// 結果表讀不懂時停下的原因開頭那幾個字，只給人看；程式看 `Finish::unreadable`。
const UNREADABLE: &str = "AI 交的結果讀不懂";

/// 結果表讀不懂時停下的原因，逐條寫哪一格。`again` 是已經請它重交過一次；沒重交過就停下的，是沒有對話編號可以接回
/// （`talk` 是假的），或改動收不回來（`not_collected` 接在後面說）。
fn unreadable(problems: &[String], again: bool, talk: bool) -> String {
    let how = match (again, talk) {
        (true, _) => "，請它重交過一次還是不行",
        (false, false) => "，AI 沒報對話編號、沒法請它重交",
        (false, true) => "",
    };
    let mut text = format!("{UNREADABLE}{how}：");
    for p in problems {
        text.push_str(&format!("\n- {p}"));
    }
    text
}

/// 補正那一輪的題目：差在哪逐條，請 AI 補做或照實重交。`problems` 有值是結果表讀不懂：那時別的都沒得比，只請它重交整張。
fn fix_prompt(
    check: &FilesCheck,
    quote: &[String],
    proof: &[proof::Gap],
    gave: &Gave,
    (pinned, missing): (&[String], &[String]),
    problems: &[String],
) -> String {
    let mut text = String::new();
    if !problems.is_empty() {
        text.push_str("你交的結果讀不懂，這一次不算：\n");
        for p in problems {
            text.push_str(&format!("- {p}\n"));
        }
        text.push_str(
            "做過的事不用重做。把整張表重新交一次，每一欄都要填，包括上次填對的；files 要列這一格從開始到現在改過的所有檔，包含你上一輪改的。\n",
        );
        return text;
    }
    if check.verdict == Verdict::Gaps {
        text.push_str(&format!(
            "你說這一格過了，但你交的改檔清單跟實際改動對不上（{} 處）：\n",
            check.gap_count
        ));
        for gap in &check.gaps {
            text.push_str(&format!("- {gap}\n"));
        }
    }
    if !quote.is_empty() {
        text.push_str(&format!(
            "你交的逐條結果 criteria_check 抄的完成條件跟原文不同（{} 處）：\n",
            quote.len()
        ));
        for gap in quote {
            text.push_str(&format!("- {gap}\n"));
        }
        text.push_str("quote 要一字不改抄題目裡那一條，照順序每條一筆。\n");
    }
    if !proof.is_empty() {
        text.push_str("你交的逐條結果 criteria_check，這幾條的證據不能用：\n");
        for gap in proof::say(proof) {
            text.push_str(&format!("- {gap}\n"));
        }
        // 不叫它一律重跑：像 `git push` 這種多半是在講別人跑的，為了補證據去跑反而壞事。
        text.push_str(
            "沒寫證據的，補上你看到什麼；判沒達到或看不出來的，寫為什麼。\n\
             說跑過、紀錄裡沒有的：檢查用的指令現在真的跑一次，照結果重寫；其實是別人跑的、或只是文件裡寫的，\
             改寫成看得出是誰跑的、寫在哪（例如「CI 跑過…」「交接說明寫作者跑過…」），不要為了這個去跑（會改到東西或送出去的指令，例如 git push，一律不要跑）。\n\
             跑不起來就把那條改填 cant_tell，evidence 寫哪個指令、為什麼跑不起來、使用者可以怎麼做；\
             這一格要交剩下的事的話，那條也列成一件。\n\
             criteria_check 每一條都重交，不是只交這幾條。\n",
        );
        if (proof.iter()).any(|g| matches!(g.why, proof::Why::Mark(_))) {
            text.push_str(
                "標了只差檢查結果的：照題目那段把 only_checks 補齊，條件點名的每個指令整段照抄、各交代一次。\n\
                 補不齊、說不出是哪個檢查跑到的，或其實還有別的看不出來：拿掉 only_checks、照填 cant_tell，evidence 寫為什麼。\n",
            );
        }
    }
    if !gave.short.is_empty() {
        text.push_str("你說這一格過了，但這幾樣沒交或不能用：\n");
        for what in &gave.short {
            text.push_str(&format!("- {what}\n"));
        }
        text.push_str("照題目「這一格要交的」補上；已經交過、沒列在上面的不用再交。\n");
        if gave.no_shots.is_some() {
            text.push_str("還是拍不到就不要拿別的圖頂替，did 第一句再寫一次為什麼拍不到。\n");
        }
    }
    if !missing.is_empty() {
        text.push_str("你交的完成條件少了一定要有的這幾條，要一字不差照抄：\n");
        for m in missing {
            text.push_str(&format!("- {m}\n"));
        }
        text.push_str("criteria 每一條都重交；全文裡列完成條件的那段也補上，全文整份重交。\n");
    }
    if !pinned.is_empty() {
        text.push_str(&format!(
            "你交的完成條件寫了提交編號：{}。\n\
             從現在到開工，別件可能先合進主分支，那一顆就不是起點，到時判不出來。\
             拿它當「開工前的版本」來比的，改成講「這件工作的改動」，例如「這件工作的改動只有 README.md 一個檔」。\n\
             criteria 每一條都重交；全文裡同一條也改，全文整份重交。編號本來就是要講的東西（例如要還原那一次修改），照原樣重交。\n",
            pinned.join("；")
        ));
    }
    text.push_str("沒做完的補做，列錯的照實際重交一次結果；files 要列這一格從開始到現在改過的所有檔，包含你上一輪改的。\n");
    text
}

/// 補正那一輪的題目裡，使用者說過的話哪裡沒分好；都分好了是空的。
fn sort_prompt(gaps: &[sort::Gap], order: &Order) -> String {
    if gaps.is_empty() {
        return String::new();
    }
    let all: String = gaps.iter().map(|g| format!("- {}\n", g.say)).collect();
    // 整欄拿掉會沿用上一次那份（`sort::keep_last`），填錯的就收不回來。
    let mut back = if order.to_sort.iter().all(|s| s.optional) {
        "這幾句都可以不分：要整份收回，said_sorted 交空的清單 []，不要整欄拿掉。\n".to_string()
    } else {
        String::new()
    };
    // 去處的 rows 指的是第幾筆：分類重交了，舊的去處不沿用（`sort::keep_last`）。
    if order.brief.as_ref().is_some_and(|b| b.settle.is_some()) {
        back.push_str(
            "重交 said_sorted 時 settled 也整份重交：rows 指的是第幾筆，沒重交的不沿用。\n",
        );
    }
    format!(
        "你交的 said_sorted（使用者說過的話分類）有 {} 處要改：\n{all}\
         照題目「使用者說過、還沒分類的話」那段改好，said_sorted 整份重交：每一筆都要，不是只交這幾句。審查的結果不用重判。\n{back}",
        gaps.len()
    )
}

/// 補過一輪還是少了改完的畫面：給使用者看的原因，接上拍的 AI 怎麼說（拍不到的原因只有它知道）。
/// 少的是別的（給你看的檔放錯）就寫少了什麼。
fn no_shots_say(gave: &Gave, said: Option<&FilesSaid>) -> String {
    let mut text = match &gave.no_shots {
        Some(why) => why.clone(),
        None => format!("少了：{}", gave.short_text()),
    };
    if let Some(did) = said.map(|s| s.did.trim()).filter(|d| !d.is_empty()) {
        text.push_str(&format!("\n拍的 AI 說：{did}"));
    }
    text
}

/// 逐條判的格子說過時，抄的原文跟派工單帶的差在哪；不用判、沒說過回空的。
fn quote_gaps(order: &Order, outcome: &Outcome, crit: &CriteriaSaid) -> Vec<String> {
    match (&order.criteria, order.checks_criteria, outcome) {
        (Some(c), true, Outcome::Passed { .. }) => {
            quote::check_quotes(&c.items, crit.check.as_deref())
        }
        _ => Vec::new(),
    }
}

/// 這一格要不要照鎖住的條件逐條判。
fn judges(order: &Order) -> bool {
    order.checks_criteria && order.criteria.is_some()
}

/// 逐條判的格子說過時，哪幾條的證據站不住（`proof.rs`）。條數跟條件不同的先不查：對不上是哪一條，等它重交。
/// 做到一半重來過的（`interrupted`、`retried`、工人重起）不比有沒有跑過：前面跑過的不在這一份紀錄裡。
fn proof_gaps(
    order: &Order,
    outcome: &Outcome,
    crit: &CriteriaSaid,
    carried: &[usize],
    guarding: Option<&Guarding>,
) -> Vec<proof::Gap> {
    let (Some(items), true, Outcome::Passed { .. }, Some(said)) =
        (&order.criteria, order.checks_criteria, outcome, &crit.check)
    else {
        return Vec::new();
    };
    if said.len() != items.items.len() {
        return Vec::new();
    }
    let whole = !order.interrupted && !order.retried;
    let ran = guarding.filter(|_| whole).and_then(Guarding::ran);
    proof::gaps(
        said,
        proof::Against {
            items: &items.items,
            only_checks: order.only_checks.as_ref(),
            ran: ran.as_deref(),
            skip: carried,
        },
    )
}

/// AI 交的本來就讀不懂、改動又收不回來時接在原因後面的那幾個字，只給人看。這種不算 `Finish::unreadable`。
const ALSO_NOT_COLLECTED: &str = "改動也取不回來";

/// 交條件的格子說過時，派工單寫一定要有的（`must_criteria`）少了哪幾條，逐字比。
fn missing_must(order: &Order, outcome: &Outcome, crit: &CriteriaSaid) -> Vec<String> {
    if !order.gives_criteria || !matches!(outcome, Outcome::Passed { .. }) {
        return Vec::new();
    }
    let said = crit.criteria.as_deref().unwrap_or_default();
    (order.must_criteria.iter())
        .filter(|m| !said.iter().any(|s| same(m, s)))
        .cloned()
        .collect()
}

/// 交條件的格子說過時，哪幾條寫了提交編號（`commit_ids`），一條一句。照抄鎖住那版的不查：那是使用者核准過的字。
/// 一定要有的那幾條也不查：規則裡的字剛好像提交編號時，叫 AI 改掉它就永遠補不齊。
fn pinned_ids(order: &Order, outcome: &Outcome, crit: &CriteriaSaid) -> Vec<String> {
    if !order.gives_criteria || !matches!(outcome, Outcome::Passed { .. }) {
        return Vec::new();
    }
    let kept = |item: &str| {
        let locked = (order.criteria.iter().flat_map(|c| &c.items)).chain(&order.must_criteria);
        locked.into_iter().any(|l| same(l, item))
    };
    (crit.criteria.iter().flatten().enumerate())
        .filter(|(_, item)| !kept(item))
        .filter_map(|(k, item)| {
            let mut ids = commit_ids(item);
            ids.sort_unstable();
            ids.dedup();
            (!ids.is_empty()).then(|| format!("第 {} 條的 {}", k + 1, ids.join("、")))
        })
        .collect()
}

/// 一輪交的整份。
struct Round {
    outcome: Outcome,
    files_said: Option<FilesSaid>,
    check: FilesCheck,
    crit: CriteriaSaid,
    form: FormSaid,
    /// 交的時候讀到你說的幾句話。
    heard: usize,
}

/// 改寫完成條件那一輪比第一輪差、不能用：沒做完、條件不合格或變少、第一輪對過的改檔清單這輪沒交或對不上
/// （可能只是列錯；換回後會拿第一輪的清單再對，真的動了檔照樣停）。
fn worse(first: &Round, outcome: &Outcome, crit: &CriteriaSaid, check: &FilesCheck) -> bool {
    let count = |c: &CriteriaSaid| c.criteria.as_ref().map_or(0, Vec::len);
    match outcome {
        Outcome::Broken { .. } => true,
        Outcome::Passed { .. } => {
            crit.criteria
                .as_deref()
                .is_some_and(|c| problem(c).is_some())
                || count(crit) < count(&first.crit)
                || (check.verdict != Verdict::Matched && first.check.verdict != Verdict::NotChecked)
        }
        _ => false,
    }
}

/// 改動收不回來時結果改成什麼：一律沒做完，原因留著 AI 原本說的。
fn not_collected(outcome: Outcome, why: &str) -> Outcome {
    let reason = match outcome {
        Outcome::Passed { .. } => format!("AI 說過了，但改動取不回來：{why}"),
        Outcome::Failed { reason } => format!("AI 說不過（{reason}），但改動取不回來：{why}"),
        Outcome::Broken { reason } => format!("{reason}；{ALSO_NOT_COLLECTED}：{why}"),
        Outcome::QuotaHit => format!("撞額度；{ALSO_NOT_COLLECTED}：{why}"),
        Outcome::Asking => format!("AI 問了題，但改動取不回來：{why}"),
    };
    Outcome::Broken { reason }
}

/// 摘要裡清單那一段。
fn counts_text(c: Counts) -> String {
    format!(
        "清單 {} 筆（新增 {}、改過 {}、刪掉 {}，掃了 {} 個檔）",
        c.added + c.modified + c.deleted,
        c.added,
        c.modified,
        c.deleted,
        c.scanned
    )
}

/// 這次要開新對話還是接回。派工單有對話名字、紀錄檔記過它 → 接回；其餘開新的。
/// 派工單沒有對話名字（手寫的）：每次開新的、不讀紀錄檔。
/// 紀錄檔讀不懂不起 AI（回錯）：當成沒記過的話，會默默開一段不記得前面的新對話。
fn talk_for(root: &Path, order: &Order) -> Result<Talk, String> {
    if let Some(name) = &order.conversation {
        let talks = read_talks(root, order.job).map_err(|e| format!("對話紀錄讀不懂：{e}"))?;
        if let Some(id) = talks.get(name) {
            return Ok(Talk::Resume(id.clone()));
        }
    }
    new_talk_id()
        .map(Talk::New)
        .map_err(|e| format!("產不出對話編號：{e}"))
}

/// 起 AI：指令由那一種 AI 自己組（`Launcher::argv`，含對話編號）；工作資料夾是派工單的 `ai.cwd`，
/// 沒寫（舊版控制程式寫的、測試手寫的）用執行資料夾。
/// 錯誤輸出接在執行資料夾的 `ai-stderr.log` 後面，同一次執行的工人被重起時不蓋掉前一次的。
fn spawn_ai(
    dir: &Path,
    order: &Order,
    launcher: &dyn Launcher,
    talk: &Talk,
) -> Result<Child, String> {
    let argv = launcher.argv(order, talk)?;
    let Some((program, args)) = argv.split_first() else {
        return Err("指令是空的".to_string());
    };
    let stderr = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(STDERR_FILE))
        .map_err(|e| format!("開不了 {STDERR_FILE}：{e}"))?;
    let mut cmd = ai_command(dir, order, program);
    // 拿掉這一關 tests/decoy_login.rs 停下那幾支紅。
    if order.ai.kind == AiKind::ClaudeCode {
        decoy::ready(&cmd)?;
    }
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(stderr))
        .spawn()
        .map_err(|e| format!("{program}：{e}"))
}

/// AI 的資料夾與環境（起 AI 與讀帳號都用這一份，讀到的帳號才是 AI 會用的那個）。
/// 先拿掉、再加、最後才是工人自己設的：同名時加的蓋過拿掉的，派工單蓋不掉工作與執行編號、也蓋不掉雲端登入那幾個
/// （拿掉 `no_cloud` tests/decoy_login.rs 的 `cloud_logins_point_nowhere` 會紅）。
/// 拿掉這個迴圈 tests/worker_launch.rs 第 8 列與 tests/worker_systemd.rs 另開那支會紅。
fn ai_command(dir: &Path, order: &Order, program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.current_dir(order.ai.cwd.as_deref().unwrap_or(dir));
    for name in &order.ai.env_remove {
        cmd.env_remove(name);
    }
    cmd.envs(&order.ai.env)
        .env("FOREMAN_JOB", order.job.to_string())
        .env("FOREMAN_RUN", order.run.to_string());
    decoy::no_cloud(&mut cmd, dir);
    cmd
}

/// 起 AI 前讀這次用哪個帳號。讀不到在錯誤輸出印一行原因、回 `None`，不擋 AI 起來；這一種 AI 不讀帳號也回 `None`、不印。
/// 不重試：AI 做事期間還會再讀（`account_switch.rs`），下一次執行也會。
fn read_account(dir: &Path, order: &Order, launcher: &dyn Launcher) -> Option<String> {
    match ask_account(dir, order, launcher)? {
        Ok(account) => Some(account),
        Err(why) => {
            let _ = writeln!(std::io::stderr(), "工人：讀不到這次用的帳號：{why}");
            None
        }
    }
}

/// 讀一次現在登入的帳號（`Launcher::account_argv`／`account_from`）。這一種 AI 不讀帳號回 `None`；
/// 讀不到（起不來、`WORKER_ACCOUNT_LIMIT` 內沒結束、印的讀不出帳號）回原因。
pub(super) fn ask_account(
    dir: &Path,
    order: &Order,
    launcher: &dyn Launcher,
) -> Option<Result<String, String>> {
    let argv = launcher.account_argv(&order.ai)?;
    let limit = order
        .account_limit_ms
        .map_or(WORKER_ACCOUNT_LIMIT, Duration::from_millis);
    let Some((program, args)) = argv.split_first() else {
        return Some(Err("指令是空的".to_string()));
    };
    let mut cmd = ai_command(dir, order, program);
    cmd.args(args);
    Some(run_account(cmd, program, limit).and_then(|stdout| {
        launcher
            .account_from(&stdout)
            .ok_or_else(|| format!("印的讀不出帳號（開頭：{}）", head(stdout.trim())))
    }))
}

/// 控制程式讀「現在登入的是哪個帳號」（`gate.rs`）：跟工人起 AI 前讀的同一支指令、同一份環境
/// （`ai` 是派工單會寫的那一段；資料夾用 `cwd`，不帶工作與執行編號）。這一種 AI 不讀帳號、讀不到、印的讀不出帳號都回原因。
pub fn account_now(ai: &Launch, cwd: &Path, limit: Duration) -> Result<String, String> {
    let launcher = pick(ai.kind);
    let argv = launcher
        .account_argv(ai)
        .ok_or_else(|| "這一種 AI 不讀帳號".to_string())?;
    let Some((program, args)) = argv.split_first() else {
        return Err("指令是空的".to_string());
    };
    let mut cmd = Command::new(program);
    cmd.current_dir(ai.cwd.as_deref().unwrap_or(cwd));
    for name in &ai.env_remove {
        cmd.env_remove(name);
    }
    cmd.envs(&ai.env).args(args);
    let stdout = run_account(cmd, program, limit)?;
    launcher
        .account_from(&stdout)
        .ok_or_else(|| format!("印的讀不出帳號（開頭：{}）", head(stdout.trim())))
}

/// 跑讀帳號那串指令、收它印的。輸入接空的、錯誤輸出丟掉；不看結束碼（沒登入時 Claude Code 結束碼 1，照樣印讀得懂的 JSON）。
/// 時限到就砍它這一支、馬上回；印完了、只是還沒結束的照樣算讀到。它自己開的孫程序這裡不收：
/// 工人交給系統起時，工人結束時系統整組收掉。
fn run_account(mut cmd: Command, program: &str, limit: Duration) -> Result<String, String> {
    cmd.stderr(Stdio::null());
    let stdout = match run_limited::run(cmd, None, Some(limit)) {
        Ok(Ran::Done(out)) => Some(out.stdout),
        Ok(Ran::TooLong { stdout, .. }) => stdout,
        Err(e) => return Err(format!("{program} 起不來：{e}")),
    };
    let stdout = stdout.ok_or_else(|| format!("{:.1} 秒內沒印完", limit.as_secs_f64()))?;
    String::from_utf8(stdout).map_err(|e| format!("讀不到它印的：{e}"))
}

/// `foreman-to-user/` 上次在哪一格哪一次進格清過（`j<工作>-base/to-user.json`，只有工人讀寫）。
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Cleared {
    format: u32,
    step: String,
    entry: u32,
}

const CLEARED_FILE: &str = "to-user.json";

/// 起 AI 前：
/// - 派工單有暫存處（設了產出資料夾）時，每一次進格的第一個工人清空 `foreman-to-user/`，免得上一格的舊報告又送一次；
///   同一次進格被重派不清（AI 已經放的還在）。認法是 `CLEARED_FILE` 記的格子與第幾次進格。
/// - 派工單帶了最新一版示意圖：複製進 `foreman-from-user/mockups/`（先清空再放；每個工人都做，開分支換新後也補得回）。
///   來源不在就不放、題目也不提（把派工單的 `mockup` 拿掉再組題目），步驟紀錄記一行，不擋這一格。
///
/// 清不掉、記不下只記一行步驟紀錄：多送一次舊檔不壞事，不為它擋 AI。
/// 只有兩種回錯、這一格不起 AI（整句給人看的原因）：
/// - AI 那份本身是捷徑：什麼都不動，清的、放的都會落在捷徑指去的那個資料夾。
///   `clear_to_user`、`put_from_user` 只看自己那一層是不是捷徑，靠這裡擋上一層；拿掉 tests/job_outputs.rs 會紅。
/// - 要交審查的格子拿不到「這次的改動」。
fn before_ai(dir: &Path, root: &Path, order: &mut Order) -> Result<(), String> {
    let Some(work) = order.ai.cwd.clone() else {
        return Ok(());
    };
    crate::workspace::own_dir(&work)
        .map_err(|why| crate::workspace::linked_note(&why, crate::workspace::NO_AI))?;
    if order.staging.is_some()
        && let Err(why) = clear_to_user(root, order, &work)
    {
        step(dir, &format!("{} 沒清：{why}", super::TO_USER));
    }
    let wanted = order.brief.as_ref().and_then(|b| b.mockup.clone());
    if let Some(m) = wanted
        && let Err(why) = put_from_user(&work, &m.dir, super::outputs::MOCKUPS)
    {
        step(dir, &format!("第 {} 版示意圖沒放進 AI 那份：{why}", m.n));
        if let Some(b) = &mut order.brief {
            b.mockup = None;
        }
    }
    // 這次的改動、前面幾格給使用者看的檔：先刪上一次的（`put_back` 清不到被忽略的資料夾），派工單有才重放；
    // 放不成就拿掉那一項、題目不提，AI 不會拿到上一次留下的舊版。拿掉先刪這步，tests/workspace_flow.rs「審查退回實作」那段會紅。
    if let Err(why) = clear_looks(&work) {
        step(
            dir,
            &format!("{} 裡上一次的改動與檔沒刪掉：{why}", super::FROM_USER),
        );
    }
    // 最近一次拍的改完的畫面：同上，放不成題目就不提。
    let shots = order.brief.as_ref().and_then(|b| b.shots.clone());
    if let Some(s) = shots
        && let Err(why) = put_from_user(&work, &s.dir, super::SHOTS_DIR)
    {
        step(dir, &format!("改完的畫面沒放進 AI 那份：{why}"));
        drop_half(dir, &work, super::SHOTS_DIR);
        if let Some(b) = &mut order.brief {
            b.shots = None;
        }
    }
    let changes = order.brief.as_ref().and_then(|b| b.changes.clone());
    if let Some(c) = changes {
        let put = match order.control.clone() {
            Some(control) => put_changes(&work, &control, &c.main),
            None => Err("派工單沒有控制程式那份".to_string()),
        };
        if let Err(why) = put {
            let why = format!("這次的改動沒放進 AI 那份：{why}");
            step(dir, &why);
            drop_half(dir, &work, super::CHANGES_FILE);
            // 審查的沒有這份就不審：題目會叫它自己下 `git diff`，那裡藏得住改動（`.gitattributes`、NUL）。
            if order.gives.iter().any(|g| g == REVIEW) {
                return Err(format!("{why}。沒有這份不能審，處理好再試"));
            }
            if let Some(b) = &mut order.brief {
                b.changes = None;
            }
        }
    }
    let given = order.brief.as_ref().and_then(|b| b.given.clone());
    if let Some(g) = given {
        let put = put_given(&work, &g.dir);
        if let Err(why) = &put {
            step(dir, &format!("前面幾格給使用者看的檔沒放進 AI 那份：{why}"));
            drop_half(dir, &work, super::GIVEN_DIR);
        }
        if let Some(b) = &mut order.brief {
            b.given = match put {
                Ok(files) if !files.is_empty() => Some(OrderGiven { files, ..g }),
                _ => None,
            };
        }
    }
    Ok(())
}

/// AI 那份的 `foreman-from-user/` 底下某一項的路徑。`foreman-from-user` 本身不是真的資料夾（AI 換成捷徑或檔）時先拿掉它本身，
/// 不跟著捷徑去刪、寫 AI 那份以外的地方；再刪掉那一項舊的。拿掉這段 tests/job_outputs.rs「foreman-from-user 是捷徑」那兩列會紅。
fn from_user_dir(work: &Path, sub: &str) -> Result<PathBuf, String> {
    let top = work.join(super::FROM_USER);
    if std::fs::symlink_metadata(&top).is_ok_and(|m| !m.is_dir()) {
        crate::workspace::remove_tree(&top)?;
    }
    let at = top.join(sub);
    crate::workspace::remove_tree(&at)?;
    Ok(at)
}

/// 刪掉上一次放的「這次的改動」、前面幾格的檔與改完的畫面；一項刪不掉照樣試另一項，錯誤併在一起回。
/// 「一項刪不掉」沒有測試守：`remove_tree` 會先把權限改回來再刪，不用 root 做不出刪不掉的檔，靠審查。
fn clear_looks(work: &Path) -> Result<(), String> {
    let errs: Vec<String> = [super::CHANGES_FILE, super::GIVEN_DIR, super::SHOTS_DIR]
        .into_iter()
        .filter_map(|sub| from_user_dir(work, sub).err())
        .collect();
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs.join("；"))
    }
}

/// 放到一半失敗：拿掉已經放的那一部分（題目不提它，留著只會讓 AI 那份多一份沒人講的檔）；刪不掉記一行。
/// 前面幾格的檔那一處有測試守（tests/job_outputs.rs「讀不了的檔」那支）；改動檔那一處沒有：要讓檔建好之後才寫失敗，
/// 測試造不出來，靠審查。
fn drop_half(dir: &Path, work: &Path, sub: &str) {
    if let Err(why) = from_user_dir(work, sub) {
        step(
            dir,
            &format!("{}/{sub} 放到一半的沒刪掉：{why}", super::FROM_USER),
        );
    }
}

/// 在控制程式那份算這次的改動（`workspace::changes_text`），寫成 AI 那份的 `foreman-from-user/changes.txt`。
fn put_changes(work: &Path, control: &Path, main: &str) -> Result<(), String> {
    let text = crate::workspace::changes_text(control, main)?;
    let at = from_user_dir(work, super::CHANGES_FILE)?;
    write_new(&at, text.as_bytes())
}

/// 把產出資料夾最上層的一般檔（不含資料夾、捷徑、點開頭的）複製進 AI 那份的 `foreman-from-user/outputs/`，回排好序的檔名。
/// 產出資料夾讀不到回錯（舊的已經刪了）。
fn put_given(work: &Path, from: &Path) -> Result<Vec<String>, String> {
    let to = from_user_dir(work, super::GIVEN_DIR)?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("{} 讀不到：{e}", from.display()))?;
    let mut files: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            (!name.starts_with('.')).then(|| (name, e.path()))
        })
        .collect();
    files.sort();
    if files.is_empty() {
        return Ok(Vec::new());
    }
    std::fs::create_dir_all(&to).map_err(|e| format!("建不了 {}：{e}", to.display()))?;
    for (name, path) in &files {
        std::fs::copy(path, to.join(name))
            .map_err(|e| format!("{} 複製不進去：{e}", path.display()))?;
    }
    Ok(files.into_iter().map(|(name, _)| name).collect())
}

/// 寫一個新檔（已經在就失敗，不跟著捷徑寫到別處）；上層資料夾沒有就建。
fn write_new(at: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    if let Some(parent) = at.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("建不了 {}：{e}", parent.display()))?;
    }
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(at)
        .map_err(|e| format!("{} 寫不進去：{e}", at.display()))?;
    f.write_all(bytes)
        .map_err(|e| format!("{} 寫不進去：{e}", at.display()))
}

fn clear_to_user(root: &Path, order: &Order, work: &Path) -> Result<(), String> {
    let base = super::collect::base_dir(root, order.job);
    let now = Cleared {
        format: 1,
        step: order.step_name.clone(),
        entry: order.entry,
    };
    if matches!(super::message::read_json::<Cleared>(&base, CLEARED_FILE, 1), Ok(Some(c)) if c == now)
    {
        return Ok(());
    }
    crate::workspace::remove_tree(&work.join(super::TO_USER))?;
    std::fs::create_dir_all(&base).map_err(|e| format!("建不了 {}：{e}", base.display()))?;
    super::message::write_json(&base, CLEARED_FILE, &now)
        .map_err(|e| format!("寫不進 {}：{e}", base.join(CLEARED_FILE).display()))
}

/// 把 `from` 底下的圖複製進 AI 那份的 `foreman-from-user/<sub>/`（先清空）。`from` 不在或沒有圖回錯。
fn put_from_user(work: &Path, from: &Path, sub: &str) -> Result<(), String> {
    let to = from_user_dir(work, sub)?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("{} 讀不到：{e}", from.display()))?;
    let mut n = 0;
    std::fs::create_dir_all(&to).map_err(|e| format!("建不了 {}：{e}", to.display()))?;
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_file()) {
            std::fs::copy(entry.path(), to.join(entry.file_name()))
                .map_err(|e| format!("{} 複製不進去：{e}", entry.path().display()))?;
            n += 1;
        }
    }
    if n == 0 {
        return Err(format!("{} 裡沒有圖", from.display()));
    }
    Ok(())
}

/// 題目＝提示詞全文，接派工單帶的那幾段（`parts.rs`）；有退回原因時後面接一段「上次被退回的原因：」逐條列，
/// 自動檢查沒過而退回的前面先放沒過的紀錄（`parts::push_ci`）；
/// 上一次被中斷（`interrupted`）時再接一段請 AI 先看做到哪；要對改檔清單（`check_files`）時最後講清楚 files 列哪一段
/// （跟取回比的期間一樣：這一格這一次被派到、第一次開始之前）。
pub fn prompt_text(order: &Order) -> String {
    let mut text = order.prompt.clone();
    parts::push(&mut text, order);
    if !order.feedback.is_empty() {
        parts::push_ci(&mut text, order);
        text.push_str("\n\n上次被退回的原因：\n");
        for reason in &order.feedback {
            text.push_str(&format!("- {reason}\n"));
        }
    }
    if let Some(c) = &order.criteria {
        text.push_str(&format!(
            "\n\n這件工作怎樣算做完（核准時鎖住的第 {} 版，原文）：\n",
            c.version
        ));
        for (k, item) in c.items.iter().enumerate() {
            text.push_str(&format!("{}. {item}\n", k + 1));
        }
    }
    if order.gives_criteria && !order.must_criteria.is_empty() {
        text.push_str("\n\n完成條件一定要有下面這幾條，一字不差照抄，少了會請你補：\n");
        for m in &order.must_criteria {
            text.push_str(&format!("- {m}\n"));
        }
    }
    if order.gives_criteria {
        text.push_str(if order.criteria.is_some() {
            "\n\n交結果時 criteria 要整份交。沒有要改就逐字照抄上面那版；改了會停下來請使用者再核准一次。\n"
        } else {
            "\n\n交結果時在 criteria 逐條寫怎樣算做完，每條一句、看得出達到沒有。\n"
        });
    }
    if order.checks_criteria && order.criteria.is_some() {
        text.push_str(
            "\n\n交結果時 criteria_check 要照順序逐條寫：quote 一字不改抄上面那條、verdict 填 met（達到）／not_met（沒達到）／cant_tell（看不出來）、\
             evidence 寫你看到的證據（指令輸出、檔案位置），不能空白；寫「跑過」的指令要是你這一格真的跑過的。看不出來就填 cant_tell，不要猜；\
             指令跑不起來也填 cant_tell，evidence 寫哪個指令、為什麼跑不起來、使用者可以怎麼做。\n",
        );
        if let Some(only) = &order.only_checks {
            text.push_str(&only_checks_text(only));
        }
    }
    if order.interrupted {
        text.push_str("\n\n這一格上一次做到一半被中斷了。先看哪些已經做完，只補還沒做完的。\n");
    }
    if order.check_files {
        // 同一次進格中間被拿到編輯器改過再交還：他改的也在這次的底之後，files 要列。新的一次進格不加（見 `EditorEdit::this_entry`）。
        let edited =
            (order.brief.as_ref()).is_some_and(|b| b.editor_edits.iter().any(|e| e.this_entry));
        text.push_str(if order.retried && edited {
            "\n\n這一格前面被中斷或出錯重試過，交結果時 files 要包含前面那幾次改的檔，也包含使用者在編輯器改的。\n"
        } else if order.retried {
            "\n\n這一格前面被中斷或出錯重試過，交結果時 files 要包含前面那幾次改的檔。\n"
        } else {
            "\n\n交結果時 files 只列收到這段題目之後你改的檔。\n"
        });
    }
    text
}

/// 「只差檢查結果時怎麼標」那段的標題。
pub const ONLY_CHECKS_TITLE: &str = "## 只差「檢查有沒有過」的完成條件";

/// 只有後面有等檢查那格的審查才有（派工單的 `only_checks`）。站不站得住由 `proof.rs` 照同一套規矩查，改字要一起改。
fn only_checks_text(only: &OnlyChecks) -> String {
    let mut text = format!(
        "\n\n{ONLY_CHECKS_TITLE}\n\
         有一條其餘部分都達到了，只差「檢查有沒有過」（GitHub 的自動檢查，或這台電腦跑的專案登記的檢查，你這一格看不到結果）：\
         verdict 照填 cant_tell，再填 only_checks，結果照樣填「過」。程式會去查現在要合併的那一版，這種不停下來問使用者。\n\
         - rest 寫其餘部分達到的證據；整條只講檢查就寫「沒有其餘部分」。\n\
         - 條件點名的每一個指令都要交代。你自己跑成功的，在 rest 寫「自己跑 `<整段指令>`」與結果，每個指令都各寫一次「自己跑」，不要寫成「自己跑 `甲`、`乙`」。\
         其他的在 runs 寫哪個檢查跑到它：command 整段照抄條件裡那個指令，參數也要一樣；place 填 github（`.github/workflows/` 裡跑的）或 local（專案登記的檢查腳本）；\
         at 寫檔名與那一行。會被條件跳過的步驟不算跑到。\n\
         - 先看檢查腳本或 GitHub 設定會不會照這次改到的檔挑測試。會挑的話，條件點名某個測試、或說整套測試都過，不能只填 github 或 local，因為那個測試這次不一定跑到：\
         你自己跑過，寫在 rest。這次有改到的測試檔例外，它一定會跑。每次固定全跑的專案照上一條。\n\
         - 說不出是哪個檢查跑到的、還有別的看不出來、或跟使用者說的話衝突的，不要填 only_checks。\n"
    );
    text.push_str(&match &only.script {
        Some(script) => format!("這個專案登記的檢查腳本是 {script}。\n"),
        None => "這個專案沒有登記檢查腳本，place 不能填 local。\n".to_string(),
    });
    if only.script_changed {
        text.push_str("這次改了檢查腳本，這台電腦跑的是主分支那版，place 不能填 local。\n");
    }
    if !only.left.is_empty() {
        text.push_str(&format!(
            "這個專案的測試留給 GitHub 跑（{}），這台電腦只查了排版和語法：每個指令的 place 都填 github。\n",
            only.left.join("、")
        ));
    }
    text
}

/// 把題目那一行（已經照那一種 AI 組好）寫進 AI 的輸入，不關：AI 要等輸入關了才會結束，關的時機是看到結果行（見 `StdinSlot`）。
/// 寫不進去（AI 已經結束）不算錯，照樣等它結束、照它交了什麼判。
fn send_prompt(mut stdin: ChildStdin, text: &str, slot: &Mutex<StdinSlot>) {
    let _ = stdin.write_all(format!("{text}\n").as_bytes());
    let _ = stdin.flush();
    let mut slot = lock(slot);
    // 寫題目的期間「讀輸出」已經看到結果行：這裡關。拿掉的話 tests/worker_run.rs 第 18 列逾時。
    if slot.close_requested {
        drop(stdin);
    } else {
        slot.stdin = Some(stdin);
    }
}

/// 「讀輸出」三條執行緒共用的東西。
struct Shared<'a> {
    seen: &'a Mutex<Seen>,
    slot: &'a Mutex<StdinSlot>,
    chat: &'a Mutex<Chat>,
    /// 派工單帶 `guard` 才有。
    guard: Option<&'a Guarding>,
}

/// 「讀輸出」：一行一行讀到結尾，讀到時就記進 `seen`；讀到第一筆算數的結果行就關 AI 的輸入；
/// 讀到第一筆「對話開了」就記對話編號；讀到「讀到了」記進 `heard.json`；AI 說的話接進 `ai-said.jsonl`。
/// 讀完（或讀錯）送一個記號給主執行緒。
fn read_output(
    stdout: ChildStdout,
    launcher: &dyn Launcher,
    log: &TalkLog,
    to: &Shared,
    drained: &Sender<()>,
) {
    let (seen, slot) = (to.seen, to.slot);
    let mut reader = BufReader::new(stdout);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&buf);
        let line = launcher.classify(&text);
        let quiet = lock(seen).quiet;
        let logs = to.guard.filter(|_| !quiet);
        let notes = launcher.notes(&text);
        // 對話開了：AI 印了才記。起 AI 之前就記的話，AI 還沒真的開對話就被砍時，下一次會去接一段不存在的對話
        // （tests/worker_launch.rs 第 3 列守）。只記第一次報的。
        if let Line::Session(id) = &line {
            note_session(log, seen, id);
        }
        match &line {
            Line::Heard(id) => chat::note_heard(to.chat, slot, id),
            // 改說明卡那一輪除了交結果一律不准，AI 試的每個工具都回同一句「不准」：數進去會變成重複，跟說的話一樣不記。
            // 拿掉 tests/card_rounds.rs 改說明卡那輪「回報檔沒有 repeats」那句紅。
            Line::Said { .. } | Line::ToolDone(_) if quiet => {}
            Line::Said { text, doing, calls } => {
                {
                    let mut seen = lock(seen);
                    for c in calls {
                        seen.repeats.call(&c.id, &c.tool, &c.input);
                    }
                }
                chat::note_said(&log.dir, seen, text, doing.as_deref());
            }
            Line::ToolDone(backs) => {
                let at = now_ms();
                let mut seen = lock(seen);
                for b in backs {
                    seen.repeats.back(&b.id, &b.content, at);
                }
            }
            Line::Hello(r) => {
                lock(seen).hello.get_or_insert_with(|| r.clone());
            }
            Line::Ask { id, ask, off } => {
                answer_ask(launcher, slot, to.guard, seen, id, ask, off.as_deref());
            }
            Line::Denied { id, tool, by, why } => {
                if let Some(g) = logs {
                    log_denied_now(g, id, tool, by.clone(), why);
                }
            }
            Line::Unknown { id } => {
                reply(slot, &launcher.error_line(id, UNKNOWN_ASK));
                if let Some(g) = logs {
                    g.log(guard::AskLine {
                        n: 0,
                        at: 0,
                        tool_use_id: String::new(),
                        tool: String::new(),
                        what: String::new(),
                        agent: None,
                        verdict: "deny".to_string(),
                        layer: Some(guard::Layer::List),
                        rule: Some("unknown-ask".to_string()),
                        why: Some(UNKNOWN_ASK.to_string()),
                        by: None,
                    });
                }
            }
            Line::Result(..) | Line::BadResult(_) => {
                if let Some(g) = logs {
                    log_denied(g, launcher.denied(&text));
                }
            }
            _ => {}
        }
        let waiting = to.guard.and_then(|g| g.helpers_after(&line));
        // 還沒有算數的結果行時，這一行是結果行就看算不算。
        let candidate =
            matches!(line, Line::Result(..) | Line::BadResult(_)) && lock(seen).result.is_none();
        // 算數就當場關輸入（讀得懂、讀不懂都算），AI 才會結束。不關的話第 1、8、16 列會逾時。
        // 「送了的話都讀到了」與關輸入在 `slot` 的同一次拿鎖裡判（`chat::counts`）；沒有插話時就是第一筆（第 17 列照舊）。
        // 小幫手還沒回來就交的不算：那份沒有它的結果，它回來後 AI 會再交一次。要先看這個，`chat::counts` 判算數的同時就關輸入。
        // Claude Code 自己報的出錯不受限：小幫手跟著一起斷了，不會再有下一份。
        let broken = matches!(line, Line::Result(Outcome::Broken { .. }, ..));
        let helper_late = waiting.is_some() && !broken;
        let counts = candidate && !helper_late && chat::counts(slot);
        let mut seen = lock(seen);
        seen.doing.helpers(waiting.as_deref());
        // 維持連線不算有在動。當成一般輸出的話 tests/worker_run.rs 第 7 列會紅。
        // 對話開了也不算：那是 AI 起來時固定印的一行，不代表在做事（算的話同一列也會紅）。
        if !matches!(line, Line::KeepAlive | Line::Session(_)) {
            seen.last_output_at = Some(now_ms());
        }
        if counts {
            seen.result = Some(line);
            seen.result_at = Some(Instant::now());
            seen.said.result_line_at = Some(now_ms());
        } else if candidate {
            seen.uncounted = Some(line);
            seen.helper_late = helper_late;
        }
        // 出錯原值只留要拿來判的那一筆的：前一筆不算數的是斷線、AI 後來又交了，就不是斷線。
        if candidate {
            seen.said.ai_error = None;
        }
        for note in notes {
            seen.said.note(note, candidate);
        }
    }
    let _ = drained.send(());
}

/// 派出去的小幫手還沒回來就交、之後沒再交就結束。
const HELPER_LATE: &str = "交結果時派出去的小幫手還沒回來，之後沒再交";

/// 不認得的詢問回的那一句（也記進 `asks.jsonl`）。
const UNKNOWN_ASK: &str = "控制程式不認得這種詢問";

/// 判一次詢問、寫回答、記一行。派工單沒帶 `guard`（不該有詢問）回錯：配上「出錯就擋」就是不准。
fn answer_ask(
    launcher: &dyn Launcher,
    slot: &Mutex<StdinSlot>,
    guarding: Option<&Guarding>,
    seen: &Mutex<Seen>,
    id: &str,
    ask: &guard::Ask,
    off: Option<&str>,
) {
    let Some(g) = guarding else {
        reply(
            slot,
            &launcher.error_line(id, "派工單沒帶先問控制程式的設定"),
        );
        return;
    };
    let quiet = lock(seen).quiet;
    // 模型判斷沒開著：清單以外的動作沒有人判，一律不准並收掉 AI（`wait_ai` 看 `Seen::model_off`）。
    let verdict = match off {
        Some(mode) => {
            let why = guard::model::off_text(mode);
            lock(seen).model_off.get_or_insert_with(|| why.clone());
            guard::Verdict::Deny {
                layer: guard::Layer::List,
                rule: guard::model::OFF_RULE.to_string(),
                why,
            }
        }
        // 排在小幫手前面：這時也不准派。
        None if quiet => only_result(ask),
        // 准的讀檔往下走，照樣過清單。
        None if g.read_only && !reads_or_hands_in(ask) => only_read(),
        None if guard::helpers::mine(ask) => lock(&g.state).helpers.answer(ask),
        None => guard::answer(guard::rules::RULES, ask, &g.ctx),
    };
    let line = guard::AskLine::of(ask, &verdict);
    #[cfg(debug_assertions)]
    if let Some(rule) = match g.fault {
        // 開發建置的故障：故障放在回答這一步（不放判斷那一層），才驗得到 Claude Code 的「出錯就擋」。
        Some(guard::Fault::Error) => {
            reply(slot, &launcher.error_line(id, "故意回錯（開發建置的故障）"));
            Some("fault-error")
        }
        Some(guard::Fault::Silent) => Some("fault-silent"),
        // 這一種在註冊那一步就出錯（`claude.rs` 的 `hello`），真的收到詢問時照常回答。
        Some(guard::Fault::NoHello) | None => None,
    } {
        let mut line = line;
        line.verdict = "deny".to_string();
        line.layer = Some(guard::Layer::List);
        line.rule = Some(rule.to_string());
        line.why = Some("開發建置的故障".to_string());
        if !quiet {
            g.log(line);
        }
        return;
    }
    if reply(slot, &launcher.answer_line(id, &verdict)) {
        if matches!(verdict, guard::Verdict::Pass) {
            g.keep(ask);
        }
    } else {
        let _ = writeln!(
            std::io::stderr(),
            "工人：詢問 {id} 沒回成（AI 的輸入關了或一直被占著），由 AI 那邊逾時擋"
        );
    }
    if !quiet {
        g.log(line);
    }
}

/// 請 AI 改說明卡時（`Seen::quiet`）：只准主 AI 交結果。這一格的改動已經收好、對過，再改到檔就對不上了。
fn only_result(ask: &guard::Ask) -> guard::Verdict {
    if ask.tool == guard::RESULT_TOOL && ask.agent.is_none() {
        return guard::Verdict::Pass;
    }
    guard::Verdict::Deny {
        layer: guard::Layer::List,
        rule: "card-only".to_string(),
        why: "現在只改說明卡，不做別的動作；直接交結果".to_string(),
    }
}

/// 只准讀檔時准的兩種動作。
fn reads_or_hands_in(ask: &guard::Ask) -> bool {
    ask.agent.is_none() && (ask.tool == "Read" || ask.tool == guard::RESULT_TOOL)
}

/// 只准讀檔（`GuardSpec::read_only`）時，其他動作一律不准：Claude Code 哪一版多給了工具也做不成。
fn only_read() -> guard::Verdict {
    guard::Verdict::Deny {
        layer: guard::Layer::List,
        rule: "read-only".to_string(),
        why: "這次只准讀目前資料夾裡的檔，不下指令、不改檔；讀完直接交結果".to_string(),
    }
}

/// 我們放行之後 AI 那邊當場擋下：同一個編號再寫一行 `deny`，標是它的哪一層擋的。指令照放行那行抄；沒有放行過的只寫工具名。
/// 當場記、不等結果行：結果行沒寫是誰擋的，而讀的一方對同一個編號只看第一筆擋下，事後補不進去。
fn log_denied_now(g: &Guarding, id: &str, tool: &str, by: Option<String>, why: &str) {
    let passed = {
        let mut st = lock(&g.state);
        // 沒帶編號的分不出是不是同一次，寧可多記。
        if !id.is_empty() && st.logged.contains(id) {
            return;
        }
        st.passed.remove(id)
    };
    let mut line = passed.unwrap_or_else(|| {
        let ask = guard::Ask {
            tool: tool.to_string(),
            input: serde_json::Value::Null,
            agent: None,
            cwd: PathBuf::new(),
            tool_use_id: id.to_string(),
        };
        guard::AskLine::of(&ask, &guard::Verdict::Pass)
    });
    line.verdict = "deny".to_string();
    line.layer = Some(guard::Layer::ClaudeCode);
    line.by = by;
    line.why = Some(guard::mask(why).chars().take(WHY_CHARS).collect());
    g.log(line);
}

/// AI 那邊寫的擋下原因最多記幾個字。
const WHY_CHARS: usize = 500;

/// 結果行裡 AI 自己擋下、我們沒記過的那幾筆，補記一行（`layer` 是 `claude_code`）；同一個編號只記一次。
/// 當場那行（`log_denied_now`）偶爾會漏，這裡是備援。
fn log_denied(g: &Guarding, denied: Vec<guard::Ask>) {
    for ask in denied {
        // 沒帶編號的跟 `log_denied_now` 一樣寧可多記。
        if !ask.tool_use_id.is_empty() && lock(&g.state).logged.contains(&ask.tool_use_id) {
            continue;
        }
        let mut line = guard::AskLine::of(&ask, &guard::Verdict::Pass);
        // 結果行沒寫是哪個小幫手下的，照放行那行抄。
        if line.agent.is_none() {
            let st = lock(&g.state);
            line.agent = (st.passed.get(&ask.tool_use_id)).and_then(|p| p.agent.clone());
        }
        line.verdict = "deny".to_string();
        line.layer = Some(guard::Layer::ClaudeCode);
        g.log(line);
    }
}

/// 寫一行進 AI 的輸入。輸入正被題目或插話那一方拿著：每 `SLOT_POLL` 看一次，最多等 `ANSWER_WAIT`；
/// 輸入已經關了（看到算數的結果行、或 AI 結束）不寫。拿、放的規矩跟 `send_prompt`、`chat::send_says` 一樣：
/// 鎖裡拿出來、鎖外寫、寫完鎖裡放回，那時看到要關就丟掉。寫成了回 `true`。
/// 拿掉「等」這一步 tests/worker_guard.rs 的「插話寫到一半來了詢問」紅。
/// 「輸入已經關了就不寫、寫完看到要關就丟掉」是防禦，沒有測試守：拿掉的後果是多等到時限、或晚一點才關輸入，結果仍然是擋，不會放行。
fn reply(slot: &Mutex<StdinSlot>, text: &str) -> bool {
    let deadline = Instant::now() + ANSWER_WAIT;
    let mut stdin = loop {
        {
            let mut s = lock(slot);
            if s.closed || s.close_requested {
                return false;
            }
            if let Some(stdin) = s.stdin.take() {
                break stdin;
            }
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(SLOT_POLL);
    };
    let wrote = stdin
        .write_all(format!("{text}\n").as_bytes())
        .and_then(|()| stdin.flush())
        .is_ok();
    let mut s = lock(slot);
    if s.close_requested || s.closed {
        drop(stdin);
    } else {
        s.stdin = Some(stdin);
    }
    wrote
}

/// 記下 AI 報的對話編號（只記第一次）；派工單有對話名字就寫進紀錄檔。照 AI 報的記：下次要接回的是
/// AI 那邊真的在用的編號；跟這次給的不一樣時印一行讓紀錄查得到。記不進去印一行、照樣做完（理由見檔頭）。
fn note_session(log: &TalkLog, seen: &Mutex<Seen>, id: &str) {
    {
        let mut seen = lock(seen);
        if seen.session.is_some() {
            return;
        }
        seen.session = Some(id.to_string());
    }
    let mut err = std::io::stderr();
    if id != log.given {
        let _ = writeln!(
            err,
            "工人：AI 報的對話編號 {id} 跟給的 {} 不一樣，照 AI 報的記",
            log.given
        );
    }
    if let Some(name) = &log.name
        && let Err(e) = remember(&log.root, log.job, name, id)
    {
        let _ = writeln!(err, "工人：對話編號記不進去：{e}");
    }
}

/// 等 AI 結束。已經收到結果行、又過了 `limit` 還沒結束：工人自己強制砍，第二個值回 `true`。
/// 「已經收到結果行」跟「砍」放同一個函式；拿掉這個條件 tests/worker_launch.rs 第 12 列會紅。
/// 模型判斷沒開著（`Seen::model_off`）：當場砍。撞額度而且派工單要收（`Seen::pause`）：也當場砍、不等（Claude Code 可能原地等重算，最多 6 小時，那段會算進格子的時限）。
/// `until` 到了也當場砍：請 AI 改說明卡時不能一直等。
fn wait_ai(
    child: &mut Child,
    seen: &Mutex<Seen>,
    limit: Duration,
    until: Option<Instant>,
) -> (std::io::Result<ExitStatus>, bool) {
    let mut gave_up = false;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return (Ok(status), gave_up),
            Ok(None) => {}
            Err(e) => return (Err(e), gave_up),
        }
        let (overdue, stop) = {
            let seen = lock(seen);
            let overdue = seen.result_at.is_some_and(|at| at.elapsed() >= limit);
            let hit = seen.pause && seen.said.hit.is_some();
            (overdue, hit || seen.model_off.is_some())
        };
        let stop = stop || until.is_some_and(|u| Instant::now() >= u);
        if (overdue || stop) && !gave_up {
            let _ = child.kill();
            gave_up = true;
        }
        thread::sleep(WAIT_POLL);
    }
}

/// 回報要讀的：AI 還活著嗎、「讀輸出」記下的事、這次的帳號（起 AI 前讀的，之後不變）。
struct BeatFrom<'a> {
    alive: &'a AtomicBool,
    seen: &'a Mutex<Seen>,
    account: Option<&'a str>,
    /// 派工單寫的模型，只跟著 AI 報的模型一起寫。
    asked: Option<&'a str>,
}

/// 「回報」：立刻寫一次，之後每 `every` 寫一次，主執行緒說停才停。
/// 交了結果之後照常寫，直到 AI 真的結束；讀到結果行就停的話 tests/worker_run.rs 第 8 列會紅。
fn beat_loop(dir: &Path, every: Duration, mut seq: u64, from: &BeatFrom, stop: &Receiver<()>) {
    let mut wrote = false;
    // 上一次寫完的時間與那之後該醒的時間：算這一次晚了多久、晚在哪一段。
    let mut last: Option<(Instant, Instant)> = None;
    let mut odd = 0u32;
    loop {
        seq += 1;
        let woke = Instant::now();
        // 一次鎖、一起讀：同一句裡鎖兩次，第一把要到整句結束才放，第二次會等自己（卡死）。
        let (last_output_at, quota, doing, model, repeats) = {
            let seen = lock(from.seen);
            (
                seen.last_output_at,
                seen.said.quota.clone(),
                seen.doing.now.clone(),
                seen.said.model.clone(),
                seen.repeats.top(REPORT_KINDS),
            )
        };
        let beat = Beat {
            format: FORMAT,
            seq,
            at: now_ms(),
            ai_alive: from.alive.load(Ordering::SeqCst),
            last_output_at,
            account: from.account.map(str::to_string),
            quota,
            doing,
            model_asked: model.as_ref().and(from.asked).map(str::to_string),
            model,
            repeats,
        };
        // 寫不進去：這一次跳過、下一次再寫。控制程式看的是回報有沒有在一段時間內變新，偶爾少一次不會誤判。
        let written = write_beat(dir, &beat);
        let done = Instant::now();
        if written.is_ok() && !wrote {
            wrote = true;
            step(dir, &format!("第一次回報（第 {seq} 次）"));
        }
        // 晚很多（離上一次寫完超過 3 個間隔）或寫不進去時記一行，分得出晚在「睡醒」還是「寫檔」：
        // 控制程式判租約過期、收掉還活著的工人時，從這裡查是工人卡住還是期限太短。
        // 最多記 `ODD_BEATS_LOGGED` 行，寫不進去一直重複時不會把檔撐大。
        if odd < ODD_BEATS_LOGGED {
            let ms = |d: Duration| d.as_millis();
            let gap = last.map(|(prev, _)| done.saturating_duration_since(prev));
            if let Err(e) = &written {
                odd += 1;
                step(dir, &format!("第 {seq} 次回報寫不進去：{e}"));
            } else if let (Some(gap), Some((_, due))) = (gap, last)
                && gap > every * 3
            {
                odd += 1;
                step(
                    dir,
                    &format!(
                        "第 {seq} 次回報晚了：離上一次寫完 {} 毫秒（睡醒晚 {}、寫檔 {}）",
                        ms(gap),
                        ms(woke.saturating_duration_since(due)),
                        ms(done.saturating_duration_since(woke))
                    ),
                );
            }
        }
        last = Some((done, done + every));
        match stop.recv_timeout(every) {
            Err(RecvTimeoutError::Timeout) => {}
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// 寫結果、印摘要。寫不進去回 1：控制程式看到的是「工人不在了、沒有結果」，會重派。
/// `talk` 是 AI 報過的對話編號（沒報過、AI 沒起是 `None`），寫進結果檔與摘要。
/// 寫結果只有這一個出口，所以盯著的檔在這裡比（前面比過就用上次的答案）：有變一律改成沒做完，提早離開的路不用各自記得。
/// 拿掉這裡的 `check` tests/worker_prints.rs「AI 沒確認會先問」那支會紅。
#[allow(clippy::too_many_arguments)]
fn deliver(
    dir: &Path,
    order: Option<&Order>,
    keeper: &Keeper,
    outcome: Outcome,
    ai: &str,
    talk: Option<&str>,
    started: Instant,
    said: Said,
) -> u8 {
    let (outcome, changed) = match keeper.check() {
        Ok(()) => (outcome, None),
        Err(stop) => (stopped(outcome, &stop.reason), stop.alert),
    };
    let kind = kind(&outcome);
    let said = said.finish();
    let finish = Finish {
        format: FORMAT,
        run: order.map(|o| o.run),
        outcome,
        conversation_id: talk.map(str::to_string),
        ai_error: said.ai_error,
        api_key_source: said.api_key_source,
        result_line_at: said.result_line_at,
        account: said.account,
        model_asked: (said.model.as_ref()).and_then(|_| order?.model.clone()),
        model: said.model,
        compactions: said.compactions,
        no_model_rules: order.is_some_and(|o| o.ai.no_model_rules),
        quota: said.hit.or(said.quota),
        files_said: said.files_said,
        files_check: said.files_check,
        form: Some(said.form).filter(|f| *f != FormSaid::default()),
        mockup_files: said.mockups,
        to_user: said.to_user,
        prevent: said.prevent,
        criteria_said: said.criteria.criteria,
        criteria_check: said.criteria.check,
        criteria_version: said.criteria_version,
        quote_first_gaps: said.quote_first_gaps,
        changed,
        compared: keeper.compared(),
        again: said.again,
        unreadable: said.unreadable,
    };
    match write_finish(dir, &finish) {
        Ok(()) => {
            step(dir, &format!("寫結果（{kind}）"));
            summary(order, &format!("結果 {kind}、{ai}"), talk, started);
            EXIT_OK
        }
        Err(e) => {
            summary(
                order,
                &format!("結果 {kind} 寫不進去：{e}、{ai}"),
                talk,
                started,
            );
            EXIT_WRITE_FAILED
        }
    }
}

/// 盯著的檔有變：一律沒做完，原本就沒做完或不過的原因接在後面、不蓋掉。
fn stopped(outcome: Outcome, why: &str) -> Outcome {
    let was = match outcome {
        Outcome::Broken { reason } | Outcome::Failed { reason } => reason,
        Outcome::Passed { .. } | Outcome::QuotaHit | Outcome::Asking => String::new(),
    };
    let reason = if was.starts_with(why) {
        was
    } else {
        joined(why, &was)
    };
    Outcome::Broken { reason }
}

/// 在執行資料夾的 `worker-steps.log` 追加一行「時間 階段」：查「工人起來到第一次回報花在哪」用
/// （機器忙時記底、起 AI 拖多久）。不印到錯誤輸出：那會進系統紀錄，CI 上不一定讀得到。
/// 寫不進去不影響工人做事，忽略。同一次執行的工人被重起時接著追加。
pub(super) fn step(dir: &Path, what: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(STEPS_FILE))
    {
        let _ = writeln!(f, "{}", step_line(now_ms(), what));
    }
}

/// 每個出口在工人的錯誤輸出印一行摘要。交給系統起時，這一行會進系統的紀錄，查得到每一次工人怎麼結束；
/// AI 報過對話編號就帶上（接不回對話時從紀錄查得到用的是哪一段）。
fn summary(order: Option<&Order>, what: &str, talk: Option<&str>, started: Instant) {
    let who = match (order, talk) {
        (Some(o), Some(t)) => format!("工作 {}、執行編號 {}、對話 {t}", o.job, o.run),
        (Some(o), None) => format!("工作 {}、執行編號 {}", o.job, o.run),
        (None, _) => "沒讀派工單".to_string(),
    };
    // 測試環境開了 `--model-rules off` 的那幾次，每個出口都看得出來。
    let bare = if order.is_some_and(|o| o.ai.no_model_rules) {
        "、沒帶規則"
    } else {
        ""
    };
    let secs = started.elapsed().as_secs_f64();
    let _ = writeln!(
        std::io::stderr(),
        "工人結束：{who}{bare}、{what}、花了 {secs:.1} 秒"
    );
}

fn kind(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Passed { .. } => "passed",
        Outcome::Failed { .. } => "failed",
        Outcome::Broken { .. } => "broken",
        Outcome::QuotaHit => "quota_hit",
        Outcome::Asking => "asking",
    }
}

/// 被別人砍掉的那一句：被訊號砍的寫訊號，其餘（別種 AI 認的結束碼）寫結束碼。
fn killed_text(status: ExitStatus) -> String {
    match status.signal() {
        Some(signal) => format!("AI 被訊號 {signal} 砍掉"),
        None => format!("AI 被砍掉（結束碼 {}）", code_text(status)),
    }
}

fn code_text(status: ExitStatus) -> String {
    status
        .code()
        .map_or_else(|| "不明".to_string(), |c| c.to_string())
}

/// 鎖被別條執行緒 panic 弄髒時照樣拿：裡面只是幾個時間與一筆結果，沒有寫一半會壞的狀態。
pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 現在幾點（從 1970 起算的毫秒，跟資料檔同一種）。系統時鐘早於 1970 時回 0。
pub fn now_ms() -> Millis {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| {
        Millis::try_from(d.as_millis()).unwrap_or(Millis::MAX)
    })
}
