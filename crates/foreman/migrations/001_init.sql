-- 資料檔結構第 1 版。合併之後這個檔不能再改（別人的資料檔已經跑過它）；要改結構就加下一號。
-- 時間一律是 UTC、從 1970 起算的毫秒數。

-- 凍結的步驟表（連提示詞、腳本的內容）。同一份內容只存一列，工作用指紋對過來。
CREATE TABLE snapshots (
  fingerprint TEXT PRIMARY KEY CHECK (length(fingerprint) = 64),
  body        BLOB NOT NULL,
  created_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE jobs (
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
  waiting_since INTEGER,                              -- 從何時開始等你；這一版沒人寫
  not_before    INTEGER,                              -- 最早何時開始；空的就是隨時
  parent_job    INTEGER REFERENCES jobs(id) CHECK (parent_job < id), -- 子工作：誰開的；這一版沒人寫
  parent_step   INTEGER,
  moved_from    TEXT,                                 -- 從哪條舊線搬來（舊編號）；空的就不是搬來的
  created_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL
) STRICT;
CREATE INDEX jobs_by_status ON jobs(status);
CREATE INDEX jobs_by_project ON jobs(project);

-- 先後：job_id 要等 waits_for 結束才開始。只能指向編號比自己小的，所以排不出循環。
CREATE TABLE job_waits (
  job_id    INTEGER NOT NULL REFERENCES jobs(id),
  waits_for INTEGER NOT NULL REFERENCES jobs(id),
  PRIMARY KEY (job_id, waits_for),
  CHECK (waits_for < job_id)
) STRICT, WITHOUT ROWID;

-- AI 做到一半問你的事，帶預設與期限。這一版只留結構，還沒有程式寫它。
CREATE TABLE questions (
  id             INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id         INTEGER NOT NULL REFERENCES jobs(id),
  run            INTEGER NOT NULL,                    -- 哪一次執行問的
  question       TEXT NOT NULL,
  default_answer TEXT NOT NULL,
  undoable       INTEGER NOT NULL CHECK (undoable IN (0, 1)), -- 1 到期照預設走；0 一直等你
  due_at         INTEGER,
  asked_at       INTEGER NOT NULL,
  answer         TEXT,
  answered_at    INTEGER,
  answered_by    TEXT
) STRICT;
