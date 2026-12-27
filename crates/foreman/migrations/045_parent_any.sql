-- 資料檔第 45 版：上面那件（jobs.parent_job）的編號可大可小，先開的工作才收得進後開的統籌工作底下（`job attach`）。
-- 只有 parent_job 那一行的檢查變了：原本要比自己小，改成不能是自己。會不會繞成一圈由程式擋（store/attach.rs）。
-- 改檢查要整張表重建：建新表、搬資料、刪舊表、改名，再把刪舊表時跟著不見的三個索引、七個觸發器照原文建回來。
-- status、step、run 是資料檔自己算的，不搬。新表的號碼接著舊表數，編號不會重用。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

CREATE TABLE jobs_new (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,   -- 從 1 起，不重用
  version       INTEGER NOT NULL CHECK (version >= 1), -- 每寫一次加 1
  project       TEXT NOT NULL CHECK (project <> ''),
  title         TEXT NOT NULL,
  fingerprint   TEXT NOT NULL REFERENCES snapshots(fingerprint),
  state         TEXT NOT NULL CHECK (json_valid(state)), -- decide 的 Job 整份，正本
  -- 下面三欄是資料檔自己從 state 算的，給查詢用；不能寫
  status        TEXT    GENERATED ALWAYS AS (json_extract(state, '$.status.kind')) VIRTUAL,
  step          INTEGER GENERATED ALWAYS AS (json_extract(state, '$.status.step')) VIRTUAL,
  run           INTEGER GENERATED ALWAYS AS (json_extract(state, '$.status.run'))  VIRTUAL,
  waiting_since INTEGER,                              -- 從何時開始等你
  not_before    INTEGER,                              -- 最早何時開始；空的就是隨時
  parent_job    INTEGER REFERENCES jobs(id) CHECK (parent_job <> id), -- 上面那件；編號可大可小，繞圈由程式擋（store/attach.rs）
  parent_step   INTEGER,
  moved_from    TEXT,                                 -- 從哪條舊線搬來（舊編號）；空的就不是搬來的
  created_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL,
  place         TEXT NOT NULL DEFAULT 'this_week'
    CHECK (place IN ('undecided', 'later', 'this_week', 'paused', 'done', 'dropped')),
  place_since   INTEGER NOT NULL DEFAULT 0,
  started       INTEGER NOT NULL DEFAULT 0 CHECK (started IN (0, 1)),
  dropped_reason TEXT
    CHECK (dropped_reason IS NULL OR trim(dropped_reason, ' ' || char(9, 10, 11, 12, 13, 12288)) <> ''),
  merged_into   INTEGER REFERENCES jobs(id) CHECK (merged_into IS NULL OR merged_into <> id),
  stream        TEXT CHECK (stream IS NULL OR trim(stream, ' ' || char(9, 10, 11, 12, 13, 12288)) <> ''),
  parent_run    INTEGER CHECK (parent_run IS NULL OR parent_run >= 0),
  parent_index  INTEGER CHECK (parent_index IS NULL OR parent_index >= 0),
  purpose       TEXT CHECK (purpose IS NULL OR purpose <> ''),
  about         TEXT,
  risk_why      TEXT,
  know          TEXT CHECK (know IN ('none', 'some', 'full')),
  depth         TEXT CHECK (depth IN ('skip', 'gist', 'edit', 'deep')),
  issue         INTEGER CHECK (issue IS NULL OR issue > 0)
) STRICT;
INSERT INTO jobs_new (
  id, version, project, title, fingerprint, state, waiting_since, not_before, parent_job,
  parent_step, moved_from, created_at, updated_at, place, place_since, started, dropped_reason, merged_into,
  stream, parent_run, parent_index, purpose, about, risk_why, know, depth, issue)
  SELECT
  id, version, project, title, fingerprint, state, waiting_since, not_before, parent_job,
  parent_step, moved_from, created_at, updated_at, place, place_since, started, dropped_reason, merged_into,
  stream, parent_run, parent_index, purpose, about, risk_why, know, depth, issue
  FROM jobs;
DELETE FROM sqlite_sequence WHERE name = 'jobs_new';
INSERT INTO sqlite_sequence (name, seq) SELECT 'jobs_new', seq FROM sqlite_sequence WHERE name = 'jobs';
DROP TABLE jobs;
ALTER TABLE jobs_new RENAME TO jobs;

CREATE INDEX jobs_by_status ON jobs(status);

CREATE INDEX jobs_by_project ON jobs(project);

CREATE TRIGGER jobs_write_bumps_version BEFORE UPDATE ON jobs
WHEN NEW.version IS NOT OLD.version + 1
BEGIN
  SELECT RAISE(ABORT, 'jobs 每次寫入版本號都要加 1；不該加版本號的資料放別張表');
END;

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

CREATE UNIQUE INDEX jobs_child_once ON jobs(parent_job, parent_run, parent_index)
  WHERE parent_run IS NOT NULL;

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
