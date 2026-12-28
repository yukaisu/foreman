-- 資料檔第 47 版：新工作面板要記的東西。只加表與欄位，不補舊資料。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。

-- 每件工作現在在等什麼，一件最多一列；不再等就刪掉。「暫停」不在這裡（沿用 jobs.place）。
CREATE TABLE waits (
  job_id  INTEGER PRIMARY KEY REFERENCES jobs(id),
  kind    TEXT NOT NULL CHECK (kind IN ('outside', 'notice', 'date', 'job')), -- 等外部、等使用者通知、等到某日、等另一件
  what    TEXT CHECK (what IS NULL OR what <> ''),  -- outside 是等誰，notice 是等到什麼時候
  until   INTEGER,                                  -- date 用；單位同 snoozes.until
  on_job  INTEGER REFERENCES jobs(id),              -- job 用
  set_by  TEXT NOT NULL CHECK (set_by IN ('you', 'option')), -- 使用者自己設的，或選了帶去向的選項
  picked  TEXT,                                     -- set_by 是 option 時，選的那個選項的名字
  at      INTEGER NOT NULL,
  met_at  INTEGER,                                  -- 條件到了的時間；有值還沒刪，就是在等額度或自動開始關著
  CHECK ((kind IN ('outside', 'notice')) = (what IS NOT NULL)),
  CHECK ((kind = 'date') = (until IS NOT NULL)),
  CHECK ((kind = 'job') = (on_job IS NOT NULL)),
  CHECK (on_job IS NULL OR on_job <> job_id)
) STRICT;

-- 這件是從哪件開出來的。
ALTER TABLE jobs ADD COLUMN came_from INTEGER REFERENCES jobs(id);

-- 全域開關：start_when_met（條件到了自己開始）、ignore_pace（不管每天額度）。沒有列＝用程式裡的預設。
CREATE TABLE switches (
  name  TEXT PRIMARY KEY CHECK (name <> ''),
  is_on INTEGER NOT NULL CHECK (is_on IN (0, 1)),
  at    INTEGER NOT NULL
) STRICT;

-- 每個帳號 7 天用量的進度，最後一次讀到的。expected 空的＝剛重算、還沒有「該用幾成」；why 有值＝這次讀不到。
CREATE TABLE account_pace (
  account  TEXT PRIMARY KEY CHECK (account <> ''),
  used     REAL,
  expected REAL,
  read_at  INTEGER NOT NULL,
  why      TEXT
) STRICT;
