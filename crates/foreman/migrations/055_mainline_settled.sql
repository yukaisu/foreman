-- 使用者談定的事去了哪裡（README〈用指令操作工作〉的 `job settled`）：寫回主線，或只管那一件。
-- 兩張都只加不改（over 在寫入那筆交易裡補上，之後不動），規則與寫入只在 store/settled.rs。主線不存：讀的時候照寫它的那件工作的 jobs.stream 現查，
-- 工作換主線、之後才補上主線都自動對。原話也不存：從 settled_to 接回 said_sorted（同 job_id、seq）拿。
-- 從空的開始，不補舊資料。合併之後這個檔不能再改。
CREATE TABLE mainline_settled (                -- 寫回主線的，一列一次
  id     INTEGER PRIMARY KEY,
  job_id INTEGER NOT NULL REFERENCES jobs(id), -- 在哪件談定的
  topic  TEXT NOT NULL CHECK (trim(topic) <> ''),
  key    TEXT NOT NULL CHECK (key <> ''),      -- 比主題用的（settled.rs 的 topic_key）
  body   TEXT NOT NULL CHECK (trim(body) <> ''),
  at     INTEGER NOT NULL,
  over   INTEGER REFERENCES mainline_settled(id) -- 寫入當下換掉的那列（那時同主題算數的）；沒有是 NULL
) STRICT;
CREATE TABLE settled_to (                      -- 談定的每一條去了哪裡；同一條看 id 最大的那筆
  id      INTEGER PRIMARY KEY,
  job_id  INTEGER NOT NULL REFERENCES jobs(id),
  n       INTEGER NOT NULL,                    -- S 幾
  seq     INTEGER NOT NULL,                    -- 交代時那一條在 said_sorted 的最後一列
  settled INTEGER REFERENCES mainline_settled(id),
  why     TEXT,                                -- 只管這件的理由
  at      INTEGER NOT NULL,
  CHECK ((settled IS NULL) <> (why IS NULL))
) STRICT;
CREATE INDEX settled_to_job ON settled_to (job_id, n);
CREATE INDEX settled_to_row ON settled_to (settled);
