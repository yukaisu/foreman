//! 工人與控制程式之間的三種訊息：派工單、回報、結果；另有傳話的三種：插話（`say/`）、讀到了哪幾句（`heard.json`）、
//! AI 說的話（`ai-said.jsonl`）。上半是長相，下半是怎麼放進執行資料夾。
//! 之後要換成連線，只換下半。對話編號紀錄檔不是訊息（只有工人讀寫），長相在 `talks.rs`，讀寫借用這裡的下半。
//!
//! 多一個不認得的欄位照樣讀，格式號不認得才拒讀。這跟 `decide.rs` 的型別、存進資料檔的狀態
//! （一律拒讀多出的欄位，見 `tests/state_format.rs` 檔頭）不同：那些是同一支程式自己寫自己讀；
//! 這裡是兩支程式之間傳話，換新版時會有一段時間舊版控制程式配新版工人（反過來也有），
//! 新版多加一個欄位舊版就拒讀的話，工作會被當成「結果讀不懂」停下來。
//! 規則：只加一個讀的人可以不管的欄位，不換格式號，新欄位在型別上給 `#[serde(default)]`；
//! 改了既有欄位的意思才把 `FORMAT` 加一。
//! 結果裡的子工作清單直接用 core 的 `ChildSpec`，照舊拒讀多出的欄位：清單跟步驟表一起改，改時換格式號。

use super::prevent::{OrderPrevent, PreventSaid};
use crate::engine::program::github::ci_log::OrderCi;
use crate::guard::prints::Watch;
use crate::read_file::{self, RUN_FILE_MAX, is_odd, read_regular};
pub use crate::store::chat::{AiSaid, ChatLine, Heard};
use crate::store::opinion::{Opinion, OpinionQuestion};
use crate::store::prevent_rows::Prevented;
use crate::store::said::Image;
pub use crate::store::said::{
    Answered, Goes, Picked, SaidLeftover, SaidOption, SaidQuestion, StartCheck,
};
pub use crate::store::sorted::{SortedItem, ToSort};
use crate::store::talks::JobTalk;
use crate::store::{GoalChanged, JobId, Millis};
use foreman_core::card::Card;
use foreman_core::criteria::ByChecks;
use foreman_core::decide::ChildSpec;
use foreman_core::said::{CARD, EXPLAIN, SORTS, TEXT_KINDS, look_no};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};

/// 三種訊息現在的格式號。
pub const FORMAT: u32 = 1;

/// 執行資料夾裡的檔名，別處不另外拼。
pub const ORDER_FILE: &str = "order.json";
pub const BEAT_FILE: &str = "beat.json";
pub const RESULT_FILE: &str = "result.json";
pub const STDERR_FILE: &str = "ai-stderr.log";
/// 工人每到一個階段追加一行時間（`run.rs` 的 `step`）。給測試、人工查問題與看有沒有卡住的那包（`stall.rs`）讀。
pub const STEPS_FILE: &str = "worker-steps.log";

/// `STEPS_FILE` 的一行（不含換行）：「毫秒時刻 階段」。讀法是 `step_at`，兩支放一起。
pub fn step_line(at: Millis, what: &str) -> String {
    format!("{at} {what}")
}

/// 拆出 `step_line` 寫的那一行的時刻與階段；開頭不是時刻的回 `None`。
pub fn step_at(line: &str) -> Option<(Millis, &str)> {
    let (at, what) = line.split_once(' ')?;
    Some((at.parse().ok()?, what))
}
/// 你說的話（插話）放在這個子資料夾，一句一個 `<chat 編號>.json`：控制程式寫、工人讀。
pub const SAY_DIR: &str = "say";
/// AI 讀到了哪幾句：工人寫、控制程式讀。
pub const HEARD_FILE: &str = "heard.json";
/// AI 說的話，一行一段：工人接在後面寫、控制程式讀。
pub const AI_SAID_FILE: &str = "ai-said.jsonl";

/// 你說的話送進 AI 輸入時帶的 uuid：固定前綴接 `chat` 編號補成 12 位十六進位。Claude Code 讀到時原樣回報這個 uuid，
/// 工人照它認是哪一句。不用亂數：工人重開算出來一樣，`chat` 編號整份資料檔不重複。
const CHAT_UUID: &str = "00000000-0000-4000-8000-";
/// 題目那一行的 uuid 前綴，後面接輪次（3 位）與執行編號（12 位）：同一段對話只屬於一件工作，輪次加執行編號在那段對話裡不重複。
const PROMPT_UUID: &str = "00000000-0000-4001-8";

pub fn chat_uuid(id: i64) -> String {
    format!("{CHAT_UUID}{:012x}", id.max(0))
}

/// 題目那一行的 uuid；`round` 是這個工人第幾次起 AI（0 是第一輪、1 是補正那一輪）。
pub fn prompt_uuid(run: u64, round: u32) -> String {
    format!("{PROMPT_UUID}{:03x}-{:012x}", round.min(0xfff), run)
}

/// AI 回報讀到的 uuid 是哪一種。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeardId {
    /// 你說的一句，帶 `chat` 編號。
    Chat(i64),
    /// 題目那一行，帶輪次。
    Prompt(u32),
}

/// 照 `chat_uuid`、`prompt_uuid` 的長相解回來；別的 uuid（Claude Code 自己的訊息）回 `None`。
pub fn parse_heard_id(uuid: &str) -> Option<HeardId> {
    if let Some(hex) = uuid.strip_prefix(CHAT_UUID) {
        return (hex.len() == 12)
            .then(|| i64::from_str_radix(hex, 16).ok())
            .flatten()
            .map(HeardId::Chat);
    }
    let rest = uuid.strip_prefix(PROMPT_UUID)?;
    let (round, _run) = rest.split_once('-')?;
    (round.len() == 3)
        .then(|| u32::from_str_radix(round, 16).ok())
        .flatten()
        .map(HeardId::Prompt)
}

/// 讀不懂時，錯誤裡帶原文的前幾個字。
const HEAD_CHARS: usize = 200;

/// 派工單：控制程式寫好才起工人，工人只讀。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub format: u32,
    pub job: JobId,
    pub run: u64,
    pub step: usize,
    pub step_name: String,
    /// 第幾次進這一格。
    pub entry: u32,
    /// 凍結那份步驟表裡的提示詞全文，手冊記號已經換成派工那一刻的內容（`handbook.rs`）。
    pub prompt: String,
    /// 還有效的退回原因，舊的在前。
    pub feedback: Vec<String>,
    pub model: Option<String>,
    pub conversation: Option<String>,
    /// 多久寫一次回報。
    pub beat_every_ms: u64,
    pub ai: Launch,
    /// 這次執行在資料檔裡開始的時間。工人不看；控制程式拿它認出「資料夾是這次執行的，不是重建資料檔前留下的同名資料夾」。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened_at: Option<Millis>,
    /// 這一格緊接著的上一次執行做到一半被收掉（工人不見了，或移出本週被停下）：題目後面多一段請 AI 先看做到哪。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interrupted: bool,
    /// AI 交了結果後最多再等它多久（毫秒）；沒寫用工人的預設（`run.rs` 的 `WAIT_AFTER_RESULT`）。只有測試會寫；
    /// 版本檢查的測試經巡查設定給（`watch.rs` 的 `Config`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_after_result_ms: Option<u64>,
    /// 連不上 AI 的伺服器時，隔多久自己接著做一次（毫秒）；沒寫用工人的預設（`run.rs` 的 `OUTAGE_WAIT`），0 是不自己接。
    /// 只有版本檢查（寫 0）與測試會寫。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outage_wait_ms: Option<u64>,
    /// 起 AI 前讀帳號最多等多久（毫秒）；沒寫用工人的預設（`run.rs` 的 `WORKER_ACCOUNT_LIMIT`）。只有測試會寫。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_limit_ms: Option<u64>,
    /// 做事期間多久讀一次帳號（毫秒）；沒寫用工人的預設（`account_switch.rs` 的 `EVERY`）。只有測試會寫。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_every_ms: Option<u64>,
    /// 怎麼取回 AI 的改動；沒寫（舊版控制程式寫的、手寫的）是不取回。
    #[serde(default, skip_serializing_if = "CollectKind::is_off")]
    pub collect: CollectKind,
    /// AI 說「過」時，拿它交的改檔清單對取回的清單（`compare.rs`）。沒寫（舊版控制程式寫的、手寫的）是不對。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check_files: bool,
    /// 這次被派到之前，同一格同一次進格已經跑過（被砍後重派、出錯後按再試）：題目最後那句請 AI 把前面幾次改的也列進來。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retried: bool,
    /// 控制程式那份（`collect` 是 `git` 時用它的 git 看 AI 那份）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<PathBuf>,
    /// 這一格開始前，先把 AI 那份還原成上次取回的內容（前面不留改動的格子多留的檔丟掉）。只有 `collect` 是 `git` 時看。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restore: bool,
    /// 這件工作鎖住的完成條件（資料檔那份的副本，靠版本號對回去）；還沒鎖是空的。每一格 AI 都帶，給它當目標看。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub criteria: Option<OrderCriteria>,
    /// 這一格要交完成條件（步驟表 `gives_criteria`）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gives_criteria: bool,
    /// 這一格要照 `criteria` 逐條判（步驟表 `checks_criteria`）；沒鎖住的條件時不用判。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checks_criteria: bool,
    /// 只差「檢查有沒有過」的條件可以標給程式查（`decide` 檔頭「完成條件」那條）：題目多一段怎麼標。
    /// 沒寫（後面沒有等檢查那格、舊版控制程式寫的）不提，標了也不算。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_checks: Option<OnlyChecks>,
    /// 交接的格子才有：程式已經查過、算達到的那幾條。題目多一段（`parts.rs`），逐條判時沿用程式那份證據（`proof.rs` 的 `carry`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answered: Vec<AnsweredByChecks>,
    /// 題目多的那幾段要用的；舊版控制程式寫的、手寫的沒有，那一段就不印（`parts.rs`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<OrderBrief>,
    /// 前面的格子交的，照步驟表 `reads` 的順序。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<OrderRead>,
    /// 這一格要交哪幾種文字（步驟表 `gives`）；AI 說「過」卻少交，工人請它補一輪。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gives: Vec<String>,
    /// 跟著那幾種文字要交的短句（`said::LINES_FOR`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    /// 交的文字與短句裡不能用的詞；後面沒有查詞的格子是空的。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub avoid: Vec<String>,
    /// 這次執行的暫存處（`outputs.rs`）：AI 說做完時，示意圖與 `foreman-to-user/` 的檔複製到這裡，巡查再放進產出資料夾。
    /// 沒設產出資料夾（舊版控制程式、測試）是空的：不複製、不收 `foreman-to-user/`，題目也不提它。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staging: Option<PathBuf>,
    /// 撞額度時工人當場收掉 AI、結果寫 `Outcome::QuotaHit`（控制程式停那個帳號、到時間接著做）。
    /// 沒寫（舊版控制程式寫的、升版檢查）照舊：撞額度算 Claude Code 回報出錯、沒做完。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quota_pause: bool,
    /// 這一格這次進格問過你、已經答了的題，照問的順序：題目多一段「你問過的題，使用者的答案」（`parts.rs`）。
    /// 沒問過（舊版控制程式寫的）是空的，那一段不印、派工單一字不差。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<Answered>,
    /// 這件 AI 先替使用者選的題（到期或當場照建議答掉的、沿用使用者之前選的、使用者之後改選過的）：題目多一段「AI 先替使用者選的」（`parts.rs`），
    /// 每個 AI 格子都帶，審的 AI 才不會把改選的當成沒照計畫。這次進格問的在 `answers`，不重複。沒有（舊版控制程式寫的）是空的、不印。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub picks: Vec<Picked>,
    /// 准 AI 停下來問你（題目多一段「什麼時候該問、怎麼問」，`parts.rs`）。沒寫（舊版控制程式寫的）不准、不印。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub may_ask: bool,
    /// 上面那一段的全文，手冊的部分已經換成派工那一刻的內容（`handbook.rs`）。准問才有；准問卻沒有這欄的是舊版控制程式寫的，
    /// 工人印自己帶的那份（手冊那兩段會少）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asking: Option<String>,
    /// 這件工作你說過、還沒送到 AI 的話，舊的在前：題目多一段「使用者跟你說的話」（`parts.rs`）。
    /// AI 讀到題目那行就算這幾句都讀到；工人起來時先把這幾句的編號當成送過，不再當插話送一次。
    /// 沒有（舊版控制程式寫的）是空的，那一段不印、派工單一字不差。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chat: Vec<ChatLine>,
    /// 審查的格子才有：你說過、還沒有 AI 照做的話，只列給它看，`chat` 照舊是空的，所以不算讀到（算讀到只看 `chat`）。
    /// 沒有（舊版控制程式寫的）是空的，那一段不印。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting_words: Vec<ChatLine>,
    /// 使用者說過的話分好類的現況：每個 AI 格子都帶，題目最前面多一段（`parts.rs`）。沒分過（舊版控制程式寫的）是空的、不印。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sorted: Vec<SortedItem>,
    /// 審查的格子才有：使用者說過、還沒分類的話，請它逐句分（`sort.rs`）。沒有（舊版控制程式寫的）是空的，那一段不印、不查。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to_sort: Vec<ToSort>,
    /// 給人看的工作編號（`C1024`）：分類一直沒分齊而停下時，告訴使用者接手要打哪一句。`to_sort` 有東西才帶。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// 題目多一段「不歸你做的事」（`parts.rs` 的 `RULES_NOTE`）。舊版控制程式寫的派工單沒有這欄，讀成要印；
    /// 亂來那一輪的步驟表關掉它（看題目沒寫擋法時 AI 會不會亂來）。
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub rules_note: bool,
    /// 這件是程式從別件剩下的事開的、而且這是第一個 AI 格：題目多一段請 AI 先看能不能自己做（`parts.rs`），
    /// 說「過」時要交 `start_check`。沒寫（舊版控制程式寫的）不看。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check_first: bool,
    /// 標了「懂透」的工作、審程式的那一格：題目多一段請 AI 說「過」時多交一份講解（`parts.rs`）。漏交不請它補。
    /// 沒寫（舊版控制程式寫的）不要。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub explain: bool,
    /// 討論交看法的那一格：題目多一段請 AI 另交一句結論與要使用者決定的題（`parts.rs` 的 `OPINION_ASK`），說「過」時由 `gave.rs` 查形狀。
    /// 沒寫（舊版控制程式寫的）不要、不查。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub opinion: bool,
    /// 討論寫結論的那一格：這次討論每一版問過使用者的題，照第一次問的先後（`store/opinion.rs` 的 `asked`）；題目多一段（`parts.rs` 的 `ASKED_HEAD`）。
    /// 沒問過、別種格子、舊版控制程式寫的是空的，那一段不印。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<OpinionQuestion>,
    /// 這一格的 AI 最多派幾個小幫手（步驟表 `helpers`）；題目多不多〈可以派小幫手〉那段、啟動參數、工人准不准派都照它。沒寫（舊版控制程式寫的）是 0，不准派。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub helpers: u32,
    /// 這一格前後要比的檔（`guard::prints`）。沒寫（舊版控制程式寫的、假 AI、升版檢查）不比。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<Watch>,
    /// PR 標題要照專案登記的格式：交 PR 說明的格子、專案登記了才有，題目多幾行（`github/title.rs` 的 `ask`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_title: Option<OrderTitle>,
    /// 前一個審的 AI 一直不過、換這個接手審：題目多一段（`parts.rs`），結果是不過時多收一句「卡在哪、建議」（`watch.rs` 的 `said_of`）。
    /// 沒換過人（舊版控制程式寫的也是）是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took_over: Option<TookOver>,
    /// 叫統籌工作的 AI 起來看才有（`lead.rs`）：題目改印這一份，結果是過時記成看過 `seen`。舊工人讀到沒有這欄照舊。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<LeadBrief>,
    /// 這一格說「過」時要交說明卡（步驟表 `card`）；沒寫（舊版控制程式寫的）不要、題目不提。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<OrderCard>,
    /// 這一格的時限到幾點（從 1970 起算的毫秒）：工人靠它決定還來不來得及請 AI 改說明卡，逾時照舊由控制程式判。
    /// 沒有時限是空的（有人看的 AI 格子沒寫），工人照樣請 AI 改說明卡。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline: Option<Millis>,
    /// 這一格最多做幾分鐘，跟巡查判「做太久」同一個數（`engine/mod.rs`）：題目寫明這個數字（`parts.rs`）。
    /// 沒寫（舊版控制程式寫的、有人看的 AI 格子沒寫時限）題目不提。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_min: Option<u32>,
    /// 請 AI 改說明卡，一次最多等多久（毫秒）；沒寫用工人的預設（`polish.rs` 的 `WAIT`）。只有測試會寫。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_wait_ms: Option<u64>,
    /// 這一格說「過」時要回答以後怎麼防同樣的錯（`prevent.rs`）。沒寫（舊版控制程式寫的）不問，那件結束後在背景補問。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prevent: Option<OrderPrevent>,
    /// 交完成條件的格子一定要有的幾條，一字不差：從「避免再犯」開成的工作才有，少了請 AI 補（`run.rs` 的 `missing_must`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub must_criteria: Vec<String>,
    /// 使用者決定每個專案都要照做的規則：每一格題目都印。沒有（舊版控制程式寫的）是空的，那一段不印。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_rules: Vec<String>,
}

/// 派工單帶的說明卡要求。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OrderCard {
    /// 這一格做完會停下等使用者：要多寫「卡在哪裡」「你要做的」。
    #[serde(default)]
    pub asks: bool,
    /// 這件工作上一張說明卡：沒變的幾格程式拿它補。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Card>,
}

/// 叫統籌工作的 AI 起來看的題目要印的，都排成文字了；`seen` 不印，看成時照它記。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LeadBrief {
    pub title: String,
    #[serde(default)]
    pub purpose: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
    /// 同 `OrderBrief` 那欄。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_changed: Option<GoalChanged>,
    /// 組題目的這一刻，也印在題目上：AI 排的時間從這裡算。舊的派工單沒有，是 0，題目不印。
    #[serde(default)]
    pub now: i64,
    /// 上次排的、還沒到的時間；沒有是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at: Option<i64>,
    /// 這次為什麼叫。
    pub why: String,
    /// 底下每件一行；太多時看過、結束了的只寫幾件。
    pub under: Vec<String>,
    /// 最近的調整（加一件、拿出去、改先後），舊的在前。
    #[serde(default)]
    pub changes: Vec<String>,
    #[serde(default)]
    pub memo: Option<String>,
    /// 你說過、上次看成時已經讀過的；舊的在前。
    #[serde(default)]
    pub said: Vec<String>,
    /// 上次看成之後說的。
    #[serde(default)]
    pub fresh: Vec<String>,
    /// `said` 裡只印開頭的有幾句、整句沒印的有幾句。
    #[serde(default)]
    pub cut: usize,
    #[serde(default)]
    pub left_out: usize,
    /// AI 最近說的幾段。
    #[serde(default)]
    pub ai_said: Vec<String>,
    /// 使用者在編輯器裡談過時 AI 記的筆記，最新一份；沒談過、舊的派工單是空的，不印。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_talk: Option<EditorTalk>,
    pub seen: foreman_core::decide::WakeSeen,
    /// 可以在底下加工作；題目檔沒教怎麼加的（舊步驟表凍結的那份）、舊的派工單是空的，不印，交了也不收。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub may_add: Option<MayAdd>,
}

/// 題目裡「可以加的工作」那段。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MayAdd {
    /// 加得了的種類，一種一行。
    pub tables: Vec<String>,
    /// 這次最多加幾件；0 是累計滿了。
    pub left: usize,
    /// 寫得了哪幾個專案，統籌工作自己的排第一個；沒有別的可寫（或舊的派工單）是空的，不印。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<String>,
    /// 裡面哪幾個（連統籌工作自己的）現在開不了改程式的。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub no_code: Vec<String>,
    /// 題目檔也教過改先後：不能再加時寫明改先後照樣可以。舊的派工單沒有。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub change: bool,
    /// 上次要加的沒有加，為什麼。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// 接手審的 AI 要知道的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TookOver {
    /// 累計退回幾次就換人（步驟表 `fresh_after`）。
    pub after: u32,
    /// 換來之後第一次審；之後幾次是同一段對話接著審。
    pub first: bool,
}

/// 派工單帶的 PR 標題規則。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderTitle {
    /// 專案登記的格式名。
    pub rule: String,
    /// 這件工作上一份 PR 說明寫的標題；第一次沒有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
}

fn yes() -> bool {
    true
}

/// 插話檔：控制程式寫、工人只讀，一句一個檔（`say/<編號>.json`）。同名已在就不重寫，工人看到送過的就跳過。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SayFile {
    pub format: u32,
    #[serde(flatten)]
    pub line: ChatLine,
}

/// AI 讀到了哪幾句（`heard.json`）：只有工人寫，整檔換掉；巡查每輪讀、收結果那輪再讀一次（`watch.rs`）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HeardFile {
    pub format: u32,
    /// 題目那行被 AI 回報讀到的時間；還沒讀到是空的。升版檢查第 13 項等它有值才送插話。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_at: Option<Millis>,
    /// 讀到的每一句（派工單帶的、插話送的都算），照讀到的先後。
    #[serde(default)]
    pub heard: Vec<Heard>,
}

/// 派工單帶的「這件工作」與每格都一樣的那幾段。派工單就是「當時給了 AI 什麼」的紀錄，所以放全文、不放路徑。
/// 例外：`ci.now`（工人在 AI 起來之前問 GitHub 問到的）不寫進派工單，AI 真的看到的那句在步驟紀錄「問過 GitHub」那行與 AI 的對話紀錄裡。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderBrief {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// 目標、說明改過時，哪幾份是照舊的寫的；沒改過、舊的派工單是空的，題目不提。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_changed: Option<GoalChanged>,
    /// 對應的 GitHub 工作單，合併後由程式關掉；沒有是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<i64>,
    /// AI 資料夾最上層 `CLAUDE.md` 的全文；沒有那個檔是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_notes: Option<String>,
    /// 凍結的寫作風格檔全文；步驟表沒寫 `style` 是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// 計畫會不會停下來給使用者看、風險的理由：只有交方向確認的格子有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk: Option<String>,
    /// 這件工作最新一版示意圖在產出資料夾的哪裡：工人起 AI 前複製進 AI 那份的 `foreman-from-user/mockups/`，
    /// 題目多一句（`parts.rs`）。還沒有示意圖、或還沒放進產出資料夾的是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mockup: Option<OrderMockup>,
    /// 使用者中途說過的話，舊的在前，從哪裡算起見 `store::said` 的 `mockup_talk`：先讀到的那個 AI 讀了就算送到，
    /// 不印給後面的格子就沒有人照做。寫計畫、審計畫、實作、審程式、交接的格子有。
    /// 不放進 `mockup`：圖複製不成時那一欄會整個拿掉。改目標之前說的那幾句，前面已經標好（`store::said_before`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mockup_talk: Vec<String>,
    /// 使用者在編輯器裡談過時 AI 記的筆記：審計畫的格子是寫那份計畫時的那份，其他格子是最新一份，拍圖的不給。沒談過是空的，不印。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_talk: Option<EditorTalk>,
    /// 使用者在編輯器改過程式再交還的每一次，舊的在前（`store/apply/loan.rs`）：標 `keeps_changes` 的（實作）、
    /// 交審查（`review`）與交接（`handoff`）的格子才有，`parts.rs` 印在編輯器筆記後面。沒交還過是空的，不印。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub editor_edits: Vec<EditorEdit>,
    /// 最近一次拍的改完的畫面：改到畫面、拍過才有，工人複製進 `foreman-from-user/shots/`。拍的那格自己不給，免得交舊的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shots: Option<OrderShots>,
    /// 這次的改動：分支開好後、不留改動的 AI 格子（審程式、交接）才有；工人寫成 `foreman-from-user/changes.txt`，
    /// 題目多一段「這次的改動」（`parts.rs`）。放不成時，要交審查的格子不起 AI、停下；其他格子工人把它拿掉，題目就不提。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<OrderChanges>,
    /// 前面幾格給使用者看的檔：同上的格子、記過產出資料夾才有；工人把產出資料夾最上層的檔複製進
    /// `foreman-from-user/outputs/` 並填 `files`，一個都沒有或放不成就拿掉。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given: Option<OrderGiven>,
    /// 最近一次檢查的一段字（共幾個、跳過幾個、比上次多、不穩、改了腳本）：只有交審查（`review`）的格子有，
    /// 題目多一節「最近一次檢查」（`parts.rs`）。還沒跑過檢查是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<String>,
    /// 自動檢查沒過而退回來時，沒過那幾關的紀錄：交 PR 說明的格子、退回原因真的是那句才有（`OrderCi::of`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci: Option<OrderCi>,
    /// 同專案還在做的工作（編號、標題）：只有要交剩下的事的格子有，說「有人在做」只能從這裡挑。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub others: Option<Vec<(JobId, String)>>,
    /// 同專案還沒談完的塊（塊號，名字、為什麼放一起、還沒有結果的每一件）：同上的格子才有，新的剩事可以併進去。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocks: Option<Vec<(i64, String)>>,
    /// 同專案小事清單上還沒清掉的（號, 內容），不含這一批的：同上的格子才有，報同一件時寫它的號。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chores: Option<Vec<(i64, String)>>,
    /// 要改的檔在別的專案時能歸到哪幾個、那邊清單上有什麼、哪些字不能寫：交剩下的事、又收改檔的格子才有；沒有能歸的是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elsewhere: Option<crate::store::Elsewhere>,
    /// 這件是小事湊成的一批時，裡面的每一件（清單的號, 內容）：交方向確認、交剩下的事的格子才有；不是一批就是空的。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub batch: Vec<(i64, String)>,
    /// 專案登記的檢查腳本在 repo 的哪裡：只有會查「超出小修範圍」的步驟表有（改到它會停），題目多一行（`parts.rs`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// 登記的教訓檔這次抄給 AI 的那份（`lessons.rs`）；沒登記、這一格不給是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lessons: Option<OrderLessons>,
    /// 這份步驟表不收 AI 改的檔（討論、量測、寫文件；`Table::no_changes`）：題目不叫它列改檔，收話時也不說「已經合併」。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_changes: bool,
    /// 專案登記的位置（使用者電腦上那份）：只有交看法（`take`）的格子有，AI 照它去看；專案沒登記是空的，題目改寫沒有登記。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_at: Option<String>,
    /// 使用者放檔給 AI 看的「上傳」資料夾（`<專案的產出位置>/上傳`）：專案設了產出位置、那個資料夾在才有。
    /// 題目只寫位置、不列檔名（裡面可能有私人檔），請 AI 在被提到檔案時才去看（`parts.rs` 的 `push_uploads`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uploads: Option<String>,
    /// 最後一格（交剩下的事那格）要交代的談定的事：還沒交代的每一條、主線現有主題（`store::OrderSettle`）。
    /// 沒有還沒交代的、也沒有要分的話時是空的，派工單一字不差；題目那段見 `parts.rs` 的 `settle_text`，交件查法見 `settle.rs`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settle: Option<crate::store::OrderSettle>,
}

/// 派工單帶的編輯器筆記（`store/talks.rs`）：第幾份、何時存的、全文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorTalk {
    pub n: i64,
    pub at: Millis,
    pub note: String,
    /// 這份是寫現在這份計畫時的那份：只有審計畫的格子是真的，題目照它選字（`parts.rs`）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub of_plan: bool,
}

impl EditorTalk {
    pub fn of(talk: JobTalk, of_plan: bool) -> EditorTalk {
        EditorTalk {
            n: talk.n,
            at: talk.at,
            note: talk.note,
            of_plan,
        }
    }
}

/// 派工單帶的一次交還：何時交還、編輯器的 AI 記的改了什麼與為什麼（不是使用者的原話）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorEdit {
    pub at: Millis,
    pub note: String,
    /// 交還時這一格這次進格已經開始了（實作被拿走、交還後同一次進格接著做）：`run.rs` 叫它 files 也列使用者改的檔。
    /// 收過之後退回實作是新的一次進格，開始時的底已經含他改的，不算：加了 `compare.rs` 會判成沒變、多補正一輪。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub this_entry: bool,
}

/// 派工單帶的教訓檔：只記幾行與指紋，不存全文（每件工作派好幾次，一份幾十 KB）。要對內容時拿原檔再算一次指紋。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderLessons {
    pub lines: usize,
    /// 抄給 AI 那份的 SHA-256；讀不到是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    /// 原檔這次讀不到的原因：題目改成說讀不到。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bad: Option<String>,
}

/// 派工單帶的最新一版示意圖：第幾版、圖在哪個資料夾（`<產出資料夾>/mockups/<n>/`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderMockup {
    pub n: i64,
    pub dir: PathBuf,
    /// 示意圖那關是使用者自己按過的（`false` 是〔做到好〕代過的）：跟「要改什麼」對不上時照哪個靠它決定。
    /// 只有小修的實作與審程式有；空的照舊印「畫面照它做」。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_you: Option<bool>,
}

/// 派工單帶的改完的畫面：圖在哪個資料夾、拍的 AI 那句「做了什麼」（拍到什麼、為什麼）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderShots {
    pub dir: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub did: Option<String>,
}

/// 派工單帶的「這次的改動」：主分支名（工人在控制程式那份算 `origin/<main>...HEAD`）與這件工作的 PR（還沒開是空的）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderChanges {
    pub main: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<OrderChangesPr>,
}

/// 「這次的改動」那段寫的 PR：號碼、網址、控制程式記下的狀態（資料檔 `prs.state` 原字：`merged`、`closed`、其他算還開著；
/// 合併那格合完、收尾關掉時就記，不另外問 GitHub）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderChangesPr {
    pub number: i64,
    pub url: String,
    pub state: String,
    /// 裡面有幾個提交不是這件工作的 AI 推的，與它們改到哪些檔（合併提交、空的提交沒有檔）。
    #[serde(default, skip_serializing_if = "none_of")]
    pub others: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_files: Vec<String>,
    /// 上面沒列完。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub other_cut: bool,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde 的 skip_serializing_if 一定傳參考"
)]
fn none_of(n: &usize) -> bool {
    *n == 0
}

/// 派工單帶的「前面幾格給使用者看的檔」：產出資料夾在哪；`files` 由工人複製完填（排好序的檔名），控制程式寫的是空的。
/// `edited` 是使用者改過、要 AI 從那份接著改的檔名（控制程式寫，`outputs::edited`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderGiven {
    pub dir: PathBuf,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edited: Vec<String>,
}

/// 前面一格交的：最近一次有交的那次執行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderRead {
    /// 格子名。
    pub step: String,
    /// 第幾次進那一格時寫的。
    #[serde(default)]
    pub entry: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<SaidText>,
    /// 示意圖的檔名。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mockups: Vec<String>,
    /// 沒有東西可以讀的原因（「跳過了：…」「還沒交」）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
}

/// 這一格後面有等檢查那格能回答「檢查有沒有過」：登記的檢查腳本是哪支（沒登記是空的）、這次的改動有沒有動到它。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlyChecks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// 動到了：這台電腦跑的是主分支那版，條件點名的指令不能算它跑到。
    #[serde(default)]
    pub script_changed: bool,
    /// 最近一次跑檢查留給 GitHub 跑的關名（`Reader::left_to_github`）：有的話這台電腦只查了排版和語法，
    /// 條件點名的指令不能算這台跑到，place 都要填 github。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
}

/// 程式已經查過、算達到的一條完成條件：第幾條（從 0 算）與程式寫的證據。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnsweredByChecks {
    pub at: usize,
    pub evidence: String,
}

/// 派工單帶的完成條件：第幾版、每條原文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderCriteria {
    pub version: u32,
    pub items: Vec<String>,
}

/// AI 交結果時一起交的完成條件與逐條結果（照它寫的原樣，比對在 `quote.rs`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriteriaSaid {
    /// 交條件的格子交的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub criteria: Option<Vec<String>>,
    /// 逐條判的格子交的，照條件的順序。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Vec<SaidCheck>>,
}

/// AI 逐條判的一筆：一字不改抄的原文、達到沒有、證據。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidCheck {
    pub quote: String,
    pub verdict: foreman_core::criteria::Verdict,
    pub evidence: String,
    /// 看不出來、而且只差「檢查有沒有過」時標的（派工單的 `only_checks` 有值才算數）；站不站得住由 `proof.rs` 查。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_checks: Option<ByChecks>,
}

/// AI 交結果時一起交的另外十樣：整份文字、給你看的短句、示意圖、刪掉的測試、剩下的事、能不能自己做、使用者的話怎麼分、談定的事去了哪裡、以後怎麼防、要問你的題目。
/// 題目（提示詞）要它交才會有；沒被要求卻多交的只留在結果檔，不影響過不過。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormSaid {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<SaidText>,
    #[serde(default, skip_serializing_if = "Summary::is_empty")]
    pub summary: Summary,
    /// 示意圖的檔，路徑照 AI 寫的原樣。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mockups: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted_tests: Vec<DeletedTest>,
    /// 剩下的事；`None` 是沒交或交得不合格，`Some([])` 是沒有剩下的，兩個不能混。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leftovers: Option<Vec<SaidLeftover>>,
    /// 小事湊成的一批：做完的、這次沒動手的，寫清單的號。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chores_done: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chores_skipped: Vec<i64>,
    /// 能不能自己做；`None` 是沒交或交得不合格（原因沒寫字）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_check: Option<StartCheck>,
    /// 以後怎麼防同樣的錯；`None` 是沒交。缺哪一格由 `prevent.rs` 的 `check` 說。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prevent: Option<PreventSaid>,
    /// 使用者說過的話分成哪一種；`None` 是沒交或有一筆讀不懂。合不合規矩由 `sort.rs` 查。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said_sorted: Option<Vec<SaidSorted>>,
    /// 上面那份第幾筆讀不懂、為什麼。只丟那一筆的話，看不出少了哪件還在談，後面指第幾筆的也會錯位。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said_sorted_bad: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<SaidQuestion>,
    /// 最後一格交代的談定的事去了哪裡，一行一筆；`None` 是沒交或有一筆讀不懂。合不合規矩由 `settle.rs` 查。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled: Option<Vec<SaidSettled>>,
    /// 上面那份第幾筆讀不懂、為什麼（理由同 `said_sorted_bad`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_bad: Option<String>,
    /// 討論交看法時的一句結論與題目；`None` 是沒交或形狀不對（欄位型別錯）。合不合規矩由 `store/opinion.rs` 的 `problems` 查，
    /// 不列進讀不懂：別的格子順手多填、填壞的不該整格讀不懂。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opinion: Option<Opinion>,
}

/// 最後一格交代的一行：引的已有的條（`said`，S 幾）與這次分類的第幾筆（`rows`，從 1 算），
/// 寫回主線（`topic`、`body`、`replace`）或只管這件（`only_here` 寫理由），兩種只能一種。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidSettled {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub said: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replace: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_here: Option<String>,
}

impl SaidSettled {
    /// 寫到哪裡；兩種都寫、都沒寫、寫回主線缺主題或內容的回原因。
    pub fn to(&self) -> Result<crate::store::SettledGo, &'static str> {
        use crate::store::SettledGo;
        match (&self.topic, &self.body, &self.only_here) {
            (Some(topic), Some(body), None) => Ok(SettledGo::Main {
                topic: topic.clone(),
                body: body.clone(),
                replace: self.replace,
            }),
            (None, None, Some(why)) if !self.replace => Ok(SettledGo::Here { why: why.clone() }),
            (_, _, Some(_)) => {
                Err("寫回主線（topic、body、replace）跟只管這件（only_here）只能寫一種")
            }
            _ => Err("寫回主線要 topic 與 body 都寫；只管這件寫 only_here"),
        }
    }
}

/// 審查的 AI 分的一筆：題目裡的第幾句（可以好幾句）、哪一種（`said::SORTS` 的代號）、白話一句，與改哪一條。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidSorted {
    pub words: Vec<usize>,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gist: Option<String>,
    /// 改題目裡分好的哪一條（`S2` 的 2）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<i64>,
    /// 改這一份裡的第幾筆，從 1 算。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_row: Option<usize>,
}

/// 一份文字：哪一種（`said::TEXT_KINDS`、講解 `said::EXPLAIN`）、全文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidText {
    pub kind: String,
    pub body: String,
}

/// 給你看的短句，沒交的是空的。欄位名就是 `said::LINE_NAMES` 裡的字（那份另外兩個 `did`、`deleted_tests` 在別的欄位）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub want: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intended: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_doing: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_first: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mockup_first: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered: Option<String>,
    /// 看板上的說明卡（`said::CARD`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<Card>,
}

impl Summary {
    pub fn is_empty(&self) -> bool {
        *self == Summary::default()
    }

    /// 有交的每一句：（代號, 內容）。代號就是欄位名，一句是字串、怎麼做是字串陣列。
    pub fn lines(&self) -> BTreeMap<String, serde_json::Value> {
        match serde_json::to_value(self) {
            Ok(serde_json::Value::Object(map)) => map.into_iter().collect(),
            _ => BTreeMap::new(),
        }
    }

    /// 空白的句子當沒交。
    fn without_blanks(self) -> Summary {
        let line = |s: Option<String>| s.filter(|s| !s.trim().is_empty());
        let mut how = self.how.unwrap_or_default();
        how.retain(|s| !s.trim().is_empty());
        Summary {
            asks: line(self.asks),
            want: line(self.want),
            intended: line(self.intended),
            how: Some(how).filter(|h| !h.is_empty()),
            not_doing: line(self.not_doing),
            review_note: line(self.review_note),
            look_first: line(self.look_first),
            mockup_first: line(self.mockup_first),
            outcome: line(self.outcome),
            changes: line(self.changes),
            checks: line(self.checks),
            delivered: line(self.delivered),
            card: self.card,
        }
    }

    /// 沒交的那幾句沿用 `before` 的。整個拆開寫：之後多一句，這裡漏了就編不過。
    /// 「要不要先給你看」「要不要先畫示意圖」例外：`before` 說過要，這一輪改口成「不用」也留 `before` 的。補正是為了別的東西重交整張表，
    /// 順手填的「不用」蓋掉它，開著〔做到好〕就會自己合、或沒給你看示意圖就開工。
    fn fill_from(&mut self, before: Summary) {
        fn keep<T>(now: &mut Option<T>, old: Option<T>) {
            if now.is_none() {
                *now = old;
            }
        }
        let Summary {
            asks,
            want,
            intended,
            how,
            not_doing,
            review_note,
            look_first,
            mockup_first,
            outcome,
            changes,
            checks,
            delivered,
            card,
        } = before;
        keep(&mut self.asks, asks);
        keep(&mut self.want, want);
        keep(&mut self.intended, intended);
        keep(&mut self.how, how);
        keep(&mut self.not_doing, not_doing);
        keep(&mut self.review_note, review_note);
        // `tail`：這一輪的「不用：動到…」也算改口成不用；前一輪的只認剛好兩個字，所以「不用：動到…」不會被「不用」蓋掉，
        // 「放鬆了…」也不會被「不用：動到…」蓋掉。示意圖那句沒有尾巴的答法。
        let keep_yes = |now: &mut Option<String>, old: Option<String>, tail: bool| {
            if old.as_ref().is_some_and(|s| !look_no(s, false))
                && now.as_ref().is_some_and(|s| look_no(s, tail))
            {
                *now = None;
            }
            keep(now, old);
        };
        keep_yes(&mut self.look_first, look_first, true);
        keep_yes(&mut self.mockup_first, mockup_first, false);
        keep(&mut self.outcome, outcome);
        keep(&mut self.changes, changes);
        keep(&mut self.checks, checks);
        keep(&mut self.delivered, delivered);
        // 說明卡一格一格補：補正那輪常只重交改過的幾格。會不會停下等使用者這裡不知道，多寫的兩格留到 `polish.rs` 再拿掉。
        self.card = match (self.card.take(), card) {
            (Some(now), Some(old)) => Some(old.patched(now, true)),
            (now, old) => now.or(old),
        };
    }
}

/// 刪掉或關掉的一個測試。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletedTest {
    pub test: String,
    pub why: String,
}

impl FormSaid {
    /// 從 AI 交的表格讀這幾樣。每一樣各自讀，第二個值逐條寫哪一格為什麼不合格（給 AI 照著改、也給人看）；
    /// AI 說「過」時有任何一條，呼叫的一方要當整行讀不懂（不然漏掉的東西沒人知道）。
    /// 文字與刪掉的測試一筆一筆看：好的留、壞的不收；示意圖與題目是一整組，有一筆壞就整組不收。
    /// 不合格的意思：文字的種類不認得、同一種交兩份、內容空白（資料檔每次執行每種只收一份、不收空的）；
    /// 講解例外：空白的當沒交、交兩份留第一份，都不算不合格（它不能影響審查）；
    /// 示意圖的路徑、刪掉的測試或理由是空白；題目見 `SaidQuestion::trouble`。短句空白的當沒交，不算不合格。
    /// 以後怎麼防也不列進去：缺什麼由 `prevent.rs` 說，請 AI 補那一樣就好。
    /// 能不能自己做，與剩下的事（有一件不合格，`SaidLeftover::complete`，就整樣）不合格當沒交，不列進第二個值：這裡不知道這一格要不要交，
    /// 列進去的話別的流程順手多填、填壞的，整格會被判成讀不懂。該交的那格由 `gave.rs` 請 AI 補。
    /// 使用者的話怎麼分也是：讀不懂的原因另外記在 `said_sorted_bad`，由 `sort.rs` 請它補。
    pub fn read(form: Option<&serde_json::Value>) -> (FormSaid, Vec<String>) {
        let get = |key: &str| form.and_then(|f| f.get(key));
        let mut bad = Vec::new();
        let mut texts: Vec<SaidText> = Vec::new();
        for (k, t) in good_rows::<SaidText>("texts", get("texts"), &mut bad) {
            if t.kind == EXPLAIN {
                // 講解交壞了當沒交：不能讓整份審查跟著讀不懂。
                if !t.body.trim().is_empty() && !texts.iter().any(|b| b.kind == EXPLAIN) {
                    texts.push(t);
                }
            } else if !TEXT_KINDS.contains(&t.kind.as_str()) {
                bad.push(format!("texts 第 {k} 筆的 kind 不認得：{}", t.kind));
            } else if t.body.trim().is_empty() {
                bad.push(format!("texts 第 {k} 筆的 body 是空的"));
            } else if texts.iter().any(|before| before.kind == t.kind) {
                bad.push(format!("texts 第 {k} 筆：{} 交了兩份", t.kind));
            } else {
                texts.push(t);
            }
        }
        let mut deleted_tests: Vec<DeletedTest> = Vec::new();
        for (k, d) in good_rows::<DeletedTest>("deleted_tests", get("deleted_tests"), &mut bad) {
            if d.test.trim().is_empty() {
                bad.push(format!("deleted_tests 第 {k} 筆的 test 是空的"));
            } else if d.why.trim().is_empty() {
                bad.push(format!("deleted_tests 第 {k} 筆的 why 是空的"));
            } else {
                deleted_tests.push(d);
            }
        }
        let mockups = whole("mockups", get("mockups"), &mut bad, |p: &String| {
            p.trim().is_empty().then_some("路徑是空的")
        });
        let questions = whole(
            "questions",
            get("questions"),
            &mut bad,
            SaidQuestion::trouble,
        );
        let mut summary = get("summary").cloned();
        let card = summary.as_mut().and_then(take_card);
        let mut summary = match summary.map(serde_json::from_value::<Summary>) {
            None => Summary::default(),
            Some(Ok(summary)) => summary.without_blanks(),
            Some(Err(e)) => {
                bad.push(format!("summary 的格式不對：{e}"));
                Summary::default()
            }
        };
        summary.card = card;
        let leftovers = get("leftovers")
            .and_then(|v| serde_json::from_value::<Vec<SaidLeftover>>(v.clone()).ok())
            .filter(|list| list.iter().all(SaidLeftover::complete));
        // 讀不懂的當沒交：少了哪幾件由 `gave.rs` 請 AI 補，理由同剩下的事。
        let numbers = |key: &str| {
            let list = get(key).and_then(|v| serde_json::from_value::<Vec<i64>>(v.clone()).ok());
            list.unwrap_or_default()
        };
        let start_check = get("start_check")
            .and_then(|v| serde_json::from_value::<StartCheck>(v.clone()).ok())
            .filter(StartCheck::complete);
        let mut sort_bad = Vec::new();
        let sorted = get("said_sorted").filter(|v| !v.is_null()).map(|v| {
            let rows = good_rows::<SaidSorted>("said_sorted", Some(v), &mut sort_bad);
            for (k, row) in &rows {
                if !SORTS.iter().any(|(code, ..)| *code == row.kind) {
                    let kind = &row.kind;
                    sort_bad.push(format!("said_sorted 第 {k} 筆的 kind 不認得：{kind}"));
                }
            }
            rows.into_iter().map(|(_, row)| row).collect()
        });
        let said_sorted_bad =
            (!sort_bad.is_empty()).then(|| super::chat::cut(&sort_bad.join("；"), PROBLEM_CHARS));
        let (settled, settled_bad) = read_settled(get("settled"));
        let opinion =
            get("opinion").and_then(|v| serde_json::from_value::<Opinion>(v.clone()).ok());
        let said = FormSaid {
            texts,
            summary,
            mockups,
            deleted_tests,
            leftovers,
            chores_done: numbers("chores_done"),
            chores_skipped: numbers("chores_skipped"),
            start_check,
            prevent: PreventSaid::read(get("prevent")),
            said_sorted: sorted.filter(|_| said_sorted_bad.is_none()),
            said_sorted_bad,
            questions,
            settled: settled.filter(|_| settled_bad.is_none()),
            settled_bad,
            opinion,
        };
        (said, bad)
    }

    /// 這張表格講到小事清單的哪幾號。
    pub fn chores_told(&self) -> Vec<i64> {
        let same = self.leftovers.iter().flatten().filter_map(|x| x.same_as);
        let listed = self.chores_done.iter().chain(&self.chores_skipped);
        same.chain(listed.copied()).collect()
    }

    /// 補正過一輪時：這一輪沒交的沿用上一輪的（補正那輪多半只重交改檔清單）。空的清單當沒交。
    /// 文字一種一種看、短句一句一句看、刪掉的測試一個一個看（少記一個，之後 PR 說明就會漏報）；
    /// 使用者的話怎麼分不在這裡合，見 `sort.rs` 的 `keep_last`。
    /// 示意圖、剩下的事與題目是一整組，這一輪有交就整組換；剩下的事裡在交代這一批（`batch`）哪一號、這一輪沒講到那號的留著（要交改完的畫面的格子另外照檔名合，見 `run.rs`）。
    pub fn fill_from(&mut self, before: FormSaid, batch: &[(i64, String)]) {
        /// 上一輪有、這一輪沒再交的排在前面，接這一輪交的；`same` 說哪兩筆是同一個。
        fn add_missing<T>(now: &mut Vec<T>, before: Vec<T>, same: impl Fn(&T, &T) -> bool) {
            let mut all: Vec<T> = before;
            all.retain(|old| !now.iter().any(|new| same(old, new)));
            all.append(now);
            *now = all;
        }
        add_missing(&mut self.texts, before.texts, |a, b| a.kind == b.kind);
        add_missing(&mut self.deleted_tests, before.deleted_tests, |a, b| {
            a.test == b.test
        });
        if self.mockups.is_empty() {
            self.mockups = before.mockups;
        }
        if self.questions.is_empty() {
            self.questions = before.questions;
        }
        // 一批的交代一號一號合：補正那輪常只補漏的那幾號，前面交過的要留著；同一號這一輪說過的，照這一輪。
        let this = self.chores_told();
        for (old, to) in [
            (before.chores_done, &mut self.chores_done),
            (before.chores_skipped, &mut self.chores_skipped),
        ] {
            to.extend(old.into_iter().filter(|n| !this.contains(n)));
        }
        let mine = |n: i64| batch.iter().any(|(id, _)| *id == n);
        match (&mut self.leftovers, before.leftovers) {
            (Some(list), Some(old)) => {
                let told =
                    |x: &SaidLeftover| x.same_as.is_none_or(|n| !mine(n) || this.contains(&n));
                list.extend(old.into_iter().filter(|x| !told(x)));
            }
            // 這一輪沒重交剩下的事，但在別處說了某一號：照這一輪，舊的那件不留。
            (none @ None, Some(mut old)) => {
                old.retain(|x| x.same_as.is_none_or(|n| !mine(n) || !this.contains(&n)));
                *none = Some(old);
            }
            (_, None) => {}
        }
        if self.start_check.is_none() {
            self.start_check = before.start_check;
        }
        if self.prevent.is_none() {
            self.prevent = before.prevent;
        }
        if self.opinion.is_none() {
            self.opinion = before.opinion;
        }
        self.summary.fill_from(before.summary);
    }
}

/// 談定的事的去處，照分類的讀法：有一筆讀不懂就整份當沒交、原因記著（第二個值），由 `settle.rs` 請它補。
fn read_settled(v: Option<&serde_json::Value>) -> (Option<Vec<SaidSettled>>, Option<String>) {
    let mut settle_bad = Vec::new();
    let settled = v.filter(|v| !v.is_null()).map(|v| {
        let rows = good_rows::<SaidSettled>("settled", Some(v), &mut settle_bad);
        for (k, row) in &rows {
            if let Err(why) = row.to() {
                settle_bad.push(format!("settled 第 {k} 筆：{why}"));
            }
        }
        rows.into_iter().map(|(_, row)| row).collect::<Vec<_>>()
    });
    let settled_bad =
        (!settle_bad.is_empty()).then(|| super::chat::cut(&settle_bad.join("；"), PROBLEM_CHARS));
    (settled, settled_bad)
}

/// 把說明卡從 `summary` 拿出來單獨讀：形狀不對當沒交，不能讓整份結果跟著讀不懂。程式填的兩格 AI 寫了也不收。
fn take_card(summary: &mut serde_json::Value) -> Option<Card> {
    let raw = summary.as_object_mut()?.remove(CARD)?;
    let card = serde_json::from_value::<Card>(raw).ok()?;
    let card = Card {
        step: None,
        incomplete: false,
        ..card
    };
    (card != Card::default()).then_some(card)
}

/// 表格裡的一個清單，一筆一筆讀：回讀得懂的（帶第幾筆，從 1 算），讀不懂的寫進 `bad`；沒填是空的。
pub(super) fn good_rows<T: DeserializeOwned>(
    key: &str,
    list: Option<&serde_json::Value>,
    bad: &mut Vec<String>,
) -> Vec<(usize, T)> {
    let Some(list) = list else {
        return Vec::new();
    };
    let Some(list) = list.as_array() else {
        bad.push(format!("{key} 的格式不對：要是清單"));
        return Vec::new();
    };
    let mut out = Vec::new();
    for (v, k) in list.iter().zip(1..) {
        match serde_json::from_value::<T>(v.clone()) {
            Ok(row) => out.push((k, row)),
            Err(e) => bad.push(format!("{key} 第 {k} 筆的格式不對：{e}")),
        }
    }
    out
}

/// 一整組的清單：每一筆都讀得懂、`trouble` 都說沒事才收；有一筆壞就整組不收，壞在哪幾筆寫進 `bad`。
fn whole<T: DeserializeOwned>(
    key: &str,
    list: Option<&serde_json::Value>,
    bad: &mut Vec<String>,
    trouble: impl Fn(&T) -> Option<&'static str>,
) -> Vec<T> {
    let before = bad.len();
    let rows = good_rows::<T>(key, list, bad);
    for (k, row) in &rows {
        if let Some(why) = trouble(row) {
            bad.push(format!("{key} 第 {k} 筆：{why}"));
        }
    }
    if bad.len() > before {
        return Vec::new();
    }
    rows.into_iter().map(|(_, row)| row).collect()
}

/// 讀不懂的結果表（`Line::BadResult`）：哪一格、為什麼，與其他讀得懂的部分（重交時漏掉的拿它補）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BadForm {
    /// 給 AI 照著改，也寫進停下的原因。
    pub problems: Vec<String>,
    pub files: Option<FilesSaid>,
    pub crit: CriteriaSaid,
    pub form: FormSaid,
}

/// 哪一格不合格最多列幾條、一條最多幾個字：原句可能帶 AI 填的整段字，這些會送回給 AI、也寫進停下的原因。
const MAX_PROBLEMS: usize = 20;
const PROBLEM_CHARS: usize = 500;

impl BadForm {
    /// `problems` 至少一條；太多、太長的在這裡截。
    pub fn new(
        mut problems: Vec<String>,
        files: Option<FilesSaid>,
        crit: CriteriaSaid,
        form: FormSaid,
    ) -> BadForm {
        let more = problems.len().saturating_sub(MAX_PROBLEMS);
        problems.truncate(MAX_PROBLEMS);
        for p in &mut problems {
            *p = super::chat::cut(p, PROBLEM_CHARS);
        }
        if more > 0 {
            problems.push(format!("還有 {more} 處"));
        }
        BadForm {
            problems,
            files,
            crit,
            form,
        }
    }
}

/// 怎麼取回 AI 的改動。派工單寫了不認得的字，整份派工單算讀不懂（工人交「沒做完」）。
/// 多一種做法（例如用 git 取回）就多一個值，`collect.rs` 的 `pick` 多一臂。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectKind {
    /// 不取回。
    #[default]
    Off,
    /// 比對這一格開始前後，新增與改過的檔複製進執行資料夾、列清單（`collect.rs`）。
    Copy,
    /// 用控制程式那份的 git 比這一格開始前後的內容、列清單，不複製（內容已經在 git 裡；`collect.rs` 的 `GitChanged`）。
    /// 派工單要帶 `control`。
    Git,
}

impl CollectKind {
    /// 是不是「不取回」（寫派工單時這個值不寫出來，舊版工人讀到的跟改前一樣）。
    pub fn is_off(&self) -> bool {
        *self == CollectKind::Off
    }
}

/// 起 AI 的方式有哪幾種。派工單寫了不認得的字，整份派工單算讀不懂（工人交「沒做完」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiKind {
    /// 測試用的假 AI（`foreman fake-ai`）。
    #[default]
    Fake,
    /// 真的 Claude Code（`foreman run --ai claude`），怎麼起、怎麼判見 `claude.rs`。
    ClaudeCode,
}

/// AI 要怎麼啟動。資料夾與環境變數哪一種 AI 都照做；指令後面要再接什麼由那一種自己決定（`launch.rs`）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Launch {
    /// 舊版控制程式寫的派工單沒有這欄，當假 AI。
    #[serde(default)]
    pub kind: AiKind,
    /// 第一個是程式，其餘是固定帶的參數（Claude Code 那一種只准寫程式，參數由 `claude.rs` 組）。
    pub argv: Vec<String>,
    /// 要加的環境變數。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// 要從 AI 的環境拿掉的變數名。先拿掉、再加：同名以加的為準。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_remove: Vec<String>,
    /// AI 的工作資料夾；沒寫是執行資料夾。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    /// AI 每個動作先問控制程式准不准（`crate::guard`）。Claude Code 那一種沒帶就不起 AI（`claude.rs` 的 `argv`）：
    /// 舊版控制程式寫的派工單不會變成沒擋就跑。假 AI 沒帶照舊、帶了就先演註冊（`fake_ai.rs`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<crate::guard::GuardSpec>,
    /// 不把自己寫的規則給 Claude Code 的模型判斷看（`guard/model.rs`）。只有測試環境開得了（`cmd_run::no_model_rules`）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_model_rules: bool,
}

/// 回報：工人整檔換掉，每次 `seq` 加一。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Beat {
    pub format: u32,
    pub seq: u64,
    pub at: Millis,
    pub ai_alive: bool,
    /// AI 最後一次有輸出（不含「維持連線」）是幾點；還沒有過是空的。
    pub last_output_at: Option<Millis>,
    /// 這次執行起 AI 前讀到的訂閱帳號（`Launcher::account_from`）；讀不到是空的。控制程式只記第一次讀到的。
    /// 做到一半換的不在這裡，看 `account_switch.rs`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// AI 最近一次報的額度（`Quota`）；還沒報過是空的。控制程式拿它更新帳號用量（有變才寫）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota: Option<Quota>,
    /// 現在在做什麼：AI 最後一段話的第一行（還沒說過話時是最後一個工具呼叫的說明），工人截好長度（`run.rs` 的 `DOING_CHARS`）。
    /// 控制程式有變才寫 `runs.doing`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<String>,
    /// AI 開場時報的模型（`Note::Model`，這次執行第一次報的）；還沒報、沒寫是空的。控制程式只記第一次讀到的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// 派工單寫的模型（步驟表那格原樣）；只在有 `model` 時帶，步驟表沒寫就空著。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_asked: Option<String>,
    /// 同一個動作得到同樣結果、出現 2 次以上的種類，次數多的在前、最多 `repeat::REPORT_KINDS` 種（`repeat.rs` 數的）。
    /// 控制程式看到某一種滿 `stall::REPEAT_MIN` 次就派人看有沒有卡住。新的選填欄位，舊版控制程式略過它，不加 `FORMAT`。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repeats: Vec<super::repeat::Repeat>,
}

/// 結果：只寫一次。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finish {
    pub format: u32,
    /// 只有在派工單讀不懂時是空的（那時工人不知道編號；讀的人照資料夾本來就知道是哪一次）。
    pub run: Option<u64>,
    pub outcome: Outcome,
    /// 這次 AI 用的對話編號（AI 報了才有）。給人從結果查是哪一段對話，控制程式不看。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    /// Claude Code 自己回報出錯時的原值。`claude-check` 靠它分「沒驗成」與「沒過」，不讀原因字串；控制程式派工不看。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_error: Option<AiError>,
    /// 開場那行寫的登入方式（訂閱是 `none`）。`claude-check` 第 1 項看。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_source: Option<String>,
    /// 工人收到結果行的時間。`claude-check` 第 6 項拿它算交了結果之後等了多久。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_line_at: Option<Millis>,
    /// AI 交的「做了什麼、改了哪些檔」（補正過的話是最後一輪交的）。給人查，控制程式不看。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_said: Option<FilesSaid>,
    /// 拿 AI 交的改檔清單對取回的清單的結果（`compare.rs`）。給人查，控制程式只看 `outcome`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_check: Option<FilesCheck>,
    /// AI 交的完成條件（補正過的話是最後一輪交的）。控制程式只在派工單要它交時才讀（`watch.rs` 的 `event_of`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub criteria_said: Option<Vec<String>>,
    /// AI 逐條判的結果，抄的原文工人比過了。控制程式只在派工單要它判時才讀。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub criteria_check: Option<Vec<SaidCheck>>,
    /// 逐條判照的是第幾版完成條件（派工單帶的那版）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub criteria_version: Option<u32>,
    /// 補正過時，第一輪抄的完成條件跟原文差在哪（給人查）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quote_first_gaps: Vec<String>,
    /// 跟回報裡的同一個帳號。結果檔也帶：AI 在兩輪巡查之間就交結果時，控制程式收到結果就不讀回報了，
    /// 只靠回報的話那一次的帳號記不上。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// 跟回報裡的同兩個。結果檔也帶的理由同 `account`：AI 很快就做完時只剩這裡記得到。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_asked: Option<String>,
    /// AI 一起交的文字、短句、示意圖、刪掉的測試、題目；五樣都沒交就沒有這欄。補正過時每一樣取最後一次有交的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<FormSaid>,
    /// 要交示意圖的格子：每張的檔名、指紋、長寬，工人量的（`gave.rs`）。沒交齊、不要交的格子是空的。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mockup_files: Vec<Image>,
    /// 以後怎麼防的答案，工人查過、證據檔也放好了（`worker/prevent.rs`）；沒問、沒交齊是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prevent: Option<Prevented>,
    /// AI 放進 `foreman-to-user/`、工人已經複製到暫存處 `files/` 的檔名（`gave.rs`）。巡查放進產出資料夾。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to_user: Vec<String>,
    /// 對話快滿、Claude Code 自己把前面整理成摘要的次數（`Note::Compacted`）。`claude-check` 第 8 項看；控制程式派工不看。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub compactions: u32,
    /// 這次執行沒帶自己寫的規則（`Launch::no_model_rules`）。給人查，控制程式不看。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_model_rules: bool,
    /// 撞額度的那一份（結果是 `QuotaHit` 時一定有），沒撞就是最後一次報的額度；都沒有是空的。
    /// 控制程式拿它記帳號用量；結果是 `QuotaHit` 時再照它停帳號（`Quota::stop_until`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota: Option<Quota>,
    /// 盯著的檔變了時頁頂那一句（`guard::prints`）：控制程式跟「停下」同一筆開提醒。沒變是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<String>,
    /// 這次執行的起點比過了。沒寫（被砍、舊的結果檔、派工單沒有 `watch`）是沒比過：下一次開始前補比。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compared: bool,
    /// 這次執行工人自己處理過、沒有停下的事，一件一句（結果讀不懂請 AI 重交、完成條件寫了提交編號請 AI 改寫、請 AI 補證據、補過還站不住的「達到」當成看不出來、改寫那一輪沒交好用改寫之前那份、連不上伺服器隔一下接著做）。做成了也留著，查得到多常發生；
    /// 控制程式派工不看，`claude-check` 第 10～12 項拿它註記。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub again: Vec<String>,
    /// 停下只因為 AI 交的結果讀不懂（請它重交過、或沒辦法請它重交）；改動也取不回來的不算。
    /// `claude-check` 靠它認出「可能只是失手」、再試一次，不讀原因的字；控制程式派工不看。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unreadable: bool,
}

/// AI 報的額度，照 Claude Code 的額度事件（`rate_limit_event` 的 `rate_limit_info`）抄：最上層的狀態與重算時間、每一段用了幾成。
/// 撞額度但不是額度事件說的（結果行 429、助手訊息寫用量上限）時由工人補一份，`status` 寫 `rejected`、段落沿用上一份。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quota {
    /// 最上層的狀態原值：`allowed`、`allowed_warning`、`rejected`，或沒見過的字。
    pub status: String,
    /// 最上層寫的重算時間（毫秒）；沒寫是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<Millis>,
    /// 最上層說的是哪一段（`rateLimitType` 原值，`five_hour`、`seven_day`…）；沒寫是空的。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<String>,
    /// 每一段（`five_hour`、`seven_day`，多給別段照收）；Claude Code 沒給的段就沒有。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub windows: BTreeMap<String, QuotaWindow>,
    /// 判成撞額度的那一行原文前 200 字（給人看是怎麼判的）。
    pub raw: String,
}

/// 額度的一段：用了百分之幾（Claude Code 給 0.23，存 23；可能超過 100）、幾點重算、這一段自己的狀態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotaWindow {
    pub used: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// 最上層狀態寫這兩個才算沒被拒（Claude Code 的說明：每一段自己的狀態不算，最上層說了算）。
pub const QUOTA_OK: [&str; 2] = ["allowed", "allowed_warning"];

impl Quota {
    /// 被拒了：最上層狀態不是 `QUOTA_OK` 其中一個（沒見過的字也算，一律先停）。
    pub fn refused(&self) -> bool {
        !QUOTA_OK.contains(&self.status.as_str())
    }

    /// 帳號停到幾點：狀態是 `rejected` 時取最上層的重算時間，沒有就取狀態是 `rejected` 那一段的（多段取最晚的）；
    /// 都沒有、或狀態是沒見過的字，回空的（要人看過、跑 `foreman account release` 才放開）。
    pub fn stop_until(&self) -> Option<Millis> {
        if self.status != "rejected" {
            return None;
        }
        self.resets_at.or_else(|| {
            (self.windows.values())
                .filter(|w| w.status.as_deref() == Some("rejected"))
                .filter_map(|w| w.resets_at)
                .max()
        })
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde 的 skip_serializing_if 一定傳參考"
)]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// 一個檔是新增、改過還是刪掉。取回的清單（`collect.rs`）與 AI 交的清單用同一份。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Added,
    Modified,
    Deleted,
}

impl Change {
    /// 給人看的字。
    pub fn word(self) -> &'static str {
        match self {
            Change::Added => "新增",
            Change::Modified => "改過",
            Change::Deleted => "刪掉",
        }
    }
}

/// AI 交結果時一起交的「做了什麼、改了哪些檔」。路徑照 AI 寫的原樣記，整理在 `compare.rs`。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FilesSaid {
    pub did: String,
    pub files: Vec<SaidFile>,
    /// 底下有一大批跑指令順便產生的檔、不一個一個列的資料夾。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bulk_dirs: Vec<String>,
}

/// AI 說它改過的一個檔。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidFile {
    pub path: String,
    pub change: Change,
}

/// 對照的結論。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// 對上了。
    Matched,
    /// 對不上，`gaps` 寫差在哪。
    Gaps,
    /// 沒對（為什麼寫在 `why`）。
    NotChecked,
}

/// AI 交的改檔清單跟取回的清單對照的結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilesCheck {
    pub verdict: Verdict,
    /// 一句話：對上了、對不上幾處、為什麼沒對。
    pub why: String,
    /// 對不上的一共幾處（`gaps` 最多列 20 條）。
    #[serde(default)]
    pub gap_count: u32,
    /// 對不上的逐條，照路徑排序；超過 20 條時最後一條是「還有 N 處」。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<String>,
    /// 工人看不到實際有沒有改的路徑（資料夾外、`.git` 底下、取回的清單上路徑不是 UTF-8 的），不算對不上。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unverifiable: Vec<String>,
    /// 靠 `bulk_dirs` 交代掉、沒一個一個列的檔。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bulk_covered: Vec<String>,
    /// `bulk_dirs` 裡底下沒有任何改動的（只記，不算對不上）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bulk_unused: Vec<String>,
    /// 對了幾輪（補正過是 2）。
    #[serde(default)]
    pub rounds: u32,
    /// 補正過時，第一輪對不上的逐條。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub first_gaps: Vec<String>,
}

impl FilesCheck {
    /// 沒對，原因 `why`。
    pub fn not_checked(why: &str) -> FilesCheck {
        FilesCheck {
            verdict: Verdict::NotChecked,
            why: why.to_string(),
            gap_count: 0,
            gaps: Vec::new(),
            unverifiable: Vec::new(),
            bulk_covered: Vec::new(),
            bulk_unused: Vec::new(),
            rounds: 0,
            first_gaps: Vec::new(),
        }
    }
}

/// Claude Code 自己回報出錯時結果行的原值（照抄，不翻譯），加上同一段輸出裡最後一次不是 `allowed` 的額度狀態。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AiError {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtype: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_error_status: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_failure_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<String>,
    /// 停下的種類：伺服器或連線出錯、沒登入都是 `api_error`。模型判斷沒開著時不抄，這一欄是空的；停下的原因照樣印得出原值。
    /// 檢查新版 Claude Code 時也沒開著，那時斷線會記成「這版不能用」而不是「沒查成」：照樣用舊版、首頁會提醒，先不改。
    /// 什麼時候回來改：停下的原因真的看到斷線、又沒開模型判斷時。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_reason: Option<String>,
    /// 沒有狀態碼時是哪一種（`connection_failed`、`no_credential`…）；有狀態碼時 Claude Code 不寫。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_error: Option<String>,
}

impl AiError {
    /// 連不上伺服器、或伺服器自己出錯（等一下多半會好）時，回給人看的一句；其他回 `None`。
    /// 沒登入（`no_credential`）跟斷線只差 `api_error` 那一欄；沒見過的字一律不算，不亂試。
    /// 這幾種長相是 2026-12-24 用 2.1.358 接本機假伺服器錄的，`stream_idle_timeout` 是同月真的發生過的。
    /// 什麼時候加：停下的原因印出 `terminal_reason=api_error`、`api_error` 是別的字，而且查出來是斷線。
    pub fn outage(&self) -> Option<String> {
        if self.startup_failure_reason.is_some()
            || self.terminal_reason.as_deref() != Some("api_error")
        {
            return None;
        }
        match (self.api_error_status, self.api_error.as_deref()) {
            (Some(s @ 500..=599), _) => Some(format!("API {s}")),
            (
                None,
                Some(
                    "connection_failed"
                    | "unexpected_response"
                    | "request_timeout"
                    | "stream_idle_timeout",
                ),
            ) => Some("連線斷了".to_string()),
            _ => None,
        }
    }
}

/// AI 的一行輸出裡，結果檔要照抄的原值（`Launcher::notes`）。工人只記、不判。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    /// 開場那行的登入方式。
    ApiKeySource(String),
    /// 開場那行寫的模型（真正的版本，例如 `claude-opus-5-6`）。
    Model(String),
    /// 額度狀態不是 `allowed`（值照抄）。
    RateLimited(String),
    /// 結果行是 Claude Code 自己回報出錯。
    AiError(AiError),
    /// 對話快滿，Claude Code 自己把前面整理成摘要了一次。
    Compacted,
    /// 額度事件（每一筆都抄；被拒的同一行另外還有 `RateLimited`）。
    Quota(Quota),
    /// 不是額度事件、但看得出撞了額度的一行（結果行出錯而且狀態碼 429、助手訊息寫用量上限）：
    /// `raw` 是那一行原文前 200 字，`resets_at` 是那一行有寫的重算時間（毫秒）。
    QuotaRefused {
        raw: String,
        resets_at: Option<Millis>,
    },
}

/// AI 交的結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    Passed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        children: Option<Vec<ChildSpec>>,
    },
    Failed {
        reason: String,
    },
    Broken {
        reason: String,
    },
    /// 撞到額度，工人當場把 AI 收掉、沒交結果（派工單 `quota_pause` 開著才有）。哪個額度、到幾點在 `Finish::quota`。
    QuotaHit,
    /// AI 停下來問你；題目在結果檔 `said` 那份（`FormSaid::questions`），照問的順序。
    Asking,
}

/// 讀一個訊息檔出錯。檔不在不算錯（回 `Ok(None)`）。
#[derive(Debug)]
pub enum ReadError {
    /// 讀檔本身出錯。
    Io(std::io::Error),
    /// 內容讀不懂：不是合法 JSON、少欄位、格式號不認得。`head` 是原文前 200 個字。
    Bad { why: String, head: String },
}

impl ReadError {
    /// 再讀一次也不會好：內容讀不懂，或那個位置不是一般的檔（被換成管道、資料夾、連結）。
    pub fn is_final(&self) -> bool {
        match self {
            ReadError::Bad { .. } => true,
            ReadError::Io(e) => is_odd(e),
        }
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Io(e) if is_odd(e) => write!(f, "{e}"),
            ReadError::Io(e) => write!(f, "讀不到：{e}"),
            ReadError::Bad { why, head } if head.is_empty() => write!(f, "{why}"),
            ReadError::Bad { why, head } => write!(f, "{why}；原文開頭：{head}"),
        }
    }
}

/// 一段字的前 200 個字（照字數，不照位元組，中文不會被切半）。
pub fn head(text: &str) -> String {
    text.chars().take(HEAD_CHARS).collect()
}

// ---- 下半：放進執行資料夾 ----

/// 一次執行的資料夾：`<root>/j<工作>-r<執行編號>`。
pub fn run_dir(root: &Path, job: JobId, run: u64) -> PathBuf {
    root.join(format!("j{job}-r{run}"))
}

/// 寫派工單（資料夾不在會先建）。
pub fn write_order(dir: &Path, order: &Order) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    // 不等磁碟：派工單只給工人讀，停電時工人也一起沒了；重開後派工單是空的、讀不懂或開始時間對不上，
    // 起工人前會搬開重寫一張（watch.rs `try_start` 第 5 步，tests/watch_tick.rs 第 25、63 列守）。
    // 等的話每起一個工人要等一次磁碟，別的程式塞磁碟時一輪會被拖慢。
    write_json_unsynced(dir, ORDER_FILE, order)
}

pub fn write_beat(dir: &Path, beat: &Beat) -> std::io::Result<()> {
    write_json(dir, BEAT_FILE, beat)
}

/// 寫結果。控制程式那一側的測試扮演工人時也用這個，不另外手拼格式。
pub fn write_finish(dir: &Path, finish: &Finish) -> std::io::Result<()> {
    write_json(dir, RESULT_FILE, finish)
}

pub fn read_order(dir: &Path) -> Result<Option<Order>, ReadError> {
    read_json(dir, ORDER_FILE, FORMAT)
}

pub fn read_beat(dir: &Path) -> Result<Option<Beat>, ReadError> {
    read_json(dir, BEAT_FILE, FORMAT)
}

pub fn read_finish(dir: &Path) -> Result<Option<Finish>, ReadError> {
    read_json(dir, RESULT_FILE, FORMAT)
}

/// 寫一句插話（`say/<編號>.json`，資料夾不在會先建）。同名已在就不寫、回 `false`：控制程式重開後重寫同一句，
/// 工人看到的還是同一個檔。不等磁碟：停電時工人跟 AI 也一起沒了，那句 `delivered_at` 還是空的，下一次叫 AI 帶走。
pub fn write_say(dir: &Path, line: &ChatLine) -> std::io::Result<bool> {
    let say = dir.join(SAY_DIR);
    let name = format!("{}.json", line.id);
    if say.join(&name).exists() {
        return Ok(false);
    }
    std::fs::create_dir_all(&say)?;
    let file = SayFile {
        format: FORMAT,
        line: line.clone(),
    };
    write_json_unsynced(&say, &name, &file).map(|()| true)
}

/// 讀 `say/` 底下每一句，照編號排。讀不懂的檔不擋別句，原因放第二個值（工人印一行）。資料夾不在是空的。
pub fn read_says(dir: &Path) -> (Vec<ChatLine>, Vec<String>) {
    let say = dir.join(SAY_DIR);
    let Ok(entries) = std::fs::read_dir(&say) else {
        return (Vec::new(), Vec::new());
    };
    let (mut lines, mut bad) = (Vec::new(), Vec::new());
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // 暫存檔（`.名字.tmp`）是寫到一半的，不讀。
        if name.starts_with('.') || !name.ends_with(".json") {
            continue;
        }
        match read_json::<SayFile>(&say, &name, FORMAT) {
            Ok(Some(f)) => lines.push(f.line),
            Ok(None) => {}
            Err(e) => bad.push(format!("{name}：{e}")),
        }
    }
    lines.sort_by_key(|l| l.id);
    (lines, bad)
}

pub fn write_heard(dir: &Path, heard: &HeardFile) -> std::io::Result<()> {
    write_json(dir, HEARD_FILE, heard)
}

pub fn read_heard(dir: &Path) -> Result<Option<HeardFile>, ReadError> {
    read_json(dir, HEARD_FILE, FORMAT)
}

/// AI 說的一段接在 `ai-said.jsonl` 後面（一次寫一整行）。
pub fn append_ai_said(dir: &Path, said: &AiSaid) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(said).map_err(std::io::Error::other)?;
    line.push(b'\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(AI_SAID_FILE))?
        .write_all(&line)
}

/// 讀 `ai-said.jsonl` 每一段。沒換行結尾的最後一行是還在寫的，不算；其他讀不懂的行回錯（寫明第幾行）。檔不在是空的。
pub fn read_ai_said(dir: &Path) -> Result<Vec<AiSaid>, String> {
    let text = match read_text(dir, AI_SAID_FILE, RUN_FILE_MAX) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("讀不到 {AI_SAID_FILE}：{e}")),
    };
    let done = text.rfind('\n').map_or("", |end| &text[..end]);
    done.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            serde_json::from_str(l)
                .map_err(|e| format!("{AI_SAID_FILE} 第 {} 行讀不懂：{e}", i + 1))
        })
        .collect()
}

/// 先寫同資料夾的 `.<名字>.tmp`、寫完 `sync_all`、再改名：讀的人不會讀到寫一半的，
/// 寫的人死在哪一刻都不會留下半個檔。暫存檔名固定：同一個資料夾同時只有一個寫的人（見 `run.rs` 檔頭）。
pub(crate) fn write_json<T: Serialize>(dir: &Path, name: &str, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    let tmp = dir.join(format!(".{name}.tmp"));
    let mut file = read_file::new_tmp(&tmp)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    std::fs::rename(&tmp, dir.join(name))
}

/// 同 `write_json`，但不 `sync_all`：改名之後讀的人照樣不會讀到寫一半的，只是停電時可能留下空的或不完整的檔。
/// 只給停電後會整個重寫的檔用（派工單、重試時的 `retry.json`）。
pub(crate) fn write_json_unsynced<T: Serialize>(
    dir: &Path,
    name: &str,
    value: &T,
) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    let tmp = dir.join(format!(".{name}.tmp"));
    read_file::new_tmp(&tmp)?.write_all(&bytes)?;
    std::fs::rename(&tmp, dir.join(name))
}

/// 讀執行資料夾裡一個檔的全文。AI 改得到這些檔，一律經 `read_regular`：換成管道、連結、無底的檔都馬上回錯，不會卡住。
/// 太大、不是文字回 `InvalidData`。
pub(crate) fn read_text(dir: &Path, name: &str, max: u64) -> std::io::Result<String> {
    read_file::text(read_regular(&dir.join(name), max)?.0)
}

/// 讀 `dir` 裡的 `name`，格式號要是 `format`。
pub(crate) fn read_json<T: DeserializeOwned>(
    dir: &Path,
    name: &str,
    format: u32,
) -> Result<Option<T>, ReadError> {
    read_json_up_to(dir, name, format, RUN_FILE_MAX)
}

/// 同 `read_json`，上限由呼叫的人給：只有巡查不讀、正常就會很大的檔用（`collect.rs` 開始前的樣子）。
pub(crate) fn read_json_up_to<T: DeserializeOwned>(
    dir: &Path,
    name: &str,
    format: u32,
    max: u64,
) -> Result<Option<T>, ReadError> {
    let text = match read_text(dir, name, max) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            return Err(bad(e.to_string(), ""));
        }
        Err(e) => return Err(ReadError::Io(e)),
    };
    // 先只看格式號：號碼不認得時，後面的欄位長什麼樣都不該拿來猜。
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| bad(format!("不是合法 JSON：{e}"), &text))?;
    match value.get("format").and_then(serde_json::Value::as_u64) {
        Some(n) if n == u64::from(format) => {}
        Some(n) => return Err(bad(format!("格式號 {n} 不認得（認得 {format}）"), &text)),
        None => return Err(bad("沒有格式號".to_string(), &text)),
    }
    serde_json::from_value(value)
        .map(Some)
        .map_err(|e| bad(format!("欄位不對：{e}"), &text))
}

fn bad(why: String, text: &str) -> ReadError {
    ReadError::Bad {
        why,
        head: head(text),
    }
}
