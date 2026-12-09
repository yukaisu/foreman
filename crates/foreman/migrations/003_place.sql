-- 資料檔結構第 3 版：每件工作的去處、什麼時候換到這個去處、這次進本週後按過〔開始〕沒有，
-- 加上「去處、按過開始、狀態三樣不能對不上」的檢查。只改結構；舊列的值由 004 補。
-- 合併之後這個檔不能再改；要改結構就加下一號。
-- 去處放 jobs 自己的欄位、不放進 state：state 讀不出來的工作也要給得出去處。
-- 代號跟 foreman-core 的 place.rs、web/format/README.md「place 去處」那行一樣（測試各比一次）。
ALTER TABLE jobs ADD COLUMN place TEXT NOT NULL DEFAULT 'this_week'
  CHECK (place IN ('undecided', 'later', 'this_week', 'paused', 'done', 'dropped'));
ALTER TABLE jobs ADD COLUMN place_since INTEGER NOT NULL DEFAULT 0; -- 0 只出現在升級前的舊列，004 補成 created_at
ALTER TABLE jobs ADD COLUMN started INTEGER NOT NULL DEFAULT 0 CHECK (started IN (0, 1));

-- 不該出現的組合，寫入時當場拒絕（程式寫錯也存不進去）。INSERT、UPDATE 兩個條件一模一樣，改一個要改另一個。
-- 觸發器裡不用算出來的 status 欄：UPDATE 沒改到 state 時，BEFORE UPDATE 讀到的是 NULL，一律從 state 現取。
-- 狀態讀不出來（kind 是 NULL）時只有第一條會擋：讀不出來的工作不能標放棄。
-- 之後的改版檔整張重建 jobs 時，這兩個也要建回來（跟 jobs_write_bumps_version 一樣）。
CREATE TRIGGER jobs_place_rules_update BEFORE UPDATE ON jobs
WHEN (NEW.place = 'dropped') IS NOT (coalesce(json_extract(NEW.state, '$.status.kind'), '') = 'cancelled')
  OR (NEW.place = 'done' AND coalesce(json_extract(NEW.state, '$.status.kind'), '') <> 'done')
  OR (NEW.started = 1 AND NEW.place <> 'this_week')
  OR (json_extract(NEW.state, '$.status.kind') = 'running' AND NOT (NEW.place = 'this_week' AND NEW.started = 1))
  OR (json_extract(NEW.state, '$.status.kind') = 'halted' AND NEW.started = 1)
  OR (json_extract(NEW.state, '$.status.kind') = 'ready' AND NEW.place = 'this_week' AND NEW.started = 1)
BEGIN
  SELECT RAISE(ABORT, '去處、按過開始、狀態三樣對不上（例如 AI 在跑卻不在本週）');
END;

CREATE TRIGGER jobs_place_rules_insert BEFORE INSERT ON jobs
WHEN (NEW.place = 'dropped') IS NOT (coalesce(json_extract(NEW.state, '$.status.kind'), '') = 'cancelled')
  OR (NEW.place = 'done' AND coalesce(json_extract(NEW.state, '$.status.kind'), '') <> 'done')
  OR (NEW.started = 1 AND NEW.place <> 'this_week')
  OR (json_extract(NEW.state, '$.status.kind') = 'running' AND NOT (NEW.place = 'this_week' AND NEW.started = 1))
  OR (json_extract(NEW.state, '$.status.kind') = 'halted' AND NEW.started = 1)
  OR (json_extract(NEW.state, '$.status.kind') = 'ready' AND NEW.place = 'this_week' AND NEW.started = 1)
BEGIN
  SELECT RAISE(ABORT, '去處、按過開始、狀態三樣對不上（例如 AI 在跑卻不在本週）');
END;
