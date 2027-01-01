//! `collect-changes`：把 AI 那份的改動放進控制程式那份，存成工作分支上的一個提交，算改了幾行。
//!
//! 順序（改之前先讀）：
//! 0. 合併那格重跑檢查被砍、沒換回的先換回（`rerun_mark.rs`）。
//! 1. `base` 不在（表裡沒有開分支那格）→ 沒做完：不擋的話會存進主分支。跟推進分支放同一個函式。
//!    沒切在工作分支上（換不回來時）也停：推進的是 HEAD，會把 AI 的改動存進別條，之後推分支還說過。
//! 2. 有 `MERGE_HEAD`（合併到一半）→ 也先停：控制程式那份不留合到一半的狀態（等檢查與合併遇到的衝突記在 `refs/foreman/merging`）。
//!    接著收拾推分支壓成一顆停在一半留下的記號（`push.rs` 的 `settle_squash`）：不收的話下一步會說 AI 那份沒跟上。說不出發生什麼就停。
//! 3. `ai-head`（AI 那份上次跟哪一顆同步）不是現在這顆：它的上一顆是現在這顆＝上次存好提交、推進分支之前被砍，接著推完；
//!    不是＝控制程式那份往前走過（例如把主分支併進來）、AI 那份沒跟上 → 沒做完。不擋的話，取回會把別人的改動倒退回去。
//!    有 `refs/foreman/merging`（等檢查或合併那格遇到文字衝突、交給 AI 解）：HEAD 的第二個上一個提交已經是它＝上次存好、推進之後被砍，
//!    刪掉它當沒有；不然重算當時兩邊合起來的內容（`merge_tree`），跟 `ai-tree`（AI 那份從哪份內容開始改的）比：
//!    一樣 → 衝突真的交到 AI 手上：衝突的檔裡還有衝突記號（`markers`）→ 不過（照取回那格的 `on_fail` 退回實作），列檔名與第幾行；
//!    `ai-tree` 是這件自己的內容 → 沒交到：刪掉它、照一般改動存，之後那兩格會再交一次；
//!    都不是 → 分不出來，停下寫怎麼繼續（`cannot_tell`），什麼都不動。
//!    不比就存成併過主分支的話，git 之後不再比主分支那些改動，AI 那份沒有的檔合進去就等於刪掉。
//! 4. 存 AI 那份的內容（`workspace::snapshot`）。要存成併過主分支時拿 `ai-tree` 當起點：放在被忽略資料夾裡的檔要起點有它才會收，
//!    HEAD 還沒有主分支剛帶進來的那些；其他時候拿 HEAD。
//!    有帶不走的檔（超過 50 MB、特殊檔、另開的 repo）→ 不過，逐個列出，
//!    照步驟表退給 AI 或停下等你。
//!    派工單帶了 AI 寫的 PR 標題（專案登記過格式）而標題不合 → 也不過：這時還沒跑檢查，AI 只要重寫說明。
//!    跟第 3 步的衝突記號、搬不了的檔一起錯時，原因接在一起一次講：退回的次數共用，分兩次講會白用掉一次。
//! 5. 內容跟現在一樣（而且不是合到一半）就不提交，只把控制程式那份的檔對齊分支（上次可能被砍在推進分支之後、換檔之前）；不一樣：
//!    `commit-tree` → 先記 `ai-head` 再推進分支 → 控制程式那份 `reset --hard`、`clean`（不清被忽略的，編譯結果留著）。先推進分支再記 `ai-head` 的話，被砍在中間下次會被第 3 步當成沒跟上。
//!    合到一半時多帶 `merging` 當第二個上一個提交（內容跟現在一樣也照存：AI 全選這件的寫法也要記下主分支併進來了），推進之後才刪 `merging`。
//! 6. 改了幾行（`changed_lines`）＝`diff --numstat <main_ref>...HEAD` 的加加刪：三個點從分岔那點算，之後把主分支併進來
//!    也不會算到別人的。二進位一個算 `BINARY_LINES`，只改權限的一個算 1。repo 的 `.gitattributes` 不看：文字檔標成 `-diff` 照實數行。
//!    副檔名不在 `git.rs` 的 `NOT_TEXT` 上的檔夾了 NUL 也照實數行。
//!    算之前先抓一次主分支：起點記在控制程式那份，專案的測試碰得到。抓不到就停下；改動已經存好，重來走第 5 步「內容沒變」，不會多一個提交。
//! 7. 表的 `sets` 有列 `outside`、`scope_note` 才算有沒有超出小修的範圍（`out_of_scope`）：這時還沒推上 GitHub。
//!    `sets` 另列了 `ui_changed` 的，改到畫面不算超出、只交有沒有改到：後面有一格拍改完的畫面，合併前看得到。
//!    一般工作沒有 `outside`、`scope_note`，只列 `ui_changed`。
//!    沒列的（換版前開的工作）沒有那一格，照舊停。沒登記哪些檔算畫面兩種都停。
//!    專案登記的檢查腳本也算超出：合進去之後每一件工作都照新的那版判紅綠。只認登記的那一個檔，它再叫起來的認不出。
//!    有列 `guarded` 才交同一種檔是哪幾個（`judging_files`）：一般工作不擋，只在開著〔做到好〕時停在合併。
//!    有列 `ci_files` 的，`.github/` 不算進 `guarded`：推之前有一關給使用者看，推得上去的都看過了，合併時不為它再停。
//!    這時交改動的指紋，有改到的另交給卡片看的內容（`ci.rs`）。
//! 8. 要回「過」了：會收別人提交的表（派工單的 `take_in`）記 `refs/foreman/collected`＝HEAD；不分表都刪 `refs/foreman/handing`。

use super::super::github::title;
use super::super::message::{ProgramOrder, ProgramOutcome};
use super::super::run_checks::git_path;
use super::super::{BackgroundDone, Mark};
use super::branch::PREFIX;
use super::open::{base_gone, fetch_main, lost_base};
use super::tidy::fetch_cmd;
use super::{CI_DIR, broken, ci, need, no_control, ready, rerun_mark};
use crate::cmd_job::shell_word;
use crate::guard::prints::AGAIN;
use crate::store::Project;
use crate::workspace::git::Git;
use crate::workspace::merge_tree::{markers, merge_tree, still_marked, unlike_both};
use crate::workspace::{
    BINARY_LINES, REF_AI_HEAD, REF_AI_TREE, REF_BASE, REF_COLLECTED, REF_HANDING, REF_MERGING,
    branch, changed_paths, delete_ref, git_dir, head, main_ref, parent_of, read_ref, set_ref,
    snapshot, tree_of,
};
use foreman_core::table::{CI_FILES, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// 交回的資料名（步驟表 `sets` 要列）。
pub const CHANGED_LINES: &str = "changed_lines";
/// 改到小修不能改的地方沒有，與給人看的為什麼停、程式在哪（三行，畫面照行拆：為什麼、在哪、抓回你的 repo 的指令）。
pub const OUTSIDE: &str = "outside";
pub const SCOPE_NOTE: &str = "scope_note";
/// 有沒有改到專案登記的畫面檔。
pub const UI_CHANGED: &str = "ui_changed";
/// 改到決定檢查怎麼跑的檔（`.github/` 底下、專案登記的檢查腳本）是哪幾個；沒改到是空字串。
/// 步驟表另列了 `ci_files` 的只算檢查腳本（見檔頭第 7 點）。
/// 〔做到好〕靠它停在合併（`store/grant.rs` 的 `through_stop`）。
pub const GUARDED: &str = "guarded";

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<BackgroundDone, String> {
    let mut done = BackgroundDone::from(take(order, mark)?);
    if let (ProgramOutcome::Passed { facts, .. }, Some(ws)) = (&done.outcome, &order.workspace)
        && matches!(facts.get(CI_FILES), Some(Value::Str(s)) if !s.is_empty())
    {
        let note = ci::note(&ws.control, &ws.project.branch)?;
        done.ci = Some(serde_json::to_string(&note).map_err(|e| e.to_string())?);
    }
    Ok(done)
}

#[expect(
    clippy::too_many_lines,
    reason = "收回改動的每一步都留記號，被砍掉重來照這個順序認做到哪"
)]
fn take(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ws = match need(order) {
        Ok(ws) => ws,
        Err(o) => return Ok(o),
    };
    let (control, ai, p) = (&ws.control, &ws.ai, &ws.project);
    if !git_dir(control).is_dir() {
        return Ok(no_control(control, "取回"));
    }
    if let Some(why) = ready(ws)? {
        return Ok(broken(why));
    }
    if lost_base(control)? {
        return Ok(broken(base_gone(control, &p.branch)));
    }
    if read_ref(control, REF_BASE)?.is_none() {
        return Ok(broken(
            "工作分支還沒開：步驟表在取回之前要有開分支那格（open-branch），不然改動會存進主分支",
        ));
    }
    if !branch(control)?.is_some_and(|b| b.starts_with(PREFIX)) {
        return Ok(broken(rerun_mark::not_on_work_branch(control)?));
    }
    if git_dir(control).join("MERGE_HEAD").exists() {
        return Ok(broken("控制程式那份合併到一半，先處理完合併再取回"));
    }
    // 推分支壓成一顆停在一半、接著被送回去修：先補完或收掉，不然下面會說 AI 那份沒跟上。
    // 補完時記下的步驟名是推分支的（`push:squash-ai-head`）：做的是推分支那一步，被砍在這裡重來一樣補得完。
    if let super::super::github::push::Settled::Unclear(why) =
        super::super::github::push::settle_squash(control, mark)?
    {
        return Ok(broken(why));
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
    // PR 標題不合專案的格式：沒有別的錯時等下面的檔都看過才退。
    let title = order.said_title.as_ref().and_then(title::refuse);
    let mut merging = read_ref(control, REF_MERGING)?;
    if let Some(m) = &merging
        && crate::engine::program::github::is_ancestor(control, m, &now)?
    {
        // 主分支那個提交已經在這件的歷史裡：上次存好兩個上一個的提交、推進分支之後、刪 ref 之前被砍，
        // 或之後主分支改回去、合併那格沒衝突就併完了。用不到了。
        delete_ref(control, REF_MERGING)?;
        merging = None;
    }
    let head_tree = tree_of(control, &now)?;
    let given = read_ref(control, REF_AI_TREE)?.unwrap_or_else(|| head_tree.clone());
    let mut conflicted = Vec::new();
    if let Some(m) = &merging {
        let merged = merge_tree(control, &now, m)?;
        if given == merged.tree {
            conflicted = merged.text;
        } else if given == head_tree {
            delete_ref(control, REF_MERGING)?;
            merging = None;
        } else {
            return Ok(broken(cannot_tell(control, ai, [&now, m, &given])?));
        }
    }
    if merging.is_some() {
        let left = markers_left(control, ai, &now, &conflicted)?;
        if !left.is_empty() {
            return Ok(back(
                format!(
                    "跟主分支衝突的檔還留著衝突記號：{}。讀懂兩邊、改成對的樣子，把 <<<<<<< 到 >>>>>>> 那幾行整理掉再交",
                    left.join("、")
                ),
                title,
            ));
        }
    }
    let from = if merging.is_some() {
        &given
    } else {
        &head_tree
    };
    let snap = snapshot(control, ai, from)?;
    mark("collect:snapshot")?;
    if !snap.stuck.is_empty() {
        let list: Vec<String> = snap
            .stuck
            .iter()
            .map(crate::workspace::Stuck::say)
            .collect();
        return Ok(back(
            format!(
                "有 {} 個檔搬不了：{}。不用送出去就刪掉或寫進 .gitignore",
                snap.stuck.len(),
                list.join("、")
            ),
            title,
        ));
    }
    if let Some(reason) = title {
        return Ok(ProgramOutcome::Failed { pr: None, reason });
    }
    if snap.tree != head_tree || merging.is_some() {
        let mut message = format!(
            "{}\n\n{} 第 {} 次\n",
            ws.title.trim(),
            order.step_name,
            order.entry
        );
        // 合到一半（等檢查或合併那格遇到衝突時記的 refs/foreman/merging）：主分支那個提交當第二個上一個，這件之後就包含它。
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
            .signed_as(Path::new(&p.path))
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
    fetch_main(control, &p.branch)
        .map_err(|e| format!("改動已經存好，算行數前抓不到主分支：{}", String::from(e)))?;
    mark("collect:fetched")?;
    let mut facts = BTreeMap::new();
    if order.sets.iter().any(|s| s == CHANGED_LINES) {
        let lines = changed_lines(control, &p.branch)?;
        facts.insert(
            CHANGED_LINES.to_string(),
            Value::Int(i64::try_from(lines).unwrap_or(i64::MAX)),
        );
    }
    let asks_ci = order.sets.iter().any(|s| s == CI_FILES);
    if asks_ci {
        let print = ci::fingerprint(control, &p.branch)?;
        facts.insert(CI_FILES.to_string(), Value::Str(print));
    }
    if order.sets.iter().any(|s| s == GUARDED) {
        let paths = changed_paths(control, &p.branch)?;
        let (ci, script) = judging_files(&paths, p.checks.as_deref().map(git_path).as_deref());
        let ci = if asks_ci { Vec::new() } else { ci };
        facts.insert(
            GUARDED.to_string(),
            Value::Str(names(&[ci, script].concat())),
        );
    }
    let shots_later = order.sets.iter().any(|s| s == UI_CHANGED);
    if shots_later || order.sets.iter().any(|s| s == OUTSIDE || s == SCOPE_NOTE) {
        // 改動已經存好才判：沒登記停下時，AI 寫的不會不見，登記完重試就接著走。
        let Some(ui) = &p.ui_paths else {
            return Ok(broken(ui_not_registered(p, control, order.job)));
        };
        let checks = p.checks.as_deref().map(git_path);
        let paths = changed_paths(control, &p.branch)?;
        let seen = on_screen(&paths, ui);
        let stops: &[&str] = if shots_later { &[] } else { &seen };
        let why = out_of_scope(&paths, checks.as_deref(), stops);
        facts.insert(UI_CHANGED.to_string(), Value::Bool(!seen.is_empty()));
        facts.insert(OUTSIDE.to_string(), Value::Bool(why.is_some()));
        let why = match why {
            Some(why) => why,
            None => format!(
                "這次共改了 {} 行（加的與刪的都算）",
                changed_lines(control, &p.branch)?
            ),
        };
        let b = branch(control)?.unwrap_or_default();
        facts.insert(
            SCOPE_NOTE.to_string(),
            Value::Str(format!(
                "{why}\n分支 {b}，在 {}\n{}",
                control.display(),
                fetch_cmd(&p.path, control, &b, &b)
            )),
        );
        facts.retain(|k, _| order.sets.contains(k));
    }
    // 會收的表之後一定走過審程式才回得到等檢查：到這一版為止的提交都算會被審到（`github/others.rs` 的 `seen`）。
    // 停下、不過都走不到這裡，不記。
    if ws.take_in {
        set_ref(control, REF_COLLECTED, &head(control)?)?;
    }
    // 取回過＝已經交回，等檢查那格的復原用不到它了；留著，下次會退錯。
    delete_ref(control, REF_HANDING)?;
    mark("collect:seen")?;
    Ok(ProgramOutcome::Passed { facts, pr: None })
}

/// 退回 AI；標題也不合的話接在後面一起講。
fn back(reason: String, title: Option<String>) -> ProgramOutcome {
    ProgramOutcome::Failed {
        pr: None,
        reason: match title {
            Some(t) => format!("{reason}。另外，{t}"),
            None => reason,
        },
    }
}

/// 改到小修不能改的地方：回給人看的原因，沒有回 `None`。`.github/` 先看（推上去 GitHub 就可能照新的跑），
/// 再看登記的檢查腳本（`checks`，已經整理成 git 印的樣子），最後看畫面（`seen`，`on_screen` 挑的；改到畫面不停的表給空的）。
fn out_of_scope(paths: &[String], checks: Option<&str>, seen: &[&str]) -> Option<String> {
    let (ci, script) = judging_files(paths, checks);
    if !ci.is_empty() {
        return Some(format!(
            "改到 GitHub 自動檢查的設定：{}。推上去 GitHub 就可能照新的跑，所以還沒推",
            names(&ci)
        ));
    }
    if !script.is_empty() {
        return Some(format!(
            "改到這個專案登記的檢查腳本：{}。合進去之後每一件工作都照新的檢查，小修不能改它。還沒推上 GitHub",
            names(&script)
        ));
    }
    (!seen.is_empty()).then(|| format!("改到畫面：{}。還沒推上 GitHub", names(seen)))
}

/// 改到的檔裡，專案登記成畫面的那幾個。`/` 結尾是整個資料夾，其他是那個檔；
/// 登記資料夾時漏了 `/` 也當整個資料夾（不然這道檢查默默失效）。
pub(in crate::engine::program) fn on_screen<'a>(
    paths: &'a [String],
    ui: &[String],
) -> Vec<&'a str> {
    let hit = |p: &str| {
        ui.iter().any(|u| {
            let rest = p.strip_prefix(u.strip_suffix('/').unwrap_or(u));
            rest.is_some_and(|r| r.starts_with('/') || (r.is_empty() && !u.ends_with('/')))
        })
    };
    paths
        .iter()
        .map(String::as_str)
        .filter(|p| hit(p))
        .collect()
}

/// 決定檢查怎麼跑的檔：`.github/` 底下的、登記的那支腳本（`checks`）。比的是整件工作跟主分支的差別，前幾輪改到的也算。
pub(in crate::engine::program) fn judging_files<'a>(
    paths: &'a [String],
    checks: Option<&str>,
) -> (Vec<&'a str>, Vec<&'a str>) {
    let all = || paths.iter().map(String::as_str);
    (
        all().filter(|p| p.starts_with(CI_DIR)).collect(),
        all().filter(|p| Some(*p) == checks).collect(),
    )
}

/// 超出範圍的原因最多列幾個檔名：卡上只要看得出是哪一類，全部的檔在分支上看得到。常常要去翻分支才知道改到哪時再加大。
const MAX_NAMES: usize = 5;

/// 檔名是 AI 取的：換行這類字元換成空白，不然 `scope_note` 照行拆時，後兩行（在哪、照貼的指令）會變成檔名裡的字。
pub(super) fn names(paths: &[&str]) -> String {
    let shown: Vec<String> = (paths.iter().take(MAX_NAMES))
        .map(|p| p.replace(|c: char| c.is_control(), " "))
        .collect();
    let shown = shown.join("、");
    match paths.len() {
        0..=MAX_NAMES => shown,
        n => format!("{shown} 等 {n} 個檔"),
    }
}

/// 專案沒登記哪些檔算畫面：不當成沒有畫面，停下並印能直接貼的兩行（照現在登記的內容再登記一次，多帶一樣）。
/// 指令開頭用正在跑的這支、也帶資料檔：測試環境裡直接打 `foreman` 會叫到平常用的那支、改到那邊的登記。
fn ui_not_registered(p: &Project, control: &Path, job: crate::store::JobId) -> String {
    let me =
        std::env::current_exe().map_or("foreman".to_string(), |e| shell_word(&e.to_string_lossy()));
    let db = control
        .parent()
        .and_then(|d| d.to_str())
        .and_then(|d| d.strip_suffix("-repos"))
        .map_or(String::new(), |db| format!(" --db {}", shell_word(db)));
    let set = p.set_words().join(" ");
    format!(
        "專案 {} 還沒登記哪些檔算畫面，不知道這次有沒有改到。改動已經存好，登記完再試就接著走。兩行選一行：\n\
         沒有畫面的專案：{me} project {set} --no-ui{db}\n\
         有畫面的（web/ 換成這個專案的，好幾個用逗號隔開）：{me} project {set} --ui-paths web/{db}\n\
         登記完：{me} job retry {job} --seen <{me} job show {job}{db} 印的版本號>{db}",
        p.name
    )
}

/// 合到一半時當初衝突的那幾個文字檔（`files`），AI 那份裡還有衝突記號的：「路徑 第 N 行」。
/// 記號多長照 `now` 那一版（`markers`）；檔被刪掉、讀不到（二進位）的不算。
fn markers_left(
    control: &Path,
    ai: &Path,
    now: &str,
    files: &[String],
) -> Result<Vec<String>, String> {
    let mut left = Vec::new();
    for (path, marks) in files.iter().zip(markers(control, now, files)?) {
        let Ok(bytes) = std::fs::read(ai.join(path)) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        if let Some(n) = text
            .lines()
            .position(|l| marks.iter().any(|k| l.starts_with(k)))
        {
            left.push(format!("{path} 第 {} 行", n + 1));
        }
    }
    Ok(left)
}

/// `merging` 在，`ai-tree`（`given`）卻不是兩邊合起來的內容、也不是這件自己的：為什麼停、怎麼繼續。
/// 正常走不到，留給換版前就解到一半的、記號被別的程式動過的。還有沒解完的檔就列出來：查 AI 那份現在的，
/// 不照重算出來衝突的檔找，重算的本來就跟當初不同，會漏。
fn cannot_tell(control: &Path, ai: &Path, [now, m, given]: [&str; 3]) -> Result<String, String> {
    let snap = snapshot(control, ai, given)?;
    let files = unlike_both(control, now, m, &snap.tree)?;
    let left = still_marked(control, now, control, &snap.tree, &files)?;
    let left: Vec<&str> = left.iter().map(String::as_str).collect();
    let go_on = format!(
        "git -C {} update-ref -d {REF_MERGING}",
        shell_word(&control.to_string_lossy())
    );
    let ai = ai.display();
    Ok(if left.is_empty() {
        format!(
            "分不出 AI 那份有沒有主分支的改動，先不存。看過 {ai} 的改動沒問題，就跑 {go_on} ，再{AGAIN}：\
             這一輪當一般改動存，之後會再跟主分支比一次"
        )
    } else {
        format!(
            "分不出 AI 那份有沒有主分支的改動，先不存；這幾個檔還有衝突記號：{}。到 {ai} 整理掉，再{AGAIN}；\
             那幾行本來就該在的話，跑 {go_on} ，再{AGAIN}",
            names(&left)
        )
    })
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
    let out = Git::content(control, &["diff", "--numstat", "-z"])
        .arg(format!("{}...HEAD", main_ref(main)))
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
