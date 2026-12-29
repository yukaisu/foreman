//! 控制程式說「AI 沒在跑」時，是還在驗 Claude Code（等得到），還是已經確定驗不過（等下去沒用）。
//! 獨立一個檔：真的叫 Claude Code 的測試平常不跑，判斷對不對由 `claude_keeper.rs` 拿每一種原因驗。

use foreman::claude_keeper::{IDLE_HEAD, READY_HEAD};

/// `said` 是控制程式印的全部。還在等回 `None`；最後一句是「AI 沒在跑」、又不是正在驗的，回那一句。
/// 後面又印了「可以跑了」的不算。兩種「正在驗」的開頭跟 `scripts/stage.sh` 的 `CHECKING` 同一組。
pub fn gave_up(said: &str) -> Option<&str> {
    let last = (said.lines()).rfind(|l| l.contains(IDLE_HEAD) || l.contains(READY_HEAD))?;
    let (_, what) = last.split_once(IDLE_HEAD)?;
    let checking = ["正在驗 Claude Code", "另一個驗 Claude Code 正在跑"];
    (!checking.iter().any(|c| what.starts_with(c))).then_some(last)
}
