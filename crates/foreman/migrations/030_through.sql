-- 資料檔第 30 版：授權多一種〔做到好〕（grants.what = 'through'）：從計畫一路自己走到合併，規則在 store/grant.rs。
-- 它那列的 head 平常是空的；照它過合併那關時，同一筆寫進 PR 那一版（合併那格只合這一版）。
-- 多收一個字要整張表重建；其他欄與限制照第 15 版，原本的列原樣搬過去。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

CREATE TABLE grants_new (
  job_id INTEGER NOT NULL REFERENCES jobs(id),
  what   TEXT NOT NULL CHECK (what IN ('plan', 'merge', 'children_plan', 'children_merge', 'through')),
  given  INTEGER NOT NULL CHECK (given IN (0, 1)),
  head   TEXT,
  actor  TEXT NOT NULL CHECK (actor IN ('web', 'cli', 'program')),
  at     INTEGER NOT NULL,
  PRIMARY KEY (job_id, what),
  CHECK (what <> 'merge' OR given = 0 OR head IS NOT NULL)
) STRICT, WITHOUT ROWID;
INSERT INTO grants_new (job_id, what, given, head, actor, at) SELECT job_id, what, given, head, actor, at FROM grants;
DROP TABLE grants;
ALTER TABLE grants_new RENAME TO grants;
