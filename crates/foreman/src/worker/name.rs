//! 工人在系統裡的名字（使用者層 systemd 的服務名）。名字只在這裡組，別處不自己拼。
//!
//! `foreman-<8 字>-j<工作>-r<執行編號>.service`：8 字是「放所有執行資料夾的上層資料夾」實際位置的
//! SHA-256 開頭，一份資料庫一個，同一台機器上兩份資料庫同時跑（例如測試）也不撞名。

use crate::store::JobId;
use foreman_core::snapshot::fingerprint;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// 組一份資料庫底下所有工人名字的工具。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Names {
    /// 8 個十六進位字。
    tag: String,
}

impl Names {
    /// `run_root` 是放所有執行資料夾的上層資料夾（控制程式設定裡的那一個，一份資料庫一個），要已經存在：
    /// 先解開捷徑、`./` 再算，同一個資料夾換一種寫法名字一樣（tests/worker_name.rs 捷徑那列）。
    pub fn new(run_root: &Path) -> std::io::Result<Names> {
        let real = run_root.canonicalize()?;
        let mut tag = fingerprint(real.as_os_str().as_bytes());
        tag.truncate(8);
        Ok(Names { tag })
    }

    /// 一次執行的完整名字，跟系統列出來的一字不差（含 `.service`）。
    pub fn unit(&self, job: JobId, run: u64) -> String {
        format!("{}j{job}-r{run}.service", self.all_prefix())
    }

    /// 放棄後的收尾工人（`worker/watch.rs` 的 `tidy_round`）：`foreman-<8 字>-j<工作>-rtidy.service`。開頭跟這件工作的執行一樣
    /// （`job_prefix` 含 `-r`），所以「同一件工作同時最多一個工人」照樣管到它。
    pub fn tidy_unit(&self, job: JobId) -> String {
        format!("{}j{job}-rtidy.service", self.all_prefix())
    }

    /// 查停下原因的工人（`worker/watch/checkup_round.rs`）：`foreman-<8 字>-j<工作>-rcheck.service`。開頭同 `job_prefix`：
    /// 同一件同時最多一個工人照樣管到它，使用者按重試時新執行會先請它收。
    pub fn check_unit(&self, job: JobId) -> String {
        format!("{}j{job}-rcheck.service", self.all_prefix())
    }

    /// 看 AI 有沒有卡住的工人（`worker/watch/stall_round.rs`）：`foreman-<8 字>-stall-j<工作>-r<執行>-<訊號>-<第幾回>.service`，
    /// 一列一個名字，舊的還沒收完不會撞名。刻意不在 `job_prefix` 底下：它跟做事的 AI 同時在跑，掛在底下的話
    /// 做事那支重試、換下一格時會先請它收，它自己也會因為「這件還有工人」起不來（tests/stall_flow.rs 守）。
    pub fn stall_unit(&self, job: JobId, run: u64, ring: &str, mark: i64) -> String {
        format!(
            "{}stall-j{job}-r{run}-{ring}-{mark}.service",
            self.all_prefix()
        )
    }

    /// 一件工作所有執行共同的開頭。含到 `-r`：工作 1 的開頭才對不到工作 12 的名字
    /// （拿掉 `-r` 的話 tests/worker_name.rs 工作 1 對 12 那列會紅）。
    pub fn job_prefix(&self, job: JobId) -> String {
        format!("{}j{job}-r", self.all_prefix())
    }

    /// 這份資料庫所有工人共同的開頭。
    pub fn all_prefix(&self) -> String {
        format!("foreman-{}-", self.tag)
    }
}
