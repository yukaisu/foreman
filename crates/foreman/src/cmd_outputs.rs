//! `foreman project outputs`：各專案的產出（截圖、報告、示意圖）放哪個資料夾。
//!
//! - 不帶參數：列出設過的專案與位置。
//! - `<專案> <資料夾>`：之後這個專案新工作的產出資料夾開在 `<資料夾>/lines/<編號>-<短名>/`，跟舊看板同一處。
//!   先試建 `lines/` 與暫存處、試寫、試建硬連結（`worker/outputs.rs` 的 `try_home`），不行就不收、印原因。
//! - `<專案> --none`：清掉，改回放控制程式 `--outputs` 那個上層。
//!
//! 已經開好的產出資料夾不跟著搬（一件工作記過的 `outputs.dir` 不變）。專案名要是登記過的、開過工作的，或「不分專案」，
//! 擋打錯字。收的人同 `project set`：你本人、編輯器裡的 AI；
//! 工作裡的 AI 下的不收，而且在試寫之前就擋（不替它建資料夾）。寫入一律經 `Door`。

use crate::cmd_job::{self, Ctx, open_reader, report};
use crate::cmd_table::say;
use crate::inbox::door::Door;
use crate::store::{NO_PROJECT, StoreError};
use crate::who::{self, Kind};
use crate::worker::outputs::{self, LINES};
use std::path::{Path, PathBuf};

/// 要做哪一種。
pub enum Sub {
    List,
    Set { project: String, dir: PathBuf },
    Clear { project: String },
}

/// 位置參數與有沒有給 `--none` 讀成要做的事；錯的全部收齊回。
pub fn parse(positional: &[String], none: bool) -> Result<Sub, Vec<String>> {
    match (positional, none) {
        ([], false) => Ok(Sub::List),
        ([project], true) if !project.trim().is_empty() => Ok(Sub::Clear {
            project: project.trim().to_string(),
        }),
        ([project, dir], false) if !project.trim().is_empty() && !dir.is_empty() => Ok(Sub::Set {
            project: project.trim().to_string(),
            dir: PathBuf::from(dir),
        }),
        ([_, _], true) => Err(vec![
            "project outputs 給了資料夾就不收 --none：設位置寫 <專案> <資料夾>，清掉寫 <專案> --none".to_string(),
        ]),
        _ => Err(vec![
            "project outputs 不帶參數是列出來；設位置寫 <專案> <資料夾>，清掉寫 <專案> --none"
                .to_string(),
        ]),
    }
}

pub fn run(ctx: &Ctx, sub: Sub) -> u8 {
    match sub {
        Sub::List => list(ctx),
        Sub::Set { project, dir } => set(ctx, &project, &dir),
        Sub::Clear { project } => clear(ctx, &project),
    }
}

fn list(ctx: &Ctx) -> u8 {
    let rows = match open_reader(&ctx.db).and_then(|r| match r {
        Some(r) => r.project_outputs(),
        None => Ok(Vec::new()),
    }) {
        Ok(rows) => rows,
        Err(e) => return report(ctx, &e),
    };
    if rows.is_empty() {
        say("還沒有專案設產出放哪：新工作的產出都開在控制程式 --outputs 那個資料夾底下");
        return 0;
    }
    for (project, dir) in rows {
        say(&format!("{project}  {}", lines_text(&dir)));
    }
    say("沒列的專案放在控制程式 --outputs 那個資料夾底下；已經開好的產出資料夾不會跟著改");
    0
}

fn set(ctx: &Ctx, project: &str, dir: &Path) -> u8 {
    // 工作裡的 AI 下的，試寫之前就擋：不替它在別處建資料夾。真的收不收照舊由 `Door` 判。
    if let Err(why) = who::allowed(Kind::Open, &who::me()) {
        return report(ctx, &StoreError::Inbox(why));
    }
    let dir = match checked_dir(dir) {
        Ok(d) => d,
        Err(why) => {
            eprintln!("{why}");
            return 2;
        }
    };
    if let Some(code) = unknown_project(ctx, project) {
        return code;
    }
    if let Err(why) = outputs::try_home(&dir) {
        eprintln!("沒有照做：{why}");
        return 2;
    }
    let Some(text) = dir.to_str() else {
        eprintln!("路徑不是 UTF-8，資料檔記不下：{}", dir.display());
        return 2;
    };
    match write(ctx, project, Some(text)) {
        Ok(was) => {
            say(&format!(
                "記好了：{project} 之後新工作的產出放在 {}（{}）。已經開好的產出資料夾不搬",
                lines_text(text),
                was_text(was.as_deref())
            ));
            0
        }
        Err(e) => report(ctx, &e),
    }
}

fn clear(ctx: &Ctx, project: &str) -> u8 {
    match write(ctx, project, None) {
        Ok(Some(was)) => {
            say(&format!(
                "記好了：{project} 之後新工作的產出改回放控制程式 --outputs 那個資料夾底下（原本 {}）。已經開好的產出資料夾不搬",
                lines_text(&was)
            ));
            0
        }
        Ok(None) => {
            say(&format!(
                "本來就沒設：{project} 的產出放在控制程式 --outputs 那個資料夾底下"
            ));
            0
        }
        Err(e) => report(ctx, &e),
    }
}

fn write(ctx: &Ctx, project: &str, dir: Option<&str>) -> Result<Option<String>, StoreError> {
    Door::open_existing(&ctx.db, cmd_job::clock())?.project_outputs(project, dir)
}

/// 給的資料夾轉成絕對路徑，要已經在、是資料夾；給成 `…/lines` 的提醒給上一層（產出開在它底下的 `lines/`）。
fn checked_dir(dir: &Path) -> Result<PathBuf, String> {
    let abs = std::path::absolute(dir)
        .map_err(|e| format!("算不出 {} 的完整路徑：{e}", dir.display()))?;
    if abs.file_name().is_some_and(|n| n == LINES) {
        return Err(format!(
            "給的是 {}：要給它的上一層，產出會開在那底下的 {LINES}/",
            abs.display()
        ));
    }
    match std::fs::metadata(&abs) {
        Ok(m) if m.is_dir() => Ok(abs),
        Ok(_) => Err(format!("{} 不是資料夾", abs.display())),
        Err(e) => Err(format!(
            "{} 讀不到：{e}（不替你建最上層，免得打錯字多一個資料夾）",
            abs.display()
        )),
    }
}

/// 專案名不是登記過、也沒開過工作的：印認得的有哪些，回結束碼；認得回 `None`。
fn unknown_project(ctx: &Ctx, project: &str) -> Option<u8> {
    let names = match open_reader(&ctx.db).and_then(|r| match r {
        Some(r) => r.project_names(),
        None => Ok(Vec::new()),
    }) {
        Ok(n) => n,
        Err(e) => return Some(report(ctx, &e)),
    };
    // 「不分專案」一律認得：上線第一步就要設它，那時資料檔裡不一定已經有它底下的工作。
    if project == NO_PROJECT || names.iter().any(|n| n == project) {
        return None;
    }
    let known = if names.is_empty() {
        "還沒有任何專案".to_string()
    } else {
        format!("認得的有：{}", names.join("、"))
    };
    say(&format!(
        "沒有照做：沒有叫 {project} 的專案（要登記過或開過工作）。{known}"
    ));
    Some(1)
}

fn lines_text(dir: &str) -> String {
    format!("{}/", Path::new(dir).join(LINES).display())
}

fn was_text(was: Option<&str>) -> String {
    match was {
        Some(w) => format!("原本 {}", lines_text(w)),
        None => "原本沒設，放在控制程式 --outputs 那個資料夾底下".to_string(),
    }
}
