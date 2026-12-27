-- 資料檔第 41 版：AI 派了哪幾個小幫手（helpers 表），與被擋的動作是不是小幫手下的（denials.agent）。
-- 工人把每個小幫手的開始與結束各接一行在執行資料夾的 helpers.jsonl；巡查在檔有變時整份讀、併成一個一筆寫進來，
-- 執行資料夾清掉後 `job show` 照樣看得到。同一份重送結果一樣（store/apply.rs 的 write_helper）。
-- 不寫進 history、不加工作的版本號，理由同 denials（021）。
-- 不補舊資料：升級前就結束的執行沒有小幫手，擋下的 agent 是空的。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

-- 哪個小幫手下的（Claude Code 給的代號）；空的是主 AI 下的，或這一版之前記的。
ALTER TABLE denials ADD COLUMN agent TEXT;

CREATE TABLE helpers (
  job_id     INTEGER NOT NULL REFERENCES jobs(id),
  run        INTEGER NOT NULL,
  nth        INTEGER NOT NULL,  -- 那次執行的第幾個，從 1 數
  kind       TEXT NOT NULL,
  what       TEXT NOT NULL,     -- 派工時寫的「做什麼」
  started_at INTEGER,           -- 空的是開始那行壞了
  ended_at   INTEGER,           -- 空的是沒記到結束
  end_from   TEXT,              -- 從哪裡看出它結束：line、reply、round（worker/helpers.rs 的 EndFrom）
  status     TEXT,              -- Claude Code 寫的狀態原字
  reported   INTEGER,           -- 1 交了回報、0 沒交、空的不知道
  tools      INTEGER,
  ms         INTEGER,
  PRIMARY KEY (job_id, run, nth)
) STRICT, WITHOUT ROWID;
