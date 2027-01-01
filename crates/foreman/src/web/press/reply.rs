//! 按鈕送出的五種回應，與每次送出印的一行摘要。資料檔的錯對到哪一種，照格式說明「做不了」「資料檔出錯時」兩張表。

use crate::cmd_table::say;
use crate::store::StoreError;
use crate::web::source::FORMAT;
use foreman_core::decide::Refusal;
use serde_json::{Value, json};

pub fn ok(job: Value) -> Value {
    json!({"format": FORMAT, "ok": true, "job": job})
}

pub fn stale(current: Option<i64>) -> Value {
    json!({"format": FORMAT, "ok": false, "error": "stale", "current_version": current})
}

pub fn refused(reason: &str, raw: &str) -> Value {
    json!({"format": FORMAT, "ok": false, "error": "refused", "reason": reason, "raw": raw})
}

pub fn server(raw: impl std::fmt::Display) -> Value {
    json!({"format": FORMAT, "ok": false, "error": "server", "raw": raw.to_string()})
}

/// 寫入回的錯換成回應。逐列寫、不寫 `_`：資料檔多一種錯時這裡編不過，逼著想清楚畫面收到什麼。
/// 「畫面收不到」的那幾種（只有指令、巡查會遇到）照 `server` 回並印一行：真的遇到表示這裡接錯了。
pub fn of_store(e: &StoreError) -> Value {
    let failed = || refused("failed", &e.to_string());
    match e {
        StoreError::Stale { current, .. } => stale(Some(*current)),
        StoreError::Refused(why) => match why {
            Refusal::Finished => refused("finished", &e.to_string()),
            Refusal::NotNow => refused("not_now", &e.to_string()),
            // 網頁不帶執行編號，只會在這裡把讀到的編號帶進去之後才遇到：照畫面過期回。
            Refusal::StaleRun { .. } => stale(None),
            Refusal::WrongFact { .. }
            | Refusal::BadGiven { .. }
            | Refusal::TableBroken { .. }
            | Refusal::BadCriteria { .. } => failed(),
        },
        StoreError::BadSnapshot(_)
        | StoreError::NoSuchSnapshot(_)
        | StoreError::BadState { .. }
        | StoreError::BadGiven(_)
        | StoreError::NoSuchJob(_)
        | StoreError::EmptyProject
        | StoreError::BadMergeTarget { .. }
        | StoreError::OldTable(_)
        | StoreError::NotPublished { .. }
        // 改版報告的選做法、留在舊版不收（沒停在先看那關、判斷後動過這類），原文給人看。
        | StoreError::UpgradeRefused { .. }
        // 還有剩下的事沒處理就放棄、併進別件：原文寫還有幾件。
        | StoreError::LeftoversOpen { .. }
        | StoreError::NoSuchLeftover(_)
        | StoreError::NoSuchBlock(_)
        | StoreError::LeftoverSettled(_)
        | StoreError::BadLeftover { .. }
        | StoreError::NoSuchPrevent(_) => failed(),
        StoreError::PreventStale(_) => stale(None),
        // 不能這樣放著等、〔新增工作〕〔升級成子專案〕不收、還有沒談定的不能合、談定的沒交代不能結束：整句就是給使用者看的，畫面照寫（代按不收只帶原因，`inbox/spoken.rs` 再加開頭）。
        StoreError::WaitRefused { why, .. }
        | StoreError::LaneRefused(why)
        | StoreError::StillTalking(why)
        | StoreError::SettledLeft(why)
        | StoreError::PreventRefused(why)
        | StoreError::SpokenRefused { why, .. } => refused("told", why),
        StoreError::NoMainline { .. } | StoreError::Lent { .. } | StoreError::NoSub { .. } => refused("told", &e.to_string()),
        // 系統通知已經看過、不是系統通知、沒有這則：這則現在不收〔看完了〕。
        StoreError::ReportRefused { .. } => refused("not_now", &e.to_string()),
        StoreError::Closed | StoreError::Db(_) | StoreError::Io(_) => server(e),
        StoreError::Locked { .. }
        | StoreError::TooNew { .. }
        | StoreError::NotCurrent { .. }
        | StoreError::Table { .. }
        | StoreError::NoSuchVersion { .. }
        | StoreError::SwitchRefused { .. }
        | StoreError::SwitchMoved { .. }
        | StoreError::NoSwitch { .. }
        | StoreError::NoRiskWhy { .. }
        | StoreError::BadUnder { .. } // 加在統籌工作底下、拿出來只有指令，不會遇到。
        | StoreError::RearrangeRefused { .. }
        // 談到哪只有指令存得了，不會遇到。
        | StoreError::TalkStale { .. }
        | StoreError::TalkTooLong { .. }
        | StoreError::SaidRefused { .. }
        | StoreError::ChoreRefused { .. } // 小事清單只有指令拿得掉，不會遇到。
        | StoreError::LookRefused { .. } // 只有指令標的回這種。
        | StoreError::BriefRefused { .. } | StoreError::DueRefused { .. } | StoreError::MainlineRefused(_) | StoreError::SubprojectRefused(_) // 同上。
        // 網頁開工作有兩處：每日整理（專案固定「不分專案」）、〔拿回來〕另開的小修（開不成包成 `BadLeftover`），都不會遇到。
        | StoreError::ProjectNotReady { .. }
        // 網頁〔合併〕〔開始〕〔看過了，推上去〕〔收掉〕一定帶他看到的那一版，不會遇到。
        | StoreError::MergeOnWeb { .. }
        | StoreError::StartOnWeb { .. }
        | StoreError::CiOnWeb { .. }
        | StoreError::ConclusionOnWeb { .. }
        | StoreError::ConclusionRefused { .. } // 記給他看過只有指令。
        // 網頁的回 `Stale`（畫面重抓，看得到新的那句），不會遇到。
        | StoreError::WordsWaiting { .. }
        | StoreError::Unsorted { .. }
        | StoreError::NoSuchEffect(_) | StoreError::TidyNotSaved(_) // 只有巡查會遇到。
        | StoreError::NoReply { .. }
        | StoreError::Missing(_)
        | StoreError::Inbox(_) => {
            say(&format!("網頁：按鈕寫入遇到畫面不該收到的錯：{e}"));
            server(e)
        }
    }
}

/// 回應的一句話（摘要行用）：成功（第幾版）、畫面過期、做不了（原因）、後端出錯。
pub fn gist(reply: &Value) -> String {
    if reply["ok"] == json!(true) {
        return match reply["job"]["version"].as_i64() {
            Some(v) => format!("成功（第 {v} 版）"),
            None => "成功".to_string(),
        };
    }
    match reply["error"].as_str().unwrap_or("") {
        "stale" => match reply["current_version"].as_i64() {
            Some(v) => format!("畫面過期（現在第 {v} 版）"),
            None => "畫面過期".to_string(),
        },
        "refused" => format!(
            "做不了（{}：{}）",
            reply["reason"].as_str().unwrap_or(""),
            reply["raw"].as_str().unwrap_or("")
        ),
        "not_paired" => "沒配對".to_string(),
        _ => format!("後端出錯（{}）", reply["raw"].as_str().unwrap_or("")),
    }
}
