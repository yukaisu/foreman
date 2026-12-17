//! `foreman project set|list`：告訴控制程式你的 repo 在哪（每個專案做一次）。開工作時寫的專案只是一個名字，
//! 走到開資料夾那一格才照這裡登記的找 repo；沒登記就停下，原因寫要下的指令。
//!
//! `set` 沒給的從 repo 讀：主分支看 `origin/HEAD`，讀不到就要求給 `--branch`；遠端看 origin 的網址（`--local` 表示不用遠端）。
//! 查：路徑是 repo 最上層、主分支在、檢查腳本在。錯一次印完，結束碼 2。
//! 只有人能下：環境裡有 `FOREMAN_JOB`、`FOREMAN_RUN`（工人起的 AI 的環境）就不收，免得 AI 把工作指到別的 repo。
//! 寫入一律經 `Door`：控制程式開著就走指令通道。

use crate::cmd_job::criteria::AI_ENV;
use crate::cmd_job::{self, Ctx, open_reader, report};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::store::Project;
use crate::workspace::git::Git;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub fn main(args: &[OsString], usage: &str) -> u8 {
    let parsed = match parse(args) {
        Ok(p) => p,
        Err(all) => {
            eprintln!("{}\n{usage}", all.join("\n"));
            return 2;
        }
    };
    let Some(db) = cmd_job::db_path(
        parsed.db.as_deref(),
        std::env::var_os("XDG_DATA_HOME"),
        std::env::var_os("HOME"),
    ) else {
        eprintln!("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME");
        return 2;
    };
    let ctx = Ctx {
        db,
        db_flag: parsed.db.clone(),
    };
    match parsed.sub {
        Sub::List => list(&ctx),
        Sub::Set(set) => {
            if let Some(name) = AI_ENV.iter().find(|n| std::env::var_os(n).is_some()) {
                eprintln!(
                    "不收：環境裡有 {name}，這是工人起的 AI 的環境；登記專案只准人下，請你自己在終端機下這個指令"
                );
                return 2;
            }
            let project = match check(set) {
                Ok(p) => p,
                Err(all) => {
                    eprintln!("{}", all.join("\n"));
                    return 2;
                }
            };
            // 新機器第一個指令常是登記專案：資料檔的資料夾還不在就先建（跟 `job new` 一樣）。
            if let Some(parent) = ctx.db.parent().filter(|p| !p.as_os_str().is_empty())
                && let Err(e) = std::fs::create_dir_all(parent)
            {
                eprintln!("建不了放資料檔的資料夾 {}：{e}", parent.display());
                return 2;
            }
            let door = match Door::open(&ctx.db, cmd_job::clock()) {
                Ok(d) => d,
                Err(e) => return report(&ctx, &e),
            };
            if let Err(e) = door.set_project(project.clone()) {
                return report(&ctx, &e);
            }
            let remote = project.remote.as_deref().unwrap_or("沒有（只用本機）");
            say(&format!(
                "登記好了：{}　repo {}，主分支 {}，遠端 {remote}",
                project.name, project.path, project.branch
            ));
            if let Some(c) = &project.checks {
                say(&format!("檢查腳本：{c}"));
            }
            0
        }
    }
}

enum Sub {
    Set(Set),
    List,
}

struct Set {
    name: String,
    path: PathBuf,
    branch: Option<String>,
    /// `None`：沒說，從 repo 讀；`Some(None)`：`--local`；`Some(Some(網址))`：`--remote`。
    remote: Option<Option<String>>,
    checks: Option<String>,
}

struct Parsed {
    sub: Sub,
    db: Option<PathBuf>,
}

fn parse(args: &[OsString]) -> Result<Parsed, Vec<String>> {
    let sub = args.first().map(|a| a.to_string_lossy().into_owned());
    let mut errors = Vec::new();
    let mut flags: Vec<(String, Option<OsString>)> = Vec::new();
    let mut positional = Vec::new();
    let mut it = args.iter().skip(1);
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        match text.as_str() {
            "--local" => flags.push((text, None)),
            "--db" | "--path" | "--branch" | "--remote" | "--checks" => match it.next() {
                Some(v) if !v.to_string_lossy().starts_with("--") => {
                    flags.push((text, Some(v.clone())))
                }
                _ => errors.push(format!("{text} 後面要接一個值")),
            },
            f if f.starts_with("--") => errors.push(format!("不認得 {f}")),
            _ => positional.push(text),
        }
    }
    let mut take = |flag: &str| -> Option<OsString> {
        let found: Vec<OsString> = (flags.iter())
            .filter(|(f, _)| f == flag)
            .filter_map(|(_, v)| v.clone())
            .collect();
        if found.len() > 1 {
            errors.push(format!("{flag} 給了兩次"));
        }
        found.into_iter().next()
    };
    let db = take("--db").map(PathBuf::from);
    let path = take("--path");
    let branch = take("--branch").map(|b| b.to_string_lossy().into_owned());
    let remote = take("--remote").map(|r| r.to_string_lossy().into_owned());
    let checks = take("--checks").map(|c| c.to_string_lossy().into_owned());
    let local = flags.iter().any(|(f, _)| f == "--local");
    let sub = match sub.as_deref() {
        Some("list") => {
            if path.is_some() || branch.is_some() || remote.is_some() || checks.is_some() || local {
                errors.push("project list 只收 --db".to_string());
            }
            if !positional.is_empty() {
                errors.push("project list 後面不接名字".to_string());
            }
            Sub::List
        }
        Some("set") => {
            let name = match positional.as_slice() {
                [one] if !one.trim().is_empty() => one.trim().to_string(),
                [] => {
                    errors.push("project set 後面要接專案名".to_string());
                    String::new()
                }
                _ => {
                    errors.push("project set 只收一個專案名".to_string());
                    String::new()
                }
            };
            if path.is_none() {
                errors.push("project set 要給 --path <repo 的資料夾>".to_string());
            }
            if local && remote.is_some() {
                errors.push("--remote 與 --local 只能給一個".to_string());
            }
            Sub::Set(Set {
                name,
                path: path.map(PathBuf::from).unwrap_or_default(),
                branch,
                remote: if local { Some(None) } else { remote.map(Some) },
                checks,
            })
        }
        _ => {
            errors.push("project 後面要接 set 或 list".to_string());
            Sub::List
        }
    };
    if errors.is_empty() {
        Ok(Parsed { sub, db })
    } else {
        Err(errors)
    }
}

/// 查登記的內容，沒給的從 repo 讀。錯一次全列。
fn check(set: Set) -> Result<Project, Vec<String>> {
    let mut errors = Vec::new();
    let path = match set.path.canonicalize() {
        Ok(p) => p,
        Err(e) => {
            return Err(vec![format!("找不到 {}：{e}", set.path.display())]);
        }
    };
    let top = Git::user(&path)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()
        .filter(|o| o.code == 0)
        .map(|o| PathBuf::from(o.line()));
    match &top {
        None => errors.push(format!("{} 不是 git repo", path.display())),
        Some(t) if t != &path => errors.push(format!(
            "{} 不是 repo 的最上層，最上層是 {}",
            path.display(),
            t.display()
        )),
        Some(_) => {}
    }
    let Some(text) = path.to_str().map(str::to_string) else {
        return Err(vec![format!("路徑不是 UTF-8：{}", path.display())]);
    };
    let origin = read(&path, &["config", "--get", "remote.origin.url"]);
    let remote = match set.remote {
        Some(r) => r,
        None => origin.clone(),
    };
    // 空的、`-` 開頭的網址之後開資料夾才會在 git 失敗（`-` 開頭的還會被 git 當成選項），登記時就擋。
    if let Some(r) = &remote
        && (r.trim().is_empty() || r.starts_with('-'))
    {
        errors.push(format!("遠端網址「{r}」不能是空的、也不能用 - 開頭"));
    }
    let branch = match set.branch {
        Some(b) => Some(b),
        None => read(
            &path,
            &["symbolic-ref", "-q", "--short", "refs/remotes/origin/HEAD"],
        )
        .and_then(|r| r.strip_prefix("origin/").map(str::to_string)),
    };
    match &branch {
        None => errors.push("讀不到主分支（origin/HEAD 沒設）：加 --branch <主分支>".to_string()),
        Some(b) if top.is_some() => {
            let local = read(
                &path,
                &["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")],
            );
            let tracked = read(
                &path,
                &[
                    "rev-parse",
                    "--verify",
                    "-q",
                    &format!("refs/remotes/origin/{b}"),
                ],
            );
            if local.is_none() && tracked.is_none() {
                errors.push(format!("repo 裡沒有分支 {b}"));
            }
        }
        Some(_) => {}
    }
    if let Some(c) = &set.checks
        && !is_inside_file(&path, c)
    {
        errors.push(format!("檢查腳本 {c} 不在 repo 裡（路徑相對於 repo）"));
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(Project {
        name: set.name,
        path: text,
        remote,
        branch: branch.unwrap_or_default(),
        checks: set.checks,
    })
}

/// 讀一行；讀不到、空的回 `None`。
fn read(repo: &Path, args: &[&str]) -> Option<String> {
    Git::user(repo)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.code == 0)
        .map(|o| o.line())
        .filter(|l| !l.is_empty())
}

/// `rel` 是 repo 裡的一般檔（不能跑出 repo 外面）。
fn is_inside_file(repo: &Path, rel: &str) -> bool {
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return false;
    }
    match repo.join(rel_path).canonicalize() {
        Ok(full) => full.starts_with(repo) && full.is_file(),
        Err(_) => false,
    }
}

fn list(ctx: &Ctx) -> u8 {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => {
            say("還沒登記任何專案（資料檔還沒建）");
            return 0;
        }
        Err(e) => return report(ctx, &e),
    };
    let all = match reader.projects() {
        Ok(a) => a,
        Err(e) => return report(ctx, &e),
    };
    if all.is_empty() {
        say("還沒登記任何專案");
    }
    for p in all {
        let remote = p.remote.as_deref().unwrap_or("沒有（只用本機）");
        let checks = p.checks.as_deref().unwrap_or("步驟表那份");
        say(&format!(
            "{}　repo {}，主分支 {}，遠端 {remote}，檢查腳本 {checks}",
            p.name, p.path, p.branch
        ));
    }
    0
}
