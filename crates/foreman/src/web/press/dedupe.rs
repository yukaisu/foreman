//! 防連按（格式說明「送出與回應」的防連按）：送出內容一模一樣的，上一次還在做就等它的結果；
//! 上一次成功了，5 秒內再收到也回同一個成功，不再做一次。失敗的不記，馬上可以重按。
//!
//! 刻意這樣，改之前先讀：
//! - 只記在控制程式的記憶體：控制程式剛好在這 5 秒裡重開就忘了。大多數按鈕會讓版本號加一，第二下會回畫面過期；
//!   不加的（〔重新開始〕不寫資料檔；晚點提醒、看過、〔併進〕先等 10 秒與〔復原〕只記帳）重送一次結果一樣，
//!   或只是重記一次同樣的東西，無害。
//! - 記下的成功在三種時候清掉（再來的照常處理）：同一件有別的按鈕送出成功（不管版本號變不變）；
//!   寫入的執行緒說這件變成比記下的更新的版本（自己那次寫入的那則等於記下的，不清；AI 在不在翻面的記帳
//!   版本號不變，也不清）；〔全部看過〕成功時清掉所有記錄，
//!   自己那筆也不記（它還會收掉換模型的提醒，5 秒內又開一則再按，要真的再收一次）。
//! - 改版報告那三顆（`job` 是 null）以改版工作編號（`check.revision`）當「哪一件」：同一份報告上按成功一顆，
//!   同一份的其他記錄就清掉，5 秒內選甲、乙、再選甲，第三下照常寫入、不回第一下的結果。系統通知的〔看完了〕
//!   仍是沒有哪一件：同一則重送第二次本來就回不收；成功時只換掉自己那筆，不清別顆的記錄（清了的話，5 秒內
//!   先有別顆成功、再按〔看完了〕，前一顆的網路重送會回畫面過期）。
//!   刻意不處理：用終端機 `foreman upgrade pick` 改選不加修改次數、也不經這一層，網頁甲 → 指令乙 → 網頁甲在
//!   5 秒內仍回第一下的結果；要兩邊同時操作才碰得到。
//! - 每個函式直接收 `now`（正式的從網頁後端的時鐘取），測試傳固定時間，不睡、不靠全域時鐘。

use crate::store::{JobId, Millis};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::watch;

/// 成功後記多久。
pub const KEEP_MS: Millis = 5_000;

/// 一次送出的身分：送出內容正規化後的字串，與它是哪一件工作（改版報告是那件改版工作；頁面層按鈕、系統通知是 `None`）。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub body: String,
    pub job: Option<JobId>,
    /// 是不是〔全部看過〕（B08 `seen_all`）：只有它成功時清掉每一件的記錄。
    pub seen_all: bool,
}

impl Key {
    /// 照格式算：按鈕、動作、工作、版本號、`check`、`input` 六樣（`serde_json` 的物件鍵照字母排，順序不同算同一次）。
    pub fn of(all: &Value) -> Key {
        let pick = |k: &str| all.get(k).cloned().unwrap_or(Value::Null);
        let six = serde_json::json!({
            "button": pick("button"), "action": pick("action"), "job": pick("job"),
            "version": pick("version"), "check": pick("check"), "input": pick("input"),
        });
        Key {
            body: six.to_string(),
            job: all
                .get("job")
                .and_then(Value::as_i64)
                .or_else(|| super::outer::revision_of(all)),
            seen_all: all.get("button").and_then(Value::as_str) == Some("B08")
                && all.get("action").and_then(Value::as_str) == Some("seen_all"),
        }
    }
}

enum Slot {
    /// 還在做：做完時從這裡收到回應。
    Running(watch::Receiver<Option<Value>>),
    /// 做成功了：回應、完成時間、寫完後的版本號（沒寫的是那時讀到的）。
    Done {
        reply: Value,
        at: Millis,
        version: Option<i64>,
    },
}

/// 進門的結果。
pub enum Enter {
    /// 第一次：照常做，做完用 `finish` 交回結果。
    Go(Ticket),
    /// 一模一樣的還在做：等它的結果（`wait`）。
    Wait(watch::Receiver<Option<Value>>),
    /// 5 秒內成功過：回這個。
    Again(Value),
}

/// 正在做的那一次。丟掉沒交結果（做到一半當掉）時，等它的那幾筆收到 `None`、記錄也收掉。
pub struct Ticket {
    key: Key,
    tx: watch::Sender<Option<Value>>,
}

#[derive(Default)]
pub struct Dedupe {
    slots: Mutex<HashMap<Key, Slot>>,
    /// 寫入的執行緒說過每件最新是第幾版：寫完到交回結果中間這件又被寫了一版，那次成功就不記（不然 5 秒內重送拿到舊的成功）。
    newest: Mutex<HashMap<JobId, i64>>,
}

impl Dedupe {
    pub fn new() -> Dedupe {
        Dedupe::default()
    }

    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Slot>> {
        // 拿鎖的地方都不會在中途當掉；真的中毒了照樣用裡面的。
        self.slots.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn enter(&self, key: Key, now: Millis) -> Enter {
        let mut slots = self.slots();
        match slots.get(&key) {
            Some(Slot::Done { reply, at, .. }) if now - at < KEEP_MS => {
                return Enter::Again(reply.clone());
            }
            // 做的那一次還沒丟掉才等；丟掉了（當掉）就當沒有，照常做。
            Some(Slot::Running(rx)) if rx.has_changed().is_ok() => {
                return Enter::Wait(rx.clone());
            }
            _ => {}
        }
        let (tx, rx) = watch::channel(None);
        slots.insert(key.clone(), Slot::Running(rx));
        Enter::Go(Ticket { key, tx })
    }

    /// 交回結果。`ok` 是成功後要記的版本號（成功才給；失敗給 `None`，不記）。
    pub fn finish(&self, ticket: Ticket, reply: &Value, ok: Option<Option<i64>>, now: Millis) {
        // 寫完之後這件又被寫了一版（通知比交回結果早到）：這次成功不記，再送的照常判斷。
        let superseded = match (ticket.key.job, ok.flatten()) {
            (Some(job), Some(v)) => (self.newest.lock().unwrap_or_else(|e| e.into_inner()))
                .get(&job)
                .is_some_and(|n| *n > v),
            _ => false,
        };
        let ok = if superseded { None } else { ok };
        let mut slots = self.slots();
        match ok {
            Some(version) => {
                // 同一件有別的按鈕成功：那幾筆記錄作廢；〔全部看過〕成功：每一件的都作廢（送來的內容帶了工作編號也一樣）；
                // 其他沒有所屬工作的（系統通知〔看完了〕）只換掉自己那筆。
                let job = ticket.key.job;
                let all = ticket.key.seen_all;
                slots.retain(|k, s| {
                    *k == ticket.key
                        || matches!(s, Slot::Running(_))
                        || (!all && (job.is_none() || k.job != job))
                });
                if all {
                    // 自己那筆也不記：它還會收掉頁頂提醒，5 秒內又開一則再按，要真的再收一次。
                    slots.remove(&ticket.key);
                } else {
                    slots.insert(
                        ticket.key.clone(),
                        Slot::Done {
                            reply: reply.clone(),
                            at: now,
                            version,
                        },
                    );
                }
            }
            None => {
                slots.remove(&ticket.key);
            }
        }
        let _ = ticket.tx.send(Some(reply.clone()));
    }

    /// 寫入的執行緒說第 `job` 件變成第 `version` 版：比記下的新就清掉那幾筆。
    pub fn changed(&self, job: JobId, version: i64) {
        let mut newest = self.newest.lock().unwrap_or_else(|e| e.into_inner());
        let n = newest.entry(job).or_insert(version);
        *n = (*n).max(version);
        drop(newest);
        self.slots().retain(|k, s| match s {
            Slot::Done {
                version: Some(v), ..
            } if k.job == Some(job) => *v >= version,
            _ => true,
        });
    }

    /// 過了 5 秒的收掉（每次進門前順手做，記錄不會一直長）。
    pub fn sweep(&self, now: Millis) {
        self.slots().retain(|_, s| match s {
            Slot::Done { at, .. } => now - *at < KEEP_MS,
            Slot::Running(rx) => rx.has_changed().is_ok(),
        });
    }
}

/// 等一模一樣的那一次做完；它當掉沒交結果回 `None`。
pub async fn wait(mut rx: watch::Receiver<Option<Value>>) -> Option<Value> {
    loop {
        if let Some(reply) = rx.borrow_and_update().clone() {
            return Some(reply);
        }
        rx.changed().await.ok()?;
    }
}
