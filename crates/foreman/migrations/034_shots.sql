-- 資料檔第 34 版：圖是哪一種。示意圖（做之前畫的）與改完的畫面（做完拍的）共用一張表、版號一起往上數，
-- 所以圖的網址不變；查「最新一版示意圖」的都要加 kind = 'mockup'，算下一版版號的看全部。
-- 會再長的字不寫 CHECK，由寫入的程式照 foreman_core::said 的 MOCKUP、SHOTS 寫（同檔檔頭）。
-- 預設 mockup：升級前只有示意圖。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE mockups ADD COLUMN kind TEXT NOT NULL DEFAULT 'mockup';
