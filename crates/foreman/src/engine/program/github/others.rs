//! PR 裡哪些提交不是控制程式推的：沒經過推上去前那道金鑰檢查，剛推上來時也沒經過程式審查。合併卡照這份清單分兩格寫「沒審過」與
//! 「別人推的」（收進來審過的），合併那格照這份清單查金鑰（`merge.rs`）。誰推的不分：同事、你編輯器裡的 AI、你自己推的都算。
//!
//! 審過沒（`OtherCommit::seen`）：在 `refs/foreman/collected`（取回那格上次過的時候在哪一版）的歷史裡，而且這份表會收
//! （`take_in`，見 `github::takes_in`）。會收的表取回之後一定走過審程式才回得到等檢查，所以取回過就算。每次都照記號重算、不沿用舊值：
//! 收到一半被砍、換過步驟表都不會把沒審過的算成審過。合併卡照它分格。
//! 還要在控制程式那份 HEAD 的歷史裡：記號在專案的測試碰得到的地方，跑完會寫回（`run_checks.rs` 的 `go`），來不及寫回的靠這道，
//! 還沒收進來的不會因為記號被動過就算審過。收進來的那一刻另外再比一次（`merge.rs` 的 `point_head`）：記號不在收之前的歷史裡就刪掉，
//! 全部重審。
//!
//! 怎麼認（不看作者名字，那個誰都能填）：PR 那一版的歷史裡有、控制程式那份 HEAD 的歷史裡沒有，也不在主分支上的。
//! 控制程式推過的（含它自己併主分支做出的那個）都在它 HEAD 的歷史裡，自動扣掉。
//!
//! 清單要累積（`before`）：跟主分支衝突、AI 解完之後，控制程式那份接在別人的提交後面，單靠上面的減法會變 0 個，
//! 提醒就自己消失。所以上次記的、現在還在 PR 歷史裡的留著；從 PR 拿掉的才不見。
//!
//! 別人在 GitHub 按〔Update branch〕做出的合併提交算一個，它帶進來的主分支提交不算（所以本機的主分支要先抓新的）。

use super::super::workspace::open::fetch_main;
use super::{Step, have, is_ancestor};
use crate::outbound::diff;
use crate::store::OtherCommit;
use crate::workspace::git::Git;
use crate::workspace::{REF_COLLECTED, head, lossy, main_ref, read_ref};
use std::path::Path;

/// 標題最多留幾個字：卡片上一個提交一兩行放得下，提交說明第一段寫成一大篇的也不會把資料檔與畫面撐大。
/// 有人反映標題被切掉、看不出是哪個提交時再加大。
const TITLE: usize = 200;

/// 算一次清單（舊的在前、不重複）。`take_in` 是派工單帶的「這份表收不收」。`at` 要在控制程式那份裡，主分支要剛抓過。
pub(crate) fn list(
    control: &Path,
    main: &str,
    at: &str,
    before: &[OtherCommit],
    take_in: bool,
) -> Result<Vec<OtherCommit>, String> {
    let mut out = Vec::new();
    for c in before {
        if have(control, &c.sha)? && is_ancestor(control, &c.sha, at)? {
            let mut c = c.clone();
            // 換版前記的沒有檔名，補算（合併提交本來就空，多算一次也是空的）。
            if c.files.is_empty() {
                (c.files, c.cut) = files_of(control, &c.sha)?;
            }
            out.push(c);
        }
    }
    // 不扣 `REF_BASE`，理由見 `outbound/diff.rs` 檔頭的範圍。
    let not = ["HEAD".to_string(), main_ref(main)];
    for sha in diff::commits(control, at, &not)?.into_iter().rev() {
        if !out.iter().any(|c| c.sha == sha) {
            let title = title(control, &sha)?;
            let (files, cut) = files_of(control, &sha)?;
            out.push(OtherCommit {
                sha,
                title,
                files,
                cut,
                seen: false,
            });
        }
    }
    let collected = read_ref(control, REF_COLLECTED)?;
    for c in &mut out {
        c.seen = match &collected {
            Some(to) if take_in => is_ancestor(control, &c.sha, to)? && in_ours(control, &c.sha)?,
            _ => false,
        };
    }
    Ok(out)
}

/// 同 `list`，`at` 不在控制程式那份 HEAD 的歷史裡（有別人推的）時先抓一次主分支。等檢查那格用；合併那格每輪開頭就抓過。
pub(crate) fn fetch_then_list(
    control: &Path,
    main: &str,
    at: &str,
    before: &[OtherCommit],
    take_in: bool,
) -> Result<Vec<OtherCommit>, Step> {
    if !in_ours(control, at).map_err(Step::Flaky)? {
        fetch_main(control, main)?;
    }
    list(control, main, at, before, take_in).map_err(Step::Flaky)
}

/// 這個提交在不在控制程式那份 HEAD 的歷史裡：在＝控制程式推的、或已經收進它那份（AI 改得到）。
pub(crate) fn in_ours(control: &Path, commit: &str) -> Result<bool, String> {
    Ok(have(control, commit)? && is_ancestor(control, commit, &head(control)?)?)
}

/// 一個提交最多記幾個檔名：給 AI 知道看哪裡，不是清單。再多只會把資料檔與題目撐大。
const FILES: usize = 20;

/// 這個提交改到哪些檔、是不是沒列完（舊的檔名與新的檔名都算）：跟第一個上一個比，沒有上一個的全部算新加；兩個上一個的 `diff-tree` 不列、
/// 回空的（跟第一個比會列出整段主分支）。檔名是外面來的，控制字元換成空白，免得在題目裡多出一行。
fn files_of(control: &Path, sha: &str) -> Result<(Vec<String>, bool), String> {
    let out = Git::content(
        control,
        &[
            "diff-tree",
            "-r",
            "--root",
            "--no-commit-id",
            "--name-only",
            "-z",
        ],
    )
    .arg(sha)
    .run()?;
    let all = out.nul_split();
    let clean = |p: &[u8]| lossy(p).replace(|c: char| c.is_control(), " ");
    let files = all.iter().take(FILES).map(|p| clean(p)).collect();
    Ok((files, all.len() > FILES))
}

/// 提交說明的第一段：控制字元換成空白（會印在終端機），切到 `TITLE` 個字。
fn title(control: &Path, sha: &str) -> Result<String, String> {
    let line = Git::local(control)
        .args(["log", "-1", "--format=%s", sha])
        .run()?
        .line();
    Ok(line
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(TITLE)
        .collect())
}
