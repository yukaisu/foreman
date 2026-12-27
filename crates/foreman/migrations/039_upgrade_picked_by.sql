-- 資料檔第 39 版：改版工作拿不準的那件，做法是誰選的。1 是編輯器裡的 AI 替使用者選的；沒選、使用者自己選的是 0。
-- 升級前選好的一律算使用者選的（以前只收使用者本人）。通知、報告照它寫是誰選的；編輯器裡的 AI 不能改使用者選過的。
-- 只加一欄。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。
ALTER TABLE upgrade_items ADD COLUMN picked_by_editor INTEGER NOT NULL DEFAULT 0 CHECK (picked_by_editor IN (0, 1));
