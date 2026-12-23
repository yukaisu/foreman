-- 資料檔第 29 版：相關的剩事分成一塊，記下跟使用者談到哪（規則在 store/leftovers.rs）。
-- 之前的剩事一件自己一塊（塊號＝件號），不替它們補分法。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

CREATE TABLE blocks (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  project   TEXT NOT NULL,                                       -- 不同專案的不放一起
  name      TEXT NOT NULL CHECK (name <> ''),
  why       TEXT,                                                -- 為什麼放一起；一件自己一塊的是空的
  alone     INTEGER NOT NULL DEFAULT 0 CHECK (alone IN (0, 1)),  -- 1：使用者拿出來的，不再收新的
  talk      TEXT,                                                -- 上次談到哪，只留最後一次
  talked_at INTEGER,
  CHECK ((talk IS NULL) = (talked_at IS NULL))
) STRICT;
INSERT INTO blocks (id, project, name) SELECT l.id, j.project, l.what FROM leftovers l JOIN jobs j ON j.id = l.job_id;

ALTER TABLE leftovers ADD COLUMN block_id INTEGER REFERENCES blocks(id); -- 哪一塊；每一件（連劃掉的）存的當下就有
UPDATE leftovers SET block_id = id;
CREATE INDEX leftovers_block ON leftovers(block_id);
