//! `foreman account`：列出每個訂閱帳號用了幾成、停了沒；`foreman account release <帳號>` 放開一個停著的帳號。
//!
//! 帳號是撞額度時控制程式停的（`worker/gate.rs`）：停到重算時間自己放開；額度狀態沒見過、或被拒卻沒說幾點重算的
//! 停著不放，要人看過後用 `release` 放開。放開之後下一輪就照常起 AI，同一個帳號真的還沒額度時會再撞一次、再停一次。
//! `release` 只有人能下：環境裡有 `FOREMAN_JOB`、`FOREMAN_RUN`（工人起的 AI 的環境）就不收，免得 AI 自己放開擋它的帳號。
//! 寫入一律經 `Door`：控制程式開著就走指令通道。

use crate::cmd_job::criteria::AI_ENV;
use crate::cmd_job::{self, Ctx, open_reader, report, text};
use crate::cmd_table::say;
use crate::exit;
use crate::inbox::door::Door;
use std::ffi::OsString;
use std::path::PathBuf;

pub fn main(args: &[OsString], usage: &str) -> u8 {
    let parsed = match parse(args) {
        Ok(p) => p,
        Err(why) => {
            eprintln!("{why}\n{usage}");
            return exit::BAD_INPUT;
        }
    };
    let Some(db) = cmd_job::db_path(
        parsed.db.as_deref(),
        std::env::var_os("XDG_DATA_HOME"),
        std::env::var_os("HOME"),
    ) else {
        eprintln!("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return exit::BAD_INPUT;
    };
    let ctx = Ctx {
        db,
        db_flag: parsed.db.clone(),
    };
    match parsed.release {
        None => list(&ctx),
        Some(account) => release(&ctx, &account),
    }
}

struct Parsed {
    /// `release` 後面的帳號；列出時是空的。
    release: Option<String>,
    db: Option<PathBuf>,
}

fn parse(args: &[OsString]) -> Result<Parsed, String> {
    let mut db = None;
    let mut positional = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        match text.as_str() {
            "--db" => match it.next() {
                Some(v) if !v.to_string_lossy().starts_with("--") && db.is_none() => {
                    db = Some(PathBuf::from(v))
                }
                Some(_) if db.is_some() => return Err("--db 給了兩次".to_string()),
                _ => return Err("--db 後面要接一個值".to_string()),
            },
            f if f.starts_with("--") => return Err(format!("不認得 {f}")),
            _ => positional.push(text),
        }
    }
    let release = match positional.as_slice() {
        [] => None,
        [sub, account] if sub == "release" && !account.trim().is_empty() => {
            Some(account.trim().to_string())
        }
        [sub] if sub == "release" => {
            return Err("account release 後面要接帳號（foreman account 看有哪些）".to_string());
        }
        _ => return Err("account 只認 release <帳號>".to_string()),
    };
    Ok(Parsed { release, db })
}

/// 每個帳號一行：用了幾成、幾點重算、停到幾點、多久前讀到。
fn list(ctx: &Ctx) -> u8 {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => {
            say("還沒記到任何帳號（資料檔還沒建）");
            return exit::OK;
        }
        Err(e) => return report(ctx, &e),
    };
    let all = match reader.one_read(|s| s.accounts()) {
        Ok(a) => a,
        Err(e) => return report(ctx, &e),
    };
    if all.is_empty() {
        say("還沒記到任何帳號：AI 跑過一格、Claude Code 回報過額度之後才有");
    }
    let now = cmd_job::now();
    for a in all {
        let read = match a.read_at {
            Some(at) => format!("（{}讀到）", text::ago(now, at)),
            None => String::new(),
        };
        say(&format!("{}{}{read}", a.account, text::usage_text(&a, now)));
    }
    exit::OK
}

/// 放開一個帳號。沒記過這個帳號算打錯（結束碼 2）；記過但沒停著照樣成功、說一聲。
fn release(ctx: &Ctx, account: &str) -> u8 {
    if let Some(name) = AI_ENV.iter().find(|n| std::env::var_os(n).is_some()) {
        eprintln!(
            "不收：環境裡有 {name}，這是工人起的 AI 的環境；放開帳號只准人下，請你自己在終端機下這個指令"
        );
        return exit::BAD_INPUT;
    }
    let known = match open_reader(&ctx.db) {
        Ok(Some(r)) => match r.one_read(|s| s.accounts()) {
            Ok(all) => all.into_iter().any(|a| a.account == account),
            Err(e) => return report(ctx, &e),
        },
        Ok(None) => false,
        Err(e) => return report(ctx, &e),
    };
    if !known {
        eprintln!("沒記過帳號 {account}：foreman account 看有哪些");
        return exit::BAD_INPUT;
    }
    let door = match Door::open(&ctx.db, cmd_job::clock()) {
        Ok(d) => d,
        Err(e) => return report(ctx, &e),
    };
    match door.release_account(account) {
        Ok(true) => {
            say(&format!(
                "放開了帳號 {account}：控制程式下一輪就照常叫 AI（真的還沒額度會再停一次）"
            ));
            exit::OK
        }
        Ok(false) => {
            say(&format!("帳號 {account} 本來就沒停著"));
            exit::OK
        }
        Err(e) => report(ctx, &e),
    }
}
