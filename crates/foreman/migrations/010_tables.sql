-- 資料檔第 10 版：步驟表的每一版登記在這裡，新工作用哪一版照登記決定。
-- 只加三張新表，不動既有的表（不鎖 jobs）。不補舊資料：這一版之前開的工作凍結的那份不登記，
-- 同一個表名以前可能用過好幾份不同內容，補登記會猜錯哪份算現行。
-- 合併之後這個檔不能再改。

-- 每張表的每一版：表名自己從 1 起編號；同一份內容（同一個指紋）只有一個號碼，退回舊內容重發還是原本的號碼。
CREATE TABLE table_versions (
  name        TEXT NOT NULL CHECK (name <> ''),
  version     INTEGER NOT NULL CHECK (version >= 1),
  fingerprint TEXT NOT NULL REFERENCES snapshots(fingerprint),
  at          INTEGER NOT NULL,                       -- 第一次發布的時間
  PRIMARY KEY (name, version),
  UNIQUE (name, fingerprint)
) STRICT;

-- 每個發布過的表名現在的現行版與試用版。試用版只給開工作時點名的工作用；同時只有一個，不能跟現行版同一版。
CREATE TABLE tables (
  name    TEXT PRIMARY KEY,
  current INTEGER NOT NULL,
  trial   INTEGER,
  CHECK (trial IS NULL OR trial <> current),
  FOREIGN KEY (name, current) REFERENCES table_versions(name, version),
  FOREIGN KEY (name, trial) REFERENCES table_versions(name, version)
) STRICT;

-- 每次發布、轉正、取消試用一筆，不刪。role：current（成為現行版，含試用轉正）、trial（成為試用版）、
-- drop_trial（取消試用，version 是被取消的那一版）。actor 跟 history.actor 同一組字。
CREATE TABLE table_publishes (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  name    TEXT NOT NULL,
  version INTEGER NOT NULL,
  role    TEXT NOT NULL CHECK (role IN ('current', 'trial', 'drop_trial')),
  why     TEXT NOT NULL CHECK (why <> ''),
  actor   TEXT NOT NULL CHECK (actor IN ('web', 'cli', 'program')),
  at      INTEGER NOT NULL,
  FOREIGN KEY (name, version) REFERENCES table_versions(name, version)
) STRICT;
