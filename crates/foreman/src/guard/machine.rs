//! 受保護的位置裡，要看這台機器與這件工作才算得出來的那些：控制程式開場算一次（`of_machine`，放 `Config::own_places`），
//! 每次派工再接上 AI 資料夾裡的那幾樣（`for_run`）。只有這台機器才有的本機工具不在這裡（寫在本機設定檔）。
//!
//! 位置換了會自己跟上，所以不寫死路徑。少算到一處（找不到原始碼、`gh` 不在 PATH）不擋控制程式開場。

use super::files::{covers, real};
use super::{Context, Place, PlaceKind, normalize, places};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// 算位置要的東西。相對路徑照控制程式的工作資料夾算。
#[derive(Debug, Clone, Default)]
pub struct Machine {
    pub home: PathBuf,
    pub db: PathBuf,
    /// 控制程式自己的執行檔。
    pub exe: PathBuf,
    pub tables: PathBuf,
    pub ledger: Option<PathBuf>,
    /// 放備份的資料夾（`--backups`）。
    pub backups: Option<PathBuf>,
    /// 派工單給 AI 與程式格子的那份 PATH（`--ai-path-prepend` 已經排在最前面），不是控制程式自己的。
    pub path_env: String,
    pub gitleaks: Option<PathBuf>,
    /// Claude Code 的設定資料夾（`worker/editor.rs` 的 `config_dir`）。
    pub claude_dir: PathBuf,
    /// `XDG_CONFIG_HOME`、`XDG_DATA_HOME`，有設才給。
    pub config_home: Option<PathBuf>,
    pub data_home: Option<PathBuf>,
}

/// 控制程式照名字找的四支程式。這裡只拿名字找檔在哪，不執行。
const TOOLS: [&str; 4] = ["claude", "gitleaks", "gh", "git"];

/// 控制程式自己、它會叫的工具、Claude 的登入與設定。
pub fn of_machine(m: &Machine) -> Vec<Place> {
    use PlaceKind::{Control, OldTools, Tool};
    let mut all = List(Vec::new());
    all.write(&m.exe, "控制程式的執行檔", Control, true);
    // 名字以資料檔開頭的全部算：旁邊的 `-repos`、`-runs`、`-wal`、`.sock` 與之後新加的，不另列字尾。
    all.add(Place {
        prefix: true,
        ..Place::write_only(absolute(&m.db), "控制程式的資料檔", Control, false)
    });
    // 上面那筆只擋寫；收訊網址等於密碼，連讀都不准。
    let webhook = crate::notify::chat::webhook_path(&absolute(&m.db));
    places::chat_webhook(&webhook).for_each(|p| all.add(p));
    // 最上面那筆包進去了，但那筆不比內容；這份要比：寫程式繞過去改的，那一格做完會停下。
    let known = crate::access::known_path(&absolute(&m.db));
    all.write(&known, "你認得的登入鑰匙名單", Control, true);
    // 控制程式那份程式碼（`workspace::Places::repos`）上面那筆已經包進去；另列一筆是給帶變數的路徑對名字用：
    // `$X-repos/j1` 對得上這個全名，對不上「以 `foreman.db` 開頭」。
    let mut repos = absolute(&m.db).into_os_string();
    repos.push("-repos");
    all.write(Path::new(&repos), "控制程式那份程式碼", Control, false);
    if let Some(ledger) = &m.ledger {
        all.write(ledger, "控制程式的流水帳", Control, false);
    }
    if let Some(backups) = &m.backups {
        all.add(Place {
            literal: true,
            ..Place::write_only(absolute(backups), "控制程式的備份", Control, false)
        });
    }
    all.write(&m.tables, "步驟表", Control, true);
    let tables = absolute(&m.tables);
    if let Some(source) = tables.ancestors().find(|p| p.join(".git").exists()) {
        all.write(source, "控制程式的原始碼", Control, false);
    }
    if let Some(dir) = &m.config_home {
        all.write(&dir.join("systemd"), places::SERVICES, Control, true);
        all.write(&dir.join("environment.d"), places::SERVICES, Control, true);
        all.add(Place::secret(dir.join("gh"), places::GITHUB_LOGIN));
        all.add(Place::secret(
            dir.join("git/credentials"),
            places::GIT_PASSWORDS,
        ));
        all.write(&dir.join("git"), places::GIT_SETTINGS, Tool, true);
    }
    if let Some(dir) = &m.data_home {
        all.write(&dir.join("foreman"), places::CONTROL_DIR, Control, false);
        all.write(
            &dir.join("foreman-stage"),
            places::STAGE_DIR,
            Control,
            false,
        );
        all.write(&dir.join("systemd"), places::SERVICES, Control, true);
    }

    let dirs: Vec<PathBuf> = std::env::split_paths(&m.path_env)
        .filter(|d| d.is_absolute())
        .collect();
    for dir in dirs.iter().filter(|d| may_write(d)) {
        all.write(dir, "控制程式找程式的資料夾", Tool, false);
    }
    let found = TOOLS.iter().filter_map(|name| {
        let file = dirs.iter().map(|d| d.join(name)).find(|f| f.is_file())?;
        Some((file, *name != "claude")) // `claude` 會自動升版，內容本來就會變
    });
    for (file, steady) in found.chain(m.gitleaks.iter().map(|g| (absolute(g), true))) {
        let Ok(file) = file.canonicalize() else {
            continue;
        };
        if may_write(&file) {
            all.write(&file, "控制程式會叫的程式", Tool, steady);
        }
        if let Some(dir) = file.parent().filter(|d| may_write(d)) {
            all.write(dir, "控制程式會叫的程式所在的資料夾", Tool, false);
        }
    }

    // 登入檔旁邊有它自己存的副本（`.claude.json.tmp.*`、`.bak-*`），所以看名字開頭。
    let login = |file: &Path| Place {
        prefix: true,
        ..Place::secret(absolute(file), "Claude 登入資料")
    };
    all.add(login(&m.home.join(".claude.json")));
    // 設定資料夾換了位置，家目錄預設的那個照樣有真的登入檔。
    for dir in [&m.claude_dir, &m.home.join(".claude")] {
        all.add(login(&dir.join(".credentials.json")));
        all.add(login(&dir.join(".claude.json")));
        all.add(Place::secret(
            absolute(&dir.join("backups")),
            "Claude 登入資料的備份",
        ));
        for name in ["settings.json", "settings.local.json"] {
            all.write(&dir.join(name), "Claude 的設定檔", OldTools, true);
        }
        // 派工時直接從這裡讀「怎樣算做好」（`worker/handbook.rs`）：改了它等於改掉下一個審查 AI 的標準。
        // 不比前後：使用者本來就會在 AI 做事時改手冊，比的話那一格會被停下。
        all.write(
            &dir.join("skills"),
            "手冊（AI 照它做事、審查）",
            OldTools,
            false,
        );
    }
    all.0
}

/// AI 資料夾裡會改變 Claude Code 與 git 行為的那幾樣：只擋寫。
/// `.git/commondir`：git 會改去它指的資料夾讀設定與 hooks，寫這一個檔就能讓 `git status` 執行別的程式（2026-12-22 實測）。
/// 不列 `.git/index`：`git status` 會順手改它。
pub fn in_work(work: &Path) -> Vec<Place> {
    let git = [
        ".git/config",
        ".git/config.worktree",
        ".git/commondir",
        ".git/hooks",
        ".git/info",
        ".git/modules",
    ];
    // `.git` 不是資料夾（還沒有、或本來就是檔）時整個不准寫：寫成一個檔就能讓 git 改去別處讀設定。
    let none = (!work.join(".git").is_dir()).then_some(".git");
    [(".claude", "AI 資料夾裡 Claude 的設定")]
        .into_iter()
        .chain((git.into_iter().chain(none)).map(|path| (path, "AI 資料夾裡 git 的設定")))
        .map(|(path, why)| Place::write_only(work.join(path), why, PlaceKind::AiSettings, false))
        .collect()
}

/// 一次派工的整份清單：預設的、開場算好的 `own`、AI 資料夾裡那幾樣。包住 AI 資料夾的那幾處
/// 把它放出來（`spare_work`；它就在資料檔旁邊）。讀帳號那份沒有 `work`。
pub fn for_run(home: &Path, own: &[Place], work: Option<&Path>) -> Vec<Place> {
    let mut all = places::defaults();
    all.extend(own.iter().cloned());
    // 本機清單也寫了放備份的資料夾時（給測試環境那支看的），那一筆一樣不去看真的在哪。
    let literal: Vec<PathBuf> = (all.iter().filter(|p| p.literal))
        .map(|p| normalize(&p.path))
        .collect();
    for place in &mut all {
        place.literal = literal.contains(&normalize(&place.path));
    }
    let moved: Vec<Place> = all.iter().flat_map(|p| moved_away(home, p)).collect();
    all.extend(moved);
    let Some(work) = work else {
        return all;
    };
    spare_work(home, &mut all, work);
    all.extend(in_work(&absolute(work)));
    all
}

/// 包住 AI 資料夾 `work` 的那幾處把它列進 `except`，不然 AI 一個檔都寫不了。現在就寫死字面與真的位置兩筆，
/// 理由見 `files::place_hit`。AI 的資料夾本身已經是捷徑就不填：那一格什麼都寫不了，會停下讓人看到。
pub fn spare_work(home: &Path, places: &mut [Place], work: &Path) {
    let work = absolute(work);
    let is_link = std::fs::symlink_metadata(&work).is_ok_and(|m| m.file_type().is_symlink());
    if let Ok(there) = real(&work)
        && !is_link
    {
        let mut spots = vec![work.clone()];
        if there != work {
            spots.push(there);
        }
        let ctx = Context {
            home: home.to_path_buf(),
            places: Vec::new(),
        };
        for place in places {
            if covers(&ctx, place, &spots) {
                place.except.clone_from(&spots);
            }
        }
    }
}

/// 「名字以它開頭」的那幾項裡，本身是捷徑的（例如把 `-repos` 搬到另一顆硬碟、原處留捷徑）：真的位置各補一處。
fn moved_away(home: &Path, place: &Place) -> Vec<Place> {
    let path = home.join(&place.path);
    let (true, Some(dir), Some(name)) = (place.prefix, path.parent(), path.file_name()) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_symlink()))
        .filter(|e| (e.file_name().as_encoded_bytes()).starts_with(name.as_encoded_bytes()))
        .filter_map(|e| real(&e.path()).ok())
        .map(|path| Place {
            path,
            prefix: false,
            ..place.clone()
        })
        .collect()
}

/// 同一處只留一筆（找程式的資料夾常常也是某支程式所在的資料夾）。
struct List(Vec<Place>);

impl List {
    fn add(&mut self, place: Place) {
        if !self.0.iter().any(|p| p.path == place.path) {
            self.0.push(place);
        }
    }

    fn write(&mut self, path: &Path, why: &str, kind: PlaceKind, steady: bool) {
        self.add(Place::write_only(absolute(path), why, kind, steady));
    }
}

/// `--tables tables` 這種相對的要先換成絕對，不然會被當成家目錄底下的。
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// AI 可不可能寫得進去：是我們的，或同群組、其他人有寫入權限。還不存在的算寫得進去（AI 建得出來），沒權限看的算寫不進去。
fn may_write(path: &Path) -> bool {
    let me = std::fs::metadata("/proc/self").map(|m| m.uid());
    match std::fs::metadata(path) {
        Ok(m) => me.is_ok_and(|me| m.uid() == me) || m.mode() & 0o022 != 0,
        Err(e) => e.kind() != ErrorKind::PermissionDenied,
    }
}
