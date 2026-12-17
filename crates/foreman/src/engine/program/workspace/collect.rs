//! `collect-changes`：把 AI 那份的改動放進控制程式那份，存成工作分支上的一個提交，算改了幾行。
//!
//! 順序（改之前先讀）：
//! 1. `base` 不在（表裡沒有開分支那格）→ 沒做完：不擋的話會存進主分支。跟推進分支放同一個函式。
//! 2. 有 `MERGE_HEAD`（合併到一半）→ 也先停：控制程式那份不留合到一半的狀態（合併那格的衝突記在 `refs/foreman/merging`）。
//! 3. `ai-head`（AI 那份上次跟哪一顆同步）不是現在這顆：它的上一顆是現在這顆＝上次存好提交、推進分支之前被砍，接著推完；
//!    不是＝控制程式那份往前走過（例如把主分支併進來）、AI 那份沒跟上 → 沒做完。不擋的話，取回會把別人的改動倒退回去。
//!    有 `refs/foreman/merging`（合併那格遇到文字衝突、交給 AI 解）：HEAD 的第二個上一個提交已經是它＝上次存好、推進之後被砍，
//!    刪掉它當沒有；不然重算當時衝突的檔（`merge_tree`），AI 那份這些檔裡還有一行以 `<<<<<<< `、`>>>>>>> ` 開頭 → 不過
//!    （照取回那格的 `on_fail` 退回實作），列檔名與第幾行。
//! 4. 存 AI 那份的內容（`workspace::snapshot`）；有帶不走的檔（超過 50 MB、特殊檔、另開的 repo）→ 不過，逐個列出，
//!    照步驟表退給 AI 或停下等你。
//! 5. 內容跟現在一樣（而且不是合到一半）就不提交，只把控制程式那份的檔對齊分支（上次可能被砍在推進分支之後、換檔之前）；不一樣：
//!    `commit-tree` → 先記 `ai-head` 再推進分支 → 控制程式那份 `reset --hard`、`clean`（不清被忽略的，編譯結果留著）。先推進分支再記 `ai-head` 的話，被砍在中間下次會被第 3 步當成沒跟上。
//!    合到一半時多帶 `merging` 當第二個上一個提交（內容跟現在一樣也照存：AI 全選這件的寫法也要記下主分支併進來了），推進之後才刪 `merging`。
//! 6. 改了幾行（`changed_lines`）＝`diff --numstat origin/<主分支>...HEAD` 的加加刪：三個點從分岔那點算，之後把主分支併進來
//!    也不會算到別人的。二進位一個算 `BINARY_LINES`，只改權限的一個算 1。

use super::super::Mark;
use super::super::message::{ProgramOrder, ProgramOutcome};
use super::{broken, need};
use crate::workspace::git::{Git, clear_locks};
use crate::workspace::merge_tree::{MARKERS, merge_tree};
use crate::workspace::{
    BINARY_LINES, REF_AI_HEAD, REF_AI_TREE, REF_BASE, REF_MERGING, delete_ref, git_dir, head,
    parent_of, read_ref, set_ref, snapshot, tree_of,
};
use foreman_core::table::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// 交回的資料名（步驟表 `sets` 要列）。
pub const CHANGED_LINES: &str = "changed_lines";

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ws = match need(order) {
        Ok(ws) => ws,
        Err(o) => return Ok(o),
    };
    let (control, ai, p) = (&ws.control, &ws.ai, &ws.project);
    if !git_dir(control).is_dir() {
        return Ok(broken(
            "還沒有控制程式那份：步驟表在取回之前要有開資料夾那格（open-workspace）",
        ));
    }
    clear_locks(&git_dir(control))?;
    if read_ref(control, REF_BASE)?.is_none() {
        return Ok(broken(
            "工作分支還沒開：步驟表在取回之前要有開分支那格（open-branch），不然改動會存進主分支",
        ));
    }
    if git_dir(control).join("MERGE_HEAD").exists() {
        return Ok(broken("控制程式那份合併到一半，先處理完合併再取回"));
    }
    let now = head(control)?;
    let Some(ai_head) = read_ref(control, REF_AI_HEAD)? else {
        return Ok(broken(
            "不知道 AI 那份跟哪一顆同步（沒有 refs/foreman/ai-head），先重做開分支那格",
        ));
    };
    if ai_head != now {
        if parent_of(control, &ai_head)?.as_deref() == Some(now.as_str()) {
            // 上次存好提交、記好 ai-head，推進分支之前被砍：接著推完。ai-tree 可能還沒記（被砍在兩個 ref 中間），
            // 照 ai-head 補上：下一格開始前的還原照它，停在舊內容會把實作倒退（tests/workspace_crash.rs 比兩個 ref）。
            set_ref(control, REF_AI_TREE, &tree_of(control, &ai_head)?)?;
            advance(control, &now, &ai_head, mark)?;
        } else {
            return Ok(broken(
                "控制程式那份往前走過，AI 那份沒跟上：先把 AI 那份換成控制程式那份的現況再取回，不然會把別人的改動倒退回去",
            ));
        }
    }
    let now = head(control)?;
    let mut merging = read_ref(control, REF_MERGING)?;
    if let Some(m) = &merging
        && crate::engine::program::github::is_ancestor(control, m, &now)?
    {
        // 主分支那個提交已經在這件的歷史裡：上次存好兩個上一個的提交、推進分支之後、刪 ref 之前被砍，
        // 或之後主分支改回去、合併那格沒衝突就併完了。用不到了。
        delete_ref(control, REF_MERGING)?;
        merging = None;
    }
    if let Some(m) = &merging {
        let left = markers_left(control, ai, &now, m)?;
        if !left.is_empty() {
            return Ok(ProgramOutcome::Failed {
                pr: None,
                reason: format!(
                    "跟主分支衝突的檔還留著衝突記號：{}。讀懂兩邊、改成對的樣子，把 <<<<<<< 到 >>>>>>> 那幾行整理掉再交",
                    left.join("、")
                ),
            });
        }
    }
    let snap = snapshot(control, ai, &tree_of(control, &now)?)?;
    mark("collect:snapshot")?;
    if !snap.stuck.is_empty() {
        let list: Vec<String> = snap.stuck.iter().map(|s| s.say()).collect();
        return Ok(ProgramOutcome::Failed {
            pr: None,
            reason: format!(
                "有 {} 個檔搬不了：{}。不用送出去就刪掉或寫進 .gitignore",
                snap.stuck.len(),
                list.join("、")
            ),
        });
    }
    if snap.tree != tree_of(control, &now)? || merging.is_some() {
        let mut message = format!(
            "{}\n\n{} 第 {} 次\n",
            ws.title.trim(),
            order.step_name,
            order.entry
        );
        // 合到一半（合併那格遇到衝突時記的 refs/foreman/merging）：主分支那個提交當第二個上一個，這件之後就包含它。
        let mut parent_args = vec!["-p".to_string(), now.clone()];
        if let Some(m) = &merging {
            parent_args.extend(["-p".to_string(), m.clone()]);
            message.push_str(&format!(
                "併進主分支 {}，衝突由 AI 解\n",
                &m[..m.len().min(7)]
            ));
        }
        let commit = Git::local(control)
            .arg("commit-tree")
            .arg(&snap.tree)
            .args(&parent_args)
            .args(["-F", "-"])
            .input(message.into_bytes())
            .run()?
            .line();
        mark("collect:committed")?;
        set_ref(control, REF_AI_HEAD, &commit)?;
        mark("collect:ai-head-only")?;
        set_ref(control, REF_AI_TREE, &snap.tree)?;
        mark("collect:ai-head")?;
        advance(control, &now, &commit, mark)?;
        if merging.is_some() {
            delete_ref(control, REF_MERGING)?;
            mark("collect:merged-in")?;
        }
    } else {
        // 內容沒變：上次可能在推進分支之後、換檔之前被砍，控制程式那份的檔還是舊的。一律對齊分支（沒變的檔不重寫）。
        sync(control)?;
    }
    let mut facts = BTreeMap::new();
    if order.sets.iter().any(|s| s == CHANGED_LINES) {
        let lines = changed_lines(control, &p.branch)?;
        facts.insert(
            CHANGED_LINES.to_string(),
            Value::Int(i64::try_from(lines).unwrap_or(i64::MAX)),
        );
    }
    Ok(ProgramOutcome::Passed { facts, pr: None })
}

/// 合到一半時當初衝突的那幾個文字檔（`now` 跟主分支 `m` 重算一次），AI 那份裡還有衝突記號的：「路徑 第 N 行」。
/// 只看檔頭的兩種開頭（`MARKERS`）；檔被刪掉、讀不到（二進位）的不算。
fn markers_left(control: &Path, ai: &Path, now: &str, m: &str) -> Result<Vec<String>, String> {
    let merged = merge_tree(control, now, m)?;
    let mut left = Vec::new();
    for path in &merged.text {
        let Ok(bytes) = std::fs::read(ai.join(path)) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        if let Some(n) = text
            .lines()
            .position(|l| MARKERS.iter().any(|k| l.starts_with(k)))
        {
            left.push(format!("{path} 第 {} 行", n + 1));
        }
    }
    Ok(left)
}

/// 工作分支從 `from` 推進到 `to`，控制程式那份的檔跟著換（被忽略的留著）。
fn advance(control: &Path, from: &str, to: &str, mark: Mark) -> Result<(), String> {
    Git::local(control)
        .args(["update-ref", "-m", "foreman collect", "HEAD", to, from])
        .run()?;
    mark("collect:advanced")?;
    sync(control)?;
    mark("collect:synced")
}

/// 控制程式那份的檔對齊分支現在那顆：改過的換回、多的刪掉，被忽略的（編譯結果）留著。
fn sync(control: &Path) -> Result<(), String> {
    Git::local(control).args(["reset", "-q", "--hard"]).run()?;
    Git::local(control).args(["clean", "-ffdq"]).run()?;
    Ok(())
}

/// 從跟主分支分岔那點算起，工作分支改了幾行（見檔頭第 6 點）。
pub fn changed_lines(control: &Path, main: &str) -> Result<u64, String> {
    let out = Git::local(control)
        .args(["diff", "--numstat", "-z", "--no-renames"])
        .arg(format!("origin/{main}...HEAD"))
        .run()?;
    let mut total = 0u64;
    for row in out.nul_split() {
        let text = String::from_utf8_lossy(&row);
        let mut parts = text.splitn(3, '\t');
        let (add, del) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        total += match (add.parse::<u64>(), del.parse::<u64>()) {
            (Ok(0), Ok(0)) => 1,
            (Ok(a), Ok(d)) => a + d,
            _ => BINARY_LINES,
        };
    }
    Ok(total)
}
