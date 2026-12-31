//! `foreman job edit <編號> --stream <主線> [--seen <版本號> --why <原因>]`：改一件工作掛的主線（AI 選錯時用）。
//!
//! 規矩跟換目標、說明（`edit.rs`）一樣：不帶 `--seen` 只印改前改後，帶了一定要 `--why`，兩個都給了才寫。
//! 收不收由資料檔那層判斷（`store/mainline.rs` 的 `edited`），只看的那次問同一支（`Reader::stream_for`）。
//!
//! 刻意這樣，改之前先讀：
//! - 認不得的名字不印登記的指令，只列現有的主線：主線登記了刪不掉，打錯的名字照著登記就多一條拿不掉的。
//!   所以被擋下時這裡自己印，不交給通用的 `report`（那裡會教人 `mainline set <名字>`）。
//! - 是不是編輯器裡的 AI 下的，由收的一方認（`door.rs` 的 `gate`），這裡一律給 `false`。

use super::edit::END;
use super::takeover::command;
use super::text::plain;
use super::{Ctx, clock, no_db, open_reader, report, shell_word};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::store::codes::label;
use crate::store::read::Reader;
use crate::store::{Actor, Edit, EditAct, JobId, Read, StoreError, Words};

pub fn run(ctx: &Ctx, job: JobId, to: &Words, write: Option<&(i64, Words)>) -> u8 {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => return no_db(job),
        Err(e) => return report(ctx, &e),
    };
    let now = match now_of(&reader, job) {
        Ok(found) => found,
        Err(e) => return report(ctx, &e),
    };
    let will = match reader.stream_for(job, to.as_str()) {
        Ok(will) => will,
        Err(StoreError::NoMainline { given, all, .. }) => return refused(given, &all),
        Err(e) => return report(ctx, &e),
    };
    let Some((seen, why)) = write else {
        look(ctx, &now, to, will.as_deref());
        return 0;
    };
    // 寫舊名字等於現在那條時，跟只看那次講同一句，不印通用的「狀態不收」。
    if will == now.stream {
        say(&format!(
            "沒有照做：工作 {} 的主線本來就是這條，不用改。",
            now.name
        ));
        return 1;
    }
    let mut act = EditAct::new(
        job,
        Edit::Stream(Some(to.clone())),
        Actor::Cli { seen: *seen },
    );
    act.why = Some(why.clone());
    let applied = match Door::open_existing(&ctx.db, clock()).and_then(|d| d.edit_job(act)) {
        Ok(applied) => applied,
        Err(StoreError::NoMainline { given, all, .. }) => return refused(given, &all),
        Err(e) => return report(ctx, &e),
    };
    say(&format!(
        "改好了：工作 {} 的主線{}（現在是第 {} 版），改前改後留在歷史裡。",
        now.name,
        arrow(now.stream.as_deref(), will.as_deref()),
        applied.version
    ));
    0
}

/// 改之前那件：給人看的編號、標題、版本號、現在的主線。
struct Now {
    name: String,
    title: String,
    version: i64,
    stream: Option<String>,
}

fn now_of(reader: &Reader, job: JobId) -> Result<Now, StoreError> {
    match reader.job(job)?.ok_or(StoreError::NoSuchJob(job))? {
        Read::Ok(r) => Ok(Now {
            name: label(job, r.row.code.as_deref()),
            title: r.row.title.clone(),
            version: r.row.version,
            stream: r.row.stream.clone(),
        }),
        // 改主線那層寫之前要讀得回狀態（`apply.rs` 的 `checked`），讀不出來的照樣改不了。
        Read::Unreadable(u) => Err(StoreError::BadState {
            job,
            detail: format!("「{}」要先請使用者到面板處理", u.title),
        }),
    }
}

/// 只看：改前改後與照抄就能改的那行。
fn look(ctx: &Ctx, now: &Now, to: &Words, will: Option<&str>) {
    say(&format!(
        "還沒改：工作 {}「{}」（第 {} 版）",
        now.name,
        plain(&now.title),
        now.version
    ));
    if will == now.stream.as_deref() {
        say("主線本來就是這條，不用改。");
    } else {
        say(&format!("主線{}", arrow(now.stream.as_deref(), will)));
        say("接著做：先把改前改後給使用者看，他說要改才下。");
        let line = format!(
            "edit {} --stream {} --seen {} --why \"<他的話>\"",
            now.name,
            shell_word(to.as_str()),
            now.version
        );
        say(&format!("他說要改就下：{}", command(ctx, &line)));
    }
    say(END);
}

/// 「：A → B」；沒有主線寫「（沒寫）」。
fn arrow(from: Option<&str>, to: Option<&str>) -> String {
    let show = |s: Option<&str>| s.map_or_else(|| "（沒寫）".to_string(), plain);
    format!("：{} → {}", show(from), show(to))
}

/// 名字認不得：講原因、列出現有的，不教人登記新的。
fn refused(given: Option<String>, all: &[String]) -> u8 {
    let said = given.as_deref().map_or_else(String::new, plain);
    let all: Vec<String> = all.iter().map(|n| plain(n)).collect();
    say(&format!(
        "沒有照做：沒有叫「{said}」的主線。從現有的挑一條再下一次：{}",
        all.join("、")
    ));
    1
}
