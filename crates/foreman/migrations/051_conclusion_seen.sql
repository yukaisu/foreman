-- 哪一版結論在編輯器裡給使用者看過了：編輯器裡的 AI 記的（README〈誰下的指令收不收〉的 `job conclusion-seen`）。
-- 不算核准，只決定〔收掉〕收不收；規則與寫入在 store/conclusion.rs。不補舊資料：升級前沒有工作停在看結論那一關。
-- 合併之後這個檔不能再改。
CREATE TABLE conclusion_seen (
  job_id INTEGER NOT NULL REFERENCES jobs(id),
  run    INTEGER NOT NULL,                      -- 哪一次執行交的結論（texts 裡 kind = 'handoff' 的 run）
  said   TEXT NOT NULL CHECK (said <> ''),      -- 編輯器裡的 AI 記下他說的那句；不是他親手打的
  at     INTEGER NOT NULL,
  PRIMARY KEY (job_id, run)
) STRICT, WITHOUT ROWID;
