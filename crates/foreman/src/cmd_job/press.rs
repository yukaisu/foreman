//! `foreman job press <編號> [<哪一顆>] [--said <他打的整則> | --said-file <檔>] [--ticket <票>] [--note <AI 補充>]`：
//! 使用者在編輯器親口說了，替他按（規則在 `store/spoken.rs`，按下去在 `inbox/spoken.rs`）。
//! - 不給哪一顆：列這件現在能替他按哪幾顆，不印票。
//! - 給了、沒給他的話（看）：核准那幾顆印現在這一版的內容，最後一行是票；退回不用先看。
//! - 給了他的話（送）：控制程式核對那句話，過了才按。
//!
//! 刻意這樣，改之前先讀：票只在「看」時印，看的是現在這一版；換版票就對不上，要重看重講。
//! 不收時只講少了什麼，不教怎麼過（`spoken::No::why`）。

use super::args::SaidFrom;
use super::{Ctx, open_reader, report};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::inbox::wire::PressAsk;
use crate::read_file;
use crate::store::codes::label;
use crate::store::spoken::{self, gate_of, ticket};
use crate::store::{JobId, Read, StoreError};
use crate::typed::TICKET;
use crate::web::data;
use crate::web::press::table;

/// 他那句話的檔最多讀多大。為什麼是 64 KiB：要核對的是他打的一則訊息，真的打字很少超過幾 KB；
/// 太大的多半是帶錯檔，讀了也對不到。什麼時候放開：真的有他打的整則超過這個大小、因此不收時。
const SAID_MAX: u64 = 64 * 1024;

pub fn run(
    ctx: &Ctx,
    job: JobId,
    action: Option<&str>,
    said: Option<SaidFrom>,
    ticket: Option<String>,
    note: Option<String>,
) -> u8 {
    let Some(action) = action else {
        return list(ctx, job).unwrap_or_else(|e| report(ctx, &e));
    };
    let said = match said {
        None => return look(ctx, job, action).unwrap_or_else(|e| report(ctx, &e)),
        Some(SaidFrom::Text(t)) => t,
        Some(SaidFrom::File(f)) => match read_file::read_linked(&f, SAID_MAX) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => {
                eprintln!("讀不到 {}：{e}", f.display());
                return 2;
            }
        },
    };
    let ask = PressAsk {
        job,
        action: action.to_string(),
        said,
        ticket,
        note,
    };
    let sent = Door::open_existing(&ctx.db, super::clock()).and_then(|d| d.press(&ctx.db, ask));
    match sent {
        Ok(v) => {
            say(&format!(
                "替使用者{}了工作 {job}（第 {v} 版）。",
                what(action)
            ));
            0
        }
        Err(e) => report(ctx, &e),
    }
}

/// 一顆按鈕做什麼，給人看的動詞。
fn what(action: &str) -> &'static str {
    match action {
        "direction_ok" => "核准方向",
        "mockup_accept" => "核准示意圖",
        "plan_approve" => "核准計畫",
        "direction_change" => "退回方向",
        "mockup_comment" => "退回示意圖",
        "plan_return" => "退回計畫",
        "pr_return" => "退回 PR",
        _ => "按",
    }
}

/// 這件讀到的樣子：（樣子, 附帶的資料, 停在哪一關）。
fn read(ctx: &Ctx, job: JobId) -> Result<Option<Found>, StoreError> {
    let Some(reader) = open_reader(&ctx.db)? else {
        return Err(StoreError::Missing(ctx.db.clone()));
    };
    let now = super::now();
    let Some((read, side)) = data::for_press(&reader, job, now)? else {
        return Err(StoreError::NoSuchJob(job));
    };
    let gate = match &read {
        Read::Ok(r) => gate_of(r),
        Read::Unreadable(_) => None,
    };
    let code = reader.code(job)?;
    Ok(gate.map(|gate| Found {
        reader,
        read,
        side,
        gate,
        name: label(job, code.as_deref()),
    }))
}

struct Found {
    reader: crate::store::read::Reader,
    read: Read,
    side: crate::store::snap::Side,
    gate: foreman_core::needs_you::GateKind,
    name: String,
}

/// 現在能替他按哪幾顆。
fn list(ctx: &Ctx, job: JobId) -> Result<u8, StoreError> {
    let Some(f) = read(ctx, job)? else {
        say(&format!("工作 {job} 現在沒有能替使用者按的。"));
        return Ok(0);
    };
    let seen = data::seen(&f.read, &f.side, super::now());
    let can: Vec<String> = (spoken::BUTTONS.iter())
        .filter(|b| b.at == f.gate)
        .filter(|b| (table::ROWS.iter()).any(|r| r.action == b.action && r.judge(&seen).is_ok()))
        .map(|b| format!("{}（{}）", b.action, what(b.action)))
        .collect();
    if can.is_empty() {
        say(&format!("{} 現在沒有能替使用者按的。", f.name));
    } else {
        say(&format!("{} 現在能替使用者按：{}", f.name, can.join("、")));
    }
    Ok(0)
}

/// 看：核准那幾顆印現在這一版與票。
fn look(ctx: &Ctx, job: JobId, action: &str) -> Result<u8, StoreError> {
    let no = |why: &str| StoreError::SpokenRefused {
        job,
        why: why.to_string(),
    };
    let f = read(ctx, job)?.ok_or_else(|| no("這件現在沒停在要你按的關卡"))?;
    let button = spoken::button(action, f.gate).ok_or_else(|| no(spoken::NOT_LISTED))?;
    if !button.approves {
        say("退回不用先看：把使用者打的整則用 --said-file 帶上送出。");
        return Ok(0);
    }
    let t = ticket_of(&f, action)?.ok_or_else(|| no("這件現在的狀態不收這個動作"))?;
    let texts = f
        .reader
        .texts_shown(&[job])?
        .remove(&job)
        .unwrap_or_default();
    let full = |kind: &str| {
        texts
            .iter()
            .find(|t| t.kind == kind)
            .map(|t| t.body.clone())
    };
    let mut out = Vec::new();
    match action {
        "plan_approve" => {
            out.push("## 計畫全文".to_string());
            out.extend(full("plan"));
            out.push("## 審查結論".to_string());
            out.extend(full("review"));
        }
        "direction_ok" => {
            out.push("## 方向全文".to_string());
            out.extend(full("direction"));
        }
        _ => match &f.side.mockup {
            Some(mock) => {
                out.push(format!("## 第 {} 版示意圖：請他打開圖看過再問", mock.n));
                out.push(mock.images.clone());
            }
            None => out.push("還沒有示意圖。".to_string()),
        },
    }
    out.push(
        "把上面講給使用者聽，這一則只講這一件、不提別件；他打字說好，再帶他打的整則送出。"
            .to_string(),
    );
    out.push(format!("{TICKET}{t}"));
    say(&out.join("\n"));
    Ok(0)
}

/// `action` 照現在這一版算的票；這件讀不出來、現在的狀態不收這顆時是 `None`。
fn ticket_of(f: &Found, action: &str) -> Result<Option<String>, StoreError> {
    let Read::Ok(r) = &f.read else {
        return Ok(None);
    };
    let seen = data::seen(&f.read, &f.side, super::now());
    let row = (table::ROWS.iter()).find(|row| row.action == action && row.judge(&seen).is_ok());
    let Some(row) = row else {
        return Ok(None);
    };
    let check = row
        .check_now(&seen)
        .unwrap_or_else(|| serde_json::json!({}));
    Ok(Some(ticket(&f.name, r.row.version, action, &check)))
}

/// 接手時附在最後的那幾行：停在方向、示意圖、計畫三關時，核准那顆的票（小修的〔開始〕不印）。
/// 接手已經印過全文，他說好就能直接帶這張票送出，不用再看一次。
pub(super) fn takeover_lines(ctx: &Ctx, job: JobId) -> Result<Vec<String>, StoreError> {
    let Some(f) = read(ctx, job)? else {
        return Ok(Vec::new());
    };
    let Some(b) = (spoken::BUTTONS.iter()).find(|b| b.at == f.gate && b.approves) else {
        return Ok(Vec::new());
    };
    let Some(t) = ticket_of(&f, b.action)? else {
        return Ok(Vec::new());
    };
    Ok(vec![
        format!(
            "\n## 替他按\n他聽完上面這版說好，就照這行送出（{}）：`{}`",
            what(b.action),
            super::takeover::command(
                ctx,
                &format!(
                    "press {} {} --ticket {t} --said-file <他打的整則>",
                    f.name, b.action
                )
            )
        ),
        format!("{TICKET}{t}"),
    ])
}
