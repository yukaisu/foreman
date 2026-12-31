//! 控制程式那一側：問作業系統「連進通道的是哪支程式」，再照 `who` 認是誰。不信要求裡寫的，要求裡也沒有這一欄。
//!
//! 做法：連接口的 `SO_PEERPIDFD` 給連進來那支程式的 pidfd（指著那支程式本身，不會因為編號被重用而指錯），
//! 從 `/proc/self/fdinfo/<fd>` 讀它現在的編號，照編號讀它的管理組、環境、上層程式認是誰；認完再讀一次編號，
//! 變成 `-1`（已經結束，編號可能已經給了別支）就不收。標準函式庫拿連接口對方的功能還不穩定，
//! 所以這裡用 libc 寫一段 `unsafe`，整個控制程式只有這一段。
//!
//! 拿不到 pidfd（核心比 6.5 舊、出錯）、讀不到、認的途中結束：一律不收（退不回的動作出錯一律擋），不重試。
//!
//! 沒測到：「認完再讀一次編號」那道。要讓連進來的程式剛好在認的途中結束、編號又被別支拿走，測試造不出來；
//! 拿掉它整套測試照樣綠，改這段時靠審查。

use crate::typed::{TALK_ENV, env_background, talk_id};
use crate::who::{self, Asker, Roots};
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

/// 連進來的那支程式：認出是誰、它的編號。
pub struct Peer {
    pub asker: Asker,
    pub pid: u32,
    /// 它在編輯器的哪段對話裡（環境的 `CLAUDE_CODE_SESSION_ID`）；沒有、格式不對是空的。
    pub talk: Option<String>,
    /// 環境看起來是背景對話起的（`typed::env_background`）；環境讀不到也當是。
    pub background: bool,
    /// 它的 Claude Code 設定資料夾（對話紀錄在底下）：環境的 `CLAUDE_CONFIG_DIR`，沒設是 `$HOME/.claude`。
    /// 從它的環境認、不用控制程式自己的：編輯器設了別的資料夾時，指令自己跑和走通道才讀同一份紀錄。
    pub config: Option<PathBuf>,
}

/// 認連進 `stream` 的是誰；判不出來回原因。
pub fn asker(stream: &UnixStream) -> Result<Peer, String> {
    let fd = pidfd(stream)?;
    let pid = match pid_of(&fd)? {
        Some(pid) => pid,
        None => return Err("連進來的程式已經結束".to_string()),
    };
    let roots = Roots::real();
    let (asker, talk, background, config) = match environ(&roots.proc, pid) {
        Ok(env) => (
            who::who(pid, &roots, &|name| env.get(name).cloned()),
            env.get(TALK_ENV).and_then(|id| talk_id(id)),
            env_background(&|name| env.get(name).cloned()),
            config_of(&env),
        ),
        Err(why) => (Asker::JobAi { why }, None, true, None),
    };
    // 認的途中結束了：讀到的可能是同編號的另一支，不算數。
    if pid_of(&fd)? != Some(pid) {
        return Err(format!("連進來的程式（程式 {pid}）在認的途中結束了"));
    }
    Ok(Peer {
        asker,
        pid,
        talk,
        background,
        config,
    })
}

/// 環境裡的 Claude Code 設定資料夾，規則同 `worker::editor::config_dir`。
fn config_of(env: &HashMap<String, OsString>) -> Option<PathBuf> {
    match env.get("CLAUDE_CONFIG_DIR") {
        Some(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        _ => Some(PathBuf::from(env.get("HOME")?).join(".claude")),
    }
}

/// 拿連進來那支程式的 pidfd。
fn pidfd(stream: &UnixStream) -> Result<OwnedFd, String> {
    let mut fd: libc::c_int = -1;
    let mut len = libc::socklen_t::try_from(size_of::<libc::c_int>())
        .map_err(|_| "pidfd 的長度放不進 socklen_t".to_string())?;
    // SAFETY: `stream` 開著，它的 fd 在這次呼叫期間有效；`fd`、`len` 是這裡的區域變數，
    // 指標指的大小就是 `len` 寫的（一個 c_int），核心只寫進這麼多。
    let got = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERPIDFD,
            (&raw mut fd).cast(),
            &raw mut len,
        )
    };
    if got != 0 {
        let e = std::io::Error::last_os_error();
        return Err(format!("問不到連進來的是哪支程式（SO_PEERPIDFD）：{e}"));
    }
    if fd < 0 {
        return Err("問不到連進來的是哪支程式：系統回的 pidfd 不對".to_string());
    }
    // SAFETY: 核心剛開給這支程式的新 fd，沒有別人拿著；交給 `OwnedFd`，丟掉時關。
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// pidfd 現在指的程式編號；已經結束回 `None`。
fn pid_of(fd: &OwnedFd) -> Result<Option<u32>, String> {
    let file = format!("/proc/self/fdinfo/{}", fd.as_raw_fd());
    let text = std::fs::read_to_string(&file).map_err(|e| format!("讀不到 {file}：{e}"))?;
    let Some(raw) = text.lines().find_map(|l| l.strip_prefix("Pid:")) else {
        return Err(format!("{file} 裡沒有 Pid 那行"));
    };
    match raw.trim().parse::<i64>() {
        Ok(n) if n > 0 => u32::try_from(n)
            .map(Some)
            .map_err(|_| format!("{file} 的 Pid 太大：{n}")),
        Ok(_) => Ok(None),
        Err(_) => Err(format!("{file} 的 Pid 讀不懂：{}", raw.trim())),
    }
}

/// 讀那支程式的環境（`<proc>/<pid>/environ`，一筆一個 `名字=值`、用 0 分開）。
fn environ(proc: &Path, pid: u32) -> Result<HashMap<String, OsString>, String> {
    let file = proc.join(pid.to_string()).join("environ");
    let raw =
        std::fs::read(&file).map_err(|e| format!("讀不到它的環境 {}：{e}", file.display()))?;
    let mut env = HashMap::new();
    for item in raw.split(|b| *b == 0).filter(|i| !i.is_empty()) {
        let Some(eq) = item.iter().position(|b| *b == b'=') else {
            continue;
        };
        let (name, value) = (&item[..eq], &item[eq + 1..]);
        if let Ok(name) = std::str::from_utf8(name) {
            env.insert(name.to_string(), OsString::from_vec(value.to_vec()));
        }
    }
    Ok(env)
}
