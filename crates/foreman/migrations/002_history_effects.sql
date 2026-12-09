-- 資料檔結構第 2 版：歷史、要做的事兩張表，加上「改工作那一列一定要把版本號加 1」的檢查。
-- 合併之後這個檔不能再改；要改結構就加下一號。只加結構，不補舊資料（第 1 版升上來的工作沒有歷史）。
-- 第 1 版 jobs.version 註解寫的「每寫一次加 1」、waiting_since 的「這一版沒人寫」，從這一版起以下面為準：
-- version 是工作那一列每改一次加 1（一件事連走幾格只加一次）；waiting_since 在停下等你那次寫入寫上、離開時清掉。

-- 歷史：這件工作走過的每一步。同一次寫入的幾筆 version、actor、at 一樣。
CREATE TABLE history (
  job_id  INTEGER NOT NULL REFERENCES jobs(id),
  seq     INTEGER NOT NULL CHECK (seq >= 1),            -- 這件工作的第幾筆，從 1 起
  at      INTEGER NOT NULL,
  version INTEGER NOT NULL,                             -- 這一筆屬於哪一次寫入（寫完後的版本號）
  actor   TEXT NOT NULL CHECK (actor IN ('web', 'cli', 'program')), -- 誰讓這次寫入發生
  note    TEXT NOT NULL CHECK (json_valid(note)),       -- decide 的 Note 整份
  kind    TEXT GENERATED ALWAYS AS (json_extract(note, '$.kind')) VIRTUAL,
  PRIMARY KEY (job_id, seq)
) STRICT, WITHOUT ROWID;

-- 要做的事：decide 當時算出來該做的。做完記時間，不刪。
-- 列在這裡不保證現在還該做：工作之後被取消或換了執行編號，舊的列還在。領的人要先拿它帶的執行編號
-- 跟工作現在的比，對不上就不做、直接標做完（叫停那種例外，照做）。這一版只寫進來，沒有人領。
CREATE TABLE effects (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id     INTEGER NOT NULL REFERENCES jobs(id),
  effect     TEXT NOT NULL CHECK (json_valid(effect)),  -- decide 的 Effect 整份
  kind       TEXT GENERATED ALWAYS AS (json_extract(effect, '$.kind')) VIRTUAL,
  created_at INTEGER NOT NULL,
  done_at    INTEGER                                    -- 這一版沒人寫；領要做的事的那條線寫
) STRICT;
CREATE INDEX effects_open ON effects(id) WHERE done_at IS NULL;

-- jobs 這張表每改一次版本號都要剛好加 1。不該讓版本號動的資料（工人還活著、做完時間、看過沒）放別張表。
-- 之後的改版檔：補舊資料要改 jobs 時同一句加 version = version + 1；整張重建 jobs 要把這個檢查建回來
-- （漏了 store_apply 的測試會紅）。
CREATE TRIGGER jobs_write_bumps_version BEFORE UPDATE ON jobs
WHEN NEW.version IS NOT OLD.version + 1
BEGIN
  SELECT RAISE(ABORT, 'jobs 每次寫入版本號都要加 1；不該加版本號的資料放別張表');
END;
