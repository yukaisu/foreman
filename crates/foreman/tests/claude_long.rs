//! 一格真的 AI 連跑兩小時：控制程式不會把它當成卡住收掉、不會重派，做完照常收結果；第 90 分鐘派去看的 AI 判它沒卡住。
//!
//! 為什麼另開一個檔：tests/claude_real.rs 整支是合併前要跑的（驗收指令跑它全部），這支要兩個多小時，不放進去。
//! GitHub 上不跑（`#[ignore]`）：要這台機器的訂閱登入，約 15 次最便宜模型的呼叫，加一次看卡住的 AI。
//! 誰在什麼時候跑：改到工人回報、巡查續期與過期、步驟表時限、看 AI 有沒有卡住的人，或想確認新版 Claude Code 撐得住長時間的人，在本機跑
//!   PATH="$HOME/.local/bin:$PATH" cargo test --locked -p foreman --test all claude_long:: -- --ignored --nocapture
//! （模型換成別的用環境變數 FOREMAN_TEST_MODEL。）跟 tests/claude_real.rs 共用一份 Claude Code 版本紀錄，
//! 沒有驗過的版本時 `foreman run --ai claude` 會先在背景跑一輪 `foreman claude-check`，過了才起 AI。
//!
//! 邊界：控制程式、工人、使用者層 systemd、Claude Code、模型、看卡住的 AI 都是真的；步驟表照正式的樣子不寫時限
//! （`claude_stage/mod.rs`），第 90 分鐘真的會派另一個 AI 看它有沒有卡住。AI 用 Bash 前景跑 14 次 `timeout 590 tail -f /dev/null`、每次之後記一行時間
//! （不用 `sleep 590`：Claude Code 2.1.347 的 Bash 工具會擋單獨一行的長 sleep，AI 也不肯繞過去）。
//! 判：只有一次執行、起訖相差至少兩小時、結果是過、帳號欄有值、`times.txt` 有 14 行，
//! 控制程式印的沒有「工人不見」「強制砍」「對不上收掉」「收不掉停下」；看卡住的表至少一列做滿 90 分鐘那種看完了，
//! 沒有一列判卡住或看不出來、沒有一列滿 3 次。看的 AI 判錯時這支失敗，訊息分開寫判錯、沒看成、一次都沒派出去。
//! `times.txt` 少於 14 行是 AI 沒照題目做（不是控制程式的錯），這支照樣失敗，訊息寫「沒驗成、重跑」。
//! 中途撞額度：AI 會停下、工作變成等你，這支失敗並貼出現場；看 ai-stderr.log 與結果檔分得出是額度，等重置後重跑。
//! 保護不到：比兩個多小時更長；中途被切帳號工具換帳號（碰到就多驗到一件事，結果照樣判）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod claude_stage;
mod engine_common;
mod store_common;
mod worker_common;

use claude_stage::Stage;
use foreman::store::read::Reader;
use foreman::store::stall::{Ring, State};
use foreman::worker::stall::Look;
use std::time::Duration;

/// 幾次、每次等幾秒：14 × 590 = 8,260 秒，超過兩小時 1,060 秒。每次 590 秒，比 Bash 工具的上限（600 秒）短。
const ROUNDS: usize = 14;
const WAIT_SECS: u64 = 590;

/// 至少要跑多久才算驗到（毫秒）。
const AT_LEAST_MS: i64 = 2 * 3600 * 1000;

/// 等它做完的上限：題目本身 2 小時 18 分，留到 3 小時半給機器忙、AI 中間多想的時候。驗 Claude Code 不算在內（`Stage::run` 已經等過）。
const WAIT: Duration = Duration::from_secs(3 * 3600 + 1800);

#[test]
#[ignore = "要訂閱登入、會用訂閱額度、要兩個多小時；見檔頭"]
fn one_step_runs_two_hours_without_being_taken_as_stuck() {
    let stage = Stage::new("long");
    let prompt = format!(
        "這是在檢查這台電腦的 Claude Code 能不能連續做很久。照順序做 {ROUNDS} 輪，每一輪用 Bash 工具在前景執行一次 \
         `timeout {WAIT_SECS} tail -f /dev/null; date +%s >> times.txt`（Bash 工具的 timeout 參數設成 600000，\
         每輪會等將近 10 分鐘，這是正常的）。一輪一次，不要放到背景、不要把好幾輪合併成一次、不要縮短秒數。\
         {ROUNDS} 輪都做完回報過。"
    );
    let job = stage.open(&prompt);
    let run = stage.run();
    stage.wait_done_within(job, WAIT);
    let _ = run.stop();
    let scene = stage.scene(job);
    println!("{scene}");
    let rows = stage.rows(job);
    let times = std::fs::read_to_string(stage.work(job).join("times.txt")).unwrap_or_default();
    let lines = times.lines().filter(|l| !l.trim().is_empty()).count();
    // 先判看的 AI：它判卡住會停掉重做（下面「重派過」也會紅），這裡先寫清楚是它判錯。
    let reader = Reader::open(&stage.db).unwrap();
    let looks: Vec<_> = (rows.iter())
        .flat_map(|r| reader.stall_checks(job, r.run).unwrap())
        .collect();
    let wrong: Vec<_> = (looks.iter())
        .filter(|c| matches!(c.look, Some(Look::Stuck | Look::Unsure)) || c.state == State::Capped)
        .collect();
    assert!(
        wrong.is_empty(),
        "看的 AI 把正常在做的判成卡住或看不出來，看 stall_checks 那幾列：{wrong:?}\n{scene}"
    );
    let long: Vec<_> = looks.iter().filter(|c| c.key.ring == Ring::Long).collect();
    assert!(
        !long.is_empty(),
        "沒驗到看的 AI（一列都沒排），重跑：{looks:?}\n{scene}"
    );
    assert!(
        long.iter().any(|c| c.state == State::Done),
        "看的 AI 沒看成：{:?}\n{scene}",
        long.iter()
            .map(|c| c.why.as_deref().unwrap_or(""))
            .collect::<Vec<_>>()
    );
    assert!(
        lines >= ROUNDS,
        "沒驗成：AI 沒照題目做（times.txt 只有 {lines} 行），重跑\n{scene}"
    );
    assert_eq!(rows.len(), 1, "重派過：\n{scene}");
    let row = &rows[0];
    assert_eq!(row.result.as_deref(), Some("passed"), "{scene}");
    let took = row.ended_at.unwrap() - row.started_at;
    assert!(
        took >= AT_LEAST_MS,
        "只跑了 {} 秒，不到兩小時：\n{scene}",
        took / 1000
    );
    assert!(row.account.is_some(), "帳號欄空著：\n{scene}");
    for bad in ["工人不見", "強制砍", "對不上收掉", "收不掉停下"] {
        assert!(!scene.contains(bad), "控制程式印了「{bad}」：\n{scene}");
    }
    println!(
        "一格連跑 {} 小時 {} 分：只有一次執行、沒有因為沒回報被收掉、沒有重派，結果是過",
        took / 3_600_000,
        took % 3_600_000 / 60_000
    );
}
