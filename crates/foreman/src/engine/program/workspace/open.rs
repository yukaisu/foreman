//! `open-workspace`：開這件工作的兩份資料夾，照最新的主分支（有遠端照遠端，沒遠端照使用者本機的主分支）。
//!
//! 已經有控制程式那份：
//! - 分支開過了（`refs/foreman/base` 在；改版把工作退到前面才會）：只把 AI 那份換成分支現況、過。舊的 AI 那份改名留著不刪，
//!   裡面可能有還沒取回的。
//! - 還沒開分支：抓最新的主分支、切過去，AI 那份換新。
//!
//! 第一次：`git clone --template= --no-checkout <你的 repo>` 到暫存名（同一顆磁碟 git 自己用硬連結，舊紀錄不多占空間）→
//! 有遠端就把 origin 改成登記的網址、抓主分支 → 切到它 → 有子模組或 Git LFS 就停下（還不支援）→
//! 讀你 repo 的 `user.name`、`user.email` 存進這份（沒有就停下寫怎麼設）→ 你全域略過的檔抄進 `.git/info/exclude`
//! （之後不再讀家目錄，常駐服務裡跑也一樣）→ 換名到位 → AI 那份換新。換名之前被砍，暫存名的半份下次刪掉重來。

use super::super::Mark;
use super::super::message::{ProgramOrder, ProgramOutcome};
use super::branch::PREFIX;
use super::{broken, need};
use crate::cmd_job::shell_word;
use crate::engine::program::github::is_ancestor;
use crate::workspace::git::{Git, clear_locks};
use crate::workspace::{self, REF_BASE, clear_under, git_dir, main_ref, pin, read_ref, renew_ai};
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
        if read_ref(control, REF_BASE)?.is_some() {
            renew_ai(control, ai, &tag, true, mark)?;
            return Ok(passed());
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

/// 抓主分支最新的那一顆到 `main_ref`。沒遠端時 origin 是你本機的 repo，抓的是你本機的主分支。
pub(crate) fn fetch_main(control: &Path, branch: &str) -> Result<(), String> {
    let name = main_ref(branch);
    // 記號底下多一層時抓不下來；被換成指到別的 ref 時，抓下來會寫到那邊去（那邊可能是工作分支）。先整理好再抓。
    clear_under(control, &name)?;
    if let Some(now) = read_ref(control, &name)? {
        pin(control, &name, &now)?;
    }
    Git::remote(control)
        .args(["fetch", "-q", "--no-tags", "origin"])
        .arg(format!("+refs/heads/{branch}:{name}"))
        .run()
        .map(|_| ())
}

/// 抓主分支，接著校正工作分支的起點（`settle_base`）。
pub(crate) fn fetch_main_and_settle(control: &Path, branch: &str) -> Result<(), String> {
    fetch_main(control, branch)?;
    settle_base(control, branch).map_err(|e| format!("主分支抓到了，工作分支的起點對不回來：{e}"))
}

/// 工作分支的起點不見、或不在主分支的歷史裡（跑測試時被動過、又中途被停掉，來不及放回去）：用跟主分支分岔的那顆重記。
/// 主分支要剛抓過才算得準，所以不公開，外面只叫得到上面那支。
/// 主分支已經併進來過的，重記的會是併進來那顆，比原本的新：卡上「主分支也改了這個檔」可能少標、壓提交時接在較新的那顆後面。
fn settle_base(control: &Path, branch: &str) -> Result<(), String> {
    if !workspace::branch(control)?.is_some_and(|b| b.starts_with(PREFIX)) {
        return Ok(());
    }
    let main = main_ref(branch);
    if let Some(base) = read_ref(control, REF_BASE)?
        && is_ancestor(control, &base, &main)?
    {
        return Ok(());
    }
    clear_under(control, REF_BASE)?;
    let fork = Git::local(control)
        .args(["merge-base", &main, "HEAD"])
        .run()?
        .line();
    pin(control, REF_BASE, &fork)
}

/// 分支開過、起點卻不見，又不能在這裡抓主分支時，停下的原因：附一行貼了就補得回來的指令。
/// 指令先拿掉兩個記號再抓，跟 `fetch_main` 同一個理由。放在中間獨立一行：`foreman job show` 會在最後一行接上版本。
pub(crate) fn base_gone(control: &Path, branch: &str) -> String {
    let git = format!("git -C {}", shell_word(&control.to_string_lossy()));
    let name = main_ref(branch);
    let main = shell_word(&name);
    let below = shell_word(&format!("{name}/"));
    let spec = shell_word(&format!("+refs/heads/{branch}:{name}"));
    format!(
        "工作分支開過了，foreman 那份資料夾裡記的起點卻不見了，AI 會看不到這次改了什麼，所以沒往下做。\n\
         在終端機貼這行補回來：\n\
         {git} for-each-ref --format='option no-deref%0adelete %(refname)' {REF_BASE}/ {main} {below} | {git} update-ref --stdin \
         && {git} fetch -q origin {spec} \
         && {git} update-ref --no-deref {REF_BASE} \"$({git} -c core.commitGraph=false merge-base {main} HEAD)\"\n\
         貼完再按〔重試〕；要放棄也先貼這行，不然還沒推的改動會一起刪掉。"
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
