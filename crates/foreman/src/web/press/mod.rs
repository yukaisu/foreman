//! 按鈕送出過了門（主機名、JSON、鑰匙、按鈕開著，在 `web/mod.rs`）之後：
//!
//! ```text
//! 防連按（dedupe.rs）一模一樣的還在做 → 等它；5 秒內成功過 → 回上次的結果
//!   │ 這兩種情況下，同一件別顆也還在做（例：〔復原〕）→ 先等它有結果，再從這裡判斷一次；沒有記錄的不等
//!   ↓ 第一次
//! 讀這一件 → 版本號對不上回畫面過期 → 按鈕處理表那一列判斷（table.rs）→ 交給寫入的執行緒，
//! 版本號與比對值在同一筆交易再比一次 → 回應（reply.rs）：成功回這件的新樣子
//! ```
//!
//! 沒有所屬工作的那幾顆（改版報告、系統通知、劃掉的剩事，送出時 `job` 是 null）在找處理表之前先分出去（`outer.rs`）。
//!
//! 每次送出結束印一行：「網頁：B14 plan_approve 工作 12 第 7 版 → 成功（第 8 版）12ms」；
//! 沒有所屬工作的印「B62 upgrade_apply 改版報告 41 第 7 版」「B27 notice_seen 回報 5」。
//! 刻意不處理：寫入失敗不重送（格式寫「不自動重送」），直接回畫面。

pub mod dedupe;
pub mod held;
pub mod outer;
pub mod reply;
pub mod table;

use super::App;
use crate::cmd_table::say;
use crate::store::read::Reader;
use crate::store::writer::Handle;
use crate::store::{
    Act, Actor, By, Check, Edit, EditAct, GrantAct, Grasp, HeldDone, HeldWrite, JobId, LaneWrap,
    LookAct, MarkAct, Millis, Move, MoveAct, QuestionDone, QuestionWrite, Read, ReopenAct,
    Reopening, SettleAct, SettleHow, StoreError, WaitDone, WaitOn, WaitWrite, Words,
};
use crate::web::data;
use crate::worker::gate::Gate;
use axum::http::StatusCode;
use axum::response::Response;
use dedupe::{Enter, Key};
use foreman_core::decide::Event;
use foreman_core::said::HANDOFF;
use foreman_core::table::{CI_FILES, FactType, Value as Fact};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use table::{CheckOf, Go, Row, Why};

/// 開、關、再開要算三次的：第三次跟第一次一字不差，成功不記進防連按。
const TOGGLES: [&str; 4] = ["B49", "B93", "B94", "B97"];

/// 收一筆送出（已經過了門）。
pub(super) async fn handle(app: &Arc<App>, all: Value) -> Response {
    let started = Instant::now();
    let label = label(&all);
    let (body, again) = loop {
        let now = (app.clock)();
        app.dedupe.sweep(now);
        match app.dedupe.enter(Key::of(&all), now) {
            Enter::Again(reply) => break (reply, true),
            // 等會影響它的那一筆做完，再進一次門；時間重拿，10 秒從真的做的那刻起算。
            Enter::After(rx) => {
                dedupe::wait(rx).await;
            }
            Enter::Wait(rx) => {
                let reply = dedupe::wait(rx).await.unwrap_or_else(|| {
                    reply::server("同一次送出的上一筆做到一半當掉了，重新整理再按")
                });
                break (reply, true);
            }
            Enter::Go(ticket) => {
                let a = Arc::clone(app);
                let sent = all.clone();
                let reply = tokio::task::spawn_blocking(move || {
                    let gate = a.source.gate().unwrap_or_else(|| Gate::new(true));
                    let (reply, ok) = once_gated(&a.db, &a.handle, &gate, &sent, now);
                    // 反應鈕、幾個開關 5 秒內開、關、再開，第三次跟第一次一字不差：成功不記，才會真的做；重送一次結果一樣。
                    let ok = ok.filter(|_| !TOGGLES.iter().any(|b| sent["button"] == *b));
                    count(&a.handle, &sent, &reply, now);
                    // 在這條執行緒裡交結果：瀏覽器中途斷線時外面那層會被丟掉，寫入照樣生效，記錄也要跟著清。
                    a.dedupe.finish(ticket, &reply, ok, (a.clock)());
                    reply
                })
                .await
                .unwrap_or_else(|e| reply::server(format!("做到一半當掉了：{e}")));
                break (reply, false);
            }
        }
    };
    let ms = started.elapsed().as_millis();
    if again {
        say(&format!("網頁：{label} → 同一次，回上次的結果 {ms}ms"));
    } else {
        say(&format!("網頁：{label} → {} {ms}ms", reply::gist(&body)));
    }
    let code = if body["error"] == "server" {
        StatusCode::INTERNAL_SERVER_ERROR
    } else {
        StatusCode::OK
    };
    super::reply(code, body)
}

/// 記一次按鈕次數（畫面過期佔幾成，`web/data` 組整包時算）。防連按接住的不算（沒真的處理）、
/// 打開面板自動送的〔看過這件〕不算（不是人按的，也不比版本號）。寫失敗只印一行，不影響這次送出。
pub fn count(h: &Handle, all: &Value, reply: &Value, now: Millis) {
    if all["button"] == "B78" || all["action"] == "digest_seen" {
        return;
    }
    let act = MarkAct::CountPress {
        day: crate::taipei::date(now),
        stale: reply["error"] == "stale",
    };
    if let Err(e) = h.mark(act) {
        say(&format!("網頁：按鈕次數沒記到：{e}"));
    }
}

/// 摘要行開頭：「B14 plan_approve 工作 12 第 7 版」；改版報告「B62 upgrade_apply 改版報告 41 第 7 版」、
/// 系統通知「B27 notice_seen 回報 5」、拿回剩事「B81 leftover_take_back 剩事 7」、看完結果「B100 result_seen 結果 603」、
/// 新增工作「B92 job_new「標題」」。
fn label(all: &Value) -> String {
    let s = |k: &str| all[k].as_str().unwrap_or("?").to_string();
    let n = |v: &Value| v.as_i64().map_or("?".to_string(), |v| v.to_string());
    let check = &all["check"];
    if let Some(o) = outer::find(&s("button"), &s("action")) {
        return if o.check_fields.contains(&"revision") {
            format!(
                "{} {} 改版報告 {} 第 {} 版",
                o.button,
                o.action,
                n(&check["revision"]),
                n(&check["version"])
            )
        } else if o.check_fields.contains(&"leftover") {
            format!("{} {} 剩事 {}", o.button, o.action, n(&check["leftover"]))
        } else if o.action == "result_seen" {
            format!("{} {} 結果 {}", o.button, o.action, n(&check["job"]))
        } else if o.action.starts_with("digest_") {
            let which = &all["input"];
            let on = which["date"]
                .as_str()
                .map_or(n(&which["item"]), str::to_string);
            format!("{} {} 每日整理 {on}", o.button, o.action)
        } else if o.action.starts_with("note_") {
            let which = &all["input"];
            let on = which["note"]
                .as_i64()
                .map_or_else(|| "一句".to_string(), |n| n.to_string());
            format!("{} {} 記下的事 {on}", o.button, o.action)
        } else if o.action == "job_new" {
            format!(
                "{} {}「{}」",
                o.button,
                o.action,
                all["input"]["title"].as_str().unwrap_or("?")
            )
        } else {
            format!("{} {} 回報 {}", o.button, o.action, n(&check["report"]))
        };
    }
    let n = |k: &str| n(&all[k]);
    format!(
        "{} {} 工作 {} 第 {} 版",
        s("button"),
        s("action"),
        n("job"),
        n("version")
    )
}

/// 做一筆（已經過了門、不經防連按）：回回應，與成功後要記的版本號（成功才有）。
/// 網頁後端與 `tests/web_press_table.rs` 都從這裡進，測試不起 HTTP。
pub fn once(db: &Path, handle: &Handle, all: &Value, now: Millis) -> (Value, Option<Option<i64>>) {
    once_gated(db, handle, &Gate::new(true), all, now)
}

/// `once`，讀回那一件時帶上看工人的那一塊算的起 AI 前那幾關（跟組整包同一份）。
pub fn once_gated(
    db: &Path,
    handle: &Handle,
    gate: &Gate,
    all: &Value,
    now: Millis,
) -> (Value, Option<Option<i64>>) {
    match press(db, handle, gate, all, now) {
        Ok((reply, version)) => (reply, Some(version)),
        Err(reply) => (reply, None),
    }
}

/// 照順序：找那一列 → 讀這一件 → 比版本號 → 判斷 → 比對值 → 寫入 → 讀回這一件。
/// 成功回（回應, 寫完後的版本號；頁面層的與系統通知是 `None`）。
#[expect(
    clippy::too_many_lines,
    reason = "按一顆按鈕的每一道檢查照順序排，順序決定使用者看到哪一種「不能按」"
)]
fn press(
    db: &Path,
    h: &Handle,
    gate: &Gate,
    all: &Value,
    now: Millis,
) -> Result<(Value, Option<i64>), Value> {
    let (button, action) = (
        all["button"].as_str().unwrap_or_default(),
        all["action"].as_str().unwrap_or_default(),
    );
    // 只記帳、不走處理表的兩顆：〔全部看過〕是頁面層（沒有工作）；〔看過這件〕打開面板時自動送，
    // 不比版本號、做完放棄的也記（面板開著時這件換了一版，照樣算看過）。
    match (button, action) {
        ("B08", "seen_all") => {
            h.mark(MarkAct::SeenAll { now })
                .map_err(|e| reply::of_store(&e))?;
            return Ok((reply::ok(Value::Null), None));
        }
        ("B78", "job_seen") => {
            let Some(job) = all["job"].as_i64() else {
                return Err(reply::refused("failed", "送出的內容沒寫是哪件工作"));
            };
            let version = h
                .mark(MarkAct::Seen { job, now })
                .map_err(|e| reply::of_store(&e))?;
            let reader = Reader::open(db).map_err(reply::server)?;
            return back(&reader, job, version.unwrap_or_default(), now, gate);
        }
        ("B08" | "B78", _) => {
            return Err(reply::refused("failed", &format!("{button} 送了 {action}")));
        }
        _ => {}
    }
    // 沒有所屬工作的先分出去，不碰工作那張處理表。
    if let Some(o) = outer::find(button, action) {
        return outer::press(db, h, o, all, now, gate);
    }
    let row = match table::find(button, action) {
        Some(row) => row,
        None if table::ROWS.iter().any(|r| r.button == button) => {
            return Err(reply::refused("failed", &format!("{button} 送了 {action}")));
        }
        None => return Err(reply::refused("failed", "這顆按鈕還沒接上")),
    };
    let Some(job) = all["job"].as_i64() else {
        return Err(reply::refused("failed", "送出的內容沒寫是哪件工作"));
    };
    let Some(version) = all["version"].as_i64() else {
        return Err(reply::refused("failed", "送出的內容沒帶版本號"));
    };
    let reader = Reader::open(db).map_err(reply::server)?;
    let Some((read, side)) = data::for_press(&reader, job, now).map_err(|e| reply::server(&e))?
    else {
        return Err(reply::of_store(&StoreError::NoSuchJob(job)));
    };
    let current = match &read {
        Read::Ok(r) => r.row.version,
        Read::Unreadable(u) => u.version,
    };
    // 舊畫面上的工作已經走到下一步：回畫面過期，不是「現在不能按」。
    if version != current {
        return Err(reply::stale(Some(current)));
    }
    let seen = data::seen(&read, &side, now);
    let go = match row.judge(&seen) {
        Ok(go) => go,
        // 〔選項〕〔再討論〕：題目全在等 10 秒時沒有能選的題，送來的是沒重新整理的舊畫面指到在等的那題：
        // 回畫面過期、不動在等的那筆（格式說明「`held`」那節）。
        Err(Why::NotNow) if matches!(row.check, CheckOf::Question { .. }) && seen.choosing() => {
            return Err(reply::stale(Some(current)));
        }
        Err(why) => return Err(refuse(why)),
    };
    let check = checked(row, &seen, &all["check"]).ok_or_else(|| reply::stale(Some(current)))?;
    let actor = h.actor(version);
    let input = &all["input"];
    // 卡上列的最後一句是哪一句。沒帶、不是整數就當沒帶：會合進去的那一下由寫入那筆擋（`store/apply.rs` 的 `words_left`）。
    let words_seen = all["check"]["said"].as_i64();
    let ver = |a: crate::store::Applied| a.version;
    let kept = |d: HeldDone| match d {
        HeldDone::Kept { version } => version,
        // 按下、復原只回 Kept；其他種類到不了這裡，照現在的版本號回。
        _ => current,
    };
    let waited = |d: WaitDone| match d {
        WaitDone::Applied(a) => a.version,
        // 按鈕送的只回 Applied；照現在的版本號回。
        WaitDone::Held { .. } => current,
    };
    let written: Result<i64, StoreError> = match go {
        Go::Approve { run } => h
            .apply(Act {
                words_seen,
                plan_pass: input["plan_pass"] == true, // 不是 true 當沒帶（`Act::plan_pass`）
                ..act(job, Event::Approve { run }, actor, check)
            })
            .map(ver),
        Go::Reject { run, field } => {
            let note = words(input, field, "先寫一句再送")?;
            let event = Event::Reject {
                run,
                note: note.as_str().to_string(),
            };
            h.apply(act(job, event, actor, check)).map(ver)
        }
        Go::Retry { run } => h
            .apply(Act {
                words_seen,
                ..act(job, Event::Retry { run }, actor, check)
            })
            .map(ver),
        Go::Skip { run } => h
            .apply(act(job, Event::SkipAfterMerge { run }, actor, check))
            .map(ver),
        Go::SendBack { run } => {
            let note = words(input, "text", "先寫一句要 AI 修什麼再送")?;
            let event = Event::SendBack {
                run,
                note: note.as_str().to_string(),
            };
            h.apply(act(job, event, actor, check)).map(ver)
        }
        Go::GiveFact { run, fact, ty } => {
            let value = fact_value(&input["value"], ty)?;
            h.apply(act(job, Event::GiveFact { run, fact, value }, actor, check))
                .map(ver)
        }
        Go::To(shelf) => h
            .move_job(moved(job, Move::To(shelf), actor, None))
            .map(ver),
        Go::Start => h.move_job(moved(job, Move::Start, actor, None)).map(ver),
        Go::ToGrasp(shelf) => {
            let grasp = grasp(input)?;
            h.move_job(moved(job, Move::To(shelf), actor, Some(grasp)))
                .map(ver)
        }
        Go::Drop {
            grasp: with,
            settle,
        } => {
            let reason = words(input, "reason", "先寫一句原因再送")?;
            let grasp = if with { Some(grasp(input)?) } else { None };
            let mv = Move::Drop {
                reason: reason.clone(),
            };
            let done = h.move_job(moved(job, mv, actor, grasp)).map(ver);
            if settle && done.is_ok() {
                settle_dropped(&reader, h, job, &reason);
            }
            done
        }
        Go::Hold => {
            let Some(into) = input["into"].as_i64() else {
                return Err(reply::refused("failed", "沒選要併進哪一件"));
            };
            grasp(input)?;
            h.held(HeldWrite::Hold {
                job,
                seen: version,
                slot: held::merge_slot(job),
                press: all.to_string(),
                now,
                due_at: now + held::WAIT_MS,
                into: Some(into),
            })
            .map(kept)
        }
        Go::Choose { question } => {
            let Some(key) = input["key"].as_str() else {
                return Err(reply::refused("failed", "送出的內容沒寫選哪一個"));
            };
            if !option_keys(&seen, question).iter().any(|k| k == key) {
                return Err(reply::refused("failed", "選的不在這題的選項裡"));
            }
            h.held(HeldWrite::Hold {
                job,
                seen: version,
                slot: held::question_slot(question),
                press: all.to_string(),
                now,
                due_at: now + held::WAIT_MS,
                into: None,
            })
            .map(kept)
        }
        Go::Rediscuss { question } => {
            let Some(on) = input["on"].as_bool() else {
                return Err(reply::refused("failed", "送出的內容沒寫要開還是關"));
            };
            h.question(QuestionWrite::Rediscuss { job, question, on })
                .map(|d| match d {
                    QuestionDone::Kept { version } => version,
                    // 再討論只回 Kept；其他種類到不了這裡，照現在的版本號回。
                    _ => current,
                })
        }
        Go::UndoHeld => {
            let Some(id) = input["held"].as_i64() else {
                return Err(reply::refused("failed", "送出的內容沒寫要復原哪一筆"));
            };
            // 要是這件、〔選項〕那種、還沒到時的那筆；別件的、〔併進〕的（B66 管）、已經送出的都不收。
            let Some(row) = seen.question_held().find(|r| r.id == id && r.due_at > now) else {
                return Err(reply::refused("not_now", "這個選擇已經送出或收回了"));
            };
            h.held(HeldWrite::Undo {
                job,
                slot: row.slot.clone(),
                now,
                held: Some(id),
            })
            .map(kept)
        }
        Go::Unhold => h
            .held(HeldWrite::Undo {
                job,
                slot: held::merge_slot(job),
                now,
                held: None,
            })
            .map(kept),
        Go::Look => {
            let Some(on) = input["on"].as_bool() else {
                return Err(reply::refused("failed", "送出的內容沒寫要勾還是取消勾"));
            };
            let (why, editor) = (None, false);
            h.look(LookAct {
                job,
                on,
                why,
                actor,
                editor,
            })
            .map(ver)
        }
        Go::Grant(what) => {
            let Some(on) = input["on"].as_bool() else {
                return Err(reply::refused("failed", "送出的內容沒寫要勾還是取消勾"));
            };
            // merge 那格勾的就是畫面上看到的那一版（比對值裡的 `head`，寫入那筆再比一次是不是 PR 現在那一版）。
            let head = match (&check, on) {
                (Some(Check::Pr { head, .. }), true) => head.clone(),
                _ => None,
            };
            h.grant(GrantAct {
                job,
                what,
                on,
                head,
                actor,
                check,
            })
            .map(ver)
        }
        Go::EditCriteria => {
            let why = words(input, "reason", "先寫一句為什麼要改再送")?;
            let Some(items) = input["items"].as_array() else {
                return Err(reply::refused("failed", "送出的內容沒有新的完成條件"));
            };
            let items: Option<Vec<String>> = items
                .iter()
                .map(|v| v.as_str().map(str::to_string))
                .collect();
            let Some(items) = items else {
                return Err(reply::refused("failed", "完成條件每一條要是一段字"));
            };
            let event = Event::SetCriteria {
                items,
                why: why.as_str().to_string(),
            };
            h.apply(act(job, event, actor, check)).map(ver)
        }
        // 畫面會出現它，表示控制程式那一刻已經在請 AI 收、收掉自動重派；按了只回現在的樣子。
        Go::Snooze => {
            let until = snooze_until(input, &seen, now)?;
            h.mark(MarkAct::Snooze { job, until, now })
                .map(|v| v.unwrap_or(current))
        }
        Go::Unsnooze => h
            .mark(MarkAct::Unsnooze { job })
            .map(|v| v.unwrap_or(current)),
        Go::Priority => {
            let Some(on) = input["on"].as_bool() else {
                return Err(reply::refused("failed", "送出的內容沒寫要標還是取消"));
            };
            h.mark(MarkAct::Priority { job, on, now })
                .map(|v| v.unwrap_or(current))
        }
        Go::Chat { retry } => {
            let text = words(input, "text", "先打一句再送")?;
            let text = text.as_str().to_string();
            match retry {
                // AI 格子失敗停下：存那句與重試同一筆交易，重做那一格的題目就帶著它。
                Some(run) => h
                    .apply(Act {
                        you_said: Some(text),
                        ..act(job, Event::Retry { run }, actor, check)
                    })
                    .map(ver),
                None => h
                    .mark(MarkAct::Say { job, text, now })
                    .map(|v| v.unwrap_or(current)),
            }
        }
        Go::Reply { run } => {
            let text = words(input, "text", "先打一句再送")?;
            // AI 該去哪裡讀他說的，寫在兩份提示詞裡。
            let event = Event::Reject {
                run,
                note: crate::store::said::REPLIED.to_string(),
            };
            h.apply(Act {
                you_said: Some(text.as_str().to_string()),
                ..act(job, event, actor, check)
            })
            .map(ver)
        }
        Go::Type => {
            let edit = Edit::Type(input["type"].as_str().unwrap_or_default().to_string());
            h.edit_job(EditAct::new(job, edit, actor)).map(ver)
        }
        // 沒帶 `sub` 這一欄不當成改回照標題算：舊畫面、打錯的請求不會默默清掉挑過的。
        Go::Sub => {
            let to = match input.get("sub") {
                Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.clone()),
                _ => return Err(reply::refused("failed", "送出的內容沒寫要改成哪個子專案")),
            };
            h.edit_job(EditAct::new(job, Edit::Sub(to), actor)).map(ver)
        }
        Go::Wrap => {
            let title = input["title"].as_str().unwrap_or_default().to_string();
            let seen = version;
            h.wrap_lane(LaneWrap { job, title, seen })
                .map(|l| l.version)
        }
        Go::Wait => {
            let (on, seen) = (wait_on(input)?, version);
            h.wait(WaitWrite::Set { job, seen, on }).map(waited)
        }
        Go::Unwait => h.wait(WaitWrite::Clear { job, seen: version }).map(waited),
        // 回接下來要顯示的那件；另開時原本那件沒動，防連按記的是它現在的版本號。
        Go::Reopen => {
            let done = h.reopen(ReopenAct { job, actor });
            let to = match done.map_err(|e| reply::of_store(&e))? {
                Reopening::Done(to) => to,
                Reopening::Refused(why) => return Err(reply::refused("told", &why)),
            };
            let (reply, _) = back(&reader, to.job, to.version, now, gate)?;
            let own = if to.job == job { to.version } else { current };
            return Ok((reply, Some(own)));
        }
        Go::Restart => return back(&reader, job, current, now, gate),
        Go::NotWired(raw) => return Err(reply::refused("failed", raw)),
    };
    let version = written.map_err(|e| reply::of_store(&e))?;
    back(&reader, job, version, now, gate)
}

/// 工作 `job` 剛被放棄、意思是「這件事不做了」：變成它的剩事都記成不用做，原因同一句。
/// 刻意跟放棄分兩筆寫：這裡沒成功時工作已經放棄，那件剩事照現有規則回到「收尾」等人，不會不見，所以只印一行、不重試。
fn settle_dropped(reader: &Reader, h: &Handle, job: JobId, why: &Words) {
    let missed = |what: String, e: StoreError| {
        say(&format!(
            "網頁：工作 {job} 放棄了，{what}沒登記成不用做：{e}"
        ));
    };
    let items = match reader.became_from(job) {
        Ok(items) => items,
        Err(e) => return missed("它的剩事".to_string(), e),
    };
    for item in items {
        let act = SettleAct {
            item,
            how: SettleHow::Dropped { why: why.clone() },
            said: None,
            by: By::Web,
        };
        if let Err(e) = h.settle(act) {
            missed(format!("剩事 {item} "), e);
        }
    }
}

/// 成功：讀回這件現在的樣子。寫成功了、讀回失敗時照樣算成功（`job` 是 null，畫面重抓整包）。
fn back(
    reader: &Reader,
    job: JobId,
    version: i64,
    now: Millis,
    gate: &Gate,
) -> Result<(Value, Option<i64>), Value> {
    let one = data::one_job(reader, job, now, gate).unwrap_or_else(|e| {
        say(&format!("網頁：工作 {job} 寫成功了，讀回來時出錯：{e}"));
        None
    });
    Ok((reply::ok(one.unwrap_or(Value::Null)), Some(version)))
}

/// 〔晚點提醒〕送來的 `{until, on_news}`：選時間的回 `Some(到幾點)`，「有新動靜再說」回 `None`。
/// 兩個都給、都沒給、時間不晚於現在，回做不了；AI 停著等你的不收「有新動靜再說」（它不會自己有動靜，
/// 選了就永遠不回來），寫入那筆再驗一次（`store/apply.rs` 的 `may_snooze`）。
fn snooze_until(input: &Value, seen: &table::Seen, now: Millis) -> Result<Option<Millis>, Value> {
    match (input["until"].as_i64(), input["on_news"].as_bool()) {
        (Some(until), Some(false) | None) if until > now => Ok(Some(until)),
        (Some(_), Some(false) | None) => Err(reply::refused("failed", "提醒的時間要晚於現在")),
        (None, Some(true)) if seen.you.is_some_and(|y| y.need.blocks_ai()) => Err(reply::refused(
            "not_now",
            "AI 停著等你，不會自己有動靜：選一個時間",
        )),
        (None, Some(true)) => Ok(None),
        _ => Err(reply::refused("failed", "選一個時間，或選「有新動靜再說」")),
    }
}

fn refuse(why: Why) -> Value {
    match why {
        Why::NotWired => reply::refused("failed", "這顆按鈕還沒接上"),
        Why::NotNow => reply::refused("not_now", "這件現在的狀態不收這個動作"),
        Why::Finished => reply::refused("finished", "這件已經做完或放棄"),
        Why::ChecksRunning => reply::refused("checks_running", "檢查還沒跑完"),
    }
}

fn act(job: JobId, event: Event, actor: Actor, check: Option<Check>) -> Act {
    Act {
        check,
        ..Act::new(job, event, actor)
    }
}

fn moved(job: JobId, mv: Move, actor: Actor, grasp: Option<Grasp>) -> MoveAct {
    MoveAct {
        job,
        mv,
        actor,
        grasp,
    }
}

/// 送來的 `check` 讀成交給寫入那一筆比的比對值。`Some(None)` 是這顆不用比；
/// 讀不懂（少欄、型別不對）或當場就對不上（風險、缺的那項資料）回 `None`，照畫面過期回。
fn checked(row: &Row, seen: &table::Seen, sent: &Value) -> Option<Option<Check>> {
    let text = |k: &str| -> Option<(String, Option<String>)> {
        match sent.get(k)? {
            Value::Null => Some((k.to_string(), None)),
            Value::String(s) => Some((k.to_string(), Some(s.clone()))),
            _ => None,
        }
    };
    Some(match row.check {
        // `said` 不在這裡比：帶進 `Act.words_seen`，由寫入那筆收掉那幾句、再查還有沒有剩。
        CheckOf::None | CheckOf::Words => None,
        CheckOf::Direction => Some(Check::Texts(vec![text("direction")?])),
        CheckOf::Take => Some(Check::Texts(vec![text("take")?])),
        CheckOf::Conclusion => {
            let (_, sha) = text("conclusion")?;
            Some(Check::Texts(vec![(HANDOFF.to_string(), sha)]))
        }
        CheckOf::Plan => Some(Check::Texts(vec![text("plan")?, text("review")?])),
        CheckOf::CiFiles => Some(Check::Texts(vec![text(CI_FILES)?])),
        CheckOf::Mockup => match sent.get("mockup")? {
            // 畫面那時沒有示意圖：現在也要沒有（有了就是 AI 剛交，他沒看過）。
            Value::Null => return seen.side.mockup.is_none().then_some(None),
            Value::String(s) => {
                let (n, sha) = s.split_once(':')?;
                Some(Check::Mockup {
                    n: n.parse().ok()?,
                    sha: sha.to_string(),
                })
            }
            _ => return None,
        },
        CheckOf::Pr { head } => Some(Check::Pr {
            number: sent.get("pr")?.as_i64()?,
            head: if head {
                Some(sent.get("head")?.as_str()?.to_string())
            } else {
                None
            },
            approve: head,
        }),
        // 〔檢查過了就自己合〕：比同兩欄，但不記成按了合併。
        CheckOf::PrAgree => Some(Check::Pr {
            number: sent.get("pr")?.as_i64()?,
            head: Some(sent.get("head")?.as_str()?.to_string()),
            approve: false,
        }),
        // 風險、缺哪一項、完成條件第幾版一變版本號就加一，送出前比過版本號；這裡再比一次只為了讀得懂。
        // 現在能選的那題：題號（與原文）要對得上；指到別題（舊分頁、剛換題）回畫面過期。
        CheckOf::Risk | CheckOf::Fact | CheckOf::Criteria | CheckOf::Question { .. } => {
            return (row.check_now(seen).as_ref() == Some(sent)).then_some(None);
        }
    })
}

/// 這題每個選項的 `key`（選項是資料檔存的 JSON 原文，讀不懂當沒有選項）。
fn option_keys(seen: &table::Seen, question: i64) -> Vec<String> {
    let Some(q) = seen.side.questions.iter().find(|q| q.id == question) else {
        return Vec::new();
    };
    let options: Value = q
        .options
        .as_deref()
        .and_then(|o| serde_json::from_str(o).ok())
        .unwrap_or(Value::Null);
    options
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| o["key"].as_str().map(str::to_string))
        .collect()
}

/// `input` 裡打的那一句；空白回做不了。
fn words(input: &Value, field: &str, empty: &str) -> Result<Words, Value> {
    input[field]
        .as_str()
        .and_then(Words::new)
        .ok_or_else(|| reply::refused("failed", empty))
}

fn grasp(input: &Value) -> Result<Grasp, Value> {
    let (know, depth) = (input["know"].as_str(), input["depth"].as_str());
    know.zip(depth)
        .and_then(|(k, d)| Grasp::new(k, d))
        .ok_or_else(|| reply::refused("failed", "懂多少、要懂到多深沒選，或不是清單裡的字"))
}

/// 補的資料照表宣告的型別轉；轉不了回做不了（數字格只收整數）。
fn fact_value(v: &Value, ty: FactType) -> Result<Fact, Value> {
    let got = match ty {
        FactType::Bool => v.as_bool().map(Fact::Bool),
        FactType::Int => v.as_i64().map(Fact::Int),
        FactType::String => v
            .as_str()
            .and_then(Words::new)
            .map(|w| Fact::Str(w.as_str().to_string())),
    };
    got.ok_or_else(|| {
        let want = match ty {
            FactType::Bool => "是或否",
            FactType::Int => "整數",
            FactType::String => "一個字或一句",
        };
        reply::refused("failed", &format!("補的資料不對：這一項只收{want}"))
    })
}

/// 〔暫不處理〕選的等什麼；字的長短、日期過了沒、那件能不能等由寫入那筆判（`store/waits.rs`）。
fn wait_on(input: &Value) -> Result<WaitOn, Value> {
    let what = || input["what"].as_str().unwrap_or_default().to_string();
    let missing = |what: &str| reply::refused("told", what);
    match input["kind"].as_str() {
        Some("outside") => Ok(WaitOn::Outside(what())),
        Some("notice") => Ok(WaitOn::Notice(what())),
        Some("date") => {
            (input["until"].as_i64().map(WaitOn::Date)).ok_or_else(|| missing("沒選要等到哪天"))
        }
        Some("job") => {
            (input["job"].as_i64().map(WaitOn::Job)).ok_or_else(|| missing("沒選要等哪一件"))
        }
        _ => Err(missing("送出的內容沒寫是哪一種等待")),
    }
}
