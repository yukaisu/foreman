//! `foreman run`、`foreman service`、`foreman selfcheck`、`foreman backup`、`foreman table walk`、`foreman claude-check`、`foreman web` 與指令入口（`cli.rs`）的結束碼，只在這裡寫數字。
//!
//! 為什麼集中：裝成服務時，服務檔寫著「哪些結束碼不要重起」（`cmd_service.rs` 從這裡組），
//! 要跟 `run` 實際回的同一份；`run` 裡改回寫死的數字，`tests/exit_codes_one_place.rs` 會紅，
//! 這裡的數字被改，`tests/service_unit.rs` 比 `RestartPreventExitStatus=2 3` 那列會紅。
//! `job` 其他回 2 的地方不關服務的事，沒有搬過來；只有拿不到寫入權的 3（`cmd_job::code`）用這裡的。

/// 做完了：`run` 收到停止訊號、做完這一輪停下；`service` 照做了。
pub const OK: u8 = 0;

/// `service` 沒照做：服務檔被手改過或不是它寫的、裝了但沒起來、要拿掉的服務檔不在。`web` 沒照做：控制程式沒開、資料檔還不在。
/// `backup put-back`：有放不回來、這次沒放成的。
pub const NOT_DONE: u8 = 1;

/// `selfcheck` 沒過：這一版不能換上去（改版失敗、工作變少、還沒結束的工作讀不回來、還沒做的事讀不懂、資料檔比這一版新）。
/// 重跑結果一樣。數字跟 `NOT_DONE` 一樣，名字分開是讓讀的人知道原因不同。
pub const NOT_PASSED: u8 = 1;

/// 參數或檔案錯了（幾個錯一起印）。重起一百次結果一樣，服務檔寫成不重起。
pub const BAD_INPUT: u8 = 2;

/// `service` 叫系統指令失敗、再問一次狀態也不是要的樣子。數字跟 `BAD_INPUT` 一樣，名字分開是讓讀的人知道原因不同。
pub const SYSTEM_FAILED: u8 = 2;

/// 另一支程式正握著資料檔的寫入權。服務檔寫成不重起：多半是有人在終端機手動跑，服務不該自己搶回去。
/// `backup put-back` 碰到控制程式開著也回這個。
pub const BUSY: u8 = 3;

/// 巡查裡寫資料檔的那一半停了。重起一次（重新開資料檔）通常就好，服務檔會重起。
/// `selfcheck` 沒試成（副本寫不出來、另一個試跑正在跑）也回這個：等一下再跑可能就好。
/// `backup` 沒做成（放備份的硬碟沒接上、寫不進去、滿 10 分鐘沒好、另一個備份正在跑、副本檢查沒過）同樣回這個；
/// 它另外只會回 `OK`（做好）與 `BAD_INPUT`（參數或原檔錯、工作裡的 AI 下的）。
/// 75 是 Linux 慣例的「暫時失敗，等一下再試」（`EX_TEMPFAIL`），系統紀錄裡顯示成 `75/TEMPFAIL`。
pub const TRY_AGAIN: u8 = 75;

/// 舊版的 `run --ai claude` 沒有驗過、能用的 Claude Code 時回這個。現在的 `run` 不回：網頁照開、只停 AI（`claude_keeper.rs`）。
/// 留著是為了退回舊版程式：服務檔不會跟著變，少了「78 不重起」那一條，舊版會連續重起、每次都花額度驗一輪。
/// 78 是 Linux 慣例的「設定有問題」（`EX_CONFIG`）。
pub const CLAUDE_UNTESTED: u8 = 78;

/// `table walk`：表不合格（跟 `table check` 的 1 同義）。數字跟 `NOT_DONE` 一樣，名字分開是讓讀的人知道原因不同。
pub const TABLE_BAD: u8 = 1;

/// `table walk`：程式自己對不上（剛凍結的讀不回來、`decide` 拒絕了該收的事、走到上限）。
/// 數字跟 `BUSY` 一樣，名字分開是讓讀的人知道原因不同；`table walk` 不碰資料檔，不會跟 `BUSY` 同時出現。
pub const OUT_OF_STEP: u8 = 3;
