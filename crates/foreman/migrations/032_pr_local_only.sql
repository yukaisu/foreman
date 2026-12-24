-- 資料檔第 32 版：PR 那一版的檢查是不是靠這台電腦的結果判過的（1 是：GitHub 沒把那一版的檢查跑完）。等檢查過的那一刻寫在同一筆；
-- 首頁靠它在你按〔合併〕之前寫明（web/js/text.js 的 onlyHere）。只多講一句，不影響能不能合。
-- 預設 0＝不是或當時沒記：升級前就停在合併的那幾件不補，要看 PR 的留言。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE prs ADD COLUMN local_only INTEGER NOT NULL DEFAULT 0 CHECK (local_only IN (0, 1));
