//! GitHub 那四個背景動作，一個動作一個檔：推分支（`push`）、開 PR（`open_pr`）、等 CI（`wait_ci`）、合併（`merge`）；
//! PR 內文在 `body`（控制程式組好放進派工單），AI 寫的標題合不合專案的格式在 `title`；對應的工作單在 `issue`；
//! GitHub 沒開機器跑檢查、或專案沒有自動檢查（`no_ci`）時，認不認這台電腦跑過的結果在 `local_pass`，合併那格要不要重跑也在那裡判、由 `merge` 跑。叫 `gh` 走 `crate::github::gh`，叫 git 走 `workspace/git.rs`。
//!
//! 被砍掉重來：四個都不靠流水帳，每次從頭查外面（遠端分支在哪一版、PR 開過沒、合過沒）再決定做什麼，
//! 所以做到一半被砍、換執行編號重來，PR 還是一張、合併還是一次（`tests/github_crash.rs`）。每個小步驟之間叫 `mark`。
//!
//! 回錯怎麼辦（`retrying`）：`gh` 回「沒登入」（結束碼 4）→ 馬上停下叫你登入，不重試。其他 `gh`、`git` 失敗先看是哪一種
//! （`trouble.rs`）：登入失效 → 馬上停；GitHub 明白說不行 → 從頭重查一次，連續兩次同一種就停；斷線與認不出來的 →
//! 整個動作從第一步重查再做，隔 15、30、60 秒（之後每 60 秒），連續回錯滿 28 分鐘（`ERRORS`，GitHub 正常回一次就重算）
//! 或到派工單時限前 1 分鐘，先到的那個還不行 → 停下附最後一次的錯。
//! 重查會把「其實是被拒」的情況改判成停下或退回（例如合併時 PR 多了一版）。認不出來的寧可晚停。
//! `Git::remote` 自己還會試三次（隔 5、20 秒），疊在裡面，刻意不拆：外面看的是時間，不看次數。
//!
//! 重試期間看得到卡在哪：連續回錯第 2 次起，每次等下一輪之前把「哪個動作、第幾次、從幾點起、下次幾點、最晚幾點停、
//! 最後的錯」寫進執行資料夾的 `retry.json`（`RetryNote`），GitHub 回「還在跑」或離開這一格就刪；巡查讀進資料檔，
//! 網頁那件寫出來（README「程式格子重試時」）。拿掉寫檔那段 `tests/github_retry_note.rs` 會紅。

pub mod body;
pub mod ci_log;
pub mod ci_now;
pub mod issue;
mod left;
mod local_pass;
pub mod merge;
pub mod merge_message;
mod no_ci;
mod no_machine;
mod only_checks;
pub mod open_pr;
pub mod others;
pub mod push;
mod since_agreed;
mod take_in;
pub mod title;
pub mod trouble;
pub mod wait_ci;
mod wait_conflict;

use super::Mark;
use super::message::{
    OrderGithub, OrderWorkspace, PrSaid, ProgramOrder, ProgramOutcome, RetryNote, clear_retry,
    write_retry,
};
use super::workspace::open::NoMain;
use crate::github::gh::{Gh, GhOut, Mode, NOT_INSTALLED, NOT_LOGGED_IN};
use crate::worker::run::now_ms;
use crate::workspace::git::Git;
use foreman_core::decide::{Status, Why, retry_to};
use foreman_core::needs_you::{GateAsk, GateKind, ask_at, gate_ask};
use foreman_core::table::{Body, Table, send_back_to};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;
use trouble::Kind;

/// 四個動作的名字（動作名單正本在 `foreman_core::actions`）。
pub const PUSH_BRANCH: &str = "push-branch";
pub const OPEN_PR: &str = "open-pr";
pub use foreman_core::table::{MERGE, WAIT_CI};
pub const ACTIONS: &[&str] = &[PUSH_BRANCH, OPEN_PR, WAIT_CI, MERGE];

/// 合併那格因為沒有你按〔合併〕的紀錄停下時，原因開頭的幾個字：`merge` 寫、網頁按鈕表（`web/press/table.rs`）
/// 認它決定要不要給〔合併〕。改字會認不出已經存在資料檔裡、卡在這裡的舊工作。
pub const NOT_PRESSED: &str = "沒有你在網頁按〔合併〕的紀錄";

/// 停在合併那格、缺的只是你按〔合併〕：PR 還能合，停下的原因是沒有你按過的紀錄（`NOT_PRESSED`）。
/// 認原因、不看同意清單是不是空的：GitHub 沒登入、PR 被關、合掉的是別的版本時清單也是空的，按〔合併〕卻沒用。
/// 網頁給〔合併〕、`job show` 不叫人跑重試（跑了還是停在這裡）都看這個。
/// 拿掉認原因或看 PR 狀態那半，tests/web_press_table.rs 的「停在合併但原因是別的」那幾列會紅。
pub fn needs_merge_press(status: &Status, table: Option<&Table>, pr: Option<&str>) -> bool {
    let Status::WaitingYou {
        step,
        why: Why::Broken { reason, .. },
        ..
    } = status
    else {
        return false;
    };
    let body = table.and_then(|t| t.steps.get(*step)).map(|s| &s.body);
    reason.starts_with(NOT_PRESSED)
        && matches!(body, Some(Body::Program { action, .. }) if action == MERGE)
        && pr == Some(MERGEABLE)
}

/// 這份表收不收別人推的提交（派工單的 `take_in`，取回與 GitHub 那四格問的都是它）：收進來之後一定有路回去重審才收。
/// 全部成立才是真：
/// - 剛好一格 `wait-ci`、後面剛好一格 `merge`，兩格都寫了 `on_fail`，`merge` 退到的不晚於 `wait-ci`；
/// - `wait-ci` 退到的那格到它之間，先有一格 `collect-changes`、後面再有一格交 `review` 的 AI，兩格都沒寫 `when`（一定會走到）；
/// - 那兩格有寫 `on_conflict` 的，也退到取回那格或更前面。
///
/// 不成立的照舊：只列在合併卡上。`tests/table_real.rs` 守正式的表是哪一種。
pub fn takes_in(table: &Table) -> bool {
    let at = |id: &str| table.steps.iter().position(|s| s.id == id);
    let action = |i: usize, name: &str| {
        let s = &table.steps[i];
        s.when.is_empty() && matches!(&s.body, Body::Program { action, .. } if action == name)
    };
    let review = |i: usize| {
        let s = &table.steps[i];
        s.when.is_empty()
            && matches!(&s.body, Body::Ai { gives, .. } if gives.iter().any(|g| g == "review"))
    };
    let back = |i: usize| match &table.steps[i].body {
        Body::Program {
            on_fail: Some(b), ..
        } => at(&b.back_to),
        _ => None,
    };
    let all = |name: &str| -> Vec<usize> {
        (0..table.steps.len())
            .filter(
                |i| matches!(&table.steps[*i].body, Body::Program { action, .. } if action == name),
            )
            .collect()
    };
    let (waits, merges) = (all(WAIT_CI), all(MERGE));
    let ([w], [m]) = (waits.as_slice(), merges.as_slice()) else {
        return false;
    };
    let (Some(from), Some(m_from)) = (back(*w), back(*m)) else {
        return false;
    };
    let Some(c) = (from..*w).find(|i| action(*i, "collect-changes")) else {
        return false;
    };
    // 別人的提交也會跟著解衝突進來：衝突退到取回之後，就沒有取回與重審。
    let conflict = |i: usize| match &table.steps[i].body {
        Body::Program {
            on_conflict: Some(b),
            ..
        } => at(&b.back_to).is_some_and(|to| to <= c),
        _ => true,
    };
    m_from <= *w && w < m && (c..*w).any(review) && conflict(*w) && conflict(*m)
}

/// 合併那一關（`ask = "merge"` 的關卡）是不是在第 `step` 格。
fn merge_gate(table: &Table, step: usize) -> bool {
    gate_ask(ask_at(table, step)) == GateAsk::Kind(GateKind::Merge)
}

/// 核准或重試這一下，會不會不再經過合併那一關就合進去：會的話，你說過、還沒有 AI 照做的要先看過。
/// 擋的（`store/apply.rs` 的 `words_left`）與畫面列不列那幾句（`web/press/table.rs` 的 `Seen::words`）同一個判斷：
/// 兩邊不一樣時，不是擋了卻看不到為什麼，就是列了卻擋不住。
pub fn merges_next(status: &Status, table: &Table, pr: Option<&str>) -> bool {
    if pr.is_none_or(|s| s == MERGED) {
        return false;
    }
    let Status::WaitingYou { step, why, .. } = status else {
        return false;
    };
    match why {
        Why::Gate => merge_gate(table, *step),
        Why::Broken { .. } | Why::Failed { .. } => {
            let body = table.steps.get(*step).map(|s| &s.body);
            matches!(body, Some(Body::Program { action, .. }) if action == MERGE)
                && retry_to(table, *step, why)
                    .is_ok_and(|to| !(to..*step).any(|i| merge_gate(table, i)))
        }
        _ => false,
    }
}

/// 停在合併那格沒做完、按下去就會合進去（`merges_next`）時，前面最近那道合併關卡：（它是第幾格, 它退回到第幾格）。
/// 你說過的話還沒有 AI 照做時，〔送回去修〕當成在那一關退回，直接到寫程式那格，不先回等檢查。
/// 本來就送不回去的（合併那格沒寫退回到哪）、那一關沒寫 `reject_to` 的回 `None`，照舊。
/// 換狀態的（`store/apply.rs`）、寫退到哪一格的（網頁、`job retry --send-back`）都問它，才不會寫錯格。
pub fn fix_from_merge(status: &Status, table: &Table, pr: Option<&str>) -> Option<(usize, usize)> {
    let Status::WaitingYou {
        step,
        why: Why::Broken { .. },
        ..
    } = status
    else {
        return None;
    };
    if !merges_next(status, table, pr) {
        return None;
    }
    send_back_to(table, *step)?;
    let gate = (0..*step).rev().find(|i| merge_gate(table, *i))?;
    let Body::Gate {
        reject_to: Some(to),
        ..
    } = &table.steps[gate].body
    else {
        return None;
    };
    Some((gate, table.steps.iter().position(|s| &s.id == to)?))
}

/// `prs.state` 的五個字（正本在 `migrations/015_stage_four.sql` 的 CHECK）裡這裡用到的。
pub const CHECKING: &str = "checking";
pub const MERGEABLE: &str = "mergeable";
pub const MERGED: &str = "merged";

/// 正式的查詢間隔（派工單沒寫時用）。15 秒：一件工作等 CI 一小時約 240 次，十件一起等約 2,400 次，是 GitHub 每個帳號
/// 每小時 5,000 次上限的一半左右（約略值，合併那格另有 git fetch）；CI 一輪通常要幾分鐘，再密也不會早知道多少。同時等的工作多到撞上限（gh 回 rate limit）時再拉長。
const POLL: Duration = Duration::from_secs(15);
/// PR 這一版多久沒出現任何檢查就算沒有。10 分鐘：GitHub Actions 排隊平常一兩分鐘內會掛上檢查，忙的時候也很少超過幾分鐘；
/// 要等自架機器、排隊常超過 10 分鐘的 repo 再放寬（派工單的 `no_checks_ms`）。
const NO_CHECKS: Duration = Duration::from_secs(10 * 60);
/// 派工單沒寫時限時用的（巡查判逾時的預設是同一個數，`engine::DEFAULT_PROGRAM_MIN`）。兩邊要一樣：
/// 這裡比巡查長，巡查會先判逾時、這一格拿不到自己停下的原因。要放寬就在步驟表那格寫 `timeout_min`，兩邊一起變。
const DEFAULT_DEADLINE: Duration = Duration::from_secs(30 * 60);
/// GitHub 連續回錯多久就停下（從這一串第一次失敗算，GitHub 正常回一次就重算）。28 分鐘：比沒寫時限的格子（30 分鐘）
/// 短一點，跟那一格的時限分開：等檢查、合併的時限放寬到幾小時是給檢查跑的，GitHub 壞掉時不該跟著白試幾小時。
/// GitHub 常常壞超過半小時又自己好、你得一直按重試時再放寬。
const ERRORS: Duration = Duration::from_secs(28 * 60);
/// 時限前留這麼久給停下回報（合併那格重跑檢查也趕在這之前收掉）：巡查判逾時從交出去那刻算，跟派工單的開始時間差不到一秒。
const MARGIN: Duration = Duration::from_secs(60);

/// 從專案登記的遠端網址解出 `owner/name`：`https://github.com/o/n(.git)`、`git@github.com:o/n(.git)`、`ssh://git@github.com/o/n(.git)`。
/// 不是 GitHub 的回 `None`。
pub fn repo_of(remote: &str) -> Option<String> {
    let rest = [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ]
    .iter()
    .find_map(|p| remote.strip_prefix(p))?;
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let (owner, name) = rest.split_once('/')?;
    let ok = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (ok(owner) && ok(name)).then(|| format!("{owner}/{name}"))
}

/// 遠端是本機資料夾（不是網址）：絕對路徑或 `file://`。
pub(crate) fn is_local(remote: &str) -> bool {
    remote.starts_with('/') || remote.starts_with("file://")
}

/// 這一格要的：專案與兩份資料夾、GitHub 的設定、叫 gh 的那一個。缺了回「沒做完」。
pub(crate) struct Ctx<'a> {
    pub ws: &'a OrderWorkspace,
    pub gh_order: &'a OrderGithub,
    pub gh: Gh,
    pub poll: Duration,
    pub no_checks: Duration,
    pub errors: Duration,
    /// 派工單的時限（毫秒）。
    pub deadline: i64,
    /// 動作名（`retry.json` 寫哪個動作）。
    pub action: &'a str,
    /// 這次執行的資料夾：重試時寫 `retry.json`。測試直接叫動作時是空的，就不寫。
    pub dir: Option<&'a Path>,
    /// 送上 GitHub 前查金鑰的設定（`outbound`）；空的是啟動時沒給 `--gitleaks`，推送與開 PR 都不送。
    pub outbound: Option<&'a crate::outbound::OutboundSpec>,
}

// 「沒做完」的結果比 clippy 的門檻大一點（PR 那一列帶了好幾個字串）：每格只在開頭查一次，不在熱路徑上，不另外包一層。
#[allow(clippy::result_large_err)]
pub(crate) fn need(order: &ProgramOrder) -> Result<Ctx<'_>, ProgramOutcome> {
    let ws = order.workspace.as_ref().ok_or_else(|| {
        broken(format!(
            "動作 {} 要知道專案與資料夾，派工單裡沒有",
            order.action
        ))
    })?;
    let g = ws.github.as_ref().ok_or_else(|| {
        broken(format!(
            "動作 {} 要知道 GitHub 的 repo，派工單裡沒有",
            order.action
        ))
    })?;
    let mode = match mode_of(g.fake.as_deref(), ws.project.remote.as_deref()) {
        Ok(mode) => mode,
        Err(NoMode::NoRemote) => {
            return Err(broken(format!(
                "專案 {} 沒有遠端（登記時用了 --local），推不上 GitHub：先跑 foreman project set {} --path {} --remote <GitHub 網址>，再按重試",
                ws.project.name, ws.project.name, ws.project.path
            )));
        }
        Err(NoMode::FakeFar(remote)) => {
            return Err(broken(format!(
                "用的是假 GitHub，專案 {} 的遠端卻在網路上（{remote}）：要真的推請用 --github gh 重開控制程式",
                ws.project.name
            )));
        }
    };
    let ms = |v: Option<u64>, d: Duration| v.map_or(d, Duration::from_millis);
    let deadline = order.deadline.unwrap_or_else(|| {
        order.started_at + i64::try_from(DEFAULT_DEADLINE.as_millis()).unwrap_or(i64::MAX)
    });
    Ok(Ctx {
        ws,
        gh_order: g,
        gh: Gh::new(mode, &g.repo),
        poll: ms(g.poll_ms, POLL),
        no_checks: ms(g.no_checks_ms, NO_CHECKS),
        errors: ms(g.errors_ms, ERRORS),
        deadline,
        action: &order.action,
        dir: order.dir.as_deref(),
        outbound: order.outbound.as_ref(),
    })
}

/// `mode_of` 組不出叫 `gh` 的方式時是哪一種。只分種類、不帶給人看的字：各處照自己的情境寫。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NoMode {
    /// 專案沒有遠端。
    NoRemote,
    /// 用的是假 GitHub，遠端卻在網路上（帶那個網址）。
    FakeFar(String),
}

/// 叫真的還是假的 GitHub：`fake` 是假 GitHub 的狀態檔（真的時是空的），`remote` 是專案的遠端。
/// 假 GitHub 時遠端要是本機資料夾。等檢查這幾格（`need`）、收尾關 PR（`workspace/tidy.rs`）、工人問最新狀態（`watch.rs` 組 `CiAsk`）共用。
pub(crate) fn mode_of(fake: Option<&Path>, remote: Option<&str>) -> Result<Mode, NoMode> {
    let remote = remote.ok_or(NoMode::NoRemote)?;
    match fake {
        Some(state) if is_local(remote) => Ok(Mode::Fake {
            state: state.to_path_buf(),
            remote: remote.strip_prefix("file://").unwrap_or(remote).into(),
        }),
        Some(_) => Err(NoMode::FakeFar(remote.to_string())),
        None => Ok(Mode::Gh),
    }
}

/// 停下等你的那種結果。
pub(crate) fn broken(reason: impl Into<String>) -> ProgramOutcome {
    ProgramOutcome::Broken {
        reason: reason.into(),
        doubt: None,
    }
}

/// 不過（照步驟表退回）、不帶 PR。
pub(crate) fn failed(reason: impl Into<String>) -> ProgramOutcome {
    ProgramOutcome::Failed {
        reason: reason.into(),
        pr: None,
    }
}

/// 過，帶 PR。
pub(crate) fn passed(pr: Option<PrSaid>) -> ProgramOutcome {
    ProgramOutcome::Passed {
        facts: BTreeMap::new(),
        pr,
    }
}

/// 一輪查做的結果：做完了（過、不過、停下）、還要等（GitHub 還在跑）、外面回錯（整格重來）。
pub(crate) enum Step {
    Done(Box<ProgramOutcome>),
    Wait,
    Flaky(String),
    LoggedOut,
    /// 這台機器找不到 `gh`：跟沒登入一樣馬上停。
    NoGh,
}

impl Step {
    pub(crate) fn done(o: ProgramOutcome) -> Step {
        Step::Done(Box::new(o))
    }
}

/// 抓主分支沒做成：抓不到就重試；記號整理不了、起點對不回來再試一樣，直接停。
impl From<NoMain> for Step {
    fn from(e: NoMain) -> Step {
        match e {
            NoMain::Fetch(why) => Step::Flaky(why),
            e => Step::done(broken(String::from(e))),
        }
    }
}

/// `gh` 跑完的結果分類：成功回輸出，沒登入、其他失敗各自一種 `Step`。
pub(crate) fn gh_ok(out: Result<GhOut, String>) -> Result<GhOut, Step> {
    match out {
        Err(e) => Err(Step::Flaky(e)),
        Ok(o) if o.code == 0 => Ok(o),
        Ok(o) if o.code == NOT_LOGGED_IN => Err(Step::LoggedOut),
        Ok(o) if o.code == NOT_INSTALLED => Err(Step::NoGh),
        Ok(o) => Err(Step::Flaky(format!("gh {}", o.first_error()))),
    }
}

/// `gh … --json` 的輸出讀成 JSON。讀不懂算外面回錯（重試）。
pub(crate) fn gh_json(out: Result<GhOut, String>) -> Result<Value, Step> {
    let o = gh_ok(out)?;
    serde_json::from_str(&o.stdout)
        .map_err(|e| Step::Flaky(format!("gh 的輸出讀不懂：{e}：{}", o.stdout.trim())))
}

/// 一輪一輪做 `once`，回錯照檔頭重試、還要等就隔 `poll` 再查。`what` 寫進停下的原因（「推分支」）。
/// 下一次查會落在時限前 1 分鐘以內、或這一串回錯會超過 `ctx.errors`，就先停下：回錯的附最後一次的錯，還在等的說還沒有結果。
pub(crate) fn retrying(
    ctx: &Ctx,
    what: &str,
    mark: Mark,
    mut once: impl FnMut(Mark) -> Result<Step, String>,
) -> Result<ProgramOutcome, String> {
    let began = now_ms();
    let mut failures = 0u32;
    // 這一串失敗第一次的時間：第 1 次就記下（寫檔從第 2 次起，但「從幾點起」要是第 1 次的）；還在跑就清掉。
    let mut first_fail: Option<i64> = None;
    // 上一次回錯是 GitHub 明白說不行的哪一種（比白話那句，不比原文：裡面可能有時間、編號）；中間換了別種或正常回就忘掉。
    let mut refused: Option<&str> = None;
    // 建立時刪掉上一次留下的（同一次執行被重起時從頭數），離開這個函式時刪（`?` 提早回、停下、做完都刪）。
    let mut note = NoteFile::new(ctx.dir);
    loop {
        let (wait, why) = match once(mark)? {
            Step::Done(o) => return Ok(*o),
            Step::LoggedOut => {
                return Ok(broken(
                    "gh 沒登入：在這台機器的終端機跑 gh auth login，登入後按重試",
                ));
            }
            Step::NoGh => {
                return Ok(broken(
                    "這台機器找不到 gh 指令：先裝 GitHub 的 gh（https://cli.github.com）並跑 gh auth login，再按重試",
                ));
            }
            Step::Wait => {
                failures = 0;
                first_fail = None;
                refused = None;
                note.clear();
                (ctx.poll, None)
            }
            Step::Flaky(why) => {
                let hint = match trouble::sort(&why) {
                    Kind::Login(how) => return Ok(broken(format!("{how}。原話：{why}"))),
                    Kind::Refused(plain) if refused == Some(plain) => {
                        return Ok(broken(format!(
                            "{what}時 GitHub 不收：{plain}。原話：{why}。處理好再按重試"
                        )));
                    }
                    Kind::Refused(plain) => {
                        refused = Some(plain);
                        format!("{plain}，處理好再按重試")
                    }
                    kind => {
                        refused = None;
                        match kind {
                            Kind::Soon(hint) => hint,
                            _ => "這句不在程式認得的清單裡，不一定是網路問題，照原文查過再按重試",
                        }
                        .to_string()
                    }
                };
                failures += 1;
                first_fail.get_or_insert_with(now_ms);
                // 回錯後隔 1、2、4 倍查詢間隔再試（正式是 15、30、60 秒），之後都 4 倍：短暫斷線一兩分鐘內接回，
                // 一直壞（權限、GitHub 掛了）時一分鐘一次也不會把錯誤訊息洗滿；真的停是看時間（下面的 `last`），不看次數。
                (ctx.poll * 2u32.pow(failures.min(3) - 1), Some((why, hint)))
            }
        };
        // 最晚幾點停：這一格的時限前 1 分鐘；正在回錯的，跟「連續回錯多久」取先到的。停不停與寫給網頁看的是同一個數。
        let last = ctx.deadline - ms(MARGIN);
        let last = first_fail.map_or(last, |t| last.min(t + ms(ctx.errors)));
        if now_ms() + ms(wait) > last {
            let minutes = (now_ms() - first_fail.unwrap_or(began)).max(0) / 60_000;
            return Ok(broken(match why {
                Some((why, hint)) => format!(
                    "{what}時 GitHub 一直回錯（{minutes} 分鐘、{failures} 次）：{why}；{hint}"
                ),
                None => {
                    format!("{what}等了 {minutes} 分鐘還沒有結果，快到這一格的時限；之後再按重試")
                }
            }));
        }
        // 連續失敗第 2 次起才寫：只錯一次就接回的（GitHub 偶爾回錯一下）不讓畫面閃一下。
        // 最後一次直接判到時限的上面已經回了，不寫，錯誤只進停下原因。
        if let (Some((why, _)), Some(since)) = (&why, first_fail)
            && failures >= 2
        {
            note.write(&RetryNote::new(
                ctx.action,
                failures,
                since,
                now_ms() + ms(wait),
                last,
                why,
            ));
        }
        std::thread::sleep(wait);
        mark("github:again")?;
    }
}

/// 這次執行資料夾裡的 `retry.json`：建立時刪舊的、丟掉時刪。寫不進去、刪不掉都吞掉：
/// 畫面少一句比動作停下好，下一次重試再寫；沒刪掉的那份在那次執行結束後網頁也不再顯示（只看還沒結束的那次）。
struct NoteFile<'a> {
    dir: Option<&'a Path>,
}

impl<'a> NoteFile<'a> {
    fn new(dir: Option<&'a Path>) -> NoteFile<'a> {
        let f = NoteFile { dir };
        f.clear();
        f
    }

    fn write(&mut self, note: &RetryNote) {
        if let Some(dir) = self.dir {
            let _ = write_retry(dir, note);
        }
    }

    fn clear(&self) {
        if let Some(dir) = self.dir {
            let _ = clear_retry(dir);
        }
    }
}

impl Drop for NoteFile<'_> {
    fn drop(&mut self) {
        self.clear();
    }
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

/// 控制程式那份裡有沒有這一顆提交。
pub(crate) fn have(control: &Path, commit: &str) -> Result<bool, String> {
    Ok(Git::local(control)
        .args(["cat-file", "-e"])
        .arg(format!("{commit}^{{commit}}"))
        .output()?
        .code
        == 0)
}

/// `a` 是不是 `b` 的祖先（或同一顆）。兩顆都要在控制程式那份裡。
pub(crate) fn is_ancestor(control: &Path, a: &str, b: &str) -> Result<bool, String> {
    let out = Git::local(control)
        .args(["merge-base", "--is-ancestor", a, b])
        .output()?;
    match out.code {
        0 => Ok(true),
        1 => Ok(false),
        _ => Err(format!(
            "git merge-base 失敗（結束碼 {}）：{}",
            out.code,
            out.stderr.trim()
        )),
    }
}

/// 遠端上同名分支抓進控制程式那份（`refs/foreman/pr-head`），回它現在那一顆；不在回 `None`。連不上回外面回錯。
pub(crate) fn fetch_branch(control: &Path, b: &str) -> Result<Option<String>, Step> {
    let out = Git::remote(control)
        .args(["fetch", "-q", "--no-tags", "origin"])
        .arg(format!("+refs/heads/{b}:{PR_HEAD_REF}"))
        .output()
        .map_err(Step::Flaky)?;
    if out.code != 0 {
        // 分支不在時 fetch 也回錯：分得出來就回 `None`。
        if out.stderr.contains("couldn't find remote ref") {
            return Ok(None);
        }
        return Err(Step::Flaky(format!(
            "git fetch 失敗（結束碼 {}）：{}",
            out.code,
            out.stderr.trim()
        )));
    }
    crate::workspace::read_ref(control, PR_HEAD_REF).map_err(Step::Flaky)
}

/// `gh pr view <號>` 找不到這個 PR 時錯誤訊息裡的字：真的 gh 回 GraphQL 那句，假 GitHub 回 `no pull requests found`。
pub(crate) const NOT_FOUND_PR: &[&str] = &[
    "Could not resolve to a PullRequest",
    "no pull requests found",
];

/// 抓下來的 PR 分支放的 ref（只在控制程式那份，不推）。
pub(crate) const PR_HEAD_REF: &str = "refs/foreman/pr-head";

/// PR 的目標分支（`baseRefName`）不是登記的主分支：停下，讀不到也算不是。開 PR 之後隨時可能有人在 GitHub 上改掉它，
/// 所以開 PR（沿用時）、等檢查、合併（查的時候與合完再查）都叫；放棄後的收尾停法不同，自己比（`workspace/tidy.rs`）。
/// 已經關掉的不在這裡停：關著的 PR 在 GitHub 上改不了目標，照原本「被關掉了，重新打開」那句。
/// 查完到送出合併之間的那一兩秒擋不住（`gh pr merge` 沒有「目標要是誰」的參數），合完再查一次才認得出來。
pub(crate) fn wrong_base(v: &Value, main: &str, number: i64) -> Option<Step> {
    let base = v["baseRefName"].as_str().unwrap_or("（讀不到）");
    if base == main || v["state"] == "CLOSED" {
        return None;
    }
    Some(Step::done(broken(if v["state"] == "MERGED" {
        format!(
            "PR #{number} 在 GitHub 上合進了 {base}，不是登記的主分支 {main}：主分支上沒有這件的改動，要再做請另開一件"
        )
    } else {
        format!(
            "PR #{number} 的目標現在是 {base}，不是登記的主分支 {main}，沒有合併；到 GitHub 把目標改回 {main} 再按重試"
        )
    })))
}

/// 縮成 7 個字的提交編號（給人看）。
pub(crate) fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

/// 「PR 已經在 GitHub 上被合併，之後的改動沒合進去」。
pub(crate) fn merged_elsewhere(number: i64) -> ProgramOutcome {
    broken(format!(
        "PR #{number} 已經在 GitHub 上被合併，之後的改動沒合進去；要再改請另開一件"
    ))
}
