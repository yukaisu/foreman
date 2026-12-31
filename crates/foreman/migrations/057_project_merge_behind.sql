-- 資料檔第 57 版：專案登記「主分支往前走、跟這件沒衝突時照合，不併主分支重等檢查」（engine/program/github/merge.rs 第 7 步）。
-- 只加欄位、不補舊資料：升級前登記的專案都是關，合併照舊。打開只收使用者本人下的（store/writer.rs 的 set_project）。
-- 改了它不清 check_*：查專案查的是跑不跑得起來，跟合併時要不要先併主分支無關。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE projects ADD COLUMN merge_behind INTEGER NOT NULL DEFAULT 0 CHECK (merge_behind IN (0, 1));
