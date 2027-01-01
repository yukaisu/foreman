-- 資料檔第 62 版：查停下原因那一列（057 的 checkups）多三欄，給「暫時的失敗隔一段時間再派」與「查的這一套自己一直沒查成」的頁頂提醒用。
-- next_at：連不上 AI 伺服器、撞額度、起查的工人時系統回錯，而且停下還沒滿 30 分鐘時改回 todo，到這個時間才再派；其他時候是空的。
-- tries：派出去幾次（記 running 那一下加一；重開時認回自己起的工人不加）。
-- fault：沒查出來（gave_up）是誰的原因：own＝查的這一套自己（查的 AI 起來了卻沒交出能用的答案、整理紀錄出錯），
--        outside＝外面的原因（排不上、斷線或撞額度滿 30 分鐘、找不到那次、工人被外面砍掉）。只有 gave_up 有值。
--        這一版之前記下的 gave_up 是空的：那時沒分是誰的原因，頁頂提醒不算它們（store/snap.rs 的 checkups_failing）。
-- 只在一張表加三個可空或有預設值的欄，不重寫資料。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。
-- 合併之後這個檔不能再改。

ALTER TABLE checkups ADD COLUMN next_at INTEGER;
ALTER TABLE checkups ADD COLUMN tries INTEGER NOT NULL DEFAULT 0;
ALTER TABLE checkups ADD COLUMN fault TEXT CHECK (fault IN ('own', 'outside'));
