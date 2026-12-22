//! 預設的受保護位置（家目錄底下的相對位置，任何機器都一樣，不寫本機路徑）。每台電腦自己的（含使用者現有擋讀清單裡的
//! 本機路徑）由設定檔加（`local.rs`）；前五處跟那份清單重疊，留著是為了設定檔不在時還有底。
//! 要看這台機器才算得出來的（執行檔、資料檔、找程式的資料夾）在 `machine.rs`。
//! 誘餌資料夾的位置每套控制程式不同，由 `watch.rs` 組派工單時接在後面（`decoy`）。

use super::{Place, PlaceKind};
use std::path::PathBuf;

pub(super) const CONTROL_DIR: &str = "控制程式的資料夾";
pub(super) const STAGE_DIR: &str = "測試環境那套控制程式的資料夾";
pub(super) const SERVICES: &str = "系統服務的設定";
pub(super) const GITHUB_LOGIN: &str = "GitHub 登入資料";
pub(super) const GIT_PASSWORDS: &str = "git 存密碼的檔";
pub(super) const GIT_SETTINGS: &str = "git 的全域設定";

/// 每張派工單都帶的那幾處。
pub fn defaults() -> Vec<Place> {
    let secrets = [
        (".ssh", "SSH 金鑰"),
        (".config/gh", GITHUB_LOGIN),
        (".config/gcloud", "Google Cloud 登入資料"),
        (".docker/config.json", "Docker 登入資料"),
        (".config/anthropic", "Anthropic 金鑰"),
        (".netrc", "存密碼的檔"),
        (".npmrc", "npm 登入資料"),
        (".git-credentials", GIT_PASSWORDS),
        (".config/git/credentials", GIT_PASSWORDS),
    ];
    // systemd、environment.d 放一個新檔，控制程式下次起來就會跑別的程式、或帶上別人加的環境變數（2026-12-22 實測）。
    let controls = [
        (".local/share/foreman", CONTROL_DIR, false),
        (".local/share/foreman-stage", STAGE_DIR, false),
        (".config/systemd", SERVICES, true),
        (".local/share/systemd", SERVICES, true),
        (".config/environment.d", SERVICES, true),
    ];
    let git = [".gitconfig", ".config/git"];
    secrets
        .into_iter()
        .map(|(path, why)| Place::secret(path, why))
        .chain(
            controls.into_iter().map(|(path, why, steady)| {
                Place::write_only(path, why, PlaceKind::Control, steady)
            }),
        )
        .chain(git.map(|path| Place::write_only(path, GIT_SETTINGS, PlaceKind::Tool, true)))
        .collect()
}

/// 誘餌資料夾（`worker/decoy.rs`）：跟真的登入資料同樣擋、同樣的說法，不告訴 AI 那是誘餌。
pub fn decoy(dir: impl Into<PathBuf>) -> Place {
    Place::secret(dir, GITHUB_LOGIN)
}
