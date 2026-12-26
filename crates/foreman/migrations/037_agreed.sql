-- 資料檔第 37 版：記「你最近一次同意合併」與「解完衝突的那一版比它多了什麼」，解完、檢查過、審過就照那次同意自己合
-- （store/grant.rs 的 conflict_agreed）。
-- 只加欄位、不補舊資料：升級前同意過的都當沒有同意，解完衝突照舊停下等你按。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

-- 按〔合併〕或勾〔檢查過了就自己合〕時的那一版，與那時歷史、對話各寫到第幾筆。之後有人再按過什麼、說過什麼，這次同意就不算
-- （store/grant.rs 的 agreed）。
ALTER TABLE prs ADD COLUMN agreed_head TEXT;
ALTER TABLE prs ADD COLUMN agreed_seq INTEGER CHECK ((agreed_seq IS NULL) = (agreed_head IS NULL));
ALTER TABLE prs ADD COLUMN agreed_chat INTEGER CHECK ((agreed_chat IS NULL) = (agreed_head IS NULL));

-- 等檢查判綠時算的（engine/program/github/since_agreed.rs）：{from, at, main, places}；認不出來是空的。
ALTER TABLE prs ADD COLUMN resolved TEXT CHECK (resolved IS NULL OR json_valid(resolved));

-- 照那次同意自己過了合併那關的是哪一版。合併那格只在同意還算數時合它。
ALTER TABLE prs ADD COLUMN agreed_passed TEXT;

-- 這件跟主分支衝突過。只給首頁〔檢查過了就自己合〕那格決定還要不要顯示勾著，不影響過不過。
ALTER TABLE prs ADD COLUMN agreed_hit INTEGER NOT NULL DEFAULT 0 CHECK (agreed_hit IN (0, 1));
