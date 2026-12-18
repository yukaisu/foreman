-- 資料檔第 18 版：放棄的工作的收尾（關 PR、推還沒推的、刪兩份資料夾）做到哪。一件工作一列。
-- 排進來：工作從別的去處變成放棄的那一筆寫入，同一筆交易寫一列 todo（store/apply.rs 的 write）。
-- state：todo＝等下一輪派、running＝收尾工人在做、retry＝連不上或沒登入，隔一段時間再派、done＝收完、
--        stuck＝再試也一樣（分岔、提交不在你 repo），停下、detail 寫自己刪的指令、skipped＝工作不再是放棄（防著之後做復原）。
-- detail：給人看的那句（收了什麼、卡在哪、刪除指令、最後一次連不上的錯）。
-- at：最後一次改狀態的時間；retry 隔多久再派、running 做太久都從這裡算。
-- 不放 jobs：收尾狀態變了不該讓工作的版本號動（002 的規矩）。這一版之前就放棄的工作不補列。
-- 只建一張新表、不動既有表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

CREATE TABLE tidies (
  job_id INTEGER PRIMARY KEY REFERENCES jobs(id),
  state  TEXT NOT NULL CHECK (state IN ('todo', 'running', 'retry', 'done', 'stuck', 'skipped')),
  detail TEXT,
  at     INTEGER NOT NULL
) STRICT;
