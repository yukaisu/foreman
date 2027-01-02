//! `foreman job edit <編號> --sub <名字>|--sub-auto [--seen <版本號> --why <原因>]`：改一件工作挑的子專案
//! （照標題分錯、或標題分不出來時用）。`--sub-auto` 是拿掉挑過的、改回照標題算。
//!
//! 規矩跟改主線（`restream.rs`）一樣：不帶 `--seen` 只印改前改後，帶了一定要 `--why`，兩個都給了才寫。
//! 收不收由資料檔那層判斷（`store/apply.rs` 的 `plan_sub`）：結束的、指揮線、名單外的、跟現在挑的一樣的不收。
//!
//! 刻意這樣，改之前先讀：
//! - 改回照標題算用另一個旗標，不用 `--sub 自動`：會跟叫「自動」的子專案撞名。
//! - 名單外的名字只列現有的子專案，不教人登記新的：子專案由使用者決定怎麼分，AI 打錯字不該多出一個。
//! - 是不是編輯器裡的 AI 下的，由收的一方認（`door.rs` 的 `gate`），這裡一律給 `false`。

use super::edit::END;
use super::takeover::command;
use super::text::plain;
use super::{Ctx, clock, no_db, open_reader, report, shell_word};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::store::codes::label;
use crate::store::read::Reader;
use crate::store::{Actor, Edit, EditAct, JobId, Read, StoreError, Sub, SubHow, Words};
use foreman_core::decide::Status;

pub fn run(ctx: &Ctx, job: JobId, to: Option<&Words>, write: Option<&(i64, Words)>) -> u8 {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => return no_db(job),
        Err(e) => return report(ctx, &e),
    };
    let now = match now_of(&reader, job) {
        Ok(found) => found,
        Err(e) => return report(ctx, &e),
    };
    let to = to.map(Words::as_str);
    if let Some(why) = cannot(&now) {
        say(&format!("沒有照做：工作 {} {why}", now.name));
        return 1;
    }
    if let Some(given) = to.filter(|t| !now.names.iter().any(|n| n == t)) {
        return refused(&now, given);
    }
    let will = match reader.sub_for(&now.project, &now.title, to) {
        Ok(will) => will,
        Err(e) => return report(ctx, &e),
    };
    let Some((seen, why)) = write else {
        look(ctx, &now, to, will.as_ref());
        return 0;
    };
    // 跟只看那次講同一句，不印通用的「現在不收」。
    if to == now.picked.as_deref() {
        say(&format!("沒有照做：工作 {} {}", now.name, same(to)));
        return 1;
    }
    let mut act = EditAct::new(
        job,
        Edit::Sub(to.map(str::to_string)),
        Actor::Cli { seen: *seen },
    );
    act.why = Some(why.clone());
    let applied = match Door::open_existing(&ctx.db, clock()).and_then(|d| d.edit_job(act)) {
        Ok(applied) => applied,
        Err(StoreError::NoSub { given, .. }) => return refused(&now, &given),
        Err(e) => return report(ctx, &e),
    };
    say(&format!(
        "改好了：工作 {} 的子專案：{} → {}（現在是第 {} 版），改前改後留在歷史裡。",
        now.name,
        before(&now),
        shown(will.as_ref()),
        applied.version
    ));
    0
}

/// 改之前那件：給人看的編號、標題、版本號、專案、挑過的、現在分到的，與那個專案的子專案名單。
struct Now {
    name: String,
    title: String,
    version: i64,
    project: String,
    picked: Option<String>,
    sub: Option<Sub>,
    names: Vec<String>,
    leads: bool,
    ended: bool,
}

fn now_of(reader: &Reader, job: JobId) -> Result<Now, StoreError> {
    let r = match reader.job(job)?.ok_or(StoreError::NoSuchJob(job))? {
        Read::Ok(r) => r,
        // 寫之前要讀得回狀態（`apply.rs` 的 `plan_sub`），讀不出來的照樣改不了。
        Read::Unreadable(u) => {
            return Err(StoreError::BadState {
                job,
                detail: format!("「{}」要先請使用者到面板處理", u.title),
            });
        }
    };
    let row = &r.row;
    Ok(Now {
        name: label(job, row.code.as_deref()),
        title: row.title.clone(),
        version: row.version,
        project: row.project.clone(),
        picked: reader.sub_picked(job)?,
        sub: reader.sub_of(job)?,
        names: reader.sub_names(&row.project)?,
        leads: r
            .table
            .as_ref()
            .is_some_and(foreman_core::table::Table::leads),
        ended: matches!(row.job.status, Status::Done | Status::Cancelled),
    })
}

/// 這件根本不能挑子專案的原因；能挑是 `None`。寫的那一層照樣擋，這裡先講清楚為什麼。
fn cannot(now: &Now) -> Option<String> {
    if now.names.is_empty() {
        Some(format!(
            "的專案 {} 沒有登記子專案，沒得挑。",
            plain(&now.project)
        ))
    } else if now.leads {
        Some("是指揮線，指揮線不分子專案。".to_string())
    } else if now.ended {
        Some("已經結束了，結束的不改子專案。".to_string())
    } else {
        None
    }
}

/// 只看：改前改後與照抄就能改的那行。
fn look(ctx: &Ctx, now: &Now, to: Option<&str>, will: Option<&Sub>) {
    say(&format!(
        "還沒改：工作 {}「{}」（第 {} 版）",
        now.name,
        plain(&now.title),
        now.version
    ));
    if to == now.picked.as_deref() {
        say(&format!("工作 {} {}", now.name, same(to)));
    } else {
        say(&format!("子專案：{} → {}", before(now), shown(will)));
        say("接著做：先把改前改後給使用者看，他說要改才下。");
        let pick = to.map_or_else(
            || "--sub-auto".to_string(),
            |t| format!("--sub {}", shell_word(t)),
        );
        let line = format!(
            "edit {} {pick} --seen {} --why \"<他的話>\"",
            now.name, now.version
        );
        say(&format!("他說要改就下：{}", command(ctx, &line)));
    }
    say(END);
}

/// 要改成的跟現在挑的一樣時那句。
fn same(to: Option<&str>) -> String {
    match to {
        Some(name) => format!("的子專案本來就挑「{}」，不用改。", plain(name)),
        None => "本來就沒挑子專案、照標題算，不用改。".to_string(),
    }
}

/// 改前那格：分到哪；存著挑過的名字、卻因為不在名單上沒生效時一起點出來，不然改前改後看起來一樣。
fn before(now: &Now) -> String {
    let live = now.sub.as_ref().filter(|s| matches!(s.how, SubHow::Picked));
    match now.picked.as_deref() {
        Some(kept) if live.is_none_or(|s| s.name != kept) => format!(
            "{}，存著挑過的「{}」不在名單上、沒生效",
            shown(now.sub.as_ref()),
            plain(kept)
        ),
        _ => shown(now.sub.as_ref()),
    }
}

/// 分到哪、怎麼分到的；都沒分到寫「（沒分到）」。
fn shown(sub: Option<&Sub>) -> String {
    let Some(sub) = sub else {
        return "（沒分到）".to_string();
    };
    let how = match sub.how {
        SubHow::Picked => "挑的",
        SubHow::Rule => "照標題",
        SubHow::Rest { ask: true } => "標題分不出來，先算這個",
        SubHow::Rest { ask: false } => "其他都算這個",
    };
    format!("{}（{how}）", plain(&sub.name))
}

/// 名字不在名單上：講原因、列出現有的，不教人登記新的。
fn refused(now: &Now, given: &str) -> u8 {
    let home = now
        .sub
        .as_ref()
        .map_or(now.project.as_str(), |s| s.project.as_str());
    let all: Vec<String> = now.names.iter().map(|n| plain(n)).collect();
    say(&format!(
        "沒有照做：{} 沒有叫「{}」的子專案。從現有的挑一個再下一次：{}",
        plain(home),
        plain(given),
        all.join("、")
    ));
    1
}
