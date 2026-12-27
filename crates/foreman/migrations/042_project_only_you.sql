-- 資料檔第 42 版：專案登記「改到就一定要使用者本人按〔合併〕的檔」（only_you.rs；合併前那道在 engine/program/github/merge.rs）。
-- 只加欄位、不補舊資料：升級前登記的專案都是「沒登記」，合併照舊。
-- 改了它不清 check_*：查專案查的是跑不跑得起來，跟誰按合併無關。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

-- JSON 陣列 ["hooks/", "bin/wf*"]；空的是沒登記。
ALTER TABLE projects ADD COLUMN only_you TEXT CHECK (only_you IS NULL OR json_valid(only_you));
