//! foreman-core：控制程式裡「只看輸入算答案」的那一半。
//!
//! 這個 crate 不碰檔案、時鐘、資料庫、程序；要讀檔的事由 `foreman` 讀好再把內容傳進來。
//! 能用哪些外部套件由 `crates/foreman/tests/core_deps.rs` 的短名單管，
//! 標準函式庫用到哪些由 `tests/no_outside_world.rs` 的短名單管。
//! `table` 讀步驟表、查錯；`decide` 照表算一件工作下一步怎麼走；
//! `check_report` 讀檢查腳本的回報（共幾個、哪幾個紅）；
//! `check_run` 判一輪檢查是過、退回給 AI 還是停下（紅了單獨重跑、不穩第二次就停、零個測試不算過）；
//! `criteria` 是完成條件（怎樣算做完）的型別與一條條件長怎樣才收；
//! `handbook` 認得提示詞裡的手冊記號、從手冊的檔找出那一段換進去；
//! `needs_you` 算一件工作要不要你出手、是哪一類；
//! `plan_gate` 算計畫會不會停下來給使用者看；
//! `said` 是好幾個地方共用的代號清單（AI 交哪幾種文字、哪幾句短句、提醒從哪來……）；
//! `progress` 算一件工作在進度條上走到哪一段；
//! `card` 是看板上一張卡的規則（類型、放哪一欄、AI 寫的說明合不合格）；
//! `place` 是一件工作放在哪（本週、以後……）；
//! `start` 算按過開始的工作能不能真的開始（要等的、最早時間）；
//! `snapshot` 把一份表連同它用到的檔凍結成一份帶指紋的內容、讀回來驗；
//! `switch` 檢查一件舊工作換到步驟表另一版做不做得到、算出換過去的狀態；
//! `upgrade` 是改版工作：給 AI 的題目檔、AI 交的判斷過不過；
//! `recover` 算查停下原因的 AI 查完之後，程式要不要自己重跑停下的那一格。

pub mod actions;
pub mod card;
pub mod check_report;
pub mod check_run;
pub mod criteria;
pub mod decide;
pub mod handbook;
pub mod needs_you;
pub mod place;
pub mod plan_gate;
pub mod progress;
pub mod recover;
pub mod said;
pub mod snapshot;
pub mod start;
pub mod switch;
pub mod table;
pub mod upgrade;
