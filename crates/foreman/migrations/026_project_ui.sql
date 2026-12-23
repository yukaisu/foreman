-- 資料檔第 26 版：專案登記「哪些路徑算畫面」，小修改到這些就停下（tables/small-fix.toml 的 outside 那關）。
-- 只加欄位、不補舊資料：升級前登記的專案都是「沒登記」，走小修時會停下來要人登記一次，不當成沒有畫面。
-- 改了它不清 check_*：查專案查的是跑不跑得起來，跟哪些算畫面無關。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

-- JSON 陣列 ["web/", "static/app.css"]；空的是沒登記，[] 是這個專案沒有畫面。
ALTER TABLE projects ADD COLUMN ui_paths TEXT CHECK (ui_paths IS NULL OR json_valid(ui_paths));
