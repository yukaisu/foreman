//! 沒有所屬工作的按鈕：改版報告的〔判錯了，退回〕（B61）、〔照這樣換〕（B62）、拿不準時的做法（B67），
//! 與系統通知的〔看完了〕（B27 `notice_seen`）。格式說明「按鈕放在哪」：這幾顆送出時 `job`、`version` 是 null，
//! 改版報告那三顆的「哪一份、第幾版」放在 `check {revision, version}`，通知放在 `check {report}`。
//!
//! ```text
//! 找到這張小表的一列 → 讀那份改版報告 → 修改次數對不上回畫面過期 → 不在先看那關回 not_now
//!   → 交給寫入的執行緒，修改次數在同一筆交易再比一次 → 成功回 {ok: true, job: null}（畫面重抓整包）
//! ```
//!
//! 刻意這樣，改之前先讀：
//! - 不經工作那張按鈕處理表（`table.rs`）：那張表每列都靠「這件工作現在的樣子」判斷，這幾顆的對象是改版工作
//!   本身停在先看那關、或一則通知，判斷寫在這裡。
//! - 〔照這樣換〕還有拿不準沒選時不收，跟面板畫成按不動問同一句（`store::read::undecided`）。
//!   指令 `foreman job approve` 不擋：網頁上不讓你漏選就換，指令照舊（沒選的照舊版走）。
//! - 選做法、留在舊版不加修改次數，同一個畫面可以連按好幾件；防連按以改版報告編號當「同一件」（`dedupe.rs`）。

use super::reply;
use crate::store::read::Reader;
use crate::store::writer::Handle;
use crate::store::{Act, Actor, By, JobId, KeepAct, PickAct, StoreError};
use crate::web::data::{self, RevisionNow};
use foreman_core::decide::Event;
use serde_json::Value;
use std::path::Path;

/// 這幾顆送什麼：按鈕、動作、`check` 欄名、`input` 欄名（抄格式說明動作表那幾列，`tests/web_press_table.rs` 對回正本）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outer {
    pub button: &'static str,
    pub action: &'static str,
    pub check_fields: &'static [&'static str],
    pub input: &'static [&'static str],
}

pub const OUTER_ROWS: &[Outer] = &[
    Outer {
        button: "B61",
        action: "upgrade_keep_old",
        check_fields: &["revision", "version"],
        input: &["job"],
    },
    Outer {
        button: "B62",
        action: "upgrade_apply",
        check_fields: &["revision", "version"],
        input: &[],
    },
    Outer {
        button: "B67",
        action: "upgrade_pick",
        check_fields: &["revision", "version"],
        input: &["job", "choice"],
    },
    Outer {
        button: "B27",
        action: "notice_seen",
        check_fields: &["report"],
        input: &[],
    },
];

/// 這顆、這個動作是不是走這裡。
pub fn find(button: &str, action: &str) -> Option<&'static Outer> {
    OUTER_ROWS
        .iter()
        .find(|o| o.button == button && o.action == action)
}

/// 防連按與摘要行用的「哪一件」：改版報告那三顆是改版工作編號；通知與其他是 `None`。
pub fn revision_of(all: &Value) -> Option<JobId> {
    let (button, action) = (all["button"].as_str()?, all["action"].as_str()?);
    let o = find(button, action)?;
    if o.check_fields.contains(&"revision") {
        all["check"]["revision"].as_i64()
    } else {
        None
    }
}

/// 做一筆。成功回（回應, 改版工作寫完後的修改次數；通知沒有）。
pub fn press(
    db: &Path,
    h: &Handle,
    row: &Outer,
    all: &Value,
) -> Result<(Value, Option<i64>), Value> {
    let check = &all["check"];
    if row.action == "notice_seen" {
        let Some(report) = check["report"].as_i64() else {
            return Err(reply::refused("failed", "送出的內容沒寫是哪一則回報"));
        };
        h.notice_seen(report).map_err(|e| reply::of_store(&e))?;
        return Ok((reply::ok(Value::Null), None));
    }
    let (Some(revision), Some(version)) = (check["revision"].as_i64(), check["version"].as_i64())
    else {
        return Err(reply::refused(
            "failed",
            "送出的內容沒寫是哪一份改版報告、第幾版",
        ));
    };
    let reader = Reader::open(db).map_err(reply::server)?;
    let now = match data::revision_for_press(&reader, revision).map_err(|e| reply::server(&e))? {
        None => {
            return Err(reply::refused(
                "failed",
                &format!("沒有改版報告 {revision}"),
            ));
        }
        Some(Err(raw)) => return Err(reply::server(raw)),
        Some(Ok(now)) => now,
    };
    let RevisionNow {
        version: current,
        look_run,
        undecided,
    } = now;
    // 舊畫面上的改版工作已經往下走：回畫面過期，不是「現在不能按」。
    if version != current {
        return Err(reply::stale(Some(current)));
    }
    let Some(run) = look_run else {
        return Err(reply::refused(
            "not_now",
            "這件現在的狀態不收這個動作：改版報告不在等你看",
        ));
    };
    let input = &all["input"];
    let target = || {
        input["job"]
            .as_i64()
            .ok_or_else(|| reply::refused("failed", "送出的內容沒寫是哪件舊工作"))
    };
    let written = match row.action {
        "upgrade_apply" => {
            if undecided > 0 {
                return Err(reply::refused(
                    "not_now",
                    &format!("還有 {undecided} 件拿不準的沒選做法"),
                ));
            }
            let act = Act::new(
                revision,
                Event::Approve { run },
                Actor::Web { seen: version },
            );
            h.apply(act)
        }
        "upgrade_pick" => {
            let job = target()?;
            let Some(choice) = input["choice"].as_str().filter(|c| !c.is_empty()) else {
                return Err(reply::refused("failed", "送出的內容沒寫選哪個做法"));
            };
            h.pick_upgrade(PickAct {
                upgrade: revision,
                job,
                choice: choice.to_string(),
                seen: version,
                by: By::Web,
            })
        }
        "upgrade_keep_old" => {
            let job = target()?;
            h.keep_upgrade(KeepAct {
                upgrade: revision,
                job,
                seen: version,
                by: By::Web,
            })
        }
        other => return Err(reply::server(format!("{other} 在小表裡卻沒有寫怎麼做"))),
    };
    let applied = written.map_err(|e: StoreError| reply::of_store(&e))?;
    Ok((reply::ok(Value::Null), Some(applied.version)))
}
