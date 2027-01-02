//! 整支程式叫 `gh`（GitHub 官方的命令列工具）的唯一出口（`tests/only_one_place_runs_gh.rs` 守：`Command::new("gh")` 只准在這個檔）。
//!
//! - 真的：`gh <參數> --repo <owner/name>`（`gh api` 不收 `--repo`，改把 repo 寫進路徑，見 `Gh::api`），關掉會停下來問人的提示、更新通知、顏色與分頁（不然輸出會卡住或夾雜控制字元）。
//!   登入沿用這台機器 `gh auth login` 的那一份。
//! - 假的（`foreman run --github fake`、測試）：同一組參數交給 `fake::run`，在這支程式裡演，不起新的行程。
//!
//! 結束碼照 `gh help exit-codes`：0 成功、1 一般失敗、2 取消、4 沒登入；找不到 `gh` 這裡回 127（`NOT_INSTALLED`）。
//! 這裡不判讀，交給呼叫的一方（`engine/program/github/`）。
//!
//! `peek_until`：工人在 AI 起來之前問一次 PR 現在怎樣（`ci_now.rs`）用的。設了之後每次只用剩下的時間、輸出最多 2 MB，
//! 時間用完不起 `gh`；只准 `pr view` 與 `api`。在假 GitHub 裡「有時限」同時代表「只讀」：走 `fake::peek`，
//! 在狀態的複本上演、什麼都不寫回去（只記問了什麼、給了多少時間）。背景格子叫的不設：時限由那一格管。

use super::fake;
use crate::run_limited::{self, Ran};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// `gh` 說「沒登入」的結束碼。
pub const NOT_LOGGED_IN: i32 = 4;
/// 這台機器找不到 `gh`（起不來、系統說沒這個檔）。不是 `gh` 自己回的，借殼層「找不到指令」的 127，
/// 讓呼叫的一方跟沒登入一樣馬上停：每次重打都一樣，重試到時限只是白等。
pub const NOT_INSTALLED: i32 = 127;

/// 叫真的還是假的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Gh,
    /// 假 GitHub：狀態檔與它當成遠端的那個本機光禿 repo。
    Fake {
        state: PathBuf,
        remote: PathBuf,
    },
}

/// 一個 repo 的 `gh`。
#[derive(Debug, Clone)]
pub struct Gh {
    mode: Mode,
    repo: String,
    /// 只讀、最晚到這一刻（見檔頭）；空的是不設時限。
    peek_until: Option<Instant>,
}

/// 問誰看得到這個 repo 時問哪一條（`Gh::who_sees`）：repo 本身（公開、私人、內部）、協作者（最多列 2 筆就分得出幾個）、
/// 邀請中的（列 1 筆就分得出有沒有）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeenAsk {
    Repo,
    Collaborators,
    Invitations,
}

/// 設了 `peek_until` 時，標準輸出最多收幾個位元組。
const PEEK_MAX: usize = 2 << 20;

/// 跑完的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhOut {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl GhOut {
    /// 錯誤訊息的第一行非空白的（`gh` 常在後面接一段教學）。
    pub fn first_error(&self) -> String {
        let line = self.stderr.lines().map(str::trim).find(|l| !l.is_empty());
        format!(
            "結束碼 {}：{}",
            self.code,
            line.unwrap_or("（沒有錯誤訊息）")
        )
    }
}

impl Gh {
    pub fn new(mode: Mode, repo: &str) -> Gh {
        Gh {
            mode,
            repo: repo.to_string(),
            peek_until: None,
        }
    }

    /// 只讀、最晚問到 `at`（見檔頭）。
    pub fn peek_until(self, at: Instant) -> Gh {
        Gh {
            peek_until: Some(at),
            ..self
        }
    }

    pub fn repo(&self) -> &str {
        &self.repo
    }

    /// 跑一次。`input` 送進標準輸入（`--body-file -`）。起不來回錯；結束碼不是 0 照樣回 `Ok`。
    pub fn call(&self, args: &[&str], input: Option<&str>) -> Result<GhOut, String> {
        match &self.mode {
            Mode::Fake { state, remote } => self.fake(state, remote, args, input.unwrap_or("")),
            Mode::Gh => self.real(args, input, true),
        }
    }

    /// 讀 `repos/<這個 repo>/<path>`。只讀：不收方法與欄位（`tests/only_outbound_sends.rs` 守只有 `no_machine.rs` 與 `no_ci.rs` 叫）。
    pub fn api(&self, path: &str) -> Result<GhOut, String> {
        match &self.mode {
            Mode::Fake { state, remote } => self.fake(state, remote, &["api", path], ""),
            Mode::Gh => {
                let full = format!("repos/{}/{path}", self.repo);
                self.real(&["api", &full], None, false)
            }
        }
    }

    /// 讀 `repos/<這個 repo>`（結尾不能有斜線，有斜線回 404）：跑檢查那格看專案是不是公開的。不收參數，
    /// 拿不去叫別的（`tests/only_outbound_sends.rs` 守只有 `run_checks.rs` 叫）。
    /// 最多等 60 秒、收 64 KB（跟 `checks.sh` 的 `github_will_not` 同一個時限）：平常 1 秒內回幾 KB，上限只防連線卡住時
    /// 跑檢查那格停在這裡；超過就當問不到、整套在這台跑。`may-leave.txt` 常寫等不到時再調大。
    pub fn visibility(&self) -> Result<GhOut, String> {
        let full = format!("repos/{}", self.repo);
        match &self.mode {
            Mode::Fake { state, remote } => {
                Ok(fake::run(state, remote, &self.repo, &["api", &full], ""))
            }
            Mode::Gh => {
                let limit = Some((Duration::from_secs(60), 1 << 16));
                self.start(&["api", &full], None, false, limit)
            }
        }
    }

    /// 問誰看得到這個 repo 的三條路徑之一，不判讀（判讀在 `engine/program/github/seen.rs`）。
    /// 只收 `SeenAsk`、路徑在這裡組（`tests/only_outbound_sends.rs` 守只有 `seen.rs` 叫）。時限同 `visibility`。
    /// 假 GitHub 走 `fake::who_sees`：只看 `Faults::seen`，不吃關 PR 那步排好的毛病。
    pub fn who_sees(&self, ask: SeenAsk) -> Result<GhOut, String> {
        let full = match ask {
            SeenAsk::Repo => format!("repos/{}", self.repo),
            SeenAsk::Collaborators => format!("repos/{}/collaborators?per_page=2", self.repo),
            SeenAsk::Invitations => format!("repos/{}/invitations?per_page=1", self.repo),
        };
        match &self.mode {
            Mode::Fake { state, .. } => Ok(fake::who_sees(state, ask, &full)),
            Mode::Gh => {
                let limit = Some((Duration::from_secs(60), 1 << 16));
                self.start(&["api", &full], None, false, limit)
            }
        }
    }

    /// 讀一關檢查的紀錄。只收關號，路徑在這裡組，拿不去叫別的（`tests/only_outbound_sends.rs` 守只有 `ci_log.rs` 叫）。
    /// 紀錄裡有顏色碼，不帶 `--allow-escape-sequences` 時 `gh` 整份拒絕（2.106 實測）；清掉控制字元由叫的一方做。
    /// 超過 `limit` 回錯。印超過 `max` 個位元組就不再收：`stdout` 會比 `max` 長，叫的一方看長度判太大。
    pub fn job_log(&self, job: u64, limit: Duration, max: usize) -> Result<GhOut, String> {
        let path = format!("actions/jobs/{job}/logs");
        match &self.mode {
            Mode::Fake { state, remote } => fake::job_log(state, remote, &self.repo, &path, limit),
            Mode::Gh => {
                let full = format!("repos/{}/{path}", self.repo);
                let args = ["api", "--allow-escape-sequences", &full];
                self.start(&args, None, false, Some((limit, max)))
            }
        }
    }

    /// 假 GitHub：設了 `peek_until` 走只讀的 `fake::peek`，不然 `fake::run`。
    fn fake(
        &self,
        state: &std::path::Path,
        remote: &std::path::Path,
        args: &[&str],
        input: &str,
    ) -> Result<GhOut, String> {
        match self.peek_until {
            None => Ok(fake::run(state, remote, &self.repo, args, input)),
            Some(at) => {
                let left = peek_left(at, args)?;
                fake::peek(state, remote, &self.repo, args, left)
            }
        }
    }

    /// `repo`：要不要在最後接 `--repo`。沒設 `peek_until` 時不設時限：叫它的都在背景的格子裡，時限由那一格管。
    fn real(&self, args: &[&str], input: Option<&str>, repo: bool) -> Result<GhOut, String> {
        let Some(at) = self.peek_until else {
            return self.start(args, input, repo, None);
        };
        let left = peek_left(at, args)?;
        let out = self.start(args, None, repo, Some((left, PEEK_MAX)))?;
        // 超過的不交給叫的一方去解：解不懂時整份輸出會被當成原因寫出去。
        if out.stdout.len() > PEEK_MAX {
            return Err(format!("gh 的輸出太大（超過 {} MB）", PEEK_MAX >> 20));
        }
        Ok(out)
    }

    /// `most`：最多跑多久、標準輸出最多收幾個位元組；給了就不送輸入。
    fn start(
        &self,
        args: &[&str],
        input: Option<&str>,
        repo: bool,
        most: Option<(Duration, usize)>,
    ) -> Result<GhOut, String> {
        let shown = args.iter().take(2).copied().collect::<Vec<_>>().join(" ");
        let target: &[&str] = if repo { &["--repo", &self.repo] } else { &[] };
        let mut cmd = Command::new("gh");
        cmd.args(args)
            .args(target)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1")
            .env("NO_COLOR", "1")
            .env("GH_PAGER", "cat")
            .env_remove("GH_REPO")
            .stderr(Stdio::piped());
        let ran = match most {
            Some((limit, max)) => run_limited::run_capped(cmd, limit, max),
            None => run_limited::run(cmd, input.map(|t| t.as_bytes().to_vec()), None),
        };
        let out = match ran {
            Ok(Ran::Done(out)) => out,
            Ok(Ran::TooLong { .. }) => return Err(format!("等不到 gh（{shown}）")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(GhOut {
                    code: NOT_INSTALLED,
                    stdout: String::new(),
                    stderr: format!("找不到 gh（{shown}）：{e}"),
                });
            }
            Err(e) => return Err(format!("叫不起 gh（{shown}）：{e}")),
        };
        Ok(GhOut {
            code: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

/// 只讀的那次還剩多少時間；不是 `pr view`、`api`，或時間用完，回錯、不起 `gh`。
fn peek_left(at: Instant, args: &[&str]) -> Result<Duration, String> {
    if !matches!(args, ["pr", "view", ..] | ["api", ..]) {
        return Err(format!(
            "只讀的 gh 只准 pr view 與 api，不准 {}",
            args.iter().take(2).copied().collect::<Vec<_>>().join(" ")
        ));
    }
    let left = at.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err("等不到 gh（時間用完了）".to_string());
    }
    Ok(left)
}
