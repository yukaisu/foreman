-- 資料檔第 80 版：主線定過的事（mainline_settled）也收得下從舊看板抄來的定案。
-- 抄來的沒有在哪件談定：job_id 改成可以空著，多記舊看板的主線代號（board）、出處那格原文（source）、
-- 比先後用的時間（said_at）、認得抄過沒的指紋（fp）、舊看板表裡已經沒有它的時間（gone_at），
-- 與抄進來（或舊看板放回來）時比它晚、當下算數的 foreman 那列（under）。
-- 跟 foreman 自己談定的放同一張表，比主題、換掉過、改口之後舊的不回來這整套規則只有一份（store/settled.rs）；
-- 抄的那一步在 store/settled_pull.rs。
-- 只加不改的例外兩處：over、under 在寫入那筆交易裡補上（over 是 foreman 寫的與抄來的都有，under 只有抄來的）；
-- gone_at 只有抄的那一步改，只改抄來的列。
-- 欄位從「不能空」改成「可以空」要整張表重建：建新表、搬資料、刪舊表、改名。settled_to.settled 與 over 指的是表名，
-- 改名後照舊指得到；這張表沒有自己的索引與觸發器，不用建回。號碼照搬，編號不會重用。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

CREATE TABLE mainline_settled_new (              -- 寫回主線的，一列一次
  id      INTEGER PRIMARY KEY,
  job_id  INTEGER REFERENCES jobs(id),          -- 在哪件談定的；從舊看板抄來的是 NULL
  topic   TEXT NOT NULL CHECK (trim(topic) <> ''),
  key     TEXT NOT NULL CHECK (key <> ''),      -- 比主題用的（settled.rs 的 topic_key）
  body    TEXT NOT NULL CHECK (trim(body) <> ''),
  at      INTEGER NOT NULL,                     -- 寫進來的時間（抄來的是抄的時間）
  over    INTEGER REFERENCES mainline_settled(id), -- 寫入當下換掉的那列；沒有是 NULL
  board   TEXT,                                 -- 抄來的：舊看板的主線代號（例如 P7），讀的時候照 mainline.rs 的 named 換成現在的主線
  source  TEXT,                                 -- 抄來的：出處那格原文
  said_at INTEGER,                              -- 抄來的：比先後用的時間（settled_pull.rs），出處沒寫日期是 NULL
  fp      TEXT,                                 -- 抄來的：代號與整列三格的指紋，認得抄過沒
  gone_at INTEGER,                              -- 抄來的：舊看板表裡已經沒有這列的時間；又出現就改回 NULL
  under   INTEGER REFERENCES mainline_settled(id), -- 抄來的：抄進來或放回來時比它晚、當下算數的 foreman 那列；那列被他改口（或一路被換掉再改口），這列也不回來
  CHECK ((job_id IS NULL) = (board IS NOT NULL)),
  CHECK (board IS NULL OR (source IS NOT NULL AND fp IS NOT NULL)),
  CHECK (board IS NOT NULL OR (source IS NULL AND said_at IS NULL AND fp IS NULL AND gone_at IS NULL AND under IS NULL)),
  UNIQUE (board, fp)
) STRICT;
INSERT INTO mainline_settled_new (id, job_id, topic, key, body, at, over)
  SELECT id, job_id, topic, key, body, at, over FROM mainline_settled;
DROP TABLE mainline_settled;
ALTER TABLE mainline_settled_new RENAME TO mainline_settled;
