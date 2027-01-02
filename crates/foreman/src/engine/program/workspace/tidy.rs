//! `tidy-dropped`：放棄的工作的收尾，分兩段。第一段關掉開著的 PR、把還沒推的改動存起來（之後找得回）：只有你看得到的專案
//! 推到 GitHub 上這件工作的分支，別人也看得到的存成這台的一個檔、不推；記下兩份資料夾存好那一刻的樣子（`left.rs`），交回 `todo`；資料夾不刪。巡查滿 `KEEP`（一天）後帶 `delete` 再派一次（第二段）：
//! 資料夾跟記下的一樣才刪，不一樣就停下、資料夾一直留著。派工單沒有 `dropped` 那格（舊的）當成第一段，只存、不刪。
//! 不是步驟表的動作（放棄的工作在資料檔裡已經是取消，不能再走格子）：不在動作清單上，只有巡查的工人層派得到它
//! （`worker/watch.rs` 的 `tidy_round`），步驟表寫這個名字照樣報「沒有這個動作」。
//!
//! 順序（改之前先讀；每一步都先查再做，被砍掉重來不會做出兩份；每一步之後 `mark`）：
//! 第一段：
//! 0. AI 那份（或它的舊份）變成捷徑：什麼都不動、交 `retry`，捷徑拿掉後自己接著收（第二段也是）。
//!    專案的測試在控制程式那份裡跑，可能把它切走：跑到一半被砍的照 `rerun_mark` 還原，還原不了的關完 PR 就卡住；這件自己的分支剛好一條、
//!    現在這裡又沒有別的提交的，指回去（`back_to_work_branch`，不動資料夾裡的檔）。其他的不動，第 2 步會卡住。
//!    git 設定照登記的整理回來（`workspace::own_config`）；整理不了、連現在在哪一版都讀不出來的，第 1 步之後就卡住。
//!    做完、問 GitHub 之前量一次兩份資料夾的樣子寫進 `<keep>.left.json` 的 `first`（同一次放棄已經量過就沿用）：
//!    斷線那段時間改的不會被當成原本就有的。量不出來的先記著，關完 PR 就卡住；寫不進去的關完 PR 交 `retry`。
//! 1. 有 PR 就 `gh pr view`，不管資料檔記的是什麼狀態（可能是假的或舊的）：先認是不是這件的（分支名對得上；控制程式那份
//!    不在、讀不到自己的分支名時照命名規則認，`branch::named_for`），不是的不碰。是的 → 開著就 `gh pr close`（不刪分支、不留言），
//!    只有讀不到自己的分支名、紀錄又寫已合併的不關（認不準）；已合併、已關掉照實記；
//!    那張不是已合併的（號碼是別人的、找不到、關掉了）→ 照分支名找自己合併過的那張（`own_merged`），找到就不把分支推回去；
//!    合進的不是登記的主分支 → 當成沒合過、記已關掉（主分支上沒有這件的改動，2b 照樣把改動推回工作分支）；
//!    開 PR 那格可能開好了還沒交結果就被收掉：分支推上去過的，再用分支名查一次開著的來關（`opened_unseen`）。
//!    三種不查：已經合併的（不會再開一張）、遠端同名分支跟自己的分岔時（是別人的）、這件沒有自己的提交（不會有自己的 PR）。
//!    GitHub 回找不到這個 PR 當成沒有要關的，往下走（repo 被刪、換名時 gh 回的字沒驗過，認不出就當連不上、5 分鐘後再試）。`mark("tidy:pr")`。專案的遠端不是 GitHub → 沒有 PR 可關。
//! 2. 分支開過（`refs/foreman/base`、`branch-done` 讀得到一個，`opened`；都讀不到、卻看得出開過的 → 卡住，不能當成沒開過直接刪，
//!    `lost_base`；控制程式那份整個不見、AI 那份或舊份還在 → 卡住）。控制程式那份裡的記號專案的測試都碰得到，
//!    「有沒有還沒推的」只跟這一次剛抓的主分支比，不信記著的起點。先過這幾道，過不了的都卡住、什麼都不推：
//!    - 切在這件自己的分支上。
//!    - 抓得到主分支（起點最後才校正，前面幾道要看校正之前的）。抓不到時：沒有遠端、或遠端上沒有這條主分支 → 卡住（再試一樣）；
//!      連得上、上面也有 → 那份有記號壞掉的卡住、寫是哪一個（`rerun_mark::broken_ref`）；其他 → 再試。
//!    - 上次取回的那一版（`ai-head`）在分支裡。分支被退回去的接回來；分岔、內容又不一樣的卡住。
//!    - 開分支做完了。沒做完（`branch-done` 不在、分支上沒有自己的提交）、AI 那份又有東西、或留著舊份的，可能是計畫草稿，不能推。
//!    - 分支不是停在主分支後來拿掉的那一版（推上去等於把拿掉的東西放回 GitHub）。
//!
//!    a. 先記下存之前的 HEAD（`refs/foreman/tidy-from`，已經有就沿用）。舊份（`j<工作>.kept-*`，`renew_ai` 換新 AI 那份時改名留著的）
//!    由舊到新：內容跟它自己的 HEAD 那顆（K0）、`base` 或分支上（`base..HEAD`）某一版一樣就是取回過、不存
//!    （舊份自己的 HEAD 停在它被複製出來那時，取回不會動它）；不一樣存成 K1（上一顆是 K0），再用一個
//!    「內容照 HEAD、兩個上一顆（HEAD、K1）」的提交接進分支——分支最前面的內容不會倒退成舊份的。讀不到 K0 → 上一顆改用 `base`。
//!    AI 那份有沒取回的改動（取回過、分支上卻找不到那個內容的也算，`unsaved`）→ 存成一個提交接在 HEAD 後面。每存一個 `mark("tidy:saved")`。重來時認得做過：舊份看
//!    `base..HEAD` 的提交訊息裡有沒有它的名字，AI 那份看快照是不是已經是 HEAD 的內容。
//!    b. PR 已合併、存之前的 HEAD 在合併的那一版的歷史裡、2a 沒存出新提交 → 不用推（GitHub 合併後自動刪掉的分支不推回去）。
//!    HEAD 在剛抓的主分支歷史裡 → 沒有東西要推。不在：看遠端同名分支——就是 HEAD、或 HEAD 是它的祖先（同事在 PR 上多推過）→ 不用推。
//!    其他的都有東西要推，先問誰看得到（`github/seen.rs`，每次當場問、不記住）：
//!    - 別人也看得到（公開、內部、不止一個帳號、有邀請中的、GitHub 回沒權限或找不到、遠端不在 GitHub）→ 存成這台的檔
//!      `<keep>-<放棄的時間>.bundle`（`save_here`，只裝主分支沒有的提交），不推，下面分岔、拿掉的提交、`.github/`、金鑰那幾道都不走
//!      （推上去才要查）。先清上次留下的半份與鎖檔；檔已經在（同一次放棄重試）→ 裡面那一顆在 HEAD 的歷史裡才重存，接不上的卡住、不蓋。
//!      先試寫 1 MB，寫不進去（硬碟已經滿、沒權限）→ 再試；之後 git 才回錯（含打包到一半才滿）、`verify` 沒過 → 卡住。`mark("tidy:saved-here")`。
//!      派工單沒有 `dropped` 那格（升級前排的）→ 沒地方放，卡住、不推。
//!    - 問不到（連不上、`gh` 沒登入或沒裝）→ 再試，不推也不存。
//!    - 只有你看得到：遠端同名分支不在、或是 HEAD 的祖先 → 推（只往前推）；兩邊分岔 → 卡住。
//!      收進來過的別人的提交、你又從 PR 拿掉的（`push::taken_out`）→ 不推、卡住。
//!      要推的改到 `.github/`、GitHub 上還沒有 → 不推、卡住、資料夾留著（`ci::not_yet_pushed`；所有步驟表都這樣，使用者看過也不推）。
//!      推之前交給送出前的關口（`outbound::push`）：查到金鑰、家目錄路徑、email → 不推、卡住、資料夾留著；
//!      gitleaks 逾時 → 再試；其他沒查完（沒給 gitleaks、被換過、讀不懂）→ 卡住。`mark("tidy:pushed")`。
//!
//!    c. 專案沒有遠端（只登記本機 repo）：不推。控制程式那份的 origin 就是你的 repo，只讀地抓同名分支來比：
//!    HEAD 是它的祖先或就是它 → 照刪；不是 → 卡住，印要留時自己抓的指令。控制程式不寫你的 repo。
//! 3. 核對再寫 `left`（`settle_left`）：AI 那份、舊份再看一次有沒有還沒存的，控制程式那份的 HEAD 是不是剛存好的那顆；
//!    這一輪存成檔的，檔裡那一顆也要就是 HEAD（記進 `left.bundle`）。不是就回第 2 步，最多 3 次，還在變交 `retry`。都存了：AI 那份與舊份的內容用剛才那次算的，工作分支用現在的，
//!    控制程式那份的操作紀錄多出來的只有存的時候寫的才用現在的；其他一律用 `first` 的（存不了的東西途中動過，第二段會比出來停下）。
//!    沒開過分支的（計畫階段）沒有東西要存，`left` 就是 `first`。
//! 4. 刪掉 `refs/foreman/tidy-deleting`，交 `todo`，`facts` 帶 `tidy_saved`（東西現在在哪、怎麼拿回來）。第一段沒有刪資料夾的程式。
//!
//! 第二段（`delete_if_as_left`）：不關 PR、不抓主分支、不連 GitHub。只整理本機的 git 設定（整理不了就卡住），然後：
//! 1. 三種資料夾都不在 → 只剩暫存處，清完交 `done`。控制程式那份不在、記的卻是在 → 卡住。
//! 2. 有 `tidy-deleting`、AI 那份不在、記的是在 → 上次比過、刪到一半被砍，接著刪。其他情況有這個記號，先刪掉再從頭比。
//! 3. 有程式在兩份裡（讀 `/proc`，列不出來也算）→ 交 `todo`、不帶 `tidy_saved`，巡查往後 5 分鐘。
//! 4. 重量一次跟 `left` 整份一樣（存成檔的，檔裡那一顆與整個檔的雜湊也要一樣：`left::bundle_seal`）→ 寫 `tidy-deleting` → `workspace::remove_copies`（AI 那份、控制程式那份、`.kept-` 舊份、暫存處、
//!    歸屬記號，`cleanup:ai`、`cleanup:control`）→ 刪 `.left.json` → `done`「兩份資料夾已刪」。
//! 5. 不一樣（含存好的檔不見了、裡面換成別的）、記下的樣子讀不懂、不見、不是這次放棄的 → `stuck`，原因寫哪一份哪裡不一樣，
//!    資料夾都留著，什麼都不存。存好的檔兩段都不刪：放棄錯了拿回來用。
//!
//! 結果一律交「過」，`facts` 帶 `tidy_state`（`todo`／`done`／`retry`／`stuck`）、`tidy_detail`（給人看的那句）、
//! `tidy_pr`（這次看到 PR 已關掉或已合併才有）、`tidy_saved`（第一段存好時）。連不上、`gh` 沒登入或沒裝 → `retry`（不附刪除指令：沒推的可能還沒推）；
//! 再試也一樣的 → `stuck`，附要留的指令與自己刪的指令。
//!
//! 之後要做「放棄後復原」的線注意：收完資料夾就不在了，GitHub 上的分支（或這台存好的檔）還在；開工作不能指定分支，另開一件是從最新的主分支重做。

use super::super::Mark;
use super::super::github::push::{remote_head, taken_out};
use super::super::github::seen::{Seen, Why, seen_by_others};
use super::super::github::{
    NoMode, Step, fetch_branch, gh_json, gh_ok, have, is_ancestor, mode_of, short,
};
use super::super::message::{OrderDropped, OrderPr, OrderWorkspace, ProgramOrder, ProgramOutcome};
use super::branch::{PREFIX, named_for};
use super::left::{self, AI, CONTROL, Content, Froms, Shape, present};
use super::open::{NoMain, fetch_main, settle};
use super::{
    CI_DIR, MERGED, PrNow, PrState, ci, merged_own, merged_with, need, origin_url, pr_now,
    rerun_mark,
};
use crate::build_sweep;
use crate::github::gh::Gh;
use crate::outbound::{self, Ci, Sent};
use crate::store::{PrEnd, TidyState};
use crate::workspace::git::Git;
use crate::workspace::{
    self, Places, REF_AI_HEAD, REF_AI_TREE, REF_BASE, REF_BRANCH_DONE, REF_MERGING, REF_PLACING,
    branch, git_dir, head, own_config, read_ref, set_ref, snapshot, tree_of,
};
use foreman_core::table::Value;
use std::collections::BTreeMap;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 這個動作的名字（不在動作清單上，見檔頭）。
pub const ACTION: &str = "tidy-dropped";
/// 結果 `facts` 的三個鍵（工人層照這三個讀，`watch.rs`）。
pub const STATE: &str = "tidy_state";
pub const DETAIL: &str = "tidy_detail";
pub const PR: &str = "tidy_pr";
/// 第一段存好時交回的那句（東西現在在哪、怎麼拿回來）：巡查記進 `tidies.saved`，從那一刻起算 `KEEP`。
pub const SAVED: &str = "tidy_saved";

/// 存好之後資料夾留多久才刪（`Config::tidy_keep` 的預設）。一天：使用者 12-30 定的（按錯了找得回來）。
/// 什麼時候改：使用者說太長佔硬碟、或太短來不及發現時，由他決定。
pub const KEEP: Duration = Duration::from_secs(24 * 60 * 60);
/// 第二段到期時有程式在資料夾裡跑，交回 `todo` 的那句（巡查往後 5 分鐘再看）。
pub const BUSY: &str = "有程式在資料夾裡跑，先不刪";

pub use super::left::left_file;

/// 連不上、沒登入隔多久再派（巡查設定 `Config::tidy_retry` 的預設）。5 分鐘：登入、網路恢復後不用等太久，
/// 一直壞的時候一小時也只打 12 次。之後新首頁有〔重試〕按鈕、或收尾要趕在別的事之前做完時再縮短。
pub const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);
/// 收尾一次做超過這麼久就收掉、當成連不上（`Config::tidy_limit` 的預設）。30 分鐘：正常幾秒做完，`gh` 卡住才會這麼久。
/// 很大的 repo 推一次要超過幾分鐘、常被這個時限打斷時再放寬。
pub const LIMIT: Duration = Duration::from_secs(30 * 60);

/// 存之前的 HEAD（見檔頭第 2a 步）。
const REF_FROM: &str = "refs/foreman/tidy-from";
/// 第二段比過了、正在刪（見檔頭第二段第 2 步）。
const REF_DELETING: &str = "refs/foreman/tidy-deleting";
/// 第一段第 2、3 步最多來回幾次（資料夾一直在變就交 `retry`）。3 次：剛按放棄時 AI 可能正好寫完最後一筆，
/// 重存一兩次就停；超過還在變的多半是有程式一直在寫，再試下去只是佔著收尾工人，交給 5 分鐘後那次。
/// 調大只會讓這種情況多佔一點時間，不影響刪不刪（刪之前第二段照樣整份比過）。
const SETTLE_ROUNDS: u32 = 3;

/// 控制程式那份還原不了時，為什麼停。
const UNSURE: &str = "看不出有沒有還沒推的，不推，資料夾先不刪。";

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<ProgramOutcome, String> {
    let ws = match need(order) {
        Ok(ws) => ws,
        Err(o) => return Ok(o),
    };
    // 資料夾是捷徑：不關 PR、不存、不刪，過幾分鐘再看。走到 `snapshot` 才回錯會變成卡住、之後沒有東西重派。
    for dir in std::iter::once(ws.ai.clone()).chain(kept_copies(&ws.ai, order.job)?) {
        if let Err(why) = workspace::own_dir(&dir) {
            let mins = RETRY_AFTER.as_secs() / 60;
            let detail = format!(
                "{why}，什麼都沒動。把捷徑刪掉、原本的搬回來，{mins} 分鐘內自己接著收；找不到原本的，只刪捷徑就好"
            );
            return Ok(outcome(TidyState::Retry, detail, None));
        }
    }
    // 編輯器拿走、還在整理或還原的那道指令（`cmd_job/loan.rs`）握著同一個鎖：握到整支跑完，不然下面清鎖檔、存舊份
    // 會跟它撞在一起。拿不到、開不了都晚點再收；還沒有 `.git` 的沒有東西要鎖。
    let _loan = if git_dir(&ws.control).is_dir() {
        match workspace::loan_lock(&ws.control) {
            Ok(Some(lock)) => Some(lock),
            held => {
                let mins = RETRY_AFTER.as_secs() / 60;
                let why = match held {
                    Err(e) => e,
                    _ => "這件的程式還在編輯器手上的指令處理中".to_string(),
                };
                let detail = format!("{why}，什麼都沒動；{mins} 分鐘內自己接著收");
                return Ok(outcome(TidyState::Retry, detail, None));
            }
        }
    } else {
        None
    };
    match ws.dropped.as_ref().filter(|d| d.delete) {
        Some(d) => delete_if_as_left(order, ws, d, mark),
        None => save(order, ws, mark),
    }
}

/// 第一段（見檔頭）：關 PR、存，記下樣子，不刪。
#[expect(
    clippy::too_many_lines,
    reason = "收尾照檔頭的步驟走，每一步留記號；前面查到的 PR 決定後面怎麼存"
)]
fn save(order: &ProgramOrder, ws: &OrderWorkspace, mark: Mark) -> Result<ProgramOutcome, String> {
    let mut said: Vec<String> = Vec::new();
    let control = &ws.control;
    // 測試動過控制程式那份、又被砍：先清鎖檔、整理 git 設定，再還原。放在問 PR 之前，才讀得到自己的分支名、關得到自己的 PR；
    // 也放在 `opened` 之前：記號全被刪掉時，還原了才看得出開過分支。還原不了的先記著，關完 PR 才停。
    let mut cannot = None;
    // git 設定整理不了：那份的 git 指令一個都不下（會推到別處、讀到別人的檔），PR 照資料檔記的號碼與命名規則認。
    let mut bad_config = false;
    if git_dir(control).is_dir() {
        cannot = match own_config::point_origin(control, Some(origin_url(ws))) {
            Err(why) => {
                bad_config = true;
                Some(format!("{why}，{UNSURE}"))
            }
            // git 自己做不下去也先記著：直接丟出去的話 PR 沒關、也沒有留法與刪法，之後又不會再派。
            Ok(()) => match rerun_mark::undo(control) {
                // 還原時另存過提交、還沒告訴過使用者的：推的只有工作分支，刪了資料夾就沒了，留著讓他看。
                Ok(Some(why)) => Some(format!("{why}{UNSURE}")),
                Ok(None) => rerun_mark::told(control).map(|t| {
                    format!(
                        "上一次檢查之後，控制程式那份多了不在這件工作裡的提交，還沒提醒過你，不推，資料夾先不刪。{t}\n"
                    )
                }),
                Err(e) => Some(format!(
                    "上一次檢查動過控制程式那份，還原到一半做不下去（{e}），{UNSURE}"
                )),
            },
        };
        if cannot.is_none() && opened(control)? {
            back_to_work_branch(ws, order.job)?;
        }
    }
    // 記下開始存之前的樣子（`first`）：問 GitHub 之前量，斷線那段時間改的才不會被當成原本就有的。還原不了的不量，關完 PR 就停。
    let mut unmeasured = None;
    let mut unwritable = None;
    // 控制程式那份讀不出在哪一版的也不量：關完 PR 就會照原本的那句停下（`head` 那道）。
    // 已經擋下的（含 git 設定整理不了）不下 `git rev-parse`：設定檔被換成管道時 git 會一直等，PR 就關不掉。
    let readable = || !git_dir(control).is_dir() || head(control).is_ok();
    if let Some(d) = &ws.dropped
        && cannot.is_none()
        && readable()
    {
        match left::load(&d.keep) {
            Ok(Some(f)) if f.since == d.since => {}
            // 讀不懂的不蓋掉：可能已經存過一半，重量會把途中改的當成原本就有的。
            Err(why) => unmeasured = Some(why),
            Ok(_) => match measure(ws, order.job, None) {
                Ok(first) => unwritable = left::save(&d.keep, d.since, first, None).err(),
                Err(why) => unmeasured = Some(why),
            },
        }
    }
    // 第 1 步：PR。紀錄不直接信：有 GitHub 可問就一律問，查到是這件的才填 `pr`。沒有 GitHub 可問、紀錄卻寫已合併的當成沒合併。
    let claimed = ws.pr.as_ref().is_some_and(|p| p.state == MERGED);
    let mut pr = (ws.pr.clone()).filter(|_| ws.github.is_none() && !claimed);
    let known = ws.github.as_ref().and_then(|g| g.pr.as_ref());
    let mut seen_pr: Option<PrEnd> = None;
    // 這件的分支名；讀不到（控制程式那份不在、沒切在工作分支上）是 `None`。
    let name = if git_dir(control).is_dir() && !bad_config {
        branch(control)?.filter(|b| named_for(b, order.job))
    } else {
        None
    };
    for look in [Look::Known, Look::MergedByName, Look::OpenByName] {
        let number = match look {
            Look::Known => Ok(known.map(|p| p.number)),
            // 號碼可能記錯，也可能同一條分支另開一張才合：說沒合過之前先找。已經合併的不用再找，只是少問一次。
            Look::MergedByName | Look::OpenByName if bad_config => Ok(None),
            Look::MergedByName if known.is_some() && seen_pr != Some(PrEnd::Merged) => {
                own_merged(ws, name.as_deref())?
            }
            Look::OpenByName if seen_pr != Some(PrEnd::Merged) => opened_unseen(ws, order.job)?,
            Look::MergedByName | Look::OpenByName => Ok(None),
        };
        let number = match number {
            Ok(Some(n)) => n,
            Ok(None) => continue,
            // 反正要停：那份壞到還原不了時，抓什麼都可能失敗，當成連不上會一直再試。
            Err(Step::Flaky(_)) if cannot.is_some() => continue,
            Err(step) => return Ok(retry(step, seen_pr)),
        };
        let gh = match gh_of(ws) {
            Ok(gh) => gh,
            Err(why) => return Ok(stuck(ws, order, why, seen_pr)),
        };
        let main = &ws.project.branch;
        let (seen, head) = match pr_now(&gh, number, main) {
            Ok(None) => (PrSeen::Missing, None),
            Ok(Some(now)) => {
                let ours = (name.as_ref())
                    .map_or_else(|| named_for(&now.branch, order.job), |b| *b == now.branch);
                if ours {
                    // 讀不到自己的分支名、紀錄又跟 GitHub 不合：號碼也可能不對，不關。
                    let unsure = name.is_none() && claimed;
                    let head = now.head.clone();
                    match close_pr(&gh, number, now, unsure) {
                        Ok(seen) => (seen, Some(head)),
                        Err(step) => return Ok(retry(step, seen_pr)),
                    }
                } else {
                    (PrSeen::NotOurs(now.branch), None)
                }
            }
            Err(step) => return Ok(retry(step, seen_pr)),
        };
        // GitHub 說的那一版：後面比 `.github/` 推過哪一版要用，不能用紀錄寫的。
        if let Some(head) = head {
            let end = match seen {
                PrSeen::Merged => PrEnd::Merged,
                _ => PrEnd::Closed,
            };
            pr = Some(OrderPr {
                state: end.as_str().to_string(),
                head,
            });
        }
        match seen {
            PrSeen::Closed(already) => {
                seen_pr = Some(PrEnd::Closed);
                said.push(if already {
                    format!("PR #{number} 已經關掉")
                } else {
                    format!("已關掉 PR #{number}")
                });
            }
            PrSeen::Merged => {
                seen_pr = Some(PrEnd::Merged);
                said.push(format!("PR #{number} 已經合併"));
            }
            PrSeen::Elsewhere(base) => {
                seen_pr = Some(PrEnd::Closed);
                said.push(format!("PR #{number} 合進了 {base}，不是主分支"));
            }
            PrSeen::NotOurs(b) => said.push(format!(
                "PR #{number} 是分支 {b} 的，不是這件的，沒有動"
            )),
            PrSeen::Unsure => said.push(format!(
                "PR #{number} 還開著，但讀不到這件自己的分支名，認不準是不是這件的，沒有關：不要了請自己到 GitHub 關"
            )),
            PrSeen::Missing => {
                said.push(format!("GitHub 上找不到 PR #{number}，沒有關"));
            }
        }
    }
    mark("tidy:pr")?;
    // 停下之後不會再派收尾，這次沒看到的 PR 也就沒有人關：寫出來。
    let unseen = if ws.github.is_some() && seen_pr.is_none() {
        "開過 PR 的話可能還開著，自己到 GitHub 看一下。"
    } else {
        ""
    };
    if let Some(why) = cannot {
        said.push(format!("{why}{unseen}"));
        return Ok(stuck(ws, order, said.join("；"), seen_pr));
    }
    if let Some(why) = unmeasured {
        said.push(format!(
            "記不下資料夾現在的樣子（{why}），之後比不出有沒有動過，不存，資料夾先不刪。{unseen}"
        ));
        return Ok(stuck(ws, order, said.join("；"), seen_pr));
    }
    if let Some(why) = unwritable {
        let mins = RETRY_AFTER.as_secs() / 60;
        said.push(format!(
            "記下的樣子寫不進去（{why}），還沒存，{mins} 分鐘後再試"
        ));
        return Ok(outcome(TidyState::Retry, said.join("；"), seen_pr));
    }
    if git_dir(control).is_dir()
        && let Err(e) = head(control)
    {
        said.push(format!(
            "控制程式那份（{}）讀不出現在在哪一版（{e}），看不出有沒有還沒推的，不推，資料夾先不刪。{unseen}",
            control.display()
        ));
        return Ok(stuck(ws, order, said.join("；"), seen_pr));
    }
    // 第 2、3 步：存，再核對有沒有還沒存的；途中又改過就再存一次。
    let before = said.len();
    let mut rounds = 0;
    loop {
        said.truncate(before);
        let mut here = false;
        let opened_now = git_dir(control).is_dir() && opened(control)?;
        if git_dir(control).is_dir() {
            let kept = if opened_now {
                keep_branch(order, ws, pr.as_ref(), unseen, mark)?
            } else if lost_base(ws, order.job)? {
                Kept::Stuck(
                    "控制程式那份裡「從哪一版開的分支」那個記號不見了，看不出有沒有還沒推的，不推，資料夾先不刪。"
                        .to_string(),
                )
            } else {
                Kept::Fine(Vec::new())
            };
            match kept {
                Kept::Fine(mut more) => said.append(&mut more),
                Kept::Here(mut more) => {
                    said.append(&mut more);
                    here = true;
                }
                Kept::Retry(step) => return Ok(retry(step, seen_pr)),
                Kept::Later(why) => {
                    let mins = RETRY_AFTER.as_secs() / 60;
                    said.push(format!("{why}，{mins} 分鐘後再試"));
                    return Ok(outcome(TidyState::Retry, said.join("；"), seen_pr));
                }
                // 前面做過什麼、哪張 PR 沒關也要看得到：卡住之後不會再跑一次。
                Kept::Stuck(why) => {
                    said.push(why);
                    return Ok(stuck(ws, order, said.join("；"), seen_pr));
                }
            }
        } else if std::fs::symlink_metadata(ws.ai.join(".git")).is_ok()
            || !kept_copies(&ws.ai, order.job)?.is_empty()
        {
            // AI 那份是從控制程式那份複製出來的（有 `.git`）：那份不見了，比不出 AI 改了什麼，不能當成沒有。
            said.push(format!(
                "控制程式那份（{}）不見了（或這件本來就沒有那份），看不出 AI 的資料夾裡有沒有還沒推的改動，資料夾先不刪。\n要留：有改動的話在 {}",
                control.display(),
                quote(ws.ai.as_os_str())
            ));
            return Ok(stuck(ws, order, said.join("；"), seen_pr));
        }
        let Some(d) = &ws.dropped else { break };
        let saved_head = if opened_now {
            Some(head(control)?)
        } else {
            None
        };
        // 這一輪真的存成檔才看檔裡那一顆；這一輪走推的不看（重試前專案改成私人，上一輪留下的檔不會讓它一直重來）。
        let bundle = here.then(|| left::bundle_file(&d.keep, d.since));
        match settle_left(ws, order.job, d, saved_head.as_deref(), bundle.as_deref())? {
            Left::Written => break,
            Left::Again if rounds + 1 < SETTLE_ROUNDS => rounds += 1,
            Left::Again => {
                let mins = RETRY_AFTER.as_secs() / 60;
                said.push(format!("資料夾一直在變，等一下再存（{mins} 分鐘後）"));
                return Ok(outcome(TidyState::Retry, said.join("；"), seen_pr));
            }
        }
    }
    // 第 4 步：上次第二段留下的「正在刪」記號拿掉（這是新的一次放棄），交回存好的那句。這一段不刪資料夾。
    if git_dir(control).is_dir() {
        Git::local(control)
            .args(["update-ref", "-d", REF_DELETING])
            .run()?;
    }
    Ok(saved(said.join("；"), seen_pr))
}

/// 第一段第 3 步的結果。
enum Left {
    /// 都存了，`left` 寫好了。
    Written,
    /// 途中又改過：回第 2 步。
    Again,
}

/// 量一次整份樣子（`left.rs`）。第一次量（`before` 空的）的起點：AI 那份是上次同步的內容（沒有就 HEAD 的），
/// 控制程式那份是它自己 HEAD 的，舊份是它自己的 HEAD 那顆（讀不到用起點）；第二段照記下的。
fn measure(
    ws: &OrderWorkspace,
    job: crate::store::JobId,
    before: Option<&Shape>,
) -> Result<Shape, String> {
    let control = &ws.control;
    let has_control = git_dir(control).is_dir();
    let (ai, ctl) = if has_control && before.is_none() {
        let at_head = tree_of(control, &head(control)?)?;
        let synced = read_ref(control, REF_AI_TREE)?.unwrap_or_else(|| at_head.clone());
        (Some(synced), Some(at_head))
    } else {
        (None, None)
    };
    let kept_from = |k: &Path| -> Result<String, String> {
        let base = match read_ref(control, REF_BASE)? {
            Some(b) => b,
            None => head(control)?,
        };
        let k0 = kept_head(k)
            .filter(|k| have(control, k).unwrap_or(false))
            .unwrap_or(base);
        tree_of(control, &k0)
    };
    let froms = Froms {
        ai,
        control: ctl,
        kept: &kept_from,
        before,
    };
    let mut shape = left::measure(&ws.ai, control, &kept_copies(&ws.ai, job)?, &froms)?;
    // 第二段：存成檔的，再讀一次檔裡那一顆（檔不見、讀不出、換成別的都會跟記下的不一樣，`differ` 寫得出原因）。
    // 裡面那一顆加上整個檔的雜湊（`left::bundle_seal`）：檔壞在檔頭後面也認得出來。
    if before.is_some_and(|b| b.bundle.is_some()) {
        shape.bundle = (ws.dropped.as_ref())
            .and_then(|d| left::bundle_seal(control, &left::bundle_file(&d.keep, d.since)));
    }
    Ok(shape)
}

/// 第一段第 3 步（見檔頭）：核對都存了才寫 `left`。`saved_head` 是第 2 步做完時控制程式那份的 HEAD（沒開過分支是空的）；
/// `bundle` 是這一輪存成的檔（沒存成檔是空的），裡面那一顆要就是 HEAD（打包時又提交了就重存），記進 `left.bundle`。
fn settle_left(
    ws: &OrderWorkspace,
    job: crate::store::JobId,
    d: &OrderDropped,
    saved_head: Option<&str>,
    bundle: Option<&Path>,
) -> Result<Left, String> {
    let file = left::load(&d.keep)?
        .filter(|f| f.since == d.since)
        .ok_or("記下的樣子剛寫過，卻讀不到")?;
    let mut left = file.first.clone();
    let Some(saved_head) = saved_head else {
        // 沒開過分支：沒有東西要存，`left` 就是 `first`（草稿本來就不存，叫 `unsaved` 會永遠說還有沒存的）。
        left::save(&d.keep, d.since, file.first, Some(left))?;
        return Ok(Left::Written);
    };
    let control = &ws.control;
    let main = workspace::main_ref(&ws.project.branch);
    let mut again = false;
    // `placing` 在時 AI 那份存不了（換檔換到一半），照 `first` 的，途中動過第二段會停下。
    if present(&ws.ai) && read_ref(control, REF_PLACING)?.is_none() {
        let (snap, changed, from) = unsaved(control, &ws.ai, &main)?;
        again |= changed;
        if let Some(c) = left.copy_mut(AI).filter(|c| c.here) {
            c.content = Some(Content {
                tree: snap.tree,
                from,
            });
        }
    }
    let base = read_ref(control, REF_BASE)?.ok_or("起點剛校正過卻讀不到")?;
    for k in kept_copies(&ws.ai, job)? {
        let p = kept_pending(control, &base, &k)?;
        again |= p.pending;
        let name = k
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(c) = left.copy_mut(&name).filter(|c| c.here) {
            c.content = Some(Content {
                tree: p.snap.tree,
                from: p.from,
            });
        }
    }
    if head(control)? != saved_head || again {
        return Ok(Left::Again);
    }
    if let Some(file) = bundle {
        match left::bundle_seal(control, file) {
            Some(seal) if seal.split(' ').next() == Some(saved_head) => left.bundle = Some(seal),
            _ => return Ok(Left::Again),
        }
    }
    // 控制程式那份：工作分支用現在的（存的時候自己會往前移）；操作紀錄多出來的只有存的時候寫的才用現在的，有別的行留 `first` 的。
    let now = left::git_look(control)?;
    if let (Some(c), Some(now)) = (left.copy_mut(CONTROL), now)
        && let Some(g) = c.git.as_mut()
    {
        if let Some(b) = branch(control)?.filter(|b| named_for(b, job)) {
            let r = format!("refs/heads/{b}");
            if let Some(at) = now.refs.get(&r) {
                g.refs.insert(r, at.clone());
            }
        }
        if left::only_tidy_lines(control, g)? {
            g.log_len = now.log_len;
            g.log_hash = now.log_hash;
        }
    }
    left::save(&d.keep, d.since, file.first, Some(left))?;
    Ok(Left::Written)
}

/// 第二段（見檔頭）：比過才刪。`remove_copies` 在這個檔只有這裡叫，比與刪在同一支裡。
fn delete_if_as_left(
    order: &ProgramOrder,
    ws: &OrderWorkspace,
    d: &OrderDropped,
    mark: Mark,
) -> Result<ProgramOutcome, String> {
    let control = &ws.control;
    let has_control = git_dir(control).is_dir();
    let keep = |why: String| Ok(stuck(ws, order, why, None));
    // 只動本機：設定被換過的話，下面量的時候 git 會讀到別處。
    if has_control && let Err(why) = own_config::point_origin(control, None) {
        return keep(format!("{why}，資料夾先不刪。"));
    }
    let file = left_file(&d.keep);
    let left = match left::load(&d.keep) {
        Ok(Some(f)) if f.since != d.since => {
            return keep(
                "記下的樣子是上一次放棄的，比不出這次之後有沒有動過，資料夾先不刪。".to_string(),
            );
        }
        Ok(Some(f)) => match f.left {
            Some(l) => l,
            None => {
                return keep(
                    "記下的樣子還沒核對完就到了刪的時候，比不出有沒有動過，資料夾先不刪。"
                        .to_string(),
                );
            }
        },
        Ok(None) => {
            return keep(format!(
                "記下的樣子（{}）不見了，比不出有沒有動過，資料夾先不刪。",
                file.display()
            ));
        }
        Err(why) => {
            return keep(format!(
                "記下的樣子讀不懂（{why}），比不出有沒有動過，資料夾先不刪。"
            ));
        }
    };
    let kept = kept_copies(&ws.ai, order.job)?;
    let (ai_here, control_here) = (present(&ws.ai), present(control));
    let gone = !ai_here && !control_here && kept.is_empty();
    if !gone && !control_here && left.here(CONTROL) {
        return keep(format!(
            "控制程式那份（{}）不見了，AI 那份或舊份還在，比不出有沒有動過，資料夾先不刪。",
            control.display()
        ));
    }
    let deleting = has_control && read_ref(control, REF_DELETING)?.is_some();
    // `remove_copies` 第一件事就是把 AI 那份改名搬開：還在原位＝什麼都還沒刪，要從頭比。
    let resume = gone || (deleting && !ai_here && left.here(AI));
    if !resume {
        if deleting {
            Git::local(control)
                .args(["update-ref", "-d", REF_DELETING])
                .run()?;
        }
        let busy = match build_sweep::in_use(Path::new("/proc")) {
            Ok(used) => [&ws.ai, control]
                .iter()
                .any(|dir| build_sweep::has_user(dir, &used)),
            Err(_) => true,
        };
        if busy {
            return Ok(outcome(TidyState::Todo, BUSY.to_string(), None));
        }
        let now = match measure(ws, order.job, Some(&left)) {
            Ok(now) => now,
            Err(why) => {
                return keep(format!(
                    "量不出資料夾現在的樣子（{why}），比不出有沒有動過，資料夾先不刪。"
                ));
            }
        };
        if now != left {
            let diff = left::differ(control, &left, &now);
            return keep(format!(
                "放棄之後資料夾裡又有變動，先不刪：{}",
                diff.join("，")
            ));
        }
        if has_control {
            let mark_at = left
                .copy(CONTROL)
                .and_then(|c| c.content.as_ref())
                .map_or_else(|| head(control), |c| Ok(c.tree.clone()))?;
            set_ref(control, REF_DELETING, &mark_at)?;
        }
        mark("tidy:deleting")?;
    }
    let work = ws.ai.parent().ok_or("AI 那份沒有上層資料夾")?;
    let places = Places::beside_work(work);
    workspace::remove_copies(&places, order.job, ws.staging.as_deref(), mark)?;
    match std::fs::remove_file(&file) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{} 刪不掉：{e}", file.display())),
    }
    Ok(outcome(TidyState::Done, "兩份資料夾已刪".to_string(), None))
}

/// 關 PR 的結果。
enum PrSeen {
    /// 關掉了；`true` 是本來就關著。
    Closed(bool),
    /// 已經合併。
    Merged,
    /// 合進了別的分支：主分支上沒有這件的改動，分支照沒合過的留。
    Elsewhere(String),
    /// GitHub 上找不到這個 PR。
    Missing,
    /// 是別條分支的 PR（哪一條）：不碰。
    NotOurs(String),
    /// 還開著，但認不準是不是這件的：不碰，請使用者自己看。
    Unsure,
}

/// 三次找 PR：紀錄的號碼、照分支名找合併過的、照分支名找開著的。
#[derive(Clone, Copy)]
enum Look {
    Known,
    MergedByName,
    OpenByName,
}

/// 紀錄的號碼不是這件的時，照分支名找自己合併過的那張：找到就不把分支推回去。比的是存之前的 HEAD（被砍掉重來時 HEAD 可能已經多存了）。
fn own_merged(
    ws: &OrderWorkspace,
    name: Option<&str>,
) -> Result<Result<Option<i64>, Step>, String> {
    let (Some(b), Ok(gh)) = (name, gh_of(ws)) else {
        return Ok(Ok(None));
    };
    let from = match (read_ref(&ws.control, REF_FROM)?, head(&ws.control)) {
        (Some(f), _) | (None, Ok(f)) => f,
        // 讀不出現在在哪一版：認不出來，第 1 步之後會停下。
        (None, Err(_)) => return Ok(Ok(None)),
    };
    match merged_own(&gh, ws, b, &from) {
        Ok(found) => Ok(Ok(found.map(|(number, _)| number))),
        Err(step) => not_fetched(&ws.control, step),
    }
}

/// 找 PR 的路上抓不到東西：是有記號壞掉的話當成沒查到，往下走，第 2 步會停下說是哪一個；不是的照原本的再試。
fn not_fetched(control: &Path, step: Step) -> Result<Result<Option<i64>, Step>, String> {
    let broken = rerun_mark::broken_ref(control)?.is_some();
    Ok(if broken { Ok(None) } else { Err(step) })
}

/// 資料檔沒記著的、這條分支開著的 PR。只有自己的提交已經推上去才查：沒推過的不會有 PR，不為它多要一次 GitHub 登入；
/// 遠端同名分支跟自己的分岔時是別人的，不關它的 PR（拿掉 tests/drop_tidy.rs 會紅）。
fn opened_unseen(
    ws: &OrderWorkspace,
    job: crate::store::JobId,
) -> Result<Result<Option<i64>, Step>, String> {
    let control = &ws.control;
    if ws.github.is_none() || !git_dir(control).is_dir() {
        return Ok(Ok(None));
    }
    // 讀不出現在在哪一版的，第 1 步之後會停下，這裡當成沒有。
    let Ok(now) = head(control) else {
        return Ok(Ok(None));
    };
    let Some(b) = branch(control)?.filter(|b| named_for(b, job)) else {
        return Ok(Ok(None));
    };
    if !opened(control)? {
        return Ok(Ok(None));
    }
    let there = match remote_head(control, &b) {
        Ok(Some(t)) => t,
        Ok(None) => return Ok(Ok(None)),
        Err(e) => return Ok(Err(Step::Flaky(e))),
    };
    if !have(control, &there)?
        && let Err(step) = fetch_branch(control, &b)
    {
        return not_fetched(control, step);
    }
    // 這件自己的提交（剛抓的主分支沒有的）跟遠端那條有上下關係才算自己的；一個都沒有就不會有自己的 PR。
    match fetch_main(control, &ws.project.branch) {
        Ok(()) => {}
        Err(NoMain::Fetch(_)) if branch_gone(control, &ws.project.branch) => return Ok(Ok(None)),
        Err(NoMain::Fetch(e)) => return not_fetched(control, Step::Flaky(e)),
        Err(_) => return Ok(Ok(None)),
    }
    let main = workspace::main_ref(&ws.project.branch);
    let mut ours = false;
    for c in std::iter::once(now).chain(read_ref(control, REF_AI_HEAD)?) {
        ours |= have(control, &there)?
            && own(control, &c, &main)?
            && (is_ancestor(control, &there, &c)? || is_ancestor(control, &c, &there)?);
    }
    if !ours {
        return Ok(Ok(None));
    }
    // 專案接不上 GitHub 的走不到這裡（派工單沒有那段），其他組不出來的照沒有 PR 走。
    let Ok(gh) = gh_of(ws) else {
        return Ok(Ok(None));
    };
    let args = [
        "pr", "list", "--head", &b, "--state", "open", "--json", "number",
    ];
    Ok(gh_json(gh.call(&args, None)).map(|v| v[0]["number"].as_i64()))
}

/// 第 1 步：是這件的那張，開著就關。`unsure` 是認不準，開著的不關。
fn close_pr(gh: &Gh, number: i64, now: PrNow, unsure: bool) -> Result<PrSeen, Step> {
    Ok(match now.state {
        PrState::Open if unsure => PrSeen::Unsure,
        PrState::Open => {
            gh_ok(gh.call(&["pr", "close", &number.to_string()], None))?;
            PrSeen::Closed(false)
        }
        PrState::Closed => PrSeen::Closed(true),
        PrState::Elsewhere(base) => PrSeen::Elsewhere(base),
        PrState::Merged => PrSeen::Merged,
    })
}

/// 叫 `gh` 的那一個：假 GitHub 時遠端要是本機資料夾（同 `github::need`）。
fn gh_of(ws: &OrderWorkspace) -> Result<Gh, String> {
    let g = ws.github.as_ref().ok_or("派工單沒有 GitHub 那段")?;
    let mode = match mode_of(g.fake.as_deref(), ws.project.remote.as_deref()) {
        Ok(mode) => mode,
        Err(NoMode::NoRemote) => return Err("專案沒有遠端，卻有 PR".to_string()),
        Err(NoMode::FakeFar(remote)) => {
            return Err(format!(
                "用的是假 GitHub，專案 {} 的遠端卻在網路上（{remote}），沒辦法關 PR",
                ws.project.name
            ));
        }
    };
    Ok(Gh::new(mode, &g.repo))
}

/// 第 2 步的結果。
enum Kept {
    /// 做完了：給人看的幾句。
    Fine(Vec<String>),
    /// 做完了，這一輪存成這台的檔（別人看得到的專案）：第 3 步要核對檔裡那一顆就是 HEAD。
    Here(Vec<String>),
    Retry(Step),
    /// 存好的檔寫不進去（硬碟滿、沒權限）：原因，晚點再試。
    Later(String),
    Stuck(String),
}

/// 起點、開好了沒兩個記號都讀不到時，是不是其實開過分支：記號的檔在、只是讀不懂，有這件工作自己的分支，
/// 或 HEAD、`ai-head` 上有主分支沒有的提交（數不出來也算）。
/// 都沒有的是計畫階段就放棄的，沒有東西要留。只認自己的分支：控制程式那份是從你的 repo 複製來的，你當時切著的分支也會跟來。
/// 開分支做到一半（切好、還沒記下 base）就被砍、接著放棄的也會停在這裡：跟記號不見分不出來，寧可留著。
/// 各個條件拿掉 tests/drop_tidy.rs 都會紅。
fn lost_base(ws: &OrderWorkspace, job: crate::store::JobId) -> Result<bool, String> {
    let control = &ws.control;
    // 檔在、git 卻讀不懂的（`read_ref` 回 `None`）也算開過。
    if [REF_BASE, REF_BRANCH_DONE]
        .iter()
        .any(|r| std::fs::symlink_metadata(git_dir(control).join(r)).is_ok())
    {
        return Ok(true);
    }
    if !work_branches(control, job)?.is_empty() {
        return Ok(true);
    }
    let main = workspace::main_ref(&ws.project.branch);
    let own = Git::local(control)
        .args(["rev-list", "-n", "1", "HEAD"])
        .args(read_ref(control, REF_AI_HEAD)?)
        // `--`：專案裡有檔名叫 HEAD 時，git 才知道這是版本不是檔（下面那處也是）。
        .args(["--not", &main, "--"])
        .output()?;
    Ok(own.code != 0 || !own.stdout.is_empty())
}

/// 連得上遠端、上面卻沒有這條分支。
fn branch_gone(control: &Path, b: &str) -> bool {
    matches!(remote_head(control, b), Ok(None))
}

/// 開過分支：起點、開好了沒兩個記號有一個讀得到就算。兩個都讀不到的交給 `lost_base` 認。
fn opened(control: &Path) -> Result<bool, String> {
    Ok(read_ref(control, REF_BASE)?.is_some() || read_ref(control, REF_BRANCH_DONE)?.is_some())
}

/// 測試把控制程式那份切走了：這件自己的分支剛好一條、現在這裡又沒有別的提交，就指回去。分不出來的不動，後面會停下。
fn back_to_work_branch(ws: &OrderWorkspace, job: crate::store::JobId) -> Result<(), String> {
    let control = &ws.control;
    if branch(control)?.is_some_and(|b| named_for(&b, job)) {
        return Ok(());
    }
    let mine = work_branches(control, job)?;
    let [one] = &mine[..] else { return Ok(()) };
    let one = format!("refs/heads/{one}");
    // 切到一條還沒有提交的新分支（`checkout --orphan`）時 HEAD 指不到東西：那裡沒有提交，也指得回去。
    // 主分支的記號可能跟著遠端一起被刪（`git remote remove`）：沒有就只跟自己的分支比。
    let extra = Git::local(control)
        .args(["rev-list", "-n", "1", "HEAD", "--not", &one])
        .args(read_ref(control, &workspace::main_ref(&ws.project.branch))?)
        .arg("--")
        .output()?;
    if head(control).is_err() || (extra.code == 0 && extra.stdout.is_empty()) {
        Git::local(control)
            .args(["symbolic-ref", "HEAD", &one])
            .run()?;
    }
    Ok(())
}

/// 控制程式那份裡，這件工作自己的分支（`foreman/…`，不帶 `refs/heads/`）。
fn work_branches(control: &Path, job: crate::store::JobId) -> Result<Vec<String>, String> {
    let names = Git::local(control)
        .args([
            "for-each-ref",
            "--format=%(refname:lstrip=2)",
            "refs/heads/",
        ])
        .run()?;
    Ok(String::from_utf8_lossy(&names.stdout)
        .lines()
        .filter(|b| named_for(b, job))
        .map(str::to_string)
        .collect())
}

/// 這一顆是不是這件自己的：不在剛抓的主分支（`main`）裡，也不是開分支時就有的。只看前面那個不夠：
/// 主分支改寫過時，它拿掉的提交也不在裡面，會被當成這件的推回 GitHub、或拿去認別人的 PR。
/// 開分支時在哪一顆看 `branch-done`；開到一半還沒記的看起點，所以要在起點校正之前叫。
fn own(control: &Path, commit: &str, main: &str) -> Result<bool, String> {
    if is_ancestor(control, commit, main)? {
        return Ok(false);
    }
    let start = match read_ref(control, REF_BRANCH_DONE)? {
        Some(done) => Some(done),
        None => read_ref(control, REF_BASE)?,
    };
    Ok(match start {
        Some(start) => !is_ancestor(control, commit, &start)?,
        None => true,
    })
}

/// 抓不到主分支：再試也一樣的停下，其他的再試。`unseen` 是「PR 可能還開著」那句（看到了就是空的）。
fn no_main(ws: &OrderWorkspace, b: &str, e: String, unseen: &str) -> Result<Kept, String> {
    let main = &ws.project.branch;
    let local = ws.project.remote.is_none();
    // 你的 repo 整個不在就不必再問它有沒有那條分支（要等三輪）。
    let there = !local || Path::new(&ws.project.path).exists();
    let on_remote = there.then(|| remote_head(&ws.control, main));
    let gone = matches!(on_remote, Some(Ok(None)));
    // 連得上、上面也有這條，卻抓不下來：多半是那份自己有記號壞了，再試一樣。這時還沒把 AI 那份存成提交，所以也提它的資料夾。
    if matches!(on_remote, Some(Ok(Some(_))))
        && let Some(name) = rerun_mark::broken_ref(&ws.control)?
    {
        return Ok(Kept::Stuck(format!(
            "控制程式那份的記號 {name} 壞了，不是連不上；看不出有沒有還沒推的，不推，資料夾先不刪。{unseen}\n{}；AI 的資料夾 {} 裡可能還有沒取回的，也看一下",
            fetch_hint(ws, b),
            quote(ws.ai.as_os_str())
        )));
    }
    if !local {
        return Ok(if gone {
            Kept::Stuck(format!(
                "GitHub 上沒有登記的主分支 {main}（改名或刪掉了），看不出有沒有還沒推的，不推，資料夾先不刪。"
            ))
        } else {
            Kept::Retry(Step::Flaky(e))
        });
    }
    let path = &ws.project.path;
    let (why, first) = if gone {
        (
            format!("你電腦上的 repo（{path}）沒有登記的主分支 {main}（改名或刪掉了）"),
            "",
        )
    } else {
        (
            format!(
                "讀不到你電腦上的 repo（{path}）：{}",
                e.lines().next().unwrap_or_default()
            ),
            "先把 repo 搬回來（或修好），再跑 ",
        )
    };
    Ok(Kept::Stuck(format!(
        "{why}。看不出有沒有還沒抓回去的提交，資料夾先不刪。\n要留：{first}{}；AI 的資料夾 {} 裡可能還有沒存成提交的，也看一下",
        fetch_work(ws, b),
        quote(ws.ai.as_os_str())
    )))
}

/// 主分支抓到了，起點卻校正不了。
fn unsettled(e: NoMain) -> Kept {
    Kept::Stuck(match e {
        NoMain::Unrelated => "主分支跟這件工作沒有共同的起點，多半是主分支的歷史被整個換掉，看不出有沒有還沒推的，不推，資料夾先不刪。".to_string(),
        NoMain::Settle(e) | NoMain::Fetch(e) => {
            format!("看不出有沒有還沒推的（{e}），不推，資料夾先不刪。")
        }
    })
}

/// 第 2 步：存沒取回的、推沒推的（見檔頭）。
#[expect(
    clippy::too_many_lines,
    reason = "要不要推、推哪一版得把每種分岔的情形排在一起比，漏一種就會丟提交"
)]
fn keep_branch(
    order: &ProgramOrder,
    ws: &OrderWorkspace,
    pr: Option<&OrderPr>,
    unseen: &str,
    mark: Mark,
) -> Result<Kept, String> {
    let control = &ws.control;
    let mut said = Vec::new();
    let Some(b) = branch(control)?.filter(|b| named_for(b, order.job)) else {
        return Ok(Kept::Stuck(format!(
            "控制程式那份沒有切在這件工作自己的分支（{PREFIX} 開頭）上，不推，資料夾先不刪。"
        )));
    };
    // 「有沒有還沒推的」一律跟剛抓的主分支比，不信那份裡記的起點：專案的測試碰得到。
    match fetch_main(control, &ws.project.branch) {
        Ok(()) => {}
        Err(NoMain::Fetch(e)) => return no_main(ws, &b, e, unseen),
        Err(e) => return Ok(unsettled(e)),
    }
    let main = workspace::main_ref(&ws.project.branch);
    let done = read_ref(control, REF_BRANCH_DONE)?.is_some();
    // 取回過的那一版要在分支裡：分支被退回去的接回來（那裡沒有這件自己的提交，移走不會丟東西），分岔的（內容又不一樣）停下。
    let now = head(control)?;
    match read_ref(control, REF_AI_HEAD)? {
        Some(a) if is_ancestor(control, &a, &now)? || is_ancestor(control, &a, &main)? => {}
        Some(a) if is_ancestor(control, &now, &a)? || (done && !own(control, &now, &main)?) => {
            move_head(control, &a, &now)?;
        }
        Some(a) if tree_of(control, &a)? == tree_of(control, &now)? => {}
        None if own(control, &now, &main)? => {}
        a => {
            let keep = a.map_or(String::new(), |a| {
                format!("\n要留：那一版是 {}，在 {}", short(&a), control.display())
            });
            return Ok(Kept::Stuck(format!(
                "控制程式那份的工作分支裡，找不到上次從 AI 那份取回的那一版，不推，資料夾先不刪。{keep}"
            )));
        }
    }
    let now = head(control)?;
    if !own(control, &now, &main)? {
        // 開分支沒做完：AI 那份（或這時改名留著的舊份）可能還是計畫階段的草稿，不能推上去；也可能只是記號不見，不能刪。
        if !done
            && (unsaved(control, &ws.ai, &main)?.1 || !kept_copies(&ws.ai, order.job)?.is_empty())
        {
            return Ok(Kept::Stuck(format!(
                "開分支那一步沒做完，分不出 AI 的資料夾裡是計畫草稿還是改好的程式，不推，資料夾先不刪。\n要留：有改動的話在 {}",
                quote(ws.ai.as_os_str())
            )));
        }
        if !is_ancestor(control, &now, &main)? {
            return Ok(Kept::Stuck(
                "分支還停在開分支時的那一版，主分支上卻沒有它（主分支改寫過，或記號被動過），看不出有沒有還沒推的，不推，資料夾先不刪。".to_string(),
            ));
        }
    }
    // 上面幾道要看校正之前的起點（`own`），所以抓完先不校正。
    match settle(control, &ws.project.branch) {
        Ok(()) => {}
        Err(e) => return Ok(unsettled(e)),
    }
    let Some(base) = read_ref(control, REF_BASE)? else {
        return Err("起點剛校正過卻讀不到".to_string());
    };
    let base = base.as_str();
    let from = match read_ref(control, REF_FROM)? {
        Some(f) => f,
        None => {
            let h = head(control)?;
            set_ref(control, REF_FROM, &h)?;
            h
        }
    };
    // 2a：舊份由舊到新，再 AI 那份。
    let mut stuck_files: Vec<String> = Vec::new();
    let repo = Path::new(&ws.project.path);
    for kept in kept_copies(&ws.ai, order.job)? {
        if let Some(s) = save_kept(control, repo, base, &kept)? {
            stuck_files.extend(s);
            mark("tidy:saved")?;
        }
    }
    if let Some(s) = save_ai(control, repo, &ws.ai, &main)? {
        stuck_files.extend(s);
        mark("tidy:saved")?;
    }
    if !stuck_files.is_empty() {
        said.push(format!("帶不走、沒存的檔：{}", stuck_files.join("、")));
    }
    let now = head(control)?;
    if is_ancestor(control, &now, &main)? {
        return Ok(Kept::Fine(said));
    }
    // 2b、2c 共用：已合併、存之前的 HEAD 在合併那一版的歷史裡、2a 沒存出新提交 → 不用推。
    let merged = match merged_with(control, pr, &from, Some(&b)) {
        Ok(m) => m.yes(),
        Err(e) => return Ok(Kept::Retry(Step::Flaky(e))),
    };
    if merged && now == from {
        return Ok(Kept::Fine(said));
    }
    let local = ws.project.remote.is_none();
    let there = match remote_head(control, &b) {
        Ok(t) => t,
        Err(e) => return Ok(Kept::Retry(Step::Flaky(e))),
    };
    if let Some(t) = &there
        && !have(control, t)?
        && let Err(step) = fetch_branch(control, &b)
    {
        return Ok(Kept::Retry(step));
    }
    let count = |from: &str| -> Result<u64, String> {
        Ok(Git::local(control)
            .args(["rev-list", "--count"])
            .arg(format!("{from}..HEAD"))
            .run()?
            .line()
            .parse::<u64>()
            .unwrap_or(0))
    };
    match &there {
        // 就是 HEAD、或 HEAD 在它的歷史裡（同事在 PR 上多推過）：控制程式那份的都在上面了。
        Some(t) if *t == now || (have(control, t)? && is_ancestor(control, &now, t)?) => {
            // 照東西現在在哪寫，不照這次做了什麼：推完還沒回報就被砍，重跑時也寫得出拿法。
            said.push(if local {
                format!("程式碼都在你的 repo 的分支 {b} 上")
            } else {
                format!("程式碼都在 GitHub 的分支 {b} 上，要找回就 git fetch origin {b}")
            });
            return Ok(Kept::Fine(said));
        }
        _ => {}
    }
    // 別人看得到：存成這台的檔，不走分岔、金鑰、`.github/` 那幾道（推上去才要查的）。沒遠端的（`local`）後面照舊卡住。
    // 拿掉這道，tests/drop_tidy.rs 裡公開專案的那幾支會看到 GitHub 上多出分支。
    if !local {
        match seen(ws) {
            Err(why) => return Ok(Kept::Stuck(why)),
            Ok(Seen::Others(why)) => {
                let n = match &there {
                    Some(t) if have(control, t)? => count(t)?,
                    _ => count(base)?,
                };
                return save_here(ws, &b, &now, n, why, said, mark);
            }
            // 沒登入、沒裝、連不上各自照現成的 `retry()` 寫字（沒登入會叫你跑 gh auth login）。
            Ok(Seen::Retry(later)) => return Ok(Kept::Retry(later.into())),
            Ok(Seen::OnlyYou) => {}
        }
    }
    match &there {
        // 它在 HEAD 的歷史裡：照推（只往前推）。
        Some(t) if have(control, t)? && is_ancestor(control, t, &now)? => {}
        None => {}
        Some(t) => {
            let n = if have(control, t)? {
                count(t)?
            } else {
                count(base)?
            };
            return Ok(Kept::Stuck(if local {
                outside_your_repo(ws, &b, n)
            } else {
                format!(
                    "分支 {b} 上有不是控制程式推的提交（{}），還沒推的 {n} 個提交存不上去，資料夾先不刪。\n要留：git -C {} push origin HEAD:refs/heads/{b}-kept",
                    short(t),
                    quote(control.as_os_str())
                )
            }));
        }
    }
    let n = match &there {
        Some(t) => count(t)?,
        None => count(base)?,
    };
    if local {
        return Ok(Kept::Stuck(outside_your_repo(ws, &b, n)));
    }
    // 別人的提交收進來過、又被你從 PR 拿掉：推上去等於放回 GitHub（同推分支那格）。
    if let Some(taken) = taken_out(control, &now, there.as_deref())? {
        return Ok(Kept::Stuck(format!(
            "別人推的提交已經收進來，卻從 PR 拿掉了（{}），推上去等於放回 GitHub，所以還沒推的 {n} 個提交不推，資料夾先不刪。\n{}",
            short(&taken),
            fetch_hint(ws, &b)
        )));
    }
    // 推上去 GitHub 就可能照新的設定跑：沒推過的 `.github/` 改動不推。拿掉 tests/drop_tidy.rs 會紅。
    // 遠端分支已經刪掉（合併後 GitHub 自動刪）時，拿 PR 記得推過的那一版比。
    let pushed = match (&there, pr) {
        (Some(t), _) => Some(t.as_str()),
        (None, Some(p)) if have(control, &p.head)? => Some(p.head.as_str()),
        (None, _) => None,
    };
    if ci::not_yet_pushed(control, &ws.project.branch, pushed)? {
        return Ok(Kept::Stuck(format!(
            "還沒推的 {n} 個提交改到 {CI_DIR}（決定 GitHub 自動跑什麼的設定），推上去就可能照新的跑，所以不推，資料夾先不刪。\n{}",
            fetch_hint(ws, &b)
        )));
    }
    // 推之前交給送出前的關口查（`outbound`）。放棄的工作不壓成一顆（2a 接舊份那顆會被當成主分支的提交），
    // 所以 AI 後來刪掉、較早那顆還帶著的也會查到。查到一律不推、資料夾留著；只有 gitleaks 逾時再試，
    // 其他出錯再試也一樣，卡住等你（不讓它每 5 分鐘重派）。
    let p = outbound::Push {
        control,
        repo: Path::new(&ws.project.path),
        tip: &now,
        branch: &b,
        there: there.as_deref(),
        main: &ws.project.branch,
        ci: Ci::Own { looked: "", pushed },
    };
    match outbound::push(order.outbound.as_ref(), &p)? {
        Sent::Pushed => {}
        // 上面那道先擋掉了，走不到；走到了一樣不推。
        Sent::CiUnseen(_) => {
            return Ok(Kept::Stuck(format!(
                "還沒推的 {n} 個提交改到 {CI_DIR}，不推，資料夾先不刪。\n{}",
                fetch_hint(ws, &b)
            )));
        }
        Sent::Hit(found) => {
            return Ok(Kept::Stuck(format!(
                "還沒推的 {n} 個提交裡{}，不推，資料夾先不刪。",
                outbound::say_found(&found)
            )));
        }
        Sent::Timeout(why) => return Ok(Kept::Retry(Step::Flaky(why))),
        Sent::Error(why) => {
            return Ok(Kept::Stuck(format!(
                "推之前查金鑰沒做完（{why}），還沒推的 {n} 個提交不推，資料夾先不刪。"
            )));
        }
        Sent::Flaky(why) => return Ok(Kept::Retry(Step::Flaky(why))),
    }
    mark("tidy:pushed")?;
    said.push(format!(
        "還沒推的 {n} 個提交推到分支 {b}（{}），要找回就 git fetch origin {b}",
        short(&now)
    ));
    Ok(Kept::Fine(said))
}

/// 這個專案除了你還有沒有別人看得到（見檔頭 2b）。遠端不在 GitHub（派工單沒有 GitHub 那段）當成查不出來。
fn seen(ws: &OrderWorkspace) -> Result<Seen, String> {
    if ws.github.is_none() {
        return Ok(Seen::Others(Why::Unknown));
    }
    let gh = gh_of(ws).map_err(|e| {
        format!("專案的遠端解不出 GitHub 的 repo（{e}），查不了誰看得到，不推，資料夾先不刪。")
    })?;
    Ok(seen_by_others(&gh))
}

/// 別人看得到的專案：還沒推的存成這台的一個檔（`left::bundle_file`），不推（見檔頭 2b）。`said` 是前面累積的幾句
/// （2a「帶不走、沒存的檔」在裡面，一天後資料夾刪掉那些檔就沒了，不能丟）。
fn save_here(
    ws: &OrderWorkspace,
    b: &str,
    now: &str,
    n: u64,
    why: Why,
    mut said: Vec<String>,
    mark: Mark,
) -> Result<Kept, String> {
    let control = &ws.control;
    let Some(d) = &ws.dropped else {
        return Ok(Kept::Stuck(format!(
            "{}，這張派工單卻是升級前排的、沒有放存好的檔的地方，還沒推的 {n} 個提交不推，資料夾先不刪。\n{}",
            why.say(),
            fetch_hint(ws, b)
        )));
    };
    let bundle = left::bundle_file(&d.keep, d.since);
    let part = left::with_suffix(&bundle, ".part");
    // 上次存到一半被砍留下的半份與 git 的鎖檔：先清掉，不然 git 會說檔已經在、被鎖住。
    for f in [left::with_suffix(&part, ".lock"), part.clone()] {
        match std::fs::remove_file(&f) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Ok(Kept::Later(unwritable(&f, &e))),
        }
    }
    // 已經有這次放棄的檔＝同一次放棄第一段重試：接得上現在的分支才重存，接不上的不蓋掉。
    let fresh = if present(&bundle) {
        match left::bundle_head(control, &bundle) {
            Some(h) if h == now => false,
            Some(h) if have(control, &h)? && is_ancestor(control, &h, now)? => true,
            _ => {
                return Ok(Kept::Stuck(format!(
                    "上次存的那份（{}）跟現在的分支接不起來，不蓋掉，還沒推的 {n} 個提交不推，資料夾先不刪。\n要拿回上次那份：{}",
                    bundle.display(),
                    restore(ws, &bundle, b)
                )));
            }
        }
    } else {
        true
    };
    if fresh {
        // 先試寫一次（真的寫 1 MB 進硬碟，空檔在硬碟滿時照樣建得出來）：硬碟已經滿了、沒權限晚點再試；
        // 試寫過了 git 才回錯的（含打包到一半才滿），再試多半一樣，卡住等你看。
        if let Err(e) = probe(&part) {
            return Ok(Kept::Later(unwritable(&part, &e)));
        }
        let main = workspace::main_ref(&ws.project.branch);
        let git_said = |out: crate::workspace::git::Out| {
            out.stderr
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("沒有錯誤訊息")
                .to_string()
        };
        let made = Git::local(control)
            .args(["bundle", "create", "--quiet"])
            .arg(&part)
            .arg(format!("refs/heads/{b}"))
            .args(["--not", &main])
            .output()?;
        let checked = if made.code == 0 {
            Git::local(control)
                .args(["bundle", "verify", "--quiet"])
                .arg(&part)
                .output()?
        } else {
            made
        };
        if checked.code != 0 {
            let _ = std::fs::remove_file(&part);
            return Ok(Kept::Stuck(format!(
                "還沒推的 {n} 個提交要存成這台的檔，git 沒存成（{}），不推，資料夾先不刪。\n{}",
                git_said(checked),
                fetch_hint(ws, b)
            )));
        }
        if let Err(e) = std::fs::rename(&part, &bundle) {
            return Ok(Kept::Later(unwritable(&bundle, &e)));
        }
        mark("tidy:saved-here")?;
    }
    said.push(format!(
        "還沒推的 {n} 個提交存在這台電腦，沒有推上去（{}）。\n要拿回來：{}",
        why.say(),
        restore(ws, &bundle, b)
    ));
    Ok(Kept::Here(said))
}

/// 從存好的檔拿回這件分支的整行指令：先抓主分支（打包檔只裝主分支沒有的提交，要靠主分支的舊提交才接得上，
/// 沒先抓會回 `lacks these prerequisite commits`），再抓成同名分支（不加 `+`，你那邊同名分支改過會被拒，不蓋掉）。
fn restore(ws: &OrderWorkspace, bundle: &Path, b: &str) -> String {
    let repo = quote(std::ffi::OsStr::new(&ws.project.path));
    format!(
        "git -C {repo} fetch origin && {}",
        fetch_cmd(&ws.project.path, bundle, b, b)
    )
}

/// 在存好的檔那個位置真的寫 1 MB 再刪掉：寫得進去才打包。
fn probe(part: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::File::create(part)?;
    f.write_all(&vec![0u8; 1 << 20])?;
    f.sync_all()?;
    drop(f);
    std::fs::remove_file(part)
}

/// 存好的檔寫不進去的那句（晚點再試）。
fn unwritable(file: &Path, e: &std::io::Error) -> String {
    use std::io::ErrorKind;
    let what = match e.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "硬碟滿了",
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => "沒有權限寫",
        _ => "寫不進去",
    };
    format!("存好的檔 {} {what}（{e}），還沒存、也沒推", file.display())
}

/// 沒有遠端的專案還有提交不在你的 repo 裡（見檔頭 2c）。
fn outside_your_repo(ws: &OrderWorkspace, b: &str, n: u64) -> String {
    format!(
        "分支 {b} 還有 {n} 個提交不在你的 repo 裡，資料夾先不刪。\n{}",
        fetch_hint(ws, b)
    )
}

/// 把分支抓進你的 repo 的整行指令。
fn fetch_hint(ws: &OrderWorkspace, b: &str) -> String {
    format!("要留：{}", fetch_work(ws, b))
}

fn fetch_work(ws: &OrderWorkspace, b: &str) -> String {
    fetch_cmd(&ws.project.path, &ws.control, b, b)
}

/// 你自己把這件工作抓進你的 repo（控制程式不寫你的 repo）：控制程式那份的 `from` 抓成分支 `b`。
/// 不加 `+`：你那邊已經有同名分支、又改過時要被拒，不能蓋掉。
pub(crate) fn fetch_cmd(project: &str, control: &Path, from: &str, b: &str) -> String {
    format!(
        "git -C {} fetch {} {from}:{b}",
        quote(std::ffi::OsStr::new(project)),
        quote(control.as_os_str())
    )
}

/// 這件工作改名留著的舊份（`j<工作>.kept-<時間>`），照名字裡的時間由舊到新。
pub(crate) fn kept_copies(ai: &Path, job: crate::store::JobId) -> Result<Vec<PathBuf>, String> {
    let parent = ai.parent().ok_or("AI 那份沒有上層資料夾")?;
    let start = format!("j{job}.kept-");
    let entries = match std::fs::read_dir(parent) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("讀不了 {}：{e}", parent.display())),
    };
    let mut found: Vec<(u64, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(rest) = name.as_bytes().strip_prefix(start.as_bytes()) else {
            continue;
        };
        let at = std::str::from_utf8(rest)
            .ok()
            .and_then(|r| r.parse().ok())
            .unwrap_or(u64::MAX);
        found.push((at, entry.path()));
    }
    found.sort();
    Ok(found.into_iter().map(|(_, p)| p).collect())
}

/// 舊份自己的 HEAD 那顆：只讀 `.git` 裡的檔（不在舊份裡下 git 指令，同 AI 那份）。讀不到回 `None`。
fn kept_head(kept: &Path) -> Option<String> {
    let git = kept.join(".git");
    let text = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let text = text.trim();
    let sha = match text.strip_prefix("ref: ") {
        None => text.to_string(),
        Some(name) => match std::fs::read_to_string(git.join(name)) {
            Ok(t) => t.trim().to_string(),
            Err(_) => {
                let packed = std::fs::read_to_string(git.join("packed-refs")).ok()?;
                packed
                    .lines()
                    .filter_map(|l| l.split_once(' '))
                    .find(|(_, r)| *r == name)
                    .map(|(s, _)| s.to_string())?
            }
        },
    };
    (sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then_some(sha)
}

/// 一份舊份現在的內容、量的起點，與有沒有還沒存的（`kept_pending`）。
struct KeptNow {
    snap: crate::workspace::Snap,
    /// 舊份自己的 HEAD 那顆（K0，讀不到用起點）。
    k0: String,
    /// K0 的內容：量的起點。
    from: String,
    pending: bool,
}

/// 舊份有沒有還沒存的（見檔頭 2a）。沒改動＝內容跟分支歷史上某一版一樣（取回過、或存過）：只比內容，不看提交訊息——
/// 第一段重試途中同一份再改過，就對不上、會再存一次。不能只跟 K0 比：取回只把提交存進控制程式那份，
/// 舊份自己的 HEAD 一直停在它被複製出來那時，取回過的內容跟 K0 也不一樣。存過的 K1 是接上那顆的第二個上一顆，也在歷史裡。
fn kept_pending(control: &Path, base: &str, kept: &Path) -> Result<KeptNow, String> {
    let k0 = kept_head(kept)
        .filter(|k| have(control, k).unwrap_or(false))
        .unwrap_or_else(|| base.to_string());
    let from = tree_of(control, &k0)?;
    let snap = snapshot(control, kept, &from)?;
    let saved_trees = Git::local(control)
        .args(["log", "--format=%T"])
        .arg(format!("{base}..HEAD"))
        .run()?;
    let pending = !(snap.tree == from
        || snap.tree == tree_of(control, base)?
        || String::from_utf8_lossy(&saved_trees.stdout)
            .lines()
            .any(|t| t == snap.tree));
    Ok(KeptNow {
        snap,
        k0,
        from,
        pending,
    })
}

/// 存一份舊份（見檔頭 2a）。沒改動、已經存過回 `None`；存了回帶不走的檔。
fn save_kept(
    control: &Path,
    repo: &Path,
    base: &str,
    kept: &Path,
) -> Result<Option<Vec<String>>, String> {
    let name = kept
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let joined = format!("接上舊份 {name}（分支內容不變）");
    let KeptNow {
        snap, k0, pending, ..
    } = kept_pending(control, base, kept)?;
    if !pending {
        return Ok((!snap.stuck.is_empty()).then(|| {
            snap.stuck
                .iter()
                .map(crate::workspace::Stuck::say)
                .collect()
        }));
    }
    let k1 = commit(
        control,
        repo,
        &snap.tree,
        &[&k0],
        &format!("放棄時舊份 {name} 裡沒取回的改動"),
    )?;
    let now = head(control)?;
    let tree = tree_of(control, &now)?;
    let m = commit(control, repo, &tree, &[&now, &k1], &joined)?;
    move_head(control, &m, &now)?;
    Ok(Some(
        snap.stuck
            .iter()
            .map(crate::workspace::Stuck::say)
            .collect(),
    ))
}

/// AI 那份現在的內容，與裡面有沒有還沒取回的（跟上次同步的、或分支最新的一樣就沒有）。
/// 跟上次同步的一樣、分支與主分支（`main`）的歷史裡卻沒有那個內容，也算還沒取回：取回過的提交被弄掉了（分支與 `ai-head` 一起退回去）。
/// 合到一半的除外：那時同步的是帶衝突記號的內容，本來就不在分支上。
/// `placing` 在＝控制程式換檔換到一半：那時 AI 那份沒有要留的東西，存起來只是半份內容。
/// 第三個回的是量的起點（第一段第 3 步記進 `left`）。
fn unsaved(
    control: &Path,
    ai: &Path,
    main: &str,
) -> Result<(crate::workspace::Snap, bool, String), String> {
    let at_head = tree_of(control, &head(control)?)?;
    if std::fs::symlink_metadata(ai).is_err() {
        return Ok((
            crate::workspace::Snap {
                tree: at_head.clone(),
                stuck: Vec::new(),
            },
            false,
            at_head,
        ));
    }
    let synced = read_ref(control, REF_AI_TREE)?.unwrap_or_else(|| at_head.clone());
    let snap = snapshot(control, ai, &synced)?;
    let changed = read_ref(control, REF_PLACING)?.is_none()
        && snap.tree != at_head
        && (snap.tree != synced
            || (read_ref(control, REF_MERGING)?.is_none()
                && !in_history(control, &snap.tree, main)?));
    Ok((snap, changed, synced))
}

/// 工作分支或主分支的歷史裡有沒有哪一版的內容就是 `tree`。
fn in_history(control: &Path, tree: &str, main: &str) -> Result<bool, String> {
    let trees = Git::local(control)
        .args(["log", "--format=%T", "HEAD", main, "--"])
        .run()?;
    Ok(String::from_utf8_lossy(&trees.stdout)
        .lines()
        .any(|t| t == tree))
}

/// 存 AI 那份沒取回的（見檔頭 2a）。沒有、已經存過回 `None`；存了回帶不走的檔。
fn save_ai(
    control: &Path,
    repo: &Path,
    ai: &Path,
    main: &str,
) -> Result<Option<Vec<String>>, String> {
    if std::fs::symlink_metadata(ai).is_err() {
        return Ok(None);
    }
    let now = head(control)?;
    let (snap, changed, _) = unsaved(control, ai, main)?;
    if !changed {
        // 沒有東西要存，帶不走的檔照樣列出來（資料夾刪掉之後就沒了）。
        return Ok((!snap.stuck.is_empty()).then(|| {
            snap.stuck
                .iter()
                .map(crate::workspace::Stuck::say)
                .collect()
        }));
    }
    let c = commit(
        control,
        repo,
        &snap.tree,
        &[&now],
        "放棄時 AI 那份還沒取回的改動",
    )?;
    move_head(control, &c, &now)?;
    set_ref(control, REF_AI_HEAD, &c)?;
    set_ref(control, REF_AI_TREE, &snap.tree)?;
    Ok(Some(
        snap.stuck
            .iter()
            .map(crate::workspace::Stuck::say)
            .collect(),
    ))
}

fn commit(
    control: &Path,
    repo: &Path,
    tree: &str,
    parents: &[&str],
    message: &str,
) -> Result<String, String> {
    let mut cmd = Git::local(control).args(["commit-tree", tree]);
    for p in parents {
        cmd = cmd.args(["-p", p]);
    }
    Ok(cmd
        .args(["-F", "-"])
        .signed_as(repo)
        .input(format!("{message}\n").into_bytes())
        .run()?
        .line())
}

/// 分支往前移到 `to`（比對舊值 `old`：被砍重來不會移兩次）。
fn move_head(control: &Path, to: &str, old: &str) -> Result<(), String> {
    Git::local(control)
        .args(["update-ref", "-m", left::TIDY_LOG, "HEAD", to, old])
        .run()
        .map(|_| ())
}

/// 再試的結果：沒登入、沒裝 `gh` 各一句，其他是連不上。
fn retry(step: Step, pr: Option<PrEnd>) -> ProgramOutcome {
    let mins = RETRY_AFTER.as_secs() / 60;
    let detail = match step {
        Step::LoggedOut => {
            format!("gh 沒登入，在這台機器跑 gh auth login，登入後 {mins} 分鐘內自己接著收")
        }
        Step::NoGh => format!(
            "這台機器找不到 gh，裝好（https://cli.github.com）並跑 gh auth login 之後 {mins} 分鐘內自己接著收"
        ),
        Step::Flaky(why) => format!("連不上，{mins} 分鐘後再試：{why}"),
        Step::Wait | Step::Done(_) => format!("{mins} 分鐘後再試"),
    };
    outcome(TidyState::Retry, detail, pr)
}

/// 卡住：原因加自己刪的指令（照 README「工作的資料夾」列的全部，都寫完整路徑）。
fn stuck(
    ws: &OrderWorkspace,
    order: &ProgramOrder,
    why: String,
    pr: Option<PrEnd>,
) -> ProgramOutcome {
    // 跟 README「怎麼手動清」列的一樣：兩份資料夾與它們旁邊這件工作的 `.kept-`、`.new-`、`.drop-`、歸屬記號、暫存處。
    // 路徑一律加引號（資料夾路徑裡可能有空格），萬用字元放在引號外面。
    let (ai, control) = (ws.ai.as_os_str(), ws.control.as_os_str());
    let beside = |dir: &std::ffi::OsStr, suffix: &str| {
        let mut p = dir.to_os_string();
        p.push(suffix);
        format!("{}*", quote(&p))
    };
    let mut owner = ws.ai.as_os_str().to_os_string();
    owner.push(".owner");
    let mut paths: Vec<String> = vec![
        quote(ai),
        beside(ai, ".kept-"),
        beside(ai, ".new-"),
        beside(ai, ".drop-"),
        quote(&owner),
        quote(control),
        beside(control, ".new-"),
        beside(control, ".drop-"),
        beside(control, rerun_mark::NOTE_SUFFIX),
    ];
    if let Some(s) = &ws.staging {
        paths.push(beside(s.join(format!("j{}-", order.job)).as_os_str(), ""));
    }
    // 記下的樣子一起刪；存好的程式（`<keep>-<放棄的時間>.bundle`）不帶：那是放棄錯了拿回來用的。
    if let Some(d) = &ws.dropped
        && present(&left_file(&d.keep))
    {
        paths.push(quote(left_file(&d.keep).as_os_str()));
    }
    // 沒寫怎麼留的，至少說改動可能在哪；舊份一律列出來：下一行就是刪除指令，會連它們一起刪。
    let kept = kept_copies(&ws.ai, order.job).unwrap_or_default();
    let mut why = why;
    if !why.contains("\n要留：") {
        let places: Vec<String> = [&ws.ai, &ws.control]
            .into_iter()
            .filter(|p| p.exists())
            .map(|p| quote(p.as_os_str()))
            .collect();
        why.push_str(&format!("\n要留：有改動的話在 {}", places.join(" 與 ")));
    }
    if !kept.is_empty() {
        let kept: Vec<String> = kept.iter().map(|p| quote(p.as_os_str())).collect();
        why.push_str(&format!("\n改名留著的舊份裡也可能有：{}", kept.join("、")));
    }
    outcome(
        TidyState::Stuck,
        format!("{why}\n確定不要了就自己刪：rm -rf {}", paths.join(" ")),
        pr,
    )
}

/// 給人貼到終端機的路徑：包單引號，裡面的單引號換成 `'\''`。
fn quote(p: &std::ffi::OsStr) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"))
}

/// 第一段存好了：交 `todo`，`facts` 多帶 `tidy_saved`（巡查照這個起算幾點刪）。
fn saved(said: String, pr: Option<PrEnd>) -> ProgramOutcome {
    let mut o = outcome(TidyState::Todo, String::new(), pr);
    if let ProgramOutcome::Passed { facts, .. } = &mut o {
        facts.insert(SAVED.to_string(), Value::Str(said));
    }
    o
}

fn outcome(state: TidyState, detail: String, pr: Option<PrEnd>) -> ProgramOutcome {
    let mut facts = BTreeMap::new();
    facts.insert(STATE.to_string(), Value::Str(state.as_str().to_string()));
    facts.insert(DETAIL.to_string(), Value::Str(detail));
    if let Some(p) = pr {
        facts.insert(PR.to_string(), Value::Str(p.as_str().to_string()));
    }
    ProgramOutcome::Passed { facts, pr: None }
}
