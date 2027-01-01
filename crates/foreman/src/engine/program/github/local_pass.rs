//! GitHub 上沒有這一版的檢查結果時，拿這台電腦整套跑過同樣內容、過了的結果代替。三種（`Gap`）：付款失敗或到花費上限、
//! 沒開機器跑（`no_machine.rs`）；專案根本沒有自動檢查（`no_ci.rs`）；留給 GitHub 跑的關有幾台沒跑（`left.rs`）。
//! 等檢查（`wait_ci`）與合併（`merge`）共用 `stand_in`：這兩種要當成過，只准走這裡
//! （`tests/github_local_pass.rs` 與 `tests/github_no_checks.rs` 每一種不成立各有一列，兩格都跑）。這裡不跑檢查，只認「跑檢查」那格
//! 或合併那格（`merge.rs` 的 `rerun`）跑出來的結果。
//!
//! 照順序查，任一項不成立或查不出來就停下、寫為什麼，不合。只有第 4 項不成立時，合併那格改成在這台電腦重跑（`Stand::Rerun`），
//! 而且要第 5 項也成立才跑：不該跑的先擋掉，免得跑了二十分鐘才說不准合。第 4 項只因為「那次只查了排版和語法」不成立、
//! 缺口是留給 GitHub 的沒跑或付款那種時，等檢查那格不停下，先放行（`Stand::Later`），測試由合併那格在這台補跑。
//! 第 4 項只因為「那次只跑了挑出來的那幾類」不成立時一樣（`Not::OnlyPicked`）：整套由合併那格在這台補跑。
//! 第 3 項之後、第 4 項之前先看反過來的：等檢查那格的派工單帶了「最近一次整套沒過」（`local_red`），內容跟 PR 這一版一模一樣、
//! 之後沒重新登記過 → 直接當沒過（`Stand::Red`），不問 GitHub 准不准合：多半是合併那格剛檢查完退回來的，再等也不會好。
//! 1. 沒開機器的，每一關都是付款那句。別關跑完了沒在 `settle` 就擋過了。沒有自動檢查的由叫的一方先問過 `no_ci::look`。
//! 2. 專案登記了檢查腳本，這次沒改到它：跑的一律是主分支那一版，新版還沒人驗過。
//! 3. 沒改到 `.github/`：GitHub 上的檢查設定，腳本驗不到。
//! 4. 手上有能用的結果：最近一次整套的結論是過、從那次開跑起沒重新登記過、那次跑的內容跟 PR 這一版一模一樣
//!    （比 `tree_of`：推之前會把提交壓成一顆，編號不同、內容相同），而且那次不是只查排版和語法（腳本沒留東西給 GitHub）、
//!    也不是只跑專案登記挑出來的那幾類（`LocalPass::picked`）。
//! 5. 重問一次 GitHub：還是這一版、沒有自動檢查的仍一個檢查都沒有（變了就等一輪重判），而且沒擋這張 PR（`mergeStateStatus`，不認得的字一律停）。
//! 6. 這一版在 PR 留過言。沒有就查金鑰、留言，然後等一輪：查金鑰最久兩分鐘，手上的檢查已經舊了，
//!    下一輪整個重問、重查一遍才算數。留言認裡面藏的記號，被砍重來、換到合併那格都不會再留一則。
//!
//! 保護不到：腳本沒包含 GitHub 上的哪幾步（沒開機器的留言寫明）；測試是 AI 寫的，結果可以謊報（`run_checks.rs` 檔頭）；
//! 有人按了重跑、GitHub 還沒建出第一關的那一兩秒。

use super::super::Mark;
use super::super::run_checks::git_path;
use super::no_machine::{More, PAID_OUT, is_payment, stopped};
use super::wait_ci::Off;
use super::{Ctx, MERGE, Step, body::code, broken, gh_json, have, short};
use crate::guard::prints::AGAIN;
use crate::outbound::{self, Blocked};
use crate::store::{LocalPass, LocalRed};
use crate::taipei;
use crate::workspace::{changed_under, git_dir, tree_of};

/// GitHub 放檢查設定的資料夾。
const GITHUB_DIR: &str = ".github";
/// 停下的原因最多列幾個檔名：只要看得出是碰到檢查設定，全部列出來太長。
const MAX_LISTED: usize = 3;

/// GitHub 上為什麼沒有這一版的檢查結果。
pub(super) enum Gap {
    /// 有檢查，GitHub 沒開機器跑。
    NotStarted(Off),
    /// 專案沒有自動檢查（`no_ci::look` 說的）。
    NoChecks,
    /// 留給 GitHub 跑的關有幾台沒跑（`left.rs`）：帶那幾台的名字。
    NotRun(Vec<String>),
}

impl Gap {
    /// 停下的那段話，兩格共用。`why` 是這台電腦的結果為什麼不能代替，整句、自己帶句號。
    pub(super) fn stopped(&self, number: i64, why: Option<&str>, more: More) -> Step {
        if let Gap::NotStarted(off) = self {
            return stopped(number, off, why, more);
        }
        let why = why.map(|w| format!("{w}\n")).unwrap_or_default();
        if let Gap::NotRun(names) = self {
            return Step::done(broken(format!(
                "PR #{number}：{NOT_RUN}：{}。\n{why}到 PR 頁的 Checks 看這幾台為什麼沒跑（被跳過、一直排隊），處理好按 Re-run jobs，看到開始跑了再{AGAIN}。\
                 要在這台電腦重跑檢查：按〔送回去修〕，會從寫程式那步重走。",
                names.join("、")
            )));
        }
        // `no_machine::stopped` 一關都沒跑過時不提自己合，這裡提：那邊處理好付款 GitHub 就會跑，這邊永遠不會，不寫就沒有路走。
        // 只有完全沒人檢查過、還有別的路的不提。
        let next = match more {
            More::Usual => format!(
                "GitHub 不會替它跑檢查，重試也一樣：看過改動、確定要合，就自己在 GitHub 上合併，再回這裡{AGAIN}。"
            ),
            More::Unregistered { reruns: true } => {
                format!("用 foreman project set 的 --checks 登記檢查腳本，再{AGAIN}。")
            }
            // 這一格不重跑、之前也沒有整套跑過：按重試一定再停一次。
            More::Unregistered { reruns: false } => "用 foreman project set 的 --checks 登記檢查腳本，再按〔送回修正〕，會從寫程式那步重走、重跑檢查。".to_string(),
            More::Passed => format!(
                "處理好再{AGAIN}；看過改動、確定要合，也可以自己在 GitHub 上合併，再{AGAIN}。"
            ),
            More::Rule => format!(
                "到 PR 頁看是哪一條規則；要有人審過的，請人在 PR 上按 Approve，再{AGAIN}。你有略過這道規則的權限的話，也可以自己在 GitHub 上合併，再{AGAIN}。"
            ),
            More::NoResult => format!(
                "要 AI 改的：按〔送回修正〕，寫上哪裡沒過。不用改的：看過改動，自己在 GitHub 上合併，再回這裡{AGAIN}。"
            ),
            More::NotChecked => format!("到 PR 頁看是什麼擋著；要有人審過的，請人在 PR 上按 Approve，處理好再{AGAIN}。"),
        };
        Step::done(broken(format!(
            "PR #{number} 一個檢查都沒有：{NO_CI}。\n{why}{next}"
        )))
    }

    /// 接在別句前面的短說法。
    pub(super) fn cause(&self) -> &'static str {
        match self {
            Gap::NotStarted(_) => "GitHub 沒有開機器",
            Gap::NoChecks => NO_CI,
            Gap::NotRun(_) => NOT_RUN,
        }
    }
}

const NO_CI: &str = "這個專案在 GitHub 上沒有自動檢查";
const NOT_RUN: &str = "GitHub 沒有跑留給它的測試";

/// 手上的結果為什麼不能代替（`usable`）。
pub(super) enum Not {
    /// 那次只查了排版和語法，測試留給 GitHub：內容一樣也不算測過。排在最後查，走到這裡就只差這一樣。
    OnlySyntax,
    /// 那次只跑了專案登記挑出來的那幾類，整套沒跑：內容一樣也不算整套測過。跟 `OnlySyntax` 一樣排在最後查。
    OnlyPicked,
    Other(String),
}

impl Not {
    pub(super) fn text(&self) -> &str {
        match self {
            Not::OnlySyntax => "這台電腦那次只查了排版和語法，測試留給 GitHub 跑",
            Not::OnlyPicked => "這台電腦那次只跑了改到的那幾類檢查，整套沒跑",
            Not::Other(why) => why,
        }
    }

    /// 只差「那次沒跑完整套」這一樣：等檢查那格可以先放行、GitHub 全綠時可以算測過（`only_checks.rs`）。
    pub(super) fn partial(&self) -> bool {
        matches!(self, Not::OnlySyntax | Not::OnlyPicked)
    }
}

/// 這台電腦的結果能不能代替 GitHub 沒跑的檢查。
pub(super) enum Stand {
    /// 照它回（停下或等一輪）。
    Step(Step),
    /// 可以，照綠的往下走。
    Green,
    /// 同樣的內容剛才在這台電腦檢查沒過，帶還紅的測試名（腳本沒交出結果是空的）。只有等檢查那格會拿到。
    Red(Vec<String>),
    /// 只差沒有能用的結果：在這台電腦跑一次。只有合併那格會拿到，等檢查那格照舊停下。
    Rerun,
    /// 這台電腦那次只查了排版和語法、內容跟這一版一樣，GitHub 又沒跑測試：先放行，合併那格在這台跑完測試才合。
    /// 只有等檢查那格會拿到（合併那格同樣情況拿 `Rerun`）。
    Later,
}

/// 見檔頭。`at` 是 PR 現在那一版；`fresh` 是這次執行剛跑過的結果（合併那格才有），有就用它、不用派工單帶的；`posted` 是這次執行替哪一版留過言，GitHub 的清單晚一點才列出來時不會每一輪再留一則。
#[expect(
    clippy::too_many_lines,
    reason = "拿這台的結果頂替的條件一道一道關，順序就是規矩"
)]
pub(super) fn stand_in(
    ctx: &Ctx,
    number: i64,
    at: &str,
    gap: &Gap,
    fresh: Option<&LocalPass>,
    posted: &mut Option<String>,
    mark: Mark,
) -> Result<Stand, String> {
    let step = |step: Step| Ok(Stand::Step(step));
    let stop = |why: Option<&str>, more: More| step(gap.stopped(number, why, more));
    if let Gap::NotStarted(off) = gap
        && !is_payment(&off.said)
    {
        return stop(None, More::Usual);
    }
    let no = |why: &str| format!("這台電腦的檢查結果不能代替：{why}。");
    let script = match may_stand(ctx, at)? {
        Ok(script) => script,
        Err(why) => {
            let more = match ctx.ws.project.checks {
                Some(_) => More::Usual,
                None => More::Unregistered {
                    reruns: ctx.action == MERGE,
                },
            };
            return stop(Some(&no(&why)), more);
        }
    };
    // 不算數的（例如重新登記過）落到下面停下。
    if let Some(red) = just_failed(ctx, at)? {
        return Ok(Stand::Red(red.names.clone()));
    }
    let found = usable(ctx, at, fresh)?;
    if let Err(why) = &found
        && ctx.action != MERGE
    {
        // 專案沒有自動檢查的不走這條：GitHub 永遠不會跑，留給它的測試沒人跑。
        if why.partial() && !matches!(gap, Gap::NoChecks) {
            return Ok(Stand::Later);
        }
        return stop(Some(&no(why.text())), More::NoResult);
    }
    let n = number.to_string();
    let no_checks = matches!(gap, Gap::NoChecks);
    let fields = if no_checks {
        "headRefOid,mergeStateStatus,comments,statusCheckRollup"
    } else {
        "headRefOid,mergeStateStatus,comments"
    };
    let v = match gh_json(ctx.gh.call(&["pr", "view", &n, "--json", fields], None)) {
        Ok(v) => v,
        Err(e) => return step(e),
    };
    mark("ci:looked")?;
    if v["headRefOid"] != at {
        return step(Step::Wait);
    }
    // 看完清單之後才冒出檢查：不是「一個都沒有」了，下一輪重判。讀不到也不往下。
    if no_checks
        && v["statusCheckRollup"]
            .as_array()
            .is_none_or(|a| !a.is_empty())
    {
        return step(Step::Wait);
    }
    let passed = match &found {
        Ok(local) => format!(
            "這台電腦對同樣的內容跑過專案登記的檢查，過了（{}）",
            counts(local)
        ),
        Err(_) => "這一版還沒在這台電腦檢查過".to_string(),
    };
    match v["mergeStateStatus"].as_str().unwrap_or("讀不到") {
        "CLEAN" | "UNSTABLE" | "HAS_HOOKS" => {}
        // 落後或衝突：合併那格自己會併主分支。那格走到這裡時已經併好了，是 GitHub 還沒算完。
        // 例外：專案登記了落後主分支照合的，合併那格不併主分支就走到這裡。刻意不另外處理 `BEHIND`：它只在 GitHub 設了
        // 「落後主分支不准合」時出現，登記這個開關的專案都沒設（設了會跟開關打架）；真的碰到時這裡一直等，合併那格到時限停下。
        "BEHIND" | "DIRTY" if ctx.action != MERGE => {}
        "BEHIND" | "DIRTY" | "UNKNOWN" => return step(Step::Wait),
        state => {
            let rule = state == "BLOCKED";
            let guess = if rule && !no_checks {
                "，多半是設了「檢查沒過不准合」"
            } else {
                ""
            };
            let more = match found {
                Err(_) => More::NotChecked,
                Ok(_) if rule => More::Rule,
                Ok(_) => More::Passed,
            };
            let why = format!("{passed}，但 GitHub 不讓這張 PR 合（狀態 {state}{guess}）。");
            return stop(Some(&why), more);
        }
    }
    let Ok(local) = found else {
        return Ok(Stand::Rerun);
    };
    let sign = format!("<!-- foreman 本機檢查 {at} -->");
    let listed = (v["comments"].as_array().into_iter().flatten())
        .any(|c| c["body"].as_str().is_some_and(|b| b.contains(&sign)));
    if listed || posted.as_deref() == Some(at) {
        return Ok(Stand::Green);
    }
    let repo = std::path::Path::new(&ctx.ws.project.path);
    let text = comment(at, gap, &script, local, &sign);
    let why = match outbound::pr_comment(&ctx.gh, ctx.outbound, repo, &n, &text) {
        Ok(_) => {
            *posted = Some(at.to_string());
            mark("ci:commented")?;
            return step(Step::Wait);
        }
        Err(Blocked::Gh(e)) => return step(e),
        Err(Blocked::Hit(found)) => outbound::say_found(&found),
        Err(Blocked::Error(why)) => format!("留言前查金鑰沒做完：{why}"),
    };
    let why = format!("{passed}，但要寫在 PR 上的留言沒送，所以先不往下：{why}。");
    stop(Some(&why), More::Passed)
}

/// 同樣的內容剛才在這台電腦檢查沒過、之後沒重新登記過：回那一次。只有等檢查那格的派工單帶。
pub(super) fn just_failed<'a>(ctx: &'a Ctx, at: &str) -> Result<Option<&'a LocalRed>, String> {
    let control = &ctx.ws.control;
    let Some(red) = &ctx.gh_order.local_red else {
        return Ok(None);
    };
    let same = !red.re_registered
        && git_dir(control).is_dir()
        && have(control, &red.head)?
        && have(control, at)?
        && tree_of(control, &red.head)? == tree_of(control, at)?;
    Ok(same.then_some(red))
}

/// 檔頭第 2、3 項：這一版准不准拿這台電腦的結果代替。准就回登記的腳本，不准回為什麼（裡層的 `Err`）。
fn may_stand(ctx: &Ctx, at: &str) -> Result<Result<String, String>, String> {
    let project = &ctx.ws.project;
    let control = &ctx.ws.control;
    let no = |why: String| Ok(Err(why));
    let Some(script) = project.checks.as_deref().map(git_path) else {
        return no("專案沒有登記檢查腳本".to_string());
    };
    if !git_dir(control).is_dir() || !have(control, at)? {
        return no("PR 這一版已經不在這台電腦上，比不了".to_string());
    }
    // 自己查，不只看那一次記的：那一次可能是併主分支之前跑的，或根本沒有。
    let recorded = (ctx.gh_order.local.as_ref()).is_some_and(|l| l.script_changed);
    if recorded || !changed_under(control, &project.branch, at, &script)?.is_empty() {
        return no(format!(
            "這次改到登記的檢查腳本（{script}），跑的是主分支上舊的那份"
        ));
    }
    let changed = changed_under(control, &project.branch, at, GITHUB_DIR)?;
    if !changed.is_empty() {
        let more = match changed.len() {
            n if n > MAX_LISTED => format!(" 等 {n} 個檔"),
            _ => String::new(),
        };
        let shown = changed[..changed.len().min(MAX_LISTED)].join("、");
        return no(format!(
            "這次改到 GitHub 的檢查設定（{shown}{more}），腳本驗不到它"
        ));
    }
    Ok(Ok(script))
}

/// 檔頭第 4 項：手上有沒有能用的結果，沒有回為什麼（裡層的 `Err`）。
pub(super) fn usable<'a>(
    ctx: &'a Ctx,
    at: &str,
    fresh: Option<&'a LocalPass>,
) -> Result<Result<&'a LocalPass, Not>, String> {
    let control = &ctx.ws.control;
    let no = |why: &str| Ok(Err(Not::Other(why.to_string())));
    let Some(local) = fresh.or(ctx.gh_order.local.as_ref()) else {
        return no("最近一次專案登記的檢查沒有過，或還沒跑過");
    };
    if local.re_registered {
        return no("那次檢查開始之後專案重新登記過，跑的不一定是現在登記的那支腳本");
    }
    if !have(control, &local.head)? {
        return no("那次跑的內容已經不在這台電腦上，比不了");
    }
    if tree_of(control, &local.head)? != tree_of(control, at)? {
        return no(&format!(
            "這台電腦檢查過的內容跟 PR 現在這一版（{}）不一樣",
            short(at)
        ));
    }
    // 排最後：走到這裡才知道只差「沒跑測試」這一樣。也擋住付款那條路：不擋的話，沒人測過的內容會被當成測過。
    // 拿掉這段 tests/github_left.rs 會紅。
    if !local.left.is_empty() {
        return Ok(Err(Not::OnlySyntax));
    }
    // 同上：只挑一部分過了不算整套測過。拿掉這段 tests/github_left.rs 的 `picked_` 那幾支會紅。
    if local.picked {
        return Ok(Err(Not::OnlyPicked));
    }
    Ok(Ok(local))
}

pub(super) fn counts(l: &LocalPass) -> String {
    format!(
        "共 {} 個，過 {} 個，跳過 {} 個",
        l.total,
        l.total - l.skipped,
        l.skipped
    )
}

/// PR 上那則留言。不放測試名與輸出：那是 AI 寫的字。
fn comment(at: &str, gap: &Gap, script: &str, l: &LocalPass, sign: &str) -> String {
    let flaky = match l.flaky {
        0 => String::new(),
        n => format!("，{n} 個第一次紅、單獨重跑才過"),
    };
    let (cause, more) = match gap {
        Gap::NotStarted(off) => {
            let names: Vec<String> = off.names.iter().map(|n| code(n)).collect();
            (
                format!("GitHub 沒有開機器跑這一版的檢查（{PAID_OUT}）"),
                format!(
                    "- GitHub 沒開機器的：{}\n\
                     - 腳本不一定包含 GitHub 上的每一步，沒包含的這次沒有跑\n",
                    names.join("、")
                ),
            )
        }
        Gap::NoChecks => (NO_CI.to_string(), String::new()),
        Gap::NotRun(names) => {
            let names: Vec<String> = names.iter().map(|n| code(n)).collect();
            (
                format!("GitHub 沒有跑這一版留給它的測試（{}）", names.join("、")),
                String::new(),
            )
        }
    };
    format!(
        "{cause}，foreman 改看跑 foreman 那台電腦上的結果：過了。\n\n\
         - 這一版：{at}\n\
         - 跑了什麼：專案登記的檢查腳本 {}，主分支上那一版\n\
         - 結果：{}{flaky}；{} {}（台北時間）跑完\n\
         {more}\n{sign}\n",
        code(script),
        counts(l),
        taipei::date(l.at),
        taipei::clock(l.at, l.at)
    )
}
