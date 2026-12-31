//! `foreman table publish／drop-trial／list`：把步驟表的一版登記進資料檔，新工作用哪一版照登記決定。
//!
//! - `publish <檔案> --why <原因> [--trial]`：讀檔、凍結，交給寫入那一層照規則改現行版或試用版
//!   （規則只寫在 `writer.rs` 的 `publish_table`）。
//! - `publish --shipped <表名>… --why <原因> [--trial]`：同上，內容拿這支程式自己附的那份（`shipped.rs`），不讀檔；
//!   照給的順序一份一份發布，一份沒成就停，前面已經發布的不退。
//! - `drop-trial <表名> --why <原因>`：取消試用版；已經用試用版開的工作照它的版本走完。
//! - `list`：每個發布過的表名，現行版、試用版與各自還沒結束的件數。只讀，不搶鎖。
//! - `diff <表名> <舊版號> <新版號>`：兩版逐格差在哪，與每件還沒結束、用舊版的工作照新版接著走會怎樣、
//!   做不做得到（規則在 `foreman_core::switch`）。只讀，不搶鎖。
//!
//! 寫入一律經 `Door`：控制程式開著就走指令通道，沒開就自己開寫入那一支。
//! 結束碼跟 `job` 那幾個指令同一份（`cmd_job::code`）：0 照做或沒變、1 沒照做（表不合格、規則不收）、
//! 2 參數打錯或檔讀不到、3 有人在寫、4 送出後沒等到回覆。

use crate::cmd_job::text::{self, Steps};
use crate::cmd_job::{self, Ctx, open_reader, report};
use crate::cmd_table::{print_problems, read_under, say};
use crate::inbox::door::Door;
use crate::shipped;
use crate::store::{
    By, DropTrial, NoUpgrade, Publish, PublishOutcome, Read, StoreError, TableRow, TableVersion,
    UpgradeOpening, Words,
};
use crate::who::{self, Asker};
use foreman_core::snapshot::{self, Frozen, Snapshot};
use foreman_core::switch::{self, How, Mark};
use foreman_core::table;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// `args` 是 `table` 後面的參數（第一個是 publish、drop-trial 或 list）。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let parsed = match parse(args) {
        Ok(p) => p,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return 2;
        }
    };
    let home = std::env::var_os("HOME");
    let Some(db) = cmd_job::db_path(
        parsed.db.as_deref(),
        std::env::var_os("XDG_DATA_HOME"),
        home,
    ) else {
        eprintln!("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return 2;
    };
    let ctx = Ctx {
        db,
        db_flag: parsed.db,
    };
    match parsed.cmd {
        Sub::Publish { file, why, trial } => publish(&ctx, &file, why, trial),
        Sub::PublishShipped { names, why, trial } => publish_shipped(&ctx, &names, &why, trial),
        Sub::DropTrial { name, why } => drop_trial(&ctx, name, why),
        Sub::List => list(&ctx),
        Sub::Diff { name, old, new } => diff(&ctx, &name, old, new),
    }
}

enum Sub {
    Publish {
        file: PathBuf,
        why: Words,
        trial: bool,
    },
    PublishShipped {
        names: Vec<String>,
        why: Words,
        trial: bool,
    },
    DropTrial {
        name: String,
        why: Words,
    },
    List,
    Diff {
        name: String,
        old: i64,
        new: i64,
    },
}

struct Parsed {
    cmd: Sub,
    db: Option<PathBuf>,
}

#[expect(
    clippy::too_many_lines,
    reason = "每個子指令收哪些旗標寫在一起，才看得出哪個旗標給錯了子指令"
)]
fn parse(args: &[OsString]) -> Result<Parsed, String> {
    let sub = args
        .first()
        .map(|a| a.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (mut db, mut why, mut trial, mut from_program) = (None, None, false, false);
    let mut positional: Vec<OsString> = Vec::new();
    let mut it = args.iter().skip(1);
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy();
        let mut value = |flag: &str, slot: &mut Option<OsString>| match it.next() {
            Some(v) if v.to_string_lossy().starts_with("--") => {
                Err(format!("{flag} 後面要接一個值"))
            }
            Some(_) if slot.is_some() => Err(format!("{flag} 給了兩次")),
            Some(v) => {
                *slot = Some(v.clone());
                Ok(())
            }
            None => Err(format!("{flag} 後面要接一個值")),
        };
        match text.as_ref() {
            "--db" => value("--db", &mut db)?,
            "--why" => value("--why", &mut why)?,
            "--trial" if trial => return Err("--trial 給了兩次".to_string()),
            "--trial" => trial = true,
            "--shipped" if from_program => return Err("--shipped 給了兩次".to_string()),
            "--shipped" => from_program = true,
            flag if flag.starts_with("--") => return Err(format!("不認得 {flag}")),
            _ => positional.push(arg.clone()),
        }
    }
    let takes_why = matches!(sub.as_str(), "publish" | "drop-trial");
    if why.is_some() && !takes_why {
        return Err(format!("table {sub} 不收 --why"));
    }
    if trial && sub != "publish" {
        return Err(format!("table {sub} 不收 --trial"));
    }
    if from_program && sub != "publish" {
        return Err(format!("table {sub} 不收 --shipped"));
    }
    let why = || -> Result<Words, String> {
        let raw = why
            .clone()
            .ok_or(format!("table {sub} 要給 --why <為什麼改>"))?;
        Words::new(&raw.to_string_lossy()).ok_or("--why 不能是空白".to_string())
    };
    let one = |what: &str| -> Result<OsString, String> {
        match positional.as_slice() {
            [one] => Ok(one.clone()),
            [] => Err(format!("table {sub} 後面要接{what}")),
            more => Err(format!(
                "table {sub} 只收一個{what}，收到 {} 個",
                more.len()
            )),
        }
    };
    let names = || -> Result<Vec<String>, String> {
        let known = shipped::names();
        let have = known.join("、");
        if positional.is_empty() {
            return Err(format!("--shipped 後面要接表名，這支程式附的有：{have}"));
        }
        let given = positional.iter().map(|a| a.to_string_lossy());
        given
            .map(|n| match known.contains(&n.as_ref()) {
                true => Ok(n.into_owned()),
                false => Err(format!("這支程式沒有附「{n}」這份步驟表，有的是：{have}")),
            })
            .collect()
    };
    let cmd = match sub.as_str() {
        "publish" if from_program => Sub::PublishShipped {
            names: names()?,
            why: why()?,
            trial,
        },
        "publish" => Sub::Publish {
            file: PathBuf::from(one("步驟表檔的路徑")?),
            why: why()?,
            trial,
        },
        "drop-trial" => {
            let name = one("表名")?.to_string_lossy().into_owned();
            if name.is_empty() || !table::is_name(&name) {
                return Err(format!(
                    "drop-trial 後面要接表名（小寫英文、數字與 -），收到「{name}」"
                ));
            }
            Sub::DropTrial { name, why: why()? }
        }
        "list" => {
            if let Some(extra) = positional.first() {
                return Err(format!(
                    "table list 不收參數，收到「{}」",
                    extra.to_string_lossy()
                ));
            }
            Sub::List
        }
        "diff" => {
            let words: Vec<String> = positional
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            let [name, old, new] = words.as_slice() else {
                return Err(format!(
                    "table diff 後面要接 <表名> <舊版號> <新版號>，收到 {} 個",
                    words.len()
                ));
            };
            let number = |w: &str| {
                w.parse::<i64>()
                    .ok()
                    .filter(|n| *n >= 1)
                    .ok_or(format!("版號要是 1 以上的整數，收到「{w}」"))
            };
            Sub::Diff {
                name: name.clone(),
                old: number(old)?,
                new: number(new)?,
            }
        }
        other => return Err(format!("table 底下沒有「{other}」這個指令")),
    };
    Ok(Parsed {
        cmd,
        db: db.map(PathBuf::from),
    })
}

fn publish(ctx: &Ctx, file: &Path, why: Words, trial: bool) -> u8 {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("讀不到 {}：{e}", file.display());
            return 2;
        }
    };
    let dir = file.parent().unwrap_or(Path::new(""));
    let (snapshot, frozen) = match snapshot::freeze(&text, &|rel| read_under(dir, rel)) {
        Ok(pair) => pair,
        Err(problems) => {
            print_problems(&problems);
            return 1;
        }
    };
    publish_frozen(ctx, snapshot, &frozen, why, trial)
}

/// 發布這支程式附的那幾份。一份沒成就停，回那份的結束碼。
fn publish_shipped(ctx: &Ctx, names: &[String], why: &Words, trial: bool) -> u8 {
    for name in names {
        let code = match shipped::freeze_one(name) {
            Ok((snapshot, frozen)) => publish_frozen(ctx, snapshot, &frozen, why.clone(), trial),
            Err(problems) => {
                print_problems(&problems);
                1
            }
        };
        if code != 0 {
            return code;
        }
    }
    0
}

/// 把凍結好的一份交出去登記，印結果。
fn publish_frozen(ctx: &Ctx, snapshot: Snapshot, frozen: &Frozen, why: Words, trial: bool) -> u8 {
    if let Some(parent) = ctx.db.parent().filter(|p| !p.as_os_str().is_empty())
        && let Err(e) = crate::store::private::make_dir(parent)
    {
        eprintln!("建不了放資料檔的資料夾 {}：{e}", parent.display());
        return 2;
    }
    let door = match Door::open(&ctx.db, cmd_job::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    let p = match door.publish_table(
        Publish {
            snapshot,
            trial,
            why,
        },
        By::Cli,
    ) {
        Ok(p) => p,
        Err(e) => return report(ctx, &e),
    };
    let (name, v) = (&p.name, p.version);
    let shape = format!(
        "（格式 {}，{} 格）",
        frozen.table.format,
        frozen.table.steps.len()
    );
    let line = match p.outcome {
        PublishOutcome::Current { replaced: None } => {
            format!("發布了：{name} 表第 {v} 版{shape}，現在是現行版")
        }
        PublishOutcome::Current {
            replaced: Some(old),
        } => format!("發布了：{name} 表第 {v} 版{shape}，現在是現行版（原本是第 {old} 版）"),
        PublishOutcome::Promoted { .. } => {
            format!("發布了：{name} 表第 {v} 版，從試用版轉成現行版")
        }
        PublishOutcome::Trial { current, replaced } => {
            let over = replaced
                .map(|r| format!("（蓋掉原本的試用版表第 {r} 版）"))
                .unwrap_or_default();
            format!(
                "發布了：{name} 表第 {v} 版{shape}，現在是試用版{over}；新工作照舊用第 {current} 版，開工作加 --trial 才用第 {v} 版"
            )
        }
        PublishOutcome::SameAsCurrent => {
            format!("沒有變：這份跟 {name} 的現行版（表第 {v} 版）一樣，沒有多記一版")
        }
        PublishOutcome::SameAsTrial { .. } => {
            format!("沒有變：這份跟 {name} 的試用版（表第 {v} 版）一樣，沒有多記一版")
        }
    };
    say(&line);
    // 第一次發布沒有舊版，不提改版工作。
    let first = matches!(p.outcome, PublishOutcome::Current { replaced: None });
    if let Some(more) = upgrade_line(ctx, &p.upgrade).filter(|_| !first) {
        say(&more);
    }
    0
}

/// 發布後第二行：開了改版工作幾號、幾件、停下時誰來看；或沒開的原因。沒換現行版、發的是改版用的表、沒有舊工作不印。
fn upgrade_line(ctx: &Ctx, u: &UpgradeOpening) -> Option<String> {
    let db = ctx.db_flag.as_ref().map_or(String::new(), |p| {
        format!(" --db {}", cmd_job::shell_word(&p.to_string_lossy()))
    });
    let old_jobs = |old: i64| format!("用舊版、還沒結束的工作 {old} 件");
    Some(match u {
        UpgradeOpening::Opened { job, old } => {
            // 發布的是編輯器裡的 AI 時，這行就是交代它接著看完（README「步驟表改版」）。
            let look = match who::me() {
                Asker::EditorAi { .. } => "編輯器裡的 AI 用這行看、替你選、核准",
                Asker::Person | Asker::JobAi { .. } => "叫編輯器裡的 AI 看這行，或在首頁自己選",
            };
            format!(
                "{}：開了改版工作 {job}，AI 會逐件判斷怎麼換，換完通知你；有拿不準的會停下，{look}：foreman upgrade show {job}{db}",
                old_jobs(*old)
            )
        }
        UpgradeOpening::Skipped { why } => match why {
            NoUpgrade::NotCurrent | NoUpgrade::IsUpgrade => return None,
            NoUpgrade::NoOld => "沒有用舊版、還沒結束的工作，不用開改版工作".to_string(),
            NoUpgrade::NoUpgradeTable { old } => format!(
                "{}，照舊版走；沒開改版工作：改版用的表還沒發布過，先 {} table publish --shipped upgrade --why <原因>{db}，之後發布新版才會開",
                old_jobs(*old),
                // 內容來自跑這行的那一支：只寫 `foreman` 的話，測試環境會用到正式版那支。
                cmd_job::shell_word(&cmd_job::discuss::exe())
            ),
            NoUpgrade::BadUpgradeTable { old, detail } => format!(
                "{}，照舊版走；沒開改版工作：改版用的表開不成工作：{detail}",
                old_jobs(*old)
            ),
        },
    })
}

fn drop_trial(ctx: &Ctx, name: String, why: Words) -> u8 {
    if !ctx.db.exists() {
        say(&format!("沒有照做：{name} 沒有試用版（資料檔還沒建）"));
        return 1;
    }
    let door = match Door::open(&ctx.db, cmd_job::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    match door.drop_trial(DropTrial { name, why }, By::Cli) {
        Ok(d) => {
            say(&format!(
                "取消了：{} 的試用版表第 {} 版；新工作用現行版表第 {} 版，已經用試用版開的照它的版本走完",
                d.name, d.dropped, d.current
            ));
            0
        }
        Err(e) => report(ctx, &e),
    }
}

fn list(ctx: &Ctx) -> u8 {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => {
            say("還沒有發布過的步驟表（資料檔還沒建）");
            return 0;
        }
        Err(e) => return report(ctx, &e),
    };
    let rows = match reader.tables() {
        Ok(rows) => rows,
        Err(e) => return report(ctx, &e),
    };
    if rows.is_empty() {
        say("還沒有發布過的步驟表");
        return 0;
    }
    let width = rows.iter().map(|r| r.name.len()).max().unwrap_or(0);
    for row in &rows {
        say(&list_line(row, width));
    }
    0
}

/// 「demo-gates  現行版 表第 1 版（格式 1）還沒結束 100 件 · 試用版 表第 2 版（格式 2）還沒結束 5 件」。
fn list_line(row: &TableRow, width: usize) -> String {
    let one = |role: &str, v: &TableVersion| {
        let format = v
            .format
            .map_or("讀不回來".to_string(), |f| format!("格式 {f}"));
        format!(
            "{role} 表第 {} 版（{format}）還沒結束 {} 件",
            v.version, v.open_jobs
        )
    };
    let mut parts = vec![one("現行版", &row.current)];
    parts.extend(row.trial.as_ref().map(|t| one("試用版", t)));
    format!("{:<width$}  {}", row.name, parts.join(" · "))
}

/// 兩版差在哪、影響哪幾件。只讀；照新版接著走只算不寫。
fn diff(ctx: &Ctx, name: &str, old: i64, new: i64) -> u8 {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => {
            say(&format!("沒有 {name} 表（資料檔還沒建）"));
            return 1;
        }
        Err(e) => return report(ctx, &e),
    };
    let load = |v: i64| -> Result<Option<(String, Frozen)>, StoreError> {
        let Some(fp) = reader.fingerprint_of(name, v)? else {
            return Ok(None);
        };
        let frozen = reader.frozen(&fp)?;
        Ok(Some((fp, frozen)))
    };
    let (from, to) = match (load(old), load(new)) {
        (Ok(Some(a)), Ok(Some(b))) => (a, b),
        (Err(e), _) | (_, Err(e)) => return report(ctx, &e),
        (Ok(a), Ok(_)) => {
            let missing = if a.is_none() { old } else { new };
            say(&format!(
                "{name} 表沒有登記第 {missing} 版（table list 看有哪幾版）"
            ));
            return 1;
        }
    };
    let d = switch::diff(&from.1, &to.1);
    say(&format!(
        "{name} 表第 {old} 版 → 第 {new} 版：{}",
        summary(&d)
    ));
    let jobs = match reader.unfinished_on(&from.0) {
        Ok(j) => j,
        Err(e) => return report(ctx, &e),
    };
    say(&format!(
        "還沒結束、用第 {old} 版的工作 {} 件：",
        jobs.len()
    ));
    for read in &jobs {
        say(&format!("  {}", job_line(read, &from.1, &to.1, &d)));
    }
    match reader.unregistered(name) {
        Ok(0) => {}
        Ok(n) => say(&format!(
            "另有 {n} 件用的是發布之前的 {name} 表（沒有版號），也能用 job switch 換到登記的版本"
        )),
        Err(e) => return report(ctx, &e),
    }
    0
}

/// 「mockup 新加，其他三格沒改」。
pub(crate) fn summary(d: &switch::Diff) -> String {
    let names = |list: &[(String, Mark)], want: &[Mark]| -> Vec<String> {
        let hit = list.iter().filter(|(_, m)| want.contains(m));
        hit.map(|(n, _)| n.clone()).collect()
    };
    let mut parts = Vec::new();
    for (list, want, word) in [
        (&d.old, Mark::Changed, "改了"),
        (&d.new, Mark::Added, "新加"),
        (&d.old, Mark::Removed, "拿掉"),
    ] {
        let hit = names(list, &[want]);
        if !hit.is_empty() {
            parts.push(format!("{} {word}", hit.join("、")));
        }
    }
    let same = names(&d.old, &[Mark::Same]).len();
    if same > 0 && !parts.is_empty() {
        parts.push(format!("其他 {same} 格沒改"));
    }
    if parts.is_empty() {
        parts.push("每一格都沒改".to_string());
    }
    let kept = [Mark::Same, Mark::Changed];
    if names(&d.old, &kept) != names(&d.new, &kept) {
        parts.push("順序也換了".to_string());
    }
    parts.join("，")
}

/// 一件舊工作：停在哪、跟改動的關係、照新版接著走可不可以。
fn job_line(read: &Read, old: &Frozen, new: &Frozen, d: &switch::Diff) -> String {
    let r = match read {
        Read::Ok(r) => r,
        Read::Unreadable(u) => return format!("工作 {} 讀不出來：{}", u.id, u.error),
    };
    let job = &r.row.job;
    let steps = Steps::new(Some(&old.table));
    let head = format!(
        "工作 {}「{}」{}",
        r.row.id,
        r.row.title,
        text::status(&job.status, &steps)
    );
    let p = switch::position(job, &old.table, &new.table, d);
    let mut notes = Vec::new();
    if let Some(at) = &p.at {
        let gone = d.old.iter().any(|(n, m)| n == at && *m == Mark::Removed);
        if gone {
            notes.push("它停的那格新版拿掉了".to_string());
        } else if p.at_changed {
            notes.push("它停的那格改了".to_string());
        }
    }
    if !p.changed_before.is_empty() {
        notes.push(format!("走過的 {} 改了", p.changed_before.join("、")));
    }
    if !p.skipped.is_empty() {
        notes.push(format!(
            "照新版接著走會跳過 {}（排在它前面、它沒走過）",
            p.skipped.join("、")
        ));
    }
    if !p.repeated.is_empty() {
        notes.push(format!(
            "會再走一次 {}（走過了、新版排在它後面）",
            p.repeated.join("、")
        ));
    }
    if notes.is_empty() {
        notes.push(if p.after.is_empty() {
            "跟它有關的格子都沒改".to_string()
        } else {
            "改動都在它後面".to_string()
        });
    }
    let verdict = match switch::plan(job, old, new, &How::MoveOn) {
        Ok(_) => "可以".to_string(),
        Err(problems) => {
            let why: Vec<String> = problems.iter().map(ToString::to_string).collect();
            format!("不行（{}）", why.join("；"))
        }
    };
    format!("{head}；{}　照新版接著走：{verdict}", notes.join("；"))
}
