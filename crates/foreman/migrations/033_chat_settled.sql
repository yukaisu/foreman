-- 資料檔第 33 版：你在〔對話〕說的那句，你說不用做了的時間（合併卡上按〔這幾句不用了，合併〕）。空的是沒說過不用。
-- 填了之後任何 AI 都不會再收到那句，也不再擋合併（store/chat.rs 的 unsent、store/apply.rs 的 words_left）。
-- 舊資料不補：升級前還沒有 AI 照做的話，停在合併時照樣列出來。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE chat ADD COLUMN settled_at INTEGER;
