-- 資料檔第 81 版：每日整理同一天按的〔現在就想試〕攢成一件（store/digest.rs），一件工作要能對到好幾則。
-- 主鍵從 job_id 換成 (job_id, date, key)；多兩欄：
--   quote  這一則的引用區塊內文（開或加進去的當下由 digest::brief 組的那段），幾則合成一件時靠它重組說明；
--          這一版之前開的沒有，留空，那種的不再攢別的進去。
--   gather 這一則是不是按〔現在就想試〕開的或加進去的（1）；按〔變成工作〕開的是 0，那種不攢。
-- SQLite 換主鍵只能整張表重建，結構與搬資料放同一號；原本的列原樣搬過去，一列不刪。
-- 這張表只有每日整理的按鈕會寫，整張重建在升級那筆交易裡，幾十列以內，不會卡住別的寫入。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

CREATE TABLE digest_jobs_new (
  job_id INTEGER NOT NULL REFERENCES jobs(id),
  date   TEXT NOT NULL,
  key    TEXT NOT NULL CHECK (key <> ''),
  url    TEXT NOT NULL,
  quote  TEXT,
  gather INTEGER NOT NULL DEFAULT 0 CHECK (gather IN (0, 1)),
  PRIMARY KEY (job_id, date, key)
) STRICT;
INSERT INTO digest_jobs_new (job_id, date, key, url) SELECT job_id, date, key, url FROM digest_jobs;
DROP TABLE digest_jobs;
ALTER TABLE digest_jobs_new RENAME TO digest_jobs;
