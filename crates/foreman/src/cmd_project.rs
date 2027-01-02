//! `foreman project set|check|auto-start|outputs|list`：告訴控制程式你的 repo 在哪（每個專案做一次）、查它跑不跑得起來。開工作時寫的專案只是一個名字，
//! 走到開資料夾那一格才照這裡登記的找 repo；沒登記就停下，原因寫要下的指令。
//!
//! `set` 沒給的從 repo 讀：主分支看 `origin/HEAD`，讀不到就要求給 `--branch`；遠端看 origin 的網址（`--local` 表示不用遠端）。
//! 檢查腳本、「改了哪裡先跑哪種」（`--pick`）、哪些檔算畫面（`--ui-paths`、`--no-ui`）、教訓檔（`--lessons`）、
//! PR 標題的格式（`--pr-title`）、換檔時不用等的程式（`--keep-running`）不一樣：沒給就沿用上次登記的，
//! 要清掉寫 `--no-checks`、`--no-pick`、`--no-lessons`、`--no-pr-title`、`--no-keep-running`（畫面那樣沒有「變回沒登記」）；
//! 專案換了位置就不沿用，另印一句。沒給就清空的話，補一樣會默默掉另一樣。
//! 改到就等你本人按〔合併〕的檔（`--only-you`、`--no-only-you`）沒給也沿用，換了位置照樣沿用：清掉等於保護悄悄不見。
//! 新加的每一項，主分支上現在就要對得到檔，對不到就不登記；編輯器裡的 AI 只能加（`store/writer.rs` 的 `set_project`）。
//! 查：路徑是 repo 最上層、主分支在、檢查腳本在。錯一次印完，結束碼 2。
//! 登記好、還沒查過（或內容變了）就自己開一件「查專案」的工作（`tables/project-check.toml`，編在執行檔裡）；`check` 再查一次。
//! 沒登記檢查腳本的不自己開：查了一定不過，只印缺它、不改程式的工作照樣開得了。`check` 是明講要查，照開。
//! 兩個都只會開新的一件，不動舊的：放棄只收你本人，編輯器裡的 AI 補好之後才重查得了。查什麼見 `engine/program/probe.rs`。
//! `auto-start --off`：這個專案自動開的小修改回要等你按〔開始〕。`--on` 不收：打開是先同意，指令通道沒有這種要求（`inbox/wire.rs`）。
//! 刻意不做成 `set` 的一個參數：那樣關一次也會白白重查一次專案。
//! `outputs`：各專案的產出放哪（`cmd_outputs.rs`）。也不做成 `set` 的參數：「不分專案」沒有 repo 可登記，一樣要能設。
//! 工作裡的 AI 下的不收（`Door` 先認是誰下的，見 `who`），免得 AI 把工作指到別的 repo；你本人、編輯器裡的 AI 收。
//! 寫入一律經 `Door`：控制程式開著就走指令通道。

use crate::cmd_job::{self, Ctx, open_reader, report, shell_word};
use crate::cmd_table::say;
use crate::engine::program::github::{issue, title};
use crate::inbox::door::Door;
use crate::only_you;
use crate::store::probe::{CheckState, Found, ProbeNow, ProjectCheck};
use crate::store::{Brief, By, Millis, NewJob, Opening, Project, ProjectPick, StoreError};
use crate::taipei;
use crate::worker::lessons;
use crate::workspace::git::Git;
use foreman_core::snapshot::{self, Snapshot};
use foreman_core::table::{FileError, is_name, is_repo_path};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[expect(
    clippy::too_many_lines,
    reason = "每個子指令一段，各自讀寫登記再印結果"
)]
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
        Sub::List(name) => match name {
            None => list(&ctx),
            Some(name) => list_one(&ctx, &name),
        },
        Sub::Check(name) => {
            let door = match Door::open_existing(&ctx.db, cmd_job::clock()) {
                Ok(d) => d,
                Err(e) => return report(&ctx, &e),
            };
            match read_check(&ctx, &name) {
                Err(code) => code,
                Ok(None) => {
                    say(&format!("沒有照做：{}", unknown(&ctx, &name)));
                    1
                }
                Ok(Some(ProjectCheck { last: Some(l), .. })) if l.now == ProbeNow::Running => {
                    say(&format!(
                        "已經在查了：工作 {}{}。{}",
                        l.job,
                        wait_note(&door),
                        see(&ctx, &name)
                    ));
                    0
                }
                Ok(Some(_)) => recheck(&ctx, &door, &name),
            }
        }
        Sub::Outputs(sub) => crate::cmd_outputs::run(&ctx, sub),
        Sub::AutoStartOff(name) => {
            let hit = Door::open_existing(&ctx.db, cmd_job::clock())
                .and_then(|door| door.auto_start_off(&name));
            match hit {
                Ok(true) => {
                    say(&format!("記好了：{name} {}", auto_text(false)));
                    0
                }
                Ok(false) => {
                    say(&format!("沒有照做：{}", unknown(&ctx, &name)));
                    1
                }
                Err(e) => report(&ctx, &e),
            }
        }
        Sub::Set(set) => {
            let (keep_checks, keep_pick, keep_ui) =
                (set.checks.is_none(), set.pick.is_none(), set.ui.is_none());
            let (keep_lessons, keep_pr_title) = (set.lessons.is_none(), set.pr_title.is_none());
            let keep_running = set.keep_running.is_none();
            let keep_only_you = set.only_you.is_none();
            let behind_said = set.merge_behind;
            let mut project = match check(*set) {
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
            let moved = match &old {
                Some(old) if old.path == project.path => {
                    if keep_checks {
                        project.checks.clone_from(&old.checks);
                    }
                    if keep_pick {
                        project.pick.clone_from(&old.pick);
                    }
                    if keep_ui {
                        project.ui_paths.clone_from(&old.ui_paths);
                    }
                    if keep_lessons {
                        project.lessons.clone_from(&old.lessons);
                    }
                    if keep_pr_title {
                        project.pr_title.clone_from(&old.pr_title);
                    }
                    if keep_running {
                        project.keep_running.clone_from(&old.keep_running);
                    }
                    false
                }
                Some(old) => {
                    (keep_checks && old.checks.is_some())
                        || (keep_pick && old.pick.is_some())
                        || (keep_ui && old.ui_paths.is_some())
                        || (keep_lessons && old.lessons.is_some())
                        || (keep_pr_title && old.pr_title.is_some())
                        || (keep_running && old.keep_running.is_some())
                }
                None => false,
            };
            let behind_before = old.as_ref().is_some_and(|o| o.merge_behind);
            keep_merge_behind(old.as_ref(), &mut project, behind_said);
            let had = (old.as_ref()).and_then(|o| o.only_you.clone());
            if keep_only_you {
                project.only_you.clone_from(&had);
            }
            // 新加的每一項要對得到檔；原本就有的不查（檔之後可能刪了），換到別的 repo 才查，對不到的照登記、說一聲。
            let had = had.unwrap_or_default();
            let new_place =
                (old.as_ref()).is_some_and(|o| only_you::place(o) != only_you::place(&project));
            let (kept, added): (Vec<String>, Vec<String>) = (project.only_you.iter().flatten())
                .cloned()
                .partition(|item| had.contains(item));
            let mut gone = Vec::new();
            if !added.is_empty() || (new_place && !kept.is_empty()) {
                let files = match files_on_main(&project) {
                    Ok(f) => f,
                    Err(why) => {
                        eprintln!("{why}");
                        return 2;
                    }
                };
                let missing = |items: Vec<String>| -> Vec<String> {
                    (items.into_iter())
                        .filter(|item| !files.iter().any(|f| only_you::covers(item, f)))
                        .collect()
                };
                let wrong = missing(added);
                if !wrong.is_empty() {
                    eprintln!(
                        "--only-you 的 {} 在主分支 {} 上對不到任何檔，沒有登記：檢查有沒有打錯（* 不跨資料夾，資料夾用 / 結尾），還沒合併進去的檔等合併後再加；已經合併了就先在 repo 裡跑 git fetch",
                        wrong.join("、"),
                        project.branch
                    );
                    return 2;
                }
                if new_place {
                    gone = missing(kept);
                }
            }
            // 沿用的那支可能已經從 repo 拿掉了：跟新給的一樣要在。
            if let Some(why) = no_script(&project) {
                eprintln!("{why}");
                return 2;
            }
            // 換了位置或遠端，不用等人按、算自己的工具這兩格不沿用（`set_project`），要說一聲。
            let repo_moved = (old.as_ref())
                .is_some_and(|old| old.path != project.path || old.remote != project.remote);
            let (was_auto, was_own) = match (repo_moved.then(|| open_reader(&ctx.db)))
                .transpose()
                .and_then(|r| match r.flatten() {
                    Some(r) => Ok((r.auto_start(&project.name)?, r.own_tool(&project.name)?)),
                    None => Ok((false, false)),
                }) {
                Ok(both) => both,
                Err(e) => return report(&ctx, &e),
            };
            // 單號只存數字：換到別的 GitHub repo 之後，還沒合併的工作會關到新 repo 的同號單。
            let (was_on, now_on) = (
                issue::repo_on_github(old.as_ref()),
                issue::repo_on_github(Some(&project)),
            );
            let stale = if old.is_some() && now_on.is_some() && was_on != now_on {
                match open_reader(&ctx.db).and_then(|r| match r {
                    Some(r) => r.open_issues(&project.name),
                    None => Ok(Vec::new()),
                }) {
                    Ok(jobs) => jobs,
                    Err(e) => return report(&ctx, &e),
                }
            } else {
                Vec::new()
            };
            // 哪些檔算畫面、教訓檔、PR 標題的格式、換檔時不用等的程式、等你本人按合併的檔、落後主分支照合跟跑不跑得起來無關，只改它們不用重查（`set_project` 也不清查過的結果）。
            let same = old.is_some_and(|old| {
                let now = project.clone();
                Project {
                    ui_paths: now.ui_paths,
                    lessons: now.lessons,
                    pr_title: now.pr_title,
                    keep_running: now.keep_running,
                    only_you: now.only_you,
                    merge_behind: now.merge_behind,
                    ..old
                } == project
            });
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
            if project.ui_paths.is_some() {
                say(&format!(
                    "哪些檔算畫面：{}",
                    ui_text(project.ui_paths.as_deref())
                ));
            }
            // 沿用的那份可能已經不見了：登記別的東西照收，這裡說一聲（工作照做，首頁也會提醒）。
            if let Some(file) = &project.lessons {
                say(&match lessons::read(file) {
                    Ok(text) => format!("教訓檔：{file}（{} 行）", text.lines().count()),
                    Err(e) => format!(
                        "教訓檔：{file} 現在讀不到（{e}）；換位置給 --lessons，不要了給 --no-lessons"
                    ),
                });
            }
            if let Some(rule) = &project.pr_title {
                say(&format!("PR 標題的格式：{}", title::say_rule(rule)));
            }
            if let Some(keep) = &project.keep_running {
                say(&format!("換檔時不用等的程式：{}", keep.join("、")));
            }
            if let Err(code) = say_merge_behind(&ctx, &project.name, behind_before, behind_said) {
                return code;
            }
            // 印合起來的：同一個 repo 用別的名字登記過的也算（`only_you::list_for`）。
            let all = match open_reader(&ctx.db)
                .and_then(|r| r.map_or(Ok(Vec::new()), |r| r.projects()))
            {
                Ok(all) => all,
                Err(e) => return report(&ctx, &e),
            };
            let yours = only_you::list_for(&all, &project);
            if !yours.is_empty() {
                say(&format!("改到就等你本人按〔合併〕：{}", yours.join("、")));
            }
            if !gone.is_empty() {
                say(&format!(
                    "這幾項在新的 repo 對不到檔：{}。照樣登記著，不要了就請使用者本人用 --only-you 重寫一份",
                    gone.join("、")
                ));
            }
            if moved {
                say(
                    "專案換了位置，上次登記的檢查腳本、先跑哪種、哪些檔算畫面、教訓檔、PR 標題的格式、換檔時不用等的程式沒有沿用；要用就加 --checks、--pick、--ui-paths、--lessons、--pr-title、--keep-running 再登記一次",
                );
            }
            if was_auto {
                say(&format!("專案換了位置或遠端，{}", auto_text(false)));
            }
            if was_own {
                say(
                    "專案換了位置或遠端，不再算自己的工具：面板〔工具自己合〕開著也照舊等你按〔合併〕；沒有指令加回去，真的搬了要另開一件",
                );
            }
            if !stale.is_empty() {
                let jobs: Vec<String> = (stale.iter())
                    .map(|(job, n)| format!("工作 {job}（#{n}）"))
                    .collect();
                say(&format!(
                    "專案換了 GitHub repo，還沒合併的這幾件帶著工作單號碼，合併後可能關到新 repo 的同號單：{}。不是同一張的，合併前放棄那件、重開一件",
                    jobs.join("、")
                ));
            }
            after_set(&ctx, &door, &project.name, same, project.checks.is_some())
        }
    }
}

/// 登記好之後：查過而且登記沒變就不再查（重複登記不會每次都跑半小時），正在查同一份的印編號，其他開一件。
/// `has_checks` 看沿用上次之後的那份登記，不是這次有沒有給 `--checks`：不然只改遠端再登記一次就不會重查。
fn after_set(ctx: &Ctx, door: &Door, name: &str, same: bool, has_checks: bool) -> u8 {
    let check = match read_check(ctx, name) {
        Ok(c) => c,
        Err(code) => return code,
    };
    match check {
        Some(ProjectCheck { last: Some(l), .. }) if same && l.now == ProbeNow::Running => {
            say(&format!(
                "正在查跑不跑得起來：工作 {}{}。{}",
                l.job,
                wait_note(door),
                see(ctx, name)
            ));
            0
        }
        // 沒有檢查腳本，查了一定不過；用到子模組的還會停在開資料夾那格，變成一件等使用者的工作。
        _ if !has_checks => {
            say(
                "沒登記檢查腳本，先不查跑不跑得起來：不改程式的工作（討論、量測）現在就開得了；要開改程式的，補一支再登記一次 --checks <腳本>",
            );
            0
        }
        Some(c) if c.state != CheckState::Unknown => {
            say(&format!(
                "跑檢查要用的登記沒變，查過的結果留著。{}",
                see(ctx, name)
            ));
            0
        }
        _ => recheck(ctx, door, name),
    }
}

/// 開一件新的「查專案」並直接開始。
fn recheck(ctx: &Ctx, door: &Door, name: &str) -> u8 {
    let opened = probe_snapshot().and_then(|snapshot| {
        door.open_job(NewJob {
            project: name.to_string(),
            title: format!("查專案 {name} 跑不跑得起來"),
            snapshot,
            given: Default::default(),
            after: Vec::new(),
            not_before: None,
            moved_from: None,
            opening: Opening::StartNow,
            stream: None,
            by: By::Cli,
            brief: Brief::default(),
        })
    });
    match opened {
        Ok(job) => {
            let wait = wait_note(door);
            say(&format!(
                "開始查跑不跑得起來：工作 {job}{wait}。{}",
                see(ctx, name)
            ));
            0
        }
        Err(e) => {
            let code = report(ctx, &e);
            say(&format!(
                "專案登記著，但查專案的工作沒開成；再下一次 {}",
                ctx.project_cmd(&format!("check {}", shell_word(name)))
            ));
            code
        }
    }
}

/// 查專案那張步驟表，凍結好的。編在執行檔裡，讀不懂就是程式壞了（tests/project_check.rs 守）。
fn probe_snapshot() -> Result<Snapshot, StoreError> {
    let text = include_str!("../../../tables/project-check.toml");
    let none = |_: &str| Err(FileError::Missing);
    snapshot::freeze(text, &none)
        .map(|(snapshot, _)| snapshot)
        .map_err(StoreError::OldTable)
}

fn read_check(ctx: &Ctx, name: &str) -> Result<Option<ProjectCheck>, u8> {
    let read = open_reader(&ctx.db).and_then(|r| match r {
        Some(r) => r.project_check(name),
        None => Ok(None),
    });
    read.map_err(|e| report(ctx, &e))
}

fn see(ctx: &Ctx, name: &str) -> String {
    let cmd = ctx.project_cmd(&format!("list {}", shell_word(name)));
    format!("結果看 {cmd}")
}

fn unknown(ctx: &Ctx, name: &str) -> String {
    let cmd = ctx.project_cmd(&format!("set {} --path <repo 的資料夾>", shell_word(name)));
    format!("專案 {name} 還沒登記：先 {cmd}")
}

/// 控制程式沒開時排著的不會動，要說一聲。
fn wait_note(door: &Door) -> &'static str {
    match door {
        Door::Own(_) => "（控制程式現在沒開，開了才會查）",
        Door::Daemon { .. } => "",
    }
}

enum Sub {
    Set(Box<Set>),
    Check(String),
    /// 改回要等你按〔開始〕的專案。
    AutoStartOff(String),
    /// 各專案的產出放哪。
    Outputs(crate::cmd_outputs::Sub),
    /// 帶名字就只印那一個，連查到的每一項。
    List(Option<String>),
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
    /// 同上：`Some(空的)` 是 `--no-ui`（沒有畫面），`--ui-paths` 是列出來的。這一項沒有「清回沒登記」。
    ui: Option<Vec<String>>,
    /// 同 `checks`，`--no-lessons` 與 `--lessons`。
    lessons: Option<Option<PathBuf>>,
    /// 同 `checks`，`--no-pr-title` 與 `--pr-title`。
    pr_title: Option<Option<String>>,
    /// 同 `checks`，`--no-keep-running` 與 `--keep-running`。
    keep_running: Option<Option<Vec<String>>>,
    /// 同 `checks`，`--no-only-you` 與 `--only-you`。
    only_you: Option<Option<Vec<String>>>,
    /// `None`：沒說，沿用上次的；`Some(true)`：`--merge-behind`；`Some(false)`：`--no-merge-behind`。
    merge_behind: Option<bool>,
}

struct Parsed {
    sub: Sub,
    db: Option<PathBuf>,
}

#[expect(
    clippy::too_many_lines,
    reason = "每個旗標讀一次、查給得對不對，錯的收在同一份清單一次回完"
)]
fn parse(args: &[OsString]) -> Result<Parsed, Vec<String>> {
    let sub = args.first().map(|a| a.to_string_lossy().into_owned());
    let mut errors = Vec::new();
    let mut flags: Vec<(String, Option<OsString>)> = Vec::new();
    let mut positional = Vec::new();
    let mut it = args.iter().skip(1);
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        match text.as_str() {
            "--local" | "--no-checks" | "--no-pick" | "--no-ui" | "--no-lessons"
            | "--no-pr-title" | "--no-keep-running" | "--no-only-you" | "--merge-behind"
            | "--no-merge-behind" | "--on" | "--off" | "--none" => flags.push((text, None)),
            "--db" | "--path" | "--branch" | "--remote" | "--checks" | "--pick" | "--ui-paths"
            | "--lessons" | "--pr-title" | "--keep-running" | "--only-you" => match it.next() {
                Some(v) if !v.to_string_lossy().starts_with("--") => {
                    flags.push((text, Some(v.clone())))
                }
                _ => errors.push(format!("{text} 後面要接一個值")),
            },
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
    let ui = take("--ui-paths").map(|u| u.to_string_lossy().into_owned());
    let lessons = take("--lessons").map(PathBuf::from);
    let pr_title = take("--pr-title").map(|t| t.to_string_lossy().into_owned());
    let keep = take("--keep-running").map(|k| k.to_string_lossy().into_owned());
    let only = take("--only-you").map(|k| k.to_string_lossy().into_owned());
    let has = |flag: &str| flags.iter().any(|(f, _)| f == flag);
    let (local, no_checks, no_pick) = (has("--local"), has("--no-checks"), has("--no-pick"));
    let sub = match sub.as_deref() {
        Some("list") => {
            if flags.iter().any(|(f, _)| f != "--db") {
                errors.push("project list 只收 --db".to_string());
            }
            if positional.len() > 1 {
                errors.push("project list 最多接一個專案名".to_string());
            }
            Sub::List(positional.first().cloned())
        }
        Some("check") => {
            if flags.iter().any(|(f, _)| f != "--db") {
                errors.push("project check 只收 --db".to_string());
            }
            if positional.len() != 1 {
                errors.push("project check 後面要接一個專案名".to_string());
            }
            Sub::Check(positional.first().cloned().unwrap_or_default())
        }
        Some("outputs") => {
            if flags
                .iter()
                .any(|(f, _)| !["--db", "--none"].contains(&f.as_str()))
            {
                errors.push("project outputs 只收 --none 與 --db".to_string());
            }
            match crate::cmd_outputs::parse(&positional, has("--none")) {
                Ok(sub) => Sub::Outputs(sub),
                Err(more) => {
                    errors.extend(more);
                    Sub::Outputs(crate::cmd_outputs::Sub::List)
                }
            }
        }
        Some("auto-start") => {
            let (on, off) = (has("--on"), has("--off"));
            if flags
                .iter()
                .any(|(f, _)| !["--db", "--on", "--off"].contains(&f.as_str()))
            {
                errors.push("project auto-start 只收 --off 與 --db".to_string());
            }
            if positional.len() != 1 {
                errors.push("project auto-start 後面要接一個專案名".to_string());
            }
            if on {
                errors.push(
                    "project auto-start 不收 --on：現在每件自動開的小修都等你按〔開始〕，指令只能改回要等（--off）"
                        .to_string(),
                );
            } else if !off {
                errors.push("project auto-start 要給 --off".to_string());
            }
            Sub::AutoStartOff(positional.first().cloned().unwrap_or_default())
        }
        Some("set") => {
            if has("--on") || has("--off") {
                errors.push("--on、--off 是 project auto-start 的".to_string());
            }
            if has("--none") {
                errors.push("--none 是 project outputs 的".to_string());
            }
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
            let no_lessons = has("--no-lessons");
            if no_lessons && lessons.is_some() {
                errors.push("--lessons 與 --no-lessons 只能給一個".to_string());
            }
            let no_pr_title = has("--no-pr-title");
            if no_pr_title && pr_title.is_some() {
                errors.push("--pr-title 與 --no-pr-title 只能給一個".to_string());
            }
            if let Some(rule) = pr_title.as_deref().filter(|r| !title::known(r)) {
                errors.push(format!(
                    "--pr-title 不認得「{rule}」，現在只有 {}（{}）",
                    title::CONVENTIONAL,
                    title::say_rule(title::CONVENTIONAL)
                ));
            }
            let ui = match (has("--no-ui"), ui) {
                (true, Some(_)) => {
                    errors.push("--ui-paths 與 --no-ui 只能給一個".to_string());
                    None
                }
                (true, None) => Some(Vec::new()),
                (false, ui) => ui.map(|u| u.split(',').map(str::to_string).collect()),
            };
            errors.extend(bad_paths("--ui-paths", ui.iter().flatten()));
            let no_keep = has("--no-keep-running");
            if no_keep && keep.is_some() {
                errors.push("--keep-running 與 --no-keep-running 只能給一個".to_string());
            }
            let keep: Option<Vec<String>> =
                keep.map(|k| k.split(',').map(str::to_string).collect());
            errors.extend(bad_paths("--keep-running", keep.iter().flatten()));
            let no_only = has("--no-only-you");
            if no_only && only.is_some() {
                errors.push("--only-you 與 --no-only-you 只能給一個".to_string());
            }
            let only: Option<Vec<String>> =
                only.map(|o| o.split(',').map(str::to_string).collect());
            errors.extend(only.iter().flatten().filter(|o| !only_you::good(o)).map(|o| {
                format!(
                    "--only-you 的「{o}」不行：要是相對於 repo 的資料夾（/ 結尾）或檔，可以用 *（不跨資料夾，不能寫 **），不能有 :、. 或 .. 這種段，前後不能有空白"
                )
            }));
            let merge_behind = match (has("--merge-behind"), has("--no-merge-behind")) {
                (true, true) => {
                    errors.push("--merge-behind 與 --no-merge-behind 只能給一個".to_string());
                    None
                }
                (true, false) => Some(true),
                (false, true) => Some(false),
                (false, false) => None,
            };
            let mut picked = Vec::new();
            for text in &picks {
                match pick_of(text) {
                    Ok(p) => picked.push(p),
                    Err(all) => errors.extend(all),
                }
            }
            Sub::Set(Box::new(Set {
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
                ui,
                lessons: if no_lessons {
                    Some(None)
                } else {
                    lessons.map(Some)
                },
                pr_title: if no_pr_title {
                    Some(None)
                } else {
                    pr_title.map(Some)
                },
                keep_running: if no_keep { Some(None) } else { keep.map(Some) },
                only_you: if no_only { Some(None) } else { only.map(Some) },
                merge_behind,
            }))
        }
        _ => {
            errors.push("project 後面要接 set、check、auto-start、outputs 或 list".to_string());
            Sub::List(None)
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
    let mut errors = bad_paths("--pick", paths.iter());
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

/// 路徑寫法不對的每個一句。
fn bad_paths<'a>(flag: &str, paths: impl Iterator<Item = &'a String>) -> Vec<String> {
    paths
        .filter(|p| !is_repo_path(p))
        .map(|p| {
            format!(
                "{flag} 的路徑「{p}」不行：要是相對於 repo 的資料夾（/ 結尾）或檔，不能有 *、:、. 或 .. 這種段，前後不能有空白"
            )
        })
        .collect()
}

/// 自動開的小修要不要等你按〔開始〕，接在專案名後面。
/// 專案登記了落後主分支照合時，登記完與列表印的那幾個字。
const BEHIND_ON: &str = "落後主分支照合";

/// 落後主分支照合沒給就沿用，但只跟著同一個 repo（位置與遠端都一樣）：換了 repo 要重新打開，只收本人（`store/writer.rs` 的 `set_project`）。
fn keep_merge_behind(old: Option<&Project>, project: &mut Project, said: Option<bool>) {
    if said.is_none()
        && let Some(o) = old
        && o.path == project.path
        && o.remote == project.remote
    {
        project.merge_behind = o.merge_behind;
    }
}

/// 登記完印落後主分支照合開著沒有。讀寫進去的那份：換了 repo 又不是本人下的，`set_project` 會寫成關，送出的那份看不出來。
/// 原本開著、現在關了、這次又沒說要關，就是換 repo 被關掉的，說一聲。
fn say_merge_behind(ctx: &Ctx, name: &str, before: bool, said: Option<bool>) -> Result<(), u8> {
    let now = match open_reader(&ctx.db).and_then(|r| match r {
        Some(r) => r.project(name),
        None => Ok(None),
    }) {
        Ok(p) => p.is_some_and(|p| p.merge_behind),
        Err(e) => return Err(report(ctx, &e)),
    };
    if now {
        say(&format!(
            "{BEHIND_ON}：主分支往前走、跟這件沒衝突時不併主分支、不重等檢查"
        ));
    } else if before && said != Some(false) {
        say(&format!(
            "換了 repo，{BEHIND_ON}已關掉：要開請使用者本人在自己的終端機加 --merge-behind 再登記一次"
        ));
    }
    Ok(())
}

/// 算自己的工具的專案在清單那行多的一句（`projects.own_tool`，只有資料檔改版標得上）。
const OWN_TEXT: &str = "算自己的工具（面板〔工具自己合〕開著時審過就自己合）；";

fn auto_text(on: bool) -> &'static str {
    match on {
        true => "自動開的小修不用等你按〔開始〕，做到〔合併〕才等你",
        false => "自動開的小修要等你按〔開始〕",
    }
}

/// 登記了哪些檔算畫面；沒登記的寫明會怎樣。
fn ui_text(ui: Option<&[String]>) -> String {
    match ui {
        None => "還沒登記（改程式的工作會停下來等你登記）".to_string(),
        Some([]) => "這個專案沒有畫面".to_string(),
        Some(ui) => ui.join("、"),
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
        None => origin,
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
    let lessons = match set.lessons.flatten().map(|l| lessons_at(&l)) {
        None => None,
        Some(Ok(l)) => Some(l),
        Some(Err(why)) => {
            errors.push(why);
            None
        }
    };
    let project = Project {
        name: set.name,
        path: text,
        remote,
        branch: branch.unwrap_or_default(),
        checks: set.checks.flatten(),
        pick: set.pick.flatten(),
        ui_paths: set.ui,
        lessons,
        pr_title: set.pr_title.flatten(),
        keep_running: set.keep_running.flatten(),
        only_you: set.only_you.flatten(),
        merge_behind: set.merge_behind.unwrap_or(false),
    };
    errors.extend(no_script(&project));
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(project)
}

/// 這次給的教訓檔：走到底的真正位置（保護位置要列真的那個檔）；讀不到、是資料夾、不是文字、空的回原因。
fn lessons_at(file: &Path) -> Result<String, String> {
    let bad = |why: String| format!("教訓檔 {} 讀不到：{why}", file.display());
    lessons::read(file).map_err(bad)?;
    let real = file.canonicalize().map_err(|e| bad(e.to_string()))?;
    (real.to_str().map(str::to_string))
        .ok_or_else(|| format!("教訓檔的路徑不是 UTF-8：{}", real.display()))
}

/// 主分支上現在有哪些檔：有遠端就看上次抓下來的那份，沒有（或還沒抓過）看本機的。
fn files_on_main(p: &Project) -> Result<Vec<String>, String> {
    let repo = Path::new(&p.path);
    let tracked = format!("refs/remotes/origin/{}", p.branch);
    let seen =
        p.remote.is_some() && read(repo, &["rev-parse", "--verify", "-q", &tracked]).is_some();
    let at = if seen {
        tracked
    } else {
        format!("refs/heads/{}", p.branch)
    };
    let out = Git::user(repo)
        .args(["ls-tree", "-r", "-z", "--name-only", &at])
        .output()?;
    if out.code != 0 {
        return Err(format!(
            "列不出主分支 {} 上的檔，沒有登記：{}",
            p.branch,
            out.stderr.trim()
        ));
    }
    Ok((out.nul_split().iter())
        .map(|f| String::from_utf8_lossy(f).into_owned())
        .collect())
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
    for p in &all {
        let check = match reader.project_check(&p.name) {
            Ok(c) => c,
            Err(e) => return report(ctx, &e),
        };
        let auto = match reader.auto_start(&p.name) {
            Ok(on) => auto_text(on),
            Err(e) => return report(ctx, &e),
        };
        let own = match reader.own_tool(&p.name) {
            Ok(true) => OWN_TEXT,
            Ok(false) => "",
            Err(e) => return report(ctx, &e),
        };
        let remote = p.remote.as_deref().unwrap_or("沒有（只用本機）");
        let checks = p.checks.as_deref().unwrap_or("還沒登記");
        let pick = (p.pick.as_ref()).map_or_else(String::new, |v| {
            format!("，改了哪裡先跑哪種 {}", picks_text(v))
        });
        let lessons = (p.lessons.as_ref()).map_or_else(String::new, |l| format!("，教訓檔 {l}"));
        let pr_title = (p.pr_title.as_ref()).map_or_else(String::new, |r| {
            format!("，PR 標題的格式 {}", title::say_rule(r))
        });
        let keep = (p.keep_running.as_ref())
            .map_or_else(String::new, |v| format!("，換檔時不用等 {}", v.join("、")));
        let yours = match only_you::list_for(&all, p) {
            list if list.is_empty() => String::new(),
            list => format!("，改到就等你本人按〔合併〕 {}", list.join("、")),
        };
        let behind = if p.merge_behind {
            format!("，{BEHIND_ON}")
        } else {
            String::new()
        };
        say(&format!(
            "{}　repo {}，主分支 {}，遠端 {remote}，檢查腳本 {checks}{pick}{lessons}{pr_title}{keep}{yours}，畫面 {}{behind}；{auto}；{own}{}",
            p.name,
            p.path,
            p.branch,
            ui_text(p.ui_paths.as_deref()),
            brief_state(&check)
        ));
    }
    0
}

/// 一行寫完的狀態（`project list` 每個專案一行）。
fn brief_state(check: &Option<ProjectCheck>) -> String {
    let Some(c) = check else {
        return "還沒查跑不跑得起來".to_string();
    };
    let state = match &c.state {
        _ if !c.has_checks => "還不能開改程式的工作".to_string(),
        CheckState::Unknown => "還沒查跑不跑得起來".to_string(),
        CheckState::Passed { at, .. } => format!("可以開工作（{} 查過）", at_text(*at)),
        CheckState::Failed { at, found } => format!(
            "還不能開工作，缺 {} 樣（{} 查過）",
            found.missing.len(),
            at_text(*at)
        ),
    };
    match &c.last {
        Some(l) if l.now == ProbeNow::Running => format!("{state}，正在查（工作 {}）", l.job),
        Some(l) if l.now == ProbeNow::Stopped => format!("{state}，工作 {} 沒查成", l.job),
        _ => state,
    }
}

/// `project list <名字>`：查到的每一項。
fn list_one(ctx: &Ctx, name: &str) -> u8 {
    let check = match read_check(ctx, name) {
        Ok(Some(c)) => c,
        Ok(None) => {
            say(&format!("沒有照做：{}", unknown(ctx, name)));
            return 1;
        }
        Err(code) => return code,
    };
    let again = ctx.project_cmd(&format!("check {}", shell_word(name)));
    let mut lines = Vec::new();
    match &check.state {
        // 用 `project check` 明講查過的，查到缺的照樣列。
        state if !check.has_checks => {
            lines.push(format!(
                "{name}　沒登記檢查腳本，還不能開改程式的工作；討論、量測這類照樣開得了"
            ));
            if let CheckState::Failed { found, .. } = state {
                lines.extend(missing_lines(found));
            }
        }
        CheckState::Unknown => lines.push(format!("{name}　還沒查過跑不跑得起來，還不能開工作")),
        CheckState::Passed { at, found } => {
            let took = found.took_min.unwrap_or_default();
            lines.push(format!(
                "{name}　可以開工作（{} 查過，跑完要 {took} 分鐘）",
                at_text(*at)
            ));
            lines.push(tests_text(found, true));
        }
        CheckState::Failed { at, found } => {
            lines.push(format!(
                "{name}　查過，還不能開工作，缺 {} 樣（{} 查的）：",
                found.missing.len(),
                at_text(*at)
            ));
            lines.extend(missing_lines(found));
            if found.total > 0 {
                lines.push(tests_text(found, false));
            }
        }
    }
    let running = match &check.last {
        Some(l) if l.now == ProbeNow::Running => {
            lines.push(format!(
                "正在查：工作 {}（控制程式開著才會查）",
                ctx.name(l.job)
            ));
            true
        }
        Some(l) if l.now == ProbeNow::Stopped => {
            lines.push(format!(
                "最近一次沒查成：工作 {} 停著，原因看 {}",
                ctx.name(l.job),
                ctx.cmd(&format!("show {}", l.job))
            ));
            false
        }
        _ => false,
    };
    if !running && check.has_checks {
        lines.push(match check.state {
            CheckState::Unknown => format!("要查：{again}"),
            CheckState::Passed { .. } => format!("要重查：{again}"),
            CheckState::Failed { .. } => {
                format!("補好後重查：{again}（會另開一件，從全新資料夾查起）")
            }
        });
    }
    let failed = matches!(check.state, CheckState::Failed { .. });
    if failed || !(check.has_checks || running) {
        match open_reader(&ctx.db).and_then(|r| match r {
            Some(r) => r.project(name),
            None => Ok(None),
        }) {
            Ok(Some(p)) if !check.has_checks => lines.push(format!(
                "補好後再登記：{} --checks <腳本>",
                ctx.project_cmd(&p.set_words().join(" "))
            )),
            Ok(Some(p)) => lines.push(format!(
                "要改登記的話，拿現在這份去改：{}",
                ctx.project_cmd(&p.set_words().join(" "))
            )),
            Ok(None) => {}
            Err(e) => return report(ctx, &e),
        }
    }
    if failed && check.has_checks {
        lines.push("　擋的只有改程式的工作；討論、量測這類照樣開得了".to_string());
    }
    say(&lines.join("\n"));
    0
}

/// 查到缺的每一樣，與沒查到的。
fn missing_lines(found: &Found) -> Vec<String> {
    // 附著輸出的那幾項有好幾行：後面幾行往內縮，看得出是同一項。
    let one = |m: &String| format!("　✗ {}", m.replace('\n', "\n　　"));
    let mut lines: Vec<String> = found.missing.iter().map(one).collect();
    if !found.unchecked.is_empty() {
        lines.push(format!("　沒查：{}", found.unchecked.join("、")));
    }
    lines
}

/// 跑了幾個、跳過哪些。`all_green`：沒有紅的才寫過幾個。
fn tests_text(found: &Found, all_green: bool) -> String {
    let (total, skipped) = (found.total, found.skipped.len());
    if skipped == 0 {
        return format!("　共 {total} 個測試，沒有跳過的");
    }
    let passed = usize::try_from(total).unwrap_or(usize::MAX);
    let passed = match all_green {
        true => format!("過 {} 個，", passed.saturating_sub(skipped)),
        false => String::new(),
    };
    format!(
        "　共 {total} 個測試，{passed}跳過 {skipped} 個（在這裡跑不到，沒有驗過）：{}",
        found.skipped.join("、")
    )
}

/// 「12-23 15:10」（台北時間）。
fn at_text(at: Millis) -> String {
    let date = taipei::date(at);
    let day = date.split_once('-').map_or(date.as_str(), |(_, d)| d);
    format!("{day} {}", taipei::clock(at, at))
}
