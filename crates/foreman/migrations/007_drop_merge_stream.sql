-- 資料檔結構第 7 版：放棄原因、被併進哪件、主線名三欄，加上「有原因、有被併進哪件一定是放棄」的檢查。
-- 合併之後這個檔不能再改；要改結構就加下一號。
-- 原因放 jobs 自己的欄位、不放歷史表：讀不出狀態的工作也要給得出原因。
-- 舊列三欄都是 NULL（升級前就取消的舊工作沒有原因），不用補資料的一號。
-- 主線（stream）這號先加好，寫它的程式在下一條。
-- 「空白」的字：半形空白、tab、換行（\n、\v、\f、\r）、全形空白；跟 crates/foreman/src/store/mod.rs 的
-- BLANK 同一組，改一份要改另一份（tests/store_drop.rs 兩邊逐字比）。trim 只給一個參數時只去半形空白，所以展開寫。
ALTER TABLE jobs ADD COLUMN dropped_reason TEXT
  CHECK (dropped_reason IS NULL OR trim(dropped_reason, ' ' || char(9, 10, 11, 12, 13, 12288)) <> '');
ALTER TABLE jobs ADD COLUMN merged_into INTEGER REFERENCES jobs(id)
  CHECK (merged_into IS NULL OR merged_into <> id);
ALTER TABLE jobs ADD COLUMN stream TEXT
  CHECK (stream IS NULL OR trim(stream, ' ' || char(9, 10, 11, 12, 13, 12288)) <> '');

-- 不該出現的組合，寫入時當場拒絕。INSERT、UPDATE 兩個條件一模一樣，改一個要改另一個。
-- 第 2 條被第 1、3 條合起來包含（有被併進哪件就一定有原因、有原因就一定是放棄），留著當備援，
-- 照計畫的三條規矩逐條寫出來；測試只擋得到第 1、3 條。
-- 「併進的對象存在、沒放棄」不在這裡：存在由外鍵擋，沒放棄由程式在同一筆交易裡查（apply.rs）。
-- 之後的改版檔整張重建 jobs 時，這兩個也要建回來（跟 jobs_write_bumps_version、jobs_place_rules_* 一樣）。
CREATE TRIGGER jobs_drop_rules_update BEFORE UPDATE ON jobs
WHEN (NEW.dropped_reason IS NOT NULL AND NEW.place <> 'dropped')
  OR (NEW.merged_into IS NOT NULL AND NEW.place <> 'dropped')
  OR (NEW.merged_into IS NOT NULL AND NEW.dropped_reason IS NULL)
BEGIN
  SELECT RAISE(ABORT, '放棄原因、被併進哪件只能出現在放棄的工作上，被併進的一定有原因');
END;

CREATE TRIGGER jobs_drop_rules_insert BEFORE INSERT ON jobs
WHEN (NEW.dropped_reason IS NOT NULL AND NEW.place <> 'dropped')
  OR (NEW.merged_into IS NOT NULL AND NEW.place <> 'dropped')
  OR (NEW.merged_into IS NOT NULL AND NEW.dropped_reason IS NULL)
BEGIN
  SELECT RAISE(ABORT, '放棄原因、被併進哪件只能出現在放棄的工作上，被併進的一定有原因');
END;
