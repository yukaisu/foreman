//! `foreman upgrade …`：改版工作的四個指令，都收 `--db`。
//! - `show <改版工作>`：一件改版工作的報告。只讀，不搶鎖。
//! - `list`：每件改版工作一行（表、要換到第幾版與發布原因、停在哪、各種結果幾件）。只讀。
//! - `pick <改版工作> <工作> <代號> --seen <改版工作的修改次數>`：停在「先看 AI 怎麼判」時替拿不準的那件選做法，
//!   核准時才照它換；選了不加修改次數，同一個數字可以連選好幾件。
//! - `undo <改版工作> <工作> --seen <那件的修改次數> --why <原因>`：把這次改版換過的那件換回去，AI 在跑就叫停。
//!   寫入走 `inbox::door::Door`（控制程式開著時送過去）。
//!
//! `show` 印：第一行（哪張表從第幾版到第幾版、發布時寫的原因、改版工作停在哪），AI 寫的一句話、兩版逐格差在哪，
//! 每件舊工作一行（判斷與理由，或換完的結果，照那件現在實際用哪一版），後面每個手動處理的做法一行
//! （說明：指令）：換錯的 `upgrade undo`；停在先看那關時拿不準的每個做法印 `upgrade pick`（選過的標「你選了」或「編輯器裡的 AI 選了」，
//! 其他做法留著好改選），結尾印還有幾件沒選；核准後沒選的、判斷後動過、列出時 AI 在跑的每個做得到的換法印 `job switch`。
//! 停在「先看 AI 怎麼判」那關印核准、退回的指令，停在不過、沒做完印再試。
//! 結束碼：0 印出了或照做了、1 沒有這件改版工作、它讀不出來或不收、2 參數打錯、其他照 `cmd_job::code`。

use crate::cmd_job::act::switched;
use crate::cmd_job::text::{self, Steps};
use crate::cmd_job::{self, Ctx, open_reader, report, shell_word};
use crate::cmd_table::say;
use crate::cmd_versions;
use crate::engine::upgrade::busy;
use crate::inbox::door::Door;
use crate::store::read::Reader;
use crate::store::{
    AGAIN_WAIT, By, ITEM_OUTCOMES, ItemRow, JobRow, PickAct, Read, StoreError, UndoAct, UpgradeRow,
    Words,
};
use foreman_core::decide::{Status, Why};
use foreman_core::snapshot::Frozen;
use foreman_core::switch;
use foreman_core::table::Body;
use foreman_core::upgrade::{self, Choice, Verdict, Way};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;

/// 四個子指令讀好的參數。
#[derive(Debug, PartialEq, Eq)]
enum Cmd {
    Show(i64),
    List,
    Pick {
        upgrade: i64,
        job: i64,
        choice: String,
        seen: i64,
    },
    Undo {
        upgrade: i64,
        job: i64,
        seen: i64,
        why: Words,
    },
}

/// `args` 是 `upgrade` 後面的參數（第一個是子指令）。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let (cmd, db) = match parse(args) {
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
    match cmd {
        Cmd::Pick {
            upgrade,
            job,
            choice,
            seen,
        } => return pick(&ctx, upgrade, job, choice, seen),
        Cmd::Undo {
            upgrade,
            job,
            seen,
            why,
        } => return undo(&ctx, upgrade, job, seen, why),
        Cmd::Show(_) | Cmd::List => {}
    }
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => {
            say(&match cmd {
                Cmd::Show(job) => format!("沒有改版工作 {job}（資料檔還沒建）"),
                _ => "還沒有改版工作（資料檔還沒建）".to_string(),
            });
            return u8::from(matches!(cmd, Cmd::Show(_)));
        }
        Err(e) => return report(&ctx, &e),
    };
    let lines = match cmd {
        Cmd::Show(job) => show(&ctx, &reader, job),
        _ => list(&reader).map(Ok),
    };
    match lines {
        Ok(Ok(lines)) => lines.iter().for_each(|l| say(l)),
        Ok(Err(why)) => {
            say(&why);
            return 1;
        }
        Err(e) => return report(&ctx, &e),
    }
    0
}

fn parse(args: &[OsString]) -> Result<(Cmd, Option<PathBuf>), String> {
    let words: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let bad = || format!("看不懂這串參數：upgrade {}", words.join(" "));
    let Some((sub, rest)) = words.split_first() else {
        return Err(bad());
    };
    let allowed: &[&str] = match sub.as_str() {
        "show" | "list" => &["--db"],
        "pick" => &["--db", "--seen"],
        "undo" => &["--db", "--seen", "--why"],
        _ => return Err(bad()),
    };
    let mut flags: BTreeMap<&str, &str> = BTreeMap::new();
    let mut plain = Vec::new();
    let mut it = rest.iter();
    while let Some(w) = it.next() {
        if !w.starts_with("--") {
            plain.push(w.as_str());
            continue;
        }
        let Some(flag) = allowed.iter().find(|f| **f == w) else {
            return Err(format!("upgrade {sub} 不收 {w}"));
        };
        let value = it.next().ok_or(format!("{w} 後面要接值"))?;
        if flags.insert(flag, value).is_some() {
            return Err(format!("{w} 給了兩次"));
        }
    }
    let db = flags.get("--db").map(PathBuf::from);
    let seen = || -> Result<i64, String> {
        let s = flags
            .get("--seen")
            .ok_or(format!("upgrade {sub} 要給 --seen <修改次數>"))?;
        s.parse::<i64>()
            .ok()
            .filter(|n| *n >= 1)
            .ok_or(format!("--seen 要是 1 以上的整數，收到「{s}」"))
    };
    let cmd = match (sub.as_str(), plain.as_slice()) {
        ("show", [n]) => Cmd::Show(number(n)?),
        ("list", []) => Cmd::List,
        ("pick", [up, job, choice]) => Cmd::Pick {
            upgrade: number(up)?,
            job: number(job)?,
            choice: (*choice).to_string(),
            seen: seen()?,
        },
        ("undo", [up, job]) => Cmd::Undo {
            upgrade: number(up)?,
            job: number(job)?,
            seen: seen()?,
            why: flags
                .get("--why")
                .and_then(|w| Words::new(w))
                .ok_or("upgrade undo 要給 --why <原因>，不能是空白")?,
        },
        _ => return Err(bad()),
    };
    Ok((cmd, db))
}

fn number(n: &str) -> Result<i64, String> {
    n.parse::<i64>()
        .ok()
        .filter(|n| *n >= 1)
        .ok_or(format!("編號要是 1 以上的整數，收到「{n}」"))
}

/// 選做法：送出、照做了印選了哪個（選完讀一次那件的做法說明，讀不到只印代號）。
fn pick(ctx: &Ctx, upgrade: i64, job: i64, choice: String, seen: i64) -> u8 {
    let door = match Door::open_existing(&ctx.db, cmd_job::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let act = PickAct {
        upgrade,
        job,
        choice: choice.clone(),
        seen,
        by: By::Cli,
        editor: false, // 由 `Door` 照認出來的填
    };
    match door.pick_upgrade(act) {
        Ok(_) => {
            let text = open_reader(&ctx.db)
                .ok()
                .flatten()
                .and_then(|r| r.upgrade_items(upgrade).ok())
                .and_then(|items| {
                    let item = items.into_iter().find(|i| i.target == job)?;
                    upgrade::choice(item.choices.as_deref(), &choice)
                })
                .map_or(String::new(), |c| c.text);
            say(&format!(
                "選好了：工作 {job} 選 {choice}）{text}；核准之後才換，核准之前可以改選"
            ));
            0
        }
        Err(e) => report(ctx, &e),
    }
}

/// 換回：送出前讀一次那件 AI 在不在跑（在跑的話照做後多印一行），照做了印回到哪。
fn undo(ctx: &Ctx, upgrade: i64, job: i64, seen: i64, why: Words) -> u8 {
    let running = open_reader(&ctx.db)
        .ok()
        .flatten()
        .and_then(|r| match r.job(job) {
            // 只有 AI 格子在跑才印「AI 已經叫停」：程式格子在跑也是 Running。
            Ok(Some(Read::Ok(x))) => match x.row.job.status {
                Status::Running { step, .. } => Some(x.table.as_ref().is_some_and(|t| {
                    t.steps
                        .get(step)
                        .is_some_and(|st| matches!(st.body, Body::Ai { .. }))
                })),
                _ => Some(false),
            },
            _ => None,
        })
        .unwrap_or(false);
    let door = match Door::open_existing(&ctx.db, cmd_job::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let act = UndoAct {
        upgrade,
        job,
        why,
        seen,
        by: By::Cli,
    };
    match door.undo_upgrade(act) {
        Ok(applied) => {
            switched(
                ctx,
                job,
                &applied,
                &format!("換回去了：工作 {job} 回到"),
                "",
            );
            if running {
                say("AI 已經叫停；它在新版改過的檔還在工作資料夾，沒有還原");
            }
            0
        }
        Err(e) => report(ctx, &e),
    }
}

/// 每件改版工作一行：第一行跟 `show` 同一句，後面接各種結果幾件。
fn list(reader: &Reader) -> Result<Vec<String>, StoreError> {
    let ups = reader.upgrades()?;
    if ups.is_empty() {
        return Ok(vec!["還沒有改版工作".to_string()]);
    }
    let mut out = Vec::new();
    for up in &ups {
        let items = reader.upgrade_items(up.job)?;
        let me = match reader.job(up.job)? {
            Some(Read::Ok(r)) => r.row,
            Some(Read::Unreadable(u)) => {
                out.push(format!("改版工作 {} 讀不出來：{}", up.job, u.error));
                continue;
            }
            None => continue,
        };
        let mut line = head(reader, up, &me, &items)?;
        line.push_str(&format!("　{} 件", items.len()));
        let [listed, running, applied, kept, unsure, moved, by_hand] = ITEM_OUTCOMES;
        // 要再判的（在跑、動過）另算「等再判」，不重複算進列出時在跑、判斷後動過；
        // 已經做完、被你手動換掉而補判不會判到的，照原本的結果算（`again_counted`）。
        let rejudged = again_counted(reader, up.job, &items)?;
        let count = |o: &str| {
            items
                .iter()
                .filter(|i| i.outcome == o && !rejudged.contains(&i.target))
                .count()
        };
        let again = rejudged.len();
        let mut undone = 0;
        for i in items.iter().filter(|i| i.outcome == applied) {
            if let Some(id) = i.switch_id
                && reader.undone(id)?.is_some()
            {
                undone += 1;
            }
        }
        let mut parts = Vec::new();
        if count(applied) > 0 {
            let mut p = format!("換了 {}", count(applied));
            if undone > 0 {
                p.push_str(&format!("，其中 {undone} 件後來換回"));
            }
            parts.push(p);
        }
        for (o, words) in [
            (kept, "照舊做完"),
            (unsure, "拿不準照舊"),
            (moved, "判斷後動過"),
            (running, "列出時在跑"),
            (by_hand, "你手動換"),
            (listed, "還沒換"),
        ] {
            if count(o) > 0 {
                parts.push(format!("{words} {}", count(o)));
            }
        }
        if again > 0 {
            parts.push(format!("等再判 {again}"));
        }
        if !parts.is_empty() {
            line.push_str(&format!("：{}", parts.join("、")));
        }
        out.push(line);
    }
    Ok(out)
}

/// 報告第一行與 `list` 每行的開頭：哪張表從第幾版到第幾版、發布時寫的原因、改版工作停在哪。
fn head(
    reader: &Reader,
    up: &UpgradeRow,
    me: &JobRow,
    items: &[ItemRow],
) -> Result<String, StoreError> {
    let own = reader.frozen(&me.fingerprint).ok();
    let steps = Steps::new(own.as_ref().map(|f| &f.table));
    let mut olds: Vec<i64> = items.iter().map(|i| i.from_version).collect();
    olds.sort();
    olds.dedup();
    let from: Vec<String> = olds.iter().map(ToString::to_string).collect();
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
    let mut status = text::status(&me.job.status, &steps);
    let Some(of) = up.again_of else {
        return Ok(format!(
            "改版工作 {}：{} {from} → 第 {} 版{why}　{status}",
            up.job, up.table, up.to
        ));
    };
    // 補判：補哪件、幾件；停在等的那格時加還有幾件在跑、最多再等多久（跟 wait 那格同一個判斷）。
    let targets = reader.again_targets(of)?;
    let waiting = match me.job.status {
        Status::Running { step, .. } => own
            .as_ref()
            .and_then(|f| f.table.steps.get(step))
            .is_some_and(|st| st.id == WAIT),
        _ => false,
    };
    if waiting {
        let mut busy_now = 0;
        for t in &targets {
            if let Some(Read::Ok(x)) = reader.job(*t)?
                && busy(&x.row.job.status)
            {
                busy_now += 1;
            }
        }
        let left = up.at + AGAIN_WAIT - cmd_job::now();
        if busy_now > 0 {
            let hours = (left + 3_599_999) / 3_600_000;
            status.push_str(&match left > 0 {
                true => format!("：還有 {busy_now} 件在跑，最多再等 {hours} 小時"),
                false => format!("：還有 {busy_now} 件在跑，已經等滿 24 小時，巡查下一輪就往下走"),
            });
        }
    }
    // 留下的件數：補判列出之後照它列的，之前照現在還要等的（開補判那一刻跟標題一樣，都是 `again_targets`）。
    let k = match items.len() {
        0 => targets.len(),
        n => n,
    };
    Ok(format!(
        "改版工作 {}：補判改版工作 {of} 留下的 {k} 件（{} → 第 {} 版）　{status}",
        up.job, up.table, up.to
    ))
}

/// 改版工作 `up` 記了要再判、而且真的會被補判判到（補判還沒結束而它還在等，或補判已經判了它）的那幾件。
/// 沒開補判、補判沒判它就結束（被新改版取代、被放棄）、做完、被你手動換掉的不算。`upgrade list` 的「等再判」數這個。
fn again_counted(
    reader: &Reader,
    up: crate::store::JobId,
    items: &[ItemRow],
) -> Result<std::collections::BTreeSet<crate::store::JobId>, StoreError> {
    let mut out = std::collections::BTreeSet::new();
    let Some(by) = reader.again_by(up)? else {
        return Ok(out);
    };
    out.extend(reader.upgrade_items(by)?.iter().map(|i| i.target));
    let open = match reader.job(by)? {
        Some(Read::Ok(x)) => !matches!(x.row.job.status, Status::Done | Status::Cancelled),
        _ => false,
    };
    if open {
        out.extend(reader.again_targets(up)?);
    }
    out.retain(|t| items.iter().any(|i| i.again && i.target == *t));
    Ok(out)
}

/// 改版表裡「等它們停下」那格的格子名（`tables/upgrade.toml`）。
const WAIT: &str = "wait";

/// 要再判的那件（`again`）後面接的一句：由哪件補判再判、判成怎樣；沒開補判時交給誰。
/// 回（那句, 補判已經把它換過去了）。
fn again_words(
    reader: &Reader,
    up: &UpgradeRow,
    item: &ItemRow,
    r: &JobRow,
) -> Result<(String, bool), StoreError> {
    let finished = |s: &Status| matches!(s, Status::Done | Status::Cancelled);
    // 同一張表、比原本那件新的一般改版：補判沒判到、或沒開補判時，交給它當一般舊工作列。
    let later = || -> Result<Option<String>, StoreError> {
        Ok(reader
            .upgrades()?
            .into_iter()
            .find(|u| u.table == up.table && u.job > up.job && u.again_of.is_none())
            .map(|u| format!("後面有第 {} 版的改版（改版工作 {}），交給它", u.to, u.job)))
    };
    if let Some(by) = reader.again_by(up.job)? {
        let theirs = reader
            .upgrade_items(by)?
            .into_iter()
            .find(|i| i.target == item.target);
        if let Some(i) = &theirs
            && i.outcome == ITEM_OUTCOMES[2]
        {
            // 補判換過去之後又用 upgrade undo 換回的，照現在寫。
            if let Some(id) = i.switch_id
                && let Some(why) = reader.undone(id)?
            {
                let words = format!(
                    "改版工作 {by} 再判後換到第 {} 版，你又換回第 {} 版了（原因：{why}）",
                    up.to, item.from_version
                );
                return Ok((words, false));
            }
            return Ok((format!("改版工作 {by} 再判後換到第 {} 版", up.to), true));
        }
        if theirs.is_some() {
            return Ok((format!("改版工作 {by} 再判過，結果見它的報告"), false));
        }
        // 補判只等、只判還用列出時那份表、還沒結束的（`again_targets`）。
        if r.fingerprint != item.from_fp || finished(&r.job.status) {
            return Ok((format!("改版工作 {by} 不再判它"), false));
        }
        // 補判已經結束卻沒判它：被新改版取代（交給它），或補判被放棄。
        let theirs_done = match reader.job(by)? {
            Some(Read::Ok(x)) => finished(&x.row.job.status),
            _ => false,
        };
        if theirs_done {
            let words =
                later()?.unwrap_or_else(|| format!("改版工作 {by} 沒判它就結束了，照舊版走"));
            return Ok((words, false));
        }
        return Ok((format!("等它停下由改版工作 {by} 再判一輪"), false));
    }
    // 沒開補判：做完的不用再判（新改版也不會列它）；有新改版就交給它（它換掉的也算這種，不是你手動換）；
    // 都不是才看是不是你手動換過。
    if finished(&r.job.status) {
        return Ok(("換完時它已經結束，不用再判".to_string(), false));
    }
    if let Some(words) = later()? {
        return Ok((words, false));
    }
    if r.fingerprint != item.from_fp {
        return Ok(("換完時你已經手動換過，不用再判".to_string(), false));
    }
    Ok(("沒開補判（原因見上面），照舊版走".to_string(), false))
}

/// 報告的每一行；不是改版工作、讀不出來回 `Err(原因)`。
#[expect(
    clippy::too_many_lines,
    reason = "改版報告從頭印到尾，段落的順序就是印出來的順序"
)]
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
    let mut olds: Vec<(i64, String)> = items
        .iter()
        .map(|i| (i.from_version, i.from_fp.clone()))
        .collect();
    olds.sort();
    olds.dedup();
    let mut out = vec![head(reader, &up, &me, &items)?];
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
        // list 那格做完才有值（見 `UpgradeRow::preview`）。
        out.push(match up.preview {
            Some(_) => "沒有列出舊工作".to_string(),
            None => "還沒列出舊工作".to_string(),
        });
    }
    let seen = me.version;
    let at_look = matches!(me.job.status, Status::WaitingYou { why: Why::Gate, .. });
    let look = Look {
        at: at_look,
        seen,
        done: matches!(me.job.status, Status::Done | Status::Cancelled),
    };
    for item in &items {
        out.extend(item_lines(
            ctx,
            reader,
            &up,
            item,
            new.as_ref(),
            new_fp.as_deref(),
            look,
        )?);
    }
    let open = reader.undecided(job)?;
    if at_look && open > 0 {
        out.push(format!(
            "還有 {open} 件拿不準沒選：你自己核准的話，沒選的照舊版做完；編輯器裡的 AI 要全部選完才核得過"
        ));
    }
    // list 那格跳過的：存的狀態讀不出來，這次不判、不換，修好後下次改版再判。
    for k in &up.skipped {
        out.push(format!("  工作 {} 讀不出來，這次跳過：{}", k.job, k.raw));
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
    match me.job.status {
        Status::WaitingYou { why: Why::Gate, .. } => {
            let yours = (items.iter()).any(|i| {
                i.outcome == ITEM_OUTCOMES[0] && i.picked.is_some() && !i.picked_by_editor
            });
            out.push(format!(
                "照這樣換：{}　要 AI 重判{}：{}",
                ctx.cmd(&format!("approve {job} --seen {seen}")),
                if yours {
                    "（你自己才退得了：有你選過的）"
                } else {
                    ""
                },
                ctx.cmd(&format!("reject {job} --seen {seen} --note <你的意見>"))
            ));
        }
        Status::WaitingYou {
            why: Why::Failed { .. } | Why::Broken { .. },
            ..
        } => out.push(format!(
            "再試一次：{}",
            ctx.cmd(&format!("retry {job} --seen {seen}"))
        )),
        _ => {}
    }
    // 補判可能又停下：看完這件的人（多半是編輯器裡的 AI）要接著看它。
    if let Some(by) = reader.again_by(job)?
        && let Some(Read::Ok(x)) = reader.job(by)?
        && !matches!(x.row.job.status, Status::Done | Status::Cancelled)
    {
        out.push(format!("補判是改版工作 {by}，也要看到它走完"));
    }
    Ok(Ok(out))
}

/// 改版工作是不是停在「先看 AI 怎麼判」那關、它現在的修改次數（印 `upgrade pick` 用）、走完了沒。
#[derive(Debug, Clone, Copy)]
struct Look {
    at: bool,
    seen: i64,
    done: bool,
}

/// 一件舊工作：一行判斷或結果，後面每個手動處理的做法一行（說明：指令）。
#[expect(
    clippy::too_many_lines,
    reason = "一件舊工作在每一種判斷、每一種結果下各印什麼，合起來是一張對照"
)]
fn item_lines(
    ctx: &Ctx,
    reader: &Reader,
    up: &UpgradeRow,
    item: &ItemRow,
    new: Option<&Frozen>,
    new_fp: Option<&str>,
    look: Look,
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
    let choices = choices(item);
    let picked = item
        .picked
        .as_deref()
        .and_then(|k| choices.iter().find(|c| c.key == k));
    let picker = if item.picked_by_editor {
        "編輯器裡的 AI 選了"
    } else {
        "你選了"
    };
    let picked_words = picked.map(|c| format!("拿不準，{picker} {}）{}", c.key, c.text));
    // 選過的件「退回哪一格」從選的做法取（那件的 back_to 欄是空的）。
    let back = picked
        .and_then(|c| c.back_to.as_deref())
        .or(item.back_to.as_deref())
        .unwrap_or("");
    let judged = || match verdict {
        Some(Verdict::MoveBack) => format!("換到新版、退回 {back} 重做：{reason}"),
        Some(v) => format!("{}：{reason}", v.words()),
        None => "還沒判".to_string(),
    };
    let [listed, running, applied, kept, unsure, moved, by_hand] = ITEM_OUTCOMES;
    let o = item.outcome.as_str();
    let (again_note, again_switched) = match item.again {
        true => again_words(reader, up, item, &r)?,
        false => (String::new(), false),
    };
    let still_old = r.fingerprint == item.from_fp;
    let on_new = new_fp == Some(r.fingerprint.as_str());
    let mut cmds = Vec::new();
    let finished = matches!(r.job.status, Status::Done | Status::Cancelled);
    let undone = match item.switch_id {
        Some(id) if o == applied => reader.undone(id)?,
        _ => None,
    };
    // 核准前你按〔判定有誤，退回〕留在舊版的（網頁 B61）：核准時不換，換完記成照舊做完。
    let kept_mine = item.kept_by_you;
    if o == listed {
        head.push_str(&format!(" → {}", judged()));
        // 前面已經寫了「拿不準：理由」，這裡只補選了哪個。
        if let Some(c) = picked {
            head.push_str(&format!("；{picker} {}）{}", c.key, c.text));
        }
        if kept_mine {
            head.push_str("；你留在舊版，核准時不換");
        }
    } else if o == kept && kept_mine {
        head.push_str(&format!("：你在核准前留在舊版（AI 原本判 {}）", judged()));
    } else if o == running && item.again {
        head.push_str(&format!("：列出時 AI 正在跑，{again_note}"));
    } else if o == running && up.again_of.is_none() && !look.done {
        head.push_str("：列出時 AI 正在跑，照判斷換完之後等它停下再判一輪");
    } else if o == running {
        let why = item
            .problem
            .as_deref()
            .unwrap_or("列出時 AI 正在跑，照舊版走");
        head.push_str(&format!("：{why}"));
    } else if o == applied {
        let how = match back {
            "" => "接著走".to_string(),
            b => format!("退回 {b}"),
        };
        match &picked_words {
            Some(p) => head.push_str(&format!("：{p}；已換到第 {} 版，{how}", up.to)),
            None => head.push_str(&format!("：已換到第 {} 版，{how}（{reason}）", up.to)),
        }
        if let Some(why) = &undone {
            head.push_str(&format!(
                "；你換回第 {} 版了（原因：{why}）",
                item.from_version
            ));
        } else if on_new && !finished {
            let cmd = format!(
                "undo {} {} --seen {} --why <原因>",
                up.job, item.target, r.version
            );
            cmds.push(format!("換錯了：{}", ctx.upgrade_cmd(&cmd)));
        }
    } else if o == kept {
        match picked_words.as_ref().filter(|_| item.picked_by_editor) {
            Some(p) => head.push_str(&format!("：{p}（{reason}）")),
            None => head.push_str(&format!("：照舊做完（{reason}）")),
        }
    } else if o == unsure {
        head.push_str(&format!("：拿不準，照舊版做完（{reason}）"));
    } else if o == moved {
        let why = item.problem.as_deref().unwrap_or("判斷後動過，沒換");
        head.push_str(&format!("：{why}；AI 原本判 {}", judged()));
        if item.again {
            head.push_str(&format!("；{again_note}"));
        }
    }
    // 有結果之後那件又被換過（你在看判斷時手動換的、換過去後又換回的、後來的改版換的）：照它現在用的版本寫。
    // 用 upgrade undo 換回、而且現在用的就是換之前那份的，上面已經寫了「你換回」，不再算手動換過。
    // 補判換過去的上面已經寫了，不算手動換過。
    let changed = if o == applied {
        !on_new && !(undone.is_some() && still_old)
    } else {
        !still_old && !again_switched
    };
    if o == by_hand || (o != listed && changed) {
        let v = reader.version_of(&r.fingerprint)?.map(|(_, v)| v);
        let v = v.map_or("沒登記的版本".to_string(), |v| format!("第 {v} 版"));
        let lead = if o == by_hand { "：" } else { "；" };
        // 誰換的看最近一筆換版紀錄：後來的改版（或它的補判）換的不寫成你手動換。
        let who = match reader.last_switched_by(item.target)? {
            Some(by) => format!("改版工作 {by} 換過"),
            None => "你手動換過".to_string(),
        };
        head.push_str(&format!("{lead}{who}，現在用{v}"));
    }
    if still_old && !finished {
        let switch_cmd = |back_to: Option<&str>| {
            let back = back_to.map_or(String::new(), |b| format!(" --back-to {}", shell_word(b)));
            let cmd = format!(
                "switch {} --seen {} --to {}{back} --why <原因>",
                item.target, r.version, up.to
            );
            ctx.cmd(&cmd)
        };
        let is_unsure = o == unsure || (o == listed && verdict == Some(Verdict::Unsure));
        if o == listed && kept_mine {
            // 留在舊版的不印選做法的指令：核准時一律不換。
        } else if o == listed && is_unsure && look.at && !choices.is_empty() {
            // 停在先看那關：每個做法印選它的指令；選過的那個標出來，其他留著好改選。
            for c in &choices {
                if Some(&c.key) == item.picked.as_ref() {
                    cmds.push(format!("{}）{}：{picker}這個", c.key, c.text));
                    continue;
                }
                let cmd = format!(
                    "pick {} {} {} --seen {}",
                    up.job,
                    item.target,
                    shell_word(&c.key),
                    look.seen
                );
                cmds.push(format!("{}）{}：{}", c.key, c.text, ctx.upgrade_cmd(&cmd)));
            }
        } else if is_unsure && !choices.is_empty() {
            for c in choices {
                let line = match c.verdict {
                    Verdict::KeepOld => "不用動".to_string(),
                    _ => switch_cmd(c.back_to.as_deref()),
                };
                cmds.push(format!("{}）{}：{line}", c.key, c.text));
            }
        } else if (is_unsure
            || o == moved
            || o == running
            || (o == kept && (kept_mine || item.picked_by_editor)))
            && let Some(new) = new
        {
            // 判了兩次都做不到的拿不準沒有做法：跟動過、在跑的一樣列每個做得到的換法。
            // 你在核准前留在舊版的、編輯器裡的 AI 替你選照舊版做完的也列：要換過去照抄那一行（網頁沒有〔取消退回〕）。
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
