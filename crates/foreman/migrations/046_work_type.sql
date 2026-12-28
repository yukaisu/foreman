-- 資料檔第 46 版：每件工作是哪一種（功能開發、修正錯誤、討論與選型、量測與實驗、文件與視覺產出）。
-- 只加欄位、不補舊資料；代號的清單在 foreman-core 的 card.rs，寫入前由程式比。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
ALTER TABLE jobs ADD COLUMN work_type TEXT;
