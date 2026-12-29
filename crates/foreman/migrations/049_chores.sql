-- 資料檔第 49 版：小事清單（規則在 store/chores.rs）。AI 做得了的剩事先收進這裡，湊成一批才開一件工作。
-- 只加表與欄位，不補舊資料：升級前還沒處理的剩事，由巡查照新規則收進清單。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

CREATE TABLE chores (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  project    TEXT NOT NULL,                          -- 不同專案的分開湊
  what       TEXT NOT NULL CHECK (what <> ''),       -- 這三欄照第一個報的寫
  why        TEXT NOT NULL,
  advice     TEXT NOT NULL,
  at         INTEGER NOT NULL,
  since      INTEGER NOT NULL,                       -- 從哪時起算放滿三天；放回清單時改成當下
  -- open 在清單上、batch 在某一批裡、done 做完、dropped 不用做、yours 交給使用者
  state      TEXT NOT NULL CHECK (state IN ('open', 'batch', 'done', 'dropped', 'yours')),
  how        TEXT,                                   -- 怎麼清掉的
  settled_at INTEGER,
  note       TEXT,                                   -- 為什麼還沒開成一批
  CHECK ((state IN ('open', 'batch')) = (settled_at IS NULL))
) STRICT;
CREATE INDEX chores_open ON chores(project) WHERE state = 'open';

-- 哪一批（一件小修）裝了哪幾件、各怎麼交代。一列都不刪：試過、放棄過幾次從這裡數。
CREATE TABLE chore_batches (
  job_id   INTEGER NOT NULL REFERENCES jobs(id),
  chore_id INTEGER NOT NULL REFERENCES chores(id),
  -- 空的是還沒交代；failed 沒做成、abandoned 開工後整批放棄、skipped 這次沒動手或沒交代
  result   TEXT CHECK (result IN ('done', 'failed', 'abandoned', 'skipped', 'dropped', 'yours')),
  PRIMARY KEY (job_id, chore_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX chore_batches_chore ON chore_batches(chore_id);

ALTER TABLE leftovers ADD COLUMN chore_id INTEGER REFERENCES chores(id); -- 收進清單的第幾件
ALTER TABLE leftovers ADD COLUMN same_as INTEGER;                        -- AI 說跟清單第幾件是同一件；可能是錯的，不設外鍵
ALTER TABLE leftovers ADD COLUMN other_project TEXT;                     -- AI 說要改的檔在哪個別的專案
CREATE INDEX leftovers_chore ON leftovers(chore_id) WHERE chore_id IS NOT NULL;
