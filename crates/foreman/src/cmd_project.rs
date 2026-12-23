//! `foreman project set|list`：告訴控制程式你的 repo 在哪（每個專案做一次）。開工作時寫的專案只是一個名字，
//! 走到開資料夾那一格才照這裡登記的找 repo；沒登記就停下，原因寫要下的指令。
//!
//! `set` 沒給的從 repo 讀：主分支看 `origin/HEAD`，讀不到就要求給 `--branch`；遠端看 origin 的網址（`--local` 表示不用遠端）。
//! 檢查腳本與「改了哪裡先跑哪種」（`--pick`）不一樣：沒給就沿用上次登記的，要清掉寫 `--no-checks`、`--no-pick`；
//! 專案換了位置就不沿用，另印一句。沒給就清空的話，補一樣會默默掉另一樣。
//! 查：路徑是 repo 最上層、主分支在、檢查腳本在。錯一次印完，結束碼 2。
//! 工作裡的 AI 下的不收（`Door` 先認是誰下的，見 `who`），免得 AI 把工作指到別的 repo；你本人、編輯器裡的 AI 收。
//! 寫入一律經 `Door`：控制程式開著就走指令通道。

use crate::cmd_job::{self, Ctx, open_reader, report};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::store::{Project, ProjectPick};
use crate::workspace::git::Git;
use foreman_core::table::{is_name, is_repo_path};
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
            let (keep_checks, keep_pick) = (set.checks.is_none(), set.pick.is_none());
            let mut project = match check(set) {
                Ok(p) => p,
                Err(all) => {
                    eprintln!("{}", all.join("\n"));
                    return 2;
                }
            };
            // 新機器第一個指令常是登記專案：資料檔的資料夾還不在就先建（跟 `job new` 一樣）。
            if let Some(parent) = ctx.db.parent().filter(|p| !p.as_os_str().is_empty())
                && let Err(e) = crate::store::private::make_dir(parent)
            {
                eprintln!("建不了放資料檔的資料夾 {}：{e}", parent.display());
                return 2;
            }
            let door = match Door::open(&ctx.db, cmd_job::clock()) {
                Ok(d) => d,
                Err(e) => return report(&ctx, &e),
            };
            // 拿到寫入權之後才讀舊的：資料檔是舊版時，上面那一步才把它升上來。
            let old = match open_reader(&ctx.db).and_then(|r| match r {
                Some(r) => r.project(&project.name),
                None => Ok(None),
            }) {
                Ok(old) => old,
                Err(e) => return report(&ctx, &e),
            };
            let moved = match old {
                Some(old) if old.path == project.path => {
                    if keep_checks {
                        project.checks = old.checks;
                    }
                    if keep_pick {
                        project.pick = old.pick;
                    }
                    false
                }
                Some(old) => {
                    (keep_checks && old.checks.is_some()) || (keep_pick && old.pick.is_some())
                }
                None => false,
            };
            // 沿用的那支可能已經從 repo 拿掉了：跟新給的一樣要在。
            if let Some(why) = no_script(&project) {
                eprintln!("{why}");
                return 2;
            }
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
            if let Some(picks) = &project.pick {
                say(&format!("改了哪裡先跑哪種：{}", picks_text(picks)));
            }
            if moved {
                say(
                    "專案換了位置，上次登記的檢查腳本與先跑哪種沒有沿用；要用就加 --checks、--pick 再登記一次",
                );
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
    /// `None`：沒說，沿用上次的；`Some(None)`：`--no-checks`；`Some(Some(腳本))`：`--checks`。
    checks: Option<Option<String>>,
    /// 同上，`--no-pick` 與 `--pick`（可以給好幾次）。
    pick: Option<Option<Vec<ProjectPick>>>,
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
            "--local" | "--no-checks" | "--no-pick" => flags.push((text, None)),
            "--db" | "--path" | "--branch" | "--remote" | "--checks" | "--pick" => {
                match it.next() {
                    Some(v) if !v.to_string_lossy().starts_with("--") => {
                        flags.push((text, Some(v.clone())))
                    }
                    _ => errors.push(format!("{text} 後面要接一個值")),
                }
            }
            f if f.starts_with("--") => errors.push(format!("不認得 {f}")),
            _ => positional.push(text),
        }
    }
    let picks: Vec<String> = (flags.iter())
        .filter(|(f, _)| f == "--pick")
        .filter_map(|(_, v)| v.as_ref().map(|v| v.to_string_lossy().into_owned()))
        .collect();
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
    let has = |flag: &str| flags.iter().any(|(f, _)| f == flag);
    let (local, no_checks, no_pick) = (has("--local"), has("--no-checks"), has("--no-pick"));
    let sub = match sub.as_deref() {
        Some("list") => {
            if flags.iter().any(|(f, _)| f != "--db") {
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
            if no_checks && checks.is_some() {
                errors.push("--checks 與 --no-checks 只能給一個".to_string());
            }
            if no_pick && !picks.is_empty() {
                errors.push("--pick 與 --no-pick 只能給一個".to_string());
            }
            let mut picked = Vec::new();
            for text in &picks {
                match pick_of(text) {
                    Ok(p) => picked.push(p),
                    Err(all) => errors.extend(all),
                }
            }
            Sub::Set(Set {
                name,
                path: path.map(PathBuf::from).unwrap_or_default(),
                branch,
                remote: if local { Some(None) } else { remote.map(Some) },
                checks: if no_checks {
                    Some(None)
                } else {
                    checks.map(Some)
                },
                pick: match (no_pick, picked.is_empty()) {
                    (true, _) => Some(None),
                    (false, true) => None,
                    (false, false) => Some(Some(picked)),
                },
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

/// 讀一個 `--pick '<路徑,路徑>=<種類,種類>'`。路徑與種類名的寫法跟步驟表的 `pick` 同一套；錯一次全列。
fn pick_of(text: &str) -> Result<ProjectPick, Vec<String>> {
    let Some((paths, run)) = text.rsplit_once('=') else {
        return Err(vec![format!(
            "--pick {text} 看不懂：要寫成 <路徑>=<種類>，例如 web/=web；好幾個用逗號隔開"
        )]);
    };
    let list = |s: &str| s.split(',').map(str::to_string).collect::<Vec<_>>();
    let (paths, run) = (list(paths), list(run));
    let mut errors = Vec::new();
    for p in paths.iter().filter(|p| !is_repo_path(p)) {
        errors.push(format!(
            "--pick 的路徑「{p}」不行：要是相對於 repo 的資料夾（/ 結尾）或檔，不能有 *、:、. 或 .. 這種段，前後不能有空白"
        ));
    }
    for r in run.iter().filter(|r| r.is_empty() || !is_name(r)) {
        errors.push(format!(
            "--pick 的種類「{r}」不行：只能用小寫英文、數字與 -"
        ));
    }
    if errors.is_empty() {
        Ok(ProjectPick { paths, run })
    } else {
        Err(errors)
    }
}

fn picks_text(picks: &[ProjectPick]) -> String {
    let each: Vec<String> = (picks.iter())
        .map(|p| format!("{} → {}", p.paths.join("、"), p.run.join("、")))
        .collect();
    format!("{}；其他全跑", each.join("；"))
}

/// 登記的檢查腳本不在 repo 裡：回原因。
fn no_script(p: &Project) -> Option<String> {
    let c = p.checks.as_ref()?;
    (!is_inside_file(Path::new(&p.path), c)).then(|| {
        format!(
            "檢查腳本 {c} 不在 repo 裡（路徑相對於 repo）；要換就給 --checks，不用了給 --no-checks"
        )
    })
}

/// 查登記的內容，沒給的從 repo 讀（檢查腳本與先跑哪種沒給時先空著，由呼叫的一方沿用上次的）。錯一次全列。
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
    let project = Project {
        name: set.name,
        path: text,
        remote,
        branch: branch.unwrap_or_default(),
        checks: set.checks.flatten(),
        pick: set.pick.flatten(),
    };
    errors.extend(no_script(&project));
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(project)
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
        let pick = (p.pick.as_ref()).map_or_else(String::new, |v| {
            format!("，改了哪裡先跑哪種 {}", picks_text(v))
        });
        say(&format!(
            "{}　repo {}，主分支 {}，遠端 {remote}，檢查腳本 {checks}{pick}",
            p.name, p.path, p.branch
        ));
    }
    0
}
