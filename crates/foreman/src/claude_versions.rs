//! Claude Code 的版本紀錄：哪些版本在這台機器上驗過（`foreman claude-check` 的每一項全過）、哪些沒過、哪些沒驗成，
//! 以及拿到一個候選版本時該怎麼做（`decide`）。控制程式只從「驗過的那一份」起 AI：
//! Claude Code 自己會升版（一兩天一版），沒驗過的版本不給工人用。
//!
//! 東西放在資料檔旁邊的 `<資料檔名>-claude/`（跟 `-runs/`、`-work/` 同一套命名），路徑只在 `Paths` 拼：
//! - `versions.json`：紀錄（`Record`）。改名寫入，讀不懂時當成空的、全部重驗（`read_record` 回一句提醒）。
//! - `bin/<版本>/claude`：驗過的那一份（真的複製，不用硬連結：硬連結跟原檔是同一份，原檔被就地改寫時驗過的那份也跟著變）。
//!   驗的時候先複製到 `bin/.staging-<程序編號>/`，過了才改名成 `bin/<版本>/`（`stage`、`promote`）。
//!   暫存名以 `.` 開頭，版本號一定以數字開頭（`parse_version`），兩種名字不會撞。
//! - `reports/<版本>-<時間>.txt`：每次驗的報告。`check/`：驗的時候用的暫存資料檔與資料夾（`cmd_claude_check.rs` 管）。
//! - `lock`：檔案鎖。讀改寫紀錄、跑一次驗都要先拿（`take_lock`）；會寫檔、刪檔的函式都要收它回的 `Held`，沒拿鎖編不過。
//!
//! 為什麼不放資料檔：資料檔只有控制程式能寫，手動跑的 `claude-check` 是另一支程序，拿不到寫入權；這份紀錄也不是工作狀態。
//!
//! 刻意不處理：
//! - 紀錄檔讀不懂時不留舊檔：當成空的重驗一輪比猜它的意思安全，代價是多用一輪額度。
//!   裡面任何一個版本號不合 `parse_version`（被手改、寫壞）也算讀不懂：版本號會拿去拼要刪的資料夾路徑。
//! - 已經在跑的 AI 不受刪舊版影響（Linux 刪檔不影響已經起來的程序），所以刪舊版不等工人。

use crate::cmd_claude_check::check_print;
use crate::read_file::{RUN_FILE_MAX, new_tmp, read_regular, text};
use crate::store::Millis;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 紀錄檔現在的格式號。
pub const FORMAT: u32 = 1;

/// 沒驗成之後隔多久再試（小時），第 n 次沒驗成之後等第 n 個。四次重試都沒驗成就停、等人手動跑：
/// 撞 5 小時額度時，隔 1+2+4 小時之後的那一次一定過了重置。什麼時候改：常常四次都沒驗成、而且人手動跑一次就過時拉長。
pub const RETRY_HOURS: [i64; 4] = [1, 2, 4, 8];

/// 暫存名資料夾的開頭（`Paths::staging`）。
const STAGING: &str = ".staging-";

/// 跑 `claude --version` 最多等多久：正常不到 1 秒，卡住的版本不該讓控制程式也卡住。
pub const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

/// 跑 `--version` 時帶的關自動更新設定（官方環境變數頁的名字）。派工單裡的也是這一個（`cmd_run::claude_config`）。
pub const NO_AUTOUPDATE: (&str, &str) = ("DISABLE_AUTOUPDATER", "1");

/// `<資料檔名>-claude/` 底下每個東西的位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    /// 資料檔旁邊的 `<資料檔名>-claude/`。一律完整路徑：驗的工人、AI 都在別的資料夾跑。
    pub fn for_db(db: &Path) -> Paths {
        let mut name = db.file_name().unwrap_or_default().to_os_string();
        name.push("-claude");
        let root = db.with_file_name(name);
        Paths {
            root: std::path::absolute(&root).unwrap_or(root),
        }
    }

    pub fn record(&self) -> PathBuf {
        self.root.join("versions.json")
    }

    pub fn lock(&self) -> PathBuf {
        self.root.join("lock")
    }

    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    /// 驗過的那一份：`bin/<版本>/claude`。
    pub fn copy(&self, version: &str) -> PathBuf {
        self.bin().join(version).join("claude")
    }

    /// 驗的時候的暫存名：`bin/.staging-<程序編號>/`（以 `.` 開頭，不會跟版本號撞名）。
    pub fn staging(&self) -> PathBuf {
        self.bin().join(format!("{STAGING}{}", std::process::id()))
    }

    /// 這次驗的報告檔：`reports/<版本>-<時間到秒>.txt`。
    pub fn report(&self, version: &str, now: Millis) -> PathBuf {
        self.reports().join(format!("{version}-{}.txt", stamp(now)))
    }

    pub fn reports(&self) -> PathBuf {
        self.root.join("reports")
    }

    /// 給 AI 的誘餌登入放哪（`worker/decoy.rs`）：每套控制程式一份。
    pub fn decoy(&self) -> PathBuf {
        self.root.join(crate::worker::decoy::DIR)
    }

    pub fn check(&self) -> PathBuf {
        self.root.join("check")
    }
}

/// 紀錄檔的長相。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Record {
    pub format: u32,
    #[serde(default)]
    pub passed: Vec<Passed>,
    #[serde(default)]
    pub failed: Vec<Failed>,
    /// 版本 → 沒驗成的次數與下次幾點可以再試。
    #[serde(default)]
    pub unverified: BTreeMap<String, Unverified>,
}

/// 驗過的版本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passed {
    pub version: String,
    /// 當時捷徑解開後的實際檔路徑（給人查是從哪裡複製來的）。
    pub source: PathBuf,
    /// 複製的那一份（`Paths::copy`）。
    pub path: PathBuf,
    pub checked_at: Millis,
    pub report: PathBuf,
    /// 驗的時候那套檢查的指紋（`cmd_claude_check::check_print`）。跟現在的不一樣（含舊紀錄沒有這欄、讀成空字串）
    /// 就當沒驗過：檢查改了（例如 AI 要照填的表格多了欄位），用舊檢查驗過不代表這一版照現在的用法行。
    /// 舊程式讀到多這一欄的紀錄照樣讀得懂（`Passed` 不拒讀多出的欄位）。
    #[serde(default)]
    pub check_print: String,
}

/// 沒過的版本：第幾項、原因。同一套檢查判的不自動重驗，人手動跑過了才換；檢查改過就不算數、會重驗。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failed {
    pub version: String,
    pub at: Millis,
    pub item: u32,
    pub reason: String,
    pub report: PathBuf,
    /// 意思同 `Passed::check_print`：別套檢查判的沒過不算數，要用現在這套重驗。
    #[serde(default)]
    pub check_print: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unverified {
    pub tries: u32,
    pub next_at: Millis,
    /// 意思同 `Passed::check_print`：別套檢查留下的次數與等待時間不算數，馬上可以驗。
    #[serde(default)]
    pub check_print: String,
}

impl Record {
    pub fn empty() -> Record {
        Record {
            format: FORMAT,
            ..Record::default()
        }
    }

    /// 記一次過了：同版本之前的沒過、沒驗成紀錄拿掉，驗過的那筆換成這次的。別套檢查寫的驗過、沒過不動（`forget`）。
    pub fn pass(&mut self, entry: Passed) {
        self.forget(&entry.version);
        self.passed.push(entry);
    }

    /// 記一次沒過（一律記成現在這套檢查判的）：同版本、同一套檢查之前驗過的也拿掉（行為變了，舊的過不算數）。
    pub fn fail(&mut self, entry: Failed) {
        self.forget(&entry.version);
        self.failed.push(Failed {
            check_print: check_print(),
            ..entry
        });
    }

    /// 記一次沒驗成。`tries` 是沒驗成的總次數，從 1 算、含第一次驗；`manual`（人手動跑的）從第 1 次重算，
    /// 控制程式自己驗的接著數。第 n 次之後隔 `RETRY_HOURS` 第 n 個再試，所以是第一次驗加四次重試；
    /// 下次幾點可以再試照 `RETRY_HOURS`；次數超過它的長度時 `next_at` 沒有意義（`decide` 判成停）。
    /// 一版只留一筆：別套檢查留下的直接蓋掉、次數從 1 數。
    pub fn not_verified(&mut self, version: &str, now: Millis, manual: bool) {
        let before = if manual {
            0
        } else {
            self.unverified_now(version).map_or(0, |u| u.tries)
        };
        self.forget(version);
        let tries = before.saturating_add(1);
        let gap = RETRY_HOURS
            .get((tries as usize).saturating_sub(1))
            .copied()
            .unwrap_or(RETRY_HOURS[RETRY_HOURS.len() - 1]);
        self.unverified.insert(
            version.to_string(),
            Unverified {
                tries,
                next_at: now.saturating_add(gap * 3_600_000),
                check_print: check_print(),
            },
        );
    }

    /// 驗過、沒過只拿掉同一版、同一套檢查的（沒驗成一版只有一筆，不管哪一套寫的都拿掉）：換版前新版先驗時，還在跑的舊版靠它自己那筆，不能一起拿掉
    /// （改回整版拿掉，tests/claude_versions.rs 的 `writing_a_result_leaves_the_other_checks_pass_alone` 會紅）。
    fn forget(&mut self, version: &str) {
        let now = check_print();
        self.passed
            .retain(|p| p.version != version || p.check_print != now);
        self.failed
            .retain(|f| f.version != version || f.check_print != now);
        self.unverified.remove(version);
    }

    /// 驗過、但複製的那一份不見了的版本，從驗過的清單拿掉（之後當沒驗過）。回拿掉的版本，兩套檢查都驗過的只回一次。
    pub fn forget_missing(&mut self, present: &dyn Fn(&Path) -> bool) -> Vec<String> {
        let mut gone: Vec<String> = Vec::new();
        self.passed.retain(|p| {
            let here = present(&p.path);
            if !here && !gone.contains(&p.version) {
                gone.push(p.version.clone());
            }
            here
        });
        gone
    }

    /// 這一版用現在這套檢查判成沒過的那一筆；別套檢查（含舊紀錄沒有指紋的）判的不算。
    pub fn failed_now(&self, version: &str) -> Option<&Failed> {
        let now = check_print();
        self.failed
            .iter()
            .find(|f| f.version == version && f.check_print == now)
    }

    /// 這一版用現在這套檢查沒驗成的次數與下次時間；別套檢查留下的不算。
    pub fn unverified_now(&self, version: &str) -> Option<&Unverified> {
        self.unverified
            .get(version)
            .filter(|u| u.check_print == check_print())
    }

    /// 這一版用現在這套檢查驗過的那一筆。用別套檢查驗過的不算（改成不比指紋 tests/claude_versions.rs
    /// 「舊檢查驗過的不算」那列會紅）。
    pub fn passed(&self, version: &str) -> Option<&Passed> {
        let now = check_print();
        self.passed
            .iter()
            .find(|p| p.version == version && p.check_print == now)
    }

    /// 這一版驗過的那一筆，不管是哪一套檢查驗的。找已經複製好的那一份用：`stage` 重驗時拿它驗、不另複製；
    /// 驗之前也先看那一份跑不跑得起來，壞了就重新複製（`cmd_claude_check::verify_items`）。
    pub fn passed_any(&self, version: &str) -> Option<&Passed> {
        self.passed.iter().find(|p| p.version == version)
    }
}

/// 偵測到的候選版本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Candidate {
    /// `real` 是捷徑解開後的實際檔。
    Version { version: String, real: PathBuf },
    /// 讀不到版本（`--version` 失敗、逾時、印的不是版本號），帶原因。
    Unreadable(String),
}

/// 拿到候選版本之後怎麼做。`Passed` 是要用的那一份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// 候選驗過、複製的那份在：用它（開場）／換過去（巡查中，含人手動驗過的）。
    Use(Passed),
    /// 繼續用舊的；`why` 是為什麼不用候選。
    Keep { using: Passed, why: Why },
    /// 一個能用的都沒有、候選該驗：開場先在前景驗。
    CheckNow { version: String },
    /// 一個能用的都沒有、也不該驗。
    Stop(Why),
    /// 正在用的那份不見了，退回上一個驗過的（巡查時查）。
    Fallback { gone: String, to: Passed },
}

/// 不用候選的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// 候選還沒驗、或沒驗成且到時間再試：要驗（控制程式在背景驗，見 `claude_keeper.rs`）。
    NotChecked { version: String },
    /// 沒驗成、還沒到再試的時間。
    Waiting { version: String, next_at: Millis },
    /// 現在這套檢查判的沒過：不自動重驗。
    Failed(Failed),
    /// 沒驗成的重試都用完了：等人手動跑。
    GaveUp { version: String, tries: u32 },
    /// 讀不到候選的版本。
    Unreadable(String),
    /// 正在用的那份不見了，也沒有上一個驗過的。
    AllGone { gone: String },
}

/// 拿到候選版本時怎麼做（純函式，`tests/claude_versions.rs` 每列一個測試）。
/// `in_use` 是正在用的版本（開場是 `None`）；`present` 回複製的那份在不在（測試傳假的）。
/// 舊的（「有驗過的版本在用」）：正在用的那份在就是它，不然是驗過、那份在、不是候選的版本裡最晚驗的那一個。
pub fn decide(
    record: &Record,
    candidate: &Candidate,
    now: Millis,
    in_use: Option<&str>,
    present: &dyn Fn(&Path) -> bool,
) -> Action {
    let usable = |v: &str| record.passed(v).filter(|p| present(&p.path));
    if let Candidate::Version { version, .. } = candidate
        && let Some(p) = usable(version)
    {
        return Action::Use(p.clone());
    }
    let candidate_version = match candidate {
        Candidate::Version { version, .. } => Some(version.as_str()),
        Candidate::Unreadable(_) => None,
    };
    let latest_other = |skip: Option<&str>| {
        let skip: Vec<&str> = [skip, candidate_version].into_iter().flatten().collect();
        latest_other(record, &skip, present).cloned()
    };
    // 正在用的那份不見了：先退回，候選下一輪再看（那時正在用的是退回的那一個）。
    if let Some(v) = in_use
        && usable(v).is_none()
    {
        return match latest_other(Some(v)) {
            Some(to) => Action::Fallback {
                gone: v.to_string(),
                to,
            },
            None => Action::Stop(Why::AllGone {
                gone: v.to_string(),
            }),
        };
    }
    let old = match in_use {
        Some(v) => usable(v).cloned(),
        None => latest_other(None),
    };
    let why = match candidate {
        Candidate::Unreadable(why) => Why::Unreadable(why.clone()),
        Candidate::Version { version, .. } => {
            if let Some(f) = record.failed_now(version) {
                Why::Failed(f.clone())
            } else {
                match record.unverified_now(version) {
                    Some(u) if u.tries as usize > RETRY_HOURS.len() => Why::GaveUp {
                        version: version.clone(),
                        tries: u.tries,
                    },
                    Some(u) if u.next_at > now => Why::Waiting {
                        version: version.clone(),
                        next_at: u.next_at,
                    },
                    _ => Why::NotChecked {
                        version: version.clone(),
                    },
                }
            }
        }
    };
    match (old, why) {
        (Some(using), why) => Action::Keep { using, why },
        (None, Why::NotChecked { version }) => Action::CheckNow { version },
        (None, why) => Action::Stop(why),
    }
}

/// 「上一個驗過的」：驗過、複製的那份在、不在 `skip` 裡的版本中最晚驗的那一個。
/// `decide` 挑舊的、換版時算要留的上一個（`prune` 的 `previous`）都叫這一個，兩邊不會挑得不一樣。
pub fn latest_other<'a>(
    record: &'a Record,
    skip: &[&str],
    present: &dyn Fn(&Path) -> bool,
) -> Option<&'a Passed> {
    let now = check_print();
    record
        .passed
        .iter()
        .filter(|p| p.check_print == now && present(&p.path) && !skip.contains(&p.version.as_str()))
        .max_by_key(|p| p.checked_at)
}

/// 換版當下保留哪些：正在用的、上一個（`previous`）以外的驗過的版本，刪掉複製的那份、從清單拿掉；
/// `bin/` 底下不在驗過清單裡的版本資料夾（之前驗過、後來手動重驗沒過或沒驗成的）也一起刪。
/// 只刪 `bin/` 底下一層、名字合 `parse_version` 的資料夾；暫存名（`.` 開頭）不碰，那是 `stage` 的事。
/// 不留的版本裡，別套檢查寫的沒過、沒驗成也順手清掉（不清會一直多）；現在這套寫的一律留著：清掉的話，
/// 沒過的那一版會被當成沒驗過、在背景自動重驗，剛好過了就換回有問題的那一版。
/// 回刪掉的版本；刪不掉的照樣從清單拿掉（之後不會再用），原因一起回。
pub fn prune(
    _lock: &Held,
    paths: &Paths,
    record: &mut Record,
    current: &str,
    previous: Option<&str>,
) -> Vec<(String, Option<String>)> {
    let keep = |v: &str| v == current || Some(v) == previous;
    let mut doomed: Vec<String> = record
        .passed
        .iter()
        .filter(|p| !keep(&p.version))
        .map(|p| p.version.clone())
        .collect();
    if let Ok(entries) = std::fs::read_dir(paths.bin()) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if parse_version(&name).as_deref() == Some(name.as_str())
                && !keep(&name)
                && !doomed.contains(&name)
            {
                doomed.push(name);
            }
        }
    }
    doomed.sort();
    doomed.dedup();
    let mut removed = Vec::new();
    for version in doomed {
        // 版本號讀進來時驗過（`read_record`）；這裡再擋一次，刪的一定是 `bin/` 底下一層。
        if parse_version(&version).as_deref() != Some(version.as_str()) {
            continue;
        }
        let dir = paths.bin().join(&version);
        let err = match std::fs::remove_dir_all(&dir) {
            Ok(()) => None,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => Some(format!("刪不掉 {}：{e}", dir.display())),
        };
        removed.push((version, err));
    }
    record.passed.retain(|p| keep(&p.version));
    let now = check_print();
    record
        .failed
        .retain(|f| keep(&f.version) || f.check_print == now);
    record
        .unverified
        .retain(|v, u| keep(v) || u.check_print == now);
    removed
}

/// 讀紀錄檔。檔不在回空的；讀不懂（不是 JSON、格式號不對）也回空的，第二個值是給人看的一句。
/// 讀不到（權限、磁碟）回錯：當成空的會把驗過的全部重驗一次，那是讀得懂但真的空時才該做的事。
pub fn read_record(paths: &Paths) -> Result<(Record, Option<String>), String> {
    let file = paths.record();
    let text = match read_regular(&file, RUN_FILE_MAX).and_then(|(b, _)| text(b)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Record::empty(), None)),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            return Ok((Record::empty(), Some(unreadable(&file, &e.to_string()))));
        }
        Err(e) => return Err(format!("讀不到 {}：{e}", file.display())),
    };
    match serde_json::from_str::<Record>(&text) {
        Ok(r) if r.format == FORMAT => match (bad_version(&r), bad_path(&r)) {
            (None, None) => Ok((r, None)),
            (Some(v), _) => Ok((
                Record::empty(),
                Some(unreadable(&file, &format!("版本號 {v:?} 不合格"))),
            )),
            (None, Some(p)) => Ok((
                Record::empty(),
                Some(unreadable(
                    &file,
                    &format!("驗過的那一份路徑 {} 不是 bin/<版本>/claude", p.display()),
                )),
            )),
        },
        Ok(r) => Ok((
            Record::empty(),
            Some(unreadable(&file, &format!("格式號 {} 不認得", r.format))),
        )),
        Err(e) => Ok((Record::empty(), Some(unreadable(&file, &e.to_string())))),
    }
}

/// 紀錄裡第一個不合 `parse_version` 的版本號（三種紀錄都看）。
fn bad_version(r: &Record) -> Option<String> {
    let versions = r
        .passed
        .iter()
        .map(|p| &p.version)
        .chain(r.failed.iter().map(|f| &f.version))
        .chain(r.unverified.keys());
    versions
        .filter(|v| parse_version(v).as_deref() != Some(v.as_str()))
        .map(|v| v.to_string())
        .next()
}

/// 驗過的紀錄裡第一個路徑不是 `…/bin/<那一版>/claude` 的（控制程式只執行自己複製的那一份，紀錄被改成指到別的檔就不信）。
/// 只比最後三層、不比整條：資料檔換用相對或絕對路徑叫時，同一份紀錄照樣讀得懂。
fn bad_path(r: &Record) -> Option<PathBuf> {
    r.passed
        .iter()
        .find(|p| {
            !p.path
                .ends_with(Path::new("bin").join(&p.version).join("claude"))
        })
        .map(|p| p.path.clone())
}

/// `read_record` 讀不懂時那句的結尾：開場與 `claude-check` 照它做（當成空的）；控制程式開著時不照它做，
/// 拿掉這段再印（`claude_keeper.rs`）。
pub const UNREADABLE_TAIL: &str = "，當成空的：驗過的版本全部重驗";

fn unreadable(file: &Path, why: &str) -> String {
    format!(
        "Claude Code 版本紀錄 {} 讀不懂（{why}）{UNREADABLE_TAIL}",
        file.display()
    )
}

/// 寫紀錄檔：先寫同資料夾的暫存檔、`sync_all`、再改名（死在哪一刻都不會留下半個檔）。資料夾不在會先建。
pub fn write_record(_lock: &Held, paths: &Paths, record: &Record) -> Result<(), String> {
    let file = paths.record();
    let fail = |e: std::io::Error| format!("寫不進 {}：{e}", file.display());
    std::fs::create_dir_all(&paths.root).map_err(fail)?;
    let bytes = serde_json::to_vec_pretty(record).map_err(|e| fail(std::io::Error::other(e)))?;
    let tmp = paths.root.join(".versions.json.tmp");
    let mut f = new_tmp(&tmp).map_err(fail)?;
    f.write_all(&bytes).map_err(fail)?;
    f.sync_all().map_err(fail)?;
    std::fs::rename(&tmp, &file).map_err(fail)
}

/// 拿不到鎖的兩種情況。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockError {
    /// 另一支程式（或同一支程式裡的另一條執行緒）正拿著。
    Busy(PathBuf),
    Io(String),
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LockError::Busy(p) => {
                write!(f, "另一個驗 Claude Code 的正在跑（拿著 {}）", p.display())
            }
            LockError::Io(why) => write!(f, "{why}"),
        }
    }
}

/// 拿著的鎖：丟掉時放掉。寫紀錄、複製、刪資料夾的函式都收它，沒拿鎖就叫不了。
#[derive(Debug)]
pub struct Held(File);

/// 明確解鎖，不只靠關檔：同一支程式剛分出來、還沒換成別的程式的子程序手上也有這個檔，
/// 只關自己這邊的話，那一瞬間鎖還在，緊接著來拿的會被說「另一個驗的正在跑」。解鎖是對同一次開檔的全部一起放。
/// 解鎖失敗不理：接著關檔，跟以前一樣最晚等那個子程序換掉就放。
impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// 拿檔案鎖（跟 `store/writer.rs`、`cmd_selfcheck.rs` 同一種）：拿到的鎖丟掉時放掉；程式被砍時系統放掉。
/// 同一支程式裡開兩次也互擋（各自開檔，鎖掛在開的那一個上）。資料夾不在會先建。
pub fn take_lock(paths: &Paths) -> Result<Held, LockError> {
    let path = paths.lock();
    std::fs::create_dir_all(&paths.root)
        .map_err(|e| LockError::Io(format!("建不了 {}：{e}", paths.root.display())))?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        // 位置被放了管道時馬上回錯，不等有人來讀；是連結也不跟。
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
        .map_err(|e| LockError::Io(format!("開不了 {}：{e}", path.display())))?;
    match file.try_lock() {
        Ok(()) => Ok(Held(file)),
        Err(std::fs::TryLockError::WouldBlock) => Err(LockError::Busy(path)),
        Err(std::fs::TryLockError::Error(e)) => {
            Err(LockError::Io(format!("拿不到 {}：{e}", path.display())))
        }
    }
}

/// 版本號只准數字、英文字母、`.`、`-`、`+`，開頭要是數字：它會變成 `bin/<版本>/` 的資料夾名，
/// 不能是 `..` 或帶 `/`。`2.1.346 (Claude Code)` 取第一段。
pub fn parse_version(stdout: &str) -> Option<String> {
    let first = stdout.split_whitespace().next()?;
    let ok = first.starts_with(|c: char| c.is_ascii_digit())
        && first
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
        && !first.contains("..");
    ok.then(|| first.to_string())
}

/// 發現新版：解開 `program`（PATH 裡找到的 `claude`，多半是捷徑）指到的實際檔；跟上次解開的一樣就沿用上次讀到的版本號、
/// 不再跑 `--version`；不一樣才跑。讀不到不記（下次照樣再跑）。
#[derive(Debug, Default)]
pub struct Detector {
    /// 上次解開的實際檔、它的大小與修改時間、讀到的版本號：三樣都沒變才沿用（原地覆寫的安裝方式路徑不變）。
    last: Option<(Seen, String)>,
    /// 跑過幾次 `--version`（給測試看「捷徑沒變不跑」）。
    pub asked: u32,
}

impl Detector {
    pub fn detect(&mut self, program: &Path) -> Candidate {
        let real = match program.canonicalize() {
            Ok(r) => r,
            Err(e) => {
                return Candidate::Unreadable(format!("{} 解不開：{e}", program.display()));
            }
        };
        let seen = Seen::of(&real);
        if let Some((last, version)) = &self.last
            && *last == seen
        {
            return Candidate::Version {
                version: version.clone(),
                real,
            };
        }
        self.asked += 1;
        match ask_version(&real) {
            Ok(version) => {
                self.last = Some((seen, version.clone()));
                Candidate::Version { version, real }
            }
            Err(why) => Candidate::Unreadable(why),
        }
    }
}

/// 認「同一個檔沒變」用的：路徑、大小、修改時間。讀不到大小或時間時是 `None`，那就只要路徑一樣、也照樣比得出變了沒。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    path: PathBuf,
    meta: Option<(u64, std::time::SystemTime)>,
}

impl Seen {
    fn of(path: &Path) -> Seen {
        let meta = std::fs::metadata(path)
            .ok()
            .and_then(|m| Some((m.len(), m.modified().ok()?)));
        Seen {
            path: path.to_path_buf(),
            meta,
        }
    }
}

/// 跑 `<程式> --version`（帶關自動更新），`VERSION_TIMEOUT` 內拿不到算讀不到；結束碼不是 0 也算讀不到。
/// 讀輸出在另一條執行緒：程式結束了但它留下的程序還握著輸出時，等滿時限就不等了（那條執行緒留著，等握著的程序結束自己收）。
pub fn ask_version(program: &Path) -> Result<String, String> {
    let mut child = Command::new(program)
        .arg("--version")
        .env(NO_AUTOUPDATE.0, NO_AUTOUPDATE.1)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{} --version 起不來：{e}", program.display()))?;
    let began = Instant::now();
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(mut s) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
            let _ = tx.send(out);
        });
    }
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if began.elapsed() >= VERSION_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "{} --version 等了 {} 秒沒結束",
                    program.display(),
                    VERSION_TIMEOUT.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(format!("{} --version 等不到結束：{e}", program.display())),
        }
    };
    let left = VERSION_TIMEOUT.saturating_sub(began.elapsed());
    let out = rx.recv_timeout(left).map_err(|_| {
        format!(
            "{} --version 結束了，但 {} 秒內輸出沒收完（它留下的程序還握著）",
            program.display(),
            VERSION_TIMEOUT.as_secs()
        )
    })?;
    if !status.success() {
        return Err(format!(
            "{} --version 結束碼 {}",
            program.display(),
            status.code().map_or("不明".to_string(), |c| c.to_string())
        ));
    }
    parse_version(&out).ok_or_else(|| {
        format!(
            "{} --version 印的不是版本號：{}",
            program.display(),
            out.trim().chars().take(80).collect::<String>()
        )
    })
}

/// 驗的時候用哪一份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Staged {
    /// 這一版已經驗過、那份也在：直接拿那份驗、不複製（避免寫進一個正在執行的檔）。
    Existing(PathBuf),
    /// 剛複製到暫存名資料夾；`file` 是裡面的 `claude`。
    Fresh { dir: PathBuf, file: PathBuf },
}

impl Staged {
    pub fn file(&self) -> &Path {
        match self {
            Staged::Existing(f) => f,
            Staged::Fresh { file, .. } => file,
        }
    }
}

/// 準備驗的那一份。會清掉 `bin/` 底下所有暫存名資料夾（上次驗到一半被砍留下的；拿著鎖就不會有別人正在複製）。
pub fn stage(
    _lock: &Held,
    paths: &Paths,
    record: &Record,
    version: &str,
    real: &Path,
) -> Result<Staged, String> {
    // 不管是哪一套檢查驗過的：舊檢查驗過、現在要重驗的同一版，拿已經複製好的那一份驗。
    if let Some(p) = record.passed_any(version)
        && p.path.is_file()
    {
        return Ok(Staged::Existing(p.path.clone()));
    }
    let bin = paths.bin();
    std::fs::create_dir_all(&bin).map_err(|e| format!("建不了 {}：{e}", bin.display()))?;
    if let Ok(entries) = std::fs::read_dir(&bin) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with(STAGING) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    let dir = paths.staging();
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了 {}：{e}", dir.display()))?;
    let file = dir.join("claude");
    // `fs::copy` 連權限一起抄。
    std::fs::copy(real, &file).map_err(|e| {
        let _ = std::fs::remove_dir_all(&dir);
        format!("複製不了 {} 到 {}：{e}", real.display(), file.display())
    })?;
    Ok(Staged::Fresh { dir, file })
}

/// 過了：暫存名資料夾改名成 `bin/<版本>/`，回驗過的那一份的路徑。那個名字已經有東西先刪掉：不在驗過清單裡的舊殘留，
/// 或驗過、但那一份檔壞了所以重新複製的。
pub fn promote(
    _lock: &Held,
    paths: &Paths,
    staged: &Staged,
    version: &str,
) -> Result<PathBuf, String> {
    match staged {
        Staged::Existing(f) => Ok(f.clone()),
        Staged::Fresh { dir, .. } => {
            let dest = paths.bin().join(version);
            if dest.exists() {
                std::fs::remove_dir_all(&dest)
                    .map_err(|e| format!("刪不掉舊的 {}：{e}", dest.display()))?;
            }
            std::fs::rename(dir, &dest)
                .map_err(|e| format!("{} 改名成 {} 失敗：{e}", dir.display(), dest.display()))?;
            Ok(paths.copy(version))
        }
    }
}

/// 沒過、沒驗成：刪掉自己的暫存名資料夾；驗過清單裡的那份一律不刪。
pub fn discard(staged: &Staged) {
    if let Staged::Fresh { dir, .. } = staged {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// 環境變數名看起來是金鑰：含 `API_KEY`、`TOKEN`、`SECRET`，或以 `ANTHROPIC_` 開頭。
/// 規則只寫在這裡；`claude-check` 第 1 項、工人每次起 AI 前（`worker/decoy.rs`）與測試都叫它。
pub fn looks_like_key(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["API_KEY", "TOKEN", "SECRET"]
        .iter()
        .any(|w| upper.contains(w))
        || upper.starts_with("ANTHROPIC_")
}

/// 報告檔名用的時間：世界標準時間到秒 `20261214T073000Z`（不另外加套件算時區；到秒是同一分鐘重跑不會蓋掉前一份）。
pub fn stamp(ms: Millis) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // 從 1970-01-01 起的天數換成年月日（Howard Hinnant 的 civil_from_days）。
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}
