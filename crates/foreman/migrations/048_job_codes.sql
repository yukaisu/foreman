-- 資料檔第 48 版：每件工作的編號（C1004 這種），沿用舊看板那套往下編。只加表，不補舊資料：
-- 已經開的由常駐程式開起來時補（store/codes.rs），要看舊看板編到哪，SQL 做不到。
-- 放另一張表：jobs 每改一次版本號都要加一，補號不該讓畫面以為工作動過。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
CREATE TABLE job_codes (
  job_id INTEGER PRIMARY KEY REFERENCES jobs(id),
  letter TEXT NOT NULL CHECK (letter IN ('C', 'T', 'M', 'P')), -- 改程式、討論、量測、規劃與寫文件
  num    INTEGER NOT NULL CHECK (num > 0),
  UNIQUE (letter, num)
) STRICT;
