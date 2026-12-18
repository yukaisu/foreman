//! 按了先等 10 秒、這 10 秒內還能復原的選擇（格式說明「`held`」那節）：共用的一塊。
//!
//! ```text
//! 按下 → `held` 一筆（版本號不動、到時時間＝現在＋10 秒）→ 畫面倒數，〔復原〕把那筆標 undone
//!                                         ↓ 沒復原
//!                      巡查每輪結尾 `fire_due`：到時的逐筆「照存的動作寫＋標 sent」同一筆交易
//! ```
//!
//! 刻意這樣，改之前先讀：
//! - 計時在控制程式，不在網頁：關掉網頁、控制程式重開都照樣到時送出，剛好一次（`store/apply.rs` 的 `held`
//!   先看那筆還沒結束才寫，寫與標 sent 同一筆；`tests/engine_crash.rs` 的 `held_crash` 守）。
//! - 一個 `slot` 是一件在等的事：〔併進〕是 `merge:<工作>`（一件最多一筆，B66 復原），答題的〔選項〕是
//!   `question:<題號>`（一題最多一筆，B74 帶那筆的編號復原：兩題同時在等時，一顆按鈕的比對值放不下兩筆）。
//!   同一個 `slot` 10 秒內再按，舊的收成 replaced、重算 10 秒。
//! - 到時怎麼送照 `slot` 種類分：〔併進〕比版本號（送出時帶按下時看到的版本號）——10 秒內本來不該有別的改動，
//!   有就代表別的分頁或 AI 動過，不照舊的意思做，標 refused、頁頂提醒，使用者看到再自己按。
//!   〔選項〕照格式不比版本號（連答兩題時第一題送出就會讓版本號加一），只比「還沒答、題目原文沒變」
//!   （`store/apply.rs` 的 `answer`，跟巡查到期照預設答同一支）。
//! - 送不出去不重試：重送一樣會被拒。資料庫出錯那筆還開著，下一輪再送。
//! - 時間一律由叫的一方傳（網頁後端的時鐘、巡查的 `now`），測試用假時鐘、不真的等 10 秒。

use crate::engine::{Report, Store};
use crate::store::read::Reader;
use crate::store::snap::HeldRow;
use crate::store::{
    Actor, Answer, AnswerHow, By, FireAct, Grasp, HELD_ALERT_KEEP, HeldDone, HeldWrite, JobId,
    Millis, Move, MoveAct, StoreError,
};
use serde_json::{Value, json};

/// 按下到真的送出等多久。使用者定的（格式說明「`held`」那節有為什麼）。
pub const WAIT_MS: Millis = 10_000;

/// 〔併進〕在等的那件事：一件工作最多一筆。
pub fn merge_slot(job: JobId) -> String {
    format!("merge:{job}")
}

/// 〔選項〕在等的那件事：一題最多一筆。
pub fn question_slot(question: i64) -> String {
    format!("question:{question}")
}

/// 整包一件工作的 `held`：`[{id, button, action, question, input, until}]`，照編號排。
/// 送來的內容讀不懂（只有手改資料檔才會）的那筆照樣列，按鈕與動作給 null：畫面照樣畫得出「在等」。
pub fn listed(rows: &[HeldRow]) -> Value {
    let list: Vec<Value> = rows
        .iter()
        .map(|h| {
            let press: Value = serde_json::from_str(&h.press).unwrap_or(Value::Null);
            let question = h
                .slot
                .strip_prefix("question:")
                .and_then(|q| q.parse::<i64>().ok());
            json!({
                "id": h.id,
                "button": press.get("button"),
                "action": press.get("action"),
                "question": question,
                "input": press.get("input"),
                "until": h.due_at,
            })
        })
        .collect();
    Value::Array(list)
}

/// 到時要送的動作與摘要那句開頭（「〔併進〕」）；讀不懂、不認得的 `slot` 回 `None`。
fn fire_act(row: &HeldRow) -> Option<(FireAct, &'static str)> {
    let press: Value = serde_json::from_str(&row.press).ok()?;
    let job = row.job?;
    if let Some(q) = row.slot.strip_prefix("question:") {
        // 〔選項〕：不比版本號，寫入那邊只比「還沒答、原文沒變」。
        return answer_act(job, q.parse().ok()?, &press);
    }
    if row.slot != merge_slot(job) {
        return None;
    }
    let input = &press["input"];
    let grasp = Grasp::new(input["know"].as_str()?, input["depth"].as_str()?)?;
    let act = MoveAct {
        job,
        mv: Move::MergeInto {
            into: input["into"].as_i64()?,
        },
        actor: Actor::Web {
            seen: press["version"].as_i64()?,
        },
        grasp: Some(grasp),
    };
    Some((FireAct::Move(act), "〔併進〕"))
}

/// 〔選項〕按下時存的：`input.key` 選哪個、`check.text` 按的時候看到的題目原文。
fn answer_act(job: JobId, question: i64, press: &Value) -> Option<(FireAct, &'static str)> {
    let act = Answer {
        job,
        question,
        key: press["input"]["key"].as_str()?.to_string(),
        how: AnswerHow::Chosen(By::Web),
        text: Some(press["check"]["text"].as_str()?.to_string()),
    };
    Some((FireAct::Answer(act), "〔選項〕"))
}

/// 巡查每輪結尾叫：到時的每一筆送出，再收掉開太久的送不出去提醒。只有寫入那支停了（`Closed`）回 `Err`，
/// 其他錯一筆一句記進報告，下一輪再來。
pub fn fire_due<S: Store>(
    reader: &Reader,
    store: &S,
    now: Millis,
    report: &mut Report,
) -> Result<(), StoreError> {
    let due = match reader.held_due(now) {
        Ok(rows) => rows,
        Err(e) => {
            report.errors.push(format!("列不出到時的選擇：{e}"));
            Vec::new()
        }
    };
    for row in due {
        let Some((act, say)) = fire_act(&row) else {
            report.errors.push(format!(
                "等 10 秒的第 {} 筆（{}）讀不懂，不送",
                row.id, row.slot
            ));
            continue;
        };
        let job = act.job();
        let w = HeldWrite::Fire {
            held: row.id,
            act,
            say: say.to_string(),
        };
        let line = |how: &str| format!("網頁：{say}到時送出 工作 {job} → {how}");
        match store.held(w) {
            Ok(HeldDone::Sent(a)) => report
                .fired
                .push(line(&format!("成功（第 {} 版）", a.version))),
            Ok(HeldDone::Refused { why, .. }) => report.fired.push(line(&format!("沒送出：{why}"))),
            Ok(_) => {}
            Err(StoreError::Closed) => return Err(StoreError::Closed),
            Err(e) => report.errors.push(format!(
                "等 10 秒的第 {} 筆送不出去，下一輪再試：{e}",
                row.id
            )),
        }
    }
    let before = now.saturating_sub(HELD_ALERT_KEEP);
    match reader.old_held_alerts(before) {
        Ok(0) => {}
        Ok(_) => match store.held(HeldWrite::Sweep { before }) {
            Ok(_) => {}
            Err(StoreError::Closed) => return Err(StoreError::Closed),
            Err(e) => report.errors.push(format!("收不掉舊的送不出去提醒：{e}")),
        },
        Err(e) => report.errors.push(format!("讀不到送不出去的提醒：{e}")),
    }
    Ok(())
}
