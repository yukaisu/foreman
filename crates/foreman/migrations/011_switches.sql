-- 資料檔第 11 版：還沒結束的工作換到步驟表另一版的紀錄（換過去、換回）。
-- 只加一張新表，不動既有的表。要退回舊版程式：用升級前的備份。
-- 合併之後這個檔不能再改。

-- 每次換版、換回一筆，不刪。how：move_on（照新版接著走）、move_back（退回新版某一格重做，back_to 是那格的名字）、
-- undo（換回，from 是換回前、to 是換回後）。被換回的那筆 undone_by 指到換回那筆。
-- seen_before、seen_after 是這件工作那一列換之前、換之後（連走完）的修改次數；
-- from_state、from_waiting_since 是換之前的整份狀態與「從何時開始等你」，換回時原樣寫回；
-- rows 是這次改過格子序號的每次執行與子工作：{"runs": [[執行編號, 舊, 新]…], "children": [[工作, 舊, 新]…]}。
CREATE TABLE job_switches (
  id                 INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id             INTEGER NOT NULL REFERENCES jobs(id),
  from_fp            TEXT NOT NULL REFERENCES snapshots(fingerprint),
  to_fp              TEXT NOT NULL REFERENCES snapshots(fingerprint),
  seen_before        INTEGER NOT NULL,
  seen_after         INTEGER NOT NULL,
  from_state         TEXT NOT NULL CHECK (json_valid(from_state)),
  from_waiting_since INTEGER,
  rows               TEXT NOT NULL CHECK (json_valid(rows)),
  how                TEXT NOT NULL CHECK (how IN ('move_on', 'move_back', 'undo')),
  back_to            TEXT,
  why                TEXT NOT NULL CHECK (why <> ''),
  actor              TEXT NOT NULL CHECK (actor IN ('web', 'cli', 'program')),
  at                 INTEGER NOT NULL,
  undone_by          INTEGER REFERENCES job_switches(id)
) STRICT;
CREATE INDEX job_switches_job ON job_switches(job_id, id);
