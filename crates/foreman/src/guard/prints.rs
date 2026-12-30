//! 每一格開始前後各看一次「盯著的檔」，有變就停下：AI 把改檔寫在一支程式裡再執行，前面擋指令、擋讀寫檔的規則看不出來，
//! 這裡看的是檔真的變了沒，不看 AI 用什麼方法改。由工人（`worker/run.rs`）與跑檢查的背景程式（`cmd_program.rs`）叫，
//! 合併那格重跑測試時自己叫（`Keeper::around`，`github/merge.rs`）：它前後會把主分支併進 AI 那份，只能比跑測試那一段。
//! 不放巡查：巡查一輪要在 1.5 秒內，不該讀檔算指紋；「還原之後、起 AI 之前」那一刻也只有工人知道。
//!
//! 盯哪些由控制程式組派工單時挑（`watch_of`）；一次執行的先後由 `Keeper` 管：
//! `leftover`（上一次被砍、沒比到的先補比）→ `take`（記起點）→ 起 AI 或跑測試 → `check`（再看一次、比）。
//! 起點記在 `<放執行資料夾的地方>/j<工作>-prints.json`，一件工作一個。
//!
//! 規矩：
//! - 比不出來（檔太多、讀不到自己記的起點）一律當成有變。
//! - 有變只停下、不改回去：分不出是誰改的，改回去可能蓋掉使用者剛做的事。例外是控制程式那份自己的 git 設定：
//!   正確內容算得出來，不改回就會推到別處，所以每次連外前都整理（`workspace/own_config.rs`，跟這裡分開做，比完才整理）。
//! - 三種平常的事不算有變（`excused`）：提交過的、照換版步驟換版（`Installed`）、換模型。判的途中出錯當成有變。拿掉任一種，
//!   使用者每天更新檢查程式、換模型時，正在跑的工作會全部停下（2026-12-22 量到一天最多 34 次提交）。
//!
//! 刻意不處理：
//! - 改完又改回原樣、改完自己提交、連起點檔一起改：AI 跟控制程式同一個帳號，擋不住。
//! - 叫 AI 的格子：AI 留下的背景程式在比完到工人結束之間才改的；逃到工人以外的程式之後才改的：下一格的起點就是改過的樣子。
//!   跑專案測試的兩格先收光才比（`engine/program/pen.rs`），沒有前面那種；存心繞過的除外，見該檔檔頭。
//! - 跳過的快取資料夾裡，已編譯的 `.pyc` 被換掉；使用者自己那些 git 的 `.git/`（每次提交都會變）被改。
//! - 判到寫結果之間使用者剛好改了檔：下一格的起點才看得到，不報。
//! - 工人剛寫好「有變」、巡查還沒收（一秒內），使用者把工作移出本週：那次的結果被拒，那一處不會再報。
//! - 補比停下之後再試的那次，AI 不會收到「上一次做到一半」那段：對話還是同一段，它看得到自己做過什麼。
//! - 專案自己的工具（`cargo`、`node`）、一直在變的東西（資料檔、登入檔）不盯。

use super::{Place, PlaceKind, files, machine, mask, normalize};
use crate::engine::program::message as program_message;
use crate::read_file::{RUN_FILE_MAX, read_regular};
use crate::store::{JobId, Millis};
use crate::worker::message::{RESULT_FILE, run_dir, write_json};
use crate::worker::run::now_ms;
use crate::workspace::own_config;
use crate::{taipei, workspace};
use foreman_core::snapshot::fingerprint;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const FORMAT: u32 = 1;

/// 這個大小以內的檔算內容的指紋；再大的（執行檔）只看大小、時間與編號：開發版的執行檔上百 MB，每格算兩次會拖慢。
/// 一般帳號改得了修改時間、改不了狀態時間，換掉內容一定看得出來。什麼時候調：盯的檔常常比它大、又常常只動時間不動內容時。
const SMALL: u64 = 1024 * 1024;

/// 執行檔最多讀多大。開發版約一百多 MB（2026-12-22）；超過當成有變。
/// 什麼時候放寬：真的執行檔接近它時。
const MAX_READ: u64 = 512 * 1024 * 1024;

/// 起點檔最多讀多大（結果檔照 `RUN_FILE_MAX`，跟巡查收結果同一個數字）：平常幾十 KB；盯滿 `MAX_SEEN` 個檔約 6 MB，路徑都上千字時約 20 MB
/// （中文約三倍）。
/// 什麼時候放寬：`MAX_SEEN` 調大、或 AI 交的文字真的接近它時。
const MAX_BEFORE: u64 = 64 * 1024 * 1024;

/// 換版紀錄最多讀多大：`sha256sum` 印的一行（指紋加路徑），平常不到一百位元組；超過當沒記、會停一次。
/// 什麼時候放寬：執行檔的路徑真的長到接近它時。
const MAX_NOTE: u64 = 4096;

/// 步驟表的換版清單最多讀多大：一個檔一行、一百位元組上下，現在三十幾個檔；超過當沒記、會停一次。
/// 什麼時候放寬：步驟表資料夾的檔接近兩千個時。
const MAX_LIST: u64 = 256 * 1024;

/// 已經有這麼多處有變就不再一處一處問 git（每處要起好幾次）：反正要停下，只剩「變了幾處」會多算提交過的。
/// 什麼時候調：常常看到幾處裡混著提交過的時。
const ENOUGH: usize = 100;

/// 全部合計最多看幾個檔與資料夾，超過就停下。這台機器現在幾百個（2026-12-22）；到兩萬個時每格前後要多花好幾秒，
/// 多半是清單寫到了不該盯的大資料夾。什麼時候放寬：真的要盯那麼多，而且量過一格多花的時間可以接受。
const MAX_SEEN: usize = 20_000;

/// 執行就會變的快取，不看。什麼時候放開：有人真的靠換掉快取裡的檔繞過，或工具改成不寫快取時。
const CACHES: [&str; 2] = ["__pycache__", ".ruff_cache"];

/// 控制程式與工人照名字找的程式（`bash`、`sh` 是檢查腳本開頭那行與工人用的，`kill` 是查專案到時間時收掉腳本用的，
/// `curl` 送通知到 Google Chat 用的，`crontab` 看有沒有多了開機自動執行用的，`journalctl` 查停下的原因時讀服務紀錄用的）。`src/` 裡多叫一支沒加進來，
/// tests/guard_prints.rs 會紅。
pub const CALLED: [&str; 12] = [
    "gh",
    "git",
    "gitleaks",
    "claude",
    "systemctl",
    "systemd-run",
    "bash",
    "sh",
    "kill",
    "curl",
    "crontab",
    "journalctl",
];

/// Claude Code 設定檔裡，換模型、換思考強度會動到的那幾項：不看。
/// 什麼時候改：Claude Code 換了欄位名（換模型會停）就跟著改；這幾項之後能影響檢查設定就拿掉。
const MODEL_KEYS: [&str; 3] = ["model", "modelSettings", "effortLevel"];

/// 網頁上讓它再做一次的按鈕：平常叫〔重試〕，那一格能送回去修時叫〔放行重跑〕（`web/js/views.js`）。
pub const AGAIN: &str = "按〔重試〕（有的格子叫〔放行重跑〕）";

/// 停下的原因裡固定有的一句：查原因的 AI 靠它認出是這一種（`worker/checkup.rs`）。
pub const CHANGED: &str = "不該動的檔變了";

/// 停下的原因最多列幾處、每處最多幾個字。
const SHOWN: usize = 3;
const SHOWN_CHARS: usize = 200;

/// 派工單帶的：這一格前後要比哪些。派工單沒有就不比（假 AI、升版檢查）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watch {
    pub spots: Vec<Spot>,
    /// 往下走時碰到就跳過、連指紋都不記的：登入資料，與包在裡面的 AI 資料夾。
    pub skip: Vec<Skip>,
    /// 控制程式自己找程式用的 `PATH`。
    pub path_env: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<Installed>,
}

/// 要看的一處：一個檔，或一個資料夾底下全部。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    pub path: PathBuf,
    /// 改完提交過的不算。兩份程式碼裡的設定是假：AI 在自己的資料夾就能提交。
    pub committed_ok: bool,
    /// Claude Code 的設定檔：`MODEL_KEYS` 不看。
    pub settings: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skip {
    pub path: PathBuf,
    /// 名字以它開頭的也算（跟 `Place::prefix` 同一個意思）。
    pub prefix: bool,
}

/// 控制程式的執行檔、步驟表資料夾，與換版時記下「裝的是哪一份」的兩個檔（`scripts/stage.sh` 在裝之前寫，`sha256sum` 的格式）：
/// 對得上就是換版。不認「某個資料夾編出來的那一份」：換版在哪個工作樹編都可以，而且那裡之後再編一次就對不上。
/// 步驟表的清單只有測試環境換版（deploy）會寫：正式版的步驟表在使用者的 git 裡，照「提交過的」放行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    pub exe: PathBuf,
    pub note: PathBuf,
    /// 舊版寫的起點與派工單沒有這一項：不放行步驟表。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tables: Option<Tables>,
}

/// 步驟表資料夾，與換版時記下裡面該有哪些檔的清單（一行「指紋、兩格空白、`./` 開頭的相對路徑」）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tables {
    pub dir: PathBuf,
    pub list: PathBuf,
}

impl Installed {
    /// 紀錄放資料檔旁邊、名字以資料檔開頭：保護位置本來就整批擋寫（`machine.rs`）。
    /// 換版腳本照字面把字尾接在 `--db` 後面，這裡也一樣，不順著捷徑找真的位置。
    /// 換成絕對路徑：讀它的是工人，工作資料夾跟控制程式不同。
    pub fn of(exe: &Path, db: &Path, tables: &Path) -> Installed {
        let absolute = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        let beside = |suffix: &str| {
            let mut name = absolute(db).into_os_string();
            name.push(suffix);
            PathBuf::from(name)
        };
        Installed {
            exe: exe.to_path_buf(),
            note: beside(".installed-sha256"),
            tables: Some(Tables {
                // 跟盯著的那一處同一個寫法（`watch_of`），不然對不上。
                dir: normalize(&absolute(tables)),
                list: beside(".installed-tables-sha256"),
            }),
        }
    }

    /// 這個路徑現在的樣子就是換版記下的那樣；`old`、`now` 是起點與現在，空的是不在。讀不到紀錄一律不算。
    fn put_there(&self, path: &str, old: Option<&Print>, now: Option<&Print>) -> bool {
        // 步驟表清單不記權限：能不能執行跟起點不一樣的不算。
        let exec_moved = matches!(
            (old, now),
            (Some(Print::File { mode: a, .. }), Some(Print::File { mode: b, .. })) if (a ^ b) & 0o100 != 0
        );
        let path = Path::new(path);
        let plain = matches!(now, Some(Print::File { .. } | Print::Big { .. }));
        if path == self.exe || files::real(&self.exe).is_ok_and(|r| r == path) {
            return plain && self.same_program(path);
        }
        !exec_moved
            && (plain || now.is_none())
            && (self.tables.as_ref()).is_some_and(|t| t.listed_as_is(path, now.is_none()))
    }

    fn same_program(&self, path: &Path) -> bool {
        let (Ok((exe, mode)), Ok((note, _))) = (
            read_regular(path, MAX_READ),
            read_regular(&self.note, MAX_NOTE),
        ) else {
            return false;
        };
        note.split(u8::is_ascii_whitespace).next() == Some(fingerprint(&exe).as_bytes())
            // 內容對、權限被動過的不是換版：不能執行的重起會起不來，多了特權或誰都能改的更不該放過。
            // 不要求跟起點一模一樣：換版時的 umask 不同，同群組能不能寫就會不同。
            && mode & 0o100 != 0
            && mode & 0o7002 == 0
    }
}

impl Tables {
    /// 步驟表資料夾裡的這個檔跟清單一樣：清單有它、內容相同；清單沒有它、現在也不在（這一版拿掉的）。
    /// 看的是「現在就是裝上去的那一版」：換版後有人多放的檔又被刪掉也算。
    fn listed_as_is(&self, path: &Path, gone: bool) -> bool {
        let real = files::real(&self.dir).ok();
        let Some(rel) = (path.strip_prefix(&self.dir).ok())
            .or_else(|| path.strip_prefix(real.as_deref()?).ok())
            .filter(|r| !r.as_os_str().is_empty())
        else {
            return false;
        };
        let Ok((list, _)) = read_regular(&self.list, MAX_LIST) else {
            return false;
        };
        // 空的清單不算：不然刪掉哪個檔都放過。
        if list.is_empty() {
            return false;
        }
        let sha = list.split(|b| *b == b'\n').find_map(|line| {
            let (sha, name) = line.split_at_checked(64)?;
            (name.strip_prefix(b"  ./")? == rel.as_os_str().as_encoded_bytes()).then_some(sha)
        });
        match sha {
            None => gone,
            Some(sha) => {
                !gone
                    && read_regular(path, SMALL).is_ok_and(|(bytes, mode)| {
                        fingerprint(&bytes).as_bytes() == sha && mode & 0o7002 == 0
                    })
            }
        }
    }
}

/// 從這次派工的保護位置挑出要盯的：擋寫、沒人動就不會變、不是登入資料的；再加兩份程式碼裡 git 的設定
/// （AI 那份另加 `.claude/`）。控制程式那份也要看：推送時 git 會讀它的設定，改一行就能推去別處或執行別的程式。
pub fn watch_of(
    places: &[Place],
    home: &Path,
    work: &Path,
    control: Option<&Path>,
    path_env: String,
    installed: Option<Installed>,
) -> Watch {
    let at = |p: &Place| normalize(&home.join(&p.path));
    let mut spots: Vec<Spot> = Vec::new();
    let mut add = |spot: Spot| {
        if !spots.iter().any(|s| s.path == spot.path) {
            spots.push(spot);
        }
    };
    let mut skip: Vec<Skip> = Vec::new();
    for p in places {
        if p.kind == PlaceKind::Key {
            skip.push(Skip {
                path: at(p),
                prefix: p.prefix,
            });
        } else if p.write && p.steady {
            let path = at(p);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let settings = p.kind == PlaceKind::OldTools
                && name.starts_with("settings")
                && name.ends_with(".json");
            skip.extend(p.except.iter().map(|e| Skip {
                path: e.clone(),
                prefix: false,
            }));
            add(Spot {
                path,
                committed_ok: true,
                settings,
            });
        }
    }
    let ai = machine::in_work(work).into_iter().map(|p| own_spot(p.path));
    for spot in ai.chain(control.into_iter().flat_map(git_spots)) {
        add(spot);
    }
    Watch {
        spots,
        skip,
        path_env,
        installed,
    }
}

/// 兩份程式碼裡的一處：AI 在自己的資料夾就能提交，所以提交過也算有變。
fn own_spot(path: PathBuf) -> Spot {
    Spot {
        path,
        committed_ok: false,
        settings: false,
    }
}

/// 控制程式那份裡 git 的設定。
fn git_spots(control: &Path) -> impl Iterator<Item = Spot> {
    (machine::in_work(control).into_iter())
        .filter(|p| !p.path.ends_with(".claude"))
        .map(|p| own_spot(p.path))
}

/// 控制程式那份裡 git 的設定某一刻的樣子。查專案的動作（`engine/program/probe.rs`）自己比跑前跑後：
/// 變了要記成專案「沒過」，不是像別格那樣停下。看哪幾處跟 `watch_of` 同一份。
#[derive(Debug, PartialEq, Eq)]
pub struct GitSettings(BTreeMap<String, Print>);

impl GitSettings {
    pub fn of(control: &Path) -> Result<GitSettings, String> {
        let (mut files, mut count) = (BTreeMap::new(), 0);
        for spot in git_spots(control) {
            look(&spot, &[], &mut count, &mut files)?;
        }
        Ok(GitSettings(files))
    }

    /// 跟 `now` 不一樣的檔（多出來、不見、內容變了都算）。
    pub fn changed(&self, now: &GitSettings) -> Vec<String> {
        let keys: BTreeSet<&String> = self.0.keys().chain(now.0.keys()).collect();
        (keys.into_iter())
            .filter(|k| self.0.get(*k) != now.0.get(*k))
            .map(|k| shown(k, SHOWN_CHARS))
            .collect()
    }
}

/// 一個檔的樣子。不在就不記（`Seen::files` 沒有那一筆）。
/// 種類寫在外層（`{"file":{…}}`），不寫成一欄：那樣解析器要先把整筆存成通用的結構，AI 多塞一欄很大的就會吃光記憶體。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Print {
    File {
        sha: String,
        mode: u32,
    },
    Big {
        ino: u64,
        size: u64,
        mode: u32,
        /// 修改時間與狀態時間（秒、奈秒）。
        times: [i64; 4],
    },
    Link {
        to: String,
    },
    /// 管道、裝置、沒權限讀的。
    Other {
        what: String,
    },
}

/// 照名字找到的程式：路徑，與它（順著捷徑）真的是哪個檔。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Found {
    at: String,
    /// `claude` 是空的：自動升版會換它指到的檔，真正拿來跑的那份另外驗過。
    real: String,
}

/// 看一次的結果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    /// 鍵是絕對路徑。
    files: BTreeMap<String, Print>,
    /// 照控制程式的 `PATH`、照工人自己的 `PATH` 各找到哪一支。
    control_finds: BTreeMap<String, Found>,
    worker_finds: BTreeMap<String, Found>,
}

/// 起點那時，一處在哪個 git 資料夾、哪一顆提交。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Repo {
    /// 那一處真的在哪：之後改指到同一個 git 裡的另一份，不能拿另一份的提交當「提交過」。
    at: PathBuf,
    top: PathBuf,
    head: String,
}

/// 記在磁碟上的起點。
#[derive(Debug, Serialize, Deserialize)]
struct Before {
    format: u32,
    /// 哪一次執行記的（補比過、有變的，換成補比的那一次）。
    run: u64,
    at: Millis,
    watch: Watch,
    /// 記的時候工人自己的 `PATH`：補比用這一份，中間重裝過服務、`PATH` 換了不算檔被改。
    worker_path: String,
    /// 在 git 裡的那幾處（鍵是 `Spot::path`）。
    repos: BTreeMap<String, Repo>,
    seen: Seen,
}

/// 起點檔先只看格式號：不認得時後面的欄位不該拿來猜。
#[derive(Deserialize)]
struct FormatOnly {
    format: u32,
}

/// 結果檔裡只要這一欄：不整份解開，AI 塞很大的內容也不吃記憶體。
#[derive(Deserialize)]
struct ComparedOnly {
    #[serde(default)]
    compared: bool,
}

fn file_name(job: JobId) -> String {
    format!("j{job}-prints.json")
}

/// 起點檔放哪。
pub fn before_path(root: &Path, job: JobId) -> PathBuf {
    root.join(file_name(job))
}

/// 路徑當鍵：不是 UTF-8 的換成跳脫寫法，不同的檔不會變成同一個鍵。
fn key(path: &Path) -> String {
    path.to_str()
        .map_or_else(|| format!("{path:?}"), str::to_string)
}

fn gone(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

/// Claude Code 設定檔拿掉 `MODEL_KEYS` 後的內容（鍵排過序，先後不同不算不一樣）；不是 JSON 物件的照原樣。
fn without_model(bytes: Vec<u8>) -> Vec<u8> {
    let Ok(serde_json::Value::Object(mut map)) = serde_json::from_slice(&bytes) else {
        return bytes;
    };
    for name in MODEL_KEYS {
        map.remove(name);
    }
    serde_json::to_vec(&map).unwrap_or(bytes)
}

fn print_of(at: &Path, settings: bool) -> Option<Print> {
    let other = |e: &std::io::Error| Print::Other {
        what: e.kind().to_string(),
    };
    let m = match std::fs::symlink_metadata(at) {
        Ok(m) => m,
        Err(e) if gone(&e) => return None,
        Err(e) => return Some(other(&e)),
    };
    if m.is_symlink() {
        return Some(match std::fs::read_link(at) {
            Ok(to) => Print::Link { to: key(&to) },
            Err(e) => other(&e),
        });
    }
    if !m.is_file() {
        return Some(Print::Other {
            what: "不是一般的檔".to_string(),
        });
    }
    if m.len() > SMALL {
        return Some(Print::Big {
            ino: m.ino(),
            size: m.len(),
            mode: m.mode() & 0o7777,
            times: [m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec()],
        });
    }
    match read_regular(at, SMALL) {
        Ok((bytes, mode)) => {
            let bytes = if settings {
                without_model(bytes)
            } else {
                bytes
            };
            Some(Print::File {
                sha: fingerprint(&bytes),
                mode,
            })
        }
        Err(e) if gone(&e) => None,
        Err(e) => Some(other(&e)),
    }
}

/// 一處底下的這個檔要不要看（`rel` 是從那一處算起的路徑）。
/// `.git/info/refs`：`git gc` 會寫它，內容是分支清單；git 哪天會照它執行東西時才要看。`.git/modules`（子模組的 git 資料夾）只看設定與 hooks，不看物件。
fn wanted(spot: &Path, rel: &Path) -> bool {
    if spot.ends_with(".git/info") {
        return rel != Path::new("refs");
    }
    if spot.ends_with(".git/modules") {
        let name = rel.file_name().unwrap_or_default();
        return ["config", "config.worktree", "commondir"]
            .iter()
            .any(|n| name == *n)
            || rel.components().any(|c| c.as_os_str() == "hooks");
    }
    true
}

/// 看一處，記進 `files`。位置自己是捷徑時記它指到哪、再看真的那個；資料夾裡的捷徑只記指到哪、不跟。
fn look(
    spot: &Spot,
    skip: &[Skip],
    count: &mut usize,
    files: &mut BTreeMap<String, Print>,
) -> Result<(), String> {
    let top = match std::fs::symlink_metadata(&spot.path) {
        Ok(m) if m.is_symlink() => {
            if let Some(p) = print_of(&spot.path, false) {
                files.insert(key(&spot.path), p);
            }
            match std::fs::canonicalize(&spot.path) {
                Ok(real) => real,
                Err(_) => return Ok(()),
            }
        }
        _ => spot.path.clone(),
    };
    // `.git` 整個只看它是不是資料夾（AI 資料夾還沒有 `.git` 時才有這一處）：寫成一個檔就能讓 git 改去別處讀設定，
    // 底下該看的另外有自己的那幾處。
    let only_kind = spot.path.ends_with(".git");
    let mut todo = vec![PathBuf::new()];
    while let Some(rel) = todo.pop() {
        let (at, plain) = if rel.as_os_str().is_empty() {
            (top.clone(), spot.path.clone())
        } else {
            (top.join(&rel), spot.path.join(&rel))
        };
        if skip.iter().any(|s| {
            files::under(&plain, &s.path, s.prefix) || files::under(&at, &s.path, s.prefix)
        }) {
            continue;
        }
        let is_dir = std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir());
        if !is_dir && !wanted(&spot.path, &rel) {
            continue;
        }
        *count += 1;
        if *count > MAX_SEEN {
            return Err(format!(
                "{} 底下的檔太多，盯著的合計超過 {MAX_SEEN} 個",
                spot.path.display()
            ));
        }
        if !is_dir || only_kind {
            if let Some(p) = print_of(&at, spot.settings) {
                files.entry(key(&at)).or_insert(p);
            }
            continue;
        }
        let entries = match std::fs::read_dir(&at) {
            Ok(entries) => entries,
            Err(e) if gone(&e) => continue,
            Err(e) => {
                let what = e.kind().to_string();
                files.insert(key(&at), Print::Other { what });
                continue;
            }
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            // 使用者自己的資料夾是一個 git 時，每次提交都會動到裡面的 `.git/`；兩份程式碼的 `.git` 另外有自己的那幾處。
            // 什麼時候要看：控制程式會在這些 git 裡跑會執行 hooks 的指令時（現在只讀）。
            let own_git = spot.committed_ok && name == ".git";
            if !own_git && !CACHES.iter().any(|c| name == *c) {
                todo.push(rel.join(name));
            }
        }
    }
    Ok(())
}

/// 照 `path_env` 找 `CALLED` 每一支：第一個可執行的。
fn finds(path_env: &str) -> BTreeMap<String, Found> {
    let runs =
        |f: &PathBuf| std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0);
    let one = |name: &str| {
        let at = std::env::split_paths(path_env)
            .filter(|d| d.is_absolute())
            .map(|d| d.join(name))
            .find(runs)?;
        let real = match name {
            "claude" => String::new(),
            _ => std::fs::canonicalize(&at).map_or_else(|_| String::new(), |r| key(&r)),
        };
        Some(Found { at: key(&at), real })
    };
    CALLED
        .iter()
        .filter_map(|name| Some(((*name).to_string(), one(name)?)))
        .collect()
}

fn see(watch: &Watch, worker_path: &str) -> Result<Seen, String> {
    let mut files = BTreeMap::new();
    let mut count = 0;
    for spot in &watch.spots {
        look(spot, &watch.skip, &mut count, &mut files)?;
    }
    Ok(Seen {
        files,
        control_finds: finds(&watch.path_env),
        worker_finds: finds(worker_path),
    })
}

/// 一處在 git 裡要從哪個資料夾看：位置是資料夾就是它自己，是檔就是它的上一層（順著捷徑找到真的）。
fn git_side(spot: &Path) -> PathBuf {
    let real = files::real(spot).unwrap_or_else(|_| spot.to_path_buf());
    if real.is_dir() {
        real
    } else {
        real.parent().map_or(real.clone(), Path::to_path_buf)
    }
}

/// 記起點時，每一處（`committed_ok` 的）在哪個 git 資料夾、哪一顆；不在 git 裡、還沒有提交的沒有這筆，之後就不算提交過。
fn repos_of(watch: &Watch) -> BTreeMap<String, Repo> {
    let mut asked: BTreeMap<PathBuf, Option<Repo>> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for spot in watch.spots.iter().filter(|s| s.committed_ok) {
        let dir = git_side(&spot.path);
        let repo = asked.entry(dir.clone()).or_insert_with(|| {
            if !dir.is_dir() {
                return None;
            }
            let top = workspace::top_of(&dir).ok()??;
            let head = workspace::head(&dir).ok()?;
            let at = PathBuf::new(); // 每一處不同，放進去時才填
            Some(Repo { at, top, head })
        });
        if let Some(repo) = repo {
            let at = files::real(&spot.path).unwrap_or_else(|_| spot.path.clone());
            let repo = Repo { at, ..repo.clone() };
            out.insert(key(&spot.path), repo);
        }
    }
    out
}

/// 平常的事，不算有變：換版、提交過的（換模型的在 `without_model` 就不看了）。
/// `git_ok`：兩份 `PATH` 找到的 `git` 都沒換過。換過的話問到的可能是假的，提交過那一種不套。
fn excused(
    before: &Before,
    path: &str,
    now: Option<&Print>,
    git_ok: bool,
    asked: &mut BTreeMap<PathBuf, Option<PathBuf>>,
) -> bool {
    let plain = matches!(now, Some(Print::File { .. } | Print::Big { .. }));
    let old = before.seen.files.get(path);
    if (before.watch.installed.as_ref()).is_some_and(|i| i.put_there(path, old, now)) {
        return true;
    }
    git_ok
        && (plain || now.is_none())
        && committed(before, path, now.is_none(), asked).unwrap_or(false)
}

/// 現在的樣子就是使用者 git 裡最新提交的那一份：內容一字不差、可不可以執行也一樣。
/// 檔不見了的：起點那顆提交裡有、現在這顆沒有才算。只看「現在沒有」的話，本來就沒進 git 的檔（被忽略的本機設定）被刪也會放過。
/// `asked`：這次比對問過的資料夾，各在哪個 git（讀不到最新提交的是空的），檔很多時不重問。
fn committed(
    before: &Before,
    path: &str,
    missing: bool,
    asked: &mut BTreeMap<PathBuf, Option<PathBuf>>,
) -> Result<bool, String> {
    let at = Path::new(path);
    for spot in before.watch.spots.iter().filter(|s| s.committed_ok) {
        let real = files::real(&spot.path).unwrap_or_else(|_| spot.path.clone());
        // 上層資料夾是捷徑時，記的是字面路徑、git 認的是真的路徑：換成真的。
        let at = match at.strip_prefix(&spot.path) {
            Ok(rest) if rest.as_os_str().is_empty() => real.clone(),
            Ok(rest) => real.join(rest),
            Err(_) if at.starts_with(&real) => at.to_path_buf(),
            Err(_) => continue,
        };
        let Some(repo) = before.repos.get(&key(&spot.path)) else {
            continue;
        };
        if repo.at != real {
            continue;
        }
        let dir = git_side(&spot.path);
        // 換掉檔之後在上層另開一個 git 再提交的不算。
        // `file_at` 對「讀不到這顆提交」也回沒有，所以一起確認讀得到最新提交。
        let top = asked.entry(dir.clone()).or_insert_with(|| {
            workspace::head(&dir).ok()?;
            workspace::top_of(&dir).ok()?
        });
        if top.as_ref() != Some(&repo.top) {
            continue;
        }
        let Some(rel) = at.strip_prefix(&dir).ok().and_then(Path::to_str) else {
            continue;
        };
        let rel = format!("./{rel}");
        let latest = workspace::file_at(&dir, "HEAD", &rel)?;
        if missing {
            return Ok(latest.is_none() && workspace::file_at(&dir, &repo.head, &rel)?.is_some());
        }
        let Some(latest) = latest else {
            return Ok(false);
        };
        let max = if spot.settings {
            SMALL.max(latest.len() as u64)
        } else {
            latest.len() as u64
        };
        let (bytes, mode) = read_regular(&at, max).map_err(|e| e.to_string())?;
        let same = if spot.settings {
            without_model(bytes) == without_model(latest)
        } else {
            bytes == latest
        };
        return Ok(same && workspace::exec_at(&dir, "HEAD", &rel)? == Some(mode & 0o100 != 0));
    }
    Ok(false)
}

/// 起點與現在差在哪，每處一句；沒變是空的。
fn differences(before: &Before, now: &Seen) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let was = &before.seen;
    let sides = [
        (&was.control_finds, &now.control_finds),
        (&was.worker_finds, &now.worker_finds),
    ];
    for name in CALLED {
        for (old, new) in sides {
            if let Some(line) = find_line(name, old.get(name), new.get(name))
                && !out.contains(&line)
            {
                out.push(line);
            }
        }
    }
    let git_ok = sides
        .iter()
        .all(|(old, new)| old.get("git") == new.get("git"));
    let mut asked = BTreeMap::new();
    let keys: BTreeSet<&String> = was.files.keys().chain(now.files.keys()).collect();
    for path in keys {
        let (old, new) = (was.files.get(path), now.files.get(path));
        let ask = |asked: &mut _| excused(before, path, new, git_ok, asked);
        if old == new || (out.len() < ENOUGH && ask(&mut asked)) {
            continue;
        }
        let how = match (old, new) {
            (None, _) => "多出來的",
            (_, None) => "不見了",
            (_, Some(Print::Other { .. })) => "看不出來",
            (Some(Print::File { sha: a, .. }), Some(Print::File { sha: b, .. })) if a == b => {
                "權限變了"
            }
            (_, Some(Print::Link { .. })) => "變成捷徑或捷徑換了",
            _ => "內容變了",
        };
        out.push(changed_line(path, &format!("{how}）")));
    }
    out
}

/// 有變的一個檔寫成一句：路徑，括號裡是 `how`（自己帶右括號；空的拿來認是哪個檔）。
fn changed_line(path: &str, how: &str) -> String {
    format!("{}（{how}", shown(path, SHOWN_CHARS - 12))
}

/// 找到的程式換了：寫現在會先找到哪支、原本是哪支。
fn find_line(name: &str, old: Option<&Found>, new: Option<&Found>) -> Option<String> {
    const EACH: usize = (SHOWN_CHARS - 40) / 2;
    if old == new {
        return None;
    }
    let short = |p: &str| shown(p, EACH);
    Some(match (old, new) {
        (Some(o), Some(n)) if o.at == n.at => format!(
            "{}（現在指到 {}）",
            short(&n.at),
            if n.real.is_empty() {
                "看不出來的地方".to_string()
            } else {
                short(&n.real)
            }
        ),
        (Some(o), Some(n)) => format!(
            "{}（現在找 {name} 會先找到這支，原本是 {}）",
            short(&n.at),
            short(&o.at)
        ),
        (None, Some(n)) => format!("{}（現在找 {name} 會找到這支，原本沒有）", short(&n.at)),
        (Some(o), None) => format!("{}（不見了，現在找不到 {name}）", short(&o.at)),
        (None, None) => return None,
    })
}

/// 路徑給人看的樣子：檔名是 AI 取得的，遮掉像金鑰的字、控制字元與改變文字方向的字換成空白；太長留後面（檔名在後面）。
fn shown(path: &str, max: usize) -> String {
    let odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let clean: String = path.chars().map(|c| if odd(c) { ' ' } else { c }).collect();
    let chars: Vec<char> = mask(&clean).chars().collect();
    if chars.len() <= max {
        return chars.into_iter().collect();
    }
    let tail = &chars[chars.len() - (max - 1)..];
    std::iter::once('…').chain(tail.iter().copied()).collect()
}

/// 停下：給人看的原因，與頁頂那一行（還沒有東西被改的時候是空的，不亮）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    pub reason: String,
    pub alert: Option<String>,
}

/// 停下的原因接上這一格原本就沒過的原因：不蓋掉。
pub fn joined(why: &str, was: &str) -> String {
    if was.is_empty() || was == why {
        why.to_string()
    } else {
        format!("{why}\n另外，這一格本來就沒過：{was}")
    }
}

/// 哪一種格子：停下的原因怎麼說。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// 叫 AI 做的格子。
    Ai,
    /// 跑檢查（AI 寫的測試）的格子。
    Checks,
}

#[derive(Debug, Default)]
struct State {
    /// 記過起點了。
    taken: bool,
    /// AI 最後一次起來之後比過了沒，與比的結果。
    answer: Option<Result<(), Stop>>,
}

/// 一次執行管自己的起點。派工單沒有 `watch` 時每個動作都是空的。
#[derive(Debug)]
pub struct Keeper {
    root: PathBuf,
    job: JobId,
    run: u64,
    who: Who,
    watch: Option<Watch>,
    /// 每次跑之前都會先整理的檔：控制程式那份的 git 設定。只有跑專案測試的格子有，這幾個檔按重試不等於接受。
    tidied: Vec<PathBuf>,
    state: RefCell<State>,
}

impl Keeper {
    /// `root` 是放執行資料夾的地方（這件工作每次執行共用）。
    pub fn new(root: &Path, job: JobId, run: u64, who: Who, watch: Option<&Watch>) -> Keeper {
        Keeper {
            root: root.to_path_buf(),
            job,
            run,
            who,
            watch: watch.cloned(),
            tidied: Vec::new(),
            state: RefCell::default(),
        }
    }

    /// 跑專案測試的那幾格（派工單的執行資料夾、`watch`）。`mine` 是假：不歸叫的人比，或沒有執行資料夾，都什麼都不比。
    pub fn of(order: &program_message::ProgramOrder, mine: bool) -> Keeper {
        let Some(dir) = order.dir.as_deref().filter(|_| mine) else {
            return Keeper::idle();
        };
        let abs = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        let root = abs.parent().unwrap_or(&abs);
        let control = order.workspace.as_ref().map(|w| &w.control);
        Keeper {
            tidied: (control.into_iter())
                .flat_map(|c| own_config::tidied_files(c))
                .collect(),
            ..Keeper::new(
                root,
                order.job,
                order.run,
                Who::Checks,
                order.watch.as_ref(),
            )
        }
    }

    /// 什麼都不比（派工單讀不懂時）。
    pub fn idle() -> Keeper {
        Keeper::new(Path::new(""), 0, 0, Who::Ai, None)
    }

    /// 上一次記了起點、卻沒比到就沒了（被砍、逾時、移出本週）：先拿那個起點跟現在比。要在還原 AI 那份之前叫：
    /// 還原會把 `.claude/` 裡多的檔清掉，就比不到了。
    pub fn leftover(&self) -> Result<(), Stop> {
        let Some(watch) = &self.watch else {
            return Ok(());
        };
        let mut before = match self.read_before() {
            Ok(None) => return Ok(()),
            Ok(Some(b)) if self.was_compared(b.run) => return Ok(()),
            Ok(Some(b)) => b,
            Err(e) => {
                // 換成這次的：這次的結果會寫「比過了」，按再試就不會一直停在同一個壞掉的檔。
                let blank = self.before(watch, Seen::default(), BTreeMap::new());
                let why = format!("上一次開始前記的起點讀不懂（{e}）");
                return self.stopped(&blank, self.cannot(&why));
            }
        };
        let now = see(&before.watch, &before.worker_path);
        let since = format!(
            "從 {} 那次開始到現在之間",
            taipei::clock(now_ms(), before.at)
        );
        let stop = match now {
            Err(why) => self.cannot(&why),
            Ok(now) => match self.compare(&since, &before, &now) {
                None => {
                    // 刪不掉沒關係：記新起點時會蓋掉。
                    let _ = std::fs::remove_file(before_path(&self.root, self.job));
                    return Ok(());
                }
                Some(stop) => stop,
            },
        };
        before.run = self.run;
        self.stopped(&before, stop)
    }

    /// 補比有變：先把起點檔換成這次的編號、再回停下。這次的結果會寫「比過了」，之後按再試不重報；
    /// 換完編號、寫結果之前又被砍，下一次照樣比得到。
    fn stopped(&self, before: &Before, stop: Stop) -> Result<(), Stop> {
        let mut state = self.state.borrow_mut();
        state.taken = true;
        state.answer = Some(Err(stop.clone()));
        if let Err(e) = self.save(before) {
            eprintln!("盯著的檔的起點寫不進去：{e}");
        }
        Err(stop)
    }

    /// 記起點。記不下來就不起 AI（起了也比不出來）；這時還沒有東西被改，不亮頁頂。
    pub fn take(&self) -> Result<(), Stop> {
        let Some(watch) = &self.watch else {
            return Ok(());
        };
        let stop = |why: String| Stop {
            reason: format!("這一格開始前，盯著的檔記不下來，先不往下做：{why}"),
            alert: None,
        };
        let seen = see(watch, &worker_path()).map_err(stop)?;
        let before = self.before(watch, seen, repos_of(watch));
        self.save(&before)
            .map_err(|e| stop(format!("起點寫不進 {}：{e}", self.root.display())))?;
        *self.state.borrow_mut() = State {
            taken: true,
            answer: None,
        };
        Ok(())
    }

    /// 只比 `f` 那一段（合併那格）：記起點 → `f` → 比 → 沒變就刪掉起點檔。裡層的 `Err` 是有變，要停下。
    /// `f` 回錯（被砍）不比、起點留著，下一次 `leftover` 補比。沒變不刪的話，那格之後自己併主分支會換掉 AI 那份的
    /// `.claude/`，下一次補比會誤報。
    pub fn around<T>(
        &self,
        f: impl FnOnce() -> Result<T, String>,
    ) -> Result<Result<T, Stop>, String> {
        if let Err(stop) = self.take() {
            return Ok(Err(stop));
        }
        let out = f()?;
        if let Err(stop) = self.check() {
            return Ok(Err(stop));
        }
        if self.watch.is_some() {
            workspace::remove_tree(&before_path(&self.root, self.job))?;
        }
        Ok(Ok(out))
    }

    /// 又起了一次 AI（補正那一輪）：前面比過的不算數，結束後要再比。
    pub fn started(&self) {
        self.state.borrow_mut().answer = None;
    }

    /// 記過起點、還沒比才比；比過回上次的答案。
    pub fn check(&self) -> Result<(), Stop> {
        let (taken, answer) = {
            let s = self.state.borrow();
            (s.taken, s.answer.clone())
        };
        if !taken {
            return Ok(());
        }
        if let Some(answer) = answer {
            return answer;
        }
        let answer = match self.read_before() {
            Ok(Some(b)) if b.run == self.run => match see(&b.watch, &b.worker_path) {
                Ok(now) => self.compare("這一格跑的時候", &b, &now).map_or(Ok(()), Err),
                Err(why) => Err(self.cannot(&why)),
            },
            Ok(Some(_)) => Err(self.cannot("這一格開始前記的起點被換成別次的")),
            Ok(None) => Err(self.cannot("這一格開始前記的起點不見了")),
            Err(e) => Err(self.cannot(&format!("這一格開始前記的起點讀不懂（{e}）"))),
        };
        self.state.borrow_mut().answer = Some(answer.clone());
        answer
    }

    /// 讀起點檔。AI 改得到它：不等管道、不跟捷徑、不讀沒底的。
    fn read_before(&self) -> Result<Option<Before>, String> {
        let bytes = match read_regular(&before_path(&self.root, self.job), MAX_BEFORE) {
            Ok((bytes, _)) => bytes,
            Err(e) if gone(&e) => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        // 原因會印在頁頂，只寫固定的字：解析器的句子會引用檔裡的值，AI 改得到這個檔。
        // 不先解成通用的結構：那樣記憶體會到檔案的近百倍。
        let text = String::from_utf8(bytes).map_err(|_| "不是 UTF-8 文字")?;
        let head: FormatOnly = serde_json::from_str(&text).map_err(|_| "不是認得的 JSON")?;
        if head.format != FORMAT {
            return Err(format!("格式號 {} 不認得", head.format));
        }
        let before = serde_json::from_str(&text).map_err(|_| "欄位不對")?;
        Ok(Some(before))
    }

    /// 寫起點檔。同名的暫存檔、被換成資料夾的起點檔先拿掉：前者是管道會一直等，後者蓋不過去、每次再試都停。
    fn save(&self, before: &Before) -> Result<(), String> {
        let name = file_name(self.job);
        let at = before_path(&self.root, self.job);
        workspace::remove_tree(&self.root.join(format!(".{name}.tmp")))?;
        if std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir()) {
            workspace::remove_tree(&at)?;
        }
        write_json(&self.root, &name, before).map_err(|e| e.to_string())
    }

    /// 比，並印一行看了幾處幾個檔（進系統紀錄）：哪天清單挑到 0 處，從這行看得出來。
    fn compare(&self, when: &str, before: &Before, now: &Seen) -> Option<Stop> {
        let all = differences(before, now);
        eprintln!(
            "盯著 {} 處、{} 個檔，變了 {} 處",
            before.watch.spots.len(),
            now.files.len(),
            all.len()
        );
        self.changed(when, &all)
    }

    /// 比過了沒：寫進結果檔，下一次的 `leftover` 靠它決定要不要補比。
    pub fn compared(&self) -> bool {
        self.state.borrow().answer.is_some()
    }

    /// 那次執行的結果寫了「比過了」沒。結果不在、讀不懂都算沒比過。
    fn was_compared(&self, run: u64) -> bool {
        let dir = run_dir(&self.root, self.job, run);
        // 結果檔 AI 也改得到：不等管道、不讀沒底的；只要「比過了」那一欄。
        [RESULT_FILE, program_message::RESULT_FILE]
            .iter()
            .any(|name| {
                read_regular(&dir.join(name), RUN_FILE_MAX)
                    .ok()
                    .and_then(|(b, _)| serde_json::from_slice::<ComparedOnly>(&b).ok())
                    .is_some_and(|f| f.compared)
            })
    }

    fn before(&self, watch: &Watch, seen: Seen, repos: BTreeMap<String, Repo>) -> Before {
        Before {
            format: FORMAT,
            run: self.run,
            at: now_ms(),
            watch: watch.clone(),
            worker_path: worker_path(),
            repos,
            seen,
        }
    }

    fn held(&self) -> &'static str {
        match self.who {
            Who::Ai => "改動先不收",
            Who::Checks => "檢查結果先不算",
        }
    }

    fn cannot(&self, why: &str) -> Stop {
        Stop {
            reason: format!(
                "盯著的檔比不出有沒有被改，當成有變，{}：{why}。先看是不是你改的，處理好再{AGAIN}。",
                self.held()
            ),
            alert: Some(format!(
                "第 {} 件工作做到一半，盯著的檔比不出有沒有被改：{why}",
                self.job
            )),
        }
    }

    /// 有變的那幾處寫成一段；沒變回空的。
    fn changed(&self, when: &str, all: &[String]) -> Option<Stop> {
        if all.is_empty() {
            return None;
        }
        let first = &all[..all.len().min(SHOWN)];
        let more = all.len() - first.len();
        let rest = |lead: &str| match more {
            0 => String::new(),
            n => format!("{lead}另有 {n} 處"),
        };
        let (n, held) = (all.len(), self.held());
        let list: String = first.iter().map(|l| format!("\n- {l}")).collect();
        let tidied = |line: &String| {
            (self.tidied.iter()).any(|p| line.starts_with(&changed_line(&key(p), "")))
        };
        let accept = "就是接受現在的樣子，之後不再報；不是你改的，先改回來或刪掉再按。";
        // git 設定每次跑之前都先整理好，按重試不等於接受：檢查每次都改它的話，每次都停。
        let config = "會再檢查一次。控制程式那份的 git 設定每次檢查之前都會先整理好：每次都停在這裡的話，\
             把檢查裡改 git 設定的那一步關掉。";
        let next = match all.iter().filter(|l| tidied(l)).count() {
            0 => format!("{AGAIN}{accept}"),
            some if some == n => format!("{AGAIN}{config}"),
            _ => format!("{AGAIN}{config}別的檔，按了{accept}"),
        };
        Some(Stop {
            reason: format!(
                "{when}，{CHANGED} {n} 處，{held}：{list}{}\n可能是 AI 改的，也可能是你或別的程式。\
                 {next}",
                rest("\n- ")
            ),
            alert: Some(format!(
                "第 {} 件工作做到一半，盯著的檔被改了：{}{}",
                self.job,
                first.join("、"),
                rest("，")
            )),
        })
    }
}

/// 工人（背景程式）自己環境裡的 `PATH`。
fn worker_path() -> String {
    std::env::var_os("PATH").map_or_else(String::new, |p| p.to_string_lossy().into_owned())
}
