-- 資料檔第 5 版：每次執行一列。AI 或程式每開始做一格（照步驟表算出「進這一格」）記一列，
-- 離開在跑或等子工作時收尾；同一列再記這次交給哪個工人、幾點前要回報、最後輸出時間、在不在。
-- 合併之後這個檔不能再改。只建表，不碰 jobs；舊工作的列由下一號補。
CREATE TABLE runs (
  job_id      INTEGER NOT NULL REFERENCES jobs(id),
  run         INTEGER NOT NULL CHECK (run >= 1),        -- 執行編號，每件工作各自從 1 數起
  step        INTEGER NOT NULL,                         -- 第幾格（從 0 算）
  entry       INTEGER NOT NULL,                         -- 第幾次進這一格（審查第幾輪看這裡）
  started_at  INTEGER NOT NULL,
  ended_at    INTEGER,                                  -- 還沒結束是空的
  -- 怎麼結束的：過、不過、沒做完、子工作都結束、取消、工人不見、被移出本週叫停
  result      TEXT CHECK (result IN ('passed', 'failed', 'broken', 'children_done', 'cancelled', 'lost', 'halted')),
  reason      TEXT,                                     -- 不過或沒做完的原因
  returned    TEXT CHECK (returned IS NULL OR json_valid(returned)), -- 交回的資料與子工作清單（試跑的數字在這裡）
  account     TEXT,                                     -- 用哪個訂閱帳號；這一版沒人寫
  reported_by TEXT,                                     -- 回報是誰寫的；這一版沒人寫
  -- 下面六欄是記帳：只有控制程式寫，改它們不動 jobs、不加版本號、不發通知；只改還沒結束的列。
  worker      TEXT,                                     -- 借給哪個工人（單位名）
  lease_until INTEGER,                                  -- 工人幾點前要回報；只會往後
  beat_at     INTEGER,                                  -- 最後一次借出或續期的時間
  last_output_at INTEGER,                               -- AI 最後一次有輸出的時間；只會往後
  present     INTEGER CHECK (present IN (0, 1)),        -- 工人在不在；空的是還沒借出
  present_changed_at INTEGER,                           -- 在不在最後一次翻面的時間
  PRIMARY KEY (job_id, run)
) STRICT, WITHOUT ROWID;
-- 巡查每次都找還沒結束的列。
CREATE INDEX runs_open ON runs(job_id, run) WHERE ended_at IS NULL;
