-- 資料檔第 75 版：AI 問的每一題多記兩樣，決定這題能不能到期照預設答。
-- needs_you：AI 答的「要不要使用者動手、或答案是不是只有他知道」（1 要、0 不用）；AI 沒答是空的。
-- held_why：程式不讓這題到期照預設答的原因（store/picks.rs 的 held_why）：
--   undoable AI 標退不掉、needs_you AI 答要使用者動手、unmarked AI 沒答要不要動手、topic 討論時問的、
--   closing 寫交接或結論時問的、after_merge 合併之後問的、unknown 讀不到這次執行或步驟表。
--   有值的題，undoable 一律存 0（一直等你）；空的照 AI 標的 undoable 走。
-- 不補舊資料：升級前就存著的題兩欄都空，到期照原本的 undoable 走。
-- 要退：舊版程式讀不到這兩欄也照 undoable 走，但舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。
ALTER TABLE questions ADD COLUMN needs_you INTEGER CHECK (needs_you IN (0, 1));
ALTER TABLE questions ADD COLUMN held_why TEXT CHECK (held_why IN ('undoable', 'needs_you', 'unmarked', 'topic', 'closing', 'after_merge', 'unknown'));
