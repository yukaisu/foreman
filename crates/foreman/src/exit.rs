//! `foreman run` 與 `foreman service` 的結束碼，只在這裡寫數字。
//!
//! 為什麼集中：裝成服務時，服務檔寫著「哪些結束碼不要重起」（`cmd_service.rs` 從這裡組），
//! 要跟 `run` 實際回的同一份；`run` 裡改回寫死的數字，`tests/exit_codes_one_place.rs` 會紅，
//! 這裡的數字被改，`tests/service_unit.rs` 比 `RestartPreventExitStatus=2 3` 那列會紅。
//! `job` 其他回 2 的地方不關服務的事，沒有搬過來；只有拿不到寫入權的 3（`cmd_job::code`）用這裡的。

/// 做完了：`run` 收到停止訊號、做完這一輪停下；`service` 照做了。
pub const OK: u8 = 0;

/// `service` 沒照做：服務檔被手改過或不是它寫的、裝了但沒起來、要拿掉的服務檔不在。
pub const NOT_DONE: u8 = 1;

/// 參數或檔案錯了（幾個錯一起印）。重起一百次結果一樣，服務檔寫成不重起。
pub const BAD_INPUT: u8 = 2;

/// `service` 叫系統指令失敗、再問一次狀態也不是要的樣子。數字跟 `BAD_INPUT` 一樣，名字分開是讓讀的人知道原因不同。
pub const SYSTEM_FAILED: u8 = 2;

/// 另一支程式正握著資料檔的寫入權。服務檔寫成不重起：多半是有人在終端機手動跑，服務不該自己搶回去。
pub const BUSY: u8 = 3;

/// 巡查裡寫資料檔的那一半停了。重起一次（重新開資料檔）通常就好，服務檔會重起。
/// 75 是 Linux 慣例的「暫時失敗，等一下再試」（`EX_TEMPFAIL`），系統紀錄裡顯示成 `75/TEMPFAIL`。
pub const TRY_AGAIN: u8 = 75;
