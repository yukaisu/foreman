//! 工人：替一件工作看著一個 AI 做一格的小程式（`foreman worker <執行資料夾>`），跟控制程式是分開的兩支，
//! 控制程式當掉、重啟時工人不跟著死。
//!
//! 兩邊只靠執行資料夾裡的檔傳話，不開連線（控制程式是會重啟的程式，工人不用管它在不在）：
//! - `order.json`（派工單）：控制程式寫好才起工人，工人只讀。
//! - `beat.json`（回報）：工人定時整檔換掉，「我還活著、AI 在不在、AI 最後一次有輸出是幾點」。
//! - `result.json`（結果）：工人只寫一次；已經在就不再叫 AI。
//! - `ai-stderr.log`：AI 的錯誤輸出，查問題用，接在後面寫、不蓋掉前一次的。
//! - `say/`、`heard.json`、`ai-said.jsonl`：你說的話（控制程式寫）、AI 讀到了哪幾句、AI 說的話（工人寫），見 `chat.rs`。
//! - `account-switches.jsonl`：AI 做到一半登入換成哪個帳號、幾點讀到的（工人寫），沒換過沒有這個檔，見 `account_switch.rs`。
//! - `asks.jsonl`（派工單帶 `guard` 才有）：AI 每次要用工具問准不准、工人怎麼回，一行一次，只接在後面（`crate::guard`）。
//! - `helpers.jsonl`（派過小幫手才有）：這次執行派的每個小幫手開始與結束，見 `helpers.rs`。
//! - `changes.json`、`changes/`（派工單要取回改動才有）：這一格 AI 改了哪些檔的清單，與新增、改過的檔各一份（`collect.rs`）。
//!
//! 執行資料夾的上層另有每件工作一個的 `j<工作>-talks.json`（對話編號紀錄檔，只有工人寫，見 `talks.rs`）
//! 與 `j<工作>-base/`（取回改動時拿來比的底，只有工人寫，見 `collect.rs`）；
//! AI 本身在另一個每件工作一個的資料夾做事（派工單的 `ai.cwd`，控制程式放在 `<資料檔名>-work/j<工作>/`）。
//!
//! 過不過只看 AI 交的那一筆結果行，不看 AI 的結束碼；AI 是被別人砍掉的就不寫結果。
//! 工人的結束碼（下面三個常數）只給人查紀錄看，控制程式不靠它判斷：它看的是「有沒有結果檔」。
//!
//! 「被砍」怎麼認由啟動 AI 的那一塊決定（`launch::Launcher::killed`）：假 AI 只認被訊號殺死；
//! Claude Code 收到 SIGTERM 是自己用結束碼 143 結束、不交結果（2026-12-10 實測，官方文件同），
//! 所以 `claude.rs` 把 143 也算被砍。整組被系統收時工人也一起死了，不受影響。
//!
//! - `message`：三種訊息的長相與讀寫。
//! - `line`：假 AI 的行格式：AI 的一行輸出是哪一種；送進 AI 輸入的那一行怎麼組與解。
//! - `launch`：「怎麼啟動 AI」那一塊，工人本體只認它；換一種 AI 換這裡。
//! - `handbook`：派工那一刻從手冊讀「怎樣算做好」，換進提示詞的記號。
//! - `lessons`：專案登記的教訓檔（以前踩過的坑）：哪幾格給、怎麼讀、怎麼放進 AI 資料夾。
//! - `lead`：叫統籌工作的 AI 起來看：題目印什麼、交回的換成哪件事。
//! - `claude`：真的 Claude Code 的啟動參數、行格式與被砍判定。
//! - `talks`：對話編號紀錄檔。
//! - `chat`：工人那一側的「你說的話」：送插話進 AI 輸入、記讀到了哪幾句、AI 說的話與在做什麼。
//! - `helpers`：數這次執行派了幾個小幫手、哪幾個還沒回來，記進 `helpers.jsonl`。
//! - `account_switch`：AI 做事期間看登入有沒有換成別的帳號，換了記一行。
//! - `collect`：「怎麼取回 AI 的改動」那一塊，工人本體只認它；換一種取回的做法換這裡。
//! - `outputs`：產出資料夾：名字怎麼取、暫存處在哪、巡查怎麼把工人複製的檔放進去。
//! - `compare`：AI 說「過」時，拿它交的改檔清單對取回的清單；對不上工人先補正一輪、再錯停下等人。
//! - `decoy`：起 AI 前最後一關：環境沒有像金鑰的變數、`gh` 會讀到的誘餌登入寫好了。
//! - `proof`：AI 逐條判完成條件時寫的證據是不是空的、說跑過的指令有沒有真的跑過。
//! - `sort`：審查的 AI 把使用者說過的話分類：分齊了沒、合不合規矩、換回是哪一句。
//! - `polish`：說明卡不合格時請 AI 改：什麼時候問、問幾次、收哪一張。
//! - `queue`：看電腦放行：好幾件的重步驟同時要起時誰先起、隔多久起一件。
//! - `checkup`：查停下原因的 AI：準備紀錄、派工單、讀答案。
//! - `run`：工人本體。
//! - `fake_ai`：測試用的假 AI（`foreman fake-ai`），指令表寫在它的檔頭。
//! - `name`：工人在系統裡的名字，只在這裡組。
//! - `service`：叫系統（使用者層 systemd）起、收、強制砍工人，列出活著的。
//! - `watch`：控制程式那一側：起工人、收結果與回報、工人不見了或卡住時確認停了再重派。

pub mod account_switch;
pub mod chat;
pub mod checkup;
pub mod claude;
pub mod collect;
pub mod compare;
pub mod decoy;
pub mod editor;
pub mod fake_ai;
pub mod gate;
pub mod gave;
pub mod handbook;
pub mod helpers;
pub mod launch;
pub mod lead;
pub mod lessons;
pub mod line;
pub mod message;
pub mod name;
pub mod outputs;
pub mod parts;
mod polish;
pub mod prevent;
pub mod proof;
pub mod queue;
pub mod quote;
pub mod repeat;
pub mod run;
pub mod service;
pub mod settle;
pub mod sort;
pub mod stall;
pub mod talks;
pub mod watch;

/// AI 那份最上層放給使用者看的檔的資料夾（截圖、報告）：AI 說這格做完時工人複製出來、巡查放進產出資料夾（`outputs.rs`）。
/// 跟 `FROM_USER` 都寫進兩份的 `.git/info/exclude`（`workspace::ensure_excluded`），不進提交、不用列進改檔清單。
pub const TO_USER: &str = "foreman-to-user";
/// AI 那份最上層放控制程式給 AI 看的檔的資料夾（最新一版示意圖在它底下的 `mockups/`）：工人起 AI 前放。
pub const FROM_USER: &str = "foreman-from-user";
/// `FROM_USER` 底下放「這次的改動」的檔（審程式、交接那兩格開始前工人寫，`run.rs` 的 `before_ai`）。
pub const CHANGES_FILE: &str = "changes.txt";
/// `FROM_USER` 底下放前面幾格給使用者看的檔的資料夾（產出資料夾最上層的檔的副本）。
pub const GIVEN_DIR: &str = "outputs";
/// `FROM_USER` 底下放最近一次拍的改完的畫面的資料夾。
pub const SHOTS_DIR: &str = "shots";
/// `FROM_USER` 底下那份專案以前踩過的坑（專案登記過才有，`lessons.rs`）。
pub const LESSONS_FILE: &str = "lessons.md";
/// `FROM_USER` 底下那份這條主線現在定過的事的全文（最後一格要交代去處時才有，`lessons.rs` 的 `put_settled`）。
pub const SETTLED_FILE: &str = "定過的事.md";

/// 工人正常結束：結果寫好了（含「沒做完」），或結果本來就在。
pub const EXIT_OK: u8 = 0;
/// 結果寫不進去。控制程式看到的是「工人不在了、沒有結果」，會重派。
pub const EXIT_WRITE_FAILED: u8 = 1;
/// AI 被別人砍掉（訊號，或 Claude Code 的 143），刻意不寫結果，讓控制程式重派。
pub const EXIT_KILLED: u8 = 3;
