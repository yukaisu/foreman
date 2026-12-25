//! 合併那格在這台電腦重跑檢查（`github/merge.rs` 的 `Rerun`）時的記號，與照它把控制程式那份換回工作分支。
//!
//! 重跑的是 AI 寫的測試，它碰得到控制程式那份：可能切到別條、多存提交。跑之前先在 `.git/` 底下記「原本在哪」，跑完換回就刪；
//! 跑到一半被砍時沒人換，記號留著。之後不一定回到合併那格（按〔送回去修〕、換步驟表版本），所以開分支、等檢查、取回、合併
//! 四格開頭都叫 `undo_killed`，拿掉任一處 `tests/github_rerun.rs` 的「從別格接著走」會紅。
//!
//! 記號在＝那次跑到一半：這時不會有等檢查那格做到一半的 `refs/foreman/handing`，一起收掉，不然那格會照它退錯地方。
//!
//! 記號是測試碰得到的檔：不見、內容不對、分支名不合格、那個提交不存在，一律當沒有它，不出錯。這時那份可能還切在別條，
//! 靠推分支、等檢查、取回、合併各自認分支（`not_on_work_branch`）停下。開分支不認：那時走到它，AI 那份會換成別條的內容，
//! 舊的那份改名留著；要換版本、被中斷、記號不見三件同時發生，不處理。

use super::branch::PREFIX;
use crate::workspace::git::{Git, clear_locks};
use crate::workspace::{
    REF_AI_HEAD, REF_HANDING, branch, drop_ref, git_dir, head, read_ref, remove_tree,
};
use std::path::Path;

/// 記號的檔名（控制程式那份的 `.git/` 底下）：工作分支、那一版、那時的 `REF_AI_HEAD`，各一行。
pub const RERUN_FILE: &str = "foreman-rerun";

/// 重跑檢查之前記下現在在工作分支 `b` 的 `at`。
pub fn write(control: &Path, b: &str, at: &str) -> Result<(), String> {
    let ai = read_ref(control, REF_AI_HEAD)?.unwrap_or_default();
    let note = git_dir(control).join(RERUN_FILE);
    std::fs::write(&note, format!("{b}\n{at}\n{ai}\n"))
        .map_err(|e| format!("寫不進 {}：{e}", note.display()))
}

/// 本來就不在算刪好；被換成資料夾也刪得掉。
pub fn clear(control: &Path) -> Result<(), String> {
    remove_tree(&git_dir(control).join(RERUN_FILE))
}

/// 上一次重跑檢查跑到一半被砍、沒人換回的：照跑之前記的換回去，不然測試多存的提交會被當成別人推的，每次按都停。
/// 之後 AI 又交過新的（`REF_AI_HEAD` 變了）就不照舊的換，只刪記號。
/// 換到一半失敗的（磁碟滿之類）回錯、留著記號；分支那時多半已經切好，下一次只會刪記號、不再換檔，檔由取回、合併自己對齊。
pub fn undo_killed(control: &Path) -> Result<(), String> {
    let note = git_dir(control).join(RERUN_FILE);
    // 只讀一般的檔：被換成管道時，讀會一直等下去。
    let there = std::fs::symlink_metadata(&note);
    if there.is_ok() {
        drop_ref(control, REF_HANDING)?;
    }
    let plain = there.is_ok_and(|m| m.is_file());
    let Some(text) = plain.then(|| std::fs::read_to_string(&note).ok()).flatten() else {
        return clear(control);
    };
    let ai = read_ref(control, REF_AI_HEAD)?.unwrap_or_default();
    // 要是工作分支的名字：記號被改成 `main` 時，`checkout -B main` 會動到本機的主分支。
    if let [b, from, then] = text.split('\n').take(3).collect::<Vec<_>>()[..]
        && then == ai
        && b.starts_with(PREFIX)
        && (Git::local(control).args(["check-ref-format", "--branch", b]))
            .output()?
            .code
            == 0
        && read_ref(control, &format!("{from}^{{commit}}"))?.is_some()
    {
        put_branch_back(control, b, from)?;
    }
    clear(control)
}

/// 測試把控制程式那份切到別條、或多存了提交：換回工作分支 `b` 的 `at`。本來就在那裡回 `None`，換過回那時切在哪。
/// 不能用 `update-ref HEAD`：切到主分支時，移的會是本機的主分支。拿掉這段，之後 `merge.rs` 的 `catch_up` 會照切走的分支推。
pub fn put_branch_back(control: &Path, b: &str, at: &str) -> Result<Option<String>, String> {
    let now = branch(control)?;
    if now.as_deref() == Some(b) && head(control)? == at {
        return Ok(None);
    }
    clear_locks(&git_dir(control))?;
    Git::local(control)
        .args(["checkout", "-q", "-f", "-B", b, at])
        .run()?;
    Git::local(control).args(["clean", "-ffdq"]).run()?;
    Ok(Some(on(now)))
}

/// 不在工作分支上時停下的原因。
pub fn not_on_work_branch(control: &Path) -> Result<String, String> {
    Ok(format!(
        "{}，沒有往下：照這樣會存錯、推錯分支。多半是上一次檢查跑到一半被中斷，測試切走了。\
         在那個資料夾切回 {PREFIX} 開頭的那條分支，再按〔放行重跑〕。",
        off_branch(control)?
    ))
}

/// 沒切在工作分支上的那半句：資料夾在哪、現在切在哪。
pub(super) fn off_branch(control: &Path) -> Result<String, String> {
    Ok(format!(
        "控制程式那份（{}）沒有切在工作分支上（現在{}）",
        control.display(),
        on(branch(control)?)
    ))
}

fn on(branch: Option<String>) -> String {
    branch.map_or("不在任何分支上".to_string(), |b| format!("切在 {b}"))
}
