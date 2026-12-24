-- 資料檔第 31 版：PR 那一版是不是控制程式自己最後做出來的那一版（1 是）。等檢查過的那一刻比，寫在同一筆；
-- 〔做到好〕靠它認出「分支被倒回更早推的一版」（store/grant.rs 的 through_stop）。
-- 預設 0＝沒確認過，當成不是最新：原本的 PR 開著〔做到好〕也停下等人按，不會自己合。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE prs ADD COLUMN latest INTEGER NOT NULL DEFAULT 0 CHECK (latest IN (0, 1));
