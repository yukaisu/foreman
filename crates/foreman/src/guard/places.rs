//! 預設的受保護位置（家目錄底下的相對位置，不寫本機路徑）。這是使用者現有擋讀清單的副本，
//! 第 6 處是本機路徑，由之後的本機保護清單設定檔加；對回正本的測試也在那一條。
//! 誘餌資料夾由這條與「AI 環境換誘餌」那條後合併的那條加進來。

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
