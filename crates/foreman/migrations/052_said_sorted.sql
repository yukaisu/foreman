-- 使用者說過的話分成哪一種（README〈用指令操作工作〉的 `job said`）。只加不改：分一次、改一次各是一列，
-- 同一條的現況看它最後一列。還有「還在談」（talking）的工作不能合併。寫它的只有 store/sorted.rs。
CREATE TABLE said_sorted (
  job_id  INTEGER NOT NULL REFERENCES jobs(id),
  seq     INTEGER NOT NULL CHECK (seq > 0),  -- 這件的第幾列
  n       INTEGER,                           -- 第幾條（畫面寫 S<n>）；隨口的不成一條，是空的
  kind    TEXT NOT NULL CHECK (kind IN ('settled','talking','known','deep','dropped','casual')),
  gist    TEXT NOT NULL,                     -- 白話一句；改舊的沒給新的就抄上一列，隨口的是空字串
  quote   TEXT NOT NULL CHECK (quote <> ''), -- 引的那一段，程式核過是他說的
  src     TEXT NOT NULL,                     -- chat:<編號>、history:<第幾筆>、talk:<對話編號>#<那則的編號>，後面都接 #<第幾句>
  said_at INTEGER NOT NULL,                  -- 他說的時間
  at      INTEGER NOT NULL,                  -- 記下的時間
  PRIMARY KEY (job_id, seq),
  CHECK ((n IS NULL) = (kind = 'casual'))
) STRICT, WITHOUT ROWID;
