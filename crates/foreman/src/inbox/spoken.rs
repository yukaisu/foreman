//! 替使用者按（`Ask::Press`，指令 `job press`）：他在編輯器親口說了，那段對話的 AI 才能替他按。
//! 照順序：讀這件 → 現在在哪（`where_now`）、這顆在不在名單上（`listed`）→ 跟網頁一樣判能不能按 → 照現在這一版算票（`spoken_check`）→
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
use crate::engine::program::github::MERGED;
use crate::store::codes::{label, parse};
use crate::store::read::Reader;
use crate::store::spoken::{
    self, Ask, At, Button, Kind, NOT_LISTED, Named, No, SpokenWrite, gate_of, quoted, ticket,
};
use crate::store::writer::Handle;
use crate::store::{JobId, Millis, Read, StoreError};
use crate::typed;
use crate::web::data;
use crate::web::press::table::{Row, Seen, undecided};
use crate::web::press::{once_gated, table};
use crate::worker::gate::Gate;
use serde_json::{Value, json};
use std::path::Path;

/// 放棄只代按面板這一列：還沒決定去處的那種（B31）要他填懂多少、要懂到多深，照舊到面板按。
const DROP_ROW: &str = "B23";

/// 合併時卡上有他說過、還沒有 AI 照做的話，或還在談的事：面板按〔合併〕等於他看過、那幾句不用照做，代按只有 AI 看過。
pub const WORDS_FIRST: &str = "卡上有使用者在〔對話〕說過、還沒有 AI 照做的話，或還在談的事：代按的合併不收，請他到面板看過那幾句再按";

/// 放棄沒帶原因。
pub const NOTE_FIRST: &str = "放棄要先用 --note 寫原因";

/// 這件現在在哪，名單（`spoken::button`）照這個認：停在哪一種關卡、停在合併那格只缺他按、卡上畫著〔放棄〕。
/// 判法直接問面板那幾支，不另抄條件。還沒決定去處的不算畫著〔放棄〕。
pub fn where_now(read: &Read, seen: &Seen) -> Vec<At> {
    let mut at = Vec::new();
    if let Some(kind) = match read {
        Read::Ok(r) => gate_of(r),
        Read::Unreadable(_) => None,
    } {
        at.push(At::Gate(kind));
    }
    if seen.needs_merge_press() {
        at.push(At::MergeStop);
    }
    let drop = table::ROWS.iter().find(|r| r.button == DROP_ROW);
    if !undecided(seen) && drop.is_some_and(|r| r.shows(seen)) {
        at.push(At::Card);
    }
    at
}

/// 停在 `at` 這幾處時，名單上的 `action` 那一顆。
pub fn listed(action: &str, at: &[At]) -> Option<&'static Button> {
    at.iter().find_map(|a| spoken::button(action, *a))
}

/// 名單上這一顆在面板上是哪一列。
pub fn row_of(b: &Button) -> Option<&'static Row> {
    let drop = b.kind == Kind::Drop;
    (table::ROWS.iter()).find(|r| r.action == b.action && (!drop || r.button == DROP_ROW))
}

/// 算票用的比對值，看與送同一支，兩邊算出來的票才一樣；放棄沒帶原因是 `None`。
/// - 核准照面板的比對值，拿掉 `said`：卡上沒人照做的話只有 AI 看過，不能替他記成不用了（送時 `WORDS_FIRST` 先擋）。
/// - 放棄比那句原因與 PR 三種狀態（開著、合了、關了），不比「檢查中」這種細的：講到一半檢查跑完，票不該對不上。
pub fn spoken_check(b: &Button, row: &Row, seen: &Seen, note: Option<&str>) -> Option<Value> {
    if b.kind == Kind::Drop {
        let reason = note.map(str::trim).filter(|n| !n.is_empty())?;
        let pr = seen.side.pr.as_ref().map(|p| {
            let state = match p.state.as_str() {
                MERGED => "merged",
                "closed" => "closed",
                _ => "open",
            };
            json!([p.number, state])
        });
        return Some(json!({"reason": reason, "pr": pr}));
    }
    let mut check = row.check_now(seen).unwrap_or_else(|| json!({}));
    if let Some(c) = check.as_object_mut() {
        c.remove("said");
    }
    Some(check)
}

/// 合併時卡上有沒人照做的話或還在談的事。
pub fn words_first(seen: &Seen) -> bool {
    !seen.words().is_empty() || !seen.talking().is_empty()
}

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
    let seen = data::seen(&read, &side, now);
    let at = where_now(&read, &seen);
    if at.is_empty() {
        return Err(no("這件現在沒停在要你按的關卡"));
    }
    let button = listed(&ask.action, &at).ok_or_else(|| no(NOT_LISTED))?;
    let row = row_of(button).ok_or_else(|| no(NOT_LISTED))?;
    row.judge(&seen)
        .map_err(|_| no("這件現在的狀態不收這個動作"))?;
    if button.action == "pr_merge" && words_first(&seen) {
        return Err(no(WORDS_FIRST));
    }
    let check =
        spoken_check(button, row, &seen, ask.note.as_deref()).ok_or_else(|| no(NOTE_FIRST))?;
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
    match (button.kind, row.input.first()) {
        (Kind::SendBack, Some(field)) => {
            input[*field] = json!(send_back(&text, ask.note.as_deref()))
        }
        // 原因就是看的時候念給他聽、算進票的那句。
        (Kind::Drop, Some(field)) => input[*field] = check["reason"].clone(),
        _ => {}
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
