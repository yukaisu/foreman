//! PR 一個檢查都沒有時，看這個專案在 GitHub 上是不是真的沒有自動檢查：等檢查（`wait_ci`）與合併（`merge`）共用。
//! 真的沒有的，才准拿這台電腦的檢查結果代替（`local_pass.rs` 的 `Gap::NoChecks`）；有的、看不清楚的一律當成有，照舊停下。
//!
//! 照順序看，任一項成立就當成有（`tests/github_no_checks.rs` 每一項各有一列，兩格都跑）：
//! 1. PR 這一版不在這台電腦上，看不到它有什麼檔。
//! 2. 主分支或 PR 這一版有 `.github/workflows/`，或讀不到。
//! 3. 主分支最新那個提交、或這張 PR 你同意合的那幾版（合併那格才有），在 GitHub 上有任何檢查結果：用別家檢查服務的專案
//!    沒有第 2 項那個資料夾；前一版檢查過的，剛併進主分支的新版只是還沒出現。回應看不懂也算有。
//!
//! 問 GitHub 時斷線不算有也不算沒有：整輪重試（`retrying`），一直問不到就停下。
//! 不做成專案設定：設定 AI 也改得到，它可以替有自動檢查的專案把檢查關掉。答案不記，每輪重問：主分支可能剛加了檢查。
//! 不看 GitHub 的 check-suites：裝了 App 的專案會先排一筆、永遠不跑，沒有檢查的也會有。
//!
//! 保護不到（都仍要這台電腦整套過了才合）：別家的服務只檢查 PR、不檢查主分支，又剛好壞掉、等滿時間都沒回報；
//! 會檢查主分支的，最新那個提交剛進來還沒回報、或標題寫了跳過檢查，PR 上又一直沒出現。這兩種會當成沒有。
//! GitHub Pages 這類內建功能可能在主分支留檢查結果（沒查證）：會當成有、停下。

use super::{Ctx, Step, gh_json, have};
use crate::workspace::git::Git;
use crate::workspace::{git_dir, main_ref, read_ref};
use serde_json::Value;

/// GitHub 放自動檢查設定的資料夾。
const WORKFLOWS: &str = ".github/workflows";

pub(super) enum Look {
    /// 這個專案在 GitHub 上沒有自動檢查。
    None,
    /// 有，或看不清楚：帶停下時接在「一個檢查都沒有，不算過：」後面的整句。
    Has(&'static str),
}

const NOT_HERE: &str =
    "PR 這一版不在這台電腦上，看不出專案有沒有自動檢查。到 PR 頁看檢查為什麼沒跑，跑起來再按重試";
const WORKFLOWS_THERE: &str =
    "這個專案有 .github/workflows/，應該要有檢查。到 PR 頁看檢查為什麼沒跑，跑起來再按重試";
const UNREADABLE: &str = "讀不到 .github/workflows/，看不出專案有沒有自動檢查，先當成有。到 PR 頁看檢查為什麼沒跑，跑起來再按重試";
const MAIN_CHECKED: &str = "主分支最新那一版在 GitHub 上有檢查結果，PR 應該也要有。到 PR 頁看檢查為什麼沒跑，跑起來再按重試";
const PR_CHECKED: &str = "這張 PR 前一版在 GitHub 上有檢查結果，這一版應該也要有。到 PR 頁看檢查為什麼沒跑，跑起來再按重試";
const NOT_UNDERSTOOD: &str = "看不懂 GitHub 回的檢查清單，看不出專案有沒有自動檢查，先當成有。到 PR 頁看檢查為什麼沒跑，跑起來再按重試";

/// 見檔頭。`at` 是 PR 現在那一版；你同意合的那幾版從派工單拿（等檢查那格沒有）。不自己抓主分支，叫的一方先抓：合併那格這一輪已經抓過、比過祖先，再抓會拿到還沒併進來的。
pub(super) fn look(ctx: &Ctx, at: &str) -> Result<Result<Look, Step>, String> {
    let has = |why| Ok(Ok(Look::Has(why)));
    let control = &ctx.ws.control;
    if !git_dir(control).is_dir() || !have(control, at)? {
        return has(NOT_HERE);
    }
    let main = main_ref(&ctx.ws.project.branch);
    for rev in [main.as_str(), at] {
        // 資料夾不在是「成功、什麼都沒印」。讀不到不往外丟：丟出去會變成這一格出錯，說不出原因。
        let out = Git::local(control)
            .args(["ls-tree", "-z", rev, "--", WORKFLOWS])
            .output();
        match out {
            Ok(o) if o.code == 0 && o.stdout.is_empty() => {}
            Ok(o) if o.code == 0 => return has(WORKFLOWS_THERE),
            _ => return has(UNREADABLE),
        }
    }
    let Some(tip) = read_ref(control, &main)? else {
        return has(UNREADABLE);
    };
    let before = (ctx.gh_order.approved.iter()).filter(|h| *h != at);
    let asks = std::iter::once((&tip, MAIN_CHECKED)).chain(before.map(|h| (h, PR_CHECKED)));
    for (sha, checked) in asks {
        for path in ["check-runs?per_page=1", "status"] {
            let said = match gh_json(ctx.gh.api(&format!("commits/{sha}/{path}"))) {
                Ok(v) => v,
                Err(step) => return Ok(Err(step)),
            };
            match said.get("total_count").and_then(Value::as_u64) {
                Some(0) => {}
                Some(_) => return has(checked),
                None => return has(NOT_UNDERSTOOD),
            }
        }
    }
    Ok(Ok(Look::None))
}
