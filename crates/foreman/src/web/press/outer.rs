//! 沒有所屬工作的按鈕：改版報告的〔判錯了，退回〕（B61）、〔照這樣換〕（B62）、拿不準時的做法（B67），
//! 系統通知的〔看完了〕（B27 `notice_seen`）、「收尾」裡關掉的剩事的〔拿回來〕（B81）、
//! 還沒處理的剩事的〔做好了〕〔不用做〕（B98、B99，規則在 `store/leftovers.rs` 的 `settle`）、做完的結果的〔看完了〕（B100 `result_seen`），
//! 新面板的〔新增工作〕（B92 `job_new`，內容放在 `input`，規則在 `store/lane.rs`；從記下的事開的多帶 `note`），
//! 新面板的三個開關〔條件到了自己開始〕〔不管每天額度〕（B93、B94，規則在 `store/pace.rs`）、〔工具自己合〕（B103，規則在 `store/grant.rs` 的 `own_switch`），
//! 「避免再犯」那一頁的六顆（B101、B102，設定與內容在 `prevent_press.rs`、規則在 `store/prevent.rs`），
//! 每日整理的反應、看過、〔變成工作〕（B49、B54；是哪一則放在 `input`），
//! 與記下的事的〔記下〕〔劃掉〕〔拿回來〕（B01、B48，內容在 `note_press.rs`、規則在 `store/notes.rs`）。
//! 格式說明「按鈕放在哪」：這幾顆送出時 `job`、`version` 是 null，改版報告那三顆的「哪一份、第幾版」放在
//! `check {revision, version}`，通知放在 `check {report}`，剩事放在 `check {leftover}`，結果放在 `check {job}`。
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
//! - 〔拿回來〕〔做好了〕〔不用做〕沒有版本號可比：能不能拿、收由 `store/leftovers.rs` 的 `take_back`、`settle` 在寫入那筆判斷，重送第二次本來就回不收。
//!   件號不當成防連按的「哪一件」（`revision_of` 只認改版報告）：會跟工作編號撞。
//! - 選做法、留在舊版不加修改次數，同一個畫面可以連按好幾件；防連按以改版報告編號當「同一件」（`dedupe.rs`）。

use super::reply;
use crate::cmd_table::say;
use crate::note_press::{self, Bad as NoteBad};
use crate::prevent_press::{self, Bad};
use crate::store::read::Reader;
use crate::store::writer::Handle;
use crate::store::{
    Act, Actor, By, JobId, KeepAct, LaneNew, Millis, OpenDigest, PaceWrite, PickAct, SettleAct,
    SettleHow, StoreError, TakeBackAct, Words,
};
use crate::web::data::{self, RevisionNow};
use crate::worker::gate::Gate;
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
    Outer {
        button: "B81",
        action: "leftover_take_back",
        check_fields: &["leftover"],
        input: &[],
    },
    Outer {
        button: "B98",
        action: "leftover_done",
        check_fields: &["leftover"],
        input: &[],
    },
    Outer {
        button: "B99",
        action: "leftover_drop",
        check_fields: &["leftover"],
        input: &[],
    },
    Outer {
        button: "B100",
        action: "result_seen",
        check_fields: &["job"],
        input: &[],
    },
    Outer {
        button: "B49",
        action: "digest_react",
        check_fields: &[],
        input: &["item", "reaction", "on"],
    },
    Outer {
        button: "B49",
        action: "digest_seen",
        check_fields: &[],
        input: &["date"],
    },
    Outer {
        button: "B54",
        action: "digest_to_job",
        check_fields: &[],
        input: &["item"],
    },
    Outer {
        button: "B92",
        action: "job_new",
        check_fields: &[],
        input: &[
            "title", "purpose", "project", "stream", "type", "parent", "start", "note",
        ],
    },
    Outer {
        button: "B93",
        action: "start_when_met_set",
        check_fields: &[],
        input: &["on"],
    },
    Outer {
        button: "B94",
        action: "pace_ignore_set",
        check_fields: &[],
        input: &["on"],
    },
    Outer {
        button: "B103",
        action: "own_merge_set",
        check_fields: &[],
        input: &["on"],
    },
];

/// 網頁拿回、關掉剩事時記的原因（畫面沒有地方寫）。
const TOOK_BACK: &str = "你在網頁按了〔拿回來〕";
const DONE_ON_WEB: &str = "你在網頁按了〔做好了〕";
const DROPPED_ON_WEB: &str = "你在網頁按了〔不用做〕";

const NO_TOPIC: &str = "討論的步驟表還沒發布";

/// 走這裡的全部：這張小表加上「避免再犯」那幾顆（`prevent_press::ROWS`）與記下的事那三顆（`note_press::ROWS`）。
pub fn all_rows() -> impl Iterator<Item = &'static Outer> {
    (OUTER_ROWS.iter().chain(prevent_press::ROWS)).chain(note_press::ROWS)
}

/// 這顆、這個動作是不是走這裡。
pub fn find(button: &str, action: &str) -> Option<&'static Outer> {
    all_rows().find(|o| o.button == button && o.action == action)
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

/// 每日整理的三個動作。真的新開了工作、或加進同一天那件才把那件放進回應的 `job`，畫面靠它寫「已放到「以後」」；
/// 加進去的多帶 `joined: true`，畫面改寫加進哪件。
/// 沒成功的：那一則已經不在最近 7 天、研究過的是畫面舊了才按得到，回畫面過期；存檔的錯走 `of_store`；
/// 其他用 `server`（`failed` 那種畫面會在前面加「照步驟表算出來做不了」）。
fn digest_press(
    db: &Path,
    h: &Handle,
    row: &Outer,
    input: &Value,
    now: Millis,
    gate: &Gate,
) -> Result<Value, Value> {
    let digest = (gate.digest()).ok_or_else(|| reply::server("每日整理還沒接上"))?;
    if row.action == "digest_seen" {
        let date = input["date"].as_str().unwrap_or_default();
        return match digest.seen(date, now) {
            Ok(()) => Ok(reply::ok(Value::Null)),
            // 打開清單自動送的，畫面不寫結果：原因印在這裡。
            Err(why) => {
                say(&format!("網頁：每日整理 {date} 沒記到看過：{why}"));
                Err(reply::server(why))
            }
        };
    }
    let id = input["item"]
        .as_i64()
        .ok_or_else(|| reply::server("送出的內容沒寫是哪一則"))?;
    let item = (digest.find(id).map_err(reply::server)?).ok_or_else(|| reply::stale(None))?;
    // 回整個回應；步驟表還沒發布回 `None`。`gather`：〔現在就想試〕攢進同一天那件，〔變成工作〕單獨開。
    let open = |gather: bool| -> Result<Option<Value>, StoreError> {
        let act = OpenDigest {
            date: item.date.clone(),
            key: item.key.clone(),
            url: item.url.clone(),
            brief: crate::digest::brief(&item),
            gather,
        };
        let Some(opened) = h.open_digest(act)? else {
            return Ok(None);
        };
        if !opened.new && !opened.joined {
            return Ok(Some(reply::ok(Value::Null)));
        }
        // 已經開好了：讀不回那件也算成功，畫面會自己重抓。
        let back = Reader::open(db).and_then(|r| data::one_job(&r, opened.job, now, gate));
        let mut out = reply::ok(back.ok().flatten().unwrap_or_default());
        if opened.joined {
            out["joined"] = Value::Bool(true);
        }
        Ok(Some(out))
    };
    if row.action == "digest_to_job" {
        if item.researched.is_some() {
            return Err(reply::stale(None));
        }
        // 開過的（畫面還沒重抓時按到）：什麼都不寫。
        let taken = Reader::open(db)
            .and_then(|r| r.one_read(|s| s.digest_taken(&item.date, &item.key, &item.url)))
            .map_err(|e| reply::of_store(&e))?;
        if taken.is_some() {
            return Ok(reply::ok(Value::Null));
        }
        // 先記反應再開：反應沒記到的話，隔幾天日報又會列同一則。
        digest
            .keep_for_later(&item, now)
            .map_err(|why| reply::server(&why))?;
        return match open(false) {
            Ok(Some(out)) => Ok(out),
            Ok(None) => Err(reply::server(NO_TOPIC)),
            Err(e) => Err(reply::of_store(&e)),
        };
    }
    let (Some(which), Some(on)) = (input["reaction"].as_str(), input["on"].as_bool()) else {
        return Err(reply::server("送出的內容沒寫按了哪一顆、要開還是關"));
    };
    digest
        .react(&item, which, on, now)
        .map_err(|why| reply::server(&why))?;
    // 不看反應是不是剛選上：上次沒開成的，再送一次就補開。
    if which != "now" || !on || item.researched.is_some() {
        return Ok(reply::ok(Value::Null));
    }
    let told = |why: &str| reply::server(format!("反應記下了，但工作沒開成：{why}"));
    let why = match open(true) {
        Ok(Some(out)) => return Ok(out),
        Ok(None) => NO_TOPIC.to_string(),
        // 按〔變成工作〕也一樣開不成，不叫人去按。
        Err(e @ StoreError::NoMainline { .. }) => return Err(told(&e.to_string())),
        Err(e) => e.to_string(),
    };
    Err(told(&format!("{why}。請按〔變成工作〕")))
}

/// 〔看完了〕（B100）：`check.job` 那件做完的結果記成看過；收不收由寫入那筆判（`store/apply.rs` 的 `result_seen`）。
fn result_seen_press(h: &Handle, check: &Value) -> Result<(Value, Option<i64>), Value> {
    let Some(job) = check["job"].as_i64() else {
        return Err(reply::refused("failed", "送出的內容沒寫是哪一件做完的結果"));
    };
    h.result_seen(job, By::Web)
        .map_err(|e| reply::of_store(&e))?;
    Ok((reply::ok(Value::Null), None))
}

/// 〔做好了〕〔不用做〕（B98、B99）：`check.leftover` 那件剩事記成網頁按的做好了或不用做，回剩下它的那件工作。
fn settle_press(
    db: &Path,
    h: &Handle,
    row: &Outer,
    check: &Value,
    now: Millis,
    gate: &Gate,
) -> Result<(Value, Option<i64>), Value> {
    let Some(item) = check["leftover"].as_i64() else {
        return Err(reply::refused("failed", "送出的內容沒寫是哪一件剩下的事"));
    };
    let done = row.action == "leftover_done";
    let words = Words::new(if done { DONE_ON_WEB } else { DROPPED_ON_WEB });
    let words = words.ok_or_else(|| reply::server("原因是空的"))?;
    let how = match done {
        true => SettleHow::Done { how: words },
        false => SettleHow::Dropped { why: words },
    };
    // 先開讀取端再寫，理由同〔拿回來〕。收過的、沒有這件由寫入那筆回不收。
    let reader = Reader::open(db).map_err(reply::server)?;
    let act = SettleAct {
        item,
        how,
        said: None,
        by: By::Web,
    };
    let settled = h.settle(act).map_err(|e| reply::of_store(&e))?;
    let (job, version) = (settled.job, settled.version);
    super::back(&reader, job, version, now, gate).map(|(reply, _)| (reply, None))
}

/// 做一筆。成功回（回應, 改版工作寫完後的修改次數；通知、剩事沒有）。
#[expect(
    clippy::too_many_lines,
    reason = "不屬於某件工作的那幾顆按鈕，每顆怎麼查、怎麼寫各一段"
)]
pub fn press(
    db: &Path,
    h: &Handle,
    row: &Outer,
    all: &Value,
    now: Millis,
    gate: &Gate,
) -> Result<(Value, Option<i64>), Value> {
    let check = &all["check"];
    if row.action.starts_with("digest_") {
        return digest_press(db, h, row, &all["input"], now, gate).map(|reply| (reply, None));
    }
    if row.action.starts_with("note_") {
        // 成功不回哪件工作：清單在整包外層，畫面重抓整包。
        return match note_press::press(h, row.action, &all["input"]) {
            Ok(_) => Ok((reply::ok(Value::Null), None)),
            Err(NoteBad::Sent(why)) => Err(reply::refused("failed", why)),
            Err(NoteBad::Refused(why)) => Err(reply::refused("failed", &why.to_string())),
            Err(NoteBad::Store(e)) => Err(reply::of_store(&e)),
        };
    }
    if row.action.starts_with("prevent_") {
        // 成功不回那件工作：這一頁自己重抓。
        return match prevent_press::press(h, row.action, check, &all["input"]) {
            Ok(_) => Ok((reply::ok(Value::Null), None)),
            Err(Bad::Sent(why)) => Err(reply::refused("failed", why)),
            Err(Bad::Store(e)) => Err(reply::of_store(&e)),
        };
    }
    if row.action == "notice_seen" {
        let Some(report) = check["report"].as_i64() else {
            return Err(reply::refused("failed", "送出的內容沒寫是哪一則回報"));
        };
        h.notice_seen(report).map_err(|e| reply::of_store(&e))?;
        return Ok((reply::ok(Value::Null), None));
    }
    if row.action == "result_seen" {
        return result_seen_press(h, check);
    }
    if matches!(row.button, "B93" | "B94" | "B103") {
        let Some(on) = all["input"]["on"].as_bool() else {
            return Err(reply::refused("failed", "送出的內容沒寫要開還是關"));
        };
        if row.button == "B103" {
            h.own_switch(on).map_err(|e| reply::of_store(&e))?;
            return Ok((reply::ok(Value::Null), None));
        }
        let write = if row.button == "B93" {
            PaceWrite::StartWhenMet(on)
        } else {
            PaceWrite::IgnorePace(on)
        };
        h.pace(write).map_err(|e| reply::of_store(&e))?;
        return Ok((reply::ok(Value::Null), None));
    }
    if row.action == "job_new" {
        let input = &all["input"];
        let text = |k: &str| input[k].as_str().unwrap_or_default().to_string();
        let (parent, start, note) = (&input["parent"], input["start"].as_bool(), &input["note"]);
        let numbers = [parent, note].iter().all(|v| v.is_null() || v.is_i64());
        let (true, Some(start)) = (numbers, start) else {
            return Err(reply::refused(
                "failed",
                "送出的內容沒寫要不要馬上開始，或指揮線、記下的事寫的不是編號",
            ));
        };
        let act = LaneNew {
            title: text("title"),
            purpose: text("purpose"),
            project: text("project"),
            stream: input["stream"].as_str().map(str::to_string),
            work_type: text("type"),
            parent: parent.as_i64(),
            start,
        };
        let reader = Reader::open(db).map_err(reply::server)?;
        let o = (h.open_lane_job_from(act, note.as_i64())).map_err(|e| reply::of_store(&e))?;
        // 回開好的那件，畫面靠它打開說明。
        return super::back(&reader, o.job, o.version, now, gate).map(|(reply, _)| (reply, None));
    }
    if matches!(row.action, "leftover_done" | "leftover_drop") {
        return settle_press(db, h, row, check, now, gate);
    }
    if row.action == "leftover_take_back" {
        let Some(item) = check["leftover"].as_i64() else {
            return Err(reply::refused("failed", "送出的內容沒寫是哪一件剩下的事"));
        };
        let why = Words::new(TOOK_BACK).ok_or_else(|| reply::server("原因是空的"))?;
        let by = By::Web;
        // 先開讀取端再寫：開不了時什麼都還沒動，不會回「沒成功」卻已經拿回來。
        let reader = Reader::open(db).map_err(reply::server)?;
        let took = (h.take_back(TakeBackAct { item, why, by })).map_err(|e| reply::of_store(&e))?;
        // 回另開的那件，沒另開就回原本那件：畫面靠這個分得出放回清單還是另開了一件。
        let job = took.opened.unwrap_or(took.job);
        return super::back(&reader, job, took.version, now, gate).map(|(reply, _)| (reply, None));
    }
    let (Some(revision), Some(version)) = (check["revision"].as_i64(), check["version"].as_i64())
    else {
        return Err(reply::refused(
            "failed",
            "送出的內容沒寫是哪一份改版報告、第幾版",
        ));
    };
    let reader = Reader::open(db).map_err(reply::server)?;
    let look = match data::revision_for_press(&reader, revision).map_err(|e| reply::server(&e))? {
        None => {
            return Err(reply::refused(
                "failed",
                &format!("沒有改版報告 {revision}"),
            ));
        }
        Some(Err(raw)) => return Err(reply::server(raw)),
        Some(Ok(look)) => look,
    };
    let RevisionNow {
        version: current,
        look_run,
        undecided,
    } = look;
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
                editor: false,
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
