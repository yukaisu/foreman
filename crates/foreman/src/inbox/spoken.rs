//! 替使用者按（`Ask::Press`，指令 `job press`）：他在編輯器親口說了，那段對話的 AI 才能替他按。
//! 照順序：讀這件 → 停在哪一關、這顆在不在名單上（`spoken::button`）→ 跟網頁一樣判能不能按 → 照現在這一版算票 →
//! 讀那段對話、六件檢查（`spoken::check`）→ 記一列 → 用帶著那一列的 `Handle` 複本走網頁按鈕同一條路（`once_gated`）。
//! 寫入那一筆再查一次那一列（`store/apply.rs` 的 `write`），這裡漏了也擋得到。
//!
//! 刻意這樣，改之前先讀：
//! - 誰下的只問作業系統（`who`、`peer`），在哪段對話、是不是背景也從連進來那支程式的環境認，要求裡不帶。
//! - 走網頁按鈕那段程式，不另寫一套：面板會擋的這裡一樣擋，卡片開著〔做到好〕的照樣一路走。
//! - 不收時只講少了哪一件（`No::why`），不教怎麼過。
//!
//! 控制程式開著時在它那邊跑（`serve`）；沒開時指令自己拿到寫入權，照自己的環境跑同一支（`door`），
//! 那時不知道舊看板在哪，資料檔沒有的編號都當成還沒結束的別件。

use super::wire::PressAsk;
use crate::store::codes::{label, parse};
use crate::store::read::Reader;
use crate::store::spoken::{
    self, Ask, NOT_LISTED, Named, No, SpokenWrite, gate_of, quoted, ticket,
};
use crate::store::writer::Handle;
use crate::store::{JobId, Millis, Read, StoreError};
use crate::typed;
use crate::web::data;
use crate::web::press::{once_gated, table};
use crate::worker::gate::Gate;
use serde_json::{Value, json};
use std::path::Path;

/// 連進來的是哪段對話、環境像不像背景對話。
pub struct From<'a> {
    pub talk: Option<&'a str>,
    pub background: bool,
    /// 舊看板的資料夾；不知道是 `None`。
    pub board: Option<&'a Path>,
    /// Claude Code 的設定資料夾（對話紀錄、`sessions/` 在底下）；找不到是 `None`，一律不收。
    pub config: Option<&'a Path>,
}

/// 按下去了，回寫完後的版本號。
pub fn press(
    db: &Path,
    h: &Handle,
    gate: &Gate,
    from: &From,
    ask: &PressAsk,
    now: Millis,
) -> Result<i64, StoreError> {
    let job = ask.job;
    let no = |why: &str| StoreError::SpokenRefused {
        job,
        why: why.to_string(),
    };
    let reader = Reader::open(db)?;
    let Some((read, side)) = data::for_press(&reader, job, now)? else {
        return Err(StoreError::NoSuchJob(job));
    };
    let Read::Ok(r) = &read else {
        return Err(no("這件讀不出來"));
    };
    let gate_kind = gate_of(r).ok_or_else(|| no("這件現在沒停在要你按的關卡"))?;
    let button = spoken::button(&ask.action, gate_kind).ok_or_else(|| no(NOT_LISTED))?;
    let row = (table::ROWS.iter())
        .find(|row| row.action == ask.action)
        .ok_or_else(|| no(NOT_LISTED))?;
    let seen = data::seen(&read, &side, now);
    row.judge(&seen)
        .map_err(|_| no("這件現在的狀態不收這個動作"))?;
    let check = row.check_now(&seen).unwrap_or_else(|| json!({}));
    let code = reader.code(job)?;
    let version = r.row.version;
    let now_ticket = ticket(&label(job, code.as_deref()), version, &ask.action, &check);
    let scene = (from.talk.zip(from.config))
        .map(|(talk, config)| typed::scene(config, talk))
        .unwrap_or_default();
    let front = (from.talk.zip(from.config))
        .is_some_and(|(_, config)| scene.front(&config.join("sessions"), from.background));
    let used = reader.spoken_used()?;
    let open = |n: Named| reader.still_open(n, from.board);
    let checked = spoken::check(&Ask {
        scene: &scene,
        front,
        said: &ask.said,
        button,
        job,
        code: code.as_deref().and_then(parse),
        ticket: ask.ticket.as_deref(),
        now: &now_ticket,
        since: r.row.waiting_since.unwrap_or(Millis::MAX),
        open: &open,
        used: &used,
    });
    let said = checked.map_err(|e: No| no(e.why()))?;
    let text = quoted(said);
    let id = h.spoken(SpokenWrite {
        job,
        action: ask.action.clone(),
        said_id: said.id.clone(),
        said: text.clone(),
        said_at: scene.at(said),
    })?;
    let mut input = json!({});
    if let (false, Some(field)) = (button.approves, row.input.first()) {
        input[*field] = json!(send_back(&text, ask.note.as_deref()));
    }
    let all = json!({
        "button": row.button,
        "action": row.action,
        "job": job,
        "version": version,
        "check": check,
        "input": input,
    });
    let (reply, done) = once_gated(db, &h.for_spoken(id), gate, &all, now);
    match done {
        Some(v) => Ok(v.unwrap_or(version)),
        None => Err(refused(job, &reply)),
    }
}

/// 退回去改時送出的字：他說的整則，AI 補充的另起一段。做事的 AI 兩段都讀得到。
pub fn send_back(said: &str, note: Option<&str>) -> String {
    match note.map(str::trim).filter(|n| !n.is_empty()) {
        Some(note) => format!("使用者說的：{said}\nAI 補充：{note}"),
        None => format!("使用者說的：{said}"),
    }
}

/// 網頁那條路回的不收換成資料檔的錯。種類照回應的 `error` 欄（`web/press/reply.rs`），不比對整句的字。
pub fn refused(job: JobId, reply: &Value) -> StoreError {
    let raw = reply["raw"].as_str().unwrap_or_default();
    let no = |why: &str| StoreError::SpokenRefused {
        job,
        why: why.to_string(),
    };
    match reply["error"].as_str() {
        Some("stale") => no(No::Changed.why()),
        // 寫入回的資料檔錯已經帶著「資料檔出錯：」，拿掉再包一次，開頭才不會重複。
        Some("server") => {
            let head = StoreError::Db(String::new()).to_string();
            StoreError::Db(raw.strip_prefix(&head).unwrap_or(raw).to_string())
        }
        // 寫入那一筆不收代按（`take`、小修的〔開始〕）只帶原因，面板也會擋的（判不過、不能按）是整句：都照給，
        // 前面的「不替使用者按」由這裡的錯再加一次。
        _ => no(raw),
    }
}
