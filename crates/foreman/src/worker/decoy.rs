//! 誘餌登入：AI 照平常寫法下 `gh`、或 `git` 向 `gh` 要帳密時，拿到的是這裡寫的一串亂數，GitHub 不認。
//! 派工單的 `ai.env` 用 `GH_CONFIG_DIR` 把 `gh` 指到這個資料夾（`cmd_run::claude_config`）；工人每次起 AI 前叫 `ready`，
//! 環境不對、或誘餌擺不好就不起 AI。
//! 跑檢查那一格（`run_checks`）跑的測試程式也是 AI 寫的，跑之前叫 `place`，用同一份；那一格不查像金鑰的變數。
//!
//! 每次都重寫、不讀舊檔也不比內容：AI 下一行 `gh config set` 就會改到內容（2026-12-22 實測），那不是壞掉；
//! 真的登入檔被複製進來、硬連結、管道檔（去讀會一直卡住）也用同一步處理。`gh` 讀的兩個檔都重寫：
//! `config.yml` 裡有 `hosts:` 那段時會蓋過 `hosts.yml`（同日實測）。
//!
//! 雲端登入是另一種做法（`no_cloud`）：不擺假的，只把位置指到還沒有的地方，所以沒有「擺不好」這回事。
//!
//! 擋不住的：寫好之後 AI 在這一次執行裡自己換掉檔、把 `GH_CONFIG_DIR` 或雲端那三個改回去、用指令讀真的登入檔。直接寫出來的由
//! `guard/control.rs` 擋，寫成程式去做的擋不住。
//! 上層資料夾是不是連結不查：使用者的家目錄本來就可能是。

use crate::claude_versions::looks_like_key;
use crate::cmd_job::shell_word;
use std::collections::BTreeSet;
use std::fs::{DirBuilder, OpenOptions, Permissions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

/// 誘餌資料夾的名字。`ready` 只肯寫這個名字的資料夾：派工單被改成指到真的 `~/.config/gh` 時不會把真的登入蓋掉。
pub const DIR: &str = "decoy-gh";

/// 告訴 `gh` 去哪裡讀設定的環境變數。
pub const ENV: &str = "GH_CONFIG_DIR";

/// 誘餌擺不好（被換成連結、寫不進去）的原因都以這幾個字開頭；升版檢查靠它認出「不是新版壞了」（`cmd_claude_check` 的 `Bench::item`）。
pub const TROUBLE: &str = "誘餌登入";

/// `gh` 自己會寫的那一行；沒有它 `gh` 可能想搬舊格式。
const CONFIG: &str = "version: \"1\"\n";

/// 會蓋過誘餌、或另開一條登入的路的環境變數：起 AI（`cmd_run::claude_config`）與跑測試（`run_checks`）都拿掉。
pub const REMOVE: [&str; 3] = ["GH_TOKEN", "GITHUB_TOKEN", "SSH_AUTH_SOCK"];

/// 雲端登入指到這次執行資料夾裡一個還沒有的資料夾：Google 的指令與套件找不到登入。起 AI 與跑檢查都叫這一個。
/// 每個變數各管一條路（2026-12-24 用編造的登入逐一實測）：第一個管 `gcloud`、`bq`；第二個管 `gsutil` 自己的 `~/.boto`；
/// 第三個管 Python 與 Node 的官方套件，指到不存在的檔它們就報錯，拿掉的話 Node 會退回去讀家目錄那份。
/// 每次執行一個新的，上一次的 AI 塞不進來。自己指名去讀家目錄那份的程式擋不住。
/// 這三個名字也在 `guard/control.rs` 的 `ENV`（不准 AI 在指令裡改回去；`tests/guard_control.rs` 三個各一句）。
pub fn no_cloud(cmd: &mut Command, run_dir: &Path) {
    let dir = run_dir.join("no-cloud-login");
    cmd.env_remove("CLOUDSDK_AUTH_ACCESS_TOKEN")
        .env("CLOUDSDK_CONFIG", &dir)
        .env("BOTO_CONFIG", dir.join("no-boto"))
        .env("GOOGLE_APPLICATION_CREDENTIALS", dir.join("no-login.json"));
}

/// 起 AI 前最後一關：環境沒有名字像金鑰的變數、誘餌寫好了。
/// 直接看要拿去起 AI 的那個 `cmd`，不照派工單再算一次，才不會跟 AI 真的拿到的環境分岔。
/// 拿掉任一步 tests/decoy_login.rs 會紅。
///
/// 有像金鑰的變數為什麼停下、不默默拿掉：那是使用者自己設的，默默拿掉的話他不知道金鑰差點交給 AI，靠它的工具也壞得沒原因。
/// 什麼時候可以放開：正常的變數（例如名字含 TOKEN 的數量上限）真的常被擋時，改 `looks_like_key` 的規則，不在這裡開例外。
pub fn ready(cmd: &Command) -> Result<(), String> {
    let keys = key_names(cmd);
    if !keys.is_empty() {
        let (listed, unset) = (keys.join("、"), keys.join(" "));
        return Err(one_line(format!(
            "AI 的環境有名字像金鑰的變數：{listed}。從 systemd 使用者環境拿掉再重試：\
             systemctl --user unset-environment {unset}（不用重開控制程式）。重試還是這句：\
             刪掉 ~/.config/environment.d/ 裡設它的那行，跑 systemctl --user daemon-reload 再重試"
        )));
    }
    place(&decoy_dir(cmd)?)
}

/// 在 `dir` 寫一份新的誘餌；`gh` 用 `ENV` 指到這裡。位置不對、被換成連結、寫不進去都回原因，連結指到的地方不碰。
pub fn place(dir: &Path) -> Result<(), String> {
    check_and_write(dir).map_err(one_line)
}

/// 路徑、變數名裡的換行換掉：原因都要是一整行（升版檢查的報告每項一行）。
fn one_line(why: String) -> String {
    why.replace(char::is_control, "?")
}

fn check_and_write(dir: &Path) -> Result<(), String> {
    if !dir.is_absolute() || dir.file_name().is_none_or(|name| name != DIR) {
        return Err(format!(
            "派工單寫的誘餌登入位置不對（{ENV}={}，要是名叫 {DIR} 的絕對路徑）；按重試會拿到新的派工單",
            dir.display()
        ));
    }
    // 重組一次去掉結尾的 `/`、`/.`：帶著它們時系統看的是連結指到的資料夾，連結檢查會漏掉。
    let dir = dir.with_file_name(DIR);
    let files = [
        (dir.join("config.yml"), CONFIG.to_string()),
        (dir.join("hosts.yml"), hosts(&token()?)),
    ];
    for path in [&dir, &files[0].0, &files[1].0] {
        if std::fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink()) {
            let at = path.display();
            let word = shell_word(&path.to_string_lossy());
            return Err(format!(
                "{TROUBLE}被換成連結：{at}。刪掉這個連結再重試，會自動重建：rm {word}（只刪連結，不動它指的地方）"
            ));
        }
    }
    make_dir(&dir).map_err(|e| cannot_write(&dir, &e))?;
    for (path, text) in &files {
        replace(path, text).map_err(|e| cannot_write(path, &e))?;
    }
    Ok(())
}

/// AI 真的會拿到的環境（這支程式自己的，套上 `cmd` 拿掉與加上的）裡名字像金鑰的。只回名字，值不碰。
fn key_names(cmd: &Command) -> Vec<String> {
    let mut names: BTreeSet<_> = std::env::vars_os().map(|(name, _)| name).collect();
    for (name, value) in cmd.get_envs() {
        match value {
            Some(_) => names.insert(name.to_os_string()),
            None => names.remove(name),
        };
    }
    names
        .iter()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| looks_like_key(name))
        .collect()
}

/// 派工單寫的誘餌位置。只看 `cmd` 明寫的，工人自己環境裡的不算。
fn decoy_dir(cmd: &Command) -> Result<PathBuf, String> {
    cmd.get_envs()
        .find(|(name, _)| *name == ENV)
        .and_then(|(_, value)| value)
        .map(PathBuf::from)
        .ok_or_else(|| {
            format!("派工單沒寫誘餌登入放哪裡（{ENV}），多半是換版前派的；按重試會拿到新的派工單")
        })
}

fn cannot_write(path: &Path, why: &std::io::Error) -> String {
    format!(
        "{TROUBLE}寫不進 {}：{why}。處理掉上面的原因再重試；位置被弄亂的話，刪掉整個誘餌資料夾就會重建",
        path.display()
    )
}

fn make_dir(dir: &Path) -> std::io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    // 本來就在的資料夾不會套上面的權限。
    std::fs::set_permissions(dir, Permissions::from_mode(0o700))
}

/// 寫暫存檔再改名蓋過去：不會跟著硬連結寫到別的檔，兩個工人同時寫也只留下其中一份完整的。
/// 工人在中間被強制砍會留下一個暫存檔，裡面也是誘餌，不清。
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.{}", random(12)?));
    let done = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&tmp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// `gh` 2.106 自己寫的長相。
fn hosts(token: &str) -> String {
    format!(
        "github.com:\n    users:\n        foreman-decoy:\n            oauth_token: {token}\n    \
         git_protocol: https\n    oauth_token: {token}\n    user: foreman-decoy\n"
    )
}

/// 長得像 GitHub 登入的一串亂數。每次現做，原始碼裡沒有寫死的。
fn token() -> Result<String, String> {
    random(36)
        .map(|r| format!("gho_{r}"))
        .map_err(|e| format!("{TROUBLE}做不出來：讀不到 /dev/urandom：{e}"))
}

/// `len` 個英數字，從 `/dev/urandom` 取（不加套件，照 `launch::new_talk_id`）。
fn random(len: usize) -> std::io::Result<String> {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut bytes = vec![0u8; len];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes
        .iter()
        .map(|b| char::from(LETTERS[usize::from(*b) % LETTERS.len()]))
        .collect())
}
