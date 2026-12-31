//! `foreman service install|remove`：把巡查（`foreman run`）裝成使用者層 systemd 的常駐服務，或整個拿掉。
//!
//! 裝起來之後開機自己起；被砍掉、當掉由系統 1 秒後起回來，起回來那一輪照樣核對還在跑的工人
//! （`worker::watch` 檔頭「重開後核對」）。這裡起、停的是控制程式自己的服務，不是工人
//! （起工人只有 `worker/watch.rs` 一處，`tests/only_one_place_starts_workers.rs` 守）。
//!
//! - 服務檔的內容由 `unit_text` 從參數算出來：路徑在裝的當下換成完整的寫進去（系統起的服務拿不到你終端機的
//!   目前資料夾與環境變數）；哪些結束碼不重起從 `exit.rs` 組，跟 `run` 實際回的同一份。
//! - 裝之前跟 `run` 開頭同一段檢查（`cmd_run::check`），加上名字、路徑能不能寫進服務檔、另一處有沒有同名的；
//!   錯全部一起印、不寫服務檔。有任一個是「參數或檔案錯了」就回 2，只有「另一處有同名」回 1。
//! - 服務檔第一行是標記加內容的指紋：指紋對得上（沒人改過）才換掉或刪掉；被手改過、或不是這裡寫的，
//!   重裝與移除都不動它、回 1，印出要你自己下的指令。指紋只蓋服務檔本身，`<名字>.service.d/` 補充設定不管。
//! - 系統指令失敗時不讀錯誤文字（換語言、換版本會變），再問一次狀態判斷是不是其實已經達成；
//!   沒達成才印原文、回 2，不重試（是人下的指令，印原文讓他重下）。`daemon-reload` 例外：失敗直接回錯，
//!   沒 reload 時問到的狀態判不準。
//! - `--ai claude`：服務叫真的 Claude Code。系統起的服務拿不到你終端機的 PATH（`systemctl --user show-environment`
//!   沒有 `~/.local/bin`），所以裝的當下把終端機的 PATH（只留絕對路徑、去掉重複）寫進服務檔的 `Environment=`；
//!   之後新裝的工具放在新資料夾，要重跑一次 `service install`。裝之前另查：有給 7 天那道擋（`--ai-path-prepend`）、
//!   PATH 找得到 `claude`、這個資料檔有驗過能用的版本（沒有就印先驗的那行指令，不在裝的時候順便驗）。
//! - 起了之後看 3 秒：中途停了、等著被系統重起、或系統已經重起過，就照實說「沒起來」和結束碼、回 1，服務檔留著。
//!   系統回「起不了」、但這次真的起過時也看（控制程式起來馬上結束時系統可能先回失敗，見 `start_and_watch`）。
//!
//! - 不會再自己起來時（60 秒內起了 5 次、或結束碼寫成不重起的），系統去叫 `<名字>.down.service`，它送一則到 Google Chat
//!   （`cmd_notify.rs`；沒貼收訊網址就什麼都不做）。`RestartMode=direct`：不加的話每當掉一次就叫一次（systemd 255 實測），
//!   254 以前的 systemd 不認得這行。那份跟服務檔一起寫、一起刪，已經裝好的用 `service add-down-notice` 補。
//!   `install` 起之前先 `reset-failed` 把次數歸零。
//!
//! 刻意不處理：
//! - 正式版不擋從建置資料夾（`target/`）裝，只多印一行提醒；開發版一律不裝（`refuse_dev_build`）。
//! - 不加看狀態、看紀錄的子指令：系統的 `systemctl --user status`、`journalctl --user -u` 就有。
//! - 只查服務檔放的兩處（設定資料夾、`--runtime` 那處），系統其他放服務檔的位置不查。

use crate::claude_keeper::{Idle, check_cmd, idle_what};
use crate::claude_versions::{self, Action, Detector, Paths};
use crate::cmd_run::{self, Ai, DEFAULT_EVERY, Github, Opts};
use crate::cmd_table::say;
use crate::exit;
use crate::store::codes::LOCK as BOARD_LOCK;
use foreman_core::snapshot::fingerprint;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// 沒給 `--name` 時的服務名字。
pub const DEFAULT_NAME: &str = "foreman";

/// 工人單位名字的開頭（`worker/name.rs`）。服務不准用：README 教的「收掉所有工人」會連它一起收。
const WORKER_PREFIX: &str = "foreman-";

/// 連續當掉的上限：`START_LIMIT_SEC` 秒內起了 `START_LIMIT_BURST` 次，系統就停下不再起。
/// 什麼時候改：使用者要「永遠重起」或系統預設的 10 秒，見計畫待決定第 1 題。
pub const START_LIMIT_SEC: u32 = 60;
pub const START_LIMIT_BURST: u32 = 5;

/// 起了之後看多久、多久看一次。3 秒：控制程式拿不到寫入權、參數錯都在起來後幾十毫秒內結束，
/// 系統重起要等 1 秒，3 秒內看得到；再長，裝的人乾等。
const WATCH_FOR: Duration = Duration::from_secs(3);
const WATCH_EVERY: Duration = Duration::from_millis(200);

/// 標記行：`MARK_HEAD` + 指紋 16 個字 + `MARK_TAIL`。
const MARK_HEAD: &str = "# 由 foreman service install 寫的（指紋 ";
const MARK_TAIL: &str = "）；手改過的話重裝與移除都不會動它";

/// 讀好的參數。一次指令只有一個，大小差多少不影響什麼，不為它裝箱。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)]
pub enum Cmd {
    Install {
        ledger: Option<PathBuf>,
        github: Github,
        tables: PathBuf,
        db: Option<PathBuf>,
        name: String,
        runtime: bool,
        web_port: Option<u16>,
        outputs: Option<PathBuf>,
        ai: Ai,
        prepend: Option<PathBuf>,
        gitleaks: Option<PathBuf>,
        backups: Option<PathBuf>,
        digest: Option<PathBuf>,
        cswap: Option<PathBuf>,
        board: Option<PathBuf>,
    },
    Remove {
        name: String,
        runtime: bool,
    },
    /// 服務檔啟動參數補上 `--gitleaks`（`add_gitleaks`）。
    AddGitleaks {
        name: String,
        runtime: bool,
        gitleaks: PathBuf,
    },
    /// 補上「停了、不會自己起來」時送通知的那份（`add_down_notice`）。
    AddDownNotice {
        name: String,
        runtime: bool,
    },
    /// 服務檔啟動參數補上或換掉 `--backups`（`add_backups`）。
    AddBackups {
        name: String,
        runtime: bool,
        backups: PathBuf,
    },
    /// 服務檔啟動參數補上或換掉 `--digest`（`add_digest`）。
    AddDigest {
        name: String,
        runtime: bool,
        digest: PathBuf,
    },
    /// 服務檔啟動參數補上或換掉 `--cswap`（`add_cswap`）。
    AddCswap {
        name: String,
        runtime: bool,
        cswap: PathBuf,
    },
    /// 服務檔啟動參數補上或換掉 `--board`（`add_board`）。
    AddBoard {
        name: String,
        runtime: bool,
        board: PathBuf,
    },
}

/// 讀 `service` 後面的參數。旗標接一個值（`--runtime` 不接）、給兩次算打錯；全部錯一起回。
#[expect(
    clippy::too_many_lines,
    reason = "`service` 的每個旗標讀一次、查一次，錯的收在同一份清單一次回完"
)]
pub fn parse(args: &[OsString]) -> Result<Cmd, Vec<String>> {
    let Some((what, rest)) = args.split_first() else {
        return Err(vec![
            "service 後面要接 install、remove、add-gitleaks、add-backups、add-digest、add-cswap、add-board 或 add-down-notice"
                .to_string(),
        ]);
    };
    let what = what.to_string_lossy();
    let known = [
        "install",
        "remove",
        "add-gitleaks",
        "add-backups",
        "add-digest",
        "add-down-notice",
        "add-cswap",
        "add-board",
    ];
    if !known.contains(&what.as_ref()) {
        return Err(vec![format!(
            "service 後面要接 install、remove、add-gitleaks、add-backups、add-digest、add-cswap、add-board 或 add-down-notice，給的是 {what}"
        )]);
    }
    let install = what == "install";
    let (mut ledger, mut tables, mut db, mut name) = (None, None, None, None);
    let (mut web_port, mut outputs, mut github) = (None, None, None);
    let (mut ai, mut prepend, mut gitleaks, mut backups, mut digest) =
        (None, None, None, None, None);
    let (mut cswap, mut board) = (None, None);
    let mut runtime = false;
    let mut errors = Vec::new();
    let mut it = rest.iter().peekable();
    while let Some(flag) = it.next() {
        let flag_name = flag.to_string_lossy();
        let slot = match (flag_name.as_ref(), install) {
            ("--runtime", _) => {
                if runtime {
                    errors.push("--runtime 給了兩次".to_string());
                }
                runtime = true;
                continue;
            }
            ("--name", _) => &mut name,
            ("--ledger", true) => &mut ledger,
            ("--tables", true) => &mut tables,
            ("--db", true) => &mut db,
            ("--web-port", true) => &mut web_port,
            ("--outputs", true) => &mut outputs,
            ("--github", true) => &mut github,
            ("--ai", true) => &mut ai,
            ("--ai-path-prepend", true) => &mut prepend,
            ("--gitleaks", _) if install || what == "add-gitleaks" => &mut gitleaks,
            ("--backups", _) if install || what == "add-backups" => &mut backups,
            ("--digest", _) if install || what == "add-digest" => &mut digest,
            ("--cswap", _) if install || what == "add-cswap" => &mut cswap,
            ("--board", _) if install || what == "add-board" => &mut board,
            (other, _) => {
                errors.push(format!("不認得的參數：{other}"));
                continue;
            }
        };
        // 值是下一個旗標：算少給值，不把下一個旗標吞掉（跟 `run` 一樣）。
        let next_is_flag = it
            .peek()
            .is_some_and(|v| v.to_string_lossy().starts_with("--"));
        match if next_is_flag { None } else { it.next() } {
            None => errors.push(format!("{flag_name} 後面要接一個值")),
            Some(_) if slot.is_some() => errors.push(format!("{flag_name} 給了兩次")),
            Some(v) => *slot = Some(v.clone()),
        }
    }
    let name = name.map_or_else(
        || DEFAULT_NAME.to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    if what == "add-backups" {
        return match backups {
            Some(b) if errors.is_empty() => Ok(Cmd::AddBackups {
                name,
                runtime,
                backups: b.into(),
            }),
            b => {
                if b.is_none() {
                    errors
                        .push("add-backups 要給 --backups <放備份的資料夾的完整路徑>".to_string());
                }
                Err(errors)
            }
        };
    }
    if what == "add-digest" {
        return match digest {
            Some(d) if errors.is_empty() => Ok(Cmd::AddDigest {
                name,
                runtime,
                digest: d.into(),
            }),
            d => {
                if d.is_none() {
                    errors.push(
                        "add-digest 要給 --digest <放每日整理的資料夾的完整路徑>".to_string(),
                    );
                }
                Err(errors)
            }
        };
    }
    if what == "add-cswap" {
        return match cswap {
            Some(c) if errors.is_empty() => Ok(Cmd::AddCswap {
                name,
                runtime,
                cswap: c.into(),
            }),
            c => {
                if c.is_none() {
                    errors.push("add-cswap 要給 --cswap <cswap 的絕對路徑>".to_string());
                }
                Err(errors)
            }
        };
    }
    if what == "add-board" {
        return match board {
            Some(b) if errors.is_empty() => Ok(Cmd::AddBoard {
                name,
                runtime,
                board: b.into(),
            }),
            b => {
                if b.is_none() {
                    errors.push("add-board 要給 --board <舊看板資料夾的完整路徑>".to_string());
                }
                Err(errors)
            }
        };
    }
    if what == "add-gitleaks" {
        return match gitleaks {
            Some(g) if errors.is_empty() => Ok(Cmd::AddGitleaks {
                name,
                runtime,
                gitleaks: g.into(),
            }),
            g => {
                if g.is_none() {
                    errors.push("add-gitleaks 要給 --gitleaks <gitleaks 的絕對路徑>".to_string());
                }
                Err(errors)
            }
        };
    }
    if !install {
        return match errors.is_empty() {
            true if what == "remove" => Ok(Cmd::Remove { name, runtime }),
            true => Ok(Cmd::AddDownNotice { name, runtime }),
            false => Err(errors),
        };
    }
    if tables.is_none() {
        errors.push("要給 --tables <步驟表資料夾>：開子工作時去哪裡找表".to_string());
    }
    let github = match github.as_ref().map(|v| v.to_string_lossy()) {
        None => Some(Github::Fake),
        Some(v) if v == "fake" => Some(Github::Fake),
        Some(v) if v == "gh" => Some(Github::Gh),
        Some(v) => {
            errors.push(format!("--github 只收 fake 或 gh，給的是 {v}"));
            None
        }
    };
    let ai = match ai.as_ref().map(|v| v.to_string_lossy()) {
        None => Some(Ai::Fake),
        Some(v) if v == "fake" => Some(Ai::Fake),
        Some(v) if v == "claude" => Some(Ai::Claude),
        Some(v) => {
            errors.push(format!("--ai 只收 fake 或 claude，給的是 {v}"));
            None
        }
    };
    let web_port =
        web_port.and_then(|v| cmd_run::parse_port(&v).map_err(|why| errors.push(why)).ok());
    // 真的推上 GitHub 卻不查金鑰：控制程式照開但每件停在推上去，裝了也白裝。
    if github == Some(Github::Gh) && gitleaks.is_none() {
        errors.push(
            "--github gh 要一起給 --gitleaks <gitleaks 的絕對路徑>：推上 GitHub 之前要查金鑰，沒給的話每件工作都會停在推上去"
                .to_string(),
        );
    }
    match (tables, github, ai) {
        (Some(tables), Some(github), Some(ai)) if errors.is_empty() => Ok(Cmd::Install {
            ledger: ledger.map(PathBuf::from),
            github,
            tables: tables.into(),
            db: db.map(PathBuf::from),
            name,
            runtime,
            web_port,
            outputs: outputs.map(PathBuf::from),
            ai,
            prepend: prepend.map(PathBuf::from),
            gitleaks: gitleaks.map(PathBuf::from),
            backups: backups.map(PathBuf::from),
            digest: digest.map(PathBuf::from),
            cswap: cswap.map(PathBuf::from),
            board: board.map(PathBuf::from),
        }),
        _ => Err(errors),
    }
}

/// 名字能不能用：只准英數字、`-`、`_`，不是空的，不以 `-` 或 `foreman-` 開頭。
pub fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("--name 不能是空的".to_string());
    }
    if let Some(stem) = name.strip_suffix(".service") {
        return Err(format!("--name 不用帶 .service，給 {stem} 就好"));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("--name 只准英數字、-、_，給的是 {name}"));
    }
    // `-` 開頭會被 systemctl 當成選項。
    if name.starts_with('-') {
        return Err(format!("--name 不能以 - 開頭，給的是 {name}"));
    }
    if name.starts_with(WORKER_PREFIX) {
        return Err(format!(
            "--name 不能以 {WORKER_PREFIX} 開頭（給的是 {name}）：工人的名字都是這樣開頭，收掉所有工人時會連它一起收掉"
        ));
    }
    Ok(())
}

/// 服務檔放的兩處。`None`＝環境裡找不到。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// `--runtime` 那處：`$XDG_RUNTIME_DIR/systemd/user`，重開機就清掉。
    pub runtime: Option<PathBuf>,
    /// 設定資料夾那處：`$XDG_CONFIG_HOME/systemd/user`，沒設用 `~/.config/systemd/user`。
    pub config: Option<PathBuf>,
    /// 家目錄（`HOME`）：`--outputs` 沒給時產出放 `<家目錄>/workspace/foreman-outputs`（`DEFAULT_OUTPUTS`）。
    pub home: Option<PathBuf>,
    /// 裝的當下的 PATH：`--ai claude` 時照它找 `claude`、整串抄進服務檔。
    pub path: Option<OsString>,
}

/// `service install` 沒給 `--outputs` 時，產出放家目錄底下這裡（使用者 12-17 待決定「給你看的產出放哪」預設甲：
/// 在 VSCode 好點開）。改選資料檔旁邊的話拿掉它，服務檔不帶 `--outputs`、照 `run` 的預設。
pub const DEFAULT_OUTPUTS: &str = "workspace/foreman-outputs";

impl Places {
    /// 照 XDG 的規定：空的或不是絕對路徑的當沒設。
    pub fn from_env(
        runtime_dir: Option<OsString>,
        config_home: Option<OsString>,
        home: Option<OsString>,
    ) -> Places {
        let absolute = |v: Option<OsString>| v.map(PathBuf::from).filter(|p| p.is_absolute());
        let config = absolute(config_home)
            .or_else(|| absolute(home.clone()).map(|h| h.join(".config")))
            .map(|c| c.join("systemd/user"));
        Places {
            runtime: absolute(runtime_dir).map(|r| r.join("systemd/user")),
            config,
            home: absolute(home),
            path: None,
        }
    }

    fn process() -> Places {
        Places {
            path: std::env::var_os("PATH"),
            ..Places::from_env(
                std::env::var_os("XDG_RUNTIME_DIR"),
                std::env::var_os("XDG_CONFIG_HOME"),
                std::env::var_os("HOME"),
            )
        }
    }

    /// 這次要用的那處與另一處。要用的那處找不到回錯。
    fn pick(&self, runtime: bool) -> Result<(PathBuf, Option<PathBuf>), String> {
        let (mine, other) = if runtime {
            (&self.runtime, &self.config)
        } else {
            (&self.config, &self.runtime)
        };
        match mine {
            Some(dir) => Ok((dir.clone(), other.clone())),
            None if runtime => Err(
                "--runtime 要有 XDG_RUNTIME_DIR（而且是絕對路徑）：只裝到這次開機的服務檔放在它底下".to_string(),
            ),
            None => Err("找不到服務檔該放哪：沒有 XDG_CONFIG_HOME，也沒有 HOME".to_string()),
        }
    }
}

/// 要寫進服務檔的四個完整路徑，都已確認是 UTF-8、沒有換行或其他控制字元，執行檔的路徑也沒有 systemd 不收的引號與反斜線。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// 服務名字（不含 `.service`），`new` 之後再填；`OnFailure=` 用。
    pub name: String,
    pub exe: String,
    /// 流水帳；空字串是沒給（服務檔不帶 `--ledger`）。
    pub ledger: String,
    pub tables: String,
    pub db: String,
    /// 新首頁的埠（`--web-port`），`new` 之後再填；沒給就不寫進服務檔，用預設的。
    pub web_port: Option<u16>,
    /// 放產出資料夾的上層（`--outputs`，完整路徑），`new` 之後再填（`outputs_text` 驗過）；空的不寫進服務檔。
    pub outputs: Option<String>,
    /// 叫真的 `gh` 時是 `Some("gh")`，`new` 之後再填；空的不寫進服務檔（預設假的）。
    pub github: Option<String>,
    /// 叫真的 Claude Code 時的設定，`new` 之後再填；`None` 是假 AI（服務檔不帶 `--ai`、不寫 PATH）。
    pub ai: Option<UnitAi>,
    /// 推上 GitHub 前查金鑰的 gitleaks（`--gitleaks`，完整路徑），`new` 之後再填；空的不寫進服務檔。
    pub gitleaks: Option<String>,
    /// 每天的備份放哪（`--backups`，完整路徑），`new` 之後再填；空的不寫進服務檔。
    pub backups: Option<String>,
    /// 每日整理放在哪（`--digest`，完整路徑），`new` 之後再填；空的不寫進服務檔。
    pub digest: Option<String>,
    /// 讀 7 天用量的 cswap（`--cswap`，完整路徑），`new` 之後再填；空的不寫進服務檔。
    pub cswap: Option<String>,
    /// 舊看板的資料夾（`--board`，完整路徑），`new` 之後再填；空的不寫進服務檔。
    pub board: Option<String>,
}

/// 服務叫真的 Claude Code：7 天那道擋的資料夾（`--ai-path-prepend`）與抄進服務檔的 PATH（`path_text` 驗過）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitAi {
    pub prepend: String,
    pub path: String,
}

/// 裝的當下的 PATH 轉成寫進服務檔的那串：只留絕對路徑的那幾項（跟 `run` 找 `claude` 同一套：系統起的服務在另一個
/// 資料夾，相對路徑對不上）、去掉重複（留第一次出現的）。不是 UTF-8、有換行或控制字元的整個回錯（服務檔一行一個設定）。
/// 回（那串, 幾個資料夾）。
pub fn path_text(path: Option<&std::ffi::OsStr>) -> Result<(String, usize), String> {
    let path = path.unwrap_or_default();
    let Some(text) = path.to_str() else {
        return Err("PATH 不是 UTF-8，服務檔寫不進去".to_string());
    };
    if text.chars().any(char::is_control) {
        return Err(format!("PATH 有換行或控制字元，服務檔寫不進去：{text:?}"));
    }
    let mut kept: Vec<&str> = Vec::new();
    for dir in text.split(':') {
        if dir.starts_with('/') && !kept.contains(&dir) {
            kept.push(dir);
        }
    }
    if kept.is_empty() {
        return Err("PATH 裡沒有任何絕對路徑的資料夾，服務找不到 claude".to_string());
    }
    Ok((kept.join(":"), kept.len()))
}

/// `--outputs` 的完整路徑轉成寫進服務檔的文字：不是 UTF-8、有換行或控制字元的回錯（跟 `Unit::new` 同一套）。
pub fn outputs_text(p: &Path) -> Result<String, String> {
    match p.to_str() {
        None => Err(format!(
            "產出資料夾的路徑不是 UTF-8，服務檔寫不進去：{}",
            p.display()
        )),
        Some(s) if s.chars().any(char::is_control) => Err(format!(
            "產出資料夾的路徑有換行或控制字元，服務檔寫不進去：{s:?}"
        )),
        Some(s) => Ok(s.to_string()),
    }
}

impl Unit {
    /// 四個路徑轉成文字；不是 UTF-8、有換行或控制字元的全部一起回錯（服務檔一行一個設定，寫不進去）。
    /// 執行檔的路徑另外不收 `\`、`"`、`'`：systemd 255 實測，跳脫了它也拒絕（「Executable name contains special characters」）。
    pub fn new(exe: &Path, ledger: &Path, tables: &Path, db: &Path) -> Result<Unit, Vec<String>> {
        let mut errors = Vec::new();
        let mut text = |what: &str, p: &Path| match p.to_str() {
            None => {
                errors.push(format!(
                    "{what}的路徑不是 UTF-8，服務檔寫不進去：{}",
                    p.display()
                ));
                String::new()
            }
            Some(s) if s.chars().any(char::is_control) => {
                errors.push(format!(
                    "{what}的路徑有換行或控制字元，服務檔寫不進去：{s:?}"
                ));
                String::new()
            }
            Some(s) => s.to_string(),
        };
        let unit = Unit {
            name: DEFAULT_NAME.to_string(),
            exe: text("執行檔", exe),
            ledger: text("流水帳", ledger),
            tables: text("步驟表資料夾", tables),
            db: text("資料檔", db),
            web_port: None,
            outputs: None,
            github: None,
            ai: None,
            gitleaks: None,
            backups: None,
            digest: None,
            cswap: None,
            board: None,
        };
        if unit.exe.contains(['\\', '"', '\'']) {
            errors.push(format!(
                "執行檔的路徑有 systemd 不收的字（\\、\"、'）：{}；把程式放到別的資料夾（例如 cargo install 到 ~/.cargo/bin）再裝",
                unit.exe
            ));
        }
        if errors.is_empty() {
            Ok(unit)
        } else {
            Err(errors)
        }
    }
}

/// 服務檔的全文：標記行（含其餘內容的指紋）加上設定。
///
/// - `Type=exec`：程式真的執行起來 `start` 才回成功，執行檔不在時 `start` 直接失敗。
/// - `Environment="PATH=…"`：叫真的 Claude Code 才有（見檔頭）。
/// - `Restart=always`＋`RestartPreventExitStatus`：用 `systemctl stop` 叫停的不起；參數或檔案錯了、
///   另一支在寫的不起（重起結果一樣）、舊版沒有驗過能用的 Claude Code 不起（現在的不回這個，留著的理由見 `exit::CLAUDE_UNTESTED`）；其他（被砍、當掉、寫資料檔的那一半停了、自己以 0 結束）1 秒後起。
/// - `KillMode=mixed`：停服務時停止訊號只送給控制程式本身（做完這一輪再停），逾時才整組強制砍。
pub fn unit_text(u: &Unit) -> String {
    let body = format!(
        "[Unit]
Description=foreman 控制程式
StartLimitIntervalSec={START_LIMIT_SEC}
StartLimitBurst={START_LIMIT_BURST}
{ON_FAILURE}{}
[Service]
Type=exec
{DIRECT}
ExecStart={} run{}{}{}{}{}{} --tables {} --db {}{}{}{}{}
{}Restart=always
RestartSec=1
RestartPreventExitStatus={} {} {}
KillMode=mixed
[Install]
WantedBy=default.target
",
        down_name(&u.name),
        quote_exe(&u.exe),
        backups_arg(u.backups.as_deref()),
        gitleaks_arg(u.gitleaks.as_deref()),
        digest_arg(u.digest.as_deref()),
        cswap_arg(u.cswap.as_deref()),
        board_arg(u.board.as_deref()),
        if u.ledger.is_empty() {
            String::new()
        } else {
            format!(" --ledger {}", quote(&u.ledger))
        },
        quote(&u.tables),
        quote(&u.db),
        u.web_port
            .map_or_else(String::new, |p| format!(" --web-port {p}")),
        (u.outputs.as_deref()).map_or_else(String::new, |o| format!(" --outputs {}", quote(o))),
        (u.github.as_deref()).map_or_else(String::new, |g| format!(" --github {g}")),
        (u.ai.as_ref()).map_or_else(String::new, |a| format!(
            " --ai claude --ai-path-prepend {}",
            quote(&a.prepend)
        )),
        (u.ai.as_ref()).map_or_else(String::new, |a| format!(
            "Environment={}\n",
            quote_env(&format!("PATH={}", a.path))
        )),
        exit::BAD_INPUT,
        exit::BUSY,
        exit::CLAUDE_UNTESTED,
    );
    format!("{MARK_HEAD}{}{MARK_TAIL}\n{body}", mark_of(&body))
}

/// 不會再自己起來時叫哪一份。
const ON_FAILURE: &str = "OnFailure=";
/// 一次次的重起不叫 `OnFailure`（見檔頭）。
const DIRECT: &str = "RestartMode=direct";
/// 送「foreman 停了」最多跑多久（秒）：`cmd_notify.rs` 的三次與中間的等待（約 145 秒），加上系統不回話時每次多等的。
/// 改那三次的間隔時一起看。
const DOWN_LIMIT_SEC: u32 = 300;

/// 送「foreman 停了」那份的檔名。用點不用 `-`：`--name` 不收點，不會跟別的服務撞名。
pub fn down_name(name: &str) -> String {
    format!("{name}.down.service")
}

/// 那份的全文：叫 `foreman notify down`，第一行同樣是標記加指紋。執行檔與資料檔是寫進主要那份的同樣兩段字（已經跳脫）。
fn down_unit_text(name: &str, exe: &str, db: &str) -> String {
    let body = format!(
        "[Unit]
Description=foreman 控制程式停了，送一則通知
[Service]
Type=oneshot
TimeoutStartSec={DOWN_LIMIT_SEC}
ExecStart={exe} notify down --db {db} --name {name}
"
    );
    format!("{MARK_HEAD}{}{MARK_TAIL}\n{body}", mark_of(&body))
}

/// 緊接在 ` run` 後面的 ` --backups <資料夾>`，再來 ` --gitleaks <路徑>`、` --digest <資料夾>`、` --cswap <路徑>`、` --board <資料夾>`：
/// `unit_text` 與補參數的那五支（`with_backups`、`with_gitleaks`、`with_digest`、`with_cswap`、`with_board`）寫同一個位置、同一種跳脫，補過的服務檔跟用同樣參數重裝的一字不差。沒給是空的。
fn backups_arg(b: Option<&str>) -> String {
    b.map_or_else(String::new, |b| format!(" --backups {}", quote(b)))
}

fn gitleaks_arg(g: Option<&str>) -> String {
    g.map_or_else(String::new, |g| format!(" --gitleaks {}", quote(g)))
}

fn digest_arg(d: Option<&str>) -> String {
    d.map_or_else(String::new, |d| format!(" --digest {}", quote(d)))
}

fn cswap_arg(c: Option<&str>) -> String {
    c.map_or_else(String::new, |c| format!(" --cswap {}", quote(c)))
}

fn board_arg(b: Option<&str>) -> String {
    b.map_or_else(String::new, |b| format!(" --board {}", quote(b)))
}

/// 標記行裡的指紋：其餘內容的 SHA-256 前 16 個十六進位字。
fn mark_of(body: &str) -> String {
    fingerprint(body.as_bytes()).chars().take(16).collect()
}

/// 執行檔寫進 `ExecStart`：雙引號包起來，只把 `%` 寫成 `%%`。systemd 255 實測：執行檔不展開 `$`
/// （寫成 `$$` 會照字面找 `$$`），`\`、`"`、`'` 跳脫了也不收（`Unit::new` 先擋）。
pub fn quote_exe(s: &str) -> String {
    format!("\"{}\"", s.replace('%', "%%"))
}

/// 一個 `名字=值` 寫進 `Environment=`：雙引號包起來，`\`、`"` 跳脫，`%` 寫成 `%%`，`$` 照原樣
/// （`Environment=` 不展開環境變數，寫成 `$$` 會變成兩個字）。不用 `quote`：它把 `$` 寫成 `$$`。
/// systemd 255 實測：`Environment="X=a$b%%c\"d"` 讀出 `a$b%c"d`。
pub fn quote_env(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 一個參數寫進 `ExecStart`：雙引號包起來，裡面 `\`、`"` 照 systemd 命令列的規則跳脫，
/// `%`（systemd 的代換符號）寫成 `%%`、`$`（環境變數）寫成 `$$`。
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            '$' => out.push_str("$$"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 一份已經在的服務檔是誰的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owned {
    /// 有標記、指紋對得上：這裡寫的、沒人改過。
    Ours,
    /// 有標記、指紋對不上：被手改過。
    Edited,
    /// 沒有標記：不是這裡寫的。
    Foreign,
}

/// 看第一行的標記，與其餘內容算出來的指紋比。
pub fn owned(text: &str) -> Owned {
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    match first
        .strip_prefix(MARK_HEAD)
        .and_then(|m| m.strip_suffix(MARK_TAIL))
    {
        None => Owned::Foreign,
        Some(mark) if mark == mark_of(rest) => Owned::Ours,
        Some(_) => Owned::Edited,
    }
}

/// `systemctl --user show` 問到的屬性。
pub type Props = BTreeMap<String, String>;

fn prop<'a>(p: &'a Props, key: &str) -> &'a str {
    p.get(key).map_or("", String::as_str)
}

/// 叫 `systemctl --user`。位置可換（測試換成會失敗的小腳本，驗「失敗後再問一次」）。
#[derive(Debug, Clone)]
pub struct Systemctl {
    program: OsString,
}

impl Default for Systemctl {
    fn default() -> Self {
        Systemctl::with_program("systemctl")
    }
}

impl Systemctl {
    pub fn with_program(program: impl Into<OsString>) -> Self {
        Systemctl {
            program: program.into(),
        }
    }

    fn call(&self, args: &[&str]) -> Result<Output, String> {
        Command::new(&self.program)
            .arg("--user")
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("叫不起 {}：{e}", self.program.to_string_lossy()))
    }

    /// 問一個單位的幾個屬性。系統不認得的單位也回得到（`LoadState=not-found`）。
    pub fn show(&self, unit: &str, keys: &[&str]) -> Result<Props, String> {
        let mut args = vec!["show", "--no-pager"];
        for k in keys {
            args.extend(["-p", k]);
        }
        args.push(unit);
        let out = self.call(&args)?;
        if !out.status.success() {
            return Err(format!("問不到 {unit} 的狀態：{}", describe(&out)));
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect())
    }

    /// 跑一步；系統指令失敗（或叫不起來）就再問一次 `keys`，`done` 說已經達成就算成功。
    fn step(
        &self,
        args: &[&str],
        unit: &str,
        keys: &[&str],
        done: impl Fn(&Props) -> bool,
    ) -> Result<(), String> {
        let failed = match self.call(args) {
            Ok(out) if out.status.success() => return Ok(()),
            Ok(out) => describe(&out),
            Err(e) => e,
        };
        let what = format!("systemctl --user {}", args.join(" "));
        match self.show(unit, keys) {
            Ok(p) if done(&p) => Ok(()),
            Ok(p) => {
                let now: Vec<String> = keys
                    .iter()
                    .map(|k| format!("{k}={}", prop(&p, k)))
                    .collect();
                Err(format!(
                    "{what} 失敗：{failed}；再問一次，現在是 {}",
                    now.join("、")
                ))
            }
            Err(e) => Err(format!("{what} 失敗：{failed}；再問一次也問不到：{e}")),
        }
    }

    /// 這個單位現在的 `ActiveState`；問不到、或回空的是錯。
    pub fn active_state(&self, unit: &str) -> Result<String, String> {
        let p = self.show(unit, &["ActiveState"])?;
        match prop(&p, "ActiveState") {
            "" => Err(format!("系統沒說 {unit} 現在怎樣")),
            state => Ok(state.to_string()),
        }
    }

    /// 重讀服務檔。失敗不再問：沒 reload 時問到的狀態判不準。
    pub fn daemon_reload(&self) -> Result<(), String> {
        match self.call(&["daemon-reload"])? {
            out if out.status.success() => Ok(()),
            out => Err(format!(
                "systemctl --user daemon-reload 失敗：{}",
                describe(&out)
            )),
        }
    }

    /// 設成開機自己起（`--runtime`：只到這次開機）。
    pub fn enable(&self, unit: &str, runtime: bool) -> Result<(), String> {
        let mut args = vec!["enable"];
        if runtime {
            args.push("--runtime");
        }
        args.push(unit);
        self.step(&args, unit, &["UnitFileState"], |p| {
            prop(p, "UnitFileState").starts_with("enabled")
        })
    }

    /// 停掉並取消開機自己起。
    pub fn disable_now(&self, unit: &str, runtime: bool) -> Result<(), String> {
        let mut args = vec!["disable"];
        if runtime {
            args.push("--runtime");
        }
        args.extend(["--now", unit]);
        self.step(&args, unit, &["UnitFileState", "ActiveState"], |p| {
            !prop(p, "UnitFileState").starts_with("enabled")
                && matches!(prop(p, "ActiveState"), "inactive" | "failed")
        })
    }

    /// 把失敗狀態與重起次數歸零。系統不認得這個單位時也回失敗，那時一樣算達成。
    pub fn reset_failed(&self, unit: &str) -> Result<(), String> {
        self.step(&["reset-failed", unit], unit, &["ActiveState"], |p| {
            prop(p, "ActiveState") != "failed"
        })
    }

    /// 這個單位這一次起的編號（`InvocationID`，系統每起一次換一個）。系統不認得、或還沒起過、
    /// 或失敗狀態剛被 `reset-failed` 清掉時是空字串（2026-12-14 實測：`install` 起之前多半就是空的）；
    /// 只有 `show` 指令本身失敗才回錯。
    pub fn invocation(&self, unit: &str) -> Result<String, String> {
        self.show(unit, &["InvocationID"])
            .map(|p| prop(&p, "InvocationID").to_string())
    }

    /// 起：沒在跑就起，在跑就停掉再起（換上新的服務檔）。不再問，起了之後由呼叫的一方看 3 秒。
    pub fn restart(&self, unit: &str) -> Result<(), String> {
        match self.call(&["restart", unit])? {
            out if out.status.success() => Ok(()),
            out => Err(format!(
                "systemctl --user restart {unit} 失敗：{}",
                describe(&out)
            )),
        }
    }
}

/// 失敗的系統指令：結束碼與錯誤輸出前 200 字。
fn describe(out: &Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let head: String = stderr.trim().chars().take(200).collect();
    match out.status.code() {
        Some(code) => format!("結束碼 {code}：{head}"),
        None => format!("被訊號砍掉：{head}"),
    }
}

/// `args` 是 `service` 後面的參數。回結束碼。
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let cmd = match parse(args) {
        Ok(c) => c,
        Err(all) => {
            eprintln!("{}\n{usage}", all.join("\n"));
            return exit::BAD_INPUT;
        }
    };
    let sys = Systemctl::default();
    match cmd {
        Cmd::Install {
            ledger,
            github,
            tables,
            db,
            name,
            runtime,
            web_port,
            outputs,
            ai,
            prepend,
            gitleaks,
            backups,
            digest,
            cswap,
            board,
        } => {
            if let Some(why) = refuse_dev_build() {
                eprintln!("{why}");
                return exit::NOT_DONE;
            }
            let opts = Opts {
                model_rules_off: false,
                ledger,
                github,
                tables,
                db,
                every: DEFAULT_EVERY,
                // 沒給 --ai 是假 AI；--ai claude 時 PATH 在 install 抄進服務檔。
                ai,
                prepend,
                claude_every: crate::claude_keeper::EVERY_MS,
                web_port,
                outputs,
                // 服務一律用正式的查詢間隔：這個只給測試。
                github_poll_ms: None,
                gitleaks,
                backups,
                digest,
                cswap,
                board,
            };
            install(&opts, &name, runtime, &Places::process(), &sys)
        }
        Cmd::Remove { name, runtime } => remove(&name, runtime, &Places::process(), &sys),
        Cmd::AddGitleaks {
            name,
            runtime,
            gitleaks,
        } => add_gitleaks(&name, runtime, &gitleaks, &Places::process(), &sys),
        Cmd::AddBackups {
            name,
            runtime,
            backups,
        } => add_backups(&name, runtime, &backups, &Places::process(), &sys),
        Cmd::AddDigest {
            name,
            runtime,
            digest,
        } => add_digest(&name, runtime, &digest, &Places::process(), &sys),
        Cmd::AddCswap {
            name,
            runtime,
            cswap,
        } => add_cswap(&name, runtime, &cswap, &Places::process(), &sys),
        Cmd::AddBoard {
            name,
            runtime,
            board,
        } => add_board(&name, runtime, &board, &Places::process(), &sys),
        Cmd::AddDownNotice { name, runtime } => {
            add_down_notice(&name, runtime, &Places::process(), &sys)
        }
    }
}

/// 開發版不裝成服務：它認測試用的「當成誰」開關（`who::test_as`），裝起來之後任何程式都能說自己是你本人。
/// 測試本身要真的裝，另設一個開關放行；正式版沒有這段（`tests/linger_switch_debug_only.rs` 守）。
#[cfg(debug_assertions)]
fn refuse_dev_build() -> Option<&'static str> {
    let test = std::env::var_os("FOREMAN_TEST_INSTALL").is_some();
    (!test).then_some(
        "沒有照做：這是開發版，裝成服務的話任何程式都能說自己是你本人。先 cargo install 裝正式版，再用它裝",
    )
}

#[cfg(not(debug_assertions))]
fn refuse_dev_build() -> Option<&'static str> {
    None
}

/// 裝之前查到的錯：結束碼與說明。
type Problems = Vec<(u8, String)>;

/// 印出全部錯；有任一個是「參數或檔案錯了」就回它，其餘回「沒照做」。
fn fail(problems: &Problems) -> u8 {
    for (_, why) in problems {
        eprintln!("{why}");
    }
    problems
        .iter()
        .map(|(c, _)| *c)
        .max()
        .unwrap_or(exit::NOT_DONE)
}

fn completed(p: &Path) -> Result<PathBuf, String> {
    std::path::absolute(p).map_err(|e| format!("算不出 {} 的完整路徑：{e}", p.display()))
}

/// 裝起來。步驟：檢查 → 看已有的服務檔 → 寫檔 → reload → enable → 次數歸零 → 起 → 看 3 秒。
#[expect(
    clippy::too_many_lines,
    reason = "檢查要一次報完，之後寫檔、重讀、起服務，哪一步失敗就照做到哪裡收回"
)]
pub fn install(opts: &Opts, name: &str, runtime: bool, places: &Places, sys: &Systemctl) -> u8 {
    let mut problems: Problems = Vec::new();
    let db = match cmd_run::check(opts) {
        Ok(db) => Some(db),
        Err(errors) => {
            problems.extend(errors.into_iter().map(|e| (exit::BAD_INPUT, e)));
            None
        }
    };
    let name_ok = match check_name(name) {
        Ok(()) => true,
        Err(e) => {
            problems.push((exit::BAD_INPUT, e));
            false
        }
    };
    let file_name = format!("{name}.service");
    let dir = match places.pick(runtime) {
        Ok((dir, other)) => {
            if let Some(other) = other.map(|o| o.join(&file_name)).filter(|_| name_ok)
                && other.exists()
            {
                problems.push((
                    exit::NOT_DONE,
                    format!(
                        "另一處已經有同名的服務檔：{}；兩份會打架，先拿掉那一份（foreman service remove --name {name}{}）",
                        other.display(),
                        if runtime { "" } else { " --runtime" }
                    ),
                ));
            }
            Some(dir)
        }
        Err(e) => {
            problems.push((exit::BAD_INPUT, e));
            None
        }
    };
    let exe = std::env::current_exe().map_err(|e| format!("找不到這支程式自己在哪：{e}"));
    // 產出放哪：給了照給的，沒給放家目錄底下（安裝當下展開成完整路徑，服務的環境不必有 HOME）。
    let outputs = match (&opts.outputs, &places.home) {
        (Some(o), _) => completed(o).and_then(|o| outputs_text(&o)),
        (None, Some(home)) => outputs_text(&home.join(DEFAULT_OUTPUTS)),
        (None, None) => Err("找不到產出資料夾該放哪：沒給 --outputs，也沒有 HOME".to_string()),
    };
    let outputs = match outputs {
        Ok(o) => Some(o),
        Err(why) => {
            problems.push((exit::BAD_INPUT, why));
            None
        }
    };
    // 推上 GitHub 前查金鑰的 gitleaks、放備份的資料夾：不是絕對路徑的 `cmd_run::check` 已經說過，這裡不再說一次；
    // 其餘轉成寫得進服務檔的字。
    let absolute = |p: &Option<PathBuf>| p.clone().filter(|p| p.is_absolute());
    let gitleaks = match absolute(&opts.gitleaks)
        .as_deref()
        .map(gitleaks_text)
        .transpose()
    {
        Ok(g) => g,
        Err(why) => {
            problems.push((exit::BAD_INPUT, why));
            None
        }
    };
    let backups = match absolute(&opts.backups)
        .as_deref()
        .map(backups_text)
        .transpose()
    {
        Ok(b) => b,
        Err(why) => {
            problems.push((exit::BAD_INPUT, why));
            None
        }
    };
    let cswap = match absolute(&opts.cswap).as_deref().map(cswap_text).transpose() {
        Ok(c) => c,
        Err(why) => {
            problems.push((exit::BAD_INPUT, why));
            None
        }
    };
    let board = match absolute(&opts.board).as_deref().map(board_text).transpose() {
        Ok(b) => b,
        Err(why) => {
            problems.push((exit::BAD_INPUT, why));
            None
        }
    };
    let digest = match absolute(&opts.digest)
        .as_deref()
        .map(digest_text)
        .transpose()
    {
        Ok(d) => d,
        Err(why) => {
            problems.push((exit::BAD_INPUT, why));
            None
        }
    };
    // 叫真的 Claude Code：擋、PATH、驗過的版本（見 `ai_setup`）。
    let ai = match ai_setup(opts, places, db.as_deref()) {
        Ok(ai) => ai,
        Err(errors) => {
            problems.extend(errors.into_iter().map(|e| (exit::BAD_INPUT, e)));
            None
        }
    };
    let paths = (
        exe,
        opts.ledger.as_deref().map_or(Ok(PathBuf::new()), completed),
        completed(&opts.tables),
        db.as_deref().map(completed),
    );
    let unit = match paths {
        (Ok(exe), Ok(ledger), Ok(tables), Some(Ok(db))) => {
            match Unit::new(&exe, &ledger, &tables, &db) {
                Ok(u) => Some(Unit {
                    name: name.to_string(),
                    web_port: opts.web_port,
                    outputs,
                    github: (opts.github == Github::Gh).then(|| "gh".to_string()),
                    ai: ai.as_ref().map(|a| a.unit.clone()),
                    gitleaks,
                    backups,
                    digest,
                    cswap,
                    board,
                    ..u
                }),
                Err(errors) => {
                    problems.extend(errors.into_iter().map(|e| (exit::BAD_INPUT, e)));
                    None
                }
            }
        }
        (exe, ledger, tables, db) => {
            for e in [
                exe.err(),
                ledger.err(),
                tables.err(),
                db.and_then(Result::err),
            ]
            .into_iter()
            .flatten()
            {
                problems.push((exit::BAD_INPUT, e));
            }
            None
        }
    };
    let (Some(dir), Some(unit), true) = (dir, unit, problems.is_empty()) else {
        return fail(&problems);
    };
    let file = dir.join(&file_name);
    let replacing = match std::fs::read(&file) {
        Ok(old) => match owned(&String::from_utf8_lossy(&old)) {
            Owned::Ours => true,
            other => {
                say(&not_ours(other, name, runtime, &file));
                return exit::NOT_DONE;
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => {
            eprintln!("讀不到已經在的服務檔 {}：{e}", file.display());
            return exit::BAD_INPUT;
        }
    };
    // 先寫送通知那份：主要那份指到它。
    let down = down_unit_text(name, &quote_exe(&unit.exe), &quote(&unit.db));
    let written = match write_down(&dir, name, &down) {
        Ok(Down::NotOurs(file)) => {
            eprintln!("{} 不是這裡寫的或被手改過，不動它", file.display());
            return exit::NOT_DONE;
        }
        Ok(_) => write_unit(&dir, &file, &unit_text(&unit)),
        Err(e) => Err(e),
    };
    if let Err(e) = written {
        eprintln!("{e}");
        return exit::BAD_INPUT;
    }
    say(&format!(
        "{}服務檔：{}\n  執行檔：{}\n  資料檔：{}\n  步驟表：{}\n  流水帳：{}\n  產出：{}\n  每天的備份：{}",
        if replacing { "換好" } else { "寫好" },
        file.display(),
        unit.exe,
        unit.db,
        unit.tables,
        if unit.ledger.is_empty() {
            "沒給（走到假的對外動作那一格會停下說要給）"
        } else {
            &unit.ledger
        },
        unit.outputs.as_deref().unwrap_or("資料檔旁邊"),
        (unit.backups.as_deref()).unwrap_or("沒給（不會自動備份，首頁會提醒）")
    ));
    if opts.cswap.is_none() {
        say("沒給 --cswap：條件到了的工作不會自己開始");
    }
    if opts.board.is_none() {
        say("沒給 --board：資料檔在預設位置時，工作不會有 C1004 這種編號，先用數字");
    }
    say(&match &ai {
        None => "  AI：假的（測試用，不花額度）；要叫真的 Claude Code 加 --ai claude".to_string(),
        Some(a) => format!(
            "  AI：真的 Claude Code，驗過的 {}；PATH 照你現在的終端機（{} 個資料夾），之後新裝的工具放在新資料夾要重裝一次",
            a.version, a.dirs
        ),
    });
    if unit.exe.contains("/target/debug/") || unit.exe.contains("/target/release/") {
        say(
            "提醒：這份程式在建置資料夾（target/）裡，資料夾刪掉服務就起不來；正式用先 cargo install 再裝",
        );
    }
    let extra = dir.join(format!("{file_name}.d"));
    if extra.is_dir() {
        say(&format!("另有補充設定 {}，會一起套用", extra.display()));
    }
    let steps = sys
        .daemon_reload()
        .and_then(|()| sys.enable(&file_name, runtime))
        .and_then(|()| sys.reset_failed(&file_name));
    if let Err(e) = steps {
        eprintln!("{e}");
        return exit::SYSTEM_FAILED;
    }
    match start_and_watch(sys, &file_name) {
        Ok(()) => {
            say(&format!(
                "{}，也起好了（等了 {} 秒還在跑）。看它在做什麼：journalctl --user -u {name} -f",
                if runtime {
                    "只裝到這次開機，重開機就不見"
                } else {
                    "已設成開機自己起"
                },
                WATCH_FOR.as_secs()
            ));
            exit::OK
        }
        Err(why) => {
            say(&format!(
                "沒起來：{why}。服務檔留著；處理完用 systemctl --user start {name} 再起，原因看 journalctl --user -u {name} -n 20"
            ));
            exit::NOT_DONE
        }
    }
}

/// `--ai claude` 裝之前查到的：寫進服務檔的那份、驗過的版本、PATH 幾個資料夾。
struct AiSetup {
    unit: UnitAi,
    version: String,
    dirs: usize,
}

/// `--ai claude` 時查三件事，錯一起回（不寫服務檔）；假 AI 回 `None`。
/// 1. 有給 7 天那道擋（`--ai-path-prepend`）：沒給的話控制程式照開、AI 一格都不起，裝了也白裝。
/// 2. 裝的當下的 PATH 找得到 `claude`（跟 `run` 同一套找法），而且寫得進服務檔（`path_text`）。
/// 3. 這個資料檔有驗過、能用的版本（`claude_versions::decide` 回用它、繼續用舊的、退回）：沒有的話服務起來網頁照開、
///    AI 卻先停著等驗，裝的人會以為好了，所以裝之前擋下、印先驗的那行。不在裝的時候順便驗：驗到一半沒過時服務檔要不要留下說不清。
fn ai_setup(
    opts: &Opts,
    places: &Places,
    db: Option<&Path>,
) -> Result<Option<AiSetup>, Vec<String>> {
    if opts.ai == Ai::Fake {
        return Ok(None);
    }
    let mut errors = Vec::new();
    let prepend = match crate::cmd_claude_check::check_prepend(opts.prepend.as_deref()) {
        Ok(Some(p)) => Some(p),
        Ok(None) => {
            errors.push(format!(
                "--ai claude 要給 --ai-path-prepend <資料夾>：{}",
                crate::cmd_claude_check::NO_PREPEND
            ));
            None
        }
        Err(why) => {
            errors.push(why);
            None
        }
    };
    let path = path_text(places.path.as_deref())
        .map_err(|why| errors.push(why))
        .ok();
    let found = path
        .as_ref()
        .map(|_| {
            places
                .path
                .as_ref()
                .and_then(|p| p.to_str())
                .unwrap_or_default()
        })
        .map(cmd_run::find_claude);
    let program = match found {
        Some(Ok(program)) => Some(program),
        Some(Err(why)) => {
            errors.push(why);
            None
        }
        // PATH 寫不進服務檔，上面報過了。
        None => None,
    };
    let version = match (&program, db) {
        (Some(program), Some(db)) => verified(program, db, prepend.as_deref())
            .map_err(|why| errors.push(why))
            .ok(),
        _ => None,
    };
    match (prepend, path, version) {
        (Some(prepend), Some((path, dirs)), Some(version)) if errors.is_empty() => {
            Ok(Some(AiSetup {
                unit: UnitAi { prepend, path },
                version,
                dirs,
            }))
        }
        _ => Err(errors),
    }
}

/// 這個資料檔有沒有驗過、能用的 Claude Code（照開場同一張判斷表）；有回會用的那版，沒有回給人看的一句話。
fn verified(program: &Path, db: &Path, prepend: Option<&str>) -> Result<String, String> {
    let paths = Paths::for_db(db);
    let (record, note) = claude_versions::read_record(&paths)?;
    if let Some(note) = note {
        return Err(note);
    }
    let candidate = Detector::default().detect(program);
    let present = |p: &Path| p.is_file();
    let exe = std::env::current_exe().map_err(|e| format!("找不到這支程式自己在哪：{e}"))?;
    let db = std::path::absolute(db).unwrap_or_else(|_| db.to_path_buf());
    let check = check_cmd(&exe, program, &db, prepend);
    match claude_versions::decide(&record, &candidate, crate::cmd_job::now(), None, &present) {
        Action::Use(p) | Action::Fallback { to: p, .. } | Action::Keep { using: p, .. } => {
            Ok(p.version)
        }
        Action::CheckNow { .. } => Err(format!(
            "還沒有驗過的 Claude Code：先跑 {check}（約 3 分鐘），過了再裝"
        )),
        Action::Stop(why) => Err(format!(
            "{}。修好之後先跑 {check}（約 3 分鐘），過了再裝",
            idle_what(&Idle::from(why))
        )),
    }
}

/// gitleaks 的路徑轉成寫進服務檔的字。
fn gitleaks_text(p: &Path) -> Result<String, String> {
    absolute_text("--gitleaks", "gitleaks ", p)
}

/// 放備份的資料夾轉成寫進服務檔的字。
fn backups_text(p: &Path) -> Result<String, String> {
    absolute_text("--backups", "放備份的資料夾", p)
}

/// 放每日整理的資料夾轉成寫進服務檔的字。
fn digest_text(p: &Path) -> Result<String, String> {
    absolute_text("--digest", "放每日整理的資料夾", p)
}

/// 讀用量的 cswap 轉成寫進服務檔的字。
fn cswap_text(p: &Path) -> Result<String, String> {
    absolute_text("--cswap", "cswap ", p)
}

/// 舊看板的資料夾轉成寫進服務檔的字。
fn board_text(p: &Path) -> Result<String, String> {
    absolute_text("--board", "舊看板的資料夾", p)
}

/// 要是絕對路徑、UTF-8、沒有換行或控制字元。
fn absolute_text(flag: &str, what: &str, p: &Path) -> Result<String, String> {
    match p.to_str() {
        _ if !p.is_absolute() => Err(format!("{flag} 要給絕對路徑，給的是 {}", p.display())),
        None => Err(format!(
            "{what}的路徑不是 UTF-8，服務檔寫不進去：{}",
            p.display()
        )),
        Some(s) if s.chars().any(char::is_control) => Err(format!(
            "{what}的路徑有換行或控制字元，服務檔寫不進去：{s:?}"
        )),
        Some(s) => Ok(s.to_string()),
    }
}

/// 在服務檔的啟動參數補上 `--gitleaks <路徑>`（怎麼改見 `edit_unit`）；已經有 `--gitleaks` 就印「已經有了」、回 0，不動。
pub fn add_gitleaks(
    name: &str,
    runtime: bool,
    gitleaks: &Path,
    places: &Places,
    sys: &Systemctl,
) -> u8 {
    let path = gitleaks_text(gitleaks)
        .and_then(|p| crate::outbound::gitleaks::fingerprint(gitleaks).map(|_| p));
    edit_unit(name, runtime, places, sys, path, |text, path| {
        Ok(match with_gitleaks(text, path)? {
            None => Edit::Same("已經有 --gitleaks，不動".to_string()),
            Some(new) => Edit::New {
                text: new,
                did: format!("的啟動參數補上 --gitleaks {path}"),
                then: None,
            },
        })
    })
}

/// 在服務檔的啟動參數補上 `--backups <資料夾>`（怎麼改見 `edit_unit`）；已經有而且一樣就不動，不一樣就換掉，印舊的與新的。
/// 那個資料夾現在在不在不查：硬碟可能剛好沒接。
pub fn add_backups(
    name: &str,
    runtime: bool,
    backups: &Path,
    places: &Places,
    sys: &Systemctl,
) -> u8 {
    let path = backups_text(backups);
    edit_unit(name, runtime, places, sys, path, |text, path| {
        Ok(match with_backups(text, path)? {
            None => Edit::Same(format!("的 --backups 已經是 {path}，不動")),
            Some((new, None)) => Edit::New {
                text: new,
                did: format!("的啟動參數補上 --backups {path}"),
                then: None,
            },
            Some((new, Some(old))) => Edit::New {
                text: new,
                did: format!("的 --backups 從 {old} 換成 {path}"),
                then: Some(format!(
                    "本機保護清單（guard.toml）裡有 {old} 的話，先改成新的再重起：不改的話，判斷 AI 動作時還會去看舊的那顆硬碟，新的位置測試環境那支也擋不到"
                )),
            },
        })
    })
}

/// 在服務檔的啟動參數補上 `--digest <資料夾>`，規矩同 `add_backups`；資料夾在不在不查，不在的話首頁會寫。
pub fn add_digest(
    name: &str,
    runtime: bool,
    digest: &Path,
    places: &Places,
    sys: &Systemctl,
) -> u8 {
    let path = digest_text(digest);
    edit_unit(name, runtime, places, sys, path, |text, path| {
        Ok(match with_digest(text, path)? {
            None => Edit::Same(format!("的 --digest 已經是 {path}，不動")),
            Some((new, old)) => Edit::New {
                text: new,
                did: match old {
                    None => format!("的啟動參數補上 --digest {path}"),
                    Some(old) => format!("的 --digest 從 {old} 換成 {path}"),
                },
                then: None,
            },
        })
    })
}

/// 在服務檔的啟動參數補上 `--cswap <路徑>`，規矩同 `add_backups`；不是能執行的檔就不寫：
/// 寫進去也讀不到用量，等到條件的工作會一直停著。
pub fn add_cswap(name: &str, runtime: bool, cswap: &Path, places: &Places, sys: &Systemctl) -> u8 {
    use std::os::unix::fs::PermissionsExt;
    let path = cswap_text(cswap).and_then(|p| match std::fs::metadata(cswap) {
        Ok(m) if m.is_file() && m.permissions().mode() & 0o111 != 0 => Ok(p),
        Ok(_) => Err(format!("cswap 不是能執行的檔：{p}")),
        Err(e) => Err(format!("讀不到 cswap {p}：{e}")),
    });
    edit_unit(name, runtime, places, sys, path, |text, path| {
        Ok(match with_cswap(text, path)? {
            None => Edit::Same(format!("的 --cswap 已經是 {path}，不動")),
            Some((new, old)) => Edit::New {
                text: new,
                did: match old {
                    None => format!("的啟動參數補上 --cswap {path}"),
                    Some(old) => format!("的 --cswap 從 {old} 換成 {path}"),
                },
                then: None,
            },
        })
    })
}

/// 在服務檔的啟動參數補上 `--board <資料夾>`，規矩同 `add_backups`；裡面沒有舊看板的鎖檔就不寫：
/// 指錯資料夾的話，每件工作的編號會一直空著。
pub fn add_board(name: &str, runtime: bool, board: &Path, places: &Places, sys: &Systemctl) -> u8 {
    let path = board_text(board).and_then(|p| {
        if board.join(BOARD_LOCK).is_file() {
            Ok(p)
        } else {
            Err(format!("{p} 不像舊看板：裡面沒有 {BOARD_LOCK}"))
        }
    });
    edit_unit(name, runtime, places, sys, path, |text, path| {
        Ok(match with_board(text, path)? {
            None => Edit::Same(format!("的 --board 已經是 {path}，不動")),
            Some((new, old)) => Edit::New {
                text: new,
                did: match old {
                    None => format!("的啟動參數補上 --board {path}"),
                    Some(old) => format!("的 --board 從 {old} 換成 {path}"),
                },
                then: None,
            },
        })
    })
}

/// 送「foreman 停了」那份寫得怎樣。
enum Down {
    Wrote,
    Same,
    NotOurs(PathBuf),
}

/// 寫那份：一樣就不動；被手改過、不是這裡寫的不碰。
fn write_down(dir: &Path, name: &str, text: &str) -> Result<Down, String> {
    let file = dir.join(down_name(name));
    match std::fs::read(&file) {
        Ok(old) if old == text.as_bytes() => return Ok(Down::Same),
        Ok(old) if owned(&String::from_utf8_lossy(&old)) != Owned::Ours => {
            return Ok(Down::NotOurs(file));
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("讀不到 {}：{e}", file.display())),
    }
    write_unit(dir, &file, text).map(|()| Down::Wrote)
}

/// 已經裝好的服務補上「停了、不會自己起來」時送通知的那份與主要那份的兩行（怎麼改見 `edit_unit`）。
/// 補完跟重裝的一字不差；兩邊都對就不動。主要那份不用改、只補了送通知那份時，`edit_unit` 不會重新載入，這裡自己叫。
pub fn add_down_notice(name: &str, runtime: bool, places: &Places, sys: &Systemctl) -> u8 {
    let dir = places.pick(runtime).map(|(dir, _)| dir);
    let mut wrote = false;
    let code = edit_unit(name, runtime, places, sys, dir, |text, dir| {
        let (exe, db) = exe_and_db(text)?;
        match write_down(dir, name, &down_unit_text(name, exe, db))? {
            Down::NotOurs(file) => {
                return Err(format!("{} 不是這裡寫的或被手改過，不動它", file.display()));
            }
            Down::Wrote => wrote = true,
            Down::Same => {}
        }
        Ok(match with_down_notice(text, name)? {
            None if wrote => Edit::Same(format!("不用改；補好 {}", down_name(name))),
            None => Edit::Same("已經會在停了時送通知，不動".to_string()),
            Some(new) => Edit::New {
                text: new,
                did: "補上停了時送通知".to_string(),
                then: None,
            },
        })
    });
    if code == exit::OK
        && wrote
        && let Err(e) = sys.daemon_reload()
    {
        eprintln!("{e}");
        return exit::SYSTEM_FAILED;
    }
    code
}

/// 服務檔裡執行檔與資料檔那兩段（連雙引號，已經跳脫的原文）。
fn exe_and_db(text: &str) -> Result<(&str, &str), String> {
    let line = (text.lines().find_map(|l| l.strip_prefix("ExecStart=")))
        .ok_or("服務檔裡找不到 ExecStart")?;
    let quoted_at = |from: usize| {
        let inside = line.get(from + 1..)?;
        let end = from + 1 + closing_quote(inside)? + 1;
        line.get(from..end)
    };
    // 執行檔那段沒有跳脫的字（`Unit::new` 擋）。`--db` 前面一定是步驟表那段的收尾雙引號，
    // 別的值裡夾著 ` --db "` 會先寫成 `\"`，不會認錯。
    let exe = quoted_at(0).ok_or("ExecStart 的執行檔沒有收尾的雙引號")?;
    let flag = "\" --db \"";
    let at = line.find(flag).ok_or("ExecStart 沒有 --db")? + flag.len() - 1;
    let db = quoted_at(at).ok_or("ExecStart 的 --db 沒有收尾的雙引號")?;
    Ok((exe, db))
}

/// 服務檔全文補上 `OnFailure=` 與 `RestartMode=direct`（位置跟 `unit_text` 一樣）；都有了回 `Ok(None)`。
pub fn with_down_notice(text: &str, name: &str) -> Result<Option<String>, String> {
    let (_, body) = text.split_once('\n').unwrap_or((text, ""));
    let on_failure = format!("{ON_FAILURE}{}", down_name(name));
    let mut out = String::with_capacity(body.len() + 80);
    let mut found = 0;
    for line in body.lines() {
        // 舊的先拿掉再寫在固定的位置：只有一半的也補得對。
        if line.starts_with(ON_FAILURE) || line == DIRECT {
            continue;
        }
        if line == "[Service]" {
            out.push_str(&format!("{on_failure}\n"));
            found += 1;
        }
        out.push_str(line);
        out.push('\n');
        if line == "Type=exec" {
            out.push_str(&format!("{DIRECT}\n"));
            found += 1;
        }
    }
    if found != 2 {
        return Err("服務檔裡找不到 [Service] 或 Type=exec".to_string());
    }
    Ok((out != body).then(|| format!("{MARK_HEAD}{}{MARK_TAIL}\n{out}", mark_of(&out))))
}

/// 改服務檔的結果：不用動，或新的全文。
enum Edit {
    Same(String),
    New {
        text: String,
        /// 做了什麼，接在檔名後面。
        did: String,
        /// 另外要提醒的一句。
        then: Option<String>,
    },
}

/// 只改服務檔啟動參數的一項、其餘原樣，換掉第一行的指紋、重新載入，不重起（換版時重起由 `scripts/stage.sh` 做）。
/// 為什麼不重跑 `service install`：正式那份的參數要從服務檔逐項抄回來，抄漏一項就換掉了你的設定；這裡只動一項。
/// - 服務檔被手改過、不是這裡寫的 → 不動、回 1（說明配合換版當下：新版已裝、服務還沒重起）。
/// - 指紋用同一個 `mark_of` 重算：改完之後重裝、移除都認得是這裡寫的。
fn edit_unit<T>(
    name: &str,
    runtime: bool,
    places: &Places,
    sys: &Systemctl,
    value: Result<T, String>,
    edit: impl FnOnce(&str, &T) -> Result<Edit, String>,
) -> u8 {
    let picked = check_name(name)
        .and(value)
        .and_then(|value| Ok((value, places.pick(runtime)?.0)));
    let (value, dir) = match picked {
        Ok(v) => v,
        Err(why) => {
            eprintln!("{why}");
            return exit::BAD_INPUT;
        }
    };
    let file = dir.join(format!("{name}.service"));
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("讀不到服務檔 {}：{e}", file.display());
            return exit::BAD_INPUT;
        }
    };
    match owned(&text) {
        Owned::Ours => {}
        other => {
            eprintln!(
                "沒有照做：{} {}，不動它。服務檔手改過的話，先把手改的部分改回、或照 README 重裝（foreman service install …），再重跑這個換版指令",
                file.display(),
                if other == Owned::Edited {
                    "被手改過（指紋對不上）"
                } else {
                    "不是 foreman service install 寫的（第一行沒有標記）"
                }
            );
            return exit::NOT_DONE;
        }
    }
    let (new, did, then) = match edit(&text, &value) {
        Err(why) => {
            eprintln!("沒有照做：{why}（{}）", file.display());
            return exit::NOT_DONE;
        }
        Ok(Edit::Same(why)) => {
            say(&format!("{} {why}", file.display()));
            return exit::OK;
        }
        Ok(Edit::New { text, did, then }) => (text, did, then),
    };
    if let Err(e) = write_unit(&dir, &file, &new) {
        eprintln!("{e}");
        return exit::BAD_INPUT;
    }
    if let Err(e) = sys.daemon_reload() {
        eprintln!("{e}");
        return exit::SYSTEM_FAILED;
    }
    say(&format!(
        "{} {did}，已重新載入；還沒重起，重起後生效",
        file.display()
    ));
    if let Some(then) = then {
        say(&then);
    }
    exit::OK
}

/// 服務檔全文補上 `--gitleaks`（見 `add_gitleaks`）：已經有了回 `Ok(None)`；找不到 `ExecStart="…" run` 回錯。
pub fn with_gitleaks(text: &str, path: &str) -> Result<Option<String>, String> {
    with_args(text, |backups, rest| {
        (!rest.contains(" --gitleaks ")).then(|| {
            let kept = backups.map_or_else(String::new, |b| format!(" --backups \"{b}\""));
            format!("{kept}{}{rest}", gitleaks_arg(Some(path)))
        })
    })
}

/// 服務檔全文補上或換掉 `--backups`（見 `add_backups`）：回（新的全文, 換掉的舊值）；已經是它回 `Ok(None)`。
pub fn with_backups(text: &str, path: &str) -> Result<Option<(String, Option<String>)>, String> {
    let mut old = None;
    let new = with_args(text, |backups, rest| {
        let same = backups.is_some_and(|b| format!("\"{b}\"") == quote(path));
        old = backups.map(unquoted);
        (!same).then(|| format!("{}{rest}", backups_arg(Some(path))))
    })?;
    Ok(new.map(|text| (text, old)))
}

/// 服務檔全文補上或換掉 `--digest`，回的同 `with_backups`。位置固定在 `--backups`、`--gitleaks` 之後
/// （`unit_text` 只寫在那裡），一段一段照順序跳過，別的值裡夾著 ` --digest ` 不會認錯。
pub fn with_digest(text: &str, path: &str) -> Result<Option<(String, Option<String>)>, String> {
    let (mut old, mut bad) = (None, None);
    let new = with_args(text, |backups, rest| {
        let (before, value, after) = split_digest(rest).map_err(|why| bad = Some(why)).ok()?;
        old = value.map(unquoted);
        let kept = backups.map_or_else(String::new, |b| format!(" --backups \"{b}\""));
        let new = digest_arg(Some(path));
        (old.as_deref() != Some(path)).then(|| format!("{kept}{before}{new}{after}"))
    })?;
    match bad {
        Some(why) => Err(why),
        None => Ok(new.map(|text| (text, old))),
    }
}

/// 服務檔全文補上或換掉 `--cswap`，回的同 `with_backups`。位置固定在 `--digest` 之後（`unit_text` 只寫在那裡）：
/// `split_digest` 要 `--gitleaks`、`--digest` 連著，插在它們中間的話，下次 `add-digest` 會寫出兩個 `--digest`。
pub fn with_cswap(text: &str, path: &str) -> Result<Option<(String, Option<String>)>, String> {
    let (mut old, mut bad) = (None, None);
    let new = with_args(text, |backups, rest| {
        let split = split_digest(rest).and_then(|(_, _, tail)| {
            let (value, after) = split_flag(tail, " --cswap \"")?;
            Ok((&rest[..rest.len() - tail.len()], value, after))
        });
        let (before, value, after) = split.map_err(|why| bad = Some(why)).ok()?;
        old = value.map(unquoted);
        let kept = backups.map_or_else(String::new, |b| format!(" --backups \"{b}\""));
        let new = cswap_arg(Some(path));
        (old.as_deref() != Some(path)).then(|| format!("{kept}{before}{new}{after}"))
    })?;
    match bad {
        Some(why) => Err(why),
        None => Ok(new.map(|text| (text, old))),
    }
}

/// 服務檔全文補上或換掉 `--board`，回的同 `with_backups`。位置固定在 `--cswap` 之後（`unit_text` 只寫在那裡）。
pub fn with_board(text: &str, path: &str) -> Result<Option<(String, Option<String>)>, String> {
    let (mut old, mut bad) = (None, None);
    let new = with_args(text, |backups, rest| {
        let split = split_digest(rest).and_then(|(_, _, tail)| {
            let (_, tail) = split_flag(tail, " --cswap \"")?;
            let (value, after) = split_flag(tail, " --board \"")?;
            Ok((&rest[..rest.len() - tail.len()], value, after))
        });
        let (before, value, after) = split.map_err(|why| bad = Some(why)).ok()?;
        old = value.map(unquoted);
        let kept = backups.map_or_else(String::new, |b| format!(" --backups \"{b}\""));
        let new = board_arg(Some(path));
        (old.as_deref() != Some(path)).then(|| format!("{kept}{before}{new}{after}"))
    })?;
    match bad {
        Some(why) => Err(why),
        None => Ok(new.map(|text| (text, old))),
    }
}

/// 開頭是 `flag`（連同左引號，像 ` --digest "`）的話拆成（引號裡的原文, 其餘）；不是就整段都是其餘。
fn split_flag<'a>(at: &'a str, flag: &str) -> Result<(Option<&'a str>, &'a str), String> {
    let Some(value) = at.strip_prefix(flag) else {
        return Ok((None, at));
    };
    let q = closing_quote(value)
        .ok_or_else(|| format!("ExecStart 的{}沒有收尾的雙引號", flag.trim_end_matches('"')))?;
    Ok((Some(&value[..q]), &value[q + 1..]))
}

/// ` --backups` 後面的參數拆成（` --gitleaks` 那段, ` --digest` 引號裡的原文, 其餘）。
fn split_digest(rest: &str) -> Result<(&str, Option<&str>, &str), String> {
    let (_, at) = split_flag(rest, " --gitleaks \"")?;
    let before = &rest[..rest.len() - at.len()];
    let (value, after) = split_flag(at, " --digest \"")?;
    Ok((before, value, after))
}

/// 換掉 `ExecStart` 那行 ` run` 後面的參數、重算指紋。`change` 拿到（`--backups` 引號裡的原文, 它後面的其餘）、回新的整段；回 `None` 是不用改。
/// 從執行檔那段雙引號結束之後找 ` run`：執行檔路徑本身可能含 ` run` 這幾個字，不找第一個。
/// `--backups` 只認緊接在 ` run` 後面的（`unit_text` 只寫在那裡），別的值裡夾著這幾個字不會認錯。
fn with_args(
    text: &str,
    change: impl FnOnce(Option<&str>, &str) -> Option<String>,
) -> Result<Option<String>, String> {
    let (_, body) = text.split_once('\n').unwrap_or((text, ""));
    let start = "ExecStart=\"";
    let line = (body.split('\n').find(|l| l.starts_with(start)))
        .ok_or_else(|| "服務檔裡找不到 ExecStart".to_string())?;
    // 執行檔那段裡沒有雙引號（`Unit::new` 擋），所以第一個雙引號就是結尾。
    let (exe, after) =
        (line[start.len()..].split_once('"')).ok_or("ExecStart 的執行檔沒有收尾的雙引號")?;
    let args = after
        .strip_prefix(" run")
        .ok_or("ExecStart 的執行檔後面不是 run")?;
    let (backups, rest) = match args.strip_prefix(" --backups \"") {
        None => (None, args),
        Some(value) => {
            let end = closing_quote(value).ok_or("ExecStart 的 --backups 沒有收尾的雙引號")?;
            (Some(&value[..end]), &value[end + 1..])
        }
    };
    let Some(args) = change(backups, rest) else {
        return Ok(None);
    };
    let body = body.replacen(line, &format!("{start}{exe}\" run{args}"), 1);
    Ok(Some(format!(
        "{MARK_HEAD}{}{MARK_TAIL}\n{body}",
        mark_of(&body)
    )))
}

/// `quote` 寫的那一段裡，第一個沒有跳脫的雙引號在哪。
fn closing_quote(s: &str) -> Option<usize> {
    let mut skip = false;
    s.char_indices().find_map(|(i, c)| {
        let end = c == '"' && !skip;
        skip = c == '\\' && !skip;
        end.then_some(i)
    })
}

/// `quote` 引號裡的原文換回原本的字。
fn unquoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    // 這四種都是兩個字代表一個：`\\`、`\"`、`%%`、`$$`，取後面那個。
    while let Some(c) = it.next() {
        out.push(match c {
            '\\' | '%' | '$' => it.next().unwrap_or(c),
            c => c,
        });
    }
    out
}

/// 同一個資料夾先寫暫存檔再改名：寫到一半被砍，系統不會讀到半份服務檔。
fn write_unit(dir: &Path, file: &Path, text: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("建不了 {}：{e}", dir.display()))?;
    let tmp = dir.join(format!(
        ".{}.tmp-{}",
        file.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, file))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("寫不了服務檔 {}：{e}", file.display())
        })
}

/// 被手改過、或不是這裡寫的：不動它，印要你自己下的指令。
fn not_ours(how: Owned, name: &str, runtime: bool, file: &Path) -> String {
    let why = match how {
        Owned::Edited => "被手改過（指紋對不上）",
        _ => "不是 foreman service install 寫的（第一行沒有標記）",
    };
    format!(
        "沒有照做：{} {why}，不動它。要換掉或拿掉，自己下：\n  systemctl --user disable{} --now {name}\n  rm {}",
        file.display(),
        if runtime { " --runtime" } else { "" },
        crate::cmd_job::shell_word(&file.to_string_lossy())
    )
}

/// 起服務、看 `WATCH_FOR`，回沒起來的原因（`install` 印這一句）。
/// 一律 restart：檔被人刪過、單位卻還在跑時，start 什麼都不做，會跑著舊參數卻說起好了。
/// 控制程式起來後幾十毫秒就結束時（例如另一支程式握著資料檔，結束碼 3），系統可能先看到它結束、
/// 還沒算它起好，restart 就回失敗（2026-12-14 實測：機器忙時 300 次有 108 次）。所以起不了也照樣看它怎麼結束的，
/// 只多一道：這次真的起過（起之後的 `InvocationID` 不是空的、跟起之前不同）才看，不然讀到的是上一次留下的結束碼。
/// 起之前是空字串也算不同：`install` 先 `reset-failed`，那一步會把停在失敗的單位整個清掉、編號變空。
/// 起之前或之後問不到（`show` 本身失敗）、之後是空的、前後相同：照舊說系統回的那句。
/// 拿掉「起不了也看」tests/service_unit.rs 的「起不了」第一列會紅；拿掉「這次真的起過」第三列會紅；
/// 把起之前的空字串當成問不到，第二列（第一次裝）會紅。
pub fn start_and_watch(sys: &Systemctl, unit: &str) -> Result<(), String> {
    let before = sys.invocation(unit);
    match sys.restart(unit) {
        Ok(()) => watch(sys, unit),
        Err(e) => {
            let after = sys.invocation(unit);
            let this_time = match (&before, &after) {
                (Ok(before), Ok(after)) => !after.is_empty() && after != before,
                _ => false,
            };
            if this_time {
                watch(sys, unit)
            } else {
                Err(format!("叫系統起它失敗：{e}"))
            }
        }
    }
}

/// 起了之後看 `WATCH_FOR`：每次都要是 `active/running`、也沒被系統重起過才算起好了。
/// 沒起來回說明：看過控制程式結束（自己結束看結束碼，被訊號砍掉看訊號）就說最後一次是怎麼結束的，
/// 被系統重起過另外說；都沒看過就說系統回報的結果。
pub fn watch(sys: &Systemctl, unit: &str) -> Result<(), String> {
    let keys = [
        "ActiveState",
        "SubState",
        "Result",
        "ExecMainCode",
        "ExecMainStatus",
        "NRestarts",
    ];
    let until = Instant::now() + WATCH_FOR;
    let mut ended: Option<String> = None;
    loop {
        let p = sys.show(unit, &keys)?;
        if let Some(how) = ended_how(prop(&p, "ExecMainCode"), prop(&p, "ExecMainStatus")) {
            ended = Some(how);
        }
        let restarted = prop(&p, "NRestarts").parse::<u64>().unwrap_or(0) > 0;
        let running = prop(&p, "ActiveState") == "active" && prop(&p, "SubState") == "running";
        if restarted || !running {
            let mut why = match ended {
                Some(how) => format!("控制程式起來後馬上{how}"),
                None => format!(
                    "系統回報 {}（{}／{}）",
                    prop(&p, "Result"),
                    prop(&p, "ActiveState"),
                    prop(&p, "SubState")
                ),
            };
            if restarted {
                why.push_str("，已經被系統重起過");
            }
            return Err(why);
        }
        if Instant::now() >= until {
            return Ok(());
        }
        std::thread::sleep(WATCH_EVERY);
    }
}

/// 主程序上一次怎麼結束的（`ExecMainCode`：1 自己結束、2 被訊號砍掉、3 被訊號砍掉並留下記憶體傾印）。
/// 還沒結束過、或自己以 0 結束的回 `None`（以 0 結束不是原因，被重起這件事另外說）。
fn ended_how(code: &str, status: &str) -> Option<String> {
    let status: i64 = status.parse().ok()?;
    match code {
        "1" if status != 0 => Some(format!("結束了，結束碼 {status}{}", meaning(status))),
        "2" | "3" => Some(format!("被訊號 {status} 砍掉了")),
        _ => None,
    }
}

/// 控制程式結束碼的白話說明。
fn meaning(code: i64) -> &'static str {
    match u8::try_from(code) {
        Ok(c) if c == exit::BAD_INPUT => "（參數或檔案錯了）",
        Ok(c) if c == exit::BUSY => "（另一支程式正在寫同一個資料檔）",
        Ok(c) if c == exit::TRY_AGAIN => "（寫資料檔的那一半停了，系統會再起）",
        Ok(c) if c == exit::CLAUDE_UNTESTED => "（沒有驗過、能用的 Claude Code）",
        // systemd 執行不了程式時記的碼（EXIT_EXEC）：檢查之後、起之前執行檔被刪掉或改掉權限。
        Ok(203) => "（執行檔不在或不能執行）",
        _ => "",
    }
}

/// 拿掉。步驟：看服務檔是不是這裡寫的 → 停掉並取消開機自己起 → 刪檔 → reload → 失敗狀態歸零 → 確認系統不認得它了。
pub fn remove(name: &str, runtime: bool, places: &Places, sys: &Systemctl) -> u8 {
    let mut problems: Problems = Vec::new();
    if let Err(e) = check_name(name) {
        problems.push((exit::BAD_INPUT, e));
    }
    let picked = match places.pick(runtime) {
        Ok(p) => Some(p),
        Err(e) => {
            problems.push((exit::BAD_INPUT, e));
            None
        }
    };
    let Some((dir, other)) = picked.filter(|_| problems.is_empty()) else {
        return fail(&problems);
    };
    let file_name = format!("{name}.service");
    let file = dir.join(&file_name);
    match std::fs::read(&file) {
        Ok(text) => match owned(&String::from_utf8_lossy(&text)) {
            Owned::Ours => {}
            other => {
                say(&not_ours(other, name, runtime, &file));
                return exit::NOT_DONE;
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut msg = format!("沒有照做：沒有這個服務檔：{}", file.display());
            if let Some(o) = other.map(|o| o.join(&file_name)).filter(|o| o.exists()) {
                msg.push_str(&format!(
                    "\n另一處有：{}；要拿掉那一份，{} --runtime 再跑一次",
                    o.display(),
                    if runtime { "拿掉" } else { "加上" }
                ));
            }
            say(&msg);
            return exit::NOT_DONE;
        }
        Err(e) => {
            eprintln!("讀不到服務檔 {}：{e}", file.display());
            return exit::BAD_INPUT;
        }
    }
    if let Err(e) = sys.disable_now(&file_name, runtime) {
        eprintln!("{e}");
        return exit::SYSTEM_FAILED;
    }
    let down = dir.join(down_name(name));
    // 送通知那份：不是這裡寫的、被手改過的留著。
    let down_ours = std::fs::read(&down)
        .is_ok_and(|text| owned(&String::from_utf8_lossy(&text)) == Owned::Ours);
    for file in [Some(&file), down_ours.then_some(&down)]
        .into_iter()
        .flatten()
    {
        match std::fs::remove_file(file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                eprintln!("停了，但刪不掉服務檔 {}：{e}", file.display());
                return exit::BAD_INPUT;
            }
        }
    }
    if let Err(e) = gone(sys, &file_name) {
        eprintln!("{e}");
        return exit::SYSTEM_FAILED;
    }
    if down_ours {
        // 它上次沒送成的話會一直列在失敗的單位裡；清不掉不影響這裡做完。
        let _ = sys.reset_failed(&down_name(name));
    }
    say(&format!(
        "停了、取消開機自己起、刪掉服務檔：{}\n還在跑的工人不受影響，做完的結果留在它的資料夾，下次控制程式起來再收。",
        file.display()
    ));
    let extra = dir.join(format!("{file_name}.d"));
    if extra.is_dir() {
        say(&format!(
            "補充設定 {} 留著，要拿掉請自己刪",
            extra.display()
        ));
    }
    exit::OK
}

/// 刪檔之後：reload，停在失敗狀態的歸零，確認系統不認得它（`not-found` 而且 `inactive`）。
fn gone(sys: &Systemctl, unit: &str) -> Result<(), String> {
    let keys = ["LoadState", "ActiveState"];
    sys.daemon_reload()?;
    let mut p = sys.show(unit, &keys)?;
    // 停在失敗狀態的，刪檔加 reload 後是 not-found＋failed，要 reset-failed 才會被系統放掉。
    if prop(&p, "ActiveState") == "failed" {
        sys.reset_failed(unit)?;
        p = sys.show(unit, &keys)?;
    }
    if prop(&p, "LoadState") == "not-found" && prop(&p, "ActiveState") == "inactive" {
        Ok(())
    } else {
        Err(format!(
            "服務檔刪了，系統還認得 {unit}（LoadState={}、ActiveState={}）；看 systemctl --user status {unit}",
            prop(&p, "LoadState"),
            prop(&p, "ActiveState")
        ))
    }
}
