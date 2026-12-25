-- 資料檔第 35 版：專案登記「以前踩過的坑記在哪份檔」，寫方向、寫計畫、實作、審查的 AI 開工時拿得到一份（worker/lessons.rs）。
-- 只加欄位、不補舊資料：升級前登記的專案都是「沒登記」，AI 的題目跟以前一樣。
-- 改了它不清 check_*：跟專案跑不跑得起來無關。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

-- 本機的絕對路徑，通常在 repo 外面；空的是沒登記。
ALTER TABLE projects ADD COLUMN lessons TEXT CHECK (lessons IS NULL OR lessons LIKE '/%');
