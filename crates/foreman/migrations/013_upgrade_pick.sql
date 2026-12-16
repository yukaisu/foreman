-- 資料檔第 13 版：改版工作裡拿不準的那件，你在核准之前選了哪個做法。
-- 只在 upgrade_items 加一欄，不動既有的資料。要退回舊版程式：用升級前的備份。
-- 合併之後這個檔不能再改。

-- picked 是選的做法代號（choices 裡那個做法的 key）；沒選是 NULL。只有判成拿不準（verdict = 'unsure'）的才能有值；
-- check 那格寫新判斷時同一句清成 NULL（新答案的代號可能是別的意思）。
ALTER TABLE upgrade_items ADD COLUMN picked TEXT CHECK (picked IS NULL OR verdict = 'unsure');
