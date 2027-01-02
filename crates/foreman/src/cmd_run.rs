//! `foreman run`：在前景每隔一段時間巡一輪（預設每秒），有做事才印一行；停下時印一行總結。
//!
//! - 參數與檔案一次查完、全部錯一起印（結束碼 2）；資料檔另一支程式在寫，結束碼 3。結束碼只從 `exit.rs` 拿
//!   （服務檔照那份決定哪些不重起；這裡寫死數字 `tests/exit_codes_one_place.rs` 會紅）。
//! - 巡查跑著時握著資料檔的寫入權不放（資料檔同時只有一支程式能寫）；`job` 的寫入指令從資料檔旁邊的
//!   指令通道（`inbox`）把要求交進來，跟巡查排同一隊寫，每個要求印一行。通道開不了（路徑太長）結束碼 2。
//!   路徑太長在開頭的檢查就擋（`service install` 也跑同一段）；其他開不了的（刪不掉舊的、綁不上，含開檔數滿、
//!   磁碟滿這類暫時的）也是 2、裝成服務時不重起，要手動 `systemctl --user start`：分不出暫時與否，刻意不處理。
//! - 第一次收到 Ctrl-C（SIGINT）或 SIGTERM：做完這一輪才停，結束碼 0。第二次：馬上停（130／143），
//!   給「這一輪卡住了」時用；跟被強制砍一樣，資料檔與流水帳都不會壞（`tests/run_kill.rs` 真的砍過）。
//! - 印的規則：這一輪有做事、出了上一輪沒有的錯、多了上一輪沒有的讀不回來的工作，才印；
//!   錯誤只印這一輪新出現的。同一個錯每秒都會再遇到一次，每秒印會把畫面洗掉。
//! - 資料檔每天自動備份一份到 `--backups`（`backup_daily.rs`）；沒給照開，頁頂亮提醒。
//! - 每分鐘用 `--cswap` 那支讀一次 7 天用量（`pace_watch.rs`）；沒給照開，但等到條件的工作不會自己開始。
//! - 工作合進主分支之後，你電腦上那份專案跟著更新（`local_repo/`）；更新不了頁頂亮提醒，工作照做。
//! - 這一版附的步驟表還沒發布時頁頂亮提醒（`shipped.rs`），不自動發布。
//! - 大檢查沒過、或它的定時停了，頁頂亮提醒（`batch_watch.rs`）；只有資料檔在預設位置時看。
//! - 電腦上其他定時工作停了、沒做成，頁頂亮提醒（`timer_watch.rs`，另一條執行緒讀）；也只有資料檔在預設位置時看。
//! - 這台電腦多了你沒認過的登入鑰匙、開機自動執行，頁頂亮提醒（`access.rs`，另一條執行緒看）；也只有資料檔在預設位置時看。
//! - 停著等你滿 2 小時的工作，清掉它的編譯結果（`build_sweep.rs`）；在巡查這條搬走，另一條執行緒刪。
//! - 工作停下等你、這支停過、卡住時送一則到 Google Chat（`notify/`，另一條執行緒）；沒貼收訊網址就不送。
//! - 重試：每一輪本身就是重試，哪些錯會停見 `engine/mod.rs` 檔頭（只有寫入的那一支停了才停）。
//! - 網頁跟著開（`web/`，預設 `http://127.0.0.1:7341/`，`--web-port` 換）。起不來（埠被佔）印一行「網頁開不了」，巡查照跑。
//!
//! 刻意不處理：
//! - 被第二次訊號或強制砍收掉時不印總結（跟被砍一樣）。
//! - 寫入的那一支停了（`Closed`）不在程式裡重開，印一句、結束碼 75（`exit::TRY_AGAIN`）：裝成服務時系統會重起（`cmd_service.rs`）。
//! - AI 格子交給工人（`worker::watch::Watcher`，經過使用者層 systemd 起），AI 預設是假 AI（`foreman fake-ai`）；
//!   `--ai claude` 叫真的 Claude Code，而且只用在這台機器驗過的那一份（`claude_versions.rs`）：啟動時在 PATH 找到 `claude`、
//!   讀它的版本，照判斷表決定用哪一份。PATH 上那支沒驗過、有驗過的舊版就先用舊版並印一行。
//!   一份能用的都沒有（沒驗過、驗不過、找不到、紀錄讀不到這些）照樣開網頁與巡查，只有要叫 AI 的步驟先等：
//!   印 `AI 沒在跑：<原因>`、頁頂同一句，該驗的在背景驗，有了就自己接上。開著時每 10 分鐘（`--claude-every`；沒有能用的時每分鐘）
//!   看一次版本，新版在背景驗、過了之後新派的工人改用新版；正在用的那一份被刪掉或手動重驗沒過時退回上一個驗過的（`claude_keeper.rs`）。
//!   開場先收掉上次背景驗到一半被強制砍留下的驗的工人。`--ai-path-prepend` 的資料夾排到 AI 的 PATH 最前面。
//!   登入有沒有過期這裡驗不到，過期時第一格以「Claude Code 回報出錯」停下。每次執行的資料夾放在資料檔旁邊的 `<資料檔名>-runs/`（`runs_dir`），
//!   AI 做事的資料夾放在 `<資料檔名>-work/`（`work_dir`，每件工作一個）。
//! - 被砍掉或重開後，還在跑的工人照樣做；重開後第一輪核對它們是不是當初起的那一支，
//!   印「接回工人 N 個」或「對不上收掉 N 個」（`worker::watch` 檔頭「重開後核對」）。

use crate::access;
use crate::backup_daily::Daily;
use crate::batch_watch::BatchWatch;
use crate::build_sweep::BuildSweep;
use crate::checks_queue;
use crate::claude_keeper::{
    self, IDLE_HEAD, Idle, Keeper, Pinned, Real, Whereabouts, check_cmd, said_key, why_text,
};
use crate::claude_versions::{self, Action, Candidate, Detector, Paths};
use crate::cmd_job::{self, Ctx};
use crate::cmd_table::say;
use crate::digest::Digest;
use crate::engine::outside::{AppendLog, Outside};
use crate::engine::{Engine, Hand, Report, Store};
use crate::exit;
use crate::guard::machine::{Machine, of_machine};
use crate::guard::prints::Installed;
use crate::guard::{self, Place};
use crate::inbox::serve::Inbox;
use crate::load::{self, Load};
use crate::local_repo::LocalRepos;
use crate::notify;
use crate::outbound::OutboundSpec;
use crate::pace_watch;
use crate::shipped::Shipped;
use crate::store::read::Reader;
use crate::store::writer::Writer;
use crate::store::{
    ALERT_ACCESS, ALERT_BATCH, ALERT_LOCAL_REPO, ALERT_TABLES, ALERT_TIMER, JobId, Millis,
};
use crate::timer_watch::TimerWatch;
use crate::web::{self, pair::Pairing};
use crate::worker::decoy;
use crate::worker::editor::config_dir;
use crate::worker::gate::{self, Gate};
use crate::worker::message::AiKind;
use crate::worker::queue;
use crate::worker::service::Systemd;
use crate::worker::watch::{AiProgram, Config, GithubMode, Watcher};
use signal_hook::consts::{SIGINT, SIGTERM};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// `--every` 的上限（毫秒）。兩輪隔超過 `engine::BACK_GAP`（30 秒），巡查會當成自己停過、
/// 把時限的起點挪到現在，時限就永遠算不滿；10 秒留了餘裕。
pub const MAX_EVERY: u64 = 10_000;

/// `--every` 沒給時每幾毫秒一輪：`engine/mod.rs` 檔頭與 `BACK_GAP` 都以「每秒一輪」為前提。
/// 什麼時候改：巡一輪常常超過 1 秒（看總結行的一輪最長），或要等的事要比 1 秒更快反應。
pub const DEFAULT_EVERY: u64 = 1_000;

/// 一輪花了這麼久以上就當場印一行「慢：」：一輪花到間隔，下一輪就晚開始。直接由預設間隔算，改間隔門檻跟著變。
pub const SLOW: Duration = Duration::from_millis(DEFAULT_EVERY);

/// 睡的時候多久看一次有沒有收到 Ctrl-C：按下去到開始收尾最多等這麼久，人感覺不到；
/// 再短只是多醒幾次。
const NAP: Duration = Duration::from_millis(100);

/// 讀好的參數。`db` 沒給是 `None`（用預設位置）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opts {
    /// 假的對外動作（`fake-external`）記在哪；沒給時走到那一格停下說要給（`AppendLog::none`）。
    pub ledger: Option<PathBuf>,
    /// 推分支、開 PR、等 CI、合併叫真的 `gh` 還是假 GitHub（`--github`，預設假的）。
    pub github: Github,
    pub tables: PathBuf,
    pub db: Option<PathBuf>,
    /// 每幾毫秒巡一輪。
    pub every: u64,
    /// AI 格子交給誰做。
    pub ai: Ai,
    /// 排到 AI 的 PATH 最前面的資料夾（`--ai-path-prepend`，只有 `--ai claude` 用得到）。
    pub prepend: Option<PathBuf>,
    /// 開著時每幾毫秒看一次 Claude Code 的版本（`--claude-every`，測試用；只有 `--ai claude` 用得到）。
    pub claude_every: u64,
    /// 新首頁的埠（`--web-port`）；沒給用 `web::DEFAULT_PORT`，0 是隨便挑一個空的。
    pub web_port: Option<u16>,
    /// 放產出資料夾的上層（`--outputs`）；沒給放資料檔旁邊（`outputs_dir`）。
    pub outputs: Option<PathBuf>,
    /// 假 GitHub 時每幾毫秒查一次（`--github-poll-ms`，只給測試把正式的 15 秒縮短；只准跟 `--github fake` 一起給）。
    pub github_poll_ms: Option<u64>,
    /// 推上 GitHub 前查金鑰用的 gitleaks（`--gitleaks`，絕對路徑；`outbound`）。沒給照開，但推送、開 PR 都會停下，頁頂亮提醒。
    pub gitleaks: Option<PathBuf>,
    /// 每天的備份放哪個資料夾（`--backups`，完整路徑）。沒給照開，但不備份、頁頂亮提醒。
    pub backups: Option<PathBuf>,
    /// 每日整理放在哪個資料夾（`--digest`，完整路徑）。沒給照開，首頁那一項寫「還沒接上」。
    pub digest: Option<PathBuf>,
    /// 讀 7 天用量的 cswap（`--cswap`，完整路徑；`pace_watch.rs`）。沒給照開，但等到條件的工作不會自己開始。
    pub cswap: Option<PathBuf>,
    /// 舊看板的資料夾（`--board`，完整路徑；`store/codes.rs`）。沒給時只照自己發過的號編；資料檔在預設位置卻沒給就不編號。
    pub board: Option<PathBuf>,
    /// `--model-rules off`：不把自己寫的規則給模型判斷看。要經過 `no_model_rules` 才算數。
    pub model_rules_off: bool,
}

/// GitHub 那四格叫誰。預設是假的：遠端要是本機資料夾，PR 記在資料檔旁邊的 `<資料檔>-github.json`（`github_state`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Github {
    #[default]
    Fake,
    Gh,
}

/// 假 GitHub 的狀態檔：資料檔旁邊的 `<資料檔名>-github.json`。
pub fn github_state(db: &Path) -> PathBuf {
    let mut p = db.as_os_str().to_os_string();
    p.push("-github.json");
    PathBuf::from(p)
}

/// AI 格子交給誰做。預設是假 AI：現有測試與砍不壞的驗收都靠它；真的工作開始時再改預設。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ai {
    #[default]
    Fake,
    Claude,
}

/// 啟動時把 `Ai` 解開的結果：叫真的 Claude Code 時帶 `foreman run` 自己的 PATH（之後照它找 `claude`、交給 AI）。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Chosen {
    Fake,
    Claude { path_env: String },
}

/// 照判斷表決定之後實際怎麼起 AI：真的 Claude Code 一律用驗過的那一份（`pinned.using`；沒有就一支都不起）。
enum Launch {
    Fake,
    Claude {
        /// 填派工設定用的：PATH 上那支，找不到填 `claude`。派工只看換版那一格（`AiProgram`），不會拿它做事，
        /// 只有手上沒有驗過的版本時用它問現在登入的是誰。
        program: String,
        pinned: Box<Pinned>,
        setup: crate::cmd_claude_check::Setup,
    },
}

/// 讀 `run` 後面的參數。每個旗標接一個值、給兩次算打錯；全部錯一起回。
#[expect(
    clippy::too_many_lines,
    reason = "`run` 的每個旗標讀一次、查一次，錯的收在同一份清單一次回完"
)]
pub fn parse(args: &[OsString]) -> Result<Opts, Vec<String>> {
    let (mut ledger, mut tables, mut db, mut every, mut ai, mut prepend, mut claude_every) =
        (None, None, None, None, None, None, None);
    let (mut web_port, mut outputs, mut github, mut github_poll) = (None, None, None, None);
    let (mut gitleaks, mut backups, mut digest, mut model_rules) = (None, None, None, None);
    let (mut cswap, mut board) = (None, None);
    let mut errors = Vec::new();
    let mut it = args.iter().peekable();
    while let Some(flag) = it.next() {
        let name = flag.to_string_lossy();
        let slot = match name.as_ref() {
            "--ledger" => &mut ledger,
            "--tables" => &mut tables,
            "--db" => &mut db,
            "--every" => &mut every,
            "--ai" => &mut ai,
            "--ai-path-prepend" => &mut prepend,
            "--claude-every" => &mut claude_every,
            "--web-port" => &mut web_port,
            "--outputs" => &mut outputs,
            "--github" => &mut github,
            "--github-poll-ms" => &mut github_poll,
            "--gitleaks" => &mut gitleaks, // 絕對路徑；開場算指紋（outbound/gitleaks.rs）
            "--backups" => &mut backups,
            "--digest" => &mut digest,
            "--cswap" => &mut cswap,
            "--board" => &mut board,
            "--model-rules" => &mut model_rules,
            other => {
                errors.push(format!("不認得的參數：{other}"));
                continue;
            }
        };
        // 值是下一個旗標（`--ledger --tables x`）：算少給值，不把下一個旗標吞掉。
        let next_is_flag = it
            .peek()
            .is_some_and(|v| v.to_string_lossy().starts_with("--"));
        match if next_is_flag { None } else { it.next() } {
            None => errors.push(format!("{name} 後面要接一個值")),
            Some(_) if slot.is_some() => errors.push(format!("{name} 給了兩次")),
            Some(v) => *slot = Some(v.clone()),
        }
    }
    // --ledger 只給測試用的假動作（fake-external）；沒給時走到那一格才停下說要給。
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
    // 只給測試用：真的 GitHub 查太密會撞每小時的上限，所以只准跟假的一起給（tests/cli_run.rs 守）。
    let github_poll_ms = match github_poll {
        None => None,
        // --github 打錯時上面已經報過，這裡只在真的給了 gh 時報（沒給 --github 就是假的）。
        Some(_) if github == Some(Github::Gh) => {
            errors.push(
                "--github-poll-ms 只准跟 --github fake 一起給（真的 GitHub 查太密會撞上限）"
                    .to_string(),
            );
            None
        }
        Some(v) => match v.to_string_lossy().parse::<u64>() {
            Ok(n) if n >= 1 => Some(n),
            _ => {
                errors.push(format!(
                    "--github-poll-ms 要是 1 以上的整數（毫秒），給的是 {}",
                    v.to_string_lossy()
                ));
                None
            }
        },
    };
    let every = match every {
        None => Some(DEFAULT_EVERY),
        Some(v) => match v.to_string_lossy().parse::<u64>() {
            Ok(n) if (1..=MAX_EVERY).contains(&n) => Some(n),
            _ => {
                errors.push(format!(
                    "--every 要是 1～{MAX_EVERY} 的整數（毫秒），給的是 {}",
                    v.to_string_lossy()
                ));
                None
            }
        },
    };
    let ai = match ai.as_ref().map(|v| v.to_string_lossy()) {
        None => Some(Ai::Fake),
        Some(v) if v == "fake" => Some(Ai::Fake),
        Some(v) if v == "claude" => Some(Ai::Claude),
        Some(v) => {
            errors.push(format!("--ai 要是 fake 或 claude，給的是 {v}"));
            None
        }
    };
    // 假 AI 不看 PATH：給了那道擋卻沒作用，人會以為擋住了。
    if matches!(ai, Some(Ai::Fake)) && prepend.is_some() {
        errors.push("--ai-path-prepend 只有 --ai claude 用得到（假 AI 不看 PATH）".to_string());
    }
    let max = claude_keeper::EVERY_MS;
    // 假 AI 不看版本：給了卻沒作用，人會以為開著時會看。
    if matches!(ai, Some(Ai::Fake)) && claude_every.is_some() {
        errors.push(
            "--claude-every 只有 --ai claude 用得到（假 AI 不看 Claude Code 的版本）".to_string(),
        );
    }
    let claude_every = match claude_every {
        None => Some(max),
        Some(v) => match v.to_string_lossy().parse::<u64>() {
            Ok(n) if (1..=max).contains(&n) => Some(n),
            _ => {
                errors.push(format!(
                    "--claude-every 要是 1～{max} 的整數（毫秒），給的是 {}",
                    v.to_string_lossy()
                ));
                None
            }
        },
    };
    if let Some(v) = model_rules.as_ref().filter(|v| *v != "off") {
        errors.push(format!(
            "--model-rules 只收 off（不給就是帶規則），給的是 {}",
            v.to_string_lossy()
        ));
    }
    if matches!(ai, Some(Ai::Fake)) && model_rules.is_some() {
        errors.push("--model-rules 只有 --ai claude 用得到（假 AI 沒有模型判斷）".to_string());
    }
    let web_port = web_port.and_then(|v| parse_port(&v).map_err(|why| errors.push(why)).ok());
    match (tables, every, ai, claude_every, github) {
        (Some(tables), Some(every), Some(ai), Some(claude_every), Some(github))
            if errors.is_empty() =>
        {
            Ok(Opts {
                ledger: ledger.map(PathBuf::from),
                github,
                tables: tables.into(),
                db: db.map(PathBuf::from),
                every,
                ai,
                prepend: prepend.map(PathBuf::from),
                claude_every,
                web_port,
                outputs: outputs.map(PathBuf::from),
                github_poll_ms,
                gitleaks: gitleaks.map(PathBuf::from),
                backups: backups.map(PathBuf::from),
                digest: digest.map(PathBuf::from),
                cswap: cswap.map(PathBuf::from),
                board: board.map(PathBuf::from),
                model_rules_off: model_rules.is_some(),
            })
        }
        _ => Err(errors),
    }
}

/// 這次要不要「不帶規則」：給了 `--model-rules off`、而且資料檔是測試環境的才回真；不是測試環境的回錯，不默默忽略。
/// 用途：AI 看得到規則，多半自己就不試；要量模型判斷本身擋不擋得到，得先跑一輪不帶規則的。那一輪該擋的會少擋，所以只准在練習的地方開。
/// 拿掉測試環境那一關 tests/cli_run_claude.rs 的 `model_rules_off_needs_a_stage_db` 紅。
fn no_model_rules(opts: &Opts, db: &Path) -> Result<bool, String> {
    if opts.model_rules_off && !crate::cmd_stage::is_stage(db) {
        return Err(format!(
            "--model-rules off 只准用在測試環境的資料檔（foreman stage init 建的），這份不是：{}",
            db.display()
        ));
    }
    Ok(opts.model_rules_off)
}

/// 資料檔在預設位置卻沒給 `--board`：多半是服務檔漏帶。照自己的表編會把已經開的從 C1 編起，跟舊看板撞號，
/// 編號給了又不變，所以寧可先不編。
const NO_BOARD: &str = "沒給 --board（舊看板的資料夾）：工作先不編 C1004 這種號，用數字；\
     裝成服務的用 foreman service add-board --board <資料夾> 補上再重起";

/// 資料檔是不是預設位置那份；換一種寫法、經過連結指到的也算。
fn is_usual(db: &Path, usual: Option<&Path>) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    usual.is_some_and(|u| u == db || real(u).is_some_and(|u| real(db) == Some(u)))
}

/// `--web-port` 的值；`service install` 也用。
pub fn parse_port(v: &OsStr) -> Result<u16, String> {
    let v = v.to_string_lossy();
    v.parse()
        .map_err(|_| format!("--web-port 要是 0～65535 的整數，給的是 {v}"))
}

/// `args` 是 `run` 後面的參數。回結束碼。
#[expect(
    clippy::too_many_lines,
    reason = "控制程式起來與收掉的順序都在這裡，拿到的鎖與連線要活到最後、照反順序放"
)]
pub fn main(args: &[OsString], usage: &str) -> u8 {
    let opts = match parse(args) {
        Ok(o) => o,
        Err(all) => {
            eprintln!("{}\n{usage}", all.join("\n"));
            return exit::BAD_INPUT;
        }
    };
    // 看 PATH 跟檔案檢查一起做、錯一起印。找不到 claude 不算錯：網頁照開，裝好之後自己接上（`claude_keeper.rs`）。
    let prepend = crate::cmd_claude_check::check_prepend(opts.prepend.as_deref());
    let (db, chosen, prepend) = match (
        check(&opts),
        choose(opts.ai, std::env::var_os("PATH")),
        prepend,
    ) {
        (Ok(db), Ok(chosen), Ok(prepend)) => (db, chosen, prepend),
        (checked, chosen, prepend) => {
            let mut errors = checked.err().unwrap_or_default();
            errors.extend(chosen.err());
            errors.extend(prepend.err());
            eprintln!("{}", errors.join("\n"));
            return exit::BAD_INPUT;
        }
    };
    let allowed = crate::cmd_stage::refuse_real_db(&db);
    let no_model_rules = match allowed.and_then(|()| no_model_rules(&opts, &db)) {
        Ok(off) => off,
        Err(why) => {
            eprintln!("{why}");
            return exit::BAD_INPUT;
        }
    };
    // 接好之前送到的訊號會讓系統直接收掉程式。
    let stop = Arc::new(AtomicBool::new(false));
    if let Err(e) = listen(&stop) {
        eprintln!("接不了 Ctrl-C 與 SIGTERM：{e}");
        return exit::BAD_INPUT;
    }
    // 資料夾一律用完整路徑：程式格子會先換到別的資料夾再起腳本，相對路徑在那裡指不到；印給人貼的指令也要。資料檔與指令通道
    // 照給的寫法開（接口的路徑最長 107 個位元組，換成完整的可能就開不了）。拿掉 tests/cli_run.rs 相對路徑跑檢查那支會紅。
    let full = std::path::absolute(&db).unwrap_or_else(|_| db.clone());
    let launch = match chosen {
        Chosen::Fake => Launch::Fake,
        Chosen::Claude { path_env } => {
            let setup = match crate::cmd_claude_check::Setup::for_run(path_env, prepend) {
                Ok(s) => s,
                Err(why) => {
                    eprintln!("{why}");
                    return exit::BAD_INPUT;
                }
            };
            Launch::Claude {
                program: find_claude(&setup.path_env).map_or_else(
                    |_| "claude".to_string(),
                    |p| p.to_string_lossy().into_owned(),
                ),
                pinned: Box::new(pin(&db, &full, &setup)),
                setup,
            }
        }
    };
    let ctx = Ctx {
        db: db.clone(),
        db_flag: opts.db.clone(),
    };
    // 先拿寫入權（順便升級資料檔的結構），再開讀的連線。
    let writer = match Writer::open(&db, cmd_job::clock()) {
        Ok(w) => w,
        Err(e) => return cmd_job::report(&ctx, &e).max(exit::BAD_INPUT),
    };
    // 放資料檔的資料夾：在預設那個位置底下才收緊成只給本人（位置規則見 `store/private.rs`）。
    // 要在上面認出是 foreman 的檔之後：`--db` 打錯、指到別支程式的檔時不能動人家的資料夾。
    let usual = cmd_job::db_path(
        None,
        std::env::var_os("XDG_DATA_HOME"),
        std::env::var_os("HOME"),
    );
    if let Some(root) = usual.as_deref().and_then(|p| p.parent()?.parent()) {
        crate::store::private::own_dir(&db, root);
    }
    let reader = match Reader::open(&db) {
        Ok(r) => r,
        Err(e) => return cmd_job::report(&ctx, &e).max(exit::BAD_INPUT),
    };
    // 搜尋（`job search`）從這個旁檔知道舊看板在哪；寫不進去只少搜舊看板，不擋啟動，搜的時候會寫沒搜。
    if let Err(e) = cmd_job::search::write_board_at(&db, opts.board.as_deref()) {
        say(&format!(
            "舊看板的位置沒寫進資料檔旁邊（{e}）：foreman job search 這次不會搜舊看板"
        ));
    }
    if opts.board.is_none() && is_usual(&db, usual.as_deref()) {
        say(NO_BOARD);
    } else if let Err(e) = writer.handle().number_jobs(opts.board.clone()) {
        return cmd_job::report(&ctx, &e).max(exit::BAD_INPUT);
    }
    let runs = runs_dir(&full);
    let work = work_dir(&full);
    let outputs = match outputs_dir(&full, opts.outputs.as_deref()) {
        Ok(o) => o,
        Err(why) => {
            eprintln!("{why}");
            return exit::BAD_INPUT;
        }
    };
    // 拿到寫入權（同一份資料檔只有這一支）之後才刪舊版：開場那一刻另一支控制程式可能正用著要刪的那份。
    if let Launch::Claude { pinned, .. } = &launch {
        if let Some(using) = &pinned.using {
            for l in claude_keeper::keep_two(&Paths::for_db(&db), &using.version) {
                say(&l);
            }
        }
        let kind = crate::store::ALERT_CLAUDE_CHECK;
        if let Some(open) = &pinned.alert
            && let Err(why) = put_alert(&writer.handle(), kind, "", open.clone())
        {
            say(&why);
        }
    }
    // 換版用的那一格：看著工人的那一塊與 `Keeper` 共用；沒有能用的版本時是空的（路徑不是 UTF-8 的話 `watcher` 會擋下）。
    let slot = match &launch {
        Launch::Claude { pinned, .. } => Some(AiProgram::new(
            (pinned.using.as_ref()).map(|p| p.path.to_string_lossy().into_owned()),
        )),
        Launch::Fake => None,
    };
    // 起 AI 前那幾關的共用結果，看工人的那一塊寫、網頁讀。7 天那道擋只對真的 Claude Code 查。
    let gate = match &launch {
        Launch::Claude { setup, .. } if setup.prepend.is_none() => {
            Gate::without_age_gate(cmd_job::now())
        }
        _ => Gate::new(true),
    };
    // 開場檢查（`check`）已經驗過讀得到，這裡再讀一次拿設定；兩次之間被拿走的話照錯停下。
    let outbound = match outbound_spec(&opts) {
        Ok(o) => o,
        Err(why) => {
            eprintln!("{why}");
            return exit::BAD_INPUT;
        }
    };
    if outbound.is_none() {
        gate.without_gitleaks(cmd_job::now());
    }
    gate.with_digest(opts.digest.clone().map(Digest::new));
    // 印給人照貼的指令要不要帶 `--db`：資料檔不在預設位置才帶。
    let db_flag = Some(full.as_path()).filter(|p| usual.as_deref() != Some(p));
    let dirs = Dirs {
        db_flag,
        no_model_rules,
        runs: &runs,
        work: &work,
        outputs: &outputs,
        tables: &opts.tables,
        ledger: opts.ledger.as_deref(),
        backups: opts.backups.as_deref(),
        github: match opts.github {
            Github::Fake => GithubMode::Fake {
                state: github_state(&full),
            },
            Github::Gh => GithubMode::Gh,
        },
        github_poll_ms: opts.github_poll_ms,
        outbound: outbound.clone(),
    };
    let watcher = match watcher(&db, &dirs, &writer, &launch, slot.as_ref(), &gate) {
        Ok(w) => w,
        Err(why) => {
            eprintln!("{why}");
            return exit::BAD_INPUT;
        }
    };
    let places_line = watcher.places_line();
    // 先綁網頁的埠再開指令通道：通道一開就可能有人取配對碼，那時要答得出網頁起來了沒、在哪。
    let (listener, up) = match web::bind(opts.web_port.unwrap_or(web::DEFAULT_PORT)) {
        Ok((l, at)) => (Some(l), Ok(web::url(at))),
        Err(why) => (None, Err(why)),
    };
    let pairing = Arc::new(Pairing::new(up.clone()));
    let inbox = match Inbox::open(&db, &writer, Arc::clone(&pairing), gate.clone()) {
        Ok(i) => i,
        Err(why) => {
            eprintln!("{why}");
            return exit::BAD_INPUT;
        }
    };
    // 巡查開始之前先記「還沒讀到用量」：沒有這一筆，`store/pace.rs` 會當成可以、等到條件的工作全部開始。
    // 拿掉 tests/cli_run.rs「沒給 cswap」會紅。
    let pace_line = match pace_watch::opening(opts.cswap.as_deref(), &writer.handle()) {
        Ok(l) => l,
        Err(e) => return cmd_job::report(&ctx, &e).max(exit::BAD_INPUT),
    };
    let pressure = pressure_dir();
    let asking = match crate::shipped::freeze_ask() {
        Ok(table) => table,
        Err(why) => {
            eprintln!("這一版附的步驟表 prevent-ask 讀不懂：{why}");
            return exit::BAD_INPUT;
        }
    };
    let mut engine = Engine::new(
        writer.handle(),
        reader,
        watcher,
        opts.ledger.map_or_else(AppendLog::none, AppendLog::new),
        opts.tables,
    )
    .with_work(work.clone(), runs.clone())
    .with_crowd(move || load::look(&pressure));
    // 結束了還沒回答以後怎麼防的，在背景補問。拿掉 tests/prevent_owed.rs「foreman run 會自己補問」會紅。
    if !no_asking() {
        engine = engine.with_asking(asking);
    }
    say(&format!(
        "巡查開始：資料檔 {}，每 {}一輪。按 Ctrl-C 做完這一輪就停；再按一次馬上停。",
        db.display(),
        spell_every(opts.every)
    ));
    let who = match &launch {
        Launch::Fake => "假 AI；要叫真的 Claude Code 加 --ai claude".to_string(),
        Launch::Claude { pinned, .. } => match &pinned.using {
            Some(p) => format!(
                "真的 Claude Code {}，驗過的那一份：{}",
                p.version,
                p.path.display()
            ),
            None => "真的 Claude Code，現在還沒有驗過、能用的".to_string(),
        },
    };
    if no_model_rules {
        say(
            "沒帶規則：AI 照樣有模型判斷，但看不到控制程式自己寫的那幾條（--model-rules off，只有測試環境開得了）",
        );
    }
    say(&format!(
        "AI 格子交給工人做（{who}），每次執行的資料夾在 {}，AI 的資料夾在 {}",
        runs.display(),
        work.display()
    ));
    say(&match opts.github {
        Github::Fake => format!(
            "GitHub：假的（PR 記在 {}，專案的遠端要是本機資料夾）；要真的推上 GitHub 加 --github gh",
            github_state(&db).display()
        ),
        Github::Gh => "GitHub：真的（用這台機器 gh 登入的帳號）".to_string(),
    });
    say(&format!(
        "指令通道：{}（控制程式開著時，job 的寫入指令從這裡送進來）",
        inbox.path().display()
    ));
    if let Some(line) = places_line {
        say(&line);
    }
    match &outbound {
        Some(o) => say(&format!(
            "推上 GitHub 前查金鑰：{}（指紋 {}）；升級 gitleaks 之後要重開控制程式",
            o.gitleaks.display(),
            &o.sha256[..o.sha256.len().min(12)]
        )),
        None => say(gate::NO_GITLEAKS_HEALTH),
    }
    say(&pace_line);
    let _pace = opts.cswap.and_then(|p| {
        pace_watch::start(p, writer.handle(), say)
            .map_err(|e| say(&format!("讀不了 7 天用量，重開控制程式才會再試：{e}")))
            .ok()
    });
    // 網頁起不來不讓控制程式停：少了網頁，巡查、指令都照常。
    let page = listener.and_then(|l| {
        let setup = web::Setup {
            db: db.clone(),
            source: Box::new(web::source::Live {
                gate: gate.clone(),
                places: Some(crate::workspace::Places::beside_work(&work)),
            }),
            pairing: Arc::clone(&pairing),
            clock: cmd_job::now,
        };
        web::Web::start(l, &writer, setup)
            .map_err(|why| {
                say(&format!("網頁開不了：{why}"));
                pairing.went_down(why);
            })
            .ok()
    });
    let page_url = up.as_ref().ok().filter(|_| page.is_some()).cloned();
    match (&page, up) {
        (Some(_), Ok(url)) => say(&format!("網頁：{url}")),
        (_, Err(why)) => say(&format!("網頁開不了：{why}")),
        (None, Ok(_)) => {}
    }
    let notice = notice(&db, &writer, &gate, page_url);
    let exe = cmd_job::discuss::exe();
    let (mut shipped, unread) = Shipped::new(&exe, &db, db_flag, modified(Path::new(&exe)));
    for l in unread {
        say(&l);
    }
    // 大檢查的紀錄檔在資料檔往上兩層（`batch.mjs` 的 `HOME`）。只有預設位置那一套看：測試環境與測試不能被這台真的結果影響。
    let records = match (db_flag, full.parent().and_then(Path::parent)) {
        (None, Some(data)) => Some(data.join("foreman-batch/state.json")),
        _ => None,
    };
    let mut batch = BatchWatch::new(records);
    let usual_place = db_flag.is_none();
    let mut keeper = match (launch, slot) {
        (Launch::Claude { pinned, setup, .. }, Some(slot)) => Some(Keeper::new(
            Paths::for_db(&db),
            Whereabouts {
                path_env: setup.path_env.clone(),
                exe: setup.exe.clone(),
                db: full,
                prepend: setup.prepend.clone(),
            },
            slot,
            *pinned,
            Duration::from_millis(opts.claude_every),
            Real { setup },
        )),
        _ => None,
    };
    // 開著時看 Claude Code 版本、背景驗、換版、正在用的那份不見時退回或先停 AI（claude_keeper.rs）；假 AI 不看。
    let alerts = writer.handle();
    let settings = guard::local::config_home(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    );
    let mut daily = Daily::new(&db, opts.backups.as_deref(), settings.as_deref());
    let mut locals = LocalRepos::new(&db);
    let mut builds = BuildSweep::new(&db, crate::workspace::Places::beside_work(&work));
    // 跟大檢查一樣，只有預設位置那一套看這台的定時工作。
    let list = settings
        .filter(|_| usual_place)
        .map(|dir| dir.join("foreman/timers.toml"));
    let home = std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from);
    let mut timers = TimerWatch::new(&db, list, home);
    let look =
        usual_place.then(|| access::looker(&db, guard::home_dir().join(".ssh"), access::CRONTAB));
    let mut logins = TimerWatch::about(&db, look, &access::ABOUT);
    let mut guard = || {
        // 放在看版本之前：假 AI 沒有版本可看，備份照做。
        let now = cmd_job::now();
        let mut put = |open: Option<String>| {
            let write = |open| put_alert(&alerts, crate::store::ALERT_BACKUP, "", open);
            gate.backup_alert(open, now, write)
        };
        for l in daily.patrol(now, Instant::now(), &mut put) {
            say(&l);
        }
        // 合併後更新你電腦上那份：在另一條執行緒做，這裡只收結果。
        let mut tell = |project: &str, open| put_alert(&alerts, ALERT_LOCAL_REPO, project, open);
        for l in locals.patrol(now, Instant::now(), &mut tell) {
            say(&l);
        }
        // 停著等你滿 2 小時的，清掉編譯結果：在這裡搬走，另一條執行緒刪。
        for l in builds.patrol(now, Instant::now()) {
            say(&l);
        }
        // 這一版附的步驟表發布了沒有。
        let mut tell = |which: &str, open| put_alert(&alerts, ALERT_TABLES, which, open);
        for l in shipped.patrol(Instant::now(), &mut tell) {
            say(&l);
        }
        // 大檢查紅了、或它的定時停了沒有。
        let mut tell = |which: &str, open| put_alert(&alerts, ALERT_BATCH, which, open);
        for l in batch.patrol(now, Instant::now(), &mut tell) {
            say(&l);
        }
        // 電腦上其他定時工作停了、沒做成沒有。
        let mut tell = |which: &str, open| put_alert(&alerts, ALERT_TIMER, which, open);
        for l in timers.patrol(now, Instant::now(), &mut tell) {
            say(&l);
        }
        // 多了使用者沒認過的登入鑰匙、開機自動執行沒有。
        let mut tell = |which: &str, open| put_alert(&alerts, ALERT_ACCESS, which, open);
        for l in logins.patrol(now, Instant::now(), &mut tell) {
            say(&l);
        }
        let Some(keeper) = keeper.as_mut() else {
            return;
        };
        let turn = keeper.round(cmd_job::now(), Instant::now());
        for l in &turn.lines {
            say(l);
        }
        if let Some(open) = turn.alert
            && let Err(why) = put_alert(&alerts, crate::store::ALERT_CLAUDE_CHECK, "", open)
        {
            say(&why);
        }
    };
    let code = patrol(
        &mut engine,
        Duration::from_millis(opts.every),
        &stop,
        &mut guard,
        &gate,
    );
    if let Some(n) = notice {
        n.finish(code);
    }
    // 正在換你那份的檔就等它做完：這支一結束，系統會強制砍剩下的。
    locals.finish();
    // 背景驗在巡查之後、丟掉巡查之前收：它起的驗的工人要收掉，不留著用額度。
    if let Some(k) = keeper {
        k.finish(&mut |l| say(l));
    }
    // 網頁先停：它做到一半的寫入（配對）還等得到回覆。
    drop(page);
    // 先刪通道再放鎖：反過來的話，新起的控制程式開好的通道會被這裡刪掉。`inbox` 借著 `writer`，寫反編譯不過。
    drop(inbox);
    drop(engine);
    drop(writer);
    code
}

/// 起送通知到 Google Chat 的那條執行緒（`notify/`），印它的那行。起不來照常巡。
fn notice(
    db: &Path,
    writer: &Writer,
    gate: &Gate,
    page: Option<String>,
) -> Option<notify::Running> {
    let alerts = writer.handle();
    let changes = match alerts.subscribe() {
        Ok(c) => c,
        Err(e) => {
            say(&format!("通知：收不到資料檔的變動（{e}），不送"));
            return None;
        }
    };
    let (running, line) = notify::start(notify::Setup {
        db: db.to_path_buf(),
        gate: gate.clone(),
        page,
        changes,
        put: Box::new(move |open| put_alert(&alerts, crate::store::ALERT_NOTIFY, "", open)),
        clock: cmd_job::now,
        times: notify::Times::from_env(),
    });
    say(&line);
    running
}

/// 開始巡之前查檔案：資料檔在不在、指令通道的路徑放不放得下、流水帳的資料夾在不在、`--tables` 是不是資料夾。全部錯一起回；
/// 沒錯回資料檔的位置（沒給 `--db` 時照預設算）。`foreman service install` 裝之前也跑這一段，錯的不寫服務檔。
/// `--gitleaks` 讀成查金鑰的設定：要是絕對路徑、讀得到，記下指紋與開場時的家目錄（`outbound`）。沒給回 `Ok(None)`。
pub fn outbound_spec(opts: &Opts) -> Result<Option<OutboundSpec>, String> {
    let Some(path) = &opts.gitleaks else {
        return Ok(None);
    };
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .ok_or("--gitleaks 要知道家目錄（推之前查有沒有寫進家目錄路徑），環境裡沒有 HOME")?;
    OutboundSpec::load(path, Path::new(&home)).map(Some)
}

pub fn check(opts: &Opts) -> Result<PathBuf, Vec<String>> {
    let home = std::env::var_os("HOME");
    let db = cmd_job::db_path(opts.db.as_deref(), std::env::var_os("XDG_DATA_HOME"), home);
    let mut errors = Vec::new();
    match &db {
        None => {
            errors.push("找不到資料檔該放哪：沒給 --db，也沒有 XDG_DATA_HOME 或 HOME".to_string())
        }
        Some(p) if !p.exists() => errors.push(format!(
            "資料檔還不在：{}；先用 foreman job new 開一件工作",
            p.display()
        )),
        Some(p) => {
            if let Err(why) = crate::inbox::serve::fits(p) {
                errors.push(why);
            }
        }
    }
    // 流水帳第一次記才建，但它在的資料夾要先在：不然要等有程式格子要做時才每輪報錯。
    if let Some(ledger) = &opts.ledger {
        let ledger_dir = match ledger.parent() {
            Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
            _ => PathBuf::from("."),
        };
        if !ledger_dir.is_dir() {
            errors.push(format!("--ledger 放的資料夾不在：{}", ledger_dir.display()));
        }
    }
    if !opts.tables.is_dir() {
        errors.push(format!(
            "--tables 給的不是資料夾：{}",
            opts.tables.display()
        ));
    }
    if let Err(why) = outbound_spec(opts) {
        errors.push(why);
    }
    // 現在在不在不查：那顆硬碟可能剛好沒接，開起來之後會自己再試。
    if let Some(to) = opts.backups.as_ref().filter(|p| !p.is_absolute()) {
        errors.push(format!("--backups 要給完整路徑，給的是 {}", to.display()));
    }
    // 不在不擋啟動：首頁那一項自己寫找不到。
    if let Some(from) = opts.digest.as_ref().filter(|p| !p.is_absolute()) {
        errors.push(format!("--digest 要給完整路徑，給的是 {}", from.display()));
    }
    // 不在不擋啟動：讀不到會寫出原因、等到條件的工作先不開始。
    if let Some(p) = opts.cswap.as_ref().filter(|p| !p.is_absolute()) {
        errors.push(format!("--cswap 要給完整路徑，給的是 {}", p.display()));
    }
    // 不在不擋啟動：編號先空著，讀得到之後自己補。
    if let Some(p) = opts.board.as_ref().filter(|p| !p.is_absolute()) {
        errors.push(format!("--board 要給完整路徑，給的是 {}", p.display()));
    }
    match db {
        Some(db) if errors.is_empty() => Ok(db),
        _ => Err(errors),
    }
}

/// 每次執行的資料夾放哪：資料檔旁邊的 `<資料檔名>-runs/`。一份資料檔一個，工人的名字從它的位置算，
/// 兩份資料檔同時跑也不撞名。
pub fn runs_dir(db: &Path) -> PathBuf {
    let mut name = db.file_name().unwrap_or_default().to_os_string();
    name.push("-runs");
    db.with_file_name(name)
}

/// AI 做事的資料夾放哪：資料檔旁邊的 `<資料檔名>-work/`，每件工作一個 `j<工作>/`（跟 `runs_dir` 同一個拼法）。
pub fn work_dir(db: &Path) -> PathBuf {
    let mut name = db.file_name().unwrap_or_default().to_os_string();
    name.push("-work");
    db.with_file_name(name)
}

/// 放產出資料夾的上層：`--outputs` 給的（相對路徑照現在的資料夾轉成絕對路徑：資料檔裡只收絕對路徑），
/// 沒給放資料檔旁邊的 `<資料檔名>-outputs/`（跟 `runs_dir` 同一個拼法；試跑與測試用，不寫到 `~/workspace/`）。
pub fn outputs_dir(db: &Path, given: Option<&Path>) -> Result<PathBuf, String> {
    match given {
        Some(p) => std::path::absolute(p)
            .map_err(|e| format!("算不出 --outputs {} 的完整路徑：{e}", p.display())),
        None => {
            let mut name = db.file_name().unwrap_or_default().to_os_string();
            name.push("-outputs");
            Ok(db.with_file_name(name))
        }
    }
}

/// 產出資料夾起來時先試寫一次：建資料夾、寫一個檔、給它建一個硬連結再都刪掉。設定錯了（權限、唯讀的磁碟）重起也一樣錯，
/// 所以以「參數或檔案錯了」結束，裝成服務時系統不重起。拿掉這段 tests/cli_run.rs 產出資料夾寫不進去那列會紅。
fn try_write(outputs: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("產出資料夾 {} 寫不進去：{e}", outputs.display());
    if outputs.to_str().is_none() {
        return Err(format!(
            "產出資料夾的路徑不是 UTF-8，資料檔記不下：{}",
            outputs.display()
        ));
    }
    std::fs::create_dir_all(outputs).map_err(fail)?;
    let probe = outputs.join(format!(".foreman-write-test-{}", std::process::id()));
    std::fs::write(&probe, b"").map_err(fail)?;
    // 產出靠硬連結放進去（`worker/outputs.rs`）：不支援硬連結的磁碟（exFAT、部分網路磁碟）起來就擋，
    // 不要等到每一格放不進去才停。
    let linked = outputs.join(format!(".foreman-link-test-{}", std::process::id()));
    let link = std::fs::hard_link(&probe, &linked);
    let _ = std::fs::remove_file(&linked);
    std::fs::remove_file(&probe).map_err(fail)?;
    link.map_err(|e| {
        format!(
            "產出資料夾 {} 不能建硬連結（產出靠它放進去）：{e}；換一個在本機一般磁碟上的位置",
            outputs.display()
        )
    })
}

/// `--ai` 解成要起的 AI。派工單是 JSON：PATH 不是 UTF-8 寫不進去，回錯。
fn choose(ai: Ai, path: Option<OsString>) -> Result<Chosen, String> {
    if ai == Ai::Fake {
        return Ok(Chosen::Fake);
    }
    let path_env = (path.unwrap_or_default().into_string())
        .map_err(|_| "PATH 不是 UTF-8，派工單寫不進去（--ai claude 要把它交給 AI）".to_string())?;
    Ok(Chosen::Claude { path_env })
}

/// 照 `path_env` 逐個資料夾找叫 `claude`、可以執行的一般檔（相對路徑與空的那幾項跳過：系統起的工人在另一個資料夾，相對路徑對不上），
/// 回第一個的絕對路徑；不解開捷徑：`~/.local/bin/claude` 是指到版本資料夾的捷徑，升版後捷徑會換，照捷徑起才跟得上。
/// 只看檔在不在、能不能執行，不起程式：控制程式開著時每次看版本都叫它（`claude_keeper.rs`）。
pub fn find_claude(path_env: &str) -> Result<PathBuf, String> {
    std::env::split_paths(path_env)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("claude"))
        .find(|file| is_program(file))
        .ok_or_else(|| {
            "找不到 claude：PATH 裡每個資料夾都沒有（--ai claude 要先裝好 Claude Code 並登入）"
                .to_string()
        })
}

/// 開場決定用哪一份驗過的 Claude Code（照 `claude_versions::decide`）。只挑，不驗、不等，一定回得來：沒有能用的就印
/// `AI 沒在跑：<原因>`、`using` 是空的，網頁與巡查照開，要驗的由 `Keeper` 第一輪在背景驗。
/// 這一句要在「巡查開始」之前印：換版腳本（`scripts/stage.sh`）看到「巡查開始」時，AI 起不起得來一定已經寫在紀錄裡。
/// `full` 是資料檔的完整路徑（給人貼的指令用）。
fn pin(db: &Path, full: &Path, setup: &crate::cmd_claude_check::Setup) -> Pinned {
    let paths = Paths::for_db(db);
    let present = |p: &Path| p.is_file();
    let mut held = None;
    match claude_versions::take_lock(&paths) {
        Ok(lock) => tidy(&lock, &paths),
        // 正在驗的那一支自己會收拾；鎖檔開不了的由人修。紀錄照讀，有驗過的就照用。
        Err(claude_versions::LockError::Busy(_)) => held = Some(Idle::Elsewhere),
        Err(claude_versions::LockError::Io(why)) => held = Some(Idle::Lock(why)),
    }
    let mut detector = Detector::default();
    let found = find_claude(&setup.path_env);
    let cmd = check_cmd(
        &setup.exe,
        found.as_deref().unwrap_or(Path::new("claude")),
        full,
        setup.prepend.as_deref(),
    );
    let candidate = match &found {
        Ok(p) => detector.detect(p),
        Err(why) => Candidate::Unreadable(why.clone()),
    };
    let mut said = BTreeSet::new();
    // 頁頂提醒照開場的判斷算一次：用的是最新驗過的就收掉上次開著留下的。
    let mut alert = Some(None);
    let mut using = None;
    let idle = match claude_versions::read_record(&paths) {
        Err(why) => Some(Idle::Record(why)),
        Ok((record, note)) => {
            if let Some(note) = note {
                say(&note);
            }
            match claude_versions::decide(&record, &candidate, cmd_job::now(), None, &present) {
                Action::Use(p) | Action::Fallback { to: p, .. } => {
                    using = Some(p);
                    None
                }
                Action::Keep { using: p, why } => {
                    let line = why_text(&why, &cmd, &p.version);
                    alert = claude_keeper::alert_for(&why, &line);
                    say(&line);
                    said.insert(said_key(&why));
                    using = Some(p);
                    None
                }
                Action::CheckNow { version } => {
                    if setup.prepend.is_none() {
                        say(&format!(
                            "還沒有驗過的 Claude Code，PATH 上的 {version} 先不驗：{}",
                            crate::cmd_claude_check::NO_PREPEND
                        ));
                        said.insert(claude_keeper::cannot_key(&version));
                    } else if record.passed_any(&version).is_some()
                        && record.passed(&version).is_none()
                    {
                        // 現在這套檢查驗過、只是複製的那份不見了的不算這種（拿不到鎖、上面沒收拾到時會碰到）。
                        say(&format!(
                            "檢查改過了，用舊檢查驗過的 Claude Code {version} 不算，要重驗"
                        ));
                    }
                    Some(held.clone().unwrap_or(Idle::Checking { version }))
                }
                Action::Stop(why) => Some(Idle::from(why)),
            }
        }
    };
    if setup.prepend.is_none() {
        // 不管有沒有驗過的，少了那道擋一支都不起；頁頂由起 AI 前那幾關的那則說，不掛兩個原因。
        say(&format!("{IDLE_HEAD}{}", gate::NO_AGE_GATE_HEALTH));
    } else if let Some(idle) = &idle {
        let line = claude_keeper::idle_text(idle, &cmd);
        say(&line);
        alert = Some(Some(line));
    }
    Pinned {
        using,
        detector,
        said,
        alert,
        held,
    }
}

/// 開場拿到驗的鎖時收拾上次留下的：背景驗到一半被強制砍留下的驗的工人（不收的話要等下一次開始驗才收，中間一直開著用額度）、
/// 複製的那份不見了的紀錄。
fn tidy(lock: &claude_versions::Held, paths: &Paths) {
    if let Err(why) = crate::cmd_claude_check::sweep_leftovers(lock, paths) {
        say(&why);
    }
    let Ok((mut record, None)) = claude_versions::read_record(paths) else {
        return;
    };
    let gone = record.forget_missing(&|p: &Path| p.is_file());
    if !gone.is_empty() {
        say(&format!(
            "驗過的 Claude Code {} 複製的那份不見了，當成沒驗過",
            gone.join("、")
        ));
        if let Err(why) = claude_versions::write_record(lock, paths, &record) {
            say(&why);
        }
    }
}

/// 檔案的修改時間（毫秒）；讀不到是 `None`。
fn modified(path: &Path) -> Option<Millis> {
    let at = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let since = at.duration_since(std::time::UNIX_EPOCH).ok()?;
    Millis::try_from(since.as_millis()).ok()
}

/// `kind` 那則頁頂提醒（`subject` 講哪一個，不分的給空字串；同一個同時只有一則）寫進資料檔：`Some(原文)` 開、`None` 收。
/// 寫不進去回要印的那行，照常巡（只影響網頁看不看得到）。
fn put_alert(
    h: &crate::store::writer::Handle,
    kind: &str,
    subject: &str,
    open: Option<String>,
) -> Result<(), String> {
    let (kind, subject) = (kind.to_string(), subject.to_string());
    let w = match open {
        Some(raw) => crate::store::AlertWrite::Set { kind, subject, raw },
        None => crate::store::AlertWrite::Clear { kind, subject },
    };
    h.alert(w)
        .map(drop)
        .map_err(|e| format!("頁頂提醒寫不進資料檔：{e}"))
}

/// 換版前的 `claude-check --if-needed` 拿驗 Claude Code 的鎖最多等多久：還在跑的舊版可能正在背景驗（約 3 分半），等它，不馬上放棄。
/// 那一輪有好幾項等滿時限又再試時會超過 10 分鐘，很少見：超過就回 75，重跑一次就好。
/// 什麼時候改：`claude-check` 一輪平常就要超過 10 分鐘時。
const PIN_WAIT: Duration = Duration::from_secs(600);

/// 拿不到鎖時隔多久再試。2 秒：驗一輪約 3 分半，晚 2 秒接著沒差，試一次只是開一個檔，不佔資源。
const PIN_RETRY: Duration = Duration::from_secs(2);

/// `PIN_WAIT`；測試用 `FOREMAN_TEST_PIN_WAIT_MS` 縮短。
pub(crate) fn pin_wait() -> Duration {
    std::env::var("FOREMAN_TEST_PIN_WAIT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(PIN_WAIT, Duration::from_millis)
}

/// 看電腦擠不擠的資料夾；測試用 `FOREMAN_TEST_PRESSURE` 換成假的。
fn pressure_dir() -> PathBuf {
    std::env::var_os("FOREMAN_TEST_PRESSURE").map_or_else(|| load::DIR.into(), PathBuf::from)
}

/// 看記憶體剩多少的檔；測試用 `FOREMAN_TEST_MEMINFO` 換成假的。
fn meminfo_file() -> PathBuf {
    std::env::var_os("FOREMAN_TEST_MEMINFO").map_or_else(|| queue::MEMINFO.into(), PathBuf::from)
}

/// 拿驗 Claude Code 的鎖：被別人拿著就每 `PIN_RETRY` 再試，最多等 `wait`，等的時候印一次。
/// 只有鎖被別人拿著（`Busy`）才等；鎖檔開不了（`Io`，權限、磁碟）再等也一樣，直接回 75。
/// 超過回 75（等一下再來）；等的時候收到 Ctrl-C／SIGTERM 回 0，叫的那邊要換掉（`cmd_claude_check::ready` 一律換成 75：
/// 0 會被當成驗過）。控制程式開場不叫它：開場不等鎖（`pin`）。
/// 守的測試都在 tests/cli_run_claude.rs：拿掉等待，放掉鎖那支紅（變成馬上 75）；拿掉看停止訊號那段，
/// 等的時候送 TERM 那支紅；`Io` 也改成等，鎖檔開不了那支紅。
pub(crate) fn wait_lock(
    paths: &Paths,
    stop: &AtomicBool,
    wait: Duration,
) -> Result<claude_versions::Held, u8> {
    let until = Instant::now() + wait;
    let mut told = false;
    loop {
        match claude_versions::take_lock(paths) {
            Ok(held) => return Ok(held),
            Err(e @ claude_versions::LockError::Io(_)) => {
                eprintln!("{e}");
                return Err(exit::TRY_AGAIN);
            }
            Err(e @ claude_versions::LockError::Busy(_)) => {
                if Instant::now() >= until {
                    eprintln!("{e}；等了 {} 秒還沒跑完，等它跑完再來一次", wait.as_secs());
                    return Err(exit::TRY_AGAIN);
                }
                if !told {
                    say(&format!(
                        "另一個驗 Claude Code 正在跑，等它跑完（最多 {} 分鐘）",
                        wait.as_secs().div_ceil(60)
                    ));
                    told = true;
                }
            }
        }
        nap_until((Instant::now() + PIN_RETRY).min(until), stop);
        if stop.load(Ordering::SeqCst) {
            return Err(exit::OK);
        }
    }
}

/// 是一般檔（跟著捷徑看）而且有人能執行。
fn is_program(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// 資料檔旁邊那幾個資料夾：每次執行的、AI 的、放產出的上層。
struct Dirs<'a> {
    /// 資料檔不在預設位置時是它的位置（`Config::db_note`）。
    db_flag: Option<&'a Path>,
    runs: &'a Path,
    work: &'a Path,
    outputs: &'a Path,
    /// 步驟表與流水帳在哪：只拿來算受保護的位置。
    tables: &'a Path,
    ledger: Option<&'a Path>,
    /// 放備份的資料夾：也只拿來算受保護的位置。
    backups: Option<&'a Path>,
    github: GithubMode,
    github_poll_ms: Option<u64>,
    outbound: Option<OutboundSpec>,
    no_model_rules: bool,
}

/// 出錯停下時查原因、還在跑卻看起來卡住時去看（`worker/watch/` 的 `checkup_round.rs`、`stall_round.rs`），都是另派一個 AI。
/// 只在 `foreman run --ai claude` 開：升版檢查自己不用查，假 AI 演不出查到的答案。
fn send_lookers(config: &mut Config, db: &Path) {
    config.checkups = Some(crate::worker::watch::Checkups::new(db.to_path_buf()));
    config.stalls = Some(crate::worker::watch::Stalls::new(db.to_path_buf()));
}

/// 看著工人的那一塊：工人與假 AI 都是這支程式自己（給絕對路徑，系統起的工人拿不到呼叫者的 PATH）。
/// 派工單是 JSON，AI 的資料夾路徑不是 UTF-8 寫不進去：啟動時就驗。
fn watcher(
    db: &Path,
    dirs: &Dirs,
    writer: &Writer,
    ai: &Launch,
    slot: Option<&AiProgram>,
    gate: &Gate,
) -> Result<Watcher<Systemd>, String> {
    let Dirs {
        db_flag,
        runs,
        work,
        outputs,
        tables,
        ledger,
        backups,
        ref github,
        github_poll_ms,
        ref outbound,
        no_model_rules,
    } = *dirs;
    // 先驗再建：驗不過時不留下建了一半的資料夾。拿掉這個檢查 tests/cli_run.rs 非 UTF-8 那列會紅。
    if work.to_str().is_none() {
        return Err(format!(
            "AI 的資料夾路徑不是 UTF-8，派工單寫不進去：{}",
            work.display()
        ));
    }
    std::fs::create_dir_all(runs)
        .map_err(|e| format!("建不了每次執行的資料夾 {}：{e}", runs.display()))?;
    std::fs::create_dir_all(work)
        .map_err(|e| format!("建不了 AI 的資料夾 {}：{e}", work.display()))?;
    try_write(outputs)?;
    let exe = std::env::current_exe().map_err(|e| format!("找不到這支程式自己在哪：{e}"))?;
    let exe_text = exe
        .to_str()
        .ok_or_else(|| {
            format!(
                "這支程式的路徑不是 UTF-8，派工單寫不進去：{}",
                exe.display()
            )
        })?
        .to_string();
    let mut config = Config::new(
        runs.to_path_buf(),
        work.to_path_buf(),
        vec![exe.clone().into_os_string(), "worker".into()],
        vec![exe_text, "fake-ai".to_string()],
    );
    config.db_note = db_flag.map_or_else(String::new, |p| {
        format!(" --db {}", cmd_job::shell_word(&p.to_string_lossy()))
    });
    config.outputs_root = Some(outputs.to_path_buf());
    config.stage = crate::cmd_stage::is_stage(db);
    config.github = github.clone();
    config.github_poll_ms = github_poll_ms; // 只有 --github fake 時可能有值，檢查在讀參數那段
    config.outbound = outbound.clone();
    config.no_model_rules = no_model_rules;
    if let Launch::Claude {
        program,
        pinned,
        setup,
    } = ai
    {
        if let Some(p) = pinned.using.as_ref().filter(|p| p.path.to_str().is_none()) {
            return Err(format!(
                "驗過的那一份路徑不是 UTF-8，派工單寫不進去：{}",
                p.path.display()
            ));
        }
        // run 與 claude-check 共用這一份：驗的設定跟實際派工的設定不會分岔（tests/cli_run_claude.rs 比對兩邊）。
        claude_config(
            &mut config,
            program,
            &setup.path_env,
            setup.prepend.as_deref(),
            &Paths::for_db(db).decoy(),
        );
        // 派工只看這一格，開著時換版也只改它；換上去的一定在同一個 `bin/` 底下（路徑跟這一份一樣是 UTF-8）。
        config.ai_program = slot.cloned();
        send_lookers(&mut config, db);
    }
    // 本機檢查排隊：正式版才排，開發版不讀任何變數、不握（見 `checks_queue.rs` 檔頭）。
    let checks_lock = checks_queue::lock_for(!cfg!(debug_assertions));
    #[cfg(debug_assertions)]
    if test_guard() {
        config.guard_fake = true;
        config.own_places = own_places(db, exe.clone(), (tables, ledger, backups), &config);
    }
    if !matches!(ai, Launch::Fake) {
        config.watch_files = true;
        config.called_path =
            std::env::var_os("PATH").map_or_else(String::new, |p| p.to_string_lossy().into_owned());
        config.installed = Some(Installed::of(&exe, db, tables));
        config.own_places = own_places(db, exe, (tables, ledger, backups), &config);
        let claude_dir = config.ai_env.get("CLAUDE_CONFIG_DIR").map(String::as_str);
        // 找不到就不開場：默默不讀的話，AI 會少了「怎樣算做好」照做。放這裡不放 `claude_config`：升版檢查也叫那支。
        let claude_dir = config_dir(claude_dir).ok_or(
            "找不到家目錄（沒有設 HOME），不知道手冊放在哪：設好 HOME 或 CLAUDE_CONFIG_DIR 再開",
        )?;
        config.handbook = Some(claude_dir.join("skills"));
        config.guard_file = guard::local::default_file(
            std::env::var_os("XDG_CONFIG_HOME"),
            std::env::var_os("HOME"),
        );
        config.queue = Some(queue_look(checks_lock.clone()));
        // 假 AI 不排（README〈同時做幾件〉）：起工人前那道關卡不看鎖，格子裡也不握。
        config.checks_lock = checks_lock;
    }

    config.worker_env = unit_env(&config.ai_env, std::env::var_os("PATH"));
    config.gate = gate.clone();
    let reader = Reader::open(db).map_err(|e| e.to_string())?;
    Watcher::new(writer.handle(), reader, Systemd::default(), config)
        .map_err(|e| format!("每次執行的資料夾 {} 讀不到：{e}", runs.display()))
}

/// 看電腦放行從哪看：等硬碟、等處理器的資料夾、記憶體那個檔，與本機檢查的鎖檔、號碼牌資料夾（開發版都是空的：
/// 測試起的開發版不該照這台真的號碼牌決定起不起）。
fn queue_look(checks_lock: Option<PathBuf>) -> queue::Look {
    let tickets = checks_lock
        .is_some()
        .then(|| PathBuf::from(crate::ticket::DIR));
    queue::Look {
        pressure: pressure_dir(),
        meminfo: meminfo_file(),
        checks_lock,
        checks_rule: Default::default(),
        tickets,
    }
}

/// 測試用：假 AI 也走擋法（`tests/stage_five_walk.rs`）。不讀這台機器的本機清單，結果才不會每台不同。
#[cfg(debug_assertions)]
fn test_guard() -> bool {
    std::env::var_os("FOREMAN_TEST_GUARD").is_some()
}

/// 測試用：不在背景補問。給數「剛好幾件、幾輪」與亂砍的測試（`run_kill`、`swap_kill` 這些），多開的補答會讓它們數不準、
/// 編號對不上；欠答照記。正式版沒有這個開關：認它的話，設一個環境變數就沒有人補問了。
#[cfg(debug_assertions)]
fn no_asking() -> bool {
    std::env::var_os("FOREMAN_TEST_NO_ASK").is_some()
}

#[cfg(not(debug_assertions))]
fn no_asking() -> bool {
    false
}

/// 照這台機器算出來、不准 AI 改（登入資料連讀都不准）的位置。
/// PATH 用 `config` 裡派工真正帶的那一份，所以在 `claude_config` 之後叫。
fn own_places(
    db: &Path,
    exe: PathBuf,
    (tables, ledger, backups): (&Path, Option<&Path>, Option<&Path>),
    config: &Config,
) -> Vec<Place> {
    let home = guard::home_dir();
    let dir = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|d| d.is_absolute())
    };
    let claude_dir = config.ai_env.get("CLAUDE_CONFIG_DIR").map(String::as_str);
    of_machine(&Machine {
        claude_dir: config_dir(claude_dir).unwrap_or_else(|| home.join(".claude")),
        home,
        db: db.to_path_buf(),
        exe,
        tables: tables.to_path_buf(),
        ledger: ledger.map(Path::to_path_buf),
        backups: backups.map(Path::to_path_buf),
        path_env: config.ai_env.get("PATH").cloned().unwrap_or_default(),
        gitleaks: config.outbound.as_ref().map(|o| o.gitleaks.clone()),
        config_home: dir("XDG_CONFIG_HOME"),
        data_home: dir("XDG_DATA_HOME"),
    })
}

/// 叫真的 Claude Code 時，派工單裡「AI 怎麼啟動」那段（種類、程式、要加與要拿掉的環境變數）。
/// `foreman run --ai claude` 與 `foreman claude-check` 都叫這一個，驗的跟實際派工的是同一份設定。
/// `program` 是正在驗的那一份；`foreman run` 給 PATH 上那支，派工時換成驗過的那一份（`Config::ai_program`）；`path_env` 是呼叫的那一支自己的 PATH；`prepend` 排到 PATH 最前面；
/// `decoy` 是誘餌登入的資料夾（`Paths::decoy`）。
pub fn claude_config(
    config: &mut Config,
    program: &str,
    path_env: &str,
    prepend: Option<&str>,
    decoy: &Path,
) {
    config.ai_kind = AiKind::ClaudeCode;
    config.ai_argv = vec![program.to_string()];
    // 系統起的工人拿不到終端機的 PATH，給它 foreman run 自己的；--ai-path-prepend 的資料夾排最前面
    // （這台機器拿它放「新版套件滿 7 天才准裝」那道擋，不排最前面 AI 會直接找到真的安裝工具）。
    let path = match prepend {
        Some(dir) if path_env.is_empty() => dir.to_string(),
        Some(dir) => format!("{dir}:{path_env}"),
        None => path_env.to_string(),
    };
    config.ai_env.insert("PATH".to_string(), path);
    config.path_prepend = prepend.map(PathBuf::from);
    // 控制程式叫起來的 AI 不准把這台機器上的 Claude Code 升版；升版由人或編輯器做，控制程式驗過才用。
    let (name, value) = crate::claude_versions::NO_AUTOUPDATE;
    config.ai_env.insert(name.to_string(), value.to_string());
    let (name, value) = crate::guard::model::UNCHECKED_IS_NOT_AN_ERROR;
    config.ai_env.insert(name.to_string(), value.to_string());
    for (name, value) in crate::worker::claude::HELPER_ENV {
        config.ai_env.insert(name.to_string(), value.to_string());
    }
    for (name, value) in crate::worker::claude::MODEL_ENV {
        config.ai_env.insert(name.to_string(), value.to_string());
    }
    (config.ai_env_remove).extend(crate::worker::claude::HELPER_ENV_OFF.map(String::from));
    // 現在的 Claude Code 沒加 --bare 時會忽略金鑰、用訂閱登入；還是拿掉，行為哪天變了也不會改用金鑰。
    config
        .ai_env_remove
        .extend(["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"].map(String::from));
    // `gh` 與 `git`（經過 `gh auth git-credential`）只拿得到這裡的誘餌；檔由工人起 AI 前建、每次查（`worker/decoy.rs`）。
    // `REMOVE` 會蓋過誘餌或另開一條登入的路，所以拿掉；`CLAUDE_CODE_SIMPLE` 會讓 Claude Code 進簡易模式、不讀訂閱登入。
    // 什麼時候可以拿掉：AI 換到碰不到使用者登入的地方跑之後。
    config
        .ai_env
        .insert(decoy::ENV.to_string(), decoy.to_string_lossy().into_owned());
    config.ai_env_remove.extend(decoy::REMOVE.map(String::from));
    config.ai_env_remove.push("CLAUDE_CODE_SIMPLE".to_string());
    // 起 AI 前查你有沒有在編輯器開著要接回的那段對話（`worker/editor.rs`）。AI 環境設了設定資料夾就照它的。
    let config_dir = config.ai_env.get("CLAUDE_CONFIG_DIR").cloned();
    config.editor_sessions = crate::worker::editor::sessions_dir(config_dir.as_deref());
}

/// 系統起的工人與程式格子（跑檢查腳本、推分支這些）要帶的環境變數：只有 PATH。系統起的單位拿不到終端機的 PATH
/// （使用者層 systemd 的 PATH 只有系統那幾個資料夾），檢查腳本找不到裝在家目錄底下的 node 這類程式。
/// 叫真的 Claude Code 時用跟 AI 一樣的那份（`--ai-path-prepend` 的資料夾排最前面，腳本裝套件也擋得到）；
/// 假 AI 用 `foreman run` 自己的 PATH。兩樣都沒有就不帶。
pub fn unit_env(
    ai_env: &BTreeMap<String, String>,
    own_path: Option<OsString>,
) -> Vec<(OsString, OsString)> {
    ai_env
        .get("PATH")
        .map(OsString::from)
        .or(own_path)
        .map(|p| vec![(OsString::from("PATH"), p)])
        .unwrap_or_default()
}

/// 第一次收到：只把 `stop` 設成真；第二次（`stop` 已經是真）：馬上以 130／143 結束。
/// 先登記「已經是真就結束」，再登記「設成真」：同一次訊號照登記順序跑，第一次那個看到的還是假。
pub(crate) fn listen(stop: &Arc<AtomicBool>) -> std::io::Result<()> {
    for (sig, code) in [(SIGINT, 130), (SIGTERM, 143)] {
        signal_hook::flag::register_conditional_shutdown(sig, code, Arc::clone(stop))?;
        signal_hook::flag::register(sig, Arc::clone(stop))?;
    }
    Ok(())
}

/// 一直巡到 `stop` 變真；回結束碼。對 `Hand` 泛型：接上工人時換掉 `main` 傳的那一個就好。
/// `gate`：每走完一輪記時間、報同一件事是不是一直做不成，首頁靠它寫「控制程式卡住了」。
/// `guard` 每一輪開頭叫一次（看 Claude Code 版本、每天備份這些跟巡查同一條執行緒做的事）。
pub fn patrol<S: Store, H: Hand, O: Outside>(
    engine: &mut Engine<S, H, O>,
    every: Duration,
    stop: &AtomicBool,
    guard: &mut dyn FnMut(),
    gate: &Gate,
) -> u8 {
    let (mut seen, mut total) = (Seen::default(), Total::new());
    let mut troubles = Troubles::default();
    // 進迴圈前先記一次：剛開、第一輪就卡住也算得出停了多久。
    gate.round_done(cmd_job::now());
    while !stop.load(Ordering::SeqCst) {
        guard();
        let began = Instant::now();
        let report = match engine.tick(cmd_job::now()) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("寫入的那一支已經停了（{e}），巡查跟著停");
                say(&total.summary());
                return exit::TRY_AGAIN;
            }
        };
        let took = began.elapsed();
        let now = cmd_job::now();
        gate.round_done(now);
        gate.set_trouble(troubles.next(now, &report));
        total.add(&report, took);
        if let Some(l) = line(total.rounds, &report, &mut seen) {
            say(&l);
        }
        if let Some(l) = slow_line(total.rounds, took, &report) {
            say(&l);
        }
        nap_until(began + every, stop);
    }
    say(&total.summary());
    exit::OK
}

/// 睡到 `deadline`，每 `NAP` 看一次 `stop`。已經過了就不睡。
fn nap_until(deadline: Instant, stop: &AtomicBool) {
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        std::thread::sleep(left.min(NAP));
    }
}

fn spell_every(ms: u64) -> String {
    if ms.is_multiple_of(1_000) {
        format!("{} 秒", ms / 1_000)
    } else {
        format!("{ms} 毫秒")
    }
}

/// 同一個錯從第一次到最近一次滿這麼久，才算「一直做不成」、寫在首頁。跟判停住同一個數。
pub const TROUBLE_AFTER: Millis = gate::STALL_AFTER;

/// 每一句錯第一次與最近一次出現的時間：看有沒有同一件事一直做不成。
#[derive(Debug, Default)]
pub struct Troubles(BTreeMap<String, Trouble>);

#[derive(Debug)]
struct Trouble {
    first: Millis,
    last: Millis,
    /// 處理要做的事那段的錯。
    claim: bool,
}

impl Troubles {
    /// 收下這一輪的錯，回現在一直做不成的那一句（最久的）與它第一次出現的時間；沒有是 `None`。
    ///
    /// 這一輪沒再出現就算好了。例外：處理要做的事那段的錯，而這一輪有待辦留到下一輪，它可能只是沒輪到，
    /// 先留著，`TROUBLE_AFTER` 內都沒再出現才算好了。看的是「最近一次減第一次」、不是「現在減第一次」：
    /// 不然偶爾錯一兩次的會被寫成一直（tests/cli_run.rs 守）。
    pub fn next(&mut self, now: Millis, r: &Report) -> Option<(String, Millis)> {
        for e in &r.errors {
            let t = self.0.entry(e.clone()).or_insert(Trouble {
                first: now,
                last: now,
                claim: false,
            });
            t.last = now;
            t.claim = r.claim_errors.contains(e);
        }
        self.0.retain(|_, t| {
            t.last == now || (t.claim && r.deferred > 0 && now - t.last < TROUBLE_AFTER)
        });
        // 只交最久的那一句，不提還有別的：句子一變，收起過的提醒會再攤開。
        (self.0.iter())
            .filter(|(_, t)| t.last.saturating_sub(t.first) >= TROUBLE_AFTER)
            .min_by_key(|(_, t)| t.first)
            .map(|(what, t)| (what.clone(), t.first))
    }
}

/// 上一輪的錯與讀不回來的工作：這一輪只印新出現的。
#[derive(Debug, Default)]
pub struct Seen {
    errors: BTreeSet<String>,
    unreadable: BTreeSet<JobId>,
}

/// 第 `round` 輪印的那幾行；不用印回 `None`。`seen` 換成這一輪的。
pub fn line(round: u64, r: &Report, seen: &mut Seen) -> Option<String> {
    let counts = [
        (r.done as usize, "做了", "筆"),
        (r.stale as usize, "不用再做", "筆"),
        (r.opened.len(), "剩下的事自動開成工作", "件"),
        (r.started.len(), "開始", "件"),
        (r.pushed as usize, "推往下走", "件"),
        (r.held.len(), "停下等你", "件"),
        (r.timed_out.len(), "做太久", "件"),
        (r.fired.len(), "到時送出", "筆"),
        (r.checked.len(), "查停下原因或卡住", "件"),
    ];
    let hand = r
        .hand
        .iter()
        .map(|(what, n, unit)| (*n as usize, *what, *unit));
    let did: Vec<String> = counts
        .into_iter()
        .chain(hand)
        .filter(|(n, ..)| *n > 0)
        .map(|(n, what, unit)| format!("{what} {n} {unit}"))
        .collect();
    let new_errors: Vec<&String> = r
        .errors
        .iter()
        .filter(|e| !seen.errors.contains(*e))
        .collect();
    let unreadable: BTreeSet<JobId> = r.unreadable.iter().copied().collect();
    let more_unreadable = unreadable.iter().any(|j| !seen.unreadable.contains(j));
    let print = !did.is_empty() || !new_errors.is_empty() || more_unreadable;
    let mut out = None;
    if print {
        let mut text = format!(
            "第 {round} 輪：{}",
            if did.is_empty() {
                "沒做事".to_string()
            } else {
                did.join("、")
            }
        );
        if !unreadable.is_empty() {
            let ids: Vec<String> = unreadable.iter().map(ToString::to_string).collect();
            text.push_str(&format!(
                "；跳過讀不回來的 {} 件（工作 {}）",
                ids.len(),
                ids.join("、")
            ));
        }
        for f in r.fired.iter().chain(&r.checked) {
            text.push_str(&format!("\n  {f}"));
        }
        for e in &new_errors {
            text.push_str(&format!("\n  錯：{e}"));
        }
        out = Some(text);
    }
    // 自己一行、不寫第幾輪：跟這一輪做了什麼無關。之後靠這幾行看多常擠、門檻對不對。
    let crowd = r.crowd.as_ref().map(|load| match load {
        Load::Crowded(what) => format!("電腦擠（{what}），在跑的工作時限先停著不算"),
        Load::Free => "電腦不擠了，時限照常算".to_string(),
        Load::Unknown(why) => format!("量不到電腦擠不擠（{why}），時限照原本的算"),
    });
    if let Some(crowd) = crowd {
        out = Some(out.map_or(crowd.clone(), |text| format!("{crowd}\n{text}")));
    }
    seen.errors = r.errors.iter().cloned().collect();
    seen.unreadable = unreadable;
    out
}

/// 第 `round` 輪花了 `took`：到 `SLOW`（1 秒）以上回「慢：」那一行，說時間花在哪一段（處理待辦、收工人結果、其他）、
/// 其中系統指令、寫資料檔各多少，還有幾件要做的事留到下一輪；沒那麼久回 `None`。
pub fn slow_line(round: u64, took: Duration, r: &Report) -> Option<String> {
    if took < SLOW {
        return None;
    }
    let took = took.as_millis();
    let other = took.saturating_sub(u128::from(r.claims_ms) + u128::from(r.hand_ms));
    Some(format!(
        "慢：第 {round} 輪花了 {took} 毫秒：處理待辦 {} 毫秒、收工人結果 {} 毫秒、其他 {other} 毫秒；{}、留到下一輪的待辦 {} 件",
        r.claims_ms,
        r.hand_ms,
        spent_words(r),
        r.deferred
    ))
}

/// 「系統指令 N 次 X 毫秒、寫資料檔 N 次 X 毫秒」。
fn spent_words(r: &Report) -> String {
    format!(
        "系統指令 {} 次 {} 毫秒、寫資料檔 {} 次 {} 毫秒",
        r.sys.0, r.sys.1, r.writes.0, r.writes.1
    )
}

/// 從開始到現在的總數。
pub struct Total {
    began: Instant,
    /// 巡了幾輪。
    pub rounds: u64,
    done: u64,
    longest: Duration,
    busy: Duration,
    /// 最慢那一輪的報告（只留系統指令與寫資料檔兩組數字要用的）。
    slowest: Report,
}

impl Total {
    pub fn new() -> Total {
        Total {
            began: Instant::now(),
            rounds: 0,
            done: 0,
            longest: Duration::ZERO,
            busy: Duration::ZERO,
            slowest: Report::default(),
        }
    }

    pub fn add(&mut self, r: &Report, took: Duration) {
        self.rounds += 1;
        self.done += u64::from(r.done);
        if self.rounds == 1 || took > self.longest {
            self.longest = took;
            self.slowest = Report {
                sys: r.sys,
                writes: r.writes,
                ..Report::default()
            };
        }
        self.busy += took;
    }

    /// 停下時印的最後一行。
    pub fn summary(&self) -> String {
        let average = self.busy.as_millis() / u128::from(self.rounds.max(1));
        format!(
            "停了：共巡 {} 輪、做了 {} 筆、跑了 {} 秒；一輪最長 {} 毫秒、平均 {} 毫秒；最慢那輪：{}。",
            self.rounds,
            self.done,
            self.began.elapsed().as_secs(),
            self.longest.as_millis(),
            average,
            spent_words(&self.slowest)
        )
    }
}

impl Default for Total {
    fn default() -> Self {
        Total::new()
    }
}
