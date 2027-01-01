//! `foreman job edit <編號> --due <2027-01-08|無> --why <原因> --seen <版本號>`：改、拿掉一件工作的截止日。
//!
//! 刻意這樣，改之前先讀：
//! - 一定要寫，不做「只看不寫」：改前改後這裡印得出來，不用先看一次再決定。
//! - 收不收（日期認不得、已經過了、跟現在一樣、工作結束了、版本號對不上）只在資料檔那層判斷（`store/due.rs`），這裡不先查。
//! - 改截止日不加版本號，印的「現在是第幾版」跟改之前一樣，下一次照樣帶同一個 `--seen`。
//! - 是不是編輯器裡的 AI 下的，由收的一方認（`door.rs` 的 `gate`），這裡一律給 `false`。

use super::{Ctx, clock, open_reader, report};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::store::codes::label;
use crate::store::{DueAct, JobId, Read, Words};

pub fn run(ctx: &Ctx, job: JobId, due: Option<&str>, (seen, why): &(i64, Words)) -> u8 {
    let act = DueAct {
        job,
        due: due.map(str::to_string),
        why: why.clone(),
        seen: *seen,
        editor: false,
    };
    let set = match Door::open_existing(&ctx.db, clock()).and_then(|d| d.set_due(act)) {
        Ok(set) => set,
        Err(e) => return report(ctx, &e),
    };
    let name = name_of(ctx, job);
    let was = set.was.as_deref().unwrap_or("沒有");
    let line = match due {
        Some(day) => format!(
            "改好了：工作 {name} 截止日改成 {day}（原本{}）。",
            was_text(was)
        ),
        None => format!("改好了：工作 {name} 拿掉截止日（原本是 {was}）。"),
    };
    say(&line);
    say(&format!(
        "工作本身沒有動，版本號還是第 {} 版；改前改後與原因記在截止日的紀錄裡，job show 看得到。",
        set.version
    ));
    0
}

/// 「原本沒有」「原本是 2027-01-08」。
fn was_text(was: &str) -> String {
    if was == "沒有" {
        was.to_string()
    } else {
        format!("是 {was}")
    }
}

/// 給人看的編號；讀不到就用數字，只少印一個字母。
fn name_of(ctx: &Ctx, job: JobId) -> String {
    let found = open_reader(&ctx.db)
        .ok()
        .flatten()
        .and_then(|r| match r.job(job) {
            Ok(Some(Read::Ok(r))) => Some(label(job, r.row.code.as_deref())),
            _ => None,
        });
    found.unwrap_or_else(|| job.to_string())
}
