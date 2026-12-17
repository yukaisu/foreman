-- 資料檔第 17 版：檢查結果多記測的是哪一顆提交、是不是全套、有沒有改到檢查腳本、不穩那次第一次紅的輸出、這一格的結論。
-- head：跑檢查時控制程式那份的提交（跑前跑後核對過沒變），推上去之前拿來比「最近一次全套過的就是這一顆」。
-- full：1＝全套、0＝照步驟表 pick 只挑一部分。「跳過比上次多」只跟上一次全套的比；空的（這版之前的列）當成全套。
-- script_changed：這次改動有動到專案登記的檢查腳本（跑的是主分支那版）。
-- first_red：不穩那輪第一次跑輸出的最後 20 行，第二次不穩停下時引它。
-- outcome：passed、failed、stopped；「你看過、放行」只認停下（stopped）那次之後的重試。
-- 只加可空欄位、不補舊資料、不重寫表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE checks ADD COLUMN head TEXT;
ALTER TABLE checks ADD COLUMN full INTEGER CHECK (full IN (0, 1));
ALTER TABLE checks ADD COLUMN script_changed INTEGER CHECK (script_changed IN (0, 1));
ALTER TABLE checks ADD COLUMN first_red TEXT;
ALTER TABLE checks ADD COLUMN outcome TEXT CHECK (outcome IN ('passed', 'failed', 'stopped'));
