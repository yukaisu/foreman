//! `foreman table publish／drop-trial／list`：把步驟表的一版登記進資料檔，新工作用哪一版照登記決定。
//!
//! - `publish <檔案> --why <原因> [--trial]`：讀檔、凍結，交給寫入那一層照規則改現行版或試用版
//!   （規則只寫在 `writer.rs` 的 `publish_table`）。
//! - `drop-trial <表名> --why <原因>`：取消試用版；已經用試用版開的工作照它的版本走完。
//! - `list`：每個發布過的表名，現行版、試用版與各自還沒結束的件數。只讀，不搶鎖。
//!
//! 寫入一律經 `Door`：控制程式開著就走指令通道，沒開就自己開寫入那一支。
//! 結束碼跟 `job` 那幾個指令同一份（`cmd_job::code`）：0 照做或沒變、1 沒照做（表不合格、規則不收）、
//! 2 參數打錯或檔讀不到、3 有人在寫、4 送出後沒等到回覆。

use crate::cmd_job::{self, Ctx, open_reader, report};
use crate::cmd_table::{print_problems, read_under, say};
use crate::inbox::door::Door;
use crate::store::{By, DropTrial, Publish, PublishOutcome, TableRow, TableVersion, Words};
use foreman_core::snapshot;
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
        Sub::DropTrial { name, why } => drop_trial(&ctx, name, why),
        Sub::List => list(&ctx),
    }
}

enum Sub {
    Publish {
        file: PathBuf,
        why: Words,
        trial: bool,
    },
    DropTrial {
        name: String,
        why: Words,
    },
    List,
}

struct Parsed {
    cmd: Sub,
    db: Option<PathBuf>,
}

fn parse(args: &[OsString]) -> Result<Parsed, String> {
    let sub = args
        .first()
        .map(|a| a.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (mut db, mut why, mut trial) = (None, None, false);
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
    let cmd = match sub.as_str() {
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
    if let Some(parent) = ctx.db.parent().filter(|p| !p.as_os_str().is_empty())
        && let Err(e) = std::fs::create_dir_all(parent)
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
        } => format!(
            "發布了：{name} 表第 {v} 版{shape}，現在是現行版（原本是第 {old} 版）；還沒結束的舊工作照它們開工時的版本走"
        ),
        PublishOutcome::Promoted { .. } => format!(
            "發布了：{name} 表第 {v} 版，從試用版轉成現行版；還沒結束的舊工作照它們開工時的版本走"
        ),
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
    0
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
