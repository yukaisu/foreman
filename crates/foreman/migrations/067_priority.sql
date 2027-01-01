-- 資料檔第 67 版：使用者在工作面板把一件工作標成「優先」（網頁〔標優先〕）。一件最多一列，有列就是標了。
-- 巡查排等電腦的隊伍時，標了的排在沒標的前面（worker/queue.rs 的 `before`）；排隊本身照舊只放記憶體。
-- 不讓工作的版本號加一（跟 snoozes 一樣是使用者自己的排法）。重新開啟接回原本那件時同一筆刪掉（store/reopen.rs）。
-- 只加新表、不補舊資料。合併之後這個檔不能再改；退版要用升級前的備份（舊版程式碰到新版號會拒開）。
CREATE TABLE priority (
  job_id INTEGER PRIMARY KEY REFERENCES jobs(id),
  at     INTEGER NOT NULL                          -- 標的時間
) STRICT;
