-- 一件工作在編輯器裡談到哪：編輯器裡的 AI 記的筆記，下次接手先看到它（README〈用指令操作工作〉的 `job talk --job`）。
-- 不是使用者的原話，也不算核准，所以不放 chat。
CREATE TABLE job_talks (
  job_id INTEGER NOT NULL REFERENCES jobs(id),
  n      INTEGER NOT NULL CHECK (n > 0),   -- 這件的第幾份，從 1 數；一份都不刪、不蓋掉
  note   TEXT NOT NULL CHECK (note <> ''), -- 一律當成 AI 記的筆記，不管從哪裡下的
  at     INTEGER NOT NULL,
  PRIMARY KEY (job_id, n)
) STRICT, WITHOUT ROWID;
