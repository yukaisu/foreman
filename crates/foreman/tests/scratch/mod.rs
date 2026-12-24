//! 測試暫存資料夾的唯一入口：在暫存區（見 `base`：有設 TMPDIR 就是 TMPDIR 指的地方，沒設就是記憶體裡的 `/dev/shm`）底下建
//! `<開頭>-<程序編號>-<名字>`，測試過了就刪，沒過留著給查。
//!
//! 為什麼沒設 TMPDIR 時放記憶體：控制程式與工人每寫一筆重要的都要等磁碟確認寫進去了（fsync）。好幾支測試
//! 一起放在磁碟上時，大家的確認在同一顆磁碟排隊，本機整套同時跑兩份時一次確認最久等到 10 秒，
//! 一輪巡查、起工人、收工人都跟著慢，「幾秒內要等到」的測試就紅（12-18 量的：兩份整套同時跑，
//! 放磁碟紅 6 個檔、放記憶體 0 個）。放記憶體時確認幾乎不花時間，程式被砍的情況照樣測得到
//! （程式被砍時已經交給作業系統的資料還在，跟放磁碟一樣）；測不到的是停電，本來也測不到。
//! 要測「磁碟慢」的那幾支自己模擬（`fixtures/slow-disk`），不靠當下機器上別人寫不寫磁碟。
//!
//! 怎麼分過與沒過：建好的路徑記在「目前這支測試的執行緒」的清單上；panic 時（Rust 測試出錯就是 panic）
//! 由這裡裝的 panic hook 在清單上記一筆「出過錯」，並印出每個路徑「留著給查：…」（落在那支測試的失敗段落）。
//! 測試跑完、執行緒結束時清單收尾：沒出過錯就把資料夾全刪，出過就不動。
//! 例外：叫過 `keep` 的那個從清單拿掉，過了也留著，交給下面的殘留清理收（別支測試還要經過它裡面的路徑時用）。
//!
//! 測試程式被整支砍掉時（指令逾時、Ctrl-C、kill）收尾不會跑，所以每支測試程式第一次建資料夾時，
//! 另外掃一遍暫存區（這次的 `base`、`/tmp`、`/dev/shm`），刪掉「建它的程式已經不在、資料夾本身一小時沒動」的殘留。
//!
//! 邊界：用回傳 `Err` 表示失敗的測試會被當成過（現在沒有這種測試）；`#[should_panic]` 的測試算出過錯、
//! 資料夾留著，一小時後由殘留清理收。測試要在 `tests/` 底下用系統暫存區建資料夾，一律經 `make`，
//! 由 `tests/scratch_only_place.rs` 擋。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, SystemTime};

/// 殘留清理認得的名字開頭（正本）。`foreman-run-kill` 是舊寫法留下的，只為了清舊殘留，`make` 不收。
pub const PREFIXES: &[&str] = &[
    "foreman-store",
    "foreman-worker",
    "foreman-ws",
    "foreman-name",
    "foreman-service",
    "foreman-run-kill",
];

/// `make` 收的開頭：`PREFIXES` 去掉只為清舊殘留的那個。
pub const MAKE_PREFIXES: &[&str] = &[
    "foreman-store",
    "foreman-worker",
    "foreman-ws",
    "foreman-name",
    "foreman-service",
];

/// 建它的程式已不在之後，資料夾要多久沒動才清（剛失敗的人有這麼久回頭查）。
pub const KEEP: Duration = Duration::from_secs(60 * 60);

/// 這支測試執行緒建過的資料夾，與它出過錯沒有。
struct Made {
    panicked: Cell<bool>,
    dirs: RefCell<Vec<PathBuf>>,
}

impl Drop for Made {
    fn drop(&mut self) {
        if self.panicked.get() {
            return;
        }
        for dir in self.dirs.get_mut().drain(..) {
            // 刪不掉（例如子程式還在寫）就留給殘留清理收。
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

thread_local! {
    static MADE: Made = const {
        Made { panicked: Cell::new(false), dirs: RefCell::new(Vec::new()) }
    };
}

static START: Once = Once::new();

/// 這支測試自己的空資料夾 `<暫存區>/<prefix>-<程序編號>-<name>`（建之前先清空）。
/// 測試過了就刪，沒過留著並在失敗訊息裡印路徑。要在測試本身的執行緒叫。
pub fn make(prefix: &str, name: &str) -> PathBuf {
    assert!(
        MAKE_PREFIXES.contains(&prefix),
        "暫存資料夾的開頭 {prefix} 不在 scratch::MAKE_PREFIXES 裡"
    );
    START.call_once(|| {
        install_hook();
        let now = SystemTime::now();
        for root in roots() {
            sweep(&root, now);
        }
    });
    let thread = std::thread::current();
    match thread.name() {
        Some(n) if n != "main" => {}
        _ => panic!(
            "要在測試本身的執行緒建暫存資料夾（這個執行緒結束時才知道要不要刪），現在在 {:?}",
            thread.name()
        ),
    }
    let dir = base().join(format!("{prefix}-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    MADE.with(|m| m.dirs.borrow_mut().push(dir.clone()));
    dir
}

/// 這支測試過了也不刪 `dir`（`make` 建的那個），交給殘留清理：建它的程式結束、一小時沒動之後才收。
/// 給別支測試還要經過它裡面的路徑的情況用（例：真 AI 測試共用的版本紀錄，記的是經過這裡的路徑）。
pub fn keep(dir: &Path) {
    MADE.with(|m| m.dirs.borrow_mut().retain(|d| d != dir));
}

/// 接在原本的 panic hook 前面：記「出過錯」、印留下的路徑，再照原本的印訊息。
fn install_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // 執行緒收尾時清單可能已拆掉：用 try_with，用 with 會讓整支程式中止。
        // （這條沒有測試守：要在 thread-local 拆掉之後才 panic，測試裡造不出來。）
        let _ = MADE.try_with(|m| {
            m.panicked.set(true);
            if let Ok(dirs) = m.dirs.try_borrow() {
                for dir in dirs.iter() {
                    eprintln!("留著給查：{}", dir.display());
                }
            }
        });
        previous(info);
    }));
}

/// `make` 建資料夾的地方：有設 TMPDIR（不是空字串）就照它；沒設時有 `/dev/shm` 就放那裡（記憶體，原因見檔頭）；
/// 都沒有才用系統預設（`/tmp`）。
pub fn base() -> PathBuf {
    if std::env::var_os("TMPDIR").is_some_and(|v| !v.is_empty()) {
        return std::env::temp_dir();
    }
    let shm = PathBuf::from("/dev/shm");
    if shm.is_dir() {
        return shm;
    }
    std::env::temp_dir()
}

/// 殘留清理要掃的暫存區：這次的 `base`、`/tmp`、`/dev/shm`；去掉結尾斜線後同一處只留一次，不存在的略過。
pub fn roots() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for p in [base(), PathBuf::from("/tmp"), PathBuf::from("/dev/shm")] {
        let p: PathBuf = p.components().collect();
        if p.is_dir() && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// 名字是 `<PREFIXES 之一>-<數字>` 或 `<PREFIXES 之一>-<數字>-…` 時，回那個數字（建它的程序編號）。
pub fn owner_pid(name: &str) -> Option<u32> {
    PREFIXES.iter().find_map(|prefix| {
        let rest = name.strip_prefix(prefix)?.strip_prefix('-')?;
        let digits = rest.split('-').next()?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        digits.parse().ok()
    })
}

/// 程序還在不在（看 `/proc/<pid>`）。
pub fn alive(pid: u32) -> bool {
    Path::new("/proc").join(pid.to_string()).exists()
}

/// 在一段文字裡找 `/foreman-worker-<數字>-`，回那個數字（收孤兒服務時從服務的啟動指令認出起它的測試程式）。
pub fn owner_in(text: &str) -> Option<u32> {
    const MARK: &str = "/foreman-worker-";
    text.match_indices(MARK).find_map(|(at, _)| {
        let rest = &text[at + MARK.len()..];
        let (digits, _) = rest.split_once('-')?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        digits.parse().ok()
    })
}

/// 刪掉 `root` 底下一層「認得的開頭＋程序編號、那個程序已不在、資料夾本身 `KEEP` 內沒動」的資料夾。
/// 只看資料夾本身的修改時間：建它的程式已不在，裡面還在寫的只可能是它留下的孤兒子程式，刪掉可接受。
/// 錯誤一律不管（別的測試程式可能同時在清）。
pub fn sweep(root: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(owner_pid) else {
            continue;
        };
        if alive(pid) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        match now.duration_since(modified) {
            Ok(age) if age >= KEEP => {}
            _ => continue,
        }
        let _ = std::fs::remove_dir_all(entry.path());
    }
}

/// 測試叫自己的執行檔時要帶的完整名字：併在 `all` 裡時前面有檔名那段，自己一支時沒有。`module` 傳 `module_path!()`。
pub fn test_name(module: &str, test: &str) -> String {
    module
        .split_once("::")
        .map_or_else(|| test.to_string(), |(_, file)| format!("{file}::{test}"))
}
