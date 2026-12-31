//! `run-checks`：在控制程式那份（AI 改的檔取回之後）跑檢查腳本，紅的單獨重跑一次，交回過、不過或停下與檢查回報。
//! 怎麼判在 `foreman_core::check_run`；這裡只跑腳本、讀回報、看 git。
//! 合併那格把主分支併進來、GitHub 又沒開機器時也用這裡整套跑一次（`full`，叫的是 `github/merge.rs`）。
//!
//! 順序：
//! 1. 先抓一次主分支、校正工作分支的起點（`fetch_main_and_settle`；抓不到就停下），再算改了哪些路徑
//!    （從跟主分支分岔那點算，跟 `changed_lines` 同一個起點）。
//! 2. 照專案登記的 `pick` 挑檢查種類：每個路徑都對到 → 那幾種；有一個沒對到、專案沒登記、沒改任何檔 → 全跑。
//! 3. 拿腳本：專案登記了 `checks` → 讀主分支上那一版（AI 改得到工作分支上那支，不用它）；
//!    主分支沒有就停下。沒登記 → 用表裡凍結的那支。腳本寫進這次執行的資料夾，在控制程式那份的最上層跑。
//!    登記的那支在工作分支上跟主分支一字不差、而且可以執行（多數時候如此）：直接跑控制程式那份裡的那支；
//!    其餘（這次改了、主分支先動了、沒有執行權限）把主分支那版放在它旁邊跑（`Placed`）。兩種都在 repo 裡，
//!    腳本用自己的位置找 repo（`cd "$(dirname "$0")/.."` 這類寫法）才找得到。不蓋掉原本那支：第 7 步會看成檔被改過。
//!    最前面先照上一次留的紀錄還原（`rerun_mark::undo`）；沒有紀錄、分支卻跟上次取回的對不上就停下（`not_as_collected`）。
//! 4. 已追蹤的檔還原成 HEAD（上一次被砍在測試途中留下的改動不算到這次；被忽略的編譯結果留著），記下 HEAD；
//!    再把分支、提交與全部記號記在控制程式那份的外面（`rerun_mark::write`）。
//! 5. 第一次跑；有紅的就只重跑紅的（`FOREMAN_ONLY`）。挑了一部分而且過了就交出去，不跑全套（全套由專案在主分支上
//!    自己跑）；挑到的那部分一個都沒測到（共 0 個或全部跳過，`check_run::ran_nothing`）才同一格接著跑全套。
//! 6. 把腳本留在背景的程式全部收掉（`pen.rs`）；收不掉就停下，這次結果不算。不管第 5 步跑成什麼樣都收：
//!    之後的核對、與 `cmd_program.rs` 比盯著的檔才作數。中間不收，第一次跑起的服務重跑時還用得到。
//! 7. 核對 HEAD 還是第 4 步那顆、已追蹤的檔沒被改；不符算腳本起不來。
//!    看完就照第 4 步的紀錄還原（`rerun_mark::put_back`）：測試碰得到分支與記號，不還原的話結果退給 AI，AI 改完也取不回來。
//!    `handing` 只有等檢查那格做到一半才該在，跑之前先收掉，所以紀錄裡沒有它。
//!    之後多寫一處跑專案測試的地方，也要走 `go`：被砍時只有它留得下紀錄。
//! 8. 判（`check_run::judge`），交回結果與回報。
//!
//! 本機檢查排隊（`checks_queue.rs`）：派工單有鎖檔（正式版）時，第一次起腳本之前握住這台的位置，同一格的重跑、
//! 接著跑全套都在同一次握著裡，跑完才放。握著時給腳本 `HELD_ENV`、`LOCK_ENV`，腳本認得外面握著、不再排。
//! 跑檢查那格一直等（巡查放行前已經看過沒人握著，時限由巡查管）；合併那格的補跑等到它自己的截止時間就停（`Full::QueueLate`）。
//!
//! 每次跑之前擺好誘餌登入（`worker/decoy.rs`），腳本裡的 `gh` 只拿得到它；擺不好就不跑、停下。
//!
//! 每兩步之間叫一次 `mark`。被砍掉重來無妨：不推、不提交，只在控制程式那份跑測試（會留編譯結果，照 `.gitignore`）
//! 與寫執行資料夾；結果檔沒寫就不會寫進資料檔，不穩不會多記一次（`tests/run_checks.rs` 在每個 `mark` 砍一遍）。
//!
//! 保護不到：測試程式本身是 AI 寫的，跑的時候可以改寫回報檔、叫 repo 裡 AI 改得到的其他檔；HEAD 與已追蹤的檔有核對，
//! 其餘等把 AI 關起來的那一關一起看。它把 `GH_CONFIG_DIR` 改回去、直接讀登入檔、走 `.netrc` 或 ssh 鑰匙檔，仍碰得到真的登入。測試程式下 `foreman` 的寫入指令認得出是工作裡的 AI（這一格由 `foreman program`
//! 起成程式單位，不在你登入那一組，見 `who`），核准這類不收；它自己改回報檔照樣擋不住。
//!
//! 跑多久：跑檢查那格自己不計時（查專案與合併那兩格會，見 `Runner::until`）。巡查照步驟表這一格的 `timeout_min`（沒寫是 `DEFAULT_PROGRAM_MIN`，30 分鐘）判逾時、
//! 停下這一格；測試慢的專案在步驟表把這一格的 `timeout_min` 寫長。電腦擠的時候不算進去、最多多給一倍（`engine/mod.rs`）。
//! 那只管巡查判的：查專案、跟 GitHub 有關的四格自己計時，不跟著延，到了就收掉。合併那格步驟表給 180 分鐘，擠的時候也夠，停下還能按〔放行重跑〕重算。
//!
//! 腳本印的字只讀檔尾 `OUTPUT_KEPT`，讀完檔案也只留那段：一直印字的測試會寫滿單一檔的上限（`worker/service.rs` 的
//! `LIMITS`），整份讀 foreman 自己先吃爆，留著硬碟也會滿（執行資料夾不清）。

use super::message::{CheckFacts, CheckPlace, OrderWorkspace, ProgramOrder, ProgramOutcome};
use super::pen::{Pen, Stuck};
use super::workspace::{broken, need, no_control};
use super::{BackgroundDone, Mark, Watched};
use crate::checks_queue::{self, Guard, Held, Late};
use crate::cmd_job::shell_word;
use crate::engine::program::github::short;
use crate::engine::program::workspace::branch::PREFIX;
use crate::engine::program::workspace::open::{NoMain, fetch_main_and_settle};
use crate::engine::program::workspace::rerun_mark;
use crate::github::gh::{Gh, Mode};
use crate::worker::decoy;
use crate::workspace::git::{Git, clear_locks};
use crate::workspace::{
    MAIN_SCRIPT, REF_AI_HEAD, REF_HANDING, branch, changed_paths, drop_ref, file_at, git_dir, head,
    main_ref, read_ref, remove_tree, reset_tracked, tracked_changes,
};
use foreman_core::check_report::{
    self, CHECKS_ENV, CheckReport, MAY_LEAVE_ENV, ONLY_ENV, REPORT_ENV,
};
use foreman_core::check_run::{self, Attempt, Before, First, Round, Verdict};
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// 腳本寫在執行資料夾裡的檔名。
const SCRIPT_FILE: &str = "checks-script";

/// 這次給不給腳本「可以只查語法」的開關、為什麼，寫在執行資料夾裡（不清）：整套一直在這台跑時查得到原因。
/// 改到檢查本身的那種由腳本自己判，看它印的字。
const MAY_LEAVE_FILE: &str = "may-leave.txt";

/// 改了檢查腳本時，結論多寫的一句。
pub const SCRIPT_CHANGED: &str = "這次改了檢查腳本，跑的是主分支那版；新版要合併後才生效";

/// 腳本印的字留檔尾多少。只有最後 20 行會給人與 AI 看，太長還會再截（`foreman_core::check_run::tail`）；1 MB 夠找到那 20 行。
const OUTPUT_KEPT: u64 = 1 << 20;

/// 腳本遇「檔案忙碌」（Text file busy）最多再試多久（見 `spawn_retrying_busy`）。換程式平常幾毫秒、機器很忙時量到近 100 毫秒，2 秒約 20 倍餘裕；
/// 不要為了蓋住紅而調大：到 2 秒還在忙就不是那種情況。
pub const BUSY_LIMIT: Duration = Duration::from_secs(2);

pub fn run(order: &ProgramOrder, mark: Mark) -> Result<BackgroundDone, String> {
    let ws = match need(order) {
        Ok(ws) => ws,
        Err(o) => return Ok(o.into()),
    };
    let control = &ws.control;
    let Some(dir) = order.dir.as_deref() else {
        return Ok(broken("派工單沒有這次執行的資料夾").into());
    };
    if !git_dir(control).is_dir() {
        return Ok(no_control(control, "跑檢查").into());
    }
    clear_locks(&git_dir(control))?;
    if let Some(why) = rerun_mark::undo_or_say(control)? {
        return Ok(broken(why).into());
    }
    if let Some(why) = not_as_collected(control, &ws.title)? {
        return Ok(broken(why).into());
    }
    let branch = &ws.project.branch;
    // 待決定第 4 題：讀主分支最新那一版。抓不到停下，不改用舊的那份。
    match fetch_main_and_settle(control, branch) {
        Ok(()) => {}
        Err(NoMain::Fetch(e)) => {
            return Ok(broken(format!("跑檢查前抓不到主分支：{e}")).into());
        }
        Err(e) => return Ok(broken(String::from(e)).into()),
    }
    let changed = changed_paths(control, branch)?;
    let picked = pick(order, &changed);
    mark("checks:picked")?;
    let found = match script_of(order, ws, &changed)? {
        Ok(found) => found,
        Err(stop) => return Ok(broken(stop).into()),
    };
    let script_changed = found.changed;
    let may_leave = may_leave(ws, dir)?;
    // 不給截止時間就一直等，不會回 `Late`。
    let turn = take_turn(order, control, "跑檢查", None).unwrap_or_else(|Late| Guard::none());
    let ran = go(
        order,
        control,
        dir,
        &found,
        picked,
        may_leave,
        turn.held(),
        None,
        mark,
    )?;
    let rounds = match ran.rounds {
        Ok(rounds) => rounds,
        Err(why) => return Ok(failed(why, script_changed).into()),
    };
    if let Some(why) = ran.moved {
        return Ok(failed(why, script_changed).into());
    }
    mark("checks:verified")?;
    judged(order, &rounds, ran.tested, script_changed, true)
}

/// 可不可以讓腳本只查排版和語法：問得到、而且專案是公開的才可以。其他一律當私人（整套在這台跑，寧可多跑）。
/// 派工單沒有 `github`（步驟表沒有等檢查與合併兩格、解不出 repo）就不問。結論寫進 `MAY_LEAVE_FILE`。
fn may_leave(ws: &OrderWorkspace, dir: &Path) -> Result<bool, String> {
    let (may, why) = match visibility(ws) {
        Ok(()) => (true, "給了：專案公開".to_string()),
        Err(why) => (false, format!("沒給：{why}")),
    };
    let path = dir.join(MAY_LEAVE_FILE);
    std::fs::write(&path, format!("{why}\n"))
        .map_err(|e| format!("寫不進 {}：{e}", path.display()))?;
    Ok(may)
}

/// 公開回 `Ok`，其他回原因。
fn visibility(ws: &OrderWorkspace) -> Result<(), String> {
    let Some(github) = &ws.github else {
        return Err("步驟表沒有等檢查與合併那兩步，或專案的遠端解不出 GitHub 的 repo".to_string());
    };
    let mode = match (&github.fake, &ws.project.remote) {
        (None, _) => Mode::Gh,
        (Some(state), Some(remote)) => Mode::Fake {
            state: state.clone(),
            remote: PathBuf::from(remote),
        },
        (Some(_), None) => return Err("問不到（假 GitHub 要專案有本機的遠端）".to_string()),
    };
    let out = Gh::new(mode, &github.repo)
        .visibility()
        .map_err(|e| format!("問不到（{e}）"))?;
    if out.code != 0 {
        return Err(format!("問不到（{}）", out.first_error()));
    }
    let said: Option<serde_json::Value> = serde_json::from_str(&out.stdout).ok();
    match said.and_then(|v| v["private"].as_bool()) {
        Some(false) => Ok(()),
        Some(true) => Err("專案是私人的".to_string()),
        None => Err("回應看不懂".to_string()),
    }
}

/// 沒有紀錄可照時的後備：切在工作分支上，現在這一版卻不是上次取回的那一版（`ai-head`），回停下的原因。
/// 照步驟表走到這裡一定剛取回過，兩個一樣；不一樣多半是更新 foreman 之前的檢查被中斷，測試動了分支。照跑的話會把別人的提交當成自己的。
/// `ai-head` 測試也碰得到：標題認得出是這件自己存的（取回、壓成一顆、併主分支）才附換回去的指令，不然照貼會換到別人那顆。
fn not_as_collected(control: &Path, title: &str) -> Result<Option<String>, String> {
    let Some(b) = branch(control)?.filter(|b| b.starts_with(PREFIX)) else {
        return Ok(None);
    };
    let now = head(control)?;
    let ai = read_ref(control, REF_AI_HEAD)?;
    if ai.as_ref() == Some(&now) {
        return Ok(None);
    }
    let subject = match &ai {
        // 不用 `%s`：標題有好幾行時它會接成一行，跟工作標題的第一行對不上。
        Some(a) => (Git::local(control).args(["log", "-1", "--format=%B", a]))
            .output()?
            .line()
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .to_string(),
        None => String::new(),
    };
    let Some(ai) = ai.filter(|_| made_here(&subject, title)) else {
        return Ok(Some(format!(
            "控制程式那份現在在 {}，跟上次取回 AI 改動時的那一版不一樣，也認不出那一版是不是這件工作自己的，沒有跑檢查。\n\
             多半是上一次檢查被中斷、測試動了分支。按〔放棄〕另開一件（資料夾會留著，那裡會寫怎麼留、怎麼刪）。",
            short(&now)
        )));
    };
    let git = format!("git -C {}", shell_word(&control.to_string_lossy()));
    let kept = format!("kept-{}", short(&now));
    Ok(Some(format!(
        "控制程式那份現在在 {}，跟上次取回 AI 改動時的 {}「{subject}」不一樣，沒有跑檢查。\n\
         多半是上一次檢查被中斷、測試動了分支。要回到 {}，在終端機貼這行，再按〔放行重跑〕（現在那一版另存成分支 {kept}，沒存成提交的不留）：\n\
         {git} branch {kept} && {git} -c core.hooksPath=/dev/null checkout -f -B {} {ai}",
        short(&now),
        short(&ai),
        short(&ai),
        shell_word(&b)
    )))
}

/// 標題是 foreman 替這件工作存提交時寫的那種：取回、壓成一顆用工作標題，併主分支的看開頭。
pub(super) fn made_here(subject: &str, title: &str) -> bool {
    // 工作標題有好幾行時，提交的標題只是第一行。
    let title = title.trim().lines().next().unwrap_or_default().trim_end();
    subject == title || subject.starts_with(MERGED_MAIN)
}

/// 自動併主分支那顆的標題開頭（`github/merge.rs` 的 `catch_up`）。
pub(super) const MERGED_MAIN: &str = "併進主分支";

/// 合併那格重跑的結果。只有 `Done` 的結果算數。
pub(super) enum Full {
    /// 跑完、判過了：過、沒過（含沒寫出回報）或停下。
    /// 第二個：測試把控制程式那份切走過的，那時切在哪（已經換回來了）。
    Done(Box<BackgroundDone>, Option<String>),
    /// 到 `until` 還沒跑完。
    Late,
    /// 到 `until` 還沒排到本機檢查的位置，腳本沒有起。
    QueueLate,
    /// 換了提交、改了進版控的檔：給人看的原因。
    Moved(String),
    /// 收不光、關不住、起不來，或 git 出錯：給人看的原因。
    Stuck(String),
}

/// 合併那格用：主分支併進來之後，在這台電腦整套重跑。呼叫的一方這一輪剛抓過主分支，這裡不再抓：再抓會拿到還沒併進來的腳本。
/// 外層的 `Err` 只有 `mark` 回錯（被砍）：其他出錯都是 `Stuck`，呼叫的一方才有機會再還原一次。
/// `rounds` 由呼叫的一方留著：同一次執行跑兩次時，同一個測試第二次不穩只有這裡認得出來。
/// 先後不能換：收不光 → 到時限 → 檔變了 → 看回報。被收掉的腳本多半沒寫回報，先看回報會說成「沒寫回報」。
pub(super) fn full(
    order: &ProgramOrder,
    until: Instant,
    rounds: &mut Vec<Round>,
    mark: Mark,
) -> Result<Full, String> {
    let mut killed = false;
    let ran = full_or_err(order, until, rounds, &mut |m| {
        let said = mark(m);
        killed |= said.is_err();
        said
    });
    match ran {
        Err(why) if !killed => Ok(Full::Stuck(why)),
        other => other,
    }
}

fn full_or_err(
    order: &ProgramOrder,
    until: Instant,
    rounds: &mut Vec<Round>,
    mark: Mark,
) -> Result<Full, String> {
    let (Ok(ws), Some(dir)) = (need(order), order.dir.as_deref()) else {
        return Err("派工單沒有資料夾".to_string());
    };
    let Some(registered) = ws.project.checks.as_deref() else {
        return Err("專案沒有登記檢查腳本".to_string());
    };
    let control = &ws.control;
    let changed = changed_paths(control, &ws.project.branch)?;
    let found = on_main(ws, registered, &changed)?.ok_or_else(|| not_on_main(ws, registered))?;
    let Ok(turn) = take_turn(order, control, "合併前補跑整套", Some(until)) else {
        return Ok(Full::QueueLate);
    };
    // 合併那格的補跑一律整套：就是因為 GitHub 沒跑才補。
    let ran = go(
        order,
        control,
        dir,
        &found,
        None,
        false,
        turn.held(),
        Some(until),
        mark,
    )?;
    if ran.late {
        return Ok(Full::Late);
    }
    if let Some(why) = ran.moved {
        return Ok(Full::Moved(why));
    }
    mark("checks:verified")?;
    let done = match ran.rounds {
        Err(why) => failed(why, found.changed).into(),
        Ok(new) => {
            rounds.extend(new);
            judged(order, rounds, ran.tested, found.changed, false)?
        }
    };
    Ok(Full::Done(Box::new(done), ran.away))
}

/// 跑完、收光、還原之後的樣子。`moved` 有值的結果不算，呼叫的一方要看。
struct Ran {
    /// 裡層的 `Err` 是腳本沒寫出看得懂的回報。
    rounds: Result<Vec<Round>, String>,
    /// 測的是哪一個提交。
    tested: String,
    /// 有一次到 `until` 被收掉。
    late: bool,
    /// 測試換了提交、弄掉分支、改了進版控的檔：給人看的原因（還原之前看的）。
    moved: Option<String>,
    /// 測試切走過的，那時切在哪。
    away: Option<String>,
}

/// 起腳本前握住本機檢查的位置；派工單沒給鎖檔（開發版、換版前派的）就不握。`until` 到了還沒輪到回 `Late`，空的是一直等。
pub(super) fn take_turn(
    order: &ProgramOrder,
    control: &Path,
    what: &str,
    until: Option<Instant>,
) -> Result<Guard, Late> {
    match &order.checks_lock {
        Some(lock) => {
            let what = format!("foreman 工作 {} {what}", order.job);
            checks_queue::hold(lock, &what, control, until)
        }
        None => Ok(Guard::none()),
    }
}

/// 記下現在的樣子、擺好腳本、跑（`picked` 空的是全套）、把留下的程式收光、照記的還原。收不光回錯，紀錄留給下一次。
/// `may_leave`：腳本可以只查排版和語法（`may_leave` 那支函式判的）。`queue`：誰握著本機檢查的位置（`take_turn`）。
#[expect(
    clippy::too_many_arguments,
    reason = "跑一輪要的東西就是這幾樣，包成 struct 只是換個地方列"
)]
fn go(
    order: &ProgramOrder,
    control: &Path,
    dir: &Path,
    script: &Script,
    picked: Option<Vec<String>>,
    may_leave: bool,
    queue: Option<&Held>,
    until: Option<Instant>,
    mark: Mark,
) -> Result<Ran, String> {
    let placed = put_script(control, dir, script, mark)?;
    let tested = head(control)?;
    mark("checks:reset")?;
    // 走到這裡都取回過了，它本來就不在；在的話是上一次跑到一半被砍留下的，照原樣保住會讓等檢查那格退錯地方。
    drop_ref(control, REF_HANDING)?;
    let mut runner = Runner::new(order, &placed, control, dir)?;
    runner.until = until;
    runner.may_leave = may_leave;
    runner.queue = queue.cloned();
    let main = order.workspace.as_ref().map(|w| w.project.branch.as_str());
    rerun_mark::write(control, main)?;
    let ran = all_rounds(&mut runner, picked, mark);
    // 不管跑成什麼樣都先收光：之後的核對與還原才作數。收不光就留著紀錄，下一次再還原。
    runner.shut()?;
    clear_locks(&git_dir(control))?;
    // 先看、還原完才往外丟：看的途中出錯就出去的話，每次重跑都停在同一句。
    let moved = match head(control) {
        Ok(_) => moved(control, &tested),
        Err(_) => Ok(Some(
            "檢查途中工作分支被刪掉或弄壞，這次結果不算".to_string(),
        )),
    };
    let away = rerun_mark::put_back(control)?;
    Ok(Ran {
        rounds: ran?,
        tested,
        late: runner.late,
        moved: moved?,
        away,
    })
}

/// 照跑完的幾輪判，組成交回的結果。`keep_left`：記下腳本留給 GitHub 的關名（跑檢查那格）；合併那格的重跑不記，
/// 名單照跑檢查那格的那份算（`Reader::left_to_github`）。
fn judged(
    order: &ProgramOrder,
    rounds: &[Round],
    tested: String,
    script_changed: bool,
    keep_left: bool,
) -> Result<BackgroundDone, String> {
    let before: Vec<Before> = (order.flaky_before.iter())
        .map(|b| Before {
            name: b.name.clone(),
            first_red: b.first_red.clone(),
        })
        .collect();
    let verdict = check_run::judge(rounds, &before);
    let Some(saved) = check_run::saved(rounds) else {
        return Err("一輪檢查都沒跑".to_string());
    };
    let code = verdict.code().to_string();
    // 最後一輪第一次跑的回報：單獨重跑紅的那次不寫名單。挑了一部分而且測到東西就停在那一輪，名單照那輪的。
    let left = (rounds.last()).map(|r| r.report.left.clone());
    let outcome = match verdict {
        Verdict::Pass => ProgramOutcome::Passed {
            facts: Default::default(),
            pr: None,
        },
        Verdict::Fail(why) => failed(why, script_changed),
        Verdict::Stop(why) => ProgramOutcome::Broken {
            reason: with_note(why, script_changed),
            doubt: None,
        },
    };
    Ok(BackgroundDone {
        outcome,
        report: Some(CheckReport {
            format: check_report::FORMAT,
            total: saved.total,
            red: saved.red,
            skipped: saved.skipped,
            left: left.clone().unwrap_or_default(),
        }),
        checks: Some(CheckFacts {
            place: CheckPlace::Local,
            outcome: code,
            flaky: saved.flaky,
            first_red: saved.first_red,
            head: tested,
            full: saved.full,
            script_changed,
            left: left.filter(|_| keep_left),
        }),
        probe: None,
        ci: None,
        judged: None,
        watched: Watched::default(),
    })
}

/// 這一格要跑的幾輪：沒挑就跑一輪全套；挑了一部分就跑那部分，過了或紅了都停在那一輪，
/// 只有那部分一個都沒測到（`check_run::ran_nothing`）才接著跑全套。裡層的 `Err` 同 `one_round`。
fn all_rounds(
    runner: &mut Runner,
    picked: Option<Vec<String>>,
    mark: Mark,
) -> Result<Result<Vec<Round>, String>, String> {
    let full = picked.is_none();
    let checks = picked.unwrap_or_default();
    let first = match one_round(runner, &checks, full, mark)? {
        Ok(r) => r,
        Err(why) => return Ok(Err(why)),
    };
    // 挑出來的那幾種過了、紅了都交出去；一個都沒測到才接一輪全套，不然等於沒跑就過。最多兩輪，不用迴圈。
    let nothing = check_run::ran_nothing(first.report.total, first.report.skipped.len()).is_some();
    let then_full = !full && first.red.is_empty() && nothing;
    let mut rounds = vec![first];
    if then_full {
        match one_round(runner, &[], true, mark)? {
            Ok(r) => rounds.push(r),
            Err(why) => return Ok(Err(why)),
        }
    }
    Ok(Ok(rounds))
}

/// 一輪：跑一次，有紅的只重跑紅的。腳本沒寫出看得懂的回報回裡層的 `Err`（給人看的原因）。
/// 查專案（`probe.rs`）也用這一段：兩邊判紅的方式要一樣，查過了真的跑才不會紅。
pub(super) fn one_round(
    runner: &mut Runner,
    checks: &[String],
    full: bool,
    mark: Mark,
) -> Result<Result<Round, String>, String> {
    let first = runner.attempt(checks, None)?;
    mark("checks:first")?;
    let still = match check_run::first(&first) {
        Err(why) => return Ok(Err(why)),
        Ok(First::Clean) => None,
        Ok(First::Rerun(names)) => {
            let again = runner.attempt(checks, Some(&names))?;
            mark("checks:rerun")?;
            match check_run::rerun(&names, &again) {
                Ok(still) => Some(still),
                Err(why) => return Ok(Err(why)),
            }
        }
    };
    let Ok(report) = first.report else {
        return Err("第一次跑的回報不見了".to_string());
    };
    Ok(Ok(check_run::round(report, still, &first.output, full)))
}

/// 腳本起不來（待決定第 1 題：退回給 AI，它看得到輸出、多半是改到編譯不過）。
fn failed(why: String, script_changed: bool) -> ProgramOutcome {
    ProgramOutcome::Failed {
        reason: with_note(why, script_changed),
        pr: None,
    }
}

/// 改了檢查腳本時原因多一句（見 `SCRIPT_CHANGED`）。
fn with_note(why: String, script_changed: bool) -> String {
    if script_changed {
        format!("{why}\n{SCRIPT_CHANGED}")
    } else {
        why
    }
}

/// 照 `pick` 挑：回要跑的檢查種類；全跑回 `None`。
fn pick(order: &ProgramOrder, changed: &[String]) -> Option<Vec<String>> {
    if order.pick.is_empty() || changed.is_empty() {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    for path in changed {
        let hits: Vec<&String> = (order.pick.iter())
            .filter(|p| p.paths.iter().any(|want| covers(want, path)))
            .flat_map(|p| p.run.iter())
            .collect();
        if hits.is_empty() {
            return None;
        }
        for h in hits {
            if !out.contains(h) {
                out.push(h.clone());
            }
        }
    }
    Some(out)
}

/// `pick` 的一個路徑對不對得到改動的路徑：`/` 結尾是那個資料夾底下全部，其他是剛好那個檔。
fn covers(want: &str, path: &str) -> bool {
    match want.strip_suffix('/') {
        Some(_) => path.starts_with(want),
        None => path == want,
    }
}

/// 要跑的腳本。
pub(super) struct Script {
    text: Vec<u8>,
    /// 這次改了登記的腳本。
    changed: bool,
    /// 登記的那支在 repo 裡的路徑；步驟表那支沒有。
    rel: Option<String>,
    /// 登記的那支在 HEAD 上跟主分支一字不差。
    same: bool,
}

/// 找要跑的腳本；找不到回停下的原因（裡層的 `Err`）。
fn script_of(
    order: &ProgramOrder,
    ws: &OrderWorkspace,
    changed: &[String],
) -> Result<Result<Script, String>, String> {
    if let Some(registered) = ws.project.checks.as_deref() {
        return Ok(on_main(ws, registered, changed)?.ok_or_else(|| not_on_main(ws, registered)));
    }
    Ok(match &order.script {
        Some(s) => Ok(Script {
            text: s.text.clone().into_bytes(),
            changed: false,
            rel: None,
            same: false,
        }),
        None => Err("沒有檢查腳本：步驟表這一格沒寫 script，專案也沒登記 --checks".to_string()),
    })
}

fn not_on_main(ws: &OrderWorkspace, registered: &str) -> String {
    format!(
        "登記的檢查腳本 {} 在主分支（origin/{}）找不到：先把它合進主分支，或用 foreman project set 改登記的路徑，再按再試",
        git_path(registered),
        ws.project.branch
    )
}

/// 登記的腳本在主分支（`main_ref`）上那一版（呼叫的一方先抓過）；那裡沒有回 `None`。
pub(super) fn on_main(
    ws: &OrderWorkspace,
    registered: &str,
    changed: &[String],
) -> Result<Option<Script>, String> {
    let control = &ws.control;
    // 登記時收 `./scripts/x.sh` 這種寫法；git 印的改檔清單沒有 `./`，整理成同一種寫法才比得到。
    let path = git_path(registered);
    let Some(text) = file_at(control, &main_ref(&ws.project.branch), &path)? else {
        return Ok(None);
    };
    let same = file_at(control, "HEAD", &path)?.as_ref() == Some(&text);
    Ok(Some(Script {
        text,
        changed: changed.contains(&path),
        rel: Some(path),
        same,
    }))
}

/// repo 裡的相對路徑寫成 git 印的樣子：拿掉 `.` 與空的段（`./a//b.sh` → `a/b.sh`）。
pub(super) fn git_path(rel: &str) -> String {
    let parts: Vec<&str> = rel
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    parts.join("/")
}

/// 腳本擺好、已追蹤的檔還原成 HEAD，回要跑哪一支：登記的那支在 HEAD 上跟主分支一字不差、而且可以執行就直接跑 repo 裡
/// 那支，不然跑它旁邊那份。步驟表那支、上層資料夾被工作分支換成檔或捷徑的，跑執行資料夾那份。
/// 執行資料夾那份每次都寫：事後查得到這次用的是哪一版。
pub(super) fn put_script<'a>(
    control: &'a Path,
    dir: &Path,
    script: &'a Script,
    mark: Mark,
) -> Result<Placed<'a>, String> {
    let copied = dir.join(SCRIPT_FILE);
    write_script(&copied, &script.text)?;
    mark("checks:script")?;
    reset_tracked(control)?;
    let fixed = |at| Placed { at, beside: None };
    let Some(rel) = script.rel.as_deref() else {
        return Ok(fixed(copied));
    };
    if !real_folders(control, rel, true)? {
        return Ok(fixed(copied));
    }
    // 還原之後，控制程式那份裡的那支就是 HEAD 那版（含可不可以執行）。
    let own = control.join(rel);
    let at = own.with_file_name(beside_name(&own));
    remove_tree(&at)?; // 上一次被砍留下的
    if script.same && is_executable(&own) {
        return Ok(fixed(own));
    }
    let text = &script.text;
    Ok(Placed {
        at,
        beside: Some(Beside { control, rel, text }),
    })
}

/// 擺好的腳本。`beside` 有值的是登記的那支旁邊那份：每跑一次重寫，用完刪掉。
pub(super) struct Placed<'a> {
    at: PathBuf,
    beside: Option<Beside<'a>>,
}

struct Beside<'a> {
    control: &'a Path,
    rel: &'a str,
    text: &'a [u8],
}

impl Placed<'_> {
    /// 每跑一次之前叫，回要跑的那支。上一次跑的測試可能改過、刪過它，或把上層換成捷徑；查專案每一段之前也會把
    /// 沒進版控的檔清光。先刪再新建（`create_new`），不順著捷徑寫。
    fn ready(&self) -> Result<&Path, String> {
        if let Some(b) = &self.beside {
            if !real_folders(b.control, b.rel, true)? {
                return Err(format!(
                    "{} 的上層資料夾在檢查途中被換成檔或捷徑，檢查腳本放不進去",
                    b.rel
                ));
            }
            remove_tree(&self.at)?;
            (File::options().write(true).create_new(true).open(&self.at))
                .and_then(|mut f| f.write_all(b.text))
                .map_err(|e| format!("寫不進 {}：{e}", self.at.display()))?;
            set_executable(&self.at)?;
        }
        Ok(&self.at)
    }
}

impl Drop for Placed<'_> {
    /// 刪不掉不算錯：結果已經有了，下一次跑檢查開頭會再刪。
    fn drop(&mut self) {
        if let Some(b) = &self.beside
            && real_folders(b.control, b.rel, false) == Ok(true)
        {
            let _ = remove_tree(&self.at);
        }
    }
}

/// `rel` 的上層從 repo 最上層往下每一段都是真的資料夾；`make` 時缺的補上。有一段是檔或捷徑（或缺了沒補）回 `false`：
/// 在那裡寫、刪會動到別的地方的檔。
fn real_folders(control: &Path, rel: &str, make: bool) -> Result<bool, String> {
    let mut at = control.to_path_buf();
    let above = rel.rsplit_once('/').map_or("", |(above, _)| above);
    for part in above.split('/').filter(|p| !p.is_empty()) {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Ok(false),
            Err(e) if e.kind() == ErrorKind::NotFound && !make => return Ok(false),
            Err(e) if e.kind() == ErrorKind::NotFound => {
                std::fs::create_dir(&at).map_err(|e| format!("建不了 {}：{e}", at.display()))?
            }
            Err(e) => return Err(format!("看不到 {} 是什麼：{e}", at.display())),
        }
    }
    Ok(true)
}

/// 旁邊那份的檔名：`MAIN_SCRIPT` 加原檔名。副檔名只留 node 的（node 靠它決定怎麼讀），其餘靠檔案第一行 `#!` 起；
/// 留著的話，專案裡掃「每一支 .py」的測試會掃到這份。
fn beside_name(own: &Path) -> String {
    const NODE: [&str; 6] = ["js", "mjs", "cjs", "ts", "mts", "cts"];
    let node = (own.extension()).is_some_and(|e| NODE.iter().any(|n| e == *n));
    let name = if node {
        own.file_name()
    } else {
        own.file_stem()
    };
    format!(
        "{MAIN_SCRIPT}{}",
        name.unwrap_or_default().to_string_lossy()
    )
}

fn write_script(path: &Path, text: &[u8]) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("寫不進 {}：{e}", path.display()))?;
    set_executable(path)
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::symlink_metadata(path)
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(_: &Path) -> bool {
    false
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("設不了 {} 可執行：{e}", path.display()))
}

#[cfg(not(unix))]
fn set_executable(_: &Path) -> Result<(), String> {
    Ok(())
}

/// 檢查途中 HEAD 被換、已追蹤的檔被改：回原因。
pub(super) fn moved(control: &Path, tested: &str) -> Result<Option<String>, String> {
    let now = head(control)?;
    if now != tested {
        return Ok(Some(format!(
            "檢查途中控制程式那份換了一顆提交（跑之前 {tested}，跑完 {now}），這次結果不算"
        )));
    }
    let touched = tracked_changes(control)?;
    if !touched.is_empty() {
        return Ok(Some(format!(
            "檢查途中改了已追蹤的檔，這次結果不算：{}",
            touched.join("、")
        )));
    }
    Ok(None)
}

/// 跑腳本的一方：每跑一次編號加一，回報、輸出、名單各寫一個檔（`report-<n>.json`、`output-<n>.txt`、`only-<n>.txt`）。
/// 要跑的都跑完，呼叫的一方叫 `shut` 收光，才往下核對。
pub(super) struct Runner<'a> {
    script: &'a Placed<'a>,
    control: &'a Path,
    dir: &'a Path,
    /// 誘餌登入的資料夾：派工單寫的那個，沒寫用這次執行資料夾裡的。
    decoy: PathBuf,
    n: u32,
    /// 幾點前要跑完，到點就把腳本整組收掉。空的不限：跑檢查那格由巡查照步驟表的 `timeout_min` 判逾時。
    pub(super) until: Option<Instant>,
    /// 有一次到點被收掉。
    pub(super) late: bool,
    /// 第一次跑（沒點名）時給腳本 `MAY_LEAVE_ENV`。只有跑檢查那格會設。
    may_leave: bool,
    /// 誰握著本機檢查的位置（`take_turn`）：有的話告訴腳本，它就不再排、也不會等自己。
    pub(super) queue: Option<Held>,
    /// 關住腳本的那一組。
    pen: Pen,
}

impl<'a> Runner<'a> {
    /// 關不住腳本時回錯（給人看的原因），呼叫的一方不跑、停下。
    pub(super) fn new(
        order: &ProgramOrder,
        script: &'a Placed<'a>,
        control: &'a Path,
        dir: &'a Path,
    ) -> Result<Runner<'a>, String> {
        Ok(Runner {
            script,
            control,
            dir,
            decoy: (order.decoy.clone()).unwrap_or_else(|| dir.join(decoy::DIR)),
            n: 0,
            until: None,
            late: false,
            may_leave: false,
            queue: None,
            pen: Pen::open(order, dir)?,
        })
    }

    /// 把到現在為止腳本留在背景的程式全部收掉。可以叫很多次，收完還能再跑。
    pub(super) fn shut(&mut self) -> Result<(), Stuck> {
        self.pen.shut()
    }

    fn attempt(&mut self, checks: &[String], only: Option<&[String]>) -> Result<Attempt, String> {
        self.n += 1;
        let n = self.n;
        let report_path = self.dir.join(format!("report-{n}.json"));
        let output_path = self.dir.join(format!("output-{n}.txt"));
        let _ = std::fs::remove_file(&report_path);
        let out = std::fs::File::create(&output_path)
            .map_err(|e| format!("建不了 {}：{e}", output_path.display()))?;
        let err = out
            .try_clone()
            .map_err(|e| format!("建不了 {}：{e}", output_path.display()))?;
        // 每跑一次重擺一次：上一次跑的測試程式可能改過它。擺不好就不跑，停下寫原因。
        decoy::place(&self.decoy)?;
        let mut cmd = Command::new(self.script.ready()?);
        // 測試程式是 AI 寫的：`gh` 只給誘餌登入，會蓋過它的權杖變數拿掉，雲端登入指到空的位置。`SSH_AUTH_SOCK` 另外讓它能拿你的 ssh 鑰匙連到別台、
        // 再連回來進到你登入那一組（在那裡下的核准會被認成你本人；直接 ssh 回本機的 `who` 認得出來）。
        // 後兩個讓它能叫系統另開程式，兩個都要拿掉：只剩一個照樣連得到使用者層 systemd。
        // 名字像金鑰的變數不查（跟起 AI 不同）：專案的測試可能正當地要用。
        // 拿掉任一項 tests/run_checks_who.rs 會紅。
        for name in decoy::REMOVE {
            cmd.env_remove(name);
        }
        decoy::no_cloud(&mut cmd, self.dir);
        cmd.current_dir(self.control)
            .env(decoy::ENV, &self.decoy)
            .env_remove("XDG_RUNTIME_DIR")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env(REPORT_ENV, &report_path)
            .env(CHECKS_ENV, checks.join(" "))
            .env_remove(ONLY_ENV)
            // 外面剛好設了也不能漏進來：foreman 自己的測試會讀到外層的值而誤紅。
            .env_remove(MAY_LEAVE_ENV)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err));
        if let Some(names) = only {
            let only_path: PathBuf = self.dir.join(format!("only-{n}.txt"));
            let text: String = names.iter().map(|n| format!("{n}\n")).collect();
            std::fs::write(&only_path, text)
                .map_err(|e| format!("寫不進 {}：{e}", only_path.display()))?;
            cmd.env(ONLY_ENV, &only_path);
        } else if self.may_leave {
            // 點名重跑不給：那次不照改動挑，給了會只查語法、被點名的紅測試沒跑卻回報沒有紅的。
            cmd.env(MAY_LEAVE_ENV, "1");
        }
        // 沒握著時也拿掉：外面帶進來的舊值會讓腳本以為有人握著。
        match &self.queue {
            Some(held) => cmd
                .env(checks_queue::HELD_ENV, held.pid.to_string())
                .env(checks_queue::LOCK_ENV, &held.path),
            None => cmd
                .env_remove(checks_queue::HELD_ENV)
                .env_remove(checks_queue::LOCK_ENV),
        };
        cmd.process_group(0);
        let status = match self.pen.spawn(&mut cmd)? {
            Ok(child) => {
                let (status, late) = wait(child, self.until)?;
                self.late |= late;
                status
            }
            // 起不來（沒有開頭那行 `#!`、沒有執行權限……）跟沒寫回報同一種：退回給 AI，原因附系統的錯誤。
            Err(e) => {
                return Ok(Attempt {
                    code: None,
                    report: Err(format!("檢查腳本起不來：{e}")),
                    output: String::new(),
                });
            }
        };
        let output =
            String::from_utf8_lossy(&end_of(&output_path).unwrap_or_default()).into_owned();
        let report = match std::fs::read_to_string(&report_path) {
            Ok(text) => check_report::parse(&text),
            Err(_) => Err(format!("沒寫回報檔（{REPORT_ENV}）")),
        };
        Ok(Attempt {
            code: status.code(),
            report,
            output,
        })
    }
}

/// 讀檔尾 `OUTPUT_KEPT`（切在字中間沒關係，讀的一方會換掉）；更長的檔換成只剩這段。
/// 另寫一份再換掉、不原地剪短：腳本留在背景的程式可能還開著原本那份在寫。換不成就留著原本的，不算錯。
fn end_of(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let cut = file.metadata()?.len().saturating_sub(OUTPUT_KEPT);
    file.seek(SeekFrom::Start(cut))?;
    let mut end = Vec::new();
    file.take(OUTPUT_KEPT).read_to_end(&mut end)?;
    if cut > 0 {
        let short = path.with_extension("short");
        let head = format!("（前面 {} MB 沒有留）\n", cut.div_ceil(1_000_000));
        let put = std::fs::write(&short, [head.as_bytes(), &end].concat());
        if put.and_then(|()| std::fs::rename(&short, path)).is_err() {
            let _ = std::fs::remove_file(&short);
        }
    }
    Ok(end)
}

/// 執行剛寫好的腳本。回「檔案忙碌」（還有程序開著它的寫入端）時每 20 毫秒再試、最多 `BUSY_LIMIT`：腳本是這支程式
/// 自己剛寫完、已經關掉的檔，還開著寫入端的只可能是同一支程式別條執行緒剛複製出、還沒換成別的程式的子程序，換掉就放
/// （平常幾毫秒）。起不來時腳本一行都沒跑，再試沒有副作用。2 秒還不行就不是這種情況，照原本「起不來」退回。
/// 只重試這一種錯：其他起不來的（沒有開頭那行、沒有執行權限）再試也一樣，馬上退回。
/// 每 20 毫秒試一次：比換程式的幾毫秒長一點，2 秒內最多百來次，不會空轉吃處理器。
/// 正式的 `foreman program` 只有一條執行緒會開新程式，碰不到；在多執行緒的程式裡叫（測試）才會碰到。
/// 拿掉重試，`tests/run_checks.rs` 的 `busy_script_is_retried_until_the_holder_lets_go` 會紅。
pub(super) fn spawn_retrying_busy(cmd: &mut Command) -> std::io::Result<Child> {
    let until = Instant::now() + BUSY_LIMIT;
    loop {
        match cmd.spawn() {
            Err(e) if e.kind() == ErrorKind::ExecutableFileBusy && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(20));
            }
            other => return other,
        }
    }
}

/// 等腳本結束；到了 `until` 還沒結束就把它那一組程式（`process_group(0)` 開的）整組收掉。回結束的樣子、是不是被收掉的。
/// 這裡收不到的：自己另開一組的（系統的 `timeout` 就會）。那種由呼叫的一方之後的 `Runner::shut` 收。
fn wait(mut child: Child, until: Option<Instant>) -> Result<(ExitStatus, bool), String> {
    let bad = |e: std::io::Error| format!("等不到檢查腳本結束：{e}");
    let Some(until) = until else {
        return child.wait().map(|s| (s, false)).map_err(bad);
    };
    loop {
        if let Some(status) = child.try_wait().map_err(bad)? {
            return Ok((status, false));
        }
        if Instant::now() >= until {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if !kill_group(child.id()) {
        // `kill` 不在或沒收成：至少收掉腳本自己，不然會一直等下去。
        let _ = child.kill();
    }
    child.wait().map(|s| (s, true)).map_err(bad)
}

/// 強制結束一個程序群組；回有沒有收成（那一組已經空了也算沒有）。
pub(crate) fn kill_group(group: u32) -> bool {
    Command::new("kill")
        .args(["-KILL", "--", &format!("-{group}")])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
