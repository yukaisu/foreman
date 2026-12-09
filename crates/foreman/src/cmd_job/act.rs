//! `foreman job start／approve／reject <編號> --seen <版本號>`：叫一件工作開始走、在關卡上核准或退回。
//! `foreman job drop <編號> --seen <版本號> --reason <原因>`：放棄一件工作。
//!
//! 刻意這樣，改之前先讀：
//! - 人下的指令一定帶他看到的版本號（`--seen`，`job show` 印的「第幾版」）。送出用的版本號只來自
//!   「讀出來給人看的那一列」或「這個指令上一筆自己寫完的結果」，`send`、`send_event` 裡不重讀——送出前再讀一次
//!   永遠對得上，等於沒比。真正擋寫入的是 `store/apply.rs` 裡 UPDATE 的條件；這裡先比一次只是省得為
//!   一個註定被擋的寫入搶鎖。
//! - 工作不在本週時先替它移到本週再開始：兩筆寫入用同一個寫入的那一支，鎖一直拿著，別人插不進來；
//!   第二筆失敗（讀不回表、資料檔出錯）時已經移到本週、還沒開始，照實印出來，不自動補做。
//! - 什麼狀態收核准、退回只由照表算下一步的那段（`foreman_core::decide`）判斷，這裡不另寫一份；
//!   被拒時印讀出來那一列的狀態（拒的時候什麼都沒寫，那就是現在的狀態）。
//! - `drop` 不照 `start` 先擋讀不出來的工作：放棄要讓步驟表存壞的工作也清得掉（資料檔那層不讀表）。
//!   存的狀態讀不回來的由資料檔那層回 `BadState`。

use super::text::{self, Steps};
use super::{Ctx, no_db, open_reader, report, show};
use crate::cmd_table::say;
use crate::store::writer::{Handle, Writer};
use crate::store::{
    Act, Actor, Applied, JobId, Move, MoveAct, Read, Readable, Shelf, StoreError, Words,
};
use foreman_core::decide::{Event, Refusal, Status};
use foreman_core::place::Place;
use foreman_core::start::Waited;
use foreman_core::table::Body;

/// 用指令送一次移動或開始。`seen` 由呼叫的一方給：讀給人看的那一列，或這個指令上一筆自己寫完的結果。
pub fn send(handle: &Handle, job: JobId, seen: i64, mv: Move) -> Result<Applied, StoreError> {
    handle.move_job(MoveAct {
        job,
        mv,
        actor: Actor::Cli { seen },
    })
}

/// 用指令送一件事（核准、退回）。`seen` 的規矩跟 `send` 一樣。
pub fn send_event(
    handle: &Handle,
    job: JobId,
    seen: i64,
    event: Event,
) -> Result<Applied, StoreError> {
    handle.apply(Act {
        job,
        event,
        actor: Actor::Cli { seen },
    })
}

/// 讀出給人看的那一列；讀不出來、不存在、資料檔出錯時已經印好話，回結束碼。
fn read_row(ctx: &Ctx, job: JobId) -> Result<Readable, u8> {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => return Err(no_db(job)),
        Err(e) => return Err(report(ctx, &e)),
    };
    match reader.job(job) {
        Ok(Some(Read::Ok(read))) => Ok(*read),
        // 讀不出來的工作送什麼都會被拒絕，先照實說原因，不搶鎖。
        Ok(Some(Read::Unreadable(u))) => Err(report(ctx, &u.error)),
        Ok(None) => Err(report(ctx, &StoreError::NoSuchJob(job))),
        Err(e) => Err(report(ctx, &e)),
    }
}

pub fn start(ctx: &Ctx, job: JobId, seen: i64) -> u8 {
    let read = match read_row(ctx, job) {
        Ok(read) => read,
        Err(code) => return code,
    };
    let row = read.row;
    let steps = Steps::new(read.table.as_ref());
    // 先看是不是已經結束，再看是不是已經開始：做完的工作去處還是本週、按過開始。
    let over = match row.job.status {
        Status::Done => Some("已經走完了"),
        Status::Cancelled => Some("已經取消了"),
        _ => None,
    };
    let started = row.place == Place::ThisWeek && row.started;
    let pressed = if row.job.status == Status::Pending {
        "已經按過開始，在等要等的"
    } else {
        "已經開始了"
    };
    if let Some(over) = over.or(started.then_some(pressed)) {
        say(&format!(
            "沒有照做：工作 {job} {over}（第 {} 版）",
            row.version
        ));
        return 1;
    }
    if seen != row.version {
        let current = row.version;
        return report(ctx, &StoreError::Stale { job, current, seen });
    }
    let writer = match Writer::open(&ctx.db, super::clock()) {
        Ok(w) => w,
        Err(e) => return report(ctx, &e),
    };
    let handle = writer.handle();
    let mut seen = seen;
    let moved = row.place != Place::ThisWeek;
    if moved {
        match send(&handle, job, seen, Move::To(Shelf::ThisWeek)) {
            Ok(applied) => seen = applied.version,
            Err(e) => return report(ctx, &e),
        }
    }
    match send(&handle, job, seen, Move::Start) {
        // 還要等：只記了按過開始，巡查等到了再開始（要等的有被取消的，下一輪停下等你）。
        Ok(applied) if applied.job.status == Status::Pending => {
            let how = if moved { "移到本週，" } else { "" };
            let waits = match open_reader(&ctx.db).and_then(|r| match r {
                Some(r) => show::wait_states(&r, &row.waits),
                None => Ok(Vec::new()),
            }) {
                Ok(w) => w,
                Err(e) => return report(ctx, &e),
            };
            let cancelled = waits
                .iter()
                .filter(|(_, w)| *w == Waited::Cancelled)
                .count();
            let what = if cancelled > 0 {
                format!("要等的工作有 {cancelled} 件被取消，下一輪會停下等你")
            } else {
                "要等的還沒好，好了會自己開始".to_string()
            };
            say(&format!(
                "按過開始了：工作 {job} {how}{what}（第 {} 版）",
                applied.version
            ));
            0
        }
        Ok(applied) => {
            let how = if moved { "移到本週，" } else { "" };
            say(&format!(
                "開始了：工作 {job} {how}現在{}（第 {} 版）",
                text::status(&applied.job.status, &steps),
                applied.version
            ));
            0
        }
        Err(e) => {
            if moved {
                say(&format!(
                    "工作 {job} 移到本週了（第 {seen} 版），但開始沒成功："
                ));
            }
            report(ctx, &e)
        }
    }
}

/// 在關卡上核准。
pub fn approve(ctx: &Ctx, job: JobId, seen: i64) -> u8 {
    gate(ctx, job, seen, None)
}

/// 在關卡上退回，`note` 是原因。
pub fn reject(ctx: &Ctx, job: JobId, seen: i64, note: &Words) -> u8 {
    gate(ctx, job, seen, Some(note))
}

/// 核准（`note` 是 `None`）或退回共用的一段：讀出那一列 → 比版本號 → 送 → 照結果印。
fn gate(ctx: &Ctx, job: JobId, seen: i64, note: Option<&Words>) -> u8 {
    let read = match read_row(ctx, job) {
        Ok(read) => read,
        Err(code) => return code,
    };
    let row = &read.row;
    let steps = Steps::new(read.table.as_ref());
    if seen != row.version {
        let current = row.version;
        return report(ctx, &StoreError::Stale { job, current, seen });
    }
    // 狀態沒有執行編號時帶上一次的，照樣送：收不收只由照表算下一步的那段判斷。
    let run = row.job.status.run().unwrap_or(row.job.last_run);
    let (what, event) = match note {
        None => ("核准", Event::Approve { run }),
        Some(n) => (
            "退回",
            Event::Reject {
                run,
                note: n.as_str().to_string(),
            },
        ),
    };
    let writer = match Writer::open(&ctx.db, super::clock()) {
        Ok(w) => w,
        Err(e) => return report(ctx, &e),
    };
    let applied = match send_event(&writer.handle(), job, seen, event) {
        Ok(applied) => applied,
        Err(StoreError::Refused(
            Refusal::Finished | Refusal::NotNow | Refusal::StaleRun { .. },
        )) => {
            say(&format!(
                "沒有照做：工作 {job} 現在{}，不收{what}（第 {} 版）",
                text::status(&row.job.status, &steps),
                row.version
            ));
            return 1;
        }
        Err(e) => return report(ctx, &e),
    };
    let version = applied.version;
    let now = text::status(&applied.job.status, &steps);
    let line = match note {
        None if applied.job.status == Status::Done => {
            format!("核准了：工作 {job} 走完了（第 {version} 版）")
        }
        None => format!("核准了：工作 {job} 現在{now}（第 {version} 版）"),
        // 退回只有停在關卡上才收，退到哪從那格關卡在表裡寫的找。
        Some(_) => {
            let at = match row.job.status {
                Status::WaitingYou { step, .. } => Some(step),
                _ => None,
            };
            match (at, at.and_then(|s| back_to(&read, s))) {
                (Some(at), _) if applied.job.status == Status::Cancelled => format!(
                    "退回了：{} 沒寫退到哪，工作 {job} 已取消（第 {version} 版）",
                    steps.name(at)
                ),
                (_, Some(to)) => format!(
                    "退回了：工作 {job} 退回到{}，現在{now}（第 {version} 版）",
                    steps.name(to)
                ),
                _ => format!("退回了：工作 {job} 現在{now}（第 {version} 版）"),
            }
        }
    };
    say(&line);
    0
}

/// 停的那格關卡寫的「退回到哪一格」（從 0 算）；沒寫、不是關卡、表讀不回來是 `None`。
fn back_to(read: &Readable, step: usize) -> Option<usize> {
    let table = read.table.as_ref()?;
    let Body::Gate {
        reject_to: Some(id),
        ..
    } = &table.steps.get(step)?.body
    else {
        return None;
    };
    table.steps.iter().position(|s| &s.id == id)
}

pub fn drop(ctx: &Ctx, job: JobId, seen: i64, reason: &str) -> u8 {
    let Some(reason) = Words::new(reason) else {
        eprintln!("放棄原因不能是空白");
        return 2;
    };
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => return no_db(job),
        Err(e) => return report(ctx, &e),
    };
    let current = match reader.job(job) {
        Ok(Some(Read::Ok(read))) => read.row.version,
        // 步驟表存壞的也放得掉：只拿版本號，不看表。
        Ok(Some(Read::Unreadable(u))) => u.version,
        Ok(None) => return report(ctx, &StoreError::NoSuchJob(job)),
        Err(e) => return report(ctx, &e),
    };
    if seen != current {
        return report(ctx, &StoreError::Stale { job, current, seen });
    }
    let writer = match Writer::open(&ctx.db, super::clock()) {
        Ok(w) => w,
        Err(e) => return report(ctx, &e),
    };
    let text = reason.as_str().to_string();
    match send(&writer.handle(), job, seen, Move::Drop { reason }) {
        Ok(applied) => {
            say(&format!(
                "放棄了工作 {job}（第 {} 版）：{text}",
                applied.version
            ));
            0
        }
        Err(e) => report(ctx, &e),
    }
}
