-- 資料檔第 14 版：改版時 AI 正在跑、判斷後動過的舊工作，停下之後由另一件「補判」改版工作再判一輪。
-- 只加兩個欄位，不動既有的資料。要退回舊版程式：用升級前的備份。
-- 合併之後這個檔不能再改。

-- again_of：這件改版工作是補判，補的是哪一件改版工作；一般改版是 NULL。
ALTER TABLE upgrades ADD COLUMN again_of INTEGER REFERENCES upgrades(job_id);

-- again：這件要再判一輪（1）。apply 那格照判斷換的同一筆寫入裡記：列出時 AI 正在跑的（outcome = 'running'，
-- 012 寫的「不給 AI 判」從這一版起改成「等它停下由補判再判」）與判斷後動過、沒換的（moved 裡原因是
-- 「判斷後動過，沒換」那種）。補判自己留下的不記（只補判一輪）。
ALTER TABLE upgrade_items ADD COLUMN again INTEGER NOT NULL DEFAULT 0 CHECK (again IN (0, 1));
