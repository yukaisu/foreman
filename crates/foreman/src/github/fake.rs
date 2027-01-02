//! 假 GitHub（`foreman fake-gh`，`gh.rs` 的 `Mode::Fake` 直接叫 `run`）：測試與 `foreman run --github fake` 用，跟 `fake-ai` 一樣算正式程式。
//! 只演控制程式用到的九種：`pr list`、`pr create`、`pr edit`、`pr comment`、`pr view`、`pr merge`、`pr close`（放棄後的收尾）、
//! `issue view <號> --json state,url`（號碼是 PR 時照真的 gh：成功，網址是 `/pull/`）、
//! `api <路徑>`（只讀；路徑不含 `repos/<repo>/`，只有問專案本身的 `repos/<repo>`（`Gh::visibility`）例外；回什麼由測試寫在 `Faults::api`；沒寫時只演一顆提交的檢查數，見 `counted`）。
//! 另有問誰看得到這個 repo 的 `who_sees`（`Gh::who_sees`，回什麼看 `Faults::seen`）。
//! 另有只讀的入口 `peek`（`Gh::peek_until` 設了時走，工人在 AI 起來之前問一次用）：在狀態的複本上演，不動任何東西。
//!
//! 欄位名與旗標照這台機器的 gh 2.106（12-18 對過 `gh pr view --help` 的 JSON FIELDS、`gh pr list --help`、`gh pr create --help`）；
//! 真的長相存在 `tests/fixtures/gh/`，`tests/github_actions.rs` 拿假的輸出跟它比欄位。對不上以真的為準。
//!
//! 狀態存一個 JSON 檔：旁邊一個 `.lock` 檔用 `File::lock` 鎖住再讀改寫（好幾件工作會同時叫），寫入先寫暫存檔再改名。
//! PR 的分支內容看假遠端（本機的光禿 repo）：`headRefOid` 是那條分支現在那一顆，合併在假遠端上真的算
//! （`merge-tree` → `commit-tree` → `update-ref`，git 走 `workspace/git.rs` 的 `Git::fake_remote`）。
//! 合併照真的行為查 `--match-head-commit`：PR 現在那一版不是它就回錯、不合。
//!
//! PR 跟主分支衝突時照 GitHub 的規矩不跑檢查：那一版沒在不衝突時被看過，檢查清單就是空的（`State::ran`）。
//!
//! 可演的毛病（`Faults`，測試直接改狀態檔）：前 N 次回錯、沒登入（結束碼 4）、某顆提交的 CI 紅／沒有檢查／全部跳過／一直在跑、
//! 接下來第一次被查的 N 個提交 CI 紅（事先不知道編號的提交用，例如合併那格自己併主分支做出的）、
//! `headRefOid` 慢 N 次才換、查完到合併之間多一顆提交、合併要排隊、`mergeable` 先回 N 次 UNKNOWN、CONFLICTING 或 MERGEABLE、
//! GitHub 讓不讓合（`mergeStateStatus`）、專案的規則不准合、留言送了清單卻沒列、檢查清單與 `api` 的回應照抄真的 GitHub（沒開機器、重跑到一半這種）。

use crate::engine::program::github::body::CLOSING_WORDS;
use crate::workspace::git::Git;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::gh::{GhOut, NOT_LOGGED_IN, SeenAsk};

/// 整份狀態。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub prs: Vec<FakePr>,
    #[serde(default)]
    pub faults: Faults,
    /// 每次會改東西的呼叫照順序記一筆：`opened <號>`、`edited <號>`、`commented <號>`、`merged <號>`、`closed <號>`。數「開了幾張、合了幾次」用（不寫成 create 這類開頭：store_single_writer 會當成 SQL）。
    #[serde(default)]
    pub calls: Vec<String>,
    /// 每次 `api` 的路徑照順序記一筆。數「同一件事問了幾次」用。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<String>,
    /// 抓檢查的紀錄時給的時限（毫秒），照順序記一筆。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log_limits: Vec<u64>,
    /// 哪幾版跑過檢查：PR 跟主分支衝突時 GitHub 不跑檢查，所以沒在不衝突時被看過的那一版查不到任何檢查。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub ran: BTreeSet<String>,
    /// 工作單：號碼 → `OPEN`、`CLOSED`。合併時照 PR 內文與提交訊息關（`closes`）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub issues: BTreeMap<i64, String>,
    /// 只讀的那幾次（`peek`）照順序記一筆指令，與給的剩餘時限（毫秒）。只有這兩欄會被 `peek` 改到。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peeked: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peek_limits: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FakePr {
    pub repo: String,
    pub number: i64,
    pub head_ref: String,
    pub base: String,
    pub title: String,
    pub body: String,
    /// `OPEN`、`CLOSED`、`MERGED`（跟 gh 的 `state` 一樣大寫）。
    pub state: String,
    /// 合併時 PR 那一版（合併後 `headRefOid` 回它）。
    #[serde(default)]
    pub merged_head: Option<String>,
    /// 上次回的 `headRefOid` 與已經慢了幾次（`Faults::lag`）。
    #[serde(default)]
    pub shown: Option<String>,
    #[serde(default)]
    pub lagged: u32,
    /// 留言，舊的在前。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<String>,
}

/// 某顆提交上的 CI 長什麼樣。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ci {
    #[default]
    Green,
    Red,
    /// 一個檢查都沒有。
    None,
    /// 全部跳過（例如草稿時那一輪）。
    Skipped,
    /// 一直在跑。
    Running,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Faults {
    /// 接下來幾次呼叫回錯（結束碼 1，學斷線）。
    #[serde(default)]
    pub fail_next: u32,
    /// 接下來每次呼叫照順序回一句錯（結束碼 1），用完照常；排在 `fail_next` 前面。看重試時每次的錯對不對得上用。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fail_with: Vec<String>,
    /// 沒登入：每次都回結束碼 4。
    #[serde(default)]
    pub logged_out: bool,
    /// 每顆提交的 CI；沒列的照 `ci_default`。
    #[serde(default)]
    pub ci: BTreeMap<String, Ci>,
    #[serde(default)]
    pub ci_default: Ci,
    /// 接下來第一次被查 CI、`ci` 裡還沒列的幾個提交記成紅（之後查它一直是紅）。
    #[serde(default)]
    pub red_next_new: u32,
    /// 分支換了一版之後，`headRefOid` 還回舊的幾次。
    #[serde(default)]
    pub lag: u32,
    /// 下一次合併前一刻往 PR 分支多推一顆提交（只一次）。
    #[serde(default)]
    pub sneak_on_merge: bool,
    /// 這個 repo 要排隊合併。
    #[serde(default)]
    pub merge_queue: bool,
    /// 接下來幾次 `mergeable` 回 `UNKNOWN`（GitHub 還在算）。
    #[serde(default)]
    pub unknown_mergeable: u32,
    /// 接下來幾次 `mergeable` 硬說 `CONFLICTING`（GitHub 還沒算完新的那一版）。
    #[serde(default)]
    pub say_conflict: u32,
    /// 接下來幾次 `mergeable` 硬說 `MERGEABLE`（GitHub 跟本機算的不一樣：本機算有衝突、它說可以合）。
    #[serde(default)]
    pub say_mergeable: u32,
    /// 某顆提交的 `statusCheckRollup` 原樣；有列的不看 `ci`。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rows: BTreeMap<String, Value>,
    /// `api` 的路徑 → 照順序回的回應；`null` 是斷線一次，字串照原文回，`{"error": …}` 是回那句錯（抓紀錄時句子是 `SLOW` 就當成等不到），剩最後一個就一直回它。沒列的照 `counted`，再沒有回 HTTP 404。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub api: BTreeMap<String, Vec<Value>>,
    /// `mergeStateStatus` 照順序回的字，剩最後一個就一直回它；沒給時照那一版有沒有檢查：有是 `UNSTABLE`（有檢查沒過、但沒擋合併），一個都沒有是 `CLEAN`。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merge_state: Vec<String>,
    /// 接下來幾次合併說專案的規則不准（`gh` 對每一種規則印的都是同一句）。
    #[serde(default)]
    pub policy: u32,
    /// `reviewDecision` 回的字：空的是不用審，`REVIEW_REQUIRED` 要有人審過、`CHANGES_REQUESTED` 審的人要求修改。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub review: String,
    /// 接下來幾次列 PR 回錯（斷線），別的照常：列 PR 排在查 PR 後面，用 `fail_next` 演不到它。
    #[serde(default)]
    pub list_down: u32,
    /// 查工作單一律回錯（斷線），別的照常：查單排在查 PR 後面，用 `fail_next` 演不到它。
    #[serde(default)]
    pub issue_down: bool,
    /// 接下來幾次 `pr view` 的 `title` 是空的。
    #[serde(default)]
    pub no_title: u32,
    /// 留言收了，`comments` 卻一直不列。
    #[serde(default)]
    pub hide_comments: bool,
    /// 只讀的那幾次（`peek`）一律回錯：`SLOW` 演等不到，別的字照原文回結束碼 1。不會被用掉。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peek_fault: Option<String>,
    /// 問誰看得到這個 repo 的三條（`Gh::who_sees`）各回什麼：鍵是 `repo`、`collaborators`、`invitations`。
    /// 值照 `api` 的寫法（`null` 斷線、字串照原文、`{"error": …}` 回那句錯），多一種 `{"error": …, "code": 4}` 指定結束碼。
    /// 沒列的演「私人、一個帳號、沒邀請」。只有這一格管這三條：`fail_next`、`fail_with`、`logged_out` 不套用（那幾格已經用在關 PR）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seen: BTreeMap<String, Value>,
}

/// 讀狀態檔；不在是空的。
pub fn read(state: &Path) -> Result<State, String> {
    match std::fs::read_to_string(state) {
        Ok(t) => serde_json::from_str(&t)
            .map_err(|e| format!("假 GitHub 的狀態檔讀不懂 {}：{e}", state.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(format!("讀不了假 GitHub 的狀態檔 {}：{e}", state.display())),
    }
}

/// 鎖住狀態檔、讀出來交給 `f` 改、寫回去。`f` 的回傳原樣交回。
pub fn with_state<T>(state: &Path, f: impl FnOnce(&mut State) -> T) -> Result<T, String> {
    let lock_path = lock_path(state);
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("開不了假 GitHub 的鎖檔 {}：{e}", lock_path.display()))?;
    lock.lock()
        .map_err(|e| format!("鎖不住假 GitHub 的狀態檔：{e}"))?;
    let mut s = read(state)?;
    let out = f(&mut s);
    write(state, &s)?;
    drop(lock);
    Ok(out)
}

fn lock_path(state: &Path) -> PathBuf {
    let mut p = state.as_os_str().to_os_string();
    p.push(".lock");
    PathBuf::from(p)
}

fn write(state: &Path, s: &State) -> Result<(), String> {
    let mut tmp = state.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    let fail = |e: std::io::Error| format!("寫不進假 GitHub 的狀態檔 {}：{e}", state.display());
    let mut f = File::create(&tmp).map_err(fail)?;
    f.write_all(text.as_bytes()).map_err(fail)?;
    f.sync_data().map_err(fail)?;
    std::fs::rename(&tmp, state).map_err(fail)
}

/// 演一次 `gh <args> --repo <repo>`。
pub fn run(state: &Path, remote: &Path, repo: &str, args: &[&str], input: &str) -> GhOut {
    match with_state(state, |s| act(s, remote, repo, args, input)) {
        Ok(out) => out,
        Err(e) => fail(1, &e),
    }
}

/// 只讀地演一次（`Gh::peek_until` 設了時走這裡）：只准 `pr view` 與 `api`。在鎖裡只記 `peeked`、`peek_limits`，
/// 再複製一份狀態，之後在複本上演、用完就丟：排好的毛病（`fail_next`、`red_next_new`、`lag`、`faults.api` 的回應）、
/// `calls`、`asked`、`ran` 一樣都不動，之後有人在 `view` 加新的會用掉的毛病也一樣。
/// 不然工人多問的這一次會吃掉測試替後面那幾格排好的毛病。`fail_next` 這類也不看：要演問不到用 `peek_fault`。
pub fn peek(
    state: &Path,
    remote: &Path,
    repo: &str,
    args: &[&str],
    limit: Duration,
) -> Result<GhOut, String> {
    let ms = u64::try_from(limit.as_millis()).unwrap_or(u64::MAX);
    let mut copy = with_state(state, |s| {
        s.peeked.push(args.join(" "));
        s.peek_limits.push(ms);
        s.clone()
    })?;
    let s = &mut copy;
    match s.faults.peek_fault.as_deref() {
        Some(SLOW) => return Err("等不到 gh（假 GitHub 演的）".to_string()),
        Some(why) => return Ok(fail(1, why)),
        None => {}
    }
    if s.faults.logged_out {
        return Ok(fail(
            NOT_LOGGED_IN,
            "To get started with GitHub CLI, please run:  gh auth login",
        ));
    }
    Ok(match args {
        ["pr", "view", n, rest @ ..] => match find(s, repo, n) {
            Some(i) => view(s, remote, i, rest),
            None => fail(1, &format!("no pull requests found for {n}")),
        },
        ["api", path] => api(s, path),
        _ => fail(
            1,
            &format!("只讀的假 GitHub 不演這個指令：{}", args.join(" ")),
        ),
    })
}

/// 演一次問誰看得到（`Gh::who_sees`，見 `Faults::seen`）：`full` 是真的 `gh` 會送的路徑，記進 `asked`。
pub fn who_sees(state: &Path, ask: SeenAsk, full: &str) -> GhOut {
    let key = match ask {
        SeenAsk::Repo => "repo",
        SeenAsk::Collaborators => "collaborators",
        SeenAsk::Invitations => "invitations",
    };
    let answer = with_state(state, |s| {
        s.asked.push(full.to_string());
        s.faults.seen.get(key).cloned()
    });
    let answer = match answer {
        Ok(a) => a.unwrap_or_else(|| match ask {
            SeenAsk::Repo => json!({"visibility": "private", "private": true}),
            SeenAsk::Collaborators => json!([{"login": "you"}]),
            SeenAsk::Invitations => json!([]),
        }),
        Err(e) => return fail(1, &e),
    };
    match answer {
        Value::Null => fail(
            1,
            "error connecting to api.github.com（假 GitHub 演的斷線）",
        ),
        Value::String(text) => ok(text),
        v if v["error"].is_string() => {
            let code = v["code"].as_i64().and_then(|c| i32::try_from(c).ok());
            fail(code.unwrap_or(1), v["error"].as_str().unwrap_or(""))
        }
        v => ok(format!("{v}\n")),
    }
}

/// 抓紀錄等不到的那種錯。
pub const SLOW: &str = "slow";

/// 抓一關的紀錄，記下給的時限；等不到（`SLOW`）跟真的一樣回錯。
pub fn job_log(
    state: &Path,
    remote: &Path,
    repo: &str,
    path: &str,
    limit: Duration,
) -> Result<GhOut, String> {
    let ms = u64::try_from(limit.as_millis()).unwrap_or(u64::MAX);
    with_state(state, |s| s.log_limits.push(ms))?;
    let out = run(state, remote, repo, &["api", path], "");
    match out.stderr.trim_end() {
        SLOW => Err("等不到 gh（假 GitHub 演的）".to_string()),
        _ => Ok(out),
    }
}

fn ok(stdout: String) -> GhOut {
    GhOut {
        code: 0,
        stdout,
        stderr: String::new(),
    }
}

fn fail(code: i32, why: &str) -> GhOut {
    GhOut {
        code,
        stdout: String::new(),
        stderr: format!("{why}\n"),
    }
}

/// `--名字 值` 的值。
fn flag<'a>(args: &[&'a str], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| *a == name)
        .and_then(|i| args.get(i + 1).copied())
}

fn act(s: &mut State, remote: &Path, repo: &str, args: &[&str], input: &str) -> GhOut {
    if s.faults.logged_out {
        return fail(
            NOT_LOGGED_IN,
            "To get started with GitHub CLI, please run:  gh auth login",
        );
    }
    if !s.faults.fail_with.is_empty() {
        let why = s.faults.fail_with.remove(0);
        return fail(1, &why);
    }
    if s.faults.fail_next > 0 {
        s.faults.fail_next -= 1;
        return fail(
            1,
            "error connecting to api.github.com（假 GitHub 演的斷線）",
        );
    }
    match args {
        ["pr", "list", ..] if s.faults.list_down > 0 => {
            s.faults.list_down -= 1;
            fail(
                1,
                "error connecting to api.github.com（假 GitHub 演的斷線）",
            )
        }
        ["pr", "list", rest @ ..] => list(s, remote, repo, rest),
        ["pr", "create", rest @ ..] => create(s, remote, repo, rest, input),
        ["pr", "edit", n, rest @ ..] => match find(s, repo, n) {
            Some(i) if flag(rest, "--body-file") == Some("-") => {
                s.prs[i].body = input.to_string();
                if let Some(title) = flag(rest, "--title") {
                    s.prs[i].title = title.to_string();
                }
                let number = s.prs[i].number;
                s.calls.push(format!("edited {number}"));
                ok(format!("{}\n", url(repo, number)))
            }
            Some(_) => fail(1, "假 GitHub 的 pr edit 只演 --body-file -"),
            None => fail(1, &format!("no pull requests found for {n}")),
        },
        ["pr", "comment", n, "--body-file", "-"] => match find(s, repo, n) {
            Some(i) => {
                s.prs[i].comments.push(input.to_string());
                s.calls.push(format!("commented {n}"));
                ok(format!("{}#issuecomment-1\n", url(repo, s.prs[i].number)))
            }
            None => fail(1, &format!("no pull requests found for {n}")),
        },
        ["pr", "view", n, rest @ ..] => match find(s, repo, n) {
            Some(i) => view(s, remote, i, rest),
            None => fail(1, &format!("no pull requests found for {n}")),
        },
        ["pr", "merge", n, rest @ ..] => match find(s, repo, n) {
            Some(i) => merge(s, remote, i, rest, input),
            None => fail(1, &format!("no pull requests found for {n}")),
        },
        // 照真的 gh：開著的關掉；已經關著的照樣成功；已經合併的回錯。不刪分支。
        ["pr", "close", n] => match find(s, repo, n) {
            Some(i) => match s.prs[i].state.as_str() {
                "OPEN" => {
                    s.prs[i].state = "CLOSED".to_string();
                    let number = s.prs[i].number;
                    s.calls.push(format!("closed {number}"));
                    ok(String::new())
                }
                "CLOSED" => ok(String::new()),
                _ => fail(
                    1,
                    &format!("X Pull request #{n} can't be closed because it was already merged"),
                ),
            },
            None => fail(1, &format!("no pull requests found for {n}")),
        },
        ["issue", "view", n, "--json", "state,url"] => issue(s, repo, n),
        ["api", path] => api(s, path),
        _ => fail(1, &format!("假 GitHub 不演這個指令：{}", args.join(" "))),
    }
}

fn url(repo: &str, number: i64) -> String {
    format!("https://github.com/{repo}/pull/{number}")
}

fn find(s: &State, repo: &str, n: &str) -> Option<usize> {
    let n: i64 = n.parse().ok()?;
    s.prs.iter().position(|p| p.repo == repo && p.number == n)
}

/// 假遠端上某條分支現在那一顆；不在是 `None`。
fn branch_head(remote: &Path, b: &str) -> Option<String> {
    Git::fake_remote(remote)
        .args(["rev-parse", "--verify", "-q"])
        .arg(format!("refs/heads/{b}"))
        .output()
        .ok()
        .filter(|o| o.code == 0)
        .map(|o| o.line())
}

/// PR 現在那一版：合併過的是合併時那一版，其他看分支。
fn actual_head(remote: &Path, pr: &FakePr) -> String {
    match &pr.merged_head {
        Some(h) => h.clone(),
        None => branch_head(remote, &pr.head_ref).unwrap_or_default(),
    }
}

/// 回給呼叫的一方的 `headRefOid`：分支換了之後慢 `lag` 次才換（學 GitHub 剛推完那幾秒）。
fn shown_head(s: &mut State, remote: &Path, i: usize) -> String {
    let lag = s.faults.lag;
    let actual = actual_head(remote, &s.prs[i]);
    let pr = &mut s.prs[i];
    match &pr.shown {
        Some(old) if *old != actual && pr.lagged < lag => {
            pr.lagged += 1;
            old.clone()
        }
        _ => {
            pr.shown = Some(actual.clone());
            pr.lagged = 0;
            actual
        }
    }
}

fn list(s: &mut State, remote: &Path, repo: &str, rest: &[&str]) -> GhOut {
    let head = flag(rest, "--head");
    let want = flag(rest, "--state").unwrap_or("open");
    #[expect(
        clippy::needless_collect,
        reason = "下面走訪時要改 `s`，篩選還借著它，不先收起來編不過"
    )]
    let idx: Vec<usize> = (0..s.prs.len())
        .filter(|&i| s.prs[i].repo == repo && head.is_none_or(|h| s.prs[i].head_ref == h))
        .filter(|&i| want == "all" || s.prs[i].state.eq_ignore_ascii_case(want))
        .collect();
    let rows: Vec<Value> = idx
        .into_iter()
        .rev()
        .map(|i| {
            let head = shown_head(s, remote, i);
            let p = &s.prs[i];
            json!({"baseRefName": p.base, "headRefOid": head, "number": p.number, "state": p.state, "url": url(repo, p.number)})
        })
        .collect();
    ok(format!("{}\n", Value::Array(rows)))
}

fn create(s: &mut State, remote: &Path, repo: &str, rest: &[&str], input: &str) -> GhOut {
    let (Some(head), Some(base), Some(title)) = (
        flag(rest, "--head"),
        flag(rest, "--base"),
        flag(rest, "--title"),
    ) else {
        return fail(1, "假 GitHub 的 pr create 要 --head、--base、--title");
    };
    if flag(rest, "--body-file") != Some("-") {
        return fail(1, "假 GitHub 的 pr create 只演 --body-file -");
    }
    if branch_head(remote, head).is_none() {
        return fail(
            1,
            &format!(
                "pull request create failed: GraphQL: Head sha can't be blank, Base sha can't be blank, No commits between {base} and {head}, Head ref must be a branch (createPullRequest)"
            ),
        );
    }
    if s.prs
        .iter()
        .any(|p| p.repo == repo && p.head_ref == head && p.state == "OPEN")
    {
        return fail(
            1,
            &format!("a pull request for branch \"{head}\" into branch \"{base}\" already exists"),
        );
    }
    // 真的 GitHub 不收沒有新提交的分支（2026-12-23 測試環境抄下來的原文）。
    let nothing_new = Git::fake_remote(remote)
        .args(["merge-base", "--is-ancestor"])
        .arg(format!("refs/heads/{head}"))
        .arg(format!("refs/heads/{base}"))
        .output()
        .is_ok_and(|o| o.code == 0);
    if nothing_new {
        return fail(
            1,
            &format!(
                "pull request create failed: GraphQL: No commits between {base} and {head} (createPullRequest)"
            ),
        );
    }
    let number = s.prs.iter().map(|p| p.number).max().unwrap_or(0) + 1;
    s.prs.push(FakePr {
        repo: repo.to_string(),
        number,
        head_ref: head.to_string(),
        base: base.to_string(),
        title: title.to_string(),
        body: input.to_string(),
        state: "OPEN".to_string(),
        merged_head: None,
        shown: None,
        lagged: 0,
        comments: Vec::new(),
    });
    s.calls.push(format!("opened {number}"));
    ok(format!("{}\n", url(repo, number)))
}

fn issue(s: &State, repo: &str, n: &str) -> GhOut {
    if s.faults.issue_down {
        return fail(
            1,
            "error connecting to api.github.com（假 GitHub 演的斷線）",
        );
    }
    if let Some(i) = find(s, repo, n) {
        let p = &s.prs[i];
        return ok(format!(
            "{}\n",
            json!({"state": p.state, "url": url(repo, p.number)})
        ));
    }
    let state = n.parse().ok().and_then(|n: i64| s.issues.get(&n));
    match state {
        Some(state) => ok(format!(
            "{}\n",
            json!({"state": state, "url": format!("https://github.com/{repo}/issues/{n}")})
        )),
        None => fail(
            1,
            &format!(
                "GraphQL: Could not resolve to an issue or pull request with the number of {n}. (repository.issue)"
            ),
        ),
    }
}

/// 合併時 GitHub 會照這段文字關掉哪幾張單：關鍵字（可帶冒號）空白接 `#數字` 或 `GH-數字`，程式碼字裡的不算。
/// 自己認一次、不叫 `body::quote`：拿它當標準的話，那邊漏包了這裡也跟著看不到。
fn closes(text: &str) -> Vec<i64> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut plain = String::new();
        let mut rest = line;
        while let Some(at) = rest.find('`') {
            plain.push_str(&rest[..at]);
            let run = rest[at..].chars().take_while(|c| *c == '`').count();
            let after = &rest[at + run..];
            // 找下一串剛好一樣長的反引號；沒有就是普通的字。
            let mut from = 0;
            let end = loop {
                let Some(i) = after[from..].find('`').map(|i| i + from) else {
                    break None;
                };
                let k = after[i..].chars().take_while(|c| *c == '`').count();
                if k == run {
                    break Some(i + k);
                }
                from = i + k;
            };
            plain.push(' ');
            rest = &after[end.unwrap_or(0)..];
        }
        plain.push_str(rest);
        let words: Vec<&str> = (plain.split(|c: char| !(c.is_alphanumeric() || c == '#')))
            .filter(|w| !w.is_empty())
            .collect();
        for (i, key) in words.iter().enumerate() {
            if !CLOSING_WORDS.contains(&key.to_ascii_lowercase().as_str()) {
                continue;
            }
            // `-` 也是切開的地方，`GH-12` 是兩個字。
            let number = match &words[i + 1..] {
                [gh, n, ..] if gh.eq_ignore_ascii_case("gh") => Some(*n),
                [n, ..] => n.strip_prefix('#'),
                [] => None,
            };
            out.extend(number.and_then(|n| n.parse::<i64>().ok()));
        }
    }
    out
}

fn api(s: &mut State, path: &str) -> GhOut {
    s.asked.push(path.to_string());
    let answer = match s.faults.api.get_mut(path) {
        Some(left) if left.len() > 1 => Some(left.remove(0)),
        Some(left) => left.first().cloned(),
        None => counted(&s.faults, path),
    };
    match answer {
        None => fail(1, "gh: Not Found (HTTP 404)"),
        Some(Value::Null) => fail(
            1,
            "error connecting to api.github.com（假 GitHub 演的斷線）",
        ),
        // 檢查的紀錄不是 JSON：照原文回。
        Some(Value::String(text)) => ok(text),
        // 指定的錯：`{"error": "gh: … (HTTP 410)"}`。跟真的一樣，標準輸出還是有一小段字。
        Some(v) if v["error"].is_string() => GhOut {
            stdout: "<Error>假 GitHub 演的錯</Error>".to_string(),
            ..fail(1, v["error"].as_str().unwrap_or(""))
        },
        Some(v) => ok(format!("{v}\n")),
    }
}

/// 一顆提交上有幾筆檢查：`check-runs` 照那顆的 `rows`、`ci` 算，舊式狀態（`status`）一律 0 筆。別的路徑回 `None`。
fn counted(faults: &Faults, path: &str) -> Option<Value> {
    let (sha, what) = path.strip_prefix("commits/")?.split_once('/')?;
    let n = match what {
        "check-runs?per_page=1" => checks_of(faults, sha),
        "status" => 0,
        _ => return None,
    };
    Some(json!({"total_count": n}))
}

/// 一顆提交的檢查清單有幾列（`rows`、`ci` 寫的）。
fn checks_of(faults: &Faults, sha: &str) -> usize {
    let ci = faults.ci.get(sha).copied().unwrap_or(faults.ci_default);
    let rows = faults.rows.get(sha).cloned().unwrap_or_else(|| rollup(ci));
    rows.as_array().map_or(0, Vec::len)
}

/// 一顆提交上的檢查，照 gh `statusCheckRollup` 的長相（CheckRun 那種）。
fn rollup(ci: Ci) -> Value {
    let run = |status: &str, conclusion: &str| {
        json!([{"__typename": "CheckRun", "name": "test", "workflowName": "ci",
                "status": status, "conclusion": conclusion}])
    };
    match ci {
        Ci::Green => run("COMPLETED", "SUCCESS"),
        Ci::Red => run("COMPLETED", "FAILURE"),
        Ci::Skipped => run("COMPLETED", "SKIPPED"),
        Ci::Running => run("IN_PROGRESS", ""),
        Ci::None => json!([]),
    }
}

/// 主分支與 PR 分支合不合得起來（`merge-tree` 回 0 是合得起來）；回合起來的內容。
fn merged_tree(remote: &Path, base: &str, head: &str) -> Result<Option<String>, String> {
    let out = Git::fake_remote(remote)
        .args(["merge-tree", "--write-tree", base, head])
        .output()?;
    Ok(match out.code {
        0 => Some(out.line().lines().next().unwrap_or("").to_string()),
        _ => None,
    })
}

/// 開著的 PR 跟主分支衝突、`head` 又沒在不衝突時被看過檢查：GitHub 沒替它跑過。不衝突的記進 `ran`。
fn never_ran(s: &mut State, remote: &Path, i: usize, head: &str) -> bool {
    if s.prs[i].state != "OPEN" || s.ran.contains(head) {
        return false;
    }
    let base = branch_head(remote, &s.prs[i].base).unwrap_or_default();
    if matches!(merged_tree(remote, &base, head), Ok(None)) {
        return true;
    }
    s.ran.insert(head.to_string());
    false
}

fn view(s: &mut State, remote: &Path, i: usize, rest: &[&str]) -> GhOut {
    let fields = flag(rest, "--json").unwrap_or("");
    let head = shown_head(s, remote, i);
    let no_checks = fields.contains("statusCheckRollup")
        && !s.faults.ci.contains_key(&head)
        && !s.faults.rows.contains_key(&head)
        && never_ran(s, remote, i, &head);
    let mut out = serde_json::Map::new();
    for f in fields.split(',').filter(|f| !f.is_empty()) {
        let p = &s.prs[i];
        let v = match f {
            "number" => json!(p.number),
            "url" => json!(url(&p.repo, p.number)),
            "title" if s.faults.no_title > 0 => {
                s.faults.no_title -= 1;
                json!("")
            }
            "title" => json!(p.title),
            "body" => json!(p.body),
            "author" => json!({"login": "Fake-Me"}),
            "state" => json!(p.state),
            "headRefOid" => json!(head),
            "baseRefName" => json!(p.base),
            "headRefName" => json!(p.head_ref),
            "statusCheckRollup" if s.faults.rows.contains_key(&head) => {
                s.faults.rows[&head].clone()
            }
            "statusCheckRollup" if no_checks => json!([]),
            "statusCheckRollup" => {
                if s.faults.red_next_new > 0 && !s.faults.ci.contains_key(&head) {
                    s.faults.red_next_new -= 1;
                    s.faults.ci.insert(head.clone(), Ci::Red);
                }
                let ci = s.faults.ci.get(&head).copied();
                rollup(ci.unwrap_or(s.faults.ci_default))
            }
            "mergeable" => {
                if p.state != "OPEN" {
                    json!("UNKNOWN")
                } else if s.faults.unknown_mergeable > 0 {
                    s.faults.unknown_mergeable -= 1;
                    json!("UNKNOWN")
                } else if s.faults.say_conflict > 0 {
                    s.faults.say_conflict -= 1;
                    json!("CONFLICTING")
                } else if s.faults.say_mergeable > 0 {
                    s.faults.say_mergeable -= 1;
                    json!("MERGEABLE")
                } else {
                    let base = branch_head(remote, &p.base).unwrap_or_default();
                    match merged_tree(remote, &base, &actual_head(remote, p)) {
                        Ok(Some(_)) => json!("MERGEABLE"),
                        Ok(None) => json!("CONFLICTING"),
                        Err(e) => return fail(1, &e),
                    }
                }
            }
            "reviewDecision" => json!(s.faults.review),
            "comments" if s.faults.hide_comments => json!([]),
            "comments" => (p.comments.iter()).map(|c| json!({"body": c})).collect(),
            "mergeStateStatus" => match s.faults.merge_state.as_slice() {
                [] if checks_of(&s.faults, &head) == 0 => json!("CLEAN"),
                [] => json!("UNSTABLE"),
                [last] => json!(last),
                _ => json!(s.faults.merge_state.remove(0)),
            },
            other => return fail(1, &format!("假 GitHub 不演這個欄位：{other}")),
        };
        out.insert(f.to_string(), v);
    }
    ok(format!("{}\n", Value::Object(out)))
}

/// 往分支多推一顆（內容不變、只多一顆提交），學「有人在查完到合併之間往 PR 推了東西」。
fn sneak(remote: &Path, b: &str) -> Result<(), String> {
    let head = branch_head(remote, b).ok_or("分支不在")?;
    let commit = Git::fake_remote(remote)
        .args([
            "commit-tree",
            &format!("{head}^{{tree}}"),
            "-p",
            &head,
            "-m",
            "別人推的",
        ])
        .run()?
        .line();
    Git::fake_remote(remote)
        .args(["update-ref", &format!("refs/heads/{b}"), &commit, &head])
        .run()?;
    Ok(())
}

/// PR 每個提交的（標題, 內文），舊的在前。
fn messages(remote: &Path, base: &str, head: &str) -> Result<Vec<(String, String)>, String> {
    let out = Git::fake_remote(remote)
        .args(["log", "--reverse", "--format=%s%n%b%x00"])
        .arg(format!("{base}..{head}"))
        .run()?;
    Ok((out.nul_split().iter())
        .map(|m| String::from_utf8_lossy(m).trim().to_string())
        .filter(|m| !m.is_empty())
        .map(|m| match m.split_once('\n') {
            Some((title, body)) => (title.to_string(), body.trim().to_string()),
            None => (m, String::new()),
        })
        .collect())
}

fn merge(s: &mut State, remote: &Path, i: usize, rest: &[&str], input: &str) -> GhOut {
    if s.prs[i].state != "OPEN" {
        let n = s.prs[i].number;
        return fail(
            1,
            &format!("Pull request #{n} is not open（{}）", s.prs[i].state),
        );
    }
    if s.faults.merge_queue {
        return fail(
            1,
            "X Pull request is not mergeable: the base branch policy requires a merge queue",
        );
    }
    if s.faults.policy > 0 {
        s.faults.policy -= 1;
        let p = &s.prs[i];
        return fail(
            1,
            &format!(
                "X Pull request {}#{} is not mergeable: the base branch policy prohibits the merge.",
                p.repo, p.number
            ),
        );
    }
    if !rest.contains(&"--squash") {
        return fail(1, "假 GitHub 的 pr merge 只演 --squash");
    }
    if std::mem::take(&mut s.faults.sneak_on_merge)
        && let Err(e) = sneak(remote, &s.prs[i].head_ref)
    {
        return fail(1, &e);
    }
    let p = s.prs[i].clone();
    let head = actual_head(remote, &p);
    if let Some(want) = flag(rest, "--match-head-commit")
        && want != head
    {
        return fail(
            1,
            "GraphQL: Head branch was modified. Review and try the merge again. (mergePullRequest)",
        );
    }
    let Some(base) = branch_head(remote, &p.base) else {
        return fail(1, &format!("主分支 {} 不在遠端", p.base));
    };
    let tree = match merged_tree(remote, &base, &head) {
        Ok(Some(t)) => t,
        Ok(None) => return fail(1, "Pull request is not mergeable: merge conflict"),
        Err(e) => return fail(1, &e),
    };
    let commits = match messages(remote, &base, &head) {
        Ok(c) => c,
        Err(e) => return fail(1, &e),
    };
    // 沒帶 `--subject` 時照專案設定 `COMMIT_OR_PR_TITLE`：只有一個提交用那個提交的標題，不然用 PR 標題。
    let subject = match (flag(rest, "--subject"), &commits[..]) {
        (Some(t), _) => t.to_string(),
        (None, [(one, _)]) => format!("{one} (#{})", p.number),
        (None, _) => format!("{} (#{})", p.title, p.number),
    };
    // 沒帶內文時照專案設定 `COMMIT_MESSAGES`：只有一個提交用它的內文，不然每個提交列一條。
    let text = match (flag(rest, "--body-file"), &commits[..]) {
        (Some("-"), _) => input.to_string(),
        (Some(_), _) => return fail(1, "假 GitHub 的 pr merge 只演 --body-file -"),
        (None, [(_, body)]) => body.clone(),
        (None, all) => (all.iter())
            .map(|(title, body)| format!("* {title}\n\n{body}\n\n"))
            .collect(),
    };
    let message = format!("{subject}\n\n{text}");
    let made = Git::fake_remote(remote)
        .args(["commit-tree", &tree, "-p", &base, "-m", &message])
        .run()
        .and_then(|o| {
            let commit = o.line();
            Git::fake_remote(remote)
                .args([
                    "update-ref",
                    &format!("refs/heads/{}", p.base),
                    &commit,
                    &base,
                ])
                .run()
        });
    if let Err(e) = made {
        return fail(1, &e);
    }
    s.prs[i].state = "MERGED".to_string();
    s.prs[i].merged_head = Some(head);
    // 提交訊息裡的反引號擋不擋得住關單沒有證實：當成擋不住。
    for n in closes(&format!("{}\n{}", message.replace('`', " "), p.body)) {
        if let Some(state) = s.issues.get_mut(&n) {
            *state = "CLOSED".to_string();
        }
    }
    s.calls.push(format!("merged {}", p.number));
    ok(String::new())
}

/// `foreman fake-gh --state <檔> --remote <光禿 repo> --repo <owner/name> <gh 的參數>…`：在終端機演一次，印輸出、回結束碼。
pub fn main(args: &[std::ffi::OsString]) -> u8 {
    let args: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (Some(state), Some(remote), Some(repo)) = (
        flag(&args, "--state"),
        flag(&args, "--remote"),
        flag(&args, "--repo"),
    ) else {
        eprintln!(
            "用法：foreman fake-gh --state <檔> --remote <光禿 repo> --repo <owner/name> <pr list|create|edit|comment|view|merge、issue view> …"
        );
        return crate::exit::BAD_INPUT;
    };
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--state" | "--remote" | "--repo" => i += 2,
            a => {
                rest.push(a);
                i += 1;
            }
        }
    }
    let mut input = String::new();
    if rest.contains(&"-") {
        let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut input);
    }
    let out = run(Path::new(state), Path::new(remote), repo, &rest, &input);
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
    u8::try_from(out.code).unwrap_or(1)
}
