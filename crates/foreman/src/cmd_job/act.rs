//! `foreman job start <編號> --seen <版本號>`：叫一件工作開始走。
//! `foreman job drop <編號> --seen <版本號> --reason <原因>`：放棄一件工作。
//!
//! 刻意這樣，改之前先讀：
//! - 人下的指令一定帶他看到的版本號（`--seen`，`job show` 印的「第幾版」）。送出用的版本號只來自
//!   「讀出來給人看的那一列」或「這個指令上一筆自己寫完的結果」，`send` 裡不重讀——送出前再讀一次
//!   永遠對得上，等於沒比。真正擋寫入的是 `store/apply.rs` 裡 UPDATE 的條件；這裡先比一次只是省得為
//!   一個註定被擋的寫入搶鎖。
//! - 工作不在本週時先替它移到本週再開始：兩筆寫入用同一個寫入的那一支，鎖一直拿著，別人插不進來；
//!   第二筆失敗（讀不回表、資料檔出錯）時已經移到本週、還沒開始，照實印出來，不自動補做。
//! - `drop` 不照 `start` 先擋讀不出來的工作：放棄要讓步驟表存壞的工作也清得掉（資料檔那層不讀表）。
//!   存的狀態讀不回來的由資料檔那層回 `BadState`。

use super::text::{self, Steps};
use super::{Ctx, no_db, open_reader, report};
use crate::cmd_table::say;
use crate::store::writer::{Handle, Writer};
use crate::store::{Actor, Applied, JobId, Move, MoveAct, Read, Shelf, StoreError, Words};
use foreman_core::place::Place;

/// 用指令送一次移動或開始。`seen` 由呼叫的一方給：讀給人看的那一列，或這個指令上一筆自己寫完的結果。
pub fn send(handle: &Handle, job: JobId, seen: i64, mv: Move) -> Result<Applied, StoreError> {
    handle.move_job(MoveAct {
        job,
        mv,
        actor: Actor::Cli { seen },
    })
}

pub fn start(ctx: &Ctx, job: JobId, seen: i64) -> u8 {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => return no_db(job),
        Err(e) => return report(ctx, &e),
    };
    let read = match reader.job(job) {
        Ok(Some(Read::Ok(read))) => *read,
        // 讀不出來的工作送什麼都會被拒絕，先照實說原因，不搶鎖。
        Ok(Some(Read::Unreadable(u))) => return report(ctx, &u.error),
        Ok(None) => return report(ctx, &StoreError::NoSuchJob(job)),
        Err(e) => return report(ctx, &e),
    };
    let row = read.row;
    let steps = Steps::new(read.table.as_ref());
    if row.place == Place::ThisWeek && row.started {
        say(&format!(
            "沒有照做：工作 {job} 已經開始了（第 {} 版）",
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
