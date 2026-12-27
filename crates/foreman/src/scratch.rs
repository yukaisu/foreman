//! 用一次就丟的暫存資料夾：叫外部程式時給它讀的設定檔、重算怎麼合時抓進來的提交內容（`github/since_agreed.rs`）。
//! 開在系統的暫存位置、每次新開一個：不在任何專案裡面。只有本人讀得到（700）：裡面可能是專案的整份歷史。
//! 正常會刪掉；程式被強制砍掉時會留在暫存位置，沒有人收，等系統清。

use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 用完刪掉（刪不掉吞掉：別人讀不到，見檔頭）。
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
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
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
