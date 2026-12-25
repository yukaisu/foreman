//! `open-workspace`：開這件工作的兩份資料夾，照最新的主分支（有遠端照遠端，沒遠端照使用者本機的主分支）。
//!
//! 已經有控制程式那份：
//! - 分支開過了（`refs/foreman/base` 在；改版把工作退到前面才會）：只把 AI 那份換成分支現況、過。舊的 AI 那份改名留著不刪，
//!   裡面可能有還沒取回的。
//! - 分支開過、起點卻不見（`lost_base`）：停下，附一行補回來的指令（記號清不掉時不附，改寫要先處理哪個位置）。
//! - 還沒開分支：抓最新的主分支、切過去，AI 那份換新。
//!
//! 第一次：`git clone --template= --no-checkout <你的 repo>` 到暫存名（同一顆磁碟 git 自己用硬連結，舊紀錄不多占空間）→
//! 有遠端就把 origin 改成登記的網址、抓主分支 → 切到它 → 有子模組或 Git LFS 就停下（還不支援）→
//! 讀你 repo 的 `user.name`、`user.email` 存進這份（沒有就停下寫怎麼設）→ 你全域略過的檔抄進 `.git/info/exclude`
//! （之後不再讀家目錄，常駐服務裡跑也一樣）→ 換名到位 → AI 那份換新。換名之前被砍，暫存名的半份下次刪掉重來。

use super::super::Mark;
use super::super::message::{ProgramOrder, ProgramOutcome};
use super::branch::PREFIX;
use super::{broken, need, rerun_mark};
use crate::cmd_job::shell_word;
use crate::engine::program::github::is_ancestor;
use crate::workspace::git::{Git, clear_locks};
use crate::workspace::{
    self, REF_BASE, REF_BRANCH_DONE, clear_under, git_dir, head, main_ref, pin, read_ref, renew_ai,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ws = match need(order) {
        Ok(ws) => ws,
        Err(o) => return Ok(o),
    };
    let (control, ai, p) = (&ws.control, &ws.ai, &ws.project);
    let tag = format!("r{}", order.run);
    if git_dir(control).is_dir() {
        clear_locks(&git_dir(control))?;
        // 換步驟表版本會退到這格：AI 那份照現在的 HEAD 換掉之前，先還原成跑測試之前的樣子。
        if let Some(why) = rerun_mark::undo_or_say(control)? {
            return Ok(broken(why));
        }
        if read_ref(control, REF_BASE)?.is_some() {
            renew_ai(control, ai, &tag, true, mark)?;
            return Ok(passed());
        }
        if lost_base(control)? {
            return Ok(broken(base_gone(control, &p.branch)));
        }
        fetch_main(control, &p.branch)?;
        mark("open:fetched")?;
        checkout_main(control, &p.branch)?;
        mark("open:checked-out")?;
        renew_ai(control, ai, &tag, false, mark)?;
        return Ok(passed());
    }
    let repos = control.parent().ok_or("控制程式那份沒有上層資料夾")?;
    std::fs::create_dir_all(repos)
        .map_err(|e| format!("建不了放控制程式那份的 {}：{e}", repos.display()))?;
    let name = control.file_name().ok_or("控制程式那份沒有名字")?;
    let mut prefix = name.to_os_string();
    prefix.push(".new-");
    workspace::remove_prefixed(repos, &repos.join(&prefix))?;
    let mut tmp_name = prefix;
    tmp_name.push(&tag);
    let tmp = repos.join(tmp_name);
    Git::local(repos)
        .args(["clone", "-q", "--template=", "--no-checkout"])
        .arg(&p.path)
        .arg(&tmp)
        .run()?;
    mark("open:cloned")?;
    if let Some(remote) = &p.remote {
        Git::local(&tmp)
            .args(["remote", "set-url", "--", "origin", remote])
            .run()?;
    }
    fetch_main(&tmp, &p.branch)?;
    mark("open:fetched")?;
    checkout_main(&tmp, &p.branch)?;
    mark("open:checked-out")?;
    if let Some(why) = unsupported(&tmp)? {
        std::fs::remove_dir_all(&tmp).map_err(|e| format!("刪不掉 {}：{e}", tmp.display()))?;
        return Ok(broken(why));
    }
    let repo = Path::new(&p.path);
    for key in ["user.name", "user.email"] {
        let value = Git::user(repo).args(["config", "--get", key]).output()?;
        if value.code != 0 || value.line().is_empty() {
            std::fs::remove_dir_all(&tmp).map_err(|e| format!("刪不掉 {}：{e}", tmp.display()))?;
            return Ok(broken(format!(
                "你的 repo {} 讀不到 {key}，控制程式存提交要用它：在 repo 裡跑 git config {key} \"…\"（或設在全域），再按再試",
                p.path
            )));
        }
        Git::local(&tmp)
            .args(["config", key, &value.line()])
            .run()?;
    }
    copy_excludes(repo, &tmp)?;
    workspace::ensure_excluded(&git_dir(&tmp))?;
    mark("open:configured")?;
    // 控制程式那份整個不見、紀錄還在的：是舊的那份的，不能拿來還原新的。
    workspace::remove_tree(&rerun_mark::note_of(control))?;
    std::fs::rename(&tmp, control)
        .map_err(|e| format!("控制程式那份換不上去 {}：{e}", control.display()))?;
    mark("open:placed")?;
    renew_ai(control, ai, &tag, false, mark)?;
    Ok(passed())
}

fn passed() -> ProgramOutcome {
    ProgramOutcome::Passed {
        facts: BTreeMap::new(),
        pr: None,
    }
}

/// 抓主分支之前整理它的記號：底下多一層時抓不下來；被換成指到別的 ref 時，抓下來會寫到那邊去（那邊可能是工作分支）。
fn tidy_main(control: &Path, branch: &str) -> Result<(), String> {
    let name = main_ref(branch);
    clear_under(control, &name)?;
    if let Some(now) = read_ref(control, &name)? {
        pin(control, &name, &now)?;
    }
    Ok(())
}

/// 抓主分支最新的那一顆到 `main_ref`。沒遠端時 origin 是你本機的 repo，抓的是你本機的主分支。
pub(crate) fn fetch_main(control: &Path, branch: &str) -> Result<(), NoMain> {
    let name = main_ref(branch);
    tidy_main(control, branch).map_err(|e| NoMain::Settle(format!("主分支的記號整理不了：{e}")))?;
    Git::remote(control)
        .args(["fetch", "-q", "--no-tags", "origin"])
        .arg(format!("+refs/heads/{branch}:{name}"))
        .run()
        .map(|_| ())
        .map_err(NoMain::Fetch)
}

/// `fetch_main`、`fetch_main_and_settle` 沒做成的三種。會重試的呼叫者要分開：後面兩種直接停。
pub(crate) enum NoMain {
    /// 抓不到主分支：再試可能就好。
    Fetch(String),
    /// 主分支的記號整理不了、或抓到了起點卻對不回來：全在本機算，再試一樣，要人看。
    Settle(String),
    /// 主分支跟這件工作沒有共同的起點（主分支的歷史被整個換掉）：要人看。放棄收尾的說法不同（`tidy.rs`），所以分開。
    Unrelated,
}

impl From<NoMain> for String {
    fn from(e: NoMain) -> String {
        match e {
            NoMain::Fetch(why) | NoMain::Settle(why) => why,
            NoMain::Unrelated => "工作分支的起點對不回來：主分支跟這件工作沒有共同的起點，多半是主分支的歷史被整個換掉。\
             主分支換回來之後按〔重試〕；不換回來就按〔放棄〕，照新的主分支重開一件"
                .to_string(),
        }
    }
}

/// 抓主分支，接著校正工作分支的起點（`settle_base`）。
pub(crate) fn fetch_main_and_settle(control: &Path, branch: &str) -> Result<(), NoMain> {
    fetch_main(control, branch)?;
    settle(control, branch)
}

/// 只校正起點。主分支要剛抓過才算得準：只給自己先抓過、中間還要看校正之前的起點的放棄收尾用（`tidy.rs`），別的叫上面那支。
pub(super) fn settle(control: &Path, branch: &str) -> Result<(), NoMain> {
    match settle_base(control, branch) {
        Ok(true) => Ok(()),
        Ok(false) => Err(NoMain::Unrelated),
        Err(e) => Err(NoMain::Settle(format!("工作分支的起點對不回來：{e}"))),
    }
}

/// 工作分支的起點不見、或不是跟主分支分岔的那顆（跑測試時被動過、又中途被停掉，來不及放回去）：用分岔的那顆重記。
/// 只看「在不在主分支的歷史裡」不夠：記到主分支別的提交上，壓成一個提交時會把別人的改動倒退回去、或算成這件的。
/// 主分支併進來過、或整條工作分支已經合進主分支的，分岔的那顆會往前跑，原本的起點本來就比它舊：這時比它舊的都放過，
/// 被移到更舊的認不出來；要重記的話會比原本的新，卡上「主分支也改了這個檔」可能少標、壓提交時接在較新的那顆後面。
/// 主分支要剛抓過才算得準，所以不公開，外面叫的是上面兩支。主分支跟這件沒有共同的起點回 `false`。
fn settle_base(control: &Path, branch: &str) -> Result<bool, String> {
    if !workspace::branch(control)?.is_some_and(|b| b.starts_with(PREFIX)) {
        return Ok(true);
    }
    let main = main_ref(branch);
    let fork = Git::local(control)
        .args(["merge-base", &main, "HEAD"])
        .output()?;
    if fork.code == 1 {
        return Ok(false);
    }
    if fork.code != 0 {
        return Err(format!(
            "git merge-base 失敗（結束碼 {}）：{}",
            fork.code,
            fork.stderr.trim()
        ));
    }
    let fork = fork.line();
    if let Some(base) = read_ref(control, REF_BASE)?
        && (base == fork
            || (fork_moved(control, &main, &fork)? && is_ancestor(control, &base, &fork)?))
    {
        return Ok(true);
    }
    clear_under(control, REF_BASE)?;
    pin(control, REF_BASE, &fork).map(|()| true)
}

/// 分岔的那顆不是一開始那顆了：主分支併進來過（工作分支自己的提交裡有合併的），或工作分支整條都在主分支上了。
fn fork_moved(control: &Path, main: &str, fork: &str) -> Result<bool, String> {
    let merges = Git::local(control)
        .args(["rev-list", "--merges", "-n1", "HEAD", "--not", main, "--"])
        .run()?;
    Ok(!merges.line().is_empty() || head(control)? == fork)
}

/// 分支開過（`branch-done` 在）、起點卻不見。這時不能當成還沒開分支往下做：會把工作分支換回主分支、改動不見。
pub(crate) fn lost_base(control: &Path) -> Result<bool, String> {
    Ok(read_ref(control, REF_BASE)?.is_none() && read_ref(control, REF_BRANCH_DONE)?.is_some())
}

/// 分支開過、起點卻不見，又不能在這裡抓主分支時，停下的原因：附一行貼了就補得回來的指令。
/// 先把鎖檔、兩個記號底下多一層的清掉，貼的那行才寫得進去。清不掉（位置被換成捷徑）就不附指令：照貼會寫到捷徑指的那邊。
/// 指令先拿掉兩個記號再抓，跟 `fetch_main` 同一個理由（`for-each-ref` 給了主分支那個名字，底下多一層的也會列到）。
/// 放在中間獨立一行：`foreman job show` 會在最後一行接上版本。
pub(crate) fn base_gone(control: &Path, branch: &str) -> String {
    let name = main_ref(branch);
    let tidied = clear_locks(&git_dir(control))
        .and_then(|_| clear_under(control, REF_BASE))
        .and_then(|()| clear_under(control, &name));
    let lost = "工作分支開過了，foreman 那份資料夾裡記的起點卻不見了，AI 會看不到這次改了什麼，所以沒往下做。";
    if let Err(e) = tidied {
        return format!(
            "{lost}\n要先處理這個才補得回來：{e}。\n\
             處理好再按〔重試〕。"
        );
    }
    let git = format!("git -C {}", shell_word(&control.to_string_lossy()));
    let main = shell_word(&name);
    let spec = shell_word(&format!("+refs/heads/{branch}:{name}"));
    format!(
        "{lost}\n\
         在終端機貼這行補回來：\n\
         {git} for-each-ref --format='option no-deref%0adelete %(refname)' {REF_BASE}/ {main} | {git} update-ref --stdin \
         && {git} fetch -q origin {spec} \
         && {git} update-ref --no-deref {REF_BASE} \"$({git} -c core.commitGraph=false merge-base {main} HEAD)\"\n\
         貼完再按〔重試〕。"
    )
}

pub(crate) fn checkout_main(control: &Path, branch: &str) -> Result<(), String> {
    Git::local(control)
        .args(["checkout", "-q", "-f", "-B", branch])
        .arg(main_ref(branch))
        .run()
        .map(|_| ())
}

/// 用到子模組或 Git LFS 的 repo 還不支援：回停下的原因。
fn unsupported(control: &Path) -> Result<Option<String>, String> {
    if control.join(".gitmodules").exists() {
        return Ok(Some(
            "這個 repo 用到子模組（.gitmodules），控制程式還不支援，停下".to_string(),
        ));
    }
    let files = Git::local(control)
        .args(["ls-files", "-z"])
        .run()?
        .nul_split();
    for f in files {
        if f == b".gitattributes" || f.ends_with(b"/.gitattributes") {
            let path = control.join(workspace::lossy(&f));
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            if text.contains("filter=lfs") {
                return Ok(Some(format!(
                    "這個 repo 用到 Git LFS（{} 寫了 filter=lfs），控制程式還不支援，停下",
                    workspace::lossy(&f)
                )));
            }
        }
    }
    Ok(None)
}

/// 你全域略過的檔（`core.excludesFile`，沒設就 `~/.config/git/ignore`）抄進控制程式那份的 `.git/info/exclude`。
/// 找不到那個檔不算錯（沒設過）。
fn copy_excludes(repo: &Path, control: &Path) -> Result<(), String> {
    let set = Git::user(repo)
        .args(["config", "--get", "--path", "core.excludesFile"])
        .output()?;
    let file: Option<PathBuf> = if set.code == 0 && !set.line().is_empty() {
        Some(PathBuf::from(set.line()))
    } else {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
        base.map(|b| b.join("git").join("ignore"))
    };
    let text = match file.map(std::fs::read) {
        Some(Ok(t)) => t,
        _ => return Ok(()),
    };
    let info = git_dir(control).join("info");
    std::fs::create_dir_all(&info).map_err(|e| format!("建不了 {}：{e}", info.display()))?;
    std::fs::write(info.join("exclude"), text)
        .map_err(|e| format!("寫不進 {}：{e}", info.join("exclude").display()))
}
