//! 放棄的收尾要推東西之前，問這個 repo 除了你還有沒有別人看得到（`workspace/tidy.rs` 的 `keep_branch`）。
//! 別人看得到的，沒做完的程式碼改存成這台的檔、不推：推上去收不回來，存在這台隨時可以再推。
//!
//! 「只有你看得到」＝私人（`visibility` 是 `private`）、協作者剛好 1 個、沒有邀請中的人，三樣都答得出來才算。
//! 依序問 repo 本身、協作者、邀請；前一個答得出「別人看得到」就不往下問（不是管理員的 repo 問邀請回 HTTP 403，
//! 照這個順序，那種 repo 走不到邀請那一問）。協作者清單在組織的 repo 也會把有權限的成員全列進去（12-31 試過）。
//! 只看 `private` 不夠：企業版的「內部」repo 也是 `true`。
//!
//! 回錯：沒登入、沒裝 `gh` → 再試（叫的一方照現成的字寫）；GitHub 回 HTTP 403、404 → 當成別人看得到（查不出來）；
//! 其他（連不上、5xx、429）→ 再試；回應看不懂 → 當成別人看得到（查不出來）。
//! 每次放棄當場問、不記住：repo 隨時可能改成公開或加人。
//! 誰能叫：`Gh::who_sees` 只准這個檔叫，`seen_by_others` 只准 `tidy.rs` 叫（`tests/only_outbound_sends.rs` 守）。

use super::{Step, gh_ok};
use crate::github::gh::{Gh, SeenAsk};
use serde_json::Value;

/// 問完的結果。叫的一方照種類做事，不比對文字。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    /// 別人看得到（或查不出來，一律當成看得到）：存這台、不推。
    Others(Why),
    /// 只有你看得到：照推。
    OnlyYou,
    /// 這次問不到：不推、不存，晚點再問。
    Retry(Later),
}

/// 為什麼這次問不到。叫的一方換成 `Step`，照現成的字寫（沒登入會叫你跑 gh auth login）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Later {
    LoggedOut,
    NoGh,
    /// 連不上、5xx、429 這類：`gh` 的原因。
    Flaky(String),
}

impl From<Later> for Step {
    fn from(l: Later) -> Step {
        match l {
            Later::LoggedOut => Step::LoggedOut,
            Later::NoGh => Step::NoGh,
            Later::Flaky(why) => Step::Flaky(why),
        }
    }
}

/// 為什麼當成別人看得到：決定那句括號寫什麼。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// GitHub 答得出來：公開、內部、不止一個帳號、有邀請中的。
    Seen,
    /// GitHub 回沒權限查、找不到、看不懂的回應，或遠端不在 GitHub。
    Unknown,
}

impl Why {
    /// 存這台那句括號裡的字。
    pub fn say(self) -> &'static str {
        match self {
            Why::Seen => "這個專案別人也看得到",
            Why::Unknown => "查不出這個專案誰看得到",
        }
    }
}

/// 見檔頭。
pub fn seen_by_others(gh: &Gh) -> Seen {
    let repo = match ask(gh, SeenAsk::Repo) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let private = repo["private"].as_bool();
    match repo["visibility"].as_str() {
        Some("private") if private == Some(true) => {}
        Some("public" | "internal" | "private") => return Seen::Others(Why::Seen),
        _ => return Seen::Others(Why::Unknown),
    }
    let people = match ask(gh, SeenAsk::Collaborators) {
        Ok(v) => v,
        Err(s) => return s,
    };
    match people.as_array().map(Vec::len) {
        Some(1) => {}
        Some(n) if n > 1 => return Seen::Others(Why::Seen),
        // 一個都沒有（連你自己都不在）或不是清單：看不懂。
        _ => return Seen::Others(Why::Unknown),
    }
    let invited = match ask(gh, SeenAsk::Invitations) {
        Ok(v) => v,
        Err(s) => return s,
    };
    match invited.as_array().map(Vec::len) {
        Some(0) => Seen::OnlyYou,
        Some(_) => Seen::Others(Why::Seen),
        None => Seen::Others(Why::Unknown),
    }
}

/// 問一條、讀成 JSON；問不到或答得出「查不出來」的直接回最後結果。
fn ask(gh: &Gh, what: SeenAsk) -> Result<Value, Seen> {
    let asked = gh.who_sees(what);
    // 整段錯誤訊息都看：`gh` 有時在 HTTP 那行前面先印一行警告，`gh_ok` 只留第一行。
    if let Ok(o) = &asked
        && o.code != 0
        && refused(&o.stderr)
    {
        return Err(Seen::Others(Why::Unknown));
    }
    let out = match gh_ok(asked) {
        Ok(out) => out,
        Err(Step::Flaky(why)) => return Err(Seen::Retry(Later::Flaky(why))),
        Err(Step::LoggedOut) => return Err(Seen::Retry(Later::LoggedOut)),
        Err(Step::NoGh) => return Err(Seen::Retry(Later::NoGh)),
        // `gh_ok` 只回上面三種。
        Err(Step::Wait | Step::Done(_)) => return Err(Seen::Retry(Later::Flaky(String::new()))),
    };
    serde_json::from_str(&out.stdout).map_err(|_| Seen::Others(Why::Unknown))
}

/// GitHub 明白說沒權限查、找不到（`gh` 把 HTTP 狀態碼寫在錯誤訊息裡，沒有別的地方讀得到）。
fn refused(why: &str) -> bool {
    why.contains("HTTP 403") || why.contains("HTTP 404")
}
