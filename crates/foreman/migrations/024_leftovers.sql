-- 資料檔第 24 版：合併後剩下的事（leftovers），與哪次執行交過清單（leftover_lists）。
-- 還有 state = 'open' 的，那件工作不能結束（擋在 store/apply.rs 的 write）；怎麼收見 store/leftovers.rs。
-- 只加兩張表，不補舊資料：已經做完的工作不會補出剩下的事。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

CREATE TABLE leftovers (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id     INTEGER NOT NULL REFERENCES jobs(id),
  run        INTEGER NOT NULL,                       -- 哪一次執行交的
  n          INTEGER NOT NULL CHECK (n >= 1),        -- 那次清單的第幾件
  what       TEXT NOT NULL CHECK (what <> ''),
  why        TEXT NOT NULL,
  -- 使用者核可的固定分法，不會再長，所以寫 CHECK（跟 foreman_core::said 的兩份清單由測試比對）
  kind       TEXT NOT NULL CHECK (kind IN ('ai', 'later', 'drop', 'you')),
  kind_why   TEXT NOT NULL,
  advice     TEXT NOT NULL,
  drop_as    TEXT CHECK (drop_as IN ('stale', 'duplicate', 'taken')),
  by_job     INTEGER,                                -- 說有人在做的是哪件；AI 寫的、可能是錯的，不設外鍵
  doubt      TEXT,                                   -- 說有人在做、但程式查不過的原因
  state      TEXT NOT NULL CHECK (state IN ('open', 'done', 'dropped', 'job')),
  became_job INTEGER REFERENCES jobs(id),            -- 變成哪件工作
  how        TEXT,                                   -- 怎麼收的
  said       TEXT,                                   -- 使用者的原話
  actor      TEXT CHECK (actor IN ('web', 'cli', 'program')),
  at         INTEGER NOT NULL,
  settled_at INTEGER,
  UNIQUE (job_id, run, n),
  CHECK ((state = 'open') = (settled_at IS NULL)),
  CHECK ((state = 'open') = (actor IS NULL)),
  CHECK ((state = 'job') = (became_job IS NOT NULL)),
  CHECK (became_job IS NULL OR became_job <> job_id),
  CHECK (state <> 'dropped' OR how IS NOT NULL),
  CHECK (kind <> 'drop' OR drop_as IS NOT NULL)
) STRICT;
CREATE INDEX leftovers_open ON leftovers(job_id) WHERE state = 'open';

-- 哪次執行交過清單，交空的也記一列：分得出「沒交」與「沒有剩下的」。
CREATE TABLE leftover_lists (
  job_id INTEGER NOT NULL REFERENCES jobs(id),
  run    INTEGER NOT NULL,
  at     INTEGER NOT NULL,
  PRIMARY KEY (job_id, run)
) STRICT, WITHOUT ROWID;
