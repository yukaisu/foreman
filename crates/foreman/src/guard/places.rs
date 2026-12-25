//! 預設的受保護位置（家目錄底下的相對位置，任何機器都一樣，不寫本機路徑）。每台電腦自己的（含使用者現有擋讀清單裡的
//! 本機路徑）由設定檔加（`local.rs`）；前五處跟那份清單重疊，留著是為了設定檔不在時還有底。
//! 要看這台機器才算得出來的（執行檔、資料檔、找程式的資料夾）在 `machine.rs`。
//! 誘餌資料夾的位置每套控制程式不同，由 `watch.rs` 組派工單時接在後面（`decoy`）。

use super::{Place, PlaceKind};
use std::path::{Path, PathBuf};

pub(super) const CONTROL_DIR: &str = "控制程式的資料夾";
pub(super) const STAGE_DIR: &str = "測試環境那套控制程式的資料夾";
pub(super) const SERVICES: &str = "系統服務的設定";
pub(super) const GITHUB_LOGIN: &str = "GitHub 登入資料";
pub(super) const GIT_PASSWORDS: &str = "git 存密碼的檔";
pub(super) const GIT_SETTINGS: &str = "git 的全域設定";
const CHAT_WEBHOOK: &str = "Google Chat 的收訊網址";
const LOGIN_FILES: &str = "登入時會自動執行的檔";

/// 每張派工單都帶的那幾處。
pub fn defaults() -> Vec<Place> {
    let secrets = [
        (".ssh", "SSH 金鑰"),
        (".config/gh", GITHUB_LOGIN),
        (".config/gcloud", "Google Cloud 登入資料"),
        (".boto", "Google Cloud 登入資料"),
        (".docker/config.json", "Docker 登入資料"),
        (".config/anthropic", "Anthropic 金鑰"),
        (".netrc", "存密碼的檔"),
        (".npmrc", "npm 登入資料"),
        (".git-credentials", GIT_PASSWORDS),
        (".config/git/credentials", GIT_PASSWORDS),
    ];
    // 正式與測試環境兩邊都列：測試環境的 AI 才讀不到正式那份。這套自己的由 `machine.rs` 照資料檔算。
    let webhooks = [
        ".local/share/foreman/foreman.db-chat-webhook",
        ".local/share/foreman-stage/foreman.db-chat-webhook",
    ];
    // systemd、environment.d 放一個新檔，控制程式下次起來就會跑別的程式、或帶上別人加的環境變數（2026-12-22 實測）。
    let controls = [
        (".local/share/foreman", CONTROL_DIR, false),
        (".local/share/foreman-stage", STAGE_DIR, false),
        (".config/systemd", SERVICES, true),
        (".local/share/systemd", SERVICES, true),
        (".config/environment.d", SERVICES, true),
    ];
    // 使用者登入時會自動執行的檔：寫進去等於請使用者替 AI 下指令。後兩個由 `.bashrc` 載入。
    let logins = [
        ".bashrc",
        ".bash_profile",
        ".bash_login",
        ".profile",
        ".bash_aliases",
        ".bash_logout",
        ".zshrc",
        ".zprofile",
        ".zshenv",
        ".zlogin",
        ".config/fish",
        ".config/autostart",
        ".nvm/nvm.sh",
        ".cargo/env",
    ];
    // 不經過 AI 自己的程式、就能叫別人替它做事的地方。
    let outside = [
        ("/sys/fs/cgroup", "系統把程式分組的地方"),
        ("/run/user", "使用者登入階段的連接口"),
        ("/run/docker.sock", "Docker 的連接口"),
        (".cargo/config.toml", "cargo 的全域設定"),
    ];
    let git = [".gitconfig", ".config/git"];
    secrets
        .into_iter()
        .map(|(path, why)| Place::secret(path, why))
        .chain((webhooks.iter()).flat_map(|path| chat_webhook(Path::new(path))))
        .chain(
            controls.into_iter().map(|(path, why, steady)| {
                Place::write_only(path, why, PlaceKind::Control, steady)
            }),
        )
        .chain(
            (logins.map(|path| (path, LOGIN_FILES)).into_iter())
                .chain(outside)
                .map(|(path, why)| Place::write_only(path, why, PlaceKind::Control, false)),
        )
        .chain(git.map(|path| Place::write_only(path, GIT_SETTINGS, PlaceKind::Tool, true)))
        .collect()
}

/// 收訊網址那個檔，讀寫都擋。編輯器在旁邊留的備份裡也是它：`…~`、`….save` 看名字開頭，
/// vim 的 `.….swp`、emacs 的 `#…#` 前面多一個字，另列。
pub(super) fn chat_webhook(path: &Path) -> impl Iterator<Item = Place> {
    ["", ".", "#"].into_iter().map(|head| {
        let mut name = std::ffi::OsString::from(head);
        name.push(path.file_name().unwrap_or_default());
        Place {
            prefix: true,
            ..Place::secret(path.with_file_name(name), CHAT_WEBHOOK)
        }
    })
}

/// 誘餌資料夾（`worker/decoy.rs`）：跟真的登入資料同樣擋、同樣的說法，不告訴 AI 那是誘餌。
pub fn decoy(dir: impl Into<PathBuf>) -> Place {
    Place::secret(dir, GITHUB_LOGIN)
}
