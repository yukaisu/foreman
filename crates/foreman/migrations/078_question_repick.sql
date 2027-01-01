-- 資料檔第 78 版：AI 問的每一題多記三樣，給「到期照建議做掉的題事後能改選」用。
-- why：AI 寫的為什麼建議這個選項，一句；畫面列在選的答案下面。AI 沒寫是空的。
-- redo：AI 寫的「改選另一個時要重做哪一段」，20 字內；畫面寫「會重做：…」。AI 沒寫是空的，畫面只寫會回到哪一步。
-- was：改選前的答案（選項的 key）。第一次改選時寫照預設答的那個，之後再改不蓋掉；有值就是改選過（store/apply.rs 的 repick）。
-- 不補舊資料：升級前就存著的題三欄都空，照預設答掉的照樣列得出來、能改選，只是沒有「為什麼」那句。
-- 要退：舊版程式讀不到這三欄也照常答題，但舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。
ALTER TABLE questions ADD COLUMN why TEXT;
ALTER TABLE questions ADD COLUMN redo TEXT;
ALTER TABLE questions ADD COLUMN was TEXT;
