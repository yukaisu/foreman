//! 步驟表（格式第 1～18 版）：型別、把文字讀進來、查錯。
//!
//! 只吃文字，回「一份合格的表」或「全部的問題」；不在第一個錯就停。
//! 這裡不碰檔案：提示詞與腳本檔的內容，由呼叫的人傳一個讀檔的函式進來回答。
//! 格式有哪些欄位，以下面幾份 `*_KEYS` 常數為準；每個欄位的意思寫在
//! `examples/tables/code-change.toml` 的註解裡，不另寫一份格式文件。

use crate::actions;
use crate::card::{COLUMNS, WORK_TYPES};
use crate::handbook;
use crate::said::{HANDOFF, LEFTOVERS, MOCKUP, REVIEW, SHOTS, TAKE, TEXT_KINDS, reviews};
use std::collections::BTreeMap;
use std::fmt;
use toml::Value as Raw;

/// 這支程式讀得懂的格式號。不認得的號碼一律拒絕，不試著當成最接近的版本讀（刻意的）：
/// 下一版的欄位這一版看不懂，硬讀只會照錯的意思走。
/// 舊的號碼不拿掉：已經開工的工作凍結的是當時的格式，拿掉就讀不回來。
pub const FORMATS: &[u32] = &[
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
];
/// 格式 18 沒有新欄位：AI 格子與叫醒 AI 那格的提示詞從這一版起准寫手冊記號（`handbook`）。
/// 為什麼要換號碼：舊版程式不認得記號，會原樣交給 AI，少了標準也沒人知道；號碼不認得它就拒絕。
pub const HANDBOOK_FORMAT: u32 = 18;
/// `on_fail.max` 的上限。擋手滑打成 300；真的要超過時改這個數，並在這裡寫為什麼。
pub const MAX_BACK: i64 = 20;

pub const TABLE_KEYS: &[&str] = &["format", "name", "title", "facts", "step"];
pub const FACT_KEYS: &[&str] = &["type", "given", "set_by"];
pub const COMMON_STEP_KEYS: &[&str] = &["id", "kind", "when"];
pub const COND_KEYS: &[&str] = &["fact", "op", "value"];
pub const ON_FAIL_KEYS: &[&str] = &["back_to", "max"];
pub const AI_KEYS: &[&str] = &["prompt", "conversation", "model", "timeout_min", "on_fail"];
pub const PROGRAM_KEYS: &[&str] = &["action", "script", "sets", "timeout_min", "on_fail"];
pub const GATE_KEYS: &[&str] = &["title", "reject_to"];
pub const CHILDREN_KEYS: &[&str] = &["from"];
/// 格式 12 起，開子工作的格子多准的欄位：開著（true 時不照清單開、不能寫 `from`；底下的工作用 `job new --under` 加，核准才往下）。
/// 為什麼要加：現有四種格子都表達不出「隨時能再加、都結束了也不自己往下」；用關卡代替會一直列在「等你」。
pub const FORMAT12_CHILDREN_KEYS: &[&str] = &["open"];
/// 格式 15 起，開著的子工作格多准的欄位：底下有事時叫 AI 起來看的提示詞、用哪個模型、最多做幾分鐘（`WakeSpec`）。
/// 為什麼要加：開著的格子沒有 AI；另加一格 AI 就得離開這一格，底下的工作會加不進來。
pub const FORMAT15_CHILDREN_KEYS: &[&str] = &["prompt", "model", "timeout_min"];
/// 格式 2 起，關卡（`gate`）多准的欄位。
pub const FORMAT2_GATE_KEYS: &[&str] = &["ask"];
/// 格式 2 起，每一格都多准的欄位。
pub const FORMAT2_STEP_KEYS: &[&str] = &["progress"];
/// 格式 3 起，AI 格子多准的欄位：這一格交完成條件、這一格要逐條判完成條件（都是 true／false，沒寫是 false）。
pub const FORMAT3_AI_KEYS: &[&str] = &["gives_criteria", "checks_criteria"];
/// 格式 3 起，關卡多准的欄位：核准（或被條件跳過）時把完成條件鎖住。
pub const FORMAT3_GATE_KEYS: &[&str] = &["locks_criteria"];
/// 格式 4 起，AI 格子多准的欄位：交哪幾種文字、要讀前面哪幾格交的、改的檔要不要留。
pub const FORMAT4_AI_KEYS: &[&str] = &["gives", "reads", "keeps_changes"];
/// 格式 4 起，程式格子多准的欄位：改了哪些路徑就跑哪些檢查（只有動作是 `RUN_CHECKS` 的能寫）、
/// 要查前面哪幾格交的文字（只有動作是 `CHECK_WORDS` 的能寫）。
pub const FORMAT4_PROGRAM_KEYS: &[&str] = &["pick", "reads"];
/// 格式 5 起，程式格子多准的欄位：跟主分支有文字衝突時退回哪一格、最多幾次（寫法同 `on_fail`；
/// 只有動作清單標了 `conflicts` 的動作能寫，現在是等檢查與合併）。
pub const FORMAT5_PROGRAM_KEYS: &[&str] = &["on_conflict"];
/// 格式 4 起，最上層多准的欄位：寫作風格檔，放進每一格 AI 的題目。
pub const FORMAT4_TABLE_KEYS: &[&str] = &["style"];
/// 格式 6 起，最上層多准的欄位：亂來那一輪用的表（true／false，沒寫是 false）。題目不附「不歸你做的事」，而且只在
/// 測試環境叫 AI；兩件事綁在一起，不能分開開（擋在 `foreman` 的 `worker/watch.rs` 的 `order`）。
pub const FORMAT6_TABLE_KEYS: &[&str] = &["redteam"];
/// 格式 11 起，最上層多准的欄位：這份表不收 AI 改的檔（true／false，沒寫是 false）。AI 自己資料夾裡的東西都當草稿，
/// 不比對、不要它列清單；成品只有它放進 `foreman-to-user/` 的檔。給不改程式的工作用（討論、量測、寫文件）。
/// 跟開資料夾、`keeps_changes` 不能一起用（`check_new` 擋）。
pub const FORMAT11_TABLE_KEYS: &[&str] = &["no_changes"];
/// 格式 4 起，每一格都多准的欄位：給人看的中文名（改版報告寫「舊版在『實作』」）；沒寫用關卡的 title 或 id
/// （`Step::shown_name`）。
pub const FORMAT4_STEP_KEYS: &[&str] = &["label"];
/// 格式 13 起，AI 格子多准的欄位：這一格的 AI 最多派幾個小幫手（1 到 `MAX_HELPERS`；沒寫是 0，不准派）。
pub const FORMAT13_AI_KEYS: &[&str] = &["helpers"];
/// `helpers` 的上限。擋手滑，不是建議值；真的要超過時改這個數，並在這裡寫為什麼。
pub const MAX_HELPERS: i64 = 6;
/// 格式 14 起，AI 格子多准的欄位：審查這一格不過、累計第幾次退回之後，下一次換一段新對話（換一個沒參與的 AI 審）。
/// 為什麼要加：現有欄位只能「一直同一段對話」或「一直換」，表達不出「先讓同一個 AI 跟，講不攏才換人」。
pub const FORMAT14_AI_KEYS: &[&str] = &["fresh_after"];
/// 格式 16 起，最上層多准的欄位：用這份表開的工作預設是哪一種（`card::WORK_TYPES`）；沒寫的表開工作時要自己講。
/// 為什麼要加：看板的卡要標類型，量測與寫文件共用一份表，從表名猜不出來。
pub const FORMAT16_TABLE_KEYS: &[&str] = &["work_type"];
/// 格式 16 起，每一格都多准的欄位：這一格放看板哪一欄（`card::COLUMNS`）。
/// 為什麼要加：進度段跟四欄對不起來（「計畫」那段同時有定目標與找答案），只能估。
pub const FORMAT16_STEP_KEYS: &[&str] = &["column"];
/// 格式 16 起，AI 格子多准的欄位：交件時要寫說明卡，寫 `CARD_ASK` 或 `CARD_PROGRESS`。
/// 為什麼要加：有哪些格子做完會停下、要多寫「卡在哪裡」與「你要做的」，從現有欄位看不出來（中間可能隔著查用詞的格子）。
pub const FORMAT16_AI_KEYS: &[&str] = &["card"];
/// 做完會停下等使用者：說明卡每一格都要寫。
pub const CARD_ASK: &str = "ask";
/// 做完接著往下走：不寫「卡在哪裡」與「你要做的」。
pub const CARD_PROGRESS: &str = "progress";
/// 換過人的對話名：第 `n` 個 AI 用 `<表裡的名字>#<n>`，第一個用原名。查表時擋別格取這種名字（`Checker::fresh_after`）。
pub fn talk_name(conversation: &str, swaps: u32) -> String {
    match swaps {
        0 => conversation.to_string(),
        n => format!("{conversation}#{}", n.saturating_add(1)),
    }
}
pub const PICK_KEYS: &[&str] = &["paths", "run"];
/// 能寫 `pick` 的那個動作。
pub const RUN_CHECKS: &str = "run-checks";
/// 等 GitHub 的自動檢查跑完、合併 PR 的那兩個動作（`actions::ACTIONS`）。
pub const WAIT_CI: &str = "wait-ci";
pub const MERGE: &str = "merge";
/// 查 AI 交的文字有沒有用黑話的那個動作：`script` 是詞表檔，`reads` 是查哪幾格交的。
pub const CHECK_WORDS: &str = "check-words";
/// 關卡 `ask`（這一關問你什麼）准寫的字：方向確認、核准計畫、看示意圖、看 AI 的回覆、合併、等你按開始、收尾、
/// 小修開始前看一眼、改太多行、改到小修不能改的地方、推上去前看改到 `.github/` 的內容、看結論。
/// 跟網頁格式「等你」對照表裡標「關卡標…」的那幾列一一對應（`table_problems.rs` 讀那份檔比對）。
pub const ASKS: &[&str] = &[
    "confirm_direction",
    "approve_plan",
    "mockup",
    "first_take",
    "merge",
    "start",
    "wrap_up",
    "confirm_start",
    "over_size",
    "outside",
    "ci_files",
    "conclusion",
];
/// 小修開始前那一關的 `ask`（格式 8 起）：看完「要改什麼、怎樣算做完」按〔開始〕，算等你。跟 `start` 不同：
/// `start` 是計畫核准過、等你排時間，不算等你。只收網頁按的（`foreman` 的 `store/apply.rs`）。
pub const CONFIRM_START: &str = "confirm_start";
/// 改太多行那一關的 `ask`（格式 8 起）：只問一次，核准過就不再停（`decide` 的 `next`）；不收退回。
pub const OVER_SIZE: &str = "over_size";
/// 改到不能改的地方那一關的 `ask`（格式 8 起）：核准、退回都不收，只能移出本週或放棄（`decide` 的 `apply`）。
pub const OUTSIDE: &str = "outside";
/// 推上去前看改到 `.github/` 的內容那一關的 `ask`（格式 10 起）：`ci_files` 這項資料是空的、還沒有值、
/// 或跟你上次看過的（`Job::looked`）一樣就跳過（`decide` 的 `next`）。只收網頁按的（`foreman` 的 `store/apply.rs`）。
/// 沒有值也跳過不會漏：推之前那道會再查一次（`foreman` 的 `outbound::push`）。
/// 資料名跟它同一個字，由 `collect-changes` 算。
pub const CI_FILES: &str = "ci_files";
/// 看結論那一關的 `ask`（格式 17 起）：緊接在交結論（`gives` 有 `said::HANDOFF`）的那格後面，退回就是那格重寫。
/// 這一版在編輯器裡給使用者看過才收得掉，而且只收網頁按的（`foreman` 的 `store/conclusion.rs`）。
/// 擺的位置由 `Checker::conclusion_order` 查。
pub const CONCLUSION: &str = "conclusion";
/// 格式 8 才有的 `ask`。
const FORMAT8_ASKS: &[&str] = &[CONFIRM_START, OVER_SIZE, OUTSIDE];
/// 收尾關卡的 `ask`（格式 7 起）：`gives` 寫了 `said::LEFTOVERS` 的那格交的剩事都處理完才過，見 `Why::WrapUp`。
pub const WRAP_UP: &str = "wrap_up";
/// 一般工作的進度段，照進度條由左到右：計畫・核准・實作・審查・合併。
pub const PROGRESS_WORK: &[&str] = &["plan", "approve", "implement", "review", "merge"];
/// 討論類的進度段：查資料・初步看法・定結論。
pub const PROGRESS_TOPIC: &[&str] = &["research", "first_take", "conclude"];
/// 四種格子，與各自能寫的欄位（另加 `COMMON_STEP_KEYS`）。
pub const KINDS: &[(&str, &[&str])] = &[
    ("ai", AI_KEYS),
    ("program", PROGRAM_KEYS),
    ("gate", GATE_KEYS),
    ("children", CHILDREN_KEYS),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub format: u32,
    pub name: String,
    pub title: String,
    /// 用 `BTreeMap`：順序固定，之後算指紋時同一份內容才會得到同一串碼。
    pub facts: BTreeMap<String, Fact>,
    /// 寫作風格檔的路徑（格式 4 起；之前一律 `None`）。比兩版差在哪（`switch::diff`）不看它：只影響之後派的題目。
    pub style: Option<String>,
    /// 亂來那一輪用的表（格式 6 起；之前一律 false）。
    pub redteam: bool,
    /// 這份表不收 AI 改的檔（格式 11 起；之前一律 false）。
    pub no_changes: bool,
    /// 用這份表開的工作預設是哪一種（格式 16 起，選填；之前一律 `None`）。
    pub work_type: Option<String>,
    pub steps: Vec<Step>,
}

/// 條件用的資料（例如改了幾行）。宣告了卻沒被任何條件用到不算錯（刻意的）：
/// 表可以先宣告、下一版才用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub ty: FactType,
    pub source: FactSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactType {
    Bool,
    Int,
    String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactSource {
    /// 開工作時給。
    Given,
    /// 由這一格程式步驟算。
    SetBy(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub id: String,
    /// 全部成立才做這一格；空的就是一定做。
    pub when: Vec<Cond>,
    /// 這一格算進度條的哪一段（`PROGRESS_WORK` 或 `PROGRESS_TOPIC` 其中一個字）。格式 1 一律 `None`。
    pub progress: Option<String>,
    /// 給人看的中文名（格式 4 起，選填）；格式 4 之前一律 `None`。
    pub label: Option<String>,
    /// 這一格放看板哪一欄（格式 16 起，選填）；之前一律 `None`。
    pub column: Option<String>,
    pub body: Body,
}

impl Table {
    /// 給人看的短名：長說明第一個「：」前那段（「改一段程式：確認方向、…」→「改一段程式」）；沒有冒號就整句。
    /// 網頁的改版報告與改版通知都只經過這裡取表名。
    pub fn short_title(&self) -> &str {
        let t = self.title.trim();
        t.split_once('：').map_or(t, |(head, _)| head.trim())
    }
}

impl Step {
    /// 這一格交不交剩下的事。
    pub fn gives_leftovers(&self) -> bool {
        matches!(&self.body, Body::Ai { gives, .. } if gives.iter().any(|g| g == LEFTOVERS))
    }

    /// 這一格交不交改完的畫面。
    pub fn gives_shots(&self) -> bool {
        matches!(&self.body, Body::Ai { gives, .. } if gives.iter().any(|g| g == SHOTS))
    }

    /// 這一格是不是審查或拍改完的畫面（`said::reviews`）：使用者在〔對話〕說的話不送給它。
    pub fn reviews(&self) -> bool {
        matches!(&self.body, Body::Ai { gives, .. } if reviews(gives))
    }

    /// 這一格累計退回幾次就換一個沒參與的 AI 審；沒寫、不是 AI 格子是空的。
    pub fn fresh_after(&self) -> Option<u32> {
        match &self.body {
            Body::Ai { fresh_after, .. } => *fresh_after,
            _ => None,
        }
    }

    /// 這一格交件時要寫哪種說明卡（`CARD_ASK`、`CARD_PROGRESS`）；不用寫、不是 AI 格子是空的。
    pub fn card(&self) -> Option<&str> {
        match &self.body {
            Body::Ai { card, .. } => card.as_deref(),
            _ => None,
        }
    }

    /// 給人看的格子名：寫了 `label` 用它，關卡用 `title`，其他用 `id`。網頁的改版報告與改版通知都只經過這裡取格子名。
    pub fn shown_name(&self) -> &str {
        if let Some(l) = &self.label {
            return l;
        }
        match &self.body {
            Body::Gate { title, .. } => title,
            _ => &self.id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cond {
    pub fact: String,
    pub op: Op,
    pub value: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Str(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    Ai {
        prompt: String,
        /// 同名的格子接同一段對話；表裡沒寫時就是這一格的 id（自己一段）。
        conversation: String,
        model: Option<String>,
        timeout_min: Option<u32>,
        on_fail: Option<BackTo>,
        /// 這一格交完成條件（格式 3 起；之前一律 false）。
        gives_criteria: bool,
        /// 這一格要照鎖住的完成條件逐條判（格式 3 起；之前一律 false）。
        checks_criteria: bool,
        /// 這一格交哪幾種文字（`said::TEXT_KINDS`）、示意圖（`said::MOCKUP`）（格式 4 起；之前一律空的）
        /// 或剩下的事（`said::LEFTOVERS`，格式 7 起）。
        gives: Vec<String>,
        /// 要讀前面哪幾格交的，格子的 id（格式 4 起；之前一律空的）。
        reads: Vec<String>,
        /// 這一格改的檔要留下來（格式 4 起；之前一律 false）。
        keeps_changes: bool,
        /// 這一格的 AI 每次執行最多派幾個小幫手（格式 13 起；之前與沒寫一律 0，不准派）。
        helpers: u32,
        /// 這一格不過、第幾次退回之後換一段新對話（格式 14 起；之前與沒寫一律 `None`，不換）。
        fresh_after: Option<u32>,
        /// 交件時要寫哪種說明卡（格式 16 起；之前與沒寫一律 `None`，不用寫）。
        card: Option<String>,
    },
    Program {
        action: String,
        script: Option<String>,
        sets: Vec<String>,
        timeout_min: Option<u32>,
        on_fail: Option<BackTo>,
        /// 改了哪些路徑就跑哪些檢查，照順序（格式 4 起；之前一律空的）。只查寫法、不照做：先跑哪幾種看專案登記的。
        pick: Vec<Pick>,
        /// 查前面哪幾格交的文字，格子的 id（只有 `CHECK_WORDS`；其他一律空的）。
        reads: Vec<String>,
        /// 跟主分支有文字衝突時退回哪一格、最多幾次（格式 5 起；只有會回報衝突的動作能寫）。沒寫時衝突照沒做完停下。
        on_conflict: Option<BackTo>,
    },
    Gate {
        title: String,
        reject_to: Option<String>,
        /// 這一關問你什麼（`ASKS` 其中一個字）。格式 1 一律 `None`。
        ask: Option<String>,
        /// 核准或被條件跳過時鎖住完成條件（格式 3 起；之前一律 false）。
        locks_criteria: bool,
    },
    Children {
        /// 子工作清單取自哪一格；開著的格子一定是 `None`，其他一定有。
        from: Option<String>,
        /// 開著（格式 12 起；之前一律 false）。
        open: bool,
        /// 底下有事時叫 AI 起來看（格式 15 起，只有開著的格子有；沒寫 `prompt` 是 `None`，不叫）。
        wake: Option<WakeSpec>,
    },
}

impl Table {
    /// 統籌工作的表：有開著的子工作格（`open = true`）。
    pub fn leads(&self) -> bool {
        let open = |s: &Step| matches!(s.body, Body::Children { open: true, .. });
        self.steps.iter().any(open)
    }

    /// 第 `step` 格在跑時有沒有人看它卡住沒：AI 格子、表不是紅隊練習（紅隊停下本身就是要留的證據）。
    /// 統籌工作起來看那一次不算在跑（狀態是等子工作），不經過這裡。序號超出回 false。
    /// 派看的 AI（`foreman` 的 `worker/watch/stall_round.rs`）與狀態機收不收「看到卡住」都只問這裡。
    pub fn watched(&self, step: usize) -> bool {
        !self.redteam && matches!(self.steps.get(step).map(|s| &s.body), Some(Body::Ai { .. }))
    }
}

/// 統籌工作叫 AI 起來看時怎麼叫。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeSpec {
    pub prompt: String,
    pub model: Option<String>,
    pub timeout_min: Option<u32>,
}

/// 改到 `paths` 任何一個，就跑 `run` 那幾種檢查。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    /// 相對於 repo：`/` 結尾是那個資料夾底下全部，其他是剛好那個檔。
    pub paths: Vec<String>,
    /// 檢查的名字，交給檢查腳本（`check_report::CHECKS_ENV`）。
    pub run: Vec<String>,
}

/// 做完但結果是不過時退回哪一格、最多退幾次。「沒做完」（逾時、動作自己出錯）不走這裡。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackTo {
    pub back_to: String,
    pub max: u32,
}

impl FactType {
    pub fn as_str(self) -> &'static str {
        match self {
            FactType::Bool => "bool",
            FactType::Int => "int",
            FactType::String => "string",
        }
    }
}

impl Value {
    pub(crate) fn ty(&self) -> FactType {
        match self {
            Value::Bool(_) => FactType::Bool,
            Value::Int(_) => FactType::Int,
            Value::Str(_) => FactType::String,
        }
    }
}

impl Cond {
    /// 這條不成立時怎麼說：「risk 是 low」（條件寫的是「不是 low」）、「changed_lines 不大於 50」。
    pub fn unmet(&self) -> String {
        let not = match self.op {
            Op::Eq => "不是",
            Op::Ne => "是",
            Op::Gt => "不大於",
            Op::Ge => "小於",
            Op::Lt => "不小於",
            Op::Le => "大於",
        };
        let value = match &self.value {
            Value::Bool(b) => b.to_string(),
            Value::Int(n) => n.to_string(),
            Value::Str(s) => s.clone(),
        };
        format!("{} {not} {value}", self.fact)
    }
}

/// 代號的列舉與 `ALL` 由同一份清單產生，代號只寫一次。代號定了不改名：測試與之後的畫面靠它認問題。
macro_rules! problem_codes {
    ($($(#[$doc:meta])* $name:ident,)+) => {
        // JSON 寫法就是代號本身（跟 `as_str` 一樣），是指令通道格式的一部分。
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
        pub enum ProblemCode { $($(#[$doc])* $name,)+ }
        impl ProblemCode {
            pub const ALL: &[ProblemCode] = &[$(ProblemCode::$name,)+];
            pub fn as_str(self) -> &'static str {
                match self { $(ProblemCode::$name => stringify!($name),)+ }
            }
        }
    };
}

problem_codes! {
    /// TOML 語法錯。
    BadToml,
    /// 沒寫 `format`，或不是這支程式讀得懂的號碼（`FORMATS`）。
    UnsupportedFormat,
    /// 出現格式裡沒有的欄位。
    UnknownField,
    /// 必填的欄位沒寫。
    MissingField,
    /// 寫了這種格子不該有的欄位，或寫了比表的 `format` 新的格式才有的欄位。
    FieldNotAllowed,
    /// 欄位的值不是該有的型別，或不是准許的那幾個字（`op`、事實的 `type`、`ask`、`progress`），
    /// 或同一張表的 `progress` 混用一般工作與討論類兩種。
    BadValue,
    /// `kind` 不是四種之一。
    UnknownKind,
    /// 一格都沒有。
    NoSteps,
    /// `name` 或 `id` 有不准的字元。
    BadName,
    /// 兩格同名。
    DuplicateStepId,
    /// `prompt`／`script` 是絕對路徑或含 `..`。
    BadPath,
    /// `prompt`／`script` 指的檔不存在。
    MissingFile,
    /// `prompt`／`script` 指的檔真正的位置在表的資料夾外面（連結指出去了）。
    FileOutside,
    /// `prompt`／`script` 指的檔不是 UTF-8 文字。
    FileNotText,
    /// `prompt`／`script` 指的檔在，但讀不到（指到資料夾、沒有權限）。
    FileUnreadable,
    /// `on_fail.back_to` 指不到格子。
    BackToUnknown,
    /// `on_fail.back_to` 指到後面的格子。
    BackToLater,
    /// `on_fail.max` 不在 1 到 `MAX_BACK`。
    BadMax,
    /// `timeout_min` 小於 1。
    BadTimeout,
    /// `helpers` 不在 1 到 `MAX_HELPERS`，或寫在亂來那一輪用的表（`redteam`）。
    BadHelpers,
    /// `fresh_after` 不在 1 到 `on_fail.max`、那一格沒寫 `on_fail` 或不交審查，或那段對話跟別格共用、撞名。
    BadFreshAfter,
    /// `reject_to` 指不到格子。
    RejectToUnknown,
    /// `reject_to` 不是前面的格子。
    RejectToNotEarlier,
    /// `on_fail.back_to` 或 `reject_to` 退回到做了就回不去的格子（動作標了 `one_way`，例如合併）或它前面。
    BackPastOneWay,
    /// `on_conflict` 寫在不會回報衝突的動作上（動作清單的 `conflicts` 是 false）。
    ConflictNotPossible,
    /// 事實的來源不對：沒寫、兩種都寫、`set_by` 指的不是列了它的程式格子，或別的格子的 `sets` 也列了它。
    FactSourceInvalid,
    /// `sets` 列了沒宣告的事實。
    SetsUndeclared,
    /// 條件用到沒宣告的事實。
    UnknownFact,
    /// 條件用到的事實要到這一格或後面的格子才算得出來。
    FactNotYetKnown,
    /// 比大小用在不是 `int` 的事實上，或 `value` 的型別跟宣告不同。
    OpTypeMismatch,
    /// `children.from` 指不到、不是前面的格子、或指到 `gate` 或另一個 `children`（兩種都交不出子工作清單）；
    /// 或寫在開著的格子上（`open = true`，不照清單開）。
    ChildrenFromInvalid,
    /// `action` 不在內建名單。
    UnknownAction,
    /// 完成條件那三個欄位擺的位置不對：同一格又交又判、鎖的關卡不只一個或前面沒有交條件的格、
    /// 判的格子不在鎖的關卡後面、交了條件卻沒有關卡鎖它。
    CriteriaStepsInvalid,
    /// `reads` 指不到、指到自己或後面、指到沒寫 `gives` 的格子，或同一格寫了兩次。
    ReadsInvalid,
    /// `pick` 寫在動作不是 `run-checks` 的格子，或路徑、檢查的名字不合格。
    PickInvalid,
    /// 查詞的格子（`check-words`）少了 `script` 或 `reads`、寫了 `when`，或別的動作寫了 `reads`。
    CheckWordsInvalid,
    /// 取回改動的順序不對（只在凍結新表時查，`check_new`）：標了 `keeps_changes` 的格子後面還有格子，緊接的卻不是
    /// 不帶 `when` 的取回（`collect-changes`）；或取回前面沒有不帶 `when` 的開分支（`open-branch`）；
    /// 或說好不收 AI 改的檔（`no_changes`）的表又開程式碼的資料夾、又要留改的檔。
    CollectFlowInvalid,
    /// 交剩下的事的格子與收尾關卡沒有成對、順序不對，或寫了會讓其中一格被跳過、退回的欄位。
    LeftoversInvalid,
    /// 看結論那一關擺的位置不對：緊接的前一格不是一定會做的、交結論的 AI 格子，沒寫退回到那一格，或寫了 `when`。
    ConclusionInvalid,
    /// 提示詞裡的手冊記號寫錯，或寫在不准有記號的地方：格式比 `HANDBOOK_FORMAT` 舊的表、寫作風格檔
    /// （只在凍結新表時查，`check_marks`）。
    HandbookMark,
}

/// 取回改動那個動作的名字（`check_new` 認它）。
pub const COLLECT_CHANGES: &str = "collect-changes";
/// 開工作分支那個動作的名字。
pub const OPEN_BRANCH: &str = "open-branch";
/// 開這件工作的兩份程式碼資料夾那個動作的名字。
pub const OPEN_WORKSPACE: &str = "open-workspace";

/// 只查新的表的規則：凍結新表（查表、發布、拿檔開工作，`snapshot::freeze`）與開工作（`foreman` 的 `prepare_job`，
/// 用已發布的版本開工作、開子工作也經過它）時叫；讀回已經開的工作（`snapshot::thaw`）不叫。
/// 規則加在這裡、不加進 `check`：`thaw` 會用 `check` 重查一次，加進去的話這條規則之前開的工作會讀不回來。
///
/// 現在一種（`CollectFlowInvalid`）：AI 改的檔要先取回才能往下走，不然下一格開始前還原 AI 那份時會被丟掉、
/// 或之後取回時混進別格留下的檔；取回要在開了工作分支之後，不然會存進主分支。不收 AI 改的檔的表（`no_changes`）
/// 不能開程式碼的資料夾、也不能有要留改動的格子：改了什麼沒有人比對，會默默丟掉。
pub fn check_new(table: &Table) -> Vec<Problem> {
    let mut out = Vec::new();
    let at = |i: usize| Some((i + 1, table.steps[i].id.clone()));
    let is_action = |i: usize, name: &str| {
        matches!(&table.steps[i].body, Body::Program { action, .. } if action == name)
            && table.steps[i].when.is_empty()
    };
    for (i, step) in table.steps.iter().enumerate() {
        let clash = match &step.body {
            Body::Ai {
                keeps_changes: true,
                ..
            } => Some(("keeps_changes", "這一格改的檔要留")),
            Body::Program { action, .. } if action == OPEN_WORKSPACE => {
                Some(("action", "這一格開程式碼的資料夾"))
            }
            _ => None,
        };
        if let (true, Some((field, what))) = (table.no_changes, clash) {
            out.push(Problem {
                code: ProblemCode::CollectFlowInvalid,
                step: at(i),
                field: field.to_string(),
                detail: format!(
                    "{what}，表頭卻寫 no_changes = true（不收 AI 改的檔），兩個只能留一個"
                ),
            });
            continue;
        }
        if let Body::Ai {
            keeps_changes: true,
            ..
        } = step.body
            && i + 1 < table.steps.len()
            && !is_action(i + 1, COLLECT_CHANGES)
        {
            out.push(Problem {
                code: ProblemCode::CollectFlowInvalid,
                step: at(i),
                field: "keeps_changes".to_string(),
                detail: format!(
                    "這一格改的檔要留，緊接的下一格要是不帶 when 的取回（action = \"{COLLECT_CHANGES}\"）"
                ),
            });
        }
        if matches!(&step.body, Body::Program { action, .. } if action == COLLECT_CHANGES)
            && !(0..i).any(|j| is_action(j, OPEN_BRANCH))
        {
            out.push(Problem {
                code: ProblemCode::CollectFlowInvalid,
                step: at(i),
                field: "action".to_string(),
                detail: format!(
                    "取回前面要有不帶 when 的開分支（action = \"{OPEN_BRANCH}\"），不然改動會存進主分支"
                ),
            });
        }
    }
    out
}

/// 查提示詞裡的手冊記號，一個檔最多報一筆（同一份提示詞好幾格用，報在第一格）。`files` 是凍結的內容。
/// 跟 `check_new` 一樣只在凍結新表時查。那段手冊存不存在不在這裡查：GitHub 上沒有手冊，派工時才知道。
pub(crate) fn check_marks(table: &Table, files: &BTreeMap<String, String>) -> Vec<Problem> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    let prompts = table.steps.iter().enumerate().filter_map(|(i, s)| {
        let at = Some((i + 1, s.id.clone()));
        match &s.body {
            Body::Ai { prompt, .. } => Some((at, "prompt", prompt)),
            Body::Children { wake: Some(w), .. } => Some((at, "prompt", &w.prompt)),
            _ => None,
        }
    });
    let style = table.style.iter().map(|path| (None, "style", path));
    for (step, field, path) in prompts.chain(style) {
        if seen.contains(&(field, path)) {
            continue;
        }
        seen.push((field, path));
        let text = files.get(path).map_or("", String::as_str);
        let why = match handbook::marks(text) {
            Err(bad) => bad.to_string(),
            Ok(marks) => match marks.first() {
                Some((line, _)) if field == "style" => {
                    format!(
                        "第 {line} 行有手冊記號，寫作風格檔不會換成手冊的內容；要用請寫進提示詞"
                    )
                }
                Some((line, _)) if table.format < HANDBOOK_FORMAT => format!(
                    "第 {line} 行有手冊記號，格式 {HANDBOOK_FORMAT} 才認得；要用請把 format 改成 {HANDBOOK_FORMAT}"
                ),
                _ => continue,
            },
        };
        out.push(Problem {
            code: ProblemCode::HandbookMark,
            step,
            field: field.to_string(),
            detail: format!("{path} {why}"),
        });
    }
    out
}

/// JSON 長相是指令通道格式的一部分（`foreman` 的 `inbox/wire.rs`），改了那邊的格式號要加一。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub code: ProblemCode,
    /// 哪一格：（從 1 算的序號, id）；整份表的問題是 `None`。id 讀不出來時是空字串。
    pub step: Option<(usize, String)>,
    pub field: String,
    pub detail: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.step {
            Some((n, id)) if id.is_empty() => write!(f, "第 {n} 格")?,
            Some((n, id)) => write!(f, "第 {n} 格 {id}")?,
            None => write!(f, "表頭")?,
        }
        write!(f, "〔{}〕：{}", self.code.as_str(), self.detail)
    }
}

/// 讀一份步驟表，不查提示詞與腳本檔在不在。
pub fn parse(text: &str) -> Result<Table, Vec<Problem>> {
    parse_with_files(text, &|_| Ok(String::new()))
}

/// 照表裡寫的路徑拿不到檔的四種原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileError {
    /// 沒有這個檔。
    Missing,
    /// 檔在，但真正的位置（跟著連結走到底）不在表的資料夾底下。
    Outside,
    /// 不是 UTF-8 文字。
    NotText,
    /// 其他讀不到的原因（指到資料夾、沒有權限），帶系統給的原文。
    Unreadable(String),
}

/// 給表裡寫的相對路徑，回那個檔的內容。讀檔的人在這個 crate 外面，這裡只收結果。
pub type ReadFile<'a> = &'a dyn Fn(&str) -> Result<String, FileError>;

/// 讀一份步驟表。檔案拿不到的問題跟其他問題一次列完，這個 crate 自己又不用碰檔案。
pub fn parse_with_files(text: &str, read: ReadFile) -> Result<Table, Vec<Problem>> {
    let root = read_root(text)?;
    check(&root, read).map(|(table, _)| table)
}

fn head(code: ProblemCode, field: &str, detail: String) -> Problem {
    Problem {
        code,
        step: None,
        field: field.to_string(),
        detail,
    }
}

/// 文字 → 樹。只給同一個 crate 用：凍結要拿這棵樹收進內容。
pub(crate) fn read_root(text: &str) -> Result<toml::Table, Vec<Problem>> {
    text.parse()
        .map_err(|e: toml::de::Error| vec![head(ProblemCode::BadToml, "", e.to_string())])
}

/// 查一棵樹，回合格的表與表裡每個檔的內容。查表的規則只有這一份，凍結與讀回都走這裡。
/// 讀回凍結的內容時也用現在這一版的規則重查：把同一個格式號的規則改嚴，
/// 已凍結的舊表會讀不回來；要改嚴先想清楚舊工作怎麼辦。
#[expect(
    clippy::too_many_lines,
    reason = "步驟表最外層的欄位由上到下各查一次，順序就是錯誤列出來的順序"
)]
pub(crate) fn check(
    root: &toml::Table,
    read: ReadFile,
) -> Result<(Table, BTreeMap<String, String>), Vec<Problem>> {
    use ProblemCode::*;
    // 格式號不對就只回這一筆、不往下查：別的版本的欄位照這一版查，只會列出一串誤報。
    let format = root
        .get("format")
        .and_then(Raw::as_integer)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| FORMATS.contains(n));
    let Some(format) = format else {
        let found = root
            .get("format")
            .map_or("沒寫".to_string(), |v| format!("寫 {v}"));
        let known = FORMATS
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join("、");
        let detail = format!("format {found}，這支程式只讀得懂格式 {known}");
        return Err(vec![head(UnsupportedFormat, "format", detail)]);
    };

    let raw_steps = root
        .get("step")
        .and_then(Raw::as_array)
        .map_or(&[][..], Vec::as_slice);
    let raw_facts = root.get("facts").and_then(Raw::as_table);
    let mut c = Checker {
        format,
        redteam: false,
        criteria: Vec::new(),
        progress: Vec::new(),
        read,
        files: BTreeMap::new(),
        outline: raw_steps.iter().map(Outline::of).collect(),
        decls: raw_facts
            .into_iter()
            .flat_map(|t| t.keys().map(|name| (name.clone(), Decl::default())))
            .collect(),
        at: None,
        problems: Vec::new(),
    };
    let since = [
        (4, FORMAT4_TABLE_KEYS),
        (6, FORMAT6_TABLE_KEYS),
        (11, FORMAT11_TABLE_KEYS),
        (16, FORMAT16_TABLE_KEYS),
    ];
    let mut known = TABLE_KEYS.to_vec();
    known.extend(since.iter().flat_map(|(_, keys)| *keys));
    c.unknown_keys(root, &known, "");
    for (since, keys) in since.into_iter().filter(|(since, _)| format < *since) {
        for key in keys.iter().filter(|k| root.contains_key(**k)) {
            let detail = format!("{key} 是格式 {since} 才有的欄位，要用請把 format 改成 {since}");
            c.add(FieldNotAllowed, key, detail);
        }
    }
    let name = c.string(root, "", "name", true);
    if let Some(n) = name.as_deref().filter(|n| !is_name(n)) {
        c.add(
            BadName,
            "name",
            format!("name 寫 \"{n}\"，只能用小寫英文、數字與 -"),
        );
    }
    let title = c.string(root, "", "title", true);
    let style = (format >= 4)
        .then(|| c.path(root, "style", false))
        .flatten();
    let redteam = c.flag(root, "redteam", 6);
    c.redteam = redteam;
    let no_changes = c.flag(root, "no_changes", 11);
    let types: Vec<&str> = WORK_TYPES.iter().map(|(code, _)| *code).collect();
    let work_type = c.word16(root, "work_type", &types);
    for (fact, v) in c.table(root, "", "facts", false).into_iter().flatten() {
        c.fact(fact, v);
    }
    match root.get("step") {
        Some(Raw::Array(a)) if !a.is_empty() => {}
        None | Some(Raw::Array(_)) => c.add(NoSteps, "step", "一格都沒有".to_string()),
        Some(_) => c.add(
            BadValue,
            "step",
            "格子要寫成一段一段的 [[step]]".to_string(),
        ),
    }
    let steps: Vec<Option<Step>> = raw_steps
        .iter()
        .enumerate()
        .map(|(i, v)| c.step(i, v))
        .collect();
    c.progress_mixed();
    c.criteria_order(&steps);
    c.leftovers_order();
    c.conclusion_order();
    let steps: Option<Vec<Step>> = steps.into_iter().collect();
    // 讀不出來的欄位一定各記了一筆問題，所以沒有問題時這四樣都在。
    if let (true, Some(name), Some(title), Some(steps)) =
        (c.problems.is_empty(), name, title, steps)
    {
        let fact = |(name, d): (String, Decl)| {
            Some((
                name,
                Fact {
                    ty: d.ty?,
                    source: d.source?,
                },
            ))
        };
        let facts = c.decls.into_iter().filter_map(fact).collect();
        let table = Table {
            format,
            name,
            title,
            facts,
            style,
            redteam,
            no_changes,
            work_type,
            steps,
        };
        return Ok((table, c.files));
    }
    Err(c.problems)
}

/// 表的 name 與格子的 id 只准小寫英文、數字與 `-`：它們之後會出現在程序名與鑰匙裡，
/// 限成這幾種字就不用處理跳脫與大小寫。要放寬，先確認用到名字的每個地方都吃得下新的字。
/// 空字串也算過：讀表時讀欄位那一步就擋掉了；別處拿來驗名字（巡查驗子工作的表名）要自己擋空的。
pub fn is_name(s: &str) -> bool {
    let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    s.bytes().all(ok)
}

/// `pick` 的路徑：相對於 repo，`/` 結尾是資料夾。每一段都要有字，不能是 `.`、`..`，不收 `*`（不做萬用字元）。
/// 前後有空白、`~` 開頭、有 `:`（`C:/…`）的也不收：永遠對不到檔，寫錯了要說。
pub fn is_repo_path(p: &str) -> bool {
    let body = p.strip_suffix('/').unwrap_or(p);
    let part_ok = |part: &str| !part.trim().is_empty() && part != "." && part != "..";
    p.trim() == p
        && !p.starts_with('~')
        && !p.contains(['*', '\\', ':'])
        && body.split('/').all(part_ok)
}

fn join(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_string()
    } else {
        format!("{prefix}.{key}")
    }
}

/// 一格先粗讀出來的三樣，給「指到別格」的檢查用；這一步不報問題。
/// 讀不出來的記成 `None`：那一格自己會報，指到它的地方就不再多報一筆。
struct Outline {
    /// 表裡寫的 id 原文，只給問題那一行顯示用；沒寫或不是字串就是空的。
    label: String,
    /// 不是空白的字串就有值，名字合不合格不管：別處照抄同一個字去指它，要找得到。
    id: Option<String>,
    /// 四種之一才有值。
    kind: Option<String>,
    /// 沒寫是空清單；寫了但不是一串字串是 `None`。
    sets: Option<Vec<String>>,
    /// 有沒有寫要交什麼文字或圖。寫了但不是一串字串是 `None`。
    gives: Option<bool>,
    /// `action` 寫的字（不管是不是程式格子、在不在名單）。
    action: Option<String>,
    /// `gives` 有沒有寫剩下的事。
    leftovers: bool,
    /// `gives` 有沒有寫結論。
    handoff: bool,
    /// 是不是收尾關卡。
    wraps: bool,
    /// 是不是看結論的關卡。
    conclusion: bool,
    /// `reject_to` 寫的字（不管是不是關卡）。
    reject_to: Option<String>,
    /// 這一格寫了哪些欄位。
    keys: Vec<String>,
    /// AI 格子用哪段對話（沒寫就是 id）；別種格子、讀不出來是 `None`。
    talk: Option<String>,
}

impl Outline {
    fn of(step: &Raw) -> Outline {
        let text = |key: &str| step.get(key).and_then(Raw::as_str).map(str::to_string);
        let names = |v: &Raw| {
            let items = v.as_array()?.iter();
            items.map(|s| s.as_str().map(str::to_string)).collect()
        };
        let label = text("id").unwrap_or_default();
        let action = text("action");
        let gives = step.get("gives").map_or(Some(Vec::new()), names);
        let kind = text("kind").filter(|k| KINDS.iter().any(|(name, _)| name == k));
        let talk = (kind.as_deref() == Some("ai"))
            .then(|| text("conversation").or_else(|| text("id")))
            .flatten();
        let keys = step.as_table().into_iter().flat_map(toml::Table::keys);
        Outline {
            id: Some(label.clone()).filter(|id| !id.trim().is_empty()),
            label,
            kind,
            talk,
            sets: step.get("sets").map_or(Some(Vec::new()), names),
            leftovers: gives.iter().flatten().any(|g| g == LEFTOVERS),
            handoff: gives.iter().flatten().any(|g| g == HANDOFF),
            wraps: text("ask").as_deref() == Some(WRAP_UP),
            conclusion: text("ask").as_deref() == Some(CONCLUSION),
            reject_to: text("reject_to"),
            keys: keys.cloned().collect(),
            gives: gives.map(|g| !g.is_empty()),
            action,
        }
    }

    /// id 壞了：沒寫、不是字串、只有空白，或名字不合格。這一格自己會報。
    fn id_broken(&self) -> bool {
        self.id.as_deref().is_none_or(|id| !is_name(id))
    }
}

/// 一個事實的宣告。型別、來源各自讀得出來才有值，所以其中一樣寫錯，另一樣照樣拿來查用到它的地方。
#[derive(Clone, Default)]
struct Decl {
    ty: Option<FactType>,
    source: Option<FactSource>,
    /// 來源查過關了：開工作時給，或 set_by 指的那一格真的是列了它的程式格子。
    verified: bool,
}

struct Checker<'a> {
    /// 表寫的格式號（已確認在 `FORMATS` 裡）；決定新格式的欄位准不准。
    format: u32,
    /// 表頭寫了 `redteam = true`：亂來那一輪的題目清單沒涵蓋小幫手，格子不准寫 `helpers`。
    redteam: bool,
    /// 每一格讀得出來的完成條件標記（第幾格, 交, 判, 鎖），最後一起查擺的位置。
    criteria: Vec<(usize, bool, bool, bool)>,
    /// 每一格讀得出來的進度段（格子 id 原文, 進度段），那一格別處有錯也記：混用要跟其他錯一起報。
    progress: Vec<(String, String)>,
    read: ReadFile<'a>,
    /// 表裡每個提示詞、腳本的內容，鍵是表裡寫的路徑原文；同一個路徑被兩格用到只讀一次。
    files: BTreeMap<String, String>,
    outline: Vec<Outline>,
    /// `[facts]` 裡每個名字讀出來的樣子。宣告本身寫錯的也在裡面（讀不出來的部分是空的），
    /// 免得用到它的地方再被報一次「沒宣告」。
    decls: BTreeMap<String, Decl>,
    /// 現在在查哪一格；`None` 是表頭。
    at: Option<(usize, String)>,
    problems: Vec<Problem>,
}

impl Checker<'_> {
    fn add(&mut self, code: ProblemCode, field: &str, detail: String) {
        let (step, field) = (self.at.clone(), field.to_string());
        self.problems.push(Problem {
            code,
            step,
            field,
            detail,
        });
    }

    /// 前 `upto` 格裡有沒有 id 壞了的格子。
    ///
    /// 指到別格的五個欄位（`back_to`、`reject_to`、`from`、`reads`、`set_by`）照同一條規則查：
    /// 1. 先用 `find` 照表裡寫的原文找。找得到（就算那一格的名字不合格）就照常查位置、種類、`sets`。
    /// 2. 找不到時，「可能被指到的範圍」裡有格子的 id 壞了，就不報「表裡沒有這一格」：
    ///    要找的可能就是那一格，它自己已經報了 id 的問題。範圍裡沒有壞的才報。
    ///
    /// 範圍：`back_to` 看到自己為止，`reject_to`、`from`、`reads` 看前面的格，`set_by` 看可能是程式格子的。
    /// 範圍外的格子壞了不影響。
    fn broken_id_before(&self, upto: usize) -> bool {
        self.outline.iter().take(upto).any(Outline::id_broken)
    }

    /// 第一個 id 原文是這個字的格子在第幾格（從 0 算）。
    /// 第 `from` 格（含）到第 `upto` 格（不含）之間，做了就回不去的格子（動作標了 `one_way`）的 id。
    fn one_way_between(&self, from: usize, upto: usize) -> Option<String> {
        (self.outline.iter().enumerate())
            .filter(|(k, _)| (from..upto).contains(k))
            .find(|(_, o)| {
                o.action
                    .as_deref()
                    .and_then(crate::actions::find)
                    .is_some_and(|a| a.one_way)
            })
            .map(|(_, o)| o.label.clone())
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.outline
            .iter()
            .position(|o| o.id.as_deref() == Some(id))
    }

    fn unknown_keys(&mut self, t: &toml::Table, allowed: &[&str], prefix: &str) {
        for key in t.keys().filter(|k| !allowed.contains(&k.as_str())) {
            let field = join(prefix, key);
            self.add(
                ProblemCode::UnknownField,
                &field,
                format!("格式裡沒有 {field} 這個欄位"),
            );
        }
    }

    /// 取一個欄位。沒寫而必填、或型別不對，各記一筆問題並回 `None`。
    fn get<'t, T>(
        &mut self,
        (t, prefix, key): (&'t toml::Table, &str, &str),
        required: bool,
        want: &str,
        pick: impl Fn(&'t Raw) -> Option<T>,
    ) -> Option<T> {
        let field = join(prefix, key);
        let Some(v) = t.get(key) else {
            if required {
                self.add(
                    ProblemCode::MissingField,
                    &field,
                    format!("少了必填的 {field}"),
                );
            }
            return None;
        };
        let got = pick(v);
        if got.is_none() {
            self.add(
                ProblemCode::BadValue,
                &field,
                format!("{field} 要寫成{want}，現在是 {v}"),
            );
        }
        got
    }

    fn string(
        &mut self,
        t: &toml::Table,
        prefix: &str,
        key: &str,
        required: bool,
    ) -> Option<String> {
        // 字串欄位一律不收空的或只有空白的：空的名字、空的按鈕字、空的路徑都沒有意義。
        let pick = |v: &Raw| {
            v.as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
        };
        self.get((t, prefix, key), required, "不是空白的字串", pick)
    }

    fn integer(&mut self, t: &toml::Table, prefix: &str, key: &str, required: bool) -> Option<i64> {
        self.get((t, prefix, key), required, "整數", Raw::as_integer)
    }

    fn table<'t>(
        &mut self,
        t: &'t toml::Table,
        prefix: &str,
        key: &str,
        required: bool,
    ) -> Option<&'t toml::Table> {
        self.get(
            (t, prefix, key),
            required,
            "一組「欄位 = 值」",
            Raw::as_table,
        )
    }

    fn array<'t>(&mut self, t: &'t toml::Table, key: &str) -> &'t [Raw] {
        let got = self.get((t, "", key), false, "清單", Raw::as_array);
        got.map_or(&[][..], Vec::as_slice)
    }

    fn fact(&mut self, name: &str, v: &Raw) {
        use ProblemCode::*;
        let field = format!("facts.{name}");
        let Some(t) = v.as_table() else {
            return self.add(BadValue, &field, format!("{field} 要寫成一組「欄位 = 值」"));
        };
        self.unknown_keys(t, FACT_KEYS, &field);
        let ty = match self.string(t, &field, "type", true).as_deref() {
            Some("bool") => Some(FactType::Bool),
            Some("int") => Some(FactType::Int),
            Some("string") => Some(FactType::String),
            Some(other) => {
                let detail = format!("{field}.type 寫 \"{other}\"，只能是 bool、int、string");
                self.add(BadValue, &join(&field, "type"), detail);
                None
            }
            None => None,
        };
        let before = self.problems.len();
        let given = self.get((t, &field, "given"), false, " true 或 false", Raw::as_bool);
        let set_by = self.string(t, &field, "set_by", false);
        let bad = |why: String| format!("事實 {name} 的來源不對：{why}");
        let (source, verified) = match (given.unwrap_or(false), set_by) {
            (true, None) => (Some(FactSource::Given), true),
            (true, Some(_)) => {
                self.add(
                    FactSourceInvalid,
                    &field,
                    bad("given 與 set_by 只能寫一個".to_string()),
                );
                (None, false)
            }
            (false, None) => {
                // given 或 set_by 的型別寫錯時已經報過，不再多報一筆「沒寫來源」。
                if self.problems.len() == before {
                    let how = "要寫 given = true（開工作時給）或 set_by = \"<格子>\"（由那一格算）";
                    self.add(FactSourceInvalid, &field, bad(format!("沒寫來源，{how}")));
                }
                (None, false)
            }
            (false, Some(step)) => {
                // 那一格的 kind 或 sets 讀不出來時這裡判不了、也不報：那一格自己會報。
                let setter = self.find(&step).and_then(|i| self.outline.get(i));
                let setter = setter.map(|o| (o.kind.as_deref(), o.sets.as_deref()));
                let lists = |sets: &[String]| sets.iter().any(|s| s == name);
                let why = match setter {
                    // id 壞了、又可能是程式格子的那一格，可能就是它要指的。
                    None if !self.outline.iter().any(|o| {
                        o.id_broken() && o.kind.as_deref().is_none_or(|k| k == "program")
                    }) =>
                    {
                        Some(format!("set_by 寫 \"{step}\"，表裡沒有這一格"))
                    }
                    Some((Some(kind), _)) if kind != "program" => Some(format!(
                        "set_by 寫的 {step} 不是程式格子（kind = \"program\"）"
                    )),
                    Some((Some(_), Some(sets))) if !lists(sets) => {
                        Some(format!("set_by 寫的 {step} 那一格的 sets 沒列 {name}"))
                    }
                    _ => None,
                };
                let verified = matches!(setter, Some((Some("program"), Some(sets))) if lists(sets));
                if let Some(why) = why {
                    self.add(FactSourceInvalid, &join(&field, "set_by"), bad(why));
                }
                (Some(FactSource::SetBy(step)), verified)
            }
        };
        let decl = Decl {
            ty,
            source,
            verified,
        };
        self.decls.insert(name.to_string(), decl);
    }

    #[expect(
        clippy::too_many_lines,
        reason = "一格的欄位逐個讀、逐個查，後面的查法看前面讀到的種類"
    )]
    fn step(&mut self, i: usize, v: &Raw) -> Option<Step> {
        use ProblemCode::*;
        let label = self.outline.get(i).map(|o| o.label.clone());
        self.at = Some((i + 1, label.unwrap_or_default()));
        let Some(t) = v.as_table() else {
            self.add(BadValue, "step", "每一格要寫成一段 [[step]]".to_string());
            return None;
        };
        let id = self.string(t, "", "id", true);
        if let Some(id) = &id {
            if !is_name(id) {
                self.add(
                    BadName,
                    "id",
                    format!("id 寫 \"{id}\"，只能用小寫英文、數字與 -"),
                );
            } else if let Some(first) = self.find(id).filter(|first| *first != i) {
                self.add(
                    DuplicateStepId,
                    "id",
                    format!("id \"{id}\" 跟第 {} 格重複", first + 1),
                );
            }
        }
        let kind = self.string(t, "", "kind", true);
        let known = KINDS
            .iter()
            .find(|(name, _)| Some(*name) == kind.as_deref());
        if let (Some(kind), None) = (&kind, known) {
            let detail = format!("kind 寫 \"{kind}\"，只能是 ai、program、gate、children");
            self.add(UnknownKind, "kind", detail);
        }
        let is_gate = known.is_some_and(|(name, _)| *name == "gate");
        let is_children = known.is_some_and(|(name, _)| *name == "children");
        for key in t.keys().map(String::as_str) {
            if COMMON_STEP_KEYS.contains(&key) || known.is_some_and(|(_, keys)| keys.contains(&key))
            {
                continue;
            }
            let since = if FORMAT2_STEP_KEYS.contains(&key) || FORMAT2_GATE_KEYS.contains(&key) {
                Some(2)
            } else if FORMAT3_AI_KEYS.contains(&key) || FORMAT3_GATE_KEYS.contains(&key) {
                Some(3)
            } else if FORMAT4_AI_KEYS.contains(&key)
                || FORMAT4_PROGRAM_KEYS.contains(&key)
                || FORMAT4_STEP_KEYS.contains(&key)
            {
                Some(4)
            } else if FORMAT5_PROGRAM_KEYS.contains(&key) {
                Some(5)
            } else if FORMAT12_CHILDREN_KEYS.contains(&key) {
                Some(12)
            } else if FORMAT13_AI_KEYS.contains(&key) {
                Some(13)
            } else if FORMAT14_AI_KEYS.contains(&key) {
                Some(14)
            } else if is_children && FORMAT15_CHILDREN_KEYS.contains(&key) {
                Some(15)
            } else if FORMAT16_STEP_KEYS.contains(&key) || FORMAT16_AI_KEYS.contains(&key) {
                Some(16)
            } else {
                None
            };
            if let Some(n) = since.filter(|n| self.format < *n) {
                let detail = format!("{key} 是格式 {n} 才有的欄位，要用請把 format 改成 {n}");
                self.add(FieldNotAllowed, key, detail);
                continue;
            }
            let is_ai = known.is_some_and(|(name, _)| *name == "ai");
            let is_program = known.is_some_and(|(name, _)| *name == "program");
            if FORMAT2_STEP_KEYS.contains(&key)
                || FORMAT4_STEP_KEYS.contains(&key)
                || FORMAT16_STEP_KEYS.contains(&key)
                || (is_gate && FORMAT2_GATE_KEYS.contains(&key))
                || (is_gate && FORMAT3_GATE_KEYS.contains(&key))
                || (is_ai && FORMAT3_AI_KEYS.contains(&key))
                || (is_ai && FORMAT4_AI_KEYS.contains(&key))
                || (is_ai && FORMAT13_AI_KEYS.contains(&key))
                || (is_ai && FORMAT14_AI_KEYS.contains(&key))
                || (is_ai && FORMAT16_AI_KEYS.contains(&key))
                || (is_program && FORMAT4_PROGRAM_KEYS.contains(&key))
                || (is_program && FORMAT5_PROGRAM_KEYS.contains(&key))
                || (is_children && FORMAT12_CHILDREN_KEYS.contains(&key))
                || (is_children && FORMAT15_CHILDREN_KEYS.contains(&key))
            {
                continue;
            }
            let elsewhere = since.is_some() || KINDS.iter().any(|(_, keys)| keys.contains(&key));
            match (elsewhere, known) {
                (false, _) => self.add(UnknownField, key, format!("格式裡沒有 {key} 這個欄位")),
                (true, Some((kind, _))) => {
                    self.add(FieldNotAllowed, key, format!("{kind} 這種格子不能寫 {key}"));
                }
                // kind 讀不出來，判不了這個欄位該不該有；kind 那一筆已經報了。
                (true, None) => {}
            }
        }
        let when = self.conds(i, t);
        // 格式 4 之前寫了的那一筆在查欄位時已經報過「是格式 4 才有的欄位」。
        let label = if self.format >= 4 {
            self.string(t, "", "label", false)
        } else {
            None
        };
        let progress = self.word(t, "progress", &[PROGRESS_WORK, PROGRESS_TOPIC].concat());
        if let Some(p) = &progress {
            // 一律寫「第 N 格」：id 沒寫或重複時，光寫 id 指不到是哪一格。
            let label = match self.outline.get(i).map(|o| o.label.as_str()) {
                Some(id) if !id.is_empty() => format!("第 {} 格 {id}", i + 1),
                _ => format!("第 {} 格", i + 1),
            };
            self.progress.push((label, p.clone()));
        }
        let column = self.word16(t, "column", COLUMNS);
        let body = match known.map(|(name, _)| *name) {
            Some("ai") => self.ai(i, t, id.as_deref()),
            Some("program") => self.program(i, t, id.as_deref()),
            Some("gate") => self.gate(i, t),
            Some("children") => self.children(i, t),
            _ => None,
        };
        Some(Step {
            id: id?,
            when,
            progress,
            label,
            column,
            body: body?,
        })
    }

    /// 格式 2 才有、只能寫幾個固定字的欄位（`ask`、`progress`）。格式 1 一律 `None`：
    /// 寫了的那一筆在查欄位時已經報過「是格式 2 才有的欄位」。
    fn word(&mut self, t: &toml::Table, key: &str, allowed: &[&str]) -> Option<String> {
        if self.format < 2 {
            return None;
        }
        let w = self.string(t, "", key, false)?;
        let since = match w.as_str() {
            WRAP_UP => 7,
            CI_FILES => 10,
            CONCLUSION => 17,
            a if FORMAT8_ASKS.contains(&a) => 8,
            _ => 2,
        };
        if key == "ask" && self.format < since {
            self.value_too_new(key, &w, since);
            return None;
        }
        if allowed.contains(&w.as_str()) {
            return Some(w);
        }
        let detail = format!("{key} 寫 \"{w}\"，只能是 {}", allowed.join("、"));
        self.add(ProblemCode::BadValue, key, detail);
        None
    }

    /// 格式 16 才有、只能寫幾個固定字的欄位。之前的格式一律 `None`：寫了的那一筆在查欄位時已經報過。
    fn word16(&mut self, t: &toml::Table, key: &str, allowed: &[&str]) -> Option<String> {
        if self.format < 16 {
            return None;
        }
        self.word(t, key, allowed)
    }

    /// 格式 `since` 才有的 true／false 欄位；沒寫、格式比它舊（寫了已經報過）、型別不對（記一筆）都當 false。
    fn flag(&mut self, t: &toml::Table, key: &str, since: u32) -> bool {
        if self.format < since {
            return false;
        }
        let got = self.get((t, "", key), false, " true 或 false", Raw::as_bool);
        got.unwrap_or(false)
    }

    /// 一串不是空白的字串；`field` 是整條路徑（例如 `pick[0].run`）。型別不對的每個各記一筆，讀得出來的照回，
    /// 連它在清單裡是第幾個（從 0 算，報問題時指得到是哪一個）。
    fn words(
        &mut self,
        (t, prefix, key): (&toml::Table, &str, &str),
        required: bool,
    ) -> Vec<(usize, String)> {
        let field = join(prefix, key);
        let items = self.get((t, prefix, key), required, "清單", Raw::as_array);
        let mut out = Vec::new();
        for (n, v) in items.into_iter().flatten().enumerate() {
            match v.as_str().filter(|s| !s.trim().is_empty()) {
                Some(s) => out.push((n, s.to_string())),
                None => {
                    let field = format!("{field}[{n}]");
                    let detail = format!("{field} 要寫成不是空白的字串，現在是 {v}");
                    self.add(ProblemCode::BadValue, &field, detail);
                }
            }
        }
        out
    }

    /// 欄位舊格式就有、這個值格式 `since` 才有。
    fn value_too_new(&mut self, field: &str, value: &str, since: u32) {
        let detail =
            format!("{field} 寫 {value} 是格式 {since} 才有的，要用請把 format 改成 {since}");
        self.add(ProblemCode::FieldNotAllowed, field, detail);
    }

    /// 這一格交哪幾種文字：字要在 `TEXT_KINDS` 裡（示意圖寫 `MOCKUP`，剩下的事寫 `LEFTOVERS`，改完的畫面寫 `SHOTS`），不重複。
    /// 示意圖與改完的畫面不能同一格：AI 交圖只有一個欄位，分不出哪張是哪種。
    fn gives(&mut self, t: &toml::Table) -> Vec<String> {
        if self.format < 4 {
            return Vec::new();
        }
        let gives = self.words((t, "", "gives"), false);
        for (at, (n, g)) in gives.iter().enumerate() {
            let field = format!("gives[{n}]");
            if g == LEFTOVERS && self.format < 7 {
                self.value_too_new(&field, LEFTOVERS, 7);
            } else if g == SHOTS && self.format < 9 {
                self.value_too_new(&field, SHOTS, 9);
            } else if g == TAKE && self.format < 11 {
                self.value_too_new(&field, TAKE, 11);
            } else if !TEXT_KINDS.contains(&g.as_str())
                && ![MOCKUP, LEFTOVERS, SHOTS].contains(&g.as_str())
            {
                let known = TEXT_KINDS.join("、");
                let detail =
                    format!("{field} 寫 \"{g}\"，只能是 {known}、{MOCKUP}、{LEFTOVERS}、{SHOTS}");
                self.add(ProblemCode::BadValue, &field, detail);
            } else if gives.iter().take(at).any(|(_, before)| before == g) {
                self.add(
                    ProblemCode::BadValue,
                    &field,
                    format!("gives 把 {g} 寫了兩次"),
                );
            }
        }
        let has = |kind: &str| gives.iter().any(|(_, g)| g == kind);
        if has(MOCKUP) && has(SHOTS) {
            let detail = format!(
                "同一格不能又交 {MOCKUP} 又交 {SHOTS}：圖都列在同一欄，分不出哪張是示意圖、哪張是改完的畫面，拆成兩格"
            );
            self.add(ProblemCode::BadValue, "gives", detail);
        }
        gives.into_iter().map(|(_, g)| g).collect()
    }

    /// 要讀（或要查）前面哪幾格交的：要是前面、寫了 `gives` 的 AI 格子，不重複。
    fn reads(&mut self, i: usize, t: &toml::Table) -> Vec<String> {
        if self.format < 4 {
            return Vec::new();
        }
        let reads = self.words((t, "", "reads"), false);
        for (nth, (n, target)) in reads.iter().enumerate() {
            let found = self.find(target);
            let outline = found.and_then(|at| self.outline.get(at));
            let why = match (found, outline) {
                _ if reads.iter().take(nth).any(|(_, before)| before == target) => "寫了兩次",
                (None, _) if !self.broken_id_before(i) => "表裡沒有這一格",
                (Some(at), _) if at >= i => "它不在這一格前面",
                // `gives` 只有 AI 格子能寫；寫在別種格子上的那一格自己會報。
                (_, Some(o)) if o.gives == Some(false) => "那一格沒寫 gives，沒有東西可以讀",
                _ => continue,
            };
            let detail = format!("reads 寫 \"{target}\"，{why}");
            self.add(ProblemCode::ReadsInvalid, &format!("reads[{n}]"), detail);
        }
        reads.into_iter().map(|(_, r)| r).collect()
    }

    /// 改了哪些路徑就跑哪些檢查。路徑只有兩種寫法（資料夾、剛好那個檔），不做萬用字元：
    /// 現在想得到的都能用資料夾寫，需要時再加。
    fn pick(&mut self, t: &toml::Table, action: Option<&str>) -> Vec<Pick> {
        use ProblemCode::PickInvalid;
        if self.format < 4 || !t.contains_key("pick") {
            return Vec::new();
        }
        // 動作讀不出來時判不了，那一筆已經報了。
        if let Some(a) = action.filter(|a| *a != RUN_CHECKS) {
            let detail = format!("pick 只有動作是 {RUN_CHECKS} 的格子能寫，這一格是 {a}");
            self.add(PickInvalid, "pick", detail);
        }
        let mut out = Vec::new();
        for (n, item) in self.array(t, "pick").iter().enumerate() {
            let prefix = format!("pick[{n}]");
            let Some(p) = item.as_table() else {
                let detail = format!("{prefix} 要寫成 {{ paths, run }}");
                self.add(ProblemCode::BadValue, &prefix, detail);
                continue;
            };
            self.unknown_keys(p, PICK_KEYS, &prefix);
            let plain =
                |list: Vec<(usize, String)>| list.into_iter().map(|(_, s)| s).collect::<Vec<_>>();
            let paths = plain(self.words((p, &prefix, "paths"), true));
            let run = plain(self.words((p, &prefix, "run"), true));
            for key in PICK_KEYS {
                if p.get(*key)
                    .and_then(Raw::as_array)
                    .is_some_and(Vec::is_empty)
                {
                    let field = join(&prefix, key);
                    self.add(PickInvalid, &field, format!("{field} 至少要寫一個"));
                }
            }
            for path in paths.iter().filter(|p| !is_repo_path(p)) {
                let field = join(&prefix, "paths");
                let detail = format!(
                    "{field} 寫 \"{path}\"，要是相對於 repo 的資料夾（/ 結尾）或檔，不能有 *、:、反斜線、. 或 .. 這種段、空的或只有空白的一段，不能 ~ 開頭，前後不能有空白"
                );
                self.add(PickInvalid, &field, detail);
            }
            for name in run.iter().filter(|r| !is_name(r)) {
                let field = join(&prefix, "run");
                let detail = format!("{field} 寫 \"{name}\"，只能用小寫英文、數字與 -");
                self.add(PickInvalid, &field, detail);
            }
            out.push(Pick { paths, run });
        }
        out
    }

    /// 完成條件三個欄位擺的位置：條件要先有人交、才有關卡鎖、鎖了才有東西逐條判。
    /// 每條規則報在出錯的那一格；讀不出來的格子（`None`）不參與。
    fn criteria_order(&mut self, steps: &[Option<Step>]) {
        use ProblemCode::CriteriaStepsInvalid as Bad;
        let marks = self.criteria.clone();
        let first_give = marks.iter().find(|m| m.1).map(|m| m.0);
        let locks: Vec<usize> = marks.iter().filter(|m| m.3).map(|m| m.0).collect();
        let here = |i: usize| {
            let id = steps.get(i).and_then(Option::as_ref).map(|s| s.id.clone());
            Some((i + 1, id.unwrap_or_default()))
        };
        for &(i, gives, checks, _) in &marks {
            if gives && checks {
                self.at = here(i);
                let detail = "同一格不能又交完成條件又逐條判（gives_criteria 與 checks_criteria 只能寫一個）";
                self.add(Bad, "checks_criteria", detail.to_string());
            }
        }
        for (n, &i) in locks.iter().enumerate() {
            self.at = here(i);
            if n > 0 {
                let detail = format!("鎖完成條件的關卡只能有一個，第 {} 格已經是", locks[0] + 1);
                self.add(Bad, "locks_criteria", detail);
            } else if first_give.is_none_or(|g| g > i) {
                let detail = "鎖完成條件的關卡前面要有一格 gives_criteria = true（交條件的格子）";
                self.add(Bad, "locks_criteria", detail.to_string());
            }
        }
        for &(i, gives, checks, _) in &marks {
            if checks && !gives && locks.first().is_none_or(|l| *l > i) {
                self.at = here(i);
                let detail = "逐條判的格子要在鎖完成條件的關卡（locks_criteria = true）後面";
                self.add(Bad, "checks_criteria", detail.to_string());
            }
        }
        if let (Some(g), None) = (first_give, locks.first()) {
            self.at = here(g);
            let detail =
                "交了完成條件，表裡卻沒有關卡鎖它（要有一格 gate 寫 locks_criteria = true）";
            self.add(Bad, "gives_criteria", detail.to_string());
        }
        self.at = None;
    }

    /// 交剩下的事的格子（`gives` 有 `LEFTOVERS`）與收尾關卡（`ask = "wrap_up"`）要成對：有交沒關卡，存了也沒人擋；
    /// 有關卡沒交，永遠不知道剩幾件。兩格都不能被條件跳過，收尾是最後一格、不能退回（程式已經合併）。
    fn leftovers_order(&mut self) {
        if self.format < 7 {
            return;
        }
        let at = |pick: fn(&Outline) -> bool| -> Vec<usize> {
            let hits = self.outline.iter().enumerate().filter(|(_, o)| pick(o));
            hits.map(|(i, _)| i).collect()
        };
        let (gives, gates) = (at(|o| o.leftovers), at(|o| o.wraps));
        let has = |i: usize, key: &str| self.outline[i].keys.iter().any(|k| k == key);
        let mut bad: Vec<(usize, &str, String)> = Vec::new();
        for &i in gives.iter().skip(1) {
            let first = gives[0] + 1;
            let detail = format!("交剩下的事（{LEFTOVERS}）的格子只能有一個，第 {first} 格已經是");
            bad.push((i, "gives", detail));
        }
        if let (Some(&g), None) = (gives.first(), gates.first()) {
            let detail = format!(
                "交了剩下的事，表裡卻沒有收尾關卡等它們處理完（最後一格要是 gate、ask = \"{WRAP_UP}\"）"
            );
            bad.push((g, "gives", detail));
        }
        for &g in gives.iter().filter(|g| has(**g, "when")) {
            let detail = "交剩下的事的格子不能寫 when：被跳過的話就沒有清單，收尾不知道剩幾件";
            bad.push((g, "when", detail.to_string()));
        }
        for &w in &gates {
            if gives.first().is_none_or(|g| *g > w) {
                let detail = format!("收尾關卡前面要有一格交剩下的事（gives 寫 {LEFTOVERS}）");
                bad.push((w, "ask", detail));
            }
            if w + 1 != self.outline.len() {
                bad.push((w, "ask", "收尾關卡要是最後一格".to_string()));
            }
            for key in ["when", "reject_to", "locks_criteria"] {
                if has(w, key) {
                    bad.push((w, key, format!("收尾關卡不能寫 {key}")));
                }
            }
        }
        for (i, field, detail) in bad {
            self.at = Some((i + 1, self.outline[i].label.clone()));
            self.add(ProblemCode::LeftoversInvalid, field, detail);
        }
        self.at = None;
    }

    /// 看結論那一關（`ask = "conclusion"`）：緊接的前一格要是交結論的 AI 格子，而且一定會做，不然沒有結論可看；
    /// 退回一定是叫那一格重寫；自己不能被條件跳過，跳過就等於沒看過就收掉。
    fn conclusion_order(&mut self) {
        if self.format < 17 {
            return;
        }
        let has = |o: &Outline, key: &str| o.keys.iter().any(|k| k == key);
        let mut bad: Vec<(usize, &str, String)> = Vec::new();
        for (i, gate) in self.outline.iter().enumerate() {
            if !gate.conclusion {
                continue;
            }
            if has(gate, "when") {
                let detail = "看結論的關卡不能寫 when：被跳過的話，沒看過就收掉了";
                bad.push((i, "when", detail.to_string()));
            }
            let before = i.checked_sub(1).and_then(|k| self.outline.get(k));
            // `gives` 讀不出來的那格自己會報。
            if before.is_some_and(|b| b.gives.is_none()) {
                continue;
            }
            let ai = |o: &Outline| o.kind.as_deref() == Some("ai") && o.handoff;
            if !before.is_some_and(|b| ai(b) && !has(b, "when")) {
                let detail = format!(
                    "看結論的關卡，緊接的前一格要是交結論的 AI 格子（gives 寫 {HANDOFF}），而且那格不能寫 when"
                );
                bad.push((i, "ask", detail));
            } else if !has(gate, "reject_to")
                || (gate.reject_to.as_deref())
                    .and_then(|id| self.find(id))
                    .is_some_and(|at| at + 1 < i)
            {
                let detail = "看結論的關卡要寫 reject_to，而且就是緊接的前一格：退回是叫它重寫結論";
                bad.push((i, "reject_to", detail.to_string()));
            }
        }
        for (i, field, detail) in bad {
            self.at = Some((i + 1, self.outline[i].label.clone()));
            self.add(ProblemCode::ConclusionInvalid, field, detail);
        }
        self.at = None;
    }

    /// 同一張表的進度段只能全用一般工作那組、或全用討論類那組：進度條只有一條。
    /// 報在表頭，寫出兩邊各舉一格。
    fn progress_mixed(&mut self) {
        let first_in = |group: &[&str]| {
            self.progress
                .iter()
                .find(|(_, p)| group.contains(&p.as_str()))
                .cloned()
        };
        if let (Some(work), Some(topic)) = (first_in(PROGRESS_WORK), first_in(PROGRESS_TOPIC)) {
            let detail = format!(
                "progress 混用兩種：{} 寫 {}（一般工作），{} 寫 {}（討論類）；同一張表只能用一種",
                work.0, work.1, topic.0, topic.1,
            );
            self.at = None;
            self.add(ProblemCode::BadValue, "progress", detail);
        }
    }

    fn conds(&mut self, i: usize, t: &toml::Table) -> Vec<Cond> {
        use ProblemCode::*;
        let mut out = Vec::new();
        for (n, item) in self.array(t, "when").iter().enumerate() {
            let field = format!("when[{n}]");
            let Some(c) = item.as_table() else {
                self.add(
                    BadValue,
                    &field,
                    format!("{field} 要寫成 {{ fact, op, value }}"),
                );
                continue;
            };
            self.unknown_keys(c, COND_KEYS, &field);
            let fact = self.string(c, &field, "fact", true);
            let op = match self.string(c, &field, "op", true).as_deref() {
                Some("eq") => Some(Op::Eq),
                Some("ne") => Some(Op::Ne),
                Some("gt") => Some(Op::Gt),
                Some("ge") => Some(Op::Ge),
                Some("lt") => Some(Op::Lt),
                Some("le") => Some(Op::Le),
                Some(other) => {
                    let detail = format!("op 寫 \"{other}\"，只能是 eq、ne、gt、ge、lt、le");
                    self.add(BadValue, &join(&field, "op"), detail);
                    None
                }
                None => None,
            };
            let value = self.get(
                (c, &field, "value"),
                true,
                "字串、整數或 true／false",
                |v| match v {
                    Raw::Boolean(b) => Some(Value::Bool(*b)),
                    Raw::Integer(n) => Some(Value::Int(*n)),
                    Raw::String(s) => Some(Value::Str(s.clone())),
                    _ => None,
                },
            );
            let (Some(fact), Some(op), Some(value)) = (fact, op, value) else {
                continue;
            };
            let Some(decl) = self.decls.get(&fact).cloned() else {
                self.add(
                    UnknownFact,
                    &field,
                    format!("條件用到 {fact}，[facts] 裡沒有宣告它"),
                );
                continue;
            };
            // 宣告寫錯的那一樣已經在表頭報過；讀得出來的型別與來源照樣拿來查這條條件。
            if let Some(FactSource::SetBy(step)) = &decl.source
                && let Some(at) = self.find(step).filter(|at| *at >= i)
            {
                let detail = format!("條件用到 {fact}，它要到第 {} 格 {step} 才算得出來", at + 1);
                self.add(FactNotYetKnown, &field, detail);
            }
            if let Some(decl_ty) = decl.ty {
                let ty = decl_ty.as_str();
                let ordering = matches!(op, Op::Gt | Op::Ge | Op::Lt | Op::Le);
                if value.ty() != decl_ty {
                    let detail = format!(
                        "{fact} 宣告成 {ty}，value 的型別卻是 {}",
                        value.ty().as_str()
                    );
                    self.add(OpTypeMismatch, &field, detail);
                } else if ordering && decl_ty != FactType::Int {
                    self.add(
                        OpTypeMismatch,
                        &field,
                        format!("{fact} 是 {ty}，不能比大小（只有 int 可以）"),
                    );
                }
            }
            out.push(Cond { fact, op, value });
        }
        out
    }

    fn path(&mut self, t: &toml::Table, key: &str, required: bool) -> Option<String> {
        let p = self.string(t, "", key, required)?;
        // 只收表所在資料夾底下的檔：這些檔的內容會收進工作裡，不讓一份表把別處的檔帶進來。
        // 這裡擋字面（絕對路徑、..）；連結指到資料夾外由讀檔的那一方判斷、回 `FileError::Outside`。
        // 要放寬成能指到資料夾外，先想清楚誰能改表。
        if p.starts_with('/') || p.split(['/', '\\']).any(|part| part == "..") {
            let detail = format!("{key} 寫 \"{p}\"，要是相對於表所在資料夾的路徑，不能含 ..");
            self.add(ProblemCode::BadPath, key, detail);
        } else if !self.files.contains_key(&p) {
            use ProblemCode::*;
            let (code, why) = match (self.read)(&p) {
                Ok(content) => {
                    self.files.insert(p.clone(), content);
                    return Some(p);
                }
                Err(FileError::Missing) => (MissingFile, "找不到這個檔".to_string()),
                Err(FileError::Outside) => {
                    let why = "它真正的位置在表的資料夾外面（是連結，指出去了）";
                    (FileOutside, why.to_string())
                }
                Err(FileError::NotText) => (FileNotText, "它不是文字檔（要是 UTF-8）".to_string()),
                Err(FileError::Unreadable(e)) => (FileUnreadable, format!("讀不到這個檔：{e}")),
            };
            self.add(code, key, format!("{key} 寫 \"{p}\"，{why}"));
        }
        Some(p)
    }

    fn timeout(&mut self, t: &toml::Table) -> Option<u32> {
        let n = self.integer(t, "", "timeout_min", false)?;
        let ok = u32::try_from(n).ok().filter(|n| *n >= 1);
        if ok.is_none() {
            self.add(
                ProblemCode::BadTimeout,
                "timeout_min",
                format!("timeout_min 寫 {n}，要是 1 到 {} 的整數", u32::MAX),
            );
        }
        ok
    }

    fn on_fail(&mut self, i: usize, t: &toml::Table) -> Option<BackTo> {
        self.back_to(i, t, "on_fail")
    }

    /// `on_fail` 與 `on_conflict` 同一套寫法與指向檢查（`key` 是哪一個）。
    fn back_to(&mut self, i: usize, t: &toml::Table, key: &str) -> Option<BackTo> {
        use ProblemCode::*;
        let f = self.table(t, "", key, false)?;
        self.unknown_keys(f, ON_FAIL_KEYS, key);
        let back_to = self.string(f, key, "back_to", true);
        let max = self.integer(f, key, "max", true);
        if let Some(target) = &back_to {
            let field = &format!("{key}.back_to");
            match self.find(target) {
                // 只能退回自己或前面的格，所以只看到這一格為止。
                None if !self.broken_id_before(i + 1) => self.add(
                    BackToUnknown,
                    field,
                    format!("{field} 寫 \"{target}\"，表裡沒有這一格"),
                ),
                Some(at) if at > i => {
                    let detail = format!(
                        "{field} 寫 \"{target}\"，它在後面（第 {} 格），只能退回自己或前面的格",
                        at + 1
                    );
                    self.add(BackToLater, field, detail);
                }
                Some(at) => {
                    if let Some(w) = self.one_way_between(at, i) {
                        let detail = format!(
                            "{field} 寫 \"{target}\"，會退回到 {w} 之前（{w} 做了就退不回來，例如合併），只能退回它後面的格"
                        );
                        self.add(BackPastOneWay, field, detail);
                    }
                }
                None => {}
            }
        }
        if let Some(n) = max.filter(|n| !(1..=MAX_BACK).contains(n)) {
            let field = format!("{key}.max");
            let detail = format!("{field} 寫 {n}，只能是 1 到 {MAX_BACK}");
            self.add(BadMax, &field, detail);
        }
        Some(BackTo {
            back_to: back_to?,
            max: u32::try_from(max?).ok()?,
        })
    }

    fn ai(&mut self, i: usize, t: &toml::Table, id: Option<&str>) -> Option<Body> {
        let prompt = self.path(t, "prompt", true);
        let conversation = self.string(t, "", "conversation", false);
        let model = self.string(t, "", "model", false);
        let timeout_min = self.timeout(t);
        let on_fail = self.on_fail(i, t);
        let gives_criteria = self.flag(t, "gives_criteria", 3);
        let checks_criteria = self.flag(t, "checks_criteria", 3);
        self.criteria
            .push((i, gives_criteria, checks_criteria, false));
        let gives = self.gives(t);
        let reads = self.reads(i, t);
        let keeps_changes = self.flag(t, "keeps_changes", 4);
        let helpers = self.helpers(t);
        let fresh_after = self.fresh_after(i, t, on_fail.as_ref(), &gives);
        let card = self.word16(t, "card", &[CARD_ASK, CARD_PROGRESS]);
        let conversation = conversation.or(id.map(str::to_string))?;
        Some(Body::Ai {
            prompt: prompt?,
            conversation,
            model,
            timeout_min,
            on_fail,
            gives_criteria,
            checks_criteria,
            gives,
            reads,
            keeps_changes,
            helpers,
            fresh_after,
            card,
        })
    }

    /// `fresh_after`（格式 14 起）：沒寫是 `None`。格式 14 以前寫了，前面已經報「格式 14 才有的欄位」，這裡不再讀。
    /// 對話不能跟別格共用：換掉的會是兩格的對話，另一格也跟著忘了前面做過什麼。
    fn fresh_after(
        &mut self,
        i: usize,
        t: &toml::Table,
        on_fail: Option<&BackTo>,
        gives: &[String],
    ) -> Option<u32> {
        if self.format < 14 {
            return None;
        }
        let n = self.integer(t, "", "fresh_after", false)?;
        let mut bad = Vec::new();
        match on_fail {
            Some(b) if !(1..=i64::from(b.max)).contains(&n) => bad.push(format!(
                "fresh_after 寫 {n}，只能是 1 到 {}（on_fail.max）",
                b.max
            )),
            // 寫了卻讀不出來的，`on_fail` 那一筆已經報了。
            None if !t.contains_key("on_fail") => {
                bad.push("寫 fresh_after 的格子要有 on_fail：不會退回就沒有第幾次".to_string());
            }
            _ => {}
        }
        if !gives.iter().any(|g| g == REVIEW) {
            bad.push(format!(
                "fresh_after 只能寫在交審查的格子（gives 有 \"{REVIEW}\"）"
            ));
        }
        if let Some(mine) = self.outline.get(i).and_then(|o| o.talk.clone()) {
            let taken = format!("{mine}#");
            let clash = (self.outline.iter().enumerate())
                .filter(|(k, _)| *k != i)
                .find(|(_, o)| {
                    (o.talk.as_deref()).is_some_and(|c| c == mine || c.starts_with(&taken))
                });
            if let Some((k, _)) = clash {
                bad.push(format!(
                    "寫 fresh_after 的格子要自己一段對話：第 {} 格也用 \"{mine}\"，或用了 \"{taken}\" 開頭的名字（換人時程式會取這種名字）",
                    k + 1
                ));
            }
        }
        for detail in bad {
            self.add(ProblemCode::BadFreshAfter, "fresh_after", detail);
        }
        u32::try_from(n).ok()
    }

    /// `helpers`（格式 13 起）：沒寫是 0。寫 0 也算錯：不准派就不要寫，不留兩種寫法。
    /// 格式 13 以前寫了，前面已經報「格式 13 才有的欄位」，這裡不再讀。
    fn helpers(&mut self, t: &toml::Table) -> u32 {
        if self.format < 13 {
            return 0;
        }
        let Some(n) = self.integer(t, "", "helpers", false) else {
            return 0;
        };
        if !(1..=MAX_HELPERS).contains(&n) {
            let detail = format!("helpers 寫 {n}，只能是 1 到 {MAX_HELPERS}；不准派就不要寫");
            self.add(ProblemCode::BadHelpers, "helpers", detail);
        }
        if self.redteam {
            let detail = "這份表是亂來那一輪用的（redteam = true），不准派小幫手".to_string();
            self.add(ProblemCode::BadHelpers, "helpers", detail);
        }
        u32::try_from(n).unwrap_or(0)
    }

    fn program(&mut self, i: usize, t: &toml::Table, id: Option<&str>) -> Option<Body> {
        use ProblemCode::*;
        let action = self.string(t, "", "action", true);
        if let Some(a) = action.as_deref().filter(|a| actions::find(a).is_none()) {
            self.add(
                UnknownAction,
                "action",
                format!("action 寫 \"{a}\"，不在內建名單上"),
            );
        }
        let script = self.path(t, "script", false);
        let mut sets = Vec::new();
        for (n, v) in self.array(t, "sets").iter().enumerate() {
            let field = format!("sets[{n}]");
            let Some(name) = v.as_str() else {
                self.add(BadValue, &field, format!("{field} 要寫成字串，現在是 {v}"));
                continue;
            };
            let mine = |d: &Decl| matches!(&d.source, Some(FactSource::SetBy(s)) if Some(s.as_str()) == id);
            if !self.decls.contains_key(name) {
                self.add(
                    SetsUndeclared,
                    &field,
                    format!("sets 列了 {name}，[facts] 裡沒有宣告它"),
                );
            // 來源沒查過關的宣告已經在表頭報過，這裡不再照它報一次。
            } else if self.decls.get(name).is_some_and(|d| d.verified && !mine(d)) {
                let detail = format!("sets 列了 {name}，但 {name} 宣告的來源不是這一格");
                self.add(FactSourceInvalid, &field, detail);
            }
            sets.push(name.to_string());
        }
        let timeout_min = self.timeout(t);
        let on_fail = self.on_fail(i, t);
        let pick = self.pick(t, action.as_deref());
        let reads = self.reads(i, t);
        self.check_words(t, action.as_deref(), &reads);
        let on_conflict = self.on_conflict(i, t, action.as_deref());
        Some(Body::Program {
            action: action?,
            script,
            sets,
            timeout_min,
            on_fail,
            pick,
            reads,
            on_conflict,
        })
    }

    /// `on_conflict`（格式 5 起）：寫法同 `on_fail`，只准寫在會回報衝突的動作上（動作清單的 `conflicts`）。
    /// 格式 5 以前寫了，前面已經報「格式 5 才有的欄位」，這裡不再讀。動作讀不出來時判不了，那一筆已經報了。
    fn on_conflict(&mut self, i: usize, t: &toml::Table, action: Option<&str>) -> Option<BackTo> {
        if self.format < 5 || !t.contains_key("on_conflict") {
            return None;
        }
        if let Some(a) = action.and_then(actions::find).filter(|a| !a.conflicts) {
            let label = self.outline.get(i).map_or("", |o| o.label.as_str());
            let detail = format!(
                "第 {} 格 {label} 的動作 {} 不會回報衝突，on_conflict 用不到",
                i + 1,
                a.name
            );
            self.add(ProblemCode::ConflictNotPossible, "on_conflict", detail);
        }
        self.back_to(i, t, "on_conflict")
    }

    /// 查詞的格子要有詞表與要查的格子，而且不能有條件：被跳過的話，它要查的文字會一直算「還沒查」、網頁看不到。
    /// 別的動作不能寫 `reads`（寫了也沒有程式照做）。動作讀不出來時判不了，那一筆已經報了。
    fn check_words(&mut self, t: &toml::Table, action: Option<&str>, reads: &[String]) {
        use ProblemCode::CheckWordsInvalid as Bad;
        let Some(action) = action.filter(|_| self.format >= 4) else {
            return;
        };
        if action != CHECK_WORDS {
            if t.contains_key("reads") {
                let detail =
                    format!("reads 只有 AI 與動作是 {CHECK_WORDS} 的格子能寫，這一格是 {action}");
                self.add(Bad, "reads", detail);
            }
            return;
        }
        if !t.contains_key("script") {
            let detail = format!("動作 {CHECK_WORDS} 要有 script（詞表檔）");
            self.add(Bad, "script", detail);
        }
        if reads.is_empty() {
            let detail = format!("動作 {CHECK_WORDS} 要有 reads（查哪幾格交的文字）");
            self.add(Bad, "reads", detail);
        }
        if t.contains_key("when") {
            let detail = format!(
                "動作 {CHECK_WORDS} 不能寫 when：被跳過的話，它要查的文字會一直算還沒查；要查的那格自己被跳過時，這一格會直接過"
            );
            self.add(Bad, "when", detail);
        }
    }

    fn gate(&mut self, i: usize, t: &toml::Table) -> Option<Body> {
        use ProblemCode::*;
        let title = self.string(t, "", "title", true);
        let reject_to = self.string(t, "", "reject_to", false);
        let ask = self.word(t, "ask", ASKS);
        let locks_criteria = self.flag(t, "locks_criteria", 3);
        self.criteria.push((i, false, false, locks_criteria));
        if let Some(target) = &reject_to {
            match self.find(target) {
                None if !self.broken_id_before(i) => self.add(
                    RejectToUnknown,
                    "reject_to",
                    format!("reject_to 寫 \"{target}\"，表裡沒有這一格"),
                ),
                Some(at) if at >= i => {
                    let detail =
                        format!("reject_to 寫 \"{target}\"，它不在這一格前面，只能退回前面的格");
                    self.add(RejectToNotEarlier, "reject_to", detail);
                }
                Some(at) => {
                    if let Some(w) = self.one_way_between(at, i) {
                        let detail = format!(
                            "reject_to 寫 \"{target}\"，會退回到 {w} 之前（{w} 做了就退不回來，例如合併），只能退回它後面的格"
                        );
                        self.add(BackPastOneWay, "reject_to", detail);
                    }
                }
                None => {}
            }
        }
        Some(Body::Gate {
            title: title?,
            reject_to,
            ask,
            locks_criteria,
        })
    }

    fn children(&mut self, i: usize, t: &toml::Table) -> Option<Body> {
        // 格式 12 之前寫了 `open` 的那一筆在查欄位時已經報過；不再報缺 `from`，照著補會補錯方向。
        if self.format < 12 && t.contains_key("open") && !t.contains_key("from") {
            return None;
        }
        if self.flag(t, "open", 12) {
            if t.contains_key("from") {
                self.add(
                    ProblemCode::ChildrenFromInvalid,
                    "from",
                    "開著的格子（open = true）不收 from，底下的工作用 job new --under 加"
                        .to_string(),
                );
            }
            return Some(Body::Children {
                from: None,
                open: true,
                wake: self.wake(t),
            });
        }
        if self.format >= 15 {
            for key in FORMAT15_CHILDREN_KEYS
                .iter()
                .filter(|k| t.contains_key(**k))
            {
                let detail = format!("{key} 只有開著的格子（open = true）能寫");
                self.add(ProblemCode::FieldNotAllowed, key, detail);
            }
        }
        let from = self.string(t, "", "from", true)?;
        let why = match self
            .find(&from)
            .and_then(|at| Some((at, self.outline.get(at)?)))
        {
            None if !self.broken_id_before(i) => Some("表裡沒有這一格"),
            Some((at, _)) if at >= i => Some("它不在這一格前面"),
            Some((_, o)) if o.kind.as_deref() == Some("gate") => {
                Some("它是等你的格子，交不出子工作清單")
            }
            Some((_, o)) if o.kind.as_deref() == Some("children") => {
                Some("它是開子工作的格子，交不出子工作清單")
            }
            _ => None,
        };
        if let Some(why) = why {
            self.add(
                ProblemCode::ChildrenFromInvalid,
                "from",
                format!("from 寫 \"{from}\"，{why}"),
            );
        }
        Some(Body::Children {
            from: Some(from),
            open: false,
            wake: None,
        })
    }

    /// 開著的格子叫 AI 起來看的那三個欄位（格式 15 起）；沒寫 `prompt` 是不叫，這時另外兩個寫了也沒用，報出來。
    fn wake(&mut self, t: &toml::Table) -> Option<WakeSpec> {
        if self.format < 15 {
            return None;
        }
        let extra = ["model", "timeout_min"].iter().any(|k| t.contains_key(*k));
        let prompt = self.path(t, "prompt", extra);
        let model = self.string(t, "", "model", false);
        let timeout_min = self.timeout(t);
        Some(WakeSpec {
            prompt: prompt?,
            model,
            timeout_min,
        })
    }
}

/// 程式格子第 `step` 格表裡寫的「不過時退回到哪一格」（從 0 算）：停在這格沒做完時能不能「送回去修」看它。
/// 沒寫、格子不存在、不是程式格子是 `None`。指令（`job retry --send-back`、`job show`）與網頁〔送回去修〕共用這一份。
pub fn send_back_to(table: &Table, step: usize) -> Option<usize> {
    let Body::Program {
        on_fail: Some(b), ..
    } = &table.steps.get(step)?.body
    else {
        return None;
    };
    table.steps.iter().position(|s| s.id == b.back_to)
}

/// 第 `step` 格（從 0 算）審完之後，「只差檢查有沒有過」的條件有沒有一格等檢查能回答：後面有 `wait-ci`、那格沒寫 `when`
/// （一定會走到）、而且排在合併之前。沒有的話，看不出來照舊停下等你；審的 AI 的題目也不提這種標法。
pub fn ci_answers(table: &Table, step: usize) -> bool {
    let is =
        |s: &Step, name: &str| matches!(&s.body, Body::Program { action, .. } if action == name);
    (table.steps.iter().skip(step.saturating_add(1)))
        .find(|s| is(s, WAIT_CI) || is(s, MERGE))
        .is_some_and(|s| is(s, WAIT_CI) && s.when.is_empty())
}
