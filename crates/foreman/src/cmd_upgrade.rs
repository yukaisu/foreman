//! `foreman upgrade show <改版工作> [--db]`：一件改版工作的報告。只讀，不搶鎖。
//!
//! 印：第一行（哪張表從第幾版到第幾版、發布時寫的原因、改版工作停在哪），AI 寫的一句話、兩版逐格差在哪，
//! 每件舊工作一行（判斷與理由，或換完的結果），後面接手動處理的現成指令：換錯的 `job switch-back`、
//! 拿不準的每個做法一行 `job switch`、判斷後動過與列出時 AI 在跑的每個做得到的換法一行 `job switch`。
//! 停在「先看 AI 怎麼判」那關時最後印核准、退回的指令。
//! 結束碼：0 印出了、1 沒有這件改版工作、2 參數打錯、其他照 `cmd_job::code`。

use crate::cmd_job::text::{self, Steps};
use crate::cmd_job::{self, Ctx, open_reader, report, shell_word};
use crate::cmd_table::say;
use crate::cmd_versions;
use crate::store::read::Reader;
use crate::store::{ITEM_OUTCOMES, ItemRow, Read, StoreError, UpgradeRow};
use foreman_core::decide::Status;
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
        Ok(Some(lines)) => lines.iter().for_each(|l| say(l)),
        Ok(None) => {
            say(&format!("工作 {job} 不是改版工作"));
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
        _ => Err("用法：foreman upgrade show <改版工作編號> [--db <資料檔>]".to_string()),
    }
}

fn number(n: &str) -> Result<i64, String> {
    n.parse::<i64>()
        .ok()
        .filter(|n| *n >= 1)
        .ok_or(format!("編號要是 1 以上的整數，收到「{n}」"))
}

/// 報告的每一行；不是改版工作回 `None`。
fn show(ctx: &Ctx, reader: &Reader, job: i64) -> Result<Option<Vec<String>>, StoreError> {
    let Some(up) = reader.upgrade(job)? else {
        return Ok(None);
    };
    let me = match reader.job(job)? {
        Some(Read::Ok(r)) => r.row,
        Some(Read::Unreadable(u)) => {
            return Ok(Some(vec![format!("改版工作 {job} 讀不出來：{}", u.error)]));
        }
        None => return Ok(None),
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
    let why = reader
        .publishes(&up.table)?
        .into_iter()
        .rfind(|(v, role, _)| *v == up.to && role != "drop_trial")
        .map(|(_, _, why)| format!("「{why}」"))
        .unwrap_or_default();
    let mut out = vec![format!(
        "改版工作 {job}：{} {} → 第 {} 版{why}　{}",
        up.table,
        if from.is_empty() {
            "舊版".to_string()
        } else {
            format!("第 {} 版", from.join("、"))
        },
        up.to,
        text::status(&me.job.status, &steps)
    )];
    out.extend(up.summary.as_ref().map(|s| format!("AI：{s}")));
    if let Some(new) = &new {
        for (v, fp) in &olds {
            let old = reader.frozen(fp)?;
            let d = switch::diff(&old, new);
            out.push(format!(
                "第 {v} 版 → 第 {} 版：{}",
                up.to,
                cmd_versions::summary(&d)
            ));
        }
    }
    if items.is_empty() {
        out.push("沒有列出舊工作".to_string());
    }
    for item in &items {
        out.extend(item_lines(ctx, reader, &up, item, new.as_ref())?);
    }
    let unregistered = reader.unregistered(&up.table)?;
    if unregistered > 0 {
        let cmd = ctx.cmd(&format!(
            "switch <編號> --seen <修改次數> --to {} --why <原因>",
            up.to
        ));
        out.push(format!(
            "另有 {unregistered} 件用的是發布之前的表（沒有版號），沒給 AI 判；要換用 {cmd}"
        ));
    }
    if let Status::WaitingYou { .. } = me.job.status {
        let seen = me.version;
        out.push(format!(
            "照這樣換：{}　要 AI 重判：{}",
            ctx.cmd(&format!("approve {job} --seen {seen}")),
            ctx.cmd(&format!("reject {job} --seen {seen} --note <你的意見>"))
        ));
    }
    Ok(Some(out))
}

/// 一件舊工作：一行判斷或結果，後面接手動處理的指令（每條一行、縮兩格）。
fn item_lines(
    ctx: &Ctx,
    reader: &Reader,
    up: &UpgradeRow,
    item: &ItemRow,
    new: Option<&Frozen>,
) -> Result<Vec<String>, StoreError> {
    let Some(Read::Ok(now)) = reader.job(item.target)? else {
        return Ok(vec![format!("  工作 {} 讀不出來", item.target)]);
    };
    let r = now.row;
    let (title, seen) = (r.title.as_str(), r.version);
    let at = item
        .cell
        .as_ref()
        .map_or(String::new(), |c| format!("停在 {c}"));
    let mut head = format!("  工作 {}「{title}」{at}", item.target);
    let verdict = item.verdict.as_deref().and_then(Verdict::parse);
    let reason = item.reason.as_deref().unwrap_or("");
    let back = item
        .back_to
        .as_ref()
        .map_or(String::new(), |b| format!(" {b}"));
    let judged = || {
        verdict.map_or("還沒判".to_string(), |v| {
            format!("{}{back}：{reason}", v.words())
        })
    };
    let [listed, running, applied, kept, unsure, moved, by_hand] = ITEM_OUTCOMES;
    let mut cmds = Vec::new();
    let o = item.outcome.as_str();
    if o == listed {
        head.push_str(&format!(" → {}", judged()));
        let all: Vec<String> = choices(item)
            .iter()
            .map(|c| format!("{}）{}", c.key, c.text))
            .collect();
        if !all.is_empty() {
            head.push_str(&format!("　做法：{}", all.join("　")));
        }
    } else if o == running {
        head.push_str("：列出時 AI 正在跑，照舊版走");
    } else if o == applied {
        let back = item
            .back_to
            .as_ref()
            .map_or("接著走".to_string(), |b| format!("退回 {b}"));
        head.push_str(&format!("：已換到第 {} 版，{back}（{reason}）", up.to));
        let cmd = format!("switch-back {} --seen {seen} --why <原因>", item.target);
        cmds.push(format!("換錯了：{}", ctx.cmd(&cmd)));
    } else if o == kept {
        head.push_str(&format!("：照舊做完（{reason}）"));
    } else if o == unsure {
        head.push_str(&format!("：拿不準，照舊版做完（{reason}）"));
    } else if o == moved {
        let why = item.problem.as_deref().unwrap_or("判斷後動過，沒換");
        head.push_str(&format!("：{why}；AI 原本判 {}", judged()));
    } else if o == by_hand {
        let v = reader.version_of(&r.fingerprint)?.map(|(_, v)| v);
        let v = v.map_or("沒登記的版本".to_string(), |v| format!("第 {v} 版"));
        head.push_str(&format!("：你手動換過，現在用{v}"));
    }
    // 還用列出時那一版、沒換的：印現成的換法。
    if r.fingerprint == item.from_fp {
        let switch_cmd = |back_to: Option<&str>| {
            let back = back_to.map_or(String::new(), |b| format!(" --back-to {}", shell_word(b)));
            ctx.cmd(&format!(
                "switch {} --seen {seen} --to {}{back} --why <原因>",
                item.target, up.to
            ))
        };
        if o == unsure || (o == listed && verdict == Some(Verdict::Unsure)) {
            for c in choices(item) {
                if c.verdict != Verdict::KeepOld {
                    cmds.push(format!("{}）{}", c.key, switch_cmd(c.back_to.as_deref())));
                }
            }
        } else if (o == moved || o == running)
            && let Some(new) = new
            && !matches!(r.job.status, Status::Done | Status::Cancelled)
        {
            let old = reader.frozen(&item.from_fp)?;
            for w in upgrade::ways(&r.job, &old, new) {
                cmds.push(match w {
                    Way::MoveOn => switch_cmd(None),
                    Way::MoveBack(to) => switch_cmd(Some(&to)),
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
