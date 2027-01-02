//! 合併後（或收尾、做完後）改選 AI 先照建議選掉的一題：照原本那件另開一件，照使用者新選的重做。整段一筆交易。
//! 是 `apply.rs` 的子模組；另開那幾段跟〔重新開啟〕共用（`reopen.rs` 的 `given_now`、`copy_new`、`copyable`），
//! 能不能改跟〔確定改選〕問同一支 `picks::where_to`。
//!
//! 刻意這樣，改之前先讀：
//! - 原本那件一個字都不改（答案、歷史、版本）：合併過的程式已經在 main 上，倒不回去。新那件的歷史記一筆 `RepickedLater`，
//!   原本那件靠它查「已另開」（`fixed_for`）。
//! - 新那件的 `came_from` 是空的：〔重新開啟〕順著它認剩下的事、每日整理那一則，記了之後新那件放棄再重新開啟，
//!   會把原本那件的剩事認成自己的。所以 `chores::again`、`sorted::follow`、`digest::carry`、`point_back` 都不叫。
//!   新那件被〔重新開啟〕另開的那幾件才填 `came_from`（指新那件），`fixed_for` 順著它往下找，也算同一件。
//!   往下找只認歷史記著 `Reopened`、從上一件開出來的：補答工作（`prevent.rs` 的 `open_ask`）與外面送進來的也會填
//!   `came_from`，認進來的話新那件一放棄、巡查開了補答，原本那件就再也另開不了。
//! - 按了就馬上開始（`Opening::StartNow`）：使用者按下去就是要做。核准計畫、合併照那張表的規則走，沒有放鬆。
//! - 連按兩下、兩個分頁同時按：寫入只有一條執行緒，先查再寫之間不會插進別的寫入；查到另開的那件還沒結束、選一樣的就回那件。
//! - 放棄而沒合併過的不給（`picks::where_to`）：沒有改動進過 main，要做就〔重新開啟〕，不多一條路。
//! - 帶去向（先不做、暫停）的選項不收：那是對原本那件的處置，合併後沒意義。
//! - 同一題 AI 問過兩次的，只有最新那筆能另開（`repick_at` 先問 `picks::superseded`）：不然兩筆各開一件，「選一樣的回那件」就失效。
//!
//! 測試在 `tests/store_repick_later.rs`；`where_to` 的表在 `tests/store_picks.rs`。

use super::lane::TITLE_MAX;
use super::leftovers::one_line;
use super::reopen::{CopyHow, NoCopy, Stop, copy_new, copyable, given_now, kept};
use super::*;
use crate::store::codes;
use crate::store::picks::{Can, Ended, Fixed, GOES_LATER};
use crate::store::{Reopened, Reopening, RepickLaterAct};

pub(in crate::store) fn open_for_pick(
    conn: &mut Connection,
    now: Millis,
    act: &RepickLaterAct,
) -> Result<Reopening, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    match open_in(&tx, now, act) {
        Ok(done) => {
            tx.commit()?;
            Ok(Reopening::Done(done))
        }
        Err(Stop::No(why)) => Ok(Reopening::Refused(why)),
        Err(Stop::Failed(e)) => Err(e),
    }
}

/// 先驗後開：題是這件的、是 AI 先照建議答的、畫面看到的答案跟資料檔一樣、選的在選項裡又不一樣、不帶去向、
/// `where_to` 說要另開（或另開過、選一樣的回那件）；過了才開新那件、記 `RepickedLater`。
fn open_in(tx: &Transaction, now: Millis, act: &RepickLaterAct) -> Result<Reopened, Stop> {
    let not_now = || Stop::Failed(StoreError::Refused(Refusal::NotNow));
    let q = repickable(tx, act.job, act.question)?.ok_or_else(not_now)?;
    let row = load(tx, act.job)?;
    if q.answer != act.now_key {
        return Err(Stop::Failed(StoreError::Stale {
            job: row.id,
            current: row.version,
            seen: row.version,
        }));
    }
    let picked = (q.options.iter())
        .find(|o| o.key == act.key)
        .ok_or_else(not_now)?;
    if act.key == q.answer {
        return Err(not_now());
    }
    if picked.goes.is_some() {
        return Err(Stop::No(GOES_LATER.to_string()));
    }
    let (table, state) = thaw(tx, &row)?;
    let kept = kept(tx, row.id)?;
    let no_copy = copyable(tx, row.id, &kept, &table)?.map(NoCopy::repick_why);
    let fixed = fixed_for(tx, row.id, act.question)?;
    let (can, _) = repick_at(
        tx,
        &row,
        (act.question, q.run),
        (&state, &table),
        fixed.as_ref(),
        no_copy,
    )?;
    let ended = match can {
        Can::Elsewhere(ended) => ended,
        // 連按兩下、另一個分頁按過：回那件，什麼都不寫。
        Can::Fixed(f) if f.now_key == act.key => {
            let version = tx.query_row("SELECT version FROM jobs WHERE id = ?1", [f.job], |r| {
                r.get(0)
            })?;
            return Ok(Reopened {
                job: f.job,
                version,
                wrote: Vec::new(),
            });
        }
        Can::Fixed(f) => {
            return Err(Stop::No(format!(
                "{} 仍在依「{}」修改，請待其完成或放棄後再變更",
                codes::label(f.job, f.code.as_deref()),
                f.now
            )));
        }
        Can::Not(why) => return Err(Stop::No(why.to_string())),
        // 還沒合併：走〔確定改選〕（`apply.rs` 的 `repick`）。
        Can::Redo(_) | Can::Keep(_) => return Err(not_now()),
    };
    if let Some(f) = fixed.filter(|f| f.done && f.now_key == act.key) {
        return Err(Stop::No(format!("已依「{}」完成", f.now)));
    }
    let text_of = |k: &str| {
        (q.options.iter())
            .find(|o| o.key == k)
            .map_or_else(|| k.to_string(), |o| o.text.clone())
    };
    let was = text_of(&q.answer);
    let given = given_now(tx, &table.name, &state)?;
    let code = code_of(tx, row.id)?;
    let how = CopyHow {
        title: title_of(&row.title, &picked.text),
        purpose: Words::new(&format!("把「{}」改成照「{}」", q.text, picked.text)),
        about: Words::new(&about_of(
            (&codes::label(row.id, code.as_deref()), &row.title),
            ended,
            &q.text,
            (&was, &picked.text),
            q.redo.as_deref(),
        )),
        opening: Opening::StartNow,
        came_from: None,
        risk_note: format!("合併後變更選項另建 #{}，風險沿用原工作", row.id),
    };
    let id = copy_new(tx, now, By::Web, &row, given, &kept, how)?;
    let note = Note::RepickedLater {
        from: row.id,
        question: act.question,
        text: q.text.clone(),
        was,
        now: picked.text.clone(),
        now_key: act.key.clone(),
    };
    let trail = Trail {
        notes: &[note],
        effects: &[],
        close: &[],
    };
    record(tx, id, 1, now, By::Web, &trail)?;
    Ok(Reopened {
        job: id,
        version: 1,
        wrote: vec![(id, 1)],
    })
}

/// 標題裡新選項那段最多幾個字：再長就把原標題整段擠掉，看不出是哪件的重做。
const PICK_MAX: usize = TITLE_MAX / 2;

/// 新那件的標題：`原標題｜改成「新選項」`，一行、不超過 `TITLE_MAX` 字。選項的換行、看不見的字與連續空白壓成一個空白，
/// 超過 `PICK_MAX` 字截掉加「…」；還放不下就截原標題那段、加「…」。
fn title_of(title: &str, picked: &str) -> String {
    // 選項是 AI 寫的：看不見的字、方向字元先換成空白，再壓成一行（開工作時的標題不收這些字）。
    let picked = cut(&one_line(&foreman_core::said::plain(picked)), PICK_MAX);
    let tail = format!("｜改成「{picked}」");
    let room = TITLE_MAX.saturating_sub(tail.chars().count());
    format!("{}{tail}", cut(title, room))
}

/// 超過 `max` 字就留前 `max - 1` 字加「…」。
fn cut(text: &str, max: usize) -> String {
    match text.chars().count() <= max {
        true => text.to_string(),
        false => {
            let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
            cut.push('…');
            cut
        }
    }
}

/// 新那件的說明，照固定格式組；`redo` 是 AI 出題時寫的「選另一個要重做哪一段」，沒寫整句省略。
/// 只用標題與題目，不引用原本那件的說明：說明開了之後會被改。
fn about_of(
    (label, title): (&str, &str),
    ended: Ended,
    question: &str,
    (was, now): (&str, &str),
    redo: Option<&str>,
) -> String {
    let (state, when) = match ended {
        Ended::Merged => ("已經合併", "合併後"),
        Ended::Wrapped => ("已經收尾", "之後"),
        Ended::Done => ("已經做完", "之後"),
    };
    let mut about = format!(
        "工作 {label}「{title}」{state}。做到一半 AI 問「{question}」，當時照「{was}」做了；你{when}改成「{now}」。"
    );
    if let Some(redo) = redo.map(str::trim).filter(|r| !r.is_empty()) {
        about.push_str(&format!("要重做：{redo}。"));
    }
    if ended == Ended::Merged {
        about.push_str("原本的改動已經在 main 上，這件在上面改。");
    }
    about
}

/// 工作的編號（C1004 這種）；還沒編到是 `None`。
fn code_of(tx: &Connection, id: JobId) -> Result<Option<String>, StoreError> {
    let sql = "SELECT letter || num FROM job_codes WHERE job_id = ?1";
    Ok(tx.query_row(sql, [id], |r| r.get(0)).optional()?)
}

/// 工作 `job` 的第 `question` 題合併後改選另開的那件：記著 `RepickedLater` 的那幾件，加上它們一路被〔重新開啟〕另開的，
/// 取最新一件沒放棄的；都放棄了（或沒另開過）是 `None`，原本那件又能另開。只讀。
pub(in crate::store) fn fixed_for(
    conn: &Connection,
    job: JobId,
    question: i64,
) -> Result<Option<Fixed>, StoreError> {
    let sql = "WITH RECURSIVE picked(id, now_key, now_text) AS ( \
           SELECT h.job_id, json_extract(h.note, '$.now_key'), json_extract(h.note, '$.now') FROM history h \
            WHERE h.kind = 'repicked_later' AND json_extract(h.note, '$.from') = ?1 \
              AND json_extract(h.note, '$.question') = ?2 \
           UNION SELECT j.id, picked.now_key, picked.now_text FROM jobs j JOIN picked ON j.came_from = picked.id \
            WHERE EXISTS (SELECT 1 FROM history h2 WHERE h2.job_id = j.id AND h2.kind = 'reopened' \
              AND json_extract(h2.note, '$.from') = picked.id)) \
         SELECT j.id, c.letter || c.num, p.now_key, p.now_text, j.status = 'done' FROM picked p JOIN jobs j ON j.id = p.id \
           LEFT JOIN job_codes c ON c.job_id = j.id \
          WHERE j.place <> 'dropped' AND j.status <> 'cancelled' ORDER BY j.id DESC LIMIT 1";
    let found = conn.query_row(sql, params![job, question], |r| {
        Ok(Fixed {
            job: r.get(0)?,
            code: r.get(1)?,
            now_key: r.get(2)?,
            now: r.get(3)?,
            done: r.get(4)?,
        })
    });
    Ok(found.optional()?)
}
