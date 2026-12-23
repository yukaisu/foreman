//! `foreman job settle <件號> --done <怎麼做完的> | --drop <為什麼不用做> | --job <工作編號> [--said <使用者的原話>]`：
//! 登記一件剩下的事處理了。`foreman job take-back <件號> --why <理由>`：把處理過的拿回來。
//!
//! 件號（`job show` 每件最前面的數字）跟工作編號是兩套號，所以印回來的句子都帶那件的內容，打錯看得出來。
//! 收不收只由資料檔那層判斷（`store/leftovers.rs`），這裡只挑字。沒有版本號可比：同一件登記兩次，第二次不收。

use super::text::plain;
use super::{Ctx, act, open_reader, report};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::store::{
    By, JobId, Read, SettleAct, SettleHow, Settled, StoreError, TakeBackAct, TookBack, Words,
};
use foreman_core::decide::Status;
use foreman_core::place;

pub fn settle(ctx: &Ctx, item: i64, how: SettleHow, said: Option<Words>) -> u8 {
    let what = match &how {
        SettleHow::Done { .. } => "做完了".to_string(),
        SettleHow::Dropped { .. } => "不用做".to_string(),
        SettleHow::Job { id } => format!("變成工作 {id}{}", title(ctx, *id)),
    };
    let act = SettleAct {
        item,
        how,
        said,
        by: By::Cli,
    };
    match send(ctx, |d| d.settle(act)) {
        Ok(s) => {
            say(&format!(
                "記好了：{item}「{}」{what}。{}",
                plain(&s.what),
                rest(ctx, &s)
            ));
            0
        }
        Err(e) => refused(ctx, item, e),
    }
}

/// 登記完之後原本那件怎樣。
fn rest(ctx: &Ctx, s: &Settled) -> String {
    let job = s.job;
    if s.applied.is_some() {
        return format!("工作 {job} 沒有剩下的事了，走完了");
    }
    if s.left > 0 {
        return format!("工作 {job} 還有 {} 件沒處理", s.left);
    }
    // 沒有剩的、也不是這次結束的：本來就結束了、還沒走到收尾，或不在本週。讀不到就只說沒有剩的。
    match act::read_row(ctx, job) {
        Ok(r) if matches!(r.row.job.status, Status::Done | Status::Cancelled) => String::new(),
        Ok(r) if !place::may_go(r.row.place, r.row.started) => {
            format!("工作 {job} 沒有剩下的事了，放回本週、按開始之後就結束")
        }
        _ => format!("工作 {job} 沒有剩下的事了"),
    }
}

pub fn take_back(ctx: &Ctx, item: i64, why: Words) -> u8 {
    let act = TakeBackAct {
        item,
        why,
        by: By::Cli,
    };
    match send(ctx, |d| d.take_back(act)) {
        Ok(TookBack {
            job,
            what,
            left,
            opened,
            ..
        }) => {
            let now = match opened {
                None => format!("工作 {job} 現在還有 {left} 件沒處理"),
                Some(new) => format!(
                    "工作 {job} 已經結束、不重新打開，另開了工作 {new}，寫好要改什麼會停在〔開始〕等你"
                ),
            };
            say(&format!("拿回來了：{item}「{}」，{now}", plain(&what)));
            0
        }
        Err(e) => refused(ctx, item, e),
    }
}

fn send<T>(ctx: &Ctx, ask: impl FnOnce(&Door) -> Result<T, StoreError>) -> Result<T, StoreError> {
    Door::open_existing(&ctx.db, super::clock()).and_then(|d| ask(&d))
}

/// 沒等到回覆時叫人看原本那件：不知道寫了沒，再下一次也安全（登記過的不收）。
fn refused(ctx: &Ctx, item: i64, e: StoreError) -> u8 {
    let source = || {
        let reader = open_reader(&ctx.db).ok()??;
        reader.leftover_source(item).ok()?
    };
    match e {
        StoreError::NoReply { job: None } => report(ctx, &StoreError::NoReply { job: source() }),
        e => report(ctx, &e),
    }
}

/// 「另一頁的提示」：那件工作的標題，讀不到是空的（有沒有那件由資料檔那層說）。
fn title(ctx: &Ctx, id: JobId) -> String {
    let read = open_reader(&ctx.db).ok().flatten().map(|r| r.job(id));
    match read {
        Some(Ok(Some(Read::Ok(r)))) => format!("「{}」", plain(&r.row.title)),
        _ => String::new(),
    }
}
