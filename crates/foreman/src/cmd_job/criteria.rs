//! `foreman job criteria <編號>`：看一件工作的完成條件現在是第幾版、每一版的全文、誰在什麼時候為什麼改。
//! `foreman job criteria <編號> --set <檔> --why <理由> --seen <版本號>`：附理由改成檔裡那份（一行一條，空行不算）。
//!
//! 刻意這樣，改之前先讀：
//! - 改條件只准人做。資料檔那層拒絕程式送的；`Door` 再認是誰下的（`who`）：工作裡的 AI 下的一律不收（結束碼 2）；
//!   條件鎖住之後改的是「怎樣算做完」，只收你本人；還沒鎖、改的是草稿（核准時鎖成那一份）時編輯器裡的 AI 也收。
//!   計畫重寫後停在那一關時改的也是草稿，但條件鎖過了，一樣只收你本人。鎖了沒照下面先讀的那一列判；讀完到寫入之間被鎖住的話版本號變了，寫入被擋成舊的。歷史記成「指令」，事後查得到。
//! - 每一版的全文從歷史讀（鎖住那筆、每次改的那筆），不另存一份：歷史只加不刪，就是正本。
//! - 條目長怎樣才收、理由空白、跟現在一樣，都由照表那段（`foreman_core::decide`）判，這裡不另寫一份。

use super::act::{checked_row, read_row};
use super::args::SetCriteria;
use super::text::{self, Steps};
use super::{Ctx, open_reader, report};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::store::{Act, Actor, HistoryRow, JobId, StoreError};
use foreman_core::criteria::BLANK;
use foreman_core::decide::{Event, Note, Refusal};

pub fn show(ctx: &Ctx, job: JobId) -> u8 {
    let read = match read_row(ctx, job) {
        Ok(read) => read,
        Err(code) => return code,
    };
    let history = match open_reader(&ctx.db).and_then(|r| match r {
        Some(r) => r.history(job),
        None => Ok(Vec::new()),
    }) {
        Ok(h) => h,
        Err(e) => return report(ctx, &e),
    };
    let steps = Steps::new(read.table.as_ref());
    let criteria = &read.row.job.criteria;
    if criteria.locked.is_none() {
        match &criteria.draft {
            Some(items) => {
                say(&format!(
                    "工作 {job} 的完成條件還沒鎖：交條件那格交了 {} 條，核准鎖條件的關卡時鎖住",
                    items.len()
                ));
                print_items(items);
            }
            None => say(&format!("工作 {job} 還沒有完成條件")),
        }
        return 0;
    }
    let now = super::now();
    // 從新到舊印：第一行是現在算數的那一版。
    for (k, v) in versions(&history).iter().rev().enumerate() {
        let head = if k == 0 { "完成條件第" } else { "第" };
        say(&format!(
            "{head} {} 版（{} 條），{}",
            v.version,
            v.items.len(),
            v.how(&steps, now)
        ));
        print_items(&v.items);
    }
    if let Some(items) = &criteria.draft {
        say(&format!(
            "另有新交的 {} 條，還沒換上（走到鎖條件的關卡、你核准了才換）：",
            items.len()
        ));
        print_items(items);
    }
    0
}

pub fn set(ctx: &Ctx, job: JobId, cmd: &SetCriteria) -> u8 {
    let text = match std::fs::read_to_string(&cmd.file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("讀不到 {}：{e}", cmd.file.display());
            return 2;
        }
    };
    // 有些編輯器存檔時開頭多一個看不見的 BOM，第一條會多一個字，先拿掉。
    let items: Vec<String> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(|l| l.trim_matches(BLANK))
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    let (read, _) = match checked_row(ctx, job, cmd.seen) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    let old = read.row.job.criteria.locked.as_ref().map(|l| l.version);
    let locked = old.is_some();
    let door = match Door::open(&ctx.db, super::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let event = Event::SetCriteria {
        items,
        why: cmd.why.clone(),
    };
    match door.apply_criteria(Act::new(job, event, Actor::Cli { seen: cmd.seen }), locked) {
        Ok(applied) => {
            let new = &applied.job.criteria;
            // 停在按核准會換條件的那一關：改的是新交的那份，鎖住的那版沒動。
            if let (Some(v), Some(l)) = (old, &new.locked)
                && l.version == v
            {
                let now = applied.version;
                say(&match &new.draft {
                    Some(d) => format!(
                        "改了：工作 {job} 新交的完成條件換成 {} 條，核准時換掉第 {v} 版（工作現在是第 {now} 版）",
                        d.len()
                    ),
                    None => format!(
                        "改了：工作 {job} 新交的完成條件跟第 {v} 版一樣了，核准後照第 {v} 版算（工作現在是第 {now} 版）"
                    ),
                });
                return 0;
            }
            let Some(new) = &new.locked else {
                // 還沒鎖：停在會鎖條件的關卡改的是草稿，按核准時鎖成這一份。
                let Some(draft) = &applied.job.criteria.draft else {
                    return report(ctx, &StoreError::Db("改完條件卻沒有鎖住的那一版".into()));
                };
                say(&format!(
                    "改了：工作 {job} 的完成條件草稿換成 {} 條，核准時鎖成這一份（工作現在是第 {} 版）",
                    draft.len(),
                    applied.version
                ));
                return 0;
            };
            let kept = old.map_or(String::new(), |v| format!("；第 {v} 版留在歷史裡"));
            say(&format!(
                "改了：工作 {job} 的完成條件換成第 {} 版（{} 條）{kept}（工作現在是第 {} 版）",
                new.version,
                new.items.len(),
                applied.version
            ));
            0
        }
        Err(StoreError::Refused(Refusal::NotNow)) => {
            say(&format!(
                "沒有照做：工作 {job} 的完成條件還沒鎖，現在也不是停在會鎖條件的關卡；走到那一關再改（第 {} 版）",
                read.row.version
            ));
            1
        }
        Err(e) => report(ctx, &e),
    }
}

/// 一版完成條件，從歷史讀出來的。
struct Version<'a> {
    version: u32,
    items: Vec<String>,
    at: i64,
    actor: &'a str,
    /// 鎖住那一版：（第幾格, 經過核准）；人改的是 `None`。
    locked_at: Option<(usize, bool)>,
    why: Option<&'a str>,
}

impl Version<'_> {
    /// 「1 小時前核准第 3 格 approve-plan 時鎖住」或「3 分鐘前由指令改，理由：…」。
    fn how(&self, steps: &Steps, now: i64) -> String {
        let ago = text::ago(now, self.at);
        match (self.locked_at, self.why) {
            (Some((step, true)), _) => format!("{ago}核准{} 時鎖住", steps.name(step)),
            (Some((step, false)), _) => {
                format!("{ago}{} 被跳過，沒經過核准照表鎖住", steps.name(step))
            }
            (None, why) => format!(
                "{ago}由{}改，理由：{}",
                text::actor(self.actor),
                why.unwrap_or("")
            ),
        }
    }
}

/// 歷史裡每一版，照先後。
fn versions(history: &[HistoryRow]) -> Vec<Version<'_>> {
    history
        .iter()
        .filter_map(|h| match &h.note {
            Note::CriteriaLocked {
                step,
                version,
                items,
                approved,
            } => Some(Version {
                version: *version,
                items: items.clone(),
                at: h.at,
                actor: &h.actor,
                locked_at: Some((*step, *approved)),
                why: None,
            }),
            Note::CriteriaChanged {
                version,
                items,
                why,
            } => Some(Version {
                version: *version,
                items: items.clone(),
                at: h.at,
                actor: &h.actor,
                locked_at: None,
                why: Some(why),
            }),
            _ => None,
        })
        .collect()
}

fn print_items(items: &[String]) {
    for (k, item) in items.iter().enumerate() {
        say(&format!("  {}. {item}", k + 1));
    }
}
