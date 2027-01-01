//! 是誰下的指令：你本人、編輯器裡的 AI（Claude Code 裡的對話），還是工作裡的 AI（控制程式派的工人起的）。
//! 核准、退回、換步驟表、取配對碼這類「按下去就算數」的只收你本人（例外：改版工作停在「先看 AI 怎麼判」那關的
//! 核准、退回，編輯器裡的 AI 也收，見 `Kind::Gate`）；開工作、改草稿這類編輯器裡的 AI 也收；
//! 工作裡的 AI 下的寫入一律不收。指令那頭（`inbox::door::Door`）與控制程式收通道那頭（`inbox::serve`）都用這裡判，
//! 歸欄只有一份（`inbox::wire::Ask::kind`）。
//!
//! 怎麼認（`who`，任一步說是 AI 就停）：
//! 0. 只有開發版：環境指定了「這次當成誰」就照它（`test_as`）。正式版沒有這段（`tests/linger_switch_debug_only.rs` 守）。
//! 1. 環境有 `FOREMAN_JOB`／`FOREMAN_RUN`（工人給 AI 的）→ 工作裡的 AI。
//! 2. 讀那支程式的管理組（cgroup）。Linux 開機後的管理程式（systemd）把每支程式分進一組，程式自己改不了；
//!    你登入時（含 VSCode 連進來）那一組是 `/user.slice/user-<uid>.slice/session-<N>.scope`，由管理員身分建、
//!    組的成員檔擁有者是 root，你這個帳號的程式搬不進去。控制程式、工人、工作裡的 AI 都在 `user@<uid>.service` 底下，
//!    你這個帳號自己管得到。只有整段符合、成員檔擁有者是 root 的才可能是人；其他（讀不到、更深的子組、
//!    `user@` 底下任何單位）→ 工作裡的 AI。
//! 3. 在你登入那一組：那次登入是從這台機器自己連進來的（ssh 回本機會多一次登入）→ 工作裡的 AI。看 systemd 用管理員身分
//!    記的登入紀錄 `/run/systemd/sessions/<N>`（`came_from_here`），不看 `SSH_CONNECTION`：那個在指令前加 `env -u` 就拿得掉。
//! 4. 環境有 `CLAUDECODE`，或往上找父程式有 Claude Code → 編輯器裡的 AI。
//! 5. 其餘 → 你本人。
//!
//! 讀不到、看不出從哪登入，一律當工作裡的 AI（退不回的動作出錯一律擋）；你本人被誤擋時到網頁按。
//!
//! `foreman worker`、`foreman program` 只給控制程式起，另用 `not_from_a_job` 判：控制程式正式起的也不在你登入那一組，
//! 用 `who` 會把它們一起擋掉。
//!
//! 開發版的控制程式認連進來那支程式環境裡的測試開關，等於這道判斷關掉：常駐服務一定要裝正式版
//! （`cargo install`、`stage.sh` 都是），開發版下 `service install` 不裝（`cmd_service::refuse_dev_build`）。
//!
//! 擋不到：編輯器裡的 AI 存心拿掉 `CLAUDECODE`、斷開上層程式假扮你本人（它在你登入那一組裡）；用 tmux、
//! VSCode 指令列在你登入那一組裡替它下指令；先連到別台電腦或容器再 ssh 回來（記到的來源不是這台）；
//! 用這台的區網、VPN 或 docker 網卡位址連回來、登入開著等那個位址換掉（下指令當下才試綁）；用 docker 拿到管理員身分
//! 去改登入紀錄；故意拿掉工作記號、或交給 systemd 另起再叫 `worker`、`program`；跑檢查那一格的測試程式（AI 寫的，環境沒有工作記號）叫這兩個。
//! 那一格叫核准這類照樣不收（它不在你登入那一組）。不補記號：foreman 用自己跑自己的測試時，測試裡的指令會全部被拒絕。
//! 工作裡的 AI 直接寫出來的這幾種指令，執行前就由 `guard/control.rs` 擋；編輯器裡的 AI 不經過那一關，照樣擋不到。
//! 這裡只管「下指令的程式是誰」。

use std::ffi::OsString;
use std::io::ErrorKind;
use std::net::{IpAddr, UdpSocket};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// 工人起 AI 時設的環境變數（`worker/run.rs`）；看到其中一個就當是工作裡的 AI。
pub const AI_ENV: [&str; 2] = ["FOREMAN_JOB", "FOREMAN_RUN"];

/// 不收的話都用這幾個字開頭：指令那頭印的時候照原樣印（`cmd_job::report`），不再套「控制程式不收」。
pub const REFUSED: &str = "不收：";

/// 下指令的是誰。`why` 是認出來的依據，放進不收的那句話裡。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asker {
    Person,
    EditorAi { why: String },
    JobAi { why: String },
}

impl Asker {
    pub fn is_editor(&self) -> bool {
        matches!(self, Asker::EditorAi { .. })
    }
}

/// 指令歸哪一欄（`inbox::wire::Ask::kind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 開工作那欄：你本人、編輯器裡的 AI 收。
    Open,
    /// 核准那欄：只收你本人。
    Authority,
    /// 取測試環境配對碼：你本人、編輯器裡的 AI 收（測試環境只放 AI 自己的練習工作）。
    StagePair,
    /// 改完成條件：鎖了等同核准那欄（改的是「怎樣算做完」），沒鎖等同開工作那欄（改的是草稿）。
    Criteria { locked: bool },
    /// 核准、退回：改版工作停在「先看 AI 怎麼判」那關時（`look`）等同開工作那欄（編輯器裡的 AI 替使用者看），
    /// 其他一律等同核准那欄。
    Gate { look: bool },
    /// 替你按（`job press`）：只收編輯器裡的 AI，收了之後控制程式再核對你那句話（`store/spoken.rs`）。
    /// 你本人直接在面板按就好，不用經過這道。
    Spoken,
    /// 拿程式到編輯器改、交還：編輯器裡的 AI 收（是不是前台分頁由 `inbox::loan` 再判）；
    /// 你本人只收不改了（`drop`），給編輯器那邊認不出分頁時當出口。
    Loan { drop: bool },
}

/// 讀程式資訊的兩個根目錄：正式是 `/proc`、`/sys`，開發版可換成假的（測試認人那段本身用）。
/// `logins` 是登入紀錄的資料夾，沒有環境開關：要假的只有直接給 `Roots` 的測試。
#[derive(Debug, Clone)]
pub struct Roots {
    pub proc: PathBuf,
    pub sys: PathBuf,
    pub logins: PathBuf,
}

impl Roots {
    pub fn real() -> Roots {
        Roots {
            proc: proc_root(),
            sys: sys_root(),
            logins: PathBuf::from("/run/systemd/sessions"),
        }
    }
}

/// 這支指令自己是誰。
pub fn me() -> Asker {
    who(std::process::id(), &Roots::real(), &|name| {
        std::env::var_os(name)
    })
}

/// 收或不收；不收回給人看的一句話（`REFUSED` 開頭）。
pub fn allowed(kind: Kind, asker: &Asker) -> Result<(), String> {
    if let (Kind::Spoken, Asker::Person) = (kind, asker) {
        return Err(format!(
            "{REFUSED}這道是給編輯器裡的 AI 替你按的；你本人請直接在面板按"
        ));
    }
    if let (Kind::Loan { drop: false }, Asker::Person) = (kind, asker) {
        return Err(format!(
            "{REFUSED}拿過來、交還只收編輯器分頁裡的 AI；你在終端機只能下 `foreman job hand-back <編號> --drop`（不改了）"
        ));
    }
    let only_you = match kind {
        Kind::Authority | Kind::Criteria { locked: true } | Kind::Gate { look: false } => true,
        Kind::Spoken | Kind::Loan { .. } => false,
        Kind::Open
        | Kind::StagePair
        | Kind::Criteria { locked: false }
        | Kind::Gate { look: true } => false,
    };
    match asker {
        Asker::Person => Ok(()),
        Asker::EditorAi { .. } if !only_you => Ok(()),
        Asker::EditorAi { why } => Err(format!(
            "{REFUSED}這是編輯器裡的 AI 下的指令（{why}）。核准這類只收你本人：請使用者在自己的終端機下，或在新首頁按。"
        )),
        // 工作裡的 AI 哪一欄都不收：同一句話，`Door::open` 不知道是哪個指令時也用這句。
        Asker::JobAi { why } => Err(format!(
            "{REFUSED}這是工作裡的 AI 下的指令（{why}）。工作裡的 AI 下的寫入一律不收；核准、退回、換步驟表、取配對碼只收你本人在自己的終端機下，或在新首頁按。"
        )),
    }
}

/// 程式 `pid` 是誰（見檔頭）。`env` 是那支程式的環境：指令那頭是自己的，通道那頭是連進來那支的。
pub fn who(pid: u32, roots: &Roots, env: &dyn Fn(&str) -> Option<OsString>) -> Asker {
    if let Some(asker) = test_as(env) {
        return asker;
    }
    let job_ai = |why: String| Asker::JobAi { why };
    if let Some(name) = AI_ENV.iter().find(|n| env(n).is_some()) {
        return job_ai(format!("環境裡有 {name}"));
    }
    let session = match login_group(pid, roots) {
        Ok(Some(session)) => session,
        Ok(None) => return job_ai("它不在你登入那一組程式裡".to_string()),
        Err(why) => return job_ai(why),
    };
    match came_from_here(&roots.logins.join(&session)) {
        Ok(None) => {}
        Ok(Some(ip)) => return job_ai(from_here(ip)),
        Err(why) => return job_ai(why),
    }
    if env("CLAUDECODE").is_some() {
        return Asker::EditorAi {
            why: "環境裡有 CLAUDECODE".to_string(),
        };
    }
    match under_claude(&roots.proc, pid) {
        Up::Found => Asker::EditorAi {
            why: "上層有 Claude Code".to_string(),
        },
        Up::None => Asker::Person,
        Up::Unreadable(why) => job_ai(why),
    }
}

/// `foreman worker`、`foreman program` 開頭用：工作裡的 AI 下的不做，回給人看的一句話（`REFUSED` 開頭）。
/// 不用 `who`：控制程式正式起的也不在你登入那一組。也不看 `test_as`：開發版的「當成誰」不能放行這兩支。
pub fn not_from_a_job(
    pid: u32,
    roots: &Roots,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Result<(), String> {
    let no = |why: String| {
        Err(format!(
            "{REFUSED}這個指令只給控制程式自己起，工作裡的 AI 不能下（{why}）"
        ))
    };
    if let Some(name) = AI_ENV.iter().find(|n| env(n).is_some()) {
        return no(format!("環境裡有 {name}"));
    }
    // 從這台連回來的是新環境，工作記號不會跟過來：再看一次登入來源。
    let session = match login_group(pid, roots) {
        Ok(Some(session)) => session,
        Ok(None) => return Ok(()),
        Err(why) => return no(why),
    };
    match came_from_here(&roots.logins.join(&session)) {
        Ok(None) => Ok(()),
        Ok(Some(ip)) => no(from_here(ip)),
        Err(why) => no(why),
    }
}

fn from_here(ip: IpAddr) -> String {
    format!("這次登入是從這台機器自己連進來的：{ip}")
}

/// 這次登入是不是從這台機器自己連進來的：是就回那個位址；看不出來回原因（呼叫的一方不收）。
/// `file` 是 systemd 記的那份登入紀錄。
fn came_from_here(file: &Path) -> Result<Option<IpAddr>, String> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("讀不到這次登入的紀錄 {}：{e}", file.display()))?;
    let get = |key: &str| text.lines().find_map(|l| l.strip_prefix(key));
    // 先看來源再看 `REMOTE=0`：寫了來源就要看得懂，不能因為標「不是遠端」就放過。
    let Some(host) = get("REMOTE_HOST=") else {
        return match get("REMOTE=") {
            Some("0") => Ok(None),
            _ => Err("看不出這次登入從哪連進來".to_string()),
        };
    };
    let ip = host
        .parse::<IpAddr>()
        .map_err(|_| format!("看不懂這次登入從哪連進來：{host}"))?
        .to_canonical();
    // 綁得上就是這台的位址（不必列網卡）；只綁不送。
    match UdpSocket::bind((ip, 0)) {
        Ok(_) => Ok(Some(ip)),
        Err(e) if e.kind() == ErrorKind::AddrNotAvailable => Ok(None),
        Err(e) => Err(format!("分不出 {ip} 是不是這台機器：{e}")),
    }
}

/// 在你登入那一組就回是哪一次登入（`session-<N>.scope` 的 N），不在回 `None`；讀不到回原因。
fn login_group(pid: u32, roots: &Roots) -> Result<Option<String>, String> {
    let file = roots.proc.join(pid.to_string()).join("cgroup");
    let text = std::fs::read_to_string(&file)
        .map_err(|e| format!("讀不到它的管理組 {}：{e}", file.display()))?;
    // 只認新版那種一行（`0::<路徑>`）；舊版多行的格式這台沒有，讀到算格式不對。
    let Some(path) = text.lines().find_map(|l| l.strip_prefix("0::")) else {
        return Err(format!("它的管理組 {} 格式不對", file.display()));
    };
    let Some(session) = login_session(path) else {
        return Ok(None);
    };
    let procs = roots
        .sys
        .join("fs/cgroup")
        .join(path.trim_start_matches('/'))
        .join("cgroup.procs");
    let meta = std::fs::metadata(&procs)
        .map_err(|e| format!("讀不到它那一組的成員檔 {}：{e}", procs.display()))?;
    // 擁有者是你這個帳號的同名路徑（例如自己建在別處、名字一樣的子組）不算：你這個帳號建不出 root 的。
    Ok((meta.uid() == 0).then(|| session.to_string()))
}

/// 整段是 `/user.slice/user-<數字>.slice/session-<英數字>.scope` 才回中間那段英數字：不收更深的子組。
/// 只准英數字，拿去組登入紀錄的檔名不會跑到別的資料夾。
fn login_session(path: &str) -> Option<&str> {
    let parts: Vec<&str> = path.split('/').collect();
    let [empty, slice, user, session] = parts.as_slice() else {
        return None;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let word = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric());
    let login = empty.is_empty()
        && *slice == "user.slice"
        && user
            .strip_prefix("user-")
            .and_then(|u| u.strip_suffix(".slice"))
            .is_some_and(digits);
    session
        .strip_prefix("session-")
        .and_then(|s| s.strip_suffix(".scope"))
        .filter(|s| login && word(s))
}

/// 往上找 Claude Code 的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Up {
    Found,
    None,
    /// 某一層讀不到（程式剛好結束、這台設成看不到別支程式）：原因。
    Unreadable(String),
}

/// 從 `pid` 往上一層一層找父程式，有一層是 Claude Code 就回 `Found`。認法：執行檔的路徑有一段叫 `claude`
/// （裝在 `~/.local/share/claude/versions/<版本>`，執行檔本身叫版本號），或程式名叫 `claude`。
/// 執行檔路徑讀不到（管理員身分的程式，例如 sshd、pid 1，同帳號讀會被拒）不算讀不到：只看程式名字，這一項人人讀得到。
/// 程式名字那一項（`stat`）讀不到才回 `Unreadable`。
pub fn under_claude(proc: &Path, mut pid: u32) -> Up {
    // 父程式的編號不保證比較小，怕剛好繞圈：最多看這麼多層，正常不到二十層。
    for _ in 0..256 {
        let dir = proc.join(pid.to_string());
        let exe = std::fs::read_link(dir.join("exe")).unwrap_or_default();
        if exe.iter().any(|part| part == "claude") {
            return Up::Found;
        }
        let file = dir.join("stat");
        let stat = match std::fs::read_to_string(&file) {
            Ok(stat) => stat,
            Err(e) => return Up::Unreadable(format!("讀不到上層程式 {}：{e}", file.display())),
        };
        // `<pid> (<程式名>) <狀態> <父程式> …`：程式名裡可能有空白與括號，從最後一個 `)` 切。
        let Some((head, rest)) = stat.rsplit_once(')') else {
            return Up::Unreadable(format!("上層程式 {} 格式不對", file.display()));
        };
        if head
            .split_once('(')
            .is_some_and(|(_, name)| name == "claude")
        {
            return Up::Found;
        }
        // 父程式是 0：走到最頂層了。父程式那欄沒有或讀不懂：跟其他讀不到一樣，不當沒有。
        match rest.split_whitespace().nth(1).map(str::parse::<u32>) {
            Some(Ok(0)) => return Up::None,
            Some(Ok(up)) => pid = up,
            _ => {
                return Up::Unreadable(format!("上層程式 {} 讀不出父程式", file.display()));
            }
        }
    }
    Up::None
}

/// 測試用：指定「這次當成誰」（`person`、`editor`、`job`），兩頭都把自己的 `env` 傳進來。
/// 正式建置沒有這個開關（`tests/linger_switch_debug_only.rs` 守）：認它的話 AI 設一個環境變數就成了你本人。
#[cfg(debug_assertions)]
fn test_as(env: &dyn Fn(&str) -> Option<OsString>) -> Option<Asker> {
    let v = env("FOREMAN_TEST_AS")?;
    let why = "測試指定".to_string();
    match v.to_str()? {
        "person" => Some(Asker::Person),
        "editor" => Some(Asker::EditorAi { why }),
        "job" => Some(Asker::JobAi { why }),
        _ => None,
    }
}

#[cfg(not(debug_assertions))]
fn test_as(_env: &dyn Fn(&str) -> Option<OsString>) -> Option<Asker> {
    None
}

/// 測試用：換一個假的 `/proc`（測試認人那段本身；測試自己常常就是在 Claude Code 裡跑）。
#[cfg(debug_assertions)]
fn proc_root() -> PathBuf {
    std::env::var_os("FOREMAN_TEST_PROC").map_or_else(|| PathBuf::from("/proc"), PathBuf::from)
}

#[cfg(not(debug_assertions))]
fn proc_root() -> PathBuf {
    PathBuf::from("/proc")
}

/// 測試用：換一個假的 `/sys`（看管理組成員檔的擁有者）。
#[cfg(debug_assertions)]
fn sys_root() -> PathBuf {
    std::env::var_os("FOREMAN_TEST_SYS").map_or_else(|| PathBuf::from("/sys"), PathBuf::from)
}

#[cfg(not(debug_assertions))]
fn sys_root() -> PathBuf {
    PathBuf::from("/sys")
}
