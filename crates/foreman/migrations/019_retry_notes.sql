-- 資料檔第 19 版：程式格子在重試時網頁看得到卡在哪。
-- runs.retry：GitHub 那四格（推分支、開 PR、等自動檢查、合併）連續回錯第 2 次起，背景程式寫在執行資料夾的 retry.json 原文
--   （engine/program/message.rs 的 RetryNote）；巡查讀到新回報那一臂一起寫進來，檔不在寫空的。記帳欄，變了不加版本號。
-- tidies.tries：放棄後的收尾這一串連續記了幾次 retry；收好、卡住、不再放棄、重新排進收尾都歸零。
-- tidies.failing_since：這一串第一次記 retry 的時間；歸零時一起清掉。
-- tidies.next_at：記 retry 那刻算的下次派的時間（記的時間加 tidy_retry）；不是 retry 時是空的。
-- 只加可空或帶預設值的欄位、不補舊資料、不重寫表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；
-- 要退回舊版程式，用升級前的備份。合併之後這個檔不能再改。

ALTER TABLE runs ADD COLUMN retry TEXT;
ALTER TABLE tidies ADD COLUMN tries INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tidies ADD COLUMN failing_since INTEGER;
ALTER TABLE tidies ADD COLUMN next_at INTEGER;
