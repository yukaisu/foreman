//! AI 交的文字、短句、示意圖：型別，與照格子名讀回來。寫在 `apply.rs` 的 `write_said`（跟收下事件同一筆交易）。
//!
//! 讀的時候一律照格子名，不照序號：換版後格子的位置會動。

use super::apply::{json_error, sql_int};
use super::read::Reader;
use super::sorted::Reviewed;
use super::{By, HistoryRow, JobId, JobRow, Millis, RunRow, StoreError};
use crate::taipei::morning;
use foreman_core::criteria::{BLANK, Judged};
use foreman_core::decide::{Note, Skip};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask};
use foreman_core::said::{DROP_AS, EXPLAIN, LEFTOVER_KINDS, MOCKUP, SHOTS, lines_for, plain};
use foreman_core::snapshot::Frozen;
use foreman_core::table::{Body, CHECK_WORDS, Table};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 跟一件事一起寫進資料檔的東西。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// 這次執行的 AI 交的。
    Gave(Gave),
    /// 查詞那格的結論：每次執行交的文字與短句，各自改成查過了（`true`）或沒過。
    /// 一格查好幾格時一份一份判：乾淨的那份不跟著有黑話的那份一起變成沒過、從網頁消失。
    Words { runs: Vec<(u64, bool)> },
    /// 跑檢查那格的結果：寫 `checks` 一列（同一次執行同一個地方重寫覆蓋）。過、不過、停下都寫。
    Checks(CheckSaid),
    /// 取回那格算的 `.github/` 改動內容（JSON，`engine/program/workspace/ci.rs` 的 `CiNote`）：過了才寫一列 `texts`（`ci_files`）。
    CiFiles(String),
    /// 等檢查那格抄來的紀錄（JSON，`ci_log::RedLog`）：不過才寫一列 `texts`（`ci_log`）。
    CiLog(String),
}

/// 一格檢查要存的（資料檔 `checks` 一列，`017_check_head.sql`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckSaid {
    /// `local` 或 `ci`。
    pub place: &'static str,
    pub total: u32,
    pub red: Vec<String>,
    pub skipped: Vec<String>,
    pub flaky: Vec<String>,
    pub first_red: Option<String>,
    /// 測的是哪一顆提交；舊的結果檔看不出來是空的。
    pub head: Option<String>,
    pub full: Option<bool>,
    pub script_changed: Option<bool>,
    /// `passed`、`failed`、`stopped`；看不出來是空的。
    pub outcome: Option<String>,
    /// 留給 GitHub 跑的關名（`CheckFacts::left`）；空的是舊的結果檔與合併那格的重跑，存成 `NULL`。
    pub left_to: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Gave {
    /// （種類, 全文）。
    pub texts: Vec<(String, String)>,
    /// （哪一句, 內容）：一句是字串，怎麼做是字串陣列，刪掉的測試是 `[{test, why}]`。
    pub lines: Vec<(String, serde_json::Value)>,
    pub mockups: Vec<Image>,
    /// 巡查已經把這一版的圖放進產出資料夾的 `mockups/<n>/`（先放檔再記帳）：記的時候 `n` 要等於現有最大版號加 1，
    /// 不等就整筆拒絕，不記一版找不到圖的。沒設產出資料夾（圖沒放）是空的，版號照舊在資料檔裡算。
    pub mockup_n: Option<i64>,
    /// 剩下的事，照交的順序；`None` 是沒交（或交得不合格），跟交空的（沒有剩下的）不同。怎麼存見 `leftovers.rs`。
    pub leftovers: Option<Vec<SaidLeftover>>,
    /// 小事湊成的一批逐件交代的：做完的、這次沒動手的（清單的號）。沒做成、不用做、要使用者決定的寫在 `leftovers` 的 `same_as`。
    pub chores_done: Vec<i64>,
    pub chores_skipped: Vec<i64>,
    /// 動手前再看一次的結論：這件剩下的事 AI 能不能自己做。只有派工單的 `check_first` 要它交。
    pub start_check: Option<StartCheck>,
    /// AI 停下來問你的題，照問的順序：那次執行收尾成 `asked` 時一題寫成 `questions` 一列（`apply.rs` 的 `write_said`）。
    pub questions: Vec<SaidQuestion>,
    /// 以後怎麼防同樣的錯。`None` 是沒交：該問的那格說「過」時整筆拒絕（`prevent.rs` 的 `save`）。
    pub prevent: Option<Box<super::prevent_rows::Prevented>>,
    /// AI 說「不過」那次的逐條結果；說「過」的跟著事件走（`Event::Passed` 的 `report`），這裡是空的。
    pub judged: Option<Judged>,
    /// 審查的 AI 把使用者說過的話分成哪一種（`sorted::from_review`），過不過都存。
    pub sorted: Vec<Reviewed>,
    /// 最後一格的 AI 交的談定的事去了哪裡，一行一筆（`settle_wait.rs`）；只有過的才存。
    pub settled: Vec<GaveSettled>,
}

/// 最後一格的 AI 交的一行去處。`said` 是引的已有的條（S 編號, 組派工單時那條的最後一列）；
/// `rows` 是引這次分類的第幾筆（`Gave::sorted` 的位置，從 0 算；新分出來的還沒有 S 編號，存的時候才換）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GaveSettled {
    pub said: Vec<(i64, i64)>,
    pub rows: Vec<usize>,
    pub to: super::SettledGo,
}

/// AI 交的一件剩下的事（型別放這裡的理由同 `SaidQuestion`）。`kind` 是 `said::LEFTOVER_KINDS`、
/// `drop_as` 是 `said::DROP_AS` 裡的字；`by_job` 是說「有人在做」時的那件工作。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidLeftover {
    pub what: String,
    pub why: String,
    pub kind: String,
    pub kind_why: String,
    pub advice: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_as: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_job: Option<JobId>,
    /// 時候沒到（`later`）在等什麼：等哪件工作做完，或哪天再看（YYYY-MM-DD），至少一樣。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_job: Option<JobId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_on: Option<String>,
    /// 跟哪幾件放一塊（同一個塊名）、為什麼、或併進哪一塊舊的；沒寫不請它補，程式讓它自己一塊（`leftovers.rs` 的 `blocks_for`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_block: Option<i64>,
    /// 跟小事清單第幾件是同一件；在交代這一批時，是在說哪一件。程式查過才算（`chores.rs`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_as: Option<i64>,
    /// 要改的檔在哪個別的專案。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_project: Option<String>,
}

impl SaidLeftover {
    /// 合格的一件：五樣必填都有字、種類認得，要劃掉的有寫是哪一種劃掉。
    pub fn complete(&self) -> bool {
        let words = [&self.what, &self.why, &self.kind_why, &self.advice];
        let drop_as = self.drop_as.as_deref();
        // 要有一個看得懂的字：只有標點或看不見的字元，印出來等於沒寫。
        let said = |w: &&String| w.chars().any(char::is_alphanumeric);
        words.iter().all(said)
            && LEFTOVER_KINDS.contains(&self.kind.as_str())
            && drop_as.is_none_or(|d| DROP_AS.contains(&d))
            && (self.kind != "drop" || drop_as.is_some())
            && self.look_on.as_deref().is_none_or(|d| morning(d).is_some())
            && (self.kind != "later" || self.wait_job.is_some() || self.look_on.is_some())
    }
}

/// 動手前再看一次：`go` 是能自己做，`why` 兩種都要寫（說不能時原因給使用者看）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartCheck {
    pub go: bool,
    pub why: String,
    /// 在等的事還沒發生：下次哪天再看（YYYY-MM-DD）。只有 `go` 是不能時有意思。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_on: Option<String>,
}

impl StartCheck {
    pub fn complete(&self) -> bool {
        let dated = self.look_on.as_deref().is_none_or(|d| morning(d).is_some());
        dated && self.why.chars().any(char::is_alphanumeric)
    }
}

/// AI 要問你的一題（工人結果檔與寫進資料檔 `questions` 用同一個長相；型別放這裡，`store` 不反過來依賴 `worker`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidQuestion {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    pub options: Vec<SaidOption>,
    /// 你不回時照哪個選項（它的 `key`）。
    pub default: String,
    pub due_hours: u32,
    /// AI 標做了之後退得掉：程式沒別的理由擋就當場照 `default` 答（`picks::held_why`、`picks::go_on`）；退不掉的一直等你。
    pub undoable: bool,
    /// 要不要你動手、或答案只有你知道。AI 沒答是 `None`，跟 `Some(true)` 一樣一直等你（`picks::held_why`）。
    /// 沒寫不退回（`trouble` 不查它）：寧可多等一題，不因為漏一欄整次重做。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_you: Option<bool>,
    /// 為什麼建議 `default` 那個，一句；照建議做掉之後畫面列在答案下面。沒寫照收。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// 事後改選另一個時要重做哪一段，20 字內；畫面寫「會重做：…」。沒寫照收，畫面只寫會回到哪一步。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redo: Option<String>,
}

/// 一題的一個選項。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidOption {
    pub key: String,
    pub text: String,
    /// 選了會怎樣。
    pub outcome: String,
    pub recommended: bool,
    /// 選了之後工作去哪裡；沒寫是交回 AI 接著做。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goes: Option<Goes>,
}

/// 選了一個選項之後工作去哪裡：等外部、等使用者通知、等到某日、等另一件、暫停、不做（移到已結束）。
/// 少寫的那格讀成空的，由 `trouble` 說白話的原因。那件工作存不存在這裡不查：使用者選的時候才算數。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "to", rename_all = "snake_case")]
pub enum Goes {
    Outside {
        #[serde(default)]
        what: String,
    },
    Notice {
        #[serde(default)]
        what: String,
    },
    /// YYYY-MM-DD。
    Date {
        #[serde(default)]
        date: String,
    },
    Job {
        #[serde(default)]
        job: JobId,
    },
    Pause,
    End,
}

/// 「在等什麼」最多幾個字：跟記等待的那一側同一個上限，超過的使用者選了也記不進去。
pub const WHAT_MAX: usize = 60;

impl Goes {
    /// 哪裡讓這個去向做不了；做得了回 `None`。
    fn trouble(&self) -> Option<&'static str> {
        match self {
            Goes::Outside { what } | Goes::Notice { what } => {
                let what = what.trim();
                if !what.chars().any(char::is_alphanumeric) {
                    Some("goes 的 what 是空的，要寫在等什麼")
                } else if what.chars().count() > WHAT_MAX {
                    Some("goes 的 what 超過 60 字")
                } else if plain(what) != what {
                    Some("goes 的 what 不能換行，也不能有看不見的字")
                } else {
                    None
                }
            }
            Goes::Date { date } if morning(date).is_none() => {
                Some("goes 的 date 讀不懂，要寫成 2027-01-31 這樣")
            }
            Goes::Job { job } if *job < 1 => Some("goes 的 job 要寫那件工作的編號"),
            Goes::Date { .. } | Goes::Job { .. } | Goes::Pause | Goes::End => None,
        }
    }
}

impl SaidQuestion {
    /// 哪裡讓這一題答不了；答得了回 `None`。答得了：有問題、至少兩個選項、選項的字與後果都有寫、代號不空也不重複、
    /// 預設是其中一個、期限至少一小時、寫了去向的寫得完整，而且 AI 標退得掉（可能到期自己照做）的題預設那個不帶去向。
    pub fn trouble(&self) -> Option<&'static str> {
        let keys: Vec<&str> = self.options.iter().map(|o| o.key.trim()).collect();
        let once = |k: &&str| !k.is_empty() && keys.iter().filter(|other| *other == k).count() == 1;
        let blank = |s: &String| s.trim().is_empty();
        if blank(&self.text) {
            Some("text 是空的")
        } else if keys.len() < 2 {
            Some("options 少於兩個")
        } else if !keys.iter().all(once) {
            Some("options 的 key 有空的或重複的")
        } else if (self.options.iter()).any(|o| blank(&o.text) || blank(&o.outcome)) {
            Some("options 有一個的 text 或 outcome 是空的")
        } else if !self.options.iter().any(|o| o.key == self.default) {
            Some("default 不是任何一個選項的 key")
        } else if self.due_hours < 1 {
            Some("due_hours 不到 1")
        } else if self.undoable
            && (self.options.iter()).any(|o| o.key == self.default && o.goes.is_some())
        {
            // 沒人按，工作就自己結束或收進等待。
            Some("undoable 是 true 的題程式可能馬上照 default 答，default 那個選項不能寫 goes")
        } else {
            (self.options.iter()).find_map(|o| o.goes.as_ref().and_then(Goes::trouble))
        }
    }
}

/// AI 問過、已經答了的一題（給答完那次執行的派工單）。`picked` 是選的那個選項的字，`how` 是 `chosen`／`default`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    pub key: String,
    pub picked: String,
    pub how: String,
}

/// AI 先替使用者選的一題（到期或當場照建議答掉的、沿用使用者之前選的，或之後改選過的）：每個 AI 格子的派工單都帶（`worker/parts.rs` 的 `push_picks`）。
/// `picked` 是現在那個答案的字；`was` 有值是使用者改選過，寫這列原本的答案（照建議答的是 AI 建議的字，沿用的是他之前選的字）；
/// `kept` 是這列原本沿用使用者之前選的（之後改選過也是）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picked {
    pub text: String,
    pub picked: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
}

/// 一張示意圖：檔名（不帶資料夾）、內容的 SHA-256、長寬。資料檔 `mockups.images` 與工人的結果檔用同一個長相。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Image {
    pub name: String,
    pub sha: String,
    pub w: u32,
    pub h: u32,
}

/// 查 `step` 這一格交的文字的那些查詞格子，各自的詞表檔。
pub fn checks_words_of<'a>(table: &'a Table, step: &'a str) -> impl Iterator<Item = &'a str> {
    table.steps.iter().filter_map(move |s| match &s.body {
        Body::Program {
            action,
            script: Some(script),
            reads,
            ..
        } if action == CHECK_WORDS && reads.iter().any(|r| r == step) => Some(script.as_str()),
        _ => None,
    })
}

/// 一個格子走過的樣子。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Visit {
    /// 進過的每次執行與那是第幾次進格，舊的在前。
    pub runs: Vec<(u64, u32)>,
    /// 最後一次走到它時跳過了：為什麼（「changed_lines 不大於 50」）。之後又進過就是空的。
    pub skipped: Option<String>,
}

/// 按〔回一句〕〔退回重做〕時存的退回原因：也印在 `job show` 的歷史給使用者看，所以只寫發生什麼；他打的那句存在〔對話〕。
pub const REPLIED: &str = "使用者回了一句";

/// 見 `Reader::mockup_talk`。`by_you`：示意圖那關是使用者自己按過的（`false` 是〔做到好〕代過的）；還沒過是空的。
/// `said`：他中途說過的話與何時說的，舊的在前。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MockupTalk {
    pub by_you: Option<bool>,
    pub said: Vec<(Millis, String)>,
}

/// 使用者說過的一句（`Reader::all_said`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YouSaid {
    pub at: Millis,
    pub text: String,
    /// 用指令下的：可能是編輯器裡的 AI 代下，不能當成他的原話。
    pub by_cli: bool,
    /// 還沒有 AI 讀到。
    pub unsent: bool,
    /// 他按過「不用了」。
    pub settled: bool,
}

/// 前面一格交的，給後面那格的題目用。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Handed {
    pub step: String,
    /// 第幾次進那一格時交的。
    pub entry: u32,
    /// （種類, 全文）。
    pub texts: Vec<(String, String)>,
    /// 示意圖的檔名。
    pub mockups: Vec<String>,
    /// 沒有東西可以讀的原因。
    pub missing: Option<String>,
}

/// 查詞那格要查的：一次執行交的整份文字與短句。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToCheck {
    pub run: u64,
    /// （種類, 全文）。
    pub texts: Vec<(String, String)>,
    /// （哪一句, 內容）。
    pub lines: Vec<(String, serde_json::Value)>,
}

/// 停在一個關卡時該有的一句短句。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateLine {
    /// 哪一句（`said::LINE_NAMES` 其中一個）。
    pub name: &'static str,
    /// 該由哪一格交。
    pub step: String,
    /// 內容；沒有就是為什麼沒有，給人看的一句話。
    pub value: Result<serde_json::Value, String>,
}

/// 網頁能顯示的一份文字。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRow {
    pub kind: String,
    pub run: i64,
    pub body: String,
    pub sha: String,
    pub at: Millis,
}

/// 網頁能顯示的一句短句；`value` 是資料檔裡的 JSON 原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineRow {
    pub name: String,
    pub run: i64,
    pub value: String,
    pub at: Millis,
    /// 寫這句的那次執行的結果（`runs.result`）；還沒結束、查不到那次執行是空的。
    pub result: Option<String>,
}

impl Reader {
    /// 這件工作走過的每個格子，照名字。從歷史走一遍，遇到換版就換表；讀不回來的舊版那幾段認不出名字，略過。
    pub fn visits(&self, row: &JobRow) -> Result<BTreeMap<String, Visit>, StoreError> {
        let mut out: BTreeMap<String, Visit> = BTreeMap::new();
        self.each_note(row, |table, h| visit_note(&mut out, table, h))?;
        Ok(out)
    }

    /// 歷史從頭走一遍，每一筆連同當時那份步驟表交給 `f`；換版那筆換表。讀不回來的舊版那幾段認不出格子，略過。
    pub(super) fn each_note(
        &self,
        row: &JobRow,
        mut f: impl FnMut(&Table, &HistoryRow),
    ) -> Result<(), StoreError> {
        let history = self.history(row.id)?;
        let first = history.iter().find_map(|h| match &h.note {
            Note::TableSwitched { from, .. } => Some(from.as_str()),
            _ => None,
        });
        let mut table = self.table_or_none(first.unwrap_or(&row.fingerprint))?;
        for h in &history {
            if let Note::TableSwitched { to, .. } = &h.note {
                table = self.table_or_none(to)?;
            } else if let Some(table) = &table {
                f(table, h);
            }
        }
        Ok(())
    }

    /// 示意圖那關是不是使用者自己按過的，與他中途說過的話，照時間排。
    ///
    /// 從使用者按〔開始〕（小修）或〔方向對〕（一般工作）之後第一次進的那格算起（程式自動過的也算）；兩關都沒有的表，
    /// 從第一次走到畫示意圖（或拍改完的畫面）那格、或核准計畫（代過、跳過也算）之後那格算起；
    /// 不收改檔的表（討論、量測、寫文件）從頭算起，程式自己寫的退回原因（`REPLIED`）不算他說的。那之前就被讀走的不算：已經寫進「要改什麼」或方向裡。
    /// 計畫是他自己按核准的，核准之前就被讀走的也不算：他看過計畫才按，再帶會拿舊的話蓋掉它。授權代過的、風險低跳過的分不出
    /// 他看過沒有，照帶。`all` 是真的時候不管核准、全部都給：寫計畫、審計畫的格子用，核准後又退回重寫時才看得到之前的話。
    ///
    /// 到現在為止：各關退回時寫的、任何一格的 AI 讀到的〔對話〕、答 AI 問的題、改完成條件時動到的那幾條與原因（還沒鎖的草稿也算）。
    /// 一格的 AI 讀了就算送到，之後的格子不會再收到，所以要由派工單印給後面的格子；
    /// 只收畫圖那段的話，後來改口的那句不在裡面，審程式會照舊的那句退回。題目照預設答的（到期或當場）、沿用他之前選的，不是他又說了一次，不算。
    /// 照格子的樣子認（交圖的 AI 格子、關卡的 `ask`），不照名字：換版後名字可能不同。
    pub fn mockup_talk(&self, row: &JobRow, all: bool) -> Result<MockupTalk, StoreError> {
        let pictures = |t: &Table, step: usize| {
            (t.steps.get(step)).is_some_and(|s| {
                matches!(&s.body, Body::Ai { gives, .. } if gives.iter().any(|g| g == MOCKUP || g == SHOTS))
            })
        };
        let gate = |t: &Table, step: usize| {
            (t.steps.get(step))
                .is_some_and(|s| matches!(&s.body, Body::Gate { ask: Some(a), .. } if a == MOCKUP))
        };
        let starts = |t: &Table, step: usize| {
            matches!(
                gate_ask(ask_at(t, step)),
                GateAsk::Kind(GateKind::ConfirmStart | GateKind::ConfirmDirection)
            )
        };
        let plan_gate = |t: &Table, step: usize| {
            gate_ask(ask_at(t, step)) == GateAsk::Kind(GateKind::ApprovePlan)
        };
        let mut out = MockupTalk::default();
        let mut said: Vec<(Millis, String)> = Vec::new();
        // 不收改檔的表（討論、量測、寫文件）沒有上面那幾關：從頭算起。寫結論的 AI 接同一段對話，平常都讀過；
        // 對話太長被濃縮、或放太久被清掉換新的時，只剩這裡有。
        let whole = (self.frozen(&row.fingerprint)?.table).no_changes;
        let (mut from, mut by_grant, mut started) = (whole.then_some(0), false, false);
        let mut plan_by_grant = false;
        // 他改之前的那一份：鎖住的與草稿分開記，計畫重寫後兩份不同，混著比會把 AI 改的當成他改的。
        // AI 交的草稿歷史只記條數，原文在那次執行交回的東西裡。
        let (mut locked, mut draft): (Vec<String>, Vec<String>) = Default::default();
        let runs = self.runs(row.id)?;
        self.each_note(row, |table, h| match &h.note {
            Note::Entered { step, run, .. }
                if from.is_none() && (started || pictures(table, *step)) =>
            {
                from = Some(*run);
            }
            Note::GrantPassed { step, .. } if plan_gate(table, *step) => plan_by_grant = true,
            // 被跳過的（風險低不停）也是起點，一樣不清。
            Note::Skipped { step, .. } if plan_gate(table, *step) => started = true,
            Note::Approved { step } if plan_gate(table, *step) => {
                // 使用者自己按的：他看過計畫才按，之前被讀走的話已經在裡面，不再蓋過它。
                if !std::mem::take(&mut plan_by_grant) && !all {
                    said.clear();
                    from = None;
                }
                started = true;
            }
            Note::Approved { step } if from.is_none() && starts(table, *step) => started = true,
            Note::Rejected { note, .. } if from.is_some() && note != REPLIED => {
                said.push((h.at, note.clone()));
            }
            Note::CriteriaGiven { run, .. } => draft = criteria_given(&runs, *run),
            Note::CriteriaLocked { items, .. } => locked.clone_from(items),
            // 改條件也是改主意：不照時間排進來，早先那句會蓋過他後來親手改的條件。
            // 送來的一定是整份：只印他動到的那幾條，沒動的印了會反過來蓋掉他先前的意見。
            Note::CriteriaChanged { items, why, .. } | Note::CriteriaDraftEdited { items, why } => {
                let edits_draft = matches!(h.note, Note::CriteriaDraftEdited { .. });
                let before = if edits_draft { &mut draft } else { &mut locked };
                let old = std::mem::replace(before, items.clone());
                if from.is_some() {
                    said.push((h.at, criteria_edit(&old, items, why)));
                }
            }
            Note::GrantPassed { step, .. }
            | Note::AgreedPassed { step, .. }
            | Note::OwnPassed { step }
                if gate(table, *step) =>
            {
                by_grant = true;
            }
            Note::Approved { step } if gate(table, *step) => {
                out.by_you = Some(!std::mem::take(&mut by_grant));
            }
            Note::QuestionAnswered {
                text, picked, how, ..
            } if from.is_some() && how == "chosen" => {
                said.push((h.at, format!("問「{text}」，答「{picked}」")));
            }
            _ => {}
        })?;
        for c in self.chat_of(row.id)? {
            if c.who == "you" && c.run.zip(from).is_some_and(|(run, from)| run >= from) {
                said.push((c.at, c.text));
            }
        }
        // 同一毫秒的照上面的先後。
        said.sort_by_key(|(at, _)| *at);
        out.said = said;
        Ok(out)
    }

    /// 從開工作起使用者說過的全部，舊的在前：〔對話〕裡說的、退回時寫的、答 AI 問的題、改完成條件動到的那幾條與原因。
    /// 接手的人要看全部，所以不照 `mockup_talk` 從哪一關算起；程式自己寫的退回原因、照預設答或沿用的題不算他說的。
    pub fn all_said(&self, row: &JobRow) -> Result<Vec<YouSaid>, StoreError> {
        let mut out: Vec<YouSaid> = (self.chat_of(row.id)?.into_iter())
            .filter(|c| c.who == "you")
            .map(|c| YouSaid {
                at: c.at,
                settled: c.waived(),
                text: c.text,
                by_cli: false,
                unsent: c.delivered_at.is_none() && c.settled_at.is_none(),
            })
            .collect();
        let runs = self.runs(row.id)?;
        // 改之前的那一份，記法同 `mockup_talk`。
        let (mut locked, mut draft): (Vec<String>, Vec<String>) = Default::default();
        for h in self.history(row.id)? {
            let text = match h.note {
                Note::Rejected { note, .. } if note != REPLIED => note,
                Note::QuestionAnswered {
                    text, picked, how, ..
                } if how == "chosen" => format!("問「{text}」，答「{picked}」"),
                Note::CriteriaGiven { run, .. } => {
                    draft = criteria_given(&runs, run);
                    continue;
                }
                Note::CriteriaLocked { items, .. } => {
                    locked = items;
                    continue;
                }
                Note::CriteriaDraftEdited { items, why } => {
                    let old = std::mem::replace(&mut draft, items);
                    criteria_edit(&old, &draft, &why)
                }
                Note::CriteriaChanged { items, why, .. } => {
                    let old = std::mem::replace(&mut locked, items);
                    criteria_edit(&old, &locked, &why)
                }
                _ => continue,
            };
            let by_cli = match By::parse(&h.actor) {
                Some(By::Web) => false,
                Some(By::Cli) => true,
                _ => continue,
            };
            out.push(YouSaid {
                at: h.at,
                text,
                by_cli,
                unsent: false,
                settled: false,
            });
        }
        // 同一毫秒的照上面的先後。
        out.sort_by_key(|s| s.at);
        Ok(out)
    }

    pub(super) fn table_or_none(&self, fingerprint: &str) -> Result<Option<Table>, StoreError> {
        match self.frozen(fingerprint) {
            Ok(Frozen { table, .. }) => Ok(Some(table)),
            Err(StoreError::NoSuchSnapshot(_) | StoreError::BadSnapshot(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// `steps` 這幾格最近一次交的，照給的順序。最後一次走到時跳過的不拿更早那次的：那份講的已經不是現在這一輪。
    pub fn handed(&self, row: &JobRow, steps: &[String]) -> Result<Vec<Handed>, StoreError> {
        let visits = self.visits(row)?;
        steps
            .iter()
            .map(|step| {
                let none = |why: String| Handed {
                    step: step.clone(),
                    missing: Some(why),
                    ..Handed::default()
                };
                let Some(visit) = visits.get(step) else {
                    return Ok(none("還沒交：還沒走到那格。".to_string()));
                };
                if let Some(why) = &visit.skipped {
                    return Ok(none(format!("跳過了：{why}。")));
                }
                for (run, entry) in visit.runs.iter().rev() {
                    let mut texts = self.texts_of(row.id, *run)?;
                    // 講解是寫給使用者的，不塞進後面格子的題目。
                    texts.retain(|(kind, _)| kind != EXPLAIN);
                    let mockups = self.mockups_of(row.id, *run)?;
                    if !texts.is_empty() || !mockups.is_empty() {
                        return Ok(Handed {
                            step: step.clone(),
                            entry: *entry,
                            texts,
                            mockups,
                            missing: None,
                        });
                    }
                }
                Ok(none("那格做過，但沒有存下它交的。".to_string()))
            })
            .collect()
    }

    /// 查詞那格要查的：`steps` 每格最近一次交的。這次跳過的格子沒有東西要查。
    /// 會交完成條件的格子連完成條件一起查：小修的完成條件直接給使用者看，不一定寫在全文裡。
    pub fn to_check(&self, row: &JobRow, steps: &[String]) -> Result<Vec<ToCheck>, StoreError> {
        if steps.is_empty() {
            return Ok(Vec::new());
        }
        let table = self.frozen(&row.fingerprint)?.table;
        let gives_criteria = |id: &str| {
            (table.steps.iter()).any(|s| {
                s.id == id && matches!(s.body, Body::Ai { gives_criteria, .. } if gives_criteria)
            })
        };
        let visits = self.visits(row)?;
        let mut out = Vec::new();
        for (step, visit) in steps.iter().filter_map(|s| Some((s, visits.get(s)?))) {
            if visit.skipped.is_some() {
                continue;
            }
            for (run, _) in visit.runs.iter().rev() {
                let mut texts = self.texts_of(row.id, *run)?;
                // 講解裡有黑話不退回審查。
                texts.retain(|(kind, _)| kind != EXPLAIN);
                let mut lines = self.lines_of(row.id, *run)?;
                if !texts.is_empty() || !lines.is_empty() {
                    let run = *run;
                    if gives_criteria(step)
                        && let Some(draft) = &row.job.criteria.draft
                    {
                        lines.push(("criteria".to_string(), serde_json::json!(draft)));
                    }
                    out.push(ToCheck { run, texts, lines });
                    break;
                }
            }
        }
        Ok(out)
    }

    /// 停在第 `gate` 格（照現在這份表的序號）時該有的短句：它前面每個 AI 格照 `gives` 要一起交的。
    ///
    /// 同一句有好幾格會交時，只認關卡前面最後一個會交它的格。那格這次跳過就寫跳過的原因，不拿更早那格的頂：
    /// 改 30 行沒審程式時，合併那頁的「審查一句」不能是審計畫那句。
    pub fn gate_summary(&self, row: &JobRow, gate: usize) -> Result<Vec<GateLine>, StoreError> {
        let table = self.frozen(&row.fingerprint)?.table;
        let mut due: Vec<(&'static str, &str)> = Vec::new();
        for step in table.steps.iter().take(gate) {
            let Body::Ai { gives, .. } = &step.body else {
                continue;
            };
            for name in lines_for(gives.iter().map(String::as_str)) {
                match due.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, owner)) => *owner = &step.id,
                    None => due.push((name, &step.id)),
                }
            }
        }
        let visits = self.visits(row)?;
        due.into_iter()
            .map(|(name, step)| {
                let value = match visits.get(step) {
                    None => Err(format!("還沒走到 {step} 那格")),
                    Some(Visit {
                        skipped: Some(why), ..
                    }) => Err(format!("{step} 那格跳過：{why}")),
                    Some(visit) => self.line_given(row.id, name, step, visit)?,
                };
                Ok(GateLine {
                    name,
                    step: step.to_string(),
                    value,
                })
            })
            .collect()
    }

    /// 這一格最後一次交的、能給人看的那句（跟 `lines_shown` 同一個條件）；沒有就說為什麼。
    fn line_given(
        &self,
        job: JobId,
        name: &str,
        step: &str,
        visit: &Visit,
    ) -> Result<Result<serde_json::Value, String>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT value, words FROM lines WHERE job_id = ?1 AND run = ?2 AND name = ?3",
        )?;
        let mut why = None;
        for (run, _) in visit.runs.iter().rev() {
            let found: Option<(String, Option<String>)> = stmt
                .query_row(params![job, sql_int(*run)?, name], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            match found {
                None => {}
                Some((value, words)) if matches!(words.as_deref(), None | Some("passed")) => {
                    return Ok(Ok(serde_json::from_str(&value).map_err(json_error)?));
                }
                // 說最新那次的原因。
                Some((_, words)) => {
                    why.get_or_insert(match words.as_deref() {
                        Some("waiting") => format!("{step} 那格交的還沒查過有沒有黑話"),
                        _ => format!("{step} 那格交的用了黑話，沒過"),
                    });
                }
            }
        }
        Ok(Err(why.unwrap_or_else(|| {
            format!("{step} 那格做過，但沒有存下這句")
        })))
    }

    fn lines_of(
        &self,
        job: JobId,
        run: u64,
    ) -> Result<Vec<(String, serde_json::Value)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT name, value FROM lines WHERE job_id = ?1 AND run = ?2 ORDER BY name",
        )?;
        let rows = stmt
            .query_map(params![job, sql_int(run)?], |r| {
                Ok((r.get(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(name, value)| Ok((name, serde_json::from_str(&value).map_err(json_error)?)))
            .collect()
    }

    fn texts_of(&self, job: JobId, run: u64) -> Result<Vec<(String, String)>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT kind, body FROM texts WHERE job_id = ?1 AND run = ?2 AND kind <> 'ci_log' ORDER BY kind")?;
        let rows = stmt
            .query_map(params![job, sql_int(run)?], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    fn mockups_of(&self, job: JobId, run: u64) -> Result<Vec<String>, StoreError> {
        let images: Option<String> = (self.conn)
            .query_row(
                "SELECT images FROM mockups WHERE job_id = ?1 AND run = ?2",
                params![job, sql_int(run)?],
                |r| r.get(0),
            )
            .optional()?;
        let images: Vec<Image> = match images {
            None => return Ok(Vec::new()),
            Some(text) => serde_json::from_str(&text).map_err(json_error)?,
        };
        Ok(images.into_iter().map(|i| i.name).collect())
    }
}

/// 歷史的一筆記進「走過的每個格子」（`Reader::visits`、`Reader::walked` 共用）。
pub(super) fn visit_note(out: &mut BTreeMap<String, Visit>, table: &Table, h: &HistoryRow) {
    let (Note::Entered { step, .. } | Note::Skipped { step, .. }) = &h.note else {
        return;
    };
    let Some(s) = table.steps.get(*step) else {
        return;
    };
    let visit = out.entry(s.id.clone()).or_default();
    match &h.note {
        Note::Entered { run, entry, .. } => {
            visit.runs.push((*run, *entry));
            visit.skipped = None;
        }
        Note::Skipped { why, .. } => {
            visit.skipped = Some(match why {
                Skip::NoChildren => "沒有要開的子工作".to_string(),
                Skip::ApprovedBefore => "先前核准過，不再問".to_string(),
                Skip::ByYou => "你按了跳過".to_string(),
                Skip::CiFiles { seen } => crate::cmd_job::text::ci_skipped(*seen).to_string(),
                // 同一筆資料寫了兩條條件時分不出是哪一條，都列。
                Skip::CondFalse { fact } => (s.when.iter())
                    .filter(|c| c.fact == *fact)
                    .map(foreman_core::table::Cond::unmet)
                    .collect::<Vec<_>>()
                    .join("，或 "),
            });
        }
        _ => {}
    }
}

/// 第 `run` 次執行的 AI 交的完成條件（`runs.returned` 的 `criteria`），頭尾空白照鎖條件時的寫法去掉。讀不到是空的。
fn criteria_given(runs: &[RunRow], run: u64) -> Vec<String> {
    #[derive(Deserialize)]
    struct Returned {
        #[serde(default)]
        criteria: Vec<String>,
    }
    let returned = (runs.iter())
        .find(|r| r.run == run)
        .and_then(|r| serde_json::from_str::<Returned>(r.returned.as_deref()?).ok());
    let items = returned.map_or_else(Vec::new, |r| r.criteria);
    let trim = |i: String| i.trim_matches(BLANK).to_string();
    items.into_iter().map(trim).collect()
}

/// 使用者改完成條件那次動到的：拿掉、加上哪幾條與原因。改一條的字就是拿掉舊的、加上新的；只換順序、或多寫少寫一條一樣的，兩種都沒有。
fn criteria_edit(old: &[String], new: &[String], why: &str) -> String {
    let only = |a: &[String], b: &[String], how: &str| {
        let list: Vec<&str> = a
            .iter()
            .filter(|i| !b.contains(i))
            .map(String::as_str)
            .collect();
        (!list.is_empty()).then(|| format!("{how}「{}」", list.join("」「")))
    };
    let parts: Vec<String> = [only(old, new, "拿掉"), only(new, old, "加上")]
        .into_iter()
        .flatten()
        .collect();
    if parts.is_empty() {
        return format!("改了完成條件的順序或重複的條目，原因：{why}");
    }
    format!("改完成條件：{}，原因：{why}", parts.join("、"))
}
