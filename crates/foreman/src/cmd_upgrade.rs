//! `foreman upgrade show <改版工作> [--db]`：一件改版工作的報告。只讀，不搶鎖。
//!
//! 印：第一行（哪張表從第幾版到第幾版、發布時寫的原因、改版工作停在哪），AI 寫的一句話、兩版逐格差在哪，
//! 每件舊工作一行（判斷與理由，或換完的結果，照那件現在實際用哪一版），後面每個手動處理的做法一行
//! （說明：指令）：換錯的 `job switch-back`；拿不準的每個做法；判斷後動過、列出時 AI 在跑、判了兩次都做不到的
//! 每個做得到的換法。停在「先看 AI 怎麼判」那關印核准、退回的指令，停在不過、沒做完印再試。
//! 結束碼：0 印出了、1 沒有這件改版工作或它讀不出來、2 參數打錯、其他照 `cmd_job::code`。

use crate::cmd_job::text::{self, Steps};
use crate::cmd_job::{self, Ctx, open_reader, report, shell_word};
use crate::cmd_table::say;
use crate::cmd_versions;
use crate::store::read::Reader;
use crate::store::{ITEM_OUTCOMES, ItemRow, Read, StoreError, UpgradeRow};
use foreman_core::decide::{Status, Why};
use foreman_core::snapshot::Frozen;
use foreman_core::switch;
use foreman_core::upgrade::{self, Choice, Verdict, Way};
use std::ffi::OsString;
use std::path::PathBuf;

/// `args` 是 `upgrade` 後面的參數（第一個是 show）。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let (job, db) = match parse(args) {
        Ok(p) => p,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return 2;
        }
    };
    let Some(path) = cmd_job::db_path(
        db.as_deref(),
        std::env::var_os("XDG_DATA_HOME"),
        std::env::var_os("HOME"),
    ) else {
        eprintln!("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return 2;
    };
    let ctx = Ctx {
        db: path,
        db_flag: db,
    };
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => {
            say(&format!("沒有改版工作 {job}（資料檔還沒建）"));
            return 1;
        }
        Err(e) => return report(&ctx, &e),
    };
    match show(&ctx, &reader, job) {
        Ok(Ok(lines)) => lines.iter().for_each(|l| say(l)),
        Ok(Err(why)) => {
            say(&why);
            return 1;
        }
        Err(e) => return report(&ctx, &e),
    }
    0
}

fn parse(args: &[OsString]) -> Result<(i64, Option<PathBuf>), String> {
    let words: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    match words.as_slice() {
        [show, n] if show == "show" => Ok((number(n)?, None)),
        [show, n, flag, db] | [show, flag, db, n] if show == "show" && flag == "--db" => {
            Ok((number(n)?, Some(PathBuf::from(db))))
        }
        _ => Err(format!("看不懂這串參數：upgrade {}", words.join(" "))),
    }
}

fn number(n: &str) -> Result<i64, String> {
    n.parse::<i64>()
        .ok()
        .filter(|n| *n >= 1)
        .ok_or(format!("編號要是 1 以上的整數，收到「{n}」"))
}

/// 報告的每一行；不是改版工作、讀不出來回 `Err(原因)`。
fn show(ctx: &Ctx, reader: &Reader, job: i64) -> Result<Result<Vec<String>, String>, StoreError> {
    let not_one = Err(format!("工作 {job} 不是改版工作"));
    let Some(up) = reader.upgrade(job)? else {
        return Ok(not_one);
    };
    let me = match reader.job(job)? {
        Some(Read::Ok(r)) => r.row,
        Some(Read::Unreadable(u)) => {
            return Ok(Err(format!("改版工作 {job} 讀不出來：{}", u.error)));
        }
        None => return Ok(not_one),
    };
    let items = reader.upgrade_items(job)?;
    let new_fp = reader.fingerprint_of(&up.table, up.to)?;
    let new = new_fp.as_deref().map(|fp| reader.frozen(fp)).transpose()?;
    let own = reader.frozen(&me.fingerprint).ok();
    let steps = Steps::new(own.as_ref().map(|f| &f.table));
    let mut olds: Vec<(i64, String)> = items
        .iter()
        .map(|i| (i.from_version, i.from_fp.clone()))
        .collect();
    olds.sort();
    olds.dedup();
    let from: Vec<String> = olds.iter().map(|(v, _)| v.to_string()).collect();
    let from = match from.is_empty() {
        true => "舊版".to_string(),
        false => format!("第 {} 版", from.join("、")),
    };
    let why = reader
        .publishes(&up.table)?
        .into_iter()
        .rfind(|(v, role, _)| *v == up.to && role != "drop_trial")
        .map(|(_, _, why)| format!("「{why}」"))
        .unwrap_or_default();
    let status = text::status(&me.job.status, &steps);
    let mut out = vec![format!(
        "改版工作 {job}：{} {from} → 第 {} 版{why}　{status}",
        up.table, up.to
    )];
    // 有判到的才是 AI 寫的；沒判到時是程式寫的（例如被更新的版本取代）。
    let ai = items.iter().any(|i| i.verdict.is_some());
    out.extend(up.summary.as_ref().map(|s| match ai {
        true => format!("AI：{s}"),
        false => s.clone(),
    }));
    if let Some(new) = &new {
        for (v, fp) in &olds {
            let d = switch::diff(&reader.frozen(fp)?, new);
            let what = cmd_versions::summary(&d);
            out.push(format!("第 {v} 版 → 第 {} 版：{what}", up.to));
        }
    }
    if items.is_empty() {
        // list 那格做完才記「要不要先給你看」。
        out.push(match up.preview {
            Some(_) => "沒有列出舊工作".to_string(),
            None => "還沒列出舊工作".to_string(),
        });
    }
    for item in &items {
        out.extend(item_lines(
            ctx,
            reader,
            &up,
            item,
            new.as_ref(),
            new_fp.as_deref(),
        )?);
    }
    let unregistered = reader.unregistered(&up.table)?;
    if unregistered > 0 {
        let cmd = format!(
            "switch <編號> --seen <修改次數> --to {} --why <原因>",
            up.to
        );
        out.push(format!(
            "另有 {unregistered} 件用的是發布之前的表（沒有版號），沒給 AI 判；要換用 {}",
            ctx.cmd(&cmd)
        ));
    }
    let seen = me.version;
    match me.job.status {
        Status::WaitingYou { why: Why::Gate, .. } => out.push(format!(
            "照這樣換：{}　要 AI 重判：{}",
            ctx.cmd(&format!("approve {job} --seen {seen}")),
            ctx.cmd(&format!("reject {job} --seen {seen} --note <你的意見>"))
        )),
        Status::WaitingYou {
            why: Why::Failed { .. } | Why::Broken { .. },
            ..
        } => out.push(format!(
            "再試一次：{}",
            ctx.cmd(&format!("retry {job} --seen {seen}"))
        )),
        _ => {}
    }
    Ok(Ok(out))
}

/// 一件舊工作：一行判斷或結果，後面每個手動處理的做法一行（說明：指令）。
fn item_lines(
    ctx: &Ctx,
    reader: &Reader,
    up: &UpgradeRow,
    item: &ItemRow,
    new: Option<&Frozen>,
    new_fp: Option<&str>,
) -> Result<Vec<String>, StoreError> {
    let r = match reader.job(item.target)? {
        Some(Read::Ok(x)) => x.row,
        Some(Read::Unreadable(u)) => {
            return Ok(vec![format!(
                "  工作 {} 讀不出來：{}",
                item.target, u.error
            )]);
        }
        None => return Ok(vec![format!("  工作 {} 不在了", item.target)]),
    };
    let at = item
        .cell
        .as_ref()
        .map_or(String::new(), |c| format!("停在 {c}"));
    let mut head = format!("  工作 {}「{}」{at}", item.target, r.title);
    let verdict = item.verdict.as_deref().and_then(Verdict::parse);
    let reason = item.reason.as_deref().unwrap_or("");
    let back = item.back_to.as_deref().unwrap_or("");
    let judged = || match verdict {
        Some(Verdict::MoveBack) => format!("換到新版、退回 {back} 重做：{reason}"),
        Some(v) => format!("{}：{reason}", v.words()),
        None => "還沒判".to_string(),
    };
    let [listed, running, applied, kept, unsure, moved, by_hand] = ITEM_OUTCOMES;
    let o = item.outcome.as_str();
    let still_old = r.fingerprint == item.from_fp;
    let on_new = new_fp == Some(r.fingerprint.as_str());
    let mut cmds = Vec::new();
    if o == listed {
        head.push_str(&format!(" → {}", judged()));
    } else if o == running {
        head.push_str("：列出時 AI 正在跑，照舊版走");
    } else if o == applied {
        let how = match back {
            "" => "接著走".to_string(),
            b => format!("退回 {b}"),
        };
        head.push_str(&format!("：已換到第 {} 版，{how}（{reason}）", up.to));
        if on_new {
            let cmd = format!(
                "switch-back {} --seen {} --why <原因>",
                item.target, r.version
            );
            cmds.push(format!("換錯了：{}", ctx.cmd(&cmd)));
        }
    } else if o == kept {
        head.push_str(&format!("：照舊做完（{reason}）"));
    } else if o == unsure {
        head.push_str(&format!("：拿不準，照舊版做完（{reason}）"));
    } else if o == moved {
        let why = item.problem.as_deref().unwrap_or("判斷後動過，沒換");
        head.push_str(&format!("：{why}；AI 原本判 {}", judged()));
    }
    // 有結果之後那件又被換過（你在看判斷時手動換的、換過去後又換回的）：照它現在用的版本寫。
    let changed = if o == applied { !on_new } else { !still_old };
    if o == by_hand || (o != listed && changed) {
        let v = reader.version_of(&r.fingerprint)?.map(|(_, v)| v);
        let v = v.map_or("沒登記的版本".to_string(), |v| format!("第 {v} 版"));
        let lead = if o == by_hand { "：" } else { "；" };
        head.push_str(&format!("{lead}你手動換過，現在用{v}"));
    }
    let finished = matches!(r.job.status, Status::Done | Status::Cancelled);
    if still_old && !finished {
        let switch_cmd = |back_to: Option<&str>| {
            let back = back_to.map_or(String::new(), |b| format!(" --back-to {}", shell_word(b)));
            let cmd = format!(
                "switch {} --seen {} --to {}{back} --why <原因>",
                item.target, r.version, up.to
            );
            ctx.cmd(&cmd)
        };
        let choices = choices(item);
        let is_unsure = o == unsure || (o == listed && verdict == Some(Verdict::Unsure));
        if is_unsure && !choices.is_empty() {
            for c in choices {
                let line = match c.verdict {
                    Verdict::KeepOld => "不用動".to_string(),
                    _ => switch_cmd(c.back_to.as_deref()),
                };
                cmds.push(format!("{}）{}：{line}", c.key, c.text));
            }
        } else if (is_unsure || o == moved || o == running)
            && let Some(new) = new
        {
            // 判了兩次都做不到的拿不準沒有做法：跟動過、在跑的一樣列每個做得到的換法。
            let old = reader.frozen(&item.from_fp)?;
            for w in upgrade::ways(&r.job, &old, new) {
                cmds.push(match w {
                    Way::MoveOn => format!("換到新版接著走：{}", switch_cmd(None)),
                    Way::MoveBack(to) => {
                        format!("換到新版退回 {to}：{}", switch_cmd(Some(&to)))
                    }
                });
            }
        }
    }
    let mut out = vec![head];
    out.extend(cmds.into_iter().map(|c| format!("    {c}")));
    Ok(out)
}

fn choices(item: &ItemRow) -> Vec<Choice> {
    item.choices
        .as_deref()
        .and_then(|c| serde_json::from_str(c).ok())
        .unwrap_or_default()
}
