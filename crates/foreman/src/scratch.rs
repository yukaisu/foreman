//! 叫外部程式時用一次就丟的暫存資料夾（放給它讀的設定檔）。開在系統的暫存位置、每次新開一個：不在任何專案裡面。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 用完刪掉（刪不掉吞掉：裡面只放給外部程式的設定，沒有要保密的內容）。
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    /// `what` 寫進資料夾名與錯誤訊息（`gitleaks`、`git-rules`）。
    pub(crate) fn new(what: &str) -> Result<Scratch, String> {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "foreman-{what}-{}-{}-{}",
            std::process::id(),
            crate::worker::run::now_ms(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir)
            .map_err(|e| format!("開不了 {what} 的暫存資料夾 {}：{e}", dir.display()))?;
        Ok(Scratch(dir))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
