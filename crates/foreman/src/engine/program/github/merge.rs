//! `merge`：你按〔合併〕之後合併 PR。合併退不回來，所以只合你同意的那一版，而且把那一版交給 GitHub 比。
//!
//! 每一輪（回錯時整輪重來，見 `mod.rs`；按重試、被砍重來也是從第 1 步重查）：
//! 1. 抓主分支最新那一個提交（M）、`gh pr view --json state,headRefOid,baseRefName,mergeable,statusCheckRollup,reviewDecision,title,body,author`（PR 現在那一版叫 `at`）。
//!    PR 的目標不是登記的主分支 → 停下，已經合進別的分支的也是（`wrong_base`）；合完再查一次時也比。
//! 2. 已經合併：合的那一版在你同意的清單裡、就是資料檔記的那一版、或是自己併主分支做出的那一版（合完、交回之前被砍）→ 過；
//!    都不是 → 停下。被關掉 → 停下。
//! 3. 還開著、派工單裡卻沒有你同意的版本（`approved`：按〔合併〕時看到的、〔先同意合併〕勾著時的、
//!    〔做到好〕或〔工具自己合〕過合併那關時的、程式併主分支後推的）
//!    → 停下請你到網頁按（原因用 `NOT_PRESSED` 開頭，網頁認它給〔合併〕）；不算退回次數。標了 `ask = "merge"` 的關卡，
//!    已經有 PR 時指令核准在收的當下就擋（`store/apply.rs` 的 `unseen_merge`），會走到這裡的是關卡沒標的表與換版前就卡住的工作。
//!    `mergeable` 是 `UNKNOWN` → GitHub 還在算，等一下再查。
//! 4. `at` 不算你同意的（你按完之後又有人推了、或把提交拿掉了）→ 不過，照步驟表退回等 CI，原因寫兩個版本號，
//!    同一筆把 PR 那一版記成新的、狀態改回檢查中：新那一版的 CI 綠了、你重按之後才合。
//!    「算你同意的」＝在 `approved` 裡，或是自己併主分支做出的那一版（`mine`）而且派工單的 `carried_allowed` 是真。
//! 5. 專案登記了「改到就一定要本人按」的檔（派工單的 `only_you`）而且這次改到了 → 只認本人在網頁按過的那一版（`pressed`），
//!    或程式從那一版接著併主分支做出的；開著〔做到好〕、審程式的題目問過「有沒有把檢查或權限放鬆」的，〔做到好〕過合併那關的
//!    那一版（派工單的 `through`）也一樣算；面板的〔工具自己合〕讓它過的、同樣用新題目審過的，總開關過關那一版（派工單的 `own`）也算。其他的（舊題目的〔做到好〕、〔檢查過了就自己合〕、解完衝突照先前的同意）都停下，
//!    原因同樣用 `NOT_PRESSED` 開頭。等檢查那格判綠時用同一支（`only_you_in`）先算好，多半在合併那關就停下了；這一道照留：
//!    等檢查開始之後才登記的清單、之後多一種自動過關的路，靠它擋。每一輪都查，早一點停，才不會先併主分支、等檢查十幾分鐘才說要按。
//! 6. PR 裡有不是控制程式推的提交（`others.rs`）→ 逐個查金鑰（`outbound::keys_in`）；查到、沒查完、沒給工具 → 停下。
//!    這一輪真的查了的，第 8、9 步留到下一輪：查金鑰要花時間，手上那份檢查與目標分支已經舊了。
//!    要在第 7 步之前：先併主分支的話，帶金鑰的提交會進控制程式那份，你從 PR 拿掉它之後兩邊對不上（`point_head`），
//!    每次重試都停（`tests/github_others.rs` 主分支先往前走那列守）。
//!    金鑰沒事、裡面還有沒審過的（`others.rs` 的 `seen`），而且這份表會收（派工單的 `take_in`）→ 不合：收得進來就不過，
//!    照步驟表退回等 CI，那格收進來重審（`take_in.rs`）；收不進來（`take_in::refuse`）就停下，寫是哪一種、兩條路。
//!    不會收的表（換版前開的）照舊：列在合併卡上，你再按一次就合。
//! 7. M 不是 `at` 的祖先（主分支往前走了）→ 併主分支（`catch_up`），做完回到第 1 步重查。GitHub 說 `CONFLICTING`
//!    但 M 已經是祖先 → 等一輪（GitHub 還在算），衝突只看本機算的。
//!    專案登記了落後主分支照合（`Project::merge_behind`），本機算 `at` 與 M 沒衝突、GitHub 也沒說 `CONFLICTING` → 不併主分支、不推，
//!    直接往第 8、9 步看 `at` 自己的檢查、合（GitHub 合的時候自己把兩邊合起來；各自沒事、合起來才壞的，由主分支上攢一批跑的完整檢查抓）。
//!    有衝突、或兩邊說法不一樣（本機沒衝突、GitHub 說衝突）照上面併主分支，寧可慢、不合錯。
//! 8. 再看一次 CI，不分情況：等檢查那格過了之後，同一版也可能重跑變紅；自己併出來的、有別人推的提交的、
//!    退回到你先前同意過的那一版的，等檢查那格更是沒判過。綠才往下；在跑就等；
//!    GitHub 沒開機器跑（`no_machine.rs`）→ 這台電腦跑過同樣的內容而且過了就照綠的走（`local_pass.rs`）；
//!    沒有能用的結果（多半是主分支剛併進來，內容變了）→ 在這台電腦整套跑一次（`Rerun`）：過了等一輪、從第 1 步整個重問，
//!    主分支又動就再併、再跑（專案登記了落後主分支照合的不併：跑的是 `at` 本身，過了就合）。沒過（單獨重跑還是紅、腳本沒寫出看得懂的回報）→ 不過，照步驟表退回等 CI，那格看到同樣的內容
//!    剛剛沒過就再退給 AI；退之前主分支又動了就先併新的再跑一次（一次執行只多給一次），免得白叫 AI。
//!    專案登記了落後主分支照合的不多給：不併主分支，再跑也是同一份內容。不分是不是主分支自己壞的，
//!    一樣叫 AI 在這件裡修。結果不能信的（時好時壞、一個都沒跑到、到時限、檔變了、收不光）停下，寫是哪一種：
//!    不一定是程式寫錯，AI 改了也沒用。不准代替的不管是誰推的都停下，不跑；
//!    紅 → `at` 在控制程式那份裡（AI 改得到）就不過、照步驟表退回等 CI，不在就停下（AI 改不到別人推的）；
//!    全部跳過 → 停下；從這次執行第一次看到 `at` 沒有檢查起、一段時間（同等 CI 那格）都沒有 → 看專案是不是真的沒有自動檢查
//!    （`no_ci.rs`）：沒有的跟沒開機器一樣走（看這台電腦的結果、要的話重跑），有的、看不清楚的停下。等檢查那格已經靠這台電腦判過的
//!    （派工單的 `local_only`）不再等這段時間，專案有自動檢查的照等。判綠之後還要逐台核對留給 GitHub 跑的關（派工單的 `left`，
//!    `left.rs`）：被跳過、沒出現、一直排隊的跟沒開機器一樣走（從這次執行第一次看到 `at` 起算，等檢查那格判過的同一版不再等）。跟第 9 步在同一個函式，
//!    被砍重來、按重試、等一輪重查都會經過（`tests/github_catch_up.rs` 推完後再叫一次那列守）。
//! 9. `gh pr merge <號> --squash --match-head-commit <at> --subject "<PR 標題> (#<號>)" --body-file -`（內文見 `merge_message.rs`）：GitHub 那一側再比一次，查完到合併之間有人推了也會拒合。
//!    要排隊合併的 repo → 停下（還不支援）。GitHub 說專案的規則不准合（`held`）：這句話不講是哪條規則，走到這裡檢查剛看過是綠的，
//!    所以看審查：要有人審過、審的人要求修改 → 馬上停；都不是 → 可能有一關晚出現，等到 PR 這一版與檢查清單一段時間
//!    （同等 CI 那格）都沒變才停。等的期間每輪照樣重查，檢查變成在跑或變紅由第 8 步接走。合完再查一次確定已合併才交回。
//!
//! 重跑的是 AI 寫的測試，而這一格能推、能合，所以（拿掉任一道 `tests/github_rerun.rs` 會紅）：測試只拿得到誘餌登入；
//! 留下的程式先收光（`pen.rs`）才往下；盯著的檔跑前跑後各比一次；跑前跑後都認分支與提交，不對就換回、停下；
//! 結果只對那一版的內容算數；過了重問一次 GitHub 才合。擋不到存心搞鬼的：改寫回報、直接寫這次執行的結果檔。
//! 所以交回「已合併」不算數：刪分支與資料夾之前，收尾自己再問一次 GitHub（`workspace/cleanup.rs`）。
//!
//! 併主分支（`catch_up`，從 `at` 併，不從控制程式那份現在那一版）：
//! - 已經做過（`refs/foreman/carried` 指的提交兩個上一個就是 `at` 與 M）→ 沿用，不做第二個。
//! - 遠端分支已經比 `at` 新（剛推完、GitHub 還回舊的那一版）→ 等一輪讓 GitHub 追上，不從舊版另做一個（做出來推不上去）。
//! - `git merge-tree` 算合起來的樣子（`workspace/merge_tree.rs`）。沒衝突 → 存成兩個上一個（`at`、M）的提交 X，
//!   控制程式那份換成 X（舊的要是 `at` 的祖先、或是還沒推上去的上一個自己併的提交），
//!   同一次記 `carried`（分開記、停在中間，重來就認不得還停在上面的上一個自己併的，每次重試都停）、`ai-head`、`ai-tree`（取回才不會說 AI 那份沒跟上）與 `placing` → AI 那份換成 X 的內容、刪 `placing` → 送出前的關口查過（`outbound`，查到或沒查完一律停下）
//!   → 推上去（只往前推）→ 等一輪。
//! - 文字衝突 → 控制程式那份對齊 `at`，記 `placing`（換完才刪）、`ai-head = at`、`merging = M`、`ai-tree = 帶記號的內容`，AI 那份換成帶記號的內容，
//!   交回「衝突」（照步驟表 `on_conflict` 退回實作；取回時帶 M 當第二個上一個提交，見 `collect.rs`）。
//! - 別種衝突（不是文字、沒有記號）→ 停下列檔名與種類，不交給 AI（AI 什麼都不改也會被當成解好）。
//! - 別人推的提交跟著進了控制程式那份（換成 X、或衝突交給 AI）→ 記 `REF_TAKEN`，不分表；對不上而停下時不記。
//!
//! 資料檔的 `carried_head` 經 `approved_heads` 進同意清單時不看 `carried_allowed`：取消勾〔檢查過了就自己合〕
//! （〔先同意合併〕）那一筆已經照 015 清掉它（`store/grant.rs` 的 `write_grant`）。等 CI 的那段時間 `job show` 的 PR 那行還是舊的一版（這一格做完才寫資料檔）。

use super::super::Mark;
use super::super::message::{
    CheckFacts, CheckPlace, LocalPass, PrSaid, ProgramOrder, ProgramOutcome, clear_retry,
};
use super::super::run_checks::{self, Full, MERGED_MAIN, git_path};
use super::super::workspace::collect::judging_files;
use super::super::workspace::open::{fetch_main, fetch_main_and_settle};
use super::super::workspace::ready;
use super::super::workspace::rerun_mark::not_on_work_branch;
use super::super::{BackgroundDone, Watched};
use super::local_pass::{Gap, Stand};
use super::no_ci::{self, Look};
use super::no_machine::{Known, settle};
use super::only_checks::{self, Relied};
use super::push::{remote_head, work_branch};
use super::wait_ci::Ci;
use super::{
    CHECKING, Ctx, MARGIN, MERGED, NOT_PRESSED, Step, broken, fetch_branch, gh_json, gh_ok, have,
    is_ancestor, local_pass, merge_message, merged_elsewhere, need, others, passed, retrying,
    short, take_in, wrong_base,
};
use crate::guard::prints::Keeper;
use crate::only_you;
use crate::outbound::{self, KeyAt, KeyHit, Keys, Sent};
use crate::store::{OnlyYou, OtherCommit};
use crate::worker::run::now_ms;
use crate::workspace::git::Git;
use crate::workspace::merge_tree::{MARKERS, Merged, merge_tree, say_other};
use crate::workspace::{
    REF_AI_HEAD, REF_AI_TREE, REF_CARRIED, REF_COLLECTED, REF_HANDING, REF_MERGING, REF_PLACING,
    REF_TAKEN, changed_paths_all, delete_ref, drop_ref, git_dir, head, parents, put_back, read_ref,
    swap_refs, tree_of,
};
use foreman_core::check_report::{self, CheckReport};
use foreman_core::check_run::{self, Round};
use std::path::Path;
use std::time::{Duration, Instant};

/// 合併方式：壓成一個提交（12-17 照預設先做；改這一個常數就換，已合併的不受影響）。
pub const HOW: &str = "--squash";

/// 沿著自己併的提交往回找你同意的那一版，最多找幾層。每一層是「主分支往前走了一次、再併一次」，不必等 CI 跑完，
/// 所以跟主分支多忙有關：合併那格的時限 180 分鐘裡，60 層等於平均每 3 分鐘進一個提交。主分支比這還忙、
/// 或那格的時限再放寬時再加大；太小的後果是已經同意過的又叫你重按一次，不會合錯。
const MAX_CHAIN: usize = 60;

/// 給 AI 的衝突原因最多列幾個檔名：原因會寫進題目與資料檔，幾百個檔全列太長；AI 自己在資料夾裡找得到全部帶記號的檔。
/// 常常一次衝突超過 20 個檔、AI 只看前面幾個就漏解時再加大。
const MAX_LISTED: usize = 20;

#[expect(
    clippy::too_many_lines,
    reason = "合併那格的每一道檢查照順序走，等檢查的那一圈共用一組記到哪裡的變數"
)]
pub fn run(order: &ProgramOrder, mark: Mark) -> Result<BackgroundDone, String> {
    let ctx = match need(order) {
        Ok(c) => c,
        Err(o) => return Ok(o.into()),
    };
    let control = &ctx.ws.control;
    let Some(pr) = ctx.gh_order.pr.clone() else {
        return Ok(broken("這件工作還沒有 PR：步驟表在合併之前要有開 PR 那格（open-pr）").into());
    };
    let approved = &ctx.gh_order.approved;
    let allowed = ctx.gh_order.carried_allowed;
    if !git_dir(control).is_dir() {
        return Ok(broken("控制程式那份不在了，查不了主分支有沒有往前走").into());
    }
    // 上一次重跑檢查跑到一半被砍的，先拿那時的起點比；要在任何 git 動作之前，它們會讀可能被改過的設定。
    let keeper = Keeper::of(order, true);
    if let Err(stop) = keeper.leftover() {
        return Ok(BackgroundDone {
            watched: Watched {
                changed: stop.alert,
                compared: keeper.compared(),
            },
            ..broken(stop.reason).into()
        });
    }
    if let Some(why) = ready(ctx.ws)? {
        return Ok(broken(why).into());
    }
    // 等檢查那格過了才走到這裡，它本來就不在；上一次重跑檢查被砍、連重跑的記號也不見時，留著會讓等檢查那格退錯地方。
    drop_ref(control, REF_HANDING)?;
    let main = ctx.ws.project.branch.clone();
    let tip = format!("refs/remotes/origin/{main}");
    let seen = approved.first().cloned().unwrap_or_default();
    let no_checks = i64::try_from(ctx.no_checks.as_millis()).unwrap_or(i64::MAX);
    // 這次執行第一次看到 PR 現在那一版一個檢查都沒有的時刻：「多久沒出現檢查」從這裡算
    // （自己併的那個提交可能早就做好、推送被拖延，不用提交時間）。
    let mut first_seen: Option<(String, i64)> = None;
    // 這次執行第一次看到 PR 現在那一版的時刻：留給 GitHub 的那幾關沒出現、一直排隊，從這裡算多久（`left.rs`）。
    let mut met: Option<(String, i64)> = None;
    // PR 裡不是控制程式推的提交（`others.rs`）：從資料檔記的那份開始，每輪接著累積。
    let mut known = pr.others.clone().unwrap_or_default();
    // 這次執行已經查過、沒有金鑰的提交：編號對應的內容不會變，等 CI 時每 15 秒一輪不必重查。重試、被砍重來是新的執行，會重查。
    let mut clean: Vec<String> = Vec::new();
    // 判紅時問過 GitHub 的關與輪（`no_machine.rs`）。
    let mut asked = Known::default();
    let mut posted = None;
    // 規則不准合、又看不出是哪一條時：那時的版本與檢查清單、從幾點起沒變（`held`）。
    let mut waiting: Option<(String, i64)> = None;
    // 在這台電腦重跑的：每一次的幾輪（認得出同一個測試第二次不穩）、最後一次的結果，與沒過之後因為主分支又動多給過一次了沒。
    let mut rounds: Vec<Round> = Vec::new();
    let mut last = Last::default();
    let mut again = false;
    // 這次執行下過合併的那一版與當時靠哪一邊判過：合了之後回答只差檢查結果的條件（`only_checks::after_merge`）。
    // 下了合併、再查一次剛好斷線、下一輪才看到已合併的也算這次執行。
    let mut merging: Option<(String, Relied)> = None;
    let outcome = retrying(&ctx, "合併", mark, |mark| {
        let n = pr.number.to_string();
        // 起點也在這裡校正：上次重跑檢查被砍、GitHub 又自己綠了的，這裡不會再跑檢查，不校正的話合完要交接才停。
        if let Err(e) = fetch_main_and_settle(control, &main) {
            return Ok(e.into());
        }
        let v = match gh_json(ctx.gh.call(
            &[
                "pr",
                "view",
                &n,
                "--json",
                "state,headRefOid,baseRefName,mergeable,statusCheckRollup,reviewDecision,title,body,author",
            ],
            None,
        )) {
            Ok(v) => v,
            Err(step) => return Ok(step),
        };
        mark("merge:viewed")?;
        if let Some(stop) = wrong_base(&v, &main, pr.number) {
            return Ok(stop);
        }
        let at = v["headRefOid"].as_str().unwrap_or("").to_string();
        // 交回的 PR 一律明寫 `carried`：不從資料檔那列帶過去，免得把之後被清掉的舊值寫回。
        let said =
            |head: &str, state: &str, carried: bool, others: Option<Vec<OtherCommit>>| PrSaid {
                number: pr.number,
                url: pr.url.clone(),
                head: head.to_string(),
                state: state.to_string(),
                updated_at: None,
                carried,
                others,
                latest: false,
                local_only: false,
                resolved: None,
                only_you: None,
            };
        match v["state"].as_str() {
            // 已經合了：合的是你同意的那一版、資料檔記的那一版（有人在 GitHub 上先合了，內容跟這件工作推的一樣），
            // 或自己併主分支做出的那一版（合完、交回之前被砍）。照實記成已合併；沒按合併紀錄也一樣，合併已經發生，
            // 停下也收不回來，只會讓工作卡在這格。
            Some("MERGED") => {
                let ours = have(control, &at)? && mine(control, approved, &tip, &at)?;
                if approved.contains(&at) || at == pr.head || (allowed && ours) {
                    return Ok(Step::done(passed(Some(said(&at, MERGED, ours, None)))));
                }
                return Ok(Step::done(merged_elsewhere(pr.number)));
            }
            Some("CLOSED") => {
                return Ok(Step::done(broken(format!(
                    "PR #{} 在 GitHub 上被關掉了，沒有合併；要接著做請在 GitHub 上重新打開再按重試",
                    pr.number
                ))));
            }
            Some("OPEN") => {}
            other => return Ok(Step::Flaky(format!("gh pr view 回的狀態看不懂：{other:?}"))),
        }
        if approved.is_empty() {
            return Ok(Step::done(broken(format!(
                "{NOT_PRESSED}，不知道你看過的是哪一版，所以先不合：在新首頁這件的面板按〔合併〕就會接著合；PR #{}",
                pr.number
            ))));
        }
        let github_conflict = match v["mergeable"].as_str() {
            Some("UNKNOWN") | None => return Ok(Step::Wait),
            Some(m) => m == "CONFLICTING",
        };
        let b = crate::workspace::branch(control)?;
        if !have(control, &at)?
            && let Some(b) = &b
            && let Err(step) = fetch_branch(control, b)
        {
            return Ok(step);
        }
        if !have(control, &at)? {
            return Ok(Step::Flaky(format!("抓不到 PR 那一版（{}）", short(&at))));
        }
        let ours = mine(control, approved, &tip, &at)?;
        // 接著上一輪算的往下累積：這一輪併過主分支之後別人的提交就進了控制程式那份，只拿派工單那份會漏。
        known = others::list(control, &main, &at, &known, ctx.ws.take_in)?;
        if !approved.contains(&at) && !(allowed && ours) {
            return Ok(Step::done(ProgramOutcome::Failed {
                reason: format!(
                    "PR #{} 在同意合併之後換了一版（同意的是 {}，現在是 {}），等新那一版的檢查跑完，重新看過再按",
                    pr.number,
                    short(&seen),
                    short(&at)
                ),
                pr: Some(said(&at, CHECKING, false, Some(known.clone()))),
            }));
        }
        // 改到登記成「一定要本人按」的檔（檔頭第 5 點）：只認本人在網頁按過的那一版，與程式接著併主分支的；先答應過的都不算。
        // 跟 `gh pr merge` 同一個函式、同一個 `at`：哪條路走到合併都經過這裡。
        // 每一輪自己算，不讀等檢查那格存的：清單可能是停下之後才登記的。
        // 開著〔做到好〕、用問「有沒有放鬆」的題目審過的，〔做到好〕過合併那關的那一版也蓋得到（派工單的 `through`）；
        // 〔工具自己合〕過的同理（派工單的 `own`）。
        if let Some(y) = only_you_in(&ctx, &at)?
            && !y.files.is_empty()
            && y.pressed.is_none()
            && !covers(&ctx, ctx.gh_order.through.as_deref(), &at)?
            && !covers(&ctx, ctx.gh_order.own.as_deref(), &at)?
        {
            return Ok(Step::done(broken(format!(
                "{NOT_PRESSED}：這次改到你指定要自己按的檔（{}），看過再按；PR #{}",
                only_you::some(&y.files, y.total),
                pr.number
            ))));
        }
        // 別人推的提交先查金鑰再併主分支：先併的話它會進控制程式那份，你從 PR 拿掉它之後兩邊對不上、每次重試都停。
        let ways = (NOT_A_KEY, take_in::WAY_AT_MERGE);
        let looked = match keys_first(&ctx, pr.number, &at, &known, &mut clean, ways)? {
            Ok(looked) => looked,
            Err(stop) => return Ok(stop),
        };
        mark("merge:keys")?;
        // 還沒審過的不合（檔頭第 6 點）。跟 `gh pr merge` 同一個函式：哪條路走到合併都經過這裡。
        let unseen = known.iter().filter(|c| !c.seen).count();
        if ctx.ws.take_in && unseen > 0 {
            if let Some(why) = take_in::refuse(&ctx, &at)? {
                return Ok(Step::done(broken(format!(
                    "PR #{} 沒有合併：{why}{}",
                    pr.number,
                    take_in::WAY_AT_MERGE
                ))));
            }
            return Ok(Step::done(ProgramOutcome::Failed {
                reason: format!(
                    "PR #{} 裡有 {unseen} 個別人推的提交還沒審過，退回去收進來重審",
                    pr.number
                ),
                pr: Some(said(&at, CHECKING, false, Some(known.clone()))),
            }));
        }
        let behind = !is_ancestor(control, &tip, &at)?;
        // 專案登記了落後主分支照合、GitHub 沒說衝突、本機算也沒衝突：不併主分支，直接看這一版的檢查、合（檔頭第 7 點）。
        let go_behind = behind
            && ctx.ws.project.merge_behind
            && !github_conflict
            && merge_tree(control, &at, &tip)?.clean();
        if behind && !go_behind {
            // 主分支往前走了：從 PR 現在那一版（你同意的）把它併進來。沒衝突就推上去、回到開頭重查；
            // 文字衝突把帶記號的內容放進 AI 那份、交回「衝突」（步驟表 on_conflict）；別種衝突停下。
            let step = catch_up(&ctx, &at, &tip, known.last().map(|c| c.sha.as_str()), mark)?;
            // 衝突：AI 解完，別人的提交就進了控制程式那份，現在不交回清單之後就算不出來。
            if let Step::Done(o) = &step
                && let ProgramOutcome::Conflict { reason, .. } = o.as_ref()
                && pr.others.as_ref() != Some(&known)
            {
                return Ok(Step::done(ProgramOutcome::Conflict {
                    reason: reason.clone(),
                    pr: Some(PrSaid {
                        others: Some(known.clone()),
                        updated_at: None,
                        ..pr.clone()
                    }),
                }));
            }
            return Ok(step);
        }
        if github_conflict {
            // 本機算主分支已經併進來了，GitHub 還說衝突：它還沒算完新的那一版，下一輪再看。
            // 落後的走不到這裡：GitHub 說衝突時上面一律併主分支（`go_behind` 要它沒說衝突）。
            return Ok(Step::Wait);
        }
        if looked {
            // 查金鑰最久兩分鐘，這段時間檢查可能變紅、目標可能被改：手上那份查得太早，下一輪重問再判（查過的不會再查）。
            return Ok(Step::Wait);
        }
        // 不管哪種情況都再看一次 CI，綠了才往下：等檢查那格過了之後，同一版也可能重跑變紅（檔頭第 8 點）。
        let which = if ours {
            "把主分支併進來的那一版"
        } else {
            "現在這一版"
        };
        let checks = v["statusCheckRollup"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let met_at = match &met {
            Some((h, t)) if *h == at => *t,
            _ => met.insert((at.clone(), now_ms())).1,
        };
        // 等檢查那格已經等過這一版、是靠這台電腦判的：不再等。剛併主分支推出的新版照等，它的檢查要重新排隊。
        let wait_from = if ctx.gh_order.local_only && at == pr.head {
            0
        } else {
            met_at
        };
        let ci = match settle(&ctx, &checks, &at, wait_from, &mut asked) {
            Ok(ci) => ci,
            Err(step) => return Ok(step),
        };
        let ci = match ci {
            Ci::NotStarted(off) => Err(Gap::NotStarted(off)),
            Ci::NotRun(names) => Err(Gap::NotRun(names)),
            Ci::Nothing => {
                let since = match &first_seen {
                    Some((h, t)) if *h == at => *t,
                    _ => {
                        let t = now_ms();
                        first_seen = Some((at.clone(), t));
                        t
                    }
                };
                let due = now_ms() - since >= no_checks;
                // 等檢查那格靠這台電腦判過的，已經等過一次：剛併好主分支的新版也不再等。
                if !due && !ctx.gh_order.local_only {
                    return Ok(Step::Wait);
                }
                match no_ci::look(&ctx, &at)? {
                    Err(step) => return Ok(step),
                    Ok(Look::None) => Err(Gap::NoChecks),
                    // 上一版是 GitHub 沒開機器才看這台電腦的：它有檢查，新版的只是還沒出現。
                    Ok(Look::Has(_)) if !due => return Ok(Step::Wait),
                    Ok(Look::Has(why)) => {
                        return Ok(Step::done(broken(format!(
                            "PR #{} {which}（{}）一個檢查都沒有，不算過：{why}",
                            pr.number,
                            short(&at)
                        ))));
                    }
                }
            }
            other => Ok(other),
        };
        let (ci, relied) = match ci {
            Ok(ci) => (ci, Relied::Github),
            Err(gap) => {
                let fresh = last.pass.as_ref();
                match local_pass::stand_in(&ctx, pr.number, &at, &gap, fresh, &mut posted, mark)? {
                    Stand::Step(step) => return Ok(step),
                    Stand::Green => (Ci::Green, Relied::Here),
                    // `Red` 走不到：派工單不帶沒過的那欄（`watch.rs`）。帶了會一直重跑到時限，不會合。`Later` 只給等檢查那格。
                    // 過了也只回「等一輪」：跑了很久，手上的檢查、主分支都舊了，下一輪整個重問才留言、才合。
                    Stand::Rerun | Stand::Red(_) | Stand::Later => {
                        let one = Rerun {
                            ctx: &ctx,
                            order,
                            keeper: &keeper,
                            pr: said(&at, CHECKING, ours, Some(known.clone())),
                            at: &at,
                            gap: &gap,
                            which,
                            ours,
                        };
                        return one.go(&mut rounds, &mut last, &mut again, mark);
                    }
                }
            }
        };
        match ci {
            Ci::Green => {}
            Ci::Running => return Ok(Step::Wait),
            // 上面換掉了，走不到；真的走到就停下，不當成過。
            Ci::NotStarted(_) | Ci::NotRun(_) | Ci::Nothing => {
                return Ok(Step::done(broken(format!(
                    "PR #{} {which}（{}）在 GitHub 上沒有檢查結果，不算過；到 PR 頁看過再按重試",
                    pr.number,
                    short(&at)
                ))));
            }
            // 這一版在控制程式那份裡（自己併的、AI 解完衝突的）：AI 改得到，退回去修。
            Ci::Red(names) if others::in_ours(control, &at)? => {
                return Ok(Step::done(ProgramOutcome::Failed {
                    reason: format!(
                        "PR #{} {which}（{}）檢查沒過：{}",
                        pr.number,
                        short(&at),
                        names.join("、")
                    ),
                    pr: Some(said(&at, CHECKING, ours, Some(known.clone()))),
                }));
            }
            // 最上面是別人推的：退回去 AI 也改不到那個提交，只會白跑一輪再停在推分支。
            Ci::Red(names) => {
                return Ok(Step::done(broken(format!(
                    "PR #{} 沒有合併：{which}（{}）的自動檢查沒過：{}。裡面有 {} 個提交不是控制程式推的，程式不會自己改；到 GitHub 處理好、檢查過了再按〔放行重跑〕。",
                    pr.number,
                    short(&at),
                    names.join("、"),
                    outside(control, &known)?.len()
                ))));
            }
            Ci::AllSkipped => {
                return Ok(Step::done(broken(format!(
                    "PR #{} {which}（{}）檢查全部跳過，不算過；讓它真的跑一輪再按重試",
                    pr.number,
                    short(&at)
                ))));
            }
        }
        // 主分支那顆的標題一律是 PR 標題：不帶的話，只有一個提交時有的專案設定會拿提交的標題（工作標題）。
        // 拿 GitHub 上現在的，使用者合併前在那邊改過就照他的。已經公開的字，不用再過送出前的關口。
        let Some(title) = v["title"].as_str().filter(|t| !t.trim().is_empty()) else {
            return Ok(Step::Flaky(format!(
                "gh pr view 沒回 PR #{} 的標題",
                pr.number
            )));
        };
        let subject = format!("{title} (#{n})");
        let message = merge_message::compose(
            v["body"].as_str().unwrap_or_default(),
            &ctx.ws.title,
            pr.number,
            &merge_message::co_authors(
                control,
                Path::new(&ctx.ws.project.path),
                &ctx.ws.title,
                &tip,
                &at,
                v["author"]["login"].as_str().unwrap_or_default(),
            ),
        );
        mark("merge:checked")?;
        merging = Some((at.clone(), relied));
        let out = ctx.gh.call(
            &[
                "pr",
                "merge",
                &n,
                HOW,
                "--match-head-commit",
                &at,
                "--subject",
                &subject,
                "--body-file",
                "-",
            ],
            Some(&message),
        );
        if let Ok(o) = &out
            && (o.stderr.contains("merge queue") || o.stdout.contains("merge queue"))
        {
            return Ok(Step::done(broken(format!(
                "這個 repo 要排隊合併（merge queue），還不支援；PR #{} 請到 GitHub 上自己合，合完按重試",
                pr.number
            ))));
        }
        if let Ok(o) = &out
            && o.code != 0
            && o.stderr.contains(BY_POLICY)
        {
            return Ok(held(&ctx, pr.number, &at, &v, &mut waiting));
        }
        if let Err(step) = gh_ok(out) {
            // 被拒（版本對不上、別人剛合）或斷線：下一輪重查會分出是哪一種。
            return Ok(step);
        }
        mark("merge:merged")?;
        let v = match gh_json(ctx.gh.call(
            &["pr", "view", &n, "--json", "state,headRefOid,baseRefName"],
            None,
        )) {
            Ok(v) => v,
            Err(step) => return Ok(step),
        };
        if let Some(stop) = wrong_base(&v, &main, pr.number) {
            return Ok(stop);
        }
        if v["state"] == "MERGED" && v["headRefOid"] == at.as_str() {
            return Ok(Step::done(passed(Some(said(&at, MERGED, ours, None)))));
        }
        Ok(Step::Flaky(format!(
            "gh pr merge 說好了，PR #{} 卻還沒合併",
            pr.number
        )))
    })?;
    let judged = match (&outcome, merging, &ctx.gh_order.waiting) {
        (ProgramOutcome::Passed { pr: Some(p), .. }, Some((at, relied)), Some(waiting))
            if p.state == MERGED && p.head == at =>
        {
            only_checks::after_merge(waiting, relied, &at)
        }
        _ => None,
    };
    Ok(BackgroundDone {
        outcome,
        report: last.report,
        checks: last.checks,
        probe: None,
        ci: None,
        judged,
        watched: Watched {
            changed: last.changed,
            compared: keeper.compared(),
        },
    })
}

/// 這次執行最後一次重跑的結果。結果不算（盯著的檔有變、收不光、到時限、檔變了）時全部是空的，不留前一次的：
/// 帶一列「過」回去的話，按〔放行重跑〕會不重跑就合。
#[derive(Default)]
struct Last {
    /// 過了才有：下一輪拿它代替 GitHub 沒跑的檢查。
    pass: Option<LocalPass>,
    report: Option<CheckReport>,
    checks: Option<CheckFacts>,
    /// 盯著的檔變了時頁頂那一句。
    changed: Option<String>,
}

/// 沒過、交給 AI 時多寫的：跑的一律是主分支那版腳本，改了也沒用；改到這兩樣，之後就不准拿這台電腦的結果代替（`local_pass.rs`）。
/// 這件自己本來就要改它們的走不到這裡，不會擋到。
const KEEP_CHECKS: &str = "不要改檢查腳本與 .github/：改了這次不會生效，之後這件還會合不進去。";

/// 併進主分支的那一版才寫。不分辨是誰壞的：要分辨得切到主分支再跑一次。
const MAYBE_MAIN: &str =
    "這一版剛併進主分支，也可能是主分支自己壞的：一樣在這件裡修到檢查通過，只修沒過的那幾處。";

/// 結果不能信時怎麼往下走：不一定是測試的錯，所以先寫再檢查一次。〔送回去修〕要按兩次：第一次只退到等檢查那格；
/// 有話還沒人照做時按一次就到（`store/apply.rs` 的 `returned_at_gate`）。
const AFTER_ODD: &str = "只想再檢查一次：按〔放行重跑〕。每次都停在這裡，就是測試要改：按〔送回去修〕，寫上這一句；要按兩次，第二次才交給 AI（卡片上面列出你說過的話時，按一次就交給 AI）。";

/// 檢查沒做完：不一定跟測試有關（登記的腳本不見了、關不住腳本），不叫人直接送回去修。
const AFTER_STUCK: &str = "照上面寫的處理好，再按〔放行重跑〕；看得出是測試造成的，才按〔送回去修〕，要按兩次（卡片上面列出你說過的話時，按一次就交給 AI）。";

/// 主分支併進來的那一版（專案登記了落後主分支照合的是你同意的那一版本身）GitHub 沒開機器跑、或專案沒有自動檢查：在這台電腦整套跑一次（該不該跑在 `local_pass.rs` 判完了）。
struct Rerun<'a> {
    ctx: &'a Ctx<'a>,
    order: &'a ProgramOrder,
    keeper: &'a Keeper,
    /// 沒過時交回的 PR：`head` 是檢查的這一版。
    pr: PrSaid,
    at: &'a str,
    /// GitHub 上為什麼沒有這一版的檢查結果。
    gap: &'a Gap,
    /// 這一版怎麼來的（「把主分支併進來的那一版」）。
    which: &'a str,
    /// 這一版是自己把主分支併進來做出的。
    ours: bool,
}

impl Rerun<'_> {
    /// 過了記進 `last`、等一輪；沒過交給 `red`；其他都停下。跑的是 AI 寫的測試，它碰得到控制程式那份：跑之前、跑之後都認分支與提交。
    fn go(
        &self,
        rounds: &mut Vec<Round>,
        last: &mut Last,
        again: &mut bool,
        mark: Mark,
    ) -> Result<Step, String> {
        *last = Last::default();
        let control = &self.ctx.ws.control;
        let Some(dir) = self.ctx.dir else {
            return Ok(self.stop("派工單沒有這次執行的資料夾，沒有跑"));
        };
        // 上一次跑到一半被砍，測試切走的分支沒人換回：先認分支，再看是不是這一版。
        if work_branch(control)?.is_none() {
            return Ok(self.stop(&not_on_work_branch(control)?));
        }
        if head(control)? != self.at {
            let way = match self.gap {
                Gap::NotStarted(_) => {
                    "請 GitHub 跑：處理好付款，在 PR 頁的 Checks 按 Re-run jobs，看到檢查開始跑了再按〔放行重跑〕。"
                }
                Gap::NoChecks => "看過就自己在 GitHub 上合併，再按〔放行重跑〕。",
                Gap::NotRun(_) => {
                    "請 GitHub 跑：在 PR 頁的 Checks 看沒跑的那幾台，按 Re-run jobs，看到開始跑了再按〔放行重跑〕。"
                }
            };
            return Ok(self.stop(&format!(
                "這一版是別人推的，跟控制程式那份不一樣，這台電腦不跑它。{way}"
            )));
        }
        // 要跑很久：先拿掉「重試中」那句，不然畫面會一直掛著舊的。
        let _ = clear_retry(dir);
        let left = self.ctx.deadline - now_ms() - super::ms(MARGIN);
        let until = Instant::now() + Duration::from_millis(u64::try_from(left).unwrap_or(0));
        let ran = self
            .keeper
            .around(|| run_checks::full(self.order, until, rounds, mark))?;
        // 收不光時 `go` 沒走到還原：在這裡補。留著紀錄的話，停下之後有人在那份存的提交，下一次會被默默換掉。
        if let Some(why) = ready(self.ctx.ws)? {
            return Ok(self.stop(&why));
        }
        let why = match ran {
            Err(stop) => {
                last.changed = stop.alert;
                stop.reason
            }
            Ok(Full::Stuck(why)) => format!("檢查沒做完：{why}\n{AFTER_STUCK}"),
            Ok(Full::Moved(why)) => format!("{why}\n{AFTER_ODD}"),
            Ok(Full::Late) => {
                "到這一步的時間上限還沒跑完，這次結果不算。按〔放行重跑〕會重新算時間、重新檢查。"
                    .to_string()
            }
            Ok(Full::QueueLate) => {
                "排隊等本機檢查到了合併那格的時限，檢查沒有跑：這台一直有別的檢查在跑。按〔放行重跑〕會重新算時間、重新排。"
                    .to_string()
            }
            Ok(Full::Done(_, Some(away))) => format!(
                "檢查途中控制程式那份變成{away}，這次結果不算；已經換回工作分支。\n{AFTER_ODD}"
            ),
            // 腳本自己說還留了測試給 GitHub：這台沒跑完測試，不能當成補跑過。結果也不記，免得之後被當成整套過的那一次。
            Ok(Full::Done(done, None))
                if done.report.as_ref().is_some_and(|r| !r.left.is_empty()) =>
            {
                let left = done.report.map(|r| r.left.join("、")).unwrap_or_default();
                format!(
                    "檢查腳本沒有把測試跑完：它說還留給 GitHub 跑（{left}），這次補跑不算數；整套跑時不該留，先看腳本。\n{AFTER_STUCK}"
                )
            }
            Ok(Full::Done(done, None)) => {
                let flaky = rounds.last().map_or(0, |r| r.flaky.len());
                last.report = done.report;
                last.checks = done.checks;
                match (done.outcome, &last.report) {
                    (ProgramOutcome::Passed { .. }, Some(r)) => {
                        last.pass = Some(LocalPass {
                            head: self.at.to_string(),
                            total: i64::from(r.total),
                            skipped: count(r.skipped.len()),
                            flaky: count(flaky),
                            // 剛查過沒改到腳本，跑的就是現在登記的那支。
                            script_changed: false,
                            re_registered: false,
                            at: now_ms(),
                            left: Vec::new(),
                            picked: false,
                        });
                        mark("merge:rerun")?;
                        return Ok(Step::Wait);
                    }
                    (ProgramOutcome::Failed { reason, .. }, _) => {
                        return self.red(&reason, last, again);
                    }
                    (ProgramOutcome::Broken { reason, .. }, _) => format!("{reason}\n{AFTER_ODD}"),
                    (other, _) => format!("檢查回了看不懂的結果：{other:?}"),
                }
            }
        };
        Ok(self.stop(&why))
    }

    /// 沒過：交回「不過」，照步驟表退到等檢查、再到 AI。主分支又動了就先併新的再檢查，免得白叫 AI；
    /// 一次執行只多給一次（`again`）：主分支很忙時，不限的話永遠輪不到 AI。
    /// 專案登記了落後主分支照合的不多給：下一輪不併主分支，跑的還是同一份內容，時好時壞的測試第二次剛好過還會直接合下去。
    fn red(&self, reason: &str, last: &mut Last, again: &mut bool) -> Result<Step, String> {
        let control = &self.ctx.ws.control;
        let main = &self.ctx.ws.project.branch;
        // 抓不到就不管主分支，直接交出去。
        if !*again
            && !self.ctx.ws.project.merge_behind
            && fetch_main(control, main).is_ok()
            && !is_ancestor(control, &format!("refs/remotes/origin/{main}"), self.at)?
        {
            *again = true;
            *last = Last::default();
            return Ok(Step::Wait);
        }
        if last.report.is_none() {
            // 腳本沒交出結果也要留一列：等檢查那格靠它認出「同樣的內容剛剛沒過」。
            last.report = Some(CheckReport {
                format: check_report::FORMAT,
                total: 0,
                red: Vec::new(),
                skipped: Vec::new(),
                left: Vec::new(),
            });
            last.checks = Some(CheckFacts {
                place: CheckPlace::Local,
                outcome: check_run::FAILED.to_string(),
                flaky: Vec::new(),
                first_red: None,
                head: self.at.to_string(),
                full: true,
                script_changed: false,
                left: None,
            });
        }
        let main = if self.ours {
            format!("\n{MAYBE_MAIN}")
        } else {
            String::new()
        };
        Ok(Step::done(ProgramOutcome::Failed {
            reason: self.say(&format!("{reason}\n{KEEP_CHECKS}{main}")),
            pr: Some(self.pr.clone()),
        }))
    }

    fn stop(&self, why: &str) -> Step {
        Step::done(broken(self.say(why)))
    }

    fn say(&self, why: &str) -> String {
        let cause = match self.gap {
            Gap::NotStarted(_) => "GitHub 沒有開機器檢查",
            Gap::NoChecks | Gap::NotRun(_) => self.gap.cause(),
        };
        format!(
            "PR #{} 沒有合併：{cause}，{}（{}）改在這台電腦檢查。\n{why}",
            self.pr.number,
            self.which,
            short(self.at)
        )
    }
}

fn count(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// 專案的規則不准合時 `gh pr merge` 印的字（照 `gh` 2.106 的原始碼，沒真的看過）：哪一條規則都是同一句。
const BY_POLICY: &str = "base branch policy prohibits the merge";

/// 規則不准合，怎麼辦（檔頭第 9 點）。
fn held(
    ctx: &Ctx,
    number: i64,
    at: &str,
    v: &serde_json::Value,
    waiting: &mut Option<(String, i64)>,
) -> Step {
    let why = match v["reviewDecision"].as_str() {
        Some("REVIEW_REQUIRED") => "GitHub 規定要有人審過才能合。請人在 PR 上按 Approve，再按重試",
        Some("CHANGES_REQUESTED") => "審的人要求修改。到 PR 上看意見，處理好再按重試",
        _ => {
            let seen = format!("{at} {}", v["statusCheckRollup"]);
            let since = match waiting {
                Some((s, t)) if *s == seen => *t,
                _ => waiting.insert((seen, now_ms())).1,
            };
            let limit = i64::try_from(ctx.no_checks.as_millis()).unwrap_or(i64::MAX);
            if now_ms() - since < limit {
                return Step::Wait;
            }
            "看得到的檢查都過了，GitHub 還是不准合：可能有一關必過的檢查沒出現，或專案有別的規定。到 PR 頁看是哪一條，處理好再按重試"
        }
    };
    Step::done(broken(format!("PR #{number} 沒有合併：{why}")))
}

/// 看錯了、其實不是金鑰時怎麼走（合併那格）：你自己合，程式照實記成已合併。
const NOT_A_KEY: &str =
    "看過確定不是金鑰，就到 GitHub 上自己合，再按〔放行重跑〕，程式會記成已合併。";

/// 別人推的提交（`known`）逐個查金鑰，查到、沒查完、沒給工具都停下。這次執行查過沒事的記進 `clean`，不重查。
/// 回這一輪有沒有真的查；`ways` 是停下時最後那句（看錯了怎麼走、沒查完怎麼走），等檢查與合併那兩格不一樣。
pub(super) fn keys_first(
    ctx: &Ctx,
    number: i64,
    at: &str,
    known: &[OtherCommit],
    clean: &mut Vec<String>,
    ways: (&str, &str),
) -> Result<Result<bool, Step>, String> {
    Ok(match keys_why(ctx, at, known, clean, ways.0)? {
        Ok(looked) => Ok(looked),
        Err(stop) => Err(Step::done(broken(format!(
            "PR #{number} 沒有合併：{}{}",
            stop.why,
            if stop.found { "" } else { ways.1 }
        )))),
    })
}

/// 查金鑰沒過的原因。
pub(super) struct KeysStop {
    pub why: String,
    /// 真的查到（原因已經寫了怎麼拿掉）；沒查完是假的。
    pub found: bool,
}

/// 同 `keys_first`，只回原因、不停下：等檢查那格收別人的提交時，收不進來不當場停（`take_in.rs`）。
pub(super) fn keys_why(
    ctx: &Ctx,
    at: &str,
    known: &[OtherCommit],
    clean: &mut Vec<String>,
    not_a_key: &str,
) -> Result<Result<bool, KeysStop>, String> {
    let control = &ctx.ws.control;
    let todo: Vec<String> = known
        .iter()
        .map(|c| c.sha.clone())
        .filter(|sha| !clean.contains(sha))
        .collect();
    let looked = !todo.is_empty();
    Ok(match outbound::keys_in(ctx.outbound, control, &todo) {
        Keys::Clean => {
            clean.extend(todo);
            Ok(looked)
        }
        Keys::Hit(hits) => Err(KeysStop {
            why: say_keys(control, at, known, &hits, not_a_key)?,
            found: true,
        }),
        Keys::Error(why) => Err(KeysStop {
            why: format!(
                "查 {} 個不是控制程式推的提交有沒有金鑰時沒做完（{why}）。修好後按〔放行重跑〕。",
                todo.len()
            ),
            found: false,
        }),
    })
}

/// `known` 裡還沒收進控制程式那份的：從 PR 拿掉不會跟它對不上的那幾個。
fn outside<'a>(control: &Path, known: &'a [OtherCommit]) -> Result<Vec<&'a OtherCommit>, String> {
    let mut out = Vec::new();
    for c in known {
        if !others::in_ours(control, &c.sha)? {
            out.push(c);
        }
    }
    Ok(out)
}

/// 別人推的提交裡查到金鑰時停下的原因：在哪個提交的哪裡、怎麼拿掉、查錯了怎麼辦。不寫那串值：
/// 標題、檔名裡有查到的那串值就不寫（gitleaks 在那裡不一定認得出來；怎麼比見 `KeyHit::shares`）。
fn say_keys(
    control: &Path,
    at: &str,
    known: &[OtherCommit],
    hits: &[KeyHit],
    not_a_key: &str,
) -> Result<String, String> {
    let leaks = |text: &str| hits.iter().any(|h| h.shares(text));
    let mut lines = vec!["不是控制程式推的提交裡查到金鑰。".to_string()];
    for h in hits.iter().take(MAX_LISTED) {
        let c = short(&h.commit);
        let title = known
            .iter()
            .find(|k| k.sha == h.commit && !leaks(&k.title))
            .map(|k| format!("「{}」", k.title))
            .unwrap_or_default();
        let gap = if title.is_empty() { " " } else { "" };
        let place = match h.at {
            // 說明與檔名那兩種的「在哪」自己就帶「提交 <短號>」。
            KeyAt::Commit if !leaks(&h.finding.where_) => h.finding.where_.clone(),
            _ if leaks(&h.finding.where_) => {
                let line = h.finding.where_.rsplit_once(" 第 ").map_or("", |(_, n)| n);
                format!("提交 {c}{title}{gap}的一個檔（檔名裡可能有同一串字，不寫）第 {line}")
            }
            _ => format!("提交 {c}{title}{gap}的 {}", h.finding.where_),
        };
        // 檔名是別人取的：換行這類控制字元換成空白，不然會多出一行、看起來像要你照貼的指令。
        let place = place.replace(|c: char| c.is_control(), " ");
        lines.push(format!("{place}{}。", h.finding.kind));
    }
    if hits.len() > MAX_LISTED {
        lines.push(format!("另外還有 {} 筆。", hits.len() - MAX_LISTED));
    }
    let now = head(control)?;
    let away = outside(control, known)?;
    if hits.iter().all(|h| away.iter().any(|c| c.sha == h.commit)) {
        lines.push(
            "這把金鑰已經在 GitHub 上了：先把它作廢，再把這個提交從 PR 拿掉，然後按〔放行重跑〕。"
                .to_string(),
        );
        lines.push("只再推一個「刪掉金鑰」的提交不算，前一個還留在 PR 裡。".to_string());
        if let Some(b) = crate::workspace::branch(control)?
            && is_ancestor(control, &now, at)?
        {
            lines.push(format!(
                "要把 {} 之後別人推的 {} 個全部拿掉，在專案資料夾貼：",
                short(&now),
                away.len()
            ));
            // 帶 `at`：之後又有人推就推不掉，不會多刪。先抓一次：只抓單一分支的 clone 也有那個提交可比。
            lines.push(format!(
                "git fetch origin {b} && git push --force-with-lease={b}:{at} origin {now}:refs/heads/{b}"
            ));
        }
    } else {
        // 併過主分支、AI 解過衝突之後，別人的提交已經在控制程式那份裡：從 PR 拿掉會兩邊對不上，每次重試都停。
        lines.push(
            "這把金鑰已經在 GitHub 上了：先把它作廢。這個提交已經收進控制程式那份，從 PR 拿掉會兩邊對不上；作廢後到 GitHub 上自己合，再按〔放行重跑〕，或按〔放棄〕重開一件。"
                .to_string(),
        );
    }
    lines.push(not_a_key.to_string());
    Ok(lines.join("\n"))
}

/// `at` 改到幾個專案指定要使用者本人按〔合併〕的檔，本人按過的那一下蓋不蓋得到它（檔頭第 5 點），
/// 與改到哪些把關檔（指定的檔、登記的檢查腳本、`.github/` 底下的，專案沒登記清單也算）。兩樣都沒改到是 `None`。
/// 合併那格與等檢查那格（判綠時，存給合併那關看）都叫這一支：兩邊各寫一份的話，會一處說要停、一處說不用。
/// 停不停只看 `files`：只有把關檔、沒有指定的檔的，呼叫的一方不停。控制程式那份要有主分支與 `at`（叫之前都抓過了）。
pub(super) fn only_you_in(ctx: &Ctx, at: &str) -> Result<Option<OnlyYou>, String> {
    let order = ctx.gh_order;
    let control = &ctx.ws.control;
    let main = &ctx.ws.project.branch;
    let paths = changed_paths_all(control, main, at)?;
    let mut files = only_you::hit(&order.only_you, &paths);
    let script = ctx.ws.project.checks.as_deref().map(git_path);
    let (ci, checks) = judging_files(&paths, script.as_deref());
    let mut watched: Vec<String> = (paths.iter())
        .filter(|p| files.contains(p) || ci.contains(&p.as_str()) || checks.contains(&p.as_str()))
        .cloned()
        .collect();
    if files.is_empty() && watched.is_empty() {
        return Ok(None);
    }
    let total = files.len();
    files.truncate(only_you::SHOWN);
    let watched_total = watched.len();
    watched.truncate(only_you::SHOWN);
    let pressed = if covers(ctx, order.pressed.as_deref(), at)? {
        order.pressed.clone()
    } else {
        None
    };
    Ok(Some(OnlyYou {
        files,
        total,
        pressed,
        watched,
        watched_total,
    }))
}

/// `head` 那一版（本人按〔合併〕時看到的、或〔做到好〕、〔工具自己合〕過合併那關的）蓋不蓋得到 `at`：就是它，
/// 或程式從它接著併主分支做出的（派工單的 `carried_allowed` 是真才算）。沒有 `head` 是蓋不到。
fn covers(ctx: &Ctx, head: Option<&str>, at: &str) -> Result<bool, String> {
    let order = ctx.gh_order;
    Ok(match head {
        Some(p) if p == at => true,
        Some(p) if order.carried_allowed => {
            let tip = format!("refs/remotes/origin/{}", ctx.ws.project.branch);
            mine(&ctx.ws.control, &[p.to_string()], &tip, at)?
        }
        _ => false,
    })
}

/// `at` 是合併那格自己併主分支做出的那一版，而且一路往回是你同意的那一版：`refs/foreman/carried` 指著它（或它往回的路上），
/// 它的兩個上一個提交是「你同意的那一版（或上一層自己併的）」與主分支上的一個提交，內容剛好是兩邊沒衝突合起來的樣子
/// （AI 沒動手、沒夾帶別的改動）。往回最多 `MAX_CHAIN` 層。不看 `carried_allowed`（呼叫的一方看）。
fn mine(control: &Path, approved: &[String], tip: &str, at: &str) -> Result<bool, String> {
    let Some(mut c) = read_ref(control, REF_CARRIED)? else {
        return Ok(false);
    };
    // 從最新自己併的那個沿第一個上一個往回走到你同意的那一版，`at` 要在路上：推了下一個之後 GitHub 還回上一個時也認得。
    let mut on_chain = false;
    for _ in 0..MAX_CHAIN {
        on_chain |= c == at;
        let p = parents(control, &c)?;
        let [first, from_main] = p.as_slice() else {
            return Ok(false);
        };
        if !is_ancestor(control, from_main, tip)? {
            return Ok(false);
        }
        let merged = merge_tree(control, first, from_main)?;
        if !merged.clean() || merged.tree != tree_of(control, &c)? {
            return Ok(false);
        }
        if approved.contains(first) {
            return Ok(on_chain);
        }
        c = first.clone();
    }
    Ok(false)
}

/// 把主分支（`tip`）併進 PR 現在那一版 `at`（見檔頭「併主分支」）。回這一輪的結果：推完是 `Wait`（下一輪從頭查）。
fn catch_up(
    ctx: &Ctx,
    at: &str,
    tip: &str,
    theirs: Option<&str>,
    mark: Mark,
) -> Result<Step, String> {
    let control = &ctx.ws.control;
    // 先認分支再動手：重跑檢查時測試切到主分支、還沒換回就被砍，照現在的分支推會把沒檢查過的內容推進 GitHub 的主分支。
    let Some(b) = work_branch(control)? else {
        return Ok(Step::done(broken(not_on_work_branch(control)?)));
    };
    let m = Git::local(control)
        .args(["rev-parse", "--verify"])
        .arg(format!("{tip}^{{commit}}"))
        .run()?
        .line();
    // 上一次自己併的那個（之後可能被這一輪換掉）：控制程式那份停在它上面時，換掉它不會丟掉別人的東西（`point_head`）。
    let prev = read_ref(control, REF_CARRIED)?;
    let made = match &prev {
        // 做過、還沒推（或推了、GitHub 還沒換過來）：沿用，不做第二個。
        Some(x) if parents(control, x)? == [at.to_string(), m.clone()] => x.clone(),
        _ => {
            let tree = match both_changed(ctx, at, prev.as_deref(), &m, theirs, mark)? {
                Ok(tree) => tree,
                Err(step) => return Ok(step),
            };
            let message = format!(
                "{MERGED_MAIN} {}\n\n合併前 foreman 自動併進來，沒有衝突、AI 沒動手\n",
                short(&m)
            );
            let x = Git::local(control)
                .args(["commit-tree", &tree, "-p", at, "-p", &m, "-F", "-"])
                .signed_as(Path::new(&ctx.ws.project.path))
                .input(message.into_bytes())
                .run()?
                .line();
            mark("merge:made")?;
            x
        }
    };
    // AI 那份換成 X 的內容（AI 那份裡沒有要留的東西：取回過才走到合併）：取回第 3 步才不會說沒跟上。都對得上就不重換，平常重查會一再走到。
    let tree = tree_of(control, &made)?;
    let synced = head(control)? == made
        && read_ref(control, REF_AI_HEAD)?.as_deref() == Some(made.as_str())
        && read_ref(control, REF_AI_TREE)?.as_deref() == Some(tree.as_str())
        && read_ref(control, REF_PLACING)?.is_none()
        && read_ref(control, REF_MERGING)?.is_none()
        && (theirs.is_none() || read_ref(control, REF_TAKEN)?.as_deref() == theirs);
    if !synced {
        if let Some(stop) = point_head(control, at, prev.as_deref(), &made, None, theirs, mark)? {
            return Ok(stop);
        }
        put_back(control, &ctx.ws.ai, &tree)?;
        mark("merge:ai")?;
        delete_ref(control, REF_PLACING)?;
    }
    mark("merge:synced")?;
    match remote_head(control, &b) {
        Err(e) => return Ok(Step::Flaky(e)),
        Ok(Some(t)) if t == made => {}
        Ok(there) => {
            // 只往前推：遠端是 `at`（或更舊），X 是它的後代；有人剛推了別的，git 會拒，下一輪重查會退回等 CI。
            // 推之前照樣交給送出前的關口查：X 沒有 AI 寫的新內容（自動併、沒衝突），查到就是哪裡不對，一律停下。
            let p = outbound::Push {
                control,
                repo: Path::new(&ctx.ws.project.path),
                tip: &made,
                branch: &b,
                there: there.as_deref(),
                main: &ctx.ws.project.branch,
                ci: outbound::Ci::MergedMain,
            };
            match outbound::push(ctx.outbound, &p)? {
                Sent::Pushed => {}
                // `MergedMain` 不比，走不到；走到了照樣不推。
                Sent::CiUnseen(files) => {
                    return Ok(Step::done(broken(format!(
                        "併好主分支要推上去前發現改到你沒看過的 {}，不推",
                        files.join("、")
                    ))));
                }
                Sent::Hit(found) => {
                    return Ok(Step::done(broken(format!(
                        "併好主分支要推上去前{}（這一版是程式自動併的，不該有 AI 寫的新內容），不推；看過後按重試",
                        outbound::say_found(&found)
                    ))));
                }
                Sent::Error(why) | Sent::Timeout(why) => {
                    return Ok(Step::done(broken(format!(
                        "併好主分支要推上去前查金鑰沒做完，不推：{why}"
                    ))));
                }
                Sent::Flaky(why) => return Ok(Step::Flaky(why)),
            }
        }
    }
    mark("merge:pushed")?;
    Ok(Step::Wait)
}

/// 算 `at` 跟主分支那個提交 `m` 合起來的樣子：沒衝突回那份內容；文字衝突交給 AI（`conflict`），別種衝突停下。
/// 合併（`catch_up`）與等檢查（`wait_conflict.rs`）兩格共用。
pub(super) fn both_changed(
    ctx: &Ctx,
    at: &str,
    prev: Option<&str>,
    m: &str,
    theirs: Option<&str>,
    mark: Mark,
) -> Result<Result<String, Step>, String> {
    let control = &ctx.ws.control;
    // 不從舊的那一版另做一個：做出來的推不上去，還會蓋掉 `carried` 讓推上去的那一版不再被認成自己併的。
    if let Some(step) = remote_ahead(control, at)? {
        return Ok(Err(step));
    }
    let merged = merge_tree(control, at, m)?;
    if !merged.other.is_empty() {
        let said: Vec<String> = merged.other.iter().map(|(p, k)| say_other(p, k)).collect();
        return Ok(Err(Step::done(broken(format!(
            "跟主分支的衝突 AI 解不了（{}），請自己處理後按重試",
            said.join("；")
        )))));
    }
    if !merged.text.is_empty() {
        return conflict(ctx, at, prev, m, &merged, theirs, mark).map(Err);
    }
    Ok(Ok(merged.tree))
}

/// 遠端分支已經比 GitHub 回的那一版 `at` 新（剛推完、GitHub 還沒換過來）：回「等一輪」讓它追上；沒有回 `None`。
/// 併主分支、解衝突、收別人的提交（`take_in.rs`）動手之前都先問。
pub(super) fn remote_ahead(control: &Path, at: &str) -> Result<Option<Step>, String> {
    let Some(b) = crate::workspace::branch(control)? else {
        return Ok(None);
    };
    Ok(match remote_head(control, &b) {
        Err(e) => Some(Step::Flaky(e)),
        Ok(Some(t)) if t != at && have(control, &t)? && is_ancestor(control, at, &t)? => {
            Some(Step::Wait)
        }
        Ok(_) => None,
    })
}

/// 控制程式那份換到 `to`（比對舊值，重來不會換兩次），檔跟著換。舊的要是 `at` 的祖先或就是 `at`、
/// 或上一次自己併的那個（`prev`，`refs/foreman/carried` 指的）而且它的第一個上一個是 `at` 或 `at` 的祖先
/// （還沒推上去、主分支在推之前又動了，丟掉它）；都不是回停下：控制程式那份有沒推上去的別的提交
/// （例如取回存了還沒推，就算它也有兩個上一個），換掉就丟了（`can_point`）。
///
/// AI 那份要跟著換：`merging` 是跟主分支哪一版合到一半、帶衝突記號的內容；沒有就換成 `to` 的內容，舊的 `merging` 刪掉。
/// 這裡只記記號，叫的一方接著換檔、換完刪 `placing`。
/// 記號先記、檔後換，不能倒過來：換檔做不成、你按〔送回去修〕時，下一個 AI 開始前照 `ai-tree` 換檔。那時它還是舊的，
/// AI 就看不到衝突，或把別人的改動倒退回去。檔換完了沒，看 `placing`。
/// 記號跟 HEAD 一次換完：分開寫、停在中間，取回不是一直說沒跟上，就是照舊的內容存。
/// `to` 不是 `at` 就是自己併主分支做出的那一版，`carried` 也在這一次記；停下時不動它。
///
/// `theirs` 是跟著進來的最後一個別人的提交，記成 `REF_TAKEN`。也要一次換：分支先換、停在還沒記，你按〔送回去修〕又從 PR 拿掉它，推分支那格認不出來。
/// 對不上而停下時不記：之前記的那個可能正是你拿掉的，蓋掉就認不出來。
/// 併主分支與解衝突的給它自己、不給 PR 那一版：你只是把 PR 退回較早一版（它還在）時不算拿掉。
pub(super) fn point_head(
    control: &Path,
    at: &str,
    prev: Option<&str>,
    to: &str,
    merging: Option<(&str, &str)>,
    theirs: Option<&str>,
    mark: Mark,
) -> Result<Option<Step>, String> {
    let old = head(control)?;
    if old != to {
        if !can_point(control, at, prev)? {
            // PR 停在這份較早的一版：重試不會變，直接寫出路。
            // 有衝突的（`merging`）按〔送回去修〕會停在等檢查（`wait_conflict.rs`）；GitHub 還沒算出衝突、檢查又是綠的，才會先到合併卡。
            let way = if !is_ancestor(control, at, &old)? {
                "；看過 PR 上的提交再按重試"
            } else if merging.is_some() {
                "：PR 停在較早的一版，又跟主分支衝突，重試也一樣。按〔送回去修〕會停在等檢查，再照那裡寫的做；停在合併卡的話，再按一次〔合併〕、〔送回去修〕。卡片上面列出你說過的話時，按一次〔送回去修〕就直接交給 AI，那句要寫要不要留 PR 上拿掉的那段"
            } else {
                "：PR 停在較早的一版，重試也一樣。按〔送回去修〕，回到合併卡再按〔退回去修〕寫一句接下來要怎麼改（PR 上拿掉過別人的提交，就寫要不要留那段），AI 會從控制程式最新的那一版接著做。卡片上面列出你說過的話時，按一次〔送回去修〕就直接交給 AI"
            };
            return Ok(Some(Step::done(broken(format!(
                "控制程式那份（{}）跟 PR 現在那一版（{}）對不上，先不併主分支{way}",
                short(&old),
                short(at)
            )))));
        }
        // 取回那格記的一定在換過去之前的歷史裡（壓成一顆時跟著換，`push.rs` 的 `finish`）。不在就不是它記的：刪掉、全部重審，不然剛收進來、沒審過的會算成審過。
        if let Some(c) = read_ref(control, REF_COLLECTED)?
            && !(have(control, &c)? && is_ancestor(control, &c, &old)?)
        {
            drop_ref(control, REF_COLLECTED)?;
        }
    }
    let clean = tree_of(control, to)?;
    let tree = merging.map_or(clean.as_str(), |(_, tree)| tree);
    // `placing` 排第一個：git 照順序寫檔，寫到一半斷電時有它，下一個 AI 開始前就會換完。
    let mut sets = vec![(REF_PLACING, to), (REF_AI_HEAD, to), (REF_AI_TREE, tree)];
    // 不是對齊 `at`，就是自己併主分支做出的那一版：跟 HEAD 同一次記，停在中間才不會認不得現在停著的這一版。
    if to != at {
        sets.push((REF_CARRIED, to));
    }
    let moved = format!("{to} {old}");
    if old != to {
        sets.push(("HEAD", &moved));
    }
    sets.extend(merging.map(|(m, _)| (REF_MERGING, m)));
    sets.extend(theirs.map(|c| (REF_TAKEN, c)));
    let drops: &[&str] = if merging.is_some() {
        &[]
    } else {
        &[REF_MERGING]
    };
    swap_refs(control, &sets, drops)?;
    mark("merge:advanced")?;
    Git::local(control).args(["reset", "-q", "--hard"]).run()?;
    Git::local(control).args(["clean", "-ffdq"]).run()?;
    Ok(None)
}

/// 控制程式那份換到 `at` 會不會丟掉沒推的東西：不會是真的。自己併的那個只看形狀認不出是誰做的，所以看 `carried`（`prev`）。
pub(super) fn can_point(control: &Path, at: &str, prev: Option<&str>) -> Result<bool, String> {
    let old = head(control)?;
    let mine = match parents(control, &old)?.first() {
        Some(first) if prev == Some(old.as_str()) => is_ancestor(control, first, at)?,
        _ => false,
    };
    Ok(is_ancestor(control, &old, at)? || mine)
}

/// 文字衝突：控制程式那份對齊 `at`，記好 AI 那份從哪個提交開始、跟主分支哪個提交合到一半、放進去的內容，
/// 再把帶記號的內容放進 AI 那份，交回「衝突」。被砍重來整段重算，結果一樣。
fn conflict(
    ctx: &Ctx,
    at: &str,
    prev: Option<&str>,
    m: &str,
    merged: &Merged,
    theirs: Option<&str>,
    mark: Mark,
) -> Result<Step, String> {
    let control = &ctx.ws.control;
    let (tree, files) = (&merged.tree, &merged.text);
    if let Some(stop) = point_head(control, at, prev, at, Some((m, tree)), theirs, mark)? {
        return Ok(stop);
    }
    mark("merge:placing")?;
    put_back(control, &ctx.ws.ai, tree)?;
    mark("merge:placed")?;
    delete_ref(control, REF_PLACING)?;
    mark("merge:conflict")?;
    let mut listed: Vec<&str> = files.iter().take(MAX_LISTED).map(String::as_str).collect();
    let more = files.len().saturating_sub(MAX_LISTED);
    let more = if more > 0 {
        format!(" 等 {} 個", files.len())
    } else {
        String::new()
    };
    listed.sort_unstable();
    Ok(Step::done(ProgramOutcome::Conflict {
        reason: format!(
            "跟主分支衝突的檔：{}{more}；檔裡有 {} 記號，讀懂兩邊後改成對的樣子（主分支那一版是 {}）",
            listed.join("、"),
            MARKERS[0].trim_end(),
            short(m)
        ),
        pr: None,
    }))
}
