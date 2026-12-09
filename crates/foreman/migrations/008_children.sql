-- 資料檔結構第 8 版：子工作記得是父工作「哪一次執行開的、清單第幾件」，加上「同一批同一件只能有一件」。
-- 合併之後這個檔不能再改；要改結構就加下一號。
-- 舊列兩欄都是 NULL（這一版之前沒開過子工作），不用補資料的一號。
-- 一批子工作在同一筆寫入裡全部開好（crates/foreman/src/store/writer.rs 的 open_children），
-- 程式先查這一批開過沒；唯一索引是程式寫錯時的底線（tests/store_children_schema.rs 直接下 SQL 撞它）。
-- 之後的改版檔整張重建 jobs 時，這兩個觸發器與唯一索引也要建回來
-- （跟 jobs_write_bumps_version、jobs_place_rules_*、jobs_drop_rules_* 一樣，清單在 README 資料檔那節）。
ALTER TABLE jobs ADD COLUMN parent_run INTEGER CHECK (parent_run IS NULL OR parent_run >= 0);
ALTER TABLE jobs ADD COLUMN parent_index INTEGER CHECK (parent_index IS NULL OR parent_index >= 0);

CREATE UNIQUE INDEX jobs_child_once ON jobs(parent_job, parent_run, parent_index)
  WHERE parent_run IS NOT NULL;

-- 兩欄要同時有值或同時空；有值時 parent_job 也要有值。INSERT、UPDATE 兩個條件一模一樣，改一個要改另一個。
CREATE TRIGGER jobs_child_rules_update BEFORE UPDATE ON jobs
WHEN (NEW.parent_run IS NULL) IS NOT (NEW.parent_index IS NULL)
  OR (NEW.parent_run IS NOT NULL AND NEW.parent_job IS NULL)
BEGIN
  SELECT RAISE(ABORT, '子工作的 parent_run、parent_index 要同時有值或同時空，有值時一定有 parent_job');
END;

CREATE TRIGGER jobs_child_rules_insert BEFORE INSERT ON jobs
WHEN (NEW.parent_run IS NULL) IS NOT (NEW.parent_index IS NULL)
  OR (NEW.parent_run IS NOT NULL AND NEW.parent_job IS NULL)
BEGIN
  SELECT RAISE(ABORT, '子工作的 parent_run、parent_index 要同時有值或同時空，有值時一定有 parent_job');
END;
