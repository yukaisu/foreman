-- 資料檔第 25 版：專案登記「改了哪裡先跑哪幾種檢查」，與查過跑不跑得起來沒有（foreman project check）。
-- 登記內容（路徑、遠端、主分支、檢查腳本、先跑哪種）一變，check_* 三欄就清空、要重查（writer.rs 的 set_project）。
-- 只加欄位、不補舊資料：升級前登記的專案都是「還沒查」，查過才開得了工作。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

-- 改到哪些路徑先跑哪幾種，JSON 陣列 [{"paths": […], "run": […]}]；空的是沒登記，全跑。
ALTER TABLE projects ADD COLUMN pick TEXT CHECK (pick IS NULL OR json_valid(pick));
-- 空的是還沒查；passed 是可以開工作，failed 是查過、還不能。
ALTER TABLE projects ADD COLUMN check_state TEXT CHECK (check_state IN ('passed', 'failed'));
-- 查到什麼：缺哪幾樣、跑多久、幾個測試、跳過哪幾個（JSON，長相見 store/probe.rs 的 Found）。
ALTER TABLE projects ADD COLUMN check_found TEXT CHECK (check_found IS NULL OR json_valid(check_found));
ALTER TABLE projects ADD COLUMN check_at INTEGER;
