//! `push-branch`：把控制程式那份的工作分支推上遠端同名分支。只往前推、不強推。
//!
//! 每一輪（回錯時整輪重來，見 `mod.rs`）：
//! 1. 控制程式那份要切在 `foreman/` 開頭的工作分支上，不然停下（沒有開分支那格的表會把主分支推上去）。
//! 2. 查遠端同名分支（`ls-remote`）：不在、或是 HEAD 的祖先 → `git push origin HEAD:refs/heads/<分支>`（不帶 `--force`）；
//!    就是 HEAD → 過（上次推完才被砍）。
//! 3. 遠端那顆不在控制程式那份的歷史裡（別人往這條分支推過）→ 停下說明，不蓋掉。
//!
//! 推的是控制程式那份的 HEAD（取回時存的那顆），不在 AI 那份下 git 指令。

use super::super::Mark;
use super::super::message::{ProgramOrder, ProgramOutcome};
use super::{Step, broken, have, is_ancestor, need, passed, retrying, short};
use crate::engine::program::workspace::branch::PREFIX;
use crate::workspace::git::{Git, clear_locks};
use crate::workspace::{branch, git_dir, head};
use std::path::Path;

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ctx = match need(order) {
        Ok(c) => c,
        Err(o) => return Ok(o),
    };
    let control = &ctx.ws.control;
    if !git_dir(control).is_dir() {
        return Ok(broken(
            "還沒有控制程式那份：步驟表在推分支之前要有開資料夾那格（open-workspace）",
        ));
    }
    clear_locks(&git_dir(control))?;
    let Some(b) = branch(control)?.filter(|b| b.starts_with(PREFIX)) else {
        return Ok(broken(
            "控制程式那份沒有切在工作分支上：步驟表在推分支之前要有開分支那格（open-branch），不然會推到主分支",
        ));
    };
    let now = head(control)?;
    retrying(&ctx, "推分支", mark, |mark| {
        let there = match remote_head(control, &b) {
            Ok(t) => t,
            Err(e) => return Ok(Step::Flaky(e)),
        };
        match there {
            Some(t) if t == now => return Ok(Step::done(passed(None))),
            Some(t) if !(have(control, &t)? && is_ancestor(control, &t, &now)?) => {
                return Ok(Step::done(broken(format!(
                    "遠端分支 {b} 上有不是控制程式推的提交（{}），先不蓋掉；確定不要那顆的話自己在 GitHub 上處理掉再按重試",
                    short(&t)
                ))));
            }
            _ => {}
        }
        mark("push:checked")?;
        let out = Git::remote(control)
            .args(["push", "-q", "--no-verify", "origin"])
            .arg(format!("HEAD:refs/heads/{b}"))
            .output()?;
        if out.code != 0 {
            return Ok(Step::Flaky(format!(
                "git push 失敗（結束碼 {}）：{}",
                out.code,
                out.stderr.trim()
            )));
        }
        mark("push:pushed")?;
        Ok(Step::done(passed(None)))
    })
}

/// 遠端上同名分支現在在哪一版；不在回 `Ok(None)`，查不到回錯。
pub(crate) fn remote_head(control: &Path, b: &str) -> Result<Option<String>, String> {
    let out = Git::remote(control)
        .args(["ls-remote", "--heads", "origin"])
        .arg(format!("refs/heads/{b}"))
        .output()?;
    if out.code != 0 {
        return Err(format!(
            "git ls-remote 失敗（結束碼 {}）：{}",
            out.code,
            out.stderr.trim()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let want = format!("refs/heads/{b}");
    Ok(text
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .find(|(_, r)| *r == want)
        .map(|(sha, _)| sha.to_string()))
}
