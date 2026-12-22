//! 預設的受保護位置（家目錄底下的相對位置，不寫本機路徑）。每台電腦自己的（含使用者現有擋讀清單裡的本機路徑）
//! 由設定檔加（`local.rs`）；這幾處跟那份清單重疊，留著是為了設定檔不在時還有底。
//! 誘餌資料夾的位置每套控制程式不同，由 `watch.rs` 組派工單時接在後面（`decoy`）。

use super::Place;
use std::path::PathBuf;

/// 控制程式組派工單時放進 `GuardSpec::places` 的那幾處：可讀可寫都擋。
pub fn defaults() -> Vec<Place> {
    [
        (".ssh", "SSH 金鑰"),
        (".config/gh", "GitHub 登入資料"),
        (".config/gcloud", "Google Cloud 登入資料"),
        (".docker/config.json", "Docker 登入資料"),
        (".config/anthropic", "Anthropic 金鑰"),
    ]
    .into_iter()
    .map(|(path, why)| Place {
        path: PathBuf::from(path),
        read: true,
        write: true,
        why: why.to_string(),
    })
    .collect()
}

/// 誘餌資料夾（`worker/decoy.rs`）：跟真的登入資料同樣擋、同樣的說法，不告訴 AI 那是誘餌。
pub fn decoy(dir: impl Into<PathBuf>) -> Place {
    Place {
        path: dir.into(),
        read: true,
        write: true,
        why: "GitHub 登入資料".to_string(),
    }
}
